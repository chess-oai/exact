// @ref LLP 1127 D1, D22 — split-view planning, row ownership, selection marks,
// and empty-detail placeholders for two- and three-column web splits.
import { foldColumns } from "./environment.js";
import { leaving, viewChildren, viewParent } from "./lists.js";
import { ownPosition } from "./page-scroll.js";
import { placeEdge } from "./split-motion.js";
import { authoredHref } from "./urls.js";
import { nodeType, treeWatch } from "./watch.js";

const MIN_DETAIL = 320;
let splitLists = new WeakMap(), rowOf = new WeakMap(), actionRows = new WeakMap(), shownPlaceholders = new WeakMap();
let pressedRow = null, pendingRow = null, oracle = null;

/** Register the target's three-column split oracle (`{ triple, middle }`), matching
 * `Runner::stack_split_triple` and `Runner::stack_split_middle` (LLP 1127 D1). */
export function setSplitOracle(next) {
  oracle = next;
}

export function resetSplits() {
  splitLists = new WeakMap();
  rowOf = new WeakMap();
  actionRows = new WeakMap();
  pressedRow = pendingRow = null;
}

export function clearPendingRow() {
  pendingRow = null;
}

export const hasRowOwner = (route) => rowOf.has(route);

const excluded = (el) => el.hasAttribute("popover") || leaving(el) || el.getAttribute("navigationSplit") === "placeholder" || getComputedStyle(el).display === "none";
const rowPress = (el) => el.getAttribute("data-exact-router-press");
const rowHref = (el) => authoredHref(el) || null;
const pressOwner = (el) => rowPress(el) !== null || !!rowHref(el);
/** Whether `parent` is a section of `list`'s, whose own header and footer label it and hold no row. */
const listSection = (list, parent) => {
  const container = parent.parentElement;
  return parent.localName === "section" && (container === list ||
    container?.parentElement === list && container.matches("[data-exact-list-item], [data-listitemkey]"));
};

/** Whether `el` is one of `list`'s rows: an outermost press owner under it, reached through no excluded element (a
 * navigationKey does not stop it, unlike candidate discovery) and in no section's own header or footer. Read from `el`
 * up, so its cost is the depth and not the rows. (Exported for its test.) */
export function isListRow(list, el) {
  if (!pressOwner(el)) {
    return false;
  }
  for (let child = el, up = el.parentElement; up; child = up, up = up.parentElement) {
    if (excluded(child) || listSection(list, up) && (child.localName === "header" || child.localName === "footer")) {
      return false;
    }
    if (up === list) {
      return true;
    }
    if (pressOwner(up)) {
      return false;
    }
  }
  return false;
}

// A route's lists, queried again only after an element carrying `data-exact-list` arrives under the root, leaves it or
// has it written (navigation/watch.js); a route outside the root is queried each time.
const routeLists = new WeakMap();
function listsIn(route, root) {
  if (!root?.contains(route)) {
    return route.querySelectorAll("[data-exact-list]");
  }
  const at = treeWatch(root).generation("data-exact-list");
  let kept = routeLists.get(route);
  if (kept?.root !== root || kept.at !== at) {
    routeLists.set(route, kept = { root, at, lists: route.querySelectorAll("[data-exact-list]") });
  }
  return kept.lists;
}

// Each list's press owners (`pressOwner`), each kind in tree order: all of them, those that push, and those with each
// href a row reads. Which of them are rows (`isListRow`) is asked as each is read, since it reads styles. They are
// listed again only after an element under the list arrives or leaves, or has its press or href written, as an
// observer on the list reports, or the app's routes change: a row's text rewritten, as a keystroke's preview does,
// leaves them. A DOM whose observer cannot report lists them each time.
const listOwners = new WeakMap();
const ofElements = (record) => record.type === "attributes" || [...record.addedNodes, ...record.removedNodes].some((node) => nodeType(node) === 1);
const clearOwners = (kept) => {
  kept.owners = kept.pushers = kept.byHref = null;
};
function ownersOf(list, routeMatches) {
  let kept = listOwners.get(list);
  if (!kept) {
    listOwners.set(list, kept = { owners: null, pushers: null, byHref: null, observer: null, matches: null });
    if (globalThis.MutationObserver?.prototype.takeRecords) {
      kept.observer = new MutationObserver((records) => {
        if (records.some(ofElements)) clearOwners(kept);
      });
      kept.observer.observe(list, { subtree: true, childList: true, attributeFilter: ["data-exact-router-press", "href", "data-exact-href"] });
    }
  }
  if (!kept.observer || kept.observer.takeRecords().some(ofElements) || kept.matches !== routeMatches) {
    clearOwners(kept);
  }
  if (!kept.owners) {
    Object.assign(kept, { owners: [], pushers: [], byHref: new Map(), matches: routeMatches });
    const linked = (href) => href?.startsWith("/") && !href.startsWith("//") && routeMatches(href);
    for (const el of list.querySelectorAll("[data-exact-router-press], [data-exact-href], [href]")) {
      const press = rowPress(el), href = rowHref(el);
      if (press === null && !href) {
        continue;
      }
      kept.owners.push(el);
      if (press === "true" || press === null && linked(href)) {
        kept.pushers.push(el);
      }
      if (href) {
        const same = kept.byHref.get(href);
        same ? same.push(el) : kept.byHref.set(href, [el]);
      }
    }
  }
  return kept;
}

