import { beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp } from '../game/new.mjs';
import { appleArtifacts, appleRunBinary } from '../host/apple/build.mjs';
import { boundSettings, recordBuiltSettings, scanEmbeddedCompat } from '../js/bake/src/__exact_env.mjs';
import { nativeBuild } from './agent-build.mjs';
import { refuseBackendOrigin, refuseBinaryBackend } from './agent-launch.mjs';
import { nativeFetchOrigins, resolveFaultPrefix, resolveNativeFaultOrigins } from './agent-test.mjs';
import { resolveApp } from './app.mjs';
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

function minimalMachO(payload, dylibs = []) {
  const cmds = dylibs.map(name => {
    const raw = Buffer.from(`${name}\0`, 'utf8');
    const size = Math.ceil((24 + raw.length) / 8) * 8;
    const cmd = Buffer.alloc(size);
    cmd.writeUInt32LE(0xc, 0); // LC_LOAD_DYLIB
    cmd.writeUInt32LE(size, 4);
    cmd.writeUInt32LE(24, 8);
    raw.copy(cmd, 24);
    return cmd;
  });
  const cmdBuf = Buffer.concat(cmds);
  const header = Buffer.alloc(32);
  header.writeUInt32LE(0xfeedfacf, 0);
  header.writeUInt32LE(cmds.length, 16);
  header.writeUInt32LE(cmdBuf.length, 20);
  return Buffer.concat([header, cmdBuf, Buffer.from(payload, 'utf8')]);
}

beforeAll(() => {
  const targetDir = process.env.CARGO_TARGET_DIR;
  const debug = targetDir ? resolve(ROOT, targetDir, 'debug', `contract${EXE}`) : undefined;
  if (builtContract(process.env, debug ? { debug } : {})) return;
  const build = compilerCargo('build', process.env, targetDir);
  const r = spawnSync(build.cmd, build.pre, { cwd: ROOT, env: build.env, encoding: 'utf8', timeout: 300_000 });
  expect(r.status, r.stderr || r.error?.message).toBe(0);
}, 300_000);

test('Mac drives use the assembled app bundle even without catalogs or widgets, and the sample host its own', () => {
  const parent = mkdtempSync(join(tmpdir(), 'exact-ats-drive-')), dir = join(parent, 'ats-drive');
  try {
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const paths = appleArtifacts(app);
    expect(appleRunBinary(app)).toBe(resolve(paths.bundle, 'Contents/MacOS', paths.executable));
    const host = appleArtifacts(app, { host: true });
    expect(appleRunBinary(app, true)).toBe(resolve(host.bundle, 'Contents/MacOS', 'ExactHostMac'));
    expect(host.bundle).toMatch(/ Host\.app$/);
  } finally { rmSync(parent, { recursive: true, force: true }); }
});

