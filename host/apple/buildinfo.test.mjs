// The build stamp (`buildinfo.mjs`): `bun test host/apple/buildinfo.test.mjs`;
// the async lane runs it (`tests/it/development.rs`).
import { afterAll, test, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { hostname, tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { buildInfo, commitOf, releaseNotes, shippedReceipt, NOTES_MAX } from './buildinfo.mjs';
import { appleRefusals, plistFile } from './assets.mjs';
import { infoPlist, macInfoPlist, receipt } from './build.mjs';
import { pkcs12Fingerprint, profileIdentity, receiptIdentity } from './devices.mjs';
import { signingIdentityKind } from './toolchain.mjs';
import { receiptChanges } from '../../scripts/agent-launch.mjs';
import { nativeManifestMetadata } from '../../scripts/app.mjs';

const root = resolve(import.meta.dir, '../..');
const now = new Date('2026-10-08T10:00:00Z');
const scratches = [];
const scratch = (prefix) => { const dir = mkdtempSync(resolve(tmpdir(), prefix)); scratches.push(dir); return dir; };
afterAll(() => { for (const dir of scratches) rmSync(dir, { recursive: true, force: true }); });

test('frame health collects on demand in production and follows the manifest independently of the menu', () => {
  const stamp = (manifest, options = {}) => buildInfo({ dir: root, manifest }, { root, now, env: {}, ...options });
  expect(stamp({}).ExactFrameHealthMode).toBe('core');
  expect(stamp({}, { production: true }).ExactFrameHealthMode).toBe('demand');
  expect(stamp({}, { env: { EXACT_UPDATE_TRUST: 'production' } }).ExactFrameHealthMode).toBe('demand');
  expect(stamp({ frame_health: { mode: 'off' } }).ExactFrameHealthMode).toBe('off');
  expect(stamp({ frame_health: { mode: 'core' } }, { production: true }).ExactFrameHealthMode).toBe('core');
  expect(nativeManifestMetadata({ app: { id: 'com.example.health' }, frame_health: { mode: 'off' } }, 'ios').frame_health).toEqual({ mode: 'off' });
});

test('native binary identity includes protocol handler registration and templates', () => {
  const manifest = { app: { id: 'com.exact.links' }, protocol_handlers: [{ protocol: 'exacttest', url: '/open?u=%s' }] };
  const first = nativeManifestMetadata(manifest, 'macos');
  expect(first.protocol_handlers).toEqual(manifest.protocol_handlers);
  for (const platform of ['macos', 'ios']) expect(nativeManifestMetadata({ ...manifest, protocol_handlers: [{ ...manifest.protocol_handlers[0], distribution_only: true }] }, platform)).not.toEqual(nativeManifestMetadata(manifest, platform));
  expect(nativeManifestMetadata({ ...manifest, protocol_handlers: [{ protocol: 'exacttest', url: '/callback?u=%s' }] }, 'macos')).not.toEqual(first);
});

test('the orientation lock is part of an iPhone and Android binary\'s identity, not a Mac\'s', () => {
  const manifest = { app: { id: 'com.exact.turns' } };
  for (const platform of ['ios', 'android']) {
    expect(nativeManifestMetadata({ ...manifest, orientation: 'portrait' }, platform)).not.toEqual(nativeManifestMetadata(manifest, platform));
  }
  expect(nativeManifestMetadata({ ...manifest, orientation: 'portrait' }, 'macos')).toEqual(nativeManifestMetadata(manifest, 'macos'));
});

test('the dark icons are part of an iPhone binary\'s identity, not a Mac\'s, which has no dark raster icon', () => {
  const manifest = { app: { id: 'com.exact.dusk' }, icons: [{ src: 'assets/icon.png' }] };
  const dark = { ...manifest, color_scheme_dark: { icons: [{ src: 'assets/icon-dark.png' }] } };
  expect(nativeManifestMetadata(dark, 'ios')).not.toEqual(nativeManifestMetadata(manifest, 'ios'));
  expect(nativeManifestMetadata(dark, 'macos')).toEqual(nativeManifestMetadata(manifest, 'macos'));
});

test('the alternate icons are part of an iPhone binary\'s identity, and no other host builds them', () => {
  const manifest = { app: { id: 'com.exact.dusk' }, icons: [{ src: 'assets/icon.png' }] };
  const paper = { ...manifest, alternate_icons: [{ name: 'Paper', icons: [{ src: 'assets/paper.png' }] }] };
  expect(nativeManifestMetadata(paper, 'ios')).not.toEqual(nativeManifestMetadata(manifest, 'ios'));
  for (const platform of ['macos', 'android']) expect(nativeManifestMetadata(paper, platform)).toEqual(nativeManifestMetadata(manifest, platform));
});

test('an app inside exact2 carries exact2\'s commit alone, and the kind', () => {
  const info = buildInfo({ dir: resolve(root, 'apps/caltrain') }, { root, now, env: {} });
  expect(info.ExactBuildTime).toBe('2026-10-08T10:00:00.000Z');
  expect(info.ExactBuildKind).toBe('debug');
  expect(info.ExactCommit).toMatch(/^[0-9a-f]{40}$/);
  expect(typeof info.ExactCommitDirty).toBe('boolean');
  expect(info.ExactAppCommit).toBeUndefined();
  expect(info.ExactAppBranch).toBeUndefined();
  expect(info.ExactBuildHost).toBeTruthy();
  expect(buildInfo({ dir: root }, { root, now, env: {}, sdk: 'iphoneos', sdkVersion: '18.0' }).ExactBuildXcode).toMatch(/iphoneos 18\.0$/);
  expect(info.ExactReleaseNotes).toBeUndefined();
  expect(buildInfo({ dir: root }, { root, now, env: { EXACT_DISTRIBUTION_REVISION: '7' } }).ExactDistributionRevision).toBe('7');
  expect(buildInfo({ dir: root }, { root, production: true, now, env: {} }).ExactBuildKind).toBe('release');
  expect(buildInfo({ dir: root }, { root, archive: true, production: true, now, env: {} }).ExactBuildKind).toBe('archive');
  expect(buildInfo({ dir: root }, { root, now, env: {} }).ExactDevMenu).toBeUndefined();
  // Agent attach's purpose (LLP 1012.000 D2): a development build that build.mjs selects, never a release or archive.
  expect(buildInfo({ dir: root }, { root, now, env: {}, purpose: 'local-development' }).ExactBuildPurpose).toBe('local-development');
  expect(buildInfo({ dir: root }, { root, now, env: {} }).ExactBuildPurpose).toBeUndefined();
  expect(buildInfo({ dir: root }, { root, now, env: {}, production: true, purpose: 'local-development' }).ExactBuildPurpose).toBeUndefined();
  expect(buildInfo({ dir: root }, { root, now, env: {}, archive: true, purpose: 'local-development' }).ExactBuildPurpose).toBeUndefined();
  expect(buildInfo({ dir: root }, { root, now, env: { EXACT_DEV_MENU: '0' } }).ExactDevMenu).toBe(false);
  expect(buildInfo({ dir: root }, { root, production: true, now, env: { EXACT_DEV_MENU: '1' } }).ExactDevMenu).toBe(true);
});

test('an app in its own repository carries its commit and whether it was dirty', () => {
  const dir = scratch('exact-buildinfo-');
  const git = (...args) => spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
  git('init', '-q');
  writeFileSync(resolve(dir, 'app.contract'), 'component A\n');
  git('add', '.');
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'one');
  const clean = buildInfo({ dir }, { root, now, env: {} });
  expect(clean.ExactAppCommit).toBe(commitOf(dir).sha);
  expect(clean.ExactAppCommitDirty).toBe(false);
  expect(clean.ExactAppBranch).toBe(git('rev-parse', '--abbrev-ref', 'HEAD').stdout.trim());
  writeFileSync(resolve(dir, 'release-notes.md'), '\n- one\n- two\n\n');
  git('add', '.');
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'notes');
  expect(buildInfo({ dir }, { root, now, env: {} }).ExactReleaseNotes).toBe('- one\n- two');
  git('config', 'status.showUntrackedFiles', 'no');
  writeFileSync(resolve(dir, 'new.contract'), 'component N\n');
  expect(buildInfo({ dir }, { root, now, env: {} }).ExactAppCommitDirty).toBe(true);
  expect(buildInfo({ dir: tmpdir() }, { root, now, env: {} }).ExactAppCommit).toBeUndefined();
});

