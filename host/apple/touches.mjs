// Real touches on iOS through an XCTest UI test in Xcode's XCTRunner.app (LLP 1080.000 D1/D2).
// The runner starts before the app and connects to the Mac's authenticated bridge. Each phone drive
// starts its own runner. A simulator keeps one over loopback. A lock admits one drive per device.
import { spawn, spawnSync } from 'node:child_process';
import { AsyncLocalStorage } from 'node:async_hooks';
import { createHash, randomBytes } from 'node:crypto';
import { closeSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, resolve } from 'node:path';
import { iosTriple } from './build.mjs';
import { claimLive, readManifest } from '../../scripts/app.mjs';
import { chooseSimulator, decodeProfile, identity, installedProfiles, phoneBridge, profile, simulatorTempDirectory, useXcode } from './devices.mjs';
import { watchCloak } from './cloak.mjs';
import { lockHeld, takeLock } from '../web/build-lock.mjs';
import { retainCleanupError, simulatorDisplay, simulatorDisplayLockPath } from '../../scripts/agent-launch.mjs';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));
const RUNNER_ID = 'com.exact.touches.xctrunner';
const read = (cmd, args) => spawnSync(cmd, args, { encoding: 'utf8' });
const must = (cmd, args) => {
  const r = read(cmd, args);
  if (r.status !== 0) throw new Error(`${cmd} ${args.slice(0, 3).join(' ')}: ${r.stderr || r.stdout || r.error}`);
  return r.stdout;
};

/** Compile a runner for its destination SDK and architecture. Signing profiles can change independently. */
export function runnerKey(device = false) {
  useXcode();
  const developer = must('xcode-select', ['-p']).trim();
  const name = device ? 'iPhoneOS' : 'iPhoneSimulator', sdk = name.toLowerCase();
  const platform = resolve(developer, `Platforms/${name}.platform/Developer`);
  const triple = device ? 'arm64-apple-ios17.0' : iosTriple;
  const text = path => { try { return readFileSync(path, 'utf8'); } catch { return null; } };
  const source = readFileSync(resolve(ROOT, 'host/apple/touches.swift'), 'utf8');
  const key = createHash('sha256').update(JSON.stringify({
    source, build: buildRunner.toString(), thin: thinTo.toString(), signing: signRunner.toString(), sdk, triple, developer,
    settings: text(resolve(platform, `SDKs/${name}.sdk/SDKSettings.json`)) ?? must('xcrun', ['--sdk', sdk, '--show-sdk-version']).trim(),
    xcode: text(resolve(developer, '../version.plist')) ?? must('xcodebuild', ['-version']).trim(),
  })).digest('hex').slice(0, 16);
  return { key, platform, source, sdk, triple, device };
}

/** The compiled test bundle and runner, before installation and before applying a phone's profile. */
export function compiledTouchRunner(build) {
  const dir = resolve(ROOT, 'target/touch-runner', build.key);
  const app = resolve(dir, 'ExactTouches-Runner.app');
  // Built in a directory of its own, then published by one rename: a
  // published runner is complete and never rewritten, so sessions on other
  // simulators can build and install from the cache at the same time.
  if (!existsSync(dir)) {
    const stage = `${dir}.build-${process.pid}-${randomBytes(4).toString('hex')}`;
    try {
      buildRunner(build, stage);
      try { renameSync(stage, dir); } catch (e) { if (!['EEXIST', 'ENOTEMPTY'].includes(e.code)) throw e; } // another build published first: use it
    } finally { rmSync(stage, { recursive: true, force: true }); }
  }
  return { dir, app };
}

/** Assemble the runner in `dir`: Xcode's XCTRunner.app, the frameworks it loads, the test bundle compiled from `text`, signed ad hoc. */
function buildRunner({ platform, source: text, sdk, triple, device }, dir) {
  const app = resolve(dir, 'ExactTouches-Runner.app');
  mkdirSync(dir, { recursive: true });
  const source = resolve(dir, 'touches.swift');
  writeFileSync(source, text);
  cpSync(resolve(platform, 'Library/Xcode/Agents/XCTRunner.app'), app, { recursive: true });
  // A phone starts XCTRunner's arm64e slice, and that process cannot load the arm64 test bundle.
  if (device) thinTo(resolve(app, 'XCTRunner'), triple.split('-')[0]);
  must('plutil', ['-replace', 'CFBundleExecutable', '-string', 'XCTRunner', resolve(app, 'Info.plist')]);
  must('plutil', ['-replace', 'CFBundleIdentifier', '-string', RUNNER_ID, resolve(app, 'Info.plist')]);
  must('plutil', ['-replace', 'CFBundleName', '-string', 'ExactTouches-Runner', resolve(app, 'Info.plist')]);
  // XCTest and what it loads, as Xcode embeds them in a UI-test runner.
  const frameworks = resolve(app, 'Frameworks');
  mkdirSync(frameworks, { recursive: true });
  for (const [from, names] of [[resolve(platform, 'Library/Frameworks'), /^(XCTest|XCUIAutomation|Testing|_Testing_Foundation)\.framework$/], [resolve(platform, 'Library/PrivateFrameworks'), /^(XCT|XCUnit)/], [resolve(platform, 'usr/lib'), /^(libXCTestSwiftSupport|lib_TestingInterop)\.dylib$/]]) {
    for (const name of readdirSync(from).filter((n) => names.test(n))) cpSync(resolve(from, name), resolve(frameworks, name), { recursive: true });
  }
  const bundle = resolve(app, 'PlugIns/ExactTouches.xctest');
  mkdirSync(bundle, { recursive: true });
  must('xcrun', ['--sdk', sdk, 'swiftc', '-emit-library', '-O', '-module-name', 'ExactTouches', '-target', triple,
    '-F', resolve(platform, 'Library/Frameworks'), '-F', resolve(platform, 'Library/PrivateFrameworks'), '-I', resolve(platform, 'usr/lib'), '-L', resolve(platform, 'usr/lib'),
    '-framework', 'XCTest', '-framework', 'XCUIAutomation', '-Xlinker', '-rpath', '-Xlinker', '@executable_path/Frameworks',
    '-module-cache-path', resolve(dir, 'cache'), '-o', resolve(bundle, 'ExactTouches'), source]);
  writeFileSync(resolve(bundle, 'Info.plist'), plist({ CFBundleExecutable: 'ExactTouches', CFBundleIdentifier: 'com.exact.touches', CFBundlePackageType: 'BNDL', CFBundleName: 'ExactTouches', CFBundleVersion: '1', CFBundleSupportedPlatforms: [device ? 'iPhoneOS' : 'iPhoneSimulator'] }));
  signRunner(app, '-');
  rmSync(resolve(dir, 'cache'), { recursive: true, force: true });
  rmSync(source, { force: true });
}

/** Rewrites `file` to hold only `arch`. lipo refuses to thin a file that has one architecture, so one that already matches is kept. */
export function thinTo(file, arch) {
  if (must('lipo', ['-archs', file]).trim() === arch) return;
  must('lipo', [file, '-thin', arch, '-output', `${file}.thin`]);
  renameSync(`${file}.thin`, file);
}

function signRunner(app, certificate) {
  const sign = (path, ...args) => must('codesign', ['--force', '--sign', certificate, ...args, path]);
  sign(resolve(app, 'PlugIns/ExactTouches.xctest'));
  const frameworks = resolve(app, 'Frameworks');
  for (const name of readdirSync(frameworks)) sign(resolve(frameworks, name));
  sign(app, '--entitlements', resolve(app, 'RunnerEntitlements.plist'));
}

export function touchRunner(udid, build = runnerKey()) {
  if (!build.device) {
    const product = compiledTouchRunner(build);
    must('xcrun', ['simctl', 'install', udid, product.app]);
    return product;
  }
  // EXACT_PROFILE may name the app's profile. Only a profile covering the runner and this phone can sign it.
  const installed = installedProfiles();
  const named = process.env.EXACT_PROFILE && decodeProfile(process.env.EXACT_PROFILE);
  const runnerProfile = profile(udid, RUNNER_ID, [], { named: null, installed: named ? [named, ...installed] : installed });
  const certificate = identity(runnerProfile.team, { profiles: [runnerProfile] });
  const product = compiledTouchRunner(build);
  const stage = mkdtempSync(resolve(tmpdir(), 'exact-phone-touches-'));
  try {
    const app = resolve(stage, 'ExactTouches-Runner.app');
    cpSync(product.app, app, { recursive: true });
    copyFileSync(runnerProfile.path, resolve(app, 'embedded.mobileprovision'));
    const entitlements = resolve(app, 'RunnerEntitlements.plist');
    const grants = JSON.parse(must('plutil', ['-convert', 'json', '-o', '-', entitlements]));
    writeFileSync(entitlements, plist({ ...grants,
      'application-identifier': `${runnerProfile.prefix}.${RUNNER_ID}`,
      'com.apple.developer.team-identifier': runnerProfile.team,
    }));
    signRunner(app, certificate);
    must('xcrun', ['devicectl', 'device', 'install', 'app', '--device', udid, app]);
  } finally { rmSync(stage, { recursive: true, force: true }); }
  return product;
}

/** A phone runs the installed bundles. A simulator requires host paths and uses the runner as its install target,
 * leaving the driver's app available to launch after XCTest connects (LLP 1080.000 D1). */
