import { dlopen, FFIType, ptr, read } from 'bun:ffi';
import { createHash } from 'node:crypto';
import { closeSync, constants, copyFileSync, cpSync, existsSync, fstatSync, lstatSync, mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmdirSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { constants as os, tmpdir } from 'node:os';
import nodePath, { basename, dirname, isAbsolute, join, parse, relative, resolve, sep } from 'node:path';
import { takeLock } from '../host/web/build-lock.mjs';
import { within } from './paths.mjs';

export const WEB_OUTPUT_MARK = '.exact-web-output';
const MISSING = Symbol('missing');
const MAX_SYMLINK_HOPS = 40;
export const webBuildPath = (cwd, arg) => ({ arg, path: resolve(cwd, arg) });

/** Resolve existing ancestor links without dereferencing the leaf output entry. */
export function resolveOutputParent(at) {
  const rest = [];
  if (dirname(at) !== at) { rest.unshift(basename(at)); at = dirname(at); }
  while (!existsSync(at) && dirname(at) !== at) { rest.unshift(basename(at)); at = dirname(at); }
  return resolve(realpathSync.native(at), ...rest);
}

export function webPathArgument(args, cwd, flag) {
  const index = args.indexOf(flag);
  if (index < 0) return null;
  const arg = args[index + 1];
  if (!arg || arg.startsWith('--')) { console.error(`${flag} needs a path`); process.exit(2); }
  if (args.includes(flag, index + 1)) { console.error(`${flag} may be given only once`); process.exit(2); }
  return webBuildPath(cwd, arg);
}

function lstatOptional(path) {
  try { return lstatSync(path, { bigint: true }); }
  catch (error) { if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return null; throw error; }
}

function statOptional(path) {
  try { return statSync(path, { bigint: true }); }
  catch (error) { if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return null; throw error; }
}

const hasNodeId = info => Boolean(info && info.ino);
const sameNode = (a, b) => hasNodeId(a) && hasNodeId(b) && a.dev === b.dev && a.ino === b.ino;
const UTF8_STRICT = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const DOT = Buffer.from('.'), DOTDOT = Buffer.from('..'), NUL = Buffer.from([0]);
const MAX_STRING_PATH = process.platform === 'darwin' ? 900 : 3800;

function decodeUtf8Exact(buf) {
  try { return UTF8_STRICT.decode(buf); } catch { return null; }
}

/** If `descendant` is `ancestor` or under it by directory identity (`dev`/`ino`), return the first component beneath
 * `ancestor` (or `''` when equal); otherwise `null`. Case-sensitive Windows directories (`App` vs `APP`) stay distinct
 * while case-insensitive volumes match. Falls back to `within` when the filesystem reports no inode. */
export function firstSegmentUnder(ancestor, descendant, pathMod = nodePath) {
  const ancInfo = statOptional(ancestor);
  if (!ancInfo) return null;
  if (!hasNodeId(ancInfo)) {
    return within(ancestor, descendant, pathMod) ? pathMod.relative(ancestor, descendant).split(pathMod.sep)[0] : null;
  }
  let cur = descendant, lastPart = '';
  for (;;) {
    const info = statOptional(cur);
    if (info) {
      if (!hasNodeId(info)) {
        return within(ancestor, descendant, pathMod) ? pathMod.relative(ancestor, descendant).split(pathMod.sep)[0] : null;
      }
      if (sameNode(info, ancInfo)) return lastPart;
    }
    const parent = pathMod.dirname(cur);
    if (parent === cur) return null;
    lastPart = pathMod.basename(cur);
    cur = parent;
  }
}

/** Whether `ancestor` is `descendant` or holds it, comparing ancestor directory identities. */
export const containsPath = (ancestor, descendant, pathMod = nodePath) => firstSegmentUnder(ancestor, descendant, pathMod) !== null;

function splitComponents(tail, slash) {
  const parts = tail.split(slash).filter(Boolean);
  const collapsed = [];
  for (let i = 0; i < parts.length; i++) {
    if (parts[i] === '.' && i < parts.length - 1) continue;
    collapsed.push(parts[i]);
  }
  return collapsed;
}

function splitBufferComponents(buf) {
  const parts = [];
  let start = 0;
  for (let i = 0; i <= buf.length; i++) {
    if (i < buf.length && buf[i] !== 0x2f) continue;
    if (i > start) parts.push(buf.subarray(start, i));
    start = i + 1;
  }
  const collapsed = [];
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].equals(DOT) && i < parts.length - 1) continue;
    collapsed.push(parts[i]);
  }
  return collapsed;
}

function openDirHandle(path, expectedInfo = null) {
  const flags = constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_DIRECTORY;
  let fd;
  try { fd = openSync(path, flags); }
  catch (error) {
    if (error.code === 'EACCES' && (process.platform === 'darwin' || process.platform === 'linux')) {
      const searchFlags = (process.platform === 'darwin' ? 0x40000000 : 0x200000) | constants.O_NOFOLLOW | constants.O_DIRECTORY;
      try { fd = openSync(path, searchFlags); } catch { return null; }
    } else if (error.code === 'ENOENT' || error.code === 'ENOTDIR' || error.code === 'ELOOP') {
      return null;
    } else {
      throw error;
    }
  }
  try {
    const info = fstatSync(fd, { bigint: true });
    if (!info.isDirectory() || (expectedInfo && hasNodeId(expectedInfo) && !sameNode(info, expectedInfo))) {
      closeSync(fd);
      return null;
    }
    return { fd, info };
  } catch (error) {
    closeSync(fd);
    throw error;
  }
}

