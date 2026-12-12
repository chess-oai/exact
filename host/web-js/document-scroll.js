// @ref LLP 1048.003 D4 — the page's scroller and the places it takes between routes.
import { NAV_ROOTS, viewParent, visitOf, pageScroller, isDocumentScroll, syncDocumentScrollLock, isDocumentScrollLocked, pageOffer, holdPage, onPageOffer, placeOf, keepPlace } from './navigation.js';
import { Fit } from './document.js';
import { Hooks } from './tree.js';
import { onMount, onEnd, Scrolls } from './rt.js';
import { rowsWait } from './mount.js';

/** The elements that may be the page's scroller: `<html data-scrolldocument>`
 * while one is (D4), which the shell's rule reads, as the web host's glue.
 * One in a route or panel the projection hid is `data-exact-offpage`, an inner
 * scroller again, so a covered route's content leaves the page's height. When
 * the page's one scroller changes, it is given the page's scroll it last had:
 * a route opened anew starts at its top, one shown again where the reader left
 * it. Each one's place is kept as the page scrolls, since by the time a commit
 * switches them, moving the focus into the route shown may have scrolled the
 * page. The page's scroller's ancestors in the root are `data-exact-frame`,
 * which the shell's rule lays out in flow and as tall as their content (a
 * `:has()` would cost a style recalculation at every change).
 *
 * With none marked, the scroller of a route the window shows alone is the
 * page's (navigation/page-scroll.js): `<html data-scrolldocument="route">`,
 * the scroller `data-exact-page-scroller` and its stack
 * `data-exact-page-stack`, whose other routes the shell pins to the window. A
 * scroller that becomes the page's, or stops being it, keeps its place: the
 * page takes the offset the inner scroller had, and the inner scroller the
 * page's, so a route the reader comes back to is where they left it and the
 * route beneath a push stays still while the push plays. */
const PAGE = "data-exact-page-scroller", DOC = "data-scrolldocument", FRAME = "data-exact-frame", OFF = "data-exact-offpage", PSTACK = "data-exact-page-stack";
const far = (x, y, a, b) => Math.abs(x - a) > 0.5 || Math.abs(y - b) > 0.5;
const scrollWin = p => { if (far(globalThis.scrollX || 0, globalThis.scrollY || 0, p[0], p[1])) scrollTo(...p); };
const Docs = new Set();
let Marked = false, Page = null, PageRoute = null, Listening = false, Path = [], Offered = null, Stack = null, Navigation = null;
const Scrolled = new WeakMap();
/** The page's place as it left each history entry (navigation.js's `exact`), as the browser keeps an entry's scroll
 * position, while this document lasts: after a reload the browser's own restoration places the page. The history owner
 * decides when the page has left an entry and when it has come back to one (`Places`, navigation.js); the runtime puts
 * the place back once the route is built and its data has arrived (`putBack`). */
const Kept = new Map();
/** The page's places between navigations:
 * - `Sampled`: its place as an app's navigation is about to show another visit (router.js), taken before the tree
 *   update can change it, which the history owner keeps for the entry left once it moves to another (`left`).
 * - `Return`: the entry a Back, a Forward or the app's own `back` came back to (`at`), with the place it goes back to,
 *   if one is kept (or the own place of a kept scroller shown again by that return), and the person's scrolls then
 *   (`since`). It lasts until that page is shown with its data.
 * - `Own`: transient place of a kept scroller shown again in the current commit, merged into `Return.place` if a return
 *   follows and dropped otherwise.
 * - `Hold`: a place to keep over the browser's restoration (`echoed`).
 * - `Fresh`: a visit whose entry holds a new page not yet displayed (`{ id, at }`), consumed once on its projection so
 *   a retained scroller starts at its authored position instead of the replaced page's scroll.
 * - `Projected`: the visit on top and its location as the last tree update showed them (router.js).
 * - `Top`: the visit on top as the tree update under way shows it, else as the last one showed it (`sampleBefore`).
 * - `Moved`: the visit on top that the tree update under way shows at another path, outside a Back or Forward: one
 *   `replace` gave a new page, which keeps the visit's id and so its route's key (`sampleBefore`): `{ id, url, placed }`,
 *   `placed` the scroller started over for it. It lasts until the projection after the tree update has run
 *   (`moveDone`), which may offer the route's scroller only then.
 * - `Arrived`: whether the route's data has arrived (router.js). */
