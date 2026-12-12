import { spawn, spawnSync } from 'node:child_process';
import { existsSync, lstatSync, readdirSync, readFileSync, readlinkSync, realpathSync, statSync, watch } from 'node:fs';
import { basename, dirname, isAbsolute, relative, resolve } from 'node:path';
import { within } from '../../scripts/paths.mjs';

import { bakeOutput, readBuilds } from '../../scripts/app.mjs';
import { parseJson, stringifyExactJson } from '../../scripts/deploy-signing.mjs';

const cachedReceiptIdentity = new WeakMap();

/** The receipts a dev loop admits native clients by. A dev loop bakes the web into
 * its own EXACT_BAKE_OUTPUT, and every native build, `dev`'s launches included
 * (dev-keys.mjs), writes to the app's usual folder, so the web receipt comes from the
 * first and the native ones from the second. */
export function readDevBuilds(app, env = process.env) {
  if (!env.EXACT_BAKE_OUTPUT) return readBuilds(app, env);
  const { EXACT_BAKE_OUTPUT, ...usual } = env;
  const web = (r) => r.compat.inputs.platform === 'web';
  return [...readBuilds(app, env).filter(web), ...readBuilds(app, usual).filter((r) => !web(r))];
}

/** A `readDevBuilds` reader that caches parsed `*.build.json` receipts by file metadata
 * (`dev:ino:size:mtimeNs:ctimeNs`) so generations and `/exact.json` requests do not
 * re-read or re-serialize unchanged native build receipts. */
export function createDevBuildsReader({ exists = existsSync, readdir = readdirSync, stat = statSync, readFile = readFileSync } = {}) {
  const byDir = new Map();
  const readDir = (directory, appId) => {
    if (!exists(directory)) {
      byDir.delete(directory);
      return [];
    }
    const prev = byDir.get(directory);
    const next = new Map();
    const out = [];
    for (const name of readdir(directory)) {
      if (!name.endsWith('.build.json')) continue;
      const full = resolve(directory, name);
      const info = stat(full, { bigint: true });
      const stamp = [info.dev, info.ino, info.size, info.mtimeNs, info.ctimeNs].join(':');
      let entry = prev?.get(name);
      if (entry?.stamp !== stamp) {
        const receipt = parseJson(readFile(full, 'utf8'));
        cachedReceiptIdentity.set(receipt, null);
        entry = { stamp, receipt };
      }
      next.set(name, entry);
      if (entry.receipt.version === 1 && entry.receipt.compat?.inputs?.app === appId) out.push(entry.receipt);
    }
    byDir.set(directory, next);
    return out;
  };
  return (app, env = process.env) => {
    if (!env.EXACT_BAKE_OUTPUT) return readDir(bakeOutput(app, env), app.id);
    const { EXACT_BAKE_OUTPUT, ...usual } = env;
    const web = (r) => r.compat.inputs.platform === 'web';
    return [...readDir(bakeOutput(app, env), app.id).filter(web), ...readDir(bakeOutput(app, usual), app.id).filter((r) => !web(r))];
  };
}
// Resource inventories include empty directories, hidden entries and links;
// compiler directory filters would omit some of these binary inputs.
export function nativeResourceInputs(build) {
  const { nativeResourceApp, metadata } = build.binary;
  return nativeResourceApp ? (metadata?.nativeResources ?? []).map(entry => ({
    path: resolve(nativeResourceApp.dir, entry.from, entry.name), directory: !!entry.directory,
  })) : [];
}

/** What a dev loop watches for its native build receipts: their resource
 * directories, the files a native build reads, and the subset of those paths
 * and the receipts' directories, missing and optional inputs that lie in
 * skipped trees (`outside`). A change to that subset can only invalidate cached
 * native admission (`cacheBuildInputs`), because nothing else watches it. Cargo's
 * registry and git sources (`cargo`) are left out: Cargo never rebuilds them on
 * an edit. */
export function nativeWatchPaths(receipts, outside, cargo) {
  const resources = receipts.flatMap(nativeResourceInputs);
  const directories = new Set(resources.filter(r => r.directory).map(r => r.path));
  const native = receipts.filter(r => r.compat?.inputs?.platform !== 'web');
  const files = [...resources.filter(r => !r.directory).map(r => r.path), ...native.flatMap(r => [...r.binary.inputs, ...(r.binary.links ?? [])].map(f => f.path))];
  const nativeOnly = new Set([...files, ...directories, ...native.flatMap(r => [...r.binary.missing, ...(r.optionalInputs ?? []), ...r.binary.directories.map(d => d.path)])]
    .filter(p => outside(p) && !cargo(p)));
  return { directories, files, nativeOnly };
}

