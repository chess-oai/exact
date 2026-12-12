// The agent's input helpers (LLP 1012): a guest frame's outline, taps and typing, a target's reveal, the boxes and
// scroll ranges `layout` reports, and the glides `clock settle` waits for. Loaded only where the agent drives the
// page (glue.js `agentInputReady`, the JS target's agent.js); the input glue keeps what a person's input needs.
import { backButton } from "./input-glue.js";
import { withOpenPopovers } from "./navigation.js";
// A same-origin guest joins `tree` as a compact, bounded outline. Access to
// a sandboxed or cross-origin document is simply absent (@ref LLP 1020 D4).
export function guestOutline(frame) {
  let doc;
  try { doc = frame.contentDocument; } catch { return null; }
  if (!doc) return null;
  const outline = [];
  const visit = (el, depth) => {
    if (depth > 4 || outline.length >= 32) return;
    const id = el.id || undefined;
    const testId = el.getAttribute("data-testid") ?? el.getAttribute("testId") ?? undefined;
    const text = [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE)
      .map((n) => n.textContent.trim())
      .filter(Boolean)
      .join(" ")
      .replace(/\s+/g, " ")
      .slice(0, 160) || undefined;
    if (id || testId || text) {
      outline.push({ guest: true, depth, tag: el.localName, ...(id ? { id } : {}), ...(testId ? { testId } : {}), ...(text ? { text } : {}) });
    }
    for (const child of el.children) visit(child, depth + 1);
  };
  for (const child of doc.body?.children ?? []) visit(child, 0);
  return outline;
}
function guestDocument(frame) {
  try {
    const document = frame.contentDocument;
    return document ? { document } : { error: "guest is cross-origin" };
  } catch {
    return { error: "guest is cross-origin" };
  }
}
export function guestTap(frame, request) {
  const access = guestDocument(frame);
  if (access.error) return { guest: true, error: access.error };
  const { document } = access;
  const guest = document.defaultView;
  let target;
  try { target = request.selector ? document.querySelector(request.selector) : null; }
  catch { return { guest: true, malformed: true, error: "guest tap has an invalid selector" }; }
  const box = target?.getBoundingClientRect();
  let x = request.x ?? (box ? box.left + box.width / 2 : guest.innerWidth / 2);
  let y = request.y ?? (box ? box.top + box.height / 2 : guest.innerHeight / 2);
  if (request.at && !request.selector && request.x == null && request.y == null) {
    // The driver measures from the displayed border box. elementFromPoint
    // takes CSS pixels from the guest viewport, inside the padding and border.
    for (let el = frame; el; el = el.parentElement ?? el.getRootNode().host) {
      const style = getComputedStyle(el);
      const m = new DOMMatrixReadOnly(style.transform === "none" ? undefined : style.transform);
      if (!m.is2D || m.b || m.c || m.a <= 0 || m.d <= 0 || style.rotate !== "none" ||
          style.perspective !== "none" || style.offsetPath !== "none" || style.scale.split(" ").some(n => parseFloat(n) <= 0))
        return { guest: true, error: "guest tap cannot map the frame's transform" };
    }
    const rect = frame.getBoundingClientRect(), style = getComputedStyle(frame);
    const px = name => parseFloat(style[name]);
    const left = px("borderLeftWidth") + px("paddingLeft"), top = px("borderTopWidth") + px("paddingTop");
    const borderBox = style.boxSizing === "border-box";
    const width = px("width") + (borderBox ? 0 : left + px("borderRightWidth") + px("paddingRight"));
    const height = px("height") + (borderBox ? 0 : top + px("borderBottomWidth") + px("paddingBottom"));
    x = request.at[0] * width / rect.width - left;
    y = request.at[1] * height / rect.height - top;
    if (!Number.isFinite(x) || !Number.isFinite(y) || x < 0 || y < 0 || x >= guest.innerWidth || y >= guest.innerHeight)
      return { guest: true, error: "guest tap point is outside the frame's viewport" };
    target = document.elementFromPoint(x, y);
  } else {
    target ||= document.elementFromPoint(x, y) || document.body;
  }
  if (!target) return { guest: true, error: "guest tap found no target" };
  // Script input is intentionally untrusted (@ref LLP 1020 D4;
  // exact1 20260806-webview-frame-guest-click-delivery).
  target.dispatchEvent(new guest.PointerEvent("pointerdown", { bubbles: true, composed: true, clientX: x, clientY: y, button: 0, buttons: 1 }));
  target.dispatchEvent(new guest.PointerEvent("pointerup", { bubbles: true, composed: true, clientX: x, clientY: y, button: 0, buttons: 0 }));
  target.dispatchEvent(new guest.MouseEvent("click", { bubbles: true, composed: true, clientX: x, clientY: y, button: 0 }));
  return { tapped: request.id, guest: true, delivery: "synthetic", inputPath: "dispatchEvent" };
}
export function guestType(frame, request) {
  const access = guestDocument(frame);
  if (access.error) return { guest: true, error: access.error };
  const { document } = access;
  const guest = document.defaultView;
  const active = document.activeElement;
  const editable = active?.matches?.("input,textarea,[contenteditable]") ? active : null;
  let target;
  try { target = request.selector ? document.querySelector(request.selector) : null; }
  catch { return { guest: true, malformed: true, error: "guest type has an invalid selector" }; }
  target ||= editable || document.querySelector("input,textarea,[contenteditable]");
  if (!target) return { guest: true, error: "guest type found no target" };
  // These are the Apple guest script's event shapes, including focus and
  // isTrusted:false (@ref LLP 1020 D4).
  target.focus();
  if (request.key != null) {
    const key = String(request.key);
    target.dispatchEvent(new guest.KeyboardEvent("keydown", { key, bubbles: true, composed: true }));
    target.dispatchEvent(new guest.KeyboardEvent("keyup", { key, bubbles: true, composed: true }));
    return { typed: request.id, guest: true, key, value: guestValue(target) };
  }
  const text = String(request.text ?? "");
  if ("value" in target) target.value = text; else target.textContent = text;
  target.dispatchEvent(new guest.InputEvent("input", { data: text, inputType: "insertText", bubbles: true, composed: true }));
  target.dispatchEvent(new guest.Event("change", { bubbles: true, composed: true }));
  return { typed: request.id, guest: true, value: guestValue(target) };
}
// What a guest field holds, as the reply shows it: a password's is a fixed mark, whatever its length.
const guestValue = (target) => "value" in target ? (target.type === "password" && target.value ? "•••" : target.value) : target.textContent;

