// Filesystem path comparisons that hold on Windows. A test against `dir + '/'`
// never matches a path `resolve` made there, whose separator is `\`; these take
// the platform's path module, a parameter so a test can pass `path.win32`.
import nodePath, { basename, delimiter, dirname, isAbsolute, parse, relative, resolve, sep } from 'node:path';
import { accessSync, constants, existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, readlinkSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync, writeSync } from 'node:fs';
import { homedir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { takeLock } from '../host/web/build-lock.mjs';

const CHECKOUT = resolve(fileURLToPath(new URL('..', import.meta.url)));

/** Whether a checkout's node_modules is missing, read by the shim of rolldown, which every build's type check
 * imports (Bun on Windows writes `rolldown.exe`). */
export const modulesMissing = (root = CHECKOUT) => !['rolldown', 'rolldown.exe'].some(bin => existsSync(resolve(root, 'node_modules/.bin', bin)));
/** What a command that needs node_modules says in its place. */
export const modulesRefusal = (root = CHECKOUT) => `exact's node_modules is missing: run \`bun install --frozen-lockfile\` in ${root} (every build's type check imports rolldown from it)`;
let launcher = false;
/** A launcher (`scripts/exact.mjs`, or an app's `exact.mjs` in `scripts/app-cli.mjs`) calls this before it loads the
 * build scripts, so that `scripts/installed.mjs` does not stop its process: `setup` is what installs node_modules,
 * and `scripts/app-cli.mjs` refuses a verb that builds under the verb's name. */
export const launcherRuns = () => { launcher = true; };
export const isLauncher = () => launcher;

/** The launcher a build can name in a diagnostic replay. */
export function contractLauncherEnv(script, env = process.env) {
  const bun = env.EXACT_CONTRACT_BUN ?? (/^bun(?:\.exe)?$/i.test(process.argv0) ? process.argv0 : process.execPath);
  return { EXACT_CONTRACT_SCRIPT: script, EXACT_CONTRACT_BUN: bun };
}

const sameFile = (a, b) => {
  try { return realpathSync(a) === realpathSync(b); } catch { return false; }
};
/** Make a user path absolute, keeping the working directory's spelling only when it reaches the physical target. */
export function namedPath(path) {
  const cwd = process.cwd(), app = process.env.EXACT_APP_SPELLING;
  const base = sameFile(app, cwd) ? app : sameFile(process.env.PWD, cwd) ? process.env.PWD : cwd;
  const physical = resolve(cwd, path), named = resolve(base, path);
  return samePath(named, physical) ? named : physical;
}

let entry;
/** Bun resolves both import.meta.dir and argv[1]. Recover the entry's spelling from the OS,
 * accepting a candidate only when it names that same file. */
function invokedPath(file) {
  if (!sameFile(file, process.argv[1])) return file;
  if (entry !== undefined) return entry;
  entry = file;
  try {
    const command = process.platform === 'linux' ? readFileSync('/proc/self/cmdline', 'utf8')
      : process.platform === 'win32' ? spawnSync('powershell.exe', ['-NoProfile', '-Command', `[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); (Get-CimInstance Win32_Process -Filter 'ProcessId = ${process.pid}').CommandLine`], { encoding: 'utf8' }).stdout
      : spawnSync('ps', ['-ww', '-p', String(process.pid), '-o', 'command='], { encoding: 'utf8' }).stdout;
    entry = commandPath(file, command ?? '', process.argv, process.platform);
  } catch { /* A host without a process-command read keeps Bun's path. */ }
  return entry;
}

/** Find the entry in a platform's process-command representation; arguments cannot redirect it to another file. */
export function commandPath(file, command, argv, platform) {
  let candidates;
  if (platform === 'linux') candidates = command.split('\0');
  else if (platform === 'win32') candidates = [...command.matchAll(/"([^"]*)"|(\S+)/g)].map(m => m[1] ?? m[2]);
  else {
    command = command.replace(/\n$/, '');
    const tail = argv.slice(2).map(arg => ` ${arg}`).join('');
    if (!command.endsWith(tail)) return file;
    command = command.slice(0, command.length - tail.length);
    candidates = [command, ...[...command.matchAll(/ /g)].map(m => command.slice(m.index + 1))];
  }
  return candidates.filter(Boolean).map(namedPath).find(path => sameFile(path, file)) ?? file;
}

/** The checkout's invoked name, or its validated EXACT override, for paths written into apps. */
export function checkoutPath(to) {
  to = resolve(to);
  if (!within(CHECKOUT, to)) return to;
  let root = process.env.EXACT ?? process.env.EXACT2;
  const remembered = process.env.EXACT_CHECKOUT_SPELLING;
  if (!sameFile(root, CHECKOUT) || resolve(root) === CHECKOUT) {
    const main = process.argv[1];
    const invoked = main && within(CHECKOUT, resolve(main))
      ? resolve(invokedPath(main), ...relative(CHECKOUT, resolve(main)).split(sep).map(() => '..')) : CHECKOUT;
    root = sameFile(invoked, CHECKOUT) && invoked !== CHECKOUT ? invoked
      : sameFile(remembered, CHECKOUT) ? remembered : root;
  }
  return sameFile(root, CHECKOUT) ? resolve(namedPath(root), relative(CHECKOUT, to)) : to;
}

function appSpelling(from) {
  const physical = resolvedPath(from), remembered = process.env.EXACT_APP_SPELLING;
  if (remembered && within(resolvedPath(remembered), physical)) return resolve(remembered, relative(resolvedPath(remembered), physical));
  const main = process.argv[1];
  if (main && sameFile(dirname(main), physical)) return dirname(invokedPath(main));
  return namedPath(from);
}

/** Keep validated spellings across Bun's re-exec and child commands. Builds still use fully resolved paths. */
export function preservePaths(app = process.env.EXACT_APP_DIR, checkout) {
  if (app !== undefined) {
    const named = appSpelling(app);
    process.env.EXACT_APP_SPELLING = named;
    const candidate = checkout === undefined ? null : resolve(named, checkout);
    // A restarted launcher receives the physical EXACT alongside the spelling it already captured.
    if (candidate && sameFile(candidate, CHECKOUT) && (candidate !== CHECKOUT || !sameFile(process.env.EXACT_CHECKOUT_SPELLING, CHECKOUT))) {
      process.env.EXACT_CHECKOUT_SPELLING = candidate;
    }
  }
  process.env.EXACT_CHECKOUT_SPELLING = checkoutPath(CHECKOUT);
}

/** Whether `file` is `dir` or under it, both absolute and normalized (as
 * `resolve` returns them). On POSIX a prefix test; on Windows
 * `path.relative`'s, which takes either separator and compares names without
 * case, as NTFS does. */
export function within(dir, file, path = nodePath) {
  if (file === dir) return true;
  if (file.startsWith(dir.endsWith(path.sep) ? dir : dir + path.sep)) return true;
  if (path.sep === '/') return false;
  const child = path.relative(dir, file);
  return child === '' || (!path.isAbsolute(child) && child !== '..' && !child.startsWith('..' + path.sep));
}

/** `path.relative(from, to)` with `/` between its names, the form the name
 * rules (`^assets/`, `app.json`'s paths) are written in. */
export const slashRelative = (from, to, path = nodePath) => path.relative(from, to).split(path.sep).join('/');

/** A Cargo binary's file name: `.exe` on Windows. */
export const EXE = process.platform === 'win32' ? '.exe' : '';

/** Make a path absolute as written, keeping `..` and Windows drive-relative paths. */
export function writtenPath(path) {
  if (isAbsolute(path)) return path;
  const { root } = parse(path);
  const base = resolve(root || '.');
  return base + (base.endsWith(sep) ? '' : sep) + path.slice(root.length);
}

/** `path` as the system reaches it, or null when unreadable. POSIX resolves links part by part (admitting `\` in names). */
export function physicalPath(path) {
  if (!path) return null;
  const written = writtenPath(path), { root } = parse(written);
  if (process.platform === 'win32') try { return realpathSync.native(resolve(written)); } catch { return null; }
  let at = root, hops = 0, steps = 0, wantDir = written.endsWith('/') && written !== '/';
  const queue = written.slice(root.length).split(/\/+/).filter(Boolean).reverse();
  try {
    lstatSync(at);
    while (queue.length) {
      if (++steps > 8192) return null;
      const part = queue.pop();
      if (part === '.') continue;
      if (part === '..') { at = dirname(at); continue; }
      const next = at === '/' ? `/${part}` : `${at}/${part}`, stat = lstatSync(next);
      if (stat.isSymbolicLink()) {
        if (++hops > 40) return null;
        const target = readlinkSync(next);
        if (target.startsWith('/')) at = '/';
        if (!queue.length && target.endsWith('/')) wantDir = true;
        queue.push(...target.split(/\/+/).filter(Boolean).reverse());
      } else if ((queue.length || wantDir) && !stat.isDirectory()) return null;
      else at = next;
    }
    return at;
  } catch { return null; }
}

/** Preserve the caller's LLVM directory before a child starts in another directory. */
export function resolveAppleLLVM(env) {
  const bin = env.EXACT_APPLE_LLVM_BIN;
  if (bin && !isAbsolute(bin)) env.EXACT_APPLE_LLVM_BIN = writtenPath(bin);
}

resolveAppleLLVM(process.env);

/** Resolve through the nearest existing ancestor, including an absent main-worktree app. */
function resolvedPath(path) {
  const absolute = resolve(path);
  let parent = absolute;
  while (!existsSync(parent)) {
    if (dirname(parent) === parent) throw new Error(`Cannot resolve ${path}: no existing ancestor (drive or share unavailable at ${parent})`);
    parent = dirname(parent);
  }
  return resolve(realpathSync(parent), relative(parent, absolute));
}

export const samePath = (a, b) => resolvedPath(a) === resolvedPath(b);

/** The first worktree is main; a separate Git directory may not identify its working tree. */
export function worktreePaths(app) {
  const options = { cwd: app, encoding: 'utf8', env: Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_'))) };
  const git = spawnSync('git', ['rev-parse', '--show-toplevel'], options);
  if (git.status !== 0) return {};
  const top = realpathSync(git.stdout.trim());
  const listed = spawnSync('git', ['worktree', 'list', '--porcelain', '-z'], options);
  const first = listed.status === 0 ? listed.stdout.split('\0')[0] : '';
  const candidate = first.startsWith('worktree ') ? realpathSync(first.slice('worktree '.length)) : top;
  return { top, main: existsSync(resolve(candidate, '.git')) ? candidate : top };
}

function appBoundary(from) {
  let cwd = from, app;
  while (!existsSync(cwd)) cwd = dirname(cwd);
  for (let dir = cwd; ; dir = dirname(dir)) {
    if (!app && existsSync(resolve(dir, 'app.json'))) app = dir;
    if (existsSync(resolve(dir, '.git'))) {
      const { top, main } = worktreePaths(cwd);
      if (top) return { boundary: top, main };
      break;
    }
    if (dirname(dir) === dir) break;
  }
  return { boundary: app ?? from, main: app ?? from };
}

/** Generated workspaces and build consumers use physical paths. */
export function pathWithin(from, to) {
  return slashRelative(resolvedPath(from), resolvedPath(to)) || '.';
}

/** Whether `dir` is part of the checkout (both real): under it, and in its repository rather than one nested below it. */
const inRepository = (checkout, dir) => within(checkout, dir) && appBoundary(dir).boundary === appBoundary(checkout).boundary;

/** Committed checkout references pass through the app's machine-local link, except from the checkout's own repository,
 * where a relative path holds in every worktree and is the one the checkout's own workspace uses (`cargoCheckout`).
 * Cargo paths start at each manifest. */
export function pathFrom(from, to) {
  const base = resolvedPath(from), target = resolvedPath(to);
  for (let app = base; ; app = dirname(app)) {
    const link = resolve(app, '.exact/checkout');
    if (existsSync(link)) {
      const checkout = realpathSync(link);
      if (within(checkout, target) && !inRepository(checkout, base)) return slashRelative(base, resolve(link, relative(checkout, target))) || '.';
    }
    if (existsSync(resolve(app, 'app.json')) || dirname(app) === app) break;
  }
  const named = checkoutPath(to), { boundary } = appBoundary(base);
  const reference = slashRelative(appSpelling(from), named) || '.';
  const result = within(boundary, target) ? slashRelative(base, target) || '.'
    : resolvedPath(resolve(base, reference)) === target ? reference : slashRelative(base, named) || '.';
  if (nodePath.isAbsolute(result)) throw new Error(`${from}: link the checkout from this volume to record a relative seed`);
  return result;
}

/** How one Cargo graph of the app at `app` names the checkout (LLP 1086 D5). Cargo tells path packages apart by the
 * path written, not the directory it reaches, so a crate named both through the app's `.exact/checkout` link and by
 * its real path is two packages of one name, and the graph does not resolve. A workspace exact2 generates (`generated`:
 * an app's `.exact/shells` and `.exact/gpu`, a game's `.shells`) names the real path, so every app of the checkout
 * compiles the same packages and `scripts/kept-crates.mjs` can give one app's units to the next; its members take
 * exact2's crates from its `[workspace.dependencies]` (`checkoutPathDependencies`). A workspace the app authored is
 * committed, so it names the link (`pathFrom`), and what exact2 adds to its graph does too, unless the app is in the
 * checkout's own repository, whose workspace names it by relative path (expo/exact-build#755). Returns the checkout's
 * directory as that graph names it. */
export function cargoCheckout(app, generated, checkout = CHECKOUT) {
  const link = resolve(app, '.exact/checkout'), real = realpathSync(checkout);
  return !generated && sameFile(link, checkout) && !inRepository(real, resolvedPath(app)) ? link : real;
}

/** A crate manifest's dependency tables, `[keys, table]`, in every form Cargo reads (the underscore spellings too). */
export const dependencyTables = doc => ['dependencies', 'build-dependencies', 'build_dependencies', 'dev-dependencies', 'dev_dependencies']
  .flatMap(kind => [[[kind], doc[kind]], ...Object.entries(doc.target ?? {}).map(([target, value]) => [['target', target, kind], value?.[kind]])])
  .filter(([, table]) => table);

/** The dependencies of the crate whose manifest is `manifest` that reach a directory of the checkout through a link
 * (the app's `.exact/checkout`), each `{ keys, key, dep, dir }` (`keys` the dependency's table, `dir` its real
 * directory). In a workspace exact2 generates, which names the checkout by its real path, each is a second package of
 * its name (`cargoCheckout`); a member writes `<name>.workspace = true` instead. */
export function checkoutPathDependencies(manifest, doc = Bun.TOML.parse(readFileSync(manifest, 'utf8')), checkout = CHECKOUT) {
  const real = realpathSync(checkout), from = realpathSync(dirname(manifest)), found = [];
  for (const [keys, table] of dependencyTables(doc)) {
    for (const [key, dep] of Object.entries(table)) {
      if (typeof dep?.path !== 'string') continue;
      const written = resolve(from, dep.path), dir = resolvedPath(written);
      if (written !== dir && within(real, dir)) found.push({ keys, key, dep, dir });
    }
  }
  return found;
}
/** The keys a dependency that inherits from its workspace may keep beside `workspace = true`. */
export const INHERITING_KEYS = ['features', 'optional', 'default-features', 'default_features', 'public'];

/** The refusal of the members `manifests` of a generated workspace, and of the crates they reach by path outside the
 * checkout, that name exact2's crates through the link (`checkoutPathDependencies`), or null. A renamed dependency is
 * taken under exact2's name; a crate that is not a member cannot inherit at all. */
export function checkoutPathRefusal(manifests, checkout = CHECKOUT) {
  const real = realpathSync(checkout), members = new Set(manifests.map(m => resolvedPath(m))), queue = [...members], seen = new Set(queue), lines = [];
  while (queue.length) {
    const manifest = queue.shift(), doc = Bun.TOML.parse(readFileSync(manifest, 'utf8'));
    for (const [, table] of dependencyTables(doc)) {
      for (const dep of Object.values(table)) {
        if (typeof dep?.path !== 'string') continue;
        const next = resolvedPath(resolve(realpathSync(dirname(manifest)), dep.path, 'Cargo.toml'));
        if (!within(real, next) && !seen.has(next) && existsSync(next)) { seen.add(next); queue.push(next); }
      }
    }
    for (const { keys, key, dep } of checkoutPathDependencies(manifest, doc, checkout)) {
      const name = dep.package ?? key, own = Object.keys(dep).every(k => k === 'path' || INHERITING_KEYS.includes(k));
      const at = `${manifest}: [${keys.join('.')}] ${key} names exact2's ${name} through the app's .exact/checkout link, a second copy of the one the generated workspace names`;
      lines.push(!members.has(manifest) ? `${at}; only a crate beside app.json that joins the workspace can take it from there, so make this crate one`
        : `${at}; take it from that workspace: ${name}.workspace = true` + (own ? ' (`bun exact.mjs update` rewrites it)'
          : `, without ${Object.keys(dep).filter(k => k !== 'path' && !INHERITING_KEYS.includes(k)).concat('path').join(' or ')}${dep.package ? ` (Rust then names it ${name.replaceAll('-', '_')})` : ''}`));
    }
  }
  return lines.length ? lines.join('\n') : null;
}

/** The seed is only a discovery hint: a merge puts the app at its main-worktree location. */
export function checkoutSeed(app, checkout = CHECKOUT) {
  const { boundary, main } = appBoundary(resolvedPath(app));
  const atMain = path => within(boundary, path) ? resolve(main, relative(boundary, path)) : path;
  const named = atMain(checkoutPath(checkout));
  const hint = slashRelative(atMain(resolvedPath(app)), named) || '.';
  // Across Windows volumes only discovery needs a hint; the local junction holds the canonical target.
  return nodePath.isAbsolute(hint) ? '../' + basename(named) : hint;
}

/** Git variables that pick a repository, index or object store instead of `-C <checkout>`'s own.
 * Caller Git config controls (`GIT_CONFIG_*`, `HOME`, etc.) stay intact. */
const GIT_REPO_SELECTION = new Set([
  'GIT_DIR',
  'GIT_WORK_TREE',
  'GIT_IMPLICIT_WORK_TREE',
  'GIT_COMMON_DIR',
  'GIT_INDEX_FILE',
  'GIT_OBJECT_DIRECTORY',
  'GIT_ALTERNATE_OBJECT_DIRECTORIES',
  'GIT_GRAFT_FILE',
  'GIT_SHALLOW_FILE',
  'GIT_NAMESPACE',
  'GIT_PREFIX',
  'GIT_SUPER_PREFIX',
  'GIT_CEILING_DIRECTORIES',
]);

/** Environment for Git lookups against a specific checkout, cleared of ambient repository-selection variables. */
export function checkoutGitEnv(env = process.env, extra = undefined) {
  const clean = Object.fromEntries(Object.entries(env).filter(([key]) => !GIT_REPO_SELECTION.has(key.toUpperCase())));
  return extra ? { ...clean, ...extra } : clean;
}

/** Run `git -C <checkout> <args>` isolated from ambient repository-selection variables (`GIT_DIR`, `GIT_COMMON_DIR`, …). */
export function checkoutGit(checkout, args, options = {}) {
  const { env, extraEnv, ...rest } = options;
  return spawnSync('git', ['-C', checkout, ...args], {
    encoding: 'utf8',
    ...rest,
    env: checkoutGitEnv(env ?? process.env, extraEnv),
  });
}

export function checkoutHead(checkout = CHECKOUT) {
  const head = checkoutGit(checkout, ['rev-parse', 'HEAD']).stdout?.trim();
  return /^[0-9a-f]{40}$/.test(head ?? '') ? head : null;
}

/** Checkout discovery is embedded verbatim in dependency-free launchers. */
export function checkoutLocation(app, seed, override, commit) {
  app = realpathSync(app);
  const link = resolve(app, '.exact/checkout');
  const valid = path => existsSync(resolve(path, 'scripts/app-cli.mjs'));
  const hint = typeof commit === 'string' && /^[0-9a-f]{40}$/.test(commit)
    ? `\n  recorded Exact commit: ${commit} (git clone https://github.com/expo/exact.git <dir> && git -C <dir> checkout --detach ${commit})`
    : '';
  const { top, main: mainRoot } = worktreePaths(app);
  const main = mainRoot ? resolve(mainRoot, relative(top, app)) : null;
  let checkout;
  if (override !== undefined) {
    checkout = resolve(app, override);
    if (!valid(checkout)) throw new Error(`no Exact checkout at ${checkout} (no scripts/app-cli.mjs): set EXACT= to the checkout${hint}`);
  } else if (valid(link)) checkout = link;
  else {
    checkout = (seed === undefined ? [] : [resolve(app, seed), ...(main ? [resolve(main, seed)] : [])]).find(valid);
    if (!checkout) {
      const candidates = new Map();
      const parents = new Set([dirname(app), dirname(top ?? app), ...(main ? [dirname(main), dirname(mainRoot)] : [])]);
      for (const parent of parents) {
        if (!existsSync(parent)) continue;
        for (const name of readdirSync(parent)) {
          const path = resolve(parent, name);
          if (valid(path)) candidates.set(realpathSync(path), path);
        }
      }
      if (candidates.size !== 1) throw new Error(`no unambiguous Exact checkout for ${app}: set EXACT= to the checkout${candidates.size ? ' (' + [...candidates.values()].join(', ') + ')' : ''}${hint}`);
      checkout = [...candidates.values()][0];
    }
  }
  return checkout;
}

/** Readers use the launcher's discovery order without changing the app's local link. */
export function checkoutOf(appDir, env = process.env) {
  const override = env.EXACT ?? env.EXACT2;
  let seed;
  if (override === undefined && !existsSync(resolve(appDir, '.exact/checkout/scripts/app-cli.mjs'))) {
    const file = resolve(appDir, 'exact.mjs');
    const launcher = existsSync(file) ? readFileSync(file, 'utf8') : '';
    const literal = /^const seed = ("(?:\\.|[^"\\])*");$/m.exec(launcher)?.[1]
      ?? /process\.env\.EXACT2?\s*\?\?\s*(?:process\.env\.EXACT2\s*\?\?\s*)?("(?:\\.|[^"\\])*")/.exec(launcher)?.[1];
    if (literal) seed = JSON.parse(literal);
  }
  return realpathSync(checkoutLocation(appDir, seed, override));
}

