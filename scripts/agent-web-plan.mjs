// Shared preparation and content-addressed reuse for JS-target `--plan` web builds.
// Avoids rebuilding `host/web-js/build.mjs --plan` when `dist/app.plan` already has the exact plan
// bytes, caches distinct `--plan` builds across runs under `target/web-plan-reuse/`, and shares
// one prepared build across every test in a non-pooled run (Firefox, WebKit, no-pool, verify).
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { takeLock } from '../host/web/build-lock.mjs';
import { buildBase } from '../host/web/generations.mjs';
import { jsTargetBuild } from '../host/web/serve.mjs';
import { webPackageBindingChanged } from '../js/bake/src/package-config.mjs';
import { isSettingInput, settingInputs } from '../js/bake/src/__exact_env.mjs';
import { appModules } from './app-imports.mjs';
import { webInputs } from './agent-launch.mjs';
import { within } from './paths.mjs';
import { readLinkedSourcesReceipt } from './web-build.mjs';
import { treeInventory, webBuildEnvStamp, webCompilerStamp } from './web-build-reuse.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const sha256File = (path) => {
  try { return statSync(path).isFile() ? sha256(readFileSync(path)) : null; }
  catch { return null; }
};
const sha1File = (path) => {
  try { return createHash('sha1').update(readFileSync(resolve(ROOT, path))).digest('hex'); }
  catch { return null; }
};
const realPath = (path) => {
  try { return realpathSync(path); } catch { return resolve(path); }
};
const sameJson = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const BAKE_SIBLINGS = ['plans', 'activities', 'rust'];

/** Cache directory for a distinct `--plan` JS build, partitioned by app, trust, variant and plan digest. */
export function webPlanReuseDir(app, planSha256, env = process.env) {
  const identity = sha256(realPath(app.dir)).slice(0, 16);
  const trust = env.EXACT_UPDATE_TRUST ?? 'development';
  const variant = app.manifest?.variant ? app.id : '';
  return resolve(app.target, 'web-plan-reuse', identity, trust, variant, planSha256.slice(0, 16));
}

function planSiblingInventory(planPath) {
  const base = dirname(planPath);
  const entries = [];
  for (const sub of BAKE_SIBLINGS) {
    const dir = resolve(base, sub);
    if (!existsSync(dir)) continue;
    try {
      if (!statSync(dir).isDirectory()) entries.push([sub, 'file', sha256File(dir)]);
      else for (const item of treeInventory(dir)) entries.push([`${sub}/${item[0]}`, item[1], item[2]]);
    } catch {
      return null;
    }
  }
  return entries;
}

/** Whether `dist` already holds the exact JS build of `planPath` and can be served directly. */
export function canReuseDistDirectly(selected, dist, planPath) {
  if (!jsTargetBuild(dist)) return false;
  // Let `host/web-js/build.mjs --plan` emit its own refusal for non-root `host.web.base`.
  if ((selected.manifest?.host?.web?.base ?? '/') !== '/' || buildBase(dist) !== '/') return false;
  const planDigest = sha256File(planPath);
  const distDigest = sha256File(resolve(dist, 'app.plan'));
  if (!planDigest || planDigest !== distDigest) return false;
  if (realPath(dirname(planPath)) !== realPath(dist)) {
    for (const sub of BAKE_SIBLINGS) if (existsSync(resolve(dirname(planPath), sub))) return false;
  }
  return true;
}

