import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { test as bunTest, expect } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { open } from '../../scripts/agent.mjs';
import { perfDelta } from '../../scripts/agent-inspect.mjs';
import { browserMissing } from '../../scripts/agent-playwright.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });
const test = need('chrome', chromium().unavailable, { test: bunTest });

function runtimeServer(development = false, names = [[], [], []], types = [[], [], []], map = null) {
  const bytes = JSON.stringify(map);
  return Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/favicon.ico') { return new Response(null, { status: 204 }); }
    if (path === '/exact.json') return Response.json({ plan: { sha256: map?.digest }, dev: { sourceMap: {
      url: '/app.plan.map.json', bytes: Buffer.byteLength(bytes), sha256: createHash('sha256').update(bytes).digest('hex') } } });
    if (path === '/app.plan.map.json') return new Response(bytes);
    if (path.endsWith('/names.js')) { return new Response(`export default ${JSON.stringify(names)}; export const types = ${JSON.stringify(types)}, sourceTypes = {};`, { headers: { 'content-type': 'text/javascript' } }); }
    if (path === '/') { return new Response('<div id="exact-root" data-boot-ms="0"></div><script>globalThis.exact = {};</script>', { headers: { 'content-type': 'text/html' } }); }
    const local = new URL('../..' + path, import.meta.url), file = existsSync(local) ? local : new URL('../web/' + path.split('/').pop(), import.meta.url);
    if (path.endsWith('/rt.js') && development) { return new Response(readFileSync(file, 'utf8').replace('const DEVELOPMENT_STORE = null;', 'const DEVELOPMENT_STORE = "fixture";'), { headers: { 'content-type': 'text/javascript' } }); }
    return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
  } });
}

for (const engine of ['chromium', 'firefox', 'webkit']) {
  need(engine, await browserMissing(engine))(`the JS agent confirms canvas focus before browser keys (${engine})`, async () => {
    const server = runtimeServer();
    let session;
    try {
      session = await open({ host: 'web', browser: engine === 'chromium' ? 'chrome' : engine, url: server.url.href });
      await session.carrier.evaluate(async () => {
        globalThis.__exactRender = true;
        const rt = await import('/host/web-js/rt.js'), { install } = await import('/host/web-js/agent.js');
        rt.clock.agent = true;
        rt.mount(() => {});
        const canvas = document.createElement('canvas');
        canvas.tabIndex = 0;
        document.getElementById('exact-root').append(canvas);
        globalThis.keys = [];
        canvas.onkeydown = e => keys.push([e.key, e.isTrusted]);
        Object.assign(exact, { clock: rt.clock, After: rt.After, views: new Map([[1, canvas]]),
          viewId: el => el === canvas ? 1 : null, gpu: { wantsInput: id => id === 1 } });
        install(exact);
      });
      expect((await session.carrier.input(1, 'key', { key: 'ArrowLeft' })).delivery).toBe('platform');
      expect(await session.carrier.evaluate('keys')).toEqual([['ArrowLeft', true]]);
      await session.carrier.evaluate(() => { const canvas = exact.views.get(1); canvas.blur(); canvas.inert = true; });
      await expect(session.carrier.input(1, 'key', { key: 'ArrowRight' })).rejects.toThrow('view 1 could not take focus');
      expect(await session.carrier.evaluate('keys')).toEqual([['ArrowLeft', true]]);
    } finally { await session?.close(); server.stop(true); }
  }, 30000);
}

test('agent diagnostics distinguish list members through reordering, removal and recovery', async () => {
  const location = { file: 'app.contract', line: 7, col: 3, end_col: 8, component: 'App' };
  const map = { digest: 'ab'.repeat(32), nodes: [], resources: { items: location, single: { ...location, line: 8 } } };
  const server = runtimeServer(true, [[], [], ['items', 'single']], [[], [], [['[', 's'], 's']], map);
  let browser;
  try {
    browser = await open({ host: 'web', url: server.url.href });
    const { evaluate } = browser.carrier;
    await evaluate(async () => {
      globalThis.__exactRender = true;
      const rt = await import('/host/web-js/rt.js'), { resEach } = await import('/host/web-js/each.js');
      const { install } = await import('/host/web-js/agent.js');
      const ids = rt.sig(['current', 'retained', 'failed', 'pending']), completions = new Map();
      rt.clock.agent = true;
      rt.data.answer = (source, args) => {
        const completion = Promise.withResolvers();
        completions.set(args[0] ?? source, completion);
        return { promise: completion.promise };
      };
      let items, single;
      rt.mount(root => {
        items = resEach('items', 'item', ids, x => x, x => [x], '[s', 's', '');
        single = rt.res('single', 'single', () => [], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => items().join(',') + single() });
      });
      const exact = globalThis.exact;
      Object.assign(exact, { plan: 'ab'.repeat(32), clock: rt.clock, After: rt.After, views: rt.Views, viewId: rt.viewId,
        resources: rt.Resources, mutations: rt.Mutations, state: [[], [], [items, single]] });
      install(exact);
      window.fixture = { rt, ids, items, completions,
        change: value => rt.commit(() => rt.W(ids, value)),
        finish: (key, error) => {
          const completion = completions.get(key); completions.delete(key);
          if (error) completion.reject(new Error(error)); else completion.resolve(key + ' answer');
          return completion.promise.catch(() => {});
        },
        pending: () => rt.Resources.filter(r => r.ticket).map(r => r.asked[0] ?? r.name) };
    });
    const state = () => browser.state();
    const finish = async (key, error = null) => {
      await evaluate(`fixture.finish(${JSON.stringify(key)}, ${JSON.stringify(error)})`);
      expect(await evaluate(() => fixture.pending())).not.toContain(key);
    };
    await finish('current');
    await finish('retained');
    await evaluate(() => fixture.rt.commit(() => fixture.rt.R(fixture.items)));
    await finish('current');
    await finish('retained', 'retained error');
    await finish('failed', 'fallback error');
    await finish('single', 'singleton error');
    const before = await state(), statuses = Object.entries(before.resourceStatus);
    expect(statuses).toHaveLength(5);
    for (const [key, status] of statuses) expect(status.declaration).toEqual({
      status: 'compatible', digest: map.digest, ...(key === 'single' ? map.resources.single : location) });
    const keyFor = test => statuses.find(([, status]) => status.resource === 0 && test(status))?.[0];
    const current = keyFor(s => s.displayed === 'current'), retained = keyFor(s => s.displayed === 'retained');
    const failed = keyFor(s => s.displayed === 'fallback' && !s.pending), pending = keyFor(s => s.pending);
    expect(new Set([current, retained, failed, pending]).size).toBe(4);
    expect([current, retained, failed, pending].every(k => typeof k === 'string' && k.startsWith('items['))).toBe(true);
    expect(before.failed).toEqual({ [retained]: 'retained error', [failed]: 'fallback error', single: 'singleton error' });
    expect(before.failures).toEqual(Object.fromEntries([retained, failed, 'single'].map(k => [k, { count: 1, first: 0, last: 0 }])));
    expect(before.resourceStatus.single).toMatchObject({ resource: 1, source: 'single', displayed: 'fallback', pending: false });
    const perfBefore = await browser.perf();
    expect(perfBefore.resources.find(r => r.name === 'single')).toEqual({ name: 'single', asked: 1 });
    expect(perfBefore.resources.filter(r => r.name === 'items').map(r => r.member).sort()).toEqual([current, retained, failed, pending].sort());
    await evaluate(() => fixture.change(['pending', 'failed', 'retained', 'current', 'failed']));
    const reordered = await state();
    expect(reordered.resourceStatus).toEqual(before.resourceStatus);
    expect(reordered.failed).toEqual(before.failed);
    expect(reordered.failures).toEqual(before.failures);
    expect(perfDelta(perfBefore, await browser.perf()).resources).toEqual([]);
    await evaluate(() => fixture.change(['pending', 'retained', 'current', 'new']));
    const removed = await state();
    expect(removed.resourceStatus[failed]).toBeUndefined();
    expect(removed.failed[failed]).toBeUndefined();
    expect(removed.failures[failed]).toBeUndefined();
    for (const k of [current, retained, pending, 'single']) expect(removed.resourceStatus[k]).toEqual(before.resourceStatus[k]);
    expect(Object.keys(removed.resourceStatus)).toHaveLength(5);
    const perfRemoved = await browser.perf();
    expect(perfRemoved.resources.some(r => r.member === failed)).toBe(false);
    expect(perfDelta(perfBefore, perfRemoved).resources).toEqual([
      { name: 'items', member: Object.keys(removed.resourceStatus).find(k => !before.resourceStatus[k]), asked: 1 },
    ]);
    await finish('new', 'new member error');
    expect(Object.values((await state()).failed).sort()).toEqual(['new member error', 'retained error', 'singleton error']);
    await evaluate(() => fixture.rt.commit(() => fixture.rt.R(fixture.items)));
    await finish('retained');
    const recovered = await state();
    expect(recovered.resourceStatus[retained]).toMatchObject({ resource: 0, displayed: 'current', pending: false });
    expect(recovered.failed[retained]).toBeUndefined();
    expect(recovered.failures[retained]).toEqual(before.failures[retained]);
    const perfRecovered = await browser.perf();
    await evaluate(() => fixture.rt.commit(() => fixture.items.r.members().find(r => r.asked[0] === 'current').force()));
    await finish('current');
    expect(perfDelta(perfRecovered, await browser.perf()).resources).toEqual([{ name: 'items', member: current, asked: 1 }]);
    await evaluate(() => fixture.change([]));
    const empty = await state();
    expect(empty.resourceStatus).toEqual({ single: before.resourceStatus.single });
    expect(empty.failed).toEqual({ single: 'singleton error' });
    expect(empty.failures).toEqual({ single: before.failures.single });
    // A list member added, asked, and removed inside one perf window still counts its ask.
    const perfBeforeEphemeral = await browser.perf();
    await evaluate(() => fixture.change(['ephemeral']));
    await finish('ephemeral');
    await evaluate(() => fixture.change([]));
    expect(perfDelta(perfBeforeEphemeral, await browser.perf()).resources).toEqual([{ name: 'items', asked: 1 }]);
  } finally { await browser?.close(); server.stop(true); }
}, 30000);