/** Read the immediate target so a checkout alias cannot change the selection under a build. Also embedded in the launcher. */
export function checkoutLink(link) {
  try {
    if (!lstatSync(link).isSymbolicLink()) throw new Error(`${link}: expected a checkout symlink; move this directory before bootstrapping`);
    return resolve(dirname(link), readlinkSync(link));
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  }
}

/** A build can rely on a direct link while it holds a shared lease. */
export function checkShellCheckout(app, checkout = CHECKOUT) {
  const link = resolve(app, '.exact/checkout'), selected = checkoutLink(link);
  if (selected !== checkout) {
    const found = selected === null ? 'is missing' : `points to ${selected}`;
    throw new Error(`${link} ${found} and must point directly to ${checkout}. From the app, run \`EXACT=${JSON.stringify(checkout)} bun exact.mjs <verb>\` to select this checkout.`);
  }
}

/** Direct builders in a fresh worktree must establish a selection before joining its readers. */
export function useShellCheckout(app, checkout = CHECKOUT) {
  app = realpathSync(app);
  const link = resolve(app, '.exact/checkout'), lock = resolve(app, '.exact/shells.use.lock');
  mkdirSync(dirname(lock), { recursive: true });
  if (checkoutLink(link) === null) {
    let initialize;
    try { initialize = takeLock(lock, { waitMs: 0, noFollow: true }); }
    catch (error) {
      // Another initializer can publish the link before our shared acquisition.
      if (error.code !== 'ELOCKED') throw error;
    }
    if (initialize) {
      try {
        if (checkoutLink(link) === null) symlinkSync(checkout, link, process.platform === 'win32' ? 'junction' : 'dir');
      } finally { initialize(); }
    }
  }
  const release = takeLock(lock, { shared: true, noFollow: true });
  try { checkShellCheckout(app, checkout); }
  catch (error) { release(); throw error; }
  return release;
}

