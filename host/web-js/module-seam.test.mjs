import { test, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { open } from '../../scripts/agent.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

// The module seam's general pieces on the JS target (LLP 1133.002 D14; LLP
// 1133.008 D8 item 9; LLP 1133.009 D10 items 3, 7, 10-12), through an
// interface outside the tree, as LLP 1133.001 D8 asks: `@fixture/sensor`,
// which is its own substitute, with a web implementation that records what
// it is told, installed into an app `exact new` made outside the repo and
// driven by the agent.

const root = resolve(import.meta.dir, '../..');

function moduleServer(source = `export const appId = 'test.owned';
  export const answer = () => __exact_module({ extension: 'sensor', owner: '@fixture/sensor/own', source: 'reading', args: { track: 'a' } });`) {
  return Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (path.endsWith('/admission-data.js')) return new Response("import { createGrantSet } from './admission.js'; export const tsGrantSet = createGrantSet(null);", { headers: { 'content-type': 'text/javascript' } });
    if (path === '/fixture-source.js') return new Response(source, { headers: { 'content-type': 'text/javascript' } });
    if (path.endsWith('/ts-data.js')) return new Response(readFileSync(resolve(root, 'host/web-js/ts-data.js'), 'utf8')
      .replace('__APP_TS__', '/fixture-source.js').replace('__AUTH_IMPORT__', '').replace('__AUTH_INSTALL__', '').replace('__FETCH_MODULE__', './ts-fetch.js'), { headers: { 'content-type': 'text/javascript' } });
    const local = resolve(root, '.' + path);
    const file = existsSync(local) ? local : resolve(root, 'host/web', path.split('/').at(-1));
    return existsSync(file) ? new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } }) : new Response('Not found', { status: 404 });
  } });
}

test.each([false, true])('a view validates and delivers its agent vocabulary (substitute source: %p)', async withSource => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async withSource => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      const seen = [];
      const loader = async () => ({
        implementation: () => ({ preferred(values) { seen.push(values); } }),
        roster: { 'words-panel': { view: class {} } },
      });
      const words = { heard: 'string', levels: 'number[]', enabled: 'bool', status: 'string' };
      const rows = withSource ? { status: ['words.status', false, { default: { available: false }, agent: words }, { available: 'b' }] } : {};
      modules(rows, { words: loader }, { 'words-panel': ['words', false, [], words] });
      const prefer = extension => exact.extensions.prefer({ extension });
      const before = prefer({ 'words.heard': 'hello' });
      if (before.error) throw new Error(before.error);
      await exact.packageViews.make('words-panel', {element:document.createElement('div')});
      const initial = seen.at(-1);
      const errors = [
        prefer({ 'words.heard': 7 }), prefer({ 'words.levels': [1, 'two'] }),
        prefer({ 'words.enabled': 'true' }), prefer({ 'words.unknown': 'hello' }),
        prefer({ 'unknown.heard': 'hello' }),
      ];
      await prefer({ 'words.heard': 'again', 'words.levels': [1, 2], 'words.enabled': true });
      const updated = seen.at(-1);
      await prefer({ 'words.heard': 'clear' });
      const cleared = seen.at(-1), count = seen.length;
      const source = withSource ? await prefer({ 'words.status': { available: true } }) : null;
      const sourceError = withSource ? prefer({ 'words.status': 'a string' }) : null;
      return { before, initial, updated, errors, cleared, source, sourceError, sourceTold: count !== seen.length, state: exact.extensions.state() };
    }, withSource);
    expect(result.before.error).toBeUndefined();
    expect(result.initial).toEqual({ heard: 'hello' });
    expect(result.updated).toEqual({ heard: 'again', levels: [1, 2], enabled: true });
    expect(result.errors.map(e => e.error)).toEqual([
      'prefer extension: `words.heard` is a string',
      'prefer extension: `words.levels` is a number[]',
      'prefer extension: `words.enabled` is a bool',
      `prefer extension: no source \`words.unknown\` in this app; its module sources are ${withSource ? 'words.status' : 'none'}`,
      `prefer extension: no source \`unknown.heard\` in this app; its module sources are ${withSource ? 'words.status' : 'none'}`,
    ]);
    expect(result.cleared).toEqual({ levels: [1, 2], enabled: true });
    expect(result.sourceTold).toBe(false);
    if (withSource) {
      expect(result.source.error).toBeUndefined();
      expect(result.sourceError.error).toContain('type its JSON');
    }
    expect(result.state.words.preferred).toEqual({ ...result.cleared, ...(withSource ? { status: { available: true } } : {}) });
  } finally { await browser?.close(); server.stop(true); }
});

test('a missing view factory names its package, extension and web target', async () => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await expect(page.evaluate(async () => {
      const { modules } = await import('/host/web-js/modules.js');
      const loader = async () => ({ implementation: () => ({}), roster: {} });
      modules({}, { words: loader }, { 'words-panel': ['words', false, [], {}, '@fixture/words'] });
      await exact.packageViews.make('words-panel', {});
    })).rejects.toThrow('the words extension of @fixture/words has no view factory for <words-panel> on the web JS target');
  } finally { await browser?.close(); server.stop(true); }
});

test('a drive acknowledges the table while package callbacks and later calls keep their order', async () => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      const sub = {implementation:true, agent:{outcome:'string'}};
      const entered = Promise.withResolvers(), initial = Promise.withResolvers(), later = Promise.withResolvers();
      let outcome;
      modules({
        apple:['store.apple',false,{...sub,owner:'@fixture/store/apple',implementationTargets:['ios']},'s'],
        buy:['store.purchase',true,sub,'s'],
        status:['store.status',false,{...sub, admission:'none', permission:{name:'p',field:'state',status:'status'},
          default:{available:false,state:'unknown'}},{available:'b',state:'s'}],
        optional:['other.optional',false,{default:'original'},['?', 's']],
        browse:['network.browse',false,{network:'browse',unsupported:['web']},{services:['[','s']}],
      }, {store:async () => ({implementation:() => ({
        async preferred(values) {
          if (!values.outcome) { entered.resolve(); await initial.promise; }
          if (values.outcome === 'cancel') await later.promise;
          outcome = values.outcome ?? 'idle';
        },
        purchase() { return outcome; },
        status() { return {available:true,state:'unknown'}; }
      })})});
      const e = exact.extensions, buy = () => e.call({extension:'store',send:'purchase'});
      const set = (key, value) => e.prefer({extension:{[key]:value}}, 'drive');
      const startup = buy();
      await entered.promise;
      const acknowledged = set('store.outcome', 'success');
      initial.resolve();
      await acknowledged;
      await startup;
      const first = await buy();
      const changes = set('store.outcome', 'cancel');
      const immediate = !(changes instanceof Promise);
      const second = buy();
      later.resolve();
      await changes;
      set('other.optional', null);
      const absent = await e.call({extension:'other',source:'optional'});
      set('other.optional', 'clear');
      const cleared = await e.call({extension:'other',source:'optional'});
      const network = e.prefer({extension:{'network.browse':[]}}, 'launch');
      const status = await e.call({extension:'store',source:'status'});
      return {first, second:await second, immediate, absent, cleared, network, status};
    });
    expect(result).toEqual({first:'success', second:'cancel', immediate:true, absent:null, cleared:'original', network:{}, status:{available:true,state:'unknown'}});
  } finally { await browser.close(); server.stop(true); }
});

