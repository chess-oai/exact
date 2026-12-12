// Apple native framework/library propagation from Rust staticlib builds (#3921).
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { buildCommand, cargoDiagnosticFilter } from '../../scripts/cargo-check.mjs';
import {
  appleRustLinkArgs,
  appleXcodeLinkSetting,
  assertCapabilityFrameworks,
  captureArchiveNativeLibs,
  extractNativeStaticLibs,
  filterAppleRustLinkFlags,
  loadedDylibs,
  nativeStaticLibsFromBuilders,
  nativeStaticLibsPath,
  parseNativeStaticLibs,
  readNativeStaticLibs,
  resolveArchiveNativeLibs,
  writeNativeStaticLibs,
} from './link.mjs';
import { moduleTripleFor } from './build.mjs';

test('parseNativeStaticLibs deduplicates, drops baseline Darwin/ExactCore libs, upgrades weak refs, and rejects unsafe tokens', () => {
  const raw = [
    '-framework CoreFoundation -framework Foundation -framework CoreGraphics -framework ImageIO',
    '-lSystem -lc -lm -lobjc -lc++',
    '-weak_framework SystemConfiguration -framework "CoreWLAN" -framework SystemConfiguration',
    '-weak-lresolv -lz -lresolv -l bz2 -weak-lcompression',
    '/tmp/evil.dylib -Wl,-rpath,/tmp -framework ../Escape -lbad/name',
  ];
  assert.deepEqual(parseNativeStaticLibs(raw), [
    '-framework', 'SystemConfiguration',
    '-framework', 'CoreWLAN',
    '-lresolv',
    '-lz',
    '-lbz2',
    '-weak-lcompression',
  ]);
  assert.deepEqual(
    parseNativeStaticLibs('-framework PhotosUI -framework AuthenticationServices -framework SystemConfiguration'),
    ['-framework', 'PhotosUI', '-framework', 'AuthenticationServices', '-framework', 'SystemConfiguration'],
  );
});

test('nativeStaticLibsFromBuilders extracts non-static build-script libraries and ignores bundled statics', () => {
  const flags = nativeStaticLibsFromBuilders([
    { libraries: ['static=exact_sqlite_apple', 'static:+bundle=sqlite3', 'c++', 'framework=CoreFoundation'] },
    { libraries: ['framework=SystemConfiguration', 'framework:+weak=CoreWLAN', 'dylib=z', 'resolv', 'static:-bundle=custom'] },
  ]);
  assert.deepEqual(flags, ['-framework', 'SystemConfiguration', '-weak_framework', 'CoreWLAN', '-lz', '-lresolv', '-lcustom']);
});

test('extractNativeStaticLibs reads streamed relay messages, Cargo JSON diagnostics, and ANSI stderr', () => {
  assert.deepEqual(
    extractNativeStaticLibs([{ reason: 'exact-native-static-libs', libs: '-framework SystemConfiguration -lresolv' }]),
    { found: true, flags: ['-framework', 'SystemConfiguration', '-lresolv'] },
  );
  assert.deepEqual(
    extractNativeStaticLibs([{ reason: 'compiler-message', message: { level: 'note', message: 'native-static-libs: -lSystem -framework IOKit' } }]),
    { found: true, flags: ['-framework', 'IOKit'] },
  );
  assert.deepEqual(
    extractNativeStaticLibs([], '\x1b[1;32mnote\x1b[0m: native-static-libs: -lSystem -lz\n'),
    { found: true, flags: ['-lz'] },
  );
  assert.deepEqual(extractNativeStaticLibs([], ''), { found: false, flags: [] });
});

