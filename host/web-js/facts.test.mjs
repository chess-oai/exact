import { afterAll, expect, test } from 'bun:test';
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { bundleHostModule } from './glue.mjs';

// The globals the viewport test stands in for the browser; the file leaves them as it found them.
const pageGlobals = ['location', 'document', 'addEventListener', 'matchMedia', 'screen', 'innerWidth', 'innerHeight', 'devicePixelRatio', 'getComputedStyle', 'visualViewport'];
const globalsNow = () => pageGlobals.map(key => [key, globalThis[key]]);
const globalsBefore = globalsNow();
afterAll(() => expect(globalsNow()).toEqual(globalsBefore));

// LLP 1139.003 D2: a plan that reads only `exactViewport()` shares the
// session's one page reporter, so the agent's `prefer gpu-tier` reaches its
// `gpuTier`; with no prefer it is the agent's launch value, `high`.
test('a viewport-only plan reads the tier the agent prefers', async () => {
  const media = new Map(), orientation = Object.assign(new EventTarget(), {type: "portrait-primary", angle: 0});
  const prior = pageGlobals.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  Object.assign(globalThis, {
    location: { search: '?agent', href: 'http://127.0.0.1/?agent' },
    document: { createElement: () => ({}), addEventListener() {}, documentElement: { style: { setProperty() {} } } },
    addEventListener() {}, matchMedia: query => ({ matches: false,
      addEventListener: (_, f) => media.set(query, f), removeEventListener: () => media.delete(query) }),
    screen: {orientation}, innerWidth: 390, innerHeight: 844, devicePixelRatio: 2,
  });
  // As the build lays them out: the web host's navigation.js beside facts.js; the runtime stubbed to its data seam.
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-facts-'));
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = [], commits = []; export const commit = (f, why) => { commits.push(why); f(); }; export function R() {} export const Refusal = Error; export const Kept = kind => 'exact.' + kind + '.'; export const say = () => {};`);
    const { viewport, viewportFacts } = await import(resolve(dir, 'facts.js'));
    const { data, commits } = await import(resolve(dir, 'rt.js'));
    viewport({ facing: [['orientationType', 'orientationAngle']], v: [['gpuTier']], ratio: [['devicePixelRatio']], geometry: [['safeAreaTop', 'safeAreaBottom', 'segments'], { safeAreaTop: 'n', safeAreaBottom: 'n', segments: ['[]', { height: 'n', x: 'n', width: 'n', y: 'n' }] }] });
    const facing = () => data.reserved.exactViewport(null, null, 'facing');
    expect(facing()).toEqual(['portrait-primary', 0]);
    Object.assign(orientation, {type: 'portrait-secondary', angle: 180});
    const beforeTurn = commits.length;
    orientation.dispatchEvent(new Event('change'));
    expect(commits.slice(beforeTurn)).toEqual(['viewport']);
    expect(facing()).toEqual(['portrait-secondary', 180]);
    expect(viewportFacts().screenReader).toBe('unknown');
    for (const value of ['on', 'off', 'unknown']) {
      const before = commits.length;
      globalThis.exact.page.prefer({ 'screen-reader': value });
      expect(viewportFacts().screenReader).toBe(value);
      expect(commits.length).toBeGreaterThan(before);
    }
    const read = () => data.reserved.exactViewport(null, null, 'v')[0];
    expect(read()).toBe('high');
    const ratio = () => data.reserved.exactViewport(null, null, 'ratio')[0];
    expect(ratio()).toBe(2);
    globalThis.devicePixelRatio = 3;
    const before = commits.length;
    media.get('(resolution: 2dppx)')();
    expect(commits.length).toBe(before + 1);
    expect(ratio()).toBe(3);
    expect(media.has('(resolution: 2dppx)')).toBe(false);
    expect(media.has('(resolution: 3dppx)')).toBe(true);
    globalThis.devicePixelRatio = undefined;
    expect(ratio()).toBe(null);
    globalThis.exact.page.prefer({ 'gpu-tier': 'low' });
    expect(read()).toBe('low');
    expect(commits).toContain('viewport');
    document.body = { append() {} };
    document.createElement = () => ({ style: {} });
    globalThis.getComputedStyle = () => ({ paddingTop: '24px', paddingRight: '0px', paddingBottom: '34px', paddingLeft: '0px' });
    globalThis.visualViewport = { height: innerHeight };
    const geometry = () => data.reserved.exactViewport(null, null, 'geometry');
    expect(geometry()).toEqual([24, 34, [[844, 0, 390, 0]]]);
    globalThis.exact.fold.prefer({ cols: 2, rows: 1, gap: 10 });
    expect(geometry()).toEqual([24, 34, [[844, 0, 190, 0], [844, 200, 190, 0]]]);
    globalThis.exact.fold.prefer({ cols: 2, rows: 1, gap: 20 });
    expect(geometry()).toEqual([24, 34, [[844, 0, 185, 0], [844, 205, 185, 0]]]);
    expect(globalThis.exact.page.read()['gpu-tier']).toBe('low');
  } finally {
    for (const [key, descriptor] of prior) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});

test('canvas performance keeps unsupported metrics unavailable and refuses bad snapshots', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-performance-facts-'));
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = [{name:'hud',source:'exactCanvasPerformance'}], answers = {};
export const Refusal = Error; export const Kept = kind => 'exact.' + kind + '.'; export const say = () => {}; export function R(r) { answers[r.name] = data.reserved[r.source](null,null,r.name); }
export function commit(f) { try { f(); return true; } catch { return false; } }`);
    const { canvasPerformance } = await import(resolve(dir, 'facts.js'));
    const { data, answers, Resources } = await import(resolve(dir, 'rt.js'));
    canvasPerformance({ hud: ['world', { frames: ['?', 'n'], gpuMs: ['?', 'n'] }] });
    const read = () => data.reserved.exactCanvasPerformance(null, null, 'hud');
    expect(read()).toEqual([null, null]);
    expect(exact.canvasPerformanceRequested('world')).toBe(true);
    expect(exact.canvasPerformanceRequested('unread')).toBe(false);
    Resources[0].asleep = true;
    expect(exact.canvasPerformanceRequested('world')).toBe(false);
    Resources.push({ ...Resources[0], asleep: false });
    expect(exact.canvasPerformanceRequested('world')).toBe(true);
    Resources[1].gone = true;
    expect(exact.canvasPerformanceRequested('world')).toBe(false);
    Resources.pop();
    Resources[0].asleep = false;
    exact.canvasPerformanceRecord('world', '{"frames":60}');
    expect(answers.hud).toEqual([60, null]);
    for (const bad of ['{"frames":"bad"}', '{"frames":1e999}', ' '.repeat(16385)]) {
      exact.canvasPerformanceRecord('world', bad);
      expect(read()).toEqual([60, null]);
      expect(Object.keys(exact.canvasPerformanceRefusals())).toEqual(['world']);
    }
    exact.canvasPerformanceRecord('unread', 'invalid');
    expect(Object.keys(exact.canvasPerformanceRefusals())).toEqual(['world']);
    exact.canvasPerformanceRecord('world', null);
    expect(read()).toEqual([null, null]);
    expect(exact.canvasPerformanceRefusals()).toEqual({});
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('kept surface readers seed launch, replace only on live publication and invalidate shape changes', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-kept-surface-')), saved = new Map();
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', {configurable:true, value:{get length(){return saved.size;}, key:i=>[...saved.keys()][i], getItem:k=>saved.get(k)??null, setItem:(k,v)=>saved.set(k,v), removeItem:k=>saved.delete(k)}});
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data={}, Sounds={}, Resources=[{name:'hud',source:'exactSurface'}]; export const Kept=k=>'exact.'+k+'.', say=()=>{}, Refusal=Error;
export function R(r){data.reserved[r.source](null,null,r.name);} export function commit(f){try{f();return true;}catch{return false;}}`);
    const {surfaces} = await import(resolve(dir, 'facts.js')), {data} = await import(resolve(dir, 'rt.js'));
    const boot = (shape={count:'n'}, keep=true) => surfaces({hud:['world',shape,keep ? Buffer.from(JSON.stringify(shape)).toString('hex') : false]});
    const read = () => data.reserved.exactSurface(null,null,'hud');
    boot(); expect(read()).toEqual([0]);
    exact.surfaceRecord('world','{"count":7,"ignored":"not saved"}');
    expect(saved.size).toBe(1);
    boot(); expect(read()).toEqual([7]);
    exact.surfaceRecord('world','{"count":"bad"}'); expect(read()).toEqual([7]);
    exact.surfaceRecord('world','{"count":9}'); expect(read()).toEqual([9]);
    exact.surfaceRecord('world',null); expect(read()).toEqual([0]);
    boot(); expect(read()).toEqual([9]);
    exact.surfaceRecord('world','{"count":-0}'); boot(); expect(Object.is(read()[0], -0)).toBe(true);
    boot({renamed:'n'}); expect(read()).toEqual([0]); expect(saved.size).toBe(0);
    exact.surfaceRecord('world','{"renamed":3}');
    boot({renamed:'n'},false); expect(read()).toEqual([0]); expect(saved.size).toBe(0);
    boot({text:'s'});
    const max = 262144 - (5 + 5) - Buffer.byteLength(JSON.stringify({text:'s'})) - 5 - 5;
    exact.surfaceRecord('world',JSON.stringify({text:'\0'.repeat(max)}));
    expect(saved.size).toBe(1); boot({text:'s'}); expect(read()[0].length).toBe(max);
    exact.surfaceRecord('world',JSON.stringify({text:'x'.repeat(max + 1)}));
    expect(saved.size).toBe(0);
    // A canvas's `presented` is the host's fact of this launch: never kept.
    boot({count:'n',presented:'b'}); exact.surfaceRecord('world','{"count":4,"presented":true}');
    expect(read()).toEqual([4,true]); boot({count:'n',presented:'b'}); expect(read()).toEqual([4,false]);
    Object.defineProperty(globalThis,'localStorage',{configurable:true,get(){throw Error('storage blocked');}});
    boot(); expect(read()).toEqual([0]);
  } finally {
    previous ? Object.defineProperty(globalThis,'localStorage',previous) : delete globalThis.localStorage;
    rmSync(dir,{recursive:true,force:true});
  }
});

test('kept surface readers restore pre-reorder enum signatures and reject changed sets or field order', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-kept-surface-enum-')), saved = new Map();
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', {configurable:true, value:{get length(){return saved.size;}, key:i=>[...saved.keys()][i], getItem:k=>saved.get(k)??null, setItem:(k,v)=>saved.set(k,v), removeItem:k=>saved.delete(k)}});
  // Encodes `exact_runner::surface_record::keep_signature` flat `Value::List` bytes as hex.
  const encodeKeepSig = (root) => {
    const items = [];
    const walk = (n) => {
      items.push(n.kind, n.name, !!n.elem);
      if (n.elem) walk(n.elem);
      const fields = n.fields ?? [];
      items.push(fields.length);
      for (const [fname, fty] of fields) { items.push(fname); walk(fty); }
    };
    walk(root);
    const enc = new TextEncoder(), chunks = [];
    const u32 = (v) => { const b = new Uint8Array(4); new DataView(b.buffer).setUint32(0, v, true); return b; };
    const f64 = (v) => { const b = new Uint8Array(8); new DataView(b.buffer).setFloat64(0, v, true); return b; };
    chunks.push(new Uint8Array([6]), u32(items.length));
    for (const v of items) {
      if (typeof v === 'number') chunks.push(new Uint8Array([0]), f64(v));
      else if (typeof v === 'boolean') chunks.push(new Uint8Array([1, v ? 1 : 0]));
      else { const s = enc.encode(v); chunks.push(new Uint8Array([2]), u32(s.length), s); }
    }
    return Buffer.concat(chunks).toString('hex');
  };
  const BOOL = { kind: 1, name: 'bool' };
  const STR = { kind: 2, name: 'string' };
  const ENUM = (members) => ({ kind: 2, name: 'enum', fields: members.map(m => [m, STR]) });
  const OPT = (elem) => ({ kind: 4, name: 'option', elem });
  const LIST = (elem) => ({ kind: 5, name: 'list', elem });
  const REC = (name, fields) => ({ kind: 6, name, fields });
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data={}, Sounds={}, Resources=[{name:'hud',source:'exactSurface'}]; export const Kept=k=>'exact.'+k+'.', say=()=>{}, Refusal=Error;
export function R(r){data.reserved[r.source](null,null,r.name);} export function commit(f){try{f();return true;}catch{return false;}}`);
    const {surfaces} = await import(resolve(dir, 'facts.js')), {data} = await import(resolve(dir, 'rt.js'));
    const read = () => data.reserved.exactSurface(null, null, 'hud');

    const oldMembers = ['granted', 'prompt', 'denied', 'unknown'];
    const newMembers = ['unknown', 'granted', 'prompt', 'denied'];
    const sortedMembers = ['denied', 'granted', 'prompt', 'unknown'];
    const pushShape = (members) => ({ available: 'b', state: ['e', members] });
    const pushSig = (members) => encodeKeepSig(REC('PushPermissionStatus', [['available', BOOL], ['state', ENUM(members)]]));
    // Pin against the exact hex emitted by `exact_runner::surface_record::keep_signature` before the reorder.
    expect(pushSig(oldMembers)).toBe(
      '06220000000000000000000018400214000000507573685065726d697373696f6e53746174757301000000000000000000400209000000617661696c61626c6500000000000000f03f0204000000626f6f6c0100000000000000000000020500000073746174650000000000000000400204000000656e756d010000000000000000104002070000006772616e7465640000000000000000400206000000737472696e670100000000000000000000020600000070726f6d70740000000000000000400206000000737472696e670100000000000000000000020600000064656e6965640000000000000000400206000000737472696e6701000000000000000000000207000000756e6b6e6f776e0000000000000000400206000000737472696e670100000000000000000000'
    );

    // Save under pre-reorder unsorted enum order.
    surfaces({ hud: ['world', pushShape(oldMembers), pushSig(oldMembers)] });
    exact.surfaceRecord('world', '{"available":true,"state":"denied"}');
    expect(saved.size).toBe(1);
    const savedBefore = saved.get('exact.kept.hud');

    // Reboot under reordered (both unsorted new order and sorted canonical order): restores `[true, "denied"]`.
    for (const members of [newMembers, sortedMembers]) {
      saved.set('exact.kept.hud', savedBefore);
      surfaces({ hud: ['world', pushShape(newMembers), pushSig(members)] });
      expect(read()).toEqual([true, 'denied']);
      expect(saved.size).toBe(1);
    }

    // Adding or removing an enum member discards the entry.
    for (const changed of [['unknown', 'granted', 'prompt', 'denied', 'other'], ['unknown', 'granted', 'denied']]) {
      saved.set('exact.kept.hud', savedBefore);
      surfaces({ hud: ['world', pushShape(changed), pushSig(changed)] });
      expect(read()).toEqual([false, 'unknown']);
      expect(saved.size).toBe(0);
    }

    // Swapping record field order discards the entry, including when both fields share a type.
    saved.set('exact.kept.hud', savedBefore);
    surfaces({ hud: ['world', { state: ['e', newMembers], available: 'b' }, encodeKeepSig(REC('PushPermissionStatus', [['state', ENUM(sortedMembers)], ['available', BOOL]]))] });
    expect(read()).toEqual(['unknown', false]);
    expect(saved.size).toBe(0);
    surfaces({ hud: ['world', { a: ['e', oldMembers], b: ['e', oldMembers] }, encodeKeepSig(REC('Pair', [['a', ENUM(oldMembers)], ['b', ENUM(oldMembers)]]))] });
    exact.surfaceRecord('world', '{"a":"denied","b":"prompt"}');
    surfaces({ hud: ['world', { b: ['e', newMembers], a: ['e', newMembers] }, encodeKeepSig(REC('Pair', [['b', ENUM(sortedMembers)], ['a', ENUM(sortedMembers)]]))] });
    expect(read()).toEqual(['unknown', 'unknown']);
    expect(saved.size).toBe(0);

    // Nested enums inside option, list, and nested records restore across reorders
    // while keeping nested record field order significant.
    const nestedShape = (members, swapInner) => ({
      opt: ['?', ['e', members]],
      items: ['[', ['e', members]],
      inner: swapInner ? { tag: 's', state: ['e', members] } : { state: ['e', members], tag: 's' },
    });
    const nestedSig = (members, swapInner) => encodeKeepSig(REC('Outer', [
      ['opt', OPT(ENUM(members))],
      ['items', LIST(ENUM(members))],
      ['inner', REC('Inner', swapInner ? [['tag', STR], ['state', ENUM(members)]] : [['state', ENUM(members)], ['tag', STR]])],
    ]));
    surfaces({ hud: ['world', nestedShape(oldMembers, false), nestedSig(oldMembers, false)] });
    exact.surfaceRecord('world', '{"opt":"denied","items":["prompt"],"inner":{"state":"granted","tag":"ok"}}');
    const nestedBefore = saved.get('exact.kept.hud');
    surfaces({ hud: ['world', nestedShape(newMembers, false), nestedSig(sortedMembers, false)] });
    expect(read()).toEqual(['denied', ['prompt'], ['granted', 'ok']]);
    saved.set('exact.kept.hud', nestedBefore);
    surfaces({ hud: ['world', nestedShape(newMembers, true), nestedSig(sortedMembers, true)] });
    expect(read()).toEqual([null, [], ['', 'unknown']]);
    expect(saved.size).toBe(0);

    // Malformed or truncated hex signatures in localStorage are discarded cleanly.
    for (const bad of ['zz', '0600000001', '06ffffff00', '06000000010202000000ffff', 123, null]) {
      saved.set('exact.kept.hud', JSON.stringify(['world', bad, [true, 'denied']]));
      surfaces({ hud: ['world', pushShape(newMembers), pushSig(sortedMembers)] });
      expect(read()).toEqual([false, 'unknown']);
      expect(saved.size).toBe(0);
    }
  } finally {
    previous ? Object.defineProperty(globalThis,'localStorage',previous) : delete globalThis.localStorage;
    rmSync(dir,{recursive:true,force:true});
  }
});


