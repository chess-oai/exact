import {expect,spyOn,test} from 'bun:test';
import assert from 'node:assert/strict';
import {existsSync,mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import net from 'node:net';
import {tmpdir} from 'node:os';
import {dirname,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {spawnSync} from 'node:child_process';
import {runInNewContext} from 'node:vm';
import {boundedHttpBody as readBody, longPollTiming, readSocket, request, waitForInflight} from './http-body.js';
import {admittingGrant, createGrantSet, fetchConnectSrc, grantError, keepaliveRefusal, sameOriginRequest, scopedGrantSet, timeoutRefusal} from './grant-admission.js';
import {createRequestExecutor, keepaliveOf} from '../web-js/admission.js';
import {suiteBrowser} from '../../scripts/agent-launch.mjs';
import {engineTests} from '../../scripts/coverage.mjs';
import {compilerCargo} from '../../scripts/tools.mjs';

const ROOT=resolve(dirname(fileURLToPath(import.meta.url)),'../..'),sets=new Map();
const target=resolve(ROOT,process.env.CARGO_TARGET_DIR||'target',`debug/exact-web-js${process.platform==='win32'?'.exe':''}`);
const cargo=compilerCargo('build',process.env,process.env.CARGO_TARGET_DIR,{pkg:'exact-web-js'});
const built=spawnSync(cargo.cmd,cargo.pre,{cwd:ROOT,env:cargo.env,encoding:'utf8'});
if(built.status!==0)throw new Error(built.stderr||'grant normalizer build failed');
const engineTest = await engineTests(['chromium']);
const hostPaths = ['/grant-admission.js', '/navigation/network.js', '/http-body.js', '/faults.js', '/agent-parameters.js', '/address-space.js'];
engineTest.chromium('net.fetch self follows the document origin across tenants', async () => {
  const browser = await suiteBrowser(), page = await browser.newPage();
  const hits = [];
  const sites = [0, 1].map(i => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const { pathname } = new URL(request.url), other = sites[1 - i].url.origin;
    if (hostPaths.includes(pathname))
      return new Response(Bun.file(resolve(import.meta.dir, pathname.slice(1))), { headers: { 'content-type': 'application/javascript' } });
    if (pathname === '/') return new Response('<base href="' + other + '/">', { headers: { 'content-type': 'text/html' } });
    if (pathname === '/favicon.ico') return new Response(null, { status: 204 });
    hits.push(request.url);
    if (pathname === '/bounce') return Response.redirect(other + '/foreign');
    return new Response(request.url);
  }}));
  try {
    for (const site of sites) {
      const origin = site.url.origin;
      await page.goto(origin);
      const specs = ['net.fetch self', 'net.fetch self\nnet.fetch ' + origin, 'net.fetch ' + origin + '\nnet.fetch self'];
      const actual = await page.evaluate(async data => {
        const {admittingGrant, admitsFetchHop, createGrantSet} = await import(location.origin + '/grant-admission.js');
        const {request} = await import(location.origin + '/http-body.js');
        const [self, ...mixed] = data.map(createGrantSet);
        const own = location.origin + '/data';
        const get = url => request({method: 'GET', headers: [], url}, { grantSet: self, controllers: new Set() });
        const reply = await get(own), redirect = await get(location.origin + '/bounce');
        return [
          admittingGrant(self, own), admittingGrant(self, document.baseURI),
          admittingGrant(self, own.replace('http:', 'https:')), admittingGrant(self, own, 'websocket'),
          ...mixed.map(set => admittingGrant(set, own)), admitsFetchHop(self, own, true), admitsFetchHop(self, own, false),
          reply.status, new TextDecoder().decode(reply.body), redirect.status,
        ];
      }, specs.map(normalized));
      expect(actual).toEqual(['net.fetch self', null, null, null, 'net.fetch ' + origin, 'net.fetch ' + origin, true, false, 200, origin + '/data', 0]);
      expect(hits.splice(0)).toEqual([origin + '/data', origin + '/bounce']);
    }
  } finally { await browser.close(); for (const site of sites) site.stop(true); }
});

engineTest.chromium('browser progress uploads stop before ungranted redirects and preserve early-reply progress', async () => {
  const browser = await suiteBrowser(), page = await browser.newPage();
  const cors = { 'access-control-allow-origin': '*', 'access-control-allow-methods': 'GET, POST', 'access-control-allow-headers': '*' };
  const hits = { A: [], B: [], C: [] };
  const files = new Map(await Promise.all(hostPaths
    .map(async path => [path, Buffer.from(await Bun.file(resolve(import.meta.dir, path.slice(1))).arrayBuffer())])));
  let B, C;
  // Raw HTTP/1.1 origin A so early 413 can close the socket after reading 16,375 bytes.
  const rawA = net.createServer(socket => {
    let buf = Buffer.alloc(0), headerEnd = -1, meta = null, bodyRead = 0, replied = false;
    const send = (status, headers, body = '') => {
      replied = true;
      const payload = Buffer.isBuffer(body) ? body : Buffer.from(body);
      const head = Object.entries(headers).map(([k, v]) => `${k}: ${v}`).join('\r\n');
      socket.end(Buffer.concat([Buffer.from(`HTTP/1.1 ${status}\r\n${head}${head ? '\r\n' : ''}Content-Length: ${payload.length}\r\nConnection: close\r\n\r\n`), payload]));
    };
    socket.on('data', chunk => {
      if (replied) return;
      if (headerEnd < 0) {
        buf = Buffer.concat([buf, chunk]);
        headerEnd = buf.indexOf('\r\n\r\n');
        if (headerEnd < 0) return;
        const head = buf.subarray(0, headerEnd).toString('latin1');
        const [method, path] = head.split('\r\n')[0].split(' ');
        const cl = Number(/content-length:\s*(\d+)/i.exec(head)?.[1] ?? 0);
        meta = { method, path, cl };
        bodyRead = buf.length - (headerEnd + 4);
        buf = Buffer.alloc(0);
        if (files.has(path)) return send('200 OK', { 'Content-Type': 'application/javascript' }, files.get(path));
        if (path === '/') return send('200 OK', { 'Content-Type': 'text/html' }, `<!doctype html><base href="${B.url.origin}/"><title>A</title>`);
        if (path === '/trusted-types') return send('200 OK', { 'Content-Type': 'text/html', 'Content-Security-Policy': "require-trusted-types-for 'script'" }, '<!doctype html><title>TT</title>');
        if (path === '/frame-none') return send('200 OK', { 'Content-Type': 'text/html', 'Content-Security-Policy': "default-src 'none'; script-src 'self'; frame-src 'none'; connect-src 'self'" }, '<!doctype html><title>None</title>');
        if (path === '/favicon.ico') return send('204 No Content', {});
        hits.A.push(`${method} ${path}`);
      } else {
        bodyRead += chunk.length;
      }
      if (!meta || files.has(meta.path)) return;
      if (meta.path === '/reject-413' && bodyRead >= 16375) {
        replied = true;
        socket.end('HTTP/1.1 413 Payload Too Large\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\ntoo large');
        socket.destroy();
        return;
      }
      if (bodyRead < meta.cl) return;
      if (meta.path === '/bounce-302') return send('302 Found', { Location: `${B.url.origin}/hop-back-A` });
      if (meta.path === '/bounce-307') return send('307 Temporary Redirect', { Location: `${B.url.origin}/hop-back-A-307` });
      if (meta.path === '/same-302') return send('302 Found', { Location: `${originA}/landed` });
      if (meta.path === '/same-307') return send('307 Temporary Redirect', { Location: `${originA}/landed` });
      if (meta.path === '/landed') return send('200 OK', { ...cors, 'Content-Type': 'text/plain' }, `${meta.method} landed-A`);
      send('200 OK', { 'Content-Type': 'text/plain' }, 'ok');
    });
    socket.on('error', () => {});
  });
  await new Promise(r => rawA.listen(0, '127.0.0.1', r));
  const originA = `http://127.0.0.1:${rawA.address().port}`;
  B = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const { pathname } = new URL(req.url);
    hits.B.push(`${req.method} ${pathname}`);
    if (req.method === 'OPTIONS') return new Response(null, { status: 204, headers: cors });
    if (pathname === '/hop-back-A') return new Response(null, { status: 302, headers: { ...cors, location: `${originA}/landed` } });
    if (pathname === '/hop-back-A-307') return new Response(null, { status: 307, headers: { ...cors, location: `${originA}/landed` } });
    if (pathname === '/bounce-to-C') return new Response(null, { status: 302, headers: { ...cors, location: `${C.url.origin}/hop-back-B` } });
    if (pathname === '/bounce-to-C-307') return new Response(null, { status: 307, headers: { ...cors, location: `${C.url.origin}/hop-back-B-307` } });
    if (pathname === '/same-B') return new Response(null, { status: 302, headers: { ...cors, location: `${B.url.origin}/landed-B` } });
    if (pathname === '/landed-B') return new Response('landed-B', { status: 200, headers: cors });
    return new Response('B-ok', { headers: cors });
  }});
  C = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const { pathname } = new URL(req.url);
    hits.C.push(`${req.method} ${pathname}`);
    if (req.method === 'OPTIONS') return new Response(null, { status: 204, headers: cors });
    if (pathname === '/hop-back-B') return new Response(null, { status: 302, headers: { ...cors, location: `${B.url.origin}/landed-B` } });
    if (pathname === '/hop-back-B-307') return new Response(null, { status: 307, headers: { ...cors, location: `${B.url.origin}/landed-B` } });
    return new Response('C-ok', { headers: cors });
  }});
  try {
    const selfSpec = normalized('net.fetch self');
    const mixedSpec = normalized(`net.fetch self\nnet.fetch ${B.url.origin}`);
    const namedASpec = normalized(`net.fetch ${originA}`);
    const namedBSpec = normalized(`net.fetch ${B.url.origin}`);

    await page.goto(`${originA}/`);
    const res = await page.evaluate(async ({ selfSpec, mixedSpec, namedASpec, namedBSpec, originB }) => {
      const { createGrantSet } = await import(`${location.origin}/grant-admission.js`);
      const { request } = await import(`${location.origin}/http-body.js`);
      const self = createGrantSet(selfSpec), mixed = createGrantSet(mixedSpec), namedA = createGrantSet(namedASpec), namedB = createGrantSet(namedBSpec);
      const dec = new TextDecoder();
      const send = async (grantSet, url, bodyBytes = new TextEncoder().encode('hello'), controller = new AbortController()) => {
        const events = [];
        const o = await request({ method: 'POST', url, headers: [], body: '', bodyBytes, stream: true, upload: true, maxResponseBytes: 1024 },
          { grantSet, controllers: new Set(), controller, message: m => events.push([m.event, m.data]) });
        return { kind: o.kind, status: o.status, text: dec.decode(o.body), events, iframes: document.querySelectorAll('iframe').length };
      };
      const self302 = await send(self, `${location.origin}/bounce-302`);
      const self307 = await send(self, `${location.origin}/bounce-307`);
      // Starting under `self` stays on the page origin even when another origin is granted.
      const mixedSelf302 = await send(mixed, `${location.origin}/bounce-302`);
      const same302 = await send(self, `${location.origin}/same-302`);
      const same307 = await send(self, `${location.origin}/same-307`);
      const namedB302 = await send(namedB, `${originB}/bounce-to-C`);
      const namedB307 = await send(namedB, `${originB}/bounce-to-C-307`);
      const namedBSame = await send(namedB, `${originB}/same-B`);
      const big = new Uint8Array(8 << 20).fill(7);
      const earlySelf = await send(self, `${location.origin}/reject-413`, big);
      const earlyNamed = await send(namedA, `${location.origin}/reject-413`, big);
      const preAbortedCtl = new AbortController();
      preAbortedCtl.abort();
      const preAborted = await send(self, `${location.origin}/same-302`, new Uint8Array([1]), preAbortedCtl);
      // Aborting while the transport iframe is still loading sends nothing and removes the iframe.
      const midCtl = new AbortController(), midEvents = [];
      const midPending = request({ method: 'POST', url: `${location.origin}/same-302`, headers: [], body: '', bodyBytes: new Uint8Array([1]), stream: true, upload: true, maxResponseBytes: 1024 },
        { grantSet: self, controllers: new Set(), controller: midCtl, message: m => midEvents.push([m.event, m.data]) });
      midCtl.abort();
      const mid = await midPending;
      const midAborted = { kind: mid.kind, events: midEvents, iframes: document.querySelectorAll('iframe').length };
      return { self302, self307, mixedSelf302, same302, same307, namedB302, namedB307, namedBSame, earlySelf, earlyNamed, preAborted, midAborted };
    }, { selfSpec, mixedSpec, namedASpec, namedBSpec, originB: B.url.origin });

    // Two-redirect cross-origin hops stop BEFORE touching the foreign origin.
    expect([res.self302.kind, res.self302.status, res.self302.iframes]).toEqual([1, 0, 0]);
    expect([res.self307.kind, res.self307.status, res.self307.iframes]).toEqual([1, 0, 0]);
    expect([res.mixedSelf302.kind, res.mixedSelf302.status, res.mixedSelf302.iframes]).toEqual([1, 0, 0]);
    expect(hits.B.filter(h => h.includes('hop-back-A'))).toEqual([]);
    expect([res.namedB302.kind, res.namedB302.status, res.namedB302.iframes]).toEqual([1, 0, 0]);
    expect([res.namedB307.kind, res.namedB307.status, res.namedB307.iframes]).toEqual([1, 0, 0]);
    expect(hits.C).toEqual([]);

    // Granted redirects (302 and 307) still succeed.
    expect([res.same302.kind, res.same302.status, res.same302.text, res.same302.iframes]).toEqual([0, 200, 'GET landed-A', 0]);
    expect([res.same307.kind, res.same307.status, res.same307.text, res.same307.iframes]).toEqual([0, 200, 'POST landed-A', 0]);
    expect([res.namedBSame.kind, res.namedBSame.status, res.namedBSame.text, res.namedBSame.iframes]).toEqual([0, 200, 'landed-B', 0]);

    // Early 413 reply preserves genuine transport progress (never reports all 8 MiB sent).
    for (const r of [res.earlySelf, res.earlyNamed]) {
      expect([r.kind, r.status, r.text, r.iframes]).toEqual([0, 413, 'too large', 0]);
      const progress = r.events.filter(([e]) => e === 'exact:progress').map(([, d]) => JSON.parse(d));
      expect(progress.every(p => p.loaded < (8 << 20))).toBe(true);
    }

    // Aborted uploads (before or during transport setup) send nothing and leak no iframe.
    expect([res.preAborted.kind, res.preAborted.events, res.preAborted.iframes]).toEqual([4, [], 0]);
    expect([res.midAborted.kind, res.midAborted.events, res.midAborted.iframes]).toEqual([4, [], 0]);

    // Works under Trusted Types (`require-trusted-types-for 'script'`) and `frame-src 'none'`.
    for (const path of ['/trusted-types', '/frame-none']) {
      hits.B.length = 0;
      await page.goto(`${originA}${path}`);
      const guarded = await page.evaluate(async spec => {
        const { createGrantSet } = await import(`${location.origin}/grant-admission.js`);
        const { request } = await import(`${location.origin}/http-body.js`);
        const self = createGrantSet(spec), dec = new TextDecoder();
        const send = url => request({ method: 'POST', url, headers: [], body: '', bodyBytes: new Uint8Array([1, 2]), stream: true, upload: true, maxResponseBytes: 1024 },
          { grantSet: self, controllers: new Set() });
        const blocked = await send(`${location.origin}/bounce-302`);
        const ok = await send(`${location.origin}/same-302`);
        return { blocked: [blocked.kind, blocked.status], ok: [ok.kind, ok.status, dec.decode(ok.body)], iframes: document.querySelectorAll('iframe').length };
      }, selfSpec);
      expect(guarded).toEqual({ blocked: [1, 0], ok: [0, 200, 'GET landed-A'], iframes: 0 });
      expect(hits.B).toEqual([]);
    }
  } finally { await browser.close(); rawA.close(); B.stop(true); C.stop(true); }
}, 30000);