test('filterAppleRustLinkFlags omits a package library already linked by appleLinkArgs and formats swift/xcodebuild flags', () => {
  const flags = ['-framework', 'SystemConfiguration', '-lvault', '-framework', 'vault', '-lresolv'];
  assert.deepEqual(filterAppleRustLinkFlags(flags, { link: 'vault' }), ['-framework', 'SystemConfiguration', '-lresolv']);
  assert.deepEqual(appleRustLinkArgs(flags, { link: 'vault' }), [
    '-Xlinker', '-framework', '-Xlinker', 'SystemConfiguration', '-Xlinker', '-lresolv',
  ]);
  assert.deepEqual(appleXcodeLinkSetting(flags, { link: 'vault' }), ['OTHER_LDFLAGS=$(inherited) -framework SystemConfiguration -lresolv']);
  assert.deepEqual(appleXcodeLinkSetting(['-lvault'], { link: 'vault' }), []);
});

test('filterAppleRustLinkFlags drops clang\'s compiler runtime, which the linker cannot find by name', () => {
  // As webrtc-sys's cc build reports it for an iOS simulator staticlib.
  const flags = ['-framework', 'AVFoundation', '-lclang_rt.iossim', '-weak-lclang_rt.osx', '-lc++abi'];
  assert.deepEqual(filterAppleRustLinkFlags(flags), ['-framework', 'AVFoundation', '-lc++abi']);
});

test('cargoDiagnosticFilter captures native-static-libs notes and suppresses only those notes when requested', () => {
  let kept = '';
  const captured = [];
  const filter = cargoDiagnosticFilter(chunk => { kept += chunk; }, { onNativeStaticLibs: line => captured.push(line) });
  filter.write('   Compiling demo v0.1.0 (/tmp/demo)\n');
  filter.write('note: link against the following native artifacts when linking against this static library. The order and any duplication can be significant on some platforms\n\n');
  filter.write('note: native-static-libs: -lSystem -framework SystemConfiguration -lresolv\n\n');
  filter.write('warning: unused variable: `x`\n');
  filter.end();
  assert.deepEqual(captured, ['-lSystem -framework SystemConfiguration -lresolv']);
  assert.equal(kept, '   Compiling demo v0.1.0 (/tmp/demo)\nwarning: unused variable: `x`\n');
});

