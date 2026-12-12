// An app's Rust data source as a standalone logic module (LLP 1029.000,
// ABI 20) for the JS runtime, when the app declares none of its own: a
// generated crate exporting the source app.json's `rust.data` names (LLP
// 1153.003 D2), which the native hosts bake with too.
// usage: bun host/web-js/module.mjs <app> [--out <dir>] → <dir>/app.module.wasm
//        bun host/web-js/module.mjs --prebuild: what every app's web build
//        shares (the compiler, the leaf modules), compiled and kept for the
//        machine, so no app's first build compiles them.
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { closeSync, constants as fsConstants, cpSync, existsSync, fstatSync, lstatSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, join, normalize, posix, relative, resolve, sep } from 'node:path';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
// Also for its PATH: the pinned binaryen (and Cargo) as every web build has
// them, so a prebuild optimizes and keeps what an app's build would.
import { awaitBuildOutput, bakeWatchEnv, cargoCheckout, refuseStdLockfile, WEB_STD, WEB_SIZE, WEB_TOOLCHAIN, shaderRoots, shaderPreludeFiles, injectedProfiles, resolveApp, wasmRemapFlags, webToolchainEnv } from '../../scripts/app.mjs';
import { appCrateName, authoredWebBake, rustDataOf, undeclaredDataCrate } from '../../scripts/app-shells.mjs';
import { namesApp } from '../../scripts/variants.mjs';
import { appCrates, linkedCrate } from '../../scripts/cargo-check.mjs';
import { SETUP_FETCHES, filesystem, filesystemRead, withHostDeployment } from '../../scripts/filesystem.mjs';
import { appSourceFiles } from '../../scripts/app-imports.mjs';
import { copyBytes } from './glue.mjs';
import { withoutBase } from './route-pattern.js';
import { buildTreeFile, copyStaticTreeIfPresent, listAssets, planRows, replaceBuild, webContentType } from '../web/serve.mjs';
import { fileCard, readAssetIndex } from '../../scripts/deploy-signing.mjs';
import { builtSettings } from '../../js/bake/src/__exact_env.mjs';
import { webPackageBindingChanged, webPackageEntries } from '../../js/bake/src/package-config.mjs';
import { proofInputs } from '../../game/inputs.mjs';
import { keptProducts } from '../../scripts/kept.mjs';
import { RustMissing, compilerCargo, compilerFrom, fromSet, fromSets, fetchedTool, launch, pinnedToolchain, rustMissing, freshCompiler } from '../../scripts/tools.mjs';
import { EXE, physicalPath, slashRelative, within, writtenPath } from '../../scripts/paths.mjs';
import { sourceDateEpoch } from '../../scripts/install-page.mjs';
import { runnerOwnedSource } from '../../scripts/source-compat.mjs';
// Most tables use only ECMAScript at import time. Detect a host read even under
// `typeof` or a caught exception, so an answer for the build VM never qualifies a browser-only branch.
async function scriptModuleTags(dist, base, factoryTags) {
  const vm = await import('node:vm');
  const options = { strings: false, wasm: false };
  const properties = vm.runInNewContext('Object.getOwnPropertyDescriptors(globalThis)', {}, { contextCodeGeneration: options });
  delete properties.globalThis;
  let hostRead = false;
  const context = vm.createContext(new Proxy(Object.defineProperties(Object.create(null), properties), {
    get(target, key) {
      if (typeof key === 'string' && !Object.hasOwn(target, key)) {
        hostRead = true;
        throw new ReferenceError(key);
      }
      return Reflect.get(target, key);
    },
  }), { codeGeneration: options });
  const origin = 'https://exact.invalid', modules = new Map();
  function load(url) {
    if (modules.has(url.href)) return modules.get(url.href);
    const path = url.origin === origin && withoutBase(url.pathname, base);
    const file = path && buildTreeFile(dist, path);
    if (!file) throw new Error(url.href);
    const module = new vm.SourceTextModule(readFileSync(file.path, 'utf8'), {
      context, identifier: url.href, initializeImportMeta(meta) { meta.url = url.href; },
    });
    modules.set(url.href, module);
    return module;
  }
  let timer;
  try {
    const module = load(new URL(base + 'modules/index.js', origin));
    await module.link((specifier, parent) => {
      if (!/^(?:\.{1,2}\/|\/)/.test(specifier)) throw new Error(specifier);
      return load(new URL(specifier, parent.identifier));
    });
    await Promise.race([module.evaluate({ timeout: 2000 }), new Promise((_, reject) => { timer = setTimeout(reject, 2000); })]);
    const tags = factoryTags(module.namespace);
    return hostRead ? null : tags;
  } catch { return null; } finally { clearTimeout(timer); }
}

/** The `Bun.WebView` backend used to read a DOM-dependent module roster.
 * Off macOS, pass `--no-sandbox` (and `--disable-dev-shm-usage` on Linux) so
 * Chromium starts on CI runners, containers and root build environments. */
export function webModuleBackend(chrome, platform = process.platform) {
  if (platform === 'darwin') return 'webkit';
  if (chrome.unavailable) throw new Error(chrome.unavailable);
  return {
    type: 'chrome',
    path: chrome.executable,
    argv: ['--no-sandbox', ...(platform === 'linux' ? ['--disable-dev-shm-usage'] : [])],
  };
}

/** Read the table in the staged page when its initialization needs a browser. */
export async function webModuleTags(dist, base, required, release, { platform = process.platform } = {}) {
  const entry = resolve(dist, 'modules/index.js');
  if (!existsSync(entry)) return [];
  let view, server, timer;
  try {
    const { factoryTags } = await import('../../scripts/launch-modules.mjs');
    const tags = await scriptModuleTags(dist, base, factoryTags);
    if (tags) return tags;
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const url = new URL(request.url);
      const path = url.origin === server.url.origin && withoutBase(url.pathname, base);
      const file = path && buildTreeFile(dist, path, request.headers.get('Accept') ?? '');
      if (!file) return new Response(null, { status: 404 });
      return new Response(Bun.file(file.path), { headers: {
        'Content-Type': webContentType(file.route),
        'Content-Security-Policy': "default-src 'self' data: blob:; script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:; style-src 'self' 'unsafe-inline'",
      } });
    } });
    let chrome = null;
    if (platform !== 'darwin') {
      const { chromium } = await import('../../scripts/agent-launch.mjs');
      chrome = chromium();
    }
    const backend = webModuleBackend(chrome, platform);
    view = new Bun.WebView({ backend });
    const read = async () => {
      await view.navigate(new URL(base, server.url).href);
      return view.evaluate(`(async () => (${factoryTags})(await import(new URL('./modules/index.js', document.baseURI))))()`);
    };
    return await Promise.race([read(), new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error('module initialization timed out')), 15000);
    })]);
  } catch (cause) {
    const message = `web: cannot read the factory roster for ${required.join(', ')}: ${cause.message}`;
    if (release) throw new Error(message, { cause });
    console.warn(`warning: ${message}`);
    return null;
  } finally { clearTimeout(timer); view?.close(); server?.stop(true); }
}

/** The development URL for frames/<name>.contract. */
export const frameURL = name => '/__dev/frames/' + encodeURIComponent(name).replaceAll("'", '%27');

export const frameFixturePath = frame => frame.slice(0, -'.contract'.length) + '.fixture.mts';

