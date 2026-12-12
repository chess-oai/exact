// Grant origin extraction and fetch-fault prefix resolution shared by agent drives and tests (#2317).
import { createHash } from 'node:crypto';
import { readFileSync, existsSync } from 'node:fs';
import { connect } from 'node:net';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import { appleArtifacts, appleRunBinary } from '../host/apple/build.mjs';
import { selectedAppleBuild } from '../host/apple/link.mjs';
import { splitCanonicalNetUrl, urlMatchesPrefix } from '../host/web/faults.js';
import { grantWords, trimGrant } from '../host/web/grant-admission.js';
import { isLocalNetwork, isLoopback, networkGrantTuple, validNetworkGrant } from '../host/web/navigation/network.js';
import { boundSettings, compatHasTypescript, declaredSettings, settingValues, scanEmbeddedCompat, singleEmbeddedCompat } from '../js/bake/src/__exact_env.mjs';
import { backendOrigin, backendOriginSelection, literalBackendOrigin, staticFacts } from '../js/bake/src/typescript.mjs';
import { androidBinary } from './agent-android.mjs';
import { linuxRebuild, ownVerb } from './agent-build.mjs';
import { appSettings } from './app-imports.mjs';
import { findLinuxBin } from './app-shells.mjs';
import { HOST_DEV, bakeOutput, executableName, linuxBinary, readBuilds, resolveApp, scopeAppTarget } from './app.mjs';
import { hostTriple } from './tools.mjs';
import { faultRequest as rawFaultRequest } from './agent-prefer.mjs';

const snapbackDevice = existsSync(new URL('../snapback4/web/device-build.mjs', import.meta.url))
  ? await import('../snapback4/web/device-build.mjs')
  : null;

/** The origins a web build's sources may fetch: its data module's `net.fetch` grants, as host/web-js/build.mjs
 * writes them into the page's admission data, and its declared sources' (LLP 1162.001 D3), which the module carries
 * (none for a wasm build). */
