// The web's drag tracker (documents-glue.js `hearDrags`; LLP 1094.001 D2): a drop waiting for its files holds a
// newer enter at the taker. A newer leave cancels the held enter, and a newer drop hears its enter first.
import { expect, test } from 'bun:test';

/** The tracker over one zone that hears drags while `allowed()`, with the document's drag events in hand. */
async function tracker(allowed = () => true) {
  const listeners = {}, heard = [], before = { document: globalThis.document, exact: globalThis.exact };
  const zone = { parentNode: null, isConnected: true, exactDrop: { allowed } };
  globalThis.document = { addEventListener: (type, listener) => { listeners[type] = listener; }, elementFromPoint: () => zone };
  globalThis.exact = {};
  await import(`./documents-glue.js?drags=${Date.now()}${Math.random()}`);
  for (const kind of ['dragenter', 'dragleave']) globalThis.exact.documents.hearDrags(zone, kind, allowed, () => heard.push(kind));
  const event = (target) => ({ target, clientX: 10, clientY: 20, dataTransfer: { types: ['Files'] } });
  const send = (type, target) => { const e = event(target); listeners[type](e); return e; };
  return { zone, heard, send, done: () => Object.assign(globalThis, before) };
}

test('a drop that waits holds a newer drag\'s enter at its nodes until it lands', async () => {
  const { zone, heard, send, done } = await tracker();
  try {
    send('dragenter', zone);
    const first = send('drop', zone);
    first.exactTaken = true;
    first.exactWaits();
    send('dragenter', zone);
    expect(heard).toEqual(['dragenter']);
    first.exactLands();
    expect(heard).toEqual(['dragenter', 'dragenter']);
  } finally { done(); }
});

test('a newer drag that leaves while the drop waits is neither entered nor left', async () => {
  const { zone, heard, send, done } = await tracker();
  try {
    send('dragenter', zone);
    const first = send('drop', zone);
    first.exactTaken = true;
    first.exactWaits();
    send('dragenter', zone);
    send('dragleave', zone);
    first.exactLands();
    expect(heard).toEqual(['dragenter']);
  } finally { done(); }
});

test('a newer drag that drops while the drop waits hears its enter before its drop, and once', async () => {
  const { zone, heard, send, done } = await tracker();
  try {
    send('dragenter', zone);
    const first = send('drop', zone);
    first.exactTaken = true;
    first.exactWaits();
    send('dragenter', zone);
    expect(heard).toEqual(['dragenter']);
    send('drop', zone).exactTaken = true;
    expect(heard).toEqual(['dragenter', 'dragenter']);
    first.exactLands();
    expect(heard).toEqual(['dragenter', 'dragenter']);
  } finally { done(); }
});

test('a held enter at a node the waiting drop\'s action disabled is dropped, with no leave after it', async () => {
  let allowed = true;
  const { zone, heard, send, done } = await tracker(() => allowed);
  try {
    send('dragenter', zone);
    const first = send('drop', zone);
    first.exactTaken = true;
    first.exactWaits();
    send('dragenter', zone);
    allowed = false;
    first.exactLands();
    send('dragleave', zone);
    expect(heard).toEqual(['dragenter']);
  } finally { done(); }
});

/** The tracker over one zone that hears `dragover` and takes drops (LLP 1094.000 D18), with the document's drag events,
 * the frames it asks for and what the zone heard in hand; `done()` puts the globals back. */
async function hoverTracker() {
  const listeners = {}, heard = [], frames = new Map(), before = { document: globalThis.document, exact: globalThis.exact, requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame };
  let rect = { left: 0, top: 0 }, next = 1;
  const zone = { parentNode: null, isConnected: true, getBoundingClientRect: () => rect, exactDrop: { allowed: () => true } };
  globalThis.document = { addEventListener: (type, listener) => { listeners[type] = listener; }, elementFromPoint: () => zone };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = (f) => { frames.set(next, f); return next++; };
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  await import(`./documents-glue.js?hover=${Date.now()}${Math.random()}`);
  // As a binding does: the record at the zone's current place, taken before any handler of the step runs
  const capture = (e) => `${e.clientX - rect.left},${e.clientY - rect.top}`;
  for (const kind of ['dragover']) globalThis.exact.documents.hearDrags(zone, kind, () => true, (e) => heard.push(`${e.clientX},${e.clientY},${e.exactAnswer}`), capture);
  const event = (target, x, y, extra = {}) => ({ target, clientX: x, clientY: y, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, dataTransfer: { types: ['Files'], effectAllowed: 'all' }, ...extra });
  const send = (type, target, x = 10, y = 20, extra) => { const e = event(target, x, y, extra); listeners[type](e); return e; };
  const frame = () => { const due = [...frames.values()]; frames.clear(); for (const f of due) f(); };
  const done = () => Object.assign(globalThis, before);
  return { zone, heard, send, frame, frames, done, move: (to) => { rect = to; } };
}

test('a zone hears where a drag is at the next frame, once for each change, with its answer', async () => {
  const { zone, heard, send, frame, done, move } = await hoverTracker();
  try {
    send('dragenter', zone, 10, 20);
    expect(heard).toEqual([]);
    frame();
    expect(heard).toEqual(['10,20,copy']);
    // Nothing changed: the next frame sends nothing
    frame();
    expect(heard).toEqual(['10,20,copy']);
    // Two native events in one frame: the latest
    send('dragover', zone, 11, 20);
    send('dragover', zone, 12, 20);
    frame();
    expect(heard).toEqual(['10,20,copy', '12,20,copy']);
    // A still drag over content that moved under it (a scroll): heard again at the frame
    move({ left: 0, top: -30 });
    frame();
    expect(heard).toEqual(['10,20,copy', '12,20,copy', '12,20,copy']);
    // A source that allows no copy: the answer is none
    send('dragover', zone, 12, 20, { dataTransfer: { types: ['Files'], effectAllowed: 'move' } });
    frame();
    expect(heard.at(-1)).toBe('12,20,none');
  } finally { done(); }
});

test('a release sends no waiting dragover, and the driver\'s probe is no drag', async () => {
  const { zone, heard, send, frame, frames, done } = await hoverTracker();
  try {
    send('dragenter', zone, 10, 20);
    send('drop', zone, 10, 20).exactTaken = true;
    expect(frames.size).toBe(0);
    frame();
    expect(heard).toEqual([]);
    // The Chrome driver's acceptance probe (agent-drag.mjs) moves nothing and asks for no frame
    send('dragover', zone, 50, 50, { exactProbe: true });
    expect(frames.size).toBe(0);
  } finally { done(); }
});

test('a drop that waits holds a newer drag\'s dragover at its nodes until it lands', async () => {
  const { zone, heard, send, frame, done } = await hoverTracker();
  try {
    send('dragenter', zone, 10, 20);
    frame();
    const first = send('drop', zone, 10, 20);
    first.exactTaken = true;
    first.exactWaits();
    send('dragenter', zone, 10, 20);
    frame();
    expect(heard).toEqual(['10,20,copy']);
    first.exactLands();
    frame();
    expect(heard).toEqual(['10,20,copy', '10,20,copy']);
  } finally { done(); }
});

/** The tracker over an outer element and an inner one inside it, each hearing `kinds` with records its binding takes at
 * its place (`rects`), with the document's drag events, the frames and the clock in hand; `done()` puts the globals
 * back. `log` lists `<element> <kind> <record> [<answer>]`. */
