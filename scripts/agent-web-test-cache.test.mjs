// Automated tests for #3735 Item 2: content-addressed selective skipping in `test web`.
import { afterAll, expect, test } from 'bun:test';
import { spawn, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from '../game/new.mjs';
import { serveBuildTree } from '../host/web/serve.mjs';
import { resolveApp } from './app.mjs';
import { engineTests } from './coverage.mjs';
import {
  WEB_TEST_CACHE_VERSION,
  canCacheWebTestRun,
  fixtureInventory,
  inspectTestForCache,
  isEpochNow,
  readCachedTestResult,
  stripTestLines,
  webTestCacheDir,
  writeCachedTestResult,
} from './agent-web-test-cache.mjs';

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

function makeFixtureApp(parent, name = 'skip-fixture') {
  const dir = resolve(parent, name);
  createApp(dir, { name: 'Skip Fixture', bundleId: `dev.exact.${name.replace(/[^a-z0-9]/g, '')}` });
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  manifest.strings = { base: 'en' };
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest, null, 2) + '\n');
  mkdirSync(resolve(dir, 'strings'), { recursive: true });
  writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify({ greeting: 'Hello v1' }) + '\n');
  writeFileSync(resolve(dir, 'app.contract'), `shape Greeting
  msg: string

component App
  state count = 0
  state picked = ""
  resource greeting = hello() as shape Greeting

  action inc
    count = count + 1
  action onPick(files: Picked[])
    picked = match files.at(0) { case some(f) => f.name, case none => "" }

  view
    column padding=16 gap=8
      text "app-v1" testId="version"
      text t("greeting") testId="localized"
      text count.toString() testId="count"
      text greeting.msg testId="msg"
      text picked testId="picked"
      button testId="inc" press=inc
        text "Inc"
      input type="file" id="picker" testId="picker" change=onPick
`);
  writeFileSync(resolve(dir, 'app.ts'), `export const grants = "net.fetch https://skip.example";
export async function answer(source: string) {
  if (source === "hello") {
    const res = await fetch("https://skip.example/api/hello");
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
  if (!('EXACT_SCALE' in extraEnv)) delete env.EXACT_SCALE;
  return spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), ...args], {
    cwd: dir,
    encoding: 'utf8',
    env,
    timeout: 180_000,
  });
}

function runProcessAsync(cmd, args, { cwd, env } = {}) {
  return new Promise((done) => {
    const child = spawn(cmd, args, { cwd, env });
    let stdout = '', stderr = '';
    child.stdout.on('data', (chunk) => { stdout += chunk; });
    child.stderr.on('data', (chunk) => { stderr += chunk; });
    child.on('close', (status) => done({ status, stdout, stderr }));
  });
}

test('canCacheWebTestRun, inspectTestForCache, fixtureInventory, and bounded LRU cache entries enforce sound invalidation', () => {
  const selected = { dir: '/tmp/app', target: '/tmp/app/target' };
  const base = { host: 'web', env: {}, selected };

  // Run-level eligibility guards.
  expect(canCacheWebTestRun(base)).toBe(true);
  expect(canCacheWebTestRun({ ...base, host: 'ios' })).toBe(false);
  expect(canCacheWebTestRun({ ...base, host: 'linux' })).toBe(false);
  expect(canCacheWebTestRun({ ...base, noCache: true })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_NO_CACHE: '1' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, elsewhere: true })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_AGENT_HEADED: '1' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_AGENT_TIMING: 'platform' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_STORE: 'real' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_NET_PROXY: '127.0.0.1:9999' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, atStep: () => {} })).toBe(false);
  expect(canCacheWebTestRun({ ...base, atEnd: () => {} })).toBe(false);
  expect(canCacheWebTestRun({ ...base, replayShots: '/tmp/shots' })).toBe(false);
  expect(canCacheWebTestRun({ ...base, replayLaunch: { epoch: 1 } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, running: {} })).toBe(false);
  expect(canCacheWebTestRun({ ...base, hasSharedServer: true })).toBe(false);
  expect(canCacheWebTestRun({ ...base, server: 'http://127.0.0.1:4790' })).toBe(false);
  expect(canCacheWebTestRun({ ...base, sharedCount: 1 })).toBe(false);
  expect(canCacheWebTestRun({ ...base, reseeded: 1 })).toBe(false);
  expect(canCacheWebTestRun({ ...base, epoch: 'now' })).toBe(false);
  expect(canCacheWebTestRun({ ...base, env: { EXACT_AGENT_EPOCH: 'NOW' } })).toBe(false);
  expect(canCacheWebTestRun({ ...base, epoch: '2026-01-01T00:00:00Z' })).toBe(true);
  expect(isEpochNow('now', {})).toBe(true);
  expect(isEpochNow(undefined, { EXACT_AGENT_EPOCH: 'now' })).toBe(true);
  expect(isEpochNow('2026-01-01T00:00:00Z', { EXACT_AGENT_EPOCH: 'now' })).toBe(false);

  // Per-test eligibility, line stripping, and nested perf steps.
  const dir = scratch('exact-test-cache-unit-');
  const testFile = resolve(dir, 'sample.test.contract');
  writeFileSync(testFile, '');
  const refPng = resolve(dir, 'ref.png');
  writeFileSync(refPng, 'png-v1');
  const dropDir = resolve(dir, 'folder');
  mkdirSync(dropDir, { recursive: true });
  writeFileSync(resolve(dropDir, 'a.txt'), 'alpha');
  const linkPath = resolve(dir, 'link.txt');
  symlinkSync(refPng, linkPath);

  const pureA = {
    name: 'pure',
    line: 1,
    steps: [
      { op: 'tap', target: 'inc', line: 2 },
      { op: 'clock', arg: 'settle', line: 3 },
      { op: 'expect-text', target: 'count', value: '1', line: 4 },
    ],
  };
  const pureShifted = {
    name: 'pure',
    line: 20,
    steps: [
      { op: 'tap', target: 'inc', line: 21 },
      { op: 'clock', arg: 'settle', line: 22 },
      { op: 'expect-text', target: 'count', value: '1', line: 23 },
    ],
  };
  const infoA = inspectTestForCache(pureA, testFile);
  const infoShifted = inspectTestForCache(pureShifted, testFile);
  expect(infoA.cacheable).toBe(true);
  expect(stripTestLines(pureA)).toEqual(stripTestLines(pureShifted));
  expect(infoA.normalized).toEqual(infoShifted.normalized);
  expect(infoA.exactLineDigest).not.toBe(infoShifted.exactLineDigest);

  // Side-effecting / live-network / wall-clock steps are rejected (including inside perf blocks).
  for (const badStep of [
    { op: 'screenshot', path: 'out.png' },
    { op: 'fresh' },
    { op: 'request', method: 'POST', path: '/api' },
    { op: 'authorize' },
    { op: 'signed-in', key: 'k', account: 'a' },
    { op: 'pass-fetch', prefix: 'https://a.example' },
    { op: 'pass-stream', prefix: 'https://a.example' },
    { op: 'epoch', value: 'now' },
    { op: 'clock', arg: '+100 real' },
    { op: 'clock', arg: 'until state ready == true within 1000' },
    { op: 'clock', arg: 'held' },
    { op: 'perf', steps: [{ op: 'screenshot', path: 'nested.png' }] },
  ]) {
    expect(inspectTestForCache({ name: 'bad', steps: [badStep] }, testFile).cacheable).toBe(false);
  }

  // Referenced fixture digests detect file edits, directory edits, symlinks, and missing paths.
  const fixtureTest = {
    name: 'fixtures',
    steps: [
      { op: 'expect-screenshot', target: 'box', reference: 'ref.png' },
      { op: 'pick', target: 'picker', paths: ['link.txt'] },
      { op: 'tap', target: 'zone', form: 'drop', files: ['folder'] },
    ],
  };
  const fixBefore = inspectTestForCache(fixtureTest, testFile);
  expect(fixBefore.cacheable).toBe(true);
  expect(fixBefore.fixtures.length).toBe(3);

  writeFileSync(refPng, 'png-v2');
  const fixAfterFile = inspectTestForCache(fixtureTest, testFile);
  expect(fixAfterFile.fixtures).not.toEqual(fixBefore.fixtures);

  writeFileSync(resolve(dropDir, 'b.txt'), 'beta');
  const fixAfterDir = inspectTestForCache(fixtureTest, testFile);
  expect(fixAfterDir.fixtures).not.toEqual(fixAfterFile.fixtures);

  expect(inspectTestForCache({ name: 'missing', steps: [{ op: 'pick', target: 'p', paths: ['nope.txt'] }] }, testFile).cacheable).toBe(false);
  expect(fixtureInventory(resolve(dir, 'nope.txt'))).toBeNull();

  // Bounded LRU cache read/write, line-shift note guard, and corruption handling.
  const cacheDir = resolve(dir, 'cache');
  const writeEntry = (key, extra = {}, mtimeSec = 1000) => {
    expect(writeCachedTestResult(cacheDir, {
      version: WEB_TEST_CACHE_VERSION,
      key,
      name: `t-${key}`,
      exactLineDigest: `line-${key}`,
      notes: [],
      propertyChecks: 0,
      ...extra,
    }, { maxEntries: 3 })).toBe(true);
    const t = new Date(mtimeSec * 1000);
    utimesSync(resolve(cacheDir, `${key}.json`), t, t);
  };
  writeEntry('k1', {}, 1000);
  writeEntry('k2', { notes: ['line 5: advisory'] }, 1001);
  writeEntry('k3', {}, 1002);

  // Notes-free entry tolerates shifted lines; entry with notes requires exact line match.
  expect(readCachedTestResult(cacheDir, 'k1', { name: 't-k1', exactLineDigest: 'different-lines' })?.name).toBe('t-k1');
  expect(readCachedTestResult(cacheDir, 'k2', { name: 't-k2', exactLineDigest: 'different-lines' })).toBeNull();
  expect(readCachedTestResult(cacheDir, 'k2', { name: 't-k2', exactLineDigest: 'line-k2' })?.notes).toEqual(['line 5: advisory']);

  // Reading k1 refreshed its mtime to "now", so writing k4 evicts k3 (oldest), NOT k1.
  expect(readCachedTestResult(cacheDir, 'k1', { name: 't-k1', exactLineDigest: 'line-k1' })).not.toBeNull();
  utimesSync(resolve(cacheDir, 'k2.json'), new Date(2000_000), new Date(2000_000));
  utimesSync(resolve(cacheDir, 'k3.json'), new Date(1500_000), new Date(1500_000));
  writeCachedTestResult(cacheDir, {
    version: WEB_TEST_CACHE_VERSION,
    key: 'k4',
    name: 't-k4',
    exactLineDigest: 'line-k4',
    notes: [],
    propertyChecks: 0,
  }, { maxEntries: 3 });
  expect(existsSync(resolve(cacheDir, 'k1.json'))).toBe(true);
  expect(existsSync(resolve(cacheDir, 'k2.json'))).toBe(true);
  expect(existsSync(resolve(cacheDir, 'k4.json'))).toBe(true);
  expect(existsSync(resolve(cacheDir, 'k3.json'))).toBe(false);

  // Corrupt JSON or wrong version is safely ignored as a cache miss.
  writeFileSync(resolve(cacheDir, 'k1.json'), '{not-json');
  expect(readCachedTestResult(cacheDir, 'k1', { name: 't-k1', exactLineDigest: 'line-k1' })).toBeNull();
  writeFileSync(resolve(cacheDir, 'k4.json'), JSON.stringify({ version: 99, key: 'k4', name: 't-k4', notes: [], propertyChecks: 0 }));
  expect(readCachedTestResult(cacheDir, 'k4', { name: 't-k4', exactLineDigest: 'line-k4' })).toBeNull();
});

engineTest.chromium('test web skips unchanged files/tests, invalidates selectively on test/fixture/app/flag edits, never caches failures, honors --no-cache, and refuses stale dist', () => {
  const parent = scratch('exact-web-test-skip-');
  const dir = makeFixtureApp(parent, 'skip-app');
  mkdirSync(resolve(dir, 'tests'), { recursive: true });
  const pickFile = resolve(dir, 'tests/sample.txt');
  writeFileSync(pickFile, 'file-v1');

  const fileA = resolve(dir, 'tests/a.test.contract');
  const fileB = resolve(dir, 'tests/b.test.contract');
  const fileFail = resolve(dir, 'tests/fail.test.contract');

  writeFileSync(fileA, `test "a-one"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"a1"}
  expect text "version" == "app-v1"
  expect text "msg" == "ts-v1:a1"