// Receipt validation reads the full native graph only after an input event or
// a changed receipt. The compiler's metadata polls cover lost notifications.
export function cacheBuildInputs(validate, serialize = stringifyExactJson) {
  const records = new Map();
  return {
    pending(build) {
      const key = build.compat.target + '/' + build.compat.id;
      let identity;
      if (cachedReceiptIdentity.has(build)) {
        identity = cachedReceiptIdentity.get(build);
        if (identity == null) {
          identity = serialize([build.binary, build.settings, build.optionalInputs]);
          cachedReceiptIdentity.set(build, identity);
        }
      } else {
        identity = serialize([build.binary, build.settings, build.optionalInputs]);
      }
      let record = records.get(key);
      if (record?.identity !== identity) {
        const resources = nativeResourceInputs(build);
        record = {identity, files: new Set([...build.binary.inputs, ...(build.binary.links ?? []), ...resources.filter(r => !r.directory)].map(f => f.path)),
          roots: [...build.binary.missing, ...(build.optionalInputs ?? []), ...build.binary.directories.map(d => d.path), ...resources.filter(r => r.directory).map(r => r.path)]};
        records.set(key, record);
      }
      return record.pending ??= validate(build);
    },
    invalidate(path) {
      for (const record of records.values()) {
        if (record.files.has(path) || record.roots.some(root => within(root, path) || within(path, root))) delete record.pending;
      }
    },
    retain(builds) {
      const keys = new Set(builds.map(b => b.compat.target + '/' + b.compat.id));
      for (const key of records.keys()) if (!keys.has(key)) records.delete(key);
    },
  };
}

// Direct file watchers avoid recursive-directory event coalescing on macOS.
// The directory watcher discovers new paths; file metadata suppresses its
// delayed duplicate events. Bounds match the producer's byte limits, with a
// finite traversal/descriptor budget for the development watcher itself.
export function watchModuleSources(directory, ignore, changed) {
  const files = new Map();
  let identity = '', refusal = null, closed = false, queued = false;
  const metadata = stat => [stat.dev,stat.ino,stat.size,stat.mtimeNs,stat.ctimeNs].join(':');
  const rescan = () => {
    if (closed || queued) return;
    queued = true;
    queueMicrotask(() => { queued = false; if (!closed) scan(true); });
  };
  function scan(notify) {
    const next = new Map(), state = [];
    let entries = 0, bytes = 0;
    try {
      const rootStat = lstatSync(directory);
      if (!rootStat.isDirectory() || rootStat.isSymbolicLink()) throw new Error('module source root is not a regular directory');
      function walk(at, prefix = '', depth = 0) {
        if (depth > 64) throw new Error('module watcher source graph is too deep');
        for (const entry of readdirSync(at, { withFileTypes: true })) {
          const name = prefix + entry.name;
          if (ignore(name)) continue;
          if (++entries > 4096) throw new Error('module watcher source graph exceeds 4096 entries');
          const path = resolve(directory, name), stat = lstatSync(path, { bigint: true });
          // A link is what it leads to: retargeting it is an edit.
          if (stat.isSymbolicLink()) {
            let target = '';
            try { const to = statSync(path, { bigint: true }); target = `${readlinkSync(path)}:${metadata(to)}:${to.dev}:${to.ino}`; } catch { target = 'dangling'; }
            state.push([name, `symlink:${target}`]);
            continue;
          }
          if (stat.isDirectory()) { walk(path,name+'/',depth+1); continue; }
          // A design (`.forma`) is a source: a value-only edit goes as a batch (LLP 1121 stage 4).
          if (!/\.(ts|contract|json|forma)$/.test(name) && !['.exact/backend-origin', '.env.local', '.env'].includes(name)) continue;
          if (!stat.isFile()) { state.push([name,'not-regular']); continue; }
          bytes += Number(stat.size);
          if (stat.size > 16n*1024n*1024n || bytes > 64*1024*1024 || next.size >= 2048) throw new Error('module watcher source graph exceeds its file/byte budget');
          const stamp = metadata(stat);
          next.set(path,{ stamp, inode:stat.dev+':'+stat.ino });
          state.push([name,stamp]);
        }
      }
      walk(directory);
      for (const [path, old] of files) if (!next.has(path) || next.get(path).inode !== old.inode) { old.watch.close(); files.delete(path); }
      for (const [path, record] of next) {
        const old = files.get(path);
        const handle = old?.watch ?? watch(path, rescan);
        if (!old) handle.on('error',()=>{handle.close();if(files.get(path)?.watch===handle)files.delete(path);rescan();});
        files.set(path,{ ...record,watch:handle });
      }
      const value = JSON.stringify(state.sort(([a],[b])=>a<b?-1:a>b?1:0));
      const different = value !== identity || refusal !== null;
      identity = value; refusal = null;
      if (notify && different) changed(null);
    } catch (error) {
      const different = refusal?.message !== error.message;
      refusal = error;
      if (notify && different) changed(error);
    }
  }
  const rootStat = lstatSync(directory);
  if (!rootStat.isDirectory() || rootStat.isSymbolicLink()) throw new Error('module source root is not a regular directory');
  scan(false);
  const directoryWatch = watch(directory,{recursive:true},(_event,name)=>{ if(!name || !ignore(String(name))) rescan(); });
  directoryWatch.on('error',error=>{refusal=error;changed(error);});
  // FSEvents delivery is not guaranteed: Bun 1.4.2's fs.watch on macOS can
  // report a save minutes late or never (oven-sh/bun#43870). A stat poll of
  // the same identity bounds edit → plan at the compiler-input watcher's
  // 100 ms, whatever the watchers deliver; a no-change scan is a few lstats.
  const poll = setInterval(() => scan(true), 100);
  poll.unref?.();
  return { get error(){return refusal;}, close(){closed=true;clearInterval(poll);directoryWatch.close();for(const file of files.values())file.watch.close();files.clear();} };
}

