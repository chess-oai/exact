// Content-addressed result cache for `test web` (#3735): skips re-running passing web tests
// whose full input fingerprint (driver/host code, verified served dist, optional `--plan`,
// browser binary, launch flags/env, compiled test AST, `always` properties, and referenced
// fixture files) has not changed since the last hermetic passing run.
import { createHash, randomUUID } from 'node:crypto';
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildBase } from '../host/web/generations.mjs';
import { jsTargetBuild } from '../host/web/serve.mjs';
import { builtSettingLines, chromium, refuseStale, webChanges, webNeeds } from './agent-launch.mjs';
import { assertWebDistApp } from './agent-web.mjs';
import { treeInventory, webCompilerStamp } from './web-build-reuse.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));

export const WEB_TEST_CACHE_VERSION = 1;
export const MAX_WEB_TEST_CACHE_ENTRIES = 512;

const BAKE_SIBLINGS = ['plans', 'activities', 'rust'];

// Shared host scripts executed alongside `scripts/` during `test web`.
const HOST_RUNTIME_FILES = [
  'host/web/build-lock.mjs',
  'host/web/faults.js',
  'host/web/generations.mjs',
  'host/web/serve.mjs',
  'host/web-js/build.mjs',
  'host/web-js/declared-values.js',
  'host/web-js/module.mjs',
  'host/web-js/route-pattern.js',
];

// Environment variables that can affect how `test web` runs or evaluates a web test.
const CACHE_ENV_KEYS = [
  'CHROME',
  'EXACT_AGENT_DEBUG',
  'EXACT_AGENT_EPOCH',
  'EXACT_AGENT_FAIL_FETCH',
  'EXACT_AGENT_FORMAT_LOCALE',
  'EXACT_AGENT_FREEZES',
  'EXACT_AGENT_LOCALE',
  'EXACT_AGENT_NO_POOL',
  'EXACT_AGENT_PLATFORM',
  'EXACT_AGENT_SEED',
  'EXACT_AGENT_STORED',
  'EXACT_AGENT_SUBSTITUTES',
  'EXACT_AGENT_TIME_ZONE',
  'EXACT_AGENT_TIMING',
  'EXACT_BACKEND_ORIGIN',
  'EXACT_PORT',
  'EXACT_RENDER',
  'EXACT_SCALE',
  'EXACT_STORE',
  'EXACT_UPDATE_TRUST',
  'EXACT_VARIANT',
  'EXACT_VARIANT_APP',
  'EXACT_WEB_BROWSER',
  'EXACT_WEB_LINK',
  'EXACT_WEB_NAMES',
  'LANG',
  'LC_ALL',
  'PORT',
  'TZ',
];

const INELIGIBLE_OPS = new Set([
  'screenshot',
  'fresh',
  'request',
  'authorize',
  'signed-in',
  'pass-fetch',
  'pass-stream',
]);

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

const sha256File = (path) => {
  try {
    return statSync(path).isFile() ? sha256(readFileSync(path)) : null;
  } catch {
    return null;
  }
};

const realPath = (path) => {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
};

const fileStamp = (path) => {
  try {
    const resolved = realPath(path);
    const info = statSync(resolved);
    if (!info.isFile()) return null;
    return { path: resolved, size: info.size, mtimeMs: info.mtimeMs, ctimeMs: info.ctimeMs };
  } catch {
    return null;
  }
};

const ownWebBuild = (app, dist) =>
  app.dir
  && app.target
  && existsSync(resolve(app.dir, 'exact.mjs'))
  && resolve(dist) === resolve(app.target, 'web-dist')
    ? `(cd '${String(app.dir).replaceAll("'", "'\\''")}' && bun exact.mjs web-build)`
    : null;

/** Cache directory for `app`'s web test results, partitioned by canonical app directory. */
export function webTestCacheDir(app) {
  const identity = sha256(realPath(app.dir)).slice(0, 16);
  return resolve(app.target, 'web-test-cache', identity);
}

