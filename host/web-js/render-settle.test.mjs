import { expect, spyOn, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import vm from 'node:vm';
import { open } from '../../scripts/agent.mjs';
import { CONTRACT, heldApp, holdingServer } from '../../scripts/held-fixture.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const scratch = () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/render-settle-test-'));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Render Settle', app: { id: 'test.render-settle', name: 'Render Settle' }, host: { web: {} } }));
  return dir;
};
// The app in `dir` built for the web with its pages rendered under Bun; its build names no failure. A Rust module
// builds into the checkout's target, warm from the last run, rather than cold into the app's own.
async function build(dir) {
  const dist = resolve(dir, 'dist');
  const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-settle-test', '--out', dist, '--render', 'js'], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? resolve(root, 'target') }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
  expect(status, stdout + stderr).toBe(0);
  expect(stdout + stderr).not.toMatch(/failed|structuredClone|dynamic import/);
  return dist;
}

test('a render waits for a held Rust module request until its reply or the deadline', async () => {
  const server = holdingServer();
  const dir = heldApp(root, server.origin, 'Rust');
  let realm, current;
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=client
    plain "/plain" render=request
    status "/status" render=request

${CONTRACT.replace('    column', `    column
      if top(nav).name == "status" && item != ""
        head status=404`)}`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const createContext = vm.createContext;
    realm = spyOn(vm, 'createContext').mockImplementation((ctx, options) => {
      const clock = { now: 0 };
      ctx.performance = { now: () => clock.now };
      current = { ctx, clock };
      return createContext(ctx, options);
    });
    const page = async path => {
      const reply = await render(path, 1000);
      const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
      return { status: reply.status, settled: reply.settled, pending: checkpoint.pending, failed: reply.failed,
        item: /data-testid="item"[^>]*>([^<]*)</.exec(reply.html)[1] };
    };
    for (const path of ['/plain', '/status']) for (const release of [true, false]) {
      let finished = false;
      const before = server.seen.filter(s => s === 'changes held').length;
      const waiting = page(path).then(reply => { finished = true; return reply; });
      const until = performance.now() + 10000;
      while (!finished && server.seen.filter(s => s === 'changes held').length === before) {
        if (performance.now() >= until) throw new Error('held request did not reach the server');
        await new Promise(resolve => setTimeout(resolve, 5));
      }
      expect(finished).toBe(false);
      if (release) {
        expect(server.release('held')).toBe(true);
        expect(await waiting).toEqual({ status: path === '/status' ? 404 : 200, settled: true, pending: [], failed: [], item: expect.stringMatching(/^r\d+\|detail$/) });
      } else {
        current.clock.now = 1000;
        expect(await waiting).toEqual({ status: 503, settled: false, pending: ['item'], failed: [], item: '' });
      }
    }
  } finally {
    if (current) current.clock.now = Infinity;
    realm?.mockRestore();
    server.stop();
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

// The rule a render settles by, as the render host settles (host/render/src/lib.rs `settle`; LLP 1048.000 D9): it
// waits for work in flight (a fetch, a held fetch, an upload, a stream until its first message, an answer's own
// timer) and for nothing else. An answer waiting on nothing the render runs (a promise nothing settles, another
// answer's, a storage call the render refused) stays pending without holding the page, which is complete. The pages
// are the ones the render host was run on for #108, with what it gave (status, settled, pending names, whether it
// answered at once or waited, or waited out the deadline); where this renderer gives another answer, `DIFFERS` says
// which and why.
const NATIVE = {
  '/never': [200, true, ['r'], 'quick'], '/shared': [200, true, ['r', 'other'], 'quick'], '/shared-plain': [200, true, ['r', 'other'], 'quick'],
  '/read': [200, true, ['r'], 'quick'], '/fetch': [200, true, [], 'waited'], '/held-status': [200, true, [], 'waited'],
  '/timer': [503, false, ['r'], 'deadline'], '/stream': [200, true, [], 'quick'], '/second': [200, true, ['r'], 'quick'],
  '/second-plain': [200, true, ['r'], 'quick'], '/upload': [200, true, [], 'waited'], '/body-from': [200, true, ['r'], 'quick'],
  '/body-from-await': [200, true, ['r'], 'quick'], '/ignored': [200, true, [], 'waited'], '/ignored-plain': [200, true, [], 'waited'],
  '/fallback': [200, true, [], 'quick'], '/watch-sync': [200, true, [], 'quick'], '/watch-await': [200, true, [], 'quick'],
  '/watch-then': [200, true, [], 'quick'], '/compress': [200, true, [], 'quick'], '/mapper-before': [200, true, ['r'], 'quick'],
  '/mapper-never': [503, false, ['r'], 'deadline'], '/mapper-inside': [200, true, ['r'], 'quick'],
  // A long poll is a stream: it holds the page until its first message, whatever replies it gets without one (a 204,
  // a 503 to wait out), and the page's own status (410 here) waits for it.
  '/lp-later': [200, true, [], 'waited'], '/lp-busy': [503, false, ['r'], 'deadline'], '/lp-status': [503, false, ['r'], 'deadline'],
};
// Where this renderer differs from the render host, and why (each is listed in QUEUE.md).
const DIFFERS = {
  // The render host rejects a refused storage call, so a source that catches it answers its fallback; here the call
  // never answers and the resource stays pending, as LLP 1048.000 D9 has a refused source (keeps its placeholder).
  '/fallback': [200, true, ['r'], 'quick'],
  // On the web a plain `.then` runs outside its answer, so the reader's page refuses this watch (`watchDocument`): the
  // render refuses it as the page does. On a device the turn's answer is current in a `.then` (LLP 1146 D2).
  '/watch-then': [200, true, [], 'quick'],
  // A mapper awaiting a storage promise made before the stream opened holds the stream in flight to the deadline, as a
  // mapper awaiting a promise nothing settles does (`/mapper-never`). The render host's rejection ends the message.
  '/mapper-before': [503, false, ['r'], 'deadline'],
  // A mapper that calls storage itself: its first message never comes, so the stream holds the page to the deadline,
  // as a stream whose mapper never answers does. A stream holds a page until its first message whatever storage calls
  // are made around it; the render host's rejection of the refused call ends the message (QUEUE.md).
  '/mapper-inside': [503, false, ['r'], 'deadline'],
};
test('a render waits for work in flight and for nothing else, as the render host does', async () => {
  const dir = scratch();
  let polls = 0;
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/lp-later') return polls++ === 0 ? new Response(null, { status: 204 }) : Response.json({ seq: '1', data: 'hello' });
    if (path === '/lp-busy') return new Response('busy', { status: 503, headers: { 'retry-after': '30' } });
    if (path === '/lp-status') return new Response(null, { status: 204 });
    if (path === '/events') return new Response(new ReadableStream({ start(c) {
      const send = d => { try { c.enqueue(new TextEncoder().encode(`data: ${d}\n\n`)); } catch {} };
      send('first'); setTimeout(() => send('second'), 200);
    } }), { headers: { 'content-type': 'text/event-stream' } });
    await request.arrayBuffer();
    await new Promise(r => setTimeout(r, path === '/slow' ? 200 : 100));
    return new Response(path === '/slow' ? 'slow' : 'done');
  } });
  let site, browser;
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request
    never "/never" render=request
    shared "/shared" render=request
    read "/read" render=request
    fetched "/fetch" render=request
    heldStatus "/held-status" render=request
    timer "/timer" render=request
    stream "/stream" render=request
    second "/second" render=request
    secondPlain "/second-plain" render=request
    upload "/upload" render=request
    bodyFrom "/body-from" render=request
    ignored "/ignored" render=request
    ignoredPlain "/ignored-plain" render=request
    fallback "/fallback" render=request
    watchSync "/watch-sync" render=request
    watchAwait "/watch-await" render=request
    watchThen "/watch-then" render=request
    compress "/compress" render=request
    mapperBefore "/mapper-before" render=request
    mapperNever "/mapper-never" render=request
    mapperInside "/mapper-inside" render=request
    bodyFromAwait "/body-from-await" render=request
    sharedPlain "/shared-plain" render=request
    lpLater "/lp-later" render=request
    lpBusy "/lp-busy" render=request
    lpStatus "/lp-status" render=request

component App
  resource r = probe(top(nav).name) as shape string else empty()
  resource other = other(top(nav).name) as shape string else empty()
  resource third = third(top(nav).name) as shape string else empty()
  view
    main
      if r == "missing" || third == "missing"
        head status=404
      if top(nav).name == "lpStatus"
        head status=410
      text r testId="r"
      text other testId="other"
      text third testId="third"
      text (pending(r) ? "pending" : failed(r) ? "failed" : "answered") testId="rstate"
      text (pending(other) ? "pending" : failed(other) ? "failed" : "answered") testId="otherstate"
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'fs.read app:/data\\nfs.write app:/data\\nsqlite.open app:/data/books.db\\nnet.fetch ${api.url.origin}';
const API = '${api.url.origin}';
let queue: Promise<unknown> = Promise.resolve();
const withBooks = (storage: any, key: string) => {
  const run = queue.then(async () => { const db = await storage.sqlite.open('app:/data/books.db'); try { return key; } finally { await db.close(); } });
  queue = run.catch(() => {});
  return run;
};
let messages = 0, release: (v: string) => void = () => {};
const secondMessage = new Promise<string>(resolve => { release = resolve; });
let fetched: Promise<string> | null = null;
const slow = () => fetched ??= fetch(API + '/slow').then(r => r.text());
export const answer = async (name: string, [route]: string[], _store: unknown, storage: any): Promise<any> => {
  if (name === 'other') {
    if (route === 'shared') return withBooks(storage, 'other');
    if (route === 'sharedPlain') return queue.then(() => 'other');
    if (route === 'ignored' || route === 'ignoredPlain') return slow();
    return 'none';
  }
  if (name === 'third') {
    if (route === 'second' || route === 'secondPlain') return fetch(API + '/events', { exactStream: (e: any) => { if (++messages === 2) release('missing'); return e.data; } } as RequestInit);
    return 'none';
  }
  switch (route) {
    case 'never': return new Promise(() => {});
    case 'lpLater': return fetch(API + '/lp-later', { exactStream: (e: any) => e.data, exactLongPoll: { cursor: 'since', from: 'seq' } } as RequestInit);
    case 'lpBusy': return fetch(API + '/lp-busy', { exactStream: (e: any) => e.data, exactLongPoll: { cursor: 'since', from: 'seq' } } as RequestInit);
    case 'lpStatus': return fetch(API + '/lp-status', { exactStream: (e: any) => e.data, exactLongPoll: { cursor: 'since', from: 'seq' } } as RequestInit);
    case 'shared': return withBooks(storage, 'r');
    case 'sharedPlain': { const run = queue.then(() => new Promise(() => {})); queue = run.catch(() => {}); return run; }
    case 'read': return new TextDecoder().decode(await storage.fs.readFile('app:/data/p'));
    case 'fetched': return (await fetch(API + '/slow')).text();
    case 'heldStatus': return (await fetch(API + '/slow', { exactHeld: true } as RequestInit)).text();
    case 'timer': return new Promise(resolve => setTimeout(() => resolve('later'), 50));
    case 'stream': return fetch(API + '/events', { exactStream: (e: any) => e.data } as RequestInit);
    case 'second': void storage.fs.readFile('app:/data/p'); return secondMessage;
    case 'secondPlain': return secondMessage;
    case 'upload': return fetch(API + '/upload', { method: 'POST', body: 'x', exactUploadProgress: true, exactStream: (e: any) => e.type === 'load' ? 'load ' + e.data : e.type });
    case 'bodyFrom': return (await fetch(API + '/upload', { method: 'POST', exactBodyFrom: 'app:/data/b' } as RequestInit)).text();
    case 'ignored': void storage.fs.readFile('app:/data/p'); return slow();
    case 'ignoredPlain': return slow();
    case 'fallback': try { return new TextDecoder().decode(await storage.fs.readFile('app:/data/p')); } catch { return 'fallback'; }
    case 'watchSync': storage.fs.watch('doc:/notes'); return 'watched';
    case 'watchAwait': await Promise.resolve(); storage.fs.watch('doc:/notes'); return 'watched';
    case 'watchThen': return Promise.resolve().then(() => { storage.fs.watch('doc:/notes'); return 'watched'; });
    case 'mapperBefore': { const body = storage.fs.readFile('app:/data/p'); return fetch(API + '/events', { exactStream: async () => new TextDecoder().decode(await body) } as RequestInit); }
    case 'mapperNever': { const body = new Promise<Uint8Array>(() => {}); return fetch(API + '/events', { exactStream: async () => new TextDecoder().decode(await body) } as RequestInit); }
    case 'mapperInside': return fetch(API + '/events', { exactStream: async () => new TextDecoder().decode(await storage.fs.readFile('app:/data/p')) } as RequestInit);
    case 'bodyFromAwait': await Promise.resolve(); return (await fetch(API + '/upload', { method: 'POST', exactBodyFrom: 'app:/data/b' } as RequestInit)).text();
    case 'compress': try { await storage.fs.compressImage('app:/a', 'app:/b', {}); return 'compressed'; } catch { return 'fallback'; }
  }
  return 'none';
};
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const DEADLINE = 3000, seen = {}, wanted = {};
    for (const [path, native] of Object.entries(NATIVE)) {
      const reply = await render(path, DEADLINE);
      const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
      const ms = reply.render, timing = ms >= DEADLINE ? 'deadline' : ms >= 90 ? 'waited' : 'quick';
      seen[path] = [reply.status, reply.settled, checkpoint.pending, timing];
      wanted[path] = DIFFERS[path] ?? native;
      if (path === '/watch-await') {
        expect(reply.failed).toEqual([]);
        expect(checkpoint.open.map(k => checkpoint.answers[k][0])).toEqual(['r']);
        expect(/data-testid="r"[^>]*>([^<]*)</.exec(reply.html)[1]).toBe('watched');
      }
      if (path === '/body-from-await') expect(reply.refused).toEqual([['r', 'exactBodyFrom app:/data/b']]);
      if (path === '/shared') site = reply.html;
    }
    expect(seen).toEqual(wanted);
    // Adoption asks the shared queue's sources again and establishes the watch the render deferred.
    const pages = { '/shared': site };
    for (const path of ['/watch-await', '/watch-then']) pages[path] = (await render(path, DEADLINE)).html;
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      if (pages[path]) return new Response(pages[path], { headers: { 'content-type': 'text/html' } });
      const asset = Bun.file(resolve(dist, path.slice(1)));
      return await asset.exists() ? new Response(asset) : new Response(null, { status: 404 });
    } });
    browser = await open({ host: 'web', url: new URL('/shared', site.url).href });
    await browser.clock('settle');
    const journal = await browser.carrier.evaluate('globalThis.exact.journal');
    expect(journal.some(l => l.endsWith('adopted the document')), journal.join('\n')).toBe(true);
    expect(await browser.carrier.evaluate(`['rstate', 'otherstate'].map(id => document.querySelector('[data-testid="' + id + '"]').textContent)`))
      .not.toContain('pending');
    await browser.close();
    browser = await open({ host: 'web', url: new URL('/watch-await', site.url).href });
    await browser.clock('settle');
    expect(await browser.carrier.evaluate(`[document.querySelector('[data-testid="r"]').textContent, document.querySelector('[data-testid="rstate"]').textContent]`))
      .toEqual(['watched', 'answered']);
    await browser.close();
    browser = await open({ host: 'web', url: new URL('/watch-then', site.url).href });
    await browser.clock('settle');
    expect(await browser.carrier.evaluate(`[document.querySelector('[data-testid="r"]').textContent, document.querySelector('[data-testid="rstate"]').textContent]`))
      .toEqual(['', 'failed']);
  } finally {
    await browser?.close(); if (site?.stop) site.stop(true); api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180000);

test.each([false, true])('a render maps upload progress and waits for its reply (storage grants: %s)', async storage => {
  const dir = scratch();
  let complete = false;
  let realm, current;
  const requests = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    requests.push([request.method, await request.text(), request.headers.get('accept')]);
    // Headers acknowledge the body sent; the reply's body stays open until the render's deadline.
    const body = complete ? 'done' : new ReadableStream({ start(c) { c.enqueue(new TextEncoder().encode('do')); } });
    return new Response(body, { status: 201, headers: { 'content-type': 'text/event-stream' } });
  } });
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=client
    upload "/upload" render=request

component App
  resource r = upload() as shape string else empty()
  view
    main
      text r testId="r"
`);
    const grants = `${storage ? 'fs.read app:/data\nfs.write app:/data\nsqlite.open app:/data/books.db\n' : ''}net.fetch ${api.url.origin}`;
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = ${JSON.stringify(grants)};
export const answer = (): any => {
  const mapped: string[] = [];
  return fetch('${api.url.origin}/upload', { method: 'POST', body: 'x', exactUploadProgress: true,
    exactStream: (e: any) => {
      mapped.push(e.type === 'progress' ? 'progress ' + e.loaded + '/' + e.total + ' ' + e.lengthComputable
        : e.type === 'load' ? 'load ' + e.status + ' ' + e.data : e.type);
      return mapped.join('; ');
    } });
};
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const createContext = vm.createContext;
    realm = spyOn(vm, 'createContext').mockImplementation((ctx, options) => {
      const clock = { now: 0 };
      ctx.performance = { now: () => clock.now };
      current = { ctx, clock };
      return createContext(ctx, options);
    });
    const page = async deadline => {
      const reply = await render('/upload', deadline);
      const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
      return { status: reply.status, settled: reply.settled, pending: checkpoint.pending, failed: reply.failed,
        r: /data-testid="r"[^>]*>([^<]*)</.exec(reply.html)[1] };
    };
    let finished = false;
    const waiting = page(1000).then(reply => { finished = true; return reply; });
    // Only the test moves the render's deadline; the upload may take any number of event-loop turns.
    const until = performance.now() + 10000;
    while (!finished && current?.ctx.document.getElementById('exact-root').textContent !== 'progress 1/1 true') {
      if (performance.now() >= until) throw new Error('upload progress did not commit');
      await new Promise(resolve => setTimeout(resolve, 5));
    }
    expect(finished).toBe(false);
    current.clock.now = 1000;
    expect(await waiting).toEqual({ status: 503, settled: false, pending: ['r'], failed: [], r: 'progress 1/1 true' });
    complete = true;
    expect(await page(3000)).toEqual({ status: 200, settled: true, pending: [], failed: [], r: 'progress 1/1 true; load 201 done' });
    expect(requests).toEqual([['POST', 'x', '*/*'], ['POST', 'x', '*/*']]);
  } finally {
    if (current) current.clock.now = Infinity;
    realm?.mockRestore();
    api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

// A fetch an app module makes as it loads, which the reader's page runs as its answer's wait, is work in flight: the
// render waits for it, on a page with no status too, and the page shows its answer. (A device's executor refuses a
// fetch with no answer running, js/src/fetch.js `request`, so the render host answers this page with `r` pending.)
test('a render waits for a fetch an app module made as it loaded', async () => {
  const dir = scratch();
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Promise(resolve => setTimeout(() => resolve(new Response('loaded')), 200)) });
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request

component App
  resource r = probe() as shape string else empty()
  view
    main
      text r testId="r"
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${api.url.origin}';
const loaded = fetch('${api.url.origin}/').then(r => r.text());
export const answer = (): Promise<string> => loaded;
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const reply = await render('/', 3000);
    const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
    expect({ status: reply.status, settled: reply.settled, pending: checkpoint.pending, r: /data-testid="r"[^>]*>([^<]*)</.exec(reply.html)[1], waited: reply.render >= 150 })
      .toEqual({ status: 200, settled: true, pending: [], r: 'loaded', waited: true });
  } finally {
    api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

// Each shape an answer can take in a render (rt.js `ask`, `send`): a value now (no ticket); a TypeScript answer's
// promise with its call, waited for while its call has I/O or a timer out; a promise with no call, a module source's
// answer forwarded to its implementation, waited for until it settles; a hold, whose call is empty, which waits on a
// person and holds nothing; a stream, until its first message. The other shapes are the table's above.
test('a render waits for a module source\'s answer forwarded to its implementation', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-render-module-')), pkg = join(dir, 'reader'), app = join(dir, 'moduleapp');
  const run = (cmd, args, cwd) => { const r = spawnSync(cmd, args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }); if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')}: ${r.stdout}\n${r.stderr}`); };
  try {
    mkdirSync(join(pkg, 'web'), { recursive: true });
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: '@fixture/reader', version: '1.0.0', exports: { '.': './exact.json', './web': './web/exact.json' } }));
    writeFileSync(join(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@fixture/reader', version: '1.0.0', substitute: 'implementation',
      shapes: { Reading: { level: 'number' } }, names: [{ source: 'reading', answers: 'Reading' }] }));
    writeFileSync(join(pkg, 'web/exact.json'), JSON.stringify({ kind: 'implementation', implements: '@fixture/reader@^1.0', platform: 'web', targets: ['web'], sources: { javascript: ['index.js'] } }));
    writeFileSync(join(pkg, 'web/index.js'), 'export function implementation() { return { reading: () => new Promise(done => setTimeout(() => done({ level: 7 }), 50)) }; }\n');
    run('bun', [resolve(root, 'scripts/exact.mjs'), 'new', app], root);
    writeFileSync(join(app, 'app.contract'), `use reading, Reading from "@fixture/reader"

routes nav
  home "/" render=request

component Fixture
  resource r = reading() as shape Reading else empty()
  view
    text \`\${r.level}\` testId="level"
`);
    rmSync(join(app, 'app.test.contract'), { force: true });
    writeFileSync(join(app, 'app.ts'), "export const grants = '';\nexport const answer = () => { throw new Error('no data source'); };\n");
    const manifest = JSON.parse(readFileSync(join(app, 'package.json'), 'utf8'));
    manifest.dependencies = { ...manifest.dependencies, '@fixture/reader': `file:${pkg}` };
    writeFileSync(join(app, 'package.json'), JSON.stringify(manifest, null, 2));
    run('bun', ['install'], app);
    run('bun', ['exact.mjs', 'web-build', '--out', 'dist'], app);
    const { renderer } = await import('./render.mjs');
    const render = renderer(join(app, 'dist')); render.ahead = false;
    const reply = await render('/', 3000);
    const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
    expect({ status: reply.status, settled: reply.settled, failed: reply.failed, pending: checkpoint.pending }).toEqual({ status: 200, settled: true, failed: [], pending: [] });
    expect(/data-testid="level"[^>]*>([^<]*)</.exec(reply.html)[1]).toBe('7');
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 180000);