let Sampled = null, Return = null, Own = null, Hold = null, Replaced = null, Fresh = null, Projected = null, Top = null, Moved = null, Arrived = () => true;
export const waitFor = arrived => { Arrived = arrived; };
/** The visit on top and its location, which a tree update has shown (router.js): the launched router's, then each
 * commit's. The first tree, marked before then, shows the launched visit, which is the route of a page with no
 * navigation root (`routeOf`), and so the route the document loaded at. */
export const projected = (id, url) => {
  const launch = Top === null;
  Projected = { id: String(id), url };
  Top = Projected.id;
  if (!launch) return;
  if (Launched === null && !navigationRoot()) Launched = Top;
  if (Page) WasPage.set(Page, PageRoute = routeOf(Page));
};
/** A fragment's scroll (router.js) has placed the page: hold it across any traversal echo still settling, else clear. */
export const fragmentPlaced = () => {
  Hold = Navigation?.settling && Marked && Page?.isConnected
    ? { place: [scrollX, scrollY], page: Page, id: Projected?.id, url: Projected?.url, since: Navigation?.personScrolls }
    : null;
};
const entry = () => Navigation?.entry?.exact;
const shows = (id, url) => Projected != null && Projected.id === String(id) && Projected.url === url;
/** Whether the tree shows the entry shown, its page scroller in the entry's route: the history moves before a tree
 * update a view transition holds (rt.js `commit`), and two entries of one visit differ by their fragment. */
const showing = () => {
  const shown = Navigation?.entry;
  return shown != null && shows(shown.id, shown.url) && PageRoute === Projected.id;
};
/** The scrollers that have been the page's, each with the route it last showed: one shown again for that route was kept
 * beneath the route shown, with a place of its own; one shown for another, as a page with no navigation root shows each
 * visit, takes that visit's place. `Shown`: the document has shown a page scroller, or the app has put a new page in
 * history. `Launched`: the visit the document loaded at, the route its navigation root names, or with none the visit
 * on top, at the first tree this module sees (undefined until then). */
const WasPage = new WeakMap();
let Shown = false, Launched;
/** The page's place now, or the one it still waits to go back to unless the person has scrolled since; none where the
 * document scrolls no page, or shows another entry's. An ordinary commit, which shows the same page scroller, reads no
 * window scroll offset (#2647): it is read here, as the page leaves an entry, and in `echoed`. */
