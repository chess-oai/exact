import { expect, test } from 'bun:test';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { patchLines, WEB_TOOLCHAIN } from './app.mjs';
import { rustDataOf } from './app-shells.mjs';
import { buildModule, undeclaredRustData } from '../host/web-js/module.mjs';
import { need, notApplicable } from './coverage.mjs';

const moduleRoot = resolve(import.meta.dir, '..');
const moduleFixtures = resolve(moduleRoot, 'target');
// Keep Cargo's source configuration and confine lockfile writes to each fixture.
const lockfileEnv = 'CARGO_RESOLVER_LOCKFILE_PATH';
const moduleCargoEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) => key.toUpperCase() !== lockfileEnv));
// The fixtures run Cargo from other directories, so a relative home must name the caller's.
if (moduleCargoEnv.CARGO_HOME) moduleCargoEnv.CARGO_HOME = resolve(moduleCargoEnv.CARGO_HOME);
const lockConfig = spawnSync('cargo', [`+${WEB_TOOLCHAIN}`, '-Z', 'unstable-options', 'config', 'get', 'resolver.lockfile-path', '--color=never'],
  { cwd: existsSync(moduleFixtures) ? moduleFixtures : moduleRoot, env: { ...moduleCargoEnv, RUSTUP_AUTO_INSTALL: '0' }, encoding: 'utf8' });
const missing = lockConfig.error?.code === 'ENOENT' || /^error: toolchain '[^'\r\n]+' is not installed\b/m.test(lockConfig.stderr)
  ? `install Cargo and ${WEB_TOOLCHAIN}` : null;
const defaultLock = lockConfig.stderr?.trimEnd().endsWith('error: config value `resolver.lockfile-path` is not set');
if (!missing && lockConfig.status !== 0 && !defaultLock) {
  throw new Error(`Cargo lockfile configuration: ${lockConfig.stderr || lockConfig.error || lockConfig.signal || lockConfig.status}`);
}
const cargoTest = need('web Rust toolchain', missing);
const defaultLockTest = missing ? cargoTest : notApplicable(defaultLock ? null : 'Cargo config selects a lockfile outside the wrapper');

function moduleFixture(kind) {
  mkdirSync(moduleFixtures, { recursive: true });
  return mkdtempSync(resolve(moduleFixtures, `module-${kind}-`));
}

function moduleEnv(dir) {
  return { ...moduleCargoEnv, CARGO_TARGET_DIR: resolve(dir, 'target'), CARGO_BUILD_BUILD_DIR: resolve(dir, 'build') };
}

