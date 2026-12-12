// Cargo's exact unit dep-info, including the nightly's copied products.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { EXE, within } from './paths.mjs';
import { basename, dirname, extname, isAbsolute, parse, relative, resolve, sep } from 'node:path';
import { closeSync, existsSync, lstatSync, mkdirSync, openSync, readSync, statSync, readFileSync, readdirSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createHash, randomUUID } from 'node:crypto';
import { beside } from '../host/web/beside.mjs';
const under = (root, file) => {
  const child = relative(root, file);
  return child === '' || (!isAbsolute(child) && child !== '..' && !child.startsWith('..' + sep));
};

function hasPackageName(dir) {
  const file = resolve(dir, 'package.json');
  if (!existsSync(file)) return false;
  try { const parsed = JSON.parse(readFileSync(file, 'utf8')); return typeof parsed?.name === 'string' && parsed.name.length > 0; }
  catch { return true; }
}

/** The nearest package's top-level tests (skipping nested nameless package.json files); app directories keep their own input rules. */
export function packageTests(dir) {
  let fallback = null;
  while (!existsSync(resolve(dir, 'app.json'))) {
    if (hasPackageName(dir)) return resolve(dir, 'test');
    if (!fallback && existsSync(resolve(dir, 'package.json'))) fallback = resolve(dir, 'test');
    if (dirname(dir) === dir) break;
    dir = dirname(dir);
  }
  return existsSync(resolve(dir, 'app.json')) ? null : fallback;
}

/** The package an explicit watch reads: the watched directory when it is one, else the installed
 * package (`node_modules/<name>` or `node_modules/@scope/<name>`) that holds it. */
function watchedPackage(path) {
  path = resolve(path);
  if (existsSync(resolve(path, 'package.json')) || existsSync(resolve(path, 'Cargo.toml'))) return path;
  const parts = path.split(sep), at = parts.lastIndexOf('node_modules');
  if (at < 0) return null;
  const root = parts.slice(0, at + (parts[at + 1]?.startsWith('@') ? 3 : 2)).join(sep);
  return existsSync(resolve(root, 'package.json')) ? root : null;
}

/** Resolve output aliases once for a collection of compiler inputs. */
export function outputRoots(outputs = []) {
  // One Cargo target can cover hundreds of build script outputs. Resolve links before dropping descendants.
  const roots = [];
  for (const path of outputs.filter(Boolean).map(path => outputPath(resolve(path))).sort((a, b) => a.length - b.length)) {
    if (!roots.some(root => within(root, path))) roots.push(path);
  }
  return roots;
}

/** Explicit package watches keep installed sources; incidental tool trees and actual outputs stay excluded. */
export function watchOutput(outputs = [], inputs = [], roots = outputRoots(outputs)) {
  const packages = [...new Set(inputs.map(watchedPackage).filter(Boolean))]
    .map(path => ({path, real:outputPath(path)})).sort((a, b) => b.path.length - a.path.length);
  const toolDirectory = name => /^(target|node_modules|\.git|\.exact|\.gradle|\.build)$/.test(name);
  const appOutput = (path, directory) => {
    const name = basename(path);
    return ((directory && /^(dist|web-dist|dist-windows|artifacts)$/.test(name))
      || beside(name) || beside(name, 'web-dist') || name === 'app.contract.d.ts')
      && (existsSync(resolve(dirname(path), 'app.json')) || existsSync(resolve(dirname(path), 'app.contract')));
  };
  return (path, directory) => {
    const name = basename(path);
    if ((directory && toolDirectory(name)) || name === '.git' || name.startsWith('.exact-js-bake-')
      || appOutput(path, directory)) return true;
    let real; try { real = outputPath(path); } catch { real = resolve(path); }
    const absolute = resolve(path);
    // Installed packages keep their node_modules ancestors; tool directories
    // inside the package and aliases into other tool outputs remain excluded.
    for (let at = real, isDir = directory; dirname(at) !== at && !within(at, absolute); at = dirname(at), isDir = true) {
      if (basename(at) === 'node_modules') {
        const source = packages.find(root => within(root.path, absolute) && within(root.real, real));
        if (source && within(at, source.real)) continue;
      }
      if ((isDir && toolDirectory(basename(at))) || appOutput(at, isDir)) return true;
    }
    return (directory && toolDirectory(basename(real))) || appOutput(real, directory) || roots.some(root => within(root, real));
  };
}

/** A directory watch omits outputs and package tests; a separately named file remains an input. */
export function directoryInputNames(dir, skip = watchOutput()) {
  const tests = packageTests(dir);
  return readdirSync(dir).sort().filter(name => {
    const path = resolve(dir, name);
    let directory = false; try { directory = statSync(path).isDirectory(); } catch { /* dangling link */ }
    return !(directory && path === tests) && !skip(path, directory);
  });
}

const inputIdentity = info => info && [info.dev, info.ino, info.mode, info.size, info.mtimeMs, info.ctimeMs];

// A reader can distinguish executable inputs. Readability is tested by opening the file.
const buildMode = mode => mode & 0o170111;
function sha256(path, size = 0) {
  const hash = createHash('sha256'), chunk = 256 * 1024;
  if (size <= chunk) return hash.update(readFileSync(path)).digest('hex');
  const block = Buffer.allocUnsafe(chunk), fd = openSync(path, 'r');
  try {
    for (let n; (n = readSync(fd, block, 0, chunk, null));) hash.update(block.subarray(0, n));
    return hash.digest('hex');
  } finally { closeSync(fd); }
}
function fileSnapshot(path, info, capture) {
  const snapshot = {identity:inputIdentity(info)};
  if (capture && info.isFile()) {
    try { snapshot.sha256 = sha256(path); }
    catch (error) { snapshot.readError = error.code; }
  }
  return snapshot;
}

/** Identity lets an unchanged file reuse its recorded hash. A replacement must match its mode, size and bytes. */
export function sameWatchedFile(path, previous, identity = inputIdentity(statSync(path, {throwIfNoEntry:false}))) {
  if (!previous?.identity || !identity || previous.unconfirmed) return false;
  if (previous.identity.every((value, i) => value === identity[i])) return true;
  if (buildMode(previous.identity[2]) !== buildMode(identity[2]) || previous.identity[3] !== identity[3] || !previous.sha256) return false;
  try { return sha256(path) === previous.sha256; } catch { return false; }
}

export function sameWatchedDirectory(previous, now, skip) {
  if (previous.error !== now.error || previous.link !== now.link || previous.via !== now.via) return false;
  if (!now.entries) return JSON.stringify(previous.identity) === JSON.stringify(now.identity);
  const included = ({name, directory}) => !skip(resolve(now.path, name), directory);
  const before = previous.entries?.filter(included), after = now.entries.filter(included);
  return before?.length === after.length && after.every((entry, i) => {
    const was = before[i];
    return entry.name === was.name && entry.directory === was.directory && entry.link === was.link && entry.via === was.via
      && entry.error === was.error && (!entry.identity || sameWatchedFile(resolve(now.path, entry.name), was, entry.identity));
  });
}

/** The links on an input path, including links in another link's target. Resolve `..` after following a link. */
export function watchLinkTrace(path) {
  let at = parse(path).root, parts = path.slice(at.length).split(sep), hops = [];
  for (let i = 0; i < parts.length; i++) {
    const name = parts[i];
    if (!name || name === '.') continue;
    if (name === '..') { at = dirname(at); continue; }
    at = resolve(at, name);
    let info; try { info = lstatSync(at); } catch { break; }
    if (!info.isSymbolicLink()) continue;
    const target = readlinkSync(at);
    hops.push([at, target]);
    if (hops.length === 40) break;
    const root = parse(target).root;
    at = root || dirname(at);
    parts = target.slice(root.length).split(sep).concat(parts.slice(i + 1));
    i = -1;
  }
  return hops.length ? JSON.stringify(hops) : undefined;
}

