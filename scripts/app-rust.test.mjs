// The Rust data crate named by app.json's rust.data and the hosts generated for it.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createApp } from '../game/new.mjs';
import { ensureShells, rustDataOf } from './app-shells.mjs';
import { authoredWorkspace } from './cargo-check.mjs';
import { buildModule } from '../host/web-js/module.mjs';
import { hostTriple } from './tools.mjs';
import { refreshCargoRustBindings } from './cargo-dep-info.mjs';
import { resolveApp } from './app.mjs';
import { linkCheckout } from './paths.mjs';
import { linkable } from './linked-plan.mjs';
import { webSourceRoots } from '../host/web/build.mjs';
mkdirSync(resolve(import.meta.dir, '../target'), { recursive: true });

test('a failed generated web module build releases the checkout (#3684)', () => {
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-module-lease-')));
  const dir = resolve(scratch, 'module-fixture'), out = resolve(scratch, 'out');
  const next = resolve(scratch, 'next-exact');
  try {
    createApp(dir, { rust: true });
    mkdirSync(resolve(next, 'scripts'), { recursive: true });
    writeFileSync(resolve(next, 'scripts/app-cli.mjs'), '');
    writeFileSync(out, '');
    assert.throws(() => buildModule('module-fixture', out, false, dir), { code: 'EEXIST' });
    assert.equal(linkCheckout(dir, undefined, next).retargeted, true);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}, 60_000);

test('a generated Rust Linux app opens its default update store', () => {
  const root = resolve(import.meta.dir, '..'), recipe = resolve(root, 'docs/recipes/progressive-tabs');
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-linux-store-')), app = resolve(scratch, 'linux-store-fixture');
  try {
    mkdirSync(app);
    for (const name of ['app.contract', 'data']) cpSync(resolve(recipe, name), resolve(app, name), { recursive: true });
    const manifest = JSON.parse(readFileSync(resolve(recipe, 'app.json'), 'utf8'));
    delete manifest.deploy.store.linux;
    writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
    const store = resolve(app, 'updates');
    const env = { ...process.env, EXACT_APP_DIR: app, CARGO_TARGET_DIR: resolve(scratch, 'target'),
      CARGO_BUILD_BUILD_DIR: process.env.CARGO_BUILD_BUILD_DIR ?? process.env.CARGO_TARGET_DIR ?? resolve(root, 'target'),
      EXACT_UPDATE_TRUST: 'development', EXACT_UPDATE_ORIGIN: '', EXACT_UPDATE_DIR: store, EXACT_JSON_FD: '' };
    const built = spawnSync(process.execPath, ['scripts/build-linux.mjs', app, '--json'], { cwd: root, env, encoding: 'utf8', timeout: 900_000 });
    if (process.platform === 'win32') {
      assert.notEqual(built.status, 0);
      assert.match(built.stderr, /set deploy\.store\.linux to "0"/);
      return;
    }
    assert.equal(built.status, 0, built.stderr || built.error?.message);
    const { path } = JSON.parse(built.stdout.trimEnd().split('\n').at(-1));
    const launch = spawnSync(path, [], { cwd: app, env: { ...env, EXACT_AGENT: '1' }, input: '{"op":"state"}\n',
      encoding: 'utf8', timeout: 30_000 });
    assert.equal(launch.status, 0, launch.stderr || launch.error?.message);
    assert.equal(JSON.parse(launch.stdout.trimEnd().split('\n').at(-1)).delivery.L, 'A');
    assert.ok(existsSync(resolve(store, 'owner.lock')), 'the delivery adapter opened the store');
    // Whether building again after `edit` compiles the data crate, whose generated Rust comes from app.contract.
    const compilesData = (edit = text => text) => {
      const path = resolve(app, 'app.contract');
      writeFileSync(path, edit(readFileSync(path, 'utf8')));
      const again = spawnSync(process.execPath, ['scripts/build-linux.mjs', app], { cwd: root, env, encoding: 'utf8', timeout: 900_000 });
      assert.equal(again.status, 0, again.stderr || again.error?.message);
      return /Compiling progressive-tabs-data /.test(again.stderr);
    };
    // Cargo establishes a newly generated file's watch on the following build.
    compilesData();
    assert.equal(compilesData(text => text.replace('text "Home" role=', 'text "Start" role=')), false, 'a presentation edit leaves the data crate built');
    assert.equal(compilesData(text => text.replace('shape Section', 'shape Extra\n  value: number\n\nshape Section')), true, 'a shape edit rebuilds the data crate');
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}, 1_200_000);

test.skipIf(!process.env.EXACT_BAKE_CACHE_TEST)('Contract presentation edits keep a Rust module; shape edits rebuild it', () => {
  const root = resolve(import.meta.dir, '..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const scratch = mkdtempSync(resolve(root, 'target/rust-shapes-')), dir = resolve(scratch, 'shapes-fixture');
  const previous = process.env.CARGO_TARGET_DIR, target = resolve(root, 'target/rust-shapes-tests');
  process.env.CARGO_TARGET_DIR = target;
  try {
    createApp(dir, { rust: true, title: 'Shapes Fixture', with: ['linux'] });
    const { workspace } = ensureShells(dir);
    const env = { ...process.env, EXACT_RUST_BINDINGS: '1' };
    const cargo = args => {
      const r = spawnSync('cargo', args, { cwd: workspace, env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
      assert.equal(r.status, 0, r.stderr);
      return r.stdout.split('\n').filter(Boolean).map(JSON.parse);
    };
    const packages = cargo(['metadata', '--offline', '--format-version', '1'])[0].packages;
    const native = () => {
      refreshCargoRustBindings(target, hostTriple(), 'dev', packages, env);
      return cargo(['build', '--offline', '--lib', '-p', 'shapes-fixture-data', '--target', hostTriple(), '--message-format=json'])
        .find(m => m.reason === 'compiler-artifact' && m.target.name === 'shapes_fixture_data').fresh;
    };
    const path = resolve(dir, 'app.contract'), original = readFileSync(path, 'utf8');
    let stage = 0;
    const build = () => buildModule('shapes-fixture', resolve(scratch, `stage-${stage++}`), false, dir);
    const stamp = () => statSync(resolve(target, 'wasm32-unknown-unknown/web/shapes_fixture_module.wasm'), { bigint: true }).mtimeNs;
    const optimized = () => statSync(resolve(target, 'wasm32-unknown-unknown/web/shapes_fixture_module.optimized.wasm'), { bigint: true }).mtimeNs;
    build();
    // Cargo establishes a newly generated file's watch on the following build.
    build();
    assert.equal(native(), false);
    native();
    const first = stamp(), optimizedFirst = optimized();
    writeFileSync(path, original.replace('text "Shapes Fixture" role=', 'text "Edited title" role='));
    build();
    assert.equal(stamp(), first, 'a presentation edit must not rebuild the Rust module');
    assert.equal(optimized(), optimizedFirst, 'a presentation edit must not rerun wasm-opt');
    assert.equal(native(), true, 'a presentation edit must leave the native data crate fresh');
    writeFileSync(path, original.replace('shape Greeting', 'shape Extra\n  value: number\n\nshape Greeting'));
    build();
    assert.notEqual(stamp(), first, 'a shape edit must rebuild the Rust module');
    assert.equal(native(), false, 'a shape edit must rebuild the native data crate');
    const shaped = stamp(), lib = resolve(dir, 'data/src/lib.rs');
    writeFileSync(lib, readFileSync(lib, 'utf8').replace('Hello from', 'Greetings from'));
    build();
    assert.notEqual(stamp(), shaped, 'a Rust edit must rebuild the module');
    delete env.EXACT_RUST_BINDINGS;
    native();
    writeFileSync(path, original);
    assert.equal(native(), false, 'direct Cargo must still detect a shape edit');
  } finally {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = previous;
    rmSync(scratch, { recursive: true, force: true });
  }
}, 300_000);

// Each case uses the same warm dependencies, with app sources and Cargo units of its own.
function moduleFixture(run) {
  const root = resolve(import.meta.dir, '..'), target = resolve(root, 'target/rust-shapes-tests');
  const scratch = mkdtempSync(resolve(root, 'target/rust-module-')), dir = resolve(scratch, 'shapes-fixture');
  const previous = process.env.CARGO_TARGET_DIR;
  process.env.CARGO_TARGET_DIR = target;
  try {
    createApp(dir, { rust: true, title: 'Shapes Fixture', with: ['linux'] });
    ensureShells(dir);
    const raw = resolve(target, 'wasm32-unknown-unknown/web/shapes_fixture_module.wasm');
    let packages, stage = 0;
    const env = { ...process.env, EXACT_RUST_BINDINGS: '1' }, workspace = resolve(dir, '.exact/shells');
    const native = () => {
      packages ??= JSON.parse(spawnSync('cargo', ['metadata', '--offline', '--format-version', '1'],
        { cwd: workspace, env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).stdout).packages;
      refreshCargoRustBindings(target, hostTriple(), 'dev', packages, env);
      const result = spawnSync('cargo', ['build', '--offline', '--lib', '-p', 'shapes-fixture-data', '--target', hostTriple(), '--message-format=json'],
        { cwd: workspace, env, encoding: 'utf8' });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.split('\n').filter(Boolean).map(JSON.parse)
        .find(m => m.reason === 'compiler-artifact' && m.target.name === 'shapes_fixture_data').fresh;
    };
    run({ dir, raw, native, build: () => readFileSync(buildModule('shapes-fixture', resolve(scratch, `stage-${stage++}`), false, dir)) });
  } finally {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = previous;
    rmSync(scratch, { recursive: true, force: true });
  }
}

function featureFixture(run) {
  moduleFixture(fixture => {
    const manifest = resolve(fixture.dir, 'data/Cargo.toml'), lib = resolve(fixture.dir, 'data/src/lib.rs');
    writeFileSync(lib, readFileSync(lib, 'utf8').replace('text: format!("Hello from {name}."),',
      'text: format!("Hello from {name}: {}.", cfg!(feature = "alternate")),'));
    const original = readFileSync(manifest, 'utf8');
    const feature = enabled => writeFileSync(manifest, `${original}\n[features]\ndefault = [${enabled ? '"alternate"' : ''}]\nalternate = []\n`);
    feature(false);
    run({ ...fixture, feature });
  });
}

const moduleTest = test.skipIf(!process.env.EXACT_BAKE_CACHE_TEST);
moduleTest('presentation edits keep module bindings and module calls rebuild them', () => moduleFixture(({ dir, native }) => {
  const data = resolve(dir, 'data'), manifest = resolve(data, 'Cargo.toml');
  const exactData = resolve(import.meta.dir, '../data');
  writeFileSync(manifest, readFileSync(manifest, 'utf8').replace('[dependencies]', `[dependencies]\nexact-data = { path = ${JSON.stringify(exactData)} }`));
  writeFileSync(resolve(data, 'build.rs'), `fn main() {
    contract::build_module_rust(std::path::Path::new("../app.contract")).unwrap();
}`);
  writeFileSync(resolve(data, 'src/lib.rs'), 'include!(concat!(env!("OUT_DIR"), "/modules.rs"));\n');
  const path = resolve(dir, 'app.contract');
  writeFileSync(path, 'component App\n  view\n    text "Before"\n');
  assert.equal(native(), false);
  native();
  writeFileSync(path, 'component App\n  view\n    text "After"\n');
  assert.equal(native(), true, 'a view edit must leave the data crate fresh');
  writeFileSync(path, `use geolocationStatus, GeolocationStatus from "@exact/geolocation"

component App
  resource status = geolocationStatus() as shape GeolocationStatus else empty()
  view
    text status.state
`);
  assert.equal(native(), false, 'a new module call must rebuild the data crate');
  assert.equal(native(), true);
}), 300_000);

moduleTest('a dependency default-feature edit invalidates a module in a new stage', () => featureFixture(({ build, feature }) => {
  const before = build();
  feature(true);
  assert.notDeepEqual(build(), before, 'dependency manifests must invalidate module reuse');
}), 300_000);

moduleTest('Cargo rebuilds a module when RUSTFLAGS change', () => moduleFixture(({ dir, build }) => {
  const lib = resolve(dir, 'data/src/lib.rs'), previous = process.env.RUSTFLAGS;
  writeFileSync(lib, readFileSync(lib, 'utf8').replace('text: format!("Hello from {name}."),',
    'text: format!("Hello from {name}: {}.", cfg!(alternate)),'));
  try {
    const before = build();
    process.env.RUSTFLAGS = `${previous ?? ''} --cfg alternate`.trim();
    assert.notDeepEqual(build(), before, 'Cargo must evaluate compiler flags on every build');
  } finally {
    if (previous === undefined) delete process.env.RUSTFLAGS; else process.env.RUSTFLAGS = previous;
  }
}), 300_000);

moduleTest('Cargo selects a feature-dependent shape entry after the previous entry is removed', () => moduleFixture(({ dir, build, native }) => {
  const manifest = resolve(dir, 'data/Cargo.toml'), original = readFileSync(manifest, 'utf8');
  const feature = enabled => writeFileSync(manifest, `${original}\n[features]\ndefault = [${enabled ? '"new-entry"' : ''}]\nnew-entry = []\n`);
  writeFileSync(resolve(dir, 'data/build.rs'), `fn main() {
    let path = if cfg!(feature = "new-entry") { "../new.contract" } else { "../old.contract" };
    contract::build_rust(std::path::Path::new(path)).unwrap();
}\n`);
  feature(false);
  const old = resolve(dir, 'old.contract'), next = resolve(dir, 'new.contract');
  writeFileSync(old, readFileSync(resolve(dir, 'app.contract')));
  const lib = resolve(dir, 'data/src/lib.rs');
  writeFileSync(lib, readFileSync(lib, 'utf8').replace('text: format!("Hello from {name}."),',
    'text: format!("Hello from {name}."), ..Default::default()'));
  const before = build();
  native();
  renameSync(old, next);
  writeFileSync(next, readFileSync(next, 'utf8').replace('shape Greeting\n', 'shape Greeting\n  count: number\n'));
  feature(true);
  assert.notDeepEqual(build(), before, 'the selected shapes must reach the wasm module');
  assert.equal(native(), false, 'the selected shapes must rebuild the native artifact');
  rmSync(next);
  assert.throws(build, /did not build/, 'a missing selected entry must fail the wasm build');
  assert.throws(native, 'a missing selected entry must fail the native build');
}), 300_000);

moduleTest('retargeting a Contract entry symlink refreshes its generated shapes', () => moduleFixture(({ dir, build, native }) => {
  const entry = resolve(dir, 'app.contract'), first = resolve(dir, 'first.contract'), next = resolve(dir, 'second.contract');
  renameSync(entry, first);
  writeFileSync(next, readFileSync(first, 'utf8').replace('shape Greeting\n', 'shape Greeting\n  count: number\n'));
  symlinkSync('first.contract', entry);
  const lib = resolve(dir, 'data/src/lib.rs');
  writeFileSync(lib, readFileSync(lib, 'utf8').replace('text: format!("Hello from {name}."),',
    'text: format!("Hello from {name}."), ..Default::default()'));
  const before = build();
  build();
  native();
  native();
  rmSync(entry);
  symlinkSync('second.contract', entry);
  assert.notDeepEqual(build(), before, 'the authored entry must follow its current symlink target');
  assert.equal(native(), false, 'retargeting the entry must also rebuild the native artifact');
}), 300_000);

moduleTest('the web watcher retains a shape generator\'s separate Contract package graph', () => moduleFixture(({ dir, build, raw }) => {
  const entry = resolve(dir, 'data.contract'), pkg = resolve(dir, 'node_modules/@fixture/shapes');
  mkdirSync(pkg, { recursive: true });
  writeFileSync(resolve(pkg, 'package.json'), '{"name":"@fixture/shapes","version":"1.0.0","exports":"./index.contract"}');
  writeFileSync(resolve(dir, 'package.json'), '{"dependencies":{"@fixture/shapes":"1.0.0"}}');
  const shape = name => `shape ${name}\n  value: number\ncomponent DataShapes\n  state payload = ${name}(value=1)\n  view\n    text \`\${payload.value}\`\n`;
  writeFileSync(resolve(pkg, 'index.contract'), 'use DataShapes from "./first.contract"\n');
  writeFileSync(resolve(pkg, 'first.contract'), shape('Payload'));
  writeFileSync(resolve(pkg, 'second.contract'), shape('Payload'));
  writeFileSync(entry, 'use DataShapes from "@fixture/shapes"\n' + readFileSync(resolve(dir, 'app.contract'), 'utf8') + '            DataShapes()\n');
  const script = resolve(dir, 'data/build.rs');
  writeFileSync(script, readFileSync(script, 'utf8').replace('../app.contract', '../data.contract'));
  build();
  build();
  const files = () => {
    const app = resolveApp(dir);
    try { return webSourceRoots(app, true, 'none').filter(root => root.file).map(root => root.file); }
    finally { app.releaseRust(); }
  };
  const watched = files();
  for (const path of [entry, resolve(pkg, 'package.json'), resolve(pkg, 'index.contract'), resolve(pkg, 'first.contract')]) {
    assert.ok(watched.includes(path), `the watcher must retain ${path}`);
  }
  const before = statSync(raw, { bigint: true }).mtimeNs;
  writeFileSync(resolve(pkg, 'index.contract'), 'use DataShapes from "./second.contract"\n');
  build();
  assert.equal(statSync(raw, { bigint: true }).mtimeNs, before, 'a changed import with identical shapes must keep the module');
  assert.ok(files().includes(resolve(pkg, 'second.contract')), 'the watcher must refresh the graph even when Cargo does not rebuild');
  writeFileSync(resolve(pkg, 'second.contract'), shape('ChangedPayload'));
  build();
  assert.notEqual(statSync(raw, { bigint: true }).mtimeNs, before, 'an imported shape edit must rebuild the module');
}), 300_000);

moduleTest('optimized wasm follows Cargo when it restores an older feature artifact', () => featureFixture(({ build, feature, raw }) => {
  const first = build(), rawFirst = readFileSync(raw);
  feature(true);
  rmSync(raw.replace(/\.wasm$/, '.d'));
  assert.notDeepEqual(build(), first);
  feature(false);
  rmSync(raw.replace(/\.wasm$/, '.d'));
  const restored = build();
  assert.deepEqual(readFileSync(raw), rawFirst, 'Cargo must restore configuration A');
  assert.deepEqual(restored, first, 'wasm-opt must consume the restored bytes');
}), 300_000);

moduleTest('shape generation survives missing module dep-info', () => moduleFixture(({ dir, raw, build }) => {
  build();
  rmSync(raw.replace(/\.wasm$/, '.d'));
  const path = resolve(dir, 'app.contract'), lib = resolve(dir, 'data/src/lib.rs');
  writeFileSync(path, readFileSync(path, 'utf8').replace('shape Greeting\n', 'shape Greeting\n  count: number\n'));
  writeFileSync(lib, readFileSync(lib, 'utf8').replace('Ok(Greeting {', 'Ok(Greeting { count: 1.0,'));
  build();
}), 300_000);

moduleTest('an edited build script replaces its obsolete shape entry path', () => moduleFixture(({ dir, build, native }) => {
  const script = resolve(dir, 'data/build.rs'), original = readFileSync(script, 'utf8');
  writeFileSync(resolve(dir, 'data-shapes.contract'), readFileSync(resolve(dir, 'app.contract')));
  writeFileSync(script, original.replace('../app.contract', '../data-shapes.contract'));
  build();
  native();
  renameSync(resolve(dir, 'data-shapes.contract'), resolve(dir, 'new-shapes.contract'));
  writeFileSync(script, original.replace('../app.contract', '../new-shapes.contract'));
  build();
  native();
}), 300_000);

moduleTest('an existing shape generator still rebuilds after a Contract edit', () => moduleFixture(({ dir, raw, build }) => {
  writeFileSync(resolve(dir, 'data/build.rs'), `fn main() {
    let path = std::path::Path::new("../app.contract");
    contract::rerun_if_changed(path);
    let (plan, calls) = contract::compile_path_for_rust(path).unwrap();
    let rust = contract::rust(&plan, &calls).unwrap();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("shapes.rs"), rust).unwrap();
}\n`);
  build();
  const first = statSync(raw, { bigint: true }).mtimeNs, path = resolve(dir, 'app.contract');
  writeFileSync(path, readFileSync(path, 'utf8').replace('shape Greeting', 'shape Extra\n  value: number\n\nshape Greeting'));
  build();
  assert.notEqual(statSync(raw, { bigint: true }).mtimeNs, first);
}), 300_000);

test('exact new --rust writes a data crate that joins the generated workspace, and no host crate', () => {
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-new-rust-'))), dir = resolve(scratch, 'field-log');
  try {
    createApp(dir, { rust: true, title: 'Field Log', with: ['linux', 'macos'] });
    assert.equal(existsSync(resolve(dir, 'app.ts')), false);
    for (const file of ['data/Cargo.toml', 'data/build.rs', 'data/src/lib.rs']) assert.ok(existsSync(resolve(dir, file)), file);
    for (const file of ['Cargo.toml', 'Cargo.lock', '.cargo', 'apple', 'web', 'linux']) assert.equal(existsSync(resolve(dir, file)), false, file);
    assert.equal(authoredWorkspace(dir), null);
    assert.match(readFileSync(resolve(dir, 'data/Cargo.toml'), 'utf8'), /^workspace = "\.\.\/\.exact\/shells"$/m);
    // The generated workspace takes it as a member, with the host crates that link it.
    const { workspace } = ensureShells(dir);
    const loads = spawnSync('cargo', ['metadata', '--no-deps', '--offline', '--format-version', '1'], { cwd: resolve(dir, 'data'), encoding: 'utf8' });
    assert.equal(loads.status, 0, loads.stderr);
    const { packages, workspace_root } = JSON.parse(loads.stdout);
    assert.equal(workspace_root, workspace);
    for (const name of ['field-log-data', 'field-log-web', 'field-log-linux', 'field-log-apple']) assert.ok(packages.some(p => p.name === name), name);
    // Its Apple crate's plan is baked before Cargo and linked beside the archive, as an authored crate's that takes the
    // linked bake is; one whose data crate is not data/ has no Rust baker `bakeOutside` runs, and embeds its plan.
    const apple = resolve(workspace, 'apple');
    const crate = { targets: [{ kind: ['custom-build'], src_path: resolve(apple, 'build.rs') }, { kind: ['lib'], src_path: resolve(apple, 'src/lib.rs') }] };
    assert.equal(linkable({ dir }, crate), true);
    renameSync(resolve(dir, 'data'), resolve(dir, 'log'));
    assert.equal(linkable({ dir }, crate), false);
    renameSync(resolve(dir, 'log'), resolve(dir, 'data'));
    // The source answers the starter's one source, under the type app.json names.
    assert.match(readFileSync(resolve(dir, 'data/src/lib.rs'), 'utf8'), /pub struct FieldLog;[^]*"greeting" =>/);
    const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
    assert.deepEqual(rustDataOf(manifest), { krate: 'field-log-data', ty: 'field_log_data::FieldLog', lib: 'field_log_data', source: 'field_log_data::FieldLog::default()' });
    // What the app tells an agent names its Rust data module, not app.ts or a pattern.
    const notes = readFileSync(resolve(dir, 'AGENTS.md'), 'utf8');
    assert.match(notes, /`data\/src\/lib\.rs` the data module \(Rust\)/);
    assert.doesNotMatch(notes, /app\.ts|pattern <name>|apple\/|web\//);
    assert.match(readFileSync(resolve(dir, 'app.contract'), 'utf8'), /^\/\/ Field Log: the view\. data\/src\/lib\.rs answers/);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}, 300_000);

// A Contract edit to a generated Rust app reaches its Apple build as a bake and a link: the bake runs before Cargo with
// the build script's own executable, which links the data crate the archive does (exact_bake::take_linked).
test.skipIf(process.platform !== 'darwin')('a generated Rust app\'s Apple build compiles no Rust for a view edit, and its data crate for a shape edit', () => {
  const root = resolve(import.meta.dir, '..');
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-linked-rust-'))), dir = resolve(scratch, 'linked-rust-fixture');
  try {
    createApp(dir, { rust: true, title: 'Linked Rust Fixture', with: ['macos'] });
    mkdirSync(resolve(dir, 'modules/apple'), { recursive: true });
    writeFileSync(resolve(dir, 'modules/apple/Marker.swift'), 'let exactModule: ExactModule.Type = Marker.self\nfinal class Marker: ExactModule {}\n');
    writeFileSync(resolve(dir, 'app.forma'), 'forma demo\n\ntheme\n  station.mark = #0077cc\n');
    const env = { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: resolve(scratch, 'target'), EXACT_UPDATE_TRUST: 'development' };
    const path = resolve(dir, 'app.contract');
    // What building after `edit` compiled, and whether it built.
    const build = (edit = text => text) => {
      writeFileSync(path, edit(readFileSync(path, 'utf8')));
      const built = spawnSync(process.execPath, ['host/apple/build.mjs', 'linked-rust-fixture-apple'], { cwd: root, env, encoding: 'utf8', timeout: 900_000, maxBuffer: 64 << 20 });
      const said = `${built.stdout}${built.stderr}`;
      return { ok: built.status === 0, said, archive: /Compiling linked-rust-fixture-apple /.test(said), data: /Compiling linked-rust-fixture-data /.test(said) };
    };
    const linkedPlan = () => readFileSync(new Bun.Glob('target/bake/**/macos-*.baked/app.plan').scanSync({ cwd: scratch, absolute: true }).next().value, 'latin1');
    let built = build();
    assert.ok(built.ok, built.said);
    // Cargo establishes a newly generated file's watch on the following build.
    build();
    built = build(text => text.replace('text "Linked Rust Fixture" role=', 'text "Edited title" role='));
    assert.ok(built.ok, built.said);
    assert.deepEqual([built.archive, built.data], [false, false], 'a view edit compiles no Rust');
    assert.ok(linkedPlan().includes('Edited title'), 'the linked plan is the edited one');
    const names = new Bun.Glob('target/clients/**/link/forma.swift').scanSync({ cwd: scratch, absolute: true }).next().value;
    assert.ok(names, 'the Swift module uses private bindings from the linked bake without running the CLI again');
    assert.match(readFileSync(names, 'utf8'), /stationMark/);
    built = build(text => text.replace('shape Greeting', 'shape Extra\n  value: number\n\nshape Greeting'));
    assert.ok(built.ok, built.said);
    assert.equal(built.data, true, 'a shape edit compiles the data crate the bake runs');
    // A field the data crate does not fill fails the build: no plan is baked against the crate as it was.
    const before = linkedPlan();
    built = build(text => text.replace('  text: string', '  count: number\n  text: string'));
    assert.equal(built.ok, false);
    assert.match(built.said, /missing `count`|missing field `count`/);
    assert.equal(linkedPlan(), before);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}, 1_500_000);

test('exact new --rust refuses, before writing, a Snapback starter', () => {
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-new-rust-refusal-'))), dir = resolve(scratch, 'notes');
  try {
    assert.throws(() => createApp(dir, { rust: true, snapback: {} }), /--rust and --snapback are separate starters/);
    assert.equal(existsSync(dir), false);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
});

test('a Rust app\'s source type never takes a name its starter or Rust already uses', async () => {
  const { rustNames, rustListing } = await import('./app-rust.mjs');
  for (const [title, type] of [['Greeting', 'GreetingApp'], ['Value', 'ValueApp'], ['Data Source', 'DataSourceApp'], ['Self', 'SelfApp'], ['Field Log', 'FieldLog'], ['3D', 'App3D'], ['API', 'APIApp'], ['TV', 'TVApp'], ['Q1', 'Q1App']])
  {
    assert.equal(rustNames('x', title).type, type, title);
    // app.json's rust.data names it: every name the scaffold gives it must be one the manifest admits.
    assert.ok(rustDataOf({ rust: { data: { crate: 'x-data', type: `x_data::${type}` } } }), type);
  }
  assert.deepEqual(
    rustDataOf({ rust: { data: { crate: 'x-data', type: 'x_data::App', packages: ['@exact/clipboard'] } } }).packages,
    ['@exact/clipboard'],
  );
  assert.throws(
    () => rustDataOf({ rust: { data: { crate: 'x-data', type: 'x_data::App', packages: ['./local'] } } }),
    /rust\.data\.packages/,
  );
  const listing = rustListing('Created /a\n  bun exact.mjs pattern      start\n  bun exact.mjs web          the web dev loop\n  bun exact.mjs linux        build\n  bun exact.mjs windows --run  on');
  assert.equal(listing, 'Created /a (its data is Rust: data/src/lib.rs)\n  bun exact.mjs web          the web dev loop\n  bun exact.mjs linux        build\n  bun exact.mjs windows --run  on');
});

test('rust.data.type accepts re-exported and aliased paths and refuses mismatched types (#2191)', () => {
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-rust-reexport-'))), dir = resolve(scratch, 'koma');
  try {
    createApp(dir, { rust: true, title: 'Koma', with: ['linux'] });
    const dataSrc = resolve(dir, 'data/src/lib.rs');
    const generated = readFileSync(dataSrc, 'utf8');
    // Move the DataSource into a private module and re-export it at the crate root.
    const inner = generated.replace(/^\/\/!.*\n/gm, '');
    const reexportSrc = `mod source {\n${inner}\n}\npub use source::Koma;\n\n#[derive(Default)]\npub struct Other;\nimpl exact_runner::DataSource for Other {\n    fn query(&mut self, source: &str, _args: &[exact_runner::Value]) -> Result<exact_runner::Value, exact_runner::DataError> {\n        Err(exact_runner::DataError::UnknownSource(source.into()))\n    }\n}\n`;
    writeFileSync(dataSrc, reexportSrc);
    const { workspace } = ensureShells(dir);
    const env = { ...process.env, CARGO_TARGET_DIR: resolve(import.meta.dir, '../target'), HERMES_LEAN_SYS_OFFLINE: '1' };
    const check = () => spawnSync('cargo', ['check', '--offline', '--locked', '-p', 'koma-linux'], { cwd: workspace, env, encoding: 'utf8' });

    const reexported = check();
    assert.equal(reexported.status, 0, reexported.stderr);

    // A renamed re-export and a type alias to a private inner type also compile cleanly.
    const innerSrc = reexportSrc
      .replace('pub struct Koma;', 'pub struct Inner;')
      .replace('impl DataSource for Koma', 'impl DataSource for Inner');
    writeFileSync(dataSrc, innerSrc.replace('pub use source::Koma;', 'pub use source::Inner as Koma;'));
    const renamed = check();
    assert.equal(renamed.status, 0, renamed.stderr);

    writeFileSync(dataSrc, innerSrc.replace('pub use source::Koma;', 'pub type Koma = source::Inner;'));
    const aliased = check();
    assert.equal(aliased.status, 0, aliased.stderr);

    // Passing a value whose type does not match the path in named! is refused at compile time.
    const buildRs = resolve(workspace, 'linux/build.rs');
    const originalBuildRs = readFileSync(buildRs, 'utf8');
    writeFileSync(buildRs, originalBuildRs.replace('koma_data::Koma::default()', 'koma_data::Other::default()'));
    const wrongValue = check();
    assert.notEqual(wrongValue.status, 0, 'mismatched value type should fail compilation');
    assert.match(wrongValue.stderr, /mismatched types/);

    // Passing a different named! type than app.json declares is refused by exact_bake::host::app.
    writeFileSync(buildRs, originalBuildRs.replaceAll('koma_data::Koma', 'koma_data::Other'));
    const mismatched = check();
    assert.notEqual(mismatched.status, 0, 'mismatched declared type should fail build script');
    assert.match(mismatched.stderr, /the source is the one app\.json's rust\.data names/);

    // A mixed host (exact-js-bake as the sole bake dependency) also accepts a re-exported path.
    writeFileSync(dataSrc, `${reexportSrc}\npub const RUST_SOURCES: &[&str] = &["greeting"];\n`);
    writeFileSync(resolve(dir, 'app.ts'), 'export const grants = "";\nexport const answer = () => { throw new Error("unused"); };\n');
    ensureShells(dir);
    assert.doesNotMatch(readFileSync(resolve(workspace, 'web/Cargo.toml'), 'utf8'), /exact-bake/);
    const mixed = spawnSync('cargo', ['check', '--offline', '--locked', '-p', 'koma-web'], { cwd: workspace, env, encoding: 'utf8' });
    assert.equal(mixed.status, 0, mixed.stderr);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}, 300_000);

// LLP 1153.003 D5.1: a GPU module links nothing of the host's, so its crates resolve in a generated workspace of their
// own, with a lock of their own captured by the host's rule.
test('a GPU crate builds in .exact/gpu, apart from the host\'s graph, and captures Cargo.gpu.lock only when it leaves exact2\'s', async () => {
  const { GPU_LOCK, ensureGpuShells, lockShells } = await import('./app-shells.mjs');
  const scratch = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-gpu-workspace-'))), dir = resolve(scratch, 'field-log'), was = process.env.EXACT_APP_DIR, target = process.env.CARGO_TARGET_DIR;
  const sdk = readFileSync(resolve(import.meta.dir, '../Cargo.lock'), 'utf8');
  const held = /name = "itoa"\nversion = "([^"]+)"/.exec(sdk)[1];
  const cache = resolve(process.env.CARGO_HOME ?? resolve(homedir(), '.cargo'), 'registry/cache');
  const other = (existsSync(cache) ? readdirSync(cache).flatMap(index => readdirSync(resolve(cache, index))) : [])
    .map(file => /^itoa-(1\.\d+\.\d+)\.crate$/.exec(file)?.[1]).find(version => version && version !== held);
  // The recipe's manifest (docs/recipes/gpu-module.md).
  const gpu = (deps = '', workspace = '../.exact/gpu') => writeFileSync(resolve(dir, 'gpu/Cargo.toml'), `[package]\nname = "field-log-gpu"\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\npublish = false\nworkspace = "${workspace}"\n\n[lib]\ncrate-type = ["cdylib", "rlib"]\n\n[dependencies]\nexact-gpu.workspace = true\n${deps}\n[target.'cfg(target_arch = "wasm32")'.dependencies]\nwasm-bindgen.workspace = true\nwasm-bindgen-futures.workspace = true\nweb-sys.workspace = true\n`);
  let app;
  try {
    createApp(dir, { with: ['macos'] });
    delete process.env.CARGO_TARGET_DIR;
    process.env.EXACT_APP_DIR = dir;
    mkdirSync(resolve(dir, 'gpu/src'), { recursive: true });
    writeFileSync(resolve(dir, 'gpu/src/lib.rs'), '');
    // A GPU crate that names the host's workspace is pointed at its own.
    gpu('', '../.exact/shells');
    assert.throws(() => ensureShells(dir), /gpu\/Cargo\.toml: field-log-gpu is a GPU module, which resolves apart from the host's crates: set package\.workspace = "\.\.\/\.exact\/gpu"/);
    gpu();
    app = resolveApp();
    const workspace = app.workspace, own = resolve(dir, '.exact/gpu');
    assert.equal(app.gpuWorkspace, own);
    assert.equal(app.hasGpu, true);
    const manifest = readFileSync(resolve(own, 'Cargo.toml'), 'utf8');
    assert.match(manifest, /^members = \["\.\.\/\.\.\/gpu"\]$/m);
    assert.match(manifest, /^wgpu-hal = \{ path = "[^"]*\/vendor\/wgpu-hal" \}$/m);
    assert.match(manifest, /^wasm-bindgen = "=\d+\.\d+\.\d+"$/m);
    const names = at => JSON.parse(spawnSync('cargo', ['metadata', '--locked', '--offline', '--format-version', '1'], { cwd: at, encoding: 'utf8', maxBuffer: 1 << 28 }).stdout).packages.map(p => p.name);
    assert.ok(names(own).includes('field-log-gpu'));
    assert.ok(names(own).includes('exact-gpu'));
    // The host's graph holds neither the GPU crate nor wgpu.
    assert.equal(names(workspace).some(name => name === 'field-log-gpu' || name === 'exact-gpu' || name === 'wgpu'), false);
    assert.match(lockShells(dir, own, resolve(dir, GPU_LOCK)), /resolves against exact2's lock; the app's crates there add nothing, so it commits no Cargo\.gpu\.lock of its own/);
    assert.equal(existsSync(resolve(dir, GPU_LOCK)), false);
    // mln-rs 0.0.11 needs these versions in the same GPU graph (#426).
    gpu('rustls-platform-verifier = "=0.7.1"\nwasm-bindgen = "=0.2.130"\n');
    assert.match(lockShells(dir, own, resolve(dir, GPU_LOCK)), /resolves against exact2's lock|Cargo\.gpu\.lock: captured/);
    const locked = Bun.TOML.parse(readFileSync(resolve(own, 'Cargo.lock'), 'utf8')).package;
    for (const [name, version] of [['rustls-platform-verifier', '0.7.1'], ['wasm-bindgen', '0.2.130']]) {
      assert.deepEqual(locked.filter(p => p.name === name).map(p => p.version), [version]);
    }
    if (other) {
      gpu(`itoa = "=${other}"\n`);
      assert.match(lockShells(dir, own, resolve(dir, GPU_LOCK)), /Cargo\.gpu\.lock: captured \(\d+ packages\); commit it/);
      assert.match(readFileSync(resolve(dir, GPU_LOCK), 'utf8'), new RegExp(`name = "itoa"\nversion = "${other.replaceAll('.', '\\.')}"`));
      // The host's lock is untouched: it captures nothing of the GPU crate's.
      assert.equal(existsSync(resolve(dir, 'Cargo.lock')), false);
      assert.equal(readFileSync(resolve(workspace, 'Cargo.lock'), 'utf8').includes(`name = "itoa"\nversion = "${other}"`), false);
    }
    // Without a GPU crate the workspace goes.
    rmSync(resolve(dir, 'gpu'), { recursive: true });
    assert.equal(ensureGpuShells(dir), null);
    assert.equal(existsSync(own), false);
  } finally {
    app?.releaseRust();
    if (was === undefined) delete process.env.EXACT_APP_DIR; else process.env.EXACT_APP_DIR = was;
    if (target !== undefined) process.env.CARGO_TARGET_DIR = target;
    rmSync(scratch, { recursive: true, force: true });
  }
}, 300_000);