test('delivery reads whether the page is a production build, even from a pre-baked plan', async () => {
  for (const production of [undefined, false, true]) {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-delivery-production-'));
    try {
      const source = await Bun.file(resolve(import.meta.dir, 'facts.js')).text();
      writeFileSync(resolve(dir, 'facts.js'), production === undefined ? source : source.replace('globalThis.__exactProduction', JSON.stringify(production)));
      writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
      writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = []; export function commit() {} export function R() {} export const Refusal = Error, Kept = () => '', say = () => {};`);
      const { delivery, deliveryFacts } = await import(resolve(dir, 'facts.js'));
      const { data } = await import(resolve(dir, 'rt.js'));
      // A plan baked by a development build answers false; the page's own build decides.
      delivery({ build: [['production']], baked: [['production', 'seq'], [!production, 7]] });
      expect(data.reserved.exactDelivery(null, null, 'build')).toEqual([production ?? false]);
      expect(data.reserved.exactDelivery(null, null, 'baked')).toEqual([production ?? false, 7]);
      expect(deliveryFacts.production).toBe(production ?? false);
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }
});

test('delivery reads build-time versions even from a pre-baked plan', async () => {
  for (const [version, buildNumber] of [[undefined, undefined], ['2.3.4', '56'], ['', '']]) {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-delivery-facts-'));
    try {
      // The literals the build's Rolldown defines substitute, before either bundle runs.
      const source = await Bun.file(resolve(import.meta.dir, 'facts.js')).text();
      writeFileSync(resolve(dir, 'facts.js'), source.replace('globalThis.__exactVersion', JSON.stringify(version ?? '')).replace('globalThis.__exactBuildNumber', JSON.stringify(buildNumber ?? '')));
      writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
      writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = []; export function commit() {} export function R() {} export const Refusal = Error, Kept = () => '', say = () => {};`);
      const { delivery, deliveryFacts } = await import(resolve(dir, 'facts.js'));
      const { data } = await import(resolve(dir, 'rt.js'));
      delivery({ build: [['buildNumber', 'version']], baked: [['version', 'seq', 'buildNumber'], ['old', 7, 'old']] });
      expect(data.reserved.exactDelivery(null, null, 'build')).toEqual([buildNumber ?? '', version ?? '']);
      expect(data.reserved.exactDelivery(null, null, 'baked')).toEqual([version ?? '', 7, buildNumber ?? '']);
      expect(deliveryFacts.version).toBe(version ?? '');
      expect(deliveryFacts.buildNumber).toBe(buildNumber ?? '');
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }
});