function sample() {
  if (!Marked || !Page?.isConnected || !("scrollY" in globalThis)) return null;
  if (Return?.place && Return.at === entry() && Navigation?.personScrolls === Return.since) return Return.place;
  if (!showing()) return null;
  // Kept for the scroller too, which a route kept beneath the next goes back to: a scroll in the task that leaves has
  // reported no event yet
  const place = [scrollX, scrollY];
  Scrolled.set(Page, place);
  return place;
}
/** A location's path, without the query and fragment that keep its page (LLP 1153 D5). */
const pathOf = url => url.split(/[?#]/)[0];
/** Samples the page before a tree update (router.js) that changes the visit on top to `top`, another than the page's,
 * outside a Back or Forward, whose place `popstate` took (navigation.js); or notes that it shows that visit at `url`,
 * another path (`Moved`). */
export function sampleBefore(top, url) {
  const was = Projected?.id ?? PageRoute;
  top = String(top);
  if (was !== null && top !== was && top !== PageRoute && !Navigation?.traversing) Sampled = sample();
  Moved = top === Projected?.id && pathOf(url) !== pathOf(Projected.url) && !Navigation?.traversing ? { id: top, url, placed: null } : null;
  Top = top;
}
/** The tree update and the projection after it have run (router.js `afterCommit`). */
export const moveDone = () => { Moved = null; };
/** What the history owner (navigation.js) tells the runtime, and asks it. */
const Places = {
  /** The page's place as a Back or Forward begins, before the router hears it and before the browser restores the next
   * entry's. */
  sample,
  /** The page left entry `at` by a navigation that stands, with `place`: a Back or Forward's sample, else the app's.
   * The page a push leaves keeps its place this way, as does a page that stays across entries of the visit shown. */
  left(at, place = Sampled) {
    if (place) Kept.set(at, place);
    if (Fresh?.at === at) Fresh = null;
    Sampled = null;
  },
  /** Entry `at` is about to display visit `id` for the first time after its path changed while covered or on Back. */
  fresh(id, at) {
    Own = null;
    Fresh = { id: String(id), at };
  },
  /** A Back, a Forward or the app's own `back` came back to entry `at`. The page goes back to the kept scroller's own
   * place if one was just shown again for it, else the entry's kept place, else the browser's own restoration. */
  arrived(at) {
    Replaced = Fresh = null;
    Return = { at, place: Own ?? Kept.get(at) ?? null, since: Navigation?.personScrolls };
    Own = null;
  },
  /** A Back, a Forward or the app's own `back` came back to entry `at` with a new page in it (`replace(back(r), u)`,
   * or a page placed in the entry while covered), which its app placed as the Back or Forward's tree update ran (`now`),
   * or by the history's echo. */
  replaced(at, now, id) {
    Places.renewed(at, at);
    if (id != null && !(Page?.isConnected && PageRoute === String(id))) Fresh = { id: String(id), at };
    if (now) Places.echoed(null, true);
    else Replaced = at;
  },
  /** The history's echo of the app's own `back` has come, or a Back or Forward's tree update has run, before the
   * browser restores the entry's position by its own record. Where the tree shows another page than the entry's (one a
   * Back put in it, the page of a navigation the app answered the Back with, `redirect`, or one a navigation queued
   * behind the echo shows), that record is not the page's, and the page stays where the app placed it. */
  echoed(redirect, force = false) {
    const replaced = Replaced !== null && Replaced === entry();
    if (!Marked || !Page?.isConnected || (!force && !replaced && showing())) return;
    if (redirect && !shows(redirect.top, redirect.url)) return;
    if (replaced) Replaced = null;
    const since = Navigation?.personScrolls;
    // Keep the first sample over the echo that follows a redirected Back, which sees the place the browser restored
    if (Hold?.page === Page && shows(Hold.id, Hold.url) && Hold.since === since) return;
    Hold = { place: [scrollX, scrollY], page: Page, id: Projected?.id, url: Projected?.url, since };
  },
  /** Entries `from` to `to` hold new pages, a push's and the ones after it or a page that replaced another, and keep
   * no place. */
  renewed(from, to = Infinity) {
    Shown = true;
    Own = null;
    for (const at of Kept.keys()) if (at >= from && at <= to) Kept.delete(at);
    if (Return?.at >= from && Return.at <= to) Return = null;
    if (Replaced !== null && Replaced >= from && Replaced <= to) Replaced = null;
    if (Fresh != null && Fresh.at >= from && Fresh.at <= to) Fresh = null;
  },
  /** Whether the runtime, not fragment.js, puts back the page's place: wherever the document scrolls a page. */
  owns: () => Marked && !!Page,
  /** A traversal has ended (`settling`). */
  settle: putBack,
};
/** Whether a scroller says `scroll-restoration="manual"`, which both web targets write as `data-scrollrestoration`, as
 * they write a prop with no DOM name (contract/lower/src/dataset.rs). */
const manual = e => e.dataset?.scrollrestoration === "manual";
/** The page's navigation root, or null where it has none. */
const navigationRoot = () => (NAV_ROOTS ? document.querySelector?.("#exact-root [navigationBack]") ?? null : null);
/** The router visit id (`data-exact-visit`) of `el`, falling back to `navigationKey` when unvisited. */
const visitKey = el => {
  const v = visitOf(el);
  return v != null ? String(v) : el?.getAttribute?.("navigationKey") ?? null;
};
/** The visit id of the route that holds `e`. A page with no navigation root is the route of the visit on top,
 * as a website's page is the route of its location (LLP 1153 D5), and so takes the places a route does; null outside
 * every route of a page that has a root. */
const routeOf = e => {
  const r = e.closest?.("[navigationKey]");
  return r ? visitKey(r) : navigationRoot() ? null : Top;
};
const Scrolling = new Set();
const hidden = e => {
  for (let a = e; a; a = a.parentElement) {
    if (a.style?.getPropertyValue?.("visibility") === "hidden" || a.style?.getPropertyValue?.("display") === "none") return true;
  }
  return false;
};
const dispatchDocScroll = (prop, ending) => ev => {
  if (!isDocumentScroll(ev)) return;
  const targets = [];
  for (const e of Offered ? [...Docs, Offered] : [...Docs]) {
    if (!e.isConnected) {
      Docs.delete(e);
      Scrolling.delete(e);
    } else if (pageScroller(e)) {
      if (!ending) Scrolling.add(e);
      if ((!ending || Scrolling.has(e)) && e[prop]?.size) targets.push([e, [...e[prop]]]);
    }
  }
  if (ending) Scrolling.clear();
  for (const [e, fns] of targets) for (const fn of fns) if (e[prop]?.has(fn) && pageScroller(e)) fn(ev);
};
// Leaves a scroller whose own offsets the app writes or follows an inner one: as the page's, they would be the
// window's (its scroll handlers hear the page's scrolls, `dispatchDocScroll`)
const ownsScroll = e => "$scrollTop" in e || "$scrollLeft" in e || "$followEnd" in e || !!e.$list || e.$zoom != null;
export function markDocument(sync) {
  if (Launched === undefined) { const root = navigationRoot(); Launched = root ? visitKey(root) : Top; }
  // `<html>` is served marked where the page rendered ahead scrolls the document. Once no row of that page waits to
  // be adopted, the mark is this view's to keep or take away: a page built in place of the one served, or a row built
  // afresh in it (mount.js), may have no such scroller. The first marks come before a box of that page is built, so
  // it is built under the root's `display` it keeps: under the served mark the shell lays the root out as a grid, and
  // a later change of `display` builds every box again. A row that waited is adopted outside a commit, so the mount
  // runs the marks once the last is (mount.js `settleSlice`).
  const html = document.documentElement, waiting = rowsWait();
  const wait = !Marked && waiting && html?.getAttribute?.(DOC) === "";
  if (!sync && !Marked && !waiting) Marked = !!html?.hasAttribute?.(DOC);
  const offer = sync || wait ? null : pageOffer(ownsScroll);
  if (!Docs.size && (sync || !Marked && !Page && !offer)) return;
  const live = [];
  for (const e of Docs) {
    if (!e.isConnected) {
      Docs.delete(e);
      Scrolling.delete(e);
    } else if (e.getAttribute(DOC) === "true") (hidden(e) ? e.setAttribute(OFF, "") : live.push(e));
    else e.removeAttribute(OFF);
  }
  if (sync) { for (const e of live) e.removeAttribute(OFF); return; }
  if (!live.length && wait) return;
  const offered = live.length ? null : offer?.scroller ?? null, page = live.length === 1 ? live[0] : offered;
  // Whether the realm scrolls a window, asked without reading how far: that read brings layout up to date.
  const scrolls = typeof globalThis.scrollTo === "function" && "scrollY" in globalThis;
  if ((live.length > 0 || offered) && !Listening && typeof addEventListener === "function") {
    Listening = true;
    const onScroll = dispatchDocScroll("$docScroll", false);
    const onResize = () => {
      padViewport();
      const m = Marked ? html?.getAttribute?.(DOC) : null;
      if (m != null) Path.map(frameExtra).forEach((x, i) => setFrameMin(Path[i], x, m));
    };
    addEventListener("scroll", ev => {
      if (!isDocumentScrollLocked() && scrolls && isDocumentScroll(ev) && Page?.isConnected && pageScroller(Page)) Scrolled.set(Page, [scrollX, scrollY]);
      onScroll(ev);
    }, { passive: true });
    addEventListener("scrollend", dispatchDocScroll("$docScrollEnd", true), { passive: true });
    addEventListener("resize", onResize, { passive: true });
    globalThis.visualViewport?.addEventListener("resize", onResize, { passive: true });
  }
  // Read both places, scroll-padding, and content-box frame padding before mutating attributes (#3648).
  const carried = offered !== Offered && scrolls ? { left: Offered, from: [scrollX, scrollY], to: offered && placeOf(offered) } : null;
  const nextMarked = live.length > 0 || !!offered;
  const mode = !nextMarked ? null : offered ? "route" : "", wasMode = html?.getAttribute?.(DOC) ?? null;
  const nextPadded = nextMarked && page?.isConnected ? page : null;
  const prefetchedPadding = nextPadded && nextPadded !== Padded && !globalThis.__exactRender
    ? (offered && nextPadded === offered && offer.held?.scrollPadding
      ? offer.held.scrollPadding
      : readScrollPadding(nextPadded))
    : null;
  const path = [];
  for (let a = offered === offer?.route ? offered : page?.parentElement; a && a.id !== "exact-root"; a = a.parentElement) path.push(a);
  const frameExtras = nextMarked ? path.map(a => (!Path.includes(a) || mode !== wasMode ? frameExtra(a) : null)) : null;
  if (offered !== Offered) { Offered?.removeAttribute(PAGE); offered?.setAttribute(PAGE, ""); }
  for (const e of live) {
    e.removeAttribute(OFF);
    e.$bootScroll = e.$bootScrollEnd = false;
    if (!e.$jump) Scrolls.delete(e);
  }
  const was = Marked;
  Marked = nextMarked;
  if (wasMode !== mode) mode === null ? html?.removeAttribute?.(DOC) : html?.setAttribute?.(DOC, mode);
  if (Marked !== was) Fit?.();
  for (const a of Path) if (!path.includes(a)) { a.removeAttribute(FRAME); setFrameMin(a, 0); }
  for (let i = 0; i < path.length; i++) {
    const a = path[i];
    if (!a.hasAttribute(FRAME)) a.setAttribute(FRAME, "");
    if (frameExtras?.[i] != null) setFrameMin(a, frameExtras[i], mode);
  }
  Path = path;
  const stack = offered ? viewParent(offer.route) : null;
  if (stack !== Stack) { Stack?.removeAttribute(PSTACK); stack?.setAttribute(PSTACK, ""); Stack = stack; }
  holdPage(offered ? offer : null);
  // A lock keeps the place of the page it locked, so it is let go before the page's scroller changes or shows another
  // route, and taken again once the page has its place
  let winZero = carried && carried.from[0] === 0 && carried.from[1] === 0;
  const moveTo = (target, x, y) => {
    if (target === globalThis && winZero && !far(0, 0, x, y)) return;
    if (target !== globalThis && target === carried?.left && !far(0, 0, x, y)) return;
    if (far(target === globalThis ? (globalThis.scrollX || 0) : target.scrollLeft, target === globalThis ? (globalThis.scrollY || 0) : target.scrollTop, x, y)) {
      if (target === globalThis) winZero = false;
      target.scrollTo(x, y);
    }
  };
  const route = page && routeOf(page);
  // Brought back: by a Back or Forward under way that lands on its entry, or to the entry come back to, whose visit
  // the page shows. A Back whose tree update a view transition held is no longer under way here, but is no replace;
  // a replace queued behind the echo of the app's own `back` shows another path than that entry's, and is one.
  const brought = Navigation?.returning || Return != null && Return.at === entry() && route === String(Navigation.entry?.id);
  let fresh = Fresh != null && route === Fresh.id;
  let moved = Moved !== null && route === Moved.id && page !== Moved.placed && !(brought && (Navigation?.returning || pathOf(Navigation.entry?.url ?? "") === pathOf(Moved.url)));
  if (offered !== Offered || page && (Page !== page || route !== PageRoute) || fresh || moved) syncDocumentScrollLock([], { restore: false });
  const keepOwn = to => {
    Own = to && !Return ? to : null;
    if (to && Return?.at === entry() && route === String(Navigation?.entry?.id)) Return.place = to;
  };
  if (offered !== Offered) {
    if (carried?.left?.isConnected) { moveTo(carried.left, carried.from[0], carried.from[1]); keepPlace(carried.left, carried.from); }
    if ((fresh || moved) && offered) {
      if (fresh) Fresh = null;
      if (moved) Moved.placed = offered;
      fresh = moved = false;
      Scrolled.delete(offered);
      keepPlace(offered, [0, 0]);
      if (scrolls && !manual(offered)) moveTo(globalThis, offered.$scrollLeft ?? 0, offered.$scrollTop ?? 0);
      Own = null;
    } else {
      if (carried?.to) moveTo(globalThis, carried.to[0], carried.to[1]);
      keepOwn(offered && WasPage.has(offered) ? carried?.to : null);
    }
    Offered = offered;
    // An authored scroller the page turns to instead takes its own place below
    Page = offered ? page : null;
    PageRoute = Page && routeOf(Page);
  }
  // A scroller that left the page (a popped route's, or the rendered page's once adopted) hands nothing on, and the
  // first page a load shows is where the browser puts it. One kept beneath the route shown goes back to its own place;
  // one new to the page, or the same one showing another visit or a replacement shown for the first time, starts where
  // its `scrollTop` puts it, also where a stack mounts only its top route, unless a Back, a Forward or the app's own
  // `back` brought back a page already shown, which goes back to its entry's place once its data has arrived
  // (`putBack`). What the app or a fragment does after the tree update places the page over that start. One under
  // `scroll-restoration="manual"` stays where it is (LLP 1153 D5.1).
  const renew = fresh || moved;
  if (page && (Page !== page || route !== PageRoute || renew)) {
    if (fresh) Fresh = null;
    if (renew) Scrolled.delete(page);
    const back = !renew && brought;
    const kept = !renew && Page !== page && Scrolled.has(page) && WasPage.get(page) === route;
    if (scrolls && !manual(page)) {
      if (kept) { const to = Scrolled.get(page); moveTo(globalThis, to[0], to[1]); }
      else if (!back && (Shown || route !== Launched)) moveTo(globalThis, page.$scrollLeft ?? 0, page.$scrollTop ?? 0);
    }
    keepOwn(kept ? Scrolled.get(page) : null);
    Page = page;
    PageRoute = route;
  }
  else if (!page && Page && (!Page.isConnected || !Docs.has(Page))) Page = PageRoute = null;
  if (Page) WasPage.set(Page, PageRoute), Shown = true;
  if (moved && page) Moved.placed = page;
  Sampled = null;
  const padded = Marked && Page?.isConnected ? Page : null;
  if (padded !== Padded) padViewport(padded, padded === nextPadded ? prefetchedPadding : null);
  syncDocumentScrollLock(offered ? [offered] : live);
}

/** Puts back a held place (`echoed`), then makes the pending return once the browser has restored the entry by its own
 * record (navigation.js `settling`), the tree shows the entry and the route's data has arrived (router.js, as a
 * fragment's scroll waits: LLP 1153 D5). The browser's record can differ, so the runtime's place is the one that
 * stands. A scroller kept beneath the route shown goes back to its own place. Nothing moves once the page has left the
 * entry or the person has scrolled, or where the page says `scroll-restoration="manual"`. Pictures that load above
 * the place later keep the reader's place by the browser's scroll anchoring (CSS Scroll Anchoring 1). */
export function putBack() {
  if (Navigation?.settling) return;
  Own = null;
  if (Hold) {
    const { place, since, page, id, url } = Hold;
    Hold = null;
    if (Navigation?.personScrolls === since && Marked && page === Page && Page?.isConnected && shows(id, url)) scrollWin(place);
  }
  if (!Return) return;
  if (entry() !== Return.at) {
    Return = null;
    return;
  }
  if (!showing() || !Page?.isConnected || !Arrived()) return;
  // End the return once its page is shown with its data, so a scroller a later action mounts starts as any does
  const { place, since } = Return;
  Return = null;
  if (place && Navigation?.personScrolls === since && Marked && !manual(Page)) scrollWin(place);
}

const EDGES = ["padding-top", "padding-bottom", "border-top-width", "border-bottom-width"];
const styleOf = e => !globalThis.__exactRender && typeof getComputedStyle === "function" && e?.isConnected ? getComputedStyle(e) : null;
const frameExtra = a => {
  const s = a.hasAttribute?.("navigationKey") ? styleOf(a) : null;
  return s?.boxSizing === "content-box" ? EDGES.reduce((n, k) => n + (parseFloat(s.getPropertyValue(k)) || 0), 0) : 0;
};
const setFrameMin = (a, ex, m) => {
  const st = a.style, mh = "min-height", f = a.$fm;
  if (ex > 0) {
    a.$fm ??= st.getPropertyValue(mh);
    st.setProperty(mh, `calc(${m ? "100svh" : "100%"} - ${ex}px)`, "important");
  } else if (f != null) {
    a.$fm = null;
    f ? st.setProperty(mh, f) : st.removeProperty(mh);
  }
};

const PADDING = ["scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left"];
let Padded = null;
function readScrollPadding(page) {
  const s = styleOf(page);
  return s ? PADDING.map(name => s.getPropertyValue(name)) : null;
}
/** Copies the scroll padding of `page`, the scroller of the page the document scrolls, to `<html>`, or clears it. While
 * the document scrolls the page the viewport is the scroll container, and only a scroll container's padding applies
 * (CSS Scroll Snap 1), so a fragment, a `scrollIntoView` and the focus stop clear of a bar fixed over the page. Read
 * again on resize, where viewport units compute anew. */
function padViewport(page = Padded, values = null) {
  Padded = page;
  if (globalThis.__exactRender) return;
  const html = document.documentElement, got = values ?? (page?.isConnected ? readScrollPadding(page) : null);
  for (let i = 0; i < PADDING.length; i++) {
    const name = PADDING[i], value = got?.[i];
    if (value && value !== "auto") {
      if (html?.style?.getPropertyValue?.(name) !== value) html?.style?.setProperty?.(name, value);
    } else if (html?.style?.getPropertyValue?.(name)) {
      html?.style?.removeProperty?.(name);
    }
  }
}

function track(e) {
  onMount(() => Docs.add(e));
  onEnd(() => {
    Docs.delete(e);
    if (e.getAttribute?.(DOC) === "true") e.setAttribute(OFF, "");
  });
}

/** The history owner (navigation.js) the page's places follow, which tells them when the page leaves an entry and when
 * it comes back to one (`Places`) */
function connect(history) {
  Navigation = history;
  history.places = Places;
}

/** Page scrolling, which a plan installs where it can have a page scroller: a node that may say `scrollDocument`, or a
 * navigation root, whose projection offers a route's scroller (emit.rs; LLP 1047.002 D1). */
export function installDocumentScroll() {
  Hooks.documentScroll = { mark: markDocument, track, connect };
  onPageOffer(markDocument);
}
