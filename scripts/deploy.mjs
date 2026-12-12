#!/usr/bin/env bun
import { APK_COMMAND, binaryCommand, defaultRelease, headChanges, productionBakeReceipts, publishedModule, publishStream, readBinaryInputFile, streamCandidates, streamHeadValidator, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { requireReleasePins } from '../game/inputs.mjs';
// `exact deploy` — the publisher (LLP 1030.000 D3 the verb, D4 the policies,
// D5 one library in its own process, D7 where things live; LLP 1030 D3 the
// classifier and D3a the compatibility id; LLP 1026 D11 the signed head).
// The repo has no `exact` binary; this script is the verb:
//
//   bun scripts/deploy.mjs <app> [--origin <dir|url>] [--channel <name>]
//       [--only bundle|origin] [--platform <p>]… [--variant <name>] [--snapshot <sha>] [--dirty]
//       [--release <id>] [--keys <dir>] [--json] [--yes]
//   bun scripts/deploy.mjs keygen <id> [--algorithm MLDSA65-Ed25519-SHA512|ed25519] [--keys <dir>] [--json]
//
// In order, as D3 states it: **snapshot** — the app's tree must be committed
// (`--dirty` publishes the working tree and says so loudly) and the snapshot
// is `HEAD` of the repository holding the app; **bake** into a run-specific
// directory, `target/deploy/<release>/web`, never the dev server's shared
// `dist/`; existing streams need only bundle candidates from their signed
// cohorts (LLP 1030.003 §6 Q2), while new streams need target build receipts;
// **classify** against the live heads on the origin — the origin row (which
// root files change), one row per stream (what changed against that head:
// the plan, each asset; a `.wgsl` whose interface digest is the cohort's is
// an asset), and an independent binary row when compiled inputs change; **print** the table, which is the whole output of a dry run,
// the default; and with `--yes` **publish** through the origin adapter
// (`scripts/origin.mjs`): `seq` reserved durably in this machine's local mark
// above the origin's history and signed before blobs are written and read back,
// then an immutable release record and the signed head as a conditional put. The head
// points directly at the blobs, so no live payload path is overwritten; the
// web root's immutable release comes first and its one pointer last. A failed step
// leaves the previous head and every URL it names.
//
// The **bundle** for a platform is `app.plan` plus every asset the bake
// listed in `exact.json` (`assets/`, `deck/`, `shaders/*.wgsl`): the same
// bytes for every platform in v1. Per-platform bundles arrive with modules
// (LLP 1029). The head is signed with the cohort's key kind (composite
// `MLDSA65-Ed25519-SHA512` or Ed25519) over its canonical bytes as
// `update/src/envelope.rs` and `update/src/signing.rs` define them — `signature`
// removed, keys sorted recursively, no whitespace, integers only — with the
// private key `<keys dir>/<deploy.signing.key>.pem` (PKCS#8; `--keys`,
// `EXACT_SIGNING_KEY_DIR`, default `~/.config/exact/keys`), whose public half
// must match the manifest's `deploy.signing.keys[<id>]`. `keygen` writes a fresh
// key (composite by default, `--algorithm ed25519` for Ed25519) and prints the
// manifest entry; the private key never enters the repository.
// `update/tests/it/publisher.rs` reads heads this script produced and proves
// the client verifies them.
import { spawnSync } from 'node:child_process';
import { Refusal, refuse, canonicalBytes, canonicalJson, loadSigner, keygen, parseJson, readAssetIndex, envelopeReport, stringifyExactJson } from './deploy-signing.mjs';
export { canonicalBytes, portableAssetNames, publicKeyFromRaw, loadSigner, readAssetIndex, sealEnvelope } from './deploy-signing.mjs';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildRust, publishedSignature, rustBundle, rustPackage } from './rust.mjs';
import { appleProduction } from '../host/apple/link.mjs';
import { androidProduction } from './android-abi.mjs';
import { bakedEntryAssets, bakeOutput, buildBake, bakeTarget, readBake, readBuilds, classifyArtifacts, resolveApp } from './app.mjs';
import { linuxBin } from './app-shells.mjs';
import { writeAppleBatchReader } from '../kernel/build/apple-batch.mjs';
import { streamBundle, unbundledTextures } from './texture-families.mjs';
import { channelOf, channelOrigin, checkAppdropSigning, openOrigin, OriginUnavailable, sha256, streamPath, parseWebRoot, webRootPath, webRootStream, webReleasePath, validateChannel } from './origin.mjs';
import { admitHead, cohortReceipt, originFloor, recoverCohort } from './deploy-heads.mjs';
import { allocateSeq, behindMarkNotice, readMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
export { admitHead, cohortReceipt, inspectHead } from './deploy-heads.mjs';
import { canonicalPath, defaultDeployCache, deployRun, disposeSnapshot, inside, materializeSnapshot, repoTop, sealedSourceEnv, snapshotOf } from './deploy-snapshot.mjs';
export { assertCapturedContractSources, assertCapturedPackageDependencies, contractCompiler, defaultDeployCache, deployRun, disposeSnapshot, installedContractPackage, materializeSnapshot, snapshotOf, sourcePaths, unrelocatableContractDependency } from './deploy-snapshot.mjs';
import { filesystemLock } from './filesystem.mjs';
import { listBuildFiles, listPublicFiles, readStaticCandidate } from '../host/web/serve.mjs';
import { withVendorReach } from './install-page.mjs';
const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const PLATFORMS = ['web', 'ios', 'macos', 'linux', 'android'];
const USAGE = 'usage: bun scripts/deploy.mjs <app> [--origin <dir|url>] [--channel <name>] [--only bundle|origin] [--platform <web|ios|macos|linux|android>]... [--variant <name>] [--snapshot <sha>] [--dirty] [--release <id>] [--keys <dir>] [--json] [--yes]\n       bun scripts/deploy.mjs keygen <id> [--algorithm MLDSA65-Ed25519-SHA512|ed25519] [--keys <dir>] [--json]';
// ------------------------------------------------------------------ arguments
function parseArgs(argv) {
  const opts = { platform: [], _: [] };
  const valued = new Set(['--origin', '--channel', '--only', '--platform', '--variant', '--snapshot', '--release', '--keys', '--algorithm']);
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--json') opts.json = true;
    else if (a === '--yes') opts.yes = true;
    else if (a === '--dirty') opts.dirty = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else if (valued.has(a)) {
      const v = argv[++i];
      if (v === undefined || v.startsWith('--')) refuse(`${a} needs a value`);
      if (a === '--platform') opts.platform.push(v);
      else opts[a.slice(2).replace(/-([a-z])/g, (_, c) => c.toUpperCase())] = v;
    } else if (a.startsWith('-')) refuse(`unknown flag ${a}\n${USAGE}`);
    else opts._.push(a);
  }
  for (const p of opts.platform) if (!PLATFORMS.includes(p)) refuse(`--platform ${p}: one of ${PLATFORMS.join(', ')}`);
  if (opts.only && opts.only !== 'bundle' && opts.only !== 'origin') refuse(`--only ${opts.only}: bundle or origin`);
  // As EXACT_VARIANT, which the flag replaces; resolveApp scopes it to the app (LLP 1030.008 D3).
  if (opts.variant) { process.env.EXACT_VARIANT = opts.variant; delete process.env.EXACT_VARIANT_APP; }
  if (opts.release && !/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(opts.release)) refuse(`--release ${opts.release}: start with a letter or digit, then use letters, digits, . _ - only (it names a directory and a file)`);
  if (opts.algorithm !== undefined && opts._[0] !== 'keygen') refuse(`--algorithm is only valid with keygen\n${USAGE}`);
  return opts;
}

// ------------------------------------------------------------------ the bake

// The output path is watched by the bake. Keep it with the owning Cargo cache;
// only completed, validated receipts enter a publication's private directory.
function deployBakeEnv(app, sourceRoot) {
  return sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: app.target, EXACT_UPDATE_TRUST: 'production',
    EXACT_BAKE_OUTPUT: bakeOutput(app, { EXACT_UPDATE_TRUST: 'production' }) });
}