export function touchTestTarget({ device, app, appId }) {
  const bundle = '__TESTHOST__/PlugIns/ExactTouches.xctest';
  return device
    ? { IsUITestBundle: true, UseDestinationArtifacts: true, TestHostBundleIdentifier: RUNNER_ID,
        TestBundleDestinationRelativePath: bundle, UITargetAppBundleIdentifier: appId }
    : { IsUITestBundle: true, TestHostPath: app, TestBundlePath: bundle, UITargetAppPath: app };
}

/** A plist from a flat object of strings, booleans, arrays of strings and nested objects. */
function plist(object) {
  const value = (v) => typeof v === 'boolean' ? `<${v}/>` : typeof v === 'number' ? `<integer>${v}</integer>` : Array.isArray(v) ? `<array>${v.map(value).join('')}</array>`
    : typeof v === 'object' ? `<dict>${Object.entries(v).map(([k, x]) => `<key>${k}</key>${value(x)}`).join('')}</dict>` : `<string>${String(v).replace(/&/g, '&amp;').replace(/</g, '&lt;')}</string>`;
  return `<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0">${value(object)}</plist>\n`;
}

/** `promise`, or `onTimeout()`'s value after `ms`; the timer is cleared either way. */
async function within(promise, ms, onTimeout) {
  let timer;
  try { return await Promise.race([promise, new Promise((r) => { timer = setTimeout(() => r(onTimeout()), ms); })]); }
  finally { clearTimeout(timer); }
}

const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
const touchLockPath = (udid, directory = simulatorTempDirectory()) => resolve(directory, `exact-touches-${udid}.lock`);
// Older tokens name just the pid; newer claims also detect pid reuse.
const touchOwnerLive = token => /^\d+:[0-9a-f]+$/.test(token) ? alive(Number(token.split(':')[0])) : claimLive(token);

/**
 * The lock that makes one session the device's only toucher (D2). Taken
 * atomically (an exclusive create) with a token naming this session; any
 * live holder refuses, this process included, so two sessions in one
 * process cannot share a device either. A lock that vanished between the
 * create and the read is retried by another exclusive create. A dead
 * holder's lock is removed only under an exclusive takeover file and only
 * if it still holds the dead token that was seen — only takeovers remove a
 * dead token, and they are serialized, so a live owner's lock is never
 * removed. Released only while it still holds this session's token.
 */
function lock(path) {
  // The holder by its pid and start time, as a build's claim is (`claimLive`): a reused pid is no holder.
  const token = JSON.stringify({ pid: process.pid, started: new Date().toISOString(), id: randomBytes(8).toString('hex') });
  const create = () => { try { writeFileSync(path, token, { flag: 'wx' }); return true; } catch (e) { if (e.code === 'EEXIST') return false; throw e; } };
  const holder = () => { try { return readFileSync(path, 'utf8'); } catch (e) { if (e.code === 'ENOENT') return null; throw e; } };
  const owner = (t) => { try { return JSON.parse(t).pid; } catch { return Number(t.split(':')[0]); } };
  // Live unless shown dead: a holder whose start `ps` cannot read, or a lock that does not parse, is live (claimLive);
  // a lock written before the start time was recorded is its pid's.
  for (let attempt = 0; !create(); attempt++) {
    if (attempt > 20) throw new Error(`the device's touch lock keeps changing hands (${path})`);
    const seen = holder();
    if (seen == null) continue; // released between the create and the read: create again
    if (touchOwnerLive(seen)) throw new Error(`the device's touches are held by PID ${owner(seen)}${owner(seen) === process.pid ? ' (another session in this process)' : ''}`);
    const takeover = path + '.takeover';
    try { writeFileSync(takeover, token, { flag: 'wx' }); } catch (e) {
      if (e.code === 'EEXIST') throw new Error(`another process is taking over the device's touch lock; if none is, remove ${takeover}`);
      throw e;
    }
    try { if (holder() === seen) rmSync(path); } finally { rmSync(takeover, { force: true }); }
  }
  return () => { if (holder() === token) rmSync(path, { force: true }); };
}

/** Each runner request's bound: a public tap includes XCTest's idle wait. */
const RUNNER_MS = 15000;
/** How long a runner waits for the next session before its test ends (touches.swift `accept`). */
const KEPT_IDLE = '10 minutes';

/** Where a device's kept runner is recorded: its `runnerKey`, loopback port
 * (null until its hello), token, log, and xcodebuild's PID, the one PID this
 * module may kill. */
const keptPath = (udid) => resolve(tmpdir(), `exact-touches-${udid}.runner.json`);
/** This checkout's derived data for the device's runners: xcodebuild's logs and result bundles, which nothing reads. */
const derivedData = (udid) => resolve(ROOT, 'target/touch-runner/derived', udid);
/** Forgets a runner whose xcodebuild has exited: its record, then this checkout's
 * derived data for the device, which no runner uses now (a device has one at a
 * time, under its lock). Left in place, the directory of a throwaway simulator
 * would stay after the simulator. The directory's removal is best-effort, as
 * nothing reads what xcodebuild writes there. */
const forget = (udid) => {
  rmSync(keptPath(udid), { force: true });
  try { rmSync(derivedData(udid), { recursive: true, force: true }); } catch {}
};
const logTail = (log, n = 20) => { try { return readFileSync(log, 'utf8').trim().split('\n').slice(-n).join('\n'); } catch { return ''; } };
/** Why a runner sent no hello: `first` is 'timeout', or how its xcodebuild ended (its exit `code`, the `signal` that
 * ended it, or the `error` that kept it from starting). A phone that has not allowed UI automation asks a person on
 * its own screen, which the Mac cannot see. */
export function runnerStartFailure(first, device, tail) {
  const silent = first === 'timeout';
  const why = silent ? 'no hello in 30 s' : first.error ? `xcodebuild did not start: ${first.error.message}`
    : first.signal ? `xcodebuild was ended by ${first.signal}` : `xcodebuild exited ${first.code}`;
  return `the touch runner did not start (${why}):\n${tail}${device && silent ? '\nThe phone may be showing Enable UI Automation: allow it there, then run again.' : ''}`;
}
/** How `child` ends: its exit, or the error of a spawn that failed. Node also emits `error` on a started child, when a
 * signal could not be sent (https://nodejs.org/api/child_process.html#event-error); that child's exit is still to come. */
export function childEnd(child) {
  return new Promise((r) => child.on('exit', (code, signal) => r({ code, signal })).on('error', (error) => { if (child.pid === undefined) r({ error }); }));
}
/** Whether `pid` is still the xcodebuild a record names (a PID can be reused once it exits). */
const isRunner = (pid, run) => alive(pid) && read('ps', ['-p', String(pid), '-o', 'command=']).stdout.includes(run);

/** One JSON-lines conversation with a runner over `socket`. */
function conversation(socket, tail) {
  socket.resume();
  socket.setEncoding('utf8');
  socket.on('error', () => {});
  const waiting = [];
  let buf = '', broken = null;
  const fail = (why) => { broken ??= why; for (const w of waiting.splice(0)) w({ error: why }); };
  socket.on('data', (chunk) => {
    buf += chunk;
    for (let i; (i = buf.indexOf('\n')) >= 0;) { const line = buf.slice(0, i); buf = buf.slice(i + 1); waiting.shift()?.(JSON.parse(line)); }
  });
  socket.on('close', () => fail('the touch runner hung up:\n' + tail()));
  return {
    fail, broken: () => broken ?? (socket.destroyed ? 'the touch runner is gone' : null),
    request: (req) => new Promise((r) => { waiting.push(r); socket.write(JSON.stringify(req) + '\n'); }),
  };
}

/** Ends a kept runner (another key's, one that never said hello, or one that
 * stopped answering): SIGTERM, then SIGKILL, each given 3 s, and forgets it
 * only once its xcodebuild is gone; one that will not exit keeps its record
 * and fails the drive, so no second runner starts beside it. */
async function retire(udid, kept) {
  if (!kept) return; // nothing loaded: a record on disk is another's to retire, never unlinked unread
  const running = () => kept?.pid && isRunner(kept.pid, kept.run);
  for (const signal of ['SIGTERM', 'SIGKILL']) {
    if (!running()) break;
    try { process.kill(kept.pid, signal); } catch {}
    for (const until = Date.now() + 3000; running() && Date.now() < until;) await new Promise((r) => setTimeout(r, 100));
  }
  if (running()) throw new Error(`the kept touch runner's xcodebuild (PID ${kept.pid}) did not exit after SIGKILL; its record ${keptPath(udid)} is kept`);
  forget(udid);
}

/** The device's kept runner, of runner `key`, connected and greeted for `appId`, or null. */
async function keptRunner(udid, appId, key) {
  let kept;
  try { kept = JSON.parse(readFileSync(keptPath(udid), 'utf8')); } catch { return null; }
  if (kept.key !== key || kept.port == null || !isRunner(kept.pid, kept.run)) { await retire(udid, kept); return null; }
  const socket = await new Promise((ok) => { const s = connect(kept.port, '127.0.0.1'); s.once('connect', () => ok(s)); s.once('error', () => { s.destroy(); ok(null); }); });
  if (!socket) { await retire(udid, kept); return null; }
  const talk = conversation(socket, () => logTail(kept.log));
  const hello = await within(talk.request({ token: kept.token, app: appId }), 3000, () => null);
  // A runner that answers for another bundle (an older runner, or one another drive retargeted under us) is retired, not reused.
  if (!hello?.ready || (hello.app !== undefined && hello.app !== appId)) { socket.destroy(); await retire(udid, kept); return null; }
  return { socket, talk, kept };
}

