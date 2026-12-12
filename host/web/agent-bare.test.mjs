import { glueDeclarations, glueNode } from './tests/glue-fixture.mjs';
import { fixture, declaration } from './glue-fixture.mjs';
// @ref LLP 1104 D2 — the driver's shared layout names why the default is bare.
import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { sourceMapReader, render, identifyLayoutNodes } from '../../scripts/agent-inspect.mjs';
import { agentInput, textBaseline } from './agent-input.js';
import { viewChildren } from './navigation/lists.js';

test('the JS agent tree lists authored children but not a hatch part as a view', () => {
  const source = readFileSync(new URL('../web-js/agent.js', import.meta.url), 'utf8');
  const declaration = source.match(/^  const kids = .*;$/m)[0];
  const kids = vm.runInNewContext(`const flowed = () => false; ${declaration}; kids`, { viewChildren });
  const child = exact => ({ $exactTree: exact, hasAttribute: () => false });
  const authored = child(true), seal = child(false);
  const node = { getAttribute: name => name === 'data-hatch' ? 'badge' : null, hasAttribute: () => false, children: [authored, seal] };
  expect(kids(node)).toEqual([authored]);
  node.getAttribute = () => null;
  expect(kids(node)).toEqual([authored, seal]);
  node.hasAttribute = name => name === 'data-atoms';
  expect(kids(node)).toEqual([]);
});

for (const target of ['js', 'wasm']) test(`the ${target} frame tree URL keeps the src attribute's spelling`, () => {
  const f = fixture(), guest = [{ tag: 'h1', depth: 0, text: 'Deck' }];
  const frame = Object.assign(new f.HTMLIFrameElement(), {
    tagName: 'IFRAME', localName: 'iframe', dataset: { testid: 'deck-frame' },
    hasAttribute: () => false, matches: () => false,
    exactNavigation: { last: { url: 'https://exact.invalid/guest-navigation', loading: false } },
  });
  f.views.set(7, frame);
  f.iframeLoading = new Map([[frame, false]]);
  f.guestOutline = () => guest;
  let read;
  if (target === 'wasm') {
    vm.runInContext(declaration('tree'), f);
    f.ask = () => ({ roots: [7], nodes: [{ id: 7, type: 'WebView' }] });
    read = () => f.exact.agent({ op: 'tree' }).nodes[0];
  } else {
    const source = readFileSync(new URL('../web-js/agent.js', import.meta.url), 'utf8');
    Object.assign(f, { id: () => 7, type: () => 'WebView', loaded: new Map() });
    const record = glueNode(source, n => n.type === 'VariableDeclarator' && n.id.name === 'record' ? n : null);
    read = vm.runInContext(`${glueDeclarations(source, ['PROPS', 'SEMANTIC_TAGS'])}
const ${record}; () => record(views.get(7), 0);`, f);
  }
  const base = `https://exact.invalid/.exact/gen/${'a'.repeat(32)}/`;
  for (const source of ['/deck/index.html', './deck/index.html', `${base}deck/index.html`]) {
    frame.getAttribute = name => name === 'src' ? source : null;
    frame.src = new URL(source, base).href;
    if (target === 'js') f.loaded.set(frame, source);
    expect(read()).toMatchObject({ type: 'WebView', url: source, loading: false, guest,
      navigation: { url: 'https://exact.invalid/guest-navigation' } });
  }
});

test('the wasm tree keeps navigation props and reports an authored projection opt-out', () => {
  const f = fixture(), props = { semanticTag: 'header', testId: 'header' };
  const header = { isConnected: true, dataset: { exactSaid: 'appearance' } };
  f.views.set(2, header);
  f.getComputedStyle = () => ({ appearance: 'none' });
  f.ask = () => ({ roots: [1], nodes: [
    { id: 1, props: { navigationKey: 'home', navigationBar: 'none' }, children: [2] },
    { id: 2, parent: 1, props, children: [] },
  ] });
  vm.runInContext(declaration('tree'), f);
  const nodes = f.exact.agent({ op: 'tree' }).nodes;
  expect(nodes[0].props).toEqual({ navigationKey: 'home', navigationBar: 'none' });
  expect(nodes[1].props).toEqual(props);
  expect(nodes[1].style).toEqual({ appearance: { value: 'none', source: 'authored' } });
  // A browser's default appearance is no opt-out.
  delete header.dataset.exactSaid;
  expect(f.exact.agent({ op: 'tree' }).nodes[1].style).toBeUndefined();
});

test('wasm state supplies only live password editors to the runner', () => {
  const f = fixture();
  f.views.set(2, Object.assign(new f.HTMLInputElement(), { type: 'password', value: 'draft' }));
  f.views.set(3, Object.assign(new f.HTMLInputElement(), { type: 'password', value: '' }));
  f.views.set(4, Object.assign(new f.HTMLInputElement(), { type: 'text', value: 'visible' }));
  f.views.set(5, Object.assign(new f.HTMLTextAreaElement(), { type: 'password', value: 'area' }));
  f.views.set(6, Object.assign(new f.HTMLInputElement(), { type: 'password', value: 'x\ud800y' }));
  const requests = [];
  f.ask = request => { requests.push(request); return { slots: {} }; };
  expect(f.exact.agent({ op: 'state', passwords: ['forged'] })).toHaveProperty('slots');
  expect(requests).toEqual([{ op: 'state', passwords: ['draft', 'x\ufffdy'] }]);
});

