#!/usr/bin/env bun
// A native drive's build, before the drive (LLP 1116.002 D4). The driver
// refuses a build its own record shows is missing or stale, and never builds
// (LLP 1012.001.000 D1: a cold build in `agent macos tree` would be minutes
// unexplained). An app's `exact.mjs` runs this first for `test` and `agent` on
// ios and macos, as it runs web-build before a web drive: a fresh build costs
// the check and says nothing; a missing or stale one is built by the command
// `bun exact.mjs ios|mac` runs, said in one stderr line. The build's output
// goes to the app's `.exact/<host>-build.log`, and to stderr, summarised, only
// when it fails. stdout stays the drive's (`--json`).
//
// A build stale only in what its plan is made of — the Contract and what
// app.ts imports, which nothing native reads — is not rebuilt (LLP 1116.003):
// the bake alone runs (`exact-js-bake`, the web dev loop's producer, about a
// second; for a Rust data crate, the build's own registered baker, while the
// Contract still generates the Rust the crate compiled), its plan, module and
// source map are kept beside the build, and the
// driver launches the build with them as its launch generation (EXACT_PLAN),
// the first boot a build that baked them would make. A run keeps its selected
// plan while the checked receipt matches and the plan and module are present.
//
//   bun scripts/agent-build.mjs <ios|macos|windows> --app <name>

import { spawn, spawnSync } from 'node:child_process';
import { homedir } from 'node:os';
import { createHash } from 'node:crypto';
import { closeSync, copyFileSync, cpSync, createWriteStream, existsSync, linkSync, mkdirSync, openSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, isAbsolute, relative, resolve, sep } from 'node:path';
import { slashRelative, within } from './paths.mjs';
import { fileURLToPath } from 'node:url';
import { appleArtifacts, appleRunBinary } from '../host/apple/build.mjs';
import { selectedAppleBuild } from '../host/apple/link.mjs';
import { compilerError, compilerWarnings, warningLines, depInfoInputs, newerThan, notBuildInput, otherHosts, packagedBuildChanges, receiptChanges, refuseBackendOrigin, refuseStale, staleError } from './agent-launch.mjs';
import { CONFIG_JSON, DECLARATIONS, moduleGraph } from './module-graph.mjs';
import { bakeOutput, bakeTarget, cargoEnvironment, claimLive, developmentBuildEnv, executableName, resolveApp, shaderWatchRoots } from './app.mjs';
import { buildScriptOutput, generatedBinding } from './cargo-dep-info.mjs';
import { bakeTool, linkedBakeDir } from './linked-plan.mjs';
import { buildHasTypescript, childValue, launchNames, settingChanges } from '../js/bake/src/__exact_env.mjs';
import { appleImplementations } from '../js/bake/src/typescript.mjs';
import { forwardedEnv, simulatorLaunch } from '../host/apple/devices.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const label = host => host === 'ios' ? 'iOS' : host === 'windows' ? 'Windows' : 'macOS';
/** A path as receiptChanges names it, from the app's directory when it is in it. */
const near = (app, path) => { const at = resolve(ROOT, path); return app?.dir && at.startsWith(`${app.dir}${sep}`) ? relative(app.dir, at) : path; };
const named = (app, paths) => paths.slice(0, 3).map(path => near(app, path)).join(', ') + (paths.length > 3 ? ` and ${paths.length - 3} more` : '');
/** A file as a line names it: from the current directory when it is below it. */
const shown = file => relative(process.cwd(), file).startsWith('..') ? file : relative(process.cwd(), file);

/** What a drive of `app` on `host` (`ios`, else macOS) launches, by its own
 * record: `missing`, or the inputs `changed` since its receipt ([] when fresh,
 * or when a macOS binary has no receipt), and the receipt's `backendOrigin`.
 * `sample` is the sample host's.
 * `checked` keeps the receipt and plan selected by `buildFirst` for this run. Source edits
 * during the run belong to the next run (LLP 1012.001.000 D1: once a drive).
 * `hashed` skips only binary input hashes already compared by a caller.
 * `launch` is the app's launch environment (`pendingBuildInputs`). */
export function nativeBuild(host, app, { sample = false, checked = null, hashed = null, launch, env = process.env, built: explicitBuilt } = {}) {
  const ios = host === 'ios';
  const iosPaths = ios ? appleArtifacts(app, { destination: 'ios-simulator', host: sample, env }) : null;
  const built = explicitBuilt ? resolve(explicitBuilt) : ios ? iosPaths.bundle : appleRunBinary(app, sample, env);
  if (!existsSync(built)) return { built, missing: true, changed: [] };
  const receipts = explicitBuilt
    ? (ios
      ? [resolve(dirname(built), 'receipt.json'), resolve(built, 'receipt.json')]
      : [
          ...(built === appleRunBinary(app, sample, env) ? [resolve(appleArtifacts(app, { host: sample, env }).products, 'receipt.json')] : []),
          /\.app\/Contents\/MacOS\/[^/]+$/.test(built) ? resolve(built, '../../Resources/receipt.json') : resolve(dirname(built), 'receipt.json'),
        ])
    : receiptPaths(iosPaths ?? appleArtifacts(app, { host: sample, env }), ios);
  const receipt = receipts.find(existsSync);
  const executable = ios ? resolve(built, iosPaths.executable) : built;
  const receiptBuild = existsSync(resolve(app.dir, 'app.ts')) ? selectedAppleBuild(executable, receipts, app.id) : null;
  const backendOrigin = receiptBuild?.backendOrigin ?? null;
  const typescript = buildHasTypescript(receiptBuild);
  let prior = null;
  try { prior = checked ? JSON.parse(checked) : null; } catch { /* a malformed check requires a full check */ }
  const digest = receipt && (prior || hashed) ? digestOf(receipt) : null;
  const same = typeof prior?.receipt === 'string' && prior.receipt === digest
    && (!prior.host || prior.host === host)
    && (!prior.built || prior.built === built)
    && (prior.backendEnv === undefined || prior.backendEnv === (env.EXACT_BACKEND_ORIGIN ?? null))
    && (prior.plan === null || (typeof prior.plan === 'string' && overrideFilesPresent(prior.plan, prior.planFiles)));
  const bundled = !ios && !sample && receipt
    ? (explicitBuilt && /\.app\/Contents\/MacOS\/[^/]+$/.test(built)
      ? resolve(built, '../../Resources/receipt.json')
      : resolve(appleArtifacts(app, { env }).bundle, 'Contents/Resources/receipt.json'))
    : null;
  let bundleStale = false;
  if (bundled) {
    try {
      const selected = JSON.parse(readFileSync(receipt, 'utf8')), actual = JSON.parse(readFileSync(bundled, 'utf8'));
      const identity = r => [r.built, r.started, r.target, r.composition, r.compatibilityId, r.build?.trust, r.build?.backendOrigin, r.build?.binary?.sha256];
      // The shared .app path can have been replaced by a release in another build namespace.
      if (actual.build?.trust !== 'development' || JSON.stringify(identity(selected)) !== JSON.stringify(identity(actual))) bundleStale = true;
    } catch { bundleStale = true; }
  }
  const changed = same || (bundleStale && receipt === bundled) ? [] : receiptChanges(receipt, app, { hashed: !!hashed && hashed === digest, launch });
  if (bundleStale) changed.push(bundled);
  const checkedOrigin = same && prior.backendOrigin !== undefined ? prior.backendOrigin : backendOrigin;
  const checkedTs = same && prior.typescript !== undefined ? prior.typescript : typescript;
  return { built, receipt, changed, backendOrigin: checkedOrigin, ...(checkedTs !== undefined ? { typescript: checkedTs } : {}), ...(same ? { checked: true, plan: prior.plan } : {}) };
}

