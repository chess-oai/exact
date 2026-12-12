// What an Apple build writes and checks (host/apple/build.mjs): Hermes bundles, asset catalogs, plists and entitlements, the
// SDK, and signing.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { delimiter, resolve, toNamespacedPath } from 'node:path';
import { HERMES_INSTALLER, PINNED_RUST, hermesBundle, hermesLeanSysRoots } from './app.mjs';
import { androidHermes, checkHermesBundles, appleCrossTargets, appleSetupTargets, hermesRefusal, platformRowNames, shellPath } from './exact.mjs';
import { iosAssets, iosTarget, entitlements, infoPlist, macInfoPlist, documentTypes, importedTypes, exportedTypes, writeUsageStrings, designCompatible, COMPATIBLE_SDK, moduleTripleFor } from '../host/apple/build.mjs';
import { HOST_SDKS, olderVersion, useXcode, xcodeRefusal } from '../host/apple/devices.mjs';
import { encodePng } from './png.mjs';
import { macReleaseEntitlements, launchImageInventory } from '../host/apple/assets.mjs';

// Profile selection reads DEVELOPMENT_TEAM; a test that means a team names it.
delete process.env.DEVELOPMENT_TEAM;

const packagingTools = process.platform === 'darwin' && ['clang', 'codesign', 'sips', 'dsymutil', 'nm'].every((tool) => Bun.which(tool));