export function copyBake(app, run, build, directory) {
  cohortReceipt(build);
  const { platform } = build.compat.inputs, target = build.compat.target;
  const stem = `${platform}-${target}`, receipt = readBake(app, platform, target, directory);
  if (build.trust !== 'production' || canonicalJson(receipt, false, { preserveNumbers: true }) !== canonicalJson(build.compat, false, { preserveNumbers: true })) refuse('the completed deploy bake does not match its production receipt');
  const plan = readFileSync(resolve(directory, `${stem}.plan`));
  const graph = readFileSync(resolve(directory, `${stem}.artifacts.json`));
  if (sha256(plan) !== receipt.embedded.plan.sha256 || plan.length !== receipt.embedded.plan.bytes
    || canonicalJson(JSON.parse(graph)) !== canonicalJson(build.graph)) refuse('the completed deploy bake does not match its plan or graph');
  for (const product of build.products) {
    const bytes = readFileSync(product.path);
    if (bytes.length !== product.bytes || sha256(bytes) !== product.sha256) refuse(`${product.path}: the completed deploy product changed; build again`);
  }
  const entries = bakedEntryAssets(directory, build, name => /^(plans|typescript|activities)\//.test(name));
  const destination = resolve(run, 'bake');
  mkdirSync(destination, { recursive: true });
  for (const [suffix, bytes] of [['.json', stringifyExactJson(receipt)], ['.plan', plan], ['.artifacts.json', graph]]) writeFileSync(resolve(destination, stem + suffix), bytes);
  const entryRoot = resolve(destination, `${stem}.entries`);
  rmSync(entryRoot, { recursive: true, force: true });
  for (const { name, bytes } of entries) {
    const path = resolve(entryRoot, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, bytes);
  }
  writeFileSync(resolve(destination, `${stem}.build.json`), stringifyExactJson(build) + '\n');
}

/** The web root on the JS target (LLP 1071 §7): the wasm bake's plan compiled into `<run>/web-js` (`host/web-js/build.mjs
 * --production`) with the bake's origin files, so the root and every stream share one plan; with no bake (`web` null,
 * LLP 1153 D3.6), the app's own Contract, with no envelope. The directory; a JS build that fails refuses the deploy. */
function bakeJs(app, run, web, exactRoot, sourceRoot) {
  const out = resolve(run, 'web-js');
  const env = sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: app.target, EXACT_UPDATE_TRUST: 'production', EXACT_APP_DIR: app.dir });
  const r = spawnSync(process.execPath, [resolve(exactRoot, 'host/web-js/build.mjs'), app.name, ...(web ? ['--plan', resolve(web, 'app.plan')] : []),
    '--out', out, '--production', '--resolved-app-id', app.id], {
    cwd: exactRoot, env, stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  });
  if (r.status === 0) { process.stderr.write(`web root: the JS target (${out})\n`); return out; }
  const reason = `${r.stderr ?? ''}`.trim().split('\n').filter((l) => !/^\s*(Compiling|Finished|Running|warning)/.test(l)).slice(-3).join('; ');
  refuse(`the web root's JS build failed: ${reason}`);
}

/** Bake the web app into `<run>/web` (`host/web/build.mjs` with `EXACT_WEB_DIST`): its output goes to stderr so stdout stays the table. Returns the directory. */
export function bake(app, run, exactRoot, sourceRoot, { wantOrigin = true } = {}) {
  mkdirSync(run, { recursive: true });
  const web = resolve(run, 'web');
  const env = { ...deployBakeEnv(app, sourceRoot), EXACT_WEB_DIST: web };
  if (app.workspace === exactRoot) delete env.EXACT_APP_DIR;
  else env.EXACT_APP_DIR = app.dir;
  // An app's bake needs no wasm (`--bake`: the build script's outputs and the
  // origin files; its web root is the JS build, below); a game's web root
  // is the wasm build (LLP 1071 §8), unless no web root will be published.
  const r = spawnSync(process.execPath, [resolve(exactRoot, 'host/web/build.mjs'), app.crate('web'), app.manifest.game === undefined || !wantOrigin ? '--bake' : '--wasm'], {
    cwd: exactRoot, env, stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  });
  if (r.stdout) process.stderr.write(r.stdout);
  if (r.status !== 0) refuse(`the bake failed: host/web/build.mjs ${app.crate('web')} exited ${r.status ?? r.signal}`);
  if (!existsSync(resolve(web, 'exact.json'))) refuse(`the bake wrote no exact.json under ${web}`);
  const receipt = resolve(env.EXACT_BAKE_OUTPUT, 'web-wasm32-unknown-unknown.build.json');
  if (!existsSync(receipt)) refuse('the web build emitted no completed graph receipt');
  const build = parseJson(readFileSync(receipt, 'utf8'));
  if (build?.compat?.inputs?.platform !== 'web' || build.compat.target !== 'wasm32-unknown-unknown') refuse('the completed web receipt names another platform or target');
  copyBake(app, run, build, env.EXACT_BAKE_OUTPUT);
  return web;
}

/** The bundle the bake produced (LLP 1023 D2's cards with their bytes): the plan and every asset its asset index lists — the same bytes for every platform in v1. */
function readBundle(web, app) {
  const envelope = JSON.parse(readFileSync(resolve(web, 'exact.json'), 'utf8'));
  if (envelope.app?.id !== app.id || envelope.app?.name !== app.displayName) {
    refuse(`${web}/exact.json names ${JSON.stringify(envelope.app ?? null)}, not the captured app ${JSON.stringify({ id: app.id, name: app.displayName })}`);
  }
  const plan = readFileSync(resolve(web, 'app.plan'));
  if (sha256(plan) !== envelope.plan.sha256) refuse(`${web}/app.plan is not the plan exact.json names`);
  const listed = envelope.assets ? readAssetIndex(envelope.assets, readFileSync(resolve(web, 'assets.json'))) : [];
  const assets = listed.map((card) => {
    const bytes = readFileSync(resolve(web, card.name));
    if (sha256(bytes) !== card.sha256) refuse(`${web}/${card.name} is not the asset exact.json names`);
    return { name: card.name, sha256: card.sha256, bytes };
  });
  return { envelope, plan: { sha256: envelope.plan.sha256, bytes: plan, formatVersion: envelope.plan.formatVersion, kernelSchema: envelope.plan.kernelSchema }, assets };
}

/** Hold each platform's bake graph to the bundle its stream publishes. A TypeScript app's widget and activity
 * generation lists its module pair (`typescript/`, bake/src/widgets.rs), which the web bundle carries as its own
 * module instead: that platform's bundle (`bundle.platforms`) adds the pair its bake made, and leaves out the
 * texture families its devices do not read (scripts/texture-families.mjs). Any other difference refuses. */
export function holdBundles(bundle, builds, directory) {
  const cards = (b) => canonicalJson([{ name: 'app.plan', sha256: b.plan.sha256, bytes: b.plan.bytes.length },
    ...b.assets.map((a) => ({ name: a.name, sha256: a.sha256, bytes: a.bytes.length }))].sort((a, c) => a.name.localeCompare(c.name)));
  const { platforms, ...base } = bundle;
  for (const [platform, build] of Object.entries(builds)) {
    const pair = bakedEntryAssets(directory, build, (name) => name.startsWith('typescript/'));
    const unbundled = unbundledTextures(base.assets.map((a) => a.name), build.compat.inputs?.textureFamily);
    if (pair.length || unbundled.size) bundle.platforms = { ...bundle.platforms, [platform]: { ...base, assets: [...base.assets.filter((a) => !unbundled.has(a.name)), ...pair], thinned: base.assets.filter((a) => unbundled.has(a.name)) } };
    const graph = build.graph.artifacts.map(({ name, sha256, bytes }) => ({ name, sha256, bytes })).sort((a, c) => a.name.localeCompare(c.name));
    if (canonicalJson(graph) !== cards(bundle.platforms?.[platform] ?? base)) refuse(`${platform} bake graph differs from the packaged bundle`);
  }
}

