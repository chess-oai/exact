// Declared `aria-keyshortcuts` matching, layer selection, and WAI-ARIA radio-group keyboard handling for input-glue.js.
// Tree-shaken when `SHORTCUTS` or `RADIO_GROUPS` is rewritten false on the JS target (left-out.test.mjs).
import { clickFromInput, inertAncestor, knowsPopoverOpen, menuRowFocusable, openLayers, openPopover, shortcutKeyboard, viewChildren, viewParent } from "./navigation.js";

const shortcutKeys = /* @__PURE__ */ new Set([
  "Enter", "Tab", "Escape", "Backspace", "Delete", "Insert",
  "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown",
]);
const arrowKeys = /* @__PURE__ */ new Set([
  "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown",
]);
const usCodes = /* @__PURE__ */ "Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal BracketLeft BracketRight Backslash Semicolon Quote Comma Period Slash".split(" ");
// Read reflected popover state from HTMLElement.prototype so a <form> control named "popover" cannot shadow it.
const popoverGetter = /* @__PURE__ */ (() =>
  globalThis.HTMLElement?.prototype && Object.getOwnPropertyDescriptor(HTMLElement.prototype, "popover")?.get
)();
// Narrow `editing` to text inputs/editors, never checkbox/radio/range/button controls.
const EDITING = "textarea, input:not([type=checkbox i]):not([type=radio i]):not([type=range i]):not([type=button i]):not([type=submit i]):not([type=reset i]):not([type=file i]):not([type=image i]):not([type=color i]):not([type=hidden i]), [role=textbox], [role=searchbox], [role=combobox]";
// Non-text controls that consume Arrow/Home/End/PageUp/PageDown keys.
const ARROW_CONTROL = "input[type=range i], input[type=radio i], select, [role=slider], [role=spinbutton], [role=radio], [role=tab], [role=option], [role=treeitem]";
const ACTIVATES = "button, a[href], summary, input[type=checkbox], input[type=radio], [data-exact-on~=press]";

/**
 * Physical-key fallback for chords whose key differs from `event.key`:
 * 1. `Shift+Digit0..9` (`Shift+1` typing `!` matches `Shift+1` on every layout).
 * 2. Option/Alt chords outside text fields and `Meta+Alt+*` (when Option yields
 *    `"Dead"` or non-ASCII on macOS, never under Windows/Linux `AltGr`).
 * 3. Non-Latin, non-Alt keys (`ㅠ` on `KeyB`, Russian, Greek); Latin letters
 *    stay logical so `Control+Z` never double-fires on QWERTZ/AZERTY.
 */
function physicalKeys(e, editing, altGraph) {
  const out = [];
  const code = typeof e.code === "string" ? e.code : "";
  if (e.shiftKey && /^Digit[0-9]$/.test(code)) out.push(code.slice(5));
  const singleNonAscii = typeof e.key === "string" && [...e.key].length === 1 && /[^\x00-\x7f]/.test(e.key);
  const optionFallback = e.altKey && !altGraph && (!editing || e.metaKey) && (e.key === "Dead" || singleNonAscii);
  const nonLatin = !e.altKey && singleNonAscii && !/\p{Script=Latin}/u.test(e.key);
  if (optionFallback || nonLatin) {
    if (/^Key[A-Z]$/.test(code)) {
      out.push(code.slice(3).toLowerCase());
    } else if (optionFallback && /^Digit[0-9]$/.test(code)) {
      out.push(code.slice(5));
    } else {
      const at = usCodes.indexOf(code);
      if (at >= 0) out.push((e.shiftKey ? "~!@#$%^&*()_+{}|:\"<>?" : "`1234567890-=[]\\;',./")[at]);
    }
  }
  return out;
}