export function linkCheckout(app, seed, override = process.env.EXACT ?? process.env.EXACT2, commit) {
  return selectCheckout(app, checkoutLocation(app, seed, override, commit));
}

/** Bootstrap the app-local link before dispatching its command. Also embedded in the launcher. */
export function selectCheckout(app, checkout) {
  app = realpathSync(app);
  const link = resolve(app, '.exact/checkout');
  const physical = realpathSync(checkout);
  let previous = checkoutLink(link);
  if (previous !== physical) {
    mkdirSync(dirname(link), { recursive: true });
    let release;
    try {
      release = takeLock(resolve(app, '.exact/shells.use.lock'), { waitMs: 0, noFollow: true });
    } catch (error) {
      if (error.code !== 'ELOCKED') throw error;
      throw new Error(`${link}: cannot switch to ${physical} while another process is using the workspace. Stop that build or dev loop before switching checkouts.`);
    }
    try {
      previous = checkoutLink(link);
      if (previous !== physical) {
        rmSync(link, { force: true });
        symlinkSync(physical, link, process.platform === 'win32' ? 'junction' : 'dir');
      }
    } finally { release(); }
  }
  const ignore = resolve(app, '.gitignore');
  const text = existsSync(ignore) ? readFileSync(ignore, 'utf8') : '';
  const ignored = spawnSync('git', ['check-ignore', '--quiet', '--no-index', '--', '.exact/checkout'], {
    cwd: app, env: Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_'))),
  });
  const covered = ignored.status === 0 || ignored.status === 128 && /^\/?\.exact(?:\/\*?)?$/m.test(text);
  if (!covered) {
    const rule = /^!?\/?\.exact(?:\/|$)/m.test(text) ? '/.exact/checkout' : '/.exact/';
    writeFileSync(ignore, text + (text && !text.endsWith('\n') ? '\n' : '') + rule + '\n');
  }
  let spelling = checkout === link ? physical : checkout;
  // A Bun restart carries the physical EXACT alongside the spelling captured before the restart.
  const remembered = process.env.EXACT_CHECKOUT_SPELLING;
  if (spelling === physical && remembered) {
    try { if (realpathSync(remembered) === physical) spelling = remembered; } catch {}
  }
  // Installed packages can outlive a missing or broken link.
  return { physical, spelling, retargeted: previous !== physical };
}