// What starting an XCTest UI session turns on in a simulator's com.apple.Accessibility, and leaves on across
// reboots. With ApplicationAccessibilityEnabled on, every app loads UIKit's accessibility runtime at launch: euxy's
// main→didFinishLaunching went from 10 ms to 1.4 s (AccessibilityEnabled alone: 0.1 s; iPhone 17, iOS 27). A
// session needs all three on (without them a kept runner's tap never finishes and a menu's rows are not found), so
// it turns them on and puts them back at its end; a write takes effect at the next launch, with no reboot.
const AX = 'com.apple.Accessibility', AX_KEYS = ['AutomationEnabled', 'AccessibilityEnabled', 'ApplicationAccessibilityEnabled'];
const accessibilityLocks = new AsyncLocalStorage();
// Launch failure can close its touch session while still holding the display lock.
// Work deferred past that launch must acquire the lock again.
export function withAccessibilityLock(udid, fn) {
  const held = accessibilityLocks.getStore() ?? [];
  if (held.some(owner => owner.udid === udid && owner.active)) return fn();
  return simulatorDisplay(udid, () => {
    const owner = { udid, active: true };
    return accessibilityLocks.run([...held, owner], async () => {
      try { return await fn(); }
      finally { owner.active = false; }
    });
  });
}
/** `defaults <args>` in simulator `udid`, asynchronously: each spawn costs about 0.35 s, so a session runs them
 * together. A required operation gets 10 s; an advisory read has a shorter bound. */
const simDefaults = (udid, args, timeout = 10000) => new Promise((done) => {
  const p = spawn('xcrun', ['simctl', 'spawn', udid, 'defaults', ...args], { stdio: ['ignore', 'pipe', 'pipe'] });
  const timer = setTimeout(() => { try { p.kill('SIGKILL'); } catch {} }, timeout);
  let out = '', err = '';
  p.stdout.on('data', (d) => { out += d; });
  p.stderr.on('data', (d) => { err += d; });
  p.on('error', (e) => { clearTimeout(timer); done({ status: -1, out, err: String(e) }); });
  p.on('close', (status, signal) => { clearTimeout(timer); done({ status: signal ? -1 : status, out, err: signal ? `no answer in ${timeout / 1000} s` : err }); });
});
const accessibilityRecord = udid => resolve(homedir(), '.cache/exact/simulator-accessibility', `${udid}.json`);
const hostedAccessibilityLock = udid => resolve(simulatorTempDirectory(), `exact-hosted-accessibility-${udid}.lock`);
const heldAccessibilityLease = udid => resolve(simulatorTempDirectory(), `exact-held-accessibility-${udid}.lock`);
const heldAccessibility = new Map();
/** A holder of `ApplicationAccessibilityEnabled` (`holdAccessibilityRuntime`) holds this while the setting is on. Its
 * file says what the setting was: a touch session that begins meanwhile takes that as what it found, and one that ends
 * meanwhile leaves the setting on. */
export function markHostedAccessibility(udid, before) {
  const path = hostedAccessibilityLock(udid);
  const release = takeLock(path, { shared: true, noFollow: true });
  try { writeFileSync(path, before ?? ''); } catch (error) { release(); throw error; }
  return release;
}
function hostedAppAccessibility(udid) {
  const path = hostedAccessibilityLock(udid);
  return lockHeld(path, { exclusive: true }) ? { ApplicationAccessibilityEnabled: readFileSync(path, 'utf8') || undefined } : null;
}

function liveTouchOwner(udid) {
  try { return touchOwnerLive(readFileSync(touchLockPath(udid), 'utf8')); }
  catch { return false; }
}

/** Turn `ApplicationAccessibilityEnabled` on once for a whole multi-launch leg (`verify ios`, the hosted XCTest runs),
 * recording the pre-existing value in the shared simulator accessibility record (`accessibilityRecord`) and taking a
 * shared flock lease so concurrent processes (including touch sessions) share one baseline, restore only when the last
 * live holder ends, and heal a killed leg at the next hold or touch session.
 * While held, `withAccessibilityRuntime` for the same simulator keeps its display lock and skips defaults spawns. */
export async function holdAccessibilityRuntime(udid, { enabled = 'try', run = simDefaults } = {}) {
  const noop = { active: false, async release() {} };
  if (!udid || !enabled) return noop;
  const key = 'ApplicationAccessibilityEnabled', args = [AX, key];
  const recordPath = accessibilityRecord(udid), leasePath = heldAccessibilityLease(udid);
  return withAccessibilityLock(udid, async () => {
    let saved = null;
    try { saved = JSON.parse(readFileSync(recordPath, 'utf8')); } catch { /* none from a prior or live run */ }
    const touchLive = liveTouchOwner(udid), hosted = hostedAppAccessibility(udid);
    const otherLive = lockHeld(leasePath, { exclusive: true }) || touchLive || hosted != null;
    let current;
    try { current = await accessibilityKeys(udid, run); }
    catch (error) {
      if (enabled !== 'try') throw error;
      console.error(`note: ${error.message}; launched without UIKit's accessibility runtime, so the accessibility tree is not read`);
      return noop;
    }
    // A leftover record says what the setting was only while a holder is live or the setting is still on.
    const savedHasApp = saved != null && !saved.appRestored && (otherLive || current[key] === '1');
    const hadRecord = saved != null && (!saved.appOnly || savedHasApp);
    const before = savedHasApp ? (saved[key] ?? null)
      : hosted ? (hosted[key] ?? null)
      : (current[key] ?? null);
    const writeRecord = () => {
      mkdirSync(dirname(recordPath), { recursive: true });
      if (saved && !saved.appOnly) {
        const { appRestored: _, ...rest } = saved;
        if (before != null) rest[key] = before; else delete rest[key];
        writeFileSync(recordPath, JSON.stringify(rest));
      } else {
        writeFileSync(recordPath, JSON.stringify({ appOnly: true, ...(before != null ? { [key]: before } : {}) }));
      }
    };
    if (current[key] !== '1') {
      if (!otherLive || !savedHasApp) writeRecord();
      const set = await run(udid, ['write', ...args, '-bool', 'true']);
      if (set.status !== 0) {
        if (!otherLive && !hadRecord) rmSync(recordPath, { force: true });
        if (enabled !== 'try') throw new Error(`simulator accessibility: ${set.err}`);
        console.error(`note: simulator accessibility: ${set.err}; launched without UIKit's accessibility runtime, so the accessibility tree is not read`);
        return noop;
      }
    } else if (!hadRecord || saved?.appRestored) {
      writeRecord();
    }
    let releaseLease = takeLock(leasePath, { shared: true, noFollow: true });
    let releaseHosted;
    try { releaseHosted = markHostedAccessibility(udid, before ?? ''); }
    catch (error) { releaseLease(); throw error; }
    heldAccessibility.set(udid, (heldAccessibility.get(udid) ?? 0) + 1);
    let releaseStarted = false, restored = false;
    const decLocal = () => {
      if (releaseStarted) return;
      releaseStarted = true;
      const left = (heldAccessibility.get(udid) ?? 1) - 1;
      if (left <= 0) heldAccessibility.delete(udid); else heldAccessibility.set(udid, left);
    };
    const readRecord = () => {
      try { return JSON.parse(readFileSync(recordPath, 'utf8')); } catch { return null; }
    };
    const retireRecord = (rec) => {
      if (!rec || rec.appOnly) rmSync(recordPath, { force: true });
      else writeFileSync(recordPath, JSON.stringify({ ...rec, appRestored: true }));
    };
    const otherHolders = () => lockHeld(leasePath, { exclusive: true }) || hostedAppAccessibility(udid) != null || liveTouchOwner(udid);
    const restoreSync = () => {
      if (restored) return;
      restored = true;
      decLocal();
      try {
        releaseLease?.(); releaseLease = null;
        releaseHosted?.(); releaseHosted = null;
        if (!otherHolders()) {
          const rec = readRecord();
          const orig = rec && !rec.appRestored ? (rec[key] ?? null) : before;
          if (orig !== '1') {
            const r = spawnSync('xcrun', ['simctl', 'spawn', udid, 'defaults', ...(orig != null ? ['write', ...args, '-bool', orig === '1' ? 'true' : 'false'] : ['delete', ...args])], { encoding: 'utf8', timeout: 5000 });
            if (r.status === 0 || (orig == null && /Could not find key|not found/.test(r.stderr ?? ''))) retireRecord(rec);
          } else {
            retireRecord(rec);
          }
        }
      } finally { releaseLease?.(); releaseLease = null; releaseHosted?.(); releaseHosted = null; }
    };
    return {
      active: true,
      restoreSync,
      async release() {
        if (releaseStarted) return;
        decLocal();
        let restoreError = null;
        try {
          await withAccessibilityLock(udid, async () => {
            if (restored) return;
            releaseLease?.(); releaseLease = null;
            releaseHosted?.(); releaseHosted = null;
            if (!otherHolders()) {
              const rec = readRecord();
              const orig = rec && !rec.appRestored ? (rec[key] ?? null) : before;
              if (orig !== '1') {
                const r = await run(udid, orig != null ? ['write', ...args, '-bool', orig === '1' ? 'true' : 'false'] : ['delete', ...args]);
                if (r.status === 0 || (orig == null && /Could not find key|not found/.test(r.err))) retireRecord(rec);
                else restoreError = new Error(`simulator accessibility could not be restored: ${r.err}`);
              } else {
                retireRecord(rec);
              }
            }
            restored = true;
          });
        } finally {
          releaseLease?.(); releaseLease = null;
          releaseHosted?.(); releaseHosted = null;
        }
        if (restoreError) throw restoreError;
      },
    };
  });
}

