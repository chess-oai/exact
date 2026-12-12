// @ref LLP 1038 D7 — the router's mirror on session history: the entries this page wrote (`written`), each stamped with
// the visit it shows, where that visit stood (`placeOf`) and the browser's key for it; and each Back or Forward the
// browser makes, delivered with its entry's stamp so that a `go` there returns to that visit (LLP 1038 §3, a traversal's
// `go`) and settled by that delivery's own result.
import { root, log, last, navigate, hostGo, canonicalOf, backControl, pressBack, navigation, historyURL, sheetBack, shownSheet, underlayOf, NAV_ROOTS } from "./routes.js";
import { launchLocation } from "./environment.js";
import { firstDisplay, landed, misplaced, placeOf, replaces, restamped } from "./history-replace.js";

let memory = false, written = [], gone = new Set(), cursor = 0, first = null, echo = null, draining = false, popping = false, deliveries = 0, syncingTarget = false;
/** True while `syncTarget` is running a same-document `location.replace` to update CSS `:target`. */
export const isSyncingTarget = () => syncingTarget;
function decodeFragment(fragment) {
  const bytes = [], utf8 = new TextEncoder();
  for (let i = 0; i < fragment.length; i++) {
    if (fragment[i] === "%" && /^[0-9a-f]{2}$/i.test(fragment.slice(i + 1, i + 3))) { bytes.push(parseInt(fragment.slice(i + 1, i + 3), 16)); i += 2; }
    else bytes.push(...utf8.encode(fragment[i]));
  }
  try { return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(new Uint8Array(bytes)); } catch { return null; }
}
function indicatedElement(fragment) {
  if (!fragment || typeof document?.getElementById !== "function") return null;
  const direct = document.getElementById(fragment);
  if (direct) return direct;
  const decoded = decodeFragment(fragment);
  return decoded && decoded !== fragment ? document.getElementById(decoded) : null;
}
/** Sync the browser's CSS `:target` pseudo-class with the current history entry's fragment (LLP 1153 D5).
 * `history.pushState`/`replaceState` leave `:target` unchanged per HTML §7.4.6.1, so a same-document
 * `location.replace` updates `:target` without reloading or adding an entry, while preserving scroll positions
 * (which `fragment.js` owns), active form-field focus, and `history.state`. */
export function syncTarget(entry = written[cursor], url = entry ? historyURL(entry.url) : typeof location === "object" ? location.href : "") {
  if (memory || !url || typeof location !== "object" || typeof document !== "object" || typeof location.replace !== "function" || typeof document.querySelector !== "function") return;
  const hashAt = url.indexOf("#"), hasFragment = hashAt >= 0 && hashAt < url.length - 1;
  const rawFragment = hasFragment ? url.slice(hashAt + 1) : "";
  const currentTarget = document.querySelector(":target");
  if (!hasFragment && !currentTarget) return;
  const targetEl = hasFragment ? indicatedElement(rawFragment) : null;
  if (hasFragment && targetEl && currentTarget === targetEl) return;
  if (hasFragment && !targetEl && !currentTarget) return;
  // Require identical non-fragment URL so `location.replace` is guaranteed same-document even with `<base href>`.
  const base = hashAt < 0 ? url : url.slice(0, hashAt);
  const here = location.href, hereBase = here.includes("#") ? here.slice(0, here.indexOf("#")) : here;
  if (base !== hereBase) return;
  const saved = [], docEl = document.scrollingElement;
  if (docEl) saved.push([docEl, docEl.scrollTop, docEl.scrollLeft]);
  if (root?.querySelectorAll) {
    for (const el of [root, ...root.querySelectorAll("*")]) {
      if (el !== docEl && (el.scrollTop || el.scrollLeft || el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth)) {
        saved.push([el, el.scrollTop, el.scrollLeft]);
      }
    }
  }
  const active = document.activeElement;
  const keepFocus = active?.matches?.("input, textarea, select, [contenteditable]") ? active : null;
  syncingTarget = true;
  try {
    location.replace(hasFragment ? url : `${base}#`);
    if (entry && (!hasFragment || history.state?.exact !== entry.exact || history.state?.id !== entry.id)) {
      try { history.replaceState(entry, "", url); } catch {}
    }
  } catch {
    // Opaque or restricted frame: leave history untouched.
  } finally {
    syncingTarget = false;
    for (const [el, top, left] of saved) {
      if (Math.abs(el.scrollTop - top) > 0.5 || Math.abs(el.scrollLeft - left) > 0.5) {
        el.scrollTo({ top, left, behavior: "instant" });
      }
    }
    if (keepFocus?.isConnected && document.activeElement !== keepFocus) {
      keepFocus.focus({ preventScroll: true });
    }
  }
}
/** The Back or Forward being delivered (`popped`), until it is judged. */
export let pop = null;
export const queue = [], waiters = new Set();
// The visit each stamped id stands for since a traversal made it again (LLP 1038 §3)
let rebound = new Map();
const now = (id) => { while (rebound.has(id)) id = rebound.get(id); return id; };
const fullCanonical = (url) => { const i = url.indexOf("#"); return i < 0 || i === url.length - 1 ? canonicalOf(i < 0 ? url : url.slice(0, i)) : canonicalOf(url.slice(0, i)) + url.slice(i); };
const matchesReconstructed = (entry, key, state, url) =>
  !!entry?.reconstructed && !!key && entry.key === key && typeof entry.tab === "string" && state?.tab === entry.tab && entry.url === fullCanonical(url);