/** Whether the macOS build a drive of `app` launches signs the App Sandbox (`mac --sandbox`, LLP 1030.005 D4), as
 * its receipt's entitlements say. */
export function macSandboxed(app, env = process.env) {
  try { return /<key>com\.apple\.security\.app-sandbox<\/key>\s*<true\/>/.test(JSON.parse(readFileSync(receiptPath('macos', app, { env }), 'utf8')).entitlements ?? ''); } catch { return false; }
}

/** The App Group the macOS build a drive of `app` launches keeps its files in, or null: its `ExactAppGroup`, which a
 * widget build signed with a team carries (LLP 1126.001 WP16) and the host reads (`WidgetContainer`). `EXACT_MAC_BIN`
 * names the binary a drive launches instead, in its own bundle or in none. */
export function macAppGroup(app, env = process.env) {
  try {
    const bundle = env.EXACT_MAC_BIN ? resolve(env.EXACT_MAC_BIN, '../../..') : appleArtifacts(app, { env }).bundle;
    const read = spawnSync('plutil', ['-extract', 'ExactAppGroup', 'raw', '-o', '-', resolve(bundle, 'Contents/Info.plist')], { encoding: 'utf8' });
    return read.status === 0 && read.stdout.trim() || null;
  } catch { return null; }
}

/** The receipt of the build a drive of `app` on `host` (`ios`, else macOS) launches, or undefined without one. */
export function receiptPath(host, app, { sample = false, env = process.env } = {}) {
  const ios = host === 'ios';
  const paths = appleArtifacts(app, { destination: ios ? 'ios-simulator' : 'macos', host: sample, env });
  return receiptPaths(paths, ios).find(existsSync);
}

const receiptPaths = (paths, ios) => [resolve(paths.products, 'receipt.json'), resolve(paths.bundle, ios ? 'receipt.json' : 'Contents/Resources/receipt.json')];

/** Why a drive must build first, or null when it need not: no build yet, or
 * one older than its sources (up to three named, from the app's directory). */
export function buildReason(state, app) {
  if (state.missing) return 'there is no build yet';
  if (!state.changed.length) return null;
  return `the build is older than its sources (${named(app, state.changed)} changed)`;
}

/** The command that builds `app` for a drive (`ios` or `mac`): an `exact new`
 * app's own `exact.mjs` verb, else exact2's build. An `exact.mjs` written
 * before test and agent built first is told how to get that. */
export function rebuildCommand(app, verb) {
  const command = ownVerb(app, verb);
  if (!command) return `bun host/apple/build.mjs${verb === 'ios' ? ' --ios' : ''} ${app.crate('apple')}`;
  const runner = readFileSync(resolve(app.dir, 'exact.mjs'), 'utf8');
  // A launcher (LLP 1116.006 D7) runs this checkout's app-cli.mjs, which builds first.
  return runner.includes('agent-build.mjs') || runner.includes('scripts/app-cli.mjs') ? command
    : `${command} (after bun exact.mjs update, test and agent build it themselves)`;
}

/** `verb` run by an `exact new` app's own `exact.mjs`, in its directory; null for an app in this checkout. */
export function ownVerb(app, verb) {
  const own = app.dir && !within(ROOT, resolve(app.dir)) && existsSync(resolve(app.dir, 'exact.mjs'));
  const quoted = (path) => `'${String(path).replaceAll("'", "'\\''")}'`;
  // A target the environment names resolves against the directory the drive ran in, not the app's: pinned whole
  const target = process.env.CARGO_TARGET_DIR && app.target ? `CARGO_TARGET_DIR=${quoted(app.target)} ` : '';
  return own ? `(cd ${quoted(app.dir)} && ${target}bun exact.mjs ${verb})` : null;
}

/** The command that builds `app`'s Linux host for a drive: an `exact new` app's own verb, else exact2's build, which
 * also binds the executable's backend and settings record that a bare `cargo build` does not write. */
export const linuxRebuild = (app) => ownVerb(app, 'linux') ?? `bun scripts/build-linux.mjs ${app.name}`;

/** The driver's refusal (LLP 1012.001.000 D1) on what `nativeBuild` found. */
export function refuseBuild(host, state, app, { sample = false } = {}) {
  const ios = host === 'ios';
  const command = sample ? `bun host/apple/build.mjs${ios ? ' --ios' : ''} ${app.crate('apple')} --host` : rebuildCommand(app, ios ? 'ios' : 'mac');
  if (state.missing) throw new Error(`run ${command} first`);
  refuseBackendOrigin(state, app, command);
  if (state.checked && state.plan && !state.changed.length) {
    throw staleError(`${host} build is stale: the checked sources require the baked plan override; run ${command} before supplying another plan`);
  }
  refuseStale(ios ? 'ios' : sample ? 'sample host' : 'macos', state.receipt, state.changed, command);
}

/** host/apple/build.mjs's arguments for the build `bun exact.mjs ios|mac` runs before a drive. An iOS build installs
 * nothing: the drive installs it, copying aside a Release build it replaces (devices.mjs `keepInstalledRelease`). */
export const buildArgs = (host, app) => [...(host === 'ios' ? ['--ios'] : []), app.crate('apple'), ...(host === 'ios' ? ['--no-install'] : [])];

const errorLine = line => /^error\b|\berror(\[E\d+\])?:/.test(line);
/** What a failed build said, short: from its first error, at most 30 lines (else its last 20, or from the compiler's
 * first error when those leave it out), and its last line. */
function failureLines(output) {
  const lines = output.split('\n').filter(line => line.trim());
  const first = lines.findIndex(errorLine), compiler = lines.findIndex(compilerError);
  const shown = first >= 0 ? lines.slice(first, first + 30) : compiler >= 0 && compiler < lines.length - 20 ? lines.slice(compiler, compiler + 30) : lines.slice(-20);
  if (lines.length && !shown.includes(lines.at(-1))) shown.push('…', lines.at(-1));
  return shown;
}

/** `failureLines`, then that the build failed and where its log is. */
export function failureSummary(output, { host, code, log, beforeDrive = true }) {
  return [...failureLines(output), `the ${label(host)} build failed (exit ${code})${beforeDrive ? ', so nothing was driven' : ''}; its whole log: ${log}`].join('\n');
}

/** A failed child's diagnostic for a metrics row. */
export function childFailure(r) {
  const lines = text => (text ?? '').split('\n').map(l => l.trim()).filter(l => l && !/^at |^Bun v\d/.test(l));
  const stderr = lines(r.stderr), stdout = lines(r.stdout), errors = [...stderr, ...stdout].filter(errorLine);
  return (r.error ? lines(r.error.message) : errors.length ? errors : stdout.length ? stdout : stderr)
    .slice(-3).join(' / ').slice(0, 400);
}