test('a render answers the bake default for frozen', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-frozen-default-'));
  const document = globalThis.document;
  try {
    delete globalThis.document;
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = []; export function commit() {} export function R() {} export const Refusal = Error, Kept = () => '', say = () => {};`);
    const {page} = await import(resolve(dir, 'facts.js')), {data} = await import(resolve(dir, 'rt.js'));
    page({page:[['frozen']]});
    expect(data.reserved.exactPage(null, null, 'page')).toEqual([false]);
  } finally { globalThis.document = document; rmSync(dir, {recursive:true, force:true}); }
});

test('the geometry facts are unavailable where nothing is laid out, the native quantities none', async () => {
  // LLP 1123 D6: with no element of that id laid out a reader is answered, not failed, with what it declares; the
  // native chain and the unsettled list are unavailable on the web
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-facts-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = []; export function commit() {} export function R() {} export const Refusal = Error, Kept = () => '', say = () => {};`);
    const { geometry, nativeChain, safeAreaUnsettled } = await import(resolve(dir, 'facts.js'));
    const { data } = await import(resolve(dir, 'rt.js'));
    geometry({ g: [['available', 'frame', 'observations']] });
    nativeChain({ c: [['available']] });
    safeAreaUnsettled({ u: [['available', 'count', 'ids']] });
    expect(data.reserved.exactGeometry(null, ['hero'], 'g')).toEqual([false, null, null]);
    expect(data.reserved.exactNativeChain(null, ['hero'], 'c')).toEqual([false]);
    expect(data.reserved.exactSafeAreaUnsettled(null, [], 'u')).toEqual([false, 0, []]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test("a geometry fact is the browser's layout of the element, answered again as the layout moves it", async () => {
  // LLP 1123 D6: the element's size and frame in the document, the viewport or a node's border box, the other
  // quantities none; after a commit that moves it a commit of its own answers again at the next generation, and at
  // the bound of eight such commits in a row the answers hold until another cause
  const rects = { hero: { left: 10, top: 120, width: 200, height: 80 }, card: { left: 0, top: 100, width: 300, height: 400 } };
  const element = (id) => rects[id] && { getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id] };
  const prior = globalThis.document;
  Object.assign(globalThis, { document: { getElementById: element }, scrollX: 0, scrollY: 40 });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-layout-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [], said = [];
      export const Resources = [{ name: 'g', source: 'exactGeometry', asked: ['hero'] }, { name: 'n', source: 'exactGeometry', asked: ['hero', 'node', 'card'] }];
      export function R(r) { commits.at(-1).read.push(data.reserved.exactGeometry(null, r.asked, r.name)); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = (m) => said.push(m);`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, After, commits, said } = await import(resolve(dir, 'rt.js'));
    const rect = { x: 'n', y: 'n', width: 'n', height: 'n' };
    const shape = { available: 'b', generation: 'n', size: ['?', { width: 'n', height: 'n' }], frame: ['?', rect], observations: ['?', 'n'], keyboard: ['?', 'n'] };
    geometry({ g: [['available', 'generation', 'size', 'frame', 'observations', 'keyboard'], shape], n: [['available', 'generation', 'size', 'frame', 'observations', 'keyboard'], shape] });
    const read = (name, args) => data.reserved.exactGeometry(null, args, name);
    expect(read('g', ['hero'])).toEqual([true, 0, [200, 80], [10, 160, 200, 80], null, null]);
    expect(read('n', ['hero', 'node', 'card'])).toEqual([true, 0, [200, 80], [10, 20, 200, 80], null, null]);
    expect(read('g', ['hero', 'window'])[3]).toEqual([10, 120, 200, 80]);
    expect(read('g', ['gone'])).toEqual([false, 0, null, null, null, null]);
    read('g', ['hero']);
    // A commit that moves the element: one of its own answers again at the next generation, and then it rests
    rects.hero = { left: 10, top: 130, width: 200, height: 80 };
    for (const a of After) a();
    expect(commits.map(c => c.why)).toEqual(['geometry']);
    expect(commits[0].read).toEqual([[true, 1, [200, 80], [10, 170, 200, 80], null, null], [true, 1, [200, 80], [10, 30, 200, 80], null, null]]);
    // An answer that moves its own layout each time: eight in a row, then the answers hold
    commits.length = 0;
    let top = 130;
    data.reserved.exactGeometry = ((read) => (s, args, name) => { rects.hero = { ...rects.hero, top: ++top }; return read(s, args, name); })(data.reserved.exactGeometry);
    rects.hero = { ...rects.hero, top: ++top };
    for (const a of After) a();
    expect(commits.length).toBe(8);
    expect(said.some(m => m.startsWith('geometry-feedback'))).toBe(true);
  } finally { globalThis.document = prior; rmSync(dir, { recursive: true, force: true }); }
});

test("each geometry reader's answer is its own, refreshed only for a move, and a transformed node's space is none", async () => {
  // LLP 1123 D6: two instances of one declaration reading two elements keep their own snapshots, so moving the second
  // refreshes; a refresh's new generation alone moves nothing, so a quiet layout makes no further commit; and a frame in
  // a transformed node's space is none
  const rects = { hero: { left: 10, top: 120, width: 200, height: 80 }, card: { left: 0, top: 100, width: 300, height: 400 } };
  const style = {};
  const element = (id) => rects[id] && { nodeType: 1, id, getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id] };
  const prior = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle };
  Object.assign(globalThis, { document: { getElementById: element }, scrollX: 0, scrollY: 0, getComputedStyle: (el) => style[el.id] ?? {} });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-instances-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [];
      export const Resources = [{ name: 'g', source: 'exactGeometry', asked: ['hero'] }, { name: 'g', source: 'exactGeometry', asked: ['card'] }];
      export function R(r) { commits.at(-1).read.push(data.reserved.exactGeometry(null, r.asked, r.name)); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = () => {};`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, After, commits } = await import(resolve(dir, 'rt.js'));
    const rect = { x: 'n', y: 'n', width: 'n', height: 'n' };
    geometry({ g: [['generation', 'frame'], { generation: 'n', frame: ['?', rect] }] });
    const read = (args) => data.reserved.exactGeometry(null, args, 'g');
    expect(read(['hero'])).toEqual([0, [10, 120, 200, 80]]);
    expect(read(['card'])).toEqual([0, [0, 100, 300, 400]]);
    // The second instance's element moves: one commit answers both at generation 1, and then nothing more
    rects.card = { left: 0, top: 110, width: 300, height: 400 };
    for (const a of After) a();
    expect(commits.map((c) => c.why)).toEqual(['geometry']);
    expect(commits[0].read).toEqual([[1, [10, 120, 200, 80]], [1, [0, 110, 300, 400]]]);
    // A node's space under a transform cannot be recovered from rectangles
    style.card = { transform: 'matrix(2, 0, 0, 2, 0, 0)' };
    expect(read(['hero', 'node', 'card'])).toEqual([1, null]);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test("a geometry reader that reads other arguments, or has gone, keeps no snapshot of what it read", async () => {
  // LLP 1123 D6: after each commit only what a live instance reads now is compared, so an element a reader has left, or
  // the element of a reader disposed of, moves nothing
  const rects = { old: { left: 0, top: 0, width: 10, height: 10 }, current: { left: 0, top: 50, width: 10, height: 10 } };
  const element = (id) => rects[id] && { nodeType: 1, id, getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id] };
  const prior = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle };
  Object.assign(globalThis, { document: { getElementById: element }, scrollX: 0, scrollY: 0, getComputedStyle: () => ({}) });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-live-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [];
      export const Resources = [{ name: 'g', source: 'exactGeometry', asked: ['old'] }];
      export function R(r) { commits.at(-1).read.push(data.reserved.exactGeometry(null, r.asked, r.name)); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = () => {};`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, After, commits, Resources } = await import(resolve(dir, 'rt.js'));
    geometry({ g: [['frame'], { frame: ['?', { x: 'n', y: 'n', width: 'n', height: 'n' }] }] });
    const read = (args) => data.reserved.exactGeometry(null, args, 'g');
    read(['old']);
    // The reader now reads another element: the one it left moves, and nothing is answered again
    Resources[0].asked = ['current'];
    read(['current']);
    for (const a of After) a();
    rects.old = { ...rects.old, top: 5 };
    for (const a of After) a();
    expect(commits).toEqual([]);
    // Disposed of, its element moving answers nothing either
    Resources[0].gone = true;
    rects.current = { ...rects.current, top: 60 };
    for (const a of After) a();
    expect(commits).toEqual([]);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test("a scroll answers a geometry fact again, and what the browser reports of a correction's layout continues its chain", async () => {
  // LLP 1123 D6, D17: a scroll moves the boxes it holds without a commit, so the fact is compared once a frame after
  // one; a box whose resize handler answers its own growth stops at the bound of eight corrections rather than
  // restarting it at each report, while the person's input and a commit with another cause start a new chain
  const rects = { hero: { left: 10, top: 120, width: 200, height: 80 } };
  const element = (id) => rects[id] && { getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id] };
  const listeners = {}, frames = [];
  const prior = { document: globalThis.document, addEventListener: globalThis.addEventListener, requestAnimationFrame: globalThis.requestAnimationFrame };
  Object.assign(globalThis, {
    document: { getElementById: element }, scrollX: 0, scrollY: 0,
    addEventListener: (type, f) => { (listeners[type] ??= []).push(f); },
    requestAnimationFrame: (f) => { frames.push(f); return frames.length; },
  });
  const fire = (type) => { for (const f of listeners[type] ?? []) f({ type }); };
  const frame = () => { for (const f of frames.splice(0)) f(); };
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-scroll-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [], said = [];
      export const Reporting = { now: false };
      export const Resources = [{ name: 'g', source: 'exactGeometry', asked: ['hero'] }];
      export function R(r) { commits.at(-1).read.push(data.reserved.exactGeometry(null, r.asked, r.name)); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = (m) => said.push(m);`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, commits, said, Reporting, commit } = await import(resolve(dir, 'rt.js'));
    geometry({ g: [['available', 'frame'], null] });
    const read = () => data.reserved.exactGeometry(null, ['hero'], 'g');
    read();
    // A scroll moves the box with no commit: once the frame comes, a commit of its own answers again
    rects.hero = { ...rects.hero, top: 60 };
    fire('scroll');
    fire('scroll');
    expect(commits).toEqual([]);
    frame();
    expect(commits.map(c => c.why)).toEqual(['geometry']);
    // A box that grows by its own answer: eight corrections, then held; the resize report of its last layout, which
    // its handler answers with a commit, continues that chain rather than starting another
    commits.length = 0;
    let width = 200;
    // (each read lays the box out one wider than it read)
    data.reserved.exactGeometry = ((inner) => (s, args, name) => {
      const answer = inner(s, args, name);
      rects.hero = { ...rects.hero, width: ++width };
      return answer;
    })(data.reserved.exactGeometry);
    rects.hero = { ...rects.hero, width: ++width };
    commit(() => {}, 'commit');
    expect(commits.filter(c => c.why === 'geometry').length).toBe(8);
    const reported = () => { Reporting.now = true; try { commit(() => {}, 'resize'); } finally { Reporting.now = false; } };
    reported();
    reported();
    expect(commits.filter(c => c.why === 'geometry').length).toBe(8);
    // The same report after the person's input starts a new chain, as a commit with another cause does
    fire('pointerdown');
    rects.hero = { ...rects.hero, width: ++width };
    reported();
    expect(commits.filter(c => c.why === 'geometry').length).toBe(16);
    rects.hero = { ...rects.hero, width: ++width };
    commit(() => {}, 'commit');
    expect(commits.filter(c => c.why === 'geometry').length).toBe(24);
    expect(said.filter(m => m.startsWith('geometry-feedback')).length).toBe(3);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test('a held geometry feedback loop stops only its own reader while unrelated readers follow scroll and resize reports', async () => {
  const rects = { loop: { left: 0, top: 0, width: 100, height: 20 }, row: { left: 0, top: 200, width: 100, height: 20 } };
  const els = Object.fromEntries(Object.entries(rects).map(([id]) => [id, { nodeType: 1, id, isConnected: true, getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id] }]));
  const listeners = {}, frames = [];
  const prior = { document: globalThis.document, scrollX: globalThis.scrollX, scrollY: globalThis.scrollY, addEventListener: globalThis.addEventListener, requestAnimationFrame: globalThis.requestAnimationFrame };
  Object.assign(globalThis, {
    document: { getElementById: (id) => els[id] ?? null }, scrollX: 0, scrollY: 0,
    addEventListener: (type, f) => { (listeners[type] ??= []).push(f); },
    requestAnimationFrame: (f) => { frames.push(f); return frames.length; },
  });
  const fire = (type) => { for (const f of listeners[type] ?? []) f({ type }); };
  const frame = () => { for (const f of frames.splice(0)) f(); };
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-per-reader-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [], said = [];
      export const Reporting = { now: null, watched: new Set(), own: new Set() };
      export const Resources = [{ name: 'loop', source: 'exactGeometry', asked: ['loop'] }, { name: 'row', source: 'exactGeometry', asked: ['row'] }];
      export function R(r) { commits.at(-1).read.push([r.name, data.reserved.exactGeometry(null, r.asked, r.name)]); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = (m) => said.push(m);`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, commits, Reporting, commit } = await import(resolve(dir, 'rt.js'));
    geometry({ loop: [['frame'], null], row: [['frame'], null] });
    data.reserved.exactGeometry(null, ['loop'], 'loop');
    data.reserved.exactGeometry(null, ['row'], 'row');
    let w = 100;
    data.reserved.exactGeometry = ((inner) => (s, args, name) => {
      const answer = inner(s, args, name);
      if (name === 'loop') rects.loop = { ...rects.loop, width: ++w };
      return answer;
    })(data.reserved.exactGeometry);
    rects.loop = { ...rects.loop, width: ++w };
    commit(() => {}, 'commit');
    expect(commits.filter(c => c.why === 'geometry').length).toBe(8);
    // Scroll moves only `row`: `row` refreshes while `loop` stays held
    commits.length = 0;
    rects.row = { ...rects.row, top: 140 };
    fire('scroll');
    frame();
    expect(commits.map(c => c.read.map(([n]) => n))).toEqual([['row']]);
    // An unrelated element's resize report moves `row`: `row` refreshes while `loop` stays held
    commits.length = 0;
    rects.row = { ...rects.row, top: 120 };
    Reporting.now = els.row;
    try { commit(() => {}, 'resize'); } finally { Reporting.now = null; }
    expect(commits.filter(c => c.why === 'geometry').map(c => c.read.map(([n]) => n))).toEqual([['row']]);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test('exactPage answers lang and dir from resolved tables or manifest lang and refreshes selectively', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-page-lang-dir-'));
  const prior = globalThis.document;
  try {
    delete globalThis.document;
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `
      export const deferForReplacement = () => false;
      export const data = {}, Sounds = {}, Resources = [
        { name: 'both', source: 'exactPage' },
        { name: 'dirOnly', source: 'exactPage' },
        { name: 'onlineOnly', source: 'exactPage' },
      ];
      export const refreshed = [];
      export let currentLanguage = null;
      let onRefresh = null;
      export const resolvedLanguage = () => currentLanguage;
      export const setCurrentLanguage = v => { currentLanguage = v; };
      export const untracked = f => f();
      export const onLanguageRefresh = f => { onRefresh = f; };
      export const triggerLanguageRefresh = dirChanged => onRefresh?.(dirChanged);
      export function commit(f) { f(); }
      export function R(r) { refreshed.push(r.name); }
      export const Refusal = Error, Kept = () => '', say = () => {};
    `);
    const { page } = await import(resolve(dir, 'facts.js'));
    const rt = await import(resolve(dir, 'rt.js'));
    const readers = { both: [['lang', 'dir']], dirOnly: [['dir']], onlineOnly: [['onLine']] };
    // Without strings tables and with no manifest lang: defaults to "en" and "ltr",
    // ignoring a mutable `<html lang>` written by a head script.
    globalThis.document = { documentElement: { lang: 'fr' } };
    page(readers);
    expect(rt.data.reserved.exactPage(null, null, 'both')).toEqual(['en', 'ltr']);
    page(readers, 'en');
    expect(rt.data.reserved.exactPage(null, null, 'both')).toEqual(['en', 'ltr']);
    // Without strings tables, a manifest lang supplies page.lang while dir stays "ltr".
    page(readers, 'pt-BR');
    expect(rt.data.reserved.exactPage(null, null, 'both')).toEqual(['pt-BR', 'ltr']);
    // Resolved strings tables win over the manifest lang and supply dir.
    rt.setCurrentLanguage(['ar', 'rtl']);
    expect(rt.data.reserved.exactPage(null, null, 'both')).toEqual(['ar', 'rtl']);
    expect(rt.data.reserved.exactPage(null, null, 'dirOnly')).toEqual(['rtl']);
    // Selective refresh: language-only change refreshes lang readers, not dir-only or onLine-only.
    rt.triggerLanguageRefresh(false);
    expect(rt.refreshed.splice(0)).toEqual(['both']);
    // Direction change refreshes both lang and dir readers, still not onLine-only.
    rt.triggerLanguageRefresh(true);
    expect(rt.refreshed.splice(0)).toEqual(['both', 'dirOnly']);
  } finally {
    if (prior === undefined) delete globalThis.document; else globalThis.document = prior;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('viewport fullscreen follows document.documentElement, ignores video fullscreen and reports transitions on fullscreenchange', async () => {
  const winListeners = {}, docListeners = {}, rootEl = { style: { setProperty() {} } }, videoEl = {};
  const prior = pageGlobals.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  Object.assign(globalThis, {
    location: { search: '', href: 'http://127.0.0.1/' },
    document: {
      createElement: () => ({}),
      documentElement: rootEl,
      fullscreenElement: null,
      addEventListener: (type, f) => { (docListeners[type] ??= new Set()).add(f); },
    },
    addEventListener: (type, f) => { (winListeners[type] ??= new Set()).add(f); },
    matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
    screen: { orientation: Object.assign(new EventTarget(), { type: 'landscape-primary', angle: 0 }) },
    innerWidth: 800, innerHeight: 600, devicePixelRatio: 1,
  });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fullscreen-facts-'));
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = [{ name: 'vp', source: 'exactViewport' }, { name: 'plain', source: 'exactViewport' }], commits = [], refreshed = [];
      export let refuseNext = false; export function setRefuseNext(v) { refuseNext = v; }
      export const commit = (f, why) => {
        const saved = Resources.map(r => r.value);
        commits.push(why);
        f();
        if (refuseNext) { refuseNext = false; Resources.forEach((r, i) => { r.value = saved[i]; }); return false; }
      };
      export function R(r) { refreshed.push(r.name); r.value = data.reserved.exactViewport(null, null, r.name); }
      export const Refusal = Error, Kept = () => '', say = () => {};`);
    const { viewportFullscreen } = await import(resolve(dir, 'facts.js'));
    const { data, Resources, commits, refreshed, setRefuseNext } = await import(resolve(dir, 'rt.js'));
    viewportFullscreen({ vp: [['width', 'fullscreen'], { width: 'n', fullscreen: 'b' }], plain: [['width'], { width: 'n' }] });
    for (const r of Resources) r.value = data.reserved.exactViewport(null, null, r.name);
    const read = () => data.reserved.exactViewport(null, null, 'vp');
    expect(read()).toEqual([800, false]);
    // A video in fullscreen keeps `fullscreen` false and fires no viewport commit.
    globalThis.document.fullscreenElement = videoEl;
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(commits).toEqual([]);
    expect(read()).toEqual([800, false]);
    // Leaving video fullscreen also fires no commit.
    globalThis.document.fullscreenElement = null;
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(commits).toEqual([]);
    // If `fullscreenElement` already flipped to root before `resize` or a preference update,
    // both keep the last reported `fullscreen` (`false`) until `fullscreenchange` arrives.
    globalThis.document.fullscreenElement = rootEl;
    globalThis.innerWidth = 1280;
    for (const f of winListeners.resize ?? []) f();
    expect(commits).toEqual(['viewport']);
    expect(Resources[0].value).toEqual([1280, false]);
    globalThis.exact.displayMode.prefer('fullscreen');
    expect(Resources[0].value).toEqual([1280, false]);
    expect(globalThis.exact.reportedFullscreen()).toBe(false);
    // If the `fullscreenchange` commit is refused, rollback restores `reported` to `false`
    // so the next `fullscreenchange` retries.
    commits.length = 0;
    refreshed.length = 0;
    setRefuseNext(true);
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(commits).toEqual(['viewport']);
    expect(Resources[0].value).toEqual([1280, false]);
    expect(globalThis.exact.reportedFullscreen()).toBe(false);
    commits.length = 0;
    refreshed.length = 0;
    // Root fullscreenchange commits once and asks only the `fullscreen` reader.
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(commits).toEqual(['viewport']);
    expect(refreshed.splice(0)).toEqual(['vp']);
    expect(Resources[0].value).toEqual([1280, true]);
    expect(globalThis.exact.reportedFullscreen()).toBe(true);
    // Exit with `fullscreenElement` already cleared before `resize` keeps `fullscreen = true`
    // during `resize`, then publishes `false` on `fullscreenchange` (two commits in browser order).
    commits.length = 0;
    refreshed.length = 0;
    globalThis.innerWidth = 640;
    globalThis.document.fullscreenElement = null;
    for (const f of winListeners.resize ?? []) f();
    expect(commits).toEqual(['viewport']);
    expect(Resources[0].value).toEqual([640, true]);
    expect(refreshed.splice(0)).toEqual(['vp', 'plain']);
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(commits).toEqual(['viewport', 'viewport']);
    expect(refreshed.splice(0)).toEqual(['vp']);
    expect(Resources[0].value).toEqual([640, false]);
    expect(read()).toEqual([640, false]);
    // Reverse order (`fullscreenchange` before `resize`) also commits both reports in browser order.
    commits.length = 0;
    refreshed.length = 0;
    globalThis.document.fullscreenElement = rootEl;
    for (const f of docListeners.fullscreenchange ?? []) f();
    expect(Resources[0].value).toEqual([640, true]);
    expect(refreshed.splice(0)).toEqual(['vp']);
    globalThis.innerWidth = 1024;
    for (const f of winListeners.resize ?? []) f();
    expect(commits).toEqual(['viewport', 'viewport']);
    expect(Resources[0].value).toEqual([1024, true]);
  } finally {
    delete globalThis.exact;
    delete globalThis.__exactDisplayMode;
    for (const [key, descriptor] of prior) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});

test('anyPointer and anyHover join primary and any-* queries with commit parity and refusal recovery', async () => {
  const matches = new Map();
  const listeners = new Map();
  const keys = [...pageGlobals, 'exact'];
  const prior = keys.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  Object.assign(globalThis, {
    exact: {},
    location: { search: '?agent', href: 'http://127.0.0.1/?agent' },
    document: { createElement: () => ({}), addEventListener() {}, documentElement: { style: { setProperty() {} } } },
    addEventListener() {},
    matchMedia: query => ({
      get matches() { return matches.get(query) ?? false; },
      addEventListener: (_, f) => listeners.set(query, f),
      removeEventListener: () => listeners.delete(query),
    }),
    screen: { orientation: Object.assign(new EventTarget(), { type: 'portrait-primary', angle: 0 }) },
    innerWidth: 390, innerHeight: 844, devicePixelRatio: 2,
  });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-any-input-'));
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = [{ name: 'vp', source: 'exactViewport' }], answers = {}, commits = []; export let refuse = false; export const setRefuse = v => { refuse = v; }; export function R(r) { answers[r.name] = data.reserved[r.source](null, null, r.name); } export const commit = (f, why) => { commits.push(why); const saved = { ...answers }; f(); if (refuse) { Object.assign(answers, saved); return false; } return true; }; export const Refusal = Error; export const Kept = kind => 'exact.' + kind + '.'; export const say = () => {};`);
    const { viewport } = await import(resolve(dir, 'facts.js'));
    const { Resources, answers, commits, R, setRefuse } = await import(resolve(dir, 'rt.js'));
    const setMedia = entries => { matches.clear(); for (const [q, v] of entries) matches.set(q, v); };
    setMedia([['(any-pointer: fine)', true], ['(any-hover: hover)', true]]);
    viewport({ vp: [['pointer', 'hover', 'anyPointer', 'anyHover']] });
    expect(listeners.has('(any-pointer: coarse)')).toBe(true);
    expect(listeners.has('(any-pointer: fine)')).toBe(true);
    expect(listeners.has('(any-hover: hover)')).toBe(true);

    // Mouse only (initial boot settlement through R)
    R(Resources[0]);
    expect(answers.vp).toEqual(['fine', 'hover', ['fine'], 'hover']);

    // Commit parity with wasm: flipping primary (pointer: coarse) + (hover: none) together commits once,
    // and an unchanged notification commits nothing.
    const beforePrimary = commits.length;
    setMedia([['(pointer: coarse)', true], ['(hover: none)', true], ['(any-pointer: coarse)', true]]);
    listeners.get('(pointer: coarse)')();
    listeners.get('(hover: none)')();
    const primaryFlipCount = commits.length - beforePrimary;
    expect(primaryFlipCount).toBe(1);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse'], 'none']);

    const beforePrimaryNoop = commits.length;
    listeners.get('(pointer: coarse)')();
    const primaryNoopCount = commits.length - beforePrimaryNoop;
    expect(primaryNoopCount).toBe(0);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse'], 'none']);

    // Both with touch primary: flipping (any-pointer: fine) + (any-hover: hover) matches primary commit parity.
    const beforeAny = commits.length;
    setMedia([
      ['(pointer: coarse)', true], ['(hover: none)', true],
      ['(any-pointer: coarse)', true], ['(any-pointer: fine)', true], ['(any-hover: hover)', true],
    ]);
    listeners.get('(any-pointer: fine)')();
    listeners.get('(any-hover: hover)')();
    expect(commits.length - beforeAny).toBe(primaryFlipCount);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse', 'fine'], 'hover']);

    const beforeAnyNoop = commits.length;
    listeners.get('(any-pointer: fine)')();
    expect(commits.length - beforeAnyNoop).toBe(primaryNoopCount);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse', 'fine'], 'hover']);

    // Both with mouse primary
    setMedia([['(any-pointer: coarse)', true], ['(any-pointer: fine)', true], ['(any-hover: hover)', true]]);
    listeners.get('(pointer: coarse)')();
    expect(answers.vp).toEqual(['fine', 'hover', ['coarse', 'fine'], 'hover']);

    // Primary none with no extra pointers
    setMedia([['(pointer: none)', true], ['(hover: none)', true]]);
    listeners.get('(pointer: none)')();
    expect(answers.vp).toEqual(['none', 'none', [], 'none']);

    // After a refused commit, vp retains its prior settled answer; the next notification of any query
    // settles the page's current mixed-input reading through R.
    setMedia([['(pointer: coarse)', true], ['(hover: none)', true], ['(any-pointer: coarse)', true]]);
    listeners.get('(pointer: coarse)')();
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse'], 'none']);
    setRefuse(true);
    setMedia([
      ['(pointer: coarse)', true], ['(hover: none)', true],
      ['(any-pointer: coarse)', true], ['(any-pointer: fine)', true], ['(any-hover: hover)', true],
    ]);
    const beforeRefused = commits.length;
    listeners.get('(any-pointer: fine)')();
    expect(commits.length - beforeRefused).toBe(1);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse'], 'none']);
    setRefuse(false);
    listeners.get('(any-hover: hover)')();
    expect(commits.length - beforeRefused).toBe(2);
    expect(answers.vp).toEqual(['coarse', 'none', ['coarse', 'fine'], 'hover']);
  } finally {
    for (const [key, descriptor] of prior) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});

test('any-* media queries subscribe only when a viewport reader declares anyPointer or anyHover', async () => {
  const keys = [...pageGlobals, 'exact'];
  const prior = keys.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  const root = mkdtempSync(resolve(tmpdir(), 'exact-any-input-gate-'));
  const navBundle = await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js');
  const setup = async (sub, fields) => {
    const matches = new Map();
    const listeners = new Map();
    Object.assign(globalThis, {
      exact: {},
      location: { search: '?agent', href: 'http://127.0.0.1/?agent' },
      document: { createElement: () => ({}), addEventListener() {}, documentElement: { style: { setProperty() {} } } },
      addEventListener() {},
      matchMedia: query => ({
        get matches() { return matches.get(query) ?? false; },
        addEventListener: (_, f) => listeners.set(query, f),
        removeEventListener: () => listeners.delete(query),
      }),
      screen: { orientation: Object.assign(new EventTarget(), { type: 'portrait-primary', angle: 0 }) },
      innerWidth: 390, innerHeight: 844, devicePixelRatio: 2,
    });
    const dir = mkdtempSync(resolve(root, `${sub}-`));
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), navBundle);
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, Resources = [{ name: 'vp', source: 'exactViewport' }], answers = {}, commits = []; export function R(r) { answers[r.name] = data.reserved[r.source](null, null, r.name); } export const commit = (f, why) => { commits.push(why); f(); return true; }; export const Refusal = Error; export const Kept = kind => 'exact.' + kind + '.'; export const say = () => {};`);
    const { viewport } = await import(resolve(dir, 'facts.js'));
    const rt = await import(resolve(dir, 'rt.js'));
    viewport({ vp: [fields] });
    return { matches, listeners, rt };
  };
  try {
    // Primary-only reader: no any-* listeners are registered, keeping mouse->touch at one commit and
    // secondary touchscreen notifications at zero.
    const primary = await setup('primary', ['pointer', 'hover']);
    expect(primary.listeners.has('(any-pointer: coarse)')).toBe(false);
    expect(primary.listeners.has('(any-pointer: fine)')).toBe(false);
    expect(primary.listeners.has('(any-hover: hover)')).toBe(false);
    primary.matches.set('(pointer: coarse)', true);
    primary.matches.set('(hover: none)', true);
    primary.listeners.get('(pointer: coarse)')();
    primary.listeners.get('(hover: none)')();
    expect(primary.rt.commits).toEqual(['viewport']);
    expect(primary.rt.answers.vp).toEqual(['coarse', 'none']);

    // Declaring either anyPointer or anyHover alone subscribes all three any-* queries.
    const anyPtr = await setup('any-pointer', ['anyPointer']);
    expect(anyPtr.listeners.has('(any-pointer: coarse)')).toBe(true);
    expect(anyPtr.listeners.has('(any-pointer: fine)')).toBe(true);
    expect(anyPtr.listeners.has('(any-hover: hover)')).toBe(true);
    anyPtr.matches.set('(any-pointer: coarse)', true);
    anyPtr.listeners.get('(any-pointer: coarse)')();
    expect(anyPtr.rt.commits).toEqual(['viewport']);
    expect(anyPtr.rt.answers.vp).toEqual([['coarse', 'fine']]);

    const anyHov = await setup('any-hover', ['anyHover']);
    expect(anyHov.listeners.has('(any-pointer: coarse)')).toBe(true);
    expect(anyHov.listeners.has('(any-pointer: fine)')).toBe(true);
    expect(anyHov.listeners.has('(any-hover: hover)')).toBe(true);
    anyHov.matches.set('(pointer: coarse)', true);
    anyHov.matches.set('(hover: none)', true);
    anyHov.matches.set('(any-hover: hover)', true);
    anyHov.listeners.get('(any-hover: hover)')();
    expect(anyHov.rt.commits).toEqual(['viewport']);
    expect(anyHov.rt.answers.vp).toEqual(['hover']);
  } finally {
    for (const [key, descriptor] of prior) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
    rmSync(root, { recursive: true, force: true });
  }
});

