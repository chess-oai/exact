// Sends that wait their turn and tasks that wait for state on the JS target (LLP 1092): runner/src/runner/queue.rs
// and gates.rs over rt.js's mutations and clock. Installed only by a plan that declares `mutation … queue`
// (emit.rs, `queues($state)`) or a gated task (timers.rs, `gated(…)`), so no other app carries it.
// A queue mutation keeps one ticket in flight; a later send waits in `m.wait` with its send-time arguments and the
// cause of the commit that sent it, and is asked under it in a `next` commit of its own once the
// mutation is free. A running `then` keeps the queue occupied through its host commands.
// A gated task is in `clock.timers` only while its gate holds; a new key re-arms it from the commit's time.
import { Mutations, Tasks, commit, recommit, M, journal, clock, drive, paint, order, write, eq, untracked, useSchedule, refused, Refusal, armedAt, Origin, onEnd, taskRegions, owner, taskScopeLive, PrepareTasks, setQuiet, Poisoned, bindingMemo } from "./rt.js";
import { Sh } from './pieces.js';
import { timerOrder } from './beat.js';
const say = line => journal.push(`t=${clock.now} ${line}`);
const BOUND = 64; // runner QUEUE_BOUND: the 65th waiter refuses its action
let Asked = new Set(), State = [];
const Gates = []; // gated tasks, in plan order
const idle = m => !m.ticket && !m.unsent.length && !(m.due < Infinity) && !(m.next < Infinity) && !m.stall && !m.finishing && !m.arming;
// What a stalled `next` saw: every root slot, derive and resource (the runner's `Basis`); a standing commit that
// changes any of them lets it try again, one that changes none leaves it waiting (D3).
const basis = () => State.map(list => list.map(g => g()));
const moved = b => State.some((list, k) => list.some((g, i) => !eq(g(), b[k][i])));
const pending = m => { const v = !!(m.ticket || m.unsent.length || m.wait.length); if (m.pend.n.v !== v) write(m.pend.n, v); };
const Q = {
  own: null,
  // The commit's checkpoint keeps the waiting sends and the stalls, beside each ticket, and the timers a gate step
  // arms or drops (rt.js `commit`).
  save() {
    Asked = new Set();
    return [Mutations.map(m => m.wait && [m, m.wait.slice(), m.stall]), Gates.length ? [clock.timers.slice(), Gates.map(g => [g, g.armed, g.kt, g.due, g.base, g.k, g.gen, g.ready, g.stepped, g.cause, g.ms])] : null];
  },
  restore([queues, timers]) {
    for (const q of queues) if (q) { q[0].wait = q[1]; q[0].stall = q[2]; }
    if (timers) { clock.timers.splice(0, Infinity, ...timers[0]); for (const [g, ...state] of timers[1]) [g.armed, g.kt, g.due, g.base, g.k, g.gen, g.ready, g.stepped, g.cause, g.ms] = state; }
  },
  /** D8's step, inside the commit after its settlement: each gate, key, and (on arming rows)
   * computed `after` delay over the settled state, at the commit's time. A key that is no key
   * refuses (`TaskKey`) and an invalid computed delay refuses (`TaskInterval`); else a false
   * gate drops its timer, a gate turned true or a changed key arms it from now, and anything
   * else leaves it (an `every`'s phase, a spent `after`). */
  gates(list = Gates) {
    if (!list.length) return;
    const seen = untracked(() => list.map(g => {
      if (!taskScopeLive(g.scope)) return [false, undefined, g.ms];
      const on = g.gate() === true, kt = on && g.key ? keyText(g.key()) : undefined;
      if (kt === null) throw new Refusal(`TaskKey { task: ${JSON.stringify(g.name)} }`);
      const ms = on && (!g.armed || kt !== g.kt) && g.delay ? delayMs(g.delay(), g.task) : g.ms;
      return [on, kt, ms];
    }));
    list.forEach((g, k) => step(g, ...seen[k]));
  },
  /** The same step after the tree update, for the gates no step has seen: the tasks of the instances it made. */
  made() { Q.gates(Gates.filter(g => !g.stepped)); },
  /** A send of queue mutation `m`: asked now only when free and the commit's first; else it waits (D2). */
  hold(m, source, args, undo) {
    if (!Asked.has(m) && idle(m) && !m.wait.length) { Asked.add(m); return false; }
    if (m.wait.length >= BOUND) throw new Refusal(`QueueFull { mutation: ${JSON.stringify(m.name)} }`);
    m.wait.push([source, args, Origin.cause()]);
    if (!m.pend.n.v) { undo.push([m.pend.n, false]); write(m.pend.n, true); }
    return true;
  },
  /** The scan, after every commit, stood or refused: a stall a standing commit moved is let go, and a free queue with
   * a send waiting is due now — off the agent, on the wall clock's `drive`, `then` or no `then`. */
  changed(saved) { return Gates.map((g, i) => g.gen !== saved?.[1]?.[1]?.find(s => s[0] === g)?.[6] ? [g, g.gen] : undefined); },
  scan(stood, generations) {
    if (stood) Gates.forEach((g, i) => { if (g.change && g.armed && !g.ready && generations?.some(s => s?.[0] === g && s[1] === g.gen)) { g.ready = true; if (!clock.agent) drive(); } });
    for (const m of Mutations) if (m.wait) {
      if (stood && m.stall && untracked(() => moved(m.stall))) m.stall = null;
      if (m.wait.length && idle(m)) { m.next = armedAt(); if (!clock.agent) drive(); }
    }
  },
  continued(m, at) {
    m.finishing = false;
    if (!Poisoned && !m.gone && m.wait.length && idle(m)) m.next = at;
    if (!clock.agent) drive();
  },
  /** Poison or a reload: the waiting sends were never asked, so nothing is told; one line each (D4). */
  forget() {
    for (const m of Mutations) if (m.wait) {
      const n = m.wait.length; m.wait = []; m.next = Infinity; m.stall = null; m.arming = m.running = null; m.finishing = false;
      if (n) say(`forgot ${n} waiting send${n === 1 ? "" : "s"} (${m.name})`);
    }
    Sh?.forgetInputs();
  },
  /** A `next` commit (D3): the head popped and asked as an action's send is. Its own ask's refusal drops it for
   * good (the successor is due); any other refusal puts it back and stalls `m` until a commit changes the state. */
  next(m) {
    m.next = Infinity; Q.own = null;
    // Its commit, and the one a refused ask makes, are the queued send's, as in the runner
    const [, , cause] = m.wait[0], sender = f => Origin.as(cause, f);
    if (!globalThis.__exactProduction) setQuiet?.(1);
    const ok = sender(() => commit(() => { const [source, args] = m.wait.shift(); say(`${m.name} next (${m.wait.length} waiting)`); M(m, source, args, true); }, `${m.name} next`));
    if (!globalThis.__exactProduction) setQuiet?.(0);
    if (ok === true) return true;
    const e = refused();
    if (!e) return ok; // the commit poisoned the runner: `forget` ran
    m.next = Infinity;
    let refusal;
    if (Q.own) {
      m.wait.shift();
      const shown = m.ended(); // its write ends: the resources it showed in drop it (overlay.js)
      say(`${m.name} queued send refused: ${e.message}`);
      refusal = journal.at(-1);
      // Nothing waits behind it and nothing is in flight: the view hears `pending` end, as after a failed reply.
      if ((!m.wait.length && !m.ticket && !m.unsent.length) || shown) {
        pending(m);
        if (sender(() => recommit(() => {}, "a refused queued send")) === false) refusal = journal.at(-1);
      }
    } else {
      m.stall = untracked(basis);
      say(`${m.name} next refused (${e.message}); waits for a change`);
      refusal = journal.at(-1);
    }
    Q.scan(false);
    return refusal;
  },
};
/** Prepare owning instances inside the commit's refusal boundary. */
export function ownedTasks() { taskRegions(); useSchedule(Q); }
/** Install the queues: every `mut(…, queue)` gets its wait list; `state` is the root's slots, derives, resources. */
export function queues(state) {
  State = state;
  for (const m of Mutations) if (m.queue) { m.wait = []; m.stall = null; }
  useSchedule(Q);
}
/** One key's text, as the runner's `key_text`: a string, a finite number (`-0` is `0`), a bool; anything else none. */
const keyText = v => typeof v === "string" ? "s:" + v : typeof v === "number" ? (Number.isFinite(v) ? "n:" + (v === 0 ? 0 : v) : null) : typeof v === "boolean" ? "b:" + v : null;
/** A computed `after` delay must be a whole number of milliseconds in [1, 4294967295] (LLP 1092 D8). */
const delayMs = (v, task) => {
  if (typeof v === "number" && Number.isInteger(v) && v >= 1 && v <= 4294967295) return v;
  throw new Refusal(`TaskInterval { task: ${JSON.stringify(task)} }`);
};
function step(g, on, kt, ms = g.ms) {
  g.stepped = true;
  const at = clock.timers.indexOf(g);
  if (!on) { if (at >= 0) clock.timers.splice(at, 1); g.armed = false; g.kt = undefined; g.cause = null; if (g.delay) g.ms = 0; return; }
  if (g.armed && kt === g.kt) return;
  g.armed = true; g.ready = !g.change; g.kt = kt; g.cause = Origin.cause(); g.gen = (g.gen ?? 0) + 1; // a new instance, which a live advance tells from the one that fired
  g.ms = ms;
  if (g.frame) { g.base = clock.now; g.k = 1; g.due = clock.now + 1000 / 60; } else g.due = clock.now + g.ms;
  if (at < 0) { const i = clock.timers.findIndex(t => timerOrder(t, g) > 0); clock.timers.splice(i < 0 ? clock.timers.length : i, 0, g); }
  if (!clock.agent && !g.change) g.frame ? paint() : drive();
}
/** `task name when gate key=key` (LLP 1092 D7): idle until its gate holds over the state at mount or at a commit. */
export function gated(ms, action, once, frame, gate, key, name, wait = 0, max = 0, tolerance = 0, change = false, index = order(), path = null, delay = null) {
  // The gate and key are pulled as a derive is: each runs again only after a commit changes what it read, so a commit
  // that changes none of it reads none of it, however long a list it is. A rollback writes back what it undoes, which
  // they hear as any write.
  const g = { ms, delay: delay || null, task: name, action, wait, max, tolerance, change: !!change, once: !!once, frame: !!frame, gate: bindingMemo(gate), key: key ? bindingMemo(key) : null, name: path === null ? name : name + "@" + path, i: index, path, scope: path === null ? null : owner(), armed: false, kt: undefined, cause: null, due: Infinity };
  g.instance = path === null ? 0 : order();
  Gates.push(g); Tasks.push(g);
  if (path !== null) onEnd(() => {
    for (const list of [Gates, Tasks, clock.timers]) {
      const at = list.indexOf(g);
      if (at >= 0) list.splice(at, 1);
    }
    g.armed = false; g.due = Infinity; g.gen = (g.gen ?? 0) + 1;
  });
  useSchedule(Q);
  if (path !== null && PrepareTasks) return;
  const on = untracked(() => g.gate() === true), kt = on && g.key ? keyText(untracked(g.key)) : undefined;
  if (kt === null) throw new Refusal(`TaskKey { task: ${JSON.stringify(name)} }`);
  const armedMs = on && g.delay ? delayMs(untracked(g.delay), name) : g.ms;
  step(g, on, kt, armedMs);
  // Root tasks are installed after mount. A child's change waits for its
  // mounting commit's scan, after the prepared view and commands are applied.
  if (g.change && g.armed && path === null) { g.ready = true; if (!clock.agent) drive(); }
}