// The agent's `reveal` (ledger F7, shop F11): before a tap or a type, a
// target whose middle is out of view is scrolled to the middle of its
// nearest scroll containers, then of the page (across, only as far as it
// takes) — Playwright's actionability scroll, the web's own `scrollIntoView`. A scroll event reaches the app as a
// person's scroll would. `scrolled` is where the middle moved from and to;
// a middle already in view moves nothing.
// Both agents supply their modal-aware inert check; standalone callers default to DOM ancestry.
export function reveal(el, id, inert = el => el.closest("[inert]")) {
  if (!el?.isConnected) return { error: `no view ${id}` };
  // The shadow button does not carry the route control's inert ancestry.
  if (inert(el)) return { revealed: id, scrolled: false };
  el = backButton(el) ?? el;
  const middle = () => { const b = viewBox(el); return [b.left + b.width / 2, b.top + b.height / 2]; };
  const [x, y] = middle();
  let seen = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
  for (let a = el.parentElement; seen && a && a.id !== "exact-root"; a = a.parentElement) {
    const cs = getComputedStyle(a), b = a.getBoundingClientRect();
    if ((cs.overflowX !== "visible" || cs.overflowY !== "visible") && !(x >= b.left && x < b.right && y >= b.top && y < b.bottom)) seen = false;
  }
  if (["hidden", "collapse"].includes(getComputedStyle(el).visibility)) return { revealed: id, scrolled: false }; // A hidden stand-in must not scroll the page.
  if (!seen) {
    (folded(el) ? el.parentElement : el).scrollIntoView({ block: "center", inline: "nearest", behavior: "instant" });
    return { revealed: id, scrolled: true, from: [x, y], to: clear(el, middle) ?? middle() };
  }
  const to = clear(el, middle);
  return to ? { revealed: id, scrolled: true, from: [x, y], to } : { revealed: id, scrolled: false };
}

