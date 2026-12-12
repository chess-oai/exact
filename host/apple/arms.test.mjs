import { test, expect } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { appModuleIncrementalConfig, armArgs, armKey, armSourceKey, armOutput, contentStamp, evictArms, hasIntentSignal, keepRoster, keptRoster, normalizeModuleCacheArgs, packageKeyArgs, prepareIncrementalSwiftDir, probeDigest, rosterRoutes, snapshotSources } from './arms.mjs';
import { staleModuleCache } from './extensions.mjs';
import { gathered, nativeIntentModule } from './intents.mjs';

test('a qualified native roster is bound to the exact probe bytes, including when imported from a simulator run', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-roster-'));
  const probe = resolve(dir, 'probe'), receipt = resolve(dir, 'qualification.json');
  const roster = JSON.stringify({ 'native-view': { firstFrame: true }, extensions: {} });
  const bytes = Buffer.from('first compiled probe'), hash = createHash('sha256').update(bytes).digest('hex');
  const env = { EXACT_NATIVE_ROSTERS: receipt };
  try {
    writeFileSync(probe, bytes);
    expect(keptRoster(probe, {})).toBeUndefined();
    keepRoster(probe, roster); expect(keptRoster(probe, {})).toBe(roster);
    writeFileSync(probe, 'changed compiled probe');
    expect(keptRoster(probe, {})).toBeUndefined();
    writeFileSync(receipt, JSON.stringify({ version: 1, probes: [{ probeSha256: hash, roster }] }));
    expect(keptRoster(probe, env)).toBeUndefined();
    writeFileSync(probe, bytes); writeFileSync(`${probe}.roster`, '{}');
    expect(keptRoster(probe, env)).toBe(roster);
    expect(JSON.parse(readFileSync(`${probe}.roster`, 'utf8')).probeSha256).toBe(hash);
    expect(keptRoster(probe, {})).toBe(roster);
    writeFileSync(`${probe}.roster`, '{}');
    writeFileSync(receipt, JSON.stringify({ version: 1, probes: [{ probeSha256: hash, roster }, { probeSha256: hash, roster }] }));
    expect(() => keptRoster(probe, env)).toThrow('duplicate');
    expect(() => keepRoster(probe, '[]')).toThrow('JSON object');
    expect(() => keepRoster(probe, '{')).toThrow();
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a probe qualification covers its launcher, library, packages and frameworks after relocation', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-probe-artifact-'));
  const probe = resolve(dir, 'probe'), moved = resolve(dir, 'moved');
  const files = ['ExactRosterProbe', 'libexact_modules.dylib', 'libPackage.dylib', 'Frameworks/Dependency.framework/Dependency'];
  const roster = JSON.stringify({ 'native-view': { firstFrame: true } });
  try {
    for (const file of files) {
      mkdirSync(resolve(probe, file, '..'), { recursive: true });
      writeFileSync(resolve(probe, file), file);
    }
    const hash = probeDigest(probe);
    cpSync(probe, moved, { recursive: true });
    assert.equal(probeDigest(moved), hash);
    const receipt = resolve(dir, 'qualification.json');
    writeFileSync(receipt, JSON.stringify({ version: 1, probes: [{ probeSha256: hash, roster }] }));
    const env = { EXACT_NATIVE_ROSTERS: receipt };
    assert.equal(keptRoster(moved, env), roster);
    for (const file of files) {
      writeFileSync(resolve(moved, file), 'changed');
      assert.equal(keptRoster(moved, env), undefined, file);
      writeFileSync(resolve(moved, file), file);
    }
    rmSync(resolve(moved, files[2]));
    assert.equal(keptRoster(moved, env), undefined);
    for (let i = 0; i < 4; i++) {
      const cached = resolve(dir, `${i.toString(16).padStart(16, '0')}-probe-artifact`);
      cpSync(probe, cached, { recursive: true });
      keepRoster(cached, roster);
      utimesSync(cached, i + 1, i + 1);
    }
    evictArms(dir, 'probe-artifact');
    assert.equal(readdirSync(dir).filter(f => /-probe-artifact$/.test(f)).length, 3);
    assert.equal(readdirSync(dir).filter(f => /-probe-artifact.roster$/.test(f)).length, 3);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test("a device build's roster routes each take the packages compiled for that route, and a route lacks only a missing xcframework slice", () => {
  const routes = (build) => rosterRoutes({ ...build, packageDir: '/b/packages', missingSlice: () => undefined, platform: 'darwin' }).map(r => [r.via, r.lacking, r.packages]);
  assert.deepEqual(routes({ tv: false, device: true }), [
    ['Mac Catalyst', undefined, '/b/packages-maccatalyst'],
    ['iOS Simulator', undefined, '/b/packages-simulator'],
    ['macOS', undefined, '/b/packages-macos'],
  ]);
  // A simulator build's simulator route is named after the build's own package directory.
  assert.deepEqual(routes({ tv: false, device: false }).map(r => r[2]), ['/b/packages-maccatalyst', '/b/packages', '/b/packages-macos']);
  // An Apple TV's roster is read on an Apple TV simulator alone: a Mac compiles `#if os(tvOS)` out.
  assert.deepEqual(routes({ tv: true, device: true }), [['tvOS Simulator', undefined, '/b/packages-simulator']]);
  assert.deepEqual(routes({ tv: true, device: false }), [['tvOS Simulator', undefined, '/b/packages']]);
  // Only an xcframework without the route's slice makes it lack.
  const lacking = rosterRoutes({ tv: false, device: true, packageDir: '/b/packages', missingSlice: (v) => v === 'maccatalyst' ? '/app/modules/apple/Map.xcframework' : undefined, platform: 'darwin' });
  assert.deepEqual(lacking.map(r => r.lacking ?? null), ['/app/modules/apple/Map.xcframework', null, null]);
});

test('an arm dylib compiles under its own name and is named @rpath/<name>, so two builds link the same bytes', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-arms-'));
  const built = '/b/web/libexact_modules.dylib', library = ['swiftc', '-emit-library', '-module-name', 'ExactAppModules', '-o', built];
  try {
    // The linker names the dylib and hashes its file name into LC_UUID: neither may carry the process id.
    const making = armOutput(dir, '0123456789abcdef', built);
    expect(making.split('/').at(-1)).toBe('libexact_modules.dylib');
    expect(making.endsWith(`/.0123456789abcdef-libexact_modules.dylib.${process.pid}.tmp/libexact_modules.dylib`)).toBe(true);
    // Two arms compiling at once in one build (the module artifact and its probe; two outputs of the same arguments) never share a directory.
    expect(armOutput(dir, 'fedcba9876543210', built)).not.toBe(making);
    expect(armOutput(dir, '0123456789abcdef', '/b/web/probe-libexact_modules.dylib')).not.toStartWith(making.slice(0, making.lastIndexOf('/') + 1));
    // A directory a crashed compile left is emptied before the next one.
    writeFileSync(making, 'half-written');
    expect(existsSync(armOutput(dir, '0123456789abcdef', built))).toBe(false);
    assert.deepEqual(armArgs(library, built).slice(library.length), ['-Xlinker', '-install_name', '-Xlinker', '@rpath/libexact_modules.dylib', '-Xlinker', '-headerpad', '-Xlinker', '0x100']);
    // An install name the arguments give (a manifest's host.ios.link) is kept in every spelling the linker takes: an
    // appended default would win, as the linker takes the last.
    for (const given of [['-Xlinker', '-install_name', '-Xlinker', '@rpath/Custom.framework/Custom'], ['-Xlinker', '-dylib_install_name', '-Xlinker', '@rpath/Custom.framework/Custom'],
      ['-Xlinker', '-dylinker_install_name', '-Xlinker', '@rpath/Custom.framework/Custom'], ['-Xclang-linker', '-Wl,-dylib_install_name,@rpath/Custom.framework/Custom']]) {
      expect(armArgs([...library, ...given], built)).toEqual([...library, ...given]);
    }
    // A header pad the arguments set is theirs.
    const padded = [...library, '-Xlinker', '-headerpad_max_install_names'];
    expect(armArgs(padded, built)).toEqual([...padded, '-Xlinker', '-install_name', '-Xlinker', '@rpath/libexact_modules.dylib']);
    const object = ['clang', '-c', 'sound_mixer.c', '-o', '/b/sound.o'];
    expect(armArgs(object, '/b/sound.o')).toEqual(object);
    // A crashed compile's directory goes after a day, as a crashed copy did; a fresh one stays.
    mkdirSync(resolve(dir, '.aaaaaaaaaaaaaaaa.1.tmp')); writeFileSync(resolve(dir, '.aaaaaaaaaaaaaaaa.1.tmp', 'libexact_modules.dylib'), 'x');
    const old = new Date(Date.now() - 2 * 86_400_000); utimesSync(resolve(dir, '.aaaaaaaaaaaaaaaa.1.tmp'), old, old);
    evictArms(dir, 'libexact_modules.dylib');
    expect(readdirSync(dir).sort()).toEqual([`.0123456789abcdef-libexact_modules.dylib.${process.pid}.tmp`, `.0123456789abcdef-probe-libexact_modules.dylib.${process.pid}.tmp`, `.fedcba9876543210-libexact_modules.dylib.${process.pid}.tmp`]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('every arm compiles anew under the own-name output layout, the ones armArgs leaves unchanged too', () => {
  // The key as it was before arms compiled under their own name: arguments, sources, compiler and extra.
  const before = (args, sources, swiftc, extra) => createHash('sha256').update(JSON.stringify([args, sources, swiftc, extra])).digest('hex').slice(0, 16);
  const named = ['swiftc', '-emit-library', '-Xlinker', '-install_name', '-Xlinker', '@rpath/libexact_modules.dylib', '-o', '<out>'];
  const probe = ['swiftc', '-module-name', 'Probe', '-o', '<out>'];
  for (const args of [named, probe]) {
    expect(armArgs(args, '/b/web/libexact_modules.dylib')).toBe(args);
    expect(armKey(args, ['let x = 1'], 'swiftc-6', '')).not.toBe(before(args, ['let x = 1'], 'swiftc-6', ''));
  }
  expect(armKey(probe, ['let x = 1'], 'swiftc-6', '')).toBe(armKey(probe, ['let x = 1'], 'swiftc-6', ''));
  expect(armKey(probe, ['let x = 2'], 'swiftc-6', '')).not.toBe(armKey(probe, ['let x = 1'], 'swiftc-6', ''));
});

test('relocating generated sources keeps private Swift arms only while all inputs match', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-arm-keys-'));
  const key = (run, { name = 'forma.swift', text = 'let x = 1', flag = '-O',
    swiftc = 'swift-6', sdk = '/sdk', target = 'arm64-apple-ios-simulator', extra = 'dependencies',
    authored = 'modules', userText = 'let y = 1', packageText = null, outside = false, packageSuffix = '' } = {}) => {
    const work = resolve(dir, run), linkRoot = resolve(work, 'link');
    const source = resolve(outside ? resolve(dir, 'other') : linkRoot, name);
    const user = resolve(dir, authored, 'User.swift');
    for (const path of [linkRoot, resolve(dir, 'other'), resolve(dir, authored)]) mkdirSync(path, { recursive: true });
    writeFileSync(source, text);
    writeFileSync(user, userText);
    const snapshot = snapshotSources([user], resolve(work, 'copies'));
    const packageDir = resolve(work, 'packages');
    const extraFiles = [];
    if (packageText !== null) {
      const pkg = resolve(packageDir, 'src-Pkg', '0-Pkg.swift');
      mkdirSync(resolve(packageDir, 'src-Pkg'), { recursive: true });
      writeFileSync(pkg, packageText);
      extraFiles.push(pkg);
    }
    const files = [source, ...snapshot.copies, ...extraFiles];
    const built = resolve(work, 'module.dylib');
    const packages = packageDir + packageSuffix;
    const args = armArgs(['swiftc', '-sdk', sdk, '-target', target, '-emit-library', flag, source, ...snapshot.copies,
      '-I', packages, '-I', resolve(packages, 'objc-ExactPkg_media_capture'), resolve(packages, 'ExactPackage.o'), '-o', built], built);
    const packageDirs = [packageDir, ...[true, false].flatMap(device =>
      rosterRoutes({ packageDir, device, missingSlice: () => false, platform: 'darwin' }).map(r => r.packages + '-probe'))];
    return armSourceKey(args, files, { built, snapshot, packageDir, packageDirs, linkRoot, swiftc, extra });
  };
  try {
    for (const name of ['forma.swift', 'ExactDataKeys-example.swift', 'ExactComposed-example.swift', 'ExactRosterProbe.swift'])
      expect(key('first', { name })).toBe(key('second', { name }));
    // Package sources that use #filePath compile separately with #sourceLocation and do not invalidate app modules.
    expect(key('first', { packageText: '#sourceLocation(file: "/pkg/Contacts.swift", line: 1)\nlet p = #filePath' }))
      .toBe(key('second', { packageText: '#sourceLocation(file: "/pkg/Contacts.swift", line: 1)\nlet p = #filePath' }));
    // An authored file in scratch or next to a package directory retains its path.
    expect(key('first', { name: 'Other.swift' })).not.toBe(key('second', { name: 'Other.swift' }));
    expect(key('first', { authored: 'first/packages-local' })).not.toBe(key('second', { authored: 'second/packages-local' }));
    expect(key('first', { userText: 'let p = #filePath' })).not.toBe(key('second', { userText: 'let p = #filePath' }));
    for (const packageSuffix of ['-macos-probe', '-simulator-probe', '-maccatalyst-probe', '-probe'])
      expect(key('first', { packageSuffix })).toBe(key('second', { packageSuffix }));
    expect(key('first', { packageSuffix: '-unrelated' })).not.toBe(key('second', { packageSuffix: '-unrelated' }));
    const before = key('first');
    for (const changed of [{ name: 'ExactRosterProbe.swift' }, { text: 'let x = 2' }, { flag: '-Onone' },
      { swiftc: 'swift-7' }, { sdk: '/sdk-2' }, { target: 'arm64-apple-ios' }, { extra: 'changed' },
      { authored: 'other-module' }, { userText: 'let y = 2' }, { outside: true }, { packageSuffix: '-macos-probe' }])
      expect(key('second', changed)).not.toBe(before);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('package probe keys follow the copied source, not the private build directory', () => {
  const key = (run, probe, { module = 'A', target = 'simulator', authored = '/app/Shared.swift' } = {}) => {
    const packageDir = resolve(tmpdir(), run, 'packages'), dir = packageDir + (probe ? '-probe' : '');
    const copied = resolve(packageDir, 'src-' + module, '0-Shared.swift');
    return packageKeyArgs(['swiftc', '-target', target, '-I', dir, copied, authored,
      resolve(dir, `adapter-${module}.swift`), '-o', resolve(dir, `${module}.o`)], dir, packageDir, new Set([copied]), module);
  };
  const app = key('first', false);
  expect(key('first', true)).toEqual(app);
  expect(key('second', true)).toEqual(app);
  expect(key('second', true, { target: 'macabi' })).not.toEqual(app);
  expect(key('second', true, { module: 'B' })).not.toEqual(app);
  expect(key('second', true, { authored: '/other/Shared.swift' })).not.toEqual(app);
});

test('package keys retain unrelated arguments even when they contain the private directory', () => {
  const dir = resolve(tmpdir(), 'packages');
  const other = ['-sdk', dir, '-I', dir + '-external', resolve(dir, 'User.swift'), `-DROOT=${dir}`];
  const outputs = ['-L', dir, '-emit-module-path', resolve(dir, 'M.swiftmodule'), '-o', resolve(dir, 'M.dylib')];
  const key = packageKeyArgs([...other, ...outputs], dir, dir, new Set(), 'M');
  expect(key.slice(0, other.length)).toEqual(other);
  expect(key.slice(other.length)).toEqual(['-L', '<dir>', '-emit-module-path', join('<dir>', 'M.swiftmodule'), '-o', join('<dir>', 'M.dylib')]);
});

test('workspace relocation keeps module-cache, ObjC, root, app, sound-object, and swift-package keys stable (#1612)', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-relocate-1612-'));
  try {
    const buildArmKey = (slot, { userText = 'let v = 1', objcHeader = 'int f(void);', soundHash = '0123456789abcdef' } = {}) => {
      const ws = resolve(dir, slot), root = resolve(ws, 'exact2'), appDir = resolve(ws, 'app');
      const linkRoot = resolve(ws, 'link'), swiftRootDir = resolve(ws, 'swift-pkgs'), pkgDir = resolve(ws, 'packages');
      const webCache = resolve(ws, 'cache', 'webarm-module-cache'), modCache = resolve(ws, 'cache', 'modules-module-cache');
      for (const d of [resolve(root, 'host/apple/modules'), resolve(root, 'host/apple/soundarm'), resolve(appDir, 'modules/apple'), linkRoot, swiftRootDir, pkgDir]) {
        mkdirSync(d, { recursive: true });
      }
      const seam = resolve(root, 'host/apple/modules/ExactNativeModule.swift');
      const header = resolve(root, 'host/apple/soundarm/sound_render.h');
      const soundObj = resolve(ws, 'arms', `sound_mixer-c-${soundHash}.o`);
      const user = resolve(appDir, 'modules/apple/View.swift');
      writeFileSync(seam, 'public enum Seam {}');
      writeFileSync(header, objcHeader);
      writeFileSync(user, userText);
      const snapshot = snapshotSources([user], resolve(ws, 'copies'));
      const built = resolve(ws, 'libexact_modules.dylib');
      const args = armArgs([
        'swiftc', '-sdk', '/sdk', '-target', 'arm64-apple-ios17.0',
        '-module-cache-path', modCache, `-fmodules-cache-path=${webCache}`,
        '-emit-library', '-O', seam, ...snapshot.copies,
        '-I', pkgDir, '-I', resolve(pkgDir, 'objc-ExactPkg_media_capture'), '-I', resolve(swiftRootDir, 'bin'),
        '-import-objc-header', header, soundObj,
        resolve(pkgDir, 'ExactPackage.o'), '-o', built,
      ], built);
      return armSourceKey(args, [seam, header, ...snapshot.copies], {
        built, snapshot, packageDir: pkgDir, packageDirs: [pkgDir], linkRoot, swiftc: 'swift-6', extra: '', root, appDir, swiftRootDir,
      });
    };
    expect(buildArmKey('ws-a')).toBe(buildArmKey('ws-b'));
    expect(buildArmKey('ws-a', { soundHash: 'fedcba9876543210' })).not.toBe(buildArmKey('ws-b'));
    expect(buildArmKey('ws-a', { userText: 'let p = #filePath' })).not.toBe(buildArmKey('ws-b', { userText: 'let p = #filePath' }));

    // ObjC package keys: -I <dir>/objc-<M>, <dir>/<M>_objc_0.o, -fmodules-cache-path=, and exact2 root/app header dirs normalize.
    const pkgKey = (slot, { pathSensitive = false } = {}) => {
      const ws = resolve(dir, slot), root = resolve(ws, 'exact2'), appDir = resolve(ws, 'app'), swiftRootDir = resolve(ws, 'swift-pkgs');
      const packageDir = resolve(ws, 'tmp-build', 'packages'), outDir = packageDir + '-probe';
      const copy = resolve(packageDir, 'src-Media', '0-Media.swift');
      const headerDir = resolve(root, 'packages/media/apple');
      const objcSrc = resolve(root, 'packages/media/apple/Bridge.m');
      const args = [
        '--sdk', 'iphoneos', 'clang', '-O2', '-fmodules',
        `-fmodules-cache-path=${resolve(ws, 'cache/modules-module-cache')}`,
        '-module-cache-path', resolve(ws, 'cache/modules-module-cache'),
        '-I', resolve(outDir, 'objc-Media'), '-I', headerDir,
        '-I', resolve(swiftRootDir, 'bin'), '-c', objcSrc,
        copy, resolve(outDir, 'Media_objc_0.o'), '-o', resolve(outDir, 'Media.dylib'),
      ];
      return packageKeyArgs(args, outDir, packageDir, new Set([copy]), 'Media', { root, appDir, swiftRootDir, pathSensitive });
    };
    expect(pkgKey('ws-a')).toEqual(pkgKey('ws-b'));
    expect(pkgKey('ws-a', { pathSensitive: true })).not.toEqual(pkgKey('ws-b', { pathSensitive: true }));

    // A Linux build emits only its simulator route; an iOS build on darwin keeps all three.
    expect(rosterRoutes({ tv: false, device: true, packageDir: '/b/packages', missingSlice: () => undefined, platform: 'linux' }))
      .toEqual([{ via: 'iOS Simulator', variant: true, lacking: undefined, packages: '/b/packages-simulator' }]);
    expect(rosterRoutes({ tv: true, device: true, packageDir: '/b/packages', missingSlice: () => undefined, platform: 'linux' }))
      .toEqual([{ via: 'tvOS Simulator', variant: true, lacking: undefined, packages: '/b/packages-simulator' }]);
    expect(rosterRoutes({ tv: false, device: true, packageDir: '/b/packages', missingSlice: () => undefined, platform: 'darwin' })
      .map(r => r.via)).toEqual(['Mac Catalyst', 'iOS Simulator', 'macOS']);

    // staleModuleCache recognizes both Swift (-module-cache-path) and Clang (-fmodules-cache-path=).
    const msg = "fatal error: file.pcm was compiled with module cache path '/old' but the path is currently '/new'";
    expect(staleModuleCache(['swiftc', '-module-cache-path', '/new/swift'], msg)).toBe('/new/swift');
    expect(staleModuleCache(['clang', '-fmodules-cache-path=/new/clang'], msg)).toBe('/new/clang');
    expect(staleModuleCache(['clang', '-fmodules-cache-path=/new/clang'], 'unrelated error')).toBeNull();
    expect(normalizeModuleCacheArgs(['-module-cache-path', '/a', '-fmodules-cache-path=/b', '-O']))
      .toEqual(['-module-cache-path', '<module-cache>', '-fmodules-cache-path=<module-cache>', '-O']);

    // contentStamp tracks file bytes and relative slice paths regardless of mtime or directory prefix.
    const f1 = resolve(dir, 'a/Lib'), f2 = resolve(dir, 'b/Lib');
    mkdirSync(resolve(dir, 'a'), { recursive: true }); mkdirSync(resolve(dir, 'b'), { recursive: true });
    writeFileSync(f1, 'binary-bytes'); writeFileSync(f2, 'binary-bytes');
    utimesSync(f1, 1000, 1000); utimesSync(f2, 9999, 9999);
    expect(contentStamp([['Foo.framework/Headers/a/Foo.h', f1]])).toEqual(contentStamp([['Foo.framework/Headers/a/Foo.h', f2]]));
    expect(contentStamp([['Foo.framework/Headers/a/Foo.h', f1]])).not.toEqual(contentStamp([['Foo.framework/Headers/b/Foo.h', f2]]));
    writeFileSync(f2, 'changed-bytes');
    expect(contentStamp([f1])).not.toEqual(contentStamp([f2]));

    // -fmodule-map-file=, relocated XCFramework -F, -import-objc-header, and #sourceLocation() resets normalize soundly.
    const fwKey = (slot, body = 'let x = 1') => {
      const ws = resolve(dir, slot), root = resolve(ws, 'exact2'), appDir = resolve(ws, 'app'), swiftRootDir = resolve(ws, 'swift-pkgs');
      const linkRoot = resolve(ws, 'link'), packageDir = resolve(ws, 'tmp/packages'), built = resolve(ws, 'out.dylib');
      const user = resolve(appDir, 'modules/apple/User.swift');
      mkdirSync(dirname(user), { recursive: true }); writeFileSync(user, body);
      const snapshot = snapshotSources([user], resolve(ws, 'copies'));
      const args = ['swiftc', '-F', resolve(appDir, 'modules/apple/Map.xcframework/ios-arm64'),
        '-Xcc', `-fmodule-map-file=${resolve(swiftRootDir, 'include/module.modulemap')}`, ...snapshot.copies, '-o', built];
      return armSourceKey(args, snapshot.copies, { built, snapshot, packageDir, packageDirs: [packageDir], linkRoot, swiftc: 'swift-6', extra: '', root, appDir, swiftRootDir });
    };
    expect(fwKey('fw-a')).toBe(fwKey('fw-b'));
    expect(fwKey('fw-a', '#sourceLocation(file: "M/F.swift", line: 1)\n#sourceLocation()\nlet p = #filePath'))
      .not.toBe(fwKey('fw-b', '#sourceLocation(file: "M/F.swift", line: 1)\n#sourceLocation()\nlet p = #filePath'));

    // hasIntentSignal detects AppIntents/protocols and stays false for ordinary view Swift.
    const plain = resolve(dir, 'Plain.swift'), intent = resolve(dir, 'Intent.swift');
    writeFileSync(plain, 'import UIKit\nfinal class MyView: UIView {}');
    writeFileSync(intent, 'import AppIntents\nstruct RunAction: AppIntent {}');
    expect(hasIntentSignal([plain], gathered)).toBe(false);
    expect(hasIntentSignal([plain, intent], gathered)).toBe(true);

    // nativeIntentModule hits its cache across each build's own snapshot of the sources (build.mjs `snapshotSources`).
    // The compiler writes `file` on a type, its properties and their wrappers; a macro's expansion is no path.
    const intentDir = resolve(dir, 'native-intents');
    const bin = resolve(dir, 'libexact_modules.dylib');
    writeFileSync(bin, 'fake-dylib');
    const macro = '@__swiftmacro_15ExactAppModules9RunIntentV5title16ComputedPropertyfMp_.swift';
    let invokes = 0, located = null;
    const fakeRunApple = (_cmd, args) => {
      invokes++;
      const constPath = args[args.indexOf('-emit-const-values-path') + 1];
      expect(constPath).toBeTruthy();
      expect(args.indexOf('-const-gather-protocols-file')).toBeGreaterThan(-1);
      const src = args.find(a => a.endsWith('User.swift'));
      writeFileSync(constPath, JSON.stringify([{ file: located ?? src, mangledTypeName: 'RunIntent', typeName: 'ExactAppModules.RunIntent', properties: [
        { label: '_count', file: realpathSync(src), propertyWrappers: [{ type: 'AppIntents.IntentParameter', file: src }] }, { label: 'title', file: macro }] }]));
    };
    const snapshot = build => {
      const src = resolve(dir, build, 'User.swift');
      mkdirSync(dirname(src), { recursive: true }); writeFileSync(src, 'struct RunIntent {}');
      return src;
    };
    const intentFor = (src, stamp = '') => nativeIntentModule({ moduleName: 'ExactAppModules', binary: bin, sources: [src],
      args: ['swiftc', '-module-cache-path', resolve(dirname(src), 'cache'), '-o', resolve(dirname(src), 'out.dylib'), src],
      stamp, directory: intentDir, swiftc: 'swift-6', runApple: fakeRunApple });
    const files = ({ values }) => {
      const named = [];
      JSON.parse(readFileSync(values, 'utf8'), (key, value) => { if (key === 'file') named.push(value); return value; });
      return named.sort();
    };
    const srcA = snapshot('tmp-a'), firstIntent = intentFor(srcA);
    const template = firstIntent.values.replace(/\.swiftconstvalues$/, '.template.swiftconstvalues');
    expect(files(firstIntent)).toEqual([srcA, srcA, srcA, macro].sort());
    expect(readFileSync(template, 'utf8')).not.toContain(dir);
    rmSync(dirname(srcA), { recursive: true });
    const srcB = snapshot('tmp-b');
    expect(files(intentFor(srcB))).toEqual([srcB, srcB, srcB, macro].sort());
    expect(invokes).toBe(1);
    expect(files(intentFor(srcB, 'pkg-v2'))).toEqual([srcB, srcB, srcB, macro].sort());
    expect(invokes).toBe(2);
    // A template an older Exact wrote kept nested paths into a directory since removed. A template that names a file
    // by any path, absolute or relative, or by an index past the sources is compiled again.
    const stale = [nested => { delete nested.__sourceIndex; nested.file = srcA; }, nested => { delete nested.__sourceIndex; nested.file = 'tmp-a/User.swift'; },
      nested => { nested.__sourceIndex = 1; }];
    for (const poison of stale) {
      const cached = JSON.parse(readFileSync(template, 'utf8'));
      poison(cached[0].properties[0]); writeFileSync(template, JSON.stringify(cached));
      expect(files(intentFor(srcB))).toEqual([srcB, srcB, srcB, macro].sort());
      expect(readFileSync(template, 'utf8')).not.toContain('tmp-a');
    }
    expect(invokes).toBe(2 + stale.length);
    // A file that is none of the sources, as a `#sourceLocation` names, serves the build that compiled it and is not
    // kept: the next build compiles again.
    located = resolve(dir, 'generated/Intents.swift.gyb');
    for (const build of [1, 2]) {
      const placed = intentFor(srcB, 'located');
      expect(files(placed)).toEqual([located, srcB, srcB, macro].sort());
      expect(existsSync(placed.values.replace(/\.swiftconstvalues$/, '.template.swiftconstvalues'))).toBe(false);
      expect(invokes).toBe(2 + stale.length + build);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('snapshotSources preserves mtime of unchanged files and prunes removed ones', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-snapshot-mtime-'));
  try {
    const a = resolve(dir, 'A.swift'), b = resolve(dir, 'B.swift'), out = resolve(dir, 'copies');
    writeFileSync(a, 'let a = 1\n');
    writeFileSync(b, 'let b = 2\n');
    const first = snapshotSources([a, b], out);
    const past = new Date(Date.now() - 60_000);
    utimesSync(first.copies[0], past, past);
    const mtimeBefore = statSync(first.copies[0]).mtimeMs;
    // Unchanged A keeps its mtime; removed B is pruned from `copies`.
    const second = snapshotSources([a], out);
    expect(second.copies).toEqual([first.copies[0]]);
    expect(statSync(second.copies[0]).mtimeMs).toBe(mtimeBefore);
    expect(existsSync(first.copies[1])).toBe(false);
    // Changing A updates the copy.
    writeFileSync(a, 'let a = 2\n');
    snapshotSources([a], out);
    expect(readFileSync(second.copies[0], 'utf8')).toBe('let a = 2\n');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('prepareIncrementalSwiftDir prunes stale artifacts and wipes on stamp change', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-inc-dir-'));
  try {
    const inc = resolve(dir, 'inc');
    const a = resolve(dir, 'A.swift'), b = resolve(dir, 'B.swift');
    const stamp1 = { swiftc: 'swift-6.2', sdkName: 'macosx', target: ['-target', 'arm64-apple-macosx14.0'], optimization: '-O', frameworkStamp: '[]', packageStamp: '' };
    const first = prepareIncrementalSwiftDir(inc, [a, b], stamp1);
    expect(first.args.slice(0, 3)).toEqual(['-incremental', '-enable-batch-mode', '-output-file-map']);
    const map1 = JSON.parse(readFileSync(first.mapPath, 'utf8'));
    expect(map1['']['swift-dependencies']).toBe(resolve(inc, 'master.swiftdeps'));
    expect(map1[a].object.endsWith('.o')).toBe(true);
    expect(map1[b].object.endsWith('.o')).toBe(true);
    // Simulate compiler outputs for A, B, and master.
    writeFileSync(resolve(inc, 'master.swiftdeps'), 'master');
    for (const entry of [map1[a], map1[b]]) {
      writeFileSync(entry.object, 'obj');
      writeFileSync(entry.dependencies, 'dep');
      writeFileSync(entry['swift-dependencies'], 'sdep');
      writeFileSync(entry.object.replace(/\.o$/, '.dia'), 'dia');
    }
    // Removing B prunes B's .o/.d/.swiftdeps/.dia while keeping A's and master.swiftdeps.
    const second = prepareIncrementalSwiftDir(inc, [a], stamp1);
    expect(existsSync(map1[a].object)).toBe(true);
    expect(existsSync(resolve(inc, 'master.swiftdeps'))).toBe(true);
    expect(existsSync(map1[b].object)).toBe(false);
    expect(existsSync(map1[b].dependencies)).toBe(false);
    expect(existsSync(map1[b]['swift-dependencies'])).toBe(false);
    expect(existsSync(map1[b].object.replace(/\.o$/, '.dia'))).toBe(false);
    // Unchanged map text preserves map file mtime.
    expect(second.stems.size).toBe(1);
    // Changing any stamp field (compiler, SDK, target, optimization, framework/package stamp) wipes the directory.
    const stamp2 = { ...stamp1, optimization: '-Onone' };
    prepareIncrementalSwiftDir(inc, [a], stamp2);
    expect(existsSync(map1[a].object)).toBe(false);
    expect(existsSync(resolve(inc, 'master.swiftdeps'))).toBe(false);
    // appModuleIncrementalConfig disables incremental mode for production, distribution, or <=1 source.
    const baseCfg = { production: false, distribution: false, moduleSources: [a, b], linkRoot: dir, sdkName: 'macosx', target: ['-target', 'arm64-apple-macosx14.0'], optimization: '-O', swiftc: 'swift-6', frameworkStamp: '[]', packageStamp: '' };
    expect(appModuleIncrementalConfig(baseCfg)?.dir).toContain('module-incremental');
    expect(appModuleIncrementalConfig({ ...baseCfg, production: true })).toBeNull();
    expect(appModuleIncrementalConfig({ ...baseCfg, distribution: true })).toBeNull();
    expect(appModuleIncrementalConfig({ ...baseCfg, moduleSources: [a] })).toBeNull();
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('the app module reads its package stamp only once the packages are placed', async () => {
  // build.mjs's app-module block, run with placement held: the stamp hashes each placed package dylib, so a read
  // before placement settles opens a file not yet written (ENOENT on ExactPkg_<package>.dylib for any app with a package).
  const source = readFileSync(resolve(import.meta.dir, 'build.mjs'), 'utf8');
  const start = source.indexOf('  let packageFrameworksAdded = false;\n'), endText = 'if (appModuleTask) background.push(appModuleTask);';
  expect(start).toBeGreaterThan(-1);
  const body = source.slice(start, source.indexOf(endText, start) + endText.length);
  let placed = false, release;
  const stamps = [], armed = [];
  const env = { packageDir: '/build/packages', background: [], moduleLibraries: [], packageFrameworks: [], ios: true, device: true, tv: false,
    app: {}, sdk: '/sdk', macTarget: [], modulesBuilt: '/build/libexact_modules.dylib', iosArch: 'arm64', macArch: 'arm64',
    production: false, distribution: false, moduleSources: ['/a.swift', '/b.swift'], linkRoot: '/link', sdkName: 'iphoneos', swiftc: 'swiftc',
    packageSources: [], appModuleIncrementalConfig, swiftOptimization: () => '-Onone', moduleTripleFor: () => 'arm64-apple-ios17.0',
    frameworkStamp: () => 'frameworks', moduleArgs: () => ['swiftc'],
    placePackages: () => new Promise(accept => { release = () => { placed = true; accept(); }; }),
    packageStamp: dir => { if (!placed) throw new Error(`ENOENT: no such file or directory, open '${dir}/ExactPkg_alarms.dylib'`); stamps.push(dir); return 'placed'; },
    arm: (args, sources, built, stamp, own, optional, prepare, options) => () => { armed.push({ stamp, incremental: options.incremental }); return Promise.resolve(true); },
  };
  const task = new Function('env', `const {${Object.keys(env).join(',')}} = env; ${body}\nreturn appModuleTask;`)(env);
  expect(stamps).toEqual([]);
  release(); await task;
  expect(stamps.length).toBeGreaterThan(0);
  expect(armed).toHaveLength(1);
  expect(armed[0].stamp).toBe('frameworksplaced');
  expect(armed[0].incremental.stamp.packageStamp).toBe('placed');
});

test('incremental swiftc module build speeds up one-line edits and drops symbols of deleted files', () => {
  if (process.platform !== 'darwin') return;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-inc-swiftc-'));
  try {
    const authoredDir = resolve(dir, 'authored');
    const snapDir = resolve(dir, 'snapshot');
    const incDir = resolve(dir, 'incremental');
    const modCache = resolve(dir, 'module-cache');
    mkdirSync(authoredDir, { recursive: true });
    // Generate a shared types file + 18 feature files + Entry + Removable (21 files total).
    let shared = '';
    for (let i = 0; i < 60; i++) {
      const n = String(i).padStart(3, '0');
      shared += `public struct Model${n} {\n  public var a: Int64\n  public var b: Int64\n  public init(_ seed: Int64) { self.a = seed &+ 1; self.b = seed &+ 2 }\n  public var score: Int64 { a &+ b }\n}\n`;
    }
    writeFileSync(resolve(authoredDir, 'Shared.swift'), shared);
    const featureFiles = [];
    for (let i = 0; i < 18; i++) {
      const f = String(i).padStart(2, '0'), m = String(i).padStart(3, '0');
      const file = resolve(authoredDir, `Feature${f}.swift`);
      writeFileSync(file, `public func feature${f}(_ x: Int64) -> Int64 { Model${m}(x).score &+ 0 }\n`);
      featureFiles.push(file);
    }
    const entryFile = resolve(authoredDir, 'Entry.swift');
    writeFileSync(entryFile, '@_cdecl("fixture_entry")\npublic func fixtureEntry() -> Int64 {\n  var total: Int64 = 0\n'
      + Array.from({ length: 18 }, (_, i) => `  total &+= feature${String(i).padStart(2, '0')}(${i})\n`).join('')
      + '  return total\n}\n');
    const removableFile = resolve(authoredDir, 'Removable.swift');
    writeFileSync(removableFile, '@_cdecl("removable_marker")\npublic func removableMarker() -> Int64 { 42 }\n');

    const arch = process.arch === 'arm64' ? 'arm64' : 'x86_64';
    const targetArgs = ['-target', `${arch}-apple-macosx14.0`];
    const swiftcVersion = spawnSync('xcrun', ['--sdk', 'macosx', 'swiftc', '--version'], { encoding: 'utf8' }).stdout ?? '';
    const stamp = { swiftc: swiftcVersion, sdkName: 'macosx', target: targetArgs, optimization: '-O', frameworkStamp: '[]', packageStamp: '' };
    const dylib = resolve(dir, 'libexact_modules.dylib');
    const compile = (authoredFiles) => {
      const snap = snapshotSources(authoredFiles, snapDir);
      const inc = prepareIncrementalSwiftDir(incDir, snap.copies, stamp);
      const t0 = performance.now();
      const r = spawnSync('xcrun', [
        '--sdk', 'macosx', 'swiftc',
        '-module-cache-path', modCache,
        '-parse-as-library', '-emit-library', '-O', '-swift-version', '5',
        '-module-name', 'ExactAppModules',
        ...snap.copies, ...targetArgs, ...inc.args,
        '-o', dylib,
      ], { encoding: 'utf8' });
      const elapsedMs = performance.now() - t0;
      if (r.status !== 0) throw new Error(`swiftc failed (${r.status}): ${r.stderr}`);
      return { elapsedMs, snap, inc };
    };
    const symbols = () => spawnSync('nm', ['-gU', dylib], { encoding: 'utf8' }).stdout ?? '';

    const allFiles = [resolve(authoredDir, 'Shared.swift'), ...featureFiles, entryFile, removableFile];
    // 1. Initial build populates incremental directory and exports both symbols.
    const first = compile(allFiles);
    const map1 = JSON.parse(readFileSync(first.inc.mapPath, 'utf8'));
    const sharedObj = map1[first.snap.copies[0]].object;
    const feature0Obj = map1[first.snap.copies[1]].object;
    const removableObj = map1[first.snap.copies.at(-1)].object;
    expect(existsSync(sharedObj)).toBe(true);
    expect(existsSync(removableObj)).toBe(true);
    expect(symbols()).toContain('_fixture_entry');
    expect(symbols()).toContain('_removable_marker');

    // Backdate unchanged object mtimes slightly so we can verify only Feature00.o is rewritten.
    const past = new Date(Date.now() - 10_000);
    utimesSync(sharedObj, past, past);
    const sharedMtimeBefore = statSync(sharedObj).mtimeMs;

    // 2. One-line edit to Feature00.swift: Shared.o stays untouched while Feature00.o rebuilds.
    writeFileSync(featureFiles[0], 'public func feature00(_ x: Int64) -> Int64 { Model000(x).score &+ 7 }\n');
    const second = compile(allFiles);
    expect(statSync(sharedObj).mtimeMs).toBe(sharedMtimeBefore);
    expect(statSync(feature0Obj).mtimeMs).toBeGreaterThan(sharedMtimeBefore);
    expect(second.elapsedMs).toBeLessThan(first.elapsedMs);

    // 3. Deleting Removable.swift prunes its .o/.swiftdeps/.d and removes `_removable_marker` from the dylib.
    const withoutRemovable = allFiles.slice(0, -1);
    compile(withoutRemovable);
    expect(existsSync(removableObj)).toBe(false);
    expect(symbols()).toContain('_fixture_entry');
    expect(symbols()).not.toContain('_removable_marker');
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);