/** The line a long build's progress note quotes: Cargo's and SwiftPM's steps, and the Apple build's own. */
const PROGRESS = /^\s*(Compiling|Building|Linking|Finished|Checking)\b|^\[\d+\/\d+\]|^host\/apple: /;
/** Who holds the lock Cargo says it waits on (`Blocking waiting for file lock on …`): the package cache's holder by the
 * file Cargo locks, else the cargo processes running, since Cargo does not say which build directory it means. */
export function lockHolder(line, run = spawnSync) {
  const lines = (cmd, args) => (run(cmd, args, { encoding: 'utf8' }).stdout ?? '').trim().split('\n').filter(Boolean);
  const cache = resolve(process.env.CARGO_HOME ?? resolve(homedir(), '.cargo'), '.package-cache');
  const pids = /package cache/.test(line) ? lines('lsof', ['-t', cache]) : [];
  // The pid and its executable's name, never its arguments: a command line can carry a secret (LLP 1156.000 D6).
  const held = pids.length ? pids.flatMap(pid => lines('ps', ['-o', 'pid=,comm=', '-p', pid])) : lines('pgrep', ['-lx', 'cargo']);
  return held.length ? `${pids.length ? 'held by' : 'cargo running'}: ${held.slice(0, 3).map(l => l.trim().replace(/^(\d+)\s+(?:\S*\/)?(\S+)$/, '$1 $2')).join('; ')}` : 'its holder is not found';
}
/** `command` with `args`, its output into `log` (`append`ed to it); its exit code and output. With `say`, every
 * `every` ms it says how long it has run and the log's last step, and names the holder of a lock Cargo waits on (`holder`). */
export function logged(command, args, log, { cwd, env, append = false, say = null, every = 30_000, holder = lockHolder } = {}) {
  mkdirSync(resolve(log, '..'), { recursive: true });
  const file = createWriteStream(log, { flags: append ? 'a' : 'w' }), chunks = [], started = Date.now();
  const child = spawn(command, args, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
  const pass = signal => child.kill(signal), signals = ['SIGINT', 'SIGTERM', 'SIGHUP'];
  for (const signal of signals) process.on(signal, pass);
  let step = '', blocked = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', chunk => {
    file.write(chunk); chunks.push(chunk);
    for (const line of chunk.toString('utf8').split('\n')) { if (/Blocking waiting for file lock/.test(line)) blocked = line.trim(); else if (PROGRESS.test(line)) { step = line.trim(); blocked = ''; } }
  });
  const ticker = say && setInterval(() => say(`  still building (${Math.round((Date.now() - started) / 1000)} s)${blocked ? `: ${blocked}, ${holder(blocked)}` : step ? `: ${step.slice(0, 160)}` : ''}`), every);
  ticker?.unref?.();
  return new Promise(done => {
    child.on('error', error => chunks.push(Buffer.from(String(error.message))));
    child.on('close', (code, signal) => {
      if (ticker) clearInterval(ticker);
      for (const s of signals) process.off(s, pass);
      file.end(() => done({ code: code ?? (signal ? 128 : 1), output: Buffer.concat(chunks).toString('utf8') }));
    });
  });
}
/** Tell the bake which shell values belong to the launch (LLP 1153.002 D1). Build tools
 * still read the full environment. */
export function driveBuildEnv(app, env = process.env, launch = env, { windows = false } = {}) {
  const fold = windows ? name => name.toUpperCase() : name => name;
  const loaded = new Set((childValue(env, 'EXACT_BUN_LOADED', windows) ?? '').split(',').filter(Boolean).map(fold));
  const available = new Set(Object.keys(env).map(fold));
  const omit = [...launchNames(app.manifest?.env)].filter(name =>
    available.has(fold(name)) && !loaded.has(fold(name)) && Boolean(childValue(launch, name, windows)));
  const build = windows
    ? Object.fromEntries(Object.entries(env).filter(([name]) => fold(name) !== 'EXACT_LAUNCH_OMIT'))
    : (({ EXACT_LAUNCH_OMIT: _, ...rest }) => rest)(env);
  if (omit.length) build.EXACT_LAUNCH_OMIT = omit.sort().join(',');
  return build;
}
/** The environment a drive on `host` starts the app with: a simulator's (`simulatorLaunch`), else `env`. */
const driveLaunch = (host, env = process.env) => host === 'ios' ? simulatorLaunch({}, env) : env;
/** Plain environment variables the launch receives directly from the shell (on iOS `simctl` forwards `SIMCTL_CHILD_*`
 * separately, never plain `<NAME>`). */
const driveBuildLaunch = host => host === 'ios' ? forwardedEnv() : process.env;

/** host/apple/build.mjs with `args`, its output into `log`; its exit code and output. */
// The bake's warnings whole (`bakeWarnings`): the drive says them in one line itself and lists each in its file.
const appleBuild = (args, log, say, app) => {
  const host = args.includes('--ios') ? 'ios' : 'macos';
  const launch = process.env.EXACT_UPDATE_TRUST === 'production' ? {} : driveBuildLaunch(host);
  const env = driveBuildEnv(app, process.env, launch);
  return logged(process.execPath, [resolve(ROOT, 'host/apple/build.mjs'), ...args], log,
    { say, env: { ...env, EXACT_WARNINGS_WHOLE: '1', ...(app.outside ? { EXACT_APP_DIR: app.dir } : {}) } });
};

// ---------------------------------------------------------------- a plan-only edit (LLP 1116.003)

// What a plan is made of and nothing native reads: the Contract, and the
// TypeScript and JSON app.ts imports (module-graph.mjs `moduleGraph`; every
// TypeScript file when that cannot be read), outside the trees a native build
// takes files from and the app's Rust crates (which can include any file
// beside them). A file app.ts does not import is no input at all.
const NATIVE_TREE = /^(assets|deck|gpu|art|modules|fonts|strings|web|apple|ios|macos|linux)(\/|$)/;
const digestOf = path => { try { return createHash('sha256').update(readFileSync(path)).digest('hex'); } catch { return null; } };
const graphOf = app => moduleGraph(app.dir, app.manifest);

/** Whether a changed input (as receiptChanges names it) is only the plan's. */
export function planSource(path, app, graph = graphOf(app)) {
  const at = resolve(ROOT, path), rel = slashRelative(app.dir, at);
  if (!rel || rel.startsWith('..') || isAbsolute(rel) || NATIVE_TREE.test(rel) || rel === DECLARATIONS) return false;
  for (let dir = dirname(at); dir !== app.dir && within(app.dir, dir); dir = dirname(dir)) if (existsSync(resolve(dir, 'Cargo.toml'))) return false;
  if (/\.contract$/.test(rel)) {
    // Widget and Live Activity contracts bake into PlugIns/ExactWidgets.appex/plans/*.plan,
    // which a plan-only override cannot refresh (LLP 1156.008.000 D6.8).
    const entrySources = [...(app.manifest?.widgets ?? []), ...(app.manifest?.activities ?? [])]
      .map(e => e?.source).filter(Boolean).map(s => slashRelative(app.dir, resolve(app.dir, s)));
    return !entrySources.includes(rel);
  }
  if (!/\.(tsx?|json)$/.test(rel) || CONFIG_JSON.test(rel)) return false;
  return graph ? graph.has(at) : /\.tsx?$/.test(rel);
}

