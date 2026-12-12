// Automated tests for #3735: `--plan` JS build reuse / per-run sharing (eliminating per-test
// rebuilds and duplicate builds) and `--url` relative fetch-fake resolution against the driven
// page's origin.
import { afterAll, expect, test } from 'bun:test';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from '../game/new.mjs';
import { serveBuildTree } from '../host/web/serve.mjs';
import { resolveApp } from './app.mjs';
import { answerCoversFailPrefix } from './agent-launch-facts.mjs';
import { backendFetchPrefixes, faultGrants, faultRequest, pageOriginOf, resolveFaultPrefix } from './agent-origins.mjs';
import { canReuseDistDirectly, createPlanBuildCache, preparePlanWebBuild, webPlanReuseDir } from './agent-web-plan.mjs';
import { engineTests } from './coverage.mjs';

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

const sha256File = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');

function makeFixtureApp(parent, name = 'plan-url-app') {
  const dir = resolve(parent, name);
  createApp(dir, { name: 'Plan Url Fixture', bundleId: `dev.exact.${name.replace(/[^a-z0-9]/g, '')}` });
  const contractFor = (version) => `shape Greeting
  msg: string

component App
  state count = 0
  resource greeting = hello() as shape Greeting
  action inc
    count = count + 1
  action reloadData
    refresh greeting
  view
    column padding=16 gap=8
      text "${version}" testId="version"
      text count.toString() testId="count"
      text greeting.msg testId="msg"
      button testId="inc" press=inc
        text "Inc"
      button testId="reload" press=reloadData
        text "Reload"
`;
  writeFileSync(resolve(dir, 'app.contract'), contractFor('v1'));
  writeFileSync(resolve(dir, 'alt.contract'), contractFor('v2'));
  writeFileSync(resolve(dir, 'alt2.contract'), contractFor('v3'));
  writeFileSync(resolve(dir, 'app.ts'), `export const grants = "net.fetch self";
export async function answer(source: string) {
  if (source === "hello") {
    try {
      const res = await fetch("/api/hello");
      if (!res.ok) return { msg: "http-" + res.status };
      const data = await res.json() as { msg: string };
      return { msg: "ts-v1:" + data.msg };
    } catch {
      return { msg: "offline" };
    }
  }
  throw new Error("unknown source: " + source);
}
`);
  return dir;
}

