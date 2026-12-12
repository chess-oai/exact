// Wasm web host `clock settle` timed-commit recheck (#3242):
// stopping at a timed commit before the initial motion end rechecks motion so a
// removed view stops at 100 ms rather than seeking past it to 200 ms, while a
// kept view still settles at 200 ms and requests started by earlier timers land
// before later timers fire.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { glueDeclarations } from './glue-fixture.mjs';

const AGENT = resolve(import.meta.dir, '../wasm/agent.js');

function makeClock(scenario) {
  let inflight = 0;
  const order = [];
  const host = {
    agentClock: 0,
    flowDue: scenario.timers[0]?.at ?? null,
    flowLanding: false,
    flowLoading: null,
    textflow: null,
    imageHold: null,
    mediaAttaching: new Set(),
    sizes: new Map(),
    packageViews: null,
    glidesSettled: null,
    scrollsSeen: null,
    wasm: {
      exact_answer_timer_due: () => 0,
      exact_sensor_inputs: () => 0,
      exact_requests_pending: () => (inflight > 0 ? 1 : 0),
      exact_advance(at, held) {
        host.agentClock = Math.max(host.agentClock, at);
        while (scenario.timers.length && scenario.timers[0].at <= host.agentClock) {
          const timer = scenario.timers.shift();
          order.push(`fire:${timer.at}`);
          timer.run({
            startRequest(label, ms) {
              inflight++;
              order.push(`req-start:${label}@${host.agentClock}`);
              setTimeout(() => {
                inflight--;
                order.push(`req-done:${label}@${host.agentClock}`);
              }, ms);
            },
          });
          host.flowDue = scenario.timers[0]?.at ?? null;
          if (held && inflight > 0) break;
        }
        host.flowDue = scenario.timers[0]?.at ?? null;
        return JSON.stringify({ ok: true });
      },
    },
  };
  const src = glueDeclarations(readFileSync(AGENT, 'utf8'), ['clock']);
  const runClock = new Function(
    'globalThis', 'host', 'ask', 'waiting', 'readOut', 'applyBatch', 'waitForInflight',
    'mediaAttached', 'pieces', 'presence', 'collections', 'gpuInPlay', 'settleGpu',
    'gpuPendingReply', 'settleCandidate', 'moduleReady', 'SETTLE_DEADLINE_MS', 'GLIDE_BOUND_MS',
    'HAS_PACKAGE_VIEWS',
    `${src}; return clock;`,
  )(
    { exact: {} },
    host,
    () => ({ holds: [] }),
    () => (inflight > 0 ? [1] : []),
    s => s,
    batch => ({ batch }),
    async (deadline) => {
      while (inflight > 0 && performance.now() < deadline) {
        await new Promise(r => setTimeout(r, 2));
      }
      return inflight === 0;
    },
    async () => true,
    { pending: () => null },
    { pending: () => false, live: { tracking: () => false } },
    { settle: () => {}, fireOwedScrolls: async () => null, owedScrolls: () => false },
    () => false,
    async () => [],
    () => ({}),
    () => scenario.motionEnd(host.agentClock),
    Promise.resolve(),
    5000,
    4000,
    false,
  );
  return { host, order, runClock };
}

test('wasm clock settle stops at 100 ms when a timer removes a 200 ms transitioning view (#3242)', async () => {
  let shown = true;
  const { order, runClock } = makeClock({
    motionEnd: now => (shown ? Math.max(now, 200) : now),
    timers: [{ at: 100, run: () => { shown = false; } }],
  });
  const reply = await runClock({ settle: true });
  expect(reply).toEqual({ clock: 100, settled: true });
  expect(order).toEqual(['fire:100']);
});

test('wasm clock settle finishes at 200 ms when the view stays and preserves request order across timers (#3242)', async () => {
  const { order, runClock } = makeClock({
    motionEnd: now => Math.max(now, 200),
    timers: [
      { at: 100, run: ({ startRequest }) => startRequest('first', 20) },
      { at: 150, run: ({ startRequest }) => startRequest('second', 5) },
    ],
  });
  const reply = await runClock({ settle: true });
  expect(reply).toEqual({ clock: 200, settled: true });
  expect(order).toEqual([
    'fire:100',
    'req-start:first@100',
    'req-done:first@100',
    'fire:150',
    'req-start:second@150',
    'req-done:second@150',
  ]);
});

test('wasm clock settle does not prematurely settle worlds on intermediate sensor frames before a timed commit (#3242)', async () => {
  let shown = true;
  const gpuCalls = [];
  const sensorTimes = [];
  const host = {
    agentClock: 0,
    flowDue: 100,
    flowLanding: false,
    flowLoading: null,
    textflow: null,
    imageHold: null,
    mediaAttaching: new Set(),
    sizes: new Map(),
    packageViews: null,
    glidesSettled: null,
    scrollsSeen: null,
    wasm: {
      exact_answer_timer_due: () => 0,
      exact_sensor_inputs: () => 1,
      exact_sensor_events: at => { sensorTimes.push(Math.round(at * 100) / 100); return '[]'; },
      exact_requests_pending: () => 0,
      exact_advance(at) {
        host.agentClock = Math.max(host.agentClock, at);
        if (host.flowDue != null && host.flowDue <= host.agentClock) {
          shown = false;
          host.flowDue = null;
        }
        return JSON.stringify({ ok: true });
      },
    },
  };
  const src = glueDeclarations(readFileSync(AGENT, 'utf8'), ['clock']);
  const runClock = new Function(
    'globalThis', 'host', 'ask', 'waiting', 'readOut', 'applyBatch', 'waitForInflight',
    'mediaAttached', 'pieces', 'presence', 'collections', 'gpuInPlay', 'settleGpu',
    'gpuPendingReply', 'settleCandidate', 'moduleReady', 'SETTLE_DEADLINE_MS', 'GLIDE_BOUND_MS',
    'HAS_PACKAGE_VIEWS',
    `${src}; return clock;`,
  )(
    { exact: { gpu: { sensors: () => {}, schedule: () => {}, clock: s => { gpuCalls.push([host.agentClock, s]); return {}; } } } },
    host,
    () => ({ holds: [] }),
    () => [],
    s => s,
    batch => ({ batch }),
    async () => true,
    async () => true,
    { pending: () => null },
    { pending: () => false, live: { tracking: () => false } },
    { settle: () => {}, fireOwedScrolls: async () => null, owedScrolls: () => false },
    () => false,
    async () => [],
    () => ({}),
    () => (shown ? Math.max(host.agentClock, 200) : host.agentClock),
    Promise.resolve(),
    5000,
    4000,
    false,
  );
  const reply = await runClock({ settle: true });
  expect(reply).toEqual({ clock: 100, settled: true });
  // Sensor frames stepped cleanly up to 100 ms, and `gpu.clock(true)` was never called before 100 ms.
  expect(sensorTimes.length).toBeGreaterThanOrEqual(6);
  expect(gpuCalls.filter(([t, settle]) => settle && t < 100)).toEqual([]);
});