defaultLockTest('a fresh web dev stage reuses the authored Rust module across unchanged builds and heading edits', async () => {
  const { dirKey, webCompiler } = await import('../host/web-js/module.mjs');
  const appDir = resolve(moduleRoot, 'apps/sparkline');
  const compiler = webCompiler();
  if (compiler.cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const name = `exact-js-module-sparkline-${dirKey(appDir)}-dev`;
  const dir = moduleFixture('sparkline');
  const out = resolve(dir, 'dist'), contract = resolve(dir, 'app.contract'), target = resolve(dir, 'target');
  const raw = resolve(target, 'web-js-modules/target/wasm32-unknown-unknown/web-dev', `${name.replaceAll('-', '_')}.wasm`);
  const stamps = [raw, resolve(target, 'web-js-modules', 'wrappers', name, 'Cargo.lock')];
  const stamp = () => stamps.map(path => statSync(path, { bigint: true }).mtimeNs);
  try {
    const env = { ...moduleEnv(dir), EXACT_APP_DIR: appDir, EXACT_WEB_COMPILER: compiler.cmd };
    const build = () => {
      const built = spawnSync(process.execPath, [resolve(moduleRoot, 'host/web-js/build.mjs'), 'sparkline', '--contract', contract, '--out', out, '--render', 'none', '--dev'],
        { cwd: dir, env, encoding: 'utf8', timeout: 240_000 });
      expect(built.status, built.stdout + built.stderr).toBe(0);
      return readFileSync(resolve(out, 'rust/wasm/app.module.wasm'));
    };
    const source = readFileSync(resolve(appDir, 'app.contract'), 'utf8');
    writeFileSync(contract, source);
    const wasm = build(), before = stamp();
    expect(build()).toEqual(wasm);
    expect(stamp(), 'an unchanged stage rebuild must preserve the Cargo timestamps').toEqual(before);
    writeFileSync(contract, source.replace('text "Markets"', 'text "Prices"'));
    expect(build()).toEqual(wasm);
    const { files } = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8'));
    expect(readFileSync(resolve(out, files['app.js']), 'utf8')).toContain('Prices');
    expect(stamp(), 'a heading edit must preserve the Cargo timestamps').toEqual(before);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

function moduleResolver(dir, dependency, packageName) {
  const env = moduleEnv(dir);
  return (dev, overrides = {}) => {
    const crate = resolve(dir, dev ? 'metadata-dev' : 'metadata-fresh');
    if (!dev) rmSync(crate, { recursive: true, force: true });
    mkdirSync(resolve(crate, 'src'), { recursive: true });
    const manifest = resolve(crate, 'Cargo.toml');
    if (!existsSync(manifest)) {
      writeFileSync(manifest, `[package]\nname = "module-fixture"\nversion = "0.1.0"\nedition = "2021"\n[workspace]\n[dependencies]\n${dependency}\n`);
      writeFileSync(resolve(crate, 'src/lib.rs'), '');
      if (!dev) cpSync(resolve(import.meta.dir, '../Cargo.lock'), resolve(crate, 'Cargo.lock'));
    }
    const result = spawnSync(process.execPath, ['--eval', `
      import { moduleMetadata } from ${JSON.stringify(import.meta.resolve('../host/web-js/module.mjs'))};
      const { metadata } = moduleMetadata(${JSON.stringify(manifest)}, process.env, ${dev});
      console.log(JSON.stringify(metadata.packages.find(pkg => pkg.name === ${JSON.stringify(packageName)})?.version));
    `], { cwd: dir, env: { ...env, ...overrides }, encoding: 'utf8', timeout: 30_000 });
    expect(result.status, result.stdout + result.stderr).toBe(0);
    return JSON.parse(result.stdout);
  };
}

for (const input of ['manifest', 'Cargo config']) defaultLockTest(`a Rust dev module resolves ${input} edits with the same pins as a fresh wrapper`, () => {
  const root = resolve(import.meta.dir, '..');
  const dir = moduleFixture('pins');
  const fromConfig = input === 'Cargo config';
  const pins = Bun.TOML.parse(readFileSync(resolve(root, 'Cargo.lock'), 'utf8')).package;
  const versions = pins.filter(pkg => pkg.name === 'base64').map(pkg => pkg.version);
  const dependency = fromConfig ? '"0.1.0"' : `{ path = ${JSON.stringify(resolve(dir, 'helper'))} }`;
  const resolvePins = moduleResolver(dir, `pin-helper = ${dependency}`, 'base64');
  const helper = (base64, version = '0.1.0') => `[package]
name = "pin-helper"
version = "${version}"
edition = "2021"
[dependencies]
base64 = "${base64}"
`;
  try {
    const helperManifest = name => resolve(dir, name, 'Cargo.toml');
    const addHelper = (name, spec) => {
      mkdirSync(resolve(dir, name, 'src'), { recursive: true });
      writeFileSync(resolve(dir, name, 'src/lib.rs'), '');
      writeFileSync(helperManifest(name), spec);
    };
    const patch = name => writeFileSync(resolve(dir, '.cargo/patches.toml'), `[patch.crates-io]
pin-helper = { path = "${name}" }
candidate = { package = "pin-helper", path = "candidate" }
`);
    addHelper('helper', helper('*'));
    if (fromConfig) {
      addHelper('candidate', helper('*', '0.0.1'));
      mkdirSync(resolve(dir, '.cargo'));
      writeFileSync(resolve(dir, '.cargo/config.toml'), 'include = ["patches.toml"]\n');
      patch('helper');
    }
    const pinned = resolvePins(false);
    expect(versions).toContain(pinned);
    const other = versions.find(version => version !== pinned);
    if (fromConfig) {
      addHelper('strict-helper', helper(`=${other}`));
      patch('strict-helper');
    } else writeFileSync(helperManifest('helper'), helper(`=${other}`));
    expect(resolvePins(true)).toBe(other);
    if (fromConfig) patch('helper');
    else writeFileSync(helperManifest('helper'), helper('*'));
    expect(resolvePins(true)).toBe(pinned);
    if (fromConfig) {
      patch('strict-helper');
      expect(resolvePins(true)).toBe(other);
      writeFileSync(helperManifest('candidate'), helper('*', '0.1.1'));
      expect(resolvePins(true)).toBe(pinned);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

defaultLockTest('a Rust dev module re-resolves pins when the Cargo resolver policy changes', () => {
  const dir = moduleFixture('resolver');
  try {
    const resolveVersion = moduleResolver(dir, 'resolver-helper = "1"', 'resolver-helper');
    mkdirSync(resolve(dir, '.cargo'));
    writeFileSync(resolve(dir, '.cargo/config.toml'), `[patch.crates-io]
older = { package = "resolver-helper", path = "older" }
newer = { package = "resolver-helper", path = "newer" }
`);
    for (const [name, version, extra] of [['older', '1.0.0', ''], ['newer', '1.1.0', 'rust-version = "1.200"\n']]) {
      mkdirSync(resolve(dir, name, 'src'), { recursive: true });
      writeFileSync(resolve(dir, name, 'Cargo.toml'), `[package]\nname = "resolver-helper"\nversion = "${version}"\nedition = "2021"\n${extra}`);
      writeFileSync(resolve(dir, name, 'src/lib.rs'), '');
    }
    const policy = value => ({ CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS: value });
    expect(resolveVersion(true, policy('allow'))).toBe('1.1.0');
    const fresh = resolveVersion(false, policy('fallback'));
    expect(fresh).toBe('1.0.0');
    expect(resolveVersion(true, policy('fallback'))).toBe(fresh);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

function withDirectorySource(run) {
  const dir = moduleFixture('directory-source');
  try {
    const registry = basename(dir).toLowerCase();
    const replacement = `${registry}-vendor`;
    const index = `sparse+https://${registry}.invalid/index/`;
    const dependency = `resolver-helper = { version = "1", registry = "${registry}" }`;
    mkdirSync(resolve(dir, '.cargo'));
    writeFileSync(resolve(dir, '.cargo/config.toml'), `[registries.${registry}]
index = "${index}"
[source.${registry}]
registry = "${index}"
replace-with = "${replacement}"
[source.${replacement}]
directory = "vendor"
`);
    const packageDir = version => resolve(dir, 'vendor', `resolver-helper-${version}`);
    const vendor = version => {
      const pkg = packageDir(version);
      mkdirSync(resolve(pkg, 'src'), { recursive: true });
      writeFileSync(resolve(pkg, 'Cargo.toml'), `[package]\nname = "resolver-helper"\nversion = "${version}"\nedition = "2021"\n`);
      writeFileSync(resolve(pkg, 'src/lib.rs'), '');
      writeFileSync(resolve(pkg, '.cargo-checksum.json'), '{"files":{},"package":null}');
    };
    run(dir, dependency, vendor, packageDir);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

defaultLockTest('a Rust dev module follows Cargo directory source additions and removals', () => {
  withDirectorySource((dir, dependency, vendor, packageDir) => {
    const resolveVersion = moduleResolver(dir, dependency, 'resolver-helper');
    vendor('1.0.0');
    expect(resolveVersion(true)).toBe('1.0.0');

    vendor('1.1.0');
    const afterAdd = [resolveVersion(false), resolveVersion(true)];
    rmSync(packageDir('1.0.0'), { recursive: true });
    expect([...afterAdd, resolveVersion(false), resolveVersion(true)]).toEqual(Array(4).fill('1.1.0'));
  });
}, 30_000);

// Cargo resolves -Zbuild-std's std against a lockfile its configuration names (scripts/cargo-check.mjs
// `refuseStdLockfile`), so a module build refuses one, set in a config file or the environment, before Cargo runs.
cargoTest('a web module build refuses a lockfile Cargo’s configuration names', () => {
  const dir = moduleFixture('lockfile'), plain = moduleFixture('plain');
  try {
    mkdirSync(resolve(dir, '.cargo'));
    writeFileSync(resolve(dir, '.cargo/config.toml'), 'include = ["lock.toml"]\n');
    writeFileSync(resolve(dir, '.cargo/lock.toml'), '[resolver]\nlockfile-path = "locks/Cargo.lock"\n');
    const refusal = (cwd, dev, env = {}) => {
      const built = spawnSync(process.execPath, ['--eval', `
        import { buildModule } from ${JSON.stringify(import.meta.resolve('../host/web-js/module.mjs'))};
        try { buildModule('sparkline', ${JSON.stringify(resolve(cwd, 'out'))}, false, ${JSON.stringify(resolve(moduleRoot, 'apps/sparkline'))}, { dev: ${dev} }); }
        catch (error) { console.log(error.message); }
      `], { cwd, env: { ...moduleEnv(cwd), ...env }, encoding: 'utf8', timeout: 30_000 });
      expect(built.status, built.stderr).toBe(0);
      return built.stdout;
    };
    const named = 'sparkline: Cargo\'s configuration names a lockfile (resolver.lockfile-path = ';
    expect(refusal(dir, false)).toStartWith(`${named}"locks/Cargo.lock")`);
    expect(refusal(plain, true, { [lockfileEnv]: 'env-only/Cargo.lock' })).toStartWith(`${named}"env-only/Cargo.lock"`);
    for (const at of [dir, plain]) expect(existsSync(resolve(at, 'target')), 'no Cargo build ran').toBe(false);
  } finally { for (const at of [dir, plain]) rmSync(at, { recursive: true, force: true }); }
}, 60_000);

defaultLockTest('authored wrappers keep their draw exports in either build order', () => {
  const root = resolve(import.meta.dir, '..');
  const appDir = resolve(root, 'apps/sparkline');
  const dir = moduleFixture('draw');
  try {
    const built = spawnSync(process.execPath, ['--eval', `
      import { readFileSync } from 'node:fs';
      import { buildModule } from ${JSON.stringify(import.meta.resolve('../host/web-js/module.mjs'))};
      const [dir, appDir] = ${JSON.stringify([dir, appDir])};
      const results = [true, false].map(devFirst => {
        const name = devFirst ? 'dev-first' : 'one-shot-first';
        const exportsDraw = (draw, dev) => {
          const wasm = buildModule(name, dir + '/' + name + (dev ? '-dev' : '-one-shot'), draw, appDir, { dev });
          return WebAssembly.Module.exports(new WebAssembly.Module(readFileSync(wasm))).some(e => e.name === 'exact_logic_draw');
        };
        return [exportsDraw(false, devFirst), exportsDraw(true, !devFirst), exportsDraw(false, devFirst)];
      });
      console.log(JSON.stringify(results));
    `], { cwd: dir, env: moduleEnv(dir), encoding: 'utf8', timeout: 240_000 });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    expect(JSON.parse(built.stdout)).toEqual([[false, true, false], [false, true, false]]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

// The dev loop's module is built at the dev profile and served as Cargo linked it, marked so a production build refuses
// it, for an app with its own module crate (Caltrain), one whose wrapper exact2 writes (Sparkline) and one whose host
// crates it generates (`exact new --rust`); every other build asks for the profile it shipped with before and is
// optimized. A `cargo` first on PATH stands in for Cargo's build: it records the arguments and the artifact's path and
// links an empty module there; every other command is Cargo's own.
(process.platform === 'win32' ? test.skip : defaultLockTest)('a dev loop module asks Cargo for the dev profile, and every other module build does not', async () => {
  const { createApp } = await import('../game/new.mjs');
  const dir = moduleFixture('profile'), bin = resolve(dir, 'bin'), log = resolve(dir, 'cargo.log');
  try {
    mkdirSync(bin);
    writeFileSync(resolve(bin, 'cargo'), `#!/bin/sh
sub=
for a in "$@"; do case $a in +*) ;; *) sub=$a; break;; esac; done
[ "$sub" = build ] || exec ${JSON.stringify(Bun.which('cargo'))} "$@"
prev=; profile=; manifest=
for a in "$@"; do
  [ "$prev" = --profile ] && profile=$a
  [ "$prev" = --manifest-path ] && manifest=$a
  [ "$a" = --release ] && profile=release
  prev=$a
done
name=$(sed -n 's/^name = "\\(.*\\)"$/\\1/p' "$manifest" | head -1 | tr - _)
artifact="$CARGO_TARGET_DIR/wasm32-unknown-unknown/$profile/$name.wasm"
echo "$artifact $*" >> ${JSON.stringify(log)}
mkdir -p "$(dirname "$artifact")"
printf '\\000asm\\001\\000\\000\\000' > "$artifact"
`, { mode: 0o755 });
    const generated = resolve(dir, 'tally');
    createApp(generated, { rust: true, title: 'Tally' });
    const built = spawnSync(process.execPath, ['--eval', `
      import { buildModule, moduleGrants, DEV_PROFILE } from ${JSON.stringify(import.meta.resolve('../host/web-js/module.mjs'))};
      import { existsSync, readFileSync } from 'node:fs';
      const [out, apps, log] = ${JSON.stringify([resolve(dir, 'out'), [['caltrain', resolve(moduleRoot, 'apps/caltrain')], ['sparkline', resolve(moduleRoot, 'apps/sparkline')], ['tally', generated]], log])};
      const builds = [];
      for (const [app, at] of apps) for (const dev of [true, false]) {
        const wasm = buildModule(app, out + '/' + app + dev, false, at, { dev });
        const refused = await moduleGrants(wasm, { production: true }).then(() => '', e => e.message);
        const [artifact, ...args] = readFileSync(log, 'utf8').trim().split('\\n').at(-1).split(' ');
        builds.push([app, dev, args, existsSync(artifact.replace(/\\.wasm$/, '.optimized.wasm')), refused.includes("a dev loop's Rust module")]);
      }
      console.log(JSON.stringify({ DEV_PROFILE, builds }));
    `], { cwd: dir, env: { ...moduleEnv(dir), PATH: `${bin}:${process.env.PATH}` }, encoding: 'utf8', timeout: 240_000 });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const { DEV_PROFILE, builds } = JSON.parse(built.stdout.trim().split('\n').at(-1));
    const dev = [`inherits=`, 'opt-level=1', 'lto=false', 'codegen-units=16', 'incremental=true'].map(setting => `profile.${DEV_PROFILE}.${setting}`);
    const profile = args => args.includes('--release') ? 'release' : args[args.indexOf('--profile') + 1];
    const settings = args => args.filter(a => a.startsWith(`profile.${DEV_PROFILE}.`)).map(a => a.replace(/=".*"$/, '='));
    expect(builds.map(([app, isDev, args, optimized, refused]) => [app, isDev, profile(args), settings(args), optimized, refused])).toEqual([
      ['caltrain', true, DEV_PROFILE, dev, false, true], ['caltrain', false, 'release', [], true, false],
      ['sparkline', true, DEV_PROFILE, dev, false, true], ['sparkline', false, 'release', [], true, false],
      ['tally', true, DEV_PROFILE, dev, false, true], ['tally', false, 'web', [], true, false],
    ]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

test('Rust and JavaScript share the app identity cases', async () => {
  const { namesApp } = await import('./variants.mjs');
  const cases = JSON.parse(readFileSync(resolve(import.meta.dir, 'fixtures/app-identity.json'), 'utf8'));
  for (const { named, app: id, base, namesApp: expected } of cases) {
    expect(namesApp(named, { app: { id }, variant: base === null ? undefined : { base } }), JSON.stringify({ named, id, base })).toBe(expected);
  }
});

// A mixed app's module, read as a native host composes it (`exact_data::Mixed::new` over `Placed::named`): its data
// names the app, under a variant its base or the variant, or none. The module is real, carrying the sources section;
// its `meta` answer is stood in for.
test('a mixed app’s Rust module is refused an app id that is not the app’s', async () => {
  const { moduleSources } = await import('../host/web-js/module.mjs');
  const dir = moduleFixture('sources'), path = resolve(dir, 'app.module.wasm');
  const name = new TextEncoder().encode('exact.rust_sources'), names = new TextEncoder().encode('["note"]');
  const section = [name.length, ...name, ...names];
  writeFileSync(path, new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, 0, section.length, ...section]));
  const memory = new WebAssembly.Memory({ initial: 1 }), out = 1024;
  const meta = (appId, kind = 0) => {
    const bytes = [], u32 = n => bytes.push(n & 255, n >>> 8 & 255, n >>> 16 & 255, n >>> 24 & 255);
    const string = s => { const b = new TextEncoder().encode(s); u32(b.length); bytes.push(...b); };
    u32(20); bytes.push(kind); string(appId ?? ''); string('');
    new Uint8Array(memory.buffer, out, bytes.length).set(bytes);
    return { memory, exact_logic_abi: () => 20, exact_logic_create: () => 1, exact_logic_alloc: () => 16, exact_logic_call: () => appId === null ? 1 : 0, exact_logic_output: () => out, exact_logic_output_len: () => bytes.length };
  };
  const instantiate = WebAssembly.instantiate;
  const sources = (appId, manifest, kind) => {
    WebAssembly.instantiate = async () => ({ exports: meta(appId, kind) });
    return moduleSources(path, manifest).then(list => list, error => error.message);
  };
  try {
    const app = { app: { id: 'test.mixed' } }, variant = { app: { id: 'test.mixed.beta' }, variant: { name: 'beta', base: 'test.mixed' } };
    expect(await sources('', app)).toEqual(['note']);
    expect(await sources('test.mixed', app)).toEqual(['note']);
    expect(await sources('', variant)).toEqual(['note']);
    expect(await sources('test.mixed.beta', variant)).toEqual(['note']);
    expect(await sources('test.other', app)).toBe('its Rust data\'s app_id is "test.other", but app.ts\'s is "test.mixed": the two halves of a mixed app declare one identity, so return the same id or an empty one');
    expect(await sources('test.mixed', variant)).toEqual(['note']);
    expect(await sources('test.other', variant)).toBe('its Rust data\'s app_id is "test.other", but app.ts\'s is "test.mixed.beta" (a variant of "test.mixed"): the two halves of a mixed app declare one identity, so return either id or an empty one');
    expect(await sources('\ufefftest.mixed', app)).toStartWith('its Rust data\'s app_id is "\ufefftest.mixed"');
    for (const [appId, kind] of [[null, 0], ['', 1]]) expect(await sources(appId, app, kind)).toBe('its Rust module did not answer `meta`, the seam\'s first call');
  } finally {
    WebAssembly.instantiate = instantiate;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the web module exports the source app.json\'s rust.data names, in the grammar it copies (LLP 1153.003 D2)', () => {
  const data = (fields) => rustDataOf({ rust: { data: { crate: 'mail-data', type: 'mail_data::Mail', ...fields } } });
  expect(data({})).toEqual({ krate: 'mail-data', ty: 'mail_data::Mail', lib: 'mail_data', source: 'mail_data::Mail::default()' });
  for (const source of ['mail_data::Mail', 'mail_data::Mail::new()', 'mail_data::Mail::new(true)', 'mail_data::Mail::new(3, "a, b")',
    "mail_data::Mail::new(',', ')')", 'mail_data::Mail::new(\'"\', "/*keep*/")', 'mail_data::Mail::new(1e-3, 2_000u32, -4.5f64)']) {
    expect(data({ source }).source).toBe(source);
  }
  // A local, a reference, a nested call, a builder chain, another type, or a bake's own constructor names nothing
  // the module can copy.
  for (const source of ['mail_data::Mail::new(path)', 'source', 'mail_data::Mail::from(&config)', 'mail_data::Mail::new(mail_data::Mode::Fast)',
    'mail_data::Mail::new(0..end)', 'mail_data::Mail::new(false).with_auth(true)', 'other_data::Mail', 'mail_data::Mail::for_bake()']) {
    expect(() => data({ source })).toThrow("a source built from anything else is a module of its own (rust.module.package)");
  }
  expect(() => data({ type: 'Mail' })).toThrow('rust.data.type is a path');
  expect(() => data({ mode: 'off' })).toThrow('not mode');
  expect(rustDataOf({ rust: { mode: 'off' } })).toBeNull();
  // An app that names neither a module nor a data crate has no Rust module, and is told.
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-module-source-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), '{}');
    expect(() => buildModule('mail', resolve(dir, 'out'), false, dir)).toThrow('its web build bakes with no Rust data source');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// LLP 1153.003 D2: the JS target runs only the Rust source app.json's rust.data names, so a web crate that links the
// app's data crate without it is refused with the line to add, not built into a page that answers nothing.
test('a web crate linking a data crate app.json does not name is refused with the rust.data line', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-undeclared-')), out = resolve(dir, 'dist');
  const write = (path, text) => { mkdirSync(dirname(resolve(dir, path)), { recursive: true }); writeFileSync(resolve(dir, path), text); };
  try {
    write('app.json', JSON.stringify({ name: 'Pins', app: { id: 'test.pins', name: 'Pins' }, rust: 'off' }));
    write('app.contract', 'component App\n  resource message = message() as shape string\n  view\n    column\n      text message\n');
    write('data/Cargo.toml', '[package]\nname = "pins-data"\nversion = "0.1.0"\nedition = "2021"\n');
    write('web/Cargo.toml', '[package]\nname = "pins-web"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\npins-data = { path = "../data" }\n');
    write('web/build.rs', 'fn main() { let _ = contract::bake(plan, pins_data::Pins::new(3)); }\n');
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', dir, '--out', out, '--render', 'none'], { cwd: moduleRoot, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir } });
    expect(built.status, built.stdout + built.stderr).toBe(1);
    expect(built.stderr).toContain('web/Cargo.toml links pins-data, a crate beside app.json, and app.json names no rust.data: the web build runs only the Rust source rust.data names');
    expect(built.stderr).toContain('\n  "rust": { "mode": "off", "data": { "crate": "pins-data", "type": "pins_data::<Type>", "source": "pins_data::<Type>::new(…)" } }\n');
    const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
    expect(undeclaredRustData('pins', dir, manifest)).toContain('links pins-data');
    // A module of the app's own answers instead, and a web crate that links none of the app's crates has no Rust source.
    expect(undeclaredRustData('pins', dir, { ...manifest, rust: { module: { package: 'pins-logic' } } })).toBeNull();
    write('web/Cargo.toml', '[package]\nname = "pins-web"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\ncontract = { path = "../../contract/cli" }\n');
    expect(undeclaredRustData('pins', dir, manifest)).toBeNull();
    // A source the build script defines and composes with app.ts links no crate, and is refused all the same.
    write('web/build.rs', 'mod pins { pub struct Pins; }\nfn main() { exact_js_bake::build_mixed_with(std::path::Path::new(".."), "web", &pins::Pins, &[], |m| todo!()).unwrap(); }\n');
    const inline = undeclaredRustData('pins', dir, manifest);
    expect(inline).toContain('pins: web/build.rs composes a Rust source with app.ts (exact_js_bake::build_mixed_with), and app.json names no rust.data');
    expect(inline).toContain('"data": { "crate": "pins-data", "type": "pins_data::<Type>"');
    rmSync(resolve(dir, 'data'), { recursive: true });
    expect(undeclaredRustData('pins', dir, manifest)).toContain('"data": { "crate": "<crate>", "type": "<library>::<Type>"');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a mixed contract build leaves the Cargo provider types even when checking fails', async () => {
  mkdirSync(resolve(moduleRoot, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(moduleRoot, 'target/mixed-provider-types-'));
  const env = { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: resolve(dir, 'target'), CARGO_NET_OFFLINE: 'true', HERMES_LEAN_SYS_OFFLINE: '1' };
  const write = (name, text) => { mkdirSync(dirname(resolve(dir, name)), { recursive: true }); writeFileSync(resolve(dir, name), text); };
  const run = () => spawnSync(process.execPath, [resolve(moduleRoot, 'scripts/exact.mjs'), 'contract', 'build', 'app.contract'], { cwd: dir, env, encoding: 'utf8', timeout: 240_000 });
  const declarations = () => readFileSync(resolve(dir, 'app.contract.d.ts'), 'utf8');
  try {
    write('Cargo.toml', `[workspace]\nmembers = ["data", "web"]\nresolver = "2"\n[profile.dev]\ndebug = 0\n[patch.crates-io]\n${patchLines(dir).join('\n')}\n`);
    write('data/Cargo.toml', `[package]\nname = "provider-data"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\nexact-runner = { path = ${JSON.stringify(resolve(moduleRoot, 'runner'))} }\n`);
    const data = `pub const RUST_SOURCES: &[&str] = &["rust"];
pub struct Rust;
impl exact_runner::DataSource for Rust {
    fn app_id(&self) -> &str { "test.providers" }
    fn query(&mut self, _: &str, _: &[exact_runner::Value]) -> Result<exact_runner::Value, exact_runner::DataError> {
        Ok(exact_runner::Value::str("Rust"))
    }
}
`;
    write('data/src/lib.rs', data);
    write('web/Cargo.toml', `[package]\nname = "provider-web"\nversion = "0.1.0"\nedition = "2021"\n[build-dependencies]\nprovider-data = { path = "../data" }\nexact-js-bake = { path = ${JSON.stringify(resolve(moduleRoot, 'js/bake'))} }\nexact-data = { path = ${JSON.stringify(resolve(moduleRoot, 'data'))} }\n`);
    write('web/src/lib.rs', '');
    write('web/build.rs', `fn main() {
    exact_js_bake::build_mixed_with(
        std::path::Path::new(".."), "web", &provider_data::Rust, provider_data::RUST_SOURCES,
        |javascript| Box::new(exact_data::Mixed::new(javascript, provider_data::Rust,
            if provider_data::RUST_SOURCES.is_empty() { &["javascript", "rust"] } else { &["javascript"] },
            provider_data::RUST_SOURCES).unwrap()),
    ).unwrap();
}
`);
    const manifest = { name: 'Provider', app: { id: 'test.providers', name: 'Provider' }, deploy: { store: { web: '0' } } };
    write('app.json', JSON.stringify({ ...manifest, rust: { data: { crate: 'provider-data', type: 'provider_data::Rust', source: 'provider_data::Rust' } } }));
    write('app.contract', 'component App\n  resource javascript = javascript() as shape string\n  resource rust = rust() as shape string\n  view\n    column\n      text javascript\n      text rust\n');
    const source = `import type { TypeScriptSources, TypeScriptAnswer } from './app.contract.d.ts';
export const grants = '';
const sources: TypeScriptSources = { javascript: () => 'TypeScript' };
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`;
    write('app.ts', source);
    const locked = spawnSync('cargo', ['generate-lockfile', '--offline'], { cwd: dir, env, encoding: 'utf8', timeout: 60_000 });
    expect(locked.status, locked.stdout + locked.stderr).toBe(0);
    let checked = run();
    expect(checked.status, checked.stdout + checked.stderr).toBe(0);
    expect(declarations()).toContain('Exclude<Source, "rust">');
    checked = run();
    expect(checked.status, checked.stdout + checked.stderr).toBe(0);
    write('app.ts', source.replace("{ javascript: () => 'TypeScript' }", '{}'));
    checked = run();
    expect(checked.status).toBe(1);
    expect(checked.stdout + checked.stderr).toContain("Property 'javascript' is missing");
    expect(declarations()).toContain('Exclude<Source, "rust">');
    write('app.ts', source);
    write('data/src/lib.rs', data.replace('&["rust"];', '&[];'));
    checked = run();
    expect(checked.status).toBe(1);
    expect(checked.stdout + checked.stderr).toContain("Property 'rust' is missing");
    expect(declarations()).toContain('export type TypeScriptSource = Source;');
    write('app.ts', source.replace("javascript: () => 'TypeScript'", "javascript: () => 'TypeScript', rust: () => 'Moved'"));
    checked = run();
    expect(checked.status, checked.stdout + checked.stderr).toBe(0);
    write('data/src/lib.rs', data);
    write('app.ts', source.replace("{ javascript: () => 'TypeScript' }", '{}'));
    checked = run();
    expect(checked.status).toBe(1);
    expect(checked.stdout + checked.stderr).toContain("Property 'javascript' is missing");
    expect(declarations()).toContain('Exclude<Source, "rust">');
    // LLP 1153.003 D2: the JS target runs only the source rust.data names, so a build that composes a source
    // app.json does not name is refused, not type-checked against declarations that leave its sources to app.ts.
    write('app.json', JSON.stringify(manifest));
    checked = run();
    expect(checked.status).toBe(1);
    expect(checked.stdout + checked.stderr).toContain('web/build.rs composes a Rust source with app.ts (exact_js_bake::build_mixed_with), and app.json names no rust.data');
    expect(checked.stdout + checked.stderr).toContain('"data": { "crate": "provider-data", "type": "provider_data::<Type>"');
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);
