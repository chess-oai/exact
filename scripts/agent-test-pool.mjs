// Bounded parallel worker scheduling for `test web` (`runTests` and multi-file `agent.mjs` runs).
import { availableParallelism, cpus } from 'node:os';

/** Parse and validate a positive integer worker count (`--jobs`, `--workers`, `EXACT_TEST_JOBS`). */
export function parseWorkerCount(raw, label) {
  const text = String(raw ?? '').trim();
  const n = Number(text);
  if (!text || !Number.isInteger(n) || n < 1) {
    throw new Error(`${label} ${JSON.stringify(raw)}: expected a positive integer (1 or more)`);
  }
  return n;
}

/** Default parallel worker count for web tests: bounded to 4 so local runs stay fast without starving Chromium. */
export function defaultWebWorkers() {
  const count = typeof availableParallelism === 'function' ? availableParallelism() : cpus().length;
  return Math.min(Math.max(1, count || 1), 4);
}

/** Resolve the requested worker count from CLI flags or environment, validating consistency. */
export function requestedTestWorkers({ jobs, workers, env = process.env } = {}) {
  const j = jobs !== undefined ? parseWorkerCount(jobs, '--jobs') : null;
  const w = workers !== undefined ? parseWorkerCount(workers, '--workers') : null;
  if (j !== null && w !== null && j !== w) {
    throw new Error(`--jobs ${j} and --workers ${w} disagree; pass one or matching values`);
  }
  if (j !== null) return j;
  if (w !== null) return w;
  const envRaw = env?.EXACT_TEST_JOBS ?? env?.EXACT_TEST_WORKERS;
  if (envRaw !== undefined && String(envRaw).trim() !== '') {
    return parseWorkerCount(envRaw, env?.EXACT_TEST_JOBS !== undefined ? 'EXACT_TEST_JOBS' : 'EXACT_TEST_WORKERS');
  }
  return defaultWebWorkers();
}

/** Whether a Chrome web test run can use the shared BrowserContext pool safely. */
export function canUseWebPool({ host, browser = 'chrome', elsewhere = false, atStep = null, atEnd = null, env = process.env } = {}) {
  return host === 'web'
    && browser === 'chrome'
    && !elsewhere
    && !atStep
    && !atEnd
    && env?.EXACT_AGENT_NO_POOL !== '1'
    && env?.EXACT_AGENT_HEADED !== '1';
}

/** Effective concurrency for `runTests`: falls back to 1 whenever serial execution is required. */
export function resolveTestWorkers({
  host,
  browser = 'chrome',
  jobs,
  workers,
  env = process.env,
  activeCount = 0,
  running = null,
  hasSharedServer = false,
  sharedCount = 0,
  reseeded = 0,
  fixedPort = null,
  elsewhere = false,
  atStep = null,
  atEnd = null,
  replayShots = null,
  replayLaunch = null,
} = {}) {
  const requested = requestedTestWorkers({ jobs, workers, env });
  if (
    host !== 'web'
    || browser !== 'chrome'
    || activeCount <= 1
    || running != null
    || hasSharedServer
    || sharedCount > 0
    || reseeded > 0
    || fixedPort != null
    || elsewhere
    || atStep != null
    || atEnd != null
    || replayShots != null
    || replayLaunch != null
    || env?.EXACT_AGENT_HEADED === '1'
  ) {
    return 1;
  }
  return Math.min(requested, activeCount);
}

/** Async semaphore capping total concurrent active browser tests across multi-file runs. */
export function createSlotGate(limit) {
  let active = 0;
  const waiters = [];
  const acquire = () => {
    if (active < limit) {
      active++;
      return Promise.resolve();
    }
    return new Promise((resolve) => waiters.push(resolve));
  };
  const release = () => {
    const next = waiters.shift();
    if (next) next();
    else active = Math.max(0, active - 1);
  };
  return {
    limit,
    async run(fn) {
      await acquire();
      try { return await fn(); }
      finally { release(); }
    },
  };
}

/**
 * Run `items` through `runItem(item, pos)` with up to `workers` concurrent executions while emitting
 * every result through `onResult` in strict input order (`0 .. items.length - 1`).
 */
export async function runOrderedPool(items, workers, runItem, { onResult, shouldStop = () => false, gate = null } = {}) {
  if (workers <= 1) {
    for (let i = 0; i < items.length; i++) {
      if (shouldStop()) break;
      const result = gate ? await gate.run(() => runItem(items[i], i)) : await runItem(items[i], i);
      if (result !== undefined) onResult(result);
    }
    return;
  }
  const slots = new Array(items.length);
  let nextEmit = 0;
  let cursor = 0;
  let fatal = null;
  const flush = () => {
    while (nextEmit < slots.length && slots[nextEmit] !== undefined) {
      const value = slots[nextEmit++];
      if (value !== null) onResult(value);
    }
  };
  const runWorker = async () => {
    while (fatal === null) {
      const pos = cursor++;
      if (pos >= items.length) return;
      try {
        const execute = () => runItem(items[pos], pos);
        const result = gate ? await gate.run(execute) : await execute();
        slots[pos] = result === undefined ? null : result;
        if (fatal === null) flush();
      } catch (error) {
        fatal ??= error;
        return;
      }
    }
  };
  const count = Math.min(workers, items.length);
  await Promise.all(Array.from({ length: count }, () => runWorker()));
  if (fatal !== null) throw fatal;
  flush();
}
