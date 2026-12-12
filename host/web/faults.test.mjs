// LLP 1103 on the web: the page's fault table, and the three places that
// consult it — the wasm host's `request`, the JS target's `fetchWith`, and
// `fetchEarly`, which starts no GET a fault will fail.
import { afterEach, expect, test } from 'bun:test';
import { readFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { answeredFetch, checkpointFaults, drivenCheckpoint, faultSpecOf, faultMatches, faultOp, faultsJson, fetchesJson, parseFaults, prefixMatchLen, setFaultLog, takeFault, takeSourceFault } from './faults.js';
import { request } from './http-body.js';
import { fetchWith } from '../web-js/admission.js';
import { rt } from '../web-js/rt-link.js';
import { runtimeSource, stageHostHelpers, stageRuntime } from './tests/stand-ins.mjs';
import { compilerCargo } from '../../scripts/tools.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const target = resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target', `debug/exact-web-js${process.platform === 'win32' ? '.exe' : ''}`);
const cargo = compilerCargo('build', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js' });
const built = spawnSync(cargo.cmd, cargo.pre, { cwd: ROOT, env: cargo.env, encoding: 'utf8' });
if (built.status !== 0) throw new Error(built.stderr || 'grant normalizer build failed');
function normalized(spec) {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-grants-'));
  const input = resolve(scratch, 'grants.txt');
  writeFileSync(input, spec);
  const result = spawnSync(target, ['normalize-grants', input], { cwd: ROOT, encoding: 'utf8' });
  rmSync(scratch, { recursive: true });
  if (result.status !== 0) throw new Error(result.stderr || 'grant normalizer failed');
  return JSON.parse(result.stdout);
}
afterEach(() => { delete globalThis.__exactFaults; });

test('HTTP fixtures answer both web executors without a request and survive reload', async () => {
  let hits = 0;
  const server = Bun.serve({ port: 0, fetch() { hits++; return new Response('live'); } });
  const prefix = server.url.href, set = normalized(`net.fetch ${server.url.origin}`);
  const response = { status: 201, headers: { 'content-type': 'application/json', 'x-fixture': 'yes' }, body: '{"text":"Stubbed greeting"}' };
  try {
    expect(faultOp({ answer: prefix, response }).error).toBeUndefined();
    const js = await fetchWith(set, prefix);
    expect([js.status, js.headers.get('x-fixture'), await js.json()]).toEqual([201, 'yes', { text: 'Stubbed greeting' }]);
    const wasm = await request({ method: 'GET', url: prefix, headers: [] }, { grantSet: set, controllers: new Set() });
    expect([wasm.kind, wasm.status, new TextDecoder().decode(wasm.body)]).toEqual([0, 201, response.body]);
    expect(hits).toBe(0);
    const { faultSpecOf, faultSpec } = await import('../../scripts/agent-launch.mjs');
    const spec = faultSpec(faultSpecOf(faultsJson()));
    globalThis.__exactFaults.entries = parseFaults(spec);
    expect((await fetchWith(set, prefix)).status).toBe(201);
    faultOp({ fail: prefix });
    expect((await fetchWith(set, prefix).catch(e => e)).kind).toBe('Network');
    faultOp({ answer: prefix, response });
    faultOp({ pass: prefix });
    expect(await (await fetchWith(set, prefix)).text()).toBe('live');
    expect(hits).toBe(1);
  } finally { server.stop(true); }
});

test('delayed fixtures preserve other I/O and stop on abort or the earlier timeout', async () => {
  const url = 'https://goals.example.test/goal', set = normalized('net.fetch https://goals.example.test');
  const response = { status: 200, headers: {}, body: 'old', afterMs: 200 };
  expect(faultOp({ answer: url, response }).error).toBeUndefined();
  const previous = rt.clock;
  const clock = rt.clock = { now: 40, agent: true, timers: [] };
  try {
    const wasm = await request({ method: 'GET', url, headers: [] }, { grantSet: set, controllers: new Set() });
    expect([wasm.afterMs, new TextDecoder().decode(wasm.body)]).toEqual([200, 'old']);
    for (const kind of ['plain', 'held']) {
      const call = { plain: 1, [kind]: kind === 'plain' ? 2 : 1 };
      const abort = new AbortController();
      let waiting;
      const parked = new Promise(resolve => { waiting = resolve; });
      call.recount = () => { if (call.timers) waiting(); };
      const result = fetchWith(set, url, { exactTimeout: 90, signal: abort.signal },
        null, undefined, undefined, 'app', false, undefined, { call, kind }).catch(e => e);
      await parked;
      expect(call.plain).toBe(1);
      const [entry] = clock.timers;
      expect(entry.due).toBe(130);
      if (kind === 'held') {
        abort.abort('cancelled');
        expect(await result).toBe('cancelled');
      } else {
        clock.now = entry.due;
        entry.action();
        expect((await result).kind).toBe('Timeout');
        clock.now = 40;
      }
      expect(clock.timers).toHaveLength(0);
      expect(call.timers).toBe(0);
    }
    // Timeout credited failureHits once (from 0 -> 1); user abort credited 0 (stayed 1).
    expect(faultsJson().find(f => f.prefix === url)).toMatchObject({ failureHits: 1 });
    // Delayed 500 timing out on exactTimeout credits failureHits ONCE (not twice!).
    expect(faultOp({ answer: url, response: { status: 500, headers: {}, body: 'err', afterMs: 200 } }).error).toBeUndefined();
    const call = { plain: 1 };
    let waiting;
    const parked = new Promise(resolve => { waiting = resolve; });
    call.recount = () => { if (call.timers) waiting(); };
    const timed500 = fetchWith(set, url, { exactTimeout: 80 }, null, undefined, undefined, 'app', false, undefined, { call, kind: 'plain' }).catch(e => e);
    await parked;
    clock.now = clock.timers[0].due;
    clock.timers[0].action();
    expect((await timed500).kind).toBe('Timeout');
    expect(faultsJson().find(f => f.prefix === url).failureHits).toBe(2);
  } finally { rt.clock = previous; }
});

test('a request-time render leaves delayed fixture delivery for the driven page', async () => {
  const url = 'https://goals.example.test/goal', set = normalized('net.fetch https://goals.example.test');
  faultOp({ answer: url, response: { status: 200, headers: {}, body: 'old', afterMs: 100 } });
  globalThis.__exactRender = true;
  try {
    expect(await fetchWith(set, url).catch(e => e)).toMatchObject({renderDeferred: true});
    expect(faultsJson()[0].hits).toBe(0);
  } finally { delete globalThis.__exactRender; }
});

test('one URL can answer GET and PUT independently on both web executors after reload', async () => {
  const url = 'https://goals.example.test/goal', set = normalized('net.fetch https://goals.example.test');
  for (const [method, body] of [['GET', 'old'], ['PUT', 'saved'], [undefined, 'fallback']]) {
    expect(faultOp({ answer: url, method, response: {status: 200, headers: {}, body} }).error).toBeUndefined();
  }
  const {faultSpec} = await import('../../scripts/agent-launch.mjs');
  globalThis.__exactFaults.entries = parseFaults(faultSpec(faultSpecOf(faultsJson())));
  for (const [method, body] of [['GET', 'old'], ['PUT', 'saved'], ['POST', 'fallback']]) {
    expect(await (await fetchWith(set, new Request(url, {method}))).text()).toBe(body);
    const wasm = await request({ method, url, headers: [] }, {grantSet: set, controllers: new Set()});
    expect([wasm.status, new TextDecoder().decode(wasm.body)]).toEqual([200, body]);
  }
  expect(faultsJson().map(f => f.hits)).toEqual([2, 2, 2]);
  expect(faultOp({pass: url}).faults.every(f => !f.armed)).toBe(true);
});

test('fixture response clones keep the URL used by an app to resolve relative links', async () => {
  const url = 'https://api.test/items/first', set = normalized('net.fetch https://api.test');
  faultOp({answer: url, response: {status: 200, headers: {'content-type': 'application/json'}, body: '{"next":"second"}'}});
  const response = await fetchWith(set, url);
  const originalClone = response.clone.bind(response);
  response.clone = () => originalClone();
  const clone = response.clone().clone();
  expect(new URL((await clone.json()).next, clone.url).href).toBe('https://api.test/items/second');
  expect(response.bodyUsed).toBe(false);
  expect(clone.type).toBe('cors');
  expect(() => response.headers.set('x-added', 'changed')).toThrow(TypeError);
  expect(await response.json()).toEqual({next: 'second'});
});

test('invalid response fixtures leave the existing entry intact, and HEAD has no body', async () => {
  const prefix = 'https://api.test/', response = {status: 200, headers: {'content-type': 'application/json'}, body: '{"text":"Hello 🌍"}'};
  faultOp({answer: prefix, response});
  for (const invalid of [{...response, status: 302}, {...response, status: 204}, {...response, headers: {'x': 'one\r\ntwo'}}, {...response, body: 'x'.repeat(1024 * 1024 + 1)}]) {
    expect(faultOp({answer: prefix, response: invalid}).malformed).toBe(true);
  }
  const set = normalized('net.fetch https://api.test');
  expect(await (await fetchWith(set, prefix)).json()).toEqual({text: 'Hello 🌍'});
  expect(await (await fetchWith(set, prefix, {method: 'HEAD'})).text()).toBe('');
  const before = faultsJson();
  expect((await fetchWith(normalized(''), prefix).catch(e => e)).kind).toBe('Refused');
  expect(faultsJson()).toEqual(before);
  globalThis.exact ??= {};
  const {fetchEarly} = await import('./module-glue.js');
  expect(fetchEarly({method: 'GET', url: prefix, headers: []}, set)).toBeNull();
});

test('response header limits refuse arming without changing the table', () => {
  const prefix = 'https://api.test/';
  const response = {status: 200, headers: Object.fromEntries(Array.from({length: 1024}, (_, i) => [`x-${i}`, 'v'])), body: 'ok'};
  expect(faultOp({answer: prefix, response}).error).toBeUndefined();
  const before = faultsJson();
  response.headers['x-excess'] = 'v';
  expect(faultOp({answer: prefix, response}).malformed).toBe(true);
  expect(faultsJson()).toEqual(before);
  expect(() => parseFaults(`${prefix}\t-\t-\t0\t1\t${JSON.stringify(response)}`)).toThrow('headers');
});

test('the longest live prefix decides, counts run out, pass keeps hits, and lines wait for a journal', () => {
  const lines = [];
  expect(faultOp({ fail: 'https://api.test/' }).faults).toHaveLength(1);
  faultOp({ fail: 'https://api.test/recipes', times: 1 });
  expect(faultMatches('https://api.test/recipes/3')).toBe(true);
  expect(faultsJson().find(f => f.times === 1).left).toBe(1); // matching does not count
  expect(takeFault('https://api.test/recipes/3')).toBe(true);
  expect(faultsJson().find(f => f.times === 1)).toMatchObject({ left: 0, hits: 1 });
  expect(takeFault('https://api.test/recipes/3')).toBe(true); // the shorter prefix, now
  expect(takeFault('https://other.test/')).toBe(false);
  setFaultLog(line => lines.push(line));
  expect(lines).toEqual(['fetch failed (driver fault): https://api.test/recipes/3', 'fetch failed (driver fault): https://api.test/recipes/3']);
  expect(faultOp({ pass: 'https://api.test/' }).faults.find(f => f.prefix === 'https://api.test/')).toMatchObject({ armed: false, hits: 1 });
  expect(takeFault('https://api.test/x')).toBe(false);
  expect(faultOp({ pass: 'https://nothing.test/' }).error).toContain('no fault was armed');
  expect(faultOp({ fail: 'x', times: 0 }).error).toContain('positive integer');
  expect(faultOp({ fail: '' }).error).toContain('prefix');
  expect(parseFaults('https://a.test/\nhttps://b.test/\t2\nhttps://c.test/\t1\t0\t1\t0')).toEqual([
    { prefix: 'https://a.test/', times: null, left: null, hits: 0, failureHits: 0, armed: true },
    { prefix: 'https://b.test/', times: 2, left: 2, hits: 0, failureHits: 0, armed: true },
    { prefix: 'https://c.test/', times: 1, left: 0, hits: 1, failureHits: 1, armed: false },
  ]);
  expect(() => parseFaults('x\t0')).toThrow('positive integer');
});

test('a faulted request on the wasm host and the JS target fails as a refused connection and never goes out', async () => {
  let hits = 0;
  const origin = Bun.serve({ port: 0, fetch() { hits++; return new Response('ok'); } });
  const set = normalized(`net.fetch ${origin.url.origin}`);
  try {
    faultOp({ fail: `${origin.url.origin}/recipes`, times: 2 });
    const r = await request({ method: 'GET', url: `${origin.url}recipes/1`, headers: [] }, { grantSet: set, controllers: new Set() });
    expect([r.kind, new TextDecoder().decode(r.body)]).toEqual([1, `fetch failed (driver fault): ${origin.url}recipes/1`]);
    const error = await fetchWith(set, `${origin.url}recipes/2`).catch(e => e);
    expect([error.name, error.kind, error.message]).toEqual(['FetchError', 'Network', `fetch failed (driver fault): ${origin.url}recipes/2`]);
    expect(hits).toBe(0);
    // Spent: the next goes out, and so does another prefix.
    expect((await fetchWith(set, `${origin.url}recipes/3`)).status).toBe(200);
    const other = await request({ method: 'GET', url: `${origin.url}users`, headers: [] }, { grantSet: set, controllers: new Set() });
    expect(other.status).toBe(200);
    expect(hits).toBe(2);
    // An ungranted fetch is still Refused, not faulted: the grant check comes first.
    faultOp({ fail: 'https://outside.test/' });
    expect((await fetchWith(set, 'https://outside.test/x').catch(e => e)).kind).toBe('Refused');
  } finally { origin.stop(true); }
});

test('fetchEarly starts no GET a fault will fail, and counts nothing', async () => {
  globalThis.exact ??= {};
  const { fetchEarly } = await import(`./module-glue.js?faults=${Date.now()}`);
  const set = normalized('net.fetch https://api.test');
  faultOp({ fail: 'https://api.test/recipes', times: 1 });
  expect(fetchEarly({ method: 'GET', url: 'https://api.test/recipes/1', headers: [] }, set)).toBeNull();
  expect(faultsJson()[0]).toMatchObject({ left: 1, hits: 0 });
});

test('a GET fetchEarly sent before its fault was armed is not failed by it', async () => {
  globalThis.exact ??= {};
  const { claim, fetchEarly } = await import(`./module-glue.js?claimed=${Date.now()}`);
  let hits = 0;
  const origin = Bun.serve({ port: 0, fetch() { hits++; return new Response('ok'); } });
  const set = normalized(`net.fetch ${origin.url.origin}`);
  try {
    const req = { method: 'GET', url: `${origin.url}recipes/1`, headers: [] };
    expect(fetchEarly(req, set)).toBeFunction();
    faultOp({ fail: `${origin.url.origin}/recipes`, times: 1 }); // armed after the GET left
    const r = await request(req, { grantSet: set, controllers: new Set(), moduleLoader: { claim } });
    expect([r.kind, r.status]).toEqual([0, 200]);
    expect(faultsJson()[0]).toMatchObject({ left: 1, hits: 0 });
    expect(hits).toBe(1);
  } finally { origin.stop(true); }
});

for (const host of ['js', 'wasm']) {
  test(`fixtures retain ${host} header validation`, async () => {
    const init = { headers: { 'bad header': 'value' } };
    const url = 'https://api.test/invalid', set = normalized('net.fetch https://api.test');
    faultOp({ answer: url, response: { status: 200, headers: {}, body: 'fixture' } });
    if (host === 'js') expect(await fetchWith(set, url, init).then(() => 'answered', () => 'rejected')).toBe('rejected');
    else {
      const wasm = await request({ method: 'GET', url, headers: Object.entries(init.headers) }, { grantSet: set, controllers: new Set() });
      expect(wasm.kind).not.toBe(0);
    }
    expect(faultsJson()[0].hits).toBe(0);
  });
}

test('long polls and presence ignore answers when choosing a failure prefix', () => {
  const prefix = 'https://api.test/', url = prefix + 'items/stream';
  faultOp({ fail: prefix, times: 2 });
  faultOp({ answer: prefix + 'items', response: { status: 200, headers: {}, body: 'fixture' } });
  expect(takeFault(url)).toBe(true);
  expect(takeFault(url)).toBe(true);
  expect(takeFault(url)).toBe(false);
  expect(faultsJson().map(f => f.hits)).toEqual([2, 0]);
  expect(faultMatches(url)).toBe(true);
  expect(takeFault(url, true).body).toBe('fixture');
});

for (const host of ['js', 'wasm']) for (const cause of ['deadline', 'abort', 'ceiling']) {
  test(`a ${host} ${cause} refusal neither counts nor journals a fixture`, async () => {
    const url = 'https://api.test/refused', set = normalized('net.fetch https://api.test\nfs.write app:/tmp');
    faultOp({ answer: url, response: { status: 200, headers: {}, body: 'fixture' } });
    const lines = []; setFaultLog(line => lines.push(line));
    const controller = new AbortController();
    if (cause === 'abort') controller.abort();
    if (host === 'js') {
      const init = { signal: controller.signal, ...(cause === 'ceiling' ? { exactIndependentHttp: { maxResponseBytes: 1 } } : {}) };
      expect(await fetchWith(set, url, init, cause === 'deadline' ? { at: -1, ms: 1 } : null).then(() => 'answered', () => 'rejected')).toBe('rejected');
    } else {
      const op = { method: 'GET', url, headers: [], ...(cause === 'ceiling' ? { maxResponseBytes: 1 } : {}), ...(cause === 'deadline' ? { timeoutMs: 1 } : {}) };
      const original = performance.now;
      let ticks = 0;
      if (cause === 'deadline') performance.now = () => ticks++ * 10;
      try {
        const result = await request(op, { grantSet: set, controllers: new Set(), controller, bodyTarget: async () => ({ put() { throw Error('must not write'); }, close() {} }) });
        expect(result.kind).not.toBe(0);
      } finally { performance.now = original; }
    }
    expect(faultsJson()[0].hits).toBe(0);
    expect(lines).toEqual([]);
  });
}

test('app-facing fetch writes a 2xx fixture download to exactBodyTo and leaves non-2xx untouched', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fixture-download-'));
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  try {
    const set = normalized('net.fetch https://api.test\nfs.write app:/tmp');
    writeFileSync(resolve(dir, 'admission.js'), readFileSync(resolve(ROOT, 'host/web-js/admission.js'), 'utf8').replace(/'\.\.\/web\/([a-z-]+\.js)'/g, "'./$1'"));
    stageHostHelpers(dir);
    for (const name of ['grant-admission.js', 'faults.js', 'address-space.js', 'navigation.js']) writeFileSync(resolve(dir, name), hostFixtureFile(resolve(ROOT, 'host/web', name)));
    for (const name of ['rt-link.js', 'ts-fetch.js', 'ts-body-from.js']) writeFileSync(resolve(dir, name), runtimeSource(name));
    writeFileSync(resolve(dir, 'admission-data.js'), `export const tsGrantSet = ${JSON.stringify(set)};`);
    writeFileSync(resolve(dir, 'storage-fs.js'), `export let writes = []; let gate = null; export const setGate = p => { gate = p; }; export const bodyTarget = async (_id, _g, path) => { if (gate) await gate; return { async put(reply) { const text = await reply.text(); writes.push({ path, text }); return text.length; }, close() {} }; };`);
    const { fetch } = await import(resolve(dir, 'ts-fetch.js'));
    faultOp({ answer: 'https://api.test/ok', response: { status: 200, headers: { 'content-type': 'image/png' }, body: 'fixture' } });
    faultOp({ answer: 'https://api.test/err', response: { status: 404, headers: {}, body: 'missing' } });
    for (const init of [{ exactBodyTo: 'app:/tmp/result' }, Object.create({ exactBodyTo: 'app:/tmp/result' })]) {
      const response = await fetch('https://api.test/ok', init);
      expect(response.status).toBe(200);
      expect(response.exactBodyTo).toEqual({ path: 'app:/tmp/result', bytes: 7 });
      expect(await response.text()).toBe('');
    }
    const failed = await fetch('https://api.test/err', { exactBodyTo: 'app:/tmp/result' });
    expect(failed.status).toBe(404);
    expect(failed.exactBodyTo).toBeUndefined();
    expect(await failed.text()).toBe('missing');
    expect((await import(resolve(dir, 'storage-fs.js'))).writes).toEqual([
      { path: 'app:/tmp/result', text: 'fixture' },
      { path: 'app:/tmp/result', text: 'fixture' },
    ]);
    expect(faultsJson().find(f => f.prefix === 'https://api.test/ok').hits).toBe(2);
    expect(faultsJson().find(f => f.prefix === 'https://api.test/err').hits).toBe(1);
    // Wasm host writes 2xx fixture download and counts the hit too.
    let wasmWritten = null;
    const wasm = await request({ method: 'GET', url: 'https://api.test/ok', headers: [], bodyTo: 'app:/tmp/result' }, {
      grantSet: set, controllers: new Set(),
      bodyTarget: async () => ({ async put(reply) { wasmWritten = await reply.text(); return wasmWritten.length; }, close() {} }),
    });
    expect(wasm.kind).toBe(0);
    expect(wasm.headers).toContain(':exact-body-to: 7');
    expect(wasm.body.byteLength).toBe(0);
    expect(wasmWritten).toBe('fixture');
    expect(faultsJson().find(f => f.prefix === 'https://api.test/ok').hits).toBe(3);

    // Issue order across asynchronous `exactBodyTo` file opening: POST 1 pauses while opening
    // its response file and POST 2 finishes first; both count, and POST 2 stays `last` on web-js and wasm.
    faultOp({ answer: 'https://api.test/order-js', method: 'POST', response: { status: 204, headers: {}, body: '' } });
    const storageFs = await import(resolve(dir, 'storage-fs.js'));
    let releaseOpen;
    storageFs.setGate(new Promise(r => { releaseOpen = r; }));
    const p1 = fetch('https://api.test/order-js', { method: 'POST', body: 'first', exactBodyTo: 'app:/tmp/first' });
    await Promise.resolve();
    const r2 = await fetch('https://api.test/order-js', { method: 'POST', body: 'second' });
    expect(r2.status).toBe(204);
    releaseOpen();
    storageFs.setGate(null);
    expect((await p1).status).toBe(204);
    const jsOrder = fetchesJson(true).find(f => f.prefix === 'https://api.test/order-js');
    expect(jsOrder.times).toBe(2);
    expect(jsOrder.last.body).toBe('second');

    faultOp({ answer: 'https://api.test/order-wasm', method: 'POST', response: { status: 204, headers: {}, body: '' } });
    let releaseWasmOpen;
    const wasmGate = new Promise(r => { releaseWasmOpen = r; });
    const wp1 = request({ method: 'POST', url: 'https://api.test/order-wasm', headers: [], body: btoa('first'), bodyTo: 'app:/tmp/first' }, {
      grantSet: set, controllers: new Set(),
      bodyTarget: async () => { await wasmGate; return { async put() { return 0; }, close() {} }; },
    });
    await Promise.resolve();
    const wp2 = await request({ method: 'POST', url: 'https://api.test/order-wasm', headers: [], body: btoa('second') }, {
      grantSet: set, controllers: new Set(),
    });
    expect(wp2.kind).toBe(0);
    releaseWasmOpen();
    expect((await wp1).kind).toBe(0);
    const wasmOrder = fetchesJson(true).find(f => f.prefix === 'https://api.test/order-wasm');
    expect(wasmOrder.times).toBe(2);
    expect(wasmOrder.last.body).toBe('second');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Chromium validates fixture requests and the app-facing download path', async () => {
  const { suiteBrowser } = await import('../../scripts/agent-launch.mjs');
  const { hostFixtureFile, glueDeclarations } = await import('./tests/glue-fixture.mjs');
  const grants = normalized('net.fetch https://api.test\nfs.write app:/tmp');
  const server = Bun.serve({ port: 0, fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/') return new Response('<!doctype html>', { headers: { 'content-type': 'text/html' } });
    let source;
    if (path === '/host/web-js/admission-data.js') source = `export const tsGrantSet = ${JSON.stringify(grants)};`;
    else if (path === '/host/web-js/storage-fs.js') source = 'export let writes = 0; export const bodyTarget = async () => ({ async put(reply) { writes++; return (await reply.arrayBuffer()).byteLength; }, close() {} });';
    else if (path.startsWith('/host/')) source = hostFixtureFile(resolve(ROOT, '.' + path));
    else return new Response('', { status: 404 });
    return new Response(source, { headers: { 'content-type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const loader = glueDeclarations(readFileSync(resolve(ROOT, 'host/web/glue.js'), 'utf8'), ['loadAfterPaint'])
      .replace('import.meta.url', JSON.stringify(new URL('host/web/glue.js', server.url).href));
    await page.addScriptTag({content: loader});
    const result = await page.evaluate(async grants => {
      globalThis.exact = {};
      const prepare = await loadAfterPaint('./faults.js', 'drivenCheckpoint');
      const { faultOp, faultsJson } = await import('/host/web/faults.js');
      const { fetchWith } = await import('/host/web-js/admission.js');
      const { request } = await import('/host/web/http-body.js');
      const { fetch } = await import('/host/web-js/ts-fetch.js');
      const url = 'https://api.test/file', results = [];
      faultOp({ answer: url, response: { status: 200, headers: {}, body: 'fixture' } });
      for (const init of [{ method: 'GET', body: 'payload' }, { headers: { 'bad header': 'value' } }]) {
        results.push(await fetchWith(grants, url, init).then(() => 'answered', () => 'rejected'));
        const wasm = await request({ method: 'GET', url, headers: Object.entries(init.headers ?? {}), body: init.body ? btoa(init.body) : '' }, { grantSet: grants, controllers: new Set() });
        results.push(wasm.kind);
      }
      const download = await fetch(url, { exactBodyTo: 'app:/tmp/result' });
      const checkpoint = prepare('digest\n' + JSON.stringify({urls: [[url], ['https://other.test/']]})).split('\n')[0];
      return { checkpoint, results, status: download.status, exactBodyTo: download.exactBodyTo, body: await download.text(), writes: (await import('/host/web-js/storage-fs.js')).writes, hits: faultsJson()[0].hits };
    }, grants);
    expect(result).toEqual({ checkpoint: 'digest driven:0', results: ['rejected', 1, 'rejected', 1], status: 200, exactBodyTo: { path: 'app:/tmp/result', bytes: 7 }, body: '', writes: 1, hits: 1 });
  } finally { await page.close(); server.stop(true); }
}, 30_000);

for (const [name, response] of [
  ['large body', { status: 200, headers: {}, body: 'a'.repeat(70 * 1024) }],
  ['set-cookie', { status: 200, headers: { 'Set-Cookie': 'sid=1' }, body: '' }],
  ['set-cookie2', { status: 200, headers: { 'SET-cookie2': 'sid=1' }, body: '' }],
  ['set-cookie pair array', { status: 200, headers: [['Set-Cookie', 'sid=1'], ['Set-Cookie', 'csrf=2']], body: '' }],
]) test(`invalid fixture: ${name} is refused before arming`, () => {
  expect(faultOp({ answer: 'https://api.test/', response }).malformed).toBe(true);
  expect(faultsJson()).toEqual([]);
  expect(() => parseFaults(`https://api.test/\t-\t-\t0\t1\t${JSON.stringify(response)}`)).toThrow('answer fetch');
});

test('web fetch fixtures accept duplicate non-cookie header pair arrays', () => {
  const response = { status: 200, headers: [['x-dup', 'a'], ['x-dup', 'b']], body: 'ok' };
  expect(faultOp({ answer: 'https://api.test/', response }).error).toBeUndefined();
  const res = answeredFetch(faultsJson()[0].response, { url: 'https://api.test/x', method: 'GET' });
  expect(res.headers.get('x-dup')).toBe('a, b');
});

test('web reload validates the entire carried fixture table before navigation', async () => {
  const { withFaults, faultSpecOf } = await import('../../scripts/agent-launch.mjs');
  const spec = faultSpecOf(['a', 'b'].map(prefix => ({ prefix, hits: 0, armed: true, response: { status: 200, headers: {}, body: 'a'.repeat(40000) } })));
  expect(() => withFaults('http://localhost/?agent=1', spec)).toThrow('64 KiB');
});

test('answers that would overflow the reload table leave it unchanged', () => {
  const response = { status: 200, headers: {}, body: 'a'.repeat(40000) };
  expect(faultOp({ answer: 'https://api.test/a', response }).error).toBeUndefined();
  const before = faultsJson();
  expect(faultOp({ answer: 'https://api.test/b', response }).error).toContain('64 KiB');
  expect(faultsJson()).toEqual(before);
  expect(faultOp({ answer: 'https://api.test/a', response: { ...response, body: '\n'.repeat(40000) } }).error).toContain('64 KiB');
  expect(faultsJson()).toEqual(before);
});

test('an unreadable launch fixture fails instead of opening the live network', () => {
  const previous = globalThis.location;
  const url = new URL('http://localhost/?agent=1');
  url.searchParams.set('failFetch', '1');
  globalThis.location = url;
  try {
    for (const spec of [undefined, 'https://api.test/\t-\t-\t0\t1\t{broken']) {
      globalThis.__exactLaunchFaults = spec;
      expect(() => faultsJson()).toThrow();
    }
  } finally {
    delete globalThis.__exactLaunchFaults;
    if (previous === undefined) delete globalThis.location; else globalThis.location = previous;
  }
});

test('checkpoint fixtures select only matching answers, including passed entries', () => {
  const cp = {urls: [['https://api.test/greeting'], ['https://api.test/other'], []]};
  faultOp({answer: 'https://api.test/greeting', response: {status: 200, headers: {}, body: 'fixture'}});
  expect(checkpointFaults(cp)).toEqual([0]);
  faultOp({fail: 'https://api.test/greeting'});
  expect(checkpointFaults(cp)).toEqual([0]);
  faultOp({pass: 'https://api.test/greeting'});
  expect(checkpointFaults(cp)).toEqual([0]);
  const original = JSON.stringify(cp);
  expect(drivenCheckpoint(`digest\n${original}`)).toBe(`digest driven:0\n${original}`);
});

test('Unicode launch fixtures use the native byte budget', () => {
  const head = 'https://api.test/\t-\t-\t0\t1\t';
  const response = {status: 200, headers: {}, body: '\u2028'};
  response.body += 'a'.repeat(65514 - new TextEncoder().encode(head + JSON.stringify(response)).length);
  const spec = head + JSON.stringify(response);
  expect(new TextEncoder().encode(spec).length).toBe(65514);
  const parsed = parseFaults(spec);
  expect(new TextEncoder().encode(faultSpecOf(parsed)).length).toBe(65516);
  expect(parseFaults(faultSpecOf(parsed))).toEqual(parsed);
  response.body += 'aa';
  expect(() => parseFaults(head + JSON.stringify(response))).toThrow('64 KiB');
});

test('failure evidence survives replacement and reload independently of response hits', () => {
  const prefix = 'https://api.test/';
  faultOp({fail: prefix});
  takeFault(prefix);
  faultOp({answer: prefix, response: {status: 200, headers: {}, body: 'ok'}});
  takeFault(prefix, true);
  globalThis.__exactFaults.entries = parseFaults(faultSpecOf(faultsJson()));
  expect(faultsJson()[0]).toMatchObject({hits: 1, failureHits: 1});
  faultOp({fail: prefix});
  takeFault(prefix);
  expect(parseFaults(faultSpecOf(faultsJson()))[0]).toMatchObject({hits: 1, failureHits: 2});
});

test('answer fetch 4xx and 5xx responses increment failureHits across reload while 2xx does not (LLP 1156.007)', async () => {
  const set = normalized('net.fetch https://api.test');
  faultOp({answer: 'https://api.test/ok', response: {status: 200, headers: {}, body: 'ok'}});
  faultOp({answer: 'https://api.test/missing', response: {status: 404, headers: {}, body: 'nope'}});
  faultOp({answer: 'https://api.test/broken', response: {status: 500, headers: {}, body: 'boom'}});
  expect((await fetchWith(set, 'https://api.test/ok')).status).toBe(200);
  expect((await fetchWith(set, 'https://api.test/missing')).status).toBe(404);
  expect((await fetchWith(set, 'https://api.test/broken')).status).toBe(500);
  const byPrefix = Object.fromEntries(faultsJson().map(f => [f.prefix, {hits: f.hits, failureHits: f.failureHits}]));
  expect(byPrefix).toEqual({
    'https://api.test/ok': {hits: 1, failureHits: 0},
    'https://api.test/missing': {hits: 1, failureHits: 1},
    'https://api.test/broken': {hits: 1, failureHits: 1},
  });
  const reloaded = Object.fromEntries(parseFaults(faultSpecOf(faultsJson())).map(f => [f.prefix, {hits: f.hits, failureHits: f.failureHits}]));
  expect(reloaded).toEqual(byPrefix);
});

test('Chromium gives fixtures the real response properties and request-mode refusals', async () => {
  const { suiteBrowser } = await import('../../scripts/agent-launch.mjs');
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  const headers = {'content-type': 'application/json', 'x-fixture': 'yes', 'access-control-allow-origin': '*', 'access-control-expose-headers': '*'};
  const backend = Bun.serve({port: 0, fetch() { return new Response('{"next":"second"}', {status: 201, headers}); }});
  const server = Bun.serve({port: 0, fetch(req) {
    const path = new URL(req.url).pathname;
    return path.startsWith('/host/')
      ? new Response(hostFixtureFile(resolve(ROOT, '.' + path)), {headers: {'content-type': 'text/javascript'}})
      : new Response('<!doctype html>', {headers: {'content-type': 'text/html'}});
  }});
  const set = normalized(`net.fetch ${backend.url.origin}`);
  const browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const results = await page.evaluate(async ({set, url, headers}) => {
      globalThis.exact = {};
      const {fetchWith} = await import('/host/web-js/admission.js');
      const {faultOp} = await import('/host/web/faults.js');
      const read = async mode => {
        try {
          const r = await fetchWith(set, url, {mode}), clone = r.clone().clone();
          let immutable = false;
          try { clone.headers.set('x-new', 'bad'); } catch (e) { immutable = e instanceof TypeError; }
          const before = clone.bodyUsed, body = await clone.json();
          return {url: clone.url, next: new URL(body.next, clone.url).href, type: clone.type, status: clone.status,
            ok: clone.ok, redirected: clone.redirected, header: clone.headers.get('x-fixture'), immutable, before, after: clone.bodyUsed, originalUsed: r.bodyUsed};
        } catch (e) { return {kind: e.kind}; }
      };
      const modes = ['cors', 'no-cors', 'same-origin'];
      const live = await Promise.all(modes.map(read));
      faultOp({answer: url.split('#')[0], response: {status: 201, headers, body: '{"next":"second"}'}});
      const fixture = await Promise.all(modes.map(read));
      return {live, fixture};
    }, {set, url: new URL('items/first#fragment', backend.url).href, headers});
    expect(results.fixture).toEqual(results.live);
    expect(results.fixture[0]).toMatchObject({type: 'cors', immutable: true, before: false, after: true, originalUsed: false});
    expect(results.fixture.slice(1)).toEqual([{kind: 'Refused'}, {kind: 'Network'}]);
  } finally { await page.close(); server.stop(true); backend.stop(true); }
}, 30_000);

test('answer stream round-trips TSV, isolates from fetch faults, drives Web JS virtual clock, and hands off Web Wasm', async () => {
  const url = 'https://stream.example.test/chat', set = normalized('net.fetch https://stream.example.test');
  // Arm both `answer fetch` and `answer stream` on the same prefix: neither shadows or disarms the other.
  expect(faultOp({ answer: url, response: { status: 200, headers: {}, body: 'fetch-body' } }).error).toBeUndefined();
  const schedule = {
    status: 200,
    headers: { 'x-trace': 'stream-1' },
    mode: 'events',
    steps: [
      { kind: 'event', name: 'chunk', id: '1', data: 'Hel', afterMs: 0 },
      { kind: 'event', name: 'chunk', id: '2', data: 'lo', afterMs: 100 },
      { kind: 'fail', message: 'reset mid-stream', afterMs: 250 },
    ],
  };
  expect(faultOp({ answerStream: url, method: 'POST', stream: schedule }).error).toBeUndefined();

  // Invalid stream fixtures are rejected without mutating the table.
  const snap = faultsJson();
  for (const bad of [
    { status: 302, headers: {}, body: '' },
    { status: 204, headers: {}, body: 'non-empty' },
    { status: 200, headers: { 'content-type': 'application/json' }, mode: 'events', steps: [] },
    { status: 200, headers: {}, mode: 'bytes', steps: [{ kind: 'bytes', base64: '!!!', afterMs: 0 }] },
    { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'event', data: 'a', afterMs: 50 }, { kind: 'event', data: 'b', afterMs: 10 }] },
    { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'end', afterMs: 0 }, { kind: 'event', data: 'late', afterMs: 10 }] },
  ]) {
    expect(faultOp({ answerStream: url, stream: bad }).malformed).toBe(true);
  }
  expect(faultsJson()).toEqual(snap);

  // TSV round-trip through reload preserves both entries independently.
  const { faultSpec } = await import('../../scripts/agent-launch.mjs');
  const reloaded = parseFaults(faultSpec(faultSpecOf(faultsJson())));
  expect(reloaded).toEqual(faultsJson());
  globalThis.__exactFaults.entries = reloaded;

  // Ordinary fetch still hits `answer fetch`, not `answer stream`.
  expect(await (await fetchWith(set, url, { method: 'POST' })).text()).toBe('fetch-body');

  // Web JS streaming fixture drives on virtual clock, excludes `clock settle` (`data: false`), and counts `fail` in `failureHits`.
  const clock = { now: 10, agent: true, timers: [] };
  const ctl = new AbortController();
  let openedCalled = 0;
  ctl.clock = { clock };
  ctl.fixtureOpened = () => { openedCalled++; };
  const received = [];
  const running = request(
    { method: 'POST', url, headers: [], stream: true, streamOpen: true },
    { grantSet: set, controllers: new Set(), controller: ctl, message: m => received.push(m) },
  );
  await Promise.resolve();
  expect(openedCalled).toBe(1);
  expect(received.map(m => [m.head ? 'open' : m.event, m.head ? m.status : m.data])).toEqual([['open', 200], ['chunk', 'Hel']]);
  expect(() => received[0].headers.set('x-mutated', '1')).toThrow(TypeError);
  expect(clock.timers).toHaveLength(1);
  expect(clock.timers[0]).toMatchObject({ due: 110, once: true, data: false, streamFixture: true });

  clock.now = 110;
  clock.timers.shift().action();
  expect(received.map(m => m.data)).toEqual(['', 'Hel', 'lo']);
  expect(clock.timers).toHaveLength(1);
  expect(clock.timers[0].due).toBe(260);

  clock.now = 260;
  clock.timers.shift().action();
  const outcome = await running;
  expect([outcome.kind, new TextDecoder().decode(outcome.body)]).toEqual([1, 'reset mid-stream']);
  const streamEntry = faultsJson().find(f => f.family === 'stream');
  expect(streamEntry).toMatchObject({ hits: 1, failureHits: 1 });

  // Web Wasm (no `controller.clock`) returns kind-12 handoff payload; `bodyFrom` is refused without counting.
  const refused = await request({ method: 'POST', url, headers: [], stream: true, bodyFrom: 'app:/x' }, { grantSet: set, controllers: new Set() });
  expect(refused.kind).toBe(2);
  expect(faultsJson().find(f => f.family === 'stream').hits).toBe(1);
  const wasmHandoff = await request({ method: 'POST', url, headers: [], stream: true, streamOpen: true }, { grantSet: set, controllers: new Set() });
  expect(wasmHandoff.kind).toBe(12);
  expect(JSON.parse(new TextDecoder().decode(wasmHandoff.body))).toMatchObject({ prefix: url, method: 'POST' });

  // Lowercase method normalizes to uppercase; explicit HEAD on streaming 2xx schedule is refused.
  expect(faultOp({ answerStream: url, method: 'HEAD', stream: schedule }).malformed).toBe(true);
  expect(faultOp({ answerStream: 'https://stream.example.test/norm', method: 'post', stream: { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'event', data: 'ok', afterMs: 0 }, { kind: 'end', afterMs: 10 }] } }).error).toBeUndefined();
  expect(faultsJson().find(f => f.prefix === 'https://stream.example.test/norm').method).toBe('POST');

  // Virtual idle timeout records failureHits, synchronous finishFixture fires inside action(),
  // and re-arming the same (prefix, method) while open still credits failureHits to the live entry.
  const idleUrl = 'https://stream.example.test/idle';
  expect(faultOp({ answerStream: idleUrl, method: 'POST', stream: { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'event', data: 'first', afterMs: 0 }, { kind: 'event', data: 'late', afterMs: 300 }] } }).error).toBeUndefined();
  const idleClock = { now: 0, agent: true, timers: [] };
  const idleCtl = new AbortController();
  const syncEvents = [];
  idleCtl.clock = { clock: idleClock };
  idleCtl.fixtureOpened = () => {};
  idleCtl.finishFixture = o => syncEvents.push(['sync-finish', o.kind, new TextDecoder().decode(o.body)]);
  const idleRun = request(
    { method: 'POST', url: idleUrl, headers: [], stream: true, idleTimeoutMs: 100 },
    { grantSet: set, controllers: new Set(), controller: idleCtl, message: () => {} },
  );
  await Promise.resolve();
  // Re-arm same (prefix, method) while the earlier stream is still open; also arm a GET rule on same prefix.
  expect(faultOp({ answerStream: idleUrl, method: 'POST', stream: { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'end', afterMs: 500 }] } }).error).toBeUndefined();
  expect(faultOp({ answerStream: idleUrl, method: 'GET', stream: { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'end', afterMs: 500 }] } }).error).toBeUndefined();
  idleClock.now = 100;
  idleClock.timers.shift().action();
  syncEvents.push(['after-action']);
  await idleRun;
  // Terminal delivery fired synchronously BEFORE after-action, credited POST failureHits, and left GET untouched.
  expect(syncEvents).toEqual([['sync-finish', 10, 'nothing arrived for 100 ms'], ['after-action']]);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === idleUrl && f.method === 'POST').failureHits).toBe(1);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === idleUrl && f.method === 'GET').failureHits).toBe(0);

  // Buffered `bytes` schedule without protocol.bytes marks fixtureOpened, honors schedule offsets, and counts `fail`.
  const bytesUrl = 'https://stream.example.test/bytes-fail';
  expect(faultOp({ answerStream: bytesUrl, stream: { status: 200, headers: {}, mode: 'bytes', steps: [{ kind: 'bytes', base64: 'YQ==', afterMs: 50 }, { kind: 'fail', message: 'truncated', afterMs: 120 }] } }).error).toBeUndefined();
  const bClock = { now: 0, agent: true, timers: [] };
  const bCtl = new AbortController();
  let bOpened = 0;
  bCtl.clock = { clock: bClock };
  bCtl.fixtureOpened = () => { bOpened++; };
  const bRun = request({ method: 'GET', url: bytesUrl, headers: [], stream: true }, { grantSet: set, controllers: new Set(), controller: bCtl, message: () => {} });
  await Promise.resolve();
  expect(bOpened).toBe(1);
  expect(bClock.timers).toHaveLength(1);
  expect(bClock.timers[0].due).toBe(50);
  bClock.now = 50;
  bClock.timers.shift().action();
  expect(bClock.timers).toHaveLength(1);
  expect(bClock.timers[0].due).toBe(120);
  bClock.now = 120;
  bClock.timers.shift().action();
  const bOut = await bRun;
  expect([bOut.kind, new TextDecoder().decode(bOut.body)]).toEqual([1, 'truncated']);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === bytesUrl).failureHits).toBe(1);

  // Delayed buffered 4xx: Web JS marks fixtureOpened and defers hits/failureHits (abort leaves 0/0);
  // Web Wasm hands off kind 12 without counting eagerly; delivered buffered headers are immutable.
  const delayUrl = 'https://stream.example.test/delay-429';
  expect(faultOp({ answerStream: delayUrl, stream: { status: 429, headers: { 'retry-after': '5' }, body: 'slow down', afterMs: 200 } }).error).toBeUndefined();
  const dClock = { now: 0, agent: true, timers: [] };
  const dCtl = new AbortController();
  let dOpened = 0;
  dCtl.clock = { clock: dClock };
  dCtl.fixtureOpened = () => { dOpened++; };
  const dRun = request({ method: 'GET', url: delayUrl, headers: [], stream: true }, { grantSet: set, controllers: new Set(), controller: dCtl, message: () => {} });
  await Promise.resolve();
  expect(dOpened).toBe(1);
  expect(dClock.timers).toHaveLength(1);
  expect(dClock.timers[0]).toMatchObject({ due: 200, once: true, data: true });
  dCtl.abort();
  const dOut = await dRun;
  expect(dOut.kind).toBe(4);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === delayUrl)).toMatchObject({ hits: 0, failureHits: 0 });
  const wasmDelay = await request({ method: 'GET', url: delayUrl, headers: [], stream: true }, { grantSet: set, controllers: new Set() });
  expect(wasmDelay.kind).toBe(12);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === delayUrl)).toMatchObject({ hits: 0, failureHits: 0 });
  // When delivered on Web JS, counts 1/1 and exposes immutable headers.
  const dCtl2 = new AbortController();
  dCtl2.clock = { clock: dClock };
  const dRun2 = request({ method: 'GET', url: delayUrl, headers: [], stream: true }, { grantSet: set, controllers: new Set(), controller: dCtl2, message: () => {} });
  await Promise.resolve();
  dClock.now = 200;
  dClock.timers.shift().action();
  const dOut2 = await dRun2;
  expect(dOut2.status).toBe(429);
  expect(() => dOut2.headersObj.set('x-bad', '1')).toThrow(TypeError);
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === delayUrl)).toMatchObject({ hits: 1, failureHits: 1 });

  // `pass stream` disarms only the stream rule, keeping `answer fetch` armed.
  expect(faultOp({ passStream: url }).error).toBeUndefined();
  expect(faultsJson().find(f => f.family === 'stream' && f.prefix === url).armed).toBe(false);
  expect(faultsJson().find(f => !f.family && f.prefix === url).armed).toBe(true);
});

