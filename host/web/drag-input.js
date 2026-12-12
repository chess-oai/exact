import { HOST_HELPER, domIntrinsics } from './dom-intrinsics.js';

export const DRAG_FIELDS = 'input,select,textarea,[contenteditable]:not([contenteditable="false"]),.exact-markdown-editor';

let dropGuard;
function initDropGuard() {
  const TEXT_INPUT_TYPES = new Set(['text', 'search', 'url', 'tel', 'email', 'password', 'number']);
  const MARKUP_READER_TAGS = new Set(['span', 'a', 'br', 'img']);
  const MARKUP_EDITOR_TAGS = new Set(['div', 'span', 'br', 'img']);
  const {
    isEl, isHtmlEl, nodeTypeOf, isConnectedOf, tagOf, hasAttr, getAttr, matchesSel, closestOf,
    firstElChildOf, parentElOf, parentNodeOf, rootNodeOf, ownerDocOf, shadowHostOf,
    htmlOf, bodyOf, windowOf, editableOf, editableModeOf,
  } = domIntrinsics();

  function editingKind(el) {
    // Non-HTML elements such as inline SVG lack `isContentEditable`; resolve from the nearest HTML ancestor within the same tree.
    let host = el;
    while (host && !isHtmlEl(host) && typeof host.isContentEditable !== 'boolean') host = parentElOf(host);
    if (!host || !editableOf(host)) return null;
    while (host && (editableModeOf(host) === 'inherit' || editableModeOf(host) === undefined)) host = parentElOf(host);
    return host && editableModeOf(host) === 'plaintext-only' ? 'plain' : 'rich';
  }

  function takesNativeDrop(el, path, dt, isDrop) {
    // Only `<input type="file">` consumes a pure `Files` drop; text fields and editing hosts only consume drags that also carry text/HTML/URI data, non-empty once readable at `drop`.
    if (path.some(node => isEl(node) && tagOf(node) === 'input' && node.type === 'file')) return true;
    const tag = tagOf(el);
    const field = tag === 'textarea' || (tag === 'input' && TEXT_INPUT_TYPES.has(el.type));
    const kind = field ? null : editingKind(el);
    if (!field && !kind) return false;
    // Read the drag's data only for a receiver that could insert it.
    const carries = mime => dt.types.includes(mime) && (!isDrop || Boolean(dt.getData(mime)));
    if (field) return !matchesSel(el, ':disabled') && !el.readOnly && carries('text/plain');
    return carries('text/plain') || (kind === 'rich' && (carries('text/html') || carries('text/uri-list')));
  }

  function isHostHelper(el, isView) {
    const tag = tagOf(el), parent = parentElOf(el);
    if (el[HOST_HELPER]) return true;
    if (tag === 'canvas' && hasAttr(el, 'data-surface') && isEl(parent) && isView(parent)) return true;
    if (el.exactFlowOriginal || el.exactFlowSourceStart !== undefined) return true;
    // Served or wasm list-item wrapper (`navigation/lists.js`, `document.rs`): only when wrapping an Exact row inside an Exact list.
    if (tag === 'div' && hasAttr(el, 'data-exact-list-item') && isEl(parent) && isView(parent) && hasAttr(parent, 'data-exact-list')) {
      const child = firstElChildOf(el);
      if (isEl(child) && isView(child)) return true;
    }
    // Route header's open-shadow Back button (`navigation/routes.js`).
    const rootNode = rootNodeOf(el);
    if (nodeTypeOf(rootNode) === 11) {
      const host = shadowHostOf(rootNode);
      return isEl(host) && isView(host) && closestOf(el, 'button[part="back"]') != null;
    }
    for (let p = parent; p; p = parentElOf(p)) {
      if (isView(p)) {
        if (p.exactMarkup != null) return MARKUP_EDITOR_TAGS.has(tag);
        if (getAttr(p, 'markup') === 'markdown' || hasAttr(p, 'data-atoms')) return MARKUP_READER_TAGS.has(tag);
        return false;
      }
      if (p[HOST_HELPER]) return true;
    }
    return false;
  }

  function isAppOwned(node, isView, webHatches) {
    if (!isEl(node) || !isView(node)) return false;
    // Module views are Exact's only hyphenated elements (`element.rs`), and web hatches hand the element to app code.
    if (tagOf(node).includes('-') || node.$exactHatch) return true;
    const word = getAttr(node, 'data-hatch');
    if (word == null) return false;
    const words = webHatches?.();
    return words ? words.includes(word) : true;
  }

  function appOwnsDrop(path, isView, declaredParent, webHatches) {
    if (path.some(node => isAppOwned(node, isView, webHatches))) return true;
    const pending = path.flatMap(node => declaredParent(node) ?? []);
    if (!pending.length) return false;
    const seen = new Set(path);
    // Each declaration can meet another mover through either of its parents.
    while (pending.length) {
      const node = pending.pop();
      if (seen.has(node)) continue;
      if (isAppOwned(node, isView, webHatches)) return true;
      seen.add(node);
      const parent = parentNodeOf(node);
      if (parent) pending.push(parent);
      const declared = declaredParent(node);
      if (declared) pending.push(declared);
    }
    return false;
  }

  return { pageGuards: new WeakMap(), guardedEvents: ['dragenter', 'dragover', 'drop'], isEl, isConnectedOf, ownerDocOf, htmlOf, bodyOf, windowOf, isHostHelper, takesNativeDrop, appOwnsDrop };
}

