// Placement by `portal` on the JS target (LLP 1013.002 D2, D6), imported only by a plan that says it. The element
// stays its declaration's: built there, owned by its scope, ended with it. A comment beside it marks the declaration
// (its anchor), and after each flush (`settled`, rt.js) the same element moves to the element its `portal` names, as
// the runner's `instance/portal.rs` decides: the first with that id in declaration order within the app root, a plain
// box that is neither the mover nor inside it, on no cycle and not inside hidden content. One that has nowhere to go
// waits in a connected, hidden, inert holder. A move is `moveBefore()` where the browser has it, which keeps every
// browser-owned state, else `insertBefore` within the same task, which HTML's media removal check lets a playing video
// survive (https://html.spec.whatwg.org/multipage/media.html#playing-the-media-resource) but which an iframe reloads
// through and focus leaves.
//
// A page rendered ahead is served placed, as document_portal.rs writes the render host's (D7): the anchor is a
// placeholder that names the mover's instance key (mount.js `instanceKey`), and the element, marked with that key,
// stands where it is shown, or in the holder, which follows the root. Adopting the page, its declaration claims the
// element by the key wherever it stands (`claim`); a served element no declaration claims, or one that stands where
// placement would not put it, builds the page afresh (`claimed`).
import { onEnd, untracked, say, Hooks } from './rt.js';
import { rt as Link } from './rt-link.js';
import { usePortals, adopting, instanceKey } from './mount.js';
import { Mismatch, at, passed, servedMovers, adoptNext } from './tree.js';
import { syncVirtualRow, virtualRowFor } from './navigation.js';

const Movers = new Set();
let Holder = null;
// One journal line a mover at a time, so a value typed into `portal` keeps nothing per keystroke.
const note = (m, line) => {
  if (m.said !== line) (m.said = line), say(line);
};
// D3, as portal.rs decides it. The emitter marks a plan's boxes and `foreignObject`s (`data-exact-view`).
const view = e => e?.nodeType === 1 && e.hasAttribute('data-exact-view');
const PLAIN = new Set(['div', 'main', 'section', 'article', 'aside', 'nav', 'footer']);
const PARTS = new Set(['table', 'thead', 'tbody', 'tfoot', 'tr', 'th', 'td', 'caption', 'dl', 'dt', 'dd', 'ul', 'ol', 'li']);
// A route's header projects its children into the bar, a tablist its tabs.
const slots = p =>
  (p.localName === 'header' && !!p.parentElement?.hasAttribute('navigationKey')) || p.getAttribute('role') === 'tablist';
// A list's section is a group of its cells (portal.rs `cells`), in the list's item or row wrapper or right in the list.
const group = p => {
  if (p.localName !== 'section') return false;
  let list = up(p);
  if (list?.nodeType === 1 && (list.hasAttribute('data-exact-list-item') || list.hasAttribute('data-listitemkey'))) list = list.parentNode;
  return list?.nodeType === 1 && list.hasAttribute('data-exact-list');
};
/** Its children are ordinary layout children: a box, not a list, a list's section, a part's container or a slot holder. */
const layout = p => view(p) && !PARTS.has(p.localName) && !p.hasAttribute('data-exact-list') && !slots(p) && !group(p);
const inButton = e => chain(up(e), root()).some(n => n.localName === 'button');
const receives = e =>
  view(e) &&
  PLAIN.has(e.localName) &&
  !e.getAttribute('role') &&
  !e.hasAttribute('popover') &&
  !e.hasAttribute('navigationKey') &&
  !inButton(e) &&
  (up(e)?.id === 'exact-root' || layout(up(e)));
const PROJECTED = new Set(['dialog', 'alertdialog', 'tab', 'tabpanel', 'tablist']);
const movable = m =>
  layout(m.anchor.parentNode) &&
  !PARTS.has(m.e.localName) &&
  !PROJECTED.has(m.e.getAttribute('role')) &&
  !m.e.hasAttribute('popover') &&
  !m.e.hasAttribute('navigationKey');