let dirAtApi;
function posixDirAt() {
  if (dirAtApi !== undefined) return dirAtApi;
  if (process.platform !== 'darwin' && process.platform !== 'linux') return (dirAtApi = null);
  const errnoSym = process.platform === 'darwin' ? '__error' : '__errno_location';
  const { symbols } = dlopen(process.platform === 'darwin' ? '/usr/lib/libSystem.B.dylib' : 'libc.so.6', {
    openat: { args: [FFIType.i32, FFIType.ptr, FFIType.i32], returns: FFIType.i32 },
    readlinkat: { args: [FFIType.i32, FFIType.ptr, FFIType.ptr, FFIType.u64], returns: FFIType.i64 },
    [errnoSym]: { args: [], returns: FFIType.ptr },
  });
  const errno = () => read.i32(symbols[errnoSym](), 0);
  const O_DIR_NOFOLLOW = constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_DIRECTORY;
  const O_SEARCH_NOFOLLOW = (process.platform === 'darwin' ? 0x40000000 : 0x200000) | constants.O_NOFOLLOW | constants.O_DIRECTORY;
  const openAtDir = (dirFd, nameBuf) => {
    if (nameBuf.includes(0)) return { kind: 'error', reason: 'invalid path byte' };
    const cName = Buffer.concat([nameBuf, NUL]);
    let fd = symbols.openat(dirFd, ptr(cName), O_DIR_NOFOLLOW);
    let err = fd < 0 ? errno() : 0;
    if (fd < 0 && err === os.errno.EACCES) {
      fd = symbols.openat(dirFd, ptr(cName), O_SEARCH_NOFOLLOW);
      err = fd < 0 ? errno() : 0;
    }
    if (fd >= 0) {
      try { return { kind: 'dir', fd, info: fstatSync(fd, { bigint: true }) }; }
      catch (error) { closeSync(fd); throw error; }
    }
    return { kind: 'err', err };
  };
  const readLinkAt = (dirFd, nameBuf) => {
    if (nameBuf.includes(0)) return { kind: 'error', reason: 'invalid path byte' };
    const cName = Buffer.concat([nameBuf, NUL]);
    for (let size = 4096; size <= 65536; size *= 2) {
      const out = Buffer.allocUnsafe(size);
      const len = Number(symbols.readlinkat(dirFd, ptr(cName), ptr(out), size));
      if (len < 0) return { kind: 'err', err: errno() };
      if (len < size) return { kind: 'symlink', target: Buffer.from(out.subarray(0, len)) };
    }
    return { kind: 'error', reason: 'symbolic link target too long' };
  };
  const stepAt = (dirFd, nameBuf) => {
    const link = readLinkAt(dirFd, nameBuf);
    if (link.kind === 'symlink' || link.kind === 'error') return link;
    if (link.err === os.errno.ENOENT || link.err === os.errno.ENOTDIR) return { kind: 'missing' };
    if (link.err !== os.errno.EINVAL) return { kind: 'error', reason: `cannot inspect path (errno ${link.err})` };
    const opened = openAtDir(dirFd, nameBuf);
    if (opened.kind === 'dir' || opened.kind === 'error') return opened;
    if (opened.err === os.errno.ENOTDIR) return { kind: 'other' };
    if (opened.err === os.errno.ENOENT || opened.err === os.errno.ELOOP) return { kind: 'changed' };
    return { kind: 'error', reason: `cannot inspect path (errno ${opened.err})` };
  };
  return (dirAtApi = { openAtDir, stepAt });
}

// Directory-relative raw-byte continuation of `checkInputPath` for non-UTF-8 link targets and deep chains past PATH_MAX.
function checkInputPathAt(startDir, startInfo, pending, state, outInfo, { optional = false } = {}) {
  const api = posixDirAt();
  if (!api) return 'cannot inspect path';
  const opened = openDirHandle(startDir, startInfo);
  if (!opened) return 'changed during check';
  let dirFd = opened.fd;
  let isDir = true;
  let { atOutput, depthInOut, touchedInsideOut, symlinkInsideOut, hops, stepBudget, steps } = state;
  const isOut = info => sameNode(info, outInfo);
  if (!startInfo) atOutput = isOut(opened.info);
  const onMissing = () => (symlinkInsideOut || (!optional && (atOutput || depthInOut > 0 || touchedInsideOut)) ? 'inside' : null);
  try {
    for (; pending.length && steps < stepBudget; steps++) {
      const part = pending.pop();
      if (part.equals(DOT)) {
        if (!isDir) return onMissing();
        continue;
      }
      if (part.equals(DOTDOT)) {
        if (!isDir) return onMissing();
        const parent = api.openAtDir(dirFd, DOTDOT);
        if (parent.kind === 'error') return parent.reason;
        if (parent.kind !== 'dir') return 'changed during check';
        closeSync(dirFd);
        dirFd = parent.fd;
        if (depthInOut > 0) depthInOut--;
        atOutput = isOut(parent.info);
        continue;
      }
      if (!isDir) return onMissing();
      const hit = api.stepAt(dirFd, part);
      if (hit.kind === 'error') return hit.reason;
      if (hit.kind === 'changed') return 'changed during check';
      if (hit.kind === 'missing') return onMissing();
      if (atOutput) touchedInsideOut = true;
      if (hit.kind === 'symlink') {
        if (atOutput || depthInOut > 0) symlinkInsideOut = true;
        if (++hops > MAX_SYMLINK_HOPS) return 'too many symbolic links';
        const raw = hit.target;
        if (raw.length && raw[0] === 0x2f) {
          const rootOpened = openDirHandle('/');
          if (!rootOpened) return 'changed during check';
          closeSync(dirFd);
          dirFd = rootOpened.fd;
          isDir = true;
          depthInOut = 0;
          atOutput = isOut(rootOpened.info);
        }
        const added = splitBufferComponents(raw);
        for (let i = added.length - 1; i >= 0; i--) pending.push(added[i]);
        stepBudget += added.length;
      } else if (hit.kind === 'dir') {
        const enteredOut = atOutput;
        closeSync(dirFd);
        dirFd = hit.fd;
        isDir = true;
        atOutput = isOut(hit.info);
        if (atOutput) depthInOut = 0;
        else if (enteredOut) depthInOut = 1;
        else if (depthInOut > 0) depthInOut++;
      } else {
        const enteredOut = atOutput;
        isDir = false;
        atOutput = false;
        if (enteredOut) depthInOut = 1;
        else if (depthInOut > 0) depthInOut++;
      }
    }
    if (pending.length) return 'path exceeds traversal limit';
    return atOutput || touchedInsideOut ? 'inside' : null;
  } finally {
    closeSync(dirFd);
  }
}