test "a-two"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"a2"}
  tap "inc"
  expect text "count" == "1"
`);
  writeFileSync(fileB, `test "b-one"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"b1"}
  expect text "localized" == "Hello v1"

test "b-pick"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"b2"}
  tap "picker"
  pick "picker" "sample.txt"
  expect text "picked" == "sample.txt"
`);

  // 1. Cold multi-file run populates the cache (0 cached).
  const cold = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--json']);
  expect(cold.status, cold.stdout + cold.stderr).toBe(0);
  const coldRows = cold.stdout.trim().split('\n').map((l) => JSON.parse(l));
  expect(coldRows.map((r) => [r.file, r.passed, r.failed, r.cached ?? 0])).toEqual([
    ['tests/a.test.contract', 2, 0, 0],
    ['tests/b.test.contract', 2, 0, 0],
  ]);
  expect(existsSync(webTestCacheDir(resolveApp(dir)))).toBe(true);

  // 2. Warm unchanged rerun skips ALL tests across both files without launching Chrome.
  const warmJson = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--json']);
  expect(warmJson.status, warmJson.stdout + warmJson.stderr).toBe(0);
  const warmRows = warmJson.stdout.trim().split('\n').map((l) => JSON.parse(l));
  expect(warmRows.map((r) => [r.file, r.passed, r.failed, r.cached ?? 0])).toEqual([
    ['tests/a.test.contract', 2, 0, 2],
    ['tests/b.test.contract', 2, 0, 2],
  ]);
  expect(warmRows.every((r) => r.results.every((t) => t.cached === true))).toBe(true);
  expect(warmJson.stderr).not.toContain('served at http://127.0.0.1:');

  // Text mode keeps exact stdout format and notes cache reuse on stderr.
  const warmText = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract']);
  expect(warmText.status, warmText.stdout + warmText.stderr).toBe(0);
  expect(warmText.stdout.trim().split('\n')).toEqual([
    '# tests/a.test.contract',
    'test "a-one": ok',
    'test "a-two": ok',
    '2 passed, 0 failed',
    '# tests/b.test.contract',
    'test "b-one": ok',
    'test "b-pick": ok',
    '2 passed, 0 failed',
  ]);
  expect(warmText.stderr).toContain('test cache (tests/a.test.contract): 2 passed (unchanged');
  expect(warmText.stderr).toContain('test cache (tests/b.test.contract): 2 passed (unchanged');
  expect(warmText.stderr).not.toContain('served at http://127.0.0.1:');

  // 3. Edit ONLY b-one (and shift b-pick's line numbers): a skips both, b skips b-pick and re-runs only b-one!
  writeFileSync(fileB, `test "b-one"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"b1-edited"}
  tap "inc"
  expect text "count" == "1"
  expect text "msg" == "ts-v1:b1-edited"