test.each(['cleared', 'conflicting'])('%s preferences cancel the camera clip during module initialization', async change => {
  const server = moduleServer(), browser = await suiteBrowser('chromium', { needs: ['hevc'] });
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async change => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      const camera = await import('/packages/camera/web/index.js');
      rt.clock.agent = true;
      const logs = [], written = new Map();
      const entry = { kind: 'video', state: () => ({ readyState: 'live', enabled: true, muted: false }) };
      modules({}, { camera: async () => ({
        implementation: context => camera.implementation({ ...context, log: line => logs.push(line),
          tracks: { lookup: () => entry }, files: { write: async (path, bytes) => written.set(path, bytes) } }),
        roster: { 'exact-camera': { view: class { constructor({ implementation }) { this.impl = implementation; } } } },
      }) }, { 'exact-camera': ['camera', false, [], { clip: 'record', picture: 'record' }] });
      const prefer = extension => {
        const result = exact.extensions.prefer({ extension });
        if (result.error) throw new Error(result.error);
      };
      const fetch = window.fetch;
      let release, started;
      const held = new Promise(resolve => { release = resolve; });
      const fetching = new Promise(resolve => { started = resolve; });
      window.fetch = async (...args) => { started(); await held; return fetch(...args); };
      prefer({ 'camera.clip': { path: 'packages/camera/fixture/frames.mp4' } });
      let made = false;
      const loading = exact.packageViews.make('exact-camera', {element:document.createElement('div')}).then(view => { made = true; return view; });
      await fetching;
      prefer(change === 'cleared' ? { 'camera.clip': 'clear' }
        : { 'camera.picture': { path: 'packages/camera/fixture/card.jpg' } });
      const initializing = !made;
      release();
      const { impl } = await loading;
      window.fetch = fetch;
      const photo = await impl.takePhoto({ track: 't' });
      const { card } = await import('/packages/camera/web/card.js');
      const expected = Uint8Array.from(atob(card), c => c.charCodeAt(0)), bytes = written.get(photo.path);
      impl.destroy();
      return { initializing, same: bytes.length === expected.length && bytes.every((b, i) => b === expected[i]), logs };
    }, change);
    expect(result.initializing).toBe(true);
    expect(result.same).toBe(true);
    expect(result.logs.some(line => line.includes('clip') && line.includes('sha256'))).toBe(false);
    if (change === 'conflicting') expect(result.logs.some(line => line.includes('cannot both be set'))).toBe(true);
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test.each([false, true])('implementation live readers refresh and share their provider lifetime (data code: %p)', async wrapper => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async wrapper => {
      const rt = await import('/host/web-js/rt.js');
      const { install } = await import('/host/web-js/ts-link.js').then(() => import('/host/web-js/ts-data.js'));
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      install(rt.data);
      let value = 1, changed;
      const releases = [], own = { implementation: true, owner: '@fixture/sensor/own', implementationTargets: ['web'] };
      modules({
        ...(!wrapper ? { common: ['sensor.reading', false, { implementation: true }, 'n', 'never', { track: 's' }, true] } : {}),
        owned: ['sensor.reading', false, own, 'n', 'never', { track: 's' }, true],
      }, { sensor: async () => ({ implementation: context => {
        changed = context.changed;
        return { reading: () => value, release: name => releases.push([name]), releaseArgs: (name, args) => releases.push([name, args]) };
      } }) });
      let owned, common, ownScope, commonScope;
      const track = rt.sig('a');
      rt.mount(() => {
        commonScope = rt.scope(() => { common = rt.res('shared', wrapper ? 'owned' : 'common', () => [['a']], undefined, undefined, 'n', 0); rt.effect(() => common()); });
        ownScope = rt.scope(() => { owned = rt.res('own', wrapper ? 'wrapped' : 'owned', () => wrapper ? [] : [[track()]], undefined, undefined, 'n', 0); rt.effect(() => owned()); });
      });
      globalThis.fixture = { rt, owned, common, releases, ownScope, commonScope, track, change: () => { value++; changed('sensor.reading'); } };
    }, wrapper);
    await page.waitForFunction(() => fixture.owned() === 1 && fixture.common() === 1);
    await page.evaluate(() => fixture.change());
    await page.waitForFunction(() => fixture.owned() === 2 && fixture.common() === 2, null, { timeout: 3000 });
    if (!wrapper) {
      await page.evaluate(() => fixture.rt.commit(() => fixture.rt.W(fixture.track, 'b')));
      await page.waitForFunction(() => fixture.owned.r.settled?.[0]?.[0] === 'b' && !fixture.owned.r.ticket);
      expect(await page.evaluate(() => fixture.releases)).toEqual([]);
    }
    await page.evaluate(() => fixture.rt.commit(() => fixture.rt.end(fixture.ownScope)));
    await page.evaluate(() => Promise.resolve());
    expect(await page.evaluate(() => fixture.releases)).toEqual(wrapper ? [] : [['reading', { track: 'b' }]]);
    await page.evaluate(() => fixture.change());
    await page.waitForFunction(() => fixture.common() === 3);
    await page.evaluate(() => fixture.rt.commit(() => fixture.rt.end(fixture.commonScope)));
    await page.evaluate(() => Promise.resolve());
    expect(await page.evaluate(() => fixture.releases.filter(r => r.length === 1))).toEqual([['reading']]);
  } finally { await browser.close(); server.stop(true); }
});

// LLP 1162 D2. Answer `a` makes `first`, which is held, then `second`; `other` is another answer's call, made after.
(await engineTests(['chromium'])).chromium.each([
  ['wait for the reply before them in their answer, and for no other answer', 'pair'],
  ['go on after one that fails', 'reject'],
  ['made in a later promise reaction wait for every call before them', 'continuation'],
  ['left waiting by an answer that is asked again are not made', 'replace'],
  ['left waiting by a let-go answer that then returns are not made', 'late'],
  ['left waiting by an answer that is given up are not made', 'abandon'],
  ['left by an answer that has returned are made in order', 'settled'],
  ['left by a tool handler that has returned wait their turn and keep its origin', 'tool'],
])('package calls %s', async (_name, mode) => {
  const server = moduleServer(`
    import { Promise } from '/host/web-js/ts-fetch.js';
    const send = (name, track) => __exact_module({ extension: 'sensor', send: name, args: { track } });
    // The second call's arguments change after it is made; \`whole\`: every value in them can be copied.
    const pair = (track, whole = true) => {
      const args = whole ? { at: { track } } : { track, uncopied() {} };
      const calls = [send('first', track).catch(error => error.message), __exact_module({ extension: 'sensor', send: 'second', args })];
      (whole ? args.at : args).track = 'changed after the call';
      return calls;
    };
    export const tools = { pair() { fixture.tool = pair('t')[1]; return 'done'; } };
    export function answer(name, [track]) {
      if (name === 'separate') return send('other', track);
      const calls = pair(track, name !== 'reject');
      if (name === 'continuation') calls.push(Promise.resolve().then(() => {
        const third = send('third', track);
        fixture.madeThird = true;
        return third;
      }));
      const replies = Promise.all(calls).then(values => {
        fixture.replies[track] = values;
        return values.join(',');
      });
      if (name === 'late' && track === 'a') return Promise.race([replies, fixture.early.promise]);
      return name === 'settled' ? Promise.resolve('early') : replies;
    }
  `);
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.evaluate(async mode => {
      const rt = await import('/host/web-js/rt.js');
      const { install } = await import('/host/web-js/ts-link.js').then(() => import('/host/web-js/ts-data.js'));
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      install(rt.data);
      const gates = { a: Promise.withResolvers(), t: Promise.withResolvers(), second: Promise.withResolvers() };
      const started = [], origins = {}, track = rt.sig('a'), values = { first: 1, second: 2, third: 3, other: 4 }, methods = Object.keys(values);
      // Held: the first call of `a` and of the tool handler, and in `continuation` the second of `a`.
      const held = (name, track) => name === 'first' ? gates[track] : name === 'second' && track === 'a' && mode === 'continuation' ? gates.second : null;
      modules(Object.fromEntries(methods.map(name => [name, [`sensor.${name}`, true, { implementation: true }, 'n']])), {
        sensor: async () => ({ implementation: () => Object.fromEntries(methods.map(name => [name, ({ at, track = at.track }, { origin }) => {
          started.push(`${track}:${name}`);
          origins[`${track}:${name}`] = origin;
          const gate = held(name, track);
          return gate ? gate.promise.then(() => values[name]) : values[name];
        }])) }),
      });
      const f = globalThis.fixture = { rt, gates, started, origins, track, replies: {}, early: Promise.withResolvers() };
      rt.mount(() => rt.scope(() => {
        f.pair = rt.res('pair', mode, () => [track()], undefined, undefined, 's', '');
        rt.effect(() => f.pair());
        f.other = rt.res('other', 'separate', () => ['a'], undefined, undefined, 'n', 0);
        rt.effect(() => f.other());
      }));
      f.original = f.pair.r.ticket?.call;
    }, mode);
    // The other answer's call has replied, so a call of `a` that did not wait would have started by now.
    await page.waitForFunction(() => fixture.other() === 4);
    if (mode === 'continuation') await page.waitForFunction(() => fixture.madeThird);
    expect(await page.evaluate(() => fixture.started)).toEqual(['a:first', 'a:other']);
    // A waiting call counts on its answer, which the agent's settle reads.
    if (mode === 'pair') expect(await page.evaluate(() => fixture.original.plain)).toBe(2);
    if (mode === 'settled') await page.waitForFunction(() => fixture.pair() === 'early');
    if (mode === 'replace' || mode === 'late') {
      await page.evaluate(() => fixture.rt.commit(() => fixture.rt.W(fixture.track, 'b')));
      await page.waitForFunction(() => fixture.pair() === '1,2');
    }
    if (mode === 'late') await page.evaluate(() => fixture.early.resolve('late'));
    // As auth.js gives up an answer whose session a newer one replaced.
    if (mode === 'abandon') await page.evaluate(() => fixture.original.abandon());
    if (mode === 'late' || mode === 'abandon') await page.waitForFunction(() => fixture.original.settled);
    // The handler's second call waits though the handler has returned, and starts while an app answer is still out.
    if (mode === 'tool') expect(await page.evaluate(async () => {
      const returned = await fixture.rt.data.tool('pair', {}, new Map(), 'tool');
      await exact.extensions.call({ extension: 'sensor', send: 'other', args: { track: 'j' } });
      const waited = !fixture.started.includes('t:second');
      fixture.gates.t.resolve();
      return [returned, waited, await fixture.tool, fixture.origins['t:first'], fixture.origins['t:second']];
    })).toEqual(['done', true, 2, 'tool', 'tool']);
    await page.evaluate(mode => mode === 'reject' ? fixture.gates.a.reject(new Error('sensor failed')) : fixture.gates.a.resolve(), mode);
    if (mode === 'continuation') {
      await page.waitForFunction(() => fixture.started.includes('a:second'));
      // A call made now has replied, so a third that waited for the first alone would have started by now.
      await page.evaluate(() => exact.extensions.call({ extension: 'sensor', send: 'other', args: { track: 'j' } }));
      expect(await page.evaluate(() => fixture.started)).toEqual(['a:first', 'a:other', 'a:second', 'j:other']);
      await page.evaluate(() => fixture.gates.second.resolve());
    }
    await page.waitForFunction(() => fixture.replies.a);
    const { started, replies } = await page.evaluate(() => ({ started: fixture.started, replies: fixture.replies }));
    if (['replace', 'late', 'abandon'].includes(mode)) {
      expect(started).toEqual(['a:first', 'a:other', ...(mode === 'abandon' ? [] : ['b:first', 'b:second'])]);
      expect(replies.a).toEqual([1, { error: 'AbortError', message: 'the call was let go' }]);
      return;
    }
    const values = [mode === 'reject' ? 'sensor failed' : 1, 2, ...(mode === 'continuation' ? [3] : [])];
    expect(started).toEqual({
      continuation: ['a:first', 'a:other', 'a:second', 'j:other', 'a:third'],
      tool: ['a:first', 'a:other', 't:first', 'j:other', 't:second', 'a:second'],
    }[mode] ?? ['a:first', 'a:other', 'a:second']);
    expect(replies.a).toEqual(values);
    if (mode !== 'settled') await page.waitForFunction(expected => fixture.pair() === expected, values.join(','));
  } finally { await browser?.close(); server.stop(true); }
}, 40000);