const checkedAccessibility = new Map((process.env.EXACT_IOS_TEST_CHECKED || '').split(',').filter(Boolean).map(entry => entry.split(':')));

/** Read the domain once, before a launch changes any key. A missing domain means all three are unset. */
async function accessibilityKeys(udid, run = simDefaults, timeout) {
  const r = await run(udid, ['read', AX], timeout);
  if (r.status !== 0 && !/does not exist|not found|Could not find key/.test(r.err)) throw new Error(`simulator accessibility: ${r.err}`);
  // defaults indents domain keys four spaces; a nested dictionary may contain the same names.
  return Object.fromEntries(AX_KEYS.flatMap(key => {
    const match = new RegExp(`^    ${key} = (.*)`, 'm').exec(r.out);
    return match ? [[key, match[1].trimEnd() === '1;' ? '1' : '0']] : [];
  }));
}

/** Only a live touch session owns temporary settings. A stale recovery record is for restoration alone. */
function reportAccessibility(udid, current, startsTouches = false) {
  if (checkedAccessibility.get(udid) === 'warned') return;
  let baseline = current, hosted = false, touching = false;
  try {
    touching = touchOwnerLive(readFileSync(touchLockPath(udid), 'utf8'));
    if (touching) baseline = JSON.parse(readFileSync(accessibilityRecord(udid), 'utf8'));
  }
  catch (error) { if (error.code !== 'ENOENT') return; }
  if (current.ApplicationAccessibilityEnabled === '1') {
    try { hosted = !!hostedAppAccessibility(udid); }
    catch { return; } // Unknown ownership: skip the advice.
  }
  const on = AX_KEYS.filter(key => current[key] === '1' && baseline?.[key] === '1'
    && !(hosted && key === 'ApplicationAccessibilityEnabled'));
  const status = on.length ? 'warned' : 'checked';
  if (checkedAccessibility.get(udid) !== status) {
    checkedAccessibility.set(udid, status);
    if (process.env.EXACT_IOS_TEST_CHECKED !== undefined && process.connected) process.send({ checkedSimulatorAccessibility: udid, status }, () => {});
  }
  if (!on.length) return;
  console.warn([
    `warning: ${AX} settings already on for simulator ${udid}: ${on.join(', ')}. This Exact run did not enable them.`,
    "Loading UIKit's accessibility runtime can add about 1.5 seconds to every app launch on iOS 27.2 (about 0.3 seconds on iOS 26.5).",
    touching || startsTouches ? 'To clear these settings, wait for the Exact touch session to end, then run:' : 'If you want to clear these settings, run:',
    ...on.map(key => `  xcrun simctl spawn ${udid} defaults delete ${AX} ${key}`),
  ].join('\n'));
}

/** Setup inspects only the simulator a drive would use if it is already booted and its display is free. */
export async function checkSimulatorAccessibility(dir, app) {
  let release;
  try {
    app ??= dir && readManifest(dir, basename(dir)).app.id;
    const dev = chooseSimulator(undefined, { app, dir, rememberChoice: false });
    if (dev.state !== 'Booted' || !dev.runtime.includes('.iOS-') || checkedAccessibility.has(dev.udid)) return;
    // setup --check can share the drive's flock before the Rust launch helper has been built.
    const path = simulatorDisplayLockPath(dev.udid);
    mkdirSync(dirname(path), { recursive: true });
    release = takeLock(path, { shared: true, waitMs: 0, noFollow: true });
    reportAccessibility(dev.udid, await accessibilityKeys(dev.udid, simDefaults, 1500));
  } catch { /* a busy or unavailable simulator does not affect the SDK check */ }
  finally { release?.(); }
}

/** Hold the simulator's shared launch lock through AX setup, launch and restoration.
 * The loaded runtime stays with the process. An ordinary drive only reads the defaults on its first launch.
 * `enabled` is `'try'` for a launch that reads the tree if it can (verify, LLP 1156.006.000 D15): a simulator that
 * will not say or take the setting is launched without the runtime, with a note, where `true` refuses. */
export async function withAccessibilityRuntime(udid, enabled, launch, { run = simDefaults, check = true, touches = false } = {}) {
  return withAccessibilityLock(udid, async () => {
    // When an outer leg (`holdAccessibilityRuntime`) already holds `ApplicationAccessibilityEnabled` on this simulator,
    // keep the display lock around `launch()` while skipping the three per-launch `simctl spawn defaults` round-trips.
    if (enabled && !touches && heldAccessibility.get(udid) > 0) return launch();
    const status = checkedAccessibility.get(udid);
    const inspect = check && status !== 'warned';
    if (!enabled && (!inspect || (!touches && status))) return launch();
    const key = 'ApplicationAccessibilityEnabled', args = [AX, key];
    const refuse = (message) => {
      if (enabled !== 'try') throw new Error(message);
      console.error(`note: ${message}; launched without UIKit's accessibility runtime, so the accessibility tree is not read`);
      return launch();
    };
    let before;
    try { before = await accessibilityKeys(udid, run, enabled || touches ? undefined : 1500); }
    catch (error) {
      return enabled ? refuse(error.message) : launch(null);
    }
    if (inspect) reportAccessibility(udid, before, touches);
    if (!enabled || before[key] === '1') return launch(before);
    const set = await run(udid, ['write', ...args, '-bool', 'true']);
    if (set.status !== 0) return refuse(`simulator accessibility: ${set.err}`);
    let carrier;
    try { carrier = await launch(); return carrier; }
    finally {
      try {
        const restored = await run(udid, before[key] != null ? ['write', ...args, '-bool', 'false'] : ['delete', ...args]);
        if (restored.status !== 0) throw new Error(`simulator accessibility could not be restored: ${restored.err}`);
      } catch (error) {
        try { await carrier?.close(); } catch (failure) { retainCleanupError(error, failure); }
        throw error;
      }
    }
  });
}
/** The keys as a session finds them: the record a session or hold killed before its end left of what it found, else
 * read now and recorded (`record`, a file; under the device's lock, so no other session's). Null when unreadable. */
export async function foundAccessibility(udid, record, read = udid => accessibilityKeys(udid).catch(() => null)) {
  let saved = null;
  try { saved = JSON.parse(readFileSync(record, 'utf8')); } catch { /* none: this session reads them */ }
  if (saved && !saved.appOnly && !saved.appRestored) return saved;
  const current = await read(udid);
  if (!current) return null;
  const hosted = hostedAppAccessibility(udid);
  const key = 'ApplicationAccessibilityEnabled';
  let keys;
  if (saved?.appOnly) {
    const live = hosted != null || lockHeld(heldAccessibilityLease(udid), { exclusive: true });
    keys = live || current[key] === '1' ? { ...current, [key]: saved[key] } : { ...current };
  } else if (saved?.appRestored) {
    const { appRestored: _, ...rest } = saved;
    keys = { ...rest, ...(hosted ?? (current[key] !== undefined ? { [key]: current[key] } : {})) };
  } else {
    keys = { ...current, ...hosted };
  }
  if (keys[key] === undefined) delete keys[key];
  mkdirSync(dirname(record), { recursive: true });
  writeFileSync(record, JSON.stringify(keys));
  return keys;
}
/** Restore the recorded values, including automation that was on before Exact. Resolves with what failed, or null. */
export async function restoreAccessibility(udid, found, run = simDefaults) {
  return withAccessibilityLock(udid, async () => {
    const hosted = hostedAppAccessibility(udid);
    const failed = (await Promise.all(AX_KEYS.map(async (k) => {
      if (hosted && k === 'ApplicationAccessibilityEnabled') return null;
      const v = found[k];
      const r = await run(udid, v == null ? ['delete', AX, k] : ['write', AX, k, '-bool', v === '1' ? 'true' : 'false']);
      // Deleting a key or domain that is not there fails, and leaves what was wanted.
      return r.status === 0 || (v == null && /Could not find key|not found/.test(r.err)) ? null : `${k}: ${r.err.trim() || `exit ${r.status}`}`;
    }))).filter(Boolean);
    return failed.length ? failed.join('; ') : null;
  });
}

/**
 * The runner for `appId` on `udid`: the simulator's kept one when it
 * answers (a connection, milliseconds), else a new one, started and waited
 * for (its hello, 30 s; xcodebuild's start is most of 5 s). A simulator runner outlives
 * the drive that started it: closing hangs up and the runner waits
 * KEPT_IDLE for the next session. Returns `{ ask(req), close(), pid, started,
 * kept, cloak, handoff() }`: `ask` sends one line and resolves with its reply, or with an error
 * at `RUNNER_MS`, which also ends the runner (a stalled runner never hangs a
 * drive). `cloak` follows SpringBoard's main transitions and, on a `foldable`
 * simulator (the iPhone Duo), fold cloaks: a real touch waits until both clear
 * (cloak.mjs). The simulator's accessibility keys are on for the session and put back when it
 * ends (`AX_KEYS`). `handoff` awaits this connection's close and returns the port and token
 * for a hosted XCTest to connect; ownership and accessibility stay held until `close` or `end`.
 */