// A matched request may carry a secret anywhere, so a plain read shows each fixture's count alone (#3518).
test('wasm state shows the request an answer fetch matched only to a revealed read', () => {
  const f = fixture();
  const plain = [{ prefix: 'https://api.test/login', method: 'POST', times: 1 }];
  const revealed = [{ ...plain[0], last: { headers: { 'x-api-key': 'kept' }, body: '{"password":"typed"}' } }];
  f.exact.faults = { fetchesJson: reveal => (reveal ? revealed : plain) };
  f.ask = () => ({ slots: {} });
  expect(f.exact.agent({ op: 'state' }).fetches).toEqual(plain);
  expect(f.exact.agent({ op: 'state', reveal: true }).fetches).toEqual(revealed);
});

test('layout joins a bare reason only to the matching plan site on every carrier', () => {
  const digest = 'a'.repeat(64), reader = sourceMapReader(null);
  const at = { file: '/app/app.contract', line: 4, col: 5, end_col: 11, component: 'App', chain: [], bindings: [] };
  reader.add({ digest, nodes: [{ ...at, bare_reason: 'background-color' }, at] });
  for (const host of ['web', 'macos', 'ios', 'linux', 'android', 'host', 'host-ios']) {
    const node = { id: 1, type: 'Pressable', site: 0, planDigest: digest, props: {}, epoch: 1, incarnation: 1 };
    reader.attach(node);
    const reply = { host, viewport: { w: 100, h: 100 }, clock: 0, nodes: [{ ...node, x: 0, y: 0, w: 50, h: 20 }] };
    expect(render('layout', reply)).toContain('Pressable · bare: `background-color`');
    reply.node = node;
    expect(render('layout', reply)).toContain('  bare: `background-color`');
    node.planDigest = 'b'.repeat(64);
    reader.attach(node);
    expect(node.bare_reason).toBeUndefined();
    expect(render('layout', { ...reply, nodes: [] })).not.toContain('bare:');
    node.planDigest = digest; node.site = 1;
    reader.attach(node);
    expect(node.bare_reason).toBeUndefined(); // Explicit none and native buttons have no default refusal.
    node.site = 0; delete node.planDigest;
    reader.attach(node);
    expect(node.bare_reason).toBeUndefined();
  }
});

test('an `:active` row lowered to the press paint carries its part and where it is written (LLP 1121 D8)', () => {
  const digest = 'c'.repeat(64), reader = sourceMapReader(null);
  const part = { file: '/app/app.contract', line: 6, col: 9, end_col: 20 };
  reader.add({ digest, nodes: [{ file: '/app/app.contract', line: 4, col: 5, end_col: 11, component: 'App', chain: [],
    bindings: [{ row: 'press_background_color', states: [{ state: 'active', origin: 'own', at: part }] }, { row: 'background_color', origin: 'own' }] }] });
  const node = { id: 1, type: 'Pressable', site: 0, planDigest: digest, props: {}, style: {
    press_background_color: { value: '#00f', source: 'authored' }, background_color: { value: '#fff', source: 'authored' } } };
  reader.attach(node);
  expect(node.style.press_background_color).toMatchObject({ origin: 'own', state: 'active', at: part });
  expect(node.style.background_color.state).toBeUndefined();
  // A conditional class's part says no place (either style's): its state still, and no `at`.
  const either = 'd'.repeat(64);
  reader.add({ digest: either, nodes: [{ file: '/app/app.contract', line: 4, col: 5, end_col: 11, component: 'App', chain: [],
    bindings: [{ row: 'press_background_color', states: [{ state: 'active', origin: 'class:A/B' }] }] }] });
  const other = { id: 2, type: 'Pressable', site: 0, planDigest: either, props: {}, style: { press_background_color: { value: '#00f', source: 'authored' } } };
  reader.attach(other);
  expect(other.style.press_background_color).toMatchObject({ origin: 'class:A/B', state: 'active' });
  expect(other.style.press_background_color.at).toBeUndefined();
});

test('malformed bare metadata cannot supply a reason', () => {
  const digest = 'a'.repeat(64), reader = sourceMapReader(null);
  const at = { file: '/app/app.contract', line: 4, col: 5, end_col: 11, component: 'App', chain: [], bindings: [] };
  for (const bare_reason of [null, 17, {}, '', 'x'.repeat(1025)]) {
    reader.add({ digest, nodes: [{ ...at, bare_reason }] });
    const node = { id: 1, site: 0, planDigest: digest, bare_reason: 'old' };
    reader.attach(node);
    expect(node.bare_reason).toBeUndefined();
  }
});