/** A Chrome or Chromium installed on this machine outside Playwright's cache, or undefined: named beside a missing
 * pinned browser as a value for CHROME (LLP 1156.006.000 D9), never launched unasked, so drives stay on the pin. */
export function systemChrome({ environment = process.env, platform = process.platform, executable = (path) => { try { accessSync(path, constants.X_OK); return true; } catch { return false; } } } = {}) {
  const apps = platform === 'darwin' ? ['Google Chrome', 'Chromium'].map((name) => `/Applications/${name}.app/Contents/MacOS/${name}`) : [];
  const onPath = platform === 'win32' ? [] : ['google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser']
    .flatMap((name) => (environment.PATH ?? '').split(delimiter).filter(Boolean).map((dir) => resolve(dir, name)));
  return [...apps, ...onPath].find(executable);
}
/** How "…, or set CHROME" ends: with the browser `systemChrome` found, or as advice to name one. */
export const chromeHere = (here) => (here ? `='${here}' to use the Chrome installed here (not the pinned revision)` : ' to a browser');

/** The checkout containing `dir` and its repository's common git directory. */
function gitCheckoutOf(dir) {
  for (let at = dir; ; at = dirname(at)) {
    const git = resolve(at, '.git');
    if (existsSync(git)) {
      if (statSync(git).isDirectory()) return { top: at, common: realpathSync(git) };
      const own = resolve(at, /^gitdir: (.+)$/m.exec(readFileSync(git, 'utf8'))?.[1].trim() ?? '.');
      const common = existsSync(resolve(own, 'commondir')) ? resolve(own, readFileSync(resolve(own, 'commondir'), 'utf8').trim()) : own;
      return { top: at, common: existsSync(common) ? realpathSync(common) : common };
    }
    if (dirname(at) === at) return null;
  }
}

