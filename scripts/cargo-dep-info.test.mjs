import { spyOn, test } from 'bun:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import { linkSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { buildScriptOutput, crateDir, fresh, freshCompiler, generatedBinding, outputRoots, refreshWorkspaceBindings, unitDepInfo, watchedDigest, watchOutput } from './cargo-dep-info.mjs';

function makeCase(fn) {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-dep-info-'));
  try { fn(root); }
  finally { rmSync(root, { recursive: true, force: true }); }
}

test('build script outputs collapse under the target after resolving their links', () => makeCase(root => {
  const target = resolve(root, 'build'), outside = resolve(root, 'build-other'), link = resolve(target, 'linked');
  mkdirSync(target); mkdirSync(outside);
  symlinkSync(outside, link, 'junction');
  const outputs = [resolve(target, 'unit/out'), link, target, target];
  assert.deepEqual(outputRoots(outputs), [realpathSync(target), realpathSync(outside)]);
  const skip = watchOutput(outputs);
  assert.ok(skip(resolve(outside, 'generated.rs'), false));
  assert.ok(!skip(resolve(root, 'build-tools/lib.rs'), false));
}));

test('a watched file needs no package lookup', () => makeCase(root => {
  const file = resolve(root, 'view.contract');
  writeFileSync(file, 'label');
  const exists = spyOn(fs, 'existsSync');
  try {
    watchedDigest([file], []);
    assert.ok(!exists.mock.calls.some(([path]) => path === resolve(file, 'package.json')));
  } finally { exists.mockRestore(); }
}));

test('unitDepInfo keeps crate names starting with lib intact for non-lib-prefixed outputs', () => {
  for (const [ext, prefix] of [['.so', 'lib'], ['.dylib', 'lib'], ['.a', 'lib'], ['.rlib', 'lib'], ['.rmeta', 'lib'], ['.dll', ''], ['.wasm', ''], ['.lib', ''], ['', '']]) {
    const stem = prefix + 'libfoo';
    const modes = !ext ? ['out-unhashed'] : ext === '.rmeta' ? ['out-direct'] : ['out-hashed', 'out-direct'];
    for (const mode of modes) {
      makeCase(root => {
        const profile = resolve(root, 'target/release');
        const executable = mode === 'out-unhashed';
        const src = resolve(root, executable ? 'src/main.rs' : 'src/lib.rs');
        const out = resolve(profile, 'build/libfoo/a11ce00000000000/out');
        const hash = mode === 'out-hashed' || mode === 'out-direct' ? '-a11ce00000000000' : '';
        const unitFile = `${stem}${hash}${ext}`;
        const depFile = `libfoo${hash}.d`;
        mkdirSync(out, { recursive: true });
        mkdirSync(profile, { recursive: true });
        const reported = mode === 'out-direct' ? resolve(out, unitFile) : resolve(profile, `${stem}${ext}`);
        writeFileSync(reported, 'selected-bytes');
        writeFileSync(resolve(out, unitFile), 'selected-bytes');
        const expected = resolve(out, depFile);
        writeFileSync(expected, `${expected}: ${src}\n`);
        // Non-lib-prefixed products retain `lib` in the crate name.
        if (!prefix) {
          const decoy = resolve(out, depFile.replace(/^lib/, ''));
          writeFileSync(decoy, `${decoy}: ${src}\n`);
        }
        const metadata = {
          target_directory: resolve(root, 'target'),
          build_directory: resolve(root, 'target'),
          packages: [{ id: 'pkg-libfoo', name: 'libfoo' }],
        };
        const filenames = ext === '.dll' && mode !== 'out-direct'
          ? [resolve(profile, `${stem}.dll.lib`), reported]
          : [reported];
        if (ext === '.dll' && mode !== 'out-direct') writeFileSync(filenames[0], 'import-lib');
        const message = {
          package_id: 'pkg-libfoo',
          filenames,
          executable: executable ? reported : null,
          target: { name: 'libfoo', src_path: src, kind: [executable ? 'bin' : 'cdylib'] },
        };
        assert.equal(unitDepInfo(message, root, metadata), expected, `${ext} ${mode}`);
      });
    }
  }
});

