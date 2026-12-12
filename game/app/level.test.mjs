import {test, expect, spyOn} from 'bun:test';
import {mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync, realpathSync, symlinkSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {gameDefaults, gameShells, prepareContractGame, renderGraph, sharesAppleEntry} from './shells.mjs';

test('external shells use the SDK toolchain and refresh stale generated pins', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-shell-toolchain-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    const authored = '[toolchain]\nchannel = "author-owned"\n';
    writeFileSync(resolve(dir, 'rust-toolchain.toml'), authored);
    const game = gameDefaults(dir).game;
    const generate = () => gameShells(dir, game, resolve(import.meta.dir, '..'));
    const generated = resolve(dir, '.shells/rust-toolchain.toml');
    const pin = readFileSync(resolve(import.meta.dir, '../../rust-toolchain.toml'), 'utf8');
    generate();
    expect(readFileSync(generated, 'utf8')).toBe(pin);
    const manifest = Bun.TOML.parse(readFileSync(resolve(dir, '.shells/Cargo.toml'), 'utf8'));
    expect(realpathSync(resolve(dir, '.shells', manifest.patch['crates-io'].accesskit_windows.path)))
      .toBe(realpathSync(resolve(import.meta.dir, '../../vendor/accesskit-windows')));
    writeFileSync(generated, '[toolchain]\nchannel = "stale"\n');
    generate();
    expect(readFileSync(generated, 'utf8')).toBe(pin);
    expect(readFileSync(resolve(dir, 'rust-toolchain.toml'), 'utf8')).toBe(authored);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('a level-only game bakes its declared type without an art directory', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-level-shell-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{}}));
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    const game = gameDefaults(dir).game;
    gameShells(dir, game, resolve(import.meta.dir, '..'));
    const build = readFileSync(resolve(dir, '.shells/gpu/build.rs'), 'utf8');
    expect(build).toContain('type Logic = game_logic::Island;');
    expect(build).toContain('bake_files::bake_game_level::<Logic>');
    expect(build.replaceAll('\\\\', '/')).toContain('bake/src/files.rs');
    expect(build).not.toContain('bake_art(');
    const bakeMain = readFileSync(resolve(dir, '.shells/bake/main.rs'), 'utf8');
    expect(bakeMain.replaceAll('\\\\', '/')).toContain('contract/cli/src/output.rs');
    expect(bakeMain).toContain('output::blocking_output();');
    expect(bakeMain.indexOf('output::blocking_output();')).toBeLessThan(bakeMain.indexOf('std::env::args_os()'));
    const bakeManifest = Bun.TOML.parse(readFileSync(resolve(dir, '.shells/bake/Cargo.toml'), 'utf8'));
    expect(bakeManifest.target['cfg(unix)'].dependencies.libc).toBe('0.2');
    expect(readFileSync(resolve(dir, '.shells/gpu/Cargo.toml'), 'utf8')).not.toContain('exact-game-bake.workspace = true');
    expect(readFileSync(resolve(dir, '.shells/web/Cargo.toml'), 'utf8')).not.toContain('exact-data-host');
    const windows = Bun.TOML.parse(readFileSync(resolve(dir, '.shells/windows/Cargo.toml'), 'utf8'));
    expect(windows.dependencies['exact-painted'].workspace).toBe(true);
    expect(windows.dependencies['ibex2-sqlite'].workspace).toBe(true);
    for (const kind of ['apple', 'linux', 'windows', 'android']) {
      const shell = Bun.TOML.parse(readFileSync(resolve(dir, `.shells/${kind}/Cargo.toml`), 'utf8'));
      const deps = kind === 'android' ? shell.target['cfg(target_os = "android")'].dependencies : shell.dependencies;
      expect(deps['exact-logic'].workspace).toBe(true);
    }
    const web = Bun.TOML.parse(readFileSync(resolve(dir, '.shells/web/Cargo.toml'), 'utf8'));
    expect(web.dependencies['ibex2-sqlite']).toBeUndefined();
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('Linux integration tests run beside the generated shell', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-linux-tests-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    mkdirSync(resolve(dir, 'linux/tests'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    const source = '#[test]\nfn pads() {}\n';
    writeFileSync(resolve(dir, 'linux/tests/pads.rs'), source);
    const other = '#[test]\nfn controls() {}\n';
    writeFileSync(resolve(dir, 'linux/tests/controls.rs'), other);
    gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
    expect(readFileSync(resolve(dir, '.shells/linux/tests/pads.rs'), 'utf8')).toBe(source);
    expect(readFileSync(resolve(dir, '.shells/linux/tests/controls.rs'), 'utf8')).toBe(other);
    const manifestText = readFileSync(resolve(dir, '.shells/linux/Cargo.toml'), 'utf8');
    const manifest = Bun.TOML.parse(manifestText);
    expect(manifest.bin[0].test).not.toBe(false);
    expect(manifest['dev-dependencies']['exact-update'].path).toBeDefined();
    rmSync(resolve(dir, 'linux/tests/pads.rs'));
    gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
    expect(existsSync(resolve(dir, '.shells/linux/tests/pads.rs'))).toBe(false);
    expect(readFileSync(resolve(dir, '.shells/linux/tests/controls.rs'), 'utf8')).toBe(other);
    expect(readFileSync(resolve(dir, '.shells/linux/Cargo.toml'), 'utf8')).toBe(manifestText);
    rmSync(resolve(dir, 'linux/tests/controls.rs'));
    gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
    expect(existsSync(resolve(dir, '.shells/linux/tests/controls.rs'))).toBe(false);
    const bare = Bun.TOML.parse(readFileSync(resolve(dir, '.shells/linux/Cargo.toml'), 'utf8'));
    expect(bare.bin[0].test).toBe(false);
    expect(bare['dev-dependencies']).toBeUndefined();
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('a declared app data crate is linked into generated game hosts', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-data-shell-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    mkdirSync(resolve(dir, 'data/src'), {recursive:true});
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{data:{crate:'island-data',type:'SaveData'}}}));
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'data/Cargo.toml'), '[package]\nname = "island-data"\nversion = "0.1.0"\nedition = "2021"\nworkspace = "../.shells"\n');
    const game = gameDefaults(dir).game;
    gameShells(dir, game, resolve(import.meta.dir, '..'));
    const workspace = readFileSync(resolve(dir, '.shells/Cargo.toml'), 'utf8');
    const web = readFileSync(resolve(dir, '.shells/web/Cargo.toml'), 'utf8');
    const linux = readFileSync(resolve(dir, '.shells/linux/Cargo.toml'), 'utf8');
    expect(workspace).toContain('"../data"');
    for (const manifest of [web, linux]) {
      expect(manifest).toContain('exact-data-host.workspace = true');
      expect(manifest.match(/app-data = /g)).toHaveLength(2);
    }
    for (const host of ['web', 'apple', 'linux']) {
      const build = readFileSync(resolve(dir, `.shells/${host}/build.rs`), 'utf8');
      expect(build).toContain('let source: app_data::SaveData = Default::default();');
      expect(build).toContain('let host_work = exact_game_app::hands_out_work!(source);');
      expect(build).toContain(`exact_game_app::bake_data_declaration("${host}",`);
    }
    writeFileSync(resolve(dir, 'data/Cargo.toml'), '[package]\nname = "other-data"\nversion = "0.1.0"\nworkspace = "../.shells"\n');
    expect(() => gameShells(dir, game, resolve(import.meta.dir, '..')))
      .toThrow('game.data.crate island-data must name the package');
    writeFileSync(resolve(dir, 'data/Cargo.toml'), '[package]\nname = "island-data"\nversion = "0.1.0"\nworkspace = ".."\n');
    expect(() => gameShells(dir, game, resolve(import.meta.dir, '..')))
      .toThrow('set package.workspace = "../.shells"');
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('a game with an update store is refused before its shells are generated', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-store-shell-'));
  const shells = () => gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    for (const platform of ['android', 'ios', 'macos', 'linux', 'windows', 'web']) {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({deploy:{store:{[platform]:'A'}}}));
      expect(shells).toThrow(`deploy.store.${platform} is "A", but games take no over-the-air updates today`);
      expect(existsSync(resolve(dir, '.shells'))).toBe(false);
    }
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({deploy:{store:{android:'0', ios:'0'}}}));
    shells();
    expect(existsSync(resolve(dir, '.shells/android/Cargo.toml'))).toBe(true);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('render declarations fail before creating or changing generated files', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-render-declaration-'));
  const valid = {crate:'island-render', hooks:'view::Hooks', shaders:'shaders::REGISTRY'};
  const write = value => writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{render:value}}));
  const shells = () => gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    for (const invalid of [null, [], {}, {...valid, crate:'island'}, {...valid, hooks:'x()'}, {...valid, shaders:'&[]'}, {...valid, shaders:null}, {...valid, extra:true}]) {
      write(invalid); expect(shells).toThrow('game.render'); expect(existsSync(resolve(dir, '.shells'))).toBe(false);
    }
    write(valid); expect(shells).toThrow('requires'); expect(existsSync(resolve(dir, '.shells'))).toBe(false);
    mkdirSync(resolve(dir, 'render/src'), {recursive:true});
    const manifest = resolve(dir, 'render/Cargo.toml');
    writeFileSync(manifest, '[package]\nname = "wrong-render"\nworkspace = "../.shells"\n');
    expect(shells).toThrow('must name the package'); expect(existsSync(resolve(dir, '.shells'))).toBe(false);
    writeFileSync(manifest, '[package]\nname = "island-render"\nworkspace = ".."\n');
    expect(shells).toThrow('package.workspace'); expect(existsSync(resolve(dir, '.shells'))).toBe(false);
    writeFileSync(manifest, '[package]\nname = "island-render"\nworkspace = "../.shells"\n');
    shells(); const before = readFileSync(resolve(dir, '.shells/Cargo.toml'), 'utf8');
    write({...valid, shaders:'call()'}); expect(shells).toThrow('game.render');
    expect(readFileSync(resolve(dir, '.shells/Cargo.toml'), 'utf8')).toBe(before);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('render hooks compose with audio/assets and never enter generated host or build dependencies', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-render-shell-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true}); mkdirSync(resolve(dir, 'render/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'render/Cargo.toml'), '[package]\nname = "island-render"\nworkspace = "../.shells"\n');
    const generate = game => {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game}));
      gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
      return readFileSync(resolve(dir, '.shells/gpu/src/lib.rs'), 'utf8');
    };
    for (const audio of [false,true]) for (const assets of [false,true]) {
      const plain = generate({audio,assets});
      const manifests = Object.fromEntries(['gpu','web','apple','linux','windows'].map(kind => [kind, readFileSync(resolve(dir, `.shells/${kind}/Cargo.toml`), 'utf8')]));
      for (const shaders of [undefined,'shaders::REGISTRY']) {
        const hooked = generate({audio,assets,render:{crate:'island-render',hooks:'view::Hooks',...(shaders ? {shaders} : {})}});
        expect(hooked).toBe(plain.replace(');', `, hooks = game_render::view::Hooks${shaders ? ', shaders = game_render::shaders::REGISTRY' : ''});`));
        const gpu = readFileSync(resolve(dir, '.shells/gpu/Cargo.toml'), 'utf8');
        expect(gpu.split('[build-dependencies]')[1]).not.toContain('game-render');
        expect(gpu.match(/game-render = /g)).toHaveLength(1);
        for (const kind of ['web','apple','linux','windows']) expect(readFileSync(resolve(dir, `.shells/${kind}/Cargo.toml`), 'utf8')).toBe(manifests[kind]);
        expect(readFileSync(resolve(dir, '.shells/Cargo.toml'), 'utf8')).toContain('../render');
      }
      expect(generate({audio,assets})).toBe(plain);
      expect(readFileSync(resolve(dir, '.shells/gpu/Cargo.toml'), 'utf8')).toBe(manifests.gpu);
    }
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('render crate source and shader changes invalidate GPU proof inputs without invalidating the host', async () => {
  const {proofInputs, proofInputExcluded} = await import('../proof.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-render-inputs-')), app = resolve(dir, 'game/games/island');
  const write = (file, value) => { const path = resolve(app,file); mkdirSync(resolve(path,'..'),{recursive:true}); writeFileSync(path,value); };
  try {
    write('app.contract','component Island\n  view\n'); write('logic/src/lib.rs','logic');
    write('render/Cargo.toml','[package]\nname="island-render"\n');
    write('render/src/lib.rs','hooks'); write('render/shaders/fog.wgsl','shader');
    const read = () => proofInputs(dir, app, resolve(dir, 'cache'));
    for (const file of ['render/Cargo.toml','render/src/lib.rs','render/shaders/fog.wgsl','render/build.mjs']) {
      expect(proofInputExcluded(`game/games/island/${file}`,'island')).toBe(false);
      const before=read(); write(file,'changed'); const after=read();
      expect(after.gpu).not.toBe(before.gpu); expect(after.host).toBe(before.host);
    }
  } finally { rmSync(dir,{recursive:true,force:true}); }
});