// A walk may start at any element of the page (a focus event's `relatedTarget`), where a `<form>`'s controls shadow its
// `parentNode` and any expando by name, so `up` reads the DOM's own getter and takes a mover only from `Movers`.
let parentNode;
/** The declaration parent: a mover's is its anchor's. */
const up = n => {
  const m = n.$portal;
  const target = m && Movers.has(m) ? m.anchor : n;
  if (parentNode === undefined) {
    parentNode = typeof Node === 'function' ? (Object.getOwnPropertyDescriptor(Node.prototype, 'parentNode')?.get ?? null) : null;
  }
  return parentNode ? parentNode.call(target) : target.parentNode;
};
const root = () => document.getElementById('exact-root');
function chain(n, top) {
  const c = [];
  for (; n && n !== top; n = up(n)) c.push(n);
  return c.reverse();
}
/** Whether `a` comes before `b` in declaration preorder: below their nearest common declaration ancestor, the two
 * children's places, a mover's at its anchor. */
function before(a, b, top) {
  const ca = chain(a, top), cb = chain(b, top);
  let k = 0;
  while (k < ca.length && k < cb.length && ca[k] === cb[k]) k++;
  if (k === ca.length) return k < cb.length;
  if (k === cb.length) return false;
  const x = ca[k].$portal?.anchor ?? ca[k], y = cb[k].$portal?.anchor ?? cb[k];
  // DOCUMENT_POSITION_FOLLOWING, by value: a render has no `Node`.
  return !!(x.compareDocumentPosition(y) & 4);
}
const inside = (n, of, top) => chain(n, top).includes(of);

function holder() {
  if (Holder?.isConnected) return Holder;
  Holder = document.createElement('div');
  Holder.dataset.exactPortals = '';
  // Not `hidden`, which lets a browser pause its media: unpainted and out of reach.
  Holder.setAttribute('inert', '');
  Holder.style.setProperty('display', 'none');
  // Outside the root, as a page rendered ahead serves it (dom.js `heldHTML`), where no shown tree, head, mode or query
  // of the root reaches.
  document.body.append(Holder);
  return Holder;
}
// The focus a move took (a fallback move, or one into the holder), given back once placement settles (D5).
let Refocus = null;
// Virtualized row wrappers and moved nodes whose placement changed before `place` settles.
let MovedRows = null,
  MovedNodes = null;
function noteRow(parent) {
  const wrapper = parent?.nodeType === 1 ? virtualRowFor(parent) : null;
  if (wrapper) (MovedRows ??= new Set()).add(wrapper);
}
function flushRows() {
  const rows = MovedRows, nodes = MovedNodes;
  MovedRows = MovedNodes = null;
  if (rows) for (const wrapper of rows) syncVirtualRow(wrapper);
  if (nodes && Hooks.virtualListsIn) for (const n of nodes) Hooks.virtualListsIn(n)?.();
}
/** Move `n` before `ref` under `parent`, keeping its state where the browser can. */
function move(parent, n, ref) {
  if (n.contains(document.activeElement)) Refocus = document.activeElement;
  noteRow(n.parentNode);
  noteRow(parent);
  if (Hooks.virtualListsIn) (MovedNodes ??= new Set()).add(n);
  if (parent.moveBefore && n.isConnected && parent.isConnected && parent.ownerDocument === n.ownerDocument)
    try {
      return parent.moveBefore(n, ref);
    } catch {}
  parent.insertBefore(n, ref);
}

// While a page is adopted, its movers by instance key: each served element, its placeholder, whether a declaration took
// it (`claim`) and whether that declaration then adopted it, its tag and namespace checked (`portal`).
let Served = null;
const PLACEHOLDER = /^portal(?: (.*))?$/;

/** Before adoption walks any site (mount.js): the page's served movers and placeholders by key, in the root and in the
 * holder after it, which becomes this page's where it stands, since moving it would reload a parked iframe. A second
 * holder, one shown or not inert, anything in it but a served mover, and a key served twice or at only one end are each
 * a mismatch. Answers whether the page serves any. */