/** Files whose bytes enter a frame's output, and public URLs the browser reads itself. */
export async function recordFrameAssets(gen, appDir, manifest, rustModule, gpuCrates) {
  const graph = resolve(gen, 'dev-sources.json'), inputs = JSON.parse(readFileSync(graph));
  const plan = readFileSync(resolve(gen, 'app.plan'));
  const baked = [
    ...planRows(plan, 'sounds', ['src']).map(row => row.src),
    ...planRows(plan, 'faces', ['source']).map(row => row.source),
    ...planRows(plan, 'profiles', ['src']).map(row => row.src),
  ];
  for (const icons of [manifest, ...(manifest.alternate_icons ?? [])]) {
    for (const entry of [...(icons.icons ?? []), ...(icons.color_scheme_dark?.icons ?? [])]) baked.push(entry.src);
  }
  inputs.baked = baked.filter(Boolean).map(name => resolve(appDir, name));
  const depFiles = rustModule ? [moduleDepInfo.get(rustModule)] : [];
  if (gpuCrates.length) {
    const app = resolveApp(appDir);
    for (const crate of gpuCrates) depFiles.push(resolve(app.target, 'wasm32-unknown-unknown/web', crate.replaceAll('-', '_') + '.d'));
    for (const dir of shaderRoots(app)) if (existsSync(dir)) inputs.baked.push(...readdirSync(dir).map(name => resolve(dir, name)));
    inputs.baked.push(...shaderPreludeFiles(app));
  }
  for (const dep of depFiles) inputs.baked.push(...compilerPaths(readFileSync(dep, 'utf8'), appDir).filter(path => within(appDir, path) && !within(gen, path)));
  const output = dirname(gen), publicName = path => slashRelative(appDir, path);
  const settings = builtSettings(output).sourceInputs?.reads ?? [];
  // Keep the URL and the plan from one publication when the compiler also consumed the public file.
  const names = [...new Set([...inputs.sources, ...inputs.baked, ...settings.filter(r => r.kind === 'file').map(r => r.path)].map(publicName))];
  inputs.captured = [];
  for (const path of names.filter(name => /^(assets|deck)\//.test(name))) {
    if (!statSync(resolve(appDir, path), { throwIfNoEntry: false })?.isFile()) continue;
    const bytes = await filesystemRead({ op: 'get', root: appDir, path });
    if (bytes === null) throw new Error(path + ' disappeared while building the frame');
    mkdirSync(dirname(resolve(output, path)), { recursive: true });
    writeFileSync(resolve(output, path), Buffer.from(bytes, 'base64'));
    inputs.captured.push(path);
  }
  inputs.publicAssets = [];
  for (const value of planRows(plan)) {
    if (!/^(?:\.\/|\/)?(?:assets|deck)\//.test(value)) continue;
    try {
      const path = decodeURIComponent(new URL(value, 'http://localhost/').pathname).slice(1);
      if (/^(assets|deck)\//.test(path)) inputs.publicAssets.push(path);
    } catch { /* the browser cannot request this path */ }
  }
  writeFileSync(graph, JSON.stringify(inputs));
}

/** Only the selected frame's fixture enters its TypeScript capture. */
export function frameFixture(app, frame) {
  if (!frame) return null;
  const path = frameFixturePath(frame), stat = lstatSync(path, { throwIfNoEntry: false });
  if (!stat) return null;
  const root = realpathSync.native(app), physical = realpathSync.native(path);
  if (!stat.isFile() || !within(root, physical)) throw new Error(`${path}: a frame fixture must be a regular file inside the app`);
  return slashRelative(root, physical);
}

/** The preview's dispatcher accepts the app's TypeScript sources and calls introduced by the frame.
 * The app retains its grants, hooks and original handler for every unanswered call. */
export function frameAnswer(file, types) {
  return `import * as app from './app';
${types}
import fixture from ${JSON.stringify('./' + file)};
import type { SourceMap as AppSources, TypeScriptSources } from './app.contract.d.ts';
export * from './app';
type Providers = { [S in TypeScriptSource]?: (args: Args<S>, store: Store, storage: Storage, native?: NativeModule | null) => Result<S> | Promise<Result<S>> };
type Allowed = keyof TypeScriptSources | Exclude<TypeScriptSource, keyof AppSources>;
const checked: Providers & Partial<TypeScriptSources> = fixture satisfies Record<Exclude<keyof typeof fixture, Allowed>, never>;
const overrides: Providers = checked;
const live: TypeScriptAnswer = app.answer;
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => {
  const provide = Object.hasOwn(overrides, source) ? overrides[source] : undefined;
  return provide ? provide(args, store, storage, native) : live(source, args, store, storage, native);
};`;
}

export { EXE };
import { buildScriptDir, compilerPaths, crateDir, depInfoOf, fresh as cargoFresh, refreshCargoRustBindings, usesWasmGetrandom } from '../../scripts/cargo-dep-info.mjs';
export { buildScriptDir, crateDir, depInfoOf, freshCompiler };
export const fresh = (product, dep, also = []) => cargoFresh(product, dep, also);
import { BINARYEN_DOWNLOAD } from '../web/stages.mjs';

// ECMA-426 §6 and §9.2. Only the generated column and source index are needed to charge a span to its module.
function vlq(segment, at) {
  const digits = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  let value = 0, place = 1, digit;
  do {
    digit = digits.indexOf(segment[at++]);
    if (digit < 0) throw new Error('invalid source-map VLQ');
    value += (digit & 31) * place;
    place *= 32;
  } while (digit & 32);
  return [value % 2 ? -Math.floor(value / 2) : value / 2, at];
}

/** Module shares of the minified launch script. A line ending, a one-field segment or text before a line's first
 * mapping has no source. Columns count UTF-16 units. A character split by a mapping belongs to its starting span. */
export function entrySizeReport(chunk, out) {
  const map = chunk.map, mappings = map.mappings.split(';'), counts = new Map();
  const lines = chunk.code.split(/(\r\n|[\r\n\u2028\u2029])/);
  const add = (source, bytes) => { if (bytes) counts.set(source, (counts.get(source) ?? 0) + bytes); };
  let source = 0;
  for (let i = 0; i < lines.length; i += 2) {
    const line = lines[i];
    let column = 0, start = 0, owner = null;
    for (const segment of (mappings[i / 2] || '').split(',')) {
      if (!segment) continue;
      const [advance, at] = vlq(segment, 0);
      column += advance;
      const low = line.charCodeAt(column), high = line.charCodeAt(column - 1);
      const end = low >= 0xdc00 && low <= 0xdfff && high >= 0xd800 && high <= 0xdbff ? column + 1 : column;
      add(owner, Buffer.byteLength(line.slice(start, end)));
      start = end;
      if (at < segment.length) { source += vlq(segment, at)[0]; owner = map.sources[source]; }
      else owner = null;
    }
    add(owner, Buffer.byteLength(line.slice(start)));
    if (lines[i + 1]) add(null, Buffer.byteLength(lines[i + 1]));
  }
  const gen = realpathSync.native(resolve(out, '.gen'));
  const moduleName = source => {
    const path = resolve(out, source);
    return relative(gen, existsSync(path) ? realpathSync.native(path) : path);
  };
  const bytes = Buffer.from(chunk.code), rows = [...counts].sort((a, b) => b[1] - a[1]);
  return [`Launch script ${chunk.fileName}, ${bytes.length} B (${gzipSync(bytes).length} B gzip)`, 'Minified bytes by source module',
    ...rows.map(([source, n]) => `  ${n} B  ${source == null ? '(unmapped)' : moduleName(source)}`)].join('\n');
}

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../..');
// The web toolchain's size build (scripts/app.mjs WEB_TOOLCHAIN): std built
// for size, panics abort without text, and no path of this machine or
// checkout in the bytes (`wasmRemapFlags`, as every web-profile wasm build).
// Asked of rustc once, when a module is built.
const WEB = WEB_TOOLCHAIN;
let wasmFlags;
const WASM_FLAGS = () => (wasmFlags ??= [...WEB_STD, ...wasmRemapFlags(null, WEB)]);
// A wasm link's flags: the toolchain is checked once first, so a machine that
// cannot link is refused with its install command (scripts/cargo-check.mjs).
let linkChecked = false;
const LINK_FLAGS = (extra = []) => { if (!linkChecked) { webToolchainEnv(process.env, { linksWasm: true }); linkChecked = true; } return extra.length ? [...WEB_STD, ...wasmRemapFlags(null, WEB, extra)] : WASM_FLAGS(); };
// Each directory a WEB_STD build runs Cargo in, under each lockfile variable, once Cargo's configuration there names
// no lockfile (`refuseStdLockfile`).
const stdChecked = new Set();
const checkStd = (cwd, what) => {
  const key = `${cwd}\0${process.env.CARGO_RESOLVER_LOCKFILE_PATH ?? ''}`;
  if (!stdChecked.has(key)) { refuseStdLockfile(process.env, cwd, what); stdChecked.add(key); }
};
// What those flags say apart from this checkout's path, for a kept module's group.
const WASM_FLAGS_KEY = () => WASM_FLAGS().map(f => f.replaceAll(root, '.'));
// Under this checkout's own target/ (AGENTS.md: never another checkout's):
// a module built from one worktree's sources is never another's.
const TARGET_DIR = process.env.CARGO_TARGET_DIR ? resolve(root, process.env.CARGO_TARGET_DIR) : resolve(root, 'target');
const MODULES = resolve(TARGET_DIR, 'web-js-modules');
const TARGET = resolve(MODULES, 'target');
// A leaf module's own target directory: the leaves build at once, and one
// Cargo holds a target directory's lock for the whole of its build.
const leafTarget = (name) => resolve(MODULES, `target-${name}`);

// A leaf module, and the compiler, hold nothing of an app: one some checkout
// of this machine compiled from these bytes is taken (scripts/kept.mjs,
// `~/.cache/exact/web-modules`), and one compiled here is kept. A production
// build takes one too: a leaf is built at the same release profile either way,
// and an entry is taken only for the same bytes of every input.
const kept = keptProducts({ root, cache: 'web-modules', env: process.env, skip: [TARGET_DIR], label: 'web-js' });
// A leaf is kept as `wasm-opt` left it: which one ran is part of what it is.
let wasmOpt;
const WASM_OPT = () => (wasmOpt ??= spawnSync('wasm-opt', ['--version'], { encoding: 'utf8' }).stdout ?? null);
// What a prebuild left in the cache, by product: whether it is kept for these sources.
const held = new Map();

// `wasm-opt -Oz` from `input` to `output`, or, when binaryen is missing or
// fails, `input` copied there unoptimized and said so, as host/web/build.mjs
// does: a missing tool is named, never left for a later ENOENT to report.
const unoptimized = new Set();
const OPT = ['-Oz', '--enable-bulk-memory', '--enable-nontrapping-float-to-int', '--enable-sign-ext', '--enable-mutable-globals', '--enable-simd'];
function optimized(opt, input, output, label) {
  if (opt.status === 0) return output;
  // Not optimized: a leaf is not kept for other checkouts (`buildLeaf`).
  unoptimized.add(output);
  if (input !== output) cpSync(input, output);
  // `warning: ` so the web build's filter of this piped child's lines passes it on (LLP 1156.006.000 D10).
  process.stderr.write(`warning: ${label}: ${opt.error?.code === 'ENOENT' ? `wasm-opt not on PATH (binaryen: brew install binaryen, or ${BINARYEN_DOWNLOAD})` : `wasm-opt failed: ${(opt.stderr ?? '').trim().split('\n').at(-1)}`}; shipped unoptimized\n`);
  return output;
}
function optimize(input, output, label) {
  return optimized(spawnSync('wasm-opt', [...OPT, input, '-o', output], { stdio: ['ignore', 'ignore', 'pipe'], encoding: 'utf8' }), input, output, label);
}
/** `spawnSync`'s answer, without blocking: `{ status, error, stderr }`. */
function run(cmd, args, options, capture = false) {
  return new Promise(done => {
    const child = spawn(cmd, args, { ...options, stdio: capture ? ['ignore', 'ignore', 'pipe'] : ['ignore', 'inherit', 'inherit'] });
    let stderr = '';
    child.stderr?.on('data', d => { stderr += d; });
    child.on('error', error => done({ status: null, error, stderr }));
    child.on('close', status => done({ status, stderr }));
  });
}
const optimizeAsync = async (input, output, label) => optimized(await run('wasm-opt', [...OPT, input, '-o', output], {}, true), input, output, label);
// Every build of this checkout that uses a module copies it from here, and
// builds run at once (conformance's --jobs), while a module taken from the
// machine's cache is copied here again at each build. So a module is written
// beside its place by `write` and renamed onto it: a reader copies the old
// bytes or the new, never a file still being written (a page got an empty
// motion.wasm, had no motion engine, and its drags did nothing).
function replace(path, write) {
  const temp = `${path}.${process.pid}.tmp`, clean = () => rmSync(temp, { force: true });
  const land = (value) => { try { renameSync(temp, path); return value; } finally { clean(); } };
  let written;
  try { written = write(temp); } catch (error) { clean(); throw error; }
  return written instanceof Promise ? written.then(land, (error) => { clean(); throw error; }) : land(written);
}
const cargoWasmArgs = (manifest, profile = ['--release'], extra = []) => [`+${WEB}`, 'build', ...profile, '--target', 'wasm32-unknown-unknown', '--manifest-path', manifest, ...LINK_FLAGS(extra)];
function cargoWasm(manifest, args, profile, extra = []) {
  return spawnSync('cargo', [...cargoWasmArgs(manifest, profile, extra), ...args], { stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, CARGO_TARGET_DIR: TARGET, EXACT_RUST_BINDINGS: '1' } });
}
// The dev loop's app module: the profile a build ships (`inherits`) without whole-module LTO, in parallel units and
// incremental, so an edit recompiles the data crate and relinks. It is given on Cargo's command line, so no manifest,
// and no other build's arguments or cache keys, carry it. The page takes it without `wasm-opt`, marked so that no
// production build ships it (`moduleGrants`).
export const DEV_PROFILE = 'web-dev';
const devProfile = inherits => [['inherits', inherits], ['opt-level', 1], ['lto', false], ['codegen-units', 16], ['incremental', true]]
  .flatMap(([key, value]) => ['--config', `profile.${DEV_PROFILE}.${key}=${JSON.stringify(value)}`]).concat('--profile', DEV_PROFILE);
const DEV_MARK = 'exact.dev-module';
/** A custom section named DEV_MARK (WebAssembly core spec 5.5.3), appended to a module. */
function devMarked(bytes) {
  const leb = n => { const out = []; do { out.push((n & 0x7f) | (n > 0x7f ? 0x80 : 0)); n >>>= 7; } while (n); return out; };
  const name = [...new TextEncoder().encode(DEV_MARK)], body = [...leb(name.length), ...name];
  return Buffer.concat([bytes, Buffer.from([0, ...leb(body.length), ...body])]);
}
/** Cargo's dep-info for each module `buildModule` built, by its staged path. */
const moduleDepInfo = new Map();
/** An unchanged generated crate keeps its mtime for Cargo. */
const keep = (path, text) => { if (!existsSync(path) || readFileSync(path, 'utf8') !== text) writeFileSync(path, text); };
/** A generated crate's `Cargo.lock`: the workspace's, again whenever the
 * workspace's changes, so it builds the versions the workspace pins (and
 * that a kept module's group names). */
function lockFrom(crate) {
  const lock = readFileSync(resolve(root, 'Cargo.lock')), from = resolve(crate, 'Cargo.lock.from'), id = createHash('sha256').update(lock).digest('hex');
  if (existsSync(resolve(crate, 'Cargo.lock')) && existsSync(from) && readFileSync(from, 'utf8') === id) return;
  writeFileSync(resolve(crate, 'Cargo.lock'), lock);
  writeFileSync(from, id);
}

const LOCKFILE_KEY = 'resolver.lockfile-path';

// Cargo prunes unused pins. Start each resolution with Exact's full lockfile
// and preserve the build lockfile's mtime when the result is identical.
function resolveDevLock(lock, readMetadata) {
  const dir = mkdtempSync(resolve(dirname(lock), 'resolve-'));
  try {
    const seed = resolve(dir, 'Cargo.lock');
    writeFileSync(seed, readFileSync(resolve(root, 'Cargo.lock')));
    const metadata = readMetadata(['--config', `${LOCKFILE_KEY}=${JSON.stringify(seed)}`]);
    const resolved = readFileSync(seed);
    if (!existsSync(lock) || !resolved.equals(readFileSync(lock))) replace(lock, temp => writeFileSync(temp, resolved));
    return metadata;
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

/** Resolve the module's graph, refreshing a dev wrapper's default lockfile from Exact's pins. */
export function moduleMetadata(manifest, env, dev = false) {
  const readMetadata = (args = []) => {
    const result = spawnSync('cargo', [`+${WEB}`, 'metadata', '--offline', '--format-version', '1', '--manifest-path', manifest, ...args],
      { env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
    if (result.status !== 0) throw new Error(`module metadata: ${result.stderr || result.error?.message}`);
    return JSON.parse(result.stdout);
  };
  return { metadata: dev ? resolveDevLock(resolve(dirname(manifest), 'Cargo.lock'), readMetadata) : readMetadata(), locked: dev };
}

/** A built `app.js` past this is an order of magnitude over what the apps here build, and near what a host refuses
 * (a 25 MiB limit in one report): a guess, for a warning that fails nothing. */
export const APP_JS_WARN_BYTES = 8 << 20;
/** What a build says of a built `app.js` of `bytes` past that size, with the compiler's line of plan code by component
 * (`costs`) when it gave one; '' below it. Two apps reached 30 MB with no word (LLP 1156.006.000 D4). */
export const sizeWarning = (name, bytes, costs = '') => bytes <= APP_JS_WARN_BYTES ? ''
  : `warning: ${name} is ${(bytes / 2 ** 20).toFixed(1)} MiB. The plan expands each component use. Different mount bodies can add launch code. Add --sizes to the web build for bytes by source module.${costs ? ` ${costs}` : ''}`;
/** What separates two directories of one app name (two worktrees of an app) in the names made from it: twelve hex
 * of the directory's real path, as `host/web/dev.mjs` keys `dev-generations` (LLP 1156.006.000 D13). Every app's
 * module builds into one Cargo target, where one crate name from two directories is one product and one claim. */
export const dirKey = (dir) => createHash('sha256').update(realpathSync(dir)).digest('hex').slice(0, 12);

// A path as a TOML basic string. JSON's escapes are TOML's, so a Windows path's
// backslashes (`C:\Users`) are not read as escapes.
const tomlString = (path) => JSON.stringify(path);

// The workspace's `[patch.crates-io]` table, its vendor paths made absolute, under `checkout`, for a crate outside the workspace.
const workspacePatch = (ws, checkout = root) => ws.slice(ws.indexOf('[patch.crates-io]')).split('\n[')[0]
  .replace(/path = "(vendor[^"]*)"/g, (_, path) => `path = ${tomlString(resolve(checkout, path))}`);

/** Cargo's module at `wasm`, optimized to `<out>/app.module.wasm`, or for the dev loop (`dev`) as Cargo linked it. */
function module(manifest, name, out, label, writeInputs, dev = false) {
  const wasm = resolve(TARGET, 'wasm32-unknown-unknown', dev ? DEV_PROFILE : 'release', `${name}.wasm`), done = resolve(out, 'app.module.wasm');
  mkdirSync(out, { recursive: true });
  const crate = dirname(manifest);
  const release = awaitBuildOutput({ id: label, dir: crate }, resolve(TARGET, '.claims', `${name}.lock`));
  try {
    writeInputs?.();
    prepareModule(wasm, done, { manifest, targetDir: TARGET, profile: dev ? DEV_PROFILE : 'release', wrapper: dev && !!writeInputs, dev }, (locked, extra) => {
      const args = locked ? ['--locked'] : [];
      if (cargoWasm(manifest, args, dev ? devProfile('release') : undefined, extra).status !== 0) throw new Error(`${label} did not build`);
    });
    moduleDepInfo.set(done, wasm.replace(/\.wasm$/, '.d'));
    return done;
  } finally { release(); }
}

/** The closed 4-import deterministic host table permitted for Rust Wasm data modules (LLP 1069.005 D5). */
const ALLOWED_MODULE_IMPORTS = { exact_data: ['random', 'agent_seed'], exact_clock: ['now', 'epoch'] };

/** Validate that a compiled Rust logic Wasm module uses only the closed 4-import table.
 * Throws an actionable diagnostic naming offending imports and crate-feature fixes for wasm-bindgen. */
export function checkWasmModuleImports(wasm, label = 'Rust module') {
  const compiled = wasm instanceof WebAssembly.Module ? wasm : new WebAssembly.Module(wasm);
  const bad = WebAssembly.Module.imports(compiled)
    .filter(i => i.kind !== 'function' || !Object.hasOwn(ALLOWED_MODULE_IMPORTS, i.module) || !ALLOWED_MODULE_IMPORTS[i.module].includes(i.name));
  if (!bad.length) return compiled;
  const names = bad.map(i => `${i.module}.${i.name}`);
  const hasBindgen = bad.some(i => i.module === 'wbg' || i.name.startsWith('__wbindgen_') || i.module.startsWith('./'));
  const hint = hasBindgen
    ? '; drop wasm-bindgen features such as getrandom/wasm_js, uuid/js, web-time, or chrono/wasmbind — Exact links getrandom 0.3/0.4 via its custom backend (--cfg getrandom_backend="custom") and provides exact_data::time::{monotonic_ms, unix_ms} for portable clocks'
    : '';
  throw new Error(`${label} has unsupported Wasm imports: ${names.join(', ')} (only exact_data.{random, agent_seed} and exact_clock.{now, epoch} are permitted; LLP 1069.005 D5)${hint}`);
}

const INSPECT_IMPORTS = {
  exact_data: { random: () => {}, agent_seed: () => -1 },
  exact_clock: { now: () => 0, epoch: () => 0 },
};

// A dev build's staging directory is replaced each time. Keep the optimized
// module beside Cargo's artifact so a new stage need not optimize it again.
// `wrapper`: a dev wrapper, whose lock `moduleMetadata` resolves; `dev`: the
// dev loop's module, served as Cargo linked it.
function prepareModule(wasm, done, { manifest, targetDir, profile, wrapper = false, dev = false }, build) {
  const cached = wasm.replace(/\.wasm$/, '.optimized.wasm'), from = `${cached}.from`;
  const env = { ...process.env, CARGO_TARGET_DIR: targetDir, EXACT_RUST_BINDINGS: '1' };
  const { metadata, locked } = moduleMetadata(manifest, env, wrapper);
  refreshCargoRustBindings(targetDir, 'wasm32-unknown-unknown', profile, metadata.packages, env, metadata.build_directory);
  const extra = usesWasmGetrandom(metadata) ? ['--cfg', 'getrandom_backend="custom"'] : [];
  build(locked, extra);
  const builtBytes = readFileSync(wasm);
  checkWasmModuleImports(builtBytes, wasm);
  if (dev) return void replace(done, temp => writeFileSync(temp, devMarked(builtBytes)));
  // Cargo may restore an older artifact when features change back.
  const id = createHash('sha256').update(builtBytes).update(JSON.stringify([WASM_OPT(), OPT])).digest('hex');
  if (!existsSync(cached) || !existsSync(from) || readFileSync(from, 'utf8') !== id) {
    replace(cached, temp => optimize(wasm, temp, 'module'));
    replace(from, temp => writeFileSync(temp, id));
  }
  replace(done, temp => cpSync(cached, temp, { preserveTimestamps: true }));
}

export function buildModule(app, out, draw = false, dir = resolve(root, 'apps', app), { dev = false } = {}) {
  checkStd(process.cwd(), app);
  const key = dirKey(dir);
  out ??= resolve(MODULES, `${app}-${key}`);
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  if (manifest.rust?.module?.package) return ownModule(app, out, dir, dev);
  // The source app.json's rust.data names (LLP 1153.003 D2), exported from a crate of its own whose one dependency is
  // the data crate.
  const data = rustDataOf(manifest);
  if (!data) return ownModule(app, out, dir, dev);
  // Canvas 2D draws only for a plan that has a 2D surface (logic/abi/src/draw.rs). Beside app.ts, the module carries
  // the sources Rust answers (logic/abi/src/sources.rs).
  const lib = `exact_logic_abi::export!(${data.ty}, ${data.source});\n${draw ? `exact_logic_abi::export_draw!(${data.ty});\n` : ''}${existsSync(resolve(dir, 'app.ts')) ? `exact_logic_abi::export_sources!(${data.lib}::RUST_SOURCES);\n` : ''}`;
  const resolved = resolveApp(dir);
  // An app whose host crates exact2 generates has the module as a member of that workspace (`.exact/shells/module`),
  // built --locked against the app's resolution, so a data crate's dependencies resolve once.
  if (resolved.generated) {
    try {
      const workspace = resolved.rust(), crate = resolve(workspace, 'module');
      const manifestPath = resolve(crate, 'Cargo.toml'), name = Bun.TOML.parse(readFileSync(manifestPath, 'utf8')).package.name;
      const wasm = resolve(resolved.target, 'wasm32-unknown-unknown', dev ? DEV_PROFILE : 'web', `${name.replaceAll('-', '_')}.wasm`), done = resolve(out, 'app.module.wasm');
      mkdirSync(out, { recursive: true });
      moduleDepInfo.set(done, wasm.replace(/\.wasm$/, '.d'));
      const release = awaitBuildOutput(resolved, resolve(resolved.target, '.claims', `${name}.lock`));
      try {
        keep(resolve(crate, 'src/lib.rs'), lib);
        prepareModule(wasm, done, { manifest: manifestPath, targetDir: resolved.target, profile: dev ? DEV_PROFILE : 'web', dev }, (_, extra) => {
          const args = [`+${WEB}`, 'build', '--locked', '--offline', ...dev ? devProfile('web') : ['--profile', 'web'], '--target', 'wasm32-unknown-unknown', '--manifest-path', manifestPath, ...injectedProfiles({ manifest }, workspace), ...LINK_FLAGS(extra)];
          if (spawnSync('cargo', args, { stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, CARGO_TARGET_DIR: resolved.target, EXACT_RUST_BINDINGS: '1' } }).status !== 0) throw new Error(`${app}: the module did not build; if Cargo says above that it could not download a crate offline, ${SETUP_FETCHES}`);
        });
        return done;
      } finally { release(); }
    } finally { resolved.releaseRust(); }
  }

  // The one the app's own host crates link by path, which they build, else the one beside app.json
  const dataCrate = linkedCrate(resolved.dir, data.krate) ?? appCrates(resolved.dir).find(crate => crate.name === data.krate)?.dir;
  if (!dataCrate) throw new Error(`${app}: app.json's rust.data.crate is ${data.krate}, which neither its host crates link by path nor is a crate beside app.json; name the data crate its host crates link, or link it by path from one of them`);
  const packageName = `exact-js-module-${resolved.name}-${key}${dev ? '-dev' : ''}`;
  // A stable path lets Cargo keep the dev wrapper fresh across stages. Its
  // own package name keeps Cargo from reusing a stage-local wrapper's artifact.
  const crate = dev ? resolve(MODULES, 'wrappers', packageName) : resolve(out, 'crate');
  mkdirSync(resolve(crate, 'src'), { recursive: true });
  // The data crate's workspace was authored, so the wrapper names the checkout as it does (scripts/paths.mjs).
  const checkout = cargoCheckout(resolved.dir, false);
  const writeInputs = () => {
    const ws = readFileSync(resolve(root, 'Cargo.toml'), 'utf8');
    const patch = workspacePatch(ws, checkout);
    keep(resolve(crate, 'Cargo.toml'), `[package]
name = "${packageName}"
version = "0.1.0"
edition = "2021"
publish = false
[lib]
crate-type = ["cdylib"]
[dependencies]
${data.krate} = { path = ${tomlString(dataCrate)} }
exact-logic-abi = { path = ${tomlString(resolve(checkout, 'logic/abi'))} }
[profile.release]
opt-level = "z"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
[workspace]
${ws.slice(ws.indexOf('[workspace.dependencies]')).split('\n[workspace.package]')[0]}
${patch}
`);
    keep(resolve(crate, 'src/lib.rs'), lib);
    if (!dev) lockFrom(crate);
  };
  return module(resolve(crate, 'Cargo.toml'), packageName.replaceAll('-', '_'), out, `${app}: the module`, writeInputs, dev);
}

/** The refusal of an app at `dir` whose web crate bakes a Rust source while `manifest` names neither `rust.data` nor
 * `rust.module.package`, or null. The JS target runs only the module the manifest names (LLP 1153.003 D2), so the
 * page would ship none and no request the source owns would be answered. The web crate bakes one when
 * `web/Cargo.toml` links a crate beside app.json, or when `web/build.rs` composes one with app.ts, which a source
 * defined in the build script itself does without linking any. */
export function undeclaredRustData(app, dir, manifest) {
  if (manifest.rust?.module?.package || manifest.rust?.data !== undefined) return null;
  let web;
  try { web = Bun.TOML.parse(readFileSync(resolve(dir, 'web/Cargo.toml'), 'utf8')); } catch { return null; }
  const tables = [web.dependencies, ...Object.values(web.target ?? {}).map(target => target?.dependencies)].filter(Boolean);
  const linked = new Set(tables.flatMap(Object.values).map(dep => dep?.path).filter(path => typeof path === 'string').map(path => resolve(dir, 'web', path)));
  const crates = appCrates(dir), crate = crates.find(crate => crate.name && linked.has(crate.dir));
  const consequence = 'the web build runs only the Rust source rust.data names, so this page would answer none of the app\'s requests';
  if (crate) return undeclaredDataCrate(`${app}: web/Cargo.toml links ${crate.name}, a crate beside app.json`, consequence, [crate], manifest);
  let script = '';
  try { script = readFileSync(resolve(dir, 'web/build.rs'), 'utf8'); } catch {}
  const composer = /\bexact_js_bake::(build_mixed(?:_with)?|build_beside)\s*\(/.exec(script)?.[1];
  return composer ? undeclaredDataCrate(`${app}: web/build.rs composes a Rust source with app.ts (exact_js_bake::${composer})`,
    `${consequence} the Rust source owns. A source that is not in a crate of its own beside app.json cannot be named: move it into one`,
    crates.filter(crate => crate.name && crate.dir !== resolve(dir, 'web')), manifest) : null;
}

/** The app's explicit logic module (`rust.module.package`, LLP 1029.000):
 * its crate already exports the ABI, built as the generated one is. */
function ownModule(app, out, dir, dev) {
  const pkg = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8')).rust?.module?.package;
  if (!pkg) throw new Error(`${app}: its web build bakes with no Rust data source, and app.json names no rust.module.package`);
  const manifest = readdirSync(dir).map(d => resolve(dir, d, 'Cargo.toml')).find(f => existsSync(f) && new RegExp(`^name\\s*=\\s*"${pkg}"`, 'm').test(readFileSync(f, 'utf8')));
  if (!manifest) throw new Error(`${app}: no crate in ${dir} is ${pkg}`);
  return module(manifest, pkg.replaceAll('-', '_'), out, `${app}: ${pkg}`, undefined, dev);
}

/** A logic module's `meta`, the seam's first call: the app id its data names and its grants, or null if it fails. */
function moduleMeta(instance, path) {
  const e = instance.exports, abi = e.exact_logic_abi();
  if (abi !== 20) throw new Error(`${path}: Rust module ABI ${abi} is not 20; rebuild it with this checkout`);
  const session = e.exact_logic_create(), request = new Uint8Array(5), p = e.exact_logic_alloc(request.length);
  if (!p) throw new Error(`${path}: Rust module refused to allocate ${request.length} bytes for meta`);
  new DataView(request.buffer).setUint32(0, abi, true);
  new Uint8Array(e.memory.buffer, p, request.length).set(request);
  if (e.exact_logic_call(session, p, request.length) !== 0) return null;
  const out = new Uint8Array(e.memory.buffer, e.exact_logic_output(session), e.exact_logic_output_len(session)).slice(), d = new DataView(out.buffer);
  // The reply's header: the ABI, then the kind of reply, 0 for `meta` (logic/abi/src/lib.rs `dispatch`).
  if (out.length < 5 || d.getUint32(0, true) !== abi || out[4] !== 0) return null;
  let at = 5;
  // The id exactly as Rust wrote it, a leading U+FEFF included, since the composition compares it byte for byte.
  const str = (ignoreBOM = false) => { const n = d.getUint32(at, true), t = new TextDecoder('utf-8', { ignoreBOM }).decode(out.subarray(at + 4, at + 4 + n)); at += 4 + n; return t; };
  return { appId: str(true), grants: str() };
}

const MOUNT_RESERVED = new Set(['assets', 'deck', 'gpu', 'fonts', 'node_modules', 'target', 'dist', 'web', 'apple', 'linux']);

/** Resolve and validate `app.json` `typescript.sources` mounts, matching `js/bake/src/lib.rs` `mounts`. */
export function resolveTypeScriptMounts(appDir, manifest) {
  const declared = manifest.typescript?.sources;
  if (declared === undefined) return [];
  if (!declared || typeof declared !== 'object' || Array.isArray(declared)) throw new Error('typescript.sources: an object of name → directory');
  const app = realpathSync.native(appDir);
  const mounts = Object.entries(declared).map(([name, path]) => {
    if (!/^[a-z][a-z0-9_-]*$/.test(name) || MOUNT_RESERVED.has(name))
      throw new Error(`typescript.sources.${name}: a lowercase name that is not one of ${[...MOUNT_RESERVED].join(', ')}`);
    if (typeof path !== 'string' || isAbsolute(path)) throw new Error(`typescript.sources.${name}: a path relative to the app`);
    let dir;
    try { dir = realpathSync.native(resolve(appDir, path)); } catch (e) {
      const driver = /(^|\/)snapback4\/ts\/?$/.test(path) ? `; this checkout's Snapback driver is "${relative(appDir, resolve(root, 'snapback4/ts'))}" from there` : '';
      throw new Error(`app.json typescript.sources.${name}: "${path}" is resolved from the app's directory, ${appDir}, to ${resolve(appDir, path)}, which ${e.code === 'ENOENT' ? 'does not exist' : `cannot be read (${e.code ?? e.message})`}${driver}`);
    }
    if (!statSync(dir).isDirectory() || within(app, dir) || within(dir, app))
      throw new Error(`typescript.sources.${name}: ${path} must be a directory outside the app that does not contain it`);
    return [name, dir];
  });
  for (const [i, [a, aDir]] of mounts.entries()) for (const [b, bDir] of mounts.slice(i + 1))
    if (within(bDir, aDir) || within(aDir, bDir))
      throw new Error(`typescript.sources.${a} and typescript.sources.${b} overlap; mount directories that do not contain each other`);
  return mounts;
}

/** Stage an app's TypeScript capture for `configure`, shared by `build.mjs` and `webGrants`. */
export function stageTypeScript(appDir, stage, { manifest, mounts, output = null, fixture = null, declarations = '', target = 'web', privateInputs = false }) {
  mkdirSync(stage, { recursive: true });
  const realStage = realpathSync.native(stage), realApp = realpathSync.native(appDir);
  const captured = new Map(), files = appSourceFiles(appDir, { manifest, mounts, output });
  if (fixture) files.set(fixture, resolve(realApp, fixture));
  for (const [file, path] of files) {
    const dest = resolve(realStage, file);
    if (dest === realStage || !within(realStage, dest)) throw new Error(`staged source escapes stage directory: ${file}`);
    mkdirSync(dirname(dest), { recursive: true });
    if (!within(realStage, realpathSync.native(dirname(dest)))) throw new Error(`staged source escapes stage directory: ${file}`);
    copyBytes(path, dest);
    if ((file === fixture || /\.(ts|[cm]?js)$/.test(file)) && !file.endsWith('.d.ts')) captured.set(file, readFileSync(path, 'utf8'));
  }
  writeFileSync(resolve(realStage, 'app.contract.d.ts'), declarations);
  writeFileSync(resolve(realStage, '__exact_paths.json'), JSON.stringify({ app: realApp, mounts, target, privateInputs }));
  writeFileSync(resolve(realStage, '__exact_backend_source.json'), JSON.stringify(Object.fromEntries(captured)));
  return realStage;
}

/** Run an authored `web/build.rs` that generates files imported by `app.ts`, shared by `build.mjs` and `webGrants`. */
export function prepareWebSources(appDir, manifest, app = basename(appDir)) {
  const webCrate = resolve(appDir, 'web');
  if (!authoredWebBake(webCrate)) return;
  if (existsSync(resolve(appDir, 'app.contract'))) resolveApp(appDir).rust();
  const r = spawnSync('cargo', ['check', '-q', '--locked', '--manifest-path', resolve(webCrate, 'Cargo.toml'), '--message-format=json-render-diagnostics'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer: 1 << 26, env: { ...process.env, ...bakeWatchEnv({ dir: appDir, manifest }) } });
  for (const line of (r.stdout ?? '').split('\n').filter(Boolean)) { const m = JSON.parse(line); if (m.reason === 'compiler-message' && m.message.rendered) process.stderr.write(m.message.rendered); }
  if (r.status !== 0) throw new Error(`${app}: its web build script failed`);
}

const appManifest = dir => existsSync(resolve(dir, 'app.json')) ? JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8')) : {};

/** Resolve `./` and `../` imports across `appDir` and its `typescript.sources` mounts, shared by `build.mjs` and `hasWebPackageEntry`. */
export function mountResolver(appDir, mounts) {
  const appRoots = [...new Set([resolve(appDir), realpathSync.native(appDir)])];
  const logical = path => {
    const mount = mounts.find(([, dir]) => within(dir, path));
    if (mount) return join(mount[0], relative(mount[1], path));
    const at = appRoots.find(dir => within(dir, path));
    return at === undefined ? null : relative(at, path);
  };
  return (spec, importer) => {
    if (!mounts.length || !importer || !/^\.\.?\//.test(spec)) return null;
    const from = logical(dirname(importer));
    if (from === null) return null;
    const target = normalize(join(from, spec));
    if (target === '..' || target.startsWith('..' + sep) || isAbsolute(target)) return null;
    const [first, ...rest] = target.split(sep), mount = mounts.find(([name]) => name === first);
    const base = mount ? resolve(mount[1], ...rest) : resolve(appRoots[0], target);
    return [base, `${base}.ts`, `${base}.js`, resolve(base, 'index.ts')].find(path => statSync(path, { throwIfNoEntry: false })?.isFile()) ?? null;
  };
}

/** Effective web grant specs `[label, spec]` for `appDir`: `app.ts` and any Rust data module. */
export async function webGrants(appDir) {
  const manifest = appManifest(appDir);
  const parts = [], ts = existsSync(resolve(appDir, 'app.ts'));
  if (ts) {
    const mounts = resolveTypeScriptMounts(appDir, manifest);
    prepareWebSources(appDir, manifest);
    const stage = mkdtempSync(resolve(tmpdir(), 'exact-web-grants-'));
    try {
      const real = stageTypeScript(appDir, stage, { manifest, mounts, privateInputs: true });
      const [{ parseSync }, { rolldown }, api] = await Promise.all([import('rolldown/utils'), import('rolldown'), import('../../js/bake/src/typescript.mjs')]);
      await api.configure(real, false, parseSync, true, rolldown, 'app.ts');
      parts.push(['app.ts', api.effectiveGrants(real, parseSync)]);
    } finally { rmSync(stage, { recursive: true, force: true }); }
  }
  const rust = !!(manifest.rust?.module || rustDataOf(manifest));
  if (!rust) { const err = undeclaredRustData(basename(appDir), appDir, manifest); if (err) throw new Error(err); }
  if (rust) {
    const out = mkdtempSync(resolve(tmpdir(), 'exact-rust-grants-'));
    try { parts.push([ts ? 'Rust module' : 'app', await moduleGrants(buildModule(appCrateName(appDir), out, false, appDir, { dev: true }))]); }
    finally { rmSync(out, { recursive: true, force: true }); }
  }
  return parts;
}

/** A logic module's `meta` (`{ appId, grants }`): a `production` build refuses a dev loop's module. */
export async function moduleInfo(path, { production = false } = {}) {
  const module = checkWasmModuleImports(readFileSync(path), path);
  const instance = await WebAssembly.instantiate(module, INSPECT_IMPORTS);
  if (production && WebAssembly.Module.customSections(module, DEV_MARK).length) throw new Error(`this production build was given a dev loop's Rust module (built at ${DEV_PROFILE}, not optimized): give --data or --plan a build made without --dev`);
  return moduleMeta(instance, path) ?? { appId: '', grants: '' };
}
/** A logic module's grants: what its storage requests may name, which decides whether the page ships the storage adapters. */
export const moduleGrants = async (path, options = {}) => (await moduleInfo(path, options)).grants;

/** The built module a build was given, or null: the one under `data` (`--data`; a synthetic plan takes its own's),
 * or with none the one beside the baked plan, under `bake`. A release over a bake ships the bake's `rust` directory
 * (build.mjs), so there the bake's module is read first. A build that bakes it reads its copy under `stage`, so the
 * module it ships is the one it baked through, whatever replaces the given one meanwhile (expo/exact#3608). */
export function givenModule(data, bake, production, stage) {
  const at = dir => dir && existsSync(resolve(dir, 'rust/wasm/app.module.wasm')) ? resolve(dir, 'rust/wasm/app.module.wasm') : null;
  const given = (production && at(bake)) || at(data ?? bake), copy = given && stage && !within(stage, given) && resolve(stage, 'given.module.wasm');
  return copy ? (copyBytes(given, copy), copy) : given;
}

/** What a logic module imports of the host, which decides what its page links: `loader`, the module that installs
 * it (rust-host.js supplies the host table, which a module that imports nothing has no use for), and `clock`,
 * whether it imports the seed or the clock (`exact_data.agent_seed`, `exact_clock.now`, `exact_clock.epoch`), which
 * the entry answers through rust-link.js. `exact_data.random` reads the browser's entropy and nothing of the
 * runtime's. `sha256` is of the bytes read, by which a build knows the module it ships is the one it read. */
export function moduleHostImports(path) {
  const wasm = readFileSync(path), imports = WebAssembly.Module.imports(checkWasmModuleImports(wasm, path));
  return {
    loader: imports.length ? 'rust-host.js' : 'rust-data.js',
    clock: imports.some(i => i.module === 'exact_clock' || (i.module === 'exact_data' && i.name === 'agent_seed')),
    sha256: createHash('sha256').update(wasm).digest('hex'),
  };
}

/** The sources a module beside app.ts answers, as its `exact_logic_abi::export_sources!` carries them, or null for a
 * module that carries none. The module is refused what a native host's composition refuses (`exact_data::Mixed::new`
 * over `Placed::named`): a source named twice or empty, and data whose app id is not the app (`namesApp`). */
export async function moduleSources(path, manifest) {
  const module = checkWasmModuleImports(readFileSync(path), path);
  const instance = await WebAssembly.instantiate(module, INSPECT_IMPORTS);
  const [section] = WebAssembly.Module.customSections(module, 'exact.rust_sources');
  if (!section) return null;
  const names = JSON.parse(new TextDecoder().decode(section)), bad = names.find((name, i) => !name || names.indexOf(name) !== i);
  if (bad !== undefined) throw new Error(`RUST_SOURCES names ${bad ? `\`${bad}\` twice` : 'an empty source'}: name each source once`);
  const meta = moduleMeta(instance, path);
  if (!meta) throw new Error('its Rust module did not answer `meta`, the seam\'s first call');
  if (!namesApp(meta.appId, manifest)) throw new Error(`its Rust data's app_id is ${JSON.stringify(meta.appId)}, but app.ts's is ${JSON.stringify(manifest.app.id)}${manifest.variant ? ` (a variant of ${JSON.stringify(manifest.variant.base)})` : ''}: the two halves of a mixed app declare one identity, so return ${manifest.variant ? 'either id' : 'the same id'} or an empty one`);
  return names;
}

/** Markdown pieces (LLP 1045 D3) as a loaded capability for the runtime:
 * the web host's own `exact_web_capabilities::markdown::pieces`, exported
 * alone from a wasm module the page fetches on its first Markdown node. */
export function buildMarkdown({ own = false, out = resolve(MODULES, 'markdown'), keepFresh = false } = {}) {
  const ws = readFileSync(resolve(root, 'Cargo.toml'), 'utf8');
  const patch = workspacePatch(ws);
  return buildLeaf('markdown', 'exact-web-capabilities', 'host/web-capabilities', { out, keepFresh, own, patch, lib: `//! Generated: Markdown pieces for the JS runtime.
static mut OUT: Vec<u8> = Vec::new();
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 { let mut v = Vec::<u8>::with_capacity(len); let p = v.as_mut_ptr(); std::mem::forget(v); p }
/// # Safety: \`ptr\` holds \`len\` UTF-8 bytes from \`alloc\`: the source, then
/// \`atoms\` bytes of its \`atoms\` JSON and \`faces\` of its \`atomFaces\`.
#[no_mangle]
pub unsafe extern "C" fn pieces(ptr: *mut u8, len: usize, atoms: usize, faces: usize, plain: bool) -> usize {
    let all = std::slice::from_raw_parts(ptr, len);
    let (source, rest) = all.split_at(len - atoms - faces);
    let (atoms, faces) = rest.split_at(atoms);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (source, atoms, faces) = (text(source), text(atoms), text(faces));
    drop(Vec::from_raw_parts(ptr, len, len));
    OUT = exact_web_capabilities::markdown::pieces(&source, &atoms, &faces, plain).into_bytes();
    #[allow(static_mut_refs)]
    OUT.len()
}
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn output() -> *const u8 { unsafe { OUT.as_ptr() } }
` });
}

/** The motion capability (LLP 1071 §7): `exact-web-js-motion`'s exports,
 * the one `exact_motion` Engine, as a wasm module the page fetches after
 * first paint when its plan uses motion. */
export function buildMotion({ own = false, out = resolve(MODULES, 'motion'), keepFresh = false } = {}) {
  return buildLeaf('motion', 'exact-web-js-motion', 'host/web-js/motion', { out, keepFresh, own });
}

/** The Markdown editor's rules (LLP 1045 D5), the crate the wasm host's
 * build makes its `markup-editor.wasm` from. */
export function buildEditor({ own = false, out = resolve(MODULES, 'editor'), keepFresh = false } = {}) {
  return buildLeaf('markup-editor', 'exact-markdown-editor', 'markdown/editor', { out, keepFresh, own });
}

/** The exclusions walker (LLP 1043.000 §3 D7): `exact-textflow`'s
 * `textflow-web` binary, as the wasm build builds its `textflow.wasm`. */
export async function buildFlow({ out = resolve(MODULES, 'flow'), keepFresh = false, own = false } = {}) {
  mkdirSync(out, { recursive: true });
  const { product, depInfo } = FLOW, wasm = resolve(out, 'textflow.wasm'), target = leafTarget('flow');
  // Its group asks rustc and wasm-opt for their versions: only when it is needed.
  const at = () => kept({ name: 'textflow.wasm', crate: 'exact-textflow', product, depInfo, file: wasm, toolchain: WEB, group: ['textflow-web', 'web', WASM_FLAGS_KEY(), OPT, WASM_OPT()],
    buildDirs: [resolve(target, 'wasm32-unknown-unknown/web/build'), resolve(target, 'web/build')], stamp: resolve(MODULES, 'kept', 'textflow.json') });
  // Built again only when something it was built from changed (`fresh`). A
  // prebuild keeps one built earlier on its receipt, or builds it again.
  // `own` (a tool set's): Cargo's build, whose dep-info the set records, never a copy that is merely newer.
  if (!own && fresh(wasm, depInfo)) {
    if (!keepFresh) return wasm;
    const again = at().keepAgain();
    if (again !== null) { held.set('textflow.wasm', again); return wasm; }
    rmSync(product, { force: true });
  }
  const leaf = own ? null : taken('textflow.wasm', at);
  if (leaf?.path) { replace(wasm, (temp) => cpSync(leaf.path, temp)); held.set('textflow.wasm', leaf.kept); return wasm; }
  const started = Date.now();
  checkStd(root, 'textflow.wasm');
  const r = await run('cargo', [`+${WEB}`, 'build', '--profile', 'web', '--target', 'wasm32-unknown-unknown', '-p', 'exact-textflow', '--bin', 'textflow-web', ...LINK_FLAGS()],
    { cwd: root, env: { ...process.env, CARGO_TARGET_DIR: target } });
  if (r.status !== 0) throw new Error('textflow.wasm did not build');
  const optimizedFlow = await replace(wasm, async (temp) => !unoptimized.has(await optimizeAsync(product, temp, 'textflow.wasm')));
  held.set('textflow.wasm', optimizedFlow && at().keep(started));
  return wasm;
}
const FLOW = { product: resolve(leafTarget('flow'), 'wasm32-unknown-unknown/web/textflow-web.wasm'), depInfo: resolve(leafTarget('flow'), 'wasm32-unknown-unknown/web/textflow-web.d') };

/** A leaf from where D5's order takes it, short of Cargo (LLP 1174): a tool set built on this machine, a module kept
 * for the machine (`at()`, which only a Rust toolchain can match), or a fetched set where one may run, as
 * `{ path, kept }` (whether the machine's cache holds it); null where Cargo builds it, which throws `RustMissing`
 * when Rust is missing. */
function taken(name, at) {
  const built = fromSet(name, 'built');
  if (built) return { path: built.path, kept: true };
  const missing = rustMissing();
  const kept = missing ? null : at().find();
  if (kept) return { path: kept, kept: true };
  const fetched = fetchedTool(name);
  if (fetched) return { path: fetched.path, kept: true };
  if (missing) throw new RustMissing(name);
  return null;
}
/** Whether the leaf `flag` names (host/web-js/build.mjs's `<flag>.flag`) is built and fresh here, or a tool set
 * holds it: then the web build needs no web toolchain for it. */
export function leafTaken(flag) {
  const [name, wasm, depInfo] = { markdown: ['markdown.wasm', ...leafAt('markdown')], motion: ['motion.wasm', ...leafAt('motion')], editor: ['markup-editor.wasm', ...leafAt('markup-editor')],
    flow: ['textflow.wasm', resolve(MODULES, 'flow/textflow.wasm'), FLOW.depInfo] }[flag];
  return fresh(wasm, depInfo) || !!fromSets(name);
}
/** A `buildLeaf` module's output and the dep-info Cargo writes for it. */
function leafAt(name) {
  const dir = name === 'markup-editor' ? 'editor' : name;
  return [resolve(MODULES, dir, `${name}.wasm`), resolve(leafTarget(name), 'wasm32-unknown-unknown/release', `exact_js_${name.replaceAll('-', '_')}.d`)];
}

/** Each leaf built here by Cargo, never taken (`tools.mjs keep`), with what its tool set's manifest records: where
 * its dep-info and build scripts are, and what else decides its bytes. */
export async function leafRecipes() {
  const flags = WASM_FLAGS_KEY(), wasmOpt = WASM_OPT()?.trim() ?? null;
  const leaves = [['markdown.wasm', 'exact-web-capabilities', buildMarkdown, 'markdown'], ['motion.wasm', 'exact-web-js-motion', buildMotion, 'motion'], ['markup-editor.wasm', 'exact-markdown-editor', buildEditor, 'markup-editor']];
  const recipes = await Promise.all(leaves.map(async ([name, crate, build, dir]) => {
    const wasm = await build({ own: true });
    if (unoptimized.has(wasm)) throw new Error(`${name} is not optimized (wasm-opt), and a tool set's leaves are`);
    const release = resolve(leafTarget(dir), 'wasm32-unknown-unknown/release');
    return { name, crate, wasm, profile: 'release', toolchain: WEB, flags, wasmOpt, depInfo: leafAt(dir)[1], buildDirs: [resolve(release, 'build'), resolve(leafTarget(dir), 'release/build')] };
  }));
  const wasm = await buildFlow({ own: true }), target = leafTarget('flow');
  if (unoptimized.has(wasm)) throw new Error('textflow.wasm is not optimized (wasm-opt), and a tool set\'s leaves are');
  return [...recipes, { name: 'textflow.wasm', crate: 'exact-textflow', wasm, profile: 'web', toolchain: WEB, flags, wasmOpt, depInfo: FLOW.depInfo,
    buildDirs: [resolve(target, 'wasm32-unknown-unknown/web/build'), resolve(target, 'web/build')] }];
}

// A workspace crate's exports as a size-built wasm module: `<name>.wasm`,
// in its own target directory, so the leaves an app uses build at once.
async function buildLeaf(name, pkg, dir, { out, keepFresh, own = false, patch = '', lib }) {
  const crate = resolve(out, 'crate');
  mkdirSync(resolve(crate, 'src'), { recursive: true });
  const ws = readFileSync(resolve(root, 'Cargo.toml'), 'utf8');
  const toml = `[package]
name = "exact-js-${name}"
version = "0.1.0"
edition = "2021"
publish = false
[lib]
crate-type = ["cdylib"]
[dependencies]
${pkg} = { path = ${tomlString(resolve(root, dir))} }
[profile.release]
opt-level = "z"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
[workspace]
${ws.slice(ws.indexOf('[workspace.dependencies]')).split('\n[workspace.package]')[0]}
${patch}`;
  const source = lib ?? `//! Generated: ${name}.wasm for the JS runtime.\npub use ${pkg.replaceAll('-', '_')}::*;\n`;
  keep(resolve(crate, 'Cargo.toml'), toml);
  keep(resolve(crate, 'src/lib.rs'), source);
  lockFrom(crate);
  const target = leafTarget(name), release = resolve(target, 'wasm32-unknown-unknown/release');
  const product = resolve(release, `exact_js_${name.replaceAll('-', '_')}.wasm`), depInfo = product.replace(/\.wasm$/, '.d'), wasm = resolve(out, `${name}.wasm`);
  // The generated crate names this checkout's paths; what it says otherwise is the group's.
  const at = () => kept({ name: `${name}.wasm`, crate: pkg, product, depInfo, file: wasm, toolchain: WEB, group: ['leaf', name, toml.replaceAll(root, '.'), source, WASM_FLAGS_KEY(), OPT, WASM_OPT()],
    buildDirs: [resolve(release, 'build'), resolve(target, 'release/build')], stamp: resolve(MODULES, 'kept', `${name}.json`) });
  // Built again only when something it was built from changed (`fresh`). A
  // prebuild keeps one built earlier on its receipt, or builds it again.
  if (!own && fresh(wasm, depInfo, [resolve(crate, 'Cargo.toml')])) {
    if (!keepFresh) return wasm;
    const again = at().keepAgain();
    if (again !== null) { held.set(`${name}.wasm`, again); return wasm; }
    rmSync(product, { force: true });
  }
  const leaf = own ? null : taken(`${name}.wasm`, at);
  if (leaf?.path) { replace(wasm, (temp) => cpSync(leaf.path, temp)); held.set(`${name}.wasm`, leaf.kept); return wasm; }
  const started = Date.now();
  checkStd(process.cwd(), `${name}.wasm`);
  const r = await run('cargo', cargoWasmArgs(resolve(crate, 'Cargo.toml')), { env: { ...process.env, CARGO_TARGET_DIR: target } });
  if (r.status !== 0) throw new Error(`${name}.wasm did not build`);
  const optimizedLeaf = await replace(wasm, async (temp) => !unoptimized.has(await optimizeAsync(product, temp, `${name}.wasm`)));
  held.set(`${name}.wasm`, optimizedLeaf && at().keep(started));
  return wasm;
}

/** `text` without its `// dev-only {` … `// dev-only }` regions: what a
 * build that is not the dev loop's copies of a runtime file (modes.js's
 * live table, LLP 1121 stage 4), so no release page carries it. */
/** The runtime files a development build copies with inspect mode's hooks
 * (LLP 1122 T2b; inspect-dev.js), so the files themselves, and every other
 * build's copy, have none: an element's view id (`$exactViewId`, tree.js),
 * and every `each` region with its rows and key function (`$exactEaches`,
 * mount.js), which a development build's emitter names (regions.rs passes
 * the region id) and which leaves with its scope. */
const INSPECT_HOOKS = {
  'tree.js': [/^export function viewId\(e\) \{\n[\s\S]*?^\}\n/m, (fn) => `${fn}globalThis.$exactViewId = viewId;\n`],
  'mount.js': [/^  let rows = new Map\(\),\n    single = false,\n    order = null,\n[^;]*;\n/m, (line) => `${line}  if (arguments[5] !== undefined) { const e = { region: arguments[5], rows: () => order ?? [], key, live: () => a.isConnected }; (globalThis.$exactEaches ??= new Set()).add(e); onEnd(() => globalThis.$exactEaches.delete(e)); }\n`],
};
export const inspectHooked = Object.keys(INSPECT_HOOKS);
/** `text`, runtime file `file`'s source, with its inspect hook. Throws when
 * the file no longer has the lines the hook hangs on. */
export function withInspectHooks(file, text) {
  const [at, hook] = INSPECT_HOOKS[file];
  if (!at.test(text)) throw new Error(`${file}: inspect mode's hook has no line to hang on (${at})`);
  return text.replace(at, hook);
}
/** B5 (lower.js `RUNTIME`): the arms sheet's host stamp, a digest of the runtime files the build copies first (`files`:
 * `{ path, text }`, lower.js's unstamped source among them), so a runtime whose helpers or rule builder changed under a
 * kept document starts its sheet over, where the arm names (the recipe, its literals, its constants) did not change. */
export const withRuntimeStamp = (text, files) => text.replace('"exact-runtime-unstamped"', JSON.stringify(createHash('sha256').update(files.map(f => `${f.path}\0${f.text}`).join('\0')).digest('hex').slice(0, 24)));
export const withoutDev = (text) => text.replace(/^[ \t]*\/\/ dev-only \{.*\n[\s\S]*?^[ \t]*\/\/ dev-only \}.*\n/gm, '');

const COMPILER = resolve(TARGET_DIR, `debug/exact-web-js${EXE}`);
const compilerKept = () => kept({ crate: 'exact-web-js', product: COMPILER, depInfo: depInfoOf(COMPILER), toolchain: pinnedToolchain(), group: ['debug'], buildDirs: [resolve(TARGET_DIR, 'debug/build')], stamp: resolve(MODULES, 'kept', 'exact-web-js.json') });
export function webCompilerFrom(env = process.env, { rehash = false, sayKept } = {}) {
  // The dev loop can lend a fresh copy of its optimized design reader to this build.
  const fast = env.EXACT_WEB_COMPILER;
  if (fast && freshCompiler(fast)) return { path: writtenPath(fast), set: null };
  return compilerFrom('exact-web-js', COMPILER, env, { rehash, kept: () => rustMissing(env) ? null : compilerKept().find(sayKept) });
}

/** Launch the compiler selected by LLP 1174 D5, or build it with Cargo when none answers. */
export function webCompiler(options) {
  const selected = webCompilerFrom(process.env, options);
  if (selected) return launch(selected.path);
  if (rustMissing()) throw new RustMissing('exact-web-js');
  const started = Date.now();
  const cargo = compilerCargo('run', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js' });
  return launch(cargo.cmd, cargo.pre, () => compilerKept().keep(started), cargo.env);
}
/** The selected compiler's tool set supplies the web build's Cargo metadata (LLP 1174 D5). */
export function compilerSet() {
  return webCompilerFrom()?.set ?? null;
}
function resolveHostTool(crate) {
  const p = resolve(TARGET_DIR, `host-dev/${crate}${EXE}`);
  const hit = [p, resolve(root, `target/host-dev/${crate}${EXE}`)].find(freshCompiler);
  if (hit) return launch(hit);
  if (rustMissing()) throw new RustMissing(crate);
  const s = kept({ crate, product: p, depInfo: depInfoOf(p), group: ['host-dev'], buildDirs: [resolve(TARGET_DIR, 'host-dev/build')], stamp: resolve(MODULES, 'kept', `${crate}.json`) });
  const keptBin = s && s.find();
  if (keptBin) return launch(keptBin);
  const started = Date.now(), cargo = launch('cargo');
  const built = spawnSync(cargo.cmd, ['build', '-q', '--profile', 'host-dev', '-p', crate], { cwd: root, stdio: ['ignore', 'inherit', 'pipe'], encoding: 'utf8', env: cargo.env });
  if (built.status !== 0) throw new Error(built.stderr?.trim() || `${crate} did not build`);
  return launch(p, [], () => s.keep(started));
}
/** Bake what the app's Rust module answers now into a sidecar plan (`app.baked.plan`) and, for argument- or
 * route-scoped entries, `app.baked.answers`, launching `exact-js-bake --web-ts` only for mixed `app.ts` + Rust apps
 * with Rust-owned `else` rows (validating them without baking, since mixed pages already load Wasm before mounting),
 * so the first frame has what answers at once and unanswerable Rust `else source()` rows fail the build
 * (expo/exact#3608). Leaves `planFile` unbaked so `out/app.plan` and native/JS renderers never inherit client launch
 * answers. Returns `{ plan, answers }` when a bake succeeded, or `false` when unchanged. An optional bake (no Rust
 * `else` row) falls back to the unbaked plan on timeout; a refusal ends the build and removes `out`, except a dev
 * build's: `dev.mjs` reads its stage. */
export async function bakeRustPlan({ app, planFile, gen, out, builtModule, selected, runtimeAppId, production, devReload, mixed = false, rustSources = null, tsStage = null, version = null, timeoutMs = 60_000 }) {
  const resources = planRows(readFileSync(planFile), 'resources', ['name', 'source']);
  const natives = existsSync(resolve(gen, 'modules.flag')) ? JSON.parse(readFileSync(resolve(gen, 'modules.flag'), 'utf8')).sources ?? [] : [];
  let hasRustElse;
  if (mixed) {
    const owned = new Set(rustSources ?? []);
    hasRustElse = resources.some(({ name, source }) => name.endsWith('#else') && owned.has(source));
    if (!hasRustElse) return false;
  } else {
    if (!resources.some(({ source }) => !runnerOwnedSource(source) && !natives.includes(source))) return false;
    hasRustElse = resources.some(({ name, source }) => name.endsWith('#else') && !runnerOwnedSource(source) && !natives.includes(source));
  }
  const dropOut = () => !devReload && rmSync(out, { recursive: true, force: true });
  let wasm, meta, baker, tsRunner = null, mixedScript = null;
  const dropMixed = () => mixedScript && rmSync(mixedScript, { force: true });
  const fail = (msg, code = 1) => { dropMixed(); dropOut(); process.stderr.write(`${String(msg).trimEnd().split(/\r?\n/).map(l => !l.trim() || /^(?:\s|error\b:?|warning:|note:)/.test(l) ? l : `error: ${l}`).join('\n')}\n`); process.exit(code); };
  try {
    wasm = builtModule(); meta = await moduleInfo(wasm, { production });
    const resolved = runtimeAppId === selected.app.id ? selected : { ...selected, app: { ...selected.app, id: runtimeAppId } };
    if (!namesApp(meta.appId, resolved) && !namesApp(meta.appId, selected)) throw new Error(`its Rust data's app_id is ${JSON.stringify(meta.appId)}, but app.json's "app": { "id" } is ${JSON.stringify(resolved.variant?.base ?? resolved.app.id)}`);
    baker = resolveHostTool('exact-logic-bake');
    if (mixed) {
      tsRunner = resolveHostTool('exact-js-bake');
      // Stage inside `tsStage` (outside `gen/*.js`) so production's `gateAgent` pass never checks it.
      mixedScript = resolve(tsStage, '__exact_mixed_ts.js');
      const { rolldown } = await import('rolldown');
      const { bundleOptions, lowered, asyncContext, replayCaptured, launchSource } = await import(resolve(root, 'js/bake/src/typescript.mjs'));
      const entry = resolve(tsStage, '__exact_entry.ts');
      const bundle = await rolldown({
        ...bundleOptions,
        transform: { ...bundleOptions.transform, ...lowered },
        cwd: tsStage,
        input: entry,
        tsconfig: resolve(tsStage, '__exact_tsconfig.json'),
        logLevel: 'silent',
        plugins: [
          launchSource(tsStage),
          asyncContext(),
          replayCaptured(tsStage).rolldown,
          {
            name: 'exact-mixed-entry',
            transform(code, id) {
              if (resolve(id) !== entry) return null;
              const grants = production ? code : code.replace('export const grants: string = app.grants;',
                "export const grants: string = app.grants.replace(/^([ \\t]*net\\.(?:fetch|websocket)[ \\t]+local-network)[ \\t]*$/gm, '$1 development');");
              return `${grants}\nexport const abi = 1;\n`;
            },
          },
        ],
      });
      try { await bundle.write({ format: 'iife', name: 'exact', file: mixedScript }); } finally { await bundle.close(); }
    }
  } catch (error) { dropMixed(); if (error.rustMissing) { dropOut(); throw error; } fail(`${app}: ${error.message}`); }
  const compat = resolve(gen, 'rust-bake.json'), baked = resolve(gen, 'app.baked.plan'), answers = resolve(gen, 'app.baked.answers');
  writeFileSync(compat, JSON.stringify({
    inputs: { app: runtimeAppId, base: meta.appId === runtimeAppId ? null : meta.appId, rustGrants: meta.grants, grantCeiling: meta.grants, ...(mixed ? { rustSources } : {}) },
    embedded: { version: version?.version ?? '', buildNumber: version?.buildNumber ?? '', trust: production ? 'production' : 'development' },
  }));
  rmSync(baked, { force: true });
  rmSync(answers, { force: true });
  const cliArgs = [planFile, wasm, compat, baked, '--answers', answers, ...(mixed ? ['--ts', mixedScript, '--ts-runner', tsRunner.cmd] : [])];
  let r;
  try {
    r = spawnSync(baker.cmd, [...baker.pre, ...cliArgs], { cwd: root, stdio: ['ignore', 'inherit', 'pipe'], encoding: 'utf8', timeout: timeoutMs, env: { ...baker.env, TZ: 'UTC' } });
  } finally {
    dropMixed();
  }
  if (r.error?.code === 'ETIMEDOUT') {
    rmSync(baked, { force: true });
    rmSync(answers, { force: true });
    if (!hasRustElse) {
      console.error(`warning: the first frame shows none of the Rust module's answers, which the page asks once it loads: Rust module bake exceeded the ${timeoutMs} ms web-bake deadline`);
      return false;
    }
    fail(`${app}: Rust module bake exceeded the ${timeoutMs} ms web-bake deadline`);
  }
  if (r.status !== 0) fail(r.stderr || `${app}: Rust module bake failed`, r.status ?? 1);
  process.stderr.write(r.stderr);
  baker.done();
  tsRunner?.done();
  // Mixed builds validate without writing a baked plan, and optional bakes may fall back unbaked.
  if (!existsSync(baked)) return false;
  return { plan: baked, answers: existsSync(answers) ? answers : null };
}

/** Everything an app's web build shares, compiled where it is not yet and
 * kept for the machine: after it, no app's first web build on this machine
 * compiles them at this checkout's sources. A product already built is kept
 * on the receipt its compile left (`keepAgain`); one without is built again. */
async function prebuild() {
  if (spawnSync('git', ['--no-optional-locks', '-C', root, 'status', '--porcelain'], { encoding: 'utf8' }).stdout) console.warn('web-js: this checkout has uncommitted changes; what they touch is built but not kept');
  const compiler = compilerKept();
  const compiling = (async () => {
    const again = freshCompiler(COMPILER) ? compiler.keepAgain() : null;
    if (again !== null) return held.set('exact-web-js', again);
    rmSync(COMPILER, { force: true });
    // Already kept from these sources (this checkout took it): nothing to do.
    if (compiler.find()) return held.set('exact-web-js', true);
    const started = Date.now(), cargo = compilerCargo('build', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js' });
    if ((await run(cargo.cmd, cargo.pre, { cwd: root, env: cargo.env })).status !== 0) throw new Error('exact-web-js did not build');
    held.set('exact-web-js', compiler.keep(started));
  })();
  await Promise.all([buildMarkdown, buildMotion, buildEditor, buildFlow].map(build => build({ keepFresh: true })));
  await compiling;
  const names = (kept) => [...held].filter(([, k]) => k === kept).map(([name]) => name).join(', ');
  console.log(`web-js: kept for this machine (~/.cache/exact/web-modules): ${names(true) || 'nothing'}`);
  if (names(false)) console.warn(`web-js: built, not kept (uncommitted or changed while compiling): ${names(false)}`);
}

// A game's resident producer and its proof share completed development web
// products locally. The snapshot supplies its own inputs; the live world is never read.
export function warmGameEnvironment(env) {
  // The bake's own environment, which every cargo call's host deployment target is in (scripts/filesystem.mjs).
  return {...withHostDeployment(env), EXACT_UPDATE_TRUST:env.EXACT_UPDATE_TRUST ?? 'development',
    EXACT_GAME_PARANOID:env.EXACT_GAME_PARANOID ?? '0', EXACT_WEB_LINK:env.EXACT_WEB_LINK ?? 'all',
    RUSTUP_TOOLCHAIN:WEB_TOOLCHAIN, EXACT_WEB_SIZE:WEB_SIZE};
}
// Cargo-provided paths and package metadata follow the captured sources. Other
// compiler env-deps must match the caller or a recorded build-script output;
// the script's own watched environment must match the caller in either case.
function warmConfigurationMatches(app, configuration, environment) {
  if (!configuration || configuration.target !== 'wasm32-unknown-unknown'
      || !Array.isArray(configuration.units) || !Array.isArray(configuration.builders)
      || !configuration.units.length || !configuration.rustc || !configuration.flags) return false;
  const env = warmGameEnvironment(environment);
  const hash = value => value == null ? null : createHash('sha256').update(value).digest('hex');
  for (const [key,value] of Object.entries(configuration.flags)) if ((env[key] ?? null) !== value) return false;
  for (const builder of configuration.builders) {
    if (!Array.isArray(builder.environment) || !Array.isArray(builder.env)) return false;
    for (const [key,value] of builder.environment) if (hash(env[key]) !== value) return false;
  }
  for (const unit of configuration.units) {
    if (!Array.isArray(unit.environment)) return false;
    for (const [key,value] of unit.environment) {
      if (key === 'OUT_DIR' && value === `generated:${unit.package}:${unit.role}/`) continue;
      if (key === 'CARGO_MANIFEST_DIR' && /^crate:[^/]+\/$/.test(value ?? '')) continue;
      if (/^CARGO_PKG_(VERSION(?:_MAJOR|_MINOR|_PATCH|_PRE)?|NAME|AUTHORS|DESCRIPTION|HOMEPAGE|REPOSITORY|LICENSE|LICENSE_FILE|RUST_VERSION|README)$/.test(key)) continue;
      const generated = configuration.builders.filter(b => b.package === unit.package && b.role === unit.role)
        .flatMap(b => b.env).filter(([name]) => name === key);
      if (generated.length) { if (generated.some(([,v]) => v !== value)) return false; }
      else if (hash(env[key]) !== value) return false;
    }
  }
  const compiler = spawnSync('rustc', ['-vV'], {cwd:app.workspace ?? root, env, encoding:'utf8'});
  return compiler.status === 0 && compiler.stdout === configuration.rustc;
}

// Cache the owned stage before the directory swap can expose another build's dist.
export function publishWarmGame(app, stage, dist, before, build, env = process.env, publish = replaceBuild) {
  keepWarmGame(app, stage, before, env, build);
  publish(stage, dist);
}
export function warmGameInputs(app, env = process.env) {
  const epoch = sourceDateEpoch(env);
  if (!app.manifest.game || env.EXACT_GAME_PROOF_PROFILE !== 'gpu-dev'
      || (env.EXACT_UPDATE_TRUST ?? 'development') !== 'development') return null;
  env = warmGameEnvironment(env);
  const inputs = proofInputs(root, app.dir, resolve(app.target, 'proof-web-inputs.json'));
  // No key names what a build reads through a game's link to a directory.
  if (inputs.refusal) return null;
  const flags = Object.entries(env).filter(([key]) => /^(RUST|CARGO_PROFILE_|CARGO_ENCODED_|CARGO_TARGET_.*_(RUSTFLAGS|LINKER)$|EXACT_GAME_PARANOID_COMPARE$)/.test(key)).sort();
  const configuration = JSON.stringify([app.id, app.manifest, env.EXACT_GAME_PARANOID ?? '0', env.EXACT_UPDATE_ORIGIN ?? null, env.EXACT_BACKEND_ORIGIN ?? null, env.EXACT_WEB_LINK, env.EXACT_WEB_NAMES ?? null, ...(epoch ? [epoch.toISOString()] : []), flags]);
  return {...inputs, configuration, key:createHash('sha256').update(inputs.all + configuration).digest('hex')};
}
function warmFiles(directory) {
  const files = [];
  const walk = (dir, prefix = '') => {
    for (const entry of readdirSync(dir, {withFileTypes:true}).sort((a,b) => a.name.localeCompare(b.name))) {
      const name = prefix + entry.name, path = resolve(dir, entry.name);
      if (entry.isDirectory()) walk(path, name + '/');
      else if (entry.isFile()) files.push([name, createHash('sha256').update(readFileSync(path)).digest('hex')]);
      else throw new Error('warm web product contains a non-file');
    }
  };
  walk(directory);
  return files;
}
export function keepWarmGame(app, dist, before, env = process.env, build) {
  if (!before || !warmConfigurationMatches(app, build?.binary?.configuration, env)) return false;
  let stage;
  try {
    const after = warmGameInputs(app, env);
    // A bake may create assets, but may not take credit for moving authored sources.
    if (!after || before.authored !== after.authored || before.authoredState !== after.authoredState
        || before.configuration !== after.configuration) return false;
    const cache = resolve(app.target, 'proof-web'); mkdirSync(cache, {recursive:true});
    stage = mkdtempSync(resolve(cache, 'build-'));
    const copied = resolve(stage, 'dist');
    cpSync(dist, copied, {recursive:true});
    const current = warmGameInputs(app, env);
    if (current?.key !== after.key || current.authoredState !== after.authoredState || current.assetState !== after.assetState) return false;
    const receipt = {key:after.key, directory:stage, files:warmFiles(copied), configuration:build.binary.configuration};
    const path = resolve(cache, `${after.key}.json`);
    let previous;
    try { previous = JSON.parse(readFileSync(path, 'utf8')); } catch {}
    replace(path, temp => writeFileSync(temp, JSON.stringify(receipt)));
    stage = null;
    if (typeof previous?.directory === 'string' && previous.directory !== receipt.directory && dirname(previous.directory) === cache)
      rmSync(previous.directory, {recursive:true,force:true});
    // Evict by receipt publication mtime; this never enters simulation state.
    const entries = readdirSync(cache).filter(name => /^[a-f0-9]{64}\.json$/.test(name)).sort((a,b) => statSync(resolve(cache,b)).mtimeMs - statSync(resolve(cache,a)).mtimeMs);
    for (const name of entries.slice(6)) {
      const old = JSON.parse(readFileSync(resolve(cache,name),'utf8'));
      if (dirname(old.directory) === cache) rmSync(old.directory,{recursive:true,force:true});
      rmSync(resolve(cache,name),{force:true});
    }
    return copied;
  } catch (error) { console.warn(`web: warm game product not kept (${error.message})`); return false; }
  finally { if (stage) rmSync(stage, {recursive:true,force:true}); }
}
export function takeWarmGame(app, dist, env = process.env) {
  const inputs = warmGameInputs(app, env);
  if (!inputs) return false;
  let stage;
  try {
    const cache = resolve(app.target, 'proof-web');
    const receipt = JSON.parse(readFileSync(resolve(cache, `${inputs.key}.json`), 'utf8'));
    if (receipt.key !== inputs.key || dirname(receipt.directory) !== cache
        || !warmConfigurationMatches(app, receipt.configuration, env)) return false;
    stage = mkdtempSync(resolve(app.target, 'proof-web-copy-'));
    cpSync(resolve(receipt.directory, 'dist'), stage, {recursive:true});
    if (JSON.stringify(warmFiles(stage)) !== JSON.stringify(receipt.files)) return false;
    // The game proof's source inventory excludes installed packages. Verify what the bundler read and what it bound.
    const markerPath = resolve(stage, '.exact-build.json');
    const marker = existsSync(markerPath) ? JSON.parse(readFileSync(markerPath, 'utf8')) : {};
    if (webPackageBindingChanged(app.dir, marker.packageViews)) return false;
    // Driver staleness paths are local to the captured source tree. Relocate only
    // after the complete portable input identity and copied products agree.
    // The caller refreshes the driver's path-based marker after this copy.
    rmSync(dist, {recursive:true,force:true});
    renameSync(stage, dist); stage = null;
    console.log('BUILD warm web producer: matching input identity');
    return true;
  } catch { return false; }
  finally { if (stage) rmSync(stage, {recursive:true,force:true}); }
}

/** Whether `ext` (`pkg`) binds a web implementation whose entry links its named `implementation` export. */
async function hasWebPackageEntry(appDir, ext, pkg) {
  const code = webPackageEntries(appDir, { [ext]: pkg }, process.env.EXACT_UPDATE_TRUST === 'production').get(ext);
  if (code === 'export const implementation = null;\n') return false;
  const mounted = mountResolver(appDir, resolveTypeScriptMounts(appDir, appManifest(appDir)));
  const [{ rolldown }, { bundleOptions }] = await Promise.all([import('rolldown'), import('../../js/bake/src/typescript.mjs')]);
  const id = '\0exact-web-package-entry', unresolved = [];
  const bundle = await rolldown({ ...bundleOptions, cwd: appDir, input: id, logLevel: 'warn',
    onLog(_l, log) { if (log.code === 'UNRESOLVED_IMPORT') unresolved.push(log.message.replace(/\x1b\[[0-9;]*m/g, '')); },
    plugins: [{ name: 'exact-web-package-entry', resolveId: (s, i) => s === id ? id : mounted(s, i), load: s => s === id ? code : null }] });
  try { await bundle.generate({ format: 'esm' }); } finally { await bundle.close(); }
  if (unresolved.length) throw new Error(unresolved.join('\n'));
  return true;
}

const approvedWebPlans = new Set();
const sha256Hex = (b) => createHash('sha256').update(b).digest('hex');
const cardOk = (b, c) => b && b.length === c.bytes && sha256Hex(b) === c.sha256;
const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);
const bakeFail = (m) => { throw new Error(`${m}: build again`); };
const decodeBase64 = (raw) => (raw === null ? null : Buffer.from(raw, 'base64'));
const BAKE_URL = new URL('https://exact.invalid/');
const HTML_NS = 'http://www.w3.org/1999/xhtml';
// WHATWG HTML §13.2.5.80 Windows-1252 C1 numeric character reference remapping.
const HTML_C1 = {
  0x80: 0x20ac, 0x82: 0x201a, 0x83: 0x0192, 0x84: 0x201e, 0x85: 0x2026, 0x86: 0x2020,
  0x87: 0x2021, 0x88: 0x02c6, 0x89: 0x2030, 0x8a: 0x0160, 0x8b: 0x2039, 0x8c: 0x0152,
  0x8e: 0x017d, 0x91: 0x2018, 0x92: 0x2019, 0x93: 0x201c, 0x94: 0x201d, 0x95: 0x2022,
  0x96: 0x2013, 0x97: 0x2014, 0x98: 0x02dc, 0x99: 0x2122, 0x9a: 0x0161, 0x9b: 0x203a,
  0x9c: 0x0153, 0x9e: 0x017e, 0x9f: 0x0178,
};
// WHATWG HTML §13.2.5.73 legacy named character references admitted without a semicolon in attributes.
const HTML_LEGACY_ENTITIES = new Set((
  'AElig AMP Aacute Acirc Agrave Aring Atilde Auml COPY Ccedil ETH Eacute Ecirc Egrave Euml GT ' +
  'Iacute Icirc Igrave Iuml LT Ntilde Oacute Ocirc Ograve Oslash Otilde Ouml QUOT REG THORN ' +
  'Uacute Ucirc Ugrave Uuml Yacute aacute acirc acute aelig agrave amp aring atilde auml brvbar ' +
  'ccedil cedil cent copy curren deg divide eacute ecirc egrave eth euml frac12 frac14 frac34 ' +
  'gt iacute icirc iexcl igrave iquest iuml laquo lt macr micro middot nbsp not ntilde oacute ' +
  'ocirc ograve ordf ordm oslash otilde ouml para plusmn pound quot raquo reg sect shy sup1 ' +
  'sup2 sup3 szlig thorn times uacute ucirc ugrave uml uuml yacute yen yuml'
).split(' '));
const HAS_URL_SCHEME = /^[A-Za-z][A-Za-z0-9+.-]*:/;
function decodeNamedEntity(name) {
  if (name.length > 32) return `&${name};`;
  let out = '';
  Bun.markdown.render(`x&${name};x`, { paragraph: (c) => c, text: (t) => ((out += t), t) });
  return out.slice(1, -1);
}
export const decodeHtmlAttr = (s) => s.replace(/&(?:#[xX]([0-9a-fA-F]+);?|#([0-9]+);?|([A-Za-z][A-Za-z0-9]*);|([A-Za-z][A-Za-z0-9]*)(?![=0-9A-Za-z]))/g, (m, hex, dec, named, legacy) => {
  if (named) return decodeNamedEntity(named);
  if (legacy) return HTML_LEGACY_ENTITIES.has(legacy) ? decodeNamedEntity(legacy) : m;
  const n = parseInt(hex ?? dec, hex ? 16 : 10);
  if (Object.hasOwn(HTML_C1, n)) return String.fromCodePoint(HTML_C1[n]);
  return Number.isSafeInteger(n) && n > 0 && n <= 0x10ffff && (n < 0xd800 || n > 0xdfff) ? String.fromCodePoint(n) : '\uFFFD';
});
const escapeHtmlAttr = (s) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function localBakePath(href, base, origin) {
  if (href == null || !URL.canParse(href, base)) return null;
  const url = new URL(href, base);
  if (url.origin !== origin) return null;
  try {
    const decoded = decodeURIComponent(url.pathname);
    if (decoded.includes('\\') || decoded.includes('\0')) return null;
    return posix.resolve('/', decoded);
  } catch { return null; }
}
function rebasedHref(rawHref, base, baseHref, rootUrl, hasOrigin) {
  const trimmed = rawHref.trim();
  if (!URL.canParse(trimmed, base)) return rawHref;
  const resolved = new URL(trimmed, base);
  // A path-absolute reference starting `//` would name a host; the URL serializer writes such a path as `/.//`.
  if (resolved.origin === rootUrl.origin) return (resolved.pathname.startsWith('//') ? '/.' : '') + resolved.pathname + resolved.search + resolved.hash;
  if (!hasOrigin && !HAS_URL_SCHEME.test(trimmed) && !HAS_URL_SCHEME.test(baseHref)) {
    return '//' + resolved.href.slice(resolved.protocol.length + 2);
  }
  return resolved.href;
}
/** The head tags of the bake's page that this build's page carries, rebased against that page's `<base href>`, and
 *  whether the page links the envelope, which staging then requires. */
export function bakeHeadLinks(html, origin) {
  const hasOrigin = URL.canParse('/', origin ?? '');
  const rootUrl = hasOrigin ? new URL('/', origin) : BAKE_URL;
  let baseUrl = null, baseHref = '', inert = 0;
  const tags = [];
  // A template's contents are a fragment apart from the document (HTML §4.12.3): nothing in it is the head's. An
  // element of the same name in SVG or MathML is not HTML's, and is none of these.
  new HTMLRewriter().on('template', {
    element(el) {
      if (el.namespaceURI !== HTML_NS) return;
      inert++;
      el.onEndTag(() => { inert--; });
    },
  }).on('base[href], link[rel], meta[name]', {
    element(el) {
      if (inert || el.namespaceURI !== HTML_NS) return;
      if (el.tagName === 'base') {
        if (!baseUrl) {
          baseHref = decodeHtmlAttr(el.getAttribute('href') ?? '').trim();
          const parsed = URL.canParse(baseHref, rootUrl) ? new URL(baseHref, rootUrl) : null;
          // HTML's frozen base URL: one that fails to parse, or is `data:` or `javascript:`, leaves the document's.
          baseUrl = parsed && parsed.protocol !== 'data:' && parsed.protocol !== 'javascript:' ? parsed : rootUrl;
        }
        return;
      }
      const attrs = [], seen = new Set();
      for (const [k, v] of el.attributes) {
        if (seen.has(k)) continue;
        seen.add(k);
        attrs.push([k, decodeHtmlAttr(v)]);
      }
      tags.push([el.tagName, attrs]);
    },
  }).transform(html);
  const base = baseUrl ?? rootUrl, rebase = base.href !== rootUrl.href, links = [];
  let hasEnvelope = false;
  for (const [tag, attrs] of tags) {
    const raw = (k) => attrs.find(([n]) => n === k)?.[1];
    const a = (k) => (raw(k) ?? '').trim();
    const link = tag === 'link';
    const rels = link ? a('rel').toLowerCase().split(/[\t\n\f\r ]+/).filter(Boolean) : [];
    const type = a('type').toLowerCase().split(';')[0].trim();
    if (link) {
      const href = raw('href');
      if (href !== undefined && !URL.canParse(href.trim(), base)) continue;
      if (rels.includes('alternate')) {
        const path = localBakePath(href === undefined ? null : href.trim(), base, rootUrl.origin);
        // The site answers that type only with exact.json, at whichever of its paths it negotiates the envelope.
        if (path === '/exact.json' || (type === 'application/vnd.exact.envelope+json' && path !== null)) hasEnvelope = true;
      }
    }
    // Carried: the tags the bake's page writes itself and this build does not, the envelope and manifest links and the
    // theme colours. `host.web.head` may write none of them, and this build writes its entries itself.
    if (link ? !rels.includes('manifest') && !type.startsWith('application/vnd.exact.') : a('name').toLowerCase() !== 'theme-color') continue;
    const emitted = link && rebase
      ? attrs.map(([k, v]) => [k, k === 'href' ? rebasedHref(v, base, baseHref, rootUrl, hasOrigin) : v])
      : attrs;
    links.push(`<${tag}${emitted.map(([k, v]) => ` ${k}="${escapeHtmlAttr(v)}"`).join('')}>`);
  }
  return { links, hasEnvelope };
}
function readRegularFile(path) {
  const fd = openSync(path, fsConstants.O_RDONLY | (fsConstants.O_NONBLOCK ?? 0) | (fsConstants.O_CLOEXEC ?? 0));
  try {
    if (!fstatSync(fd).isFile()) throw new Error(`${path}: expected a regular file`);
    return readFileSync(fd);
  } finally { closeSync(fd); }
}
export function stageBakePlans(planPath, gen, { production = false, origin = null } = {}) {
  const planBytes = readRegularFile(planPath);
  writeFileSync(resolve(gen, 'app.plan'), planBytes);
  const bake = physicalPath(dirname(planPath)), genReal = physicalPath(gen);
  if (!bake) bakeFail(`${dirname(planPath)}: cannot resolve bake directory`);
  if (!genReal) bakeFail(`${gen}: cannot resolve staging directory`);
  const stage = resolve(genReal, 'entry-plans');
  mkdirSync(stage, { recursive: true });
  for (const sub of ['plans', 'activities']) {
    if (!copyStaticTreeIfPresent(resolve(bake, sub), resolve(stage, sub))) continue;
    // The copy keeps files alone, and the bake writes this tree flat: a directory in it would vanish unrefused.
    const nested = readdirSync(resolve(bake, sub), { withFileTypes: true }).find((e) => !e.isFile());
    if (nested) bakeFail(`${resolve(bake, sub, nested.name)}: expected a regular file`);
  }
  if (!production) return null;
  const get = (p) => decodeBase64(filesystem({ op: 'get', root: bake, path: p }));
  let envBuf = get('exact.json'), idxBuf = null;
  const html = get('index.html');
  if (!html) bakeFail('bake index.html was absent during staging');
  const { links, hasEnvelope } = bakeHeadLinks(html.toString('utf8'), origin);
  if (!envBuf) {
    if (hasEnvelope) bakeFail('index.html links to exact.json, which was absent during staging');
    copyStaticTreeIfPresent(resolve(bake, 'rust'), resolve(stage, 'rust'));
    return { links };
  }
  const env = JSON.parse(envBuf.toString('utf8')), staged = new Map(listAssets(stage).map((c) => [c.name, c]));
  if (!cardOk(planBytes, env?.plan ?? {})) bakeFail('exact.json does not match staged app.plan');
  if (env.assets) {
    idxBuf = get('assets.json');
    const cards = readAssetIndex(env.assets, idxBuf, { bounded: false }).filter((c) => /^(?:plans|activities)\//.test(c.name));
    if (cards.length !== staged.size) bakeFail('assets.json entry plans do not match staged plans/activities');
    for (const c of cards) {
      const s = staged.get(c.name);
      if (!s || s.bytes !== c.bytes || s.sha256 !== c.sha256) bakeFail(`staged ${c.name} does not match assets.json`);
    }
  } else if (staged.size) bakeFail('exact.json omits assets.json for staged entry plans');
  const stageCard = (card, dir, base, label) => {
    fileCard(card, label);
    const name = card.url.replace(/^\.\//, ''), body = get(name), dest = resolve(base, name);
    if (dest === dir || !within(dir, dest) || !cardOk(body, card)) bakeFail(`staged ${label} ${name} does not match exact.json`);
    mkdirSync(dirname(dest), { recursive: true });
    writeFileSync(dest, body);
    return name;
  };
  if (env.module != null) {
    if (!isObj(env.module)) bakeFail('exact.json has invalid module cards');
    const modDir = resolve(stage, 'module');
    for (const card of Object.values(env.module)) card.url = `./module/${stageCard(card, modDir, modDir, 'module')}`;
    envBuf = Buffer.from(JSON.stringify(env) + '\n', 'utf8');
  }
  if (env.rust != null) {
    if (!isObj(env.rust)) bakeFail('exact.json has invalid rust cards');
    const rustDir = resolve(stage, 'rust');
    for (const [kind, v] of Object.entries(env.rust)) {
      if (!isObj(v)) bakeFail(`exact.json has invalid rust.${kind} card`);
      for (const slot of ['receipt', 'module']) stageCard(v[slot], rustDir, stage, 'rust');
    }
  }
  writeFileSync(resolve(stage, 'exact.json'), envBuf);
  if (idxBuf) writeFileSync(resolve(stage, 'assets.json'), idxBuf);
  return { links };
}
export function checkWebPlanBuffers(entries, compiler = webCompiler({ sayKept() {} })) {
  // Keyed by path too: an entry plan decodes only under its own kind's name.
  const todo = entries.filter(([, b]) => b).map(([n, b]) => [n, b, `${n}\0${sha256Hex(b)}`]).filter(([, , k]) => !approvedWebPlans.has(k));
  if (!todo.length) return;
  const stage = mkdtempSync(resolve(tmpdir(), 'exact-web-plan-'));
  try {
    for (const [n, b] of todo) {
      const p = resolve(stage, n);
      if (!within(stage, p)) throw new Error(`invalid plan path: ${n}`);
      mkdirSync(dirname(p), { recursive: true });
      writeFileSync(p, b);
    }
    const r = spawnSync(compiler.cmd, [...compiler.pre, 'check-web-plan', stage], { cwd: root, env: compiler.env, stdio: ['ignore', 'ignore', 'pipe'], encoding: 'utf8', maxBuffer: 16 << 20 });
    if (r.status !== 0) throw new Error((r.error ? `${compiler.cmd}: ${r.error.message}` : r.stderr ?? '').trim() || `check-web-plan exited ${r.status ?? r.signal}`);
    compiler.done();
    for (const [, , k] of todo) {
      if (approvedWebPlans.size >= 64) approvedWebPlans.delete(approvedWebPlans.values().next().value);
      approvedWebPlans.add(k);
    }
  } finally { rmSync(stage, { recursive: true, force: true }); }
}

if (import.meta.main) {
  const [flag, app, ext, pkg] = process.argv.slice(2);
  if (flag === '--prebuild') await prebuild();
  else if (flag === '--web-probe') {
    try {
      const out = ext ? await hasWebPackageEntry(app, ext, pkg) : await webGrants(app);
      console.log(JSON.stringify(out));
    } catch (e) { console.error(e?.message ?? String(e)); process.exit(1); }
  } else {
    const o = process.argv.indexOf('--out');
    console.log(buildModule(flag, o < 0 ? undefined : process.argv[o + 1]));
  }
}
