// Persistent reuse cache for private web drive builds (`test web` and `agent web`).
// Mirrors `privateNativeBuild`'s lock-protected `current/` + `artifact.json` layout so concurrent
// invocations own isolated `target/web-runs/` outputs while repeated runs with unchanged inputs
// skip recompiling.
import { createHash } from 'node:crypto';
import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { takeLock } from '../host/web/build-lock.mjs';
import { builtAppMatches, jsTargetBuild } from '../host/web/serve.mjs';
import { webChanges, webInputs } from './agent-launch.mjs';
import { linkedSourcesBytesChanged, readLinkedSourcesReceipt } from './web-build.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const sha1File = (path) => {
  try { return createHash('sha1').update(readFileSync(resolve(ROOT, path))).digest('hex'); }
  catch { return null; }
};

function realAppDir(dir) {
  try { return realpathSync(dir); } catch { return resolve(dir); }
}

/** Cache directory for `app`'s reusable web check builds, partitioned by app path, target, trust and variant. */
export function webReuseDir(app, env = process.env) {
  const identity = sha256(realAppDir(app.dir)).slice(0, 16);
  const target = app.manifest?.game !== undefined ? 'wasm' : 'js';
  const trust = env.EXACT_UPDATE_TRUST ?? 'development';
  const variant = app.manifest?.variant ? app.id : '';
  return resolve(app.target, 'web-reuse', identity, target, trust, variant);
}

/** Build-affecting environment inputs outside `webChanges`'s own backend/settings checks. */
export function webBuildEnvStamp(env = process.env) {
  return {
    EXACT_UPDATE_TRUST: env.EXACT_UPDATE_TRUST ?? null,
    EXACT_WEB_LINK: env.EXACT_WEB_LINK ?? null,
    EXACT_WEB_NAMES: env.EXACT_WEB_NAMES ?? null,
    EXACT_WEB_COMPILER: env.EXACT_WEB_COMPILER ?? null,
    EXACT_RENDER: env.EXACT_RENDER ?? null,
    EXACT_ROOT: ROOT,
  };
}

/** Stat stamp for an explicit web compiler binary override (`EXACT_WEB_COMPILER`), if set. */
export function webCompilerStamp(env = process.env) {
  const compiler = env.EXACT_WEB_COMPILER;
  if (!compiler) return null;
  try {
    const path = realpathSync(compiler), info = statSync(path);
    return { path, size: info.size, mtimeMs: info.mtimeMs, ctimeMs: info.ctimeMs };
  } catch {
    return { path: compiler, missing: true };
  }
}

/** Deterministic file and symlink inventory of `directory` with SHA-256 content hashes. */
export function treeInventory(directory, prefix = '') {
  return readdirSync(resolve(directory, prefix)).sort().flatMap((name) => {
    const rel = prefix ? `${prefix}/${name}` : name;
    const abs = resolve(directory, rel);
    const stat = lstatSync(abs);
    if (stat.isSymbolicLink()) return [[rel, 'link', readlinkSync(abs)]];
    if (stat.isDirectory()) return treeInventory(directory, rel);
    return [[rel, 'file', sha256(readFileSync(abs))]];
  });
}

/** Content digests of all app-own build inputs (independent of mtime so unchanged-mtime edits and old-mtime additions invalidate). */
function appOwnInputDigests(app, js, marker) {
  const { app: own } = webInputs(app, js, -Infinity, [], marker.sourceInputs);
  const contractReads = marker.reads?.contract ?? {};
  const entries = [];
  for (const path of own) {
    const abs = resolve(ROOT, path);
    // Compiled `.contract` reads are already hashed via SHA-256 in `webChanges`.
    if (Object.hasOwn(contractReads, abs)) continue;
    entries.push([path, sha1File(path)]);
  }
  entries.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
  return Object.fromEntries(entries);
}

