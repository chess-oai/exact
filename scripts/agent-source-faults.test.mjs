// Driver plumbing for `fail source` / `pass source`: launch specs, CLI fault requests,
// and arranged vs unarranged resource and mutation failure accounting (#2294 Phase 1).
import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { faultSpecOf } from '../host/web/faults.js';
import { main } from './agent.mjs';
import { failureMark, faultSpec, leadingFaultStep, runFaultStep, unarranged } from './agent-launch-facts.mjs';
import { faultRequest } from './agent-prefer.mjs';
import { sourceHoldRefusal } from './agent-test.mjs';
import { ROOT, contractTool } from './tools.mjs';

/** Runs `script`, a child that drives `runTests` on the authored tests in `file`, within 30 s. The Contract compiler
 * compiles `file` here first, so the child's deadline never includes a compiler rebuild waiting on Cargo. */
async function runDriver(script, app, file) {
  const { spawnSync } = await import('node:child_process');
  const compiler = contractTool({ targetDir: process.env.CARGO_TARGET_DIR });
  const compiled = spawnSync(compiler.cmd, [...compiler.pre, 'test', file, '--app', app], { cwd: ROOT, env: compiler.env, encoding: 'utf8' });
  expect(compiled.status, compiled.stderr).toBe(0);
  const r = spawnSync(process.execPath, [script], { encoding: 'utf8', timeout: 30_000 });
  expect(r.status, r.stdout + r.stderr).toBe(0);
  expect(r.stdout).toContain('ok');
}

test('faultRequest parses fail source and pass source CLI forms', () => {
  expect(faultRequest('fail', ['source', 'loadItems'])).toEqual({
    op: 'prefer',
    faults: { failSource: 'loadItems' },
  });
  expect(faultRequest('fail', ['source', 'loadItems', 'disk full'])).toEqual({
    op: 'prefer',
    faults: { failSource: 'loadItems', message: 'disk full' },
  });
  expect(faultRequest('fail', ['source', 'loadItems', 'times', '2'])).toEqual({
    op: 'prefer',
    faults: { failSource: 'loadItems', times: 2 },
  });
  expect(faultRequest('fail', ['source', 'loadItems', 'disk full', 'times', '3'])).toEqual({
    op: 'prefer',
    faults: { failSource: 'loadItems', message: 'disk full', times: 3 },
  });
  expect(faultRequest('pass', ['source', 'loadItems'])).toEqual({
    op: 'prefer',
    faults: { passSource: 'loadItems' },
  });
  expect(() => faultRequest('fail', ['source'])).toThrow(/fail source/);
  expect(() => faultRequest('fail', ['source', 'loadItems', 'times', '0'])).toThrow(/positive integer/);
  expect(() => faultRequest('pass', ['source'])).toThrow(/pass source/);
});

