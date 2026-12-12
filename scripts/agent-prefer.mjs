// `prefer`, the ninth operation's facts (LLP 1039 D7; LLP 1061 D5; LLP
// 1069.000 D6; LLP 1069.007 D2; LLP 1078 D7): the device facts by their web
// names, grouped on the wire as `media`, `page` and `fold`; and the web
// carrier's own path for them — the browser's emulation through CDP where it
// has one, the glue's substitute where it does not. agent.mjs re-exports the
// tables.
import { checkAnyInput, checkDisplayMode, checkFold, checkPage, FOLD_EVENT, MAX_FOLD_AXIS, mergeAnyInput } from '../host/web/navigation/environment.js';
import { MalformedOperation } from './agent-keys.mjs';
/** A root font size as its help writes it (`53px`) or as a number; px is its only unit. */
const px = (name, value) => name === 'root-font-size' ? String(value).replace(/px$/, '') : value;

/** Every host's display preferences at launch under the agent (LLP 1069.007 D2). */
export const LAUNCH_MEDIA = { 'prefers-reduced-motion': 'no-preference', 'prefers-reduced-transparency': 'no-preference', 'prefers-color-scheme': 'light', 'prefers-contrast': 'no-preference', 'color-gamut': 'srgb', 'dynamic-range': 'standard' };
// `visibility-state hidden` and `frozen` substitute page facts and their defined transitions; neither suspends the drive (LLP 1012 §1).
export const PREFERENCES = { 'display-mode': ['standalone', 'browser', 'fullscreen', 'minimal-ui', 'window-controls-overlay', 'picture-in-picture', 'tabbed'], 'prefers-reduced-motion': ['reduce', 'no-preference'], 'prefers-reduced-transparency': ['reduce', 'no-preference'], 'prefers-contrast': ['more', 'less', 'custom', 'no-preference'], 'prefers-color-scheme': ['dark', 'light'], 'color-gamut': ['srgb', 'p3', 'rec2020'], 'dynamic-range': ['standard', 'high'], pointer: ['coarse', 'fine', 'none'], hover: ['none', 'hover'], 'any-pointer': ['none', 'coarse', 'fine', 'coarse fine'], 'any-hover': ['none', 'hover'] }; // `prefer`'s CSS media features and values (the display's two: LLP 1100 D9; primary input: LLP 1132 D10; all inputs: LLP 1069.000 D6)
export const PAGE_FACTS = { 'screen-reader': ['on', 'off', 'unknown'], frozen: ['true', 'false'], 'visibility-state': ['visible', 'hidden'], online: ['true', 'false'], 'can-share': ['true', 'false'], 'can-share-files': ['true', 'false'], 'can-share-pictures': ['true', 'false'], 'can-open-files': ['true', 'false'], 'iframe-partition': ['true', 'false'], 'has-focus': ['true', 'false'], 'keyboard-navigation': ['true', 'false'], 'bold-text': ['true', 'false'], 'safe-area': ['<top right bottom left in CSS px>'], 'root-font-size': ['<px>'], 'display-scale': ['<device pixels a px>'], 'gpu-tier': ['low', 'mid', 'high'], presented: ['true', 'false'], 'ask-siri': ['available', 'unavailable'] }; // `prefer`'s page group (LLP 1069.000 D2, D3, D6; LLP 1069.007 D2; `has-focus`: #114; `keyboard-navigation`: the Mac's setting, whether Tab reaches every control, LLP 1115.000 D7.2, refused by name on the other hosts; `bold-text`: Apple's Bold Text, which the kernel weights the system font by, LLP 1115.000 D12.3, refused by name elsewhere; `display-scale`: what a hairline is one device pixel of, LLP 1115.000 D10.3; `gpu-tier`: `exactViewport().gpuTier`, `high` from launch, and the rung a world's renderer is made at, LLP 1139.003 D2; `iframe-partition`: `exactPage().iframePartition`, LLP 1020.002 D1; `presented`: `exactPage().presented`, held at the value named, which moves no animation, LLP 1069.000 D6; `ask-siri`: whether UIKit adds Ask Siri to a context menu, set only on the iOS simulator, which never offers it, LLP 1094.000 D10, refused by name elsewhere)
export const FOLD_FACTS = { posture: ['folded', 'continuous'], segments: ['<cols>x<rows>'], gap: ['<points>'] }; // `prefer`'s fold group (LLP 1078 D7): a host without a fold splits its viewport evenly; one with a fold refuses
export const MIDI_FACTS = { 'midi.state': ['prompt', 'granted', 'denied', 'unavailable'], 'midi.inputs': ['<name,…>'], 'midi.outputs': ['<name,…>'] }; // `prefer`'s midi group (LLP 1125 §4): what a request finds under the agent — its state (granted unless named) and the ports, by name; a port named no longer is disconnected
export const MODE_FACT = { mode: ['<axis>=<value>'] }; // `prefer`'s mode group (LLP 1121 D5, D13): the app's own modes, `setMode` for each pin; `prefers-color-scheme` stays as it is