// Whether opening `inputPath` reaches `out` itself or any existing entry inside it (which cleanup deletes).
// Traversing `out/..` stays safe because cleanup recreates `out` before the compiler runs.
// Returns null when verified safe, 'inside' when it touches `out`, or a reason when traversal cannot finish.
function checkInputPath(inputPath, outReal, outInfo, { optional = false } = {}) {
  const isOut = (path, info) => hasNodeId(info) && hasNodeId(outInfo)
    ? info.dev === outInfo.dev && info.ino === outInfo.ino
    : within(outReal, path) && within(path, outReal);
  const { root } = parse(inputPath);
  let current = root;
  let currentInfo = lstatOptional(current);
  if (!currentInfo) return null;
  let atOutput = isOut(current, currentInfo);
  let depthInOut = 0;
  let touchedInsideOut = false;
  let symlinkInsideOut = false;
  const slash = sep === '\\' ? /[\\/]+/ : /\/+/;
  const pending = splitComponents(inputPath.slice(root.length), slash).reverse();
  let hops = 0;
  // Bounded by MAX_SYMLINK_HOPS expansions of finite OS paths and symlink targets.
  let stepBudget = pending.length;
  const onMissing = () => (symlinkInsideOut || (!optional && (atOutput || depthInOut > 0 || touchedInsideOut)) ? 'inside' : null);
  const toPosixAt = (startDir, startInfo, extraBufs, steps, nextDepth = depthInOut) => {
    const bufs = pending.map(p => Buffer.from(p, 'utf8'));
    for (let i = extraBufs.length - 1; i >= 0; i--) bufs.push(extraBufs[i]);
    return checkInputPathAt(startDir, startInfo, bufs, {
      atOutput, depthInOut: nextDepth, touchedInsideOut, symlinkInsideOut, hops, stepBudget, steps,
    }, outInfo, { optional });
  };
  for (let steps = 0; pending.length && steps < stepBudget; steps++) {
    const part = pending.pop();
    if (part === '.') {
      if (!currentInfo.isDirectory()) return onMissing();
      continue;
    }
    if (part === '..') {
      if (!currentInfo.isDirectory()) return onMissing();
      current = dirname(current);
      currentInfo = lstatOptional(current);
      if (!currentInfo || currentInfo.isSymbolicLink()) return 'changed during check';
      if (depthInOut > 0) depthInOut--;
      atOutput = isOut(current, currentInfo);
      continue;
    }
    if (!currentInfo.isDirectory()) return onMissing();
    const next = join(current, part);
    if (sep === '/' && Buffer.byteLength(next) >= MAX_STRING_PATH) {
      return toPosixAt(current, currentInfo, [Buffer.from(part, 'utf8')], steps);
    }
    let info;
    try { info = lstatOptional(next); }
    catch (error) {
      if (error.code === 'ENAMETOOLONG') {
        if (sep === '/') return toPosixAt(current, currentInfo, [Buffer.from(part, 'utf8')], steps);
        return 'path too long';
      }
      throw error;
    }
    if (!info) return onMissing();
    if (atOutput) touchedInsideOut = true;
    if (info.isSymbolicLink()) {
      if (atOutput || depthInOut > 0) symlinkInsideOut = true;
      if (++hops > MAX_SYMLINK_HOPS) return 'too many symbolic links';
      let rawLink;
      try { rawLink = sep === '/' ? readlinkSync(next, 'buffer') : readlinkSync(next); }
      catch (error) {
        if (error.code === 'ENOENT' || error.code === 'EINVAL' || error.code === 'ENOTDIR') return 'changed during check';
        if (error.code === 'ENAMETOOLONG') {
          if (sep === '/') {
            hops--;
            return toPosixAt(current, currentInfo, [Buffer.from(part, 'utf8')], steps);
          }
          return 'path too long';
        }
        throw error;
      }
      if (typeof rawLink !== 'string') {
        const decoded = decodeUtf8Exact(rawLink);
        if (decoded === null) {
          if (sep !== '/') return 'non-UTF-8 link target';
          const isAbs = rawLink.length > 0 && rawLink[0] === 0x2f;
          const added = splitBufferComponents(rawLink);
          stepBudget += added.length;
          return toPosixAt(isAbs ? '/' : current, isAbs ? null : currentInfo, added, steps + 1, isAbs ? 0 : depthInOut);
        }
        rawLink = decoded;
      }
      const parsed = parse(rawLink);
      if (parsed.root) {
        current = resolve(current, parsed.root);
        currentInfo = lstatOptional(current);
        if (!currentInfo) return onMissing();
        depthInOut = 0;
        atOutput = isOut(current, currentInfo);
      }
      const added = splitComponents(rawLink.slice(parsed.root.length), slash);
      for (let i = added.length - 1; i >= 0; i--) pending.push(added[i]);
      stepBudget += added.length;
    } else {
      const enteredOut = atOutput;
      current = next;
      currentInfo = info;
      atOutput = isOut(current, currentInfo);
      if (atOutput) depthInOut = 0;
      else if (enteredOut) depthInOut = 1;
      else if (depthInOut > 0) depthInOut++;
    }
  }
  if (pending.length) return 'path exceeds traversal limit';
  return atOutput || touchedInsideOut ? 'inside' : null;
}

