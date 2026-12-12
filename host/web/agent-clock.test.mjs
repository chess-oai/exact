import { test, expect } from 'bun:test';
import vm from 'node:vm';
import { fixture, requestClock, deferred, source } from './glue-fixture.mjs';
import { glueDeclarations } from './tests/glue-fixture.mjs';
import { waitForInflight as realWaitForInflight } from './http-body.js';

test('clock data releases answer timers in bounded rounds while land keeps them pending', async () => {
  const f = fixture();
  requestClock(f);
  for (const [timers, expected] of [[2, { settled: true }], [16, { settled: true }], [Infinity, { settled: false, reason: 'answer-timers' }]]) {
    let fired = 0;
    f.wasm.exact_answer_timer_due = () => Number(fired < timers);
    f.wasm.exact_advance = (to, mode) => {
      const landing = mode === 3 && fired < timers;
      if (landing) fired++;
      return JSON.stringify({ ops: [], clock: to, timers: true, timer_due_ms: 0, landing });
    };
    expect(await f.exact.agent({ op: 'clock', land: true })).toMatchObject({ clock: 0 });
    expect(fired).toBe(0);
    expect(await f.exact.agent({ op: 'clock', data: true })).toMatchObject({ clock: 0, ...expected });
    expect(fired).toBe(Math.min(timers, 16));
  }
});

test('clock data releases a due answer timer during a request wait', async () => {
  const f = fixture();
  requestClock(f);
  f.performance = performance;
  f.setTimeout = setTimeout;
  f.clearTimeout = clearTimeout;
  f.SETTLE_DEADLINE_MS = 1000;
  const http = deferred(), waiting = deferred();
  f.inflight.add(http.promise);
  f.httpHelpers = async () => ({
    waitForInflight: (...args) => {
      const done = realWaitForInflight(...args);
      waiting.resolve();
      return done;
    },
  });
  let due = false, fired = false;
  f.wasm.exact_answer_timer_due = () => Number(due);
  f.wasm.exact_advance = (to, mode) => {
    const landing = mode === 3 && due;
    if (landing) {
      due = false;
      fired = true;
      f.inflight.delete(http.promise);
      http.resolve();
    }
    return JSON.stringify({ ops: [], clock: to, landing });
  };
  const clock = f.exact.agent({ op: 'clock', data: true });
  await waiting.promise;
  due = true;
  expect(await clock).toMatchObject({ clock: 0, settled: true });
  expect(fired).toBe(true);
});

test('clock settle releases a due answer timer during a request wait and bounds runaway timers', async () => {
  const f = fixture();
  requestClock(f);
  f.performance = performance;
  f.setTimeout = setTimeout;
  f.clearTimeout = clearTimeout;
  f.SETTLE_DEADLINE_MS = 1000;
  const baseAsk = f.ask;
  f.ask = q => (q.op === 'holds' ? { holds: [], tickets: [] } : baseAsk(q));
  const http = deferred(), waiting = deferred();
  f.inflight.add(http.promise);
  f.httpHelpers = async () => ({
    waitForInflight: (...args) => {
      const done = realWaitForInflight(...args);
      waiting.resolve();
      return done;
    },
  });
  let due = false, fired = false;
  f.wasm.exact_answer_timer_due = () => Number(due);
  f.wasm.exact_advance = (to, mode) => {
    const landing = mode === 3 && due;
    if (landing) {
      due = false;
      fired = true;
      f.inflight.delete(http.promise);
      http.resolve();
    }
    return JSON.stringify({ ops: [], clock: to, landing });
  };
  const clock = f.exact.agent({ op: 'clock', settle: true });
  await waiting.promise;
  due = true;
  expect(await clock).toMatchObject({ clock: 0, settled: true });
  expect(fired).toBe(true);

  const runaway = fixture();
  requestClock(runaway);
  let rounds = 0;
  runaway.wasm.exact_answer_timer_due = () => 1;
  runaway.wasm.exact_advance = (to, mode) => {
    if (mode === 3) rounds++;
    return JSON.stringify({ ops: [], clock: to, landing: mode === 3 });
  };
  expect(await runaway.exact.agent({ op: 'clock', settle: true })).toMatchObject({ clock: 0, settled: false, reason: 'answer-timers' });
  expect(rounds).toBe(16);
});