export async function openTouches({ udid, appId, foldable, device = false, installApp, accessibility }) {
  const lockRelease = lock(touchLockPath(udid, device ? tmpdir() : undefined));
  const started = Date.now();
  const cloak = device ? null : watchCloak(udid, foldable);
  const axRecord = accessibilityRecord(udid);
  const axFound = device ? Promise.resolve(null) : withAccessibilityLock(udid, () =>
    foundAccessibility(udid, axRecord, accessibility === undefined ? undefined : () => accessibility));
  let restored = null;
  // Unread keys were never turned on: the session ends before a write or a runner's start (`readKeys`).
  const putBack = () => (restored ??= axFound.then(keys => {
    if (!keys) return;
    // Inside one take of the display lock: an accessibility hold that ends reads this record to tell whether the session still restores
    return withAccessibilityLock(udid, async () => {
      const failed = await restoreAccessibility(udid, keys);
      if (failed) console.error(`note: the simulator's accessibility was not put back (${failed}), so its launches stay about a second slower until the next --touch platform drive ends`);
      else if (lockHeld(heldAccessibilityLease(udid), { exclusive: true })) {
        const key = 'ApplicationAccessibilityEnabled';
        mkdirSync(dirname(axRecord), { recursive: true });
        writeFileSync(axRecord, JSON.stringify({ appOnly: true, ...(keys[key] !== undefined ? { [key]: keys[key] } : {}) }));
      } else rmSync(axRecord, { force: true });
    });
  }));
  const release = async () => { await putBack(); lockRelease(); };
  let socket = null, talk = null, kept = null, child = null, bridge = null, exited = null, reused = false;
  // Ends the runner: hang up, then end xcodebuild by its recorded PID — this
  // process's child is waited for (3 s, then SIGKILL) and the lock kept if it
  // will not exit.
  const teardown = async () => {
    cloak?.close();
    try { socket?.destroy(); } catch {}
    bridge?.close();
    if (device && socket && exited) await within(exited, 3000, () => null);
    try {
      if (child && child.exitCode == null && child.signalCode == null) {
        let gone = false;
        for (const signal of ['SIGTERM', 'SIGKILL']) {
          try { child.kill(signal); } catch {}
          if ((gone = (await within(exited, 3000, () => 'timeout')) !== 'timeout')) break;
        }
        if (!gone) throw new Error(`the touch runner's xcodebuild (PID ${child.pid}) did not exit after SIGKILL; the device's touch lock and its record ${keptPath(udid)} are kept`);
        forget(udid);
      } else await retire(udid, kept);
    } catch (e) { await putBack(); throw e; } // the lock is kept while a runner may live; the keys go back regardless
    await release();
  };
  // The keys are found (and recorded) before anything turns them on. Unread, the session ends here and leaves them
  // as they are: with no record, the next session could not tell a person's setting from what this one left.
  const readKeys = async () => { if (!(await axFound)) throw new Error("the simulator's accessibility settings (com.apple.Accessibility) could not be read, so a session could not put them back after it; is the simulator booted?"); };
  try {
    // xcodebuild resolves a phone's target by bundle ID. Hold the device lock before installing that app.
    installApp?.();
    const identity = runnerKey(device);
    const found = await keptRunner(udid, appId, identity.key);
    if (found) {
      ({ socket, talk, kept } = found), reused = true;
      // A new runner's XCTest turns them on; a kept one needs them written.
      await readKeys();
      const failed = (await Promise.all(AX_KEYS.map((k) => simDefaults(udid, ['write', AX, k, '-bool', 'true']))))
        .map((r, i) => r.status === 0 ? null : `${AX_KEYS[i]}: ${r.err.trim() || `exit ${r.status}`}`).filter(Boolean);
      if (failed.length) throw new Error(`the simulator's accessibility, which the kept touch runner needs, could not be turned on: ${failed.join('; ')}`);
    }
    else {
      if (!device) await readKeys();
      const { app } = touchRunner(udid, identity);
      bridge = await phoneBridge();
      const run = resolve(tmpdir(), `exact-touches-${udid}.xctestrun`), log = resolve(tmpdir(), `exact-touches-${udid}.log`);
      rmSync(run, { force: true });
      writeFileSync(run, plist({
        ExactTouches: {
          ...touchTestTarget({ device, app, appId }),
          TestingEnvironmentVariables: { EXACT_TOUCH_CONNECT: bridge.env.EXACT_AGENT_CONNECT, EXACT_TOUCH_TOKEN: bridge.env.EXACT_AGENT_TOKEN, EXACT_TOUCH_APP: appId },
        },
        __xctestrun_metadata__: { FormatVersion: 1 },
      }), { flag: 'wx', mode: 0o600 });
      // Its own session and its output in a file: it outlives this process.
      const out = openSync(log, 'w');
      // Turn parallel testing off: the runner drives this simulator itself, not a clone, and the iOS
      // tests' clone cleanup (xctest.mjs `mayClone`) reads that off its command line
      child = spawn('xcodebuild', ['test-without-building', '-xctestrun', run, '-derivedDataPath', derivedData(udid), '-destination', `id=${udid}`, '-collect-test-diagnostics', 'never', '-parallel-testing-enabled', 'NO', '-only-testing:ExactTouches/ExactTouches/testDrive'], { stdio: ['ignore', out, out], detached: true });
      // Set before a step below can fail: teardown waits on it before it releases the device's lock.
      exited = childEnd(child);
      closeSync(out);
      // Recorded before its hello: a driver killed while it waits leaves a runner the next one can retire.
      kept = { key: identity.key, port: null, token: bridge.env.EXACT_AGENT_TOKEN, pid: child.pid, run, log };
      writeFileSync(keptPath(udid), JSON.stringify(kept), { mode: 0o600 });
      const first = await within(Promise.race([bridge.ready.then((x) => ({ x })), exited]), 30000, () => 'timeout');
      if (!first?.x) throw new Error(runnerStartFailure(first, device, logTail(log)));
      socket = first.x.socket;
      talk = conversation(socket, () => logTail(log, 10));
      kept = { ...kept, port: first.x.announcement.listen ?? null };
      writeFileSync(keptPath(udid), JSON.stringify(kept), { mode: 0o600 });
      child.unref();
    }
    // Teardown runs once; a failure to end the runner is kept for `close()` to report.
    let closing = null, handedOff = false;
    const end = () => (closing ??= teardown().then(() => null, (e) => e));
    const ask = async (req, ms = RUNNER_MS) => {
      if (handedOff) return { error: 'the touch connection was handed to the hosted tests' };
      const broken = talk.broken();
      if (broken) return { error: broken };
      return within(talk.request(req), ms, () => {
        // A late reply could answer the next request: the transport is spent.
        const why = `the touch runner did not answer ${req.op} within ${ms / 1000} s; it was stopped`;
        talk.fail(why);
        end();
        return { error: why };
      });
    };
    // Start reading before the app's launch can bring a transition or a cloak
    await cloak?.ready();
    return {
      ask, pid: kept.pid, started: Date.now() - started, kept: reused, cloak,
      end,
      async handoff() {
        if (device) throw new Error('A phone touch session has one outbound connection.');
        if (closing || handedOff || talk.broken()) throw new Error('the touch connection is no longer available for handoff');
        handedOff = true;
        // The hosted xcodebuild blocks this event loop, so flush the EOF before it starts.
        const hungUp = new Promise(r => socket.once('close', () => r(true)));
        socket.end();
        if (!(await within(hungUp, 3000, () => false))) throw new Error('the initial touch connection did not close for handoff');
        return { port: kept.port, token: kept.token };
      },
      // A simulator keeps its runner. A phone runner ends its test when the connection closes.
      async close() {
        if (closing) { const failed = await closing; if (failed) throw failed; return; }
        if (device || (!handedOff && talk.broken())) { const failed = await end(); if (failed) throw failed; return; }
        closing = Promise.resolve(null);
        cloak?.close();
        socket.end();
        await release();
      },
    };
  } catch (error) {
    try { await teardown(); } catch (e) { error.message += `; ${e.message}`; }
    throw error;
  }
}

const sameAim = (a, b) => a.orientation === b.orientation && a.session === b.session && a.generation === b.generation
  && ['w', 'h', 'x', 'y'].every((k) => a.screen[k] === b.screen[k]) && a.point[0] === b.point[0] && a.point[1] === b.point[1]
  && ['viewport', 'safeArea', 'fixed', 'fixedAxes', 'display'].every(k => JSON.stringify(a[k]) === JSON.stringify(b[k]));

/** SpringBoard reads and gestures over the session's existing runner (WP14). */
export async function springboard(touches, request, alive) {
  const name = `SpringBoard ${request.action}`;
  if (!touches) throw new Error(`${name}: open the iOS session with touch: 'drag' or 'platform'`);
  alive(name);
  const result = await touches.ask({ ...request, op: 'springboard' });
  if (result.error) throw new Error(`${name}: ${result.error}`);
  alive(name);
  return result;
}

/** How long the ops during a still gesture wait for the touch to reach the view it landed on: a scroll view hands it
 *  on about 150 ms after the window dispatched it (`delaysContentTouches`). */
export const REACH_MS = 250;

/** How long before a real drag's lift its clock step (`drag.tick`, agent-drag.mjs `heldTick`) stops moving on real
 *  time: the touch is seen to begin a log read late, and the step's last request must land while the finger is down. */
export const TICK_MARGIN = 150;

/** A drag's bounds (LLP 1080.000 §11): each duration in ms; the travel is bounded so its moves fit the dispatch log's ring (D5). */
export const DRAG_BOUNDS = { press: 10000, hold: 10000, over: 2000, total: 10000 };