function index(top) {
  const holders = servedHolders();
  if (holders.length > 1) throw new Mismatch('adoption: more than one `portal` holder is served');
  Holder = holders[0] ?? null;
  if (Holder && !(Holder.hasAttribute('inert') && Holder.style.display === 'none'))
    throw new Mismatch('adoption: the served `portal` holder is shown or not inert');
  for (const n of Holder?.childNodes ?? [])
    if (n.nodeType !== 1 || !n.hasAttribute('data-exact-portal')) throw new Mismatch('adoption: the served holder holds what is no `portal` element');
  const within = [top, ...(Holder ? [Holder] : [])], elements = new Map(), places = new Map();
  for (const e of within.flatMap(at => [...at.querySelectorAll('[data-exact-portal]')])) {
    const key = e.getAttribute('data-exact-portal');
    if (elements.has(key)) throw new Mismatch(`adoption: two served elements are the \`portal\` ${key}`);
    elements.set(key, e);
  }
  for (const at of within) {
    const comments = document.createTreeWalker(at, NodeFilter.SHOW_COMMENT);
    for (let n; (n = comments.nextNode()); ) {
      const placeholder = PLACEHOLDER.exec(n.data);
      if (!placeholder) continue;
      const key = placeholder[1];
      if (key === undefined || !elements.has(key) || places.has(key))
        throw new Mismatch(`adoption: the served placeholder <!--${n.data}--> names no served element of its own`);
      places.set(key, n);
    }
  }
  if (places.size !== elements.size) throw new Mismatch('adoption: a served `portal` element has no placeholder');
  Served = new Map();
  for (const [key, e] of elements) {
    e.$served = true;
    Served.set(key, { e, at: places.get(key), taken: false, claimed: false });
  }
  servedMovers(Served.size > 0);
  return Served.size > 0;
}

/** While a page is adopted, the declaration of the mover at plan site `site` under `p` takes its served element by its
 * key: the placeholder at `p`'s cursor, in a list's item wrapper for a list's child (tree.js `adopt`), becomes its
 * anchor, and the next `h` adopts the element where it stands, checking its tag and namespace. */
export function claim(p, site) {
  if (!adopting()) return p;
  const key = instanceKey(site), s = key === null ? undefined : Served?.get(key);
  let n = at(p);
  while (n && passed(n)) n = n.nextSibling;
  const shell = n?.nodeType === 1 && n.hasAttribute('data-exact-list-item') ? n : null;
  if (shell) n = shell.firstChild;
  if (!s || s.taken || n !== s.at) {
    const found = n?.nodeType === 8 ? `<!--${n.data}-->` : n ? `<${n.localName}>` : 'nothing';
    throw new Mismatch(`adoption: expected the placeholder of the \`portal\` ${key}, found ${found}`);
  }
  s.taken = true;
  p.$n = (shell ?? n).nextSibling;
  s.e.removeAttribute('data-exact-portal');
  s.e.removeAttribute('data-exact-portal-press');
  s.e.$claim = s;
  adoptNext(s.e);
  return p;
}

/** The adoption's build is done (mount.js): each served mover was claimed and stands where placement puts it, or the
 * page is built afresh. A page with one that placement would move is no projection of its plan, and a press the reader
 * made on that element need not be its declaration's: two served elements with their keys exchanged, or a renderer
 * that placed one otherwise. */
function claimed() {
  for (const [key, s] of Served ?? []) if (!s.claimed) throw new Mismatch(`adoption: no declaration claimed the served \`portal\` ${key}`);
  Served = null;
  servedMovers(false);
  // A mover built afresh in the adoption (a row the page did not serve) is not checked: the first placement pass puts
  // it among the served ones without moving them.
  const { list, edge, into } = placement(root());
  const misplaced = () => new Mismatch('adoption: a served `portal` element stands where its placement does not put it');
  for (const m of list) if (m.e.$served && edge.get(m) === undefined && m.e.previousSibling !== m.anchor) throw misplaced();
  for (const [p, es] of into) {
    const parent = p === HELD ? Holder : p, served = es.filter(e => e.$served);
    for (let i = 0; i < served.length; i++)
      if (!parent || served[i].parentNode !== parent || served[i].nextSibling !== (served[i + 1] ?? null)) throw misplaced();
  }
}

// The `portal` holders among the body's children: a page rendered ahead serves one after its root, a damaged page more.
const servedHolders = () => [...document.body.children].filter(e => e.hasAttribute('data-exact-portals'));
/** The boot does not adopt the served document (mount.js), whose root it empties: each holder in the body goes too, with
 * what was served in it, before a fresh build makes its own. */
function abandon() {
  Served = null;
  servedMovers(false);
  adoptNext(null);
  for (const e of servedHolders()) e.remove();
  Holder = null;
}