test('LLP 1123 D17: a deferred scroll after a settled geometry correction continues the loop chain and holds only the looping reader', async () => {
  const scroller = {
    nodeType: 1, id: 'scroller', isConnected: true, parentElement: null,
    scrollLeft: 0, scrollTop: 0, scrollWidth: 200, scrollHeight: 800,
    getClientRects: () => [{ left: 0, top: 0, width: 200, height: 200 }],
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 200, height: 200 }),
  };
  const rects = { loop: { left: 0, top: 10, width: 100, height: 20 }, other: { left: 0, top: 200, width: 100, height: 20 } };
  const els = {
    scroller,
    loop: { nodeType: 1, id: 'loop', isConnected: true, parentElement: scroller, scrollLeft: 0, scrollTop: 0, scrollWidth: 100, scrollHeight: 20, getClientRects: () => [rects.loop], getBoundingClientRect: () => rects.loop },
    other: { nodeType: 1, id: 'other', isConnected: true, parentElement: null, scrollLeft: 0, scrollTop: 0, scrollWidth: 100, scrollHeight: 20, getClientRects: () => [rects.other], getBoundingClientRect: () => rects.other },
  };
  const listeners = {}, frames = [];
  const prior = { document: globalThis.document, scrollX: globalThis.scrollX, scrollY: globalThis.scrollY, addEventListener: globalThis.addEventListener, requestAnimationFrame: globalThis.requestAnimationFrame };
  Object.assign(globalThis, {
    document: { getElementById: (id) => els[id] ?? null, scrollingElement: null }, scrollX: 0, scrollY: 0,
    addEventListener: (type, f) => { (listeners[type] ??= []).push(f); },
    requestAnimationFrame: (f) => { frames.push(f); return frames.length; },
  });
  const fire = (type, ev = { type }) => { for (const f of listeners[type] ?? []) f(ev); };
  const frame = () => { for (const f of frames.splice(0)) f(); };
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-deferred-scroll-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [], said = [];
      export const Reporting = { now: null, watched: new Set(), own: new Set(), ownScroll: new Set(), trackingScroll: false };
      export const Resources = [{ name: 'loop', source: 'exactGeometry', asked: ['loop'] }, { name: 'other', source: 'exactGeometry', asked: ['other'] }];
      export function R(r) { commits.at(-1).read.push([r.name, data.reserved.exactGeometry(null, r.asked, r.name)]); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = (m) => said.push(m);`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, commits, said, commit } = await import(resolve(dir, 'rt.js'));
    geometry({ loop: [['frame'], null], other: [['frame'], null] });
    data.reserved.exactGeometry(null, ['loop'], 'loop');
    data.reserved.exactGeometry(null, ['other'], 'other');
    // Each correction settles cleanly at commit time, shrinking scrollHeight so the browser delivers
    // a deferred scroll event on the next frame that moves `loop`'s frame again.
    let step = 0;
    data.reserved.exactGeometry = ((inner) => (s, args, name) => {
      const answer = inner(s, args, name);
      if (name === 'loop') {
        scroller.scrollHeight -= 10;
      }
      return answer;
    })(data.reserved.exactGeometry);
    rects.loop = { ...rects.loop, top: ++step };
    commit(() => {}, 'commit');
    expect(commits.filter(c => c.why === 'geometry').length).toBe(1);
    for (let i = 0; i < 12; i++) {
      rects.loop = { ...rects.loop, top: ++step };
      fire('scroll', { type: 'scroll', target: scroller });
      frame();
    }
    expect(commits.filter(c => c.why === 'geometry').length).toBe(8);
    expect(said.filter(m => m.startsWith('geometry-feedback')).length).toBe(1);
    // An unrelated scroll still refreshes `other` while `loop` remains held
    commits.length = 0;
    rects.other = { ...rects.other, top: 150 };
    fire('scroll', { type: 'scroll', target: els.other });
    frame();
    expect(commits.map(c => c.read.map(([n]) => n))).toEqual([['other']]);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test('LLP 1123 D17: authored scroll and visibility deliveries caused by geometry corrections are marked as reports and bounded at eight', async () => {
  const rects = { loop: { left: 0, top: 0, width: 100, height: 20 }, sentinel: { left: 0, top: 10, width: 20, height: 20 }, other: { left: 0, top: 200, width: 100, height: 20 } };
  const makeEl = (id) => ({
    nodeType: 1, id, isConnected: true, parentElement: null,
    scrollLeft: 0, scrollTop: 0, scrollWidth: 100, scrollHeight: 400,
    getClientRects: () => [rects[id]], getBoundingClientRect: () => rects[id],
  });
  const els = { loop: makeEl('loop'), sentinel: makeEl('sentinel'), other: makeEl('other') };
  const prior = { document: globalThis.document, scrollX: globalThis.scrollX, scrollY: globalThis.scrollY, addEventListener: globalThis.addEventListener, requestAnimationFrame: globalThis.requestAnimationFrame };
  Object.assign(globalThis, {
    document: { getElementById: (id) => els[id] ?? null, scrollingElement: null }, scrollX: 0, scrollY: 0,
    addEventListener: () => {},
    requestAnimationFrame: (f) => { f(); return 1; },
  });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-geometry-scroll-vis-reports-'));
  try {
    writeFileSync(resolve(dir, 'facts.js'), await Bun.file(resolve(import.meta.dir, 'facts.js')).text());
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false; export const data = {}, Sounds = {}, After = [], commits = [], said = [];
      export const Reporting = { now: null, watched: new Set(), own: new Set(), ownScroll: new Set(), trackingScroll: false };
      export const Resources = [{ name: 'loop', source: 'exactGeometry', asked: ['loop'] }, { name: 'other', source: 'exactGeometry', asked: ['other'] }];
      export function R(r) { commits.at(-1).read.push([r.name, data.reserved.exactGeometry(null, r.asked, r.name)]); }
      export function commit(f, why) { commits.push({ why, read: [] }); f(); for (const a of After) a(); }
      export const Refusal = Error, Kept = () => '', say = (m) => said.push(m);`);
    const { geometry } = await import(resolve(dir, 'facts.js'));
    const { data, commits, said, Reporting, commit } = await import(resolve(dir, 'rt.js'));
    geometry({ loop: [['frame'], null], other: [['frame'], null] });
    data.reserved.exactGeometry(null, ['loop'], 'loop');
    data.reserved.exactGeometry(null, ['other'], 'other');
    Reporting.watched.add(els.sentinel);
    // Geometry correction moves `sentinel` (watched by visibility/scroll handler) without directly moving `loop`;
    // the handler's marked report commit moves `loop`, forming an indirect loop that stops at 8.
    let step = 0;
    data.reserved.exactGeometry = ((inner) => (s, args, name) => {
      const answer = inner(s, args, name);
      if (name === 'loop') {
        rects.sentinel = { ...rects.sentinel, top: rects.sentinel.top + 5 };
      }
      return answer;
    })(data.reserved.exactGeometry);
    rects.loop = { ...rects.loop, top: ++step };
    commit(() => {}, 'commit');
    expect(commits.filter(c => c.why === 'geometry').length).toBe(1);
    for (let i = 0; i < 12; i++) {
      Reporting.now = els.sentinel;
      try {
        commit(() => { rects.loop = { ...rects.loop, top: ++step }; }, 'visibility');
      } finally {
        Reporting.now = null;
      }
    }
    expect(commits.filter(c => c.why === 'geometry').length).toBe(8);
    expect(said.filter(m => m.startsWith('geometry-feedback')).length).toBe(1);
    // An external scroll/visibility report on `other` still refreshes `other` while `loop` stays held
    commits.length = 0;
    Reporting.now = els.other;
    try {
      commit(() => { rects.other = { ...rects.other, top: 180 }; }, 'scroll');
    } finally {
      Reporting.now = null;
    }
    expect(commits.filter(c => c.why === 'geometry').map(c => c.read.map(([n]) => n))).toEqual([['other']]);
  } finally { Object.assign(globalThis, prior); rmSync(dir, { recursive: true, force: true }); }
});

