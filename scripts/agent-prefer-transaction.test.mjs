// Transactional `prefer` invariants across domain separation (midi/permission/extension vs facts),
// web post-apply frame/readback/tag rollback (Chrome JS/wasm & Playwright), and single-commit
// pointer/any-pointer attachment on the JS target.
import { test, expect } from 'bun:test';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import vm from 'node:vm';
import { LAUNCH_MEDIA, anyInputCarrier, preferGroups, preferWeb } from './agent-prefer.mjs';
import { preferPlaywright } from './agent-playwright.mjs';
import { open } from './agent-session.mjs';
import { MalformedOperation } from './agent-keys.mjs';
import { bundleHostModule } from '../host/web-js/glue.mjs';
import { FOLD_EVENT, foldEnv, pageReporter, preferAnyInput, preferSteps, preparePrefer } from '../host/web/navigation/environment.js';
import { glueDeclarations } from '../host/web/tests/glue-fixture.mjs';

test('preferGroups refuses combining midi.*, permission.*/extension, and media/page/fold/mode in one command', () => {
  // Valid same-domain combinations remain admitted.
  expect(preferGroups({ 'permission.geolocation': 'granted', extension: 'geolocation.watchPosition={"ok":true}' }).extension)
    .toEqual({ permission: { geolocation: 'granted' }, extension: { 'geolocation.watchPosition': { ok: true } } });
  expect(preferGroups({ 'midi.state': 'granted', 'midi.outputs': 'OP-XY' }).midi)
    .toEqual({ state: 'granted', outputs: ['OP-XY'] });
  expect(preferGroups({ 'prefers-color-scheme': 'dark', online: 'false', posture: 'folded', mode: 'density=compact' }))
    .toMatchObject({ media: { 'prefers-color-scheme': 'dark' }, page: { online: false }, fold: { posture: 'folded' }, mode: { density: 'compact' } });

  // Cross-domain mixing is refused upfront as MalformedOperation so no earlier request leaks.
  for (const [facts, want] of [
    [{ 'midi.state': 'denied', 'prefers-color-scheme': 'dark' }, /midi\.\*.*media\/page\/fold\/mode/],
    [{ 'permission.geolocation': 'granted', 'bold-text': 'true' }, /permission\.\*\/extension.*media\/page\/fold\/mode/],
    [{ extension: 'store.active=true', online: 'false' }, /permission\.\*\/extension.*media\/page\/fold\/mode/],
    [{ 'midi.state': 'granted', 'permission.geolocation': 'granted' }, /midi\.\*.*permission\.\*\/extension/],
    [{ 'midi.state': 'granted', extension: 'store.active=true', mode: 'density=compact' }, /midi\.\*.*permission\.\*\/extension.*media\/page\/fold\/mode/],
  ]) {
    let err;
    try { preferGroups(facts); } catch (e) { err = e; }
    expect(err, JSON.stringify(facts)).toBeInstanceOf(MalformedOperation);
    expect(err.message).toMatch(want);
  }
});

test('session.prefer sends zero requests on cross-domain refusal and tags once inside carrier rollback', async () => {
  const asked = [], state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
  let failTags = false, online = true, prevOnline = true, touchCalls = [];
  const emulated = { ...LAUNCH_MEDIA };
  const carrier = {
    host: 'web', state: { session: null }, hostLines: [], close: async () => {},
    ask: async req => {
      asked.push(structuredClone(req));
      if (req.op === 'tags') {
        if (failTags) return { error: 'tags read refused' };
        return { generation: 7, epoch: 3, incarnation: 1, clock: 42 };
      }
      if (req.op === 'prefer' && req.rollback) { online = prevOnline; return { ok: true }; }
      if (req.op === 'prefer' && req.page) { prevOnline = online; online = req.page.online; return { page: { online }, fold: {} }; }
      return {};
    },
    prefer: (media, page, fold, mode, tag) => preferWeb({
      media, page, fold, mode, emulated, state, tag,
      call: async (method, params) => { if (method === 'Emulation.setTouchEmulationEnabled') touchCalls.push(params.enabled); return {}; },
      evaluate: async () => ({}),
      frame: async () => {},
      ask: req => carrier.ask(req),
    }),
  };
  const s = await open({ host: 'ios', device: true }, { openDevice: async () => carrier });

  // Cross-domain commands are refused before touching the carrier at all.
  for (const mixed of [
    { 'midi.state': 'denied', 'prefers-color-scheme': 'dark' },
    { 'permission.geolocation': 'granted', 'bold-text': 'true' },
    { extension: 'store.active=true', online: 'false' },
  ]) {
    await expect(s.prefer(mixed)).rejects.toThrow(MalformedOperation);
  }
  expect(asked).toEqual([]);

  // Successful prefer reads tags exactly once (outer s.tagged reuses reply.generation).
  const ok = await s.prefer({ pointer: 'coarse', hover: 'none', online: 'false' });
  expect([ok.generation, ok.clock, online, state.touch]).toEqual([7, 42, false, true]);
  expect(asked.filter(r => r.op === 'tags')).toHaveLength(1);

  // If the post-apply tags read fails, carrier.prefer rolls back both page and pointer emulation.
  asked.length = 0; touchCalls = []; failTags = true;
  await expect(s.prefer({ pointer: 'fine', hover: 'hover', online: 'true' })).rejects.toThrow('tags read refused');
  expect(asked.map(r => [r.op, r.rollback ?? false])).toEqual([['prefer', false], ['tags', false], ['prefer', true]]);
  expect(touchCalls).toEqual([false, true]);
  expect([online, state.touch]).toEqual([false, true]);
});