test.each(['resource', 'svg'])('departed %s scopes release their memo closures', async kind => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async kind => {
      globalThis.__exactRender = true;
      const rt = await import('/host/web-js/rt.js');
      const { resEach } = await import('/host/web-js/each.js');
      const { svgGeometry } = await import('/host/web-js/svg-transform.js');
      const ids = rt.sig([0]), width = rt.sig(4), refs = [];
      rt.clock.agent = true;
      rt.data.answer = (_, [id]) => ({ v: String(id).padEnd(1024, 'x') });
      let items;
      rt.mount(root => {
        if (kind === 'resource') items = resEach('items', 'item', ids, x => x, x => [x], '[s', 's', '');
        else rt.each(root, ids, id => id(), parent => {
          const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
          parent.append(svg);
          const held = { svg };
          refs.push(new WeakRef(held));
          svgGeometry(svg, 'x', () => (held.svg.localName === 'svg' ? width() : 0));
        });
      });
      const remember = () => { if (items) refs.push(new WeakRef(items.r.members()[0])); };
      remember();
      for (let i = 1; i <= 40; i++) {
        rt.commit(() => rt.W(ids, [i]));
        remember();
      }
      rt.commit(() => rt.W(width, 9));
      window.fixture = { rt, ids, refs, items };
    }, kind);
    expect(await page.evaluate(kind => kind === 'resource'
      ? fixture.items().map(v => v.slice(0, 2))
      : [...document.querySelectorAll('svg')].map(e => e.getAttribute('x')), kind))
      .toEqual(kind === 'resource' ? ['40'] : ['9']);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('HeapProfiler.collectGarbage');
    expect(await page.evaluate(() => fixture.refs.filter(r => r.deref()).length)).toBe(1);
    await page.evaluate(() => fixture.rt.commit(() => fixture.rt.W(fixture.ids, [])));
    // The next commit releases the previous commit's completion callbacks.
    await page.evaluate(() => fixture.rt.commit(() => {}));
    await cdp.send('HeapProfiler.collectGarbage');
    expect(await page.evaluate(() => fixture.refs.filter(r => r.deref()).length)).toBe(0);
  } finally { await browser.close(); server.stop(true); }
});

test.each(['message', 'beforeunload', 'midimessage'])('%s registrations end with their scope', async kind => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async kind => {
      const rt = await import('/host/web-js/rt.js');
      rt.clock.agent = true;
      const { commitGuestOrigin } = await import('/host/web-js/navigation.js');
      const listeners = new Set(), add = window.addEventListener, remove = window.removeEventListener;
      window.addEventListener = function(type, f, options) {
        if (type === kind) listeners.add(f);
        return add.call(this, type, f, options);
      };
      window.removeEventListener = function(type, f, options) {
        if (type === kind) listeners.delete(f);
        return remove.call(this, type, f, options);
      };
      const bind = { message: rt.onMessage, beforeunload: rt.onUnload, midimessage: rt.onMIDI }[kind];
      const size = () => kind === 'midimessage' ? rt.Sounds.midi.size : listeners.size;
      let heard = 0, el, live;
      for (let i = 0; i < 41; i++) {
        if (live) rt.end(live);
        el = document.createElement(kind === 'message' ? 'iframe' : 'div');
        if (kind === 'message') el.setAttribute('sandbox', 'allow-scripts');
        document.body.append(el);
        if (kind === 'message') commitGuestOrigin(el);
        live = rt.scope(() => rt.on(el, kind, () => heard++, bind));
      }
      const mounted = size();
      if (kind === 'message') window.dispatchEvent(new MessageEvent(kind, { source: el.contentWindow, origin: 'null', data: 'hello' }));
      else if (kind === 'beforeunload') window.dispatchEvent(new Event(kind));
      else for (const [, f] of rt.Sounds.midi) f(['input', [144, 60, 127], 0, -1]);
      rt.end(live);
      // Exit presentation may keep the DOM connected after its scope ends.
      return { mounted, ended: size(), heard, connected: el.isConnected };
    }, kind);
    expect(result).toEqual({ mounted: 1, ended: 0, heard: 1, connected: true });
  } finally { await browser.close(); server.stop(true); }
});

test.each([true, false])('writes over list members retire independently (overlay: %s)', async overlay => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async overlay => {
      globalThis.__exactRender = true;
      const rt = await import('/host/web-js/rt.js'), { resEach } = await import('/host/web-js/each.js');
      const { answers } = await import('/host/web-js/checkpoint.js');
      const urls = rt.sig(['a', 'b']), saved = rt.sig(null), refusing = rt.sig(false), completions = [], overlaid = [];
      const options = { later: false, keep: false, showLanded: false };
      rt.clock.agent = true;
      rt.data.answer = (source, args) => source === 'look' && !options.later ? { v: 'server' }
        : { promise: new Promise(resolve => completions.push({ key: source === 'save' ? 'save' : args[0], resolve })) };
      rt.data.overlay = !overlay ? undefined : (_, args, answer, writes) => {
        overlaid.push(args[0]);
        const keep = writes.filter(w => options.keep && args[0] === 'b' && w.answered).map(w => w.id);
        return { value: options.showLanded || keep.length || writes.some(w => !w.answered) ? 'writing' : answer, keep };
      };
      let got, one, mutation;
      rt.mount(root => {
        got = resEach('got', 'look', urls, x => x, x => [x], '[s', 's', '');
        one = rt.res('one', 'look', () => ['z'], undefined, undefined, 's', '');
        mutation = rt.mut('saved', saved, [got, one], 'b');
        rt.memo(() => { if (refusing()) throw new rt.Refusal('refused removal'); });
        rt.hd(root, { headTitle: () => got().join(',') + one() });
      });
      window.fixture = { rt, got, options, overlaid, completions,
        snapshot: () => JSON.parse(answers([got, one], [['[', 's'], 's'], {}).answers),
        save: () => rt.commit(() => rt.M(mutation, 'save', [])),
        change: value => rt.commit(() => rt.W(urls, value)),
        refuse: value => rt.commit(() => { rt.W(urls, value); rt.W(refusing, true); }),
        finish: key => {
          const ticket = key === 'save' ? mutation.ticket : rt.Resources.find(r => r.ticket?.args[0] === key).ticket;
          const i = completions.findLastIndex(c => c.key === key);
          completions.splice(i, 1)[0].resolve(key === 'save' ? true : 'fresh');
          return ticket.id;
        },
        state: () => ({ got: got(), one: one(), writes: rt.writeRecords().length }) };
    }, overlay);
    const finish = async key => {
      const ticket = await page.evaluate(key => fixture.finish(key), key);
      await page.waitForFunction(ticket => [...fixture.rt.Resources, ...fixture.rt.Mutations].every(r => r.ticket?.id !== ticket), ticket);
    };
    // Each element's answer, never what a write shows
    const checkpoint = [['got', 'look', ['a'], 'server'], ['got', 'look', ['b'], 'server'], ['one', 'look', ['z'], 'server']];
    for (const showLanded of [false, true, false]) {
      await page.evaluate(showLanded => { fixture.options.showLanded = showLanded; fixture.overlaid.length = 0; fixture.save(); }, showLanded);
      const shown = overlay ? 'writing' : 'server';
      expect(await page.evaluate(() => fixture.state())).toEqual({ got: [shown, shown], one: shown, writes: 1 });
      expect(await page.evaluate(() => fixture.snapshot())).toEqual(checkpoint);
      expect(await page.evaluate(() => fixture.overlaid.sort())).toEqual(overlay ? ['a', 'b', 'z'] : []);
      expect(await page.evaluate(() => fixture.completions.map(c => c.key))).toEqual(['save']);
      await finish('save');
      const settled = overlay && showLanded ? 'writing' : 'server';
      expect(await page.evaluate(() => fixture.state())).toEqual({ got: [settled, settled], one: settled, writes: 0 });
      expect(await page.evaluate(() => fixture.snapshot())).toEqual(checkpoint);
    }
    if (!overlay) return;
    await page.evaluate(() => {
      fixture.options.later = fixture.options.keep = true;
      fixture.save(); fixture.change(['b', 'a', 'c', 'b']);
    });
    await finish('c');
    expect(await page.evaluate(() => fixture.snapshot())).toEqual([
      ['got', 'look', ['b'], 'server'], ['got', 'look', ['a'], 'server'], ['got', 'look', ['c'], 'fresh'], ['one', 'look', ['z'], 'server'],
    ]);
    await finish('save');
    await finish('a');
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['writing', 'fresh', 'writing', 'writing'], one: 'writing', writes: 1 });
    await finish('b');
    await finish('c');
    await finish('z');
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['writing', 'fresh', 'fresh', 'writing'], one: 'fresh', writes: 1 });
    expect(await page.evaluate(() => fixture.refuse(['b', 'd']))).toBe(false);
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['writing', 'fresh', 'fresh', 'writing'], one: 'fresh', writes: 1 });
    await page.evaluate(() => fixture.change(['b', 'd']));
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['writing', 'writing'], one: 'fresh', writes: 1 });
    await finish('d');
    expect(await page.evaluate(() => fixture.refuse([]))).toBe(false);
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['writing', 'fresh'], one: 'fresh', writes: 1 });
    await page.evaluate(() => fixture.change(['d']));
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: ['fresh'], one: 'fresh', writes: 0 });
    await page.evaluate(() => { fixture.change([]); fixture.options.later = false; fixture.save(); });
    await finish('save');
    expect(await page.evaluate(() => fixture.state())).toEqual({ got: [], one: 'server', writes: 0 });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// The page answered the first elements of `[1, 2, 3, 1]` and `title`; `readers` holds the first element's answer and