function checkWebOutput({ arg, path }, inputs = {}, { requireExisting = false } = {}) {
  const shown = `--out ${arg}`;
  if (dirname(path) === path) return { refusal: `${shown} cannot be a filesystem root`, info: null };
  const stat = () => {
    try { return lstatSync(path, { bigint: true, throwIfNoEntry: false }); }
    catch (error) { if (error.code === 'ENOTDIR') return 'not-dir'; throw error; }
  };
  // Publication may move the inspected tree to .previous between filesystem calls.
  for (let attempt = 0; attempt < 4; attempt++) {
    const before = stat();
    if (!before) return { refusal: requireExisting ? MISSING : null, info: null };
    if (before === 'not-dir') return { refusal: `${shown} is not a directory`, info: null };
    if (before.isSymbolicLink()) return { refusal: `${shown} is a symbolic link; name the directory itself`, info: null };
    if (!before.isDirectory()) return { refusal: `${shown} is not a directory`, info: null };
    let refusal, missing;
    try { refusal = inspectWebOutput(shown, path, before, inputs); }
    catch (error) {
      if (error.code !== 'ENOENT' && error.code !== 'ENOTDIR') throw error;
      missing = error;
    }
    const after = stat();
    if (after && after !== 'not-dir' && after.dev === before.dev && after.ino === before.ino && after.ctimeNs === before.ctimeNs) {
      if (missing) throw missing;
      return { refusal, info: after };
    }
  }
  return { refusal: `${shown} changed during the output check; retry the build`, info: null };
}

export function webOutputRefusal(output, inputs = {}, options = {}) {
  return checkWebOutput(output, inputs, options).refusal;
}

function inspectWebOutput(shown, path, outInfo, inputs) {
  const file = name => lstatOptional(resolve(path, name))?.isFile();
  // Evidence archives also hold receipts, without a plan. Old direct checks wrote only .gen at the root.
  if (!file(WEB_OUTPUT_MARK) && !(file('.exact-build.json') && file('app.plan'))) {
    const entries = readdirSync(path).sort();
    const oldJs = (entries.length === 1 && entries[0] === '.gen' ||
      ['app.plan', 'app.version.json', 'routes.json', 'shell.html'].every(file)) &&
      lstatOptional(resolve(path, '.gen'))?.isDirectory() &&
      ['.gen/app.js', '.gen/app.css', '.gen/app.bind.plan'].every(file);
    if (entries.length && !oldJs) {
      return `${shown} holds files this build did not write (${entries[0]}); remove it or name another directory`;
    }
  }
  const supplied = Object.entries(inputs).filter(([, input]) => input);
  if (!supplied.length) return null;
  const real = realpathSync.native(path);
  for (const [flag, input] of supplied) {
    const optional = input.optional ?? flag === '--data';
    const problem = checkInputPath(input.path, real, outInfo, { optional });
    if (problem === 'inside') return `${flag} ${input.arg} is inside ${shown}`;
    if (problem) return `${flag} ${input.arg} could not be checked against ${shown} (${problem})`;
  }
  return null;
}

export function requireWebOutput(output, inputs) {
  const refusal = webOutputRefusal(output, inputs);
  if (refusal) { console.error(refusal); process.exit(2); }
}

export function requireWebInputs(inputs = {}) {
  for (const [flag, input] of Object.entries(inputs)) {
    if (!input || (input.optional ?? flag === '--data')) continue;
    let info;
    try { info = statSync(input.path); }
    catch (error) {
      if (error.code === 'ENOENT' || error.code === 'ENOTDIR') {
        console.error(`${flag} ${input.arg} does not exist`);
        process.exit(2);
      }
      if (error.code === 'ELOOP') {
        console.error(`${flag} ${input.arg} cannot be opened (too many symbolic links)`);
        process.exit(2);
      }
      throw error;
    }
    if (info.isDirectory()) {
      console.error(`${flag} ${input.arg} is a directory`);
      process.exit(2);
    }
  }
}

function clearOwnedWebOutput(out, expectedInfo) {
  const opened = process.platform === 'win32'
    ? (() => {
        const info = lstatOptional(out);
        return info && !info.isSymbolicLink() && info.isDirectory() && (!hasNodeId(expectedInfo) || sameNode(info, expectedInfo))
          ? { fd: null, info } : null;
      })()
    : openDirHandle(out, expectedInfo);
  if (!opened) return false;
  const { fd, info: dirInfo } = opened;
  const stillSameDir = () => {
    const info = lstatOptional(out);
    return Boolean(info && !info.isSymbolicLink() && info.isDirectory() && (!hasNodeId(dirInfo) || sameNode(info, dirInfo)));
  };
  // On Linux, `/proc/self/fd/<fd>` addresses the checked directory inode directly, even if `out` is replaced.
  const procDir = fd !== null && process.platform === 'linux' && existsSync(`/proc/self/fd/${fd}`) ? `/proc/self/fd/${fd}` : null;
  const dirPath = procDir ?? out;
  const bound = () => Boolean(procDir) || stillSameDir();
  try {
    let entries;
    try { entries = readdirSync(dirPath); }
    catch (error) { if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return false; throw error; }
    if (entries.length) {
      // Keep the ownership mark on disk until every other entry is gone so a hard kill leaves neither a foreign tree nor a stray sibling.
      const mark = resolve(dirPath, WEB_OUTPUT_MARK);
      if (!bound()) return false;
      const markInfo = lstatOptional(mark);
      if (!markInfo?.isFile()) {
        if (markInfo) {
          if (!bound()) return false;
          rmSync(mark, { recursive: true, force: true });
        }
        if (!bound()) return false;
        let markFd;
        try { markFd = openSync(mark, constants.O_CREAT | constants.O_EXCL | constants.O_WRONLY | (constants.O_NOFOLLOW ?? 0)); }
        catch (error) {
          if (error.code === 'ENOENT' || error.code === 'EEXIST' || error.code === 'ENOTDIR' || error.code === 'ELOOP') return false;
          throw error;
        }
        closeSync(markFd);
      }
      for (const name of entries) {
        if (name === WEB_OUTPUT_MARK) continue;
        if (!bound()) return false;
        rmSync(resolve(dirPath, name), { recursive: true, force: true });
      }
      if (!bound()) return false;
      rmSync(mark, { force: true });
    }
    // Compare `out`'s identity before removing the root entry; `rmdirSync` never follows a symlink or removes a non-empty directory.
    if (!stillSameDir()) return false;
    try { rmdirSync(out); }
    catch (error) {
      if (error.code === 'ENOENT' || error.code === 'ENOTDIR' || error.code === 'ENOTEMPTY' || error.code === 'EEXIST') return false;
      throw error;
    }
    return true;
  } finally {
    if (fd !== null) closeSync(fd);
  }
}