function resolveThroughAncestor(target, seen = new Set()) {
  const abs = resolve(target);
  const tail = [];
  for (let at = abs; ; ) {
    if (existsSync(at)) return resolve(realpathSync(at), ...tail.reverse());
    let link = null;
    try { if (lstatSync(at).isSymbolicLink()) link = readlinkSync(at); } catch { /* absent */ }
    if (link !== null) {
      const key = `${at}\0${link}`;
      if (seen.has(key)) return abs;
      seen.add(key);
      return resolveThroughAncestor(resolve(dirname(at), link, ...tail.reverse()), seen);
    }
    const parent = dirname(at);
    if (parent === at) return abs;
    tail.push(basename(at));
    at = parent;
  }
}

function cargoConfiguredDir(workspace, key, envVar, env = process.env) {
  const cargoHome = resolve(env.CARGO_HOME || resolve(homedir(), '.cargo'));
  const expand = (raw, base) => resolve(base, raw
    .replaceAll('{workspace-root}', workspace)
    .replaceAll('{cargo-cache-home}', cargoHome)
    .replaceAll('{workspace-path-hash}', 'workspace-path-hash'));
  if (typeof env[envVar] === 'string' && env[envVar].trim()) return expand(env[envVar].trim(), workspace);
  const configs = [];
  for (let at = resolve(workspace); ; at = dirname(at)) {
    configs.push(resolve(at, '.cargo/config.toml'), resolve(at, '.cargo/config'));
    if (dirname(at) === at) break;
  }
  configs.push(resolve(cargoHome, 'config.toml'), resolve(cargoHome, 'config'));
  for (const file of configs) {
    if (!existsSync(file)) continue;
    let parsed;
    try { parsed = Bun.TOML.parse(readFileSync(file, 'utf8')); } catch { continue; }
    const value = parsed?.build?.[key];
    if (typeof value === 'string' && value.trim()) return expand(value.trim(), dirname(dirname(file)));
  }
  return null;
}