test('EXACT_MAC_BIN reads embedded compat from executable or ExactCore.framework, mixed EXACT_BACKEND_ORIGIN beats Rust loopback, and Apple env overrides align launch and grants (#3609)', async () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-apple-mixed-')));
  const targetDir = join(parent, 'target');
  const withTarget = (app) => Object.create(app, { target: { value: targetDir, enumerable: true } });
  const put = (file, bytes) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, bytes); };
  const compatDoc = (appId, platform, ceiling, { id = '0'.repeat(32), extra = {}, embedded } = {}) => ({
    id,
    inputs: { app: appId, platform, grantCeiling: ceiling, javascriptGrants: null, rustGrants: ceiling, ...extra },
    target: 'fixture-target',
    ...(embedded ? { embedded } : {}),
  });
  try {
    // 1. EXACT_MAC_BIN without any adjacent receipt.json reads embedded compat from the Mach-O binary or its framework.
    const rustDir = join(parent, 'macrust');
    createApp(rustDir, { rust: true });
    const rustApp = resolveApp(rustDir, { useOutput: false });
    const baseEnv = { CARGO_TARGET_DIR: targetDir, EXACT_APPLE_OUTPUT: join(parent, 'apple-out'), EXACT_UPDATE_TRUST: 'development' };

    const standaloneBin = join(parent, 'standalone/MacRust');
    put(standaloneBin, minimalMachO(JSON.stringify(compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:4123\n', { id: 'a'.repeat(32) }))));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: standaloneBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4123']);
    const macWarnings = [];
    expect(resolveFaultPrefix('/api/', nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: standaloneBin }, { host: 'macos' }), s => macWarnings.push(s), { host: 'macos' })).toBe('http://127.0.0.1:4123/api/');
    expect(resolveFaultPrefix('http://127.0.0.1:4123/', nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: standaloneBin }, { host: 'macos' }), s => macWarnings.push(s), { host: 'macos' })).toBe('http://127.0.0.1:4123/');
    expect(macWarnings).toEqual([]);
    // Even if web's app.ts keeps a literal const origin, a standalone Rust-only Mach-O skips TS backend refusal.
    put(join(rustDir, 'app.ts'), "const origin = 'http://127.0.0.1:4444';\nexport const grants = `net.fetch ${origin}`;\n");
    const standaloneReceipt = join(parent, 'standalone/receipt.json');
    expect(() => refuseBinaryBackend(standaloneBin, rustApp, { receipt: standaloneReceipt })).not.toThrow();
    put(standaloneReceipt, JSON.stringify({ build: {
      compat: compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:9999\n', { id: 'd'.repeat(32), embedded: { typescript: true } }),
      backendOrigin: 'http://127.0.0.1:9999',
    } }));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: standaloneBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4123']);
    expect(() => refuseBinaryBackend(standaloneBin, rustApp, { receipt: standaloneReceipt })).not.toThrow();
    put(standaloneReceipt, JSON.stringify({ build: { compat: { id: 'a'.repeat(32) } } }));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: standaloneBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4123']);
    rmSync(join(rustDir, 'app.ts'), { force: true });

    // Linked against ExactCore.framework inside a .app bundle (../Frameworks/ExactCore.framework/ExactCore) without receipt.json.
    const fwBundleBin = join(parent, 'fw-bundle/MacRust.app/Contents/MacOS/MacRust');
    put(fwBundleBin, minimalMachO('', ['@rpath/ExactCore.framework/Versions/A/ExactCore']));
    put(join(parent, 'fw-bundle/MacRust.app/Contents/Frameworks/ExactCore.framework/ExactCore'),
      minimalMachO(JSON.stringify(compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:4124\n', { id: 'b'.repeat(32) }))));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: fwBundleBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4124']);

    // Bare binary beside Frameworks/ExactCore.framework/ExactCore, plus stale receipt.json ignored when embedded id differs.
    const bareFwBin = join(parent, 'fw-bare/MacRust');
    put(bareFwBin, minimalMachO('', ['@rpath/ExactCore.framework/ExactCore']));
    put(join(parent, 'fw-bare/Frameworks/ExactCore.framework/ExactCore'),
      minimalMachO(JSON.stringify(compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:4125\n', { id: 'c'.repeat(32) }))));
    put(join(parent, 'fw-bare/receipt.json'),
      JSON.stringify({ build: { compat: compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:9999\n', { id: 'd'.repeat(32) }) } }));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: bareFwBin }, { host: 'macos' })).toEqual(['http://127.0.0.1:4125']);

    // Wrong app id embedded in EXACT_MAC_BIN is refused even if a sidecar receipt names this app.
    const wrongBin = join(parent, 'wrong/MacRust');
    put(wrongBin, minimalMachO(JSON.stringify(compatDoc('com.other.app', 'macos', 'net.fetch http://127.0.0.1:4126\n', { id: 'e'.repeat(32) }))));
    put(join(parent, 'wrong/receipt.json'), JSON.stringify({ build: { compat: compatDoc(rustApp.id, 'macos', 'net.fetch http://127.0.0.1:4127\n') } }));
    expect(nativeFetchOrigins(rustApp, { ...baseEnv, EXACT_MAC_BIN: wrongBin }, { host: 'macos' })).toEqual([]);

    // A mixed build's backend resolves aliases. Its full ceiling validates literals.
    const mixedDir = join(parent, 'mixedbackend');
    createApp(mixedDir);
    const mixedManifest = JSON.parse(readFileSync(join(mixedDir, 'app.json'), 'utf8'));
    mixedManifest.rust = { data: { crate: 'mixedbackend-data', type: 'mixedbackend_data::Mixed' } };
    writeFileSync(join(mixedDir, 'app.json'), JSON.stringify(mixedManifest, null, 2));
    writeFileSync(join(mixedDir, 'app.ts'), "const origin = 'https://literal.example';\nexport const grants = `net.fetch ${origin}`;\nexport const greeting = () => ({ text: 'hi' });\n");
    put(join(mixedDir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(mixedDir, 'app.ts')]], types: [] }));
    const mixedApp = resolveApp(mixedDir, { useOutput: false });
    const mixed = appleArtifacts(withTarget(mixedApp), { destination: 'ios-simulator', env: baseEnv });
    const mixedCompat = compatDoc(mixedApp.id, 'ios', 'net.fetch https://selected.example\nnet.fetch https://cdn.example\nnet.fetch http://127.0.0.1:9\n', {
      extra: { javascriptGrants: 'net.fetch https://selected.example\nnet.fetch https://cdn.example\n', rustGrants: 'net.fetch http://127.0.0.1:9\n' },
      embedded: { trust: 'development', typescript: true },
    });
    put(join(mixed.bundle, mixed.executable), minimalMachO(JSON.stringify(mixedCompat)));
    put(join(mixed.bundle, 'receipt.json'), JSON.stringify({ build: { compat: mixedCompat, backendOrigin: 'https://selected.example' } }));
    put(join(mixed.products, 'receipt.json'), JSON.stringify({ build: { compat: { ...mixedCompat, id: 'f'.repeat(32) }, backendOrigin: 'https://stale.example' } }));
    const selectedCtx = resolveNativeFaultOrigins(mixedApp, { ...baseEnv, EXACT_BACKEND_ORIGIN: 'https://selected.example' }, { host: 'ios' });
    expect(selectedCtx).toEqual({ origins: ['https://selected.example', 'https://cdn.example', 'http://127.0.0.1:9'], backend: 'https://selected.example', unavailable: null });
    const mixedWarnings = [];
    expect(resolveFaultPrefix('backend/api/', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend })).toBe('https://selected.example/api/');
    expect(resolveFaultPrefix('/api/', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend })).toBe('https://selected.example/api/');
    expect(resolveFaultPrefix('http://127.0.0.1:9/shop', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend })).toBe('http://127.0.0.1:9/shop');
    expect(resolveFaultPrefix('https://selected.example/api', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend })).toBe('https://selected.example/api');
    expect(resolveFaultPrefix('https://cdn.example/image', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend })).toBe('https://cdn.example/image');
    expect(mixedWarnings).toEqual([]);
    resolveFaultPrefix('http://127.0.0.1:8888/shop', selectedCtx.origins, s => mixedWarnings.push(s), { host: 'ios', backend: selectedCtx.backend });
    expect(mixedWarnings).toHaveLength(1);
    const otherSelection = resolveNativeFaultOrigins(mixedApp, { ...baseEnv, EXACT_BACKEND_ORIGIN: 'https://other.example' }, { host: 'ios' });
    expect(otherSelection).toEqual(selectedCtx);

    // 3. runTests({ host: 'ios', env: { EXACT_APPLE_OUTPUT: B } }) resolves grants AND selects B's bundle in openIOS,
    //    and openStdio({ host: 'macos', env: { EXACT_APPLE_OUTPUT: B } }) launches B's macOS binary over process.env's A.
    const outA = join(parent, 'apple-A'), outB = join(parent, 'apple-B');
    const envA = { CARGO_TARGET_DIR: targetDir, EXACT_APPLE_OUTPUT: outA, EXACT_UPDATE_TRUST: 'development' };
    const envB = { CARGO_TARGET_DIR: targetDir, EXACT_APPLE_OUTPUT: outB, EXACT_UPDATE_TRUST: 'development' };
    const iosA = appleArtifacts(withTarget(rustApp), { destination: 'ios-simulator', env: envA });
    const iosB = appleArtifacts(withTarget(rustApp), { destination: 'ios-simulator', env: envB });
    const future = new Date(Date.now() + 60_000);
    const iosReceipt = (target, port) => JSON.stringify({
      target,
      started: future.toISOString(),
      build: { trust: 'development', compat: compatDoc(rustApp.id, 'ios', `net.fetch http://127.0.0.1:${port}\n`) },
    });
    put(join(iosA.bundle, 'receipt.json'), iosReceipt(iosA.target, 4111));
    put(join(iosB.bundle, 'receipt.json'), iosReceipt(iosB.target, 4222));
    const macA = appleArtifacts(withTarget(rustApp), { destination: 'macos', env: envA });
    const macB = appleArtifacts(withTarget(rustApp), { destination: 'macos', env: envB });
    const macExeA = join(macA.bundle, 'Contents/MacOS', macA.executable);
    const macExeB = join(macB.bundle, 'Contents/MacOS', macB.executable);
    put(macExeA, '#!/bin/sh\nprintf \'{"ready":true,"boot":{"id":"mac-A"}}\\n\'\nread _\n');
    put(macExeB, '#!/bin/sh\nprintf \'{"ready":true,"boot":{"id":"mac-B"}}\\n\'\nread _\n');
    chmodSync(macExeA, 0o755);
    chmodSync(macExeB, 0o755);
    mkdirSync(macA.capture, { recursive: true });
    mkdirSync(macB.capture, { recursive: true });
    const macReceipt = (target, port) => JSON.stringify({
      target,
      started: future.toISOString(),
      build: { trust: 'development', binary: { sha256: 'dev', inputs: [], missing: [], directories: [] }, compat: compatDoc(rustApp.id, 'macos', `net.fetch http://127.0.0.1:${port}\n`) },
    });
    put(join(macA.bundle, 'Contents/Resources/receipt.json'), macReceipt(macA.target, 4111));
    put(join(macB.bundle, 'Contents/Resources/receipt.json'), macReceipt(macB.target, 4222));

    const mixedTest = join(mixedDir, 'mixed.test.contract');
    writeFileSync(mixedTest, 'test "mixed backend"\n  fail fetch "backend/api/"\n  fail fetch "http://127.0.0.1:9/shop"\n  fail fetch "https://cdn.example/image"\n  expect state ready == true\n');
    const iosTest = join(rustDir, 'ios-out.test.contract');
    writeFileSync(iosTest, 'test "ios output"\n  fail fetch "/api/"\n  expect state ready == true\n');

    const script = join(parent, 'apple-env-check.mjs');
    writeFileSync(script, `
      import assert from 'node:assert/strict';
      import { mock } from 'bun:test';
      import { EventEmitter } from 'node:events';
      import * as net from 'node:net';
      import * as appleBuild from ${JSON.stringify(fileURLToPath(new URL('../host/apple/build.mjs', import.meta.url)))};
      import * as appleDevices from ${JSON.stringify(fileURLToPath(new URL('../host/apple/devices.mjs', import.meta.url)))};
      import * as appleAssets from ${JSON.stringify(fileURLToPath(new URL('../host/apple/assets.mjs', import.meta.url)))};
      import * as appleTouches from ${JSON.stringify(fileURLToPath(new URL('../host/apple/touches.mjs', import.meta.url)))};
      import * as agentLaunch from ${JSON.stringify(fileURLToPath(new URL('./agent-launch.mjs', import.meta.url)))};
      import * as agentWire from ${JSON.stringify(fileURLToPath(new URL('./agent-wire.mjs', import.meta.url)))};
      import * as cleanup from ${JSON.stringify(fileURLToPath(new URL('./sweep.mjs', import.meta.url)))};

      const seenBundles = [];
      let seenLaunchFault = null;
      mock.module(${JSON.stringify(fileURLToPath(new URL('../host/apple/build.mjs', import.meta.url)))}, () => ({
        ...appleBuild,
        assertAppleIdentity() {},
        install(_dev, bundle) { seenBundles.push(bundle); },
      }));
      mock.module(${JSON.stringify(fileURLToPath(new URL('../host/apple/devices.mjs', import.meta.url)))}, () => ({
        ...appleDevices,
        simulator: () => ({ udid: 'SIM-1', name: 'Fixture' }),
        withSoftwareKeyboard: (_dev, fn) => fn(),
        showSimulator() {},
        crashWatch: () => () => [],
        keepInstalledRelease: (_udid, _id, bundle) => { seenBundles.push(bundle); return { install: false, container: bundle }; },
      }));
      mock.module(${JSON.stringify(fileURLToPath(new URL('../host/apple/assets.mjs', import.meta.url)))}, () => ({
        ...appleAssets,
        simulatorAssetRoot: (installed) => installed,
      }));
      mock.module(${JSON.stringify(fileURLToPath(new URL('../host/apple/touches.mjs', import.meta.url)))}, () => ({
        ...appleTouches,
        withAccessibilityRuntime: (_udid, _enabled, fn) => fn(),
      }));
      mock.module(${JSON.stringify(fileURLToPath(new URL('./agent-launch.mjs', import.meta.url)))}, () => ({
        ...agentLaunch,
        exclusiveIOS: (_udid, _id, fn) => fn(),
        receiptChanges: () => [],
      }));
      mock.module(${JSON.stringify(fileURLToPath(new URL('./sweep.mjs', import.meta.url)))}, () => ({
        ...cleanup,
        startSweep() {},
      }));
      const realJsonLines = agentWire.jsonLines;
      mock.module(${JSON.stringify(fileURLToPath(new URL('./agent-wire.mjs', import.meta.url)))}, () => ({
        ...agentWire,
        simulatorConsole: (spawnFn) => {
          spawnFn();
          const child = { kill() {} };
          return { done: false, retry: () => false, exited: Promise.resolve(0), process: child };
        },
        jsonLines: (r, w, lines) => r === w ? ({
          next: async () => ({ ready: true }),
          ask: async (req) => req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] }
            : req?.op === 'state' ? { mutationRequests: 0, slots: { ready: true } } : { clock: 0, lines: [] },
          fail() {},
        }) : realJsonLines(r, w, lines),
      }));
      mock.module('node:net', () => ({
        ...net,
        connect() {
          const s = new EventEmitter();
          s.end = () => s.emit('close');
          queueMicrotask(() => s.emit('connect'));
          return s;
        },
      }));
      import * as cp from 'node:child_process';
      const realSpawn = cp.spawn;
      mock.module('node:child_process', () => ({
        ...cp,
        spawn(cmd, args, opts) {
          if (cmd === 'xcrun') {
            seenLaunchFault = opts?.env?.SIMCTL_CHILD_EXACT_AGENT_FAIL_FETCH ?? null;
            return new EventEmitter();
          }
          return realSpawn(cmd, args, opts);
        },
      }));

      const { runTests } = await import(${AGENT_TEST_MODULE});
      const { openStdio } = await import(${JSON.stringify(fileURLToPath(new URL('./agent-stdio.mjs', import.meta.url)))});

      // process.env names A, runTests({ env }) names B: BOTH grant lookup and openIOS select B.
      process.env.EXACT_APPLE_OUTPUT = ${JSON.stringify(outA)};
      process.env.EXACT_UPDATE_TRUST = 'development';
      const iosRes = await runTests({
        host: 'ios',
        app: ${JSON.stringify(rustDir)},
        file: ${JSON.stringify(iosTest)},
        env: { CARGO_TARGET_DIR: ${JSON.stringify(targetDir)}, EXACT_APPLE_OUTPUT: ${JSON.stringify(outB)}, XDG_CACHE_HOME: ${JSON.stringify(join(parent, 'cache'))} },
      });
      assert.equal(iosRes.passed, 1, JSON.stringify(iosRes.results));
      assert.equal(seenLaunchFault, 'http://127.0.0.1:4222/api/');
      assert.deepEqual(seenBundles, [${JSON.stringify(iosB.bundle)}]);

      // openStdio on macOS honors env.EXACT_APPLE_OUTPUT over process.env.EXACT_APPLE_OUTPUT.
      const macCarrier = await openStdio({ host: 'macos', app: ${JSON.stringify(rustDir)}, env: { CARGO_TARGET_DIR: ${JSON.stringify(targetDir)}, EXACT_APPLE_OUTPUT: ${JSON.stringify(outB)} } });
      try {
        assert.equal(macCarrier.boot?.id, 'mac-B');
      } finally {
        await macCarrier.close();
      }
    `);
    const childEnv = cleanChildEnv({
      CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR,
      EXACT_UPDATE_TRUST: 'development',
    });
    const r = spawnSync(process.execPath, [script], { env: childEnv, encoding: 'utf8', timeout: 30_000 });
    expect(r.status, r.stdout + r.stderr).toBe(0);
    expect(r.stderr).not.toContain('matches no granted origin');

    // Run mixed-app runTests end-to-end (with stubbed open) to verify backend/api/ targets selected backend and Rust literal warns nothing.
    const mixedScript = join(parent, 'mixed-run-check.mjs');
    writeFileSync(mixedScript, stubAgentHeader + `
      const seen = [];
      const fakeSession = (host) => ({
        host, now: 0,
        op: async (req) => req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] } : { clock: 0, lines: [] },
        clock: async () => ({}),
        state: async () => ({ mutationRequests: 0, slots: { ready: true } }),
        logs: async () => ({ lines: [] }),
        close: async () => {},
      });
      stubOpen(async (opts) => { seen.push(opts.failFetch); return fakeSession(opts.host); });
      const { runTests } = await import(${AGENT_TEST_MODULE});
      const res = await runTests({
        host: 'ios',
        app: ${JSON.stringify(mixedDir)},
        file: ${JSON.stringify(mixedTest)},
        env: { ...${JSON.stringify(baseEnv)}, EXACT_BACKEND_ORIGIN: 'https://selected.example', XDG_CACHE_HOME: ${JSON.stringify(join(parent, 'cache'))} },
      });
      assert.equal(res.passed, 1, JSON.stringify(res.results));
      assert.deepEqual(seen, ['https://selected.example/api/\\nhttp://127.0.0.1:9/shop\\nhttps://cdn.example/image']);
    `);
    const rMixed = spawnSync(process.execPath, [mixedScript], { env: childEnv, encoding: 'utf8', timeout: 30_000 });
    expect(rMixed.status, rMixed.stdout + rMixed.stderr).toBe(0);
    expect(rMixed.stderr).not.toContain('matches no granted origin');
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 30_000);