test('the old game.presentation key fails with its rename', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-render-rename-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{presentation:{crate:'island-presentation', type:'Hooks'}}}));
    expect(() => gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..')))
      .toThrow('game.presentation is now game.render');
    expect(existsSync(resolve(dir, '.shells'))).toBe(false);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('the bake writes the render crate its assembled shader inventory, engine preludes included', async () => {
  const {ENGINE_PRELUDES} = await import('../../scripts/app.mjs');
  // The sets are the renderer's own constants, file for file.
  const materials = readFileSync(resolve(import.meta.dir, '../render/src/hooks/materials.rs'), 'utf8');
  const constant = name => [...materials.slice(materials.indexOf(`pub const ${name}`)).split(');')[0].matchAll(/shaders\/(\w+\.wgsl)/g)].map(m => m[1]);
  expect(ENGINE_PRELUDES['exact-game-render:material']).toEqual(constant('MATERIAL_WGSL'));
  expect(ENGINE_PRELUDES['exact-game-render:material_shadows']).toEqual(constant('MATERIAL_SHADOWS_WGSL'));
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-render-inventory-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true}); mkdirSync(resolve(dir, 'render/shaders'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'render/Cargo.toml'), '[package]\nname = "island-render"\nworkspace = "../.shells"\n');
    writeFileSync(resolve(dir, 'render/shaders/sky.wgsl'), '// sky body\n');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{render:{crate:'island-render', hooks:'Hooks'}},
      gpu:{shaderRoots:['render/shaders'], shaderPreludes:{sky:['exact-game-render:frame']}}}));
    gameShells(dir, gameDefaults(dir).game, resolve(import.meta.dir, '..'));
    const frame = readFileSync(resolve(import.meta.dir, '../render/src/shaders/frame.wgsl'), 'utf8');
    expect(readFileSync(resolve(dir, '.shells/shaders/sky.wgsl'), 'utf8')).toBe(`${frame}\n// sky body\n`);
    const config = readFileSync(resolve(dir, '.shells/.cargo/config.toml'), 'utf8');
    expect(config).toContain(`EXACT_GAME_SHADERS = ${JSON.stringify(resolve(realpathSync(dir), '.shells/shaders'))}`);
    expect(config).toContain(`build-dir = ${JSON.stringify(resolve(realpathSync(dir), 'target'))}`);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('starter and Beacons retarget glow through the row handle', () => {
  for (const file of ['../new/logic/src/lib.rs', '../games/beacons/logic/src/lib.rs']) {
    const source = readFileSync(resolve(import.meta.dir, file), 'utf8');
    expect(source).toContain('beacon.glow_to(1.0, 0.5)');
    expect(source).toContain('beacon.name()');
    expect(source).not.toMatch(/require_mut::<Glow>|\.0\.to\(|tick_end\(/);
  }
});

test('a game shares the Apple host only when the build will bake the shared entry (#559)', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-shared-entry-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{}}));
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    const game = gameDefaults(dir).game, sdk = resolve(import.meta.dir, '..');
    const shell = () => readFileSync(resolve(dir, '.shells/apple/Cargo.toml'), 'utf8') + readFileSync(resolve(dir, '.shells/apple/build.rs'), 'utf8');
    const shares = env => {
      gameShells(dir, game, sdk, {env});
      const text = shell();
      // The dependency and the build script's call are one decision.
      expect(text.includes('exact-game-apple.workspace = true')).toBe(text.includes('bake_shared_declaration('));
      return text.includes('bake_shared_declaration(');
    };
    expect(shares({})).toBe(true);
    expect(shares({EXACT_APPLE_LINK:'all', EXACT_UPDATE_TRUST:'production'})).toBe(true);
    expect(shares({EXACT_UPDATE_TRUST:'production'})).toBe(false);
    expect(shares({EXACT_APPLE_LINK:'plan'})).toBe(false);
    expect(shares({EXACT_NATIVE_SOURCE:'0'.repeat(64)})).toBe(false);
    expect(shares({EXACT_RUST_BUNDLE:dir})).toBe(false);
    expect(sharesAppleEntry({link:['sqlite']}, {EXACT_APPLE_LINK:'plan'})).toBe(false);
    expect(sharesAppleEntry({link:['sqlite']}, {EXACT_UPDATE_TRUST:'production'})).toBe(false);
    expect(sharesAppleEntry({link:['sqlite']}, {EXACT_APPLE_LINK:'all', EXACT_UPDATE_TRUST:'production'})).toBe(true);
    expect(sharesAppleEntry({preload:{feed:{url:'https://example.com/feed'}}}, {})).toBe(false);
    expect(sharesAppleEntry({preload:{}}, {})).toBe(true);
    expect(sharesAppleEntry({frame_health:{mode:'off'}}, {})).toBe(false);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('a lock captured before the shared Apple host keeps the game on its own host until the lock is refreshed (#559)', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-shared-apple-'));
  try {
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({game:{}}));
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "exact-runner"\nversion = "0.1.0"\n');
    const game = gameDefaults(dir).game, sdk = resolve(import.meta.dir, '..');
    const sharesHost = () => /^exact-game-apple\.workspace = true$/m.test(readFileSync(resolve(dir, '.shells/apple/Cargo.toml'), 'utf8'));
    gameShells(dir, game, sdk, {env:{}});
    expect(sharesHost()).toBe(false);
    gameShells(dir, game, sdk, {env:{}, updateLock:true});
    expect(sharesHost()).toBe(true);
  } finally { rmSync(dir, {recursive:true, force:true}); }
});

