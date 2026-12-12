// Deploy source capture, path filtering, bridging links and materialization
// (LLP 1030.000 D3, LLP 1091 D10, LLP 1156.006.000 D18).
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, delimiter, dirname, isAbsolute, parse, relative, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { refuse } from './deploy-signing.mjs';
import {
  assertCapturedPackageDependencies, canonicalPath, capturedPackageCheck, discoverPackageRoots,
  inside, installedContractPackage, isUnrelocatableLocalPath, lockArchiveRefs, lockPackageResolutions,
  lstatOrNull, normalizeRelPath, packageLocalSpecs, readBunInstallConfig, realpathOrNull,
  selectedLockPackages, unixPath, unrelocatableContractDependency, validateInstallRootDependencies,
} from './deploy-packages.mjs';
import { checkoutOf, dependencyTables, parseManifest } from './paths.mjs';
import { assertOwnTarget, cargoReproducibilityFlags, readManifest, shaderWatchRoots } from './app.mjs';
import { BESIDE_APP_MARKER, gpuModules, packageGpuDir, packageGpuRoot } from './app-shells.mjs';
import { gpuShellsDir, shellsDir } from './cargo-check.mjs';
import { sha256 } from './origin.mjs';
import { removePrivateTree } from './filesystem.mjs';
import { BESIDE, STAGE } from '../host/web/beside.mjs';

export { assertCapturedPackageDependencies, canonicalPath, inside, installedContractPackage, unrelocatableContractDependency };

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const snapshotCaptures = new WeakMap();
const SOURCE_MAX_BUFFER = 512 * 1024 * 1024;
const MAX_SYMLINK_HOPS = 40;
const MAX_PATH_STEPS = 4096;
const MAX_GITFILE_BYTES = 4096;

/** What Exact writes at an app's root that no bake reads, so a deploy snapshot leaves it out (LLP 1156.006.000 D18):
 * `app.contract.d.ts`, the Windows package in `dist-windows`, and these records of its own runs under `.exact/`. Any
 * other name there is source, as `backend-origin` and `metal/` are, so a new log or cache is added here. */
const APP_RECORDS = new Set(['commands.jsonl', 'diary', 'nudged', 'sent.json', 'runs.jsonl', 'receipts', 'verify', 'test', 'api-test',
  'traces', 'agent', 'agent-server', 'typescript-inputs.json', 'cargo-check.json', 'web-builds', 'duo', 'simulator', 'simulator-tv',
  'appdrop.json', 'share', 'exact-build.json', 'status.json', 'art-bake.lock', 'windows-build.log', 'ios-plan-bake.log',
  'shells.use.lock', 'shells.refresh.lock',
  ...['web', 'windows', 'ios', 'macos'].map(host => `warnings-${host}.txt`), 'ios-plan.log', 'macos-plan.log',
  ...['ios', 'macos', 'tvos'].flatMap(host => [`${host}-build.log`, `${host}-prebuild.json`, `${host}-prebuild-failed.log`]),
  ...['js', 'wasm'].flatMap(target => [`web-${target}-loop.json`, `web-${target}-loop.json.lock`])]);

/** The Cargo files Exact generates beside the app.json in `dir` (`besideApp`), while each is still the generated one. */
const generatedBesideApp = (dir) => ['rust-toolchain.toml', '.cargo/config.toml'].map(file => resolve(dir, file))
  .filter((path) => { try { return readFileSync(path, 'utf8').startsWith(BESIDE_APP_MARKER); } catch { return false; } });

/** A source snapshot omits build outputs, Exact's run records and design corpus, and nested Git worktrees.
 * The roots are explicit so paths such as `assets/dist/a.png` remain source. */
export function sourcePaths(repo, app, exactRoot) {
  const workspace = canonicalPath(app.workspace ?? app.dir);
  const dist = ['dist', ...BESIDE.map((name) => `dist.${name}`)]; // what `dist` keeps beside it: beside.mjs
  const distParents = [resolve(exactRoot, 'host/web'), app.dir];
  const outputs = [resolve(repo, 'target'), resolve(repo, 'node_modules'),
    resolve(repo, '.agent-skill-sources'), resolve(repo, '.agent-skill-backups'), resolve(repo, '.llp/ship-runs'),
    canonicalPath(app.target ?? resolve(workspace, 'target')), resolve(workspace, 'target'),
    resolve(workspace, 'node_modules'), resolve(app.dir, 'node_modules'), resolve(workspace, '.shells'), resolve(app.dir, '.shells'),
    resolve(exactRoot, 'target'), resolve(exactRoot, 'node_modules'), resolve(exactRoot, 'llp'),
    resolve(exactRoot, 'host/apple/.build'), resolve(exactRoot, 'host/apple/macos/.build'),
    // What a build of any app writes into the checkout: the Apple batch reader, and Lake's products for `verify`.
    resolve(exactRoot, 'host/apple/Sources/ExactCore/GeneratedBatch.swift'), resolve(exactRoot, 'semantics/.lake')];
  // The app being deployed builds in workspaces Exact generates for it, which the captured checkout writes again
  // (materializeSnapshot; LLP 1030.007 D3): one for each package GPU module, and, when the app authored no workspace,
  // its host's and its GPU crates', with the Cargo files beside app.json while their first line is the generator's.
  // Another app's generated workspace is not written again, so it stays source.
  outputs.push(packageGpuRoot(app.dir));
  if (app.generated) outputs.push(shellsDir(app.dir), gpuShellsDir(app.dir), ...generatedBesideApp(app.dir));
  // Each game owns generated products. A sibling app's cache is no more
  // source than the selected app's cache; its captured Cargo.lock is source.
  outputs.push(resolve(exactRoot, 'game/target'), resolve(exactRoot, 'game/.shells'), resolve(exactRoot, 'game/render/target'));
  for (const group of ['games', 'bench']) {
    const parent = resolve(exactRoot, 'game', group);
    if (!existsSync(parent)) continue;
    for (const entry of readdirSync(parent, { withFileTypes: true })) {
      const dir = resolve(parent, entry.name);
      if (!entry.isDirectory() || !existsSync(resolve(dir, 'app.contract'))) continue;
      distParents.push(dir);
      for (const output of ['target', '.shells', 'artifacts']) outputs.push(resolve(dir, output));
    }
  }
  if (app.manifest?.game) for (const output of ['target', '.shells', 'artifacts']) outputs.push(resolve(app.dir, output));
  for (const dir of distParents) for (const name of dist) outputs.push(resolve(dir, name));
  const android = resolve(exactRoot, 'host/android');
  outputs.push(...['build', '.gradle', '.kotlin', 'settings-gradle.lockfile'].map(name => resolve(android, name)));
  const crashes = [];
  if (existsSync(android)) for (const entry of readdirSync(android, { withFileTypes: true })) {
    const path = resolve(android, entry.name);
    if (entry.isDirectory() && existsSync(resolve(path, 'build.gradle.kts'))) outputs.push(resolve(path, 'build'));
    // A failed Gradle JVM writes crash reports beside the root project.
    if (entry.isFile() && /^(?:hs_err_pid.*\.(?:log|mdmp)|replay_pid.*\.log)$/.test(entry.name)) crashes.push(path);
  }
  // Keep the lexical path as well as its canonical alias. In particular,
  // `target -> /shared/cache` is still the declared in-repo output root; if
  // we realpath it first, the symlink itself re-enters the source inventory.
  const roots = (paths) => [...new Set(paths.flatMap((path) => [resolve(path), canonicalPath(path)])
    .filter((path) => path !== repo && inside(repo, path))
    .map((path) => unixPath(relative(repo, path))))];
  // Escape Git pathspec glob metacharacters so literal brackets/wildcards in an app
  // directory name (e.g. `apps/demo[1]/target`) do not widen exclusions to siblings.
  const escapeGitGlob = (path) => path.replace(/[\\*?[\]]/g, '\\$&');
  const dirGlobPatterns = (pairs) => pairs.flatMap(([dir, pattern]) =>
    roots([resolve(dir, pattern)]).map((path) => {
      const slash = path.lastIndexOf('/');
      return slash < 0 ? path : `${escapeGitGlob(path.slice(0, slash))}${path.slice(slash)}`;
    }));
  const stagePatterns = [...new Set(dirGlobPatterns(distParents.map((dir) => [dir, `dist.${STAGE}*`])))];
  // A fixed set of patterns keeps accumulated crash reports off Git's command line.
  const crashPatterns = dirGlobPatterns(['hs_err_pid*.log', 'hs_err_pid*.mdmp', 'replay_pid*.log'].map((name) => [android, name]));
  const excludeRoots = (paths) => paths.flatMap(path => [`:(exclude,top,literal)${path}`, `:(exclude,top,glob)${escapeGitGlob(path)}/**`]);
  const pathspec = ['.', ...excludeRoots(roots(outputs)),
    ...stagePatterns.flatMap(path => [`:(exclude,top,glob)${path}`, `:(exclude,top,glob)${path}/**`]),
    ...crashPatterns.map(path => `:(exclude,top,glob)${path}`)];
  // The agent's container can hold tracked source alongside its untracked checkouts and bridge links.
  const agentState = [...new Set([repo, workspace, app.dir, exactRoot].map(root => resolve(root, '.claude/worktrees'))
    .filter(path => inside(repo, path)).map(path => unixPath(relative(repo, path))))];
  // Standalone tools build beside their manifests, and each app root holds Exact's records. Keep these roots in
  // memory: passing each to Git exceeds Windows' command-line limit.
  const inventory = gitText(repo, ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--',
    'Cargo.toml', '**/Cargo.toml', 'app.contract', '**/app.contract'], 'could not inventory Cargo and app output roots').split('\0').filter(Boolean);
  const appRoots = new Set([resolve(app.dir), canonicalPath(app.dir)].filter(dir => inside(repo, dir))), cargoOutputs = [];
  for (const file of inventory) {
    const dir = resolve(repo, dirname(file));
    if (basename(file) === 'app.contract') appRoots.add(dir);
    else cargoOutputs.push(resolve(dir, 'target'));
  }
  const appOutputs = [];
  for (const dir of appRoots) {
    appOutputs.push(resolve(dir, 'app.contract.d.ts'), resolve(dir, 'dist-windows'));
    const state = resolve(dir, '.exact');
    let names = [];
    try { names = readdirSync(state); } catch { /* the app has run nothing */ }
    for (const name of names) if (APP_RECORDS.has(name)) appOutputs.push(resolve(state, name));
  }
  // Linked Git worktrees nested inside this repository are separate checkouts too,
  // regardless of where they live (e.g., .worktrees/ or .codex/worktrees/).
  // Verify each candidate is an active linked worktree of this repository's Git common dir
  // so a stale registration replaced by an independent repository is never silently omitted.
  const canonRepo = canonicalPath(repo);
  let worktreesDir = null;
  const worktrees = [];
  for (const record of gitText(repo, ['worktree', 'list', '--porcelain', '-z'], 'could not inventory Git worktrees').split('\0\0')) {
    const lines = record.split('\0').filter(Boolean);
    const first = lines[0];
    if (!first?.startsWith('worktree ') || lines.some((line) => line === 'bare' || line === 'prunable' || line.startsWith('prunable '))) continue;
    const wt = canonicalPath(first.slice('worktree '.length));
    if (wt === canonRepo || !inside(canonRepo, wt)) continue;
    const dotGit = resolve(wt, '.git');
    const dotGitStat = lstatOrNull(dotGit);
    if (!dotGitStat?.isFile() || dotGitStat.size > MAX_GITFILE_BYTES) continue;
    const match = /^gitdir:\s*(.+)$/.exec(readFileSync(dotGit, 'utf8').split(/\r?\n/, 1)[0]);
    if (!match) continue;
    if (worktreesDir === null) {
      const commonDir = canonicalPath(resolve(repo, gitText(repo, ['rev-parse', '--git-common-dir'], 'could not locate Git common directory').trim()));
      worktreesDir = resolve(commonDir, 'worktrees');
    }
    const gitdir = canonicalPath(resolve(wt, match[1].trim()));
    if (gitdir === worktreesDir || !inside(worktreesDir, gitdir) || !lstatOrNull(gitdir)?.isDirectory()) continue;
    const backPtr = resolve(gitdir, 'gitdir');
    const backStat = lstatOrNull(backPtr);
    if (backStat?.isFile() && backStat.size <= MAX_GITFILE_BYTES
      && canonicalPath(resolve(gitdir, readFileSync(backPtr, 'utf8').trim())) === canonicalPath(dotGit)) {
      worktrees.push(resolve(repo, relative(canonRepo, wt)));
    }
  }
  const excluded = new Set([...roots([...outputs, ...crashes, ...cargoOutputs, ...worktrees]),
    ...appOutputs.map(path => unixPath(relative(repo, path)))]);
  return { pathspec, excluded, agentState, untrackedPathspec: [...pathspec, ...excludeRoots(agentState)] };
}

