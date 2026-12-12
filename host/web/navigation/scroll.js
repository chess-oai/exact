import { inertAncestor } from "./layers.js";
import { withOpenPopovers } from "./facts.js";
import { PAGE } from "./page-scroll.js";
import { inTreeOrder, nodeType } from "./watch.js";

// The eager scrollFollowEnd projection also belongs to this DOM controller.
export function scrollFollowers(positionContexts, schedule = (fn, ms) => setTimeout(fn, ms), cancel = (t) => clearTimeout(t)) {
  // An explicit chat/log policy, not CSS overflow anchoring: keep the end
  // visible across resizing only while the reader is already there.
  const followedScrolls = new Map();
  const docTarget = () =>
    typeof globalThis.addEventListener === "function" ? globalThis : globalThis.document ?? null;
  function documentTargets(el) {
    const doc = el.ownerDocument ?? globalThis.document;
    const out = [];
    for (const node of [doc?.documentElement, doc?.scrollingElement, doc?.body, doc?.getElementById?.("exact-root")]) {
      if (node && node !== el && !out.includes(node)) {
        out.push(node);
      }
    }
    return out;
  }
  function isDocPort(el, scroller) {
    const doc = scroller.ownerDocument ?? globalThis.document;
    return el === doc || el === globalThis || el === doc?.scrollingElement || el === doc?.documentElement || el === doc?.body;
  }
  function unbind(s) {
    const t = s.target;
    if (!t) return;
    t.removeEventListener("scroll", s.scrolled);
    t.removeEventListener("scrollend", s.ended);
    t.removeEventListener("touchstart", s.touchStart);
    t.removeEventListener("touchend", s.touchEnd);
    t.removeEventListener("touchcancel", s.touchEnd);
    t.removeEventListener("wheel", s.wheeled);
    s.target = null;
  }
  function bind(s, target) {
    if (s.target === target) return;
    unbind(s);
    s.touching = false;
    s.userScrolling = false;
    cancel(s.userQuiet);
    s.userQuiet = null;
    if (!target?.addEventListener) return;
    target.addEventListener("scroll", s.scrolled, { passive: true });
    target.addEventListener("scrollend", s.ended, { passive: true });
    target.addEventListener("touchstart", s.touchStart, { passive: true });
    target.addEventListener("touchend", s.touchEnd, { passive: true });
    target.addEventListener("touchcancel", s.touchEnd, { passive: true });
    target.addEventListener("wheel", s.wheeled, { passive: true });
    s.target = target;
  }
  function rememberScroll(s) {
    const port = scrollPort(s.el);
    s.top = port.scrollTop;
    s.height = port.scrollHeight;
    s.port = port.clientHeight;
    s.end = s.top >= s.height - s.port - 1;
  }
  // A scroll the app makes (`scrollIntoView`, `scrollBy`, a `scrollTop` write) owns the
  // offset until it settles, as UIKit's `setContentOffset(_:animated:)` runs
  // on to its target: the follow moves nothing meanwhile, `scrollFollowEnd`
  // turning true included, and where the scroll rests decides whether the
  // end is followed (LLP 1070.000 §15). It settles at its `scrollend`, or
  // 300 ms after its last move (§2.6's quiet interval), which covers a
  // browser without `scrollend` and a scroll that moved nothing.
  const QUIET_MS = 300;
  function quiet(s) {
    cancel(s.owned.quiet);
    s.owned.quiet = schedule(() => release(s), QUIET_MS);
  }
  function release(s) {
    if (!s.owned) {
      return;
    }
    cancel(s.owned.quiet);
    s.owned = null;
    rememberScroll(s);
  }
  /** The followed scrollers an authored scroll of `el` (a scroller, or an element in them) moves, now owned by it. */
  function own(el, direct = false) {
    const owned = [];
    for (const s of [...followedScrolls.values()]) {
      if (!s.el.isConnected) {
        followScroll(s.el, false);
        continue;
      }
      const page = pageScroller(s.el);
      const port = page ? scrollPort(s.el) : s.el;
      const hit = s.el === el
        || (page && isDocPort(el, s.el))
        || (!direct && (s.el.contains(el) || (page && port?.contains?.(el))));
      if (hit) {
        s.owned ??= { quiet: null };
        quiet(s);
        owned.push(s);
      }
    }
    return owned;
  }
  function syncObservers(s, page) {
    const docs = page ? documentTargets(s.el) : [];
    const docsChanged = docs.length !== s.docs.length || docs.some((node, i) => node !== s.docs[i]);
    // Listing the rows costs as many as the scroller holds, so they are listed again only once its child list has
    // changed, where an observer reports that (each commit settles, a keystroke's included).
    s.listChanged ||= !s.list || s.list.takeRecords().length > 0;
    if (!s.listChanged && !docsChanged) {
      return;
    }
    let children = s.children;
    let childrenChanged = false;
    if (s.listChanged) {
      s.listChanged = false;
      children = [...s.el.children];
      childrenChanged = children.length !== s.children.length || children.some((el, i) => el !== s.children[i]);
    }
    if (childrenChanged || docsChanged) {
      s.observer.disconnect();
      s.observer.observe(s.el);
      for (const child of children) {
        s.observer.observe(child);
      }
      for (const node of docs) {
        if (!children.includes(node)) {
          s.observer.observe(node);
        }
      }
      s.children = children;
      s.docs = docs;
    }
  }
  function settleFollow(s) {
    if (!s.el.isConnected) {
      followScroll(s.el, false);
      return;
    }
    const page = pageScroller(s.el);
    if (page !== s.page) {
      s.page = page;
      bind(s, page ? docTarget() : s.el);
    }
    const port = scrollPort(s.el);
    // A reader above the end uses the browser's CSS scroll anchoring. Writing the remembered numeric offset here would
    // undo its adjustment when content above the visible message changes, and writing during an active user scroll or
    // rubber-band overscroll cancels native momentum
    const max = Math.max(0, port.scrollHeight - port.clientHeight);
    if (s.end && !s.owned && !s.touching && !s.userScrolling && port.scrollTop >= -0.5 && port.scrollTop <= max + 0.5) {
      if (Math.abs(port.scrollTop - max) > 0.5) {
        port.scrollTop = max;
      }
    }
    rememberScroll(s);
    syncObservers(s, page);
  }
  function followScroll(el, enabled) {
    const old = followedScrolls.get(el);
    if (old || !enabled) {
      if (old && !enabled) {
        old.observer.disconnect();
        old.list?.disconnect();
        unbind(old);
        if (old.owned) {
          cancel(old.owned.quiet);
        }
        cancel(old.userQuiet);
        followedScrolls.delete(el);
      }
      return;
    }
    const page = pageScroller(el);
    const s = {
      el,
      page,
      target: null,
      top: 0,
      height: 0,
      port: 0,
      end: true,
      owned: null,
      touching: false,
      userScrolling: false,
      userQuiet: null,
      children: [],
      docs: [],
      list: null,
      listChanged: true
    };
    // A DOM with no observer that reports (the differential driver's, a test's stand-in) lists the rows at each settle.
    if (globalThis.MutationObserver?.prototype.takeRecords) {
      s.list = new MutationObserver(() => {
        s.listChanged = true;
      });
      s.list.observe(el, { childList: true });
    }
    const markUserScroll = () => {
      s.userScrolling = true;
      cancel(s.userQuiet);
      s.userQuiet = schedule(() => {
        s.userScrolling = false;
        s.userQuiet = null;
      }, QUIET_MS);
    };
    // Where the port is, before a commit changes the content and on a
    // `scroll`. ResizeObserver settles a changed geometry before a queued scroll
    // notification is allowed to change whether the reader follows the end, except
    // when the reader clearly scrolled upward away from the end
    s.observed = () => {
      const port = scrollPort(s.el);
      if (port.scrollTop < s.top - 1 && port.scrollTop < port.scrollHeight - port.clientHeight - 1) {
        s.end = false;
        s.top = port.scrollTop;
        return;
      }
      if (port.scrollHeight === s.height && port.clientHeight === s.port) {
        rememberScroll(s);
      }
    };
    const ignoreDocEvent = (event) => s.page && (!pageScroller(s.el) || event && !isDocumentScroll(event));
    // Only a move renews an authored scroll's quiet interval: a commit that
    // moves nothing does not hold the follow off.
    s.scrolled = (event) => {
      if (ignoreDocEvent(event)) {
        return;
      }
      if (s.owned) {
        quiet(s);
      }
      s.observed();
    };
    s.ended = (event) => {
      if (ignoreDocEvent(event)) {
        return;
      }
      s.userScrolling = false;
      cancel(s.userQuiet);
      s.userQuiet = null;
      release(s);
    };
    s.touchStart = () => { if (!s.page || pageScroller(s.el)) s.touching = true; };
    s.touchEnd = () => { s.touching = false; };
    s.wheeled = () => { if (!s.page || pageScroller(s.el)) markUserScroll(); };
    s.observer = new ResizeObserver(() => {
      settleFollow(s);
      positionContexts();
    });
    s.docs = page ? documentTargets(el) : [];
    s.observer.observe(el);
    for (const node of s.docs) {
      s.observer.observe(node);
    }
    bind(s, page ? docTarget() : el);
    followedScrolls.set(el, s);
  }
  return {
    followedScrolls,
    followScroll,
    settleFollow,
    rememberScroll,
    own,
    release
  };
}
/** Whether `el` currently scrolls through the document (LLP 1048.003 D4): a `scroll document`, or the scroller of a
 * route the window shows alone (page-scroll.js). */
