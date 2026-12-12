import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, toNamespacedPath } from 'node:path';
import { appleArtifacts } from '../host/apple/build.mjs';
import { macAppGroup } from './agent-build.mjs';
import { resolveApp } from './app.mjs';
import { need } from './coverage.mjs';
import { cleanRemoteStore, parsePlainSecretGrants, validateSecretSteps, withSeedTempFile } from './agent-secrets.mjs';
import { storedScript } from './agent-web.mjs';
import { storeBase } from './agent-test.mjs';
import { judgeRelaunch, relaunchStore } from './verify.mjs';
import { contractTool } from './tools.mjs';

test('parsePlainSecretGrants separates plain secret.keep from presence-locked and secret.hold', () => {
  const { plain, presence } = parsePlainSecretGrants([
    'secret.keep castle.session',
    'development secret.keep dev.token',
    'secret.keep vault.key user-presence',
    'secret.keep opt.key biometry-any optional',
    'secret.hold process.secret',
    'net.fetch https://api.example.com',
  ].join('\n'));
  expect([...plain].sort()).toEqual(['castle.session', 'dev.token']);
  expect([...presence].sort()).toEqual(['opt.key', 'vault.key']);
});

test('validateSecretSteps enforces plain grants, rejects presence-locked and non-dev web, and never leaks values', () => {
  const grants = { known: true, plain: new Set(['castle.session']), presence: new Set(['vault.key']), nonDevWeb: false };
  const secretValue = 'SUPER-SENSITIVE-VALUE-999';
  expect(() => validateSecretSteps({
    secrets: [{ op: 'secret', name: 'castle.session', value: secretValue, line: 3 }],
    sessions: [],
    grants,
    host: 'web',
  })).not.toThrow();

  let ungranted = '';
  try {
    validateSecretSteps({
      secrets: [{ op: 'secret', name: 'other.token', value: secretValue, line: 4 }],
      sessions: [],
      grants,
      host: 'macos',
    });
  } catch (e) { ungranted = e.message; }
  expect(ungranted).toContain('line 4: secret requires a plain secret.keep grant for other.token');
  expect(ungranted).not.toContain(secretValue);

  let locked = '';
  try {
    validateSecretSteps({
      secrets: [{ op: 'secret', name: 'vault.key', value: secretValue, line: 5 }],
      sessions: [],
      grants,
      host: 'ios',
    });
  } catch (e) { locked = e.message; }
  expect(locked).toContain('presence-locked');
  expect(locked).not.toContain(secretValue);

  expect(() => validateSecretSteps({
    secrets: [{ op: 'secret', name: 'castle.session', value: secretValue, line: 6 }],
    sessions: [],
    grants: { ...grants, nonDevWeb: true },
    host: 'web',
  })).toThrow(/development web build/);
});