test('preferWeb rolls back pointer and page state when read-back or tag read fails, and reports rollback errors', async () => {
  // 1. Carrier-only pointer prefer: readMedia or tag failure rolls back Emulation.setTouchEmulationEnabled.
  for (const mode of ['readback', 'tag']) {
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
    const touchCalls = [];
    let failed = false;
    const err = await preferWeb({
      media: { pointer: 'coarse', hover: 'none' }, page: {}, fold: {}, mode: {},
      emulated: { ...LAUNCH_MEDIA }, state,
      call: async (method, params) => { if (method === 'Emulation.setTouchEmulationEnabled') touchCalls.push(params.enabled); return {}; },
      evaluate: async () => { if (mode === 'readback' && !failed) { failed = true; throw new Error('readMedia died'); } return {}; },
      frame: async () => {},
      ask: async () => ({}),
      tag: mode === 'tag' ? async () => { throw new Error('tags RPC died'); } : null,
    }).then(() => null, e => e);
    expect(err?.message, mode).toBe(mode === 'readback' ? 'readMedia died' : 'tags RPC died');
    expect(touchCalls, mode).toEqual([true, false]);
    expect(state.touch, mode).toBe(false);
  }

  // 2. Post-ask tag failure rolls back both page (via rollback: true) and carrier emulations,
  // and surfaces page rollback failures without falsely claiming the command applied.
  for (const rollbackErr of [null, 'page rollback refused']) {
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
    const asked = [], touchCalls = [];
    let online = true;
    const err = await preferWeb({
      media: { pointer: 'coarse', hover: 'none' }, page: { online: false }, fold: {}, mode: {},
      emulated: { ...LAUNCH_MEDIA }, state,
      call: async (method, params) => { if (method === 'Emulation.setTouchEmulationEnabled') touchCalls.push(params.enabled); return {}; },
      evaluate: async () => ({}),
      frame: async () => {},
      ask: async req => {
        asked.push(req);
        if (req.rollback) {
          if (rollbackErr) return { error: rollbackErr };
          online = true;
          return { ok: true };
        }
        online = req.page.online;
        return { page: { online }, fold: {} };
      },
      tag: async () => { throw new Error('tag read failed'); },
    }).then(() => null, e => e);
    expect(asked).toEqual([{ op: 'prefer', page: { online: false } }, { op: 'prefer', rollback: true }]);
    expect(touchCalls).toEqual([true, false]);
    expect(state.touch).toBe(false);
    if (rollbackErr) {
      expect(err?.message).toBe('tag read failed (rollback failed: page rollback refused)');
      expect(online).toBe(false);
    } else {
      expect(err?.message).toBe('tag read failed');
      expect(online).toBe(true);
    }
  }
});

