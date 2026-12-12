// Publisher preflight, exact-number receipt preservation/recovery, head-size checks,
// and cohort digest validation before binary classification (LLP 1026 D11; #3024).
import { afterAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { receipt as appleReceipt } from '../host/apple/build.mjs';
import { shippedReceipt } from '../host/apple/buildinfo.mjs';
import { cacheBuildInputs } from '../host/web/dev-watch.mjs';
import { writePackagedCompat } from '../host/windows/build.mjs';
import { writeAndroidBuildReceipts } from './agent-android.mjs';
import { classifyArtifacts, compatibilityId, readBake, readBuilds } from './app.mjs';
import { classify, contractCompiler, renderTable } from './deploy.mjs';
import { cohortFiles, cohortReceipt, originFloor } from './deploy-heads.mjs';
import { needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
import { Refusal, canonicalJson, envelopeBytes, loadSigner, parseJson, stringifyExactJson } from './deploy-signing.mjs';
import { appdropOrigin, blobPath, channelOf, channelOrigin, checkAppdropSigning, sha256, streamPath, validateChannel } from './origin.mjs';
import { within } from './paths.mjs';
import { binaryCommand, headChanges, productionBakeReceipts, publishStream, streamCandidates, streamHead, streamHeadValidator, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { streamBundle } from './texture-families.mjs';
import { verifyHeads, verifyRetiredHead } from './verify-heads.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
// The release records these cases publish are kept in a cache of the suite's own (`keptRecords`, deploy-heads.mjs).
const callerCache = process.env.XDG_CACHE_HOME;
const releaseCache = mkdtempSync(join(tmpdir(), 'exact-release-seqs-'));
process.env.XDG_CACHE_HOME = releaseCache;
afterAll(() => {
  if (callerCache === undefined) delete process.env.XDG_CACHE_HOME; else process.env.XDG_CACHE_HOME = callerCache;
  rmSync(releaseCache, { recursive: true, force: true });
});
const DEPLOY = resolve(ROOT, 'scripts/deploy.mjs');
const DEPLOY_SOURCE = readFileSync(new URL('./deploy.mjs', import.meta.url), 'utf8');
const PUSH_SOURCE = readFileSync(new URL('./push.mjs', import.meta.url), 'utf8');

const runKeygen = (args) => spawnSync(process.execPath, [DEPLOY, 'keygen', ...args], { cwd: ROOT, encoding: 'utf8' });

function memoryOrigin() {
  const files = new Map();
  const writes = { blobs: 0, records: 0, heads: 0, total: 0 };
  return {
    kind: 'memory', writable: true, files, writes,
    describe: () => 'memory://origin',
    get: async (path) => files.get(path) ?? null,
    list: async (prefix) => {
      const names = new Set(), head = `${prefix}/`;
      for (const key of files.keys()) if (key.startsWith(head)) names.add(key.slice(head.length).split('/', 1)[0]);
      return [...names].sort();
    },
    head: async (s) => {
      const bytes = files.get(`${streamPath(s)}/exact.json`);
      return bytes ? { bytes, sha256: sha256(bytes), json: JSON.parse(bytes.toString('utf8')) } : null;
    },
    withLock: async (_s, fn) => fn(),
    put: async (path, bytes) => {
      writes.total++;
      if (path.startsWith('.exact/blobs/')) writes.blobs++;
      else if (path.includes('/releases/')) writes.records++;
      files.set(path, Buffer.from(bytes));
      return 'written';
    },
    putHead: async (s, bytes) => {
      writes.total++;
      writes.heads++;
      files.set(`${streamPath(s)}/exact.json`, Buffer.from(bytes));
    },
  };
}

function expectRefusal(fn, pattern) {
  let caught;
  try { fn(); } catch (error) { caught = error; }
  expect(caught).toBeInstanceOf(Refusal);
  expect(caught.message).toMatch(pattern);
}

async function expectRefusalAsync(promise, pattern) {
  let caught;
  try { await promise; } catch (error) { caught = error; }
  expect(caught).toBeInstanceOf(Refusal);
  expect(caught.message).toMatch(pattern);
}


function bundleOf(text) {
  const bytes = Buffer.from(text);
  return { plan: { bytes, sha256: sha256(bytes), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
}

function makeBuild(appId, keyId, publicKey, bundle, platform = 'linux', extraInputs = {}) {
  const target = platform === 'ios' ? 'aarch64-apple-ios' : platform === 'android' ? 'aarch64-linux-android' : 'x86_64-unknown-linux-gnu';
  const inputs = { app: appId, platform, store: { L: 'A' }, executors: [], trust: 'production', keys: { [keyId]: publicKey }, ...extraInputs };
  return {
    version: 1, trust: 'production',
    compat: { id: compatibilityId(inputs), target, inputs },
    graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
    binary: { sha256: '0'.repeat(64) },
  };
}

function makeDeployCaptured(root, app, origin, overrides = {}) {
  const sourceRoot = resolve(root, 'exact-source-capture-fixture/source'), exactRoot = resolve(sourceRoot, 'exact');
  const deployApp = { ...app, dir: exactRoot, workspace: exactRoot, target: root };
  const bindings = {
    ROOT: exactRoot, stringifyExactJson, canonicalPath: (x) => x, basename, dirname, inside: within,
    process: { env: {}, stderr: { write() {} } }, console: { log() {} },
    resolveApp: () => deployApp, requireReleasePins() {}, channelOf: () => 'prod', validateChannel: (x) => x,
    channelOrigin: () => 'memory://origin', openOrigin: () => origin, nativePlatforms: () => ['linux'],
    loadSigner, namesNative: () => true,
    bake: () => root, bakeJs: () => root, readBundle: () => null, readBuilds: () => [],
    buildFor: () => null, linuxBin: () => 'fixture-linux', holdBundles() {}, rustPackage: () => false, resolve,
    sealedSourceEnv: (_, env) => env, writeAppleBatchReader() {},
    streams, streamCandidates: async () => [], classify, renderTable, streamBundle,
    resolveKeysDir, verifyMarksWritable, publishRoot: async () => ({ kind: 'origin', action: 'published' }), publishStream,
    refuse: (m) => { throw new Refusal(m); },
    ...overrides,
  };
  const fn = new Function(
    ...Object.keys(bindings),
    DEPLOY_SOURCE.slice(DEPLOY_SOURCE.indexOf('async function deployCaptured('), DEPLOY_SOURCE.indexOf('/** An explicitly supplied')) + ';return deployCaptured;',
  )(...Object.values(bindings));
  const capsule = (release) => ({
    version: 1, run: resolve(root, 'run'), sourceRoot, exactRoot, release, app: deployApp,
    snapshot: { id: 'snapshot', sources: [{ repo: resolve(root, 'live'), roles: ['exact'], commit: '0'.repeat(40) }] }, receipts: [],
  });
  return { deployCaptured: fn, capsule };
}

function makePusher({ getApp, origin, getBuilds, getBundle, keysDir, bakeTool, env = {}, nextRelease = () => 'r-push' }) {
  const logs = [];
  const bindings = {
    spawnSync: () => ({ status: 0, stdout: '0'.repeat(40) }),
    ROOT, existsSync, realpathSync, watch() {}, homedir, resolve, relative,
    Refusal, refuse: (m) => { throw new Refusal(m); },
    originFloor, needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable,
    loadSigner, binaryCommand, defaultRelease: nextRelease,
    headChanges, publishStream, streamHeadValidator, validateCohort, publishTools: () => ({ graph: bakeTool }),
    streamCandidates: async (_app, _origin, found) => found.map((entry) => {
      const targetKeys = getApp().manifest.deploy?.signing?.keys ?? {};
      const superseded = canonicalJson(entry.cohort.compat.inputs.keys) !== canonicalJson(targetKeys) ? ['keys'] : [];
      const currentBundle = getBundle();
      const currentBuilds = getBuilds();
      const matched = currentBuilds.find((b) => b.compat.id === entry.cohort.compat.id) ?? currentBuilds[0];
      return {
        row: { kind: 'stream', platform: entry.platform, ...entry.stream, action: 'bundle', receipt: entry.cohort },
        bundle: currentBundle, compat: entry.cohort.compat,
        build: {
          version: 1, trust: 'production', compat: entry.cohort.compat, binary: { sha256: entry.cohort.binary },
          graph: matched?.graph ?? { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: currentBundle.plan.sha256, bytes: currentBundle.plan.bytes.length }] },
        },
        superseded, nativeData: [],
      };
    }),
    streams, sunsetFor, classifyArtifacts,
    readBuilds: getBuilds, resolveApp: getApp, requireReleasePins() {},
    RustBaker: class { close() {} },
    appdropOrigin, channelOf, channelOrigin: () => 'memory://origin', checkAppdropSigning, openOrigin: () => origin, validateChannel,
    process: { env: { EXACT_SIGNING_KEY_DIR: keysDir, ...env } },
    console: { log: (...args) => logs.push(args.join(' ')), error() {} },
  };
  const fn = new Function(
    ...Object.keys(bindings),
    PUSH_SOURCE.slice(PUSH_SOURCE.indexOf('const USAGE ='), PUSH_SOURCE.indexOf('\nif (process.argv[1]'))
      .replace('export async function pusher', 'async function pusher') + '\nreturn pusher;',
  )(...Object.values(bindings));
  return { pusher: fn, logs };
}

function ensureBakeBinary() {
  const target = resolve(ROOT, process.env.CARGO_TARGET_DIR ?? 'target');
  const built = spawnSync('cargo', ['build', '--quiet', '--locked', '--offline', '-p', 'exact-bake', '--bin', 'exact-bake',
    '--target-dir', target, '--target', 'host-tuple', '--message-format=json-render-diagnostics'], {
    cwd: ROOT, encoding: 'utf8', maxBuffer: 64 << 20, timeout: 600_000,
  });
  expect(built.status, built.stderr).toBe(0);
  const bin = built.stdout.split('\n').filter(Boolean).map(l => JSON.parse(l))
    .find(m => m.reason === 'compiler-artifact' && m.target.name === 'exact-bake' && m.target.kind.includes('bin'))?.executable;
  expect(bin).toBeTruthy();
  return bin;
}

test('push preflights cohort digest before publishing stream 1, preserves float 1.0 in compat.inputs, and admits literal RawValue key ids', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r6-reg-'));
  try {
    const bakeTool = ensureBakeBinary();
    const compiler = contractCompiler(ROOT);
    const kgPq = runKeygen(['pq-r6', '--keys', root, '--json']);
    const kgEd = runKeygen(['release', '--algorithm', 'ed25519', '--keys', root, '--json']);
    expect(kgPq.status, kgPq.stderr).toBe(0);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    const { publicKey: pqPub } = JSON.parse(kgPq.stdout);
    const { publicKey: edPub } = JSON.parse(kgEd.stdout);

    // 1. Two selected streams where stream 2 carries a mismatched compatibility ID:
    // push refuses in preflight BEFORE publishing stream 1, leaving zero writes and zero marks.
    const appId = 'com.exact.r6';
    const bundle = bundleOf('r6 plan');
    const pqApp = { id: appId, displayName: 'R6', dir: root, manifest: { deploy: { signing: { key: 'pq-r6', keys: { 'pq-r6': pqPub } } } } };
    const good1 = makeBuild(appId, 'pq-r6', pqPub, bundle, 'ios');
    const good2 = makeBuild(appId, 'pq-r6', pqPub, bundle, 'linux');
    const bad2 = { ...good2, compat: { ...good2.compat, id: 'b'.repeat(32) } };
    const origin1 = memoryOrigin();
    const { pusher } = makePusher({
      getApp: () => pqApp, origin: origin1, getBuilds: () => [good1, bad2],
      getBundle: () => bundle, keysDir: root, bakeTool, nextRelease: () => 'r6-preflight',
    });
    await expectRefusalAsync(pusher({ _: ['r6'], origin: 'memory://origin' }), /compat\.inputs hashes to/);
    expect(origin1.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
    expect(readMark(root, pqApp, { channel: 'prod', compatibilityId: good1.compat.id })).toBeNull();
    expect(readMark(root, pqApp, { channel: 'prod', compatibilityId: bad2.compat.id })).toBeNull();

    // 2. Real Ed25519 production bake with shortcuts[0].android.rank written as 1.0:
    // readBake, initial publishStream, and follow-up publishStream reading the stored cohort
    // receipt blob back all preserve 1.0 and pass exact-bake verify-head.
    const appDir = join(root, 'rank-app'), outDir = join(root, 'out'), bakeOut = join(root, 'bake');
    mkdirSync(appDir, { recursive: true });
    mkdirSync(outDir, { recursive: true });
    const appJson = `{
      "name": "Rank App",
      "app": { "id": "com.exact.rank10", "name": "Rank App" },
      "host": { "linux": {} },
      "rust": false,
      "shortcuts": [{ "name": "Open", "url": "/open", "android": { "rank": 1.0 } }],
      "deploy": {
        "store": { "linux": "A" },
        "channels": { "prod": "https://updates.example.invalid" },
        "signing": { "key": "release", "keys": { "release": ${JSON.stringify(edPub)} } }
      }
    }\n`;
    writeFileSync(join(appDir, 'app.json'), appJson);
    writeFileSync(join(appDir, 'app.contract'), 'component App\n  state url = "/"\n  action go(u)\n    url = u\n  view\n    box navigationKey="root" navigate=go\n      text "hi"\n');
    const compiled = spawnSync(compiler, ['build', join(appDir, 'app.contract'), '-o', join(outDir, 'app.plan')], { cwd: ROOT, encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    const env = { ...process.env, OUT_DIR: outDir, EXACT_BAKE_OUTPUT: bakeOut, EXACT_UPDATE_TRUST: 'production', EXACT_UPDATE_GENESIS: '1' };
    delete env.EXACT_UPDATE_RECEIPT;
    delete env.EXACT_BAKE_ANALYSIS;
    const baked = spawnSync(bakeTool, ['compat', appDir, '--platform', 'linux', '--target', 'x86_64-unknown-linux-gnu', '--json'], { cwd: ROOT, encoding: 'utf8', env });
    expect(baked.status, baked.stderr).toBe(0);
    const rankApp = { id: 'com.exact.rank10', name: 'rank10', displayName: 'Rank App', dir: appDir, manifest: JSON.parse(appJson) };
    const compat = readBake(rankApp, 'linux', 'x86_64-unknown-linux-gnu', bakeOut);
    const planBytes = readFileSync(join(bakeOut, 'linux-x86_64-unknown-linux-gnu.plan'));
    const graph = JSON.parse(readFileSync(join(bakeOut, 'linux-x86_64-unknown-linux-gnu.artifacts.json'), 'utf8'));
    const rankBuild = { version: 1, trust: 'production', compat, graph, binary: { sha256: '0'.repeat(64) } };
    const rankBundle = { plan: { bytes: planBytes, sha256: sha256(planBytes), formatVersion: compat.inputs.formatVersion, kernelSchema: compat.inputs.kernelSchema }, assets: [] };
    const rankStream = { channel: 'prod', compatibilityId: compat.id };
    const rankSigner = loadSigner(rankApp, root);
    const origin2 = memoryOrigin();
    const pub1 = await publishStream({
      origin: origin2, row: { kind: 'stream', platform: 'linux', ...rankStream, action: 'bundle', changes: [] },
      bundle: rankBundle, compat, app: rankApp, signer: rankSigner, release: 'r-rank-1',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: rankBuild,
    });
    expect(pub1).toMatchObject({ action: 'published', seq: 1 });
    const head1 = await origin2.head(rankStream);
    const storedCohort = await origin2.get(blobPath(head1.json.cohortReceipt.sha256));
    expect(storedCohort.toString('utf8')).toContain('"rank":1.0');
    const pub2 = await publishStream({
      origin: origin2, row: { kind: 'stream', platform: 'linux', ...rankStream, action: 'bundle', changes: [] },
      bundle: { ...rankBundle, plan: { ...rankBundle.plan, bytes: Buffer.from('v2'), sha256: sha256(Buffer.from('v2')) } },
      compat, app: rankApp, signer: rankSigner, release: 'r-rank-2',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {},
      build: { ...rankBuild, graph: { ...graph, artifacts: [{ name: 'app.plan', requires: {}, sha256: sha256(Buffer.from('v2')), bytes: 2 }] } },
    });
    expect(pub2).toMatchObject({ action: 'published', seq: 2 });

    // 3. Valid key table carrying a secondary key named "$serde_json::private::RawValue" publishes cleanly.
    const rawKeys = { '$serde_json::private::RawValue': edPub, release: edPub };
    const rawApp = { id: 'com.exact.rawkey', displayName: 'RawKey', dir: root, manifest: { deploy: { signing: { key: 'release', keys: rawKeys } } } };
    const rawInputs = { app: rawApp.id, platform: 'linux', store: { L: 'A' }, executors: [], trust: 'production', keys: rawKeys };
    const rawCompat = { id: compatibilityId(rawInputs), target: 'x86_64-unknown-linux-gnu', inputs: rawInputs };
    const rawBuild = { version: 1, trust: 'production', compat: rawCompat, graph: good1.graph, binary: { sha256: '0'.repeat(64) } };
    const rawPub = await publishStream({
      origin: memoryOrigin(), row: { kind: 'stream', platform: 'linux', channel: 'prod', compatibilityId: rawCompat.id, action: 'bundle', changes: [] },
      bundle, compat: rawCompat, app: rawApp, signer: loadSigner(rawApp, root), release: 'r-rawkey-1',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: rawBuild,
    });
    expect(rawPub).toMatchObject({ action: 'published', seq: 1 });
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('push validates selected receipts before classifying or --check, classify/deploy refuse mismatched new cohorts before writing, and 420-key compat avoids ENOBUFS', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r7-reg-'));
  try {
    const bakeTool = ensureBakeBinary();
    const compiler = contractCompiler(ROOT);
    const kg1 = runKeygen(['pq1', '--keys', root, '--json']);
    const kg2 = runKeygen(['pq2', '--keys', root, '--json']);
    expect(kg1.status, kg1.stderr).toBe(0);
    expect(kg2.status, kg2.stderr).toBe(0);
    const { publicKey: pq1 } = JSON.parse(kg1.stdout);
    const { publicKey: pq2 } = JSON.parse(kg2.stdout);
    const appId = 'com.exact.r7';
    const app = { id: appId, name: 'r7', displayName: 'R7', dir: root, manifest: { host: { ios: {}, linux: {} }, deploy: { signing: { key: 'pq1', keys: { pq1 } } } } };
    const bundle = bundleOf('r7 plan');
    const goodIos = makeBuild(appId, 'pq1', pq1, bundle, 'ios');
    const goodLinux = makeBuild(appId, 'pq1', pq1, bundle, 'linux');

    // 1a. Tampering stream 2's inputs.keys while retaining its compatibilityId must refuse push
    // before classifying stream 2 as frozen or advancing stream 1.
    const badKeysLinux = { ...goodLinux, compat: { ...goodLinux.compat, inputs: { ...goodLinux.compat.inputs, keys: { pq2 } } } };
    const origin1 = memoryOrigin();
    const p1 = makePusher({ getApp: () => app, origin: origin1, getBuilds: () => [goodIos, badKeysLinux], getBundle: () => bundle, keysDir: root, bakeTool, nextRelease: () => 'r7-1' });
    await expectRefusalAsync(p1.pusher({ _: ['r7'], origin: 'memory://origin' }), /compat\.inputs hashes to/);
    expect(origin1.writes.total).toBe(0);
    expect(readMark(root, app, { channel: 'prod', compatibilityId: goodIos.compat.id })).toBeNull();

    // 1b. push --check refuses a receipt with a mismatched compatibility ID instead of returning 0.
    const badIdLinux = { ...goodLinux, compat: { ...goodLinux.compat, id: 'b'.repeat(32) } };
    const pCheck = makePusher({ getApp: () => app, origin: memoryOrigin(), getBuilds: () => [badIdLinux], getBundle: () => bundle, keysDir: root, bakeTool });
    await expectRefusalAsync(pCheck.pusher({ _: ['r7'], origin: 'memory://origin', check: true }), /compat\.inputs hashes to/);

    // 1c. A genuine old-key receipt (whose inputs hash to its own id) still freezes cleanly while goodIos publishes.
    const genuineOldLinux = makeBuild(appId, 'pq2', pq2, bundle, 'linux');
    const originGenuine = memoryOrigin();
    const pGenuine = makePusher({ getApp: () => app, origin: originGenuine, getBuilds: () => [goodIos, genuineOldLinux], getBundle: () => bundle, keysDir: root, bakeTool, nextRelease: () => 'r7-genuine' });
    expect(await pGenuine.pusher({ _: ['r7'], origin: 'memory://origin' })).toBe(0);
    expect(await originGenuine.head({ channel: 'prod', compatibilityId: goodIos.compat.id })).not.toBeNull();
    expect(await originGenuine.head({ channel: 'prod', compatibilityId: genuineOldLinux.compat.id })).toBeNull();

    // 1d. Signer membership is refused by validateCohort and push --check when a signer's key is not carried by the cohort.
    const appPq2 = { ...app, manifest: { ...app.manifest, deploy: { signing: { key: 'pq2', keys: { pq2 } } } } };
    const signer2 = loadSigner(appPq2, root);
    expectRefusal(() => validateCohort(app, { channel: 'prod', compatibilityId: goodLinux.compat.id }, goodLinux.compat.inputs, signer2), /not carried by this cohort/);
    const pNonMember = makePusher({ getApp: () => appPq2, origin: memoryOrigin(), getBuilds: () => [goodLinux], getBundle: () => bundle, keysDir: root, bakeTool });
    expect(await pNonMember.pusher({ _: ['r7'], origin: 'memory://origin', check: true })).toBe(1);
    expect(classifyArtifacts(goodLinux, cohortReceipt(goodLinux), { id: 'pq2', public: undefined }).bundle).toBe(false);

    // 2. Dry-run classify and deploy --yes refuse a new composite stream whose receipt ID disagrees with its inputs
    // before returning a bundle row or publishing the web root / earlier stream.
    await expectRefusalAsync(classify({
      app, opts: { platform: ['linux'], keys: root }, origin: memoryOrigin(), channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r7-dry',
      bundle, compat: { linux: badIdLinux.compat }, builds: { linux: badIdLinux }, platforms: ['linux'], wantOrigin: false,
    }), /compat\.inputs hashes to/);
    const originDeploy = memoryOrigin();
    let publishedWeb = 0;
    const webDir = join(root, 'web');
    mkdirSync(webDir, { recursive: true });
    writeFileSync(join(webDir, 'index.html'), '<!doctype html><title>R7</title>\n');
    const { deployCaptured, capsule } = makeDeployCaptured(root, app, originDeploy, {
      nativePlatforms: () => ['ios', 'linux'], namesNative: () => true,
      bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundle,
      readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
      buildFor: (_a, platform) => (platform === 'ios' ? goodIos : badIdLinux),
      publishRoot: async () => { publishedWeb++; return { kind: 'origin', action: 'published' }; },
    });
    await expectRefusalAsync(deployCaptured({ _: ['r7'], platform: [], keys: root, yes: true }, capsule('r7-deploy')), /compat\.inputs hashes to/);
    expect(publishedWeb).toBe(0);
    expect(originDeploy.writes.total).toBe(0);

    // 3. A valid 420-entry composite key table (> 1 MiB from `exact-bake compat --json`) succeeds in streamCandidates,
    // and snapshotCompat reports `r.error` (e.g. ENOBUFS with status 0) before parsing truncated stdout.
    const bigDir = join(root, 'big-420'), bigOut = join(root, 'big-out');
    mkdirSync(bigDir, { recursive: true });
    mkdirSync(bigOut, { recursive: true });
    const bigKeys = Object.fromEntries(Array.from({ length: 420 }, (_, i) => [`k${i}`, pq1]));
    const bigManifest = {
      name: 'Big420', app: { id: 'com.exact.big420', name: 'Big420' }, host: { linux: {} }, rust: false,
      deploy: { store: { linux: 'A' }, channels: { prod: 'https://updates.example.invalid' }, signing: { key: 'k0', keys: bigKeys } },
    };
    writeFileSync(join(bigDir, 'app.json'), JSON.stringify(bigManifest));
    writeFileSync(join(bigDir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
    const compiled = spawnSync(compiler, ['build', join(bigDir, 'app.contract'), '-o', join(bigOut, 'app.plan')], { cwd: ROOT, encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    const bigPlan = readFileSync(join(bigOut, 'app.plan'));
    const env = { ...process.env, EXACT_UPDATE_TRUST: 'production', EXACT_UPDATE_GENESIS: '1' };
    const compatOut = spawnSync(bakeTool, ['compat', bigDir, '--platform', 'linux', '--target', 'x86_64-unknown-linux-gnu', '--json'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, env });
    expect(compatOut.status, compatOut.stderr).toBe(0);
    expect(Buffer.byteLength(compatOut.stdout, 'utf8')).toBeGreaterThan(1024 * 1024);
    const bigCompat = JSON.parse(compatOut.stdout);
    const bigApp = { id: 'com.exact.big420', name: 'big420', displayName: 'Big420', dir: bigDir, target: join(root, 'big-target'), manifest: bigManifest };
    mkdirSync(bigApp.target, { recursive: true });
    const bigCohort = { version: 1, compat: bigCompat, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) };
    const [cand] = await streamCandidates(bigApp, memoryOrigin(), [{ stream: { channel: 'prod', compatibilityId: bigCompat.id }, head: { assets: [] }, cohort: bigCohort, platform: 'linux' }], env, {
      tools: { graph: bakeTool }, snapshot: { bundle: { plan: { bytes: bigPlan }, assets: [] } },
    });
    expect(cand.reason).toBeUndefined();
    expect(cand.superseded).toEqual([]);
    expect(cand.compat.id).toBe(bigCompat.id);

    const pubUrl = pathToFileURL(resolve(ROOT, 'scripts/publisher.mjs')).href;
    const errProbe = spawnSync(process.execPath, ['--eval', `
      import { mock } from 'bun:test';
      import * as cp from 'node:child_process';
      mock.module('node:child_process', () => ({
        ...cp,
        spawnSync: () => ({ status: 0, error: Object.assign(new Error('spawnSync exact-bake ENOBUFS'), { code: 'ENOBUFS' }), stdout: '{', stderr: '' }),
      }));
      const { streamCandidates } = await import(${JSON.stringify(pubUrl)});
      const [u] = await streamCandidates(
        { id: 'com.exact.e', dir: ${JSON.stringify(bigDir)}, target: ${JSON.stringify(bigApp.target)}, manifest: { rust: false } },
        null,
        [{ stream: { channel: 'prod', compatibilityId: 'a'.repeat(32) }, head: { assets: [] }, cohort: { version: 1, compat: { id: 'a'.repeat(32), target: 'x86_64-unknown-linux-gnu', inputs: { platform: 'linux' } }, sources: {}, binary: '0'.repeat(64) }, platform: 'linux' }],
        { EXACT_UPDATE_TRUST: 'production' },
        { tools: { graph: 'fake-bake' }, snapshot: { bundle: { plan: { bytes: Buffer.from('p') }, assets: [] } } },
      );
      console.log(JSON.stringify(u.reason));
    `], { cwd: ROOT, encoding: 'utf8' });
    expect(errProbe.status, errProbe.stderr).toBe(0);
    expect(JSON.parse(errProbe.stdout)).toContain('ENOBUFS');
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('Android .build.json preserves float 1.0 for first push, and existing normalized Ed25519 streams recover exact inputs from matching production bakes', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r8-rank-'));
  try {
    const bakeTool = ensureBakeBinary();
    const kgPq = runKeygen(['pq-apk', '--keys', root, '--json']);
    const kgEd = runKeygen(['ed-apk', '--algorithm', 'ed25519', '--keys', root, '--json']);
    expect(kgPq.status, kgPq.stderr).toBe(0);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    const { publicKey: pqPub } = JSON.parse(kgPq.stdout);
    const { publicKey: edPub } = JSON.parse(kgEd.stdout);

    // 1. Android `.build.json` writer preserves `shortcuts[0].android.rank = 1.0` so first push succeeds on composite and Ed25519 APKs.
    const bundle1 = bundleOf('apk plan v1');
    for (const [label, keyId, pub] of [['composite', 'pq-apk', pqPub], ['ed25519', 'ed-apk', edPub]]) {
      const appId = `com.exact.apk.${label}`;
      const bakeOut = join(root, `bake-${label}`);
      const app = { id: appId, name: label, displayName: `APK ${label}`, dir: root, target: join(root, `target-${label}`), manifest: { host: { android: {} }, deploy: { signing: { key: keyId, keys: { [keyId]: pub } } } } };
      const exactInputs = parseJson(JSON.stringify({ app: appId, platform: 'android', store: { L: 'A' }, executors: [], trust: 'production', keys: { [keyId]: pub }, shortcuts: [{ name: 'Open', url: '/open', android: { rank: 1 } }] }).replace('"rank":1', '"rank":1.0'));
      const receipt = {
        version: 1, trust: 'production',
        compat: { id: compatibilityId(exactInputs), target: 'aarch64-linux-android', inputs: exactInputs },
        graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle1.plan.sha256, bytes: bundle1.plan.bytes.length }] },
        binary: { sha256: '0'.repeat(64) },
      };
      const env = { EXACT_UPDATE_TRUST: 'production', EXACT_BAKE_OUTPUT: bakeOut };
      writeAndroidBuildReceipts(app, env, [receipt]);
      const writtenText = readFileSync(join(bakeOut, 'android-aarch64-linux-android.build.json'), 'utf8');
      expect(writtenText).toContain('"rank":1.0');
      const loadedBuilds = readBuilds(app, env);
      expect(loadedBuilds).toHaveLength(1);
      const origin = memoryOrigin();
      const { pusher } = makePusher({ getApp: () => app, origin, getBuilds: () => loadedBuilds, getBundle: () => bundle1, keysDir: root, bakeTool, env, nextRelease: () => `r-apk-${label}` });
      expect(await pusher({ _: [label], origin: 'memory://origin' })).toBe(0);
      const head = await origin.head({ channel: 'prod', compatibilityId: receipt.compat.id });
      expect(head.json.stream.seq).toBe(1);
      const storedCohort = await origin.get(blobPath(head.json.cohortReceipt.sha256));
      expect(storedCohort.toString('utf8')).toContain('"rank":1.0');
      expect(verifyHeads([head.bytes], app, { channel: 'prod', compatibilityId: receipt.compat.id }, 'production', { inputs: exactInputs })[0]).toMatchObject({ authenticated: true });
    }

    // 2. Existing Ed25519 stream whose earlier signed receipt normalized `rank: 1.0` -> `1`:
    // recovers exact inputs from a matching production bake in preflight and locked publication,
    // while refusing when no matching production bake exists or the receipt is tampered.
    const appId = 'com.exact.legacy.ed';
    const edApp = { id: appId, name: 'legacy', displayName: 'Legacy', dir: root, target: join(root, 'target-legacy'), manifest: { host: { android: {} }, deploy: { signing: { key: 'ed-apk', keys: { 'ed-apk': edPub } } } } };
    const exactInputs = parseJson(JSON.stringify({ app: appId, platform: 'android', store: { L: 'A' }, executors: [], trust: 'production', keys: { 'ed-apk': edPub }, shortcuts: [{ name: 'Open', url: '/open', android: { rank: 1 } }] }).replace('"rank":1', '"rank":1.0'));
    const normalizedInputs = JSON.parse(JSON.stringify(exactInputs));
    const streamId = compatibilityId(exactInputs);
    const stream = { channel: 'prod', compatibilityId: streamId };
    const signer = loadSigner(edApp, root);

    const seedLegacyOrigin = async (storedInputs = normalizedInputs) => {
      const origin = memoryOrigin();
      const normalizedCohort = { version: 1, compat: { id: streamId, target: 'aarch64-linux-android', inputs: storedInputs }, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) };
      const [blob] = cohortFiles(normalizedCohort);
      if (storedInputs === normalizedInputs) expect(blob.bytes.toString('utf8')).toContain('"rank":1}');
      await origin.put(blobPath(blob.sha256), blob.bytes, { immutable: true });
      await origin.put(blobPath(bundle1.plan.sha256), bundle1.plan.bytes, { immutable: true });
      const head = { ...streamHead({ app: edApp, bundle: bundle1, stream, seq: 1, release: 'r-old' }), cohortReceipt: blob.card };
      head.signature = await signer.sign(head);
      await origin.putHead(stream, Buffer.from(`${JSON.stringify(head)}\n`));
      origin.writes.blobs = origin.writes.records = origin.writes.heads = origin.writes.total = 0;
      return { origin, blob };
    };

    const prodBuild = {
      version: 1, trust: 'production',
      compat: { id: streamId, target: 'aarch64-linux-android', inputs: exactInputs },
      graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle1.plan.sha256, bytes: bundle1.plan.bytes.length }] },
      binary: { sha256: '0'.repeat(64) },
    };
    const bundle2 = bundleOf('apk plan v2');
    const emptyBakeOut = join(root, 'empty-bake');
    mkdirSync(emptyBakeOut, { recursive: true });

    // 2a. Without a matching production bake -> refuse push and push --check.
    {
      const { origin } = await seedLegacyOrigin();
      const { pusher } = makePusher({ getApp: () => edApp, origin, getBuilds: () => [], getBundle: () => bundle2, keysDir: root, bakeTool, env: { EXACT_BAKE_OUTPUT: emptyBakeOut } });
      await expectRefusalAsync(pusher({ _: ['legacy'], origin: 'memory://origin', check: true }), /compat\.inputs hashes to/);
      await expectRefusalAsync(pusher({ _: ['legacy'], origin: 'memory://origin' }), /compat\.inputs hashes to/);
      expect(origin.writes.total).toBe(0);
    }

    // 2b. Development bake only -> still refuses.
    {
      const { origin } = await seedLegacyOrigin();
      const devBuild = { ...prodBuild, trust: 'development' };
      const { pusher } = makePusher({ getApp: () => edApp, origin, getBuilds: () => [devBuild], getBundle: () => bundle2, keysDir: root, bakeTool, env: { EXACT_BAKE_OUTPUT: emptyBakeOut } });
      await expectRefusalAsync(pusher({ _: ['legacy'], origin: 'memory://origin' }), /compat\.inputs hashes to/);
      expect(origin.writes.total).toBe(0);
    }

    // 2c. Matching production bake present -> push --check exits 0, push publishes seq 2 (preflight + locked publishStream),
    // and a follow-up unchanged push reports already current.
    {
      const { origin, blob } = await seedLegacyOrigin();
      let currentBundle = bundle2, relSeq = 2;
      const { pusher, logs } = makePusher({ getApp: () => edApp, origin, getBuilds: () => [prodBuild], getBundle: () => currentBundle, keysDir: root, bakeTool, env: { EXACT_BAKE_OUTPUT: emptyBakeOut }, nextRelease: () => `r-legacy-${relSeq++}` });
      expect(await pusher({ _: ['legacy'], origin: 'memory://origin', check: true })).toBe(0);
      expect(origin.writes.total).toBe(0);
      expect(await pusher({ _: ['legacy'], origin: 'memory://origin' })).toBe(0);
      const head2 = await origin.head(stream);
      expect(head2.json.stream.seq).toBe(2);
      expect(head2.json.cohortReceipt).toEqual(blob.card);
      expect(verifyHeads([head2.bytes], edApp, stream, 'production', { inputs: exactInputs })[0]).toMatchObject({ authenticated: true });
      const rec = origin.files.get(`${streamPath(stream)}/releases/p-legacy-3.json`) ?? [...origin.files.entries()].find(([k]) => k.includes('/releases/'))?.[1];
      expect(rec.toString('utf8')).toContain('"rank": 1.0');
      const writesBeforeCurrent = origin.writes.total;
      expect(await pusher({ _: ['legacy'], origin: 'memory://origin' })).toBe(0);
      expect(origin.writes.total).toBe(writesBeforeCurrent);
      expect(logs.some((line) => line.includes('already current'))).toBe(true);
    }

    // 2d. Raw Rust `<platform>-<target>.json` compat receipt in EXACT_BAKE_OUTPUT recovers exact inputs even without `.build.json`.
    {
      const { origin } = await seedLegacyOrigin();
      const compatBakeOut = join(root, 'compat-only-bake');
      mkdirSync(compatBakeOut, { recursive: true });
      const rawCompatText = JSON.stringify({ id: streamId, target: 'aarch64-linux-android', inputs: normalizedInputs, embedded: { trust: 'production' } }).replace('"rank":1', '"rank":1.0');
      writeFileSync(join(compatBakeOut, 'android-aarch64-linux-android.json'), `${rawCompatText}\n`);
      const { pusher } = makePusher({ getApp: () => edApp, origin, getBuilds: () => [], getBundle: () => bundle2, keysDir: root, bakeTool, env: { EXACT_BAKE_OUTPUT: compatBakeOut }, nextRelease: () => 'r-legacy-compat' });
      expect(await pusher({ _: ['legacy'], origin: 'memory://origin' })).toBe(0);
      // Durable mark from subcase 2c is at 2, so the fresh origin advances to 3.
      expect((await origin.head(stream)).json.stream.seq).toBe(3);
    }

    // 2e. Tampered origin receipt (`rank: 2`) still refuses EVEN WHEN a matching production bake is present.
    {
      const tamperedInputs = { ...normalizedInputs, shortcuts: [{ name: 'Open', url: '/open', android: { rank: 2 } }] };
      const { origin } = await seedLegacyOrigin(tamperedInputs);
      const { pusher } = makePusher({ getApp: () => edApp, origin, getBuilds: () => [prodBuild], getBundle: () => bundle2, keysDir: root, bakeTool, env: { EXACT_BAKE_OUTPUT: emptyBakeOut } });
      await expectRefusalAsync(pusher({ _: ['legacy'], origin: 'memory://origin' }), /compat\.inputs hashes to/);
      expect(origin.writes.total).toBe(0);
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('deploy classify, deploy --yes, and push --check run read-only head-size preflight and validate every receipt digest before binary classification', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r8-preflight-'));
  try {
    const bakeTool = ensureBakeBinary();
    const kg1 = runKeygen(['pq1', '--keys', root, '--json']);
    const kg2 = runKeygen(['pq2', '--keys', root, '--json']);
    expect(kg1.status, kg1.stderr).toBe(0);
    expect(kg2.status, kg2.stderr).toBe(0);
    const { publicKey: pq1 } = JSON.parse(kg1.stdout);
    const { publicKey: pq2 } = JSON.parse(kg2.stdout);
    const appId = 'com.exact.r8.pre';
    const bundle = bundleOf('r8 plan');
    const goodIos = makeBuild(appId, 'pq1', pq1, bundle, 'ios');
    const goodLinux = makeBuild(appId, 'pq1', pq1, bundle, 'linux');

    // 1. Finding #4: 62,000-byte sunset on stream 2 of 2 composite streams (~65.6 KiB head > 64 KiB):
    // dry-run classify, deployCaptured --yes, and push --check all refuse read-only before reporting success or writing any row/mark.
    const sunsetApp = {
      id: appId, name: 'r8', displayName: 'R8', dir: root,
      manifest: {
        host: { ios: {}, linux: {} },
        deploy: { signing: { key: 'pq1', keys: { pq1 } }, sunset: { [goodLinux.compat.id]: { message: 's'.repeat(62_000) } } },
      },
    };
    await expectRefusalAsync(classify({
      app: sunsetApp, opts: { platform: ['ios', 'linux'], keys: root }, origin: memoryOrigin(), channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r8-sunset-dry',
      bundle, compat: { ios: goodIos.compat, linux: goodLinux.compat }, builds: { ios: goodIos, linux: goodLinux },
      platforms: ['ios', 'linux'], wantOrigin: false,
    }), /the most is 64\.0 KiB/);

    const originDeploy = memoryOrigin();
    let publishedWeb = 0;
    const webDir = join(root, 'web');
    mkdirSync(webDir, { recursive: true });
    writeFileSync(join(webDir, 'index.html'), '<!doctype html><title>R8</title>\n');
    const { deployCaptured, capsule } = makeDeployCaptured(root, sunsetApp, originDeploy, {
      nativePlatforms: () => ['ios', 'linux'], namesNative: () => true,
      bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundle,
      readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
      buildFor: (_a, platform) => (platform === 'ios' ? goodIos : goodLinux),
      publishRoot: async () => { publishedWeb++; return { kind: 'origin', action: 'published' }; },
    });
    await expectRefusalAsync(deployCaptured({ _: ['r8'], platform: [], keys: root, yes: true }, capsule('r8-sunset-yes')), /the most is 64\.0 KiB/);
    expect(publishedWeb).toBe(0);
    expect(originDeploy.writes.total).toBe(0);
    expect(readMark(root, sunsetApp, { channel: 'prod', compatibilityId: goodIos.compat.id })).toBeNull();
    expect(readMark(root, sunsetApp, { channel: 'prod', compatibilityId: goodLinux.compat.id })).toBeNull();

    const originCheck = memoryOrigin();
    const pCheck = makePusher({ getApp: () => sunsetApp, origin: originCheck, getBuilds: () => [goodIos, goodLinux], getBundle: () => bundle, keysDir: root, bakeTool, nextRelease: () => 'r8-check' });
    await expectRefusalAsync(pCheck.pusher({ _: ['r8'], origin: 'memory://origin', check: true }), /the most is 64\.0 KiB/);
    expect(pCheck.logs.some((line) => line.includes('can take this update'))).toBe(false);
    expect(originCheck.writes.total).toBe(0);
    expect(existsSync(join(root, 'floors'))).toBe(false);

    // 2. Finding #5: corrupt stream 2 receipt changing inputs.keys key ID while retaining compatibilityId:
    // dry-run classify and deploy --yes refuse before returning binary for stream 2 or publishing web root / stream 1.
    const app = { id: appId, name: 'r8', displayName: 'R8', dir: root, manifest: { host: { ios: {}, linux: {} }, deploy: { signing: { key: 'pq1', keys: { pq1 } } } } };
    const corruptLinux = { ...goodLinux, compat: { ...goodLinux.compat, inputs: { ...goodLinux.compat.inputs, keys: { pq2 } } } };
    await expectRefusalAsync(classify({
      app, opts: { platform: ['ios', 'linux'], keys: root }, origin: memoryOrigin(), channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r8-corrupt-dry',
      bundle, compat: { ios: goodIos.compat, linux: corruptLinux.compat }, builds: { ios: goodIos, linux: corruptLinux },
      platforms: ['ios', 'linux'], wantOrigin: false,
    }), /compat\.inputs hashes to/);

    const originCorrupt = memoryOrigin();
    publishedWeb = 0;
    const dCorrupt = makeDeployCaptured(root, app, originCorrupt, {
      nativePlatforms: () => ['ios', 'linux'], namesNative: () => true,
      bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundle,
      readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
      buildFor: (_a, platform) => (platform === 'ios' ? goodIos : corruptLinux),
      publishRoot: async () => { publishedWeb++; return { kind: 'origin', action: 'published' }; },
    });
    await expectRefusalAsync(dCorrupt.deployCaptured({ _: ['r8'], platform: [], keys: root, yes: true }, dCorrupt.capsule('r8-corrupt-yes')), /compat\.inputs hashes to/);
    expect(publishedWeb).toBe(0);
    expect(originCorrupt.writes.total).toBe(0);

    // Contrast: a genuine old-key stream 2 (whose compatibilityId hashes `{ pq2 }`) still classifies as binary while stream 1 is bundle.
    const genuineOldLinux = makeBuild(appId, 'pq2', pq2, bundle, 'linux');
    const mixedTable = await classify({
      app, opts: { platform: ['ios', 'linux'], keys: root }, origin: memoryOrigin(), channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r8-genuine-old',
      bundle, compat: { ios: goodIos.compat, linux: genuineOldLinux.compat }, builds: { ios: goodIos, linux: genuineOldLinux },
      platforms: ['ios', 'linux'], wantOrigin: false,
    });
    expect(mixedTable.rows.find((r) => r.kind === 'stream' && r.platform === 'ios')?.action).toBe('bundle');
    expect(mixedTable.rows.find((r) => r.kind === 'stream' && r.platform === 'linux')?.action).toBe('binary');
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('streamCandidates preserves verified exact inputs, startingCohort writes exact cohort blobs, deploy recovers raw Android/native compat receipts, and packagers serialize BigInt receipts', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r9-reg-'));
  try {
    const bakeTool = ensureBakeBinary();
    const compiler = contractCompiler(ROOT);
    const kgEd = runKeygen(['ed-r9', '--algorithm', 'ed25519', '--keys', root, '--json']);
    const kgPq = runKeygen(['pq-r9', '--keys', root, '--json']);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    expect(kgPq.status, kgPq.stderr).toBe(0);
    const { publicKey: edPub } = JSON.parse(kgEd.stdout);
    const { publicKey: pqPub } = JSON.parse(kgPq.stdout);

    const appDir = join(root, 'app'), outDir = join(root, 'out'), bakeOut = join(root, 'bake'), emptyBakeOut = join(root, 'empty');
    mkdirSync(appDir, { recursive: true });
    mkdirSync(outDir, { recursive: true });
    mkdirSync(bakeOut, { recursive: true });
    mkdirSync(emptyBakeOut, { recursive: true });
    const appJson = `{
      "name": "R9",
      "app": { "id": "com.exact.r9", "name": "R9" },
      "host": { "linux": {}, "android": {}, "macos": {}, "windows": {} },
      "rust": false,
      "shortcuts": [{ "name": "Open", "url": "/open", "android": { "rank": 1.0 } }],
      "deploy": {
        "store": { "linux": "A", "android": "A" },
        "channels": { "prod": "https://updates.example.invalid" },
        "signing": { "key": "ed-r9", "keys": { "ed-r9": ${JSON.stringify(edPub)} } }
      }
    }\n`;
    writeFileSync(join(appDir, 'app.json'), appJson);
    writeFileSync(join(appDir, 'app.contract'), 'component App\n  state url = "/"\n  action go(u)\n    url = u\n  view\n    box navigationKey="root" navigate=go\n      text "hi"\n');
    const compiled = spawnSync(compiler, ['build', join(appDir, 'app.contract'), '-o', join(outDir, 'app.plan')], { cwd: ROOT, encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    const planBytes = readFileSync(join(outDir, 'app.plan'));
    writeFileSync(join(appDir, 'app-v2.contract'), 'component App\n  state url = "/"\n  action go(u)\n    url = u\n  view\n    box navigationKey="root" navigate=go\n      text "hi v2"\n');
    const compiledV2 = spawnSync(compiler, ['build', join(appDir, 'app-v2.contract'), '-o', join(outDir, 'app-v2.plan')], { cwd: ROOT, encoding: 'utf8' });
    expect(compiledV2.status, compiledV2.stderr).toBe(0);
    const planBytesV2 = readFileSync(join(outDir, 'app-v2.plan'));
    const compatEnv = { ...process.env, EXACT_BAKE_OUTPUT: bakeOut, EXACT_UPDATE_TRUST: 'production', EXACT_UPDATE_GENESIS: '1' };
    delete compatEnv.EXACT_UPDATE_RECEIPT;
    const linuxBaked = spawnSync(bakeTool, ['compat', appDir, '--platform', 'linux', '--target', 'x86_64-unknown-linux-gnu', '--json'], { cwd: ROOT, encoding: 'utf8', env: compatEnv });
    expect(linuxBaked.status, linuxBaked.stderr).toBe(0);
    const androidBaked = spawnSync(bakeTool, ['compat', appDir, '--platform', 'android', '--target', 'aarch64-linux-android', '--json'], { cwd: ROOT, encoding: 'utf8', env: compatEnv });
    expect(androidBaked.status, androidBaked.stderr).toBe(0);
    const macBaked = spawnSync(bakeTool, ['compat', appDir, '--platform', 'macos', '--target', 'aarch64-apple-darwin', '--json'], { cwd: ROOT, encoding: 'utf8', env: compatEnv });
    expect(macBaked.status, macBaked.stderr).toBe(0);

    const exactLinux = parseJson(linuxBaked.stdout);
    const normLinux = JSON.parse(linuxBaked.stdout);
    const exactAndroid = parseJson(androidBaked.stdout);
    const normAndroid = JSON.parse(androidBaked.stdout);
    const app = { id: 'com.exact.r9', name: 'r9', displayName: 'R9', dir: appDir, target: join(root, 'target'), manifest: JSON.parse(appJson) };
    mkdirSync(app.target, { recursive: true });
    const bundle = { plan: { bytes: planBytes, sha256: sha256(planBytes), formatVersion: exactLinux.inputs.formatVersion, kernelSchema: exactLinux.inputs.kernelSchema }, assets: [] };
    const graph = { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] };
    const normLinuxBuild = { version: 1, trust: 'production', compat: normLinux, graph, binary: { sha256: '0'.repeat(64) } };
    const exactLinuxBuild = { version: 1, trust: 'production', compat: exactLinux, graph, binary: { sha256: '0'.repeat(64) } };
    const normAndroidBuild = { version: 1, trust: 'production', compat: normAndroid, graph, binary: { sha256: '0'.repeat(64) } };
    const linuxStream = { channel: 'prod', compatibilityId: exactLinux.id };
    const androidStream = { channel: 'prod', compatibilityId: exactAndroid.id };
    const signer = loadSigner(app, root);

    const withProdEmbedded = (stdout) => stdout.replace(/\}\s*$/, ',"embedded":{"trust":"production"}}\n');
    writeFileSync(join(bakeOut, 'linux-x86_64-unknown-linux-gnu.json'), withProdEmbedded(linuxBaked.stdout));
    writeFileSync(join(bakeOut, 'android-aarch64-linux-android.json'), withProdEmbedded(androidBaked.stdout));
    writeFileSync(join(bakeOut, 'android-aarch64-linux-android.build.json'), `${JSON.stringify(normAndroidBuild)}\n`);

    // 1. Real streamCandidates keeps digest-verified exact inputs even when an older normalized .build.json is present,
    // and recovers exact inputs from recoveryBuilds when the origin cohort itself was normalized.
    const verifiedInputs = validateCohort(app, linuxStream, normLinux.inputs, null, { builds: normLinuxBuild, env: compatEnv });
    expect(canonicalJson(verifiedInputs, false, { preserveNumbers: true })).toContain('"rank":1.0');
    const [candExact] = await streamCandidates(app, null, [{
      stream: linuxStream, head: { assets: [] }, platform: 'linux', build: normLinuxBuild,
      cohort: { version: 1, compat: { ...normLinux, inputs: verifiedInputs }, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) },
    }], compatEnv, { tools: { graph: bakeTool }, snapshot: { bundle } });
    expect(candExact.reason).toBeUndefined();
    expect(candExact.superseded).toEqual([]);
    expect(canonicalJson(candExact.compat.inputs, false, { preserveNumbers: true })).toContain('"rank":1.0');

    const [candRecovered] = await streamCandidates(app, null, [{
      stream: linuxStream, head: { assets: [] }, platform: 'linux', build: null,
      cohort: { version: 1, compat: normLinux, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) },
    }], compatEnv, { tools: { graph: bakeTool }, snapshot: { bundle }, recoveryBuilds: [exactLinuxBuild] });
    expect(candRecovered.reason).toBeUndefined();
    expect(candRecovered.superseded).toEqual([]);
    expect(canonicalJson(candRecovered.compat.inputs, false, { preserveNumbers: true })).toContain('"rank":1.0');

    // 2. publishStream startingCohort recovers exact inputs before writing the new stream's frozen cohortReceipt blob,
    // so a follow-up publish without any local raw compat file succeeds from the origin blob alone.
    const startOrigin = memoryOrigin();
    const started = await publishStream({
      origin: startOrigin, row: { kind: 'stream', platform: 'linux', ...linuxStream, action: 'bundle', changes: [] },
      bundle, compat: normLinux, app, signer, release: 'r9-start-1',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root, env: compatEnv }, log() {}, build: normLinuxBuild,
    });
    expect(started).toMatchObject({ action: 'published', seq: 1 });
    const startedHead = await startOrigin.head(linuxStream);
    const startedBlob = (await startOrigin.get(blobPath(startedHead.json.cohortReceipt.sha256))).toString('utf8');
    expect(startedBlob).toContain('"rank":1.0');
    expect(startedBlob).not.toContain('"rank":1}');
    const bundleV2 = { ...bundle, plan: { ...bundle.plan, bytes: planBytesV2, sha256: sha256(planBytesV2) } };
    const followUp = await publishStream({
      origin: startOrigin, row: { kind: 'stream', platform: 'linux', ...linuxStream, action: 'bundle', changes: [] },
      bundle: bundleV2, compat: exactLinux, app, signer, release: 'r9-start-2',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root, env: { EXACT_BAKE_OUTPUT: emptyBakeOut } }, log() {},
      build: { ...exactLinuxBuild, graph: { ...graph, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundleV2.plan.sha256, bytes: planBytesV2.length }] } },
    });
    expect(followUp).toMatchObject({ action: 'published', seq: 2 });

    // 3. productionBakeReceipts keeps a normalized Android .build.json as written and carries the sibling raw .json's
    // exact inputs beside it, honors EXACT_BAKE_OUTPUT, ignores development-trust raw .json, and deployCaptured recovers
    // both Android (compatReceipts without .build.json) and Linux (freshly baked builds[platform] over stale normalized
    // .build.json) in dry-run and --yes.
    const devBakeOut = join(root, 'dev-bake');
    mkdirSync(devBakeOut, { recursive: true });
    writeFileSync(join(devBakeOut, 'android-aarch64-linux-android.json'), androidBaked.stdout.replace(/\}\s*$/, ',"embedded":{"trust":"development"}}\n'));
    writeFileSync(join(devBakeOut, 'android-aarch64-linux-android.build.json'), `${JSON.stringify(normAndroidBuild)}\n`);
    const fromDev = productionBakeReceipts(app, { EXACT_BAKE_OUTPUT: devBakeOut });
    expect(fromDev.compatReceipts).toEqual([]);
    expect(canonicalJson(fromDev.receipts[0].build.compat.inputs, false, { preserveNumbers: true })).toContain('"rank":1}');

    const captured = productionBakeReceipts(app, { EXACT_BAKE_OUTPUT: bakeOut });
    expect(captured.receipts).toHaveLength(1);
    expect(canonicalJson(captured.receipts[0].build.compat.inputs, false, { preserveNumbers: true })).toContain('"rank":1}');
    expect(captured.compatReceipts.some((c) => c.id === exactAndroid.id && canonicalJson(c.inputs, false, { preserveNumbers: true }).includes('"rank":1.0'))).toBe(true);

    // 3b. Existing normalized Android stream on origin, NO .build.json in capsule.receipts, ONLY capsule.compatReceipts:
    // deployCaptured runs real streamCandidates, classifies, and publishes seq 2 while keeping the locked cohortCard.
    const androidOrigin = memoryOrigin();
    const [normAndroidBlob] = cohortFiles({ version: 1, compat: normAndroid, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) });
    await androidOrigin.put(blobPath(normAndroidBlob.sha256), normAndroidBlob.bytes, { immutable: true });
    await androidOrigin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
    const oldAndroidHead = { ...streamHead({ app, bundle, stream: androidStream, seq: 1, release: 'r-and-1' }), cohortReceipt: normAndroidBlob.card };
    oldAndroidHead.signature = await signer.sign(oldAndroidHead);
    await androidOrigin.putHead(androidStream, Buffer.from(`${JSON.stringify(oldAndroidHead)}\n`));
    const webDir = join(root, 'web');
    mkdirSync(webDir, { recursive: true });
    writeFileSync(join(webDir, 'index.html'), '<!doctype html><title>R9</title>\n');
    const deployApp = { ...app, dir: appDir, workspace: appDir, target: app.target };
    const { deployCaptured: deployAndroid, capsule: androidCapsule } = makeDeployCaptured(root, deployApp, androidOrigin, {
      resolveApp: () => deployApp, nativePlatforms: () => ['android'], namesNative: () => true,
      sealedSourceEnv: (_, e) => ({ ...process.env, ...e }),
      bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundleV2,
      readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
      streamCandidates: (a, o, found, e, opt) => streamCandidates(a, o, found, e, { ...opt, tools: { graph: bakeTool } }),
    });
    const capAndroid = { ...androidCapsule('r9-and-2'), app: { ...androidCapsule('r9-and-2').app, dir: appDir, workspace: appDir }, receipts: [], compatReceipts: captured.compatReceipts };
    expect(await deployAndroid({ _: ['r9'], only: 'bundle', platform: ['android'], keys: root, yes: false }, capAndroid)).toBe(0);
    expect(await deployAndroid({ _: ['r9'], only: 'bundle', platform: ['android'], keys: root, yes: true }, capAndroid)).toBe(0);
    const newAndroidHead = await androidOrigin.head(androidStream);
    expect(newAndroidHead.json.stream.seq).toBe(2);
    expect(newAndroidHead.json.cohortReceipt).toEqual(normAndroidBlob.card);
    expect(androidOrigin.files.get(`${streamPath(androidStream)}/releases/r9-and-2.json`).toString('utf8')).toContain('"rank": 1.0');

    // 3c. Existing normalized Linux stream on origin with stale normalized .build.json in capsule.receipts (no compatReceipts),
    // recovered from freshly baked builds.linux (exact 1.0).
    const linuxOrigin = memoryOrigin();
    const [normLinuxBlob] = cohortFiles({ version: 1, compat: normLinux, sources: {}, surfaceCalls: {}, binary: '0'.repeat(64) });
    await linuxOrigin.put(blobPath(normLinuxBlob.sha256), normLinuxBlob.bytes, { immutable: true });
    await linuxOrigin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
    const oldLinuxHead = { ...streamHead({ app, bundle, stream: linuxStream, seq: 1, release: 'r-lin-1' }), cohortReceipt: normLinuxBlob.card };
    oldLinuxHead.signature = await signer.sign(oldLinuxHead);
    await linuxOrigin.putHead(linuxStream, Buffer.from(`${JSON.stringify(oldLinuxHead)}\n`));
    const { deployCaptured: deployLinux, capsule: linuxCapsule } = makeDeployCaptured(root, deployApp, linuxOrigin, {
      resolveApp: () => deployApp, nativePlatforms: () => ['linux'], namesNative: () => true,
      sealedSourceEnv: (_, e) => ({ ...process.env, ...e }),
      bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundleV2,
      readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
      buildFor: () => exactLinuxBuild,
      streams: async (o, a, ch, opt) => (await streams(o, a, ch, opt)).map((s) => ({ ...s, needsEvidenceBake: true })),
      streamCandidates: (a, o, found, e, opt) => streamCandidates(a, o, found, e, { ...opt, tools: { graph: bakeTool } }),
    });
    const capLinux = { ...linuxCapsule('r9-lin-2'), app: { ...linuxCapsule('r9-lin-2').app, dir: appDir, workspace: appDir }, receipts: [{ path: join(bakeOut, 'linux.build.json'), build: normLinuxBuild }] };
    expect(await deployLinux({ _: ['r9'], only: 'bundle', platform: ['linux'], keys: root, yes: true }, capLinux)).toBe(0);
    // Mark for linuxStream was raised to 2 in subcase 2, so the fresh origin advances to 3.
    expect((await linuxOrigin.head(linuxStream)).json.stream.seq).toBe(3);

    // 3d. A missing cohort blob is restored from a production receipt of the stream's id, whichever spelling its
    // publisher wrote and whichever the receipt holds; `deploy --json` reports inputs that hash to each row's id.
    const exactAndroidBuild = { ...normAndroidBuild, compat: exactAndroid };
    const freshReceipt = [{ path: join(bakeOut, 'android-aarch64-linux-android.build.json'), build: exactAndroidBuild }];
    for (const [label, blobBuild, receipts] of [
      ['normalized blob, receipt as the old bake wrote it', normAndroidBuild, captured.receipts],
      ['normalized blob, receipt from a fresh bake', normAndroidBuild, freshReceipt],
      ['exact blob, receipt as the old bake wrote it', exactAndroidBuild, captured.receipts],
    ]) {
      const origin = memoryOrigin(), output = [];
      const [blob] = cohortFiles(cohortReceipt(blobBuild));
      await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
      const head = { ...streamHead({ app, bundle, stream: androidStream, seq: 1, release: 'r-and-1' }), cohortReceipt: blob.card };
      head.signature = await signer.sign(head);
      await origin.putHead(androidStream, Buffer.from(`${JSON.stringify(head)}\n`));
      const { deployCaptured, capsule } = makeDeployCaptured(root, deployApp, origin, {
        resolveApp: () => deployApp, nativePlatforms: () => ['android'], namesNative: () => true, console: { log: (text) => output.push(text) },
        sealedSourceEnv: (_, e) => ({ ...process.env, ...e }),
        bake: () => webDir, bakeJs: () => webDir, readBundle: () => bundleV2,
        readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
        streamCandidates: (a, o, found, e, opt) => streamCandidates(a, o, found, e, { ...opt, tools: { graph: bakeTool } }),
      });
      const cap = (release) => ({ ...capsule(release), app: { ...capsule(release).app, dir: appDir, workspace: appDir }, receipts, compatReceipts: captured.compatReceipts });
      for (const yes of [false, true]) {
        expect(await deployCaptured({ _: ['r9'], only: 'bundle', platform: ['android'], keys: root, json: true, yes }, cap(`r9-restore-${yes}`)), label).toBe(0);
        const row = parseJson(output.at(-1)).rows.find((r) => r.kind === 'stream');
        expect(row.action, label).toBe('bundle');
        expect(compatibilityId(row.receipt.compat.inputs), label).toBe(row.compatibilityId);
      }
      expect(origin.files.get(blobPath(blob.sha256))?.equals(blob.bytes), label).toBe(true);
      expect((await origin.head(androidStream)).json.cohortReceipt, label).toEqual(blob.card);
    }

    // 4. Native packagers (Apple receipt & shippedReceipt, Windows compat.json, dev-watch identity, envelopeBytes)
    // serialize BigInt (> MAX_SAFE_INTEGER) and float-spelled integers (1.0) without throwing.
    const bigMacCompat = parseJson(macBaked.stdout.replace('"rank":1.0', '"rank":9007199254740992'));
    expect(bigMacCompat.inputs.shortcuts[0].android.rank).toBe(9007199254740992n);
    const macWithBoth = parseJson(macBaked.stdout.replace('"shortcuts":[', '"shortcuts":[{"name":"Big","url":"/big","android":{"rank":9007199254740992}},'));
    const macReceiptText = appleReceipt(app, { compatibilityId: macWithBoth.id, sdk: 'macosx15.0', identity: 'ad-hoc', build: { compat: macWithBoth, binary: { sha256: '0'.repeat(64) }, products: [] } });
    expect(macReceiptText).toContain('"rank": 9007199254740992');
    expect(macReceiptText).toContain('"rank": 1.0');
    const shippedText = shippedReceipt(macReceiptText, appDir);
    expect(shippedText).toContain('"rank": 9007199254740992');
    expect(shippedText).toContain('"rank": 1.0');
    const winDir = join(root, 'win-out');
    mkdirSync(winDir, { recursive: true });
    writePackagedCompat(winDir, macWithBoth);
    const winCompatText = readFileSync(join(winDir, 'compat.json'), 'utf8');
    expect(winCompatText).toContain('"rank": 9007199254740992');
    expect(winCompatText).toContain('"rank": 1.0');
    const watchCache = cacheBuildInputs(() => []);
    expect(watchCache.pending({ compat: { target: 'x86_64-unknown-linux-gnu', id: '0'.repeat(32) }, binary: { inputs: [], missing: [], directories: [], metadata: { big: 9007199254740992n } } })).toEqual([]);
    expectRefusal(() => envelopeBytes({ exact: 1, stream: { seq: 9007199254740992n }, sunset: { message: 'x'.repeat(70_000) } }), /the most is 64\.0 KiB/);

    // 5. Retirement proof refuses a legacy normalized Ed25519 cohort receipt blob (documented in rotation recipe/reference).
    const pqApp = { ...app, manifest: { ...app.manifest, deploy: { ...app.manifest.deploy, signing: { key: 'pq-r9', keys: { 'pq-r9': pqPub } } } } };
    const retired = verifyRetiredHead(bakeTool, Buffer.from(`${JSON.stringify(oldAndroidHead)}\n`), normAndroidBlob.bytes, pqApp, androidStream);
    expect(retired.retired).toBe(false);
    expect(retired.problem).toMatch(/compat\.inputs hashes to/);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

// A cohort blob the origin lost is restored at `../../blobs/<sha256>`, whatever URL the head named it at: the head that
// classification sizes carries the card publication signs, so a head that fits only beside the old URL is refused
// before any stream or web root is written.
test('classification sizes a head whose cohort blob is restored with the card publication signs', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-restored-card-'));
  try {
    const kg = runKeygen(['pq', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const bundle = bundleOf('restored card plan');
    const build = makeBuild('com.exact.card', 'pq', publicKey, bundle);
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const app = { id: 'com.exact.card', name: 'card', displayName: 'Card', dir: root, manifest: { deploy: { signing: { key: 'pq', keys: { pq: publicKey } } } } };
    const signer = loadSigner(app, root);
    const card = { ...cohortFiles(cohortReceipt(build))[0].card, url: './c' };
    const origin = memoryOrigin();
    await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes);
    const head = { ...streamHead({ app, bundle, stream, seq: 1, release: 'r1' }), cohortReceipt: card };
    head.signature = await signer.sign(head);
    await origin.putHead(stream, Buffer.from(`${canonicalJson(head)}\n`));
    const sunsetApp = (length) => ({ ...app, manifest: { deploy: { ...app.manifest.deploy, sunset: { [stream.compatibilityId]: { message: 's'.repeat(length) } } } } });
    const sized = (length) => streamHeadValidator({ app: sunsetApp(length), bundle, stream, release: 'r2', signer, cohortCard: card })(2).length;
    const length = 65_536 - sized(1) + 1;
    expect(sized(length)).toBe(65_536);
    await expectRefusalAsync(classify({
      app: sunsetApp(length), opts: { platform: ['linux'], keys: root }, origin, channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r2',
      bundle, compat: { linux: build.compat }, builds: { linux: build }, platforms: ['linux'], wantOrigin: false,
    }), /the most is 64\.0 KiB/);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

// Each selected stream's sequence floor is established before the first stream advances, a stream without a head
// included: a new stream whose release history does not authenticate stops the push with nothing written.
test('push refuses a new stream whose release history does not authenticate before it publishes another', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-push-floor-'));
  try {
    const kg = runKeygen(['pq', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const bundle = bundleOf('push floor plan');
    const ios = makeBuild('com.exact.floor', 'pq', publicKey, bundle, 'ios');
    const linux = makeBuild('com.exact.floor', 'pq', publicKey, bundle, 'linux');
    const app = { id: 'com.exact.floor', name: 'floor', displayName: 'Floor', dir: root, manifest: { deploy: { signing: { key: 'pq', keys: { pq: publicKey } } } } };
    const origin = memoryOrigin();
    await origin.put(`${streamPath({ channel: 'prod', compatibilityId: linux.compat.id })}/releases/r1.json`, Buffer.from('{"envelope":{}}'));
    origin.writes.total = 0;
    const { pusher } = makePusher({ getApp: () => app, origin, getBuilds: () => [ios, linux], getBundle: () => bundle, keysDir: root, bakeTool: ensureBakeBinary() });
    await expectRefusalAsync(pusher({ _: ['floor'], origin: 'memory://origin' }), /linux .* nonempty release history has no authenticated sequence floor/);
    expect(origin.writes.total).toBe(0);
    expect(readMark(root, app, { channel: 'prod', compatibilityId: ios.compat.id })).toBeNull();
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

// A stream's history counts under the key table its binary embeds: a key the manifest no longer names still signed a
// sequence installed clients accepted, and the next head goes above it.
test('classification and publication allocate above history signed by a key the manifest no longer names', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-dropped-key-'));
  try {
    const keyOf = (id) => {
      const kg = runKeygen([id, '--keys', root, '--json']);
      expect(kg.status, kg.stderr).toBe(0);
      return JSON.parse(kg.stdout).publicKey;
    };
    const both = { pqa: keyOf('pqa'), pqb: keyOf('pqb') };
    const bundle = bundleOf('dropped key plan');
    const next = bundleOf('dropped key plan, changed');
    const build = makeBuild('com.exact.dropped', 'pqa', both.pqa, bundle, 'linux', { keys: both });
    const buildNext = makeBuild('com.exact.dropped', 'pqa', both.pqa, next, 'linux', { keys: both });
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const app = { id: 'com.exact.dropped', name: 'dropped', displayName: 'Dropped', dir: root, manifest: { deploy: { signing: { key: 'pqa', keys: { pqa: both.pqa } } } } };
    const signerA = loadSigner(app, root);
    const signerB = loadSigner({ ...app, manifest: { deploy: { signing: { key: 'pqb', keys: both } } } }, root);
    const [cohort] = cohortFiles(cohortReceipt(build));
    const signedHead = async (signer, seq) => {
      const head = { ...streamHead({ app, bundle, stream, seq, release: `r${seq}` }), cohortReceipt: cohort.card };
      head.signature = await signer.sign(head);
      return head;
    };
    const origin = memoryOrigin();
    await origin.put(blobPath(cohort.sha256), cohort.bytes);
    await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes);
    await origin.put(`${streamPath(stream)}/releases/r9.json`, Buffer.from(stringifyExactJson({ release: 'r9', envelope: await signedHead(signerB, 9) })));
    await origin.putHead(stream, Buffer.from(`${canonicalJson(await signedHead(signerA, 3))}\n`));
    const dry = await classify({
      app, opts: { platform: ['linux'], keys: root }, origin, channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r10',
      bundle: next, compat: { linux: build.compat }, builds: { linux: buildNext }, platforms: ['linux'], wantOrigin: false,
    });
    expect(dry.rows[0]).toMatchObject({ action: 'bundle', seq: 10 });
    const published = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: next, compat: build.compat, app, signer: signerA, release: 'r10',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: buildNext, recoveryBuild: build,
    });
    expect(published).toMatchObject({ action: 'published', seq: 10 });
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

// A head signed by a key the manifest names and the stream's binary does not carry is not admitted, so the receipt it
// names never becomes the cohort's: repair takes the cohort from history the binary's keys signed, or refuses.
test('head repair takes the cohort from history the stream\'s keys signed, never from a head they do not', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-repair-cohort-'));
  try {
    const keyOf = (id) => {
      const kg = runKeygen([id, '--keys', root, '--json']);
      expect(kg.status, kg.stderr).toBe(0);
      return JSON.parse(kg.stdout).publicKey;
    };
    const both = { pqa: keyOf('pqa'), pqb: keyOf('pqb') };
    const bundle = bundleOf('repair cohort plan');
    const build = makeBuild('com.exact.repair', 'pqa', both.pqa, bundle);
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const app = { id: 'com.exact.repair', name: 'repair', displayName: 'Repair', dir: root, manifest: { deploy: { signing: { key: 'pqa', keys: both } } } };
    const signerA = loadSigner(app, root);
    const signerB = loadSigner({ ...app, manifest: { deploy: { signing: { key: 'pqb', keys: both } } } }, root);
    // The compatibility id covers `compat.inputs`, not the capabilities beside them.
    const [honest] = cohortFiles(cohortReceipt(build));
    const [forged] = cohortFiles({ ...cohortReceipt(build), surfaceCalls: { 'Forged.call': [1] } });
    const signedHead = async (signer, seq, receipt) => {
      const head = { ...streamHead({ app, bundle, stream, seq, release: `r${seq}` }), cohortReceipt: receipt.card };
      head.signature = await signer.sign(head);
      return head;
    };
    const originWith = async (history) => {
      const origin = memoryOrigin();
      for (const blob of [honest, forged]) await origin.put(blobPath(blob.sha256), blob.bytes);
      await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes);
      if (history) await origin.put(`${streamPath(stream)}/releases/r2.json`, Buffer.from(stringifyExactJson({ release: 'r2', envelope: await signedHead(signerA, 2, honest) })));
      await origin.putHead(stream, Buffer.from(`${canonicalJson(await signedHead(signerB, 3, forged))}\n`));
      origin.writes.total = 0;
      return origin;
    };
    const publish = (origin) => publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle, compat: build.compat, app, signer: signerA, release: 'r-repair',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build, recoveryBuild: build,
    });
    const origin = await originWith(true);
    const repaired = await publish(origin);
    // Clients never accepted the head at 3, so the repair takes the seq above the history they did.
    expect(repaired).toMatchObject({ action: 'published', seq: 3 });
    expect(repaired.changes[0]).toMatchObject({ name: 'exact.json', change: 'repair', note: 'the head is signed by pqb, which the stream\'s binary does not carry' });
    const [live] = verifyHeads([(await origin.head(stream)).bytes], app, stream, 'production', { inputs: build.compat.inputs });
    expect(live.cohortCard.value).toEqual(honest.card);
    const bare = await originWith(false);
    await expectRefusalAsync(publish(bare), /the installed cohort has no authenticated capability receipt/);
    expect(bare.writes.total).toBe(0);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);
