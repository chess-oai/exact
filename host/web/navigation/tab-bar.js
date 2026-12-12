// The root's tab bar (LLP 1115.002 item 5): wide, a sidebar; along the window's bottom, a bar whose tabs keep clear of
// the home indicator while the box that ends at its top has no bottom inset (LLP 1123 D9; the rules are neutral.css's).
// A page painted before the runtime places its bar has no marks, so the sheet finds the bar there by the page's
// structure, for each root not yet marked placed (`data-exact-tab-bar-placed`).
// While a software keyboard covers the layout viewport below the fitted root (`fitVisualViewport`, environment.js), the
// bar along that root's bottom is hidden, as the keys cover UIKit's tab bar, and the box above it ends at the keys.
import { live, liveChildren, viewParent } from "./lists.js";

export const inFlow = style => style.display !== "none" && !/^(absolute|fixed)$/.test(style.position);
const flow = style => /^(static|relative)$/.test(style.position), takesRoom = el => inFlow(getComputedStyle(el));
const column = style => /flex/.test(style.display) && style.flexDirection.startsWith("column");
const placed = new WeakMap();
/** The host's root while it is fitted above the keys, for a navigation root `root` that ends inside it. One laid over
 * the window, as in a sheet, ends below it, under the keys with the window's bottom. */
const fittedRoot = root => {
  const host = root.closest?.("[data-exact-above-keys]");
  return host && root.getBoundingClientRect().bottom < host.getBoundingClientRect().bottom + 1 ? host : null;
};
/** The layout viewport's visible height, excluding any non-overlay horizontal scrollbar at the window's bottom. */
const viewportHeight = () => {
  const h = globalThis.document?.documentElement?.clientHeight;
  return h > 0 ? h : globalThis.innerHeight;
};
/** The bottom a bar is along: the fitted host root's, else the visible layout viewport's. */
const bottomOf = fitted => fitted?.getBoundingClientRect().bottom ?? viewportHeight();
/** Whether the keys cover `root`'s bar along the bottom, which is hidden while they do. */
export const barUnderKeys = root => !!placed.get(root)?.underKeys;

// Only the nav containing the root tabs and their footer belongs to the sidebar. Another nav, or a footer inside a
// route, keeps its place in the document.
export function placeTabBar(root, list, wide, moved = false) {
  const last = placed.get(root);
  if (!list && !last?.list) {
    if (!last) {
      root.setAttribute("data-exact-tab-bar-placed", "");
      placed.set(root, { list: null });
    }
    return;
  }
  // From here the marks say where this root's bar is, so the sheet's rule for a root not yet placed lets go before any
  // edge is read
  if (!last) root.setAttribute("data-exact-tab-bar-placed", "");
  const parent = viewParent(list);
  const children = parent?.localName === "nav" && viewParent(parent) === root ? liveChildren(parent) : [];
  const footer = children.length === 2 ? children.find(el => el !== list && el.localName === "footer") : null;
  const wrapper = footer ? parent : null, orientation = list?.getAttribute("aria-orientation");
  const fitted = fittedRoot(root), bottom = bottomOf(fitted);
  // Above the keys the bar may have no box for the observer to follow, so any style its author writes on it counts
  const siblings = liveChildren(root), placement = [wide, bottom, parent === root, orientation, ...[root, wrapper, list, footer, ...siblings].map(el => el && [
    el.className, el.style.display, el.style.flexDirection, el.style.position, el.style.appearance, el.style.order, el.style.paddingBottom
  ].join("|")), ...(fitted ? ["keys", ...[wrapper, list, footer].map(el => el?.style.cssText)] : [])].join("/");
  if (!moved && last?.placement === placement && last.list === list && last.wrapper === wrapper && last.siblings.length === siblings.length && last.siblings.every((el, i) => el === siblings[i])) return;

  // Read authored placement without our own CSS. An unrelated commit must not restyle the page. A leaving view keeps
  // its marks, and its layout, until it is removed.
  for (const [el, mark] of [[root, "data-exact-sidebar"], [last?.list, "data-exact-sidebar-tabs"], [last?.list, "data-exact-tab-bar"], [last?.above, "data-exact-above-tab-bar"], [last?.wrapper, "data-exact-tab-navigation"], [last?.wrapper ?? last?.list, "data-exact-under-keys"]]) if (el && live(el)) el.removeAttribute(mark);
  // A commit's placement keeps no edges: read after its marks they would lay the page out again, so the next delivery
  // places once more
  const entry = { placement, list, wrapper, siblings, wide, watch: last?.watch };
  placed.set(root, entry);
  if (list) follow(root, entry, last);
  else entry.watch?.disconnect();
  place(root, list, wrapper, footer, parent, orientation, siblings, wide, bottom, entry);
  // The keys cover the bar along the fitted host root's bottom: the shell hides the marked box, the list or its nav
  entry.underKeys = !!fitted && !!list?.hasAttribute("data-exact-tab-bar");
  if (entry.underKeys) (wrapper ?? list).setAttribute("data-exact-under-keys", "");
  if (moved) entry.edges = edges(root, entry);
}