/** Refuse a target or build directory inside another checkout of the same repository:
 * worktrees sharing one target/ or build-dir have failed with inputs that have no captured
 * source identity and with stale generated files. Checks through the nearest existing
 * ancestor so directories Cargo would create inside another checkout are refused too.
 * A private CARGO_TARGET_DIR or CARGO_BUILD_BUILD_DIR outside any checkout, or another
 * repository's (an app consuming exact2 by path), is fine. */
export function assertOwnTarget(target, workspace, env = process.env) {
  const mine = gitCheckoutOf(resolveThroughAncestor(workspace));
  if (!mine) return;
  const check = (dir, label, envName) => {
    const real = resolveThroughAncestor(dir), theirs = gitCheckoutOf(real);
    if (theirs && theirs.common === mine.common && theirs.top !== mine.top) {
      throw new Error(`${label} ${dir} resolves to ${real}, inside ${theirs.top}, another checkout of this repository. Give ${mine.top} its own target/ (remove the symlink), or set ${envName} to a directory outside every checkout.`);
    }
  };
  check(target, 'target directory', 'CARGO_TARGET_DIR');
  if (!env.CARGO_TARGET_DIR) {
    const configuredTarget = cargoConfiguredDir(workspace, 'target-dir', 'CARGO_TARGET_DIR', env);
    if (configuredTarget) check(configuredTarget, 'target directory', 'CARGO_TARGET_DIR');
  }
  const buildDir = cargoConfiguredDir(workspace, 'build-dir', 'CARGO_BUILD_BUILD_DIR', env);
  if (buildDir) check(buildDir, 'build directory', 'CARGO_BUILD_BUILD_DIR');
}