function planBuildFingerprint(selected, dist, planPath, env) {
  if (!selected?.dir || !selected?.target) return null;
  const planSha256 = sha256File(planPath);
  if (!planSha256) return null;
  const planSiblings = planSiblingInventory(planPath);
  if (!planSiblings) return null;
  const markerPath = resolve(dist, '.exact-build.json');
  if (!existsSync(markerPath)) return null;
  let marker;
  try { marker = JSON.parse(readFileSync(markerPath, 'utf8')); } catch { return null; }
  if (marker.release || marker.target !== 'js' || !marker.inputs || !marker.inputRoots || marker.sources === null) return null;
  if (webPackageBindingChanged(selected.dir, marker.packageViews)) return null;
  const linkedBytes = marker.linkedSources ? readLinkedSourcesReceipt(selected.dir, dist) : null;
  if (marker.linkedSources && !linkedBytes) return null;
  const modules = appModules(selected.dir, marker.sourceInputs);
  const { app: own } = webInputs(selected, true, -Infinity, [], marker.sourceInputs);
  const contractReads = marker.reads?.contract ?? {};
  const appInputSet = new Set();
  for (const path of own) {
    const abs = resolve(ROOT, path);
    if (Object.hasOwn(contractReads, abs)) continue;
    appInputSet.add(path);
  }
  for (const file of modules.files.values()) appInputSet.add(file);
  const appInputs = Object.fromEntries(
    [...appInputSet].sort().map((path) => [path, sha1File(path)]),
  );
  const sharedInputs = Object.fromEntries(
    Object.entries(marker.inputs)
      .filter(([key]) => !['EXACT_BACKEND_ORIGIN', 'PORT'].includes(key) && !isSettingInput(key) && !within(selected.dir, resolve(ROOT, key)))
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  );
  return {
    version: 1,
    planSha256,
    planSiblings,
    resolvedAppId: selected.id,
    siteBase: selected.manifest?.host?.web?.base ?? '/',
    manifestSha256: marker.manifestSha256 ?? null,
    dataModuleSha256: sha256File(resolve(dist, 'rust/wasm/app.module.wasm')),
    env: {
      ...webBuildEnvStamp(env),
      EXACT_BACKEND_ORIGIN: env.EXACT_BACKEND_ORIGIN ?? null,
      PORT: env.PORT ?? null,
      ...settingInputs(selected, env, modules),
    },
    compilerStamp: webCompilerStamp(env),
    appInputs,
    sharedInputs,
    cargoReads: marker.reads?.cargo ?? null,
    ...(linkedBytes ? { linkedSourcesBytes: linkedBytes.toString('base64') } : {}),
  };
}