test('release notes: none or blank is no section, long ones are cut at a character, and non-UTF-8 fails the build', () => {
  const dir = scratch('exact-notes-');
  expect(releaseNotes(dir)).toBe('');
  writeFileSync(resolve(dir, 'release-notes.md'), '  \n\n');
  expect(releaseNotes(dir)).toBe('');
  writeFileSync(resolve(dir, 'release-notes.md'), 'a'.repeat(NOTES_MAX - 1) + '🙂 and more');
  const cut = releaseNotes(dir);
  expect(cut.endsWith('\n…')).toBe(true);
  expect(cut).not.toContain('\uFFFD');
  expect(cut.startsWith('a'.repeat(NOTES_MAX - 1))).toBe(true);
  for (const bytes of [Buffer.from([0x68, 0xe9, 0x6c, 0x6c, 0x6f]), Buffer.alloc(NOTES_MAX + 5, 0x80), Buffer.concat([Buffer.alloc(NOTES_MAX, 0x61), Buffer.from([0x80])])]) {
    writeFileSync(resolve(dir, 'release-notes.md'), bytes);
    expect(() => releaseNotes(dir)).toThrow(/not UTF-8/);
  }
});

test('shipped receipts and Info.plists carry neither build-machine paths nor hostnames, even without SOURCE_DATE_EPOCH', () => {
  const dirMarker = 'EXACT_DIR_MARKER_7c4e', hostMarker = 'EXACT_HOST_MARKER_9b2a';
  const base = resolve(scratch('exact-shipped-'), dirMarker);
  const realApp = resolve(base, 'checkout/apps/fixture'), forestApp = resolve(base, 'forest/app');
  const nestedWrapper = scratch('exact-nested-'), nestedReal = resolve(nestedWrapper, dirMarker, 'app');
  const externalPkg = resolve(base, 'packages/shared/ext.contract');
  for (const dir of [
    resolve(realApp, 'views'), resolve(realApp, 'watch'),
    resolve(forestApp, 'views'), resolve(forestApp, 'watch'),
    resolve(nestedReal, 'views'), resolve(nestedReal, 'watch'),
    resolve(nestedWrapper, 'views'), resolve(nestedWrapper, 'watch'),
    resolve(base, 'packages/shared'),
  ]) {
    mkdirSync(dir, { recursive: true });
  }
  const realMain = resolve(realApp, 'app.contract');
  const realView = resolve(realApp, 'views/home.contract');
  const realWatch = resolve(realApp, 'watch/watch.contract');
  writeFileSync(realMain, 'component A\n');
  writeFileSync(realView, 'component Home\n');
  writeFileSync(realWatch, 'component Watch\n');
  writeFileSync(externalPkg, 'component Ext\n');
  symlinkSync(realMain, resolve(forestApp, 'app.contract'));
  symlinkSync(realView, resolve(forestApp, 'views/home.contract'));
  symlinkSync(realWatch, resolve(forestApp, 'watch/watch.contract'));
  const nestedMain = resolve(nestedReal, 'app.contract');
  const nestedView = resolve(nestedReal, 'views/home.contract');
  const nestedWatch = resolve(nestedReal, 'watch/watch.contract');
  writeFileSync(nestedMain, 'component A\n');
  writeFileSync(nestedView, 'component Home\n');
  writeFileSync(nestedWatch, 'component Watch\n');
  symlinkSync(nestedMain, resolve(nestedWrapper, 'app.contract'));
  symlinkSync(nestedView, resolve(nestedWrapper, 'views/home.contract'));
  symlinkSync(nestedWatch, resolve(nestedWrapper, 'watch/watch.contract'));

  const makeApp = (dir) => ({ dir, id: 'com.example.fixture', name: 'Fixture', displayName: 'Fixture', origin: null, declared: null, manifest: {} });
  const sdkPath = `/${dirMarker}/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX26.4.sdk`;
  // A scratch git root under `base` keeps `dirMarker` in `root` while avoiding repeated `git status` scans of exact2.
  const stampRoot = resolve(base, 'exact2');
  mkdirSync(stampRoot, { recursive: true });
  writeFileSync(resolve(stampRoot, 'README.md'), 'fixture\n');
  for (const args of [['init', '-q'], ['add', '.'], ['-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'init']]) {
    spawnSync('git', ['-C', stampRoot, ...args], { encoding: 'utf8' });
  }

  // Development builds keep ExactBuildHost (and ExactMetalSources on local SDKs) for development tooling.
  const devApp = makeApp(realApp);
  const devStamp = buildInfo(devApp, { root: stampRoot, sdk: 'macosx', sdkVersion: '26.4', purpose: 'local-development', now, env: {}, host: hostMarker });
  expect(devStamp.ExactBuildHost).toBe(hostMarker);
  expect(buildInfo(devApp, { root: stampRoot, sdk: 'macosx', sdkVersion: '26.4', now, env: {} }).ExactBuildHost).toBe(hostname());
  expect(plistFile(devStamp)).toContain(hostMarker);
  expect(plistFile(devStamp)).toContain(dirMarker);

  const layouts = [
    [realApp, realMain, realView, realWatch],
    [forestApp, realMain, realView, realWatch],
    [nestedWrapper, nestedMain, nestedView, nestedWatch],
  ];
  const badRevs = [
    `/${dirMarker}/releases/42`,
    ` /${dirMarker}/releases/42`,
    `C:\\${dirMarker}\\releases\\42`,
    `\\\\${hostMarker}\\share\\42`,
    `file:///${dirMarker}/checkout#deadbeef`,
    ` FILE://localhost/${dirMarker}/checkout`,
  ];

  for (const baseEnv of [{}, { SOURCE_DATE_EPOCH: '1700000000' }]) {
    const env = { ...baseEnv, EXACT_DISTRIBUTION_REVISION: '42' };
    // Build each distinct shipped stamp once per epoch and reuse it across layouts and plist writers.
    const stamps = [{ production: true }, { archive: true }, { production: true, archive: true }].map((flags) => {
      const stamp = buildInfo(devApp, { root: stampRoot, ...flags, sdk: sdkPath, sdkVersion: '26.4', purpose: 'local-development', now, env, host: hostMarker });
      expect(stamp.ExactBuildHost).toBeUndefined();
      expect(stamp.ExactMetalSources).toBeUndefined();
      expect(stamp.ExactBuildPurpose).toBeUndefined();
      expect(stamp.ExactDistributionRevision).toBe('42');
      return stamp;
    });
    expect(buildInfo(devApp, { root: stampRoot, production: true, sdk: sdkPath, sdkVersion: '26.4', now, env }).ExactBuildHost).toBeUndefined();
    expect(buildInfo(devApp, { root: stampRoot, production: true, sdk: sdkPath, sdkVersion: '26.4', now, env: { ...baseEnv, EXACT_DISTRIBUTION_REVISION: 'https://releases.example.com/42' } }).ExactDistributionRevision).toBe('https://releases.example.com/42');
    for (const badRev of badRevs) {
      const badEnv = { ...baseEnv, EXACT_DISTRIBUTION_REVISION: badRev };
      for (const flags of [{ production: true }, { archive: true }]) {
        expect(() => buildInfo(devApp, { root: stampRoot, ...flags, sdk: sdkPath, sdkVersion: '26.4', now, env: badEnv, host: hostMarker })).toThrow(/EXACT_DISTRIBUTION_REVISION/);
      }
      expect(appleRefusals(devApp, 'macos', { archive: true, env: badEnv }).join('\n')).toMatch(/EXACT_DISTRIBUTION_REVISION/);
    }

    const baseReceipt = JSON.parse(receipt(devApp, {
      compatibilityId: 'compat-id',
      composition: 'embedded',
      platform: 'macos',
      target: 'aarch64-apple-darwin',
      sdk: sdkPath,
      package: resolve(base, 'exact2/host/apple'),
      identity: 'ad-hoc',
      profile: null,
      entitlements: null,
      gpu: null,
      development: null,
    }, { env: baseEnv }));

    for (const [appDir, mainSrc, viewSrc, watchSrc] of layouts) {
      const app = makeApp(appDir);
      for (const stamp of stamps) {
        for (const plistBytes of [
          plistFile(stamp),
          macInfoPlist(app, { distributed: true, icon: stamp }),
          infoPlist(app, true, { distributed: true, distribution: stamp }),
        ]) {
          expect(plistBytes).not.toContain(dirMarker);
          expect(plistBytes).not.toContain(hostMarker);
          expect(plistBytes).not.toContain('ExactBuildHost');
          expect(plistBytes).toContain('<key>ExactDistributionRevision</key>');
        }
      }

      const whole = JSON.stringify({
        ...baseReceipt,
        build: {
          version: 1,
          trust: 'production',
          linkedPlan: resolve(base, 'bake'),
          linkedInputs: { paths: [realMain], watchedDirectories: [realApp] },
          watchedDirectories: [realApp],
          optionalInputs: [resolve(realApp, 'optional.json')],
          typescriptSources: { modules: [['app.ts', resolve(realApp, 'app.ts')]], reads: [{ kind: 'file', path: resolve(realApp, 'app.ts'), digest: 'abc' }] },
          settings: { dir: appDir, env: { API_URL: { sha256: 'deadbeef', length: 12, source: 'environment' } } },
          rust: resolve(base, 'bake/rust'),
          compat: { id: 'compat-id', reach: {} },
          graph: {
            contractSources: [mainSrc, viewSrc, externalPkg],
            watchContractSources: [watchSrc],
          },
          binary: {
            sha256: 'bin-sha',
            inputs: [{ path: resolve(base, 'src/lib.rs') }],
            nativeResourceApp: { dir: appDir },
          },
          products: [
            { path: resolve(base, 'target/libfixture.a'), bytes: 123, sha256: 'prod-sha' },
            { path: resolve(base, 'target/generated.o'), bytes: 45, sha256: 'in-sha', input: true },
          ],
        },
      }, null, 2) + '\n';

      const shippedText = shippedReceipt(whole, appDir, { env: baseEnv });
      expect(shippedText).not.toContain(dirMarker);
      expect(shippedText).not.toContain(hostMarker);
      const shipped = JSON.parse(shippedText);
      expect(shipped.sdk).toBe('MacOSX26.4.sdk');
      expect(shipped.package).toBeUndefined();
      expect(shipped.build.graph.contractSources).toEqual(['app.contract', 'views/home.contract', 'ext.contract']);
      expect(shipped.build.graph.watchContractSources).toEqual(['watch/watch.contract']);
      expect(shipped.build.products).toEqual([{ path: 'libfixture.a', bytes: 123, sha256: 'prod-sha' }]);
      expect(shipped.build.binary).toEqual({ sha256: 'bin-sha' });
      expect(shipped.build.typescriptSources).toBeUndefined();
      expect(shipped.build.settings).toBeUndefined();
      expect(shipped.build.rust).toBeUndefined();

      // Even without appDir, shippedReceipt never leaves an absolute path or '..' segment.
      const withoutAppDir = shippedReceipt(whole, null, { env: baseEnv });
      expect(withoutAppDir).not.toContain(dirMarker);
      expect(JSON.parse(withoutAppDir).build.graph.contractSources).toEqual(['app.contract', 'home.contract', 'ext.contract']);
    }
  }
});

test('SOURCE_DATE_EPOCH controls build times and rejects non-integer or out-of-range values by name', () => {
  const app = { dir: root, id: 'com.example.epoch', name: 'Epoch', displayName: 'Epoch', origin: null, declared: null, manifest: {} };
  expect(buildInfo(app, { root, now, env: { SOURCE_DATE_EPOCH: '0' } }).ExactBuildTime).toBe('1970-01-01T00:00:00.000Z');
  expect(buildInfo(app, { root, now, env: { SOURCE_DATE_EPOCH: '1700000000' } }).ExactBuildTime).toBe('2023-11-14T22:13:20.000Z');

  const epochEnv = { SOURCE_DATE_EPOCH: '1700000000' };
  const fixed = JSON.parse(receipt(app, { platform: 'macos', build: {} }, { env: epochEnv }));
  expect(fixed.built).toBe('2023-11-14T22:13:20.000Z');
  expect(new Date(fixed.started).toISOString()).toBe(fixed.started);
  const fixedShipped = JSON.parse(shippedReceipt(JSON.stringify(fixed), root, { env: epochEnv }));
  expect(fixedShipped.built).toBe('2023-11-14T22:13:20.000Z');
  expect(fixedShipped.started).toBeUndefined();

  // With SOURCE_DATE_EPOCH unset, ordinary builds retain `started` in both local and shipped receipts.
  const wall = JSON.parse(receipt(app, { platform: 'macos', build: {} }, { env: {} }));
  expect(new Date(wall.built).toISOString()).toBe(wall.built);
  expect(new Date(wall.started).toISOString()).toBe(wall.started);
  expect(Date.parse(wall.started)).toBeLessThanOrEqual(Date.parse(wall.built));
  expect(JSON.parse(shippedReceipt(JSON.stringify(wall), root, { env: {} })).started).toBe(wall.started);

  // Setting SOURCE_DATE_EPOCH preserves local `started` so receiptChanges catches edits
  // made between compilation and receipt write (e.g. ios/modules/Input.swift).
  const devDir = scratch('exact-epoch-stale-');
  const modFile = resolve(devDir, 'ios/modules/Input.swift');
  mkdirSync(resolve(devDir, 'ios/modules'), { recursive: true });
  writeFileSync(resolve(devDir, 'app.contract'), 'component App\n');
  writeFileSync(modFile, '// v2\n');
  const devApp = { dir: devDir, target: resolve(devDir, 'target'), workspace: devDir, id: 'com.example.epoch', name: 'Epoch', displayName: 'Epoch', origin: null, declared: false, manifest: {}, crate: (p) => `epoch-${p}` };
  const receiptFile = resolve(devDir, 'receipt.json');
  const localText = receipt(devApp, { platform: 'ios-simulator', target: 'aarch64-apple-ios-sim', build: {} }, { env: { SOURCE_DATE_EPOCH: '1700000000' } });
  const local = JSON.parse(localText);
  const startedMs = Date.parse(local.started);
  writeFileSync(receiptFile, localText);
  // Source edited 10s after build start, while the receipt itself was written 20s later.
  utimesSync(modFile, new Date(startedMs + 10_000), new Date(startedMs + 10_000));
  utimesSync(receiptFile, new Date(startedMs + 30_000), new Date(startedMs + 30_000));
  expect(receiptChanges(receiptFile, devApp).map((p) => resolve(p))).toContain(modFile);

  for (const bad of ['', '-1', '1.5', 'abc', ' 123', '123 ', '1e5', '0x10', '+10', '8640000000001', '99999999999999999999']) {
    const env = { SOURCE_DATE_EPOCH: bad };
    expect(() => buildInfo(app, { root, now, env })).toThrow(/SOURCE_DATE_EPOCH/);
    expect(() => receipt(app, { platform: 'macos', build: {} }, { env })).toThrow(/SOURCE_DATE_EPOCH/);
    expect(() => shippedReceipt(JSON.stringify({ build: {} }), root, { env })).toThrow(/SOURCE_DATE_EPOCH/);
    expect(appleRefusals(app, 'macos', { env }).join('\n')).toMatch(/SOURCE_DATE_EPOCH/);
  }
});

test('shipped receipts fingerprint only rcodesign PKCS#12 files and preserve macOS keychain selectors', () => {
  const dirMarker = 'EXACT_SIGN_MARKER_4f1d';
  const dir = resolve(scratch('exact-p12-receipt-'), dirMarker);
  mkdirSync(dir, { recursive: true });
  const run = (cmd, args) => {
    const r = spawnSync(cmd, args, { encoding: 'utf8' });
    expect(r.status, r.stderr).toBe(0);
    return r;
  };
  const cert = resolve(dir, 'cert.pem'), key = resolve(dir, 'key.pem');
  const p12 = resolve(dir, 'release.p12'), password = resolve(dir, 'password');
  writeFileSync(password, 'test-p12-pass', { mode: 0o600 });
  run('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-sha256', '-days', '1', '-subj', '/CN=Exact Receipt Test/OU=TESTTEAM00', '-keyout', key, '-out', cert]);
  run('openssl', ['pkcs12', '-export', '-inkey', key, '-in', cert, '-out', p12, '-passout', `file:${password}`]);
  const expectedSha1 = /Fingerprint=([0-9A-F:]+)/i.exec(run('openssl', ['x509', '-noout', '-fingerprint', '-sha1', '-in', cert]).stdout)[1].replace(/:/g, '').toUpperCase();

  const env = { EXACT_IDENTITY: p12, EXACT_APPLE_SIGN_PASSWORD_FILE: password };
  const profile = { name: 'Dist', certificates: [expectedSha1] };
  const noShell = (cmd) => { throw new Error(`unexpected ${cmd} invocation`); };
  const slashIdentity = 'Developer ID Application: Example A/S (TEAM123456)';

  expect(signingIdentityKind('-', 'linux')).toBe('ad-hoc');
  expect(signingIdentityKind('-', 'darwin')).toBe('ad-hoc');
  expect(signingIdentityKind(null, 'linux')).toBe('ad-hoc');
  expect(signingIdentityKind('', 'darwin')).toBe('ad-hoc');
  expect(signingIdentityKind('ad-hoc', 'linux')).toBe('p12');
  expect(signingIdentityKind('ad-hoc', 'darwin')).toBe('keychain');
  expect(signingIdentityKind(p12, 'linux')).toBe('p12');
  expect(signingIdentityKind('Acme.p12', 'darwin')).toBe('keychain');
  expect(signingIdentityKind(slashIdentity, 'darwin')).toBe('keychain');

  // Linux rcodesign fingerprints the PKCS#12 file passed to it and refuses unreadable files.
  expect(pkcs12Fingerprint(p12, { env })).toBe(expectedSha1);
  expect(receiptIdentity(p12, { env, platform: 'linux' })).toBe(expectedSha1);
  expect(profileIdentity(p12, [profile], { env, platform: 'linux' })).toBe(p12);
  expect(() => profileIdentity('-', [profile], { env, platform: 'linux', read: noShell })).toThrow(/does not authorize/);
  expect(() => receiptIdentity(resolve(dir, 'missing.p12'), { env, platform: 'linux' })).toThrow(/SHA-1 fingerprint/);

  // macOS keychain selectors (including names ending in `.p12`, containing `/`, named `ad-hoc`,
  // or matching a file in cwd) pass through untouched without probing the filesystem or calling `security`.
  const cwdTrap = scratch('exact-cwd-trap-');
  const sha1File = resolve(cwdTrap, expectedSha1);
  const p12NamedFile = resolve(cwdTrap, 'Acme.p12');
  const hexNamedP12 = resolve(cwdTrap, 'B'.repeat(40));
  const adHocNamedP12 = resolve(cwdTrap, 'ad-hoc');
  writeFileSync(sha1File, 'not a p12 file');
  writeFileSync(p12NamedFile, 'not a p12 file');
  symlinkSync(p12, hexNamedP12);
  symlinkSync(p12, adHocNamedP12);
  const previousCwd = process.cwd();
  process.chdir(cwdTrap);
  try {
    for (const selector of ['Developer ID Application: Acme Corp (TESTTEAM00)', slashIdentity, 'Acme.p12', 'ad-hoc', expectedSha1, '-', null]) {
      expect(receiptIdentity(selector, { env, platform: 'darwin', read: noShell })).toBe(selector);
      const raw = JSON.stringify({ platform: 'macos', sdk: '/opt/SDKs/MacOSX26.4.sdk', identity: selector, build: { binary: { sha256: 'abc' }, products: [] } });
      expect(JSON.parse(shippedReceipt(raw, root, { env, identityKind: signingIdentityKind(selector, 'darwin') })).identity).toBe(selector);
      expect(JSON.parse(shippedReceipt(raw, root, { env })).identity).toBe(selector);
    }
    expect(profileIdentity(expectedSha1, [profile], { env, platform: 'darwin', read: noShell })).toBe(expectedSha1);
    // On Linux, relative PKCS#12 files (including `ad-hoc` or 40 hex chars) are fingerprinted and authorized against profiles.
    expect(profileIdentity('ad-hoc', [profile], { env, platform: 'linux' })).toBe('ad-hoc');
    expect(receiptIdentity('ad-hoc', { env, platform: 'linux' })).toBe(expectedSha1);
    const adHocP12Receipt = JSON.stringify({ platform: 'ios', identity: 'ad-hoc', build: { binary: { sha256: 'abc' }, products: [] } });
    expect(JSON.parse(shippedReceipt(adHocP12Receipt, root, { env, identityKind: signingIdentityKind('ad-hoc', 'linux') })).identity).toBe(expectedSha1);
    // When no signing selector was given, classification runs before the `ad-hoc` display label is applied.
    const adHocKind = signingIdentityKind(null, 'linux');
    expect(receiptIdentity(null, { env, platform: 'linux', kind: adHocKind }) ?? 'ad-hoc').toBe('ad-hoc');
    expect(JSON.parse(shippedReceipt(adHocP12Receipt, root, { env, identityKind: adHocKind })).identity).toBe('ad-hoc');
    expect(receiptIdentity('B'.repeat(40), { env, platform: 'linux' })).toBe(expectedSha1);
    const relativeP12 = JSON.stringify({ platform: 'ios', identity: 'B'.repeat(40), build: { binary: { sha256: 'abc' }, products: [] } });
    expect(JSON.parse(shippedReceipt(relativeP12, root, { env, identityKind: 'p12' })).identity).toBe(expectedSha1);
    const fingerprinted = JSON.stringify({ platform: 'ios', identity: expectedSha1, build: { binary: { sha256: 'abc' }, products: [] } });
    expect(JSON.parse(shippedReceipt(fingerprinted, root, { env, identityKind: 'fingerprint' })).identity).toBe(expectedSha1);
  } finally {
    process.chdir(previousCwd);
  }

  const whole = JSON.stringify({ platform: 'ios', sdk: '/opt/SDKs/iPhoneOS26.4.sdk', identity: p12, build: { binary: { sha256: 'abc' }, products: [] } });
  const shippedText = shippedReceipt(whole, root, { env, identityKind: 'p12' });
  expect(shippedText).not.toContain(dirMarker);
  expect(JSON.parse(shippedText).identity).toBe(expectedSha1);
  expect(JSON.parse(shippedReceipt(whole, root, { env })).identity).toBe(expectedSha1);

  for (const badIdentity of [`/${dirMarker}/missing.p12`, './missing.p12', `file:///${dirMarker}/release.p12`]) {
    const missingPath = JSON.stringify({ platform: 'ios', identity: badIdentity, build: { binary: { sha256: 'abc' }, products: [] } });
    expect(() => shippedReceipt(missingPath, root, { env })).toThrow(/identity must not be a path/);
    expect(() => shippedReceipt(missingPath, root, { env, identityKind: 'p12' })).toThrow(/SHA-1 fingerprint/);
  }
  const missingRelative = JSON.stringify({ platform: 'ios', identity: 'signing/missing.p12', build: { binary: { sha256: 'abc' }, products: [] } });
  expect(() => shippedReceipt(missingRelative, root, { env, identityKind: 'p12' })).toThrow(/SHA-1 fingerprint/);
});

test('shipped receipts preserve node_modules package paths, keep them distinct from in-app files, and preserve POSIX filename characters', () => {
  const dirMarker = 'EXACT_PKG_MARKER_6a9c';
  const base = resolve(scratch('exact-pkg-names-'), dirMarker);
  const appDir = resolve(base, 'app'), sharedDir = resolve(base, 'packages/shared');
  const localCards = resolve(appDir, 'cards'), installedCards = resolve(appDir, 'node_modules/cards');
  const featureCards = resolve(appDir, 'feature/node_modules/cards');
  const vendoredCards = resolve(appDir, 'vendor/linked-cards');
  for (const dir of [appDir, sharedDir, localCards, installedCards, featureCards, vendoredCards, resolve(appDir, 'node_modules'), resolve(appDir, 'feature/node_modules')]) {
    mkdirSync(dir, { recursive: true });
  }
  const appMain = resolve(appDir, 'app.contract');
  const localCardFile = resolve(localCards, 'index.contract');
  const installedCardFile = resolve(installedCards, 'index.contract');
  const featureCardFile = resolve(featureCards, 'index.contract');
  const vendoredCardFile = resolve(vendoredCards, 'index.contract');
  const symlinkedCardLink = resolve(appDir, 'node_modules/linked-cards');
  const featureSymlinkedCardLink = resolve(appDir, 'feature/node_modules/linked-cards');
  const sharedA = resolve(sharedDir, 'a.contract'), sharedB = resolve(sharedDir, 'b.contract');
  const actionsEntry = resolve(root, 'packages/actions/index.contract');
  const cardsEntry = resolve(root, 'packages/cards/index.contract');
  const listsEntry = resolve(root, 'packages/lists/index.contract');
  writeFileSync(appMain, 'component App\n');
  writeFileSync(localCardFile, 'component LocalCard\n');
  writeFileSync(installedCardFile, 'component PkgCard\n');
  writeFileSync(featureCardFile, 'component FeatureCard\n');
  writeFileSync(vendoredCardFile, 'component LinkedCard\n');
  writeFileSync(sharedA, 'component Alpha\n');
  writeFileSync(sharedB, 'component Beta\n');
  symlinkSync(vendoredCards, symlinkedCardLink);
  symlinkSync(vendoredCards, featureSymlinkedCardLink);

  // Compiler-supplied contractSourceNames keep installed/symlinked packages under `.../node_modules/...`,
  // distinct from local `./cards/index.contract`, and preserve distinct aliases to one directory.
  const shippedText = shippedReceipt(JSON.stringify({
    platform: 'ios',
    build: {
      binary: { sha256: 'abc' },
      products: [],
      graph: {
        contractSources: [appMain, localCardFile, installedCardFile, featureCardFile, sharedA, sharedB, actionsEntry, cardsEntry, listsEntry],
        watchContractSources: [sharedA],
        contractSourceNames: {
          [installedCardFile]: 'node_modules/cards/index.contract',
          [featureCardFile]: 'feature/node_modules/cards/index.contract',
          [sharedA]: 'node_modules/alpha/a.contract',
          [sharedB]: 'node_modules/beta/b.contract',
          [actionsEntry]: 'node_modules/@exact/actions/index.contract',
          [cardsEntry]: 'node_modules/@exact/cards/index.contract',
          [listsEntry]: 'node_modules/@exact/lists/index.contract',
        },
        watchContractSourceNames: {
          [sharedA]: 'node_modules/beta/a.contract',
        },
      },
    },
  }), appDir, { env: {} });
  const parsed = JSON.parse(shippedText);
  expect(parsed.build.graph.contractSourceNames).toBeUndefined();
  expect(parsed.build.graph.watchContractSourceNames).toBeUndefined();
  expect(parsed.build.graph.contractSources).toEqual([
    'app.contract',
    'cards/index.contract',
    'node_modules/cards/index.contract',
    'feature/node_modules/cards/index.contract',
    'node_modules/alpha/a.contract',
    'node_modules/beta/b.contract',
    'node_modules/@exact/actions/index.contract',
    'node_modules/@exact/cards/index.contract',
    'node_modules/@exact/lists/index.contract',
  ]);
  expect(parsed.build.graph.watchContractSources).toEqual(['node_modules/beta/a.contract']);
  expect(shippedText).not.toContain(dirMarker);
  expect(shippedText).not.toContain(root);

  // Without contractSourceNames, logical `.../node_modules/...` paths (including symlinks pointing
  // back inside the app) keep their installation path rather than colliding with local files.
  const logicalOnly = JSON.parse(shippedReceipt(JSON.stringify({
    platform: 'ios',
    build: {
      binary: { sha256: 'abc' },
      products: [],
      graph: {
        contractSources: [appMain, localCardFile, installedCardFile, featureCardFile, resolve(symlinkedCardLink, 'index.contract'), resolve(featureSymlinkedCardLink, 'index.contract')],
      },
    },
  }), appDir, { env: {} }));
  expect(logicalOnly.build.graph.contractSources).toEqual([
    'app.contract',
    'cards/index.contract',
    'node_modules/cards/index.contract',
    'feature/node_modules/cards/index.contract',
    'node_modules/linked-cards/index.contract',
    'feature/node_modules/linked-cards/index.contract',
  ]);

  // On POSIX, a filename containing a literal backslash inside the app root is valid and preserved.
  if (process.platform !== 'win32') {
    const backslashDir = scratch('exact-backslash-');
    const backslashFile = resolve(backslashDir, 'parts\\row.contract');
    writeFileSync(resolve(backslashDir, 'app.contract'), 'component App\n');
    writeFileSync(backslashFile, 'component Row\n');
    symlinkSync(backslashFile, resolve(backslashDir, 'row.contract'));
    const shipped = JSON.parse(shippedReceipt(JSON.stringify({
      platform: 'macos',
      build: { binary: { sha256: 'abc' }, products: [], graph: { contractSources: [resolve(backslashDir, 'app.contract'), backslashFile] } },
    }), backslashDir, { env: {} }));
    expect(shipped.build.graph.contractSources).toEqual(['app.contract', 'parts\\row.contract']);
  }

  // A symlinked watch entry outside app.contract's canonical directory relativizes against its own
  // canonical directory (including a manifest-named watch.source) without leaking builder directories.
  const stage = scratch('exact-watch-symlink-');
  const builderMarker = 'CI_BUILDER_WATCH_8f21';
  const phoneDir = resolve(stage, builderMarker, 'phone');
  const watchDir = resolve(stage, builderMarker, 'watch');
  mkdirSync(resolve(watchDir, 'parts'), { recursive: true });
  mkdirSync(phoneDir, { recursive: true });
  const phoneEntry = resolve(phoneDir, 'app.contract');
  const watchEntry = resolve(watchDir, 'watch.contract');
  const watchPart = resolve(watchDir, 'parts/dial.contract');
  writeFileSync(phoneEntry, 'component App\n');
  writeFileSync(watchEntry, 'component Watch\n');
  writeFileSync(watchPart, 'component Dial\n');
  symlinkSync(phoneEntry, resolve(stage, 'app.contract'));
  symlinkSync(watchEntry, resolve(stage, 'watch.contract'));
  const watchShipped = shippedReceipt(JSON.stringify({
    platform: 'ios',
    build: {
      binary: { sha256: 'abc' },
      products: [],
      graph: { contractSources: [phoneEntry], watchContractSources: [watchEntry, watchPart] },
    },
  }), stage, { env: {} });
  expect(watchShipped).not.toContain(builderMarker);
  expect(JSON.parse(watchShipped).build.graph.watchContractSources).toEqual(['watch.contract', 'parts/dial.contract']);

  const customStage = scratch('exact-watch-custom-');
  const customWatch = resolve(watchDir, 'wrist.contract');
  writeFileSync(customWatch, 'component Watch\n');
  writeFileSync(resolve(customStage, 'app.json'), JSON.stringify({ name: 'W', app: { id: 'com.example.w', name: 'W' }, watch: { source: 'wrist.contract', component: 'Watch' } }));
  symlinkSync(phoneEntry, resolve(customStage, 'app.contract'));
  symlinkSync(customWatch, resolve(customStage, 'wrist.contract'));
  const customShipped = shippedReceipt(JSON.stringify({
    platform: 'ios',
    build: { binary: { sha256: 'abc' }, products: [], graph: { contractSources: [phoneEntry], watchContractSources: [customWatch, watchPart] } },
  }), customStage, { env: {} });
  expect(customShipped).not.toContain(builderMarker);
  expect(JSON.parse(customShipped).build.graph.watchContractSources).toEqual(['wrist.contract', 'parts/dial.contract']);

  // On POSIX, an in-app directory named like a Windows drive (`./C:/report.contract`) keeps its
  // leading `./` so shippedReceipt distinguishes it from a Windows drive path.
  if (process.platform !== 'win32') {
    const driveApp = scratch('exact-drive-dir-');
    const driveSub = resolve(driveApp, 'C:');
    mkdirSync(driveSub, { recursive: true });
    const driveMain = resolve(driveApp, 'app.contract');
    const driveReport = resolve(driveSub, 'report.contract');
    writeFileSync(driveMain, 'component App\n');
    writeFileSync(driveReport, 'component Report\n');
    const driveShipped = JSON.parse(shippedReceipt(JSON.stringify({
      platform: 'macos',
      build: { binary: { sha256: 'abc' }, products: [], graph: { contractSources: [driveMain, driveReport] } },
    }), driveApp, { env: {} }));
    expect(driveShipped.build.graph.contractSources).toEqual(['app.contract', './C:/report.contract']);
    const withoutDir = JSON.parse(shippedReceipt(JSON.stringify({
      platform: 'macos',
      build: { binary: { sha256: 'abc' }, products: [], graph: { contractSources: ['./C:/report.contract', 'C:/Windows/outside.contract'] } },
    }), null, { env: {} }));
    expect(withoutDir.build.graph.contractSources).toEqual(['./C:/report.contract', 'outside.contract']);
  }
});