test.each([false, true])('implementation names keep their defaults and refuse off-target sends (agent: %p)', async agent => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async agent => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = agent;
      let calls = 0;
      const own = { implementation: true, owner: '@fixture/sensor/apple', implementationTargets: ['ios'] };
      modules({
        reading: ['sensor.reading', false, { ...own, default: { value: 0 }, targets: { web: { value: 7 } } }, { value: 'n' }],
        sample: ['sensor.sample', true, own, { value: 'n' }],
        reset: ['sensor.reset', true, { ...own, effect: true }, 'u'],
      }, { sensor: async () => ({ implementation: () => ({
        reading() { calls++; return { value: 9 }; },
        sample() { calls++; return { value: 9 }; },
        reset() { calls++; },
      }) }) });
      const call = (name, send) => exact.extensions.call({ extension: 'sensor', owner: '@fixture/sensor/apple', [send ? 'send' : 'source']: name, args: {} });
      return { reading: await call('reading', false), sample: await call('sample', true), reset: await call('reset', true), calls };
    }, agent);
    expect(result).toEqual({ reading: { value: 7 }, sample: { error: 'NotSupportedError' }, reset: { error: 'NotSupportedError' }, calls: 0 });
  } finally { await browser?.close(); server.stop(true); }
});

test('a package without a web implementation honors source defaults and explicit refusals', async () => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { clock } = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      modules({
        status: ['device.status', false, { default: { available: true, count: 0 }, targets: { web: { available: false } } }, { available: 'b', count: 'n' }],
        optional: ['device.optional', false, { default: null }, ['?', 's']],
        missing: ['device.missing', false, {}, ['?', 's']],
        refused: ['device.refused', false, { default: 'present', unsupported: ['web'] }, 's'],
      }, { device: async () => ({ implementation: null }) });
      const read = source => exact.extensions.call({ extension: 'device', source, args: {} });
      const answers = [];
      for (const agent of [false, true]) {
        clock.agent = agent;
        answers.push(await Promise.all(['status', 'optional', 'missing', 'refused'].map(read)));
      }
      return answers;
    });
    const refused = { error: 'NotSupportedError' };
    const expected = [{ available: false, count: 0 }, null, refused, refused];
    expect(result).toEqual([expected, expected]);
  } finally { await browser.close(); server.stop(true); }
});

test.each([false, true])('an implementation receives another package fixture only under the agent (agent: %p)', async agent => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async agent => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = agent;
      modules({
        displays: ['displays.list', false, { default: { width: 80 } }, { width: 'n' }],
        capture: ['capture.still', true, { implementation: true, from: 'displays.list' }, { width: 'n' }],
      }, { capture: async () => ({ implementation: () => ({ still: (_, how) => how.preferred ?? { width: 0 } }) }) });
      const call = () => exact.extensions.call({ extension: 'capture', send: 'still' });
      const initial = await call();
      exact.extensions.prefer({ extension: { 'displays.list': { width: 160 } } });
      return { initial, preferred: await call() };
    }, agent);
    expect(result).toEqual({ initial: { width: agent ? 80 : 0 }, preferred: { width: agent ? 160 : 0 } });
  } finally { await browser.close(); server.stop(true); }
});

test('a directory path option admits an app root and one trailing slash', async () => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { setAppGrantSet } = await import('/host/web-js/admission.js');
      const { modules } = await import('/host/web-js/modules.js');
      setAppGrantSet({ version: 1, entries: [[1, 'fs.write app:/tmp', ['fs-write', 'app:', 'tmp'], null]], error: null, seal: '130293dc1db0c4d5' });
      const paths = { directory: { type: 'path', access: 'write', directory: true } };
      modules({ still: ['capture.still', true, { implementation: true, paths }, 'b'] },
        { capture: async () => ({ implementation: () => ({ still: () => true }) }) });
      const call = directory => exact.extensions.call({ extension: 'capture', send: 'still', args: { directory } });
      const given = ['app:/tmp', 'app:/tmp/freeze/', 'app:/tmp//', 'app:/', 'app:/data'];
      return Object.fromEntries(await Promise.all(given.map(async d => [d, (await call(d))?.error ?? null])));
    });
    expect(Object.entries(result).map(([d, e]) => [d, e === null])).toEqual([
      ['app:/tmp', true], ['app:/tmp/freeze/', true], ['app:/tmp//', false], ['app:/', false], ['app:/data', false]]);
  } finally { await browser.close(); server.stop(true); }
});

test('screen fixtures publish through one file transaction and preserve old files on refusal', async () => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href + '?agent&storage=capture');
    const result = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      const { implementation } = await import('/packages/screen-capture/web/index.js');
      rt.clock.agent = true; rt.data.appId = 'test.capture';
      let capture, files;
      modules({ ready: ['capture.ready', false, { implementation: true }, 'b'] }, {
        capture: async () => ({ implementation(context) {
          files = context.files; capture = implementation(context);
          return { ready: () => true };
        } }),
      });
      await exact.extensions.call({ extension:'capture', source:'ready' });
      const directory = 'app:/tmp/My Captures';
      // Each capture names its images by a random id (screen-capture/web `captureId`): pinned here, so the test
      // knows the paths before a capture writes them.
      crypto.getRandomValues = bytes => bytes.fill(0);
      const paths = [0, 1].map(n => directory + '/screen-' + '0'.repeat(32) + '-' + n + '.png');
      await files.write(paths[0], new Uint8Array([7]));
      await files.mkdir(paths[1]);
      const screens = [{left:0, top:0, width:64, height:40, devicePixelRatio:1.25},
        {left:64, top:0, width:80, height:40, devicePixelRatio:2}];
      const take = () => capture.captureScreens({directory}, {request:1, preferred:{screens}});
      // The second destination fails after the first write has entered the transaction.
      const failed = await take();
      const preserved = Array.from(new Uint8Array(await files.read(paths[0])));
      await files.remove(paths[1]);
      await files.write(paths[1], new Uint8Array([8]));
      const aborted = await files.putAll(paths.map(path => ({path, blob:new Blob(['replacement'])})),
        () => new DOMException('cancelled', 'AbortError')).catch(error => error.name);
      const afterAbort = await Promise.all(paths.map(async path => Array.from(new Uint8Array(await files.read(path)))));
      const answer = await take();
      const sizes = await Promise.all(paths.map(async path => {
        const image = await createImageBitmap(new Blob([await files.read(path)]));
        const size = [image.width, image.height]; image.close(); return size;
      }));
      return {failed, preserved, aborted, afterAbort, written:answer.captures.map(c => c.path), paths, sizes};
    });
    expect(result.failed.error).toBe('EncodingError');
    expect(result.preserved).toEqual([7]);
    expect(result.aborted).toBe('AbortError');
    expect(result.afterAbort).toEqual([[7], [8]]);
    expect(result.written).toEqual(result.paths);
    expect(result.sizes).toEqual([[80, 50], [160, 80]]);
  } finally { await browser.close(); server.stop(true); }
});