test('preferPlaywright rolls back emulated media and page state on post-ask readback or tag failure', async () => {
  for (const failAt of ['readback', 'tag']) {
    const emulated = { 'prefers-color-scheme': 'light', 'prefers-reduced-motion': 'no-preference', 'prefers-contrast': 'no-preference' };
    let appliedScheme = 'light', online = true;
    const asked = [];
    const err = await preferPlaywright({
      name: 'firefox', emulated,
      page: {
        async emulateMedia(opts) { appliedScheme = opts.colorScheme; },
        async evaluate() {
          if (failAt === 'readback') throw new Error('readback failed');
          return { 'prefers-color-scheme': appliedScheme };
        },
      },
      frame: async () => {},
      ask: async req => {
        asked.push(req);
        if (req.rollback) { online = true; return { ok: true }; }
        online = req.page.online;
        return { page: { online } };
      },
      media: { 'prefers-color-scheme': 'dark' }, pageFacts: { online: false }, mode: {},
      tag: failAt === 'tag' ? async () => { throw new Error('tag failed'); } : null,
    }).then(() => null, e => e);
    expect(err?.message, failAt).toBe(failAt === 'readback' ? 'readback failed' : 'tag failed');
    expect(asked, failAt).toEqual([{ op: 'prefer', page: { online: false } }, { op: 'prefer', rollback: true }]);
    expect(appliedScheme, failAt).toBe('light');
    expect(emulated['prefers-color-scheme'], failAt).toBe('light');
    expect(online, failAt).toBe(true);
  }
});

test('wasm agentNow supports post-commit { op: "prefer", rollback: true } cleanly and idempotently', () => {
  const source = readFileSync(new URL('../host/web/wasm/agent.js', import.meta.url), 'utf8');
  const styleProps = new Map();
  const style = {
    get fontSize() { return styleProps.get('font-size')?.value ?? ''; },
    set fontSize(v) { if (v) styleProps.set('font-size', { value: v, priority: '' }); else styleProps.delete('font-size'); },
    setProperty(k, v, prio = '') { styleProps.set(k, { value: v, priority: prio }); },
    getPropertyValue(k) { return styleProps.get(k)?.value ?? ''; },
    getPropertyPriority(k) { return styleProps.get(k)?.priority ?? ''; },
    removeProperty(k) { styleProps.delete(k); },
  };
  const platform = { devicePixelRatio: 1, document: { documentElement: { style }, getElementById: () => null }, navigator: {}, getComputedStyle: () => ({ fontSize: '16px' }) };
  const pageFacts = pageReporter(true, platform);
  const wasmStrings = [];
  const currentModes = { density: 'cozy' };
  const context = vm.createContext({
    document: platform.document, Event, dispatchEvent() {}, performance: { now: () => 0 },
    pieces: { pending: () => null }, presence: { pending: () => false }, stageLoaded: () => true, gpuInPlay: () => false,
    host: {
      viewBox: () => ({}),
      wasm: {
        exact_set_mode(ptr) {
          const text = wasmStrings[ptr];
          if (text.startsWith('?')) return wasmStrings.push(JSON.stringify({ modes: { ...currentModes } })) - 1;
          for (const part of text.split(',')) { const [a, v] = part.split('='); currentModes[a] = v; }
          return wasmStrings.push(JSON.stringify({ modes: { ...currentModes }, ops: [] })) - 1;
        },
        exact_prefer_presented() { return wasmStrings.push('{"ops":[]}') - 1; },
      },
    },
    pageFacts, pageChanged() {}, foldChanged() {}, preparePrefer, preferSteps, foldEnv, FOLD_EVENT, preferAnyInput,
    writeIn(s) { return wasmStrings.push(s) - 1; }, readOut(i) { return wasmStrings[i]; }, applyBatch() {},
    ask() { return {}; }, tagged(r) { return { ...r, generation: 1, epoch: 0, incarnation: 1, clock: 0 }; },
    agentMode: true, views: new Map(), exact: {},
  });
  context.globalThis = context;
  vm.runInContext(`${glueDeclarations(source, ['agentReply', 'agentNow'])}\nthis.agentNow = agentNow;`, context);

  const ok = context.agentNow({ op: 'prefer', page: { online: false, 'root-font-size': 22 }, mode: { density: 'compact' } });
  expect(ok.error).toBeUndefined();
  expect(pageFacts.read().online).toBe(false);
  expect(style.fontSize).toBe('22px');
  expect(currentModes.density).toBe('compact');

  const rolled = context.agentNow({ op: 'prefer', rollback: true });
  expect(rolled.error).toBeUndefined();
  expect(pageFacts.read().online).toBe(true);
  expect(style.fontSize).toBe('');
  expect(currentModes.density).toBe('cozy');

  // Repeating rollback when none is pending is an idempotent no-op.
  expect(context.agentNow({ op: 'prefer', rollback: true }).error).toBeUndefined();
});