// `under`: the locations of the visits beneath, which a Forward makes again with the visit when the router dropped them
const stamp = (index, op) => {
  const place = placeOf(op), under = place.beneath?.split(",").map((id) => op.visits.find(([v]) => String(v) === id)?.[1] ?? null);
  return { exact: index, id: op.top, url: op.url, ...place, ...under && { under } };
};

/** A delivery of the Back or Forward to the entry `stamp` names (LLP 1038 D7): the visit shown, and the visit the entry
 * holds, its tab and location, and the visits beneath it, each id as it stands now. A target that holds the delivery
 * sets `held`; `ran` is the history's to call once it has run. */
export function delivery(stamp, url = stamp?.url ?? "") {
  const record = { delivery: ++deliveries, from: last?.top, visit: stamp ? now(stamp.id) : null, tab: stamp?.tab ?? "", url, beneath: stamp?.beneath?.split(",").map((id, i) => [now(Number(id)), stamp.under?.[i] ?? null]) ?? [] };
  record.ran = () => {
    record.done = true;
    if (pop?.record === record && pop.held) {
      pop.held = false;
      judge();
      drain();
      settled();
    }
  };
  return record;
}
/** The delivery `id`'s input ran: the runtime's word for one it held (wasm/commit.js, rt.js `act`). */
export const ran = (id) => { if (pop?.record.delivery === id) pop.record.ran(); };

/** The entry shown: the one a Back or Forward goes to while it is delivered, with its live visit id. */
export const entryShown = () => {
  const e = pop?.entry ?? written[cursor];
  if (!e) return e;
  const id = pop ? resolved(e.id, pop, pop.op) : now(e.id);
  return id === e.id ? e : { ...e, id };
};
/** The entry beneath the shown one, when this page wrote both and they hold visit `id` and the visit beneath it, `below`. */
export const entryBeneath = (id, below) => cursor > first && now(written[cursor]?.id) === id && now(written[cursor - 1]?.id) === below ? written[cursor - 1] : null;
/** The newest entry before `cursor` holding visit `id`, or null when none does. */
export function entryFor(id) {
  for (let k = cursor - 1; k >= first; k--) if (written[k] && now(written[k].id) === id) return written[k];
  return null;
}
/** What `id` stands for under `rebound` plus any provisional rebinding in `op`'s receipt for `p.record.delivery`. */
function resolved(id, p, op) {
  let v = now(id);
  const receipt = op?.traversed?.delivery === p.record.delivery ? op.traversed : null;
  for (const [stamped, fresh] of receipt?.rebound ?? []) if (stamped === v) v = fresh;
  return v;
}
/** Whether `op` (the delivery's own router change, or null for no change) lands on `p`'s destination entry. */
function accepts(p, op) {
  const visit = p.owned ? resolved(p.entry.id, p, op) : null;
  if (op) return op.url === p.target && (visit === null || op.top === visit);
  return (!p.owned || visit === last?.top || !last?.visits?.some(([id]) => id === visit)) && last?.url === p.target;
}
/** Whether a traversal is settling: a `popstate` task still runs or a browser echo is awaited. */
export const settling = () => popping || echo !== null;
/** Whether the Back or Forward under way lands on its entry as a page that already ran (not a redirect or a new page
 * placed in the entry while covered). */
