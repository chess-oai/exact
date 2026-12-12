// A driven JS-target boot of a faulted render's checkpoint (LLP 1103 §7): which fault rows it restores, at which
// arguments, and what each shows while its source is not ready (host/web-js/page-checkpoint.js, each.js,
// resources.js), as the runner's `seed_checkpoint` does (runner/src/runner/checkpoint.rs).
import { expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { stageRuntime } from './tests/stand-ins.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const REAL = ['rt.js', 'clock.js', 'resources.js', 'request-send.js', 'each.js', 'page-checkpoint.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'strings.js', 'held.js', 'font-family.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js', 'shape.js', 'persist.js', 'store.js'];
const failed = args => [args, 'error', 'source failed (driver fault)', '', false];

/** Boot the runtime under a driven page whose checkpoint is `page`, with the browser's fault table `launch`; `run`
 * takes the runtime and the faults module. */
async function driven(page, launch, run) {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fault-rows-'));
  stageRuntime(dir, REAL);
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  writeFileSync(resolve(dir, 'faults.js'), hostFixtureFile(resolve(ROOT, 'host/web/faults.js')));
  const prev = [globalThis.document, globalThis.location, globalThis.__exactFaults];
  try {
    globalThis.location = new URL('http://localhost/?agent=1&failFetch=1');
    const rootEl = { firstChild: null, textContent: '', dataset: {}, getElementsByTagName: () => [], addEventListener() {}, querySelectorAll: () => [] };
    globalThis.document = {
      activeElement: null,
      getElementById: id => id === 'exact-root' ? rootEl : null,
      querySelector: sel => sel.includes('vnd.exact.checkpoint') ? { dataset: {}, textContent: typeof page === 'string' ? page : JSON.stringify(page) } : null,
      querySelectorAll: () => [],
    };
    const faults = await import(pathToFileURL(resolve(dir, 'faults.js')).href);
    globalThis.__exactFaults = { entries: faults.parseFaults(launch), log: null, pending: [], parked: [], fetches: [] };
    const rt = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
    await import(pathToFileURL(resolve(dir, 'page-checkpoint.js')).href);
    await run(rt, faults);
  } finally {
    [globalThis.document, globalThis.location, globalThis.__exactFaults] = prev;
    rmSync(dir, { recursive: true, force: true });
  }
}