test('hold source and release source: drive ops, a native launch line, mid-test operations and the web refusal', async () => {
  expect(faultRequest('hold', ['source', 'feedWindow'])).toEqual({ op: 'prefer', faults: { holdSource: 'feedWindow' } });
  expect(faultRequest('release', ['source', 'feedWindow'])).toEqual({ op: 'prefer', faults: { releaseSource: 'feedWindow' } });
  for (const [op, args] of [['hold', ['source']], ['hold', ['source', 'feedWindow', 'times', '1']], ['release', ['source', 'a\tb']]]) {
    expect(() => faultRequest(op, args)).toThrow(`${op} source <name>`);
  }
  expect(() => faultRequest('hold', ['feedWindow'])).toThrow('hold fetch <url-prefix> [method <METHOD>] or hold source <name>');

  // Leading the steps, the hold is a launch fact: an armed `holdSource` entry, which only a native launch takes.
  const facts = {};
  expect(leadingFaultStep({ op: 'hold-source', source: 'feedWindow', line: 2 }, facts, new Map(), new Map(), () => {})).toBe(true);
  expect(facts.failFetch).toBe('feedWindow\t-\t-\t0\t1\t{"holdSource":true}\t0');
  expect(faultSpec(facts.failFetch, 'linux')).toBe(facts.failFetch);
  expect(() => faultSpec(facts.failFetch, 'web')).toThrow('fault entry kind `holdSource` is unavailable');
  // `release source` leads nothing: it is a step.
  expect(leadingFaultStep({ op: 'release-source', source: 'feedWindow', line: 3 }, facts, new Map(), new Map(), () => {})).toBe(false);

  // Later, each is one fault operation; a launch line already armed sends nothing, and a refusal fails the step.
  const sent = [];
  const s = { op: async (r) => (sent.push(r), r.faults.releaseSource === 'missing' ? { error: 'release source missing: no hold is armed for missing' } : { faults: [] }) };
  const run = (st, n) => runFaultStep(st, { s, n, leading: 1, beforeData: false, loaded: true, host: 'linux' });
  await run({ op: 'hold-source', source: 'feedWindow' }, 0);
  await run({ op: 'hold-source', source: 'feedWindow' }, 1);
  await run({ op: 'release-source', source: 'feedWindow' }, 2);
  await expect(run({ op: 'release-source', source: 'missing' }, 3)).rejects.toThrow('no hold is armed for missing');
  expect(sent).toEqual([
    { op: 'prefer', faults: { holdSource: 'feedWindow' } },
    { op: 'prefer', faults: { releaseSource: 'feedWindow' } },
    { op: 'prefer', faults: { releaseSource: 'missing' } },
  ]);

  // The web keeps no held result, so such a test fails at the step's line before it launches.
  const held = { name: 'held', steps: [{ op: 'clock', line: 2 }, { op: 'perf', line: 3, steps: [{ op: 'release-source', source: 'feedWindow', line: 4 }] }] };
  expect(sourceHoldRefusal(held, 'web')).toBe('line 4: release source is unavailable on the web: only the native runner keeps a held source\'s results; scope the test with `test "held" on macos, ios, linux, android, windows`');
  expect(sourceHoldRefusal({ name: 'lead', steps: [{ op: 'hold-source', source: 'feedWindow', line: 1 }] }, 'web')).toStartWith('line 1: hold source is unavailable on the web');
  for (const host of ['linux', 'macos', 'ios', 'android', 'windows']) expect(sourceHoldRefusal(held, host)).toBeNull();
  expect(sourceHoldRefusal({ name: 'plain', steps: [{ op: 'fail-source', source: 'feedWindow', line: 1 }] }, 'web')).toBeNull();
});

test('faultSpec validates and round-trips source fault payloads', () => {
  const line = faultSpecOf([{
    family: 'source',
    prefix: 'loadItems',
    message: 'disk full',
    times: 2,
    left: 1,
    hits: 1,
    failureHits: 1,
    armed: true,
  }]);
  expect(faultSpec(line)).toBe(line);
  const minimal = faultSpecOf([{
    family: 'source',
    prefix: 'saveItem',
    times: null,
    left: null,
    hits: 0,
    failureHits: 0,
    armed: true,
  }]);
  expect(faultSpec(minimal)).toBe(minimal);
  expect(() => faultSpec('loadItems\t-\t-\t0\t1\t{"source":true,"message":123}')).toThrow(/message must be a string/);
});