test('fetchConnectSrc maps CSP3-expressible fetch grants and refuses lossy approximations', () => {
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch self')), true)).toBe("'self'");
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch self\nnet.fetch https://api.example')), true)).toBe("'self'");
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch self\nnet.fetch https://api.example')), false)).toBe('https://api.example');
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch https://api.example\nnet.fetch http://127.0.0.1:8080\nnet.fetch https://*.cdn.example:8443\nnet.fetch https:')), false))
    .toBe('https://api.example http://127.0.0.1:8080 https://*.cdn.example:8443 https:');
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch https://api.example:443\nnet.fetch http://api.example:80')), false))
    .toBe('https://api.example http://api.example');
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch http://localhost.:8080')), false)).toBe('http://localhost.:8080');
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch http://[::1]:8080')), false)).toBeNull();
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch loopback')), false)).toBeNull();
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch local-network')), false)).toBeNull();
  expect(fetchConnectSrc(createGrantSet(normalized('net.fetch self\nnet.fetch loopback')), true)).toBe("'self'");
  expect(fetchConnectSrc(createGrantSet(normalized('net.websocket wss://ws.example')), false)).toBeNull();
  expect(fetchConnectSrc(createGrantSet(null), false)).toBeNull();
  expect(fetchConnectSrc(createGrantSet(null), true)).toBeNull();
});

function normalized(spec){
  if(sets.has(spec))return sets.get(spec);
  const scratch=mkdtempSync(resolve(tmpdir(),'exact-grants-')),input=resolve(scratch,'grants.txt');writeFileSync(input,spec);
  const result=spawnSync(target,['normalize-grants',input],{cwd:ROOT,encoding:'utf8'});
  rmSync(scratch,{recursive:true});if(result.status!==0)throw new Error(result.stderr||'grant normalizer failed');
  const set=JSON.parse(result.stdout);sets.set(spec,set);return set;
}

function responseAt(url, body, init) {
  return Object.defineProperty(new Response(body, init), 'url', { value: String(url) });
}

// LLP 1153.002 D2: the bake's line for a setting a launch may give is exact2's own; the page admits the set, and the
// line grants nothing there.
test('an env.launch line is admitted as an exact-only line and grants no I/O',()=>{
  const set=createGrantSet(structuredClone(normalized('net.fetch https://api.example\nenv.launch API_BASE_URL')));
  expect(grantError(set)).toBeNull();
  expect(set.entries[1]).toEqual([2,'env.launch API_BASE_URL',null,null]);
});
test('independent HTTP collects only a bounded complete response',async()=>{
  assert.deepEqual(await readBody(new Response('four'),4),new TextEncoder().encode('four'));
  assert.deepEqual(await readBody(new Response(null),4),new Uint8Array());
  for(const limit of [0,-1,1.5,64*1024*1024+1]) await assert.rejects(readBody(new Response('data'),limit),/invalid/);
});
test('an over-limit stream is cancelled before its remainder is collected',async()=>{
  let cancelled=false;
  const stream=new ReadableStream({pull(c){c.enqueue(new Uint8Array(5));},cancel(){cancelled=true;}});
  await assert.rejects(readBody(new Response(stream),4),/exceeds limit/);
  assert.equal(cancelled,true);
});

test('settlement returns after completions and refuses a never-settling request at its deadline', async () => {
  const pending = new Set(), all = () => [...pending];
  const complete = Promise.resolve().then(() => pending.delete(complete));
  pending.add(complete);
  assert.equal(await waitForInflight(all, performance.now() + 1000), true);
  pending.add(new Promise(() => {}));
  assert.equal(await waitForInflight(all, performance.now()), false);
});

test('work the runner let go of stops holding the wait (LLP 1016 D5)', async () => {
  // A hung read, and an answer whose commit forgets it: the hung one is still in flight, no longer counted.
  const inflight = new Set(), counted = new Set(), hung = new Promise(() => {});
  const answer = Promise.resolve().then(() => { counted.delete(hung); inflight.delete(answer); });
  for (const p of [hung, answer]) { inflight.add(p); counted.add(p); }
  assert.equal(await waitForInflight(() => [...inflight].filter(p => counted.has(p)), performance.now() + 1000), true);
  assert.equal(inflight.has(hung), true);
});

test('ordered HTTP defaults to the native ceiling and cancels oversized bodies', async () => {
  assert.deepEqual(await readBody(new Response('four')), new TextEncoder().encode('four'));
  let cancelled = false, pulls = 0;
  const chunk = new Uint8Array(1024 * 1024);
  const stream = new ReadableStream({
    pull(controller) { pulls++; controller.enqueue(chunk); },
    cancel() { cancelled = true; },
  }, { highWaterMark: 0 });
  await assert.rejects(readBody(new Response(stream)), /exceeds limit/);
  assert.equal(cancelled, true);
  assert.equal(pulls, 65);
});

test('the event-stream parser reads lines, fields and cursors as HTML does (LLP 1016.000)', async () => {
  const { eventStream } = await import('./http-body.js');
  const parse = eventStream(1024), enc = (s) => new TextEncoder().encode(s);
  const got = [
    ...parse(enc('﻿: a comment\r')),
    ...parse(enc('\nretry: 10\nevent: progress\nid: 7\ndata: {"a":\r\n')),
    ...parse(enc('data: 1}\r\r')),
    ...parse(enc('data\n\nid\ndata: x\n\n')),
    ...parse(enc('data: no end yet')),
  ];
  assert.deepEqual(got, [
    { event: 'progress', id: '7', data: '{"a":\n1}' },
    { event: '', id: '7', data: '' },
    { event: '', id: '', data: 'x' },
  ]);
  assert.throws(() => eventStream(4)(enc('data: 12345\n')), /ceiling/);
  // A multi-byte character split across reads is one character.
  const split = eventStream(64), bytes = enc('data: é\n\n');
  assert.deepEqual([...split(bytes.slice(0, 7)), ...split(bytes.slice(7))], [{ event: '', id: '', data: 'é' }]);
  // The ceiling counts UTF-8 bytes, as the native parser does (host/executor/src/stream.rs `EventStream`):
  // an event's data as delivered, the line feeds joining its fields included, and any line up to the ceiling and
  // 64 bytes more.
  const accepts = (s) => { try { eventStream(16)(enc(s)); return true; } catch (e) { assert.match(e.message, /ceiling/); return false; } };
  assert.deepEqual([
    `data: ${'é'.repeat(7)}a\n\n`, `data: ${'é'.repeat(8)}\n\n`, `data: ${'語'.repeat(5)}\n\n`, `data: ${'😀'.repeat(4)}\n\n`,
    `data: ${'é'.repeat(4)}\ndata: ${'é'.repeat(4)}\n\n`, `x: ${'語'.repeat(25)}\n`, `x: ${'語'.repeat(26)}\n`,
    `data: ${'é'.repeat(7)}\ndata: a\n\n`, `data: ${'é'.repeat(8)}\ndata:\n\n`,
  ].map(accepts), [true, true, true, true, false, true, false, true, false]);
});

test('the event-stream line ceiling counts a leading BOM before stripping it', async () => {
  const { eventStream } = await import('./http-body.js');
  const enc = s => new TextEncoder().encode(s);
  for (const size of [77, 78]) {
    const bytes = enc(`\ufeff${'a'.repeat(size)}\ndata: ok\n\n`);
    for (const step of [1, bytes.length]) {
      const parse = eventStream(16), out = [];
      const run = () => { for (let i = 0; i < bytes.length; i += step) out.push(...parse(bytes.subarray(i, i + step))); };
      if (size === 77) { run(); assert.deepEqual(out, [{ event: '', id: '', data: 'ok' }]); }
      else assert.throws(run, /ceiling/);
    }
  }
  assert.deepEqual(eventStream(16)(enc('\ufeffdata: ok\n\n')), [{ event: '', id: '', data: 'ok' }]);
});

test('the event-stream line ceiling counts invalid UTF-8 as received bytes', async () => {
  const { eventStream } = await import('./http-body.js');
  const enc = s => new TextEncoder().encode(s);
  for (const size of [30, 79, 80]) {
    const bytes = new Uint8Array([58, ...new Uint8Array(size).fill(0xff), ...enc('\r\ndata: ok\n\n')]);
    for (const step of [1, bytes.length]) {
      const parse = eventStream(16), out = [];
      const run = () => { for (let i = 0; i < bytes.length; i += step) out.push(...parse(bytes.subarray(i, i + step))); };
      if (size <= 79) { run(); assert.deepEqual(out, [{ event: '', id: '', data: 'ok' }]); }
      else assert.throws(run, /ceiling/);
    }
  }
  // Data still counts the decoded replacement characters and the joining LF.
  for (const size of [5, 6]) {
    const parse = eventStream(16), bytes = new Uint8Array([...enc('data: '), ...new Uint8Array(size).fill(0xff), 10, 10]);
    if (size === 5) assert.deepEqual(parse(bytes), [{ event: '', id: '', data: '\ufffd'.repeat(5) }]);
    else assert.throws(() => parse(bytes), /ceiling/);
  }
});