test('a fault row shows as rendered while its source is not ready, and is asked once it is', () => driven({
  location: '/', time: 0, logic: null, answers: [], urls: [], pending: ['mod'],
  faults: 'feed\t1\t0\t1\t1\t{"source":true}\t1\n',
  faultRows: [
    // A fixture's value whose refresh was outstanding.
    [['mod', 'modSrc', [], 'FIXTURE'], null, false, true, false, false, null, false, true],
    // Member `s:k` showing its answer at width 600, whose ask at 600 failed.
    [['rows', 'feed', [600], 'LIVE'], 's:k', false, false, false, false, failed([600]), false, false],
    // A build-time answer standing in at width 900, whose ask there failed: it answers no arguments.
    [['bake', 'feed', [], 'BAKE600'], null, false, false, false, false, failed([900]), false, false],
    // The same for `feed("a") with width`: current, as only its context differs, at this session's arguments.
    [['here', 'feed', ['a', 900], 'BAKE600'], null, false, false, false, false, failed(['a', 900]), false, false],
    [['there', 'feed', ['a', 900], 'BAKE600'], null, false, false, false, false, failed(['a', 900]), false, false],
  ],
}, '', ({ sig, mount, res, resEach, data }) => {
  const asks = [], callbacks = [];
  let ready = false;
  data.answer = (source, args) => {
    if (!ready) return null;
    asks.push(`${source}(${args})`);
    return { v: `LIVE:${args}` };
  };
  data.ready = f => callbacks.push(f);
  const keys = sig(['k']);
  const mod = res('mod', 'modSrc', () => [], undefined, undefined, 's', () => '');
  const rows = resEach('rows', 'feed', () => keys(), x => x, () => [900], ['[', 's'], 's', () => '');
  const bake = res('bake', 'feed', () => [600], undefined, undefined, 's', () => '');
  const width = w => Object.assign(() => ['a', w], { context: 1 });
  const here = res('here', 'feed', width(900), undefined, undefined, 's', () => '');
  const there = res('there', 'feed', width(600), undefined, undefined, 's', () => '');
  mount(() => {
    expect([mod(), mod.p(), mod.c()]).toEqual(['FIXTURE', true, true]);
    // Its key's at another width, its standing value shows, pending, the failure at 600 no longer its.
    expect([rows(), rows.p(), rows.f()]).toEqual([['LIVE'], true, false]);
    // At the bake's own width, the stand-in is pending until its source answers, not current.
    expect([bake(), bake.p(), bake.c(), bake.f()]).toEqual(['BAKE600', true, false, false]);
    expect([here(), here.p(), here.c(), here.f()]).toEqual(['BAKE600', false, true, true]);
    expect([there(), there.p(), there.c(), there.f()]).toEqual(['BAKE600', true, true, false]);
  });
  ready = true;
  for (const f of callbacks.splice(0)) f();
  expect([mod(), mod.p(), mod.c()]).toEqual(['LIVE:', false, true]);
  expect([rows(), rows.p()]).toEqual([['LIVE:900'], false]);
  expect([bake(), bake.c()]).toEqual(['LIVE:600', true]);
  expect([here(), here.f(), there(), there.c()]).toEqual(['BAKE600', true, 'LIVE:a,600', true]);
  expect(asks.sort()).toEqual(['feed(600)', 'feed(900)', 'feed(a,600)', 'modSrc()']);
}));

test('a checkpoint with a row or value the runner would refuse is not read: nothing of it is restored or spent', async () => {
  const value = [['r', 'feed', [], 'FIXTURE'], null, false, false, false, false, null, false, true];
  const invalid = [
    // Neither its value nor a failure came from a source rule.
    [['r', 'feed', [], 'FIXTURE'], null, false, false, false, false, null, false, false],
    [['r', 'feed', [], 'FIXTURE'], null, true, false, false, false, null, false, true],
    [['r', 'feed', [], 'FIXTURE'], null, false, true, false, false, failed([]), false, false],
    [['r', 'feed', [], 'FIXTURE'], null, false, false, true, false, null, false, true],
    [['r', 'feed', [], 'FIXTURE'], null, false, false, false, false, [[], 'nope', 'm', '', false], false, false],
    [['r', 'feed', [], 'FIXTURE'], null, false, false, false, false, [[], 'offline', 'm', '', true], false, false],
    [['r', 'feed', [], 'FIXTURE'], 7, false, false, false, false, null, false, true],
    value.slice(0, 8),
    // A value `read_value` refuses.
    [['r', 'feed', [], { r: 17 }], null, false, false, false, false, null, false, true],
    [['r', 'feed', [{ n: '1' }], 'FIXTURE'], null, false, false, false, false, null, false, true],
  ];
  const pages = [
    ...invalid.map(row => ({ faultRows: [value, row] })),
    { faultRows: [value], answers: [['o', 'other', [], { s: 1, r: [] }]] },
    // Rows that are not a list.
    ...[null, {}, 123].map(faultRows => ({ faultRows })),
    // Malformed `answers` tuples and non-list `answers`.
    { answers: [['r', 'feed', [], 'wrong', 'extra']] },
    { answers: [[123, 'feed', [], 'wrong']] },
    { answers: [['r', 'feed', 'not-list', 'wrong']] },
    { answers: null },
    // Non-string `faults` (must not be coerced by `String(spec)`).
    { faults: ['feed\t1\t0\t1\t1\t{"source":true}\t1'] },
    // Malformed or out-of-range `memberKeys`, `open`, `readers`, `instances`.
    ...[123, null, {}, [[0, 's:gone']], [[0, 42]]].map(memberKeys => ({ memberKeys })),
    { answers: [['a', 'other', [], 'ok']], memberKeys: [[0, 42]] },
    { answers: [['a', 'other', [], 'ok']], memberKeys: [[0, 'k', 'extra']] },
    ...[123, null, [0], [-1]].map(open => ({ open })),
    ...[123, {}, [0]].map(readers => ({ readers })),
    ...[123, null, [[0, 'p']]].map(instances => ({ instances })),
    // Malformed top-level fields `pending`, `time`, `logic`, `urls`, `revalidate`, and unknown fields.
    ...[42, null, [1], 'x'].map(pending => ({ pending })),
    ...['0', null, true, []].map(time => ({ time })),
    ...[123, true, [], {}].map(logic => ({ logic })),
    ...[42, null, [[1]], ['http://x/']].map(urls => ({ urls })),
    ...[1, 'true', null].map(revalidate => ({ revalidate })),
    { unexpected: true },
    // Malformed checkpoint JSON text.
    '{broken',
  ];
  for (const page of pages) {
    const input = typeof page === 'string' ? page : {
      location: '/', time: 0, logic: null, answers: [], urls: [], pending: [],
      faults: 'feed\t2\t0\t2\t1\t{"source":true}\t2\n',
      ...page,
    };
    await driven(input, 'feed\t1\t1\t0\t1\t{"source":true}\t0', ({ mount, res, data }, { faultsJson }) => {
      let asks = 0;
      data.answer = () => (asks++, { v: 'LIVE' });
      const r = res('r', 'feed', () => [], undefined, undefined, 's', () => '');
      // The rule the render spent is still this page's to spend: the ask fails.
      mount(() => expect([r(), r.f(), asks]).toEqual(['', true, 0]));
      expect(faultsJson()[0]).toMatchObject({ prefix: 'feed', times: 1, left: 0, hits: 1 });
    });
  }
});