test('unarranged treats arranged resource and mutation source faults as arranged without masking unrelated failures', async () => {
  const markOf = state => failureMark({ state: async () => state, op: async () => ({ next: 0 }) });
  const before = await markOf({ faults: [], failed: {}, mutationFailures: {} });

  const afterArranged = await markOf({
    faults: [
      { family: 'source', prefix: 'loadItems', message: 'boom', hits: 1, failureHits: 1, armed: true },
      { family: 'source', prefix: 'saveItem', message: 'read only', hits: 1, failureHits: 1, armed: true },
    ],
    failed: { items: 'boom' },
    mutationFailures: { save: { code: 'error', message: 'read only' } },
  });
  expect(unarranged(before, afterArranged)).toEqual([]);

  // An unrelated mutation failure with a different message or code is NOT masked by an armed source fault.
  const afterUnrelated = await markOf({
    faults: [{ family: 'source', prefix: 'saveItem', message: 'read only', hits: 1, failureHits: 1, armed: true }],
    failed: {},
    mutationFailures: {
      save: { code: 'error', message: 'read only' },
      other: { code: 'storage', message: 'quota exceeded' },
    },
  });
  expect(unarranged(before, afterUnrelated)).toEqual(['send other failed (storage: quota exceeded)']);

  // A source fault that did NOT fire (`failureHits === 0`) does NOT excuse a failure.
  const afterUnfired = await markOf({
    faults: [{ family: 'source', prefix: 'saveItem', message: 'read only', hits: 0, failureHits: 0, armed: true }],
    failed: {},
    mutationFailures: { save: { code: 'error', message: 'read only' } },
  });
  expect(unarranged(before, afterUnfired)).toEqual(['send save failed (error: read only)']);
  const ops = [], hold = { prefix: 'feed', hits: 1, failureHits: 0 };
  const spent = { family: '•••', prefix: 'feed', hits: 1, failureHits: 1 };
  const faults = [{ prefix: 'feed', hits: 1, failureHits: 1 }, { ...hold, family: 'holdSource' }, spent, { ...hold, family: '•••' }];
  const mark = await failureMark({ state: async () => ({ faults, failed: { items: 'net' }, mutationFailures: {} }), op: async (r) => (ops.push(r.op), { next: 0 }) });
  const released = await markOf({ faults: [spent], failures: { items: { count: 1 } }, failed: {}, mutationFailures: {} });
  expect([unarranged(before, mark), ops, unarranged(mark, released)]).toEqual([[], ['logs'], ['resource items was refused once']]);
  const proto = await markOf({ faults: [{ prefix: 'toString', hits: 1, failureHits: 1 }], failures: { items: { count: 1 } }, failed: { items: 'net' }, mutationFailures: {} });
  expect(unarranged(before, proto)).toEqual([]);
  const namedToString = await markOf({ faults: [], failures: { toString: { count: 1 } }, failed: { toString: 'boom' }, mutationFailures: {} });
  expect(unarranged(before, namedToString)).toEqual(['resource toString was refused once (boom)']);
  // A holdSource entry without `failureHits` still counts 0 failures, so it never masks an unrelated refusal.
  const holdOnly = await markOf({ faults: [{ family: 'holdSource', prefix: 'feed', hits: 2, armed: true }], failures: { other: { count: 1 } }, failed: { other: 'net' }, mutationFailures: {} });
  expect(unarranged(before, holdOnly)).toEqual(['resource other was refused once (net)']);
});

test('a refusal the runner counts as arranged is the test\'s; the rest of the window\'s are named (LLP 1103 D5a, LLP 1146 D4)', async () => {
  const markOf = (state) => failureMark({ state: async () => ({ failed: {}, mutationFailures: {}, ...state }), op: async () => ({ next: 0 }) });
  const before = await markOf({ faults: [] });
  // A release published two kept failures where no fault fired: a child's, which a fault made, and window's, which none did.
  const failures = { 'item#fc62': { count: 1, arranged: 1 }, window: { count: 1 } };
  const released = await markOf({ faults: [], failures, failed: { 'item#fc62': 'arranged', window: 'window 4 is broken' } });
  expect(released.failures).toEqual({ 'item#fc62': 0, window: 1 });
  expect(unarranged(before, released)).toEqual(['resource window was refused once (window 4 is broken)']);
});