function gitResult(repo, args, what, options = {}) {
  const result = spawnSync('git', args, { cwd: repo, maxBuffer: SOURCE_MAX_BUFFER, ...options });
  if (result.status !== 0) refuse(`${repo}: ${what}: ${String(result.stderr ?? result.error?.message ?? '').trim()}`);
  return result;
}

function gitText(repo, args, what, options = {}) {
  return gitResult(repo, args, what, { encoding: 'utf8', ...options }).stdout;
}

export function repoTop(cwd, what = 'source') {
  const top = gitText(cwd, ['rev-parse', '--show-toplevel'], `${what} is not in a git repository`).trim();
  if (!top) refuse(`${cwd}: ${what} is not in a git repository`);
  return canonicalPath(top);
}

/** Local Cargo packages outside the app and Exact repositories are source
 * inputs too. A package can inherit fields or read inputs from its workspace
 * root, so the immutable unit is its whole repository, not just its crate. */
function cargoDependencyRoots(app, exactRoot) {
  const appRepo = repoTop(app.dir, 'app source');
  const exactRepo = repoTop(exactRoot, 'Exact source');
  const owned = new Set([appRepo, exactRepo]);
  const repos = new Set();
  const manifests = new Set();
  const canonAppDir = canonicalPath(app.dir);
  // Materialization validates the app's workspaces and Exact's. Capture their local dependency
  // closures too, even when the app belongs to a separate enclosing workspace.
  for (const workspace of new Set([app.workspace ?? app.dir, app.gpuWorkspace ?? exactRoot, exactRoot].map(canonicalPath))) {
    if (!existsSync(resolve(workspace, 'Cargo.toml'))) continue;
    const result = spawnSync('cargo', ['metadata', '--format-version', '1', ...cargoReproducibilityFlags(app, workspace)], {
      cwd: workspace, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
    });
    if (result.status !== 0) refuse(`${workspace}: cargo cannot resolve the local source graph: ${result.stderr.trim()}`);
    let metadata;
    try { metadata = JSON.parse(result.stdout); }
    catch (error) { refuse(`${workspace}: cargo metadata was not JSON: ${error.message}`); }
    const wsRoots = new Set([workspace]);
    if (typeof metadata.workspace_root === 'string') wsRoots.add(canonicalPath(metadata.workspace_root));
    for (const wsRoot of wsRoots) {
      if (wsRoot === exactRepo) continue;
      const wsManifest = resolve(wsRoot, 'Cargo.toml');
      if (!existsSync(wsManifest)) continue;
      const include = appRepo !== exactRepo
        ? inside(appRepo, wsRoot) || !owned.has(repoTop(wsRoot, 'Cargo workspace'))
        : inside(canonAppDir, wsRoot);
      if (include) manifests.add(wsManifest);
    }
    for (const pkg of metadata.packages ?? []) {
      if (pkg.source !== null || typeof pkg.manifest_path !== 'string') continue;
      const manifestPath = canonicalPath(pkg.manifest_path);
      const repo = repoTop(dirname(manifestPath), 'local Cargo dependency');
      if (repo !== exactRepo || (appRepo === exactRepo && inside(canonAppDir, manifestPath))) {
        manifests.add(manifestPath);
      }
      if (!owned.has(repo)) repos.add(repo);
    }
  }
  return { repos: [...repos].sort().map((cwd) => ({ role: 'cargo', cwd })), manifests: [...manifests] };
}

/** Contract packages linked from outside the app and Exact repositories
 * (`"file:../ui"`, `bun link`; LLP 1091 D10) are source too: their whole
 * repository, captured beside the app's so a relative link still reaches it.
 * A registry package is not: the captured bun.lock pins its bytes, and the
 * materialized install restores exactly those. */
const contractCompilers = new Map();
export function contractCompiler(exactRoot) {
  const root = canonicalPath(exactRoot);
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target');
  assertOwnTarget(target, root);
  const key = JSON.stringify([root, target, process.env.CARGO_BUILD_TARGET ?? null]);
  if (contractCompilers.has(key)) return contractCompilers.get(key);
  const result = spawnSync('cargo', ['build', '--locked', '--offline', '-q', '--manifest-path', resolve(root, 'Cargo.toml'), '-p', 'contract', '--bin', 'contract', '--message-format=json-render-diagnostics'], {
    cwd: root, env: { ...process.env, CARGO_TARGET_DIR: target }, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  });
  if (result.status !== 0) refuse(`${root}: could not build the Contract compiler: ${(result.stderr || result.error?.message || '').trim()}`);
  const artifacts = result.stdout.split('\n').filter(Boolean).map(line => JSON.parse(line));
  const binary = artifacts.find(message => message.reason === 'compiler-artifact' && message.target.name === 'contract' && message.target.kind.includes('bin'))?.executable;
  if (!binary) refuse(`${root}: Cargo did not report the Contract compiler executable`);
  contractCompilers.set(key, binary);
  return binary;
}

