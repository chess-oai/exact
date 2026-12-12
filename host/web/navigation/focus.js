import { root, log, liveById } from "./routes.js";
import { inertAncestor } from "./layers.js";
import { setFieldSelection, setFieldRangeText } from "./controls.js";
// A keyboard shortcut or a captured press dispatches exactly one click with its input provenance.
const inputClicks = new WeakSet();
export const isInputClick = event => inputClicks.has(event);
export const pressPointerType = event => ['mouse', 'pen', 'touch'].includes(event.pointerType) ? event.pointerType : '';
const replayedPresses = new WeakMap();
export const pressSample = event => replayedPresses.get(event) ?? event;
export function dispatchPressCopy(target, copy, sample) {
  replayedPresses.set(copy, sample);
  try { target.dispatchEvent(copy); } finally { replayedPresses.delete(copy); }
}
let focusStateKey, dom;
const focusKey = () => (focusStateKey ??= Symbol.for("exact.focusPreventScroll"));
const MAX_FOCUS_DEPTH = 64;
const MAX_ANCESTOR_DEPTH = 1024;
const propGetter = (proto, name) => (proto ? Object.getOwnPropertyDescriptor(proto, name)?.get ?? null : null);
const focusDom = () => (dom ??= {
  matches: typeof Element === "function" ? Element.prototype.matches : null,
  clientRects: typeof Element === "function" ? Element.prototype.getClientRects : null,
  focus: typeof HTMLElement === "function" ? HTMLElement.prototype.focus : null,
  blur: typeof HTMLElement === "function" ? HTMLElement.prototype.blur : null,
  ownerDoc: typeof Node === "function" ? propGetter(Node.prototype, "ownerDocument") : null,
  connected: typeof Node === "function" ? propGetter(Node.prototype, "isConnected") : null,
  parent: typeof Node === "function" ? propGetter(Node.prototype, "parentNode") : null,
  nodeType: typeof Node === "function" ? propGetter(Node.prototype, "nodeType") : null,
  localName: typeof Element === "function" ? propGetter(Element.prototype, "localName") : null,
  shadowRoot: typeof Element === "function" ? propGetter(Element.prototype, "shadowRoot") : null,
  id: typeof Element === "function" ? propGetter(Element.prototype, "id") : null,
  getAttribute: typeof Element === "function" ? Element.prototype.getAttribute : null,
});

// Read DOM properties through prototypes so named controls inside `<form>` cannot shadow them.
function readNode(getter, obj, prop) {
  if (!obj) return undefined;
  if (getter) {
    try { return getter.call(obj); } catch {}
  }
  return obj[prop];
}

const ownerDocOf = node => readNode(focusDom().ownerDoc, node, "ownerDocument") ?? null;
const isConnectedOf = node => Boolean(readNode(focusDom().connected, node, "isConnected"));
const parentNodeOf = node => readNode(focusDom().parent, node, "parentNode") ?? null;
const nodeTypeOf = node => readNode(focusDom().nodeType, node, "nodeType");
const localNameOf = el => {
  const name = readNode(focusDom().localName, el, "localName");
  return typeof name === "string" ? name : "";
};
const shadowRootOf = el => readNode(focusDom().shadowRoot, el, "shadowRoot") ?? null;
const idOf = el => {
  let exact = null;
  if (el) {
    const getAttr = focusDom().getAttribute;
    if (getAttr) {
      try { exact = getAttr.call(el, "data-exact-id"); } catch {}
    } else if (typeof el.getAttribute === "function") {
      exact = el.getAttribute("data-exact-id");
    }
  }
  if (typeof exact === "string" && exact) return exact;
  const id = readNode(focusDom().id, el, "id");
  return typeof id === "string" ? id : "";
};

function matchesSelector(el, selector) {
  if (!el) return false;
  const fn = focusDom().matches;
  if (fn) {
    try { return fn.call(el, selector); } catch {}
  }
  return typeof el.matches === "function" && el.matches(selector);
}