/** Refuse any repeated object member name at any depth in validated JSON `text`
 * (RFC 7493 §2.3; LLP 1026 D11), matching Rust's `exact_update::document::read`. */
function refuseRepeatedJsonMembers(text) {
  const token = /[{}[\],]|"(?:[^"\\]+|\\.)*"/g;
  const stack = [];
  for (let match, steps = 0; (match = token.exec(text)) !== null; ) {
    if (++steps > text.length) throw new Error('JSON member check exceeded input length');
    const tok = match[0];
    if (tok === '{') stack.push({ keys: new Set(), expectKey: true });
    else if (tok === '[') stack.push(null);
    else if (tok === '}' || tok === ']') stack.pop();
    else if (tok === ',') { const top = stack[stack.length - 1]; if (top) top.expectKey = true; }
    else {
      const top = stack[stack.length - 1];
      if (top?.expectKey) {
        const name = tok.includes('\\') ? JSON.parse(tok) : tok.slice(1, -1);
        if (top.keys.has(name)) throw new Error(`the member name ${JSON.stringify(name)} repeats`);
        top.keys.add(name);
        top.expectKey = false;
      }
    }
  }
}

/** app.json's text as JSON. A byte-order mark, which some Windows editors write and JSON does not allow, is named
 * with its fix rather than left to the parser's "Unrecognized token" (expo/exact-build#190). Repeated member names
 * at any depth are refused before JavaScript can silently drop an earlier key (LLP 1026 D11). */