test('the bake warns when logic can enable a renderer dependency', () => {
  const logic = { id: 'logic', name: 'sample-logic', dependencies: [] };
  const metadata = { packages: [logic], workspace_members: ['logic'], resolve: { nodes: [] } };
  const game = { crate: logic.name };
  const warn = spyOn(console, 'warn').mockImplementation(() => {});
  try {
    renderGraph(metadata, game);
    expect(warn).not.toHaveBeenCalled();
    logic.dependencies.push({ name: 'exact-game-render', rename: 'renderer', optional: true, kind: null });
    renderGraph(metadata, game);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn).toHaveBeenCalledWith('warning: hook code in the logic crate: its optional features are outside the determinism lint run, and the logic crate can name renderer types; move it to render/');
    warn.mockClear();
    logic.dependencies = [{ name: 'exact-game-render', optional: false, kind: null, target: 'cfg(unix)' }];
    renderGraph(metadata, game);
    expect(warn).toHaveBeenCalledTimes(1);
  } finally {
    warn.mockRestore();
  }
});

for (const kind of ['dev', 'build']) {
  test(`the bake does not warn about a ${kind} dependency on the renderer`, () => {
    const logic = { id: 'logic', name: 'sample-logic', dependencies: [{ name: 'exact-game-render', kind }] };
    const metadata = { packages: [logic], workspace_members: ['logic'], resolve: { nodes: [] } };
    const warn = spyOn(console, 'warn').mockImplementation(() => {});
    try {
      renderGraph(metadata, { crate: logic.name });
      expect(warn).not.toHaveBeenCalled();
    } finally {
      warn.mockRestore();
    }
  });
}

test('Contract and bake write identical game manifests through a directory link', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-game-link-'));
  try {
    const dir = resolve(root, 'original-game'), alias = resolve(root, 'alias-game');
    mkdirSync(resolve(dir, 'logic/src'), {recursive:true});
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'impl Game for Island { const ID: &\'static str = "island"; }');
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Ready"\n');
    symlinkSync(dir, alias, process.platform === 'win32' ? 'junction' : 'dir');
    expect(prepareContractGame(['build', resolve(alias, 'app.contract')])).toBe(true);
    const manifest = () => readFileSync(resolve(dir, '.shells/app.json'), 'utf8');
    const prepared = manifest();
    gameShells(alias, gameDefaults(alias).game, resolve(import.meta.dir, '..'));
    expect(JSON.parse(manifest()).app.name).toBe('Original Game');
    expect(prepared).toBe(manifest());
    expect(prepareContractGame(['build', resolve(alias, 'app.contract')])).toBe(true);
    expect(manifest()).toBe(prepared);
    // A missing input directory is left for the Contract compiler to diagnose, not reported as a manifest error.
    expect(prepareContractGame(['build', resolve(root, 'missing/app.contract'), '--json'])).toBe(true);
  } finally { rmSync(root, {recursive:true, force:true}); }
});
