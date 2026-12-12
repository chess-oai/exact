// The first enabled element under the pointer holds its moves. Every enabled
// ancestor with a down, up or cancel handler also holds its end. Fix that path
// before the down runs, as the native hosts do (LLP 1005 §3). Mouse and pen
// contacts capture the pointer on the pressed element so drags continue past
// the window edge and over iframes, reconciling capture-retargeted clicks on
// lift. Moves go out at most once a frame, the latest.

// The record: the point from the element's content box in its own CSS px
// (a scale undone), DOM's button, buttons and pressure, the device and its id, the
// viewport point (`frame()`'s space, LLP 1094 D11), the modifiers and primary status.
import { inertAncestor, suppressPointerClick, capturePointer, recapturePointer, holdsPointerCapture, releaseCapturedPointer, reconcileCapturedClick } from './navigation.js';
import { Portals } from './mount.js';
export function record(e, ev, lifted = false, button = ev.button ?? -1) {
  const r = e.getBoundingClientRect(), cs = getComputedStyle(e);
  const sx = e.offsetWidth ? r.width / e.offsetWidth : 1, sy = e.offsetHeight ? r.height / e.offsetHeight : 1;
  const left = parseFloat(cs.borderLeftWidth) + parseFloat(cs.paddingLeft), top = parseFloat(cs.borderTopWidth) + parseFloat(cs.paddingTop);
  const type = ev.pointerType === "pen" || ev.pointerType === "touch" ? ev.pointerType : "mouse";
  return [(ev.clientX - r.left) / (sx || 1) - left, (ev.clientY - r.top) / (sy || 1) - top,
    button, lifted ? 0 : ev.buttons, lifted ? 0 : Math.min(1, Math.max(0, ev.pressure || 0)), type, ev.pointerId ?? 1, ev.clientX, ev.clientY, ev.shiftKey, ev.ctrlKey, ev.altKey, ev.metaKey, ev.type !== "contextmenu" && ev.isPrimary === true];
}
let walking = false, holdOrder = 0;
// Each holding element's end handler, with its contacts, for `cancelStale`.
const holders = new Map();
// A contact whose end reached no document listener (the browser sent it to a detached node) is stale: a down that
// reuses its id cancels it at its last point on every holder, innermost first, before that down is held.
const cancelStale = id => {
  const stale = [];
  for (const [up, contacts] of holders) { const c = contacts.get(id); if (c) stale.push([c.seq, up]); }
  const cancel = { type: "pointercancel", pointerId: id };
  for (const [, up] of stale.sort((a, b) => a[0] - b[0])) up(cancel, true);
};
export function pointer(e, kind, f) {
  // A server render has no window and no pointer to observe.
  if (typeof window === "undefined") return;
  if (!walking) {
    walking = true;
    // Every holder is fixed before any down runs, as the native hosts fix the path: a node a handler further in disables still hears the up.
    // A scripted `Event` with no `pointerId` is no pointer's, so it ends no stale contact.
    document.addEventListener("pointerdown", ev => { if (ev.pointerId !== undefined) cancelStale(ev.pointerId); const path = Portals?.path(ev) ?? ev.composedPath(); for (const n of path) n.$pointer?.hold(ev); for (const n of path) n.$pointer?.down(ev); }, true);
  }
  let s = e.$pointer;
  if (!s) {
    s = e.$pointer = { contacts: new Map(), hover: { move: null, spent: false }, frame: 0 };
    const live = () => e.isConnected && !e.closest("[data-exiting]");
    const flushOne = c => { const m = c.move; c.move = null; if (m && live()) s.pointermove?.(() => record(e, m)); };
    // A move goes out in its own event unless one went out for that contact since the last animation frame; then
    // the latest goes at the next frame. Chromium and Firefox deliver moves aligned to frames, so each goes out as it comes.
    const tick = () => {
      s.frame = 0;
      let more = false;
      for (const c of [...s.contacts.values(), s.hover]) { c.spent = c.move !== null; flushOne(c); if (c.spent) more = true; }
      if (more) s.frame = requestAnimationFrame(tick);
    };
    const moved = (c, ev) => {
      c.last = ev; c.move = ev;
      if (!c.spent) { c.spent = true; flushOne(c); }
      if (!s.frame) s.frame = requestAnimationFrame(tick);
    };
    // While held, each contact anywhere in the document: the owner's moves, and every holder's latest point, which a
    // blur's cancel reports. A mouse or pen move with no button down comes after a lift no document listener heard:
    // the pending held move goes out, and the move itself is hover (below).
    const held = ev => {
      const c = s.contacts.get(ev.pointerId);
      if (!c) return;
      if (ev.buttons === 0 && ev.pointerType !== "touch") return flushOne(c);
      c.last = ev;
      if (c.owner && s.pointermove) moved(c, ev);
    };
    const ends = [["pointerup", document], ["pointercancel", document], ["lostpointercapture", document], ["pointerout", document], ["blur", window]];
    const detach = () => {
      for (const [type, target] of ends) target.removeEventListener(type, up, target === document);
      document.removeEventListener("pointermove", held, true);
      holders.delete(up);
    };
    // `stale`: from `cancelStale`, which reports the contact's last point and leaves the click to the down that ended it.
    const up = (ev, stale = false) => {
      if (ev.type === "blur") {
        if (ev.target !== window || s.contacts.size === 0) return;
        const all = [...s.contacts.entries()], stop = (ev.$stopped ??= {}); s.contacts.clear(); detach();
        for (const [id, c] of all) {
          releaseCapturedPointer(c.start, id);
          suppressPointerClick(id); flushOne(c);
          if (live() && !(stop[id] ??= {}).$stopped) { const last = c.last; s.pointercancel?.(() => record(e, last, true, -1), stop[id]); }
        }
        return;
      }
      const c = s.contacts.get(ev.pointerId);
      if (!c || (ev.type === "pointerout" && (holdsPointerCapture(c.start, ev.pointerId) || ev.relatedTarget && ev.relatedTarget.localName !== "iframe"))) return;
      // Losing capture ends a contact a `pan` took (`exactPan`, input-glue.js; LLP 1057.001 §6), except the capture
      // that pan moves to its own node. For non-pan contacts, transfer capture to a surviving holder if the captured
      // node left the tree so a drag still survives crossing the window edge.
      if (ev.type === "lostpointercapture") {
        if (!c.start.exactPan) {
          if (live()) recapturePointer(ev, c.start, e);
          return;
        }
        if (ev.composedPath().some(n => n.exactPanCapturesFrom === ev.target && n.hasPointerCapture?.(ev.pointerId))) return;
      }
      const lifted = ev.type === "pointerup";
      if (lifted) reconcileCapturedClick(ev, c.start);
      else if (!stale) suppressPointerClick(ev.pointerId);
      flushOne(c);
      s.contacts.delete(ev.pointerId);
      if (s.contacts.size === 0) detach();
      // Never for a removed element, or one kept only for its exit animation,
      // nor past a handler further in that stopped this up (`$stopped`, rt.js).
      if (live() && !ev.$stopped) { const src = stale ? c.last : ev, btn = lifted ? ev.button : -1; s[lifted ? "pointerup" : "pointercancel"]?.(() => record(e, src, true, btn), ev); }
    };
    const enabled = () => live() && !e.matches(":disabled") && !e.hasAttribute("disabled") && !inertAncestor(e);
    s.hold = ev => {
      // Any button or simultaneous touch (LLP 1005 §Events, #3002; studio diary R22).
      if (s.contacts.has(ev.pointerId) || !enabled()) return;
      const owner = !ev.$pointerOwner;
      if (!owner && !s.pointerdown && !s.pointerup && !s.pointercancel) return;
      ev.$pointerOwner = e;
      if (owner) capturePointer(ev);
      const first = s.contacts.size === 0;
      s.contacts.set(ev.pointerId, { owner, last: ev, move: null, start: ev, downOf: ev, spent: false, seq: ++holdOrder });
      if (first) {
        for (const [type, target] of ends) target.addEventListener(type, up, target === document);
        document.addEventListener("pointermove", held, true);
        holders.set(up, s.contacts);
      }
      flushOne(s.hover);
    };
    s.down = ev => {
      const c = s.contacts.get(ev.pointerId);
      if (c?.downOf === ev && enabled() && !ev.$stopped) { c.downOf = null; s.pointerdown?.(() => record(e, ev), ev); }
    };
    // A free pointer over it (no button down, as AppKit sends `mouseMoved` only then).
    e.addEventListener("pointermove", ev => {
      if (ev.$pointerMover || !s.pointermove) return;
      ev.$pointerMover = e;
      if ((!s.contacts.has(ev.pointerId) || ev.pointerType !== "touch") && ev.buttons === 0 && !e.matches(":disabled") && !e.hasAttribute("disabled") && !inertAncestor(e)) moved(s.hover, ev);
    });
  }
  s[kind] = f;
}