export function performShortcut(event, root, inertAncestor, backButton, focus = document.activeElement) {
  const path = event.composedPath?.() ?? [];
  const editing = path.some(el => el?.isContentEditable || el?.matches?.(EDITING));
  // Windows/Linux AltGr arrives as AltGraph or Control+Alt without Meta.
  const altGraph = event.getModifierState?.("AltGraph") === true
    || (event.ctrlKey && event.altKey && !event.metaKey && shortcutKeyboard() !== 1);
  if (!event.metaKey && !event.ctrlKey && !event.altKey && arrowKeys.has(event.key)) {
    const onArrowControl = el => el?.matches?.(ARROW_CONTROL) || el?.closest?.("[role=menu],[role=menubar]") != null;
    if (onArrowControl(focus) || path.some(onArrowControl)) return false;
  }
  // A field being typed into keeps every key but Escape and, without AltGraph, a chord with Meta or Control (`matches`),
  // so a key that can press no shortcut there reads nothing of the page, which costs more with every row it holds.
  if (editing && (altGraph || !event.metaKey && !event.ctrlKey) && event.key?.toLowerCase() !== "escape") return false;
  const physical = physicalKeys(event, editing, altGraph);
  const matches = (chord) => {
    const parts = chord.split("+");
    let key;
    if (chord === "+") { key = "Plus"; parts.length = 0; }
    else if (parts.length >= 3 && parts.slice(-2).every(p => p === "")) { key = "Plus"; parts.splice(-2); }
    else key = parts.pop();
    if (key === "Plus") key = "+";
    if (key === "Space") key = " ";
    const modifiers = new Set(parts);
    if (editing && key !== "Escape" && (altGraph || (!modifiers.has("Meta") && !modifiers.has("Control")))) return false;
    return (key?.length === 1 || shortcutKeys.has(key) || /^F([1-9]|[12][0-9]|3[0-5])$/.test(key))
      && [...modifiers].every(m => ["Meta", "Control", "Alt", "Shift"].includes(m))
      && event.metaKey === modifiers.has("Meta") && event.ctrlKey === modifiers.has("Control")
      && event.altKey === modifiers.has("Alt") && event.shiftKey === modifiers.has("Shift")
      && (event.key?.toLowerCase() === key.toLowerCase() || physical.includes(key.toLowerCase()));
  };
  const { layers, popovers } = openLayers();
  const ariaModal = [...root.querySelectorAll('[aria-modal="true"]')].findLast(m =>
    (!layers || layers.some(l => l.contains(m))) && m.getClientRects().length && !inertAncestor(m) && getComputedStyle(m).visibility === "visible");
  const activePopovers = ariaModal ? popovers.filter(p => ariaModal.contains(p)) : popovers;
  const orderOf = (p, i) => (p.exactOpened ?? 0) * 65536 + i + 1;
  const plainEscape = event.key === "Escape" && !(event.metaKey || event.ctrlKey || event.altKey || event.shiftKey);
  let autoFloor = 0;
  if (plainEscape) {
    for (let i = 0; i < activePopovers.length; i++) {
      const p = activePopovers[i];
      const mode = popoverGetter ? popoverGetter.call(p) : p.popover;
      if (mode === "auto" || mode === "hint") autoFloor = Math.max(autoFloor, orderOf(p, i));
    }
  }
  const activates = focus?.matches?.(ACTIVATES);
  let best = null, bestTarget = null, bestRank = -1;
  for (const el of root.querySelectorAll("button[aria-keyshortcuts]")) {
    if (ariaModal ? !ariaModal.contains(el) : layers && !layers.some(l => l.contains(el))) continue;
    if (activates && focus !== el && (event.key === "Enter" || event.key === " ") && !(event.metaKey || event.ctrlKey || event.altKey || event.shiftKey)) continue;
    const target = backButton(el) ?? el;
    if (!target.isConnected || !(target.getClientRects().length || target.getAttribute("data-exact-bar-back") === "") || inertAncestor(el) || getComputedStyle(target).visibility !== "visible") continue;
    if (!(el.getAttribute("aria-keyshortcuts") ?? "").split(/\s+/).some(matches)) continue;
    let rank = 0;
    for (let i = 0; i < activePopovers.length; i++) {
      if (activePopovers[i].contains(el)) rank = Math.max(rank, orderOf(activePopovers[i], i));
    }
    if (plainEscape && autoFloor > 0 && rank < autoFloor) continue;
    if (rank > bestRank) { best = el; bestTarget = target; bestRank = rank; }
  }
  if (!best) return false;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (!event.repeat && !best.disabled) clickFromInput(bestTarget, event.isTrusted);
  return true;
}

const replayedKeys = /* @__PURE__ */ new WeakSet();
/** The keys the capture script kept before the runtime ran (web-js/capture.js `keys`: each event with its composed
 * path), given to the rule as the page stands now, by the focus and the path each was pressed with. Any script can
 * write that list, so a record counts only as far as its event bears it out: a keydown, once, whose path starts at
 * the event's own target or in a shadow tree under it. A dispatched event has no path left and nothing to cancel, so
 * the rule gets a copy of what it reads. */