// #771: a line is assembled by slices, so where the reads split it, a CRLF or a surrogate pair cannot matter.
test('the event-stream parser gives the same events however the bytes are split', async () => {
  const { eventStream } = await import('./http-body.js');
  const enc = s => new TextEncoder().encode(s), big = 'x'.repeat(2 << 20);
  const parts = ['data: {"a":1}', '\r\n', '\r', '\n', 'event: é語😀', 'id: 7', 'data:', ': c', 'data: 😀😀', '\uFEFF'];
  let seed = 771;
  const next = n => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
  const corpora = [`data: {"p":"${big}"}\r\n\r\n`];
  for (let k = 0; k < 200; k++) corpora.push(Array.from({ length: 30 }, () => parts[next(parts.length)]).join(''));
  for (const text of corpora) {
    const bytes = enc(text), whole = eventStream(4 << 20)(bytes, true);
    for (const step of text.length > 4096 ? [65536, 65537] : [1, 2, 3, 1 + next(16)]) {
      const parse = eventStream(4 << 20), out = [];
      for (let i = 0; i < bytes.length; i += step) out.push(...parse(bytes.subarray(i, i + step)));
      out.push(...parse(new Uint8Array(), true));
      assert.deepEqual(out, whole, `step ${step}`);
    }
  }
  assert.deepEqual(eventStream(4 << 20)(enc(corpora[0]), true), [{ event: '', id: '', data: `{"p":"${big}"}` }]);
});

// LLP 1016.000 D4: every event, in order; those of one read are one batch,
// each but its last marked `more`.
test('a stream delivers every event of each read as one batch, then its end', async () => {
  const { request } = await import('./http-body.js');
  let push;
  const body = new ReadableStream({ start(c) { push = c; } });
  const sent = [];
  const op = { method: 'GET', url: 'https://example.test/events', headers: [], body: '', stream: true, maxResponseBytes: 64 };
  const done = request(op, {
    grantSet: normalized('net.fetch https://example.test'), controllers: new Set(),
    moduleLoader: { claim: (url, init) => { sent.push(init.headers); return Promise.resolve(responseAt(url, body, { headers: { 'content-type': 'text/event-stream' } })); } },
    message: ({ received, ...m }) => { assert.equal(typeof received, 'number'); sent.push(m); },
  });
  const enc = (s) => new TextEncoder().encode(s);
  const tick = () => new Promise((r) => setTimeout(r, 5));
  await tick();
  push.enqueue(enc('id: 1\ndata: a\n\n'));
  await tick();
  push.enqueue(enc('id: 2\ndata: b\n\nid: 3\ndata: c\n\nid: 4\ndata: d\n\n'));
  await tick();
  push.close();
  const end = await done;
  assert.deepEqual(sent, [
    [['accept', 'text/event-stream']],
    { event: '', id: '1', data: 'a', coalesced: 0 },
    { event: '', id: '2', data: 'b', coalesced: 0, more: true },
    { event: '', id: '3', data: 'c', coalesced: 0, more: true },
    { event: '', id: '4', data: 'd', coalesced: 0 },
  ]);
  assert.equal(end.kind, 1);
  assert.equal(new TextDecoder().decode(end.body), 'the event stream ended');
});

// LLP 1016.000's byte stream: reads that land before the page's next task
// join into one ArrayBuffer; nothing is dropped; the end follows; a read past
// the bound pauses the read until delivery. Without `bytes` (a Rust
// source) the body is the one answer.
test('a TypeScript stream reads a body that is not events as joined bytes, then its end', async () => {
  const { request } = await import('./http-body.js');
  const open = (maxResponseBytes, protocol, sent) => {
    let push;
    const body = new ReadableStream({ start(c) { push = c; } });
    const done = request({ method: 'GET', url: 'https://example.test/screen.avcc', headers: [], body: '', stream: true, maxResponseBytes }, {
      grantSet: normalized('net.fetch https://example.test'), controllers: new Set(), protocol,
      moduleLoader: { claim: url => Promise.resolve(responseAt(url, body, { headers: { 'content-type': 'application/octet-stream' } })) },
      message: (m) => sent.push([...new Uint8Array(m.data)]),
    });
    return { done, push: (bytes) => push.enqueue(new Uint8Array(bytes)), close: () => push.close() };
  };
  const tick = () => new Promise((r) => setTimeout(r, 5));
  const sent = [], s = open(64, { bytes: true }, sent);
  await tick();
  s.push([0, 1]); s.push([2]); s.push([3, 4, 5]);
  await tick();
  s.push([6, 7]);
  await tick();
  s.close();
  const end = await s.done;
  assert.deepEqual(sent, [[0, 1, 2, 3, 4, 5], [6, 7]]);
  assert.equal(new TextDecoder().decode(end.body), 'the byte stream ended');

  const over = [], o = open(8, { bytes: true }, over);
  await tick();
  o.push([1, 1, 1, 1, 1]); o.push([2, 2, 2, 2, 2]);
  o.close();
  const ended = await o.done;
  assert.deepEqual(over, [[1, 1, 1, 1, 1], [2, 2, 2, 2, 2]]);
  assert.equal(ended.kind, 1);

  // One browser read longer than the bound goes in pieces of it, at once.
  const big = [], b = open(8, { bytes: true }, big);
  await tick();
  b.push([0]); b.push([...Array(20).keys()].map(n => n + 1));
  await tick();
  b.close();
  const after = await b.done;
  assert.deepEqual(big, [[0], [1, 2, 3, 4, 5, 6, 7, 8], [9, 10, 11, 12, 13, 14, 15, 16], [17, 18, 19, 20]]);
  assert.equal(new TextDecoder().decode(after.body), 'the byte stream ended');

  const whole = [], w = open(64, undefined, whole);
  await tick();
  w.push([9]); w.close();
  const answer = await w.done;
  assert.deepEqual([whole, answer.status, [...answer.body]], [[], 200, [9]]);
});

test('four MiB through a slow byte drain stays bounded and in order', async () => {
  for (const bound of [1048576, 32768]) {
    const expected = Uint8Array.from({ length: 4 << 20 }, (_, i) => i % 251), got = [];
    let at = 0, waiting = 0, peak = 0, pulls = 0;
    const body = new ReadableStream({ pull(c) {
      pulls++;
      if (at === expected.length) return c.close();
      // Include a read larger than the bound, which only browsers can return.
      const end = Math.min(at + 1500000, expected.length);
      c.enqueue(expected.subarray(at, end)); at = end;
    } }, { highWaterMark: 0 });
    const end = await request({ method: 'GET', url: 'https://example.test/bytes', headers: [], stream: true, maxResponseBytes: bound }, {
      grantSet: normalized('net.fetch https://example.test'), controllers: new Set(), protocol: { bytes: true },
      moduleLoader: { claim: url => Promise.resolve(responseAt(url, body)) },
      message: async m => {
        waiting += m.data.byteLength; peak = Math.max(peak, waiting);
        assert.ok(waiting <= bound);
        const before = pulls;
        await new Promise(resolve => setTimeout(resolve, 0));
        assert.equal(pulls, before, 'no pull while delivery waits');
        got.push(new Uint8Array(m.data)); waiting -= m.data.byteLength;
      },
    });
    const actual = new Uint8Array(got.reduce((n, p) => n + p.length, 0));
    let offset = 0;
    for (const p of got) { actual.set(p, offset); offset += p.length; }
    assert.deepEqual(actual, expected);
    assert.ok(peak <= bound);
    assert.equal(end.kind, 1);
  }
});

test('abort releases a byte reader waiting for delivery', async () => {
  const controller = new AbortController(), { promise: entered, resolve: enter } = Promise.withResolvers();
  let cancelled = false, calls = 0;
  const body = new ReadableStream({ pull(c) { c.enqueue(new Uint8Array(16)); }, cancel() { cancelled = true; } }, { highWaterMark: 0 });
  const done = request({ method: 'GET', url: 'https://example.test/bytes', headers: [], stream: true, maxResponseBytes: 8 }, {
    grantSet: normalized('net.fetch https://example.test'), controllers: new Set(), controller, protocol: { bytes: true },
    moduleLoader: { claim: url => Promise.resolve(responseAt(url, body)) },
    message: () => { calls++; enter(); return new Promise(() => {}); },
  });
  await entered;
  controller.abort(); // Forgetting a source and retiring its host use this same signal.
  assert.equal((await done).kind, 4);
  assert.equal(cancelled, true);
  assert.equal(calls, 1);
});