function clientRectsLength(el) {
  if (!el) return 0;
  const fn = focusDom().clientRects;
  if (fn) {
    try { return fn.call(el).length; } catch {}
  }
  return typeof el.getClientRects === "function" ? el.getClientRects().length : 0;
}

function invokeFocus(el, options) {
  if (typeof el.focus === "function") el.focus(options);
  else focusDom().focus?.call(el, options);
}

function invokeBlur(el) {
  if (typeof el.blur === "function") el.blur();
  else focusDom().blur?.call(el);
}

// Run cleanup on a new task rather than a microtask: Blink and WebKit perform a microtask
// checkpoint between listeners on a natively dispatched event and between `window` and
// element reactivation `focus` events, which still belong to the same browser task.
function scheduleTask(doc, fn) {
  const Channel = doc.defaultView?.MessageChannel ?? globalThis.MessageChannel;
  if (typeof Channel === "function") {
    const { port1, port2 } = new Channel();
    port1.onmessage = () => {
      port1.close();
      port2.close();
      fn();
    };
    port1.unref?.();
    port2.unref?.();
    port2.postMessage(null);
  } else {
    setTimeout(fn, 0);
  }
}

function pushOutgoingEvent(entry, event) {
  if (!event) return;
  entry.outgoingEvents = entry.outgoingEvents.filter(item => item.eventPhase);
  if (entry.outgoingEvents.length < MAX_FOCUS_DEPTH) entry.outgoingEvents.push(event);
}

function addComposedOrigins(entry, target, event) {
  entry.origins ??= new Set();
  entry.origins.add(target);
  const path = event?.composedPath?.();
  if (!path) return;
  for (let i = 0; i < path.length && i < MAX_ANCESTOR_DEPTH; i++) {
    const node = path[i];
    if (node === target) break;
    if (nodeTypeOf(node) === 1) entry.origins.add(node);
  }
}

function collectOrigins(active) {
  const origins = new Set();
  const originTypes = new Map();
  for (let node = active, depth = 0; node && depth < MAX_ANCESTOR_DEPTH; depth++) {
    origins.add(node);
    if (localNameOf(node) === "input" && typeof node.type === "string") {
      originTypes.set(node, node.type);
    }
    node = shadowRootOf(node)?.activeElement ?? null;
  }
  return { origins, originTypes };
}

function collectFrames(start) {
  const frames = [];
  let frameTarget = null, frameWin = null, frameDoc = null;
  let cur = start;
  for (let depth = 0; cur && depth < MAX_FOCUS_DEPTH; depth++) {
    if (localNameOf(cur) === "iframe") {
      frameTarget = null;
      frameWin = null;
      frameDoc = null;
      let childDoc = null, childWin = null;
      try {
        childDoc = cur.contentDocument;
        childWin = cur.contentWindow;
      } catch {
        break;
      }
      if (!childDoc || !childWin || typeof childWin.addEventListener !== "function") break;
      frames.push(childWin);
      const hasFocus = childDoc.hasFocus?.() === true;
      if (hasFocus) {
        frameWin = childWin;
        frameDoc = childDoc;
      }
      const inner = childDoc.activeElement;
      if (!inner || inner === childDoc.body || inner === childDoc.documentElement) break;
      if (hasFocus && localNameOf(inner) !== "iframe") frameTarget = inner;
      cur = inner;
    } else {
      cur = shadowRootOf(cur)?.activeElement ?? null;
    }
  }
  return { frames, frameTarget, frameWin, frameDoc };
}

const isDispatchingOutgoing = entry =>
  entry.outgoingEvents.some(event => event.eventPhase)
  || (entry.frameTarget !== null && !entry.frameLeft)
  || (entry.frameWin !== null && !entry.frameWinLeft);

// True while `entry` has not yet moved past its outgoing blur/focusout phase, so a nested
// focus and blur of `entry.el` inside an outgoing handler keeps `entry` alive for a resumed outer focus.
const inOutgoingPhase = entry =>
  isDispatchingOutgoing(entry) || (entry.origins !== null && !entry.blurred);

