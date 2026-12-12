import { syncDocumentScrollLock } from "./scroll.js";
import { drop, inlineStyle, own } from "./inputs.js";
import { markLeaving } from "./lists.js";

export const closingDialogs = new WeakMap();
const closingMark = "data-exact-dismissing";
const reducedMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
// The exit an element declares (inline or cascaded, non-inheriting via `@property --exact-exit-animation`), or ""
// where none plays: none written, `none`, or reduced motion, which closes it at once.
const playableExit = (el) => {
  const style = typeof globalThis.getComputedStyle === "function" && typeof Element === "function" && el instanceof Element
    ? getComputedStyle(el) : inlineStyle(el);
  const exit = style.getPropertyValue("--exact-exit-animation").trim();
  return exit && exit !== "none" && !reducedMotion() ? exit : "";
};

export function clearDialogExit(dialog) {
  closingDialogs.delete(dialog);
  dialog.removeAttribute(closingMark);
}

export function leaveDialog(dialog, returnValue) {
  if (closingDialogs.has(dialog)) return true;
  if (!dialog.open || !playableExit(dialog)) return false;
  for (const fn of globalThis.exact?.timelineReleasers ?? []) fn(dialog);
  // Stop the entrance before starting the exit, even when both use the same named keyframes.
  dialog.setAttribute(closingMark, "start");
  dialog.getAnimations();
  dialog.setAttribute(closingMark, "play");
  const animations = dialog.getAnimations().filter(a => a.animationName !== undefined && a.effect?.target === dialog);
  if (!animations.length) { clearDialogExit(dialog); return false; }
  closingDialogs.set(dialog, animations);
  Promise.allSettled(animations.map(a => a.finished)).then(() => {
    if (closingDialogs.get(dialog) !== animations) return;
    clearDialogExit(dialog);
    if (dialog.open && dialog.isConnected && !dialog.closest("[data-exiting]")) {
      dialog.close(returnValue);
      syncDocumentScrollLock();
    }
  });
  return true;
}

// A CSS list's entries, split at the commas outside parentheses.
function splitList(text) {
  const out = [];
  let depth = 0, start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (c === "," && !depth) { out.push(text.slice(start, i).trim()); start = i + 1; }
  }
  out.push(text.slice(start).trim());
  return out;
}
const cssAnimations = (el) => Element.prototype.getAnimations.call(el).filter(a => a.animationName !== undefined);

/** @ref LLP 1063 D5 — `el`'s exit `css` after the animations it plays now, which keep running, read before anything
 * marks it leaving: the `animation` list to write, its `animation-timeline` and `animation-range-*` lists where any
 * entry is not the default (else null), and `started()`, which, once they are written, answers the exit's own
 * animations, the ones its end is waited for. An exit naming keyframes `el` already plays is a second entry, which
 * starts now. presence-glue.js plays an `if`'s exit by it, and a dismissed popover plays its exit by it. */
export function appendExit(el, css) {
  const cs = getComputedStyle(el);
  const names = cs.animationName && cs.animationName !== "none" ? splitList(cs.animationName) : [];
  const [durations, easings, delays, counts, directions, fills, states] = [cs.animationDuration, cs.animationTimingFunction,
    cs.animationDelay, cs.animationIterationCount, cs.animationDirection, cs.animationFillMode, cs.animationPlayState]
    .map(v => (names.length ? splitList(v) : []));
  const [timelines, rangeStarts, rangeEnds] = [cs.animationTimeline, cs.animationRangeStart, cs.animationRangeEnd].map(v => (v ? splitList(v) : []));
  const before = new Set(cssAnimations(el));
  const exits = splitList(css).length;
  const nth = (list, i) => list[i % list.length];
  // Each list for the animations it plays, then `fallback` for each of the exit's.
  const followed = (list, fallback) => [...names.map((_, i) => nth(list, i)), ...Array(exits).fill(fallback)].join(", ");
  const ranged = rangeStarts.some(v => v !== "normal") || rangeEnds.some(v => v !== "normal");
  const playing = names.map((name, i) => [durations, easings, delays, counts, directions, fills, states].map(list => nth(list, i)).concat(name).join(" "));
  return {
    animation: playing.length ? `${playing.join(", ")}, ${css}` : css,
    timeline: timelines.some(v => v !== "auto") ? followed(timelines, "auto") : null,
    rangeStart: ranged ? followed(rangeStarts, "normal") : null,
    rangeEnd: ranged ? followed(rangeEnds, "normal") : null,
    started() {
      // CSS Animations 2 §4.3 orders CSSAnimation objects by `animation-name` list order, whereas duplicate names reuse
      // from the end: a reused animation that finished, and that no fill kept, starts again; the exit's are the last.
      const written = cssAnimations(el);
      const reused = [...before].filter(a => a.playState === "finished" && !written.includes(a));
      for (const a of reused) { try { a.currentTime = 0; a.play(); } catch {} }
      const all = reused.length ? cssAnimations(el) : written;
      const take = Math.min(exits, Math.max(0, all.length - before.size));
      const exit = take ? all.slice(all.length - take) : [];
      for (const a of exit) if (before.has(a)) { try { a.currentTime = 0; a.play(); } catch {} }
      return exit;
    },
  };
}