export const pageScroller = (el) =>
  !!el?.isConnected &&
  (el.getAttribute?.("data-scrolldocument") === "true" && !el.hasAttribute?.("data-exact-offpage") || !!el.hasAttribute?.(PAGE)) &&
  !!globalThis.document?.documentElement?.hasAttribute?.("data-scrolldocument");

/** The scrolling box holding `el`'s offsets and extents: the document's scroller when `pageScroller(el)`, else `el`. */
export const scrollPort = (el) =>
  pageScroller(el) ? (document.scrollingElement ?? document.documentElement) : el;

/** The six CSS-pixel scroll metrics (`ScrollEvent` and `scrollMetrics`), read from one port. */
export const scrollValues = (port) =>
  [port.scrollLeft, port.scrollTop, port.scrollWidth, port.scrollHeight, port.clientWidth, port.clientHeight];

/** Whether a window `scroll` or `scrollend` event came from the document itself. */
export const isDocumentScroll = (event) => {
  const doc = globalThis.document;
  const t = event?.target;
  return t === doc || t === globalThis || t === doc?.scrollingElement || t === doc?.documentElement;
};

const SCROLL_LOCK = true;
let scrollLocked = false;
let lockedScroll = null;
let lockWatchInstalled = false;
let lockedTouch = null;
let lockedScrollChain = null;
let lockedActive = [];
let clippedEls = new Set();