test.each([false, true])('implementation owners separate calls and explicit overrides use substitutes (agent: %p)', async agent => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async agent => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = agent;
      let instances = 0, calls = 0;
      const own = { implementation: true, implementationTargets: ['web'] };
      modules({
        shared: ['sensor.reading', false, { default: 3 }, 'n'],
        first: ['sensor.reading', false, { ...own, owner: '@fixture/first', default: 1 }, 'n'],
        second: ['sensor.reading', false, { ...own, owner: '@fixture/second', implementationOverrides: ['web'], default: 2 }, 'n'],
        send: ['sensor.sample', true, { ...own, owner: '@fixture/second', implementationOverrides: ['web'] }, 'n'],
      }, { sensor: async () => ({ implementation: () => {
        instances++;
        return { reading() { calls++; return 9; }, sample() { calls++; return 9; } };
      } }) });
      const call = (owner, name = 'reading', send = false) => exact.extensions.call({ extension: 'sensor', ...(owner ? { owner } : {}), [send ? 'send' : 'source']: name });
      return { shared: await call(), first: await call('@fixture/first'), second: await call('@fixture/second'), send: await call('@fixture/second', 'sample', true), instances, calls, state: exact.extensions.state() };
    }, agent);
    expect(result.shared).toBe(agent ? 3 : 9);
    expect(result.first).toBe(9);
    expect(result.second).toBe(2);
    expect(result.send).toEqual({ error: 'NotSupportedError' });
    expect(result.instances).toBe(1);
    expect(result.calls).toBe(agent ? 1 : 2);
    expect(result.state.sensor.names['reading#@fixture/second']).toEqual({ owner: '@fixture/second', route: 'substitute' });
  } finally { await browser?.close(); server.stop(true); }
});

test('a data-code reader asleep under its when stays listed and lets its provider go', async () => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { install } = await import('/host/web-js/ts-link.js').then(() => import('/host/web-js/ts-data.js'));
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      install(rt.data);
      const releases = [], open = rt.sig(true), own = { implementation: true, owner: '@fixture/sensor/own', implementationTargets: ['web'] };
      modules({ owned: ['sensor.reading', false, own, 'n', 'never', { track: 's' }, true] },
        { sensor: async () => ({ implementation: () => ({ reading: () => 1, release: name => releases.push(name) }) }) });
      const asked = () => [];
      asked.gate = () => open();
      let read;
      rt.mount(() => { read = rt.res('own', 'wrapped', asked, undefined, undefined, 'n', 0); rt.effect(() => read()); });
      globalThis.fixture = { rt, read, open, releases };
    });
    await page.waitForFunction(() => fixture.read() === 1);
    await page.evaluate(() => fixture.rt.commit(() => fixture.rt.W(fixture.open, false)));
    await page.evaluate(() => Promise.resolve());
    expect(await page.evaluate(() => ({ readers: exact.extensions.state().sensor.readers, releases: fixture.releases })))
      .toEqual({ readers: { 'reading#@fixture/sensor/own': ['own'] }, releases: ['reading'] });
  } finally { await browser.close(); server.stop(true); }
});

test('an implementation-owned ticket names its declared request', async () => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const holds = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      const own = { implementation: true, owner: '@fixture/sensor/apple', implementationTargets: ['web'] };
      modules({ sample: ['sensor.sample', true, { ...own, choose: true }, 'n'] }, { sensor: async () => ({ implementation: () => ({ sample: () => 1 }) }) });
      exact.extensions.call({ extension: 'sensor', owner: '@fixture/sensor/apple', send: 'sample', args: { count: 2 } });
      await new Promise(r => setTimeout(r, 0));
      return exact.extensions.holds();
    });
    expect(holds.map(h => [h.name, h.device.args.request])).toEqual([['sensor.sample#@fixture/sensor/apple', 'sample']]);
  } finally { await browser?.close(); server.stop(true); }
});

const run = (cmd, args, cwd) => {
  const r = spawnSync(cmd, args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')}: ${r.stdout}\n${r.stderr}`);
};

const INTERFACE = {
  kind: 'interface', name: '@fixture/sensor', version: '1.0.0',
  grants: ['device.microphone'], substitute: 'implementation',
  permission: { name: 'microphone', status: 'sensorStatus', field: 'state', denied: 'NotAllowedError' },
  shapes: {
    SensorStatus: { available: 'bool', state: 'enum<unknown|granted|prompt|denied>' },
    Reading: { id: 'string', level: 'number', muted: 'bool' },
  },
  names: [
    { source: 'sensorStatus', live: true, answers: 'SensorStatus', substitute: { default: { available: true } } },
    { send: 'open', request: true, origin: 'app', foreground: true, options: { slow: 'option<bool>' }, answers: 'Reading', handles: { id: 'track' } },
    { source: 'level', live: true, poll: { option: 'interval', default: 100 }, options: { track: 'string', interval: 'option<number>' }, answers: 'Reading' },
  ],
};

// Each call is recorded on the page (`__sensor`); `open(slow=true)` answers after 5 s of wall time, so a second
// open overtakes it (300 ms was sometimes over before a loaded machine's next tap, and nothing was overtaken; a
// settle waits for the answer either way). A level reads the session's clock.
const IMPLEMENTATION = `export function implementation({ agent, now }) {
  const seen = globalThis.__sensor = { agent, opened: [], levels: [], releases: [], disposed: [], preferred: [] };
  let n = 0;
  return {
    open(args) {
      const id = 't' + ++n;
      seen.opened.push(id);
      const reading = { id, level: 0, muted: false };
      return args.slow ? new Promise(done => setTimeout(() => done(reading), 5000)) : reading;
    },
    level(args, extra) { seen.levels.push([args, now(), extra?.preferred ?? null]); return { id: args.track, level: now(), muted: false }; },
    releaseArgs(name, args) { seen.releases.push([name, args]); },
    release(name) { seen.releases.push([name]); },
    dispose(ids) { seen.disposed.push(...ids); },
    preferred(values) { seen.preferred.push(values); },
  };
}
`;

const CONTRACT = `use open, level, sensorStatus, SensorStatus, Reading from "@fixture/sensor"

component Fixture
  state track = "a"
  resource status = sensorStatus() as shape SensorStatus else empty()
  resource meter = level(track=track, interval=100) as shape Reading
  mutation opened as shape Reading
  action start
    send opened = open()
  action startSlow
    send opened = open(slow=true)
  action moveB
    track = "b"
  view
    column gap=8 padding=16
      text status.state testId="status"
      text \`\${meter.id} \${meter.level} \${meter.muted}\` testId="meter"
      match opened
        case some(r)
          text r.id testId="opened"
        case none
          text "none" testId="opened"
      button press=start testId="start"
        text "Open"
      button press=startSlow testId="slow"
        text "Open slowly"
      button press=moveB testId="move"
        text "Track b"
`;

/** The interface package and the app, outside the tree; the app's built page. */
function fixture() {
  const dir = mkdtempSync(join(tmpdir(), 'exact-module-seam-')), pkg = join(dir, 'sensor'), app = join(dir, 'seamfixture');
  mkdirSync(join(pkg, 'web'), { recursive: true });
  writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: '@fixture/sensor', version: '1.0.0', exports: { '.': './exact.json', './web': './web/exact.json' } }));
  writeFileSync(join(pkg, 'exact.json'), JSON.stringify(INTERFACE));
  writeFileSync(join(pkg, 'web/exact.json'), JSON.stringify({ kind: 'implementation', implements: '@fixture/sensor@^1.0', platform: 'web', targets: ['web'], sources: { javascript: ['index.js'] } }));
  writeFileSync(join(pkg, 'web/index.js'), IMPLEMENTATION);
  run('bun', [resolve(root, 'scripts/exact.mjs'), 'new', app], root);
  writeFileSync(join(app, 'app.contract'), CONTRACT);
  rmSync(join(app, 'app.test.contract'), { force: true });
  const id = JSON.parse(readFileSync(join(app, 'app.json'), 'utf8')).app.id;
  writeFileSync(join(app, 'app.ts'), `export const appId = '${id}';\nexport const grants = 'device.microphone purpose.microphone';\nexport const answer = () => { throw new Error('no data source'); };\n`);
  mkdirSync(join(app, 'strings'), { recursive: true });
  writeFileSync(join(app, 'strings/en.json'), JSON.stringify({ 'purpose.microphone': 'The seam fixture reads a level.' }));
  const manifest = JSON.parse(readFileSync(join(app, 'package.json'), 'utf8'));
  manifest.dependencies = { ...manifest.dependencies, '@fixture/sensor': `file:${pkg}` };
  writeFileSync(join(app, 'package.json'), JSON.stringify(manifest, null, 2));
  run('bun', ['install', '--offline'], app);
  run('bun', ['exact.mjs', 'web-build', '--render', 'none'], app);
  return { dir, dist: join(app, 'target/web-dist') };
}

function serveFixture(dist, opener = open) {
  const types = { '.js': 'text/javascript', '.html': 'text/html', '.wasm': 'application/wasm', '.json': 'application/json', '.css': 'text/css' };
  const missing = [];
  const server = Bun.serve({ port: 0, async fetch(req) {
    const url = new URL(req.url), asked = url.pathname;
    const file = Bun.file(join(dist, asked === '/' ? 'index.html' : asked.slice(1)));
    const response = (await file.exists())
      ? new Response(file, { headers: { 'content-type': types[extname(asked)] ?? 'text/html' } })
      // Bun otherwise adds this header when sending, after the diagnostic reads it.
      : new Response('not found', { status: 404, headers: { 'content-type': 'text/plain;charset=utf-8' } });
    if (response.status === 404) missing.push(
      `${req.method} ${asked}${url.search} -> ${response.status}\n` +
      `  file: ${file.name}\n  content-type: ${response.headers.get('content-type')}\n` +
      `  referer: ${req.headers.get('referer') ?? '(none)'}`,
    );
    return response;
  } });
  return {
    server,
    async open() {
      try {
        return await opener({ host: 'web', url: `http://127.0.0.1:${server.port}/`, webDist: dist });
      } catch (error) {
        throw new Error(`${error.message}\nStatic server at ${server.url} (${dist}):\n` +
          (missing.join('\n') || 'no missing resources'), { cause: error });
      }
    },
  };
}