export function replayShortcuts(keys, root, inertAncestor, backButton) {
  const eventKey = Object.getOwnPropertyDescriptor(KeyboardEvent.prototype, "key").get; // throws for anything else
  const eventType = Object.getOwnPropertyDescriptor(Event.prototype, "type").get;
  const eventTarget = Object.getOwnPropertyDescriptor(Event.prototype, "target").get;
  const getRootNode = Node.prototype.getRootNode;
  const shadowHost = Object.getOwnPropertyDescriptor(ShadowRoot.prototype, "host").get;
  for (const kept of keys) {
    let event, path, focus, key;
    try {
      [event, path] = kept;
      key = eventKey.call(event);
      if (eventType.call(event) !== "keydown" || replayedKeys.has(event)) continue;
      focus = path?.[0];
      if (!(focus instanceof Element)) continue;
      const target = eventTarget.call(event);
      let at = focus;
      while (at !== target) {
        const tree = getRootNode.call(at);
        if (!(tree instanceof ShadowRoot)) break;
        at = shadowHost.call(tree);
      }
      if (at !== target) continue;
      path = Array.prototype.filter.call(path, node => node instanceof Node);
    } catch { continue; }
    replayedKeys.add(event);
    // Enter or Space that nothing cancelled stays with the control it was on, which the browser has clicked: pressing
    // its chord's button too would act twice.
    if ((key === "Enter" || key === " ") && !event.defaultPrevented && focus.matches(ACTIVATES)) continue;
    const { code, metaKey, ctrlKey, altKey, shiftKey, repeat } = event;
    performShortcut({
      key, code, metaKey, ctrlKey, altKey, shiftKey, repeat, isTrusted: event.isTrusted,
      getModifierState: name => event.getModifierState(name),
      composedPath: () => path,
      preventDefault() {},
      stopImmediatePropagation() {},
    }, root, inertAncestor, backButton, focus);
  }
}

/** @ref LLP 1116.004 D5.2 — a `radiogroup` of `radio`s, a value chosen from a few (the segmented
 * control the shell draws), keyed as WAI-ARIA's radio group and a native one: one Tab stop, its
 * checked eligible radio or else its first eligible one on entry, set as Tab goes down, before the browser moves the
 * focus; and the arrows move the choice, to the next or previous radio, wrapping and past
 * disabled ones (Left and Right mirrored right to left), focused and pressed. */
const radiosOf = group => viewChildren(group).filter(el => el.getAttribute?.("role") === "radio");
// Eligible as LLP 1166.000 D1 has it; the box test stands where a browser has no `checkVisibility`.
export const radioUsable = el => !el.disabled && !el.matches?.(":disabled") && el.getAttribute("aria-disabled") !== "true" && !el.closest("[inert]")
  && el.checkVisibility?.({ visibilityProperty: true }) !== false && el.getClientRects().length > 0;
// Both renderers keep authored updates here, even when the DOM already has roving's -1.
export const roveAllowed = el => {
  if (el.exactAuthoredTabIndex === undefined) el.exactAuthoredTabIndex = el.getAttribute("tabindex");
  return !(Number(el.exactAuthoredTabIndex) < 0);
};
export const rove = (all, stop) => {
  for (const r of all) if (roveAllowed(r)) r.tabIndex = r === stop ? 0 : -1;
};
export function radioStops(root) {
  for (const group of root.querySelectorAll('[role="radiogroup"]')) {
    const all = radiosOf(group), live = all.filter(r => radioUsable(r) && roveAllowed(r)), at = document.activeElement;
    rove(all, all.includes(at) ? at : live.find(r => r.getAttribute("aria-checked") === "true") ?? live[0]);
  }
}
/** An arrow on a radio group's radio moves its choice; whether it did. */
export function radioArrow(root, event) {
  const el = event.target, group = viewParent(el);
  if (el?.getAttribute?.("role") !== "radio" || group?.getAttribute?.("role") !== "radiogroup" || !root.contains(group)) return false;
  const rtl = getComputedStyle(group).direction === "rtl";
  const step = { ArrowDown: 1, ArrowUp: -1, ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1 }[event.key];
  if (!step) return false;
  event.preventDefault();
  const all = radiosOf(group), live = all.filter(r => r === el || radioUsable(r));
  const next = live[(live.indexOf(el) + step + live.length) % live.length];
  if (next !== el) { rove(all, next); next.focus(); clickFromInput(next, event.isTrusted); }
  return true;
}