/** Element `e`, just built at its declaration (plan site `site`), is shown where `value()` names. */
export function portal(e, value, site) {
  let anchor;
  if (adopting()) {
    const s = e.$claim;
    if (!s) throw new Mismatch('adoption: a `portal` element was adopted without its claim');
    e.$claim = undefined;
    s.claimed = true;
    anchor = s.at;
  } else {
    // A render serves the key at both ends, for the reader's page to claim.
    const key = globalThis.__exactRender ? instanceKey(site) : null;
    anchor = document.createComment(key === null ? 'portal' : `portal ${key}`);
    if (key !== null) e.setAttribute('data-exact-portal', key);
    e.parentNode.insertBefore(anchor, e);
  }
  const m = { e, anchor, value };
  e.$portal = anchor.$portal = m;
  Movers.add(m);
  // Its declaration ended: the element goes from wherever it is shown, after any other mover shown inside it is
  // rescued. One shown at its declaration leaves with the region around it (an exit animation included). It is a mover
  // until it has gone, so the focus its removal takes leaves through its declaration.
  onEnd(() => {
    const shown = m.e;
    if (shown.previousSibling !== anchor) {
      const from = shown.parentNode?.nodeType === 1 ? virtualRowFor(shown.parentNode) : null;
      rescue(shown);
      shown.remove();
      if (from) syncVirtualRow(from);
    }
    Movers.delete(m);
  });
}

/** A Markdown field's editor took the place of `from`, or gave it back (pieces.js `mde`): the new element is the one
 * moved, and its events go through the declaration. Called after its own listeners are added. */
function replace(from, to) {
  const m = from.$portal;
  if (!m || m.e !== from || !Movers.has(m)) return;
  delete from.$portal;
  m.e = to;
  to.$portal = m;
  if (m.heard) redirect(m);
}

// D1: an event in a moved element bubbles through its declaration. Where a handler waits on either path, the event
// stops at the element and a copy goes on from its declaration parent; the browser's default action is the original's.
// A pointer's down walks `path` instead (pointer.js), and a focus event `focus`.
const BUBBLING = ['click', 'dblclick', 'contextmenu', 'keydown', 'keyup', 'beforeinput', 'input', 'change', 'wheel', 'copy',
  'cut', 'paste'];
/** An event's path from its target through declarations. */
function path(ev) {
  const out = [];
  for (let n = ev.target; n; n = up(n)) out.push(n);
  return out;
}
const heard = (n, top) => {
  for (; n && n !== top; n = up(n)) if (n.nodeType === 1 && n.hasAttribute('data-exact-on')) return true;
  return false;
};
// Listened for after the element's own handlers (the first placement pass), so one that stops the event ends it here.
// An element an editor replaced keeps its listeners, which then pass its events by.
function redirect(m) {
  m.heard = true;
  const e = m.e;
  for (const type of BUBBLING)
    e.addEventListener(type, ev => {
      const from = m.anchor.parentNode, top = root();
      if (m.e !== e || ev.cancelBubble || ev.$stopped || !from || e.parentNode === from) return;
      let shown = false;
      for (let n = e.parentNode; n && n !== top; n = n.parentNode)
        if (n.nodeType === 1 && n.hasAttribute('data-exact-on')) shown = true;
      if (!shown && !heard(from, top)) return;
      ev.stopPropagation();
      const copy = new ev.constructor(ev.type, ev);
      if (ev.defaultPrevented) copy.preventDefault();
      if (!from.dispatchEvent(copy)) ev.preventDefault();
    });
  // A box that shows it hears none of its focus, and each declaration ancestor hears it in turn (`focus`).
  for (const type of ['focusin', 'focusout']) e.addEventListener(type, ev => m.e === e && focus(ev, type));
}

// Focus events are not copied, since a copy would tell the page's own focus listeners that focus moved to the
// declaration parent. The handlers on the declaration path from the target (each `$focus`, events.js `onFocusWithin`)
// are read as the event is first heard, before one can change the tree, and each runs once, in that order. One runs
// where the dispatch reaches it if that is its turn, so a listener on the way that stops the event (an exit's,
// presence-glue.js) stops it there; one the dispatch has passed or never reaches runs at the next listener after.
function focus(ev, type) {
  const top = root();
  if (!ev.$focusPath) {
    const heard = [];
    for (let n = ev.target; n && n !== top; n = up(n)) if (n.$focus?.[type]) heard.push(n);
    ev.$focusPath = { heard, dispatch: ev.composedPath(), next: 0 };
  }
  const path = ev.$focusPath, at = path.dispatch.indexOf(ev.currentTarget);
  while (path.next < path.heard.length && !ev.$stopped) {
    const n = path.heard[path.next];
    if (path.dispatch.indexOf(n) > at) return;
    path.next++;
    ev.$focusAt = n;
    try {
      n.$focus[type](ev);
    } finally {
      ev.$focusAt = null;
    }
  }
}