test('a failed seam fixture boot names missing static resources', async () => {
  const dist = mkdtempSync(join(tmpdir(), 'exact-module-seam-missing-'));
  const cause = new Error('fixture page could not boot');
  const served = serveFixture(dist, async ({ host, url, webDist }) => {
    expect(host).toBe('web');
    expect(webDist).toBe(dist);
    const response = await fetch(new URL('/missing-seam.js?probe=1', url), { headers: { referer: url } });
    expect(response.status).toBe(404);
    expect(response.headers.get('content-type')).toBe('text/plain;charset=utf-8');
    expect(await response.text()).toBe('not found');
    throw cause;
  });
  try {
    const failure = await served.open().then(() => null, error => error);
    expect(failure).toBeInstanceOf(Error);
    expect(failure.message).toContain(cause.message);
    expect(failure.message).toContain('GET /missing-seam.js?probe=1 -> 404');
    expect(failure.message).toContain(join(dist, 'missing-seam.js'));
    expect(failure.message).toContain('content-type: text/plain;charset=utf-8');
    expect(failure.message).toContain(`referer: http://127.0.0.1:${served.server.port}/`);
    expect(failure.cause).toBe(cause);
  } finally {
    served.server.stop(true);
    rmSync(dist, { recursive: true, force: true });
  }
});

test('an implementation that is its own substitute answers under the agent, behind admission and its ticket', async () => {
  const { dir, dist } = fixture();
  const served = serveFixture(dist);
  let s;
  try {
    s = await served.open();
    const seen = () => s.carrier.evaluate('globalThis.__sensor ?? null');
    const texts = async () => {
      const { nodes } = await s.tree(), byId = new Map(nodes.map(n => [n.id, n]));
      const text = n => n.props?.text ?? n.children.map(c => text(byId.get(c))).join('');
      return Object.fromEntries(nodes.filter(n => n.props?.testId).map(n => [n.props.testId, text(n)]));
    };
    await s.clock('settle');
    // The permission is the runner's under the agent: its status is not asked of the implementation.
    expect((await texts()).status).toBe('prompt');
    const extensions = (await s.state()).extensions.sensor;
    expect(extensions).toMatchObject({ agent: true, permission: 'prompt' });
    expect((await seen()).agent).toBe(true);
    expect((await texts()).meter).toBe('a 0 false');

    // A request while `prompt` waits on a ticket before the implementation hears of it.
    await s.tap('start');
    await s.clock('settle');
    expect((await seen()).opened).toEqual([]);
    const ticket = (await s.state()).pending.find(p => p.device?.capability === 'permission').ticket;
    await s.op({ op: 'tap', ticket, choice: 'allow' });
    await s.clock('settle');
    expect((await seen()).opened).toEqual(['t1']);
    expect((await texts()).opened).toBe('t1');

    // The preferred value reaches the implementation and is laid over its answer.
    await s.prefer({ extension: 'sensor.level={"muted":true}' });
    await s.clock('settle');
    expect((await seen()).preferred.at(-1).level).toEqual({ muted: true });
    expect((await texts()).meter).toMatch(/ true$/);

    // A jump across many periods polls once, and its reply waits for the answer.
    const before = (await seen()).levels.length;
    await s.clock('+1000');
    expect((await seen()).levels.length).toBe(before + 1);
    expect(Number((await texts()).meter.split(' ')[1])).toBeGreaterThanOrEqual(1000);

    // A reader's new arguments go to the implementation before the old group is released.
    await s.tap('move');
    await s.clock('settle');
    expect((await seen()).releases).toEqual([['level', { track: 'a', interval: 100 }]]);
    expect((await texts()).meter).toMatch(/^b /);

    // A reply overtaken before it landed is dropped, and its handles disposed of.
    await s.tap('slow');
    await s.tap('start');
    // Settle once: it waits for the slow reply, in flight for 5 s, which is dropped as it lands
    await s.clock('settle');
    expect((await seen()).disposed).toEqual(['t2']);
    expect((await texts()).opened).toBe('t3');
  } finally {
    await s?.close?.();
    served.server.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 600_000);

// A page's app-scoped list (LLP 1133.030 D12 item 2) in a real page: what a send, a due time and a DOM event see.
test.each(['send', 'extension', 'key', 'frame'])('an app list is current where %s reads it', async mode => {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    const local = resolve(root, '.' + path);
    const file = existsSync(local) ? local : resolve(root, 'host/web', path.split('/').at(-1));
    return existsSync(file) ? new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } }) : new Response('Not found', { status: 404 });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(`${server.url}?agent&epoch=100000&storage=one`);
    await page.evaluate(async mode => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true; rt.data.appId = 'review-list';
      const rows = {}, list = extension => ({ state: 'alarms', key: 'tag', scope: 'app', due: {
        after: 'duration', into: 'at', fires: { state: `${extension}-fired` },
      }, tap: { choices: { stop: { retire: true } } } });
      for (const extension of (mode === 'extension' ? ['first', 'second'] : ['first'])) {
        rows[extension] = [`${extension}.schedule`, true, { effect: true, list: list(extension) }, null, 'always', {}];
        rows[`${extension}Read`] = [`${extension}.read`, false, { listed: { state: 'alarms', fields: ['tag', 'state', 'delivered'] } }, ['[', {}], '', {}];
      }
      rows.patch = ['first.patch', true, { effect: true, update: { state: 'alarms', key: 'tag', set: { a: true } } }, null, 'always', {}];
      modules(rows);
      globalThis.schedule = (tag, extension = 'first') => exact.extensions.call({ extension, send: 'schedule', args: { tag, duration: 10 } });
      globalThis.entries = extension => exact.extensions.call({ extension, source: 'read' });
      globalThis.rt = rt;
    }, mode);
    if (mode === 'send') {
      // The runner applies a send, or refuses it, before the call returns.
      expect(await page.evaluate(() => {
        rt.Hosts.first('app', { tag: 'a', duration: 10 });
        const listed = exact.extensions.declared().alarms.map(e => e.tag);
        rt.Hosts.patch('app', { tag: 'a' });
        const patched = exact.extensions.declared().alarms[0].a;
        rt.Hosts.patch('app', { tag: 'missing' });
        return { listed, patched, refused: rt.journal.at(-1) };
      })).toEqual({ listed: ['a'], patched: true, refused: 't=0 patch: refused: NotFoundError' });
    } else if (mode === 'extension') {
      await page.evaluate(() => schedule('same')); await page.evaluate(() => schedule('same', 'second'));
      await page.evaluate(() => { rt.advance(10); });
      expect(await page.evaluate(() => entries('first'))).toEqual([{ tag: 'same', state: 'first-fired', delivered: true }]);
      expect(await page.evaluate(() => entries('second'))).toEqual([{ tag: 'same', state: 'second-fired', delivered: true }]);
      expect(await page.evaluate(() => exact.extensions.declared().alarms.map(e => e.state))).toEqual(['second-fired']);
    } else if (mode === 'key') {
      // The due entry fires before the event's handler runs, which decides the default as it returns.
      await page.evaluate(() => schedule('key'));
      expect(await page.evaluate(async () => {
        const { on, onKey } = await import('/host/web-js/events.js');
        const { preventDefault, stopPropagation } = await import('/host/web-js/commands.js');
        rt.useCommands({ preventDefault, stopPropagation });
        const input = document.createElement('input'); document.body.append(input);
        const seen = [], announced = [];
        exact.announceModule = key => { if (key === 'first.read') announced.push(exact.extensions.declared().alarms[0].delivered); };
        rt.every(10, () => { seen.push(exact.extensions.declared().alarms[0].delivered); return true; }, true, 'due');
        on(input, 'keydown', () => { seen.push('key'); rt.Hosts.preventDefault(); rt.Hosts.stopPropagation(); }, onKey);
        on(document.body, 'keydown', () => seen.push('bubble'), onKey);
        rt.clock.now = 10;
        const event = new KeyboardEvent('keydown', { key: 'a', bubbles: true, cancelable: true });
        input.dispatchEvent(event);
        return { seen, prevented: event.defaultPrevented, announced, due: rt.journal.filter(l => l.includes(': due')).length };
      })).toEqual({ seen: [true, 'key'], prevented: true, announced: [true], due: 1 });
    } else {
      expect(await page.evaluate(async () => {
        const callbacks = [], seen = [];
        performance.now = () => 0;
        globalThis.requestAnimationFrame = callback => { callbacks.push(callback); return callbacks.length; };
        globalThis.cancelAnimationFrame = () => {};
        const { timerWaits } = await import('/host/web-js/timer-waits.js'); timerWaits();
        rt.every(0, () => { seen.push('wait'); return true; }, true, 'wait', 1);
        rt.frames(() => { seen.push('frame'); return true; }, 'frame');
        rt.clock.agent = false;
        rt.paint();
        callbacks.shift()(performance.now());
        rt.clock.agent = true;
        return seen;
      })).toEqual(['wait', 'frame']);
    }
  } finally { await browser?.close(); server.stop(true); }
}, 30000);