async function pageTracker(kinds = ['dragenter', 'dragover', 'dragleave']) {
  const listeners = {}, log = [], frames = new Map(), rects = { outer: { left: 0, top: 0 }, inner: { left: 5, top: 5 } };
  const before = { document: globalThis.document, exact: globalThis.exact, requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame, performance: globalThis.performance };
  let next = 1, now = 0, hit;
  const outer = { name: 'outer', parentNode: null, isConnected: true, allowed: true }, inner = { name: 'inner', parentNode: outer, isConnected: true, allowed: true };
  outer.contains = (el) => el === outer || el === inner;
  inner.contains = (el) => el === inner;
  hit = inner;
  globalThis.document = { addEventListener: (type, listener) => { listeners[type] = listener; }, elementFromPoint: () => hit };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = (f) => { frames.set(next, f); return next++; };
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  globalThis.performance = { now: () => now };
  await import(`./documents-glue.js?page=${Date.now()}${Math.random()}`);
  const handlers = { outer: {}, inner: {} };
  for (const el of [outer, inner]) {
    const capture = (e) => `${e.clientX - rects[el.name].left},${e.clientY - rects[el.name].top}`;
    for (const kind of kinds) {
      globalThis.exact.documents.hearDrags(el, kind, () => el.allowed, (e) => {
        log.push(`${el.name} ${kind} ${e.exactLine}${kind === 'dragover' ? ` ${e.exactAnswer}` : ''}`);
        handlers[el.name][kind]?.(e);
      }, capture);
    }
  }
  const event = (target, x, y, extra = {}) => ({ target, clientX: x, clientY: y, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, dataTransfer: { types: ['Files'], effectAllowed: 'all' }, ...extra });
  const send = (type, target, x = 10, y = 20, extra) => { const e = event(target, x, y, extra); listeners[type](e); return e; };
  const frame = () => { const due = [...frames.values()]; frames.clear(); for (const f of due) f(); };
  const done = () => Object.assign(globalThis, before);
  return { outer, inner, log, rects, handlers, send, frame, frames, done, at: (el) => { hit = el; }, wait: (ms) => { now += ms; } };
}

test('every element hears the record taken before any handler of the frame ran', async () => {
  const { outer, inner, log, rects, handlers, send, frame, done } = await pageTracker(['dragover']);
  try {
    send('dragenter', inner, 10, 20);
    // The inner element's action moves its ancestor: the ancestor still hears where the drag was over it at the frame
    handlers.inner.dragover = () => { rects.outer = { left: -30, top: 0 }; };
    frame();
    expect(log).toEqual(['inner dragover 5,15 none', 'outer dragover 10,20 none']);
    // At the next frame the ancestor's own record changed with the move, and the inner one's did not
    handlers.inner.dragover = undefined;
    frame();
    expect(log.slice(2)).toEqual(['outer dragover 40,20 none']);
  } finally { done(); }
});

test('a drop nothing takes holds a newer drag\'s enter until its own leave has gone out', async () => {
  const { inner, log, send, done } = await pageTracker(['dragenter', 'dragleave']);
  try {
    send('dragenter', inner, 10, 20);
    send('drop', inner, 10, 20);
    // The newer drag comes over the element before the drop's deferred leave
    send('dragenter', inner, 12, 20);
    expect(log).toEqual(['inner dragenter 5,15', 'outer dragenter 10,20']);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(log.slice(2)).toEqual(['inner dragleave 5,15', 'outer dragleave 10,20', 'inner dragenter 7,15', 'outer dragenter 12,20']);
  } finally { done(); }
});

test('a release takes its target and every record before any crossing handler runs', async () => {
  const { outer, inner, log, rects, handlers, send, done } = await pageTracker(['dragenter', 'dragleave']);
  try {
    inner.exactDrop = { allowed: () => inner.allowed, capture: (e) => `${e.clientX - rects.inner.left},${e.clientY - rects.inner.top}` };
    send('dragenter', outer, 10, 20);
    // The release lands on the inner element, whose enter moves both elements: each still hears where it was
    handlers.inner.dragenter = () => { rects.inner = { left: 50, top: 50 }; rects.outer = { left: 50, top: 50 }; };
    const drop = send('drop', inner, 10, 20);
    expect(log).toEqual(['outer dragenter 10,20', 'inner dragenter 5,15']);
    expect(drop.exactDropAt).toEqual({ el: inner, line: '5,15' });
    drop.exactTaken = true;
    drop.exactRelease();
    expect(log.slice(2)).toEqual(['outer dragleave 10,20']);
  } finally { done(); }
});

test('a lost exit ends the hover a second after the last native event, and the next event brings it back', async () => {
  const { inner, log, send, frame, frames, done, wait } = await pageTracker(['dragover', 'dragleave']);
  try {
    send('dragenter', inner, 10, 20);
    frame();
    expect(log).toEqual(['inner dragover 5,15 none', 'outer dragover 10,20 none']);
    // The element the drag entered is removed: the browser's leave at it reaches no listener here
    inner.isConnected = false;
    wait(500);
    frame();
    expect(frames.size).toBe(1);
    wait(600);
    frame();
    expect(log.slice(2)).toEqual(['outer dragleave 10,20']);
    expect(frames.size).toBe(0);
    // The drag was still there after all: its next native event finds the chain again
    inner.isConnected = true;
    send('dragover', inner, 10, 20);
    expect(log.slice(3)).toEqual([]);
    frame();
    expect(log.slice(3)).toEqual(['inner dragover 5,15 none', 'outer dragover 10,20 none']);
  } finally { done(); }
});

test('a point no element is under sends nothing, and the frames go on', async () => {
  const { inner, log, send, frame, frames, done, at } = await pageTracker(['dragover']);
  try {
    send('dragenter', inner, 10, 20);
    at(null);
    frame();
    expect(log).toEqual([]);
    expect(frames.size).toBe(1);
    at(inner);
    frame();
    expect(log).toEqual(['inner dragover 5,15 none', 'outer dragover 10,20 none']);
  } finally { done(); }
});

test('no frame is asked for once no element on the page hears dragover', async () => {
  const { outer, inner, send, frames, done } = await pageTracker(['dragover']);
  try {
    outer.isConnected = inner.isConnected = false;
    send('dragenter', inner, 10, 20);
    expect(frames.size).toBe(0);
  } finally { done(); }
});

test('the agent\'s drop runs no frame between its move and its release', async () => {
  const { inner, log, send, frame, frames, done } = await pageTracker(['dragover']);
  try {
    globalThis.exact.documents.releasing(true);
    send('dragenter', inner, 10, 20);
    send('dragover', inner, 10, 20);
    expect(frames.size).toBe(0);
    send('drop', inner, 10, 20);
    frame();
    expect(log).toEqual([]);
    // The next drag is followed again
    send('dragenter', inner, 10, 20);
    expect(frames.size).toBe(1);
  } finally { done(); }
});

test('an inner action that disables its ancestor stops the ancestor\'s dragover', async () => {
  const { outer, inner, log, handlers, send, frame, done } = await pageTracker(['dragover']);
  try {
    send('dragenter', inner, 10, 20);
    handlers.inner.dragover = () => { outer.allowed = false; };
    frame();
    expect(log).toEqual(['inner dragover 5,15 none']);
  } finally { done(); }
});

test('a frame takes its enters\' records and its dragover records before any of its handlers runs', async () => {
  const { outer, inner, log, rects, handlers, send, frame, done, at } = await pageTracker(['dragenter', 'dragover']);
  try {
    at(outer);
    send('dragenter', outer, 10, 20);
    frame();
    // Content moved the inner element under the still drag: its enter moves it again, which is the next frame's
    at(inner);
    handlers.inner.dragenter = () => { rects.inner = { left: 5, top: -25 }; };
    frame();
    expect(log.slice(-2)).toEqual(['inner dragenter 5,15', 'inner dragover 5,15 none']);
    frame();
    expect(log.slice(-1)).toEqual(['inner dragover 5,45 none']);
  } finally { done(); }
});

test('a point no element is under empties the chain, and the drag found again starts new visits', async () => {
  const { inner, log, send, frame, done, at } = await pageTracker(['dragenter', 'dragover', 'dragleave']);
  try {
    send('dragenter', inner, 10, 20);
    frame();
    const before = log.length;
    at(null);
    frame();
    expect(log.slice(before)).toEqual(['inner dragleave 5,15', 'outer dragleave 10,20']);
    at(inner);
    frame();
    expect(log.slice(before + 2)).toEqual(['inner dragenter 5,15', 'outer dragenter 10,20', 'inner dragover 5,15 none', 'outer dragover 10,20 none']);
  } finally { done(); }
});

