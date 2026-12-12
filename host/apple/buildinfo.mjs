// What a development menu shows about the build it is in: when and (in
// development builds) where it was built and with which Xcode, the exact2
// commit (and the app's own commit and branch, when the app keeps its own git
// repository), each with whether its tree had uncommitted changes, the build's
// kind, the distribution's revision when the deploy script names it, and the
// app's release notes. Stamped into the bundle's Info.plist, so it is baked
// into the binary, for a normal build and an `--archive` alike. Every key is
// optional.
import { spawnSync } from './toolchain.mjs';
import { closeSync, existsSync, openSync, readFileSync, readSync, realpathSync } from 'node:fs';
import { hostname } from 'node:os';
import { basename, dirname, isAbsolute, normalize, relative, resolve, sep } from 'node:path';
import { pkcs12Fingerprint } from './devices.mjs';
import { recordedSources } from './shader-libraries.mjs';
import { sourceDateEpoch } from '../../scripts/install-page.mjs';
import { parseJson, stringifyExactJson } from '../../scripts/deploy-signing.mjs';

export { sourceDateEpoch };

const git = (dir, args) => {
  const r = spawnSync('git', ['--no-optional-locks', '-C', dir, ...args], { encoding: 'utf8' });
  return r.status === 0 ? r.stdout.trim() : null;
};

/** `{ sha, dirty }` for the repository holding `dir`, or `null` outside one. */
export function commitOf(dir) {
  const sha = git(dir, ['rev-parse', 'HEAD']);
  return sha ? { sha, dirty: git(dir, ['status', '--porcelain', '--untracked-files=normal']) !== '' } : null;
}

/** The app's release notes: `release-notes.md` beside its `app.contract`,
 * UTF-8 plain text (Markdown is shown as written). At most `NOTES_MAX` bytes
 * are read; longer notes are cut at a character and end with `…`. Notes that
 * are not UTF-8 fail the build, naming the file. */
export const RELEASE_NOTES = 'release-notes.md', NOTES_MAX = 16384;

export function releaseNotes(dir) {
  const file = dir && resolve(dir, RELEASE_NOTES);
  if (!file || !existsSync(file)) return '';
  const fd = openSync(file, 'r'), bytes = Buffer.alloc(NOTES_MAX + 1);
  const read = (() => { try { return readSync(fd, bytes, 0, bytes.length, 0); } finally { closeSync(fd); } })();
  const cut = read > NOTES_MAX;
  // A cut can split a character: streaming withholds an incomplete last one,
  // and anything that is not UTF-8, the byte past the cut included, fails.
  let text;
  try { text = new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, read), { stream: cut }); }
  catch { throw new Error(`host/apple: ${file} is not UTF-8 text`); }
  return (cut ? text.trimEnd() + '\n…' : text).trim();
}

const memo = new Map(), once = (key, f) => (memo.has(key) ? memo.get(key) : memo.set(key, f()).get(key));
const tool = (cmd, args) => {
  const r = spawnSync(cmd, args, { encoding: 'utf8' });
  return r.status === 0 ? r.stdout.trim() : null;
};
// One probe a build, whatever the number of bundles it stamps.
const xcode = () => once('xcode', () => tool('xcodebuild', ['-version'])?.split('\n').join(' ') ?? null);
const sdkOf = (sdk) => once(`sdk ${sdk}`, () => tool('xcrun', ['--sdk', sdk, '--show-sdk-version']));

/** The Info.plist keys for `app` built from the exact2 checkout at `root`.
 * Its kind is `archive` (an `--archive`), `release` (production trust, or a
 * distributed build: Swift's release configuration) or `debug`. A tree is
 * dirty with a change to a tracked file or a new file git does not ignore.
 * The app's commit and branch are left out when the app lives in exact2's
 * repository (they are exact2's). `EXACT_DISTRIBUTION_REVISION` is the
 * revision a deploy script publishes the build as (AppDrop's), when it names
 * one. `EXACT_DEV_MENU` in the build's environment is stamped as
 * `ExactDevMenu` (`0` off, anything else on), so an app launched with no
 * environment, an installed iOS one, keeps what its build said. */