test('a clock move runs what an implementation registered, never its own names', async () => {
  const server = moduleServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { install } = await import('/host/web-js/ts-link.js').then(() => import('/host/web-js/ts-data.js'));
      const { modules } = await import('/host/web-js/modules.js');
      const { advance } = await import('/host/web-js/clock.js');
      rt.clock.agent = true;
      install(rt.data);
      const seen = [], own = { implementation: true, owner: '@fixture/sensor/own', implementationTargets: ['web'] };
      modules({ owned: ['sensor.reading', false, own, 'n', 'never', { track: 's' }, true] },
        { sensor: async () => ({ implementation: ({ clocked }) => {
          clocked(() => seen.push('clocked'));
          return { reading: () => 1, clock: args => args.offset + 1 };
        } }) });
      let read;
      rt.mount(() => { read = rt.res('own', 'wrapped', () => [], undefined, undefined, 'n', 0); rt.effect(() => read()); });
      globalThis.fixture = { read, seen, advance };
    });
    await page.waitForFunction(() => fixture.read() === 1);
    expect(await page.evaluate(() => { fixture.advance(100); return fixture.seen; })).toEqual(['clocked']);
  } finally { await browser.close(); server.stop(true); }
});

test('an input-gated read requires the calling source’s grant in a mixed app', async () => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const refused = await page.evaluate(async () => {
      const { clock, data, Origin } = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      const { unionGrantSets } = await import('/host/web-js/admission.js');
      clock.agent = true;
      data.grants = 'clipboard.read';
      const row = ['clipboard.readText', true, { origin: 'input', implementation: true, nameGrants: ['clipboard.read'] }, 's'];
      modules({ readText: row }, { clipboard: async () => { throw new Error('ungranted read reached the implementation'); } });
      return Origin.run('app', () => Origin.callData({ extension: 'clipboard', send: 'readText', args: {} }, () => true, true, unionGrantSets()), true);
    });
    expect(refused).toEqual({ error: 'NotAllowedError' });
  } finally { await browser.close(); server.stop(true); }
});

test('the agent clock delivers a show posted by a click at the same instant', async () => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      const heard = [];
      const list = { state: 'notifications', key: 'tag', launch: 'notification', tap: { event: 'click' }, show: { event: 'show' } };
      modules({ post: ['lab.post', true, { list, effect: true }] }, {}, {}, {
        'lab.click': [() => () => { heard.push('click'); rt.Hosts.post('app', { tag: 'lab' }); }, 'activation', 16, [], 'clicked'],
        'lab.show': [() => () => heard.push(rt.clock.now), 'emit', 16, [], 'shown'],
      });
      exact.extensions.launch({ launch: 'notification', entry: { tag: 'initial' } });
      await Promise.resolve();
      // Cross a browser task boundary with the agent clock frozen.
      await new Promise(resolve => setTimeout(resolve, 0));
      const before = heard.slice();
      exact.extensions.launch({ launch: 'notification', entry: { tag: 'second' } });
      await Promise.resolve();
      rt.advance(0);
      return { before, after: heard };
    });
    expect(result).toEqual({ before: ['click'], after: ['click', 0, 'click', 0] });
  } finally { await browser?.close(); server.stop(true); }
});

test('context.asset answers a file the generation has under assets/, by LLP 1067.001 D1, on the JS and wasm targets', async () => {
  // The generation's asset files, which the build binds into modules.js (host/web-js/build.mjs).
  // The trailing entries match URL/invalid forms so a missing file cannot make those rejections pass.
  const shipped = ['x.png', 'sub/nested.png', 'assets/x.png', 'a'.repeat(128), 'my pin.png', 'a%2fsecret', '..%2fsecret', 'x.png?v=1#top',
    'pins/store:night.png', 'data:,pin', 'app:/data/pin.png', 'pin:blue.png', 'data:image', 'assets\\x.png', 'é.png', 'a'.repeat(129), '.', 'sub/'];
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const url = new URL(request.url), path = url.pathname;
    if (path === '/') {
      const base = url.searchParams.get('base');
      return new Response(`${base ? `<base href="${base}">` : ''}<div id="exact-root"></div>`, { headers: { 'content-type': 'text/html' } });
    }
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/host/web-js/modules.js') {
      const source = readFileSync(resolve(root, 'host/web-js/modules.js'), 'utf8');
      if (!source.includes('const APP_ASSETS = null;')) throw new Error('modules.js no longer declares APP_ASSETS');
      return new Response(source.replace('const APP_ASSETS = null;', `const APP_ASSETS = ${JSON.stringify(shipped)};`), { headers: { 'content-type': 'text/javascript' } });
    }
    const local = resolve(root, '.' + path);
    const file = existsSync(local) ? local : resolve(root, 'host/web', path.split('/').at(-1));
    return existsSync(file) ? new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } }) : new Response('Not found', { status: 404 });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const cases = [
      { base: null, prefix: '/' },
      { base: '/.exact/root/web/releases/' + 'a'.repeat(64) + '/', prefix: './' },
      { base: '/.exact/gen/' + 'b'.repeat(32) + '/', prefix: './' },
    ];
    for (const { base, prefix } of cases) {
      const page = await browser.newPage();
      await page.goto(base ? `${server.url.href}?base=${encodeURIComponent(base)}` : server.url.href);
      const out = await page.evaluate(async () => {
        const { modules } = await import('/host/web-js/modules.js');
        let ctx;
        modules(
          { probe: ['assetprobe.probe', true, { implementation: true }, 's'] },
          { assetprobe: async () => ({ implementation: context => { ctx = context; return { probe: () => 'ok' }; } }) },
        );
        await exact.extensions.call({ extension: 'assetprobe', send: 'probe' });
        const nothing = [
          '', 'assets/', '../secret', 'assets/../x', 'assets/sub/../x', 'assets/./x', '.', 'assets/.', '..%2fsecret', 'sub/', 'assets/sub/',
          '/assets/x.png', '/etc/passwd', 'https://example.com/x.png', 'http://example.com/x.png', 'file:///etc/passwd',
          'data:image/png;base64,AA==', 'data:,pin', 'assets/data:,pin', 'app:/data/pin.png', 'assets/app:/data/pin.png',
          'pin:blue.png', 'assets/pin:blue.png', 'data:image', 'assets\\x.png', 'é.png', 'a'.repeat(129), 'a\0b', null, undefined,
          // A directory, and a file the generation does not have.
          'sub', 'assets/sub', 'missing.png', 'assets/missing.png',
        ];
        return {
          bare: ctx.asset('x.png'),
          prefixed: ctx.asset('assets/x.png'),
          nested: ctx.asset('sub/nested.png'),
          nestedPrefixed: ctx.asset('assets/sub/nested.png'),
          doublePrefixed: ctx.asset('assets/assets/x.png'),
          maxLen: ctx.asset('a'.repeat(128)),
          spaced: ctx.asset('my pin.png'),
          encodedSlash: ctx.asset('assets/a%2fsecret'),
          queryLike: ctx.asset('assets/x.png?v=1#top'),
          // Only a first segment's colon is a URL's scheme.
          colon: [ctx.asset('pins/store:night.png'), ctx.asset('assets/pins/store:night.png')],
          nothing: nothing.map(p => [String(p), ctx.asset(p)]),
        };
      });
      await page.close();
      expect(out.bare).toBe(`${prefix}assets/x.png`);
      expect(out.prefixed).toBe(out.bare);
      expect(out.nested).toBe(`${prefix}assets/sub/nested.png`);
      expect(out.nestedPrefixed).toBe(out.nested);
      expect(out.doublePrefixed).toBe(`${prefix}assets/assets/x.png`);
      expect(out.maxLen).toBe(`${prefix}assets/${'a'.repeat(128)}`);
      expect(out.spaced).toBe(`${prefix}assets/my%20pin.png`);
      expect(out.encodedSlash).toBe(`${prefix}assets/a%252fsecret`);
      expect(out.queryLike).toBe(`${prefix}assets/x.png%3Fv%3D1%23top`);
      expect(out.colon).toEqual([`${prefix}assets/pins/store%3Anight.png`, `${prefix}assets/pins/store%3Anight.png`]);
      for (const [label, value] of out.nothing) expect(value, label).toBeNull();
    }

    // The wasm target's package host: a development page's dev generation, else the files staged beside the page.
    const wasmPage = await browser.newPage();
    await wasmPage.goto(server.url.href);
    const wasmOut = await wasmPage.evaluate(async () => {
      const { packageHost } = await import('/host/web/wasm/package-views.js');
      globalThis.exact = { assetURL: u => `/resolved${u}`, nativeHost: ({ packages }) => ({ packages }), compat: { inputs: { app: 'test.wasm' } } };
      const answers = async devAssets => {
        let ctx;
        const host = { incarnation: 1, devAssets, packageViewOwners: { 'probe-view': 'probe' } };
        const bound = { probe: async () => ({ implementation: context => { ctx = context; return {}; }, roster: { 'probe-view': { view: class {} } } }) };
        const native = packageHost({ 'probe-view': ['probe', false, [], {}, 'probe'] }, bound, { host, generation: 1, agentMode: false, now: () => 0, foreground: () => true, changed: () => {} }, { log: () => {} }, true, ['built.png', 'data:,pin', 'app:/data/pin.png']);
        await native.packages.make('probe-view', { element: document.createElement('div') });
        const live = ['dev.png', 'assets/dev.png', '.pins/shop.png', 'assets/.pins/shop.png', '.hidden.png', 'built.png', 'missing.png', '../secret', 'https://example.com/x.png', 'data:,pin', 'app:/data/pin.png'].map(p => ctx.asset(p));
        host.incarnation = 2;
        if (devAssets) host.devAssets = new Map([['assets/next.png', { url: 'http://127.0.0.1/gen2/assets/next.png' }]]);
        host.packageViews.dispose();
        return { live, retired: ['dev.png', 'next.png', 'built.png'].map(p => ctx.asset(p)) };
      };
      return { dev: await answers(new Map([
        ['assets/dev.png', { url: 'http://127.0.0.1/gen/assets/dev.png' }],
        ['assets/.pins/shop.png', { url: 'http://127.0.0.1/gen/assets/.pins/shop.png' }],
        ['assets/.hidden.png', { url: 'http://127.0.0.1/gen/assets/.hidden.png' }],
        ['assets/data:,pin', { url: 'http://127.0.0.1/gen/assets/data%3A%2Cpin' }],
        ['assets/app:/data/pin.png', { url: 'http://127.0.0.1/gen/assets/app%3A/data/pin.png' }],
      ])), release: await answers(null) };
    });
    await wasmPage.close();
    expect(wasmOut).toEqual({
      dev: { live: ['/resolved/assets/dev.png', '/resolved/assets/dev.png', null, null, null, null, null, null, null, null, null], retired: [null, null, null] },
      release: { live: [null, null, null, null, null, '/resolved/assets/built.png', null, null, null, null, null], retired: [null, null, null] },
    });
  } finally { await browser?.close(); server.stop(true); }
});

