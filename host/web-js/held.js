// Answers whose fetch the server holds (`exactHeld`, LLP 1016.000 D9): in flight, but no clock waits on them.
// A ticket (rt.js `send`) counts in `inflight` while it waits, unless its answer has only held fetches out
// (`call.held`, none of its others, `call.plain`, ts-fetch.js) and no fetch tied to no answer is out (one made
// in a plain `.then`, which the async context does not reach): then it is held, and counts again once that
// changes, for the answer's work after its held reply. A ticket its resource or mutation has let go (or whose
// resource left the screen) is no longer named, and its late reply is no reply (`heldReplies`).
// The invariant this rests on: every host facility a data source can await is counted on its answer, as a held
// fetch (`call.held`) or as ordinary work (`call.plain`, ts-fetch.js `ordinary`: fetches, crypto.subtle, native.later,
// generated module calls, kept keys, storage, openAuthSession), or in `inflight` itself (the storage queue). The
// runner hosts get this for free: an answer with more than one operation out is a continuation, never held.
const HeldAsks = new Set(), loose = { n: 0 }, Replies = new Map();
// A render's answers (rt.js `send`), while their promises are out.
const Answers = new Set();
/** In a render, whether an answer is still at work: it has I/O out (`call.plain`, `call.held`; ts-fetch.js counts
 * them) or a timer of its own while its ticket is current, or one firing. A render waits only for work, as the render
 * host does (host/render/src/lib.rs `settle`): an answer with none waits on nothing the render runs (a promise nothing
 * settles, another answer's, a storage call the render refused), and stays pending without holding the page. With
 * `discarded`, an answer whose ticket was let go counts too: its work can still write the store, and so a status. */
export function answersAtWork(discarded = false) {
  for (const t of Answers) {
    const c = t.call, live = current(t);
    if (!live && !discarded) continue;
    // A ticket with no call is a promise nothing here counts (a module answer forwarded to its implementation): still
    // in flight, so the render waits for it.
    if (!c || c.plain || c.held || c.firing || (c.timers > 0 && live)) return true;
  }
  return false;
}
/** A fetch tied to no answer is out (one in a plain `.then`): a render waits for it, as for an answer's. */
export const looseOut = () => loose.n > 0;
// Server-render settle notifications (LLP 1048.000 D9); guarded by `__exactRender` so browser bundles drop them.
const SettleWaiters = new Set();
export function notifySettle() {
  if (!globalThis.__exactRender || !SettleWaiters.size) return;
  for (const wake of [...SettleWaiters]) wake();
}
/** Inflight counter that notifies render settle waiters whenever the count drops. */
export function createInflight() {
  if (!globalThis.__exactRender) return { n: 0 };
  let n = 0;
  return {
    get n() { return n; },
    set n(value) {
      const prev = n;
      n = value;
      if (value < prev) notifySettle();
    },
  };
}
/** Wait until `done()` returns true or `performance.now()` reaches `end`, waking on
 * `notifySettle()` (coalesced onto the next turn so pending microtasks drain first)
 * or on a single deadline timer. With `initialTurn`, yields one turn before the first
 * check so microtask chains started at boot settle before `done()` is sampled. */