/** Recursively strip source line metadata so shifting lines above an unchanged test preserves its cache key. */
export function stripTestLines(value) {
  if (Array.isArray(value)) return value.map(stripTestLines);
  if (value && typeof value === 'object') {
    const out = {};
    for (const key of Object.keys(value)) {
      if (key === 'line' || key === 'endLine') continue;
      out[key] = stripTestLines(value[key]);
    }
    return out;
  }
  return value;
}

/** Whether the run's launch epoch reads the live wall clock (`now`). */
export function isEpochNow(epoch, env = {}) {
  const raw = epoch !== undefined ? epoch : env?.EXACT_AGENT_EPOCH;
  return typeof raw === 'string' && /^now$/i.test(raw.trim());
}

/** Whether a `runTests` invocation is eligible to consult and populate the web test result cache. */
export function canCacheWebTestRun({
  host,
  noCache = false,
  elsewhere = false,
  env = process.env,
  atStep = null,
  atEnd = null,
  replayShots = null,
  replayLaunch = null,
  running = null,
  hasSharedServer = false,
  server = null,
  sharedCount = 0,
  reseeded = 0,
  epoch,
  selected = null,
} = {}) {
  return host === 'web'
    && !noCache
    && env?.EXACT_NO_CACHE !== '1'
    && !elsewhere
    && env?.EXACT_AGENT_HEADED !== '1'
    && env?.EXACT_AGENT_TIMING !== 'platform'
    && env?.EXACT_STORE !== 'real'
    && !env?.EXACT_NET_PROXY
    && atStep == null
    && atEnd == null
    && replayShots == null
    && replayLaunch == null
    && running == null
    && !hasSharedServer
    && !server
    && sharedCount === 0
    && reseeded === 0
    && !isEpochNow(epoch, env)
    && Boolean(selected?.dir && selected?.target);
}

/** Deterministic inventory of a referenced fixture file, symlink, or directory tree, or null if unreadable/missing. */
export function fixtureInventory(path) {
  try {
    const stat = lstatSync(path);
    if (stat.isSymbolicLink()) {
      const link = readlinkSync(path);
      const target = statSync(path);
      if (target.isDirectory()) return ['link-dir', link, treeInventory(path)];
      if (target.isFile()) return ['link-file', link, sha256(readFileSync(path))];
      return null;
    }
    if (stat.isDirectory()) return ['dir', treeInventory(path)];
    if (stat.isFile()) return ['file', sha256(readFileSync(path))];
    return null;
  } catch {
    return null;
  }
}

/** Inspect a single compiled test for cache eligibility and collect digests of all referenced external fixtures. */
export function inspectTestForCache(test, file) {
  const baseDir = dirname(resolve(file));
  const fixturePaths = new Set();
  const walk = (steps) => {
    for (const st of steps ?? []) {
      if (INELIGIBLE_OPS.has(st.op)) return { cacheable: false, reason: st.op };
      if (st.op === 'epoch' && typeof st.value === 'string' && /^now$/i.test(st.value.trim())) {
        return { cacheable: false, reason: 'epoch-now' };
      }
      if (st.op === 'clock' && /\b(?:real|until|held)\b/i.test(String(st.arg ?? ''))) {
        return { cacheable: false, reason: 'clock-wall' };
      }
      if (st.op === 'expect-screenshot' && st.reference) {
        fixturePaths.add(resolve(baseDir, st.reference));
      } else if (st.op === 'pick' && Array.isArray(st.paths)) {
        for (const p of st.paths) fixturePaths.add(resolve(baseDir, p));
      } else if (st.op === 'tap' && (st.form === 'drop' || st.form === 'dragenter') && Array.isArray(st.files)) {
        for (const f of st.files) fixturePaths.add(resolve(baseDir, f));
      }
      if (Array.isArray(st.steps)) {
        const inner = walk(st.steps);
        if (!inner.cacheable) return inner;
      }
    }
    return { cacheable: true };
  };
  const check = walk(test.steps);
  if (!check.cacheable) return check;
  const fixtures = [];
  for (const path of [...fixturePaths].sort()) {
    const inv = fixtureInventory(path);
    if (!inv) return { cacheable: false, reason: 'missing-fixture' };
    fixtures.push([path, inv]);
  }
  const normalized = stripTestLines(test);
  return {
    cacheable: true,
    normalized,
    exactLineDigest: sha256(JSON.stringify(test)),
    fixtures,
  };
}