/**
 * A real tap on view `id` (LLP 1080.000 D4/D5/D8), or with `drag` one whole
 * real gesture from it (§11): the host aims (`at`, a viewport point, or the
 * target's middle), the aim is taken twice and must agree (orientation,
 * origin, size, point, session and display mapping), the runner checks the app is in the
 * foreground and injects, and the window's dispatch log must show exactly
 * one new touch that began and ended (for a drag that moves, moved by the
 * asked delta) — else an error that says what the log saw. `drag` is
 * `{dx, dy, press, over, hold, into, during, tick}`, points and ms; `during` are thunks
 * run while the finger is down after the move, each bracketed by the log:
 * begun before the first, not lifted after the last; `tick(ms)` is the step
 * of the app's clock toward `ms` into the gesture, `(until, down)`, given the
 * local time to stop moving on real time and whether the finger is still down,
 * taken at the end of each press, move and hold. `ask` is the app's carrier;
 * `touches` the runner's.
 */
/** A drag's endpoint in viewport coordinates. `into keyboard` extends its bottom to the screen's safe edge;
 * the page origin (`screen.y`) must be subtracted before comparing points. */
export function reaches(a, [x, y], into) {
  const bottom = into === 'keyboard' ? a.screen?.h - a.screen?.y - a.safeArea?.bottom : a.viewport[1];
  return x >= 0 && x <= a.viewport[0] && y >= 0 && y <= bottom;
}
const outside = (a, into) => into ? 'outside the screen above its bottom safe area' : `outside the viewport (${a.viewport[0]} × ${a.viewport[1]})`;

// What a lost touch's error advises: the synthesizer, unlike XCTest's public calls, does not wait for the app to go idle
const SETTLE_FIRST = 'a real touch played while native work still moves (a push, a sheet, the keyboard) can be lost, so `clock settle` first';