/** LLP 1094.001 D3. Guard host-owned content against stray file navigation while keeping native receivers and foreign/app-owned DOM intact. */
export function guardFileDrops(root, isView, mounted, declaredParent, webHatches, adoptTarget) {
  const { pageGuards, guardedEvents, isEl, isConnectedOf, ownerDocOf, htmlOf, bodyOf, windowOf, isHostHelper, takesNativeDrop, appOwnsDrop } = (dropGuard ??= initDropGuard());
  const doc = ownerDocOf(root), win = windowOf(doc);
  // A document with no browsing context, such as the JS differential runner's, has no page a file could replace.
  if (!win) return () => {};
  const html = htmlOf(doc);
  let guard = pageGuards.get(doc);
  if (!guard) {
    const zones = new Set();
    const cancel = event => {
      const dt = event.dataTransfer, types = dt?.types;
      if (!types?.includes('Files')) return;
      const path = event.composedPath();
      const el = path.find(isEl);
      if (!el) return;
      const pageBg = el === html || el === bodyOf(doc);
      if (!pageBg && !path.includes(root)) return;
      // A row built afresh has detached `el`, which was the host's served markup.
      const rebuilt = adoptTarget?.(path) === true;
      // The driver's acceptance probe must only hear from the drop bindings.
      if (event.exactProbe) return;
      if (!rebuilt && !pageBg && el !== root && !isView(el) && !isHostHelper(el, isView)) return;
      const isDrop = event.type === 'drop';
      if (appOwnsDrop(path, isView, declaredParent, webHatches) || takesNativeDrop(el, path, dt, isDrop)) return;
      for (const isMounted of zones) {
        if (!isMounted()) continue;
        // A zone on the path answers after this, writing its own effect (LLP 1094.002 D3), and a drop it takes keeps
        // its hover's. Cancelling here too keeps the file from the browser when the zone declines it, a handler
        // disables the zone, or a page listener stops the event before the zone hears it.
        event.preventDefault();
        if (!path.some(node => isConnectedOf(node) && node.exactDrop?.allowed())) dt.dropEffect = 'none';
        break;
      }
    };
    guard = { zones, cancel, win };
    pageGuards.set(doc, guard);
    // Capture on the window runs first, before the drop owners and before any listener the page adds can stop the event.
    for (const type of guardedEvents) guard.win.addEventListener(type, cancel, true);
  }
  guard.zones.add(mounted);
  return () => {
    if (!guard.zones.delete(mounted) || guard.zones.size) return;
    for (const type of guardedEvents) guard.win.removeEventListener(type, guard.cancel, true);
    pageGuards.delete(doc);
  };
}

// The primary presses a drag may begin from (LLP 1094.000 D8), which the wasm target's wait (views.js) and the drag-out
// listener (drag-out.js) both follow.