export const returning = () => !!pop && !pop.entry?.unshown && (!pop.op || accepts(pop, pop.op));
/** Whether the history goes on from `op`: an in-document reboot whose router carried the visit shown. */
export const carries = (op) => written[cursor]?.id === op.top;

// An opaque frame can stamp a browser entry even when it cannot change its address.
// If the browser refuses the stamp too, subsequent entries and traversals belong to this mirror.
function writeEntry(method, entry) {
  // The entry as written, which `commit` checks: "memory" where writes go to memory alone, else the browser's id for it
  // (or "written", where the browser lists none) while its current state is this write's; `key`, the browser's place
  // for it, which a replace keeps and a traversal finds (`browserDelta`)
  if (memory) { entry.nid = "memory"; return; }
  const url = historyURL(entry.url);
  try { history[method](entry, "", url); } catch {
    try { history[method]({ ...entry, address: launchLocation() }, ""); } catch { memory = true; }
  }
  if (!memory) syncTarget(entry, url);
  const current = globalThis.navigation?.currentEntry, ours = history.state?.exact === entry.exact && history.state.id === entry.id;
  entry.nid = memory ? "memory" : ours ? current?.id ?? "written" : undefined;
  entry.key = ours ? current?.key : undefined;
  // One place in the browser stands for one entry: a replace moves it, as an in-app Back the browser cannot step does
  for (const k in written) if (written[k] !== entry && entry.key && written[k].key === entry.key) written[k].key = undefined;
}
function traverseBrowser(delta) {
  if (memory) return false;
  try { history.go(delta); return true; }
  catch { memory = true; return false; }
}
/** The browser's steps from its current entry to `written[to]`, from current indices: a browser drops its oldest entries
 * past its limit (Chromium keeps 50), which moves every index. `null` when the browser no longer lists it; `undefined`
 * without the Navigation API, where the stamps' indices stand for the browser's. */
function browserDelta(to) {
  const nav = globalThis.navigation, here = nav?.currentEntry;
  if (!here) return undefined;
  const there = written[to]?.key && nav.entries().find((e) => e.key === written[to].key);
  return there ? there.index - here.index : null;
}
/** The index in `written` of the browser's current entry, `state` its state: by the browser's key for it, an entry
 * this page did not write as far from the entry shown as the browser lists it, and without the Navigation API by its
 * stamp's index. */
function entryIndex(state) {
  if (memory) return null;
  const nav = globalThis.navigation, here = nav?.currentEntry;
  if (!here) return Number.isInteger(state?.exact) ? state.exact : null;
  for (const k in written) if (written[k].key === here.key) return Number(k);
  const shown = written[cursor]?.key && nav.entries().find((e) => e.key === written[cursor].key);
  return shown ? cursor + here.index - shown.index : null;
}
/** Step the browser from `written[from]` to `written[to]`, then `finish`. A destination the browser no longer lists is
 * not stepped to, and no echo is awaited: `finish` writes the entry shown in its place. */