// `title`'s. Each row gives the requests at boot, what each place of the list shows, and the elements' answers written
// back by id.
test.each([
  ['with no arguments, the third takes the first\'s', { withArgs: false }, [],
    ['rendered 1', 'rendered 2', 'rendered 1', 'rendered 1'], [[1, 'rendered 1'], [2, 'rendered 2'], [3, 'rendered 1']]],
  ['with arguments, the third asks', {}, [['item', [3]]],
    ['rendered 1', 'rendered 2', '', 'rendered 1'], [[1, 'rendered 1'], [2, 'rendered 2']]],
  ['under another source, each asks', { source: 'other' }, [['item', [1]], ['item', [2]], ['item', [3]]],
    ['', '', '', ''], []],
  ['on a device whose store holds the app\'s own entries, those that read the store ask too', { store: true }, [['item', [1]], ['item', [3]], ['title', []]],
    ['rendered 1', 'rendered 2', '', 'rendered 1'], [[1, 'rendered 1'], [2, 'rendered 2']]],
])('list elements start from their page answers at their arguments: %s', async (_label, { withArgs = true, source = 'item', store = false }, requests, shown, written) => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const boot = await page.evaluate(async ([withArgs, source, store]) => {
      globalThis.__exactRender = true;
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.checkpoint';
      cp.textContent = JSON.stringify({ location: '/', answers: [
        ['items', source, withArgs ? [1] : [], { r: ['rendered 1'] }],
        ['items', source, withArgs ? [2] : [], { r: ['rendered 2'] }],
        ['title', 'title', [], 'Hello'],
      ], pending: [], readers: [0, 2] });
      document.head.append(cp);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const rt = await import('/host/web-js/rt.js'), { resEach } = await import('/host/web-js/each.js');
      const { answers } = await import('/host/web-js/checkpoint.js');
      const requests = [];
      rt.data.answer = (source, args) => {
        requests.push([source, args]);
        return { promise: new Promise(() => {}) };
      };
      // A declared resource is made before `mount`, as an app's body makes it, and a list's elements in the boot
      const title = rt.res('title', 'title', () => [], undefined, undefined, 's', '');
      // Put the device's own entry in the store here, where `mount` loads it on a device: this page runs as a render,
      // whose `Store.load` reads nothing
      if (store) {
        rt.Store.map.set('token', 'ada');
      }
      let items;
      rt.mount(root => {
        items = resEach('items', 'item', () => [1, 2, 3, 1], x => x, x => withArgs ? [x] : [], '[{s}', '{s}', ['']);
        rt.hd(root, { headTitle: () => title() + items().map(row => row[0]).join(',') });
      });
      // The page's answers as a render writes them
      const written = JSON.parse(answers([items, title], [['[', { text: 's' }], 's'], {}).answers);
      return { requests: requests.map(request => JSON.stringify(request)).sort(), items: items(), title: title(), answers: written };
    }, [withArgs, source, store]);
    const element = ([id, value]) => ['items', 'item', withArgs ? [id] : [], { r: [value] }];
    expect(boot).toEqual({
      requests: requests.map(request => JSON.stringify(request)).sort(), items: shown.map(text => [text]), title: 'Hello',
      answers: [...written.map(element), ['title', 'title', [], 'Hello']],
    });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// LLP 1048.000 D6 — a page rendered at another location seeds no answer: its resource asks, showing its placeholder
test('a page rendered at another location seeds no answer and journals that it renders fresh', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const boot = await page.evaluate(async () => {
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.checkpoint';
      cp.textContent = JSON.stringify({ location: '/elsewhere', answers: [['title', 'title', [], 'Hello']], pending: [], readers: [] });
      document.head.append(cp);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const rt = await import('/host/web-js/rt.js');
      const requests = [];
      rt.data.answer = (source, args) => {
        requests.push([source, args]);
        return { promise: new Promise(() => {}) };
      };
      const title = rt.res('title', 'title', () => [], undefined, undefined, 's', '');
      rt.mount(root => rt.hd(root, { headTitle: () => title() }));
      return { requests, title: title(), journal: rt.journal.filter(l => / document: | adopted the document$/.test(l)).map(l => l.slice(l.indexOf(' ') + 1)) };
    });
    expect(boot).toEqual({ requests: [['title', []]], title: '', journal: ['document: rendered at /elsewhere, not /; rendering fresh'] });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// LLP 1048.001 D5 — what the reader did before the runtime ran reaches the same elements, and is dropped and journaled
// where they are gone: here the page's own, cleared as it was rendered at another location.
test('an early input whose element is gone is dropped and journaled', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const boot = await page.evaluate(async () => {
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.checkpoint';
      cp.textContent = JSON.stringify({ location: '/elsewhere', answers: [], pending: [] });
      document.head.append(cp);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const root = document.getElementById('exact-root') ?? document.body.appendChild(Object.assign(document.createElement('div'), { id: 'exact-root' }));
      const gone = root.appendChild(document.createElement('button')), kept = document.body.appendChild(document.createElement('button'));
      const clicks = [];
      for (const [name, e] of [['gone', gone], ['kept', kept]]) e.addEventListener('click', () => clicks.push(name));
      globalThis.exact = { taps: () => [gone, kept].map(target => ({ type: 'click', target })) };
      const rt = await import('/host/web-js/rt.js');
      rt.mount(root => rt.hd(root, { headTitle: () => '' }));
      return { clicks, journal: rt.journal.filter(l => / early /.test(l)).map(l => l.slice(l.indexOf(' ') + 1)) };
    });
    expect(boot).toEqual({ clicks: ['kept'], journal: ['document: an early click was dropped (its element is gone)'] });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A resource asked again at other arguments keeps its earlier answer while the request is pending, and that request's
// ticket puts the answer in `open`, so the reader's page shows it and asks again
test('a render lists an answer whose request is still pending for the reader\'s page to ask again', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const written = await page.evaluate(async () => {
      globalThis.__exactRender = true;
      const rt = await import('/host/web-js/rt.js'), { answers } = await import('/host/web-js/checkpoint.js');
      const at = rt.sig('a');
      rt.data.answer = (source, [u]) => u === 'a' ? { v: 'first' } : { promise: new Promise(() => {}) };
      let x;
      rt.mount(root => {
        x = rt.res('x', 'x', () => [at()], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => x() });
      });
      rt.commit(() => rt.W(at, 'b'));
      const { answers: text, open } = answers([x], ['s'], {});
      return { answers: JSON.parse(text), open, pending: x.p() };
    });
    expect(written).toEqual({ answers: [['x', 'x', ['a'], 'first']], open: [0], pending: true });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A dev reload carries the developer's own settled answers, not a page's, so the runtime does not ask one again at
// boot though it read the store and the store holds the app's own entries: the store rule at boot applies only to a
// page's answers, as in the runner
test('a dev reload\'s carried answer that read the store is not asked again at boot', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const boot = await page.evaluate(async () => {
      globalThis.__exactRender = true;
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.dev-checkpoint';
      cp.textContent = JSON.stringify({ time: 0, answers: [['title', 'title', [], 'Hello', 's', true]] });
      document.head.append(cp);
      const rt = await import('/host/web-js/rt.js'), { devResource } = await import('/host/web-js/checkpoint.js');
      const requests = [];
      rt.data.answer = (source, args) => {
        requests.push([source, args]);
        return { promise: new Promise(() => {}) };
      };
      const title = devResource('title', 'title', () => [], undefined, undefined, 's', '', 's');
      // Put the device's own entry in the store, as in the page tests above
      rt.Store.map.set('token', 'ada');
      rt.mount(root => rt.hd(root, { headTitle: () => title() }));
      return { requests, title: title(), store: title.r.store };
    });
    expect(boot).toEqual({ requests: [], title: 'Hello', store: true });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A child's state used outside every region has no value until the boot's commit starts it (rt.js `late`, LLP 1017.000
// P4c); on a development page a value the last reload carried wins, and the initializer does not run (checkpoint.js
// `devLate`, as the runner's `init_slot`).
test('a late slot starts as the boot\'s commit starts, and a reload\'s carried value wins over its initializer', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const boot = await page.evaluate(async () => {
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.dev-checkpoint';
      cp.textContent = JSON.stringify({ time: 0, answers: [], slots: [['kept', 'string', 'carried']] });
      document.head.append(cp);
      const rt = await import('/host/web-js/rt.js'), { devLate } = await import('/host/web-js/checkpoint.js');
      const ran = [];
      const kept = devLate('kept', () => { ran.push('kept'); return 'initial'; }, 's', 'string');
      const fresh = rt.late(() => { ran.push('fresh'); return 'started'; }, 's', 'fresh');
      const before = [kept(), fresh() ?? 'unstarted'];
      rt.mount(root => rt.hd(root, { headTitle: () => kept() + ' ' + fresh() }));
      return { before, after: [kept(), fresh()], ran };
    });
    expect(boot).toEqual({ before: ['carried', 'unstarted'], after: ['carried', 'started'], ran: ['fresh'] });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test('resource observations keep request provenance through switching, failure, rollback and recovery', async () => {
  for (const development of [true, false]) {
    const server = runtimeServer(development);
    const browser = await suiteBrowser(), page = await browser.newPage();
    try {
      await page.goto(server.url.href);
      await page.evaluate(async () => {
        const rt = await import('/host/web-js/rt.js'), owner = rt.sig('A'), completions = [];
        rt.clock.agent = true;
        rt.data.answer = () => ({ promise: new Promise(resolve => completions.push(resolve)) });
        const feed = rt.res('feed', 'feed', () => [owner()], undefined, undefined, 's', 'empty');
        window.fixture = { rt, owner, feed, completions,
          inspect: () => feed.r.observation?.(0),
          pick: v => rt.commit(() => rt.W(owner, v)),
          refresh: () => rt.commit(() => rt.R(feed)),
          finish: (i, value) => completions[i](value) };
        rt.commit(() => {});
      });
      const inspect = () => page.evaluate(() => fixture.inspect());
      const finish = async (index, value) => {
        await page.evaluate(([i, v]) => fixture.finish(i, v), [index, value]);
        await page.waitForFunction(() => fixture.rt.inflight.n === 0);
      };
      if (development) expect(await inspect()).toMatchObject({ displayed: 'fallback', pending: true, argumentsEqual: null });
      else expect(await inspect()).toBeUndefined();
      await finish(0, 'A rows');
      const first = await inspect();
      if (development) expect(first).toMatchObject({ displayed: 'current', pending: false, argumentsEqual: true });
      await page.evaluate(() => fixture.pick('B'));
      if (development) expect(await inspect()).toMatchObject({ displayed: 'retained', pending: true, argumentsEqual: false, displayedGeneration: first.displayedGeneration });
      await finish(1, 42);
      if (development) {
        expect(await inspect()).toMatchObject({ displayed: 'retained', pending: false, argumentsEqual: false });
        expect(await page.evaluate(() => fixture.feed.r.failures.count)).toBe(1);
      }
      await page.evaluate(() => fixture.pick('A'));
      if (development) expect(await inspect()).toMatchObject({ displayed: 'retained', pending: false, argumentsEqual: true });
      await page.evaluate(() => fixture.refresh());
      await finish(2, 'A fresh rows');
      const recovered = await inspect();
      if (development) expect(recovered.displayed).toBe('current');
      await page.evaluate(() => fixture.refresh());
      await finish(3, 42);
      if (development) {
        expect(await inspect()).toMatchObject({ displayed: 'retained', argumentsEqual: true, lastSuccessfulGeneration: recovered.displayedGeneration });
        expect(await page.evaluate(() => fixture.feed.r.failures.count)).toBe(2);
      }
      const before = await inspect();
      await page.evaluate(() => fixture.rt.commit(() => { fixture.rt.W(fixture.owner, 'C'); throw new fixture.rt.Refusal('refused'); }));
      expect(await inspect()).toEqual(before);
      expect(await page.evaluate(() => fixture.feed())).toBe('A fresh rows');
      await page.evaluate(() => { fixture.pick('B'); fixture.pick('C'); fixture.finish(4, 42); fixture.finish(5, 'C rows'); });
      await page.waitForFunction(() => fixture.rt.inflight.n === 0);
      if (development) {
        expect(await inspect()).toMatchObject({ displayed: 'current', argumentsEqual: true });
        expect(await page.evaluate(() => fixture.feed.r.failures.count)).toBe(2);
      }
      expect(await page.evaluate(() => fixture.feed())).toBe('C rows');
    } finally { await browser.close(); server.stop(true); }
  }
}, 30000);

test.each(['reply', 'message'])('a resource %s refused by a derive fails without losing its last value', async kind => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async kind => {
      const rt = await import('/host/web-js/rt.js'), answers = [];
      rt.clock.agent = true;
      rt.data.answer = () => kind === 'reply'
        ? { promise: new Promise(resolve => answers.push({ finish: resolve })) }
        : { stream: (deliver, controller) => {
          answers.push({ finish: v => deliver({ v }), controller });
          return new Promise(() => {});
        } };
      let count, share;
      rt.mount(root => {
        count = rt.res('count', 'count', () => [], undefined, undefined, 'n', 0);
        share = rt.memo(() => 100 / (count() - 5), 'n', 'share');
        rt.hd(root, { headTitle: () => `${share()} ${count.p() ? 'pending' : 'settled'}` });
      });
      window.fixture = { rt, count, answers,
        finish: (i, value) => answers[i].finish(value),
        refresh: () => rt.commit(() => rt.R(count)),
        state: () => ({ value: count(), pending: count.p(), failure: count.e(),
          ticket: !!count.r.ticket, title: document.title, asks: answers.length }) };
    }, kind);
    const finish = async (i, value) => {
      await page.evaluate(([i, value]) => fixture.finish(i, value), [i, value]);
      await page.waitForFunction(() => fixture.rt.inflight.n === 0);
    };
    await finish(0, 4);
    expect(await page.evaluate(() => fixture.state())).toMatchObject({ value: 4, pending: false, title: '-100 settled' });
    await page.evaluate(() => fixture.refresh());
    await finish(1, 5);
    expect(await page.evaluate(() => fixture.state())).toEqual({
      value: 4, pending: false, ticket: false, title: '-100 settled', asks: 2,
      failure: ['error', 'derive "share": value does not conform to its type', ''],
    });
    if (kind === 'message') expect(await page.evaluate(() => fixture.answers[1].controller.signal.aborted)).toBe(true);
    await page.evaluate(() => fixture.rt.commit(() => {}));
    expect(await page.evaluate(() => fixture.answers.length)).toBe(2);
    await page.evaluate(() => fixture.refresh());
    await finish(2, 10);
    expect(await page.evaluate(() => fixture.state())).toMatchObject({ value: 10, pending: false, failure: null, title: '20 settled', asks: 3 });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test.each(['reply', 'message'])('returning to settled arguments forgets an intervening resource %s', async kind => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async kind => {
      const rt = await import('/host/web-js/rt.js'), key = rt.sig('A'), answers = [];
      rt.clock.agent = true;
      rt.data.answer = (_, [key]) => kind === 'reply'
        ? { promise: new Promise(resolve => answers.push({ key, finish: resolve })) }
        : { stream: (deliver, controller) => {
          answers.push({ key, finish: v => deliver({ v }), controller });
          return new Promise(() => {});
        } };
      let resource;
      rt.mount(root => {
        resource = rt.res('r', 'src', () => [key()], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => `${resource()} ${resource.p() ? 'pending' : 'settled'}` });
      });
      window.fixture = { rt, resource, answers,
        pick: value => rt.commit(() => rt.W(key, value)),
        finish: (i, value) => answers[i].finish(value),
        state: () => ({ value: resource(), pending: resource.p(), title: document.title,
          ticketArgs: resource.r.ticket?.args, asks: answers.map(a => a.key) }) };
    }, kind);
    await page.evaluate(() => fixture.finish(0, 'vA'));
    await page.waitForFunction(() => fixture.rt.inflight.n === 0);
    await page.evaluate(() => { fixture.pick('B'); fixture.pick('A'); });
    const waiting = { value: 'vA', pending: true, title: 'vA pending', ticketArgs: ['A'], asks: ['A', 'B', 'A'] };
    expect(await page.evaluate(() => fixture.state())).toEqual(waiting);
    await page.evaluate(async () => { fixture.finish(1, 'vB'); await Promise.resolve(); });
    expect(await page.evaluate(() => fixture.state())).toEqual(waiting);
    if (kind === 'message') expect(await page.evaluate(() => fixture.answers[1].controller.signal.aborted)).toBe(true);
    await page.evaluate(() => fixture.rt.commit(() => {}));
    expect(await page.evaluate(() => fixture.state())).toEqual(waiting);
    await page.evaluate(() => fixture.finish(2, 'vA fresh'));
    await page.waitForFunction(() => fixture.rt.inflight.n === 0);
    expect(await page.evaluate(() => fixture.state())).toMatchObject({ value: 'vA fresh', pending: false, title: 'vA fresh settled', asks: ['A', 'B', 'A'] });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test.each([['not pending', false], ['pending', true]])('resource pending state rolls back with its request (initially %s)', async (_, initiallyPending) => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const before = await page.evaluate(async initiallyPending => {
      globalThis.__exactRender = true;
      const rt = await import('/host/web-js/rt.js'), answer = Promise.withResolvers();
      let trigger, later, bad, controller;
      rt.data.answer = (name, [value]) => {
        if (name === 'trigger') { return { promise: answer.promise }; }
        if (name === 'later' && (value === 0) === initiallyPending) {
          return { stream: (_deliver, owner) => { controller = owner; return new Promise(() => {}); } };
        }
        if (name === 'bad' && value === 1) { throw Object.assign(new Error('source refused'), { refuse: true }); }
        return { v: 0 };
      };
      rt.mount(root => {
        trigger = rt.res('trigger', 'trigger', () => [], undefined, undefined, 'n', 0);
        later = rt.res('later', 'later', () => [trigger()], undefined, undefined, 'n', 0);
        bad = rt.res('bad', 'bad', () => [trigger()], undefined, undefined, 'n', 0);
        rt.hd(root, { headTitle: () => [trigger(), later(), bad()].join(' ') });
      });
      // A heartbeat ends the transport wait while the resource still needs a value.
      controller?.replied();
      const state = () => ({ pending: later.p(), ticket: !!later.r.ticket, title: document.title });
      window.fixture = { trigger, answer, state };
      return state();
    }, initiallyPending);
    expect(before).toEqual({ pending: initiallyPending, ticket: initiallyPending, title: '0 0 0' });
    await page.evaluate(() => fixture.answer.resolve(1));
    await page.waitForFunction(() => fixture.trigger.f());
    expect(await page.evaluate(() => fixture.state())).toEqual(before);
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A page rendered for one location and opened at another may not fit the view: the adoption commit is refused and the
// boot builds afresh in the same turn, reading the same root resources (mount.js). The boot asks at the arguments the
// page did not answer, and hears the call the refused commit made in place of making it again (resources.js `unheard`).
test.each([['at once', false, ['x', 'x']], ['later', true, ['x']]])('the boot after an abandoned adoption asks a resource at its arguments (answers %s)', async (_, later, calls) => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    expect(await page.evaluate(async later => {
      document.getElementById('exact-root').innerHTML = '<p>rendered</p>';
      const checkpoint = document.createElement('script');
      checkpoint.type = 'application/vnd.exact.checkpoint';
      checkpoint.textContent = JSON.stringify({ location: '/', answers: [] });
      document.head.append(checkpoint);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const rt = await import('/host/web-js/rt.js'), asked = [], answers = [];
      rt.data.answer = (_source, [q]) => {
        asked.push(q);
        if (!later) return { v: `items for ${q}` };
        const answer = Promise.withResolvers();
        answers.push(() => answer.resolve(`items for ${q}`));
        return { promise: answer.promise };
      };
      // settled for "" as the page was rendered, and read at "x"
      const items = rt.res('items', 'items', () => ['x'], 'items for ', [''], 's', undefined, true);
      rt.mount(root => { items(); rt.h(root, 'div', 0, null, 'rendered'); });
      const booted = [items(), items.p()];
      for (const answer of answers) answer();
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 10));
      return { abandoned: rt.journal.some(l => l.includes('adoption abandoned')), asked, booted, shown: items() };
    }, later)).toEqual({ abandoned: true, asked: calls, booted: [later ? 'items for ' : 'items for x', later], shown: 'items for x' });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// Adoption refused after `scope(() => f(root))` returns (here by `mount`'s trailing-rows check) must end that view
// before rollback flushes; otherwise its effects read a dirty resource outside any commit, take the `unheard` answer
// into an unsent ticket and leave the boot pending forever.
test.each([
  ['abandoned by trailing list rows', 1280, true],
  ['adopted when list length matches', 390, false],
])('adoption %s ends only a refused view and settles its resource', async (_, width, abandoned) => {
  const server = runtimeServer(), browser = await suiteBrowser();
  const page = await browser.newPage({ viewport: { width, height: 800 } });
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async abandoned => {
      document.getElementById('exact-root').innerHTML =
        '<div><!----><div>Row 0</div><div>Row 1</div><div>Row 2</div><!----><div>current true pending false text for 390</div></div>';
      const checkpoint = document.createElement('script');
      checkpoint.type = 'application/vnd.exact.checkpoint';
      checkpoint.textContent = JSON.stringify({
        location: '/', answers: [['estimate', 'estimateFor', [390], { r: ['for 390'] }]], pending: [], readers: [],
      });
      document.head.append(checkpoint);
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js'), asked = [], resolvers = [];
      rt.data.reserved = { exactViewport: () => [window.innerWidth] };
      rt.data.answer = (_source, [w]) => {
        asked.push(w);
        const answer = Promise.withResolvers();
        resolvers.push(suffix => (answer.resolve([`for ${w}${suffix}`]), answer.promise));
        return { promise: answer.promise };
      };
      const viewport = rt.res('viewport', 'exactViewport', () => [], undefined, undefined, '{n}', undefined);
      const estimate = rt.res('estimate', 'estimateFor', () => [viewport()[0]], undefined, undefined, '{s}', ['']);
      let ended = 0, effectRuns = 0;
      rt.mount(root => {
        rt.onEnd(() => ended++);
        const col = rt.h(root, 'div', 0, null, 0);
        rt.each(col, () => (viewport()[0] < 600 ? [0, 1, 2] : [0]), i => i(), (p, item) => {
          rt.h(p, 'div', 0, null, `Row ${item()}`);
        }, true);
        const label = rt.h(col, 'div', 0, { 'data-testid': 'estimate' }, 0);
        rt.P(label, 'text', () => {
          effectRuns++;
          return `current ${estimate.c()} pending ${estimate.p()} text ${estimate()[0]}`;
        });
      });
      const shown = () => document.querySelector('[data-testid="estimate"]')?.textContent;
      const settle = async suffix => { await Promise.all(resolvers.splice(0).map(finish => finish(suffix))); };
      const afterMount = {
        abandoned: rt.journal.some(l => l.includes('adoption abandoned') && l.includes('more rows than its items')),
        adopted: rt.journal.some(l => l.endsWith(' adopted the document')),
        ended, effectRuns, asked: [...asked], current: estimate.c(), pending: estimate.p(), text: shown(),
        ...(abandoned ? { inflight: rt.inflight.n } : {}),
      };
      await settle('');
      const afterReply = {
        text: shown(), current: estimate.c(), pending: estimate.p(), asked: [...asked],
        effectRuns, replied: rt.journal.some(l => / reply \d+;/.test(l)),
      };
      if (abandoned) {
        rt.commit(() => rt.R(estimate));
        await settle(' refreshed');
      }
      return { afterMount, afterReply, afterRefresh: { text: shown(), effectRuns, ended } };
    }, abandoned);
    expect(result.afterMount).toEqual(abandoned
      ? { abandoned: true, adopted: false, ended: 1, effectRuns: 2, asked: [1280], current: false, pending: true, inflight: 1, text: 'current false pending true text for 390' }
      : { abandoned: false, adopted: true, ended: 0, effectRuns: 1, asked: [], current: true, pending: false, text: 'current true pending false text for 390' });
    expect(result.afterReply).toEqual(abandoned
      ? { text: 'current true pending false text for 1280', current: true, pending: false, asked: [1280], effectRuns: 3, replied: true }
      : { text: 'current true pending false text for 390', current: true, pending: false, asked: [], effectRuns: 1, replied: false });
    if (abandoned) expect(result.afterRefresh).toEqual({ text: 'current true pending false text for 1280 refreshed', effectRuns: 5, ended: 1 });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test.each([
  ['derive', false], ['derive', true], ['source', false], ['source', true],
])('a list element first asked in a refused commit is asked again (refusal: %s, existing pending: %s)', async (refuseAt, initiallyPending) => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async refuseAt => {
      const rt = await import('/host/web-js/rt.js'), { resEach } = await import('/host/web-js/each.js');
      rt.clock.agent = true;
      const ids = rt.sig([1]), bad = rt.sig(false), asked = [], answers = [];
      rt.data.answer = (_source, [n]) => {
        asked.push(n);
        if (n === 2 && bad() && refuseAt === 'source') { throw new rt.Refusal('source refused'); }
        const answer = Promise.withResolvers();
        answers.push(() => answer.resolve(n * 10));
        return { promise: answer.promise };
      };
      const items = resEach('items', 'item', ids, n => n, n => [n], '[n', 'n', 0);
      const share = rt.memo(() => 100 / (items().length + 1 - (bad() ? items().length + 1 : 0)), 'n', 'share');
      rt.commit(() => {});
      rt.effect(() => { document.getElementById('exact-root').textContent = `${items().join(',')} ${items.p() ? 'pending' : 'settled'} ${share()}`; });
      window.fixture = { rt, ids, bad, asked, answers,
        state: () => ({ shown: items(), pending: items.p(), ids: ids(), bad: bad(), share: share(), asked: [...asked] }),
        add: refuse => rt.commit(() => { rt.W(ids, [1, 2]); rt.W(bad, refuse); }) };
    }, refuseAt);
    if (!initiallyPending) {
      await page.evaluate(() => fixture.answers[0]());
      await page.waitForFunction(() => fixture.rt.inflight.n === 0);
    }
    const before = await page.evaluate(() => fixture.state());
    expect(before).toEqual({ shown: [initiallyPending ? 0 : 10], pending: initiallyPending, ids: [1], bad: false, share: 50, asked: [1] });
    expect(await page.evaluate(() => fixture.add(true))).toBe(false);
    expect(await page.evaluate(() => fixture.state())).toEqual({ ...before, asked: [1, 2] });
    expect(await page.evaluate(() => fixture.rt.Resources.length)).toBe(1);
    expect(await page.evaluate(() => fixture.add(false))).toBe(true);
    await page.evaluate(() => fixture.answers.forEach(finish => finish()));
    await page.waitForFunction(() => fixture.rt.inflight.n === 0);
    expect(await page.evaluate(() => fixture.state())).toEqual({
      shown: [10, 20], pending: false, ids: [1, 2], bad: false, share: 100 / 3, asked: [1, 2, 2],
    });
    expect(await page.locator('#exact-root').textContent()).toBe(`10,20 settled ${100 / 3}`);
  } finally { await browser.close(); server.stop(true); }
}, 30000);


test("refresh carries a Rust request's forced cache mode through runtime dispatch", async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async () => {
      globalThis.__exactRender = true;
      const sent = [];
      globalThis.fetch = async (input, init) => { sent.push(new Request(input, init).cache); return new Response('reply'); };
      const rt = await import('/host/web-js/rt.js');
      const { createRequestExecutor, setAppGrantSet, appGrantSet } = await import('/host/web-js/admission.js');
      setAppGrantSet();
      rt.clock.agent = true;
      rt.data.fetch = createRequestExecutor('test.refresh', appGrantSet());
      rt.data.parse = () => ({ v: 'reply' });
      const modes = ['force-cache', 'no-store'];
      rt.data.answer = name => ({ req: { method: 'GET', url: '/assets/cache.txt', headers: [], cache: modes[name === 'a' ? 0 : 1] } });
      let a, b;
      rt.mount(root => {
        a = rt.res('a', 'a', () => [], undefined, undefined, 's', '');
        b = rt.res('b', 'b', () => [], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => a() + b() });
      });
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      rt.commit(() => { rt.R(a); rt.R(b); });
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return sent;
    });
    expect(observed).toEqual(['force-cache', 'no-store', 'reload', 'no-store']);
  } finally { await browser.close(); server.stop(true); }
});