/** Whether a press in mover `m` is heard on its declaration path (D1), which its shown ancestors need not share. */
function pressed(m) {
  const top = root();
  for (let n = m.anchor.parentNode; n && n !== top; n = up(n)) if (n.nodeType === 1 && n.matches('[data-exact-on~="press"]')) return true;
  return false;
}
/** The element the capture script queued a press at `hit` for before the runtime ran (capture.js): the nearest of `hit`
 * and its shown ancestors that takes a press or is a mover. */
function captured(hit) {
  for (let n = hit; n?.nodeType === 1; n = n.parentNode) if (n.matches('[data-exact-on~="press"]') || n.$portal?.e === n) return n;
  return null;
}
/** Where a press the capture script queued on `e` replays (page-checkpoint.js): on a mover that takes no press itself,
 * at its declaration, where a live click on it goes on (`redirect`), and not on the mover, whose default action (a
 * checkbox's toggle) the reader's click has done; else on `e`. */
function replaysAt(e) {
  const m = e.$portal;
  return m?.e === e && !e.matches('[data-exact-on~="press"]') ? m.anchor.parentNode : e;
}

/** Before `n` leaves the document, each live mover shown inside it waits in the holder, so the removal does not take
 * it along (mount.js `leave`, `each`). */
function rescue(n) {
  for (const m of Movers) if (n.contains(m.e)) move(holder(), m.e, null);
}

/** A row a keyed reorder moves: node by node where it shows a mover, which a detached fragment would disconnect. */
function moveRange(parent, start, end, ref) {
  const nodes = [];
  for (let n = start; n; n = n.nextSibling) {
    nodes.push(n);
    if (n === end) break;
  }
  if (![...Movers].some(m => nodes.some(n => n.contains(m.e)))) {
    const f = document.createDocumentFragment();
    f.append(...nodes);
    return parent.insertBefore(f, ref);
  }
  for (const n of nodes) move(parent, n, ref);
}

const WHY = {
  missing: 'no element in its app root has that id',
  inside: 'that element is this one or inside it',
  refuses: 'that element cannot receive content (a plain box with no role, navigationKey or popover, not inside a button or a slot of its parent, can)',
  cycle: 'the placements make a cycle',
  unreachable: 'that element is itself hidden',
};

/** The placement pass, after each flush. */
function place() {
  const top = root();
  if (Movers.size && top) placeAll(top);
  flushRows();
  // A holder emptied goes: a page served with nothing hidden has none (document_portal.rs `holder`).
  if (Holder && !Holder.firstChild) {
    Holder.remove();
    Holder = null;
  }
  // A render marks a mover whose declaration takes presses, so the capture script queues a press on it before the
  // runtime starts, and none on another mover, whose press is its declaration's (capture.js); document_portal.rs marks
  // the same.
  if (globalThis.__exactRender) for (const m of Movers) if (pressed(m)) m.e.setAttribute('data-exact-portal-press', '');
  // D5: the focus a move took returns once, to an element still shown.
  const f = Refocus;
  Refocus = null;
  if (f?.isConnected && top?.contains(f) && document.activeElement !== f) f.focus({ preventScroll: true });
}
// Where placement puts a mover that has nowhere to go: the holder, made once one goes there (`placeAll`).
const HELD = Symbol('held');
/** D2 over the document as it stands, changing nothing: each live mover's edge (its destination, or why it has none),
 * where it goes (its anchor's parent, a destination or `HELD`), each destination's arrivals in declaration order, and
 * the lines to journal. */