const MENUS = '[role="menu"], [data-exact-chooser]';
const ariaDisabled = el => el.closest('[aria-disabled="true"], [aria-disabled="false"]')?.getAttribute("aria-disabled") === "true";
const menuButtonUsable = el => el?.isConnected && !el.matches(":disabled") && !ariaDisabled(el)
  && !inertAncestor(el) && el.checkVisibility?.({ visibilityProperty: true }) !== false;
const parseLength = (s, ref) => (s.endsWith("%") ? (parseFloat(s) / 100) * ref : parseFloat(s) || 0);
const parseOrigin = (s, w, h) => {
  const parts = (s || "").trim().split(/\s+/);
  return [parts[0] ? parseLength(parts[0], w) : w / 2, parts[1] ? parseLength(parts[1], h) : h / 2, parts[2] ? parseFloat(parts[2]) || 0 : 0];
};
function ownTransform(el, cs) {
  const M = new DOMMatrix();
  const hasT = cs.translate && cs.translate !== "none";
  const hasR = cs.rotate && cs.rotate !== "none";
  const hasS = cs.scale && cs.scale !== "none";
  const hasM = cs.transform && cs.transform !== "none";
  if (!hasT && !hasR && !hasS && !hasM) return M;
  const w = el.offsetWidth || 0, h = el.offsetHeight || 0;
  const [ox, oy, oz] = parseOrigin(cs.transformOrigin, w, h);
  M.translateSelf(ox, oy, oz);
  if (hasT) {
    const t = cs.translate.trim().split(/\s+/);
    M.translateSelf(parseLength(t[0], w), t[1] ? parseLength(t[1], h) : 0, t[2] ? parseFloat(t[2]) || 0 : 0);
  }
  if (hasR) {
    const t = cs.rotate.trim().split(/\s+/);
    M.multiplySelf(new DOMMatrix(t.length === 1 ? `rotate(${t[0]})` : t.length === 2 ? `rotate${t[0].toUpperCase()}(${t[1]})` : `rotate3d(${t[0]},${t[1]},${t[2]},${t[3]})`));
  }
  if (hasS) {
    const [sx, sy = sx, sz = 1] = cs.scale.trim().split(/\s+/).map(s => (s.endsWith("%") ? parseFloat(s) / 100 : Number(s)));
    M.scaleSelf(sx, sy, sz);
  }
  if (hasM) M.multiplySelf(new DOMMatrix(cs.transform));
  M.translateSelf(-ox, -oy, -oz);
  return M;
}
function perspectiveMatrix(el, cs) {
  if (!cs.perspective || cs.perspective === "none") return null;
  const d = parseFloat(cs.perspective);
  if (!(d > 0)) return null;
  const [px, py] = parseOrigin(cs.perspectiveOrigin, el.offsetWidth || 0, el.offsetHeight || 0);
  const P = new DOMMatrix();
  P.m34 = -1 / d;
  return new DOMMatrix().translateSelf(px, py).multiplySelf(P).translateSelf(-px, -py);
}
function layoutOffset(child, parent, cs) {
  const pz = parent.currentCSSZoom || 1;
  const scrollsWith = (cs.position !== "absolute" && cs.position !== "fixed") || child.offsetParent === parent || parent.contains(child.offsetParent);
  const sl = scrollsWith ? parent.scrollLeft : 0, st = scrollsWith ? parent.scrollTop : 0;
  if (child.offsetParent === parent) {
    const zr = (child.currentCSSZoom || 1) / pz;
    return [child.offsetLeft * zr + parent.clientLeft - sl, child.offsetTop * zr + parent.clientTop - st];
  }
  const sumTo = (el, stop) => {
    let x = 0, y = 0;
    for (let n = el; n && n !== stop; n = n.offsetParent) {
      const z = (n.currentCSSZoom || 1) / pz;
      x += n.offsetLeft * z;
      y += n.offsetTop * z;
      if (n.offsetParent && n.offsetParent !== stop) {
        const oz = (n.offsetParent.currentCSSZoom || 1) / pz;
        x += n.offsetParent.clientLeft * oz;
        y += n.offsetParent.clientTop * oz;
      }
    }
    return [x, y];
  };
  const pChain = new Set();
  for (let n = parent; n; n = n.offsetParent) pChain.add(n);
  let common = null;
  for (let n = child.offsetParent; n; n = n.offsetParent) if (pChain.has(n)) { common = n; break; }
  const [cx, cy] = sumTo(child, common), [px, py] = sumTo(parent, common);
  return [cx - px - sl, cy - py - st];
}
/** Maps `row`'s corners into `box`'s pre-perspective scrollport coordinates using full 4x4 CSS transforms. */
function projectRowInBox(row, box) {
  const chain = [];
  for (let n = row; n && n !== box; n = n.parentElement) {
    if (getComputedStyle(n).display !== "contents") chain.push(n);
  }
  const M = new DOMMatrix();
  for (let i = 0; i < chain.length; i++) {
    const n = chain[i], parent = chain[i + 1] ?? box;
    const cs = getComputedStyle(n), pcs = getComputedStyle(parent);
    const zr = (n.currentCSSZoom || 1) / (parent.currentCSSZoom || 1);
    M.preMultiplySelf(ownTransform(n, cs));
    if (zr !== 1) M.preMultiplySelf(new DOMMatrix().scaleSelf(zr, zr, 1));
    const [dx, dy] = layoutOffset(n, parent, cs);
    M.preMultiplySelf(new DOMMatrix().translateSelf(dx, dy));
    if (parent !== box) {
      const P = perspectiveMatrix(parent, pcs);
      if (P) M.preMultiplySelf(P);
      if (pcs.transformStyle !== "preserve-3d") M.m13 = M.m23 = M.m33 = M.m43 = 0;
    }
  }
  M.preMultiplySelf(new DOMMatrix().translateSelf(-box.clientLeft, -box.clientTop));
  const w = row.offsetWidth, h = row.offsetHeight;
  return [[0, 0], [w, 0], [0, h], [w, h]].map(([x, y]) => {
    const p = M.transformPoint({ x, y, z: 0, w: 1 });
    return p.w && Math.abs(p.w) > 1e-9 ? [p.x / p.w, p.y / p.w, p.z / p.w] : [p.x, p.y, p.z];
  });
}
/** Scrolls only scroll containers within and including `menu` so `row`'s rendered bounds are visible in each container's coordinates. */
function revealInMenu(menu, row) {
  if (typeof DOMMatrix !== "function" || typeof row.offsetWidth !== "number") return;
  const scrollDelta = (pts, axis, hi, origin, persp) => {
    let topBound = Infinity, botNeed = -Infinity;
    for (const pt of pts) {
      const w = persp > 0 ? 1 - pt[2] / persp : 1;
      if (!(w > 1e-6)) return 0;
      const v = pt[axis];
      topBound = Math.min(topBound, (v - origin) + origin * w);
      botNeed = Math.max(botNeed, (v - origin) - (hi - origin) * w);
    }
    const d = topBound < 0 ? topBound : botNeed > 0 ? Math.min(botNeed, topBound) : 0;
    return Math.abs(d) < 1e-6 ? 0 : d;
  };
  for (let box = row.parentElement; box && menu.contains(box); box = box === menu ? null : box.parentElement) {
    const cs = getComputedStyle(box);
    const y = box.scrollHeight > box.clientHeight && /^(auto|scroll|hidden|overlay)$/.test(cs.overflowY);
    const x = box.scrollWidth > box.clientWidth && /^(auto|scroll|hidden|overlay)$/.test(cs.overflowX);
    if (!x && !y) continue;
    const pts = projectRowInBox(row, box);
    const persp = cs.perspective && cs.perspective !== "none" ? parseFloat(cs.perspective) : 0;
    const [px, py] = persp > 0 ? parseOrigin(cs.perspectiveOrigin, box.offsetWidth || 0, box.offsetHeight || 0) : [0, 0];
    const dy = y ? scrollDelta(pts, 1, box.clientHeight, py - box.clientTop, persp) : 0;
    const dx = x ? scrollDelta(pts, 0, box.clientWidth, px - box.clientLeft, persp) : 0;
    if (Number.isFinite(dx) && Number.isFinite(dy) && (dx || dy)) box.scrollBy({ left: dx, top: dy, behavior: "instant" });
  }
}
function closedMenuOf(root, el) {
  if (!el || el.localName !== "button" || el !== (el.getRootNode?.().activeElement ?? document.activeElement)
    || !root.contains(el) || el.isContentEditable || el.closest(`[role="tablist"], ${MENUS}`)
    || !menuButtonUsable(el) || (el.form && el.getAttribute("type")?.toLowerCase() !== "button")) return null;
  const byId = id => (id ? el.getRootNode().getElementById?.(id) ?? null : null);
  const commanded = "commandForElement" in el ? el.commandForElement : byId(el.getAttribute("commandfor"));
  const raw = commanded ? ("command" in el ? el.command : (el.getAttribute("command") ?? "").toLowerCase()) : "";
  const command = raw.startsWith("--") || /^(show|hide|toggle)-popover$/.test(raw) && commanded instanceof HTMLElement
    || /^(show-modal|close|request-close)$/.test(raw) && commanded instanceof HTMLDialogElement ? raw : "";
  if (command && command !== "show-popover" && command !== "toggle-popover") return null;
  const target = command ? commanded : ("popoverTargetElement" in el ? el.popoverTargetElement : byId(el.getAttribute("popovertarget")));
  const action = "popoverTargetAction" in el ? el.popoverTargetAction : (el.getAttribute("popovertargetaction") ?? "").toLowerCase();
  if (!command && action === "hide") return null;
  return target?.isConnected && root.contains(target) && target.matches('[popover][role="menu"]')
    && !openPopover(target) && typeof target.showPopover === "function" ? target : null;
}
let trackingToggle = false, pendingMenuKey = null;
const replayedMenuKeys = /* @__PURE__ */ new WeakSet();
function triggerMenuButton(root, invoker, key, isTrusted, ready, onActivate) {
  if (!ready() || !closedMenuOf(root, invoker)
    || (knowsPopoverOpen() && root.querySelector?.(`:is(${MENUS}):popover-open`))) return false;
  onActivate?.();
  const end = key === "ArrowUp" ? -1 : 0, opened = new Set();
  const track = ev => { if (ev.newState === "open" && root.contains(ev.target) && ev.target.matches('[popover][role="menu"]')) opened.add(ev.target); };
  addEventListener("beforetoggle", track, true);
  try { clickFromInput(invoker, isTrusted); }
  finally {
    removeEventListener("beforetoggle", track, true);
    const live = [...opened]
      .filter(m => m.isConnected && openPopover(m))
      .sort((a, b) => (a.exactOpened ?? 0) - (b.exactOpened ?? 0))
      .map(m => [m, m.exactOpened]);
    if (live.length) {
      if (!trackingToggle) {
        trackingToggle = true;
        addEventListener("toggle", ev => {
          if (!ev.isTrusted) return;
          const c = globalThis.exact?.menuArrow?.get(ev.target);
          if (c) c.pending = false;
        }, true);
      }
      const claims = ((globalThis.exact ??= {}).menuArrow ??= new WeakMap());
      const topOf = () => live.findLast(([m, o]) => m.isConnected && openPopover(m) && m.exactOpened === o)?.[0] ?? null;
      for (const [m, o] of live) claims.set(m, { invoker, end, opened: o, reveal: revealInMenu, pending: true, isTop: () => topOf() === m });
    }
  }
  return true;
}
/** ArrowDown and ArrowUp on a focused menu button activate it at the end of window bubbling and hand the top still-open menu's entry end to menu-rows.js (WAI-ARIA APG Menu Button pattern). */
export function openMenuButton(root, event, ready = () => true) {
  if ((event.key !== "ArrowDown" && event.key !== "ArrowUp")
    || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey || event.repeat
    || event.target?.localName !== "button" || !root.contains(event.target)) return false;
  if (pendingMenuKey?.event.eventPhase === 0) {
    removeEventListener("keydown", pendingMenuKey);
    pendingMenuKey = null;
  }
  const after = e => {
    if (e !== event) {
      if (event.eventPhase === 0) {
        removeEventListener("keydown", after);
        if (pendingMenuKey === after) pendingMenuKey = null;
      }
      return;
    }
    removeEventListener("keydown", after);
    if (pendingMenuKey === after) pendingMenuKey = null;
    if (e.defaultPrevented) return;
    triggerMenuButton(root, e.target, e.key, e.isTrusted, ready, () => e.preventDefault());
  };
  after.event = event;
  pendingMenuKey = after;
  addEventListener("keydown", after);
  return true;
}

