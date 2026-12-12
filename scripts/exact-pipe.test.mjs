// CLI and Android relay pipe-truncation regressions (#3315): large writes via
// process.stdout.write / process.stderr.write wait for Bun to flush buffered pipe
// bytes before exiting, without changing exit paths or write-failure semantics.
import { afterEach, test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createServer as createHttpServer } from 'node:http';
import { createServer } from 'node:net';
import { appendFileSync, chmodSync, copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createApp } from '../game/new.mjs';

const ROOT = resolve(import.meta.dir, '..');
const EXACT = resolve(ROOT, 'scripts/exact.mjs');
const AGENT = resolve(ROOT, 'scripts/agent.mjs');
const KNOWN = resolve(ROOT, 'scripts/known.mjs');
const MEASURE_SCALE = resolve(ROOT, 'scripts/measure-scale.mjs');
const VERIFY_RUST = resolve(ROOT, 'scripts/verify-rust.mjs');
const AGENT_ANDROID = resolve(ROOT, 'scripts/agent-android.mjs');
const ANDROID_SCREEN = resolve(ROOT, 'scripts/fixtures/android-screen');
const {
  EXACT: _exact,
  EXACT2: _exact2,
  EXACT_APP_DIR: _appDir,
  EXACT_VARIANT: _variant,
  FORCE_COLOR: _fc,
  NO_COLOR: _nc,
  NODE_NO_WARNINGS: _nnw,
  ...CLEAN_ENV
} = process.env;
let relayChild;
afterEach(() => { relayChild?.kill(); });

function spawnRelay(args, options) {
  const child = relayChild = spawn(process.execPath, args, options);
  child.once('exit', () => { relayChild = null; });
  return child;
}

/** Run a child with piped stdout/stderr and read both streams to EOF.
 * Yielding once per chunk keeps backpressure realistic without sleeping. */