/** Parse a CLI `prefer` line into `{ [name]: value }`, honoring quoted strings such as `prefer safe-area "47 0 34 0"` (LLP 1156.008.000 D9.1). */
export function parsePreferArgs(line) {
  const tail = String(line).trim().replace(/^prefer(?:\s+|$)/, '');
  if (!tail) return {};
  if (/^extension\s+/.test(tail)) return { extension: tail.replace(/^extension\s+/, '') };
  const tokens = [];
  for (let i = 0; i < tail.length;) {
    while (i < tail.length && /\s/.test(tail[i])) i++;
    if (i >= tail.length) break;
    const ch = tail[i];
    if (ch === '"' || ch === "'") {
      let word = '';
      i++;
      while (i < tail.length && tail[i] !== ch) {
        if (tail[i] === '\\' && i + 1 < tail.length) word += tail[++i];
        else word += tail[i];
        i++;
      }
      if (tail[i] === ch) i++;
      tokens.push(word);
    } else {
      let start = i;
      while (i < tail.length && !/\s/.test(tail[i])) i++;
      tokens.push(tail.slice(start, i));
    }
  }
  return Object.fromEntries(tokens.flatMap((a, i) => (i % 2 ? [] : [[a, tokens[i + 1]]])));
}

/** The CLI's facts (`prefer <name> <value> …`) as the wire's three groups; an unknown fact or value is refused naming what is expected.
 * A fact answers to its near spellings (`color-scheme`, `colorScheme`, `reduced-motion` for the `prefers-` names): round 9, three builds. */