// A local WebSocket peer (LLP 1069.004 slice 3): `/three` sends `a`, then at
// each `next('/three')` `b c d` in one write, then a close; `/binary` a binary
// frame; `/hold` one message, then waits for the client to go.
async function socketPeer() {
  const { createServer } = await import('node:http');
  const { createHash } = await import('node:crypto');
  const frame = (op, payload) => Buffer.concat([Buffer.from([0x80 | op, payload.length]), payload]);
  const gone = [], closing = new Map(), steps = new Map();
  const server = createServer((_, res) => res.end());
  server.on('upgrade', (req, socket) => {
    const accept = createHash('sha1').update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    socket.on('close', () => { gone.push(req.url); closing.get(req.url)?.(); });
    socket.on('error', () => {});
    // The client's close: answer it and hang up (a server's half of the handshake).
    socket.on('data', (d) => { if ((d[0] & 0x0f) === 8) socket.end(frame(8, Buffer.from([0x03, 0xe8]))); });
    if (req.url === '/binary') return socket.write(frame(2, Buffer.from([1, 2, 3])));
    if (req.url === '/hold') return socket.write(frame(1, Buffer.from('held')));
    socket.write(frame(1, Buffer.from('a')));
    steps.set(req.url, [() => socket.write(Buffer.concat(['b', 'c', 'd'].map((s) => frame(1, Buffer.from(s))))), () => socket.write(frame(8, Buffer.from([0x03, 0xe8])))]);
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  // `closed(path)`: once the socket of the request for `path` has closed
  const closed = path => gone.includes(path) ? Promise.resolve() : new Promise((ok) => closing.set(path, ok));
  return { url: `ws://127.0.0.1:${server.address().port}`, closed, next: path => steps.get(path).shift()(), close: () => server.close() };
}

test('a socket delivers every text message, a burst as one batch, then its close (LLP 1069.004)', async () => {
  const { request } = await import('./http-body.js');
  const peer = await socketPeer();
  const open = (path, sent, controller = new AbortController()) => request(
    { method: 'GET', url: `${peer.url}${path}`, headers: [], body: '', stream: true, maxResponseBytes: 64 },
    { grantSet: normalized(`net.websocket ${peer.url}`), controllers: new Set(), controller, message: (m) => sent.push(m) },
  );
  const text = (r) => new TextDecoder().decode(r.body);
  try {
    // The burst once `a` is delivered, and the close once `d` is, so that neither arrives with what came before
    const sent = [];
    const end = await open('/three', { push: ({ received, ...m }) => { sent.push(m); if (m.data === 'a' || m.data === 'd') peer.next('/three'); } });
    assert.deepEqual(sent[0], { event: '', id: '', data: 'a', coalesced: 0, protocol: '' });
    assert.deepEqual(sent.map(m => [m.data, m.coalesced, !!m.more]), [['a', 0, false], ['b', 0, true], ['c', 0, true], ['d', 0, false]], 'every message, in order');
    assert.deepEqual([end.kind, text(end)], [1, 'the socket closed (1000)']);
    const binary = await open('/binary', []);
    assert.deepEqual([binary.kind, text(binary)], [2, "a binary message: a socket's messages are text"]);
    // Letting the ticket go aborts it, and the far side sees the socket close.
    const controller = new AbortController();
    const { promise: heard, resolve: hear } = Promise.withResolvers();
    const done = open('/hold', { push: hear }, controller);
    await heard;
    controller.abort();
    assert.equal((await done).kind, 4);
    await peer.closed('/hold');
  } finally { peer.close(); }
}, 30_000); // hang bound

// The JS target's stream (`streamed`, LLP 1016.000): a source's request run
// as the wasm host runs it, so a socket is admitted by `net.websocket` alone
// and a `net.fetch` grant does not open one (the web module's fetch
// refused a socket as `net.fetch`, x2apps dash diary).
test('the JS target opens a socket under net.websocket, never net.fetch', async () => {
  const { streamed } = await import('./http-body.js');
  const peer = await socketPeer();
  const text = (r) => new TextDecoder().decode(r.body);
  try {
    const sent = [];
    const end = await streamed({ method: 'GET', url: `${peer.url}/three`, headers: [], maxResponseBytes: 64, origin: 'app' }, normalized(`net.websocket ${peer.url}`), ({ received, ...m }) => { sent.push(m); if (m.data === 'a' || m.data === 'd') peer.next('/three'); }, new AbortController());
    assert.deepEqual(sent[0], { event: '', id: '', data: 'a', coalesced: 0, protocol: '' });
    assert.deepEqual([end.kind, text(end)], [1, 'the socket closed (1000)']);
    const refused = await streamed({ url: `${peer.url}/three`, maxResponseBytes: 64 }, normalized(`net.fetch ${peer.url.replace('ws:', 'http:')}`), () => {}, new AbortController());
    assert.deepEqual([refused.kind, text(refused)], [2, "outside the app's grants (net.websocket)"]);
  } finally { peer.close(); }
});

test('a source-scoped POST can return through an app-granted middle origin', async () => {
  const hops = [], finals = [];
  const final = Bun.serve({ port: 0, async fetch(req) { finals.push([req.method, await req.text()]); return new Response('accepted'); } });
  const middle = Bun.serve({ port: 0, async fetch(req) { hops.push([req.method, await req.text()]); return new Response(null, { status: 307, headers: { location: `${final.url}finish` } }); } });
  const origin = Bun.serve({ port: 0, fetch() { return new Response(null, { status: 307, headers: { location: `${middle.url}middle` } }); } });
  const app = normalized(`net.fetch ${origin.url.origin}\nnet.fetch ${middle.url.origin}\nnet.fetch ${final.url.origin}`);
  const scope = `net.fetch ${origin.url.origin}\nnet.fetch ${final.url.origin}`;
  const js = createRequestExecutor('test.app', app, response => response.arrayBuffer());
  try {
    for (const run of [
      () => request({ method: 'POST', url: `${origin.url}start`, headers: [], body: btoa('payload'), scope }, { grantSet: app, controllers: new Set(), moduleLoader: null }),
      () => js({ method: 'POST', url: `${origin.url}start`, headers: [], raw: 'payload', scope, origin: 'app' }),
    ]) {
      const result = await run();
      expect([result.failed ?? result.kind ?? 0, new TextDecoder().decode(result.body)]).toEqual([0, 'accepted']);
    }
    expect([hops, finals]).toEqual([[['POST', 'payload'], ['POST', 'payload']], [['POST', 'payload'], ['POST', 'payload']]]);
  } finally { origin.stop(true); middle.stop(true); final.stop(true); }
});

test('the wasm early GET follows a return chain and is claimed at the granted final URL', async () => {
  globalThis.exact ??= {};
  const { claim, fetchEarly } = await import('./module-glue.js');
  let middleHits = 0, finalHits = 0;
  const final = Bun.serve({ port: 0, fetch() { finalHits++; return new Response('accepted'); } });
  const middle = Bun.serve({ port: 0, fetch() { middleHits++; return new Response(null, { status: 307, headers: { location: `${final.url}finish` } }); } });
  const origin = Bun.serve({ port: 0, fetch() { return new Response(null, { status: 307, headers: { location: `${middle.url}middle` } }); } });
  const app = normalized(`net.fetch ${origin.url.origin}\nnet.fetch ${middle.url.origin}\nnet.fetch ${final.url.origin}`);
  const scope = `net.fetch ${origin.url.origin}\nnet.fetch ${final.url.origin}`;
  try {
    const op = { method: 'GET', url: `${origin.url}start`, headers: [], scope };
    const source = scopedGrantSet(app, scope);
    for (const cache of ['no-store', 'reload', 'no-cache', 'force-cache', 'only-if-cached'])
      expect(fetchEarly({ ...op, cache }, source)).toBe(null);
    expect(fetchEarly(op, source)).toBeFunction();
    const response = await request(op, { grantSet: app, controllers: new Set(), moduleLoader: { claim } });
    expect([response.kind, new TextDecoder().decode(response.body), middleHits, finalHits]).toEqual([0, 'accepted', 1, 1]);
  } finally { origin.stop(true); middle.stop(true); final.stop(true); }
});

test('a tool\'s request to the local network from a public page waits for the person, sent by neither path (LLP 1133.036 D6)', async () => {
  globalThis.exact ??= {};
  const { fetchEarly } = await import('./module-glue.js');
  const was = globalThis.location, sent = [], real = globalThis.fetch;
  let hits = 0;
  const light = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch() { hits++; return new Response('{}'); } });
  globalThis.location = { hostname: 'lights.example', origin: 'https://lights.example', href: 'https://lights.example/' };
  globalThis.fetch = (url, init) => { sent.push(String(url)); return real(url, init); };
  try {
    const set = normalized('device.local-network lanPurpose\nnet.fetch local-network development');
    const host = { grantSet: set, controllers: new Set(), moduleLoader: null };
    const lan = { method: 'GET', url: 'http://192.168.1.40/json/si', headers: [], origin: 'tool', reachState: 'prompt' };
    expect(fetchEarly(lan, set)).toBe(null);
    const refused = await request(lan, host);
    expect([refused.kind, new TextDecoder().decode(refused.body)]).toEqual([2, 'NotAllowedError: person-required']);
    const denied = await request({ ...lan, url: `${light.url}json/si`, reachState: 'denied' }, host);
    expect([denied.kind, new TextDecoder().decode(denied.body)]).toEqual([2, 'NotAllowedError: local network access is denied']);
    const socket = await request({ ...lan, url: `ws://127.0.0.1:${light.port}/`, stream: true }, { ...host, grantSet: normalized('device.local-network lanPurpose\nnet.websocket local-network development') });
    expect(new TextDecoder().decode(socket.body)).toBe('NotAllowedError: person-required');
    expect([sent, hits]).toEqual([[], 0]);
    // The app's own reach is the ask, and goes.
    const own = await request({ method: 'GET', url: `${light.url}json/si`, headers: [] }, host);
    expect([own.kind, own.status, hits]).toEqual([0, 200, 1]);
  } finally { light.stop(true); globalThis.fetch = real; globalThis.location = was; }
});

test('a scheme line admits every origin of its scheme, and a request names the line that admitted it', async () => {
  const set = normalized('net.fetch https://api.example\nnet.fetch http:\nnet.websocket wss://feed.example\nnet.websocket ws:');
  expect([
    admittingGrant(set, 'http://127.0.0.1:49152/x', 'fetch'), admittingGrant(set, 'https://api.example/x', 'fetch'),
    admittingGrant(set, 'ws://laptop.tailnet.ts.net:3773/ws', 'websocket'), admittingGrant(set, 'wss://feed.example/s', 'websocket'),
    admittingGrant(set, 'https://other.example/x', 'fetch'), admittingGrant(set, 'wss://other.example/s', 'websocket'),
  ]).toEqual(['net.fetch http:', 'net.fetch https://api.example', 'net.websocket ws:', 'net.websocket wss://feed.example', null, null]);
  const controller = new AbortController();
  const refused = await request({ method: 'GET', url: 'wss://other.example/s', headers: [], stream: true }, { grantSet: set, controllers: new Set(), controller });
  expect([refused.kind, new TextDecoder().decode(refused.body), controller.grant]).toEqual([2, "outside the app's grants (net.websocket)", undefined]);
  const admitted = new AbortController();
  const unreachable = await request({ method: 'GET', url: 'http://127.0.0.1:1/events', headers: [], stream: true }, { grantSet: set, controllers: new Set(), controller: admitted });
  expect([unreachable.kind, admitted.grant]).toEqual([1, 'net.fetch http:']);
});

// LLP 1016.000 D8: a long poll against a stand-in. Each request takes the
// next answer in the queue; `hold` keeps it open until the client lets go.
function standIn(answers) {
  const asked = [], held = [];
  let open = 0, most = 0;
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(req) {
    asked.push(new URL(req.url).search); open++; most = Math.max(most, open);
    try {
      const a = answers.shift() ?? 'hold';
      if (a === 'hold') return await new Promise((resolve) => { held.push(req); req.signal.addEventListener('abort', () => resolve(new Response('', { status: 204 }))); });
      return new Response(a.body ?? null, { status: a.status ?? 200, headers: a.headers ?? { 'content-type': 'application/json' } });
    } finally { open--; }
  } });
  return { server, asked, held, most: () => most, origin: `http://127.0.0.1:${server.port}` };
}
function longPoll(s, controller, sent, poll = {}, extra = {}) {
  const op = { method: 'GET', url: `${s.origin}/changes?since=0&wait=25`, headers: [], body: '', stream: true, maxResponseBytes: 64, longPoll: { cursor: 'since', from: 'seq', sameCursorEvent: false, ...poll }, ...extra };
  // Each reply is counted (`replied`); one that is no event (`exact:reply`) is no message here.
  controller.replies = 0; controller.replied = () => controller.replies++;
  return request(op, { grantSet: normalized(`net.fetch ${s.origin}`), controllers: new Set(), controller, message: (m) => { if (m.event === 'exact:reply') controller.markers = (controller.markers ?? 0) + 1; else sent.push(m); } });
}
const until = async (ok) => { const end = performance.now() + 5000; while (!ok()) { if (performance.now() > end) throw new Error('timed out'); await new Promise((r) => setTimeout(r, 5)); } };

test('a long poll delivers each reply with its cursor, asks again with it, and heartbeats deliver nothing', async () => {
  const s = standIn([
    { body: '{"seq":1,"c":["a"]}' }, { status: 204 }, { body: ' ' }, { body: '{"seq":1,"c":[]}' }, { status: 304 },
    { body: '{"seq":2}' }, { body: '{"seq":"x3"}' },
  ]);
  const controller = new AbortController(), sent = [], started = performance.now();
  longPollTiming.heartbeatMs = 40;
  const done = longPoll(s, controller, sent);
  await until(() => s.held.length === 1);
  // Four heartbeats answered at once, each asked again no sooner than the floor.
  assert.ok(performance.now() - started >= 4 * 40);
  longPollTiming.heartbeatMs = 1000;
  assert.deepEqual(sent.map((m) => m.id), ['1', '2', 'x3']);
  assert.equal(sent[0].data, '{"seq":1,"c":["a"]}');
  assert.deepEqual(s.asked, ['?since=0&wait=25', ...Array(5).fill('?since=1&wait=25'), '?since=2&wait=25', '?since=x3&wait=25']);
  assert.equal(s.most(), 1, 'one request at a time');
  assert.equal(controller.markers, 4, 'each heartbeat a reply that is no event');
  assert.equal(controller.replies, 7, 'every reply counted');
  controller.abort();
  const end = await done;
  assert.equal(end.kind, 4);
  await until(() => s.held[0].signal.aborted);
  s.server.stop(true);
});

test('under sameCursor "event" a reply with the cursor asked with is delivered', async () => {
  const s = standIn([{ body: '{"seq":1,"n":1}' }, { body: '{"seq":1,"n":2}' }]);
  const controller = new AbortController(), sent = [];
  const done = longPoll(s, controller, sent, { sameCursorEvent: true });
  await until(() => s.held.length === 1);
  assert.deepEqual(sent.map((m) => m.data), ['{"seq":1,"n":1}', '{"seq":1,"n":2}']);
  controller.abort(); await done; s.server.stop(true);
});

test('a long poll waits out Retry-After, shows retrying, and a drop ends the wait', async () => {
  const s = standIn([{ status: 503, headers: { 'retry-after': '0' } }, { body: '{"seq":5}' }, { status: 429, headers: { 'retry-after': '30' } }]);
  const controller = new AbortController(), sent = [];
  const done = longPoll(s, controller, sent);
  await until(() => controller.retrying?.error === 'HTTP 429');
  assert.deepEqual(sent.map((m) => m.id), ['5']);
  assert.equal(controller.retrying.attempt, 1, 'the 2xx reset the count');
  assert.equal(controller.retrying.error, 'HTTP 429');
  assert.ok(controller.retrying.at - performance.now() > 25000);
  const dropped = performance.now();
  controller.abort();
  assert.equal((await done).kind, 4);
  assert.ok(performance.now() - dropped < 1000, 'the wait ended with the drop');
  assert.equal(controller.retrying, undefined);
  assert.equal(s.asked.length, 3, 'not asked again');
  s.server.stop(true);
});