function contractSources(appDir, exactRoot, env = process.env, compiler = contractCompiler(exactRoot)) {
  // A compiler built into a private CARGO_TARGET_DIR is outside the checkout it reads (LLP 1174 D1), so it is named.
  const root = existsSync(resolve(exactRoot, 'contract/cli/Cargo.toml')) ? { EXACT_ROOT: canonicalPath(exactRoot) } : {};
  const result = spawnSync(compiler, ['sources', resolve(appDir, 'app.contract')], {
    cwd: exactRoot, env: { ...env, ...root }, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  });
  let graph;
  try { graph = JSON.parse(result.stdout); }
  catch { refuse(`${appDir}: contract sources did not answer: ${(result.stderr || '').trim()}`); }
  if (graph.errors?.length) refuse(`${appDir}/app.contract does not load: ${graph.errors.map((e) => e.message).join('; ')}`);
  return graph;
}

export function assertCapturedContractSources(graph, sourceRoot) {
  const root = realpathSync.native(sourceRoot);
  // A consulted path that does not exist is a place resolution looked and
  // found nothing (a nearer install candidate): nothing there to capture.
  const paths = [...graph.sources.filter((source) => source.origin !== 'builtin').map((source) => source.path),
    ...graph.consulted.filter((path) => typeof path !== 'string' || existsSync(path))];
  for (const path of paths) {
    if (typeof path !== 'string' || !isAbsolute(path)) refuse(`${path}: a Contract source is not an absolute filesystem path`);
    const file = realpathSync.native(path);
    // Windows relative() folds case even in a case-sensitive directory.
    if (!inside(root, file) || resolve(root, relative(root, file)) !== file)
      refuse(`${path}: a Contract source outside the captured snapshot`);
  }
}

function hasPathAncestor(roots, path) {
  for (let at = path; ; ) {
    if (roots.has(at)) return true;
    const slash = at.lastIndexOf('/');
    if (slash === -1) return false;
    at = at.slice(0, slash);
  }
}

function makeExcludedPredicate(repo, { excluded, agentState, tracked, head }) {
  const agentRoots = new Set(agentState);
  const keptAgentPaths = new Set();
  for (const path of [...tracked, ...head]) {
    if (!hasPathAncestor(agentRoots, path)) continue;
    for (let at = path; !keptAgentPaths.has(at); at = unixPath(dirname(at))) {
      keptAgentPaths.add(at);
      if (agentRoots.has(at)) break;
    }
  }
  const isExcluded = (path) => {
    if (!inside(repo, path) || path === repo) return false;
    const rel = unixPath(relative(repo, path));
    return hasPathAncestor(excluded, rel) || (!keptAgentPaths.has(rel) && hasPathAncestor(agentRoots, rel));
  };
  return (absPath) => isExcluded(resolve(absPath)) || isExcluded(canonicalPath(absPath));
}

function collectManifestRefs(app, exactRoot, cargoManifests, mapPath, excludedFor = () => () => false) {
  const refs = [];
  const appDir = canonicalPath(app.dir);
  for (const { liveRoot, readRoot, rootPkg, lock, members, isExcluded } of discoverPackageRoots([exactRoot, app.workspace ?? app.dir, appDir], mapPath, excludedFor)) {
    const installConfig = readBunInstallConfig(readRoot);
    if (lock?.packages && typeof lock.packages === 'object') {
      const packages = selectedLockPackages(liveRoot, lock, lockPackageResolutions(lock), installConfig, isExcluded, readRoot);
      for (const { kind, path } of packages) {
        if (kind === 'file' && path && !isUnrelocatableLocalPath(path)) refs.push({ baseDir: liveRoot, relPath: path });
      }
      for (const { baseDir, relPath } of lockArchiveRefs(liveRoot, lock, packages, isExcluded, installConfig, readRoot)) {
        if (!isUnrelocatableLocalPath(relPath)) refs.push({ baseDir: canonicalPath(baseDir), relPath });
      }
      continue;
    }
    if (!rootPkg) continue;
    for (const relPath of packageLocalSpecs(rootPkg, true, installConfig)) refs.push({ baseDir: liveRoot, relPath });
    for (const { liveDir, pkg } of members) {
      for (const relPath of packageLocalSpecs(pkg, false, installConfig)) refs.push({ baseDir: liveDir, relPath });
    }
  }
  const readAppDir = mapPath(appDir);
  if (readAppDir) {
    const appJson = resolve(readAppDir, 'app.json');
    if (existsSync(appJson)) {
      const manifest = parseManifest(readFileSync(appJson, 'utf8'));
      const sources = manifest?.typescript?.sources;
      if (sources && typeof sources === 'object' && !Array.isArray(sources)) {
        for (const relPath of Object.values(sources)) {
          if (typeof relPath === 'string' && relPath && parse(relPath).root === '') {
            refs.push({ baseDir: appDir, relPath });
          }
        }
      }
    }
  }
  for (const manifestPath of cargoManifests) {
    const readManifestPath = mapPath(manifestPath);
    if (!readManifestPath || !existsSync(readManifestPath)) continue;
    const liveDir = dirname(manifestPath);
    const doc = Bun.TOML.parse(readFileSync(readManifestPath, 'utf8'));
    const tables = [
      ...dependencyTables(doc).map(([, table]) => table),
      ...(doc.workspace?.dependencies && typeof doc.workspace.dependencies === 'object' ? [doc.workspace.dependencies] : []),
      ...Object.values(doc.patch ?? {}).filter((table) => table && typeof table === 'object'),
      ...(doc.replace && typeof doc.replace === 'object' ? [doc.replace] : []),
    ];
    for (const table of tables) {
      for (const dep of Object.values(table)) {
        if (typeof dep?.path === 'string' && dep.path && parse(dep.path).root === '') {
          refs.push({ baseDir: liveDir, relPath: dep.path });
        }
      }
    }
  }
  return refs;
}

/** Walk a relative path from canonical `baseDir` across the live filesystem, recording every symlink not present in
 * the captured tree crossed on the way to a target inside a captured repository. Captured symlinks are followed one
 * hop from their staged relative target so any uncaptured bridging link behind them is still discovered. */
function traceBridgingLinks(baseDir, relPath, sources, readCapturedLink = () => null) {
  const stack = normalizeRelPath(relPath).reverse();
  const links = [];
  let cur = baseDir;
  let hops = 0;
  let steps = 0;
  while (stack.length) {
    if (++steps > MAX_PATH_STEPS) return null;
    const segment = stack.pop();
    if (!segment || segment === '.') continue;
    if (segment === '..') { cur = dirname(cur); continue; }
    cur = resolve(cur, segment);
    const stat = lstatOrNull(cur);
    if (!stat) return null;
    if (!stat.isSymbolicLink()) continue;
    if (++hops > MAX_SYMLINK_HOPS) return null;
    const capturedTarget = readCapturedLink(cur);
    if (capturedTarget !== null && !isAbsolute(capturedTarget)) {
      cur = dirname(cur);
      const rest = capturedTarget.split(/[\\/]+/);
      for (let i = rest.length - 1; i >= 0; i--) stack.push(rest[i]);
      continue;
    }
    const target = realpathOrNull(cur);
    if (!target) return null;
    links.push({ link: cur, target });
    cur = target;
  }
  if (!links.length || !sources.some((s) => inside(s.repo, cur))) return null;
  return { links, resolved: cur };
}

/** A relative manifest reference (a Bun local dependency from `bun.lock` or `package.json`, `app.json`
 * `typescript.sources`, or an authored `Cargo.toml` path) can reach a captured repository through a link the captured
 * tree does not hold, such as an untracked `exact-pins` link beside an app worktree under `.claude/worktrees`.
 * Stage each such link inside `stagedRoot`, aimed at the staged copy, and
 * return every staged link for the snapshot digest. */