test('unitDepInfo ignores Windows .dll.lib import libraries when resolving a copied DLL', () => {
  makeCase(root => {
    const profile = resolve(root, 'target/x86_64-pc-windows-msvc/release');
    const out = resolve(profile, 'build/game-gpu/a11ce00000000000/out');
    const src = resolve(root, 'src/lib.rs');
    mkdirSync(out, { recursive: true });
    const imp = resolve(profile, 'game_gpu.dll.lib');
    const dll = resolve(profile, 'game_gpu.dll');
    writeFileSync(imp, 'import-lib');
    writeFileSync(dll, 'dll-bytes');
    writeFileSync(resolve(out, 'game_gpu-a11ce00000000000.dll'), 'dll-bytes');
    const expected = resolve(out, 'game_gpu-a11ce00000000000.d');
    writeFileSync(expected, `${expected}: ${src}\n`);
    const metadata = {
      target_directory: resolve(root, 'target'),
      build_directory: resolve(root, 'target'),
      packages: [{ id: 'gpu', name: 'game-gpu' }],
    };
    const message = {
      package_id: 'gpu',
      filenames: [imp, dll],
      executable: null,
      target: { name: 'game_gpu', src_path: src, kind: ['cdylib'] },
    };
    assert.equal(unitDepInfo(message, root, metadata), expected);
  });
});

test.each(['build-script', 'windows-build-script'])('unitDepInfo resolves a %s with a null executable', kind => {
  makeCase(root => {
    const out = resolve(root, 'intermediate/debug/build/artifact-probe/29d092c8efdae7f4/out');
    const artifact = resolve(out, kind === 'windows-build-script' ? 'build_script_build.exe' : 'build_script_build');
    const src = resolve(root, 'build.rs');
    const expected = resolve(out, 'build_script_build.d');
    mkdirSync(out, { recursive: true });
    writeFileSync(artifact, 'build script');
    const message = {
      reason: 'compiler-artifact',
      filenames: [artifact],
      executable: null,
      target: { name: 'build-script-build', src_path: src, kind: ['custom-build'] },
    };
    assert.throws(() => unitDepInfo(message, root), /no matching rustc unit/);
    writeFileSync(expected, `${expected}: build.rs\n`);
    assert.equal(unitDepInfo(message, root), expected);
  });
});

test('unitDepInfo resolves an uplifted example to its rustc dep-info', () => {
  makeCase(root => {
    const metadata = {
      target_directory: resolve(root, 'products'),
      build_directory: resolve(root, 'intermediate'),
      packages: [{ id: 'probe', name: 'artifact-probe' }],
    };
    const artifact = resolve(metadata.target_directory, 'debug/examples/demo-run');
    const out = resolve(metadata.build_directory, 'debug/build/artifact-probe/5de76d4165ba5f7d/out');
    const src = resolve(root, 'examples/demo-run.rs');
    const expected = resolve(out, 'demo_run.d');
    mkdirSync(dirname(artifact), { recursive: true });
    mkdirSync(out, { recursive: true });
    writeFileSync(artifact, 'example');
    writeFileSync(resolve(dirname(artifact), 'demo-run.d'), `${artifact}: ${src}\n`);
    writeFileSync(resolve(out, 'demo_run'), 'example');
    writeFileSync(expected, `${expected}: examples/demo-run.rs\n`);
    const message = {
      reason: 'compiler-artifact',
      package_id: 'probe',
      filenames: [artifact],
      executable: artifact,
      target: { name: 'demo-run', src_path: src, kind: ['example'] },
    };
    assert.equal(unitDepInfo(message, root, metadata), expected);
  });
});

test('crateDir and fresh find the nearest [package] Cargo.toml even under a path containing /src/ (#2309)', () => {
  makeCase(root => {
    const repo = resolve(root, 'src/exact');
    const crate = resolve(repo, 'kernel');
    const schema = resolve(crate, 'tables/schema.json');
    const src = resolve(crate, 'src/lib.rs');
    const wsFile = resolve(repo, 'rust-toolchain.toml');
    const target = resolve(repo, 'target/debug');
    const product = resolve(target, 'contract');
    const dep = resolve(target, 'contract.d');
    mkdirSync(resolve(crate, 'tables'), { recursive: true });
    mkdirSync(resolve(crate, 'src'), { recursive: true });
    mkdirSync(target, { recursive: true });
    writeFileSync(resolve(repo, 'Cargo.toml'), '[workspace]\nmembers = ["kernel"]\n');
    writeFileSync(resolve(repo, 'Cargo.lock'), '# lock\n');
    writeFileSync(wsFile, '[toolchain]\nchannel = "stable"\n');
    writeFileSync(resolve(crate, 'Cargo.toml'), '[package]\nname = "exact-kernel"\nversion = "0.1.0"\n');
    writeFileSync(schema, '{}');
    writeFileSync(src, 'pub fn ok() {}\n');
    // Dep-info lists a crate input outside `src/` and a workspace-level file, both under `/src/exact/`.
    assert.equal(crateDir(schema), crate);
    assert.equal(crateDir(src), crate);
    assert.equal(crateDir(wsFile), null);
    assert.equal(crateDir(resolve(target, 'build/exact-kernel/0123456789abcdef/out/gen.rs')), null);
    writeFileSync(dep, `${product}: ${src} ${schema} ${wsFile}\n`);
    writeFileSync(product, 'bin');
    assert.equal(fresh(product, dep), true);
  });
});