function originLostInternalTarget(entry) {
  if (!entry.blurred || !entry.origins) return false;
  for (const node of entry.origins) {
    if (!isConnectedOf(node)) return true;
    const prevType = entry.originTypes?.get(node);
    if (prevType !== undefined && node.type !== prevType) return true;
  }
  return false;
}

function matchesOrigin(state, entry, relatedTarget) {
  if (!entry.origins) {
    // Firefox exposes an explicitly focused `<html tabindex="-1">` as `relatedTarget`
    // without matching `:focus` or firing `blur` on it.
    return relatedTarget === null
      || (entry.active === state.doc.documentElement && relatedTarget === entry.active);
  }
  if (relatedTarget !== null) {
    if (entry.origins.has(relatedTarget)) return true;
    // A blurred control whose internal UA or closed-shadow focus target detached or was
    // reparented during `blur` exposes that node as `relatedTarget`.
    return entry.blurred !== null
      && ownerDocOf(relatedTarget) === state.doc
      && (!isConnectedOf(relatedTarget) || entry.blurTarget === entry.el);
  }
  return originLostInternalTarget(entry);
}

function reconcileFramesOnWindowFocus(state) {
  for (const other of state.pending) {
    if (other.frameWin !== null) other.frameWinLeft = true;
    if (other.frameTarget !== null && other.frameDoc
      && !other.frameDoc.hasFocus?.()
      && other.frameDoc.activeElement !== other.frameTarget) {
      other.frameLeft = true;
    }
  }
}

function pendingForEvent(state, el, relatedTarget) {
  for (let i = state.pending.length - 1; i >= 0; i--) {
    const entry = state.pending[i];
    if (entry.el !== el) continue;
    if (isDispatchingOutgoing(entry)) continue;
    if (matchesOrigin(state, entry, relatedTarget)) return entry;
  }
  return null;
}

function flushAfterFocus(state, el) {
  if (!state.afterFocus.length) return;
  const run = [];
  state.afterFocus = state.afterFocus.filter(item => {
    if (el && item.el !== el) return true;
    run.push(item.fn);
    return false;
  });
  for (const fn of run) fn();
}

// Weakly held: Firefox and WebKit fire no `blur` when a focused element is removed.
const focused = state => state.focused?.el.deref() ?? null;

function stopWatching(state) {
  state.observer?.disconnect();
  state.chain = null;
}

function recordsDetached(state, records) {
  const chain = state.chain;
  if (!chain) return false;
  for (const record of records) {
    for (const node of record.removedNodes) {
      if (chain.has(node)) return true;
    }
  }
  return false;
}

function watchAncestors(state, el) {
  stopWatching(state);
  if (!el || !isConnectedOf(el) || !state.Observer) return;
  // Firefox and WebKit fire no `blur` on DOM removal; watch only the focused element's
  // direct ancestor chain so removal (including synchronous remove + reinsert) clears it.
  // State-preserving `moveBefore()` also emits a removal record while keeping focus, so
  // `handleDetached` re-watches the moved chain instead of clearing `preventScroll`.
  state.observer ??= new state.Observer(records => handleDetached(state, records));
  const chain = new Set();
  for (let node = el, depth = 0; node && depth < MAX_ANCESTOR_DEPTH; depth++) {
    const parent = parentNodeOf(node);
    if (parent) {
      chain.add(node);
      state.observer.observe(parent, { childList: true });
      node = parent;
    } else if (node.host) {
      node = node.host;
    } else {
      break;
    }
  }
  state.chain = chain.size ? chain : null;
}

function handleDetached(state, records, refocusing = false) {
  if (!records.length || !recordsDetached(state, records)) return;
  const el = focused(state);
  if (!refocusing && el && isConnectedOf(el) && state.doc.activeElement === el) {
    watchAncestors(state, el);
    return;
  }
  setFocused(state, null);
}