// A target whose middle a sticky or fixed box covers (the design tool's edit dock), as the tap's own hit-test finds it:
// its scroller (or the page) scrolled so the middle lands in the band of its port the box leaves, as a person scrolls a
// row out from under a docked bar. Only a box in the target's own scroller, or the page's fixed one, and never one in
// the top layer (a popover, a modal), which no scroll takes away: the tap still refuses there. The middle it moved to,
// or null when nothing covered it or nothing could move.
function clear(el, middle) {
  const [x, y] = middle(), root = el.getRootNode() ?? document, hit = root.elementFromPoint(x, y);
  if (!hit || el === hit || el.contains(hit)) return null;
  // (Anything of the top layer over it, a popover or a modal, is no scroll's to clear, whatever holds it.)
  const above = a => a.closest(withOpenPopovers("dialog[open], :modal"));
  if (above(hit)) return null;
  const pinned = a => { const p = getComputedStyle(a).position; return p === "sticky" || p === "fixed"; };
  // The sticky or fixed box a hit at a point is in, or null.
  const coverAt = (h) => { let c = h; while (c && c.id !== "exact-root" && !pinned(c)) c = c.parentElement; return !c || c.id === "exact-root" || c.contains(el) || above(c) ? null : c; };
  const cover = coverAt(hit);
  if (!cover) return null;
  // A sticky box's scroll container, as CSS finds it (the nearest ancestor whose overflow isn't visible on either axis),
  // which must hold the target; for a fixed one, the target's nearest scroller with travel down, else the page.
  const sticky = a => { for (let s = a.parentElement; s && s !== document.body; s = s.parentElement) { const cs = getComputedStyle(s); if (/(auto|scroll|hidden)/.test(cs.overflowX + cs.overflowY)) return s; } return document.scrollingElement; };
  const travel = a => { for (let s = a.parentElement; s && s !== document.body; s = s.parentElement) if (/(auto|scroll)/.test(getComputedStyle(s).overflowY) && s.scrollHeight > s.clientHeight) return s; return document.scrollingElement; };
  const fixed = getComputedStyle(cover).position === "fixed", port = fixed ? travel(el) : sticky(cover);
  if (port !== document.scrollingElement && !port.contains(el)) return null;
  // Vertical only: a scroller with no travel down (a horizontal one, its sticky column) is no band's to clear.
  if (port.scrollHeight <= port.clientHeight) return null;
  const page = port === document.scrollingElement, box = page ? { top: 0, bottom: innerHeight, height: innerHeight } : port.getBoundingClientRect();
  // What of the port the viewport shows, less each cover: the band above one whose middle is in the lower half, below
  // one in the upper. Its middle hit-tested again: a second box there (a header across from a dock) narrows it too.
  let [top, bottom] = [Math.max(box.top, 0), Math.min(box.bottom, innerHeight)];
  const mid = (top + bottom) / 2;
  for (let c = cover, n = 0; c && n < 4 && bottom > top; n++) {
    const r = c.getBoundingClientRect();
    if ((r.top + r.bottom) / 2 > mid) bottom = Math.min(bottom, r.top); else top = Math.max(top, r.bottom);
    const next = bottom > top ? root.elementFromPoint(x, (top + bottom) / 2) : null;
    // (Only a box of the same port, or a fixed one: a sticky of another scroller doesn't stay where this one moves.)
    c = next && !(next === el || el.contains(next)) ? coverAt(next) : null;
    if (c && getComputedStyle(c).position !== "fixed" && sticky(c) !== port) c = null;
  }
  if (bottom <= top) return null;
  // (A scaled port scrolls by its own pixels: the viewport's distance over its scale.)
  const scale = page || !port.clientHeight ? 1 : box.height / port.offsetHeight || 1;
  const before = port.scrollTop;
  port.scrollBy({ top: (y - (top + bottom) / 2) / scale, behavior: "instant" });
  return port.scrollTop === before ? null : middle();
}