test "b-pick"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"b2"}
  tap "picker"
  pick "picker" "sample.txt"
  expect text "picked" == "sample.txt"
`);
  const afterTestEdit = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--json']);
  expect(afterTestEdit.status, afterTestEdit.stdout + afterTestEdit.stderr).toBe(0);
  const editRows = afterTestEdit.stdout.trim().split('\n').map((l) => JSON.parse(l));
  expect(editRows[0].cached).toBe(2);
  expect(editRows[1].cached).toBe(1);
  expect(editRows[1].results[0].cached).toBeUndefined();
  expect(editRows[1].results[1].cached).toBe(true);

  // 4. Editing referenced pick fixture invalidates ONLY b-pick (b-one and all of a stay cached!).
  writeFileSync(pickFile, 'file-v2-changed-contents');
  const afterFixtureEdit = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--json']);
  expect(afterFixtureEdit.status, afterFixtureEdit.stdout + afterFixtureEdit.stderr).toBe(0);
  const fixRows = afterFixtureEdit.stdout.trim().split('\n').map((l) => JSON.parse(l));
  expect(fixRows[0].cached).toBe(2);
  expect(fixRows[1].cached).toBe(1);
  expect(fixRows[1].results[0].cached).toBe(true);
  expect(fixRows[1].results[1].cached).toBeUndefined();

  // 5. Changing a launch flag (--size) invalidates immediately, then warms under that flag.
  const resized = runExact(dir, ['test', 'web', 'tests/a.test.contract', '--size', '390x844', '--json']);
  expect(resized.status, resized.stdout + resized.stderr).toBe(0);
  expect(JSON.parse(resized.stdout.trim()).cached).toBeUndefined();
  const resizedWarm = runExact(dir, ['test', 'web', 'tests/a.test.contract', '--size', '390x844', '--json']);
  expect(resizedWarm.status, resizedWarm.stdout + resizedWarm.stderr).toBe(0);
  expect(JSON.parse(resizedWarm.stdout.trim()).cached).toBe(2);

  // 6. --no-cache and EXACT_NO_CACHE=1 bypass the test cache and launch Chrome live.
  const noCacheFlag = runExact(dir, ['test', 'web', 'tests/a.test.contract', '--no-cache', '--json']);
  expect(noCacheFlag.status, noCacheFlag.stdout + noCacheFlag.stderr).toBe(0);
  expect(JSON.parse(noCacheFlag.stdout.trim()).cached).toBeUndefined();
  expect(noCacheFlag.stderr).toContain('served at http://127.0.0.1:');

  const noCacheEnv = runExact(dir, ['test', 'web', 'tests/a.test.contract', '--json'], { EXACT_NO_CACHE: '1' });
  expect(noCacheEnv.status, noCacheEnv.stdout + noCacheEnv.stderr).toBe(0);
  expect(JSON.parse(noCacheEnv.stdout.trim()).cached).toBeUndefined();
  expect(noCacheEnv.stderr).toContain('served at http://127.0.0.1:');

  // 7. Failing tests are NEVER cached; passing sibling tests in the same file still cache cleanly.
  writeFileSync(fileFail, `test "passes"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"ok"}
  expect text "version" == "app-v1"