test('the first element to hear dragover during a drag starts the frames', async () => {
  const { inner, outer, send, frames, done } = await pageTracker(['dragenter']);
  try {
    send('dragenter', inner, 10, 20);
    expect(frames.size).toBe(0);
    globalThis.exact.documents.hearDrags(outer, 'dragover', () => true, () => {}, () => '');
    expect(frames.size).toBe(1);
  } finally { done(); }
});

test('a newer drag that moved off a node while it was held hears no enter there when the drop lands', async () => {
  const { outer, inner, log, send, done, at } = await pageTracker(['dragenter', 'dragleave']);
  try {
    inner.exactDrop = { allowed: () => inner.allowed, capture: inner.exactDrags.capture };
    send('dragenter', inner, 10, 20);
    const first = send('drop', inner, 10, 20);
    first.exactTaken = true;
    first.exactWaits();
    first.exactRelease();
    expect(log).toEqual(['inner dragenter 5,15', 'outer dragenter 10,20', 'outer dragleave 10,20']);
    send('dragenter', inner, 10, 20);
    expect(log.slice(3)).toEqual(['outer dragenter 10,20']);
    // Content moved under the newer drag: the inner element is no longer under its point when the drop lands
    at(outer);
    first.exactLands();
    expect(log.slice(3)).toEqual(['outer dragenter 10,20']);
  } finally { done(); }
});

test('a failed drop leaves only its taker, with the release record', async () => {
  const { inner, log, rects, handlers, send, done } = await pageTracker(['dragenter', 'dragleave']);
  try {
    inner.exactDrop = { allowed: () => true, capture: inner.exactDrags.capture };
    handlers.outer.dragleave = () => { rects.inner = { left: 50, top: 50 }; };
    send('dragenter', inner, 10, 20);
    const drop = send('drop', inner, 10, 20);
    drop.exactTaken = true;
    drop.exactWaits();
    drop.exactRelease();
    expect(drop.exactDropAt).toEqual({ el: inner, line: '5,15' });
    expect(log.slice(2)).toEqual(['outer dragleave 10,20']);
    drop.exactLeave();
    drop.exactLeave();
    expect(log.slice(3)).toEqual(['inner dragleave 5,15']);
  } finally { done(); }
});

test('the agent\'s held drag outlasts the native silence, and its release holds the frames until the driver ends it', async () => {
  const { inner, log, send, frame, frames, done, wait } = await pageTracker(['dragover', 'dragleave']);
  try {
    globalThis.exact.documents.holds(true);
    send('dragenter', inner, 10, 20);
    frame();
    inner.isConnected = false;
    wait(5000);
    frame();
    expect(log).toEqual(['inner dragover 5,15 none', 'outer dragover 10,20 none'], 'held: no lost exit');
    globalThis.exact.documents.holds(false);
    inner.isConnected = true;
    globalThis.exact.documents.releasing(true);
    send('dragover', inner, 12, 20);
    wait(5000);
    send('dragover', inner, 12, 20);
    expect(frames.size).toBe(0);
    // The driver's release came to nothing (no drop, no leave): ending the hold asks for the frame at once
    globalThis.exact.documents.releasing(false);
    expect(frames.size).toBe(1);
  } finally { done(); }
});

test('a release Chrome refused ends the hover at the driver\'s word, and no frame follows', async () => {
  const { inner, log, send, frame, frames, done } = await pageTracker(['dragover', 'dragleave']);
  try {
    send('dragenter', inner, 10, 20);
    frame();
    globalThis.exact.documents.releasing(true);
    globalThis.exact.documents.endHover();
    globalThis.exact.documents.releasing(false);
    expect(log.slice(2)).toEqual(['inner dragleave 5,15', 'outer dragleave 10,20']);
    expect(frames.size).toBe(0);
  } finally { done(); }
});

test('a drop that lands while the newer drag is over no element opens no held visit', async () => {
  const { inner, log, send, done, at } = await pageTracker(['dragenter', 'dragleave']);
  try {
    inner.exactDrop = { allowed: () => inner.allowed, capture: inner.exactDrags.capture };
    send('dragenter', inner, 10, 20);
    const first = send('drop', inner, 10, 20);
    first.exactTaken = true;
    first.exactWaits();
    first.exactRelease();
    send('dragenter', inner, 10, 20);
    at(null);
    first.exactLands();
    expect(log).toEqual([
      'inner dragenter 5,15', 'outer dragenter 10,20', 'outer dragleave 10,20',
      'outer dragenter 10,20', 'outer dragleave 10,20',
    ]);
  } finally { done(); }
});

test('an enter an earlier enter made refuse goes nowhere and owes no leave', async () => {
  const { outer, inner, log, handlers, send, done } = await pageTracker(['dragenter', 'dragleave']);
  try {
    handlers.inner.dragenter = () => { outer.allowed = false; };
    send('dragenter', inner, 10, 20);
    expect(log).toEqual(['inner dragenter 5,15']);
    outer.allowed = true;
    send('dragleave', inner, 10, 20);
    expect(log).toEqual(['inner dragenter 5,15', 'inner dragleave 5,15']);
  } finally { done(); }
});

test('an element refused its enter at the release hears no leave when the drop fails', async () => {
  const { outer, inner, log, handlers, send, done } = await pageTracker(['dragenter', 'dragleave']);
  try {
    // The release comes over both: the inner element's enter makes the outer refuse, so the outer hears no enter
    inner.exactDrop = { allowed: () => inner.allowed, capture: inner.exactDrags.capture };
    handlers.inner.dragenter = () => { outer.allowed = false; };
    const drop = send('drop', inner, 10, 20);
    drop.exactTaken = true;
    expect(log).toEqual(['inner dragenter 5,15']);
    outer.allowed = true;
    drop.exactLeave();
    expect(log).toEqual(['inner dragenter 5,15', 'inner dragleave 5,15']);
  } finally { done(); }
});