function go(to, from, finish = () => {}, verify = false) {
  if (memory) return finish();
  const delta = browserDelta(to) ?? (globalThis.navigation?.currentEntry ? 0 : to - from);
  if (delta === 0) {
    finish();
    return;
  }
  echo = { index: to, finish, verify };
  if (!traverseBrowser(delta)) {
    echo = null;
    finish();
  }
}
/** The entry beneath `cursor` that `op` steps back to after removing the visits above it, or `null`. */
function backIndex(op) {
  if (first === null) return null;
  let j = cursor;
  while (j > first && (gone.has(now(written[j]?.id)) || op.removed.includes(now(written[j]?.id)))) {
    j--;
    if (now(written[j]?.id) === op.top) return j;
    if (written[j]?.reconstructed && (op.roots?.length ?? 0) > 1) return null;
  }
  return null;
}
export function commit(op, carried) {
  for (const id of op.removed) {
    gone.add(id);
  }
  if (first === null) {
    // Without the Navigation API the browser's entries are known only by the indices their stamps carry: the launch
    // entry keeps the one a reload left on it, so that an earlier entry is a step back from it. That index is a position
    // alone: the visits a reload's stamps name are another document's (`owned`).
    const priorTab = !memory && typeof history.state?.tab === "string" ? history.state.tab : null;
    first = cursor = !memory && !globalThis.navigation?.currentEntry && Number.isInteger(history.state?.exact) ? history.state.exact : 0;
    written[cursor] = stamp(cursor, op);
    writeEntry("replaceState", written[cursor]);
    // After a reload, each earlier same-document entry the launch replayed (`op.launched`, oldest first) is paired
    // with its visit, tab, fragment and beneath stack when the reloaded entry's recorded tab agrees with the rebuilt
    // tab, carrying the browser's key so Back, Forward and the app bar's Back address that visit (#527; LLP 1038 D7).
    const launched = op.launched ?? [], listed = globalThis.navigation?.entries?.() ?? [], at = globalThis.navigation?.currentEntry?.index;
    if (launched.length && (priorTab === null || op.tab === undefined || priorTab === op.tab)) {
      for (let k = 1; k <= launched.length; k++) {
        const item = launched[launched.length - k];
        if (!item) continue;
        const entry = {
          exact: cursor - k,
          id: item.id,
          url: item.url,
          tab: item.tab,
          ...item.beneath?.length && { beneath: item.beneath.join(), under: item.under },
        };
        const key = at !== undefined ? listed[at - k]?.key : undefined;
        if (key) {
          entry.key = key;
          entry.reconstructed = true;
        }
        written[cursor - k] = entry;
        first = cursor - k;
      }
    }
  } else if (now(written[cursor]?.id) === op.top && !(pop === null && written[cursor].url !== op.url && written[cursor].url.split("#")[0] === op.url.split("#")[0])) {
    // another fragment on the visit shown, or none, is one more browser entry of it, as a same-document link's is (LLP 1153 D5)
    // and one whose visit now stands elsewhere (a restored router can mint its id again there) is stamped again
    if (written[cursor].url !== op.url || written[cursor].id !== op.top || misplaced(written[cursor], op)) { restamped(navigation.places, cursor, written[cursor].url, op.url); writeEntry("replaceState", written[cursor] = stamp(cursor, op)); }
  } else {
    // Each entry by the visit it stands for now: a Forward may have made the visit again (`now`)
    const j = backIndex(op);
    if (j !== null) {
      const from = cursor;
      if (written[j].reconstructed) {
        const leaving = carried ?? navigation.places?.sample() ?? null;
        return go(j, from, (arrived) => {
          if (arrived && matchesReconstructed(written[j], arrived.key, arrived.state, arrived.url)) {
            cursor = j;
            navigation.places?.left(from, leaving);
            landed(navigation.places, written[j], j, op.url, false, op.top);
            navigation.places?.echoed();
            writeEntry("replaceState", written[j] = stamp(j, op));
            return;
          }
          navigation.places?.echoed();
          for (let k = first; k <= j; k++) if (written[k]?.reconstructed) delete written[k];
          while (first < cursor && !written[first]) first++;
          if (arrived) {
            go(from, j, () => pushCommit(op, leaving));
          } else {
            pushCommit(op, leaving);
          }
        }, true);
      }
      cursor = j;
      if (written[j].unshown) op.firstShow = true;
      navigation.places?.left(from, carried);
      landed(navigation.places, written[j], j, op.url, false, op.top);
      // The entry gone back to takes the top's url when that changed in the same commit (`replace(back(r), u)`).
      // An entry a reload left, or one whose visit a commit placed elsewhere, holds a stale stamp: stamped again.
      return go(j, from, () => {
        if (written[j].url !== op.url || written[j].id !== op.top || written[j].unshown || misplaced(written[j], op) || !memory && (history.state?.exact !== j || history.state.id !== written[j].id)) { writeEntry("replaceState", written[j] = stamp(j, op)); }
      });
    }
    pushCommit(op, carried);
  }
}
function pushCommit(op, carried) {
  // A new visit in the place of the one shown takes its entry (history-replace.js)
  if (replaces(op, { written, cursor, memory, traversing: waiters.size > 0 }, canonicalOf)) {
    writeEntry("replaceState", written[cursor] = stamp(cursor, op));
    globalThis.exact?.fragment?.forget(cursor);
    navigation.places?.renewed(cursor, cursor);
    return;
  }
  // The visit shown, moved elsewhere in the commit that pushes over it (`replace` then `push`), takes its entry along,
  // its fragment included, however deep it now stands, as `replaceState` before `pushState` would: a Back restores the
  // entry's location (LLP 1038 §3). Another fragment of the visit still shown is one more entry of it, not this.
  // A path change marks the replaced entry unshown and discards the outgoing page's sample so the new page starts fresh.
  const [shown, at] = op.previous ?? [];
  let replacedShown = false;
  if (at !== undefined && shown !== op.top && now(written[cursor]?.id) === shown && written[cursor].url !== at) {
    replacedShown = restamped(navigation.places, cursor, written[cursor].url, at);
    if (replacedShown) globalThis.exact?.fragment?.forget(cursor);
    writeEntry("replaceState", written[cursor] = { ...written[cursor], id: shown, url: at, ...replacedShown && { unshown: true } });
  }
  for (const index of Object.keys(written)) { if (Number(index) > cursor) { delete written[index]; } }
  written.length = Math.max(0, cursor + 1);
  op.pushed = now(written[cursor]?.id) === op.top;
  navigation.places?.left(cursor, replacedShown ? null : op.pushed ? navigation.places.sample() : carried);
  written[++cursor] = stamp(cursor, op);
  // `pushed`: an entry of the visit shown, whose place fragment.js keeps
  writeEntry("pushState", written[cursor]);
  globalThis.exact?.fragment?.forget(cursor);
  navigation.places?.renewed(cursor);
}
/** Deliver the browser's Back or Forward to entry `j` with its stamp, then judge it, or leave it to its delivery's
 * `ran` when the runtime holds the delivery (LLP 1038 D7). A Back control or the root's `navigate` handler claims it;
 * else the router owns it, and the runner's own `go` with the stamp restores the entry's visit, with no app action. */