/** Find an input under `base` that moved since `since`, used when a recursive watcher delivers a nameless
 * overflow event (such as Windows `ReadDirectoryChangesW` during writes under `target/`). Known `sources`
 * that existed at the last build are checked first (catching deletions and symlinked inputs without false
 * positives on absent optional paths), then non-skipped files and subdirectories under `base` without
 * descending into ignored subtrees or symlinks. Returns the moved path or null. */
export function findMovedInput(base, since, { movedSince, sources = [], skipSource = () => false, skipDir = () => false, isSkipped = () => false } = {}) {
  for (const source of sources) {
    if (within(base, source) && !skipSource(source) && movedSince(source, since)) return source;
  }
  // Surviving entries: an old dangling symlink checks only its own link metadata, not its missing target.
  const entryMoved = (full) => {
    try {
      const entry = lstatSync(full), now = Date.now() + 1;
      const stats = [entry];
      if (entry.isSymbolicLink()) { try { stats.push(statSync(full)); } catch { /* dangling link */ } }
      return stats.some((s) => [s.mtimeMs, s.ctimeMs].some((t) => t >= since && t <= now));
    } catch { return false; }
  };
  const walk = (dir, prefix) => {
    let entries;
    try { entries = readdirSync(dir, { withFileTypes: true }); }
    catch { return dir === base ? base : null; }
    for (const entry of entries) {
      const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
      const full = resolve(dir, entry.name);
      if (entry.isDirectory()) {
        if (skipDir(rel, full)) continue;
        const found = walk(full, rel);
        if (found) return found;
        // Deleting an untracked file inside a non-skipped subdirectory updates that directory's mtime.
        if (entryMoved(full)) return full;
        continue;
      }
      if (isSkipped(rel, full)) continue;
      if (entryMoved(full)) return full;
    }
    return null;
  };
  return walk(base, '');
}

/** Compare one directory's entries as well as listening for notifications.
 * Missing roots stay polled; an empty name invalidates the root itself.
 * A callback returning false defers the snapshot until a later scan. */
export function watchDirectoryInputs(directory, changed, { readNames = readdirSync, ignore = () => false } = {}) {
  let entries = new Map(), closed = false, queued = false;
  const metadata = path => {
    try {
      const stat = lstatSync(path, { bigint: true });
      // Directory mtimes change on child saves and would widen GPU-only rebuilds.
      return stat.isDirectory() ? `directory:${stat.dev}:${stat.ino}:${stat.mode}`
        : ['file', stat.dev, stat.ino, stat.mode, stat.size, stat.mtimeNs, stat.ctimeNs].join(':');
    } catch { return null; }
  };
  function scan(notify, namesChanged = false) {
    if (closed) return;
    const next = new Map([['', metadata(directory)]]);
    try {
      for (const name of readNames(directory)) {
        if (ignore(name)) continue;
        next.set(name, metadata(resolve(directory, name)));
      }
    } catch { /* Root identity still reports disappearance or a change of type. */ }
    const changes = entries.get('') !== next.get('') ? ['']
      : [...new Set([...entries.keys(), ...next.keys()])].filter(name => (!namesChanged || (entries.has(name) && next.has(name))) && entries.get(name) !== next.get(name));
    const previous = entries;
    entries = next;
    if (notify) for (const name of changes) if (changed(name) === false) entries = previous;
  }
  const rescan = () => {
    if (closed || queued) return;
    queued = true;
    queueMicrotask(() => { queued = false; scan(true); });
  };
  scan(false);
  let watcher = null;
  try {
    watcher = watch(directory, rescan);
    watcher.on('error', () => { watcher?.close(); watcher = null; });
  } catch { /* Polling also discovers roots that do not exist yet. */ }
  const poll = setInterval(() => scan(true), 100);
  poll.unref?.();
  // Reconcile a new subscription while still reporting edits to names both sets contain.
  return { updateNames() { scan(true, true); }, close() { closed = true; clearInterval(poll); watcher?.close(); entries.clear(); } };
}