test('simulator assets use the installed bundle or a private copy of an explicit override', async () => {
  const { simulatorAssetRoot } = await import('../host/apple/assets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-simulator-assets-'));
  const installed = resolve(dir, 'container/App.app'), stage = resolve(dir, 'drive/assets');
  try {
    assert.equal(simulatorAssetRoot(installed), installed);
    assert.equal(existsSync(stage), false);
    for (const folder of ['Desktop', 'Documents', 'Downloads', 'Library/Mobile Documents/com~apple~CloudDocs']) {
      const source = resolve(dir, folder, 'app/target/clients/capture');
      mkdirSync(resolve(source, 'assets'), { recursive: true });
      writeFileSync(resolve(source, 'assets/page.html'), folder);
      writeFileSync(resolve(source, 'local.html'), 'a root-relative fixture');
      symlinkSync(resolve(source, 'assets/page.html'), resolve(source, 'assets/linked.html'));
      symlinkSync(resolve(source, 'assets'), resolve(source, 'linked-assets'));
      assert.equal(simulatorAssetRoot(installed, source, stage), stage);
      assert.equal(realpathSync(resolve(stage, 'assets/page.html')), resolve(realpathSync(stage), 'assets/page.html'));
      assert.equal(readFileSync(resolve(stage, 'assets/page.html'), 'utf8'), folder);
      assert.equal(readFileSync(resolve(stage, 'local.html'), 'utf8'), 'a root-relative fixture');
      rmSync(source, { recursive: true });
      assert.equal(readFileSync(resolve(stage, 'assets/page.html'), 'utf8'), folder);
      assert.equal(readFileSync(resolve(stage, 'assets/linked.html'), 'utf8'), folder);
      assert.equal(readFileSync(resolve(stage, 'linked-assets/page.html'), 'utf8'), folder);
      rmSync(stage, { recursive: true });
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('simulator plans stage the initial generation and a later plan-only edit with their modules', async () => {
  const { simulatorPlanPath } = await import('../host/apple/assets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-simulator-plan-'));
  const source = resolve(dir, 'Desktop/app/target/clients/ios/plan');
  try {
    for (const generation of ['initial', 'edited']) {
      mkdirSync(resolve(source, 'rust/native'), { recursive: true });
      const files = ['app.plan', 'app.module.json', 'app.hbc', 'rust/native/app.dylib', 'rust/native/app.module.json'];
      for (const name of files) writeFileSync(resolve(source, name), `${generation}:${name}`);
      const stage = resolve(dir, `drive-${generation}/plan`);
      assert.equal(simulatorPlanPath(resolve(source, 'app.plan'), stage), resolve(stage, 'app.plan'));
      rmSync(source, { recursive: true });
      for (const name of files) {
        assert.equal(readFileSync(resolve(stage, name), 'utf8'), `${generation}:${name}`);
        assert.equal(realpathSync(resolve(stage, name)), resolve(realpathSync(stage), name));
      }
    }
    mkdirSync(source, { recursive: true });
    writeFileSync(resolve(source, 'fixture.plan'), 'bare plan');
    const bare = simulatorPlanPath(resolve(source, 'fixture.plan'), resolve(dir, 'bare'));
    assert.equal(readFileSync(bare, 'utf8'), 'bare plan');
    assert.equal(existsSync(resolve(dir, 'bare/app.hbc')), false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Apple production optimization defaults, manifest choices and command-line overrides agree with artifact paths', async () => {
  const { appleProduction } = await import('../host/apple/link.mjs');
  const { appleArtifacts } = await import('../host/apple/build.mjs');
  for (const [platform, destination] of [['ios', 'ios'], ['ios', 'ios-simulator'], ['tvos', 'tvos'], ['tvos', 'tvos-simulator'], ['macos', 'macos']]) {
    for (const game of [false, true]) for (const embed of [false, true]) for (const manifest of [undefined, 'speed', 'size', 'balanced']) for (const cli of [undefined, 'speed', 'size', 'balanced']) {
      const key = platform === 'macos' ? 'macos' : 'ios';
      const app = { dir: import.meta.dir, target: '/fixture/target', id: 'test.fixture', name: 'fixture', displayName: 'Fixture', manifest: { ...(game ? { game: { crate: 'fixture-logic' } } : {}), host: { [key]: { optimize: manifest } } } };
      const args = [...(embed ? ['--embed'] : []), ...(cli ? ['--optimize', cli] : [])];
      const expected = cli ?? manifest ?? (game ? 'speed' : embed ? 'size' : platform !== 'macos' ? 'balanced' : 'speed');
      if (game && expected !== 'speed') {
        assert.throws(() => appleProduction(app, platform, args), new RegExp(`games cannot optimize for ${expected} because their generated Cargo workspace has no ${expected} profile; use speed`));
        continue;
      }
      const selected = appleProduction(app, platform, args);
      assert.deepEqual(selected, { optimize: expected, profile: expected === 'speed' ? 'release' : expected });
      const paths = appleArtifacts(app, { destination, trust: 'production', ...(embed || cli ? { optimize: selected.optimize } : {}) });
      assert.ok(paths.swift.endsWith(expected === 'speed' ? '-whole' : `-${expected}`), JSON.stringify({ platform, args, manifest, paths }));
      const development = appleArtifacts(app, { destination, trust: 'development' });
      assert.doesNotMatch(development.swift, /-(size|balanced|whole)$/);
    }
  }
  for (const args of [['--optimize', 'other'], ['--optimize']]) assert.throws(() => appleProduction({ manifest: {} }, 'ios', args), /--optimize is speed, size or balanced/);
  const trust = process.env.EXACT_UPDATE_TRUST;
  process.env.EXACT_UPDATE_TRUST = 'production';
  try {
    const app = { dir: import.meta.dir, target: '/fixture/target', id: 'test.fixture', name: 'fixture', displayName: 'Fixture', manifest: { game: { crate: 'fixture-logic' }, host: { macos: { optimize: 'size' } } } };
    const paths = appleArtifacts(app);
    assert.ok(paths.lock.endsWith('/.apple-build.lock'));
    assert.ok(paths.bundle.endsWith('/macos/Fixture.app'));
    assert.throws(() => paths.swift, /games cannot optimize for size/);
    assert.throws(() => paths.swiftLock, /games cannot optimize for size/);
    assert.ok(appleArtifacts(app, { destination: 'ios' }).swift.endsWith('-whole'));
  } finally {
    if (trust === undefined) delete process.env.EXACT_UPDATE_TRUST;
    else process.env.EXACT_UPDATE_TRUST = trust;
  }
});

test.skipIf(process.platform !== 'darwin')('only iOS device app executables keep SafariServices at launch, including with dylib dead stripping', async () => {
  useXcode();
  const { appleLaunchFrameworks, appleLaunchLinkArgs, assertCapabilityFrameworks } = await import('../host/apple/link.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-safari-link-'));
  const run = (command, args) => {
    const result = spawnSync(command, args, { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout;
  };
  try {
    const source = resolve(dir, 'main.c');
    writeFileSync(source, 'int main(void) { return 0; }');
    for (const [destination, sdk, triple] of [
      ['ios', 'iphoneos', 'arm64-apple-ios17.0'],
      ['ios-simulator', 'iphonesimulator', 'arm64-apple-ios17.0-simulator'],
      ['tvos', null, null], ['tvos-simulator', null, null],
      ['macos', 'macosx', null], ['watchos', null, null], ['watchos-simulator', null, null],
    ]) {
      for (const product of ['ExactIOS', 'ExactHostIOS', 'ExactMac', 'ExactHostMac', 'ExactCore', 'ExactWatch', 'ExactWidgets']) {
        const expected = destination === 'ios' && ['ExactIOS', 'ExactHostIOS'].includes(product);
        assert.deepEqual(appleLaunchFrameworks(destination, product), expected ? ['SafariServices'] : []);
        assert.deepEqual(appleLaunchLinkArgs(destination, product), expected ? ['-Xlinker', '-needed_framework', '-Xlinker', 'SafariServices'] : []);
      }
      if (!sdk) continue;
      const executable = resolve(dir, destination);
      run('xcrun', ['--sdk', sdk, 'clang', source, ...(triple ? ['-target', triple] : []),
        '-Xlinker', '-dead_strip_dylibs', ...appleLaunchLinkArgs('ios', 'ExactIOS'), '-o', executable]);
      assert.match(run('otool', ['-L', executable]), /SafariServices.framework\/(?:Versions\/A\/)?SafariServices/);
      const check = () => assertCapabilityFrameworks(executable, [], appleLaunchFrameworks(destination, 'ExactIOS'));
      if (destination === 'ios') assert.doesNotThrow(check);
      else assert.throws(check, /SafariServices/);
      assert.throws(() => assertCapabilityFrameworks(executable, []), /SafariServices.*@exact\/in-app-browser/);
      assert.doesNotThrow(() => assertCapabilityFrameworks(executable, ['@exact/in-app-browser']));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.skipIf(process.platform === 'win32')('Apple builder startup honors --optimize speed over a game manifest requesting size', async () => {
  const { appleArtifacts } = await import('../host/apple/build.mjs');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-game-optimize-')));
  try {
    const manifest = { name: 'Fixture', app: { id: 'test.fixture', name: 'Fixture' }, game: { crate: 'fixture-logic', type: 'Fixture' }, host: { macos: { optimize: 'size' } } };
    writeFileSync(resolve(dir, 'app.contract'), 'component A\n');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const paths = appleArtifacts({ dir, target: resolve(dir, 'target'), id: 'test.fixture', displayName: 'Fixture', manifest }, { optimize: 'speed' });
    // Stop at the writer claim, after the startup path lookups and before any compiler runs.
    mkdirSync(`${paths.lock}.flock`, { recursive: true });
    const result = spawnSync(process.execPath, ['host/apple/build.mjs', '--release', '--optimize', 'speed', dir],
      { encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: '', CARGO_TARGET_DIR: '' } });
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /EISDIR.*\.apple-build\.lock\.flock/);
    assert.doesNotMatch(result.stderr, /games cannot optimize for size/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});


test.skipIf(process.platform !== 'darwin' || !Bun.which('xcodebuild'))('a production simulator bundle does not require arm64', async () => {
  useXcode();
  const { distributionKeys } = await import('../host/apple/build.mjs');
  assert.deepEqual(distributionKeys('iphoneos').UIRequiredDeviceCapabilities, ['arm64']);
  assert.equal('UIRequiredDeviceCapabilities' in distributionKeys('iphonesimulator'), false);
});

test('DEVELOPMENT_TEAM selects only covering development profiles, with explicit overrides', async () => {
  const { coveringProfiles, profile, identity } = await import('../host/apple/devices.mjs');
  const bundle = 'com.exact.test', day = 86400000, now = Date.now();
  const base = { name: 'Selected team', team: 'SELECTED', prefix: 'OLDPREFIX', appId: `OLDPREFIX.${bundle}`, devices: ['PHONE'], dev: true,
    method: 'development', expires: new Date(now + day), platforms: ['iOS'], entitlements: [] };
  const other = { ...base, name: 'Other team', team: 'OTHER', expires: new Date(now + 20 * day) };
  const longer = { ...base, name: 'Selected wildcard', appId: 'OLDPREFIX.*', expires: new Date(now + 2 * day) };
  const misfits = [
    { ...base, name: 'Expired', expires: new Date(now - day) },
    { ...base, name: 'Other phone', devices: ['OTHER_PHONE'] },
    { ...base, name: 'Other bundle', appId: 'OLDPREFIX.com.other.app' },
    { ...base, name: 'Distribution', dev: false, method: 'adhoc' },
    { ...base, name: 'Mac', platforms: ['OSX'] },
  ];
  const installed = [other, ...misfits, base, longer];
  assert.deepEqual(coveringProfiles('PHONE', bundle, installed, 'SELECTED'), [longer, base]);
  assert.equal(profile('PHONE', bundle, [], { installed, named: null, team: 'SELECTED' }), longer);
  assert.equal(profile('PHONE', bundle, [], { installed, named: null, team: null }), other);
  assert.equal(profile('PHONE', bundle, [], { installed, named: other, team: 'SELECTED' }), other, 'EXACT_PROFILE wins over the team');
  for (const installed of [[other, ...misfits], []]) {
    assert.throws(() => profile('PHONE', bundle, [], { installed, named: null, team: 'SELECTED', phoneName: 'Fixture iPhone' }),
      /no development provisioning profile on this Mac for team SELECTED \(DEVELOPMENT_TEAM\) covers com.exact.test on this phone \(Fixture iPhone, PHONE\); in Xcode, run a project with bundle ID com.exact.test and team SELECTED on that phone with Automatically manage signing enabled, then retry \(or unset DEVELOPMENT_TEAM to take any team's profile, or name a profile with EXACT_PROFILE\)/);
  }
  const saved = process.env.DEVELOPMENT_TEAM;
  try {
    process.env.DEVELOPMENT_TEAM = 'SELECTED';
    assert.equal(profile('PHONE', bundle, [], { installed, named: null }), longer, 'the environment supplies the default team');
  } finally { if (saved === undefined) delete process.env.DEVELOPMENT_TEAM; else process.env.DEVELOPMENT_TEAM = saved; }

  const a = 'A'.repeat(40), b = 'B'.repeat(40), c = 'C'.repeat(40);
  const read = (command, args, options) => {
    if (command === 'security' && args[0] === 'find-identity') return { stdout: `1) ${a} "Apple Development: Other"\n2) ${b} "Apple Development: Selected"\n3) ${c} "Apple Distribution: Selected"\n` };
    if (command === 'security') return { stdout: ['other', 'selected', 'distribution'].map(name => `-----BEGIN CERTIFICATE-----\n${name}\n-----END CERTIFICATE-----`).join('\n') };
    assert.equal(command, 'openssl');
    const selected = options.input.includes('selected'), distribution = options.input.includes('distribution');
    return { stdout: `subject=OU = ${selected || distribution ? 'SELECTED' : 'OTHER'}\nSHA1 Fingerprint=${selected ? b : distribution ? c : a}\n` };
  };
  assert.equal(identity(longer.team, { env: {}, read }), b);
  assert.equal(identity(other.team, { env: {}, read }), a);
  assert.throws(() => identity('MISSING', { env: {}, read }), /no valid "Apple Development" identity for team MISSING/);
  assert.equal(identity('SELECTED', { env: { EXACT_IDENTITY: 'explicit' }, read: () => assert.fail('an explicit identity queries no keychain') }), 'explicit');
});

test('the Apple build rejects --phone before selecting a simulator or resolving an app', () => {
  const result = spawnSync(process.execPath, ['host/apple/build.mjs', '--ios', '--phone', 'other-lane', 'no-such-app'], { encoding: 'utf8' });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /--phone needs --device; for a simulator use --sim/);
});

test.skipIf(process.platform === 'win32')('an iOS, phone, Apple TV or iOS test build names a missing Rust target before it compiles, with what else it lacks', () => {
  const bin = mkdtempSync(resolve(tmpdir(), 'exact-rustup-'));
  try {
    const build = (installed, ...args) => {
      // The pinned toolchain has `installed`; an ambient RUSTUP_TOOLCHAIN's has every target, which the build does not use.
      writeFileSync(resolve(bin, 'rustup'), `#!/bin/sh\ncase " $* " in *" --toolchain ${PINNED_RUST} "*) printf '${installed}\\n';; *) printf '${[iosTarget, 'aarch64-apple-ios', 'aarch64-apple-tvos', 'aarch64-apple-tvos-sim'].join('\\n')}\\n';; esac\n`, { mode: 0o755 });
      // This machine's Xcode is not what is tested: its SDK is new enough.
      writeFileSync(resolve(bin, 'xcrun'), `#!/bin/sh\ncase "$*" in *--show-sdk-version*) echo ${HOST_SDKS.ios};; *) exec /usr/bin/xcrun "$@";; esac\n`, { mode: 0o755 });
      return spawnSync(process.execPath, ['host/apple/build.mjs', ...args, ...(args.some((a) => !a.startsWith('--')) ? [] : ['no-such-app'])], { encoding: 'utf8', env: { ...process.env, RUSTUP_TOOLCHAIN: 'stable', PATH: bin + delimiter + process.env.PATH } });
    };
    const dev = process.platform === 'linux' ? ['--device', '--archive', resolve(bin, 'out.ipa'), '--unsigned'] : ['--device'];
    const phone = build('aarch64-apple-ios-sim', ...dev, 'hello'); // LLP 1156.006.000 D7: one list, once the app is known
    assert.equal(phone.status, 1);
    assert.match(phone.stderr, new RegExp(`--device needs Rust's aarch64-apple-ios std, which the pinned toolchain lacks\\. Install it with \`rustup target add aarch64-apple-ios --toolchain ${PINNED_RUST}\``));
    assert.match(build('aarch64-apple-ios', '--ios', 'hello').stderr, new RegExp(`--ios needs Rust's ${iosTarget} std`));
    assert.match(build('aarch64-apple-ios', '--tvos', ...dev, 'hello').stderr, /--tvos needs Rust's aarch64-apple-tvos std/);
    assert.match(build('aarch64-apple-ios', ...dev, 'no-such-app').stderr, /no app at /);
    assert.match(build(iosTarget, '--ios').stderr, /no app at /);
    // The XCTest build (`--test --ios`) compiles for the simulator too.
    const xctest = build('aarch64-apple-ios', '--test', '--ios'); assert.equal(xctest.status, 1);
    assert.match(xctest.stderr, new RegExp(`--ios needs Rust's ${iosTarget} std, which the pinned toolchain lacks`));
    assert.match(build(iosTarget, '--test', '--ios').stderr, /no app at /);
  } finally { rmSync(bin, { recursive: true, force: true }); }
});

test.skipIf(process.platform === 'win32')('an archive of an app without a 1024 px icon is refused before anything compiles', () => {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-early-refusal-'));
  try {
    const bin = resolve(scratch, 'bin'), app = resolve(scratch, 'noicon'), log = resolve(scratch, 'log');
    mkdirSync(bin); mkdirSync(app);
    writeFileSync(resolve(bin, 'rustup'), `#!/bin/sh\nprintf 'aarch64-apple-ios\\n'\n`, { mode: 0o755 });
    // Every compiler the build could start records that it was started, and compiles nothing; the SDK is new enough.
    for (const tool of ['cargo', 'rustc', 'swift', 'swiftc', 'xcodebuild', 'xcrun']) writeFileSync(resolve(bin, tool), `#!/bin/sh\n${tool === 'xcrun' ? `case "$*" in *--version*) echo "Apple Swift version 6.4"; exit 0;; *--show-sdk-version*) echo ${HOST_SDKS.ios}; exit 0;; esac\n` : ''}echo "${tool} $*" >> '${log}'\nexit 9\n`, { mode: 0o755 });
    writeFileSync(resolve(app, 'app.contract'), 'component A\n');
    mkdirSync(resolve(app, 'assets'));
    writeFileSync(resolve(app, 'assets/small.png'), encodePng({ width: 192, height: 192, data: new Uint8Array(192 * 192 * 4).fill(255) }));
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'No Icon', id: 'com.example.noicon', app: { id: 'com.example.noicon', name: 'No Icon' },
      icons: [{ src: 'assets/small.png', sizes: '192x192' }] }));
    const result = spawnSync(process.execPath, ['host/apple/build.mjs', '--device', '--archive', resolve(scratch, 'out.ipa'), '--unsigned', app],
      { encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: '', EXACT_UPDATE_GENESIS: '', EXACT_UPDATE_RECEIPT: '', RUSTUP_TOOLCHAIN: 'stable', PATH: bin + delimiter + process.env.PATH } });
    assert.equal(result.status, 1, result.stderr);
    // Every refusal at once, the icon's in the words packaging would use.
    assert.match(result.stderr, /noicon: icons\[0\]: assets\/small\.png is 192×192 px, and the iOS icon needs at least 1024 px/);
    assert.match(result.stderr, /set EXACT_UPDATE_RECEIPT to its authenticated publisher receipt/);
    assert.equal(existsSync(log) ? readFileSync(log, 'utf8') : '', '', 'nothing was compiled');
  } finally { rmSync(scratch, { recursive: true, force: true }); }
});

test('the early refusals are the ones packaging makes', async () => {
  const { appleRefusals } = await import('../host/apple/assets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-refusals-'));
  try {
    const app = (manifest) => ({ dir, name: 'fixture', manifest });
    mkdirSync(resolve(dir, 'assets'));
    writeFileSync(resolve(dir, 'assets/icon.png'), encodePng({ width: 1024, height: 1024, data: new Uint8Array(1024 * 1024 * 4).fill(255) }));
    writeFileSync(resolve(dir, 'assets/wide.png'), encodePng({ width: 1024, height: 512, data: new Uint8Array(1024 * 512 * 4).fill(255) }));
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/icon.png' }] }), 'ios', { archive: true }), []);
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/wide.png' }] }), 'ios', { archive: true }).length, 1, 'the icon must be square');
    // A development build needs no icon; a distributed one does, and so do alternate icons.
    assert.deepEqual(appleRefusals(app({}), 'ios'), []);
    const archived = appleRefusals(app({}), 'ios', { archive: true });
    assert.deepEqual(archived, ["host/apple: fixture's distribution bundle requires an AppIcon; declare host.ios.icon or a square icon of at least 1024 px"]);
    const bundle = resolve(dir, 'Fixture.app'); mkdirSync(bundle);
    assert.throws(() => iosAssets(app({}), bundle, true, { catalog: true }), { message: archived[0] });
    const set = resolve(dir, 'modules/apple/Icons.xcassets/Alternate.appiconset');
    mkdirSync(set, { recursive: true });
    writeFileSync(resolve(set, 'Contents.json'), '{}');
    assert.deepEqual(appleRefusals(app({ alternate_icons: [{ name: 'Alternate', icons: [{ src: 'assets/wide.png' }] }] }), 'ios'), ["host/apple: fixture's alternate icons require a primary; declare host.ios.icon or a square icon of at least 1024 px"]);
    assert.deepEqual(appleRefusals(app({ host: { ios: { icon: 'Missing.icon' } } }), 'ios', { archive: true }), ['host.ios.icon: Missing.icon does not exist'], 'one reason, not the primary it leaves missing as well');
    // tvOS's icon is a 5:3 one; a Caltrain-shaped 8:3 icon is none, which only a distributed bundle refuses.
    writeFileSync(resolve(dir, 'assets/caltrain.png'), encodePng({ width: 320, height: 120, data: new Uint8Array(320 * 120 * 4).fill(255) }));
    writeFileSync(resolve(dir, 'assets/tv.png'), encodePng({ width: 640, height: 384, data: new Uint8Array(640 * 384 * 4).fill(255) }));
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/caltrain.png' }] }), 'tvos'), []);
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/caltrain.png' }] }), 'tvos', { archive: true }), ["host/apple: fixture's distribution bundle requires a tvOS app icon; declare a 5:3 icon of at least 1280×768 px, or brand assets in a catalog"]);
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/tv.png' }] }), 'tvos'), ['host/apple: fixture: icons[0]: assets/tv.png is 640×384 px, and the tvOS icon needs at least 1280×768 px; use a larger file']);
    for (const name of ['Brand', 'Other']) {
      mkdirSync(resolve(dir, `modules/apple/Icons.xcassets/${name}.brandassets`));
      writeFileSync(resolve(dir, `modules/apple/Icons.xcassets/${name}.brandassets/Contents.json`), '{}');
    }
    assert.deepEqual(appleRefusals(app({ icons: [{ src: 'assets/tv.png' }] }), 'tvos', { archive: true }), ["host/apple: fixture's catalogs hold several brand assets (Brand, Other); keep one, the tvOS app icon"]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// These cases run cargo (the filesystem tool, bakes, locks). A shell whose PATH
// omits rustup's bin directory still finds it there; without cargo, say so.
const cargoBin = resolve(process.env.CARGO_HOME ?? resolve(homedir(), '.cargo'), 'bin');
if (!(process.env.PATH ?? '').split(delimiter).includes(cargoBin)) process.env.PATH = `${process.env.PATH ?? ''}${delimiter}${cargoBin}`;
if (!Bun.which('cargo', { PATH: process.env.PATH })) throw new Error(`these tests need cargo: put it on PATH or in ${cargoBin}`);
// The fixtures name their apps; a caller's EXACT_APP_DIR would redirect every one.
delete process.env.EXACT_APP_DIR;

for (const [sdk, platform, ios, device, tv] of [
  ['macosx', 'MACOS', false, false, false],
  ['iphoneos', 'IOS', true, true, false],
  ['iphonesimulator', 'IOSSIMULATOR', true, false, false],
  ['appletvos', 'TVOS', true, true, true],
  ['appletvsimulator', 'TVOSSIMULATOR', true, false, true],
]) test(`app module deployment target follows minimumOS: ${sdk}`, () => {
  if (process.platform !== 'darwin') return;
  useXcode();
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-module-target-'));
  try {
    const source = resolve(dir, 'Module.swift'), dylib = resolve(dir, 'Module.dylib');
    for (const raised of [false, true]) {
      const minimum = raised ? '26.0' : ios ? '17.0' : '14.0';
      const app = { manifest: raised ? { host: { macos: { minimumOS: '26.0' }, ios: { minimumOS: '26.0' } } } : {} };
      writeFileSync(source, `@available(macOS ${minimum}, iOS ${minimum}, tvOS ${minimum}, *)\nfunc requiredAPI() -> Int { 26 }\npublic func moduleValue() -> Int { requiredAPI() }\n`);
      const built = spawnSync('xcrun', ['--sdk', sdk, 'swiftc', '-parse-as-library', '-emit-library', '-target', moduleTripleFor(app, ios, device, tv), source, '-o', dylib], { encoding: 'utf8' });
      assert.equal(built.status, 0, `${sdk} minimumOS ${minimum}: ${built.stderr}`);
      const load = spawnSync('xcrun', ['vtool', '-show-build', dylib], { encoding: 'utf8' });
      assert.equal(load.status, 0, load.stderr);
      assert.match(load.stdout, new RegExp(`platform ${platform}\\s`));
      assert.match(load.stdout, new RegExp(`minos ${minimum.replace('.', '\\.')}\\s`));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

test('iOS Hermes preflight selects the pinned digest and exact installer command', () => {
  const home = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-hermes-home-')));
  try {
    const env = { HOME: home };
    const simulator = hermesBundle('aarch64-apple-ios-sim', env);
    const intelSimulator = hermesBundle('x86_64-apple-ios', env);
    assert.equal(simulator.installed, false);
    assert.equal(simulator.root, intelSimulator.root, 'both simulator triples select the universal bundle');
    assert.equal(simulator.fix, `cargo run --manifest-path ${HERMES_INSTALLER} -- --target aarch64-apple-ios-sim`);
    // A build that finds it missing (a fresh HOME, a copied checkout) names this checkout's setup first, then the
    // installer's line for the bundle alone (LLP 1168.000 D4.5).
    const said = hermesRefusal(simulator, env), setup = `bun ${shellPath(resolve(import.meta.dir, 'exact.mjs'))} setup`;
    assert.ok(said.startsWith('the pinned Hermes bundle for aarch64-apple-ios-sim is not installed: '), said);
    assert.ok(said.includes(`\`${setup}\` installs it and the rest a native build needs`), said);
    assert.ok(said.indexOf(setup) < said.indexOf(simulator.fix) && said.endsWith(simulator.fix), said);
    // The tvOS device's bundle, which setup does not install, is named with its installer line alone.
    const tv = hermesBundle('aarch64-apple-tvos', env), tvSaid = hermesRefusal(tv, env);
    assert.ok(!tvSaid.includes(setup) && tvSaid.includes('exact setup does not install this one') && tvSaid.endsWith(tv.fix), tvSaid);
  } finally { rmSync(home, { recursive: true, force: true }); }
});

test('setup check uses the installer result and preserves its missing-bundle message', () => {
  const calls = [], missingMessage = 'Hermes bundle installation or check failed: install with cargo run --manifest-path installer -- --target aarch64-apple-darwin';
  const execute = (command, args, options) => {
    calls.push({command, args, options});
    return calls.length === 1
      ? {status: 1, stdout: 'Checking pinned Hermes bundles', stderr: missingMessage}
      : {status: 0, stdout: 'Verified every installed bundle', stderr: ''};
  };
  const env = {HOME:'/empty-cargo-home', CARGO_HOME:'/empty-cargo-home'};
  const missing = checkHermesBundles(env, execute, 'darwin', 'arm64');
  assert.equal(missing.ok, false);
  assert.ok(missing.message.includes(missingMessage));
  // The required check is the host bundle alone, locked and offline.
  assert.ok(calls[0].args.includes('--check'));
  assert.ok(calls[0].args.includes('--locked'));
  assert.ok(calls[0].args.includes('--offline'));
  assert.ok(!calls[0].args.includes('--target'), 'cross targets are separate, optional rows');
  assert.equal(calls[0].options.env.HERMES_LEAN_SYS_OFFLINE, '1');
  assert.doesNotMatch(missing.fix, /--check/);
  const installed = checkHermesBundles(env, execute, 'darwin', 'arm64');
  assert.equal(installed.ok, true);
  assert.match(installed.message, /Verified every installed bundle/);
});

test('each Apple destination checks its own Rust std and Hermes bundle, device included', () => {
  assert.deepEqual(appleCrossTargets('darwin', 'arm64'), [
    { target: 'aarch64-apple-ios-sim', destination: 'iOS Simulator' },
    { target: 'aarch64-apple-ios', destination: 'iOS device' },
    { target: 'aarch64-apple-tvos-sim', destination: 'tvOS Simulator' },
  ]);
  assert.equal(appleCrossTargets('darwin', 'x64')[0].target, 'x86_64-apple-ios');
  assert.deepEqual(appleCrossTargets('linux', 'x64'), [
    { target: 'aarch64-apple-ios-sim', destination: 'iOS Simulator' },
    { target: 'aarch64-apple-ios', destination: 'iOS device' },
  ]);
  assert.deepEqual(appleCrossTargets('win32', 'x64'), []);
  assert.deepEqual([false, true].map(sdk => appleSetupTargets('darwin', 'arm64', sdk)).concat([appleSetupTargets('linux', 'x64', true)]), [['aarch64-apple-ios-sim', 'aarch64-apple-tvos-sim'], ['aarch64-apple-ios-sim', 'aarch64-apple-ios', 'aarch64-apple-tvos-sim'], ['aarch64-apple-ios-sim', 'aarch64-apple-ios']]); // the device's with the iphoneos SDK
  // A first iOS build refuses, naming the command, before Cargo fails on a target the pinned toolchain lacks.
  assert.deepEqual(platformRowNames('ios', { os: 'darwin', cpu: 'arm64' }).slice(-2), ['Hermes bundle (aarch64-apple-ios-sim)', 'Rust aarch64-apple-ios-sim']);
  assert.deepEqual(platformRowNames('ios', { os: 'darwin', cpu: 'x64', device: true }).slice(-2), ['Hermes bundle (aarch64-apple-ios)', 'Rust aarch64-apple-ios']);
  const linux = platformRowNames('ios', { os: 'linux', cpu: 'x64' });
  assert.ok(linux.includes('Apple cross SDK')); assert.ok(!linux.includes('Xcode'));
  assert.ok(linux.includes('Hermes bundle (aarch64-apple-ios-sim)'));
  assert.ok(platformRowNames('ios', { os: 'linux', device: true }).includes('Hermes bundle (aarch64-apple-ios)'));
  const calls = [];
  const execute = (command, args) => { calls.push(args); return {status: 0, stdout: 'Verified', stderr: ''}; };
  checkHermesBundles({}, execute, 'darwin', 'arm64', ['aarch64-apple-ios']);
  assert.deepEqual(calls[0].slice(-3), ['--check', '--target', 'aarch64-apple-ios']);
  const install = checkHermesBundles({}, execute, 'darwin', 'arm64', ['aarch64-apple-ios']).fix;
  assert.match(install, /--locked/);
  assert.doesNotMatch(install, /--offline|--check/);
});

// The pinned Ibex release ships the Android bundle: setup's row asks the vendored resolver about it and names its
// installer, unless a bundle `hermes-android.mjs` installed takes its place.
test('the Android Hermes bundle is the pinned release\'s', () => {
  const calls = [];
  const execute = status => (command, args) => { calls.push(args); return { status, stdout: '', stderr: '' }; };
  assert.equal(androidHermes({}, execute(0), null).ok, true);
  assert.deepEqual(calls[0].slice(-3), ['--check', '--target', 'aarch64-linux-android']);
  const missing = androidHermes({}, execute(1), null);
  assert.equal(missing.ok, false);
  assert.match(missing.fix, /hermes-lean-sys-installer\/Cargo\.toml -- --target aarch64-linux-android$/);
  assert.equal(androidHermes({}, execute(1), '/built/from/ibex').ok, true);
  assert.equal(calls.length, 2);
});

// HERMES_LEAN_SYS_DIR names a host bundle, which has what an Android one has: the Android build looks for the pinned
// Android bundle without it, and names that bundle for the target only against such an override, since unnamed it is
// the one hermes-lean-sys checks against the pin.
test('a host Hermes override answers for no Android build', async () => {
  const { androidHermesDir } = await import('./agent-android.mjs');
  const home = mkdtempSync(resolve(tmpdir(), 'exact-hermes-android-')), host = resolve(home, 'host');
  const bundle = (root) => {
    mkdirSync(resolve(root, 'include'), { recursive: true }); mkdirSync(resolve(root, 'lib'), { recursive: true });
    for (const file of ['lib/libhermesvmlean_a.a', 'hermes-input-receipt.json']) writeFileSync(resolve(root, file), '');
  };
  try {
    bundle(host);
    const env = { HOME: home, HERMES_LEAN_SYS_DIR: host };
    assert.equal(androidHermesDir(env, null), null);
    const pinned = hermesBundle('aarch64-linux-android', { HOME: home }).root;
    bundle(pinned);
    assert.equal(androidHermesDir(env, null), pinned);
    assert.equal(androidHermesDir(env, '/built/from/ibex'), '/built/from/ibex');
    assert.equal(androidHermesDir({ ...env, HERMES_LEAN_SYS_DIR_aarch64_linux_android: '/named' }, '/built/from/ibex'), '/named');
  } finally { rmSync(home, { recursive: true, force: true }); }
});

test('bake receipts recognize the install-once Hermes cache and explicit installs', () => {
  const home = resolve(tmpdir(), 'exact-hermes-receipt-home');
  const receiptRoots = path => [...new Set(process.platform === 'win32' ? [path, toNamespacedPath(path)] : [path])];
  assert.deepEqual(hermesLeanSysRoots({ HOME: home }), receiptRoots(resolve(home, '.cargo/hermes-lean-sys')));
  const selected = resolve(home, 'selected engine');
  assert.deepEqual(hermesLeanSysRoots({ HERMES_LEAN_SYS_DIR: selected }), receiptRoots(selected));
  // A target's own install is a root beside the one the host's bundle comes from, under its real path too.
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-hermes-target-')), android = resolve(scratch, 'android');
  try {
    mkdirSync(resolve(scratch, 'bundle'));
    symlinkSync('bundle', android);
    assert.deepEqual(hermesLeanSysRoots({ HOME: home, HERMES_LEAN_SYS_DIR_aarch64_linux_android: android, HERMES_LEAN_SYS_DIR_x86_64_apple_ios: '' }),
      [...receiptRoots(resolve(home, '.cargo/hermes-lean-sys')), ...receiptRoots(android), ...receiptRoots(realpathSync.native(resolve(scratch, 'bundle')))]);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
});

// Real actool: separate compiles into the same bundle silently replace Assets.car.
test.skipIf(process.platform !== 'darwin')('iOS distribution assets retain the icon and both launch appearances', () => {
  useXcode();
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-ios-assets-'));
  try {
    writeFileSync(resolve(dir, 'icon.png'), encodePng({ width: 1024, height: 1024, data: new Uint8Array(1024 * 1024 * 4).fill(255) }));
    const bundle = resolve(dir, 'Fixture.app');
    mkdirSync(bundle);
    const app = { dir, name: 'fixture', manifest: { icons: [{ src: 'icon.png', sizes: '1024x1024' }], background_color: '#fff', color_scheme_dark: { background_color: '#123456' },
      host: { ios: { launchImage: { src: 'icon.png', width: 40 } } } } };
    const keys = iosAssets(app, bundle, true, { catalog: true });
    assert.equal(keys.CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName, 'AppIcon');
    const { UIColorName: colour, UIImageName: image } = keys.UILaunchScreen;
    assert.match(colour, /^ExactLaunch-[0-9a-f]{8}$/);
    assert.match(image, /^ExactLaunchImage-[0-9a-f]{8}$/, 'the picture the launch screen centres on its colour');
    assert.equal(keys.ExactLaunchImageSource, 'icon.png', 'an image of the picture decodes from the catalog');
    assert.equal(keys.ExactLaunchImageSHA256, launchImageInventory(app).sha256, 'only for the bytes the catalog was made from');
    const result = spawnSync('xcrun', ['assetutil', '--info', resolve(bundle, 'Assets.car')], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    const assets = JSON.parse(result.stdout);
    assert.ok(assets.some(asset => asset.Name === 'AppIcon'), 'Assets.car must retain AppIcon');
    assert.equal(assets.filter(asset => asset.Name === colour).length, 2);
    const launch = assets.filter(asset => asset.Name === image);
    assert.ok(launch.length >= 1, 'Assets.car holds the launch image');
    assert.ok(launch.every(asset => asset.PixelWidth === 40 * asset.Scale), `40 points wide at each scale: ${JSON.stringify(launch)}`);
    // The launch image is a binary input: packaging draws the bytes the bake
    // recorded, and refuses a picture replaced since, or one the receipt lacks.
    const baked = launchImageInventory(app);
    assert.equal(baked.sha256.length, 64);
    const again = resolve(dir, 'Again.app'); mkdirSync(again);
    assert.deepEqual(iosAssets(app, again, true, { expectedLaunchImage: baked }).UILaunchScreen, keys.UILaunchScreen, 'the same content, the same names');
    // iOS draws the launch screen it kept for unchanged `UILaunchScreen` keys (the euxy port's white launch):
    // another colour or picture is another name.
    const darker = { ...app, manifest: { ...app.manifest, background_color: '#08080a' } };
    assert.equal(iosAssets(darker, again, true).UILaunchScreen.UIImageName, image);
    assert.notEqual(iosAssets(darker, again, true).UILaunchScreen.UIColorName, colour);
    const wider = { ...app, manifest: { ...app.manifest, host: { ios: { launchImage: { src: 'icon.png', width: 41 } } } } };
    assert.notEqual(iosAssets(wider, again, true).UILaunchScreen.UIImageName, image);
    assert.throws(() => iosAssets(app, again, true, { expectedLaunchImage: null }), /launch image changed after the bake/);
    writeFileSync(resolve(dir, 'icon.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64'));
    assert.notEqual(launchImageInventory(app).sha256, baked.sha256);
    assert.throws(() => iosAssets(app, again, true, { expectedLaunchImage: baked }), /launch image changed after the bake/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60000);

test('device grants derive the plists, their translations and the release entitlements (LLP 1069.008)', async () => {
  const { readManifest } = await import('./app.mjs');
  // The bake's `reach` for `device.microphone purpose.mic` and
  // `device.speech-recognition purpose.speech`, with en and fr tables.
  const reach = { base: 'en', locales: ['en', 'fr'], rows: [], entitlements: ['com.apple.security.device.audio-input'],
    usage: { NSMicrophoneUsageDescription: { en: 'Records "takes".', fr: 'Enregistre.' }, NSSpeechRecognitionUsageDescription: { en: 'Transcribes.', fr: 'Transcrit.' } } };
  const app = { id: 'com.example.fixture', displayName: 'Fixture', manifest: { host: {} } };
  assert.equal(macReleaseEntitlements(null), null);
  assert.equal(macReleaseEntitlements({ reach: { ...reach, entitlements: [] } }), null);
  const entitled = macReleaseEntitlements({ reach });
  assert.deepEqual([...entitled.matchAll(/<key>([^<]+)<\/key><true\/>/g)].map((m) => m[1]), ['com.apple.security.device.audio-input']);
  for (const plist of [infoPlist(app, false, { reach }), macInfoPlist(app, { reach })]) {
    assert.match(plist, /<key>NSMicrophoneUsageDescription<\/key><string>Records "takes".<\/string>/);
    assert.match(plist, /<key>NSSpeechRecognitionUsageDescription<\/key><string>Transcribes.<\/string>/);
    assert.match(plist, /<key>CFBundleLocalizations<\/key><array><string>en<\/string><string>fr<\/string><\/array>/);
  }
  // No device grant, no usage key; the strings tables are still the bundle's localizations (#486).
  for (const plist of [infoPlist(app, false, { reach: { ...reach, usage: {} } }), macInfoPlist(app, { reach: { ...reach, usage: {} } })]) {
    assert.doesNotMatch(plist, /UsageDescription/);
    assert.match(plist, /<key>CFBundleDevelopmentRegion<\/key><string>en<\/string>/);
    assert.match(plist, /<key>CFBundleLocalizations<\/key><array><string>en<\/string><string>fr<\/string><\/array>/);
  }
  // No strings table, no localization.
  for (const plist of [infoPlist(app, false), macInfoPlist(app, { reach: { ...reach, usage: {}, base: null, locales: null } })]) assert.doesNotMatch(plist, /UsageDescription|CFBundleLocalizations|CFBundleDevelopmentRegion/);
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-usage-'));
  try {
    writeUsageStrings(reach, dir);
    const fr = readFileSync(resolve(dir, 'fr.lproj/InfoPlist.strings'), 'utf8');
    assert.match(fr, /<key>NSMicrophoneUsageDescription<\/key><string>Enregistre.<\/string>/);
    assert.ok(existsSync(resolve(dir, 'en.lproj/InfoPlist.strings')));
    if (process.platform === 'darwin') {
      writeFileSync(resolve(dir, 'entitlements.plist'), entitled);
      for (const file of ['entitlements.plist', 'fr.lproj/InfoPlist.strings']) assert.equal(spawnSync('plutil', ['-lint', resolve(dir, file)]).status, 0, file);
    }
    // The hand-written keys are gone, and the refusal names the grant form.
    for (const platform of ['ios', 'macos']) {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ app: { id: 'com.example.fixture', name: 'Fixture' }, host: { [platform]: { permissions: { NSMicrophoneUsageDescription: 'x' } } } }));
      assert.throws(() => readManifest(dir, 'fixture'), new RegExp(`host\\.${platform}\\.permissions: deleted \\(LLP 1069\\.008\\); declare the device .*device\\.microphone purpose\\.microphone`));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

test('`device.local-network` writes the Local Network prompt on both Apple hosts, over the dev client\'s default (LLP 1069.008 D2, D4)', () => {
  const reach = { base: 'en', locales: ['en', 'fr'], usage: { NSLocalNetworkUsageDescription: { en: 'Finds servers nearby.', fr: 'Trouve les serveurs.' } } };
  const app = (host) => ({ id: 'com.example.fixture', displayName: 'Fixture', manifest: { host } });
  const flat = (plist) => plist.replace(/>\s+</g, '><');
  const prompt = /<key>NSLocalNetworkUsageDescription<\/key><string>Finds servers nearby.<\/string>/;
  for (const plist of [macInfoPlist(app({}), { reach }), infoPlist(app({}), false, { reach })]) assert.match(plist, prompt);
  // The dev client's reach keeps its ATS key; its prompt gives way to the grant's.
  for (const localNetworking of [true, 'Reaches the dev server.']) {
    const ios = flat(infoPlist(app({ ios: { localNetworking } }), false, { reach }));
    assert.match(ios, prompt);
    assert.match(ios, /<key>NSAllowsLocalNetworking<\/key><true\/>/);
    assert.equal(ios.match(/NSLocalNetworkUsageDescription/g).length, 1);
  }
  assert.match(infoPlist(app({ ios: { localNetworking: true } })), /Connects to your dev server on the local network./);
  assert.doesNotMatch(macInfoPlist(app({ ios: { localNetworking: true } })), /NSLocalNetworkUsageDescription/);
});

test('`host.macos.oneTimeCodeAutofill: "marked"` keeps codes to marked fields; absent, the platform\'s default', async () => {
  const { readManifest } = await import('./app.mjs');
  const app = (host) => ({ id: 'com.example.fixture', displayName: 'Fixture', manifest: { host } });
  assert.match(macInfoPlist(app({ macos: { oneTimeCodeAutofill: 'marked' } })).replace(/>\s+</g, '><'), /<key>NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac<\/key><true\/>/);
  for (const plist of [macInfoPlist(app({})), infoPlist(app({ macos: { oneTimeCodeAutofill: 'marked' } }))]) assert.doesNotMatch(plist, /OneTimeCode/);
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-otc-'));
  try {
    const save = (value) => writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Fixture', app: { id: 'com.example.fixture', name: 'Fixture' }, host: { macos: { oneTimeCodeAutofill: value } } }));
    save('marked');
    assert.equal(readManifest(dir, 'fixture').host.macos.oneTimeCodeAutofill, 'marked');
    for (const bad of ['any', true]) { save(bad); assert.throws(() => readManifest(dir, 'fixture'), /oneTimeCodeAutofill/); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('`appTransportSecurity` writes ATS for web content only; absent, no key (#106)', async () => {
  const { readManifest } = await import('./app.mjs');
  const ats = { appTransportSecurity: { allowsArbitraryLoadsInWebContent: true } };
  const app = (host) => ({ id: 'com.example.fixture', displayName: 'Fixture', manifest: { host } });
  const flat = (plist) => plist.replace(/>\s+</g, '><');
  const web = /<key>NSAppTransportSecurity<\/key><dict><key>NSAllowsArbitraryLoadsInWebContent<\/key><true\/><\/dict>/;
  assert.match(flat(macInfoPlist(app({ macos: ats }))), web);
  assert.match(flat(infoPlist(app({ ios: ats }))), web);
  // Beside the dev client's local networking, one dictionary with both keys.
  assert.match(flat(infoPlist(app({ ios: { ...ats, localNetworking: true } }))), /<key>NSAppTransportSecurity<\/key><dict><key>NSAllowsArbitraryLoadsInWebContent<\/key><true\/><key>NSAllowsLocalNetworking<\/key><true\/><\/dict>/);
  assert.match(flat(infoPlist(app({ ios: { localNetworking: true } }))), /<key>NSAppTransportSecurity<\/key><dict><key>NSAllowsLocalNetworking<\/key><true\/><\/dict>/);
  // Absent or false, on tvOS (no WebKit), and one platform's field never reaches the other's plist.
  assert.doesNotMatch(infoPlist(app({ ios: ats }), false, { tv: true }), /NSAppTransportSecurity/);
  for (const plist of [macInfoPlist(app({})), macInfoPlist(app({ ios: ats })), infoPlist(app({ macos: ats })), macInfoPlist(app({ macos: { appTransportSecurity: { allowsArbitraryLoadsInWebContent: false } } }))]) assert.doesNotMatch(plist, /NSAppTransportSecurity/);
  // A typed field, not a pass-through: any other key fails the manifest.
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-ats-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'F', app: { id: 'com.example.f', name: 'F' }, host: { macos: { appTransportSecurity: { NSAllowsArbitraryLoads: true } } } }));
    assert.throws(() => readManifest(dir, 'f'), /host\.macos\.appTransportSecurity/);
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'F', app: { id: 'com.example.f', name: 'F' }, host: { macos: ats, ios: ats } }));
    assert.equal(readManifest(dir, 'f').host.macos.appTransportSecurity.allowsArbitraryLoadsInWebContent, true);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('`allowsArbitraryLoads` turns ATS off on macOS, iOS and tvOS, written alone so ATS does not ignore it', async () => {
  const { readManifest } = await import('./app.mjs');
  const app = (host) => ({ id: 'com.example.fixture', displayName: 'Fixture', manifest: { host } });
  const flat = (plist) => plist.replace(/>\s+</g, '><');
  const off = /<key>NSAppTransportSecurity<\/key><dict><key>NSAllowsArbitraryLoads<\/key><true\/><\/dict>/;
  const reach = { localNetworking: true }; // what a `net.fetch local-network` line derives
  const loads = { allowsArbitraryLoads: true };
  // Alone, beside the web-content key, and beside local networking from the manifest or a grant line: the one key.
  for (const ats of [loads, { ...loads, allowsArbitraryLoadsInWebContent: true }]) {
    for (const plist of [macInfoPlist(app({ macos: { appTransportSecurity: ats } })), macInfoPlist(app({ macos: { appTransportSecurity: ats } }), { reach })]) assert.match(flat(plist), off);
    for (const tv of [false, true]) {
      for (const [ios, built] of [[{ appTransportSecurity: ats }, {}], [{ appTransportSecurity: ats, localNetworking: true }, {}], [{ appTransportSecurity: ats }, { reach }]]) {
        assert.match(flat(infoPlist(app({ ios }), false, { tv, ...built })), off, JSON.stringify({ tv, ios, built }));
      }
    }
  }
  // The dev client's prompt is not ATS's and stays.
  assert.match(infoPlist(app({ ios: { appTransportSecurity: loads, localNetworking: true } })), /NSLocalNetworkUsageDescription/);
  // False is absent, and leaves the other keys as they were.
  assert.doesNotMatch(macInfoPlist(app({ macos: { appTransportSecurity: { allowsArbitraryLoads: false } } })), /NSAppTransportSecurity/);
  assert.match(flat(infoPlist(app({ ios: { appTransportSecurity: { allowsArbitraryLoads: false, allowsArbitraryLoadsInWebContent: true }, localNetworking: true } }))), /<key>NSAppTransportSecurity<\/key><dict><key>NSAllowsArbitraryLoadsInWebContent<\/key><true\/><key>NSAllowsLocalNetworking<\/key><true\/><\/dict>/);
  // One platform's field never reaches the other's plist.
  for (const plist of [macInfoPlist(app({ ios: { appTransportSecurity: loads } })), infoPlist(app({ macos: { appTransportSecurity: loads } }))]) assert.doesNotMatch(plist, /NSAppTransportSecurity/);
  // The manifest takes the key on both platforms, as a boolean.
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-ats-'));
  try {
    const save = (value) => writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'F', app: { id: 'com.example.f', name: 'F' }, host: { macos: { appTransportSecurity: { allowsArbitraryLoads: value } }, ios: { appTransportSecurity: { allowsArbitraryLoads: value } } } }));
    save(true);
    const host = readManifest(dir, 'f').host;
    assert.equal(host.macos.appTransportSecurity.allowsArbitraryLoads, true);
    assert.equal(host.ios.appTransportSecurity.allowsArbitraryLoads, true);
    save('yes');
    assert.throws(() => readManifest(dir, 'f'), /host\.macos\.appTransportSecurity\.allowsArbitraryLoads/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// A link's Copy Link and Share put a path in the app on it.
test("the app's declared origin bakes `ExactOrigin` on iOS and macOS, and no origin bakes none", () => {
  const app = (origin) => ({ id: 'com.example.fixture', displayName: 'Fixture', name: 'fixture', origin, manifest: { host: {} } });
  for (const plist of [infoPlist(app('https://example.com/'), false), macInfoPlist(app('https://example.com/'))]) {
    assert.match(plist, /<key>ExactOrigin<\/key><string>https:\/\/example\.com<\/string>/);
  }
  assert.doesNotMatch(infoPlist(app(undefined), false), /ExactOrigin/);
});

test('a manifest `start_url` other than the root bakes `ExactStartURL` on iOS and macOS (W3C App Manifest)', () => {
  const app = (manifest) => ({ id: 'com.example.fixture', displayName: 'Fixture', name: 'fixture', manifest: { host: {}, ...manifest } });
  for (const plist of [infoPlist(app({ start_url: '/today' }), false), macInfoPlist(app({ start_url: '/today' }))]) {
    assert.match(plist, /<key>ExactStartURL<\/key><string>\/today<\/string>/);
  }
  // Resolved against the manifest's URL, as `deploy.mjs` resolves it for the web.
  for (const [start_url, want] of [['today', '/today'], ['./today', '/today'], ['/today?tab=2', '/today?tab=2']]) {
    assert.ok(infoPlist(app({ start_url }), false).includes(`<key>ExactStartURL</key><string>${want}</string>`), start_url);
  }
  for (const start_url of [undefined, '', '/', './', '//elsewhere/today', 'https://example.com/today']) {
    assert.doesNotMatch(infoPlist(app({ start_url }), false), /ExactStartURL/, String(start_url));
  }
  // On the app's declared origin an absolute or scheme-relative URL is a place in the app; on another, none.
  const at = (start_url) => infoPlist({ ...app({ start_url }), origin: 'https://example.com' }, false);
  for (const start_url of ['https://example.com/today', '//example.com/today', '/today']) {
    assert.ok(at(start_url).includes('<key>ExactStartURL</key><string>/today</string>'), start_url);
  }
  for (const start_url of ['https://elsewhere.com/today', 'http://example.com/today', 'https://example.com/']) {
    assert.doesNotMatch(at(start_url), /ExactStartURL/, start_url);
  }
});

test('`userInterfaceStyle` writes UIUserInterfaceStyle on iOS and tvOS and ExactUserInterfaceStyle on macOS; `automatic` writes neither', () => {
  const app = (manifest) => ({ id: 'com.example.fixture', displayName: 'Fixture', name: 'fixture', manifest: { host: {}, ...manifest } });
  for (const [style, ui] of [['dark', 'Dark'], ['light', 'Light']]) {
    for (const plist of [infoPlist(app({ userInterfaceStyle: style }), false), infoPlist(app({ userInterfaceStyle: style }), false, { tv: true })]) {
      assert.ok(plist.includes(`<key>UIUserInterfaceStyle</key><string>${ui}</string>`), style);
      assert.doesNotMatch(plist, /ExactUserInterfaceStyle/);
    }
    const mac = macInfoPlist(app({ userInterfaceStyle: style }));
    assert.ok(mac.includes(`<key>ExactUserInterfaceStyle</key><string>${style}</string>`), style);
    assert.doesNotMatch(mac, /UIUserInterfaceStyle|NSRequiresAquaSystemAppearance/);
  }
  for (const manifest of [{}, { userInterfaceStyle: 'automatic' }]) {
    for (const plist of [infoPlist(app(manifest), false), macInfoPlist(app(manifest))]) assert.doesNotMatch(plist, /UserInterfaceStyle/);
  }
});

test('host.macos.layoutDirection writes ExactLayoutDirection only for a Mac rtl request', () => {
  const app = (manifest) => ({ id: 'com.example.fixture', displayName: 'Fixture', name: 'fixture', manifest });
  const rtl = app({ host: { macos: { layoutDirection: 'rtl' } } });
  assert.match(macInfoPlist(rtl), /<key>ExactLayoutDirection<\/key><string>rtl<\/string>/);
  for (const plist of [infoPlist(rtl, false), infoPlist(rtl, false, { tv: true })])
    assert.doesNotMatch(plist, /ExactLayoutDirection/);
  for (const manifest of [{}, { host: {} }, { host: { macos: {} } }, { host: { macos: { layoutDirection: 'auto' } } }, { dir: 'rtl' }]) {
    assert.doesNotMatch(macInfoPlist(app(manifest)), /ExactLayoutDirection/);
  }
});

test('the launch handler bakes `ExactLaunchMode` with or without documents (LLP 1069.010 D4)', async () => {
  const { readManifest } = await import('./app.mjs');
  const app = (manifest) => ({ id: 'com.example.fixture', displayName: 'Fixture', name: 'fixture', manifest: { host: {}, ...manifest } });
  // An app that opens nothing still gets File ▸ New Window from `navigate-new`.
  const windows = macInfoPlist(app({ launch_handler: { client_mode: 'navigate-new' } }));
  assert.match(windows, /<key>ExactLaunchMode<\/key><string>navigate-new<\/string>/);
  assert.doesNotMatch(windows, /CFBundleDocumentTypes/);
  // With documents, both keys; the W3C list's first mode after `auto` wins.
  const documents = macInfoPlist(app({ file_handlers: [{ action: '/', accept: { 'text/markdown': ['.md'] } }], launch_handler: { client_mode: ['auto', 'navigate-new'] } }));
  assert.match(documents, /<key>CFBundleDocumentTypes<\/key>/);
  assert.match(documents, /<key>ExactLaunchMode<\/key><string>navigate-new<\/string>/);
  // No launch handler: the mode is still written, as the host's default `navigate-existing`; no document types.
  const plain = macInfoPlist(app({}));
  assert.match(plain, /<key>ExactLaunchMode<\/key><string>navigate-existing<\/string>/);
  assert.doesNotMatch(plain, /CFBundleDocumentTypes/);
  // The common document and image types each name their system type (ledger
  // diary F9: CSV); only Markdown, which iOS does not declare, is imported.
  const common = { 'text/plain': 'public.plain-text', 'application/json': 'public.json', 'text/csv': 'public.comma-separated-values-text', 'text/tab-separated-values': 'public.tab-separated-values-text', 'text/markdown': 'net.daringfireball.markdown', 'text/html': 'public.html', 'application/pdf': 'com.adobe.pdf', 'image/png': 'public.png', 'image/jpeg': 'public.jpeg', 'image/gif': 'com.compuserve.gif', 'image/webp': 'org.webmproject.webp', 'image/svg+xml': 'public.svg-image', 'application/zip': 'public.zip-archive' };
  const every = app({ file_handlers: [{ action: '/', accept: Object.fromEntries(Object.keys(common).map(m => [m, []])) }] });
  assert.deepEqual(documentTypes(every)[0].LSItemContentTypes, Object.values(common));
  assert.deepEqual(importedTypes(every).map(t => t.UTTypeIdentifier), ['net.daringfireball.markdown']);
  // An unmapped type is refused when any build reads the manifest, the
  // web's included (files diary F12); IANA's generic binary is mapped.
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-types-'));
  try {
    const write = (accept) => writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Types', app: { id: 'com.example.types', name: 'Types' }, file_handlers: [{ action: '/', accept }] }));
    write({ 'audio/flac': ['.flac'] });
    assert.throws(() => readManifest(dir, 'types'), /audio\/flac names no type the Apple hosts map/);
    write({ 'application/octet-stream': ['.bin', '.dat'] });
    assert.deepEqual(documentTypes(app(readManifest(dir, 'types')))[0].LSItemContentTypes, ['public.data']);
    // An app's own format (studio diary R13): a vendor or `x-` type is
    // exported as the app's, its editor and owner, beside the system types
    // it only views; `+json` makes it JSON. It must name its extension.
    write({ 'application/x-studio-board+json': ['.board'], 'application/json': ['.json'] });
    const own = { ...app(readManifest(dir, 'types')), id: 'com.example.types' };
    assert.deepEqual(documentTypes(own).map(t => [t.LSItemContentTypes, t.CFBundleTypeRole, t.LSHandlerRank, t.CFBundleTypeExtensions]),
      [[['com.example.types.studio-board'], 'Editor', 'Owner', ['board']], [['public.json'], 'Viewer', 'Alternate', ['json']]]);
    assert.deepEqual(exportedTypes(own), [{ UTTypeIdentifier: 'com.example.types.studio-board', UTTypeDescription: 'application/x-studio-board+json',
      UTTypeConformsTo: ['public.json', 'public.content'], UTTypeTagSpecification: { 'public.filename-extension': ['board'], 'public.mime-type': ['application/x-studio-board+json'] } }]);
    assert.match(macInfoPlist(own), /<key>UTExportedTypeDeclarations<\/key>/);
    write({ 'application/vnd.example.sheet': [] });
    assert.throws(() => readManifest(dir, 'types'), /application\/vnd\.example\.sheet, the app's own type, names no extension/);
    // So are a launch colour iOS cannot draw and an icon's missing file.
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Types', app: { id: 'com.example.types', name: 'Types' }, background_color: 'white', icons: [{ src: 'assets/icon.png', sizes: '1024x1024' }] }));
    assert.throws(() => readManifest(dir, 'types'), /background_color: "white" does not match/);
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Types', app: { id: 'com.example.types', name: 'Types' }, background_color: '#fff', icons: [{ src: 'assets/icon.png', sizes: '1024x1024' }] }));
    assert.throws(() => readManifest(dir, 'types'), /icons\[0\]\.src: assets\/icon\.png does not exist/);
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Types', app: { id: 'com.example.types', name: 'Types' }, host: { ios: { launchImage: { src: 'splash.png', width: 276 } } } }));
    assert.throws(() => readManifest(dir, 'types'), /host\.ios\.launchImage: splash\.png, the launch screen's picture, does not exist/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('an Apple app records the SDK it is built with unless its manifest keeps the design before 26', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-design-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Design', app: { id: 'com.example.design', name: 'Design' }, host: { macos: { minimumOS: '14.0', designRequiresCompatibility: true }, ios: { designRequiresCompatibility: true } } }));
    const manifest = readManifest(dir, 'design');
    const app = (host) => ({ id: 'com.example.design', manifest: { host } });
    assert.equal(designCompatible({ id: 'com.example.design', manifest }, 'macos'), true, 'the manifest field is read');
    assert.equal(designCompatible({ id: 'com.example.design', manifest }, 'ios'), true);
    assert.equal(designCompatible(app({ macos: { minimumOS: '14.0' } }), 'macos'), false, 'absent: the SDK the app is built with');
    assert.equal(designCompatible(app({ macos: { designRequiresCompatibility: true } }), 'ios'), false, 'per platform');
    assert.deepEqual(COMPATIBLE_SDK, { ios: '18.0', macos: '15.0' }, 'the last SDKs before the 26 design');
    // An app that needs 26 has no earlier design to keep.
    assert.throws(() => designCompatible(app({ macos: { minimumOS: '26.0', designRequiresCompatibility: true } }), 'macos'), /no earlier design/);
    assert.throws(() => designCompatible(app({ ios: { minimumOS: '26.0', designRequiresCompatibility: true } }), 'ios'), /no earlier design/);
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Design', app: { id: 'com.example.design', name: 'Design' }, host: { macos: { designRequiresCompatibility: 'yes' } } }));
    assert.throws(() => readManifest(dir, 'design'), /designRequiresCompatibility/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('simulator signing gives each app and embedded host a distinct Keychain identity', async () => {
  const {entitlements} = await import('../host/apple/build.mjs');
  const app = {id:'com.exact.test',manifest:{host:{ios:{}}}};
  const simulator = {simulator:true};
  const sim = entitlements(app, null, true, null, simulator), host = entitlements({...app,id:app.id+'.host'}, null, true, null, simulator);
  // A Team ID's ten characters before the id (LLP 1069.008.000 D3), the bare id it had kept as a Keychain group.
  assert.match(sim, /<key>application-identifier<\/key><string>SIMULATORX.com.exact.test<\/string>/);
  assert.match(sim, /<key>keychain-access-groups<\/key><array><string>SIMULATORX.com.exact.test<\/string><string>com.exact.test<\/string><\/array>/);
  assert.match(host, /<key>application-identifier<\/key><string>SIMULATORX.com.exact.test.host<\/string>/);
  assert.doesNotMatch(sim, /com.apple.developer.team-identifier/);
  const device = entitlements(app, 'TEAM', false);
  assert.match(device, /TEAM.com.exact.test/);
  assert.doesNotMatch(device, /keychain-access-groups|SIMULATORX/);
  assert.match(device, /<key>get-task-allow<\/key><false\/>/);
});

test('an App Clip is its parent\'s app under a second identity: NSAppClip, the parent identifier and appclips: domains (LLP 1126 D12)', async () => {
  const { appClip, entitlements, infoPlist } = await import('../host/apple/build.mjs');
  const flat = (s) => s.replace(/\s+/g, '');
  const base = { id: 'com.exact.test', displayName: 'Test', manifest: { host: { ios: { associatedDomains: ['applinks:exact.test', 'webcredentials:exact.test'], urlSchemes: ['exacttest'] } } } };
  assert.equal(appClip(base), null);
  const app = { ...base, manifest: { host: { ios: { ...base.manifest.host.ios, appClip: {} } } } };
  assert.deepEqual(appClip(app), { id: 'com.exact.test.Clip', name: 'Test', executable: 'Test' });
  assert.deepEqual(appClip({ ...app, manifest: { host: { ios: { appClip: { id: 'com.exact.clip', name: 'Test: Clip' } } } } }), { id: 'com.exact.clip', name: 'Test: Clip', executable: 'Test- Clip' });
  const clip = appClip(app);
  // The clip's plist: its own id and name, NSAppClip, no URL scheme and no dev link; the parent's keeps both.
  const plist = flat(infoPlist(app, false, { id: clip.id, name: clip.name, executable: clip.executable, clip: true, development: { scheme: 'exact-dev', origins: ['http://localhost:4000'], token: 'a'.repeat(64) } }));
  assert.match(plist, /<key>CFBundleIdentifier<\/key><string>com.exact.test.Clip<\/string>/);
  assert.match(plist, /<key>CFBundleExecutable<\/key><string>Test<\/string>/);
  assert.match(plist, /<key>NSAppClip<\/key><dict><key>NSAppClipRequestEphemeralUserNotification<\/key><false\/><key>NSAppClipRequestLocationConfirmation<\/key><false\/><\/dict>/);
  assert.doesNotMatch(plist, /CFBundleURLTypes|ExactDevelopmentURLScheme/);
  assert.match(flat(infoPlist(app, false, { development: { scheme: 'exact-dev', origins: [], token: '' } })), /<key>CFBundleURLSchemes<\/key><array><string>exacttest<\/string><string>exact-dev<\/string><\/array>/);
  assert.doesNotMatch(infoPlist(app, false), /NSAppClip/);
  // Entitlements: the clip signs its parent's identifier and each applinks: host as appclips:, in place of the
  // applinks:; the parent lists the appclips: beside its applinks:. A simulator build prefixes both as the app's.
  const sim = flat(entitlements({ ...app, id: clip.id, clipParent: app.id }, null, true, null, { simulator: true }));
  assert.match(sim, /<key>application-identifier<\/key><string>SIMULATORX.com.exact.test.Clip<\/string>/);
  assert.match(sim, /<key>com.apple.developer.parent-application-identifiers<\/key><array><string>SIMULATORX.com.exact.test<\/string><\/array>/);
  assert.match(sim, /<key>com.apple.developer.associated-domains<\/key><array><string>webcredentials:exact.test<\/string><string>appclips:exact.test<\/string><\/array>/);
  const device = flat(entitlements({ ...app, id: clip.id, clipParent: app.id }, 'TEAM', true, null, { prefix: 'PREFIX' }));
  assert.match(device, /<key>application-identifier<\/key><string>PREFIX.com.exact.test.Clip<\/string>/);
  assert.match(device, /<key>com.apple.developer.parent-application-identifiers<\/key><array><string>PREFIX.com.exact.test<\/string><\/array>/);
  const parent = flat(entitlements(app, 'TEAM', true));
  assert.match(parent, /<key>com.apple.developer.associated-domains<\/key><array><string>applinks:exact.test<\/string><string>webcredentials:exact.test<\/string><string>appclips:exact.test<\/string><\/array>/);
  assert.doesNotMatch(parent, /parent-application-identifiers/);
  assert.doesNotMatch(flat(entitlements(base, 'TEAM', true)), /appclips:/);
  // handle_links' applinks: becomes the clip's appclips: too; a tvOS build of the app has neither, and a wildcard
  // gives no appclips: (LLP 1038 D8).
  const origin = { ...app, origin: 'https://exact.test', manifest: { handle_links: 'preferred', app: { id: app.id, origin: 'https://exact.test' }, host: { ios: { appClip: {} } } } };
  assert.match(flat(entitlements(origin, 'TEAM', true)), /<array><string>applinks:exact.test<\/string><string>appclips:exact.test<\/string><\/array>/);
  assert.match(flat(entitlements({ ...origin, id: clip.id, clipParent: app.id }, 'TEAM', true)), /<array><string>appclips:exact.test<\/string><\/array>/);
  assert.doesNotMatch(entitlements({ ...origin, widgetTV: true }, 'TEAM', true), /applinks:|appclips:/);
  const wildcard = { ...app, manifest: { host: { ios: { associatedDomains: ['applinks:*.exact.test'], appClip: {} } } } };
  assert.match(flat(entitlements(wildcard, 'TEAM', true)), /<array><string>applinks:\*.exact.test<\/string><\/array>/);
  // The origin's association files: scripts/links.test.mjs.
  // With widgets, the clip shares the parent's App Group and Keychain group, and takes no push environment.
  const entries = { ...app, manifest: { ...app.manifest, live_activities: [{ kind: 'departure', push: true }] } };
  const grouped = flat(entitlements({ ...entries, id: clip.id, clipParent: app.id }, 'TEAM', true, null, { prefix: 'PREFIX' }));
  assert.match(grouped, /<key>com.apple.security.application-groups<\/key><array><string>group.com.exact.test<\/string><\/array>/);
  assert.match(grouped, /<key>keychain-access-groups<\/key><array><string>PREFIX.com.exact.test<\/string><\/array>/);
  assert.doesNotMatch(grouped, /aps-environment/);
});

test.skipIf(!packagingTools)('simulator App Clips embed their own entitlements and preserve the parent executable', async () => {
  useXcode();
  const { createHash } = await import('node:crypto');
  const { assembleIOS } = await import('../host/apple/bundle.mjs');
  const { appClip, copyAppleGpuProducts } = await import('../host/apple/build.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-clip-entitlements-'));
  const run = (command, args) => {
    const result = spawnSync(command, args, { encoding: 'utf8' });
    assert.equal(result.status, 0, `${command}: ${result.stderr}`);
    return result;
  };
  const embedded = (binary) => {
    const bytes = readFileSync(binary), name = (at) => bytes.toString('utf8', at, at + 16).replace(/\0.*$/, '');
    assert.equal(bytes.readUInt32LE(0), 0xfeedfacf);
    for (let i = 0, command = 32; i < bytes.readUInt32LE(16); i++) {
      if (bytes.readUInt32LE(command) === 0x19) {
        for (let j = 0, section = command + 72; j < bytes.readUInt32LE(command + 64); j++, section += 80) {
          if (name(section) !== '__entitlements' || name(section + 16) !== '__TEXT') continue;
          const start = bytes.readUInt32LE(section + 48), size = Number(bytes.readBigUInt64LE(section + 40));
          const plist = resolve(dir, 'read.plist');
          writeFileSync(plist, bytes.subarray(start, start + size));
          return JSON.parse(run('plutil', ['-convert', 'json', '-o', '-', plist]).stdout);
        }
      }
      command += bytes.readUInt32LE(command + 4);
    }
    assert.fail(`${binary} has no __TEXT,__entitlements section`);
  };
  try {
    const app = { dir, id: 'com.exact.cliptest', name: 'Clip test', displayName: 'ExactClip', manifest: {
      share_target: {}, host: { ios: { appClip: { name: 'ExactClip' }, associatedDomains: ['applinks:clip.test', 'webcredentials:clip.test'] } },
    } };
    const clip = appClip(app), reach = { entitlements: ['aps-environment', 'com.apple.developer.healthkit'] };
    const bin = resolve(dir, 'ExactClip'), clipBin = resolve(dir, 'app-clip', clip.executable);
    mkdirSync(resolve(dir, 'app-clip'));
    const source = resolve(dir, 'main.c');
    writeFileSync(source, 'int main(void) { return 0; }\n');
    for (const [binary, owner] of [[bin, app], [clipBin, { ...app, id: clip.id, clipParent: app.id }]]) {
      const ent = `${binary}.plist`;
      writeFileSync(ent, entitlements(owner, null, true, reach, { simulator: true }));
      run('xcrun', ['--sdk', 'iphonesimulator', 'clang', '-target', 'arm64-apple-ios17.0-simulator', source, '-Wl,-sectcreate,__TEXT,__entitlements,' + ent, '-o', binary]);
    }
    const before = readFileSync(bin), plan = Buffer.from('fixture');
    const compat = { embedded: { plan: { sha256: createHash('sha256').update(plan).digest('hex'), bytes: plan.length }, assets: [] } };
    const bundle = resolve(dir, 'ExactClip.app');
    assembleIOS({ app, paths: { bundle, executable: 'ExactClip', capture: dir }, binDir: dir, bin, clipBin,
      device: false, triple: 'arm64-apple-ios17.0-simulator', sdk: run('xcrun', ['--sdk', 'iphonesimulator', '--show-sdk-path']).stdout.trim(),
      appleReach: reach, bakedCompat: compat, bakedPlan: plan, buildReceipt: { binary: { metadata: {} }, graph: { extensions: {}, contractSources: [] } },
      libDir: dir, gpuArtifacts: [], looseArms: [], serviceDylibs: [], args: [], unsigned: true, sha1: '-', linkRoot: dir,
    }, { runApple: run, infoPlist, copyAppleStaticTrees() {}, writeUsageStrings() {}, assertAppleIdentity() {},
      receipt: () => '{}', copyAppleGpuProducts, entitlements, appClip });
    const parent = embedded(resolve(bundle, 'ExactClip'));
    const child = embedded(resolve(bundle, 'AppClips/ExactClip.app/ExactClip'));
    assert.equal(child['application-identifier'], 'SIMULATORX.com.exact.cliptest.Clip');
    assert.deepEqual(child['com.apple.developer.parent-application-identifiers'], ['SIMULATORX.com.exact.cliptest']);
    assert.deepEqual(child['keychain-access-groups'], ['SIMULATORX.com.exact.cliptest.Clip', 'com.exact.cliptest.Clip']);
    assert.deepEqual(child['com.apple.developer.associated-domains'], ['webcredentials:clip.test', 'appclips:clip.test']);
    assert.equal(child['aps-environment'], undefined);
    assert.equal(child['com.apple.security.application-groups'], undefined);
    assert.equal(child['com.apple.developer.healthkit'], true);
    assert.equal(parent['application-identifier'], 'SIMULATORX.com.exact.cliptest');
    assert.equal(parent['aps-environment'], 'development');
    assert.deepEqual(parent['com.apple.security.application-groups'], ['group.com.exact.cliptest']);
    assert.deepEqual(parent['com.apple.developer.associated-domains'], ['applinks:clip.test', 'webcredentials:clip.test', 'appclips:clip.test']);
    assert.equal(parent['com.apple.developer.parent-application-identifiers'], undefined);
    assert.deepEqual(readFileSync(bin), before);
    run('codesign', ['--verify', '--deep', '--strict', bundle]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

test('widgets share the owner Keychain groups and leave the host sample outside the group', async () => {
  const {entitlements, infoPlist} = await import('../host/apple/build.mjs');
  const app = {id:'com.exact.test',displayName:'Test',manifest:{widgets:[{kind:'next-trains',families:['systemSmall'],configuration:{title:'Trains',parameters:[{name:'station',title:'Station',type:'entity',entity:'station'}]}}],host:{ios:{}}}};
  for (const target of [app, {...app,id:app.id+'.widgets',widgetAppId:app.id}]) {
    const ent = entitlements(target,null,true,null,{simulator:true});
    assert.match(ent, /<key>keychain-access-groups<\/key><array><string>SIMULATORX.com.exact.test<\/string><string>com.exact.test<\/string><\/array>/);
    assert.match(ent, /group.com.exact.test/);
  }
  const host = entitlements({...app,id:app.id+'.host',widgetHost:true},null,true,null,{simulator:true});
  assert.doesNotMatch(host, /application-groups/);
  assert.match(host, /SIMULATORX.com.exact.test.host/);
  assert.doesNotMatch(infoPlist(app,false,{id:app.id+'.host',executable:'ExactHostIOS'}), /ExactAppGroup|ExactAppIdentifier|ExactWidgetKinds/);
  assert.match(infoPlist(app,false,{executable:'Test'}), /ExactAppGroup[^]*<key>ExactWidgetEntities<\/key><array><string>station<\/string><\/array>\s*<key>ExactWidgetParameters<\/key><dict>\s*<key>next-trains<\/key><dict>\s*<key>names<\/key><array><string>station<\/string><\/array>\s*<key>digest<\/key><string>[0-9a-f]{16}<\/string>\s*<\/dict>\s*<\/dict>/, 'the app publishes the kinds its widgets offer, and knows the rows a placement record must be written for');
  assert.doesNotMatch(infoPlist(app,false,{executable:'Test'}), /NSSupportsLiveActivities/);
  assert.doesNotMatch(entitlements(app,null,true,null,{simulator:true}), /aps-environment/);
});

test('Live Activities alone gate the group, the Keychain group and the plist keys, and a pushed one signs aps-environment (LLP 1126.001 WP13)', async () => {
  const {entitlements, infoPlist} = await import('../host/apple/build.mjs');
  const {hasEntries} = await import('../host/apple/widgets.mjs');
  const app = {id:'com.exact.test',displayName:'Test',manifest:{live_activities:[{kind:'departure',push:true},{kind:'alert',frequent:true}],host:{ios:{}}}};
  assert.ok(hasEntries(app) && !hasEntries({manifest:{}}) && hasEntries({manifest:{widgets:[{kind:'w',families:['systemSmall']}]}}));
  const plist = infoPlist(app,false,{executable:'Test'});
  assert.match(plist, /<key>ExactWidgetKinds<\/key><array><\/array>/, 'the app is the group store\'s writer with no widget kind');
  assert.match(plist, /<key>NSSupportsLiveActivities<\/key><true\/>/);
  assert.match(plist, /<key>NSSupportsLiveActivitiesFrequentUpdates<\/key><true\/>/);
  assert.doesNotMatch(infoPlist({...app,manifest:{...app.manifest,live_activities:[{kind:'departure'}]}},false,{executable:'Test'}), /FrequentUpdates/);
  assert.doesNotMatch(infoPlist(app,false,{executable:'Test',tv:true}), /NSSupportsLiveActivities|ExactAppGroup/);
  const sim = entitlements(app,null,true,null,{simulator:true});
  assert.match(sim, /group.com.exact.test/);
  assert.match(sim, /<key>aps-environment<\/key><string>development<\/string>/);
  assert.match(entitlements(app,'TEAM',false), /<key>aps-environment<\/key><string>production<\/string>/, 'a distribution profile signs production');
  assert.doesNotMatch(entitlements({...app,id:app.id+'.widgets',widgetAppId:app.id},'TEAM',true), /aps-environment/, 'the extension reads no token');
  assert.doesNotMatch(entitlements({...app,manifest:{...app.manifest,live_activities:[{kind:'departure'}]}},'TEAM',true), /aps-environment/);
});

test('a device build with entries takes the app\'s and the extension\'s profiles that grant the shared groups, or names what each close profile lacked or failed (LLP 1126.001 WP13)', async () => {
  const {entryProfiles} = await import('../host/apple/widgets.mjs');
  const app = {id:'com.exact.test',manifest:{live_activities:[{kind:'departure',push:true}],host:{ios:{}}}};
  const day = 8.64e7;
  // A decoded profile as devices.mjs reads one; the real predicates (`profileMisfit`, `profilesFor`) judge it. The
  // Keychain grant is the one group both sign, `TEAM.com.exact.test`, here without the team wildcard.
  const make = (name, appId, extra = {}) => {
    const p = {path:`/p/${name}`, name, team:'TEAM', prefix:'TEAM', appId, devices:['PHONE'], dev:true, expires:new Date(Date.now()+day), entitlements:['application-identifier','get-task-allow','keychain-access-groups'], groups:[], keychain:['TEAM.com.exact.test','com.apple.token'], aps:null, enterprise:false, ...extra};
    p.method ??= p.dev ? 'development' : p.devices.length ? 'adhoc' : p.enterprise ? 'enterprise' : 'appstore';
    return p;
  };
  const wildcard = make('Team wildcard', 'TEAM.*', {keychain:['TEAM.*','com.apple.token']}), appOnly = make('App', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'development'});
  const extension = make('Extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test']});
  const pair = entryProfiles({app, udid:'PHONE', installed:[wildcard, appOnly, extension], named:null});
  assert.equal(pair.app.name, 'App'); assert.equal(pair.extension.name, 'Extension');
  const otherTeam = [appOnly, extension].map(p => ({ ...p, team:'OTHER', expires:new Date(Date.now()+2*day) }));
  assert.equal(entryProfiles({app, udid:'PHONE', installed:[...otherTeam, appOnly, extension], named:null, team:'TEAM'}).app, appOnly);
  assert.equal(entryProfiles({app, udid:'PHONE', installed:[...otherTeam, appOnly, extension], named:otherTeam[0], team:'TEAM'}).app, otherTeam[0]);
  assert.throws(() => entryProfiles({app, udid:'PHONE', phoneName:'Fixture iPhone', installed:otherTeam, named:null, team:'TEAM'}), /team TEAM \(DEVELOPMENT_TEAM\) covers com.exact.test on this phone \(Fixture iPhone, PHONE\).*Automatically manage signing.*unset DEVELOPMENT_TEAM/);
  const refusal = (installed, options = {}) => { try { entryProfiles({app, udid:'PHONE', installed, named:null, ...options}); } catch (e) { return e.message; } assert.fail('refused'); };
  const wildcardOnly = refusal([wildcard]);
  assert.match(wildcardOnly, /com.exact.test: "Team wildcard" covers it but none grants the App Group group.com.exact.test, aps-environment \(development on a development profile/);
  assert.match(wildcardOnly, /com.exact.test.widgets: "Team wildcard" covers it but none grants the App Group group.com.exact.test\n/);
  assert.match(wildcardOnly, /register the App ID com.exact.test with App Groups \(group.com.exact.test\) and Push Notifications, and register the App ID com.exact.test.widgets with App Groups \(group.com.exact.test\); then make one development profile for each App ID that includes this phone/);
  assert.match(refusal([appOnly]), /com.exact.test: provisioned\n  com.exact.test.widgets: no profile covers it\nIn the Apple Developer portal, register the App ID com.exact.test.widgets with App Groups \(group.com.exact.test\) and Keychain Sharing \(the group TEAM.com.exact.test, or the team's TEAM.\*\); then make one development profile for each App ID that includes this phone/);
  // The grants: the push environment agrees with the method; HealthKit is the app's alone; the Keychain group is
  // the one both sign (the extension's own App ID's group is no grant of it), or the team wildcard.
  assert.match(refusal([make('App', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production'}), extension]), /"App" covers it but none grants aps-environment/);
  assert.match(refusal([appOnly, extension], {required:['com.apple.developer.healthkit']}), /com.exact.test: "App" covers it but none grants com.apple.developer.healthkit\n  com.exact.test.widgets: provisioned/);
  // device.push with no activity that takes pushes (LLP 1133.004 §9 P2): the profile's environment must be the one
  // the build signs under it, as for an activity, not merely present; both directions.
  const quiet = {...app, manifest:{...app.manifest, live_activities:[{kind:'departure'}]}};
  const pushRequired = {required:['aps-environment']};
  const devProduction = make('App', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', entitlements:['application-identifier','get-task-allow','keychain-access-groups','aps-environment']});
  assert.match((() => { try { entryProfiles({app:quiet, udid:'PHONE', installed:[devProduction, extension], named:null, ...pushRequired}); } catch (e) { return e.message; } assert.fail('refused'); })(),
    /"App" covers it but none grants aps-environment \(development on a development profile, production otherwise\)/);
  const devDevelopment = {...devProduction, aps:'development'};
  assert.equal(entryProfiles({app:quiet, udid:'PHONE', installed:[devDevelopment, extension], named:null, ...pushRequired}).app, devDevelopment);
  const archiveDevelopment = make('Ad hoc app', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'development', dev:false, devices:['A','PHONE'], entitlements:['application-identifier','keychain-access-groups','aps-environment']});
  assert.match((() => { try { entryProfiles({app:quiet, udid:undefined, installed:[archiveDevelopment, extension], named:null, ...pushRequired}); } catch (e) { return e.message; } assert.fail('refused'); })(),
    /"Ad hoc app" covers it but none grants aps-environment/);
  const browserRole = 'com.apple.developer.web-browser', browserProfile = { ...appOnly, entitlements: [...appOnly.entitlements, browserRole] };
  assert.match(refusal([appOnly, extension], { required: [browserRole] }), /com.exact.test:.*com.apple.developer.web-browser\n  com.exact.test.widgets: provisioned/);
  assert.equal(entryProfiles({ app, udid: 'PHONE', required: [browserRole], installed: [browserProfile, extension], named: null }).extension.name, extension.name);
  assert.equal(entryProfiles({app, udid:'PHONE', installed:[appOnly, make('Wildcard extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], keychain:['TEAM.*']})], named:null}).extension.name, 'Wildcard extension');
  const ownGroup = refusal([appOnly, make('Own group', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], keychain:['TEAM.com.exact.test.widgets']})]);
  assert.match(ownGroup, /com.exact.test.widgets: "Own group" covers it but none grants the Keychain group TEAM.com.exact.test\n/);
  assert.match(ownGroup, /enable Keychain Sharing \(the group TEAM.com.exact.test, or the team's TEAM.\*\) on the App ID com.exact.test.widgets/);
  // The conditions, each named: expiry, this phone, the team, the prefix, the method (before the phone).
  const expired = refusal([wildcard, make('App', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'development', expires:new Date(Date.now()-day)}), extension]);
  assert.match(expired, /com.exact.test: "Team wildcard" covers it but none grants the App Group group.com.exact.test, aps-environment[\s\S]*?pushes\); "App" is for it but expired on \d{4}-\d\d-\d\d/);
  assert.match(expired, /com.exact.test.widgets: provisioned/);
  assert.match(refusal([make('App', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'development', devices:['OTHER']}), extension]), /"App" is for it but does not include this phone/);
  assert.match(refusal([appOnly, make('Extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], team:'OTHER'})]), /"Extension" is for it but is team OTHER's, not TEAM's/);
  assert.match(refusal([appOnly, make('Extension', 'OLD.com.exact.test.widgets', {groups:['group.com.exact.test'], prefix:'OLD', keychain:['OLD.*']})]), /"Extension" is for it but has the App ID prefix OLD, not TEAM/);
  assert.match(refusal([appOnly, make('Store extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[]})]), /"Store extension" is for it but is App Store, not development/);
  assert.match(refusal([make('Ad hoc app', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', dev:false, devices:['OTHER']}), extension]), /"Ad hoc app" is for it but is Ad Hoc, not development/);
  // EXACT_PROFILE is the app's, under the same conditions: on a phone, a development profile for this app.
  assert.equal(entryProfiles({app, udid:'PHONE', installed:[wildcard, extension], named:appOnly}).app, appOnly);
  assert.match(refusal([extension], {named:{...appOnly, expires:new Date(Date.now()-day)}}), /com.exact.test: EXACT_PROFILE \(App\) is for it but expired on/);
  assert.match(refusal([extension], {named:make('Other', 'TEAM.com.other', {groups:['group.com.exact.test'], aps:'development'})}), /EXACT_PROFILE \(Other\) is for it but is for TEAM.com.other, not com.exact.test/);
  assert.match(refusal([extension], {named:make('Store', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', dev:false, devices:[]})}), /EXACT_PROFILE \(Store\) is for it but is App Store, not development/);
  const adHoc = make('Ad hoc app', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', dev:false, devices:['A','B','PHONE']});
  const adHocExtension = make('Ad hoc extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:['A','B','PHONE']});
  const namedAdHoc = refusal([extension, adHocExtension], {named:adHoc});
  assert.match(namedAdHoc, /com.exact.test: EXACT_PROFILE \(Ad hoc app\) is for it but is Ad Hoc, not development\n  com.exact.test.widgets: provisioned\nMake one development profile for each App ID that includes this phone/, 'the development extension profile fits a phone build; the named Ad Hoc one does not');
  // An archive (no phone): distribution profiles, the extension's of the named one's method, an Ad Hoc pair of
  // its devices; a development pair is refused, and an unfit named profile keeps the extension on distribution.
  assert.equal(entryProfiles({app, udid:undefined, installed:[extension, adHocExtension], named:adHoc}).extension, adHocExtension);
  const archive = refusal([extension, make('Store extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[]}), {...adHocExtension, devices:['A']}], {udid:undefined, named:adHoc});
  assert.match(archive, /embeds one Ad Hoc profile in the app and one in its extension[^\n]*On this Mac, for an archive:\n  com.exact.test: provisioned\n  com.exact.test.widgets: "Extension" is for it but is development, not Ad Hoc; "Store extension" is for it but is App Store, not Ad Hoc; "Ad hoc extension" is for it but does not include 2 of the 3 devices the app's profile names\nMake one Ad Hoc profile for each App ID naming the same devices/);
  const developmentArchive = refusal([extension], {udid:undefined, named:appOnly});
  assert.match(developmentArchive, /embeds one distribution profile[^\n]*for an archive:\n  com.exact.test: EXACT_PROFILE \(App\) is for it but is development; an archive takes a distribution profile\n  com.exact.test.widgets: "Extension" is for it but is development; an archive takes a distribution profile\nMake one distribution profile for each App ID; install both/);
  const store = make('Store app', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', dev:false, devices:[]});
  assert.equal(entryProfiles({app, udid:undefined, installed:[adHocExtension, make('Store extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[]})], named:store}).extension.name, 'Store extension');
  const enterprise = make('Enterprise app', 'TEAM.com.exact.test', {groups:['group.com.exact.test'], aps:'production', dev:false, devices:[], enterprise:true});
  assert.equal(enterprise.method, 'enterprise');
  assert.equal(entryProfiles({app, udid:undefined, installed:[make('Store extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[]}), make('Enterprise extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[], enterprise:true})], named:enterprise}).extension.name, 'Enterprise extension');
  assert.match(refusal([make('Store extension', 'TEAM.com.exact.test.widgets', {groups:['group.com.exact.test'], dev:false, devices:[]})], {udid:undefined, named:enterprise}), /"Store extension" is for it but is App Store, not enterprise/);
});

test('a device build takes the App Clip\'s profile for its own App ID, of the app\'s profile\'s team, prefix and method, granting the parent identifier, or names what each profile for it lacked', async () => {
  const { embeddedProfile } = await import('../host/apple/devices.mjs');
  const day = 8.64e7, parent = 'com.apple.developer.parent-application-identifiers';
  const make = (name, appId, extra = {}) => {
    const p = { path: `/p/${name}`, name, team: 'TEAM', prefix: 'TEAM', appId, devices: ['PHONE'], dev: true, expires: new Date(Date.now() + day), entitlements: ['application-identifier', 'get-task-allow'], groups: [], keychain: [], aps: null, enterprise: false, ...extra };
    p.method ??= p.dev ? 'development' : p.devices.length ? 'adhoc' : p.enterprise ? 'enterprise' : 'appstore';
    return p;
  };
  const app = make('App', 'TEAM.com.exact.test'), wildcard = make('Team wildcard', 'TEAM.*');
  const clip = make('Clip', 'TEAM.com.exact.test.Clip', { entitlements: [parent] });
  assert.equal(embeddedProfile('PHONE', 'com.exact.test.Clip', app, [parent], [wildcard, clip]), clip);
  const longer = make('Clip later', 'TEAM.com.exact.test.Clip', { entitlements: [parent], expires: new Date(Date.now() + 2 * day) });
  assert.equal(embeddedProfile('PHONE', 'com.exact.test.Clip', app, [parent], [clip, longer]), longer, 'the longest-lived of the fits');
  const refusal = (installed, like = app, udid = 'PHONE') => { try { embeddedProfile(udid, 'com.exact.test.Clip', like, [parent], installed); } catch (e) { return e.message; } assert.fail('refused'); };
  assert.match(refusal([]), /no development profile on this Mac covers com.exact.test.Clip as the app's \(App\) does: none is for it\. In the Apple Developer portal, register the App ID com.exact.test.Clip with com.apple.developer.parent-application-identifiers, make a development profile for it of team TEAM that includes this phone, and install it\./);
  // A team wildcard never grants the App Clip capability; the conditions the extension's profile meets, each named.
  assert.match(refusal([wildcard]), /"Team wildcard" does not allow com.apple.developer.parent-application-identifiers/);
  assert.match(refusal([make('Other team', 'OTHER.com.exact.test.Clip', { team: 'OTHER', prefix: 'OTHER', entitlements: [parent] })]), /"Other team" is team OTHER's, not TEAM's/);
  assert.match(refusal([make('Elsewhere', 'TEAM.com.exact.test.Clip', { devices: ['OTHER'], entitlements: [parent] })]), /"Elsewhere" does not include this phone/);
  assert.match(refusal([make('Store clip', 'TEAM.com.exact.test.Clip', { dev: false, devices: [], entitlements: [parent] })]), /"Store clip" is App Store, not development/);
  // An archive: the clip's profile names every device the app's does.
  const adHoc = make('Ad hoc app', 'TEAM.com.exact.test', { dev: false, devices: ['A', 'B'] });
  assert.equal(embeddedProfile(null, 'com.exact.test.Clip', adHoc, [parent], [make('Ad hoc clip', 'TEAM.com.exact.test.Clip', { dev: false, devices: ['A', 'B'], entitlements: [parent] })]).name, 'Ad hoc clip');
  assert.match(refusal([make('Ad hoc clip', 'TEAM.com.exact.test.Clip', { dev: false, devices: ['A'], entitlements: [parent] })], adHoc, null), /"Ad hoc clip" does not include 1 of the 2 devices the app's profile names/);
  // device.push: the parent's profile has Push, the clip's need not, since the clip signs no push environment
  // (LLP 1133.004 §9 P2); what the clip signs and what its profile must allow are one list.
  const { grantEntitlements } = await import('../host/apple/presence.mjs');
  const { entitlements } = await import('../host/apple/build.mjs');
  const pushing = make('Push app', 'TEAM.com.exact.test', { entitlements: ['application-identifier', 'get-task-allow', 'aps-environment'], aps: 'development' });
  const clipApp = { id: 'com.exact.test.Clip', clipParent: 'com.exact.test', manifest: { host: { ios: {} } } };
  const needs = [...grantEntitlements(clipApp, ['aps-environment']), parent];
  assert.equal(embeddedProfile('PHONE', 'com.exact.test.Clip', pushing, needs, [clip]), clip);
  assert.doesNotMatch(entitlements(clipApp, 'TEAM', true, { entitlements: ['aps-environment'] }), /aps-environment/);
  assert.deepEqual(grantEntitlements({ id: 'com.exact.test' }, ['aps-environment']), ['aps-environment'], 'the app signs and needs it');
});

test('device.push signs one aps-environment by the signing, beside an activity that takes pushes, and never a clip\'s or an extension\'s (LLP 1133.004 §9 P2)', async () => {
  const {entitlements, tvReach} = await import('../host/apple/build.mjs');
  const {macProvisioning} = await import('../host/apple/presence.mjs');
  const app = {id:'com.exact.test',displayName:'Test',manifest:{host:{ios:{}}}};
  const reach = {entitlements:['aps-environment'], tvOmits:['aps-environment']};
  const value = (plist) => [...plist.matchAll(/<key>aps-environment<\/key><string>(\w+)<\/string>/g)].map(m => m[1]);
  assert.deepEqual(value(entitlements(app, null, true, reach, {simulator:true})), ['development'], 'a simulator');
  assert.deepEqual(value(entitlements(app, 'TEAM', true, reach)), ['development'], 'a development profile');
  assert.deepEqual(value(entitlements(app, 'TEAM', false, reach)), ['production'], 'a distribution profile');
  const both = {...app, manifest:{...app.manifest, live_activities:[{kind:'departure', push:true}]}};
  for (const debuggable of [true, false]) assert.deepEqual(value(entitlements(both, 'TEAM', debuggable, reach)), [debuggable ? 'development' : 'production'], 'an activity and the grant: one key, one string');
  assert.doesNotMatch(entitlements({...app, id:`${app.id}.Clip`, clipParent:app.id}, 'TEAM', true, reach), /aps-environment/, 'a clip');
  assert.doesNotMatch(entitlements({...both, id:`${app.id}.widgets`, widgetAppId:app.id}, 'TEAM', true, reach), /aps-environment/, 'the extension');
  assert.doesNotMatch(entitlements(app, null, true, tvReach(reach), {simulator:true}), /aps-environment/, 'tvOS');
  const said = [];
  const mac = {inputs:{grantCeiling:'device.notifications n\ndevice.push'}, reach:{profileEntitlements:['com.apple.developer.aps-environment']}};
  assert.equal(macProvisioning(app, mac, { release: true, find: () => null, log: (l) => said.push(l) }), null, 'a Mac release without a profile is not refused');
  assert.match(said[0], /^device\.push: this build signs no com\.apple\.developer\.aps-environment/);
});

test('a profile allows aps-environment only with the value the build signs under it, for the grant as for an activity (LLP 1133.004 §9 P2)', async () => {
  const {allows, profile, lacks} = await import('../host/apple/devices.mjs');
  const base = {path:'/p/x', name:'Push', team:'TEAM', prefix:'TEAM', appId:'TEAM.com.exact.test', devices:['PHONE'], expires:new Date(Date.now()+8.64e7), entitlements:['application-identifier','get-task-allow','aps-environment'], groups:[], keychain:[], enterprise:false, platforms:['iOS']};
  const devProduction = {...base, dev:true, method:'development', aps:'production'}, devDevelopment = {...devProduction, aps:'development'};
  const storeDevelopment = {...base, dev:false, method:'appstore', devices:[], aps:'development'}, storeProduction = {...storeDevelopment, aps:'production'};
  assert.ok(!allows(devProduction, ['aps-environment']) && allows(devDevelopment, ['aps-environment']));
  assert.ok(!allows(storeDevelopment, ['aps-environment']) && allows(storeProduction, ['aps-environment']));
  assert.deepEqual(lacks(devProduction, ['aps-environment']), ['aps-environment development (it allows production, and this build signs development under a development profile)']);
  assert.equal(profile('PHONE', 'com.exact.test', ['aps-environment'], {installed:[devProduction, devDevelopment], named:null}), devDevelopment);
  assert.throws(() => profile('PHONE', 'com.exact.test', ['aps-environment'], {installed:[devProduction], named:null}), /grant-device-profile: aps-environment/);
  assert.throws(() => profile('PHONE', 'com.exact.test', ['aps-environment'], {installed:[], named:devProduction}), /EXACT_PROFILE \(Push\) does not allow it/);
});

test('a HealthKit grant signs with its entitlement, tvOS drops it, and a device build takes only a profile that allows it', async () => {
  // LLP 1069.008.000 D2, D4, D5.
  const {entitlements, tvReach} = await import('../host/apple/build.mjs');
  const {allows} = await import('../host/apple/devices.mjs');
  const app = {id:'com.exact.test',manifest:{host:{ios:{}}}};
  const health = 'com.apple.developer.healthkit';
  const reach = {base:'en', locales:['en'], entitlements:[health], tvOmits:['NSHealthShareUsageDescription','NSHealthUpdateUsageDescription',health],
    usage:{NSHealthShareUsageDescription:{en:'Reads.'}, NSHealthUpdateUsageDescription:{en:'Reads.'}, NSMicrophoneUsageDescription:{en:'Hears.'}}};
  for (const plist of [entitlements(app, null, true, reach, {simulator:true}), entitlements(app, 'TEAM', true, reach)]) assert.match(plist, /<key>com.apple.developer.healthkit<\/key><true\/>/);
  const tv = tvReach(reach);
  assert.deepEqual(tv.entitlements, []);
  assert.deepEqual(Object.keys(tv.usage), ['NSMicrophoneUsageDescription']);
  assert.doesNotMatch(entitlements(app, null, true, tv, {simulator:true}), /healthkit/);
  assert.equal(tvReach({usage:{A:{en:'x'}}}).usage.A.en, 'x', 'nothing to omit leaves reach alone');
  const wildcard = {entitlements:['application-identifier','get-task-allow','keychain-access-groups']}, explicit = {entitlements:[...wildcard.entitlements, health]};
  assert.ok(allows(wildcard, []) && allows(explicit, [health]));
  assert.ok(!allows(wildcard, [health]) && !allows(null, []));
});

test('Swift under modules/apple is the app module even when it has no views', async () => {
  const { mkdtempSync, mkdirSync, writeFileSync, rmSync, realpathSync } = await import('node:fs');
  const { resolve } = await import('node:path');
  const { tmpdir } = await import('node:os');
  const { resolveApp } = await import('./app.mjs');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-module-no-views-'))), saved = process.env.EXACT_APP_DIR;
  try {
    mkdirSync(resolve(dir, 'modules/apple'), { recursive: true });
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "calls"\n');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Calls', app: { id: 'com.exact.calls', name: 'Calls' }, rust: false, deploy: { store: { web: '0' } } }));
    writeFileSync(resolve(dir, 'modules/apple/Calls.swift'), '');
    process.env.EXACT_APP_DIR = dir;
    const modules = resolveApp().modules;
    assert.deepEqual(modules.tags, []);
    assert.deepEqual(modules.apple, [resolve(dir, 'modules/apple/Calls.swift')], 'native.call and native.later need the module with no views');
  } finally {
    if (saved === undefined) delete process.env.EXACT_APP_DIR; else process.env.EXACT_APP_DIR = saved;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('widget reload artifact is cached by source and target triple', async () => {
  const { widgetReload } = await import('../host/apple/widgets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-widget-reload-')), source = resolve(dir, 'reload.swift');
  try {
    writeFileSync(source, 'first');
    let builds = 0;
    const options = { directory: dir, source, triple: 'arm64-apple-ios17.0-simulator', sdk: '/sdk', runApple: (_, args) => { builds++; writeFileSync(args.at(-1), 'binary'); } };
    widgetReload(options); widgetReload(options); assert.equal(builds, 1);
    writeFileSync(source, 'second'); widgetReload(options); assert.equal(builds, 2);
    widgetReload({ ...options, triple: 'arm64-apple-ios17.0' }); assert.equal(builds, 3);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('watch entries keep accessory families and omit TypeScript pending the Hermes gate', async () => {
  const { platformWidgetEntries } = await import('../host/apple/widgets.mjs');
  const { watchEntries } = await import('../host/apple/watch.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-watch-entry-'));
  try {
    const app = { dir, manifest: { widgets: [
      { kind: 'home', families: ['systemSmall'] },
      { kind: 'train', refresh: 'nextTrains', families: ['systemSmall', 'accessoryCircular', 'accessoryRectangular', 'accessoryInline', 'accessoryCorner'] },
    ] } };
    assert.deepEqual(platformWidgetEntries(app).map(e => e.families), [['systemSmall'], ['systemSmall', 'accessoryCircular', 'accessoryRectangular', 'accessoryInline']]);
    assert.deepEqual(watchEntries(app).map(e => [e.kind, e.families]), [['train', ['accessoryCircular', 'accessoryRectangular', 'accessoryInline', 'accessoryCorner']]]);
    writeFileSync(resolve(dir, 'app.ts'), '');
    assert.deepEqual(watchEntries(app), []);
    assert.deepEqual(watchEntries(app), [], 'mixed apps remain omitted until the watch Hermes gate');
    const caltrain = { dir, manifest: { widgets: [{kind:'train', families:['systemSmall', 'accessoryRectangular'], watchFamilies:['accessoryInline','accessoryCircular','accessoryCorner']}] } };
    assert.deepEqual(platformWidgetEntries(caltrain).map(e => e.families), [['systemSmall','accessoryRectangular']]);
    assert.deepEqual(platformWidgetEntries(caltrain, 'watchos').map(e => e.families), [['accessoryInline','accessoryCircular','accessoryCorner']]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Mac widgets omit accessory-only entries and require a provisioned pair for shared secrets (LLP 1126.001 WP16)', async () => {
  const { platformWidgetEntries, macWidgetGroup, macWidgetProfiles, macWidgetEntitlements } = await import('../host/apple/widgets.mjs');
  const app = { id: 'com.exact.test', manifest: { widgets: [
    { kind: 'home', families: ['systemSmall', 'systemMedium', 'systemLarge', 'systemExtraLarge', 'accessoryRectangular'] },
    { kind: 'lock', families: ['accessoryInline'] },
  ] } };
  assert.deepEqual(platformWidgetEntries(app, 'macos').map(e => e.families), [['systemSmall', 'systemMedium', 'systemLarge', 'systemExtraLarge']]);
  assert.deepEqual(platformWidgetEntries({ manifest: { widgets: [app.manifest.widgets[1]], live_activities: [{ kind: 'activity' }] } }, 'macos'), []);
  assert.equal(macWidgetGroup(app, 'TEAM'), 'TEAM.com.exact.test.widgets');
  const make = (id, extra = {}) => ({ appId: `PREFIX.${id}`, team: 'TEAM', prefix: 'PREFIX', platforms: ['OSX'],
    expires: new Date(Date.now() + 86400000), method: 'development', dev: true, devices: ['MAC'],
    groups: ['TEAM.*'], keychain: ['PREFIX.com.exact.test'], ...extra });
  const owner = make(app.id), extension = make(`${app.id}.widgets`);
  const choose = installed => macWidgetProfiles({ app, team: 'TEAM', installed, named: null, udid: 'MAC' });
  assert.equal(choose([]), null);
  const profiles = choose([owner, extension]);
  assert.equal(profiles.app, owner); assert.equal(profiles.extension, extension);
  for (const changed of [{ platforms: ['iOS'] }, { team: 'OTHER' }, { keychain: [] }, { groups: [] }, { devices: ['OTHER'] }, { expires: new Date(0) }, { method: 'appstore' }, { prefix: 'OTHER', appId: `OTHER.${app.id}.widgets` }]) {
    assert.equal(choose([owner, { ...extension, ...changed }]), null, JSON.stringify(changed));
  }
  assert.throws(() => macWidgetProfiles({ app, team: 'TEAM', installed: [], named: owner }), /matching macOS profile/);
  const plain = macWidgetEntitlements({ app, team: 'TEAM' });
  assert.match(plain, /TEAM.com.exact.test.widgets/);
  assert.doesNotMatch(plain, /keychain-access-groups|application-identifier|app-sandbox|network.client|aps-environment/);
  const sandbox = macWidgetEntitlements({ app, team: 'TEAM', extension: true });
  assert.match(sandbox, /com.apple.security.app-sandbox<\/key><true\/>/);
  assert.match(sandbox, /com.apple.security.network.client<\/key><true\/>/);
  assert.doesNotMatch(sandbox, /keychain-access-groups|application-identifier/);
  for (const isExtension of [false, true]) {
    const signed = macWidgetEntitlements({ app, team: 'TEAM', profiles, extension: isExtension });
    assert.match(signed, /<key>keychain-access-groups<\/key><array><string>PREFIX.com.exact.test<\/string><\/array>/);
    assert.match(signed, new RegExp(`<key>com.apple.application-identifier</key><string>PREFIX.com.exact.test${isExtension ? '.widgets' : ''}</string>`));
  }
});


test('corner-only entries give iOS no widget group or publishing kinds', () => {
  const app = {id:'com.exact.corner',displayName:'Corner',manifest:{widgets:[{kind:'corner',families:['accessoryCorner']}],host:{ios:{}}}};
  assert.doesNotMatch(infoPlist(app,false), /ExactAppGroup|ExactWidgetKinds|ExactAppIdentifier/);
  assert.doesNotMatch(entitlements(app,null,true,null,{simulator:true}), /application-groups/);
  const activity = {...app, manifest:{...app.manifest,live_activities:[{kind:'departure'}]}};
  assert.match(entitlements(activity,null,true,null,{simulator:true}), /application-groups/);
  const plist = infoPlist(activity,false);
  assert.match(plist, /<key>ExactWidgetKinds<\/key><array><\/array>/);
  assert.match(plist, /<key>NSSupportsLiveActivities<\/key><true\/>/);
});

test('--watch-sim requires an id before the parent build can consume flags', async () => {
  const { watchSimulator } = await import('../host/apple/watch.mjs');
  for (const args of [['--watch-sim'], ['--watch-sim','--release'], ['--watch-sim','s1126-wp17']]) assert.throws(() => watchSimulator(args), /requires a UDID/);
  const id = '114F2B20-7CA4-46F3-A1AA-22784759F58D';
  assert.equal(watchSimulator(['--watch-sim',id,'--release']), id);
});

test('watch owns the build before the parent starts and reports a skipped TypeScript run', async () => {
  const { buildWatch } = await import('../host/apple/watch.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-watch-lock-')), logs = [], events = [], log = console.log;
  try {
    writeFileSync(resolve(dir, 'app.ts'), '');
    const app = {dir, id:'com.exact.watch-test', displayName:'Watch Test', manifest:{widgets:[{kind:'question',refresh:'question',families:['accessoryInline']}]} };
    console.log = message => logs.push(message);
    await buildWatch(app, ['--watchos', '--run'], {
      appleBuildLock: () => { events.push('lock'); return () => events.push('release'); },
      buildParent: async args => { events.push('parent'); assert.ok(args.includes('--no-install')); },
      appleArtifacts: () => ({bundle:resolve(dir,'Parent.app')}),
    });
    assert.deepEqual(events, ['lock','parent','release']);
    assert.ok(logs.some(line => line.includes('omits entry question')));
    assert.ok(logs.some(line => line.includes('--run skipped')));
  } finally { console.log = log; rmSync(dir, {recursive:true,force:true}); }
});


test('a device watch app is arm64 from watchOS 26, signed with profiles of the iPhone app\'s kind that grant its group (LLP 1126.002 D7, D10)', async () => {
  const { watchInfo, watchDestination, watchProfiles, buildWatch } = await import('../host/apple/watch.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-watch-device-'));
  try {
    const app = { dir, id: 'com.exact.watchy', displayName: 'Watchy', manifest: { watch: { source: 'watch.contract', component: 'Watch' }, widgets: [{ kind: 'next', families: ['accessoryInline'] }] } };
    assert.deepEqual(watchDestination(true), { target: 'aarch64-apple-watchos', triple: 'arm64-apple-watchos26.0', sdkName: 'watchos', platform: 'WatchOS' });
    assert.deepEqual(watchDestination(false), { target: 'aarch64-apple-watchos-sim', triple: 'arm64-apple-watchos26.0-simulator', sdkName: 'watchsimulator', platform: 'WatchSimulator' });
    const fields = { appInfo: { CFBundleVersion: '7', CFBundleShortVersionString: '1.2' }, group: 'group.com.exact.watchy.watchkitapp', entries: [], live: true, generation: 'g' };
    const device = watchInfo(app, { ...fields, device: true, toolchain: { DTSDKName: 'watchos27.2' } });
    assert.deepEqual([device.CFBundleSupportedPlatforms, device.DTPlatformName, device.MinimumOSVersion, device.UIRequiredDeviceCapabilities, device.DTSDKName], [['WatchOS'], 'watchos', '26.0', ['arm64'], 'watchos27.2']);
    assert.deepEqual([device.WKApplication, device.WKCompanionAppBundleIdentifier, device.CFBundleIdentifier, device.CFBundleVersion], [true, app.id, `${app.id}.watchkitapp`, '7']);
    const simulator = watchInfo(app, fields);
    assert.deepEqual([simulator.CFBundleSupportedPlatforms, simulator.MinimumOSVersion, simulator.UIRequiredDeviceCapabilities], [['WatchSimulator'], '26.0', undefined]);

    const make = (id, extra = {}) => ({ name: id, appId: `PREFIX.${id}`, team: 'TEAM', prefix: 'PREFIX', platforms: ['iOS'], expires: new Date(Date.now() + 86400000),
      method: 'development', dev: true, devices: ['PHONE'], groups: ['group.com.exact.watchy.watchkitapp'], keychain: [], entitlements: [], ...extra });
    const like = make(app.id, { groups: [] }), watch = make(`${app.id}.watchkitapp`), extension = make(`${app.id}.watchkitapp.widgets`);
    assert.deepEqual(watchProfiles({ app, udid: 'PHONE', like, installed: [like, watch, extension] }), [watch, extension]);
    assert.deepEqual(watchProfiles({ app: { ...app, manifest: { watch: app.manifest.watch } }, udid: 'PHONE', like, installed: [watch] }), [watch], 'no complications, no extension profile');
    assert.deepEqual(watchProfiles({ app: { ...app, manifest: {} }, udid: 'PHONE', like, installed: [] }), [], 'no watch app, no profiles');
    for (const [changed, why] of [[{ groups: [] }, /does not grant the App Group group.com.exact.watchy.watchkitapp/], [{ team: 'OTHER' }, /team OTHER\) — team differs from the iPhone app's/],
      [{ devices: ['OTHER'] }, /does not include this phone/], [{ method: 'adhoc', dev: false }, /uses the Ad Hoc signing method/]]) {
      assert.throws(() => watchProfiles({ app, udid: 'PHONE', like, installed: [{ ...watch, ...changed }, extension] }), why, JSON.stringify(changed));
    }
    assert.throws(() => watchProfiles({ app, udid: 'PHONE', like, installed: [watch] }), /Complication profile \(com\.exact\.watchy\.watchkitapp\.widgets\): none installed\./);
    // An archive's: the App Store profiles of the iPhone app's, which name no device.
    const store = { method: 'appstore', dev: false, devices: [] };
    assert.deepEqual(watchProfiles({ app, udid: undefined, like: { ...like, ...store }, installed: [{ ...watch, ...store }, { ...extension, ...store }] }).length, 2);
    await assert.rejects(buildWatch(app, ['--watchos', '--device'], {}), /a --device or --archive build of the iPhone app embeds its watch app/);
    await assert.rejects(buildWatch(app, ['--watchos', '--extensions', 'widgets'], {}), /--extensions leaves out/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a refused parent prevents use of a stale companion bundle', async () => {
  const { buildWatch } = await import('../host/apple/watch.mjs');
  const before = process.exitCode ?? 0, events = [];
  try {
    await assert.rejects(buildWatch({id:'fixture'}, ['--watchos'], {
      appleBuildLock: () => { events.push('lock'); return () => events.push('release'); },
      buildParent: async () => { events.push('parent'); process.exitCode = 1; },
      appleArtifacts: () => { throw new Error('stale artifact accessed'); },
    }), /iOS companion build refused/);
    assert.deepEqual(events, ['lock','parent','release']);
  } finally { process.exitCode = before; }
});


test('Mac signing preflight requires an identity or explicit omission and reads hardware only for Mac profiles', async () => {
  const { macWidgetSigning, widgetSigningTeam, macHardwareID, macWidgetProfiles } = await import('../host/apple/widgets.mjs');
  const { profile } = await import('../host/apple/devices.mjs');
  const app = { id: 'com.exact.test', manifest: { widgets: [{ kind: 'public', families: ['systemSmall'] }] } };
  const messages = [];
  assert.throws(() => macWidgetSigning(app, null), /Apple Development.*EXACT_IDENTITY=-.*without the extension/);
  assert.equal(macWidgetSigning(app, '-', { log: text => messages.push(text) }), null);
  assert.equal(messages.length, 1); assert.match(messages[0], /EXACT_IDENTITY/);
  const certificates = [{ subject: 'CN=Apple Development: Fixture\nOU=0123456789', fingerprint: 'AA' },
    { subject: 'CN=Developer ID Application: Fixture\nOU=0123456789', fingerprint: 'BB' }];
  assert.equal(widgetSigningTeam('AA', { certificates }), '0123456789');
  assert.equal(widgetSigningTeam('Apple Development: Fixture', { certificates }), '0123456789');
  assert.throws(() => macWidgetSigning(app, 'BB', { certificates }), /Apple Development.*EXACT_IDENTITY/);
  assert.throws(() => macWidgetSigning(app, null, { distribution: true }), /Developer ID Application.*EXACT_DEVELOPER_ID/);
  assert.throws(() => macWidgetSigning(app, 'AA', { certificates, distribution: true }), /Developer ID Application.*EXACT_DEVELOPER_ID names Apple Development/);
  assert.equal(widgetSigningTeam('BB', { certificates, distribution: true }), '0123456789');
  // Captured SPHardwareDataType property list; hardware and provisioning ids redacted separately.
  const capture = readFileSync(new URL('../host/apple/tests/fixtures/mac-hardware.json', import.meta.url), 'utf8');
  assert.equal(macHardwareID(command => { assert.equal(command, 'system_profiler'); return capture; }), '00006000-0011223344556677');
  assert.equal(macHardwareID(command => command === 'system_profiler' ? '{}' : '"IOPlatformUUID" = "HARDWARE"'), 'HARDWARE');
  const base = { name: 'Mac distribution', team: '0123456789', prefix: 'PREFIX', platforms: ['OSX'], expires: new Date(Date.now() + 86400000),
    method: 'enterprise', dev: false, devices: [], groups: ['0123456789.*'], keychain: ['PREFIX.com.exact.test'], entitlements: [] };
  const installed = [app.id, app.id + '.widgets'].map(id => ({ ...base, appId: 'PREFIX.' + id }));
  const noHardware = () => { throw new Error('hardware query without a relevant profile'); };
  assert.ok(macWidgetProfiles({ app, team: base.team, installed, named: null, distribution: true, hardwareID: noHardware }));
  const ios = { ...base, name: 'iPhone development', platforms: ['iOS'] };
  for (const installed of [[], [ios], [{ ...base, team: 'OTHER' }]]) {
    assert.equal(macWidgetProfiles({ app, team: base.team, installed, named: ios, hardwareID: noHardware, log: text => messages.push(text) }), null);
    assert.match(messages.at(-1), /ignoring EXACT_PROFILE \(iPhone development\).*iOS.*§5 Q5/);
  }
  let reads = 0;
  const development = installed.map(p => ({ ...p, dev: true, method: 'development', devices: ['MAC'] }));
  assert.ok(macWidgetProfiles({ app, team: base.team, installed: development, named: ios, hardwareID: () => { ++reads; return 'MAC'; }, log: text => messages.push(text) }));
  assert.equal(reads, 1);
  assert.equal(macWidgetProfiles({ app, team: base.team, installed, named: null, udid: 'MAC' }), null);
  assert.throws(() => profile('PHONE', app.id, [], { installed, named: installed[0] }), /EXACT_PROFILE \(Mac distribution\) is not an iOS profile/);
});

test('Mac versioned runtime publication serves both bare products (LLP 1126.001 WP16)', async () => {
  if (process.platform !== 'darwin') return;
  const { wrapFramework } = await import('../host/apple/assets.mjs');
  const { publishMacFramework } = await import('../host/apple/build.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-mac-widget-runtime-'));
  const run = (command, args) => { const r = spawnSync(command, args, { encoding: 'utf8' }); assert.equal(r.status, 0, r.stderr); return r.stdout; };
  try {
    const frameworks = resolve(dir, 'built'), namespace = resolve(dir, 'products'); mkdirSync(frameworks);
    writeFileSync(resolve(dir, 'core.c'), 'static int local_value = 42; int exact_value(void) { return local_value; }');
    writeFileSync(resolve(dir, 'app.c'), 'extern int exact_value(void); int main(void) { return exact_value() == 42 ? 0 : 1; }');
    run('xcrun', ['clang', '-dynamiclib', resolve(dir, 'core.c'), '-o', resolve(frameworks, 'libcore.dylib')]);
    wrapFramework(frameworks, 'libcore.dylib', 'ExactCore', { id: 'com.exact.test', manifest: {} }, 'MacOSX');
    for (const production of [false, true]) {
      publishMacFramework(resolve(frameworks, 'ExactCore.framework'), namespace, '-', production);
      for (const product of ['standalone', 'host']) {
        const path = resolve(namespace, product, 'Fixture'); mkdirSync(resolve(namespace, product), { recursive: true });
        run('xcrun', ['clang', resolve(dir, 'app.c'), '-F', frameworks, '-framework', 'ExactCore', '-Wl,-rpath,@executable_path/../Frameworks', '-o', path]);
        assert.match(run('otool', ['-L', path]), /ExactCore.framework\/Versions\/A\/ExactCore/);
        run(path, []);
      }
      const binary = resolve(namespace, 'Frameworks/ExactCore.framework/ExactCore'), dsym = resolve(namespace, 'ExactCore.framework.dSYM');
      assert.equal(/ _local_value$/m.test(run('nm', ['-a', binary])), !production);
      assert.equal(existsSync(dsym), production);
      if (production) assert.equal(run('dwarfdump', ['--uuid', dsym]).split(' ')[1], run('dwarfdump', ['--uuid', binary]).split(' ')[1]);
      run('codesign', ['--verify', '--strict', resolve(namespace, 'Frameworks/ExactCore.framework')]);
    }
    assert.equal(realpathSync(resolve(namespace, 'Frameworks/ExactCore.framework/ExactCore')), realpathSync(resolve(namespace, 'Frameworks/ExactCore.framework/Versions/A/ExactCore')));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});


test('shared-core cleanup removes both module layouts and preserves other products', async () => {
  const { dropLeftoverCore } = await import('../host/apple/widgets.mjs');
  const bin = mkdtempSync(resolve(tmpdir(), 'exact-core-leftovers-'));
  const names = ['ExactCore.swiftmodule', 'ExactCore.swiftdoc', 'ExactCore.abi.json', 'ExactCore.swiftsourceinfo', 'ExactCore.o'];
  try {
    for (const directory of [bin, resolve(bin, 'Modules')]) {
      mkdirSync(directory, { recursive: true });
      for (const name of [...names, 'ExactKit.swiftmodule']) writeFileSync(resolve(directory, name), 'leftover');
    }
    dropLeftoverCore(bin);
    for (const directory of [resolve(bin, 'Modules'), bin]) {
      assert.ok(existsSync(directory));
      assert.ok(existsSync(resolve(directory, 'ExactKit.swiftmodule')));
      for (const name of names) assert.ok(!existsSync(resolve(directory, name)), `leftover ${resolve(directory, name)}`);
    }
  } finally { rmSync(bin, { recursive: true, force: true }); }
});

for (const [moduleDirectory, staleDirectory] of [['', null], ['Modules', null], ['', 'Modules'], ['Modules', '']]) test(`Mac shared-core rebuild publishes ${moduleDirectory || 'root'} modules and replaces its XCFramework slice${staleDirectory === null ? '' : ` with stale ${staleDirectory || 'root'} modules`}`, async () => {
  if (process.platform !== 'darwin') return;
  const { sharedWidgetCore } = await import('../host/apple/widgets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-core-recopy-'));
  const run = (command, args) => { const r = spawnSync(command, args, { encoding: 'utf8', env: { ...process.env, TMPDIR: dir } }); assert.equal(r.status, 0, r.stderr); return r; }; // swiftc leaves a TemporaryDirectory.* in its TMPDIR
  try {
    const bin = resolve(dir, 'bin'), base = resolve(dir, 'core'); mkdirSync(bin);
    const triple = moduleTripleFor({ manifest: {} }, false);
    const moduleTriple = JSON.parse(run('xcrun', ['swiftc', '-print-target-info', '-target', triple]).stdout).target.moduleTriple;
    const prepared = { base, args: [], triple, platform: 'macos', framework: resolve(base, 'ExactCore.framework'), xcframework: resolve(base, 'ExactCore.xcframework') };
    const source = resolve(dir, 'core.c'), archive = resolve(dir, 'libfixture.a');
    const runApple = (command, args) => {
      if (command !== 'swift') return run(command, args);
      if (args.includes('--show-bin-path')) return { stdout: bin };
      if (args.includes('ExactCore')) run('xcrun', ['clang', '-dynamiclib', source, '-o', resolve(bin, 'libExactCore.dylib'), ...args.flatMap((arg,i)=>arg==='-Xlinker'?['-Xlinker',args[i+1]]:[])]);
      return { stdout: '' };
    };
    const slice = resolve(prepared.xcframework, `macos-${process.arch === 'arm64' ? 'arm64' : 'x86_64'}/ExactCore.framework`);
    const writeModules = (directory, version) => {
      for (const name of ['ExactCore', 'ExactSnapshot']) {
        const module = resolve(bin, directory, `${name}.swiftmodule`, ...(directory ? [] : [`${moduleTriple}.swiftmodule`]));
        mkdirSync(resolve(module, '..'), { recursive: true });
        const swift = resolve(dir, `${name}.swift`);
        writeFileSync(swift, `public enum Version${version} {}`);
        run('xcrun', ['swiftc', '-emit-module', '-module-name', name, '-target', triple, '-emit-module-path', module, swift]);
        writeFileSync(module.replace(/swiftmodule$/, 'abi.json'), JSON.stringify({ version }));
        const time = new Date(2000 + version, 0, 1);
        utimesSync(module, time, time);
        // Changing a module file need not update its directory's mtime.
        if (!directory) utimesSync(resolve(module, '..'), new Date(2030 - version, 0, 1), new Date(2030 - version, 0, 1));
      }
    };
    if (staleDirectory !== null) writeModules(staleDirectory, 0);
    for (const version of [1, 2]) {
      writeFileSync(source, `int exact_value(void) { return ${version}; }`);
      writeFileSync(archive, `archive ${version}`);
      writeModules(moduleDirectory, version);
      sharedWidgetCore({ app: { id: 'com.exact.test', manifest: {} }, prepared, libDir: dir, crate: 'fixture', env: process.env, runApple });
      assert.equal(realpathSync(resolve(slice, 'ExactCore')), realpathSync(resolve(slice, 'Versions/A/ExactCore')));
      assert.equal(realpathSync(resolve(slice, 'Resources')), realpathSync(resolve(slice, 'Versions/A/Resources')));
      const consumer = resolve(dir, 'Use.swift');
      writeFileSync(consumer, `import ExactCore\nlet _: ExactCore.Version${version}.Type = ExactCore.Version${version}.self\n`);
      run('xcrun', ['swiftc', '-typecheck', '-target', triple, '-F', resolve(slice, '..'), consumer]);
      writeFileSync(consumer, `import ExactSnapshot\nlet _: ExactSnapshot.Version${version}.Type = ExactSnapshot.Version${version}.self\n`);
      run('xcrun', ['swiftc', '-typecheck', '-target', triple, '-I', resolve(slice, 'Modules'), consumer]);
      for (const name of ['ExactCore', 'ExactSnapshot']) {
        const original = resolve(bin, moduleDirectory, `${name}.swiftmodule`, ...(moduleDirectory ? [] : [`${moduleTriple}.swiftmodule`]));
        for (const suffix of ['swiftmodule', 'swiftdoc', 'abi.json', 'swiftsourceinfo']) {
          assert.deepEqual(readFileSync(resolve(slice, 'Modules', `${name}.swiftmodule`, `${moduleTriple}.${suffix}`)), readFileSync(original.replace(/swiftmodule$/, suffix)));
          if (suffix === 'swiftmodule') assert.equal(statSync(resolve(prepared.framework, 'Modules', `${name}.swiftmodule`, `${moduleTriple}.${suffix}`)).mtimeMs, statSync(original).mtimeMs);
        }
      }
      assert.deepEqual(readFileSync(resolve(slice, 'ExactCore')), readFileSync(resolve(prepared.framework, 'ExactCore')));
      writeFileSync(resolve(dir, 'app.c'), `extern int exact_value(void); int main(void) { return exact_value() == ${version} ? 0 : 1; }`);
      const executable = resolve(dir, `Fixture${version}`), frameworks = resolve(slice, '..');
      run('xcrun', ['clang', resolve(dir, 'app.c'), '-F', frameworks, '-framework', 'ExactCore', '-Wl,-rpath,' + frameworks, '-o', executable]);
      run(executable, []);
    }
    if (!moduleDirectory && staleDirectory === null) {
      const reference = resolve(base, 'XcodeReference.xcframework');
      run('xcrun', ['xcodebuild', '-create-xcframework', '-allow-internal-distribution', '-framework', prepared.framework, '-output', reference]);
      const metadata = path => JSON.parse(run('plutil', ['-convert', 'json', '-o', '-', resolve(path, 'Info.plist')]).stdout);
      assert.deepEqual(metadata(prepared.xcframework), metadata(reference));
    }
    // A plan edit relinks the shared image even when its Rust archive stays.
    const planDir=resolve(dir,'plan'); mkdirSync(planDir);
    writeFileSync(resolve(planDir,'compat.json'),'{}');
    writeFileSync(resolve(planDir,'app.hbc'),'');
    writeFileSync(source, `#include <mach-o/getsect.h>
      extern const struct mach_header_64 __dso_handle;
      const unsigned char *exact_plan_bytes(unsigned long *size) {
        return getsectiondata(&__dso_handle,"__TEXT","__exact_plan",size);
      }`);
    for (const text of ['first plan','second plan']) {
      writeFileSync(resolve(planDir,'app.plan'),text);
      sharedWidgetCore({app:{id:'com.exact.test',manifest:{}},prepared,libDir:dir,crate:'fixture',env:process.env,runApple,linkedPlan:{dir:planDir,digest:text}});
      const executable=resolve(dir,'ReadPlan');
      writeFileSync(resolve(dir,'read.c'), `#include <string.h>
        extern const unsigned char *exact_plan_bytes(unsigned long *size);
        int main(void) { unsigned long size=0; const unsigned char *bytes=exact_plan_bytes(&size);
          return bytes && size==${text.length} && !memcmp(bytes,"${text}",size) ? 0 : 1; }`);
      run('xcrun',['clang',resolve(dir,'read.c'),'-F',resolve(slice,'..'),'-framework','ExactCore','-Wl,-rpath,'+resolve(slice,'..'),'-o',executable]);
      run(executable,[]);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);


test('only an opted-in iOS browser signs the managed role and registers the web pair', async () => {
  const { browserEntitlements, webRefusal, BROWSER_ENTITLEMENT: key } = await import('../host/apple/documents.mjs');
  const { allows, profile } = await import('../host/apple/devices.mjs');
  const app = { id: 'dev.exact.browser', displayName: 'Browser', manifest: { host: { ios: { webBrowser: true } },
    protocol_handlers: ['http', 'https', 'browser'].map(protocol => ({ protocol, url: '/open?u=%s' })) } };
  for (const plist of [entitlements(app, null, true, null, { simulator: true }), entitlements(app, 'TEAM', false)]) {
    assert.match(plist, /<key>com.apple.developer.web-browser<\/key><true\/>/);
  }
  const ios = infoPlist(app);
  assert.match(ios, /Web site URL/);
  assert.match(ios, /<string>http<\/string>/);
  assert.match(ios, /<string>https<\/string>/);
  assert.match(ios, /ExactProtocolHandlers/);
  assert.equal(webRefusal(app, false, false), null);
  for (const inherited of [{ widgetTV: true }, { widgetHost: true }, { widgetAppId: app.id }, { clipParent: app.id }]) {
    assert.doesNotMatch(entitlements({ ...app, ...inherited }, 'TEAM', false), /com.apple.developer.web-browser/);
  }
  for (const options of [{ tv: true }, { clip: true }, { id: app.id + '.host' }]) {
    assert.doesNotMatch(infoPlist(app, false, options), /<string>https?<\/string>|Web site URL/);
  }
  assert.match(webRefusal(app, false, true), /tvOS registers neither/);
  const ordinary = { ...app, manifest: { ...app.manifest, host: { ios: { webBrowser: false } } } };
  assert.doesNotMatch(entitlements(ordinary), /com.apple.developer.web-browser/);
  assert.doesNotMatch(infoPlist(ordinary), /Web site URL/);
  assert.match(infoPlist(ordinary), /<string>browser<\/string>/);
  const packaged = { ...app, manifest: { ...app.manifest, protocol_handlers: app.manifest.protocol_handlers.map(h => ({ ...h, distribution_only: true })) } };
  assert.deepEqual(browserEntitlements(packaged), []);
  assert.doesNotMatch(entitlements(packaged), /com.apple.developer.web-browser/);
  assert.doesNotMatch(infoPlist(packaged), /Web site URL/);
  assert.match(entitlements(packaged, 'TEAM', false, null, { distributed: true }), /com.apple.developer.web-browser/);
  assert.match(infoPlist(packaged, true, { distributed: true }), /Web site URL/);
  assert.equal(webRefusal(packaged, true, false), null);
  const make = (name, entitlements) => ({ name, entitlements, appId: 'TEAM.dev.exact.browser', platforms: ['iOS'],
    dev: true, devices: ['PHONE'], expires: new Date(Date.now() + 86400000), team: 'TEAM', prefix: 'TEAM' });
  const missing = make('Ordinary profile', []), approved = make('Approved profile', [key]);
  assert.equal(allows(missing, browserEntitlements(app)), false);
  assert.equal(profile('PHONE', app.id, browserEntitlements(app), { installed: [missing, approved], named: null }).name, approved.name);
  assert.throws(() => profile('PHONE', app.id, browserEntitlements(app), { installed: [missing], named: null }), /browser-device-profile:.*Request Apple's managed default-browser approval/);
  assert.throws(() => profile('PHONE', app.id, browserEntitlements(app), { installed: [], named: missing }), /EXACT_PROFILE.*does not allow/);
});