async function runPiped(args, options = {}) {
  const child = spawn(process.execPath, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'] });
  const drain = async (stream) => {
    const chunks = [];
    for await (const chunk of stream) {
      chunks.push(chunk);
      await new Promise((done) => setImmediate(done));
    }
    return Buffer.concat(chunks).toString('utf8');
  };
  const closed = new Promise((done, fail) => {
    child.on('error', fail);
    child.on('close', (status, signal) => done({ status, signal }));
  });
  const [{ status, signal }, stdout, stderr] = await Promise.all([closed, drain(child.stdout), drain(child.stderr)]);
  return { status, signal, stdout, stderr };
}

test('exact contract build --json flushes >1 MiB stdout over a pipe for both write sites and refusals', async () => {
  const parent = mkdtempSync(resolve(tmpdir(), 'exact-pipe-contract-'));
  const dir = resolve(parent, 'pipe-repro');
  try {
    createApp(dir);
    appendFileSync(
      resolve(dir, 'app.contract'),
      '            button press=like\n              image "symbol:star"\n'.repeat(3000),
    );
    copyFileSync(resolve(dir, 'app.contract'), resolve(dir, 'terminal.contract'));
    const env = { ...CLEAN_ENV, EXACT: ROOT, EXACT_APP_DIR: dir, EXACT_FEEDBACK: '0' };

    // Write site 1 (with checkTypes: app.contract + app.ts), via the generated app launcher the reporter runs.
    const appExact = resolve(dir, 'exact.mjs');
    const site1Ok = await runPiped([appExact, 'contract', 'build', 'app.contract', '--json'], { cwd: dir, env });
    assert.equal(site1Ok.signal, null);
    assert.equal(site1Ok.status, 0, site1Ok.stderr);
    assert.equal(site1Ok.stderr.replace(/^exact contract: (re)?building the Contract compiler[^\n]*\n/, ''), '');
    assert.ok(Buffer.byteLength(site1Ok.stdout) > 1 << 20, `app.contract: got ${Buffer.byteLength(site1Ok.stdout)} B`);
    assert.equal(JSON.parse(site1Ok.stdout).filter((d) => d.id === 'lower-button-unlabelled').length, 3000);

    // Write site 2 refusal: compiler exits 1 while emitting all 3,000 warnings + write error.
    const site2Refusal = await runPiped(
      [EXACT, 'contract', 'build', 'app.contract', '--json', '-o', 'missing/out.plan'],
      { cwd: dir, env },
    );
    assert.equal(site2Refusal.signal, null);
    assert.equal(site2Refusal.status, 1);
    assert.equal(site2Refusal.stderr, '');
    assert.ok(Buffer.byteLength(site2Refusal.stdout) > 1 << 20);
    const site2Diagnostics = JSON.parse(site2Refusal.stdout);
    assert.equal(site2Diagnostics.length, 3001);
    assert.equal(site2Diagnostics[0].severity, 'error');
    assert.equal(site2Diagnostics[0].id, 'contract-output-write');

    // Break app.ts: app.contract fails checkTypes (write site 1 refusal), while terminal.contract
    // skips checkTypes and exits 0 through write site 2 (both plain and `--surface terminal`).
    writeFileSync(resolve(dir, 'app.ts'), 'export function greeting(): { text: number } { return { text: 123 }; }\n');
    const site1Refusal = await runPiped(
      [EXACT, 'contract', 'build', 'app.contract', '--json'],
      { cwd: dir, env },
    );
    assert.equal(site1Refusal.signal, null);
    assert.equal(site1Refusal.status, 1);
    assert.equal(site1Refusal.stderr, '');
    assert.ok(Buffer.byteLength(site1Refusal.stdout) > 1 << 20);
    const site1Diagnostics = JSON.parse(site1Refusal.stdout);
    assert.ok(site1Diagnostics.length >= 3001);
    assert.equal(site1Diagnostics[0].severity, 'error');

    // Text-mode `--errors-only` flushes >256 KiB of check diagnostics on stderr before exiting.
    const errPad = 'x'.repeat(200);
    const errLines = ['export function greeting(): { text: number } { return { text: 123 }; }'];
    for (let i = 0; i < 1200; i++) errLines.push(`void missing_${i}_${errPad};`);
    errLines.push('void pipe_sentinel_last;');
    writeFileSync(resolve(dir, 'app.ts'), `${errLines.join('\n')}\n`);
    const errorsOnly = process.platform === 'win32'
      ? await runPiped([EXACT, 'contract', 'build', 'app.contract', '--errors-only'], { cwd: dir, env })
      : (() => {
        const piped = spawnSync(
          '/bin/sh',
          ['-c', 'exec 3>&1; status=$( ( ("$1" "$2" contract build app.contract --errors-only >/dev/null; echo $? >&4) 2>&1 | cat >&3 ) 4>&1 ); exit "$status"', 'sh', process.execPath, EXACT],
          { cwd: dir, env, encoding: 'utf8', maxBuffer: 1 << 24 },
        );
        return { status: piped.status, signal: piped.signal, stderr: piped.stdout };
      })();
    assert.equal(errorsOnly.signal, null);
    assert.equal(errorsOnly.status, 1);
    assert.ok(Buffer.byteLength(errorsOnly.stderr) > 256 * 1024, `--errors-only stderr truncated: ${Buffer.byteLength(errorsOnly.stderr)} B`);
    assert.ok(errorsOnly.stderr.includes("Cannot find name 'pipe_sentinel_last'"), 'missing final --errors-only diagnostic');
    assert.ok(errorsOnly.stderr.trimEnd().endsWith('app.ts failed the type check every host\'s build runs'), errorsOnly.stderr.slice(-200));

    for (const args of [['terminal.contract', '--json'], ['terminal.contract', '--surface', 'terminal', '--json']]) {
      const site2Ok = await runPiped([EXACT, 'contract', 'build', ...args], { cwd: dir, env });
      assert.equal(site2Ok.signal, null);
      assert.equal(site2Ok.status, 0, site2Ok.stderr);
      assert.equal(site2Ok.stderr, '');
      assert.ok(Buffer.byteLength(site2Ok.stdout) > 1 << 20, `${args.join(' ')}: got ${Buffer.byteLength(site2Ok.stdout)} B`);
      assert.equal(JSON.parse(site2Ok.stdout).filter((d) => d.id === 'lower-button-unlabelled').length, 3000);
    }

    // Closed or read-only stdout keeps the build's exit status without changing failure semantics.
    if (process.platform !== 'win32') {
      const closed = spawn(process.execPath, [EXACT, 'contract', 'build', 'terminal.contract', '--json'], {
        cwd: dir,
        env,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      closed.stdout.destroy();
      const [closedRes, closedErr] = await Promise.all([
        new Promise((done, fail) => { closed.on('error', fail); closed.on('close', (status, signal) => done({ status, signal })); }),
        new Response(closed.stderr).text(),
      ]);
      assert.equal(closedRes.signal, null);
      assert.equal(closedRes.status, 0, closedErr);
      assert.equal(closedErr, '');

      const roOut = spawnSync('/bin/sh', ['-c', 'exec "$@" 1</dev/null', 'sh', process.execPath, EXACT, 'contract', 'build', 'terminal.contract', '--json'], {
        cwd: dir,
        env,
        encoding: 'utf8',
      });
      assert.equal(roOut.signal, null);
      assert.equal(roOut.status, 0, roOut.stderr);
      assert.equal(roOut.stderr, '');
    }
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 120_000);

test.skipIf(process.platform === 'win32')('CLI failure modes and ordinary verbs keep origin/main exit semantics', async () => {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-pipe-cli-'));
  try {
    // Closed stderr and read-only stderr preserve help and usage statuses (with and without FORCE_COLOR+NO_COLOR;
    // `--help` no longer loads `rolldown` at startup so it never touches stderr).
    for (const [args, plainCode, colorCode] of [
      [['--help'], 0, 0],
      [['contract', '--help'], 0, 0],
      [['add', '--bad'], 2, 2],
      [['not-a-verb-pipe-test'], 2, 2],
    ]) {
      for (const [env, expected] of [[CLEAN_ENV, plainCode], [{ ...CLEAN_ENV, FORCE_COLOR: '1', NO_COLOR: '1' }, colorCode]]) {
        const child = spawn(process.execPath, [EXACT, ...args], { cwd: ROOT, env, stdio: ['ignore', 'pipe', 'pipe'] });
        child.stderr.destroy();
        const closed = new Promise((done, fail) => {
          child.on('error', fail);
          child.on('close', (status, signal) => done({ status, signal }));
        });
        const [{ status, signal }, stdout] = await Promise.all([closed, new Response(child.stdout).text()]);
        assert.equal(signal, null);
        assert.equal(status, expected, `closed stderr status for ${args.join(' ')} (FORCE_COLOR=${env.FORCE_COLOR})`);
        if (args[0] === 'contract') assert.ok(stdout.includes('contract build'));

        const badFd = spawnSync('/bin/sh', ['-c', 'exec "$@" 2</dev/null', 'sh', process.execPath, EXACT, ...args], { cwd: ROOT, env });
        assert.equal(badFd.signal, null);
        assert.equal(badFd.status, expected, `read-only stderr status for ${args.join(' ')} (FORCE_COLOR=${env.FORCE_COLOR})`);
      }
    }

    // A rejection in `beforeExit` stays fatal on natural-exit verbs (`--help`), never swallowed to 0.
    const preload = resolve(scratch, 'reject-before-exit.mjs');
    writeFileSync(preload, 'let ran = false; process.on("beforeExit", () => { if (!ran) { ran = true; Promise.reject(new Error("boom-before-exit")); } });\n');
    for (const [args, expected] of [[['--help'], 1], [['contract', '--help'], 0], [['not-a-verb-pipe-test'], 2]]) {
      const pre = spawnSync(process.execPath, ['--preload', preload, EXACT, ...args], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8' });
      assert.equal(pre.signal, null);
      assert.equal(pre.status, expected, `beforeExit rejection status for ${args.join(' ')}`);
    }

    // An unknown verb with RLIMIT_FSIZE capped on a stderr file preserves status 2 instead of dying by SIGXFSZ.
    const fsizeOut = resolve(scratch, 'fsize.err');
    const fsize = spawnSync('/bin/sh', ['-c', 'ulimit -f 1; "$1" "$2" not-a-verb-pipe-test 2>"$3"', 'sh', process.execPath, EXACT, fsizeOut], {
      cwd: ROOT,
      env: CLEAN_ENV,
      encoding: 'utf8',
    });
    assert.equal(fsize.signal, null);
    assert.equal(fsize.status, 2, `RLIMIT_FSIZE changed unknown-verb status: ${fsize.status}`);

    // `writeStream` flushes >1 MiB to a piped stderr before an immediate `process.exit`, and ignores empty text.
    const stderrFlush = await runPiped(
      ['-e', `import { writeStream } from ${JSON.stringify(resolve(ROOT, 'scripts/paths.mjs'))}; await writeStream(process.stderr, ''); await writeStream(process.stderr, 'E'.repeat(1536 * 1024) + '\\nEND\\n'); process.exit(3);`],
      { cwd: ROOT, env: CLEAN_ENV },
    );
    assert.equal(stderrFlush.signal, null);
    assert.equal(stderrFlush.status, 3);
    assert.equal(Buffer.byteLength(stderrFlush.stderr), 1536 * 1024 + 5);
    assert.ok(stderrFlush.stderr.endsWith('\nEND\n'));

    // `exact list` drains >1 MiB diagnostics written directly to stderr by startSweep.
    const sweepTarget = resolve(scratch, 'sweep');
    mkdirSync(sweepTarget);
    const sweepBytes = 2 * 1024 * 1024;
    writeFileSync(resolve(sweepTarget, '.exact-sweep.json'), JSON.stringify({ at: 1, disabled: 'noatime' }));
    writeFileSync(resolve(sweepTarget, '.exact-sweep.log'), 'S'.repeat(sweepBytes));
    const listed = await runPiped([EXACT, 'list'], { cwd: ROOT, env: { ...CLEAN_ENV, CARGO_TARGET_DIR: sweepTarget } });
    assert.equal(listed.status, 0);
    assert.ok(Buffer.byteLength(listed.stderr) > sweepBytes, `exact list cut sweep log: ${Buffer.byteLength(listed.stderr)} B`);
    assert.ok(listed.stderr.includes('target sweep disabled'));

    // `exact status` keeps an inherited blocking stdout pipe blocking.
    const pipeCheck = spawnSync('/bin/sh', ['-c', '{ "$1" "$2" status; dd if=/dev/zero bs=1048576 count=4 2>/dev/null; } | wc -c', 'sh', process.execPath, EXACT], {
      cwd: ROOT,
      env: CLEAN_ENV,
      encoding: 'utf8',
    });
    assert.equal(pipeCheck.status, 0, pipeCheck.stderr);
    assert.ok(Number(pipeCheck.stdout.trim()) >= 4 * 1024 * 1024, `dd hit EAGAIN after exact status: ${pipeCheck.stdout.trim()} B`);

    // `forma import astryx` exits promptly after printing its refusal.
    const tokenServer = createHttpServer((_req, res) => {
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify({ token: 'pipe-test-token' }));
    });
    await new Promise((done) => tokenServer.listen(0, '127.0.0.1', done));
    try {
      const url = `http://127.0.0.1:${tokenServer.address().port}`;
      const child = spawn(process.execPath, [EXACT, 'forma', 'import', 'astryx', 'package.json', url], {
        cwd: ROOT,
        env: CLEAN_ENV,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      let stderr = '', firstRefusalAt = null;
      child.stderr.on('data', (chunk) => {
        stderr += chunk.toString('utf8');
        if (firstRefusalAt === null && stderr.includes('forma import:')) firstRefusalAt = performance.now();
      });
      const { status, signal } = await new Promise((done, fail) => {
        child.on('error', fail);
        child.on('close', (code, sig) => done({ status: code, signal: sig }));
      });
      const afterRefusalMs = performance.now() - (firstRefusalAt ?? performance.now());
      assert.equal(signal, null);
      assert.equal(status, 1);
      assert.ok(firstRefusalAt !== null, `expected forma import refusal on stderr, got: ${stderr}`);
      assert.ok(afterRefusalMs < 1000, `forma import waited ${Math.round(afterRefusalMs)} ms after printing refusal`);
    } finally {
      tokenServer.close();
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}, 60_000);

test.skipIf(process.platform === 'win32')('Android relay flushes >1 MiB replies and preserves logcat backpressure and shutdown semantics', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-pipe-relay-'));
  const payloadSize = 1536 * 1024;
  const disconnectPayloadSize = 3 * 1024 * 1024;
  const logcatTotal = 8 * 1024 * 1024;
  const bigReply = JSON.stringify({ ok: true, data: 'a'.repeat(payloadSize) });
  const disconnectReply = JSON.stringify({ ok: true, data: 'b'.repeat(disconnectPayloadSize) });
  const bigReady = JSON.stringify({ ready: true, pad: 'r'.repeat(disconnectPayloadSize) });
  let deviceMode = 'reply';
  let activeDeviceSocket = null;
  const deviceSockets = new Set();
  const server = createServer((socket) => {
    activeDeviceSocket = socket;
    deviceSockets.add(socket);
    socket.on('close', () => {
      deviceSockets.delete(socket);
      if (activeDeviceSocket === socket) activeDeviceSocket = null;
    });
    if (deviceMode === 'close-before-ready') { socket.end(); return; }
    if (deviceMode === 'partial-before-ready') { socket.end('{"ready":true'); return; }
    if (deviceMode === 'ready-then-close') { socket.end('{"ready":true}\n'); return; }
    if (deviceMode === 'big-ready-eof') {
      pushEvent({ state: 'device-connected' });
      socket.on('data', () => {
        socket.write('{"ok":true,"from":"tree"}\n');
      });
      return;
    }
    socket.write('{"ready":true}\n');
    let reqBuf = '';
    socket.on('data', (chunk) => {
      if (deviceMode === 'backpressure-dispatch') {
        reqBuf += chunk.toString('utf8');
        const lines = reqBuf.split('\n');
        reqBuf = lines.pop();
        for (const line of lines) {
          if (!line.trim()) continue;
          const req = JSON.parse(line);
          pushEvent({ state: 'device-req', op: req.op });
          socket.write(req.op === 'tree' ? `${disconnectReply}\n` : `{"ok":true,"op":${JSON.stringify(req.op)}}\n`);
        }
        return;
      }
      if (deviceMode === 'close') { socket.destroy(); return; }
      if (deviceMode === 'hold-disconnect') {
        socket.write('{"ok":true,"waitMs":60000}\n');
        setImmediate(() => socket.destroy());
        return;
      }
      if (deviceMode === 'disconnect-after-reply') {
        socket.write(`${disconnectReply}\n`, () => {
          socket.destroy();
          pushEvent({ state: 'device-disconnected' });
        });
        return;
      }
      if (deviceMode === 'big-reply-open') {
        socket.write(`${disconnectReply}\n`);
        return;
      }
      socket.write(`${bigReply}\n`);
    });
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const { port } = server.address();

  const eventQueue = [];
  let eventWaiter = null;
  const nextEvent = (what = 'event', boundMs = 15_000) => {
    if (eventQueue.length) return Promise.resolve(eventQueue.shift());
    return new Promise((done, fail) => {
      const timer = setTimeout(() => {
        eventWaiter = null;
        fail(new Error(`timed out waiting for ${what}`));
      }, boundMs);
      eventWaiter = (event) => { clearTimeout(timer); done(event); };
    });
  };
  const waitForStates = async (wanted, label) => {
    const remaining = new Set(wanted);
    while (remaining.size) {
      const event = await nextEvent(`${label}: ${[...remaining].join(', ')}`);
      remaining.delete(event.state);
    }
  };
  const pushEvent = (event) => {
    if (event.state === 'force-stop') { for (const s of deviceSockets) s.destroy(); return; }
    if (eventWaiter) { const resolveEvent = eventWaiter; eventWaiter = null; resolveEvent(event); }
    else eventQueue.push(event);
  };
  const notify = createServer((socket) => {
    let buf = '';
    socket.on('data', (chunk) => {
      buf += chunk.toString('utf8');
      const lines = buf.split('\n');
      buf = lines.pop();
      for (const line of lines) if (line.trim()) pushEvent(JSON.parse(line));
    });
  });
  await new Promise((done) => notify.listen(0, '127.0.0.1', done));
  const notifyPort = notify.address().port;

  const heldDescendants = new Set();
  const holdGate = createServer((socket) => {
    heldDescendants.add(socket);
    pushEvent({ state: 'descendant-connected' });
    socket.on('close', () => heldDescendants.delete(socket));
  });
  await new Promise((done) => holdGate.listen(0, '127.0.0.1', done));
  const holdGatePort = holdGate.address().port;
  const holderCode = `import { createConnection } from "node:net"; const c = createConnection(${holdGatePort}, "127.0.0.1"); c.on("close", () => process.exit(0));`;

  try {
    const observeLogcat = resolve(dir, 'observe-logcat.mjs');
    writeFileSync(observeLogcat, `import { ChildProcess } from 'node:child_process';
const spawn = ChildProcess.prototype.spawn;
ChildProcess.prototype.spawn = function (options) {
  const result = spawn.call(this, options);
  if (options.args[3] === 'logcat' && options.args[4] === '-v') {
    this.stdout.once('pause', () => {
      process.send({ state: 'paused' });
      this.stdout.once('resume', () => process.send({ state: 'resumed' }));
    });
    this.stdout.once('end', () => process.send({ state: 'ended' }));
  }
  return result;
};
`);
    const eofOnSocketClose = resolve(dir, 'eof-on-socket-close.mjs');
    writeFileSync(eofOnSocketClose, `import { Socket } from 'node:net';
const emit = Socket.prototype.emit;
Socket.prototype.emit = function (event, ...args) {
  if (event === 'connect' && this.remotePort === ${port}) this.__testDevice = true;
  const result = emit.call(this, event, ...args);
  if ((event === 'close' || event === 'error') && this.__testDevice) process.stdin.emit('end');
  return result;
};
`);
    const shQuote = (value) => `'${value.replaceAll("'", "'\\''")}'`;
    mkdirSync(resolve(dir, 'platform-tools'));
    const adbScript = resolve(dir, 'platform-tools/adb.mjs');
    writeFileSync(adbScript, `import { appendFileSync, readFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createConnection } from 'node:net';
const cmd = process.argv.slice(4);
if (process.env.TEST_ADB_LOG) appendFileSync(process.env.TEST_ADB_LOG, cmd.join(' ') + '\\n');
if (cmd[0] === 'shell' && cmd[1] === 'dumpsys') {
  if (cmd[2] === 'power') process.stdout.write(readFileSync(${JSON.stringify(ANDROID_SCREEN)} + '/awake-unlocked.power.txt', 'utf8'));
  if (cmd[2] === 'window' && cmd[3] === 'policy') {
    process.stdout.write(process.env.TEST_KEYGUARD_LOCKED === '1'
      ? '  isKeyguardShowing=true\\n  isKeyguardSecure=false\\n'
      : readFileSync(${JSON.stringify(ANDROID_SCREEN)} + '/awake-unlocked.policy.txt', 'utf8'));
  }
}
if (cmd[0] === 'shell' && cmd[1] === 'wm' && cmd[2] === 'dismiss-keyguard' && process.env.TEST_KEYGUARD_LOCKED === '1') {
  await new Promise((done) => { const c = createConnection(${notifyPort}, '127.0.0.1', () => c.end(JSON.stringify({ state: 'dismiss' }) + '\\n', done)); });
}
if (cmd[0] === 'shell' && cmd[1] === 'am' && cmd[2] === 'force-stop' && process.env.TEST_CLOSE_ON_STOP === '1') {
  await new Promise((done) => { const c = createConnection(${notifyPort}, '127.0.0.1', () => c.end(JSON.stringify({ state: 'force-stop' }) + '\\n', done)); });
}
if (cmd[0] === 'shell' && cmd[1]?.includes('mCurrentFocus')) process.stdout.write('mCurrentFocus=null\\n  mFocusedApp=null\\n');
if (cmd[0] === 'forward' && cmd[1] === 'tcp:0') process.stdout.write('${port}\\n');
if (cmd[0] === 'forward' && cmd[1] === '--remove' && process.env.TEST_NOTIFY_FORWARD === '1') {
  await new Promise((done) => { const c = createConnection(${notifyPort}, '127.0.0.1', () => c.end(JSON.stringify({ state: 'forward-removed' }) + '\\n', done)); });
}
if (cmd[0] === 'logcat' && cmd[1] === '-v') {
  if (process.env.TEST_LOGCAT_FLOOD === '1') {
    const chunk = Buffer.alloc(65536, 0x4c);
    let remaining = ${logcatTotal};
    while (remaining > 0) {
      if (!process.stdout.write(chunk)) await new Promise((done) => process.stdout.once('drain', done));
      remaining -= chunk.length;
    }
  } else {
    if (process.env.TEST_LOGCAT_HOLD === '1') {
      spawn(process.execPath, ['-e', ${JSON.stringify(holderCode)}], { stdio: ['ignore', 1, 'ignore'], detached: true }).unref();
      process.stdout.write('before-quit\\n');
    }
    await new Promise(() => {});
  }
}
`);
    writeFileSync(
      resolve(dir, 'platform-tools/adb'),
      `#!/bin/sh\nexec ${shQuote(process.execPath)} ${shQuote(adbScript)} "$@"\n`,
      { mode: 0o755 },
    );

    const runRelay = async (drive, { ipc = false, floodLogcat = false, holdLogcat = false, closeOnStop = false, ports = [] } = {}) => {
      eventQueue.length = 0;
      eventWaiter = null;
      const started = performance.now();
      const relayArgs = [
        ...(floodLogcat ? ['--preload', observeLogcat] : []),
        AGENT_ANDROID, 'relay', 'emulator-5554', 'dev.exact.test', '{}',
        JSON.stringify({ root: dir, key: 'k', ports }),
      ];
      const child = spawnRelay(relayArgs, {
        stdio: ipc || floodLogcat ? ['pipe', 'pipe', 'pipe', 'ipc'] : ['pipe', 'pipe', 'pipe'],
        env: {
          ...CLEAN_ENV,
          ANDROID_HOME: dir,
          ANDROID_SDK_ROOT: dir,
          ...(floodLogcat ? { TEST_LOGCAT_FLOOD: '1' } : {}),
          ...(holdLogcat ? { TEST_LOGCAT_HOLD: '1' } : {}),
          ...(closeOnStop ? { TEST_CLOSE_ON_STOP: '1' } : {}),
        },
      });
      if (floodLogcat) child.on('message', (msg) => { if (msg?.state) pushEvent(msg); });
      const chunks = [], errChunks = [];
      let sent = false, pausedObserved = false, resumedObserved = false;
      const errDone = new Promise((done) => child.stderr.on('end', done));
      if (!floodLogcat) child.stderr.on('data', (chunk) => errChunks.push(chunk));
      else child.stderr.pause();
      const closed = new Promise((done, fail) => {
        child.on('error', fail);
        child.on('close', (status, signal) => done({ status, signal }));
      });
      const ready = new Promise((done) => {
        child.stdout.on('data', (chunk) => {
          chunks.push(chunk);
          if (!sent && Buffer.concat(chunks).toString('utf8').includes('{"ready":true}\n')) { sent = true; done(); }
        });
      });
      await ready;
      if (floodLogcat) {
        const first = await nextEvent();
        assert.equal(first.state, 'paused', `logcat was not paused by backpressure: ${JSON.stringify(first)}`);
        pausedObserved = true;
        let receivedErr = 0;
        const allErr = new Promise((done) => {
          child.stderr.on('data', (chunk) => {
            errChunks.push(chunk);
            receivedErr += chunk.length;
            if (receivedErr >= logcatTotal) done();
          });
        });
        child.stderr.resume();
        const second = await nextEvent();
        assert.equal(second.state, 'resumed', `logcat did not resume after stderr drained: ${JSON.stringify(second)}`);
        resumedObserved = true;
        const third = await nextEvent();
        assert.equal(third.state, 'ended', `logcat did not finish draining: ${JSON.stringify(third)}`);
        await allErr;
      }
      if (holdLogcat) {
        const held = await nextEvent();
        assert.equal(held.state, 'descendant-connected');
      }
      await drive(child);
      const { status, signal } = await closed;
      const descendantsStillHeld = heldDescendants.size;
      await errDone;
      const out = Buffer.concat(chunks).toString('utf8');
      const errBuf = Buffer.concat(errChunks);
      return {
        status,
        signal,
        lines: out.trimEnd().split('\n'),
        errBytes: errBuf.length,
        errText: errBuf.toString('utf8'),
        pausedObserved,
        resumedObserved,
        descendantsStillHeld,
        elapsedMs: performance.now() - started,
      };
    };

    // 1. >1 MiB reply followed by stdin EOF and by `quit` (with IPC attached).
    for (const [label, opts, drive] of [
      ['eof', {}, (child) => { child.stdin.write('{"op":"tree"}\n'); child.stdin.end(); }],
      ['quit', { ipc: true }, (child) => { child.stdin.write('{"op":"tree"}\n{"op":"quit"}\n'); }],
    ]) {
      const res = await runRelay(drive, opts);
      assert.equal(res.signal, null, label);
      assert.equal(res.status, 0, `${label}: ${res.errText}`);
      assert.equal(res.lines.length, 2, `${label}: expected ready + reply`);
      assert.equal(JSON.parse(res.lines[0]).ready, true);
      assert.equal(JSON.parse(res.lines[1]).data.length, payloadSize);
    }

    // 2. Backpressure: while stderr is gated, logcat pauses; releasing stderr resumes it and delivers >1 MiB reply.
    const flooded = await runRelay((child) => { child.stdin.write('{"op":"tree"}\n'); child.stdin.end(); }, { floodLogcat: true });
    assert.equal(flooded.signal, null);
    assert.equal(flooded.status, 0);
    assert.equal(flooded.pausedObserved, true);
    assert.equal(flooded.resumedObserved, true);
    assert.equal(flooded.lines.length, 2);
    assert.equal(JSON.parse(flooded.lines[1]).data.length, payloadSize);
    assert.ok(flooded.errBytes >= logcatTotal, `expected all drained logcat bytes, got ${flooded.errBytes}`);

    // 3. `quit` exits immediately even when a descendant of `adb logcat` holds stdout open.
    const heldLogcat = await runRelay((child) => child.stdin.write('{"op":"quit"}\n'), { holdLogcat: true });
    assert.equal(heldLogcat.signal, null);
    assert.equal(heldLogcat.status, 0);
    assert.equal(heldLogcat.descendantsStillHeld, 1, 'relay must exit before the logcat descendant releases its pipe');
    for (const s of heldDescendants) s.destroy();

    // 4. Closing stdin while prepareAndroidScreen polls stops immediately with no post-cleanup adb calls or error.
    eventQueue.length = 0;
    eventWaiter = null;
    const adbLog = resolve(dir, 'prepare-adb.log');
    const prepChild = spawnRelay([
      AGENT_ANDROID, 'relay', 'emulator-5554', 'dev.exact.test', '{}',
      JSON.stringify({ root: dir, key: 'k', ports: [] }),
    ], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...CLEAN_ENV, ANDROID_HOME: dir, ANDROID_SDK_ROOT: dir, TEST_KEYGUARD_LOCKED: '1', TEST_ADB_LOG: adbLog },
    });
    let prepErr = '';
    prepChild.stderr.on('data', (chunk) => { prepErr += chunk.toString('utf8'); });
    const dismissEvent = await nextEvent();
    assert.equal(dismissEvent.state, 'dismiss');
    prepChild.stdin.end();
    const prepClosed = await new Promise((done, fail) => {
      prepChild.on('error', fail);
      prepChild.on('close', (status, signal) => done({ status, signal }));
    });
    assert.equal(prepClosed.signal, null);
    assert.equal(prepClosed.status, 0);
    assert.equal(prepErr, '', `unexpected stderr after stdin close during screen prep: ${prepErr}`);
    const adbCalls = readFileSync(adbLog, 'utf8').trim().split('\n');
    const forceStopAt = adbCalls.findIndex((line) => line.includes('am force-stop'));
    assert.ok(forceStopAt >= 0, `expected cleanup am force-stop in ${JSON.stringify(adbCalls)}`);
    assert.deepEqual(adbCalls.slice(forceStopAt + 1), [], 'no adb commands may run after cleanup am force-stop');

    // 5. Device disconnect during a long hold wait exits 70 promptly.
    deviceMode = 'hold-disconnect';
    const heldDisconnect = await runRelay((child) => child.stdin.write('{"op":"tap","phase":"hold"}\n'));
    assert.equal(heldDisconnect.signal, null);
    assert.equal(heldDisconnect.status, 70);
    assert.equal(heldDisconnect.lines.length, 1);
    assert.ok(heldDisconnect.elapsedMs < 10_000, `hold wait delayed exit: ${Math.round(heldDisconnect.elapsedMs)} ms`);

    // 6. Unexpected socket close mid-request exits cleanly with RELAY_CLEANED_ERROR (70) and no extra stdout line.
    deviceMode = 'close';
    const crashed = await runRelay((child) => child.stdin.write('{"op":"tree"}\n'));
    assert.equal(crashed.signal, null);
    assert.equal(crashed.status, 70);
    assert.equal(crashed.lines.length, 1);

    // 7. Corrupt owners.json with socket close on am force-stop reports the parse error and exits 70 without hanging.
    deviceMode = 'reply';
    writeFileSync(resolve(dir, 'owners.json'), '{');
    const brokenLease = await runRelay((child) => child.stdin.write('{"op":"quit"}\n'), {
      closeOnStop: true,
      ports: [{ port: 'tcp:1234', generation: 'lease' }],
    });
    assert.equal(brokenLease.signal, null);
    assert.equal(brokenLease.status, 70);

    // 8. Closing stdin while stdout is full on `ready` still flushes `ready` and forwards buffered requests.
    deviceMode = 'big-ready-eof';
    eventQueue.length = 0;
    eventWaiter = null;
    const waitFirstChunk = (stream) => new Promise((done) => {
      if (stream.readableEnded) return done(null);
      const onData = (chunk) => { stream.off('data', onData); stream.off('end', onEnd); stream.pause(); done(chunk); };
      const onEnd = () => { stream.off('data', onData); done(null); };
      stream.on('data', onData);
      stream.once('end', onEnd);
      stream.resume();
    });
    const drainSlow = (stream, seed = []) => new Promise((done) => {
      const chunks = [...seed];
      if (stream.readableEnded) return done(Buffer.concat(chunks).toString('utf8'));
      stream.on('data', (chunk) => {
        chunks.push(chunk);
        stream.pause();
        setImmediate(() => stream.resume());
      });
      stream.once('end', () => done(Buffer.concat(chunks).toString('utf8')));
      stream.resume();
    });
    const readyBackpressure = spawnRelay([
      AGENT_ANDROID, 'relay', 'emulator-5554', 'dev.exact.test', '{}',
      JSON.stringify({ root: dir, key: 'k', ports: [] }),
    ], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...CLEAN_ENV, ANDROID_HOME: dir, ANDROID_SDK_ROOT: dir },
    });
    readyBackpressure.stdout.pause();
    readyBackpressure.stdin.write('{"op":"tree"}\n');
    const readyClosed = new Promise((done, fail) => {
      readyBackpressure.on('error', fail);
      readyBackpressure.on('close', (status, signal) => done({ status, signal }));
    });
    const readyErr = new Response(readyBackpressure.stderr).text();
    const connectedEvent = await nextEvent();
    assert.equal(connectedEvent.state, 'device-connected');
    activeDeviceSocket.write(`${bigReady}\n`);
    const readyFirst = await waitFirstChunk(readyBackpressure.stdout);
    await new Promise((done) => readyBackpressure.stdin.end(done));
    const [readyOut, readyRes, readyErrText] = await Promise.all([
      drainSlow(readyBackpressure.stdout, readyFirst ? [readyFirst] : []),
      readyClosed,
      readyErr,
    ]);
    assert.equal(readyRes.signal, null);
    assert.equal(readyRes.status, 0, readyErrText);
    const readyLines = readyOut.trimEnd().split('\n');
    assert.equal(readyLines.length, 2, 'expected full ready + forwarded tree reply');
    assert.equal(JSON.parse(readyLines[0]).pad.length, disconnectPayloadSize);
    assert.deepEqual(JSON.parse(readyLines[1]), { ok: true, from: 'tree' });

    const startPausedRelay = async (extraEnv = {}) => {
      eventQueue.length = 0;
      eventWaiter = null;
      const child = spawnRelay([
        AGENT_ANDROID, 'relay', 'emulator-5554', 'dev.exact.test', '{}',
        JSON.stringify({ root: dir, key: 'k', ports: [] }),
      ], {
        stdio: ['pipe', 'pipe', 'pipe'],
        env: { ...CLEAN_ENV, ANDROID_HOME: dir, ANDROID_SDK_ROOT: dir, ...extraEnv },
      });
      const childClosed = new Promise((done, fail) => {
        child.on('error', fail);
        child.on('close', (status, signal) => done({ status, signal }));
      });
      const childErr = new Response(child.stderr).text();
      const seed = [];
      await new Promise((done) => {
        const onData = (chunk) => {
          seed.push(chunk);
          if (Buffer.concat(seed).toString('utf8').includes('{"ready":true}\n')) {
            child.stdout.off('data', onData);
            child.stdout.pause();
            done();
          }
        };
        child.stdout.on('data', onData);
      });
      return { child, childClosed, childErr, seed };
    };

    // 9. Device disconnect after a complete 3 MiB reply while stdout is backed up flushes the full reply and
    // preserves exit status 0 for queued `quit` / stdin EOF and 70 when no shutdown was queued.
    deviceMode = 'disconnect-after-reply';
    for (const [label, expectedStatus, send] of [
      ['quit', 0, (child) => child.stdin.write('{"op":"tree"}\n{"op":"quit"}\n')],
      ['eof', 0, (child) => { child.stdin.write('{"op":"tree"}\n'); child.stdin.end(); }],
      ['bare', 70, (child) => child.stdin.write('{"op":"tree"}\n')],
    ]) {
      const { child, childClosed, childErr, seed } = await startPausedRelay({ TEST_NOTIFY_FORWARD: '1' });
      send(child);
      await waitForStates(['device-disconnected', 'forward-removed'], `case 9 ${label}`);
      const replyFirst = await waitFirstChunk(child.stdout);
      const [out, res, errText] = await Promise.all([
        drainSlow(child.stdout, replyFirst ? [...seed, replyFirst] : seed),
        childClosed,
        childErr,
      ]);
      assert.equal(res.signal, null, label);
      assert.equal(res.status, expectedStatus, `${label}: ${errText}`);
      const lines = out.trimEnd().split('\n');
      assert.equal(lines.length, 2, `${label}: expected ready + full 3 MiB reply`);
      assert.equal(JSON.parse(lines[0]).ready, true, label);
      assert.equal(JSON.parse(lines[1]).data.length, disconnectPayloadSize, label);
    }

    // 10. A full stdout pipe on a 3 MiB reply does not block forwarding the next device request or cleanup on quit.
    deviceMode = 'backpressure-dispatch';
    {
      const { child, childClosed, childErr, seed } = await startPausedRelay({ TEST_NOTIFY_FORWARD: '1' });
      child.stdin.write('{"op":"tree"}\n{"op":"tap","target":"a"}\n{"op":"quit"}\n');
      const firstReq = await nextEvent('case 10 tree request');
      assert.deepEqual(firstReq, { state: 'device-req', op: 'tree' });
      const secondReq = await nextEvent('case 10 tap request while stdout paused');
      assert.deepEqual(secondReq, { state: 'device-req', op: 'tap' });
      const removed = await nextEvent('case 10 forward-removed while stdout paused');
      assert.equal(removed.state, 'forward-removed');
      const [out, res, errText] = await Promise.all([drainSlow(child.stdout, seed), childClosed, childErr]);
      assert.equal(res.signal, null);
      assert.equal(res.status, 0, errText);
      const lines = out.trimEnd().split('\n');
      assert.equal(lines.length, 3, 'expected ready + 3 MiB tree reply + tap reply');
      assert.equal(JSON.parse(lines[0]).ready, true);
      assert.equal(JSON.parse(lines[1]).data.length, disconnectPayloadSize);
      assert.deepEqual(JSON.parse(lines[2]), { ok: true, op: 'tap' });
    }

    // 11. With a film screenshot refusal and `quit` queued behind a 3 MiB reply, a device disconnect during the
    // write still delivers the local screenshot refusal, cleans up immediately, and exits 0.
    deviceMode = 'disconnect-after-reply';
    {
      const { child, childClosed, childErr, seed } = await startPausedRelay({ TEST_NOTIFY_FORWARD: '1' });
      child.stdin.write('{"op":"tree"}\n{"op":"screenshot","film":true}\n{"op":"quit"}\n');
      await waitForStates(['device-disconnected', 'forward-removed'], 'case 11 film+quit');
      const [out, res, errText] = await Promise.all([drainSlow(child.stdout, seed), childClosed, childErr]);
      assert.equal(res.signal, null);
      assert.equal(res.status, 0, errText);
      const lines = out.trimEnd().split('\n');
      assert.equal(lines.length, 3, 'expected ready + 3 MiB tree reply + film refusal');
      assert.equal(JSON.parse(lines[0]).ready, true);
      assert.equal(JSON.parse(lines[1]).data.length, disconnectPayloadSize);
      assert.equal(JSON.parse(lines[2]).error, 'the reader carrier films nothing: its picture is a screencap of the device');
    }

    // 12. Unexpected socket close while stdout is stalled removes the adb forward before stdout resumes, and a
    // late stdin EOF arriving after socket close preserves exit status 70 (both back-to-back and mid-flush).
    for (const [label, mode] of [['back-to-back', 'disconnect-after-reply'], ['mid-flush', 'big-reply-open']]) {
      deviceMode = mode;
      const lateAdbLog = resolve(dir, `late-eof-${label}.log`);
      const { child, childClosed, childErr, seed } = await startPausedRelay({
        TEST_NOTIFY_FORWARD: '1',
        TEST_ADB_LOG: lateAdbLog,
      });
      child.stdin.write('{"op":"tree"}\n');
      let replySeed = seed;
      if (label === 'back-to-back') {
        await waitForStates(['device-disconnected', 'forward-removed'], `case 12 ${label}`);
      } else {
        const firstChunk = await waitFirstChunk(child.stdout);
        replySeed = firstChunk ? [...seed, firstChunk] : seed;
        activeDeviceSocket.destroy();
        const removed = await nextEvent(`case 12 ${label} forward-removed while stdout paused`);
        assert.equal(removed.state, 'forward-removed', label);
      }
      await new Promise((done) => child.stdin.end(done));
      const [out, res, errText] = await Promise.all([drainSlow(child.stdout, replySeed), childClosed, childErr]);
      assert.equal(res.signal, null, label);
      assert.equal(res.status, 70, `${label}: late stdin EOF flipped disconnect status (${errText})`);
      const lines = out.trimEnd().split('\n');
      assert.equal(lines.length, 2, `${label}: expected ready + full 3 MiB reply`);
      assert.equal(JSON.parse(lines[0]).ready, true, label);
      assert.equal(JSON.parse(lines[1]).data.length, disconnectPayloadSize, label);
      const calls = readFileSync(lateAdbLog, 'utf8').trim().split('\n');
      assert.equal(calls.filter((line) => line.startsWith('forward --remove')).length, 1, label);
    }

    // 13. Device socket closure before a complete `ready` line is handled synchronously so stdin EOF
    // delivered immediately afterwards in the same turn still exits 70; a complete `ready` followed
    // immediately by close flushes `ready` and exits 70 too.
    for (const [mode, expectedOut] of [
      ['close-before-ready', ''],
      ['partial-before-ready', ''],
      ['ready-then-close', '{"ready":true}\n'],
    ]) {
      deviceMode = mode;
      const child = spawnRelay([
        '--preload', eofOnSocketClose, AGENT_ANDROID, 'relay', 'emulator-5554', 'dev.exact.test', '{}',
        JSON.stringify({ root: dir, key: 'k', ports: [] }),
      ], {
        stdio: ['pipe', 'pipe', 'pipe'],
        env: { ...CLEAN_ENV, ANDROID_HOME: dir, ANDROID_SDK_ROOT: dir },
      });
      const [out, errText, res] = await Promise.all([
        new Response(child.stdout).text(),
        new Response(child.stderr).text(),
        new Promise((done, fail) => {
          child.on('error', fail);
          child.on('close', (status, signal) => done({ status, signal }));
        }),
      ]);
      assert.equal(res.signal, null, mode);
      assert.equal(res.status, 70, `${mode}: immediate stdin EOF flipped pre-ready close status (${errText})`);
      assert.equal(out, expectedOut, mode);
    }
  } finally {
    for (const s of heldDescendants) s.destroy();
    holdGate.close();
    server.close();
    notify.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);

test.skipIf(process.platform === 'win32')('exact status, guardFlags, agent, known, verify-rust and measure-scale preserve blocking pipes and flush large nonblocking writes', async () => {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-pipe-scripts-'));
  /** Spawn `args` with inherited stdout/stderr pipes already flipped to O_NONBLOCK by the wrapper process. */
  const runNonblocking = (args, options = {}) => runPiped([
    '-e',
    'import { spawnSync } from "node:child_process"; process.stdout.write(""); process.stderr.write(""); const r = spawnSync(process.execPath, JSON.parse(process.argv[1]), { stdio: "inherit" }); process.exit(r.status ?? 1);',
    JSON.stringify(args),
  ], { cwd: ROOT, env: CLEAN_ENV, ...options });
  try {
    // 1. `exact status` drains an 18,000-row table over an already non-blocking stdout pipe without truncation.
    const statusDir = resolve(scratch, 'status-app');
    mkdirSync(resolve(statusDir, '.exact'), { recursive: true });
    const rows = Array.from({ length: 18_000 }, (_, i) => ({
      verb: 'prove',
      invocation: `row_${String(i).padStart(5, '0')}`,
      pid: 1,
      phase: 'done',
      elapsedMs: i,
      lastDurationMs: i,
      state: 'exited',
      exitCode: 0,
    }));
    writeFileSync(resolve(statusDir, '.exact/status.json'), JSON.stringify(rows));
    const statusRes = await runNonblocking([EXACT, 'status', statusDir]);
    assert.equal(statusRes.signal, null);
    assert.equal(statusRes.status, 0, statusRes.stderr);
    assert.ok(Buffer.byteLength(statusRes.stdout) > 1 << 20, `expected >1 MiB status output, got ${Buffer.byteLength(statusRes.stdout)}`);
    const statusLines = statusRes.stdout.trimEnd().split('\n');
    assert.equal(statusLines.length, 18_000);
    assert.ok(statusLines[0].includes('row_00000'));
    assert.ok(statusLines[17_999].includes('row_17999'));

    // 2. Large `guardFlags` refusal drains over an already non-blocking stderr pipe, and ordinary exact verbs keep inherited pipes blocking.
    const bigFlag = `--${'x'.repeat(200_000)}`;
    const guardRes = await runNonblocking([EXACT, 'add', bigFlag]);
    assert.equal(guardRes.signal, null);
    assert.equal(guardRes.status, 2);
    assert.ok(guardRes.stderr.includes(bigFlag), `guardFlags refusal truncated: ${guardRes.stderr.length} chars`);
    assert.ok(guardRes.stderr.trimEnd().endsWith('(--help says what each takes and does).'));

    const exactPipes = spawnSync('/bin/sh', [
      '-c',
      '{ "$1" "$2" --help >/dev/null; "$1" "$2" add --bad 2>/dev/null || true; "$1" "$2" not-a-verb-pipe-test 2>/dev/null || true; dd if=/dev/zero bs=1048576 count=4 2>/dev/null; } | wc -c',
      'sh', process.execPath, EXACT,
    ], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8' });
    assert.equal(exactPipes.status, 0, exactPipes.stderr);
    assert.ok(Number(exactPipes.stdout.trim()) >= 4 * 1024 * 1024, `stdout turned non-blocking after exact verbs: ${exactPipes.stdout.trim()} B`);

    const exactErrPipe = spawnSync('/bin/sh', [
      '-c',
      '{ "$1" "$2" --help >/dev/null; "$1" "$2" add --bad >/dev/null || true; dd if=/dev/zero bs=1048576 count=4 1>&2 2>/dev/null; } 2>&1 | wc -c',
      'sh', process.execPath, EXACT,
    ], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8' });
    assert.equal(exactErrPipe.status, 0, exactErrPipe.stderr);
    assert.ok(Number(exactErrPipe.stdout.trim()) >= 4 * 1024 * 1024, `stderr turned non-blocking after exact verbs: ${exactErrPipe.stdout.trim()} B`);

    // 3. `scripts/agent.mjs` leaves untouched inherited pipes blocking and flushes large refusals on non-blocking pipes.
    const agentUnusedOut = spawnSync('/bin/sh', [
      '-c',
      '{ "$1" "$2" bad-host 2>/dev/null || true; dd if=/dev/zero bs=1048576 count=4 2>/dev/null; } | wc -c',
      'sh', process.execPath, AGENT,
    ], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8' });
    assert.equal(agentUnusedOut.status, 0, agentUnusedOut.stderr);
    assert.ok(Number(agentUnusedOut.stdout.trim()) >= 4 * 1024 * 1024, `agent.mjs flipped unused stdout pipe: ${agentUnusedOut.stdout.trim()} B`);

    const agentUnusedErr = spawnSync('/bin/sh', [
      '-c',
      '{ "$1" "$2" --help >/dev/null; dd if=/dev/zero bs=1048576 count=4 1>&2 2>/dev/null; } 2>&1 | wc -c',
      'sh', process.execPath, AGENT,
    ], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8' });
    assert.equal(agentUnusedErr.status, 0, agentUnusedErr.stderr);
    assert.ok(Number(agentUnusedErr.stdout.trim()) >= 4 * 1024 * 1024, `agent.mjs flipped unused stderr pipe: ${agentUnusedErr.stdout.trim()} B`);

    const bigHost = `bad-host-${'h'.repeat(200_000)}`;
    const agentBig = await runNonblocking([AGENT, bigHost]);
    assert.equal(agentBig.signal, null);
    assert.equal(agentBig.status, 2);
    assert.ok(agentBig.stderr.includes(bigHost), `agent refusal truncated: ${agentBig.stderr.length} chars`);
    assert.ok(agentBig.stderr.includes('; name one of '));

    // 4. `scripts/known.mjs` drains >512 KiB child stdout before writing its `1 failed:` summary on `2>&1 |`.
    const knownCmd = `import { writeFd } from ${JSON.stringify(resolve(ROOT, 'scripts/paths.mjs'))}; await writeFd(1, "test suite::fail ... FAILED\\n" + "K".repeat(512 * 1024) + "\\nKNOWN_SENTINEL_END\\n"); process.exit(1);`;
    const knownPiped = spawnSync('/bin/sh', [
      '-c',
      'exec 3>&1; status=$( ( ("$1" "$2" --no-fetch --kind cargo -- "$1" -e "$3"; echo $? >&4) 2>&1 | cat >&3 ) 4>&1 ); exit "$status"',
      'sh', process.execPath, KNOWN, knownCmd,
    ], { cwd: ROOT, env: CLEAN_ENV, encoding: 'utf8', maxBuffer: 1 << 24 });
    assert.equal(knownPiped.signal, null);
    assert.equal(knownPiped.status, 1);
    assert.ok(Buffer.byteLength(knownPiped.stdout) > 512 * 1024, `known.mjs cut output: ${Buffer.byteLength(knownPiped.stdout)} B`);
    const sentinelAt = knownPiped.stdout.indexOf('KNOWN_SENTINEL_END\n');
    const summaryAt = knownPiped.stdout.indexOf('1 failed:');
    assert.ok(sentinelAt > 512 * 1024, 'missing end sentinel in known.mjs output');
    assert.ok(summaryAt > sentinelAt, `known.mjs interleaved summary before child stdout finished (sentinel=${sentinelAt}, summary=${summaryAt})`);

    // 5. `scripts/measure-scale.mjs` deletes its temp directory in `finally` on usage/error exits.
    const scaleTmp = resolve(scratch, 'scale-tmp');
    mkdirSync(scaleTmp);
    for (const args of [['ios'], ['bogus']]) {
      const res = await runPiped([MEASURE_SCALE, ...args], { cwd: ROOT, env: { ...CLEAN_ENV, TMPDIR: scaleTmp } });
      assert.equal(res.status, 2);
      assert.ok(res.stderr.includes('usage:'));
      assert.deepEqual(readdirSync(scaleTmp), [], `measure-scale leaked work dir for ${args.join(' ')}`);
    }

    // 6. `scripts/verify-rust.mjs` flushes >256 KiB of filtered stderr on a non-blocking pipe and keeps stderr blocking for `cargo fmt`.
    const rustApp = resolve(ROOT, 'apps/caltrain');
    const fakeBin = resolve(scratch, 'fake-bin');
    mkdirSync(fakeBin, { recursive: true });
    const fakeCargo = resolve(fakeBin, 'cargo');
    writeFileSync(fakeCargo, `#!/bin/sh
if [ "$1" = "fmt" ]; then
  if [ -n "$CHECK_FMT_BLOCKING" ]; then dd if=/dev/zero bs=1048576 count=4 1>&2 2>/dev/null; fi
  exit 0
fi
if [ "$1" = "clippy" ]; then
  "$EXACT_BUN" -e 'process.stderr.write("error[E0001]: " + "R".repeat(300 * 1024) + "\\nRUST_ERR_SENTINEL\\n")'
  exit 1
fi
exit 0
`);
    chmodSync(fakeCargo, 0o755);
    const rustEnv = { ...CLEAN_ENV, PATH: `${fakeBin}:${CLEAN_ENV.PATH ?? ''}`, EXACT_APP_DIR: rustApp, EXACT_BUN: process.execPath };
    // Non-blocking stderr flush check.
    const rustNb = await runNonblocking([VERIFY_RUST], { cwd: rustApp, env: rustEnv });
    assert.equal(rustNb.signal, null);
    assert.equal(rustNb.status, 1);
    assert.ok(rustNb.stderr.includes('RUST_ERR_SENTINEL'), `verify-rust truncated filtered stderr (${Buffer.byteLength(rustNb.stderr)} B)`);
    assert.ok(Buffer.byteLength(rustNb.stderr) > 300 * 1024);
    // Blocking stderr check across `cargo fmt` (4 MiB written directly to inherited stderr by `dd`).
    const rustBlocking = spawnSync('/bin/sh', [
      '-c',
      '{ "$1" "$2" >/dev/null || true; } 2>&1 | wc -c',
      'sh', process.execPath, VERIFY_RUST,
    ], { cwd: rustApp, env: { ...rustEnv, CHECK_FMT_BLOCKING: '1' }, encoding: 'utf8' });
    assert.equal(rustBlocking.status, 0, rustBlocking.stderr);
    assert.ok(Number(rustBlocking.stdout.trim()) >= 4 * 1024 * 1024, `verify-rust flipped stderr non-blocking before cargo fmt: ${rustBlocking.stdout.trim()} B`);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}, 60_000);