/** `list`'s first row among `candidates` (in tree order) that `admits`. */
function firstListRow(list, candidates, admits = () => true) {
  for (const el of candidates) {
    if (admits(el) && isListRow(list, el)) {
      return el;
    }
  }
  return null;
}

/** The route's pushing list: the first `data-exact-list` in document order reachable from the route (no `navigationKey`,
 * popover, placeholder, leaving or undisplayed element on the way, itself included), not in a list taken (a sideways
 * list is none) nor sideways, whose rows push; else `retained` with no rows. */
export function findPushingList(route, retained, root, routeMatches) {
  if (retained === undefined) retained = splitLists.get(route);
  const open = new Map(), across = new Map(), memo = (m, el, f) => {
    let v = m.get(el);
    if (v === undefined) {
      m.set(el, v = f(el));
    }
    return v;
  };
  const passable = (el) => memo(open, el, (e) => !e.hasAttribute("navigationKey") && !excluded(e));
  const sideways = (el) => memo(across, el, (e) => {
    const s = getComputedStyle(e);
    return /flex/.test(s.display) && s.flexDirection.startsWith("row") || Number(e.getAttribute("data-exact-estimated-item-width")) > 0;
  });
  let empty = null;
  candidates: for (const el of listsIn(route, root)) {
    if (!passable(el)) {
      continue;
    }
    for (let up = el.parentElement; up !== route; up = up.parentElement) {
      if (!up || !passable(up) || up.hasAttribute("data-exact-list") && !sideways(up)) {
        continue candidates;
      }
    }
    if (sideways(el)) {
      continue;
    }
    const { owners, pushers } = ownersOf(el, routeMatches);
    if (firstListRow(el, pushers)) {
      return { list: el };
    }
    if (el === retained && !firstListRow(el, owners)) {
      empty = { list: el };
    }
  }
  return empty;
}

/** The route's own child box written `navigationSplit="placeholder"` (LLP 1127 D1): it asks, and shows while nothing is selected. */
const ownPlaceholder = (route) => route ? viewChildren(route).find((box) => box.getAttribute("navigationSplit") === "placeholder" && !box.hasAttribute("navigationKey") && !leaving(box)) : undefined;
/** The list column's width `navigationSplit` names, a whole number of px from 1 to 999999 (exact_kernel `split_width`), else 0. */
const splitWidth = (said) => /^[1-9]\d{0,5}$/.test(said ?? "") ? Number(said) : 0;

function containerWidth(route) {
  if (!route) return 0;
  if (ownPosition(route) === "fixed") {
    return globalThis.document?.documentElement?.clientWidth ?? globalThis.innerWidth ?? 0;
  }
  const box = route.offsetParent ?? viewParent(route);
  return box?.clientWidth ?? 0;
}

function routeAsk(route, sheet) {
  const said = route?.getAttribute("navigationSplit"), explicit = splitWidth(said), named = explicit > 0;
  const asked = named || said === "split" || !!ownPlaceholder(route);
  const eligible = asked && !!route && said !== "none" && !sheet(route);
  const placed = eligible && /^(absolute|fixed)$/.test(ownPosition(route));
  return { eligible, placed, width: named ? explicit : 320 };
}