function sameJson(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Whether `dist` (described by cache `record`) is completely fresh and safe to reuse for `app`. */
export async function isWebBuildReusable(app, dist, record, { env = process.env, noCache = false } = {}) {
  if (noCache || env.EXACT_NO_CACHE === '1') return false;
  if (!record || record.version !== 1) return false;
  if (!sameJson(record.env, webBuildEnvStamp(env))) return false;
  if (!sameJson(record.compilerStamp, webCompilerStamp(env))) return false;
  const markerPath = resolve(dist, '.exact-build.json');
  if (!existsSync(markerPath)) return false;
  let marker;
  try { marker = JSON.parse(readFileSync(markerPath, 'utf8')); } catch { return false; }
  if (marker.release || !marker.inputs || !marker.inputRoots || marker.sources === null) return false;
  const wantJs = app.manifest?.game === undefined;
  if (jsTargetBuild(dist) !== wantJs) return false;
  if (!(await builtAppMatches(dist, app))) return false;
  if (webChanges(dist, app).all.length > 0) return false;
  if (!sameJson(appOwnInputDigests(app, wantJs, marker), record.appInputDigests)) return false;
  if (marker.linkedSources) {
    const linkedBytes = record.linkedSourcesBytes != null ? Buffer.from(record.linkedSourcesBytes, 'base64') : null;
    if (linkedSourcesBytesChanged(linkedBytes, marker.linkedSources)) return false;
  }
  return true;
}

/** Seed a private web `dist` directory from `app`'s reusable cache when every input is unchanged. */
export async function seedWebBuild(app, dist, { env = process.env, noCache = false } = {}) {
  if (noCache || env.EXACT_NO_CACHE === '1' || !app?.dir || !app?.target) return { reused: false, warnings: [] };
  const cache = webReuseDir(app, env);
  const current = resolve(cache, 'current');
  if (!existsSync(resolve(current, 'artifact.json'))) return { reused: false, warnings: [] };
  mkdirSync(cache, { recursive: true });
  let release;
  try { release = takeLock(resolve(cache, '.lock'), { waitMs: 0 }); }
  catch (error) { if (error.code === 'ELOCKED') return { reused: false, warnings: [] }; throw error; }
  try {
    const record = JSON.parse(readFileSync(resolve(current, 'artifact.json'), 'utf8'));
    if (!Array.isArray(record.files) || !record.files.length) return { reused: false, warnings: [] };
    rmSync(dist, { recursive: true, force: true });
    cpSync(resolve(current, 'files'), dist, { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
    if (!sameJson(treeInventory(dist), record.files)) {
      rmSync(dist, { recursive: true, force: true });
      return { reused: false, warnings: [] };
    }
    if (!(await isWebBuildReusable(app, dist, record, { env, noCache }))) {
      rmSync(dist, { recursive: true, force: true });
      return { reused: false, warnings: [] };
    }
    return { reused: true, warnings: Array.isArray(record.warnings) ? record.warnings : [] };
  } catch {
    rmSync(dist, { recursive: true, force: true });
    return { reused: false, warnings: [] };
  } finally {
    release();
  }
}

/** Atomically publish a freshly built, verified `dist` into `app`'s reusable web build cache. */
export async function publishWebBuild(app, dist, warnings = [], { env = process.env } = {}) {
  if (env.EXACT_NO_CACHE === '1' || !app?.dir || !app?.target || !existsSync(resolve(dist, '.exact-build.json'))) return false;
  let marker;
  try { marker = JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')); } catch { return false; }
  if (marker.release || !marker.inputs || !marker.inputRoots || marker.sources === null) return false;
  const wantJs = app.manifest?.game === undefined;
  if (jsTargetBuild(dist) !== wantJs) return false;
  if (!(await builtAppMatches(dist, app))) return false;
  if (webChanges(dist, app).all.length > 0) return false;
  const cache = webReuseDir(app, env);
  mkdirSync(cache, { recursive: true });
  let release;
  try { release = takeLock(resolve(cache, '.lock'), { waitMs: 0 }); }
  catch (error) { if (error.code === 'ELOCKED') return false; throw error; }
  const current = resolve(cache, 'current');
  let stage = null;
  try {
    stage = mkdtempSync(resolve(cache, '.stage-'));
    const stagedFiles = resolve(stage, 'files');
    cpSync(dist, stagedFiles, { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
    const linkedBytes = marker.linkedSources ? readLinkedSourcesReceipt(app.dir, dist) : null;
    if (marker.linkedSources && !linkedBytes) return false;
    const record = {
      version: 1,
      files: treeInventory(stagedFiles),
      warnings: [...new Set(warnings)],
      env: webBuildEnvStamp(env),
      compilerStamp: webCompilerStamp(env),
      appInputDigests: appOwnInputDigests(app, wantJs, marker),
      ...(linkedBytes ? { linkedSourcesBytes: linkedBytes.toString('base64') } : {}),
    };
    writeFileSync(resolve(stage, 'artifact.json'), JSON.stringify(record) + '\n');
    rmSync(current, { recursive: true, force: true });
    renameSync(stage, current);
    stage = null;
    return true;
  } catch {
    return false;
  } finally {
    if (stage) rmSync(stage, { recursive: true, force: true });
    release();
  }
}