function stageBridgingLinks(refs, sources, common, stagedRoot) {
  const staged = (path) => resolve(stagedRoot, relative(common, path));
  const bridgedPaths = new Set();
  const stagedByRel = new Map();
  const readCapturedLink = (path) => {
    if (!inside(common, path)) return null;
    const at = staged(path);
    if (bridgedPaths.has(at) || !lstatOrNull(at)?.isSymbolicLink()) return null;
    return readlinkSync(at);
  };
  for (const { baseDir, relPath } of refs) {
    const traced = traceBridgingLinks(baseDir, relPath, sources, readCapturedLink);
    if (!traced) continue;
    const { links, resolved } = traced;
    if (!inside(common, resolved)) refuse(`${resolved}: bridging link target cannot be placed under the private source root`);
    const stagedResolved = staged(resolved);
    if (!inside(stagedRoot, stagedResolved) || !existsSync(stagedResolved)) continue;
    // Stage innermost links first so an outer link targeting an intermediate holder sees it exist.
    for (let i = links.length - 1; i >= 0; i--) {
      const { link, target } = links[i];
      if (!inside(common, link) || !inside(common, target)) {
        refuse(`${link}: bridging symlink cannot be placed under the private source root`);
      }
      const stagedLink = staged(link);
      const stagedTarget = staged(target);
      if (!inside(stagedRoot, stagedLink) || stagedLink === stagedRoot || !inside(stagedRoot, stagedTarget)) {
        refuse(`${link}: bridging symlink cannot be relocated safely`);
      }
      const existing = lstatOrNull(stagedLink);
      if (existing) {
        if (!existing.isSymbolicLink() || realpathOrNull(stagedLink) !== realpathOrNull(stagedTarget)) {
          refuse(`${link}: bridging symlink collides with an existing staged entry`);
        }
        continue;
      }
      if (!existsSync(stagedTarget)) continue;
      mkdirSync(dirname(stagedLink), { recursive: true });
      const isDir = statSync(stagedTarget).isDirectory();
      const linkTarget = process.platform === 'win32' && isDir
        ? stagedTarget
        : (relative(dirname(stagedLink), stagedTarget) || '.');
      symlinkSync(linkTarget, stagedLink, isDir ? (process.platform === 'win32' ? 'junction' : 'dir') : 'file');
      bridgedPaths.add(stagedLink);
      stagedByRel.set(unixPath(relative(stagedRoot, stagedLink)), unixPath(relative(stagedRoot, stagedTarget)) || '.');
    }
  }
  return [...stagedByRel.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([link, target]) => ({ link, target }));
}

function contractPackageRoots(app, exactRoot, compiler, excludedFor = () => () => false) {
  // Only relative local paths move with the snapshot. Check every install root
  // whose lockfile materializeSnapshot can install before reading packages.
  const packageRoots = discoverPackageRoots([exactRoot, app.workspace ?? app.dir, app.dir], (path) => path, excludedFor);
  for (const { readRoot: root, rootPkg, lock, members } of packageRoots) {
    validateInstallRootDependencies(root, rootPkg, lock, members);
  }
  const owned = new Set([repoTop(app.dir, 'app source'), repoTop(exactRoot, 'Exact source')]);
  const repos = new Set();
  for (const pkg of contractSources(app.dir, exactRoot, process.env, compiler).packages) {
    if (installedContractPackage(app.dir, pkg.root)) continue;
    const repo = repoTop(pkg.root, `Contract package ${pkg.name}`);
    if (!owned.has(repo)) repos.add(repo);
  }
  // Local `file:` directory packages (for example, one that only supplies a GPU surface)
  // are absent from Cargo's and Contract's graphs, yet materializeSnapshot's
  // `bun install --frozen-lockfile` reads them.
  const addLocalTarget = (baseDir, relPath) => {
    if (!relPath || isUnrelocatableLocalPath(relPath)) return;
    const target = resolve(baseDir, relPath);
    if (!existsSync(target)) return;
    const canon = canonicalPath(target);
    if (!statSync(canon).isDirectory()) return;
    const probed = spawnSync('git', ['rev-parse', '--show-toplevel'], { cwd: canon, encoding: 'utf8' });
    if (probed.status !== 0 || !probed.stdout.trim()) return;
    const repo = canonicalPath(probed.stdout.trim());
    if (!owned.has(repo)) repos.add(repo);
  };
  for (const { liveRoot, readRoot, rootPkg, lock, members, isExcluded } of packageRoots) {
    const installConfig = readBunInstallConfig(readRoot);
    if (lock?.packages && typeof lock.packages === 'object') {
      const packages = selectedLockPackages(liveRoot, lock, lockPackageResolutions(lock), installConfig, isExcluded, readRoot);
      for (const { kind, path } of packages) {
        if (kind === 'file') addLocalTarget(liveRoot, path);
      }
      continue;
    }
    if (!rootPkg) continue;
    for (const relPath of packageLocalSpecs(rootPkg, true, installConfig)) addLocalTarget(liveRoot, relPath);
    for (const { liveDir, pkg } of members) {
      for (const relPath of packageLocalSpecs(pkg, false, installConfig)) addLocalTarget(liveDir, relPath);
    }
  }
  return [...repos].sort().map((cwd) => ({ role: 'contract', cwd }));
}

function parseTreeEntries(repo, env, tree) {
  const listed = gitText(repo, ['ls-tree', '-rz', '-l', '--full-tree', tree], `could not inventory captured tree ${tree}`, { env });
  return listed.split('\0').filter(Boolean).map((line) => {
    const match = /^(\d{6}) ([a-z]+) ([0-9a-f]+)\s+(\d+|-)\t([\s\S]+)$/.exec(line);
    if (!match) refuse(`${repo}: malformed entry in captured tree ${tree}`);
    return { mode: match[1], type: match[2], oid: match[3], bytes: match[4] === '-' ? null : Number(match[4]), name: match[5] };
  });
}

/** Refuse captured objects that could lead checkout outside the private
 * source root. Regular files are materialized by checkout-index below so Git
 * clean/smudge filters (including LFS-style pointers) keep their worktree form. */
function validateCapturedTree(source, sources, env, tree, bridges) {
  const entries = parseTreeEntries(source.repo, env, tree);
  const absoluteLinks = [];
  const symlinks = [];
  const linksThroughBridges = new Set();
  for (const entry of entries.filter((item) => item.type === 'commit')) {
    const nested = canonicalPath(resolve(source.repo, entry.name));
    if (!sources.some((candidate) => candidate.repo === nested)) {
      refuse(`${source.repo}: ${entry.name} is an uncaptured Git submodule; run git submodule update --init ${entry.name}`);
    }
  }
  for (const entry of entries.filter((item) => item.type === 'blob')) {
    if (entry.mode === '100644' || entry.mode === '100755') continue;
    if (entry.mode !== '120000') refuse(`${source.repo}: captured source ${entry.name} has unsupported Git mode ${entry.mode}`);
    const content = gitResult(source.repo, ['cat-file', 'blob', entry.oid], `could not read captured symlink ${entry.name}`, { env }).stdout;
    const target = content.toString('utf8');
    if (!Buffer.from(target).equals(content) || !target || target.includes('\0')) refuse(`${source.repo}: captured symlink ${entry.name} has a non-text target`);
    symlinks.push(entry.name);
    // Resolve against the captured repository layout only. realpath here
    // would traverse a live sibling link after the tree was frozen and could
    // redirect an otherwise immutable absolute-link relocation.
    const originalTarget = resolve(source.repo, dirname(entry.name), target);
    if (!sources.some((candidate) => inside(candidate.repo, originalTarget))) {
      // The live plan only identifies where a bridge could go. Check the complete staged chain after creating it.
      if (isAbsolute(target) || !bridges.some(bridge => inside(bridge, originalTarget)))
        refuse(`${source.repo}: captured symlink ${entry.name}${isAbsolute(target) ? ' has an absolute target that' : ''} escapes the captured source repositories`);
      linksThroughBridges.add(entry.name);
    }
    if (isAbsolute(target)) absoluteLinks.push({ name: entry.name, originalTarget });
  }
  const files = new Set(entries.filter(entry => entry.mode === '100644' || entry.mode === '100755').map(entry => entry.name));
  const checkoutLinks = new Set(entries.filter(entry => entry.mode === '120000'
    && /(?:^|\/)\.exact\/checkout$/.test(entry.name)
    && ['app.json', 'exact.mjs', 'app.contract'].some(file => files.has(entry.name.replace(/\.exact\/checkout$/, file))))
    .map(entry => entry.name));
  return { absoluteLinks, checkoutLinks, symlinks, linksThroughBridges };
}

/** Walk a staged captured symlink across all intermediate symlink hops (including staged bridges) to prove no step
 * escapes `stagedSourceRoot` and the final path stays within a captured repository. */