function flushDetached(state, refocusing = false) {
  if (!state.observer || !state.chain) return;
  handleDetached(state, state.observer.takeRecords(), refocusing);
}

function setFocused(state, el, prevent = false) {
  stopWatching(state);
  state.focused = el ? { el: new WeakRef(el), prevent, windowBlurred: false, blurSeq: 0 } : null;
  if (el && prevent) watchAncestors(state, el);
}

function markUnseenBlur(state, target, timeStamp) {
  const prev = state.unseen.get(target);
  if (prev === undefined && state.unseen.size >= MAX_FOCUS_DEPTH) return;
  const at = typeof timeStamp === "number" ? timeStamp : 0;
  state.unseen.set(target, prev === undefined ? at : Math.max(prev, at));
  if (!state.unseenScheduled) {
    state.unseenScheduled = true;
    scheduleTask(state.doc, () => {
      state.unseenScheduled = false;
      state.unseen.clear();
    });
  }
}

function focusState(doc) {
  let state = doc[focusKey()];
  if (state) return state;
  // `focused` is the element focus last moved to and whether the request that moved it
  // there prevented scroll. Requests nest: the innermost pending request whose outgoing
  // focus matches `relatedTarget` is the one that moved focus to `target`.
  const Observer = doc.defaultView?.MutationObserver ?? globalThis.MutationObserver ?? null;
  const init = doc.activeElement;
  const initialActive = init && ((init !== doc.body && init !== doc.documentElement) || matchesSelector(init, ":focus"))
    ? new WeakRef(init)
    : null;
  state = {
    doc,
    focused: null,
    initialActive,
    chain: null,
    observer: null,
    Observer,
    pending: [],
    calls: [],
    afterFocus: [],
    unseen: new Map(),
    unseenScheduled: false,
    focusSeq: 0,
  };
  // Capture on `window` when present so document or element listeners run after Exact and
  // stopping propagation on them cannot hide `blur`, `focusout` or `focus` from tracking.
  const blurRoot = typeof doc.defaultView?.addEventListener === "function" ? doc.defaultView : doc;
  const noteOutgoing = (target, event) => {
    const isBlur = event.type === "blur";
    const related = event.relatedTarget ?? null;
    for (const other of state.pending) {
      if (other.blurred === target) {
        pushOutgoingEvent(other, event);
        addComposedOrigins(other, target, event);
      } else if (!other.blurred && (other.origins?.has(target) || (!other.origins && other.active === target))) {
        other.blurred = target;
        if (isBlur) other.blurTarget = related;
        pushOutgoingEvent(other, event);
        addComposedOrigins(other, target, event);
      } else if (!isBlur && other.blurred !== null && related === other.el && other.blurTarget === other.el) {
        // A closed-shadow control reparented into the document during `blur` fires `focusout`
        // on itself with `relatedTarget === other.el`.
        pushOutgoingEvent(other, event);
        addComposedOrigins(other, target, event);
      } else if (isBlur && other.blurred !== null && target !== other.el) {
        other.blurTarget = null;
      }
    }
  };
  blurRoot.addEventListener("focus", event => {
    if (!event.isTrusted) return;
    const target = event.target;
    if (doc.defaultView && target === doc.defaultView) {
      reconcileFramesOnWindowFocus(state);
      const cur = focused(state);
      if (cur && doc.activeElement !== cur) {
        setFocused(state, null);
      } else if (state.focused?.windowBlurred) {
        const snap = state.focused;
        const seq = snap.blurSeq;
        scheduleTask(doc, () => {
          if (state.focused === snap && snap.blurSeq === seq) snap.windowBlurred = false;
        });
      }
      return;
    }
    flushDetached(state, doc.activeElement === target && focused(state) === target);
    // Stale or non-element focus (e.g. Firefox's document focus when leaving an iframe).
    if (doc.activeElement !== target) return;
    state.initialActive = null;
    // If an outgoing element regained focus during its blur, any request waiting on that
    // blur was aborted and cannot own a later focus.
    state.pending = state.pending.filter(other => other.blurred !== target && !other.origins?.has(target));
    for (const other of state.pending) {
      if (other.el !== target) other.blurTarget = null;
    }
    const entry = pendingForEvent(state, target, event.relatedTarget ?? null);
    if (!entry && focused(state) === target) {
      // Window reactivation: keep the option the element held before the window blurred.
      if (state.focused.windowBlurred && event.relatedTarget === null && doc.hasFocus?.() !== false) {
        state.focused.windowBlurred = false;
        return;
      }
      // Confirmed stale event: an earlier listener moved focus away and back while an outer
      // `focusNode` or an incoming `focus` event (whose blur ran before Exact saw it) was dispatching.
      const superseded = state.calls.some(call =>
        call.el === target && state.focusSeq > call.seq && !isDispatchingOutgoing(call.entry)
      );
      const unseenAt = state.unseen.get(target);
      const unseenStale = unseenAt !== undefined && (typeof event.timeStamp === "number" ? event.timeStamp : 0) <= unseenAt;
      if (superseded || unseenStale) {
        if (unseenStale) state.unseen.delete(target);
        return;
      }
    }
    state.focusSeq++;
    if (entry) entry.matchedSeq = state.focusSeq;
    setFocused(state, target, entry?.prevent === true);
    // Consume the matched request and retire any outer request for `target` that is not
    // still paused inside its outgoing blur/focusout phase.
    state.pending = state.pending.filter(other => other !== entry && (other.el !== target || inOutgoingPhase(other)));
    flushAfterFocus(state, target);
  }, true);
  blurRoot.addEventListener("blur", event => {
    if (!event.isTrusted) return;
    const prev = focused(state);
    flushDetached(state);
    const target = event.target;
    if (doc.defaultView && target === doc.defaultView) {
      if (focused(state) !== null && doc.activeElement === focused(state)) {
        state.focused.windowBlurred = true;
        state.focused.blurSeq++;
      }
      return;
    }
    // The document's blur or an element blur that kept activeElement leaves focus in place.
    if (target === doc || doc.activeElement === target) return;
    if (prev === target && (focused(state) === target || !isConnectedOf(target))) {
      if (focused(state) === target) setFocused(state, null);
    } else if (state.initialActive?.deref() === target) {
      state.initialActive = null;
    } else if (nodeTypeOf(target) === 1) {
      markUnseenBlur(state, target, event.timeStamp);
    }
    // A request whose element has taken focus and lost it cannot account for a later focus;
    // keep requests still in their outgoing blur phase so a resumed outer focus still matches.
    state.pending = state.pending.filter(other => other.el !== target || inOutgoingPhase(other));
    noteOutgoing(target, event);
  }, true);
  blurRoot.addEventListener("focusout", event => {
    if (!event.isTrusted) return;
    const target = event.target;
    if (target === doc.defaultView || target === doc) return;
    if (focused(state) === target && doc.activeElement !== target) setFocused(state, null);
    noteOutgoing(target, event);
  }, true);
  return (doc[focusKey()] = state);
}