export function waitForSettle(done, end, initialTurn = false) {
  const nextTurn = globalThis.__exactDefer ?? (fn => {
    const id = setTimeout(fn, 0);
    return () => clearTimeout(id);
  });
  return new Promise((resolve, reject) => {
    let settled = false, deadlineTimer = null, cancelTurn = null;
    const cleanup = () => {
      SettleWaiters.delete(scheduleCheck);
      if (deadlineTimer !== null) { clearTimeout(deadlineTimer); deadlineTimer = null; }
      if (cancelTurn) { cancelTurn(); cancelTurn = null; }
    };
    const finish = () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve();
    };
    const fail = error => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(error);
    };
    const armDeadline = () => {
      if (deadlineTimer !== null) { clearTimeout(deadlineTimer); deadlineTimer = null; }
      const remaining = end - performance.now();
      if (!(remaining > 0)) { finish(); return; }
      if (!Number.isFinite(remaining)) return;
      // Clamp to the 32-bit signed timer limit (HTML timer initialization steps).
      const delay = Math.min(Math.max(1, Math.ceil(remaining)), 2147483647);
      deadlineTimer = setTimeout(() => {
        deadlineTimer = null;
        if (!settled) check();
      }, delay);
    };
    const check = () => {
      if (settled) return;
      let ready;
      try { ready = done(); } catch (error) { fail(error); return; }
      if (ready || !(performance.now() < end)) { finish(); return; }
      if (deadlineTimer === null) armDeadline();
    };
    const scheduleCheck = () => {
      if (settled || cancelTurn) return;
      cancelTurn = nextTurn(() => {
        cancelTurn = null;
        check();
      });
    };
    SettleWaiters.add(scheduleCheck);
    if (initialTurn) scheduleCheck();
    else check();
  });
}
export function trackAnswer(ticket) {
  Answers.add(ticket);
  const ended = () => { Answers.delete(ticket); notifySettle(); };
  ticket.promise.then(ended, ended);
}
// Every ticket that waits on an answer's call is in `Waiting`. Whether it counts reads its call (I/O, timers), which
// recounts it on each change (ts-fetch.js), and what no call holds, a fetch tied to no answer (`loose`), each start
// and end of which recounts every ticket in `Waiting`. A ticket with no call (a stream, a Rust request in a render)
// counts while it waits; a Rust request's call is rust-data.js's, its `held` the request's mark.
const Waiting = new Set();
/** The tickets `inflight` counts now: a wake owns those that were not counted at its delivery (wakes.js). */
export const Counting = new Set();
const current = t => !!t && !!t.owner && (t.owner.parallel ? t.owner.tickets?.includes(t) : t.owner.ticket === t) && !t.owner.gone;
export const heldAsks = () => [...HeldAsks].filter(current).map(t => ({ name: t.name, ticket: t.id }));
/** The held tickets themselves (wakes.js tells a stream's from an answer's). */
export const heldTickets = () => [...HeldAsks].filter(current);
/** Replies landed for held fetches, by target: `clock held`'s evidence (the runner's `held_replies`). */
export const heldReplies = () => Object.fromEntries(Replies);
export function heldReply(call) { if (current(call.ticket)) Replies.set(call.ticket.name, (Replies.get(call.ticket.name) ?? 0) + 1); if (globalThis.__exactRender) notifySettle(); }
/** A long poll's reply (LLP 1016.000 D8): from its first the stream is held and named, and each is a reply. */
export function longPollReplied(t) { if (current(t)) { HeldAsks.add(t); Replies.set(t.name, (Replies.get(t.name) ?? 0) + 1); } }
/** A long poll's end, or its letting go: no longer held. */
export function longPollEnded(t) { HeldAsks.delete(t); }
/** Open streams: one whose ticket its resource or mutation let go (new arguments, `refresh`, a failure,
 * its region ended) is closed once the commit that let it go stands, as the runner's forget path (D2). */
export const Open = new Set();
export function closeLetGo(inflight, say) {
  for (const t of Open) if (!t.held() || t.r?.gone) {
    Open.delete(t); longPollEnded(t); t.closed = true; t.ctl.abort();
    if (t.waiting) { t.waiting = false; counted(t, inflight); }
    else if (globalThis.__exactRender) notifySettle();
    say(`close stream ${t.id}: its ticket was let go`);
  }
}
export function counted(t, inflight) {
  const c = t.call;
  if (c) { c.recount ??= () => counted(t, inflight); c.ticket ??= t; } // a fetch's start and end (ts-fetch.js)
  const w = !t.closed && !!t.waiting, waits = w || (!t.closed && !!c?.settled && !c.abandoned && c.m > 0), candidate = w && c?.held > 0;
  // An answer with only its own timers or held fetches out waits on the clock or `release fetch`, not on I/O.
  const held = candidate && !t.call.plain && !loose.n, timed = waits && !held && (t.call?.timers > 0 || t.call?.parked > 0) && !t.call.plain && !t.call.firing && !loose.n;
  // In a render an answer's ticket counts nothing (`answersAtWork` says what holds the page), and nor does a stream's
  // whose body file the render refused as it opened (ts-data.js `refuseInRender`): it started no request.
  const counts = waits && !held && !timed && !(globalThis.__exactRender && (t.call || t.ctl?.refused));
  if (counts !== !!t.counted) { t.counted = counts; inflight.n += counts ? 1 : -1; }
  if (counts) Counting.add(t); else Counting.delete(t);
  if (held) HeldAsks.add(t); else HeldAsks.delete(t);
  if (waits && t.call) Waiting.add(t); else Waiting.delete(t);
  if (globalThis.__exactRender) notifySettle();
}
/** A fetch tied to no answer starts (+1) or ends (-1): every waiting answer is counted again. */
export function looseFetch(delta) {
  loose.n += delta;
  for (const t of [...Waiting]) t.call.recount();
  if (globalThis.__exactRender && delta < 0) notifySettle();
}
