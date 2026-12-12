// `tap <target> drag …` (LLP 1080.000 §11), the driver's half: validation,
// the viewport, and the route to the touch runner (`host/apple/touches.mjs`)
// or to the carrier's own contact phases. `agent.mjs` calls it from `tap`.
import { MalformedOperation, pointerArguments, tapWords, inputJSON } from './agent-keys.mjs';
import { DRAG_BOUNDS, REACH_MS, reaches } from '../host/apple/touches.mjs';
import { layoutArgs, perfOp, layoutBox } from './agent-inspect.mjs';
import { cdpFailureContext, copyCdpFailureContext } from './agent-launch.mjs';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, resolve } from 'node:path';
import { FIELDS, FILE_INPUT } from '../host/web/drag-in.js';

/** Observed only while CDP holds a finger. Cancellation ends the DOM pointer
 * stream even though the driver still has to lift its injected touch. */
export function pageContact(phase, point) {
  const key = '__exactAgentContact', previous = globalThis[key];
  if (phase !== 'start') {
    previous?.stop();
    delete globalThis[key];
    return previous?.notes.size ? [...previous.notes].join('; ') : null;
  }
  previous?.stop();
  const notes = new Set();
  const nodes = new Map([...(globalThis.exact?.views ?? [])].map(([id, view]) => [view, id]));
  let pointer;
  const named = target => {
    for (let node = target; node; node = node.parentElement) {
      const id = nodes.get(node);
      if (id != null) return { element: node, name: `node #${id}` };
    }
    return { element: target, name: target?.localName ?? 'page' };
  };
  const name = target => named(target).name;
  const effectiveTouchAction = target => {
    const all = ['pan-left', 'pan-right', 'pan-up', 'pan-down', 'pinch-zoom', 'double-tap-zoom'];
    const expand = value => value.split(/\s+/).flatMap(word => ({
      auto: all, manipulation: all.slice(0, 5), none: [],
      'pan-x': all.slice(0, 2), 'pan-y': all.slice(2, 4),
    })[word] ?? [word]);
    let allowed = new Set(all), panning = true;
    for (let node = target; node; node = node.parentElement) {
      const style = getComputedStyle(node), own = new Set(expand(style.touchAction));
      allowed = new Set([...allowed].filter(action => (!panning && action.startsWith('pan-')) || own.has(action)));
      // Pointer Events §7.2: panning stops at the scroll container; zooming reads through to the document.
      if (node === document.scrollingElement || [style.overflowX, style.overflowY].some(value => /^(auto|scroll|hidden)$/.test(value))) panning = false;
    }
    if (allowed.size === all.length) return 'auto';
    if (allowed.size === all.length - 1 && !allowed.has('double-tap-zoom')) return 'manipulation';
    const result = [];
    for (const [axis, first, second] of [['pan-x', 'pan-left', 'pan-right'], ['pan-y', 'pan-up', 'pan-down']]) {
      if (allowed.has(first) && allowed.has(second)) { result.push(axis); allowed.delete(first); allowed.delete(second); }
    }
    return [...result, ...allowed].join(' ') || 'none';
  };
  const hit = document.elementFromPoint(point.x, point.y), target = named(hit);
  const start = { name: target.name, touchAction: target.element ? getComputedStyle(target.element).touchAction : 'auto', effective: effectiveTouchAction(hit) };
  const down = event => { if (event.isTrusted && event.pointerType === 'touch' && pointer == null) pointer = { id: event.pointerId, ...start }; };
  const cancel = event => {
    if (!event.isTrusted || event.pointerId !== pointer?.id) return;
    notes.add(`pointercancel at ${pointer.name} (touch-action ${pointer.touchAction}; effective ${pointer.effective} at contact start): the pointer stream ended; use touch-action="none" on a target that should own the finger, or drag … mouse`);
  };
  const scroll = event => { if (pointer != null) notes.add(`scrolled ${name(event.target)} during the contact`); };
  const listeners = [['pointerdown', down], ['pointercancel', cancel], ['scroll', scroll]];
  for (const [kind, fn] of listeners) window.addEventListener(kind, fn, true);
  globalThis[key] = { notes, stop() { for (const [kind, fn] of listeners) window.removeEventListener(kind, fn, true); } };
}

/** A drag's `during` op is a read or the clock, not a second finger (drums R8).
 * A filmed screenshot (`over … every`) loops on the clock, a comparison settles
 * first, and `perf … during` drives ops of its own. The test parser checks the
 * same set, less `perf`. */
export function duringAllowed(op) {
  const w = String(op).trim().split(/\s+/);
  return ['tree', 'layout', 'state', 'logs', 'screenshot', 'clock', 'perf'].includes(w[0]) && !(w[0] === 'screenshot' && ['over', 'compare'].includes(w[2])) && !(w[0] === 'perf' && (w.includes('during') || w.includes('live')));
}

/** Run one allowed `during` op on the session. The reply is the op's. */
export async function duringOp(s, op) {
  if (!duringAllowed(op)) throw new MalformedOperation(`tap … drag … during: ${JSON.stringify(op)} is not a read or the clock`);
  const args = String(op).trim().split(/\s+/), word = args[0];
  if (word === 'clock') return s.clock(args.slice(1).join(' ') || 'settle');
  if (word === 'logs') return s.logs();
  if (word === 'perf') return perfOp(s, args.slice(1), String(op));
  if (word === 'tree') return args[1] === '--ax' ? s.tree(args[2], { ax: true }) : s.tree(args[1], args[2] === 'under' ? args[3] : undefined);
  if (word === 'layout') return s.layout(...layoutArgs(args.slice(1)));
  // Mid-gesture, as it stands: no settle (LLP 1116.003 D8 settles a screenshot otherwise).
  if (word === 'screenshot') {
    if (args[2] === 'display' && args[3] !== 'save') return s.screenshot(args[1] ?? 'screenshot.png', true, 'display', true);
    return s.screenshot(args[1] ?? 'screenshot.png', args[3] === 'save' ? args[2] : args[2] === 'window', args[3], true);
  }
  return s.state(args[1], args[2] === 'under' ? args[3] : undefined, args[2] === 'pose', args[2] === 'busy', {
    ...(args.includes('from') ? { from: Number(args[args.indexOf('from') + 1]) } : {}),
    ...(args.includes('limit') ? { limit: Number(args[args.indexOf('limit') + 1]) } : {}),
    ...(args.includes('resources') ? { resources: true } : {}),
  });
}

/**
 * `tap <target> drag …` (LLP 1080.000 §11): one whole gesture from `from`
 * (an offset from the target's box, its middle by default), a finger or,
 * with `mouse`, the left button, `modifiers` held throughout: press `press`
 * ms, one straight drag by (dx, dy) over `over` ms, hold `hold` ms, lift;
 * `during` thunks run while the finger is down after the move, before the
 * hold (kanban F14: a screenshot during a drag shows it moved), when no
 * input is accepted (`s.held`). Both ends stay in the viewport unless `into: 'keyboard'`
 * extends the end to the screen above its bottom safe area. A real touch
 * under `--touch platform`; elsewhere the carrier's own contact phases,
 * refused where the carrier refuses them.
 */
// What the host journaled about a reorder during the drag (LLP 1102 §3.17): a lift refused while
// the last drop's session holds, or a touch the browser took, which a reply would otherwise read as
// a success. Advice only: a journal read that fails or is slow says nothing.
const quick = (p) => Promise.race([p.catch(() => null), new Promise((done) => setTimeout(() => done(null), 2000))]);
async function journalMark(s) { return (await quick(s.op({ op: 'logs', since: Number.MAX_SAFE_INTEGER })))?.next ?? null; }
async function reorderNotes(s, since) {
  if (since == null) return [];
  const j = await quick(s.op({ op: 'logs', since }));
  return (Array.isArray(j?.lines) ? j.lines : []).map((l) => (typeof l === 'string' ? l : JSON.stringify(l)).replace(/^t=\S+ /, '')).filter((l) => l.startsWith('reorder: '));
}
const noted = (r, notes) => (notes.length ? { ...r, note: [r.note, ...notes].filter(Boolean).join('; ') } : r);
/** A scroller's drag that moved nothing (euxy FRICTION 9: a sheet's scroller as tall as its form): what to look at. */
const still = (r, target) => (Array.isArray(r.scrolledBy) && r.scrolledBy.every((v) => v === 0)
  ? [`nothing scrolled: the scroller is at the end of its range, or its content fits it; if it should scroll, \`layout ${target}\` shows its height, and one as tall as its content is in a column that grows with it (\`min-height=0\` on that column, the compiler's \`lower-scroll-grows\`)`]
  : []);