/** Focus `el` for a Contract focus command or editor replacement, remembering `preventScroll`. */
export function focusNode(el, options) {
  if (!el) return;
  const doc = ownerDocOf(el), prevent = options?.preventScroll === true;
  // Focusing an element that is already focused does not move focus; keep the
  // option from the call that moved focus to it.
  if (!doc || doc.activeElement === el) {
    invokeFocus(el, options);
    return;
  }
  const state = doc[focusKey()] ?? (prevent ? focusState(doc) : null);
  if (!state || state.pending.length >= MAX_FOCUS_DEPTH || state.calls.length >= MAX_FOCUS_DEPTH) {
    invokeFocus(el, options);
    return;
  }
  flushDetached(state);
  if (focused(state) && doc.activeElement !== focused(state)) setFocused(state, null);
  const active = doc.activeElement;
  const candidate = active && active !== doc.body ? active : null;
  const { frames, frameTarget, frameWin, frameDoc } = candidate && candidate !== doc.documentElement
    ? collectFrames(candidate)
    : { frames: [], frameTarget: null, frameWin: null, frameDoc: null };
  // Directly focused iframes fail `:focus` in Chromium and WebKit; Chromium matches
  // `:focus-within` on the iframe, and `noteOutgoing` adopts `candidate` if it blurs.
  // When focus is inside a child iframe or nested inside an outer request, adopt on blur only.
  const hasDirectFocus = active && (
    (matchesSelector(active, ":focus") && frameTarget === null)
    || (localNameOf(active) === "iframe" && frameTarget === null && !state.pending.length && matchesSelector(active, ":focus-within"))
  );
  const { origins, originTypes } = hasDirectFocus ? collectOrigins(active) : { origins: null, originTypes: null };
  const entry = {
    el,
    prevent,
    active: candidate,
    origins,
    originTypes,
    blurred: null,
    blurTarget: null,
    outgoingEvents: [],
    frameTarget,
    frameLeft: false,
    frameWin,
    frameDoc,
    frameWinLeft: false,
    matchedSeq: null,
  };
  const cleanups = [];
  for (const win of frames) {
    const onFrameBlur = event => {
      if (!event.isTrusted) return;
      pushOutgoingEvent(entry, event);
      if (event.target === entry.frameTarget) entry.frameLeft = true;
      if (event.target === entry.frameWin) entry.frameWinLeft = true;
      // An outgoing frame blur/focusout arriving after `entry` already claimed focus in the
      // parent means focus moved from an earlier listener on that frame event.
      if (entry.matchedSeq !== null && entry.matchedSeq === state.focusSeq
        && doc.activeElement === entry.el && focused(state) === entry.el) {
        setFocused(state, entry.el, false);
      }
    };
    win.addEventListener("blur", onFrameBlur, true);
    win.addEventListener("focusout", onFrameBlur, true);
    cleanups.push(() => {
      win.removeEventListener("blur", onFrameBlur, true);
      win.removeEventListener("focusout", onFrameBlur, true);
    });
  }
  const focusSeqBefore = state.focusSeq;
  const call = { el, entry, seq: focusSeqBefore };
  state.calls.push(call);
  state.pending.push(entry);
  try {
    invokeFocus(el, options);
  } finally {
    for (const off of cleanups) off();
    const callAt = state.calls.lastIndexOf(call);
    if (callAt >= 0) state.calls.splice(callAt, 1);
    const at = state.pending.lastIndexOf(entry);
    if (at >= 0) state.pending.splice(at, 1);
    if (state.focusSeq === focusSeqBefore && doc.activeElement === el) {
      state.focusSeq++;
      setFocused(state, el, prevent);
    }
    flushAfterFocus(state, state.pending.length ? el : null);
  }
}

