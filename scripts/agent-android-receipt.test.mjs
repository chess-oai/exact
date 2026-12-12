// Android production receipt finalization and Kotlin binary-input evidence (LLP 1030.007 §6).
import { expect, test } from 'bun:test';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { completeBuild, pendingBuildInputs, readBuilds } from './app.mjs';
import { androidDeploy, reverseRoot, writeAndroidBuildReceipts } from './agent-android.mjs';

function syntheticAndroidBake(root, { withAppKotlin = false } = {}) {
  const appDir = resolve(root, 'app'), wsDir = resolve(root, 'ws'), hostDir = resolve(wsDir, 'host');
  const targetDir = resolve(root, 'target'), bakeOut = resolve(root, 'bake-out');
  const target = 'aarch64-linux-android';
  const baked = resolve(root, 'staged-baked');
  const rootBuild = resolve(targetDir, target, 'release/build/host-pkg/0123456789abcdef');
  const rootOutput = resolve(rootBuild, 'out'), rootRun = resolve(rootBuild, 'run');
  const scriptBuild = resolve(targetDir, 'release/build/host-pkg/fedcba9876543210/out');
  for (const d of [appDir, hostDir, rootOutput, rootRun, scriptBuild, baked, bakeOut]) mkdirSync(d, { recursive: true });
  writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ app: { id: 'com.exact.androidreceipt', name: 'Receipt' } }));
  if (withAppKotlin) {
    mkdirSync(resolve(appDir, 'modules/android'), { recursive: true });
    writeFileSync(resolve(appDir, 'modules/android/Custom.kt'), 'package com.exact.androidreceipt\nclass Custom\n');
  }
  writeFileSync(resolve(wsDir, 'Cargo.toml'), '[workspace]\nmembers = ["host"]\n');
  writeFileSync(resolve(wsDir, 'Cargo.lock'), 'version = 4\n');
  const hostManifest = resolve(hostDir, 'Cargo.toml'), hostSrc = resolve(hostDir, 'lib.rs'), scriptSrc = resolve(hostDir, 'build.rs');
  writeFileSync(hostManifest, '[package]\nname = "host-pkg"\nversion = "0.1.0"\n');
  writeFileSync(hostSrc, ''); writeFileSync(scriptSrc, 'fn main() {}\n');
  const libOut = resolve(rootOutput, 'libhost_pkg.so'), libDep = resolve(rootOutput, 'host_pkg.d');
  const scriptOut = resolve(scriptBuild, 'build_script_build'), scriptDep = resolve(scriptBuild, 'build_script_build.d');
  writeFileSync(libOut, 'so'); writeFileSync(libDep, `${libDep}: ${hostSrc}\n`);
  writeFileSync(scriptOut, 'bin'); writeFileSync(scriptDep, `${scriptDep}: ${scriptSrc}\n`);
  writeFileSync(resolve(rootRun, 'stdout'), '');
  writeFileSync(resolve(baked, 'app.plan'), 'plan-bytes');
  writeFileSync(resolve(baked, 'artifacts.json'), JSON.stringify({ version: 1, artifacts: [], sources: {}, extensions: {} }));
  writeFileSync(resolve(baked, 'compat.json'), '{"id":"' + 'a'.repeat(32) + '","target":"' + target + '","inputs":{"app":"com.exact.androidreceipt","platform":"android","ratio":1.0,"store":{"L":"1"},"keys":{}},"delivery":{},"embedded":{"trust":"production"}}');
  const rootPkg = { id: 'host-pkg', name: 'host-pkg', version: '0.1.0', source: null, manifest_path: hostManifest,
    targets: [{ kind: ['cdylib'], name: 'host_pkg', src_path: hostSrc }, { kind: ['custom-build'], name: 'build-script-build', src_path: scriptSrc }] };
  const metadata = { workspace_root: wsDir, target_directory: targetDir, build_directory: targetDir, packages: [rootPkg] };
  const graph = { metadata, packages: new Map([[rootPkg.id, rootPkg]]), root: rootPkg, roles: new Map([[rootPkg.id, new Set([target, 'host'])]]), cargoGraphs: new Map([[wsDir, metadata]]) };
  const cargo = { workspace: wsDir, metadata };
  const messages = [
    { reason: 'compiler-artifact', package_id: rootPkg.id, target: { kind: ['custom-build'], name: 'build-script-build', src_path: scriptSrc }, filenames: [scriptOut], executable: scriptOut, features: [], profile: {}, cargo },
    { reason: 'build-script-executed', package_id: rootPkg.id, out_dir: rootOutput, cfgs: [], linked_libs: [], linked_paths: [], env: [], cargo },
    { reason: 'compiler-artifact', package_id: rootPkg.id, target: { kind: ['cdylib'], name: 'host_pkg', src_path: hostSrc }, filenames: [libOut], features: [], profile: {}, cargo },
  ];
  const app = { id: 'com.exact.androidreceipt', name: 'receipt', dir: appDir, workspace: wsDir, target: targetDir, manifest: { app: { id: 'com.exact.androidreceipt', name: 'Receipt' } } };
  const env = { ...process.env, EXACT_BAKED: baked, EXACT_BAKE_OUTPUT: bakeOut, EXACT_UPDATE_TRUST: 'production' };
  return { app, appDir, bakeOut, baked, env, graph, messages, rootPkg, target };
}