/** The plan sources of `app` by content, as a record compares them: its own
 * (the drive's skips, as receiptChanges walks them) and what app.ts imports
 * from the directories app.json's `typescript.sources` mounts. */
export function planSources(app, graph = graphOf(app)) {
  const skip = notBuildInput(app.dir, shaderWatchRoots(app));
  const hosts = otherHosts(app);
  const own = newerThan(-Infinity, [app.dir], path => hosts(path) || skip(path))
    .filter(path => planSource(path, app, graph));
  const mounts = Object.values(app.manifest?.typescript?.sources ?? {}).map(path => resolve(app.dir, String(path)));
  const mounted = graph ? [...graph].filter(path => !within(app.dir, path)) : newerThan(-Infinity, mounts).filter(path => /\.tsx?$/.test(path));
  return Object.fromEntries([...own, ...mounted].sort().map(path => [path, digestOf(resolve(ROOT, path))]));
}

/** Where a plan-only edit's bake is kept: beside the build it runs on. */
export const overrideDir = (host, app, env = process.env) => resolve(appleArtifacts(app, { ...(host === 'ios' ? { destination: 'ios-simulator' } : {}), env }).namespace, 'plan');

const PLAN_COMPANIONS = ['override.json', 'app.module.json', 'app.hbc', 'app.plan.map.json', 'rust'];

function snapshotDigests(dir, prefix = '') {
  const out = {};
  for (const entry of readdirSync(prefix ? resolve(dir, prefix) : dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
    if (entry.isDirectory()) Object.assign(out, snapshotDigests(dir, rel));
    else if (entry.isFile()) out[rel] = digestOf(resolve(dir, rel));
  }
  return out;
}

/** Copy a selected plan and its companions into a run-owned directory and return its path and file digests. */
export function snapshotPlan(source, intoDir) {
  const plan = resolve(source), root = dirname(plan), name = basename(plan);
  rmSync(intoDir, { recursive: true, force: true });
  mkdirSync(intoDir, { recursive: true });
  copyFileSync(plan, resolve(intoDir, name));
  for (const companion of PLAN_COMPANIONS) {
    if (companion === name) continue;
    const from = resolve(root, companion);
    if (existsSync(from)) cpSync(from, resolve(intoDir, companion), { recursive: true, dereference: true });
  }
  return { plan: resolve(intoDir, name), files: snapshotDigests(intoDir) };
}

function checkedAppRecord(app) {
  return {
    dir: app.dir, id: app.id, name: app.name, displayName: app.displayName, target: app.target,
    outside: Boolean(app.outside), manifest: app.manifest,
    crates: app.crate ? { apple: app.crate('apple'), ios: app.crate('ios'), macos: app.crate('macos') } : null,
  };
}

function appDirectoryOf(nameOrCrate, env = process.env) {
  const path = nameOrCrate && /[\\/]|^\.\.?$/.test(String(nameOrCrate)) ? resolve(String(nameOrCrate)) : null;
  const outside = path ?? (env.EXACT_APP_DIR ? resolve(env.EXACT_APP_DIR) : null);
  const name = path ? basename(outside) : nameOrCrate ? String(nameOrCrate).replace(/-(web|apple|ios|macos|linux|windows|gpu)$/, '') : outside ? basename(outside) : 'caltrain';
  let dir = outside ?? resolve(ROOT, 'apps', name);
  if (!outside && !existsSync(resolve(dir, 'app.contract')) && existsSync(resolve(ROOT, 'game/games', name, 'app.contract'))) dir = resolve(ROOT, 'game/games', name);
  try { return realpathSync(dir); } catch { return resolve(dir); }
}

/** Reuse the startup's resolved app metadata on a checked Apple reload without re-running `resolveApp` or `bun install`. */
export function checkedApp(host, appArg, checked, env = process.env, { sample = false, bin } = {}) {
  if (sample || !checked) return null;
  let prior = null;
  try { prior = JSON.parse(checked); } catch { return null; }
  if (!prior?.app?.dir || (prior.host && prior.host !== host)) return null;
  if (prior.app.dir !== appDirectoryOf(appArg, env)) return null;
  if (bin && prior.built && resolve(bin) !== prior.built) return null;
  if (prior.backendEnv !== undefined && prior.backendEnv !== (env.EXACT_BACKEND_ORIGIN ?? null)) return null;
  if (typeof prior.receipt !== 'string' || typeof prior.receiptPath !== 'string' || digestOf(prior.receiptPath) !== prior.receipt) return null;
  if (prior.built && !existsSync(prior.built)) return null;
  if (prior.plan !== null && (typeof prior.plan !== 'string' || !overrideFilesPresent(prior.plan, prior.planFiles))) return null;
  const { crates, ...fields } = prior.app;
  return { ...fields, crate: kind => crates?.[kind] ?? `${fields.name}-${kind}` };
}

function overrideFilesPresent(plan, digests = null) {
  const dir = dirname(plan);
  // A Rust-data app's is its plan alone: a host boots a module pair beside a plan as TypeScript's.
  let rust = false; try { rust = JSON.parse(readFileSync(resolve(dir, 'override.json'), 'utf8')).rust === true; } catch {}
  try {
    if (![plan, ...(rust ? [] : [resolve(dir, 'app.module.json'), resolve(dir, 'app.hbc')])].every(file => statSync(file).isFile())) return false;
    if (digests && typeof digests === 'object') {
      for (const [rel, sha] of Object.entries(digests)) {
        const file = resolve(dir, rel);
        if (!statSync(file).isFile() || digestOf(file) !== sha) return false;
      }
    }
    return true;
  } catch { return false; }
}

/** The run's checked plan, or, for an unchecked build, an override whose receipt,
 * sources and baked settings still match a plan-only edit. Returns null without an override. */
export function planOverride(host, app, state, graph, env = process.env, launch = driveLaunch(host, env)) {
  if (state.checked && !state.changed.length) return state.plan ? { plan: state.plan, dir: dirname(state.plan) } : null;
  graph ??= graphOf(app);
  if (state.missing || !state.receipt || !state.changed.length || !state.changed.every(path => planSource(path, app, graph))) return null;
  const dir = overrideDir(host, app, env);
  let record; try { record = JSON.parse(readFileSync(resolve(dir, 'override.json'), 'utf8')); } catch { return null; }
  if (record.version !== 1 || record.receipt !== digestOf(state.receipt)) return null;
  if (JSON.stringify(record.sources) !== JSON.stringify(planSources(app, graph))) return null;
  const plan = resolve(dir, 'app.plan');
  if (!overrideFilesPresent(plan)) return null;
  if (!record.rust) {
    let moduleReceipt; try { moduleReceipt = JSON.parse(readFileSync(resolve(dir, 'app.module.json'), 'utf8')); } catch { return null; }
    if (moduleReceipt?.env && settingChanges(moduleReceipt.env, env, app.dir, { launch }).length) return null;
  }
  return { plan, dir };
}

/** The module receipt the build baked, found by the plan its receipt names:
 * the bake its link carries (linked-plan.mjs), or its build script's (the
 * archive's dep-info names that script's output). */
export function builtModule(app, receipt) {
  const { target } = receipt, plan = receipt.build?.compat?.embedded?.plan?.sha256;
  if (!target || !plan) return null;
  const linked = linkedBakeDir({ EXACT_BAKE_OUTPUT: bakeOutput(app, developmentBuildEnv()) }, receipt.build.compat.inputs?.platform, target);
  if (digestOf(resolve(linked, 'app.plan')) === plan) try { return JSON.parse(readFileSync(resolve(linked, 'app.module.json'), 'utf8')); } catch {}
  const archive = `lib${app.crate(target.includes('-ios') ? 'ios' : 'macos').replace(/-/g, '_')}.d`;
  let infos = []; try { infos = readdirSync(resolve(app.target, target)).map(p => resolve(app.target, target, p, archive)).filter(existsSync); } catch {}
  for (const info of infos) {
    const baked = depInfoInputs(null, info).find(path => path.endsWith('/out/app.plan'));
    if (baked && digestOf(baked) === plan) try { return JSON.parse(readFileSync(resolve(dirname(baked), 'app.module.json'), 'utf8')); } catch {}
  }
  return null;
}

/** The baker of a Rust-data app's build (bake/src/link.rs `take_linked`): its build script's executable, which links
 * the data crate the archive linked, registered in the directory the build linked its plan from. `{ baker, linked }`,
 * or `{ refusal }` when that directory holds another bake (a build that failed after baking) or the registered
 * executable is not the one the build's receipt names (`linkedInputs.baker`, re-registered by a later build). */
export function rustBaker(app, receipt) {
  const plan = receipt.build?.compat?.embedded?.plan?.sha256, platform = receipt.build?.compat?.inputs?.platform;
  const linked = receipt.target && plan ? linkedBakeDir({ EXACT_BAKE_OUTPUT: bakeOutput(app, developmentBuildEnv()) }, platform, receipt.target) : null;
  if (!linked || digestOf(resolve(linked, 'app.plan')) !== plan) return { refusal: 'the build did not link its plan from a bake this check can run again' };
  let baker; try { baker = JSON.parse(readFileSync(resolve(linked, 'rust-baker.json'), 'utf8')); } catch { return { refusal: 'the build registered no baker for its data crate' }; }
  const recorded = receipt.build?.linkedInputs?.baker;
  if (!recorded || baker.sha256 !== recorded || digestOf(baker.executable) !== recorded) return { refusal: "the data crate's baker is not the one the build ran" };
  return { baker, linked };
}

/** Why the build cannot run another plan of its app's, or null: what a development build that links every capability
 * can, with the TypeScript module it pairs or the Rust data crate's baker it registered. */
export function buildRefusal(app, receipt) {
  if ((process.env.EXACT_UPDATE_TRUST ?? 'development') !== 'development') return 'the build is not a development build';
  const inputs = receipt.build?.compat?.inputs ?? {};
  if ((inputs.rustMode ?? 'off') !== 'off') return 'the app has a Rust module, whose plan only a build bakes';
  const uses = new Set([...(receipt.build?.graph?.uses ?? []), ...(app.manifest?.link ?? []), 'io']);
  if (Array.isArray(inputs.linked) && inputs.linked.every(name => uses.has(name))) return 'the build links only what its plan used (--link plan)';
  if (inputs.dataCrate) return rustBaker(app, receipt).refusal ?? null;
  return builtModule(app, receipt) ? null : 'the build has no module receipt to check a new plan against';
}

/** What the build compiled from build scripts' generated Rust (`generated:<package>:<target>/<file>` in its receipt),
 * with each file's digest then, whose name passes `test`. */
const generatedInputs = (receipt, test) => (receipt.build?.binary?.inputs ?? [])
  .filter(input => typeof input?.name === 'string' && input.name.startsWith('generated:') && typeof input.path === 'string' && test(input.name));

/** The first path at which `a` and `b` differ, or null. */
const difference = (a, b, at = '') => {
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return a === b ? null : at;
  for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const found = difference(a[key], b[key], Array.isArray(a) ? `${at}[${key}]` : `${at}.${key}`);
    if (found !== null) return found;
  }
  return null;
};