/** Defer an editor replacement until Exact's capture `focus` listener records `el`'s request. */
export function deferFocusReplace(el, fn) {
  const doc = ownerDocOf(el), state = doc?.[focusKey()];
  if (!state || !state.pending.length) return false;
  flushDetached(state);
  if (doc.activeElement !== el || focused(state) === el) return false;
  if (!state.pending.some(entry => entry.el === el)) return false;
  if (!state.afterFocus.some(item => item.el === el && item.fn === fn) && state.afterFocus.length < MAX_FOCUS_DEPTH) {
    state.afterFocus.push({ el, fn });
  }
  return true;
}

export function blurNode(id) {
  const active = document.activeElement;
  if (active && active !== document.body && (id == null || idOf(active) === id)) {
    invokeBlur(active);
  }
}

export function focusPreventedScroll(el) {
  if (!el) return false;
  const doc = ownerDocOf(el), state = doc?.[focusKey()];
  if (!state) return false;
  flushDetached(state);
  return doc.activeElement === el && focused(state) === el && state.focused.prevent;
}
function invokeClick(target) {
  if (typeof target.click === "function") return target.click();
  target.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, composed: true }));
}

export function clickFromInput(target, trusted, sample) {
  if (!trusted) {
    if (!sample) return invokeClick(target);
    let copy;
    const remember = event => { copy = event; replayedPresses.set(copy, sample); };
    target.addEventListener('click', remember, { capture: true, once: true });
    try { return invokeClick(target); }
    finally {
      target.removeEventListener('click', remember, true);
      if (copy) replayedPresses.delete(copy);
    }
  }
  if (target.matches(':disabled')) return invokeClick(target);
  // Focus and the browser's default action see the same replay click as before.
  const click = new PointerEvent('click', {
    bubbles: true, cancelable: true, composed: true, pointerId: -1,
  });
  inputClicks.add(click);
  try {
    if (sample) dispatchPressCopy(target, click, sample);
    else target.dispatchEvent(click);
  } finally { inputClicks.delete(click); }
}