test('JS target commits once for a combined pointer + any-pointer prefer attachment and rolls back on refusal', async () => {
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
  const keys = ['location', 'document', 'addEventListener', 'matchMedia', 'screen', 'innerWidth', 'innerHeight', 'devicePixelRatio', 'exact', '__exactAnyInput'];
  const prior = keys.map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-prefer-single-commit-'));
  try {
    Object.assign(globalThis, {
      location: { search: '?agent', href: 'http://127.0.0.1/?agent' },
      document: { createElement: () => ({}), addEventListener() {}, documentElement: { style: { setProperty() {} } }, querySelector: () => null },
      addEventListener() {},
      matchMedia: makeList,
      screen: { orientation: Object.assign(new EventTarget(), { type: 'portrait-primary', angle: 0 }) },
      innerWidth: 420, innerHeight: 900, devicePixelRatio: 1,
    });
    delete globalThis.exact;
    delete globalThis.__exactAnyInput;
    copyFileSync(resolve(import.meta.dir, '../host/web-js/facts.js'), resolve(dir, 'facts.js'));
    writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(resolve(import.meta.dir, '..'), 'navigation.js'));
    writeFileSync(resolve(dir, 'rt.js'), `export const deferForReplacement = () => false;
      export const data = {}, Sounds = {}, Resources = [{ name: 'v', source: 'exactViewport' }], commits = [];
      export function R(r) { commits.at(-1).snapshot = data.reserved.exactViewport(null, null, r.name); }
      export const commit = (f, why) => { commits.push({ why, snapshot: null }); f(); return true; };
      export const Refusal = Error, Kept = kind => 'exact.' + kind + '.', say = () => {};`);
    const { viewport } = await import(resolve(dir, 'facts.js'));
    const { commits } = await import(resolve(dir, 'rt.js'));
    viewport({ v: [['pointer', 'hover', 'anyPointer', 'anyHover']] });

    const state = { touch: false, displayMode: null, anyInput: null };
    const scripts = new Map();
    let nextScript = 1;
    const setTouch = (enabled) => {
      makeList('(pointer: coarse)').matches = enabled;
      makeList('(hover: none)').matches = enabled;
      makeList('(any-pointer: coarse)').matches = enabled;
      makeList('(any-pointer: fine)').matches = !enabled;
      makeList('(any-hover: hover)').matches = !enabled;
      for (const q of ['(pointer: coarse)', '(hover: none)', '(any-pointer: coarse)', '(any-pointer: fine)', '(any-hover: hover)']) {
        queries.get(q)?.fire();
      }
    };
    const call = async (method, params = {}) => {
      if (method === 'Page.addScriptToEvaluateOnNewDocument') { const id = `s${nextScript++}`; scripts.set(id, params.source); return { identifier: id }; }
      if (method === 'Page.removeScriptToEvaluateOnNewDocument') { scripts.delete(params.identifier); return {}; }
      if (method === 'Emulation.setTouchEmulationEnabled') setTouch(Boolean(params.enabled));
      return {};
    };
    const carryAnyInput = anyInputCarrier(call, state, v => `globalThis.__exactAnyInput = ${JSON.stringify(v)};`);
    const ask = async req => {
      if (req.rollback) { globalThis.exact.anyInput.prefer(null); return { ok: true }; }
      globalThis.exact.anyInput.prefer({ pointer: 3, hover: 4 });
      return { page: {}, fold: {} };
    };

    // One combined pointer + any-pointer/any-hover prefer produces exactly ONE JS commit with both readings.
    await preferWeb({
      media: { pointer: 'coarse', hover: 'none', 'any-pointer': 'coarse fine', 'any-hover': 'hover' },
      emulated: {}, state, carryAnyInput, call, evaluate: async expr => (0, eval)(expr), frame: async () => {}, ask,
    });
    expect(commits).toHaveLength(1);
    expect(commits[0].snapshot).toEqual(['coarse', 'none', ['coarse', 'fine'], 'hover']);
  } finally {
    for (const [key, desc] of prior) {
      if (desc) Object.defineProperty(globalThis, key, desc);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});