function dragLeg(opts) {
  const { dx, dy, from, press = 0, over = 250, hold = 0 } = opts, drag = { press, over, hold };
  if (![...(opts.to === undefined ? [dx, dy] : []), press, over, hold].every(Number.isFinite) || [press, over, hold].some((v) => v < 0)) throw new MalformedOperation('drag: expected finite dx, dy and non-negative press, over and hold (ms)');
  if (from !== undefined && !(Array.isArray(from) && from.length === 2 && from.every(Number.isFinite))) throw new MalformedOperation('drag: from takes two finite numbers, an offset from the target\'s box');
  const moves = opts.to === undefined && (dx !== 0 || dy !== 0);
  if (moves && over <= 0) throw new MalformedOperation('drag: a drag that moves needs over > 0');
  for (const k of ['press', 'over', 'hold']) if (drag[k] > DRAG_BOUNDS[k]) throw new MalformedOperation(`drag: ${k} ${drag[k]} ms is past its bound, ${DRAG_BOUNDS[k]} ms`);

  if (opts.at !== undefined && !(Array.isArray(opts.at) && opts.at.length === 2 && opts.at.every(Number.isFinite))) throw new MalformedOperation('drag to: at takes two finite numbers, an offset from the target\'s box');
}

export const dragLegs = (opts) => [opts, ...(opts.path ?? [])].map(({ dx, dy, press = 0, over = 250, hold = 0, during = [] }) => ({ dx, dy, press, over, hold, during }));
// A still drag whose first leg runs `during` ops adds `REACH_MS` to that hold under `--touch platform`.
const stillReach = (legs, to) => (to === undefined && !legs.some(l => l.dx !== 0 || l.dy !== 0) && legs[0].during.length ? REACH_MS : 0);
export function dragArguments(opts) {
  if (opts.into !== undefined && opts.into !== 'keyboard') throw new MalformedOperation('drag: into takes keyboard');
  if (opts.beforeInput !== undefined && typeof opts.beforeInput !== 'function') throw new MalformedOperation('drag: beforeInput is a function');
  if (opts.path !== undefined && (!Array.isArray(opts.path) || !opts.path.length || opts.path.length > 7 || opts.to !== undefined)) throw new MalformedOperation('drag: path is one to seven further legs, each with dx, dy, over, hold and during; drag to takes no path');
  dragLeg(opts);
  for (const leg of opts.path ?? []) {
    if (!leg || typeof leg !== 'object' || Object.keys(leg).some(k => !['dx', 'dy', 'over', 'hold', 'during'].includes(k))) throw new MalformedOperation('drag: a further leg takes dx, dy, over, hold and during');
    dragLeg(leg);
  }
  const legs = dragLegs(opts);
  for (const leg of legs) if (!Array.isArray(leg.during) || leg.during.some(op => typeof op !== 'function')) throw new MalformedOperation('drag: during is an array of read functions');
  if (legs.reduce((sum, l) => sum + (l.dx || l.dy ? l.over : 0), 0) > DRAG_BOUNDS.over) throw new MalformedOperation(`drag: path travel lasts past ${DRAG_BOUNDS.over} ms`);
  const reach = stillReach(legs, opts.to);
  const total = legs.reduce((sum, l) => sum + l.press + l.hold + (l.dx || l.dy ? l.over : 0), 0) + reach;
  if (total > DRAG_BOUNDS.total) throw new MalformedOperation(`drag: the gesture lasts past ${DRAG_BOUNDS.total} ms${reach ? ` (${total} ms with ${reach} ms reach allowance for a still drag with during)` : ''}`);
}

/** The words of a drag's text: a quoted target or read, escapes included, is one word. */
export const dragWords = text => text.match(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^\s]+/g) ?? [];

/** The words of a drag in after its kind (`tap <target> drop …`), a quoted one whole and unquoted, in either quote:
 * `--text "Mount Fuji"`, `'/tmp/a b.txt'`. */
