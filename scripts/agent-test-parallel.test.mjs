// Automated tests for #3708: sound web build reuse between `test web` runs and bounded parallel
// browser workers with per-test BrowserContext isolation and deterministic output order.
import { afterAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from '../game/new.mjs';
import { engineTests } from './coverage.mjs';
import { resolveApp } from './app.mjs';
import { parseFlags } from './agent-launch.mjs';
import { canUseWebPool, parseWorkerCount, requestedTestWorkers, resolveTestWorkers, runOrderedPool } from './agent-test-pool.mjs';
import { webReuseDir } from './web-build-reuse.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const engineTest = await engineTests(['chromium']);
const scratches = [];
const scratch = (prefix) => {
  const dir = mkdtempSync(resolve(tmpdir(), prefix));
  scratches.push(dir);
  return dir;
};
afterAll(() => {
  for (const dir of scratches) rmSync(dir, { recursive: true, force: true });
});

function makeWebFixtureApp(parent, name = 'parallel-fixture') {
  const dir = resolve(parent, name);
  createApp(dir, { name: 'Parallel Fixture', bundleId: `dev.exact.${name.replace(/[^a-z0-9]/g, '')}` });
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  manifest.strings = { base: 'en' };
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest, null, 2) + '\n');
  mkdirSync(resolve(dir, 'strings'), { recursive: true });
  writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify({ hello: 'Hello v1' }) + '\n');
  writeFileSync(resolve(dir, 'banner.contract'), `component Banner
  props
    label: string
  view
    text label testId="banner"
`);
  writeFileSync(resolve(dir, 'app.contract'), `use Banner from "./banner.contract"

shape Greeting
  msg: string

component App
  state count = 0
  state note = ""
  state persisted = "" persist
  resource greeting = hello() as shape Greeting

  action inc
    count = count + 1
  action edit(v: string)
    note = v
  action save
    persisted = note

  view
    column padding=16 gap=8
      Banner(label = "v1")
      text t("hello") testId="localized"
      text count.toString() testId="count"
      text persisted testId="saved"
      text greeting.msg testId="msg"
      input testId="field" value=note input=edit
      button testId="inc" press=inc
        text "Inc"
      button testId="save" press=save
        text "Save"
`);
  writeFileSync(resolve(dir, 'app.ts'), `export const grants = "net.fetch https://parallel.example";
export async function answer(source: string) {
  if (source === "hello") {
    const res = await fetch("https://parallel.example/api/hello");
    const data = await res.json() as { msg: string };
    return { msg: "ts-v1:" + data.msg };
  }
  throw new Error("unknown source: " + source);
}
`);
  return dir;
}

function runExact(dir, args, extraEnv = {}) {
  const env = { ...process.env, EXACT: ROOT, EXACT_FEEDBACK: '0', ...extraEnv };
  if (!('EXACT_NO_CACHE' in extraEnv)) delete env.EXACT_NO_CACHE;
  if (!('EXACT_TEST_JOBS' in extraEnv)) delete env.EXACT_TEST_JOBS;
  if (!('EXACT_TEST_WORKERS' in extraEnv)) delete env.EXACT_TEST_WORKERS;
  return spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), ...args], {
    cwd: dir,
    encoding: 'utf8',
    env,
    timeout: 180_000,
  });
}