test.each(['ios', 'macos'])('%s fault grants follow the executable when its receipts are stale', host => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-apple-grant-binding-')));
  const put = (path, bytes) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, bytes); };
  try {
    createApp(join(dir, 'shop'), { rust: true });
    const app = resolveApp(join(dir, 'shop'), { useOutput: false });
    put(join(app.dir, 'app.ts'), "const origin = 'http://127.0.0.1:9002';\n");
    const env = { EXACT_APPLE_OUTPUT: join(dir, 'apple'), EXACT_UPDATE_TRUST: 'development' };
    const ios = host === 'ios';
    const { bundle, executable, products, target } = appleArtifacts(app, { destination: ios ? 'ios-simulator' : host, env });
    const compat = (id, port) => ({ id: id.repeat(32), inputs: { app: app.id, platform: host, grantCeiling: `net.fetch http://127.0.0.1:${port}\n` } });
    const actual = compat('a', 9001), stale = compat('b', 9002);
    put(join(bundle, ios ? executable : `Contents/MacOS/${executable}`), minimalMachO(JSON.stringify(actual)));
    for (const receipt of [join(products, 'receipt.json'), join(bundle, ios ? 'receipt.json' : 'Contents/Resources/receipt.json')]) {
      put(receipt, JSON.stringify({ target, build: { compat: stale, typescript: true, backendOrigin: 'http://127.0.0.1:9002' } }));
    }
    const context = resolveNativeFaultOrigins(app, env, { host });
    expect(context.origins).toEqual(['http://127.0.0.1:9001']);
    expect(resolveFaultPrefix('/api/', context.origins, () => {}, { host })).toBe('http://127.0.0.1:9001/api/');
    const build = nativeBuild(host, app, { env });
    expect(build.typescript).toBe(false);
    expect(build.backendOrigin).toBeNull();
    expect(() => refuseBackendOrigin(build, app)).not.toThrow();
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('recording a Linux build reads grants from the bytes it hashes after Cargo rewrites OUT_DIR', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-linux-grant-binding-'));
  try {
    const app = { id: 'com.exact.fixture', dir, manifest: {} };
    const bin = join(dir, 'fixture-linux');
    const baked = join(dir, 'build/fixture-linux-0123456789abcdef/out');
    const compatFile = join(baked, 'compat.json');
    const compat = (id, port) => JSON.stringify({ id: id.repeat(32), inputs: { app: app.id, platform: 'linux', grantCeiling: `net.fetch http://127.0.0.1:${port}\n` } });
    mkdirSync(baked, { recursive: true });
    writeFileSync(bin, `executable\0${compat('a', 9001)}\0`);
    writeFileSync(`${bin}.d`, `${bin}: ${compatFile}\n`);
    writeFileSync(compatFile, compat('b', 9002));
    recordBuiltSettings(bin, app);
    expect(boundSettings(bin)?.grants).toBe('net.fetch http://127.0.0.1:9001\n');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a large baked compatibility record remains discoverable in a Mach-O', () => {
  const compat = { id: 'a'.repeat(32), inputs: {
    app: 'com.exact.fixture',
    assets: Array.from({ length: 20_000 }, (_, i) => ({ path: `assets/image-${i}.png`, digest: 'c'.repeat(64), bytes: 1024 })),
  } };
  const payload = JSON.stringify(compat);
  expect(Buffer.byteLength(payload)).toBeGreaterThan(2 * 1024 * 1024);
  const records = scanEmbeddedCompat(minimalMachO(payload));
  expect(records).toHaveLength(1);
  expect(records[0]).toEqual(compat);
});

test('interactive fault aliases stay bound to the executable at launch', () => {
  const parent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-drive-')));
  try {
    const dir = join(parent, 'rustdrive');
    createApp(dir, { rust: true });
    const app = resolveApp(dir, { useOutput: false });
    const bin = join(parent, 'RustDriveBin');
    const executable = port => minimalMachO(JSON.stringify({
      id: String(port).repeat(32),
      inputs: { app: app.id, platform: 'macos', grantCeiling: `net.fetch http://127.0.0.1:412${port}\n` },
    }));
    writeFileSync(bin, executable(3));
    const child = spawnSync(process.execPath, ['-e', `
      import assert from 'node:assert/strict';
      import { writeFileSync } from 'node:fs';
      import { main } from ${AGENT_MODULE};
      const requests = [];
      const nextBuild = Buffer.from(${JSON.stringify(executable(4).toString('base64'))}, 'base64');
      await main(['macos', '--json', 'fail fetch /api/', 'pass fetch /api/'], {
        driveServer: async () => null,
        resolveDevice: () => 'fixture',
        exclusiveNativeStore: async (_, launch) => launch(),
        open: async () => ({
          close: async () => {},
          op: async ({ faults }) => {
            if (!faults) return {};
            requests.push(faults);
            if (faults.fail) writeFileSync(process.env.EXACT_MAC_BIN, nextBuild);
            return {};
          },
        }),
      });
      assert.deepEqual(requests, [{ fail: 'http://127.0.0.1:4123/api/' }, { pass: 'http://127.0.0.1:4123/api/' }]);
    `], { cwd: ROOT, env: cleanChildEnv({ EXACT_APP_DIR: dir, EXACT_MAC_BIN: bin }), encoding: 'utf8', timeout: 30_000 });
    expect(child.status, child.stderr).toBe(0);
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 30_000);