test("the ask made when the source becomes ready is not a refresh, and a refresh asked while waiting is", async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async () => {
      globalThis.__exactRender = true;
      const sent = [], callbacks = [];
      globalThis.fetch = async (input, init) => { sent.push(new Request(input, init).cache ?? 'default'); return new Response('reply'); };
      const rt = await import('/host/web-js/rt.js');
      const { createRequestExecutor, setAppGrantSet, appGrantSet } = await import('/host/web-js/admission.js');
      setAppGrantSet();
      rt.clock.agent = true;
      rt.data.fetch = createRequestExecutor('test.launch', appGrantSet());
      rt.data.parse = () => ({ v: 'reply' });
      let ready = false;
      rt.data.answer = () => ready ? { req: { method: 'GET', url: '/assets/cache.txt', headers: [] } } : null;
      rt.data.ready = f => callbacks.push(f);
      let a, b;
      rt.mount(root => {
        a = rt.res('a', 'a', () => [], undefined, undefined, 's', '');
        b = rt.res('b', 'b', () => [], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => a() + b() });
      });
      rt.commit(() => rt.R(b)); // asked while its source is not ready
      ready = true;
      for (const f of callbacks) f();
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      const launch = sent.splice(0).sort();
      rt.commit(() => rt.R(a));
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return { launch, later: sent };
    });
    expect(observed).toEqual({ launch: ['default', 'reload'], later: ['reload'] });
  } finally { await browser.close(); server.stop(true); }
});