test("a listing does not attach the next settlement's reason to old geometry", () => {
  const calls = [], maps = { attach: node => calls.push(node.site) };
  const layout = { epoch: 1, incarnation: 1, nodes: [{ id: 4 }] };
  const tree = { epoch: 2, incarnation: 1, planDigest: 'a'.repeat(64), nodes: [{ id: 4, site: 9, type: 'Pressable', props: { testId: 'action' } }] };
  identifyLayoutNodes(layout, tree, maps);
  expect(calls).toEqual([]);
  tree.epoch = 1; tree.incarnation = 2;
  identifyLayoutNodes(layout, tree, maps);
  expect(calls).toEqual([]);
  tree.incarnation = 1;
  identifyLayoutNodes(layout, tree, maps);
  expect(calls).toEqual([9]);
  expect(layout.nodes[0].planDigest).toBe(tree.planDigest);
});

test('driver deadlines release their timer on success, rejection and timeout', async () => {
  // (The driver's carrier, scripts/agent-wire.mjs since 416f51f1f4.)
  const driver = readFileSync(new URL('../../scripts/agent-wire.mjs', import.meta.url), 'utf8');
  const implementation = driver.match(/async function waitAtMost\([^]*?\n\}/)[0];
  const timers = new Set();
  const wait = vm.runInNewContext(`(${implementation})`, {
    setTimeout(callback) { timers.add(callback); return callback; },
    clearTimeout(callback) { timers.delete(callback); },
  });
  expect(await wait(Promise.resolve('ready'), 20000)).toBe('ready');
  expect(timers.size).toBe(0);
  const failed = new Error('app exited');
  await expect(wait(Promise.reject(failed), 20000)).rejects.toBe(failed);
  expect(timers.size).toBe(0);
  const pending = new Promise(() => {});
  const closed = wait(pending, 2000);
  expect(timers.size).toBe(1);
  [...timers][0]();
  expect(await closed).toBeUndefined();
  expect(timers.size).toBe(0);
  const late = wait(pending, 20000, () => { throw failed; });
  [...timers][0]();
  await expect(late).rejects.toBe(failed);
  expect(timers.size).toBe(0);
});

// Agent input/geometry stays outside the two-module first-paint graph. Its
// first request waits once; readiness leaves subsequent reads synchronous.
test('the wasm agent loads its input helpers once and keeps settled reads synchronous', async () => {
  const source = readFileSync(new URL('./wasm/agent.js', import.meta.url), 'utf8');
  const declaration = name => glueDeclarations(source, [name]);
  const loads = [];
  const input = Promise.withResolvers();
  const context = vm.createContext({
    host: {}, stageLoaded: () => true, agentMode: true, gpuInPlay: () => false, agentNow: request => ({ op: request.op }),
    loadAfterPaint: (file, exported) => {
      loads.push([file, exported]);
      return exported === 'agentInput' ? input.promise : Promise.reject(new Error(`unavailable module: ${file}`));
    },
  });
  vm.runInContext(`let guestOutline, guestTap, guestType, reveal, backButton, viewBox, layoutBoxes, scrollRange, agentInputLoading;
${declaration('agentInputReady')}
${declaration('agent')}
this.agent = agent; this.ready = agentInputReady;`, context);
  const ready = context.ready(), first = context.agent({ op: 'tree' });
  expect(typeof first.then).toBe('function');
  input.resolve({ ...agentInput, watchGlides() {} });
  await Promise.all([ready, first]);
  expect(context.host.textBaseline).toBe(textBaseline);
  expect(await first).toEqual({ op: 'tree' });
  expect(context.agent({ op: 'layout' })).toEqual({ op: 'layout' });
  expect(loads).toEqual([['./agent-input.js', 'agentInput']]);
});

test('the wasm agent state masks host-appended window.title and storage.store against live passwords', () => {
  const f = fixture();
  f.views.set(2, Object.assign(new f.HTMLInputElement(), { type: 'password', value: 'hunter2' }));
  f.views.set(3, Object.assign(new f.HTMLInputElement(), { type: 'password', value: 'pass', exactValue: 'pa\nss' }));
  f.document.title = 'hunter2';
  f.location.href = 'http://127.0.0.1/?storage=pass';
  f.performance.getEntriesByType = () => [{ name: 'http://127.0.0.1/?storage=pass' }];
  f.ask = () => ({ slots: {} });

  const masked = f.exact.agent({ op: 'state' });
  expect(masked.window.title).toBe('•••');
  expect(masked.storage.store).toBe('•••');

  const revealed = f.exact.agent({ op: 'state', reveal: true });
  expect(revealed.window.title).toBe('hunter2');
  expect(revealed.storage.store).toBe('pass');

  f.document.title = 'visible';
  f.location.href = 'http://127.0.0.1/?storage=scratch';
  f.performance.getEntriesByType = () => [{ name: 'http://127.0.0.1/?storage=scratch' }];
  const plain = f.exact.agent({ op: 'state' });
  expect(plain.window.title).toBe('visible');
  expect(plain.storage.store).toBe('scratch');
});