// A text folded into its box's content (LLP 1007.001): `display: contents`, or an inline box under a box that restricts
// touch. A paragraph's inline runs are not `data-exact-text`; only the paragraph is.
const folded = el => { const d = getComputedStyle(el).display; return d === "contents" || d === "inline" && el.hasAttribute("data-exact-text"); };

/** Connected painted clones and owning flowed paragraph for a detached inline run, or null if stale. */
export function flowRun(el) {
  if (!el || el.isConnected !== false || typeof document?.querySelectorAll !== "function") return null;
  let top = el;
  while (top.parentElement) top = top.parentElement;
  const clones = [];
  for (const node of document.querySelectorAll("[data-flow-fragment] *")) {
    if (node.exactFlowOriginal === el) clones.push(node);
  }
  if (clones.length) {
    const owner = clones[0].closest("[data-flow-fragment]")?.parentElement ?? null;
    if (owner?.isConnected) return { owner, top, clones };
  }
  for (const para of document.querySelectorAll("[data-exact-text]")) {
    if (!para.isConnected || !para.querySelector(":scope > [data-flow-fragment]")) continue;
    const originals = para.exactFlowOriginals ?? para.$flow?.kids;
    if (originals?.includes(top)) return { owner: para, top, clones };
  }
  return null;
}

// 2D linear projection from `el`'s local border-box space to viewport pixels, including ancestor CSS transforms and zoom.
function linearTransform(el) {
  const L = new DOMMatrix();
  for (let n = el; n; n = n.parentElement) {
    const cs = getComputedStyle(n);
    if (cs.display === "contents") continue;
    const M = new DOMMatrix();
    if (cs.rotate && cs.rotate !== "none") {
      const t = cs.rotate.trim().split(/\s+/);
      M.multiplySelf(new DOMMatrix(t.length === 1 ? `rotate(${t[0]})` : t.length === 2 ? `rotate${t[0].toUpperCase()}(${t[1]})` : `rotate3d(${t[0]},${t[1]},${t[2]},${t[3]})`));
    }
    if (cs.scale && cs.scale !== "none") {
      const [sx, sy = sx, sz = 1] = cs.scale.trim().split(/\s+/).map(s => (s.endsWith("%") ? parseFloat(s) / 100 : Number(s)));
      M.scaleSelf(sx, sy, sz);
    }
    if (cs.transform && cs.transform !== "none") M.multiplySelf(new DOMMatrix(cs.transform));
    M.e = M.f = 0;
    L.preMultiplySelf(M);
  }
  const z = el.currentCSSZoom ?? 1;
  if (z !== 1) L.scaleSelf(z, z);
  return L;
}

const normalLhCache = new Map();
// Resolve `line-height: normal` in local CSS pixels for `cs`'s font, including font lineGap that Range glyph boxes omit.
function normalLineHeight(cs, fallback) {
  const host = document.documentElement;
  if (!host || typeof document.createElement !== "function") return fallback;
  const props = ["fontFamily", "fontSize", "fontWeight", "fontStyle", "fontStretch", "fontVariant", "fontOpticalSizing", "fontVariationSettings"];
  const key = `${props.map(p => cs[p] ?? "").join("\0")}\0${document.fonts?.size ?? 0}\0${document.fonts?.status ?? ""}`;
  if (normalLhCache.has(key)) return normalLhCache.get(key);
  const probe = document.createElement("div");
  probe.style.cssText = "all:initial;position:fixed;visibility:hidden;pointer-events:none;line-height:normal;height:1lh";
  for (const prop of props) if (cs[prop]) probe.style[prop] = cs[prop];
  host.appendChild(probe);
  try {
    let h = parseFloat(getComputedStyle(probe).height);
    if (!(Number.isFinite(h) && h > 0)) {
      probe.style.height = "auto";
      probe.textContent = "\u200b";
      h = probe.getBoundingClientRect().height / (host.currentCSSZoom || 1);
    }
    if (h > 0) {
      if (normalLhCache.size >= 64) normalLhCache.clear();
      normalLhCache.set(key, h);
      return h;
    }
    return fallback;
  } finally {
    probe.remove();
  }
}