/** Moves menu focus with real pointer movement (ignoring layout-induced `pointerover` beneath a parked cursor),
 * and returns focus to what held it before when the pointer leaves the menu's rows. */
export function watchMenuHover(root, topMenu) {
  const ROW = 'button, a[href], [role^="menuitem"]';
  const elementOf = n => (n instanceof Element ? n : n?.parentElement ?? null);
  let focusBefore = null, lastPoint = null, pendingMenus = new WeakSet();
  const stationary = e => lastPoint !== null && e.clientX === lastPoint[0] && e.clientY === lastPoint[1];
  const focusRow = target => {
    const row = elementOf(target)?.closest(ROW), menu = row && row.closest(MENUS);
    if (!menu || menu !== topMenu(root) || !radioUsable(row) || !menuRowFocusable(row)) return;
    menu.removeAttribute("data-exact-quiet");
    if (document.activeElement !== row) row.focus({ preventScroll: true, focusVisible: false });
  };
  addEventListener("pointerdown", e => { if (e.pointerType !== "touch") lastPoint = [e.clientX, e.clientY]; }, true);
  addEventListener("pointermove", e => {
    if (e.pointerType === "touch" || stationary(e)) return;
    lastPoint = [e.clientX, e.clientY];
    pendingMenus = new WeakSet();
    if (root.contains(elementOf(e.target))) focusRow(e.target);
  }, true);
  root.addEventListener("beforetoggle", e => {
    if (e.newState === "open" && e.target?.matches?.(MENUS)) pendingMenus.add(e.target);
    else if (e.newState === "closed") pendingMenus.delete(e.target);
  }, true);
  root.addEventListener("focusin", e => {
    const menu = e.target.closest?.(MENUS);
    if (menu && !menu.contains(e.relatedTarget)) focusBefore = e.relatedTarget;
  }, true);
  root.addEventListener("pointerover", e => {
    if (e.pointerType === "touch" || stationary(e)) return;
    const row = elementOf(e.target)?.closest(ROW), menu = row && row.closest(MENUS);
    if (!menu || pendingMenus.has(menu)) return;
    lastPoint = [e.clientX, e.clientY];
    focusRow(e.target);
  }, true);
  root.addEventListener("pointerout", e => {
    if (e.pointerType === "touch") return;
    const row = elementOf(e.target)?.closest(ROW), menu = row && row.closest(MENUS);
    if (!menu || (pendingMenus.has(menu) && (!lastPoint || stationary(e))) || row !== document.activeElement
      || elementOf(e.relatedTarget)?.closest(ROW)?.closest(MENUS) === menu) return;
    if (focusBefore?.isConnected && focusBefore !== document.body) focusBefore.focus({ preventScroll: true, focusVisible: false });
    else row.blur();
    focusBefore = null;
  }, true);
}