function seedPlanBuild(selected, fingerprint, env) {
  const cache = webPlanReuseDir(selected, fingerprint.planSha256, env);
  const current = resolve(cache, 'current');
  if (!existsSync(resolve(current, 'artifact.json'))) return null;
  mkdirSync(cache, { recursive: true });
  let release;
  try { release = takeLock(resolve(cache, '.lock'), { waitMs: 0 }); }
  catch (error) { if (error.code === 'ELOCKED') return null; throw error; }
  let ownedDir = null;
  try {
    const record = JSON.parse(readFileSync(resolve(current, 'artifact.json'), 'utf8'));
    if (record.version !== 1 || !Array.isArray(record.files) || !record.files.length) return null;
    if (!sameJson(record.fingerprint, fingerprint)) return null;
    ownedDir = mkdtempSync(resolve(tmpdir(), 'exact-agent-plan-'));
    cpSync(resolve(current, 'files'), ownedDir, { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
    if (!sameJson(treeInventory(ownedDir), record.files)) {
      rmSync(ownedDir, { recursive: true, force: true });
      return null;
    }
    const result = ownedDir;
    ownedDir = null;
    return result;
  } catch {
    if (ownedDir) rmSync(ownedDir, { recursive: true, force: true });
    return null;
  } finally {
    release();
  }
}

function publishPlanBuild(selected, fingerprint, builtDir, env) {
  const cache = webPlanReuseDir(selected, fingerprint.planSha256, env);
  mkdirSync(cache, { recursive: true });
  let release;
  try { release = takeLock(resolve(cache, '.lock'), { waitMs: 0 }); }
  catch (error) { if (error.code === 'ELOCKED') return false; throw error; }
  const current = resolve(cache, 'current');
  let stage = null;
  try {
    stage = mkdtempSync(resolve(cache, '.stage-'));
    const stagedFiles = resolve(stage, 'files');
    cpSync(builtDir, stagedFiles, { recursive: true, preserveTimestamps: true, verbatimSymlinks: true });
    const record = { version: 1, files: treeInventory(stagedFiles), fingerprint };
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

/** Lazy per-run cache that shares one prepared `--plan` build across every test in a non-pooled run. */
export function createPlanBuildCache() {
  const entries = new Map();
  return {
    get(key) {
      const hit = entries.get(key);
      return hit && existsSync(hit.served) ? hit : null;
    },
    set(key, entry) {
      entries.set(key, entry);
    },
    close() {
      for (const entry of entries.values()) {
        if (entry.ownedDir) rmSync(entry.ownedDir, { recursive: true, force: true });
      }
      entries.clear();
    },
  };
}

/** Prepare the JS build directory to serve for `--plan`:
 *  1. Reuse the run's in-memory prepared plan build when `cache` holds one.
 *  2. Reuse `dist` directly when `dist/app.plan` already matches `plan` byte-for-byte.
 *  3. Restore a validated cached build from `target/web-plan-reuse/` unless `--no-cache` / `EXACT_NO_CACHE=1`.
 *  4. Otherwise compile `host/web-js/build.mjs --plan` once and publish it to `target/web-plan-reuse/`. */
export function preparePlanWebBuild({ selected, dist, plan, env = process.env, noCache = false, cache = null }) {
  const mergedEnv = { ...process.env, ...(env ?? {}) };
  const planPath = resolve(plan);
  const distPath = resolve(dist);
  const memKey = cache ? `${selected.id}\0${distPath}\0${planPath}\0${sha256File(planPath) ?? ''}` : null;
  const cached = memKey ? cache.get(memKey) : null;
  if (cached) return { served: cached.served, ownedDir: null, reused: 'memory', close() {} };

  if (canReuseDistDirectly(selected, distPath, planPath)) {
    const entry = { served: distPath, ownedDir: null, reused: 'dist' };
    if (memKey) cache.set(memKey, entry);
    return { ...entry, close() {} };
  }

  const bypassCache = Boolean(noCache) || mergedEnv.EXACT_NO_CACHE === '1';
  const fingerprint = bypassCache ? null : planBuildFingerprint(selected, distPath, planPath, mergedEnv);
  if (fingerprint) {
    const seeded = seedPlanBuild(selected, fingerprint, mergedEnv);
    if (seeded) {
      if (memKey) {
        cache.set(memKey, { served: seeded, ownedDir: seeded, reused: 'cache' });
        return { served: seeded, ownedDir: null, reused: 'cache', close() {} };
      }
      return { served: seeded, ownedDir: seeded, reused: 'cache', close: () => rmSync(seeded, { recursive: true, force: true }) };
    }
  }

  const ownedDir = mkdtempSync(resolve(tmpdir(), 'exact-agent-plan-'));
  const b = spawnSync(
    process.execPath,
    [
      resolve(ROOT, 'host/web-js/build.mjs'),
      selected.name,
      '--resolved-app-id',
      selected.id,
      '--plan',
      planPath,
      '--out',
      ownedDir,
      '--render',
      'none',
      ...(existsSync(resolve(distPath, 'rust/wasm/app.module.wasm')) ? ['--data', distPath] : []),
    ],
    { cwd: ROOT, env: { ...mergedEnv, EXACT_APP_DIR: selected.dir }, encoding: 'utf8', maxBuffer: 64 << 20 },
  );
  if (b.status !== 0) {
    rmSync(ownedDir, { recursive: true, force: true });
    throw new Error(`--plan ${plan}: its JS build failed: ${(b.stderr ?? '').trim().split('\n').slice(-3).join(' ')}`);
  }
  if (fingerprint) publishPlanBuild(selected, fingerprint, ownedDir, mergedEnv);
  if (memKey) {
    cache.set(memKey, { served: ownedDir, ownedDir, reused: 'built' });
    return { served: ownedDir, ownedDir: null, reused: 'built', close() {} };
  }
  return { served: ownedDir, ownedDir, reused: 'built', close: () => rmSync(ownedDir, { recursive: true, force: true }) };
}