/** Compile the actual target/grants producer. Analysis artifacts have no
 * launchable production sequence; publication returns the receipt for a
 * subsequent strict release bake. */
export function buildFor(app, platform, sourceRoot, run) {
  if (platform === 'linux') try { linuxBin(app); } catch (error) { refuse(error.message); }
  const target = bakeTarget(platform);
  const env = deployBakeEnv(app, sourceRoot);
  // By target, not platform: on a Mac the Linux host builds for this Mac's
  // own triple, and with another deployment target it and the macOS bake
  // rebuilt each other's crates (objc2 records MACOSX_DEPLOYMENT_TARGET).
  const apple = platform === 'ios' ? 'ios' : target.includes('-apple-darwin') ? 'macos' : null;
  if (apple) {
    const sdk = spawnSync('xcrun', ['--sdk', apple === 'ios' ? 'iphoneos' : 'macosx', '--show-sdk-path'], {encoding:'utf8'});
    if (sdk.status !== 0) refuse(`the ${apple} SDK is unavailable: ${sdk.stderr}`);
    env[apple === 'ios' ? 'IPHONEOS_DEPLOYMENT_TARGET' : 'MACOSX_DEPLOYMENT_TARGET'] = apple === 'ios' ? '17.0' : '14.0';
    env.EXACT_APPLE_LINK = 'plan'; // a compatibility input: link as the production archive does (host/apple/link.mjs)
  }
  const profile = ['ios', 'macos'].includes(platform) ? appleProduction(app, platform).profile : platform === 'android' ? androidProduction(app).profile : 'release';
  const build = buildBake(app, platform, target, {env, analysis:true, profile});
  copyBake(app, run, build, env.EXACT_BAKE_OUTPUT);
  return build;
}

export { classifyArtifacts } from './app.mjs';

// --------------------------------------------------------------- classifying

/** Native deployment targets, including binary-only L=0: what `deploy.store` and `deploy.binaries` name, else what `host` names (LLP 1153 D1.1). An explicit selection omits unselected targets before validation. */
export function nativePlatforms(manifest, selection = []) {
  const deploy = manifest.deploy ?? {};
  const named = [...new Set([...Object.keys(deploy.store ?? {}), ...Object.keys(deploy.binaries ?? {})])].filter((p) => p !== 'web');
  const candidates = named.length ? named : Object.keys(manifest.host ?? {});
  const selected = candidates.filter((p) => !selection.length || selection.includes(p));
  const unknown = named.filter((p) => selected.includes(p) && !PLATFORMS.includes(p));
  if (unknown.length) refuse(`app.json names the platform${unknown.length > 1 ? 's' : ''} ${unknown.join(', ')} under deploy; this repo builds ${PLATFORMS.join(', ')}`);
  return PLATFORMS.filter((p) => p !== 'web' && selected.includes(p));
}
/** Whether the manifest names a native platform, under `host` or `deploy`; one that names none ships the web root alone, with no stream and no envelope, and its deploy bakes nothing (LLP 1153 D1.5, D3.6). */
export const namesNative = (manifest) => [manifest.host, manifest.deploy?.store, manifest.deploy?.binaries].some((table) => Object.keys(table ?? {}).some((p) => p !== 'web'));