export function emptyContractGraph() {
  return { files: new Set(), dirs: new Set(), shallow: [], sources: new Set() };
}

/** Parse `contract sources` JSON into watched package files, directories, link parents and absolute sources (LLP 1091 D10). */
export function parseContractGraph(stdout) {
  const nearest = (path) => { while (!existsSync(path) && dirname(path) !== path) path = dirname(path); return path; };
  try {
    const graph = JSON.parse(stdout);
    const files = new Set([...graph.sources.filter(s => s.origin === 'package').map(s => s.path), ...graph.consulted]);
    // Either separator: `contract sources` prints the platform's paths.
    const under = (d, root) => { const r = relative(root, d); return r === '' || (!r.startsWith('..') && !isAbsolute(r)); };
    const inside = d => graph.packages.some(p => under(d, p.root)) || /(^|[\\/])node_modules([\\/]|$)/.test(d)
      || graph.consulted.some(c => basename(c) === 'package.json' && dirname(c) === d);
    // Watched where they really are: a watch root that is a link is refused.
    const real = d => { try { return realpathSync(d); } catch { return d; } };
    const dirs = new Set([...graph.packages.map(p => p.root), ...graph.consulted.map(c => nearest(dirname(c))).filter(inside)].map(real));
    const shallow = new Map();
    for (const c of graph.consulted) {
      const match = [...c.matchAll(/[\\/]node_modules[\\/]/g)].pop();
      if (match) {
        const parent = c.slice(0, match.index);
        if (!existsSync(resolve(parent, 'node_modules')) && existsSync(parent)) shallow.set(`${parent}\0node_modules`, [parent, 'node_modules']);
      }
      for (let dir = dirname(c); dirname(dir) !== dir; dir = dirname(dir)) {
        try { if (lstatSync(dir).isSymbolicLink()) shallow.set(`${dirname(dir)}\0${basename(dir)}`, [dirname(dir), basename(dir)]); } catch {}
      }
    }
    const sources = new Set([...graph.sources.filter(s => isAbsolute(s.path)).map(s => s.path), ...graph.consulted]);
    return { files, dirs, shallow: [...shallow.values()], sources };
  } catch { return emptyContractGraph(); }
}

/** Read `contract sources` once synchronously before listening, then refresh off the event loop so
 * generation announcements and HTTP responses flush without waiting for `cargo run`. */
export function createContractGraphReader({
  contractPath,
  root,
  env,
  spawnChild = spawn,
  spawnSyncChild = spawnSync,
  spawnOptions = {},
  stopChild = child => { try { child.kill('SIGKILL'); } catch {} },
}) {
  let latest = emptyContractGraph(), inFlight = null, scheduled = null, dirty = false, closed = false;
  const listeners = new Set();
  const args = () => ['run', '-q', '-p', 'contract', '--', 'sources', typeof contractPath === 'function' ? contractPath() : contractPath];
  const start = () => {
    scheduled = null;
    if (closed || inFlight) return;
    let stdout = '';
    const child = spawnChild('cargo', args(), { cwd: root, env, stdio: ['ignore', 'pipe', 'ignore'], ...spawnOptions });
    inFlight = child;
    child.stdout?.on('data', chunk => { stdout += chunk; });
    const finish = () => {
      if (inFlight !== child) return;
      inFlight = null;
      if (closed) return;
      if (stdout.trim()) latest = parseContractGraph(stdout);
      const pending = [...listeners];
      if (!dirty) listeners.clear();
      for (const listener of pending) listener(latest);
      if (dirty && !closed) { dirty = false; start(); }
    };
    child.once('error', finish);
    child.once('close', finish);
  };
  return {
    current: () => latest,
    readSync() {
      const r = spawnSyncChild('cargo', args(), { cwd: root, env, encoding: 'utf8' });
      latest = parseContractGraph(r.stdout ?? '');
      return latest;
    },
    refresh(onGraph) {
      if (closed) return;
      if (onGraph) listeners.add(onGraph);
      if (inFlight) { dirty = true; return; }
      if (!scheduled) scheduled = setImmediate(start);
    },
    close() {
      closed = true;
      clearImmediate(scheduled); scheduled = null;
      dirty = false; listeners.clear();
      const child = inFlight; inFlight = null;
      if (child) void stopChild(child);
    },
  };
}