test('single owner writes Copy/Forbidden/Cancel verdicts and re-evaluates Forbidden on drop after binding flip', async () => {
  const listeners = {}, log = [], frames = new Map();
  const before = { document: globalThis.document, exact: globalThis.exact, requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame };
  let next = 1;
  const makeEl = (name, attrs = {}, parent = null) => ({
    name,
    attrs,
    parentNode: parent,
    isConnected: true,
    hasAttribute(k) { return Object.hasOwn(this.attrs, k); },
    getAttribute(k) { return this.attrs[k] ?? null; },
    setAttribute(k, v) { this.attrs[k] = v; },
    removeAttribute(k) { delete this.attrs[k]; },
    contains(el) { for (let at = el; at; at = at.parentNode) if (at === this) return true; return false; },
  });
  const zone = makeEl('zone', { 'data-dropaccept': 'x-exact/landmark' });
  zone.exactDrop = { allowed: () => true, capture: () => '1,2' };
  const outside = makeEl('outside');
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => zone };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = (f) => { frames.set(next, f); return next++; };
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  await import(`./documents-glue.js?verdict=${Date.now()}${Math.random()}`);
  for (const kind of ['dragenter', 'dragleave']) {
    globalThis.exact.documents.hearDrags(zone, kind, () => true, (e) => log.push(`${kind}:${JSON.stringify(e.exactTypes)}`), () => '1,2');
  }
  const makeEv = (target, customType = 'x-exact/landmark') => ({
    target,
    clientX: 10,
    clientY: 20,
    shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
    defaultPrevented: false,
    stopped: false,
    preventDefault() { this.defaultPrevented = true; },
    stopPropagation() { this.stopped = true; },
    dataTransfer: {
      types: [customType],
      items: [{ kind: 'string', type: customType }],
      effectAllowed: 'copy',
      dropEffect: 'none',
    },
  });
  try {
    // Unclaimed target -> Cancel (neither preventDefault nor dropEffect written).
    const cancelEv = makeEv(outside);
    listeners.dragover(cancelEv);
    expect([cancelEv.defaultPrevented, cancelEv.dataTransfer.dropEffect]).toEqual([false, 'none']);

    // Matching target -> Copy (preventDefault + dropEffect="copy").
    const copyEv = makeEv(zone);
    listeners.dragenter(copyEv);
    expect([copyEv.defaultPrevented, copyEv.dataTransfer.dropEffect]).toEqual([true, 'copy']);
    expect(log).toEqual(['dragenter:["x-exact/landmark"]']);
    // Stationary hover without dragover still schedules a frame because zone declares dropAccept.
    expect(frames.size).toBe(1);

    // Binding flips to dropAccept="none" BEFORE drop arrives (last dragover was copy!).
    zone.setAttribute('data-dropaccept', 'none');
    const dropEv = makeEv(zone);
    dropEv.dataTransfer.dropEffect = 'copy'; // simulate browser passing last dragover's copy into drop
    listeners.drop(dropEv);
    // Single owner re-evaluates live refusal: dropEffect="none", preventDefault+stopPropagation, no taker, immediate dragleave.
    expect([dropEv.defaultPrevented, dropEv.stopped, dropEv.dataTransfer.dropEffect, dropEv.exactDropAt.el]).toEqual([true, true, 'none', null]);
    expect(log).toEqual(['dragenter:["x-exact/landmark"]', 'dragleave:["x-exact/landmark"]']);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('nested parent/child dropAccept hover chain and stationary binding flip without dragover', async () => {
  const listeners = {}, log = [], frames = new Map();
  const before = { document: globalThis.document, exact: globalThis.exact, requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame };
  let next = 1;
  const makeEl = (name, attrs = {}, parent = null) => ({
    name,
    attrs,
    parentNode: parent,
    isConnected: true,
    hasAttribute(k) { return Object.hasOwn(this.attrs, k); },
    getAttribute(k) { return this.attrs[k] ?? null; },
    setAttribute(k, v) { this.attrs[k] = v; },
    contains(el) { for (let at = el; at; at = at.parentNode) if (at === this) return true; return false; },
  });
  const parent = makeEl('parent', { 'data-dropaccept': 'x-exact/landmark' });
  const child = makeEl('child', { 'data-dropaccept': 'x-exact/other' }, parent);
  const unfiltered = makeEl('unfiltered', {}, parent);
  parent.exactDrop = { allowed: () => true, capture: () => '0,0' };
  child.exactDrop = { allowed: () => true, capture: () => '0,0' };
  let hit = child;
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => hit };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = (f) => { frames.set(next, f); return next++; };
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  await import(`./documents-glue.js?nested=${Date.now()}${Math.random()}`);
  for (const el of [parent, child, unfiltered]) {
    for (const kind of ['dragenter', 'dragleave']) {
      globalThis.exact.documents.hearDrags(el, kind, () => true, () => log.push(`${el.name}:${kind}`), () => '0,0');
    }
  }
  const ev = (target) => ({
    target, clientX: 5, clientY: 5, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
    preventDefault() { this.defaultPrevented = true; },
    dataTransfer: { types: ['x-exact/landmark'], items: [{ kind: 'string', type: 'x-exact/landmark' }], effectAllowed: 'copy', dropEffect: 'none' },
  });
  const frame = () => { const due = [...frames.values()]; frames.clear(); for (const f of due) f(); };
  try {
    // Parent matches, Child refuses -> Forbidden; NEITHER parent nor child enters (no misleading parent highlight!).
    const e1 = ev(child);
    listeners.dragenter(e1);
    expect([e1.defaultPrevented, e1.dataTransfer.dropEffect, log]).toEqual([true, 'none', []]);

    // Stationary binding flip on Child: Refuses -> Matches without any dragover handler!
    child.setAttribute('data-dropaccept', 'x-exact/landmark');
    frame();
    expect(log).toEqual(['child:dragenter']);

    // Stationary binding flip back: Matches -> Refuses.
    child.setAttribute('data-dropaccept', 'none');
    frame();
    expect(log).toEqual(['child:dragenter', 'child:dragleave']);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('retiring view deferred dragleave preserves its own visit.types across a newer drag', async () => {
  const listeners = {}, leaves = [];
  const before = { document: globalThis.document, exact: globalThis.exact };
  const zone = { parentNode: null, isConnected: true };
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => zone };
  globalThis.exact = {};
  await import(`./documents-glue.js?retiretypes=${Date.now()}${Math.random()}`);
  for (const kind of ['dragenter', 'dragleave']) {
    globalThis.exact.documents.hearDrags(zone, kind, () => true, (e) => { if (kind === 'dragleave') leaves.push(e.exactTypes); }, () => '1,1');
  }
  try {
    listeners.dragenter({ target: zone, clientX: 1, clientY: 1, dataTransfer: { types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }] } });
    globalThis.exact.documents.retireDrags(zone);
    // Newer drag with different types arrives before the microtask flushes.
    listeners.dragenter({ target: { parentNode: null, isConnected: true }, clientX: 2, clientY: 2, dataTransfer: { types: ['Files'], items: [{ kind: 'file', type: 'image/png' }] } });
    await Promise.resolve();
    expect(leaves).toEqual([['text/plain']]);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('untrusted events get external semantics and own-drop refusing field blocks text/html-only drop', async () => {
  const { beginLift, currentLift, endLift } = await import('./page-drag.js');
  const listeners = {};
  const before = { document: globalThis.document, exact: globalThis.exact };
  const makeNode = (extra = {}) => {
    const attrs = { ...(extra.attrs ?? {}) };
    return {
      parentNode: null,
      isConnected: true,
      getAttribute(k) { return attrs[k] ?? null; },
      setAttribute(k, v) { attrs[k] = String(v); },
      closest: extra.closest ?? (() => null),
      contains(el) { return el === this; },
      ...extra,
    };
  };
  const field = makeNode({
    attrs: { 'data-dropaccept': 'none' },
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  });
  field.closest = (sel) => (sel.includes('input') ? field : null);
  const rejZone = makeNode({
    attrs: { 'data-dropaccept': 'x-exact/landmark', 'data-dropreject': '1002\n' },
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  });
  let hit = rejZone;
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => hit };
  globalThis.exact = {};
  await import(`./documents-glue.js?untrusted=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.registerDrop(field);
  globalThis.exact.documents.registerDrop(rejZone);

  const lift = {
    confirmed: true,
    node: rejZone,
    hasText: false,
    hasUrl: false,
    filesMeta: [],
    customType: 'x-exact/landmark',
    customData: '1002',
    refusedOnDrop: false,
  };
  beginLift(lift);
  try {
    // Untrusted synthetic dragover with matching custom type does NOT inherit local dropReject ("1002") -> Copy (external).
    hit = rejZone;
    const synthOver = {
      isTrusted: false,
      target: rejZone,
      clientX: 1,
      clientY: 1,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      dataTransfer: { types: ['x-exact/landmark'], items: [{ kind: 'string', type: 'x-exact/landmark' }], effectAllowed: 'copy', dropEffect: 'none' },
    };
    listeners.dragover(synthOver);
    expect(synthOver.dataTransfer.dropEffect).toBe('copy');

    // Untrusted drop with matching custom type does NOT retire or taint the active trusted lift.
    hit = field;
    const synthDrop = {
      isTrusted: false,
      target: field,
      clientX: 1,
      clientY: 1,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      stopPropagation() {},
      dataTransfer: { types: ['x-exact/landmark'], items: [{ kind: 'string', type: 'x-exact/landmark' }], effectAllowed: 'copy', dropEffect: 'copy' },
    };
    listeners.drop(synthDrop);
    expect(lift.refusedOnDrop).toBe(false);
    expect(currentLift()).toBe(lift);

    // Unrecognized text/html-only drop over own-drop field declaring dropAccept="none" is synchronously blocked.
    hit = field;
    const htmlDrop = {
      isTrusted: true,
      target: field,
      clientX: 1,
      clientY: 1,
      defaultPrevented: false,
      stopped: false,
      preventDefault() { this.defaultPrevented = true; },
      stopPropagation() { this.stopped = true; },
      dataTransfer: { types: ['text/html'], items: [{ kind: 'string', type: 'text/html' }], effectAllowed: 'copy', dropEffect: 'copy' },
    };
    listeners.drop(htmlDrop);
    expect(htmlDrop.defaultPrevented).toBe(true);
    expect(htmlDrop.stopped).toBe(true);
    expect(htmlDrop.dataTransfer.dropEffect).toBe('none');
  } finally {
    endLift(lift);
    Object.assign(globalThis, before);
  }
});

test('spring-only node without drop or dragover wakes stationary-hover rAF', async () => {
  const listeners = {}, frames = [];
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  const springOnly = {
    parentNode: null,
    isConnected: true,
    hasAttribute: (k) => k === 'data-springload',
    getAttribute: (k) => (k === 'data-springload' ? 'true' : null),
    closest: () => null,
    contains(el) { return el === this; },
  };
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => springOnly };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = (fn) => { frames.push(fn); return frames.length; };
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?springonly=${Date.now()}${Math.random()}`);
  try {
    globalThis.exact.documents.refreshDrag(springOnly);
    expect(frames.length).toBe(0);
    listeners.dragenter({
      isTrusted: true,
      target: springOnly,
      clientX: 5,
      clientY: 5,
      preventDefault() {},
      dataTransfer: { types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }], effectAllowed: 'copy', dropEffect: 'none' },
    });
    expect(frames.length).toBe(1);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('filtered ancestor dragleave is deferred until newly-eligible child claims the drop', async () => {
  const listeners = {}, events = [];
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  let childDisabled = false;
  const parentAttrs = { 'data-dropaccept': 'x-exact/landmark' };
  const childAttrs = { 'data-dropaccept': 'none' };
  const parent = {
    parentNode: null,
    isConnected: true,
    hasAttribute: (k) => k in parentAttrs,
    getAttribute: (k) => parentAttrs[k] ?? null,
    closest: () => null,
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  };
  const child = {
    parentNode: parent,
    isConnected: true,
    hasAttribute: (k) => k in childAttrs,
    getAttribute: (k) => childAttrs[k] ?? null,
    closest: () => null,
    contains(el) { return el === this; },
    exactDrop: { allowed: () => !childDisabled, capture: () => '2,2' },
  };
  parent.contains = (el) => el === parent || el === child;
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => child };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?ancestorleave=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.registerDrop(parent);
  globalThis.exact.documents.registerDrop(child);
  globalThis.exact.documents.hearDrags(parent, 'dragenter', () => true, () => events.push('parent:enter'), () => '1,1');
  globalThis.exact.documents.hearDrags(parent, 'dragleave', () => true, () => {
    childDisabled = true;
    events.push('parent:leave');
  }, () => '1,1');
  globalThis.exact.documents.hearDrags(child, 'dragenter', () => !childDisabled, () => events.push('child:enter'), () => '2,2');
  try {
    const dt = {
      types: ['x-exact/landmark'],
      items: [{ kind: 'string', type: 'x-exact/landmark' }],
      effectAllowed: 'copy',
      dropEffect: 'none',
    };
    // Hover over parent: parent enters.
    listeners.dragenter({ isTrusted: true, target: parent, clientX: 1, clientY: 1, preventDefault() {}, dataTransfer: dt });
    expect(events).toEqual(['parent:enter']);

    // Child becomes eligible right at release; parent's dragleave would disable child if fired before drop.
    childAttrs['data-dropaccept'] = 'x-exact/landmark';
    const dropEv = { isTrusted: true, target: child, clientX: 2, clientY: 2, preventDefault() {}, stopPropagation() {}, dataTransfer: dt };
    listeners.drop(dropEv);
    // Parent must NOT have left or disabled child before child claims the drop!
    expect(childDisabled).toBe(false);
    expect(events).toEqual(['parent:enter', 'child:enter']);
    expect(dropEv.exactDropAt.el).toBe(child);
    // Child claims and delivers the drop, then calls exactRelease(), which fires parent's dragleave.
    dropEv.exactTaken = true;
    events.push('child:drop');
    dropEv.exactRelease();
    expect(events).toEqual(['parent:enter', 'child:enter', 'child:drop', 'parent:leave']);
    expect(childDisabled).toBe(true);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('departing disabled child dragleave is deferred until parent claims the drop', async () => {
  const listeners = {}, events = [];
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  let parentDisabled = false, childDisabled = false;
  const parent = {
    parentNode: null,
    isConnected: true,
    hasAttribute: (k) => k === 'data-dropaccept',
    getAttribute: (k) => (k === 'data-dropaccept' ? 'x-exact/card' : null),
    closest: () => null,
    exactDrop: { allowed: () => !parentDisabled, capture: () => '1,1' },
  };
  const child = {
    parentNode: parent,
    isConnected: true,
    hasAttribute: (k) => k === 'data-dropaccept',
    getAttribute: (k) => (k === 'data-dropaccept' ? 'x-exact/card' : null),
    closest: () => null,
    contains(el) { return el === this; },
    exactDrop: { allowed: () => !childDisabled, capture: () => '2,2' },
  };
  parent.contains = (el) => el === parent || el === child;
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => child };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?childleave=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.registerDrop(parent);
  globalThis.exact.documents.registerDrop(child);
  globalThis.exact.documents.hearDrags(parent, 'dragenter', () => !parentDisabled, () => events.push('parent:enter'), () => '1,1');
  globalThis.exact.documents.hearDrags(child, 'dragenter', () => !childDisabled, () => events.push('child:enter'), () => '2,2');
  globalThis.exact.documents.hearDrags(child, 'dragleave', () => true, () => {
    parentDisabled = true;
    events.push('child:leave');
  }, () => '2,2');
  try {
    const dt = {
      types: ['x-exact/card'],
      items: [{ kind: 'string', type: 'x-exact/card' }],
      effectAllowed: 'copy',
      dropEffect: 'none',
      getData: () => '1001',
    };
    listeners.dragenter({ isTrusted: true, target: child, clientX: 2, clientY: 2, preventDefault() {}, dataTransfer: dt });
    expect(events).toEqual(['child:enter']);

    // Child becomes disabled at release -> parent wins; child's dragleave must NOT disable parent before parent claims drop.
    childDisabled = true;
    const dropEv = { isTrusted: true, target: parent, clientX: 2, clientY: 2, preventDefault() {}, stopPropagation() {}, dataTransfer: dt };
    listeners.drop(dropEv);
    expect(parentDisabled).toBe(false);
    expect(events).toEqual(['child:enter', 'parent:enter']);
    expect(dropEv.exactDropAt.el).toBe(parent);
    dropEv.exactTaken = true;
    events.push('parent:drop');
    dropEv.exactRelease();
    expect(events).toEqual(['child:enter', 'parent:enter', 'parent:drop', 'child:leave']);
    expect(parentDisabled).toBe(true);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('provisional external custom claim over editable field preserves native dragenter/dragover while tracking hover', async () => {
  const listeners = {}, events = [];
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  const ancestor = {
    parentNode: null,
    isConnected: true,
    hasAttribute: (k) => k === 'data-dropaccept' || k === 'data-dropreject',
    getAttribute: (k) => (k === 'data-dropaccept' ? 'x-exact/card' : k === 'data-dropreject' ? '1002\n' : null),
    closest: () => null,
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  };
  const field = {
    parentNode: ancestor,
    isConnected: true,
    hasAttribute: () => false,
    getAttribute: () => null,
    closest: (sel) => (sel.includes('textarea') ? field : null),
    contains(el) { return el === this; },
  };
  ancestor.contains = (el) => el === ancestor || el === field;
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => field };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?provfield=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.registerDrop(ancestor);
  globalThis.exact.documents.hearDrags(ancestor, 'dragenter', () => true, () => events.push('enter'), () => '1,1');
  globalThis.exact.documents.hearDrags(ancestor, 'dragleave', () => true, () => events.push('leave'), () => '1,1');
  try {
    const dt = {
      types: ['text/plain', 'x-exact/card'],
      items: [{ kind: 'string', type: 'text/plain' }, { kind: 'string', type: 'x-exact/card' }],
      effectAllowed: 'copy',
      dropEffect: 'none',
      getData: (t) => (t === 'x-exact/card' ? '1002' : 'keep me'),
    };
    const enterEv = { isTrusted: true, target: field, clientX: 2, clientY: 2, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, dataTransfer: dt };
    const overEv = { isTrusted: true, target: field, clientX: 2, clientY: 2, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, dataTransfer: dt };
    listeners.dragenter(enterEv);
    listeners.dragover(overEv);
    expect(enterEv.defaultPrevented).toBe(false);
    expect(overEv.defaultPrevented).toBe(false);
    expect(events).toEqual(['enter']);

    const dropEv = { isTrusted: true, target: field, clientX: 2, clientY: 2, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {}, dataTransfer: dt };
    listeners.drop(dropEv);
    expect(dropEv.defaultPrevented).toBe(false);
    expect(dropEv.exactDropAt.el).toBeNull();
    // Ancestor dragleave is deferred until after drop dispatch so native text insertion cannot be blocked.
    expect(events).toEqual(['enter']);
    await new Promise((r) => setTimeout(r, 0));
    expect(events).toEqual(['enter', 'leave']);
  } finally {
    Object.assign(globalThis, before);
  }
});

async function waitForFinalizations(isDone, maxTurns = 12) {
  for (let i = 0; i < maxTurns && !isDone(); i++) {
    await new Promise((r) => setTimeout(r, 0));
    Bun.gc(true);
  }
}

test('document-level offer releases dragged source lift and DataTransfer after drop and dragend', async () => {
  const { beginLift, endLift } = await import('./page-drag.js');
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  let srcFreed = 0, dtFreed = 0;
  const reg = new FinalizationRegistry((kind) => {
    if (kind === 'source') srcFreed++;
    else dtFreed++;
  });
  const count = 8;
  try {
    // Use FinalizationRegistry across multiple fresh trackers rather than calling WeakRef.deref() in a GC loop
    // (which re-roots the target into ECMAScript [[KeptAlive]] in JSC).
    for (let i = 0; i < count; i++) {
      const listeners = {};
      const node = {
        isConnected: true,
        closest: () => null,
        getAttribute: (k) => (k === 'data-dropaccept' ? 'none' : null),
        exactDrop: { allowed: () => true, capture: () => '1,1' },
        parentNode: null,
      };
      globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => node };
      globalThis.exact = {};
      globalThis.requestAnimationFrame = () => 1;
      globalThis.cancelAnimationFrame = () => {};
      await import(`./documents-glue.js?gclift=${Date.now()}_${i}_${Math.random()}`);
      globalThis.exact.documents.registerDrop(node);
      const source = { tag: `dragged-source-${i}` };
      const dt = {
        effectAllowed: 'copy',
        types: ['x-exact/card'],
        items: [{ kind: 'string', type: 'x-exact/card' }],
        getData: () => 'item',
      };
      reg.register(source, 'source');
      reg.register(dt, 'dt');
      beginLift({ confirmed: true, node: source, filesMeta: [], customType: 'x-exact/card', customData: 'item' });
      const ev = { target: node, dataTransfer: dt, isTrusted: true, preventDefault() {}, stopPropagation() {}, clientX: 1, clientY: 1 };
      listeners.dragenter(ev);
      listeners.drop(ev);
      listeners.dragend();
    }
    await waitForFinalizations(() => srcFreed === count && dtFreed === count);
    expect(srcFreed).toBe(count);
    expect(dtFreed).toBe(count);
  } finally {
    endLift();
    Object.assign(globalThis, before);
  }
});

test('async pending drop and detached-source retirement do not retain lifted source or startEvent', async () => {
  const { beginLift, endLift } = await import('./page-drag.js');
  const { receive } = await import('./drag-in.js');
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  const count = 8;
  let detSrcFreed = 0, detStartFreed = 0, stalledSrcFreed = 0, stalledStartFreed = 0;
  const reg = new FinalizationRegistry((kind) => {
    if (kind === 'detSrc') detSrcFreed++;
    else if (kind === 'detStart') detStartFreed++;
    else if (kind === 'stalledSrc') stalledSrcFreed++;
    else stalledStartFreed++;
  });
  const resolvers = [];
  const pendings = [];
  try {
    // 1. Detached source + removed hover target without endHover(): endLift() alone makes source and startEvent collectible.
    for (let i = 0; i < count; i++) {
      const listeners = {};
      const target = {
        isConnected: true,
        parentNode: null,
        closest: () => null,
        getAttribute: () => null,
        exactDrop: { allowed: () => true, capture: () => '1,1' },
      };
      globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => target };
      globalThis.exact = {};
      globalThis.requestAnimationFrame = () => 1;
      globalThis.cancelAnimationFrame = () => {};
      await import(`./documents-glue.js?gcdet=${Date.now()}_${i}_${Math.random()}`);
      globalThis.exact.documents.registerDrop(target);
      const source = { isConnected: true, idx: i };
      const startEvent = { defaultPrevented: false, idx: i };
      reg.register(source, 'detSrc');
      reg.register(startEvent, 'detStart');
      const lift = { confirmed: true, startEvent, node: source, source, hasText: true };
      const dt = { effectAllowed: 'copy', types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }] };
      beginLift(lift);
      listeners.dragenter({ target, dataTransfer: dt, clientX: 1, clientY: 1, isTrusted: true, preventDefault() {} });
      source.isConnected = false;
      endLift(lift);
    }
    await waitForFinalizations(() => detSrcFreed === count && detStartFreed === count);
    expect(detSrcFreed).toBe(count);
    expect(detStartFreed).toBe(count);

    // 2. Async pending file drop: even while file reading stalls, source and startEvent are collectible.
    for (let i = 0; i < count; i++) {
      const listeners = {};
      const target = {
        isConnected: true,
        parentNode: null,
        closest: () => null,
        getAttribute: () => null,
        exactDrop: { allowed: () => true, capture: () => '1,1' },
      };
      globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => target };
      globalThis.exact = {};
      globalThis.requestAnimationFrame = () => 1;
      globalThis.cancelAnimationFrame = () => {};
      await import(`./documents-glue.js?gcstalled=${Date.now()}_${i}_${Math.random()}`);
      globalThis.exact.documents.registerDrop(target);
      const stalledGlue = () => new Promise((r) => { resolvers.push(r); });
      const source = { tag: `stalled-source-${i}` };
      const startEvent = { defaultPrevented: false, idx: i };
      reg.register(source, 'stalledSrc');
      reg.register(startEvent, 'stalledStart');
      const lift = {
        confirmed: true,
        startEvent,
        node: source,
        source,
        hasText: false,
        hasUrl: false,
        filesMeta: [{ href: 'https://example.test/a.txt', name: 'a.txt', type: 'text/plain' }],
      };
      beginLift(lift);
      const dt = {
        effectAllowed: 'copy',
        types: ['text/uri-list'],
        items: [{ kind: 'string', type: 'text/uri-list' }],
        files: [],
        getData: (t) => (t === 'text/uri-list' ? 'https://example.test/a.txt' : ''),
      };
      const ev = { target, dataTransfer: dt, isTrusted: true, preventDefault() {}, stopPropagation() {}, clientX: 1, clientY: 1 };
      listeners.dragenter(ev);
      listeners.drop(ev);
      ev.exactTaken = true;
      pendings.push(receive(ev, stalledGlue, () => true, () => {}, target));
    }
    await waitForFinalizations(() => stalledSrcFreed === count && stalledStartFreed === count);
    expect(stalledSrcFreed).toBe(count);
    expect(stalledStartFreed).toBe(count);
    for (const r of resolvers) r(null);
    await Promise.all(pendings);
  } finally {
    endLift();
    Object.assign(globalThis, before);
  }
});

test('hidden-MIME hover resolving to mismatched file at release gives departing child and unfiltered parent identical e.types', async () => {
  const listeners = {};
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  const leaveTypes = [];
  const parent = {
    isConnected: true,
    parentNode: null,
    closest: () => null,
    getAttribute: () => null,
    hasAttribute: () => false,
    contains: (el) => el === parent || el === child,
  };
  const child = {
    isConnected: true,
    parentNode: parent,
    closest: () => null,
    getAttribute: (k) => (k === 'data-dropaccept' ? 'image/*' : null),
    hasAttribute: (k) => k === 'data-dropaccept',
    contains: (el) => el === child,
    exactDrop: { allowed: () => true, capture: () => '2,2' },
  };
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => child };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?releasetypes=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.registerDrop(child);
  globalThis.exact.documents.hearDrags(parent, 'dragenter', () => true, () => {}, () => '2,2');
  globalThis.exact.documents.hearDrags(parent, 'dragleave', () => true, (e) => leaveTypes.push(['parent', e.exactTypes]), () => '2,2');
  globalThis.exact.documents.hearDrags(child, 'dragenter', () => true, () => {}, () => '2,2');
  globalThis.exact.documents.hearDrags(child, 'dragleave', () => true, (e) => leaveTypes.push(['child', e.exactTypes]), () => '2,2');
  try {
    listeners.dragenter({
      isTrusted: true,
      target: child,
      clientX: 4,
      clientY: 4,
      preventDefault() {},
      dataTransfer: {
        types: ['Files'],
        items: [{ kind: 'file', type: '' }],
        files: [],
        effectAllowed: 'copy',
        dropEffect: 'none',
      },
    });
    listeners.drop({
      isTrusted: true,
      target: child,
      clientX: 4,
      clientY: 4,
      preventDefault() {},
      stopPropagation() {},
      dataTransfer: {
        types: ['Files'],
        items: [{ kind: 'file', type: 'application/pdf' }],
        files: [{ name: 'sample.pdf', type: 'application/pdf' }],
        effectAllowed: 'copy',
        dropEffect: 'copy',
      },
    });
    expect(leaveTypes).toEqual([
      ['child', ['application/pdf', 'files']],
      ['parent', ['application/pdf', 'files']],
    ]);
  } finally {
    Object.assign(globalThis, before);
  }
});

test('loaded tracker leaves defaultPrevented false on Copy->Cancel dragenter and logs invalid custom data when yielding to field', async () => {
  const { beginLift, endLift } = await import('./page-drag.js');
  const listeners = {};
  const before = {
    document: globalThis.document,
    exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
  };
  let acceptRule = 'x-exact/item';
  const anc = {
    localName: 'div',
    isConnected: true,
    parentNode: null,
    closest: () => null,
    getAttribute: (k) => (k === 'data-dropaccept' ? acceptRule : null),
    hasAttribute: (k) => k === 'data-dropaccept',
    contains: (el) => el === anc || el === field,
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  };
  const field = {
    localName: 'input',
    isConnected: true,
    parentNode: anc,
    closest: (sel) => (sel.includes('input') ? field : null),
    getAttribute: () => null,
    hasAttribute: () => false,
    contains: (el) => el === field,
  };
  const logs = [];
  globalThis.document = { addEventListener: (t, fn) => { listeners[t] = fn; }, elementFromPoint: () => field };
  globalThis.exact = {};
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  await import(`./documents-glue.js?fieldinvalid=${Date.now()}${Math.random()}`);
  globalThis.exact.documents.install({ generation: () => 0, dispatch: () => {}, log: (l) => logs.push(l) });
  globalThis.exact.documents.registerDrop(anc);
  globalThis.exact.documents.hearDrags(anc, 'dragenter', () => true, () => { acceptRule = 'none'; }, () => '1,1');
  try {
    const src = { isConnected: true };
    beginLift({ confirmed: true, node: src, source: src, hasText: true, hasUrl: false, filesMeta: [], customType: 'x-exact/item', customData: 'ok' });
    const enterEv = {
      isTrusted: true,
      target: field,
      clientX: 2,
      clientY: 2,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      dataTransfer: {
        types: ['text/plain', 'x-exact/item'],
        items: [{ kind: 'string', type: 'text/plain' }, { kind: 'string', type: 'x-exact/item' }],
        effectAllowed: 'copy',
        dropEffect: 'copy',
      },
    };
    listeners.dragenter(enterEv);
    expect(acceptRule).toBe('none');
    expect(enterEv.defaultPrevented).toBe(false);
    expect(enterEv.dataTransfer.dropEffect).toBe('copy');
    endLift();
    listeners.dragend();

    acceptRule = 'x-exact/item';
    const bigDrop = {
      isTrusted: true,
      target: field,
      clientX: 2,
      clientY: 2,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      stopPropagation() {},
      dataTransfer: {
        types: ['text/plain', 'x-exact/item'],
        items: [{ kind: 'string', type: 'text/plain' }, { kind: 'string', type: 'x-exact/item' }],
        effectAllowed: 'copy',
        dropEffect: 'copy',
        getData: (t) => (t === 'x-exact/item' ? 'x'.repeat(65537) : 'keep'),
      },
    };
    listeners.drop(bigDrop);
    expect(bigDrop.defaultPrevented).toBe(false);
    const badUnicodeDrop = {
      isTrusted: true,
      target: field,
      clientX: 2,
      clientY: 2,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      stopPropagation() {},
      dataTransfer: {
        types: ['text/plain', 'x-exact/item'],
        items: [{ kind: 'string', type: 'text/plain' }, { kind: 'string', type: 'x-exact/item' }],
        effectAllowed: 'copy',
        dropEffect: 'copy',
        getData: (t) => (t === 'x-exact/item' ? '\uD800' : 'keep'),
      },
    };
    listeners.drop(badUnicodeDrop);
    expect(badUnicodeDrop.defaultPrevented).toBe(false);
    expect(logs).toEqual([
      'drop: custom drag data exceeds 65536 UTF-8 bytes',
      'drop: custom drag data is not valid Unicode',
    ]);

    // Leave-only crossing whose dragleave flips the newly-hovered target to dropAccept="none" writes dropEffect="none".
    let target2Rule = 'text/plain';
    const target1 = {
      localName: 'div',
      isConnected: true,
      parentNode: null,
      closest: () => null,
      getAttribute: () => null,
      hasAttribute: () => false,
      contains: (el) => el === target1,
    };
    const target2 = {
      localName: 'div',
      isConnected: true,
      parentNode: null,
      closest: () => null,
      getAttribute: (k) => (k === 'data-dropaccept' ? target2Rule : null),
      hasAttribute: (k) => k === 'data-dropaccept',
      contains: (el) => el === target2,
      exactDrop: { allowed: () => true, capture: () => '1,1' },
    };
    globalThis.exact.documents.registerDrop(target2);
    globalThis.exact.documents.hearDrags(target1, 'dragenter', () => true, () => {}, () => '1,1');
    globalThis.exact.documents.hearDrags(target1, 'dragleave', () => true, () => { target2Rule = 'none'; }, () => '1,1');
    listeners.dragenter({
      isTrusted: true,
      target: target1,
      clientX: 1,
      clientY: 1,
      preventDefault() {},
      dataTransfer: { types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }], effectAllowed: 'copy', dropEffect: 'none' },
    });
    const leaveCrossingEv = {
      isTrusted: true,
      target: target2,
      clientX: 2,
      clientY: 2,
      defaultPrevented: false,
      preventDefault() { this.defaultPrevented = true; },
      dataTransfer: { types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }], effectAllowed: 'copy', dropEffect: 'copy' },
    };
    listeners.dragenter(leaveCrossingEv);
    expect(target2Rule).toBe('none');
    expect(leaveCrossingEv.defaultPrevented).toBe(true);
    expect(leaveCrossingEv.dataTransfer.dropEffect).toBe('none');
    listeners.dragend();

    // Moving off an enabled filtered sibling A onto sibling B at release fires A's dragleave BEFORE B's drop.
    const sibOrder = [];
    const sibA = {
      localName: 'div',
      isConnected: true,
      parentNode: null,
      closest: () => null,
      getAttribute: (k) => (k === 'data-dropaccept' ? 'text/plain' : null),
      hasAttribute: (k) => k === 'data-dropaccept',
      contains: (el) => el === sibA,
      exactDrop: { allowed: () => true, capture: () => '1,1' },
    };
    const sibB = {
      localName: 'div',
      isConnected: true,
      parentNode: null,
      closest: () => null,
      getAttribute: (k) => (k === 'data-dropaccept' ? 'text/plain' : null),
      hasAttribute: (k) => k === 'data-dropaccept',
      contains: (el) => el === sibB,
      exactDrop: { allowed: () => true, capture: () => '2,2' },
    };
    globalThis.exact.documents.registerDrop(sibA);
    globalThis.exact.documents.registerDrop(sibB);
    globalThis.exact.documents.hearDrags(sibA, 'dragenter', () => true, () => sibOrder.push('A:enter'), () => '1,1');
    globalThis.exact.documents.hearDrags(sibA, 'dragleave', () => true, () => sibOrder.push('A:leave'), () => '1,1');
    globalThis.exact.documents.hearDrags(sibB, 'dragenter', () => true, () => sibOrder.push('B:enter'), () => '2,2');
    const sibDt = { types: ['text/plain'], items: [{ kind: 'string', type: 'text/plain' }], effectAllowed: 'copy', dropEffect: 'copy', getData: () => 'hi' };
    listeners.dragenter({ isTrusted: true, target: sibA, clientX: 1, clientY: 1, preventDefault() {}, dataTransfer: sibDt });
    const sibDrop = { isTrusted: true, target: sibB, clientX: 2, clientY: 2, preventDefault() {}, stopPropagation() {}, dataTransfer: sibDt };
    listeners.drop(sibDrop);
    sibOrder.push('B:drop');
    sibDrop.exactTaken = true;
    sibDrop.exactRelease?.();
    sibDrop.exactLands?.();
    expect(sibOrder).toEqual(['A:enter', 'B:enter', 'A:leave', 'B:drop']);
  } finally {
    endLift();
    Object.assign(globalThis, before);
  }
});