/** The table (LLP 1030 D3; 1030.000 D3 item 3): the origin row, a row per stream, a binary row per stream whose cohort this snapshot is not. Nothing is written. */
export async function classify({ app, opts, origin, channel, snapshot, release, web, bundle, compat, builds, platforms, wantOrigin, candidates = new Map(), knownStreams = [], anchors = new Map(), signer = null, recoveryBuilds = [] }) {
  const notes = [];
  if (snapshot.dirty) {
    const shown = snapshot.changes.slice(0, 20);
    const remainder = snapshot.changes.length - shown.length;
    notes.push(`UNCOMMITTED CHANGES under ${relative(snapshot.repo, app.dir) || '.'} are in this snapshot (--dirty): ${shown.join(', ')}${remainder ? `, … and ${remainder} more (all are in --json)` : ''}`);
  }
  const rows = [];

  if (wantOrigin) {
    const files = { new: [], changed: [], current: [], removed: [] };
    let unavailable = null;
    try {
      const before = await origin.get(webRootPath);
      const previous = before ? parseWebRoot(before) : null;
      const names = webRootFiles(web);
      const oldNames = previous ? previous.files.map((f) => f.name)
        : origin.dir && existsSync(origin.dir) ? listPublicFiles(origin.dir) : [];
      for (const rel of names) {
        const bytes = readStaticCandidate(web, rel);
        const card = previous?.files.find((f) => f.name === rel);
        const have = await origin.get(previous ? `${webReleasePath(previous.id)}/${rel}` : rel);
        if (!have || previous && !card) files.new.push(rel);
        else if (previous ? card.sourceSha256 !== sha256(bytes) || card.sha256 !== sha256(have) || card.bytes !== have.length : !have.equals(bytes)) files.changed.push(rel);
        else files.current.push(rel);
      }
      files.removed = oldNames.filter((name) => !names.includes(name));
      // A fixed-file root is never a completed release, even when bytes match.
      if (!previous && !files.new.length && !files.changed.length && names.length) {
        files.changed.push(files.current.shift());
      }
    } catch (error) { if (!(error instanceof OriginUnavailable)) throw error; unavailable = error.message; }
    rows.push({ kind: 'origin', compatibilityId: compat.web?.id ?? null,
      action: unavailable ? 'unavailable' : files.new.length + files.changed.length + files.removed.length ? 'publish' : 'current', files,
      ...(unavailable ? { reason: unavailable } : {}) });
  }

  // This snapshot's own cohorts, and a stream a production receipt starts (an Android APK's, LLP 1030.007 D4).
  const own = [...platforms.filter(platform => compat[platform]).map(platform=>({platform,compatibilityId:compat[platform].id})),
    ...knownStreams.filter(s=>s.build&&!s.head&&!compat[s.platform]).map(s=>({platform:s.platform,compatibilityId:s.stream.compatibilityId}))];
  const declared = app.manifest.deploy?.streams?.filter(s=>s.channel===channel) ?? null;
  let others=[];
  if(platforms.some(p=>compat[p]?.inputs?.store?.L!=='0')) {
    try {
      const listed=declared?.map(s=>s.compatibilityId) ?? await origin.list(`.exact/${channel}`);
      if(listed===null && origin.kind==='https') notes.push('stream discovery is unavailable; name deploy.streams to classify older cohorts');
      others=(listed??[]).filter(id=>!(channel===webRootStream.channel && id===webRootStream.compatibilityId)&&!own.some(o=>o.compatibilityId===id));
    } catch(error) { if(!(error instanceof OriginUnavailable))throw error;notes.push(`stream discovery unavailable: ${error.message}`); }
  }
  const binary = new Map(), validators = new Map();
  const keyId=app.manifest.deploy?.signing?.key;
  const signingKey=keyId?{id:keyId,public:app.manifest.deploy.signing.keys?.[keyId]}:null;
  for(const item of [...own,...others.map(compatibilityId=>({platform:null,compatibilityId}))]) {
    let {platform,compatibilityId}=item;
    const stream={channel,compatibilityId};
    if(platform && compat[platform]?.inputs?.store?.L==='0') {binary.set(platform,{compatibilityId,reason:'store.L=0: links no update store; deliver changes in the platform binary'});continue;}
    const known = knownStreams.find(s => s.stream.compatibilityId === compatibilityId);
    let head,record,admission;
    try {
      head=await origin.head(stream);
      admission=head?await admitHead(origin,head,app,stream):null;
      // The cohort the locked publication recovers, and the card its head signs (`publishStream`).
      record = await recoverCohort(origin, app, stream, admission, known?.build ?? builds?.[platform], recoveryBuilds.map((b) => b.compat));
    }
    catch(error) {
      if(!(error instanceof OriginUnavailable))throw error;
      rows.push({kind:'stream',platform,channel,compatibilityId,cohort:null,head:null,action:'unavailable',changes:[],reason:error.message});continue;
    }
    if(!head&&!record&&!platform&&!declared)continue;
    const frozen=record?.cohort;
    platform ??= frozen?.compat?.inputs?.platform ?? record?.platform ?? known?.platform ?? null;
    if(opts.platform?.length&&platform&&!opts.platform.includes(platform))continue;
    if(platform&&compat[platform]?.inputs?.store?.L==='0')continue;
    const update = candidates.get(compatibilityId);
    if (update?.note) notes.push(update.note);
    const candidate=update?.build ?? builds?.[platform];
    // No stream yet: the build that will embed the initial publication owns
    // the capabilities. Existing streams require their signed frozen receipt.
    // A stream a production receipt starts is that binary's cohort.
    const started=!head&&!record&&known?.build?known:null;
    const installed=frozen ?? started?.cohort ?? (!head&&!record&&candidate?cohortReceipt(candidate):null);
    if(started) notes.push(`${platform} stream ${compatibilityId.slice(0,8)} starts from the production build receipt ${anchors.get(compatibilityId) ?? '(its path not given)'}: binary ${started.cohort.binary.slice(0,12)}`);
    const inputs = installed?.compat?.inputs
      ? validateCohort(app, stream, installed.compat.inputs, null, { builds: [known?.build, builds?.[platform], ...recoveryBuilds].filter(Boolean) })
      : compat[platform]?.inputs;
    const receipt = installed && inputs !== installed.compat?.inputs ? { ...installed, compat: { ...installed.compat, inputs } } : installed;
    const selectedBundle=update?.bundle ?? streamBundle(bundle,platform,inputs);
    const check=classifyArtifacts(candidate,installed,signingKey,selectedBundle.assets);
    if (update?.reason) { check.bundle = false; check.missing = [update.reason]; }
    if (!update && check.bundle && installed.binaryInputs && (head || record)) {
      try { await readBinaryInputFile(origin, installed, known?.build ?? builds?.[platform]); }
      catch (error) {
        if (!(error instanceof Refusal)) throw error;
        check.bundle = false;
        check.missing = [error.message];
      }
    }
    // A plan whose first frame the binary's own data crate baked is for the binary built from that crate (LLP 1030.007
    // D5): an older binary keeps its bundle, and only a new binary carries the change.
    if (update?.nativeData?.length) { check.bundle = false; check.warnings = []; check.missing = [`its binary predates these native sources: ${update.nativeData.join(', ')}`]; }
    if (check.bundle && signer) validateCohort(app, stream, inputs, signer, { checkInputs: false });
    const changes = headChanges(admission, selectedBundle, sunsetFor(app, stream), {
      hasHead: Boolean(head),
      requireCohort: Boolean(installed),
      displayName: app.displayName,
      verify: head ? { bytes: head.bytes, app, stream, inputs } : null,
    });
    const mark = check.bundle ? readMark(resolveKeysDir(opts?.keys), app, stream) : null;
    const above = opts?.seqAbove ?? 0;
    if (check.bundle && admission?.usable && !changes.length && ((mark !== null && admission.seq < mark) || (above > 0 && admission.seq <= above))) {
      const note = mark !== null && admission.seq < mark ? `origin seq ${admission.seq} is below local mark ${mark}` : `origin seq ${admission.seq} is at or below --seq-above ${above}`;
      changes.push({ name: 'exact.json', change: 'advance', note });
    }
    let validate = null;
    if (check.bundle) {
      const cohortCard = record?.cohortCard ?? null;
      validate = streamHeadValidator({ app, bundle: selectedBundle, stream, release, signer: signer ?? (signingKey?.id ? { keyId: signingKey.id, publicKey: signingKey.public } : null),
        cohortCard, cohort: !cohortCard && receipt ? receipt : null, cohortBytes: !cohortCard ? record?.cohortBytes ?? null : null });
      validators.set(compatibilityId, validate);
    }
    let seq=admission?.seq;
    if(changes.length && (check.bundle || item.platform)) {
      const at = `the head at ${origin.describe()}/${streamPath(stream)}/exact.json`;
      try {
        const originSeq = await originFloor(origin, app, stream, admission, at, { roots: receipt?.compat?.inputs?.keys });
        if (check.bundle) {
          seq = allocateSeq(originSeq, above, mark, at);
          validate(seq);
          if (!opts?.yes && mark !== null && originSeq < mark) notes.push(behindMarkNotice(stream, originSeq, mark, seq));
        } else {
          seq = originSeq + 1;
        }
      }
      catch(error) {
        if(!(error instanceof OriginUnavailable))throw error;
        rows.push({kind:'stream',platform,channel,compatibilityId,cohort:null,head:null,action:'unavailable',changes:[],reason:error.message});continue;
      }
    }
    if(admission&&!admission.usable)notes.push(`the head of ${streamPath(stream)} is unusable: ${admission.problem}`);
    notes.push(...check.warnings);
    const jsonSeq = (value) => (typeof value === 'bigint' ? value.toString() : value);
    rows.push({kind:'stream',platform,channel,compatibilityId,
      cohort:inputs?{L:inputs.store?.L??'?',E:inputs.executors??[]}:null,
      head:head?{seq:jsonSeq(admission.seq),sha256:head.sha256,release:admission.usable?(admission.head.release??null):(head.json.release??null),...(!admission.usable?{unusable:admission.problem}:{})}:null,
      action:check.bundle?(changes.length?'bundle':'current'):'binary',seq:jsonSeq(seq),changes:check.bundle?changes:[],
      ...(check.bundle?{receipt}:{reason:check.missing.join('; ')}),
    });
    const pending=candidate?.pendingInputs ?? [], listed=pending.length>12?`${pending.slice(0,12).join(', ')} and ${pending.length-12} more (all are in --json)`:pending.join(', ');
    if (pending.length) binary.set(platform, { compatibilityId, pendingInputs: pending, reason: platform==='android'
      ? `native inputs differ from the APK's: ${listed}; ${binaryCommand(app,'android')}`
      : `binary inputs changed: ${listed}; a native bake determines the new compatibility id` });
    else if(candidate&&compat[platform]&&(check.binary||!head&&!record)) binary.set(platform,{compatibilityId:compat[platform].id,reason:`binary inputs ${installed?.binary===candidate.binary.sha256?'have no previous release':'changed'}; compatibility id ${installed?.compat.id===candidate.compat.id?'unchanged':`moves to ${candidate.compat.id}`}`});
  }
  // Android's binary is the APK, which its own verb builds (LLP 1030.006 D6, LLP 1030.007 D5).
  if(platforms.includes('android')) {
    const apk=binaryCommand(app,'android');
    const android=rows.filter(r=>r.kind==='stream'&&r.platform==='android');
    if(app.manifest.deploy?.store?.android!=='A') binary.set('android',{compatibilityId:null,reason:`deploy.store.android is "0": the APK links no update store; deliver changes in ${apk}`});
    else if(!android.length) binary.set('android',{compatibilityId:null,reason:`no Android stream on ${channel} and no production APK receipt to start one: ${apk}, with EXACT_UPDATE_GENESIS=1 for a new stream; then deploy or push publishes its first update`});
    else for(const row of android.filter(r=>r.action==='binary')) row.reason=`${row.reason}; ${apk}`;
  }
  for(const [platform,card] of binary) rows.push({kind:'binary',platform,action:'binary',...card});

  const result = { release, snapshot: { id: snapshot.id ?? snapshot.commit, commit: snapshot.commit, dirty: snapshot.dirty, changes: snapshot.changes,
    ...(snapshot.sources ? { sources: snapshot.sources.map(({ roles, commit, workingSha256 }) => ({ roles, commit, workingSha256 })) } : {}) },
  app: { id: app.id, name: app.displayName }, channel, origin: { kind: origin.kind, location: origin.describe() }, dryRun: !opts.yes, notes, rows,
  // What the app can reach (LLP 1069.008 D7): the bake's rows, the same union on every platform, and the vendor keys.
  reach: withVendorReach((compat.web ?? Object.values(compat).find((c) => c?.reach))?.reach?.rows ?? null, app.manifest) };
  Object.defineProperty(result, 'validators', { value: validators });
  return result;
}