/** Where the bake in `stage` differs from the build's own (`linked`) in what a build derives from a plan besides the
 * plan: compat.json (reach, grants, assets, entries, the cohort's inputs) and artifacts.json (what the plan uses and
 * loads, its sources, icons, extensions), from which the build composes its Swift products, Info.plist and
 * entitlements. Only the plan's own digest and size may differ, and what the build adds to its bake's compat.json
 * afterwards (its id, build host, target cfg and the data crate's resolved inputs, none of them read from the plan).
 * null when they agree; a file either lacks is a difference. */
export function derivedChange(stage, linked) {
  const read = (dir, file) => { try { return JSON.parse(readFileSync(resolve(dir, file), 'utf8')); } catch { return null; } };
  const compat = ({ id, buildHost, targetCfg, embedded: { plan, ...embedded } = {}, inputs: { dataCrate, ...inputs } = {}, ...rest }) => ({ ...rest, embedded, inputs });
  const graph = ({ artifacts = [], ...rest }) => ({ ...rest, artifacts: artifacts.map(({ sha256, bytes, ...artifact }) => artifact.name === 'app.plan' ? artifact : { ...artifact, sha256, bytes }) });
  for (const [file, strip] of [['compat.json', compat], ['artifacts.json', graph]]) {
    const ours = read(stage, file), theirs = read(linked, file);
    if (!ours || !theirs) return file;
    const at = difference(strip(ours), strip(theirs));
    if (at !== null) return `${file}${at}`;
  }
  return null;
}

/** Bakes a Rust-data app's plan-only edit into `stage` with the build's own baker: `{ made }`, `{ failed }` or
 * `{ refusal }`. A plan runs against the linked data crate only while the Rust the build compiled from the Contract
 * (each crate's shapes and sources, `contract::build_rust`) is what the Contract generates now, the bake writes the
 * entry the archive compiled, and it derives from the plan what the build's bake did. Writes only into `stage`.
 * `generate` reads what a build script would generate now, writing nothing. */