export function preferGroups(facts) {
  const media = {}, page = {}, fold = {}, mode = {}, midi = {}, extension = {};
  const all = { ...PREFERENCES, ...PAGE_FACTS, ...FOLD_FACTS, ...MODE_FACT, ...MIDI_FACTS };
  const expected = () => Object.entries(all).map(([n, v]) => `${n} ${v.join('|')}`).join(', ');
  const norm = n => String(n).toLowerCase().replace(/[^a-z]/g, '').replace(/^prefers?/, '');
  for (const [given, value] of Object.entries(facts ?? {})) {
    const name = Object.keys(all).find(k => k === given || norm(k) === norm(given)) ?? given;
    if (norm(name) === 'platform') throw new MalformedOperation('prefer platform: platform is launch-only (platform and shortcut notation are fixed at boot); set `prefer platform <name>` before a test\'s first step or at the top of a test file');
    // A module's permission (LLP 1133.002 §6): `permission.geolocation granted|denied|prompt`; one of a
    // family (`permission.health.steps`), or a fact of one whose answer the platform hides (`shared=false`,
    // `since=2026-10-01`, LLP 1133.026 D19 item 1).
    if (/^permission\.[\w-]+(\.[\w-]+)*$/.test(name) && (['granted', 'denied', 'prompt'].includes(String(value)) || /^(shared=(true|false)|since=\d{4}-\d{2}-\d{2})$/.test(String(value)))) { (extension.permission ??= {})[name.slice(11)] = String(value); continue; }
    // A native module's source (LLP 1124 D7): `extension geolocation.watchPosition={…}`, `{"error":"CODE"}` or `clear`;
    // an implementation's own source by its import path (`…#@exact/tracking-consent/apple`).
    if (name === 'extension') {
      const m = /^([\w-]+\.\w+(?:#@?[\w.-]+(?:\/[\w.-]+)*)?)=(.+)$/s.exec(String(value));
      if (!m) throw new MalformedOperation(`prefer extension ${value}: expected <extension>.<source>[#<import path>]=<JSON>|clear`);
      try { (extension.extension ??= {})[m[1]] = m[2] === 'clear' ? 'clear' : JSON.parse(m[2]); } catch (e) { throw new MalformedOperation(`prefer extension ${m[1]}: ${e.message}`); }
      if (m[2] !== 'clear' && extension.extension[m[1]] === 'clear') extension.literal = true;
      continue;
    }
    if (name === 'midi.state' && MIDI_FACTS['midi.state'].includes(value)) { midi.state = value; continue; }
    if (name === 'midi.inputs' || name === 'midi.outputs') { midi[name.slice(5)] = (Array.isArray(value) ? value : String(value).split(',')).map(n => String(n).trim()).filter(Boolean); continue; }
    if (name === 'any-pointer' && value !== undefined) {
      const words = String(value).trim().split(/\s+/).filter(Boolean);
      const normalized = words.length === 1 && ['none', 'coarse', 'fine'].includes(words[0]) ? words[0]
        : words.length === 2 && ((words[0] === 'coarse' && words[1] === 'fine') || (words[0] === 'fine' && words[1] === 'coarse')) ? 'coarse fine' : null;
      if (normalized) { media[name] = normalized; continue; }
    }
    if ((Object.hasOwn(PREFERENCES, name) ? PREFERENCES[name] : []).includes(value)) media[name] = value;
    else if (name === 'safe-area') {
      const edges = String(value).trim().split(/\s+/);
      if (edges.length !== 4 || edges.some(v => !/^\d+$/.test(v) || Number(v) > 10_000)) throw new MalformedOperation(`prefer safe-area: expected four integers from 0 to 10000 (top right bottom left in CSS px), got ${value}`);
      page[name] = edges.map(Number).join(' ');
    }
    else if ((Object.hasOwn(PAGE_FACTS, name) ? PAGE_FACTS[name] : []).includes(String(value))) page[name] = PAGE_FACTS[name][0] === 'true' ? String(value) === 'true' : String(value);
    else if ((name === 'root-font-size' || name === 'display-scale') && Number(px(name, value)) > 0 && Number(px(name, value)) <= 3.4028234663852886e38) page[name] = Number(px(name, value)); // a size the kernel stores, as an f32
    else if (name === 'posture' && FOLD_FACTS.posture.includes(value)) fold.posture = value;
    else if (name === 'segments' && /^\d+x\d+$/.test(String(value))) {
      const [c, r] = String(value).split('x').map(Number);
      if (![c, r].every(n => Number.isInteger(n) && n >= 1)) throw new MalformedOperation(`prefer: segments ${value}: each count is an integer at least 1`);
      fold.cols = c; fold.rows = r;
    }
    else if (name === 'gap' && Number(value) >= 0 && Number.isFinite(Number(value))) fold.gap = Number(value);
    else if (name === 'mode' && /^[\w.-]+=[\w.-]+([ ,]+[\w.-]+=[\w.-]+)*$/.test(String(value))) for (const pin of String(value).split(/[ ,]+/)) { const [axis, v] = pin.split('='); mode[axis] = v; }
    else {
      // A value written as the fact (`prefer dark`, `prefer theme dark`) names the facts that take it, when three or fewer do.
      const near = Object.hasOwn(all, name) ? [] : [given, value].flatMap(w => Object.keys(all).filter(k => all[k].includes(String(w))).map(k => `\`prefer ${k} ${w}\``));
      throw new MalformedOperation(`prefer: ${name}${value === undefined ? '' : ` ${value}`}: ${near.length && near.length <= 3 ? `did you mean ${near.join(' or ')}? ` : ''}expected ${expected()}`);
    }
  }
  if (fold.gap != null && fold.cols == null) throw new MalformedOperation('prefer: gap needs segments <cols>x<rows>');
  const domains = [
    Object.keys(midi).length && 'midi.*',
    (extension.extension || extension.permission) && 'permission.*/extension',
    [media, page, fold, mode].some(g => Object.keys(g).length) && 'media/page/fold/mode',
  ].filter(Boolean);
  if (domains.length > 1) {
    throw new MalformedOperation(`prefer: cannot combine ${domains.join(' with ')} in one command; send them as separate prefer commands`);
  }
  return { media, page, fold, mode, midi, extension };
}

/** Apply the preference once. If the package opened a document during its callback,
 * that document receives the driver's launch table before the next step. */
export async function preferExtension(session, request) {
  const web = session.carrier;
  if (!web.installSubstitutes) return session.op(request);
  const before = await web.evaluate(() => {
    // The navigate event fires during location.reload(), before the old document can reply.
    if (!Object.hasOwn(globalThis, '__exactPackageNavigation')) {
      globalThis.__exactPackageNavigation = null;
      globalThis.navigation?.addEventListener('navigate', event => {
        globalThis.__exactPackageNavigation = event.destination.sameDocument ? null : event;
      });
    }
    return performance.timeOrigin;
  });
  let interrupted;
  try { await session.op(request); }
  catch (error) {
    if (error.reply) throw error;
    interrupted = error;
  }
  session.preferenceDocument = await preferenceDocument(web, before, interrupted);
}

/** A package can navigate after its preference reply, while the driver settles the old document. */
export async function packageClock(session, spec) {
  try { return await session.clock(spec); }
  catch (error) {
    if (!session.preferenceDocument || !['settle', 'data'].includes(spec) || error.reply) throw error;
    session.preferenceDocument = await preferenceDocument(session.carrier, session.preferenceDocument, error);
    return session.clock(spec);
  }
}

async function preferenceDocument(web, before, interrupted) {
  const deadline = Date.now() + 10000;
  do {
    const page = await web.evaluate(() => {
      const event = globalThis.__exactPackageNavigation;
      return [performance.timeOrigin, !!globalThis.exact?.agentSettled, !!event && !event.defaultPrevented && !event.signal.aborted];
    }).catch(() => null);
    if (page) {
      const [origin, ready, leaving] = page;
      if (origin === before && !leaving) {
        if (interrupted) throw interrupted;
        return origin;
      }
      if (origin !== before && ready && !leaving) return origin;
    }
    await new Promise(done => setTimeout(done, 20));
  } while (Date.now() < deadline);
  throw interrupted ?? new Error('the document opened by the package did not boot');
}

/** The request a native host answers: `media` rides along when nothing else does (an empty request is refused there by name). */
export function preferOp(media, page, fold, mode = {}) {
  const groups = Object.keys(media).length || (!Object.keys(page).length && !Object.keys(fold).length && !Object.keys(mode).length) ? { media } : {};
  return { op: 'prefer', ...groups, ...(Object.keys(page).length ? { page } : {}), ...(Object.keys(fold).length ? { fold } : {}), ...(Object.keys(mode).length ? { mode } : {}) };
}

/** `prefer segments 2x1 gap 40` as CDP's display features: one vertical feature per column divider, one horizontal per row divider, each `gap` wide and centred where the even split puts it (the same split every host makes). */
export function displayFeatures(width, height, cols, rows, gap) {
  if (!(Number.isInteger(cols) && Number.isInteger(rows) && cols >= 1 && rows >= 1 && cols <= MAX_FOLD_AXIS && rows <= MAX_FOLD_AXIS)) {
    throw new Error(`prefer: segments ${cols}x${rows}: each count is an integer in 1..${MAX_FOLD_AXIS}`);
  }
  const features = [];
  const span = (total, n) => (total - (n - 1) * gap) / n;
  for (let i = 1; i < cols; i++) features.push({ orientation: 'vertical', offset: Math.round(i * span(width, cols) + (i - 1) * gap), maskLength: Math.round(gap) });
  for (let i = 1; i < rows; i++) features.push({ orientation: 'horizontal', offset: Math.round(i * span(height, rows) + (i - 1) * gap), maskLength: Math.round(gap) });
  return features;
}

/** Manage a per-document startup script for a web substitute fact (LLP 1039 D7, LLP 1069.000 D6), notifying `onMutate` only after a removal or install succeeds. */
function documentCarrier(call, state, field, source) {
  let script;
  return async (value, onMutate) => {
    if (script) {
      await call('Page.removeScriptToEvaluateOnNewDocument', { identifier: script });
      script = undefined;
      state[field] = null;
      onMutate?.();
    }
    if (value != null) {
      script = (await call('Page.addScriptToEvaluateOnNewDocument', { source: source(value) })).identifier;
      state[field] = typeof value === 'object' ? { ...value } : value;
      onMutate?.();
    } else {
      state[field] = null;
    }
  };
}
export const displayModeCarrier = (call, state, source) => documentCarrier(call, state, 'displayMode', source);
export const anyInputCarrier = (call, state, source) => documentCarrier(call, state, 'anyInput', source);

/** The web carrier's `prefer`. The browser's own emulation (LLP 1061 D5), which replaces its whole list: queries, CSS and the glue's listeners see it.
 * The page group is the glue's own value, told the runner as the page's observer tells it (LLP 1069.000 D6; LLP 1069.007 D5: not CDP).
 * The fold group (LLP 1078 D7): Chromium's own posture and display-feature overrides, so `navigator.devicePosture`, `window.viewport.segments`
 * and CSS's `env(viewport-segment-*)` all change — the parity oracle; a browser whose CDP lacks them gets the glue's substitute (the facts and
 * `layout.env`, not CSS). `emulated` is the carrier's media list, replaced in place. */
/** In the page, before the media changes: for each feature asked, every query of its values whose truth changes when
 * it becomes `value` (a range feature, color-gamut or dynamic-range, matches each value up to its own, in
 * PREFERENCES's order), a promise of its `change` event, bounded at 5 s (a value the browser can't emulate); all of
 * them under `token` in `globalThis.__exactMediaHeard`, which preferWeb awaits and drops. */
export function mediaHeard(features, preferences, token) {
  const ranges = new Set(['color-gamut', 'dynamic-range']);
  const waits = [];
  for (const [name, value] of Object.entries(features)) {
    const values = preferences[name] ?? [value], at = values.indexOf(value);
    for (const [i, v] of values.entries()) {
      const q = matchMedia(`(${name}: ${v})`), will = ranges.has(name) ? at >= 0 && i <= at : v === value;
      if (q.matches === will) continue;
      waits.push(new Promise(ok => { const done = () => { clearTimeout(t); q.removeEventListener('change', done); ok(); }, t = setTimeout(done, 5000); q.addEventListener('change', done); }));
    }
  }
  const heard = (globalThis.__exactMediaHeard ??= {});
  heard[token] = Promise.all(waits).then(() => true);
  return true;
}

/** Run the page's read-only mode check before a carrier changes browser emulation. */
export function checkModeInPage(mode) {
  const entries = Object.entries(mode), x = globalThis.exact;
  if (!entries.length || !x || x.trapped) return null;
  if (x.readOut) {
    if (!x.wasm?.exact_set_mode || !x.writeIn) return null;
    if (entries.some(p => p.some(v => /[,=]/.test(String(v))))) return { malformed: true, error: 'prefer mode: an axis or value holds no `,` or `=`' };
    const checked = JSON.parse(x.readOut(x.wasm.exact_set_mode(x.writeIn(`?${entries.map(([a, v]) => `${a}=${v}`).join(',')}`))));
    return checked?.error ? { error: `prefer mode: ${checked.error}` } : null;
  }
  if (typeof x.agentSettled !== 'function') return null;
  const why = x.modes ? x.modes.check(entries) : `${entries.map(([a, v]) => `\`${a}=${v}\``).join(' ')} names an axis or value the app's design lacks, or an axis twice`;
  return why ? { error: `prefer mode: ${why}` } : null;
}