/** The reach table (LLP 1069.008 D7): each grant line, its purpose in the
 * base locale, and what enforces it: the runtime, the OS, or only a native
 * module's declaration. */
export function renderReach(rows) {
  if (!rows?.length) return [];
  const width = (key, cap) => Math.min(cap, Math.max(key.length, ...rows.map((r) => (r[key] ?? '—').length + (key === 'purpose' && r.purpose ? 2 : 0))));
  const g = width('grant', 44), p = width('purpose', 44);
  return ['what this app can reach:', `  ${'reach'.padEnd(g)}  ${'purpose'.padEnd(p)}  enforced by`,
    ...rows.map((r) => `  ${r.grant.padEnd(g)}  ${(r.purpose ? JSON.stringify(r.purpose) : '—').padEnd(p)}  ${r.enforced}`)];
}

// ------------------------------------------------------------------ printing

/** The table in D3's shape: the release line, one row per line with its carrier on the right. */
export function renderTable(table) {
  const line = (label, detail, action) => `${label.padEnd(8)} ${detail.padEnd(60)} → ${action}`;
  const out = [`release ${table.release} · snapshot ${(table.snapshot.id ?? table.snapshot.commit).slice(0, 12)}${table.snapshot.dirty ? ' (DIRTY)' : ''} · channel ${table.channel} · origin ${table.origin.location}${table.origin.kind === 'https' ? ' (read-only)' : ''}`];
  for (const note of table.notes) out.push(`!! ${note}`);
  for (const row of table.rows) {
    if (row.kind === 'origin') {
      const f = row.files;
      if (row.action === 'unavailable') { out.push(line('origin', `web app: ${row.reason}`, 'unavailable')); continue; }
      const summary = [f.new.length ? `${f.new.length} new` : '', f.changed.length ? `${f.changed.length} changed` : '', f.current.length ? `${f.current.length} current` : '', f.removed?.length ? `${f.removed.length} removed` : ''].filter(Boolean).join(', ');
      const named = [...f.changed, ...f.new, ...(f.removed ?? [])].filter((n) => !n.startsWith('assets/') && !n.startsWith('deck/') && !n.startsWith('shaders/')).slice(0, 6);
      out.push(line('origin', `web app${row.compatibilityId ? ` (cohort ${row.compatibilityId.slice(0, 8)})` : ''}: ${summary}${named.length ? ` — ${named.join(', ')}` : ''}`, row.action === 'publish' ? 'publish (atomic web root)' : 'current'));
      continue;
    }
    if (row.kind === 'binary') {
      out.push(line(row.platform, row.reason, 'binary'));
      continue;
    }
    const cohort = row.cohort ? ` (L=${row.cohort.L}, E={${row.cohort.E.join(',')}})` : '';
    const head = row.head ? ` — head seq ${row.head.seq}${row.head.release ? ` (${row.head.release})` : ''}` : ' — no head';
    out.push(`${(row.platform ?? '?').padEnd(8)} stream ${row.compatibilityId.slice(0, 8)}${cohort}${head}`);
    if (row.action === 'unavailable') { out.push(line('', row.reason, 'unavailable')); continue; }
    if (row.action === 'binary') { out.push(line('', row.reason, 'binary')); continue; }
    if (row.action === 'current') { out.push(line('', 'app.plan and every asset as the head names them', `current (seq ${row.seq})`)); continue; }
    const assets = row.changes.filter((c) => c.name !== 'app.plan');
    const detail = !row.head
      ? `app.plan, ${assets.length} asset${assets.length === 1 ? '' : 's'}: new`
      : row.changes.map((c) => `${c.name} ${c.change}${c.note ? ` (${c.note})` : ''}`).join(', ');
    out.push(line('', detail, `bundle seq ${row.seq}`));
  }
  const binaries = table.rows.filter((r) => r.action === 'binary'), names = (rows) => [...new Set(rows.map((r) => [r.platform ?? '?', r.compatibilityId?.slice(0, 8)].filter(Boolean).join(' ')))].join(', ');
  const apks = binaries.filter((r) => r.platform === 'android'), later = binaries.filter((r) => r.platform !== 'android');
  if (later.length) out.push(`binary needed: ${names(later)} — a later verb (LLP 1030.000 §6); independently safe bundle rows still publish`);
  if (apks.length) out.push(`new APK needed: ${names(apks)} — ${APK_COMMAND}; independently safe bundle rows still publish`);
  out.push(...renderReach(table.reach));
  return out.join('\n');
}

// ---------------------------------------------------------------- publishing

/** A web root's public files: the wasm build's allowlist, and a JS-target
 * root's whole tree besides (its content-named chunks and rendered pages;
 * no dot path but the allowlist's, so never its `.gen`). */
function webRootFiles(web) {
  const names = new Set(listPublicFiles(web));
  // A JS-target build publishes its whole tree, less a development source map:
  // it names the app's source files, and publication omits it (README, maps).
  if (!existsSync(resolve(web, 'app.wasm'))) for (const name of listBuildFiles(web)) if (!name.endsWith('.plan.map.json')) names.add(name);
  return [...names].sort();
}

/** Capture one complete web graph. The identity binds every original byte
 * and this encoding version; generated links all name that immutable tree. */
