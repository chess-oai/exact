// An app's `file:` dependencies, as its builds read them (#115). Bun installs a `file:` package inside the app's
// directory as a copy of the package's directory (on Linux, a hard link to each file), and one outside it as a directory
// of links to each of its files. Any of these is the package as it was at the last `bun install`: an edit to a copy, a
// hard-linked file replaced by a new one, a file added and a file removed are not what `node_modules` holds until the
// next one. Every reader of a package (the bake's resolver, Rolldown, the Swift, Kotlin and Rust builds) reads
// `node_modules`, so before a build reads it, this makes it what the declared directories hold now, by Bun's own
// install: the one that decides what an install is.
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, readdirSync, readFileSync, readlinkSync, realpathSync, rmSync, statSync, utimesSync } from 'node:fs';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { installLock, withInstallLock } from './filesystem.mjs';

// Not a package's sources: its own installs, and its repository. Bun copies both; no build reads either from it.
// Top-level `test/` is skipped unless referenced by the package's manifests, reached via a symlink outside `test/`,
// or recorded among the app's TypeScript/resolution inputs (including absent declaration probes).
const NOT_SOURCE = new Set(['node_modules', '.git']);
const KINDS = ['dependencies', 'devDependencies', 'optionalDependencies'];
const TARBALL = /\.(tgz|tar|tar\.gz)$/;
const MANIFEST_ENTRY_FIELDS = ['main', 'module', 'browser', 'types', 'typings', 'bin', 'exports', 'imports'];
const ENTRY_EXTS = ['', '.d.ts', '.d.mts', '.d.cts', '.ts', '.tsx', '.mts', '.cts', '.js', '.jsx', '.mjs', '.cjs'];

const toSlash = path => path.split(sep).join('/');
const canonical = path => { try { return realpathSync(path); } catch { return resolve(path); } };

function underRel(root, target) {
  const rel = relative(root, target);
  if (!rel || rel === '..' || rel.startsWith('..' + sep) || rel.startsWith('/')) return null;
  return toSlash(rel);
}

function walkStrings(value, visit) {
  if (typeof value === 'string') visit(value);
  else if (Array.isArray(value)) for (const item of value) walkStrings(item, visit);
  else if (value && typeof value === 'object') for (const item of Object.values(value)) walkStrings(item, visit);
}