test('a long poll sets its cursor where it is, or appends it, and keeps every other parameter as written', async () => {
  // As the native hosts' `with_query_value` does (host/executor/src/longpoll.rs): the value is
  // %XX outside the unreserved set, and no other pair is re-serialised as a form.
  const cases = [
    ['?wait=25&path=/a/b&tags=x,y&q=hello%20world&flag', 'a b', '?wait=25&path=/a/b&tags=x,y&q=hello%20world&flag&since=a%20b'],
    ['?since=0&wait=25&since=1', "7!'()*", '?since=7%21%27%28%29%2A&wait=25'],
    ['?%73ince=0&wait=25', '-_.~', '?since=-_.~&wait=25'],
    // Empty fields stay, and a name that begins with U+FEFF is not the cursor's.
    ['?&wait=25&&flag&since=0&', '1', '?&wait=25&&flag&since=1&'],
    ['?%EF%BB%BFsince=0&since=0', '1', '?%EF%BB%BFsince=0&since=1'],
    ['?%EF%BB%BFsince=0&since=0', '1', '?%EF%BB%BFsince=1&since=0', '\uFEFFsince'],
    ['?wait=25&', '1', '?wait=25&&since=1'],
  ];
  for (const [query, next, expected, cursor = 'since'] of cases) {
    const s = standIn([{ body: JSON.stringify({ seq: next }) }]);
    const controller = new AbortController(), sent = [];
    const done = longPoll(s, controller, sent, { cursor }, { url: `${s.origin}/changes${query}`, maxResponseBytes: 256 });
    await until(() => s.held.length === 1);
    assert.deepEqual(s.asked, [query, expected]);
    controller.abort(); await done; s.server.stop(true);
  }
});

test('what is not a poll reply ends a long poll, and only a bodiless GET is one', async () => {
  const cases = [
    [{ status: 404, body: 'gone', headers: {} }, (e) => e.kind === 0 && e.status === 404],
    [{ body: 'not json', headers: {} }, (e) => e.kind === 0 && e.status === 200],
    [{ body: '{"other":1}' }, (e) => e.kind === 0 && e.status === 200],
    [{ body: '[1,2]' }, (e) => e.kind === 0 && e.status === 200],
    [{ body: 'data: 1\n\n', headers: { 'content-type': 'text/event-stream' } }, (e) => e.kind === 2 && /event stream/.test(new TextDecoder().decode(e.body))],
    [{ body: `{"seq":1,"pad":"${'.'.repeat(80)}"}` }, (e) => e.kind === 2],
  ];
  for (const [answer, ok] of cases) {
    const s = standIn([answer]);
    const end = await longPoll(s, new AbortController(), []);
    assert.ok(ok(end), JSON.stringify({ answer, end: { ...end, body: new TextDecoder().decode(end.body) } }));
    s.server.stop(true);
  }
  const s = standIn([]);
  const post = await longPoll(s, new AbortController(), [], {}, { method: 'POST', body: btoa('x') });
  assert.equal(post.kind, 2);
  assert.match(new TextDecoder().decode(post.body), /a GET with no body/);
  assert.equal(s.asked.length, 0);
  s.server.stop(true);
});

test('a retry asks no sooner than the floor, a busy body is never read, and a cursor no host carries ends the poll', async () => {
  longPollTiming.heartbeatMs = 40;
  try {
    const s = standIn([{ status: 503, headers: { 'retry-after': '0' }, body: 'x'.repeat(100000) }, { status: 429, headers: { 'retry-after': 'Sun, 06 Nov 1994 08:49:37 GMT' } }, { body: '{"seq":9}' }]);
    const controller = new AbortController(), sent = [], started = performance.now();
    const done = longPoll(s, controller, sent);
    await until(() => sent.length === 1);
    assert.ok(performance.now() - started >= 80);
    assert.equal(controller.markers, 2);
    controller.abort(); await done; s.server.stop(true);
    for (const body of ['{"seq":9007199254740993}', '{"seq":"a\\nb"}', '{"seq":1.5}', '{"seq":"\\ud800"}']) {
      const t = standIn([{ body }]);
      const end = await longPoll(t, new AbortController(), []);
      assert.equal(end.kind, 2, body);
      t.server.stop(true);
    }
    // A long poll refused before anything is sent: a socket's URL, a bad `from`.
    const r = standIn([]);
    const ws = await request({ method: 'GET', url: r.origin.replace('http', 'ws'), headers: [], body: '', stream: true, longPoll: { cursor: 'since', from: 'seq', sameCursorEvent: false } }, { grantSet: normalized(`net.fetch ${r.origin}\nnet.websocket ${r.origin.replace('http', 'ws')}`), controllers: new Set(), controller: new AbortController() });
    assert.match(new TextDecoder().decode(ws.body), /HTTP, not a WebSocket/);
    // (an http URL with no `//` is refused, as natively)
    const { longPollRefusal } = await import('./http-body.js');
    assert.match(longPollRefusal({ url: 'https:example.test/changes', stream: true, longPoll: { cursor: 'since', from: 'seq', sameCursorEvent: false } }, 'GET', ''), /HTTP, not a WebSocket/);
    const plain = await longPoll(r, new AbortController(), [], {}, { stream: false });
    assert.match(new TextDecoder().decode(plain.body), /a stream's/);
    const deep = await longPoll(r, new AbortController(), [], { from: 'a.b.c' });
    assert.match(new TextDecoder().decode(deep.body), /exactLongPoll.from/);
    assert.equal(r.asked.length, 0);
    r.server.stop(true);
  } finally { longPollTiming.heartbeatMs = 1000; }
});

// LLP 1016.000, an upload (D10): Fetch tells no bytes
// sent, so the page sends it by XMLHttpRequest. Each `upload` progress event is
// a message of the bytes sent; the reply, any status, read whole within the
// ceiling, is the outcome; nothing asks for events. A redirect out of the
// grants, an abort and the deadline end it as a fetch's would.
test('an upload goes by XMLHttpRequest: its bytes sent are messages, its reply the outcome', async () => {
  const made = [];
  class Xhr {
    constructor() { this.upload = {}; this.headers = []; made.push(this); }
    open(method, url) { this.method = method; this.url = url; }
    setRequestHeader(name, value) { this.headers.push([name, value]); }
    send(body) { this.body = body; }
    abort() { this.onabort?.(); }
    getAllResponseHeaders() { return 'content-type: application/json\r\n'; }
    answer(status, text, url = this.url) { this.status = status; this.response = new TextEncoder().encode(text).buffer; this.responseURL = url; this.onload(); }
  }
  const saved = globalThis.XMLHttpRequest;
  globalThis.XMLHttpRequest = Xhr;
  try {
    const tick = () => new Promise((r) => setTimeout(r, 5)), decode = (o) => new TextDecoder().decode(o.body);
    const host = (sent, controller = new AbortController()) => ({ grantSet: normalized('net.fetch https://example.test'), controllers: new Set(), controller, message: (m) => sent.push([m.event, m.data]) });
    const op = { method: 'POST', url: 'https://example.test/upload', headers: [['content-type', 'image/png']], body: btoa('\x89PNG\r\n\x1a\n'), stream: true, upload: true, maxResponseBytes: 64 };
    const sent = [], context = host(sent);
    // Cache-only uploads fail before constructing an XHR or announcing the send.
    const cached = await request({ ...op, cache: 'only-if-cached' }, context);
    assert.deepEqual([cached.kind, made.length, sent, context.controllers.size], [1, 0, [], 0]);
    const done = request(op, context);
    await tick();
    const xhr = made[0];
    assert.deepEqual([xhr.method, xhr.url, xhr.headers, [...xhr.body]], ['POST', op.url, [['content-type', 'image/png']], [137, 80, 78, 71, 13, 10, 26, 10]]);
    xhr.upload.onprogress({ lengthComputable: true, loaded: 4, total: 8 });
    xhr.upload.onprogress({ lengthComputable: true, loaded: 8, total: 8 });
    xhr.answer(201, '{"id":"a1"}');
    const end = await done;
    // Its start, just before it went out, then its bytes sent (LLP 1016.000 D10).
    assert.deepEqual(sent, [['exact:sending', ''], ['exact:progress', '{"loaded":4,"total":8}'], ['exact:progress', '{"loaded":8,"total":8}']]);
    assert.deepEqual([end.kind, end.status, end.headers, decode(end)], [0, 201, 'content-type: application/json', '{"id":"a1"}']);

    const away = request(op, host([]));
    await tick();
    made[1].answer(200, 'ok', 'https://other.example/landed');
    const left = await away;
    assert.deepEqual([left.kind, decode(left)], [2, "outside the app's grants (net.fetch): redirected to https://other.example"]);

    const big = request(op, host([]));
    await tick();
    made[2].answer(200, 'x'.repeat(65));
    assert.deepEqual([(await big).kind, decode(await big)], [2, 'HTTP response exceeds limit']);

    const controller = new AbortController(), aborted = request(op, host([], controller));
    await tick();
    controller.abort();
    assert.equal((await aborted).kind, 4);

    const late = await request({ ...op, timeoutMs: 20 }, host([]));
    assert.deepEqual([late.kind, decode(late)], [10, 'the request timed out after 20 ms']);
  } finally { globalThis.XMLHttpRequest = saved; }
});

test('a render upload keeps HTTP error replies and enforces its byte ceiling, abort and deadline', async () => {
  const saved = { fetch: globalThis.fetch, render: Object.getOwnPropertyDescriptor(globalThis, '__exactRender') };
  globalThis.__exactRender = true;
  const grantSet = normalized('net.fetch https://example.test'), controllers = new Set(), sent = [];
  const op = { method: 'POST', url: 'https://example.test/upload', headers: [], body: btoa('ab'), stream: true, upload: true, maxResponseBytes: 4 };
  const host = { grantSet, controllers, message: m => sent.push([m.event, m.data]) };
  const decode = o => new TextDecoder().decode(o.body);
  try {
    globalThis.fetch = async (_url, init) => {
      expect([...init.body]).toEqual([97, 98]);
      expect(init.redirect).toBe('follow');
      return responseAt(_url, 'busy', { status: 503 });
    };
    const reply = await request(op, host);
    expect([reply.kind, reply.status, decode(reply)]).toEqual([0, 503, 'busy']);
    expect(sent).toEqual([['exact:sending', ''], ['exact:progress', '{"loaded":2,"total":2}']]);
    sent.length = 0;
    globalThis.fetch = async url => responseAt(url, 'large');
    const large = await request({ ...op, body: '' }, host);
    expect([large.kind, decode(large)]).toEqual([2, 'HTTP response exceeds limit']);
    expect(sent).toEqual([['exact:sending', '']]);

    let started = Promise.withResolvers();
    globalThis.fetch = (_url, { signal }) => new Promise((_, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), { once: true });
      started.resolve();
    });
    const controller = new AbortController(), aborted = request(op, { ...host, controller });
    await started.promise;
    controller.abort();
    const stopped = await aborted;
    expect([stopped.kind, decode(stopped)]).toEqual([4, 'request aborted']);
    const deadline = new AbortController(), timeout = spyOn(AbortSignal, 'timeout').mockReturnValueOnce(deadline.signal);
    try {
      started = Promise.withResolvers();
      const waiting = request({ ...op, timeoutMs: 20 }, host);
      await started.promise;
      expect(timeout).toHaveBeenCalledWith(20);
      deadline.abort(new DOMException('The operation timed out.', 'TimeoutError'));
      const late = await waiting;
      expect([late.kind, decode(late)]).toEqual([10, 'the request timed out after 20 ms']);
    } finally { timeout.mockRestore(); }
    expect(controllers.size).toBe(0);
  } finally {
    globalThis.fetch = saved.fetch;
    if (saved.render) Object.defineProperty(globalThis, '__exactRender', saved.render); else delete globalThis.__exactRender;
  }
});