// Work that outlives the render, on a page that cannot declare a status (so the render does not wait for it): a source
// that answers at once and goes on to a slow fetch whose continuation writes the store. The checkpoint asks the
// reader's page to ask every answer again, and there the write lands and the store's reader shows it.
test('a page whose answered source still has I/O out is asked again by the reader\'s page', async () => {
  const dir = scratch();
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Promise(resolve => setTimeout(() => resolve(new Response('done', { headers: { 'access-control-allow-origin': '*' } })), 300)) });
  let site, browser;
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request

component App
  resource started = start() as shape string else empty()
  resource seen = seen() as shape string else empty()
  view
    main
      text started testId="started"
      text seen testId="seen"
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'secret.keep k\\nnet.fetch ${api.url.origin}';
export const answer = (name: string, _args: unknown[], store: any): any => {
  if (name === 'start') { void fetch('${api.url.origin}/').then(r => r.text()).then(text => store.set('k', text), () => {}); return 'started'; }
  return store.get('k') ?? 'none';
};
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const reply = await render('/', 3000);
    expect({ status: reply.status, settled: reply.settled, revalidate: reply.html.includes('"revalidate":true'), seen: /data-testid="seen"[^>]*>([^<]*)</.exec(reply.html)[1] })
      .toEqual({ status: 200, settled: true, revalidate: true, seen: 'none' });
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/') return new Response(reply.html, { headers: { 'content-type': 'text/html' } });
      const asset = Bun.file(resolve(dist, path.slice(1)));
      return await asset.exists() ? new Response(asset) : new Response(null, { status: 404 });
    } });
    browser = await open({ host: 'web', url: site.url.href });
    // The store's reader shows the write once the source's fetch, asked again by the reader's page, has answered.
    const seen = () => browser.carrier.evaluate(`document.querySelector('[data-testid="seen"]').textContent`);
    for (let until = Date.now() + 10000; await seen() !== 'done' && Date.now() < until;) { await browser.clock('settle'); await new Promise(r => setTimeout(r, 100)); }
    const journal = await browser.carrier.evaluate('globalThis.exact.journal');
    expect(await seen(), journal.join('\n')).toBe('done');
  } finally {
    await browser?.close(); site?.stop(true); api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

test('credentialed event streams, long polls and uploads wait for the visitor during rendering', async () => {
  const dir = scratch(), seen = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    seen.push(request.url);
    return new Response('data: anonymous\n\n', { headers: { 'content-type': 'text/event-stream' } });
  } });
  try {
    const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
    manifest.app.origin = 'https://site.test/';
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build
component App
  resource events = read("events") as shape string
  resource poll = read("poll") as shape string
  resource upload = read("upload") as shape string
  view
    column
      text events
      text poll
      text upload
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${api.url.origin}';
export const answer = (_source: string, [mode]: string[]): any => fetch('${api.url.origin}/' + mode, {
  credentials: 'include', method: mode === 'upload' ? 'POST' : 'GET',
  exactStream: (event: any) => event.data,
  ...(mode === 'poll' ? { exactLongPoll: { cursor: 'since', from: 'seq' } } : mode === 'upload' ? { exactUploadProgress: true } : {}),
});
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const reply = await render('/', 1000);
    const checkpoint = JSON.parse(/<script type="application\/vnd.exact.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1]);
    expect({ status: reply.status, settled: reply.settled, pending: checkpoint.pending, refused: reply.refused, seen })
      .toEqual({ status: 200, settled: true, pending: ['events', 'poll', 'upload'],
        refused: ['events', 'poll', 'upload'].map(name => [name, 'fetch() with credentials']), seen: [] });
  } finally { api.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// A render's realm has no Blob or FormData of its own (render.mjs), yet its host's Response makes them: a Request goes
// with such a body itself, never its name. Bun's Request keeps no `keepalive`; the render's does, so a keepalive
// Request's body is held to 64 KiB there as on the page, and a body whose size the realm cannot read is refused. So is
// a buffer that can resize, which Bun's Fetch, unlike a browser's, sends at the size it has when it reads it.
test('a render sends a response\'s Blob as its bytes and holds a keepalive Request to 64 KiB', async () => {
  const dir = scratch();
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    if (new URL(request.url).pathname === '/blob') return new Response('hello');
    const bytes = new Uint8Array(await request.arrayBuffer());
    return new Response(`${bytes.length} ${new TextDecoder().decode(bytes)}`);
  } });
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request

component App
  resource echoed = echoed() as shape string else empty()
  resource kept = kept() as shape string else empty()
  view
    main
      text echoed testId="echoed"
      text kept testId="kept"
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${api.url.origin}';
const API = '${api.url.origin}';
const said = (sent: Promise<Response>) => sent.then(r => r.text(), (e: Error) => e.name + ': ' + e.message);
const blob = async () => (await fetch(API + '/blob')).blob();
// A one-byte body that its init's \`headers\`, read after its body, grows past 64 KiB.
const grown = (init: any) => {
  const body = new (ArrayBuffer as any)(1, { maxByteLength: 65537 });
  return { ...init, body: new Uint8Array(body), get headers() { body.resize(65537); return {}; } };
};
export const answer = async (name: string): Promise<any> => {
  if (name === 'echoed') return said(fetch(new Request(API + '/echo', { method: 'POST', body: await blob() })));
  const big = 'a'.repeat(65537), request = (body: string) => new Request(API + '/echo', { method: 'POST', body, keepalive: true });
  return [
    await said(fetch(request(big))),
    await said(fetch(request(big).clone())),
    // A clone is its receiver's, whichever Request's \`clone\` it was.
    await said(fetch(request('x').clone.call(request(big)))),
    await said(fetch(API + '/echo', { method: 'POST', body: await blob(), keepalive: true })),
    await said(fetch(API + '/echo', grown({ method: 'POST', keepalive: true }))),
    await said(fetch(new Request(API + '/echo', grown({ method: 'POST', keepalive: true })))),
  ].join(' | ');
};
`);
    const dist = await build(dir);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const reply = await render('/');
    const text = id => new RegExp(`data-testid="${id}"[^>]*>([^<]*)<`).exec(reply.html)[1].replace(/&#39;|&#x27;|&apos;/g, "'");
    const over = 'TypeError: keepalive: request body exceeds 64 KiB';
    const unknown = "TypeError: keepalive: this body's size is not known before it is sent; send a string, a Blob, FormData, URLSearchParams or bytes of a fixed length";
    expect([reply.status, text('echoed'), text('kept')]).toEqual([200, '5 hello',
      `${over} | ${over} | ${over} | ${unknown} | ${unknown} | ${unknown}`]);
  } finally {
    api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

test('waitForSettle wakes on settle notifications, respects deadlines, and cleans up timers on completion or error', async () => {
  const { createInflight, notifySettle, waitForSettle } = await import('./held.js');
  const hadRender = Object.hasOwn(globalThis, '__exactRender'), prevRender = globalThis.__exactRender;
  const hadDefer = Object.hasOwn(globalThis, '__exactDefer'), prevDefer = globalThis.__exactDefer;
  const origSetTimeout = globalThis.setTimeout, origClearTimeout = globalThis.clearTimeout;
  const perfSpy = spyOn(performance, 'now');
  let now = 1000, nextId = 1, activeCallback = 'initial';
  const timers = [], activeTimers = new Map(), defers = [];
  perfSpy.mockImplementation(() => now);
  globalThis.__exactRender = true;
  globalThis.__exactDefer = fn => {
    const entry = { fn, cancelled: false, ran: false };
    defers.push(entry);
    return () => { entry.cancelled = true; };
  };
  globalThis.setTimeout = (fn, ms, ...args) => {
    const entry = { id: nextId++, fn: () => fn(...args), ms, fired: false, cleared: false };
    timers.push(entry);
    activeTimers.set(entry.id, entry);
    return entry.id;
  };
  globalThis.clearTimeout = id => {
    const entry = activeTimers.get(id);
    if (entry) { entry.cleared = true; activeTimers.delete(id); }
  };
  const flushDefers = () => {
    while (defers.length) {
      const entry = defers.shift();
      if (entry.cancelled) continue;
      entry.ran = true;
      const prev = activeCallback;
      activeCallback = 'defer';
      try { entry.fn(); } finally { activeCallback = prev; }
    }
  };
  const fireTimer = entry => {
    expect(activeTimers.has(entry.id)).toBe(true);
    activeTimers.delete(entry.id);
    entry.fired = true;
    const prev = activeCallback;
    activeCallback = 'deadline';
    try { entry.fn(); } finally { activeCallback = prev; }
  };
  const reset = () => { timers.length = 0; defers.length = 0; activeTimers.clear(); };
  try {
    // Already-settled work resolves immediately without arming any timer or defer.
    let completedBy = null;
    await waitForSettle(() => { completedBy = activeCallback; return true; }, now + 5000);
    expect({ completedBy, timers: timers.length, defers: defers.length, active: activeTimers.size })
      .toEqual({ completedBy: 'initial', timers: 0, defers: 0, active: 0 });

    // Wakes on `createInflight()` decrement, coalesces bursts into one deferred check, and clears the deadline timer without firing it.
    reset();
    const inflight = createInflight();
    inflight.n++;
    let checks = 0, wait1Done = false;
    completedBy = null;
    const wait1 = waitForSettle(() => {
      checks++;
      if (inflight.n === 0) { completedBy = activeCallback; return true; }
      return false;
    }, now + 5000).then(() => { wait1Done = true; });
    expect(timers).toHaveLength(1);
    expect(timers[0]).toMatchObject({ ms: 5000, fired: false, cleared: false });
    notifySettle();
    notifySettle();
    inflight.n--;
    expect(defers).toHaveLength(1);
    expect(wait1Done).toBe(false);
    flushDefers();
    await wait1;
    expect({ completedBy, checks, fired: timers[0].fired, cleared: timers[0].cleared, active: activeTimers.size })
      .toEqual({ completedBy: 'defer', checks: 2, fired: false, cleared: true, active: 0 });
    expect(timers.filter(t => t.ms <= 10)).toEqual([]);

    // Respects the deadline on the controlled clock, re-arming one remainder timer if a wakeup lands early.
    reset();
    let wait2Done = false, lastCheckBy = null;
    const wait2 = waitForSettle(() => { lastCheckBy = activeCallback; return false; }, now + 60).then(() => { wait2Done = true; });
    expect(timers).toHaveLength(1);
    expect(timers[0].ms).toBe(60);
    now += 59;
    fireTimer(timers[0]);
    await Promise.resolve();
    expect(wait2Done).toBe(false);
    expect(timers).toHaveLength(2);
    expect(timers[1].ms).toBe(1);
    lastCheckBy = null;
    now += 1;
    fireTimer(timers[1]);
    await wait2;
    expect({ wait2Done, lastCheckBy, fired: [timers[0].fired, timers[1].fired], active: activeTimers.size })
      .toEqual({ wait2Done: true, lastCheckBy: 'deadline', fired: [true, true], active: 0 });

    // Completes in one deadline timer when the clock reaches `end` on time.
    reset();
    lastCheckBy = null;
    const wait3 = waitForSettle(() => { lastCheckBy = activeCallback; return false; }, now + 120);
    expect(timers).toHaveLength(1);
    expect(timers[0].ms).toBe(120);
    now += 120;
    fireTimer(timers[0]);
    await wait3;
    expect({ lastCheckBy, timers: timers.length, active: activeTimers.size })
      .toEqual({ lastCheckBy: 'deadline', timers: 1, active: 0 });

    // `initialTurn = true` defers the first check and arms no timer when settled on that turn.
    reset();
    completedBy = null;
    const waitTurn = waitForSettle(() => { completedBy = activeCallback; return true; }, now + 5000, true);
    expect({ timers: timers.length, defers: defers.length }).toEqual({ timers: 0, defers: 1 });
    flushDefers();
    await waitTurn;
    expect({ completedBy, timers: timers.length, active: activeTimers.size })
      .toEqual({ completedBy: 'defer', timers: 0, active: 0 });

    // Cleans up timers and waiters when `done()` throws, and exits immediately on a NaN deadline.
    reset();
    let shouldThrow = false;
    const waitErr = waitForSettle(() => { if (shouldThrow) throw new Error('boom'); return false; }, now + 5000);
    expect(activeTimers.size).toBe(1);
    shouldThrow = true;
    notifySettle();
    flushDefers();
    await expect(waitErr).rejects.toThrow('boom');
    expect({ cleared: timers[0].cleared, active: activeTimers.size }).toEqual({ cleared: true, active: 0 });

    reset();
    await waitForSettle(() => false, NaN);
    expect({ timers: timers.length, active: activeTimers.size }).toEqual({ timers: 0, active: 0 });
  } finally {
    perfSpy.mockRestore();
    globalThis.setTimeout = origSetTimeout;
    globalThis.clearTimeout = origClearTimeout;
    if (hadRender) globalThis.__exactRender = prevRender; else delete globalThis.__exactRender;
    if (hadDefer) globalThis.__exactDefer = prevDefer; else delete globalThis.__exactDefer;
  }
});

test('event-driven __pages and __render settle without 1 ms polling timers', async () => {
  const dir = scratch();
  let gated = false;
  const arrivals = new Map(), gates = new Map();
  const arrivalOf = path => {
    if (!arrivals.has(path)) arrivals.set(path, Promise.withResolvers());
    return arrivals.get(path);
  };
  const gateOf = path => {
    if (!gates.has(path)) gates.set(path, Promise.withResolvers());
    return gates.get(path);
  };
  const api = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      if (gated) {
        arrivalOf(path).resolve();
        if (path === '/item/hang') return new Promise(() => {});
        await gateOf(path).promise;
      }
      if (path === '/pages') return Response.json(['a', 'b'], { headers: { 'cache-control': 'no-store' } });
      if (path === '/item/fail') return new Response('broken', { status: 500, headers: { 'cache-control': 'no-store' } });
      return new Response('ok-' + path.slice(6), { headers: { 'cache-control': 'no-store' } });
    },
  });
  let realmSpy;
  try {
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') {
    const res = await fetch('${api.url.origin}/pages');
    return res.json();
  }
  const res = await fetch('${api.url.origin}/item/' + args[0]);
  if (!res.ok) throw new Error('HTTP ' + res.status);
  return res.text();
}
`);
    const dist = await build(dir);
    gated = true;
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const createContext = vm.createContext;
    const perRealm = [];
    realmSpy = spyOn(vm, 'createContext').mockImplementation((ctx, options) => {
      let now = 0, nextTimerId = 1;
      const timerArmed = Promise.withResolvers();
      const record = {
        timers: [], active: new Map(), defers: 0, lastCallback: null, timerArmed: timerArmed.promise,
        advance(ms) {
          now += ms;
          for (const entry of [...record.active.values()]) {
            if (entry.due > now) continue;
            record.active.delete(entry.id);
            entry.fired = true;
            record.lastCallback = 'timer';
            entry.fn();
          }
        },
      };
      perRealm.push(record);
      ctx.performance = { now: () => now };
      ctx.setTimeout = (fn, ms, ...a) => {
        const entry = { id: nextTimerId++, fn: () => fn(...a), ms, due: now + ms, fired: false, cleared: false };
        record.timers.push(entry);
        record.active.set(entry.id, entry);
        timerArmed.resolve();
        return entry.id;
      };
      ctx.clearTimeout = id => {
        const entry = record.active.get(id);
        if (entry) { entry.cleared = true; record.active.delete(id); }
      };
      const origDefer = ctx.__exactDefer;
      ctx.__exactDefer = fn => origDefer(() => {
        record.defers++;
        record.lastCallback = 'defer';
        fn();
      });
      return createContext(ctx, options);
    });

    // `__pages`: arms one deadline timer, wakes from the gated response via `__exactDefer`, and clears the timer without firing it.
    let pagesDone = false;
    const pagesRun = render.pages({ name: 'item', pattern: '/item/:id', source: 'itemPages', args: [] }, 10000)
      .then(v => { pagesDone = true; return v; });
    await Promise.all([arrivalOf('/pages').promise, perRealm[0].timerArmed]);
    expect(pagesDone).toBe(false);
    expect(perRealm[0].timers.map(t => t.ms)).toEqual([10000]);
    gateOf('/pages').resolve();
    const listed = await pagesRun;
    expect(listed.map(p => p.location)).toEqual(['/item/a', '/item/b']);
    expect({
      polling: perRealm[0].timers.filter(t => t.ms <= 10).length,
      fired: perRealm[0].timers[0].fired,
      cleared: perRealm[0].timers[0].cleared,
      active: perRealm[0].active.size,
      lastCallback: perRealm[0].lastCallback,
    }).toEqual({ polling: 0, fired: false, cleared: true, active: 0, lastCallback: 'defer' });

    // `__render`: settles on the gated response via `__exactDefer` and clears its single deadline timer.
    let okDone = false;
    const okRun = render('/item/a', 10000).then(v => { okDone = true; return v; });
    await Promise.all([arrivalOf('/item/a').promise, perRealm[1].timerArmed]);
    expect(okDone).toBe(false);
    expect(perRealm[1].timers.map(t => t.ms)).toEqual([10000]);
    gateOf('/item/a').resolve();
    const ok = await okRun;
    expect({ status: ok.status, settled: ok.settled, text: /data-testid="note"[^>]*>([^<]*)</.exec(ok.html)?.[1] })
      .toEqual({ status: 200, settled: true, text: 'ok-a' });
    expect({
      polling: perRealm[1].timers.filter(t => t.ms <= 10).length,
      fired: perRealm[1].timers[0].fired,
      cleared: perRealm[1].timers[0].cleared,
      active: perRealm[1].active.size,
      lastCallback: perRealm[1].lastCallback,
    }).toEqual({ polling: 0, fired: false, cleared: true, active: 0, lastCallback: 'defer' });

    // `__render`: settles on resource rejection via `__exactDefer` without firing the deadline timer.
    let failDone = false;
    const failRun = render('/item/fail', 10000).then(v => { failDone = true; return v; });
    await Promise.all([arrivalOf('/item/fail').promise, perRealm[2].timerArmed]);
    expect(failDone).toBe(false);
    gateOf('/item/fail').resolve();
    const failed = await failRun;
    expect({ status: failed.status, settled: failed.settled, failed: failed.failed.length }).toEqual({ status: 200, settled: true, failed: 1 });
    expect({
      polling: perRealm[2].timers.filter(t => t.ms <= 10).length,
      fired: perRealm[2].timers[0].fired,
      cleared: perRealm[2].timers[0].cleared,
      active: perRealm[2].active.size,
      lastCallback: perRealm[2].lastCallback,
    }).toEqual({ polling: 0, fired: false, cleared: true, active: 0, lastCallback: 'defer' });

    // `__render`: stays pending on a stalled fetch until the controlled clock fires the single 120 ms deadline timer.
    let hangDone = false;
    const hangRun = render('/item/hang', 120).then(v => { hangDone = true; return v; });
    await Promise.all([arrivalOf('/item/hang').promise, perRealm[3].timerArmed]);
    await new Promise(resolve => setImmediate(resolve));
    expect(hangDone).toBe(false);
    expect(perRealm[3].timers.map(t => t.ms)).toEqual([120]);
    perRealm[3].advance(120);
    const expired = await hangRun;
    expect({ status: expired.status, settled: expired.settled, render: expired.render })
      .toEqual({ status: 503, settled: false, render: 120 });
    expect({
      timers: perRealm[3].timers.length,
      fired: perRealm[3].timers[0].fired,
      active: perRealm[3].active.size,
      lastCallback: perRealm[3].lastCallback,
    }).toEqual({ timers: 1, fired: true, active: 0, lastCallback: 'timer' });
  } finally {
    realmSpy?.mockRestore();
    api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);