test('viewport skips unchanged media notifications and commits once when multiple queries flip together', async () => {
  const queries = new Map();
  const makeList = (query) => {
    let entry = queries.get(query);
    if (!entry) {
      const listeners = [];
      entry = {
        matches: false,
        listeners,
        addEventListener: (_, fn) => listeners.push(fn),
        removeEventListener: (_, fn) => { const i = listeners.indexOf(fn); if (i >= 0) listeners.splice(i, 1); },
        fire() { for (const fn of [...listeners]) fn({ media: query, matches: entry.matches }); },
      };
      queries.set(query, entry);
    }
    return entry;
  };
  const orientation = Object.assign(new EventTarget(), { type: 'portrait-primary', angle: 0 });
  const prior = pageGlobals.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  const windowListeners = new Map();
  Object.assign(globalThis, {
    location: { search: '?agent', href: 'http://127.0.0.1/?agent' },
    document: { createElement: () => ({}), addEventListener() {}, documentElement: { style: { setProperty() {} } }, querySelector: () => null },
    addEventListener: (type, fn) => { (windowListeners.get(type) ?? windowListeners.set(type, []).get(type)).push(fn); },
    matchMedia: makeList,
    screen: { orientation },
    innerWidth: 420,
    innerHeight: 900,
    devicePixelRatio: 2,
  });
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-facts-dedup-'));
  try {
    copyFileSync(resolve(import.meta.dir, 'facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '../..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false;
      export const data = {}, Sounds = {}, Resources = [{ name: 'v', source: 'exactViewport' }], commits = [];
      export let refuseNext = false;
      export const setRefuseNext = v => { refuseNext = v; };
      export function R(r) { commits.at(-1).snapshot = data.reserved.exactViewport(null, null, r.name); }
      export const commit = (f, why) => { if (refuseNext) { refuseNext = false; return false; } commits.push({ why, snapshot: null }); f(); return true; };
      export const Refusal = Error, Kept = kind => 'exact.' + kind + '.', say = () => {};`);
    const { viewport } = await import(resolve(dir, 'facts.js'));
    const { commits, setRefuseNext } = await import(resolve(dir, 'rt.js'));
    viewport({ v: [['prefersColorScheme', 'prefersContrast', 'pointer', 'hover']] });

    // 1. Unchanged media notification and unchanged resize commit nothing.
    queries.get('(prefers-color-scheme: dark)').fire();
    for (const fn of windowListeners.get('resize') ?? []) fn();
    expect(commits).toHaveLength(0);

    // 2. Two queries flipping together commit once, and the single commit sees both new values.
    queries.get('(prefers-color-scheme: dark)').matches = true;
    queries.get('(prefers-contrast: more)').matches = true;
    queries.get('(prefers-color-scheme: dark)').fire();
    queries.get('(prefers-contrast: more)').fire();
    expect(commits).toHaveLength(1);
    expect(commits[0].snapshot).toEqual(['dark', 'more', 'fine', 'hover']);

    // 3. Pointer + hover flipping together also commit once.
    queries.get('(pointer: coarse)').matches = true;
    queries.get('(hover: none)').matches = true;
    queries.get('(pointer: coarse)').fire();
    queries.get('(hover: none)').fire();
    expect(commits).toHaveLength(2);
    expect(commits[1].snapshot).toEqual(['dark', 'more', 'coarse', 'none']);

    // 4. A refused commit does not advance lastFacts, so retrying commits once it succeeds.
    queries.get('(prefers-color-scheme: dark)').matches = false;
    setRefuseNext(true);
    queries.get('(prefers-color-scheme: dark)').fire();
    expect(commits).toHaveLength(2);
    queries.get('(prefers-color-scheme: dark)').fire();
    expect(commits).toHaveLength(3);
    expect(commits[2].snapshot).toEqual(['light', 'more', 'coarse', 'none']);
  } finally {
    for (const [key, descriptor] of prior) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});