function popped({ j, key, state, url, ua, sample = null }) {
  const entry = written[j];
  const reconstructed = matchesReconstructed(entry, key, state, url);
  const owned = !!entry && (reconstructed || state?.exact === j && state.id === entry.id && state.url === entry.url);
  // After a reload a URL-less stamp can outlive the in-memory entry that wrote it.
  const stamped = state?.address === url && Number.isInteger(state?.exact) && typeof state.url === "string";
  const target = owned ? entry.url : stamped ? state.url : url;
  const nav = NAV_ROOTS ? root.querySelector("[navigationBack]") : null;
  // A completed pop presses the selected route's Back control; a route with none still goes back by the root's `navigate`
  // with the entry's URL. Unheard, a Back one entry down is the platform's own, as iOS's (NavigationBack.way): the route's
  // control pressed (disabled refuses). Any other traversal unheard is the router's: the runner's
  // own `go` to the entry's location (LLP 1115.000 D4.3). Each takes the entry's stamp (`delivery`), so a `go` to its
  // location returns to its visit, in whatever tab holds it, or makes it again (LLP 1038 §3); an entry this document did
  // not write names no visit, and its `go` is by location.
  const step = owned && j === cursor - 1 && now(entry.id) !== now(written[cursor]?.id), beneath = step && underlayOf(nav)?.id === now(entry.id);
  // The innermost shown sheet has first refusal on a Back one entry down that leaves its visit, before the root's
  // `navigate`: its own dismissal (`sheetBack`), as Escape asks it (`shownSheet`). When that entry is not the sheet's
  // underlay (another tab's, one this document did not write, or one the sheet's own stack does not hold), the source
  // entry is restored first and the dismissal is the app's own pop.
  const [sheetNav, route] = (j === cursor - 1 && shownSheet()) || [], sheeted = !!route && !(owned && now(entry.id) === now(written[cursor]?.id));
  const underlay = sheeted && step && underlayOf(sheetNav)?.id === now(entry.id);
  if (sheeted && !underlay) {
    go(cursor, j, () => {
      const why = sheetBack(sheetNav, route);
      if (why) log(`history: Back refused: ${why}; restoring the entry`);
    });
    return;
  }
  // Only an entry this document wrote names a visit of this router: a stamp a reload left names another's, carrying
  // `target` so an answering `go` still resolves that unowned traversal by URL
  const record = delivery(owned ? entry : null, target);
  pop = { ua, sample, entry: owned ? entry : stamped ? state : null, record, j, owned, target, step, beneath, back: sheeted || beneath && !!backControl(nav), own: false, why: null };
  try {
    if (sheeted) {
      pop.why = sheetBack(sheetNav, route, record);
    } else if (pop.back) {
      pop.why = pressBack(nav, record);
    } else if (navigate(target, record) === false) {
      pop.own = true;
      pop.back = step && !!backControl(nav);
      if (pop.back) {
        pop.why = pressBack(nav, record);
      } else {
        hostGo?.(target, record);
      }
    }
  } catch (e) {
    pop = null;
    throw e;
  }
  // A delivery the runtime holds (a replacement's deferral, an input held behind work due first) is judged once it ran
  if (record.held && !record.done) {
    pop.held = true;
    return;
  }
  judge();
}
/** Judge the Back or Forward delivered (`pop`) by its delivery's own result (`op`, the router change its input made,
 * or none), whichever way it was delivered. A change is accepted when it shows the entry's whole location (another
 * fragment of the visit is another entry) and, for an entry this document wrote, its visit: the id the entry names, or
 * the fresh one its receipt (op `traversed`) gives that visit when the `go` made it again. With no change, the location
 * shown is accepted when it is the entry's and the entry names the visit shown, a visit the router no longer holds, or
 * no visit of this document (a `replace` can give the only entry a reload wrote the URL of the one beneath it, and
 * refusing would hold Back there); an earlier visit still held is refused, as accepting it would leave the visits after
 * it on the stack. A change not accepted is a redirect from the source entry, restored; no change otherwise, a refusal.
 * A change another input made before that result (`overtaken`) restores the source entry, and the changes are then
 * mirrored in the order they were made, that result's among them. */