function assertStagedSymlink(stagedSourceRoot, stagedRepos, repo, stagedRepo, name, mustExist) {
  const linkPath = resolve(stagedRepo, name);
  if (!lstatOrNull(linkPath)?.isSymbolicLink()) return;
  const splitSep = process.platform === 'win32' ? /[\\/]+/ : /\/+/;
  const pushTarget = (stack, curDir, rawTarget) => {
    if (isAbsolute(rawTarget)) {
      const target = resolve(rawTarget);
      if (!inside(stagedSourceRoot, target)) {
        refuse(`${repo}: captured symlink ${name} escapes the captured source repositories`);
      }
      const rel = relative(stagedSourceRoot, target);
      if (rel) {
        const parts = rel.split(splitSep);
        for (let i = parts.length - 1; i >= 0; i--) stack.push(parts[i]);
      }
      return stagedSourceRoot;
    }
    const parts = rawTarget.split(splitSep);
    for (let i = parts.length - 1; i >= 0; i--) stack.push(parts[i]);
    return curDir;
  };
  const stack = [];
  let cur = pushTarget(stack, dirname(linkPath), readlinkSync(linkPath));
  let hops = 1;
  let steps = 0;
  while (stack.length) {
    if (++steps > MAX_PATH_STEPS) refuse(`${repo}: captured symlink ${name} exceeds the path resolution limit`);
    const segment = stack.pop();
    if (!segment || segment === '.') continue;
    if (segment === '..') {
      cur = dirname(cur);
      if (!inside(stagedSourceRoot, cur)) {
        refuse(`${repo}: captured symlink ${name} escapes the captured source repositories`);
      }
      continue;
    }
    cur = resolve(cur, segment);
    if (!inside(stagedSourceRoot, cur)) {
      refuse(`${repo}: captured symlink ${name} escapes the captured source repositories`);
    }
    const stat = lstatOrNull(cur);
    if (!stat?.isSymbolicLink()) continue;
    if (++hops > MAX_SYMLINK_HOPS) {
      refuse(`${repo}: captured symlink ${name} exceeds the symlink depth limit`);
    }
    cur = pushTarget(stack, dirname(cur), readlinkSync(cur));
  }
  if (mustExist) {
    const target = realpathOrNull(linkPath);
    if (target === null || !inside(stagedSourceRoot, target)
      || resolve(stagedSourceRoot, relative(stagedSourceRoot, target)) !== target
      || !stagedRepos.some((candidate) => inside(candidate, target))) {
      refuse(`${repo}: captured symlink ${name} has no target inside the staged snapshot`);
    }
  }
  if (!stagedRepos.some((candidate) => inside(candidate, cur))) {
    refuse(`${repo}: captured symlink ${name} escapes the captured source repositories`);
  }
}

function addCapturedPaths(repo, env, paths, force, what) {
  if (!paths.length) return;
  gitResult(repo, ['--literal-pathspecs', 'add', ...(force ? ['--force'] : []), '--all',
    '--pathspec-from-file=-', '--pathspec-file-nul'], what,
  { env, input: Buffer.from(`${[...new Set(paths)].sort().join('\0')}\0`) });
}

function captureRepository(source, sources, captureRoot, stagedRoot, common, paths, bridges) {
  const scratch = mkdtempSync(resolve(captureRoot, '.git-index-'));
  const objects = resolve(scratch, 'objects');
  mkdirSync(objects);
  const originalObjects = canonicalPath(resolve(source.repo,
    gitText(source.repo, ['rev-parse', '--git-path', 'objects'], 'could not locate Git objects').trim()));
  const env = { ...process.env };
  for (const name of ['GIT_DIR', 'GIT_WORK_TREE', 'GIT_COMMON_DIR', 'GIT_INDEX_FILE', 'GIT_OBJECT_DIRECTORY']) delete env[name];
  env.GIT_INDEX_FILE = resolve(scratch, 'index');
  env.GIT_OBJECT_DIRECTORY = objects;
  env.GIT_ALTERNATE_OBJECT_DIRECTORIES = [originalObjects, process.env.GIT_ALTERNATE_OBJECT_DIRECTORIES].filter(Boolean).join(delimiter);
  try {
    const { pathspec, excluded, untrackedPathspec, tracked, head } = paths;
    const isOutput = (path) => hasPathAncestor(excluded, path);
    // A file under an output root is refused whether the index or HEAD tracks it: the capture would drop it unseen.
    const hidden = [...tracked, ...head].find(isOutput);
    if (hidden) refuse(`${source.repo}: tracked source ${hidden} lies beneath an inferred output root; move the source or declare a different output root`);
    gitResult(source.repo, ['read-tree', source.commit], 'could not start the captured Git tree', { env });
    const allowed = (path) => path !== '' && !isOutput(path);
    const committed = head.filter(allowed);
    const ordinary = gitText(source.repo, ['ls-files', '-z', '--others', '--exclude-standard', '--', ...untrackedPathspec],
      'could not inventory untracked source').split('\0');
    // Keep committed deletions so git add removes them from the private index.
    // A staged addition absent from disk is in neither HEAD nor this capture.
    // lstat preserves dangling symlinks; other filesystem errors still fail.
    const present = [...tracked, ...ordinary].filter(path => allowed(path) && lstatOrNull(resolve(source.repo, path)) !== null);
    // Force inventoried paths beneath newly ignored parents.
    addCapturedPaths(source.repo, env, [...committed, ...present], true, 'could not capture tracked and untracked source');
    // Gitignore is not a source/output declaration: build.rs or another
    // committed tool can read beneath an ignored directory. Capture every
    // ignored file except the precise roots in sourcePaths.
    const ignored = gitText(source.repo, ['ls-files', '-z', '--others', '--ignored', '--exclude-standard', '--',
      ...untrackedPathspec], 'could not inventory ignored source inputs').split('\0').filter(allowed);
    addCapturedPaths(source.repo, env, ignored, true, 'could not capture ignored source inputs');
    const rawTree = gitText(source.repo, ['write-tree'], 'could not freeze the captured source tree', { env }).trim();
    const status = gitText(source.repo,
      ['diff-tree', '-r', '--no-commit-id', '--name-status', '-z', '--no-renames', source.commit, rawTree, '--', ...pathspec],
      'could not inventory captured changes', { env }).split('\0').filter(Boolean);
    if (status.length % 2 !== 0) refuse(`${source.repo}: malformed captured change inventory`);
    const changes = [];
    const { absoluteLinks, checkoutLinks, symlinks, linksThroughBridges } = validateCapturedTree(source, sources, env, rawTree, bridges);
    for (let index = 0; index < status.length; index += 2) {
      // The bootstrap link is captured and relocated, but its machine-local target is not an authored edit.
      if (!checkoutLinks.has(status[index + 1])) changes.push(`${status[index].padEnd(2)} ${status[index + 1]}`);
    }
    const destination = resolve(stagedRoot, relative(common, source.repo));
    if (!inside(stagedRoot, destination)) refuse(`${source.repo}: cannot be placed under the private source root`);
    mkdirSync(destination, { recursive: true });
    gitResult(source.repo, ['checkout-index', '--all', '--force', `--prefix=${destination}${sep}`],
      'could not materialize the captured source tree', { env });
    // An absolute link into a captured repository has safe source semantics,
    // but its literal checkout would point back at the live tree and vary the
    // tree digest by machine path. Relocate it to the corresponding captured
    // relative path on disk and in the private index before hashing.
    let tree = rawTree;
    if (absoluteLinks.length) {
      for (const link of absoluteLinks) {
        const path = resolve(destination, link.name);
        const target = resolve(stagedRoot, relative(common, link.originalTarget));
        if (!inside(destination, path) || !inside(stagedRoot, target)) refuse(`${source.repo}: captured symlink ${link.name} cannot be relocated safely`);
        const relTarget = relative(dirname(path), target) || '.';
        rmSync(path);
        symlinkSync(relTarget, path);
        const oid = gitText(source.repo, ['hash-object', '-w', '--stdin'],
          `could not hash relocated symlink ${link.name}`, { env, input: Buffer.from(unixPath(relTarget)) }).trim();
        gitResult(source.repo, ['update-index', '--cacheinfo', '120000', oid, link.name],
          `could not update relocated symlink ${link.name}`, { env });
      }
      tree = gitText(source.repo, ['write-tree'], 'could not freeze the relocated source tree', { env }).trim();
    }
    return { ...source, tree, pathspec, symlinks, linksThroughBridges,
      workingSha256: sha256(Buffer.from(`exact2 working source tree v3\n${tree}\n`)), changes };
  } finally { removePrivateTree(scratch); }
}

/** The snapshot (LLP 1030.000 D3 item 1): capture every repository and every
 * dirty source byte the bake can read. Ignored files are source too, outside
 * the precise roots sourcePaths excludes. */