/** Recheck authored admission even while narrow and plan 3 -> 2 -> 1 columns (LLP 1127 D1, D22). */
export function planSplit(routes, selected, sheet, wide, root, routeMatches, sheetAt) {
  const route = routes[0];
  if (typeof globalThis.getComputedStyle !== "function" || typeof globalThis.matchMedia !== "function") {
    route && splitLists.delete(route);
    routes[1] && splitLists.delete(routes[1]);
    return { width: 0, middle: 0, detail: 0, columns: 1, leadingStart: -1, leadingEnd: -1, list: null, middleList: null, triple: false, hasMiddle: false };
  }
  const primary = routeAsk(route, sheet);
  if (route && !primary.eligible) {
    routeLists.delete(route);
  }
  const foundRoot = primary.eligible ? findPushingList(route, splitLists.get(route), root, routeMatches) : null;
  const atFold = primary.placed ? foldColumns(route) : null;
  const triple = primary.placed && !!oracle?.triple?.(route);
  const middleRoute = routes[1];
  const middleAsk = middleRoute ? routeAsk(middleRoute, sheet) : { eligible: false, placed: false, width: 320 };
  const hasMiddle = triple && middleAsk.placed && !!oracle?.middle?.(middleRoute);
  if (middleRoute && !hasMiddle) {
    routeLists.delete(middleRoute);
    splitLists.delete(middleRoute);
  }
  const foundMiddle = hasMiddle ? findPushingList(middleRoute, splitLists.get(middleRoute), root, routeMatches) : null;

  let width = 0, middle = 0, detail = 0, columns = 1, leadingStart = -1, leadingEnd = -1;
  if (hasMiddle) {
    const w0 = primary.width, w1 = middleAsk.width, boxW = containerWidth(route);
    const hasDetail = routes.some((r, i) => i > 1 && i <= selected && !sheet(r) && sheetAt(routes, i) < 0);
    if (!atFold && wide() && boxW >= w0 + w1 + MIN_DETAIL) {
      columns = 3;
      width = w0;
      middle = w1;
      detail = w0 + w1;
      leadingStart = 0;
      leadingEnd = 1;
    } else if (hasDetail) {
      if (atFold) {
        columns = 2;
        width = atFold.list;
        detail = atFold.detail;
        leadingStart = 1;
        leadingEnd = 1;
      } else if (wide() && boxW >= w1 + MIN_DETAIL) {
        columns = 2;
        width = w1;
        detail = w1;
        leadingStart = 1;
        leadingEnd = 1;
      }
    } else if (atFold) {
      columns = 2;
      width = atFold.list;
      detail = atFold.detail;
      leadingStart = 0;
      leadingEnd = 0;
    } else if (wide()) {
      columns = 2;
      width = w0;
      detail = w0;
      leadingStart = 0;
      leadingEnd = 0;
    }
  } else {
    width = atFold ? atFold.list : primary.placed && wide() ? primary.width : 0;
    detail = atFold?.detail ?? width;
    if (width > 0) {
      columns = 2;
      leadingStart = 0;
      leadingEnd = 0;
    }
  }

  if (route && foundRoot && (width || splitLists.has(route))) {
    splitLists.set(route, foundRoot.list);
  } else if (route) {
    splitLists.delete(route);
  }
  if (middleRoute && foundMiddle && (width || splitLists.has(middleRoute))) {
    splitLists.set(middleRoute, foundMiddle.list);
  } else if (middleRoute) {
    splitLists.delete(middleRoute);
  }

  return {
    width,
    middle,
    detail,
    columns,
    leadingStart,
    leadingEnd,
    list: foundRoot?.list,
    middleList: foundMiddle?.list,
    triple,
    hasMiddle,
  };
}

export function captureSplitRow(event, root, last) {
  pressedRow = null;
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }
  // Include a middle route currently shown as `detail` (2-col `[root, middle]`) so an action row
  // pressing into `middle-detail` highlights immediately once its detail route mounts.
  const route = event.target.closest?.('[data-exact-split="list"], [data-exact-split="middle"], [data-exact-split="detail"]');
  const list = route && splitLists.get(route);
  if (!list || !root?.contains(route)) {
    return;
  }
  let owner = event.target;
  while (owner && owner !== list && rowPress(owner) === null && !rowHref(owner)) {
    owner = owner.parentElement;
  }
  if (owner?.matches("a[href]") && (owner.target && owner.target !== "_self" || owner.hasAttribute("download"))) {
    return;
  }
  if (owner && rowPress(owner) === "true" && isListRow(list, owner)) {
    const candidate = pressedRow = {
      row: owner,
      list,
      route,
      from: last?.url,
      event,
    };
    setTimeout(() => {
      if (pressedRow === candidate) {
        pressedRow = null;
      }
    }, 0);
  }
}

export function applySplitRow(op) {
  pendingRow = pressedRow && pressedRow.event.eventPhase !== 0 && op.url !== pressedRow.from ? {
    row: pressedRow.row,
    list: pressedRow.list,
    route: pressedRow.route,
    id: String(op.top),
    url: op.url,
  } : null;
  pressedRow = null;
}