test('native runTests reload after release source relaunches without the launch hold', async () => {
  const { mkdtempSync, rmSync, writeFileSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { resolve } = await import('node:path');
  const { fileURLToPath } = await import('node:url');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-native-reload-released-'));
  const script = resolve(dir, 'check.mjs');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource w = feedWindow() as shape number transient\n  view\n    text "hi"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "release then reload"\n  hold source feedWindow\n  release source feedWindow\n  reload\n');
  writeFileSync(
    script,
    `
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as agent from ${JSON.stringify(fileURLToPath(new URL('./agent.mjs', import.meta.url)))};
    import { launchFacts } from ${JSON.stringify(fileURLToPath(new URL('./agent-launch-facts.mjs', import.meta.url)))};
    const opened = [];
    mock.module(${JSON.stringify(fileURLToPath(new URL('./agent.mjs', import.meta.url)))}, () => ({
      ...agent,
      open: async (opts) => {
        const validated = launchFacts({ failFetch: opts.failFetch, env: opts.env }, opts.host);
        opened.push({ failFetch: validated.failFetch, env: opts.env.EXACT_AGENT_FAIL_FETCH });
        // As the runner reports it: no \`faults\` once the table is empty.
        let table = validated.failFetch ? [{ prefix: 'feedWindow', family: 'holdSource', times: null, left: null, hits: 0, armed: true, failureHits: 0 }] : [];
        return {
          host: opts.host,
          session: 'main',
          now: 0,
          op: async (r) => (r.faults?.releaseSource ? (table = [], { faults: [] }) : { clock: 0, lines: [] }),
          clock: async () => ({ clock: 0, settled: true }),
          state: async () => ({ mutationRequests: 0, slots: {}, pending: [], failed: {}, ...(table.length ? { faults: table } : {}) }),
          logs: async () => ({ lines: [] }),
          close: async () => {},
        };
      },
    }));
    const { runTests } = await import(${JSON.stringify(fileURLToPath(new URL('./agent-test.mjs', import.meta.url)))});
    const env = { EXACT_AGENT_FAIL_FETCH: 'feedWindow\\t-\\t-\\t0\\t1\\t{"holdSource":true}\\t0' };
    const r = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(resolve(dir, 'app.test.contract'))}, env });
    assert.equal(r.failed, 0, JSON.stringify(r));
    assert.deepEqual(opened.map((o) => o.failFetch), [env.EXACT_AGENT_FAIL_FETCH, undefined]);
    assert.equal(opened[1].env, '');
    console.log('ok');
  `,
  );
  try {
    await runDriver(script, dir, resolve(dir, 'app.test.contract'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 600_000);

test('a web run whose only test holds a source reports its refusal without asking for a backend or a server', async () => {
  const { mkdtempSync, rmSync, writeFileSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { resolve } = await import('node:path');
  const { fileURLToPath } = await import('node:url');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-web-hold-preflight-'));
  const script = resolve(dir, 'check.mjs');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource w = feedWindow() as shape number transient\n  view\n    text "hi"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "held"\n  hold source feedWindow\n');
  const origins = fileURLToPath(new URL('./agent-origins.mjs', import.meta.url));
  const server = fileURLToPath(new URL('./app-server.mjs', import.meta.url));
  const clock = fileURLToPath(new URL('./agent-backend-clock.mjs', import.meta.url));
  writeFileSync(
    script,
    `
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as origins from ${JSON.stringify(origins)};
    import * as server from ${JSON.stringify(server)};
    import * as clock from ${JSON.stringify(clock)};
    // Each way a run reaches a backend or a server throws, as for an app whose server is down and app.ts unbuilt.
    const refuse = (what) => () => { throw new Error(what); };
    mock.module(${JSON.stringify(origins)}, () => ({ ...origins, backendPreflight: refuse('no backend') }));
    mock.module(${JSON.stringify(server)}, () => ({ ...server, requestServer: refuse('build the app before discovering its server') }));
    mock.module(${JSON.stringify(clock)}, () => ({ ...clock, backendHead: refuse('no head'), backendClock: refuse('no clock') }));
    const { runTests } = await import(${JSON.stringify(fileURLToPath(new URL('./agent-test.mjs', import.meta.url)))});
    const r = await runTests({ host: 'web', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(resolve(dir, 'app.test.contract'))} });
    assert.equal(r.results.length, 1);
    assert.match(r.results[0].failures[0], /^held: line 2: hold source is unavailable on the web/);
    console.log('ok');
  `,
  );
  try {
    await runDriver(script, dir, resolve(dir, 'app.test.contract'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 600_000);

test('native runTests reload carries an armed holdSource entry and its hit count', async () => {
  const { mkdtempSync, rmSync, writeFileSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { resolve } = await import('node:path');
  const { fileURLToPath } = await import('node:url');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-native-reload-hold-'));
  const script = resolve(dir, 'check.mjs');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "reload keeps holdSource"\n  reload\n');
  writeFileSync(
    script,
    `
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as agent from ${JSON.stringify(fileURLToPath(new URL('./agent.mjs', import.meta.url)))};
    import { launchFacts } from ${JSON.stringify(fileURLToPath(new URL('./agent-launch-facts.mjs', import.meta.url)))};
    const opened = [];
    const held = { prefix: 'feedWindow', family: 'holdSource', times: null, left: null, hits: 3, armed: true, failureHits: 0 };
    mock.module(${JSON.stringify(fileURLToPath(new URL('./agent.mjs', import.meta.url)))}, () => ({
      ...agent,
      open: async (opts) => {
        const validated = launchFacts({ failFetch: opts.failFetch }, opts.host);
        opened.push({ host: opts.host, failFetch: validated.failFetch });
        return {
          host: opts.host,
          session: 'main',
          now: 0,
          op: async () => ({ clock: 0, lines: [] }),
          clock: async () => ({ clock: 0, settled: true }),
          state: async () => ({ mutationRequests: 0, slots: {}, pending: [], failed: {}, faults: [held] }),
          logs: async () => ({ lines: [] }),
          close: async () => {},
        };
      },
    }));
    const { runTests } = await import(${JSON.stringify(fileURLToPath(new URL('./agent-test.mjs', import.meta.url)))});
    const r = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(resolve(dir, 'app.test.contract'))} });
    assert.equal(r.failed, 0, JSON.stringify(r));
    assert.deepEqual(opened, [
      { host: 'linux', failFetch: undefined },
      { host: 'linux', failFetch: 'feedWindow\\t-\\t-\\t3\\t1\\t{"holdSource":true}\\t0' },
    ]);
    console.log('ok');
  `,
  );
  try {
    await runDriver(script, dir, resolve(dir, 'app.test.contract'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 600_000);

test('CLI fault operations unwrap quoted prefixes and multi-word source messages (#3904)', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-fault-quotes-'));
  const warnings = [], requests = [];
  const origWarn = console.warn, origLog = console.log;
  console.warn = msg => warnings.push(String(msg));
  console.log = () => {};
  try {
    mkdirSync(join(dir, '.exact'), { recursive: true });
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'Fault Quotes', app: { id: 'com.exact.fault-quotes', name: 'Fault Quotes' } }));
    writeFileSync(join(dir, 'app.ts'), "export const grants = 'net.fetch loopback';\n");
    writeFileSync(join(dir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(dir, 'app.ts')]], types: [] }));
    const injected = {
      driveServer: async () => null,
      resolveDevice: () => 'fixture',
      exclusiveNativeStore: async (_, launch) => launch(),
      open: async () => ({
        close: async () => {},
        op: async req => {
          if (req?.faults) requests.push(req.faults);
          return {};
        },
      }),
    };
    const code = await main(
      [
        'macos',
        '--app',
        dir,
        '--storage',
        'fault-quotes',
        '--json',
        'hold fetch http://127.0.0.1:4123/raw',
        'hold fetch "http://127.0.0.1:4123"',
        "release fetch 'http://127.0.0.1:4123' method post",
        'fail fetch "http://127.0.0.1:4123/items" times 2',
        'pass fetch "http://127.0.0.1:4123/items"',
        'fail source loadItems "disk full" times 3',
        'hold source "loadItems"',
        'release source "loadItems"',
        'pass source "loadItems"',
      ],
      injected,
    );
    expect(code).toBe(0);
    expect(warnings).toEqual([]);
    expect(requests).toEqual([
      { hold: 'http://127.0.0.1:4123/raw' },
      { hold: 'http://127.0.0.1:4123' },
      { release: 'http://127.0.0.1:4123', method: 'POST' },
      { fail: 'http://127.0.0.1:4123/items', times: 2 },
      { pass: 'http://127.0.0.1:4123/items' },
      { failSource: 'loadItems', message: 'disk full', times: 3 },
      { holdSource: 'loadItems' },
      { releaseSource: 'loadItems' },
      { passSource: 'loadItems' },
    ]);
    await expect(main(['macos', '--app', dir, '--storage', 'fault-quotes', '--json', 'hold fetch ""'], injected)).rejects.toThrow(/hold fetch/);
  } finally {
    console.warn = origWarn;
    console.log = origLog;
    rmSync(dir, { recursive: true, force: true });
  }
});