/** Paths under `<source>/test/` that remain build inputs for `dependency` (and `appDir`'s last recorded build). */
function keptTestInputs({ source, installed }, appDir = null) {
  const paths = new Set(), prefixes = new Set();
  const realSource = canonical(source), realInstalled = installed ? canonical(installed) : null;
  const bases = [...new Set([resolve(source), realSource, ...(installed ? [resolve(installed), realInstalled] : [])])];
  const addAncestors = rel => {
    for (let dir = dirname(rel); dir === 'test' || dir.startsWith('test/'); dir = dirname(dir)) {
      paths.add(`${dir}/package.json`);
    }
  };
  const addPath = (rel, isDir = false) => {
    rel = rel.replace(/^\.\//, '').replace(/\/+$/, '');
    if (rel !== 'test' && !rel.startsWith('test/')) return;
    if (isDir || rel === 'test') prefixes.add(rel);
    else paths.add(rel);
    addAncestors(isDir ? `${rel}/_` : rel);
  };
  const addManifestTarget = raw => {
    if (typeof raw !== 'string' || !raw || raw.startsWith('#')) return;
    const cleaned = raw.replace(/^\.\//, '');
    if (cleaned.includes('*')) {
      const prefix = cleaned.slice(0, cleaned.indexOf('*')).replace(/\/+$/, '');
      if (prefix === 'test' || prefix.startsWith('test/')) addPath(prefix, true);
      return;
    }
    const resolved = resolve(source, raw), rel = underRel(resolve(source), resolved);
    if (!rel || (rel !== 'test' && !rel.startsWith('test/'))) return;
    let isDir = false;
    try { isDir = statSync(resolved).isDirectory(); } catch { /* absent target stays watched */ }
    addPath(rel, isDir);
    if (!isDir && !/\.[cm]?[jt]sx?$|(?:\.d\.[cm]?ts|\.json)$/.test(rel)) {
      for (const ext of ENTRY_EXTS) if (ext) addPath(rel + ext);
      for (const ext of ENTRY_EXTS) if (ext) addPath(`${rel}/index${ext}`);
    }
  };
  try {
    const pkg = JSON.parse(readFileSync(join(source, 'package.json'), 'utf8'));
    for (const field of MANIFEST_ENTRY_FIELDS) walkStrings(pkg?.[field], addManifestTarget);
  } catch { /* unreadable manifest */ }
  try {
    const exact = JSON.parse(readFileSync(join(source, 'exact.json'), 'utf8'));
    walkStrings(exact, addManifestTarget);
  } catch { /* no exact.json */ }
  const scanLinks = (at = '') => {
    let entries;
    try { entries = readdirSync(join(source, at)); } catch { return; }
    for (const name of entries) {
      if (!at && (NOT_SOURCE.has(name) || name === 'test')) continue;
      const rel = at ? `${at}/${name}` : name, full = join(source, rel);
      let lst; try { lst = lstatSync(full); } catch { continue; }
      if (lst.isSymbolicLink()) {
        try {
          const target = realpathSync(full), targetRel = underRel(realSource, target);
          if (targetRel && (targetRel === 'test' || targetRel.startsWith('test/'))) addPath(targetRel, statSync(target).isDirectory());
        } catch { /* dangling link */ }
      } else if (lst.isDirectory()) scanLinks(rel);
    }
  };
  scanLinks();
  if (appDir) {
    try {
      const inputs = JSON.parse(readFileSync(resolve(appDir, '.exact/typescript-inputs.json'), 'utf8'));
      const recorded = [
        ...(inputs?.modules ?? []).map(([, p]) => p),
        ...(inputs?.types ?? []).map(([, p]) => p),
        ...(inputs?.resolution ?? []).map(([, p]) => p),
        ...(inputs?.reads ?? []).map(entry => entry?.path),
      ].filter(p => typeof p === 'string');
      for (const recordedPath of recorded) {
        const candidates = [resolve(recordedPath), canonical(recordedPath)];
        for (const base of bases) for (const candidate of candidates) {
          const rel = underRel(base, candidate);
          if (rel && (rel === 'test' || rel.startsWith('test/'))) addPath(rel);
        }
      }
    } catch { /* no recorded inputs yet */ }
  }
  const has = rel => {
    rel = toSlash(rel);
    if (paths.has(rel)) return true;
    for (const prefix of prefixes) if (rel === prefix || rel.startsWith(`${prefix}/`)) return true;
    return false;
  };
  const descend = dirRel => {
    dirRel = toSlash(dirRel);
    if (prefixes.has(dirRel)) return true;
    const prefix = `${dirRel}/`;
    for (const kept of paths) if (kept.startsWith(prefix)) return true;
    for (const kept of prefixes) if (kept.startsWith(prefix) || dirRel.startsWith(`${kept}/`)) return true;
    return false;
  };
  return { has, descend };
}

/** The `file:` dependencies of the `package.json` nearest above `appDir` that are installed: each one's name, the
 * declared directory (`source`), where it is installed (`installed`: the nearest `node_modules/<name>` above
 * `appDir`, as the resolver and `directDependencies` find it, so a workspace's hoisted install counts), the directory
 * whose `node_modules` holds it (`modules`), and the directory Bun installs from (`root`, the `package.json`'s). */
export function fileDependencies(appDir) {
  let root = null;
  for (let dir = resolve(appDir); ; dir = dirname(dir)) {
    if (existsSync(join(dir, 'package.json'))) { root = dir; break; }
    if (dirname(dir) === dir) return [];
  }
  let manifest;
  try { manifest = Bun.JSONC.parse(readFileSync(join(root, 'package.json'), 'utf8')); } catch { return []; }
  const located = (name) => {
    for (let dir = resolve(appDir); ; dir = dirname(dir)) {
      if (existsSync(join(dir, 'node_modules', name, 'package.json'))) return dir;
      if (dirname(dir) === dir) return null;
    }
  };
  const out = [];
  for (const kind of KINDS) for (const [name, spec] of Object.entries(manifest?.[kind] ?? {})) {
    if (typeof spec !== 'string' || !spec.startsWith('file:')) continue;
    // A tarball (`bun pm pack`'s, as a registry carries a package) is a snapshot its install already holds whole; only
    // a directory can change under its install. npm and Bun tell one by its extension.
    if (TARBALL.test(spec)) continue;
    // One not installed is the resolver's to report, with the command that installs it.
    const modules = located(name);
    if (!modules) continue;
    out.push({ name, spec, source: resolve(root, spec.slice('file:'.length)), installed: join(modules, 'node_modules', name), modules, root, appDir: resolve(appDir) });
  }
  return out;
}

/** Where an edit to a path inside an installed `file:` package is made: a function from that path to the same path
 * under the declared directory, or to null for a path in no such install. An install outside the app is links to the
 * declared files (above), so a watcher of the install never sees an edit to them. */
export function declaredSources(appDir) {
  const installs = fileDependencies(appDir).flatMap(({ installed, source }) => {
    let real;
    try { real = realpathSync(installed); } catch { return []; }
    return [...new Set([installed, real])].map(at => ({ at, source }));
  });
  return (path) => {
    const found = installs.find(({ at }) => path === at || path.startsWith(at + sep));
    return found ? join(found.source, relative(found.at, path)) : null;
  };
}

const isDirectory = (path) => { try { return statSync(path).isDirectory(); } catch { return false; } };

/** Every file under `dir` but the package's own installs, repository and unreferenced `test/`, as paths relative to
 * it, in name order in each directory. A link is followed; one that leads nowhere is not a file of a source, and is
 * one of an install (`dangling`), where it is the link to a file removed since. */
function files(dir, dangling = false, at = '', keptTests = null) {
  const out = [];
  let entries;
  try { entries = readdirSync(join(dir, at)).sort(); } catch { return out; }
  for (const name of entries) {
    if (!at && NOT_SOURCE.has(name)) continue;
    const path = at ? join(at, name) : name;
    const inTest = (!at && name === 'test') || path.startsWith(`test${sep}`);
    let stat;
    try { stat = statSync(join(dir, path)); } catch {
      if (dangling && (!inTest || keptTests?.has(path))) out.push(path);
      continue;
    }
    if (stat.isDirectory()) {
      if (inTest && !keptTests?.descend(path)) continue;
      out.push(...files(dir, dangling, path, keptTests));
    } else if (stat.isFile()) {
      if (inTest && !keptTests?.has(path)) continue;
      out.push(path);
    }
  }
  return out;
}

/** Predicate matching unreferenced files inside a local `file:` package's top-level `test/` directory (for `notBuildInput`). */
export function ignoredPackageTest(appDir) {
  const dir = canonical(appDir);
  const local = fileDependencies(appDir)
    .map(dep => ({ source: canonical(dep.source), dep }))
    .filter(({ source }) => underRel(dir, source) !== null && isDirectory(source))
    .map(({ source, dep }) => ({ source, kept: keptTestInputs(dep, appDir) }));
  if (!local.length) return () => false;
  return path => {
    const target = canonical(path);
    for (const { source, kept } of local) {
      const rel = underRel(source, target);
      if (rel && (rel === 'test' || rel.startsWith('test/'))) return !kept.has(rel);
    }
    return false;
  };
}

/** Each file whose install differs from its declared directory's, as `[path, what]` with `/` in the path: one not
 * installed, one that differs, one installed but gone from the source. A link that leads to the source file is that
 * file; a copy with the source's size and modification time (Bun's copy keeps both) is taken as the same; any other
 * is compared byte for byte. */
export function installDifferences(dependency, appDir = dependency.appDir ?? null) {
  const { source, installed } = dependency;
  const kept = keptTestInputs(dependency, appDir);
  const want = files(source, false, '', kept), have = new Set(files(installed, true, '', kept)), out = [];
  for (const path of want) {
    if (!have.has(path)) { out.push([path, 'is not installed']); continue; }
    have.delete(path);
    const from = join(source, path), to = join(installed, path);
    try {
      const fromLink = lstatSync(from).isSymbolicLink(), toLink = lstatSync(to).isSymbolicLink();
      if (toLink && realpathSync(to) === realpathSync(from)) continue;
      if (fromLink && toLink && readlinkSync(from) !== readlinkSync(to)) { out.push([path, 'differs']); continue; }
      const a = statSync(from), b = statSync(to);
      if (a.size === b.size && ((!fromLink && a.mtimeMs === b.mtimeMs) || readFileSync(from).equals(readFileSync(to)))) continue;
      out.push([path, 'differs']);
    } catch { out.push([path, 'cannot be read']); }
  }
  for (const path of have) out.push([path, 'is installed but no longer in the source']);
  return out.map(([path, what]) => [path.split(sep).join('/'), what]);
}

/** The first of `installDifferences`, as a sentence, or null when there is none. */
export const installDifference = (dependency) => installDifferences(dependency).map(([path, what]) => `${path} ${what}`)[0] ?? null;

/** Makes each installed `file:` dependency of the app at `appDir` what its declared directory holds, with
 * `bun install --frozen-lockfile` where it is installed (or where the app's `package.json` is) when one differs,
 * and refuses, naming the file and the remedy, when that install fails or a declared directory is gone. Each copied
 * file the install rewrote is then dated now: Bun's copy keeps the source's time, which can be older than a build that read the old copy, and Cargo and the other builds that
 * judge a file by its time would keep that build's output. A package that still differs after the install is what
 * Bun installs, which no install by hand would change, so it is said and the build goes on. One process installs at
 * a time (`withInstallLock`); `install` is the install a test stands in for. */
/** Warns when any `@exact/*` `file:` dependency points into a different Exact checkout than the active one (LLP 1156.008.000 D10.10). */
export function mixedCheckoutWarnings(dependencies, activeRoot = resolve(import.meta.dir, '..')) {
  let active;
  try { active = realpathSync(activeRoot); } catch { active = resolve(activeRoot); }
  const out = [];
  for (const { name, source } of dependencies) {
    if (!name.startsWith('@exact/')) continue;
    let real;
    try { real = realpathSync(source); } catch { continue; }
    for (let dir = dirname(real); ; dir = dirname(dir)) {
      if (basename(dir) === 'packages' && existsSync(join(dirname(dir), 'scripts', 'exact.mjs'))) {
        const checkout = dirname(dir);
        if (checkout !== active) out.push(`warning: ${name} points to a different Exact checkout (${checkout}) than the active one (${active}); run \`bun exact.mjs update\` or repoint package.json to match`);
        break;
      }
      if (dirname(dir) === dir) break;
    }
  }
  return out;
}

export function installedFileDependencies(appDir, { install = (root) => spawnSync(process.execPath, ['install', '--frozen-lockfile'], { cwd: root, stdio: ['ignore', 2, 2] }).status === 0 } = {}) {
  const dependencies = fileDependencies(appDir);
  // A declared directory that is gone (removed, renamed) leaves its last install in node_modules, which every reader
  // would go on reading: no install mends that, so the build stops.
  const gone = dependencies.filter(({ source }) => !isDirectory(source));
  if (gone.length) throw new Error(gone.map(({ name, spec, source, installed, root }) => `${name} is ${spec} in ${join(root, 'package.json')}, and ${source} is not a directory, so the build would read the copy at ${installed} as of its last install: restore the directory, or point ${name} at its new place (or remove it) and run bun install`).join('\n'));
  for (const warning of mixedCheckoutWarnings(dependencies)) console.error(warning);
  const said = (list) => list.map(({ dependency, found: [[path, what], ...more] }) => `${dependency.name} (${dependency.spec}): ${path} ${what}${more.length ? ` and ${more.length} more` : ''}`).join('; ');
  // Installed again where the install is, when a package.json there declares it (an ancestor's install, or the app's
  // own; Bun finds a workspace from a member), else where the app's package.json is.
  const where = ({ modules, root }) => existsSync(join(modules, 'package.json')) ? modules : root;
  for (const dir of new Set(dependencies.map(where))) {
    const group = dependencies.filter((dependency) => where(dependency) === dir);
    const stale = () => group.flatMap((dependency) => { const found = installDifferences(dependency); return found.length ? [{ dependency, found }] : []; });
    if (!stale().length) continue;
    withInstallLock(installLock(dir), () => {
      const before = stale();
      if (!before.length) return;
      console.error(`${dir}: node_modules holds ${before.length === 1 ? 'a file: package' : 'file: packages'} as of the last bun install (${said(before)}); bun install --frozen-lockfile there`);
      // Each stale install is removed first, so Bun makes it again whole: over one already there it adds and rewrites
      // files but leaves a removed one (Bun 1.4.2's workspace store). Only what lies inside a node_modules and is not
      // the declared directory itself.
      for (const { dependency: { installed, source } } of before) {
        let real;
        try { real = realpathSync(installed); } catch { continue; }
        const own = realpathSync(source);
        if (real.split(sep).includes('node_modules') && real !== own && !real.startsWith(own + sep)) rmSync(real, { recursive: true, force: true });
      }
      if (!install(dir)) throw new Error(`${dir}: bun install --frozen-lockfile failed (above), so the build would read a file: package as of the last install; run bun install there, then build again`);
      const now = new Date();
      for (const { dependency, found } of before) for (const [path] of found) {
        const to = join(dependency.installed, path);
        try {
          const info = lstatSync(to);
          if (info.isFile()) utimesSync(to, now, now);
          else if (info.isSymbolicLink()) {
            const real = realpathSync(to);
            if (real.split(sep).includes('node_modules') && statSync(real).isFile()) utimesSync(real, now, now);
          }
        } catch { /* removed, as its source was */ }
      }
      const after = stale();
      if (after.length) console.error(`${dir}: after bun install, node_modules still differs from the file: packages package.json names, and the build reads what is installed (${said(after)})`);
    });
  }
}