export function fetchOrigins(dist) {
  const read = f => { try { return readFileSync(resolve(dist, '.gen', f), 'utf8'); } catch { return ''; } };
  const text = read('admission-data.js') + read('app.js');
  return [...new Set([...text.matchAll(/"(?:development )?net\.fetch (self|loopback|local-network(?: development)?|https?:(?:\/\/[^/@"\s]+)?)[/"]/g)].map(m => normalizeFetchOrigin(m[1])).filter(Boolean))];
}

/** The loopback ones: a backend on this machine the tests talk to. */
export const loopbackOrigins = (dist) => fetchOrigins(dist).filter((o) => /^https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?$/.test(o));

/** The source that selected the built backend, with a stale build stated explicitly. */
export function backendOriginSource(app, origin, env = process.env) {
  const dir = typeof app === 'string' ? app : app.dir;
  if (!dir) return 'built net.fetch grant';
  const selected = backendOriginSelection(dir, env);
  if (selected?.origin === origin) return selected.source;
  let code = ''; try { code = readFileSync(resolve(dir, 'app.ts'), 'utf8'); } catch { /* no TypeScript source */ }
  const literal = /\bconst\s+origin\s*=\s*['"`](https?:\/\/[^'"`]+)['"`]/.exec(code)?.[1]?.replace(/\/+$/, '');
  if (!selected && literal === origin) return 'app.ts origin literal';
  const at = value => { try { return new URL(value).origin; } catch { return null; } };
  const names = declaredSettings(dir), placeholder = name => `http://${name.toLowerCase().replaceAll('_', '-')}.setting.invalid`;
  let grants = '';
  try {
    const parse = createRequire(import.meta.url)('rolldown/utils').parseSync;
    const settings = appSettings(dir, Object.fromEntries(names.map(name => [name, placeholder(name)])));
    grants = staticFacts(settings.code, parse, { load: settings.load }).grants ?? '';
  } catch { /* a module the bake refuses: no setting is named */ }
  const fetched = new Set(grants.split('\n').map(line => /^\s*(?:development\s+)?net\.fetch\s+(\S+)/.exec(line)?.[1]).filter(Boolean).map(at));
  const setting = Object.entries(settingValues(dir, names, env)).find(([name, s]) => s && at(s.value) === origin && fetched.has(at(placeholder(name))));
  return setting ? `import.meta.env.${setting[0]} from ${setting[1].source}` : 'built net.fetch grant (rebuild after changing the backend selection)';
}

const listening = (origin, ms = 1000) => new Promise((done) => {
  const { hostname, port, protocol } = new URL(origin), socket = connect({ host: hostname.replace(/^\[|\]$/g, ''), port: Number(port || (protocol === 'https:' ? 443 : 80)) });
  const end = (ok) => { socket.destroy(); done(ok); };
  socket.setTimeout(ms, () => end(false)).once('connect', () => end(true)).once('error', () => end(false));
});

/** Before a web run, every loopback origin the app fetches is asked whether anything listens. */
export async function backendPreflight(app, dist, say = console.error) {
  const down = [];
  for (const origin of loopbackOrigins(dist)) if (!(await listening(origin))) down.push(origin);
  if (!down.length) return snapbackDevice?.devicePreflight(app, fetchOrigins(dist).filter((o) => /^https?:\/\//.test(o)));
  const what = `no backend at ${down.map(origin => `${origin} (source: ${backendOriginSource(app, origin)})`).join(', ')}: nothing listens there, and app.ts fetches it (a net.fetch grant)`;
  if (!snapbackDevice?.mountsSnapback(app)) return say(`note: ${what}; a test that loads from it fails`);
  throw new Error(`${what}. The app's Snapback client cannot open data that has never synced, so every test would fail. Start the server first, from the backend's directory (\`npx snapback4 dev --port ${new URL(down[0]).port || 80}\`, seeded if the tests read seeded rows), then run the tests again.`);
}

const fileSha256 = (path) => { try { return createHash('sha256').update(readFileSync(path)).digest('hex'); } catch { return null; } };

/** Format a validated `net.fetch` tuple from Exact's grant parser as its canonical origin token. */
function fetchOriginFromTuple(tuple) {
  if (!tuple) return null;
  const [kind, a, b, c] = tuple;
  if (kind === 'fetch-self') return 'self';
  if (kind === 'fetch-loopback') return 'loopback';
  if (kind === 'fetch-local-network') return a === 'development' ? 'local-network development' : 'local-network';
  if (kind === 'fetch-scheme') return `${a}:`;
  if (kind === 'fetch' || kind === 'fetch-subdomains') {
    if (a !== 'http' && a !== 'https') return null;
    const defaultPort = a === 'https' ? 443 : 80;
    const port = c === defaultPort ? '' : `:${c}`;
    return `${a}://${kind === 'fetch-subdomains' ? '*.' : ''}${b}${port}`;
  }
  return null;
}

/** Parse a `net.fetch` target or grant line through Exact's grant parser (`host/web/grant-admission.js`),
 * returning its normalized tuple (kind, IDNA-encoded host/suffix, port) or null. */
function parseFetchGrant(raw) {
  const trimmed = trimGrant(raw ?? '');
  if (!trimmed) return null;
  const line = /^(?:development\p{White_Space}+)?net\.fetch\p{White_Space}+/u.test(trimmed)
    ? trimmed.replace(/^development\p{White_Space}+/u, '')
    : `net.fetch ${trimmed}`;
  const tuple = networkGrantTuple(grantWords(line));
  if (!tuple || !validNetworkGrant(tuple) || !tuple[0].startsWith('fetch')) return null;
  if ((tuple[0] === 'fetch' || tuple[0] === 'fetch-subdomains') && tuple[1] !== 'http' && tuple[1] !== 'https') return null;
  return tuple;
}

/** Canonical fetch grant token: normalized via Exact's grant parser (IDNA host/suffix, default port omitted). */
const normalizeFetchOrigin = (raw) => fetchOriginFromTuple(parseFetchGrant(raw));
const isWildcardOrigin = (origin) => parseFetchGrant(origin)?.[0] === 'fetch-subdomains';
const isConcreteOrigin = (origin) => parseFetchGrant(origin)?.[0] === 'fetch';
const isLocalNetworkOrigin = (origin) => parseFetchGrant(origin)?.[0] === 'fetch-local-network';

function fetchGrantOrigins(text) {
  return [...new Set(String(text ?? '').split('\n').map(line => {
    const stripped = trimGrant(line).replace(/^development\p{White_Space}+/u, '');
    if (!/^net\.fetch\p{White_Space}+/u.test(stripped)) return null;
    return normalizeFetchOrigin(stripped);
  }).filter(Boolean))];
}

// Extract baked grants and the language scope that produced them from `compat.json`, Apple `receipt.json`, or `.build.json`.
// Mixed TypeScript+Rust bakes populate both `javascriptGrants` and `rustGrants` as strings; single-language bakes leave
// `javascriptGrants` null (bake/src/compat.rs) and distinguish TypeScript from Rust via the bake's own language markers
// (never stale `typescriptSources`/`backendOrigin`/`settings` sidecar metadata).
function compatGrants(doc, appId) {
  const build = doc?.build ?? doc;
  const compat = build?.compat ?? doc;
  const inputs = compat?.inputs;
  if (!inputs || typeof inputs !== 'object') return null;
  if (appId && inputs.app && inputs.app !== appId) return null;
  const ceiling = typeof inputs.grantCeiling === 'string' ? inputs.grantCeiling
    : typeof inputs.rustGrants === 'string' && inputs.javascriptGrants == null ? inputs.rustGrants
    : null;
  const isMixed = typeof inputs.javascriptGrants === 'string' && typeof inputs.rustGrants === 'string';
  if (ceiling === null) return null;
  const isTypescript = compatHasTypescript(compat) === true;
  return { kind: isMixed ? 'mixed' : isTypescript ? 'typescript' : 'rust', ceiling, backend: build?.backendOrigin };
}

function readCompatGrants(path, appId) {
  if (!path || !existsSync(path)) return null;
  try { return compatGrants(JSON.parse(readFileSync(path, 'utf8')), appId); }
  catch { return null; }
}

function readAppleBinaryGrants(executable, receipts, appId) {
  return compatGrants(selectedAppleBuild(executable, receipts, appId), appId);
}

function firstCompatGrants(paths, appId) {
  for (const path of paths) {
    const found = readCompatGrants(path, appId);
    if (found) return found;
  }
  return null;
}

/** Resolve the native executable or bundle path for `host` under `env` so grant lookup
 * and session launch agree on the exact artifact. */
export function resolveNativeBinary(app, host, env = process.env, { reader, device = false } = {}) {
  if (!app) return null;
  const scopedApp = scopeAppTarget(app, env);
  if (host === 'ios' || host === 'host-ios') {
    const sample = host === 'host-ios', destination = device ? 'ios' : 'ios-simulator';
    return appleArtifacts(scopedApp, { destination, host: sample, env }).bundle;
  }
  if (host === 'macos' || host === 'mac' || host === 'host') {
    if (env.EXACT_MAC_BIN) return resolve(env.EXACT_MAC_BIN);
    if (!existsSync(env.EXACT_APPLE_OUTPUT ?? resolve(scopedApp.target, 'clients'))) return null;
    return appleRunBinary(scopedApp, host === 'host', env);
  }
  if (host === 'linux') {
    if (env.EXACT_LINUX_BIN) return resolve(env.EXACT_LINUX_BIN);
    if (!existsSync(scopedApp.target)) return null;
    const name = findLinuxBin(scopedApp);
    if (!name) return null;
    // Check candidate Linux output paths before letting `hasGpu` / `bakeTarget` spawn Cargo or rustc.
    const plain = resolve(scopedApp.target, HOST_DEV, name);
    const targeted = resolve(scopedApp.target, hostTriple(), HOST_DEV, name);
    if (!existsSync(plain) && !existsSync(targeted)) return null;
    try { return linuxBinary(scopedApp, name); } catch { return existsSync(targeted) ? targeted : plain; }
  }
  if (host === 'android') {
    if (env.EXACT_ANDROID_BIN) return resolve(env.EXACT_ANDROID_BIN);
    const apk = Boolean(reader ?? env.EXACT_ANDROID_READER);
    if (!apk && !existsSync(scopedApp.target)) return null;
    try { return androidBinary(scopedApp, undefined, apk); } catch { return null; }
  }
  if (host === 'windows') {
    return env.EXACT_WINDOWS_BIN
      ? resolve(env.EXACT_WINDOWS_BIN)
      : resolve(env.EXACT_WINDOWS_OUTPUT ?? resolve(scopedApp.dir, 'dist-windows'), `${executableName(scopedApp)}.exe`);
  }
  return null;
}

function settingsToGrants(settings) {
  if (!settings) return null;
  const isMixed = typeof settings.rustGrants === 'string';
  const isTs = isMixed || settings.typescriptSources != null || typeof settings.backendOrigin === 'string' || settings.typescript === true;
  if (typeof settings.grants === 'string' || isMixed) {
    return {
      kind: isMixed ? 'mixed' : isTs ? 'typescript' : 'rust',
      ceiling: typeof settings.grants === 'string' ? settings.grants : null,
      backend: settings.backendOrigin,
    };
  }
  return isTs ? { kind: 'typescript', ceiling: null, backend: settings.backendOrigin } : null;
}

// Require grant evidence bound to `bin`'s exact SHA-256 bytes (or its own embedded compat record): an interrupted
// rebuild can overwrite `OUT_DIR/compat.json` before linking, so unbound Cargo `.d` or bake receipts cannot speak
// for an existing executable. Hard links sharing an executable's bytes still match the ordinary product's bound
// record by digest or recover their embedded compatibility record directly.
function boundBinaryGrants(bin, app, env, { builds = true, ordinaryBin = null, embedded = false } = {}) {
  if (!bin || !existsSync(bin)) return { grants: null, unbound: false };
  let bytes = null, sha = null;
  const bytesOf = () => (bytes ??= readFileSync(bin));
  const digestOf = () => (sha ??= createHash('sha256').update(bytesOf()).digest('hex'));
  const ordinary = ordinaryBin !== bin ? ordinaryBin : null;
  const hasSettings = existsSync(`${bin}.settings.json`) || ordinary && existsSync(`${ordinary}.settings.json`);
  const settings = hasSettings ? settingsToGrants(boundSettings(bin, digestOf(), ordinary)) : null;
  if (settings) return { grants: settings, unbound: false };
  if (builds) {
    const records = readBuilds(app, env);
    if (records.length) {
      const digest = digestOf();
      for (const build of records) {
        if (digest && build.products?.some(p => p.sha256 === digest)) {
          const found = compatGrants(build, app.id);
          if (found) return { grants: found, unbound: false };
        }
      }
    }
  }
  if (embedded) {
    try {
      const found = singleEmbeddedCompat(scanEmbeddedCompat(bytesOf()), app.id);
      if (found.compat) {
        const grants = compatGrants(found.compat, app.id);
        if (grants) return { grants, unbound: false };
      }
    } catch { /* unreadable */ }
  }
  return { grants: null, unbound: true };
}

function unboundBinaryError(host, bin, rebuild, detail = `${bin}.settings.json is missing or for another build`) {
  return Object.assign(
    new Error(`the ${host} build ${bin} has no grant record bound to its bytes (${detail}); rebuild with ${rebuild}`),
    { unboundGrants: true },
  );
}

function builtNativeGrants(app, env, { host, device = false, reader, bin: explicitBin, strict = Boolean(host) } = {}) {
  if (!app) return null;
  const scopedApp = scopeAppTarget(app, env);
  const appId = scopedApp.id;
  if (host === 'ios' || host === 'host-ios') {
    const sample = host === 'host-ios', destination = device ? 'ios' : 'ios-simulator';
    const artifacts = appleArtifacts(scopedApp, { destination, host: sample, env });
    const bundle = explicitBin ? resolve(explicitBin) : artifacts.bundle;
    const products = explicitBin ? dirname(bundle) : artifacts.products;
    const receipts = device
      ? [resolve(bundle, 'receipt.json')]
      : [resolve(products, 'receipt.json'), resolve(bundle, 'receipt.json')];
    const executable = resolve(bundle, artifacts.executable);
    if (existsSync(executable)) return readAppleBinaryGrants(executable, receipts, appId);
    if (receipts.some(existsSync)) return firstCompatGrants(receipts, appId);
    return firstCompatGrants([
      resolve(artifacts.embed, 'receipt.json'),
      resolve(artifacts.embed, 'compat.json'),
      resolve(bakeOutput(scopedApp, env), `ios-${artifacts.target}.build.json`),
      resolve(bakeOutput(scopedApp, env), `ios-${artifacts.target}.json`),
    ], appId);
  }
  if (host === 'macos' || host === 'mac' || host === 'host') {
    const sample = host === 'host';
    const macReceiptFor = (bin) => /\.app\/Contents\/MacOS\/[^/]+$/.test(bin)
      ? resolve(bin, '../../Resources/receipt.json')
      : resolve(dirname(bin), 'receipt.json');
    if (env.EXACT_MAC_BIN) {
      const macBin = resolve(explicitBin ?? env.EXACT_MAC_BIN);
      return readAppleBinaryGrants(macBin, [macReceiptFor(macBin)], appId);
    }
    // Avoid spawning `rustc -vV` inside `bakeTarget('macos')` when no Apple or bake output exists yet.
    if (!explicitBin && !existsSync(env.EXACT_APPLE_OUTPUT ?? resolve(scopedApp.target, 'clients')) && !existsSync(bakeOutput(scopedApp, env))) return null;
    const artifacts = appleArtifacts(scopedApp, { destination: 'macos', host: sample, env });
    const defaultMacBin = resolve(artifacts.bundle, 'Contents/MacOS', artifacts.executable);
    if (explicitBin && resolve(explicitBin) !== defaultMacBin) {
      const macBin = resolve(explicitBin);
      return readAppleBinaryGrants(macBin, [macReceiptFor(macBin)], appId);
    }
    const receipts = [resolve(artifacts.products, 'receipt.json'), resolve(artifacts.bundle, 'Contents/Resources/receipt.json')];
    if (existsSync(defaultMacBin)) return readAppleBinaryGrants(defaultMacBin, receipts, appId);
    if (receipts.some(existsSync)) return firstCompatGrants(receipts, appId);
    return firstCompatGrants([
      resolve(artifacts.embed, 'receipt.json'),
      resolve(artifacts.embed, 'compat.json'),
      resolve(bakeOutput(scopedApp, env), `macos-${artifacts.target}.build.json`),
      resolve(bakeOutput(scopedApp, env), `macos-${artifacts.target}.json`),
    ], appId);
  }
  if (host === 'linux') {
    const bin = explicitBin ? resolve(explicitBin) : resolveNativeBinary(scopedApp, 'linux', env);
    const ordinaryBin = explicitBin || env.EXACT_LINUX_BIN
      ? resolveNativeBinary(scopedApp, 'linux', { ...env, EXACT_LINUX_BIN: undefined })
      : null;
    const { grants, unbound } = boundBinaryGrants(bin, scopedApp, env, { ordinaryBin, embedded: true });
    if (grants) return grants;
    if (unbound) {
      if (strict) throw unboundBinaryError('linux', bin, env.EXACT_LINUX_BIN ? 'scripts/build-linux.mjs' : linuxRebuild(scopedApp));
      return null;
    }
    if (explicitBin || env.EXACT_LINUX_BIN) return null;
    const linuxBuild = readBuilds(scopedApp, env).find(b => b.compat?.inputs?.platform === 'linux');
    return linuxBuild ? compatGrants(linuxBuild, appId) : null;
  }
  if (host === 'android') {
    const bin = explicitBin ? resolve(explicitBin) : resolveNativeBinary(scopedApp, 'android', env, { reader });
    const isApk = bin ? bin.endsWith('.apk') : Boolean(reader ?? env.EXACT_ANDROID_READER);
    const { grants, unbound } = boundBinaryGrants(bin, scopedApp, env, { builds: !isApk, embedded: !isApk });
    if (grants) return grants;
    if (unbound) {
      if (strict) {
        const cmd = env.EXACT_ANDROID_BIN
          ? `bun scripts/agent-android.mjs build ${scopedApp.name}${isApk ? ' --apk' : ''}`
          : ownVerb(scopedApp, isApk ? 'android' : 'android --headless') ?? `bun scripts/agent-android.mjs build ${scopedApp.name}${isApk ? ' --apk' : ''}`;
        throw unboundBinaryError('android', bin, cmd);
      }
      return null;
    }
    return null;
  }
  if (host === 'windows') {
    const bin = explicitBin ? resolve(explicitBin) : resolveNativeBinary(scopedApp, 'windows', env);
    if (bin && existsSync(bin)) {
      const digest = fileSha256(bin);
      for (const build of readBuilds(scopedApp, env)) {
        if (digest && build.products?.some(p => p.path?.endsWith('.exe') && p.sha256 === digest)) {
          const found = compatGrants(build, appId);
          if (found) return found;
        }
      }
      const receiptFile = resolve(dirname(bin), 'receipt.json');
      const compatFile = resolve(dirname(bin), 'compat.json');
      let packagedBuild = null;
      if (existsSync(receiptFile)) {
        try { packagedBuild = JSON.parse(readFileSync(receiptFile, 'utf8')).build ?? null; } catch { /* unreadable */ }
      }
      const matchesExe = Boolean(digest && Array.isArray(packagedBuild?.products)
        && packagedBuild.products.some(p => p.path?.endsWith('.exe') && p.sha256 === digest));
      const matchesCompat = Boolean(matchesExe
        && typeof packagedBuild?.compatSha256 === 'string'
        && existsSync(compatFile)
        && fileSha256(compatFile) === packagedBuild.compatSha256);
      const found = matchesCompat ? readCompatGrants(compatFile, appId) : null;
      if (found) return found;
      if (strict) {
        const cmd = env.EXACT_WINDOWS_BIN ? 'host/windows/build.mjs' : ownVerb(scopedApp, 'windows') ?? `bun host/windows/build.mjs ${scopedApp.crate('windows')}`;
        const detail = !matchesExe
          ? 'receipt.json is missing, unreadable, or does not match the executable'
          : 'compat.json is missing or does not match receipt.json';
        throw unboundBinaryError('windows', bin, cmd, detail);
      }
      return null;
    }
    if (explicitBin || env.EXACT_WINDOWS_BIN) return null;
    const winBuild = readBuilds(scopedApp, env).find(b => b.compat?.inputs?.platform === 'windows');
    return winBuild ? compatGrants(winBuild, appId) : null;
  }
  // No host specified: check spawn-free hosts before macOS (`bakeTarget` spawns `rustc -vV`).
  for (const candidate of ['linux', 'ios', 'android', 'windows', 'macos']) {
    const found = builtNativeGrants(scopedApp, env, { host: candidate, device, reader, strict: false });
    if (found) return found;
  }
  return reader === undefined && !env.EXACT_ANDROID_READER
    ? builtNativeGrants(scopedApp, env, { host: 'android', reader: true, strict: false })
    : null;
}

function resolveNativeApp(dir) {
  try { return resolveApp(resolve(dir), { useOutput: false }); }
  catch { return null; }
}

function nativeFaultContext(appOrDir, env = process.env, opts = {}) {
  const dir = typeof appOrDir === 'string' ? appOrDir : appOrDir?.dir;
  if (!dir) return { origins: [], backend: null };
  let contract = ''; try { contract = readFileSync(resolve(dir, 'app.contract'), 'utf8'); } catch { /* none */ }
  const declared = [...contract.matchAll(/^\s+url\s+"(https?:\/\/[^/?#{"\s]+)/gm)].map(m => normalizeFetchOrigin(m[1])).filter(Boolean);
  const app = typeof appOrDir === 'string' ? resolveNativeApp(dir) : appOrDir;
  let code = null;
  try { code = readFileSync(resolve(dir, 'app.ts'), 'utf8'); } catch { /* no TypeScript source */ }
  const built = app ? builtNativeGrants(app, env, opts) : null;
  // A Rust-only native build does not execute app.ts (even if app.ts exists for the web); its baked ceiling already
  // carries declared sources (bake/src/compat.rs `with_declared`).
  if (built?.kind === 'rust') return { origins: fetchGrantOrigins(built.ceiling), backend: null };
  const bakedBackend = normalizeFetchOrigin(built?.backend);
  if (code === null) {
    return { origins: built?.ceiling != null ? fetchGrantOrigins(built.ceiling) : [...new Set(declared)], backend: bakedBackend };
  }
  if (built?.kind === 'mixed' && bakedBackend) return { origins: fetchGrantOrigins(built.ceiling), backend: bakedBackend };
  const parse = createRequire(import.meta.url)('rolldown/utils').parseSync;
  const origin = normalizeFetchOrigin(backendOrigin(dir, env) ?? literalBackendOrigin(code, parse));
  if (built?.kind === 'mixed' && built.ceiling != null) {
    return { origins: fetchGrantOrigins(built.ceiling), backend: origin };
  }
  if (origin) return { origins: [origin], backend: origin };
  let grants = '';
  try {
    const settings = appSettings(dir, env);
    grants = staticFacts(settings.code, parse, { load: settings.load }).grants ?? '';
  } catch { return { origins: [], backend: null }; }
  return { origins: [...new Set([...declared, ...fetchGrantOrigins(grants)])], backend: null };
}

/** The origins a native run's fetch faults resolve against, with no web build's admission data to read. */
export function nativeFetchOrigins(appOrDir, env = process.env, opts = {}) {
  return nativeFaultContext(appOrDir, env, opts).origins;
}

/** Read native fetch origins and any explicitly selected backend, surfacing an unbound-binary refusal as
 * `unavailable` so literal fault prefixes can still pass through while aliases (`backend`, `self`, `/…`) refuse loudly. */
export function resolveNativeFaultOrigins(appOrDir, env = process.env, opts = {}) {
  try {
    return { ...nativeFaultContext(appOrDir, env, opts), unavailable: null };
  } catch (error) {
    if (!error?.unboundGrants) throw error;
    return { origins: [], backend: null, unavailable: error };
  }
}

/** Whether `prefix` names or prefixes an http(s) loopback URL admitted by `net.fetch loopback` (LLP 1016 D6). */
const isLoopbackPrefix = (prefix) => {
  if (/^https?:\/{0,2}$/i.test(prefix)) return true;
  try { const u = new URL(prefix); return (u.protocol === 'http:' || u.protocol === 'https:') && !u.username && !u.password && isLoopback(u.hostname); }
  catch { return false; }
};

/** Whether `prefix` names or prefixes an http(s) local-network URL admitted by `net.fetch local-network` (LLP 1133.036 D5). */
const isLocalNetworkPrefix = (prefix, loopback) => {
  if (/^https?:\/{0,2}$/i.test(prefix)) return true;
  try { const u = new URL(prefix); return (u.protocol === 'http:' || u.protocol === 'https:') && !u.username && !u.password && isLocalNetwork(u.hostname, loopback); }
  catch { return false; }
};

function exactOriginMatchesPrefix(prefix, scheme, host, port) {
  const origin = fetchOriginFromTuple(['fetch', scheme, host, port]);
  // The matcher can see an explicit port even when the grant's origin elides it.
  return splitCanonicalNetUrl(prefix)?.[0] === origin
    || urlMatchesPrefix(`${origin}/`, prefix)
    || `${scheme}://${host}:${port}/`.startsWith(prefix);
}

/** Whether a fault prefix can match at least one URL admitted by `rawOrigin` (exact, wildcard, scheme, local-network, loopback, or self). */
function originMatchesPrefix(prefix, rawOrigin) {
  const tuple = parseFetchGrant(rawOrigin);
  if (!tuple) return false;
  const kind = tuple[0];
  if (kind === 'fetch-self') return prefix.startsWith('/');
  if (kind === 'fetch-loopback') return isLoopbackPrefix(prefix);
  if (kind === 'fetch-local-network') return isLocalNetworkPrefix(prefix, tuple[1] === 'development');
  if (kind === 'fetch-scheme') {
    const scheme = `${tuple[1]}:`;
    const lower = prefix.toLowerCase();
    return /^https?:\/{0,2}$/.test(lower) ? `${scheme}//`.startsWith(lower) : lower.startsWith(`${scheme}//`);
  }
  if (kind === 'fetch-subdomains') {
    const [, scheme, suffix, port] = tuple;
    const base = `${scheme}://`;
    if (/^https?:\/{0,2}$/i.test(prefix)) return base.startsWith(prefix.toLowerCase());
    const authority = /^https?:\/\/([^/?#]+)$/i.exec(prefix)?.[1];
    let url;
    try { url = new URL(prefix); } catch { /* an incomplete authority may still prefix a granted host */ }
    if (url?.protocol === `${scheme}:` && !url.username && !url.password) {
      const host = url.hostname, head = host.slice(0, -suffix.length - 1);
      if (host.endsWith(`.${suffix}`) && head.split('.').every(label => label && !label.includes('*'))
          && exactOriginMatchesPrefix(prefix, scheme, host, port)) return true;
    }
    // A literal prefix can stop inside a hostname. Complete it with a witness
    // under the granted suffix, then check the same literal/canonical matcher.
    if (!authority || !prefix.startsWith(base) || /[:@*\[\]\s\\]/.test(authority)) return false;
    const candidate = `${base}${authority}${authority.endsWith('.') ? '' : '.'}${suffix}`;
    const host = splitCanonicalNetUrl(candidate)?.[0].slice(base.length);
    if (!host?.endsWith(`.${suffix}`) || host.split('.').some(label => !label)) return false;
    return exactOriginMatchesPrefix(prefix, scheme, host, port);
  }
  return exactOriginMatchesPrefix(prefix, tuple[1], tuple[2], tuple[3]);
}

/** Canonical http(s) origin for a driven web `--url`, or null when `url` is absent, relative, or invalid. */
export function pageOriginOf(url) {
  if (typeof url !== 'string' || !/^https?:\/\//i.test(url)) return null;
  return splitCanonicalNetUrl(url)?.[0] ?? null;
}

/** The net.fetch grants used to resolve rooted fault prefixes: on web, read the build's grants; under a remote
 * `--url`, read them only when a build path was explicitly named (`webDist` or `EXACT_WEB_DIST`). */
export function faultGrants({ host, url, webDist, env = process.env } = {}) {
  if (host !== 'web') return [];
  const remote = Boolean(url && !String(url).startsWith('/'));
  const dist = remote ? (webDist ?? env?.EXACT_WEB_DIST) : webDist;
  return dist ? fetchOrigins(resolve(dist)) : [];
}

/** Whether `prefix` is a grant alias (`self`, `backend`, or rooted `/…`) that requires origin resolution. */
export const isFaultPrefixAlias = (prefix) =>
  prefix === 'self' || prefix.startsWith('self/')
  || prefix === 'backend' || prefix.startsWith('backend/')
  || prefix.startsWith('/');

/** Resolve the built grant alias (`backend`, `self`, `self/…`, `/…`) and diagnose a fault that cannot meet a granted URL. */
export function resolveFaultPrefix(prefix, origins, say = console.warn, { host, backend, unavailable, pageOrigin } = {}) {
  const selectedBackend = backend ? normalizeFetchOrigin(backend) : null;
  const resolvedPageOrigin = pageOrigin ? pageOriginOf(pageOrigin) : null;
  const unique = [...new Set(origins.map(normalizeFetchOrigin).filter(Boolean))];
  const hasSelf = unique.includes('self');
  const isWeb = !host || host === 'web';
  const usePageOrigin = isWeb && Boolean(resolvedPageOrigin) && unique.length === 0;
  if (isFaultPrefixAlias(prefix)) {
    if (unavailable) throw unavailable;
    if (prefix === 'self' || prefix.startsWith('self/')) {
      if (!hasSelf && !usePageOrigin) throw new Error(`fetch ${JSON.stringify(prefix)} requires a net.fetch self grant; found ${unique.join(', ') || 'none'}.`);
      if (!isWeb) throw new Error(`fetch ${JSON.stringify(prefix)} resolves to net.fetch self, which is only available on web (native hosts have no page origin).`);
      return prefix === 'self' ? '/' : prefix.slice('self'.length);
    }
    const isBackend = prefix === 'backend' || prefix.startsWith('backend/');
    const tail = isBackend ? prefix.slice('backend'.length) : prefix;
    const concrete = unique.filter(isConcreteOrigin);
    const loopback = concrete.filter(origin => /^https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?$/.test(origin));
    const candidates = selectedBackend && isConcreteOrigin(selectedBackend) ? [selectedBackend] : loopback.length ? loopback : concrete;
    if (!isBackend && (hasSelf || usePageOrigin)) {
      if (candidates.length === 0) {
        if (!isWeb) throw new Error(`fetch ${JSON.stringify(prefix)} resolves to net.fetch self, which is only available on web (native hosts have no page origin).`);
        return prefix;
      }
      if (isWeb) throw new Error(`fetch ${JSON.stringify(prefix)} is ambiguous between net.fetch self and ${candidates.join(', ')}; write ${JSON.stringify('self' + prefix)} for the page origin or a full URL for the backend.`);
    }
    if (candidates.length === 0 && unique.includes('loopback')) throw new Error(`fetch ${JSON.stringify(prefix)} cannot resolve a backend from net.fetch loopback because a loopback grant names no port; use a literal URL.`);
    if (candidates.length === 0 && unique.some(isLocalNetworkOrigin)) throw new Error(`fetch ${JSON.stringify(prefix)} needs exactly one net.fetch origin; found 0 (local-network grants name no single host; use a literal URL).`);
    if (candidates.length === 0 && unique.some(isWildcardOrigin)) throw new Error(`fetch ${JSON.stringify(prefix)} needs exactly one net.fetch origin; found 0 (wildcard grants name no single host; use a literal URL).`);
    if (candidates.length !== 1) throw new Error(`fetch ${JSON.stringify(prefix)} needs exactly one net.fetch origin; found ${candidates.length}. Use a literal URL for a multi-backend app.`);
    return tail ? candidates[0] + tail : candidates[0];
  }
  if (unavailable) return prefix;
  if (!unique.some(origin => originMatchesPrefix(prefix, origin)) && !(usePageOrigin && originMatchesPrefix(prefix, resolvedPageOrigin)))
    say(`warning: fetch fault prefix ${JSON.stringify(prefix)} matches no granted origin (${unique.join(', ') || 'none'}); it will not intercept the backend`);
  return prefix;
}

/** Whether a resolved fault prefix matches at least one granted origin (including relative `/…` under `net.fetch self`). */
export function prefixMatchesGrants(prefix, granted) {
  return granted.some(origin => originMatchesPrefix(prefix, origin));
}

const FETCH_PREFIX_OPS = new Set([
  'fail-fetch', 'answer-fetch', 'pass-fetch', 'hold-fetch', 'release-fetch',
  'answer-stream', 'pass-stream', 'expect-fetch',
]);

/** Whether any test step (including inside `perf`) rewrites or checks a fetch URL prefix. */
export function hasFetchPrefixSteps(tests) {
  const has = (steps) => steps.some(step =>
    step.op === 'perf' && Array.isArray(step.steps) ? has(step.steps) : FETCH_PREFIX_OPS.has(step.op));
  return tests.some(t => has(t.steps));
}

/** `"backend"`, `"self"`, and `"/…"` follow the app's net.fetch grants at test runtime. Literal prefixes stay literal. */
export function backendFetchPrefixes(tests, origins, opts = {}) {
  const unique = [...new Set(origins.map(normalizeFetchOrigin).filter(Boolean))];
  const rewrite = steps => {
    for (const step of steps) {
      if (step.op === 'perf' && Array.isArray(step.steps)) rewrite(step.steps);
      else if (FETCH_PREFIX_OPS.has(step.op)) step.prefix = resolveFaultPrefix(step.prefix, unique, console.warn, opts);
    }
  };
  for (const t of tests) rewrite(t.steps);
  return tests;
}

export function faultRequest(op, args, origins = [], say = console.warn, opts = {}) {
  if (args[0] !== 'fetch' || !args[1]) return rawFaultRequest(op, args);
  return rawFaultRequest(op, [args[0], resolveFaultPrefix(args[1], origins, say, opts), ...args.slice(2)]);
}