function place(root, list, wrapper, footer, parent, orientation, siblings, wide, bottom, entry) {
  if ((!wrapper && parent !== root) || orientation === "vertical") return;
  const bar = getComputedStyle(list), box = wrapper ?? list, edge = box.getBoundingClientRect(), ends = siblings.map(el => el.getBoundingClientRect().bottom);
  if (bar.appearance === "none" || !bar.flexDirection?.startsWith("row") || !column(getComputedStyle(root))) return;
  // The root's shown bar that ends at the window's bottom, or at the fitted host root's above the keys, narrow or kept a
  // bar by its authored position, keeps its tabs clear of the home indicator, and the box that ends at its top has no
  // bottom inset. If adding that inset pushes a content-sized bar past the window's bottom, do not keep it marked.
  const along = inFlow(bar) && (!wide || !flow(bar)) && takesRoom(box) && edge.top < bottom - 1 && Math.abs(edge.bottom - bottom) < 1;
  if (list.toggleAttribute("data-exact-tab-bar", along)) {
    if (Math.abs(box.getBoundingClientRect().bottom - bottom) < 1) {
      (entry.above = siblings.findLast((el, i) => el !== box && takesRoom(el) && Math.abs(ends[i] - edge.top) < 1))?.setAttribute("data-exact-above-tab-bar", "");
    } else {
      list.removeAttribute("data-exact-tab-bar");
    }
  }
  if (!flow(bar) || (!wide && !wrapper)) return;
  if (wrapper) {
    const style = getComputedStyle(wrapper);
    if (!flow(style) || !(style.display === "block" || style.display === "contents" || column(style)) || !flow(getComputedStyle(footer))) return;
    wrapper.setAttribute("data-exact-tab-navigation", bar.display === "none" ? "hidden" : wide ? "sidebar" : "bar");
  }
  root.toggleAttribute("data-exact-sidebar", wide);
  list.toggleAttribute("data-exact-sidebar-tabs", wide);
}

/** The edges the marks are decided by, to the whole pixel: whether `root` is in a fitted host root, the bottom a bar is
 * along (`bottomOf`), the bar's top and bottom, and each of the root's children's bottoms. */
function edges(root, { wrapper, list, siblings }) {
  // The server renderer's DOM lays nothing out
  const fitted = fittedRoot(root), bar = (wrapper ?? list)?.getBoundingClientRect?.();
  return [Number(!!fitted), bottomOf(fitted), bar?.top, bar?.bottom, ...siblings.map(el => el.getBoundingClientRect?.().bottom)].map(v => Math.round((v ?? 0) * 100) / 100).join(",");
}

/** Places the bar again where the root or one of its children changes size and the edges its marks read move, as a box
 * after the bar that grows lifts it off the window's bottom with no commit. Read after layout, the edges cost none.
 * The host's root is watched too: its fit to the keys (`fitVisualViewport`) moves the bottom a bar is along, whether or
 * not `root` follows its height. Where a box around `root` was delivered in a non-scrolling document, placing
 * synchronously runs in the same frame; in `html[data-scrolldocument]`, `#exact-root` is content-sized, so the observer
 * defers to `requestAnimationFrame` to avoid resizing `#exact-root` inside its own delivery. */
function follow(root, entry, last) {
  if (!globalThis.ResizeObserver) return;
  entry.watch ??= new ResizeObserver((entries, watch) => {
    const now = placed.get(root);
    if (!root.isConnected) {
      // The host's root outlives a navigation root that has left the document, and would keep this observer with it.
      // A root that returns is placed and watched again by its next projection, which finds no placement to match
      watch.disconnect();
      if (now) now.watched = now.placement = null;
      return;
    }
    if (!now?.list || edges(root, now) === now.edges) return;
    const replace = () => {
      if (placed.get(root) !== now) return;
      if (root.isConnected) placeTabBar(root, now.list, now.wide, true);
      // A root the frame finds out of the document is owed this placement by its next projection
      else now.placement = null;
    };
    const scrolling = globalThis.document?.documentElement?.hasAttribute("data-scrolldocument");
    if (!scrolling && entries.some(({ target }) => target !== root && target.contains(root))) replace();
    else requestAnimationFrame(replace);
  });
  // An element already watched keeps its observation. Observed anew it would report its size again, and the host's root,
  // whose delivery places the bar, would do so at the depth just delivered: a loop error and another delivery
  const watched = [root.closest?.("#exact-root"), root, ...entry.siblings].filter(Boolean), before = last?.watched ?? [];
  for (const el of before) if (!watched.includes(el)) entry.watch.unobserve(el);
  for (const el of watched) if (!before.includes(el)) entry.watch.observe(el);
  entry.watched = watched;
}