function judge() {
  const { j, entry, target, step, beneath, back, own, why, record, op, overtaken, sample } = pop;
  try {
    const accepted = accepts(pop, op);
    const receipt = op?.traversed?.delivery === record.delivery ? op.traversed : null;
    for (const [stamped, fresh] of receipt?.rebound ?? []) rebound.set(stamped, fresh);
    if (overtaken) {
      log(`history: ${JSON.stringify(target)} was overtaken by another change before its delivery's own result; restoring the entry`);
      if (j !== null && j !== cursor) go(cursor, j);
      else writeEntry("replaceState", written[cursor]);
    } else if (accepted) {
      const from = cursor;
      cursor = j ?? cursor;
      if (cursor !== from) {
        navigation.places?.left(from, sample);
        landed(navigation.places, written[cursor], cursor, (op ?? last).url, true, (op ?? last).top);
      }
      first = Math.min(first, cursor);
      written[cursor] = stamp(cursor, op ?? last);
      go(cursor, j ?? cursor, () => writeEntry("replaceState", written[cursor]));
      if (!op) globalThis.exact?.fragment?.traverse(root, last, navigation, log);
    } else if (op) {
      navigation.places?.echoed(op);
      pop = null; // A redirected traversal commits from the restored entry, including in memory, with its sample.
      if (j !== null && j !== cursor) {
        go(cursor, j, () => commit(op, sample));
      } else {
        writeEntry("replaceState", written[cursor]);
        commit(op, sample);
      }
    } else {
      const nav = NAV_ROOTS ? root.querySelector("[navigationBack]") : null;
      if (back) {
        log(`history: Back refused: ${why ?? `pressing the Back control did not select entry ${entry.id}`}; restoring the entry`);
      } else {
        log(`history: ${own ? `${step ? "Back to" : "navigate"} ${JSON.stringify(target)} refused: the navigation root has no navigate handler (navigate=…), and the runner's own go there committed no router change` : `${beneath ? `Back to ${JSON.stringify(target)} refused: route ${nav.getAttribute("navigationKey")} has no id="${nav.getAttribute("navigationBack")}" control, and` : `navigate ${JSON.stringify(target)} refused:`} the navigation root's navigate handler (navigate=…) committed no router change, or the root has none`}; restoring the entry`);
      }
      if (j !== null && j !== cursor) {
        go(cursor, j);
      } else {
        writeEntry("replaceState", written[cursor]);
      }
    }
  } finally {
    pop = null;
  }
}
export function drain() {
  if (draining || echo !== null || pop) {
    return;
  }
  draining = true;
  try {
    for (let item; queue.length && echo === null && !pop;) {
      item = queue.shift();
      if (item.op) {
        commit(item.op);
      } else {
        popped(item);
      }
    }
  } finally {
    draining = false;
  }
}
export const settled = () => {
  if (echo === null && !queue.length && !pop) {
    for (const finish of [...waiters]) {
      finish();
    }
  }
};
/** A router change: the result of the Back or Forward being delivered, made by its own input (`op.delivery`), which
 * judges it; or one the history mirrors in turn, after that traversal is judged. One that comes before the delivery's
 * result overtakes the traversal, whose result then waits its turn too. */