test('a driven JS-target boot takes the render\'s remaining source rules and settled rows before it asks', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-cp-faults-js-'));
  stageRuntime(dir, REAL);
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  writeFileSync(resolve(dir, 'faults.js'), hostFixtureFile(resolve(ROOT, 'host/web/faults.js')));
  const prevDoc = globalThis.document, prevLoc = globalThis.location, prevFaults = globalThis.__exactFaults;
  // The render spent `fail source feed times 1` on `narrow` and on `stale`'s refresh (which shows its earlier answer),
  // answered `vp` (asleep since), `appAsleep` (application source asleep since), the instance's `owned` (asleep since,
  // at other arguments), `mod` (reopened wake in flight, slept=true) and `modLiveFail` (whose later live refresh
  // failed) from fixtures, failed member `s:k1` of `rows` and `n:1e-7` of `numRows` and answered `s:k2`, `n:2e-7` and
  // `n:1e+21`. A row a rule settled is a fault row only.
  const failedRow = (args, overrun = false) => [args, 'error', overrun ? 'turn over budget' : 'source failed (driver fault)', overrun ? 'overrun' : '', overrun];
  const page = JSON.stringify({
    location: '/', time: 0, logic: null,
    answers: [
      ['rows', 'feed', ['same'], 'OK'],
      ['numRows', 'feed', ['num'], 'OK'],
      ['numRows', 'feed', ['num'], 'OK'],
    ],
    urls: [[], [], []],
    pending: ['mod'],
    memberKeys: [[0, 's:k2'], [1, 'n:2e-7'], [2, 'n:1e+21']],
    faults: 'feed\t3\t0\t3\t1\t{"source":true}\t3\nexactViewport\t1\t0\t1\t1\t{"source":true,"answer":{"width":321}}\t0\nmodSrc\t1\t0\t1\t1\t{"source":true,"answer":"FIXTURE"}\t0\nmodFail\t1\t0\t1\t1\t{"source":true,"answer":"FIXTURE"}\t0\nprofile\t1\t0\t1\t1\t{"source":true,"answer":"FIXTURE"}\t0\noverrunSrc\t1\t0\t1\t1\t{"source":true,"answer":"FIXTURE"}\t0\n',
    faultRows: [
      [['narrow', 'feed', ['n'], ''], null, true, false, false, false, failedRow(['n']), false, false],
      [['rows', 'feed', ['same'], ''], 's:k1', true, false, false, false, failedRow(['same']), false, false],
      [['numRows', 'feed', ['num'], ''], 'n:1e-7', true, false, false, false, failedRow(['num']), false, false],
      [['pendingRows', 'feed', [''], 'FIXTURE'], 's:p1', false, ['v2'], false, false, null, false, true],
      [['stale', 'feed', ['x'], 'OLD'], null, false, false, false, false, failedRow(['x']), false, false],
      [['appAsleep', 'feed', ['sleep'], 'FIXTURE'], null, false, false, true, true, null, false, true],
      [['owned', 'feed', ['k', false], 'FIXTURE'], 'Child:0', false, false, true, true, null, false, true],
      [['trappedOwned', 'feed', ['ok'], 'FIXTURE'], 'TrapChild:0', false, false, true, true, null, false, true],
      [['vp', 'exactViewport', [], { r: [321] }], null, false, false, true, true, null, false, true],
      [['mod', 'modSrc', [], 'FIXTURE'], null, false, true, false, true, null, false, true],
      [['modLiveFail', 'modFail', [], 'FIXTURE'], null, false, false, false, false, [[], 'error', 'ext.modFail: NotAllowedError', 'NotAllowedError', false], false, true],
      [['storedProfile', 'profile', [], 'FIXTURE'], null, false, false, false, false, null, true, true],
      [['overrunRow', 'overrunSrc', [], 'FIXTURE'], null, false, false, false, false, failedRow([], true), false, true],
    ],
  });
  const prevStorage = globalThis.localStorage;
  try {
    const storeBacking = new Map([['exact:secret:token', '"secret"']]);
    globalThis.localStorage = {
      get length() { return storeBacking.size; },
      key: i => [...storeBacking.keys()][i] ?? null,
      getItem: k => storeBacking.get(k) ?? null,
      setItem: (k, v) => storeBacking.set(k, String(v)),
      removeItem: k => storeBacking.delete(k),
    };
    globalThis.location = new URL('http://localhost/?agent=1&failFetch=1');
    const rootEl = { firstChild: null, textContent: '', dataset: {}, getElementsByTagName: () => [], addEventListener() {}, querySelectorAll: () => [] };
    globalThis.document = {
      activeElement: null,
      getElementById: id => id === 'exact-root' ? rootEl : null,
      querySelector: sel => sel.includes('vnd.exact.checkpoint') ? { dataset: {}, textContent: page } : null,
      querySelectorAll: () => [],
    };
    const { parseFaults, faultsJson } = await import(pathToFileURL(resolve(dir, 'faults.js')).href);
    // The browser's own table still has the rule the render spent.
    globalThis.__exactFaults = {
      entries: parseFaults('feed\t3\t3\t0\t1\t{"source":true}\t0'),
      log: null, pending: [], parked: [], fetches: [],
    };
    const rtMod = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
    await import(pathToFileURL(resolve(dir, 'page-checkpoint.js')).href);
    const { sig, W, commit, mount, res, resEach, keptOwned, data, Store } = rtMod;
    let wideCalls = 0, sleepCalls = 0, modCalls = 0, modFailCalls = 0, vpCalls = 0, profileCalls = 0, pendingCalls = 0, resolveMod, resolvePending;
    data.answer = (source, args) => {
      if (source === 'feed' && args[0] === 'x') throw new Error('stale was asked again');
      if (source === 'feed' && args[0] === 'num') throw new Error('numRows was asked again');
      if (source === 'feed' && args[0] === 'v2') { pendingCalls++; return { promise: new Promise(r => { resolvePending = r; }) }; }
      if (source === 'feed' && args[0] === 'w') { wideCalls++; return { v: 'LIVE-WIDE' }; }
      if (source === 'feed' && args[0] === 'sleep') { sleepCalls++; return { v: 'LIVE-WAKE' }; }
      if (source === 'modSrc') { modCalls++; return { promise: new Promise(r => { resolveMod = r; }) }; }
      if (source === 'modFail') { modFailCalls++; throw new Error('permission denied'); }
      if (source === 'profile') { profileCalls++; return { v: 'LIVE-PROFILE' }; }
      throw new Error(`unexpected ask: ${source}(${JSON.stringify(args)})`);
    };
    data.reserved = { exactViewport: () => { vpCalls++; return [900]; } };
    const narrowOpen = sig(false), vpOpen = sig(false), keys = sig(['k1', 'k2']), numKeys = sig([1e-7, 2e-7, 1e21]), pendingKeys = sig(['p1']);
    const narrowArgs = Object.assign(() => ['n'], { gate: () => narrowOpen() });
    const wideArgs = Object.assign(() => ['w'], { gate: () => !narrowOpen() });
    const appAsleepArgs = Object.assign(() => ['sleep'], { gate: () => true });
    const vpArgs = Object.assign(() => [], { gate: () => vpOpen() });
    const narrow = res('narrow', 'feed', narrowArgs, undefined, undefined, 's', () => '');
    const wide = res('wide', 'feed', wideArgs, undefined, undefined, 's', () => '');
    const appAsleep = res('appAsleep', 'feed', appAsleepArgs, undefined, undefined, 's', () => '');
    const vp = res('vp', 'exactViewport', vpArgs, undefined, undefined, { width: 'n' }, () => [0]);
    const mod = res('mod', 'modSrc', () => [], undefined, undefined, 's', () => '');
    const modLiveFail = res('modLiveFail', 'modFail', () => [], undefined, undefined, 's', () => '');
    const storedProfile = res('storedProfile', 'profile', () => [], undefined, undefined, 's', () => '');
    const overrunRow = res('overrunRow', 'overrunSrc', () => [], undefined, undefined, 's', () => '');
    const stale = res('stale', 'feed', () => ['x'], undefined, undefined, 's', () => '');
    const rows = resEach('rows', 'feed', () => keys(), x => x, () => ['same'], ['[', 's'], 's', () => '');
    const numRows = resEach('numRows', 'feed', () => numKeys(), x => x, () => ['num'], ['[', 's'], 's', () => '');
    const pendingRows = resEach('pendingRows', 'feed', () => pendingKeys(), x => x, () => ['v2'], ['[', 's'], 's', () => '');
    mount(() => {
      // The wide layout's first ask answers: the render spent the rule. A closed gate shows no failure.
      expect([narrow(), narrow.f()]).toEqual(['', false]);
      expect([wide(), wide.f(), wideCalls]).toEqual(['LIVE-WIDE', false, 1]);
      expect(faultsJson().find(f => f.prefix === 'feed')).toMatchObject({ hits: 3, left: 0, failureHits: 3 });
      // A sleeping fixture-answered application row wakes when its gate is open on boot.
      expect([appAsleep(), appAsleep.c(), sleepCalls]).toEqual(['LIVE-WAKE', true, 1]);
      // The failed refresh's row shows the earlier answer, failed, and asks nothing.
      expect([stale(), stale.f(), stale.e()?.[1]]).toEqual(['OLD', true, 'source failed (driver fault)']);
      // Each member keeps its own outcome at equal arguments, including exponential numeric keys.
      expect([rows(), rows.f()]).toEqual([['', 'OK'], true]);
      expect([numRows(), numRows.f()]).toEqual([['', 'OK', 'OK'], true]);
      // A keyed row showing a fixture value while a new-argument ask is pending restores it and reissues the ask.
      expect([pendingRows(), pendingRows.p(), pendingRows.c(), pendingCalls]).toEqual([['FIXTURE'], true, false, 1]);
      const childArgs = Object.assign(() => ['same'], { gate: () => false });
      const child = res('rows', 'feed', childArgs, undefined, undefined, 's', () => '', false, keptOwned('rows', 'feed', childArgs, 's', 's:k1'));
      expect([child(), child.f()]).toEqual(['', false]);
      // A sleeping instance's row is its path's at the arguments its closed gate now reads, even if they trap.
      const ownedArgs = Object.assign(() => ['k', true], { gate: () => false });
      const owned = res('owned', 'feed', ownedArgs, undefined, undefined, 's', () => '', false, keptOwned('owned', 'feed', ownedArgs, 's', 'Child:0'));
      expect([owned(), owned.c()]).toEqual(['FIXTURE', false]);
      const trapArgs = Object.assign(() => { throw new Error('closed gate trap'); }, { gate: () => false });
      const trapOwned = res('trappedOwned', 'feed', trapArgs, undefined, undefined, 's', () => '', false, keptOwned('trappedOwned', 'feed', trapArgs, 's', 'TrapChild:0'));
      expect([trapOwned(), trapOwned.c()]).toEqual(['FIXTURE', false]);
      // The sleeping viewport shows the fixture's width and asks nothing; `mod` shows its fixture's value pending and
      // not current while its wake request is in flight; `modLiveFail` shows its live refresh's failure whole.
      expect([vp(), vp.c(), vpCalls]).toEqual([[321], false, 0]);
      expect([mod(), mod.p(), mod.c(), modCalls]).toEqual(['FIXTURE', true, false, 1]);
      expect([modLiveFail(), modLiveFail.e(), modFailCalls]).toEqual(['FIXTURE', ['NotAllowedError', 'ext.modFail: NotAllowedError', 'NotAllowedError'], 0]);
      // A top-level store-reading fixture row keeps its fixture value at boot even when the device store is non-empty.
      expect([storedProfile(), profileCalls]).toEqual(['FIXTURE', 0]);
      // An exhausted overrun failure keeps code="error" and reason="overrun".
      expect([overrunRow(), overrunRow.e()]).toEqual(['FIXTURE', ['error', 'turn over budget', 'overrun']]);
    });
    resolveMod('LIVE-MOD');
    resolvePending('LIVE-V2');
    await Promise.resolve();
    await Promise.resolve();
    expect([mod(), mod.p(), mod.c()]).toEqual(['LIVE-MOD', false, true]);
    expect([pendingRows(), pendingRows.p(), pendingRows.c()]).toEqual([['LIVE-V2'], false, true]);
    commit(() => W(vpOpen, true));
    expect([vp(), vp.c(), vpCalls]).toEqual([[900], true, 1]);
    // A subsequent store change still re-asks the store-reading fixture row.
    commit(() => Store.set('token', 'next'));
    expect([storedProfile(), profileCalls]).toEqual(['LIVE-PROFILE', 1]);
  } finally {
    globalThis.localStorage = prevStorage;
    globalThis.document = prevDoc;
    globalThis.location = prevLoc;
    globalThis.__exactFaults = prevFaults;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a non-driven JS-target boot preserves memberKeys when discarding fault rows', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-cp-nondriven-js-'));
  stageRuntime(dir, REAL);
  const { hostFixtureFile } = await import('./tests/glue-fixture.mjs');
  writeFileSync(resolve(dir, 'faults.js'), hostFixtureFile(resolve(ROOT, 'host/web/faults.js')));
  const prevDoc = globalThis.document, prevLoc = globalThis.location, prevFaults = globalThis.__exactFaults;
  const page = JSON.stringify({
    location: '/', time: 0, logic: null,
    answers: [['rows', 'feed', ['arg'], 'SECOND']],
    urls: [[]], pending: [],
    memberKeys: [[0, 's:k2']],
    faultRows: [[['rows', 'feed', ['arg'], 'FIXTURE'], 's:k1', false, false, false, false, null, false, true]],
  });
  try {
    globalThis.location = new URL('http://localhost/');
    const rootEl = { firstChild: null, textContent: '', dataset: {}, getElementsByTagName: () => [], addEventListener() {}, querySelectorAll: () => [] };
    globalThis.document = {
      activeElement: null,
      getElementById: id => id === 'exact-root' ? rootEl : null,
      querySelector: sel => sel.includes('vnd.exact.checkpoint') ? { dataset: {}, textContent: page } : null,
      querySelectorAll: () => [],
    };
    globalThis.__exactFaults = undefined;
    const rtMod = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
    await import(pathToFileURL(resolve(dir, 'page-checkpoint.js')).href);
    const { sig, mount, resEach, data } = rtMod;
    let calls = 0;
    data.answer = (source, args) => {
      if (source === 'feed' && args[0] === 'arg') { calls++; return { v: 'LIVE' }; }
      throw new Error(`unexpected ask: ${source}(${JSON.stringify(args)})`);
    };
    const keys = sig(['k1', 'k2']);
    const rows = resEach('rows', 'feed', () => keys(), x => x, () => ['arg'], ['[', 's'], 's', () => '');
    mount(() => {
      expect([rows(), calls]).toEqual([['LIVE', 'SECOND'], 1]);
    });
  } finally {
    globalThis.document = prevDoc;
    globalThis.location = prevLoc;
    globalThis.__exactFaults = prevFaults;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the JS renderer carries remaining source rules, faultRows, and memberKeys so hydration does not spend them again', async () => {
  const { spawnSync } = await import('node:child_process');
  const { pageServer } = await import('../web-js/render.mjs');
  const { suiteBrowser } = await import('../../scripts/agent-launch.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-js-render-faults-'));
  let server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'FaultRenderCheck',
      app: { name: 'FaultRenderCheck', id: 'dev.exact.faultrendercheck' },
    }));
    writeFileSync(resolve(dir, 'app.ts'), [
      'export const grants = "";',
      'export async function answer(source: string, args: unknown[]) {',
      '  if (source === "feed") return `LIVE:${args[0]}`;',
      '  if (source === "stub") return { label: "LIVE_STUB" };',
      '  if (source === "extra") return "EXTRA_LIVE";',
      '  throw new Error(`unknown ${source}`);',
      '}',
      '',
    ].join('\n'));
    writeFileSync(resolve(dir, 'app.contract'), [
      'shape Badge',
      '  label: string',
      '',
      'routes nav',
      '  home "/" render=request',
      '',
      'component App',
      '  state items = ["k1", "k2"]',
      '  state arg = "a"',
      '  resource one = feed(arg) as shape string',
      '  resource rows = feed(x) for x in items key=x as shape string',
      '  resource badge = stub() as shape Badge',
      '  resource ok = extra() as shape string',
      '  action retry',
      '    arg = "b"',
      '    items = ["k1", "k2"]',
      '  view',
      '    column',
      '      text id="one" (failed(one) ? "ONE:FAIL" : `ONE:${one}`)',
      '      text id="rows" `${failed(rows) ? "R:FAIL" : "R:OK"}|${rows.join(",")}`',
      '      text id="badge" badge.label',
      '      text id="ok" ok',
      '      button id="retry" press=retry',
      '        text "Retry"',
      '',
    ].join('\n'));

    const dist = resolve(dir, 'dist');
    const built = spawnSync('bun', [resolve(ROOT, 'host/web-js/build.mjs'), 'app', '--render', 'js', '--out', dist], {
      env: { ...process.env, EXACT_APP_DIR: dir },
      encoding: 'utf8',
    });
    expect(built.status, built.stderr).toBe(0);

    // `fail source feed times 2` fails `one` and `rows` member `k1`, leaving `k2` live; `answer source stub` answers `badge`.
    const launchFaults = [
      'feed\t2\t2\t0\t1\t{"source":true}\t0',
      'stub\t-\t-\t0\t1\t{"source":true,"answer":{"label":"FIXTURE"}}\t0',
    ].join('\n');
    const page = pageServer(dist, undefined, () => {});
    const headerVal = Buffer.from(launchFaults).toString('base64');
    const rendered = await page('/?agent=1&failFetch=1', name => name === 'x-exact-faults' ? headerVal : undefined);
    expect(rendered.status).toBe(200);
    const html = String(rendered.body);

    const cpMatch = /<script type="application\/vnd\.exact\.checkpoint"[^>]*>([\s\S]*?)<\/script>/.exec(html);
    expect(cpMatch).toBeTruthy();
    const cp = JSON.parse(cpMatch[1]);

    // Fault-settled rows are omitted from `answers` and carried in `faultRows` alongside remaining `faults` and `memberKeys`.
    expect(cp.answers.map(r => r[0])).toEqual(['rows', 'ok']);
    expect(cp.memberKeys).toEqual([[0, 's:k2']]);
    expect(cp.faults).toContain('feed\t2\t0\t2\t1\t{"source":true}\t2');
    expect(cp.faults).toContain('stub\t-\t-\t1\t1\t{"source":true,"answer":{"label":"FIXTURE"}}\t0');
    expect(cp.faultRows.map(r => [r[0][0], r[1], r[2], r[6] !== null, r[8]])).toEqual([
      ['one', null, true, true, false],
      ['rows', 's:k1', true, true, false],
      ['badge', null, false, false, true],
    ]);

    // Hydrate the rendered page in Chromium under the original unspent launch faults: the spent `feed` rule must NOT fire again.
    server = Bun.serve({
      port: 0,
      fetch(req) {
        const u = new URL(req.url);
        if (u.pathname === '/') return new Response(html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
        return new Response(Bun.file(resolve(dist, u.pathname.slice(1))));
      },
    });
    const browser = await suiteBrowser();
    const tab = await browser.newPage();
    await tab.addInitScript(spec => { globalThis.__exactLaunchFaults = spec; }, launchFaults);
    await tab.goto(`http://127.0.0.1:${server.port}/?agent=1&failFetch=1`, { waitUntil: 'networkidle' });
    await tab.waitForSelector('#one');

    const before = await tab.evaluate(() => ({
      one: document.getElementById('one').textContent,
      rows: document.getElementById('rows').textContent,
      badge: document.getElementById('badge').textContent,
      ok: document.getElementById('ok').textContent,
      feedRule: globalThis.__exactFaults?.entries?.find(e => e.prefix === 'feed'),
    }));
    expect(before.one).toBe('ONE:FAIL');
    expect(before.rows).toBe('R:FAIL|,LIVE:k2');
    expect(before.badge).toBe('FIXTURE');
    expect(before.ok).toBe('EXTRA_LIVE');
    expect(before.feedRule).toMatchObject({ family: 'source', prefix: 'feed', times: 2, left: 0, hits: 2, failureHits: 2 });

    // Changing `arg` to `"b"` asks `feed("b")`; since `left` was already 0 from the checkpoint, it succeeds live!
    await tab.click('#retry');
    await tab.waitForFunction(() => document.getElementById('one')?.textContent === 'ONE:LIVE:b');
    const after = await tab.evaluate(() => ({
      one: document.getElementById('one').textContent,
      feedRule: globalThis.__exactFaults?.entries?.find(e => e.prefix === 'feed'),
    }));
    expect(after.one).toBe('ONE:LIVE:b');
    expect(after.feedRule.hits).toBe(2);
    await tab.close();
  } finally {
    server?.stop?.();
    rmSync(dir, { recursive: true, force: true });
  }
}, 20000);