function placement(top) {
  const list = [...Movers].filter(m => m.anchor.parentNode);
  list.sort((a, b) => (a === b ? 0 : before(a.anchor, b.anchor, top) ? -1 : 1));
  const notes = [], first = new Map();
  const dest = (m, id) => {
    if (first.has(id)) return first.get(id);
    const all = [...document.querySelectorAll(`#${CSS.escape(id)}`)].filter(
      // A render's elements have no `closest`, and none exits.
      e => (top.contains(e) || Holder?.contains(e)) && !e.closest?.('[data-exiting]'),
    );
    all.sort((a, b) => (a === b ? 0 : before(a, b, top) ? -1 : 1));
    if (all.length > 1) notes.push([m, `id "${id}" names more than one element; \`portal\` takes the first in declaration order`]);
    first.set(id, all[0] ?? null);
    return all[0] ?? null;
  };
  // D2.2: each mover's edge, or why it is hidden.
  const edge = new Map(), values = new Map();
  for (const m of list) {
    const v = untracked(m.value);
    values.set(m, typeof v === 'string' ? v : '');
    if (!values.get(m)) continue;
    if (!movable(m)) {
      notes.push([m, `portal: ignored: this element is a slot of its parent, a route, a dialog or a popover (LLP 1013.002 D3)`]);
      continue;
    }
    const d = dest(m, values.get(m));
    edge.set(m, !d ? 'missing' : inside(d, m.e, top) ? 'inside' : !receives(d) ? 'refuses' : d);
  }
  // The shown parent under the edges kept so far; null in hidden content.
  const shownParent = n => {
    const m = n.$portal;
    if (m && edge.has(m)) {
      const to = edge.get(m);
      return typeof to === 'string' ? null : to;
    }
    if (m) return m.anchor.parentNode;
    return n.parentNode === Holder ? null : n.parentNode;
  };
  // Where the walk up from `n` ends: the root, null in hidden content, or the mover it meets again (a cycle), with the
  // movers whose edges it crossed.
  const climb = (n, from) => {
    const seen = new Set(), crossed = [];
    for (let at = n; at; at = shownParent(at)) {
      if (at === top || at === from) return { end: at, crossed };
      if (seen.has(at)) return { end: at, crossed };
      seen.add(at);
      if (at.$portal && typeof edge.get(at.$portal) === 'object') crossed.push(at.$portal);
    }
    return { end: null, crossed };
  };
  // Drop every edge on a cycle, then each into hidden content, until none changes.
  for (;;) {
    const dropped = new Map();
    for (const [m, to] of edge) {
      if (typeof to === 'string') continue;
      const { end, crossed } = climb(to, m.e);
      if (end === m.e) for (const p of [m, ...crossed]) dropped.set(p, 'cycle');
    }
    if (!dropped.size)
      for (const [m, to] of edge) if (typeof to !== 'string' && climb(to).end !== top) dropped.set(m, 'unreachable');
    if (!dropped.size) break;
    for (const [m, why] of dropped) edge.set(m, why);
  }
  // Where each goes: home after its anchor, after its destination's own children in declaration order, or the holder.
  const to = new Map(), into = new Map();
  for (const m of list) {
    const e = edge.get(m);
    if (typeof e === 'string') notes.push([m, `portal="${values.get(m)}" hides it: ${WHY[e]} (LLP 1013.002 D2)`]);
    const p = e === undefined ? m.anchor.parentNode : typeof e === 'string' ? HELD : e;
    to.set(m, p);
    if (e !== undefined) {
      if (!into.has(p)) into.set(p, []);
      into.get(p).push(m.e);
    }
  }
  return { list, edge, to, into, notes };
}
function placeAll(top) {
  const { list, edge, to, into, notes } = placement(top);
  for (const [m, line] of notes) note(m, line);
  for (const m of list) if (!m.heard) redirect(m);
  const held = into.has(HELD) ? holder() : null,
    at = p => (p === HELD ? held : p);
  // A mover whose destination is shown inside it lets go of the mover between them first (the final placement has no
  // cycle, so that one leaves); otherwise each moves straight to its place.
  for (const m of list) {
    const p = at(to.get(m));
    while (m.e !== p && m.e.contains(p)) {
      let x = p;
      for (let n = p; n !== m.e; n = n.parentNode) if (n.$portal) x = n;
      if (!x.$portal) break;
      move(holder(), x, null);
    }
  }
  for (const m of list)
    if (edge.get(m) === undefined && m.e.previousSibling !== m.anchor) move(m.anchor.parentNode, m.e, m.anchor.nextSibling);
  for (const [p, es] of into) {
    const parent = at(p);
    let ref = null;
    for (let i = es.length - 1; i >= 0; i--) {
      if (es[i].parentNode !== parent || es[i].nextSibling !== ref) move(parent, es[i], ref);
      ref = es[i];
    }
  }
}

usePortals({ place, rescue, moveRange, path, captured, replaysAt, index, claimed, abandon, up, focus, replace });
Link.portalMovers = () => Movers;