const sdkName = (sdk) => typeof sdk === 'string' && sdk ? basename(sdk) : null;
const toPosix = (p) => (sep === '/' ? p : p.split(sep).join('/'));
const asPortableRel = (rel) => {
  const posix = toPosix(rel);
  return /^[A-Za-z]:[\\/]/.test(posix) ? `./${posix}` : posix;
};
const isWithin = (rel) => Boolean(rel) && rel !== '..' && !rel.startsWith(`..${sep}`) && !isAbsolute(rel);
const isAbsolutePath = (value) => typeof value === 'string' && (isAbsolute(value.trim()) || /^(\/|\\\\|[A-Za-z]:[\\/])/.test(value.trim()));
const isLocalFileUrl = (value) => typeof value === 'string' && /^file:/i.test(value.trim());
const hasHostPath = (value) => typeof value === 'string' && (isAbsolutePath(value) || value.includes('/') || (sep !== '/' && value.includes(sep)));
// Only explicit path forms (never a `.p12` suffix or working-directory probe) identify a
// path-shaped identity when no signing backend `identityKind` was supplied.
const isExplicitPath = (value) => typeof value === 'string' && (
  isAbsolutePath(value) || isLocalFileUrl(value) || /^(?:\.\.?|~)[\\/]/.test(value.trim())
);
const IDENTITY_KINDS = new Set(['ad-hoc', 'keychain', 'p12', 'fingerprint']);
const isPortablePath = (p) => typeof p === 'string' && Boolean(p) && !isAbsolutePath(p) && (sep === '/' || !p.includes(sep)) && !p.split('/').some((seg) => seg === '..');

export function distributionRevision(env = process.env, shipped = true) {
  const rev = env?.EXACT_DISTRIBUTION_REVISION;
  if (shipped && (isAbsolutePath(rev) || isLocalFileUrl(rev))) {
    throw new Error(`host/apple: shipped EXACT_DISTRIBUTION_REVISION must not be a local path or file URL: ${rev}`);
  }
  return rev || null;
}

/** `sdk` is the platform the link targets and `sdkVersion` the version it
 * records when that is not the selected Xcode's (a design-compatible build).
 * `purpose` is `local-development` for the build `build.mjs` compiles agent
 * attach into (LLP 1012.000 D2), stamped `ExactBuildPurpose`; nothing else.
 * Shipped builds (`production` or `archive`) omit machine-local keys regardless
 * of `SOURCE_DATE_EPOCH`. When `SOURCE_DATE_EPOCH` is set, it sets `ExactBuildTime`. */
export function buildInfo(app, { root, archive = false, production = false, sdk = null, sdkVersion = null, purpose = null, now = new Date(), env = process.env, host = null }) {
  const builtAt = sourceDateEpoch(env) ?? now, shipped = production || archive;
  const revision = distributionRevision(env, shipped);
  const exact = commitOf(root);
  const top = (dir) => git(dir, ['rev-parse', '--show-toplevel']);
  const own = app.dir && top(app.dir) && top(app.dir) !== top(root) ? commitOf(app.dir) : null;
  const branchOf = (dir) => { const b = dir && git(dir, ['rev-parse', '--abbrev-ref', 'HEAD']); return b && b !== 'HEAD' ? b : null; };
  const branch = branchOf(root), appBranch = own && branchOf(app.dir);
  const notes = releaseNotes(app.dir), sdkLabel = sdkName(sdk);
  const tools = [xcode(), sdkLabel && `${sdkLabel} ${sdkVersion ?? sdkOf(sdk) ?? '?'}`].filter(Boolean).join(' · ');
  const info = {
    ExactBuildTime: builtAt.toISOString(),
    ExactBuildKind: archive ? 'archive' : production ? 'release' : 'debug',
    ...(purpose === 'local-development' && !shipped ? { ExactBuildPurpose: purpose } : {}),
    ExactFrameHealthMode: app.manifest?.frame_health?.mode ?? (production || env.EXACT_UPDATE_TRUST === 'production' ? 'demand' : 'core'),
    ...(!shipped ? { ExactBuildHost: host ?? hostname() } : {}),
    ...(tools ? { ExactBuildXcode: tools } : {}),
    ...(exact ? { ExactCommit: exact.sha, ExactCommitDirty: exact.dirty } : {}),
    ...(exact && branch ? { ExactBranch: branch } : {}),
    ...(own ? { ExactAppCommit: own.sha, ExactAppCommitDirty: own.dirty } : {}),
    ...(appBranch ? { ExactAppBranch: appBranch } : {}),
    ...(revision ? { ExactDistributionRevision: revision } : {}),
    ...(notes ? { ExactReleaseNotes: notes } : {}),
    ...(env.EXACT_DEV_MENU != null ? { ExactDevMenu: env.EXACT_DEV_MENU !== '0' } : {}),
    // Where a development run on this Mac or its simulator records the MSL its GPU
    // module compiles, for the next build to compile ahead (shader-libraries.mjs).
    ...(!shipped && app.dir && ['macosx', 'iphonesimulator', 'appletvsimulator'].includes(sdk) ? { ExactMetalSources: recordedSources(app) } : {}),
  };
  if (shipped) {
    if ('ExactBuildHost' in info || 'ExactMetalSources' in info || 'ExactBuildPurpose' in info) throw new Error('host/apple: shipped buildInfo must omit machine-local keys');
    if (hasHostPath(info.ExactBuildXcode)) throw new Error(`host/apple: shipped ExactBuildXcode must not contain a path: ${info.ExactBuildXcode}`);
  }
  return info;
}