test("a refused refresh while waiting leaves the launch's ask ordinary, and a failed launch ask leaves a later refresh one", async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async () => {
      globalThis.__exactRender = true;
      const sent = [], callbacks = [];
      globalThis.fetch = async (input, init) => { sent.push(new Request(input, init).cache ?? 'default'); return new Response('reply'); };
      const rt = await import('/host/web-js/rt.js');
      const { createRequestExecutor, setAppGrantSet, appGrantSet } = await import('/host/web-js/admission.js');
      setAppGrantSet();
      rt.clock.agent = true;
      rt.data.fetch = createRequestExecutor('test.launch', appGrantSet());
      rt.data.parse = () => ({ v: 'reply' });
      let ready = false, down = true;
      rt.data.answer = name => {
        if (!ready) return null;
        if (name === 'f' && down) { down = false; throw new Error('down'); }
        return { req: { method: 'GET', url: '/assets/cache.txt', headers: [] } };
      };
      rt.data.ready = f => callbacks.push(f);
      const b = rt.sig(1);
      let a, c, f;
      rt.mount(root => {
        a = rt.res('a', 'a', () => [], undefined, undefined, 's', '');
        c = rt.res('c', 'c', () => [1 / b()], undefined, undefined, 's', '');
        f = rt.res('f', 'f', () => [], undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => a() + c() + f() });
      });
      const committed = rt.commit(() => { rt.R(a); rt.W(b, 0); }); // refused: `c`'s argument is not finite
      ready = true;
      for (const g of callbacks) g();
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      const launch = sent.splice(0);
      rt.commit(() => rt.R(f));
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return { committed, launch, failed: sent };
    });
    expect(observed).toEqual({ committed: false, launch: ['default', 'default'], failed: ['reload'] });
  } finally { await browser.close(); server.stop(true); }
});

