// Virtualized collections' DOM controller (@ref LLP 1010 §6), the list
// engine's browser half: an after-paint piece, activated when a batch first
// commits a collection (LLP 1047 D5); navigation.js stands in until then.
// `fill` (LLP 1050.000 §6): `velocity` in CSS px/s toward the end, and
// `limit`, the rows past what the report owes it may build (null: any);
// `ancestorMoving`, an enclosing list is moving (LLP 1070 F2); `scrolling`, the reader's scroll is under way, and
// `gesture`, one began since the list's `scrollIntoView` (LLP 1070.000 §2.6); `animating`, a smooth correction
// runs (§11). Wire v4:
// offset, port, padding and row sizes on the list's main and cross axes.
export function collectionBytes(facts, fill = {}) {
  const valid = n => Number.isFinite(n) && n >= 0 && n <= 3.4028234663852886e38;
  const id = n => Number.isInteger(n) && n > 0 && n <= 0xffffffff;
  const u64 = n => { if (typeof n === 'number' && !Number.isSafeInteger(n)) throw Error('unsafe collection identity'); const v = BigInt(n); if (v < 0n || v > 0xffffffffffffffffn) throw Error('invalid collection identity'); return v; };
  const rows = facts.measurements, seen = new Set();
  // The offset counts from the first row: negative in the padding before it (LLP 1010 §6.9).
  if (!id(facts.view) || !(Number.isFinite(facts.offset) && Math.abs(facts.offset) <= 3.4028234663852886e38)
      || ![facts.port_main, facts.port_cross, facts.cross, facts.padding?.[0], facts.padding?.[1]].every(valid)
      || [facts.focus_view, facts.interaction_view].some(n => n != null && !id(n))) throw Error('invalid collection geometry');
  for (const row of rows) {
    if (!id(row.view) || seen.has(row.view) || !valid(row.size)) throw Error('invalid collection row');
    seen.add(row.view);
  }
  const velocity = Number.isFinite(fill.velocity) ? fill.velocity : 0;
  const limit = Number.isInteger(fill.limit) && fill.limit >= 0 ? Math.min(fill.limit, 0xfffffffe) : 0xffffffff;
  const viewOffset = fill.viewOffset;
  if (viewOffset != null && !(Number.isFinite(viewOffset) && Math.abs(viewOffset) <= 3.4028234663852886e38)) throw Error("invalid collection view offset");
  const bytes = new Uint8Array(100 + rows.length * 20 + (viewOffset == null ? 0 : 8)), d = new DataView(bytes.buffer);
  d.setUint32(0, 4, true); d.setUint32(4, facts.view, true);
  d.setBigUint64(8, u64(facts.revision), true); d.setBigUint64(16, u64(facts.scroll_sequence), true);
  [facts.offset, facts.port_main, facts.port_cross, facts.cross, facts.padding[0], facts.padding[1]].forEach((n, i) => d.setFloat64(24 + i * 8, n, true));
  d.setUint32(72, facts.focus_view ?? 0, true); d.setUint32(76, facts.interaction_view ?? 0, true);
  d.setFloat64(80, velocity, true); d.setUint32(88, limit, true);
  d.setUint32(92, (fill.ancestorMoving ? 1 : 0) | (fill.scrolling ? 32 : 0) | (fill.gesture ? 64 : 0) | (fill.animating ? 128 : 0) | (viewOffset == null ? 0 : 256) | (fill.act ? 1024 : 0), true); d.setUint32(96, rows.length, true);
  rows.forEach((row, i) => {
    d.setUint32(100 + i * 20, row.view, true); d.setBigUint64(104 + i * 20, u64(row.epoch), true);
    d.setFloat64(112 + i * 20, row.size, true);
  });
  if (viewOffset != null) d.setFloat64(100 + rows.length * 20, viewOffset, true);
  return bytes;
}

// The reader's motion is taken to have ended QUIET after its last `scroll` event when no `scrollend` came first: a
// browser without one, an end the glue's own write took, a pause in a drag. Above the longest gaps measured between
// `scroll` events (LLP 1070.000 §2.6).
const QUIET = 300;
// A list's main axis (LLP 1070 H1): `y` for a block list, `x` for a flex row.
// Every main-axis read and write goes through one of these.
const AXES = {
  y: { offset: 'scrollTop', client: 'clientHeight', crossClient: 'clientWidth', scrollSize: 'scrollHeight', overflow: 'overflowY',
    start: 'top', end: 'bottom', size: 'height', clientStart: 'clientTop', padStart: 'paddingTop', padEnd: 'paddingBottom', crossPads: ['paddingLeft', 'paddingRight'] },
  x: { offset: 'scrollLeft', client: 'clientWidth', crossClient: 'clientHeight', scrollSize: 'scrollWidth', overflow: 'overflowX',
    start: 'left', end: 'right', size: 'width', clientStart: 'clientLeft', padStart: 'paddingLeft', padEnd: 'paddingRight', crossPads: ['paddingTop', 'paddingBottom'] },
};

export function applyCollectionFeedback(batch, applyBatch) {
  applyBatch(batch);
  return batch.accepted === true;
}