// A view's box as the agent reports it. A folded text has no block box of its own: its box is the anonymous block its
// text is, as a style-less block child's was — its line boxes along the main axis, and its box's content box across
// when the box stretches its items (a block, or a flex or grid box that stretches). A Back control its route's bar
// stands for (index.html) is where that bar's Back is, so a tap that names it presses that Back, as a person does.
export function viewBox(el) {
  if (el.isConnected === false) {
    const flow = flowRun(el);
    if (!flow?.clones.length) return new DOMRect(0, 0, 0, 0);
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const clone of flow.clones) {
      for (const rect of clone.getClientRects()) {
        if (!rect.width && !rect.height) continue;
        if (rect.left < left) left = rect.left;
        if (rect.top < top) top = rect.top;
        if (rect.right > right) right = rect.right;
        if (rect.bottom > bottom) bottom = rect.bottom;
      }
    }
    return left < Infinity ? new DOMRect(left, top, right - left, bottom - top) : new DOMRect(0, 0, 0, 0);
  }
  const back = backButton(el, false);
  if (back) return back.getBoundingClientRect();
  if (!folded(el)) return el.getBoundingClientRect();
  const range = document.createRange();
  range.selectNodeContents(el);
  const t = range.getBoundingClientRect();
  let p = el.parentElement;
  while (p && getComputedStyle(p).display === "contents") p = p.parentElement;
  if (!p) return t;
  const cs = getComputedStyle(p), b = p.getBoundingClientRect(), n = s => parseFloat(cs[s]) || 0;
  if (!b.width && !b.height && !t.width && !t.height) return new DOMRect(0, 0, 0, 0);
  const flex = /flex|grid/.test(cs.display), row = flex && cs.display.includes("flex") && !cs.flexDirection.startsWith("column");
  const stretch = !flex || /normal|stretch/.test(cs.alignItems);
  if (typeof DOMMatrix !== "function" || typeof p.offsetWidth !== "number" || typeof p.clientWidth !== "number") {
    const left = b.left + n("borderLeftWidth") + n("paddingLeft"), right = b.right - n("borderRightWidth") - n("paddingRight");
    const top = b.top + n("borderTopWidth") + n("paddingTop"), bottom = b.bottom - n("borderBottomWidth") - n("paddingBottom");
    if (row) return stretch ? new DOMRect(t.x, top, t.width, Math.max(0, bottom - top)) : t;
    return stretch ? new DOMRect(left, t.y, Math.max(0, right - left), t.height) : t;
  }
  const L = linearTransform(p), det = L.a * L.d - L.b * L.c;
  if (!Number.isFinite(det) || Math.abs(det) < 1e-9) return t;
  const pw = p.offsetWidth, ph = p.offsetHeight;
  const cx0 = b.left + b.width / 2, cy0 = b.top + b.height / 2;
  const toLocal = (vx, vy) => {
    const dx = vx - cx0, dy = vy - cy0;
    return [(L.d * dx - L.c * dy) / det + pw / 2, (-L.b * dx + L.a * dy) / det + ph / 2];
  };
  const toView = (lx, ly) => {
    const dx = lx - pw / 2, dy = ly - ph / 2;
    return [L.a * dx + L.c * dy + cx0, L.b * dx + L.d * dy + cy0];
  };
  // Measure one collapsed caret in local coordinates to recover the glyph height under any rotation or skew.
  let gh = 0;
  const cd = Math.hypot(L.c, L.d);
  if (cd > 1e-9 && typeof document.createTreeWalker === "function") {
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let tn; (tn = walker.nextNode()); ) {
      if (!tn.nodeValue) continue;
      const at = Math.max(0, tn.nodeValue.search(/\S/));
      const cr = document.createRange();
      cr.setStart(tn, at); cr.setEnd(tn, at);
      const cb = cr.getBoundingClientRect();
      if (cb.width || cb.height) { gh = Math.hypot(cb.width, cb.height) / cd; break; }
    }
  }
  const elCs = getComputedStyle(el);
  const lhNum = parseFloat(elCs.lineHeight);
  const lh = Number.isFinite(lhNum) ? lhNum : normalLineHeight(elCs, gh);
  const topLead = Math.floor((lh - gh) / 2), botLead = lh - gh - topLead;
  const cleft = (p.clientLeft ?? 0) + n("paddingLeft"), cright = Math.max(cleft, (p.clientLeft ?? 0) + p.clientWidth - n("paddingRight"));
  const ctop = (p.clientTop ?? 0) + n("paddingTop"), cbottom = Math.max(ctop, (p.clientTop ?? 0) + p.clientHeight - n("paddingBottom"));
  const sx = p.scrollLeft || 0, sy = p.scrollTop || 0;
  let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
  const ab2 = L.a * L.a + L.b * L.b, aa = Math.abs(L.a), bb = Math.abs(L.b), cc = Math.abs(L.c), dd = Math.abs(L.d);
  for (const r of [...range.getClientRects()].filter(q => q.width || q.height)) {
    const [lx, ly] = toLocal(r.left + r.width / 2, r.top + r.height / 2);
    const gw = ab2 > 1e-18 ? Math.max(0, ((r.width - cc * gh) * aa + (r.height - dd * gh) * bb) / ab2) : 0;
    minX = Math.min(minX, lx - gw / 2);
    maxX = Math.max(maxX, lx + gw / 2);
    minY = Math.min(minY, ly - gh / 2 - topLead);
    maxY = Math.max(maxY, ly + gh / 2 + botLead);
  }
  if (!Number.isFinite(minX)) { minX = maxX = cleft - sx; minY = maxY = ctop - sy; }
  let x0 = minX, x1 = maxX, y0 = minY, y1 = maxY;
  if (row) { if (stretch) { y0 = ctop - sy; y1 = cbottom - sy; } }
  else { if (stretch) { x0 = cleft - sx; x1 = cright - sx; } }
  const pts = [toView(x0, y0), toView(x1, y0), toView(x0, y1), toView(x1, y1)];
  const vx0 = Math.min(...pts.map(q => q[0])), vx1 = Math.max(...pts.map(q => q[0]));
  const vy0 = Math.min(...pts.map(q => q[1])), vy1 = Math.max(...pts.map(q => q[1]));
  return new DOMRect(vx0, vy0, vx1 - vx0, vy1 - vy0);
}

