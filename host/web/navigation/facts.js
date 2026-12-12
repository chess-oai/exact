// @ref LLP 1123 D6 — what the web answers a geometry fact from, on both targets (web-js `facts.js`, the wasm target's
// `geometry-glue.js`): an element's border box as the browser draws it, transforms and scroll offsets above it counted.
/** `el`'s drawn border box, its size and its frame in `space`: the document's (`"owner"`, as the web reports no owner's
 * space, D17), the viewport's (`"window"`) or the border box of `node` (`"node"`), the
 * frame `null` there where `node` has no box or it or an ancestor of it is transformed, since a bounding rectangle
 * does not recover its own coordinates; `null` where `el` is gone or has no box. */
export function drawnBox(el, space, node) {
  if (!el?.getClientRects().length) return null;
  const r = el.getBoundingClientRect();
  const origin = space === "owner" ? [-(globalThis.scrollX ?? 0), -(globalThis.scrollY ?? 0)] : space === "window" ? [0, 0]
    : node?.getClientRects().length && !transformed(node) ? [node.getBoundingClientRect().left, node.getBoundingClientRect().top] : null;
  return { size: [r.width, r.height], frame: origin && [r.left - origin[0], r.top - origin[1], r.width, r.height] };
}

/** Whether `el` or an ancestor of it is transformed, which a bounding rectangle cannot undo. */
function transformed(el) {
  for (let e = el; e?.nodeType === 1; e = e.parentElement) {
    const s = getComputedStyle(e);
    if ((s.transform && s.transform !== "none") || (s.scale && s.scale !== "none") || (s.rotate && s.rotate !== "none") || (s.translate && s.translate !== "none")) return true;
  }
  return false;
}

let PopoverOpen;
/** Whether this browser knows `:popover-open`: a selector that names a pseudo-class the browser does not know throws,
 * and one without the popover API presents a popover route as a sheet, which still has to close. */
export const knowsPopoverOpen = () => PopoverOpen ??= globalThis.CSS?.supports?.("selector(:popover-open)") ?? true;
/** Whether `el` is an open popover: none is where the browser does not know `:popover-open`. */
export const openPopover = (el) => !!el && knowsPopoverOpen() && (globalThis.Element?.prototype?.matches && el instanceof Element
  ? Element.prototype.matches.call(el, ":popover-open") : el.matches(":popover-open"));
/** The selector list `selector` and, where the browser knows `:popover-open`, `popovers` too. */
export const withOpenPopovers = (selector, popovers = ":popover-open") => (knowsPopoverOpen() ? `${selector},${popovers}` : selector);
let TopLayer;
/** The boxes in the top layer, which the viewport contains whatever their ancestors (CSS Position 4, "Top layer"), as a
 * selector of the pseudo-classes this browser knows: a list with one it does not know matches nothing and throws. */
export const topLayer = () => TopLayer ??= [":popover-open", ":modal", ":fullscreen"].filter((p) => globalThis.CSS?.supports?.(`selector(${p})`) ?? true).join(", ");

/** Whether a box with the computed style `s` is the containing block of its fixed descendants, and so of its absolute
 * ones (CSS Transforms 2, Filter Effects 1 and 2, CSS Containment 2, CSS Will Change 1). */
export const containsFixed = (s) => ["transform", "translate", "rotate", "scale", "perspective", "filter", "backdropFilter"].some((p) => (s[p] ?? "none") !== "none")
  || s.transformStyle === "preserve-3d" || ["auto", "hidden"].includes(s.contentVisibility) || /\b(layout|paint|strict|content)\b/.test(s.contain ?? "")
  || (s.willChange ?? "").split(",").some((name) => WILL_CONTAIN.has(name.trim()));
/** The properties `will-change` names that make a box contain its fixed descendants, as each would set otherwise. */
const WILL_CONTAIN = /* @__PURE__ */ new Set(["transform", "translate", "rotate", "scale", "perspective", "transform-style", "filter", "backdrop-filter", "contain"]);