// @ref LLP 1063 D11 — each popover kept shown after it closed: the animations it waits for, and, once it is removed
// from the tree, what goes when they end (`dismissalLeaves`).
const closingPopovers = new WeakMap();
// What the page's sheet holds a leaving popover by (index.html), owned so that a write of the whole inline style (the
// wasm host's `style` op) keeps them: where it stood and its size, how long, and what it plays, as it was when it closed.
const held = { inset: "--exact-dismissal-inset", width: "--exact-dismissal-width", height: "--exact-dismissal-height",
  padding: "--exact-dismissal-padding", duration: "--exact-dismissal-duration" };
const playing = { animation: "--exact-dismissal-animation", timeline: "--exact-dismissal-timeline",
  rangeStart: "--exact-dismissal-range-start", rangeEnd: "--exact-dismissal-range-end" };
// A `<form popover>`'s named controls shadow its members, so what reads or marks a popover calls Element's own.
const mark = (el, value) => value ? Element.prototype.setAttribute.call(el, closingMark, value) : Element.prototype.removeAttribute.call(el, closingMark);
const PADDING_SIDES = ["padding-top", "padding-right", "padding-bottom", "padding-left"];
// Used pixel padding of `popover` in its active `position-area` cell: Chromium's `getComputedStyle` resolves
// percentage padding against the viewport rather than that cell, so when `position-area` is active and any side uses
// `%`, measure each side against the locked cell (`measure-tl` / `measure-br`) without shrinking the popover.
function usedPadding(popover, cs, w, h, zoom) {
  const area = cs.positionArea;
  if (!area || area === "none" || cs.display === "contents") {
    return `${cs.paddingTop} ${cs.paddingRight} ${cs.paddingBottom} ${cs.paddingLeft}`;
  }
  const map = Element.prototype.computedStyleMap?.call(popover);
  if (map && !PADDING_SIDES.some(p => map.get(p)?.toString().includes("%"))) {
    return `${cs.paddingTop} ${cs.paddingRight} ${cs.paddingBottom} ${cs.paddingLeft}`;
  }
  const s = inlineStyle(popover);
  s.setProperty("--exact-dismissal-area", area);
  try {
    mark(popover, "measure-tl");
    const tl = Element.prototype.getBoundingClientRect.call(popover);
    mark(popover, "measure-br");
    const br = Element.prototype.getBoundingClientRect.call(popover);
    const px = (n) => `${Math.max(0, n)}px`;
    return `${px(tl.height / zoom - h)} ${px(br.width / zoom - w)} ${px(br.height / zoom - h)} ${px(tl.width / zoom - w)}`;
  } finally {
    s.removeProperty("--exact-dismissal-area");
  }
}
let holds, toldNoHold = false;
// Whether this browser keeps a closed element in the top layer through a discrete `overlay` transition (CSS Position 4).
const canHold = () => holds ??= !!globalThis.CSS?.supports?.("overlay", "auto") && CSS.supports("transition-behavior", "allow-discrete");

/** As the browser closes `popover` (its `beforetoggle` to `closed`: Escape, a click outside, `hidePopover()`,
 * `togglePopover()`, another popover's opening), keeps it shown in the top layer, inert, until its exit ends: its
 * authored `-exact-exit-animation`, appended to what it plays, or, for a view already leaving (presence-glue.js), the
 * exit it plays. It stays where it stood as it closed, since what placed it (its invoker, a context menu's point) may
 * go meanwhile. Its `toggle` and the focus it returns come at once. The sheet holds it by a discrete `display` and
 * `overlay` transition as long as the exit; reduced motion closes it at once, as does a browser without `overlay`,
 * which `say` tells once. */