export async function checkWebInputs(page, mode, evalMode, scale, display, anyMedia = null, primary = null) {
  let anyInputPatch = null;
  try {
    if (display != null) checkDisplayMode(display);
    if (anyMedia) anyInputPatch = checkAnyInput(anyMedia, primary);
    checkPage(page, { devicePixelRatio: scale });
  } catch (e) {
    throw e.malformed ? new MalformedOperation(e.message) : e;
  }
  const bad = Object.keys(mode).length ? await evalMode() : null;
  if (bad?.error) throw bad.malformed ? new MalformedOperation(bad.error) : new Error(bad.error);
  return anyInputPatch;
}

const DIRECT_MEDIA_QUERIES = Object.entries(PREFERENCES).filter(([name]) => name !== 'any-pointer' && name !== 'any-hover');

export async function finishWebPrefer(pageReply, frame, readMedia, extra = {}, tag = null) {
  if (pageReply) await frame();
  const reply = { media: await readMedia(), ...extra };
  return tag ? await tag(reply) : reply;
}

export async function preferWeb({ media, page = {}, fold = {}, mode = {}, emulated, state = {}, carryDisplayMode, carryAnyInput, call, evaluate, frame, ask, scale = 0, tag = null }) {
  // LLP 1115.000 D10.3: a browser's scale is fixed when it launches (`EXACT_SCALE=2 bun scripts/agent.mjs web …`: Chrome's own device scale factor). CDP's emulated one moves `devicePixelRatio` and the resolution queries but not the device pixel a border snaps to (Chrome 154: a 0.5px border stays 1px under it), so it is not offered as the scale.
  if (page['display-scale'] != null) { const now = await evaluate('devicePixelRatio'); if (Math.abs(now - page['display-scale']) > 0.01) throw new Error(`prefer: display-scale ${page['display-scale']}: a browser's scale is fixed when it launches, and this one's is ${now}; launch it at another with EXACT_SCALE=${page['display-scale']}`); }
  // Chrome's media emulation ignores `pointer` and `hover`; its touch emulation answers them, together: a touch screen is `coarse` with
  // `none`, the mouse it replaces `fine` with `hover` (Chrome 155), and nothing emulates `pointer: none`.
  // Chrome takes CDP's `display-mode` emulation and changes nothing, and has no `any-pointer`/`any-hover` emulation, so the glue substitutes them (LLP 1039 D7, LLP 1069.000 D6).
  const { pointer, hover, 'any-pointer': anyPointer, 'any-hover': anyHover, 'display-mode': display, ...rest } = media;
  const { 'safe-area': edges, ...otherPage } = page;
  const hasTouch = pointer != null || hover != null, hasRest = Object.keys(rest).length > 0;
  const hasFold = Object.keys(fold).length > 0, hasGrid = fold.cols != null || fold.rows != null || fold.gap != null;
  const hasSafeArea = edges !== undefined, hasDisplay = display != null, hasMode = Object.keys(mode).length > 0;
  const touch = pointer != null ? pointer === 'coarse' : hover === 'none';
  if (hasTouch && (pointer === 'none' || (pointer != null && hover != null && touch !== (hover === 'none'))))
    throw new Error(`Chrome prefer cannot emulate ${pointer != null ? `pointer ${pointer}` : ''}${pointer != null && hover != null ? ' with ' : ''}${hover != null ? `hover ${hover}` : ''}: its touch emulation pairs pointer coarse with hover none and pointer fine with hover hover`);
  const beforeAnyInput = state.anyInput ? { ...state.anyInput } : null;
  const effectiveTouch = hasTouch ? touch : (state.touch ?? false);
  const effectivePrimary = { pointer: effectiveTouch ? 'coarse' : 'fine', hover: effectiveTouch ? 'none' : 'hover' };
  const anyMedia = {};
  if (anyPointer !== undefined) anyMedia['any-pointer'] = anyPointer;
  else if (pointer != null && beforeAnyInput?.pointer != null) anyMedia['any-pointer'] = null;
  if (anyHover !== undefined) anyMedia['any-hover'] = anyHover;
  else if (hover != null && beforeAnyInput?.hover != null) anyMedia['any-hover'] = null;
  const hasAnyInput = Object.keys(anyMedia).length > 0;
  const beforeFold = { posture: 'continuous', cols: 1, rows: 1, gap: 0, ...state.fold };
  const v = hasFold ? await evaluate('({ w: innerWidth, h: innerHeight })') : null;
  let checkedFold = null;
  if (hasFold) {
    try { checkedFold = checkFold(fold, hasGrid, { posture: beforeFold.posture, cols: 1, rows: 1, rects: [] }, v, false); }
    catch (e) { throw e.malformed ? new MalformedOperation(e.message) : e; }
  }
  const cols = checkedFold?.cols ?? 1, rows = checkedFold?.rows ?? 1, gap = fold.gap != null ? Number(fold.gap) : 0;
  const anyInputPatch = await checkWebInputs(otherPage, mode, () => evaluate(`(${checkModeInPage})(${JSON.stringify(mode)})`), Number(otherPage['display-scale']) || 1, display, hasAnyInput ? anyMedia : null, effectivePrimary);
  const nextAnyInput = anyInputPatch ? mergeAnyInput(beforeAnyInput, anyInputPatch) : beforeAnyInput;
  const liveDisplay = hasDisplay ? await evaluate("({ has: '__exactDisplayMode' in globalThis, value: globalThis.__exactDisplayMode })") : null;
  const liveAnyInput = hasAnyInput ? await evaluate("({ has: '__exactAnyInput' in globalThis, value: globalThis.__exactAnyInput ? { ...globalThis.__exactAnyInput } : null })") : null;
  const before = { displayMode: state.displayMode ?? null, liveDisplay, anyInput: beforeAnyInput, liveAnyInput, safeArea: state.safeArea, touch: state.touch ?? false, emulated: { ...emulated }, mediaWait: Object.fromEntries(Object.keys(rest).filter(k => Object.hasOwn(emulated, k)).map(k => [k, emulated[k]])), fold: beforeFold };
  const next = { displayMode: hasDisplay ? display : before.displayMode, anyInput: nextAnyInput, safeArea: hasSafeArea ? edges : before.safeArea, touch: hasTouch ? touch : before.touch, emulated: { ...emulated, ...rest }, mediaWait: rest, fold: { posture: fold.posture ?? beforeFold.posture, cols: hasGrid ? cols : beforeFold.cols, rows: hasGrid ? rows : beforeFold.rows, gap: hasGrid ? gap : beforeFold.gap } };
  const setFold = patch => { state.fold = { ...beforeFold, ...state.fold, ...patch }; };
  const applied = { display: false, anyInput: false, liveAnyInput: false, safeArea: false, touch: false, rest: false, posture: false, metrics: false, features: false };
  let pageAsked = false;
  const apply = async (target, restoring = false) => {
    const errors = [];
    let foldRequest = hasFold ? {} : null; // the browser's own readings, re-read
    const run = async (fn, done, allowFallback = false) => {
      try {
        const r = await fn();
        done?.(r);
        return r;
      } catch (e) {
        // The glue's substitute: the facts and layout.env, not CSS's own resolution (forward only; restore errors are reported).
        if (!restoring && allowFallback && /wasn't found|not found|Invalid parameters|unknown|Only one display feature|reports \d+ segments/i.test(String(e?.message ?? e))) foldRequest = fold;
        else if (restoring) errors.push(e);
        else throw e;
      }
    };
    if (hasDisplay && carryDisplayMode && (!restoring || applied.display)) {
      await run(
        () => carryDisplayMode(target.displayMode, () => { if (!restoring) applied.display = true; }),
        () => { if (!restoring) applied.display = true; state.displayMode = target.displayMode; },
      );
    }
    if (hasDisplay && restoring && (applied.display || pageAsked) && typeof target.liveDisplay?.has === 'boolean') {
      const { has, value } = target.liveDisplay, lit = value === undefined ? 'undefined' : JSON.stringify(value);
      const changed = await run(() => evaluate(has ? `(!('__exactDisplayMode' in globalThis) || globalThis.__exactDisplayMode !== ${lit}) && (globalThis.__exactDisplayMode = ${lit}, globalThis.dispatchEvent?.(new Event('resize')), true)` : `('__exactDisplayMode' in globalThis) && (delete globalThis.__exactDisplayMode, globalThis.dispatchEvent?.(new Event('resize')), true)`));
      if (changed) await run(frame);
    }
    if (hasAnyInput && carryAnyInput && (!restoring || applied.anyInput)) {
      await run(
        () => carryAnyInput(target.anyInput, () => { if (!restoring) applied.anyInput = true; }),
        () => { if (!restoring) applied.anyInput = true; state.anyInput = target.anyInput ? { ...target.anyInput } : null; },
      );
    }
    if (hasAnyInput && hasTouch && !restoring && target.touch !== before.touch) {
      // Seed the secondary input substitute before touch emulation flips so the browser's single
      // media transition commits once with both the new primary and secondary readings.
      const lit = JSON.stringify(target.anyInput);
      await run(() => evaluate(target.anyInput != null
        ? `(globalThis.__exactAnyInput = ${lit}, true)`
        : `(delete globalThis.__exactAnyInput, true)`), () => { applied.liveAnyInput = true; });
    }
    if (hasAnyInput && restoring && (applied.anyInput || applied.liveAnyInput || pageAsked) && typeof target.liveAnyInput?.has === 'boolean') {
      const { has, value } = target.liveAnyInput, lit = JSON.stringify(value);
      const changed = await run(() => evaluate(has && value != null
        ? `(JSON.stringify(globalThis.__exactAnyInput ?? null) !== ${JSON.stringify(lit)}) && (globalThis.__exactAnyInput = ${lit}, globalThis.dispatchEvent?.(new Event('resize')), true)`
        : `('__exactAnyInput' in globalThis) && (delete globalThis.__exactAnyInput, globalThis.dispatchEvent?.(new Event('resize')), true)`));
      if (changed) await run(frame);
    }
    if (hasSafeArea && (!restoring || applied.safeArea)) {
      const insets = target.safeArea === undefined ? {} : Object.fromEntries(['top', 'right', 'bottom', 'left'].map((k, i) => [k, Number(target.safeArea.split(' ')[i])]));
      await run(() => call('Emulation.setSafeAreaInsetsOverride', { insets }).catch(e => { throw new Error(`prefer safe-area: this browser could not set the insets: ${e.message}`); }), () => { if (!restoring) applied.safeArea = true; state.safeArea = target.safeArea; });
      // CDP changes the CSS insets without a window resize to refresh the viewport facts.
      await run(() => evaluate("dispatchEvent(new Event('resize'))"));
      await run(frame);
    }
    if (hasTouch && (!restoring || applied.touch)) {
      await run(() => call('Emulation.setTouchEmulationEnabled', { enabled: target.touch, ...(target.touch ? { maxTouchPoints: 5 } : {}) }), () => { if (!restoring) applied.touch = true; state.touch = target.touch; });
      await run(frame);
    }
    if (hasRest && (!restoring || applied.rest)) {
      // Each query this flips, true to false too, is heard in the page (its `change`, which reaches the app's own
      // listeners first) before the next step reads the app: two frames alone, cut at 250 ms, could pass first on a
      // loaded machine (an authored test's launch `prefer`s read back as the machine's). `mediaHeard`, above.
      const wait = Object.keys(target.mediaWait).length > 0, token = wait ? `${Date.now()}-${Math.random()}` : null;
      let armed = false;
      if (wait) await run(() => evaluate(`(${mediaHeard})(${JSON.stringify(target.mediaWait)}, ${JSON.stringify(PREFERENCES)}, ${JSON.stringify(token)})`), () => { armed = true; });
      await run(() => call('Emulation.setEmulatedMedia', { features: Object.entries(target.emulated).map(([name, value]) => ({ name, value })) }), () => {
        if (!restoring) applied.rest = true;
        for (const k of Object.keys(emulated)) delete emulated[k];
        Object.assign(emulated, target.emulated);
      });
      // (A document the page moved to meanwhile has no wait: said, not passed over.)
      if (armed && await run(() => evaluate(`(async (t) => { const h = globalThis.__exactMediaHeard?.[t]; if (!h) return 'gone'; await h; delete globalThis.__exactMediaHeard[t]; return true; })(${JSON.stringify(token)})`)) === 'gone')
        await run(() => Promise.reject(new Error('prefer: the page changed documents while its media changed: prefer again')));
      await run(frame);
    }
    if (hasFold) {
      if (fold.posture && (!restoring || applied.posture)) await run(
        () => call(target.fold.posture === 'continuous' ? 'Emulation.clearDevicePostureOverride' : 'Emulation.setDevicePostureOverride', target.fold.posture === 'continuous' ? {} : { posture: { type: target.fold.posture } }),
        () => { if (!restoring) applied.posture = true; setFold({ posture: target.fold.posture }); },
        true,
      );
      if (hasGrid && (restoring ? applied.metrics || applied.features : foldRequest !== fold)) {
        // Chrome 154: a display feature takes effect only inside a device-metrics override (the carrier's own viewport, 1:1), carried on it when there is one divider; the list form joins it for a grid.
        const features = displayFeatures(v.w, v.h, target.fold.cols, target.fold.rows, target.fold.gap);
        let metricsOk = !restoring;
        if (!restoring || applied.metrics) await run(
          () => call('Emulation.setDeviceMetricsOverride', { width: v.w, height: v.h, deviceScaleFactor: scale ? 0 : 1, mobile: false, ...(features.length === 1 ? { displayFeature: features[0] } : {}) }),
          () => { if (!restoring) applied.metrics = true; metricsOk = true; setFold(features.length === 1 || (restoring && !applied.features) ? { cols: target.fold.cols, rows: target.fold.rows, gap: target.fold.gap } : { cols: 1, rows: 1, gap: 0 }); },
          true,
        );
        if (restoring ? applied.features : foldRequest !== fold) await run(
          () => call(features.length > 1 ? 'Emulation.setDisplayFeaturesOverride' : 'Emulation.clearDisplayFeaturesOverride', features.length > 1 ? { features } : {}),
          () => { if (!restoring) applied.features = true; else if (metricsOk && features.length > 1) setFold({ cols: target.fold.cols, rows: target.fold.rows, gap: target.fold.gap }); },
          true,
        );
        if (restoring || foldRequest !== fold) await run(frame);
        if (!restoring && foldRequest !== fold) await run(async () => {
          const reported = await evaluate(`(globalThis.viewport?.segments?.length ?? 1)`);
          if (reported !== target.fold.cols * target.fold.rows && target.fold.cols * target.fold.rows > 1) throw new Error(`the browser reports ${reported} segments for ${target.fold.cols}x${target.fold.rows}`);
          setFold({ cols: target.fold.cols, rows: target.fold.rows, gap: target.fold.gap });
        }, null, true);
      }
      const anyFoldApplied = applied.posture || applied.metrics || applied.features;
      if (restoring && anyFoldApplied) {
        if (!(hasGrid && (applied.metrics || applied.features))) await run(frame);
        await run(() => evaluate(`dispatchEvent(new Event(${JSON.stringify(FOLD_EVENT)}))`));
      }
      if (!restoring || anyFoldApplied) await run(frame);
    }
    if (errors.length) throw new Error([...new Set(errors.map(e => e?.message ?? String(e)))].join('; '), { cause: errors[0] });
    return foldRequest;
  };
  let pageReply = null, pageCommitted = false;
  try {
    const foldRequest = await apply(next);
    const askMedia = { ...(hasDisplay ? { 'display-mode': display } : {}), ...(hasAnyInput ? anyMedia : {}) };
    if (Object.keys(otherPage).length || foldRequest || hasMode || Object.keys(askMedia).length) {
      pageAsked = true;
      pageReply = await ask({ op: 'prefer', ...(Object.keys(otherPage).length ? { page: otherPage } : {}), ...(foldRequest ? { fold: foldRequest } : {}), ...(hasMode ? { mode } : {}), ...(Object.keys(askMedia).length ? { media: askMedia } : {}) });
    }
    if (pageReply?.error) throw new Error(pageReply.error);
    if (pageReply) pageCommitted = true;
    const extra = pageReply ? { page: pageReply.page, fold: pageReply.fold, ...(hasMode ? { mode: pageReply.mode } : {}) } : {};
    if (state.safeArea !== undefined) extra.page = { ...extra.page, 'safe-area': state.safeArea };
    const reply = await finishWebPrefer(pageReply, frame, () => evaluate(`(() => { const m = Object.fromEntries(${JSON.stringify(DIRECT_MEDIA_QUERIES)}.map(([name, values]) => [name, values.find(v => matchMedia('(' + name + ': ' + v + ')').matches) ?? values.at(-1)])); if (globalThis.__exactDisplayMode) m['display-mode'] = globalThis.__exactDisplayMode; const primaryPtr = m.pointer === 'none' ? 0 : m.pointer === 'coarse' ? 1 : 2, primaryHov = m.hover === 'none' ? 0 : 4, sub = globalThis.__exactAnyInput; const ptr = sub?.pointer != null ? (primaryPtr | sub.pointer) : (primaryPtr | (matchMedia('(any-pointer: coarse)').matches ? 1 : 0) | (matchMedia('(any-pointer: fine)').matches ? 2 : 0)); const hov = sub?.hover != null ? (primaryHov | sub.hover) : (primaryHov | (matchMedia('(any-hover: hover)').matches ? 4 : 0)); m['any-pointer'] = ['none', 'coarse', 'fine', 'coarse fine'][ptr & 3]; m['any-hover'] = hov & 4 ? 'hover' : 'none'; return m; })()`), extra, tag);
    if (hasAnyInput) state.anyInput = next.anyInput ? { ...next.anyInput } : null;
    return reply;
  } catch (error) {
    const rollbackErrors = [];
    if (pageCommitted) {
      try {
        const back = await ask({ op: 'prefer', rollback: true });
        if (back?.error) rollbackErrors.push(back.error);
      } catch (re) {
        rollbackErrors.push(re?.message ?? String(re));
      }
    }
    try { await apply(before, true); }
    catch (re) { rollbackErrors.push(re?.message ?? String(re)); }
    if (hasAnyInput && !carryAnyInput) state.anyInput = before.anyInput ? { ...before.anyInput } : null;
    if (rollbackErrors.length) {
      throw new Error(`${error.message} (rollback failed: ${[...new Set(rollbackErrors)].join('; ')})`, { cause: error });
    }
    throw error;
  }
}

export function faultRequest(op, args) {
  if (op === 'hold' || op === 'release') {
    // LLP 1103 D5a: the native runner keeps the source's results until `release source`.
    if (args[0] === 'source') {
      if (args.length !== 2 || !args[1] || /[\0\t\r\n]/.test(args[1])) throw new MalformedOperation(`${op} source <name>`);
      return { op: 'prefer', faults: { [`${op}Source`]: args[1] } };
    }
    if (args[0] !== 'fetch' || !args[1] || /[\t\r\n]/.test(args[1])) {
      throw new MalformedOperation(`${op} fetch <url-prefix> [method <METHOD>] or ${op} source <name>`);
    }
    if (args.length === 2) return { op: 'prefer', faults: { [op]: args[1] } };
    if (args.length === 4 && args[2] === 'method' && /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(args[3])) {
      return { op: 'prefer', faults: { [op]: args[1], method: args[3].toUpperCase() } };
    }
    throw new MalformedOperation(`${op} fetch <url-prefix> [method <METHOD>]`);
  }
  if (args[0] === 'source' && args[1]) {
    if (op === 'pass') {
      if (args.length > 2) throw new MalformedOperation('pass source <name> takes nothing after the source name');
      return { op: 'prefer', faults: { passSource: args[1] } };
    }
    if (args.length === 2) return { op: 'prefer', faults: { failSource: args[1] } };
    if (args.length === 3) return { op: 'prefer', faults: { failSource: args[1], message: args[2] } };
    if (args.length === 4 && args[2] === 'times') {
      const times = Number(args[3]);
      if (!Number.isInteger(times) || times < 1) throw new MalformedOperation('fail source <name> times <n>: n a positive integer');
      return { op: 'prefer', faults: { failSource: args[1], times } };
    }
    if (args.length === 5 && args[3] === 'times') {
      const times = Number(args[4]);
      if (!Number.isInteger(times) || times < 1) throw new MalformedOperation('fail source <name> "<message>" times <n>: n a positive integer');
      return { op: 'prefer', faults: { failSource: args[1], message: args[2], times } };
    }
    throw new MalformedOperation('fail source <name> ["<message>"] [times <n>]');
  }
  if (args[0] !== 'fetch' || !args[1]) throw new MalformedOperation(`${op} fetch <url-prefix>${op === 'fail' ? ' [times <n>]' : ''} or ${op} source <name>${op === 'fail' ? ' ["<message>"] [times <n>]' : ''}`);
  if (op === 'pass') { if (args.length > 2) throw new MalformedOperation('pass fetch <url-prefix> takes nothing after the prefix'); return { op: 'prefer', faults: { pass: args[1] } }; }
  if (args.length === 2) return { op: 'prefer', faults: { fail: args[1] } };
  const times = Number(args[3]);
  if (args[2] !== 'times' || args.length !== 4 || !Number.isInteger(times) || times < 1) throw new MalformedOperation('fail fetch <url-prefix> times <n>: n a positive integer');
  return { op: 'prefer', faults: { fail: args[1], times } };
}