// An empty inline block's bottom margin edge is its CSS baseline. Put it in
// the first text run's line box so mixed font sizes and line heights are included.
export function textBaseline(el) {
  const text = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  for (let node; (node = text.nextNode());) {
    const range = document.createRange();
    range.selectNodeContents(node);
    if (![...range.getClientRects()].some(r => r.width && r.height)) continue;
    const parent = node.parentElement;
    if (!parent || /flex|grid/.test(getComputedStyle(parent).display)) return undefined;
    const marker = document.createElement('span');
    marker.style.cssText = 'all: initial !important; display: inline-block !important; width: 0 !important; height: 0 !important; overflow: hidden !important; vertical-align: baseline !important';
    parent.insertBefore(marker, node);
    try { return Math.round(marker.getBoundingClientRect().bottom * 100) / 100; }
    finally { marker.remove(); }
  }
}

// How far a scroller's offset travels on each axis from one end to the other (LLP 1012 `rx`/`ry`), whether or not the
// person can scroll it that way: `overflow: hidden` keeps a programmatic range.
export function scrollRange(el) {
  const r2 = (x) => Math.round(x * 100) / 100;
  return { rx: r2(Math.max(0, el.scrollWidth - el.clientWidth)), ry: r2(Math.max(0, el.scrollHeight - el.clientHeight)) };
}