/** Local receipt timestamps: `SOURCE_DATE_EPOCH` fixes `built`, while real
 * `started` stays so `receiptChanges()` catches mid-build edits (LLP 1116.008 D2). */
export const receiptTimestamps = (env = process.env, now = new Date(), uptimeSeconds = process.uptime()) => ({
  built: (sourceDateEpoch(env) ?? now).toISOString(),
  started: new Date(now.getTime() - uptimeSeconds * 1000).toISOString(),
});

// Driver-only build evidence dropped from shipped receipts because it carries host paths.
const RECEIPT_EVIDENCE = new Set(['linkedPlan', 'linkedInputs', 'watchedDirectories', 'optionalInputs', 'typescriptSources', 'settings', 'rust', 'sourceInputs', 'androidOut']);

function watchEntryName(appDir) {
  if (!appDir) return 'watch.contract';
  try {
    const manifest = parseJson(readFileSync(resolve(appDir, 'app.json'), 'utf8'));
    const source = manifest?.watch?.source;
    if (typeof source === 'string' && source) return source;
  } catch { /* absent or unreadable app.json */ }
  return 'watch.contract';
}

function contractBases(appDir, entries = ['app.contract']) {
  if (!appDir) return [];
  const tryReal = (p) => { try { return realpathSync(p); } catch { return null; } };
  const entryDirs = entries
    .map((name) => (name ? tryReal(resolve(appDir, name)) : null))
    .map((p) => (p ? dirname(p) : null));
  return [...new Set([...entryDirs, tryReal(appDir), resolve(appDir)].filter(Boolean))];
}

function stripContractPath(file, bases, appDir, names) {
  if (typeof file !== 'string' || !file) return file;
  const named = (key) => (names && Object.hasOwn(names, key) && isPortablePath(names[key]) ? names[key] : null);
  const direct = named(file);
  if (direct) return direct;
  if (!appDir) {
    if (isAbsolutePath(file)) return basename(file.replace(/\\/g, '/'));
    const norm = normalize(file);
    return isWithin(norm) && norm !== '.' ? asPortableRel(norm) : basename(file);
  }
  const abs = isAbsolute(file) ? resolve(file) : resolve(appDir, file);
  const targets = [];
  try { targets.push(realpathSync(abs)); } catch { /* absent */ }
  if (!targets.includes(abs)) targets.push(abs);
  for (const target of targets) { const mapped = named(target); if (mapped) return mapped; }
  // Preserve a symlinked package's logical `.../node_modules/...` installation path inside the app root.
  const logicalModules = bases.map((base) => relative(base, abs)).filter((rel) => isWithin(rel) && toPosix(rel).split('/').includes('node_modules'));
  if (logicalModules.length) return asPortableRel(logicalModules.reduce((a, b) => (b.length < a.length ? b : a)));
  for (const target of targets) {
    const rels = bases.map((base) => relative(base, target)).filter(isWithin);
    if (rels.length) return asPortableRel(rels.reduce((a, b) => (b.length < a.length ? b : a)));
  }
  return basename(file);
}