test('worker count parsing, CLI flags, serial fallbacks, and deterministic ordered pool', async () => {
  expect(parseWorkerCount('4', '--jobs')).toBe(4);
  expect(() => parseWorkerCount('0', '--jobs')).toThrow(/positive integer/);
  expect(() => parseWorkerCount('-1', '--workers')).toThrow(/positive integer/);
  expect(() => parseWorkerCount('abc', '--jobs')).toThrow(/positive integer/);
  expect(() => parseWorkerCount('2.5', '--jobs')).toThrow(/positive integer/);

  expect(requestedTestWorkers({ jobs: '3', env: {} })).toBe(3);
  expect(requestedTestWorkers({ workers: '2', env: {} })).toBe(2);
  expect(requestedTestWorkers({ jobs: '2', workers: '2', env: {} })).toBe(2);
  expect(() => requestedTestWorkers({ jobs: '2', workers: '4', env: {} })).toThrow(/disagree/);
  expect(requestedTestWorkers({ env: { EXACT_TEST_JOBS: '3' } })).toBe(3);

  const parsed = parseFlags(['web', '--test', 'a.test.contract', '--test', 'b.test.contract', '--jobs', '3', '--no-cache']);
  expect(parsed.flags.test).toBe('a.test.contract');
  expect(parsed.flags.tests).toEqual(['a.test.contract', 'b.test.contract']);
  expect(parsed.flags.jobs).toBe('3');
  expect(parsed.flags.noCache).toBe(true);

  const base = { host: 'web', browser: 'chrome', jobs: 4, env: {}, activeCount: 8 };
  expect(resolveTestWorkers(base)).toBe(4);
  expect(resolveTestWorkers({ ...base, activeCount: 2 })).toBe(2);
  expect(resolveTestWorkers({ ...base, activeCount: 1 })).toBe(1);
  expect(resolveTestWorkers({ ...base, host: 'ios' })).toBe(1);
  expect(resolveTestWorkers({ ...base, browser: 'firefox' })).toBe(1);
  expect(resolveTestWorkers({ ...base, running: {} })).toBe(1);
  expect(resolveTestWorkers({ ...base, hasSharedServer: true })).toBe(1);
  expect(resolveTestWorkers({ ...base, sharedCount: 1 })).toBe(1);
  expect(resolveTestWorkers({ ...base, reseeded: 1 })).toBe(1);
  expect(resolveTestWorkers({ ...base, fixedPort: 8765 })).toBe(1);
  expect(resolveTestWorkers({ ...base, elsewhere: true })).toBe(1);
  expect(resolveTestWorkers({ ...base, atStep: () => {} })).toBe(1);
  expect(resolveTestWorkers({ ...base, atEnd: () => {} })).toBe(1);
  expect(resolveTestWorkers({ ...base, replayShots: '/tmp/x' })).toBe(1);
  expect(resolveTestWorkers({ ...base, env: { EXACT_AGENT_HEADED: '1' } })).toBe(1);

  expect(canUseWebPool({ host: 'web', browser: 'chrome', env: {} })).toBe(true);
  expect(canUseWebPool({ host: 'web', browser: 'chrome', atEnd: () => {}, env: {} })).toBe(false);
  expect(canUseWebPool({ host: 'web', browser: 'chrome', elsewhere: true, env: {} })).toBe(false);
  expect(canUseWebPool({ host: 'web', browser: 'chrome', env: { EXACT_AGENT_NO_POOL: '1' } })).toBe(false);

  // Later items finish much faster than earlier items, yet results emit strictly in input order.
  const emitted = [];
  let inFlight = 0, maxInFlight = 0;
  await runOrderedPool([60, 10, 40, 5, 30, 1], 3, async (delay, idx) => {
    inFlight++;
    maxInFlight = Math.max(maxInFlight, inFlight);
    await new Promise((r) => setTimeout(r, delay));
    inFlight--;
    return `item-${idx}`;
  }, { onResult: (v) => emitted.push(v) });
  expect(maxInFlight).toBe(3);
  expect(emitted).toEqual(['item-0', 'item-1', 'item-2', 'item-3', 'item-4', 'item-5']);
});