/** Whether `event` is at the point of `down`, within the pixel Chromium rounds a down's to. */
const atPoint = (down, event) => Math.abs(down?.x - event.clientX) <= 1 && Math.abs(down?.y - event.clientY) <= 1;
/** The element an event's `target` is, or the one holding it when it is text. */
export const elementOf = (target) => target?.nodeType === 1 ? target : target?.parentElement;
/** The light-DOM elements on the target's original dispatch path. */
export function lightDomDragPath(event) {
  const path = event.composedPath?.() ?? [];
  const start = path.indexOf(event.target);
  if (start < 0) return [];
  const elements = [];
  const isSlot = (el) => el.localName === 'slot' && el.namespaceURI === 'http://www.w3.org/1999/xhtml';
  for (const node of path.slice(start)) {
    if (node.nodeType === 1) elements.push(node);
    else if (node.nodeType === 11 && node.host) {
      // Past the retargeted event target, a shadow boundary closes a detour through an assigned slot.
      // A slot can also wrap that slot as fallback content, so prefer the entry reached by a jump.
      const entry = elements.findLastIndex((el, i) => isSlot(el) && elements[i - 1]?.parentNode !== el);
      const slot = entry < 0 ? elements.findLastIndex(isSlot) : entry;
      if (slot >= 0) elements.length = slot;
    }
  }
  return elements;
}
/** What `down` went down on, when `event` is at its point and `target`, where the browser began the drag, holds it. */
export const pressedAt = (down, event, target) => atPoint(down, event) && target.contains(down.target) ? down.target : null;

/** Record each image `dragstart`'s light-DOM path in `view` for `input` (`dragPathFrom`) when the host's window capture
 * listener runs, until `signal` aborts. `composedPath()` keeps its order when a later listener moves a node, but not the
 * parents a slot's detour is read through. One listener serves every observer of `input`, added with the first and
 * removed with the last. It is kept on `input`, which the wasm wait hands to the listener when it loads, since each of
 * the two bundles has its own copy of this module; the listener begins observing before the wait stops, so the
 * recorder keeps its place across the handoff. The window capture listeners the page adds after it run after it, as
 * every document and target listener does; one added to the window's capture before it runs first, and a node that one
 * moves is read as it moved. */
function recordDragPaths(input, view, signal) {
  if (!view?.addEventListener || signal?.aborted) return;
  let recorder = input.recorder;
  if (!recorder) {
    const stop = new AbortController(), paths = new WeakMap();
    view.addEventListener('dragstart', (event) => {
      if (event.isTrusted !== false && event.target?.localName === 'img') paths.set(event, lightDomDragPath(event));
    }, { capture: true, signal: stop.signal });
    recorder = input.recorder = { users: 0, stop, paths };
  }
  recorder.users++;
  signal?.addEventListener('abort', () => {
    if (--recorder.users) return;
    input.recorder = null;
    recorder.stop.abort();
  }, { once: true });
}

/** The light-DOM elements an image drag passed through, as `input`'s recorder took them when the host's window capture
 * listener ran, else as they are now. */
export const dragPathFrom = (input, event) => input?.recorder?.paths.get(event) ?? lightDomDragPath(event);

/** The most recent press still held where a drag at `target` began. */
const heldAt = (input, event, target = elementOf(event.target)) =>
  target && [...input.held.values()].findLast((press) => pressedAt(press, event, target));

/** The press a drag at `target` began from: the most recent one still held there, falling back to the last primary
 * down. */
export function downForDrag(input, event, target = elementOf(event.target)) {
  return heldAt(input, event, target) || input.last;
}

/** How long after a pen's or a finger's down or release its compatibility mouse event may come; a tap's come together
 * after it lifts, a long press's after its release. */
const COMPAT_MS = 500;
const expired = (press, now) => now - (press.release?.timeStamp ?? press.down.timeStamp) > COMPAT_MS;
const matchesMouseEvent = (point, event, target) => point && ((target != null && point.target === target) || atPoint(point, event));

/** Follows the primary presses in `root` until `signal` aborts, into `input`: each pointer type's held press
 * ({ type, down, target, x, y, mouse, field }), the last primary down, the field it went down in, and the drag in
 * progress from its `dragstart` to its `dragend` ({ press, start, cancelled, source }). `changed` hears each down and
 * each release of a field no longer the last down's. The wasm wait hands its `input` to the listener when it loads. */