export function snapshotOf(app, opts, exactRoot) {
  app.prepare?.(true);
  exactRoot ??= existsSync(resolve(app.dir, 'exact.mjs')) ? checkoutOf(app.dir) : ROOT;
  const compiler = opts.compiler ? resolve(opts.compiler) : contractCompiler(exactRoot);
  const sourceRoots = [
    { role: 'app', cwd: canonicalPath(app.dir) },
    { role: 'exact2', cwd: canonicalPath(exactRoot) },
    ...shaderWatchRoots(app).filter(existsSync).map(cwd => ({ role: 'shaders', cwd: canonicalPath(cwd) })),
  ];
  const repos = new Map();
  const discover = (sourceRoots) => {
    for (const { role, cwd } of sourceRoots) {
      const repo = repoTop(cwd, `source for ${role}`);
      const existing = repos.get(repo);
      if (existing) { existing.roles.add(role); continue; }
      const commit = gitText(repo, ['rev-parse', 'HEAD'], 'git has no HEAD commit to snapshot').trim();
      if (!/^[0-9a-f]{40}$/.test(commit)) refuse(`${repo}: git has no HEAD commit to snapshot`);
      repos.set(repo, { repo, roles: new Set([role]), commit });
      // Source dependencies can themselves contain initialized submodules.
      // Capture their bytes and provenance too; never fetch or silently omit them.
      for (const row of gitText(repo, ['ls-files', '--stage', '-z'], 'could not inventory source submodules').split('\0')) {
        const match = /^160000 [0-9a-f]+ 0\t([\s\S]+)$/.exec(row);
        if (!match) continue;
        const nested = canonicalPath(resolve(repo, match[1]));
        if (!existsSync(nested) || !readdirSync(nested).length) refuse(`${repo}: uninitialized submodule ${match[1]}; run git submodule update --init ${match[1]}`);
        if (repoTop(nested, 'initialized source submodule') !== nested) refuse(`${repo}: uninitialized source submodule ${match[1]}; run git submodule update --init ${match[1]}`);
        sourceRoots.push({ role: 'submodule', cwd: nested });
      }
    }
  };
  discover(sourceRoots);
  const cargo = cargoDependencyRoots(app, exactRoot);
  discover(cargo.repos);
  const sourcePathsByRepo = new Map();
  const excludedPredicatesByRepo = new Map();
  const getSourcePaths = (repo) => {
    let info = sourcePathsByRepo.get(repo);
    if (!info) {
      const commit = repos.get(repo)?.commit;
      const tracked = gitText(repo, ['ls-files', '-z', '--cached'], 'could not inventory tracked source').split('\0').filter(Boolean);
      const head = commit ? gitText(repo, ['ls-tree', '-rz', '--name-only', commit], 'could not inventory committed source').split('\0').filter(Boolean) : [];
      info = { ...sourcePaths(repo, app, exactRoot), tracked, head };
      sourcePathsByRepo.set(repo, info);
    }
    return info;
  };
  const excludedFor = (root) => {
    const canon = canonicalPath(root);
    let repo = [...repos.keys()].filter((r) => inside(r, canon)).sort((a, b) => b.length - a.length)[0];
    if (!repo) {
      if (!existsSync(canon)) return () => false;
      const probe = statSync(canon).isDirectory() ? canon : dirname(canon);
      const top = spawnSync('git', ['rev-parse', '--show-toplevel'], { cwd: probe, encoding: 'utf8' });
      if (top.status !== 0 || !top.stdout.trim()) return () => false;
      repo = canonicalPath(top.stdout.trim());
    }
    let predicate = excludedPredicatesByRepo.get(repo);
    if (!predicate) {
      predicate = makeExcludedPredicate(repo, getSourcePaths(repo));
      excludedPredicatesByRepo.set(repo, predicate);
    }
    return predicate;
  };
  discover(contractPackageRoots(app, exactRoot, compiler, excludedFor));
  const sourceList = [...repos.values()].map((source) => ({ ...source,
    roles: [...source.roles].sort() }));
  const repoRoot = parse(sourceList[0].repo).root;
  const readLiveCapturedLink = (path) => {
    const canonParent = canonicalPath(dirname(path));
    const owner = sourceList.filter((s) => inside(s.repo, canonParent)).sort((a, b) => b.repo.length - a.repo.length)[0];
    if (!owner || excludedFor(owner.repo)(path)) return null;
    return lstatOrNull(path)?.isSymbolicLink() ? readlinkSync(path) : null;
  };
  const preLinks = collectManifestRefs(app, exactRoot, cargo.manifests, (path) => path, excludedFor)
    .flatMap(({ baseDir, relPath }) => traceBridgingLinks(baseDir, relPath, sourceList, readLiveCapturedLink)?.links ?? []);
  const bridgePaths = [...new Set(preLinks.map(({ link }) => link))];
  const bridgeLayout = preLinks
    .flatMap(({ link, target }) => [link, target])
    .filter((path) => parse(path).root === repoRoot);
  const common = commonParent([...sourceList.map((source) => source.repo), ...bridgeLayout]);
  // Keep even the pre-run capture outside every live repository. Cargo walks
  // ancestor directories for configuration, so a stage beneath `target/`
  // would still let a mutable checkout influence the supposedly frozen bake.
  const stable = typeof opts.captureRoot === 'function' ? opts.captureRoot(sourceList) : opts.captureRoot;
  const captureRoot = stable ? stableCaptureRoot(sourceList, stable) : privateCaptureRoot(sourceList);
  const stagedSourceRoot = resolve(captureRoot, 'source');
  mkdirSync(stagedSourceRoot, { recursive: true });
  try {
    const captured = sourceList.map((source) => captureRepository(source, sourceList, captureRoot,
      stagedSourceRoot, common, getSourcePaths(source.repo), bridgePaths));
    const capturedRefs = collectManifestRefs(app, exactRoot, cargo.manifests,
      (path) => (inside(common, path) ? resolve(stagedSourceRoot, relative(common, path)) : null));
    const stagedLinks = stageBridgingLinks(capturedRefs, sourceList, common, stagedSourceRoot);
    const stagedRepos = sourceList.map((source) => resolve(stagedSourceRoot, relative(common, source.repo)));
    for (const { repo, symlinks, linksThroughBridges } of captured) {
      const stagedRepo = resolve(stagedSourceRoot, relative(common, repo));
      for (const name of symlinks) {
        assertStagedSymlink(stagedSourceRoot, stagedRepos, repo, stagedRepo, name, linksThroughBridges.has(name));
      }
    }
    // At a stable path, staged files keep their live mtimes: Cargo's mtime
    // checks (rerun-if-changed) then see only real edits between runs.
    if (stable) for (const source of sourceList) keepLiveMtimes(source.repo, resolve(stagedSourceRoot, relative(common, source.repo)));
    const changes = captured.flatMap((source) => source.changes.map((change) => `${source.roles.join('+')} ${change}`));
    if (changes.length && !opts.dirty) refuse(`the source ${captured.length === 1 ? 'repository this bake reads has' : 'repositories this bake reads have'} uncommitted or ignored source files:\n  ${changes.join('\n  ')}\ncommit them, or pass --dirty to publish those captured bytes (the table says so loudly)`);
    const sourceLines = captured.map((source) =>
      `${source.roles.join('+')} ${source.commit} ${source.workingSha256} ${JSON.stringify(unixPath(relative(common, source.repo)))}`);
    const linkLines = stagedLinks.map(({ link, target }) => `link ${JSON.stringify(link)} ${JSON.stringify(target)}`);
    const id = captured.length === 1 && changes.length === 0 && linkLines.length === 0 ? captured[0].commit
      : sha256(Buffer.from(`exact2 source snapshot v3\n${[...sourceLines, ...linkLines].join('\n')}\n`)).slice(0, 40);
    if (opts.snapshot && !id.startsWith(opts.snapshot.toLowerCase())) refuse(`the source snapshot is ${id}, not --snapshot ${opts.snapshot}: the dry run and its --yes must name the same complete source set (LLP 1030.000 D3)`);
    const sources = captured.map(({ repo, roles, commit, workingSha256, changes: sourceChanges }) => ({ repo, roles, commit, workingSha256, changes: sourceChanges }));
    const snapshot = { id, commit: sources[0].commit, dirty: changes.length > 0, changes, repo: sources[0].repo, sources };
    snapshotCaptures.set(snapshot, { sources: captured, common, captureRoot, stagedSourceRoot, compiler, stable: !!stable,
      compilerTarget: resolve(exactRoot, process.env.CARGO_TARGET_DIR ?? 'target'),
      appDir: canonicalPath(app.dir), appWorkspace: canonicalPath(app.workspace ?? app.dir), exactRoot: canonicalPath(exactRoot) });
    return snapshot;
  } catch (error) {
    removePrivateTree(captureRoot);
    throw error;
  }
}

/** The per-machine cache root for warm deploys when the caller sets no external `CARGO_TARGET_DIR`.
 * Lives under `~/.cache/exact/deploy` (or `$XDG_CACHE_HOME/exact/deploy`), outside every live repository
 * so Cargo never walks into a mutable checkout's configuration. The lock needs the real path.
 * Return null if either path is inside a live repository. */
export function defaultDeployCache(liveDirs, env = process.env) {
  const base = env.XDG_CACHE_HOME && isAbsolute(env.XDG_CACHE_HOME)
    ? env.XDG_CACHE_HOME
    : resolve(env.HOME ?? homedir(), '.cache');
  const candidate = resolve(base, 'exact/deploy');
  const cache = canonicalPath(candidate);
  const liveRepos = [...new Set(liveDirs.map((dir) => repoTop(dir)))];
  if (liveRepos.some((repo) => inside(repo, candidate) || inside(repo, cache))) return null;
  return cache;
}

function commonParent(paths) {
  let common = dirname(paths[0]);
  while (!paths.every((path) => inside(common, path))) {
    const parent = dirname(common);
    if (parent === common) refuse(`source repositories on unrelated filesystem roots cannot share one materialized bake: ${paths.join(', ')}`);
    common = parent;
  }
  return common;
}