export const dragInWords = text => dragWords(text).map((w) => w.length < 2 || w[0] !== w.at(-1) || !`"'`.includes(w[0]) ? w
  : w[0] === '"' ? inputJSON(w) : w.slice(1, -1).replace(/\\'/g, "'"));

/** Parse the drag portion of one CLI operation; quoted reads belong to the preceding leg. */
export function parseDrag(s, text) {
  // A read is quoted either way: `during 'state liked'` as `during "state liked"`.
  const words = dragWords(text).map(w => w.length > 1 && w.startsWith("'") && w.endsWith("'") ? JSON.stringify(w.slice(1, -1).replace(/\\'/g, "'")) : w);
  const drag = words[0] === 'to' ? { to: words[1] } : { dx: Number(words[0]), dy: Number(words[1]) };
  let leg = drag;
  for (let i = 2; i < words.length;) {
    const key = words[i++];
    if (key === 'then') {
      leg = { dx: Number(words[i++]), dy: Number(words[i++]) };
      (drag.path ??= []).push(leg);
    } else if (['over', 'hold'].includes(key) || key === 'press' && leg === drag) leg[key] = Number(words[i++]);
    else if (key === 'from' && leg === drag || key === 'at' && drag.to !== undefined) drag[key] = [Number(words[i++]), Number(words[i++])];
    else if (key === 'mouse' && leg === drag) drag.mouse = true;
    else if (key === 'into') {
      if (drag.into !== undefined) throw new MalformedOperation('drag: into is given twice');
      drag.into = words[i++];
      if (drag.into !== 'keyboard') throw new MalformedOperation('drag: into takes keyboard');
    }
    else if (key === 'modifiers' && leg === drag) drag.modifiers = words[i++];
    else if (key === 'during') {
      const ops = [];
      while (words[i]?.startsWith('"')) {
        const op = inputJSON(words[i++]);
        if (!duringAllowed(op)) throw new MalformedOperation(`tap … drag … during: ${JSON.stringify(op)} is not a read or the clock`);
        ops.push(() => duringOp(s, op));
      }
      if (!ops.length) throw new MalformedOperation(`tap … drag … during: each read is quoted, as during "state liked" or during 'state liked'`);
      leg.during = ops;
    } else throw new MalformedOperation(`tap … drag: unknown option ${key}; from x y, press ms, over ms, hold ms, into keyboard, during "op", then dx dy`);
  }
  dragArguments(drag);
  return drag;
}

export async function dragTap({ s, carrier, node, target, host, timing, tapRefusal, scrolled }, opts) {
  dragArguments(opts);
  if (opts.into && (!['ios', 'host-ios'].includes(host) || carrier.touch !== 'platform' || !carrier.touches)) throw new Error('drag: into keyboard needs iOS --touch platform');
  // `drag to B [at x y]` (LLP 1094 D12): the delta from both boxes at the press, to B's middle or to (x, y) from its
  // top left; B unmounted or off screen is refused by name. An autoscrolling drag is `drag dx dy hold ms`.
  if (opts.to !== undefined) {
    opts = { ...opts, ...await toward(s, node, opts) };
    // A failure caused by the layout's delta is a refusal, not malformed input.
    try { dragArguments({ ...opts, to: undefined }); }
    catch (error) { throw new Error(error.message); }
  }
  const legs = dragLegs(opts);
  const { dx, dy, from, into, mouse = false, modifiers, press = 0, over = 250, hold = 0, during = [] } = opts, drag = { dx, dy, press, over, hold, during, ...(into ? { into } : {}) }, said = { dx, dy, press, over, hold, ...(mouse ? { mouse } : {}), ...(modifiers ? { modifiers } : {}), ...(opts.to !== undefined ? { to: opts.to } : {}), ...(opts.path ? { path: legs.slice(1).map(({ during: _, press: __, ...leg }) => leg) } : {}) };
  // `mouse` (files diary F10): the left button, where the carrier's contact
  // is otherwise a finger (web, Android, Linux and Windows); macOS's is the mouse.
  if (mouse && (carrier.touches || ['ios', 'host-ios'].includes(host))) throw new Error('drag: mouse is a desktop pointer\'s; an iOS contact is a finger');
  const moves = legs.some(l => l.dx !== 0 || l.dy !== 0);
  // The touch runner lifts at the end of its scripted hold, and its ops start after the press and the move: without a hold they would find the finger lifted.
  if (carrier.touches && legs.some(l => l.during.length && !(l.hold > 0))) throw new Error('drag: under --touch platform, during runs after the press and the move, inside the scripted hold: give hold <ms>, the time the ops run in');
  if (s.contact) throw new Error('a contact is already down; use `tap up` or `tap cancel` first');
  const layout = await s.layout(), b = await layoutBox(s, node.id, layout), vp = layout.viewport;
  const mark = await journalMark(s);
  if (!b) throw new Error(`view ${node.id} has no box on screen`);
  const start = from ? [b.x + from[0], b.y + from[1]] : [b.x + b.w / 2, b.y + b.h / 2], end = [start[0] + dx, start[1] + dy];
  const inside = ([x, y]) => x >= 0 && y >= 0 && x <= vp.w && y <= vp.h;
  // A swipe's flick (`swipeDrag`, LLP 1057.001 §8.3) is one real stroke from inside its target, never the scroll view's own
  const after = scrolled ? ' after the view scrolled in' : '';
  if (opts.flick && !(start[0] >= b.x && start[1] >= b.y && start[0] < b.x + b.w && start[1] < b.y + b.h)) throw new Error(`swipe: its start (${start}) is outside the target's ${b.w} × ${b.h} box at (${b.x}, ${b.y})${after}`);
  // Android's reader owns scrolling; Presenter.pointer_* cannot hold its scroll contact.
  // Use the reader's deterministic scroll samples, and report that delivery explicitly.
  let liftAt;
  if (host === 'android' && carrier.reader && (press || dx || dy || ['ScrollView', 'List'].includes(b.type)) && !mouse) {
    if (!inside(start)) throw new Error(`drag: start (${start}) leaves the viewport (${vp.w} × ${vp.h})`);
    const req = { op: 'tap', id: node.id, scrollDrag: [dx, dy], ms: dx || dy ? over : 0, from: start, ...(hold ? { hold } : {}) };
    const owner = await carrier.ask({ ...req, probe: true, ...(press ? { press } : {}) });
    if (owner.error) throw new Error(`drag: ${owner.error}`);
    liftAt = owner.liftAt;
    if (owner.scrollDrag !== 'presenter') {
      if (owner.scrollDrag !== 'reader') throw new Error('drag: Android reader did not identify the scroll owner');
      if (during.length || (press && !owner.reorderGrip) || opts.path || modifiers) throw new Error('drag: Android reader scroll samples do not hold a native touch; press, during, path and modifiers need native input');
      const r = await carrier.ask(press ? { ...req, press } : req);
      if (r.error || r.delivery === 'unsupported') throw new Error(`drag: ${r.error ?? r.reason ?? 'unsupported'}`);
      return noted(await s.landed({ ...r, target, ...(scrolled ? { scrolled } : {}), drag: said, carrier: host, mode: timing }), [...still(r, target), ...await reorderNotes(s, mark)]);
    }
  }
  if (into && !(await s.op({ op: 'state' })).keyboard?.visible) throw new Error('drag: into keyboard needs the software keyboard up at the press');
  const bounds = { viewport: [vp.w, vp.h], screen: layout.screen, safeArea: layout.safeArea };
  if (into && !inside(start)) throw new Error(`drag: start (${start}) leaves the viewport (${vp.w} × ${vp.h})`);
  const endpoint = (point) => reaches(bounds, point, into);
  if (opts.path) {
    let point = [...start];
    for (const leg of legs) {
      point = [point[0] + leg.dx, point[1] + leg.dy];
      if (!endpoint(point)) throw new Error(`drag: path waypoint (${point}) leaves ${into ? 'the screen above its bottom safe area' : `the viewport (${vp.w} × ${vp.h})`}`);
    }
  }

  if (into && !endpoint(end)) throw new Error(`drag: end (${end}) leaves the screen above its bottom safe area`);
  if (vp && !(inside(start) && endpoint(end))) {
    if (opts.flick) throw new Error(`swipe: the flick from (${start}) to (${end}) leaves the viewport (${vp.w} × ${vp.h})${after}; start it farther in with at, where the target leaves room for the stroke`);
    // A scroller dragged further than the viewport reaches scrolls the whole way (euxy FRICTION 14). On iOS it is the
    // scroll view's own drag, which a viewport does not bound, under real touches too: a held real stroke scrolls less
    // than its length (a 300-point one scrolled Reflow 214) and an unheld one flings, so real strokes would not scroll
    // what was asked.
    // Elsewhere a finger's strokes (`strokes`).
    if (!(inside(start) && ['ScrollView', 'List'].includes(b.type) && !during.length && opts.to === undefined)) throw new Error(`drag: from (${start}) to (${end}) leaves the viewport (${vp.w} × ${vp.h})`);
    if (!['ios', 'host-ios'].includes(host)) return strokes(s, target, opts, start, vp);
    const r = await carrier.ask({ op: 'tap', id: node.id, scrollDrag: [dx, dy], ms: over, ...(from ? { from: start } : {}) });
    if (r.error) throw new Error(r.error);
    // Landed as an input is (`s.landed`): what the scroll settled lands its `then`s before the reply, and a landing error is said.
    const real = carrier.touches ? ['past the screen a drag is the scroll view\'s own (recognized), not a real touch: one ends inside the screen'] : [];
    return noted(await s.landed({ ...r, target, ...(scrolled ? { scrolled } : {}), drag: said, carrier: host, mode: timing }), [...real, ...still(r, target), ...await reorderNotes(s, mark)]);
  }
  if (opts.beforeInput) await opts.beforeInput(legs);
  // Each op runs with input refused; the runner path bounds each one by the gesture.
  const held = (op) => {
    let active = true;
    const stop = () => { if (active) { active = false; if (s.held === target) s.held = null; } };
    return Object.assign(async () => { s.held = target; try { return await op(); } finally { stop(); } }, { stop });
  };
  if (carrier.touches) {
    let r;
    // A still drag's ops first wait up to `REACH_MS` for the touch to reach its view, inside the finger's time: the
    // runner holds that much longer, and the reply says the hold asked. The gesture also moves the agent's clock by its
    // press, travel and holds as the finger makes them, so the app's `every` and `after` run while it is down (euxy
    // FRICTION 10) and its own `performanceNow()` reads a hold's length (#1333), as `tap down`, `clock +<ms> real`,
    // `tap up` does; the finger is held only as long as asked (`heldTick`). Under platform timing the clock is the
    // wall's already.
    const reach = stillReach(legs);
    // The runner's offsets count the reach inside the first leg's hold; the clock counts only the time asked.
    const base = s.now, first = press + (dx || dy ? over : 0) + hold;
    const asked = (ms) => ms <= first + reach ? Math.min(ms, first) : ms - reach;
    // A `during` clock counts toward its leg's hold, and what it moves past that moves the rest of the gesture later,
    // as on the carriers' phases below: the steps never pass their target, so a clock already past one was moved so.
    let carry = 0;
    const tick = timing !== 'platform' ? (ms) => {
      carry = Math.max(carry, s.now - base - asked(ms));
      return heldTick(s, base + asked(ms) + carry, target);
    } : undefined;
    const path = opts.path?.map(l => ({ ...l, during: (l.during ?? []).map(held) }));
    try { r = await carrier.input(node.id, 'drag', { at: from ? start : undefined, drag: { ...drag, hold: hold + reach, during: during.map(held), ...(tick ? { tick } : {}), ...(path ? { path } : {}) } }); }
    catch (error) { throw await tapRefusal(s, target, error); }
    return noted(await s.landed({ ...r, ...(r.drag ? { drag: { ...r.drag, hold } } : {}), target, ...(scrolled ? { scrolled } : {}), carrier: host, mode: timing }), await reorderNotes(s, mark));
  }
  // The carrier's phases, each reply checked: an error or a refusal releases the contact and throws.
  let down, contact = null, done = [], up;
  // A phase's note (a refused write, said once a drive) is the drag's: its reply carries it (`noted`).
  const phaseNotes = [];
  const phase = async (name, opts) => {
    if (!contact || s.contact !== contact) throw new Error(`drag: ${name}: contact ended during drag`);
    const r = await s.pointer(name, opts);
    if (r.error || r.delivery === 'unsupported') throw new Error(`drag: ${name}: ${r.error ?? r.reason ?? 'unsupported'}`);
    if (r.landError) throw new Error(`drag: ${name} was delivered; landing what it started failed: ${r.landError}`);
    if (r.note) phaseNotes.push(r.note);
    if (name !== 'up' && name !== 'cancel' && s.contact !== contact) throw new Error(`drag: ${name}: contact ended during drag`);
    return r;
  };
  try {
    // The contact starts here, through the carrier, at the point `tap … down at` would use (review A1): `tap` refuses
    // `mouse` beside `down`, its click form. `mouse` holds the left button on the web, Linux and Windows; a macOS
    // contact already is the mouse.
    // `modifiers` are held from the press to the lift (#107: a Shift-drag extends a selection).
    // On iOS only a `pan` node's recognized contact drags (`pan`): a finger held elsewhere would move nothing.
    try { down = await carrier.input(node.id, 'down', { x: start[0], y: start[1], ...(mouse && !['macos', 'mac', 'host'].includes(host) ? { mouse } : {}), ...(modifiers ? { modifiers } : {}), ...(['ios', 'host-ios'].includes(host) ? { pan: true } : {}) }); }
    catch (error) { throw await tapRefusal(s, target, error); }
    if (down.error) throw new Error(`drag: down: ${(await tapRefusal(s, target, new Error(down.error))).message}`);
    if (down.delivery !== 'unsupported') {
      contact = down.contact === false ? null : { x: down.at[0], y: down.at[1] };
      s.contact = contact;
      if (Number.isFinite(down.clock)) s.now = down.clock;
    }
    if (down.delivery === 'unsupported' && ['ios', 'host-ios'].includes(host)) {
      // iOS holds no contact across requests: one request moves the scroller with the finger (LLP 1116.003).
      // Any other drag is refused, never answered `unsupported` as a success.
      if (during.length || opts.path) throw new Error(`drag: ${opts.path ? 'then' : 'during'} needs the finger held down, which only --touch platform does on iOS (LLP 1080.000 §11)`);
      const r = await carrier.ask({ op: 'tap', id: node.id, scrollDrag: [dx, dy], ms: over, ...(from ? { from: start } : {}) });
      if (r.error) throw new Error(r.error);
      return noted(await s.tagged({ ...r, target, ...(scrolled ? { scrolled } : {}), drag: said, carrier: host, mode: timing }), [...(moves ? still(r, target) : []), ...await reorderNotes(s, mark)]);
    }
    if (down.delivery === 'unsupported') {
      const { phase: _, ...refused } = down;
      return s.tagged({ ...refused, drag: said, reason: `${down.reason ?? 'no held contact'}; a real drag is --touch platform's (LLP 1080.000 §11)` });
    }
    // press and hold seek the virtual clock (platformer R7). `virtual` tells
    // web and macOS to skip the wall sleep; Linux already seeks and reports `clock`.
    const seek = timing !== 'platform' ? { virtual: true } : {};
    if (liftAt !== undefined) {
      const still = Math.min(press, liftAt), travel = liftAt - still;
      if (still) await phase('hold', { ms: still, ...seek });
      if (travel) {
        const leg = legs[0], part = travel / over;
        await phase('move', { dx: dx * part, dy: dy * part, ms: travel });
        leg.dx -= dx * part; leg.dy -= dy * part; leg.over -= travel;
      }
      const lifted = await carrier.ask({ op: 'tap', phase: 'reorderHold' });
      if (lifted.error) throw new Error(`drag: ${lifted.error}`);
      if (press > still) await phase('hold', { ms: press - still, ...seek });
    } else if (press) await phase('hold', { ms: press, ...seek });
    // Each leg (`then`) moves on from where the one before ended, runs its ops there, and holds.
    for (const leg of legs) {
      if (leg.dx || leg.dy) await phase('move', { dx: leg.dx, dy: leg.dy, ms: leg.over });
      // The ops run where the finger has moved to, each bounded by the gesture's own bound. A clock they move counts
      // toward the leg's hold under the agent's clock.
      const before = s.now;
      for (const op of leg.during) {
        let timer;
        const late = new Promise((_, no) => { timer = setTimeout(() => no(new Error(`drag: an op during it outlasted ${DRAG_BOUNDS.total} ms`)), DRAG_BOUNDS.total); });
        const run = held(op);
        const running = run();
        running.catch(() => {});
        try { done.push(await Promise.race([running, late])); } finally { clearTimeout(timer); run.stop(); }
      }
      const moved = timing !== 'platform' && s.now > before ? s.now - before : 0, hold = Math.max(0, leg.hold - moved);
      if (hold) await phase('hold', { ms: hold, ...seek });
    }
    up = await phase('up');
  } catch (error) {
    // Never leave the finger down: cancel, else lift (AppKit has no cancel). If neither is confirmed the contact stays recorded, and says so.
    // A `down` that threw may still have pressed: release at the carrier, whose own contact decides.
    if (!down && !s.contact) for (const name of ['cancel', 'up']) await carrier.input(null, name, {}).catch(() => null);
    for (const name of ['cancel', 'up']) {
      if (!contact || s.contact !== contact) break;
      const r = await s.pointer(name).catch(() => null);
      if (r && !r.error && r.delivery !== 'unsupported' && s.contact === contact) s.contact = null;
    }
    if (contact && s.contact === contact) error.message += '; the contact could not be released (tap cancel, or close the session)';
    throw error;
  }
  return noted(await s.tagged({ tapped: node.id, target, ...(scrolled ? { scrolled } : {}), at: down.at, drag: said, lifted: up.at, ...(done.length ? { during: done } : {}), delivery: down.delivery, carrier: host, mode: timing }), [...new Set(phaseNotes), ...await reorderNotes(s, mark)]);
}

/** A real drag's clock while its finger is held: `realTap` passes `until`, when the finger lifts less its
 *  `TICK_MARGIN`, and `down`, which reads the dispatch log. While the finger is down the clock moves with real time
 *  toward `to` in steps of at most `TICK_STEP` ms until `until`, then the rest at once; once it has lifted, or the
 *  runner has ended, nothing more. What the drag's `during` ops moved it already counts, so a hold is never counted
 *  twice. Input is refused meanwhile. */
export const heldTick = (s, to, target) => async (until, down) => {
  s.held = target;
  try {
    for (let left; s.now < to && (left = Math.floor(Math.min(to - s.now, until - Date.now(), TICK_STEP))) > 0;) {
      if (!await down()) return;
      await s.clock(`+${left} real`, 0, down);
    }
    if (s.now < to && await down()) await s.clock(`+${to - s.now}`, 0, down);
  } finally { s.held = null; }
};

/** The longest real-time clock step of a hold (`heldTick`) between two reads that the finger is still down. */
export const TICK_STEP = 100;

/** How much longer than its holds a played contact with steps inside stays down: `HELD_LEAD` to see the touch begin
 *  in the dispatch log and to end the clock's real run, `REACH_MS` for the longest wait for it to reach its view (the
 *  touch runner's timer is already running), `HELD_READ` for each read (a simulator's screenshot takes about 100 ms)
 *  and `HELD_STEP` for each hold and clock step, a request or two to the app and the dispatch log read between steps. */
export const HELD_LEAD = 250, HELD_READ = 150, HELD_STEP = 50;

/** How long a played contact's finger is held for its steps (`heldPhase`). */
const heldPress = (queue) => queue.reduce((t, q) => t + (q.hold ?? q.clock ?? 0) + (q.run && q.clock === undefined ? HELD_READ : HELD_STEP), HELD_LEAD + REACH_MS);

/**
 * `tap <target> down` … `tap up` under `--touch platform`: one real touch, so a native view's own recognizers (a
 * `UILongPressGestureRecognizer`) see it held. The runner holds no finger across requests (LLP 1080.000 P3), so the
 * contact is played whole at its lift: `down` books the point (`at`, else the target's middle, a viewport point kept
 * from then on), the holds, reads and `clock +<ms>` steps between are kept in order (`heldRead`, a hold through the
 * session's `pointer` too), `up` presses there, and `cancel` drops it with nothing pressed. Once the touch has reached
 * its view the steps run in order, a hold or a `clock +<ms>` moving the app's clock on real time (a module's
 * `context.after` and UIKit's recognizers keep their order, as on a device), and the finger lifts after them. Under
 * either timing the clock is then the agent's (LLP 1080.000 §12: any landed input takes it). A move is a drag's
 * (`tap <target> drag`).
 */
export async function heldDown(s, node, at) {
  const b = await layoutBox(s, node.id, await s.layout());
  if (!b) throw new Error(`view ${node.id} has no box on screen`);
  const point = at ? [at.x, at.y] : [b.x + b.w / 2, b.y + b.h / 2];
  s.contact = { x: point[0], y: point[1], whole: { id: node.id, hold: 0, queue: [] } };
  return { contact: node.id, phase: 'down', at: point, delivery: 'platform', note: 'under --touch platform a held contact is one real touch, played at tap up: the holds, reads and clock +<ms> steps before then run inside it, pressed, and answer at tap up' };
}

/** Keep a step, refused when the press it makes would pass the runner's bound. */
const keep = (whole, step) => {
  if (heldPress([...whole.queue, step]) > DRAG_BOUNDS.hold) throw new MalformedOperation(`a held real touch lasts at most ${DRAG_BOUNDS.hold} ms, the steps inside it and their allowance with it`);
  whole.queue.push(step);
  whole.hold += step.hold ?? step.clock ?? 0;
};

/** An op line written between `tap <target> down` and `tap up` of a played contact (`heldDown`): a `tap hold`, a read
 *  or a `clock +<ms>` is kept, in order, to run inside the touch at its lift, and its reply is given then, in the
 *  order written (`s.heldReads`). `run` performs the line as the drive would and answers `[op, reply]`; inside the
 *  touch a screenshot does not settle (`s.held`). A hold and a `clock +<ms>` count toward the press; input, and a
 *  `clock` that waits (`settle`, `data`) or seeks, is refused by name. False for a move, up or cancel, or with no
 *  played contact down. */
export function heldRead(s, line, run) {
  const whole = s.contact?.whole, text = line.trim(), w = text.split(/\s+/);
  if (!whole || (w[0] === 'tap' && ['move', 'up', 'cancel'].includes(w[1]))) return false;
  if (w[0] === 'tap' && w[1] === 'hold') {
    const [, { ms }] = tapWords(w.slice(1), true);
    pointerArguments('hold', { ms });
    keep(whole, { hold: ms, line: text });
    return true;
  }
  const clock = w[0] === 'clock' && /^\+\d+(\.\d+)?$/.test(w[1] ?? '') && (w.length === 2 || (w.length === 3 && w[2] === 'real'));
  if (!duringAllowed(text) || (w[0] === 'clock' && !clock)) throw new Error(`under --touch platform tap <target> down … tap up is one real touch, played at tap up, and only tap hold, reads and clock +<ms> run inside it (tree, layout, state, logs, screenshot, perf): tap up or tap cancel before \`${text}\``);
  keep(whole, { ...(clock ? { clock: Number(w[1].slice(1)) } : {}), line: text, run });
  return true;
}

export async function heldPhase(s, carrier, phase, opts) {
  const whole = s.contact.whole, at = [s.contact.x, s.contact.y];
  if (phase === 'move') throw new Error('tap move: under --touch platform a finger that moves is one real gesture, tap <target> drag <dx> <dy> [press <ms>] [over <ms>] [hold <ms>]; tap up or tap cancel ends this contact');
  if (phase === 'hold') {
    keep(whole, { hold: opts.ms });
    return { phase, at, delivery: 'platform', held: whole.hold };
  }
  s.contact = null;
  const reads = s.heldReads = [], queue = whole.queue;
  let held = 0;
  // `held`: how long the finger has been held by the steps so far, a hold's reply says.
  const holdReply = async (q, extra = {}) => { held += q.hold; if (q.line) reads.push(['tap', await s.tagged({ phase: 'hold', at, delivery: 'platform', held, ...extra })]); };
  if (phase === 'cancel') {
    // Nothing was pressed: each line still answers, in order, a read as it reads after the cancel.
    for (const q of queue) if (q.hold !== undefined) await holdReply(q, { note: 'nothing was pressed' }); else { held += q.clock ?? 0; reads.push(await q.run()); }
    return { phase, at, delivery: 'platform', note: `nothing was pressed${queue.some((q) => q.run) ? '; the steps written before it ran after it, unpressed' : ''}` };
  }
  // The point the contact went down at, still on its target: a target that moved since is refused, never followed.
  const b = await layoutBox(s, whole.id, await s.layout());
  if (!b || at[0] < b.x || at[1] < b.y || at[0] > b.x + b.w || at[1] > b.y + b.h) throw new Error(`tap up: view ${whole.id} moved off (${at}), where the contact went down, so nothing was pressed: tap it down again`);
  // A step that fails once the touch is delivered is the reply's landError, the receipt kept: a retry would press twice.
  let landError = null;
  const inside = queue.map((q) => async () => {
    s.held = `tap #${whole.id} down`;
    try {
      if (q.hold !== undefined) {
        const r = q.hold ? await s.clock(`+${q.hold} real`) : null;
        await holdReply(q);
        return r;
      }
      if (q.clock !== undefined) {
        held += q.clock;
        const r = await s.clock(`+${q.clock} real`);
        reads.push(['clock', r]);
        return r;
      }
      const out = await q.run();
      reads.push(out);
      return out[1];
    } catch (e) {
      landError ??= `the touch was delivered; ${q.line ? `\`${q.line}\`` : `moving the clock ${q.hold} ms`} while it was down failed: ${e.message ?? e}`;
      if (q.line) reads.push(['failed', { op: q.line, error: e.message ?? String(e) }]);
      return null;
    } finally { s.held = null; }
  });
  const readCount = queue.filter((q) => q.run && q.clock === undefined).length;
  const press = inside.length ? heldPress(queue) : 0;
  let r;
  try { r = await carrier.input(whole.id, 'drag', { at, drag: { dx: 0, dy: 0, press: 0, over: 0, hold: press, during: inside, ...(readCount ? { reach: true } : {}) } }); }
  catch (error) { error.message = error.message.replace(/lengthen hold$/, `the press was delivered; the reads inside it took longer than the ${HELD_READ} ms each it allows them: read less in one press`); throw error; }
  const { during, drag, ...reply } = r;
  return { ...reply, phase, at, hold: whole.hold, ...(landError ? { landError } : {}) };
}

/** The most strokes a drag past the viewport is split into, and how long each but the last rests before it lifts. */
export const STROKES = { most: 8, rest: 150 };

/** A scroller's drag past the viewport (`dragTap`) on a carrier other than iOS, as strokes that stay in it: each moves (dx, dy) scaled down to
 * end inside it (a point short of the edge), over the drag's `over` scaled alike. Each but the last rests
 * `STROKES.rest` ms before it lifts, so it lifts at rest and flings nothing; the last keeps the drag's own hold. Past
 * `STROKES.most` it is refused before any input. A stroke that fails, lands with an error or is not delivered stops
 * it, saying which; the reply is the last stroke's, with the whole drag, the strokes, every stroke's note, and the
 * scrolling summed. */
async function strokes(s, target, opts, [x, y], vp) {
  const { dx, dy, over = 250 } = opts;
  const room = Math.min(dx > 0 ? (vp.w - 1 - x) / dx : dx < 0 ? (x - 1) / -dx : 1, dy > 0 ? (vp.h - 1 - y) / dy : dy < 0 ? (y - 1) / -dy : 1);
  if (!(room > 0)) throw new Error(`drag: from (${x},${y}) there is no room to drag toward (${dx}, ${dy}) inside the viewport (${vp.w} × ${vp.h})`);
  const count = Math.ceil(1 / room - 1e-9);
  if (count > STROKES.most) throw new Error(`drag: (${dx}, ${dy}) from (${x},${y}) is ${count} strokes inside the viewport (${vp.w} × ${vp.h}), past ${STROKES.most}: drag in parts, or from nearer its middle`);
  const parts = [], notes = [], scrolled = [0, 0];
  for (let i = 0; i < count; i++) {
    const part = Math.min(room, 1 - room * i), last = i === count - 1;
    const r = await s.tap(target, { drag: { ...opts, dx: dx * part, dy: dy * part, over: Math.max(1, over * part), press: i ? 0 : opts.press, hold: last ? opts.hold : STROKES.rest } });
    const failed = r?.error ?? r?.landError ?? (r?.delivery === 'unsupported' ? r.reason ?? 'not delivered' : null);
    if (failed) throw Object.assign(new Error(`drag: stroke ${i + 1} of ${count}: ${failed}`), { reply: r });
    if (r.note) notes.push(r.note);
    if (Array.isArray(r.scrolledBy)) { scrolled[0] += r.scrolledBy[0]; scrolled[1] += r.scrolledBy[1]; }
    parts.push(r);
  }
  const r = parts.at(-1);
  return { ...r, drag: { ...r.drag, dx, dy }, strokes: count, ...(r.scrolledBy ? { scrolledBy: scrolled } : {}), ...(notes.length ? { note: [...new Set(notes)].join('; ') } : {}) };
}

/** `drag to`'s delta: from the start (`from`, else the middle) to B's middle, or `at` from B's top left. */
async function toward(s, node, { to, at, from }) {
  const end = await s.find(to, false);
  if (!end) throw new Error(`drag to: ${to} is not mounted`);
  const layout = await s.layout(), a = await layoutBox(s, node.id, layout), b = await layoutBox(s, end.id, layout), vp = layout.viewport;
  if (!a) throw new Error(`view ${node.id} has no box on screen`);
  if (!b || (vp && (b.x + b.w <= 0 || b.y + b.h <= 0 || b.x >= vp.w || b.y >= vp.h))) throw new Error(`drag to: ${to} is off screen; drag dx dy hold ms scrolls a list or a board toward it`);
  const start = from ? [a.x + from[0], a.y + from[1]] : [a.x + a.w / 2, a.y + a.h / 2];
  const point = at ? [b.x + at[0], b.y + at[1]] : [b.x + b.w / 2, b.y + b.h / 2];
  return { dx: point[0] - start[0], dy: point[1] - start[1] };
}

/** A held state (LLP 1122 D8, LLP 1121 stage 8 E): `holdState` on the node,
 * which the host holds as the real one (no input event), or null to let it
 * go; its reply as a tap's. */
export async function holdTap({ s, node, target, host, timing, tapRefusal, scrolled }, holdState) {
  const r = await s.op({ op: 'tap', id: node.id, holdState });
  if (r.error) throw await tapRefusal(s, target, new Error(r.error));
  return s.landed({ ...r, tapped: node.id, target, ...(scrolled ? { scrolled } : {}), delivery: r.delivery ?? 'recognized', carrier: host, mode: r.mode ?? timing });
}

// A folder's files as the browser is handed them (a picker's answer, a paste): each path under it and its bytes.
export const folderTree = (dir, prefix = '') => readdirSync(dir, { withFileTypes: true }).flatMap((e) => e.isDirectory() ? folderTree(resolve(dir, e.name), `${prefix}${e.name}/`) : e.isFile() ? [{ path: `${prefix}${e.name}`, bytes: readFileSync(resolve(dir, e.name)).toString('base64') }] : []);
/** The driver's pasted paths: a file's bytes, a folder's tree. */
export const driverFiles = (paths) => paths.map((p) => statSync(p).isDirectory() ? { name: basename(p), files: folderTree(p) } : { name: basename(p), bytes: readFileSync(p).toString('base64') });

let dropReleaseSeq = 0;

const isDropOutcomeTimeout = (error) =>
  cdpFailureContext(error)?.category === 'timeout'
  || error?.name === 'TimeoutError'
  || /\b(did not answer within|timed? ?out)\b/i.test(String(error?.message ?? ''));

const PAGE_CONTEXT_GONE_RE = /^(?:Execution context was destroyed\.?|Cannot find (?:default execution context|context with specified id)|Inspected target navigated or closed|Target(?: page, context or browser)? (?:has been )?closed\.?|Session closed\.?|Detached from target\.?)(?: \(Runtime\.evaluate\))?$/i;

const isPageContextGone = (error) => {
  if (!error || error[Symbol.for('exact.pageException')]) return false;
  const ctx = cdpFailureContext(error);
  if (!ctx || (ctx.category !== 'protocol' && ctx.category !== 'closed')) return false;
  return PAGE_CONTEXT_GONE_RE.test(String(error.message ?? '').trim());
};

// A drag reaches what the page hit-tests at the point: nothing outside the viewport, and whatever covers the named node
// there or stands where it was, which the test did not aim at, as iOS refuses (LLP 1094.002 D6). The page script reads
// the hit as `at`; a page with no node map (a test's fake) checks only the hit.
const MISSED = {
  unreachable: 'its point is outside the viewport, where no drag reaches; scroll it into view first',
  covered: 'something else covers its middle, and a drag there reaches what is over it',
  gone: 'the page changed as the held drag left it',
  navigated: 'the page navigated before drop',
};
const aimed = (id) => `(!at ? 'unreachable' : ((m) => { if (!m) return 'ok'; const v = m.get(${id}); return v && v.isConnected !== false && (v === at || v.contains?.(at)) ? 'ok' : 'covered'; })(globalThis.exact?.views))`;

/** `tap <target> drop|dragenter [<path…>] [--text "…"] [--url "…"]` and `tap <target> dragleave` on Chrome; returns
 * the drag it leaves held. */
export async function fileDrag({ kind, opts, id, x, y, dragged, call, evaluate }) {
  const where = opts?.at != null ? 'that point' : 'its middle';
  const missed = (key) => (key === 'covered' ? `something else covers ${where}, and a drag there reaches what is over it` : MISSED[key]);
  // A drag from outside the page as Chrome takes one (`Input.dispatchDragEvent`, the paths themselves, so its
  // DataTransfer is the browser's own, folders included, with the text as `text/plain` and the link as
  // `text/uri-list`): it comes over the point, then drops there, or is cancelled. A drop no element takes is
  // refused before Chrome would open the files or follow the link itself.
  // The drag goes out of the page, then is cancelled, as Chrome sends the page no dragleave for a bare cancel. Each step
  // runs whatever came of the one before, and the page's hover ends whatever Chrome kept, so nothing hovers once the
  // drag is let go; the caller holds none after a failure too (`error.dragged`), which reports the first error.
  const away = async (data, token = null) => {
    const guard = token ? `globalThis[Symbol.for("exact.dropDocId")] === ${JSON.stringify(token)} && ` : '';
    let failure = null;
    const sameDoc = async () => {
      let same = false;
      await evaluate(`globalThis[Symbol.for("exact.dropDocId")] === ${JSON.stringify(token)}`)
        .then((v) => { same = v === true; }, (e) => { if (!isPageContextGone(e)) failure ??= e; });
      return same;
    };
    if (token) {
      let same = false;
      await evaluate(`globalThis[Symbol.for("exact.dropDocId")] === ${JSON.stringify(token)} ? (globalThis.exact?.documents?.holds?.(false), true) : false`)
        .then((v) => { same = v === true; }, (e) => {
          if (isPageContextGone(e)) return;
          failure ??= e;
          if (!cdpFailureContext(e)) same = true;
        });
      if (!same) {
        if (failure) throw Object.assign(failure, { dragged: null });
        return false;
      }
    } else {
      await evaluate('globalThis.exact?.documents?.holds?.(false)').catch((e) => { failure ??= e; });
    }
    await call('Input.dispatchDragEvent', { type: 'dragOver', x: -1, y: -1, data }).catch((e) => { failure ??= e; });
    if (token && !await sameDoc()) {
      if (failure) throw Object.assign(failure, { dragged: null });
      return false;
    }
    await call('Input.dispatchDragEvent', { type: 'dragCancel', x: -1, y: -1, data }).catch((e) => { failure ??= e; });
    await evaluate(`${guard}globalThis.exact?.documents?.endHover?.()`).catch((e) => { failure ??= e; });
    if (failure) throw Object.assign(failure, { dragged: null });
    return true;
  };
  // Whether the drag left the page (`away`): false when the page was another by then, which owes no leave and confirms none
  const GONE = 'the page was another before the drag could leave it';
  // A drop no node took, with no drag held after it. A refusal counts as the page's only once the drag has left it: a
  // failed cleanup may leave the page owing a `dragleave`, so it is no refusal a step can expect (LLP 1094.002 D6)
  const untaken = (why, refused, cleanup) => Object.assign(
    new Error(`view ${id} took no drop: ${why}${cleanup ? `; taking the drag away failed: ${cleanup.message ?? cleanup}` : ''}`),
    { dragged: null, refused: refused && !cleanup });
  if (kind === 'dragleave') {
    if (!dragged) throw new Error('no drag is held over the page');
    await away(dragged.data);
    dragged = null;
  } else {
    const { text, url } = opts, files = opts[kind];
    // A browser's drag stores one value per type, so two custom items of one type cannot both arrive (LLP 1094.002 D1, D6)
    const custom = opts.items ?? [];
    const repeated = custom.find((item, i) => custom.findIndex((other) => other.type === item.type) !== i);
    if (repeated) throw Object.assign(new Error(`${kind}: two items of type ${repeated.type}: a browser's drag carries one value per type, so on the web each item needs its own type; test repeated types on ios or macos`), { malformed: true, dragged });
    const items = [...(text !== undefined ? [{ mimeType: 'text/plain', data: text }] : []), ...(url !== undefined ? [{ mimeType: 'text/uri-list', data: url }] : []),
      ...custom.map((item) => ({ mimeType: item.type, data: item.data }))];
    const data = { items, files, dragOperationsMask: 1 };
    // The probe distinguishes real directories from regular files (keeping regular file MIME unknown so Chrome's
    // own OS MIME table decides during native dispatch rather than a static table mismatch); an actually editable
    // field keeps plain text when no files are carried (excluding `contenteditable="false"` islands).
    // A released path that names nothing is the test's mistake, which no target refused: refused before anything is
    // probed or the held drag ends; a `dragenter` may name a file only by its name (LLP 1094.002 D6)
    const probeMeta = files.map((f) => {
      const name = basename(f);
      let isDirectory = false, missing = false;
      try { isDirectory = statSync(f).isDirectory(); } catch { missing = true; }
      if (missing && kind === 'drop') throw Object.assign(new Error(`view ${id} took no drop: ${f} names no file or folder`), { dragged });
      return { name, isDirectory, mime: '', unknown: !isDirectory };
    });
    const probeFiles = probeMeta
      .map((m) => `dt.items.add(new File([], ${JSON.stringify(m.name)}, { type: '' }));`)
      .join(' ');
    // The probe's hover shows the page each custom type with no value, as a drag from outside does until it drops (LLP
    // 1094.002 D1): the values reach the page only in Chrome's own drop
    const probe = `const dt = new DataTransfer(); dt.effectAllowed = 'copy'; ${probeFiles} ${items.map((i) => `dt.setData(${JSON.stringify(i.mimeType)}, ${JSON.stringify(custom.some((c) => c.type === i.mimeType) ? '' : i.data)});`).join(' ')}`;
    const textControl = ':is(input:is(:not([type]),[type=text i],[type=search i],[type=url i],[type=tel i],[type=email i],[type=password i],[type=number i]),textarea):not(:disabled,[readonly])';
    const releaseToken = kind === 'drop' ? `${Date.now()}-${++dropReleaseSeq}` : null;
    // The same paths, text and link move the held drag; another payload ends it first, its nodes hearing `dragleave`
    // (LLP 1094.000 D18), before the target judges the new one, as what those leaves did counts. The probe then runs
    // only in the document that heard them, which the release's token marks
    const holdToken = releaseToken ?? `hold-${Date.now()}-${++dropReleaseSeq}`, docToken = JSON.stringify(holdToken);
    let inherited = false, priorFaulted = false;
    if (dragged && JSON.stringify([dragged.data.items, dragged.data.files]) !== JSON.stringify([items, files])) {
      await evaluate(`globalThis[Symbol.for("exact.dropDocId")] = ${docToken}; ${kind === 'drop' ? 'globalThis[Symbol.for("exact.lastDropOutcome")] = { faulted: false };' : ''}`).catch((e) => { throw Object.assign(e, { dragged: null }); });
      await away(dragged.data, holdToken);
      if (kind === 'drop') priorFaulted = await evaluate('(() => { const k = Symbol.for("exact.lastDropOutcome"); const f = Boolean(globalThis[k]?.faulted); globalThis[k] = null; return f; })()').catch(() => false);
      dragged = null;
      inherited = true;
    }
    // An evaluation that fails says what is held now: nothing once the held drag of another offer has left
    const held = (e) => { throw 'dragged' in e ? e : Object.assign(e, { dragged }); };
    const sameDocument = inherited ? `if (globalThis[Symbol.for("exact.dropDocId")] !== ${docToken}) return 'gone';` : '';
    // The verdict at the point: a target that refuses the drag is forbidden, and nothing that takes it there is cancel (LLP 1094.002 D3)
    const verdict = kind === 'drop' ? await evaluate(`(() => { ${sameDocument} ${probe} const over = new DragEvent('dragover', { clientX: ${x}, clientY: ${y}, bubbles: true, cancelable: true, dataTransfer: dt }); over.exactProbe = true; over.exactProbeFiles = ${JSON.stringify(probeMeta)}; const at = document.elementFromPoint(${x}, ${y}), aim = ${aimed(id)}; if (aim !== 'ok') { globalThis[Symbol.for("exact.dropDocId")] = ${JSON.stringify(releaseToken)}; return aim; } at.dispatchEvent(over); const field = over.exactProbeField ?? (() => { let cur = at; while (cur && cur.namespaceURI && cur.namespaceURI !== 'http://www.w3.org/1999/xhtml') cur = cur.parentElement; if (!cur) return false; if (cur.closest?.(${JSON.stringify(textControl)})) return true; if (typeof cur.isContentEditable === 'boolean') return cur.isContentEditable; const f = cur.closest?.(${JSON.stringify(FIELDS)}); if (!f) return false; const i = cur.closest?.('[contenteditable="false" i]'); return !(i && i !== f && f.contains?.(i)); })(); const fileInput = (() => { const el = at?.nodeType === 3 ? at.parentElement : at; const fi = el?.closest?.(${JSON.stringify(FILE_INPUT)}); return Boolean(fi && dt.files.length > 0 && (fi.multiple || dt.files.length === 1)); })(); const ok = (over.exactProbeVerdict ? over.exactProbeVerdict === 'copy' : over.defaultPrevented) || (over.exactProbeVerdict !== 'forbidden' && ((field && dt.types.includes('text/plain') && !dt.types.includes('Files')) || fileInput)); globalThis[Symbol.for("exact.dropDocId")] = ${JSON.stringify(releaseToken)}; return ok ? 'copy' : over.exactProbeVerdict === 'forbidden' ? 'forbidden' : 'cancel'; })()`).catch(held) : 'copy';
    if (verdict === 'gone') throw Object.assign(new Error(`view ${id} took no drop: ${MISSED.gone}`), { dragged: null });
    // A target the probe finds refusing still gets the release, where the drag enters for real: an ancestor's `dragenter`
    // action can change the target's rule, and the page's record of the release says whether it refused (LLP 1094.002
    // D3). Only a point nothing takes the drag at ends here, before Chrome could open what it carries
    if (verdict !== 'copy' && verdict !== 'forbidden') {
      // A drag held over the page leaves it as `dragleave` takes it away, and the caller holds none (`error.dragged`)
      const cleanup = dragged ? await away(dragged.data, releaseToken).then((left) => (left ? null : GONE), (e) => e) : null;
      throw untaken(missed(verdict) ?? `nothing at ${where} takes this drag`, false, cleanup);
    }
    // A drop's move to its point and its release run no hover frame between them, as the release sends no waiting
    // `dragover`; the hold ends once the release is through, whatever came of it
    if (kind === 'drop') {
      const storeKey = `__exact_drop_${releaseToken}`;
      const readNavStatusJs = `(() => { const sk = ${JSON.stringify(storeKey)}; try { const v = globalThis.sessionStorage?.getItem?.(sk) ?? null; globalThis.sessionStorage?.removeItem?.(sk); return v; } catch { return null; } })()`;
      const disarmSetup = `const k = Symbol.for("exact.lastDropOutcome"), c = Symbol.for("exact.dropProbeCleanup"), r = Symbol.for("exact.dropReleaseId"), sk = ${JSON.stringify(storeKey)}; if (globalThis[r] !== ${JSON.stringify(releaseToken)}) { let st = null; try { st = globalThis.sessionStorage?.getItem?.(sk) ?? null; globalThis.sessionStorage?.removeItem?.(sk); } catch {} return st === "claimed" ? "claimed" : (st === "armed" || st === "unclaimed") ? "unclaimed-dropped" : "unverifiable"; } const o = globalThis[k], clean = globalThis[c]; let threw = false, err; const safe = (fn) => { try { fn?.(); } catch (e) { if (!threw) { threw = true; err = e; } } }; safe(() => clean?.drop?.()); safe(() => globalThis.exact?.documents?.holds?.(false)); safe(() => globalThis.exact?.documents?.releasing?.(false));`;
      const disarmFinalize = `safe(() => clean?.hide?.()); if (globalThis[c] === clean) globalThis[c] = null; if (globalThis[k] === o) globalThis[k] = null; if (globalThis[r] === ${JSON.stringify(releaseToken)}) globalThis[r] = null; try { globalThis.sessionStorage?.removeItem?.(sk); } catch {}`;
      const disarmJs = `(() => { ${disarmSetup} ${disarmFinalize} })()`;
      const stillArmed = async () => {
        let failed = false, err;
        const armed = await evaluate(`globalThis[Symbol.for("exact.dropReleaseId")] === ${JSON.stringify(releaseToken)}`).catch((e) => { failed = true; err = e; return false; });
        if (failed) {
          if (isPageContextGone(err)) return false;
          const detail = err instanceof Error ? err.message : String(err);
          throw copyCdpFailureContext(err, Object.assign(new Error(`view ${id} drop outcome could not be verified: ${detail}`), { dragged: null, cause: err }));
        }
        if (armed === true) return true;
        if (armed === false) return false;
        throw Object.assign(new Error(`view ${id} drop outcome could not be verified: missing release probe result`), { dragged: null });
      };
      let armFailed = false, armError;
      const armed = await evaluate(`(() => { const k = Symbol.for("exact.lastDropOutcome"), c = Symbol.for("exact.dropProbeCleanup"), r = Symbol.for("exact.dropReleaseId"), d = Symbol.for("exact.dropDocId"), sk = ${JSON.stringify(storeKey)}; if (globalThis[d] !== ${JSON.stringify(releaseToken)}) return false; globalThis[c]?.drop?.(); globalThis[c]?.hide?.(); globalThis.exact?.documents?.releasing?.(true); globalThis[r] = ${JSON.stringify(releaseToken)}; globalThis[k] = { dropped: false, claimed: false, tracked: false, pending: null${priorFaulted ? ', faulted: true' : ''} }; try { globalThis.sessionStorage?.setItem?.(sk, "armed"); } catch {} let stopDrop = null, stopHide = null; if (typeof globalThis.document?.addEventListener === "function") { const onDrop = (ev) => { if (ev.exactProbe) return; const o = globalThis[k]; if (!o || o.tracked) return; const tracked = Boolean(globalThis.document?.[Symbol.for("exact.fullDropTracked")] || globalThis.document?.[Symbol.for("exact.preGlueDropGuard")] || globalThis.document?.[Symbol.for("exact.preInputDropGuard")]); const dt = ev.dataTransfer, hasData = Boolean((dt?.types?.length ?? 0) > 0 || (dt?.items?.length ?? 0) > 0 || (dt?.files?.length ?? 0) > 0); o.dropped = true; if (!tracked && hasData) o.claimed = true; }; globalThis.document.addEventListener("drop", onDrop, true); stopDrop = () => globalThis.document?.removeEventListener?.("drop", onDrop, true); } if (typeof globalThis.addEventListener === "function") { const onHide = () => { if (globalThis[r] !== ${JSON.stringify(releaseToken)}) return; try { globalThis.sessionStorage?.setItem?.(sk, globalThis[k]?.claimed ? "claimed" : "unclaimed"); } catch {} }; globalThis.addEventListener("pagehide", onHide, true); stopHide = () => globalThis.removeEventListener?.("pagehide", onHide, true); } globalThis[c] = { drop: () => { const f = stopDrop; stopDrop = null; f?.(); }, hide: () => { const f = stopHide; stopHide = null; f?.(); } }; return true; })()`).catch((e) => { armFailed = true; armError = e; return null; });
      if (armFailed) {
        if (isPageContextGone(armError)) {
          throw Object.assign(new Error(`view ${id} took no drop: the page navigated before drop`), { dragged: null });
        }
        const detail = armError instanceof Error ? armError.message : String(armError);
        throw copyCdpFailureContext(armError, Object.assign(new Error(`view ${id} drop outcome could not be verified: ${detail}`), { dragged: null, cause: armError }));
      }
      if (armed === false) {
        throw Object.assign(new Error(`view ${id} took no drop: the page navigated before drop`), { dragged: null });
      }
      if (armed !== true) {
        throw Object.assign(new Error(`view ${id} drop outcome could not be verified: missing release arm receipt`), { dragged: null });
      }
      let refused = null;
      try {
        if (!await stillArmed()) throw new Error(`view ${id} took no drop: the page navigated before drop`);
        if (!dragged) {
          await call('Input.dispatchDragEvent', { type: 'dragEnter', x, y, data });
          if (!await stillArmed()) throw new Error(`view ${id} took no drop: the page navigated before drop`);
        }
        await call('Input.dispatchDragEvent', { type: 'dragOver', x, y, data });
        // In the armed document still, what the drag's own entry put over the named node would take the drop, or refuse
        // it, in that node's name
        const aim = await evaluate(`(() => { if (globalThis[Symbol.for("exact.dropReleaseId")] !== ${JSON.stringify(releaseToken)}) return 'navigated'; const at = document.elementFromPoint(${x}, ${y}); return ${aimed(id)}; })()`);
        if (aim !== 'ok') throw new Error(`view ${id} took no drop: ${missed(aim) ?? MISSED.navigated}`);
        await call('Input.dispatchDragEvent', { type: 'drop', x, y, data });
      } catch (e) {
        // A release Chrome refused (or a page that navigated before drop) takes the drag out of the page undropped
        // without touching any replacement document, and the caller holds none
        refused = Object.assign(e, { dragged: null });
        await away(data, releaseToken).catch(() => {});
      }
      // End the hold whatever came of the release, keeping pagehide + sessionStorage armed until pending delivery
      // settles so only confirmed delivery reports success while unclaimed or unreadable navigations reject.
      let endFailed = false, endError;
      const outcome = await evaluate(`(async () => { ${disarmSetup} try { if (threw) throw err; if (o?.pending) await Promise.resolve(o.pending).catch(() => {}); return o?.claimed ? "claimed" : o?.dropped ? (o?.refused && !o?.faulted ? "refused-dropped" : "unclaimed-dropped") : (o?.hoverVerdict === "forbidden" && !o?.faulted ? "refused-nodrop" : "unclaimed-nodrop"); } finally { ${disarmFinalize} } })()`).catch((e) => { endFailed = true; endError = e; return null; });
      if (refused) throw refused;
      if (endFailed) {
        if (!isPageContextGone(endError)) {
          if (!isDropOutcomeTimeout(endError)) await evaluate(disarmJs, 500).catch(() => {});
          const detail = endError instanceof Error ? endError.message : String(endError);
          throw copyCdpFailureContext(endError, Object.assign(new Error(`view ${id} drop outcome could not be verified: ${detail}`), { dragged: null, cause: endError }));
        }
        const st = await evaluate(readNavStatusJs, 500).catch(() => null);
        if (st === 'armed' || st === 'unclaimed') {
          throw Object.assign(new Error(`view ${id} took no drop: nothing at ${where} takes this drag`), { dragged: null });
        }
        if (st !== 'claimed') {
          const detail = endError instanceof Error ? endError.message : String(endError);
          throw copyCdpFailureContext(endError, Object.assign(new Error(`view ${id} drop outcome could not be verified: ${detail}`), { dragged: null, cause: endError }));
        }
      }
      if (!endFailed) {
        // The page's own refusal at the release counts as one: a `drop` it marked refused once its leaves went out, as
        // `dropReject` refuses a drag from outside the page there (LLP 1094.002 D2, D3), with no crossing or leave of the
        // release faulted, or, with no `drop`, a forbidden last `dragover`. A release no node took is not
        if (['refused-dropped', 'refused-nodrop', 'unclaimed-dropped', 'unclaimed-nodrop'].includes(outcome)) {
          let leaveFaulted = false;
          if (outcome.endsWith('-nodrop')) {
            await evaluate('globalThis[Symbol.for("exact.lastDropOutcome")] = { faulted: false }').catch(() => {});
          }
          const cleanup = outcome.endsWith('-nodrop') ? await away(data, releaseToken).then((left) => (left ? null : GONE), (e) => e) : null;
          if (outcome.endsWith('-nodrop')) {
            leaveFaulted = await evaluate('(() => { const k = Symbol.for("exact.lastDropOutcome"); const f = Boolean(globalThis[k]?.faulted); globalThis[k] = null; return f; })()').catch(() => false);
          }
          const refused = outcome.startsWith('refused') && !leaveFaulted;
          throw untaken(refused ? 'the page refused it at release' : `nothing at ${where} takes this drag`, refused, cleanup);
        }
        if (outcome !== 'claimed') {
          const detail = outcome === 'unverifiable'
            ? 'navigation ended the release without a confirmed drop outcome'
            : 'release returned no valid drop receipt';
          throw Object.assign(new Error(`view ${id} drop outcome could not be verified: ${detail}`), { dragged: null });
        }
      }
      dragged = null;
    } else {
      // The aimed document is the one the drag enters and is held in
      const aim = await evaluate(`(() => { ${sameDocument} const at = document.elementFromPoint(${x}, ${y}), aim = ${aimed(id)}; if (aim === 'ok') globalThis[Symbol.for("exact.dropDocId")] = ${docToken}; return aim; })()`).catch(held);
      if (missed(aim)) throw Object.assign(new Error(`view ${id} holds no drag: ${missed(aim)}`), { dragged });
      // The drag is held, repeating no native event as a person's does; the step runs one hover frame of its own, so
      // the next step reads what its `dragover`s did (LLP 1094.000 D18)
      const here = `globalThis[Symbol.for("exact.dropDocId")] === ${docToken}`;
      let entered = false, left;
      try {
        entered = true;
        if (!dragged) {
          await call('Input.dispatchDragEvent', { type: 'dragEnter', x, y, data });
          if (await evaluate(here) !== true) throw new Error(`view ${id} holds no drag: ${MISSED.navigated}`);
        }
        await call('Input.dispatchDragEvent', { type: 'dragOver', x, y, data });
        dragged = { x, y, data };
        // In the aimed document still: one hover frame, then what the entry left over the named node
        left = await evaluate(`(() => { if (!(${here})) return 'navigated'; globalThis.exact?.documents?.holds?.(true); globalThis.exact?.documents?.hoverNow?.(); const at = document.elementFromPoint(${x}, ${y}); return ${aimed(id)}; })()`);
        if (left !== 'ok') throw new Error(`view ${id} holds no drag: ${missed(left) ?? MISSED.navigated}`);
      } catch (e) {
        // A step that fails takes the drag away in that document, and leaves none held
        if (entered) await away(data, holdToken).catch(() => {});
        throw Object.assign(e, { dragged: null });
      }
    }
  }
  return dragged;
}