// Its wake asks it again as a refresh does (LLP 1161.002 D3), and so does a refresh of it in the commit that wakes it.
test.each(['wake', 'refresh'])("a %s of a resource that slept through its source becoming ready is a refresh", async how => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async how => {
      globalThis.__exactRender = true;
      const sent = [], callbacks = [];
      globalThis.fetch = async (input, init) => { sent.push(new Request(input, init).cache ?? 'default'); return new Response('reply'); };
      const rt = await import('/host/web-js/rt.js');
      const { createRequestExecutor, setAppGrantSet, appGrantSet } = await import('/host/web-js/admission.js');
      setAppGrantSet();
      rt.clock.agent = true;
      rt.data.fetch = createRequestExecutor('test.launch', appGrantSet());
      rt.data.parse = () => ({ v: 'reply' });
      let ready = false;
      rt.data.answer = () => ready ? { req: { method: 'GET', url: '/assets/cache.txt', headers: [] } } : null;
      rt.data.ready = f => callbacks.push(f);
      const open = rt.sig(true);
      let g;
      rt.mount(root => {
        g = rt.res('g', 'g', Object.assign(() => [], { gate: () => open() }), undefined, undefined, 's', '');
        rt.hd(root, { headTitle: () => g() });
      });
      rt.commit(() => rt.W(open, false)); // asleep before its source is ready
      ready = true;
      for (const f of callbacks) f();
      const asleep = sent.length;
      rt.commit(() => { rt.W(open, true); if (how === 'refresh') rt.R(g); });
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return { asleep, sent };
    }, how);
    expect(observed).toEqual({ asleep: 0, sent: ['reload'] });
  } finally { await browser.close(); server.stop(true); }
});

test.each(['promise', 'stream', 'build', 'ready'])('a %s answer retained for previous arguments is journaled once per resource', async kind => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async kind => {
      const rt = await import('/host/web-js/rt.js'), argument = rt.sig('A'), replies = [];
      rt.clock.agent = true;
      let ready = kind !== 'ready';
      rt.data.answer = () => {
        if (!ready) return null;
        if (kind === 'stream') return { stream: deliver => new Promise(end => replies.push({ deliver, end })) };
        return { promise: new Promise(resolve => replies.push({ deliver: v => resolve(v.v) })) };
      };
      const initial = ['build', 'ready'].includes(kind);
      const answer = rt.res('answer', 'read', () => [argument()], initial ? 'A answer' : undefined,
        initial ? ['A'] : undefined, 's', 'loading');
      rt.commit(() => {});
      window.fixture = { rt, argument, answer, replies,
        pick: a => rt.commit(() => rt.W(argument, a)),
        lines: () => rt.journal.filter(l => l.includes('shows its answer for previous arguments')),
        ready: () => { ready = true; for (const f of rt.data.q.splice(0)) f(); } };
    }, kind);
    expect(await page.evaluate(() => fixture.lines())).toEqual([]);
    if (kind === 'promise' || kind === 'stream') {
      await page.evaluate(() => fixture.pick('B'));
      expect(await page.evaluate(() => fixture.lines())).toEqual([]); // a placeholder answers no previous arguments
      await page.evaluate(() => fixture.replies.at(-1).deliver({ v: 'B answer' }));
      await page.waitForFunction(() => fixture.answer() === 'B answer');
    }
    // A refusal after settlement must neither report nor spend the once-only diagnostic.
    await page.evaluate(() => {
      const { rt, argument, answer } = fixture;
      const guard = rt.memo(() => { answer(); if (argument() === 'refused') throw new rt.Refusal('refused'); return 0; });
      rt.commit(() => rt.W(argument, 'refused'));
      rt.end(guard.n);
    });
    expect(await page.evaluate(() => fixture.lines())).toEqual([]);
    await page.evaluate(() => fixture.pick('C'));
    expect(await page.evaluate(() => [fixture.answer(), fixture.answer.p()]))
      .toEqual([kind === 'promise' || kind === 'stream' ? 'B answer' : 'A answer', true]);
    expect(await page.evaluate(() => fixture.lines().map(l => l.replace(/^t=\S+ /, ''))))
      .toEqual(['resource answer shows its answer for previous arguments (LLP 1016 D3)']);
    if (kind === 'ready') await page.evaluate(() => fixture.ready());
    await page.evaluate(() => { fixture.pick('D'); fixture.rt.commit(() => {}); });
    expect(await page.evaluate(() => fixture.lines())).toHaveLength(1);
    await page.evaluate(() => fixture.replies.at(-1).deliver({ v: 'D answer' }));
    await page.waitForFunction(() => fixture.answer() === 'D answer');
    await page.evaluate(() => { fixture.pick('E'); fixture.rt.commit(() => {}); });
    expect(await page.evaluate(() => fixture.lines())).toHaveLength(1);
  } finally { await browser.close(); server.stop(true); }
});

test.each([false, true])('freezing releases a gated stream in its page commit (agent: %s)', async agent => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href + (agent ? '?agent' : ''));
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js'), facts = await import('/host/web-js/facts.js');
      rt.clock.agent = true;
      facts.page({page:[['frozen']], online:[['onLine']]});
      const controllers = [], asked = [];
      const answer = rt.data.reserved.exactPage;
      rt.data.reserved.exactPage = (...args) => { asked.push(args[2]); return answer(...args); };
      rt.data.answer = () => ({stream: (deliver, controller) => {
        controllers.push(controller);
        deliver({v:7});
        return new Promise(() => {});
      }});
      let pageFact, feed;
      rt.mount(root => {
        pageFact = rt.res('page', 'exactPage', () => [], undefined, undefined, {frozen:'b'}, [false]);
        const online = rt.res('online', 'exactPage', () => [], undefined, undefined, {onLine:'b'}, [true]);
        online();
        const args = Object.assign(() => [], {gate: () => !pageFact()[0]});
        feed = rt.res('feed', 'feed', args, undefined, undefined, 'n', 0);
        rt.hd(root, {headTitle: () => `${pageFact()[0]} ${feed()}`});
      });
      window.fixture = {rt, pageFact, feed, controllers, asked};
    });
    await page.waitForFunction(() => fixture.feed() === 7);
    const freeze = async value => page.evaluate(([agent, value]) => {
      const epoch = fixture.rt.clock.epoch;
      if (agent) exact.page.prefer({frozen:value});
      else document.dispatchEvent(new Event(value ? 'freeze' : 'resume'));
      return {epoch: fixture.rt.clock.epoch - epoch, frozen:fixture.pageFact()[0],
        ticket:!!fixture.feed.r.ticket, aborted:fixture.controllers[0].signal.aborted,
        title:document.title, streams:fixture.controllers.length};
    }, [agent, value]);
    expect(await freeze(true)).toEqual({epoch:1, frozen:true, ticket:false, aborted:true, title:'true 7', streams:1});
    expect(await freeze(true)).toMatchObject({epoch:0, frozen:true, ticket:false});
    expect(await page.evaluate(() => fixture.asked.filter(n => n === 'online'))).toHaveLength(1);
    expect(await freeze(false)).toMatchObject({frozen:false, ticket:true, streams:2});
  } finally { await browser.close(); server.stop(true); }
}, 30000);