/** Whether `scroll document` is currently locked behind a modal or inert layer. */
export const isDocumentScrollLocked = () => SCROLL_LOCK && scrollLocked;

// The open modals: of the document's dialogs and alertdialogs, those open now. Each lock asks each of them, so one that
// opens or arrives with no attribute written (a popover shown, an open dialog moved in) is found as a query finds it.
// They are kept from an observer's records, since a query over the whole document costs more with every row it holds.
const MAY_BE_MODAL = 'dialog, [role="alertdialog"]';
let mayBeModal = null, mayBeModalIn = null, mayBeModalWatch = null;
const keepMayBeModal = (records) => {
  const matches = (el) => Element.prototype.matches.call(el, MAY_BE_MODAL);
  const within = (el) => Element.prototype.querySelectorAll.call(el, MAY_BE_MODAL);
  for (const record of records) {
    if (record.type === "attributes") {
      // A node taken out is still reported until the records are next delivered.
      if (matches(record.target) && mayBeModalIn.contains(record.target)) mayBeModal.add(record.target);
      else mayBeModal.delete(record.target);
      continue;
    }
    // Elements only, in any realm: one another window made and this document adopted fails this window's
    // `instanceof Element`, and a text replaced holds no dialog. What left is a removed element or one it still holds.
    for (const node of record.removedNodes) {
      if (nodeType(node) !== 1 || mayBeModalIn.contains(node)) continue;
      mayBeModal.delete(node);
      for (const inner of within(node)) mayBeModal.delete(inner);
    }
    for (const node of record.addedNodes) {
      if (nodeType(node) !== 1 || !mayBeModalIn.contains(node)) continue;
      if (matches(node)) mayBeModal.add(node);
      for (const inner of within(node)) mayBeModal.add(inner);
    }
  }
};
const openModals = () => {
  const doc = globalThis.document;
  if (typeof doc?.querySelectorAll !== "function") return [];
  const selector = withOpenPopovers("dialog:modal", '[role="alertdialog"]:popover-open');
  // A DOM whose observer does not report (the server renderer's, the differential driver's) is queried each time.
  if (!globalThis.MutationObserver?.prototype.takeRecords) return [...doc.querySelectorAll(selector)];
  if (mayBeModalIn !== doc) {
    mayBeModalWatch?.disconnect();
    mayBeModalIn = doc;
    mayBeModal = new Set(doc.querySelectorAll(MAY_BE_MODAL));
    mayBeModalWatch = new MutationObserver(keepMayBeModal);
    mayBeModalWatch.observe(doc, { subtree: true, childList: true, attributeFilter: ["role"] });
  }
  keepMayBeModal(mayBeModalWatch.takeRecords());
  const open = [...mayBeModal].filter((el) => Element.prototype.matches.call(el, selector));
  // In tree order, as a query answers: a lock takes the last opened of them, and of two opened together the later.
  return open.sort(inTreeOrder);
};