export function leavePopover(popover, say) {
  const leaving = Element.prototype.hasAttribute.call(popover, "data-exiting");
  if (popover.localName === "dialog" || closingPopovers.has(popover)) return;
  const css = leaving ? "" : playableExit(popover);
  if (leaving ? reducedMotion() : !css) return;
  if (!canHold()) {
    if (!toldNoHold) say("-exact-exit-animation: a dismissed popover closes at once in this browser, which has no CSS overlay to keep it shown (LLP 1063 D11)");
    toldNoHold = true;
    return;
  }
  // Read what plays before marking the popover, so inactive/unsupported timelines stay suppressed in `appendExit`.
  let exit;
  if (!leaving) {
    for (const fn of globalThis.exact?.timelineReleasers ?? []) fn(popover);
    exit = appendExit(popover, css);
  }
  // Where its border box stands in the window and its border-box size and used padding, read with transforms and
  // transitions set aside ("measure") and divided by its `zoom`, which scales values written back (CSS Viewport 1 §5).
  // Pinned by these, its box no longer depends on its anchor's `position-area` cell.
  mark(popover, "measure");
  const box = Element.prototype.getBoundingClientRect.call(popover), cs = getComputedStyle(popover);
  const zoom = Reflect.get(Element.prototype, "currentCSSZoom", popover) ?? 1;
  const w = box.width / zoom, h = box.height / zoom;
  own(popover, held.inset, `${box.top / zoom}px auto auto ${box.left / zoom}px`);
  own(popover, held.width, `${w}px`);
  own(popover, held.height, `${h}px`);
  own(popover, held.padding, usedPadding(popover, cs, w, h, zoom));
  let started;
  if (leaving) {
    started = cssAnimations(popover).filter(a => a.effect?.target === popover);
    mark(popover, "hold");
  } else {
    for (const [key, name] of Object.entries(playing)) if (exit[key]) own(popover, name, exit[key]);
    mark(popover, "play");
    started = exit.started();
  }
  // What it waits for: an endless animation goes when the popover does.
  let holdMs = 0;
  const animations = started.filter(a => {
    const leftMs = a.effect.getComputedTiming().endTime - (a.currentTime ?? 0);
    if (Number.isFinite(leftMs)) holdMs = Math.max(holdMs, leftMs);
    return Number.isFinite(leftMs);
  });
  const closing = { animations, gone: null };
  closingPopovers.set(popover, closing);
  if (!(holdMs > 0)) return endPopoverExit(popover);
  own(popover, held.duration, `${holdMs}ms`);
  Promise.allSettled(animations.map(a => a.finished)).then(() => {
    if (closingPopovers.get(popover) === closing) endPopoverExit(popover);
  });
}

function endPopoverExit(popover) {
  const { gone } = closingPopovers.get(popover);
  closingPopovers.delete(popover);
  mark(popover, "");
  for (const name of [...Object.values(held), ...Object.values(playing)]) drop(popover, name);
  // Ended by name: once the rule that held it no longer applies, Chromium keeps a discrete transition running under
  // the initial `transition-property: all`.
  for (const a of Element.prototype.getAnimations.call(popover)) if (a.transitionProperty === "display" || a.transitionProperty === "overlay") a.cancel();
  gone?.remove();
}

/** Ends `popover`'s exit as it opens again, before anything places it. It is resolved with no box first, as a closed
 * popover is, so that what it and its contents play starts again from its start, even an entrance naming the exit's
 * keyframes. The sheet's "restart" makes that so for one the browser has opened already, its `beforetoggle` stopped
 * before popover.js could end its exit. */
export function reopenPopover(popover) {
  if (!closingPopovers.has(popover)) return;
  endPopoverExit(popover);
  mark(popover, "restart");
  getComputedStyle(popover).display;
  mark(popover, "");
}

/** Whether `popover` is closed and still shown, playing its exit. */
export const dismissing = (popover) => closingPopovers.has(popover);

/** Whether `el`, removed from the tree as it plays the exit it began as it closed, stays for that exit: marked leaving,
 * from where it is, with its list's wrapper, if it has one (moved, even out of that wrapper, it would leave the top
 * layer), until the exit ends, when both go. Each web target asks it before it removes a view (host/web-js/mount.js
 * `leave`, wasm/commit.js `destroy`, presence-glue.js `exit`). */
export function dismissalLeaves(el) {
  const closing = closingPopovers.get(el);
  if (!closing) return false;
  if (closing.gone) return true;
  const parent = el.parentElement, item = parent?.hasAttribute("data-exact-list-item") ? parent : null;
  markLeaving(el);
  item?.setAttribute("data-exiting", "");
  item?.setAttribute("aria-hidden", "true");
  closing.gone = item ?? el;
  return true;
}
