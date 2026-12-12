import { expect, spyOn, test } from 'bun:test';
import { mkdtempSync, readdirSync, rmSync, statSync, writeFileSync, mkdirSync } from 'node:fs';
import net from 'node:net';
import { resolve } from 'node:path';
import vm from 'node:vm';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');

async function builtPages(source, data, check) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/render-build-pool-test-')), dist = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Render Build Pool', app: { id: 'test.render-build-pool', name: 'Render Build Pool', origin: 'https://pages.invalid' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    if (data !== null) writeFileSync(resolve(dir, 'app.ts'), data);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-build-pool-test', '--out', dist], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, NO_COLOR: '1', FORCE_COLOR: '0' }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    await check({ status, stdout, stderr, output: stdout + stderr, dist });
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

const noteOf = html => /data-testid="note"[^>]*>([^<]*)</.exec(html)?.[1];

/** Run `fn` with every build worker's VM `performance.now` / `setTimeout` bound to a shared
 * controlled clock (`ctrl[0]`: sync-block gate, `ctrl[1]`: virtual ms, `ctrl[2]`: shutdown,
 * `ctrl[3]`: active positive-delay timers). */
async function withControlledWorkerClock(dist, fn) {
  const sab = new SharedArrayBuffer(16);
  const ctrl = new Int32Array(sab);
  const preloadPath = resolve(dist, `.controlled-clock-${Date.now()}-${Math.random().toString(16).slice(2)}.mjs`);
  writeFileSync(preloadPath, `import vm from 'node:vm';
import { workerData } from 'node:worker_threads';
const sab = workerData?.__testClockSab;
if (sab instanceof SharedArrayBuffer) {
  const ctrl = new Int32Array(sab);
  const origCreateContext = vm.createContext;
  vm.createContext = (ctx, options) => {
    const active = new Map();
    let nextId = 1;
    const fireDue = () => {
      const now = Atomics.load(ctrl, 1);
      for (const [id, entry] of [...active]) {
        if (entry.due > now) continue;
        active.delete(id);
        if (entry.counted) { Atomics.sub(ctrl, 3, 1); Atomics.notify(ctrl, 3); }
        entry.fn();
      }
    };
    (async () => {
      let seen = Atomics.load(ctrl, 1);
      while (Atomics.load(ctrl, 2) === 0) {
        const wait = Atomics.waitAsync(ctrl, 1, seen, 10000);
        const res = wait.async ? await wait.value : wait.value;
        seen = Atomics.load(ctrl, 1);
        fireDue();
        if (res === 'timed-out') break;
      }
    })();
    ctx.performance = { now: () => Atomics.load(ctrl, 1) };
    ctx.setTimeout = (fn, ms = 0, ...a) => {
      const id = nextId++;
      const delay = Math.max(0, Number(ms) || 0);
      const counted = delay > 0;
      const due = Atomics.load(ctrl, 1) + delay;
      active.set(id, { due, counted, fn: () => fn(...a) });
      if (counted) { Atomics.add(ctrl, 3, 1); Atomics.notify(ctrl, 3); }
      if (due <= Atomics.load(ctrl, 1)) queueMicrotask(fireDue);
      return id;
    };
    ctx.clearTimeout = id => {
      const entry = active.get(id);
      if (!entry) return;
      active.delete(id);
      if (entry.counted) { Atomics.sub(ctrl, 3, 1); Atomics.notify(ctrl, 3); }
    };
    ctx.__testEnterSyncBlock = () => {
      Atomics.store(ctrl, 0, 1);
      Atomics.notify(ctrl, 0);
      while (Atomics.load(ctrl, 0) === 1) {
        if (Atomics.wait(ctrl, 0, 1, 10000) === 'timed-out') break;
      }
    };
    return origCreateContext(ctx, options);
  };
}
`);
  const OrigWorker = globalThis.Worker;
  globalThis.Worker = class ControlledWorker extends OrigWorker {
    constructor(url, opts = {}) {
      super(url, {
        ...opts,
        workerData: opts.workerData && typeof opts.workerData === 'object' ? { ...opts.workerData, __testClockSab: sab } : opts.workerData,
        preload: [...(opts.preload ?? []), preloadPath],
      });
    }
  };
  const advance = ms => {
    Atomics.store(ctrl, 1, ms);
    Atomics.notify(ctrl, 1);
  };
  const waitAtLeast = async (index, target, timeoutMs = 10000) => {
    const deadline = performance.now() + timeoutMs;
    for (;;) {
      const cur = Atomics.load(ctrl, index);
      if (cur >= target) return cur;
      const left = Math.max(1, Math.ceil(deadline - performance.now()));
      const waited = Atomics.waitAsync(ctrl, index, cur, left);
      const status = waited.async ? await waited.value : waited.value;
      if (status === 'timed-out') return Atomics.load(ctrl, index);
    }
  };
  try {
    return await fn({ ctrl, advance, waitAtLeast });
  } finally {
    Atomics.store(ctrl, 2, 1);
    Atomics.store(ctrl, 0, 2);
    Atomics.notify(ctrl, 0);
    Atomics.notify(ctrl, 1);
    Atomics.notify(ctrl, 3);
    globalThis.Worker = OrigWorker;
    rmSync(preloadPath, { force: true });
  }
}

test('build worker pool isolates deadlines, preserves fixed-length and streaming bodies within IPC bounds, shares cache, tears down stream errors, preserves response decoding/abort semantics, and bounds diagnostic backpressure', async () => {
  const { BUILD_CONCURRENCY, flushDiagnostics, MAX_IPC_CHUNK_BYTES, MAX_PENDING_DIAGNOSTIC_BYTES, renderBuildPages, renderer } = await import('./render.mjs');
  const { cachingFetch } = await import('./http-cache.mjs');
  let sharedHits = 0, coldActive = 0, coldBoth = Promise.withResolvers();
  let isoFastArrived = Promise.withResolvers(), isoReleaseFast = Promise.withResolvers(), isoBlockerDone = false;
  let diagArrivals = new Map(), uploadAcks = new Map(), stalledUploadClosed = Promise.withResolvers();
  let bpCapReached = Promise.withResolvers();
  const waitMap = (map, key) => {
    if (!map.has(key)) map.set(key, Promise.withResolvers());
    return map.get(key);
  };
  const fourMiB = new Uint8Array(4 << 20);
  fourMiB.fill(77);
  fourMiB[0] = 65;
  fourMiB[fourMiB.byteLength - 1] = 90;
  const api = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/shared-4m') {
        sharedHits++;
        return new Response(fourMiB, { headers: { 'cache-control': 'public, max-age=3600', 'x-rev': String(sharedHits) } });
      }
      if (path === '/cold-no-store') {
        if (++coldActive >= 2) coldBoth.resolve();
        let timer;
        await Promise.race([coldBoth.promise, new Promise(r => { timer = setTimeout(r, 5000); })]).finally(() => clearTimeout(timer));
        return new Response('cold-ok', { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/iso/fast') {
        isoFastArrived.resolve();
        let timer;
        await Promise.race([
          isoReleaseFast.promise,
          new Promise(r => {
            if (request.signal.aborted) { r(); return; }
            timer = setTimeout(r, 10000);
            request.signal.addEventListener('abort', () => { clearTimeout(timer); r(); }, { once: true });
          }),
        ]).finally(() => clearTimeout(timer));
        return new Response('ok-fast', { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/iso/blocker-ready') {
        let timer;
        await Promise.race([isoFastArrived.promise, new Promise(r => { timer = setTimeout(r, 10000); })]).finally(() => clearTimeout(timer));
        return new Response('go', { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/iso/blocker-done') {
        isoBlockerDone = true;
        // Hold open until the controlled-clock deadline aborts `/item/blocker`.
        await new Promise(resolve => {
          if (request.signal.aborted) { resolve(); return; }
          const timer = setTimeout(resolve, 10000);
          request.signal.addEventListener('abort', () => { clearTimeout(timer); resolve(); }, { once: true });
        });
        return new Response('blocker-done', { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/strict-cl') {
        const cl = request.headers.get('content-length');
        const te = request.headers.get('transfer-encoding');
        if (cl === null || te !== null) return new Response('length required', { status: 411, headers: { 'cache-control': 'no-store' } });
        const bytes = new Uint8Array(await request.arrayBuffer());
        const summary = bytes.byteLength <= 32
          ? new TextDecoder().decode(bytes)
          : `len=${bytes.byteLength}:${bytes[0]}:${bytes[bytes.byteLength - 1]}`;
        const tpl = request.headers.get('x-tpl');
        return new Response(`cl=${cl}:${summary}${tpl ? `:tpl=${tpl}` : ''}`, { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/echo-bytes') {
        const bytes = new Uint8Array(await request.arrayBuffer());
        return new Response([...bytes].join(','), { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/echo-text') {
        return new Response(`got:${await request.text()}`, { headers: { 'cache-control': 'no-store' } });
      }
      if (path === '/utf16-text') {
        return new Response(new Uint8Array([0xff, 0xfe, 0x41, 0x00]), { headers: { 'content-type': 'text/plain', 'cache-control': 'no-store' } });
      }
      if (path === '/utf16-json') {
        return new Response(
          new Uint8Array([0xff, 0xfe, 0x7b, 0x00, 0x22, 0x00, 0x6b, 0x00, 0x22, 0x00, 0x3a, 0x00, 0x37, 0x00, 0x7d, 0x00]),
          { headers: { 'content-type': 'application/json', 'cache-control': 'no-store' } },
        );
      }
      if (path === '/png-mime') {
        return new Response(new Uint8Array([137, 80, 78, 71]), { headers: { 'content-type': 'image/png', 'cache-control': 'no-store' } });
      }
      if (path === '/png-mixed-mime') {
        return new Response(new Uint8Array([137, 80, 78, 71]), { headers: { 'content-type': 'Image/PNG; charset=binary', 'cache-control': 'no-store' } });
      }
      if (path === '/abort-payload') {
        return new Response('a=1&b=2', { headers: { 'content-type': 'application/x-www-form-urlencoded', 'cache-control': 'no-store' } });
      }
      if (path === '/abc') {
        return new Response('abc', { headers: { 'content-type': 'text/plain', 'cache-control': 'no-store' } });
      }
      if (path === '/after-bp-cap') {
        await bpCapReached.promise;
        return new Response('after-cap', { headers: { 'cache-control': 'no-store' } });
      }
      if (path.startsWith('/upload/')) {
        const id = path.slice(8);
        const reader = request.body.getReader();
        const first = await reader.read();
        waitMap(uploadAcks, id).resolve();
        const parts = [first.value];
        try {
          for (;;) {
            const next = await reader.read();
            if (next.done) break;
            parts.push(next.value);
          }
        } catch {
          if (id === 'stall') stalledUploadClosed.resolve();
          throw new Error('upload aborted');
        }
        if (id === 'stall') stalledUploadClosed.resolve();
        const text = parts.map(p => new TextDecoder().decode(p)).join('');
        return new Response(`got:${text}`, { headers: { 'cache-control': 'no-store' } });
      }
      if (path.startsWith('/ack/')) {
        await waitMap(uploadAcks, path.slice(5)).promise;
        return new Response('acked', { headers: { 'cache-control': 'no-store' } });
      }
      if (path.startsWith('/diag/')) {
        const id = path.slice(6);
        waitMap(diagArrivals, id).resolve();
        if (BUILD_CONCURRENCY >= 2 && id === '1') {
          let timer;
          await Promise.race([waitMap(diagArrivals, '2').promise, new Promise(r => { timer = setTimeout(r, 10000); })]).finally(() => clearTimeout(timer));
        }
        return new Response(`fail-${id}`, { status: 500, headers: { 'cache-control': 'no-store' } });
      }
      return new Response('missing', { status: 404 });
    },
  });
  try {
    // 1. Deterministic deadline isolation: the sibling signals explicitly when it enters its
    // synchronous block, stays blocked until `/item/fast` has committed, and deadline expiry is
    // driven solely by a controlled clock (no heuristic wall-clock sleeps).
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  if (args[0] === 'fast') return (await fetch('${api.url.origin}/iso/fast')).text();
  await (await fetch('${api.url.origin}/iso/blocker-ready')).text();
  (globalThis as any).__testEnterSyncBlock();
  return (await fetch('${api.url.origin}/iso/blocker-done')).text();
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      isoFastArrived = Promise.withResolvers();
      isoReleaseFast = Promise.withResolvers();
      isoBlockerDone = false;
      const pooledIso = [];
      let blockerStateWhenFastCommitted = null, blockerDoneWhenFastCommitted = null;
      await withControlledWorkerClock(dist, async ({ ctrl, advance, waitAtLeast }) => {
        const runPooled = renderBuildPages(dist, [{ location: '/item/fast' }, { location: '/item/blocker' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, deadline: 10000,
          onResult: (page, entry) => {
            if (entry.location === '/item/fast') {
              blockerStateWhenFastCommitted = Atomics.load(ctrl, 0);
              blockerDoneWhenFastCommitted = isoBlockerDone;
              advance(10000);
              Atomics.store(ctrl, 0, 2);
              Atomics.notify(ctrl, 0);
            }
            pooledIso.push([entry.location, page.status, page.settled, noteOf(page.html)]);
          },
        });
        expect(await waitAtLeast(0, 1)).toBe(1);
        isoReleaseFast.resolve();
        await runPooled;
      });
      expect(blockerStateWhenFastCommitted).toBe(1);
      expect(blockerDoneWhenFastCommitted).toBe(false);
      expect(pooledIso[0]).toEqual(['/item/fast', 200, true, 'ok-fast']);
      expect(pooledIso[1].slice(0, 3)).toEqual(['/item/blocker', 503, false]);

      // Serial (`concurrency: 1`) on a controlled clock: `/item/fast` waits for its deadline because no sibling starts.
      isoFastArrived = Promise.withResolvers();
      isoReleaseFast = Promise.withResolvers();
      isoBlockerDone = false;
      const serialIso = [];
      let serialNow = 0, serialTimerId = 1;
      const serialTimers = new Map();
      const serialTimerArmed = Promise.withResolvers();
      const origCreateContext = vm.createContext;
      const serialSpy = spyOn(vm, 'createContext').mockImplementation((ctx, options) => {
        ctx.performance = { now: () => serialNow };
        ctx.setTimeout = (fn, ms = 0, ...a) => {
          const id = serialTimerId++;
          serialTimers.set(id, { due: serialNow + ms, fn: () => fn(...a) });
          serialTimerArmed.resolve();
          return id;
        };
        ctx.clearTimeout = id => { serialTimers.delete(id); };
        return origCreateContext(ctx, options);
      });
      try {
        const serialRun = renderBuildPages(dist, [{ location: '/item/fast' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 1, deadline: 10000,
          onResult: (page, entry) => serialIso.push([entry.location, page.status, page.settled]),
        });
        await Promise.all([isoFastArrived.promise, serialTimerArmed.promise]);
        expect(serialIso).toEqual([]);
        serialNow = 10000;
        for (const [id, entry] of [...serialTimers]) {
          if (entry.due > serialNow) continue;
          serialTimers.delete(id);
          entry.fn();
        }
        await serialRun;
      } finally {
        serialSpy.mockRestore();
      }
      expect(serialIso).toEqual([['/item/fast', 503, false]]);
    });

    // 2. Cold `no-store` requests proceed independently; shared cache hits (4 MiB contiguous entry)
    // preserve `.clone().url`, never detach cached buffers, and bound every IPC chunk's backing ArrayBuffer to 64 KiB.
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  if (args[0].startsWith('cold-')) {
    const res = await fetch('${api.url.origin}/cold-no-store');
    const cloneUrl = res.clone().url;
    return (await res.text()) + '|' + cloneUrl;
  }
  const res = await fetch('${api.url.origin}/shared-4m');
  const cloneUrl = res.clone().url;
  const rev = res.headers.get('x-rev');
  const reader = res.body!.getReader();
  let total = 0, maxBuf = 0, sumBuf = 0, first = -1, last = -1;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (first < 0 && value.byteLength > 0) first = value[0];
    if (value.byteLength > 0) last = value[value.byteLength - 1];
    total += value.byteLength;
    sumBuf += value.buffer.byteLength;
    if (value.buffer.byteLength > maxBuf) maxBuf = value.buffer.byteLength;
  }
  return rev + '|' + total + '|' + maxBuf + '|' + sumBuf + '|' + first + '|' + last + '|' + cloneUrl;
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      coldActive = 0; coldBoth = Promise.withResolvers();
      const coldPages = [];
      await renderBuildPages(dist, [{ location: '/item/cold-1' }, { location: '/item/cold-2' }], {
        buildOrigin: 'https://pages.invalid', concurrency: 2, deadline: 1000,
        onResult: page => coldPages.push([page.status, noteOf(page.html)]),
      });
      expect(coldPages).toEqual([
        [200, `cold-ok|${api.url.origin}/cold-no-store`],
        [200, `cold-ok|${api.url.origin}/cold-no-store`],
      ]);

      sharedHits = 0;
      const sharedCache = cachingFetch((input, init) => fetch(input, { ...init, credentials: 'omit' }));
      await renderBuildPages(dist, [{ location: '/item/s0' }], {
        buildOrigin: 'https://pages.invalid', concurrency: 1, fetched: sharedCache, onResult: () => {},
      });
      await sharedCache.stored();
      expect(sharedHits).toBe(1);
      const pooledShared = [];
      await renderBuildPages(dist, [{ location: '/item/s1' }, { location: '/item/s2' }, { location: '/item/s3' }], {
        buildOrigin: 'https://pages.invalid', concurrency: 2, fetched: sharedCache,
        onResult: page => pooledShared.push(noteOf(page.html)),
      });
      expect(sharedHits).toBe(1);
      for (const line of pooledShared) {
        const [rev, total, maxBuf, sumBuf, first, last, cloneUrl] = line.split('|');
        expect(rev).toBe('1');
        expect(Number(total)).toBe(4 << 20);
        expect(Number(maxBuf)).toBeLessThanOrEqual(MAX_IPC_CHUNK_BYTES);
        expect(Number(sumBuf)).toBe(4 << 20);
        expect([Number(first), Number(last)]).toEqual([65, 90]);
        expect(cloneUrl).toBe(`${api.url.origin}/shared-4m`);
      }
    });

    // 3. Fixed-length POSTs keep `Content-Length` (no HTTP 411), one-shot async-iterable getters
    // that throw after iterator acquisition work across request-time, serial, and pooled renders,
    // streamed non-Uint8Array chunks match Bun's encoding byte-for-byte, streaming POSTs keep
    // backpressure & abort propagation, and large/subarray upload chunks stay bounded to 64 KiB.
    const largeFixedLen = MAX_IPC_CHUNK_BYTES * 2 + 19;
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}\\nnet.fetch https://upload-check.test';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  const id = args[0];
  if (id === 'fixed-err') {
    const res = await fetch('${api.url.origin}/strict-cl', { method: 'POST', body: 'hello', redirect: 'error' });
    return res.status + '|' + (await res.text());
  }
  if (id === 'fixed-follow') {
    const res = await fetch('${api.url.origin}/strict-cl', { method: 'POST', body: 'hello' });
    return res.status + '|' + (await res.text());
  }
  if (id === 'fixed-large') {
    const buf = new Uint8Array(${largeFixedLen});
    buf.fill(66); buf[0] = 65; buf[buf.byteLength - 1] = 67;
    const res = await fetch('${api.url.origin}/strict-cl', { method: 'POST', body: buf, redirect: 'error' });
    return res.status + '|' + (await res.text());
  }
  if (id === 'getter-req') {
    let reads = 0;
    const req = new Request('${api.url.origin}/strict-cl', {
      method: 'POST',
      get body() { if (++reads > 1) throw new Error('body getter read twice'); return 'data'; },
    });
    const res = await fetch(req);
    return res.status + '|' + (await res.text()) + '|reads=' + reads;
  }
  if (id === 'getter-fetch') {
    let reads = 0;
    const res = await fetch('${api.url.origin}/strict-cl', {
      method: 'POST',
      get body() { if (++reads > 1) throw new Error('body getter read twice'); return 'data'; },
    });
    return res.status + '|' + (await res.text()) + '|reads=' + reads;
  }
  if (id.startsWith('oneshot-')) {
    let opened = false;
    const body = Object.freeze({
      get [Symbol.asyncIterator]() {
        if (opened) throw new Error('already opened');
        return () => {
          opened = true;
          return (async function* () { yield 'data'; })();
        };
      },
    });
    const init = Object.freeze({ method: 'POST', body: body as any, duplex: 'half' } as RequestInit);
    const res = id === 'oneshot-req'
      ? await fetch(new Request('${api.url.origin}/echo-text', init))
      : await fetch('${api.url.origin}/echo-text', init);
    return res.status + '|' + (await res.text());
  }
  if (id === 'req-template') {
    const tpl = new Request('${api.url.origin}/template', { method: 'POST', body: 'payload', headers: { 'x-tpl': 'yes' } });
    const d1 = new Request('${api.url.origin}/strict-cl', tpl);
    const r1 = await fetch(d1);
    const tpl2 = new Request('${api.url.origin}/template', { method: 'POST', body: 'again', headers: { 'x-tpl': 'clone' } });
    const d2 = new Request('${api.url.origin}/strict-cl', tpl2.clone());
    const r2 = await fetch(d2);
    return [r1.status, await r1.text(), r2.status, await r2.text(), String(tpl2.bodyUsed)].join('|');
  }
  if (id === 'req-own-body-getter') {
    const tpl = new Request('${api.url.origin}/template', { method: 'POST', body: 'ignored', headers: { 'x-tpl': 'own' } });
    let reads = 0;
    Object.defineProperty(tpl, 'body', {
      get() { if (++reads > 1) throw new Error('own body getter read twice'); return 'override'; },
      configurable: true,
    });
    const res = await fetch(new Request('${api.url.origin}/strict-cl', tpl));
    return res.status + '|' + (await res.text()) + '|reads=' + reads;
  }
  if (id === 'req-private-init') {
    let opened = false;
    class PrivateInit {
      #method = 'POST';
      #signal = new AbortController().signal;
      #duplex = 'half';
      get method() { return this.#method; }
      get signal() { return this.#signal; }
      get duplex() { return this.#duplex; }
      get body() {
        return Object.freeze({
          get [Symbol.asyncIterator]() {
            if (opened) throw new Error('already opened');
            return () => { opened = true; return (async function* () { yield 'priv-data'; })(); };
          },
        });
      }
    }
    const res = await fetch(new Request('${api.url.origin}/echo-text', new PrivateInit() as any));
    return res.status + '|' + (await res.text());
  }
  if (id === 'stream-types') {
    const body = new ReadableStream({
      start(c) {
        c.enqueue('hello');
        c.enqueue('a\\uD800b');
        c.enqueue(new Uint16Array([257, 515]));
        c.enqueue(new DataView(new Uint8Array([9, 1, 2, 3, 4, 9]).buffer, 1, 4));
        c.enqueue(new Uint8Array([7, 8]).buffer);
        c.close();
      },
    });
    const res = await fetch('${api.url.origin}/echo-bytes', { method: 'POST', body, duplex: 'half', redirect: 'error' } as RequestInit);
    return res.text();
  }
  if (id === 'upload-ipc-bound') {
    const slab = new Uint8Array(4 << 20);
    slab.fill(88);
    const smallSub = slab.subarray(1024, 2048);
    const big = new Uint8Array(${MAX_IPC_CHUNK_BYTES * 3 + 17});
    big.fill(66); big[0] = 65; big[big.byteLength - 1] = 67;
    const body = new ReadableStream({
      start(c) { c.enqueue(smallSub); c.enqueue(big); c.close(); },
    });
    const res = await fetch('https://upload-check.test/in', { method: 'POST', body, duplex: 'half', redirect: 'error' } as RequestInit);
    return res.text();
  }
  if (id.startsWith('async-')) {
    async function* chunks() {
      yield 'part1-' + id;
      await (await fetch('${api.url.origin}/ack/' + id)).text();
      yield new TextEncoder().encode('-part2');
    }
    const req = id.endsWith('-req')
      ? new Request('${api.url.origin}/upload/' + id, { method: 'POST', body: chunks() as any, duplex: 'half' } as RequestInit)
      : '${api.url.origin}/upload/' + id;
    const res = id.endsWith('-req')
      ? await fetch(req)
      : await fetch(req, { method: 'POST', body: chunks() as any, duplex: 'half' } as RequestInit);
    return res.text();
  }
  const body = new ReadableStream({
    start(controller) {
      controller.enqueue(new TextEncoder().encode('part1-' + id));
      if (id === 'stall') return;
      fetch('${api.url.origin}/ack/' + id).then(r => r.text()).then(() => {
        controller.enqueue(new TextEncoder().encode('-part2'));
        controller.close();
      }, err => controller.error(err));
    },
  });
  const res = await fetch('${api.url.origin}/upload/' + id, { method: 'POST', body, duplex: 'half' } as RequestInit);
  return res.text();
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      const parityItems = [
        { location: '/item/fixed-err' },
        { location: '/item/fixed-follow' },
        { location: '/item/fixed-large' },
        { location: '/item/getter-req' },
        { location: '/item/getter-fetch' },
        { location: '/item/oneshot-fetch' },
        { location: '/item/oneshot-req' },
        { location: '/item/req-template' },
        { location: '/item/req-own-body-getter' },
        { location: '/item/req-private-init' },
        { location: '/item/stream-types' },
        { location: '/item/async-1' },
        { location: '/item/async-2-req' },
        { location: '/item/s1' },
        { location: '/item/s2' },
      ];
      uploadAcks = new Map();
      const serialOut = [], pooledOut = [];
      await renderBuildPages(dist, parityItems, {
        buildOrigin: 'https://pages.invalid', concurrency: 1, deadline: 2000,
        onResult: page => serialOut.push([page.status, page.html]),
      });
      uploadAcks = new Map();
      await renderBuildPages(dist, parityItems, {
        buildOrigin: 'https://pages.invalid', concurrency: 2, deadline: 2000,
        onResult: page => pooledOut.push([page.status, page.html]),
      });
      // Request-time rendering (`renderer`) also normalizes one-shot async iterables and Request templates cleanly.
      const requestRender = renderer(dist, { buildOrigin: 'https://pages.invalid' });
      requestRender.ahead = false;
      for (const [loc, expected] of [
        ['/item/oneshot-req', '200|got:data'],
        ['/item/req-template', '200|cl=7:payload:tpl=yes|200|cl=5:again:tpl=clone|false'],
        ['/item/req-own-body-getter', '200|cl=8:override:tpl=own|reads=1'],
        ['/item/req-private-init', '200|got:priv-data'],
      ]) {
        const reqPage = await requestRender(loc);
        expect([reqPage.status, reqPage.failed, noteOf(reqPage.html)]).toEqual([200, [], expected]);
      }

      const expectedTypes = [
        ...new TextEncoder().encode('hello'),
        ...new TextEncoder().encode('a\uD800b'),
        ...new Uint8Array(new Uint16Array([257, 515]).buffer),
        1, 2, 3, 4,
        7, 8,
      ].join(',');
      expect(serialOut.map(([s, h]) => [s, noteOf(h)])).toEqual([
        [200, '200|cl=5:hello'],
        [200, '200|cl=5:hello'],
        [200, `200|cl=${largeFixedLen}:len=${largeFixedLen}:65:67`],
        [200, '200|cl=4:data|reads=1'],
        [200, '200|cl=4:data|reads=1'],
        [200, '200|got:data'],
        [200, '200|got:data'],
        [200, '200|cl=7:payload:tpl=yes|200|cl=5:again:tpl=clone|false'],
        [200, '200|cl=8:override:tpl=own|reads=1'],
        [200, '200|got:priv-data'],
        [200, expectedTypes],
        [200, 'got:part1-async-1-part2'],
        [200, 'got:part1-async-2-req-part2'],
        [200, 'got:part1-s1-part2'],
        [200, 'got:part1-s2-part2'],
      ]);
      expect(pooledOut).toEqual(serialOut);

      // Verify streaming upload IPC chunks never send oversized backing buffers.
      const observedUpload = [];
      const inspectUpload = async req => {
        const reader = req.body.getReader();
        let total = 0, maxBuf = 0, sumBuf = 0;
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          total += value.byteLength;
          sumBuf += value.buffer.byteLength;
          if (value.buffer.byteLength > maxBuf) maxBuf = value.buffer.byteLength;
        }
        observedUpload.push({ total, maxBuf, sumBuf });
        return Object.defineProperty(new Response(`up=${total}`, { headers: { 'cache-control': 'no-store' } }), 'url', { value: req.url, configurable: true });
      };
      await renderBuildPages(dist, [{ location: '/item/upload-ipc-bound' }, { location: '/item/upload-ipc-bound' }], {
        buildOrigin: 'https://pages.invalid', concurrency: 2, fetched: inspectUpload, onResult: () => {},
      });
      const expectedTotal = 1024 + MAX_IPC_CHUNK_BYTES * 3 + 17;
      expect(observedUpload).toHaveLength(2);
      for (const sample of observedUpload) {
        expect(sample.total).toBe(expectedTotal);
        expect(sample.maxBuf).toBeLessThanOrEqual(MAX_IPC_CHUNK_BYTES);
        expect(sample.sumBuf).toBe(expectedTotal);
      }

      // Deadline expiry aborts a stalled streaming upload across the worker boundary without
      // giving the healthy sibling a wall-clock deadline race.
      uploadAcks = new Map();
      stalledUploadClosed = Promise.withResolvers();
      const s3Committed = Promise.withResolvers();
      const stalledRes = [];
      await withControlledWorkerClock(dist, async ({ advance, waitAtLeast }) => {
        const runStalled = renderBuildPages(dist, [{ location: '/item/s3' }, { location: '/item/stall' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, deadline: 10000,
          onResult: (page, entry) => {
            stalledRes.push([entry.location, page.status, noteOf(page.html)]);
            if (entry.location === '/item/s3') s3Committed.resolve();
          },
        });
        await Promise.all([s3Committed.promise, waitMap(uploadAcks, 'stall').promise]);
        expect(await waitAtLeast(3, 1)).toBeGreaterThanOrEqual(1);
        advance(10000);
        await runStalled;
      });
      expect(stalledRes).toEqual([
        ['/item/s3', 200, 'got:part1-s3-part2'],
        ['/item/stall', 503, ''],
      ]);
      let abortTimer;
      const closedInTime = await Promise.race([
        stalledUploadClosed.promise.then(() => true),
        new Promise(r => { abortTimer = setTimeout(() => r(false), 3000); }),
      ]).finally(() => clearTimeout(abortTimer));
      expect(closedInTime).toBe(true);
    });

    // 4. Pull-driven response streaming bounds chunks pulled under `maxResponseBytes`, keeps
    // download IPC backing buffers <= 64 KiB, and tears down open streaming uploads immediately
    // when a response stream errors after headers (before `pool.close()`).
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch https://stream.test';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  if (args[0].startsWith('large-')) {
    const res = await fetch('https://stream.test/large');
    const reader = res.body!.getReader();
    let total = 0, maxBuf = 0, sumBuf = 0, first = -1, last = -1;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (first < 0 && value.byteLength > 0) first = value[0];
      if (value.byteLength > 0) last = value[value.byteLength - 1];
      total += value.byteLength;
      sumBuf += value.buffer.byteLength;
      if (value.buffer.byteLength > maxBuf) maxBuf = value.buffer.byteLength;
    }
    return 'len=' + total + ':' + maxBuf + ':' + sumBuf + ':' + first + ':' + last;
  }
  if (args[0].startsWith('err-upload-')) {
    const body = new ReadableStream({
      start(c) { c.enqueue(new Uint8Array([1, 2, 3])); },
    });
    const res = await fetch('https://stream.test/err-after-head', { method: 'POST', body, duplex: 'half', redirect: 'error' } as RequestInit);
    return res.text();
  }
  const res = await fetch('https://stream.test/capped', { exactIndependentHttp: { maxResponseBytes: 1024 } } as RequestInit);
  return res.text();
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      const largeTotal = 1024 + MAX_IPC_CHUNK_BYTES * 3 + 17;
      const makeFetched = () => {
        let pulls = 0;
        const errReqs = [];
        const fn = async input => {
          const url = input instanceof Request ? input.url : String(input);
          if (url.endsWith('/large')) {
            const slab = new Uint8Array(4 << 20);
            slab.fill(88);
            const sub = slab.subarray(2048, 3072);
            sub[0] = 65;
            const payload = new Uint8Array(MAX_IPC_CHUNK_BYTES * 3 + 17);
            payload.fill(66); payload[payload.byteLength - 1] = 67;
            const res = new Response(new ReadableStream({ start(c) { c.enqueue(sub); c.enqueue(payload); c.close(); } }), { headers: { 'cache-control': 'no-store' } });
            return Object.defineProperty(res, 'url', { value: url, configurable: true });
          }
          if (url.endsWith('/err-after-head')) {
            const reader = input.body.getReader();
            const first = await reader.read();
            expect(first.done).toBe(false);
            const nextRead = reader.read().then(() => 'resolved', () => 'rejected');
            errReqs.push({ signal: input.signal, nextRead, reader });
            const broken = new ReadableStream({ pull(c) { c.error(new Error('upstream body broke')); } });
            return Object.defineProperty(new Response(broken, { status: 200, headers: { 'cache-control': 'no-store' } }), 'url', { value: url, configurable: true });
          }
          let sent = 0;
          const body = new ReadableStream({
            pull(c) { pulls++; c.enqueue(new Uint8Array(1024)); if (++sent >= 4096) c.close(); },
          });
          return Object.defineProperty(new Response(body, { headers: { 'cache-control': 'no-store' } }), 'url', { value: url, configurable: true });
        };
        return { fn, pulls: () => pulls, errReqs };
      };
      const serialFeed = makeFetched(), pooledFeed = makeFetched();
      const serialPages = [], pooledPages = [], serialFailed = [], pooledFailed = [];
      const entries = [{ location: '/item/cap-1' }, { location: '/item/cap-2' }, { location: '/item/large-1' }, { location: '/item/large-2' }];
      await renderBuildPages(dist, entries, { buildOrigin: 'https://pages.invalid', concurrency: 1, fetched: serialFeed.fn, onResult: p => { serialPages.push(p.html); serialFailed.push(p.failed); } });
      await renderBuildPages(dist, entries, { buildOrigin: 'https://pages.invalid', concurrency: 2, fetched: pooledFeed.fn, onResult: p => { pooledPages.push(p.html); pooledFailed.push(p.failed); } });
      expect(pooledFailed).toEqual(serialFailed);
      expect(pooledPages[0]).toBe(serialPages[0]);
      expect(pooledPages[1]).toBe(serialPages[1]);
      expect(pooledFailed[0].join(' ')).toContain('HTTP response exceeds limit');
      expect(pooledFailed[1].join(' ')).toContain('HTTP response exceeds limit');
      expect(serialFeed.pulls()).toBeGreaterThanOrEqual(4);
      expect(serialFeed.pulls()).toBeLessThanOrEqual(10);
      expect(pooledFeed.pulls()).toBeGreaterThanOrEqual(4);
      expect(pooledFeed.pulls()).toBeLessThanOrEqual(10);
      for (const html of [pooledPages[2], pooledPages[3]]) {
        const [, len, maxBuf, sumBuf, first, last] = /^len=(\d+):(\d+):(\d+):(\d+):(\d+)$/.exec(noteOf(html));
        expect(Number(len)).toBe(largeTotal);
        expect(Number(maxBuf)).toBeLessThanOrEqual(MAX_IPC_CHUNK_BYTES);
        expect(Number(sumBuf)).toBe(largeTotal);
        expect([Number(first), Number(last)]).toEqual([65, 67]);
      }

      // Asymmetric `fetch-error` teardown during an open streaming upload: `request.signal` aborts
      // on both serial and pooled paths, and in the pool pending `request.body` reads reject
      // immediately inside `onResult` (before `pool.close()` runs).
      for (const concurrency of [1, 2]) {
        const feed = makeFetched();
        const checkedInsideOnResult = [];
        await renderBuildPages(dist, [{ location: '/item/err-upload-1' }, { location: '/item/err-upload-2' }], {
          buildOrigin: 'https://pages.invalid', concurrency, fetched: feed.fn,
          onResult: async (page, _entry, i) => {
            expect(page.failed.join(' ')).toContain('upstream body broke');
            const rec = feed.errReqs[i];
            expect(rec.signal.aborted).toBe(true);
            if (concurrency === 2) {
              let timer;
              const state = await Promise.race([
                rec.nextRead,
                new Promise(r => { timer = setTimeout(() => r('hung'), 1000); }),
              ]).finally(() => clearTimeout(timer));
              checkedInsideOnResult.push({ aborted: rec.signal.aborted, bodyState: state });
            } else {
              rec.reader.cancel().catch(() => {});
              checkedInsideOnResult.push({ aborted: rec.signal.aborted });
            }
          },
        });
        expect(checkedInsideOnResult).toEqual(concurrency === 2
          ? [{ aborted: true, bodyState: 'rejected' }, { aborted: true, bodyState: 'rejected' }]
          : [{ aborted: true }, { aborted: true }]);
      }
    });

    // 5. Out-of-order runtime diagnostics preserve > 1 MiB stdout overflow + trailing stderr in page index order with clean spool removal,
    // and pages calling non-standard console methods (`console.timeStamp`, `console.write`) during init and render succeed.
    diagArrivals = new Map();
    const bigStdout = 'X'.repeat((1 << 20) + 128);
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
(console as any).timeStamp('render-init');
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ['1', '2', '3'];
  const res = await fetch('${api.url.origin}/diag/' + args[0]);
  const text = await res.text();
  if (!res.ok) {
    if (args[0] === '1') {
      console.log('start-1:' + 'X'.repeat((1 << 20) + 128) + ':end-1');
      console.error('final diagnostic');
    }
    (console as any).write('raw-', args[0], '\\n');
    (console as any).write(new Uint8Array([0xf0, 0x9f]));
    (console as any).write(new Uint8Array([0x98, 0x80]), '\\n');
    console.log('log-' + args[0]);
    console.error('diag-' + args[0]);
    throw new Error(text);
  }
  return text;
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      expect(output).toContain(`start-1:${bigStdout}:end-1`);
      expect(output).toContain('final diagnostic');
      expect(output).toContain('raw-1\n😀\n');
      expect(output).toContain('raw-2\n😀\n');
      expect(output).toContain('raw-3\n😀\n');
      const errSeq = output.split('\n').filter(line => /^diag-\d$/.test(line.trim()) || line.trim() === 'final diagnostic' || line.includes('exact: request 1 (note) failed'));
      expect(errSeq.map(line => /(?:final diagnostic|(?:diag|fail)-\d)/.exec(line)?.[0])).toEqual(['final diagnostic', 'diag-1', 'fail-1', 'diag-2', 'fail-2', 'diag-3', 'fail-3']);
      expect(output.indexOf('start-1:')).toBeLessThan(output.indexOf(':end-1'));
      expect(output.indexOf(':end-1')).toBeLessThan(output.indexOf('raw-1'));
      expect(output.indexOf('raw-1')).toBeLessThan(output.indexOf('log-1'));
      expect(output.indexOf('log-1')).toBeLessThan(output.indexOf('/item/1 →'));
      expect(output.indexOf('/item/1 →')).toBeLessThan(output.indexOf('raw-2'));
      expect(output.indexOf('raw-2')).toBeLessThan(output.indexOf('log-2'));
      expect(output.indexOf('log-2')).toBeLessThan(output.indexOf('/item/2 →'));
      expect(output.indexOf('/item/2 →')).toBeLessThan(output.indexOf('raw-3'));
      expect(output.indexOf('raw-3')).toBeLessThan(output.indexOf('log-3'));

      // Verify overflow spooled out of memory with 0700/0600 permissions while small pages stayed inline, and spool files clean up.
      const spoolDir = resolve(dist, '.diag-spool-test');
      diagArrivals = new Map();
      const observed = [];
      try {
        await renderBuildPages(dist, [{ location: '/item/1' }, { location: '/item/2' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, diagnosticSpoolDir: spoolDir,
          onResult: page => {
            const spooled = Boolean(page.diagnostics?.spoolPath);
            if (spooled && process.platform !== 'win32') {
              expect(statSync(spoolDir).mode & 0o777).toBe(0o700);
              expect(statSync(page.diagnostics.spoolPath).mode & 0o777).toBe(0o600);
            }
            observed.push({ inline: page.diagnostics?.entries?.length ?? 0, spooled });
            if (page.diagnostics?.spoolPath) rmSync(page.diagnostics.spoolPath, { force: true });
          },
        });
        expect(observed).toEqual([{ inline: 0, spooled: true }, { inline: expect.any(Number), spooled: false }]);
        expect(observed[1].inline).toBeGreaterThan(0);
        expect(readdirSync(spoolDir)).toEqual([]);
      } finally { rmSync(spoolDir, { recursive: true, force: true }); }
    });

    // 6. Upstream non-standard HTTP status (600) preserves status/body across worker IPC matching serial,
    // and worker Response reconstruction errors reject only the affected fetch without terminating the worker.
    const rawSrv = net.createServer(sock => {
      sock.once('data', () => {
        sock.end('HTTP/1.1 600 Weird Status\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello');
      });
    });
    await new Promise(resolve => rawSrv.listen(0, '127.0.0.1', resolve));
    const rawOrigin = `http://127.0.0.1:${rawSrv.address().port}`;
    try {
      await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${rawOrigin}\\nnet.fetch https://reconstruct.test';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  if (args[0].startsWith('status600-')) {
    const res = await fetch('${rawOrigin}/' + args[0]);
    const cloned = res.clone();
    return [res.status, res.statusText, res.ok, cloned.status, cloned.ok, cloned.url, await res.text(), await cloned.text()].join('|');
  }
  const res = await fetch('https://reconstruct.test/' + args[0]);
  return res.status + '|' + (await res.text());
}
`, async ({ status, output, dist }) => {
        expect(status, output).toBe(0);
        const pages600 = [{ location: '/item/status600-1' }, { location: '/item/status600-2' }];
        const serial600 = [], pooled600 = [];
        await renderBuildPages(dist, pages600, {
          buildOrigin: 'https://pages.invalid', concurrency: 1,
          onResult: page => serial600.push([page.status, page.failed, noteOf(page.html)]),
        });
        await renderBuildPages(dist, pages600, {
          buildOrigin: 'https://pages.invalid', concurrency: 2,
          onResult: page => pooled600.push([page.status, page.failed, noteOf(page.html)]),
        });
        expect(serial600).toEqual([
          [200, [], `600|Weird Status|false|600|false|${rawOrigin}/status600-1|hello|hello`],
          [200, [], `600|Weird Status|false|600|false|${rawOrigin}/status600-2|hello|hello`],
        ]);
        expect(pooled600).toEqual(serial600);

        let badAborted = false;
        const synthFetch = async input => {
          const url = input instanceof Request ? input.url : String(input);
          if (url.endsWith('/bad-head')) {
            input.signal?.addEventListener('abort', () => { badAborted = true; }, { once: true });
            return {
              status: 200, statusText: 'OK',
              headers: [['bad\r\nheader', 'v']],
              url, redirected: false, body: new ReadableStream({ start() {} }),
            };
          }
          return Object.defineProperty(new Response('still-alive', { headers: { 'cache-control': 'no-store' } }), 'url', { value: url, configurable: true });
        };
        const reconOut = [];
        await renderBuildPages(
          dist,
          [{ location: '/item/bad-head' }, { location: '/item/good-1' }, { location: '/item/good-2' }, { location: '/item/good-3' }],
          {
            buildOrigin: 'https://pages.invalid', concurrency: 2, fetched: synthFetch,
            onResult: (page, entry) => reconOut.push([entry.location, page.status, page.failed.length > 0, noteOf(page.html)]),
          },
        );
        expect(badAborted).toBe(true);
        expect(reconOut).toEqual([
          ['/item/bad-head', 200, true, ''],
          ['/item/good-1', 200, false, '200|still-alive'],
          ['/item/good-2', 200, false, '200|still-alive'],
          ['/item/good-3', 200, false, '200|still-alive'],
        ]);
      });
    } finally { rawSrv.close(); }

    // 7. Reconstructed worker Responses match serial UTF-16LE decoding (`text()` / `json()`),
    // preserve `blob().type` across clones, and keep unread bodies and clones abortable after
    // `admission.js` (`within`) has drained its clone and closed IPC transport.
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  const id = args[0];
  if (id === 'utf16-text') {
    const res = await fetch('${api.url.origin}/utf16-text');
    const c = res.clone();
    return (await res.text()) + '|' + (await c.text());
  }
  if (id === 'utf16-json') {
    const res = await fetch('${api.url.origin}/utf16-json');
    return String((await res.json()).k);
  }
  if (id === 'png-blob') {
    const res = await fetch('${api.url.origin}/png-mime');
    const c = res.clone();
    const b1 = await res.blob();
    const b2 = await c.blob();
    return b1.type + '|' + b1.size + '|' + b2.type + '|' + b2.size;
  }
  if (id === 'png-mixed') {
    const res = await fetch('${api.url.origin}/png-mixed-mime');
    return (await res.blob()).type;
  }
  if (id === 'abort-text') {
    const ctl = new AbortController();
    const res = await fetch('${api.url.origin}/abort-payload', { signal: ctl.signal });
    ctl.abort();
    try { return 'ok:' + (await res.text()); } catch (e: any) { return 'err:' + e.name; }
  }
  if (id === 'clone-mutate') {
    const readMutated = async (body: ReadableStream<Uint8Array>) => {
      const rd = body.getReader();
      const parts: Uint8Array[] = [];
      for (;;) {
        const { done, value } = await rd.read();
        if (done) break;
        if (parts.length === 0 && value.byteLength > 0) value[0] = 90;
        parts.push(value);
      }
      return parts.map(p => new TextDecoder().decode(p)).join('');
    };
    const r1 = await fetch('${api.url.origin}/abc');
    const c1 = r1.clone();
    const c2 = c1.clone();
    const m1 = await readMutated(c1.body!);
    const o1 = await r1.text();
    const o2 = await c2.text();
    const r2 = await fetch('${api.url.origin}/abc');
    const c3 = r2.clone();
    const m2 = await readMutated(r2.body!);
    const o3 = await c3.text();
    return [m1, o1, o2, m2, o3].join('|');
  }
  if (id === 'abort-clone-and-readers') {
    const runOne = async (fn: (r: Response, c: Response) => Promise<any>) => {
      const ctl = new AbortController();
      const r = await fetch('${api.url.origin}/abort-payload', { signal: ctl.signal });
      const c = r.clone();
      ctl.abort();
      try { await fn(r, c); return 'ok'; } catch (e: any) { return e.name; }
    };
    const results = [
      await runOne(r => r.text()),
      await runOne((_r, c) => c.text()),
      await runOne(r => r.arrayBuffer()),
      await runOne((_r, c) => c.bytes()),
      await runOne(r => r.blob()),
      await runOne(r => r.formData()),
      await runOne((_r, c) => c.body!.getReader().read()),
    ];
    // Cloning after abort must succeed and reject when the clone is read.
    const ctl = new AbortController();
    const r = await fetch('${api.url.origin}/abort-payload', { signal: ctl.signal });
    ctl.abort();
    const afterClone = r.clone();
    const afterRes = await afterClone.text().then(() => 'ok', (e: any) => e.name);
    return results.join(',') + '|' + afterRes;
  }
  return 'unknown';
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      const parityItems = [
        { location: '/item/utf16-text' },
        { location: '/item/utf16-json' },
        { location: '/item/png-blob' },
        { location: '/item/png-mixed' },
        { location: '/item/abort-text' },
        { location: '/item/clone-mutate' },
      ];
      const serialOut = [], pooledOut = [];
      await renderBuildPages(dist, parityItems, {
        buildOrigin: 'https://pages.invalid', concurrency: 1,
        onResult: p => serialOut.push([p.status, p.failed, p.html]),
      });
      await renderBuildPages(dist, parityItems, {
        buildOrigin: 'https://pages.invalid', concurrency: 2,
        onResult: p => pooledOut.push([p.status, p.failed, p.html]),
      });
      expect(serialOut.map(([s, f, h]) => [s, f, noteOf(h)])).toEqual([
        [200, [], 'A|A'],
        [200, [], '7'],
        [200, [], 'image/png|4|image/png|4'],
        [200, [], 'Image/PNG; charset=binary'],
        [200, [], 'err:AbortError'],
        [200, [], 'Zbc|abc|abc|Zbc|abc'],
      ]);
      expect(pooledOut).toEqual(serialOut);

      // In pooled rendering, every unread response body and its clones reject across all readers after transport cleanup.
      const cloneOut = [];
      await renderBuildPages(dist, [{ location: '/item/abort-clone-and-readers' }, { location: '/item/abort-clone-and-readers' }], {
        buildOrigin: 'https://pages.invalid', concurrency: 2,
        onResult: p => cloneOut.push([p.status, p.failed, noteOf(p.html)]),
      });
      expect(cloneOut).toEqual([
        [200, [], 'AbortError,AbortError,AbortError,AbortError,AbortError,AbortError,AbortError|AbortError'],
        [200, [], 'AbortError,AbortError,AbortError,AbortError,AbortError,AbortError,AbortError|AbortError'],
      ]);
    });

    // 8. Worker diagnostic IPC enforces bounded unacknowledged bytes: with coordinator draining
    // paused, a worker writing 128 x 64 KiB blocks at `MAX_PENDING_DIAGNOSTIC_BYTES` and resumes
    // to deliver every byte intact once the coordinator drains.
    await builtPages(`routes nav
  home "/" render=client
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).params.id) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return [];
  if (args[0] === 'flood') {
    const chunk = new Uint8Array(${MAX_IPC_CHUNK_BYTES});
    for (let i = 0; i < 128; i++) {
      chunk.fill(65 + (i % 26));
      (console as any).write(chunk);
      (globalThis as any).__testDiagWriteDone?.();
    }
    return 'flood-done';
  }
  return (await fetch('${api.url.origin}/after-bp-cap')).text();
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      bpCapReached = Promise.withResolvers();
      const countSab = new SharedArrayBuffer(4);
      const writeCounter = new Int32Array(countSab);
      const preloadPath = resolve(dist, `.diag-bp-${Date.now()}-${Math.random().toString(16).slice(2)}.mjs`);
      writeFileSync(preloadPath, `import vm from 'node:vm';
import { workerData } from 'node:worker_threads';
const sab = workerData?.__testWriteCountSab;
if (sab instanceof SharedArrayBuffer) {
  const counter = new Int32Array(sab);
  const origCreateContext = vm.createContext;
  vm.createContext = (ctx, options) => {
    ctx.__testDiagWriteDone = () => { Atomics.add(counter, 0, 1); };
    return origCreateContext(ctx, options);
  };
}
`);
      const OrigWorker = globalThis.Worker;
      const heldEvents = [];
      let heldBytes = 0, paused = true, floodDiagFlow = null, releaseFn = null;
      const otherCommitted = Promise.withResolvers();
      globalThis.Worker = class PausedDiagWorker extends OrigWorker {
        constructor(url, opts = {}) {
          const wd = opts.workerData && typeof opts.workerData === 'object'
            ? { ...opts.workerData, __testWriteCountSab: countSab }
            : opts.workerData;
          super(url, { ...opts, workerData: wd, preload: [...(opts.preload ?? []), preloadPath] });
          this._diagFlow = wd?.diagFlow instanceof SharedArrayBuffer ? new Int32Array(wd.diagFlow) : null;
        }
        addEventListener(type, listener, opts) {
          if (type !== 'message') return super.addEventListener(type, listener, opts);
          const wrapped = event => {
            if (paused && event.data?.type === 'diag') {
              if (!floodDiagFlow && this._diagFlow) floodDiagFlow = this._diagFlow;
              this._hasHeldDiag = true;
              heldEvents.push([listener, event]);
              heldBytes += event.data.chunk?.byteLength ?? 0;
              if (heldBytes >= MAX_PENDING_DIAGNOSTIC_BYTES) bpCapReached.resolve();
              return;
            }
            if (paused && this._hasHeldDiag && (event.data?.type === 'result' || event.data?.type === 'error')) {
              heldEvents.push([listener, event]);
              return;
            }
            listener(event);
          };
          const prevRelease = releaseFn;
          releaseFn = () => {
            prevRelease?.();
            paused = false;
            const queued = heldEvents.splice(0, heldEvents.length);
            for (const [fn, ev] of queued) fn(ev);
          };
          return super.addEventListener(type, wrapped, opts);
        }
      };
      const spoolDir = resolve(dist, '.bp-spool');
      const flushedChunks = [];
      let pendingAtResult = null;
      try {
        const run = renderBuildPages(dist, [{ location: '/item/other' }, { location: '/item/flood' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, diagnosticSpoolDir: spoolDir,
          onResult: async (page, entry) => {
            if (entry.location === '/item/other') {
              expect(noteOf(page.html)).toBe('after-cap');
              otherCommitted.resolve();
              return;
            }
            pendingAtResult = Atomics.load(floodDiagFlow, 0);
            const outSpy = spyOn(process.stdout, 'write').mockImplementation((chunk, cb) => {
              flushedChunks.push(Buffer.from(chunk));
              if (typeof cb === 'function') cb();
              return true;
            });
            try { await flushDiagnostics(page.diagnostics, spoolDir); }
            finally { outSpy.mockRestore(); }
          },
        });
        // `/item/other` only finishes after `bpCapReached` resolves, proving the flood worker
        // stays blocked at `MAX_PENDING_DIAGNOSTIC_BYTES` while sibling work runs to completion.
        await Promise.all([bpCapReached.promise, otherCommitted.promise]);
        expect(heldBytes).toBe(MAX_PENDING_DIAGNOSTIC_BYTES);
        expect(Atomics.load(writeCounter, 0)).toBeLessThanOrEqual(MAX_PENDING_DIAGNOSTIC_BYTES / MAX_IPC_CHUNK_BYTES);
        expect(Atomics.load(floodDiagFlow, 0)).toBe(MAX_PENDING_DIAGNOSTIC_BYTES);
        // Resume coordinator draining and verify every write finishes cleanly without data loss.
        releaseFn();
        await run;
      } finally {
        bpCapReached.resolve();
        paused = false;
        releaseFn?.();
        globalThis.Worker = OrigWorker;
        rmSync(preloadPath, { force: true });
        rmSync(spoolDir, { recursive: true, force: true });
      }
      expect(Atomics.load(writeCounter, 0)).toBe(128);
      expect(pendingAtResult).toBe(0);
      expect(Atomics.load(floodDiagFlow, 0)).toBe(-1);
      const totalBuf = Buffer.concat(flushedChunks);
      expect(totalBuf.byteLength).toBe(128 * MAX_IPC_CHUNK_BYTES);
      for (let i = 0; i < 128; i++) {
        const byte = 65 + (i % 26);
        const start = i * MAX_IPC_CHUNK_BYTES;
        expect(totalBuf[start]).toBe(byte);
        expect(totalBuf[start + MAX_IPC_CHUNK_BYTES - 1]).toBe(byte);
      }
    });
  } finally { api.stop(true); }
}, 120000);
