// Native test runs reuse their startup check and simulator lookups (expo/exact#1400).
import { spyOn, test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { appleArtifacts, shippedReceipt } from '../host/apple/build.mjs';
import { buildFirst, nativeBuild, refuseBuild } from './agent-build.mjs';
import { receiptChanges } from './agent-launch.mjs';
import { foldTaken, rotateSimulator } from './duo/hinge.mjs';
import { resolveApp } from './app.mjs';

const root = resolve(import.meta.dir, '..');
function fixture() {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-launch-once-')));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'launch-once', app: { id: 'com.exact.launch-once', name: 'Launch Once' } }));
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "hello"\n');
  return dir;
}
function run(script, dir) {
  const env = { ...process.env, EXACT_APP_DIR: dir, DEVELOPER_DIR: '/stub/Xcode' };
  for (const key of ['CARGO_TARGET_DIR', 'EXACT_MAC_BIN', 'EXACT_BUILD_CHECKED', 'EXACT_BUILD_CHECK_OUT', 'EXACT_APPLE_OUTPUT', 'EXACT_BAKE_OUTPUT', 'EXACT_BACKEND_ORIGIN', 'EXACT_SIM', 'EXACT_VARIANT']) delete env[key];
  const r = spawnSync(process.execPath, ['-e', script], { cwd: root, env, encoding: 'utf8', timeout: 20000 });
  assert.equal(r.status, 0, r.stdout + r.stderr + (r.error ?? ''));
}

test('an authored name assertion requests UIKit accessibility without making launch depend on it', () => {
  const dir = fixture(), file = resolve(dir, 'accessibility.test.contract');
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as tools from './scripts/tools.mjs';
    const authored = { properties: [], tests: [{ name: 'name', steps: [
      { op: 'clock', arg: 'settle', line: 2 },
      { op: 'expect-name', target: 'title', value: 'Hello', line: 3 },
    ] }] };
    mock.module('./scripts/tools.mjs', () => ({ ...tools,
      contractTool: () => ({ cmd: process.execPath, pre: ['-e', 'console.log(' + JSON.stringify(JSON.stringify(authored)) + ')', '--'] }),
    }));
    const stamp = { generation: 1, epoch: 1, incarnation: 1 };
    const nodes = [{ id: 1, props: { testId: 'title' } }];
    const coverage = { complete: false, excluded: [{ root: 'process', reason: 'UIKit accessibility runtime is not loaded' }] };
    mock.module('./scripts/agent.mjs', () => ({ open: async ({ ax }) => {
      assert.equal(ax, 'try');
      return { host: 'ios', carrier: { host: 'ios' }, now: 0, clock: async () => ({}),
        state: async () => ({ mutationRequests: 0 }), logs: async () => ({ lines: [] }),
        op: async (req) => ({ ...stamp, nodes, ...(req.ax ? { ax: { coverage, elements: [] } } : {}) }), close: async () => {} };
    } }));
    const { runTests } = await import('./scripts/agent-test.mjs');
    for (const ax of [undefined, 'try']) {
      const lines = [];
      const result = await runTests({ host: 'ios', file: ${JSON.stringify(file)}, ax, atLine: step => lines.push(step.line) });
      assert.deepEqual(lines, [2, 3]);
      assert.deepEqual(result.results[0].failures, [
        'name: line 3: accessible name of "title" is unavailable (incomplete coverage: process: UIKit accessibility runtime is not loaded)',
      ]);
    }
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

function withPlanBuild(script) {
  const dir = fixture();
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import { createHash } from 'node:crypto';
    import { existsSync, mkdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
    import { dirname, resolve } from 'node:path';
    import * as builds from './host/apple/build.mjs';
    import * as devices from './host/apple/devices.mjs';
    import { buildFirst, nativeBuild, planOverride } from './scripts/agent-build.mjs';
    import { resolveApp } from './scripts/app.mjs';
    import { linkedBakeDir } from './scripts/linked-plan.mjs';
    const dir = process.env.EXACT_APP_DIR, app = resolveApp(dir);
    const check = process.env.EXACT_BUILD_CHECK_OUT = resolve(dir, '.exact/checked');
    process.env.EXACT_BAKE_OUTPUT = resolve(app.target, 'bake');
    process.env.EXACT_UPDATE_TRUST = 'development';
    const source = resolve(dir, 'source.swift'), contract = resolve(dir, 'app.contract');
    const hash = bytes => createHash('sha256').update(bytes).digest('hex');
    const module = JSON.stringify({ appId: app.id, abi: 1, bytecodeVersion: 96 });
    const write = (path, bytes) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, bytes); };
    const unexpected = () => assert.fail('the drive reached the native build or carrier');
    mock.module('./host/apple/devices.mjs', () => ({ ...devices, simulator: unexpected }));
    mock.module('./host/apple/build.mjs', () => ({ ...builds, assertAppleIdentity: unexpected }));
    const setup = host => {
      const paths = builds.appleArtifacts(app, { destination: host === 'ios' ? 'ios-simulator' : 'macos' });
      const linked = linkedBakeDir(process.env, host, paths.target);
      write(source, 'before');
      write(resolve(linked, 'app.plan'), 'original plan');
      write(resolve(linked, 'app.module.json'), module);
      if (host === 'macos') write(builds.appleRunBinary(app), 'executable');
      const time = new Date(Date.now() + 60_000);
      const receipt = { target: paths.target, started: time.toISOString(), build: { trust: 'development',
        compat: { inputs: { platform: host }, embedded: { plan: { sha256: hash('original plan') } } },
        binary: { inputs: [{ path: source, name: 'source.swift', sha256: hash('before') }], missing: [], directories: [] } } };
      const receiptPath = resolve(paths.bundle, host === 'ios' ? 'receipt.json' : 'Contents/Resources/receipt.json');
      write(receiptPath, JSON.stringify(receipt)); utimesSync(receiptPath, time, time);
      utimesSync(contract, new Date(time.getTime() + 10_000), new Date(time.getTime() + 10_000));
      const bake = async (app, into) => {
        write(resolve(into, 'app.plan'), 'new plan');
        write(resolve(into, 'app.module.json'), module);
        write(resolve(into, 'app.hbc'), 'bytecode');
        return { code: 0 };
      };
      return callback => buildFirst(host, app, { wait() {}, say() {}, build: unexpected,
        bake: async (...args) => { const result = await bake(...args); callback?.(); return result; } });
    };
    ${script}
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
}

test('a native edit during a plan bake prevents the startup check', () => withPlanBuild(`
  const drive = setup('ios');
  await assert.rejects(drive(() => write(source, 'changed during the bake')), /ios build is stale: .*source\\.swift/);
  assert.ok(!existsSync(check));
`));

test.each(['ios', 'macos'])('%s refuses an explicit plan that displaces the checked override', host => withPlanBuild(`
  const host = ${JSON.stringify(host)};
  const open = host === 'ios' ? (await import('./scripts/agent-ios.mjs')).openIOS
    : (await import('./scripts/agent-stdio.mjs')).openStdio;
  const plan = resolve(dir, 'fixture.plan');
  write(plan, 'bare plan');
  utimesSync(plan, 1, 1);
  assert.equal(await setup(host)(), 0);
  process.env.EXACT_BUILD_CHECKED = readFileSync(check, 'utf8');
  for (const options of [{ plan }, { env: { EXACT_PLAN: plan } }]) {
    await assert.rejects(open({ host, app: dir, ...options }), error =>
      error.stale === true && error.message.includes('the checked sources require the baked plan override'));
  }
`));

test.each(['app.module.json', 'app.hbc', 'app.plan'])('a checked override snapshots %s into a run-owned directory and requires its bytes intact', name => withPlanBuild(`
  const { overrideDir } = await import('./scripts/agent-build.mjs');
  assert.equal(await setup('ios')(), 0);
  const checked = readFileSync(check, 'utf8'), plan = JSON.parse(checked).plan;
  const liveDir = overrideDir('ios', app), name = ${JSON.stringify(name)};
  assert.notEqual(dirname(plan), liveDir, 'checked plan must live in a run-owned copy');
  const state = () => nativeBuild('ios', app, { checked });
  assert.equal(state().checked, true);
  // Replacing the live override file in place must not reach or invalidate the checked snapshot.
  const originalLive = readFileSync(resolve(liveDir, name));
  writeFileSync(resolve(liveDir, name), 'replaced in place');
  assert.equal(state().checked, true);
  assert.deepEqual(readFileSync(resolve(dirname(plan), name)), originalLive);
  // Mutating the run-owned snapshot invalidates the check via its recorded digest.
  const snapshotFile = resolve(dirname(plan), name);
  writeFileSync(snapshotFile, 'tampered snapshot');
  assert.equal(state().checked, undefined);
  rmSync(snapshotFile);
  if (name === 'app.plan') mkdirSync(snapshotFile);
  const missing = state();
  assert.equal(missing.checked, undefined);
  assert.ok(missing.changed.some(path => path.endsWith('app.contract')));
  // Removing the live override file invalidates unchecked planOverride too.
  rmSync(resolve(liveDir, name));
  if (name === 'app.plan') mkdirSync(resolve(liveDir, name));
  assert.equal(planOverride('ios', app, missing), null);
`));

test('test and agent carry one native startup check to every test file on iOS and macOS', () => {
  const dir = fixture();
  for (const name of ['one', 'two']) writeFileSync(resolve(dir, `${name}.test.contract`), 'test "opens"\n');
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as processes from 'node:child_process';
    import * as shells from './scripts/app-shells.mjs';
    import * as builds from './scripts/web-build.mjs';
    import { writeFileSync } from 'node:fs';
    import { basename } from 'node:path';
    const spawn = processes.spawn;
    let checks = 0, launches = 0, iosFiles = 0;
    mock.module('./scripts/app-shells.mjs', () => ({ ...shells, platformOf: () => null }));
    mock.module('./scripts/web-build.mjs', () => ({ ...builds, privateNativeBuild: () => ({ env: {}, seed() {}, close() {} }) }));
    mock.module('node:child_process', () => ({ ...processes, spawn(command, args, options) {
      if (basename(args[0]) === 'agent-build.mjs') {
        checks++;
        assert.ok(options.env.EXACT_BUILD_CHECK_OUT);
        writeFileSync(options.env.EXACT_BUILD_CHECK_OUT, 'checked-' + checks);
      } else if (basename(args[0]) === 'agent.mjs') {
        launches++;
        assert.equal(options.env.EXACT_BUILD_CHECKED, 'checked-' + checks);
        if (args.includes('ios') && args.includes('--test')) {
          assert.equal(options.env.EXACT_IOS_TEST_CHECKED, iosFiles++ === 0 ? '' : 'sim:warned');
          return spawn(command, ['-e', 'process.send({ checkedSimulatorAccessibility: "sim", status: "warned" })'], options);
        }
      } else assert.fail('unexpected subprocess: ' + args);
      return spawn(command, ['-e', ''], options);
    } }));
    const { run } = await import('./scripts/app-cli.mjs');
    const platforms = new Set([process.platform, 'win32']);
    for (const platform of platforms) for (const host of ['ios', 'macos']) for (const verb of ['test', 'agent']) {
      Object.defineProperty(process, 'platform', { value: platform });
      const before = [checks, launches];
      const windows = platform === 'win32';
      assert.equal(await run({ dir: process.env.EXACT_APP_DIR, name: 'launch-once', exact2: process.cwd(),
        args: [verb, host, ...(verb === 'agent' ? ['tree'] : [])] }), windows ? 2 : 0);
      assert.equal(checks - before[0], windows ? 0 : 1);
      assert.equal(launches - before[1], windows ? 0 : verb === 'test' ? 2 : 1);
    }
    assert.equal(iosFiles, platforms.size === 1 ? 0 : 2);
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.skipIf(process.platform === 'win32')('test ios checks a warm seed once, keeps a checked bake after test failure, and rebuilds when a reusable seed has another backend (#1313)', () => {
  const dir = fixture();
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import { EventEmitter } from 'node:events';
    import * as processes from 'node:child_process';
    import * as shells from './scripts/app-shells.mjs';
    import * as launch from './scripts/agent-launch.mjs';
    import * as sweep from './scripts/sweep.mjs';
    import { createHash } from 'node:crypto';
    import { appleArtifacts } from './host/apple/build.mjs';
    import { resolveApp } from './scripts/app.mjs';
    import { linkedBakeDir } from './scripts/linked-plan.mjs';
    import { mkdirSync, readFileSync, utimesSync, writeFileSync } from 'node:fs';
    import { basename, resolve } from 'node:path';
    const dir = process.env.EXACT_APP_DIR;
    process.env.CARGO_TARGET_DIR = resolve(dir, 'target');
    process.env.EXACT_UPDATE_TRUST = 'development';
    const app = resolveApp(dir);
    const hash = bytes => createHash('sha256').update(bytes).digest('hex');
    const origin = 'http://127.0.0.1:4400', other = 'http://127.0.0.1:4401';
    const source = resolve(dir, 'source.swift'), contract = resolve(dir, 'app.contract');
    const module = JSON.stringify({ appId: app.id, abi: 1, bytecodeVersion: 96 });
    writeFileSync(resolve(dir, 'app.ts'), "export const origin = '" + origin + "';\\n");
    writeFileSync(source, 'original native source');
    let checks = 0, launches = 0, builds = 0, bakes = 0, testCode = 0;
    mock.module('./scripts/app-shells.mjs', () => ({ ...shells, platformOf: () => null }));
    mock.module('./scripts/sweep.mjs', () => ({ ...sweep, startSweep() {} }));
    const receiptChanges = launch.receiptChanges;
    mock.module('./scripts/agent-launch.mjs', () => ({ ...launch,
      receiptChanges(...args) { checks++; return receiptChanges(...args); },
    }));
    const { buildFirst, nativeBuild, planOverride, refuseBuild } = await import('./scripts/agent-build.mjs');
    const build = () => {
      builds++;
      const paths = appleArtifacts(app, { destination: 'ios-simulator' });
      const receipt = resolve(paths.bundle, 'receipt.json'), time = new Date(Date.now() + 60_000 * builds);
      const linked = linkedBakeDir(process.env, 'ios', paths.target);
      mkdirSync(linked, { recursive: true });
      writeFileSync(resolve(linked, 'app.plan'), 'original plan');
      writeFileSync(resolve(linked, 'app.module.json'), module);
      const compat = { id: hash('compat-' + builds).slice(0, 32), inputs: { app: app.id, platform: 'ios' },
        embedded: { typescript: true, plan: { sha256: hash('original plan') } } };
      const machO = Buffer.alloc(32);
      machO.writeUInt32LE(0xfeedfacf, 0);
      mkdirSync(paths.bundle, { recursive: true });
      writeFileSync(resolve(paths.bundle, paths.executable), Buffer.concat([machO, Buffer.from(JSON.stringify(compat), 'utf8')]));
      writeFileSync(receipt, JSON.stringify({ target: paths.target, started: time.toISOString(),
        build: { trust: 'development', backendOrigin: process.env.EXACT_BACKEND_ORIGIN ?? origin, compat,
          binary: { inputs: [{ path: source, name: 'source.swift', sha256: hash(readFileSync(source)) }], missing: [], directories: [] } } }));
      utimesSync(receipt, time, time);
      return { code: 0, output: '' };
    };
    const bake = (app, into) => {
      bakes++;
      mkdirSync(into, { recursive: true });
      writeFileSync(resolve(into, 'app.plan'), 'updated plan');
      writeFileSync(resolve(into, 'app.module.json'), module);
      writeFileSync(resolve(into, 'app.hbc'), 'bytecode');
      return { code: 0, output: '' };
    };
    mock.module('node:child_process', () => ({ ...processes, spawn(command, args, options) {
      const child = new EventEmitter();
      Promise.resolve().then(async () => {
        switch (basename(args[0])) {
          case 'agent-build.mjs': return buildFirst('ios', app, { say() {}, wait() {}, build, bake });
          case 'agent.mjs': {
            launches++;
            const state = nativeBuild('ios', app, { checked: options.env.EXACT_BUILD_CHECKED });
            assert.equal(state.checked, true);
            if (state.plan) assert.equal(planOverride('ios', app, state)?.plan, state.plan);
            else refuseBuild('ios', state, app);
            return testCode;
          }
          default: assert.fail('unexpected subprocess: ' + args);
        }
      }).then(code => child.emit('exit', code), error => { console.error(error); child.emit('exit', 1); });
      return child;
    } }));
    const { run } = await import('./scripts/app-cli.mjs');
    const drive = async (expected = 0, ...args) => {
      const listeners = process.listeners('exit');
      const code = await run({ dir, name: app.name, exact2: process.cwd(), args: ['test', 'ios', ...args] });
      for (const fn of process.listeners('exit').filter(fn => !listeners.includes(fn))) {
        process.off('exit', fn);
        fn(code);
      }
      assert.equal(code, expected);
    };
    await drive();
    assert.equal(builds, 1);
    checks = launches = 0;
    await drive();
    assert.deepEqual({ checks, launches, builds }, { checks: 1, launches: 1, builds: 1 });

    const cache = resolve(app.target, 'native-reuse', hash(app.dir).slice(0, 16), 'ios/development/current/artifact.json');
    const before = readFileSync(cache, 'utf8');
    // A fresh reusable seed baked for another backend is treated as a miss and rebuilt (#1313).
    await drive(0, '--backend', other);
    const forOther = readFileSync(cache, 'utf8');
    assert.notEqual(forOther, before);
    assert.deepEqual({ launches, builds, bakes }, { launches: 2, builds: 2, bakes: 0 });
    // A plan-only-stale reusable seed baked for another backend is likewise treated as a miss and rebuilt.
    writeFileSync(contract, 'component App\\n  text "changed"\\n');
    const later = new Date(Date.now() + 150_000);
    utimesSync(contract, later, later);
    delete process.env.EXACT_BACKEND_ORIGIN;
    await drive(0);
    const forOrigin = readFileSync(cache, 'utf8');
    assert.notEqual(forOrigin, forOther);
    assert.deepEqual({ launches, builds, bakes }, { launches: 3, builds: 3, bakes: 0 });

    // Plan-only stale for the same backend keeps the checked override bake after a test failure.
    writeFileSync(contract, 'component App\\n  text "changed again"\\n');
    const evenLater = new Date(Date.now() + 210_000);
    utimesSync(contract, evenLater, evenLater);
    testCode = 1;
    await drive(1);
    await drive(1);
    assert.deepEqual({ launches, builds, bakes }, { launches: 5, builds: 3, bakes: 1 });
    assert.notEqual(readFileSync(cache, 'utf8'), forOrigin);

    const override = readFileSync(cache, 'utf8');
    utimesSync(contract, 1, 1);
    writeFileSync(source, 'changed native source');
    await drive(1, '--backend', other);
    assert.notEqual(readFileSync(cache, 'utf8'), override);
    testCode = 0;
    await drive(0, '--backend', other);
    assert.deepEqual({ launches, builds, bakes }, { launches: 7, builds: 4, bakes: 1 });
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('two iOS launches check once and look up each device once; reinstalls refresh the container', () => {
  const dir = fixture();
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import { EventEmitter } from 'node:events';
    import { PassThrough } from 'node:stream';
    import * as processes from 'node:child_process';
    import * as net from 'node:net';
    import * as devices from './host/apple/devices.mjs';
    import * as builds from './host/apple/build.mjs';
    import * as launch from './scripts/agent-launch.mjs';
    import * as wire from './scripts/agent-wire.mjs';
    import * as touches from './host/apple/touches.mjs';
    import * as cleanup from './scripts/sweep.mjs';
    import { existsSync, mkdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
    import { dirname, resolve } from 'node:path';
    import { appleExecutableName, resolveApp } from './scripts/app.mjs';
    import * as tools from './scripts/tools.mjs';
    const dir = process.env.EXACT_APP_DIR, app = resolveApp(dir), records = resolve(dir, 'keyboard-records');
    const paths = builds.appleArtifacts(app, { destination: 'ios-simulator' });
    const receipt = resolve(paths.products, 'receipt.json');
    mkdirSync(paths.bundle, { recursive: true }); mkdirSync(dirname(receipt), { recursive: true });
    const time = new Date(Date.now() + 60000);
    writeFileSync(receipt, JSON.stringify({ target: paths.target, started: time.toISOString(), build: { trust: 'development' } }));
    utimesSync(receipt, time, time);
    const realSpawnSync = processes.spawnSync;
    const counts = { check: 0, list: 0, boot: 0, keyboard: {}, container: {} }, settings = { A: '1', B: '0' }, assets = [];
    const states = { A: 'Shutdown', B: 'Booted' };
    let reinstall = false, failRestore = false, generation = 1, now = Date.now();
    let failingBoot, transientBoot = false, failInstall = false, replacement = 'A';
    Date.now = () => now;
    const container = udid => resolve(dir, udid + '-' + generation + '.app');
    for (const udid of ['A', 'B']) mkdirSync(container(udid));
    for (const bundle of [paths.bundle, container('B')]) {
      mkdirSync(resolve(bundle, '_CodeSignature'));
      for (const part of [appleExecutableName(app, true), 'receipt.json', '_CodeSignature/CodeResources']) {
        const file = resolve(bundle, part);
        writeFileSync(file, 'installed'); utimesSync(file, 1, 1);
      }
    }
    const result = stdout => ({ status: 0, stdout: stdout ?? '', stderr: '' });
    const simctl = args => {
      assert.equal(args[0], 'simctl');
      if (args[1] === 'list') {
        counts.list++;
        return result(JSON.stringify({ devices: { 'com.apple.CoreSimulator.SimRuntime.iOS-27-0': ['A', 'B'].map(udid => ({
          udid, name: failingBoot && udid === replacement ? 'replacement' : udid, state: states[udid], deviceTypeIdentifier: 'com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro',
        })) } }));
      }
      if (args[1] === failingBoot && args[2] === replacement) return { status: 1, stderr: 'device became unavailable' };
      if (args[1] === 'boot' && transientBoot) {
        transientBoot = false; return { status: 1, stderr: 'temporary boot failure' };
      }
      if (args[1] === 'boot') { counts.boot++; states[args[2]] = 'Booted'; return result(); }
      if (args[1] === 'bootstatus' || args[1] === 'shutdown') return result();
      if (args[1] === 'get_app_container') {
        if (args[4] === 'data' || args[4] === 'groups') return result();
        assert.equal(args[4], 'app');
        counts.container[args[2]] = (counts.container[args[2]] ?? 0) + 1;
        return result(container(args[2]));
      }
      if (args[1] === 'spawn' && args[3] === 'defaults') {
        const udid = args[2], verb = args[4];
        const count = counts.keyboard[udid] ??= { read: 0, delete: 0, write: 0 };
        count[verb]++;
        if (verb === 'read') return result(settings[udid]);
        if (verb === 'delete') { settings[udid] = null; return result(); }
        if (verb === 'write') { if (failRestore) return { status: 1 }; settings[udid] = '1'; return result(); }
      }
      assert.fail('unexpected simctl: ' + args);
    };
    const file = resolve(dir, 'recovery.test.contract');
    const authored = ['first', 'shutdown', 'third'].map(name => ({ name, steps: [{ op: 'clock', arg: 'data', line: 2 }] }));
    mock.module('./scripts/tools.mjs', () => ({ ...tools, contractTool: () => ({ cmd: 'contract', pre: [] }) }));
    mock.module('./scripts/sweep.mjs', () => ({ ...cleanup, startSweep() {} }));
    mock.module('node:child_process', () => ({ ...processes,
      spawnSync(command, args, options) {
        if (command === 'git') return realSpawnSync(command, args, options);
        if (command === 'contract') {
          assert.deepEqual(args, ['test', file, '--app', dir]);
          return result(JSON.stringify({ tests: authored, properties: [] }));
        }
        assert.equal(command, 'xcrun'); return simctl(args);
      },
      spawn(command, args) {
        assert.equal(command, 'xcrun');
        const child = new EventEmitter(); child.stdout = new PassThrough(); child.kill = () => {};
        const r = simctl(args);
        queueMicrotask(() => { child.stdout.write(r.stdout); child.emit('close', r.status); });
        return child;
      },
    }));
    mock.module('node:net', () => ({ ...net, connect() {
      const socket = new EventEmitter(); socket.end = () => socket.emit('close');
      queueMicrotask(() => socket.emit('connect')); return socket;
    } }));
    const receiptChanges = launch.receiptChanges;
    mock.module('./scripts/agent-launch.mjs', () => ({ ...launch,
      receiptChanges(...args) { counts.check++; return receiptChanges(...args); },
      exclusiveIOS: (udid, id, open) => open(),
    }));
    const { withSoftwareKeyboard, keepInstalledRelease } = devices;
    mock.module('./host/apple/devices.mjs', () => ({ ...devices,
      withSoftwareKeyboard: (dev, open) => withSoftwareKeyboard(dev, open, { records }),
      showSimulator() {}, crashWatch: () => () => [],
      keepInstalledRelease: (udid, id, bundle, executable, options) => udid === 'B'
        ? keepInstalledRelease(udid, id, bundle, executable, { ...options, installRecords: resolve(dir, 'install-records') })
        : { install: reinstall },
    }));
    mock.module('./host/apple/build.mjs', () => ({ ...builds, install() {
      if (failInstall) throw new Error('simctl install failed');
      generation++; mkdirSync(container(process.env.EXACT_SIM)); reinstall = false;
    } }));
    mock.module('./host/apple/touches.mjs', () => ({ ...touches, withAccessibilityRuntime: (udid, enabled, open) => open() }));
    mock.module('./scripts/agent-wire.mjs', () => ({ ...wire,
      simulatorConsole: () => ({ done: states[process.env.EXACT_SIM] !== 'Booted', retry: () => false,
        exited: Promise.resolve(0), process: { kill() {} } }),
      jsonLines: () => ({
        next: async () => ({ ready: true }),
        ask: async (req) => req?.op === 'boxes'
          ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} }
          : req?.op === 'tree' ? { nodes: [] } : { mutationRequests: 0 },
        fail() {},
      }),
    }));
    // The asset root is read at launch, before any fake wire traffic.
    const fsAssets = await import('./host/apple/assets.mjs');
    mock.module('./host/apple/assets.mjs', () => ({ ...fsAssets, simulatorAssetRoot(installed) { assets.push(installed); return installed; } }));
    const { buildFirst, nativeBuild } = await import('./scripts/agent-build.mjs');
    const { openIOS } = await import('./scripts/agent-ios.mjs');
    process.env.EXACT_BUILD_CHECK_OUT = resolve(dir, 'checked');
    assert.equal(await buildFirst('ios', app, { wait() {}, build() { assert.fail('no native build'); } }), 0);
    process.env.EXACT_BUILD_CHECKED = readFileSync(process.env.EXACT_BUILD_CHECK_OUT, 'utf8');
    process.env.EXACT_SIM = 'A';
    for (let i = 0; i < 2; i++) {
      const carrier = await openIOS({ app: dir });
      assert.equal(settings.A, i === 0 ? null : '1');
      assert.equal(existsSync(resolve(records, 'A.json')), i === 0);
      await carrier.close();
      assert.equal(settings.A, '1');
      assert.ok(!existsSync(resolve(records, 'A.json')));
      writeFileSync(resolve(dir, 'app.contract'), 'edited during run');
      utimesSync(resolve(dir, 'app.contract'), new Date(time.getTime() + 10000), new Date(time.getTime() + 10000));
      now += 6000; // Past the old five-second device-list cache, without waiting.
    }
    assert.deepEqual(counts, { check: 1, list: 1, boot: 1, keyboard: { A: { read: 2, delete: 1, write: 1 } }, container: { A: 1 } });
    assert.deepEqual(assets, [container('A'), container('A')]);
    // A second device has its own cache, including a keyboard read that needs no warning.
    process.env.EXACT_SIM = 'B';
    for (let i = 0; i < 2; i++) { const carrier = await openIOS({ app: dir }); await carrier.close(); }
    assert.deepEqual(counts, { check: 1, list: 2, boot: 1, keyboard: { A: { read: 2, delete: 1, write: 1 }, B: { read: 1, delete: 0, write: 0 } }, container: { A: 1, B: 1 } });
    assert.equal(settings.B, '0');
    const lastUsed = resolve(dir, '.exact/simulator');
    assert.equal(readFileSync(lastUsed, 'utf8').trim(), 'B');
    process.env.EXACT_SIM = 'A'; reinstall = true;
    const old = container('A'), carrier = await openIOS({ app: dir }); await carrier.close();
    assert.ok(existsSync(old)); // Invalidation must work even while the old directory remains.
    assert.notEqual(assets.at(-1), old);
    assert.equal(assets.at(-1), container('A'));
    assert.equal(counts.container.A, 2);
    assert.equal(readFileSync(lastUsed, 'utf8').trim(), 'A');
    assert.equal(counts.check, 1);
    rmSync(container('A'), { recursive: true });
    generation++; mkdirSync(container('A'));
    const replaced = await openIOS({ app: dir }); await replaced.close();
    assert.equal(assets.at(-1), container('A'));
    assert.equal(counts.container.A, 3);
    // The shutdown falls within the life of B's device list. A new list must see A shut down.
    const { runTests } = await import('./scripts/agent-test.mjs');
    const recovery = await runTests({ host: 'ios', app: dir, file, atResult(test) {
      if (test.name === 'first') states.A = 'Shutdown';
    } });
    assert.deepEqual(recovery.results.map(test => [test.name, test.failures.length]), [['first', 0], ['shutdown', 1], ['third', 0]], JSON.stringify(recovery.results));
    assert.match(recovery.results[1].failures[0], /simulator launch exited/);
    assert.equal(settings.A, '1');
    const nextLaunch = await openIOS({ app: dir }); await nextLaunch.close();
    assert.equal(counts.list, 4);
    assert.equal(counts.boot, 2);
    assert.equal(counts.container.A, 4);
    assert.deepEqual(counts.keyboard.A, { read: 4, delete: 2, write: 2 });
    assert.equal(counts.check, 1);
    assert.ok(nativeBuild('ios', app).changed.some(path => path.endsWith('app.contract')), 'the next run sees the edit');

    devices.forgetSimulator('A');
    failInstall = reinstall = true;
    const completed = [];
    await assert.rejects(runTests({ host: 'ios', app: dir, file, atResult: test => completed.push(test.name) }), /simctl install failed/);
    assert.deepEqual(completed, []);
    failInstall = reinstall = false;

    authored.push({ ...authored[0], name: 'after boot' });
    const bootRecovery = await runTests({ host: 'ios', app: dir, file, atResult(test) {
      if (test.name === 'first') { states.A = 'Shutdown'; transientBoot = true; }
    } });
    assert.deepEqual(bootRecovery.results.map(test => test.failures.length), [0, 1, 1, 0], JSON.stringify(bootRecovery.results));
    assert.match(bootRecovery.results[2].failures[0], /simctl boot: temporary boot failure/);

    const dev = { udid: 'A', bootedHere: true }, record = resolve(records, 'A.json');
    const open = callback => withSoftwareKeyboard(dev, callback, { records });
    await assert.rejects(open(() => { throw new Error('open failed'); }), /open failed/);
    assert.equal(settings.A, '1'); assert.ok(!existsSync(record));
    const badClose = await open(() => ({ close() { throw new Error('close failed'); } }));
    await assert.rejects(badClose.close(), /close failed/);
    assert.equal(settings.A, '1'); assert.ok(!existsSync(record));
    // The same exit callback still restores an open session.
    const beforeExit = process.listeners('exit');
    const atExit = await open(() => ({ close() {} }));
    process.listeners('exit').filter(fn => !beforeExit.includes(fn)).forEach(fn => fn());
    assert.equal(settings.A, '1'); assert.ok(!existsSync(record));
    await atExit.close();
    // A failed write leaves a record until a later session can put the setting back.
    const failedRestore = await open(() => ({ close() {} }));
    failRestore = true; await failedRestore.close();
    assert.equal(settings.A, null); assert.ok(existsSync(record));
    const stillFailed = await open(() => ({ close() {} })); await stillFailed.close();
    assert.ok(existsSync(record));
    failRestore = false;
    const readCount = counts.keyboard.A.read;
    const recovered = await withSoftwareKeyboard({ udid: 'A' }, () => ({ close() {} }), { records }); await recovered.close();
    assert.equal(counts.keyboard.A.read, readCount + 1);
    assert.equal(settings.A, '1'); assert.ok(!existsSync(record));

    for (const command of ['boot', 'bootstatus']) {
      const options = { cached: true, app: command };
      failingBoot = command; replacement = 'A'; states.A = 'Shutdown'; states.B = 'Booted';
      devices.forgetSimulator('A');
      assert.throws(() => devices.simulator('replacement', options), new RegExp('simctl ' + command + ': device became unavailable'));
      replacement = 'B';
      assert.equal(devices.simulator('replacement', options).udid, 'B');
    }
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('macOS freshness checks the full product receipt when the bundle carries a reduced receipt', async () => {
  const checkOut = process.env.EXACT_BUILD_CHECK_OUT, macBin = process.env.EXACT_MAC_BIN;
  const previous = process.env.EXACT_APP_DIR, target = process.env.CARGO_TARGET_DIR, dir = fixture();
  const write = (path, text) => writeFileSync(resolve(dir, path), text);
  delete process.env.CARGO_TARGET_DIR;
  delete process.env.EXACT_MAC_BIN;
  try {
    process.env.EXACT_APP_DIR = dir;
    const app = resolveApp(dir), source = resolve(dir, 'source.swift');
    write('source.swift', 'before');
    const paths = appleArtifacts(app), executable = resolve(paths.bundle, 'Contents/MacOS', paths.executable);
    mkdirSync(dirname(executable), { recursive: true }); writeFileSync(executable, '');
    const receipt = resolve(paths.products, 'receipt.json'), time = new Date(Date.now() + 60_000);
    mkdirSync(dirname(receipt), { recursive: true });
    writeFileSync(receipt, JSON.stringify({ target: paths.target, started: time.toISOString(), build: { trust: 'development', binary: { sha256: 'dev',
      inputs: [{ name: 'source.swift', path: source, sha256: createHash('sha256').update('before').digest('hex') }], missing: [], directories: [] } } }));
    utimesSync(receipt, time, time);
    const bundled = resolve(paths.bundle, 'Contents/Resources/receipt.json');
    mkdirSync(dirname(bundled), { recursive: true });
    const shipped = JSON.parse(readFileSync(receipt, 'utf8')); shipped.build.binary = { sha256: 'dev' };
    writeFileSync(bundled, JSON.stringify(shipped));
    assert.equal(nativeBuild('macos', app).receipt, receipt);
    assert.deepEqual(nativeBuild('macos', app).changed, []);
    process.env.EXACT_BUILD_CHECK_OUT = resolve(dir, '.exact/checked');
    mkdirSync(dirname(process.env.EXACT_BUILD_CHECK_OUT), { recursive: true });
    assert.equal(await buildFirst('macos', app, { wait() {} }), 0);
    const checked = readFileSync(process.env.EXACT_BUILD_CHECK_OUT, 'utf8');
    write('source.swift', 'after');
    // Newer than the receipt, so only a run's own check (not the file-time walk) can pass it.
    const later = new Date(time.getTime() + 10_000);
    utimesSync(source, later, later);
    assert.ok(nativeBuild('macos', app).changed.includes('source.swift'));
    for (let launch = 0; launch < 2; launch++) assert.deepEqual(nativeBuild('macos', app, { checked }).changed, []);
    const replaced = JSON.parse(readFileSync(bundled, 'utf8')); replaced.build.binary.sha256 = 'other';
    writeFileSync(bundled, JSON.stringify(replaced));
    assert.deepEqual(nativeBuild('macos', app, { checked }).changed, [bundled]);
    write('source.swift', 'before');
  } finally {
    if (checkOut === undefined) delete process.env.EXACT_BUILD_CHECK_OUT; else process.env.EXACT_BUILD_CHECK_OUT = checkOut;
    if (macBin === undefined) delete process.env.EXACT_MAC_BIN; else process.env.EXACT_MAC_BIN = macBin;
    if (previous === undefined) delete process.env.EXACT_APP_DIR; else process.env.EXACT_APP_DIR = previous;
    if (target === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = target;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a development drive rebuilds after a first macOS release build with a stripped receipt', async () => {
  const saved = { app: process.env.EXACT_APP_DIR, target: process.env.CARGO_TARGET_DIR, trust: process.env.EXACT_UPDATE_TRUST, check: process.env.EXACT_BUILD_CHECK_OUT, macBin: process.env.EXACT_MAC_BIN };
  const dir = fixture();
  delete process.env.CARGO_TARGET_DIR;
  delete process.env.EXACT_UPDATE_TRUST;
  delete process.env.EXACT_BUILD_CHECK_OUT;
  delete process.env.EXACT_MAC_BIN;
  try {
    process.env.EXACT_APP_DIR = dir;
    const app = resolveApp(dir), paths = appleArtifacts(app);
    const executable = resolve(paths.bundle, 'Contents/MacOS', paths.executable);
    const bundled = resolve(paths.bundle, 'Contents/Resources/receipt.json');
    mkdirSync(dirname(executable), { recursive: true });
    mkdirSync(dirname(bundled), { recursive: true });
    writeFileSync(executable, 'release binary');
    const time = new Date(Date.now() + 60_000).toISOString();
    const raw = JSON.stringify({
      built: time, started: time, target: paths.target, composition: paths.composition, platform: 'macos',
      sdk: '/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX26.4.sdk',
      build: { trust: 'production', binary: { sha256: 'release', inputs: [], missing: [], directories: [] }, products: [] },
    });
    // First mac --release writes a stripped receipt into the shared bundle, with no development receipt in paths.products.
    writeFileSync(bundled, shippedReceipt(raw, app.dir, { env: {} }));
    const state = nativeBuild('macos', app);
    assert.equal(state.receipt, bundled);
    assert.deepEqual(state.changed, [bundled]);
    assert.throws(() => refuseBuild('macos', state, app), /build is stale/);
    assert.ok(receiptChanges(bundled, app).length > 0);
    let rebuilt = 0;
    const code = await buildFirst('macos', app, { wait() {}, say() {}, build: async () => { rebuilt++; return { code: 0, output: '' }; } });
    assert.equal(code, 0);
    assert.equal(rebuilt, 1);

    // Sample host release build with no development host receipt also marks stale rather than crashing.
    const hostPaths = appleArtifacts(app, { host: true });
    const hostExe = resolve(hostPaths.bundle, 'Contents/MacOS', hostPaths.executable);
    const hostBundled = resolve(hostPaths.bundle, 'Contents/Resources/receipt.json');
    mkdirSync(dirname(hostExe), { recursive: true });
    mkdirSync(dirname(hostBundled), { recursive: true });
    writeFileSync(hostExe, 'release host binary');
    writeFileSync(hostBundled, shippedReceipt(raw, app.dir, { env: {} }));
    assert.ok(nativeBuild('macos', app, { sample: true }).changed.length > 0);
  } finally {
    if (saved.check === undefined) delete process.env.EXACT_BUILD_CHECK_OUT; else process.env.EXACT_BUILD_CHECK_OUT = saved.check;
    if (saved.macBin === undefined) delete process.env.EXACT_MAC_BIN; else process.env.EXACT_MAC_BIN = saved.macBin;
    if (saved.trust === undefined) delete process.env.EXACT_UPDATE_TRUST; else process.env.EXACT_UPDATE_TRUST = saved.trust;
    if (saved.app === undefined) delete process.env.EXACT_APP_DIR; else process.env.EXACT_APP_DIR = saved.app;
    if (saved.target === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = saved.target;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('rotate issues the turn on the new display and confirms the scene after landing', async () => {
  const sample = { orientation: 'portrait', device: 3, inner: true, ready: true };
  const reads = [
    { ...sample, inner: false, orientation: 'landscapeLeft' },
    { ...sample, ready: false }, sample,
    { ...sample, orientation: 'landscapeLeft' }, sample, { ...sample, orientation: 'landscapeLeft' },
  ];
  let count = 0, turns = 0, lands = 0;
  const result = await rotateSimulator({
    duo: true, fold: 180,
    ask({ op }) { assert.equal(op, 'layout'); return Promise.resolve(reads[count++]); },
    issue(turn) {
      assert.equal(count, 3);
      assert.equal(turn.helper, 'portrait');
      turns++;
      throw new Error('setter timed out');
    },
    land(result) { lands++; return Promise.resolve(result); },
  }, 'landscapeLeft');
  assert.deepEqual(result, { orientation: 'landscapeLeft' });
  assert.deepEqual([count, turns, lands], [6, 1, 1]);
});

test('a lost Duo turn is reissued from the reported pose at most twice', async () => {
  const turns = [], messages = [];
  let now = 0;
  const clock = spyOn(performance, 'now').mockImplementation(() => now);
  const log = spyOn(console, 'error').mockImplementation(message => messages.push(message));
  try {
    await assert.rejects(rotateSimulator({
      duo: true, fold: 0,
      async ask() {
        if (turns.length) now += 3100;
        return { orientation: 'portrait', device: 1, ready: true, inner: false, allowed: ['landscape-secondary'] };
      },
      issue(turn) { turns.push(turn.device); },
      land() { assert.fail('the scene never turned'); },
    }, 'landscapeLeft'), /device portrait .*scene stayed portrait on cover display/);
    assert.deepEqual(turns, ['landscapeRight', 'portrait', 'landscapeRight', 'portrait', 'landscapeRight']);
    assert.equal(messages.length, 2);
    assert.match(messages[0], /reissue 1\/2/);
    assert.match(messages[1], /reissue 2\/2/);
  } finally {
    clock.mockRestore();
    log.mockRestore();
  }
});

test('a scene that turns at the deadline gets the same landing as any input', async () => {
  let issued = false, now = 0;
  const clock = spyOn(performance, 'now').mockImplementation(() => now);
  try {
    const result = await rotateSimulator({
      duo: false,
      async ask() {
        return { orientation: issued ? 'landscapeLeft' : 'portrait', device: 1 };
      },
      issue() { issued = true; now = 10000; return 'landscapeRight'; },
      async land(result) { await Bun.sleep(1050); return result; },
    }, 'landscapeLeft');
    assert.deepEqual(result, { orientation: 'landscapeLeft' });
  } finally { clock.mockRestore(); }
});

test('a partial fold can report the new hinge angle on the outgoing cover', async () => {
  const sample = { angle: 127.78, inner: false, ready: true, device: 4, orientation: 'landscapeLeft' };
  const samples = [sample, sample, sample, { ...sample, inner: true, ready: false }, { ...sample, inner: true, orientation: 'portrait' },
    { ...sample, inner: true }, { ...sample, inner: true }];
  let reads = 0;
  await rotateSimulator({
    duo: true, fold: 130, display: () => reads === 1 ? {} : { inner: true, angle: 127.8 },
    async ask() { return samples[reads++]; },
    issue(turn) { assert.equal(reads, 5); assert.equal(turn.device, 'portrait'); },
    async land(result) { return result; },
  }, 'landscapeLeft');
  assert.equal(reads, samples.length);
});

test('a fold lands once UIKit has told the app of it, moved it to the display and divided its window', async () => {
  const flat = { 'horizontal-viewport-segments': 1, 'vertical-viewport-segments': 1 }, book = { ...flat, 'horizontal-viewport-segments': 2 };
  // `samples`: what the host says each time, its own facts and then the app's segments; the first is from before the fold
  const fold = async (degrees, [before, ...samples], { display = () => assert.fail('SpringBoard was asked'), still, within } = {}) => {
    let reads = 0;
    const at = () => samples[Math.min(reads, samples.length) - 1];
    const taken = await foldTaken({ degrees, display, before, still, within, quiet: 50, pause: 1, ask: async ({ simulatorRotation }) => {
      if (simulatorRotation) reads++;
      return simulatorRotation ? at() : { env: at().env, viewport: at().viewport };
    } });
    return [taken, reads];
  };
  const wide = { w: 951, h: 669 }, narrow = { w: 466, h: 678 };
  const open = { angle: 180, inner: true, ready: true, env: flat, viewport: wide }, half = { ...open, angle: 127.78, env: book };
  const closed = { angle: 0, inner: false, ready: true, env: flat, viewport: narrow };
  assert.deepEqual(await fold(130, [open, open, { ...half, env: flat }, half]), [true, 3]); // the division comes after the hinge
  assert.deepEqual(await fold(0, [open, open, { ...open, angle: 0 }, { ...closed, ready: false }, { ...closed, viewport: wide }, closed]), [true, 5]); // and the display, and its size
  assert.deepEqual(await fold(180, [closed, closed, { ...closed, angle: 180 }, open]), [true, 3]);
  // Between two partial angles, only the new one is taken, unless the driver folded to this one; a first fold can find it there
  assert.deepEqual(await fold(90, [half, half, { ...half, angle: 88 }], { still: false }), [true, 2]);
  assert.equal((await fold(90, [half, half], { still: false, within: 100 }))[0], false);
  assert.deepEqual(await fold(130, [half, half], { still: true }), [true, 1]);
  assert.equal((await fold(130, [half, half], { display: () => ({}) }))[0], true);
  assert.equal((await fold(0, [open, { ...closed, angle: null }], { within: 100 }))[0], false);
  // From the cover, or nearly closed, SpringBoard says which display has the app
  assert.deepEqual(await fold(130, [closed, { ...closed, angle: 127.78 }, half], { display: () => ({ inner: true, fresh: true }) }), [true, 2]);
  assert.deepEqual(await fold(20, [open, { ...half, angle: 18 }, { ...closed, angle: 18 }], { display: () => ({ inner: false, fresh: true }) }), [true, 2]);
  // A first fold to another partial angle waits for SpringBoard's
  assert.equal((await fold(90, [half, half], { display: () => ({ angle: 88 }), within: 100 }))[0], false);
  // Its word from before this fold is not of it: the display the app is on is taken once it has been quiet
  const [taken, reads] = await fold(130, [closed, { ...closed, angle: 127.78 }, half], { display: () => ({ inner: false, fresh: false }) });
  assert.ok(taken && reads > 2);
  assert.equal((await fold(20, [closed, { ...closed, angle: 18 }], { display: () => ({ inner: false, fresh: false }) }))[0], true);
  assert.equal((await fold(130, [open, open], { within: 100 }))[0], false);
});

test('losing the verification read cannot undo a turn the scene reported', async () => {
  const replies = [{ orientation: 'portrait' }, { orientation: 'landscapeRight' }, { error: 'connection closed' }];
  const result = await rotateSimulator({
    duo: false, async ask() { return replies.shift(); }, issue() {},
    async land(result) { return { ...result, epoch: 3 }; },
  }, 'landscapeRight');
  assert.deepEqual(result, { orientation: 'landscapeRight', epoch: 3 });
});

test('app-cli snapshots an explicit --plan fixture into a run-owned directory for checked Apple runs', () => {
  const dir = fixture();
  for (const name of ['one', 'two']) writeFileSync(resolve(dir, `${name}.test.contract`), 'test "opens"\n');
  const fixturePlan = resolve(dir, 'fixture.plan');
  writeFileSync(fixturePlan, 'original fixture bytes');
  writeFileSync(resolve(dir, 'app.module.json'), '{"original":true}');
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import * as processes from 'node:child_process';
    import * as shells from './scripts/app-shells.mjs';
    import * as builds from './scripts/web-build.mjs';
    import { readFileSync, writeFileSync } from 'node:fs';
    import { basename, dirname, resolve } from 'node:path';
    const spawn = processes.spawn, seenPlans = [];
    mock.module('./scripts/app-shells.mjs', () => ({ ...shells, platformOf: () => null }));
    mock.module('./scripts/web-build.mjs', () => ({ ...builds, privateNativeBuild: () => ({ env: {}, seed() {}, close() {} }) }));
    mock.module('node:child_process', () => ({ ...processes, spawn(command, args, options) {
      if (basename(args[0]) === 'agent-build.mjs') {
        writeFileSync(options.env.EXACT_BUILD_CHECK_OUT, '{"checked":true}');
      } else if (basename(args[0]) === 'agent.mjs') {
        const plan = args[args.indexOf('--plan') + 1];
        seenPlans.push({ plan, bytes: readFileSync(plan, 'utf8'), mod: readFileSync(resolve(dirname(plan), 'app.module.json'), 'utf8') });
        // Recompile the original fixture in place between test launches.
        writeFileSync(${JSON.stringify(fixturePlan)}, 'recompiled between launches');
        writeFileSync(resolve(process.env.EXACT_APP_DIR, 'app.module.json'), '{"original":false}');
      }
      return spawn(command, ['-e', ''], options);
    } }));
    const { run } = await import('./scripts/app-cli.mjs');
    const listeners = process.listeners('exit');
    assert.equal(await run({ dir: process.env.EXACT_APP_DIR, name: 'launch-once', exact2: process.cwd(), args: ['test', 'macos', '--plan', ${JSON.stringify(fixturePlan)}] }), 0);
    for (const fn of process.listeners('exit').filter(fn => !listeners.includes(fn))) { process.off('exit', fn); fn(0); }
    assert.equal(seenPlans.length, 2);
    for (const seen of seenPlans) {
      assert.notEqual(seen.plan, ${JSON.stringify(fixturePlan)});
      assert.equal(seen.bytes, 'original fixture bytes');
      assert.equal(seen.mod, '{"original":true}');
    }
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('checked reloads keep startup app info, backend origin and app.id without re-resolving file: deps', () => {
  const dir = fixture();
  try { run(`
    import assert from 'node:assert/strict';
    import { createHash } from 'node:crypto';
    import { mkdirSync, readFileSync, renameSync, utimesSync, writeFileSync } from 'node:fs';
    import { dirname, resolve } from 'node:path';
    import { appleArtifacts, appleRunBinary } from './host/apple/build.mjs';
    import { buildFirst, checkedApp, nativeBuild } from './scripts/agent-build.mjs';
    import { resolveApp } from './scripts/app.mjs';
    const dir = process.env.EXACT_APP_DIR;
    const pkgSrc = resolve(dir, 'packages/p'), pkgInstalled = resolve(dir, 'node_modules/@x/p');
    mkdirSync(pkgSrc, { recursive: true }); mkdirSync(pkgInstalled, { recursive: true });
    writeFileSync(resolve(pkgSrc, 'package.json'), '{"name":"@x/p","version":"1.0.0"}');
    writeFileSync(resolve(pkgInstalled, 'package.json'), '{"name":"@x/p","version":"1.0.0"}');
    writeFileSync(resolve(dir, 'package.json'), JSON.stringify({ name: 'app', private: true, dependencies: { '@x/p': 'file:./packages/p' } }));
    writeFileSync(resolve(dir, 'app.ts'), "export const origin = 'http://127.0.0.1:4400';\\n");
    const app = resolveApp(dir);
    const paths = appleArtifacts(app), bin = appleRunBinary(app);
    mkdirSync(dirname(bin), { recursive: true });
    const compat = { id: 'a'.repeat(32), inputs: { app: app.id, platform: 'macos' }, embedded: { typescript: true } };
    const machO = Buffer.alloc(32); machO.writeUInt32LE(0xfeedfacf, 0);
    writeFileSync(bin, Buffer.concat([machO, Buffer.from(JSON.stringify(compat), 'utf8')]));
    const time = new Date(Date.now() + 60_000);
    const receipt = resolve(paths.products, 'receipt.json'), bundled = resolve(paths.bundle, 'Contents/Resources/receipt.json');
    const body = JSON.stringify({ target: paths.target, started: time.toISOString(), build: { trust: 'development', backendOrigin: 'http://127.0.0.1:4400', compat, binary: { sha256: 'dev', inputs: [], missing: [], directories: [] } } });
    for (const file of [receipt, bundled]) { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, body); utimesSync(file, time, time); }
    process.env.EXACT_BUILD_CHECK_OUT = resolve(dir, '.exact/checked');
    mkdirSync(dirname(process.env.EXACT_BUILD_CHECK_OUT), { recursive: true });
    assert.equal(await buildFirst('macos', app, { wait() {} }), 0);
    const checked = readFileSync(process.env.EXACT_BUILD_CHECK_OUT, 'utf8');
    // Rename file: dependency source, change app.id, and edit .exact/backend-origin mid-run.
    renameSync(pkgSrc, resolve(dir, 'packages/p-moved'));
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'launch-once', app: { id: 'com.exact.renamed', name: 'Launch Once' } }));
    writeFileSync(resolve(dir, '.exact/backend-origin'), 'http://127.0.0.1:9999\\n');
    const reused = checkedApp('macos', dir, checked, process.env);
    assert.ok(reused);
    assert.equal(reused.id, 'com.exact.launch-once');
    const state = nativeBuild('macos', reused, { checked });
    assert.equal(state.checked, true);
    assert.deepEqual(state.changed, []);
    assert.equal(state.backendOrigin, 'http://127.0.0.1:4400');
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('default -> explicit B -> default follows .exact/simulator, bootstatus retries on recovery, failed keyboard probe is uncached, and unexpected disconnect evicts cache', () => {
  const dir = fixture();
  try { run(`
    import assert from 'node:assert/strict';
    import { mock } from 'bun:test';
    import { EventEmitter } from 'node:events';
    import { PassThrough } from 'node:stream';
    import * as processes from 'node:child_process';
    import * as net from 'node:net';
    import * as devices from './host/apple/devices.mjs';
    import * as builds from './host/apple/build.mjs';
    import * as launch from './scripts/agent-launch.mjs';
    import * as wire from './scripts/agent-wire.mjs';
    import * as touches from './host/apple/touches.mjs';
    import * as cleanup from './scripts/sweep.mjs';
    import * as tools from './scripts/tools.mjs';
    import { mkdirSync, readFileSync, utimesSync, writeFileSync } from 'node:fs';
    import { dirname, resolve } from 'node:path';
    import { appleExecutableName, resolveApp } from './scripts/app.mjs';
    const dir = process.env.EXACT_APP_DIR, app = resolveApp(dir), records = resolve(dir, 'kb');
    const paths = builds.appleArtifacts(app, { destination: 'ios-simulator' });
    const receipt = resolve(paths.products, 'receipt.json'), time = new Date(Date.now() + 60000);
    mkdirSync(paths.bundle, { recursive: true }); mkdirSync(dirname(receipt), { recursive: true });
    writeFileSync(receipt, JSON.stringify({ target: paths.target, started: time.toISOString(), build: { trust: 'development' } }));
    utimesSync(receipt, time, time);
    const states = { A: 'Booted', B: 'Booted' };
    let bootstatusFailOnce = false, kbReads = 0, kbFailFirst = true, activeSocket = null, testIndex = 0;
    const container = udid => resolve(dir, udid + '.app');
    for (const udid of ['A', 'B']) {
      mkdirSync(resolve(container(udid), '_CodeSignature'), { recursive: true });
      for (const part of [appleExecutableName(app, true), 'receipt.json', '_CodeSignature/CodeResources']) {
        const f = resolve(container(udid), part); writeFileSync(f, 'installed'); utimesSync(f, 1, 1);
      }
    }
    mkdirSync(resolve(paths.bundle, '_CodeSignature'), { recursive: true });
    for (const part of [appleExecutableName(app, true), 'receipt.json', '_CodeSignature/CodeResources']) {
      const f = resolve(paths.bundle, part); writeFileSync(f, 'installed'); utimesSync(f, 1, 1);
    }
    const simctl = args => {
      if (args[1] === 'list') return { status: 0, stdout: JSON.stringify({ devices: { 'com.apple.CoreSimulator.SimRuntime.iOS-27-0': ['A', 'B'].map(udid => ({
        udid, name: udid, state: states[udid], deviceTypeIdentifier: 'com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro',
      })) } }), stderr: '' };
      if (args[1] === 'get_app_container') return { status: 0, stdout: container(args[2]), stderr: '' };
      if (args[1] === 'boot') { states[args[2]] = 'Booted'; return { status: 0, stdout: '', stderr: '' }; }
      if (args[1] === 'bootstatus') {
        if (bootstatusFailOnce) { bootstatusFailOnce = false; return { status: 1, stdout: '', stderr: 'transient bootstatus failure' }; }
        return { status: 0, stdout: '', stderr: '' };
      }
      if (args[1] === 'shutdown') { states[args[2]] = 'Shutdown'; return { status: 0, stdout: '', stderr: '' }; }
      if (args[1] === 'spawn' && args[3] === 'defaults' && args[4] === 'read') {
        kbReads++;
        if (kbFailFirst) { kbFailFirst = false; return { status: 1, stdout: '', stderr: 'simctl busy' }; }
        return { status: 0, stdout: '0', stderr: '' };
      }
      return { status: 0, stdout: '', stderr: '' };
    };
    const file = resolve(dir, 'edge.test.contract');
    const authored = ['active-drop', 'bootstatus-recover', 'passes'].map(name => ({ name, steps: [{ op: 'clock', arg: 'data', line: 2 }] }));
    const realSpawnSync = processes.spawnSync;
    mock.module('./scripts/tools.mjs', () => ({ ...tools, contractTool: () => ({ cmd: 'contract', pre: [] }) }));
    mock.module('./scripts/sweep.mjs', () => ({ ...cleanup, startSweep() {} }));
    mock.module('node:child_process', () => ({ ...processes,
      spawnSync(cmd, args, opts) {
        if (cmd === 'git') return realSpawnSync(cmd, args, opts);
        if (cmd === 'contract') return { status: 0, stdout: JSON.stringify({ tests: authored, properties: [] }), stderr: '' };
        return simctl(args);
      },
      spawn(cmd, args) {
        const child = new EventEmitter(); child.stdout = new PassThrough(); child.stderr = new PassThrough(); child.kill = () => {};
        const r = simctl(args);
        queueMicrotask(() => { if (r.stdout) child.stdout.write(r.stdout); if (r.stderr) child.stderr.write(r.stderr); child.emit('close', r.status); });
        return child;
      },
    }));
    mock.module('node:net', () => ({ ...net, connect() {
      const socket = new EventEmitter(); socket.end = () => socket.emit('close');
      activeSocket = socket;
      queueMicrotask(() => socket.emit('connect'));
      return socket;
    } }));
    mock.module('./scripts/agent-launch.mjs', () => ({ ...launch, exclusiveIOS: (u, i, open) => open() }));
    const { withSoftwareKeyboard } = devices;
    mock.module('./host/apple/devices.mjs', () => ({ ...devices,
      withSoftwareKeyboard: (dev, open) => withSoftwareKeyboard(dev, open, { records }),
      showSimulator() {}, crashWatch: () => () => [], keepInstalledRelease: () => ({ install: false }),
    }));
    mock.module('./host/apple/touches.mjs', () => ({ ...touches, withAccessibilityRuntime: (u, e, open) => open() }));
    mock.module('./scripts/agent-wire.mjs', () => ({ ...wire,
      simulatorConsole: () => ({ done: states[process.env.EXACT_SIM || 'B'] !== 'Booted', retry: () => false, exited: Promise.resolve(0), process: { kill() {} } }),
      jsonLines: () => {
        let rejectPending = null;
        return {
          next: async () => ({ ready: true }),
          ask: (req) => new Promise((ok, fail) => {
            if (req?.op === 'clock' && testIndex === 0) {
              testIndex++;
              rejectPending = fail;
              // Simulate simulator shutdown mid-test while the carrier is active.
              states.B = 'Shutdown';
              bootstatusFailOnce = true;
              queueMicrotask(() => activeSocket.emit('close'));
              return;
            }
            ok(req?.op === 'boxes' ? { scale: 2, boxes: {}, origins: {}, sizes: {}, spaces: {}, spaceOwners: {}, spacers: {}, anchors: {}, stickies: {}, stickyRules: {}, timelines: {} } : req?.op === 'tree' ? { nodes: [] } : { mutationRequests: 0 });
          }),
          fail(msg) { rejectPending?.(new Error(msg)); },
        };
      },
    }));
    const fsAssets = await import('./host/apple/assets.mjs');
    mock.module('./host/apple/assets.mjs', () => ({ ...fsAssets, simulatorAssetRoot: installed => installed }));
    // 1. default -> explicit B -> default must follow updated .exact/simulator to B.
    mkdirSync(resolve(dir, '.exact'), { recursive: true });
    writeFileSync(resolve(dir, '.exact/simulator'), 'A\\n');
    const opts = { app: app.id, dir, cached: true };
    assert.equal(devices.chooseSimulator(undefined, opts).udid, 'A');
    assert.equal(devices.chooseSimulator('B', opts).udid, 'B');
    assert.equal(readFileSync(resolve(dir, '.exact/simulator'), 'utf8').trim(), 'B');
    assert.equal(devices.chooseSimulator(undefined, opts).udid, 'B');
    // 2. Failed keyboard probe must not stay cached; next launch retries and succeeds.
    const c1 = await withSoftwareKeyboard({ udid: 'B' }, () => ({ close() {} }), { records }); await c1.close();
    assert.equal(kbReads, 1);
    const c2 = await withSoftwareKeyboard({ udid: 'B' }, () => ({ close() {} }), { records }); await c2.close();
    assert.equal(kbReads, 2);
    const c3 = await withSoftwareKeyboard({ udid: 'B' }, () => ({ close() {} }), { records }); await c3.close();
    assert.equal(kbReads, 2, 'successful probe is cached');
    // 3. Unexpected carrier disconnect evicts B with retryBoot; transient bootstatus -b failure fails one test and third test recovers.
    process.env.EXACT_SIM = 'B';
    const { runTests } = await import('./scripts/agent-test.mjs');
    const res = await runTests({ host: 'ios', app: dir, file });
    assert.deepEqual(res.results.map(t => [t.name, t.failures.length]), [['active-drop', 1], ['bootstatus-recover', 1], ['passes', 0]], JSON.stringify(res.results));
    assert.match(res.results[1].failures[0], /simctl bootstatus: transient bootstatus failure/);
  `, dir); } finally { rmSync(dir, { recursive: true, force: true }); }
});
