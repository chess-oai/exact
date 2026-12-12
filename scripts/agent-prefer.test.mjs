// `prefer`'s facts by their names (agent-prefer.mjs `preferGroups`): a fact answers to its near spellings
// (LLP 1116.007 D3.5: `prefer color-scheme dark`), and an unknown fact or value is still refused.
import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { LAUNCH_MEDIA, PREFERENCES, anyInputCarrier, checkModeInPage, displayFeatures, displayModeCarrier, mediaHeard, parsePreferArgs, preferGroups, preferWeb } from './agent-prefer.mjs';
import { preferPlaywright } from './agent-playwright.mjs';
import { MalformedOperation } from './agent-keys.mjs';
import { anyInputCode, checkAnyInput, checkDisplayMode, checkFold, checkPage, displayMode, evenSegments, foldBits, foldEnv, FOLD_EVENT, MAX_FOLD_AXIS, MAX_SEGMENT_RECTS, mergeAnyInput, pageReporter, preferAnyInput, preferDisplayMode, preferFold, preferences, preferSteps, preparePrefer, rootFullscreen } from '../host/web/navigation/environment.js';
import { glueDeclarations } from '../host/web/tests/glue-fixture.mjs';
import { fixture as surfaceFixture } from '../host/web/tests/surface.mjs';

test('screen-reader is a page substitute with three values', () => {
  for (const value of ['on', 'off', 'unknown']) {
    expect(preferGroups({ 'screen-reader': value }).page).toEqual({ 'screen-reader': value });
  }
  expect(() => preferGroups({ 'screen-reader': 'false' })).toThrow('screen-reader on|off|unknown');
  const real = pageReporter(false, { document: { documentElement: {}, getElementById: () => null }, navigator: {}, getComputedStyle: () => ({ fontSize: "16px" }) });
  expect(real.read()['screen-reader']).toBe('unknown');
  real.prefer({ 'screen-reader': 'off' });
  expect(real.read()['screen-reader']).toBe('unknown');
});

test('a near spelling of a fact is that fact', () => {
  for (const name of ['prefers-color-scheme', 'color-scheme', 'colorScheme', 'prefersColorScheme', 'Color_Scheme']) {
    expect(preferGroups({ [name]: 'dark' }).media).toEqual({ 'prefers-color-scheme': 'dark' });
  }
  expect(preferGroups({ 'reduced-motion': 'reduce', contrast: 'more' }).media).toEqual({ 'prefers-reduced-motion': 'reduce', 'prefers-contrast': 'more' });
  expect(preferGroups({ canShare: 'false', rootFontSize: '20' }).page).toEqual({ 'can-share': false, 'root-font-size': 20 });
  expect(preferGroups({ askSiri: 'available' }).page).toEqual({ 'ask-siri': 'available' });
  // As its help writes it, `<px>`: `53px` is 53 (LLP 1156.002 D5).
  expect(preferGroups({ 'root-font-size': '53px' }).page).toEqual({ 'root-font-size': 53 });
  expect(preferGroups({ frozen: 'true' }).page).toEqual({ frozen: true });
  expect(() => preferGroups({ frozen: 'maybe' })).toThrow(MalformedOperation);
  expect(preferGroups({ displayMode: 'fullscreen' }).media).toEqual({ 'display-mode': 'fullscreen' });
  expect(preferGroups({ segments: '2x1', gap: '40' }).fold).toEqual({ cols: 2, rows: 1, gap: 40 });
});

test('the midi group names what a request finds and the ports by name (LLP 1125 §4)', () => {
  expect(preferGroups({ 'midi.state': 'granted', 'midi.outputs': 'OP-XY, IAC', 'midi.inputs': 'keys' }).midi).toEqual({ state: 'granted', outputs: ['OP-XY', 'IAC'], inputs: ['keys'] });
  expect(preferGroups({ 'midi.outputs': '' }).midi).toEqual({ outputs: [] });
  expect(() => preferGroups({ 'midi.state': 'maybe' })).toThrow(MalformedOperation);
});

test('an unknown fact or a value it does not take is refused naming what is expected', () => {
  expect(preferGroups({ safeArea: '47 0 34 0' }).page).toEqual({ 'safe-area': '47 0 34 0' });
  expect(preferGroups({ safeArea: '0 10000 0 0' }).page).toEqual({ 'safe-area': '0 10000 0 0' });
  for (const bad of ['0 0 10001 0', '34', '1 2 3 -1', '1 2 3 4.5'])
    expect(() => preferGroups({ 'safe-area': bad })).toThrow('four integers from 0 to 10000');
  for (const facts of [{ 'prefers-color-scheme': 'banana' }, { theme: 'dark' }, { 'has-focus': undefined }]) expect(() => preferGroups(facts)).toThrow(MalformedOperation);
  expect(() => preferGroups({ 'color-scheme': 'blue' })).toThrow(/^prefer: prefers-color-scheme blue: expected .*prefers-color-scheme dark\|light/);
  expect(() => preferGroups({ banana: 'split' })).toThrow(/^prefer: banana split: expected display-mode /);
  // A value written as the fact names the fact that takes it (`prefer dark` listed every fact).
  expect(() => preferGroups({ theme: 'dark' })).toThrow(/^prefer: theme dark: did you mean `prefer prefers-color-scheme dark`\? expected /);
  expect(() => preferGroups({ dark: undefined })).toThrow(/^prefer: dark: did you mean `prefer prefers-color-scheme dark`\? expected /);
  expect(() => preferGroups({ reduce: undefined })).toThrow(/^prefer: reduce: did you mean `prefer prefers-reduced-motion reduce` or `prefer prefers-reduced-transparency reduce`\? /);
  expect(() => preferGroups({ true: undefined })).toThrow(/^prefer: true: expected /); // too many facts take it to name
  expect(() => preferGroups({ gap: '4' })).toThrow('prefer: gap needs segments');
});

// LLP 1039 D7: Chrome takes CDP's display-mode emulation and changes nothing, so the glue substitutes it. On a stand-in
// page whose own query says `browser`: no CDP call, the glue asked, and the reply the substitute's.
test('Chrome\'s display-mode is the glue\'s substitute, not its emulation', async () => {
  const saved = globalThis.matchMedia, calls = [], asked = [];
  globalThis.matchMedia = (query) => ({ matches: query === '(display-mode: browser)' });
  try {
    const reply = await preferWeb({ media: { 'display-mode': 'standalone' }, page: {}, emulated: {}, frame: async () => {},
      call: async (method, params) => calls.push([method, params]), evaluate: async (expression) => (0, eval)(expression),
      ask: async (request) => { asked.push(request); preferDisplayMode(request.media['display-mode']); return { page: {}, fold: {} }; } });
    expect(calls).toEqual([]);
    expect(asked).toEqual([{ op: 'prefer', media: { 'display-mode': 'standalone' } }]);
    expect(reply.media['display-mode']).toBe('standalone');
    expect(matchMedia('(display-mode: browser)').matches).toBe(true);
  } finally { globalThis.matchMedia = saved; delete globalThis.__exactDisplayMode; }
});

// The facts word's bits 29–31 are the substitute's, 6 (`tabbed`) setting the sign bit, and no other bit moves. The
// module keeps the first `matchMedia` lists it reads, so the test compares against its own first reading.
test('the display-mode substitute replaces the page\'s reading and nothing else', () => {
  const saved = globalThis.matchMedia;
  globalThis.matchMedia = (query) => ({ matches: ['(display-mode: browser)', '(prefers-color-scheme: dark)', '(pointer: coarse)'].includes(query), addEventListener() {} });
  try {
    const read = preferences(), own = displayMode(), others = (bits) => bits & ~(7 << 29);
    for (const mode of ['standalone', 'fullscreen', 'tabbed']) {
      preferDisplayMode(mode);
      expect([displayMode(), others(preferences()), !!(preferences() & (1 << 25)), !!(foldBits() & (1 << 25)), rootFullscreen()]).toEqual([mode, others(read), false, false, false]);
    }
    const refused = (() => { try { preferDisplayMode('kiosk'); } catch (e) { return e; } })();
    expect([refused?.message, refused?.malformed, displayMode()]).toEqual(['prefer: display-mode: kiosk is not a display mode', true, 'tabbed']);
    preferDisplayMode(own);
    expect(preferences()).toBe(read);
  } finally { globalThis.matchMedia = saved; delete globalThis.__exactDisplayMode; }
});

test('segments and gap are malformed', async () => {
  const invalid = [
    ...['0x1', '1x0', '-1x1', '1.5x1', '1x1.5', `${'9'.repeat(400)}x1`].map(segments => ({ segments })),
    ...[-1, NaN, Infinity, 'banana'].map(gap => ({ segments: '2x1', gap })),
  ];
  for (const facts of invalid) {
    const error = await (async () => preferWeb(preferGroups(facts)))().catch(e => e);
    expect(error).toBeInstanceOf(MalformedOperation);
    expect(error.malformed).toBe(true);
  }
  expect(preferGroups({ segments: '1x1', gap: 0 }).fold).toEqual({ cols: 1, rows: 1, gap: 0 });
  expect(preferGroups({ segments: '2x3', gap: 0.5 }).fold).toEqual({ cols: 2, rows: 3, gap: 0.5 });
});

test('prefer mode is the app modes group (LLP 1121 D13): each pin, the scheme left alone', () => {
  const { media, mode } = preferGroups({ mode: 'dark-style=dim, density=compact' });
  expect(mode).toEqual({ 'dark-style': 'dim', density: 'compact' });
  expect(media).toEqual({});
  expect(() => preferGroups({ mode: 'dim' })).toThrow(/mode <axis>=<value>/);
  expect(() => preferGroups({ mode: 'dark-style:dim' })).toThrow(/mode <axis>=<value>/);
});

test('a page fact named like an Object.prototype property is refused by name as malformed', () => {
  for (const page of [{ constructor: 'x' }, JSON.parse('{"__proto__":"x"}'), { toString: 'x' }]) {
    const name = Object.keys(page)[0];
    expect(() => checkPage(page)).toThrow(`prefer: ${name}: x is not a page fact this host sets`);
    try { checkPage(page); } catch (e) { expect(e.malformed).toBe(true); }
  }
});

test('page preference refusals omit the malformed property', () => {
  const { prefer } = pageReporter(true);
  // Another host's real facts: Tab reaching every control on the Mac, Ask Siri in the iOS simulator's menus.
  for (const facts of [{ 'keyboard-navigation': true }, { 'ask-siri': 'available' }]) {
    try { prefer(facts); throw new Error('expected a refusal'); }
    catch (error) { expect(error.message).toContain('not a page fact'); expect(Object.hasOwn(error, 'malformed')).toBe(false); }
  }
  try { prefer({ banana: true }); throw new Error('expected malformed input'); }
  catch (error) { expect(error.malformed).toBe(true); }
});

