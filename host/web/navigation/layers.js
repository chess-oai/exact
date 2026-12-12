import { openPopover, withOpenPopovers } from "./facts.js";
const opening = [];
// an open dialog's or popover's `exactOpened` is when it opened, so the greatest is on top (input-glue.js's menu)
let order = 0, stamping = false;
/** Stamp each dialog and popover as it opens, from now on: a page that opens none installs nothing. The inner opening is
 * stamped, then its still-dispatching callers, innermost first; an outer target already open keeps its stamp. Where
 * two bundles each install one, only the first to hear an opening stamps it (`exactStamped`). */
export function stampOpenings() {
  if (stamping || !globalThis.addEventListener) return;
  stamping = true;
  addEventListener("beforetoggle", (e) => {
    for (let i = opening.length - 1; i >= 0; i--) {
      if (opening[i].eventPhase === Event.NONE) {
        opening.splice(i, 1);
      }
    }
    if (e.exactStamped || e.newState !== "open" || e.target.localName !== "dialog" && !Element.prototype.hasAttribute.call(e.target, "popover")) {
      return;
    }
    e.exactStamped = true;
    e.target.exactOpened = ++order;
    for (let i = opening.length - 1; i >= 0; i--) {
      const target = opening[i].target;
      if (!Element.prototype.matches.call(target, withOpenPopovers("dialog:modal"))) {
        target.exactOpened = ++order;
      }
    }
    opening.push(e);
  }, true);
}
// Open top-layer elements in one scan: the frontmost modal dialog (if any),
// modal-scoped layers (excluding non-descendant popovers outside a modal), and
// open popovers inside that modal boundary.
export function openLayers() {
  const top = [...document.querySelectorAll(withOpenPopovers("dialog:modal"))];
  const modals = top.filter((el) => el.matches?.("dialog:modal"));
  if (!modals.length) return { modal: null, layers: null, popovers: top };
  const front = Math.max(0, ...modals.map((el) => el.exactOpened ?? 0));
  const modal = modals.findLast((el) => (el.exactOpened ?? 0) === front);
  const layers = top.filter((el) => el === modal || (modal.contains(el) && (el.exactOpened ?? 0) >= front));
  const popovers = layers.filter((el) => el !== modal && !el.matches?.("dialog:modal"));
  return { modal, layers, popovers };
}
// Structural reads retain the front modal and descendant popovers opened after it.
export function modalLayers() {
  return openLayers().layers;
}
let parentElGet;
// The nearest inert ancestor (a modal dialog ends the search: its subtree is live). A popover closed and still shown for
// its exit (dismissal.js) is one, as the sheet's `interactivity: inert` makes it; opened again, it is live at once.
export function inertAncestor(el) {
  const has = (n, a) => globalThis.Element?.prototype?.hasAttribute && n instanceof Element ? Element.prototype.hasAttribute.call(n, a) : n.hasAttribute(a);
  const next = (n) => {
    if (globalThis.Node?.prototype && n instanceof Node) {
      parentElGet ??= Object.getOwnPropertyDescriptor(Node.prototype, "parentElement")?.get ?? false;
      return parentElGet ? parentElGet.call(n) : n.parentElement;
    }
    return n.parentElement;
  };
  for (let node = el; node; node = next(node)) {
    if (has(node, "inert") || (has(node, "data-exact-dismissing") && has(node, "popover") && node.localName !== "dialog" && !openPopover(node))) {
      return node;
    }
    if (node.localName === "dialog" && (globalThis.Element?.prototype?.matches && node instanceof Element
      ? Element.prototype.matches.call(node, ":modal") : node.matches(":modal"))) {
      return null;
    }
  }
  return null;
}