engineTest.chromium('test web reuses unchanged build and invalidates immediately on .contract, imported .contract, app.json, app.ts, strings, corruption, and no-cache', () => {
  const parent = scratch('exact-web-cache-');
  const dir = makeWebFixtureApp(parent, 'cache-app');
  const testFile = resolve(dir, 'app.test.contract');
  const writeTest = ({ banner, localized, msg }) => writeFileSync(testFile, `test "check-build"
  answer fetch "https://parallel.example/api/hello" with 200 {"msg":"ok"}
  expect text "banner" == "${banner}"
  expect text "localized" == "${localized}"
  expect text "msg" == "${msg}"
`);

  writeTest({ banner: 'v1', localized: 'Hello v1', msg: 'ts-v1:ok' });
  const app = resolveApp(dir);
  const artifact = resolve(webReuseDir(app), 'current/artifact.json');

  // 1. Cold run builds and publishes into web-reuse cache.
  const cold = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(cold.status, cold.stdout + cold.stderr).toBe(0);
  expect(cold.stderr).toContain(', built');
  expect(existsSync(artifact)).toBe(true);
  const firstStamp = statSync(artifact).mtimeMs;

  // 2. Unchanged second run skips the web build completely.
  const warm = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(warm.status, warm.stdout + warm.stderr).toBe(0);
  expect(warm.stderr).not.toContain(', built');
  expect(statSync(artifact).mtimeMs).toBe(firstStamp);

  // 3. Editing only the test file still reuses the cached web build.
  writeFileSync(testFile, `${readFileSync(testFile, 'utf8')}\ntest "second"\n  answer fetch "https://parallel.example/api/hello" with 200 {"msg":"two"}\n  expect text "msg" == "ts-v1:two"\n`);
  const testOnly = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(testOnly.status, testOnly.stdout + testOnly.stderr).toBe(0);
  expect(testOnly.stderr).not.toContain(', built');
  expect(testOnly.stdout).toContain('2 passed, 0 failed');

  // 4. Editing app.contract invalidates immediately.
  writeFileSync(resolve(dir, 'app.contract'), readFileSync(resolve(dir, 'app.contract'), 'utf8').replace('Banner(label = "v1")', 'Banner(label = "v2")'));
  writeTest({ banner: 'v2', localized: 'Hello v1', msg: 'ts-v1:ok' });
  const afterContract = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterContract.status, afterContract.stdout + afterContract.stderr).toBe(0);
  expect(afterContract.stderr).toContain(', built');

  // 5. Editing transitive imported banner.contract invalidates immediately.
  writeFileSync(resolve(dir, 'banner.contract'), `component Banner
  props
    label: string
  view
    text "imported:" + label testId="banner"
`);
  writeTest({ banner: 'imported:v2', localized: 'Hello v1', msg: 'ts-v1:ok' });
  const afterImport = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterImport.status, afterImport.stdout + afterImport.stderr).toBe(0);
  expect(afterImport.stderr).toContain(', built');

  // 6. Editing app.ts invalidates immediately.
  writeFileSync(resolve(dir, 'app.ts'), readFileSync(resolve(dir, 'app.ts'), 'utf8').replace('ts-v1:', 'ts-v2:'));
  writeTest({ banner: 'imported:v2', localized: 'Hello v1', msg: 'ts-v2:ok' });
  const afterTs = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterTs.status, afterTs.stdout + afterTs.stderr).toBe(0);
  expect(afterTs.stderr).toContain(', built');

  // 7. Editing strings/en.json even with unchanged mtime invalidates immediately.
  const stringsPath = resolve(dir, 'strings/en.json');
  const oldStat = statSync(stringsPath);
  writeFileSync(stringsPath, JSON.stringify({ hello: 'Hello v2' }) + '\n');
  utimesSync(stringsPath, oldStat.atime, oldStat.mtime);
  writeTest({ banner: 'imported:v2', localized: 'Hello v2', msg: 'ts-v2:ok' });
  const afterStrings = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterStrings.status, afterStrings.stdout + afterStrings.stderr).toBe(0);
  expect(afterStrings.stderr).toContain(', built');

  // 8. Editing app.json invalidates immediately.
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  manifest.app.name = 'Parallel Fixture Renamed';
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest, null, 2) + '\n');
  const afterManifest = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterManifest.status, afterManifest.stdout + afterManifest.stderr).toBe(0);
  expect(afterManifest.stderr).toContain(', built');

  // 9. EXACT_NO_CACHE=1 and --no-cache force a clean rebuild on unchanged sources.
  const noCacheEnv = runExact(dir, ['test', 'web', 'app.test.contract'], { EXACT_NO_CACHE: '1' });
  expect(noCacheEnv.status, noCacheEnv.stdout + noCacheEnv.stderr).toBe(0);
  expect(noCacheEnv.stderr).toContain(', built');
  const noCacheFlag = runExact(dir, ['test', 'web', 'app.test.contract', '--no-cache']);
  expect(noCacheFlag.status, noCacheFlag.stdout + noCacheFlag.stderr).toBe(0);
  expect(noCacheFlag.stderr).toContain(', built');

  // 10. Corrupting a cached output file forces a clean rebuild rather than serving corrupt bytes.
  const cachedIndex = resolve(webReuseDir(app), 'current/files/index.html');
  writeFileSync(cachedIndex, 'corrupted');
  const afterCorrupt = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(afterCorrupt.status, afterCorrupt.stdout + afterCorrupt.stderr).toBe(0);
  expect(afterCorrupt.stderr).toContain(', built');

  // 11. A failing test after a fresh build still preserves the valid build cache for the next rerun.
  writeFileSync(resolve(dir, 'app.contract'), readFileSync(resolve(dir, 'app.contract'), 'utf8').replace('Banner(label = "v2")', 'Banner(label = "v3")'));
  writeTest({ banner: 'WRONG', localized: 'Hello v2', msg: 'ts-v2:ok' });
  const failedRun = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(failedRun.status).toBe(1);
  expect(failedRun.stderr).toContain(', built');
  writeTest({ banner: 'imported:v3', localized: 'Hello v2', msg: 'ts-v2:ok' });
  const fixedRerun = runExact(dir, ['test', 'web', 'app.test.contract']);
  expect(fixedRerun.status, fixedRerun.stdout + fixedRerun.stderr).toBe(0);
  expect(fixedRerun.stderr).not.toContain(', built');
}, 180_000);