/** Href rows restore from retained visits. Action-only rows remember a router change made inside a normal click dispatch. */
export function detailRows(routes, found, visits, visitOf, routeMatches) {
  const linked = (href) => href?.startsWith("/") && !href.startsWith("//") && routeMatches(href);
  for (let i = 1; i < routes.length; i++) {
    const route = routes[i];
    const ownerRoute = found.hasMiddle && i >= 2 ? routes[1] : routes[0];
    const ownerList = found.hasMiddle && i >= 2 ? found.middleList : found.list;
    const visit = visitOf(route), id = visit == null ? null : String(visit), url = id == null ? undefined : visits.get(id);
    let action = actionRows.get(route);
    if (id != null && pendingRow?.id === id && pendingRow.url === url) {
      action = pendingRow;
    }
    const valid = id != null && action && action.route === ownerRoute && action.list === ownerList && action.url === url && rowPress(action.row) === "true" && isListRow(ownerList, action.row);
    if (valid) {
      actionRows.set(route, action);
    } else {
      actionRows.delete(route);
    }
    const link = url == null || !ownerList || !linked(url) ? null : firstListRow(ownerList, ownersOf(ownerList, routeMatches).byHref.get(url) ?? [], (el) => rowPress(el) === null);
    const row = link ?? (valid ? action.row : null);
    if (row) {
      rowOf.set(route, row);
    } else {
      rowOf.delete(route);
    }
  }
}

/** Mark the active selection row in each visible leading column and return the shown detail route's index (or -1). */
export function markSplitRows(root, routes, selected, shownIn, found, sheet) {
  const split = found.width;
  const detail = split ? routes.findLastIndex((r, i) => i > found.leadingEnd && i <= selected && !sheet(r) && shownIn[i] < 0) : -1;
  const kept = new Set();
  if (split > 0) {
    for (let col = found.leadingStart; col <= found.leadingEnd; col++) {
      const list = col === 0 ? found.list : found.middleList;
      const hi = col < found.leadingEnd ? col + 1 : detail;
      const lo = col + 1;
      let row = null;
      for (let i = hi; i >= lo && !row; i--) {
        row = rowOf.get(routes[i])?.isConnected ? rowOf.get(routes[i]) : null;
      }
      if (!row && hi >= lo && list) {
        row = firstListRow(list, list.querySelectorAll("[aria-current]"), (el) => !["false", ""].includes(el.getAttribute("aria-current")));
      }
      if (row) kept.add(row);
    }
  }
  const hosts = [routes[0], routes[1]].filter(Boolean);
  for (const el of hosts.length ? treeWatch(root).carrying("data-exact-split-row") : []) {
    if (!kept.has(el) && hosts.includes(el.closest?.("[navigationKey]"))) {
      el.removeAttribute("data-exact-split-row");
    }
  }
  for (const row of kept) {
    row.toggleAttribute("data-exact-split-row", true);
  }
  return detail;
}

/** Project the empty-detail placeholder (authored `navigationSplit="placeholder"` or the shell's default). */
export function updateSplitPlaceholder(routes, found, detail, inspector, marked) {
  const split = found.width, empty = split > 0 && detail < 0, box = viewParent(routes[0]);
  const primaryOwn = ownPlaceholder(routes[0]), middleOwn = found.columns === 3 ? ownPlaceholder(routes[1]) : undefined;
  const own = middleOwn ?? primaryOwn, ownHost = middleOwn ? routes[1] : routes[0];
  for (const host of [routes[0], routes[1]]) {
    if (!host) continue;
    const kept = host === ownHost ? own : undefined;
    const was = shownPlaceholders.get(host);
    if (was && was !== kept && ownPlaceholder(marked.get(was)) !== was) {
      was.removeAttribute("data-exact-split-placeholder");
    }
    shownPlaceholders.set(host, kept);
  }
  if (own && ownHost) {
    own.toggleAttribute("data-exact-split-placeholder", empty);
    marked.set(own, ownHost);
    placeEdge(own, empty ? found.detail : null, routes[0]);
  }
  box?.toggleAttribute("data-exact-split-empty", empty && !own);
  box && placeEdge(box, empty && !own ? found.detail : null, routes[0]);
  box?.toggleAttribute("data-exact-split-inspector", empty && inspector >= 0);
  if (empty && box) {
    box.style.setProperty("--exact-split", `${split}px`);
    box.style.setProperty("--exact-split-detail", `${found.detail}px`);
    box.style.setProperty("--exact-split-inspector", inspector >= 0 ? "320px" : "");
    if (own && ownHost) {
      ownHost.style.setProperty("--exact-split-pane", `${containerWidth(ownHost) - found.detail - (inspector >= 0 ? 320 : 0)}px`);
    }
  }
}