test.each(['pending', 'resume', 'resume-refreeze', 'refused', 'skipped'])('freeze releases streams and stops sequences before a deferred tree update (%s)', async mode => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js'), facts = await import('/host/web-js/facts.js');
      const { install } = await import('/host/web-js/sounds.js'), { sequence, transport } = await import('/host/web-js/transport.js');
      rt.clock.agent = true;
      install([]); transport({});
      facts.page({page:[['frozen']]});
      const controllers = [], changed = rt.sig(false), key = rt.sig(0);
      rt.data.answer = () => ({stream: (deliver, controller) => {
        controllers.push(controller); deliver({v:7}); return new Promise(() => {});
      }});
      let pageFact, feed;
      rt.mount(root => {
        pageFact = rt.res('page', 'exactPage', () => [], undefined, undefined, {frozen:'b'}, [false]);
        feed = rt.res('feed', 'feed', Object.assign(() => [], {gate: () => !pageFact()[0]}), undefined, undefined, 'n', 0);
        rt.hd(root, {headTitle: () => `${pageFact()[0]} ${feed()}`});
        const label = text => parent => {
          const el = document.createElement('div'); el.textContent = text; el.dataset.sharedElement = 'panel';
          el.style.setProperty('--exact-layout-transition', '20 0 linear'); parent.append(el); rt.useShared(); rt.pr(el);
        };
        rt.when(root, changed, label('After'), label('Before'));
      });
      sequence([[() => true, () => key(), () => [[[16, 0, 0, '', []]], 120, 0, [], '', ''], null, 'freeze']]);
      await rt.pieces();
      const gate = Promise.withResolvers(), start = document.startViewTransition.bind(document);
      let transition;
      document.startViewTransition = update => transition = start(async () => { await gate.promise; return update(); });
      const state = () => ({frozen:pageFact()[0], ticket:!!feed.r.ticket, aborted:controllers[0].signal.aborted,
        transport:exact.transport.state().state, reason:exact.transport.state().reason, streams:controllers.length});
      window.fixture = {rt, feed, state, openStreams: () => controllers.filter(c => !c.signal.aborted).length, refuseFreeze: () => rt.memo(() => {
        if (pageFact()[0]) throw new rt.Refusal('freeze refused'); return 0;
      }), restart: () => rt.commit(() => rt.W(key, 2)), begin: () => { rt.commit(() => rt.W(changed, true)); rt.commit(() => rt.W(key, 1)); return !!transition; },
        finish: async skip => { if (skip) transition.skipTransition(); gate.resolve(); await transition.updateCallbackDone; await transition.finished; }};
    });
    await page.waitForFunction(() => fixture.feed() === 7);
    const observed = await page.evaluate(async mode => {
      const deferred = fixture.begin();
      let refused;
      if (mode === 'refused') {
        const guard = fixture.refuseFreeze();
        document.dispatchEvent(new Event('freeze'));
        refused = fixture.state(); fixture.rt.end(guard.n);
      }
      document.dispatchEvent(new Event('freeze'));
      const frozen = fixture.state();
      if (mode.startsWith('resume')) document.dispatchEvent(new Event('resume'));
      if (mode === 'resume-refreeze') { fixture.restart(); document.dispatchEvent(new Event('freeze')); }
      const beforeUpdate = fixture.state();
      await fixture.finish(mode === 'skipped');
      return {deferred, frozen, refused, beforeUpdate, afterUpdate:fixture.state(), openStreams:fixture.openStreams(), stops:fixture.rt.journal.filter(l => l.includes('stopped (background)')).length};
    }, mode);
    expect(observed.deferred).toBe(true);
    if (mode === 'refused') expect(observed.refused).toEqual({frozen:false, ticket:true, aborted:false, transport:'playing', reason:'', streams:1});
    expect(observed.stops).toBe(mode === 'resume-refreeze' ? 2 : 1);
    expect(observed.openStreams).toBe(mode === 'resume' ? 1 : 0);
    expect(observed.frozen).toEqual({frozen:true, ticket:false, aborted:true, transport:'stopped', reason:'background', streams:1});
    expect(observed.beforeUpdate).toMatchObject({aborted:true, transport:'stopped', reason:'background'});
    expect(observed.afterUpdate).toEqual({frozen:mode !== 'resume', ticket:mode === 'resume', aborted:true,
      transport:'stopped', reason:'background', streams:mode.startsWith('resume') ? 2 : 1});
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test('web builds expose their version inputs in the view and delivery state', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/delivery-version-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Version', app: { id: 'test.delivery-version', name: 'Version' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), 'shape Build\n  version: string\n  buildNumber: string\n  production: bool\ncomponent App\n  resource build = exactDelivery() as shape Build\n  view\n    column\n      text `${build.version} (${build.buildNumber})` testId="version"\n      if build.production\n        text "production" testId="kind"\n      else\n        text "development" testId="kind"\n');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) { const file = Bun.file(resolve(dist, new URL(request.url).pathname.slice(1) || 'index.html')); return await file.exists() ? new Response(file) : new Response(null, { status: 404 }); } });
    for (const [version, buildNumber, production] of [['2.3.4', '56', false], [undefined, undefined, false], ['', '', false], ['2.3.4', '56', true]]) {
      const env = { ...process.env, EXACT_APP_DIR: dir };
      delete env.EXACT_VERSION; delete env.EXACT_BUILD_NUMBER;
      if (version !== undefined) env.EXACT_VERSION = version;
      if (buildNumber !== undefined) env.EXACT_BUILD_NUMBER = buildNumber;
      const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'delivery-version', '--out', dist, '--render', 'none', ...(production ? ['--production'] : [])], { cwd: root, env, stdout: 'pipe', stderr: 'pipe' });
      const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
      expect(status, stdout + stderr).toBe(0);
      expect(JSON.parse(readFileSync(resolve(dist, 'app.version.json'), 'utf8'))).toEqual({ version: version ?? '', buildNumber: buildNumber ?? '', production });
      // A production page links no agent adapter: read what it shows in a plain browser.
      if (production) {
        const page = await (await suiteBrowser()).newPage();
        try {
          await page.goto(server.url.href);
          await page.locator('[data-testid=kind]').waitFor();
          expect(await page.locator('[data-testid=kind]').textContent()).toBe('production');
          expect(await page.locator('[data-testid=version]').textContent()).toBe(`${version} (${buildNumber})`);
        } finally { await page.close(); }
        continue;
      }
      browser = await open({ host: 'web', app: dir, webDist: dist, url: server.url.href });
      const state = await browser.state();
      expect(state.resources.build).toEqual({ version: version ?? '', buildNumber: buildNumber ?? '', production: false });
      expect(await browser.carrier.evaluate('document.querySelector("[data-testid=kind]").textContent')).toBe('development');
      expect(state.delivery.version).toBe(version ?? '');
      expect(state.delivery.buildNumber).toBe(buildNumber ?? '');
      expect(state.delivery.production).toBe(production);
      expect(await browser.carrier.evaluate('document.querySelector("[data-testid=version]").textContent')).toBe(`${version ?? ''} (${buildNumber ?? ''})`);
      await browser.close(); browser = null;
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