// The agent reports attached views in viewport coordinates, including folded text.
export function layoutBoxes(views, gpu) {
  const r2 = (x) => Math.round(x * 100) / 100;
  const nodes = [];
  for (const [id, el] of [...views].sort((a, b) => a[0] - b[0])) {
    if (!el.isConnected && !flowRun(el)) continue;
    const r = gpu?.placementHidden(el) ? new DOMRect() : viewBox(el);
    const n = { id, x: r2(r.x), y: r2(r.y), w: r2(r.width), h: r2(r.height) };
    if (el instanceof HTMLIFrameElement) {
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      n.hit = hit === el;
    }
    if (el.dataset.scroll === "true") { n.sx = r2(el.scrollLeft); n.sy = r2(el.scrollTop); Object.assign(n, scrollRange(el)); }
    nodes.push(n);
  }
  return nodes;
}
// The agent's select-all before it types, as a person's ⌘A. HTML's "set the selection range" queues `select` only
// when the selection changes (and Firefox fires none at a disabled control); the promise is that event's, so the
// driver's next input cannot overtake it and leave its handler reading the selection after the input. Its 2 s bound
// only stops a hang where no `select` comes (a control disabled before it is dispatched).
export function selectAll(el) {
  // Email and number fields keep a selection that `select()` sets and their getters do not show (HTML: `select()`
  // applies to them, `selectionStart` does not); Chrome's document selection shows a focused field's. Elsewhere
  // (Firefox's document selection does not) the two reads agree and nothing is awaited.
  const at = () => {
    try { if (el.selectionStart != null) return `${el.selectionStart},${el.selectionEnd},${el.selectionDirection}`; } catch {}
    if (document.activeElement !== el) return null;
    const s = getSelection();
    return `${s.type}:${s.direction}:${s}`;
  }, was = at();
  let heard, timer;
  const event = new Promise(resolve => {
    heard = () => { clearTimeout(timer); el.removeEventListener("select", heard); resolve(); };
    el.addEventListener("select", heard);
  });
  el.select?.();
  const now = at();
  if (el.matches(":disabled") || (was !== null && now === was)) {
    el.removeEventListener("select", heard);
    return null;
  }
  timer = setTimeout(heard, 2000);
  // An email or number field not focused before or after says nothing either way: a changed selection's `select`
  // is dispatched by the next frame (Chromium queues it for one), so it is awaited for two.
  if (was === null || now === null) requestAnimationFrame(() => requestAnimationFrame(heard));
  return event;
}
// Refusal before setting a control or delivering text via CDP: disabled, inert, or read-only fields.
// HTML's `readonly` applies to a textarea, text-like and date/time inputs, and Exact's Markdown editor;
// a checkbox, range, color or select ignores it.
export function typeRefusal(el, request, inertAncestor) {
  if (!el) return null;
  const id = request.id;
  if (el.disabled || el.hasAttribute?.("disabled") || inertAncestor(el)) {
    return { handled: true, error: `view ${id} is disabled or inert` };
  }
  const readonlyField =
    (el.readOnly && (el instanceof HTMLTextAreaElement || /^(text|search|url|tel|email|password|date|month|week|time|datetime-local|number)$/.test(el.type)))
    || (el.exactMarkup && el.hasAttribute?.("readonly"));
  if (request.key == null && readonlyField) return { handled: true, error: `view ${id} is readonly` };
  return null;
}
// LLP 1069.001 D9: `type <id> <value>` sets a control's value as the platform would on a choice or a release: HTML's
// `input`, then `change`. A select takes one of its enabled options by value, else by its one label (Playwright's
// `selectOption`, the diaries' kanban F17 and shop F10); a checkbox takes `true` or `false` and is clicked when that
// differs, as a person would. The page's `inertAncestor` and `settleValue` (navigation.js) are passed in.
export function typeControl(el, request, inertAncestor, settleValue) {
  let text = String(request.text ?? "");
  const id = request.id;
  const refused = typeRefusal(el, request, inertAncestor);
  if (refused) return refused;
  if (el.type === "checkbox") {
    if (text !== "true" && text !== "false") return { handled: true, error: `checkbox ${id} takes true or false, not ${JSON.stringify(text)}` };
    if (el.checked !== (text === "true")) el.click();
    return { typed: id, checked: el.checked, delivery: "recognized", handled: true };
  }
  // A radio is checked by choosing it, and unchecked only by checking another (x2apps survey #2).
  if (el.type === "radio") {
    if (text !== "true") return { handled: true, error: text === "false" ? `radio ${id} is unchecked by checking another of its group` : `radio ${id} takes true, not ${JSON.stringify(text)}` };
    if (!el.checked) el.click();
    return { typed: id, checked: el.checked, delivery: "recognized", handled: true };
  }
  if (el instanceof HTMLSelectElement) {
    const enabled = [...el.options].filter((o) => !o.disabled), labelled = enabled.filter((o) => o.label.trim() === text.trim());
    if (!enabled.some((o) => o.value === text) && labelled.length === 1) text = labelled[0].value;
    else if (!enabled.some((o) => o.value === text))
      return { handled: true, error: `select ${id} has no enabled option ${JSON.stringify(text)}${labelled.length > 1 ? " (that label is on more than one option: choose by value)" : ""} (options: ${enabled.map((o) => `${JSON.stringify(o.value)} ${JSON.stringify(o.label)}`).join(", ")})` };
  }
  if (el.type === "range" && !(text.trim() !== "" && Number.isFinite(Number(text)))) return { handled: true, error: `${JSON.stringify(text)} is not a number` };
  const previous = el.value;
  el.value = text;
  if (el instanceof HTMLInputElement) {
    // HTML sanitizes valid dates, colors and text too. Only a lost typed
    // value (or a color replaced by the default) is a refusal.
    const refused = /^(date|time|datetime-local|month|week|number)$/.test(el.type)
      ? text !== "" && el.value === ""
      : el.type === "color" ? el.value.toLowerCase() !== text.toLowerCase()
      : !/^(range|text|search|tel|email|url|password)$/.test(el.type) && el.value !== text;
    if (refused) {
      const sanitized = el.value;
      el.value = previous;
      settleValue(el);
      return { handled: true, error: `${JSON.stringify(text)} is not a value an input type=${el.type} takes; it sanitized to ${JSON.stringify(sanitized)}` };
    }
  }
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
  return { typed: id, value: el.value, delivery: "recognized", handled: true };
}
// A scroller moving on its own after an input (a fling's glide, a smooth scroll, a page that scrolls it every frame):
// its `scroll` events go on. `clock settle` waits until two whole frames pass with none, 4 s at most, as a native
// host waits for a scroll view a finger left moving (agent.mjs reason `scroll`). Two frames: a scroll written in a
// frame's callbacks has its event at the next frame's rendering step. (Not `scrollend`: a page's instant step each
// frame ends each time.) Watched from the agent's first operation on: never in an app's own run.
let scrolls = 0, glides = false;
export function watchGlides() {
  if (glides) return;
  glides = true;
  addEventListener('scroll', () => { scrolls += 1; }, { capture: true, passive: true });
}
/** The `scroll` events seen so far: a settle round compares it before and after its work. */
export const scrollsSeen = () => scrolls;
/** Waits until two frames pass with no `scroll` event: whether they did before scrolling outlasted `budget.ms`, which
 * the wait spends (one budget for a whole `clock settle`, so only time spent waiting on scrolls counts against its
 * 4 s; a round that comes after it is spent still answers true when nothing scrolls). A frame that doesn't come
 * (a throttled page) answers false. */
export async function glidesSettled(budget) {
  const started = performance.now(), deadline = started + budget.ms;
  // (a frame gets at least 250 ms, past the budget too: a page drawing frames, however slowly, shows two quiet ones)
  const frame = () => new Promise(r => {
    const timer = setTimeout(() => r(false), Math.max(250, deadline - performance.now()));
    requestAnimationFrame(() => { clearTimeout(timer); r(true); });
  });
  try {
    for (;;) {
      const before = scrolls;
      if (!(await frame()) || !(await frame())) return false;
      if (scrolls === before) return true;
      if (performance.now() >= deadline) return false;
    }
  } finally {
    budget.ms = Math.max(0, budget.ms - (performance.now() - started));
  }
}
export const agentInput = { backButton, guestOutline, guestTap, guestType, reveal, flowRun, viewBox, textBaseline, layoutBoxes, scrollRange, selectAll, typeControl, typeRefusal, watchGlides, glidesSettled, scrollsSeen };
if (globalThis.exact) Object.assign(globalThis.exact, { agentInput });