test('fail source / pass source round-trip TSV, isolate from fetch faults, and drive web-js resources & mutations', async () => {
  const lines = [];
  setFaultLog(line => lines.push(line));
  expect(faultOp({ failSource: 'loadItems', message: 'disk full', times: 2 }).error).toBeUndefined();
  // Checkpoint selection ignores source faults even when the prefix matches a URL.
  expect(checkpointFaults({ urls: [['loadItems']] })).toEqual([]);
  expect(faultOp({ fail: 'loadItems' }).error).toBeUndefined();
  expect(faultsJson().find(f => f.family === 'source' && f.prefix === 'loadItems')).toMatchObject({
    family: 'source', prefix: 'loadItems', message: 'disk full', times: 2, left: 2, hits: 0, failureHits: 0, armed: true,
  });

  // First hit decrements left and logs; reload round-trip preserves family, message, counts, and armed flag.
  expect(takeSourceFault('loadItems')).toBe('disk full');
  expect(lines.at(-1)).toBe('source failed (driver fault): loadItems: disk full');
  const { faultSpec } = await import('../../scripts/agent-launch.mjs');
  const spec = faultSpec(faultSpecOf(faultsJson()));
  globalThis.__exactFaults.entries = parseFaults(spec);
  expect(faultsJson().find(f => f.family === 'source' && f.prefix === 'loadItems')).toMatchObject({
    family: 'source', prefix: 'loadItems', message: 'disk full', times: 2, left: 1, hits: 1, failureHits: 1, armed: true,
  });

  // Second hit spends times=2; third call passes through.
  expect(takeSourceFault('loadItems')).toBe('disk full');
  expect(takeSourceFault('loadItems')).toBeNull();
  expect(faultsJson().find(f => f.family === 'source' && f.prefix === 'loadItems')).toMatchObject({
    left: 0, hits: 2, failureHits: 2,
  });

  // Re-arm without message uses default message; passSource disarms only the source rule.
  expect(faultOp({ failSource: 'loadItems' }).error).toBeUndefined();
  expect(takeSourceFault('loadItems')).toBe('source failed (driver fault)');
  expect(faultOp({ passSource: 'loadItems' }).error).toBeUndefined();
  expect(faultsJson().find(f => f.family === 'source' && f.prefix === 'loadItems').armed).toBe(false);
  expect(faultsJson().find(f => !f.family && f.prefix === 'loadItems').armed).toBe(true);
  expect(faultOp({ passSource: 'neverArmed' }).error).toContain('no source fault was armed');

  // End-to-end web-js `res` and `mut` behavior under `failSource`:
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-source-fault-rt-'));
  const REAL = ['rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'strings.js', 'held.js', 'font-family.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js', 'shape.js', 'persist.js', 'store.js'];
  stageRuntime(dir, REAL);
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  writeFileSync(resolve(dir, 'faults.js'), hostFixtureFile(resolve(ROOT, 'host/web/faults.js')));
  const { sig, W, commit, res, mut, data, Resources, Mutations } = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
  const { Failed } = await import(pathToFileURL(resolve(dir, 'shape.js')).href);
  let dataCalls = 0;
  data.answer = (source, args) => { dataCalls++; return { v: `${source}:${args[0] ?? ''}` }; };
  data.reserved = { exactPage: () => ({ platform: 'web' }) };
  try {
    faultOp({ failSource: 'loadItems', message: 'db locked', times: 1 });
    faultOp({ failSource: 'saveItem', message: 'read only', times: 1 });

    // Resource WITH placeholder renders placeholder and sets failed/failure without calling data.answer.
    const rev = sig('v1');
    const items = res('items', 'loadItems', () => [rev()], undefined, undefined, 's', () => 'fallback');
    expect(items()).toBe('fallback');
    expect(items.f()).toBe(true);
    expect(items.e()).toEqual(['error', 'db locked', '']);
    expect(dataCalls).toBe(0);

    // Spent (`times: 1`): next argument change calls data.answer and recovers.
    commit(() => W(rev, 'v2'));
    expect(items()).toBe('loadItems:v2');
    expect(items.f()).toBe(false);
    expect(dataCalls).toBe(1);

    // Resource WITHOUT placeholder refuses initial read when faulted.
    faultOp({ failSource: 'noFallback', message: 'cannot boot' });
    const bare = res('bare', 'noFallback', () => [], undefined, undefined, 's', undefined);
    expect(() => bare()).toThrow(Failed);

    // Mutation records failure without throwing or calling data.answer, then recovers on next call.
    const slot = sig(null);
    const save = mut('save', slot, [], 's', 0);
    commit(() => save.send('saveItem', ['x'], []));
    expect(save.f()).toBe(true);
    expect(save.e()).toEqual(['error', 'read only', '']);
    expect(dataCalls).toBe(1);
    commit(() => save.send('saveItem', ['y'], []));
    expect(save.f()).toBe(false);
    expect(slot()).toBe('saveItem:y');
    expect(dataCalls).toBe(2);
    expect(Resources.length).toBeGreaterThan(0);
    expect(Mutations.length).toBeGreaterThan(0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('hold fetch / release fetch parks requests, honors virtual timeouts, let-go, FIFO release, reload, and refuses wasm', async () => {
  const prefix = 'https://hold.example.test/api', urlA = `${prefix}/a`, urlB = `${prefix}/b`;
  const set = normalized('net.fetch https://hold.example.test');
  const prevClock = rt.clock, prevLetGo = rt.LetGo;
  const clock = rt.clock = { now: 10, agent: true, timers: [] };
  const LetGo = rt.LetGo = [];
  try {
    // 1. Arm hold orthogonally alongside an answer on the same prefix; fetchMatches sees hold.
    expect(faultOp({ hold: prefix }).error).toBeUndefined();
    expect(faultOp({ answer: prefix, response: { status: 200, headers: {}, body: 'answered' } }).error).toBeUndefined();
    expect(faultMatches(urlA)).toBe(true);

    // 2. Wasm web host explicitly refuses hold rules instead of silently ignoring them.
    const wasmRefused = await request({ method: 'GET', url: urlA, headers: [] }, { grantSet: set, controllers: new Set() });
    expect(wasmRefused.kind).toBe(2);
    expect(new TextDecoder().decode(wasmRefused.body)).toContain('wasm web host');

    // 3. SSR __exactRender defers held fetches without parking or hitting.
    globalThis.__exactRender = true;
    try {
      expect(await fetchWith(set, urlA).catch(e => e)).toMatchObject({ renderDeferred: true });
      expect(faultsJson().find(f => f.family === 'hold').hits).toBe(0);
    } finally { delete globalThis.__exactRender; }

    // 4. Ungranted fetch fails immediately without parking.
    const badGrant = await fetchWith(set, 'https://other.example.test/x').catch(e => e);
    expect(badGrant.kind).toBe('Refused');

    // 5. Park two requests (A then B) and verify FIFO release against a newly armed answer.
    const order = [];
    const callA = { plain: 1 }, callB = { plain: 1 };
    const pA = fetchWith(set, urlA, {}, null, undefined, undefined, 'app', false, undefined, { call: callA, kind: 'plain' })
      .then(async r => { order.push('A:' + await r.text()); });
    const pB = fetchWith(set, urlB, {}, null, undefined, undefined, 'app', false, undefined, { call: callB, kind: 'plain' })
      .then(async r => { order.push('B:' + await r.text()); });
    await Promise.resolve();
    expect(callA.plain).toBe(0);
    expect(callA.parked).toBe(1);
    expect(faultsJson().find(f => f.family === 'hold')).toMatchObject({ armed: true, hits: 2, failureHits: 0, parked: 2 });
    // Replace answer while held; release must consult the NEW table in FIFO order.
    expect(faultOp({ answer: urlA, response: { status: 200, headers: {}, body: 'first' } }).error).toBeUndefined();
    expect(faultOp({ answer: urlB, response: { status: 200, headers: {}, body: 'second' } }).error).toBeUndefined();
    expect(faultOp({ release: prefix }).error).toBeUndefined();
    await Promise.all([pA, pB]);
    expect(order).toEqual(['A:first', 'B:second']);
    expect(callA.parked).toBe(0);

    // 6. Empty release fails explicitly.
    expect(faultOp({ release: prefix }).error).toContain('matched no armed hold or parked fetch');

    // 7. Virtual exactTimeout while held: timer has data=false, fetchHold=true (excluded from clock settle),
    //    fires on explicit clock advance and credits failureHits ONCE.
    expect(faultOp({ hold: prefix }).error).toBeUndefined();
    const callT = { plain: 1 };
    const timed = fetchWith(set, urlA, { exactTimeout: 100 }, null, undefined, undefined, 'app', false, undefined, { call: callT, kind: 'plain' }).catch(e => e);
    await Promise.resolve();
    expect(clock.timers).toHaveLength(1);
    expect(clock.timers[0]).toMatchObject({ due: 110, data: false, fetchHold: true });
    clock.now = 110;
    clock.timers[0].action();
    expect((await timed).kind).toBe('Timeout');
    expect(faultsJson().find(f => f.family === 'hold')).toMatchObject({ failureHits: 1, parked: 0 });

    // 8. Safe-request let-go prunes parked fetch immediately; TSV launch round-trip carries armed hold.
    const owner = { parallel: false, ticket: { id: 1 }, gone: false };
    owner.ticket.owner = owner;
    const callLG = { plain: 1, ticket: owner.ticket };
    const lg = fetchWith(set, urlA, {}, null, undefined, undefined, 'app', false, undefined, { call: callLG, kind: 'plain' }).catch(e => e);
    await Promise.resolve();
    expect(faultsJson().find(f => f.family === 'hold').parked).toBe(1);
    owner.gone = true;
    for (const f of [...LetGo]) f();
    expect((await lg).kind).toBe('Aborted');
    expect(faultsJson().find(f => f.family === 'hold').parked).toBe(0);

    const { faultSpec } = await import('../../scripts/agent-launch-facts.mjs');
    const carried = parseFaults(faultSpec(faultSpecOf(faultsJson())));
    expect(carried.find(f => f.family === 'hold')).toMatchObject({ family: 'hold', prefix, armed: true, failureHits: 1 });
  } finally {
    rt.clock = prevClock;
    rt.LetGo = prevLetGo;
  }
});

test('answer fetch records issue order, headers, no-cors, ceiling refusals, and non-captured bodies without readers or Blob global', async () => {
  const base = 'https://inspect.example.test';
  const set = normalized(`net.fetch ${base}`);
  const prevClock = rt.clock, prevLetGo = rt.LetGo, prevDrive = rt.drive;
  const clock = { now: 0, timers: [] };
  rt.clock = clock;
  rt.LetGo = [];
  rt.drive = () => {};
  try {
    // 1. Delayed answer + immediate answer preserve issue order; Uint8Array mutation after call is ignored.
    expect(faultOp({ answer: `${base}/v1/seq`, method: 'POST', response: { status: 204, headers: {}, body: '', afterMs: 200 } }).error).toBeUndefined();
    const mutBuf = new Uint8Array([65]); // 'A'
    const p1 = fetchWith(set, `${base}/v1/seq`, {
      method: 'POST',
      headers: { authorization: 'Bearer hidden', cookie: 's=1', 'proxy-authorization': 'Basic p', 'x-tag': 'first' },
      body: mutBuf,
    }, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
    mutBuf[0] = 66; // Mutate immediately after call: snapshot must keep 'A'.
    expect(fetchesJson(true)[0].last.body).toBe('A');
    expect(fetchesJson(true)[0].last.headers).toMatchObject({ authorization: null, 'x-tag': 'first' });

    expect(faultOp({ answer: `${base}/v1/seq`, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    await fetchWith(set, `${base}/v1/seq`, { method: 'POST', headers: { 'x-tag': 'second' }, body: 'B' });
    clock.now = 200;
    for (const t of [...clock.timers]) t.action();
    await p1;
    const seqRec = fetchesJson(true).find(f => f.prefix === `${base}/v1/seq`);
    expect(seqRec.times).toBe(2);
    expect(seqRec.last.body).toBe('B');
    expect(seqRec.last.headers['x-tag']).toBe('second');

    // 2. Astra R3 #5: hold POST 1 at /api/first, answer POST 2 at /api/second, release POST 1 ->
    //    /api has times == 2 and keeps POST 2 as last (and POST 1 kept its pre-mutation bytes if last).
    expect(faultOp({ answer: `${base}/api`, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    expect(faultOp({ hold: `${base}/api/first`, method: 'POST' }).error).toBeUndefined();
    const heldBuf = new Uint8Array([88]); // 'X'
    const heldP = fetchWith(set, `${base}/api/first`, { method: 'POST', body: heldBuf }, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
    heldBuf[0] = 89;
    await Promise.resolve();
    // Hold itself records nothing in Slice 1.
    expect(fetchesJson(true).find(f => f.prefix === `${base}/api/first`)).toBeUndefined();
    await fetchWith(set, `${base}/api/second`, { method: 'POST', body: '{"id":2}' });
    expect(faultOp({ release: `${base}/api/first`, method: 'POST' }).error).toBeUndefined();
    await heldP;
    const apiRec = fetchesJson(true).find(f => f.prefix === `${base}/api`);
    expect(apiRec.times).toBe(2);
    expect(apiRec.last.body).toBe('{"id":2}');

    // 3. Astra R3 #6 + R2 #6: no-cors opaque response and maxResponseBytes refusal STILL record on both web executors.
    expect(faultOp({ answer: `${base}/v1/check`, response: { status: 200, headers: {}, body: 'abcd' } }).error).toBeUndefined();
    expect((await fetchWith(set, `${base}/v1/check`, { method: 'GET', mode: 'no-cors' }).catch(e => e)).kind).toBe('Refused');
    expect((await fetchWith(set, `${base}/v1/check`, { method: 'GET', exactIndependentHttp: { maxResponseBytes: 2 } }).catch(e => e)).kind).toBe('Refused');
    const wasmNoCors = await request({ method: 'GET', url: `${base}/v1/check`, headers: [], mode: 'no-cors' }, { grantSet: set, controllers: new Set() });
    expect(wasmNoCors.kind).toBe(2);
    const wasmBig = await request({ method: 'GET', url: `${base}/v1/check`, headers: [], maxResponseBytes: 2 }, { grantSet: set, controllers: new Set() });
    expect(wasmBig.kind).toBe(2);
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/check`).times).toBe(4);
    expect(faultsJson().find(f => f.prefix === `${base}/v1/check`).hits).toBe(0);

    // 4. Astra R3 #3 + #1: ReadableStream / Blob / FormData / >64 KiB / binary record synchronously without
    //    opening any reader, and work even if Blob/FormData/ReadableStream globals are absent.
    let streamReads = 0;
    const openStream = new ReadableStream({ start() {}, pull() { streamReads++; } }, { highWaterMark: 0 });
    expect(faultOp({ answer: `${base}/v1/body`, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: openStream, duplex: 'half' });
    expect(streamReads).toBe(0);
    expect(openStream.locked).toBe(false);
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).last.bodyUnreadable).toContain('ReadableStream');

    await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: new Blob(['hello']) });
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).last.bodyUnreadable).toContain('Blob');

    await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: new Uint8Array(65 * 1024) });
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).last).toMatchObject({ body: null, bodyOverLimit: true, bodyBytes: 65 * 1024 });

    await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: new Uint8Array([0xff, 0xfe]) });
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).last).toMatchObject({ body: null, bodyBinary: true, bodyBytes: 2 });

    // Guard missing Blob/FormData globals (SSR VM).
    const savedBlob = globalThis.Blob, savedFormData = globalThis.FormData;
    try {
      globalThis.Blob = undefined;
      globalThis.FormData = undefined;
      await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: '{"ok":true}' });
      expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).last.body).toBe('{"ok":true}');
    } finally {
      globalThis.Blob = savedBlob;
      globalThis.FormData = savedFormData;
    }

    // 5. `fail fetch` and aborted requests record nothing.
    expect(faultOp({ fail: `${base}/v1/fail` }).error).toBeUndefined();
    expect((await fetchWith(set, `${base}/v1/fail`, { method: 'POST', body: '{}' }).catch(e => e)).kind).toBe('Network');
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/fail`)).toBeUndefined();
    const ac = new AbortController();
    ac.abort('stop');
    const beforeAbort = fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).times;
    expect(await fetchWith(set, `${base}/v1/body`, { method: 'POST', body: '{}', signal: ac.signal }).catch(e => e)).toBe('stop');
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/body`).times).toBe(beforeAbort);


    // 6. Request-side refusals (only-if-cached, cross-origin mode same-origin) must NOT record a hit
    //    on either web executor, while response-side no-cors refusal still records.
    const sameOriginUrl = `${globalThis.location?.origin ?? 'http://localhost'}/v1/cache-only`;
    const bothGrants = normalized(`net.fetch ${base}\nnet.fetch ${new URL(sameOriginUrl).origin}`);
    expect(faultOp({ answer: sameOriginUrl, response: { status: 200, headers: {}, body: 'ok' } }).error).toBeUndefined();
    expect((await fetchWith(bothGrants, sameOriginUrl, { method: 'GET', cache: 'only-if-cached' }).catch(e => e)).kind).toBe('Network');
    expect((await request({ method: 'GET', url: sameOriginUrl, headers: [], cache: 'only-if-cached' }, { grantSet: bothGrants, controllers: new Set() })).kind).toBe(1);
    expect(fetchesJson(true).find(f => f.prefix === sameOriginUrl)).toBeUndefined();

    expect(faultOp({ answer: `${base}/v1/same-origin`, response: { status: 200, headers: {}, body: 'ok' } }).error).toBeUndefined();
    expect((await fetchWith(bothGrants, `${base}/v1/same-origin`, { method: 'GET', mode: 'same-origin' }).catch(e => e)).kind).toBe('Network');
    expect((await request({ method: 'GET', url: `${base}/v1/same-origin`, headers: [], mode: 'same-origin' }, { grantSet: bothGrants, controllers: new Set() })).kind).toBe(1);
    expect(fetchesJson(true).find(f => f.prefix === `${base}/v1/same-origin`)).toBeUndefined();

    // 7. Held request with exactTimeout: 1 released after controlled performance.now() > 1 ms
    //    (virtual clock unmoved) keeps origin/main's Refused outcome on no-cors and maxResponseBytes
    //    and records the match, without wall-clock sleeps.
    const heldCheck = `${base}/v1/held-timeout`;
    expect(faultOp({ hold: heldCheck }).error).toBeUndefined();
    expect(faultOp({ answer: heldCheck, response: { status: 200, headers: {}, body: 'abcd' } }).error).toBeUndefined();
    const origPerfNow = performance.now;
    let fakePerfNow = 1000;
    performance.now = () => fakePerfNow;
    try {
      const heldNoCors = fetchWith(set, heldCheck, { method: 'GET', mode: 'no-cors', exactTimeout: 1 }, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
      const heldCeil = fetchWith(set, heldCheck, { method: 'GET', exactIndependentHttp: { maxResponseBytes: 2 }, exactTimeout: 1 }, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
      await Promise.resolve();
      expect(faultsJson().find(f => f.prefix === heldCheck && f.family === 'hold')?.parked).toBe(2);
      fakePerfNow += 10;
      expect(faultOp({ release: heldCheck }).error).toBeUndefined();
      const errNoCors = await heldNoCors.catch(e => e);
      const errCeil = await heldCeil.catch(e => e);
      expect(errNoCors).toMatchObject({ kind: 'Refused' });
      expect(errNoCors.message).toContain('response URL is unavailable');
      expect(errCeil).toMatchObject({ kind: 'Refused' });
      expect(errCeil.message).toContain('HTTP response exceeds limit');
      expect(fetchesJson(true).find(f => f.prefix === heldCheck).times).toBe(2);
    } finally {
      performance.now = origPerfNow;
    }

    // 8. URLSearchParams uses platform intrinsics even when overridden or throwing, and skips
    //    allocating when entries or length already exceed 64 KiB.
    const formUrl = `${base}/v1/form`;
    expect(faultOp({ answer: formUrl, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    const customParams = new URLSearchParams([['ok', 'yes']]);
    customParams.toString = () => 'display';
    await fetchWith(set, formUrl, { method: 'POST', body: customParams });
    expect(fetchesJson(true).find(f => f.prefix === formUrl).last.body).toBe('ok=yes');
    const throwingParams = new URLSearchParams([['ok', 'yes']]);
    throwingParams.toString = () => { throw new Error('boom'); };
    expect((await fetchWith(set, formUrl, { method: 'POST', body: throwingParams })).status).toBe(204);
    expect(fetchesJson(true).find(f => f.prefix === formUrl).last.body).toBe('ok=yes');
    expect(fetchesJson(true).find(f => f.prefix === formUrl).times).toBe(2);

    // 9. TypedArray / DataView / ArrayBuffer capture uses intrinsic getters (never calls throwing
    //    or lying own getters, never breaks a valid POST).
    const binUrl = `${base}/v1/bin-intrinsic`;
    expect(faultOp({ answer: binUrl, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    const throwingU8 = new Uint8Array([97, 98]);
    Object.defineProperty(throwingU8, 'byteLength', { get() { throw new Error('boom'); } });
    expect((await fetchWith(set, binUrl, { method: 'POST', body: throwingU8 })).status).toBe(204);
    expect(fetchesJson(true).find(f => f.prefix === binUrl).last.body).toBe('ab');
    const lyingU8 = new Uint8Array([97, 98]);
    Object.defineProperty(lyingU8, 'byteLength', { get() { return 1; } });
    expect((await fetchWith(set, binUrl, { method: 'POST', body: lyingU8 })).status).toBe(204);
    expect(fetchesJson(true).find(f => f.prefix === binUrl).last.body).toBe('ab');
    const dvBuf = new Uint8Array([120, 99, 100, 121]).buffer;
    const lyingDv = new DataView(dvBuf, 1, 2);
    Object.defineProperty(lyingDv, 'byteLength', { get() { throw new Error('dv boom'); } });
    expect((await fetchWith(set, binUrl, { method: 'POST', body: lyingDv })).status).toBe(204);
    expect(fetchesJson(true).find(f => f.prefix === binUrl).last.body).toBe('cd');
    const lyingAb = new Uint8Array([101, 102]).buffer;
    Object.defineProperty(lyingAb, 'byteLength', { get() { return 1; } });
    expect((await fetchWith(set, binUrl, { method: 'POST', body: lyingAb })).status).toBe(204);
    expect(fetchesJson(true).find(f => f.prefix === binUrl).last.body).toBe('ef');

    // 10. Leading UTF-8 BOM is preserved (ignoreBOM: true), matching native.
    const bomUrl = `${base}/v1/bom`;
    expect(faultOp({ answer: bomUrl, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    await fetchWith(set, bomUrl, { method: 'POST', body: '\uFEFFsample' });
    expect(fetchesJson(true).find(f => f.prefix === bomUrl).last.body).toBe('\uFEFFsample');
    await fetchWith(set, bomUrl, { method: 'POST', body: new Uint8Array([0xef, 0xbb, 0xbf, 115, 97, 109, 112, 108, 101]) });
    expect(fetchesJson(true).find(f => f.prefix === bomUrl).last.body).toBe('\uFEFFsample');

    // 11. A plain read gives each fixture's count alone: a request may carry a secret in any header name, header value,
    //     body or URL, on either web executor. A revealed read adds the headers and body, never the URL; a header named
    //     `__proto__` is kept as natively.
    const sentinel = 'sentinel-7f3a';
    const secUrl = `${base}/v1/carried`;
    expect(faultOp({ answer: secUrl, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    const carried = [['X-API-Key', ` ${sentinel} `], [`x-${sentinel}`, 'name'], ['__proto__', 'marker']];
    const carriedBody = JSON.stringify({ refresh_token: sentinel, [sentinel]: 1 });
    await fetchWith(set, `${secUrl}?key=${sentinel}#access_token=${sentinel}`, { method: 'POST', headers: carried, body: carriedBody });
    await request({ method: 'POST', url: `${secUrl}?key=${sentinel}#access_token=${sentinel}`, headers: carried, body: btoa(carriedBody) }, { grantSet: set, controllers: new Set() });
    const plain = fetchesJson(false).find(f => f.prefix === secUrl);
    expect(plain).toEqual({ prefix: secUrl, method: 'POST', times: 2 });
    expect(JSON.stringify(fetchesJson(false))).not.toContain(sentinel);
    const revealed = JSON.parse(JSON.stringify(fetchesJson(true).find(f => f.prefix === secUrl)));
    expect(revealed.last.body).toBe(carriedBody);
    expect(Object.hasOwn(revealed.last.headers, '__proto__')).toBe(true);
    expect(revealed.last.headers).toMatchObject({ 'x-api-key': sentinel, [`x-${sentinel}`]: 'name' });
    expect(JSON.stringify(revealed)).not.toContain('key=');
    expect(JSON.stringify(revealed)).not.toContain('access_token');

    // 12. An app's `TextEncoder` hook (Astra R8 #3) changes neither the answer nor the record: with `encode` throwing on
    //     each request body, a small body is captured, and a large string, form or held string records over the limit.
    const bigUrl = `${base}/v1/big-str`;
    expect(faultOp({ answer: bigUrl, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    const origEncode = TextEncoder.prototype.encode;
    TextEncoder.prototype.encode = function (input) {
      if (input === 'ordinary-body' || input?.length >= 40_000) throw new Error('encoder hook');
      return origEncode.call(this, input);
    };
    try {
      expect((await fetchWith(set, bigUrl, { method: 'POST', body: 'ordinary-body' })).status).toBe(204);
      expect(fetchesJson(true).find(f => f.prefix === bigUrl).last.body).toBe('ordinary-body');

      const hugeStr = 'x'.repeat(8_000_000);
      await fetchWith(set, bigUrl, { method: 'POST', body: hugeStr });
      expect(fetchesJson(true).find(f => f.prefix === bigUrl).last).toMatchObject({ body: null, bodyOverLimit: true });

      const hugeParams = new URLSearchParams([['big', hugeStr]]);
      await fetchWith(set, bigUrl, { method: 'POST', body: hugeParams });
      expect(fetchesJson(true).find(f => f.prefix === bigUrl).last).toMatchObject({ body: null, bodyOverLimit: true });

      const heldBig = `${base}/v1/held-big`;
      expect(faultOp({ hold: heldBig, method: 'POST' }).error).toBeUndefined();
      expect(faultOp({ answer: heldBig, method: 'POST', response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
      const heldBigP = fetchWith(set, heldBig, { method: 'POST', body: hugeStr }, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
      await Promise.resolve();
      expect(faultOp({ release: heldBig, method: 'POST' }).error).toBeUndefined();
      await heldBigP;
      expect(fetchesJson(true).find(f => f.prefix === heldBig).last).toMatchObject({ body: null, bodyOverLimit: true });

      // Multi-byte string with length <= 64 KiB whose UTF-8 byte length > 64 KiB records exact bodyBytes.
      await fetchWith(set, bigUrl, { method: 'POST', body: 'é'.repeat(40_000) });
      expect(fetchesJson(true).find(f => f.prefix === bigUrl).last).toMatchObject({ body: null, bodyOverLimit: true, bodyBytes: 80_000 });
    } finally {
      TextEncoder.prototype.encode = origEncode;
    }

    // 13. A methodless fixture keeps its last request's method, uppercased, on both web executors (Astra R8 #2). A
    //     request whose capture throws (here an app replaced the Headers iterator, which the wasm executor's own reply
    //     also reads) is answered and counted all the same, and its record says it could not be read.
    const anyUrl = `${base}/v1/any`;
    expect(faultOp({ answer: anyUrl, response: { status: 204, headers: {}, body: '' } }).error).toBeUndefined();
    await fetchWith(set, anyUrl, { method: 'patch', body: '{}' });
    expect(fetchesJson(true).find(f => f.prefix === anyUrl).last.method).toBe('PATCH');
    await request({ method: 'GET', url: anyUrl, headers: [] }, { grantSet: set, controllers: new Set() });
    expect(fetchesJson(true).find(f => f.prefix === anyUrl).last.method).toBe('GET');
    const iterate = Headers.prototype[Symbol.iterator];
    Headers.prototype[Symbol.iterator] = () => { throw new Error('iterator hook'); };
    try {
      expect((await fetchWith(set, anyUrl, { method: 'POST', body: '{}' })).status).toBe(204);
    } finally {
      Headers.prototype[Symbol.iterator] = iterate;
    }
    const unread = fetchesJson(true).find(f => f.prefix === anyUrl);
    expect(unread.times).toBe(3);
    expect(unread.last).toEqual({ unreadable: true });
  } finally {
    rt.clock = prevClock;
    rt.LetGo = prevLetGo;
    rt.drive = prevDrive;
  }
});

test('a driven checkpoint revalidates URL fixtures beside a carried source rule, and refuses other carried rules', () => {
  // The render carried `feed`'s rule (here disarmed, `pass source`) and settled its rows; an `answer fetch` matching
  // the answer's URL still names it.
  expect(faultOp({ failSource: 'feed', times: 1 }).error).toBeUndefined();
  expect(faultOp({ passSource: 'feed' }).error).toBeUndefined();
  expect(faultOp({ answer: 'https://api.test/feed', response: { status: 200, headers: {}, body: '"MOCK"' } }).error).toBeUndefined();
  const withUrl = {
    location: '/', time: 0, logic: null,
    answers: [['r', 'feed', [], 'SERVER']],
    urls: [['https://api.test/feed']],
    pending: [],
    faults: 'feed\t1\t1\t0\t0\t{"source":true}\t0\n',
  };
  const nonSource = faultsJson().filter(f => f.family !== 'source');
  const other = new TextEncoder().encode(faultSpecOf(nonSource)).length + 1
    + nonSource.reduce((n, f) => n + 20 - String(f.hits).length - String(f.failureHits ?? 0).length, 0);
  expect(checkpointFaults(withUrl)).toEqual([0]);
  expect(drivenCheckpoint(`digest\n${JSON.stringify(withUrl)}`)).toBe(`digest driven:0;${other}\n${JSON.stringify(withUrl)}`);
  const withoutUrl = { ...withUrl, urls: [[]] };
  expect(checkpointFaults(withoutUrl)).toEqual([]);
  expect(drivenCheckpoint(`digest\n${JSON.stringify(withoutUrl)}`)).toBe(`digest driven:;${other}\n${JSON.stringify(withoutUrl)}`);
  for (const faults of ['', 'https://api.test/feed\t1\t1\t0\t1\t\t0', 'feed\t-\t-\t0\t1\t{"holdSource":true}\t0', ['feed\t1\t0\t1\t1\t{"source":true}\t1']]) {
    expect(() => checkpointFaults({ answers: [], urls: [], faults })).toThrow();
    const raw = `digest\n${JSON.stringify({ answers: [], urls: [], faults })}`;
    // Wasm hands unreadable checkpoints to `read_checkpoint`, which logs and boots fresh.
    expect(drivenCheckpoint(raw)).toBe(`digest driven:\n${raw.slice(7)}`);
  }
  expect(drivenCheckpoint('digest\n{broken')).toBe('digest driven:\n{broken');
  expect(drivenCheckpoint('digest\nnull')).toBe('digest driven:\nnull');
});

test('a carried source rule that would take the table past its bound is refused, leaving the table', () => {
  const big = 'x'.repeat(35000);
  expect(faultOp({ answer: 'https://api.test/a', response: { status: 200, headers: {}, body: big } }).error).toBeUndefined();
  const before = JSON.stringify(faultsJson());
  const faults = `two\t-\t-\t0\t1\t${JSON.stringify({ source: true, message: big })}\t0`;
  expect(() => checkpointFaults({ answers: [], urls: [], faults }, true)).toThrow('64 KiB');
  expect(JSON.stringify(faultsJson())).toBe(before);
  // The wasm target's runner checks the combined size only if the checkpoint is its logic's and location's,
  // using the page's non-source fault byte budget carried beside `driven:`.
  const wire = drivenCheckpoint(`digest\n${JSON.stringify({ answers: [], urls: [], faults })}`);
  expect(wire).toMatch(/^digest driven:;35\d{3}\n/);
  // Launch table errors are never swallowed by `drivenCheckpoint`.
  const prevLoc = globalThis.location, prevFaults = globalThis.__exactFaults;
  const url = new URL('http://localhost/?agent=1&failFetch=1');
  globalThis.location = url;
  globalThis.__exactFaults = undefined;
  globalThis.__exactLaunchFaults = 'https://api.test/\t-\t-\t0\t1\t{broken';
  try {
    expect(() => drivenCheckpoint('digest\n{"location":"/","answers":[]}')).toThrow();
  } finally {
    delete globalThis.__exactLaunchFaults;
    globalThis.__exactFaults = prevFaults;
    if (prevLoc === undefined) delete globalThis.location; else globalThis.location = prevLoc;
  }
});

test('a fail source rule\'s message counts toward the table\'s 64 KiB bound, with room for its hit counts', () => {
  const prevFaults = globalThis.__exactFaults;
  const msg = 'x'.repeat(35000);
  const launch = `a\t1\t1\t0\t1\t${JSON.stringify({ source: true, message: msg })}\t0`;
  const carried = `b\t1\t1\t0\t1\t${JSON.stringify({ source: true, message: msg })}\t0`;
  try {
    expect(parseFaults(launch)).toHaveLength(1);
    expect(parseFaults(carried)).toHaveLength(1);
    globalThis.__exactFaults = { entries: parseFaults(launch), log: null, pending: [], parked: [], fetches: [] };
    const before = faultsJson();
    expect(() => checkpointFaults({ faults: carried, answers: [], urls: [] }, true))
      .toThrow('answer fetch: launch fixtures exceed 64 KiB');
    expect(faultsJson()).toEqual(before);

    // Arming the second rule is refused too, leaving the table.
    expect(faultOp({ failSource: 'b', message: msg, times: 1 }))
      .toEqual({ malformed: true, error: 'answer fetch: launch fixtures exceed 64 KiB' });
    expect(faultsJson()).toEqual(before);

    // One rule whose line fills the bound exactly leaves no room for its counts to grow.
    const emptySpec = faultSpecOf([{ family: 'source', prefix: 'a', message: '', times: null, left: null, hits: 0, failureHits: 0, armed: true }]);
    const full = 'y'.repeat(65536 - (emptySpec.length + 1));
    const fullSpec = `a\t-\t-\t0\t1\t${JSON.stringify({ source: true, message: full })}\t0`;
    expect(fullSpec.length + 1).toBe(65536);
    expect(() => parseFaults(fullSpec)).toThrow('answer fetch: launch fixtures exceed 64 KiB');
  } finally {
    globalThis.__exactFaults = prevFaults;
  }
});

test('canonical HTTP(S)/WS(S) prefix matching covers mixed case, default ports, and expanded IPv6 across web faults, holds, streams, and checkpoints', async () => {
  const prevClock = rt.clock, prevLetGo = rt.LetGo, prevDrive = rt.drive;
  const clock = { now: 0, agent: true, timers: [] };
  rt.clock = clock;
  rt.LetGo = [];
  rt.drive = () => {};
  try {
    const set = normalized('net.fetch https://api.example.com\nnet.fetch http://[::1]:9\nnet.fetch http://[::1]');

    // 1. Mixed-case host + explicit default port `:443` literal prefix intercepts canonical requests on both web executors,
    //    preserving case-sensitive path matching.
    expect(faultOp({ fail: 'https://Api.Example.com:443/api/' }).error).toBeUndefined();
    expect((await fetchWith(set, 'https://api.example.com/api/items').catch(e => e)).kind).toBe('Network');
    const wasmFail = await request({ method: 'GET', url: 'https://api.example.com/api/items', headers: [] }, { grantSet: set, controllers: new Set() });
    expect(wasmFail.kind).toBe(1);
    expect(takeFault('https://api.example.com/Api/items')).toBe(false);
    expect(faultOp({ pass: 'https://api.example.com/api/' }).error).toBeUndefined();
    expect(takeFault('https://api.example.com/api/items')).toBe(false);

    // 2. Expanded IPv6 prefix/request parity (both non-default port `:9` and default port `:80`),
    //    and canonical priority prevents `:443` or expanded IPv6 from outranking a longer path prefix.
    expect(faultOp({ answer: 'https://Api.Example.com:443/a', response: { status: 200, headers: {}, body: 'short' } }).error).toBeUndefined();
    expect(faultOp({ answer: 'https://api.example.com/api/', response: { status: 200, headers: {}, body: 'specific' } }).error).toBeUndefined();
    expect(await (await fetchWith(set, 'https://Api.Example.com:443/api/items')).text()).toBe('specific');
    const wasmPrio = await request({ method: 'GET', url: 'https://api.example.com/api/items', headers: [] }, { grantSet: set, controllers: new Set() });
    expect(new TextDecoder().decode(wasmPrio.body)).toBe('specific');

    expect(faultOp({ answer: 'http://[0:0:0:0:0:0:0:1]:9/a', response: { status: 200, headers: {}, body: 'v6-short' } }).error).toBeUndefined();
    expect(faultOp({ answer: 'http://[::1]:9/api/', response: { status: 200, headers: {}, body: 'v6-specific' } }).error).toBeUndefined();
    expect(await (await fetchWith(set, 'http://[0:0:0:0:0:0:0:1]:9/api/items')).text()).toBe('v6-specific');
    const wasmV6 = await request({ method: 'GET', url: 'http://[0:0:0:0:0:0:0:1]:9/api/items', headers: [] }, { grantSet: set, controllers: new Set() });
    expect(new TextDecoder().decode(wasmV6.body)).toBe('v6-specific');
    expect(takeFault('http://[0:0:0:0:0:0:0:1]:9/Api/items', true)).toBe(false);

    // 3. Hold and release match mixed-case + `:443` and expanded IPv6 canonically.
    expect(faultOp({ hold: 'https://Api.Example.com:443/held/' }).error).toBeUndefined();
    expect(faultOp({ answer: 'https://api.example.com/held/', response: { status: 200, headers: {}, body: 'released' } }).error).toBeUndefined();
    const held = fetchWith(set, 'https://api.example.com/held/one', {}, null, undefined, undefined, 'app', false, undefined, { call: { plain: 1 }, kind: 'plain' });
    await Promise.resolve();
    expect(faultsJson().find(f => f.family === 'hold' && f.prefix === 'https://Api.Example.com:443/held/')).toMatchObject({ armed: true, parked: 1 });
    expect(faultOp({ release: 'https://api.example.com/held/' }).error).toBeUndefined();
    expect(faultsJson().find(f => f.family === 'hold' && f.prefix === 'https://Api.Example.com:443/held/')).toMatchObject({ armed: false, parked: 0 });
    expect(await (await held).text()).toBe('released');

    // 4. `answer stream` and `dropStream` (`prefixMatchLen`) match canonical HTTP(S)/WS(S) URLs.
    const schedule = { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'event', data: 'hi', afterMs: 0 }, { kind: 'end', afterMs: 10 }] };
    expect(faultOp({ answerStream: 'https://Api.Example.com:443/events', stream: schedule }).error).toBeUndefined();
    const ctl = new AbortController();
    ctl.clock = { clock };
    ctl.fixtureOpened = () => {};
    const events = [];
    const streamRun = request({ method: 'GET', url: 'https://api.example.com/events/1', headers: [], stream: true, streamOpen: true }, { grantSet: set, controllers: new Set(), controller: ctl, message: m => events.push(m) });
    await Promise.resolve();
    clock.now = 10;
    clock.timers.shift().action();
    await streamRun;
    expect(events.map(e => e.data)).toEqual(['', 'hi']);
    expect(faultOp({ passStream: 'https://api.example.com/events' }).error).toBeUndefined();
    expect(faultsJson().find(f => f.family === 'stream')).toMatchObject({ armed: false });
    expect(prefixMatchLen('wss://api.example.com/socket', 'WSS://Api.Example.com:443/socket')).toBe('wss://api.example.com/socket'.length);
    expect(prefixMatchLen('http://[0:0:0:0:0:0:0:1]:9/stream', 'http://[::1]:9/stream')).toBe('http://[::1]:9/stream'.length);
    expect(prefixMatchLen('http://[::1]:9/Stream', 'http://[0:0:0:0:0:0:0:1]:9/stream')).toBe(-1);

    // 5. Checkpoint URLs match canonical prefixes (including empty path, dot segments, and unencoded path spaces),
    //    trailing colon stays raw, and partial mixed-case origins do not match.
    expect(checkpointFaults({ urls: [
      ['https://api.example.com/api/items'],
      ['https://api.example.com/other'],
      ['HTTPS://API.EXAMPLE.COM:443/v1/../api/items'],
      ['https://API.EXAMPLE.COM/api/hello world'],
    ] })).toEqual([0, 2, 3]);
    expect(prefixMatchLen('http://LOCALHOST:8080', 'http://localhost:8080/')).toBe('http://localhost:8080/'.length);
    expect(prefixMatchLen('http://LOCALHOST:8080/v1/../greeting/hello%20world', 'http://localhost:8080/greeting/hello%20world')).toBe('http://localhost:8080/greeting/hello%20world'.length);
    expect(prefixMatchLen('http://127.0.0.1:8080/api', 'http://127.0.0.1:')).toBe('http://127.0.0.1:'.length);
    expect(prefixMatchLen('http://127.0.0.1/api', 'http://127.0.0.1:')).toBe(-1);
    for (const [url, prefix] of [
      ['https://api.example.com/v1', 'https://Api.Example'],
      ['http://localhost:3000/api', 'HTTP://localhost:30'],
      ['https://shop.example.com:8443/v1', 'https://Shop.Example.com:84'],
    ]) {
      expect(prefixMatchLen(url, prefix), `${prefix} vs ${url}`).toBe(-1);
    }

    delete globalThis.__exactFaults;
    const ip = 'http://127.0.0.1';
    faultOp({ answer: ip, response: { status: 201, headers: {}, body: '' } });
    faultOp({ answer: 'http://127.0', response: { status: 202, headers: {}, body: '' } });
    expect(takeFault(ip + '/items', true)).toMatchObject({ status: 201 });
    expect(takeFault('http://127.0.0.2/items', true)).toMatchObject({ status: 202 });

    // At equal canonical lengths, the last entry of the most specific method wins.
    delete globalThis.__exactFaults;
    expect(faultOp({ answer: 'https://api.example:443/a', response: { status: 201, headers: {}, body: 'first' } }).error).toBeUndefined();
    expect(faultOp({ answer: 'https://api.example/a', response: { status: 202, headers: {}, body: 'second' } }).error).toBeUndefined();
    expect(takeFault('https://api.example/a', true)).toMatchObject({ status: 202, body: 'second' });
    expect(faultsJson()).toHaveLength(1);
    expect(faultOp({ pass: 'https://Api.Example:443/a' }).error).toBeUndefined();
    expect(takeFault('https://api.example/a', true)).toBe(false);

    delete globalThis.__exactFaults;
    expect(faultOp({ answer: 'https://api.example/a', response: { status: 202, headers: {}, body: 'first' } }).error).toBeUndefined();
    expect(faultOp({ answer: 'https://api.example:443/a', response: { status: 201, headers: {}, body: 'second' } }).error).toBeUndefined();
    expect(takeFault('https://api.example/a', true)).toMatchObject({ status: 201, body: 'second' });

    delete globalThis.__exactFaults;
    expect(faultOp({ answer: 'https://api.example:443/a', method: 'GET', response: { status: 201, headers: {}, body: 'scoped-first' } }).error).toBeUndefined();
    expect(faultOp({ answer: 'https://api.example/a', response: { status: 202, headers: {}, body: 'any' } }).error).toBeUndefined();
    expect(takeFault('https://api.example/a', true)).toMatchObject({ status: 201, body: 'scoped-first' });
    expect(faultOp({ answer: 'https://api.example/a', method: 'GET', response: { status: 203, headers: {}, body: 'scoped-second' } }).error).toBeUndefined();
    expect(takeFault('https://api.example/a', true)).toMatchObject({ status: 203, body: 'scoped-second' });
  } finally {
    rt.clock = prevClock;
    rt.LetGo = prevLetGo;
    rt.drive = prevDrive;
  }
});

test('fixture and fault journal lines strip URL queries and fragments', async () => {
  const { countFault, countHoldTimeout, countStreamFault, countStreamFailure, matchFault, matchStreamFault } = await import('./faults.js');
  delete globalThis.__exactFaults;
  const lines = [];
  setFaultLog(line => lines.push(line));
  const url = 'https://api.test/items?key=secret#access_token=tok';
  faultOp({ answer: 'https://api.test/items', response: { status: 200, headers: {}, body: '{}' } });
  const answered = matchFault(url, true);
  countFault(url, answered, false);
  countFault(url, answered, true);
  faultOp({ fail: 'https://api.test/fail' });
  countFault('https://api.test/fail?token=1#frag', matchFault('https://api.test/fail?token=1#frag', false), false);
  countHoldTimeout({ prefix: 'https://api.test/hold' }, 'https://api.test/hold?secret=2#f');
  expect(faultOp({ answerStream: 'https://api.test/events', stream: { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'end', afterMs: 0 }] } }).error).toBeUndefined();
  const stream = matchStreamFault('https://api.test/events?key=3#s');
  countStreamFault('https://api.test/events?key=3#s', stream);
  countStreamFailure(stream, 'https://api.test/events?key=3#s');
  expect(lines).toEqual([
    'fetch answered (driver fixture): https://api.test/items',
    'fetch timed out (driver fixture): https://api.test/items',
    'fetch failed (driver fault): https://api.test/fail',
    'fetch timed out while held (driver fault): https://api.test/hold',
    'stream answered (driver fixture): https://api.test/events',
    'stream failed (driver fixture): https://api.test/events',
  ]);
});