export async function realTap({ ask, touches, id, at, rel, drag, abandon }) {
  // A failure of the runner or of the app's carrier: no diagnostic read follows it (`tapRefusal`).
  const transport = (message) => Object.assign(new Error(message), { transport: true });
  const legs = drag?.path ? [drag, ...drag.path].map(({ dx, dy, press = 0, over = 250, hold = 0, during = [] }) => ({ dx, dy, press, over, hold, during })) : null;
  let net = drag ? [drag.dx, drag.dy] : [0, 0];
  const what = drag ? `drag #${id}` : `tap #${id}`;
  // A plain tap aims at the target's own press (LLP 1012 §1: never a control inside it its middle reaches);
  // `rel` is a point in the target (`tap <target> at <x> <y>`), whatever a finger there reaches; a drag starts at the middle.
  const aimReq = { op: 'tap', id, aim: at ? { x: at[0], y: at[1] } : rel ? { at: rel } : drag ? true : { press: true } };
  // Wait out a fold cloak and a transition before aiming: either takes the touch or moves where it lands (cloak.mjs)
  const { cloaked = 0, transitioned = 0 } = await touches.cloak?.clear() ?? {};
  const waited = [cloaked && `${cloaked} ms for SpringBoard's fold cloak`, transitioned && `${transitioned} ms for a SpringBoard transition`].filter(Boolean).join(' and ');
  // Include the SpringBoard wait when a touch is lost or lands elsewhere
  const touchError = (message) => new Error(`${message}${waited ? ` (after waiting ${waited}, cloak.mjs)` : ''}`);
  const first = await ask(aimReq);
  if (first.error) throw new Error(first.error);
  const fg = await touches.ask({ op: 'foreground' });
  if (fg.error) throw transport(`${what}: the touch runner: ${fg.error}`);
  if (fg.state !== 'runningForeground') throw new Error(`${what}: the app is ${fg.state ?? fg.error}, not in the foreground`);
  const aim = (await ask(aimReq));
  if (aim.error) throw new Error(aim.error);
  if (!sameAim(first.aim, aim.aim)) throw new Error(`${what}: the screen rotated or moved since aim`);
  const a = aim.aim;
  if (drag) {
    if (!reaches(a, a.at)) throw new Error(`${what}: the start (${a.at}) is ${outside(a)}`);
    if (drag.into !== undefined && drag.into !== 'keyboard') throw new Error(`${what}: into takes keyboard`);
    if (drag.into && !Array.isArray(a.keyboard)) throw new Error(`${what}: into keyboard needs the software keyboard up at the press`);
  }
  // `screen`: where XCTest's synthesizer presses a tap, on the display whose size is `display` (touches.swift).
  let request = { op: 'tap', point: a.point, ...(a.fixed ? { screen: a.fixed, display: a.display } : {}) }, moves = false, ms = 0;
  if (drag) {
    // Resolve the end from the host's aim, including its current screen origin and safe area.
    const end = [a.at[0] + drag.dx, a.at[1] + drag.dy];
    if (!reaches(a, end, drag.into)) throw new Error(`${what}: the drag would end at (${end}), ${outside(a, drag.into)}`);
    moves = drag.dx !== 0 || drag.dy !== 0;
    ms = drag.press + drag.hold + (moves ? drag.over : 0);
    // Points per second: what XCTest's velocity measured as on a 3x simulator, whatever its header says (§11).
    request = { op: 'drag', point: a.point, to: [a.point[0] + drag.dx, a.point[1] + drag.dy], press: drag.press / 1000, hold: drag.hold / 1000, velocity: moves ? Math.hypot(drag.dx, drag.dy) / (drag.over / 1000) : 0 };
    // Both ends in the screen's fixed space too, where XCTest's synthesizer plays the drag (touches.swift)
    if (a.fixed && a.fixedAxes) {
      const [[rx, ry], [dx, dy]] = a.fixedAxes;
      Object.assign(request, { screen: a.fixed, screenTo: [a.fixed[0] + drag.dx * rx + drag.dy * dx, a.fixed[1] + drag.dx * ry + drag.dy * dy], display: a.display });
    }
  }
  const checkpoints = [];
  if (legs) {
    if (!a.fixed || !a.fixedAxes) throw new Error(`${what}: a scripted path needs the screen coordinate axes`);
    const [[rx, ry], [ux, uy]] = a.fixedAxes;
    let x = 0, y = 0, offset = 0;
    request.path = legs.map((leg) => {
      const pressed = offset + leg.press;
      offset = pressed + (leg.dx || leg.dy ? leg.over : 0);
      x += leg.dx; y += leg.dy;
      const point = [a.at[0] + x, a.at[1] + y];
      if (!reaches(a, point, drag.into)) throw new Error(`${what}: path waypoint (${point}) is ${outside(a, drag.into)}`);
      checkpoints.push({ pressed, offset, end: offset + leg.hold, ops: leg.during });
      offset += leg.hold;
      return { to: [a.fixed[0] + x * rx + y * ux, a.fixed[1] + x * ry + y * uy], over: (leg.dx || leg.dy ? leg.over : 0) / 1000, hold: leg.hold / 1000 };
    });
    net = [x, y]; ms = offset;
    moves = legs.some(l => l.dx || l.dy);
  } else if (drag) {
    const offset = drag.press + (moves ? drag.over : 0);
    checkpoints.push({ pressed: drag.press, offset, end: offset + drag.hold, ops: drag.during ?? [] });
  }
  const injecting = touches.ask(request, RUNNER_MS + ms);
  let finished = false;
  injecting.then(() => { finished = true; });
  const during = [];
  // How long after the touch was seen to begin it reached its node (ms), or false: a still gesture's ops wait for it.
  let reachedIn;
  // The runner's call holds the finger and the app's carrier is free
  // meanwhile: `during` waits for the new touch to begin, runs the ops, and
  // checks that touch has not lifted. Every read and op races the gesture:
  // past its end (and a second's grace) a timeout stops the carrier so a
  // late reply cannot answer a later request.
  // Whatever fails, the gesture is let finish first, and the runner's error
  // wins. Requests and touch dispatch share the main run loop, so a read
  // that finds no `ended` came before the window dispatched the lift.
  // The app's clock (`drag.tick`) follows the gesture the same way, only while the touch is known to be down: a
  // gesture with no ops whose touch the log does not show down is left to the barrier below, its clock unmoved.
  const ops = checkpoints.flatMap(c => c.ops);
  if (ops.length || drag?.tick) {
    const over = Symbol('over');
    const gestureEnd = injecting.then(() => new Promise((r) => setTimeout(r, 1000))).then(() => over);
    const raced = async (promise, label, hint = '') => {
      promise.catch(() => {}); // a late failure after the race is not this drive's
      const r = await Promise.race([promise, gestureEnd]);
      if (r === over) {
        const why = `${what}: ${label} did not finish within 1 s after the touch runner finished; the app's carrier was stopped${hint}`;
        abandon?.(why);
        throw transport(why);
      }
      return r;
    };
    const ticked = async (tick, until, down) => {
      const work = tick(until, down);
      try { return await raced(work, 'the held clock step'); }
      finally { await work.catch(() => {}); }
    };
    let reached = [], hostNow;
    const entries = async () => {
      const out = [];
      for (let cursor = a.seq; ;) {
        const page = await raced(ask({ op: 'tap', log: cursor }), 'the dispatch-log read');
        if (page.error || page.lost) throw new Error(`${what}: the dispatch log: ${page.error ?? `dropped entries past seq ${cursor}`}`);
        out.push(...page.log);
        reached = page.reached ?? [];
        hostNow = page.now;
        if (page.log.length) cursor = page.log[page.log.length - 1].seq;
        if (!page.truncated) return out;
      }
    };
    // The one touch that began after the aim, and whether it has lifted.
    const ours = (log) => {
      const ids = [...new Set(log.filter((e) => e.phase === 'began').map((e) => e.touch))];
      if (ids.length > 1) throw new Error(`${what}: ambiguous: ${ids.length} touches after seq ${a.seq}: ${JSON.stringify(log.slice(0, 8))}`);
      if (!ids.length) return null;
      const began = log.find((e) => e.touch === ids[0] && e.phase === 'began');
      return { began: began.t, lifted: log.some((e) => e.touch === ids[0] && e.phase === 'ended'), reports: began.reports === true, reached: reached.includes(ids[0]) };
    };
    const early = `${what}: the touch lifted before the ops during it`;
    try {
      // A `return` here leaves the touch to the barrier below, with nothing more run and the clock unmoved.
      await (async () => {
        for (let touch; !(touch = ours(await entries()));) {
          if (finished && !ops.length) return;
          if (finished) {
            const log = await entries(), late = ours(log), evidence = JSON.stringify({ aim: a, injected: await injecting, log });
            throw late
              ? touchError(`${what}: the runner finished before a dispatch-log read saw the touch begin, and it has ${late.lifted ? 'lifted; lengthen hold' : 'not lifted'}: ${evidence}`)
              : touchError(`${what}: the runner finished and no touch has begun: ${evidence}; ${SETTLE_FIRST}`);
          }
          await new Promise((r) => setTimeout(r, 50));
        }
        let touch = ours(await entries());
        const seen = Date.now();
        // A still finger on a view that reports it (a node, a native button): its ops wait for its `touchesBegan`
        // (`reached`), so what they read is what a person holding it sees. A touch some recognizer keeps from the view
        // runs them at the bound, or, with `drag.reach` (a held contact's reads), fails before them.
        const initialStill = legs ? !legs[0].dx && !legs[0].dy : !moves;
        const initialReads = legs ? checkpoints[0].ops.length : ops.length;
        const checkpointEnd = legs ? touch.began + checkpoints[0].end / 1000 : Infinity;
        for (const by = Date.now() + REACH_MS; initialReads && initialStill && touch.reports && !touch.reached && !touch.lifted && Date.now() < by && (!legs || hostNow < checkpointEnd);) {
          await new Promise((r) => setTimeout(r, 16));
          touch = ours(await entries());
        }
        if (touch.lifted && !ops.length) return;
        if (touch.lifted) throw new Error(`${early} began; lengthen hold`);
        if (initialReads && initialStill && touch.reports) reachedIn = touch.reached ? Date.now() - seen : false;
        if ((drag.reach || legs && initialReads && initialStill) && reachedIn === false) throw new Error(`${what}: the touch did not reach the view it landed on within ${legs ? Math.min(REACH_MS, checkpoints[0].end) : REACH_MS} ms (a recognizer kept it), so nothing inside it ran`);
        const down = async () => {
          if (finished) return false;
          const touch = ours(await entries());
          return !finished && touch != null && !touch.lifted;
        };
        // The clock's step toward `ms` into the gesture: from when the touch reaches its phase's start (`from`, local
        // time), on real time until a margin before it reaches `ms` (`at`), or until half way through a phase shorter
        // than the margin, then the rest at once. So a phase's events read no less than its start's time, as a move's
        // first reads the press's end, and the lift the whole gesture's (#1333).
        const step = async (ms, from, at, held = down) => {
          if (!drag.tick) return;
          await new Promise((r) => setTimeout(r, Math.max(0, from - Date.now())));
          await ticked(drag.tick(ms), Math.max(at - TICK_MARGIN, (from + at) / 2), held);
        };
        // Where `ms` into the gesture falls in local time, from the touch's `began` on the host's clock where the
        // log gives it, else from when a read first saw the touch.
        const began = (await entries()).find(e => e.phase === 'began');
        const local = async (ms) => {
          if (!Number.isFinite(hostNow) || !began) return seen + ms;
          await entries();
          return Date.now() + (began.t + ms / 1000 - hostNow) * 1000;
        };
        if (legs) {
          if (!Number.isFinite(hostNow)) throw new Error(`${what}: rebuild the iOS app for checkpoint timestamps`);
          for (let i = 0, from = 0; i < checkpoints.length; from = checkpoints[i++].end) {
            const checkpoint = checkpoints[i];
            if (checkpoint.pressed > from) await step(checkpoint.pressed, await local(from), await local(checkpoint.pressed));
            if (checkpoint.offset > checkpoint.pressed) await step(checkpoint.offset, await local(checkpoint.pressed), await local(checkpoint.offset));
            if (!checkpoint.ops.length && !(drag.tick && checkpoint.end > checkpoint.offset)) continue;
            const start = began.t + checkpoint.offset / 1000, end = began.t + checkpoint.end / 1000;
            const held = async () => {
              const touch = ours(await entries());
              if (!touch || touch.lifted || finished || hostNow >= end) throw new Error(`${what}: checkpoint ${i + 1} ended before its reads finished; lengthen hold`);
            };
            while (hostNow < start) {
              await held();
              if (hostNow < start) await new Promise(r => setTimeout(r, Math.min(50, Math.max(1, (start - hostNow) * 1000))));
            }
            for (const op of checkpoint.ops) {
              await held();
              during.push(await raced(op(), 'an operation during the hold', '; lengthen hold'));
              await held();
            }
            if (checkpoint.end > checkpoint.offset) await step(checkpoint.end, await local(checkpoint.offset), await local(checkpoint.end), async () => {
              if (finished) return false;
              const touch = ours(await entries());
              return !!touch && !touch.lifted && !finished && hostNow < end;
            });
          }
        } else {
          const { pressed, offset, end } = checkpoints[0];
          if (pressed > 0) await step(pressed, await local(0), await local(pressed));
          if (offset > pressed) await step(offset, await local(pressed), await local(offset));
          // Reads follow the move, inside its hold.
          const moved = await local(offset);
          await new Promise((r) => setTimeout(r, Math.max(0, moved - Date.now())));
          for (const op of ops) {
            const lifted = ours(await entries()).lifted;
            if (lifted || finished) throw new Error(`${early} finished; lengthen hold`);
            during.push(await raced(op(), 'an operation during the hold', '; lengthen hold'));
          }
          if (ops.length && ours(await entries()).lifted) throw new Error(`${early} finished; lengthen hold`);
          // Until shortly before the lift, asking before each step that the finger is still down (`heldTick`).
          await step(end, await local(offset), await local(end));
        }
      })();
    } catch (error) {
      const done = await injecting;
      if (done.error) throw transport(`${what}: the touch runner: ${done.error}`);
      throw error;
    }
  }
  const injected = await injecting;
  if (injected.error) throw transport(`${what}: the touch runner: ${injected.error}`);
  // The barrier: every entry after the aim's seq, paged by the last one read
  // (a reply holds 32), each read bounded by what is left of the second.
  const deadline = Date.now() + 1000;
  const seen = [];
  let cursor = a.seq;
  for (;;) {
    const left = deadline - Date.now();
    const page = await within(ask({ op: 'tap', log: cursor }), Math.max(left, 1), () => null);
    if (!page) {
      // The app did not answer within the second: its carrier is spent (a
      // late reply must not answer a later request) and the runner ends now.
      const why = `${what}: the dispatch log did not answer within 1 s of the touch; the app's carrier and the touch runner were stopped`;
      abandon?.(why);
      touches.end?.();
      throw transport(why);
    }
    if (page.error) throw new Error(`${what}: the dispatch log: ${page.error}`);
    if (page.lost) throw new Error(`${what}: the dispatch log dropped entries past seq ${cursor}`);
    seen.push(...page.log);
    if (page.log.length) cursor = page.log[page.log.length - 1].seq;
    if (page.truncated) continue; // more already logged: read it before judging
    const ids = [...new Set(seen.map((e) => e.touch))];
    if (ids.length > 1) throw new Error(`${what}: ambiguous: ${ids.length} touches after seq ${a.seq}: ${JSON.stringify(seen.slice(0, 8))}`);
    const began = seen.find((e) => e.phase === 'began'), end = seen.find((e) => e.phase === 'ended');
    if (began && end) {
      // A row UIKit's menu shows (`native`) is in no session and no node: the touch must land outside every node.
      if (a.native) {
        if (began.node != null) { throw touchError(`${what}: the touch landed on node #${began.node}, not on UIKit's ${a.native.kind} "${a.native.label}"`); }
      } else {
        if (began.session !== a.session || began.generation !== a.generation) { throw touchError(began.session == null ? `${what}: the touch landed on ${began.view}, outside every session, not in ${a.session}` : `${what}: the touch landed in session ${began.session} (generation ${began.generation}), not ${a.session}`); }
        if (began.node !== a.hit) { throw touchError(`${what}: the touch landed on ${began.node == null ? began.view : `node #${began.node}`}, not on node #${a.hit} the aim hit-tested`); }
      }
      // A grouped list's cells are all the list's node: the row and part too (LLP 1084).
      if (a.projected && (began.projected?.row !== a.projected.row || began.projected?.part !== a.projected.part)) { throw touchError(`${what}: the touch landed on ${JSON.stringify(began.projected ?? null)} in the grouped list, not on ${JSON.stringify(a.projected)} the aim hit-tested`); }
      const moved = seen.filter((e) => e.phase === 'moved');
      const travel = [end.at[0] - began.at[0], end.at[1] - began.at[1]];
      if (drag) {
        // It began where aimed and lifted where asked, each within a point
        // or 5% of the distance, in the window's space the log records.
        const tolerance = Math.max(1, 0.05 * Math.hypot(...net)), w = a.window;
        const startOff = Math.hypot(began.at[0] - w[0], began.at[1] - w[1]), endOff = Math.hypot(end.at[0] - w[0] - net[0], end.at[1] - w[1] - net[1]);
        if (startOff > tolerance) { throw touchError(`${what}: the touch began at (${began.at}), not at the aimed (${w}) within ${tolerance.toFixed(1)} pt`); }
        if (endOff > tolerance || (moves && !moved.length)) { throw touchError(`${what}: the touch moved (${travel}) in ${moved.length} moves, not the asked (${net[0]}, ${net[1]}) within ${tolerance.toFixed(1)} pt`); }
      }
      return {
        tapped: id, at: a.at, delivery: 'platform',
        landed: { session: began.session, generation: began.generation, node: began.node, view: began.view },
        touch: { id: began.touch, began: began.t, ended: end.t, ...(began.dispatched != null ? { dispatched: began.dispatched } : {}), moved: moved.length, type: began.type, ...(drag ? { travel, lastMove: moved.at(-1)?.t ?? null } : {}) },
        ...(drag ? { drag: { dx: drag.dx, dy: drag.dy, press: drag.press, over: moves ? drag.over : 0, hold: drag.hold, ...(drag.into ? { into: drag.into } : {}), ...(legs ? { path: legs.map(({during, tick, ...leg}) => leg) } : {}) } } : {}),
        ...(during.length ? { during } : {}), ...(reachedIn !== undefined ? { reached: reachedIn } : {}),
        // The view the touch began on left the window before the lift (D5): it had no lift, though another view may
        // have acted on the touch (a scroller under a drag, a press on its down), so the caller reads the state
        ...(end.viewGone ? { viewGone: true } : {}),
        // A tap's down the window had only once the finger had lifted (D5): the app's main thread busy, or the system
        // slow to deliver it. A list cell's `UISwitch` takes a down and a lift that arrive together as no tap, so the
        // caller reads the state. A drag or a held contact says nothing: only a tap's were measured to lose anything.
        ...(!drag && began.dispatched >= end.t ? { downAfterLift: true } : {}),
        injected: injected.injected, aim: a.point, orientation: a.orientation,
        ...(a.avoided ? { avoided: a.avoided } : {}), ...(a.native ? { native: a.native } : {}),
      };
    }
    if (Date.now() >= deadline) { throw touchError(`${what}: no touch reached the app's window within 1 s; the runner finished at ${injected.injected?.end} (log: ${JSON.stringify(seen)}); ${SETTLE_FIRST}`); }
    await new Promise((r) => setTimeout(r, 16));
  }
}

/**
 * `count` real touches on view `id` from one aim, the tap's, taken twice: a
 * two-finger pinch (`realPinch`), a finger's double tap (`realDoubleTap`) or
 * fingers tapped together (`realFingers`). `request(aim)` is the runner's
 * request; the window's dispatch log must show exactly `count` new touches,
 * all in the session, each beginning and ending.
 */
async function severalTouches({ ask, touches, id, at, what, request, reply, ms, abandon, count = 2 }) {
  const transport = (message) => Object.assign(new Error(message), { transport: true });
  const aimReq = { op: 'tap', id, aim: at ? { at } : true };
  await touches.cloak?.clear();
  const first = await ask(aimReq);
  if (first.error) throw new Error(first.error);
  const fg = await touches.ask({ op: 'foreground' });
  if (fg.error) throw transport(`${what}: the touch runner: ${fg.error}`);
  if (fg.state !== 'runningForeground') throw new Error(`${what}: the app is ${fg.state}, not in the foreground`);
  const aim = await ask(aimReq);
  if (aim.error) throw new Error(aim.error);
  if (!sameAim(first.aim, aim.aim)) throw new Error(`${what}: the screen rotated or moved since aim`);
  const a = aim.aim;
  if (!a.fixed || !a.fixedAxes) throw new Error(`${what}: the aim has no screen coordinate axes; rebuild the iOS app`);
  const injected = await touches.ask(request(a), RUNNER_MS + ms);
  if (injected.error) throw transport(`${what}: the touch runner: ${injected.error}`);
  const deadline = Date.now() + 1000;
  const seen = [];
  let cursor = a.seq;
  for (;;) {
    const page = await within(ask({ op: 'tap', log: cursor }), Math.max(deadline - Date.now(), 1), () => null);
    if (!page) {
      const why = `${what}: the dispatch log did not answer within 1 s of the touches; the app's carrier and the touch runner were stopped`;
      abandon?.(why);
      touches.end?.();
      throw transport(why);
    }
    if (page.error || page.lost) throw new Error(`${what}: the dispatch log: ${page.error ?? `dropped entries past seq ${cursor}`}`);
    seen.push(...page.log);
    if (page.log.length) cursor = page.log[page.log.length - 1].seq;
    if (page.truncated) continue;
    const ids = [...new Set(seen.map((e) => e.touch))];
    if (ids.length > count) throw new Error(`${what}: ${ids.length} touches after seq ${a.seq}, not ${count}: ${JSON.stringify(seen.slice(0, 8))}`);
    const fingers = ids.map((t) => ({ began: seen.find((e) => e.touch === t && e.phase === 'began'), ended: seen.find((e) => e.touch === t && e.phase === 'ended') }));
    if (ids.length === count && fingers.every((f) => f.began && f.ended)) {
      for (const { began } of fingers) {
        if (began.session !== a.session || began.generation !== a.generation) throw new Error(`${what}: a touch landed ${began.session == null ? `on ${began.view}, outside every session` : `in session ${began.session}`}, not in ${a.session}`);
      }
      return {
        tapped: id, at: a.at, ...reply, delivery: 'platform',
        touches: fingers.map(({ began, ended }) => ({ node: began.node, from: began.at, to: ended.at, began: began.t, ended: ended.t, moved: seen.filter((e) => e.touch === began.touch && e.phase === 'moved').length })),
        injected: injected.injected,
      };
    }
    if (Date.now() >= deadline) throw new Error(`${what}: the dispatch log did not show ${count} touches begin and end within 1 s (log: ${JSON.stringify(seen.slice(0, 8))}); ${SETTLE_FIRST}`);
    await new Promise((r) => setTimeout(r, 16));
  }
}

/**
 * A real two-finger pinch on view `id` (LLP 1057.001.000 §6): the fingers lie
 * level about the target's middle or `at` (a point in it), 80 points apart,
 * and spread to 80 × `scale` apart over 400 ms, as UIKit's own recognizers
 * read a pinch.
 */
export function realPinch({ ask, touches, id, at, scale, abandon }) {
  const what = `pinch #${id}`, from = 40, to = 40 * scale;
  return severalTouches({ ask, touches, id, at, what, abandon, ms: 500, reply: { pinch: scale }, request: (a) => {
    for (const half of [from, to]) {
      for (const side of [-1, 1]) {
        const point = [a.at[0] + side * half, a.at[1]];
        if (!reaches(a, point)) throw new Error(`${what}: a finger would be at (${point}), ${outside(a)}`);
      }
    }
    const [[rx, ry]] = a.fixedAxes;
    const finger = (half, side) => [a.fixed[0] + side * half * rx, a.fixed[1] + side * half * ry];
    return { op: 'pinch', display: a.display, screen: [finger(from, -1), finger(from, 1)], screenTo: [finger(to, -1), finger(to, 1)], over: 0.4 };
  } });
}

/** A finger's double tap on view `id`, at its middle or `at` in it (LLP 1057.001.000 §6): two taps, the second
 *  down 150 ms after the first. */
export function realDoubleTap({ ask, touches, id, at, abandon }) {
  return severalTouches({ ask, touches, id, at, what: `dblclick touch #${id}`, abandon, ms: 300, reply: { dblclick: 'touch' },
    request: (a) => ({ op: 'tap', double: true, point: a.point, screen: a.fixed, display: a.display }) });
}


/** `fingers` fingers tapped together on view `id`, level about its middle or `at` in it, 50 points apart: down
 *  together, lifted together 50 ms later, as a window's recognizers read several fingers (four open the dev menu). */
export function realFingers({ ask, touches, id, at, fingers, abandon }) {
  const what = `tap #${id} fingers ${fingers}`, offsets = Array.from({ length: fingers }, (_, i) => (i - (fingers - 1) / 2) * 50);
  return severalTouches({ ask, touches, id, at, what, abandon, count: fingers, ms: 300, reply: { fingers }, request: (a) => {
    for (const dx of offsets) {
      const point = [a.at[0] + dx, a.at[1]];
      if (!reaches(a, point)) throw new Error(`${what}: a finger would be at (${point}), ${outside(a)}`);
    }
    const [[rx, ry]] = a.fixedAxes;
    return { op: 'tap', point: a.point, display: a.display, screen: offsets.map((dx) => [a.fixed[0] + dx * rx, a.fixed[1] + dx * ry]) };
  } });
}

/** Route a complete XCTest gesture on either iOS carrier. Other input stays with the app. */
export function iosTouchInput({ ask, touches, touch, id, kind, opts, guest, abandon }) {
  if (!touches) return null;
  const target = { ask, touches, id, abandon };
  if (kind === 'drag') return realTap({ ...target, at: opts.at, drag: opts.drag });
  if (touch !== 'platform') return null;
  if (kind === 'press') {
    if (Object.values(guest).some(v => v != null))
      throw new Error('unsupported under --touch platform: a press into an iframe guest or a world entity reaches no real touch yet (LLP 1080.000 stage 1)');
    return realTap({ ...target, rel: opts.at });
  }
  if (kind === 'dblclick' && opts.touch) return realDoubleTap({ ...target, at: opts.at });
  if (kind === 'pinch') return realPinch({ ...target, at: opts.at, scale: opts.pinch });
  if (kind === 'fingers') return realFingers({ ...target, at: opts.at, fingers: opts.fingers });
  return null;
}