/** Deterministic inventory of a built web `dist` tree, excluding build-receipt mtime/lock metadata. */
function servedTreeInventory(directory, prefix = '') {
  return readdirSync(resolve(directory, prefix)).sort().flatMap((name) => {
    const rel = prefix ? `${prefix}/${name}` : name;
    if (!prefix && (name === '.exact-build.json' || name === '.exact-lock' || /\.(?:lock|flock)$/.test(name))) {
      return [];
    }
    const abs = resolve(directory, rel);
    const stat = lstatSync(abs);
    if (stat.isSymbolicLink()) return [[rel, 'link', readlinkSync(abs)]];
    if (stat.isDirectory()) return servedTreeInventory(directory, rel);
    return [[rel, 'file', sha256(readFileSync(abs))]];
  });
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

/** SHA-256 over all non-test driver scripts and web host runtime helpers that execute `test web`. */
export function computeDriverDigest(root = ROOT) {
  const hash = createHash('sha256');
  const scriptsDir = resolve(root, 'scripts');
  const scriptNames = readdirSync(scriptsDir)
    .filter((name) => /\.(?:m?js)$/.test(name) && !/\.test\.m?js$/.test(name))
    .sort();
  for (const name of scriptNames) {
    const full = resolve(scriptsDir, name);
    try {
      if (!statSync(full).isFile()) continue;
      hash.update(`scripts/${name}\0`).update(readFileSync(full)).update('\0');
    } catch {
      // Skip transient/unreadable scratch entries.
    }
  }
  for (const rel of HOST_RUNTIME_FILES) {
    const full = resolve(root, rel);
    hash.update(`${rel}\0`);
    if (existsSync(full)) hash.update(readFileSync(full));
    hash.update('\0');
  }
  return hash.digest('hex');
}

async function computeBrowserStamp(browserName, selected, launched) {
  if (browserName === 'chrome') {
    const found = chromium({ needs: webNeeds(selected), environment: launched });
    if (found.unavailable) return null;
    const stamp = fileStamp(found.executable);
    return stamp ? { browser: 'chrome', ...stamp } : null;
  }
  try {
    const playwright = await import('playwright-core');
    const engine = playwright[browserName];
    const exe = engine?.executablePath?.();
    const stamp = exe ? fileStamp(exe) : null;
    if (!stamp) return null;
    let pwVersion = null;
    try {
      pwVersion = JSON.parse(readFileSync(resolve(ROOT, 'node_modules/playwright-core/package.json'), 'utf8')).version ?? null;
    } catch {}
    return { browser: browserName, pwVersion, ...stamp };
  } catch {
    return null;
  }
}

function pruneCacheDir(dir, maxEntries = MAX_WEB_TEST_CACHE_ENTRIES) {
  let entries;
  try {
    entries = readdirSync(dir)
      .filter((name) => name.endsWith('.json'))
      .map((name) => {
        const full = resolve(dir, name);
        try {
          return { full, mtimeMs: statSync(full).mtimeMs };
        } catch {
          return null;
        }
      })
      .filter(Boolean);
  } catch {
    return;
  }
  if (entries.length <= maxEntries) return;
  entries.sort((a, b) => a.mtimeMs - b.mtimeMs);
  const removeCount = entries.length - maxEntries;
  for (let i = 0; i < removeCount; i++) {
    rmSync(entries[i].full, { force: true });
  }
}

/** Read and validate a cached passing test entry, updating its mtime for LRU retention. */
export function readCachedTestResult(dir, key, { name, exactLineDigest }) {
  const path = resolve(dir, `${key}.json`);
  if (!existsSync(path)) return null;
  try {
    const data = JSON.parse(readFileSync(path, 'utf8'));
    if (
      !data
      || data.version !== WEB_TEST_CACHE_VERSION
      || data.key !== key
      || data.name !== name
      || !Array.isArray(data.notes)
      || !data.notes.every((line) => typeof line === 'string')
      || (data.notes.length > 0 && data.exactLineDigest !== exactLineDigest)
      || !Number.isInteger(data.propertyChecks)
      || data.propertyChecks < 0
      || (data.platform != null && typeof data.platform !== 'string')
    ) {
      return null;
    }
    const now = new Date();
    try { utimesSync(path, now, now); } catch {}
    return data;
  } catch {
    return null;
  }
}

/** Atomically write a passing test cache entry and enforce the bounded entry cap. */
export function writeCachedTestResult(dir, record, { maxEntries = MAX_WEB_TEST_CACHE_ENTRIES } = {}) {
  try {
    mkdirSync(dir, { recursive: true });
    const target = resolve(dir, `${record.key}.json`);
    const tmp = resolve(dir, `.tmp-${process.pid}-${randomUUID().slice(0, 8)}`);
    writeFileSync(tmp, JSON.stringify(record) + '\n');
    try {
      renameSync(tmp, target);
    } catch (error) {
      rmSync(tmp, { force: true });
      throw error;
    }
    pruneCacheDir(dir, maxEntries);
    return true;
  } catch {
    return false;
  }
}

/** Create a per-run memoized web test cache handle (shareable across multi-file runs in one process). */
export function createWebTestCache({ maxEntries = MAX_WEB_TEST_CACHE_ENTRIES } = {}) {
  let driverDigest = null;
  const distDigests = new Map();
  const browserStamps = new Map();

  const getDriverDigest = () => (driverDigest ??= computeDriverDigest());

  const getBrowserStamp = async (browserName, selected, launched) => {
    const needs = browserName === 'chrome' ? webNeeds(selected).join(',') : '';
    const key = `${browserName}\0${needs}\0${launched.CHROME ?? ''}`;
    if (!browserStamps.has(key)) {
      browserStamps.set(key, await computeBrowserStamp(browserName, selected, launched));
    }
    return browserStamps.get(key);
  };

  const verifyAndDigestDist = async (selected, dist, explicitWebDist) => {
    const distPath = resolve(dist);
    const memoKey = `${selected.id}\0${realPath(selected.dir)}\0${realPath(distPath)}`;
    if (distDigests.has(memoKey)) return distDigests.get(memoKey);

    await assertWebDistApp(distPath, selected);
    const js = jsTargetBuild(distPath);
    const envHint = selected.outside || explicitWebDist || process.env.EXACT_WEB_DIST
      ? `EXACT_APP_DIR=${selected.dir} EXACT_WEB_DIST=${distPath} `
      : '';
    const command = (js && ownWebBuild(selected, distPath))
      || `${envHint}bun host/web/build.mjs ${selected.crate('web')}${js ? '' : ' --wasm'}`;
    refuseStale('web', resolve(distPath, '.exact-build.json'), webChanges(distPath, selected).all, command);

    let marker;
    try {
      marker = JSON.parse(readFileSync(resolve(distPath, '.exact-build.json'), 'utf8'));
    } catch {
      return null;
    }
    const digest = sha256(JSON.stringify({
      target: js ? 'js' : 'wasm',
      base: js ? buildBase(distPath) : '/',
      app: marker.app ?? null,
      manifestSha256: marker.manifestSha256 ?? null,
      settings: builtSettingLines(distPath),
      files: servedTreeInventory(distPath),
    }));
    distDigests.set(memoKey, digest);
    return digest;
  };

  return {
    async prepareRun({
      selected,
      dist,
      explicitWebDist,
      plan,
      browserName,
      env,
      launched,
      url,
      size,
      scale,
      seed,
      locale,
      formatLocale,
      timeZone,
      epoch,
      platform,
      failFetch,
      storage,
      fixedPort,
      chrome,
      touch,
      ax,
      granted,
      properties,
    }) {
      const distDigest = await verifyAndDigestDist(selected, dist, explicitWebDist);
      if (!distDigest) return null;
      const browserStamp = await getBrowserStamp(browserName, selected, launched);
      if (!browserStamp) return null;

      let planDigest = null;
      if (plan) {
        const planPath = resolve(plan);
        const planSha256 = sha256File(planPath);
        const siblings = planSiblingInventory(planPath);
        if (!planSha256 || !siblings) return null;
        planDigest = sha256(JSON.stringify({
          planSha256,
          siblings,
          siteBase: selected.manifest?.host?.web?.base ?? '/',
          compilerStamp: webCompilerStamp(launched),
        }));
      }

      const envVars = Object.fromEntries(CACHE_ENV_KEYS.map((k) => [k, launched?.[k] ?? null]));
      const explicitEnv = Object.entries(env ?? {}).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));

      const runFingerprint = sha256(JSON.stringify({
        version: WEB_TEST_CACHE_VERSION,
        driverDigest: getDriverDigest(),
        distDigest,
        planDigest,
        browserStamp,
        runtime: [process.platform, process.arch, process.version],
        appId: selected.id,
        appDir: realPath(selected.dir),
        url: url ?? null,
        size: size ?? null,
        scale: scale ?? (Number(launched?.EXACT_SCALE) || null),
        seed: seed ?? null,
        locale: locale ?? null,
        formatLocale: formatLocale ?? null,
        timeZone: timeZone ?? null,
        epoch: epoch ?? null,
        platform: platform ?? null,
        failFetch: failFetch ?? null,
        storage: storage ?? 'test',
        fixedPort: fixedPort ?? null,
        chrome: chrome ?? 'agent',
        touch: touch ?? 'agent',
        ax: ax ?? null,
        granted: granted ?? [],
        properties: stripTestLines(properties ?? []),
        envVars,
        explicitEnv,
      }));

      const dir = webTestCacheDir(selected);

      return {
        dir,
        runFingerprint,
        lookup(test, file, { leadingNotes = [] } = {}) {
          const inspected = inspectTestForCache(test, file);
          if (!inspected.cacheable) return { hit: false, cacheable: false, reason: inspected.reason };
          const key = sha256(JSON.stringify({
            runFingerprint,
            file: realPath(file),
            test: inspected.normalized,
            fixtures: inspected.fixtures,
            leadingNotes,
          }));
          const cached = readCachedTestResult(dir, key, {
            name: test.name,
            exactLineDigest: inspected.exactLineDigest,
          });
          if (!cached) {
            return { hit: false, cacheable: true, key, exactLineDigest: inspected.exactLineDigest };
          }
          return {
            hit: true,
            cacheable: true,
            key,
            exactLineDigest: inspected.exactLineDigest,
            propertyChecks: cached.propertyChecks,
            result: {
              name: test.name,
              index: test.index,
              ...(cached.platform ? { platform: cached.platform } : {}),
              failures: [],
              notes: cached.notes,
              cached: true,
            },
          };
        },
        record(slot, result, { propertyChecks = 0, externalNetwork = false } = {}) {
          if (
            !slot?.cacheable
            || !slot.key
            || externalNetwork
            || !result
            || result.skipped
            || (result.failures?.length ?? 0) > 0
          ) {
            return false;
          }
          return writeCachedTestResult(dir, {
            version: WEB_TEST_CACHE_VERSION,
            key: slot.key,
            name: result.name,
            exactLineDigest: slot.exactLineDigest,
            ...(result.platform ? { platform: result.platform } : {}),
            notes: Array.isArray(result.notes) ? result.notes : [],
            propertyChecks,
          }, { maxEntries });
        },
      };
    },
  };
}