export function observeDragInput(root, signal, input = { held: new Map() }, changed = () => {}) {
  const { held } = input, compat = input.compat ??= new Set();
  recordDragPaths(input, root.defaultView, signal);
  // A pen's or a finger's compatibility mouse events name no pointer, so pairing them with a press is a heuristic: by
  // point, or else by target, the earliest pending press first. A pair the browser delays or suppresses, or that
  // another script stops before the document, can shift the pairing of those after it. A finger's `mousedown` can
  // come before release (Pointer Events 3 §11.3). A finger still held is a fallback so a pen gets its own pair.
  // A compatibility `mouseup` follows release. Preventing `pointerdown` suppresses both mouse events (§11).
  const compatFor = (event, target) => {
    const up = event.type === 'mouseup';
    const pending = [...compat].filter((press) => press.sawMouseDown === up && (!up || press.release)
      && !press.down.defaultPrevented && !expired(press, event.timeStamp));
    const match = (candidates) => candidates.find((press) => atPoint(press, event) || atPoint(press.release, event))
      ?? candidates.find((press) => target != null && (press.target === target || press.release?.target === target));
    const unreleasedTouch = (press) => press.type === 'touch' && !press.release;
    return match(pending.filter((press) => !unreleasedTouch(press)))
      ?? match(pending.filter((press) => unreleasedTouch(press) && held.get('touch') === press));
  };
  const down = (event) => {
    if (event.isTrusted === false) return;
    const primary = event.isPrimary !== false && !(event.button > 0);
    // A new primary press supersedes an unreleased press of its type. Any button on the same pointer also retires
    // that pointer's unreleased press, so a barrel button's release cannot revive it.
    if (event.type === 'pointerdown' && event.pointerType && event.pointerType !== 'mouse') {
      for (const pending of compat) {
        const same = pending.type === event.pointerType && (primary || pending.down.pointerId === event.pointerId);
        if (same && !pending.release) compat.delete(pending);
      }
    }
    if (!primary) return;
    const target = elementOf(event.target);
    if (!target) return;
    // WebKit can send a standalone `mousedown` after a drag (Measured under Playwright).
    if (event.type === 'mousedown') {
      const mouse = held.get('mouse');
      if (mouse?.down.type === 'pointerdown' && !mouse.sawMouseDown && !mouse.down.defaultPrevented
          && matchesMouseEvent(mouse, event, target)) {
        mouse.sawMouseDown = true;
        return;
      }
      const press = compatFor(event, target);
      if (press) press.sawMouseDown = true;
      if (press || mouse) return;
    }
    const type = event.type === 'mousedown' ? 'mouse' : event.pointerType || 'mouse';
    const press = { type, down: event, target, x: event.clientX, y: event.clientY, mouse: type === 'mouse',
      field: target.closest(DRAG_FIELDS), sawMouseDown: event.type === 'mousedown' };
    // Keep the most recent down last, including when a new press replaces the same pointer type.
    held.delete(type);
    held.set(type, press);
    if (!press.mouse) {
      // A press can get a fresh window at release even after blur took it out of `held`.
      for (const pending of compat) {
        if (pending.release && expired(pending, event.timeStamp)) compat.delete(pending);
      }
      compat.add(press);
    }
    input.last = press;
    input.field = press.field;
    changed(input);
  };
  const end = (press) => {
    if (!press || held.get(press.type) !== press) return;
    held.delete(press.type);
    if (press.mouse && input.last === press) input.last = null;
    if (press.field && press.field !== input.field) changed(input);
  };
  const up = (event) => {
    // A chord's last `pointerup` names whichever button was released last, and ends the press with no button left down.
    const last = event.type === 'pointercancel' || (event.type === 'pointerup' && event.buttons === 0);
    if (event.isTrusted === false || event.isPrimary === false || (event.button > 0 && !last)) return;
    if (event.type === 'mouseup') {
      const press = compatFor(event, elementOf(event.target));
      if (press) compat.delete(press);
      else {
        const mouse = held.get('mouse');
        if (mouse?.down.type === 'mousedown') end(mouse);
      }
      return;
    }
    // A press a `blur` ended keeps its pending compatibility events until its pointer's release or cancel.
    const type = event.pointerType || 'mouse', heldPress = held.get(type);
    const ofPointer = (press) => press?.down.type === 'pointerdown' && press.down.pointerId === event.pointerId && !press.release;
    const press = ofPointer(heldPress) ? heldPress : [...compat].findLast((pending) => pending.type === type && ofPointer(pending));
    if (!press) return;
    if (event.type === 'pointercancel') compat.delete(press);
    else if (compat.has(press)) {
      press.release = { target: elementOf(event.target), x: event.clientX, y: event.clientY, timeStamp: event.timeStamp };
    }
    end(press);
  };
  const capture = { capture: true, signal };
  for (const type of ['pointerdown', 'mousedown']) root.addEventListener(type, down, capture);
  for (const type of ['pointerup', 'pointercancel', 'mouseup']) root.addEventListener(type, up, capture);
  // Releasing the primary button while another is held sends a move (Pointer Events 3, "Chorded button interactions").
  // The page can miss a mouse release outside the window. The last down's field still keeps its protection.
  root.addEventListener('pointermove', (event) => {
    if (event.isTrusted !== false && event.pointerType === 'mouse' && (event.buttons & 1) === 0) end(held.get('mouse'));
  }, capture);
  // A window that loses focus may miss a held press's release, so it ends them all; the last down's field keeps its
  // protection. A script's `blur` is no release.
  root.defaultView?.addEventListener('blur', (event) => {
    if (event.isTrusted !== false) for (const press of [...held.values()]) end(press);
  }, { signal });
  // A drag's end ends only the press held where it began, which its release may already have ended, and drops that
  // press's pending compatibility events. Its start leaves them: a later listener can cancel `dragstart`, and a drag
  // that begins sends the pointer `pointercancel` (Pointer Events 3, "Suppressing a pointer event stream"). WebKit can
  // send `dragend` only to a source removed during the drag. Keep its capture listener in registration order across
  // the wasm handoff, and let the newest live observer finish the drag.
  const hearSource = (drag) => {
    if (signal?.aborted) return;
    if (!drag.observers.size) {
      const onEnd = (event) => {
        if (event.isTrusted !== false) [...drag.observers.values()].at(-1)?.(drag);
      };
      drag.source.addEventListener('dragend', onEnd, true);
      drag.forgetSource = () => drag.source.removeEventListener('dragend', onEnd, true);
    }
    const forget = () => {
      signal?.removeEventListener('abort', forget);
      drag.observers.delete(forget);
      if (!drag.observers.size) drag.forgetSource();
    };
    drag.observers.set(forget, dragEnded);
    signal?.addEventListener('abort', forget);
  };
  const leave = (drag) => {
    for (const forget of drag.observers.keys()) forget();
    if (input.drag === drag) input.drag = null;
  };
  const dragEnded = (drag) => {
    leave(drag);
    // A cancelled start began no drag, so a `dragend` WebKit still sends its removed source ends nothing. Whether it
    // was cancelled is read when this observer's zero-delay timer after the start runs, or live for an end WebKit sends
    // before then.
    if (drag.cancelled ?? drag.start.defaultPrevented) return;
    compat.delete(drag.press);
    end(drag.press);
  };
  if (input.drag) hearSource(input.drag);
  root.addEventListener('dragstart', (event) => {
    if (event.isTrusted === false) return;
    if (input.drag) leave(input.drag);
    const press = heldAt(input, event);
    if (!press) return;
    // The browser's source, inside an open shadow root too, where the event's target is its host: WebKit sends a
    // removed source alone its `dragend`.
    const source = event.composedPath?.()[0] ?? event.target;
    const drag = input.drag = { press, start: event, source, observers: new Map() };
    hearSource(drag);
    // A cancelled start begins no drag, so its source goes once the event's dispatch is over. The flag is read when this
    // zero-delay timer runs, so a script that calls `preventDefault` after dispatch, on a timer that runs earlier, makes
    // a drag that began read as cancelled.
    setTimeout(() => {
      drag.cancelled = event.defaultPrevented;
      if (drag.cancelled) leave(drag);
    });
  }, capture);
  root.addEventListener('dragend', (event) => {
    if (event.isTrusted !== false && input.drag) dragEnded(input.drag);
  }, capture);
  return input;
}