test "fails"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"ok"}
  expect text "version" == "wrong-version"
`);
  const fail1 = runExact(dir, ['test', 'web', 'tests/fail.test.contract', '--json']);
  expect(fail1.status).toBe(1);
  const f1 = JSON.parse(fail1.stdout.trim());
  expect([f1.passed, f1.failed, f1.cached ?? 0]).toEqual([1, 1, 0]);

  const fail2 = runExact(dir, ['test', 'web', 'tests/fail.test.contract', '--json']);
  expect(fail2.status).toBe(1);
  const f2 = JSON.parse(fail2.stdout.trim());
  expect([f2.passed, f2.failed, f2.cached ?? 0]).toEqual([1, 1, 1]);
  expect(f2.results[0].cached).toBe(true);
  expect(f2.results[1].cached).toBeUndefined();
  expect(f2.results[1].failures.length).toBeGreaterThan(0);

  // 8. Editing an `always` property invalidates tests even when the test bodies are unchanged.
  const propFile = resolve(dir, 'tests/prop.test.contract');
  writeFileSync(propFile, `always "nonneg"
  expect state count >= 0

test "prop-ok"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"p"}
  tap "inc"
  expect text "count" == "1"
`);
  const propCold = runExact(dir, ['test', 'web', 'tests/prop.test.contract', '--json']);
  expect(propCold.status, propCold.stdout + propCold.stderr).toBe(0);
  expect(JSON.parse(propCold.stdout.trim()).cached).toBeUndefined();
  const propWarm = runExact(dir, ['test', 'web', 'tests/prop.test.contract', '--json']);
  expect(propWarm.status, propWarm.stdout + propWarm.stderr).toBe(0);
  expect(JSON.parse(propWarm.stdout.trim()).cached).toBe(1);
  expect(propWarm.stderr).toContain('always line checks');
  writeFileSync(propFile, `always "nonneg"
  expect state count >= 10