async function bakeRust(host, app, receipt, stage, log, generate) {
  const { baker, linked, refusal } = rustBaker(app, receipt);
  if (refusal) return { refusal };
  // A build that composes Swift (host/apple/build.mjs `composing`) compiles Swift it projects from the Contract's
  // components (`writeSwiftNames`), which no bake writes to compare.
  const platform = receipt.target.includes('-tvos') ? 'tvos' : receipt.target.includes('-ios') ? 'ios' : 'macos';
  if (app.modulesFor(platform, platform === 'tvos' ? 'ios' : undefined).apple.length || appleImplementations(app.dir, platform, receipt.build?.graph?.extensions).length) {
    return { refusal: 'the build compiles Swift it generates from the Contract, which only a build makes' };
  }
  const krate = app.manifest?.rust?.data?.crate;
  const bindings = generatedInputs(receipt, name => /\/(shapes|modules)\.rs$/.test(name));
  if (!bindings.some(input => input.name.startsWith(`generated:${krate}:`))) return { refusal: `the build records no Rust that ${krate} generated from the Contract, to check a new plan against` };
  for (const { name, path, sha256 } of bindings) {
    const crate = name.split(':')[1], file = path.split(sep).pop();
    let now = null; try { now = generate(buildScriptOutput(dirname(dirname(path))), path); } catch {}
    if (!now) return { refusal: `${crate}'s build script does not record ${file} as generated from the Contract, to check a new plan against` };
    if (now.stale) return { refusal: "the Contract compiler is older than its sources, and only a build makes it again" };
    if (now.error) return { failed: now.error };
    if (createHash('sha256').update(now.text).digest('hex') !== sha256) return { refusal: `the Contract changed the Rust ${crate} generates from it (${file}), which only a build compiles` };
  }
  const entry = generatedInputs(receipt, name => name.endsWith(`:${receipt.target}/entry.rs`));
  if (entry.length !== 1) return { refusal: 'the build records no generated entry to check a new plan against' };
  // The build's own bake records stay its: this bake writes only into `stage`.
  const { EXACT_BAKE_OUTPUT: _, ...env } = cargoEnvironment(driveBuildEnv(app, process.env, driveBuildLaunch(host)));
  const { code, output = '' } = await logged(baker.executable, [], log, { cwd: baker.cwd, env: { ...env, ...baker.env, OUT_DIR: stage, EXACT_BAKED: stage, EXACT_RUST_BAKE: '1' } });
  if (code) return { failed: output.trim() || `the bake exited ${code}` };
  if (digestOf(resolve(stage, 'entry.rs')) !== entry[0].sha256) return { refusal: 'the new plan changes the Rust the archive compiled (its generated entry.rs)' };
  const derived = derivedChange(stage, linked);
  if (derived) return { refusal: `the new plan changes what the build derived from its plan (${derived}), which only a build makes` };
  rmSync(resolve(stage, 'app.hbc'), { force: true });
  return { made: true, output };
}

/** Why the new module cannot replace the build's, or null: the runtime's own
 * refusals of a candidate module (js/src/paired.rs), said before a launch. */
export function moduleRefusal(built, baked) {
  if (baked.appId !== built.appId) return `app.ts names another app (${baked.appId}) than the build (${built.appId})`;
  if (String(baked.grants ?? '').trim() !== String(built.grants ?? '').trim()) return 'app.ts changed its grants, which only a build admits';
  if (baked.abi !== built.abi || JSON.stringify(baked.surfaces ?? {}) !== JSON.stringify(built.surfaces ?? {})) return 'app.ts changed its canvas surfaces, which only a build registers';
  if (baked.bytecodeVersion !== built.bytecodeVersion) return 'the bake made another Hermes bytecode version than the build';
  return null;
}

/** The bake tool baking `app` into the new directory `out`, for a drive on `host`. */
async function bakePlan(app, out, log, host) {
  const options = bakeTool.options(), tool = await logged(bakeTool.command, bakeTool.args, log, options);
  if (tool.code) return { ...tool, tool: true };
  return logged(bakeTool.built, [app.dir, '--out', out], log, { ...options, env: driveBuildEnv(app, options.env, driveBuildLaunch(host)), append: true });
}

/** Bakes the plan of `state`'s plan-only edit and keeps it beside the build:
 * `{ made }`; `{ failed }`, what the bake said (a build would fail on it too);
 * or `{ refusal }`, why the build needs a rebuild after all. */
export async function makeOverride(host, app, state, { bake = bakePlan, log, generate = (output, file) => generatedBinding(output, file) } = {}) {
  let receipt, digest;
  try {
    const bytes = readFileSync(state.receipt);
    receipt = JSON.parse(bytes.toString('utf8'));
    digest = createHash('sha256').update(bytes).digest('hex');
  } catch { return { refusal: 'its receipt is unreadable' }; }
  const refused = buildRefusal(app, receipt);
  if (refused) return { refusal: refused };
  const dir = overrideDir(host, app), stage = `${dir}.${process.pid}.tmp`, sources = planSources(app);
  rmSync(stage, { recursive: true, force: true });
  mkdirSync(dirname(dir), { recursive: true });
  const rust = Boolean(receipt.build?.compat?.inputs?.dataCrate);
  try {
    let output = '';
    if (rust) {
      mkdirSync(stage, { recursive: true });
      const baked = await bakeRust(host, app, receipt, stage, log, generate);
      if (!baked.made) return baked;
      output = baked.output;
    } else {
      const { code, output: said = '', tool } = await bake(app, stage, log, host);
      if (tool) return { refusal: `the bake tool did not build (exit ${code}; its log: ${shown(log)})` };
      if (code) return { failed: said.trim() || `the bake exited ${code}` };
      const why = moduleRefusal(builtModule(app, receipt), JSON.parse(readFileSync(resolve(stage, 'app.module.json'), 'utf8')));
      if (why) return { refusal: why };
      output = said;
    }
    if (JSON.stringify(planSources(app)) !== JSON.stringify(sources)) return { refusal: 'the sources changed while the plan baked' };
    writeFileSync(resolve(stage, 'override.json'), JSON.stringify({ version: 1, receipt: digest, sources, changed: state.changed, ...(rust ? { rust } : {}) }, null, 2) + '\n');
    rmSync(dir, { recursive: true, force: true });
    renameSync(stage, dir);
    return { made: true, output };
  } finally { rmSync(stage, { recursive: true, force: true }); }
}

// ---------------------------------------------------------------- a background build's end

// Content, rather than mtimes: a prebuild can fail while the author edits its plan or manifest.
const prebuildSources = app => ({ ...planSources(app), [resolve(app.dir, 'app.json')]: digestOf(resolve(app.dir, 'app.json')) });
const prebuildHost = args => args.includes('--tvos') ? 'tvos' : args.includes('--ios') || args.includes('--device') ? 'ios' : 'macos';
/** Where `prebuild` records the build it started: its `id`, its arguments, its
 * start, the pid of the shell running it, and, once it has ended, its exit code
 * and how much of the log it wrote. Written whole (`publish`), and only by the
 * build whose `id` it holds. */
export const prebuildRecord = (app, host) => resolve(app.dir, '.exact', `${host}-prebuild.json`);
const publish = (path, value) => { writeFileSync(`${path}.${process.pid}.tmp`, JSON.stringify(value) + '\n'); renameSync(`${path}.${process.pid}.tmp`, path); };
const readRecord = path => { try { return JSON.parse(readFileSync(path, 'utf8')); } catch { return null; } };
/** Removes the record when it is still the one read (`id`): taken aside whole, and put
 * back when another prebuild's has replaced it since. Whether it was removed. */
const take = (path, id) => {
  const aside = `${path}.${process.pid}.taken`;
  try { renameSync(path, aside); } catch { return false; }
  const mine = readRecord(aside)?.id === id;
  if (!mine) try { linkSync(aside, path); } catch { /* a newer one is there */ }
  rmSync(aside, { force: true });
  return mine;
};
const alive = pid => { try { process.kill(pid, 0); return true; } catch (error) { return error.code === 'EPERM'; } };
const claimed = app => { try { return claimLive(readFileSync(appleArtifacts(app).lock, 'utf8')); } catch { return false; } };