test('clock land, data, seek and settle continue after a needsApply batch so due change actions fire', async () => {
  for (const [req, clock, settled] of [[{ land: true }, 0], [{ data: true }, 0, true], [{ to: 100 }, 100], [{ settle: true }, 0, true]]) {
    const f = fixture(); requestClock(f);
    let applied = 0, step = 0;
    f.wasm.exact_advance = (to, mode) => ++step === 1
      ? JSON.stringify({ ops: [], clock: 0, timers: true, timer_due_ms: 0, needsApply: true })
      : (applied = 5, JSON.stringify({ ops: [], clock: mode === 2 ? 0 : to, timers: false, timer_due_ms: null }));
    f.applyBatch = b => { f.agentClock = b.clock; f.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
    expect(await f.exact.agent({ op: 'clock', ...req })).toMatchObject({ clock, ...(settled === undefined ? {} : { settled }) });
    expect(applied).toBe(5);
  }
});

test('clock land and seek allow exact 64 / 4096 apply yields and refuse one over', async () => {
  // Exact 64 apply yields on land and data succeed on the 65th non-yielding call.
  for (const [req, expected] of [[{ land: true }, { clock: 0 }], [{ data: true }, { clock: 0, settled: true }]]) {
    const f = fixture();
    requestClock(f);
    let calls = 0;
    f.wasm.exact_advance = () => JSON.stringify({
      ops: [], clock: 0, timers: ++calls <= 64, timer_due_ms: calls <= 64 ? 0 : null,
      ...(calls <= 64 ? { needsApply: true } : {}),
    });
    f.applyBatch = b => { f.agentClock = b.clock; f.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
    const out = await f.exact.agent({ op: 'clock', ...req });
    expect(out.error).toBeUndefined();
    expect(out).toMatchObject(expected);
    expect(calls).toBe(65);
  }

  // 65th apply yield on land/data returns an explicit limit error instead of success.
  for (const req of [{ land: true }, { data: true }]) {
    const stuck = fixture();
    requestClock(stuck);
    let calls = 0;
    stuck.wasm.exact_advance = () => {
      calls++;
      return JSON.stringify({ ops: [], clock: 0, timers: true, timer_due_ms: 0, needsApply: true });
    };
    stuck.applyBatch = b => { stuck.agentClock = b.clock; stuck.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
    const over = await stuck.exact.agent({ op: 'clock', ...req });
    expect(over.error).toContain('clock land exceeded 64 apply yields');
    expect(calls).toBe(65);
  }

  // Exact 4096 apply yields on seek succeed on the 4097th non-yielding call.
  const exactSeek = fixture();
  requestClock(exactSeek);
  let exactCalls = 0;
  exactSeek.wasm.exact_advance = () => JSON.stringify({
    ops: [], clock: 100, timers: ++exactCalls <= 4096, timer_due_ms: exactCalls < 4096 ? 100 : null,
    ...(exactCalls <= 4096 ? { needsApply: true } : {}),
  });
  exactSeek.applyBatch = b => { exactSeek.agentClock = b.clock; exactSeek.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
  const exactOut = await exactSeek.exact.agent({ op: 'clock', to: 100 });
  expect(exactOut.error).toBeUndefined();
  expect(exactOut.clock).toBe(100);
  expect(exactCalls).toBe(4097);

  // 4097th apply yield on seek returns an explicit limit error instead of success.
  const stuckSeek = fixture();
  requestClock(stuckSeek);
  let overCalls = 0;
  stuckSeek.wasm.exact_advance = () => {
    overCalls++;
    return JSON.stringify({ ops: [], clock: 100, timers: true, timer_due_ms: 100, needsApply: true });
  };
  stuckSeek.applyBatch = b => { stuckSeek.agentClock = b.clock; stuckSeek.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
  const overSeek = await stuckSeek.exact.agent({ op: 'clock', to: 100 });
  expect(overSeek.error).toContain('clock advance exceeded 4096 apply yields');
  expect(overCalls).toBe(4097);
});

test('answerSource updates cached flowDue so clock seek and settle wait for replies and step untilRequest', async () => {
  for (const [initialDue, req] of [[null, { to: 100 }], [500, { to: 100 }], [null, { settle: true }]]) {
    const f = fixture();
    f.gpuInPlay = () => false;
    f.settleCandidate = () => f.agentClock;
    Object.assign(f.collections, { settle() {}, fireOwedScrolls: async () => null, owedScrolls: () => false });
    f.flowDue = initialDue;
    const baseAsk = f.ask;
    f.ask = q => {
      if (q.op === 'prefer' && q.faults?.answerSource) return { clock: 0 };
      if (q.op === 'settle') return { settle: 0 };
      if (q.op === 'holds') return { holds: [], tickets: [] };
      if (q.op === 'polls') return { asking: false };
      return baseAsk(q);
    };
    const res = await f.exact.agent({ op: 'prefer', faults: { answerSource: 'first', value: 1 } });
    expect(res.error).toBeUndefined();
    expect(f.flowDue).toBe(0);

    // An in-flight request must be waited for before advancing, and advance must run with untilRequest = 1.
    const inFlight = deferred(), waitEntered = deferred();
    f.inflight.add(inFlight.promise);
    const baseWait = f.waitForInflight;
    f.waitForInflight = async (...args) => {
      if (f.inflight.has(inFlight.promise)) waitEntered.resolve();
      return await baseWait(...args);
    };
    let waitedBeforeAdvance = false;
    const modes = [];
    let step = 0;
    f.wasm.exact_advance = (to, mode) => {
      modes.push(mode);
      if (++step === 1) {
        waitedBeforeAdvance = !f.inflight.has(inFlight.promise);
        return JSON.stringify({ ops: [], clock: 0, timers: true, timer_due_ms: 0, needsApply: false });
      }
      return JSON.stringify({ ops: [], clock: to, timers: false, timer_due_ms: null });
    };
    f.applyBatch = b => { f.agentClock = b.clock; f.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
    const pendingClock = f.exact.agent({ op: 'clock', ...req });
    const entered = await Promise.race([
      waitEntered.promise.then(() => 'waited'),
      pendingClock.then(() => 'returned-without-waiting'),
    ]);
    expect(entered).toBe('waited');
    expect(step).toBe(0);
    f.inflight.delete(inFlight.promise);
    inFlight.resolve();
    const out = await pendingClock;
    expect(out.error).toBeUndefined();
    expect(waitedBeforeAdvance).toBe(true);
    expect(modes[0]).toBe(1);
  }

  // A refused answerSource leaves cached flowDue untouched.
  const bad = fixture();
  bad.flowDue = null;
  const baseAsk = bad.ask;
  bad.ask = q => (q.op === 'prefer' ? { error: 'bad source' } : baseAsk(q));
  const err = await bad.exact.agent({ op: 'prefer', faults: { answerSource: '', value: 1 } });
  expect(err.error).toBe('bad source');
  expect(bad.flowDue).toBeNull();
});

test('clock seek with 4096 request stops followed by a needsApply batch finishes cleanly', async () => {
  const f = fixture();
  requestClock(f);
  f.flowDue = 0;
  let step = 0, applied = 0;
  f.wasm.exact_advance = (to, mode) => {
    step++;
    if (step <= 4096) {
      expect(mode).toBe(1);
      return JSON.stringify({ ops: [], clock: 0, timers: true, timer_due_ms: 0 });
    }
    expect(mode).toBe(0);
    if (step === 4097) {
      return JSON.stringify({ ops: [], clock: to, timers: true, timer_due_ms: to, needsApply: true });
    }
    applied = 5;
    return JSON.stringify({ ops: [], clock: to, timers: false, timer_due_ms: null });
  };
  f.applyBatch = b => { f.agentClock = b.clock; f.flowDue = b.timer_due_ms ?? null; return { batch: b }; };
  const out = await f.exact.agent({ op: 'clock', to: 100 });
  expect(out.error).toBeUndefined();
  expect(out.clock).toBe(100);
  expect(applied).toBe(5);
  expect(step).toBe(4098);
});

test('superseded slow POST keeps transport ownership while clock data applies answerSource first', async () => {
  for (const keepsPost of [false, true]) {
    const f = fixture();
    f.gpuInPlay = () => false;
    f.settleCandidate = () => f.agentClock;
    Object.assign(f.collections, { settle() {}, fireOwedScrolls: async () => null, owedScrolls: () => false });
    f.performance = performance;
    f.setTimeout = setTimeout;
    f.clearTimeout = clearTimeout;
    // Bind the real glue.js `holds`, `clockWaits`, `waiting` and `waitForInflight`.
    let active = 2; // 2 = transport-only (superseded with effects, awaiting settlement)
    f.requestsPending = 2; // 2 = replacement-only (clocks do not wait on it)
    f.wasm.exact_request_active = ticket => (ticket === 1 ? active : 0);
    vm.runInContext(
      `(() => { ${glueDeclarations(source, ['holds', 'clockWaits', 'waiting', 'waitForInflight'])}; Object.assign(globalThis, { holds, clockWaits, waiting, waitForInflight }); })()`,
      f,
    );
    const slowPost = deferred();
    slowPost.promise.ticket = 1;
    slowPost.promise.owner = 0;
    f.inflight.add(slowPost.promise);
    f.heldAsks.set(1, { target: 'feed', owner: 0 });

    // Before settlement: transport stays held (`holds`), while clock wait and `heldNamed` exclude it.
    expect(f.holds(1, 0)).toBe(true);
    expect(f.waiting()).toEqual([]);
    expect(vm.runInContext('heldNamed({ clock: 0 })', f)).toEqual({ clock: 0 });

    const waitEntered = deferred();
    f.httpHelpers = async () => ({
      waitForInflight: async (waiting, deadline) => {
        if (waiting().includes(slowPost.promise)) waitEntered.resolve();
        return await realWaitForInflight(waiting, deadline);
      },
    });
    let settledAnswer = false;
    f.wasm.exact_advance = (_to, mode) => {
      expect(mode).toBe(3);
      if (!settledAnswer) {
        settledAnswer = true;
        active = keepsPost ? 1 : 0;
        f.requestsPending = keepsPost ? 1 : 0;
      }
      return JSON.stringify({ ops: [], clock: 0, timers: false, timer_due_ms: null });
    };
    f.applyBatch = b => { f.agentClock = b.clock; f.flowDue = b.timer_due_ms ?? null; return { batch: b }; };

    const pendingData = f.exact.agent({ op: 'clock', data: true });
    if (!keepsPost) {
      // Source drops the POST at settlement: `clock data` lands without waiting for the slow POST.
      expect(await pendingData).toMatchObject({ clock: 0, settled: true });
      expect(settledAnswer).toBe(true);
      expect(f.holds(1, 0)).toBe(false);
    } else {
      // Source keeps the POST as module work: `clock data` applies answerSource first, then waits.
      const entered = await Promise.race([
        waitEntered.promise.then(() => 'waited-after-answer'),
        pendingData.then(() => 'returned-before-kept-post'),
      ]);
      expect(entered).toBe('waited-after-answer');
      expect(settledAnswer).toBe(true);
      expect(f.holds(1, 0)).toBe(true);
      expect(vm.runInContext('heldNamed({ clock: 0 })', f)).toEqual({
        clock: 0,
        held: 1,
        heldTargets: ['feed'],
      });
      f.inflight.delete(slowPost.promise);
      active = 0;
      f.requestsPending = 0;
      slowPost.resolve();
      expect(await pendingData).toMatchObject({ clock: 0, settled: true });
    }
  }
});