function canScrollAxis(offset, max, rev, delta) {
  const pos = rev ? -offset : offset;
  return (rev ? delta < 0 : delta > 0) ? pos > 0 : pos < max - 1;
}

function canScrollInDirection(node, oy, ox, revX, revY, dx, dy) {
  const canY = (oy === "auto" || oy === "scroll") && node.scrollHeight > node.clientHeight + 1;
  const canX = (ox === "auto" || ox === "scroll") && node.scrollWidth > node.clientWidth + 1;
  if (!canY && !canX) return false;
  if (dx === null || dy === null || (dx === 0 && dy === 0)) return true;
  if (Math.abs(dy) >= Math.abs(dx)) {
    return canY && canScrollAxis(node.scrollTop, node.scrollHeight - node.clientHeight, revY, dy);
  }
  return canX && canScrollAxis(node.scrollLeft, node.scrollWidth - node.clientWidth, revX, dx);
}

function resolveLockedScrollChain(target, modals) {
  let node = typeof Element === "function" && target instanceof Element ? target : target?.parentElement;
  if (!node) return [];
  if (modals.length) {
    const front = modals.sort((a, b) => (a.exactOpened ?? 0) - (b.exactOpened ?? 0)).at(-1);
    if (front && !front.contains(node)) return [];
  }
  if (inertAncestor(node) !== null) return [];
  if (node.closest?.('input[type="range"]')) return "range";
  const chain = [], docEl = document.documentElement, body = document.body;
  while (node && node !== body && node !== docEl) {
    if (!pageScroller(node)) {
      const style = getComputedStyle(node);
      const oy = style.overflowY, ox = style.overflowX;
      if (oy === "auto" || oy === "scroll" || ox === "auto" || ox === "scroll") {
        // Reversed flex axes and RTL start at 0 and scroll into negative offsets; RTL + row-reverse cancel out.
        const flex = !!style.display?.endsWith("flex");
        const revX = (style.direction === "rtl") !== (flex && style.flexDirection === "row-reverse");
        const revY = flex && style.flexDirection === "column-reverse";
        chain.push({ node, oy, ox, revX, revY });
      }
    }
    node = node.parentElement;
  }
  return chain;
}