/** Says once, on `say`, that the last background build (`prebuild`) for the host
 * `args` build for failed, with its log's `failureLines`: nothing else would, since
 * it ended apart from every shell (the euxy port's edit during a `--prebuild
 * --release` failed it, and only the log said so). Run by a foreground Apple build
 * and by a drive's build check, after any build running has ended. Changed plan
 * or manifest content is named before the failure; the caller checks the current build. */
export async function reportPrebuild(app, args, say = line => console.error(line)) {
  if (process.env.EXACT_PREBUILD_RECORD) return; // the background build itself
  const host = prebuildHost(args), record = prebuildRecord(app, host), read = () => readRecord(record);
  let ended = read();
  // The build has let its claim go and its shell is about to record how it ended.
  for (let waited = 0; ended && !Number.isInteger(ended.exit) && waited < 5000 && alive(ended.pid) && !claimed(app); waited += 100) {
    await new Promise(r => setTimeout(r, 100));
    ended = read();
  }
  if (!Number.isInteger(ended?.exit)) {
    if (ended && !alive(ended.pid)) take(record, ended.id); // killed before it could say
    return;
  }
  if (!take(record, ended.id) || !ended.exit) return; // another said it, or it built
  const changed = ended.sources && JSON.stringify(ended.sources) !== JSON.stringify(prebuildSources(app));
  // Its part of the log, kept apart: the build this command may run next writes the log anew.
  const log = resolve(app.dir, '.exact', `${host}-prebuild-failed.log`);
  let output = ''; try { output = readFileSync(resolve(app.dir, '.exact', `${host}-build.log`)).subarray(0, ended.bytes).toString('utf8'); } catch {}
  writeFileSync(log, output);
  const what = host === 'ios' ? 'iOS' : host === 'tvos' ? 'tvOS' : 'macOS';
  const command = ['--prebuild', ...ended.args.filter(arg => arg !== app.crate('apple'))].join(' ');
  say([...(changed ? ["This failure is from a background build started before the app's sources last changed; the current sources are checked now."] : []), ...failureLines(output), `the background ${what} build (${command}, started ${ended.started}) failed (exit ${ended.exit}); its whole log: ${shown(log)}`].join('\n'));
}

/** A build of this app already running (one started in the background) ends
 * before the check, so a drive or a foreground build neither races it nor is
 * refused as busy. `pause` is the wait between two reads of its claim. */
export async function waitForBuild(app, say = line => console.error(line), pause = () => new Promise(r => setTimeout(r, 250))) {
  const lock = appleArtifacts(app).lock;
  for (let told = false; ; await pause()) {
    let held; try { held = readFileSync(lock, 'utf8'); } catch { return; }
    if (!claimLive(held)) return;
    if (!told) { told = true; say(`waiting for the Apple build of ${app.name} already running`); }
  }
}

/** Builds first when the drive would refuse (`nativeBuild`): one line on `say`,
 * the build's output in the app's `.exact/`, its summary when it fails; the
 * exit code. A fresh build runs nothing and says nothing; nor does one whose
 * plan-only edit is already baked beside it. A new plan-only edit is baked
 * instead of built, in one line; what its bake refuses fails the command, as
 * the build would have. A build another process claims first is waited for and the check made again. */
export async function buildFirst(host, app, { say = line => console.error(line), build = appleBuild, wait = waitForBuild, bake = bakePlan, generate, retries = 2 } = {}) {
  host = host === 'ios' ? 'ios' : 'macos';
  if (host === 'macos' && process.env.EXACT_MAC_BIN) return 0; // the caller's own binary: the driver says it did not check
  await wait(app, say);
  await reportPrebuild(app, host === 'ios' ? ['--ios'] : [], say);
  const state = nativeBuild(host, app);
  if (!state.missing) refuseBackendOrigin(state, app);
  // Every launch in this run uses the checked build and a run-owned snapshot of its selected plan.
  const checked = (plan = null, checkedState = state) => {
    const out = process.env.EXACT_BUILD_CHECK_OUT, receipt = checkedState?.receipt;
    if (out && receipt) {
      const planDir = `${out}.plan`;
      const snapped = plan ? snapshotPlan(plan, planDir) : (rmSync(planDir, { recursive: true, force: true }), null);
      writeFileSync(out, JSON.stringify({
        host,
        receipt: digestOf(receipt),
        receiptPath: resolve(receipt),
        built: checkedState.built ? resolve(checkedState.built) : null,
        plan: snapped?.plan ?? null,
        ...(snapped ? { planFiles: snapped.files } : {}),
        backendOrigin: checkedState.backendOrigin ?? null,
        ...(checkedState.typescript !== undefined ? { typescript: checkedState.typescript } : {}),
        backendEnv: process.env.EXACT_BACKEND_ORIGIN ?? null,
        app: checkedAppRecord(app),
      }));
    }
    return 0;
  };
  let reason = buildReason(state, app);
  if (!reason) return checked();
  const graph = graphOf(app);
  if (!state.missing && state.changed.every(path => planSource(path, app, graph))) {
    const override = planOverride(host, app, state, graph);
    if (override) return checked(override.plan);
    const log = resolve(app.dir, '.exact', `${host}-plan.log`), made = await makeOverride(host, app, state, { bake, log, ...(generate ? { generate } : {}) }), what = named(app, state.changed);
    if (made.made) {
      const baked = nativeBuild(host, app), override = planOverride(host, app, baked);
      if (!override) {
        refuseBuild(host, baked, app);
        return checked(null, baked);
      }
      refuseBackendOrigin(baked, app);
      // The euxy port timed four variants with `simctl launch`, each the installed plan.
      say(`${label(host)}: ${what} changed; running the new plan on the existing build (no native rebuild). Only the agent's drives run it: a launch outside them (\`simctl launch\`, the home screen) runs the installed plan, so \`bun exact.mjs ${host === 'ios' ? 'ios' : 'mac'}\` before timing one`);
      for (const line of warningLines(app.dir, host, compilerWarnings(made.output))) say(line);
      return checked(override.plan, baked);
    }
    if (made.failed) {
      say(`${made.failed}\nthe ${label(host)} plan did not bake (${what} changed), so nothing was driven; its whole log: ${shown(log)}`);
      return 1;
    }
    reason += `, and ${made.refusal}`;
  }
  rmSync(overrideDir(host, app), { recursive: true, force: true }); // the build supersedes it
  const log = resolve(app.dir, '.exact', `${host}-build.log`);
  say(`building for ${label(host)}: ${reason}; its log: ${shown(log)}`);
  const { code, output } = await build(buildArgs(host, app), log, say, app);
  // Another build took the claim between the check and this one (two started together): wait for it, then decide again.
  if (code && retries > 0 && /Apple build busy for/.test(output)) return buildFirst(host, app, { say, build, wait, bake, generate, retries: retries - 1 });
  if (code) say(failureSummary(output, { host, code, log: shown(log) }));
  // The compiler's warnings, which Cargo said for the bake's build script (LLP 1116.004 D7): the new ones in full.
  else for (const line of warningLines(app.dir, host, compilerWarnings(output))) say(line);
  if (code || !process.env.EXACT_BUILD_CHECK_OUT) return code;
  const rebuilt = nativeBuild(host, app);
  refuseBuild(host, rebuilt, app);
  return checked(null, rebuilt);
}

