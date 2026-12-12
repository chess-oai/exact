// Long-lived warm build worker for `host/web-js/dev.mjs`. Keeps ESM imports
// (Rolldown, TypeScript bake helpers, writers, page-style), in-memory caches,
// and a resident `exact-web-js compile-serve` child alive across edits.
// Protocol: one JSON request per line on stdin -> one JSON reply per line on stdout.

import { format } from 'node:util';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runBuild, BuildExit } from './build.mjs';
import { createBuildCache, createCompileServer } from './build-cache.mjs';
import { sourceProvenance } from '../../scripts/install-page.mjs';
import { launch } from '../../scripts/tools.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../..');

// Reserve the real stdout writer exclusively for NDJSON protocol replies so
// build output can never corrupt the framing channel.
const realStdoutWrite = process.stdout.write.bind(process.stdout);
const realStderrWrite = process.stderr.write.bind(process.stderr);
const realConsole = {
  log: console.log.bind(console),
  warn: console.warn.bind(console),
  error: console.error.bind(console),
};

const compileServer = createCompileServer(root);
const provenanceCache = new Map();
const provenanceRefreshing = new Set();

function refreshProvenance(appDir) {
  if (provenanceRefreshing.has(appDir)) return;
  provenanceRefreshing.add(appDir);
  sourceProvenance(appDir).then(result => {
    provenanceCache.set(appDir, result);
  }, () => {}).finally(() => {
    provenanceRefreshing.delete(appDir);
  });
}

async function provenanceFor(appDir, isEdit) {
  if (!appDir) return null;
  if (provenanceCache.has(appDir)) {
    const cached = provenanceCache.get(appDir);
    refreshProvenance(appDir);
    if (isEdit && cached && cached[0] && cached[1] === '') return [cached[0], 'M'];
    return cached;
  }
  const initial = await sourceProvenance(appDir).catch(() => [null, null]);
  provenanceCache.set(appDir, initial);
  return initial;
}

function sendReply(payload) {
  realStdoutWrite(JSON.stringify(payload) + '\n');
}

function applyEnv(overrides) {
  const saved = new Map();
  for (const [k, v] of Object.entries(overrides ?? {})) {
    saved.set(k, Object.hasOwn(process.env, k) ? process.env[k] : undefined);
    if (v === null || v === undefined) delete process.env[k];
    else process.env[k] = String(v);
  }
  return () => {
    for (const [k, prev] of saved) {
      if (prev === undefined) delete process.env[k];
      else process.env[k] = prev;
    }
  };
}

let cache = null;
let cacheKey = null;

function cacheFor(env) {
  const key = `${env?.EXACT_NO_CACHE ?? ''}\0${env?.EXACT_WEB_CACHE_DIR ?? ''}\0${env?.CARGO_TARGET_DIR ?? ''}`;
  if (!cache || cacheKey !== key) {
    cache = createBuildCache(root, env);
    cacheKey = key;
  }
  return cache;
}

async function handleRequest(req) {
  const { id, args = [], env = {}, compilerPath = null, isEdit = false } = req;
  let log = '';
  const append = chunk => {
    if (chunk == null) return;
    log += typeof chunk === 'string' ? chunk : Buffer.from(chunk).toString('utf8');
  };
  const restoreEnv = applyEnv(env);
  process.stdout.write = (chunk, enc, cb) => {
    append(chunk);
    if (typeof enc === 'function') enc();
    else if (typeof cb === 'function') cb();
    return true;
  };
  process.stderr.write = (chunk, enc, cb) => {
    append(chunk);
    if (typeof enc === 'function') enc();
    else if (typeof cb === 'function') cb();
    return true;
  };
  console.log = (...a) => { log += format(...a) + '\n'; };
  console.warn = (...a) => { log += format(...a) + '\n'; };
  console.error = (...a) => { log += format(...a) + '\n'; };

  let status = 0;
  try {
    const appDir = process.env.EXACT_APP_DIR;
    const provenance = await provenanceFor(appDir, isEdit);
    const activeCache = cacheFor(process.env);
    const compiler = compilerPath ? launch(compilerPath) : null;
    await runBuild(args, {
      inProcess: true,
      cache: activeCache,
      compiler,
      compileServer: activeCache.disabled ? null : compileServer,
      provenance,
    });
  } catch (err) {
    if (err instanceof BuildExit) {
      status = err.code ?? 1;
    } else {
      status = 1;
      log += `${err?.stack ?? err?.message ?? String(err)}\n`;
    }
  } finally {
    process.stdout.write = realStdoutWrite;
    process.stderr.write = realStderrWrite;
    console.log = realConsole.log;
    console.warn = realConsole.warn;
    console.error = realConsole.error;
    restoreEnv();
  }
  sendReply({ id, status, log });
}

let queue = Promise.resolve();
let buf = '';

process.stdin.setEncoding('utf8');
process.stdin.on('data', chunk => {
  buf += chunk;
  for (;;) {
    const nl = buf.indexOf('\n');
    if (nl < 0) break;
    const line = buf.slice(0, nl);
    buf = buf.slice(nl + 1);
    if (!line.trim()) continue;
    let req;
    try { req = JSON.parse(line); } catch { continue; }
    queue = queue.then(() => handleRequest(req));
  }
});

const shutdown = () => {
  compileServer.stop();
  process.exit(0);
};
process.stdin.on('end', () => { queue.finally(shutdown); });
process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);