function hasLiveInnerScroller(chain, dx, dy) {
  if (chain === "range") return true;
  for (const entry of chain) {
    if (canScrollInDirection(entry.node, entry.oy, entry.ox, entry.revX, entry.revY, dx, dy)) return true;
  }
  return false;
}

function onLockedTouchStart(event) {
  if (!scrollLocked) return;
  const t = event.touches?.length === 1 ? event.touches[0] : null;
  lockedTouch = t ? [t.clientX, t.clientY] : null;
  lockedScrollChain = resolveLockedScrollChain(event.target, openModals());
}

function clearLockedTouch() {
  lockedTouch = null;
  lockedScrollChain = null;
}

function onLockedTouchMove(event) {
  if (!scrollLocked || !event.cancelable || (event.touches?.length ?? 0) > 1) return;
  let dx = null, dy = null;
  const t = event.touches?.length === 1 ? event.touches[0] : null;
  if (t) {
    if (lockedTouch) {
      dx = t.clientX - lockedTouch[0];
      dy = t.clientY - lockedTouch[1];
    }
    lockedTouch = [t.clientX, t.clientY];
  }
  const chain = lockedScrollChain ?? resolveLockedScrollChain(event.target, openModals());
  if (!hasLiveInnerScroller(chain, dx, dy)) event.preventDefault();
}

function clearLockedClips() {
  for (const el of clippedEls) {
    el.removeAttribute?.("data-exact-scroll-clip");
    el.style?.removeProperty?.("--exact-scroll-clip-bottom");
  }
  clippedEls.clear();
}

// Clip covered document content below the layout viewport while locked so iPhone Safari
// does not draw it under its floating bottom toolbar (keeping scrollY and sticky boxes intact).
function syncLockedClips(active = lockedActive, modals = openModals()) {
  const doc = globalThis.document, docEl = doc?.documentElement;
  if (!docEl || !scrollLocked) {
    clearLockedClips();
    return;
  }
  const bottom = globalThis.innerHeight || docEl.clientHeight || 0;
  const next = new Set();
  if (bottom > 0) {
    for (const e of active) {
      if (!e?.isConnected) continue;
      const root = inertAncestor(e);
      const target = root && root !== docEl && root !== doc.body && root.id !== "exact-root"
        && !modals.some((m) => root.contains(m))
        ? root : e;
      if (typeof target.getBoundingClientRect !== "function") continue;
      const below = Math.max(0, Math.ceil(target.getBoundingClientRect().bottom - bottom));
      if (below > 0) {
        if (!target.hasAttribute?.("data-exact-scroll-clip")) target.setAttribute?.("data-exact-scroll-clip", "");
        const px = `${below}px`;
        if (target.style?.getPropertyValue?.("--exact-scroll-clip-bottom") !== px) {
          target.style?.setProperty?.("--exact-scroll-clip-bottom", px);
        }
        next.add(target);
      }
    }
  }
  for (const el of clippedEls) {
    if (!next.has(el)) {
      el.removeAttribute?.("data-exact-scroll-clip");
      el.style?.removeProperty?.("--exact-scroll-clip-bottom");
    }
  }
  clippedEls = next;
}

function onLockedResize() {
  if (scrollLocked) syncLockedClips();
}

function onLayerChange(event) {
  const target = event?.target;
  if (target?.localName === "dialog" || target?.hasAttribute?.("popover")) syncDocumentScrollLock();
}

/** Lock `scroll document` automatically while a modal dialog, alertdialog popover,
 * modal sheet, or `inert` subtree covers the live document scroller, preserving
 * scroll position and desktop scrollbar gutter without an extra prop. */