test('a build is told its data crates\' generated Rust is fresh only once the refresh has run', () => makeCase(root => {
  // A build script that saw EXACT_RUST_BINDINGS watches only the Rust it generated; told so without a refresh, Cargo
  // would compile a crate against the shapes of an earlier Contract.
  const target = resolve(root, 'target'), told = env => Object.hasOwn(env, 'EXACT_RUST_BINDINGS');
  const env = (extra = {}) => { const { CARGO_BUILD_BUILD_DIR: _, ...rest } = process.env; return { ...rest, CARGO_TARGET_DIR: target, ...extra }; };
  const refused = env({ EXACT_RUST_BINDINGS: '1' });
  refreshWorkspaceBindings(root, 'x86_64-unknown-linux-gnu', 'host-dev', refused);
  assert.equal(told(refused), false, 'Cargo found no workspace: an inherited value is cleared');
  writeFileSync(resolve(root, 'Cargo.toml'), '[package]\nname = "probe"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\npath = "lib.rs"\n');
  writeFileSync(resolve(root, 'lib.rs'), '');
  const unreadable = resolve(target, 'host-dev/build/probe/0123456789abcdef/run/stdout');
  mkdirSync(unreadable, { recursive: true });
  const failed = env({ EXACT_RUST_BINDINGS: '1' });
  assert.throws(() => refreshWorkspaceBindings(root, 'x86_64-unknown-linux-gnu', 'host-dev', failed), { code: 'EISDIR' });
  assert.equal(told(failed), false, 'a refresh that failed part-way leaves it unset');
  rmSync(unreadable, { recursive: true });
  const refreshed = env();
  refreshWorkspaceBindings(root, 'x86_64-unknown-linux-gnu', 'host-dev', refreshed);
  assert.equal(refreshed.EXACT_RUST_BINDINGS, '1');
}));

const compiler = resolve(import.meta.dir, '../target/debug', `contract${process.platform === 'win32' ? '.exe' : ''}`);
test.skipIf(!freshCompiler(compiler))('what a build script would generate from the Contract now is read without writing its output', () => makeCase(root => {
  const contract = resolve(root, 'app.contract'), unit = resolve(root, 'build/data/0123456789abcdef');
  const output = resolve(unit, 'run/stdout'), shapes = resolve(unit, 'out/shapes.rs');
  mkdirSync(dirname(output), { recursive: true }); mkdirSync(dirname(shapes), { recursive: true });
  writeFileSync(contract, 'shape Greeting\n  text: string\n\ncomponent App\n  view\n    text "hi"\n');
  writeFileSync(output, `cargo:metadata=exact-rust-shapes=${JSON.stringify({ source: contract, package: root })}\n`);
  writeFileSync(shapes, 'what the build generated');
  const before = statSync(shapes).mtimeMs;
  assert.match(generatedBinding(output, shapes).text, /struct Greeting/);
  writeFileSync(contract, 'component App\n  view\n    txet "hi"\n');
  assert.match(generatedBinding(output, shapes).error, /txet/);
  assert.deepEqual([readFileSync(shapes, 'utf8'), statSync(shapes).mtimeMs], ['what the build generated', before], 'the output is left as the build wrote it');
  assert.equal(generatedBinding(output, resolve(unit, 'out/modules.rs')), null, 'a file the build script does not declare');
}));

test('a compiler that would first have to be built is said, not built', () => makeCase(root => {
  const output = resolve(root, 'run/stdout'), shapes = resolve(root, 'out/shapes.rs');
  mkdirSync(dirname(output), { recursive: true });
  writeFileSync(output, `cargo:metadata=exact-rust-shapes=${JSON.stringify({ source: resolve(root, 'app.contract'), package: root })}\n`);
  assert.deepEqual(generatedBinding(output, shapes, process.env, resolve(root, 'contract')), { stale: true });
}));