test('let-go data-code arrival write waiting on permission releases without replacing a live write', async () => {
  const server = moduleServer();
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const out = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      const arrival = { field: 'field', from: 'tags', status: 'nfcStatus', scan: 'scan', write: 'write', lock: 'makeReadOnly', reading: 'reading', readingerror: 'readingerror' };
      const sub = { permission: { name: 'nfc', status: 'nfcStatus', field: 'state', denied: 'NotAllowedError' }, arrival };
      modules({ lockTag: ['nfc.makeReadOnly', true, sub, 's', 'always'], writeTag: ['nfc.write', true, sub, 's', 'always'] }, {}, {});
      let droppedKept = true, liveResolved = null;
      const livePromise = exact.extensions.call(
        { extension: 'nfc', send: 'makeReadOnly', origin: 'app', args: {} },
        () => true,
      );
      livePromise.then(v => { liveResolved = v; });
      const droppedPromise = exact.extensions.call(
        { extension: 'nfc', send: 'write', origin: 'app', args: { message: { records: [{ recordType: 'text', data: 'old' }] } } },
        () => droppedKept,
      );
      const permTicket = exact.extensions.holds()[0].ticket;
      droppedKept = false;
      const ans = exact.extensions.answer({ op: 'tap', ticket: permTicket, choice: 'allow' });
      const dropped = await droppedPromise;
      await Promise.resolve();
      const heldAfter = exact.extensions.holds().map(h => ({ name: h.name, request: h.device.args.request }));
      return { ans, dropped, liveResolved, heldAfter };
    });
    expect(out.ans.error).toBeUndefined();
    expect(out.dropped).toEqual({ error: 'AbortError' });
    expect(out.liveResolved).toBeNull();
    expect(out.heldAfter).toEqual([{ name: 'nfc.makeReadOnly', request: 'makeReadOnly' }]);
  } finally { await browser?.close(); server.stop(true); }
});

