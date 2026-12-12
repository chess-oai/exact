// Stale `simctl launch --console` FIFO cleanup and retry regression tests (expo/exact#3886).
import { describe, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { PassThrough } from 'node:stream';
import { pruneStaleConsoleFifos, removeConsoleFifos, simulatorTmpDir } from './devices.mjs';
import { simulatorConsole } from '../../scripts/agent-wire.mjs';

function mkfifo(path) {
  const r = spawnSync('mkfifo', [path], { encoding: 'utf8' });
  if (r.status !== 0) throw new Error(`mkfifo ${path}: ${r.stderr || r.error?.message}`);
}

function makeFakeDevice() {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-sim-fifo-test-'));
  const udid = '11111111-2222-3333-4444-555555555555';
  const dataPath = resolve(root, udid, 'data');
  const tmp = resolve(dataPath, 'tmp');
  mkdirSync(tmp, { recursive: true });
  return { root, udid, dataPath, tmp };
}

describe('simctl launch_console FIFO cleanup (#3886)', () => {
  test('simulatorTmpDir resolves dataPath, devicesDir fallback, and rejects path traversal UDIDs', () => {
    expect(simulatorTmpDir('ABC', { dataPath: '/custom/set/ABC/data' })).toBe('/custom/set/ABC/data/tmp');
    expect(simulatorTmpDir('ABC', { devicesDir: '/sets/default' })).toBe('/sets/default/ABC/data/tmp');
    expect(simulatorTmpDir('../escape', { devicesDir: '/sets/default' })).toBeNull();
    expect(simulatorTmpDir('a/b', { devicesDir: '/sets/default' })).toBeNull();
    expect(simulatorTmpDir('', { devicesDir: '/sets/default' })).toBeNull();
  });

  test('pruneStaleConsoleFifos removes only dead-PID FIFOs and preserves live FIFOs, regular files, symlinks, and unrelated FIFOs', () => {
    const dev = makeFakeDevice();
    try {
      const dead1 = resolve(dev.tmp, 'launch_console-12056-1');
      const dead2 = resolve(dev.tmp, 'launch_console-12056-2');
      const live1 = resolve(dev.tmp, `launch_console-${process.pid}-1`);
      const live2 = resolve(dev.tmp, `launch_console-${process.pid}-2`);
      const otherFifo = resolve(dev.tmp, 'unrelated-pipe');
      const regularFile = resolve(dev.tmp, 'launch_console-12057-1');
      const dirEntry = resolve(dev.tmp, 'launch_console-12058-1');
      const symlinkTarget = resolve(dev.tmp, 'real-target-fifo');
      const symlinkEntry = resolve(dev.tmp, 'launch_console-12059-1');

      mkfifo(dead1);
      mkfifo(dead2);
      mkfifo(live1);
      mkfifo(live2);
      mkfifo(otherFifo);
      writeFileSync(regularFile, 'not a fifo');
      mkdirSync(dirEntry);
      mkfifo(symlinkTarget);
      symlinkSync(symlinkTarget, symlinkEntry);

      const alive = pid => pid === process.pid;
      const removed = pruneStaleConsoleFifos(dev.udid, { devicesDir: dev.root, alive });
      expect(removed).toBe(2);

      // Dead-PID console FIFOs are removed.
      expect(existsSync(dead1)).toBe(false);
      expect(existsSync(dead2)).toBe(false);
      // Live-PID console FIFOs, unrelated FIFOs, regular files, directories, and symlinks stay untouched.
      expect(existsSync(live1)).toBe(true);
      expect(existsSync(live2)).toBe(true);
      expect(existsSync(otherFifo)).toBe(true);
      expect(existsSync(regularFile)).toBe(true);
      expect(existsSync(dirEntry)).toBe(true);
      expect(existsSync(symlinkEntry)).toBe(true);
      expect(existsSync(symlinkTarget)).toBe(true);

      // Missing device tmp directory is a safe no-op.
      expect(pruneStaleConsoleFifos('MISSING-UDID', { devicesDir: dev.root, alive })).toBe(0);
    } finally {
      rmSync(dev.root, { recursive: true, force: true });
    }
  });

  test('pruneStaleConsoleFifos uses real process liveness check by default (keeps current PID, removes exited child PID)', () => {
    const dev = makeFakeDevice();
    try {
      const deadChild = spawnSync('/usr/bin/true');
      const deadPid = deadChild.pid;
      expect(deadPid).toBeGreaterThan(0);

      const dead1 = resolve(dev.tmp, `launch_console-${deadPid}-1`);
      const dead2 = resolve(dev.tmp, `launch_console-${deadPid}-2`);
      const live1 = resolve(dev.tmp, `launch_console-${process.pid}-1`);
      mkfifo(dead1);
      mkfifo(dead2);
      mkfifo(live1);

      expect(pruneStaleConsoleFifos(dev.udid, { dataPath: dev.dataPath })).toBe(2);
      expect(existsSync(dead1)).toBe(false);
      expect(existsSync(dead2)).toBe(false);
      expect(existsSync(live1)).toBe(true);
    } finally {
      rmSync(dev.root, { recursive: true, force: true });
    }
  });

  test('removeConsoleFifos removes only the exited launch PID FIFOs and skips live PIDs', () => {
    const dev = makeFakeDevice();
    try {
      const own1 = resolve(dev.tmp, 'launch_console-44001-1');
      const own2 = resolve(dev.tmp, 'launch_console-44001-2');
      const other1 = resolve(dev.tmp, 'launch_console-44002-1');
      const live1 = resolve(dev.tmp, 'launch_console-44003-1');
      mkfifo(own1);
      mkfifo(own2);
      mkfifo(other1);
      mkfifo(live1);

      const alive = pid => pid === 44003;
      expect(removeConsoleFifos(dev.udid, 44003, { dataPath: dev.dataPath, alive })).toBe(0);
      expect(existsSync(live1)).toBe(true);

      expect(removeConsoleFifos(dev.udid, 44001, { dataPath: dev.dataPath, alive })).toBe(2);
      expect(existsSync(own1)).toBe(false);
      expect(existsSync(own2)).toBe(false);
      expect(existsSync(other1)).toBe(true);
    } finally {
      rmSync(dev.root, { recursive: true, force: true });
    }
  });

  test('simulatorConsole cleans up launch FIFOs on close, retries Xcode Error 17 EEXIST after pruning, and clears transient error lines', async () => {
    const dev = makeFakeDevice();
    try {
      const stale1 = resolve(dev.tmp, 'launch_console-12056-1');
      const stale2 = resolve(dev.tmp, 'launch_console-12056-2');
      const next1 = resolve(dev.tmp, 'launch_console-12057-1');
      const next2 = resolve(dev.tmp, 'launch_console-12057-2');
      mkfifo(stale1);
      mkfifo(stale2);

      const hostLines = ['app: earlier'];
      const closedPids = [];
      const retriedPaths = [];
      let attempt = 0;

      const launch = simulatorConsole(
        () => {
          attempt++;
          const child = new EventEmitter();
          child.pid = attempt === 1 ? 12056 : 12057;
          child.stdout = new PassThrough();
          child.stderr = new PassThrough();
          if (attempt === 2) {
            mkfifo(next1);
            mkfifo(next2);
          }
          return child;
        },
        hostLines,
        undefined,
        {
          onClose: childPid => {
            closedPids.push(childPid);
            removeConsoleFifos(dev.udid, childPid, { dataPath: dev.dataPath, alive: () => false });
          },
          onRetry: fifoPath => {
            retriedPaths.push(fifoPath);
            pruneStaleConsoleFifos(dev.udid, { dataPath: dev.dataPath, alive: () => false });
          },
        },
      );

      // Simulate exact Xcode 27.2 EEXIST error from expo/exact#3886.
      launch.process.stderr.write(
        `Unable to establish FIFO at ${stale1}: Error 17\n` +
        'An error was encountered processing the command (domain=NSPOSIXErrorDomain, code=17):\n' +
        'The operation couldn\'t be completed. File exists\n',
      );
      launch.process.emit('close', 1, null);
      await launch.exited;

      expect(closedPids).toEqual([12056]);
      expect(existsSync(stale1)).toBe(false);
      expect(existsSync(stale2)).toBe(false);

      // Retry extracts the FIFO path, clears transient error lines, and spawns attempt 2.
      expect(launch.retry()).toBe(true);
      expect(retriedPaths).toEqual([stale1]);
      expect(hostLines).toEqual(['app: earlier']);
      expect(existsSync(next1)).toBe(true);
      expect(existsSync(next2)).toBe(true);

      // Attempt 2 succeeds and exits; its own FIFOs are removed immediately on close.
      launch.process.stdout.write('com.exact.caltrain: 55123\nready\n');
      launch.process.emit('close', 0, null);
      await launch.exited;

      expect(launch.pid).toBe(55123);
      expect(closedPids).toEqual([12056, 12057]);
      expect(existsSync(next1)).toBe(false);
      expect(existsSync(next2)).toBe(false);
      expect(hostLines).toEqual(['app: earlier', 'app: ready']);
    } finally {
      rmSync(dev.root, { recursive: true, force: true });
    }
  });

  test('openIOS prunes stale FIFOs before launch, cleans up on SIGKILL close, and recovers from custom-dir EEXIST retry', () => {
    const repoRoot = resolve(import.meta.dir, '../..');
    const script = `
      import assert from 'node:assert/strict';
      import * as cp from 'node:child_process';
      import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
      import { createServer } from 'node:net';
      import { tmpdir } from 'node:os';
      import { resolve } from 'node:path';
      import { mock } from 'bun:test';

      const realSpawn = cp.spawn;
      const realSpawnSync = cp.spawnSync;
      const mkfifo = path => {
        const r = realSpawnSync('mkfifo', [path], { encoding: 'utf8' });
        if (r.status !== 0) throw new Error('mkfifo failed: ' + (r.stderr || r.error?.message));
      };
      const deadPid = () => {
        const r = realSpawnSync('/usr/bin/true');
        assert.ok(r.pid > 0);
        return r.pid;
      };

      const root = mkdtempSync(resolve(tmpdir(), 'exact-openios-fifo-'));
      const udid = 'AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE';
      const dataPath = resolve(root, udid, 'data');
      const dataTmp = resolve(dataPath, 'tmp');
      const customTmp = resolve(root, 'custom-set', udid, 'data', 'tmp');
      const container = resolve(root, 'app-container');
      mkdirSync(dataTmp, { recursive: true });
      mkdirSync(customTmp, { recursive: true });
      mkdirSync(container, { recursive: true });

      let activeDev = { udid, name: 'Test iPhone', state: 'Booted', runtime: 'com.apple.CoreSimulator.SimRuntime.iOS-26-5', type: 'iPhone-17-Pro', dataPath };
      let scenario = 'normal';
      let spawnCount = 0;
      const spawnedPids = [];
      const servers = [];

      const startAgentServer = sockPath => new Promise(res => {
        const srv = createServer(conn => {
          conn.write(JSON.stringify({ ready: true, boot: 1 }) + '\\n');
          conn.on('end', () => conn.end());
        });
        srv.listen(sockPath, () => { servers.push(srv); res(srv); });
      });

      const realDevices = await import('./host/apple/devices.mjs');
      const realLaunch = await import('./scripts/agent-launch.mjs');
      const realBuild = await import('./scripts/agent-build.mjs');
      const realAppleBuild = await import('./host/apple/build.mjs');
      const realTouches = await import('./host/apple/touches.mjs');
      const realAssets = await import('./host/apple/assets.mjs');
      const realApp = await import('./scripts/app.mjs');

      mock.module('node:child_process', () => ({
        ...cp,
        spawn(cmd, args, opts) {
          assert.equal(cmd, 'xcrun');
          assert.equal(args[0], 'simctl');
          assert.equal(args[1], 'launch');
          assert.equal(args[2], '--console');
          spawnCount++;

          if (scenario === 'normal') {
            // Pre-launch prune must have already removed dead FIFOs before spawn ran.
            assert.equal(existsSync(scenarioDead1), false);
            assert.equal(existsSync(scenarioDead2), false);
            assert.equal(existsSync(scenarioLive), true);
            const child = realSpawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: ['ignore', 'pipe', 'pipe'] });
            spawnedPids.push(child.pid);
            mkfifo(resolve(dataTmp, 'launch_console-' + child.pid + '-1'));
            mkfifo(resolve(dataTmp, 'launch_console-' + child.pid + '-2'));
            startAgentServer(opts.env.SIMCTL_CHILD_EXACT_AGENT_SOCKET);
            return child;
          }

          if (scenario === 'eexist' && spawnCount === 1) {
            const msg = [
              'Unable to establish FIFO at ' + customDead1 + ': Error 17',
              'An error was encountered processing the command (domain=NSPOSIXErrorDomain, code=17):',
              "The operation couldn't be completed. File exists",
            ].join('\\n') + '\\n';
            return realSpawn(process.execPath, ['-e', 'process.stderr.write(process.argv[1]); process.exit(1);', msg], { stdio: ['ignore', 'pipe', 'pipe'] });
          }

          // Retry attempt 2: onRetry must have pruned customTmp before spawning.
          assert.equal(existsSync(customDead1), false);
          assert.equal(existsSync(customDead2), false);
          assert.equal(existsSync(customLive), true);
          const child = realSpawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: ['ignore', 'pipe', 'pipe'] });
          spawnedPids.push(child.pid);
          mkfifo(resolve(customTmp, 'launch_console-' + child.pid + '-1'));
          mkfifo(resolve(customTmp, 'launch_console-' + child.pid + '-2'));
          startAgentServer(opts.env.SIMCTL_CHILD_EXACT_AGENT_SOCKET);
          return child;
        },
      }));

      mock.module('./scripts/app.mjs', () => ({
        ...realApp,
        resolveApp: () => ({ id: 'com.exact.fifotest', dir: root, crate: () => 'fifotest' }),
        scopeAppTarget: a => a,
        appleExecutableName: () => 'FifoTest',
      }));
      mock.module('./scripts/agent-build.mjs', () => ({
        ...realBuild,
        nativeBuild: () => ({ built: resolve(root, 'FifoTest.app'), missing: false }),
        planOverride: () => null,
        refuseBuild() {},
      }));
      mock.module('./scripts/agent-launch.mjs', () => ({
        ...realLaunch,
        exclusiveIOS: (_udid, _id, fn) => fn(),
        refuseBackendOrigin() {},
      }));
      mock.module('./host/apple/build.mjs', () => ({ ...realAppleBuild, install() {} }));
      mock.module('./host/apple/touches.mjs', () => ({ ...realTouches, withAccessibilityRuntime: (_udid, _on, fn) => fn() }));
      mock.module('./host/apple/assets.mjs', () => ({ ...realAssets, simulatorAssetRoot: () => container }));
      mock.module('./host/apple/devices.mjs', () => ({
        ...realDevices,
        simulator: () => activeDev,
        simulators: () => [activeDev],
        withSoftwareKeyboard: (_dev, fn) => fn(),
        showSimulator() {},
        keepInstalledRelease: () => ({ install: false, container }),
        crashWatch: () => () => [],
      }));

      const { openIOS } = await import('./scripts/agent-ios.mjs');

      const d1 = deadPid();
      const scenarioDead1 = resolve(dataTmp, 'launch_console-' + d1 + '-1');
      const scenarioDead2 = resolve(dataTmp, 'launch_console-' + d1 + '-2');
      const scenarioLive = resolve(dataTmp, 'launch_console-' + process.pid + '-1');
      mkfifo(scenarioDead1);
      mkfifo(scenarioDead2);
      mkfifo(scenarioLive);

      const d2 = deadPid();
      const customDead1 = resolve(customTmp, 'launch_console-' + d2 + '-1');
      const customDead2 = resolve(customTmp, 'launch_console-' + d2 + '-2');
      const customLive = resolve(customTmp, 'launch_console-' + process.pid + '-1');

      try {
        // Scenario 1: normal dataPath launch + SIGKILL teardown.
        const c1 = await openIOS({ app: root });
        const pid1 = spawnedPids[0];
        assert.equal(existsSync(resolve(dataTmp, 'launch_console-' + pid1 + '-1')), true);
        assert.equal(existsSync(resolve(dataTmp, 'launch_console-' + pid1 + '-2')), true);
        await c1.close();
        assert.equal(existsSync(resolve(dataTmp, 'launch_console-' + pid1 + '-1')), false);
        assert.equal(existsSync(resolve(dataTmp, 'launch_console-' + pid1 + '-2')), false);
        assert.equal(existsSync(scenarioLive), true);

        // Scenario 2: dev without dataPath hits EEXIST in customTmp, retries after pruning, and cleans up on close.
        scenario = 'eexist';
        spawnCount = 0;
        activeDev = { udid, name: 'Test iPhone', state: 'Booted', runtime: 'com.apple.CoreSimulator.SimRuntime.iOS-26-5', type: 'iPhone-17-Pro' };
        mkfifo(customDead1);
        mkfifo(customDead2);
        mkfifo(customLive);

        const c2 = await openIOS({ app: root });
        assert.equal(spawnCount, 2);
        assert.equal(c2.hostLines.some(l => /Unable to establish FIFO|File exists/.test(l)), false);
        const pid2 = spawnedPids[1];
        assert.equal(existsSync(resolve(customTmp, 'launch_console-' + pid2 + '-1')), true);
        assert.equal(existsSync(resolve(customTmp, 'launch_console-' + pid2 + '-2')), true);
        await c2.close();
        assert.equal(existsSync(resolve(customTmp, 'launch_console-' + pid2 + '-1')), false);
        assert.equal(existsSync(resolve(customTmp, 'launch_console-' + pid2 + '-2')), false);
        assert.equal(existsSync(customLive), true);
      } finally {
        for (const s of servers) try { s.close(); } catch {}
        for (const p of spawnedPids) try { process.kill(p, 'SIGKILL'); } catch {}
        rmSync(root, { recursive: true, force: true });
      }
    `;
    const r = spawnSync(process.execPath, ['-e', script], { cwd: repoRoot, encoding: 'utf8', timeout: 30_000 });
    expect(r.stderr).toBe('');
    expect(r.status).toBe(0);
  });
});