/** Replays menu-button ArrowDown/ArrowUp keys captured before input-glue.js installed (capture.js, document-glue.js),
 * once per KeyboardEvent and after authored keycapture/key handlers had their chance to cancel it. */
export function replayMenuKeys(keys, root, ready = () => true) {
  const eventKey = Object.getOwnPropertyDescriptor(KeyboardEvent.prototype, "key").get;
  const eventType = Object.getOwnPropertyDescriptor(Event.prototype, "type").get;
  for (const kept of keys) {
    let event, target, beforeBoot, key;
    try {
      [event, target, beforeBoot] = kept;
      key = eventKey.call(event);
      if (eventType.call(event) !== "keydown" || replayedMenuKeys.has(event)) continue;
      if ((key !== "ArrowDown" && key !== "ArrowUp")
        || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey
        || event.repeat || event.isComposing || event.keyCode === 229) continue;
      if (!(target instanceof Element)) continue;
    } catch { continue; }
    replayedMenuKeys.add(event);
    if (beforeBoot && target.isConnected && root.contains(target)) {
      const chain = [];
      for (let n = target; n && root.contains(n); n = n.parentElement) chain.push(n);
      const synthetic = {
        type: "keydown", key, code: event.code ?? "",
        shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
        repeat: false, isComposing: false, keyCode: event.keyCode,
        $stopped: false, defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
      };
      for (const n of [...chain].reverse()) { if (synthetic.$stopped) break; n.$body?.keycapture?.(synthetic); }
      for (const n of chain) { if (synthetic.$stopped) break; n.$body?.key?.(synthetic); }
      if (synthetic.defaultPrevented) continue;
    }
    triggerMenuButton(root, target, key, event.isTrusted, ready);
  }
}