test('package call lifecycle: withdrawal, unheard retry, native promise reactions, answer ownership, let-go/mapper refusal, deep arg snapshot, and settle accounting', async () => {
  const server = moduleServer(`
    import { Promise, answering, fetch } from '/host/web-js/ts-fetch.js';
    const send = (name, args) => __exact_module({ extension: 'sensor', send: name, args });
    export function answer(name, [arg]) {
      if (name === 'stuckSecond') {
        if (arg === 'b') return send('second', { target: { ctx: 'b' } }).then(v => String(v));
        void send('stuck', { target: { ctx: 'stuck' } });
        const second = send('second', { target: { ctx: 'queued' } });
        fixture.stuckSecondReply = second;
        return second.then(v => v?.error ?? String(v));
      }
      if (name === 'unheardPair') {
        const first = send('first', { target: { ctx: arg } });
        const second = send('second', { target: { ctx: arg } });
        return Promise.all([first, second]).then(vs => vs.join(','));
      }
      if (name === 'nativeBlob') {
        const first = send('first', { target: { ctx: 'blob1' } });
        const after = new Blob(['x']).text().then(() => {
          fixture.blobLoose = fixture.held.looseOut();
          const f = fetch('https://example.invalid/').catch(() => 'denied');
          fixture.blobFetchLoose = fixture.held.looseOut();
          const second = send('second', { target: { ctx: 'blob2' } });
          fixture.blobQueued = true;
          return Promise.all([f, second]).then(([, s]) => s);
        });
        return Promise.all([first, after]).then(vs => vs.join(','));
      }
      if (name === 'untracedB') return arg === 'b1' ? fixture.bGate.promise.then(() => 'b1') : 'b2';
      if (name === 'reactA') {
        return Promise.resolve().then(() => {
          const p = send('cancellable', { target: { ctx: 'A' } });
          fixture.reactStarted = true;
          return p.then(v => String(v));
        });
      }
      if (name === 'lateEmpty') {
        if (arg !== 'first') return 'replaced';
        const gate = fixture.lateGate;
        const call = answering.call;
        return gate.promise.then(() => {
          const prev = answering.call;
          answering.call = call;
          try { return send('second', { target: { ctx: 'after-let-go' } }); }
          finally { answering.call = prev; }
        }).then(v => { fixture.lateResult = v; return v?.error ?? String(v); });
      }
      if (name === 'snapshot') {
        const target = { ctx: 'before' };
        const p = send('snap', { target });
        target.ctx = 'mutated';
        return p.then(v => String(v));
      }
      if (name === 'earlyAsync') {
        const first = send('first', { target: { ctx: 'early1' } });
        const second = send('second', { target: { ctx: 'early2' } });
        fixture.earlyCalls = Promise.all([first, second]);
        return Promise.resolve('early');
      }
      if (name === 'earlySync') {
        fixture.syncCall = send('first', { target: { ctx: 'sync' } });
        return 'sync-early';
      }
      return 'ok';
    }
  `);
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const out = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const held = await import('/host/web-js/held.js');
      const tsf = await import('/host/web-js/ts-fetch.js');
      const { install } = await import('/host/web-js/ts-link.js').then(() => import('/host/web-js/ts-data.js'));
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = true;
      install(rt.data);
      const started = [], cancelled = [], seenCtx = [];
      let firstGate = Promise.withResolvers(), cancelGate = Promise.withResolvers();
      modules({
        stuck: ['sensor.stuck', true, { implementation: true }, 'n'],
        first: ['sensor.first', true, { implementation: true }, 'n'],
        second: ['sensor.second', true, { implementation: true }, 'n'],
        snap: ['sensor.snap', true, { implementation: true }, 'n'],
        cancellable: ['sensor.cancellable', true, { implementation: true }, 'n'],
      }, {
        sensor: async () => ({ implementation: () => ({
          stuck() { started.push('stuck'); return new Promise(() => {}); },
          first({ target }) { started.push(`first:${target.ctx}`); return firstGate.promise.then(() => 1); },
          second({ target }) { started.push(`second:${target.ctx}`); return 2; },
          snap({ target }) { seenCtx.push(target.ctx); return 7; },
          cancellable({ target }) { started.push(`cancellable:${target.ctx}`); return cancelGate.promise.then(() => 9); },
          cancel(req) { cancelled.push(req); },
        }) }),
      });
      const f = globalThis.fixture = { rt, held, lateGate: Promise.withResolvers(), bGate: Promise.withResolvers() };
      const waitUntil = async (ok, label) => {
        const end = performance.now() + 3000;
        while (!ok()) {
          if (performance.now() > end) throw new Error(`timed out waiting for ${label}`);
          await new Promise(r => setTimeout(r, 5));
        }
      };

      // 1. Waiting call behind a never-replying call withdraws immediately when a standing commit lets its answer go.
      const arg1 = rt.sig('a');
      let r1;
      rt.mount(() => rt.scope(() => { r1 = rt.res('r1', 'stuckSecond', () => [arg1()], undefined, undefined, 's', ''); rt.effect(() => r1()); }));
      await new Promise(r => setTimeout(r, 20));
      rt.commit(() => rt.W(arg1, 'b'));
      const withdrawn = await Promise.race([f.stuckSecondReply, new Promise((_, rej) => setTimeout(() => rej(new Error('timed out waiting for stuckSecondReply')), 3000))]);
      await new Promise(r => setTimeout(r, 20));
      const stuckResult = { withdrawn, landed: r1(), inflight: rt.inflight.n, started: [...started] };

      // 2. Refused commit keeping an `unheard` answer does NOT withdraw its waiting package call before same-turn retry.
      started.length = 0; firstGate = Promise.withResolvers();
      const gate2 = rt.sig(false);
      let r2, scope2;
      rt.commit(() => {
        scope2 = rt.scope(() => {
          r2 = rt.res('r2', 'unheardPair', () => ['u'], undefined, undefined, 's', '');
          rt.effect(() => { if (gate2()) r2(); });
        });
      });
      rt.commit(() => { rt.W(gate2, true); r2(); throw new rt.Refusal('retry'); });
      rt.commit(() => rt.W(gate2, true));
      firstGate.resolve();
      await waitUntil(() => r2() === '1,2', 'r2 unheardPair');
      const unheardResult = { landed: r2(), started: [...started] };
      rt.commit(() => rt.end(scope2));

      // 3. Native browser promise (`new Blob(['x']).text().then(...)`) keeps its answer: package call waits behind
      //    `first`, and `fetch` inside `.then` does not count as loose.
      started.length = 0; firstGate = Promise.withResolvers();
      let r3, scope3;
      rt.commit(() => {
        scope3 = rt.scope(() => { r3 = rt.res('r3', 'nativeBlob', () => ['x'], undefined, undefined, 's', ''); rt.effect(() => r3()); });
      });
      await waitUntil(() => f.blobQueued, 'blobQueued');
      const blobBefore = [...started];
      firstGate.resolve();
      await waitUntil(() => r3() === '1,2', 'r3 nativeBlob');
      const blobResult = { blobBefore, blobAfter: [...started], landed: r3(), blobLoose: f.blobLoose, blobFetchLoose: f.blobFetchLoose };
      rt.commit(() => rt.end(scope3));

      // 4. Package call in `.then` counts on its own answer A (not unrelated untraced B) and letting B go does not cancel A.
      started.length = 0; cancelled.length = 0; cancelGate = Promise.withResolvers();
      const argB = rt.sig('b1');
      let rB, rA, scope4B, scope4A;
      rt.Origin.as(rt.Origin.from('tool'), () => rt.commit(() => {
        scope4B = rt.scope(() => {
          rB = rt.res('rB', 'untracedB', () => [argB()], undefined, undefined, 's', '');
          rt.effect(() => rB());
        });
      }));
      rt.commit(() => {
        scope4A = rt.scope(() => {
          rA = rt.res('rA', 'reactA', () => ['a'], undefined, undefined, 's', '');
          rt.effect(() => rA());
        });
      });
      await waitUntil(() => f.reactStarted, 'reactStarted');
      const callA = rA.r.ticket.call, callB = rB.r.ticket.call;
      const countsBefore = { a: callA.plain ?? 0, b: callB.plain ?? 0 };
      rt.commit(() => rt.W(argB, 'b2'));
      await new Promise(r => setTimeout(r, 20));
      const cancelledAfterB = [...cancelled];
      cancelGate.resolve();
      await waitUntil(() => rA() === '9', 'rA reactA');
      const ownerResult = { countsBefore, cancelledAfterB, landedA: rA() };
      f.bGate.resolve();
      await waitUntil(() => rt.inflight.n === 0, 'step 4 inflight 0');
      rt.commit(() => { rt.end(scope4B); rt.end(scope4A); });

      // 5. Let-go answer with no prior calls is refused immediately, and a stream/socket mapper refuses `__exact_module`.
      started.length = 0;
      const arg5 = rt.sig('first');
      let r5, scope5;
      rt.commit(() => {
        scope5 = rt.scope(() => { r5 = rt.res('r5', 'lateEmpty', () => [arg5()], undefined, undefined, 's', ''); rt.effect(() => r5()); });
      });
      rt.commit(() => rt.W(arg5, 'second'));
      f.lateGate.resolve();
      await waitUntil(() => f.lateResult !== undefined, 'lateResult');
      tsf.answering.mapperCall = { mapper: true, settled: false };
      const streamMapperErr = await __exact_module({ extension: 'sensor', send: 'second', args: { target: { ctx: 'm' } } }).then(() => null, e => e.message);
      const blobMapperErr = await new Blob(['x']).text().then(() => __exact_module({ extension: 'sensor', send: 'second', args: { target: { ctx: 'm2' } } })).then(() => null, e => e.message);
      tsf.answering.mapperCall = null;
      tsf.answering.mapper = { owner: {} };
      const socketMapperErr = await __exact_module({ extension: 'sensor', send: 'second', args: { target: { ctx: 's' } } }).then(() => null, e => e.message);
      tsf.answering.mapper = null;
      const refusalResult = { lateResult: f.lateResult, started: [...started], streamMapperErr, blobMapperErr, socketMapperErr };
      rt.commit(() => rt.end(scope5));

      // 6. Immediate (first) package call and direct `exact.extensions.call` deep-copy nested arguments at call time.
      seenCtx.length = 0;
      let r6, scope6;
      rt.commit(() => {
        scope6 = rt.scope(() => { r6 = rt.res('r6', 'snapshot', () => ['s'], undefined, undefined, 's', ''); rt.effect(() => r6()); });
      });
      const directTarget = { ctx: 'direct-before' };
      const directP = exact.extensions.call({ extension: 'sensor', send: 'snap', args: { target: directTarget } });
      directTarget.ctx = 'direct-mutated';
      await directP;
      await waitUntil(() => r6() === '7', 'r6 snapshot');
      const snapResult = { seenCtx: [...seenCtx], landed: r6() };
      rt.commit(() => rt.end(scope6));

      // 7. `inflight.n` stays > 0 for package calls left behind by both async and sync answers until they finish.
      firstGate = Promise.withResolvers();
      let r7a, scope7a;
      rt.commit(() => {
        scope7a = rt.scope(() => { r7a = rt.res('r7a', 'earlyAsync', () => ['e'], undefined, undefined, 's', ''); rt.effect(() => r7a()); });
      });
      await waitUntil(() => r7a() === 'early', 'r7a early');
      const asyncInflightWhileHeld = rt.inflight.n;
      firstGate.resolve();
      await f.earlyCalls;
      await waitUntil(() => rt.inflight.n === 0, 'r7a inflight 0');
      const asyncInflightAfter = rt.inflight.n;
      rt.commit(() => rt.end(scope7a));

      firstGate = Promise.withResolvers();
      let r7s, scope7s;
      rt.commit(() => {
        scope7s = rt.scope(() => { r7s = rt.res('r7s', 'earlySync', () => ['e'], undefined, undefined, 's', ''); rt.effect(() => r7s()); });
      });
      const syncLanded = r7s(), syncInflightWhileHeld = rt.inflight.n;
      firstGate.resolve();
      await f.syncCall;
      await waitUntil(() => rt.inflight.n === 0, 'r7s inflight 0');
      const syncInflightAfter = rt.inflight.n;
      rt.commit(() => rt.end(scope7s));

      return { stuckResult, unheardResult, blobResult, ownerResult, refusalResult, snapResult,
        settleResult: { asyncInflightWhileHeld, asyncInflightAfter, syncLanded, syncInflightWhileHeld, syncInflightAfter } };
    });
    expect(out.stuckResult).toEqual({
      withdrawn: { error: 'AbortError', message: 'the call was let go' },
      landed: '2', inflight: 0, started: ['stuck', 'second:b'],
    });
    expect(out.unheardResult).toEqual({ landed: '1,2', started: ['first:u', 'second:u'] });
    expect(out.blobResult).toEqual({
      blobBefore: ['first:blob1'], blobAfter: ['first:blob1', 'second:blob2'],
      landed: '1,2', blobLoose: false, blobFetchLoose: false,
    });
    expect(out.ownerResult).toEqual({ countsBefore: { a: 1, b: 0 }, cancelledAfterB: [], landedA: '9' });
    expect(out.refusalResult.lateResult).toEqual({ error: 'AbortError', message: 'the call was let go' });
    expect(out.refusalResult.started).toEqual([]);
    expect(out.refusalResult.streamMapperErr).toContain("stream's mapper");
    expect(out.refusalResult.blobMapperErr).toContain("stream's mapper");
    expect(out.refusalResult.socketMapperErr).toContain("socket's mapper");
    expect(out.snapResult).toEqual({ seenCtx: ['before', 'direct-before'], landed: '7' });
    expect(out.settleResult).toEqual({
      asyncInflightWhileHeld: 1, asyncInflightAfter: 0,
      syncLanded: 'sync-early', syncInflightWhileHeld: 1, syncInflightAfter: 0,
    });
  } finally { await browser?.close(); server.stop(true); }
}, 40000);