test('pointer and hover are media facts, emulated in Chrome by its touch screen (LLP 1132 D10)', async () => {
  expect(preferGroups({ pointer: 'coarse', hover: 'none' }).media).toEqual({ pointer: 'coarse', hover: 'none' });
  expect(() => preferGroups({ pointer: 'pen' })).toThrow(/^prefer: pointer pen: expected .*pointer coarse\|fine\|none/);
  const drive = media => {
    const calls = [];
    const done = preferWeb({ media, page: {}, emulated: {}, call: async (method, params) => calls.push([method, params]), frame: async () => {}, evaluate: async () => ({}) });
    return done.then(() => calls, error => { throw Object.assign(error, { calls }); });
  };
  expect(await drive({ pointer: 'coarse' })).toEqual([['Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 }]]);
  expect(await drive({ pointer: 'fine', hover: 'hover' })).toEqual([['Emulation.setTouchEmulationEnabled', { enabled: false }]]);
  expect(await drive({ hover: 'none', 'prefers-color-scheme': 'dark' })).toEqual([
    ['Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 }],
    ['Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] }],
  ]);
  for (const media of [{ pointer: 'none' }, { pointer: 'coarse', hover: 'hover' }, { pointer: 'fine', hover: 'none' }]) {
    const error = await drive(media).catch(e => e);
    expect(error.message).toMatch(/^Chrome prefer cannot emulate .*: its touch emulation pairs pointer coarse with hover none/);
    expect(error.calls).toEqual([]);
  }
});

test('a media prefer waits in the page for each query it flips before the next step (the authored media flake)', async () => {
  // preferWeb: arm the page's wait, emulate, await that wait, then the frames; a document gone meanwhile is said.
  const steps = [];
  const drive = (heard = true) => preferWeb({ media: { 'prefers-reduced-motion': 'reduce' }, page: {}, emulated: {},
    call: async (method) => steps.push(method), frame: async () => steps.push('frame'),
    evaluate: async (expression) => { steps.push(expression.includes('__exactMediaHeard?.[') ? 'await' : expression.includes('function mediaHeard') ? 'arm' : 'read'); return expression.includes('__exactMediaHeard?.[') ? (heard ? true : 'gone') : {}; } });
  await drive();
  expect(steps).toEqual(['arm', 'Emulation.setEmulatedMedia', 'await', 'frame', 'read']);
  await expect(drive(false)).rejects.toThrow('prefer: the page changed documents while its media changed: prefer again');

  // mediaHeard, on a stand-in page whose queries flip when told: only queries whose truth changes are waited on,
  // a range feature's lower values included (color-gamut p3 to srgb flips p3's), and none at all is no wait.
  const saved = { matchMedia: globalThis.matchMedia, heard: globalThis.__exactMediaHeard };
  const matches = new Map(), lists = new Map();
  globalThis.matchMedia = (query) => {
    if (!lists.has(query)) { const listeners = new Set(); lists.set(query, { get matches() { return matches.get(query) ?? false; }, addEventListener: (_, f) => listeners.add(f), removeEventListener: (_, f) => listeners.delete(f), listeners }); }
    return lists.get(query);
  };
  const flip = (query, value) => { matches.set(query, value); for (const f of [...lists.get(query)?.listeners ?? []]) f(); };
  try {
    matches.set('(prefers-reduced-motion: no-preference)', true);
    matches.set('(color-gamut: srgb)', true); matches.set('(color-gamut: p3)', true);
    mediaHeard({ 'prefers-reduced-motion': 'reduce', 'color-gamut': 'srgb' }, PREFERENCES, 'a');
    expect([...lists.values()].filter(l => l.listeners.size).length).toBe(3); // reduce, no-preference, p3
    let done = false;
    globalThis.__exactMediaHeard.a.then(() => { done = true; });
    flip('(prefers-reduced-motion: reduce)', true); flip('(prefers-reduced-motion: no-preference)', false);
    await Bun.sleep(1);
    expect(done).toBe(false); // p3's query has not been heard yet
    flip('(color-gamut: p3)', false);
    await Bun.sleep(1);
    expect(done).toBe(true);
    expect([...lists.values()].every(l => l.listeners.size === 0)).toBe(true);
    // Already so: nothing to hear, settled at once.
    mediaHeard({ 'prefers-reduced-motion': 'reduce', 'color-gamut': 'srgb' }, PREFERENCES, 'b');
    expect(await globalThis.__exactMediaHeard.b).toBe(true);
  } finally { globalThis.matchMedia = saved.matchMedia; globalThis.__exactMediaHeard = saved.heard; }
});

test("an implementation's own source is preferred by its owner-qualified key", () => {
  const key = 'tracking-consent.trackingAuthorizationStatus#@exact/tracking-consent/apple';
  expect(preferGroups({ extension: `${key}={"status":"restricted"}` }).extension.extension).toEqual({ [key]: { status: 'restricted' } });
});

test('freeze and resume are document facts; prefer substitutes them under the agent', () => {
  const document = new EventTarget(), platform = new EventTarget();
  Object.assign(document, { visibilityState: 'visible', documentElement: {}, hasFocus: () => true });
  Object.assign(platform, { document, navigator: {}, getComputedStyle: () => ({fontSize:'16px'}) });
  const live = pageReporter(false, platform), agent = pageReporter(true, platform), told = [];
  live.onChange(() => told.push(live.read().frozen));
  agent.onChange(() => { throw Error('the live device reached the agent'); });
  expect(live.read().frozen).toBe(false);
  document.visibilityState = 'hidden'; document.dispatchEvent(new Event('visibilitychange'));
  expect(live.read().frozen).toBe(false);
  document.dispatchEvent(new Event('freeze'));
  expect(live.read().frozen).toBe(true);
  expect(live.bits() & 128).toBe(128);
  expect(agent.read().frozen).toBe(false);
  agent.prefer({ frozen: true }); expect(agent.bits() & 128).toBe(128);
  expect(() => agent.prefer({ frozen: 'maybe' })).toThrow('not a page fact');
  expect(agent.read().frozen).toBe(true);
  document.dispatchEvent(new Event('resume'));
  expect(live.read().frozen).toBe(false);
  expect(agent.read().frozen).toBe(true);
  agent.prefer({ frozen: false }); expect(agent.read().frozen).toBe(false);
  expect(told).toEqual([false, true, false]);
});

test('parsePreferArgs respects quoted values such as safe-area and preserves extension tails (LLP 1156.008.000 D9.1)', () => {
  expect(parsePreferArgs('prefer safe-area "47 0 34 0"')).toEqual({ 'safe-area': '47 0 34 0' });
  expect(preferGroups(parsePreferArgs('prefer safe-area "47 0 34 0" color-scheme dark'))).toMatchObject({
    page: { 'safe-area': '47 0 34 0' },
    media: { 'prefers-color-scheme': 'dark' },
  });
  expect(parsePreferArgs("prefer safe-area '10 0 20 0'")).toEqual({ 'safe-area': '10 0 20 0' });
  expect(parsePreferArgs('prefer extension speech.listen={"heard":"pick up milk"}'))
    .toEqual({ extension: 'speech.listen={"heard":"pick up milk"}' });
});

function rollbackFakePage(pageFacts, beforePage, reqPage) {
  pageFacts.prefer(Object.fromEntries(Object.keys(reqPage ?? {}).filter(k => k !== 'display-scale' && Object.hasOwn(beforePage, k)).map(k => [k, beforePage[k]])));
}

function makeFakeChrome({ w = 420, h = 900, dpr = 1, foldFallback = false } = {}) {
  const emulated = { ...LAUNCH_MEDIA };
  const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
  const browser = {
    scripts: new Map(), nextScript: 1, insets: {}, touch: { enabled: false },
    media: Object.entries(LAUNCH_MEDIA).map(([name, value]) => ({ name, value })),
    posture: 'continuous', metrics: { width: w, height: h, deviceScaleFactor: 1, mobile: false }, features: [],
  };
  const style = { fontSize: '', props: {}, setProperty(k, v) { this.props[k] = v; } };
  const platform = { devicePixelRatio: dpr, document: { documentElement: { style }, getElementById: () => null }, navigator: {}, getComputedStyle: () => ({ fontSize: '16px' }) };
  const pageFacts = pageReporter(true, platform);
  const modes = { density: 'cozy' };
  const modeValues = { density: ['cozy', 'compact', 'sparse'] };
  const calls = [], asked = [];
  let failCallAt = -1, failFrameAt = -1, failAfterAsk = null, failAskMessage = null, callIndex = 0, frameIndex = 0, askedOnce = false, lastRollback = null;
  const checkModes = (pins) => {
    for (const [a, v] of pins) {
      if (!modeValues[a]?.includes(v)) return `\`${a}=${v}\` names an axis or value the app's design lacks, or an axis twice`;
    }
    return null;
  };
  const matchMediaFake = (query) => {
    const m = /^\(([^:]+):\s*([^)]+)\)$/.exec(query);
    if (!m) return { matches: false, addEventListener() {}, removeEventListener() {} };
    const [, name, value] = m;
    if (name === 'pointer') return { matches: (browser.touch.enabled ? 'coarse' : 'fine') === value, addEventListener() {}, removeEventListener() {} };
    if (name === 'hover') return { matches: (browser.touch.enabled ? 'none' : 'hover') === value, addEventListener() {}, removeEventListener() {} };
    if (name === 'display-mode') return { matches: value === 'browser', addEventListener() {}, removeEventListener() {} };
    const cur = browser.media.find(f => f.name === name)?.value;
    const vals = PREFERENCES[name] ?? [];
    const matches = ['color-gamut', 'dynamic-range'].includes(name) ? vals.indexOf(value) <= vals.indexOf(cur) : cur === value;
    return { matches, addEventListener() {}, removeEventListener() {} };
  };
  const call = async (method, params = {}) => {
    if (!askedOnce && callIndex++ === failCallAt) throw new Error(`injected call failure at ${failCallAt}: ${method}`);
    calls.push([method, structuredClone(params)]);
    if (method === 'Page.addScriptToEvaluateOnNewDocument') { const id = `s${browser.nextScript++}`; browser.scripts.set(id, params.source); return { identifier: id }; }
    if (method === 'Page.removeScriptToEvaluateOnNewDocument') { browser.scripts.delete(params.identifier); return {}; }
    if (method === 'Emulation.setSafeAreaInsetsOverride') { browser.insets = { ...params.insets }; return {}; }
    if (method === 'Emulation.setTouchEmulationEnabled') { browser.touch = { ...params }; return {}; }
    if (method === 'Emulation.setEmulatedMedia') { browser.media = params.features.map(f => ({ ...f })); return {}; }
    if (method === 'Emulation.clearDevicePostureOverride') { if (foldFallback) throw new Error("wasn't found"); browser.posture = 'continuous'; return {}; }
    if (method === 'Emulation.setDevicePostureOverride') {
      if (foldFallback) throw new Error("wasn't found");
      if (!['continuous', 'folded'].includes(params.posture?.type)) throw new Error('Invalid parameters');
      browser.posture = params.posture.type; return {};
    }
    if (method === 'Emulation.setDeviceMetricsOverride') { if (foldFallback) throw new Error("wasn't found"); browser.metrics = structuredClone(params); return {}; }
    if (method === 'Emulation.setDisplayFeaturesOverride') { if (foldFallback) throw new Error("wasn't found"); browser.features = structuredClone(params.features); return {}; }
    if (method === 'Emulation.clearDisplayFeaturesOverride') { if (foldFallback) throw new Error("wasn't found"); browser.features = []; return {}; }
    return {};
  };
  const carryDisplayMode = displayModeCarrier(call, state, value => `globalThis.__exactDisplayMode = ${JSON.stringify(value)};`);
  const frame = async () => {
    if (askedOnce && failAfterAsk === 'frame') { failAfterAsk = null; throw new Error('injected post-ask frame failure'); }
    if (!askedOnce && frameIndex++ === failFrameAt) throw new Error(`injected frame failure at ${failFrameAt}`);
  };
  const evaluate = async (expression) => {
    if (askedOnce && failAfterAsk === 'readback') { failAfterAsk = null; throw new Error('injected post-ask readback failure'); }
    if (expression === 'devicePixelRatio') return dpr;
    if (expression === '({ w: innerWidth, h: innerHeight })') return { w, h };
    if (expression === "dispatchEvent(new Event('resize'))") return true;
    if (expression === `dispatchEvent(new Event(${JSON.stringify(FOLD_EVENT)}))`) return true;
    if (expression.includes('function mediaHeard') || expression.includes('__exactMediaHeard?.[')) return true;
    if (expression.includes('viewport?.segments?.length')) {
      const f = browser.features.length ? browser.features : browser.metrics.displayFeature ? [browser.metrics.displayFeature] : [];
      const vCount = f.filter(x => x.orientation === 'vertical').length + 1;
      const hCount = f.filter(x => x.orientation === 'horizontal').length + 1;
      return vCount * hCount;
    }
    const saved = globalThis.matchMedia, savedExact = globalThis.exact;
    globalThis.matchMedia = matchMediaFake;
    if (expression.includes('function checkModeInPage')) {
      globalThis.exact = { ...savedExact, agentSettled() {}, modes: { check: checkModes } };
    }
    try { return (0, eval)(expression); } finally { globalThis.matchMedia = saved; globalThis.exact = savedExact; }
  };
  const ask = async (req) => {
    if (req.rollback === true) { lastRollback?.(); lastRollback = null; return { ok: true }; }
    askedOnce = true;
    asked.push(structuredClone(req));
    if (failAskMessage) return { error: failAskMessage };
    // Models host/web-js/agent.js's page-side `prefer` handler using the real check* helpers.
    const pins = Object.entries(req.mode ?? {});
    const why = checkModes(pins);
    if (why) return { error: `prefer mode: ${why}` };
    const savedSize = [globalThis.innerWidth, globalThis.innerHeight];
    globalThis.innerWidth = w; globalThis.innerHeight = h;
    try {
      checkPage(req.page, platform);
      if (req.fold) checkFold(Object.keys(req.fold).length ? req.fold : null);
      if (req.media?.['display-mode'] != null) checkDisplayMode(req.media['display-mode']);
    } catch (e) {
      const reply = { error: e.message, ...(e.malformed === true ? { malformed: true } : {}) };
      return MalformedOperation.reply(reply);
    } finally { globalThis.innerWidth = savedSize[0]; globalThis.innerHeight = savedSize[1]; }
    const beforePage = pageFacts.read(), beforeFoldSub = structuredClone(globalThis.exact?.foldSubstitute ?? null), beforeDm = '__exactDisplayMode' in globalThis ? globalThis.__exactDisplayMode : null, beforeModes = { ...modes };
    lastRollback = () => {
      rollbackFakePage(pageFacts, beforePage, req.page);
      if (req.fold) (globalThis.exact ??= {}).foldSubstitute = beforeFoldSub;
      if (req.media?.['display-mode'] != null) { if (beforeDm == null) delete globalThis.__exactDisplayMode; else globalThis.__exactDisplayMode = beforeDm; }
      for (const [a] of pins) modes[a] = beforeModes[a];
    };
    pageFacts.prefer(req.page ?? {});
    globalThis.innerWidth = w; globalThis.innerHeight = h;
    let foldOut;
    try {
      foldOut = !req.fold ? foldEnv() : preferFold(Object.keys(req.fold).length ? req.fold : null);
    } finally { globalThis.innerWidth = savedSize[0]; globalThis.innerHeight = savedSize[1]; }
    if (req.media?.['display-mode'] != null) preferDisplayMode(req.media['display-mode']);
    for (const [a, v] of pins) modes[a] = v;
    return { page: pageFacts.read(), fold: foldOut, ...(req.mode ? { mode: { ...modes } } : {}) };
  };
  const run = async (groups, { failCall = -1, failFrame = -1, afterAsk = null, failAsk = null } = {}) => {
    calls.length = 0; asked.length = 0; callIndex = 0; frameIndex = 0; askedOnce = false;
    failCallAt = failCall; failFrameAt = failFrame; failAfterAsk = afterAsk; failAskMessage = failAsk;
    return preferWeb({ media: groups.media ?? {}, page: groups.page ?? {}, fold: groups.fold ?? {}, mode: groups.mode ?? {}, emulated, state, carryDisplayMode, call, evaluate, frame, ask });
  };
  const snapshot = async () => {
    const reply = await run({});
    return {
      reply,
      emulated: { ...emulated },
      state: structuredClone(state),
      browser: {
        scripts: [...browser.scripts.values()], insets: { ...browser.insets }, touch: { ...browser.touch },
        media: structuredClone(browser.media), posture: browser.posture, metrics: structuredClone(browser.metrics), features: structuredClone(browser.features),
      },
      page: pageFacts.read(),
      foldSubstitute: structuredClone(globalThis.exact?.foldSubstitute ?? null),
      displayModeGlobal: globalThis.__exactDisplayMode ?? null,
      modes: { ...modes },
    };
  };
  const cleanup = () => { delete globalThis.__exactDisplayMode; if (globalThis.exact) delete globalThis.exact.foldSubstitute; };
  return { run, snapshot, calls, asked, cleanup, getCounts: () => ({ calls: callIndex, frames: frameIndex }) };
}

test('preferWeb preserves origin/main call sequence for every single-row command', async () => {
  const rows = [
    ['prefers-reduced-motion', { 'prefers-reduced-motion': 'reduce' }, [['Emulation.setEmulatedMedia', expect.any(Object)]], []],
    ['prefers-color-scheme', { 'prefers-color-scheme': 'dark' }, [['Emulation.setEmulatedMedia', expect.any(Object)]], []],
    ['pointer + hover', { pointer: 'coarse', hover: 'none' }, [['Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 }]], []],
    ['display-mode', { 'display-mode': 'fullscreen' }, [['Page.addScriptToEvaluateOnNewDocument', { source: 'globalThis.__exactDisplayMode = "fullscreen";' }]], [{ op: 'prefer', media: { 'display-mode': 'fullscreen' } }]],
    ['online', { online: 'false' }, [], [{ op: 'prefer', page: { online: false } }]],
    ['root-font-size', { 'root-font-size': '20' }, [], [{ op: 'prefer', page: { 'root-font-size': 20 } }]],
    ['presented', { presented: 'false' }, [], [{ op: 'prefer', page: { presented: false } }]],
    ['gpu-tier', { 'gpu-tier': 'low' }, [], [{ op: 'prefer', page: { 'gpu-tier': 'low' } }]],
    ['posture', { posture: 'folded' }, [['Emulation.setDevicePostureOverride', { posture: { type: 'folded' } }]], [{ op: 'prefer', fold: {} }]],
    ['segments + gap', { segments: '2x1', gap: '40' }, [
      ['Emulation.setDeviceMetricsOverride', { width: 420, height: 900, deviceScaleFactor: 1, mobile: false, displayFeature: { orientation: 'vertical', offset: 190, maskLength: 40 } }],
      ['Emulation.clearDisplayFeaturesOverride', {}],
    ], [{ op: 'prefer', fold: {} }]],
    ['mode', { mode: 'density=compact' }, [], [{ op: 'prefer', mode: { density: 'compact' } }]],
    ['safe-area', { 'safe-area': '47 0 34 0' }, [['Emulation.setSafeAreaInsetsOverride', { insets: { top: 47, right: 0, bottom: 34, left: 0 } }]], []],
  ];
  for (const [label, facts, expectedCalls, expectedAsked] of rows) {
    const fake = makeFakeChrome();
    try {
      const reply = await fake.run(preferGroups(facts));
      expect(fake.calls, label).toEqual(expectedCalls);
      expect(fake.asked, label).toEqual(expectedAsked);
      if (facts['safe-area']) expect(reply.page?.['safe-area'], label).toBe('47 0 34 0');
    } finally { fake.cleanup(); }
  }
});

test('preferWeb cross product: every row x refusing column leaves state unchanged from launch and pre-preferred', async () => {
  const rows = [
    { name: 'prefers-reduced-motion', launch: { 'prefers-reduced-motion': 'reduce' }, pre: { 'prefers-reduced-motion': 'reduce' }, afterPre: { 'prefers-reduced-motion': 'no-preference' } },
    { name: 'prefers-color-scheme', launch: { 'prefers-color-scheme': 'dark' }, pre: { 'prefers-color-scheme': 'dark' }, afterPre: { 'prefers-color-scheme': 'light' } },
    { name: 'pointer+hover', launch: { pointer: 'coarse', hover: 'none' }, pre: { pointer: 'coarse', hover: 'none' }, afterPre: { pointer: 'fine', hover: 'hover' } },
    { name: 'display-mode', launch: { 'display-mode': 'fullscreen' }, pre: { 'display-mode': 'standalone' }, afterPre: { 'display-mode': 'fullscreen' } },
    { name: 'online', launch: { online: 'false' }, pre: { online: 'false' }, afterPre: { online: 'true' } },
    { name: 'root-font-size', launch: { 'root-font-size': '20' }, pre: { 'root-font-size': '24' }, afterPre: { 'root-font-size': '20' } },
    { name: 'presented', launch: { presented: 'false' }, pre: { presented: 'false' }, afterPre: { presented: 'true' } },
    { name: 'gpu-tier', launch: { 'gpu-tier': 'low' }, pre: { 'gpu-tier': 'mid' }, afterPre: { 'gpu-tier': 'low' } },
    { name: 'posture', launch: { posture: 'folded' }, pre: { posture: 'folded' }, afterPre: { posture: 'continuous' } },
    { name: 'segments+gap', launch: { segments: '2x1', gap: '40' }, pre: { segments: '1x2', gap: '20' }, afterPre: { segments: '2x1', gap: '40' } },
    { name: 'mode', launch: { mode: 'density=compact' }, pre: { mode: 'density=sparse' }, afterPre: { mode: 'density=compact' } },
    { name: 'safe-area', launch: { 'safe-area': '47 0 34 0' }, pre: { 'safe-area': '10 20 30 40' }, afterPre: { 'safe-area': '47 0 34 0' } },
  ];
  const mergeGroups = (a, b) => ({
    media: { ...a.media, ...b.media }, page: { ...a.page, ...b.page }, fold: { ...a.fold, ...b.fold }, mode: { ...a.mode, ...b.mode },
  });
  const columns = [
    { name: 'display-scale mismatch', groups: { page: { 'display-scale': 2 } }, match: /display-scale 2/, malformed: false },
    { name: 'pointer none', groups: { media: { pointer: 'none' } }, match: /Chrome prefer cannot emulate pointer none/, malformed: false },
    { name: 'gap wider than viewport', groups: { fold: { cols: 2, rows: 1, gap: 500 } }, match: /gap is wider than the viewport/, malformed: false },
    { name: 'bold-text true', groups: { page: { 'bold-text': true } }, match: /bold-text: true is not a page fact/, malformed: false },
    { name: 'unknown mode pin', groups: { mode: { bogus: 'nope' } }, match: /prefer mode:.*bogus=nope/, malformed: false },
    { name: 'malformed posture', groups: { fold: { posture: 'sideways' } }, match: /posture: sideways is folded or continuous/, malformed: true },
    { name: 'negative gap on 1x1', groups: { fold: { cols: 1, rows: 1, gap: -5 } }, match: /gap -5 is not a length/, malformed: true },
    { name: 'non-integer cols', groups: { fold: { cols: 1.5, rows: 1 } }, match: /1\.5 columns is not a count/, malformed: true },
    { name: 'unknown fold key', groups: { fold: { bogus: 1 } }, match: /bogus is not a fold fact/, malformed: true },
  ];

  for (const start of ['launch', 'pre-preferred']) {
    for (const row of rows) {
      const rowGroups = preferGroups(start === 'launch' ? row.launch : row.afterPre);
      const init = async () => {
        const fake = makeFakeChrome();
        if (start === 'pre-preferred') {
          for (const r of rows) await fake.run(preferGroups(r.pre));
        }
        return fake;
      };
      for (const col of columns) {
        const fake = await init();
        try {
          const before = await fake.snapshot();
          const combined = mergeGroups(rowGroups, col.groups);
          if (col.name === 'pointer none') delete combined.media.hover;
          const error = await fake.run(combined).then(() => null, e => e);
          expect(error, `${start} / ${row.name} x ${col.name}`).toBeTruthy();
          expect(error.message, `${start} / ${row.name} x ${col.name}`).toMatch(col.match);
          expect(error.malformed === true, `${start} / ${row.name} x ${col.name}`).toBe(col.malformed);
          expect(fake.calls, `${start} / ${row.name} x ${col.name} makes zero emulation calls`).toEqual([]);
          expect(await fake.snapshot(), `${start} / ${row.name} x ${col.name}`).toEqual(before);
        } finally { fake.cleanup(); }
      }
      // Late page-side refusal (after upfront mode check passed) rolls back every emulation.
      {
        const fake = await init();
        try {
          const before = await fake.snapshot();
          const combined = mergeGroups(rowGroups, { page: { online: false } });
          const error = await fake.run(combined, { failAsk: 'late page refusal' }).then(() => null, e => e);
          expect(error?.message, `${start} / ${row.name} x late page refusal`).toContain('late page refusal');
          expect(await fake.snapshot(), `${start} / ${row.name} x late page refusal`).toEqual(before);
        } finally { fake.cleanup(); }
      }
      // Inject call/frame failures at every index before ask answers.
      const probe = await init();
      let counts;
      try { await probe.run(rowGroups); counts = probe.getCounts(); } finally { probe.cleanup(); }
      for (let i = 0; i < counts.calls; i++) {
        const fake = await init();
        try {
          const before = await fake.snapshot();
          const error = await fake.run(rowGroups, { failCall: i }).then(() => null, e => e);
          expect(error?.message, `${start} / ${row.name} x call#${i}`).toContain(`injected call failure at ${i}`);
          expect(await fake.snapshot(), `${start} / ${row.name} x call#${i}`).toEqual(before);
        } finally { fake.cleanup(); }
      }
      for (let i = 0; i < counts.frames; i++) {
        const fake = await init();
        try {
          const before = await fake.snapshot();
          const error = await fake.run(rowGroups, { failFrame: i }).then(() => null, e => e);
          expect(error?.message, `${start} / ${row.name} x frame#${i}`).toContain(`injected frame failure at ${i}`);
          expect(await fake.snapshot(), `${start} / ${row.name} x frame#${i}`).toEqual(before);
        } finally { fake.cleanup(); }
      }
    }
    // Multi-group command combining every carrier emulation: call/frame failures at every index roll all earlier steps back.
    const multi = preferGroups(start === 'launch'
      ? { 'display-mode': 'fullscreen', 'safe-area': '47 0 34 0', pointer: 'coarse', hover: 'none', 'prefers-color-scheme': 'dark', posture: 'folded', segments: '2x1', gap: '40', online: 'false', mode: 'density=compact' }
      : { 'display-mode': 'fullscreen', 'safe-area': '47 0 34 0', pointer: 'fine', hover: 'hover', 'prefers-color-scheme': 'light', posture: 'continuous', segments: '2x1', gap: '40', online: 'true', mode: 'density=compact' });
    const initMulti = async (opts) => {
      const fake = makeFakeChrome(opts);
      if (start === 'pre-preferred') for (const r of rows) await fake.run(preferGroups(r.pre));
      return fake;
    };
    const probe = await initMulti();
    let counts;
    try { await probe.run(multi); counts = probe.getCounts(); } finally { probe.cleanup(); }
    for (let i = 0; i < counts.calls; i++) {
      const fake = await initMulti();
      try {
        const before = await fake.snapshot();
        const error = await fake.run(multi, { failCall: i }).then(() => null, e => e);
        expect(error?.message, `${start} / multi x call#${i}`).toContain(`injected call failure at ${i}`);
        expect(await fake.snapshot(), `${start} / multi x call#${i}`).toEqual(before);
      } finally { fake.cleanup(); }
    }
    for (let i = 0; i < counts.frames; i++) {
      const fake = await initMulti();
      try {
        const before = await fake.snapshot();
        const error = await fake.run(multi, { failFrame: i }).then(() => null, e => e);
        expect(error?.message, `${start} / multi x frame#${i}`).toContain(`injected frame failure at ${i}`);
        expect(await fake.snapshot(), `${start} / multi x frame#${i}`).toEqual(before);
      } finally { fake.cleanup(); }
    }
    // CDP fold fallback (browser lacks fold overrides): a later page refusal keeps prior substitute intact with no rollback error.
    const fb = await initMulti({ foldFallback: true });
    try {
      const before = await fb.snapshot();
      const error = await fb.run(multi, { failAsk: 'late fold fallback refusal' }).then(() => null, e => e);
      expect(error?.message, `${start} / foldFallback`).toBe('late fold fallback refusal');
      expect(await fb.snapshot(), `${start} / foldFallback`).toEqual(before);
    } finally { fb.cleanup(); }
  }
});

test('preferWeb restores live document __exactDisplayMode and startup script independently on rollback', async () => {
  for (const [scriptMode, liveMode] of [[null, null], ['standalone', 'standalone'], [null, 'standalone']]) {
    const fake = makeFakeChrome();
    try {
      if (scriptMode) await fake.run(preferGroups({ 'display-mode': scriptMode }));
      else if (liveMode) globalThis.__exactDisplayMode = liveMode;
      const before = await fake.snapshot();
      for (const reloadMid of [false, true]) {
        const state = { touch: false, displayMode: scriptMode, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
        const error = await preferWeb({
          media: { 'display-mode': 'fullscreen' }, page: { 'safe-area': '47 0 34 0', online: false }, fold: {}, mode: {},
          emulated: { ...LAUNCH_MEDIA }, state,
          carryDisplayMode: async (v) => { state.displayMode = v ?? null; if (reloadMid && v === 'fullscreen') globalThis.__exactDisplayMode = 'fullscreen'; },
          call: async () => ({}), frame: async () => {},
          evaluate: async (expr) => (0, eval)(expr),
          ask: async () => ({ error: 'late page refusal' }),
        }).then(() => null, e => e);
        expect(error?.message).toContain('late page refusal');
        expect(state.displayMode).toBe(scriptMode);
        expect('__exactDisplayMode' in globalThis).toBe(liveMode != null);
        expect(globalThis.__exactDisplayMode ?? null).toBe(liveMode);
        expect(await fake.snapshot()).toEqual(before);
      }
    } finally { fake.cleanup(); }
  }
});

test('wasm agentNow/agentReply rolls back thrown steps, CSS priority, runner modes, presented latch, and GPU refusals', async () => {
  const source = readFileSync(new URL('../host/web/wasm/agent.js', import.meta.url), 'utf8');
  const styleProps = new Map();
  const style = {
    get fontSize() { return styleProps.get('font-size')?.value ?? ''; },
    set fontSize(v) { if (v) styleProps.set('font-size', { value: v, priority: '' }); else styleProps.delete('font-size'); },
    setProperty(k, v, prio = '') { styleProps.set(k, { value: v, priority: prio }); },
    getPropertyValue(k) { return styleProps.get(k)?.value ?? ''; },
    getPropertyPriority(k) { return styleProps.get(k)?.priority ?? ''; },
    removeProperty(k) { styleProps.delete(k); },
    get cssText() { return [...styleProps].map(([k, { value, priority }]) => `${k}: ${value}${priority ? ' !important' : ''};`).join(' '); },
    set cssText(text) {
      styleProps.clear();
      for (const [, k, v, prio] of text.matchAll(/([\w-]+):\s*([^;!]*?)\s*(!important)?;/g)) styleProps.set(k, { value: v, priority: prio ? 'important' : '' });
    },
  };
  const platform = { devicePixelRatio: 1, document: { documentElement: { style }, getElementById: () => null }, navigator: {}, getComputedStyle: () => ({ fontSize: '16px' }) };
  const pageFacts = pageReporter(true, platform);
  const retierCalls = [], presentedCodes = [], modeSets = [];
  let failRetierOn = null, failModeSet = false, failApplyBatchOn = null, failReadOutOnce = false, failRemoveProp = null, failPresented = null, gpuRefusal = null, retierSetsGpuRefusal = false;
  let currentModes = { density: 'cozy', tone: 'warm' }, lastPageBits = pageFacts.bits(), lastRootFont = 16, pageChangedCount = 0;
  let pageChangedHook = null, failTagged = false, failDecorate = false, decorateCalls = 0, tagReads = 0, tagGen = 0, decorateExtra = null;
  const origRemoveProperty = style.removeProperty.bind(style);
  style.removeProperty = (k) => { if (k === failRemoveProp) throw new Error(`removeProperty failed for ${k}`); return origRemoveProperty(k); };
  const wasmStrings = [];
  const context = vm.createContext({
    document: platform.document,
    Event,
    dispatchEvent() {},
    performance: { now: () => 0 },
    pieces: { pending: () => null },
    presence: { pending: () => false },
    stageLoaded: () => true,
    gpuInPlay: () => false,
    globalThis: undefined,
    host: {
      viewBox: () => ({}),
      wasm: {
        exact_set_mode(ptr) {
          const text = wasmStrings[ptr];
          if (text.startsWith('?')) return wasmStrings.push(JSON.stringify({ modes: { ...currentModes } })) - 1;
          modeSets.push(text);
          if (failModeSet) return wasmStrings.push(JSON.stringify({ modes: { ...currentModes }, ops: [], error: 'mode commit refused' })) - 1;
          for (const part of text.split(',')) {
            const [axis, value] = part.split('=');
            currentModes[axis] = value;
          }
          return wasmStrings.push(JSON.stringify({ modes: { ...currentModes }, ops: [{ mode: text }] })) - 1;
        },
        exact_prefer_presented(code) {
          presentedCodes.push(code);
          if (failPresented && (failPresented.code == null || failPresented.code === code)) {
            if (failPresented.readOut) { failReadOutOnce = true; failPresented = null; return wasmStrings.push('{"ops":[]}') - 1; }
            return wasmStrings.push(JSON.stringify({ ops: [], error: failPresented.error })) - 1;
          }
          return wasmStrings.push('{"ops":[]}') - 1;
        },
      },
    },
    pageFacts,
    pageChanged() { pageChangedCount++; lastPageBits = pageFacts.bits(); lastRootFont = pageFacts.rootFontSize(); pageChangedHook?.(); },
    foldChanged() {},
    preparePrefer, preferSteps, foldEnv, FOLD_EVENT,
    writeIn(s) { return wasmStrings.push(s) - 1; },
    readOut(i) { if (failReadOutOnce) { failReadOutOnce = false; throw new Error('readOut failed after commit'); } return wasmStrings[i]; },
    applyBatch(batch) {
      if (failApplyBatchOn && batch?.modes?.density === failApplyBatchOn) {
        failApplyBatchOn = null;
        throw new Error(`applyBatch failed for ${batch.modes.density}`);
      }
    },
    ask() { return {}; },
    tagged(r) { tagReads++; if (failTagged) { failTagged = false; throw new Error('tag read failed'); } return r ? { ...r, generation: ++tagGen, epoch: 0, incarnation: 1, clock: 0 } : r; },
    agentMode: true,
    views: new Map(),
  });
  context.globalThis = context;
  context.exact = {
    gpu: {
      retier(tier) {
        retierCalls.push(tier);
        if (retierSetsGpuRefusal && tier === 'low') { gpuRefusal = { error: 'canvas bind failed during retier' }; return; }
        if (tier === failRetierOn) throw new Error(`retier failed for ${tier}`);
      },
      decorate(_request, reply) {
        decorateCalls++;
        if (failDecorate) { failDecorate = false; throw new Error('decorate failed'); }
        if (!reply || reply.error) return reply;
        return gpuRefusal ?? (decorateExtra ? { ...reply, ...decorateExtra } : reply);
      },
    },
  };
  vm.runInContext(`${glueDeclarations(source, ['agent', 'agentNow', 'agentReply', 'agentSettled'])}\nthis.agent = agent;\nthis.agentNow = agentNow;\nthis.agentReply = agentReply;\nthis.agentSettled = agentSettled;`, context);

  // 1. Thrown apply step (retier throwing on 'low') rolls back online, gpu-tier, display-scale companion, and presented latch.
  failRetierOn = 'low';
  const retierReply = context.agentNow({ op: 'prefer', page: { 'display-scale': 1, online: false, presented: false, 'gpu-tier': 'low' } });
  expect(retierReply.error).toContain('retier failed for low');
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read().presented).toBe(true);
  expect(pageFacts.read()['gpu-tier']).toBe('high');
  expect(lastPageBits).toBe(pageFacts.bits());
  expect(retierCalls).toEqual(['low', 'high']);
  // Waived under agentMode: write-only exact_prefer_presented rolls back from launch with hold code 2 (QUEUE.md).
  expect(presentedCodes).toEqual([1, 2]);
  failRetierOn = null;

  // 1b. From pre-preferred presented=false, rollback restores hold code 1.
  presentedCodes.length = 0;
  expect(context.agentNow({ op: 'prefer', page: { presented: false } }).error).toBeUndefined();
  presentedCodes.length = 0;
  failRetierOn = 'low';
  expect(context.agentNow({ op: 'prefer', page: { presented: true, 'gpu-tier': 'low' } }).error).toContain('retier failed for low');
  expect(presentedCodes).toEqual([2, 1]);
  expect(pageFacts.read().presented).toBe(false);
  failRetierOn = null;
  expect(context.agentNow({ op: 'prefer', page: { presented: true } }).error).toBeUndefined();

  // 1c. Runner batch.error on presented apply rolls back pageFacts without calling restore; on restore it propagates through preferSteps.
  presentedCodes.length = 0;
  failPresented = { code: 1, error: 'presented apply refused' };
  const presApplyErr = context.agentNow({ op: 'prefer', page: { online: false, presented: false } });
  failPresented = null;
  expect(presApplyErr.error).toContain('prefer presented: presented apply refused');
  expect(presentedCodes).toEqual([1]);
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read().presented).toBe(true);

  presentedCodes.length = 0; retierCalls.length = 0;
  failRetierOn = 'low';
  failPresented = { code: 2, error: 'presented restore refused' };
  const presRestoreErr = context.agentNow({ op: 'prefer', page: { online: false, presented: false, 'gpu-tier': 'low' } });
  failRetierOn = null; failPresented = null;
  expect(presRestoreErr.error).toContain('retier failed for low');
  expect(presRestoreErr.error).toContain('rollback failed: prefer presented: presented restore refused');
  expect(presentedCodes).toEqual([1, 2]);
  expect(retierCalls).toEqual(['low', 'high']);
  expect(pageFacts.read().online).toBe(true);

  presentedCodes.length = 0;
  failPresented = { code: 1, readOut: true };
  const presReadOutErr = context.agentNow({ op: 'prefer', page: { online: false, presented: false } });
  expect(presReadOutErr.error).toContain('readOut failed after commit');
  expect(presentedCodes).toEqual([1, 2]);
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read().presented).toBe(true);

  // 2. Mode refusal after check passes restores absent root-font-size CSS declarations from launch.
  failModeSet = true;
  const fromLaunch = context.agentNow({ op: 'prefer', page: { online: false, 'root-font-size': 20 }, mode: { density: 'compact' } });
  expect(fromLaunch.error).toContain('mode commit refused');
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read()['root-font-size']).toBe(16);
  expect(lastRootFont).toBe(16);
  expect(style.fontSize).toBe('');
  expect(style.getPropertyValue('--exact-host-font-size')).toBe('');

  // 3. Font rollback preserves CSS declaration priority (!important) and unrelated inline styles written during apply.
  style.setProperty('font-size', '24px', 'important');
  style.setProperty('--exact-host-font-size', '24px', 'important');
  style.setProperty('color', 'red');
  let wroteColorScheme = false;
  pageChangedHook = () => { if (!wroteColorScheme) { wroteColorScheme = true; style.setProperty('color-scheme', 'dark'); } };
  failRetierOn = 'low';
  const prioReply = context.agentNow({ op: 'prefer', page: { 'root-font-size': 20, 'gpu-tier': 'low' } });
  pageChangedHook = null;
  expect(prioReply.error).toContain('retier failed for low');
  expect(style.getPropertyValue('font-size')).toBe('24px');
  expect(style.getPropertyPriority('font-size')).toBe('important');
  expect(style.getPropertyValue('--exact-host-font-size')).toBe('24px');
  expect(style.getPropertyPriority('--exact-host-font-size')).toBe('important');
  expect(style.getPropertyValue('color')).toBe('red');
  expect(style.getPropertyValue('color-scheme')).toBe('dark');
  failRetierOn = null;
  style.removeProperty('font-size');
  style.removeProperty('--exact-host-font-size');
  style.removeProperty('color');
  style.removeProperty('color-scheme');

  // 4. Mode refusal from pre-preferred root-font-size 24 restores both declarations to 24px.
  failModeSet = false;
  expect(context.agentNow({ op: 'prefer', page: { 'root-font-size': 24 } }).error).toBeUndefined();
  expect(style.fontSize).toBe('24px');
  expect(style.getPropertyValue('--exact-host-font-size')).toBe('24px');
  failModeSet = true;
  const fromPre = context.agentNow({ op: 'prefer', page: { 'root-font-size': 20 }, mode: { density: 'compact' } });
  expect(fromPre.error).toContain('mode commit refused');
  expect(pageFacts.read()['root-font-size']).toBe(24);
  expect(style.fontSize).toBe('24px');
  expect(style.getPropertyValue('--exact-host-font-size')).toBe('24px');
  failModeSet = false;

  // 5. Throwing applyBatch(modes) after exact_set_mode commits restores only the named axis, leaving unnamed axes alone.
  modeSets.length = 0;
  currentModes = { density: 'cozy', tone: 'warm' };
  let setToneOnce = false;
  pageChangedHook = () => { if (!setToneOnce) { setToneOnce = true; currentModes.tone = 'cool'; } };
  failApplyBatchOn = 'compact';
  const batchReply = context.agentNow({ op: 'prefer', page: { online: false }, mode: { density: 'compact' } });
  pageChangedHook = null;
  expect(batchReply.error).toContain('applyBatch failed for compact');
  expect(currentModes).toEqual({ density: 'cozy', tone: 'cool' });
  expect(modeSets).toEqual(['density=compact', 'density=cozy']);
  expect(pageFacts.read().online).toBe(true);
  currentModes.tone = 'warm';

  // 5b. When a step before exact_set_mode throws, rollback does not call exact_set_mode and keeps unnamed axes changed during apply.
  modeSets.length = 0;
  setToneOnce = false;
  pageChangedHook = () => { if (!setToneOnce) { setToneOnce = true; currentModes.tone = 'cool'; } };
  failRetierOn = 'low';
  const preModeReply = context.agentNow({ op: 'prefer', page: { 'gpu-tier': 'low' }, mode: { density: 'compact' } });
  pageChangedHook = null;
  failRetierOn = null;
  expect(preModeReply.error).toContain('retier failed for low');
  expect(modeSets).toEqual([]);
  expect(currentModes).toEqual({ density: 'cozy', tone: 'cool' });
  currentModes.tone = 'warm';

  // 6. Persisting GPU refusal rolls back applied page facts after pageChanged.
  gpuRefusal = { error: 'canvas bind failed before prefer' };
  const preGpu = context.agentNow({ op: 'prefer', page: { online: false } });
  expect(preGpu.error).toBe('canvas bind failed before prefer');
  expect(pageFacts.read().online).toBe(true);
  expect(lastPageBits).toBe(pageFacts.bits());
  gpuRefusal = null;

  // 7. Apply-time GPU refusal (set during retier without throwing) rolls back page, gpu-tier, and mode.
  retierSetsGpuRefusal = true;
  modeSets.length = 0;
  const postGpu = context.agentNow({ op: 'prefer', page: { online: false, 'gpu-tier': 'low' }, mode: { density: 'compact' } });
  expect(postGpu.error).toBe('canvas bind failed during retier');
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read()['gpu-tier']).toBe('high');
  expect(currentModes.density).toBe('cozy');
  expect(modeSets).toEqual(['density=compact', 'density=cozy']);
  retierSetsGpuRefusal = false;
  gpuRefusal = null;

  // 7b. Reply tagging and GPU decoration run once inside the page transaction, early refusals are tagged once, and a throw rolls back cleanly.
  tagReads = 0; decorateCalls = 0;
  const earlyMalformed = await context.agentSettled({ op: 'prefer', mode: { 'a,b': '1' } });
  expect(earlyMalformed).toMatchObject({ malformed: true, error: expect.stringContaining('holds no'), generation: expect.any(Number), epoch: 0, incarnation: 1, clock: 0 });
  expect(tagReads).toBe(1);
  expect(decorateCalls).toBe(0);

  decorateCalls = 0; tagReads = 0; decorateExtra = { decorated: 'once' };
  const okSettled = await context.agentSettled({ op: 'prefer', page: { online: true } });
  decorateExtra = null;
  expect(okSettled.error).toBeUndefined();
  expect(okSettled.decorated).toBe('once');
  expect(okSettled.generation).toEqual(expect.any(Number));
  expect(decorateCalls).toBe(1);
  expect(tagReads).toBe(1);
  for (const [kind, fail] of [['tagged', () => { failTagged = true; }], ['decorate', () => { failDecorate = true; }]]) {
    decorateCalls = 0; tagReads = 0;
    fail();
    const thrown = await context.agentSettled({ op: 'prefer', page: { online: false } });
    expect(thrown.error, kind).toMatch(/tag read failed|decorate failed/);
    expect(pageFacts.read().online, kind).toBe(true);
    expect(lastPageBits, kind).toBe(pageFacts.bits());
    expect(decorateCalls, kind).toBe(1);
    expect(tagReads, kind).toBe(1);
    if (kind === 'decorate') expect(thrown.generation, kind).toEqual(expect.any(Number));
  }

  // 7b2. If exact_set_mode commits and readOut throws, rollback still restores the named mode axis.
  modeSets.length = 0;
  currentModes = { density: 'cozy', tone: 'warm' };
  const origSetMode = context.host.wasm.exact_set_mode;
  context.host.wasm.exact_set_mode = (ptr) => {
    const res = origSetMode(ptr);
    if (!wasmStrings[ptr].startsWith('?') && wasmStrings[ptr].includes('compact')) failReadOutOnce = true;
    return res;
  };
  const readOutReply = await context.agentSettled({ op: 'prefer', page: { online: false }, mode: { density: 'compact' } });
  context.host.wasm.exact_set_mode = origSetMode;
  expect(readOutReply.error).toContain('readOut failed after commit');
  expect(readOutReply.generation).toEqual(expect.any(Number));
  expect(currentModes).toEqual({ density: 'cozy', tone: 'warm' });
  expect(modeSets).toEqual(['density=compact', 'density=cozy']);
  expect(pageFacts.read().online).toBe(true);

  // 7b3. A font restoration error does not skip fold restore, display-mode restore, or pageChanged().
  style.removeProperty('font-size');
  style.removeProperty('--exact-host-font-size');
  const savedOuterExact = globalThis.exact, savedOuterDm = globalThis.__exactDisplayMode;
  const twoColFold = { posture: 'continuous', cols: 2, rows: 1, rects: [[0, 0, 200, 900], [220, 0, 200, 900]] };
  try {
    globalThis.exact = { foldSubstitute: twoColFold };
    globalThis.__exactDisplayMode = 'fullscreen';
    context.exact.foldSubstitute = twoColFold;
    context.__exactDisplayMode = 'fullscreen';
    pageChangedCount = 0;
    failRetierOn = 'low';
    failRemoveProp = '--exact-host-font-size';
    const fontErrReply = context.agentNow({
      op: 'prefer',
      page: { online: false, 'root-font-size': 20, 'gpu-tier': 'low' },
      fold: { posture: 'folded' },
      media: { 'display-mode': 'standalone' },
    });
    failRetierOn = null;
    failRemoveProp = null;
    expect(fontErrReply.error).toContain('retier failed for low');
    expect(fontErrReply.error).toContain('rollback failed: removeProperty failed for --exact-host-font-size');
    expect(context.exact.foldSubstitute).toEqual(twoColFold);
    expect(context.__exactDisplayMode).toBe('fullscreen');
    expect(pageFacts.read().online).toBe(true);
    expect(lastPageBits).toBe(pageFacts.bits());
    expect(pageChangedCount).toBe(2);
  } finally {
    failRetierOn = null;
    failRemoveProp = null;
    if (savedOuterExact === undefined) delete globalThis.exact; else globalThis.exact = savedOuterExact;
    if (savedOuterDm === undefined) delete globalThis.__exactDisplayMode; else globalThis.__exactDisplayMode = savedOuterDm;
    delete context.exact.foldSubstitute;
    delete context.__exactDisplayMode;
    style.removeProperty('font-size');
    style.removeProperty('--exact-host-font-size');
  }

  // 7c. A restore that fails leaves the other restores done and is named in the reply.
  retierSetsGpuRefusal = true;
  failRetierOn = 'high';
  modeSets.length = 0;
  const halfBack = context.agentNow({ op: 'prefer', page: { online: false, 'gpu-tier': 'low' }, mode: { density: 'compact' } });
  expect(halfBack.error).toBe('canvas bind failed during retier (rollback failed: retier failed for high)');
  expect(pageFacts.read().online).toBe(true);
  expect(pageFacts.read()['gpu-tier']).toBe('high');
  expect(currentModes.density).toBe('cozy');
  expect(modeSets).toEqual(['density=compact', 'density=cozy']);
  retierSetsGpuRefusal = false;
  failRetierOn = null;
  gpuRefusal = null;

  // 8. Real gpu-glue.js failed-surface-bind fixture: if the surface stays mounted, rollback restores online=true;
  // if prefer online false unmounts the online-only failed surface, its bind error clears and prefer succeeds.
  const sf = await surfaceFixture({ initialBindFail: 1, error: 'canvas bind refused' });
  expect(() => sf.create(1)).toThrow('canvas bind refused');
  await sf.exact.gpu.settled();
  const prevGpu = context.exact.gpu;
  context.exact.gpu = sf.exact.gpu;
  const realGpuReply = context.agentNow({ op: 'prefer', page: { online: false } });
  expect(realGpuReply.error).toContain('canvas bind refused');
  expect(pageFacts.read().online).toBe(true);
  expect(lastPageBits).toBe(pageFacts.bits());
  pageChangedHook = () => { if (!pageFacts.read().online) sf.exact.gpu.destroy(1); };
  const clearedGpuReply = context.agentNow({ op: 'prefer', page: { online: false } });
  pageChangedHook = null;
  context.exact.gpu = prevGpu;
  expect(clearedGpuReply.error).toBeUndefined();
  expect(clearedGpuReply.page.online).toBe(false);
  expect(pageFacts.read().online).toBe(false);
  expect(context.agentNow({ op: 'prefer', page: { online: true } }).error).toBeUndefined();

  // 9. agentNow returns an already-handled prefer reply before reading gpu.decorate a second time.
  let decorateReads = 0;
  context.exact.gpu = {
    get decorate() {
      decorateReads++;
      if (decorateReads > 1) throw new Error('decorate read twice');
      return (_req, rep) => rep;
    },
  };
  const getterReply = context.agentNow({ op: 'prefer', page: { online: false } });
  expect(getterReply.error).toBeUndefined();
  expect(getterReply.page.online).toBe(false);
  expect(decorateReads).toBe(1);
  decorateReads = 0;
  const getterSettled = await context.agentSettled({ op: 'prefer', page: { online: true } });
  expect(getterSettled.error).toBeUndefined();
  expect(getterSettled.page.online).toBe(true);
  expect(decorateReads).toBe(1);
  context.exact.gpu = prevGpu;
});

test('preferWeb post-apply frame or read-back failure rolls back both carrier and page state', async () => {
  for (const kind of ['frame', 'readback']) {
    const fake = makeFakeChrome();
    try {
      const before = await fake.snapshot();
      const error = await fake.run(preferGroups({ 'prefers-color-scheme': 'dark', pointer: 'coarse', online: 'false' }), { afterAsk: kind }).then(() => null, e => e);
      expect(error?.message).toContain(`injected post-ask ${kind} failure`);
      expect(error?.message).not.toContain('prefer applied');
      expect(await fake.snapshot()).toEqual(before);
    } finally { fake.cleanup(); }
  }
  // The carrier asks for no tags: the session's `tagged` reads them and adds them after the reply's own fields, as on main.
  for (const page of [{ online: false }, { 'safe-area': '47 0 34 0' }]) {
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } }, asked = [];
    const ask = async req => { asked.push(req.op); return { page: { online: req.page.online }, fold: {} }; };
    const out = await preferWeb({ media: {}, page, fold: {}, mode: {}, emulated: { ...LAUNCH_MEDIA }, state, call: async () => ({}), evaluate: async () => ({}), frame: async () => {}, ask });
    expect(asked).toEqual(page.online === undefined ? [] : ['prefer']);
    expect(Object.entries(out)).toEqual(page.online === undefined ? [['media', {}], ['page', { 'safe-area': '47 0 34 0' }]] : [['media', {}], ['page', { online: false }], ['fold', {}]]);
  }
});

test('preferWeb rollback restores every affected emulation when an intermediate wait fails and surfaces the restoration error', async () => {
  const emulated = { ...LAUNCH_MEDIA };
  const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
  const browser = { insets: {}, touch: false, media: null, posture: 'continuous', metrics: null, features: [] };
  const call = async (method, params = {}) => {
    if (method === 'Emulation.setSafeAreaInsetsOverride') browser.insets = { ...params.insets };
    if (method === 'Emulation.setTouchEmulationEnabled') browser.touch = params.enabled;
    if (method === 'Emulation.setEmulatedMedia') browser.media = params.features;
    if (method === 'Emulation.clearDevicePostureOverride') browser.posture = 'continuous';
    if (method === 'Emulation.setDevicePostureOverride') browser.posture = params.posture.type;
    if (method === 'Emulation.setDeviceMetricsOverride') browser.metrics = params;
    if (method === 'Emulation.clearDisplayFeaturesOverride') browser.features = [];
    if (method === 'Emulation.setDisplayFeaturesOverride') browser.features = params.features;
    return {};
  };
  // Frame throws whenever touch emulation is enabled (including during safe-area rollback before touch is disabled).
  const frame = async () => { if (browser.touch) throw new Error('frame failed under touch'); };
  const err = await preferWeb({
    media: { pointer: 'coarse' }, page: { 'safe-area': '47 0 34 0' }, fold: {}, mode: {},
    emulated, state, call, evaluate: async () => true, frame, ask: async () => ({ page: {}, fold: {} }),
  }).then(() => null, e => e);
  expect(err?.message).toContain('frame failed under touch');
  expect(err?.message).toContain('rollback failed: frame failed under touch');
  expect(browser.insets).toEqual({});
  expect(browser.touch).toBe(false);
  expect(state.safeArea).toBeUndefined();
  expect(state.touch).toBe(false);
});

test('preferWeb reports CDP errors while restoring a previously installed fold override and continues independent restore steps', async () => {
  const makeFoldChrome = ({ failRestoreMethod = null, failForwardMethod = null, failDisplayFeatures = false } = {}) => {
    const emulated = { ...LAUNCH_MEDIA };
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
    const browser = { touch: false, media: { ...LAUNCH_MEDIA }, posture: 'continuous', metrics: null, features: [] };
    const restoreCalls = [], foldEvents = [];
    let asked = false;
    const call = async (method, params = {}) => {
      if (asked) restoreCalls.push([method, structuredClone(params)]);
      if (asked && method === failRestoreMethod) throw new Error('Invalid parameters');
      if (!asked && method === failForwardMethod) throw new Error('target closed');
      if (failDisplayFeatures && method === 'Emulation.setDisplayFeaturesOverride') throw new Error('Only one display feature');
      if (method === 'Emulation.setTouchEmulationEnabled') browser.touch = params.enabled;
      if (method === 'Emulation.setEmulatedMedia') browser.media = Object.fromEntries(params.features.map(f => [f.name, f.value]));
      if (method === 'Emulation.clearDevicePostureOverride') browser.posture = 'continuous';
      if (method === 'Emulation.setDevicePostureOverride') browser.posture = params.posture.type;
      if (method === 'Emulation.setDeviceMetricsOverride') browser.metrics = structuredClone(params);
      if (method === 'Emulation.clearDisplayFeaturesOverride') browser.features = [];
      if (method === 'Emulation.setDisplayFeaturesOverride') browser.features = structuredClone(params.features);
      return {};
    };
    const evaluate = async expr => {
      if (expr === '({ w: innerWidth, h: innerHeight })') return { w: 420, h: 900 };
      if (expr === `dispatchEvent(new Event(${JSON.stringify(FOLD_EVENT)}))`) { foldEvents.push(expr); return true; }
      if (expr.includes('viewport?.segments?.length')) {
        const f = browser.features.length ? browser.features : browser.metrics?.displayFeature ? [browser.metrics.displayFeature] : [];
        return (f.filter(x => x.orientation === 'vertical').length + 1) * (f.filter(x => x.orientation === 'horizontal').length + 1);
      }
      return true;
    };
    const run = (groups, failAsk = null) => {
      asked = false; restoreCalls.length = 0; foldEvents.length = 0;
      return preferWeb({
        media: groups.media ?? {}, page: groups.page ?? {}, fold: groups.fold ?? {}, mode: groups.mode ?? {},
        emulated, state, call, evaluate, frame: async () => {},
        ask: async () => { asked = true; return failAsk ? { error: failAsk } : { page: {}, fold: {} }; },
      });
    };
    return { run, state, browser, emulated, restoreCalls, foldEvents };
  };

  // 1. Vertical divider -> horizontal divider + touch + scheme + posture, page refuses, restoring metrics throws Invalid parameters.
  {
    const c = makeFoldChrome({ failRestoreMethod: 'Emulation.setDeviceMetricsOverride' });
    await c.run(preferGroups({ segments: '2x1', gap: '40' }));
    expect(c.browser.metrics.displayFeature.orientation).toBe('vertical');
    const err = await c.run(
      preferGroups({ pointer: 'coarse', 'prefers-color-scheme': 'dark', posture: 'folded', segments: '1x2', gap: '20', online: 'false' }),
      'page refused',
    ).then(() => null, e => e);
    expect(err?.message).toBe('page refused (rollback failed: Invalid parameters)');
    expect(c.browser.metrics.displayFeature.orientation).toBe('horizontal');
    expect(c.state.fold).toEqual({ posture: 'continuous', cols: 1, rows: 2, gap: 20 });
    expect(c.browser.touch).toBe(false);
    expect(c.browser.media['prefers-color-scheme']).toBe('light');
    expect(c.browser.posture).toBe('continuous');
    expect(c.restoreCalls.map(([m]) => m)).toContain('Emulation.clearDisplayFeaturesOverride');
  }

  // 2. Posture restore throws Invalid parameters -> reported, and display metrics still restore vertical divider.
  {
    const c = makeFoldChrome({ failRestoreMethod: 'Emulation.clearDevicePostureOverride' });
    await c.run(preferGroups({ segments: '2x1', gap: '40' }));
    const err = await c.run(
      preferGroups({ posture: 'folded', segments: '1x2', gap: '20', online: 'false' }),
      'page refused',
    ).then(() => null, e => e);
    expect(err?.message).toBe('page refused (rollback failed: Invalid parameters)');
    expect(c.browser.posture).toBe('folded');
    expect(c.browser.metrics.displayFeature.orientation).toBe('vertical');
    expect(c.state.fold).toEqual({ posture: 'folded', cols: 2, rows: 1, gap: 40 });
  }

  // 3. Partial forward fallback (2x2 setDisplayFeaturesOverride unsupported after metrics cleared 2x1): rollback restores 2x1 without calling unsupported override.
  {
    const c = makeFoldChrome({ failDisplayFeatures: true });
    await c.run(preferGroups({ segments: '2x1', gap: '40' }));
    const err = await c.run(
      preferGroups({ posture: 'folded', segments: '2x2', gap: '20', online: 'false' }),
      'page refused',
    ).then(() => null, e => e);
    expect(err?.message).toBe('page refused');
    expect(c.browser.posture).toBe('continuous');
    expect(c.browser.metrics.displayFeature.orientation).toBe('vertical');
    expect(c.state.fold).toEqual({ posture: 'continuous', cols: 2, rows: 1, gap: 40 });
    expect(c.restoreCalls.map(([m]) => m)).not.toContain('Emulation.setDisplayFeaturesOverride');
    expect(c.foldEvents).toHaveLength(1);
  }

  // 4. Multi-divider 2x2 -> 2x1 where clearDisplayFeaturesOverride fails (non-fallback): rollback clears displayFeature and restores state.fold to 2x2.
  {
    const c = makeFoldChrome({ failForwardMethod: 'Emulation.clearDisplayFeaturesOverride' });
    await c.run(preferGroups({ segments: '2x2', gap: '20' }));
    expect(c.browser.features).toHaveLength(2);
    expect(c.state.fold).toEqual({ posture: 'continuous', cols: 2, rows: 2, gap: 20 });
    const err = await c.run(preferGroups({ segments: '2x1', gap: '40' })).then(() => null, e => e);
    expect(err?.message).toBe('target closed');
    expect(c.browser.metrics.displayFeature).toBeUndefined();
    expect(c.browser.features).toHaveLength(2);
    expect(c.state.fold).toEqual({ posture: 'continuous', cols: 2, rows: 2, gap: 20 });
    expect(c.foldEvents).toHaveLength(1);
  }
});

test('preferWeb skips rollback for carrier steps that failed before mutating the browser', async () => {
  // 1. Unsupported safe-area throws forward: no second safe-area call, no resize, no touch/media calls, no false rollback suffix.
  {
    const calls = [], evals = [];
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
    const err = await preferWeb({
      media: { pointer: 'coarse', 'prefers-color-scheme': 'dark' }, page: { 'safe-area': '47 0 34 0' }, fold: {}, mode: {},
      emulated: { ...LAUNCH_MEDIA }, state,
      call: async (m, p) => {
        calls.push([m, p]);
        if (m === 'Emulation.setSafeAreaInsetsOverride') throw new Error("'Emulation.setSafeAreaInsetsOverride' wasn't found");
        return {};
      },
      evaluate: async e => { evals.push(e); return true; },
      frame: async () => {},
      ask: async () => ({ page: {}, fold: {} }),
    }).then(() => null, e => e);
    expect(err?.message).toBe("prefer safe-area: this browser could not set the insets: 'Emulation.setSafeAreaInsetsOverride' wasn't found");
    expect(calls).toEqual([['Emulation.setSafeAreaInsetsOverride', { insets: { top: 47, right: 0, bottom: 34, left: 0 } }]]);
    expect(evals).toEqual([]);
  }

  // 2. Touch fails after safe-area succeeded: safe-area rolls back, touch and emulated media do not run in rollback.
  {
    const calls = [];
    const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
    const err = await preferWeb({
      media: { pointer: 'coarse', 'prefers-color-scheme': 'dark' }, page: { 'safe-area': '47 0 34 0' }, fold: {}, mode: {},
      emulated: { ...LAUNCH_MEDIA }, state,
      call: async (m, p) => {
        calls.push([m, p]);
        if (m === 'Emulation.setTouchEmulationEnabled') throw new Error('touch unsupported');
        return {};
      },
      evaluate: async () => true, frame: async () => {}, ask: async () => ({ page: {}, fold: {} }),
    }).then(() => null, e => e);
    expect(err?.message).toBe('touch unsupported');
    expect(calls.map(([m]) => m)).toEqual([
      'Emulation.setSafeAreaInsetsOverride',
      'Emulation.setTouchEmulationEnabled',
      'Emulation.setSafeAreaInsetsOverride',
    ]);
    expect(state.safeArea).toBeUndefined();
  }

  // 3. carryDisplayMode marks mutation only after remove or add succeeds: refusal to remove does not retry removal,
  // while failure to add after a successful removal restores the removed startup script.
  {
    const runCarrier = async ({ initial = null, failRemove = false, failAddOnce = false } = {}) => {
      const scripts = new Map(), calls = [];
      let nextId = 1, armed = false, addFailed = false;
      const state = { touch: false, displayMode: null, safeArea: undefined, fold: { posture: 'continuous', cols: 1, rows: 1, gap: 0 } };
      const call = async (m, p = {}) => {
        calls.push([m, p]);
        if (m === 'Page.removeScriptToEvaluateOnNewDocument') {
          if (armed && failRemove) throw new Error('removeScript refused');
          scripts.delete(p.identifier);
          return {};
        }
        if (m === 'Page.addScriptToEvaluateOnNewDocument') {
          if (armed && failAddOnce && !addFailed) { addFailed = true; throw new Error('addScript failed'); }
          const id = `s${nextId++}`;
          scripts.set(id, p.source);
          return { identifier: id };
        }
        return {};
      };
      const carry = displayModeCarrier(call, state, v => `globalThis.__exactDisplayMode = ${JSON.stringify(v)};`);
      if (initial) await carry(initial);
      armed = true;
      calls.length = 0;
      const err = await preferWeb({
        media: { 'display-mode': 'fullscreen' }, page: {}, fold: {}, mode: {},
        emulated: { ...LAUNCH_MEDIA }, state, carryDisplayMode: carry, call,
        evaluate: async () => ({ has: initial != null, value: initial ?? undefined }), frame: async () => {}, ask: async () => ({}),
      }).then(() => null, e => e);
      return { err, calls, scripts: [...scripts.values()], state };
    };

    const fromNull = await runCarrier({ failAddOnce: true });
    expect(fromNull.err?.message).toBe('addScript failed');
    expect(fromNull.calls.map(([m]) => m)).toEqual(['Page.addScriptToEvaluateOnNewDocument']);
    expect(fromNull.scripts).toEqual([]);
    expect(fromNull.state.displayMode).toBeNull();

    const removeRefused = await runCarrier({ initial: 'standalone', failRemove: true });
    expect(removeRefused.err?.message).toBe('removeScript refused');
    expect(removeRefused.calls.map(([m]) => m)).toEqual(['Page.removeScriptToEvaluateOnNewDocument']);
    expect(removeRefused.scripts).toEqual(['globalThis.__exactDisplayMode = "standalone";']);
    expect(removeRefused.state.displayMode).toBe('standalone');

    const addAfterRemove = await runCarrier({ initial: 'standalone', failAddOnce: true });
    expect(addAfterRemove.err?.message).toBe('addScript failed');
    expect(addAfterRemove.calls.map(([m]) => m)).toEqual([
      'Page.removeScriptToEvaluateOnNewDocument',
      'Page.addScriptToEvaluateOnNewDocument',
      'Page.addScriptToEvaluateOnNewDocument',
    ]);
    expect(addAfterRemove.scripts).toEqual(['globalThis.__exactDisplayMode = "standalone";']);
    expect(addAfterRemove.state.displayMode).toBe('standalone');
  }
});

test('checkModeInPage uses JS-target mode validation when exact.writeIn and exact.wasm exist without exact.readOut', async () => {
  const checkModes = pins => pins.some(([a, v]) => a !== 'density' || v !== 'compact') ? 'unknown mode' : null;
  const savedExact = globalThis.exact;
  // Models a JS-target page with a mounted 2D canvas (canvas2d.js) or GPU surface (pieces.js).
  globalThis.exact = { agentSettled() {}, writeIn: () => 0, wasm: {}, modes: { check: checkModes } };
  try {
    expect(checkModeInPage({ bogus: 'nope' })).toEqual({ error: 'prefer mode: unknown mode' });
    expect(checkModeInPage({ density: 'compact' })).toBeNull();
    const calls = [];
    const chromeErr = await preferWeb({
      media: { pointer: 'coarse' }, page: {}, fold: {}, mode: { bogus: 'nope' },
      emulated: { ...LAUNCH_MEDIA }, call: async (m, p) => calls.push([m, p]),
      evaluate: async expr => (0, eval)(expr), frame: async () => {}, ask: async () => ({}),
    }).then(() => null, e => e);
    expect(chromeErr?.message).toBe('prefer mode: unknown mode');
    expect(calls).toEqual([]);

    let emulateCalls = 0;
    const pwErr = await preferPlaywright({
      name: 'firefox', emulated: { 'prefers-color-scheme': 'light' },
      page: { async emulateMedia() { emulateCalls++; }, async evaluate(fn, arg) { return fn(arg); } },
      frame: async () => {}, ask: async () => ({}),
      media: { 'prefers-color-scheme': 'dark' }, pageFacts: {}, mode: { bogus: 'nope' },
    }).then(() => null, e => e);
    expect(pwErr?.message).toBe('prefer mode: unknown mode');
    expect(emulateCalls).toBe(0);

    // JS target without modes (no forma axes) still refuses when writeIn + wasm exist without readOut.
    delete globalThis.exact.modes;
    expect(checkModeInPage({ bogus: 'nope' })?.error).toContain('bogus=nope');

    // Wasm target (exact.readOut present) uses exact_set_mode.
    const strings = [];
    globalThis.exact = {
      writeIn: s => strings.push(s) - 1,
      readOut: i => strings[i],
      wasm: { exact_set_mode: ptr => strings.push(JSON.stringify(strings[ptr] === '?density=compact' ? { modes: { density: 'compact' } } : { error: 'wasm unknown' })) - 1 },
    };
    expect(checkModeInPage({ bogus: 'nope' })).toEqual({ error: 'prefer mode: wasm unknown' });
    expect(checkModeInPage({ density: 'compact' })).toBeNull();
  } finally { globalThis.exact = savedExact; }
});

test('preferSteps throws at the first failure applying; restoring runs every step and names each failure', () => {
  const ran = [], fail = name => () => { ran.push(name); throw new Error(`${name} failed`); }, ok = name => () => { ran.push(name); };
  expect(() => preferSteps(false, [ok('a'), fail('b'), ok('c')])).toThrow('b failed');
  expect(ran).toEqual(['a', 'b']);
  ran.length = 0;
  expect(preferSteps(true, [fail('a'), ok('b'), fail('c')])).toBe(' (rollback failed: a failed; c failed)');
  expect(ran).toEqual(['a', 'b', 'c']);
  expect(preferSteps(true, [ok('d')])).toBe('');
});

test('checkFold validates counts and gap fit arithmetically without allocating rects and bounds page-substitute rects', async () => {
  const savedW = globalThis.innerWidth, savedH = globalThis.innerHeight;
  globalThis.innerWidth = 100; globalThis.innerHeight = 300;
  try {
    expect(() => checkFold({ cols: 2, rows: 1, gap: 200 }, true)).toThrow(/gap is wider than the viewport/);
    expect(checkFold({ cols: 2, rows: 1, gap: 200 }, false)).toMatchObject({ cols: 2, rows: 1 });
    expect(() => checkFold({ cols: 2, rows: 1, gap: -5 }, false)).toThrow(/gap -5 is not a length/);
    expect(() => checkFold({ posture: 'sideways' }, false)).toThrow(/folded or continuous/);
    // Arithmetic-only mode (used upfront by preferWeb) validates 200x200 and gap fit without allocating 40,000 rects.
    const checked = checkFold({ cols: 200, rows: 200 }, true, { posture: 'continuous', cols: 1, rows: 1, rects: [] }, { w: 420, h: 900 }, false);
    expect(checked).toEqual({ posture: 'continuous', cols: 200, rows: 200, rects: [] });
    expect(() => checkFold({ cols: 200, rows: 200, gap: 3 }, true, { posture: 'continuous', cols: 1, rows: 1, rects: [] }, { w: 420, h: 900 }, false)).toThrow(/gap is wider than the viewport/);
    // Page-substitute rectangle construction is explicitly bounded (MAX_SEGMENT_RECTS = 256); axis counts are bounded at MAX_FOLD_AXIS (255).
    expect(evenSegments(420, 900, 16, 16, 0)).toHaveLength(MAX_SEGMENT_RECTS);
    expect(() => evenSegments(420, 900, 200, 200, 0)).toThrow(`segments 200x200: at most ${MAX_SEGMENT_RECTS} segments`);
    expect(() => checkFold({ cols: 200, rows: 200 }, true, null, { w: 420, h: 900 })).toThrow(`at most ${MAX_SEGMENT_RECTS} segments`);
    expect(() => checkFold({ cols: 200, rows: 200 }, false)).toThrow(`at most ${MAX_SEGMENT_RECTS} segments`);
    expect(() => checkFold({ cols: MAX_FOLD_AXIS + 1, rows: 1 }, true, { posture: 'continuous', cols: 1, rows: 1, rects: [] }, { w: 420, h: 900 }, false)).toThrow(`is at most ${MAX_FOLD_AXIS}`);
    expect(() => displayFeatures(420, 900, MAX_FOLD_AXIS + 1, 1, 0)).toThrow(`1..${MAX_FOLD_AXIS}`);
  } finally { globalThis.innerWidth = savedW; globalThis.innerHeight = savedH; }

  // preferWeb refuses `segments 200x200 bold-text true` with the bold-text refusal and zero CDP calls, and refuses huge counts upfront.
  for (const [facts, match] of [
    [{ segments: '200x200', 'bold-text': 'true' }, /bold-text: true is not a page fact/],
    [{ segments: '200x200', gap: '3', 'bold-text': 'true' }, /gap is wider than the viewport/],
    [{ segments: '100000x100000', 'bold-text': 'true' }, new RegExp(`is at most ${MAX_FOLD_AXIS}`)],
  ]) {
    const calls = [];
    const err = await preferWeb({
      ...preferGroups(facts), emulated: { ...LAUNCH_MEDIA },
      call: async (m, p) => calls.push([m, p]), evaluate: async () => ({ w: 420, h: 900 }), frame: async () => {}, ask: async () => ({}),
    }).then(() => null, e => e);
    expect(err?.message).toMatch(match);
    expect(calls).toEqual([]);
  }
});

test('preferPlaywright cross product leaves emulated media and page facts unchanged on refusal', async () => {
  const makePlaywrightFake = () => {
    const emulated = { 'prefers-color-scheme': 'light', 'prefers-reduced-motion': 'no-preference', 'prefers-contrast': 'no-preference' };
    let appliedMedia = { colorScheme: 'light', reducedMotion: 'no-preference', contrast: 'no-preference' };
    const style = { fontSize: '', props: {}, setProperty(k, v) { this.props[k] = v; } };
    const platform = { devicePixelRatio: 1, document: { documentElement: { style }, getElementById: () => null }, navigator: {}, getComputedStyle: () => ({ fontSize: '16px' }) };
    const pageFacts = pageReporter(true, platform);
    const modes = { density: 'cozy' };
    let failEmulate = false, failFrame = false, failAfterAsk = null, failAsk = null, askedOnce = false, emulateCalls = 0, lastRollback = null;
    const checkModes = (pins) => {
      for (const [a, v] of pins) if (a !== 'density' || !['cozy', 'compact', 'sparse'].includes(v)) return `\`${a}=${v}\` unknown`;
      return null;
    };
    const page = {
      async emulateMedia(options) {
        emulateCalls++;
        if (!askedOnce && failEmulate) { failEmulate = false; throw new Error('injected emulateMedia failure'); }
        appliedMedia = { ...options };
      },
      async evaluate(fn, arg) {
        if (fn === checkModeInPage) {
          const savedExact = globalThis.exact;
          globalThis.exact = { agentSettled() {}, modes: { check: checkModes } };
          try { return fn(arg); } finally { globalThis.exact = savedExact; }
        }
        if (askedOnce && failAfterAsk === 'readback') { failAfterAsk = null; throw new Error('injected readback failure'); }
        return {
          'prefers-reduced-motion': appliedMedia.reducedMotion, 'prefers-reduced-transparency': 'no-preference',
          'prefers-contrast': appliedMedia.contrast, 'prefers-color-scheme': appliedMedia.colorScheme,
        };
      },
    };
    const frame = async () => {
      if (askedOnce && failAfterAsk === 'frame') { failAfterAsk = null; throw new Error('injected post-ask frame failure'); }
      if (!askedOnce && failFrame) { failFrame = false; throw new Error('injected frame failure'); }
    };
    const ask = async (req) => {
      if (req.rollback === true) { lastRollback?.(); lastRollback = null; return { ok: true }; }
      askedOnce = true;
      if (failAsk) return { error: failAsk };
      const why = checkModes(Object.entries(req.mode ?? {}));
      if (why) return { error: `prefer mode: ${why}` };
      try { checkPage(req.page, platform); }
      catch (e) { return MalformedOperation.reply({ error: e.message, ...(e.malformed === true ? { malformed: true } : {}) }); }
      const beforePage = pageFacts.read(), beforeModes = { ...modes };
      lastRollback = () => { rollbackFakePage(pageFacts, beforePage, req.page); for (const a of Object.keys(req.mode ?? {})) modes[a] = beforeModes[a]; };
      pageFacts.prefer(req.page ?? {});
      for (const [a, v] of Object.entries(req.mode ?? {})) modes[a] = v;
      return { page: pageFacts.read(), ...(req.mode ? { mode: { ...modes } } : {}) };
    };
    const run = (groups, opts = {}) => {
      askedOnce = false; emulateCalls = 0; failEmulate = !!opts.failEmulate; failFrame = !!opts.failFrame; failAfterAsk = opts.afterAsk ?? null; failAsk = opts.failAsk ?? null;
      return preferPlaywright({ name: 'firefox', emulated, page, frame, ask, media: groups.media ?? {}, pageFacts: groups.page ?? {}, fold: groups.fold ?? {}, mode: groups.mode ?? {} });
    };
    const snapshot = async () => ({ reply: await run({}), emulated: { ...emulated }, appliedMedia: { ...appliedMedia }, page: pageFacts.read(), modes: { ...modes } });
    return { run, snapshot, getEmulateCalls: () => emulateCalls };
  };
  const rows = [
    { launch: { 'prefers-reduced-motion': 'reduce' }, pre: { 'prefers-reduced-motion': 'reduce' }, afterPre: { 'prefers-reduced-motion': 'no-preference' } },
    { launch: { 'prefers-color-scheme': 'dark' }, pre: { 'prefers-color-scheme': 'dark' }, afterPre: { 'prefers-color-scheme': 'light' } },
    { launch: { online: 'false' }, pre: { online: 'false' }, afterPre: { online: 'true' } },
    { launch: { 'root-font-size': '20' }, pre: { 'root-font-size': '24' }, afterPre: { 'root-font-size': '20' } },
    { launch: { presented: 'false' }, pre: { presented: 'false' }, afterPre: { presented: 'true' } },
    { launch: { 'gpu-tier': 'low' }, pre: { 'gpu-tier': 'mid' }, afterPre: { 'gpu-tier': 'low' } },
    { launch: { mode: 'density=compact' }, pre: { mode: 'density=sparse' }, afterPre: { mode: 'density=compact' } },
  ];
  const columns = [
    { name: 'safe-area', groups: { page: { 'safe-area': '10 0 10 0' } }, match: /choose Chromium/ },
    { name: 'unsupported media', groups: { media: { pointer: 'coarse' } }, match: /cannot emulate pointer coarse/ },
    { name: 'display-scale', groups: { page: { 'display-scale': 2 } }, match: /cannot set display-scale 2/ },
    { name: 'bold-text', groups: { page: { 'bold-text': true } }, match: /bold-text: true is not a page fact/ },
    { name: 'unknown mode', groups: { mode: { bogus: 'nope' } }, match: /prefer mode:/ },
  ];
  for (const start of ['launch', 'pre-preferred']) {
    for (const row of rows) {
      const rowGroups = preferGroups(start === 'launch' ? row.launch : row.afterPre);
      for (const col of columns) {
        const fake = makePlaywrightFake();
        if (start === 'pre-preferred') for (const r of rows) await fake.run(preferGroups(r.pre));
        const before = await fake.snapshot();
        const combined = { media: { ...rowGroups.media, ...col.groups.media }, page: { ...rowGroups.page, ...col.groups.page }, mode: { ...rowGroups.mode, ...col.groups.mode } };
        const error = await fake.run(combined).then(() => null, e => e);
        expect(error?.message).toMatch(col.match);
        if (['safe-area', 'unsupported media', 'display-scale', 'bold-text', 'unknown mode'].includes(col.name)) {
          expect(fake.getEmulateCalls(), `${start} / ${col.name} makes zero emulateMedia calls`).toBe(0);
        }
        expect(await fake.snapshot()).toEqual(before);
      }
      // Late ask refusal rolls back emulateMedia.
      {
        const fake = makePlaywrightFake();
        if (start === 'pre-preferred') for (const r of rows) await fake.run(preferGroups(r.pre));
        const before = await fake.snapshot();
        const error = await fake.run({ media: rowGroups.media, page: { ...rowGroups.page, online: false }, mode: rowGroups.mode }, { failAsk: 'late page refusal' }).then(() => null, e => e);
        expect(error?.message).toContain('late page refusal');
        expect(fake.getEmulateCalls()).toBe(2);
        expect(await fake.snapshot()).toEqual(before);
      }
      for (const flag of ['failEmulate', 'failFrame']) {
        const fake = makePlaywrightFake();
        if (start === 'pre-preferred') for (const r of rows) await fake.run(preferGroups(r.pre));
        const before = await fake.snapshot();
        const error = await fake.run(rowGroups, { [flag]: true }).then(() => null, e => e);
        expect(error?.message).toContain('injected');
        expect(await fake.snapshot()).toEqual(before);
      }
    }
  }
  const fake = makePlaywrightFake();
  const beforePost = await fake.snapshot();
  const error = await fake.run(preferGroups({ 'prefers-color-scheme': 'dark', online: 'false' }), { afterAsk: 'frame' }).then(() => null, e => e);
  expect(error?.message).toContain('injected post-ask frame failure');
  expect(error?.message).not.toContain('prefer applied');
  expect(await fake.snapshot()).toEqual(beforePost);

  // The Playwright carrier asks for no tags either; a rollback whose frame fails names that failure.
  const asked = [];
  const out = await preferPlaywright({
    name: 'firefox', emulated: { 'prefers-color-scheme': 'light' }, ask: async req => { asked.push(req.op); return { page: { online: false } }; }, frame: async () => {},
    page: { async emulateMedia() {}, async evaluate() { return { 'prefers-color-scheme': 'dark' }; } },
    media: { 'prefers-color-scheme': 'dark' }, pageFacts: { online: false }, mode: {},
  });
  expect(asked).toEqual(['prefer']);
  expect(Object.entries(out)).toEqual([['media', { 'prefers-color-scheme': 'dark' }], ['page', { online: false }]]);
  // Persistent page.emulateMedia failure does not invoke rollback or append a false rollback suffix.
  let persistCalls = 0;
  const persistErr = await preferPlaywright({
    name: 'firefox', emulated: { 'prefers-color-scheme': 'light' }, ask: async () => ({}), frame: async () => {},
    page: { async emulateMedia() { persistCalls++; throw new Error('emulate unsupported'); }, async evaluate() { return {}; } },
    media: { 'prefers-color-scheme': 'dark' }, pageFacts: {}, mode: {},
  }).then(() => null, e => e);
  expect([persistErr?.message, persistCalls]).toEqual(['emulate unsupported', 1]);
  const rbEmulated = { 'prefers-color-scheme': 'light' };
  let appliedScheme = 'light';
  const rbErr = await preferPlaywright({
    name: 'firefox', emulated: rbEmulated, ask: async () => ({}),
    page: { async emulateMedia(o) { appliedScheme = o.colorScheme; }, async evaluate() { return {}; } },
    frame: async () => { throw new Error('persistent frame failure'); },
    media: { 'prefers-color-scheme': 'dark' }, pageFacts: {}, mode: {},
  }).then(() => null, e => e);
  expect(rbErr?.message).toContain('persistent frame failure');
  expect(rbErr?.message).toContain('rollback failed: persistent frame failure');
  expect([appliedScheme, rbEmulated['prefers-color-scheme']]).toEqual(['light', 'light']);
});

test('prefer any-pointer and any-hover normalize, validate against primary, roll back, and refuse on Playwright', async () => {
  expect(preferGroups({ 'any-pointer': 'fine coarse', anyHover: 'hover' }).media).toEqual({ 'any-pointer': 'coarse fine', 'any-hover': 'hover' });
  expect(preferGroups({ anyPointer: 'none', 'any-hover': 'none' }).media).toEqual({ 'any-pointer': 'none', 'any-hover': 'none' });
  for (const bad of ['both', '', 'coarse coarse', 'none fine']) expect(() => preferGroups({ 'any-pointer': bad })).toThrow(MalformedOperation);
  expect(() => preferGroups({ 'any-hover': 'maybe' })).toThrow(MalformedOperation);

  // Environment substitute overrides matchMedia and joins with primary bits.
  const savedMM = globalThis.matchMedia;
  globalThis.matchMedia = q => ({ matches: q === '(any-pointer: coarse)', addEventListener() {}, removeEventListener() {} });
  try {
    expect(anyInputCode(0)).toBe(3 | 4); // fine primary + coarse matchMedia + hover
    preferAnyInput({ pointer: 2 }); expect(anyInputCode(0)).toBe(2 | 4); // substitute suppresses coarse matchMedia
    preferAnyInput({ pointer: 3, hover: 4 }); expect(anyInputCode(32 | 128)).toBe(3 | 4); // coarse primary + fine + hover substitute
    preferAnyInput({ hover: 0 }); expect(anyInputCode(32 | 128)).toBe(1); // coarse primary + no-hover substitute
    preferAnyInput(null); expect(globalThis.__exactAnyInput).toBeUndefined();
  } finally { globalThis.matchMedia = savedMM; delete globalThis.__exactAnyInput; }

  // preferWeb: carrier script, conflict refusal, primary reset, and rollback on ask error.
  const state = { touch: false, displayMode: null, anyInput: null }, scripts = new Map();
  let nextScript = 1, failAsk = null;
  const call = async (method, params = {}) => {
    if (method === 'Page.addScriptToEvaluateOnNewDocument') { const id = `s${nextScript++}`; scripts.set(id, params.source); return { identifier: id }; }
    if (method === 'Page.removeScriptToEvaluateOnNewDocument') scripts.delete(params.identifier);
    return {};
  };
  const carryAnyInput = anyInputCarrier(call, state, v => `globalThis.__exactAnyInput = ${JSON.stringify(v)};`);
  const saved = globalThis.matchMedia;
  globalThis.matchMedia = q => ({ matches: state.touch ? q === '(pointer: coarse)' || q === '(hover: none)' : q === '(pointer: fine)' || q === '(hover: hover)', addEventListener() {} });
  const evalFake = async expr => (0, eval)(expr);
  const askFake = async req => {
    if (failAsk) return { error: failAsk };
    const patch = checkAnyInput(req.media);
    if (patch) preferAnyInput(mergeAnyInput(globalThis.__exactAnyInput ?? null, patch));
    return { page: {}, fold: {} };
  };
  try {
    const r1 = await preferWeb({ media: { 'any-pointer': 'coarse fine' }, emulated: {}, state, carryAnyInput, call, evaluate: evalFake, frame: async () => {}, ask: askFake });
    expect([r1.media['any-pointer'], r1.media['any-hover'], scripts.size]).toEqual(['coarse fine', 'hover', 1]);

    // Conflict with primary pointer or hover refuses before any call or mutation.
    await expect(preferWeb({ media: { 'any-pointer': 'coarse' }, emulated: {}, state, carryAnyInput, call, evaluate: evalFake, frame: async () => {}, ask: askFake })).rejects.toThrow('primary pointer (fine)');
    await expect(preferWeb({ media: { 'any-hover': 'none' }, emulated: {}, state, carryAnyInput, call, evaluate: evalFake, frame: async () => {}, ask: askFake })).rejects.toThrow('primary input hovers');
    expect(globalThis.__exactAnyInput).toEqual({ pointer: 3 });

    // Late refusal rolls back touch emulation, carrier script, and live global.
    failAsk = 'injected late any-input refusal';
    await expect(preferWeb({ media: { pointer: 'coarse', hover: 'none', 'any-pointer': 'coarse fine', 'any-hover': 'hover' }, emulated: {}, state, carryAnyInput, call, evaluate: evalFake, frame: async () => {}, ask: askFake })).rejects.toThrow('injected late any-input refusal');
    failAsk = null;
    expect([state.touch, state.anyInput, globalThis.__exactAnyInput]).toEqual([false, { pointer: 3 }, { pointer: 3 }]);

    // Changing pointer without any-pointer clears the prior override.
    const r2 = await preferWeb({ media: { pointer: 'coarse', hover: 'none' }, emulated: {}, state, carryAnyInput, call, evaluate: evalFake, frame: async () => {}, ask: askFake });
    expect([r2.media['any-pointer'], r2.media['any-hover'], state.anyInput, scripts.size]).toEqual(['coarse', 'none', null, 0]);
  } finally { globalThis.matchMedia = saved; delete globalThis.__exactAnyInput; }

  // Playwright refuses any-pointer and any-hover beside pointer and hover.
  for (const media of [{ 'any-pointer': 'coarse fine' }, { 'any-hover': 'hover' }])
    await expect(preferPlaywright({ name: 'firefox', emulated: {}, page: {}, frame: async () => {}, ask: async () => ({}), media, pageFacts: {} })).rejects.toThrow('through Playwright');
});