function hasPublishedSite(dir) {
  let entries;
  try { entries = readdirSync(dir); }
  catch (error) { if (error.code === 'ENOENT') return false; throw error; }
  return entries.some(name => name !== WEB_OUTPUT_MARK && name !== '.gen');
}

export function prepareWebOutput(output, inputs, { checkOnly = false } = {}) {
  const { arg, path: out } = output;
  if (dirname(out) === out) { console.error(`--out ${arg} cannot be a filesystem root`); process.exit(2); }
  mkdirSync(dirname(out), { recursive: true });
  for (let attempt = 0; attempt < 4; attempt++) {
    try { mkdirSync(out); }
    catch (error) {
      if (error.code !== 'EEXIST') throw error;
      const { refusal, info } = checkWebOutput(output, inputs, { requireExisting: true });
      if (refusal === MISSING) continue;
      if (refusal) { console.error(refusal); process.exit(2); }
      requireWebInputs(inputs);
      // Preserve an existing published site during `--check` by running compiler/typecheck products in a private scratch dir.
      if (checkOnly && hasPublishedSite(out)) return realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-web-js-check-')));
      clearOwnedWebOutput(out, info);
      continue;
    }
    writeFileSync(resolve(out, WEB_OUTPUT_MARK), '', { flag: 'wx' });
    return out;
  }
  console.error(`--out ${arg} changed during the output check; retry the build`);
  process.exit(2);
}

/** Validate `dist` and allocate a private stage beside it (on the same filesystem so `replaceBuild` never hits EXDEV). */
export function createOutputStage(dist, check) {
  const target = resolveOutputParent(resolve(dist));
  const checkOutput = () => {
    const refusal = webOutputRefusal({ arg: dist, path: target }) ?? check?.(target);
    if (refusal) throw new Error(refusal);
  };
  checkOutput();
  mkdirSync(dirname(target), { recursive: true });
  const stage = realpathSync(mkdtempSync(`${target}.stage-`));
  return { target, stage, checkOutput };
}

// LLP 1172.010 E11: a frontend owns its publication; checks own one per invocation.
export function loopWebDist(app, target) {
  const identity = createHash('sha256').update(resolve(app.dir)).digest('hex').slice(0, 16);
  return resolve(app.target, 'web-loops', identity, target);
}

export function privateWebBuild(app, kind) {
  const root = resolve(app.target, 'web-runs');
  mkdirSync(root, { recursive: true });
  const directory = mkdtempSync(resolve(root, `${kind}-`));
  const dist = resolve(directory, 'dist');
  return {
    dist,
    env: { EXACT_WEB_DIST: dist, EXACT_BAKE_OUTPUT: resolve(directory, 'bake'), EXACT_WEB_TYPES: 'private' },
    async seed(options) {
      const { seedWebBuild } = await import('./web-build-reuse.mjs');
      return seedWebBuild(app, dist, options);
    },
    async publish(warnings = [], options) {
      const { publishWebBuild } = await import('./web-build-reuse.mjs');
      return publishWebBuild(app, dist, warnings, options);
    },
    close: () => rmSync(directory, { recursive: true, force: true }),
  };
}