test('storedScript seeds #secret.<name> and enforces plainSecrets allowlist without echoing values', () => {
  const script = storedScript({
    EXACT_AGENT_STORAGE_FRESH: '1',
    EXACT_AGENT_STORED: JSON.stringify([['#secret.api.token', 'tok-42'], ['theme', '"dark"']]),
  }, 'http://127.0.0.1:4000');
  const local = new Map(), session = new Map();
  const fn = new Function('window', 'location', 'localStorage', 'sessionStorage', 'globalThis', script);
  const g = {};
  const win = {};
  win.top = win;
  fn(win, { origin: 'http://127.0.0.1:4000' }, { setItem: (k, v) => local.set(k, v) }, { setItem: (k, v) => session.set(k, v) }, g);
  expect(typeof g.__exactSeedStored).toBe('function');
  g.__exactSeedStored('exact.state.', 'exact.secret.', ['api.token']);
  expect(local.get('exact.secret.api.token')).toBe('tok-42');
  expect(local.get('exact.state.theme')).toBe('"dark"');
  expect(g.__exactSeedStored).toBeUndefined();

  // Ungranted secret refuses without echoing the secret value or writing earlier entries.
  const g2 = {}, written = new Map();
  const multi = storedScript({
    EXACT_AGENT_STORAGE_FRESH: '1',
    EXACT_AGENT_STORED: JSON.stringify([['#secret.ok.token', 'ok-1'], ['#secret.api.token', 'tok-42'], ['theme', '"dark"']]),
  }, 'http://127.0.0.1:4000');
  const fn2 = new Function('window', 'location', 'localStorage', 'sessionStorage', 'globalThis', multi);
  fn2(win, { origin: 'http://127.0.0.1:4000' }, { setItem: (k, v) => written.set(k, v) }, { setItem: (k, v) => written.set(k, v) }, g2);
  let err = '';
  try { g2.__exactSeedStored('exact.state.', 'exact.secret.', ['ok.token']); } catch (e) { err = e.message; }
  expect(err).toContain('api.token');
  expect(err).not.toContain('tok-42');
  expect(g2.__exactSeedError).toBe(err);
  expect(written.size).toBe(0);

  // Missing allowlist fails closed for secret entries while still allowing ordinary stored slots.
  const g3 = {}, written3 = new Map();
  fn2(win, { origin: 'http://127.0.0.1:4000' }, { setItem: (k, v) => written3.set(k, v) }, { setItem: (k, v) => written3.set(k, v) }, g3);
  let missingErr = '';
  try { g3.__exactSeedStored('exact.state.', 'exact.secret.'); } catch (e) { missingErr = e.message; }
  expect(missingErr).toContain('ok.token');
  expect(g3.__exactSeedError).toBe(missingErr);
  expect(written3.size).toBe(0);

  // Wasm boot extracts plain secret.keep grants from compat.inputs.grantCeiling and passes them to __exactSeedStored.
  const bootText = readFileSync(resolve(import.meta.dir, '../host/web/wasm/boot.js'), 'utf8');
  expect(bootText).toContain('__exactSeedStored?.(statePrefix(), "exact.secret.", plainSecretGrants(globalThis.exact.compat?.inputs?.grantCeiling))');
  const fnStart = bootText.indexOf('export function plainSecretGrants(');
  const fnEnd = bootText.indexOf('\n}\n', fnStart) + 2;
  const plainSecretGrants = new Function(`${bootText.slice(fnStart, fnEnd).replace(/^export /, '')}; return plainSecretGrants;`)();
  expect(plainSecretGrants([
    'secret.keep castle.session',
    'development secret.keep dev.token',
    'secret.keep vault.key user-presence',
    'secret.keep castle.session user-presence',
    'net.fetch https://api.example.com',
  ].join('\n'))).toEqual(['dev.token']);
  expect(plainSecretGrants(null)).toEqual([]);
});

test('withSeedTempFile removes temporary seed file even when staging throws', () => {
  let seen = '';
  expect(() => withSeedTempFile('[["#secret.a","v"]]', (file) => { seen = file; throw new Error('boom'); })).toThrow('boom');
  expect(seen.length).toBeGreaterThan(0);
  expect(Bun.file(seen).size).toBe(0);
});