function runExactSync(dir, args, extraEnv = {}) {
  const env = { ...process.env, EXACT: ROOT, EXACT_FEEDBACK: '0', ...extraEnv };
  if (!('EXACT_NO_CACHE' in extraEnv)) delete env.EXACT_NO_CACHE;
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

test('pageOriginOf, resolveFaultPrefix, backendFetchPrefixes, faultGrants, and answerCoversFailPrefix handle --url relative fetch fakes safely', () => {
  expect(pageOriginOf('http://127.0.0.1:8820')).toBe('http://127.0.0.1:8820');
  expect(pageOriginOf('http://127.0.0.1:8820/sub/page?x=1#top')).toBe('http://127.0.0.1:8820');
  expect(pageOriginOf('http://LOCALHOST:80/items')).toBe('http://localhost');
  expect(pageOriginOf('https://Example.COM:443/api')).toBe('https://example.com');
  expect(pageOriginOf('http://[::1]:4321/')).toBe('http://[::1]:4321');
  for (const bad of [undefined, null, '', '/items', 'not-a-url', 'ftp://127.0.0.1/a', 'file:///tmp/a', 'javascript:alert(1)', 'http://user:pass@127.0.0.1:8820/']) {
    expect(pageOriginOf(bad)).toBeNull();
  }

  // With a valid web pageOrigin and no built grants, rooted `/…` and `self` aliases resolve to page-relative prefixes.
  const warnings = [];
  const opts = { host: 'web', pageOrigin: 'http://127.0.0.1:8820/sub/page' };
  expect(resolveFaultPrefix('/api/items', [], (w) => warnings.push(w), opts)).toBe('/api/items');
  expect(resolveFaultPrefix('/api/items?limit=5', [], (w) => warnings.push(w), opts)).toBe('/api/items?limit=5');
  expect(resolveFaultPrefix('self', [], (w) => warnings.push(w), opts)).toBe('/');
  expect(resolveFaultPrefix('self/api/items', [], (w) => warnings.push(w), opts)).toBe('/api/items');
  expect(resolveFaultPrefix('http://127.0.0.1:8820/api/items', [], (w) => warnings.push(w), opts)).toBe('http://127.0.0.1:8820/api/items');
  expect(resolveFaultPrefix('http://127.0.0.1:80/api/items', [], (w) => warnings.push(w), { host: 'web', pageOrigin: 'http://127.0.0.1' })).toBe('http://127.0.0.1:80/api/items');
  expect(warnings).toEqual([]);

  // `backend` aliases still require a granted backend origin, never silently mapping to --url's page origin.
  expect(() => resolveFaultPrefix('backend', [], () => {}, opts)).toThrow(/needs exactly one net\.fetch origin; found 0/);
  expect(() => resolveFaultPrefix('backend/api', [], () => {}, opts)).toThrow(/needs exactly one net\.fetch origin; found 0/);

  // Invalid/non-HTTP/credentialed --url, absent --url, and native hosts still refuse relative prefixes.
  for (const bad of [undefined, '/items', 'ftp://127.0.0.1:8820/', 'http://user:pass@127.0.0.1:8820/', 'not-a-url']) {
    expect(() => resolveFaultPrefix('/api/items', [], () => {}, { host: 'web', pageOrigin: bad })).toThrow(/needs exactly one net\.fetch origin; found 0/);
  }
  expect(() => resolveFaultPrefix('/api/items', [], () => {}, { host: 'ios', pageOrigin: 'http://127.0.0.1:8820' })).toThrow(/needs exactly one net\.fetch origin; found 0/);
  expect(() => resolveFaultPrefix('self/api/items', [], () => {}, { host: 'linux', pageOrigin: 'http://127.0.0.1:8820' })).toThrow(/requires a net\.fetch self grant/);

  // Existing net.fetch grant semantics stay authoritative whenever built grants are present.
  expect(() => resolveFaultPrefix('/api/items', ['https://a.example', 'https://b.example'], () => {}, opts)).toThrow(/needs exactly one net\.fetch origin; found 2/);
  expect(() => resolveFaultPrefix('/api/items', ['self', 'https://api.example'], () => {}, opts)).toThrow(/ambiguous between net\.fetch self/);
  expect(() => resolveFaultPrefix('/api/items', ['loopback'], () => {}, opts)).toThrow(/loopback grant names no port/);
  expect(resolveFaultPrefix('/api/items', ['http://127.0.0.1:4790'], () => {}, opts)).toBe('http://127.0.0.1:4790/api/items');
  expect(resolveFaultPrefix('/api/items', ['self'], () => {}, opts)).toBe('/api/items');

  // Interactive faultRequest and all test fetch-prefix ops (including nested inside `perf`) work with pageOrigin.
  expect(faultRequest('fail', ['fetch', '/api/items'], [], () => {}, opts)).toEqual({ op: 'prefer', faults: { fail: '/api/items' } });
  const tests = [{
    steps: [
      { op: 'answer-fetch', prefix: '/api/items' },
      { op: 'fail-fetch', prefix: '/api/fail' },
      { op: 'pass-fetch', prefix: '/api/fail' },
      { op: 'hold-fetch', prefix: '/api/hold' },
      { op: 'release-fetch', prefix: '/api/hold' },
      { op: 'answer-stream', prefix: '/api/events' },
      { op: 'pass-stream', prefix: '/api/events' },
      { op: 'expect-fetch', prefix: '/api/items' },
      { op: 'perf', steps: [{ op: 'answer-fetch', prefix: 'self/api/perf' }] },
    ],
  }];
  backendFetchPrefixes(tests, [], opts);
  expect(tests[0].steps.slice(0, 8).map((s) => s.prefix)).toEqual([
    '/api/items', '/api/fail', '/api/fail', '/api/hold', '/api/hold', '/api/events', '/api/events', '/api/items',
  ]);
  expect(tests[0].steps[8].steps[0].prefix).toBe('/api/perf');

  // Local path `--url /items` still reads webDist grants, while remote `--url` reads only explicit webDist/EXACT_WEB_DIST.
  const distDir = scratch('exact-fault-grants-path-');
  mkdirSync(resolve(distDir, '.gen'), { recursive: true });
  writeFileSync(resolve(distDir, '.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch https://api.example", ["fetch"]]] };');
  expect(faultGrants({ host: 'web', url: '/items', webDist: distDir, env: {} })).toEqual(['https://api.example']);
  expect(faultGrants({ host: 'web', url: 'http://127.0.0.1:8820', webDist: undefined, env: {} })).toEqual([]);
  expect(faultGrants({ host: 'web', url: 'http://127.0.0.1:8820', webDist: distDir, env: {} })).toEqual(['https://api.example']);

  // Early-note coverage aligns relative answers with literal `--url` origin or scheme guards.
  expect(answerCoversFailPrefix('/api/items', 'http://127.0.0.1:8820', undefined, 'http://127.0.0.1:8820')).toBe(true);
  expect(answerCoversFailPrefix('/api/items', 'http://127.0.0.1:9999', undefined, 'http://127.0.0.1:8820')).toBe(false);
  expect(answerCoversFailPrefix('/api/items', 'http://', undefined, 'http://127.0.0.1:8820')).toBe(true);
});

engineTest.chromium('--plan reuses dist directly, caches distinct plans across runs and tests, and invalidates on edits, corruption, and no-cache', () => {
  const parent = scratch('exact-plan-reuse-');
  const dir = makeFixtureApp(parent, 'plan-reuse');
  expect(runExactSync(dir, ['contract', 'build', 'app.contract', '-o', 'app.plan']).status).toBe(0);
  expect(runExactSync(dir, ['contract', 'build', 'alt.contract', '-o', 'alt.plan']).status).toBe(0);
  expect(runExactSync(dir, ['contract', 'build', 'alt2.contract', '-o', 'alt2.plan']).status).toBe(0);
  const built = runExactSync(dir, ['web-build']);
  expect(built.status, built.stdout + built.stderr).toBe(0);

  const selected = resolveApp(dir);
  const dist = resolve(selected.target, 'web-dist');
  const appPlan = resolve(dir, 'app.plan');
  const altPlan = resolve(dir, 'alt.plan');
  const alt2Plan = resolve(dir, 'alt2.plan');

  // 1. Same plan bytes as dist/app.plan: 0-copy direct reuse of dist.
  expect(canReuseDistDirectly(selected, dist, appPlan)).toBe(true);
  const direct = preparePlanWebBuild({ selected, dist, plan: appPlan });
  expect(direct.reused).toBe('dist');
  expect(direct.served).toBe(dist);
  expect(direct.ownedDir).toBeNull();
  direct.close();

  // Non-root host.web.base must not bypass host/web-js/build.mjs's refusal.
  expect(canReuseDistDirectly({ ...selected, manifest: { ...selected.manifest, host: { web: { base: '/sub/' } } } }, dist, appPlan)).toBe(false);

  // 2. Distinct plan builds once, publishes to target/web-plan-reuse, and hits cache on subsequent runs.
  const altHash = sha256File(altPlan);
  const artifact = resolve(webPlanReuseDir(selected, altHash), 'current/artifact.json');
  const first = preparePlanWebBuild({ selected, dist, plan: altPlan });
  try {
    expect(first.reused).toBe('built');
    expect(existsSync(artifact)).toBe(true);
  } finally {
    first.close();
  }
  const firstStamp = statSync(artifact).mtimeMs;

  const second = preparePlanWebBuild({ selected, dist, plan: altPlan });
  try {
    expect(second.reused).toBe('cache');
    expect(statSync(artifact).mtimeMs).toBe(firstStamp);
  } finally {
    second.close();
  }

  // 3. Corrupting a cached output file invalidates immediately and rebuilds cleanly.
  const cachedIndex = resolve(webPlanReuseDir(selected, altHash), 'current/files/index.html');
  writeFileSync(cachedIndex, readFileSync(cachedIndex, 'utf8') + '\n<!-- corrupted -->\n');
  const afterCorrupt = preparePlanWebBuild({ selected, dist, plan: altPlan });
  try {
    expect(afterCorrupt.reused).toBe('built');
    expect(readFileSync(resolve(afterCorrupt.served, 'index.html'), 'utf8')).not.toContain('<!-- corrupted -->');
  } finally {
    afterCorrupt.close();
  }

  // 4. Per-run createPlanBuildCache builds once even with noCache: true and shares across repeated calls.
  const runCache = createPlanBuildCache();
  let ownedDir;
  try {
    const a = preparePlanWebBuild({ selected, dist, plan: altPlan, noCache: true, cache: runCache });
    const b = preparePlanWebBuild({ selected, dist, plan: altPlan, noCache: true, cache: runCache });
    const c = preparePlanWebBuild({ selected, dist, plan: altPlan, noCache: true, cache: runCache });
    expect(a.reused).toBe('built');
    expect(b.reused).toBe('memory');
    expect(c.reused).toBe('memory');
    expect(b.served).toBe(a.served);
    expect(c.served).toBe(a.served);
    ownedDir = a.served;
    a.close();
    b.close();
    c.close();
    expect(existsSync(ownedDir)).toBe(true);
  } finally {
    runCache.close();
  }
  expect(existsSync(ownedDir)).toBe(false);

  // 5. Editing app.ts (even with unchanged mtime) invalidates alt.plan's cached build.
  const tsPath = resolve(dir, 'app.ts');
  const oldStat = statSync(tsPath);
  writeFileSync(tsPath, readFileSync(tsPath, 'utf8').replace('ts-v1:', 'ts-v2:'));
  utimesSync(tsPath, oldStat.atime, oldStat.mtime);
  expect(runExactSync(dir, ['web-build']).status).toBe(0);
  const afterTs = preparePlanWebBuild({ selected: resolveApp(dir), dist, plan: altPlan });
  try {
    expect(afterTs.reused).toBe('built');
  } finally {
    afterTs.close();
  }

  // 6. End-to-end Chromium runs: same-plan pooled, distinct-plan pooled (cold & warm), and non-pooled multi-test.
  const makeSuite = (ver, prefix) => Array.from({ length: 4 }, (_, i) => `test "${ver}-case-${i}"
  answer fetch "/api/hello" with 200 {"msg":"m${i}"}
  expect text "version" == "${ver}"
  expect text "msg" == "${prefix}m${i}"
  tap "inc"
  expect text "count" == "1"
`).join('\n');
  writeFileSync(resolve(dir, 'v1.test.contract'), makeSuite('v1', 'ts-v2:'));
  writeFileSync(resolve(dir, 'v2.test.contract'), makeSuite('v2', 'ts-v2:'));
  writeFileSync(resolve(dir, 'v3.test.contract'), makeSuite('v3', 'ts-v2:'));

  for (const [label, args, extraEnv] of [
    ['same-plan pooled', ['test', 'web', 'v1.test.contract', '--plan', 'app.plan'], {}],
    ['distinct-plan pooled warm', ['test', 'web', 'v2.test.contract', '--plan', 'alt.plan'], {}],
    ['distinct-plan non-pooled', ['test', 'web', 'v2.test.contract', '--plan', 'alt.plan'], { EXACT_AGENT_NO_POOL: '1' }],
    ['new-plan non-pooled no-cache', ['test', 'web', 'v3.test.contract', '--plan', 'alt2.plan', '--no-cache'], { EXACT_AGENT_NO_POOL: '1' }],
  ]) {
    const r = runExactSync(dir, args, extraEnv);
    expect(r.status, `${label}:\n${r.stdout}\n${r.stderr}`).toBe(0);
    expect(r.stdout, label).toContain('4 passed, 0 failed');
  }
}, 180_000);

engineTest.chromium('test web --url and agent web --url accept relative fetch fakes end to end while preserving multi-origin refusal without --url', async () => {
  const parent = scratch('exact-url-rel-fetch-');
  const dir = makeFixtureApp(parent, 'url-rel-app');
  const built = runExactSync(dir, ['web-build']);
  expect(built.status, built.stdout + built.stderr).toBe(0);

  writeFileSync(resolve(dir, 'url.test.contract'), `test "relative answer and expect fetch under --url"
  answer fetch "/api/hello" with 200 {"msg":"served"}
  expect text "msg" == "ts-v1:served"
  expect fetch "/api/hello" times == 1

test "relative fail and pass fetch under --url"
  fail fetch "/api/hello"
  expect text "msg" == "offline"
  pass fetch "/api/hello"
  answer fetch "/api/hello" with 200 {"msg":"back"}
  tap "reload"
  clock data
  expect text "msg" == "ts-v1:back"

test "self alias and hold/release fetch under --url"
  hold fetch "/api/hello"
  answer fetch "self/api/hello" with 200 {"msg":"held-then-answered"}
  before data
  clock +50
  release fetch "/api/hello"
  clock data
  expect text "msg" == "ts-v1:held-then-answered"
`);

  const dist = resolve(resolveApp(dir).target, 'web-dist');
  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  const env = { ...process.env, EXACT: ROOT, EXACT_FEEDBACK: '0' };
  delete env.EXACT_WEB_DIST;
  try {
    // 1. Root URL --url http://127.0.0.1:<port>
    const rootRun = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'url.test.contract', '--url', baseUrl], { cwd: dir, env });
    expect(rootRun.status, rootRun.stdout + rootRun.stderr).toBe(0);
    expect(rootRun.stdout).toContain('3 passed, 0 failed');
    expect(rootRun.stderr).not.toContain('matches no granted origin');

    // 2. Non-root path --url http://127.0.0.1:<port>/sub still resolves rooted /api/hello against the origin.
    const subRun = await runProcessAsync(process.execPath, [resolve(dir, 'exact.mjs'), 'test', 'web', 'url.test.contract', '--only', 'relative answer', '--url', `${baseUrl}/sub`], { cwd: dir, env });
    expect(subRun.status, subRun.stdout + subRun.stderr).toBe(0);
    expect(subRun.stdout).toContain('1 passed, 0 failed');

    // 3. Interactive agent drive with --url accepts relative `fail fetch /api/hello`.
    const drive = await runProcessAsync(
      process.execPath,
      [resolve(ROOT, 'scripts/agent.mjs'), 'web', '--app', dir, '--url', baseUrl, 'fail fetch /api/hello', 'tap reload', 'clock data', 'tree'],
      { cwd: ROOT, env },
    );
    expect(drive.status, drive.stdout + drive.stderr).toBe(0);
    expect(drive.stdout).toContain('offline');
  } finally {
    server.close();
  }

  // 4. Without --url, a multi-origin net.fetch app still refuses relative `answer fetch "/api/hello"`.
  const multiDir = resolve(parent, 'multi-origin-app');
  createApp(multiDir, { name: 'Multi Origin', bundleId: 'dev.exact.multiorigin' });
  writeFileSync(resolve(multiDir, 'app.contract'), `shape Greeting
  msg: string

component App
  resource greeting = hello() as shape Greeting
  view
    text greeting.msg testId="msg"
`);
  writeFileSync(resolve(multiDir, 'app.ts'), `export const grants = "net.fetch https://a.example\\nnet.fetch https://b.example";
export async function answer() {
  const res = await fetch("https://a.example/api/hello");
  return await res.json();
}
`);
  writeFileSync(resolve(multiDir, 'app.test.contract'), `test "multi origin refuses relative"
  answer fetch "/api/hello" with 200 {"msg":"x"}
  expect text "msg" == "x"
`);
  const refused = runExactSync(multiDir, ['test', 'web', 'app.test.contract']);
  expect(refused.status).not.toBe(0);
  expect(refused.stderr).toContain('needs exactly one net.fetch origin; found 2');
}, 180_000);