export function parseManifest(text, reviver) {
  if (text.charCodeAt(0) === 0xfeff) throw new Error('starts with a byte-order mark (U+FEFF), which JSON does not allow; save it as UTF-8 without a BOM');
  const value = JSON.parse(text, reviver);
  refuseRepeatedJsonMembers(text);
  return value;
}

/** Wait for `stream.write` to flush buffered pipe bytes before an immediate `process.exit`, leaving write errors unchanged. */
export const writeStream = (stream, text) => (!text?.length ? Promise.resolve() : new Promise((done) => stream.write(text, () => done())));

const WRITE_WAIT = new Int32Array(new SharedArrayBuffer(4));
const RETRY_WRITE = new Set(['EAGAIN', 'EWOULDBLOCK', 'EINTR']);

/** Write `text` directly to descriptor `fd` without touching `process.stdout`/`process.stderr`,
 * keeping inherited blocking pipes blocking while draining already non-blocking pipes on EAGAIN. */
export async function writeFd(fd, text) {
  if (!text?.length) return;
  const buf = Buffer.isBuffer(text) ? text : Buffer.from(String(text));
  for (let off = 0; off < buf.length; ) {
    try {
      const n = writeSync(fd, buf, off, buf.length - off);
      if (n <= 0) await new Promise((done) => setTimeout(done, 1));
      else off += n;
    } catch (e) {
      if (RETRY_WRITE.has(e?.code)) { await new Promise((done) => setTimeout(done, 1)); continue; }
      return;
    }
  }
}

/** Synchronous counterpart of `writeFd` for synchronous CLI refusal/exit paths (`guardFlags`, `reportBuilt`). */
export function writeFdSync(fd, text) {
  if (!text?.length) return;
  const buf = Buffer.isBuffer(text) ? text : Buffer.from(String(text));
  for (let off = 0; off < buf.length; ) {
    try {
      const n = writeSync(fd, buf, off, buf.length - off);
      if (n <= 0) Atomics.wait(WRITE_WAIT, 0, 0, 1);
      else off += n;
    } catch (e) {
      if (RETRY_WRITE.has(e?.code)) { Atomics.wait(WRITE_WAIT, 0, 0, 1); continue; }
      return;
    }
  }
}