engineTest.chromium('parallel workers isolate storage, fetch answers and reloads, preserve deterministic text and --json order, handle failures, and match --jobs 1', () => {
  const parent = scratch('exact-web-parallel-');
  const dir = makeWebFixtureApp(parent, 'pool-app');
  const testCase = (i, fail = false) => `test "case-${String(i).padStart(2, '0')}"
  answer fetch "https://parallel.example/api/hello" with 200 {"msg":"m-${i}"}
  expect text "msg" == "ts-v1:m-${i}"
  expect text "saved" == ""
  tap "inc"
  type "field" "persisted-${i}"
  tap "save"
  clock settle
  ${i <= 2 ? 'clock +100\n  reload\n  ' : ''}expect text "saved" == "${fail ? 'intentionally-wrong' : `persisted-${i}`}"
  reload
  expect text "saved" == "persisted-${i}"
`;

  // 8 concurrent passing tests mutating persisted storage and distinct fetch answers.
  const passFile = resolve(dir, 'app.test.contract');
  writeFileSync(passFile, Array.from({ length: 8 }, (_, i) => testCase(i + 1)).join('\n'));
  const expectedNames = Array.from({ length: 8 }, (_, i) => `case-${String(i + 1).padStart(2, '0')}`);
  const expectedLines = [...expectedNames.map((n) => `test "${n}": ok`), '8 passed, 0 failed'];

  const par4 = runExact(dir, ['test', 'web', 'app.test.contract', '--jobs', '4']);
  expect(par4.status, par4.stdout + par4.stderr).toBe(0);
  expect(par4.stdout.trim().split('\n')).toEqual(expectedLines);

  // --workers alias and --jobs 1 serial parity produce byte-identical stdout.
  const workers4 = runExact(dir, ['test', 'web', 'app.test.contract', '--workers', '4']);
  expect(workers4.status, workers4.stdout + workers4.stderr).toBe(0);
  expect(workers4.stdout).toBe(par4.stdout);

  const serial1 = runExact(dir, ['test', 'web', 'app.test.contract', '--jobs', '1']);
  expect(serial1.status, serial1.stdout + serial1.stderr).toBe(0);
  expect(serial1.stdout).toBe(par4.stdout);

  // --json reports deterministic schema in exact file order.
  const jsonOk = runExact(dir, ['test', 'web', 'app.test.contract', '--jobs', '4', '--json']);
  expect(jsonOk.status, jsonOk.stdout + jsonOk.stderr).toBe(0);
  const parsedOk = JSON.parse(jsonOk.stdout.trim());
  expect(parsedOk.passed).toBe(8);
  expect(parsedOk.failed).toBe(0);
  expect(parsedOk.skipped).toBe(0);
  expect(parsedOk.results.map((r) => r.name)).toEqual(expectedNames);
  expect(parsedOk.results.map((r) => r.index)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);

  // Failures in the middle of a parallel run report deterministically and exit 1.
  const failFile = resolve(dir, 'failing.test.contract');
  writeFileSync(failFile, Array.from({ length: 8 }, (_, i) => testCase(i + 1, i === 2 || i === 5)).join('\n'));
  const parFail = runExact(dir, ['test', 'web', 'failing.test.contract', '--jobs', '4']);
  expect(parFail.status).toBe(1);
  expect(parFail.stdout.trim().split('\n')).toEqual([
    'test "case-01": ok',
    'test "case-02": ok',
    'test "case-03": FAIL',
    'test "case-04": ok',
    'test "case-05": ok',
    'test "case-06": FAIL',
    'test "case-07": ok',
    'test "case-08": ok',
    '6 passed, 2 failed',
  ]);
  expect(parFail.stderr).toContain('case-03:');
  expect(parFail.stderr).toContain('case-06:');

  const jsonFail = runExact(dir, ['test', 'web', 'failing.test.contract', '--jobs', '4', '--json']);
  expect(jsonFail.status).toBe(1);
  const parsedFail = JSON.parse(jsonFail.stdout.trim());
  expect([parsedFail.passed, parsedFail.failed]).toEqual([6, 2]);
  expect(parsedFail.results.map((r) => r.name)).toEqual(expectedNames);
  expect(parsedFail.results[2].failures.length).toBeGreaterThan(0);
  expect(parsedFail.results[5].failures.length).toBeGreaterThan(0);

  // Multi-file parallel run preserves file headers, per-file deterministic order, and failure exit code.
  mkdirSync(resolve(dir, 'tests'), { recursive: true });
  writeFileSync(resolve(dir, 'tests/a.test.contract'), [testCase(1), testCase(2)].join('\n'));
  writeFileSync(resolve(dir, 'tests/b.test.contract'), [testCase(3, true), testCase(4)].join('\n'));
  const multi = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--jobs', '4']);
  expect(multi.status).toBe(1);
  expect(multi.stdout.trim().split('\n')).toEqual([
    '# tests/a.test.contract',
    'test "case-01": ok',
    'test "case-02": ok',
    '2 passed, 0 failed',
    '# tests/b.test.contract',
    'test "case-03": FAIL',
    'test "case-04": ok',
    '1 passed, 1 failed',
  ]);

  const multiJson = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--jobs', '4', '--json']);
  expect(multiJson.status).toBe(1);
  const rows = multiJson.stdout.trim().split('\n').map((line) => JSON.parse(line));
  expect(rows.map((row) => [row.file, row.passed, row.failed])).toEqual([
    ['tests/a.test.contract', 2, 0],
    ['tests/b.test.contract', 1, 1],
  ]);

  // Invalid worker flags fail cleanly before running tests.
  const badJobs = runExact(dir, ['test', 'web', 'app.test.contract', '--jobs', '0']);
  expect(badJobs.status).not.toBe(0);
  expect(badJobs.stderr).toMatch(/positive integer/);
}, 180_000);
