import { expect, spyOn, test } from 'bun:test';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { types } from 'node:util';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');

async function builtPages(source, data, check) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/render-build-test-')), dist = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Render Build', app: { id: 'test.render-build', name: 'Render Build', origin: 'https://pages.invalid' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    if (data !== null) writeFileSync(resolve(dir, 'app.ts'), data);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-build-test', '--out', dist], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, NO_COLOR: '1', FORCE_COLOR: '0' }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    await check({ status, stdout, stderr, output: stdout + stderr, dist });
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

const noteOf = html => /data-testid="note"[^>]*>([^<]*)</.exec(html)?.[1];

const listSpoolFds = needle => {
  if (!existsSync('/proc/self/fd')) return [];
  const leaked = [];
  for (const fd of readdirSync('/proc/self/fd')) {
    try {
      const target = readlinkSync(`/proc/self/fd/${fd}`);
      if (target.includes(needle)) leaked.push([fd, target]);
    } catch {}
  }
  return leaked;
};

test('mapOrdered enforces concurrency and reorder buffer bounds, preserves index order, and isolates cancelled sibling errors', async () => {
  const { mapOrdered } = await import('./render.mjs');
  const turn = () => new Promise(resolve => setImmediate(resolve));

  // 1. Out-of-order completion delivers strictly in index order within the concurrency bound.
  const items = [0, 1, 2, 3, 4, 5];
  const gates = items.map(() => Promise.withResolvers());
  const started = [];
  const startWaiters = new Map();
  const waitStarted = n => started.length >= n ? Promise.resolve() : new Promise(r => startWaiters.set(n, r));
  let active = 0, maxActive = 0;
  const delivered = [];
  const run1 = mapOrdered(items, async (item, index) => {
    started.push(index);
    startWaiters.get(started.length)?.();
    active++;
    if (active > maxActive) maxActive = active;
    await gates[index].promise;
    active--;
    return `v-${item}`;
  }, (value, item, index) => {
    delivered.push([index, item, value]);
  }, 3);
  await waitStarted(3);
  expect(started).toEqual([0, 1, 2]);
  expect(maxActive).toBe(3);
  gates[2].resolve();
  await waitStarted(4);
  gates[1].resolve();
  await waitStarted(5);
  expect(delivered).toEqual([]);
  gates[0].resolve();
  await waitStarted(6);
  expect(delivered).toEqual([[0, 0, 'v-0'], [1, 1, 'v-1'], [2, 2, 'v-2']]);
  gates[5].resolve();
  gates[4].resolve();
  gates[3].resolve();
  await run1;
  expect(maxActive).toBe(3);
  expect(delivered).toEqual(items.map(i => [i, i, `v-${i}`]));

  // 2. Reorder buffer strictly bounds buffered results to `2 * limit` behind a held head item.
  for (const limit of [2, 4]) {
    const maxBuffered = limit * 2;
    const head = Promise.withResolvers();
    const bufStarted = [], bufCompleted = [], drained = [];
    const filled = Promise.withResolvers();
    const count = maxBuffered + limit + 4;
    const runBuf = mapOrdered(Array.from({ length: count }, (_, i) => i), async item => {
      bufStarted.push(item);
      if (item === 0) await head.promise;
      else {
        bufCompleted.push(item);
        if (bufCompleted.length === maxBuffered) filled.resolve();
      }
      return item;
    }, value => drained.push(value), limit);
    await filled.promise;
    await turn();
    expect(bufStarted).toEqual(Array.from({ length: maxBuffered + 1 }, (_, i) => i));
    expect(bufCompleted).toHaveLength(maxBuffered);
    head.resolve();
    await runBuf;
    expect(drained).toEqual(Array.from({ length: count }, (_, i) => i));
  }

  // 3. Deterministic first-error order: a later rejection never overtakes an earlier error or commits past it.
  const errGates = Array.from({ length: 8 }, () => Promise.withResolvers());
  const errDelivered = [], errStarted = [];
  const errFourStarted = Promise.withResolvers();
  const errRun = mapOrdered(Array.from({ length: 8 }, (_, i) => i), async item => {
    errStarted.push(item);
    if (errStarted.length === 4) errFourStarted.resolve();
    return await errGates[item].promise;
  }, (value, item) => errDelivered.push([item, value]), 4);
  await errFourStarted.promise;
  errGates[3].reject(new Error('err-3'));
  await turn();
  expect(errStarted).toEqual([0, 1, 2, 3]);
  errGates[1].reject(new Error('err-1'));
  errGates[2].resolve('ok-2');
  errGates[0].resolve('ok-0');
  await expect(errRun).rejects.toThrow('err-1');
  expect(errDelivered).toEqual([[0, 'ok-0']]);
  expect(errStarted).toEqual([0, 1, 2, 3]);

  // 4. Fatal failure aborts siblings with a distinct cancellation reason and never discards the failing item's error.
  const abortGate = Promise.withResolvers();
  const headErr = Object.assign(new Error('head-failed'), { token: 'head' });
  let abortReason = null;
  const discarded = [];
  const bothStarted = Promise.withResolvers();
  let abortCount = 0;
  const abortRun = mapOrdered([0, 1], async (item, _idx, { signal }) => {
    if (++abortCount === 2) bothStarted.resolve();
    if (item === 1) {
      await new Promise((_, reject) => {
        const fail = () => { abortReason = signal.reason; reject(signal.reason); };
        if (signal.aborted) { fail(); return; }
        signal.addEventListener('abort', fail, { once: true });
      });
    }
    return await abortGate.promise;
  }, () => {}, 2, outcome => discarded.push(outcome));
  await bothStarted.promise;
  abortGate.reject(headErr);
  await expect(abortRun).rejects.toBe(headErr);
  expect(abortReason).not.toBeNull();
  expect(abortReason).not.toBe(headErr);
  expect(abortReason?.name).toBe('AbortError');
  expect(discarded.some(o => !o.ok && o.error === headErr)).toBe(false);

  // 5. Falsy thrown values and errors thrown in `onResult` propagate and stop later deliveries.
  await expect(mapOrdered([0, 1], async i => { if (i === 1) throw ''; return i; }, () => {}, 2)).rejects.toBe('');
  const afterOnResult = [];
  await expect(mapOrdered([0, 1, 2], async i => i, v => {
    afterOnResult.push(v);
    if (v === 1) throw new Error('commit-failed');
  }, 2)).rejects.toThrow('commit-failed');
  expect(afterOnResult).toEqual([0, 1]);
});

test('diagnostic capture keeps metadata host-owned, matches Bun console semantics without leaking warnings, and preserves valid records on spool failures', async () => {
  const {
    attachDiagnostics, createDiagnosticCapture, createDiagnosticSink, errorDiagnostics, flushDiagnostics, makeSpoolDirPath,
  } = await import('./render-build.mjs');
  const victim = resolve(tmpdir(), `exact-diag-victim-${process.pid}-${Date.now()}.txt`);
  const spoolDir = makeSpoolDirPath();
  const otherDir = makeSpoolDirPath();
  const unwritableDir = makeSpoolDirPath();
  writeFileSync(victim, 'do-not-read-or-delete');
  try {
    // 1. Page error carrying spoofed `.diagnostics.spoolPath` before any logging is ignored and refused.
    const spoofed = Object.assign(new Error('init fail'), { diagnostics: { spoolPath: victim } });
    const wrappedNone = attachDiagnostics(spoofed, null);
    expect(errorDiagnostics(wrappedNone)).toBeNull();
    await expect(flushDiagnostics(spoofed.diagnostics, spoolDir)).rejects.toThrow('untrusted');
    expect(existsSync(victim)).toBe(true);
    expect(readFileSync(victim, 'utf8')).toBe('do-not-read-or-delete');

    // 2. Frozen page error after logging carries only host-owned diagnostics, preserves host console
    // methods, accepts multi-arg `console.write`, keeps raw bytes across split UTF-8 writes, and
    // matches Bun's formatting and silent missing-label semantics without emitting process warnings.
    const warnings = [];
    const onWarning = w => warnings.push(w.message);
    process.on('warning', onWarning);
    let hostDiag, fmtDiag;
    try {
      const cap = createDiagnosticCapture(spoolDir);
      cap.console.log('host-line');
      cap.console.countReset('missing');
      cap.console.timeEnd('missing-timer');
      cap.console.timeLog('missing-timer');
      expect(() => cap.console.timeStamp('render')).not.toThrow();
      expect(() => cap.console.profile('render')).not.toThrow();
      expect(() => cap.console.profileEnd('render')).not.toThrow();
      expect(cap.console.write('raw-', 'line\n')).toBe(9);
      const splitHead = new Uint8Array([0xf0, 0x9f]);
      expect(cap.console.write(splitHead)).toBe(2);
      splitHead.fill(0); // Mutating caller buffer after write must not alter buffered diagnostics.
      expect(cap.console.write(new Uint8Array([0x98, 0x80]))).toBe(2);
      expect(() => cap.console.write()).toThrow(TypeError);
      expect(() => cap.console.write('ok', 123)).toThrow(TypeError);
      hostDiag = cap.finish();

      const fmtCap = createDiagnosticCapture(spoolDir);
      fmtCap.console.log({ a: 1, b: 'x' });
      fmtCap.console.assert(false, 'bad %s', 'v');
      fmtCap.console.count('k');
      fmtCap.console.countReset('k');
      fmtCap.console.count('k');
      fmtCap.console.table([{ a: 1 }]);
      fmtCap.console.group('G');
      fmtCap.console.dir({ a: { b: { c: 1 } } }, { depth: 0 });
      fmtCap.console.groupEnd();
      fmtCap.console.log('%d %i %f %d %s', Infinity, -Infinity, Infinity, Symbol('s'), 1n);
      expect(() => fmtCap.console.log('%d', 1n)).toThrow(TypeError);
      expect(() => fmtCap.console.log('%i', 1n)).toThrow(TypeError);
      expect(() => fmtCap.console.log('%f', 1n)).toThrow(TypeError);
      expect(() => fmtCap.console.log('%d', { valueOf: () => 5n })).toThrow(TypeError);
      expect(() => fmtCap.console.log('%d', { valueOf: () => Symbol('x') })).toThrow(TypeError);
      expect(() => fmtCap.console.log('%s', Symbol('s'))).toThrow(TypeError);
      expect(() => fmtCap.console.count(Symbol('k'))).toThrow(TypeError);
      expect(() => fmtCap.console.time(Symbol('t'))).toThrow(TypeError);
      fmtDiag = fmtCap.finish();
      await new Promise(r => setImmediate(r));
    } finally { process.off('warning', onWarning); }
    expect(warnings).toEqual([]);
    const frozen = Object.freeze(Object.assign(new TypeError('frozen fail'), { diagnostics: { spoolPath: victim } }));
    const wrapped = attachDiagnostics(frozen, hostDiag);
    expect(wrapped).toBeInstanceOf(TypeError);
    expect(wrapped.message).toBe('frozen fail');
    expect(errorDiagnostics(wrapped)).toBe(hostDiag);
    expect(errorDiagnostics(wrapped).spoolPath).toBeNull();
    expect(hostDiag.entries.every(([s, b]) => s === 'stdout' && b instanceof Uint8Array)).toBe(true);
    expect(Buffer.concat(hostDiag.entries.map(([, b]) => b)).toString('utf8')).toBe('host-line\nraw-line\n😀ok');
    const fmtStdout = Buffer.concat(fmtDiag.entries.filter(([s]) => s === 'stdout').map(([, b]) => b)).toString('utf8');
    const fmtStderr = Buffer.concat(fmtDiag.entries.filter(([s]) => s === 'stderr').map(([, b]) => b)).toString('utf8');
    expect(fmtStdout).toContain('{\n  a: 1,\n  b: "x",\n}\n');
    expect(fmtStdout).toContain('k: 1\nk: 1\n');
    expect(fmtStdout).toContain('┌───┬───┐');
    expect(fmtStdout).toContain('G\n  {\n    a: [Object ...],\n  }\n');
    expect(fmtStdout).toContain('NaN NaN Infinity NaN 1\n');
    expect(fmtStderr).toBe('bad v\n');

    // 3. Spooled diagnostics use private permissions (0700 dir, 0600 file), preserve split UTF-8
    // across the inline-to-spool boundary, and refuse tampered paths or mismatched dirs.
    const bigCap = createDiagnosticCapture(spoolDir);
    expect(bigCap.console.write(new Uint8Array([0xf0, 0x9f]))).toBe(2);
    expect(bigCap.console.write(new Uint8Array([0x98, 0x80]), 'Z'.repeat(70 * 1024))).toBe(2 + 70 * 1024);
    const spooled = bigCap.finish();
    expect(spooled.spoolPath).toBeTruthy();
    if (process.platform !== 'win32') {
      expect(statSync(spoolDir).mode & 0o777).toBe(0o700);
      expect(statSync(spooled.spoolPath).mode & 0o777).toBe(0o600);
    }
    await expect(flushDiagnostics(spooled, otherDir)).rejects.toThrow('mismatch');
    const origPath = spooled.spoolPath;
    spooled.spoolPath = victim;
    await expect(flushDiagnostics(spooled, spoolDir)).rejects.toThrow('outside build spool directory');
    expect(existsSync(victim)).toBe(true);
    expect(readFileSync(victim, 'utf8')).toBe('do-not-read-or-delete');
    // Verify flushing the real spool file reproduces the split UTF-8 emoji verbatim without corruption.
    spooled.spoolPath = origPath;
    const written = [];
    const outSpy = spyOn(process.stdout, 'write').mockImplementation((chunk, cb) => {
      written.push(Buffer.from(chunk));
      if (typeof cb === 'function') cb();
      return true;
    });
    try {
      await flushDiagnostics(spooled, spoolDir);
    } finally { outSpy.mockRestore(); }
    const flushedText = Buffer.concat(written).toString('utf8');
    expect(flushedText.startsWith('😀ZZZZ')).toBe(true);
    expect(flushedText.length).toBe('😀'.length + 70 * 1024);
    expect(existsSync(origPath)).toBe(false);

    // 4. Spool `openSync` failure keeps earlier inline diagnostics intact and avoids `ENOENT` in `flushDiagnostics`.
    if (process.platform !== 'win32' && process.getuid?.() !== 0) {
      mkdirSync(unwritableDir, { recursive: true, mode: 0o700 });
      chmodSync(unwritableDir, 0o500);
      const sink = createDiagnosticSink(unwritableDir);
      sink.append('stdout', 'before-open-fail\n');
      let openErr = null;
      try { sink.append('stdout', 'X'.repeat(70 * 1024)); } catch (error) { openErr = error; }
      expect(openErr?.code).toBe('EACCES');
      const preserved = sink.finish();
      expect(preserved?.spoolPath).toBeNull();
      const flushedInline = [];
      const inlineSpy = spyOn(process.stdout, 'write').mockImplementation((chunk, cb) => {
        flushedInline.push(Buffer.from(chunk));
        if (typeof cb === 'function') cb();
        return true;
      });
      try { await flushDiagnostics(preserved, unwritableDir); }
      finally { inlineSpy.mockRestore(); }
      expect(Buffer.concat(flushedInline).toString('utf8')).toBe('before-open-fail\n');

      // `createDiagnosticCapture` never throws host sink errors into app console calls, instead
      // reporting them out-of-band via `onError` and `.error()` while preserving earlier records.
      let reportedErr = null;
      const cap = createDiagnosticCapture(unwritableDir, err => { reportedErr = err; });
      cap.console.log('before-capture-fail');
      expect(() => cap.console.log('X'.repeat(70 * 1024))).not.toThrow();
      expect(reportedErr?.code).toBe('EACCES');
      expect(cap.error()).toBe(reportedErr);
      const capDiag = cap.finish();
      expect(capDiag?.spoolPath).toBeNull();
      expect(Buffer.concat(capDiag.entries.map(([, b]) => b)).toString('utf8')).toBe('before-capture-fail\n');
    }

    // 5. Partial subsequent spool write (`EFBIG` via `RLIMIT_FSIZE`) rolls back via `ftruncateSync`
    // so `flushDiagnostics` flushes committed records without `truncated diagnostic spool payload`.
    if (process.platform === 'linux') {
      const probe = Bun.spawnSync(['bash', '-c', `ulimit -f 70 && ${JSON.stringify(process.execPath)} -e '
        import { mkdtempSync, rmSync } from "node:fs";
        import { tmpdir } from "node:os";
        import { resolve } from "node:path";
        import { createDiagnosticSink, flushDiagnostics } from "./host/web-js/render-build.mjs";
        const dir = mkdtempSync(resolve(tmpdir(), "exact-fsize-"));
        try {
          const sink = createDiagnosticSink(dir);
          sink.append("stdout", "A".repeat(1024));
          sink.append("stdout", "B".repeat(65 * 1024));
          let code = null;
          try { sink.append("stdout", "C".repeat(10 * 1024)); } catch (e) { code = e.code; }
          const diag = sink.finish();
          const chunks = [];
          const orig = process.stdout.write;
          process.stdout.write = (c, cb) => { chunks.push(Buffer.from(c)); if (typeof cb === "function") cb(); return true; };
          try { await flushDiagnostics(diag, dir); } finally { process.stdout.write = orig; }
          const text = Buffer.concat(chunks).toString("utf8");
          console.log(JSON.stringify({ code, ok: text === "A".repeat(1024) + "B".repeat(65 * 1024) }));
        } finally { rmSync(dir, { recursive: true, force: true }); }
      '`], { cwd: root });
      expect(probe.exitCode, probe.stderr.toString()).toBe(0);
      expect(JSON.parse(probe.stdout.toString().trim())).toEqual({ code: 'EFBIG', ok: true });
    }
  } finally {
    if (existsSync(unwritableDir)) { try { chmodSync(unwritableDir, 0o700); } catch {} }
    rmSync(victim, { force: true });
    rmSync(spoolDir, { recursive: true, force: true });
    rmSync(otherDir, { recursive: true, force: true });
    rmSync(unwritableDir, { recursive: true, force: true });
  }
});

test('render=build prerenders pages concurrently with deterministic order, refusals, spooled fatal diagnostics, and spool isolation', async () => {
  const { BUILD_CONCURRENCY, renderBuildPages, renderer } = await import('./render.mjs');
  let active = 0, peakActive = 0, barrierTarget = 1, barrierOpened = false, barrier = Promise.withResolvers();
  let mode = 'normal', holdBad2ForBad3 = false, arrivals = new Map(), waitArrival = null;
  const resetBarrier = target => {
    active = 0; peakActive = 0; barrierTarget = target; barrierOpened = false; barrier = Promise.withResolvers();
  };
  const resetArrivals = () => {
    arrivals = new Map();
    waitArrival = id => {
      if (!arrivals.has(id)) arrivals.set(id, Promise.withResolvers());
      return arrivals.get(id).promise;
    };
  };
  const noteArrival = id => {
    if (!arrivals.has(id)) arrivals.set(id, Promise.withResolvers());
    arrivals.get(id).resolve();
  };
  const boundedWait = (promise, ms = 10000) => {
    let timer;
    return Promise.race([promise, new Promise(resolve => { timer = setTimeout(resolve, ms); })]).finally(() => clearTimeout(timer));
  };
  const api = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const id = new URL(request.url).pathname.slice(1);
      active++;
      if (active > peakActive) peakActive = active;
      noteArrival(id);
      try {
        if (mode === 'normal') {
          if (id === 'crash-1') {
            await new Promise(resolve => {
              if (request.signal.aborted) { resolve(); return; }
              const timer = setTimeout(resolve, 10000);
              request.signal.addEventListener('abort', () => { clearTimeout(timer); resolve(); }, { once: true });
            });
            return new Response('never', { headers: { 'cache-control': 'no-store' } });
          }
          if (!barrierOpened) {
            if (active >= barrierTarget) { barrierOpened = true; barrier.resolve(); }
            else await boundedWait(barrier.promise);
          }
          return new Response(`body-${id}`, { headers: { 'cache-control': 'no-store' } });
        }
        if (mode === 'refusal') {
          if (BUILD_CONCURRENCY >= 2 && id === '1') await boundedWait(waitArrival('2'));
          return new Response(`body-${id}`, { headers: { 'cache-control': 'no-store' } });
        }
        // fatal mode: hold `bad-3` open while `bad-2` fails with > 64 KiB spooled diagnostics so
        // `bad-3` is actively cancelled when `bad-2` fails (and must not delete `bad-2`'s spool).
        if (holdBad2ForBad3 && id === 'bad-2') await boundedWait(waitArrival('bad-3'));
        if (holdBad2ForBad3 && id === 'bad-3') {
          await new Promise(resolve => {
            if (request.signal.aborted) { resolve(); return; }
            const timer = setTimeout(resolve, 10000);
            request.signal.addEventListener('abort', () => { clearTimeout(timer); resolve(); }, { once: true });
          });
        }
        return new Response(id.startsWith('bad-') ? `nul-\0-${id}` : `body-${id}`, { headers: { 'cache-control': 'no-store' } });
      } finally { active--; }
    },
  });
  const runRenderBuild = async dist => {
    const proc = Bun.spawn([process.execPath, 'host/web-js/render.mjs', dist, '--build'], {
      cwd: root, env: { ...process.env, TZ: 'UTC', NO_COLOR: '1', FORCE_COLOR: '0' }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
    return { status, stdout, stderr };
  };
  try {
    // 1. Concurrent overlap up to `BUILD_CONCURRENCY`, deterministic stdout & sitemap order, and byte-for-byte parity.
    const ids = Array.from({ length: 10 }, (_, i) => String(i + 1));
    resetBarrier(Math.min(2, BUILD_CONCURRENCY));
    resetArrivals();
    await builtPages(`routes nav
  home "/" render=build
    item "/item/:id" render=build pages=itemPages()
  notfound render=build

component App
  resource note = note(top(nav).name == "item" ? top(nav).params.id : top(nav).name) as shape string else empty()
  view
    main
      head title=note
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ${JSON.stringify(ids)};
  const res = await fetch('${api.url.origin}/' + args[0]);
  const cloned = res.clone();
  const clonedAgain = cloned.clone();
  return (await res.text()) + '|' + cloned.url + '|' + clonedAgain.url;
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      resetBarrier(Math.min(2, BUILD_CONCURRENCY));
      resetArrivals();
      const run = await runRenderBuild(dist);
      expect(run.status, run.stdout + run.stderr).toBe(0);
      expect(peakActive).toBeGreaterThanOrEqual(Math.min(2, BUILD_CONCURRENCY));
      expect(peakActive).toBeLessThanOrEqual(BUILD_CONCURRENCY);
      const loggedLocations = run.stdout.trim().split('\n').map(line => line.split(' → ')[0]);
      expect(loggedLocations).toEqual(['/', ...ids.map(id => `/item/${id}`), '/404.html']);
      const serial = renderer(dist, { buildOrigin: 'https://pages.invalid' });
      serial.ahead = false;
      const expectedFiles = [
        ['/', 'index.html', `body-home|${api.url.origin}/home|${api.url.origin}/home`, 200],
        ...ids.map(id => [`/item/${id}`, `item/${id}/index.html`, `body-${id}|${api.url.origin}/${id}|${api.url.origin}/${id}`, 200]),
        ['/404.html', '404.html', `body-notfound|${api.url.origin}/notfound|${api.url.origin}/notfound`, 404],
      ];
      for (const [loc, file, text, expectedStatus] of expectedFiles) {
        const builtHtml = readFileSync(resolve(dist, file), 'utf8');
        const serialPage = await serial(loc);
        expect(serialPage.status).toBe(expectedStatus);
        expect(builtHtml).toBe(serialPage.html);
        expect(noteOf(builtHtml)).toBe(text);
      }
      const sitemap = readFileSync(resolve(dist, 'sitemap.xml'), 'utf8');
      const sitemapLocs = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map(m => m[1]);
      expect(sitemapLocs).toEqual(['https://pages.invalid/', ...ids.map(id => `https://pages.invalid/item/${id}`)]);

      // Explicit pool concurrency of 2 overlaps two workers even on a single-CPU host and preserves clone URLs.
      resetBarrier(2);
      resetArrivals();
      const poolOrder = [];
      await renderBuildPages(dist, [{ location: '/item/1' }, { location: '/item/2' }, { location: '/item/3' }], {
        buildOrigin: 'https://pages.invalid',
        concurrency: 2,
        onResult: (page, entry) => poolOrder.push([entry.location, noteOf(page.html)]),
      });
      expect(peakActive).toBe(2);
      expect(poolOrder).toEqual([
        ['/item/1', `body-1|${api.url.origin}/1|${api.url.origin}/1`],
        ['/item/2', `body-2|${api.url.origin}/2|${api.url.origin}/2`],
        ['/item/3', `body-3|${api.url.origin}/3|${api.url.origin}/3`],
      ]);
    });

    // 2. Out-of-order completion still reports refusals in index order, writes valid pages, and omits refused/notfound pages.
    mode = 'refusal';
    resetArrivals();
    await builtPages(`routes nav
  home "/" render=build
    item "/item/:id" render=build pages=itemPages()
  notfound render=build

component App
  resource note = note(top(nav).name == "item" ? top(nav).params.id : top(nav).name) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ['1', '2', '3'];
  const id = args[0];
  const text = await (await fetch('${api.url.origin}/' + id)).text();
  if (id === '1' || id === '3' || id === 'notfound') crypto.getRandomValues(new Uint8Array(1));
  return text;
}
`, ({ status, output, dist }) => {
      expect(status, output).toBe(1);
      const refusedLocations = output.split('\n').filter(line => line.includes('drew randomness')).map(line => line.split(':')[0]);
      expect(refusedLocations).toEqual(['/item/1', '/item/3', '/404.html']);
      expect(readFileSync(resolve(dist, 'index.html'), 'utf8')).toContain('body-home');
      expect(readFileSync(resolve(dist, 'item/2/index.html'), 'utf8')).toContain('body-2');
      expect([existsSync(resolve(dist, 'item/1/index.html')), existsSync(resolve(dist, 'item/3/index.html')), existsSync(resolve(dist, '404.html'))])
        .toEqual([false, false, false]);
    });

    // 3. Fatal throw with > 64 KiB spooled diagnostics while a sibling logs > 64 KiB and awaits a
    // response preserves the failing page's spool, closes the cancelled sibling's spool fd without
    // leaking it, and cleans up earlier workers if pool startup throws.
    mode = 'fatal';
    holdBad2ForBad3 = BUILD_CONCURRENCY >= 2;
    resetArrivals();
    const fatalBlob = 'F'.repeat(70 * 1024);
    await builtPages(`routes nav
  home "/" render=build
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).name == "item" ? top(nav).params.id : top(nav).name) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ['ok-0', 'ok-1', 'bad-2', 'bad-3', 'ok-4'];
  if (args[0] === 'bad-3') {
    console.countReset('missing');
    console.timeEnd('missing');
    console.timeLog('missing');
    console.log('sib-spool:' + 'S'.repeat(70 * 1024));
  }
  const res = await fetch('${api.url.origin}/' + args[0]);
  if (args[0] === 'bad-2') console.log('spool-start:' + 'F'.repeat(70 * 1024) + ':spool-end');
  console.error('diag-' + args[0]);
  return res.text();
}
`, async ({ status, stdout, stderr, output, dist }) => {
      expect(status, output).not.toBe(0);
      expect(output).toContain('NUL character');
      expect(output).toContain('dom.js:');
      expect(stdout).toContain(`spool-start:${fatalBlob}:spool-end`);
      expect(stdout).not.toContain('sib-spool:');
      expect(output).not.toContain("Count for 'missing'");
      expect(output).not.toContain("No such label 'missing'");
      expect(stderr).not.toContain('Warning:');
      expect(stderr).toContain('diag-ok-0');
      expect(stderr).toContain('diag-ok-1');
      expect(stderr).toContain('diag-bad-2');
      expect(stderr).not.toContain('diag-bad-3');
      expect(stdout.indexOf('/item/ok-1 →')).toBeLessThan(stdout.indexOf('spool-start:'));
      expect(stderr.indexOf('diag-ok-0')).toBeLessThan(stderr.indexOf('diag-ok-1'));
      expect(stderr.indexOf('diag-ok-1')).toBeLessThan(stderr.indexOf('diag-bad-2'));
      expect(readFileSync(resolve(dist, 'index.html'), 'utf8')).toContain('body-home');
      expect(readFileSync(resolve(dist, 'item/ok-0/index.html'), 'utf8')).toContain('body-ok-0');
      expect(readFileSync(resolve(dist, 'item/ok-1/index.html'), 'utf8')).toContain('body-ok-1');
      expect([existsSync(resolve(dist, 'item/bad-2/index.html')), existsSync(resolve(dist, 'item/bad-3/index.html')), existsSync(resolve(dist, 'item/ok-4/index.html'))])
        .toEqual([false, false, false]);
      // Verify pooled fatal error preserves Error type/stack and leaves zero open spool fds from the cancelled sibling.
      const fatalErrors = [];
      for (const concurrency of [1, 2]) {
        holdBad2ForBad3 = concurrency >= 2;
        resetArrivals();
        const spoolTag = `.fatal-spool-${concurrency}-${Date.now()}`;
        const spoolDir = resolve(dist, spoolTag);
        let caught = null;
        try {
          await renderBuildPages(dist, [{ location: '/item/bad-2' }, { location: '/item/bad-3' }], {
            buildOrigin: 'https://pages.invalid', concurrency, diagnosticSpoolDir: spoolDir, onResult: () => {},
          });
        } catch (error) { caught = error; }
        finally { rmSync(spoolDir, { recursive: true, force: true }); }
        expect(caught).toBeInstanceOf(Error);
        expect(caught.name).toBe('Error');
        expect(caught.message).toContain('NUL character');
        expect(caught.stack).toContain('dom.js:');
        expect(listSpoolFds(spoolTag)).toEqual([]);
        fatalErrors.push(caught.name);
      }
      expect(fatalErrors).toEqual(['Error', 'Error']);

      // Verify a startup failure on the second worker closes the first worker before rejecting.
      const OrigWorker = globalThis.Worker;
      let workerCount = 0, firstClosed = false, readyAfterReject = false;
      globalThis.Worker = class FailSecondWorker extends OrigWorker {
        constructor(url, opts) {
          if (++workerCount === 2) throw new Error('second-worker-ctor-failed');
          super(url, opts);
          this.addEventListener('close', () => { firstClosed = true; });
          this.addEventListener('message', ({ data }) => { if (data?.type === 'ready') readyAfterReject = true; });
        }
      };
      let startupErr = null;
      try {
        await renderBuildPages(dist, [{ location: '/item/ok-0' }, { location: '/item/ok-1' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, onResult: () => {},
        });
      } catch (error) { startupErr = error; }
      finally { globalThis.Worker = OrigWorker; }
      expect(startupErr?.message).toBe('second-worker-ctor-failed');
      expect(firstClosed).toBe(true);
      await new Promise(r => setImmediate(r));
      expect(readyAfterReject).toBe(false);
    });

    // 3b. Fatal uncaught worker error (unhandled primitive rejection on a host promise) flushes
    // earlier diagnostics from the failing page in strict page index order.
    mode = 'normal';
    resetBarrier(1);
    resetArrivals();
    await builtPages(`routes nav
  home "/" render=build
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).name == "item" ? top(nav).params.id : top(nav).name) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = 'net.fetch ${api.url.origin}';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ['ok-0', 'crash-1', 'after-2'];
  if (args[0] === 'crash-1') {
    console.log('crash-marker-before-unhandled');
    new Request('${api.url.origin}/crash-1', { method: 'POST', body: 'hi' }).text().then(() => { throw 'x'; });
    return (await fetch('${api.url.origin}/crash-1')).text();
  }
  return (await fetch('${api.url.origin}/' + args[0])).text();
}
`, async ({ status, stdout, output, dist }) => {
      expect(status, output).not.toBe(0);
      expect(stdout).toContain('/item/ok-0 →');
      expect(stdout).toContain('crash-marker-before-unhandled');
      expect(stdout.indexOf('/item/ok-0 →')).toBeLessThan(stdout.indexOf('crash-marker-before-unhandled'));
      expect(output).toContain('x');
      expect(existsSync(resolve(dist, 'item/ok-0/index.html'))).toBe(true);
      if (BUILD_CONCURRENCY >= 2) {
        expect(output).toContain('build render worker failed: x');
        expect([existsSync(resolve(dist, 'item/crash-1/index.html')), existsSync(resolve(dist, 'item/after-2/index.html'))])
          .toEqual([false, false]);
      }
      // Also verify directly through `renderBuildPages(..., { concurrency: 2 })` regardless of host CPU count.
      const { errorDiagnostics } = await import('./render.mjs');
      let caught = null;
      const committed = [];
      try {
        await renderBuildPages(dist, [{ location: '/item/ok-0' }, { location: '/item/crash-1' }, { location: '/item/after-2' }], {
          buildOrigin: 'https://pages.invalid', concurrency: 2, onResult: (_p, e) => committed.push(e.location),
        });
      } catch (error) { caught = error; }
      expect(committed).toEqual(['/item/ok-0']);
      expect(caught?.message).toContain('build render worker failed: x');
      const diag = errorDiagnostics(caught);
      expect(diag).not.toBeNull();
      expect(Buffer.concat(diag.entries.map(([, b]) => b)).toString('utf8')).toContain('crash-marker-before-unhandled');
    });

    // 4. Page initialization throwing a typed error with a spoofed `.diagnostics.spoolPath` preserves
    // the error type and stack while never opening or deleting external files.
    const victim = resolve(tmpdir(), `exact-init-victim-${process.pid}-${Date.now()}.txt`);
    writeFileSync(victim, 'SECRET-OUTSIDE-FILE');
    try {
      await builtPages(`routes nav
  home "/" render=build
    other "/other" render=build

component App
  resource note = note("x") as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = '';
throw Object.assign(new RangeError('spoofed init failure'), { diagnostics: { spoolPath: ${JSON.stringify(victim)} } });
export async function answer(): Promise<any> { return 'never'; }
`, async ({ status, output, dist }) => {
        expect(status, output).not.toBe(0);
        expect(output).toContain('RangeError: spoofed init failure');
        expect(output).toContain('server.js:');
        expect(output).not.toContain('SECRET-OUTSIDE-FILE');
        expect(existsSync(victim)).toBe(true);
        expect(readFileSync(victim, 'utf8')).toBe('SECRET-OUTSIDE-FILE');
        // Verify both serial (`concurrency: 1`) and pooled (`concurrency: 2`) reject with RangeError + server.js stack without touching `victim`.
        for (const concurrency of [1, 2]) {
          let caught = null;
          try {
            await renderBuildPages(dist, [{ location: '/' }, { location: '/other' }], {
              buildOrigin: 'https://pages.invalid', concurrency, onResult: () => {},
            });
          } catch (error) { caught = error; }
          expect(types.isNativeError(caught)).toBe(true);
          if (concurrency === 2) expect(caught).toBeInstanceOf(RangeError);
          expect(caught.name).toBe('RangeError');
          expect(caught.message).toContain('spoofed init failure');
          expect(caught.stack).toContain('server.js:');
          expect(existsSync(victim)).toBe(true);
          expect(readFileSync(victim, 'utf8')).toBe('SECRET-OUTSIDE-FILE');
        }
      });
    } finally { rmSync(victim, { force: true }); }

    // 5. Diagnostic spool failures reject both serial (`concurrency: 1`, including 1-page CLI builds)
    // and pooled builds instead of leaking into app code as resource failures, and `console.log('%d', 1n)`
    // throws `TypeError` identically across request-time, serial, and pooled renders.
    await builtPages(`routes nav
  home "/" render=build
    item "/item/:id" render=build pages=itemPages()

component App
  resource note = note(top(nav).name == "item" ? top(nav).params.id : top(nav).name) as shape string else empty()
  view
    main
      text note testId="note"
`, `export const grants = '';
export async function answer(name: string, args: any[]): Promise<any> {
  if (name === 'itemPages') return ['bigint'];
  if (args[0] === 'bigint') {
    try { console.log('%d', 1n); return 'continued'; }
    catch (e: any) { return 'threw:' + e.name; }
  }
  console.log('before-spool-fail');
  try { console.log('X'.repeat(70 * 1024)); }
  catch (e: any) { return 'caught:' + (e?.code ?? e?.name); }
  return 'value';
}
`, async ({ status, output, dist }) => {
      expect(status, output).toBe(0);
      // Verify `console.log('%d', 1n)` control flow matches pinned Bun across request, serial, and pooled renders.
      const reqRender = renderer(dist, { buildOrigin: 'https://pages.invalid' });
      reqRender.ahead = false;
      const reqBigInt = await reqRender('/item/bigint');
      expect([reqBigInt.status, reqBigInt.failed, noteOf(reqBigInt.html)]).toEqual([200, [], 'threw:TypeError']);
      for (const concurrency of [1, 2]) {
        const out = [];
        await renderBuildPages(dist, [{ location: '/item/bigint' }, { location: '/item/bigint' }], {
          buildOrigin: 'https://pages.invalid', concurrency,
          onResult: p => out.push([p.status, p.failed, noteOf(p.html)]),
        });
        expect(out).toEqual([[200, [], 'threw:TypeError'], [200, [], 'threw:TypeError']]);
      }

      if (process.platform !== 'win32' && process.getuid?.() !== 0) {
        const { errorDiagnostics } = await import('./render.mjs');
        const unwritableDir = resolve(dist, '.unwritable-spool');
        mkdirSync(unwritableDir, { recursive: true, mode: 0o700 });
        chmodSync(unwritableDir, 0o500);
        try {
          for (const concurrency of [1, 2]) {
            const committed = [];
            let caught = null;
            try {
              await renderBuildPages(dist, [{ location: '/' }, { location: '/item/bigint' }], {
                buildOrigin: 'https://pages.invalid', concurrency, diagnosticSpoolDir: unwritableDir,
                onResult: (_p, e) => committed.push(e.location),
              });
            } catch (error) { caught = error; }
            expect(committed).toEqual([]);
            expect(caught?.code).toBe('EACCES');
            const diag = errorDiagnostics(caught);
            expect(diag?.spoolPath).toBeNull();
            expect(Buffer.concat(diag.entries.map(([, b]) => b)).toString('utf8')).toBe('before-spool-fail\n');
          }
          // Single-page CLI `--build` (serial `limit === 1` path) with unwritable TMPDIR also fails
          // cleanly without writing a broken `index.html`.
          rmSync(resolve(dist, 'index.html'), { force: true });
          writeFileSync(resolve(dist, '.gen/pages.json'), JSON.stringify([{ location: '/', notfound: false }]));
          const cli = Bun.spawn([process.execPath, 'host/web-js/render.mjs', dist, '--build'], {
            cwd: root, env: { ...process.env, TMPDIR: unwritableDir, NO_COLOR: '1', FORCE_COLOR: '0' },
            stdout: 'pipe', stderr: 'pipe',
          });
          const [cliStatus, cliOut, cliErr] = await Promise.all([
            cli.exited, new Response(cli.stdout).text(), new Response(cli.stderr).text(),
          ]);
          expect(cliStatus).not.toBe(0);
          expect(cliOut).toContain('before-spool-fail');
          expect(cliErr).toContain('EACCES');
          expect(existsSync(resolve(dist, 'index.html'))).toBe(false);
        } finally {
          chmodSync(unwritableDir, 0o700);
          rmSync(unwritableDir, { recursive: true, force: true });
        }
      }
    });
  } finally { api.stop(true); }
}, 120000);