export function privateNativeBuild(app, kind) {
  const root = resolve(app.target, 'native-runs');
  mkdirSync(root, { recursive: true });
  const directory = mkdtempSync(resolve(root, `${kind}-`));
  const env = { EXACT_APPLE_OUTPUT: resolve(directory, 'apple'), EXACT_WINDOWS_OUTPUT: resolve(directory, 'windows'), EXACT_BAKE_OUTPUT: resolve(directory, 'bake'), EXACT_WEB_TYPES: 'private' };
  let keep = () => {}, stale = false;
  return { env, async seed(host, { checkInDrive = false } = {}) {
    host = host === 'mac' ? 'macos' : host;
    const { nativeBuild, planSource, receiptPath, windowsBuild } = await import('./agent-build.mjs');
    const { refuseBackendOrigin } = await import('./agent-launch.mjs');
    const { appleArtifacts } = await import('../host/apple/build.mjs');
    const identity = createHash('sha256').update(resolve(app.dir)).digest('hex').slice(0, 16);
    const gallery = process.env.EXACT_WIDGET_GALLERY === '1' ? 'gallery' : '';
    const cache = resolve(app.target, 'native-reuse', identity, host, process.env.EXACT_UPDATE_TRUST ?? 'development', gallery, app.manifest?.variant ? app.id : '');
    mkdirSync(cache, { recursive: true });
    const current = resolve(cache, 'current');
    let seeded;
    const selected = use => {
      const before = Object.fromEntries(Object.keys(env).map(key => [key, process.env[key]]));
      Object.assign(process.env, env);
      try { return use(); } finally { for (const [key, value] of Object.entries(before)) { if (value === undefined) delete process.env[key]; else process.env[key] = value; } }
    };
    // An Apple build is reusable when its receipt names its binary's inputs, its baked backend matches what the drive
    // selects (#1313), and only its plan's sources changed since. One stale in more is kept only when its backend also matches.
    const apple = checked => {
      const state = nativeBuild(host, app, { checked });
      const checkable = !state.missing && !!state.receipt && Array.isArray(JSON.parse(readFileSync(state.receipt, 'utf8')).build?.binary?.inputs);
      if (!checkable) return { reusable: false, kept: false };
      try { refuseBackendOrigin(state, app); } catch { return { reusable: false, kept: false }; }
      return { reusable: state.changed.every(path => planSource(path, app)), kept: true };
    };
    const reusable = checked => host === 'windows' ? windowsBuild(app).changed?.length === 0 : apple(checked).reusable;
    const locked = use => {
      let release;
      try { release = takeLock(resolve(cache, '.lock'), { waitMs: 0 }); }
      catch (error) { if (error.code === 'ELOCKED') return; throw error; }
      try { return use(); } finally { release(); }
    };
    locked(() => selected(() => {
      try {
        const record = JSON.parse(readFileSync(resolve(current, 'artifact.json'), 'utf8'));
        cpSync(resolve(current, 'files'), directory, { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
        if (JSON.stringify(nativeFiles(directory)) !== JSON.stringify(record.files)) throw new Error('native artifact changed');
        // A signed bundle stays byte-for-byte intact. Its full receipt is checked
        // beside the product, with captured paths relocated to this invocation.
        if (host === 'ios') {
          const paths = appleArtifacts(app, { destination: 'ios-simulator' }), sidecar = resolve(paths.products, 'receipt.json');
          if (!existsSync(sidecar)) copyFileSync(resolve(paths.bundle, 'receipt.json'), sidecar);
        }
        relocateNativeReceipts(directory, record.origin);
        if (host !== 'windows') {
          const paths = appleArtifacts(app, host === 'ios' ? { destination: 'ios-simulator' } : {}), override = resolve(paths.namespace, 'plan/override.json');
          if (existsSync(override)) {
            const record = JSON.parse(readFileSync(override, 'utf8'));
            record.receipt = createHash('sha256').update(readFileSync(receiptPath(host, app))).digest('hex');
            writeFileSync(override, JSON.stringify(record) + '\n');
          }
        }
        if (checkInDrive) {
          // Let buildFirst check the copied inputs after preparation. Drop any seed whose baked backend the drive
          // does not select so buildFirst rebuilds instead of refusing on every retry (#1313).
          const path = receiptPath(host, app), receipt = path && JSON.parse(readFileSync(path, 'utf8'));
          if (!Array.isArray(receipt?.build?.binary?.inputs)) throw new Error('native artifact has no input receipt');
          try { refuseBackendOrigin(receipt.build, app); }
          catch { throw new Error('native artifact has another backend'); }
        } else {
          // Keep a stale build so the drive can name what changed and build over it.
          const status = host === 'windows' ? { kept: reusable() } : apple();
          if (!status.kept) throw new Error('native artifact inputs changed');
          stale = host !== 'windows' && !status.reusable;
        }
        seeded = JSON.stringify(nativeFiles(directory));
      } catch (error) {
        rmSync(directory, { recursive: true, force: true }); mkdirSync(directory);
        if (!['ENOENT', 'ENOTDIR'].includes(error.code) && !(error instanceof SyntaxError) && !/native artifact/.test(error.message)) throw error;
      }
    }));
    keep = checked => locked(() => selected(() => {
      if (seeded && JSON.stringify(nativeFiles(directory)) === seeded) return;
      if ((checkInDrive && !checked) || !reusable(checked)) return;
      const stage = mkdtempSync(resolve(cache, '.stage-'));
      try {
        cpSync(directory, resolve(stage, 'files'), { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
        writeFileSync(resolve(stage, 'artifact.json'), JSON.stringify({ origin: directory, files: nativeFiles(resolve(stage, 'files')) }));
        rmSync(current, { recursive: true, force: true }); renameSync(stage, current);
      } finally { rmSync(stage, { recursive: true, force: true }); }
    }));
  // Apple drives publish with a successful build check. Other callers need a successful command to publish over a
  // stale seed, since a failed build can leave a receipt that matches its sources.
  }, close(code = 0, checked) { if (!existsSync(directory)) return; try { if (!(stale && code)) keep(checked); } finally { rmSync(directory, { recursive: true, force: true }); } } };
}

function nativeFiles(directory, prefix = '') {
  return readdirSync(resolve(directory, prefix)).sort().flatMap(name => {
    const path = prefix ? `${prefix}/${name}` : name, file = resolve(directory, path), stat = lstatSync(file);
    if (stat.isSymbolicLink()) return [[path, 'link', readlinkSync(file)]];
    if (stat.isDirectory()) return nativeFiles(directory, path);
    return [[path, 'file', createHash('sha256').update(readFileSync(file)).digest('hex')]];
  });
}

function relocateNativeReceipts(directory, origin, at = directory) {
  for (const entry of readdirSync(at, { withFileTypes: true })) {
    const path = resolve(at, entry.name);
    if (entry.isDirectory() && !entry.name.endsWith('.app')) relocateNativeReceipts(directory, origin, path);
    else if (entry.isFile() && /(^receipt\.json$|\.build\.json$|\.receipt\.json$)/.test(entry.name)) {
      const info = statSync(path);
      const relocate = value => typeof value === 'string' && (value === origin || value.startsWith(origin + sep)) ? resolve(directory, relative(origin, value)) : value;
      const record = JSON.parse(readFileSync(path, 'utf8'), (key, value) => relocate(value));
      writeFileSync(path, JSON.stringify(record) + '\n'); utimesSync(path, info.atime, info.mtime);
    }
  }
}

/** Copy while the producer still holds its Cargo product claims (LLP 1172.010 E11). */
export function captureWebProducts(receipt, directory) {
  const copied = {};
  const take = product => {
    const path = resolve(directory, createHash('sha256').update(product.path).digest('hex').slice(0, 16), basename(product.path));
    mkdirSync(dirname(path), { recursive: true });
    copyFileSync(product.path, path);
    if (createHash('sha256').update(readFileSync(path)).digest('hex') !== product.sha256) throw new Error(`Cargo product changed before capture: ${product.path}`);
    copied[product.path] = path;
  };
  const paired = (receipt.binary?.inputs ?? []).filter(input => input.name.startsWith('generated:') && /[/\\]app\.(hbc|js|module\.json)$/.test(input.path));
  for (const product of [...receipt.products.filter(product => product.path.endsWith('.wasm')), ...paired]) take(product);
  // Cargo embeds the JS and receipt, but only the receipt names the bytecode it ships beside them.
  for (const input of paired.filter(input => input.path.endsWith('app.module.json'))) {
    const { module } = JSON.parse(readFileSync(copied[input.path], 'utf8'));
    if (module) take({ path: resolve(dirname(input.path), module.file), sha256: module.sha256 });
  }
  return copied;
}

export function cargoContractReads(roots, began = Infinity) {
  // Cargo's dep-info arrives after compilation. A read whose bytes may have moved
  // since the build began is retained as uncertain, never certified (LLP 1172.010 E11).
  const identity = file => [lstatSync(file), statSync(file)].map(s => [s.dev, s.ino, s.size, s.mtimeMs, s.ctimeMs]);
  return Object.fromEntries(roots.filter(root => root.file?.endsWith('.contract')).map(({ file }) => {
    try {
      const before = identity(file), sha256 = createHash('sha256').update(readFileSync(file)).digest('hex'), after = identity(file);
      return [file, after.some(s => s[3] >= began || s[4] >= began) || JSON.stringify(before) !== JSON.stringify(after) ? null : sha256];
    } catch (error) { if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return [file, null]; throw error; }
  }));
}

/** Hashes of the text the compiler consumed, never a reread of moving sources. */
export function contractReadReceipt(directory) {
  const sidecar = resolve(directory, 'plan-sources.json');
  const mapPath = resolve(directory, 'app.plan.map.json');
  if (existsSync(sidecar)) {
    try {
      const sideStat = statSync(sidecar), mapStat = existsSync(mapPath) ? statSync(mapPath) : null;
      if (!mapStat || sideStat.mtimeMs >= mapStat.mtimeMs) {
        const list = JSON.parse(readFileSync(sidecar, 'utf8'));
        if (Array.isArray(list)) {
          return Object.fromEntries(list.filter(([file]) => typeof file === 'string' && !file.startsWith('exact:'))
            .map(([file, sha256]) => [resolve(file), sha256]));
        }
      }
    } catch { /* fall through to app.plan.map.json */ }
  }
  const map = JSON.parse(readFileSync(mapPath, 'utf8'));
  return Object.fromEntries(map.sources.filter(source => !source.file.startsWith('exact:'))
    .map(source => [resolve(source.file), source.sha256]));
}

/** The compiler's source map as a development web root carries it (LLP 1012.001.000 D6), naming each file and
 * holding no directory of the building machine: a source's `home`, else an absolute path's base name, else the file
 * as written, with ` (2)`, ` (3)`… appended while an earlier source of the map holds the name. A name is text to
 * print: code that opens a source reads the compiler's map, in the build's `.gen`. */
export function siteSourceMap(bytes) {
  const text = typeof bytes === 'string' ? bytes : bytes.toString('utf8');
  const fast = fastSiteSourceMap(text);
  if (fast !== null) return fast;
  const map = JSON.parse(text), names = new Map(), taken = new Set();
  const name = (file, home) => {
    if (names.has(file)) return names.get(file);
    const plain = home ?? (isAbsolute(file) ? basename(file) : file);
    let named = plain;
    for (let n = 2; taken.has(named); n++) {
      // Of `plain` and its first taken.size suffixed names, one is free.
      if (n > taken.size + 1) throw new Error(`cannot happen: no free name for ${plain} among ${taken.size}`);
      named = `${plain} (${n})`;
    }
    names.set(file, named); taken.add(named);
    return named;
  };
  for (const source of map.sources) name(source.file, source.home);
  return JSON.stringify(map, (key, value) => (key === 'file' && typeof value === 'string' ? name(value) : value));
}

/** Fast path for canonical compact JSON produced by `contract`'s `SourceMap::json`:
 * parses only the small `"sources"` array and stream-replaces `"file":"..."` values
 * without parsing/re-stringifying multi-megabyte `"nodes"` arrays. Returns null to
 * fall back to full `JSON.parse`/`JSON.stringify` on any non-canonical input. */
function fastSiteSourceMap(text) {
  if (!text.startsWith('{"digest":"') || text.includes(',"file":')) return null;
  const mark = '],"sources":[';
  const markAt = text.lastIndexOf(mark);
  if (markAt < 0) return null;
  const arrStart = markAt + mark.length - 1;
  let depth = 0, inStr = false, arrEnd = -1;
  for (let i = arrStart; i < text.length; i++) {
    const ch = text.charCodeAt(i);
    if (inStr) {
      if (ch === 92 /* \ */) { i++; continue; }
      if (ch === 34 /* " */) inStr = false;
    } else if (ch === 34 /* " */) {
      inStr = true;
    } else if (ch === 91 /* [ */) {
      depth++;
    } else if (ch === 93 /* ] */) {
      if (--depth === 0) { arrEnd = i; break; }
    }
  }
  if (arrEnd < 0) return null;
  let sources;
  try { sources = JSON.parse(text.slice(arrStart, arrEnd + 1)); } catch { return null; }
  if (!Array.isArray(sources)) return null;
  const names = new Map(), taken = new Set(), encoded = new Map();
  for (const source of sources) {
    if (!source || typeof source.file !== 'string') return null;
    const file = source.file;
    if (names.has(file)) continue;
    const plain = source.home ?? (isAbsolute(file) ? basename(file) : file);
    let named = plain;
    for (let n = 2; taken.has(named); n++) {
      if (n > taken.size + 1) return null;
      named = `${plain} (${n})`;
    }
    names.set(file, named);
    taken.add(named);
    encoded.set(JSON.stringify(file), JSON.stringify(named));
  }
  const needle = '{"file":"';
  let out = '', cur = 0;
  for (;;) {
    const pos = text.indexOf(needle, cur);
    if (pos < 0) break;
    const valStart = pos + 8; // points to opening quote of value
    let j = valStart + 1;
    while (j < text.length) {
      const ch = text.charCodeAt(j);
      if (ch === 92 /* \ */) { j += 2; continue; }
      if (ch === 34 /* " */) break;
      j++;
    }
    if (j >= text.length) return null;
    const rawVal = text.slice(valStart, j + 1);
    const rep = encoded.get(rawVal);
    if (rep === undefined) return null;
    out += text.slice(cur, valStart) + rep;
    cur = j + 1;
  }
  return out + text.slice(cur);
}

export function changedContractReads(reads) {
  return Object.entries(reads).filter(([path, expected]) => {
    try { return createHash('sha256').update(readFileSync(path)).digest('hex') !== expected; }
    catch (error) { if (['ENOENT', 'ENOTDIR', 'EISDIR', 'ELOOP'].includes(error.code)) return true; throw error; }
  }).map(([path]) => path);
}

const digest = bytes => createHash('sha256').update(bytes).digest('hex');

function linkedReceipt(app, out) {
  const destination = resolve(realpathSync(dirname(out)), basename(out));
  return resolve(app, '.exact', 'web-builds', digest(destination) + '.json');
}

function lookup(path, sources, since = Infinity) {
  let target;
  try {
    target = realpathSync(path);
  } catch (error) {
    if (!['ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code)) throw error;
  }
  // A replaced link can lead to an old file. When the lookup failed, the
  // nearest surviving parent records the removal of a name during the build.
  if (since !== Infinity) {
    let missing = !target;
    for (let part = path; ; part = dirname(part)) {
      try {
        const stat = lstatSync(part);
        if ((missing || stat.isSymbolicLink()) && stat.ctimeMs >= since) return 'changed during build';
        missing = false;
      } catch (error) {
        if (!['ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code)) throw error;
      }
      if (part === dirname(part)) break;
    }
  }
  if (!target) return null;
  try {
    const stat = statSync(target);
    if (stat.ctimeMs >= since) return 'changed during build';
    return [target, stat.isFile() ? sources[target] ?? digest(readFileSync(target)) : 'directory'];
  } catch (error) {
    if (['ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code)) return null;
    throw error;
  }
}

/** Keep the compiler's package inputs with the checkout. Only their combined digest goes into a distributable site. */
export function recordLinkedSources(app, out, generated, began) {
  if (!existsSync(resolve(generated, 'app.plan.map.json'))) return null;
  const root = realpathSync(app);
  const outside = path => {
    const fromApp = relative(root, path);
    const parts = fromApp.split(sep);
    return isAbsolute(fromApp) || parts[0] === '..' || parts.includes('node_modules');
  };
  const sources = Object.fromEntries(Object.entries(contractReadReceipt(generated)).filter(([path]) => outside(path)));
  const file = resolve(generated, 'contract-lookups.json');
  const names = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : [];
  const lookups = Object.fromEntries([...new Set(names)].filter(outside).sort().map(path => [path, lookup(path, sources, began)]));
  if (!Object.keys(sources).length && !Object.keys(lookups).length) return null;
  const path = linkedReceipt(app, out), bytes = JSON.stringify({ sources, lookups });
  mkdirSync(dirname(path), { recursive: true });
  const pending = path + '.' + process.pid + '.tmp';
  writeFileSync(pending, bytes);
  renameSync(pending, path);
  return digest(bytes);
}

/** Read the raw linked-sources receipt bytes recorded for `out`, or null if absent. */
export function readLinkedSourcesReceipt(app, out) {
  try { return readFileSync(linkedReceipt(app, out)); }
  catch (error) { if (error.code === 'ENOENT') return null; throw error; }
}

/** Check linked-sources receipt bytes directly against `expected` without requiring `out`'s parent dir to still exist. */
export function linkedSourcesBytesChanged(bytes, expected) {
  if (!expected) return false;
  if (!bytes || digest(bytes) !== expected) return true;
  const { sources, lookups } = JSON.parse(bytes);
  return changedContractReads(sources).length > 0 ||
    Object.entries(lookups).some(([file, was]) => JSON.stringify(lookup(file, sources)) !== JSON.stringify(was));
}

/** A copied site can recover its local inputs by rebuilding once beside its source checkout. */
export function linkedSourcesChanged(app, out, expected) {
  if (!expected) return false;
  const bytes = readLinkedSourcesReceipt(app, out);
  return linkedSourcesBytesChanged(bytes, expected);
}