// A resource idle at its first settlement adopts nothing compiled, so it shows its placeholder, not its build-time
// answer, as the runner's does (LLP 1161.002 D4): at boot, and an instance made later that has a build-time answer. At
// a boot from a rendered page it keeps the page's answer (§7). None asks, and a write shows over the placeholder. The
// boot's last word stands: one settled awake keeps its build-time answer when its gate closes later in the boot (D2),
// and one settled idle starts from it when its gate opens later in the boot. Woken after the boot while its source is
// not ready, a root resource shows its build-time answer, not pending, each time, as the runner adopts a compiled
// value then, and the journal names that answer only when the source's replaces it; an instance, which the runner
// adopts nothing for after the boot, is pending, on its placeholder or on a build-time answer it showed. Before its
// source is ready a root resource's build-time answer is pending only while the arguments are not its own.
test('a resource idle at its first settlement shows its placeholder over a build-time answer, and keeps a page\'s', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async () => {
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.checkpoint';
      cp.textContent = JSON.stringify({ location: '/', answers: [['kept', 'echo', [], 'page answer']] });
      document.head.append(cp);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const rt = await import('/host/web-js/rt.js');
      // the source is not ready until `ready`; a write's never answers
      const asked = [];
      let ready = false;
      rt.data.answer = (source, args, store, name) => {
        asked.push(name);
        if (source === 'save') return { promise: new Promise(() => {}) };
        return ready ? { v: 'fresh' } : undefined;
      };
      rt.data.overlay = (source, args, answer, writes) => ({ value: `${answer} and ${writes.length} write at ${args.length} arguments`, keep: [] });
      // `open`: the gate a persisted state closes at boot, opened later; `shut` stays closed; `closes` and `opens`
      // change during the boot; `nap` closes after it
      const open = rt.sig(false), shut = rt.sig(false), closes = rt.sig(true), opens = rt.sig(false), nap = rt.sig(true);
      const at = rt.sig(1), saved = rt.sig(null);
      const res = (name, gate, args = () => []) => rt.res(name, 'echo', Object.assign(args, { gate: () => gate() }), 'build-time', args(), 's', 'waiting');
      // an instance is named by its path before it first settles, as each.js `own` names it
      const instance = (name, gate, args) => {
        const made = res(name, gate, args);
        made.r.path = name;
        return made;
      };
      const built = res('built', open), kept = res('kept', open), written = res('written', shut);
      const closed = res('closed', closes), opened = res('opened', opens), moved = res('moved', () => true, () => [at()]);
      const launched = instance('launched', open), awake = instance('awake', nap, () => [at()]);
      let write;
      rt.mount(root => {
        write = rt.mut('saved', saved, [written], 'b');
        rt.hd(root, { headTitle: () => built() + kept() + launched() + written() + closed() + opened() + awake() + moved() });
        rt.W(closes, false);
        rt.W(opens, true);
      });
      const atBoot = {
        shown: [built(), kept(), launched(), closed(), opened(), opened.p(), awake()],
        asked: asked.filter(name => ['built', 'kept', 'launched', 'written'].includes(name)),
      };
      let later;
      rt.commit(() => { later = instance('later', open); });
      const afterBoot = later();
      rt.commit(() => rt.M(write, 'save', []));
      const under = written();
      // its arguments leave the build-time answer's and come back, unforced and then refreshed
      const pending = [moved.p()];
      for (const [to, refresh] of [[2], [1], [2], [1, true]]) {
        rt.commit(() => { rt.W(at, to); if (refresh) rt.R(moved); });
        pending.push(moved.p());
      }
      const wake = () => {
        rt.commit(() => rt.W(nap, false));
        rt.commit(() => { rt.W(open, true); rt.W(nap, true); });
        return [built(), built.p(), launched(), launched.p(), later(), later.p(), awake(), awake.p()];
      };
      const woken = wake();
      // an instance still owes its answer when its arguments leave and come back
      rt.commit(() => rt.W(at, 2));
      rt.commit(() => rt.W(at, 1));
      const back = [awake.p(), moved.p()];
      rt.commit(() => rt.W(open, false));
      const again = wake();
      ready = true;
      for (const f of rt.data.q.splice(0)) f();
      const lines = rt.journal.filter(l => /build-time/.test(l)).map(l => l.replace(/^t=\S+ /, '')).sort();
      return { atBoot, afterBoot, under, pending, woken, back, again, answered: [built(), launched(), later(), awake(), opened(), closed()], lines };
    });
    expect(observed).toEqual({
      atBoot: { shown: ['waiting', 'page answer', 'waiting', 'build-time', 'build-time', false, 'build-time'], asked: [] },
      afterBoot: 'waiting',
      under: 'waiting and 1 write at 0 arguments',
      pending: [false, true, false, true, false],
      woken: ['build-time', false, 'waiting', true, 'waiting', true, 'build-time', true],
      back: [true, false],
      again: ['build-time', false, 'waiting', true, 'waiting', true, 'build-time', true],
      answered: ['fresh', 'fresh', 'fresh', 'fresh', 'fresh', 'build-time'],
      lines: [
        'awake answered: replaces its build-time answer',
        'awake shows its build-time answer until its source answers',
        'built answered: replaces its build-time answer',
        'closed shows its build-time answer until its source answers',
        'moved answered: replaces its build-time answer',
        'moved shows its build-time answer until its source answers',
        'opened answered: replaces its build-time answer',
        'opened shows its build-time answer until its source answers',
      ],
    });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A refused commit puts back what a wake asked at too: a write over a resource idle since boot still shows over its
// placeholder at no arguments, as over the runner's placeholder state.
test('a write over a resource idle since boot is overlaid at no arguments after a refused wake', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const observed = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      rt.data.answer = source => source === 'save' ? { promise: new Promise(() => {}) } : { v: 'fresh' };
      rt.data.overlay = (source, args, answer) => ({ value: `${answer} at ${JSON.stringify(args)}`, keep: [] });
      const open = rt.sig(false), refusing = rt.sig(false), saved = rt.sig(null);
      const idle = rt.res('idle', 'echo', Object.assign(() => ['wake'], { gate: () => open() }), undefined, undefined, 's', 'waiting');
      const guard = rt.memo(() => { if (idle() && refusing()) throw new rt.Refusal('refused'); return ''; });
      let write;
      rt.mount(root => {
        write = rt.mut('saved', saved, [idle], 'b');
        rt.hd(root, { headTitle: () => idle() + guard() });
      });
      const woke = rt.commit(() => { rt.W(open, true); rt.W(refusing, true); });
      rt.commit(() => rt.M(write, 'save', []));
      return { woke, shown: idle() };
    });
    expect(observed).toEqual({ woke: false, shown: 'waiting at []' });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A build-time answer stands in until an answer lands, one asked at newer arguments included, and is journaled so at
// the ask and when the answer lands (LLP 1102 §3.17, the runner's `revalidated`), a store reader's too, which names no
// arguments; a placeholder is no build-time answer, so a store reader that shows one says neither line: one with
// neither a page answer nor a build-time answer on a device whose store holds the app's own entries, and one whose
// build-time answer the store's secrets pass over (store-reader.js), unless its placeholder shows nothing. The latter
// says so as the boot asks it: not while its gate is closed, nor woken after the boot or answered at once, nor with no
// build-time answer to pass over. The build-time line is said once, whether the source answers at once, later, or once
// it is ready.
test('a build-time answer is journaled as one until an answer lands, and a placeholder never', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const lines = await page.evaluate(async () => {
      // a rendered page that kept none of these answers
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.checkpoint';
      cp.textContent = JSON.stringify({ location: '/', answers: [] });
      document.head.append(cp);
      await import('/host/web-js/page-checkpoint.js'); // a rendered page's entry links its reader (build.mjs)
      const rt = await import('/host/web-js/rt.js'), { install, reader } = await import('/host/web-js/store-reader.js');
      localStorage.setItem(rt.Kept('secret') + 'token', 'private');
      install(['token']);
      const answers = new Map();
      // `late`'s source is not ready until `data.ready`'s callbacks run
      let ready = false;
      rt.data.answer = (source, [x]) => {
        if (x === 'late' && !ready) return undefined;
        if (x === 'now' || x === 'soon') return { v: 'fresh' };
        const answer = Promise.withResolvers();
        answers.set(x, answer);
        return { promise: answer.promise };
      };
      const at = rt.sig(1), shut = rt.sig(false), opens = rt.sig(false);
      const moved = rt.res('moved', 'echo', () => [at()], 'built', [1], 's');
      const now = rt.res('now', 'echo', () => ['now'], 'built', ['now'], 's');
      // store readers as the compiler writes them, with no arguments for the bake's answer
      const built = reader(rt.res, false)('built', 'echo', () => ['built'], 'built', undefined, 's');
      const stored = reader(rt.res, false)('stored', 'echo', () => ['stored'], undefined, undefined, 's', 'waiting');
      const secret = reader(rt.res, true)('secret', 'echo', () => ['secret'], 'built', undefined, 's', 'waiting');
      const unbaked = reader(rt.res, true)('unbaked', 'echo', () => ['unbaked'], undefined, undefined, 's', 'waiting');
      const gated = (name, gate) => reader(rt.res, true)(name, 'echo', Object.assign(() => [name], { gate: () => gate() }), 'built', undefined, 's', 'waiting');
      const idle = gated('idle', shut), opened = gated('opened', opens), soon = gated('soon', opens);
      const bare = reader(rt.res, true)('bare', 'echo', () => ['bare'], 'built', undefined, 's', () => undefined);
      const late = reader(rt.res, false)('late', 'echo', () => ['late'], 'built', undefined, 's');
      rt.mount(() => {
        for (const r of [moved, now, built, stored, secret, unbaked, idle, opened, soon, bare, late]) {
          rt.effect(() => r());
        }
        rt.W(opens, true);
      });
      rt.commit(() => rt.W(shut, true));
      // asked again at newer arguments before the build-time answer's ask lands
      rt.commit(() => rt.W(at, 2));
      ready = true;
      for (const f of rt.data.q.splice(0)) f();
      for (const x of [1, 2, 'built', 'stored', 'secret', 'unbaked', 'idle', 'opened', 'bare', 'late']) answers.get(x).resolve('fresh');
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return rt.journal.filter(l => / (moved|now|built|stored|secret|unbaked|idle|opened|soon|bare|late) /.test(l) && /build-time|placeholder/.test(l)).map(l => l.replace(/^t=\S+ /, ''));
    });
    expect(lines.sort()).toEqual([
      'bare answered: replaces its build-time answer',
      'bare shows its build-time answer until its source answers',
      'built answered: replaces its build-time answer',
      'built shows its build-time answer until its source answers',
      'late answered: replaces its build-time answer',
      'late shows its build-time answer until its source answers',
      'moved answered: replaces its build-time answer',
      'moved shows its build-time answer until its source answers',
      'now answered: replaces its build-time answer',
      'now shows its build-time answer until its source answers',
      'opened shows its placeholder until its source answers: the store holds secrets its build-time answer did not see',
      'secret shows its placeholder until its source answers: the store holds secrets its build-time answer did not see',
    ]);
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// A page's answer asked again is journaled as the page's, never as a build-time answer (LLP 1102 §3.17, the runner's
// `revalidated`): nothing when the fresh answer agrees, the page's line when it contradicts, an immediate answer or one
// that lands later alike, and no line at the ask.
test('a page answer asked again is journaled as the page\'s, and nothing when it agrees', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const lines = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const later = Promise.withResolvers();
      rt.data.answer = (source, [x]) => x === 'same' ? { v: 'page' } : x === 'now' ? { v: 'fresh' } : { promise: later.promise };
      rt.mount(() => {
        // Each starts from the page's answer at its arguments, which the page lists in `open`
        for (const x of ['same', 'now', 'later']) {
          const r = rt.res(x, 'echo', () => [x], undefined, undefined, 's', undefined, false, [[x], 'page', true, false]);
          rt.effect(() => r());
        }
      });
      later.resolve('fresh');
      while (rt.inflight.n) await new Promise(resolve => setTimeout(resolve, 0));
      return rt.journal.filter(l => / (same|now|later)\b/.test(l) && /answer/.test(l)).map(l => l.replace(/^t=\S+ /, ''));
    });
    const contradicted = name => `${name} answered differently from the page's answer: the first frame showed the rendered page's value until its source answered`;
    expect(lines).toEqual([contradicted('now'), contradicted('later')]);
  } finally { await page.close(); server.stop(true); }
}, 30000);