/** File identity detects replacement at an old mtime; directory identity would include ignored output edits. */
export function directoryInputSnapshot(path, skip = () => false, capture = true) {
  const via = watchLinkTrace(path);
  let link;
  try { if (lstatSync(path).isSymbolicLink()) link = readlinkSync(path); } catch { /* unavailable */ }
  try {
    const entries = directoryInputNames(path, skip).map(name => {
      const child = resolve(path, name);
      let target;
      try { if (lstatSync(child).isSymbolicLink()) target = readlinkSync(child); } catch { /* unavailable */ }
      const linked = target === undefined ? {} : {link:target, via:watchLinkTrace(child)};
      try {
        const info = statSync(child), directory = info.isDirectory();
        return {name, ...linked, directory, ...(!directory ? fileSnapshot(child, info, capture) : {})};
      } catch (error) { return {name, ...linked, directory:false, error:error.code}; }
    });
    return {path, ...(via ? {via} : {}), ...(link === undefined ? {} : {link}), entries};
  } catch (error) {
    if (!['EACCES', 'EPERM', 'ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code)) throw error;
    let file = {identity:null}; try { file = fileSnapshot(path, statSync(path), capture); } catch { /* unavailable */ }
    return {path, ...(via ? {via} : {}), ...(link === undefined ? {} : {link}), entries:null, error:error.code, ...file};
  }
}

/** The receipt and drive walk the same filtered entries and record links before stopping cycles. */
export function* watchedTree(paths, {outputs = [], skip = () => false, roots = outputRoots(outputs), capture = false} = {}) {
  const ancestors = new Set();
  function* visit(path, excluded, top = false) {
    let info, link;
    try {
      info = lstatSync(path);
      if (info.isSymbolicLink()) { link = readlinkSync(path); info = statSync(path); }
    } catch (error) { yield {path, link, error}; return; }
    if ((!top || info.isDirectory()) && excluded(path, info.isDirectory())) return;
    if (!info.isDirectory()) { yield {path, info, link}; return; }
    let real; try { real = realpathSync(path); } catch { real = path; }
    if (ancestors.has(real)) { yield {path, info, link, cycle:true}; return; }
    const snapshot = directoryInputSnapshot(path, excluded, capture);
    yield {path, info, link, snapshot};
    ancestors.add(real);
    try { for (const entry of snapshot.entries ?? []) yield* visit(resolve(path, entry.name), excluded); }
    finally { ancestors.delete(real); }
  }
  for (const path of paths) {
    const output = watchOutput(outputs, [path], roots);
    yield* visit(resolve(path), (path, directory) => output(path, directory) || skip(path, directory), true);
  }
}

/** Inventories keep membership and link targets even when timestamps precede the build. */
export function packageDirectories(paths, outputs = [], since = Infinity) {
  const directories = new Map();
  for (const {snapshot} of watchedTree(paths, {outputs, capture:true})) if (snapshot) directories.set(snapshot.path, snapshot);
  // A watched file's `ENOTDIR` snapshot: a directory put in its place at an old mtime still differs.
  for (const path of paths.map(path => resolve(path)).filter(path => !directories.has(path))) {
    const snapshot = directoryInputSnapshot(path);
    if (snapshot.error === 'ENOTDIR' || snapshot.error && snapshot.link !== undefined) directories.set(path, snapshot);
  }
  // Cargo first discloses some watches after compiling. Bytes first observed during that build cannot vouch for its output.
  if (since !== Infinity) for (const row of directories.values()) {
    for (const file of row.entries ?? [row]) if (file.identity?.[5] >= since) file.unconfirmed = true;
  }
  return [...directories.values()];
}

/** A dangling watched link can change its target while both targets remain absent. */
export function missingInputChanges(missing, directories) {
  const recorded = new Map(directories.map(row => [row.path, row]));
  return missing.filter(path => {
    if (existsSync(path)) return true;
    const previous = recorded.get(path);
    if (previous?.link !== undefined) return previous.via !== watchLinkTrace(path);
    return !!lstatSync(path, {throwIfNoEntry:false})?.isSymbolicLink();
  });
}

/** Capture compiler inputs by bytes, directory membership and the targets written in links. */
export function buildInputCollector({outputs, nameOf, hashes, replaced}) {
  const inputs = new Map(), absent = new Map(), directories = new Map(), links = new Map();
  let roots;
  const add = (path, optional = false, declarer = null) => {
    for (const node of watchedTree([path], {outputs, roots: roots ??= outputRoots(outputs)})) {
      const {path:input, info, link, snapshot, error} = node;
      if (replaced.has(input)) continue;
      const name = nameOf(input, declarer);
      if (link !== undefined) links.set(name, {name, path:input, target:link});
      if (error) {
        if (error.code === 'ELOOP' && link !== undefined) continue;
        if (['ENOENT', 'ENOTDIR'].includes(error.code) && (optional || link !== undefined)) { absent.set(name, input); continue; }
        throw new Error(`stale compiler dependency names missing or unreadable input ${input}; rebuild that Cargo unit`, {cause:error});
      }
      if (snapshot) {
        if (!snapshot.entries) throw new Error(`unreadable compiler input ${input}`);
        directories.set(name, {name, path:input, names:snapshot.entries.map(entry => entry.name)});
      } else if (info.isFile() && inputs.get(name)?.path !== input) inputs.set(name, {name, path:input, sha256:hashes.of(input, info)});
      else if (!node.cycle && !info.isFile()) throw new Error(`unsupported compiler input ${input}`);
    }
  };
  return {inputs, absent, directories, links, add};
}

/** The inputs of the SwiftPM targets `product` consumes (`swift package
 * describe`'s targets), added through a `buildInputCollector`. Each target's
 * whole directory is added: SwiftPM compiles every source file under it, so
 * a file added there is a new binary although no recorded file changed. */
export function swiftTargetInputs(description, packageRoot, product, add) {
  const pending = [product], seen = new Set();
  while (pending.length) {
    const name = pending.pop();
    if (seen.has(name)) continue;
    seen.add(name);
    const unit = description.targets.find(target => target.name === name);
    if (!unit) throw new Error(`Swift package has no ${name}`);
    add(resolve(packageRoot, unit.path));
    for (const resource of unit.resources ?? []) add(resolve(packageRoot, resource.path));
    pending.push(...(unit.target_dependencies ?? []));
  }
}

/** Source-owned binary inputs, relocated by root instead of the builder's
 * absolute paths. Generated products and registry caches stay with the bake. */
export function binarySourceInputs({files, directories, absent, links, inventories = [], metadata}, roots, outputs) {
  const skip = watchOutput(outputs);
  const located = path => {
    if (skip(path)) return null;
    const root = roots.find(root => under(root.contains ?? root.path, path));
    return root ? { root: root.name, path: relative(root.path, path).split(sep).join('/') } : null;
  };
  const order = (a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b));
  const capture = (rows, pathOf, rest) => rows.flatMap(row => {
    const at = located(pathOf(row));
    return at ? [{ ...at, ...rest(row) }] : [];
  }).sort((a, b) => order(a.root, b.root) || order(a.path, b.path) || order(a.kind ?? '', b.kind ?? ''));
  // The receipt holds this as JSON: an undefined field is absent there too.
  return { version: 1, metadata: JSON.parse(JSON.stringify(metadata)),
    files: capture(files, file => file.path, file => ({ sha256: file.sha256 })),
    directories: capture([...directories.values()], dir => dir.path, dir => ({ names: dir.names })),
    absent: capture([...absent.values()], path => path, () => ({})),
    links: capture([...links.values()], link => link.path, link => ({ sha256: createHash('sha256').update(link.target).digest('hex') })),
    inventories: capture(inventories, inventory => inventory.path, inventory => ({ kind: inventory.kind, identity: inventory.identity })),
  };
}

function outputPath(path) {
  try { return realpathSync(path); }
  catch (error) {
    if (!['ENOENT', 'ENOTDIR'].includes(error.code) || dirname(path) === path) throw error;
    let link; try { link = readlinkSync(path); } catch { /* not a link */ }
    return link === undefined ? resolve(outputPath(dirname(path)), basename(path)) : outputPath(resolve(dirname(path), link));
  }
}

// Cargo follows directory links. Track their contents without reading outputs
// through an alias or opening special files the baker may never use.
// With no pre-bake snapshot, `since` rejects inputs whose change time cannot precede the bake.
export function watchedDigest(paths, outputs, options) {
  return digestWatches(paths, outputRoots(outputs), options);
}

// Reuse the resolved output roots within this scan. A later validation
// (including the scans on both sides of Cargo) resolves them again.
function digestWatches(paths, roots, { inventory = false, since = Infinity, snapshots } = {}) {
  const hash = createHash('sha256');
  const ancestors = new Set();
  let stable = true;
  const changed = info => { if (info.ctimeMs >= since) stable = false; };
  const row = (...values) => hash.update(JSON.stringify(values) + '\n');
  const visit = (path, top = false, atRoot = false, output, entry = {}) => {
    let info, link;
    try {
      info = lstatSync(path);
      if (top || info.isSymbolicLink()) {
        const via = watchLinkTrace(path);
        if (via) { entry.via = via; row(path, 'links', via); }
      }
      if (info.isSymbolicLink()) {
        link = info;
        entry.link = readlinkSync(path);
        row(path, 'link', entry.link);
        info = statSync(path);
      }
      if (inventory && atRoot && basename(path).startsWith('.') && info.isDirectory()) return;
      const real = realpathSync(path);
      if (roots.some(root => within(root, real))) { if (!inventory) row(path, 'output'); return; }
      entry.directory = info.isDirectory();
      changed(info);
      if (link) changed(link);
      if (info.isDirectory()) {
        if (ancestors.has(real)) { row(path, 'cycle'); return; }
        const names = inventory ? readdirSync(path).sort() : directoryInputNames(path, output ??= watchOutput([], [path], roots));
        if (!inventory) row(path, 'directory', names);
        const via = snapshots ? watchLinkTrace(path) : undefined;
        const snapshot = {path, ...(via ? {via} : {}), ...(link ? {link:entry.link} : {}), entries:[]};
        snapshots?.set(path, snapshot);
        ancestors.add(real);
        try {
          for (const name of names) {
            // Native producer sources (js/bake/src/lib.rs `sources`) and Cargo's Rust targets.
            if (inventory && (['.git', 'node_modules', 'target', 'dist'].includes(name)
              || name.startsWith('.exact-js-bake-') || name.endsWith('.test.contract')
              || (top && (name === 'dist-windows' || beside(name) || name === 'app.contract.d.ts')))) continue;
            const child = {name};
            visit(resolve(path, name), false, top, output, child);
            if (snapshots) snapshot.entries.push(child);
          }
        }
        finally { ancestors.delete(real); }
      } else if (inventory) {
        if (/\.(rs|ts|[cm]?js|json|contract|ttf|otf)$/.test(path)) row(path, 'source');
      } else if (info.isFile()) {
        const digest = sha256(path);
        row(path, 'file', buildMode(info.mode), digest);
        if (snapshots) Object.assign(entry, {identity:inputIdentity(info), sha256:digest});
      } else row(path, info.isSocket() ? 'socket' : info.isFIFO() ? 'fifo'
        : info.isBlockDevice() ? 'block-device' : info.isCharacterDevice() ? 'character-device' : 'other');
      if (snapshots && !info.isDirectory()) {
        entry.identity ??= inputIdentity(info);
        if (top) {
          const {directory, ...file} = entry;
          snapshots.set(path, {path, entries:null, error:'ENOTDIR', ...file});
        }
      }
      if (since !== Infinity) {
        changed(lstatSync(path));
        if (link) changed(statSync(path));
      }
    } catch (error) {
      if (snapshots) {
        if (info?.isDirectory()) {
          snapshots.set(path, {path, via:watchLinkTrace(path), ...(link ? {link:entry.link} : {}), entries:null, error:error.code, identity:inputIdentity(info)});
        } else if (info?.isFile()) {
          Object.assign(entry, {identity:inputIdentity(info), readError:error.code});
          if (top) snapshots.set(path, {path, via:entry.via, ...(link ? {link:entry.link} : {}), entries:null, error:'ENOTDIR', identity:entry.identity, readError:error.code});
        } else {
          Object.assign(entry, {directory:false, error:error.code});
          if (top && entry.link !== undefined) snapshots.set(path, {path, link:entry.link, via:entry.via, entries:null, error:error.code, identity:null});
        }
      }
      if (info) changed(info);
      if (link) changed(link);
      if (error.code === 'ELOOP') row(path, 'cycle');
      else if (error.code === 'ENOENT' || error.code === 'ENOTDIR') {
        row(path, 'missing');
        // A missing watch has no change time; its nearest existing parent records entry removal.
        if (since !== Infinity) {
          let parent = path;
          do { parent = dirname(parent); } while (!existsSync(parent) && dirname(parent) !== parent);
          changed(statSync(parent));
        }
      }
      // Directory watches include unused files. The baker decides which must be readable.
      else if (error.code === 'EACCES' || error.code === 'EPERM')
        row(path, 'unreadable', info?.mode, info?.size, info?.mtimeMs, info?.ctimeMs);
      else throw error;
    }
  };
  for (const path of paths) visit(path, true);
  return stable ? hash.digest('hex') : null;
}

function sourceInventory(app, outputs) {
  const inventory = {
    paths: [app.dir, ...Object.values(app.manifest.typescript?.sources ?? {}).map(path => resolve(app.dir, path))],
    outputs: [...outputs, ...['macos', 'ios'].flatMap(platform => (app.manifest.host?.[platform]?.resources ?? []).map(({from}) => resolve(app.dir, from)))],
  };
  inventory.sha256 = watchedDigest(inventory.paths, inventory.outputs, {inventory:true});
  return inventory;
}

/** Sources checked for a packaged drive, outside the binary fingerprint.
 * Guarded watches share Cargo's bake revision; the inventory detects new
 * imports and Cargo targets. Include optional asset roots even when Cargo
 * omits their missing-file watches. */
export function bakeSourceInputs(app, paths, outputs) {
  outputs = [...new Set(outputs.filter(Boolean).map(path => resolve(path)))];
  const inventory = sourceInventory(app, outputs), roots = outputRoots(outputs);
  return {inputs:[...new Set(paths)].sort().map(path => ({path, sha256:digestWatches([path], roots)})), outputs, inventory};
}

export function pendingSourceInputs(record) {
  const roots = outputRoots(record.outputs);
  const changed = record.inputs.filter(({path, sha256}) => digestWatches([path], roots) !== sha256).map(({path}) => path);
  const inventory = record.inventory;
  if (watchedDigest(inventory.paths, inventory.outputs, {inventory:true}) !== inventory.sha256) changed.push('app source inventory');
  return changed;
}

/** A development receipt names four thousand inputs by SHA-256, on every build,
 * and nearly all of them are the files they were at the last one: reading them
 * again was 0.3 s of a 2.5 s build with nothing changed. Each hash is kept in
 * the target directory with its size, modification and change times, and file
 * identity. Restoring a modification time must not reuse an old digest.
 * A production receipt reads every byte. */
export function inputHashes(app, env) {
  const kept = resolve(app.target, 'bake-input-hashes.json'), production = env.EXACT_UPDATE_TRUST === 'production';
  let known = {}, grew = false;
  if (!production) try { known = JSON.parse(readFileSync(kept, 'utf8')); } catch { /* none yet */ }
  const used = {};
  return {
    of(path, info) {
      const was = known[path];
      const now = was && was[0] === info.mtimeMs && was[1] === info.size && was[3] === info.ctimeMs && was[4] === info.ino && was[5] === info.dev
        ? was : [info.mtimeMs, info.size, sha256(path, info.size), info.ctimeMs, info.ino, info.dev];
      if (now !== was) grew = true;
      used[path] = now;
      return now[2];
    },
    save() {
      if (production || !grew) return;
      // Every app of a checkout shares the file; one that has grown past any of them starts again from this build's.
      const next = Object.keys(known).length > 40_000 ? used : { ...known, ...used };
      writeFileSync(`${kept}.${process.pid}.tmp`, JSON.stringify(next)); renameSync(`${kept}.${process.pid}.tmp`, kept);
    },
  };
}

/** Products consumed by a later build step, captured before that step reads them. Their directories'
 * inventories omit `outputs` and tool trees, as the freshness walk over them does. */
export function inputProducts(paths, root, outputs = []) {
  const products = [...new Set(paths)].filter(existsSync).map(path => {
    const bytes = readFileSync(path);
    return {path, bytes:bytes.length, sha256:createHash('sha256').update(bytes).digest('hex'), input:true};
  });
  const directories = new Map(), output = watchOutput(outputs, [root]);
  for (const {path} of products) for (let dir = dirname(path); dir !== root && under(root, dir); dir = dirname(dir)) {
    if (!directories.has(dir)) directories.set(dir, directoryInputSnapshot(dir, output));
  }
  return {products, watchedDirectories:[...directories.values()]};
}

/** A bake's file watches, including optional and compatibility inputs tracked by the builder rather than Cargo's recursive scan. */
export function cargoInputPaths(stdout, base) {
  return [...new Set(stdout.split(/\r?\n/).flatMap(line => {
    const path = /^cargo::?(?:rerun-if-changed|metadata=exact-optional-input|metadata=exact-compat-input)=(.*)$/.exec(line)?.[1];
    return path === undefined ? [] : [resolve(base, path)];
  }))].sort();
}

/** Cargo library filenames use the target name even when the package has another name. */
export const cargoLibraryTarget = pkg => pkg.targets.find(target =>
  target.kind.some(kind => ['cdylib', 'staticlib', 'rlib', 'lib'].includes(kind)));

/** Supply Cargo with a content revision for the selected bake, then retain
 * its actual watches after success. File watches still serve direct Cargo.
 * A bake that keeps the whole lock (`EXACT_BAKE_WHOLE_LOCK`) keeps it while
 * those watches, the units that read the lock (`lockReadingUnits`), and their
 * presence in the current build's packages/units are unchanged. A linked-plan
 * bake (`bakeOutside`) owns its freshness, so for it (`linked`) this keeps
 * only that choice. */
export function cargoBakeInputs(pkg, target, profile, env, app = null, { linked = false, packages = null } = {}) {
  if (!pkg.targets.some(t => t.kind.includes('custom-build'))) return () => {};
  env.EXACT_BAKE_PACKAGE_DIR = realpathSync(dirname(pkg.manifest_path));
  const key = createHash('sha256').update(JSON.stringify([pkg.manifest_path, target, profile, linked])).digest('hex');
  const file = resolve(env.CARGO_TARGET_DIR, 'bake-inputs', key + '.json');
  let previous;
  try { previous = JSON.parse(readFileSync(file, 'utf8')); }
  catch (error) { if (error.code !== 'ENOENT' && !(error instanceof SyntaxError)) throw error; }
  if (previous?.version !== 4) previous = null;
  const outputs = [env.CARGO_TARGET_DIR, env.CARGO_BUILD_BUILD_DIR, env.EXACT_BAKE_OUTPUT, env.OUT_DIR].filter(Boolean).map(path => resolve(path));
  const digest = previous ? watchedDigest(previous.paths, [...outputs, ...previous.outputs]) : null;
  const inventory = app ? sourceInventory(app, [...outputs, ...(previous?.outputs ?? [])]).sha256 : null;
  // Keep the revision Cargo consumed when the bake discovers new watches.
  // A new revision must not be a content digest: inputs can change during Cargo,
  // then be restored to the pre-build bytes after Cargo consumed that revision.
  const same = digest !== null && digest === previous.digest && inventory === previous.inventory;
  const knownPackages = packages ? (packages instanceof Map || packages instanceof Set ? packages : new Set(packages)) : null;
  // Target-filtered metadata omits host-only build dependencies on cross builds,
  // so only readers that belonged to `knownPackages` invalidate pre-compile;
  // post-compile compiler artifacts validate every reader (host and target).
  const trackedReaders = previous?.graphReaderPackages ?? [];
  const readersPresent = Boolean(previous?.wholeLock && previous.readerPackages?.length
    && (!knownPackages || trackedReaders.every(id => knownPackages.has(id))));
  const revision = same ? previous.revision : randomUUID();
  if (!linked) env.EXACT_BAKE_INPUTS = revision;
  if (same && readersPresent) env.EXACT_BAKE_WHOLE_LOCK = '1';
  else delete env.EXACT_BAKE_WHOLE_LOCK;
  return (messages, { wholeLock = false, lockReaders = null, lockReaderPackages = null } = {}) => {
    let readers = [], readerPackages = [];
    if (wholeLock) {
      if (lockReaders !== null) {
        readers = lockReaders;
        readerPackages = lockReaderPackages ?? [];
      } else if (same && previous?.readerPackages?.length) {
        const seen = new Set(messages.map(m => m.package_id));
        if (previous.readerPackages.every(id => seen.has(id))) {
          readers = previous.readers ?? [];
          readerPackages = previous.readerPackages;
        }
      }
    }
    const keepWholeLock = readers.length > 0 && readerPackages.length > 0;
    if (linked && !keepWholeLock) { rmSync(file, { force: true }); return; }
    const script = messages.find(m => m.reason === 'build-script-executed' && m.package_id === pkg.id);
    if (!script) return;
    const watched = linked ? [] : cargoInputPaths(readFileSync(buildScriptOutput(resolve(script.out_dir, '..')), 'utf8'), dirname(pkg.manifest_path));
    const paths = [...new Set([...watched, ...(keepWholeLock ? readers : [])])].sort();
    const outDirs = [...new Set(messages.filter(m => m.reason === 'build-script-executed').map(m => m.out_dir))].sort();
    const graphReaderPackages = keepWholeLock && knownPackages ? readerPackages.filter(id => knownPackages.has(id)) : [];
    const record = {version:4, paths, outputs:outDirs, digest:watchedDigest(paths, [...outputs, ...outDirs]),
      inventory:app ? sourceInventory(app, [...outputs, ...outDirs]).sha256 : null, revision,
      wholeLock: keepWholeLock, readers: keepWholeLock ? readers : [], readerPackages: keepWholeLock ? readerPackages : [],
      graphReaderPackages};
    mkdirSync(dirname(file), {recursive:true});
    writeFileSync(`${file}.${process.pid}.tmp`, JSON.stringify(record));
    renameSync(`${file}.${process.pid}.tmp`, file);
  };
}

/** The lock file `lockfile()` in bake/src/compat.rs picks for the app in `dir`, else ''. */
export function appLock(dir) {
  const order = [resolve(dir, 'Cargo.lock'), resolve(dir, '.exact/shells/Cargo.lock')];
  for (let at = realpathSync(dir); at !== dirname(at); at = dirname(at)) order.push(resolve(dirname(at), 'Cargo.lock'));
  return order.find(path => statSync(path, { throwIfNoEntry: false })?.isFile()) ?? '';
}

/** The candidate Cargo.lock paths (`lockfile()`, workspace lock, lock override) for a build. */
export const cargoLockPaths = (appDir, workspace, env) => [
  env.EXACT_APP_LOCK ?? appLock(appDir),
  resolve(workspace, 'Cargo.lock'),
  env.CARGO_RESOLVER_LOCKFILE_PATH && resolve(workspace, env.CARGO_RESOLVER_LOCKFILE_PATH),
];

const joined = (base, path) => isAbsolute(path) ? path : `${base.replace(/[\\/]+$/, '')}${sep}${path}`;

/** `path` as the file system resolves it, each link before the `..` after it
 * (`realpathSync` collapses `..` first), adding the links it crosses to
 * `links`: retargeting one moves what the path names. */
function physicalPath(path, links = new Set()) {
  const root = parse(path).root;
  let at = root;
  for (const part of path.slice(root.length).split(/[\\/]/)) {
    if (!part || part === '.') continue;
    if (part === '..') { at = dirname(at); continue; }
    const next = resolve(at, part);
    let link = false;
    try { link = lstatSync(next).isSymbolicLink(); } catch { /* missing */ }
    if (link) links.add(next);
    try { at = link ? realpathSync(next) : next; } catch { at = next; }
  }
  return at;
}

/** The compiled units and their source inputs that read one of `lockPaths` (or
 * force unconditional reruns with a missing `rerun-if-changed` path, whose
 * actual reads are unknown), or `null` when none does (LLP 1030.007 D3).
 * Returns `{ files, packages }`: `files` are the inputs and crossed links whose
 * changes invalidate the cached decision, and `packages` are the Cargo package
 * IDs of those units so `cargoBakeInputs` can drop the choice once a reader
 * leaves the build graph. */
export function lockReadingUnits(messages, workspace, metadata, lockPaths, rootPackageId = null) {
  const isMissingError = code => code === 'ENOENT' || code === 'ENOTDIR' || code === 'ELOOP';
  const fileIdentity = info => (info?.isFile() && info.ino !== 0n ? `${info.dev}:${info.ino}` : null);
  const statFile = path => {
    try { return { info: statSync(path, { bigint: true }), unreadable: false }; }
    catch (error) {
      if (isMissingError(error.code)) return { info: null, unreadable: false };
      return { info: null, unreadable: true };
    }
  };
  const locks = new Set(), lockIds = new Set();
  for (const raw of lockPaths) {
    if (!raw) continue;
    const abs = resolve(raw);
    locks.add(abs);
    try { locks.add(outputPath(abs)); } catch { /* absent lock */ }
    const { info } = statFile(abs);
    const id = fileIdentity(info);
    if (id) lockIds.add(id);
  }
  if (!locks.size) return null;
  const isLockIdentity = info => {
    if (!lockIds.size) return false;
    const id = fileIdentity(info);
    return id !== null && lockIds.has(id);
  };
  const inspectLock = path => {
    if (locks.has(path)) return { hit: true, exactLock: true, unreadable: false };
    const { info, unreadable } = statFile(path);
    if (unreadable) return { hit: true, exactLock: false, unreadable: true };
    if (isLockIdentity(info)) return { hit: true, exactLock: true, unreadable: false };
    return { hit: false, exactLock: false, unreadable: false };
  };
  const realDir = new Map();
  // As the file system resolves it: a `..` after a link leaves the link's
  // target, not the directory that holds the link.
  const real = path => {
    if (/(?:^|[\\/])\.\.(?:$|[\\/])/.test(path)) return physicalPath(path);
    const abs = resolve(path);
    if (locks.has(abs)) return abs;
    const dir = dirname(abs);
    let rd = realDir.get(dir);
    if (rd === undefined) {
      try { rd = outputPath(dir); } catch { rd = dir; }
      realDir.set(dir, rd);
    }
    const viaDir = resolve(rd, basename(abs));
    if (locks.has(viaDir)) return viaDir;
    try {
      if (lstatSync(viaDir).isSymbolicLink()) return outputPath(viaDir);
    } catch { /* missing */ }
    return viaDir;
  };
  // Cargo watches a directory recursively, following links: one that holds a
  // lock, or a hard/symbolic link to it, watches the lock. Every watched
  // directory is searched within explicit bounds; an unreadable path or a
  // search that hits a bound counts as a hit.
  const reaches = path => locks.has(path) || [...locks].some(lock => under(path, lock));
  const watchesLock = new Map();
  const holdsLock = dir => {
    if (!watchesLock.has(dir)) {
      const { info, unreadable } = statFile(dir);
      watchesLock.set(dir, unreadable || (info?.isDirectory() === true && (reaches(dir) || searchFindsLock(dir))));
    }
    return watchesLock.get(dir);
  };
  const searchFindsLock = dir => {
    const MAX_ENTRIES = 1 << 16, MAX_DEPTH = 64;
    const pending = [[dir, 0]], seen = new Set([dir]);
    let entries = 0;
    while (pending.length) {
      const [at, depth] = pending.pop();
      let names;
      try { names = readdirSync(at, { withFileTypes: true }); } catch { return true; }
      for (const entry of names) {
        if (++entries > MAX_ENTRIES || depth >= MAX_DEPTH) return true;
        let child = resolve(at, entry.name), directory = entry.isDirectory();
        if (entry.isSymbolicLink()) {
          try { child = realpathSync(child); }
          catch (error) {
            if (isMissingError(error.code)) continue;
            return true;
          }
          if (reaches(child)) return true;
          const { info, unreadable } = statFile(child);
          if (unreadable) return true;
          if (!info) continue;
          if (isLockIdentity(info)) return true;
          directory = info.isDirectory();
        } else {
          if (reaches(child)) return true;
          if (!directory && (lockIds.size > 0 || !entry.isFile())) {
            const { info, unreadable } = statFile(child);
            if (unreadable || isLockIdentity(info)) return true;
            if (info?.isDirectory()) directory = true;
          }
        }
        if (directory && !seen.has(child)) {
          seen.add(child);
          pending.push([child, depth + 1]);
        }
      }
    }
    return false;
  };
  const depName = (file, executable) => {
    const name = executable ? basename(file).replace(/\.exe$/i, '') : basename(file, extname(file));
    return (executable || !/\.(rlib|rmeta|a|dylib|so)$/.test(file) ? name : name.replace(/^lib/, '')) + '.d';
  };
  const depFilesOf = (m) => {
    const out = [];
    if (metadata) {
      try { out.push(unitDepInfo(m, workspace, metadata)); return out; } catch { /* fallback to sibling .d */ }
    }
    for (const file of m.filenames ?? []) {
      if (!existsSync(file)) continue;
      const executable = file === m.executable || m.target?.kind?.includes('custom-build');
      for (const cand of [resolve(dirname(file), depName(file, executable)), depInfoOf(file)]) {
        if (existsSync(cand) && !out.includes(cand)) out.push(cand);
      }
    }
    return out;
  };
  const packages = new Map((metadata?.packages ?? []).map(p => [p.id, p]));
  const artifactManifest = new Map(), buildScriptSrc = new Map();
  for (const m of messages) {
    if (m.reason !== 'compiler-artifact' || !m.package_id) continue;
    if (m.manifest_path && !artifactManifest.has(m.package_id)) artifactManifest.set(m.package_id, m.manifest_path);
    if (m.target?.kind?.includes('custom-build') && m.target?.src_path) buildScriptSrc.set(m.package_id, m.target.src_path);
  }
  // Resolve a package's directory from metadata, Cargo's compiler-artifact
  // manifest_path (covering vendored/registry crates absent from `--no-deps`
  // metadata), or its path package ID (v2 first so paths with `)` work).
  const packageDir = m => {
    const manifest = packages.get(m.package_id)?.manifest_path ?? artifactManifest.get(m.package_id);
    if (manifest) return dirname(manifest);
    const id = m.package_id ?? '';
    const url = /^path\+(file:\/\/[^#\s]+)/.exec(id)?.[1] ?? /\(path\+(file:\/\/[^)]+)\)/.exec(id)?.[1];
    return url ? fileURLToPath(url) : null;
  };
  const readers = new Set(), readerPackages = new Set();
  let read = false;
  for (const m of messages) {
    if (m.reason === 'compiler-artifact') {
      for (const dep of depFilesOf(m)) {
        const inputs = rawCompilerPaths(readFileSync(dep, 'utf8'), workspace);
        const checked = inputs.map(path => {
          const at = real(path);
          return { path, at, ...inspectLock(at) };
        });
        const lockInputs = checked.filter(item => item.hit);
        if (!lockInputs.length) continue;
        read = true;
        if (m.package_id) readerPackages.add(m.package_id);
        for (const { path, at, unreadable } of lockInputs) {
          physicalPath(path, readers);
          if (unreadable) readers.add(at);
        }
        for (const path of [m.manifest_path, m.target?.src_path].filter(Boolean)) {
          const at = real(path);
          if (!inspectLock(at).exactLock && existsSync(at)) readers.add(at);
        }
        for (const { at, exactLock, unreadable } of checked) {
          if (!exactLock && (unreadable || existsSync(at))) readers.add(at);
        }
      }
    } else if (m.reason === 'build-script-executed' && m.package_id !== rootPackageId && m.out_dir) {
      const stdout = buildScriptOutput(resolve(m.out_dir, '..'));
      if (!existsSync(stdout)) continue;
      const base = packageDir(m);
      const rerunWatches = [], metaWatches = [];
      let directed = false;
      for (const line of readFileSync(stdout, 'utf8').split(/\r?\n/)) {
        const rerun = /^cargo::?rerun-if-changed=(.*)$/.exec(line);
        if (rerun) {
          directed = true;
          if (base || isAbsolute(rerun[1])) rerunWatches.push(joined(base, rerun[1]));
          continue;
        }
        const meta = /^cargo::?metadata=exact-(?:optional|compat)-input=(.*)$/.exec(line);
        if (meta && (base || isAbsolute(meta[1]))) metaWatches.push(joined(base, meta[1]));
        directed ||= /^cargo::?rerun-if-env-changed=/.test(line);
      }
      // Without a rerun directive Cargo watches the whole package.
      const watches = [...rerunWatches, ...metaWatches];
      if (!directed && base) watches.push(base);
      const watchChecked = watches.map(path => {
        const at = real(path);
        const lockCheck = inspectLock(at);
        const dirLock = !lockCheck.hit && holdsLock(at);
        return { path, at, hit: lockCheck.hit || dirLock, unreadable: lockCheck.unreadable };
      });
      const lockWatches = watchChecked.filter(w => w.hit);
      // A missing `rerun-if-changed` path forces Cargo to rerun this script on
      // every build, so its actual file reads are unknown: retain whole lock.
      const missingRerun = rerunWatches.filter(path => {
        const { info, unreadable } = statFile(real(path));
        return !info && !unreadable;
      });
      if (!lockWatches.length && !missingRerun.length) continue;
      read = true;
      if (m.package_id) readerPackages.add(m.package_id);
      for (const { path, at, unreadable } of lockWatches) {
        physicalPath(path, readers);
        if (unreadable) readers.add(at);
      }
      for (const path of missingRerun) {
        physicalPath(path, readers);
        readers.add(real(path));
      }
      const script = packages.get(m.package_id)?.targets?.find(t => t.kind?.includes('custom-build'))?.src_path ?? buildScriptSrc.get(m.package_id);
      for (const file of [base && resolve(base, 'Cargo.toml'), base && resolve(base, 'build.rs'), script].filter(Boolean)) {
        if (existsSync(file)) readers.add(resolve(file));
      }
    }
  }
  return read ? { files: [...readers].sort(), packages: [...readerPackages].sort() } : null;
}

/** The source inputs of the compiled units that read one of `lockPaths`, or
 * `null` when none does (LLP 1030.007 D3). */
export function lockReadingInputs(messages, workspace, metadata, lockPaths, rootPackageId = null) {
  return lockReadingUnits(messages, workspace, metadata, lockPaths, rootPackageId)?.files ?? null;
}

/** Compiler input paths from rustc dep-info as rustc wrote them, against
 * `workspace`: a `..` stays for the file system to resolve after any link. */
export function rawCompilerPaths(text, workspace) {
  const first = text.replace(/\\\r?\n/g, '').split('\n')[0];
  const at = first.indexOf(': ');
  if (at < 0) throw new Error('rustc dep-info has no dependency rule');
  const paths = []; let word = '', escape = false;
  const dependencies = first.slice(at + 2);
  // Nearly every rule has no escape in it, and a receipt reads three hundred of them, each twice.
  if (!dependencies.includes('\\')) return dependencies.split(/\s+/).filter(Boolean).map(path => joined(workspace, path));
  for (let index = 0; index < dependencies.length; index++) {
    const ch = dependencies[index];
    if (escape) { word += ch; escape = false; }
    // rustc escapes spaces in dep-info but leaves Windows path separators raw.
    else if (ch === '\\' && (process.platform !== 'win32' || /[\s#]/.test(dependencies[index + 1] ?? ''))) escape = true;
    else if (/\s/.test(ch)) { if (word) { paths.push(joined(workspace, word)); word = ''; } }
    else word += ch;
  }
  if (escape) throw new Error('rustc dep-info has a truncated escape');
  if (word) paths.push(joined(workspace, word));
  return paths;
}

export function compilerPaths(text, workspace) {
  return rawCompilerPaths(text, workspace).map(path => resolve(path));
}
// One file under two spellings (macOS's /tmp and /private/tmp, a linked
// checkout) is one file: a path that differs as written is compared as the
// file system resolves it (LLP 1143 D6), and only then, since a receipt reads
// hundreds of rules.
// rustc records relative inputs against Cargo's workspace root, even when
// EXACT_APP_DIR makes the invoking directory a nested app in that workspace.
export function unitDepInfo(message, workspace, metadata) {
  const realPaths = new Map();
  // A path the file system will not resolve (unreadable, a link loop) is compared as written.
  const real = path => { let r = realPaths.get(path); if (r === undefined) { try { r = outputPath(path); } catch { r = path; } realPaths.set(path, r); } return r; };
  const holds = (paths, want) => paths.includes(want) || paths.some(path => real(path) === real(want));
  // Cargo reports copied roots in target_directory and units in build_directory.
  // When the directories nest, the more specific root identifies the file.
  const targetDir = metadata && real(metadata.target_directory), buildDir = metadata && real(metadata.build_directory);
  const intermediate = file => metadata && under(targetDir, real(file))
      && (!under(buildDir, real(file)) || targetDir.length > buildDir.length)
    ? resolve(metadata.build_directory, relative(targetDir, real(file))) : file;
  const source = resolve(message.target.src_path);
  // rustc leaves the single output path raw, but escapes dependency paths.
  // In a build directory copied from another checkout (Cargo still finds its
  // units fresh), each .d file names itself at the same place under the old root.
  let builtAt;
  const names = (dep, candidate) => {
    const output = dep.slice(0, dep.indexOf(': ')), written = resolve(workspace, output);
    if (!holds([written], candidate) && !holds(compilerPaths('unit: ' + output, workspace), candidate)) {
      const tail = metadata && under(buildDir, real(candidate)) && sep + relative(buildDir, real(candidate));
      if (tail && written.endsWith(tail)) builtAt ??= written.slice(0, -tail.length);
      return false;
    }
    return holds(compilerPaths(dep, workspace), source);
  };
  // Only Unix-style library archives/shared libs carry Cargo's `lib` prefix.
  const isCopiedArtifact = path => /\.(wasm|rlib|a|dylib|so|dll)$/.test(path) || (/\.lib$/.test(path) && !/\.dll\.lib$/.test(path));
  const depName = (file, executable) => {
    const name = executable ? basename(file).replace(/\.exe$/i, '') : basename(file, extname(file));
    return (executable || !/\.(rlib|rmeta|a|dylib|so)$/.test(file) ? name : name.replace(/^lib/, '')) + '.d';
  };
  for (const file of message.filenames) {
    if (!buildScriptDir(file) || basename(dirname(file)) !== 'out' || /\.dll\.lib$/.test(file)) continue;
    const executable = file === message.executable || message.target.kind?.includes('custom-build');
    const candidate = resolve(dirname(file), depName(file, executable));
    if (existsSync(candidate) && names(readFileSync(candidate, 'utf8'), candidate)) return candidate;
  }
  const resolveMatch = (matches, targetName) => {
    if (!matches.length) return null;
    let picked;
    if (matches.length === 1) picked = matches[0];
    else {
      const linked = matches.filter(m => m.linked);
      if (linked.length === 1) picked = linked[0];
      else {
        // Cargo's APFS clone carries the unit's modification time at nanosecond precision.
        const copied = matches.filter(m => m.sameMtime);
        if (copied.length === 1) picked = copied[0];
        else throw new Error(`ambiguous rustc unit dep-info for ${targetName}`);
      }
    }
    return existsSync(picked.candidate) && names(readFileSync(picked.candidate, 'utf8'), picked.candidate) ? picked.candidate : false;
  };
  const matchProduct = (product, candidate, selected, file, matches) => {
    if (!existsSync(product)) return;
    const stat = statSync(product, { bigint: true });
    if (stat.size !== selected.size) return;
    const linked = stat.ino !== 0n && stat.ino === selected.ino && stat.dev === selected.dev;
    if (!linked) {
      // Apple archives can be hundreds of MiB. Compare copies one block at a time.
      const a = Buffer.allocUnsafe(Math.min(Number(stat.size), 256 * 1024)), b = Buffer.allocUnsafe(a.length);
      const left = openSync(file, 'r');
      let right;
      try {
        right = openSync(product, 'r');
        for (let at = 0; at < stat.size;) {
          const n = Math.min(readSync(left, a, 0, a.length, at), readSync(right, b, 0, b.length, at));
          if (!n || !a.subarray(0, n).equals(b.subarray(0, n))) return;
          at += n;
        }
      } finally { closeSync(left); if (right !== undefined) closeSync(right); }
    }
    matches.push({ candidate, linked, sameMtime: stat.mtimeNs === selected.mtimeNs });
  };
  // The sibling dep-info of an uplifted artifact is a Cargo summary. Match
  // the product back to rustc's unit, where the dep-info includes env-dep rows.
  const pkg = metadata?.packages?.find(p => p.id === message.package_id);
  const custom = message.target.kind?.includes('custom-build');
  for (const file of message.filenames.filter(path => isCopiedArtifact(path) || path === message.executable || custom)) {
    if (buildScriptDir(file) && basename(dirname(file)) === 'out') continue;
    const folder = dirname(intermediate(file));
    const profile = message.target.kind?.includes('example') ? dirname(folder) : folder;
    const executable = custom || file === message.executable;
    const selected = statSync(file, { bigint: true });
    const extension = executable ? (file.endsWith('.exe') ? '.exe' : '') : extname(file);
    const stem = executable ? message.target.name.replaceAll('-', '_') : basename(file, extension);
    if (pkg) {
      const directory = resolve(profile, 'build', pkg.name);
      if (existsSync(directory)) {
        const matches = [];
        for (const hash of readdirSync(directory)) {
          if (!/^[a-f0-9]{16}$/.test(hash)) continue;
          const out = resolve(directory, hash, 'out');
          if (!existsSync(out)) continue;
          for (const name of [`${stem}${extension}`, `${stem}-${hash}${extension}`]) {
            matchProduct(resolve(out, name), resolve(out, depName(name, executable)), selected, file, matches);
          }
        }
        const found = resolveMatch(matches, message.target.name);
        if (found) return found;
        if (found === false) break;
      }
    }
    // Pre-1.100 Cargo layouts keep build scripts in build/<pkg>-<hash>/ and units in deps/.
    const legacy = custom ? folder : resolve(profile, 'deps');
    if (existsSync(legacy)) {
      const matches = [];
      for (const name of readdirSync(legacy)) {
        if (name !== `${stem}${extension}` && !(name.startsWith(`${stem}-`) && name.endsWith(extension) && /^[a-f0-9]+$/.test(name.slice(stem.length + 1, extension ? -extension.length : undefined)))) continue;
        matchProduct(resolve(legacy, name), resolve(legacy, depName(name, executable)), selected, file, matches);
      }
      const found = resolveMatch(matches, message.target.name);
      if (found) return found;
      if (found === false) break;
    }
  }
  const searched = metadata ? `; searched target directory ${metadata.target_directory}${buildDir !== targetDir ? ` and build directory ${metadata.build_directory}` : ''}` : '';
  const fix = builtAt ? `${metadata.build_directory} was built at ${builtAt}: delete it and build again` : 'rebuild the stale Cargo unit or use a private target directory';
  throw new Error(`no matching rustc unit dep-info for ${message.target.name}${searched}; ${fix}`);
}

/** Rust's canonical source and Cargo's package roots must use the same Windows spelling. */
export const sourcePath = (path, platform = process.platform) => platform === 'win32'
  ? path.replace(/^\\\\\?\\([A-Za-z]:\\)/, '$1').replace(/^\\\\\?\\UNC\\/i, '\\\\') : path;

/** The dep-info Cargo writes beside binary `product`: `<name>.d`, beside
 * `<name>` or `<name>.exe` alike. */
export const depInfoOf = (product) => product.replace(/\.exe$/i, '') + '.d';
// One read per directory for a freshness check. The next check must see manifest edits.
function cargoManifest(dir, manifests) {
  if (!manifests.has(dir)) {
    const path = resolve(dir, 'Cargo.toml');
    manifests.set(dir, existsSync(path) ? Bun.TOML.parse(readFileSync(path, 'utf8')) : null);
  }
  return manifests.get(dir);
}
/** The package directory of a source a dep-info lists: the nearest ancestor
 * holding a `[package]` `Cargo.toml` (skipping workspace-only manifests and
 * build-script outputs under `build/.../out/`). */
export function crateDir(file, manifests = new Map()) {
  if (buildScriptDir(file)) return null;
  for (let at = dirname(resolve(file)); ; at = dirname(at)) {
    if (cargoManifest(at, manifests)?.package) return at;
    if (at === dirname(at)) return null;
  }
}
/** The Cargo unit containing a file under its `out/`. */
export const buildScriptDir = file => /^(.*[\\/]build[\\/][^\\/]+(?:[\\/][0-9a-f]{16}|-[0-9a-f]{16}))[\\/]out[\\/]/.exec(file)?.[1] ?? null;

export const buildScriptOutput = dir => [resolve(dir, 'run/stdout'), resolve(dir, 'output')].find(existsSync) ?? resolve(dir, 'run/stdout');

/** Manifests and locks are Cargo inputs even though rustc does not list them. */
function manifestInputs(dirs, manifests) {
  const inputs = new Set();
  for (const dir of dirs) {
    inputs.add(resolve(dir, 'Cargo.toml'));
    let workspace = dir;
    const declared = cargoManifest(dir, manifests)?.package?.workspace;
    if (declared) workspace = resolve(dir, declared);
    else for (let at = dir; ; at = dirname(at)) {
      if (cargoManifest(at, manifests)?.workspace) { workspace = at; break; }
      if (at === dirname(at)) break;
    }
    inputs.add(resolve(workspace, 'Cargo.toml'));
    const lock = resolve(workspace, 'Cargo.lock');
    if (existsSync(lock)) inputs.add(lock);
  }
  return [...inputs];
}

/** Whether `product` is newer than everything Cargo's dep-info `dep` says
 * it was built from, its manifests and locks, and what the build scripts declared
 * (`cargo:rerun-if-changed`, beside each `out/` it read). */
export function fresh(product, dep, also = []) {
  try {
    const text = readFileSync(dep, 'utf8');
    const files = text.slice(text.indexOf(': ') + 2).trim().split(/(?<!\\)\s+/).map(f => f.replace(/\\ /g, ' '));
    // A build script's relative paths are its package's: the package is
    // found by name among the crate roots the dep-info lists.
    const roots = new Set(), packageManifests = new Map();
    for (const f of files) {
      const dir = crateDir(f, packageManifests);
      if (dir) roots.add(dir);
    }
    const built = statSync(product).mtimeMs;
    // A build that backdates `product` to its start still lets build scripts write
    // `out/` before Cargo writes `dep`, while catching later edits to `out/` and
    // any source or `rerun-if-changed` edit made during the build.
    const finished = Math.max(built, statSync(dep).mtimeMs);
    // A directory is watched whole, as Cargo scans one.
    const newerThan = (f, limit) => { const st = statSync(f); return st.mtimeMs > limit || (st.isDirectory() && readdirSync(f).some(n => newerThan(resolve(f, n), limit))); };
    const newer = f => newerThan(f, built);
    if ([...also, ...manifestInputs(roots, packageManifests)].some(newer)) return false;
    const byName = Map.groupBy(roots, dir => packageManifests.get(dir).package.name);
    for (const o of new Set(files.map(buildScriptDir).filter(Boolean))) {
      const name = /[\\/]build[\\/]([^\\/]+?)(?:-[0-9a-f]{16}|[\\/][0-9a-f]{16})$/.exec(o)?.[1];
      const dirs = byName.get(name);
      const output = buildScriptOutput(o);
      for (const [, path] of readFileSync(output, 'utf8').matchAll(/^cargo:(?::)?rerun-if-changed=(.+)$/gm)) {
        if (isAbsolute(path) ? newer(path) : !dirs || dirs.some(dir => newer(resolve(dir, path)))) return false;
      }
    }
    return !files.some(f => newerThan(f, buildScriptDir(f) ? finished : built));
  } catch { return false; }
}

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const CONTRACT = resolve(ROOT, 'target/debug', `contract${EXE}`);

const bindingRecords = stdout => stdout.split('\n').flatMap(line => {
  const match = /^cargo::?metadata=exact-rust-(shapes|modules)=(.+)$/.exec(line);
  return match ? [{ ...JSON.parse(match[2]), kind: match[1] }] : [];
});

/** Contract reads are dev-loop inputs, separate from Cargo's generated Rust watch. */
export function rustBindingInputs(stdout) {
  return bindingRecords(stdout).flatMap(record => [record.source,
    ...(record.inputs && existsSync(record.inputs) ? JSON.parse(readFileSync(record.inputs, 'utf8')) : [])]);
}

function writeBindingOutput(path, text) {
  try {
    if (readFileSync(path, 'utf8') === text) return;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  const temp = `${path}.${randomUUID()}.tmp`;
  try { writeFileSync(temp, text, { flag: 'wx' }); renameSync(temp, path); }
  finally { rmSync(temp, { force: true }); }
}

/** `contract <command> <source>` for a binding record: the checkout's compiler when built, else Cargo's run of it. */
function contractRun(command, source, env, compiler = CONTRACT) {
  const built = freshCompiler(compiler);
  return spawnSync(built ? compiler : 'cargo', built ? [command, source]
    : ['run', '-q', '-p', 'contract', '--bin', 'contract', '--', command, source], {
    cwd: ROOT, env: { ...env, CARGO_TARGET_DIR: resolve(ROOT, 'target'), EXACT_ROOT: ROOT },
    encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  });
}
const generate = (record, env, compiler) => contractRun(record.kind === 'modules' ? 'module-rust' : 'rust', record.source, env, compiler);

/** What the build script whose Cargo output is `output` would generate into `file` (its `shapes.rs` or
 * `modules.rs`) from the Contract as it is now, writing nothing: `{ text }`, `{ error }` with what the compiler
 * said, `{ stale: true }` when the checkout's compiler would first have to be built, or null when that output
 * declares no such generated file. */
export function generatedBinding(output, file, env = process.env, compiler = CONTRACT) {
  const kind = basename(file, '.rs'), record = bindingRecords(readFileSync(output, 'utf8')).find(r => r.kind === kind);
  if (!record) return null;
  if (!freshCompiler(compiler)) return { stale: true };
  const result = generate(record, env, compiler);
  return result.status === 0 ? { text: result.stdout } : { error: (result.stderr || result.error?.message || `contract exited ${result.status}`).trim() };
}

/** Refresh a data crate's generated Rust before checking Cargo's inputs.
 * The build script declares this projection in its stdout; unrelated watches
 * still belong to Cargo. Unchanged bindings retain their bytes and mtime. */
export function refreshRustBindings(output, env = process.env, packages = null) {
  const stdout = readFileSync(output, 'utf8');
  const records = bindingRecords(stdout);
  for (const record of records) {
    if (packages && !packages.has(resolve(record.package))) continue;
    const unitDir = basename(dirname(output)) === 'run' ? dirname(dirname(output)) : dirname(output);
    const path = resolve(unitDir, 'out', `${record.kind}.rs`);
    const run = command => contractRun(command, record.source, env);
    // This graph can change while the generated Rust stays identical. Cargo's
    // stdout then stays unchanged, so the watcher reads the refreshed sidecar.
    if (record.inputs) {
      const graph = run('sources');
      if (graph.stdout) {
        const { sources, consulted } = JSON.parse(graph.stdout);
        const paths = [...new Set([record.source, ...sources.map(s => s.path).filter(isAbsolute), ...consulted])].sort();
        writeBindingOutput(record.inputs, JSON.stringify(paths));
      }
    }
    const result = generate(record, env);
    if (result.status !== 0) {
      // A previous configuration can name a removed or invalid entry. A missing
      // watched output makes Cargo run the generator selected by this build;
      // that generator reports errors for an entry that is still selected.
      rmSync(path, { force: true });
      continue;
    }
    writeBindingOutput(path, result.stdout);
  }
}

/** Refresh only build scripts in this Cargo graph. */
export function refreshCargoRustBindings(targetDir, target, profile, packages, env, buildDir = targetDir) {
  const roots = new Set(packages.map(pkg => resolve(dirname(pkg.manifest_path))));
  const names = new Set(packages.map(pkg => pkg.name));
  const directory = profile === 'dev' ? 'debug' : profile;
  const builds = new Set([targetDir, buildDir].filter(Boolean).flatMap(root => [resolve(root, target, directory, 'build'), resolve(root, directory, 'build')]));
  for (const build of builds) {
    if (!existsSync(build)) continue;
    for (const entry of readdirSync(build, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const path = resolve(build, entry.name);
      const dirs = names.has(entry.name)
        ? readdirSync(path).filter(hash => /^[0-9a-f]{16}$/.test(hash)).map(hash => resolve(path, hash))
        : /-[0-9a-f]{16}$/.test(entry.name) && names.has(entry.name.replace(/-[0-9a-f]{16}$/, '')) ? [path] : [];
      for (const dir of dirs) {
        const output = buildScriptOutput(dir);
        if (existsSync(output)) refreshRustBindings(output, env, roots);
      }
    }
  }
}

/** What `buildBake` does before its Cargo, for a build that runs Cargo on `workspace` itself (the Linux host's, and
 * Android's headless one): each data crate's generated Rust refreshed, then EXACT_RUST_BINDINGS set in `env`. The
 * crate's build script then watches that output rather than the Contract, so an edit that leaves it unchanged
 * rebuilds no data crate. Every package is refreshed, not only the members: a data crate can be a dependency. Set
 * without a refresh, the variable would have Cargo compile a crate against an earlier Contract's shapes, so it is
 * cleared until the refresh has run: a build without it reruns the crate's build script. */
export function refreshWorkspaceBindings(workspace, target, profile, env) {
  delete env.EXACT_RUST_BINDINGS;
  const listed = spawnSync('cargo', ['metadata', '--offline', '--format-version', '1'], { cwd: workspace, env, encoding: 'utf8', maxBuffer: 256 << 20 });
  if (listed.status !== 0) return; // the build names what Cargo refused
  const { packages, build_directory } = JSON.parse(listed.stdout);
  refreshCargoRustBindings(env.CARGO_TARGET_DIR, target, profile, packages, env, build_directory);
  env.EXACT_RUST_BINDINGS = '1';
}

/** `fresh`, for a compiler binary: also stale after an edit to the lockfile
 * or to the manifest of the workspace or of any crate it was built from. */
export function freshCompiler(product) {
  return fresh(product, depInfoOf(product), [resolve(ROOT, 'Cargo.lock'), resolve(ROOT, 'Cargo.toml')]);
}

function targetMatchesWasm32(target) {
  if (!target) return true;
  if (target === 'wasm32-unknown-unknown') return true;
  if (/not\s*\(\s*target_arch\s*=\s*"wasm32"\s*\)/.test(target)) return false;
  if (/\b(?:unix|windows|macos|ios|tvos|android|linux|target_os|target_vendor|target_family)\b/.test(target)) return false;
  return /\bwasm32\b/.test(target);
}

/** Whether `rootId`'s normal `wasm32-unknown-unknown` dependency graph pulls in
 * `getrandom` 0.3 or 0.4, so the build should pass `--cfg getrandom_backend="custom"`
 * without forcing unused `exact_data` imports into modules that never call `getrandom`
 * (LLP 1069.005 D5, expo/exact#2840). */
export function usesWasmGetrandom(metadata, rootId = metadata?.resolve?.root) {
  const nodes = new Map((metadata?.resolve?.nodes ?? []).map(n => [n.id, n]));
  const pkgs = new Map((metadata?.packages ?? []).map(p => [p.id, p]));
  const seen = new Set(), stack = rootId ? [rootId] : [...(metadata?.workspace_members ?? [])];
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    const pkg = pkgs.get(id);
    if (pkg?.name === 'getrandom' && /^0\.[34]\./.test(pkg.version)) return true;
    for (const dep of nodes.get(id)?.deps ?? []) {
      if (dep.dep_kinds?.some(k => k.kind === null && targetMatchesWasm32(k.target))) stack.push(dep.pkg);
    }
  }
  return false;
}