test('Android completeBuild defers receipt output until packaging succeeds and tracks reader and app Kotlin', () => {
  const root = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-android-receipt-')));
  try {
    const f = syntheticAndroidBake(root, { withAppKotlin: false });
    const receipt = completeBuild(f.app, 'android', f.target, f.graph, f.messages, [{ package: f.rootPkg.id, name: 'host_pkg' }], f.env, new Map(), { products: [], watchedDirectories: [] }, [], Infinity, undefined, false);

    // Deferred recording: a packaging failure leaves no receipt or compat file in EXACT_BAKE_OUTPUT.
    expect(readdirSync(f.bakeOut)).toEqual([]);
    expect(readBuilds(f.app, f.env)).toEqual([]);

    // Reader Kotlin/Gradle sources and absent app Kotlin directory are part of binary-input evidence.
    expect(receipt.binary.inputs.some(i => i.name.endsWith('host/android/canvas/src/main/java/dev/exact/canvas/ExactActivity.kt'))).toBe(true);
    expect(receipt.binary.inputs.some(i => i.name.endsWith('host/android/app/build.gradle.kts'))).toBe(true);
    expect(receipt.binary.missing).toContain(resolve(f.appDir, 'modules/android'));
    expect(pendingBuildInputs(receipt)).toEqual([]);

    // Creating app Kotlin invalidates the receipt's binary freshness.
    mkdirSync(resolve(f.appDir, 'modules/android'), { recursive: true });
    writeFileSync(resolve(f.appDir, 'modules/android/Custom.kt'), 'package com.exact.androidreceipt\nclass Custom\n');
    expect(pendingBuildInputs(receipt)).toContain(resolve(f.appDir, 'modules/android'));

    // Re-evaluating with app Kotlin present tracks the file by content and changes binary.sha256.
    const withKotlin = completeBuild(f.app, 'android', f.target, f.graph, f.messages, [{ package: f.rootPkg.id, name: 'host_pkg' }], f.env, new Map(), { products: [], watchedDirectories: [] }, [], Infinity, undefined, false);
    expect(withKotlin.binary.sha256).not.toBe(receipt.binary.sha256);
    expect(withKotlin.binary.inputs.some(i => i.path === resolve(f.appDir, 'modules/android/Custom.kt'))).toBe(true);
    expect(pendingBuildInputs(withKotlin)).toEqual([]);
    writeFileSync(resolve(f.appDir, 'modules/android/Custom.kt'), 'package com.exact.androidreceipt\nclass Custom { val v = 2 }\n');
    expect(pendingBuildInputs(withKotlin).some(entry => entry.includes('modules/android/Custom.kt'))).toBe(true);

    // Finalizing after packaging writes .build.json and companion packaging receipts atomically with exact numbers.
    writeAndroidBuildReceipts(f.app, f.env, [withKotlin]);
    expect(existsSync(resolve(f.bakeOut, `android-${f.target}.build.json`))).toBe(true);
    expect(existsSync(resolve(f.bakeOut, `android-${f.target}.json`))).toBe(true);
    expect(existsSync(resolve(f.bakeOut, `android-${f.target}.plan`))).toBe(true);
    expect(existsSync(resolve(f.bakeOut, `android-${f.target}.artifacts.json`))).toBe(true);
    expect(readFileSync(resolve(f.bakeOut, `android-${f.target}.build.json`), 'utf8')).toContain('"ratio":1.0');
    expect(readBuilds(f.app, f.env).length).toBe(1);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test.skipIf(process.platform === 'win32')('a carrier close handler whose reverse release fails logs instead of throwing uncaught', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-adb-close-err-'));
  const serial = `fixture-close-${process.pid}-${Date.now()}`;
  const adb = resolve(dir, 'platform-tools/adb');
  const bin = resolve(dir, 'app');
  mkdirSync(resolve(dir, 'platform-tools'), { recursive: true });
  writeFileSync(bin, 'stand-in');
  writeFileSync(adb, `#!/usr/bin/env bun
const args = process.argv.slice(2);
const cmd = args[0] === '-s' ? args.slice(2) : args;
if (cmd[0] === 'reverse' && cmd[1] === '--list') process.exit(0);
if (cmd[0] === 'reverse' && cmd[1] === '--no-rebind') process.exit(0);
if (cmd[0] === 'shell' && cmd[1] === '-T') { console.log('{"ready":true}'); setInterval(() => {}, 1000); }
`, { mode: 0o755 });
  const env = { ...process.env, ANDROID_HOME: dir, ANDROID_SERIAL: serial, XDG_CACHE_HOME: resolve(dir, 'cache'), EXACT_AGENT: '1', EXACT_AUTH_FIXTURE: 'http://127.0.0.1:4791' };
  const uncaught = [];
  const onUncaught = (err) => uncaught.push(err);
  process.on('uncaughtException', onUncaught);
  let child;
  try {
    child = androidDeploy({ id: 'dev.exact.closeerr', dir }, bin, env).spawn();
    await once(child.stdout, 'data');
    // Remove the fixture's reverse root permissions/adb so the close handler's reverse release fails.
    rmSync(adb, { force: true });
    writeFileSync(adb, '#!/bin/sh\nexit 1\n', { mode: 0o755 });
    const closed = once(child, 'close');
    child.kill('SIGKILL');
    await closed;
    await new Promise(r => setTimeout(r, 50));
    expect(uncaught).toEqual([]);
  } finally {
    process.off('uncaughtException', onUncaught);
    if (child && child.exitCode === null && child.signalCode === null) { try { child.kill('SIGKILL'); } catch {} }
    rmSync(dir, { recursive: true, force: true });
    rmSync(reverseRoot(serial), { recursive: true, force: true });
  }
}, 60_000);