test('a dragleave commit returning false marks the release record faulted and withholds refused', async () => {
  const OUTCOME = Symbol.for('exact.lastDropOutcome');
  const RELEASE = Symbol.for('exact.dropReleaseId');
  const listeners = {};
  const before = {
    document: globalThis.document, exact: globalThis.exact,
    requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame,
    [OUTCOME]: globalThis[OUTCOME], [RELEASE]: globalThis[RELEASE],
  };
  const zone = {
    localName: 'div', isConnected: true, parentNode: null, closest: () => null,
    getAttribute: (k) => (k === 'data-dropaccept' ? 'x-exact/landmark' : k === 'data-dropreject' ? 'held\n' : null),
    hasAttribute: (k) => k === 'data-dropaccept' || k === 'data-dropreject',
    contains: (el) => el === zone,
    exactDrop: { allowed: () => true, capture: () => '1,1' },
  };
  globalThis.document = { addEventListener: (type, listener) => { listeners[type] = listener; }, elementFromPoint: () => zone };
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.exact = {};
  try {
    await import(`./documents-glue.js?faulted=${Date.now()}${Math.random()}`);
    globalThis.exact.documents.registerDrop(zone);
    globalThis.exact.documents.hearDrags(zone, 'dragleave', () => true, () => false, () => '1,1');
    const dt = { types: ['x-exact/landmark'], items: [{ kind: 'string', type: 'x-exact/landmark' }], effectAllowed: 'copy', dropEffect: 'copy', getData: () => 'held' };
    globalThis[RELEASE] = 'tok-1';
    listeners.dragenter({ isTrusted: true, target: zone, clientX: 1, clientY: 1, preventDefault() {}, dataTransfer: dt });
    listeners.drop({ isTrusted: true, target: zone, clientX: 1, clientY: 1, preventDefault() {}, stopPropagation() {}, dataTransfer: dt });
    expect(globalThis[OUTCOME].faulted).toBe(true);
    expect(globalThis[OUTCOME].refused).toBeUndefined();
  } finally {
    Object.assign(globalThis, before);
    if (before[OUTCOME] === undefined) delete globalThis[OUTCOME];
    if (before[RELEASE] === undefined) delete globalThis[RELEASE];
  }
});