export function webRelease(web) {
  const files = webRootFiles(web).map((name) => ({ name, body: readStaticCandidate(web, name) }));
  const source = files.map(({ name, body }) => ({ name, sha256: sha256(body) }));
  const id = sha256(canonicalBytes({ webRoot: 1, source }));
  const prefix = `/${webReleasePath(id)}/`;
  let report = null;
  for (const file of files) {
    file.sourceSha256 = sha256(file.body);
    if (file.name === 'index.html') {
      const html = file.body.toString('utf8');
      // @ref LLP 1038 D7 — a bake anchors deep locations at /; a published
      // page anchors assets in its captured release, keeping the location.
      const base = /<base\s+href=["']\/["']\s*\/?\s*>/i;
      if (/<base\b/i.test(html.replace(base, ''))) refuse('the baked index defines a non-root or duplicate base URL');
      file.body = Buffer.from(base.test(html) ? html.replace(base, `<base href="${prefix}">`)
        : html.replace(/(<meta charset="utf-8">)/i, `$1\n<base href="${prefix}">`));
      if (!file.body.toString('utf8').includes('<base ')) file.body = Buffer.from(`<base href="${prefix}">\n${html}`);
      file.body = Buffer.from(file.body.toString().replace('href="./exact.json"', `href="${prefix}exact.json"`));
    } else if (file.name.endsWith('.html') && /<base\s+href=["']\/["']\s*\/?\s*>/i.test(file.body.toString('utf8'))) {
      // The shell and rendered pages resolve their assets within the release.
      file.body = Buffer.from(file.body.toString('utf8').replace(/<base\s+href=["']\/["']\s*\/?\s*>/i, `<base href="${prefix}">`));
    } else if (file.name === 'manifest.json') {
      const manifest = JSON.parse(file.body.toString('utf8'));
      // Manifest navigation remains canonical after moving the manifest
      // itself. W3C appmanifest resolves id against the start URL's origin;
      // other navigation members resolve against the manifest URL.
      const origin = 'https://exact.invalid';
      const canonical = (value) => {
        if (typeof value !== 'string' || !value) return value;
        const url = new URL(value, origin + '/manifest.json');
        return url.origin === origin ? url.pathname + url.search + url.hash : value;
      };
      for (const key of ['start_url', 'scope', 'id']) if (key in manifest) manifest[key] = canonical(manifest[key]);
      manifest.start_url ||= '/';
      const asset = (row) => {
        if (typeof row?.src !== 'string') return;
        const url = new URL(row.src, origin + '/manifest.json');
        const name = decodeURIComponent(url.pathname.slice(1));
        if (url.origin === origin && files.some((f) => f.name === name)) row.src = prefix + name.split('/').map(encodeURIComponent).join('/') + url.search + url.hash;
      };
      for (const row of [...(manifest.icons ?? []), ...(manifest.screenshots ?? [])]) asset(row);
      for (const shortcut of manifest.shortcuts ?? []) {
        shortcut.url = canonical(shortcut.url);
        for (const icon of shortcut.icons ?? []) asset(icon);
      }
      if (manifest.share_target?.action) manifest.share_target.action = canonical(manifest.share_target.action);
      for (const row of manifest.protocol_handlers ?? []) row.url = canonical(row.url);
      for (const row of manifest.file_handlers ?? []) row.action = canonical(row.action);
      file.body = Buffer.from(JSON.stringify(manifest));
    } else if (file.name === 'exact.json') {
      // The index is published as built: its cards resolve against its own URL.
      const envelope = JSON.parse(file.body.toString('utf8'));
      const index = envelope.assets && files.find((f) => f.name === 'assets.json');
      if (envelope.assets && !index) refuse('web envelope names an asset index the build does not hold');
      for (const card of [envelope.plan, ...(index ? readAssetIndex(envelope.assets, index.body, { bounded: false }) : [])]) {
        const name = card === envelope.plan ? 'app.plan' : card.name;
        const captured = files.find((f) => f.name === name);
        if (!captured || card.sha256 !== sha256(captured.body) || card.bytes !== captured.body.length) refuse(`web envelope does not bind ${name}`);
      }
      envelope.plan.url = prefix + 'app.plan';
      if (envelope.assets) envelope.assets.url = prefix + 'assets.json';
      file.body = canonicalBytes(envelope);
      // Said, never refused: a browser loads a root whatever its envelope weighs.
      report = `the web root's ${envelopeReport(file.body.length, index ? index.body.length : null, envelope.assets?.count ?? 0)}`;
    }
  }
  const pointer = { webRoot: 1, id, files: files.map(({ name, body, sourceSha256 }) => ({ name, sourceSha256, sha256: sha256(body), bytes: body.length })) };
  return { pointer, files, report };
}

/** Every payload lands immutably and is read back before the only mutable
 * pointer moves. A failed or concurrent publish cannot damage the prior graph. */
export async function publishRoot({ origin, row, web, log = () => {} }) {
  const { pointer, files, report } = webRelease(web);
  return origin.withLock(webRootStream, async () => {
    const before = await origin.get(webRootPath);
    if (before && parseWebRoot(before).id === pointer.id) {
      const complete = await Promise.all(pointer.files.map(async (card) => {
        const have = await origin.get(`${webReleasePath(pointer.id)}/${card.name}`);
        return have && sha256(have) === card.sha256 && have.length === card.bytes;
      }));
      if (complete.every(Boolean)) return { ...row, action: 'current', root: pointer.id };
    }
    for (const file of files) {
      const path = `${webReleasePath(pointer.id)}/${file.name}`;
      await origin.put(path, file.body, { immutable: true });
      const have = await origin.get(path);
      if (!have?.equals(file.body)) refuse(`web release readback failed: ${path}`);
    }
    const bytes = canonicalBytes(pointer);
    try { await origin.putHead(webRootStream, bytes, { previousDigest: before ? sha256(before) : null }); }
    catch (error) {
      // A transport failure after commit is success only when exact readback
      // proves this pointer won; otherwise preserve the original refusal.
      if (!(await origin.get(webRootPath))?.equals(bytes)) throw error;
    }
    log(`  origin: ${files.length} immutable files verified; atomic web root ${pointer.id.slice(0, 12)}${report ? `; ${report}` : ''}`);
    return { ...row, action: 'published', root: pointer.id, written: files.map((f) => f.name) };
  });
}

// -------------------------------------------------------------------- deploy

async function deployCaptured(opts, capsule) {
  if (capsule?.version !== 1 || typeof capsule.run !== 'string'
    || typeof capsule.sourceRoot !== 'string' || typeof capsule.exactRoot !== 'string'
    || typeof capsule.release !== 'string' || !capsule.snapshot || !capsule.app
    || !Array.isArray(capsule.snapshot.sources)
    || capsule.snapshot.sources.some((source) => typeof source?.repo !== 'string')) {
    refuse('the private deploy capsule is malformed');
  }
  const run = canonicalPath(capsule.run);
  const sourceRoot = canonicalPath(capsule.sourceRoot);
  const exactRoot = canonicalPath(capsule.exactRoot);
  const liveRepos = capsule.snapshot.sources.map((source) => canonicalPath(source.repo));
  if (basename(sourceRoot) !== 'source' || !basename(dirname(sourceRoot)).startsWith('exact-source-capture-')
    || liveRepos.some((repo) => inside(repo, sourceRoot)) || !inside(sourceRoot, exactRoot)
    || inside(run, sourceRoot) || inside(sourceRoot, run) || exactRoot !== canonicalPath(ROOT)) {
    refuse('the private deploy capsule does not name this captured source tree');
  }
  process.env.CARGO_TARGET_DIR = canonicalPath(capsule.app.target);
  if (capsule.app.external) process.env.EXACT_APP_DIR = canonicalPath(capsule.app.dir);
  else delete process.env.EXACT_APP_DIR;
  // A path names the live tree; a name must retain the caller's crate identity.
  const selector = opts._[0];
  const app = resolveApp(/[\\/]|^\.\.?$/.test(selector ?? '') ? capsule.app.dir : selector);
  requireReleasePins(app);
  if (canonicalPath(app.dir) !== canonicalPath(capsule.app.dir)
    || canonicalPath(app.workspace) !== canonicalPath(capsule.app.workspace)) {
    refuse('the captured app resolver does not select the app and workspace frozen by the launcher');
  }
  // An Apple build writes this Swift source into its checkout, and a receipt's evidence lists it (swiftTargetInputs).
  writeAppleBatchReader();
  const snapshot = capsule.snapshot;
  const release = capsule.release;
  const channel = opts.channel ?? channelOf(app.manifest);
  validateChannel(channel);
  const originSpec = opts.origin ?? channelOrigin(app.manifest, channel) ?? app.origin;
  if (!originSpec) refuse(`no origin for the channel ${channel}: pass --origin <dir|url> or name deploy.channels.${channel} in app.json`);
  const origin = openOrigin(originSpec);
  if (opts.origin && origin.kind === 'appdrop') checkAppdropSigning(app.manifest);
  // An origin that holds only update streams (AppDrop) publishes no web root.
  if (origin.servesWeb === false && (opts.only === 'origin' || opts.platform.includes('web'))) refuse(`${origin.describe()} holds update streams, not a web app: publish the web root to another origin`);
  // Nor does a variant, on any origin: it would replace the site with the variant's build (LLP 1030.008 D7).
  const variant = app.manifest.variant?.name;
  if (variant && (opts.only === 'origin' || opts.platform.includes('web'))) refuse(`variant ${variant} publishes no web root or association files (LLP 1030.008 D7): deploy its native streams, or the app without --variant`);
  const wantOrigin = !variant && origin.servesWeb !== false && opts.only !== 'bundle' && (!opts.platform.length || opts.platform.includes('web'));
  const platforms = opts.only === 'origin' ? [] : nativePlatforms(app.manifest, opts.platform);
  if (!wantOrigin && !platforms.length) refuse(`nothing to classify: ${opts.only ? `--only ${opts.only}` : ''} ${opts.platform.length ? `--platform ${opts.platform.join(',')}` : ''} leaves no row`);
  const log = (text) => process.stderr.write(`${text}\n`);

  // Refuse before the bake what the bake cannot fix: a read-only origin, a missing or mismatched key.
  const keysDir = opts.yes && platforms.length ? resolveKeysDir(opts.keys, null, process.env) : null;
  if (opts.yes && !origin.writable) refuse(`${origin.describe()} is an https origin, read-only in v1: point --origin at the directory the host serves (an object-store adapter with a conditional put is owed)`);
  const signer = opts.yes && platforms.length ? loadSigner(app, keysDir) : null;
  if (signer) log(`signing as ${signer.keyId} (${signer.path})`);
  if (signer) origin.useSigner?.(signer);

  const env = sealedSourceEnv(sourceRoot, { CARGO_TARGET_DIR: app.target, EXACT_UPDATE_TRUST: 'production' });
  // The live app's production receipts can restore a missing cohort. An Android receipt
  // also starts its stream (LLP 1030.006 D6, LLP 1030.007 D4).
  const receipts = capsule.receipts, compatReceipts = capsule.compatReceipts ?? [];
  if (!Array.isArray(receipts) || receipts.some((r) => typeof r?.path !== 'string' || r.build?.version !== 1 || r.build.compat?.inputs?.app !== app.id)) refuse('the private deploy capsule names malformed production receipts');
  if (!Array.isArray(compatReceipts) || compatReceipts.some((c) => typeof c?.id !== 'string' || c.inputs?.app !== app.id || c.inputs?.trust !== 'production')) refuse('the private deploy capsule names malformed production compatibility receipts');
  const knownStreams = platforms.length ? await streams(origin, app, channel, { deploying: true, platforms, builds: receipts.map((r) => r.build), exact: compatReceipts }) : [];
  const anchors = new Map(receipts.map((r) => [r.build.compat.id, r.path]));
  const nativeBakes = platforms.filter(platform => platform !== 'android' && (
    !knownStreams.some(s => s.platform === platform && s.cohort)
    || knownStreams.some(s => (s.platform === platform || s.platform === null) && (s.needsEvidenceBake || s.needsCohortBake))
  ));
  if (nativeBakes.includes('linux')) try { linuxBin(app); } catch (error) { refuse(error.message); }
  const webOnly = app.manifest.game === undefined && !namesNative(app.manifest);
  log(`snapshot ${snapshot.id}${snapshot.sources.length > 1 ? ` (${snapshot.sources.map((source) => `${source.roles.join('+')} ${source.commit.slice(0, 7)}`).join(', ')})` : ''}${snapshot.dirty ? ' + uncommitted changes (--dirty)' : ''}; ${webOnly ? 'building the web root, no stream named,' : 'baking'} into ${run}`);
  const web = webOnly ? null : bake(app, run, exactRoot, sourceRoot, { wantOrigin });
  const webRoot = wantOrigin && app.manifest.game === undefined ? bakeJs(app, run, web, exactRoot, sourceRoot) : web;
  const bundle = webOnly ? null : readBundle(web, app);
  const builds = webOnly ? {} : {web:readBuilds(app,{EXACT_UPDATE_TRUST:'production',EXACT_BAKE_OUTPUT:resolve(run,'bake')}).find(r=>r.compat.inputs.platform==='web')};
  if(!webOnly&&!builds.web)refuse('the web build emitted no completed graph receipt');
  for(const platform of nativeBakes)builds[platform]=buildFor(app,platform,sourceRoot,run);
  const compat=Object.fromEntries(Object.entries(builds).map(([p,r])=>[p,r.compat]));
  if (!webOnly) holdBundles(bundle, builds, resolve(run, 'bake'));
  if (!webOnly && rustPackage(app) && nativeBakes.length) {
    const held = bundle.platforms ?? {};
    bundle.platforms = {};
    const env = sealedSourceEnv(sourceRoot, {CARGO_TARGET_DIR:app.target,EXACT_UPDATE_TRUST:'production'});
    const nativeTargets = [...new Set(nativeBakes.filter(p=>['native','tiered'].includes(builds[p].compat.inputs.rustMode)).map(p=>builds[p].compat.target))];
    const variants = new Map();
    for (const target of nativeTargets.length ? nativeTargets : [null]) variants.set(target, await buildRust(app,{compat:builds.web.compat,env,nativeTarget:target,plan:bundle.plan.bytes,profile:'release'}));
    for (const platform of nativeBakes) {
      const build=builds[platform];
      let produced=variants.get(build.compat.target) ?? variants.values().next().value;
      // The signed module of the stream's last published release stands for
      // identical code signed with the same certificate (rust.mjs).
      const signed=['native','tiered'].includes(build.compat.inputs.rustMode) && build.compat.target.includes('apple');
      const reused=signed && publishedSignature(produced?.variants.native?.bytes, await publishedModule(origin, app, {channel, compatibilityId:build.compat.id}));
      if (reused) { produced={...produced,variants:{...produced.variants,native:{...produced.variants.native,bytes:reused}}}; log(`  ${platform}: the published Rust module's signature stands (same code, same certificate)`); }
      const result=rustBundle(app,held[platform] ?? bundle,build,produced);
      builds[platform]=result.build; bundle.platforms[platform]=result.bundle;
    }
  }
  if (!webOnly) log(`compatibility ids: ${Object.entries(compat).map(([p, c]) => `${p} ${c.id}`).join(', ')}`);

  const recoveryBuilds = [...Object.values(builds).filter(Boolean), ...compatReceipts.map((c) => ({ trust: 'production', compat: c }))];
  for (const stream of knownStreams) {
    const baked = builds[stream.platform];
    if ((stream.needsEvidenceBake || !stream.build) && baked?.compat.id === stream.stream.compatibilityId) stream.build = baked;
  }
  const updates = await streamCandidates(app, origin, knownStreams.filter(s => s.cohort), env, { snapshot: { bundle, compat: builds.web?.compat, graph: builds.web?.graph }, recoveryBuilds });
  const candidates = new Map(updates.map(update => [update.row.compatibilityId, update]));
  const activeKeys = signer ? resolveKeysDir(keysDir, signer, process.env) : keysDir;
  const table = await classify({ app, opts: activeKeys ? { ...opts, keys: activeKeys } : opts, origin, channel, snapshot, release, web: webRoot, bundle, compat, builds, platforms, wantOrigin, candidates, knownStreams, anchors, signer, recoveryBuilds });
  if (webOnly) table.notes.push('app.json names no native platform under host or deploy, so this publishes the web root alone: no stream, and no envelope for a native client');
  if (opts.yes) {
    const markStreams = table.rows.filter((row) => row.kind === 'stream' && (row.action === 'bundle' || row.action === 'current'))
      .map((row) => ({ ...row, unchanged: row.action === 'current', headSeq: row.head?.seq ?? null, originSeq: row.action === 'bundle' && Number.isSafeInteger(row.seq) && row.seq > 0 ? Math.max(row.head?.seq ?? 0, row.seq - 1) : row.head?.seq ?? 0, validate: table.validators?.get(row.compatibilityId) }));
    if (markStreams.length) await verifyMarksWritable(activeKeys ?? resolveKeysDir(opts.keys, null, process.env), app, markStreams, { above: opts.seqAbove ?? 0, signer });
  }
  if (!opts.json) console.log(renderTable(table));

  if (!opts.yes) {
    if (opts.json) console.log(stringifyExactJson(table));
    else console.log('dry run: nothing written — add --yes to publish');
    return 0;
  }

  const published = [];
  const refused = [];
  const failed = [];
  log('publishing');
  for (const row of table.rows) {
    if (row.kind === 'origin') {
      if (row.action === 'unavailable') { failed.push({ kind: 'origin', error: row.reason }); log(`  origin: unavailable — ${row.reason}`); continue; }
      if (row.action !== 'publish') { published.push({ ...row, action: 'current' }); continue; }
      // A step that fails leaves what was there (D3 item 5); the run goes on to the next row and exits 1.
      try { published.push(await publishRoot({ origin, row, web: webRoot, log })); } catch (e) { failed.push({ kind: 'origin', error: e.message }); log(`  origin: failed — ${e.message}`); }
      continue;
    }
    const name = [row.platform ?? '?', row.kind, row.compatibilityId?.slice(0, 8)].filter(Boolean).join(' ');
    if (row.action === 'unavailable') { failed.push({ platform: row.platform, compatibilityId: row.compatibilityId, error: row.reason }); log(`  ${name}: unavailable — ${row.reason}`); continue; }
    if (row.action === 'binary') { refused.push({ platform: row.platform, compatibilityId: row.compatibilityId, reason: row.reason }); log(`  ${name}: refused — ${row.reason}`); continue; }
    try {
      const update = candidates.get(row.compatibilityId);
      const recoveryBuild = knownStreams.find(s => s.stream.compatibilityId === row.compatibilityId)?.build ?? builds[row.platform];
      const result = await publishStream({ origin, row, bundle: update?.bundle ?? streamBundle(bundle, row.platform, (row.receipt?.compat ?? compat[row.platform])?.inputs), compat: row.receipt?.compat ?? compat[row.platform],
        app, signer, release, snapshot: table.snapshot, opts: { ...(activeKeys ? { ...opts, keys: activeKeys } : opts), env }, log,
        onNotice: (note) => { log(note); if (!table.notes.includes(note)) table.notes.push(note); },
        build: update?.build ?? builds[row.platform], recoveryBuild, recoveryBuilds });
      published.push(result);
      log(result.action === 'published' ? `  ${name}: head seq ${result.seq} (${result.head.sha256.slice(0, 12)}), previous ${result.previous ? result.previous.slice(0, 12) : 'none'}` : `  ${name}: ${result.note}`);
    } catch (e) {
      failed.push({ platform: row.platform, compatibilityId: row.compatibilityId, error: e.message });
      log(`  ${name}: failed — ${e.message}; ${e.headOutcomeUnknown ? 'the head outcome is unknown and must be inspected' : "this release's head is not visible"}`);
    }
  }
  const outcome = { ...table, dryRun: false, published, refused, failed };
  if (opts.json) console.log(stringifyExactJson(outcome));
  else {
    const heads = published.filter((p) => p.kind === 'stream' && p.action === 'published');
    console.log(`published ${release}: ${heads.length} head${heads.length === 1 ? '' : 's'}${published.some((p) => p.kind === 'origin' && p.action === 'published') ? ', the web root' : ''}${published.some((p) => p.kind === 'appdrop' && p.action === 'published') ? ', an AppDrop version' : ''}${refused.length ? `; ${refused.length} refused (binary)` : ''}${failed.length ? `; ${failed.length} FAILED` : ''}`);
  }
  return failed.length ? 1 : 0;
}

/** An explicitly supplied `CARGO_TARGET_DIR` outside the live repositories, or
 * `~/.cache/exact/deploy` (or `$XDG_CACHE_HOME/exact/deploy`), is one cache for every
 * deploy its caller runs. Cargo keys path crates by path and mtime, so a capture at a
 * fresh private path rebuilt every crate on every call. Warm deploys take turns on a
 * lock, capture at one stable path with preserved mtimes, and build in a dedicated Cargo
 * cache beside it that no other build shares — one of each per set of captured
 * repositories, which fixes every absolute path a build records. What is captured, and
 * how it is frozen, is unchanged. */
async function deploy(opts) {
  const locatedApp = resolveApp(opts._[0]);
  if ((locatedApp.manifest.host?.web?.base ?? "/") !== "/") throw new Error("host.web.base: deploy and the signed update store require /; publish the web-build directory at its configured base with a static host or serve");
  requireReleasePins(locatedApp);
  const explicitTarget = process.env.CARGO_TARGET_DIR ? canonicalPath(process.env.CARGO_TARGET_DIR) : null;
  const externalTarget = explicitTarget && ![locatedApp.dir, ROOT].some((dir) => inside(repoTop(dir), explicitTarget)) ? explicitTarget : null;
  const cache = externalTarget ? resolve(externalTarget, 'deploy') : defaultDeployCache([locatedApp.dir, ROOT]);
  if (!cache) return launch(locatedApp, opts);
  const layout = (sources) => sha256(sources.map((source) => source.repo).sort().join('\0')).slice(0, 16);
  mkdirSync(cache, { recursive: true });
  let entered = false;
  try {
    return await filesystemLock(cache, 'held/.lock', () => {
      entered = true;
      return launch(locatedApp, opts, {
        captureRoot: (sources) => resolve(cache, `exact-source-capture-${layout(sources)}`),
        target: (sources) => resolve(cache, `cargo-${layout(sources)}`),
      });
    });
  } catch (error) {
    if (!entered && error.message.includes('locked by another')) {
      const label = externalTarget ? `the Cargo target ${externalTarget}` : `the deploy cache ${cache}`;
      refuse(`another deploy is using ${label}; wait for it, or give this one its own CARGO_TARGET_DIR`);
    }
    throw error;
  }
}

/** The live module graph is only a launcher: freeze and relocate all source,
 * then execute the publisher itself from that captured Exact tree. This keeps
 * app resolution, bake, classification, signing, and publication on one
 * immutable implementation even when the checkout changes during the run. */
function launch(locatedApp, opts, cache = {}) {
  const snapshot = snapshotOf(locatedApp, { ...opts, captureRoot: cache.captureRoot });
  try {
    const release = opts.release ?? defaultRelease(snapshot.id);
    const run = deployRun(locatedApp.target, release);
    const materialized = materializeSnapshot(snapshot, run, locatedApp, cache.target?.(snapshot.sources));
    const capsule = {
      version: 1, snapshot, release, run, sourceRoot: materialized.sourceRoot,
      exactRoot: materialized.exactRoot,
      app: {
        name: locatedApp.name, dir: materialized.app.dir, live: canonicalPath(locatedApp.dir),
        workspace: materialized.app.workspace, target: materialized.app.target,
        external: canonicalPath(locatedApp.workspace) !== canonicalPath(ROOT),
      },
      // The captured process bakes into its own target.
      ...productionBakeReceipts(locatedApp),
    };
    const capsulePath = resolve(materialized.sourceRoot, '.deploy-capsule.json');
    writeFileSync(capsulePath, `${stringifyExactJson(capsule)}\n`, { flag: 'wx', mode: 0o600 });
    const env = sealedSourceEnv(materialized.sourceRoot, {
      CARGO_TARGET_DIR: materialized.app.target,
      EXACT_DEPLOY_CAPSULE: capsulePath,
    });
    const child = spawnSync(process.execPath,
      [canonicalPath(resolve(materialized.exactRoot, 'scripts/deploy.mjs')), ...process.argv.slice(2)],
      { cwd: process.cwd(), env, stdio: 'inherit' });
    const consumed = !existsSync(capsulePath);
    if (child.error) refuse(`could not execute the captured deploy publisher: ${child.error.message}`);
    if (child.status === null) refuse(`the captured deploy publisher ended on signal ${child.signal ?? 'unknown'}`);
    if (!consumed) refuse('the captured deploy publisher exited without consuming its private capsule');
    return child.status;
  } finally {
    disposeSnapshot(snapshot);
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help || !opts._.length) { console.log(USAGE); return opts.help ? 0 : 2; }
  if (opts._[0] === 'keygen') { opts.keys = resolveKeysDir(opts.keys); return keygen(opts, USAGE); }
  const capsulePath = process.env.EXACT_DEPLOY_CAPSULE;
  if (capsulePath) {
    delete process.env.EXACT_DEPLOY_CAPSULE;
    let capsule;
    try { capsule = parseJson(readFileSync(capsulePath, 'utf8')); }
    catch (error) { refuse(`could not read the private deploy capsule: ${error.message}`); }
    rmSync(capsulePath, { force: true });
    return deployCaptured(opts, capsule);
  }
  return deploy(opts);
}

if (process.argv[1] && canonicalPath(process.argv[1]) === canonicalPath(fileURLToPath(import.meta.url))) {
  main().then((code) => { process.exitCode = code; }, (e) => {
    if (e instanceof Refusal) { console.error(`exact deploy: ${e.message}`); process.exitCode = 1; }
    else { console.error(e); process.exitCode = 1; }
  });
}