/** Allocate a private capture that is proved not to sit beneath any mutable
 * source checkout. TMPDIR is caller-controlled and commonly points at a
 * project-local target directory, so it is only a candidate, never trust. */
function privateCaptureRoot(sources) {
  let problem = '';
  for (const base of [...new Set([tmpdir(), resolve(sep, 'tmp')])]) {
    let candidate;
    try { candidate = canonicalPath(mkdtempSync(resolve(base, 'exact-source-capture-'))); }
    catch (error) { problem = `${base}: ${error.message}`; continue; }
    if (!sources.some((source) => inside(source.repo, candidate))) return candidate;
    problem = `${candidate} is inside a captured source repository`;
    rmSync(candidate, { recursive: true, force: true });
  }
  refuse(`could not allocate a source capture outside the live repositories${problem ? `: ${problem}` : ''}`);
}

/** A caller-chosen capture root at a stable path (warm diagnostics keep Cargo's
 * path-keyed cache valid across runs), under the same rule as a private one:
 * never beneath a captured source repository. Emptied and recreated. */
function stableCaptureRoot(sources, at) {
  if (existsSync(at)) removePrivateTree(at);
  mkdirSync(at, { recursive: true });
  const root = canonicalPath(at);
  if (sources.some((source) => inside(source.repo, root))) {
    removePrivateTree(root);
    refuse(`${root} is inside a captured source repository`);
  }
  return root;
}

/** Directories too, each after its entries: Cargo's scan of a watched
 * directory (`rerun-if-changed=shaders`) reads the directories' own mtimes.
 * `written`: the staged files were generated, so one keeps the live time only with the live bytes.
 * `liveMtimes`: when `written` is true and the live tree has no copy of a generated file (for instance
 * `Cargo.lock` or generated shell crates when a `deploy` runs before any dev build), reuse the previous
 * warm run's mtime when the bytes are unchanged, or stamp a deterministic mtime derived from the live
 * workspace's newest input so Cargo's fingerprint stays valid across warm deploys. */
function keepLiveMtimes(repo, staged, written = false, priorMtimes = null) {
  if (!existsSync(staged)) return;
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isDirectory() && !entry.isFile()) continue;
      const path = resolve(dir, entry.name);
      if (entry.isDirectory()) walk(path);
      const rel = unixPath(relative(staged, path));
      let stamped = false;
      try {
        const from = resolve(repo, rel), live = statSync(from);
        if (entry.isDirectory() ? live.isDirectory() : live.isFile() && (!written || readFileSync(from).equals(readFileSync(path)))) {
          utimesSync(path, live.atime, live.mtime);
          stamped = true;
        }
      } catch { /* staged only */ }
      if (!stamped && written && priorMtimes && entry.isFile()) {
        const prev = priorMtimes.get(rel);
        if (prev && sha256(readFileSync(path)) === prev.sha256) {
          utimesSync(path, prev.mtime, prev.mtime);
          stamped = true;
        }
      }
      // Round newly generated files' mtime to whole milliseconds so the sidecar's
      // integer ms value matches Cargo's exact mtime check on subsequent warm runs.
      if (!stamped && written && entry.isFile()) {
        const ms = Math.trunc(statSync(path).mtimeMs);
        utimesSync(path, ms / 1000, ms / 1000);
      }
    }
  };
  walk(staged);
}

/** Snapshot `{ rel -> { sha256, mtime } }` of every regular file under `dir` so a warm re-capture can
 * restore the prior mtime of any generated file whose bytes did not change even when no live copy matches. */
function recordTreeMtimes(dir) {
  const out = new Map();
  if (!existsSync(dir)) return out;
  const walk = (at) => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const path = resolve(at, entry.name);
      if (entry.isDirectory()) { walk(path); continue; }
      if (!entry.isFile()) continue;
      try {
        const st = statSync(path);
        out.set(unixPath(relative(dir, path)), { sha256: sha256(readFileSync(path)), mtime: st.mtime });
      } catch { /* vanished */ }
    }
  };
  walk(dir);
  return out;
}

/** Read and write the sidecar mtime record kept beside a stable capture root (`<captureRoot>.mtimes.json`)
 * so `disposeSnapshot` can still remove `captureRoot` while preserving generated-file mtimes across warm runs. */
function mtimeSidecarPath(captureRoot) { return `${captureRoot}.mtimes.json`; }

function loadPriorMtimes(captureRoot) {
  const path = mtimeSidecarPath(captureRoot);
  if (!existsSync(path)) return new Map();
  try {
    const raw = JSON.parse(readFileSync(path, 'utf8'));
    if (!raw || typeof raw !== 'object') return new Map();
    const out = new Map();
    for (const [scope, entries] of Object.entries(raw)) {
      if (!entries || typeof entries !== 'object') continue;
      const map = new Map();
      for (const [rel, rec] of Object.entries(entries)) {
        if (typeof rec?.sha256 === 'string' && typeof rec?.mtimeMs === 'number') {
          map.set(rel, { sha256: rec.sha256, mtime: new Date(rec.mtimeMs) });
        }
      }
      out.set(scope, map);
    }
    return out;
  } catch { return new Map(); }
}

function savePriorMtimes(captureRoot, scopes) {
  const path = mtimeSidecarPath(captureRoot);
  const data = {};
  for (const [scope, dir] of scopes) {
    const entries = {};
    for (const [rel, { sha256: digest, mtime }] of recordTreeMtimes(dir)) {
      entries[rel] = { sha256: digest, mtimeMs: mtime.getTime() };
    }
    data[scope] = entries;
  }
  try { writeFileSync(path, `${JSON.stringify(data)}\n`); } catch { /* best-effort cache */ }
}

/** Keep Git discovery and compiler paths inside the private snapshot boundary;
 * shipping bakes ignore a proof profile inherited from the caller's shell. */
export function sealedSourceEnv(sourceRoot, extra = {}) {
  const env = { ...process.env, ...extra, EXACT_GAME_PROOF_PROFILE: 'release', EXACT_SOURCE_ROOT: sourceRoot };
  // A selected variant names the live app's directory; the captured process resolves the captured one.
  delete env.EXACT_VARIANT_APP;
  for (const name of ['GIT_DIR', 'GIT_WORK_TREE', 'GIT_COMMON_DIR', 'GIT_INDEX_FILE',
    'GIT_OBJECT_DIRECTORY', 'GIT_ALTERNATE_OBJECT_DIRECTORIES']) delete env[name];
  env.GIT_CEILING_DIRECTORIES = sourceRoot;
  env.GIT_DISCOVERY_ACROSS_FILESYSTEM = '0';
  return env;
}

/** Prove Cargo will consume only the captured tree. Cargo canonicalizes path
 * dependencies in its own graph, so this catches absolute paths and symlink
 * aliases that would otherwise lead a staged build back into a live checkout. */
function assertMaterializedCargoClosure(workspaces, sourceRoot, target, app) {
  const capturedRoot = canonicalPath(sourceRoot);
  for (const workspace of [...new Set(workspaces)]) {
    if (!existsSync(resolve(workspace, 'Cargo.toml'))) continue;
    const result = spawnSync('cargo', ['metadata', '--format-version', '1', ...cargoReproducibilityFlags(app, workspace)], {
      cwd: workspace, env: sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: target }), encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
    });
    if (result.status !== 0) refuse(`${workspace}: materialized Cargo graph does not resolve: ${result.stderr.trim()}`);
    let metadata;
    try { metadata = JSON.parse(result.stdout); }
    catch (error) { refuse(`${workspace}: materialized cargo metadata was not JSON: ${error.message}`); }
    for (const pkg of metadata.packages ?? []) {
      if (pkg.source !== null) continue;
      const inputs = [['manifest', pkg.manifest_path],
        ...(pkg.targets ?? []).map((target) => [`target ${target.name ?? '(unnamed)'}`, target.src_path])];
      for (const [kind, input] of inputs) {
        if (typeof input !== 'string') refuse(`${workspace}: materialized Cargo package ${pkg.name ?? '(unnamed)'} has no ${kind} path`);
        const path = canonicalPath(input);
        if (!inside(capturedRoot, path)) {
          refuse(`${workspace}: materialized Cargo package ${pkg.name ?? '(unnamed)'} ${kind} resolves outside the captured source root at ${path}`);
        }
      }
    }
  }
}

/** Bind the already-materialized capture to this run. Source stays in its
 * private temporary root so Cargo cannot discover live ancestor config.
 * `cache` is the Cargo target a deploy into an explicit target builds in. */