test('cleanRemoteStore removes a simulator store from the data container and from an App Group\'s', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-clean-store-'));
  try {
    const data = join(dir, 'data'), group = join(dir, 'group'), at = (root, store) => join(root, 'Library/Caches/exact/com.x/agent', store);
    for (const root of [data, group]) for (const store of ['smoke', 'kept']) mkdirSync(at(root, store), { recursive: true });
    // `xcrun simctl get_app_container <udid> <app> <kind>` as it answers: the data container's path, or a line a group.
    writeFileSync(join(dir, 'xcrun'), `#!/bin/sh\nif [ "$5" = data ]; then echo '${data}'; else printf 'group.com.x\\t%s\\n' '${group}'; fi\n`, { mode: 0o755 });
    cleanRemoteStore({ host: 'ios', appId: 'com.x', store: 'smoke', udid: 'SIM', env: { ...process.env, PATH: `${dir}:${process.env.PATH}` } });
    for (const root of [data, group]) expect([existsSync(at(root, 'smoke')), existsSync(at(root, 'kept'))]).toEqual([false, true]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

need('plutil', process.platform === 'darwin' ? null : 'macOS reads a bundle\'s Info.plist')('a Mac drive\'s App Group is the launched bundle\'s', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-app-group-'));
  try {
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hello"\n');
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'grouped', app: { id: 'com.exact.grouped', name: 'grouped' } }));
    const app = resolveApp(dir), info = (bundle, keys) => {
      mkdirSync(resolve(bundle, 'Contents/MacOS'), { recursive: true });
      writeFileSync(resolve(bundle, 'Contents/Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict>${keys}</dict></plist>\n`);
      return resolve(bundle, 'Contents/MacOS/App');
    };
    info(appleArtifacts(app).bundle, '<key>ExactAppGroup</key><string>TEAM.com.exact.grouped.widgets</string>');
    expect(macAppGroup(app, {})).toBe('TEAM.com.exact.grouped.widgets');
    // `EXACT_MAC_BIN`: another bundle's own key, and a bare binary's none.
    expect(macAppGroup(app, { EXACT_MAC_BIN: info(join(dir, 'Other.app'), '<key>CFBundleName</key><string>Other</string>') })).toBe(null);
    expect(macAppGroup(app, { EXACT_MAC_BIN: join(dir, 'bare') })).toBe(null);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('storeBase resolves Windows LOCALAPPDATA scratch directory', () => {
  expect(storeBase('dev.exact.demo', 'windows', { LOCALAPPDATA: '/win/AppData/Local' })).toBe('/win/AppData/Local/exact/dev.exact.demo/agent');
});

test('verify treats seeded tests as writing storage for relaunch selection and judging', () => {
  const fresh = { ops: 0, texts: new Set(['Sign in']), resources: {}, slots: {} };
  const seeded = { name: 'signed in', store: 'verify.t0', failures: [], end: { ops: 0, reload: false, seeded: true, resources: { user: 'Ada' }, slots: {} } };
  expect(relaunchStore([seeded], fresh)).toBe(seeded);
  const verdict = judgeRelaunch(seeded, fresh, { texts: new Set(['Sign in']), resources: {}, slots: {} });
  expect(verdict.problems.some((p) => p.includes('lost'))).toBe(true);
});

test('contract test parses secret launch step, inherits top-level secret, and rejects duplicate/signed-in collision', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-secret-test-'));
  try {
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "ok"\n');
    const okFile = join(dir, 'ok.test.contract');
    writeFileSync(okFile, [
      'secret "castle.session" "top-token"',
      'test "inherits top"',
      '  expect text "a" == "ok"',
      'test "overrides with signed-in"',
      '  signed-in "castle.session" {"sub":"1"}',
      '  expect text "a" == "ok"',
    ].join('\n') + '\n');
    const compiler = contractTool({ targetDir: process.env.CARGO_TARGET_DIR });
    const r1 = spawnSync(compiler.cmd, [...compiler.pre, 'test', okFile, '--app', dir], { env: compiler.env, encoding: 'utf8' });
    expect(r1.status).toBe(0);
    const parsed = JSON.parse(r1.stdout);
    expect(parsed.tests[0].steps[0]).toMatchObject({ op: 'secret', name: 'castle.session', value: 'top-token' });
    expect(parsed.tests[1].steps.filter((s) => s.op === 'secret' || s.op === 'signed-in')).toHaveLength(1);
    expect(parsed.tests[1].steps[0].op).toBe('signed-in');

    const dupFile = join(dir, 'dup.test.contract');
    writeFileSync(dupFile, [
      'test "conflict"',
      '  secret "castle.session" "a"',
      '  signed-in "castle.session" {"sub":"1"}',
    ].join('\n') + '\n');
    const r2 = spawnSync(compiler.cmd, [...compiler.pre, 'test', dupFile, '--app', dir], { env: compiler.env, encoding: 'utf8' });
    expect(r2.status).not.toBe(0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// Through `runTests` itself, its session stubbed. The page is served elsewhere, so this copy of the app may be no build
// of it: app.ts's grants are the page's once a build here recorded them and they read, and a web output's only when
// its marker names this app. An app named in the checkout shares that output with the app built there last.
test('a served page\'s secret step is checked against the grants a build of this app recorded, and by the page alone with none', () => {
  const root = resolve(import.meta.dir, '..');
  mkdirSync(join(root, 'target'), { recursive: true });
  const dir = mkdtempSync(join(root, 'target/secret-step-test-'));
  const file = join(dir, 'app.test.contract'), named = join(dir, 'named.test.contract'), script = join(dir, 'check.mjs'), agent = JSON.stringify(join(root, 'scripts/agent.mjs'));
  const granting = "export const api = import.meta.env.API_URL ?? 'https://api.example.test';\nexport const grants = 'secret.keep castle.session';\n";
  writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'Test', app: { id: 'com.exact.test', name: 'Test' }, env: ['API_URL'] }));
  writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "ok" testId="a"\n');
  writeFileSync(join(dir, 'app.ts'), granting);
  writeFileSync(file, 'test "granted"\n  secret "castle.session" "token"\n  expect tree has "a"\ntest "not granted"\n  secret "castle.other" "token"\n  expect tree has "a"\n');
  writeFileSync(named, 'test "granted"\n  secret "fieldnotes.revision" "token"\n');
  // A web output as a build of the app `id` leaves it, granting `name`.
  const output = (at, id, name) => {
    mkdirSync(join(dir, at, '.gen'), { recursive: true });
    writeFileSync(join(dir, at, '.exact-build.json'), JSON.stringify({ exactBuild: 1, app: { id } }));
    writeFileSync(join(dir, at, '.gen/admission-data.js'), `export const plainSecretGrants=${JSON.stringify([name])};\nexport const grants=["secret.keep ${name}"];\n`);
    return join(dir, at);
  };
  const other = output('other', 'com.exact.other', 'some.name'), own = output('own', 'com.exact.test', 'castle.session');
  const record = JSON.stringify({ modules: [['app.ts', toNamespacedPath(join(dir, 'app.ts'))]], types: [], edges: [] });
  writeFileSync(script, `
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
    import * as agent from ${agent};
    let seeds = [];
    mock.module(${agent}, () => ({...agent, open: async ({env}) => {
      seeds.push(env.EXACT_AGENT_STORED);
      const s = {
        host: 'web', now: 0, session: 'main',
        tree: async () => ({nodes: [{id: 1, depth: 0, type: 'Text', props: {testId: 'a', text: 'ok'}}]}),
        state: async () => ({slots: {}, failures: {}, failed: {}, mutationRequests: 0, pending: []}),
        op: async (req) => req.op === 'state' ? s.state() : {lines: [], next: 0, clock: 0},
        clock: async () => ({settled: true}),
        landed: (r) => r, declaration: async () => null, logs: async () => ({lines: []}), close: async () => {},
      };
      return s;
    }}));
    const {runTests} = await import(${JSON.stringify(join(root, 'scripts/agent-test.mjs'))});
    const run = async (options) => { seeds = []; return (await runTests({host: 'web', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(file)}, url: 'http://127.0.0.1:9/', webDist: ${JSON.stringify(other)}, ...options})).results.map((t) => t.failures); };
    const seed = (name) => JSON.stringify([['#secret.' + name, 'token']]);
    const both = [seed('castle.session'), seed('castle.other')], refused = [[], ['not granted: line 5: secret requires a plain secret.keep grant for castle.other']];
    const source = (text) => writeFileSync(${JSON.stringify(join(dir, 'app.ts'))}, text);
    // No build here, beside another app's web output: the page opens with each seed, and its own build refuses a
    // name it does not grant.
    assert.deepEqual([await run(), seeds], [[[], []], both]);
    // The same for an app the checkout names, whose web output is the one every such app is built into.
    process.env.EXACT_WEB_DIST = ${JSON.stringify(other)};
    assert.deepEqual([await run({app: 'fieldnotes', file: ${JSON.stringify(named)}, webDist: undefined, env: {HOME: ${JSON.stringify(dir)}}}), seeds], [[[]], [seed('fieldnotes.revision')]]);
    delete process.env.EXACT_WEB_DIST;
    // A module list a build here recorded: app.ts's grants are the page's.
    mkdirSync(${JSON.stringify(join(dir, '.exact'))}, {recursive: true});
    writeFileSync(${JSON.stringify(join(dir, '.exact/typescript-inputs.json'))}, ${JSON.stringify(record)});
    assert.deepEqual([await run(), seeds], [refused, [seed('castle.session')]]);
    // An app.ts that does not parse, and one whose setting has no value, say nothing of the page's grants.
    source('export const grants = ;\\n');
    assert.deepEqual([await run(), seeds], [[[], []], both]);
    source(${JSON.stringify(granting.replace(" ?? 'https://api.example.test'", ''))});
    assert.deepEqual([await run(), seeds], [[[], []], both]);
    // With no module list, a web output whose marker names this app gives its grants.
    rmSync(${JSON.stringify(join(dir, '.exact'))}, {recursive: true});
    assert.deepEqual([await run({webDist: ${JSON.stringify(own)}}), seeds], [refused, [seed('castle.session')]]);
  `);
  try {
    const r = spawnSync(process.execPath, [script], { cwd: root, encoding: 'utf8', timeout: 110_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

// An ungranted secret on a served JS page (absolute --url, no local grant record) fails only its test and lets later tests run.
test('an ungranted secret on a served JS page fails only its test and continues the run', async () => {
  const { webCompiler } = await import('../host/web-js/module.mjs');
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const { runTests } = await import('./agent-test.mjs');
  const root = resolve(import.meta.dir, '..');
  mkdirSync(join(root, 'target'), { recursive: true });
  const dir = mkdtempSync(join(root, 'target/served-secret-test-'));
  const remote = join(dir, 'remote'), local = join(dir, 'local'), dist = join(dir, 'dist');
  let server;
  try {
    mkdirSync(remote, { recursive: true });
    mkdirSync(local, { recursive: true });
    writeFileSync(join(remote, 'app.json'), JSON.stringify({ name: 'Served Secret', app: { id: 'com.exact.served-secret', name: 'Served Secret' }, host: { web: {} } }));
    writeFileSync(join(remote, 'app.contract'), 'component App\n  resource who = who() as shape string else empty()\n  view\n    text who testId="a"\n');
    writeFileSync(join(remote, 'app.ts'), "export const grants = 'secret.keep castle.session';\nexport function answer(_source: string, _args: unknown[], store: { get(k: string): string | null }): any { return store.get('castle.session') ?? 'none'; }\n");
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'served-secret', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: remote }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dist, /\.\w+$/.test(path) ? path.slice(1) : 'index.html'));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    // Local copy has no app.ts or local web output marker, so grants are unknown locally and enforced by the served page.
    writeFileSync(join(local, 'app.json'), JSON.stringify({ name: 'Served Secret', app: { id: 'com.exact.served-secret', name: 'Served Secret' }, host: { web: {} } }));
    writeFileSync(join(local, 'app.contract'), 'component App\n  resource who = who() as shape string else empty()\n  view\n    text who testId="a"\n');
    const file = join(local, 'app.test.contract');
    writeFileSync(file, [
      'test "ungranted secret"',
      '  secret "castle.other" "super-secret-value"',
      '  expect text "a" == "none"',
      'test "granted secret continues"',
      '  secret "castle.session" "good-token"',
      '  expect text "a" == "good-token"',
    ].join('\n') + '\n');
    const started = Date.now();
    const res = await runTests({ host: 'web', app: local, file, url: server.url.href, webDist: join(dir, 'unused-dist'), noCache: true });
    expect(Date.now() - started).toBeLessThan(25_000);
    expect(res.passed).toBe(1);
    expect(res.failed).toBe(1);
    expect(res.results.map((r) => [r.name, r.failures.length])).toEqual([['ungranted secret', 1], ['granted secret continues', 0]]);
    expect(res.results[0].failures[0]).toContain('stored: secret "castle.other" requires a plain secret.keep grant');
    expect(res.results[0].failures[0]).not.toContain('super-secret-value');
  } finally {
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
