#!/usr/bin/env bun
// The base scale's measured cells (LLP 1121 stage 11 B; docs/scale-measured.md): builds and runs one probe and
// prints each `measure <id> <value>` line. Opt-in, never part of a test run.
//
//   bun scripts/measure-scale.mjs mac
//   bun scripts/measure-scale.mjs ios --udid <simulator>   (booted for the run, shut down after if it was off)
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pruneStaleConsoleFifos } from '../host/apple/devices.mjs';
import { writeFd } from './paths.mjs';

const here = resolve(import.meta.dir, 'measure-scale');
const [what, ...rest] = process.argv.slice(2);
const at = name => { const i = rest.indexOf(name); return i < 0 ? undefined : rest[i + 1]; };
class RunExit extends Error { constructor(code) { super(); this.code = code; } }
const run = async (cmd, args, options = {}) => {
  const r = spawnSync(cmd, args, { encoding: 'utf8', ...options });
  if (r.status !== 0 && !options.allowFail) {
    await writeFd(2, `${r.stdout ?? ''}${r.stderr ?? ''}`);
    throw new RunExit(r.status ?? 1);
  }
  return r.stdout ?? '';
};
const work = mkdtempSync(join(tmpdir(), 'exact-measure-scale-'));
let exitCode = 0;
try {
  if (what === 'mac') {
    await run('swiftc', ['-O', join(here, 'mac.swift'), '-o', join(work, 'measure-mac')]);
    await writeFd(1, await run(join(work, 'measure-mac'), []));
  } else if (what === 'ios') {
    const udid = at('--udid');
    if (!udid) { await writeFd(2, 'usage: bun scripts/measure-scale.mjs ios --udid <simulator>\n'); exitCode = 2; }
    else {
      const app = join(work, 'Measure.app');
      mkdirSync(app);
      writeFileSync(join(app, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.exact.measure-scale</string><key>CFBundleExecutable</key><string>Measure</string>
<key>CFBundleName</key><string>Measure</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string><key>CFBundleShortVersionString</key><string>1.0</string>
<key>MinimumOSVersion</key><string>17.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/><key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/></dict>
</dict></plist>
`);
      await run('xcrun', ['-sdk', 'iphonesimulator', 'swiftc', '-parse-as-library', '-target', 'arm64-apple-ios17.0-simulator', '-O', join(here, 'ios.swift'), '-o', join(app, 'Measure')]);
      await run('codesign', ['-s', '-', '--force', app]);
      const wasOff = (await run('xcrun', ['simctl', 'list', 'devices'])).split('\n').some(l => l.includes(udid) && l.includes('(Shutdown)'));
      if (wasOff) { await run('xcrun', ['simctl', 'boot', udid]); await run('xcrun', ['simctl', 'bootstatus', udid, '-b']); }
      try {
        await run('xcrun', ['simctl', 'install', udid, app]);
        pruneStaleConsoleFifos(udid);
        const out = await run('xcrun', ['simctl', 'launch', '--console-pty', '--terminate-running-process', udid, 'com.exact.measure-scale'], { allowFail: true });
        await writeFd(1, out.split('\n').filter(l => /^(os|measure|done)\b/.test(l)).join('\n') + '\n');
        await run('xcrun', ['simctl', 'uninstall', udid, 'com.exact.measure-scale'], { allowFail: true });
      } finally {
        pruneStaleConsoleFifos(udid);
        if (wasOff) await run('xcrun', ['simctl', 'shutdown', udid], { allowFail: true });
      }
    }
  } else {
    await writeFd(2, 'usage: bun scripts/measure-scale.mjs mac | ios --udid <simulator>\n');
    exitCode = 2;
  }
} catch (error) {
  if (error instanceof RunExit) exitCode = error.code;
  else throw error;
} finally {
  rmSync(work, { recursive: true, force: true });
}
if (exitCode) process.exit(exitCode);