export function syncDocumentScrollLock(live, { restore = true } = {}) {
  if (!SCROLL_LOCK) return;
  const doc = globalThis.document, docEl = doc?.documentElement;
  if (!docEl || globalThis.__exactRender) return;
  const active = live ?? (docEl.hasAttribute("data-scrolldocument") && typeof doc.querySelectorAll === "function"
    ? [...doc.querySelectorAll(`[data-scrolldocument="true"]:not([data-exact-offpage]), [${PAGE}]`)]
    : []);
  if (active.length > 0 && !lockWatchInstalled && typeof doc.addEventListener === "function") {
    lockWatchInstalled = true;
    doc.addEventListener("toggle", onLayerChange, true);
    doc.addEventListener("close", onLayerChange, true);
  }
  const modals = active.length > 0 ? openModals() : [];
  const shouldLock = active.length > 0
    && (modals.some((m) => !active.some((e) => m.contains(e)))
      || active.every((e) => inertAncestor(e) !== null));
  if (shouldLock === scrollLocked) {
    if (shouldLock) {
      lockedActive = active;
      syncLockedClips(active, modals);
    }
    return;
  }
  const scrolls = typeof globalThis.scrollTo === "function" && typeof globalThis.scrollY === "number";
  if (shouldLock) {
    lockedScroll = scrolls ? [globalThis.scrollX || 0, globalThis.scrollY || 0] : null;
    const keepsGutter = typeof globalThis.getComputedStyle === "function"
      && globalThis.getComputedStyle(docEl).scrollbarGutter?.startsWith("stable");
    const gutter = !keepsGutter && typeof globalThis.innerWidth === "number" && typeof docEl.clientWidth === "number"
      ? Math.max(0, globalThis.innerWidth - docEl.clientWidth)
      : 0;
    docEl.setAttribute("data-exact-scroll-locked", "");
    if (gutter > 0) docEl.style?.setProperty?.("--exact-scroll-gutter", `${gutter}px`);
    else docEl.style?.removeProperty?.("--exact-scroll-gutter");
    scrollLocked = true;
    lockedActive = active;
    syncLockedClips(active, modals);
    doc.addEventListener?.("touchstart", onLockedTouchStart, { passive: true });
    doc.addEventListener?.("touchmove", onLockedTouchMove, { passive: false });
    doc.addEventListener?.("touchend", clearLockedTouch, { passive: true });
    doc.addEventListener?.("touchcancel", clearLockedTouch, { passive: true });
    globalThis.addEventListener?.("resize", onLockedResize);
    globalThis.visualViewport?.addEventListener?.("resize", onLockedResize);
  } else {
    const saved = lockedScroll;
    scrollLocked = false;
    lockedScroll = null;
    lockedTouch = null;
    lockedScrollChain = null;
    lockedActive = [];
    clearLockedClips();
    docEl.removeAttribute("data-exact-scroll-locked");
    docEl.style?.removeProperty?.("--exact-scroll-gutter");
    doc.removeEventListener?.("touchstart", onLockedTouchStart, { passive: true });
    doc.removeEventListener?.("touchmove", onLockedTouchMove, { passive: false });
    doc.removeEventListener?.("touchend", clearLockedTouch, { passive: true });
    doc.removeEventListener?.("touchcancel", clearLockedTouch, { passive: true });
    globalThis.removeEventListener?.("resize", onLockedResize);
    globalThis.visualViewport?.removeEventListener?.("resize", onLockedResize);
    if (restore && saved && active.length > 0 && scrolls
        && (Math.abs((globalThis.scrollX || 0) - saved[0]) > 0.5 || Math.abs((globalThis.scrollY || 0) - saved[1]) > 0.5)) {
      globalThis.scrollTo(saved[0], saved[1]);
    }
  }
}