export function focusController({ ready, elements, inert, removed = (el) => !el.isConnected }) {
  const processed = new WeakSet(), outgoing = new WeakMap();
  let pointerTarget = null, restarting = false;
  const autofocus = () => {
    if (restarting || !ready()) {
      return;
    }
    for (const el of elements()) {
      if (processed.has(el) || !el.exactAutofocus || !el.getClientRects().length || inert(el) || el.matches(":disabled") || getComputedStyle(el).visibility !== "visible") {
        continue;
      }
      processed.add(el);
      // Once per mount, including a refused autofocus.
      const active = document.activeElement;
      if (active && active !== document.body && active !== pointerTarget && !(active.matches("[data-gpu-input]") && active.contains(el))) {
        return;
      }
      el.setAttribute("autofocus", "");
      el.focus();
      return;
    }
  };
  // A carried restart (dev reload, delivered update) keeps focus at its place in the runner's tree — index among siblings at each level, and type — and autofocuses nothing it rebuilt.
  const keep = (tree, id) => {
    const nodes = new Map(tree.nodes?.map((n) => [n.id, n])), path = [];
    for (let n = nodes.get(id); n; n = nodes.get(n.parent)) {
      path.unshift((n.parent == null ? tree.roots : nodes.get(n.parent)?.children ?? []).indexOf(n.id));
    }
    return nodes.has(id) && !path.includes(-1) ? {
      path,
      type: nodes.get(id).type
    } : null;
  };
  const restart = (kept, apply, tree, view) => {
    if (kept === undefined) {
      return apply();
    }
    // a fresh boot autofocuses (LLP 1035.000 D9)
    try {
      restarting = true;
      apply();
    } finally {
      restarting = false;
      for (const el of elements()) {
        if (el.exactAutofocus) {
          processed.add(el);
        }
      }
    }
    const t = kept && tree(), nodes = new Map(t?.nodes?.map((n) => [n.id, n]));
    const [, id] = kept?.path.reduce(([ids], i) => [nodes.get(ids?.[i])?.children, ids?.[i]], [t.roots]) ?? [];
    const el = id != null && nodes.get(id)?.type === kept.type ? view(id) : null;
    if (el?.isConnected && el.getClientRects().length && !inert(el) && !el.matches(":disabled")) {
      el.focus({ preventScroll: true });
    }
  };
  return {
    autofocus,
    keep,
    restart,
    detached(el, event) {
      const pending = outgoing.get(event.target);
      if (!pending || pending.event && pending.event !== event) {
        return false;
      }
      pending.event = event;
      const held = pending.path.delete(el);
      if (!pending.path.size) {
        outgoing.delete(event.target);
      }
      return held;
    },
    blur(el, dispatch) {
      const path = [];
      for (let at = el; at; at = at.parentElement) {
        path.push(at);
      }
      dispatch();
      // Only the subtree detached by this blur hears the following DOM focusout.
      const pending = new Set();
      for (const at of path) {
        if (!removed(at)) {
          break;
        }
        if (at.exactHandlers?.includes("focusout")) {
          pending.add(at);
        }
      }
      if (pending.size) {
        outgoing.set(el, {
          path: pending,
          event: null
        });
      }
    },
    press(event, el, dispatch) {
      event.stopPropagation();
      const canvas = el.closest("[data-gpu-input]");
      const previous = pointerTarget;
      pointerTarget = event.detail > 0 ? el : null;
      try {
        dispatch();
        // Blur handlers must not retire the press target before dispatch.
        const removed = !el.isConnected && document.activeElement === document.body;
        if (el instanceof HTMLButtonElement && (pointerTarget && document.activeElement === el || removed) && el.getAttribute("role") !== "slider" && !el.hasAttribute("data-action")) {
          if (canvas?.isConnected) {
            event.preventDefault();
            canvas.focus({ preventScroll: true });
            pointerTarget = canvas;
          }
        }
        autofocus();
      } finally {
        pointerTarget = previous;
      }
    }
  };
}
// Field and focus commands run after the batch's nodes and values commit; their handlers may dispatch an action.
// `aim(to, from)` hears each focus move a command makes, whatever holds the focus: `to` the element that takes it (null
// for a blur), `from` the id of the one a `blur(id)` takes it from (undefined: whichever holds it). A served page that
// replays early events reads it (document-glue.js), where the focus may have moved on since they were made.
export function runFocusCommands(commands, { root, ready, inertAncestor, log, aim }) {
  for (const { name, args } of commands) {
    if (name === "scrollIntoView") {
      // `Element.scrollIntoView()` by the element's id, after the batch's layout (minesweeper F3)
      const el = liveById(args?.[0], root);
      if (el) {
        el.scrollIntoView({
          block: args[1] ?? "start",
          inline: args[2] ?? "nearest",
          behavior: args[3] ?? "auto"
        });
      } else {
        log(`scrollIntoView "${args?.[0]}" refused: no live node with that id`);
      }
      continue;
    }
    if (name === "blur") {
      // `blur()` drops whatever holds focus; `blur(id)` only when that node holds it.
      if (ready) aim?.(null, args?.length ? args[0] : undefined);
      if (ready) blurNode(args?.length ? args[0] : null);
      continue;
    }
    if (name === "removeAllRanges") {
      getSelection()?.removeAllRanges();
      continue;
    }
    if (name === "setSelectionRange") {
      setFieldSelection(liveById(args?.[0], root), args, log);
      continue;
    }
    if (name === "setRangeText") {
      setFieldRangeText(liveById(args?.[0], root), args, log);
      continue;
    }
    const selectText = name === "selectText";
    const preventScroll = !selectText && args?.length === 2 && args[1] === true;
    if (!ready || typeof args?.[0] !== "string" || (args.length !== 1 && (selectText || args.length !== 2 || typeof args[1] !== "boolean"))) {
      continue;
    }
    const el = liveById(args[0], root);
    const reason = !el ? "no live node with that id" : !isConnectedOf(el) ? "not mounted" : matchesSelector(el, ":disabled,[disabled]") ? "disabled" : inertAncestor(el) ? "inert ancestor" : !clientRectsLength(el) ? "zero size" : getComputedStyle(el).visibility !== "visible" ? "hidden ancestor" : null;
    if (reason) {
      log(`focus "${args[0]}" refused: ${reason}`);
      continue;
    }
    if (selectText && typeof el.select !== "function") {
      log(`selectText "${args[0]}" refused: not a text editor`);
      continue;
    }
    const focusOptions = preventScroll ? { preventScroll: true } : undefined;
    // Only an element that takes the focus moves it (a label, or a node with no tabindex, takes none), whether or not
    // its focus handlers then move the focus on.
    if (aim) {
      let took = document.activeElement === el;
      const taken = () => { took = true; };
      el.addEventListener?.("focus", taken);
      try {
        focusNode(el, focusOptions);
      } finally {
        el.removeEventListener?.("focus", taken);
      }
      if (took || document.activeElement === el) aim(el);
    } else {
      focusNode(el, focusOptions);
    }
    if (selectText && document.activeElement === el) {
      el.select();
    }
  }
}