// #2790: when an inner `dragleave` unmounts two enclosing drop zones at once with no exit animation,
// both `hear()` (crossing leave) and `finish()` (drop release) must retire one visit at a time so
// `retireDrags` still finds the outer zone's owed leave.
test('a dragleave handler unmounting two enclosing drop zones still delivers the outer zone\'s owed dragleave (#2790)', async () => {
  for (const mode of ['dragleave', 'drop']) {
    const { outer, inner, log, handlers, send, done } = await pageTracker(['dragenter', 'dragleave']);
    try {
      send('dragenter', inner, 10, 20);
      expect(log).toEqual(['inner dragenter 5,15', 'outer dragenter 10,20']);
      handlers.inner.dragleave = () => {
        // Real unmounts (files.js `onEnd`, wasm/commit.js) call `retireDrags` just before detaching.
        globalThis.exact.documents.retireDrags(inner);
        globalThis.exact.documents.retireDrags(outer);
        inner.isConnected = false;
        outer.isConnected = false;
      };
      if (mode === 'dragleave') {
        send('dragleave', inner, 10, 20, { relatedTarget: null });
      } else {
        const drop = send('drop', inner, 10, 20);
        drop.exactLeave();
      }
      await Promise.resolve();
      expect(log.slice(2), mode).toEqual(['inner dragleave 5,15', 'outer dragleave 10,20']);
    } finally { done(); }
  }
});