export function scrollDrag(el, listen, began, ended) {
  const o = { passive: true };
  let down = 0, finger = null, dragging = false, from = null, dragPort = null, seen = [];
  // `touches` is every finger on the surface; one outside `el` is no part of its drag, and its lift is never heard here.
  const own = (e) => [...e.touches].filter((t) => el.contains(t.target));
  const follow = (e) => {
    if (!down) {
      const doc = globalThis.document?.scrollingElement ?? globalThis.document?.documentElement;
      from = new Map([[el, [el.scrollLeft, el.scrollTop]]]);
      if (doc && doc !== el) from.set(doc, [doc.scrollLeft, doc.scrollTop]);
      dragPort = null;
      finger = null;
    }
    const touches = own(e);
    down = touches.length;
    if (!touches.some((t) => t.identifier === finger)) {
      finger = touches[0]?.identifier ?? null;
      seen = [];
    }
  };
  const at = (e, t) => {
    seen.push([
      e.timeStamp,
      t.clientX,
      t.clientY
    ]);
    while (e.timeStamp - seen[0][0] > 200) {
      seen.shift();
    }
  };
  listen("touchstart", follow, o);
  listen("touchmove", (e) => {
    const t = [...e.touches].find((t) => t.identifier === finger);
    if (t) {
      at(e, t);
    }
  }, o);
  const scrolled = (port) => {
    if (down && !dragging) {
      dragging = true;
      dragPort = port ?? scrollPort(el);
      began();
    }
  };
  listen("scroll", () => {
    if (!pageScroller(el)) scrolled(el);
  }, o);
  const lift = (e) => {
    if (own(e).length) {
      return follow(e);
    }
    down = 0;
    const port = dragPort ?? scrollPort(el);
    const origin = from?.get(port) ?? [port.scrollLeft, port.scrollTop];
    from = null;
    dragPort = null;
    if (!dragging) {
      return;
    }
    dragging = false;
    const b = seen.at(-1), a = b && (seen.findLast((s) => b[0] - s[0] >= 100) ?? seen[0]), dt = b && e.timeStamp - b[0] < 100 ? b[0] - a[0] : 0, axis = (i, moved) => moved && dt > 0 ? (a[i] - b[i]) / dt : 0;
    seen = [];
    ended(axis(1, port.scrollLeft !== origin[0]), axis(2, port.scrollTop !== origin[1]));
  };
  listen("touchend", lift, o);
  listen("touchcancel", lift, o);
  return () => scrolled(scrollPort(el));
}
// A scroll drag (Charlie, 2026-11-10), the web's nearest to UIKit's `scrollViewWillBeginDragging` and `scrollViewWillEndDragging`: with a touch down on `el`, its offset moving begins one (`began()`, once); the last touch lifting ends it, `ended(vx, vy)`: the finger's velocity over the last 100 ms of its moves, as UIKit's is the pan's, in CSS px per ms, negated so it is positive as scrollLeft and scrollTop grow; 0 on an axis the drag did not scroll, or when the finger rested 100 ms before lifting. The finger's own touch events, one clock: `scroll` events come at frame times, which trail the touches by the page's input latency. A mouse, a wheel or a programmatic scroll is no drag, and the browser never says where a fling will rest. Passive: the browser's scrolling is untouched.

// Computed scroll-padding can still contain percentages, including inside CSS math functions.
const paddingCache = new Map();
let paddingProbe = null;
let paddingWatching = false;
export function scrollPadding(value, basis) {
  if (value === 'auto') return 0;
  if (value.endsWith('%')) return parseFloat(value) * basis / 100;
  if (!value.includes('(')) return parseFloat(value) || 0;
  const key = `${basis}|${value}`;
  if (paddingCache.has(key)) return paddingCache.get(key);
  if (!paddingWatching) {
    paddingWatching = true;
    const clear = () => paddingCache.clear();
    globalThis.addEventListener?.('resize', clear, { passive: true });
    globalThis.visualViewport?.addEventListener?.('resize', clear, { passive: true });
  }
  if (!paddingProbe || !paddingProbe.box.isConnected) {
    const box = document.createElement('div'), measure = document.createElement('div');
    box.style.cssText = 'all:initial;position:fixed;visibility:hidden;contain:strict;height:0;pointer-events:none';
    measure.style.cssText = 'all:initial;display:block';
    box.append(measure);
    document.documentElement.append(box);
    paddingProbe = { box, measure };
  }
  paddingProbe.box.style.width = `${basis}px`;
  paddingProbe.measure.style.width = value;
  const length = Math.max(0, parseFloat(getComputedStyle(paddingProbe.measure).width) || 0);
  if (paddingCache.size > 128) paddingCache.clear();
  paddingCache.set(key, length);
  return length;
}