// `report(bytes, facts, fill)`: the wire bytes for the wasm runner, the
// same facts as values for the JS target's (host/web-js/list.js).
export function collectionController({ root, views, report, settled=()=>{}, agent = false, markActs = false,
  requestFrame = fn => requestAnimationFrame(fn), cancelFrame = id => cancelAnimationFrame(id), now = () => performance.now(),
  setTimer = (fn, ms) => setTimeout(fn, ms), clearTimer = id => clearTimeout(id) }) {
  const states = new Map(), dirty = new Set(), waiting = new Set(), rowOwners = new WeakMap(), doc = root.ownerDocument;
  let scrollsFired = 0; // scroll events the lists' ports have delivered (fireOwedScrolls)
  let early = { frame: undefined, left: 0, measures: 0, lists: new Map() }, settling = false, frame = null, delivering = false, interaction = null, reportsLeft = 4, notification=false, reported = 0;
  // LLP 1050.000 stage 1. The browser scrolls on its own thread and never
  // waits for rows (the declared deviation), so each frame's reports share a
  // slice of time: every row a report owes (what shows, the pins), then as
  // many more as the measured per-row cost fits, or the next two frames of
  // travel uncover. A report's reply that leaves rows unbuilt (`pending`)
  // continues in the next frame. Authored jumps build first, then move (§6).
  let interval = 1000 / 60, lastFrame = null, deadline = 0, frames = 0; // `frames`: the frames flushed so far
  const jumps = [];
  let lastSnapshots = []; // the last commit's, for a list whose port a report finds moved
  const slice = () => Math.min(4, Math.max(1, interval * 0.24));
  // A `scrollIntoView` under way (LLP 1070.000 §2.5): the port's moves are
  // its own and the browser's clamps, never travel, until the reader's input.
  const authored = s => s.seeking && !s.input;
  // The reader's activity on each scrollport (LLP 1070.000 §2.6), shared by the lists in it: motion the reader started,
  // and whether the glue's own write owns the next `scrollend`. A list's request waits while that motion is under way.
  const ports = new Map();
  function activity(s) {
    let a = ports.get(s.port);
    if (!a) {
      a = { port: s.port, lists: new Set(), moving: false, quiet: null, ownEnd: false, relative: null };
      // An end that answers the glue's own write (one since the last end) is not the reader's. It also lands any of
      // the glue's own animations in the port.
      a.ended = () => {
        if (a.ownEnd) a.ownEnd = false;
        else { clearRelative(a); ended(a); }
        for (const o of a.lists) animationEnded(o);
      };
      s.eventTarget.addEventListener('scrollend', a.ended, { passive: true });
      ports.set(s.port, a);
    }
    a.lists.add(s);
    return a;
  }
  function leave(s) {
    const a = s.activity;
    a.lists.delete(s);
    if (a.lists.size) return;
    s.eventTarget.removeEventListener('scrollend', a.ended);
    clearTimer(a.quiet);
    clearRelative(a);
    ports.delete(s.port);
  }
  function clearRelative(a) {
    if (a.relative === null) return;
    clearTimer(a.relative);
    a.relative = null;
  }
  function noteRelative(a) {
    clearRelative(a);
    a.relative = setTimer(() => { a.relative = null; }, QUIET);
  }
  function stopRelative(a) {
    if (a.relative === null) return;
    clearRelative(a);
    const port = a.port;
    const scroller = port === doc.scrollingElement ? doc.defaultView : port;
    scroller.scrollTo({ left: port.scrollLeft, top: port.scrollTop, behavior: 'instant' });
    for (const s of a.lists) s.stoppedIn = frames;
  }
  const tell = a => { for (const s of a.lists) enqueue(s, true); };
  // The port's offset read: a move found there is the reader's motion, wherever it is first seen (the report, the
  // commit, the scroll event, a reorder drag's mapping), unless the glue's own smooth correction made it
  // (`hostMoves`). Whether it changed.
  function readScroll(s, live = false, raw = null) {
    const changed = scrollChanged(s, live, raw);
    if (changed && s.activity.relative !== null) noteRelative(s.activity);
    else if (changed && !hostMoves(s)) moved(s.activity);
    return changed;
  }
  // The port moves by the glue's own smooth correction, of any list in it: one running, or one stopped this frame,
  // whose last position the page reads a frame later (`stopAnimation`). One that landed did so at its `scrollend`,
  // which the browser fires after that frame's `scroll` events.
  const hostMoves = s => {
    if (s.activity.relative !== null) return true;
    for (const o of s.activity.lists) if (o.animating != null || o.stoppedIn === frames) return true;
    return false;
  };
  // A write the glue made to a port is its own for every list in it: another list takes the new offset as a move it
  // has not reported (a correction it planned before it does not land), not as the reader's motion. A smooth write
  // moves the port only later, so it copies no offset.
  function echo(s) {
    const at = scrollOffset(s.port, s.axis);
    for (const o of s.activity.lists) {
      if (o === s) continue;
      // The write aborted the browser's smooth scroll of any other list in the port (CSSOM View, "scroll an element"):
      // its animation stops where the write put the port
      if (o.animating != null) { halt(o); enqueue(o, true); }
      if (o.axis !== s.axis) continue;
      if (at !== o.offset) { o.offset = at; o.sequence++; o.exact = o.clamp = o.clampAt = null; }
    }
  }
  // The reader's scroll moved the port: the motion ends at its `scrollend` or, failing one, QUIET after its last move.
  function moved(a) {
    a.moving = true;
    clearTimer(a.quiet); a.quiet = setTimer(() => ended(a), QUIET);
    // A request that has moved the port is the reader's once the reader moves it, whatever the input: its
    // corrections no longer land whatever the port did, and the next report ends it (LLP 1070.000 §2.5).
    // Record the pre-scroll offset outside sent-state deduplication so reached edges carry `CollectionFill::act` (LLP 1123 D6).
    for (const s of a.lists) {
      if (authored(s)) s.input = true;
      if (markActs && s.actOrigin == null) s.actOrigin = s.lastFacts ? s.lastFacts.offset : 0;
    }
  }
  // Motion over: the next reports say it ended.
  function ended(a) {
    if (!a.moving) return;
    a.moving = false; clearTimer(a.quiet); tell(a);
  }
  // Nor while a smooth correction animates (LLP 1070.000 §11).
  const velocity = s => !authored(s) && s.animating == null && s.travel && now() - s.travel.time < 150 ? s.travel.velocity : 0;
  function sample(s) {
    const A = AXES[s.axis], time = now(), at = s.offset, t = s.travel;
    if (s.clampAt === at) { s.travel = { at, time, velocity: 0 }; return; }
    // A step longer than the port is a jump, not travel: nothing to lead.
    if (!t || Math.abs(at - t.at) > s.port[A.client]) { s.travel = { at, time, velocity: 0 }; return; }
    const delta = at - t.at, elapsed = time - t.time;
    if (delta === 0 || elapsed <= 0) return;
    const speed = delta * 1000 / Math.max(elapsed, interval / 2);
    t.velocity = elapsed > 150 || speed * t.velocity <= 0 ? speed : t.velocity * 0.5 + speed * 0.5;
    t.at = at; t.time = time;
  }
  function fits(s, remaining) {
    if (remaining <= 0) return 0;
    if (s.perRow == null) return 1;
    return Math.max(0, Math.min(s.lastRows * 2, Math.floor(remaining * 0.9 / s.perRow)));
  }
  // Rows past the mounted run the port needs once it travels `ahead` px,
  // at the mounted rows' mean size, from rects this pass already read.
  function rowsToCover(s, rects, g, ahead) {
    if (!ahead || !rects.length) return 0;
    const A = AXES[s.axis], count = s.snapshot.count;
    const rows = s.rows.map((row, i) => ({ index: row.index, top: rects[i][A.start], bottom: rects[i][A.end] }))
      .sort((a, b) => a.top - b.top);
    const mean = rows.reduce((n, r) => n + r.bottom - r.top, 0) / rows.length;
    if (!(mean > 0)) return 0;
    const top = g.portStart, bottom = top + g.portMain;
    let shortfall;
    // The run that covers the port from its edge: a kept row past a gap of
    // unbuilt rows is not in it (CollectionIOS.swift `rowsToCover`).
    if (ahead > 0) {
      let reached = top, last = null;
      for (const r of rows) if (r.top <= reached + 0.5 && r.bottom >= reached) { reached = r.bottom; last = r.index; }
      if (last === count - 1) return 0;
      shortfall = bottom + ahead - reached;
    } else {
      let reached = bottom, first = null;
      for (const r of rows.toReversed()) if (r.bottom >= reached - 0.5 && r.top <= reached) { reached = r.top; first = r.index; }
      if (first === 0) return 0;
      shortfall = reached - (top + ahead);
    }
    return shortfall > 0 ? Math.min(64, Math.ceil(shortfall / mean)) : 0;
  }
  const number = text => Number.parseFloat(text) || 0;
  const size = el => { const r = el.getBoundingClientRect(); return `${r.width},${r.height}`; };
  const portOf = (el, axis) => {
    for (let p = el; p && p !== doc.body; p = p.parentElement) {
      if (/^(auto|scroll|hidden)$/.test(getComputedStyle(p)[AXES[axis].overflow])) return p;
    }
    return doc.scrollingElement;
  };
  // Keep Safari's vertical rubber-band travel out of collection corrections; the browser owns that motion
  // Use cached `maxOffset` during hot scroll ticks to avoid forcing layout inside the scroll handler
  const scrollOffset = (port, axis, at = port[AXES[axis].offset], max = null) => axis === 'y'
    ? Math.max(0, Math.min(at, max ?? Math.max(0, port.scrollHeight - port.clientHeight))) : at;
  const refreshMaxOffset = s => {
    const A = AXES[s.axis];
    return (s.maxOffset = Math.max(0, s.port[A.scrollSize] - s.port[A.client]));
  };
  // The port's start edge (viewport px) and its size on each axis.
  const viewport = (port, A) => port === doc.scrollingElement
    ? { start: 0, main: doc.documentElement[A.client], cross: doc.documentElement[A.crossClient] }
    : { start: port.getBoundingClientRect()[A.start] + port[A.clientStart], main: port[A.client], cross: port[A.crossClient] };
  // `raw`: the port's start edge from the list's content origin; `cross`: the
  // rows' available cross size, after the list's cross-axis padding;
  // `padding`: the padding before the rows and after them (LLP 1010 §6.9).
  function geometry(s, elCss = null) {
    if (!s.el.isConnected || !s.el.getClientRects().length) return null;
    const A = AXES[s.axis], css = elCss ?? getComputedStyle(s.el), leading = number(css[A.padStart]);
    const elRect = s.el.getBoundingClientRect();
    const portRect = s.port === doc.scrollingElement ? null : s.port === s.el ? elRect : s.port.getBoundingClientRect();
    const port = portRect
      ? { start: portRect[A.start] + s.port[A.clientStart], main: s.port[A.client], cross: s.port[A.crossClient] }
      : { start: 0, main: doc.documentElement[A.client], cross: doc.documentElement[A.crossClient] };
    const at = s.port[A.offset], max = refreshMaxOffset(s), bounce = at - scrollOffset(s.port, s.axis, at, max);
    const origin = elRect[A.start] + s.el[A.clientStart] + leading - (s.el === s.port ? at : 0);
    return { raw: port.start - origin - bounce, at, portStart: port.start, portMain: port.main, portCross: port.cross,
      elSize: `${elRect.width},${elRect.height}`, portSize: portRect ? `${portRect.width},${portRect.height}` : null,
      cross: s.el[A.crossClient] - number(css[A.crossPads[0]]) - number(css[A.crossPads[1]]), padding: [leading, number(css[A.padEnd])] };
  }
  // Fixed children share their authored formatting context. The physical
  // window boundaries delimit their extent; no logical row position is
  // subtracted, and authored padding retains its own meaning.
  function fixedMeasurements(s, g) {
    const fixed = s.snapshot.fixed;
    if (!fixed?.length) return [];
    if (s.axis !== 'y' || fixed.length !== 2) throw Error('fixed collection content needs a vertical list with lead and trail geometry');
    // Offset geometry is layout geometry; client rects include paint transforms.
    const top = el => {
      let at = el.offsetTop;
      for (let p = el.offsetParent; p; p = p.offsetParent) at += p.offsetTop + p.clientTop;
      return at;
    };
    const slack = s.el.firstElementChild?.hasAttribute('data-exact-list-slack') ? s.el.firstElementChild : null;
    const origin = top(s.el) + s.el.clientTop + g.padding[0] + (slack ? slack.offsetHeight : 0);
    const roots = fixed.map(item => item.roots.map(id => {
      const el = views.get(id), shell = el?.parentElement;
      return shell?.hasAttribute('data-exact-list-item') ? shell : el;
    }).filter(Boolean));
    const bounds = el => {
      const css = getComputedStyle(el);
      if (el.hasAttribute('data-exiting') || css.position === 'absolute' || css.position === 'fixed') return null;
      if (!el.getClientRects().length) {
        if (css.display !== 'contents') return null;
        const children = [...el.children].map(bounds).filter(Boolean);
        return children.length ? [Math.min(...children.map(b => b[0])), Math.max(...children.map(b => b[1]))] : null;
      }
      const at = top(el);
      return [at - number(css.marginTop), at + el.offsetHeight + number(css.marginBottom)];
    };
    const middle = [...s.el.children].filter(el => el !== slack && !roots.some(group => group.includes(el))).map(bounds).filter(Boolean);
    const bottom = Math.max(origin, ...roots.flat().map(bounds).filter(Boolean).map(b => b[1]));
    const start = middle[0]?.[0] ?? roots[1].map(bounds).find(Boolean)?.[0] ?? bottom;
    const end = middle.at(-1)?.[1] ?? start;
    return fixed.map((item, side) => ({ view: item.view, epoch: item.epoch, size: Math.max(0, side ? bottom - end : start - origin) }));
  }
  const dimensionsOf = g => `${g.portCross},${g.portMain},${g.cross}`;
  function liveView(s, element) {
    let owner;
    for (let at = element; at && at !== root; at = at.parentElement) {
      if ((owner = rowOwners.get(at))) break;
    }
    if (owner !== s) return null;
    for (let at = element; at && at !== s.el; at = at.parentElement) {
      const id = Number(at.dataset?.view);
      if (id && views.get(id) === at) return id;
    }
    return null;
  }
  function schedule() {
    if (frame === null && dirty.size) frame = requestFrame(() => flush());
  }
  function enqueue(s, stimulus = false) {
    if (stimulus) s.budget = 2;
    if (s.budget > 0) { dirty.add(s); schedule(); }
  }
  // A correction's offset: smooth only when the correction says so, never
  // by the element's own `scroll-behavior: smooth` (an anchor's shift must
  // land with the rows that moved, before the frame paints).
  // `s.exact` is where an instant correction put the port and what the browser then read back:
  // WebKit keeps whole-pixel offsets (a place at 91783.6 reads back 91783), so a later correction
  // relative to the read-back offset would lose up to a pixel each time, and the reader's row
  // creep (two corrections: 2 px). It holds only while the port still reads exactly that.
  function place(s, at, smooth) {
    const name = AXES[s.axis].offset, was = s.port[name];
    clearRelative(s.activity);
    const A = AXES[s.axis], max = refreshMaxOffset(s);
    if (!smooth && Math.abs(at - was) <= 0.5) {
      s.exact = at >= 0 && at <= max && Math.abs(at - was) < 1 ? { at, read: was } : null;
      return;
    }
    s.port.scrollTo({ [name === 'scrollTop' ? 'top' : 'left']: at, behavior: smooth ? 'smooth' : 'instant' });
    const read = s.port[name];
    if (smooth || read !== was) s.owesScroll = true;
    // Block admission only for confirmed movement; an ignored smooth write may never emit an event
    if (read !== was) s.positionEventPending = true;
    // Its `scrollend` answers this write, not the reader's scroll
    if (!smooth && read !== was) s.activity.ownEnd = true;
    // Only a rounding residual (under a pixel): a target the browser clamped (an offset below 0 or past
    // the end) is not where the port is, and a later correction builds on the port.
    s.exact = !smooth && at >= 0 && at <= max && Math.abs(at - read) < 1 ? { at, read } : null;
    echo(s);
  }
  // A correction or jump clamped to the end of a DOM extent shorter than `snapshot.totalExtent`
  // (newly mounted rows that laid out shorter than their estimate) keeps the unclamped position
  // for the next report so measuring those rows does not subtract the shrink twice.
  function noteClamp(s, g, target, at) {
    if (!(target > at)) return;
    const A = AXES[s.axis], max = refreshMaxOffset(s);
    if (!(target > max) || Math.abs(at - max) > 1) return;
    const expected = s.snapshot.totalExtent;
    const shortfall = Number.isFinite(expected) ? Math.max(0, expected + g.padding[0] + g.padding[1] - s.el[A.scrollSize]) : 0;
    const from = Math.min(target, max + shortfall);
    if (from > max) { s.clamp = { from, at }; s.clampAt = at; }
  }
  // A smooth correction (LLP 1070.000 §6.2) is the browser's smooth scroll
  // to `s.animating`. While it runs the sequence stays, nothing is sampled
  // as travel, and reports say where it is headed (`s.owed ?? s.animating`).
  // A target that arrives meanwhile is held in `s.owed` and taken when it
  // lands, as UIKit's is: a new smooth scrollTo would restart the ease.
  function animate(s, to) {
    const A = AXES[s.axis], port = s.port;
    to = Math.max(0, Math.min(to, port[A.scrollSize] - port[A.client]));
    if (s.animating != null) { s.owed = to; return; }
    if (Math.abs(to - port[A.offset]) <= 0.5) { place(s, to, false); s.offset = port[A.offset]; return; }
    s.animating = to; s.owed = null; s.travel = null; s.animationMoved = false;
    place(s, to, true);
  }
  // Its `scrollend`: it landed at its target clamped to the content as it is now, or anywhere once it has moved the
  // port (a snap or a clamp stopped it short). A `scrollend` for an earlier scroll, before it moved, lands nothing.
  function animationEnded(s) {
    if (s.animating == null) return;
    const A = AXES[s.axis], at = s.port[A.offset], max = s.port[A.scrollSize] - s.port[A.client];
    if (Math.abs(at - Math.max(0, Math.min(s.animating, max))) > 0.5 && !s.animationMoved) return;
    s.offset = at; landed(s); enqueue(s, true);
  }
  // It landed: what was owed goes next, from that `scrollend`, after which the browser fires the next one's.
  function landed(s) {
    const owed = s.owed;
    s.animating = s.owed = null; s.travel = null;
    if (owed != null) animate(s, owed);
  }
  // The reader, an authored offset or an ordinary correction stops the browser's animation where it is; whether one
  // ran. The browser runs it on its compositor, so the offset the page reads can move once more in the next frame:
  // the list reports again only from then (`stoppedIn`). The stop sends no `scrollend` of its own (Chrome).
  function stopAnimation(s) {
    if (s.animating == null) return false;
    halt(s);
    place(s, s.port[AXES[s.axis].offset], false);
    return true;
  }
  // An animation stopped where the port is: the list reports again from the next frame
  function halt(s) { s.animating = s.owed = null; s.travel = null; s.stoppedIn = frames; }
  function scrollChanged(s, live = false, raw = null) {
    const A = AXES[s.axis];
    if (raw === null) raw = s.port[A.offset];
    const at = scrollOffset(s.port, s.axis, raw, live ? s.maxOffset : null);
    if (at === s.offset) return false;
    // The glue's own animation, which lands at its `scrollend`
    if (s.animating != null) { s.offset = at; s.animationMoved = true; return false; }
    // The browser clamping the port to an extent a row laid out smaller than
    // its estimate shortened: not a scroll. The runner's coordinates are the
    // painted frame's, where the port was still where it was (LLP 1070.000).
    // (Read only on a move backward: the extent and client sizes force layout in the handler, LLP 1071.001 A2.)
    if (at < s.offset) {
      const max = refreshMaxOffset(s);
      if (s.offset > max && Math.abs(at - max) <= 1) {
        s.clamp = { from: s.clamp?.from ?? s.offset, at }; s.offset = s.clampAt = at;
        return false;
      }
    }
    s.clamp = s.clampAt = null; s.offset = at; s.sequence++; s.exact = null; // the reader's own scroll
    return true;
  }
  function desired(s) {
    const pinned = interaction?.lease;
    const held = pinned?.state === s && s.rows.some(r => r.el === pinned.wrapper && r.el.isConnected);
    return [liveView(s, doc.activeElement), held ? pinned.view : liveView(s, interaction?.element)];
  }
  function retiring(s) {
    const next = desired(s), old = s.lastFacts;
    return old && ((old.focus_view != null && old.focus_view !== next[0])
      || (old.interaction_view != null && old.interaction_view !== next[1]));
  }
  function flush(beforePaint = false, only = null, beforeFrame = false, measureOnly = false) {
    if (!beforePaint) {
      frame = null; reportsLeft = 4; early.frame = undefined;
      const time = now();
      if (lastFrame !== null && time - lastFrame > 4 && time - lastFrame < 50) interval = time - lastFrame;
      lastFrame = time; deadline = time + slice(); frames++;
    }
    const attempted = new Set();
    // The agent's settle visits every list each round, not four a frame.
    for (let pass = 0; pass < (settling ? states.size + 4 : 4) && (reportsLeft > 0 || only?.jump != null || beforeFrame); pass++) {
      const releases = [...states.values()].filter(retiring);
      const candidates = [...dirty].filter(s => !attempted.has(s) && (!only || s === only));
      const s = candidates.find(s => releases.includes(s)) ?? candidates[0];
      if (!s) break;
      dirty.delete(s); attempted.add(s);
      if (!states.has(s.snapshot.view) || s.budget <= 0) continue;
      // A list whose animation stopped this frame reports from the next, where the browser stopped it; a jump's own
      // write replaces that position
      if (s.stoppedIn === frames && s.jump == null) { dirty.add(s); continue; }
      // The port is found again here, where layout is read anyway, not in the commit (LLP 1071.001 A3): one that
      // moved (an ancestor's overflow changed) starts the list over, as the commit did.
      const elCss = s.valid && s.el.isConnected ? getComputedStyle(s.el) : null;
      if (elCss) {
        const port = /^(auto|scroll|hidden)$/.test(elCss[AXES[s.axis].overflow]) ? s.el : portOf(s.el.parentElement, s.axis);
        if (port !== s.port) { detach(s); api.commit(lastSnapshots); continue; }
      }
      const next = desired(s), old = s.lastFacts;
      const pins = releases.length ? next.map((pin, i) =>
        pin === (i === 0 ? old?.focus_view : old?.interaction_view) ? pin : null) : next;
      if (pins.some((pin, i) => pin !== next[i])) waiting.add(s);
      else waiting.delete(s);
      let g = s.valid ? geometry(s, elCss) : null;
      let measurements = [];
      const measuredSizes = new Map(), rects = [], jump = s.jump;
      const A = AXES[s.axis];
      // A row's size is its last measurement or observer notification (LLP 1071.001 A1), read again when a commit
      // wrote inside the row since (`written`) or the rows' cross size changed; its position, for the fill's reach, is
      // the index's. A row never notified, or notified at no size (unrendered, or empty), is read here.
      const reflowed = g && s.dimensions !== null && dimensionsOf(g) !== s.dimensions, mainOf = o => +o.split(',')[A.size === 'height' ? 1 : 0];
      const known = row => { const o = reflowed || s.written.has(row.el) ? null : s.observed.get(row.el); return o && mainOf(o) > 0 ? o : null; };
      // A wrapper hidden with its root, as a list with a gap hides one (sizing.rs `sync_undisplayed`), is a row of no
      // extent, not one unrendered: it has no rects, and the rest of the window is measured without it.
      const none = new Set();
      let visible = !!(g && g.portMain > 0 && g.cross > 0);
      if (visible) {
        touch(s);
        for (const row of s.rows) {
          if (!row.el?.isConnected) { visible = false; break; }
          if (known(row) || row.el.getClientRects().length) continue;
          const top = views.get(row.root);
          if (top && row.el.contains(top) && getComputedStyle(row.el).display === 'none' && getComputedStyle(top).display === 'none') none.add(row);
          else { visible = false; break; }
        }
      }
      if (visible) {
        const origin = g.portStart - g.raw;
        measurements = s.rows.map(row => {
          if (none.has(row)) { const start = origin + row.start; rects.push({ [A.start]: start, [A.end]: start }); return { view: row.view, epoch: row.epoch, size: 0 }; }
          const o = known(row);
          if (o) { const size = mainOf(o), start = origin + row.start; rects.push({ [A.start]: start, [A.end]: start + size }); measuredSizes.set(row.el, o); return { view: row.view, epoch: row.epoch, size }; }
          const rect = row.el.getBoundingClientRect();
          rects.push(rect);
          measuredSizes.set(row.el, `${rect.width},${rect.height}`);
          return { view: row.view, epoch: row.epoch, size: rect[A.size] };
        });
        measurements.push(...fixedMeasurements(s, g));
        s.written.clear();
      } else if (releases.includes(s)) {
        g = { raw: old.offset, portCross: old.port_cross, portMain: old.port_main, cross: old.cross, padding: old.padding };
        measurements.push(...(s.snapshot.fixed ?? []).map(item => ({ view: item.view, epoch: item.epoch, size: item.size })));
      } else continue;
      readScroll(s, g.at != null, g.at ?? null);
      // The window may report a destination while first reveal follows the actual port.
      const viewOffset = visible ? Math.max(-g.padding[0], g.raw) : s.viewOffset;
      const portAt = g.at ?? s.port[A.offset];
      // The jump's target, clamped as the browser will: reported before it
      // is assigned, so its rows exist before any frame shows it.
      if (jump != null) {
        s.actOrigin = null;
        const max = g.at != null ? s.maxOffset : Math.max(0, s.port[A.scrollSize] - s.port[A.client]);
        g = { ...g, raw: g.raw + Math.max(0, Math.min(jump, max)) - portAt };
        s.sequence++; s.jumpedAt = s.sequence;
      }
      const dimensions = dimensionsOf(g);
      if (s.dimensions !== null && dimensions !== s.dimensions) { s.sequence++; s.jumpedAt = s.sequence; }
      s.dimensions = dimensions;
      const facts = { view: s.snapshot.view, revision: s.snapshot.revision, scroll_sequence: s.sequence,
        offset: Math.max(-g.padding[0], g.raw + (s.animating != null ? (s.owed ?? s.animating) - portAt : s.clamp?.at === portAt ? s.clamp.from - s.clamp.at : 0)), port_main: g.portMain, port_cross: g.portCross, cross: g.cross,
        padding: g.padding, focus_view: pins[0], interaction_view: pins[1], measurements };
      // What the report says of the reader: motion under way, and a gesture since the request
      const reader = s.activity.moving, gesture = s.request != null && !!s.input;
      const signature = [viewOffset, facts.offset, facts.scroll_sequence, dimensions, ...g.padding, ...pins, reader, gesture, s.animating != null,
        ...measurements.flatMap(r => [r.view, r.epoch, r.size])].join('|');
      if (g.elSize && s.observed.has(s.el)) { s.observed.set(s.el, g.elSize); measuredSizes.set(s.el, g.elSize); }
      if (g.portSize && s.observed.has(s.port)) { s.observed.set(s.port, g.portSize); measuredSizes.set(s.port, g.portSize); }
      for (const [el, value] of measuredSizes) if (s.observed.has(el)) s.observed.set(el, value);
      if (s.signature === signature && jump == null && !s.snapshot.pending) continue;
      // Under the agent a frame fills as a settle does: what it builds may
      // not depend on the wall clock (a frame's time slice, a velocity), or
      // which rows a list has measured, and so where it stands, would vary.
      const v = jump == null && !settling && !agent ? velocity(s) : 0;
      // While its outer list moves, an inner list builds only what it owes
      // (LLP 1070 F2); its pending reply continues the fill at rest.
      const outer = s.snapshot.parent == null ? null : states.get(s.snapshot.parent);
      // The agent's settle ends motion and builds all a report owes at once,
      // as the native pumps do.
      const act = markActs && s.actOrigin != null && facts.offset !== s.actOrigin;
      const fill = { viewOffset, velocity: v, scrolling: reader, gesture, animating: s.animating != null, ancestorMoving: !settling && !agent && !!outer && velocity(outer) !== 0, act, limit: settling || agent ? null : measureOnly ? 0 : jump != null ? 2
        : Math.max(1, fits(s, deadline - now()), rowsToCover(s, rects, g, v * interval * 2 / 1000)) };
      let bytes;
      try { bytes = collectionBytes(facts, fill); } catch { continue; }
      s.budget--; if (!beforeFrame) reportsLeft--; reported++;
      for (const el of s.observed.keys()) if (!measuredSizes.has(el)) s.observed.set(el, size(el));
      measuredSizes.clear();
      delivering = true;
      let accepted;
      const before = new Set(s.rows.map(row => row.view)), at = s.offset, started = now(), clamp = s.clamp;
      try { accepted = report(bytes, facts, fill) !== false; } finally { delivering = false; }
      const created = s.rows.filter(row => !before.has(row.view)).length;
      if (created > 0) {
        const cost = Math.max(0.001, (now() - started) / created);
        s.perRow = Math.max(cost, (s.perRow ?? cost) * 0.75 + cost * 0.25); s.lastRows = created;
      }
      // An anchor correction in the reply already moved the port there.
      if (jump != null) { s.jump = null; if (s.offset === at) { move(s, jump); noteClamp(s, g, jump, s.offset); } }
      if (accepted) {
        s.actOrigin = null;
        s.viewOffset = viewOffset;
        s.reportedMoving = reader;
        s.signature = signature; s.lastFacts = facts;
        if (s.clamp === clamp) s.clamp = null; // reported; one in its own commit is the next report's
        if(!notification){notification=true;queueMicrotask(()=>{notification=false;settled();});}
        if (releases.includes(s)) for (const held of waiting) enqueue(held);
      }
    }
    schedule();
    if (!delivering) for (const [s, at] of jumps.splice(0)) jumpTo(s, at);
  }
  function move(s, at) {
    const name = AXES[s.axis].offset, was = s.port[name];
    clearRelative(s.activity);
    s.actOrigin = null;
    s.port[name] = at; s.offset = s.port[name]; s.travel = null; s.exact = null; s.clamp = s.clampAt = null;
    if (s.offset !== was) s.owesScroll = s.positionEventPending = s.activity.ownEnd = true;
    echo(s);
  }
  function jumpTo(s, at) {
    if (!states.has(s.snapshot.view)) return;
    stopAnimation(s);
    if (delivering) { jumps.push([s, at]); return; }
    s.jump = at; enqueue(s, true); flush(true, s);
    // Not reportable (hidden, partial): move now; its rows follow a frame later.
    if (s.jump != null) { s.jump = null; move(s, at); scrollChanged(s); enqueue(s, true); }
  }
  function detach(s) {
    // Its request's animation goes with it, stopped where the port is (LLP 1070.000 §2.5)
    stopAnimation(s);
    dirty.delete(s); waiting.delete(s); s.observer.disconnect(); s.mutations.disconnect();
    for (const row of s.rows) if (row.el) rowOwners.delete(row.el);
    s.eventTarget.removeEventListener('scroll', s.scrolled);
    s.eventTarget.removeEventListener('scroll', s.acked, { capture: true });
    s.el.style.overflowAnchor = s.anchor;
    leave(s);
    states.delete(s.snapshot.view);
    for (const held of waiting) enqueue(held);
  }
  // The rows a commit wrote inside since the last one (text, attributes, children of the row; not the list engine's
  // bookkeeping on the wrapper itself), from the mutation records pending on the list: read again at the next pass.
  function touch(s) {
    for (const r of s.mutations.takeRecords()) {
      if (r.target === s.el || (r.type === 'attributes' && s.observed.has(r.target) && r.attributeName !== 'style' && r.attributeName !== 'class')) continue;
      for (let n = r.target; n && n !== s.el; n = n.parentNode) if (s.observed.has(n)) { s.written.add(n); break; }
    }
  }
  function layoutBoxes(el) {
    if (!el) return [];
    return getComputedStyle(el).display === 'contents' ? [...el.children].flatMap(layoutBoxes) : [el];
  }
  function observe(s, hasPass) {
    const fixed = (s.snapshot.fixed ?? []).flatMap(item => item.roots.flatMap(id => layoutBoxes(views.get(id))));
    const elements = new Set([s.el, s.port, ...s.rows.map(r => r.el), ...fixed]);
    for (const el of s.observed.keys()) if (!elements.has(el)) { s.observer.unobserve(el); s.observed.delete(el); s.written.delete(el); }
    touch(s);
    // An underflowing self-port (`maxOffset === 0`) can grow with its own rows during `report()`; deferring
    // its baseline prevents that self-resize from replenishing `s.budget`.
    const keepPort = hasPass && (!delivering || s.el !== s.port || s.maxOffset > 0);
    for (const el of elements) {
      const seen = s.observed.has(el);
      if (!seen) s.observer.observe(el);
      else if (el !== s.el && el !== s.port && !s.written.has(el)) continue; // an untouched row's size stands, and a notification for it is external
      else if (el === s.port && keepPort) continue; // port size stands for pre-paint resize feedback; flush() refreshes it
      // The queued measurement supplies row baselines (and an already-observed nested list's or underflowing port's box).
      // First observation baselines port/list for pre-paint resize feedback.
      // At the final dependent commit no pass remains: read now so its own notification cannot renew the budget.
      const deferred = hasPass && (seen || (el !== s.port && el !== s.el));
      s.observed.set(el, deferred ? null : size(el));
    }
  }
  function focusChanged() { for (const s of states.values()) enqueue(s, true); }
  // The reader's own hand, a `pointerdown` the window captures: a gesture that cancels the request under way and stops
  // its animation (LLP 1070.000 §2.5) on each list it reaches, in every port it lands in (an inner list's port is
  // inside its outer list's). A finger anywhere on the port can move it; a press counts in the list or on the port's
  // own box (its scrollbar), as a port can hold more than its list. It counts against the request under way when it
  // began, not one a handler made in answer to it: the event's time against the request's, both on the page's clock,
  // which WebKit counts in whole milliseconds (a tie is not after). A list reports it when that changes its report:
  // the first gesture against a request, or an animation it stopped. A wheel or a key is not heard: what it scrolls is
  // motion like any other, and no wheel event says whether it begins a scroll or carries a trackpad's momentum.
  function input(e) {
    for (const a of ports.values()) {
      if (!a.port.contains(e.target)) continue;
      for (const s of a.lists) {
        if (e.pointerType !== 'touch' && e.target !== a.port && !s.el.contains(e.target)) continue;
        if (e.timeStamp <= s.requestAt) continue;
        const first = s.request != null && !s.input;
        s.input = true;
        if (stopAnimation(s) || first) enqueue(s, true);
      }
    }
  }
  function pointerDown(event) {
    if (interaction?.lease) return; // Terminal source still owns the single slot.
    interaction = { element: event.target, pointer: event.pointerId };
    focusChanged();
  }
  function pointerUp(event) {
    if (event.pointerId !== interaction?.pointer || interaction?.lease) return;
    // A child-to-ancestor capture transfer keeps the same contact and row pin.
    if (event.type === 'lostpointercapture'
        && event.composedPath().some(node => node.hasPointerCapture?.(event.pointerId))) return;
    interaction = null; focusChanged();
  }
  root.addEventListener('focusin', focusChanged, true);
  root.addEventListener('focusout', focusChanged, true);
  root.addEventListener('pointerdown', pointerDown, true);
  for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) doc.addEventListener(name, pointerUp);
  doc.defaultView?.addEventListener('pointerdown', input, { capture: true, passive: true });
  const api = {
    scrollPending() {
      for (const s of states.values()) {
        if (!s.valid || !s.el.isConnected || !s.el.getClientRects().length) continue;
        if (readScroll(s)) enqueue(s, true);
        if (s.reportedMoving && !s.activity.moving) enqueue(s, true);
        if (s.activity.moving || s.reportedMoving || s.positionEventPending) return true;
      }
      return false;
    },
    releaseInteraction(pointer) { pointerUp({pointerId:pointer}); },
    reporting() { return delivering; },
    reorderContact(element,pointer) { pointerDown({target:element,pointerId:pointer}); },
    reorderMapping(view,y) {
      const s=states.get(view); if(!s?.valid||s.axis!=='y'||portOf(s.el,s.axis)!==s.port)return null;
      if(readScroll(s))enqueue(s,true);
      enqueue(s);
      if (!delivering) {
        flush(true);
        // The keys lift in the task that made their contact, so the contact's pin is reported here: each release
        // it waits for, then the pin, none counted among the frame's shared reports. A pass that sends nothing
        // ends it, as the pass after a refused release does.
        for (let n = 0; n < 3; n++) {
          const pin = desired(s)[1], sent = reported;
          if (pin == null || s.lastFacts?.interaction_view === pin) break;
          flush(true, [...states.values()].find(retiring) ?? s, true);
          if (reported === sent) break;
        }
      }
      const g=geometry(s),f=s.lastFacts,p=viewport(s.port,AXES.y);
      if(!g||!f||f.offset!==Math.max(-g.padding[0],g.raw)||f.port_cross!==g.portCross||f.port_main!==g.portMain
        ||f.cross!==g.cross||BigInt(f.scroll_sequence)!==s.sequence)return undefined;
      const slack = s.el.firstElementChild?.hasAttribute('data-exact-list-slack') ? s.el.firstElementChild.offsetHeight : 0;
      return {revision:s.snapshot.revision,scrollSequence:String(s.sequence),scrollTop:f.offset,
        portWidth:g.portCross,portHeight:g.portMain,rowWidth:g.cross,totalExtent:s.snapshot.totalExtent,
        contentY:y-p.start+g.raw-slack,raw:g.raw,port:s.port,portTop:p.start};
    },
    retainInteraction(element, pointer) {
      if (interaction?.lease || interaction?.pointer !== pointer) return null;
      for (const state of states.values()) {
        const view = liveView(state, element), wrapper = state.rows.find(r => r.el.contains(element))?.el;
        if (view == null || !wrapper || state.lastFacts?.interaction_view !== view) continue;
        const lease = Object.freeze({ state, wrapper, view });
        interaction = { element, pointer, lease }; return lease;
      }
      return null;
    },
    releaseRetainedInteraction(lease) {
      if (!lease || interaction?.lease !== lease) return false;
      interaction = null; focusChanged(); return true;
    },
    transferRetainedInteraction(lease, element, pointer) {
      // A descendant -> wrapper -> descendant handoff keeps the SAME row in
      // the existing slot. A null-pin report between these would unmount it.
      if (!lease || interaction?.lease !== lease || delivering || reportsLeft <= 0) return null;
      const s=lease.state,view=liveView(s,element),g=geometry(s),old=s.lastFacts;
      if (!states.has(s.snapshot.view)||!lease.wrapper.isConnected||!lease.wrapper.contains(element)||view==null
        ||!g||old?.interaction_view!==lease.view||old.offset!==Math.max(-g.padding[0],g.raw)
        ||old.port_cross!==g.portCross||old.port_main!==g.portMain||old.cross!==g.cross
        ||s.port[AXES[s.axis].offset]!==s.offset) return null;
      const facts={...old,revision:s.snapshot.revision,interaction_view:view,measurements:(s.snapshot.fixed ?? []).map(item => ({view:item.view,epoch:item.epoch,size:item.size}))};
      const bytes=collectionBytes(facts);reportsLeft--;delivering=true;let accepted;
      try { accepted=report(bytes,facts)!==false; } finally { delivering=false; }
      if(!accepted)return null;
      const next=Object.freeze({state:s,wrapper:lease.wrapper,view});
      interaction={element,pointer,lease:next};s.lastFacts=facts;s.signature=null;enqueue(s,true);
      return next;
    },
    // A full O(W) snapshot list, after all ordinary extent/children ops. No DOM
    // mutation is deferred with feedback; corrections happen before this paint.
    commit(snapshots) {
      lastSnapshots = snapshots;
      const active = new Set(snapshots.map(s => s.view));
      const fresh = new Set();
      for (const s of states.values()) if (!active.has(s.snapshot.view)) detach(s);
      for (const snapshot of snapshots) {
        const el = views.get(snapshot.view);
        if (!el?.isConnected) continue;
        const axis = snapshot.axis === 'x' ? 'x' : 'y';
        let s = states.get(snapshot.view);
        // A known list keeps its port: finding it again walks computed styles inside the commit, where every read
        // forces a style pass; the next report checks it (LLP 1071.001 A3).
        const port = s && s.el === el && s.axis === axis ? s.port : portOf(el, axis);
        if (s && (s.el !== el || s.port !== port || s.axis !== axis)) { detach(s); s = null; }
        if (s && BigInt(snapshot.revision) < BigInt(s.snapshot.revision)) continue;
        if (!s) {
          // The port's `scroll` and `scrollend` fire at the document for the viewport, at the port for an element
          // (CSSOM View, "run the scroll steps")
          s = { el, port, eventTarget: port === doc.scrollingElement ? doc : port, axis, snapshot, rows: [], valid: false, observed: new Map(), written: new Set(), mutations: new MutationObserver(() => {}), budget: 2, travel: null, perRow: null, lastRows: 1, jump: null,
            sequence: BigInt(snapshot.scrollSequence), offset: scrollOffset(port, axis),
            dimensions: null, signature: null, lastFacts: null, actOrigin: null, corrected: null, anchor: el.style.overflowAnchor, requestAt: -Infinity };
          // A smooth correction's ticks are never sampled as travel.
          s.activity = activity(s);
          s.scrolled = () => { const own = hostMoves(s), changed = readScroll(s, true); if (!own) sample(s); if (changed || s.animating != null) enqueue(s, true); };
          s.observer = new ResizeObserver(entries => {
            let changed = false, resizedPort = false, pending = false;
            for (const { target } of entries) {
              const next = size(target);
              if (s.observed.has(target) && s.observed.get(target) !== next) {
                if (s.observed.get(target) === null) pending = true;
                else changed = true;
                if (target === s.port) resizedPort = true;
              }
              if (s.observed.has(target)) s.observed.set(target, next);
            }
            if (changed) {
              enqueue(s, true);
              // Port growth can expose a spacer before the next rAF. Spend the
              // remaining shared report budget now, after layout/before paint.
              // Keep the queued frame: it replenishes the budget once and
              // handles any deferred work. Own row resizes cannot spin here.
              if (resizedPort && !delivering) flush(true);
            } else if (pending) enqueue(s); // Coalesce an own notification, never replenish.
          });
          s.eventTarget.addEventListener('scroll', s.scrolled, { passive: true });
          s.mutations.observe(el, { subtree: true, childList: true, attributes: true, characterData: true });
          // A scroll event acknowledged before any reader's handler (capture runs
          // first at the target), so a jump that handler makes stays owed; only
          // the port's own (a descendant's passes through capture too).
          s.acked = e => { if (e.target !== s.eventTarget) return; s.owesScroll = s.positionEventPending = false; scrollsFired++; };
          s.eventTarget.addEventListener('scroll', s.acked, { passive: true, capture: true });
          states.set(snapshot.view, s);
        }
        // A new wrapper/epoch is new measurement work, including membership
        // committed by an edge action during delivery. Give it a bounded pass
        // on the next callback; revision/height-only refinements keep their cap.
        const epochs = new Map(s.rows.map(row => [row.view, row.epoch]));
        const freshRows = snapshot.rows.some(row => epochs.get(row.view) !== row.epoch);
        const newRequest = snapshot.lastRequest !== s.snapshot.lastRequest;
        s.snapshot = snapshot;
        for (const [side, fixed] of (snapshot.fixed ?? []).entries()) for (const id of fixed.roots) {
          // The list's child that holds the root: its item shell, or the root itself.
          const root = views.get(id), shell = [root, root?.parentElement].find(el => el?.hasAttribute('data-exact-list-item'));
          if (!root) continue;
          (shell ?? root).$collectionFixed = side ? 'trail' : 'lead';
          shell?.setAttribute('role', 'presentation');
        }
        s.sequence = s.sequence > BigInt(snapshot.scrollSequence) ? s.sequence : BigInt(snapshot.scrollSequence);
        for (const row of s.rows) if (row.el) rowOwners.delete(row.el);
        s.rows = snapshot.rows.map(row => ({ ...row, el: views.get(row.view) }));
        // A partially attached batch is not valid geometry; retry only when a
        // later commit has all wrappers, never by spinning an animation frame.
        s.valid = s.rows.every(row => row.el && el.contains(row.el));
        if (!s.valid) { if (retiring(s)) enqueue(s, !delivering); else dirty.delete(s); continue; }
        for (const row of s.rows) rowOwners.set(row.el, s);
        if (el.style.overflowAnchor !== 'none') el.style.overflowAnchor = 'none';
        const correction = snapshot.correction;
        const requestChanged = snapshot.request !== s.request;
        const startingSeek = snapshot.seeking === true && !s.seeking;
        const nextAuthored = snapshot.seeking === true && !(requestChanged ? false : s.input);
        const mayCorrect = !!correction && s.corrected !== snapshot.revision && (
          (Number.isFinite(correction.from) && BigInt(correction.scrollSequence) >= (s.jumpedAt ?? 0n))
          || (!Number.isFinite(correction.from) && Number.isFinite(correction.offset)
              && (BigInt(correction.scrollSequence) === s.sequence || nextAuthored))
        );
        // Only read scroll geometry inside a commit when a correction, request transition, or active
        // animation needs it before paint; otherwise `flush()` reads it once with clean layout (#3088).
        if (mayCorrect || requestChanged || startingSeek || s.animating != null) readScroll(s);
        // Even an already aligned reveal takes over the port from a smooth scrollBy.
        if (newRequest) stopRelative(s.activity);
        // A gesture counts against the request it began after: a new one starts with none. A request that ends or is
        // replaced takes its animation with it, stopped where it is (LLP 1070.000 §2.5), as CSSOM View's next scroll
        // aborts a smooth one; a newer request is admitted from the report that follows.
        if (requestChanged) { s.input = false; stopAnimation(s); s.requestAt = performance.now(); }
        s.request = snapshot.request; s.seeking = snapshot.seeking === true;
        // An anchor's correction (`from`) is relative: the rows before the
        // anchor moved by `offset - from` in this commit, so the port moves
        // with them before it paints, whatever was scrolled since the report
        // (a fling's frames). Once: a later revision with the same anchor's
        // correction owes only what it adds.
        // Not one from before an authored jump or a resize (`jumpedAt`); a
        // port this commit resizes is not the reader moving, so it still
        // lands (feed F14: posts put above the reader as a pull-to-refresh
        // zone closes).
        if (correction && Number.isFinite(correction.from) && s.corrected !== snapshot.revision
            && BigInt(correction.scrollSequence) >= (s.jumpedAt ?? 0n)) {
          const g = geometry(s), name = AXES[axis].offset;
          const read = port[name], max = s.maxOffset ?? Math.max(0, port[AXES[axis].scrollSize] - port[AXES[axis].client]);
          const overscrolling = read < -0.5 || read > max + 0.5;
          // H4: a row list moving under the user's hand is not corrected; a vertical one shifts with its rows
          // except while Safari owns an elastic rubber-band bounce past either end
          const moving = (axis === 'x' && (velocity(s) !== 0 || s.activity.moving)) || overscrolling;
          if (g && !moving) {
            s.corrected = snapshot.revision;
            const last = s.shifted;
            const done = last && last.scrollSequence === correction.scrollSequence && last.from === correction.from ? last.offset : correction.from;
            s.shifted = correction;
            if (correction.offset !== done && s.animating != null) {
              // Under a smooth correction's animation the rows moved: where
              // it lands moves with them, and the animation goes on.
              s.owed = (s.owed ?? s.animating) + correction.offset - done;
            } else if (correction.offset !== done) {
              // From where the port was: rows leaving above a deep offset
              // shrink the extent first, and the browser's clamp to it is
              // not where the reader is (scrollChanged's `s.clamp`).
              // The read-back offset, or where the last correction put it while the port still reads
              // just what the browser made of that: anything that moved it since (the reader, a jump,
              // an authored offset) is the base instead.
              const base = s.exact && s.exact.read === read ? s.exact.at : read;
              const was = s.clamp?.at === read ? s.clamp.from : base;
              s.clamp = s.clampAt = null;
              const before = read, target = was + correction.offset - done;
              place(s, target, false);
              const at = port[name];
              s.offset = at; // consume the programmatic scroll echo
              noteClamp(s, g, target, at);
              // Not the reader's travel: its velocity reads on from here (by what the browser moved,
              // never a residual `s.exact` carries).
              if (s.travel) s.travel.at += at - before;
            }
          }
        } else
        // A correction planned at the port's current sequence lands though this commit resized the port (not reported
        // yet, so the sequence has not moved past it): that is not the reader moving, and the browser clamps it to the
        // new port, as on Apple and Linux (a sent message's end-follow as the composer shrinks back). A
        // request's correction is authored and lands whatever the port did since (LLP 1070.000 §2.6): the browser's
        // clamps and scroll anchoring since the runner's last report don't void it.
        if (correction && s.corrected !== snapshot.revision
            && (BigInt(correction.scrollSequence) === s.sequence || authored(s))
            && Number.isFinite(correction.offset)) {
          const g = geometry(s), name = AXES[axis].offset;
          const read = port[name], max = s.maxOffset ?? Math.max(0, port[AXES[axis].scrollSize] - port[AXES[axis].client]);
          const overscrolling = read < -0.5 || read > max + 0.5;
          // Non-authored absolute corrections never interrupt an active user scroll or elastic rubber band
          const moving = !authored(s) && (s.activity.moving || velocity(s) !== 0 || overscrolling);
          if (g && !moving) {
            s.corrected = snapshot.revision;
            // Relative conversion also handles a list below siblings in its port.
            const to = port[name] + correction.offset - g.raw;
            s.clamp = s.clampAt = null;
            // Smooth where the browser says where it lands (`scrollend`); without it, at once
            if (correction.smooth === true && !agent && 'onscrollend' in port) animate(s, to);
            else {
              stopAnimation(s);
              place(s, to, false);
              const at = port[name];
              s.offset = at; // consume the programmatic scroll echo
              noteClamp(s, g, to, at);
            }
            s.travel = null; // a correction is not the reader's travel (LLP 1070.000 §2.5)
          }
        }
        const stimulus = !delivering || freshRows || snapshot.pending === true;
        observe(s, stimulus || s.budget > 0);
        // A reply that left rows unbuilt owes the next slice a report.
        enqueue(s, stimulus);
        if (freshRows) fresh.add(s);
      }
      // Measure new rows before paint, including during scrolling, so scroll
      // events read measured geometry and rows mounted above the anchor never
      // paint unmeasured. Allow one fill-capable early report per list when
      // the frame's time slice permits, then finish with measure-only
      // (`limit: 0`) reports so the final pass measures what was mounted
      // without mounting another unmeasured optional row. Bound total
      // measure-only follow-ups so feedback cannot postpone paint forever.
      if (fresh.size) {
        // The last frame's time names the frame these reports come before;
        // a frame's flush renews them too, where there is no timeline.
        const at = doc.timeline?.currentTime ?? null;
        if (early.frame !== at) early = { frame: at, left: 4, measures: 24, lists: new Map() };
        if (!delivering) { early.left += 2 * fresh.size; early.measures += 4 * fresh.size; }
        queueMicrotask(() => {
          for (const s of fresh) {
            const n = early.lists.get(s) ?? 0;
            if (delivering || states.get(s.snapshot.view) !== s) continue;
            const measureOnly = n >= 1 || early.left <= 1 || (lastFrame !== null && deadline - now() <= 0);
            if (measureOnly) {
              if (n >= 6 || early.measures <= 0) continue;
              early.lists.set(s, n + 1);
              early.measures--;
              if (early.left > 0) early.left--;
              flush(true, s, true, true);
            } else {
              early.lists.set(s, n + 1); early.left--;
              flush(true, s, true, false);
            }
          }
        });
      }
      if (!dirty.size && frame !== null && !delivering) { cancelFrame(frame); frame = null; }
    },
    // After a commit that changed no snapshot: a list whose padding changed
    // and nothing the browser observes (a border-box list keeps its size)
    // reports it, so the runner's end follows (LLP 1010 §6.9).
    restyled() {
      for (const s of states.values()) {
        const f = s.lastFacts, A = AXES[s.axis];
        if (!f || !s.valid || !s.el.isConnected) continue;
        touch(s); // a row this commit wrote inside is read at the next pass, which its own notification asks for
        const css = getComputedStyle(s.el);
        if (s.snapshot.fixed?.length || number(css[A.padStart]) !== f.padding[0] || number(css[A.padEnd]) !== f.padding[1]) enqueue(s, true);
      }
    },
    // Lists that kept the extent their update gave up through the tree update (the JS target's list.js `hold`), which
    // let it go (`release`) before anything else reads layout: each port is read with it, where a move is the
    // reader's as at every read, and without it, where a move back to the end is the browser's clamp to the shorter
    // list. Recorded as one (`scrollChanged`'s `s.clamp`), a correction lands from where the port was though a later
    // write in the commit lengthens the list again, and an absolute one keeps its sequence.
    releasing(views, release) {
      const held = views.map(view => states.get(view)).filter(s => s?.el.isConnected);
      for (const s of held) readScroll(s);
      release();
      for (const s of held) readScroll(s);
    },
    // An authored offset on a collection (glue.js): on the list's own axis
    // (`scrollTop` for y, `scrollLeft` for x) its rows are built at the
    // target, then the port moves, in this task (LLP 1050.000 §6); the other
    // axis is a plain assignment.
    jump(view, at, name = 'scrollTop') {
      const s = states.get(view);
      if (s && s.port === s.el && AXES[s.axis].offset === name) jumpTo(s, at);
      else { const el = views.get(view); if (el) el[name] = at; }
    },
    // The next action or reveal needs the port the authored scroll reached.
    // The browser's scrollBy already superseded any smooth write to it.
    reportRelativeScroll(port, x, y) {
      const activity = ports.get(port);
      if (!activity) return;
      if ((x || y) && getComputedStyle(port === doc.scrollingElement ? doc.documentElement : port).scrollBehavior === 'smooth') noteRelative(activity);
      else clearRelative(activity);
      const changed = [];
      for (const s of activity.lists) {
        const at = scrollOffset(port, s.axis), moved = at !== s.offset;
        if (!moved && !authored(s) && s.animating == null) continue;
        if (moved) activity.ownEnd = true;
        s.animating = s.owed = s.stoppedIn = s.travel = null;
        s.exact = s.clamp = s.clampAt = null;
        s.offset = at;
        s.jumpedAt = ++s.sequence;
        if (s.seeking) s.input = true;
        enqueue(s, true);
        changed.push(s);
      }
      if (!delivering) for (const s of changed) flush(true, s, true, true);
    },
    // The agent's `clock settle` (LLP 1070 G3): report every list until a
    // round sends nothing, reading layout now rather than waiting for the
    // frames a real page would have run, so what shows is built and
    // measured when the agent reads it. Bounded, like the native pumps'.
    settle() {
      settling = true;
      // The agent's settle ends the reader's motion (agent-input.js `glidesSettled` has seen the page's scrolls go
      // quiet): a request that waits for it lands here, and motion after it is new
      for (const a of ports.values()) ended(a);
      try { for (let round = 0; round < 8; round++) {
        const before = reported;
        reportsLeft = 4 * Math.max(1, states.size);
        for (const s of states.values()) enqueue(s, true);
        if (!delivering) flush(true);
        if (reported === before) break;
      } } finally { settling = false; }
    },
    // Lists whose offset this moved and whose `scroll` event the browser
    // hasn't fired yet: it fires at a rendering step, and a reader's handler
    // (an author's `scroll=`, its ScrollEvent) runs then, so the agent's
    // settle waits for those frames before it says settled.
    owedScrolls() {
      let n = 0;
      for (const s of states.values()) if (s.owesScroll) n++;
      return n;
    },
    scrollsFired: () => scrollsFired,
    // Waits, up to `frames` frames, while scrolls are owed: `fired`, any
    // event delivered meanwhile (its handler's work wants a round), and what
    // is still `owed` when the frames ran out (not settled).
    async fireOwedScrolls(frames = 8) {
      const before = scrollsFired;
      for (let f = 0; f < frames && this.owedScrolls(); f++) await new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
      return { fired: scrollsFired > before, owed: this.owedScrolls() };
    },
    dataReady() {
      // A refused pre-activation action stays armed. Retry unchanged geometry
      // once after activation, retaining pin reservations until acceptance.
      for (const s of states.values()) { s.signature = null; enqueue(s, true); }
    },
    reset() {
      for (const s of states.values()) detach(s);
      if (frame !== null) cancelFrame(frame);
      frame = null; interaction = null;
    },
    dispose() {
      this.reset();
      root.removeEventListener('focusin', focusChanged, true);
      root.removeEventListener('focusout', focusChanged, true);
      root.removeEventListener('pointerdown', pointerDown, true);
      for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) doc.removeEventListener(name, pointerUp);
      doc.defaultView?.removeEventListener('pointerdown', input, { capture: true });
    },
  };
  return api;
}

if (globalThis.exact) globalThis.exact.collectionGlue = { collectionBytes, applyCollectionFeedback, collectionController };
