import { beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from '../game/new.mjs';
import { appleArtifacts } from '../host/apple/build.mjs';
import { writePackagedReceipt } from '../host/windows/build.mjs';
import { recordBuiltSettings } from '../js/bake/src/__exact_env.mjs';
import { androidBinary } from './agent-android.mjs';
import { openStdio } from './agent-stdio.mjs';
import { faultGrants, faultRequest, fetchOrigins, nativeFetchOrigins, resolveFaultPrefix, resolveNativeFaultOrigins } from './agent-test.mjs';
import { executableName, linuxBinary, resolveApp, withManifest } from './app.mjs';
import { EXE } from './paths.mjs';
import { builtContract, compilerCargo, ROOT } from './tools.mjs';

const AGENT_MODULE = JSON.stringify(fileURLToPath(new URL('./agent.mjs', import.meta.url)));
const AGENT_TEST_MODULE = JSON.stringify(fileURLToPath(new URL('./agent-test.mjs', import.meta.url)));
const stubAgentHeader = `
  import assert from 'node:assert/strict';
  import { mock } from 'bun:test';
  import * as agent from ${AGENT_MODULE};
  const stubOpen = (open) => mock.module(${AGENT_MODULE}, () => ({ ...agent, open }));
`;

const machoHeader = Buffer.from('cffaedfe' + '00'.repeat(28), 'hex');

beforeAll(() => {
  const targetDir = process.env.CARGO_TARGET_DIR;
  const debug = targetDir ? resolve(ROOT, targetDir, 'debug', `contract${EXE}`) : undefined;
  if (builtContract(process.env, debug ? { debug } : {})) return;
  const build = compilerCargo('build', process.env, targetDir);
  const r = spawnSync(build.cmd, build.pre, { cwd: ROOT, env: build.env, encoding: 'utf8', timeout: 300_000 });
  expect(r.status, r.stderr || r.error?.message).toBe(0);
}, 300_000);

const ISOLATED_ENV_KEYS = [
  'CARGO_TARGET_DIR', 'EXACT_APPLE_OUTPUT', 'EXACT_BAKE_OUTPUT', 'EXACT_UPDATE_TRUST', 'EXACT_WINDOWS_OUTPUT',
  'EXACT_BACKEND_ORIGIN', 'PORT', 'EXACT_IOS_SIM_ARCH', 'EXACT_LINUX_BIN', 'EXACT_ANDROID_BIN',
  'EXACT_MAC_BIN', 'EXACT_WINDOWS_BIN', 'EXACT_ANDROID_READER', 'EXACT_WEB_DIST', 'EXACT_APP_DIR',
];
function cleanChildEnv(overrides = {}) {
  const env = { ...process.env };
  for (const k of ISOLATED_ENV_KEYS) delete env[k];
  for (const [k, v] of Object.entries(overrides)) {
    if (v === undefined) delete env[k];
    else env[k] = v;
  }
  return env;
}

test('net.fetch loopback grants match loopback fault prefixes without warning and diagnose path aliases (#2298)', () => {
  const warnings = [], dir = mkdtempSync(join(tmpdir(), 'exact-loopback-origins-'));
  try {
    mkdirSync(join(dir, '.gen'), { recursive: true });
    mkdirSync(join(dir, '.exact'), { recursive: true });
    writeFileSync(join(dir, 'app.json'), '{}');
    writeFileSync(join(dir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(dir, 'app.ts')]], types: [] }));
    writeFileSync(join(dir, '.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "development net.fetch loopback", ["fetch-loopback"]]] };');
    writeFileSync(join(dir, 'app.ts'), "export const grants = 'net.fetch loopback';\n");
    expect(fetchOrigins(dir)).toEqual(['loopback']);
    expect(nativeFetchOrigins(dir, {})).toEqual(['loopback']);
    for (const prefix of ['http://127.0.0.1:56886/blank.html', 'http://127.2.3.4:8080/a', 'http://localhost:3000/api', 'https://[::1]:8443/x', 'http://127.0.0.1:']) {
      expect(faultRequest('fail', ['fetch', prefix], ['loopback'], s => warnings.push(s))).toEqual({ op: 'prefer', faults: { fail: prefix } });
    }
    expect(warnings).toEqual([]);
    for (const prefix of ['http://example.com/a', 'http://127.0.0.1.evil.com/a', 'ftp://localhost/a']) {
      faultRequest('fail', ['fetch', prefix], ['loopback'], s => warnings.push(s));
    }
    expect(warnings).toHaveLength(3);
    expect(() => faultRequest('fail', ['fetch', '/x'], ['loopback'])).toThrow(/loopback grant names no port/);
    expect(() => faultRequest('pass', ['fetch', 'backend'], ['loopback'])).toThrow(/loopback grant names no port/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('net.fetch self resolves relative path and self aliases on web and refuses native (#2317)', () => {
  const warnings = [], dir = mkdtempSync(join(tmpdir(), 'exact-self-origins-'));
  try {
    mkdirSync(join(dir, '.gen'), { recursive: true });
    mkdirSync(join(dir, '.exact'), { recursive: true });
    writeFileSync(join(dir, 'app.json'), '{}');
    writeFileSync(join(dir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(dir, 'app.ts')]], types: [] }));
    writeFileSync(join(dir, '.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch self", ["fetch-self"]]] };');
    writeFileSync(join(dir, 'app.ts'), "export const grants = 'net.fetch self';\n");
    expect(fetchOrigins(dir)).toEqual(['self']);
    expect(nativeFetchOrigins(dir, {})).toEqual(['self']);

    expect(resolveFaultPrefix('self', ['self'], s => warnings.push(s), { host: 'web' })).toBe('/');
    expect(resolveFaultPrefix('self/api/items', ['self'], s => warnings.push(s), { host: 'web' })).toBe('/api/items');
    expect(resolveFaultPrefix('/api/items', ['self'], s => warnings.push(s), { host: 'web' })).toBe('/api/items');
    expect(resolveFaultPrefix('backend/api', ['http://127.0.0.1:4790'], s => warnings.push(s), { host: 'web' })).toBe('http://127.0.0.1:4790/api');
    expect(warnings).toEqual([]);

    expect(() => resolveFaultPrefix('/api/items', ['self'], () => {}, { host: 'ios' })).toThrow(/only available on web/);
    expect(() => resolveFaultPrefix('self', ['self'], () => {}, { host: 'macos' })).toThrow(/only available on web/);
    expect(() => resolveFaultPrefix('self/api/items', ['self', 'https://api.example.com'], () => {}, { host: 'ios' })).toThrow(/only available on web/);
    expect(() => resolveFaultPrefix('/api/items', ['self', 'https://api.example.com'], () => {}, { host: 'web' })).toThrow(/ambiguous between net\.fetch self/);
    expect(resolveFaultPrefix('self/api/items', ['self', 'https://api.example.com'], () => {}, { host: 'web' })).toBe('/api/items');
    expect(() => resolveFaultPrefix('self/api', ['https://api.example.com'], () => {}, { host: 'web' })).toThrow(/requires a net\.fetch self grant/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('faultGrants reads net.fetch grants under --url when webDist or EXACT_WEB_DIST names a build (#2569)', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-url-grants-'));
  try {
    mkdirSync(join(dir, '.gen'), { recursive: true });
    writeFileSync(join(dir, '.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch self", ["fetch-self"]]] };');
    expect(faultGrants({ host: 'web', url: undefined, webDist: dir, env: {} })).toEqual(['self']);
    expect(faultGrants({ host: 'web', url: 'http://127.0.0.1:4123/', webDist: dir, env: {} })).toEqual(['self']);
    expect(faultGrants({ host: 'web', url: 'http://127.0.0.1:4123/', webDist: undefined, env: { EXACT_WEB_DIST: dir } })).toEqual(['self']);
    expect(faultGrants({ host: 'web', url: 'http://127.0.0.1:4123/', webDist: undefined, env: {} })).toEqual([]);
    expect(faultGrants({ host: 'ios', url: undefined, webDist: dir, env: { EXACT_WEB_DIST: dir } })).toEqual([]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a fault prefix past a granted origin matches it only at a path boundary, as the host matches a URL', async () => {
  const { prefixMatchesGrants } = await import('./agent-origins.mjs');
  const granted = ['http://localhost:3000', 'https://api.example.com'];
  for (const prefix of ['http://localhost:3000', 'http://localhost:3000/api', 'http://localhost:30', 'https://api.example.com/v1'])
    expect(prefixMatchesGrants(prefix, granted)).toBe(true);
  // No URL under a granted origin starts with these, so the fault changes nothing (host/web/faults.js `url.startsWith(prefix)`).
  for (const prefix of ['http://localhost:30001/api', 'https://api.example.com.evil/v1', 'https://api.example.comx'])
    expect(prefixMatchesGrants(prefix, granted)).toBe(false);
  expect(prefixMatchesGrants('https://api.example.com:44', ['https://api.example.com:443'])).toBe(true);
  expect(prefixMatchesGrants('https://api.example.com:44', ['https://*.example.com:443'])).toBe(true);
  expect(prefixMatchesGrants('https://api.example.com:44', ['https://api.example.com:8443'])).toBe(false);
});

test('runTests skips tests scoped to another host before resolving fetch faults, counting fresh, or launching (#3609)', () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-scope-')));
  try {
    const dir = join(parent, 'rustapp');
    createApp(dir, { rust: true });
    const webFile = join(dir, 'web.test.contract');
    writeFileSync(webFile, [
      'test "offline shows the seed" on web',
      '  fail fetch "/api/"',
      '  expect state ready == true',
      'test "second web test" on web',
      '  fresh',
      '  expect state ready == true',
      '',
    ].join('\n'));
    const iosFile = join(dir, 'ios.test.contract');
    writeFileSync(iosFile, [
      'test "ios only" on ios',
      '  fresh',
      '  fail fetch "/api/"',
      '  expect state ready == true',
      '',
    ].join('\n'));
    const mixedFile = join(dir, 'mixed.test.contract');
    writeFileSync(mixedFile, [
      'test "web only" on web',
      '  fail fetch "self/api"',
      '  expect state ready == true',
      'test "native runs"',
      '  expect state ready == true',
      '',
    ].join('\n'));
    const badNativeFile = join(dir, 'bad-native.test.contract');
    writeFileSync(badNativeFile, 'test "self on native"\n  fail fetch "self/api"\n  expect state ready == true\n');
    const selfApp = join(parent, 'selfapp');
    createApp(selfApp);
    mkdirSync(join(selfApp, '.exact'), { recursive: true });
    mkdirSync(join(selfApp, 'dist/.gen'), { recursive: true });
    writeFileSync(join(selfApp, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(selfApp, 'app.ts')]], types: [] }));
    writeFileSync(join(selfApp, 'dist/.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch self", ["fetch-self"]]] };');
    writeFileSync(join(selfApp, 'app.ts'), "export const grants = 'net.fetch self';\nexport const greeting = () => ({ text: 'hi' });\n");
    const fixtureEnv = {
      CARGO_TARGET_DIR: join(parent, 'target'),
      XDG_CACHE_HOME: join(parent, 'cache'),
      EXACT_UPDATE_TRUST: 'development',
      EXACT_BUN_LOADED: '',
    };
    const script = join(parent, 'check.mjs');
    writeFileSync(script, stubAgentHeader + `
      let opens = 0;
      const fakeSession = (host = 'ios') => ({
        host, now: 0,
        op: async (req) => req?.op === 'boxes'
          ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} }
          : req?.op === 'tree' ? { nodes: [] } : { clock: 0, lines: [] },
        clock: async () => ({}),
        state: async () => ({ mutationRequests: 0, slots: { ready: true } }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      stubOpen(async () => { opens++; throw new Error('host launch must not be reached'); });
      const { runTests } = await import(${AGENT_TEST_MODULE});
      const env = ${JSON.stringify(fixtureEnv)};

      const seen = [];
      const allSkipped = await runTests({ host: 'ios', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(webFile)}, env, atResult: (r) => seen.push(r) });
      assert.equal(opens, 0);
      assert.deepEqual(
        { passed: allSkipped.passed, failed: allSkipped.failed, skipped: allSkipped.skipped, results: allSkipped.results },
        { passed: 0, failed: 0, skipped: 2, results: [
          { name: 'offline shows the seed', index: 0, failures: [], notes: [], skipped: 'on web' },
          { name: 'second web test', index: 1, failures: [], notes: [], skipped: 'on web' },
        ] },
      );
      assert.deepEqual(seen, allSkipped.results);

      // The rule holds on the web too: an \`on ios\` test's fetch fault is not resolved there.
      const webSeen = [];
      const webSkipped = await runTests({ host: 'web', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(iosFile)}, env, atResult: (r) => webSeen.push(r) });
      assert.equal(opens, 0);
      assert.deepEqual(
        { passed: webSkipped.passed, failed: webSkipped.failed, skipped: webSkipped.skipped, results: webSkipped.results },
        { passed: 0, failed: 0, skipped: 1, results: [
          { name: 'ios only', index: 0, failures: [], notes: [], skipped: 'on ios' },
        ] },
      );
      assert.deepEqual(webSeen, webSkipped.results);

      stubOpen(async () => { opens++; return fakeSession(); });
      const mixed = await runTests({ host: 'ios', app: ${JSON.stringify(selfApp)}, file: ${JSON.stringify(mixedFile)}, env });
      assert.equal(opens, 1);
      assert.equal(mixed.passed, 1);
      assert.equal(mixed.failed, 0);
      assert.equal(mixed.skipped, 1);
      assert.deepEqual(mixed.results[0], { name: 'web only', index: 0, failures: [], notes: [], skipped: 'on web' });
      assert.equal(mixed.results[1].name, 'native runs');
      assert.equal(mixed.results[1].index, 1);
      assert.deepEqual(mixed.results[1].failures, []);

      // One-sidedness: an unscoped test with a web-only prefix still fails loudly on native before launching.
      let threw = null;
      try {
        await runTests({ host: 'ios', app: ${JSON.stringify(selfApp)}, file: ${JSON.stringify(badNativeFile)}, env });
      } catch (e) { threw = e.message; }
      assert.match(threw ?? '', /only available on web/);
      assert.equal(opens, 1);

      // In-scope fetch faults still rewrite in place on \`tests\` and reach \`open\`.
      const openedFailFetch = [];
      stubOpen(async (opts) => { opens++; openedFailFetch.push(opts.failFetch); return fakeSession(opts.host); });
      const webMixed = await runTests({ host: 'web', app: ${JSON.stringify(selfApp)}, webDist: ${JSON.stringify(join(selfApp, 'dist'))}, file: ${JSON.stringify(mixedFile)}, env, noCache: true });
      assert.equal(webMixed.passed, 2);
      assert.equal(webMixed.failed, 0);
      assert.equal(webMixed.skipped, 0);
      assert.deepEqual(openedFailFetch, ['/api', undefined]);
    `);
    const childEnv = cleanChildEnv({
      CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR,
      EXACT_UPDATE_TRUST: 'development',
    });
    const r = spawnSync(process.execPath, [script], { env: childEnv, encoding: 'utf8', timeout: 30_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
    expect(r.stderr).not.toContain('fresh: reseeding');
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 30_000);

test('nativeFetchOrigins reads built Rust crate grants for ios, macos, linux, android and windows, isolated per host and binary (#3609)', () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-rust-origins-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
  const compatDoc = (appId, platform, ceiling, extra = {}, embedded = {}) => ({
    id: '0'.repeat(32),
    inputs: { app: appId, platform, grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling, ...extra },
    target: 'fixture-target',
    ...(Object.keys(embedded).length ? { embedded } : {}),
  });
  try {
    const dir = join(parent, 'rustshop');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const scoped = withTarget(app);
    const env = {
      CARGO_TARGET_DIR: targetDir,
      EXACT_APPLE_OUTPUT: join(parent, 'apple-out'),
      EXACT_BAKE_OUTPUT: join(parent, 'bake-out'),
      EXACT_WINDOWS_OUTPUT: join(parent, 'win-out'),
      EXACT_UPDATE_TRUST: 'development',
    };
    const origin = 'http://127.0.0.1:9', grants = `net.fetch ${origin}\n`;

    // Before any native build exists, no origin is invented from regex scanning.
    expect(nativeFetchOrigins(app, env, { host: 'ios' })).toEqual([]);
    // Non-simulator destinations ignore an invalid EXACT_IOS_SIM_ARCH.
    expect(() => appleArtifacts(scoped, { destination: 'macos', env: { ...env, EXACT_IOS_SIM_ARCH: 'bogus' } })).not.toThrow();
    expect(() => appleArtifacts(scoped, { destination: 'ios', env: { ...env, EXACT_IOS_SIM_ARCH: 'bogus' } })).not.toThrow();
    expect(() => appleArtifacts(scoped, { destination: 'ios-simulator', env: { ...env, EXACT_IOS_SIM_ARCH: 'bogus' } })).toThrow(/unsupported iOS simulator architecture/);

    // iOS simulator receipt (bundle/receipt.json, as assembleIOS writes it).
    const iosBundle = appleArtifacts(scoped, { destination: 'ios-simulator', env }).bundle;
    put(join(iosBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(app.id, 'ios', grants) } }));
    expect(nativeFetchOrigins(app, env, { host: 'ios' })).toEqual([origin]);
    expect(nativeFetchOrigins(dir, env, { host: 'ios' })).toEqual([origin]);
    // Scoping CARGO_TARGET_DIR preserves `withManifest` prototype properties and never invokes lazy getters.
    const spyApp = Object.create(withManifest(app, app.manifest), {
      target: { get() { throw new Error('app.target getter must not run'); }, enumerable: true },
      workspace: { get() { throw new Error('app.workspace getter must not run'); }, enumerable: true },
      gpuWorkspace: { get() { throw new Error('app.gpuWorkspace getter must not run'); }, enumerable: true },
      hasGpu: { get() { throw new Error('app.hasGpu getter must not run'); }, enumerable: true },
      modules: { get() { throw new Error('app.modules getter must not run'); }, enumerable: true },
    });
    expect(nativeFetchOrigins(spyApp, env, { host: 'ios' })).toEqual([origin]);
    expect(existsSync(join(dir, '.exact/shells'))).toBe(false);
    // Host isolation: an iOS simulator receipt does not bleed into macOS or iOS device.
    expect(nativeFetchOrigins(app, env, { host: 'macos' })).toEqual([]);
    expect(nativeFetchOrigins(app, env, { host: 'ios', device: true })).toEqual([]);

    // Wrong app id in a receipt is ignored.
    const phoneBundle = appleArtifacts(scoped, { destination: 'ios', env }).bundle;
    put(join(phoneBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc('com.other.app', 'ios', 'net.fetch http://127.0.0.1:4444\n') } }));
    expect(nativeFetchOrigins(app, env, { host: 'ios', device: true })).toEqual([]);
    put(join(phoneBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(app.id, 'ios', grants) } }));
    expect(nativeFetchOrigins(app, env, { host: 'ios', device: true })).toEqual([origin]);

    // macOS bundle receipt, plus EXACT_MAC_BIN override.
    const macBundle = appleArtifacts(scoped, { destination: 'macos', env }).bundle;
    put(join(macBundle, 'Contents/Resources/receipt.json'), JSON.stringify({ build: { compat: compatDoc(app.id, 'macos', grants) } }));
    expect(nativeFetchOrigins(app, env, { host: 'macos' })).toEqual([origin]);
    const customMacBin = join(parent, 'custom/Shop.app/Contents/MacOS/Shop');
    put(customMacBin, Buffer.concat([machoHeader, Buffer.from(JSON.stringify(compatDoc(app.id, 'macos', 'net.fetch http://127.0.0.1:4123\n')))]));
    expect(nativeFetchOrigins(app, { ...env, EXACT_MAC_BIN: customMacBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4123']);

    // An explicit empty grantCeiling on the selected receipt stops fallback to a stale bake receipt.
    const bakeFile = join(env.EXACT_BAKE_OUTPUT, `ios-${appleArtifacts(scoped, { destination: 'ios-simulator', env }).target}.json`);
    put(bakeFile, JSON.stringify(compatDoc(app.id, 'ios', 'net.fetch http://127.0.0.1:7777\n')));
    put(join(iosBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(app.id, 'ios', '') } }));
    expect(nativeFetchOrigins(app, env, { host: 'ios' })).toEqual([]);
    put(join(iosBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(app.id, 'ios', grants) } }));

    // Linux: recordBuiltSettings binds embedded grants to the executable's SHA-256.
    const linuxBin = linuxBinary(scoped);
    const linuxOut = join(targetDir, 'host-dev/build/rustshop-linux/0123456789abcdef/out');
    put(join(linuxOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', grants)));
    put(linuxBin, readFileSync(join(linuxOut, 'compat.json')));
    put(`${linuxBin}.d`, `${linuxBin}: ${join(linuxOut, 'compat.json')}\n`);
    recordBuiltSettings(linuxBin, spyApp);
    expect(nativeFetchOrigins(app, env, { host: 'linux' })).toEqual([origin]);
    // An interrupted rebuild that overwrites OUT_DIR/compat.json without relinking leaves the bound binary on its built grants.
    put(join(linuxOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', 'net.fetch http://127.0.0.1:19\n')));
    expect(nativeFetchOrigins(app, env, { host: 'linux' })).toEqual([origin]);
    // Replacing the binary without re-binding its settings refuses rather than trusting an unbound .d compat.json.
    put(linuxBin, 'linux-bin-v2');
    expect(() => nativeFetchOrigins(app, env, { host: 'linux' })).toThrow(/no grant record bound to its bytes.*rebuild/);
    put(linuxBin, readFileSync(join(linuxOut, 'compat.json')));
    recordBuiltSettings(linuxBin, scoped);
    expect(nativeFetchOrigins(app, env, { host: 'linux' })).toEqual(['http://127.0.0.1:19']);
    // Restore port 9 for the host-omitted check below.
    put(join(linuxOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', grants)));
    put(linuxBin, readFileSync(join(linuxOut, 'compat.json')));
    recordBuiltSettings(linuxBin, scoped);

    // Android headless (via .d -> .settings.json) and Android APK (via out -> .settings.json, as assembleApk calls it).
    const droidBin = androidBinary(scoped, undefined, false);
    const droidOut = join(targetDir, 'aarch64-linux-android/host-dev/build/rustshop-linux/fedcba9876543210/out');
    put(join(droidOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'android', grants)));
    put(droidBin, readFileSync(join(droidOut, 'compat.json')));
    put(`${droidBin}.d`, `${droidBin}: ${join(droidOut, 'compat.json')}\n`);
    recordBuiltSettings(droidBin, scoped);
    expect(nativeFetchOrigins(app, env, { host: 'android', reader: false })).toEqual([origin]);
    const apk = androidBinary(scoped, undefined, true);
    const apkOut = join(parent, 'apk-bake-out');
    put(join(apkOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'android', 'net.fetch http://127.0.0.1:99\n')));
    put(apk, 'apk-bytes');
    recordBuiltSettings(apk, scoped, apkOut);
    expect(nativeFetchOrigins(app, env, { host: 'android', reader: true })).toEqual(['http://127.0.0.1:99']);
    expect(nativeFetchOrigins(app, { ...env, EXACT_ANDROID_READER: '1' }, { host: 'android' })).toEqual(['http://127.0.0.1:99']);
    // EXACT_ANDROID_BIN naming a headless binary stays headless even when EXACT_ANDROID_READER=1 is set.
    const customDroidBin = join(parent, 'custom-droid-headless');
    const customDroidBuild = {
      version: 1,
      compat: compatDoc(app.id, 'android', 'net.fetch http://127.0.0.1:55\n'),
      products: [{ path: customDroidBin, sha256: new Bun.CryptoHasher('sha256').update('custom-droid').digest('hex') }],
    };
    put(customDroidBin, 'custom-droid');
    put(join(env.EXACT_BAKE_OUTPUT, 'android-custom.build.json'), JSON.stringify(customDroidBuild));
    expect(nativeFetchOrigins(app, { ...env, EXACT_ANDROID_READER: '1', EXACT_ANDROID_BIN: customDroidBin }, { host: 'android' })).toEqual(['http://127.0.0.1:55']);
    // An APK whose bytes no longer match its bound settings refuses rather than reading an unbound staged compat.json.
    put(apk, 'apk-bytes-v2');
    expect(() => nativeFetchOrigins(app, env, { host: 'android', reader: true })).toThrow(/no grant record bound to its bytes.*rebuild/);
    recordBuiltSettings(apk, scoped, apkOut);

    // Windows: compat.json beside the packaged executable requires a matching receipt.json (.exe + compat.json digests).
    const winExe = join(env.EXACT_WINDOWS_OUTPUT, `${executableName(app)}.exe`);
    const winCompat = join(env.EXACT_WINDOWS_OUTPUT, 'compat.json');
    const winReceipt = join(env.EXACT_WINDOWS_OUTPUT, 'receipt.json');
    const shaOf = (text) => new Bun.CryptoHasher('sha256').update(text).digest('hex');
    put(winExe, 'win-exe');
    put(winCompat, JSON.stringify(compatDoc(app.id, 'windows', grants)));
    // Missing, corrupt, product-less, exe-mismatched, or compat-mismatched receipt.json refuses under strict mode.
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*receipt\.json.*rebuild/);
    put(winReceipt, '{broken');
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*receipt\.json.*rebuild/);
    put(winReceipt, JSON.stringify({ build: { backendOrigin: null, products: [] } }));
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*receipt\.json.*rebuild/);
    put(winReceipt, JSON.stringify({
      build: { backendOrigin: null, products: [{ path: `${executableName(app)}.exe`, sha256: 'f'.repeat(64) }] },
    }));
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*receipt\.json.*rebuild/);
    // Matching .exe digest alone without matching compatSha256 (e.g. another build's compat.json) still refuses.
    put(winReceipt, JSON.stringify({
      build: { backendOrigin: null, products: [{ path: `${executableName(app)}.exe`, sha256: shaOf('win-exe') }] },
    }));
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*compat\.json.*rebuild/);
    writePackagedReceipt(app, {
      backendOrigin: null,
      compat: compatDoc(app.id, 'windows', grants),
      products: [{ path: `${app.crate('windows')}.exe`, sha256: shaOf('win-exe') }],
    }, env.EXACT_WINDOWS_OUTPUT);
    expect(nativeFetchOrigins(app, env, { host: 'windows' })).toEqual([origin]);
    // Swapping compat.json beside the packaged executable invalidates compatSha256 and refuses.
    put(winCompat, JSON.stringify(compatDoc(app.id, 'windows', 'net.fetch http://127.0.0.1:9999\n')));
    expect(() => nativeFetchOrigins(app, env, { host: 'windows' })).toThrow(/no grant record bound to its bytes.*compat\.json.*rebuild/);
    put(winCompat, JSON.stringify(compatDoc(app.id, 'windows', grants)));
    writePackagedReceipt(app, {
      backendOrigin: null,
      compat: compatDoc(app.id, 'windows', grants),
      products: [{ path: `${app.crate('windows')}.exe`, sha256: shaOf('win-exe') }],
    }, env.EXACT_WINDOWS_OUTPUT);
    expect(nativeFetchOrigins(app, env, { host: 'windows' })).toEqual([origin]);

    // Prefix resolution and literal warning check on every resolved origin.
    const warnings = [];
    for (const [host, opts] of [['ios', { host: 'ios' }], ['macos', { host: 'macos' }], ['android', { host: 'android', reader: false }], ['windows', { host: 'windows' }]]) {
      const origins = nativeFetchOrigins(app, env, opts);
      expect(resolveFaultPrefix('/api/', origins, s => warnings.push(s), { host })).toBe(`${origin}/api/`);
      expect(resolveFaultPrefix(`${origin}/`, origins, s => warnings.push(s), { host })).toBe(`${origin}/`);
    }
    expect(warnings).toEqual([]);
    resolveFaultPrefix('http://127.0.0.1:8888/', nativeFetchOrigins(app, env, { host: 'ios' }), s => warnings.push(s), { host: 'ios' });
    expect(warnings).toEqual([`warning: fetch fault prefix "http://127.0.0.1:8888/" matches no granted origin (${origin}); it will not intercept the backend`]);

    // Host-omitted nativeFetchOrigins still finds a built Rust-only receipt.
    expect(nativeFetchOrigins(app, env)).toEqual([origin]);

    // Declared source URLs with uppercase hosts or default ports normalize and never duplicate the baked ceiling.
    const declDir = join(parent, 'declshop');
    createApp(declDir, { rust: true });
    writeFileSync(join(declDir, 'app.contract'), 'source items()\n  url "https://Api.Example.com:443/items"\n\ncomponent App\n  view\n    text "ok"\n');
    const declApp = resolveApp(declDir, { useOutput: false });
    expect(nativeFetchOrigins(declApp, env, { host: 'ios' })).toEqual(['https://api.example.com']);
    put(join(appleArtifacts(withTarget(declApp), { destination: 'ios-simulator', env }).bundle, 'receipt.json'),
      JSON.stringify({ build: { compat: compatDoc(declApp.id, 'ios', 'net.fetch https://api.example.com\n') } }));
    expect(nativeFetchOrigins(declApp, env, { host: 'ios' })).toEqual(['https://api.example.com']);
    expect(resolveFaultPrefix('/api/', nativeFetchOrigins(declApp, env, { host: 'ios' }), () => {}, { host: 'ios' })).toBe('https://api.example.com/api/');

    // Mixed TypeScript + Rust app: Rust grants join app.ts origins.
    const mixedDir = join(parent, 'mixedshop');
    createApp(mixedDir);
    const mixedManifest = JSON.parse(readFileSync(join(mixedDir, 'app.json'), 'utf8'));
    mixedManifest.rust = { data: { crate: 'mixedshop-data', type: 'mixedshop_data::Shop' } };
    writeFileSync(join(mixedDir, 'app.json'), JSON.stringify(mixedManifest, null, 2));
    writeFileSync(join(mixedDir, 'app.ts'), "export const grants = '';\nexport const greeting = () => ({ text: 'hi' });\n");
    put(join(mixedDir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(mixedDir, 'app.ts')]], types: [] }));
    const mixedApp = resolveApp(mixedDir, { useOutput: false });
    const mixedIosBundle = appleArtifacts(withTarget(mixedApp), { destination: 'ios-simulator', env }).bundle;
    put(join(mixedIosBundle, 'receipt.json'), JSON.stringify({
      build: {
        typescriptSources: { modules: [['app.ts', join(mixedDir, 'app.ts')]], types: [] },
        compat: compatDoc(mixedApp.id, 'ios', grants, { javascriptGrants: '', rustGrants: grants }),
      },
    }));
    expect(nativeFetchOrigins(mixedApp, env, { host: 'ios' })).toEqual([origin]);

    // An app with a web app.ts and an authored Rust-only iOS host reads the iOS build's Rust ceiling, not web app.ts,
    // even if a stale typescriptSources/backendOrigin/settings sidecar was left beside the Rust-only compat.json.
    const dualDir = join(parent, 'dualshop');
    createApp(dualDir);
    writeFileSync(join(dualDir, 'app.ts'), "export const grants = 'net.fetch self';\nexport const greeting = () => ({ text: 'hi' });\n");
    put(join(dualDir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(dualDir, 'app.ts')]], types: [] }));
    const dualApp = resolveApp(dualDir, { useOutput: false });
    put(join(appleArtifacts(withTarget(dualApp), { destination: 'ios-simulator', env }).bundle, 'receipt.json'),
      JSON.stringify({
        build: {
          backendOrigin: 'http://127.0.0.1:4444',
          settings: { dir: dualDir, env: {} },
          typescriptSources: { modules: [['app.ts', join(dualDir, 'app.ts')]], types: [] },
          compat: compatDoc(dualApp.id, 'ios', grants),
        },
      }));
    expect(nativeFetchOrigins(dualApp, env, { host: 'ios' })).toEqual([origin]);
    expect(resolveFaultPrefix('/api/', nativeFetchOrigins(dualApp, env, { host: 'ios' }), () => {}, { host: 'ios' })).toBe(`${origin}/api/`);

    // A TS-only native receipt (marked by compat.embedded.typescript) must not leak stale built origins over live app.ts settings.
    const tsDir = join(parent, 'tsshop');
    createApp(tsDir);
    writeFileSync(join(tsDir, 'app.ts'), "export const grants = 'net.fetch http://127.0.0.1:4100';\nexport const greeting = () => ({ text: 'hi' });\n");
    put(join(tsDir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(tsDir, 'app.ts')]], types: [] }));
    const tsApp = resolveApp(tsDir, { useOutput: false });
    const tsIosArtifacts = appleArtifacts(withTarget(tsApp), { destination: 'ios-simulator', env });
    const tsCompat = (platform) => compatDoc(tsApp.id, platform, 'net.fetch http://127.0.0.1:4099\n', {}, { trust: 'development', typescript: true });
    // Storeless Apple --embed reads embed/receipt.json before embed/compat.json, so live app.ts wins over stale 4099.
    put(join(tsIosArtifacts.embed, 'compat.json'), JSON.stringify(tsCompat('ios')));
    put(join(tsIosArtifacts.embed, 'receipt.json'), JSON.stringify({
      build: {
        typescriptSources: { modules: [['app.ts', join(tsDir, 'app.ts')]], types: [] },
        compat: tsCompat('ios'),
      },
    }));
    expect(nativeFetchOrigins(tsApp, env, { host: 'ios' })).toEqual(['http://127.0.0.1:4100']);
    // Bare storeless TypeScript compat.json with embedded.typescript also classifies as TypeScript.
    rmSync(tsIosArtifacts.embed, { recursive: true, force: true });
    put(join(env.EXACT_BAKE_OUTPUT, `ios-${tsIosArtifacts.target}.json`), JSON.stringify(tsCompat('ios')));
    expect(nativeFetchOrigins(tsApp, env, { host: 'ios' })).toEqual(['http://127.0.0.1:4100']);
    // Storeless Windows TypeScript package (store.windows = "0", backendOrigin = null, no typescriptModule) uses live app.ts and EXACT_BACKEND_ORIGIN.
    const tsWinOut = join(parent, 'ts-win-out');
    const tsWinEnv = { ...env, EXACT_WINDOWS_OUTPUT: tsWinOut };
    const tsWinExe = join(tsWinOut, `${executableName(tsApp)}.exe`);
    put(tsWinExe, 'ts-win-exe');
    put(join(tsWinOut, 'compat.json'), JSON.stringify(tsCompat('windows')));
    writePackagedReceipt(tsApp, {
      backendOrigin: null,
      compat: tsCompat('windows'),
      products: [{ path: `${tsApp.crate('windows')}.exe`, sha256: shaOf('ts-win-exe') }],
    }, tsWinOut);
    expect(nativeFetchOrigins(tsApp, tsWinEnv, { host: 'windows' })).toEqual(['http://127.0.0.1:4100']);
    expect(nativeFetchOrigins(tsApp, { ...tsWinEnv, EXACT_BACKEND_ORIGIN: 'http://127.0.0.1:4411' }, { host: 'windows' })).toEqual(['http://127.0.0.1:4411']);
    put(join(tsIosArtifacts.bundle, 'receipt.json'),
      JSON.stringify({
        build: {
          typescriptSources: { modules: [['app.ts', join(tsDir, 'app.ts')]], types: [] },
          compat: tsCompat('ios'),
        },
      }));
    expect(nativeFetchOrigins(tsApp, env, { host: 'ios' })).toEqual(['http://127.0.0.1:4100']);

    // Stale app.module.json / app.sources.json left in Cargo OUT_DIR must not mark a Rust-only rebuild as TypeScript.
    const dualLinuxBin = linuxBinary(withTarget(dualApp));
    const dualOut = join(targetDir, 'host-dev/build/dualshop-linux/abcdef0123456789/out');
    put(join(dualOut, 'app.module.json'), JSON.stringify({ backendOrigin: 'http://127.0.0.1:4444' }));
    put(join(dualOut, 'app.sources.json'), JSON.stringify({ modules: [['app.ts', join(dualDir, 'app.ts')]], types: [] }));
    put(join(dualOut, 'compat.json'), JSON.stringify(compatDoc(dualApp.id, 'linux', grants)));
    put(dualLinuxBin, readFileSync(join(dualOut, 'compat.json')));
    put(`${dualLinuxBin}.d`, `${dualLinuxBin}: ${join(dualOut, 'compat.json')}\n`);
    recordBuiltSettings(dualLinuxBin, withTarget(dualApp));
    expect(nativeFetchOrigins(dualApp, env, { host: 'linux' })).toEqual([origin]);
    expect(resolveFaultPrefix('/api/', nativeFetchOrigins(dualApp, env, { host: 'linux' }), () => {}, { host: 'linux' })).toBe(`${origin}/api/`);
    // Same stale-metadata guard for an Android APK explicit bake dir whose compat.json is Rust-only.
    const dualApk = androidBinary(withTarget(dualApp), undefined, true);
    const dualApkOut = join(parent, 'dual-apk-out');
    put(join(dualApkOut, 'app.module.json'), JSON.stringify({ backendOrigin: 'http://127.0.0.1:4444' }));
    put(join(dualApkOut, 'compat.json'), JSON.stringify(compatDoc(dualApp.id, 'android', grants)));
    put(dualApk, 'dual-rust-apk');
    recordBuiltSettings(dualApk, withTarget(dualApp), dualApkOut);
    expect(nativeFetchOrigins(dualApp, env, { host: 'android', reader: true })).toEqual([origin]);

    // In-repo Android APK outside CARGO_TARGET_DIR resolves even when CARGO_TARGET_DIR does not exist on disk.
    const inRepoName = `inrepo-3609-${process.pid}-${Date.now()}`;
    const inRepoBuildDir = resolve(ROOT, 'host/android/app/build', inRepoName);
    const inRepoApp = Object.create(app, {
      name: { value: inRepoName, enumerable: true },
      dir: { value: resolve(ROOT, 'apps', inRepoName), enumerable: true },
    });
    const missingTargetEnv = { ...env, CARGO_TARGET_DIR: join(parent, 'no-such-target') };
    try {
      const inRepoApk = androidBinary(inRepoApp, undefined, true);
      expect(inRepoApk.startsWith(inRepoBuildDir)).toBe(true);
      const inRepoApkOut = join(parent, 'inrepo-apk-out');
      put(join(inRepoApkOut, 'compat.json'), JSON.stringify(compatDoc(inRepoApp.id, 'android', 'net.fetch http://127.0.0.1:7123\n')));
      put(inRepoApk, 'inrepo-apk-bytes');
      recordBuiltSettings(inRepoApk, inRepoApp, inRepoApkOut);
      expect(existsSync(missingTargetEnv.CARGO_TARGET_DIR)).toBe(false);
      expect(nativeFetchOrigins(inRepoApp, missingTargetEnv, { host: 'android', reader: true })).toEqual(['http://127.0.0.1:7123']);
      expect(nativeFetchOrigins(inRepoApp, { ...missingTargetEnv, EXACT_ANDROID_READER: '1' }, { host: 'android' })).toEqual(['http://127.0.0.1:7123']);
    } finally {
      rmSync(inRepoBuildDir, { recursive: true, force: true });
    }
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('wildcard subdomain net.fetch grants match subdomains without warning and are excluded from relative faults (#3609)', async () => {
  const { prefixMatchesGrants } = await import('./agent-origins.mjs');
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-wildcard-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
  try {
    const dir = join(parent, 'wildapp');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const env = { CARGO_TARGET_DIR: targetDir, EXACT_APPLE_OUTPUT: join(parent, 'apple-out'), EXACT_UPDATE_TRUST: 'development' };
    put(join(appleArtifacts(withTarget(app), { destination: 'ios-simulator', env }).bundle, 'receipt.json'), JSON.stringify({
      build: {
        compat: {
          id: '0'.repeat(32),
          target: 'fixture-target',
          inputs: {
            app: app.id,
            platform: 'ios',
            grantCeiling: 'net.fetch https://*.Example.COM:443\nnet.fetch https://*.Stage.Other.TEST:8443\n',
            javascriptGrants: null,
            rustGrants: 'net.fetch https://*.Example.COM:443\nnet.fetch https://*.Stage.Other.TEST:8443\n',
          },
        },
      },
    }));
    const origins = nativeFetchOrigins(app, env, { host: 'ios' });
    expect(origins).toEqual(['https://*.example.com', 'https://*.stage.other.test:8443']);

    // Wildcards cannot resolve relative `/api/` or `backend` aliases.
    expect(() => resolveFaultPrefix('/api/', origins, () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*wildcard/);
    expect(() => resolveFaultPrefix('backend/api', origins, () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*wildcard/);
    // A concrete origin alongside a wildcard still resolves relative faults cleanly.
    expect(resolveFaultPrefix('/api/', [...origins, 'https://api.other.test'], () => {}, { host: 'ios' })).toBe('https://api.other.test/api/');

    const warnings = [];
    for (const ok of ['https://shop.example.com/', 'https://Shop.Example.com:443/api', 'https://shop.example.com/api', 'https://a.b.example.com/v1', 'https://shop.example.com', 'https://shop.example.com:', 'https://api.', 'https://api.stage.other.test:84', 'https://', 'https://api.stage.other.test:8443/v1']) {
      expect(resolveFaultPrefix(ok, origins, s => warnings.push(s), { host: 'ios' })).toBe(ok);
      expect(prefixMatchesGrants(ok, origins), ok).toBe(true);
    }
    expect(prefixMatchesGrants('https://Api.Example.com:443/api/', ['https://api.example.com'])).toBe(true);
    expect(resolveFaultPrefix('https://Api.Example.com:443/api/', ['https://api.example.com'], s => warnings.push(s), { host: 'ios' })).toBe('https://Api.Example.com:443/api/');
    expect(warnings).toEqual([]);

    const bad = [
      'https://example.com/api',
      'https://notexample.com/api',
      'https://shop.example.com.evil/api',
      'http://shop.example.com/api',
      'https://shop.example.com:8443/api',
      'https://api.stage.other.test/v1',
      'https://.example.com/api',
      'https://..example.com/api',
      'https://*.example.com/api',
      'https://Shop.Example.com:84',
    ];
    for (const prefix of bad) {
      expect(prefixMatchesGrants(prefix, origins), prefix).toBe(false);
      resolveFaultPrefix(prefix, origins, s => warnings.push(s), { host: 'ios' });
    }
    expect(warnings).toHaveLength(bad.length);

    // Exact-case partial port prefixes still match raw startsWith, while mixed-case partial-origin prefixes warn.
    expect(prefixMatchesGrants('https://api.stage.other.test:84', origins)).toBe(true);
    expect(prefixMatchesGrants('https://shop.example.com:84', ['https://*.example.com:8443'])).toBe(true);
    expect(prefixMatchesGrants('https://shop.example.com:', ['https://*.example.com:8443'])).toBe(true);
    for (const [prefix, granted] of [
      ['https://Api.Example', ['https://api.example.com']],
      ['HTTP://localhost:30', ['http://localhost:3000']],
      ['https://Shop.Example.com:84', ['https://*.example.com:8443']],
    ]) {
      const partialWarnings = [];
      expect(prefixMatchesGrants(prefix, granted), prefix).toBe(false);
      resolveFaultPrefix(prefix, granted, s => partialWarnings.push(s), { host: 'ios' });
      expect(partialWarnings).toHaveLength(1);
    }
    // Expanded IPv6 grant and literal prefix normalize to canonical `[::1]`.
    const v6Receipt = join(appleArtifacts(withTarget(app), { destination: 'ios-simulator', env }).bundle, 'receipt.json');
    put(v6Receipt, JSON.stringify({
      build: {
        compat: {
          id: '0'.repeat(32),
          target: 'fixture-target',
          inputs: {
            app: app.id,
            platform: 'ios',
            grantCeiling: 'net.fetch http://[0:0:0:0:0:0:0:1]:9\n',
            javascriptGrants: null,
            rustGrants: 'net.fetch http://[0:0:0:0:0:0:0:1]:9\n',
          },
        },
      },
    }));
    const v6Origins = nativeFetchOrigins(app, env, { host: 'ios' });
    expect(v6Origins).toEqual(['http://[::1]:9']);
    const v6Warnings = [];
    expect(resolveFaultPrefix('/api/', v6Origins, s => v6Warnings.push(s), { host: 'ios' })).toBe('http://[::1]:9/api/');
    expect(resolveFaultPrefix('http://[0:0:0:0:0:0:0:1]:9/api/', v6Origins, s => v6Warnings.push(s), { host: 'ios' })).toBe('http://[0:0:0:0:0:0:0:1]:9/api/');
    expect(prefixMatchesGrants('http://[0:0:0:0:0:0:0:1]:9/api/', v6Origins)).toBe(true);
    expect(v6Warnings).toEqual([]);

    // IDNA wildcard (`https://*.bücher.example`) normalizes via Exact's grant parser to punycode
    // (`xn--bcher-kva.example`), and port-0 wildcard (`http://*.example.net:0`) stays a wildcard.
    const idnaReceipt = join(appleArtifacts(withTarget(app), { destination: 'ios-simulator', env }).bundle, 'receipt.json');
    const idnaGrants = 'net.fetch https://*.bücher.example\nnet.fetch http://*.example.net:0\n';
    put(idnaReceipt, JSON.stringify({
      build: {
        compat: {
          id: '0'.repeat(32),
          target: 'fixture-target',
          inputs: { app: app.id, platform: 'ios', grantCeiling: idnaGrants, javascriptGrants: null, rustGrants: idnaGrants },
        },
      },
    }));
    const idnaOrigins = nativeFetchOrigins(app, env, { host: 'ios' });
    expect(idnaOrigins).toEqual(['https://*.xn--bcher-kva.example', 'http://*.example.net:0']);
    const idnaWarnings = [];
    for (const ok of [
      'https://a.xn--bcher-kva.example/api',
      'https://a.bücher.example/api',
      'https://a.xn--bcher-kva.example:443/api',
      'http://a.example.net:0/api',
      'http://a.example.net:0',
    ]) {
      expect(resolveFaultPrefix(ok, idnaOrigins, s => idnaWarnings.push(s), { host: 'ios' })).toBe(ok);
      expect(prefixMatchesGrants(ok, idnaOrigins), ok).toBe(true);
    }
    expect(idnaWarnings).toEqual([]);
    for (const miss of ['https://bücher.example/api', 'https://xn--bcher-kva.example/api', 'http://a.example.net/api', 'http://a.example.net:80/api']) {
      expect(prefixMatchesGrants(miss, idnaOrigins), miss).toBe(false);
      resolveFaultPrefix(miss, idnaOrigins, s => idnaWarnings.push(s), { host: 'ios' });
    }
    expect(idnaWarnings).toHaveLength(4);
    expect(() => resolveFaultPrefix('/api/', ['http://*.example.net:0'], () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*wildcard/);
    expect(() => resolveFaultPrefix('/api/', ['https://*.bücher.example'], () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*wildcard/);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('native rooted fetch prefixes use the selected backend of a mixed build that also grants self (#3609)', () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-mixed-self-')));
  try {
    const dir = join(parent, 'mixedapp');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const tsBackend = 'https://shop.example';
    const rustBackend = 'http://127.0.0.1:9';
    const javascriptGrants = `net.fetch self\nnet.fetch ${tsBackend}\n`;
    const rustGrants = `net.fetch ${rustBackend}\n`;
    writeFileSync(join(dir, 'app.ts'), `export const origin = ${JSON.stringify(tsBackend)};\nexport const grants = ${JSON.stringify(javascriptGrants)};\n`);
    const env = { CARGO_TARGET_DIR: join(parent, 'target'), EXACT_APPLE_OUTPUT: join(parent, 'apple-out'), EXACT_UPDATE_TRUST: 'development' };
    const opts = { host: 'ios' };
    const { bundle } = appleArtifacts(app, { destination: 'ios-simulator', env });
    mkdirSync(bundle, { recursive: true });
    writeFileSync(join(bundle, 'receipt.json'), JSON.stringify({
      build: { compat: {
        id: '0'.repeat(32),
        target: 'fixture-target',
        inputs: { app: app.id, platform: 'ios', grantCeiling: javascriptGrants + rustGrants, javascriptGrants, rustGrants },
      } },
    }));

    const ctx = resolveNativeFaultOrigins(app, env, opts);
    expect(ctx.origins).toEqual(['self', tsBackend, rustBackend]);
    expect(ctx.backend).toBe(tsBackend);
    expect(resolveFaultPrefix('/api/', ctx.origins, undefined, { ...opts, ...ctx })).toBe(`${tsBackend}/api/`);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('runTests resolves fetch faults for a Rust-only app that also grants self on ios, macos, linux and android (#3609)', () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-rust-run-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
  const compatDoc = (appId, platform, ceiling) => ({
    id: '0'.repeat(32),
    inputs: { app: appId, platform, grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling },
    target: 'fixture-target',
  });
  try {
    const dir = join(parent, 'rustapp');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const scoped = withTarget(app);
    const origin = 'http://127.0.0.1:9', apkOrigin = 'http://127.0.0.1:99';
    const grants = `net.fetch self\nnet.fetch ${origin}\n`, apkGrants = `net.fetch ${apkOrigin}\n`;
    const testFile = join(dir, 'native.test.contract');
    writeFileSync(testFile, [
      'test "relative fault"',
      '  fail fetch "/api/"',
      '  expect state ready == true',
      'test "literal fault"',
      `  fail fetch "${origin}/"`,
      '  expect state ready == true',
      '',
    ].join('\n'));
    const apkTestFile = join(dir, 'apk.test.contract');
    writeFileSync(apkTestFile, 'test "apk relative"\n  fail fetch "/api/"\n  expect state ready == true\n');
    const closingTest = join(dir, 'closing.test.contract');
    writeFileSync(closingTest, 'test "closing"\n  fail fetch "HTTP://127.0.0.1:9/api/" times 1\n  tap "close"\n');
    const fixtureEnv = {
      CARGO_TARGET_DIR: targetDir,
      EXACT_APPLE_OUTPUT: join(parent, 'apple-out'),
      EXACT_BAKE_OUTPUT: join(parent, 'bake-out'),
      XDG_CACHE_HOME: join(parent, 'cache'),
      EXACT_UPDATE_TRUST: 'development',
      EXACT_BUN_LOADED: '',
    };

    // Stage each host's built receipt/settings inside parent/target, never the caller's CARGO_TARGET_DIR.
    put(join(appleArtifacts(scoped, { destination: 'ios-simulator', env: fixtureEnv }).bundle, 'receipt.json'),
      JSON.stringify({ build: { compat: compatDoc(app.id, 'ios', grants) } }));
    put(join(appleArtifacts(scoped, { destination: 'macos', env: fixtureEnv }).bundle, 'Contents/Resources/receipt.json'),
      JSON.stringify({ build: { compat: compatDoc(app.id, 'macos', grants) } }));
    const linuxBin = linuxBinary(scoped);
    const linuxOut = join(targetDir, 'host-dev/build/rustapp-linux/0123456789abcdef/out');
    put(join(linuxOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', grants)));
    put(linuxBin, readFileSync(join(linuxOut, 'compat.json')));
    put(`${linuxBin}.d`, `${linuxBin}: ${join(linuxOut, 'compat.json')}\n`);
    recordBuiltSettings(linuxBin, scoped);
    const droidBin = androidBinary(scoped, undefined, false);
    const droidOut = join(targetDir, 'aarch64-linux-android/host-dev/build/rustapp-linux/fedcba9876543210/out');
    put(join(droidOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'android', grants)));
    put(droidBin, readFileSync(join(droidOut, 'compat.json')));
    put(`${droidBin}.d`, `${droidBin}: ${join(droidOut, 'compat.json')}\n`);
    recordBuiltSettings(droidBin, scoped);
    const apk = androidBinary(scoped, undefined, true);
    const apkOut = join(parent, 'apk-bake-out');
    put(join(apkOut, 'compat.json'), JSON.stringify(compatDoc(app.id, 'android', apkGrants)));
    put(apk, 'apk-bytes');
    recordBuiltSettings(apk, scoped, apkOut);

    const script = join(parent, 'check.mjs');
    writeFileSync(script, stubAgentHeader + `
      const seen = [];
      const fakeSession = (host) => ({
        host, now: 0,
        op: async (req) => req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] } : { clock: 0, lines: [] },
        clock: async () => ({}),
        state: async () => ({ mutationRequests: 0, slots: { ready: true } }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      stubOpen(async (opts) => { seen.push([opts.host, opts.reader ?? null, opts.failFetch]); return fakeSession(opts.host); });
      const { runTests } = await import(${AGENT_TEST_MODULE});
      const env = ${JSON.stringify(fixtureEnv)};
      for (const [host, extra] of [['ios', {}], ['macos', {}], ['linux', {}], ['android', { reader: false }]]) {
        const res = await runTests({ host, app: ${JSON.stringify(dir)}, file: ${JSON.stringify(testFile)}, env, ...extra });
        assert.equal(res.passed, 2, host);
        assert.equal(res.failed, 0, host);
      }
      // Selecting the APK via env.EXACT_ANDROID_READER resolves the APK's port AND passes reader: true to open.
      const envApk = await runTests({
        host: 'android',
        app: ${JSON.stringify(dir)},
        file: ${JSON.stringify(apkTestFile)},
        env: { ...env, EXACT_ANDROID_READER: '1' },
      });
      assert.equal(envApk.passed, 1, 'android via env.EXACT_ANDROID_READER');
      assert.equal(envApk.failed, 0, 'android via env.EXACT_ANDROID_READER');
      assert.deepEqual(seen, [
        ['ios', null, 'http://127.0.0.1:9/api/'],
        ['ios', null, 'http://127.0.0.1:9/'],
        ['macos', null, 'http://127.0.0.1:9/api/'],
        ['macos', null, 'http://127.0.0.1:9/'],
        ['linux', null, 'http://127.0.0.1:9/api/'],
        ['linux', null, 'http://127.0.0.1:9/'],
        ['android', false, 'http://127.0.0.1:9/api/'],
        ['android', false, 'http://127.0.0.1:9/'],
        ['android', true, 'http://127.0.0.1:99/api/'],
      ]);

      stubOpen(async () => ({ ...fakeSession('linux'), tap: async () => ({ closed: true }) }));
      const closing = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(closingTest)}, env });
      assert.deepEqual(closing.results[0].failures, ['closing: line 2: fail fetch "HTTP://127.0.0.1:9/api/" matched no fetch before the window closed at line 3']);

      // Interactive native drives (scripts/agent.mjs) also resolve fail fetch against nativeFetchOrigins, not web dist.
      const opsSent = [];
      const driveSession = (host) => ({
        host, now: 0,
        op: async (req) => { opsSent.push([host, req]); return req?.op === 'logs' ? { lines: [], next: 0 } : { ok: true }; },
        state: async () => ({ pending: [] }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      Object.assign(process.env, env);
      for (const host of ['ios', 'linux']) {
        const code = await agent.main([host, '--app', ${JSON.stringify(dir)}, 'fail fetch /api/', 'fail fetch http://127.0.0.1:9/'], {
          open: async (opts) => driveSession(opts.host),
          driveServer: async () => null,
          resolveDevice: () => 'fixture-device',
          exclusiveNativeStore: async (_opts, fn) => fn(),
        });
        assert.equal(code, 0, host);
      }
      const preferOps = opsSent.filter(([, req]) => req?.op === 'prefer');
      assert.deepEqual(preferOps, [
        ['ios', { op: 'prefer', faults: { fail: 'http://127.0.0.1:9/api/' } }],
        ['ios', { op: 'prefer', faults: { fail: 'http://127.0.0.1:9/' } }],
        ['linux', { op: 'prefer', faults: { fail: 'http://127.0.0.1:9/api/' } }],
        ['linux', { op: 'prefer', faults: { fail: 'http://127.0.0.1:9/' } }],
      ]);
    `);
    const childEnv = cleanChildEnv({
      CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR,
      EXACT_UPDATE_TRUST: 'development',
    });
    const r = spawnSync(process.execPath, [script], { env: childEnv, encoding: 'utf8', timeout: 30_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
    expect(r.stderr).not.toContain('matches no granted origin');
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 30_000);

test('net.fetch local-network and local-network development match local prefixes without warning (#3609)', async () => {
  const { prefixMatchesGrants } = await import('./agent-origins.mjs');
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-localnet-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
  try {
    const dir = join(parent, 'lanapp');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const env = { CARGO_TARGET_DIR: targetDir, EXACT_APPLE_OUTPUT: join(parent, 'apple-out'), EXACT_UPDATE_TRUST: 'development' };
    const receipt = join(appleArtifacts(withTarget(app), { destination: 'ios-simulator', env }).bundle, 'receipt.json');
    const writeReceipt = (ceiling) => put(receipt, JSON.stringify({
      build: { compat: { id: '0'.repeat(32), target: 'fixture-target', inputs: { app: app.id, platform: 'ios', grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling } } },
    }));

    // Web admission-data.js and Rust receipts both preserve local-network grants and reject invalid suffixes.
    const dist = join(parent, 'dist');
    put(join(dist, '.gen/admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch local-network", []], [2, "development net.fetch local-network development", []]] };');
    expect(fetchOrigins(dist)).toEqual(['local-network', 'local-network development']);

    writeReceipt('net.fetch local-network\nnet.fetch local-network production\nnet.fetch local-network development extra\nnet.fetch local-network:\n');
    const lanOnly = nativeFetchOrigins(app, env, { host: 'ios' });
    expect(lanOnly).toEqual(['local-network']);
    const warnings = [];
    for (const ok of ['http://192.168.1.20/api', 'https://10.0.0.5:8443/v1', 'http://172.16.0.1/x', 'http://printer.local/api', 'http://[fd00::1]/api', 'https://']) {
      expect(resolveFaultPrefix(ok, lanOnly, s => warnings.push(s), { host: 'ios' })).toBe(ok);
      expect(prefixMatchesGrants(ok, lanOnly), ok).toBe(true);
    }
    expect(warnings).toEqual([]);
    for (const bad of ['http://127.0.0.1:8080/api', 'http://169.254.169.254/latest', 'http://example.com/api', 'ftp://192.168.1.20/api']) {
      expect(prefixMatchesGrants(bad, lanOnly), bad).toBe(false);
      resolveFaultPrefix(bad, lanOnly, s => warnings.push(s), { host: 'ios' });
    }
    expect(warnings).toHaveLength(4);
    expect(() => resolveFaultPrefix('/api/', lanOnly, () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*local-network/);
    expect(() => resolveFaultPrefix('backend/api', lanOnly, () => {}, { host: 'ios' })).toThrow(/needs exactly one net\.fetch origin; found 0.*local-network/);

    writeReceipt('net.fetch local-network development\n');
    const lanDev = nativeFetchOrigins(app, env, { host: 'ios' });
    expect(lanDev).toEqual(['local-network development']);
    const devWarnings = [];
    for (const ok of ['http://192.168.1.20/api', 'http://127.0.0.1:8080/api', 'http://localhost:3000/api', 'https://[::1]:8443/x']) {
      expect(resolveFaultPrefix(ok, lanDev, s => devWarnings.push(s), { host: 'ios' })).toBe(ok);
      expect(prefixMatchesGrants(ok, lanDev), ok).toBe(true);
    }
    expect(devWarnings).toEqual([]);
    expect(prefixMatchesGrants('http://169.254.169.254/latest', lanDev)).toBe(false);
    expect(prefixMatchesGrants('http://example.com/api', lanDev)).toBe(false);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('unbound binaries pass literal faults through, refuse aliases, and runTests/openStdio share one binary selection (#3609)', async () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-unbound-bin-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
  const compatDoc = (appId, platform, ceiling) => ({
    id: '0'.repeat(32),
    inputs: { app: appId, platform, grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling },
    target: 'fixture-target',
  });
  try {
    const dir = join(parent, 'rustapp');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const scoped = withTarget(app);
    const binA = join(parent, 'bin-a');
    const binB = join(parent, 'bin-b');
    const hardlink = join(parent, 'bin-a-hardlink');
    const outA = join(targetDir, 'host-dev/build/rustapp-linux/1111111111111111/out');
    const outB = join(targetDir, 'host-dev/build/rustapp-linux/2222222222222222/out');
    put(join(outA, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', 'net.fetch http://127.0.0.1:4111\n')));
    put(join(outB, 'compat.json'), JSON.stringify(compatDoc(app.id, 'linux', 'net.fetch http://127.0.0.1:4222\n')));
    put(binA, '#!/bin/sh\nprintf \'{"ready":true,"boot":{"id":"from-A"}}\\n\'\nread _\n');
    put(binB, `#!/bin/sh\n# ${readFileSync(join(outB, 'compat.json'), 'utf8')}\nprintf '{"ready":true,"boot":{"id":"from-B"}}\\n'\nread _\n`);
    chmodSync(binA, 0o755);
    chmodSync(binB, 0o755);
    linkSync(binA, hardlink);
    put(`${binA}.d`, `${binA}: ${join(outA, 'compat.json')}\n`);
    put(`${binB}.d`, `${binB}: ${join(outB, 'compat.json')}\n`);
    recordBuiltSettings(binA, scoped);
    recordBuiltSettings(binB, scoped);

    // Hard link without <bin>.settings.json: literal prefixes pass through without warning, while `/api/` refuses.
    const hardlinkEnv = { CARGO_TARGET_DIR: targetDir, EXACT_LINUX_BIN: hardlink, EXACT_UPDATE_TRUST: 'development' };
    const ctx = resolveNativeFaultOrigins(app, hardlinkEnv, { host: 'linux' });
    expect(ctx.origins).toEqual([]);
    expect(ctx.unavailable?.unboundGrants).toBe(true);
    const warnings = [];
    expect(faultRequest('fail', ['fetch', 'http://127.0.0.1:4111/'], ctx.origins, s => warnings.push(s), { host: 'linux', unavailable: ctx.unavailable }))
      .toEqual({ op: 'prefer', faults: { fail: 'http://127.0.0.1:4111/' } });
    expect(warnings).toEqual([]);
    expect(() => faultRequest('fail', ['fetch', '/api/'], ctx.origins, () => {}, { host: 'linux', unavailable: ctx.unavailable }))
      .toThrow(/no grant record bound to its bytes.*rebuild/);

    // openStdio honors env.EXACT_LINUX_BIN over process.env.EXACT_LINUX_BIN so launch and grant lookup agree.
    const prevLinuxBin = process.env.EXACT_LINUX_BIN;
    process.env.EXACT_LINUX_BIN = binA;
    try {
      const carrier = await openStdio({ host: 'linux', app: dir, env: { EXACT_LINUX_BIN: binB } });
      try {
        expect(carrier.boot?.id).toBe('from-B');
      } finally {
        await carrier.close();
      }
    } finally {
      if (prevLinuxBin === undefined) delete process.env.EXACT_LINUX_BIN;
      else process.env.EXACT_LINUX_BIN = prevLinuxBin;
    }

    // runTests resolves the executable once and passes both the selected binary and its resolved fault prefix to open.
    const literalFile = join(dir, 'literal.test.contract');
    writeFileSync(literalFile, 'test "literal"\n  fail fetch "http://127.0.0.1:4111/"\n  expect state ready == true\n');
    const aliasFile = join(dir, 'alias.test.contract');
    writeFileSync(aliasFile, 'test "alias"\n  fail fetch "/api/"\n  expect state ready == true\n');
    const script = join(parent, 'check.mjs');
    writeFileSync(script, stubAgentHeader + `
      const opened = [];
      const fakeSession = (host) => ({
        host, now: 0,
        op: async (req) => req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] } : { clock: 0, lines: [] },
        clock: async () => ({}),
        state: async () => ({ mutationRequests: 0, slots: { ready: true } }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      stubOpen(async (opts) => { opened.push([opts.bin, opts.failFetch]); return fakeSession(opts.host); });
      const { runTests } = await import(${AGENT_TEST_MODULE});
      const baseEnv = { CARGO_TARGET_DIR: ${JSON.stringify(targetDir)}, XDG_CACHE_HOME: ${JSON.stringify(join(parent, 'cache'))}, EXACT_UPDATE_TRUST: 'development', EXACT_BUN_LOADED: '' };

      // process.env names A while runTests({ env }) names B: both grant lookup and launch select B.
      process.env.EXACT_LINUX_BIN = ${JSON.stringify(binA)};
      const fromB = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(aliasFile)}, env: { ...baseEnv, EXACT_LINUX_BIN: ${JSON.stringify(binB)} } });
      assert.equal(fromB.passed, 1);
      assert.deepEqual(opened, [[${JSON.stringify(binB)}, 'http://127.0.0.1:4222/api/']]);

      // Unbound hard link: literal fault test runs cleanly without warning; alias fault test throws rebuild error.
      const lit = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(literalFile)}, env: { ...baseEnv, EXACT_LINUX_BIN: ${JSON.stringify(hardlink)} } });
      assert.equal(lit.passed, 1);
      assert.deepEqual(opened[1], [${JSON.stringify(hardlink)}, 'http://127.0.0.1:4111/']);
      let threw = null;
      try {
        await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(aliasFile)}, env: { ...baseEnv, EXACT_LINUX_BIN: ${JSON.stringify(hardlink)} } });
      } catch (e) { threw = e.message; }
      assert.match(threw ?? '', /no grant record bound to its bytes.*rebuild/);
    `);
    const childEnv = cleanChildEnv({
      CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR,
      EXACT_UPDATE_TRUST: 'development',
    });
    const r = spawnSync(process.execPath, [script], { env: childEnv, encoding: 'utf8', timeout: 30_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
    expect(r.stderr).not.toContain('matches no granted origin');
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 30_000);

test('scopeAppTarget locks and validates CARGO_TARGET_DIR, Apple target scoping flows to macSandboxed/runTests, Linux hard links recover grants, and phone without device stays simulator (#3609)', async () => {
  const { clean } = await import('./sweep.mjs');
  const { macSandboxed, receiptPath } = await import('./agent-build.mjs');
  const { scopeAppTarget } = await import('./app.mjs');
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-r5-')));
  const put = (file, bytes) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, bytes); };
  const compatDoc = (appId, platform, ceiling, { id = '0'.repeat(32), embedded } = {}) => ({
    id,
    inputs: { app: appId, platform, grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling },
    target: 'fixture-target',
    ...(embedded ? { embedded } : {}),
  });
  try {
    // 1. Per-run env.CARGO_TARGET_DIR goes through holdAppOutput locking (blocking concurrent `exact clean`)
    //    and assertOwnTarget checkout validation.
    const appDir = join(parent, 'mainapp');
    const otherAppDir = join(parent, 'otherapp');
    createApp(appDir, { rust: true });
    createApp(otherAppDir, { rust: true });
    const otherTarget = join(otherAppDir, 'target');
    mkdirSync(otherTarget, { recursive: true });
    const liveApp = resolveApp(appDir);
    const scopedOther = scopeAppTarget(liveApp, { CARGO_TARGET_DIR: otherTarget });
    expect(scopedOther.target).toBe(otherTarget);
    if (process.platform !== 'win32') {
      const cleaned = await clean(otherTarget, { dryRun: true });
      expect(cleaned.status).toBe('busy');
      expect(cleaned.held).toContain(join(otherTarget, '.exact-app-use.lock'));
    }
    const untouchedAppDir = join(parent, 'untouched');
    createApp(untouchedAppDir, { rust: true });
    const untouchedTarget = join(untouchedAppDir, 'target');
    const readOnlyApp = resolveApp(appDir, { useOutput: false });
    expect(scopeAppTarget(readOnlyApp, { CARGO_TARGET_DIR: untouchedTarget }).target).toBe(untouchedTarget);
    expect(existsSync(join(untouchedTarget, '.exact-app-use.lock'))).toBe(false);

    // Cross-worktree target validation: two checkouts sharing one git commondir refuse each other's target/.
    const repoA = join(parent, 'repo-a');
    const repoB = join(parent, 'repo-b');
    mkdirSync(join(repoA, '.git/worktrees/b'), { recursive: true });
    put(join(repoA, '.git/worktrees/b/commondir'), '../..\n');
    put(join(repoB, '.git'), `gitdir: ${join(repoA, '.git/worktrees/b')}\n`);
    const repoBTarget = join(repoB, 'target');
    mkdirSync(repoBTarget, { recursive: true });
    expect(() => scopeAppTarget({ dir: repoA }, { CARGO_TARGET_DIR: repoBTarget })).toThrow(/another checkout of this repository/);

    // 2. appleArtifacts (clients + swift), receiptPath, macSandboxed, and runTests's storeBase sweep
    //    all honor env.CARGO_TARGET_DIR when EXACT_APPLE_OUTPUT is absent.
    const targetA = join(parent, 'target-a');
    const targetB = join(parent, 'target-b');
    const roMain = resolveApp(appDir, { useOutput: false });
    const macA = appleArtifacts(roMain, { destination: 'macos', env: { CARGO_TARGET_DIR: targetA, EXACT_UPDATE_TRUST: 'development' } });
    const macB = appleArtifacts(roMain, { destination: 'macos', env: { CARGO_TARGET_DIR: targetB, EXACT_UPDATE_TRUST: 'development' } });
    expect(macB.bundle.startsWith(join(targetB, 'clients'))).toBe(true);
    expect(macB.swift.startsWith(join(targetB, 'apple-swift'))).toBe(true);
    const sandboxedEntitlements = '<dict><key>com.apple.security.app-sandbox</key><true/></dict>';
    put(join(macA.products, 'receipt.json'), JSON.stringify({ entitlements: '<dict/>', build: { compat: compatDoc(roMain.id, 'macos', 'net.fetch http://127.0.0.1:4111\n') } }));
    put(join(macB.products, 'receipt.json'), JSON.stringify({ entitlements: sandboxedEntitlements, build: { compat: compatDoc(roMain.id, 'macos', 'net.fetch http://127.0.0.1:4222\n') } }));
    expect(receiptPath('macos', roMain, { env: { CARGO_TARGET_DIR: targetB, EXACT_UPDATE_TRUST: 'development' } })).toBe(join(macB.products, 'receipt.json'));
    expect(macSandboxed(roMain, { CARGO_TARGET_DIR: targetA, EXACT_UPDATE_TRUST: 'development' })).toBe(false);
    expect(macSandboxed(roMain, { CARGO_TARGET_DIR: targetB, EXACT_UPDATE_TRUST: 'development' })).toBe(true);
    // macAppGroup also scopes through env.CARGO_TARGET_DIR (verified with a local plutil shim on Linux).
    put(join(macB.bundle, 'Contents/Info.plist'), 'group.com.exact.targetb\n');
    const shimBin = join(parent, 'shim-bin');
    put(join(shimBin, 'plutil'), '#!/bin/sh\ncat "$6"\n');
    chmodSync(join(shimBin, 'plutil'), 0o755);
    const prevPath = process.env.PATH;
    process.env.PATH = `${shimBin}:${prevPath ?? ''}`;
    try {
      const { macAppGroup } = await import('./agent-build.mjs');
      expect(macAppGroup(roMain, { CARGO_TARGET_DIR: targetA, EXACT_UPDATE_TRUST: 'development' })).toBeNull();
      expect(macAppGroup(roMain, { CARGO_TARGET_DIR: targetB, EXACT_UPDATE_TRUST: 'development' })).toBe('group.com.exact.targetb');
    } finally {
      if (prevPath === undefined) delete process.env.PATH;
      else process.env.PATH = prevPath;
    }

    // 3. Linux hard link to ordinary product recovers bound grants by digest, and a bare executable
    //    without any `.settings.json` recovers its embedded compat record (while refusing wrong-app bytes).
    const linuxTarget = join(parent, 'linux-target');
    const linuxApp = Object.create(roMain, { target: { value: linuxTarget, enumerable: true } });
    const ordinaryBin = linuxBinary(linuxApp);
    const outLinux = join(linuxTarget, 'host-dev/build/mainapp-linux/3333333333333333/out');
    put(join(outLinux, 'compat.json'), JSON.stringify(compatDoc(roMain.id, 'linux', 'net.fetch http://127.0.0.1:4333\n')));
    put(ordinaryBin, readFileSync(join(outLinux, 'compat.json')));
    put(`${ordinaryBin}.d`, `${ordinaryBin}: ${join(outLinux, 'compat.json')}\n`);
    recordBuiltSettings(ordinaryBin, linuxApp);
    const cargoHardlink = join(linuxTarget, 'host-dev/deps/mainapp_linux-deadbeef');
    mkdirSync(dirname(cargoHardlink), { recursive: true });
    linkSync(ordinaryBin, cargoHardlink);
    const hlCtx = resolveNativeFaultOrigins(roMain, { CARGO_TARGET_DIR: linuxTarget, EXACT_LINUX_BIN: cargoHardlink, EXACT_UPDATE_TRUST: 'development' }, { host: 'linux' });
    expect(hlCtx.unavailable).toBeNull();
    expect(hlCtx.origins).toEqual(['http://127.0.0.1:4333']);
    expect(resolveFaultPrefix('/api/', hlCtx.origins, () => {}, { host: 'linux', unavailable: hlCtx.unavailable })).toBe('http://127.0.0.1:4333/api/');

    // TypeScript app Linux hard link preserves its single declared grant for `/api/`.
    const tsDir = join(parent, 'tslinux');
    createApp(tsDir);
    writeFileSync(join(tsDir, 'app.ts'), "const origin = 'http://127.0.0.1:4444';\nexport const grants = `net.fetch ${origin}`;\nexport const greeting = () => ({ text: 'hi' });\n");
    const tsTarget = join(parent, 'ts-linux-target');
    const tsApp = Object.create(resolveApp(tsDir, { useOutput: false }), { target: { value: tsTarget, enumerable: true } });
    const tsOrdinary = linuxBinary(tsApp);
    const tsOut = join(tsTarget, 'host-dev/build/tslinux-linux/4444444444444444/out');
    put(join(tsOut, 'app.hbc'), 'bytecode');
    put(join(tsOut, 'app.module.json'), JSON.stringify({ backendOrigin: 'http://127.0.0.1:4444' }));
    put(join(tsOut, 'compat.json'), JSON.stringify(compatDoc(tsApp.id, 'linux', 'net.fetch http://127.0.0.1:4444\n', { embedded: { typescript: true } })));
    put(tsOrdinary, `#!/bin/sh\n# ${readFileSync(join(tsOut, 'compat.json'), 'utf8')}\nprintf '{"ready":true,"boot":{"id":"typescript-hard-link"}}\\n'\nread _\n`);
    chmodSync(tsOrdinary, 0o755);
    put(`${tsOrdinary}.d`, `${tsOrdinary}: ${join(tsOut, 'app.hbc')} ${join(tsOut, 'compat.json')}\n`);
    recordBuiltSettings(tsOrdinary, tsApp);
    const tsHardlink = join(tsTarget, 'host-dev/deps/tslinux_linux-cafe1234');
    mkdirSync(dirname(tsHardlink), { recursive: true });
    linkSync(tsOrdinary, tsHardlink);
    const tsHlCtx = resolveNativeFaultOrigins(resolveApp(tsDir, { useOutput: false }), { CARGO_TARGET_DIR: tsTarget, EXACT_LINUX_BIN: tsHardlink, EXACT_UPDATE_TRUST: 'development' }, { host: 'linux' });
    expect(tsHlCtx.unavailable).toBeNull();
    expect(tsHlCtx.origins).toEqual(['http://127.0.0.1:4444']);
    expect(resolveFaultPrefix('/api/', tsHlCtx.origins, () => {}, { host: 'linux', backend: tsHlCtx.backend, unavailable: tsHlCtx.unavailable })).toBe('http://127.0.0.1:4444/api/');
    if (process.platform !== 'win32') {
      const session = await openStdio({ host: 'linux', app: tsDir, env: { CARGO_TARGET_DIR: tsTarget, EXACT_LINUX_BIN: tsHardlink } });
      try { expect(session.boot?.id).toBe('typescript-hard-link'); }
      finally { await session.close(); }
    }

    // Bare Linux executable with embedded compat.json (no `.settings.json` anywhere) recovers grants; wrong app id refuses.
    const bareEmbedded = join(parent, 'bare-embedded-linux');
    put(bareEmbedded, Buffer.concat([Buffer.from('\x7fELF\0pad'), Buffer.from(JSON.stringify(compatDoc(roMain.id, 'linux', 'net.fetch http://127.0.0.1:4555\n', { id: 'a'.repeat(32) }))), Buffer.from('\0tail')]));
    const embCtx = resolveNativeFaultOrigins(roMain, { CARGO_TARGET_DIR: linuxTarget, EXACT_LINUX_BIN: bareEmbedded, EXACT_UPDATE_TRUST: 'development' }, { host: 'linux' });
    expect(embCtx.unavailable).toBeNull();
    expect(embCtx.origins).toEqual(['http://127.0.0.1:4555']);
    const wrongEmbedded = join(parent, 'wrong-embedded-linux');
    put(wrongEmbedded, Buffer.concat([Buffer.from('\x7fELF\0pad'), Buffer.from(JSON.stringify(compatDoc('com.other.app', 'linux', 'net.fetch http://127.0.0.1:4556\n', { id: 'b'.repeat(32) }))), Buffer.from('\0tail')]));
    const wrongCtx = resolveNativeFaultOrigins(roMain, { CARGO_TARGET_DIR: linuxTarget, EXACT_LINUX_BIN: wrongEmbedded, EXACT_UPDATE_TRUST: 'development' }, { host: 'linux' });
    expect(wrongCtx.origins).toEqual([]);
    expect(wrongCtx.unavailable?.unboundGrants).toBe(true);

    // 4. End-to-end runTests checks:
    //    (a) macOS with env.CARGO_TARGET_DIR sweeps targetB's sandboxed store container, not the unsandboxed cache.
    //    (b) iOS with `phone` set and `device` false resolves and passes the simulator bundle + grants, never physical-device.
    const fakeHome = join(parent, 'fake-home');
    const sandboxStale = join(fakeHome, 'Library/Containers', roMain.id, 'Data/Library/Caches/exact', roMain.id, 'agent/sweep-probe.r999999-dead.t0');
    const unsandboxedStale = join(fakeHome, 'Library/Caches/exact', roMain.id, 'agent/sweep-probe.r999999-dead.t0');
    mkdirSync(sandboxStale, { recursive: true });
    mkdirSync(unsandboxedStale, { recursive: true });
    const macExeB = join(macB.bundle, 'Contents/MacOS', macB.executable);
    put(macExeB, Buffer.concat([machoHeader, Buffer.from(JSON.stringify(compatDoc(roMain.id, 'macos', 'net.fetch http://127.0.0.1:4222\n')))]));

    const appleOut = join(parent, 'device-sim-out');
    const iosEnv = { CARGO_TARGET_DIR: targetA, EXACT_APPLE_OUTPUT: appleOut, EXACT_UPDATE_TRUST: 'development' };
    const simBundle = appleArtifacts(roMain, { destination: 'ios-simulator', env: iosEnv }).bundle;
    const devBundle = appleArtifacts(roMain, { destination: 'ios', env: iosEnv }).bundle;
    put(join(simBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(roMain.id, 'ios', 'net.fetch http://127.0.0.1:4601\n') } }));
    put(join(devBundle, 'receipt.json'), JSON.stringify({ build: { compat: compatDoc(roMain.id, 'ios', 'net.fetch http://127.0.0.1:4602\n') } }));

    const testFile = join(appDir, 'probe.test.contract');
    writeFileSync(testFile, 'test "probe"\n  fail fetch "/api/"\n  expect state ready == true\n');
    const script = join(parent, 'r5-runtests-check.mjs');
    writeFileSync(script, stubAgentHeader + `
      const calls = [];
      const fakeSession = (host) => ({
        host, now: 0,
        op: async (req) => req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] } : { clock: 0, lines: [] },
        clock: async () => ({}),
        state: async () => ({ mutationRequests: 0, slots: { ready: true } }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      stubOpen(async (opts) => { calls.push({ host: opts.host, device: opts.device, phone: opts.phone, bin: opts.bin, failFetch: opts.failFetch }); return fakeSession(opts.host); });
      const { runTests } = await import(${AGENT_TEST_MODULE});

      // (a) macOS scoped targetB sweeps sandboxed container.
      const macRes = await runTests({
        host: 'macos', app: ${JSON.stringify(appDir)}, file: ${JSON.stringify(testFile)}, storage: 'sweep-probe',
        env: { CARGO_TARGET_DIR: ${JSON.stringify(targetB)}, HOME: ${JSON.stringify(fakeHome)}, EXACT_UPDATE_TRUST: 'development' },
      });
      assert.equal(macRes.passed, 1, JSON.stringify(macRes.results));
      assert.equal(calls[0].bin, ${JSON.stringify(macExeB)});
      assert.equal(calls[0].failFetch, 'http://127.0.0.1:4222/api/');

      // (b) iOS phone without device: true opens simulator bundle and simulator grants.
      const simRes = await runTests({
        host: 'ios', app: ${JSON.stringify(appDir)}, file: ${JSON.stringify(testFile)}, phone: 'UDID-123',
        env: ${JSON.stringify(iosEnv)},
      });
      assert.equal(simRes.passed, 1, JSON.stringify(simRes.results));
      assert.equal(calls[1].device, false);
      assert.equal(calls[1].bin, ${JSON.stringify(simBundle)});
      assert.equal(calls[1].failFetch, 'http://127.0.0.1:4601/api/');

      // (c) iOS device: true with phone opens physical-device bundle and device grants.
      const devRes = await runTests({
        host: 'ios', app: ${JSON.stringify(appDir)}, file: ${JSON.stringify(testFile)}, device: true, phone: 'UDID-123',
        env: ${JSON.stringify(iosEnv)},
      });
      assert.equal(devRes.passed, 1, JSON.stringify(devRes.results));
      assert.equal(calls[2].device, true);
      assert.equal(calls[2].bin, ${JSON.stringify(devBundle)});
      assert.equal(calls[2].failFetch, 'http://127.0.0.1:4602/api/');
    `);
    const r = spawnSync(process.execPath, [script], { env: cleanChildEnv({ CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR, EXACT_UPDATE_TRUST: 'development' }), encoding: 'utf8', timeout: 30_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
    expect(existsSync(sandboxStale)).toBe(false);
    expect(existsSync(unsandboxedStale)).toBe(true);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 30_000);

test('faultGrants and faultRequest resolve grants for an app outside the repo without warning', async () => {
  const { resolveApp, webDist } = await import('./app.mjs');
  const dir = mkdtempSync(join(tmpdir(), 'exact-outside-grants-'));
  const prevAppDir = process.env.EXACT_APP_DIR;
  const prevWebDist = process.env.EXACT_WEB_DIST;
  try {
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'Outside', app: { id: 'test.outside', name: 'Outside' }, host: { web: {} }, rust: false }));
    writeFileSync(join(dir, 'app.contract'), 'component Outside\n  view\n    text "ok"\n');
    delete process.env.EXACT_WEB_DIST;
    process.env.EXACT_APP_DIR = dir;
    const app = resolveApp();
    const dist = webDist(app);
    mkdirSync(join(dist, '.gen'), { recursive: true });
    writeFileSync(join(dist, '.gen/admission-data.js'),
      'export const tsGrantSet = { entries: [[1, "net.fetch http://127.0.0.1:41234", ["fetch", "http", "127.0.0.1", 41234], null]] };');
    const origins = faultGrants({ host: 'web', webDist: dist });
    expect(origins).toEqual(['http://127.0.0.1:41234']);
    const warnings = [];
    expect(faultRequest('pass', ['fetch', 'http://127.0.0.1:41234/changes?since=1'], origins, msg => warnings.push(msg)))
      .toEqual({ op: 'prefer', faults: { pass: 'http://127.0.0.1:41234/changes?since=1' } });
    expect(warnings).toEqual([]);
  } finally {
    if (prevAppDir === undefined) delete process.env.EXACT_APP_DIR; else process.env.EXACT_APP_DIR = prevAppDir;
    if (prevWebDist === undefined) delete process.env.EXACT_WEB_DIST; else process.env.EXACT_WEB_DIST = prevWebDist;
    rmSync(dir, { recursive: true, force: true });
  }
});