test "prop-ok"
  answer fetch "https://skip.example/api/hello" with 200 {"msg":"p"}
  tap "inc"
  expect text "count" == "1"
`);
  const propBroken = runExact(dir, ['test', 'web', 'tests/prop.test.contract', '--json']);
  expect(propBroken.status).toBe(1);
  expect(JSON.parse(propBroken.stdout.trim()).cached).toBeUndefined();

  // 9. Editing the app invalidates every cached test file across the board.
  writeFileSync(resolve(dir, 'app.contract'), readFileSync(resolve(dir, 'app.contract'), 'utf8').replace('"app-v1"', '"app-v2"'));
  writeFileSync(fileA, readFileSync(fileA, 'utf8').replace('"app-v1"', '"app-v2"'));
  const afterAppEdit = runExact(dir, ['test', 'web', 'tests/a.test.contract', 'tests/b.test.contract', '--json']);
  expect(afterAppEdit.status, afterAppEdit.stdout + afterAppEdit.stderr).toBe(0);
  const appRows = afterAppEdit.stdout.trim().split('\n').map((l) => JSON.parse(l));
  expect(appRows.map((r) => r.cached ?? 0)).toEqual([0, 0]);

  // 9. Direct `agent.mjs web --test` with a stale web-dist still refuses (exit 3) instead of serving a cached pass!
  expect(runExact(dir, ['web-build']).status).toBe(0);
  const directEnv = { ...process.env, EXACT_FEEDBACK: '0' };
  delete directEnv.EXACT_NO_CACHE;
  const directWarm1 = spawnSync(process.execPath, [resolve(ROOT, 'scripts/agent.mjs'), 'web', '--app', dir, '--test', fileA, '--json'], { cwd: ROOT, encoding: 'utf8', env: directEnv, timeout: 120_000 });
  expect(directWarm1.status, directWarm1.stdout + directWarm1.stderr).toBe(0);
  const directWarm2 = spawnSync(process.execPath, [resolve(ROOT, 'scripts/agent.mjs'), 'web', '--app', dir, '--test', fileA, '--json'], { cwd: ROOT, encoding: 'utf8', env: directEnv, timeout: 120_000 });
  expect(directWarm2.status, directWarm2.stdout + directWarm2.stderr).toBe(0);
  expect(JSON.parse(directWarm2.stdout.trim()).cached).toBe(2);

  // Modify app.contract without rebuilding web-dist: stale refusal must fire before any cache hit.
  writeFileSync(resolve(dir, 'app.contract'), readFileSync(resolve(dir, 'app.contract'), 'utf8').replace('"app-v2"', '"app-v3"'));
  const stale = spawnSync(process.execPath, [resolve(ROOT, 'scripts/agent.mjs'), 'web', '--app', dir, '--test', fileA, '--json'], { cwd: ROOT, encoding: 'utf8', env: directEnv, timeout: 120_000 });
  expect(stale.status).toBe(3);
  expect(stale.stderr).toMatch(/stale|older|changed|build/i);
}, 180_000);

engineTest.chromium('test web never serves cached passes for --url, live external network requests, or screenshot-writing tests', async () => {
  const parent = scratch('exact-web-test-hermetic-');
  const dir = makeFixtureApp(parent, 'hermetic-app');

  // Start a live API server on a separate loopback port that counts hits and returns mutable state.
  let apiHits = 0;
  let apiValue = 'live-1';
  const apiServer = createServer((req, res) => {
    apiHits++;
    res.writeHead(200, {
      'content-type': 'application/json',
      'access-control-allow-origin': '*',
    });
    res.end(JSON.stringify({ msg: apiValue }));
  });
  await new Promise((ok) => apiServer.listen(0, '127.0.0.1', ok));
  const apiOrigin = `http://127.0.0.1:${apiServer.address().port}`;

  writeFileSync(resolve(dir, 'app.ts'), `export const grants = "net.fetch ${apiOrigin}";
export async function answer(source: string) {
  if (source === "hello") {
    const res = await fetch("${apiOrigin}/api/hello");
    const data = await res.json() as { msg: string };
    return { msg: data.msg };
  }
  throw new Error("unknown source: " + source);
}
`);
  const built = runExact(dir, ['web-build']);
  expect(built.status, built.stdout + built.stderr).toBe(0);

  const dist = resolve(resolveApp(dir).target, 'web-dist');
  const pageServer = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise((ok) => pageServer.listen(0, '127.0.0.1', ok));
  const pageUrl = `http://127.0.0.1:${pageServer.address().port}`;

  const env = { ...process.env, EXACT: ROOT, EXACT_FEEDBACK: '0' };
  delete env.EXACT_NO_CACHE;

  try {
    // 1. Live unmocked external fetch is detected at runtime and NEVER cached.
    const liveFile = resolve(dir, 'live.test.contract');
    writeFileSync(liveFile, `test "live-network"
  expect text "msg" == "live-1"
`);
    const live1 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'live.test.contract', '--json'], { cwd: dir, env });
    expect(live1.status, live1.stdout + live1.stderr).toBe(0);
    expect(apiHits).toBe(1);

    // Second run MUST still hit the live server (not cached) and notice changed responses!
    apiValue = 'live-2';
    const live2 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'live.test.contract', '--json'], { cwd: dir, env });
    expect(live2.status).toBe(1);
    expect(apiHits).toBe(2);
    expect(JSON.parse(live2.stdout.trim()).cached).toBeUndefined();

    // 2. --url never serves cached passes even when every fetch is mocked.
    const urlFile = resolve(dir, 'url.test.contract');
    writeFileSync(urlFile, `test "under-url"
  answer fetch "${apiOrigin}/api/hello" with 200 {"msg":"mocked"}
  expect text "msg" == "mocked"
`);
    const url1 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'url.test.contract', '--url', pageUrl, '--json'], { cwd: dir, env });
    expect(url1.status, url1.stdout + url1.stderr).toBe(0);
    expect(JSON.parse(url1.stdout.trim()).cached).toBeUndefined();
    const url2 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'url.test.contract', '--url', pageUrl, '--json'], { cwd: dir, env });
    expect(url2.status, url2.stdout + url2.stderr).toBe(0);
    expect(JSON.parse(url2.stdout.trim()).cached).toBeUndefined();

    // 3. A test with a `screenshot` step always runs so its PNG side effect is produced.
    const shotPath = resolve(dir, 'captured.png');
    const shotFile = resolve(dir, 'shot.test.contract');
    writeFileSync(shotFile, `test "captures-png"
  answer fetch "${apiOrigin}/api/hello" with 200 {"msg":"mocked"}
  screenshot "captured.png"
  expect text "msg" == "mocked"
`);
    const shot1 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'shot.test.contract', '--json'], { cwd: dir, env });
    expect(shot1.status, shot1.stdout + shot1.stderr).toBe(0);
    expect(existsSync(shotPath)).toBe(true);
    rmSync(shotPath, { force: true });
    const shot2 = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'shot.test.contract', '--json'], { cwd: dir, env });
    expect(shot2.status, shot2.stdout + shot2.stderr).toBe(0);
    expect(JSON.parse(shot2.stdout.trim()).cached).toBeUndefined();
    expect(existsSync(shotPath)).toBe(true);
  } finally {
    apiServer.close();
    pageServer.close();
  }
}, 180_000);