test('unitDepInfo settles product identity before checking dep-info usability', () => makeCase(root => {
  const target = resolve(root, 'target'), debug = resolve(target, 'debug');
  const src = resolve(root, 'src/main.rs');
  const bytes = Buffer.from('identical-unit-bytes');
  const unit = hash => {
    const out = resolve(debug, 'build/bin-pkg', hash, 'out');
    mkdirSync(out, { recursive: true });
    return resolve(out, 'bin_pkg');
  };
  const actual = unit('aaaa111100000000'), other = unit('bbbb222200000000');
  const actualDep = `${actual}.d`, otherDep = `${other}.d`, copied = resolve(debug, 'bin-pkg');
  const shared = 1_700_000_000;
  writeFileSync(actual, bytes);
  writeFileSync(other, bytes);
  utimesSync(actual, shared, shared);
  utimesSync(other, shared, shared);
  writeFileSync(otherDep, `${otherDep}: ${src}\n`);
  const message = { package_id: 'bin-pkg', target: { name: 'bin-pkg', src_path: src, kind: ['bin'] }, filenames: [copied], executable: copied };
  const metadata = { target_directory: target, build_directory: target, packages: [{ id: 'bin-pkg', name: 'bin-pkg' }] };

  // Hard-linked actual unit has no .d: must refuse instead of taking `other`'s .d.
  linkSync(actual, copied);
  assert.throws(() => unitDepInfo(message, root, metadata), /no matching rustc unit dep-info for bin-pkg/);

  // Hard-linked actual unit's .d names another target: must still refuse.
  writeFileSync(actualDep, `${otherDep}: ${src}\n`);
  assert.throws(() => unitDepInfo(message, root, metadata), /no matching rustc unit dep-info for bin-pkg/);

  // Clone matching actual unit's mtime with unusable .d: must refuse rather than fall back to `other`.
  rmSync(copied);
  writeFileSync(copied, bytes);
  utimesSync(actual, shared + 1, shared + 1);
  utimesSync(copied, shared + 1, shared + 1);
  assert.throws(() => unitDepInfo(message, root, metadata), /no matching rustc unit dep-info for bin-pkg/);

  // Ambiguous byte-identical units where only one has a valid .d: must throw ambiguous, not pick the valid one.
  utimesSync(other, shared + 1, shared + 1);
  assert.throws(() => unitDepInfo(message, root, metadata), /ambiguous rustc unit dep-info for bin-pkg/);
}));

test('buildScriptOutput and unitDepInfo accept pre-1.100 flat Cargo build layouts', () => makeCase(root => {
  const unit = resolve(root, 'target/debug/build/demo-0123456789abcdef');
  const out = resolve(unit, 'out');
  mkdirSync(out, { recursive: true });
  const flatOutput = resolve(unit, 'output');
  writeFileSync(flatOutput, 'cargo:rerun-if-changed=src/lib.rs\n');
  assert.equal(buildScriptOutput(unit), flatOutput);

  const nestedUnit = resolve(root, 'target/debug/build/demo/0123456789abcdef');
  mkdirSync(resolve(nestedUnit, 'run'), { recursive: true });
  const nestedOutput = resolve(nestedUnit, 'run/stdout');
  writeFileSync(nestedOutput, 'cargo:rerun-if-changed=src/lib.rs\n');
  assert.equal(buildScriptOutput(nestedUnit), nestedOutput);

  const debug = resolve(root, 'target/debug'), deps = resolve(debug, 'deps');
  mkdirSync(deps, { recursive: true });
  const src = resolve(root, 'src/main.rs');
  const copied = resolve(debug, 'demo'), depBin = resolve(deps, 'demo-0123456789abcdef'), depInfo = resolve(deps, 'demo-0123456789abcdef.d');
  writeFileSync(depBin, 'legacy-bin');
  writeFileSync(copied, 'legacy-bin');
  writeFileSync(depInfo, `${depInfo}: ${src}\n`);
  const message = { package_id: 'demo', target: { name: 'demo', src_path: src, kind: ['bin'] }, filenames: [copied], executable: copied };
  const metadata = { target_directory: resolve(root, 'target'), build_directory: resolve(root, 'target'), packages: [{ id: 'demo', name: 'demo' }] };
  assert.equal(unitDepInfo(message, root, metadata), depInfo);
}));