export function applied(op) {
  if (pop && !pop.overtaken && op.delivery === pop.record.delivery) {
    pop.op = op;
    const accepted = accepts(pop, op);
    const first = accepted && !!pop.entry?.unshown;
    // Only an accepted return to a page already shown restores its place; a redirect or an entry replaced while
    // covered gets its first display (authored scroll position or fragment reveal)
    op.traversal = accepted && !first;
    if (first) op.firstShow = true;
    if (first || (pop.owned && now(pop.entry.id) === op.top && firstDisplay(pop.entry, op.url))) {
      navigation.places?.fresh(op.top, pop.j);
    }
    for (const id of op.removed) {
      gone.add(id);
    }
    return;
  }
  if (pop && !pop.op) pop.overtaken = true;
  queue.push({ op });
  drain();
  // When `op` waits behind an echo or traversal in flight, its tree update runs now: signal a first display before
  // scroll projection and fragment arming inspect `op`.
  if (queue.some((item) => item.op === op)) {
    const j = backIndex(op);
    if (j !== null && firstDisplay(written[j], op.url)) {
      if (written[j].unshown) op.firstShow = true;
      navigation.places?.fresh(op.top, j);
    }
  }
}
/** The browser's Back or Forward, or the echo of a step this history made. */
export function popstate(event) {
  if (syncingTarget) return;
  // The browser restores the entry's scroll position once this event is dispatched, in the same task (HTML, "update
  // document for history step application")
  popping = true;
  setTimeout(() => {
    popping = false;
    navigation.places?.settle();
  });
  const j = entryIndex(event.state);
  if (echo !== null && j === echo.index) {
    const { finish, verify } = echo;
    echo = null;
    if (!verify) navigation.places?.echoed();
    finish({ key: globalThis.navigation?.currentEntry?.key ?? null, state: event.state, url: launchLocation() });
    drain();
    settled();
    return;
  }
  // Not an echo of the app's own Back, which has shown its route already: the page's place in the entry it may leave,
  // before the router hears it and the browser restores the next entry's
  queue.push({
    j,
    key: globalThis.navigation?.currentEntry?.key ?? null,
    state: event.state,
    url: launchLocation(),
    ua: event.hasUAVisualTransition,
    sample: navigation.places?.sample() ?? null
  });
  if (echo !== null) {
    const pending = echo;
    echo = null;
    go(pending.index, j ?? cursor, pending.finish, pending.verify);
  }
  drain();
  settled();
}
/** Start again, a Back or Forward the runtime held let go of. */
export function reset() {
  written = [];
  gone = new Set();
  rebound = new Map();
  cursor = 0;
  first = null;
  memory = false;
  echo = null;
  pop = null;
  popping = false;
  queue.length = 0;
  for (const finish of [...waiters]) {
    finish();
  }
}
/** The agent's step of `delta` entries: the browser's own, or, where writes go to memory alone, this history's. */
export function travel(delta) {
  return new Promise((resolve) => {
    const timer = setTimeout(finish, 1e3);
    // Once the traversal's tree update has run, which a view transition defers (shared.js `afterCommit`).
    function finish() {
      clearTimeout(timer);
      waiters.delete(finish);
      (globalThis.exact?.afterCommit ?? ((run) => run()))(() => resolve({
        history: delta,
        delivery: memory ? "memory" : "platform"
      }));
    }
    waiters.add(finish);
    if (!traverseBrowser(delta)) {
      const state = written[cursor + delta];
      if (state) {
        queue.push({ j: state.exact, state, url: state.url });
        drain();
      }
      settled();
    }
  });
}