// #2790: `preventDefault()` in a wasm `dragleave` action must not throw on a captured record without a method.
test('wasm commit preventDefault command tolerates captured drag records without preventDefault (#2790)', async () => {
  const { glueDeclarations, wasmSource } = await import('./tests/glue-fixture.mjs');
  const run = new Function('host', 'op', `
    const focusCommands = new Set(), log = () => {}, root = {};
    ${glueDeclarations(wasmSource, ['runCommand'])}
    runCommand(op, new Map());
  `);
  const native = { called: 0, preventDefault() { this.called++; } };
  expect(() => run({ keyEvent: { exactLine: '1,1' }, pointerEvent: null }, { op: 'command', name: 'preventDefault' })).not.toThrow();
  run({ keyEvent: native, pointerEvent: null }, { op: 'command', name: 'preventDefault' });
  expect(native.called).toBe(1);
  // #2778: `preventDefault()` in a `pointerup` handler cancels browser Back/Forward on release.
  const down = { type: 'pointerdown', called: 0, preventDefault() { this.called++; } };
  const up = { type: 'pointerup', called: 0, preventDefault() { this.called++; } };
  const cancel = { type: 'pointercancel', called: 0, preventDefault() { this.called++; } };
  run({ keyEvent: null, sending: 1, pointerDepth: 1, pointerEvent: down }, { op: 'command', name: 'preventDefault' });
  run({ keyEvent: null, sending: 1, pointerDepth: 1, pointerEvent: up }, { op: 'command', name: 'preventDefault' });
  run({ keyEvent: null, sending: 1, pointerDepth: 1, pointerEvent: cancel }, { op: 'command', name: 'preventDefault' });
  expect([down.called, up.called, cancel.called]).toEqual([1, 1, 0]);
});