test('sidecar cache keys native-static-libs by archive SHA-256 and recovers when a fresh archive lacks a sidecar', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-native-libs-cache-'));
  try {
    const archive = resolve(dir, 'libdemo.a');
    writeFileSync(archive, 'archive-v1');
    const sha1 = createHash('sha256').update('archive-v1').digest('hex');
    const resolved = resolveArchiveNativeLibs({
      archive,
      sha256: sha1,
      messages: [{ reason: 'exact-native-static-libs', libs: '-lSystem -framework SystemConfiguration' }],
    });
    assert.deepEqual(resolved, ['-framework', 'SystemConfiguration']);
    assert.equal(existsSync(nativeStaticLibsPath(archive)), true);
    assert.deepEqual(readNativeStaticLibs(archive, sha1), ['-framework', 'SystemConfiguration']);
    assert.deepEqual(resolveArchiveNativeLibs({ archive, sha256: sha1, messages: [] }), ['-framework', 'SystemConfiguration']);

    // Mutating the archive invalidates the stale sidecar.
    writeFileSync(archive, 'archive-v2');
    const sha2 = createHash('sha256').update('archive-v2').digest('hex');
    assert.equal(readNativeStaticLibs(archive, sha2), null);

    // A fresh archive with no diagnostic replay and no matching sidecar triggers one relink to capture flags.
    let calls = 0;
    const recovered = captureArchiveNativeLibs(archive, () => {
      calls++;
      if (calls === 1) {
        return {
          stdout: JSON.stringify({ reason: 'compiler-artifact', fresh: true, filenames: [archive] }) + '\n',
          stderr: '',
        };
      }
      assert.equal(existsSync(archive), false, 'stale archive is removed before the single recovery relink');
      writeFileSync(archive, 'archive-v2');
      return {
        stdout: [
          JSON.stringify({ reason: 'compiler-artifact', fresh: false, filenames: [archive] }),
          JSON.stringify({ reason: 'exact-native-static-libs', libs: '-lSystem -framework CoreWLAN' }),
        ].join('\n') + '\n',
        stderr: '',
      };
    });
    assert.equal(calls, 2);
    assert.deepEqual(recovered, ['-framework', 'CoreWLAN']);
    assert.deepEqual(readNativeStaticLibs(archive, sha2), ['-framework', 'CoreWLAN']);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test.skipIf(process.platform !== 'darwin')('sharedWidgetCore forwards archive nativeLibs and relinks when they change', async () => {
  const { sharedWidgetCore } = await import('./widgets.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-widget-native-libs-'));
  const run = (command, args) => { const r = spawnSync(command, args, { encoding: 'utf8' }); assert.equal(r.status, 0, r.stderr); return r; };
  try {
    const bin = resolve(dir, 'bin'), base = resolve(dir, 'core'), source = resolve(dir, 'core.c');
    const triple = moduleTripleFor({ manifest: {} }, true);
    const prepared = { base, args: [], triple, platform: 'ios', device: false, framework: resolve(base, 'ExactCore.framework'), xcframework: resolve(base, 'ExactCore.xcframework') };
    const exactCoreCalls = [];
    const runApple = (command, args) => {
      if (command !== 'swift') return run(command, args);
      if (args.includes('--show-bin-path')) return { stdout: bin };
      if (args.includes('ExactCore')) {
        exactCoreCalls.push(args);
        run('xcrun', ['--sdk', 'iphonesimulator', 'clang', '-target', triple, '-dynamiclib', source, '-o', resolve(bin, 'libExactCore.dylib')]);
      }
      return { stdout: '' };
    };
    for (const name of ['ExactCore', 'ExactSnapshot']) {
      mkdirSync(resolve(bin, 'Modules', `${name}.swiftmodule`), { recursive: true });
      writeFileSync(resolve(bin, 'Modules', `${name}.swiftmodule`, 'arm64-apple-ios-simulator.swiftmodule'), `${name} module`);
    }
    writeFileSync(source, 'int exact_core_sym(void) { return 7; }\n');
    const archive = resolve(dir, 'libfixture.a');
    writeFileSync(archive, 'same-archive-bytes');
    const sha = createHash('sha256').update('same-archive-bytes').digest('hex');
    writeNativeStaticLibs(archive, sha, ['-framework', 'SystemConfiguration']);

    const app = { id: 'com.exact.widgetlibs', manifest: {} };
    // Omitting nativeLibs reads the archive's SHA-256-verified sidecar.
    sharedWidgetCore({ app, prepared, libDir: dir, crate: 'fixture', env: process.env, runApple });
    assert.deepEqual(
      exactCoreCalls[0].slice(0, 4),
      ['-Xlinker', '-framework', '-Xlinker', 'SystemConfiguration'],
    );
    const stampBefore = readFileSync(resolve(base, 'archive'), 'utf8');

    // Changing nativeLibs invalidates the digest even when the archive bytes stay identical.
    sharedWidgetCore({ app, prepared, libDir: dir, crate: 'fixture', env: process.env, runApple, nativeLibs: ['-framework', 'SystemConfiguration', '-lresolv'] });
    const stampAfter = readFileSync(resolve(base, 'archive'), 'utf8');
    assert.notEqual(stampBefore, stampAfter);
    assert.deepEqual(
      exactCoreCalls[1].slice(0, 6),
      ['-Xlinker', '-framework', '-Xlinker', 'SystemConfiguration', '-Xlinker', '-lresolv'],
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);

test.skipIf(process.platform !== 'darwin')('SwiftPM links Rust staticlibs using build.rs, inline #[link], warm caches, and enforces assertCapabilityFrameworks (#3921)', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-rust-frameworks-e2e-'));
  const targetDir = resolve(dir, 'cargo-target');
  const buildStaticlib = (crateName, { buildRs = null, libRs }) => {
    const crateDir = resolve(dir, crateName);
    mkdirSync(resolve(crateDir, 'src'), { recursive: true });
    writeFileSync(resolve(crateDir, 'Cargo.toml'), `[package]\nname = "${crateName}"\nversion = "0.1.0"\nedition = "2021"\n[lib]\ncrate-type = ["staticlib"]\n`);
    if (buildRs) writeFileSync(resolve(crateDir, 'build.rs'), buildRs);
    writeFileSync(resolve(crateDir, 'src/lib.rs'), libRs);
    const archive = resolve(targetDir, 'debug', `lib${crateName.replace(/-/g, '_')}.a`);
    const env = { ...process.env, CARGO_TARGET_DIR: targetDir, MACOSX_DEPLOYMENT_TARGET: '14.0' };
    const app = { name: crateName, workspace: crateDir };
    const runCargo = () => buildCommand(
      'cargo',
      ['rustc', '--crate-type', 'staticlib', '--lib', '--message-format=json-render-diagnostics', '--', '--print', 'native-static-libs'],
      app,
      env,
      'inherit',
    );
    const flags = captureArchiveNativeLibs(archive, runCargo);
    return { archive, crateDir, env, flags, runCargo };
  };
  const linkSwiftPM = (pkgName, libName, extraArgs = []) => {
    const pkgDir = resolve(dir, pkgName);
    const scratch = resolve(pkgDir, '.build');
    mkdirSync(resolve(pkgDir, 'Sources/App'), { recursive: true });
    writeFileSync(resolve(pkgDir, 'Package.swift'), `// swift-tools-version: 5.9
import PackageDescription
let package = Package(
    name: "${pkgName}",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "App", targets: ["App"])],
    targets: [
        .executableTarget(
            name: "App",
            linkerSettings: [.unsafeFlags(["-L", ${JSON.stringify(resolve(targetDir, 'debug'))}]), .linkedLibrary(${JSON.stringify(libName)})]
        ),
    ]
)
`);
    writeFileSync(resolve(pkgDir, 'Sources/App/main.swift'), '@_silgen_name("probe_entry") func probe_entry() -> UnsafeRawPointer?\n_ = probe_entry()\n');
    const result = spawnSync('swift', ['build', '--package-path', pkgDir, '--scratch-path', scratch, ...extraArgs, '--product', 'App'], {
      encoding: 'utf8',
      env: { ...process.env, MACOSX_DEPLOYMENT_TARGET: '14.0' },
    });
    const binPath = result.status === 0
      ? spawnSync('swift', ['build', '--package-path', pkgDir, '--scratch-path', scratch, '--show-bin-path'], { encoding: 'utf8' }).stdout.trim()
      : null;
    return { result, executable: binPath ? resolve(binPath, 'App') : null };
  };

  try {
    // (a) build.rs cargo:rustc-link-lib=framework=SystemConfiguration + dylib=z
    const viaBuildRs = buildStaticlib('probe_buildrs', {
      buildRs: 'fn main() {\n    println!("cargo:rustc-link-lib=framework=SystemConfiguration");\n    println!("cargo:rustc-link-lib=dylib=z");\n}\n',
      libRs: `extern "C" {
    fn SCDynamicStoreCopyProxies(store: *const core::ffi::c_void) -> *const core::ffi::c_void;
    fn zlibVersion() -> *const core::ffi::c_char;
}
#[no_mangle]
pub unsafe extern "C" fn probe_entry() -> *const core::ffi::c_void {
    let _ = zlibVersion();
    SCDynamicStoreCopyProxies(core::ptr::null())
}\n`,
    });
    assert.ok(viaBuildRs.flags.includes('-framework'));
    assert.ok(viaBuildRs.flags.includes('SystemConfiguration'));
    assert.ok(viaBuildRs.flags.includes('-lz'));

    const missing = linkSwiftPM('pkg-buildrs-fail', 'probe_buildrs', []);
    assert.notEqual(missing.result.status, 0, 'without propagated flags, SwiftPM link must fail with undefined symbols');
    assert.match(`${missing.result.stdout}\n${missing.result.stderr}`, /_SCDynamicStoreCopyProxies/);

    const linkedBuildRs = linkSwiftPM('pkg-buildrs-ok', 'probe_buildrs', appleRustLinkArgs(viaBuildRs.flags));
    assert.equal(linkedBuildRs.result.status, 0, linkedBuildRs.result.stderr);
    const buildRsDylibs = loadedDylibs(linkedBuildRs.executable);
    assert.ok(buildRsDylibs.some(d => d.includes('/SystemConfiguration.framework/') && d.endsWith('/SystemConfiguration')), `expected SystemConfiguration in ${buildRsDylibs.join(', ')}`);
    assert.ok(buildRsDylibs.some(d => d.includes('/libz.')), `expected libz in ${buildRsDylibs.join(', ')}`);
    assert.doesNotThrow(() => assertCapabilityFrameworks(linkedBuildRs.executable, []));

    // (b) Inline #[link(name = "SystemConfiguration", kind = "framework")] + #[link(name = "resolv")] with NO build.rs
    const viaInline = buildStaticlib('probe_inline', {
      libRs: `#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCDynamicStoreCopyProxies(store: *const core::ffi::c_void) -> *const core::ffi::c_void;
}
#[link(name = "resolv")]
extern "C" {
    fn res_9_init() -> core::ffi::c_int;
}
#[no_mangle]
pub unsafe extern "C" fn probe_entry() -> *const core::ffi::c_void {
    let _ = res_9_init();
    SCDynamicStoreCopyProxies(core::ptr::null())
}\n`,
    });
    assert.ok(viaInline.flags.includes('SystemConfiguration'));
    assert.ok(viaInline.flags.includes('-lresolv'));
    const linkedInline = linkSwiftPM('pkg-inline-ok', 'probe_inline', appleRustLinkArgs(viaInline.flags));
    assert.equal(linkedInline.result.status, 0, linkedInline.result.stderr);
    const inlineDylibs = loadedDylibs(linkedInline.executable);
    assert.ok(inlineDylibs.some(d => d.includes('/SystemConfiguration.framework/') && d.endsWith('/SystemConfiguration')));
    assert.ok(inlineDylibs.some(d => d.includes('/libresolv.')));
    assert.doesNotThrow(() => assertCapabilityFrameworks(linkedInline.executable, []));

    // (c) Warm second build (Cargo fresh: true) AND sidecar-only reuse after removing executable still link cleanly
    const warmFlags = captureArchiveNativeLibs(viaInline.archive, viaInline.runCargo);
    assert.deepEqual(warmFlags, viaInline.flags);
    const cachedOnly = resolveArchiveNativeLibs({ archive: viaInline.archive, messages: [] });
    assert.deepEqual(cachedOnly, viaInline.flags);
    rmSync(linkedInline.executable, { force: true });
    const relinked = linkSwiftPM('pkg-inline-ok', 'probe_inline', appleRustLinkArgs(cachedOnly));
    assert.equal(relinked.result.status, 0, relinked.result.stderr);

    // (d) Gated capability framework (PhotosUI) is still caught by assertCapabilityFrameworks
    const viaGated = buildStaticlib('probe_gated', {
      libRs: `#[link(name = "PhotosUI", kind = "framework")]
extern "C" {
    #[link_name = "OBJC_CLASS_$_PHPickerConfiguration"]
    static PICKER_CLASS: core::ffi::c_void;
}
#[no_mangle]
pub unsafe extern "C" fn probe_entry() -> *const core::ffi::c_void {
    &PICKER_CLASS as *const core::ffi::c_void
}\n`,
    });
    assert.ok(viaGated.flags.includes('PhotosUI'));
    const linkedGated = linkSwiftPM('pkg-gated', 'probe_gated', appleRustLinkArgs(viaGated.flags));
    assert.equal(linkedGated.result.status, 0, linkedGated.result.stderr);
    assert.throws(
      () => assertCapabilityFrameworks(linkedGated.executable, []),
      /links PhotosUI \(only ExactMediaPicker may\)/,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);