function assertShippedReceipt(shipped, omitStarted, identityKind) {
  const fail = (msg) => { throw new Error(`host/apple: shipped receipt ${msg}`); };
  if (omitStarted && 'started' in shipped) fail('must omit started when SOURCE_DATE_EPOCH is set');
  if ('package' in shipped) fail('must omit package');
  if ('identityKind' in shipped) fail('must omit identityKind');
  if (hasHostPath(shipped.sdk)) fail(`sdk must be a name, not a path: ${shipped.sdk}`);
  if (identityKind === 'p12' || identityKind === 'fingerprint') {
    if (typeof shipped.identity !== 'string' || !/^[0-9A-F]{40}$/.test(shipped.identity)) {
      fail(`PKCS#12 identity must be a SHA-1 fingerprint: ${shipped.identity}`);
    }
  } else if (identityKind !== 'keychain' && isExplicitPath(shipped.identity)) {
    fail(`identity must not be a path: ${shipped.identity}`);
  }
  for (const key of RECEIPT_EVIDENCE) if (key in shipped.build) fail(`must omit ${key}`);
  for (const key of ['contractSourceNames', 'watchContractSourceNames']) if (key in (shipped.build.graph ?? {})) fail(`must omit ${key}`);
  for (const key of ['contractSources', 'watchContractSources']) {
    for (const file of shipped.build.graph?.[key] ?? []) if (typeof file === 'string' && !isPortablePath(file)) fail(`${key} path escaped app root: ${file}`);
  }
  for (const product of shipped.build.products ?? []) if (hasHostPath(product.path)) fail(`product path must be a basename: ${product.path}`);
}

/** The receipt a shipped bundle carries: strips driver evidence, `package` (and `started`
 * when `SOURCE_DATE_EPOCH` is set), trims `sdk` and Cargo products to basenames, fingerprints
 * PKCS#12 identities passed to `rcodesign` (preserving macOS keychain selectors), reduces
 * `binary` to its digest, and relativizes Contract sources against `appDir` without climbing
 * out with `..`. */
export const shippedReceipt = (text, appDir = null, { env = process.env, identityKind = null } = {}) => {
  const epoch = sourceDateEpoch(env), whole = parseJson(text);
  const kind = identityKind ?? whole.identityKind ?? null;
  if (kind !== null && !IDENTITY_KINDS.has(kind)) throw new Error(`host/apple: unknown receipt identityKind: ${kind}`);
  if (epoch !== null) delete whole.started;
  delete whole.package;
  delete whole.identityKind;
  const build = Object.fromEntries(Object.entries(whole.build ?? {}).filter(([key]) => !RECEIPT_EVIDENCE.has(key)));
  if (build.graph && typeof build.graph === 'object') {
    const { contractSourceNames, watchContractSourceNames, ...graph } = build.graph;
    const appBases = contractBases(appDir, ['app.contract']);
    const watchBases = contractBases(appDir, [watchEntryName(appDir), 'app.contract']);
    for (const [key, names, bases] of [
      ['contractSources', contractSourceNames, appBases],
      ['watchContractSources', watchContractSourceNames, watchBases],
    ]) {
      if (Array.isArray(graph[key])) graph[key] = graph[key].map((file) => stripContractPath(file, bases, appDir, names));
    }
    build.graph = graph;
  }
  const sdk = sdkName(whole.sdk);
  const identity = kind === 'p12' || (kind === null && isExplicitPath(whole.identity))
    ? (pkcs12Fingerprint(whole.identity, { env }) ?? whole.identity)
    : whole.identity;
  const shipped = {
    ...whole, ...(sdk !== null ? { sdk } : {}), ...('identity' in whole ? { identity } : {}),
    build: { ...build, binary: { sha256: build.binary?.sha256 },
      products: (build.products ?? []).filter((product) => !product.input).map((product) => ({ ...product, path: basename(product.path) })) },
  };
  assertShippedReceipt(shipped, epoch !== null, kind);
  return stringifyExactJson(shipped, 2) + '\n';
};