export function materializeSnapshot(snapshot, run, app, cache = null) {
  const capture = snapshotCaptures.get(snapshot);
  if (!capture) refuse('the source snapshot was not captured by this deploy process and cannot be materialized');
  const sourceRoot = capture.stagedSourceRoot;
  // An invalid gitfile is a hard discovery boundary for a child that clears
  // the Git ceiling; an empty .git directory is skipped when an outer repo exists.
  writeFileSync(resolve(sourceRoot, '.git'), 'exact deploy source boundary\n', { flag: 'wx' });
  const destinations = new Map();
  for (const source of capture.sources) {
    const destination = resolve(sourceRoot, relative(capture.common, source.repo));
    if (!inside(sourceRoot, destination)) refuse(`source repository ${source.repo} cannot be placed under the private run`);
    destinations.set(source.repo, destination);
  }
  const stagedPath = (path) => {
    const source = capture.sources.filter((candidate) => inside(candidate.repo, path)).sort((a, b) => b.repo.length - a.repo.length)[0];
    if (!source) refuse(`${path} is not in the captured source repositories`);
    return resolve(destinations.get(source.repo), relative(source.repo, path));
  };
  const dir = stagedPath(capture.appDir);
  const workspace = stagedPath(capture.appWorkspace);
  const exactRoot = stagedPath(capture.exactRoot);
  // An explicitly supplied Cargo target is already the caller's chosen
  // isolation boundary (a diagnostic's throwaway checkout builds in its
  // own). Otherwise keep absolute source paths out of the live target by
  // giving this materialized generation its own cache.
  const target = cache ?? (process.env.CARGO_TARGET_DIR ? canonicalPath(process.env.CARGO_TARGET_DIR) : resolve(run, 'cargo-target'));
  // node_modules is an output, never captured: a TypeScript app's bake runs Rolldown from it, ships SQLite WASM out of it,
  // and a module package's crate is under it (LLP 1133.001 D9). Install exactly what the captured bun.lock pins, from
  // Bun's cache, into the captured tree, before the Cargo closure is asserted.
  const packageRoots = discoverPackageRoots([exactRoot, workspace, dir]).map(({ readRoot }) => readRoot);
  const checkInstalledPackages = [];
  for (const root of packageRoots) {
    // A preceding install can supply a local archive that this root uses.
    checkInstalledPackages.push(capturedPackageCheck(root, sourceRoot));
    if (!existsSync(resolve(root, 'package.json')) || !existsSync(resolve(root, 'bun.lock'))) continue;
    const installed = spawnSync(process.execPath, ['install', '--frozen-lockfile', '--prefer-offline'], {
      cwd: root, env: sealedSourceEnv(sourceRoot), stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8' });
    if (installed.status !== 0) refuse(`${root}: bun install --frozen-lockfile failed in the captured source: ${(installed.stderr || installed.stdout || installed.error?.message || '').trim()}`);
  }
  for (const check of checkInstalledPackages) check();
  // Read after the install: a package declares its GPU module in node_modules.
  const manifest = readManifest(dir, app.name);
  const packageGpu = gpuModules(manifest).filter(module => module.package).map(module => packageGpuDir({ dir }, module));
  const workspaces = [...(app.generated ? [workspace, gpuShellsDir(dir)] : []), ...packageGpu];
  // A generated workspace is an output, so the capture holds none. The captured checkout writes it, as the
  // publisher run from it will: its paths lead to that checkout, and the closure asserted next is the bake's.
  const inCapture = (script, call, failure) => {
    const code = `import * as captured from ${JSON.stringify(pathToFileURL(resolve(exactRoot, script)).href)};
      try { captured.${call}; } catch (error) { console.error(error.message); process.exit(1); }`;
    const child = spawnSync(process.execPath, ['--eval', code], {
      cwd: exactRoot, env: sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: target }), encoding: 'utf8',
    });
    if (child.status !== 0) refuse(`${failure} in the captured source: ${(child.stderr || child.error?.message || '').trim()}`);
  };
  if (app.generated) inCapture('scripts/app-shells.mjs', `settleShells(${JSON.stringify(dir)}, undefined, ${JSON.stringify(app.name)})`, `${workspace}: could not generate the app's workspace`);
  if (packageGpu.length) inCapture('scripts/app-shells.mjs', `settlePackageGpu(${JSON.stringify(dir)}, ${JSON.stringify(app.name)})`, `${dir}: could not generate the app's package GPU workspaces`);
  // The closure check passes over a directory with no manifest, so a package workspace the capture did not write is refused.
  for (const made of packageGpu) if (!existsSync(resolve(made, 'Cargo.toml'))) refuse(`${made}: the captured source generated no package GPU workspace there`);
  // At a stable path, a file written with the live workspace's bytes keeps its time, as a captured file does.
  // Files generated only in the capture (for example `.exact/shells/Cargo.toml` whose path points into the
  // capture checkout, or `Cargo.lock` when no dev build ran yet) keep their prior warm-capture mtime when
  // their bytes are unchanged so Cargo's fingerprint cache stays valid across warm deploys.
  if (capture.stable) {
    const prior = loadPriorMtimes(capture.captureRoot);
    const scopes = [];
    for (const made of workspaces) {
      const scope = unixPath(relative(dir, made));
      keepLiveMtimes(resolve(capture.appDir, scope), made, true, prior.get(scope) ?? null);
      scopes.push([scope, made]);
    }
    if (app.generated) {
      const beside = generatedBesideApp(dir);
      const priorBeside = prior.get('__beside__') ?? null;
      const besideEntries = {};
      for (const path of beside) {
        const rel = unixPath(relative(dir, path));
        let stamped = false;
        try {
          const from = resolve(capture.appDir, rel), live = statSync(from);
          if (live.isFile() && readFileSync(from).equals(readFileSync(path))) {
            utimesSync(path, live.atime, live.mtime);
            stamped = true;
          }
        } catch { /* staged only */ }
        const digest = sha256(readFileSync(path));
        if (!stamped && priorBeside) {
          const prev = priorBeside.get(rel);
          if (prev && prev.sha256 === digest) { utimesSync(path, prev.mtime, prev.mtime); stamped = true; }
        }
        if (!stamped) {
          const ms = Math.trunc(statSync(path).mtimeMs);
          utimesSync(path, ms / 1000, ms / 1000);
        }
        besideEntries[rel] = { sha256: digest, mtimeMs: Math.trunc(statSync(path).mtimeMs) };
      }
      if (Object.keys(besideEntries).length) {
        const existing = loadPriorMtimes(capture.captureRoot);
        const data = {};
        for (const [scope, map] of existing) {
          data[scope] = Object.fromEntries([...map.entries()].map(([k, v]) => [k, { sha256: v.sha256, mtimeMs: v.mtime.getTime() }]));
        }
        for (const [scope, made] of scopes) {
          data[scope] = Object.fromEntries([...recordTreeMtimes(made).entries()].map(([k, v]) => [k, { sha256: v.sha256, mtimeMs: v.mtime.getTime() }]));
        }
        data.__beside__ = besideEntries;
        try { writeFileSync(mtimeSidecarPath(capture.captureRoot), `${JSON.stringify(data)}\n`); } catch { /* best-effort cache */ }
      } else if (scopes.length) {
        savePriorMtimes(capture.captureRoot, scopes);
      }
    } else if (scopes.length) {
      savePriorMtimes(capture.captureRoot, scopes);
    }
  }
  // A game's workspace is one too, written after the install because its graph can name a module package's crate.
  // Preparing it leaves the lock the bake reads: the game's captured lock, or its subset of the captured SDK lock.
  if (manifest.game) inCapture('game/app/shells.mjs', `prepareGame(${JSON.stringify(dir)}, ${JSON.stringify(manifest.game)})`, `${dir}: could not prepare the game's workspace`);
  assertMaterializedCargoClosure([workspace, ...workspaces, exactRoot], sourceRoot, target, { workspace, manifest });
  // Every Contract file the bake will read is in the captured tree: an
  // installed library that still leads outside it is live bytes (LLP 1091 D10).
  assertCapturedContractSources(contractSources(dir, exactRoot, sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: capture.compilerTarget }), capture.compiler), sourceRoot);
  return {
    exactRoot, sourceRoot,
    // What the captured checkout wrote into the capture, which is no more source there than in the live tree.
    generated: [...workspaces, ...(app.generated ? generatedBesideApp(dir) : [])],
    // Identity and policy are deliberately not copied from the launcher's
    // already-loaded module graph. The captured deploy process resolves them.
    app: { name: app.name, dir, workspace, target,
      crate: (kind) => `${app.name}-${kind}` },
  };
}

/** Release only the private capture owned by this process's snapshot. */
export function disposeSnapshot(snapshot) {
  const capture = snapshotCaptures.get(snapshot);
  if (!capture) return;
  removePrivateTree(capture.captureRoot);
  snapshotCaptures.delete(snapshot);
}

/** A private bake directory independent of the correlation id. Explicitly
 * reusing `--release` can never make one process remove another's stage. */
export function deployRun(target, release) {
  const root = resolve(target, 'deploy');
  mkdirSync(root, { recursive: true });
  return mkdtempSync(resolve(root, `${release}-`));
}