/** What a Windows drive of `app` launches, `dist-windows/<name>.exe`, and its changes since the build that packaged it
 * (`changed`, null when there is none), from the same receipt check the driver uses. */
export function windowsBuild(app) {
  const bin = resolve(process.env.EXACT_WINDOWS_OUTPUT ?? resolve(app.dir, 'dist-windows'), `${executableName(app)}.exe`);
  if (!existsSync(bin)) return { bin, changed: null };
  return { bin, changed: packagedBuildChanges(resolve(bakeOutput(app), `windows-${bakeTarget('windows')}.build.json`), dirname(bin), app) };
}

/** `buildFirst` for Windows: host/windows/build.mjs when the packaged build is missing or stale, said in one line, its
 * output in the app's `.exact/windows-build.log`; the exit code. The plan is in the executable, so an edit to the
 * Contract alone rebuilds too (incremental: about 30 s on the NucBox). */
export async function windowsBuildFirst(app, { say = line => console.error(line) } = {}) {
  if (process.env.EXACT_WINDOWS_BIN) return 0; // the caller's own binary: the driver says it did not check
  const { changed } = windowsBuild(app);
  if (changed && !changed.length) return 0;
  const log = resolve(app.dir, '.exact', 'windows-build.log');
  say(`building for Windows: ${changed ? `the build is older than its sources (${named(app, changed)} changed)` : 'there is no build yet'}; its log: ${shown(log)}`);
  const launch = process.env.EXACT_UPDATE_TRUST === 'production' ? {} : process.env;
  const env = driveBuildEnv(app, process.env, launch, { windows: true });
  const { code, output } = await logged(process.execPath, [resolve(ROOT, 'host/windows/build.mjs'), app.name], log, { env: { ...env, EXACT_APP_DIR: app.dir }, say });
  if (code) say(failureSummary(output, { host: 'windows', code, log: shown(log) }));
  else for (const line of warningLines(app.dir, 'windows', compilerWarnings(output))) say(line);
  return code;
}

/** `bun exact.mjs ios --prebuild` (LLP 1116.003 D1.2): the build host/apple/build.mjs's `args` name,
 * then the bake tool a plan-only edit needs, started in a session of their own, so a shell that ends
 * what it started when a command returns (round 5: seven builders lost a first build put in the
 * background with &) cannot reach them; their output in the app's `.exact/<host>-build.log`. Back
 * once the build holds the app's build claim, so a `test` or `agent` started next waits for it
 * (`waitForBuild`) instead of building beside it. */
export async function prebuild(app, args, { timeout = 30_000, say = line => console.error(line) } = {}) {
  const host = prebuildHost(args);
  const log = resolve(app.dir, '.exact', `${host}-build.log`), lock = appleArtifacts(app).lock, since = Date.now() - 1000;
  // A second would truncate the first's log and record, and fail as busy anyway: refused while
  // a build holds the claim, or a prebuild's shell is alive before its build claims it.
  const record = prebuildRecord(app, host), built = args.filter(arg => arg !== '--prebuild'), id = `${process.pid}-${Date.now()}`;
  const busy = () => (say(`an Apple build of ${app.name} is already running, so none was started; test, agent and this command without --prebuild wait for it`), 1);
  const before = readRecord(record);
  if (claimed(app) || (before && !Number.isInteger(before.exit) && alive(before.pid))) return busy();
  // The record is this prebuild's from here: of two starting together, one links it.
  mkdirSync(dirname(log), { recursive: true });
  const mine = `${record}.${id}.tmp`;
  writeFileSync(mine, JSON.stringify({ id, pid: process.pid }) + '\n');
  if (before) take(record, before.id); // ended, said, or its shell gone
  try { linkSync(mine, record); } catch { return busy(); } finally { rmSync(mine, { force: true }); }
  const sources = prebuildSources(app);
  const out = openSync(log, 'w');
  const build = [resolve(ROOT, 'host/apple/build.mjs'), ...built];
  const production = process.env.EXACT_UPDATE_TRUST === 'production' || ['--release', '--distribution', '--appstore'].some(flag => args.includes(flag))
    || (args.includes('--archive') && !args.includes('--development'));
  const drive = !production && host !== 'tvos' && !['--embed', '--device', '--watchos'].some(flag => args.includes(flag));
  const env = driveBuildEnv(app, process.env, drive ? driveBuildLaunch(host) : {});
  const child = spawn('/bin/sh', ['-c', '"$0" "$@"; built=$?; "$0" "$TOOL" --tool "$built"; exit $built', process.execPath, ...build],
    { detached: true, stdio: ['ignore', out, out], env: { ...env, TOOL: fileURLToPath(import.meta.url), EXACT_PREBUILD_RECORD: record, EXACT_PREBUILD_LOG: log, EXACT_PREBUILD_ID: id } });
  publish(record, { id, args: built, sources, started: new Date().toLocaleTimeString('en-GB'), pid: child.pid });
  closeSync(out);
  let ended = null;
  child.on('exit', code => { ended = code ?? 1; });
  for (const started = Date.now(); ended === null && Date.now() - started < timeout; await new Promise(r => setTimeout(r, 100))) {
    let held = null; try { held = JSON.parse(readFileSync(lock, 'utf8')); } catch {}
    if (held && Date.parse(held.started) >= since) break; // claimed since: this build's
  }
  child.unref();
  const what = host === 'ios' ? 'iOS' : host === 'tvos' ? 'tvOS' : 'macOS';
  if (ended !== null) {
    if (readRecord(record)?.id === id) rmSync(record, { force: true }); // said here
    say(ended ? `the ${what} build failed (exit ${ended}); its log: ${shown(log)}` : `built for ${what}; its log: ${shown(log)}`);
    return ended;
  }
  say(`building for ${what} in the background (pid ${child.pid}, apart from this shell); its log: ${shown(log)}. test, agent and this command without --prebuild wait for it.`);
  return 0;
}

if (import.meta.main && process.argv[2] === '--tool') { // the bake tool, after a prebuild
  // How the build ended, for `reportPrebuild`, before the tool adds to the log.
  const { EXACT_PREBUILD_RECORD: record, EXACT_PREBUILD_LOG: log, EXACT_PREBUILD_ID: id } = process.env, started = readRecord(record);
  try { if (started?.id === id) publish(record, { ...started, exit: Number(process.argv[3]), bytes: statSync(log).size }); } catch {}
  const child = spawn(bakeTool.command, bakeTool.args, { ...bakeTool.options(), stdio: 'inherit' });
  child.on('exit', code => process.exit(code ?? 1));
} else if (import.meta.main) {
  const args = process.argv.slice(2), value = flag => args.includes(flag) ? args[args.indexOf(flag) + 1] : undefined;
  if (!['ios', 'macos', 'mac', 'windows'].includes(args[0])) {
    console.error('usage: bun scripts/agent-build.mjs <ios|macos|windows> --app <name>');
    process.exit(2);
  }
  Promise.resolve().then(() => args[0] === 'windows' ? windowsBuildFirst(resolveApp(value('--app'))) : buildFirst(args[0], resolveApp(value('--app'))))
    .then(code => process.exit(code), error => { console.error(error.message); process.exit(1); });
}