test('wasm batch stream idle timeouts end as kind 10 and invalid deadlines refuse as kind 2', async () => {
  const bodies = new Set();
  const peer = Bun.serve({
    hostname: '127.0.0.1', port: 0, idleTimeout: 0,
    fetch(req, server) {
      const path = new URL(req.url).pathname;
      if (path === '/events') {
        const stream = new ReadableStream({ start(c) { bodies.add(() => { try { c.close(); } catch {} }); } });
        return new Response(stream, { headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-store' } });
      }
      return server.upgrade(req) ? undefined : new Response('no', { status: 404 });
    },
    websocket: { message() {} },
  });
  const httpOrigin = `http://127.0.0.1:${peer.port}`, wsOrigin = `ws://127.0.0.1:${peer.port}`;
  const grantSet = normalized(`net.fetch ${httpOrigin}\nnet.websocket ${wsOrigin}`);
  const decode = o => new TextDecoder().decode(o.body);
  try {
    for (const url of [`${httpOrigin}/events`, `${wsOrigin}/ws`]) {
      const out = await request(
        { op: 'request', ticket: 1, method: 'GET', url, headers: [], body: '', stream: true, idleTimeoutMs: 100 },
        { grantSet, controllers: new Set() },
      );
      expect([out.kind, decode(out)]).toEqual([10, 'nothing arrived for 100 ms']);
    }
    for (const [op, why] of [
      [{ method: 'GET', url: `${httpOrigin}/events`, headers: [], stream: true, timeoutMs: 500 }, 'a stream has no timeout'],
      [{ method: 'GET', url: 'http://[', headers: [], stream: true, timeoutMs: 5000 }, 'a stream has no timeout'],
      [{ method: 'GET', url: 'http://[', headers: [], stream: true, idleTimeoutMs: 0 }, 'an idle timeout must be 1 to 3600000 ms'],
      [{ method: 'GET', url: `${wsOrigin}/ws`, headers: [], stream: true, timeoutMs: 500 }, 'a stream has no timeout'],
      [{ method: 'GET', url: 'exact-native:', headers: [], timeoutMs: 500 }, 'only HTTP takes a timeout'],
      [{ method: 'GET', url: `${httpOrigin}/plain`, headers: [], timeoutMs: 0 }, 'a request timeout must be 1 to 3600000 ms'],
      [{ method: 'GET', url: `${httpOrigin}/plain`, headers: [], idleTimeoutMs: 500 }, 'only a WebSocket, event or byte stream takes an idle timeout'],
      [{ method: 'GET', url: `${httpOrigin}/events`, headers: [], stream: true, idleTimeoutMs: 0 }, 'an idle timeout must be 1 to 3600000 ms'],
      [{ method: 'GET', url: 'ftp://example.test/x', headers: [], stream: true, idleTimeoutMs: 500 }, 'only a WebSocket, event or byte stream takes an idle timeout'],
    ]) {
      const out = await request(op, { grantSet, controllers: new Set() });
      expect([out.kind, decode(out)]).toEqual([2, why]);
    }
    // RFC 3986 scheme check: a colon in a relative path or query is not a URL scheme.
    for (const url of ['/events/12:30', '/events?at=12:30', 'events/12:30', 'http://example.test/12:30', 'HTTPS://example.test/x', 'ws://example.test/s', 'WSS://example.test/s']) {
      expect(timeoutRefusal({ stream: true, url, idleTimeoutMs: 500 }), url).toBeNull();
    }
    for (const url of ['ftp://example.test/x', 'exact-native:', 'data:text/plain,x']) {
      expect(timeoutRefusal({ stream: true, url, idleTimeoutMs: 500 }), url).toBe('only a WebSocket, event or byte stream takes an idle timeout');
    }
    const exec = createRequestExecutor('test.deadlines', grantSet);
    for (const [req, why] of [
      [{ method: 'GET', url: `${httpOrigin}/plain`, headers: [], timeoutMs: 0 }, 'a request timeout must be 1 to 3600000 ms'],
      [{ method: 'GET', url: `${httpOrigin}/plain`, headers: [], timeoutMs: 3600001 }, 'a request timeout must be 1 to 3600000 ms'],
      [{ method: 'GET', url: `${httpOrigin}/plain`, headers: [], idleTimeoutMs: 500 }, 'only a WebSocket, event or byte stream takes an idle timeout'],
      [{ storage: '{}', timeoutMs: 500 }, 'only HTTP takes a timeout'],
      [{ canvas: { surface: 's', path: 'app:/a.png' }, timeoutMs: 500 }, 'only HTTP takes a timeout'],
      [{ surface: { kind: 7, name: 's' }, timeoutMs: 500 }, 'only HTTP takes a timeout'],
      [{ surface: { kind: 8, name: 's' }, idleTimeoutMs: 500 }, 'only a WebSocket, event or byte stream takes an idle timeout'],
      [{ method: 'GET', url: 'exact-native:', headers: [], timeoutMs: 500 }, 'only HTTP takes a timeout'],
      [{ method: 'POST', url: 'exact-share-ack:', headers: [], body: '{}', timeoutMs: 500 }, 'only HTTP takes a timeout'],
    ]) {
      expect(await exec(req)).toEqual({ failed: 2, message: why });
    }
  } finally {
    bodies.forEach(end => end());
    peer.stop(true);
  }
});

test('real-time stream idle timeouts reset on activity and follow host timers, not the virtual clock', async () => {
  const saved = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, fetch: globalThis.fetch, WebSocket: globalThis.WebSocket };
  const timers = new Map();
  let nextId = 1, lastSocket = null, sseStream = null, releaseHead = null;
  const encode = s => new TextEncoder().encode(s);
  const decode = o => new TextDecoder().decode(o.body);
  const idleIds = () => [...timers.entries()].filter(([, t]) => t.ms === 500).map(([id]) => id);
  const flushZero = () => {
    for (const [id, { fn, ms }] of [...timers]) { if (ms === 0) { timers.delete(id); fn(); } }
  };
  globalThis.setTimeout = (fn, ms) => { const id = nextId++; timers.set(id, { fn, ms }); return id; };
  globalThis.clearTimeout = id => { timers.delete(id); };
  globalThis.fetch = async (req) => {
    await new Promise(resolve => { releaseHead = resolve; });
    return responseAt(req.url, new ReadableStream({
      start(c) {
        sseStream = c;
        req.signal.addEventListener('abort', () => { try { c.error(req.signal.reason); } catch {} }, { once: true });
      },
    }), { status: 200, headers: { 'content-type': 'text/event-stream' } });
  };
  globalThis.WebSocket = class {
    constructor() { this.readyState = 1; lastSocket = this; }
    close() { this.readyState = 3; }
  };
  try {
    const virtualClock = { now: 0, timers: [] };
    const sseCtl = new AbortController(); sseCtl.clock = { clock: virtualClock, drive() {} };
    const wsCtl = new AbortController(); wsCtl.clock = { clock: virtualClock, drive() {} };
    const sseEvents = [], wsEvents = [];
    let sseDone = null, wsDone = null;
    const sseP = request(
      { method: 'GET', url: 'https://example.test/events', headers: [], stream: true, idleTimeoutMs: 500 },
      { grantSet: normalized('net.fetch https://example.test'), controllers: new Set(), controller: sseCtl, message: m => sseEvents.push(m.data) },
    ).then(o => (sseDone = o));
    for (let i = 0; i < 4; i++) await Promise.resolve();
    const [sseStartId] = idleIds();
    expect(sseStartId).toBeGreaterThan(0);
    // Response head alone does not reset the HTTP stream's idle timer.
    releaseHead();
    for (let i = 0; i < 4; i++) await Promise.resolve();
    expect(idleIds()).toEqual([sseStartId]);
    // Comment bytes reset the SSE idle timer without delivering an event.
    sseStream.enqueue(encode(': keep\n\n'));
    for (let i = 0; i < 6; i++) await Promise.resolve();
    const [sseCommentId] = idleIds();
    expect(sseCommentId).toBeGreaterThan(sseStartId);
    expect(sseEvents).toEqual([]);
    // Event bytes reset the SSE idle timer again and deliver the event.
    sseStream.enqueue(encode('data: hello\n\n'));
    for (let i = 0; i < 6; i++) await Promise.resolve();
    flushZero();
    const [sseEventId] = idleIds();
    expect(sseEventId).toBeGreaterThan(sseCommentId);
    expect(sseEvents).toEqual(['hello']);

    // WebSocket arms its idle timer before opening, then resets on open and on each message.
    const wsP = readSocket('wss://example.test/ws', 1024, m => wsEvents.push(m.data), wsCtl, undefined, 500).then(o => (wsDone = o));
    const wsStartId = idleIds().find(id => id !== sseEventId);
    expect(wsStartId).toBeGreaterThan(sseEventId);
    lastSocket.onopen();
    const wsOpenId = idleIds().find(id => id !== sseEventId);
    expect(wsOpenId).toBeGreaterThan(wsStartId);
    expect(timers.has(wsStartId)).toBe(false);
    lastSocket.onmessage({ data: 'tick 1' });
    const wsMsgId = idleIds().find(id => id !== sseEventId);
    expect(wsMsgId).toBeGreaterThan(wsOpenId);
    expect(timers.has(wsOpenId)).toBe(false);
    flushZero();
    expect(wsEvents).toEqual(['tick 1']);

    // Advancing the virtual clock well past 500 ms leaves both real-time streams open.
    virtualClock.now += 60000;
    for (let i = 0; i < 4; i++) await Promise.resolve();
    expect([sseDone, wsDone]).toEqual([null, null]);
    expect(idleIds()).toEqual([sseEventId, wsMsgId]);
    // Firing the active host timers settles both with kind 10 (`FailureKind::Timeout`).
    for (const id of [sseEventId, wsMsgId]) { const { fn } = timers.get(id); timers.delete(id); fn(); }
    const [sse, ws] = await Promise.all([sseP, wsP]);
    expect([sse.kind, decode(sse)]).toEqual([10, 'nothing arrived for 500 ms']);
    expect([ws.kind, decode(ws)]).toEqual([10, 'nothing arrived for 500 ms']);
  } finally {
    globalThis.setTimeout = saved.setTimeout;
    globalThis.clearTimeout = saved.clearTimeout;
    globalThis.fetch = saved.fetch;
    globalThis.WebSocket = saved.WebSocket;
  }
});

test('keepalive is validated synchronously, forwarded on web fetch, and refused over 64 KiB or on non-HTTP/streams', async () => {
  const b64 = bytes => Buffer.from(bytes).toString('base64');
  const decode = o => new TextDecoder().decode(o.body);
  const okBytes = new Uint8Array(65536).fill(97);
  const overBytes = new Uint8Array(65537).fill(97);
  expect(keepaliveRefusal({ keepalive: false, raw: overBytes, stream: true, url: 'ftp://example.test/x' })).toBeNull();
  for (const url of ['https://example.test/b', 'http://127.0.0.1:9/b', '/beacon', '/beacon?at=12:30']) {
    expect(keepaliveRefusal({ keepalive: true, url, raw: okBytes }), url).toBeNull();
  }
  for (const [req, why] of [
    [{ keepalive: true, url: 'https://example.test/b', raw: overBytes }, 'keepalive: request body exceeds 64 KiB'],
    [{ keepalive: true, url: 'https://example.test/b', body: 'é'.repeat(32769) }, 'keepalive: request body exceeds 64 KiB'],
    [{ keepalive: true, url: 'https://example.test/e', stream: true }, 'keepalive: a stream cannot use keepalive'],
    [{ keepalive: true, url: 'https://example.test/e', bytes: true }, 'keepalive: a stream cannot use keepalive'],
    [{ keepalive: true, url: 'wss://example.test/ws', socket: true }, 'keepalive: a stream cannot use keepalive'],
    [{ keepalive: true, url: 'https://example.test/u', upload: true }, 'keepalive: a stream cannot use keepalive'],
    [{ keepalive: true, url: 'https://example.test/p', longPoll: { cursor: 'c', from: 's' } }, 'keepalive: a stream cannot use keepalive'],
    [{ keepalive: true, url: 'https://example.test/b', bodyFrom: 'app:/a' }, 'keepalive: cannot be combined with exactBodyFrom'],
    [{ keepalive: true, url: 'https://example.test/b', bodyTo: 'app:/a' }, 'keepalive: cannot be combined with exactBodyTo'],
    [{ keepalive: true, storage: '{}' }, 'keepalive: only HTTP takes keepalive'],
    [{ keepalive: true, canvas: { surface: 's', path: 'app:/a.png' } }, 'keepalive: only HTTP takes keepalive'],
    [{ keepalive: true, surface: { kind: 7, name: 's' } }, 'keepalive: only HTTP takes keepalive'],
    [{ keepalive: true, url: 'exact-native:' }, 'keepalive: only HTTP takes keepalive'],
    [{ keepalive: true, url: 'exact-share-ack:' }, 'keepalive: only HTTP takes keepalive'],
    [{ keepalive: true, url: 'ftp://example.test/x' }, 'keepalive: only HTTP takes keepalive'],
  ]) {
    expect(keepaliveRefusal(req)).toBe(why);
  }
  // TypeScript fetch's check, before the request is built: every body's size is known now. A Request's own body is
  // known from the module's Request that made it (the Chromium test below), so a Request made otherwise is refused.
  const refusalOf = (input, init) => { try { keepaliveOf(input, init); return null; } catch (e) { return e.message; } };
  const form = new FormData(), searchOver = new URLSearchParams([['k', 'a'.repeat(65536)]]), blobOver = new Blob([overBytes]);
  form.append('a', 'x'.repeat(65535));
  searchOver.toString = () => 'k=a';
  Object.defineProperty(blobOver, 'size', { value: 2 });
  expect(refusalOf('https://example.test/b', { method: 'POST', body: 'a'.repeat(65536), keepalive: true })).toBeNull();
  expect(keepaliveOf('https://example.test/b', { method: 'POST', body: 'hi' })).toBeNull();
  expect(keepaliveOf('https://example.test/b', { method: 'POST', body: 'hi', keepalive: 0 })).toBe(false);
  expect(keepaliveOf('https://example.test/b', { method: 'POST', body: 7, keepalive: 1 })).toEqual({ body: '7' });
  for (const [input, init, why] of [
    ['https://example.test/b', { method: 'POST', body: form, keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: searchOver, keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: blobOver, keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    // A buffer of another realm, as a server render's module has from its host's Response, is measured, not stringified.
    ['https://example.test/b', { method: 'POST', body: runInNewContext('new ArrayBuffer(65537)'), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    [new Request('https://example.test/b', { method: 'POST', body: 'hi' }), { body: null, keepalive: true }, "keepalive: this Request's body has no known size; make the Request with new Request() or request.clone()"],
    ['https://example.test/b', { method: 'POST', body: 'a'.repeat(65537), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: 'é'.repeat(32769), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: overBytes, keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: overBytes.buffer, keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: new Blob([overBytes]), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: new File([overBytes], 'a.bin'), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: new URLSearchParams([['k', 'a'.repeat(65536)]]), keepalive: true }, 'keepalive: request body exceeds 64 KiB'],
    ['https://example.test/b', { method: 'POST', body: new ReadableStream(), keepalive: true }, 'keepalive: ReadableStream request bodies cannot use keepalive'],
    ['https://example.test/e', { exactStream: () => 'x', keepalive: true }, 'keepalive: a stream cannot use keepalive'],
    ['https://example.test/e', { exactStreamOpen: true, keepalive: true }, 'keepalive: a stream cannot use keepalive'],
    ['https://example.test/e', { exactUploadProgress: true, keepalive: true }, 'keepalive: a stream cannot use keepalive'],
    ['https://example.test/e', { exactLongPoll: { cursor: 'c', from: 's' }, keepalive: true }, 'keepalive: a stream cannot use keepalive'],
    ['https://example.test/b', { method: 'POST', exactBodyFrom: 'app:/a', keepalive: true }, 'keepalive: cannot be combined with exactBodyFrom'],
    ['https://example.test/b', { exactBodyTo: 'app:/a', keepalive: true }, 'keepalive: cannot be combined with exactBodyTo'],
    ['ftp://example.test/x', { keepalive: true }, 'keepalive: only HTTP takes keepalive'],
  ]) {
    expect(refusalOf(input, init)).toBe(why);
  }
  // sameOriginRequest preserves keepalive; fetchEarly/claim never strip keepalive on GET.
  // Bun's built-in Request omits the Fetch `keepalive` getter; wrap Request for the spy section to match browsers.
  globalThis.exact ??= {};
  const { claim, fetchEarly } = await import('./module-glue.js');
  const grantSet = normalized('net.fetch https://example.test');
  expect(fetchEarly({ method: 'GET', url: 'https://example.test/early', headers: [], keepalive: true }, grantSet)).toBeNull();
  // Forwarded on both http-body.js `request` and admission.js `createRequestExecutor`/`fetchWith` (with exactTimeout too).
  const seen = [], savedFetch = globalThis.fetch, SavedRequest = globalThis.Request, kaFlags = new WeakMap();
  function BrowserRequest(input, init) {
    const had = kaFlags.has(input);
    const flag = init?.keepalive !== undefined ? Boolean(init.keepalive) : Boolean(had ? kaFlags.get(input) : input?.keepalive);
    if (had) delete input.keepalive;
    let req;
    try { req = new SavedRequest(input, init); }
    finally { if (had) Object.defineProperty(input, 'keepalive', { value: kaFlags.get(input), configurable: true }); }
    kaFlags.set(req, flag);
    Object.defineProperty(req, 'keepalive', { value: flag, configurable: true });
    return req;
  }
  Object.defineProperty(BrowserRequest, Symbol.hasInstance, { value: x => x instanceof SavedRequest });
  globalThis.Request = BrowserRequest;
  globalThis.fetch = async (input, init) => {
    seen.push({ url: typeof input === 'string' ? input : input.url, keepalive: init?.keepalive ?? input?.keepalive });
    return responseAt(typeof input === 'string' ? input : input.url, 'ok');
  };
  try {
    expect(sameOriginRequest(new Request('https://example.test/b', { keepalive: true })).keepalive).toBe(true);
    // Admission captures `browserFetch` at module load; import a fresh instance while `globalThis.fetch` is stubbed.
    const { createRequestExecutor: freshExec, fetchWith: freshFetchWith, requestBodies } = await import(`../web-js/admission.js?keepalive=${Date.now()}`);
    const dropEarly = fetchEarly({ method: 'GET', url: 'https://example.test/early', headers: [] }, grantSet);
    expect(dropEarly).not.toBeNull();
    expect(claim('https://example.test/early', { method: 'GET', headers: [], redirect: 'follow', cache: 'default', keepalive: true })).toBeNull();
    dropEarly();
    seen.length = 0;

    const okWasm = await request(
      { method: 'POST', url: 'https://example.test/wasm', headers: [], body: b64(okBytes), keepalive: true },
      { grantSet, controllers: new Set() },
    );
    expect(okWasm.kind).toBe(0);
    const badWasm = await request(
      { method: 'POST', url: 'https://example.test/wasm-over', headers: [], body: b64(overBytes), keepalive: true },
      { grantSet, controllers: new Set() },
    );
    expect([badWasm.kind, decode(badWasm)]).toEqual([2, 'keepalive: request body exceeds 64 KiB']);
    const exec = freshExec('test.keepalive', grantSet);
    expect((await exec({ method: 'POST', url: 'https://example.test/js', headers: [], raw: okBytes, keepalive: true, timeoutMs: 5000 })).status).toBe(200);
    expect(await exec({ method: 'POST', url: 'https://example.test/js-over', headers: [], raw: overBytes, keepalive: true }))
      .toEqual({ failed: 2, message: 'keepalive: request body exceeds 64 KiB' });
    await freshFetchWith(grantSet, 'https://example.test/ts', { method: 'POST', body: 'hi', keepalive: true, exactTimeout: 5000 });
    // As the module's Request records the body of one it makes (ts-fetch.js `ModuleRequest`).
    const made = new Request('https://example.test/ts-req', { method: 'POST', body: 'hi', keepalive: true });
    requestBodies.set(made, 2);
    await freshFetchWith(grantSet, made);
    await freshFetchWith(grantSet, new Request('https://example.test/ts-clear', { method: 'POST', body: 'hi', keepalive: true }), Object.create({ keepalive: false }));
    await expect(freshFetchWith(grantSet, 'https://example.test/ts-over', { method: 'POST', body: overBytes, keepalive: true }))
      .rejects.toThrow('keepalive: request body exceeds 64 KiB');
    expect(seen).toEqual([
      { url: 'https://example.test/wasm', keepalive: true },
      { url: 'https://example.test/js', keepalive: true },
      { url: 'https://example.test/ts', keepalive: true },
      { url: 'https://example.test/ts-req', keepalive: true },
      { url: 'https://example.test/ts-clear', keepalive: false },
    ]);
  } finally {
    globalThis.Request = SavedRequest;
    globalThis.fetch = savedFetch;
  }
});

// In Chromium, whose Request, `body: null` inheritance and keepalive across a page's teardown are Fetch's own.
engineTest.chromium('a keepalive fetch is checked and handed to the browser in its own turn, its body held to 64 KiB before fixtures or transport', async () => {
  const { readFileSync } = await import('node:fs');
  const { stageHostHelpers } = await import('./tests/stand-ins.mjs');
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  const stage = mkdtempSync(resolve(tmpdir(), 'exact-keepalive-ts-')), received = [], farewells = [], utf8Length = text => new TextEncoder().encode(text).byteLength;
  let farewelled;
  const bothFarewells = new Promise(done => { farewelled = done; });
  for (const name of ['admission.js', 'ts-fetch.js', 'ts-body-from.js'])
    writeFileSync(resolve(stage, name), readFileSync(resolve(ROOT, 'host/web-js', name), 'utf8').replace(/'\.\.\/web\/([a-z-]+\.js)'/g, "'./$1'"));
  stageHostHelpers(stage);
  for (const name of ['grant-admission.js', 'faults.js', 'navigation.js', 'address-space.js'])
    writeFileSync(resolve(stage, name), hostFixtureFile(resolve(ROOT, 'host/web', name)));
  writeFileSync(resolve(stage, 'rt-link.js'), 'export const rt = { clock: { now: 0 }, journal: [] };\n');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const { pathname } = new URL(request.url);
    if (pathname === '/') return new Response('<!doctype html>', { headers: { 'content-type': 'text/html' } });
    if (pathname === '/beacon' || pathname === '/farewell') {
      const [type, boundary] = request.headers.get('content-type').split(/;\s*boundary=|;/), text = await request.text();
      if (pathname === '/beacon') received.push(type === 'multipart/form-data' ? [type, boundary, text] : [type, utf8Length(text)]);
      else if (farewells.push(type) === 2) farewelled();
      return new Response('ok');
    }
    const file = resolve(stage, pathname.slice(1));
    return existsSync(file) ? new Response(Bun.file(file), { headers: { 'content-type': 'text/javascript' } }) : new Response(null, { status: 404 });
  } });
  writeFileSync(resolve(stage, 'admission-data.js'),
    `import { createGrantSet } from './admission.js'; export const tsGrantSet = createGrantSet(${JSON.stringify(normalized(`net.fetch ${server.url.origin}`))});\n`);
  const browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const out = await page.evaluate(async () => {
      // admission.js takes the page's fetch as it loads: what reaches it is what the browser was asked.
      const pageFetch = fetch, sent = [];
      window.fetch = (input, init) => { sent.push([new URL(input.url ?? input, location.href).pathname, init?.keepalive ?? input.keepalive]); return pageFetch(input, init); };
      const { fetch: appFetch, Request: AppRequest } = await import('/ts-fetch.js');
      const { fetchWith } = await import('/admission.js');
      const { tsGrantSet } = await import('/admission-data.js');
      const { faultOp } = await import('/faults.js');
      faultOp({ answer: location.origin + '/answered', response: { status: 200, headers: {}, body: 'answered' } });
      faultOp({ hold: location.origin + '/held' });
      const said = p => p.then(r => r.status, e => `${e.name}: ${e.message}`);
      const big = 'a'.repeat(65537), over = new FormData(), small = new FormData(), searchOver = new URLSearchParams([['k', big]]), blobOver = new Blob([big]);
      // 65,535 bytes of field, over the limit once framed as multipart.
      over.append('a', 'x'.repeat(65535));
      small.append('a', 'line\nbreak');
      small.append('f"\n', new File(['hi'], 'n"\r.txt', { type: 'text/plain' }));
      searchOver.toString = () => 'k=a';
      Object.defineProperty(blobOver, 'size', { value: 2 });
      const streamed = url => new AppRequest(url, { method: 'POST', body: new ReadableStream(), duplex: 'half' });
      // A getter that answers once: a second read of the body would throw.
      const once = value => { let reads = 0; return () => { if (reads++) throw new Error('body read twice'); return value; }; };
      const byGetter = new AppRequest('/beacon', { method: 'POST', get body() { return this.read(); }, read: once('made'), keepalive: true });
      // A Blob of another realm, and parameters a later member's getter enlarges past the limit once measured.
      const frame = document.body.appendChild(document.createElement('iframe')), FrameBlob = frame.contentWindow.Blob;
      const growing = () => { const params = new URLSearchParams([['k', 'a'.repeat(65530)]]); return { params, get headers() { params.append('more', 'x'.repeat(10)); return {}; } }; };
      const grown = growing(), grownAgain = growing();
      const made = async init => { try { return await new AppRequest('/answered', init).text(); } catch (e) { return `${e.name}: ${e.message}`; } };
      // What goes is handed to the browser before `fetch` returns, as it must be while the page is torn down.
      const before = sent.length;
      const beacons = [appFetch('/beacon', { method: 'POST', body: small, keepalive: true }), appFetch(new AppRequest('/beacon', { method: 'POST', body: 'bye', keepalive: true }))];
      const handedNow = sent.length - before;
      let keepaliveReads = 0;
      const results = {
        formSent: await said(beacons[0]),
        requestSent: await said(beacons[1]),
        limitSent: await said(appFetch(new AppRequest('/beacon', { method: 'POST', body: 'a'.repeat(65536), keepalive: true }))),
        getterSent: await said(appFetch('/beacon', { method: 'POST', body: 'hi', get keepalive() { return keepaliveReads++ === 0; } })),
        bodyGetterSent: await said(appFetch('/beacon', { method: 'POST', get body() { return this.read(); }, read: once('hey'), keepalive: true })),
        requestGetterSent: await said(appFetch(byGetter)),
        formOver: await said(appFetch('/answered', { method: 'POST', body: over, keepalive: true })),
        formHeld: await said(appFetch('/held', { method: 'POST', body: over, keepalive: true })),
        searchOver: await said(appFetch('/answered', { method: 'POST', body: searchOver, keepalive: true })),
        blobOver: await said(appFetch('/answered', { method: 'POST', body: blobOver, keepalive: true })),
        requestOver: await said(appFetch(new AppRequest('/answered', { method: 'POST', body: big, keepalive: true }))),
        cloneOver: await said(appFetch(new AppRequest('/answered', { method: 'POST', body: big }).clone(), { keepalive: true })),
        nullInherits: await said(appFetch(new AppRequest('/answered', { method: 'POST', body: big }), { body: null, keepalive: true })),
        stream: await said(appFetch(streamed('/answered').clone(), { keepalive: true })),
        streamNull: await said(appFetch(streamed('/answered'), { body: null, keepalive: true })),
        // A Request the module's Request did not make, so its body's size is unknown: refused, never read or answered.
        platformClone: await said(appFetch(Request.prototype.clone.call(streamed('/answered')), { keepalive: true })),
        pageRequest: await said(fetchWith(tsGrantSet, new Request('/answered', { method: 'POST', body: 'hi', keepalive: true }), { body: null })),
        // A Request may be another's init, its members read by its own getters.
        requestAsInit: new AppRequest('/answered', new Request('/elsewhere', { method: 'PUT' })).method,
        frameRequest: await said(appFetch(new AppRequest('/beacon', { method: 'POST', body: new FrameBlob(['frame'], { type: 'text/plain' }) }))),
        frameKeepalive: await said(appFetch('/beacon', { method: 'POST', body: new FrameBlob(['hello!'], { type: 'text/plain' }), keepalive: true })),
        grownRequest: await said(appFetch(new AppRequest('/beacon', { method: 'POST', body: grown.params, keepalive: true, get headers() { return grown.headers; } }))),
        grownFetch: await said(appFetch('/beacon', { method: 'POST', body: grownAgain.params, keepalive: true, get headers() { return grownAgain.headers; } })),
        frozenForm: (text => text.includes('name="a"') || text)(await made(Object.freeze({ method: 'POST', body: small }))),
        frozenNumber: await made(Object.freeze({ method: 'POST', body: 5 })),
      };
      // As the page goes, its beacons go with it.
      addEventListener('pagehide', () => {
        appFetch('/farewell', { method: 'POST', body: small, keepalive: true });
        appFetch(new AppRequest('/farewell', { method: 'POST', body: 'bye', keepalive: true }));
      });
      return { results, sent, handedNow, keepaliveReads };
    });
    const tooBig = 'TypeError: keepalive: request body exceeds 64 KiB', stream = 'TypeError: keepalive: ReadableStream request bodies cannot use keepalive';
    const unsized = "TypeError: keepalive: this Request's body has no known size; make the Request with new Request() or request.clone()";
    expect(out.results).toEqual({
      formSent: 200, requestSent: 200, limitSent: 200, getterSent: 200, bodyGetterSent: 200, requestGetterSent: 200,
      formOver: tooBig, formHeld: tooBig, searchOver: tooBig, blobOver: tooBig, requestOver: tooBig, cloneOver: tooBig, nullInherits: tooBig,
      stream, streamNull: stream, platformClone: unsized, pageRequest: unsized, requestAsInit: 'PUT',
      frameRequest: 200, frameKeepalive: 200, grownRequest: 200, grownFetch: 200, frozenForm: true, frozenNumber: '5',
    });
    expect(out.handedNow).toBe(2);
    // Nothing refused reached a fixture or the network; what went, went keepalive, its keepalive read once.
    expect(out.sent).toEqual([...Array.from({ length: 6 }, () => ['/beacon', true]), ['/beacon', false], ...Array.from({ length: 3 }, () => ['/beacon', true])]);
    expect(out.keepaliveReads).toBe(1);
    // The two beacons sent together arrive in either order. The form goes as HTML's multipart/form-data encoding.
    const [[, boundary, multipart]] = received.filter(([type]) => type === 'multipart/form-data');
    expect(multipart).toBe(`--${boundary}\r\nContent-Disposition: form-data; name="a"\r\n\r\nline\r\nbreak\r\n` +
      `--${boundary}\r\nContent-Disposition: form-data; name="f%22%0D%0A"; filename="n%22%0D.txt"\r\nContent-Type: text/plain\r\n\r\nhi\r\n--${boundary}--\r\n`);
    expect(received.filter(([type]) => type === 'text/plain').map(([, bytes]) => bytes).sort((a, b) => a - b)).toEqual([2, 3, 3, 4, 5, 6, 65536]);
    // The parameters went as they were measured: `k=` and 65,530 bytes.
    expect(received.filter(([type]) => type === 'application/x-www-form-urlencoded').map(([, bytes]) => bytes)).toEqual([65532, 65532]);
    await page.goto('about:blank');
    // Bounded only so that a lost beacon fails here rather than at the suite's limit.
    await Promise.race([bothFarewells, new Promise((_, no) => setTimeout(() => no(new Error(`farewells: ${JSON.stringify(farewells)}`)), 10000))]);
    expect(farewells.sort()).toEqual(['multipart/form-data', 'text/plain']);
  } finally {
    await browser.close();
    server.stop(true);
    rmSync(stage, { recursive: true, force: true });
  }
}, 30000);

// On the wasm target a module's realm cannot read a page Blob's bytes in its fetch's turn: its size is checked there,
// and the page reads them before the runner takes the request (module-glue.js `run`), in either placement. One the
// page cannot read fails its fetch, for its source to catch. A FormData, whose size is not known until it is encoded,
// is refused, whatever its realm.
engineTest.chromium('a page Blob body goes from a module realm as its bytes, keepalive held to 64 KiB', async () => {
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  const { modulePrelude } = await import('../web-js/glue.mjs');
  const received = [];
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/beacon') { received.push([req.headers.get('content-type'), await req.text()]); return new Response('ok'); }
    if (path === '/') return new Response('<!doctype html><body></body>', { headers: { 'content-type': 'text/html' } });
    if (path === '/module-prelude.js') return new Response(modulePrelude(ROOT), { headers: { 'content-type': 'text/javascript' } });
    const source = path === '/module-binary.js' ? resolve(ROOT, 'js/src/binary.js') : resolve(ROOT, 'host/web', path.slice(1));
    if (!existsSync(source)) return new Response('not found', { status: 404 });
    return new Response(hostFixtureFile(source), { headers: { 'content-type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser(), page = await browser.newPage(), chosen = mkdtempSync(resolve(tmpdir(), 'exact-chosen-'));
  try {
    await page.goto(server.url.href);
    // A File chosen on the page, then removed from the disk before it is read.
    writeFileSync(resolve(chosen, 'gone.bin'), 'gone');
    await page.evaluate(() => document.body.appendChild(Object.assign(document.createElement('input'), { type: 'file' })));
    await page.setInputFiles('input', resolve(chosen, 'gone.bin'));
    rmSync(resolve(chosen, 'gone.bin'));
    const out = await page.evaluate(async () => {
      globalThis.exact = {};
      globalThis.chosen = document.querySelector('input').files[0];
      const { prepare, call, run } = await import('/module-glue.js');
      const { createGrantSet } = await import('/grant-admission.js');
      const { request } = await import('/http-body.js');
      const grants = `net.fetch ${location.origin}`, url = new URL(location.origin);
      const set = { version: 1, entries: [[1, grants, ['fetch', url.protocol.slice(0, -1), url.hostname, Number(url.port)], null]], error: null };
      let seal = 14695981039346656037n;
      for (const b of new TextEncoder().encode(JSON.stringify(set))) seal = BigInt.asUintN(64, (seal ^ BigInt(b)) * 1099511628211n);
      const grantSet = createGrantSet({ ...set, seal: seal.toString(16).padStart(16, '0') });
      const script = new TextEncoder().encode(`globalThis.exact = { abi: 1, appId: 'test.blob-body', grants: ${JSON.stringify(grants)}, answer(source) {
        const body = source === 'blob' ? new Blob(['hi'], { type: 'text/plain' }) : source === 'file' ? new File(['hey'], 'a.bin')
          : source === 'lying' ? Object.assign(new Blob(['real']), { arrayBuffer: () => Promise.resolve(new TextEncoder().encode('c').buffer) })
          // On main, the page's FormData: another realm's.
          : source === 'form' ? new (globalThis.parent?.FormData ?? FormData)()
          : source === 'gone' ? globalThis.parent.chosen
          : new Blob([new Uint8Array(65537)]);
        if (source === 'form') body.append('k', 'a'.repeat(65537));
        return fetch(${JSON.stringify(location.origin + '/beacon')}, { method: 'POST', body, keepalive: source !== 'file' }).then(r => r.status, e => e.message);
      } };`);
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', script)), b => b.toString(16).padStart(2, '0')).join('');
      const receipt = new TextEncoder().encode(JSON.stringify({ version: 1, abi: 1, appId: 'test.blob-body', grants,
        module: { sha256: 'a'.repeat(64) }, web: { file: 'app.js', bytes: script.length, sha256: digest } }));
      const results = [];
      for (const placement of ['main', 'worker']) {
        const realm = await prepare({ script, receipt }, { appId: 'test.blob-body', grants, grantSet, placement });
        // Only the page's own realm, on main, reaches the File it chose.
        for (const source of ['blob', 'file', 'lying', 'over', 'form', ...(placement === 'main' ? ['gone'] : [])]) {
          let answer = call({ id: realm.id, op: 'answer', source, args: [], store: [], grants: [] });
          while (answer.continuation) {
            call({ op: 'dispatch', id: realm.id, token: answer.continuation, store: [], grants: [] });
            answer = await run(answer.continuation);
          }
          const sent = answer.request;
          if (!sent) { results.push([placement, source, answer.value]); continue; }
          // As the runner hands it to the page (host/web/src/batch.rs): its body's bytes, as base64.
          const outcome = await request({ method: sent.method, url: sent.url, headers: sent.headers, body: sent.body_base64, keepalive: sent.keepalive },
            { grantSet, controllers: new Set() });
          results.push([placement, source, sent.body_base64, sent.keepalive ?? false, 'blob' in sent, outcome.kind]);
        }
        realm.dispose();
      }
      return results;
    });
    // A Blob's bytes are the platform's, whatever its own `arrayBuffer` says.
    expect(out).toEqual(['main', 'worker'].flatMap(placement => [
      [placement, 'blob', 'aGk=', true, false, 0],
      [placement, 'file', 'aGV5', false, false, 0],
      [placement, 'lying', 'cmVhbA==', true, false, 0],
      [placement, 'over', 'keepalive: request body exceeds 64 KiB'],
      [placement, 'form', 'fetch: a FormData body is unavailable here; send a string, URLSearchParams, bytes or a Blob'],
      ...(placement === 'main' ? [[placement, 'gone', 'A requested file or directory could not be found at the time an operation was processed.']] : []),
    ]));
    expect(received).toEqual([['text/plain', 'hi'], [null, 'hey'], [null, 'real'], ['text/plain', 'hi'], [null, 'hey'], [null, 'real']]);
  } finally {
    await browser.close();
    server.stop(true);
    rmSync(chosen, { recursive: true, force: true });
  }
}, 30000);
