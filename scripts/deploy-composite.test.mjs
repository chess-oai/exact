// Composite MLDSA65-Ed25519-SHA512 signing, keygen, outgoing verification,
// key-kind migration, and Ed25519 differential parity (LLP 1026 D11; #3024).
import { afterAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign as nodeSign } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { classifyArtifacts, compatibilityId as compatDigest, readBake } from './app.mjs';
import { classify, contractCompiler, renderTable } from './deploy.mjs';
import { COMPOSITE_ALGORITHM, UPDATE_HEAD_CONTEXT, signComposite } from './deploy-composite.mjs';
import { admitHead, authenticatedReleaseFloor, cohortFiles, cohortReceipt, inspectHead, nextSeq, originFloor } from './deploy-heads.mjs';
import { needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
import { Refusal, canonicalBytes, canonicalJson, loadSigner, stringifyExactJson } from './deploy-signing.mjs';
import { appdropOrigin, blobPath, channelOf, channelOrigin, checkAppdropSigning, openOrigin, sha256, streamPath, validateChannel } from './origin.mjs';
import { within } from './paths.mjs';
import { binaryCommand, headChanges, publishStream, streamCandidates, streamHead, streamHeadValidator, streamIndex, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { streamBundle } from './texture-families.mjs';
import { VerifierError, validateVerifyReply, verifyHeads, verifyRetiredHead } from './verify-heads.mjs';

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

function runKeygen(args) {
  return spawnSync(process.execPath, [DEPLOY, 'keygen', ...args], { cwd: ROOT, encoding: 'utf8' });
}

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

function makeBuild(appId, keyId, publicKey, bundle, platform = 'linux') {
  const target = platform === 'ios' ? 'aarch64-apple-ios' : 'x86_64-unknown-linux-gnu';
  const inputs = {
    app: appId, platform, store: { L: 'A' }, executors: [],
    trust: 'production', keys: { [keyId]: publicKey },
  };
  return {
    version: 1, trust: 'production',
    compat: { id: compatDigest(inputs), target, inputs },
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

function makePusher({ getApp, origin, getBuilds, getBundle, keysDir, bakeTool, nextRelease = () => 'r-push' }) {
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
        build: { ...matched, compat: entry.cohort.compat },
        superseded, nativeData: [],
      };
    }),
    streams, sunsetFor, classifyArtifacts,
    readBuilds: getBuilds, resolveApp: getApp, requireReleasePins() {},
    RustBaker: class { close() {} },
    appdropOrigin, channelOf, channelOrigin: () => 'memory://origin', checkAppdropSigning, openOrigin: () => origin, validateChannel,
    process: { env: { EXACT_SIGNING_KEY_DIR: keysDir } },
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

test('publishStream refuses a wrong-kind signer for a cohort with zero origin writes', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-wrongkind-'));
  try {
    const kg = runKeygen(['comp-default', '--keys', root, '--json']);
    const kgEd = runKeygen(['ed-key', '--algorithm', 'ed25519', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const edJson = JSON.parse(kgEd.stdout);
    const compApp = { id: 'com.exact.k', displayName: 'K', dir: root, manifest: { deploy: { signing: { key: 'comp-default', keys: { 'comp-default': publicKey } } } } };
    const edApp = { id: 'com.exact.k', displayName: 'K', dir: root, manifest: { deploy: { signing: { key: 'ed-key', keys: { 'ed-key': edJson.publicKey } } } } };
    const compSigner = loadSigner(compApp, root);
    const edSigner = loadSigner(edApp, root);
    const bundle = bundleOf('wrong kind');
    const compBuild = makeBuild(compApp.id, 'comp-default', publicKey, bundle);
    const edBuild = makeBuild(edApp.id, 'ed-key', edJson.publicKey, bundle);
    const origin = memoryOrigin();

    await expectRefusalAsync(publishStream({
      origin, row: { kind: 'stream', platform: 'linux', channel: 'prod', compatibilityId: compBuild.compat.id, action: 'bundle', changes: [] },
      bundle, compat: compBuild.compat, app: compApp, signer: edSigner, release: 'r-wrong-1',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {},
    }), /ed25519.*MLDSA65-Ed25519-SHA512/i);
    expect(origin.writes.total).toBe(0);

    await expectRefusalAsync(publishStream({
      origin, row: { kind: 'stream', platform: 'linux', channel: 'prod', compatibilityId: edBuild.compat.id, action: 'bundle', changes: [] },
      bundle, compat: edBuild.compat, app: edApp, signer: compSigner, release: 'r-wrong-2',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {},
    }), /MLDSA65-Ed25519-SHA512.*ed25519/i);
    expect(origin.writes.total).toBe(0);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 60_000);

test('outgoing verify-head check prevents any blob, record or head write when the reader refuses', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-outgoing-'));
  try {
    const kg = runKeygen(['comp', '--keys', root, '--json']);
    const kgEd = runKeygen(['ed', '--algorithm', 'ed25519', '--keys', root, '--json']);
    expect(kg.status).toBe(0);
    expect(kgEd.status).toBe(0);
    const compPub = JSON.parse(kg.stdout).publicKey;
    const edPub = JSON.parse(kgEd.stdout).publicKey;

    const compApp = { id: 'com.exact.out', displayName: 'Out', dir: root, manifest: { deploy: { signing: { key: 'comp', keys: { comp: compPub } } } } };
    const edApp = { id: 'com.exact.out', displayName: 'Out', dir: root, manifest: { deploy: { signing: { key: 'ed', keys: { ed: edPub } } } } };
    const compSigner = loadSigner(compApp, root);
    const edSigner = loadSigner(edApp, root);
    const bundle = bundleOf('outgoing check plan');
    const compBuild = makeBuild(compApp.id, 'comp', compPub, bundle);
    const edBuild = makeBuild(edApp.id, 'ed', edPub, bundle);

    // Corrupt 1 byte of the composite signature returned by the signer: exact-bake verify-head must refuse
    // and publishStream must write 0 blobs, 0 records, and 0 heads. A stub that always accepts fails this test.
    const corruptCompSigner = {
      ...compSigner,
      async sign(head) {
        const sig = await compSigner.sign(head);
        const bytes = Buffer.from(sig[COMPOSITE_ALGORITHM], 'base64');
        bytes[0] ^= 0xff;
        return { keyId: sig.keyId, [COMPOSITE_ALGORITHM]: bytes.toString('base64') };
      },
    };
    const compOrigin = memoryOrigin();
    await expectRefusalAsync(publishStream({
      origin: compOrigin, row: { kind: 'stream', platform: 'linux', channel: 'prod', compatibilityId: compBuild.compat.id, action: 'bundle', changes: [] },
      bundle, compat: compBuild.compat, app: compApp, signer: corruptCompSigner, release: 'r-bad-comp',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {},
    }), /verify-head.*does not verify/);
    expect(compOrigin.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });

    // Same for Ed25519: a corrupted signature refuses with 0 writes.
    const corruptEdSigner = {
      ...edSigner,
      async sign(head) {
        const sig = await edSigner.sign(head);
        const bytes = Buffer.from(sig.ed25519, 'base64');
        bytes[0] ^= 0xff;
        return { keyId: sig.keyId, ed25519: bytes.toString('base64') };
      },
    };
    const edOrigin = memoryOrigin();
    await expectRefusalAsync(publishStream({
      origin: edOrigin, row: { kind: 'stream', platform: 'linux', channel: 'prod', compatibilityId: edBuild.compat.id, action: 'bundle', changes: [] },
      bundle, compat: edBuild.compat, app: edApp, signer: corruptEdSigner, release: 'r-bad-ed',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {},
    }), /verify-head.*does not verify/);
    expect(edOrigin.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('end-to-end composite production genesis bake, deploy --yes, and EXACT_UPDATE_RECEIPT', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-e2e-'));
  const keys = join(root, 'keys');
  const appDir = join(root, 'app');
  mkdirSync(keys, { recursive: true });
  mkdirSync(appDir, { recursive: true });
  try {
    const bakeTool = ensureBakeBinary();
    const compiler = contractCompiler(ROOT);
    const kg = runKeygen(['prod-pq', '--keys', keys, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);

    const manifest = {
      name: 'Composite E2E',
      app: { id: 'com.exact.compe2e', name: 'Composite E2E' },
      host: { linux: {} },
      rust: false,
      deploy: {
        store: { linux: 'A' },
        channels: { prod: 'https://updates.example.invalid' },
        signing: { key: 'prod-pq', keys: { 'prod-pq': publicKey } },
      },
    };
    writeFileSync(join(appDir, 'app.json'), `${JSON.stringify(manifest, null, 2)}\n`);
    writeFileSync(join(appDir, 'app.contract'), 'component App\n  view\n    text "hi"\n');

    const target = 'x86_64-unknown-linux-gnu';
    const runProductionBake = (name, extraEnv = {}) => {
      const outDir = join(root, `out-${name}`);
      const bakeOut = join(root, `bake-${name}`);
      mkdirSync(outDir, { recursive: true });
      const compiled = spawnSync(compiler, ['build', join(appDir, 'app.contract'), '-o', join(outDir, 'app.plan')], { cwd: ROOT, encoding: 'utf8' });
      expect(compiled.status, compiled.stderr).toBe(0);
      const env = { ...process.env, OUT_DIR: outDir, EXACT_BAKE_OUTPUT: bakeOut, EXACT_UPDATE_TRUST: 'production', ...extraEnv };
      for (const k of ['EXACT_UPDATE_GENESIS', 'EXACT_UPDATE_RECEIPT', 'EXACT_BAKE_ANALYSIS']) if (!(k in extraEnv)) delete env[k];
      const res = spawnSync(bakeTool, ['compat', appDir, '--platform', 'linux', '--target', target, '--json'], {
        cwd: ROOT, encoding: 'utf8', env,
      });
      return { res, outDir, bakeOut };
    };

    // Production bake without EXACT_UPDATE_GENESIS=1 or EXACT_UPDATE_RECEIPT refuses.
    const unseeded = runProductionBake('unseeded');
    expect(unseeded.res.status).not.toBe(0);
    expect(unseeded.res.stderr).toContain('EXACT_UPDATE_GENESIS=1');

    // Real production genesis bake runs `bake/src/receipt.rs::emit` and emits plan, compat, and graph.
    const genesis = runProductionBake('genesis', { EXACT_UPDATE_GENESIS: '1' });
    expect(genesis.res.status, genesis.res.stderr).toBe(0);
    const genesisCompat = JSON.parse(readFileSync(join(genesis.bakeOut, `linux-${target}.json`), 'utf8'));
    const genesisPlan = readFileSync(join(genesis.bakeOut, `linux-${target}.plan`));
    const genesisGraph = JSON.parse(readFileSync(join(genesis.bakeOut, `linux-${target}.artifacts.json`), 'utf8'));
    expect(genesisCompat.inputs.trust).toBe('production');
    expect(genesisCompat.inputs.keys['prod-pq']).toBe(publicKey);
    expect(genesisCompat.embedded.trust).toBe('production');
    expect(genesisCompat.embedded.genesis).toBe(true);
    expect(genesisCompat.embedded.seq).toBe(0);
    expect(sha256(genesisPlan)).toBe(genesisCompat.embedded.plan.sha256);

    const buildFrom = (compat, graph) => ({ version: 1, trust: 'production', compat, graph, binary: { sha256: '0'.repeat(64) } });
    const genesisBuild = buildFrom(genesisCompat, genesisGraph);
    const bundle = {
      plan: {
        bytes: genesisPlan, sha256: sha256(genesisPlan),
        formatVersion: genesisCompat.inputs.formatVersion,
        kernelSchema: genesisCompat.inputs.kernelSchema,
      },
      assets: [],
    };
    const app = { id: manifest.app.id, name: 'compe2e', displayName: manifest.app.name, dir: appDir, manifest };
    const origin = memoryOrigin();
    const outputs = [];
    const { deployCaptured, capsule } = makeDeployCaptured(root, app, origin, {
      console: { log: (line) => outputs.push(line) },
      readBundle: () => bundle,
      readBuilds: () => [{ ...genesisBuild, compat: { ...genesisCompat, inputs: { ...genesisCompat.inputs, platform: 'web' } } }],
      buildFor: () => {
        const analysis = runProductionBake('analysis', { EXACT_BAKE_ANALYSIS: '1' });
        expect(analysis.res.status, analysis.res.stderr).toBe(0);
        const compat = JSON.parse(readFileSync(join(analysis.bakeOut, `linux-${target}.json`), 'utf8'));
        const graph = JSON.parse(readFileSync(join(analysis.bakeOut, `linux-${target}.artifacts.json`), 'utf8'));
        expect(compat.embedded.analysis).toBe(true);
        expect(compat.id).toBe(genesisCompat.id);
        return buildFrom(compat, graph);
      },
    });

    expect(await deployCaptured({ _: ['compe2e'], platform: ['linux'], only: 'bundle', keys, json: true, yes: true }, capsule('r-comp-1'))).toBe(0);
    const outcome = JSON.parse(outputs.at(-1));
    expect(outcome.failed).toEqual([]);
    expect(outcome.published[0]).toMatchObject({ action: 'published', seq: 1 });

    const stream = { channel: 'prod', compatibilityId: genesisCompat.id };
    const head = await origin.head(stream);
    expect(head).not.toBeNull();
    // Served bytes are canonical JSON + '\n' and accepted by exact-bake verify-head and admitHead.
    expect(head.bytes.toString('utf8')).toBe(`${canonicalJson(head.json)}\n`);
    expect(verifyHeads([head.bytes], app, stream, 'production')[0]).toMatchObject({
      authenticated: true,
      head: { stream: { seq: 1 }, signature: { keyId: 'prod-pq' } },
    });
    expect(await admitHead(origin, head, app, stream)).toMatchObject({ usable: true, authenticated: true, seq: 1 });

    // The published release record embeds canonical envelope bytes and advances a real EXACT_UPDATE_RECEIPT bake to seq 1.
    const recordBytes = await origin.get(`${streamPath(stream)}/releases/r-comp-1.json`);
    expect(recordBytes).not.toBeNull();
    expect(recordBytes.toString('utf8')).toContain(`"envelope": ${canonicalJson(head.json)}`);
    expect(await authenticatedReleaseFloor(origin, app, stream)).toEqual({ known: true, empty: false, floor: 1 });
    const recordFile = join(root, 'r-comp-1.json');
    writeFileSync(recordFile, recordBytes);
    const receipted = runProductionBake('receipt', { EXACT_UPDATE_RECEIPT: recordFile });
    expect(receipted.res.status, receipted.res.stderr).toBe(0);
    const receiptedCompat = JSON.parse(readFileSync(join(receipted.bakeOut, `linux-${target}.json`), 'utf8'));
    expect(receiptedCompat.id).toBe(genesisCompat.id);
    expect(receiptedCompat.embedded.seq).toBe(1);
    expect(receiptedCompat.embedded.genesis).toBe(false);

    // A pretty-printed or BOM-prefixed copy of a record still names the seq its signed envelope does.
    for (const [name, copy] of [['r-pretty', Buffer.from(`${JSON.stringify({ release: 'r-pretty', envelope: head.json }, null, 2)}\n`)], ['r-bom', Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), recordBytes])]]) {
      const reformatted = memoryOrigin();
      await reformatted.put(`${streamPath(stream)}/releases/${name}.json`, copy, { immutable: true });
      expect(await authenticatedReleaseFloor(reformatted, app, stream)).toEqual({ known: true, empty: false, floor: 1 });
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('moving an app from Ed25519 to composite: push freezes old seq 3 stream and starts composite stream, then old manifest deploys sunset card', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-move-'));
  const keys = join(root, 'keys');
  mkdirSync(keys, { recursive: true });
  try {
    const bakeTool = ensureBakeBinary();
    const kgEd = runKeygen(['v1-ed', '--algorithm', 'ed25519', '--keys', keys, '--json']);
    const kgPq = runKeygen(['v2-pq', '--keys', keys, '--json']);
    expect(kgEd.status).toBe(0);
    expect(kgPq.status).toBe(0);
    const edPub = JSON.parse(kgEd.stdout).publicKey;
    const pqPub = JSON.parse(kgPq.stdout).publicKey;

    const appId = 'com.exact.move';
    const edManifest = { name: 'Move', app: { id: appId, name: 'Move' }, host: { linux: {} },
      deploy: { store: { linux: 'A' }, channels: { prod: 'https://move.example.invalid' }, signing: { key: 'v1-ed', keys: { 'v1-ed': edPub } } } };
    const edApp = { id: appId, name: 'move', displayName: 'Move', dir: root, manifest: edManifest };
    const edSigner = loadSigner(edApp, keys);
    const origin = memoryOrigin();

    // 1. Ed25519 stream advances to seq 3.
    let edBuild;
    let edStream;
    for (let seq = 1; seq <= 3; seq++) {
      const b = bundleOf(`ed plan v${seq}`);
      edBuild = makeBuild(appId, 'v1-ed', edPub, b);
      edStream = { channel: 'prod', compatibilityId: edBuild.compat.id };
      const res = await publishStream({
        origin, row: { kind: 'stream', platform: 'linux', ...edStream, action: 'bundle', changes: [] },
        bundle: b, compat: edBuild.compat, app: edApp, signer: edSigner, release: `r-ed-${seq}`,
        snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys }, log() {}, build: edBuild,
      });
      expect(res.seq).toBe(seq);
    }
    const edHeadSeq3 = Buffer.from((await origin.head(edStream)).bytes);

    // 2. Manifest moves to the composite key; new production build receipt starts the composite cohort.
    const pqBundle = bundleOf('composite plan v4');
    const pqBuild = makeBuild(appId, 'v2-pq', pqPub, pqBundle);
    const pqStream = { channel: 'prod', compatibilityId: pqBuild.compat.id };
    expect(pqStream.compatibilityId).not.toBe(edStream.compatibilityId);
    const pqManifest = { ...edManifest, deploy: { ...edManifest.deploy, signing: { key: 'v2-pq', keys: { 'v2-pq': pqPub } } } };
    const pqApp = { id: appId, name: 'move', displayName: 'Move', dir: root, manifest: pqManifest };

    const { pusher, logs } = makePusher({
      getApp: () => pqApp, origin, getBuilds: () => [pqBuild], getBundle: () => pqBundle,
      keysDir: keys, bakeTool, nextRelease: () => 'r-pq-1',
    });
    expect(await pusher({ _: ['move'], origin: 'memory://origin' })).toBe(0);
    // Old Ed25519 stream is frozen (keys) and byte-identical at seq 3; new composite stream is published at seq 1.
    expect(logs.some((line) => line.includes(edStream.compatibilityId.slice(0, 8)) && line.includes('frozen') && line.includes('keys'))).toBe(true);
    expect((await origin.head(edStream)).bytes.equals(edHeadSeq3)).toBe(true);
    const pqHead1 = await origin.head(pqStream);
    expect(pqHead1).not.toBeNull();
    expect(pqHead1.json.stream.seq).toBe(1);
    expect(pqHead1.json.signature.keyId).toBe('v2-pq');
    expect(verifyHeads([pqHead1.bytes], pqApp, pqStream, 'production')[0]).toMatchObject({ authenticated: true });

    // 3. From the old Ed25519 manifest with deploy.sunset, deploy publishes a sunset card to the old stream
    // at seq 4 signed with the old Ed25519 key, leaving the composite stream untouched at seq 1.
    const sunsetCard = { message: 'Update from the store for post-quantum updates.', store: 'https://example.invalid/store' };
    const sunsetManifest = { ...edManifest, deploy: { ...edManifest.deploy, sunset: { [edStream.compatibilityId]: sunsetCard } } };
    const sunsetApp = { ...edApp, manifest: sunsetManifest };
    const edBundle3 = bundleOf('ed plan v3');
    const deployOut = [];
    const { deployCaptured, capsule } = makeDeployCaptured(root, sunsetApp, origin, {
      console: { log: (line) => deployOut.push(line) },
      readBundle: () => edBundle3,
      readBuilds: () => [{ ...edBuild, compat: { ...edBuild.compat, inputs: { ...edBuild.compat.inputs, platform: 'web' } } }],
      buildFor: () => edBuild,
      streamCandidates: async (_app, _origin, found) => found.map((entry) => ({
        row: { kind: 'stream', platform: entry.platform, ...entry.stream, action: 'bundle', receipt: entry.cohort },
        bundle: edBundle3, compat: entry.cohort.compat, build: edBuild, superseded: [], nativeData: [],
      })),
    });
    expect(await deployCaptured({ _: ['move'], platform: ['linux'], only: 'bundle', keys, json: true, yes: true }, capsule('r-ed-sunset'))).toBe(0);
    const deployOutcome = JSON.parse(deployOut.at(-1));
    expect(deployOutcome.failed).toEqual([]);
    const edHeadSeq4 = await origin.head(edStream);
    expect(edHeadSeq4.json.stream.seq).toBe(4);
    expect(edHeadSeq4.json.sunset).toEqual(sunsetCard);
    expect(edHeadSeq4.json.signature.keyId).toBe('v1-ed');
    expect(verifyHeads([edHeadSeq4.bytes], sunsetApp, edStream, 'production')[0]).toMatchObject({
      authenticated: true,
      head: { stream: { seq: 4 }, sunset: sunsetCard },
    });
    // Composite stream stayed untouched at seq 1.
    expect((await origin.head(pqStream)).bytes.equals(pqHead1.bytes)).toBe(true);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('differential: Ed25519 publish produces byte-identical head bytes to origin/main', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-diff-'));
  try {
    const edDer = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.alloc(32, 0x42)]);
    const priv = createPrivateKey({ key: edDer, format: 'der', type: 'pkcs8' });
    const pub = createPublicKey(priv).export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
    expect(pub).toBe('IVL40Zt5HSRFMkLhXy6rbLfP+ntqXtMAl5YOBpiB2xI=');
    writeFileSync(join(root, 'ed-fixed.pem'), priv.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });

    const app = { id: 'com.exact.diff', displayName: 'Diff', dir: root, manifest: { deploy: { signing: { key: 'ed-fixed', keys: { 'ed-fixed': pub } } } } };
    const signer = loadSigner(app, root);
    const inputs = { app: app.id, platform: 'linux', store: { L: 'A' }, executors: [], trust: 'production', keys: { 'ed-fixed': pub } };
    const stream = { channel: 'prod', compatibilityId: compatDigest(inputs) };
    const bundle = bundleOf('diff plan bytes');
    const origin = memoryOrigin();
    const compat = { id: stream.compatibilityId, target: 'x86_64-unknown-linux-gnu', inputs };

    await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle, compat, app, signer, release: 'r-diff-1', snapshot: { commit: '0'.repeat(40), dirty: false },
      opts: { keys: root }, log() {},
    });

    const headBytes = origin.files.get(`${streamPath(stream)}/exact.json`);
    // Exact head bytes matching origin/main for this deterministic key and head.
    const originMainHead = '{"exact":1,"app":{"id":"com.exact.diff","name":"Diff"},"plan":{"url":"../../blobs/d863b786ae7487a02459191490c7709017ea11e695f768c4a9ede96aba650767","sha256":"d863b786ae7487a02459191490c7709017ea11e695f768c4a9ede96aba650767","bytes":15,"formatVersion":4,"kernelSchema":"0000000000000000"},"stream":{"app":"com.exact.diff","channel":"prod","compatibilityId":"5a8dfea99119eb0f3fe6ebabbd8725fa","seq":1},"release":"r-diff-1","signature":{"keyId":"ed-fixed","ed25519":"0YpZa6kzxWHCX0k74flQ6VPN+MONI1xjaczG8KT5xQS3YyiL46rXqmAluFbeijnSGsiaQfx4uHBFNESjmexyAg=="}}\n';
    expect(headBytes.toString('utf8')).toBe(originMainHead);
    expect(sha256(headBytes)).toBe('38acb218156b55094d586984f12da0ee835ca70743c3d6762976a06ad1546cc3');
    // Also cross-check against node:crypto directly.
    const parsed = JSON.parse(originMainHead);
    expect(parsed.signature.ed25519).toBe(nodeSign(null, canonicalBytes(parsed), priv).toString('base64'));
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('wide composite sequences (> 2^53) and verifier failures stop floor allocation instead of rolling back', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-wide-'));
  try {
    const kg = runKeygen(['wide', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey, path } = JSON.parse(kg.stdout);
    const pem = readFileSync(path, 'utf8');
    const blocks = [...pem.matchAll(/-----BEGIN PRIVATE KEY-----[\s\S]*?-----END PRIVATE KEY-----/g)].map((m) => m[0]);
    const pqKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[0]).export({ type: 'pkcs8', format: 'der' }), 'ML-DSA-65', false, ['sign']);
    const edKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[1]).export({ type: 'pkcs8', format: 'der' }), 'Ed25519', false, ['sign']);

    const app = { id: 'com.exact.wide', displayName: 'Wide', dir: root, manifest: { deploy: { signing: { key: 'wide', keys: { wide: publicKey } } } } };
    const signer = loadSigner(app, root);
    const bundle = bundleOf('wide plan');
    const build = makeBuild(app.id, 'wide', publicKey, bundle);
    const stream = { channel: 'prod', compatibilityId: build.compat.id };

    const head3 = streamHead({ app, bundle, stream, seq: 3, release: 'r3' });
    head3.cohort = cohortReceipt(build);
    head3.signature = await signer.sign(head3);
    const head3Bytes = Buffer.from(`${canonicalJson(head3)}\n`);

    const wideBase = streamHead({ app, bundle, stream, seq: 0, release: 'r-wide' });
    wideBase.cohort = cohortReceipt(build);
    const unsignedWide = canonicalBytes(wideBase).toString('utf8').replace('"seq":0', '"seq":9007199254740993');
    const wideSig = (await signComposite(pqKey, edKey, Buffer.from(unsignedWide), UPDATE_HEAD_CONTEXT)).toString('base64');
    const insertAt = unsignedWide.indexOf(',"stream":');
    const wideRaw = `${unsignedWide.slice(0, insertAt)},"signature":{"${COMPOSITE_ALGORITHM}":"${wideSig}","keyId":"wide"}${unsignedWide.slice(insertAt)}`;
    const wideBytes = Buffer.from(`${wideRaw}\n`);
    expect(verifyHeads([wideBytes], app, stream, 'production')[0]).toMatchObject({ authenticated: true, head: { stream: { seq: 9007199254740993n } } });

    // 1. Wide record in history beside seq 3: authenticatedReleaseFloor returns 9007199254740993n, and originFloor/nextSeq/publishStream/classify refuse.
    const origin = memoryOrigin();
    await origin.putHead(stream, head3Bytes);
    await origin.put(`${streamPath(stream)}/releases/r3.json`, Buffer.from(`{"envelope":${canonicalJson(head3)}}\n`));
    await origin.put(`${streamPath(stream)}/releases/r-wide.json`, Buffer.from(`{"envelope":${wideRaw}}\n`));
    origin.writes.blobs = origin.writes.records = origin.writes.heads = origin.writes.total = 0;

    expect(await authenticatedReleaseFloor(origin, app, stream)).toEqual({ known: true, empty: false, floor: 9007199254740993n });
    const adm3 = await admitHead(origin, await origin.head(stream), app, stream);
    await expectRefusalAsync(originFloor(origin, app, stream, adm3, 'the head'), /largest exact JavaScript seq/);
    await expectRefusalAsync(nextSeq(origin, app, stream, adm3, 'the head', 0, { keys: root }), /largest exact JavaScript seq/);
    await expectRefusalAsync(publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: bundleOf('next plan'), compat: build.compat, app, signer, release: 'r-next',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build,
    }), /largest exact JavaScript seq/);
    expect(origin.writes.total).toBe(0);
    expect(readMark(root, app, stream)).toBeNull();
    // push.mjs preflight also preserves the wide floor and refuses before publishing.
    const { pusher } = makePusher({
      getApp: () => app, origin, getBuilds: () => [build], getBundle: () => bundleOf('next plan'),
      keysDir: root, bakeTool: ensureBakeBinary(), nextRelease: () => 'r-push-wide',
    });
    await expectRefusalAsync(pusher({ _: ['wide'], origin: 'memory://origin' }), /largest exact JavaScript seq/);
    expect(origin.writes.total).toBe(0);

    // 2. Wide head live beside seq 3 record: inspectHead preserves authenticated seq 9007199254740993n and originFloor/publishStream refuse.
    const originLive = memoryOrigin();
    await originLive.putHead(stream, wideBytes);
    await originLive.put(`${streamPath(stream)}/releases/r3.json`, Buffer.from(`{"envelope":${canonicalJson(head3)}}\n`));
    originLive.writes.total = 0;
    const admWide = await admitHead(originLive, await originLive.head(stream), app, stream);
    expect(admWide).toMatchObject({ usable: false, authenticated: true, seq: 9007199254740993n });
    await expectRefusalAsync(originFloor(originLive, app, stream, admWide, 'the head'), /largest exact JavaScript seq/);
    await expectRefusalAsync(publishStream({
      origin: originLive, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: bundleOf('next plan 2'), compat: build.compat, app, signer, release: 'r-next-2',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build,
    }), /largest exact JavaScript seq/);
    expect(originLive.writes.total).toBe(0);

    // 3. Verifier process failure during history scan stops floor discovery instead of silently discarding records.
    const verifyUrl = pathToFileURL(resolve(ROOT, 'scripts/verify-heads.mjs')).href;
    const headsUrl = pathToFileURL(resolve(ROOT, 'scripts/deploy-heads.mjs')).href;
    const failScript = `
      import { mock } from 'bun:test';
      const orig = await import(${JSON.stringify(verifyUrl)});
      mock.module(${JSON.stringify(verifyUrl)}, () => ({
        ...orig,
        verifyHeads() { throw new orig.VerifierError('exact-bake verify-head failed: simulated crash'); },
      }));
      const { authenticatedReleaseFloor } = await import(${JSON.stringify(headsUrl)});
      const origin = { kind: 'memory', describe: () => 'mem', list: async () => ['r3.json'], get: async () => Buffer.from(${JSON.stringify(`{"envelope":${canonicalJson(head3)}}\n`)}) };
      try {
        await authenticatedReleaseFloor(origin, ${JSON.stringify(app)}, ${JSON.stringify(stream)});
        process.exit(2);
      } catch (e) {
        console.log(JSON.stringify({ verifierError: e instanceof orig.VerifierError, message: e.message }));
      }
    `;
    const proc = Bun.spawnSync([process.execPath, '--eval', failScript], { stdout: 'pipe', stderr: 'pipe' });
    expect(proc.exitCode, proc.stderr.toString()).toBe(0);
    const out = JSON.parse(proc.stdout.toString());
    expect(out.verifierError).toBe(true);
    expect(out.message).toContain('simulated crash');
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('51-key composite table publishes and verifies over framed stdin without E2BIG', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-comp-51keys-'));
  try {
    const kg = runKeygen(['k0', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const keysTable = Object.fromEntries(Array.from({ length: 51 }, (_, i) => [`k${i}`, publicKey]));
    expect(JSON.stringify(keysTable).length).toBeGreaterThan(131_072);

    const app = { id: 'com.exact.manykeys', displayName: 'Many Keys', dir: root, manifest: { deploy: { signing: { key: 'k0', keys: keysTable } } } };
    const signer = loadSigner(app, root);
    const bundle = bundleOf('51-key composite plan');
    const inputs = { app: app.id, platform: 'linux', store: { L: 'A' }, executors: [], trust: 'production', keys: keysTable };
    const build = {
      version: 1, trust: 'production',
      compat: { id: compatDigest(inputs), target: 'x86_64-unknown-linux-gnu', inputs },
      graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
      binary: { sha256: '0'.repeat(64) },
    };
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const origin = memoryOrigin();
    const res = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle, compat: build.compat, app, signer, release: 'r-51',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build,
    });
    expect(res).toMatchObject({ action: 'published', seq: 1 });
    expect(await admitHead(origin, await origin.head(stream), app, stream)).toMatchObject({ usable: true, authenticated: true, seq: 1 });
    expect(await authenticatedReleaseFloor(origin, app, stream)).toEqual({ known: true, empty: false, floor: 1 });
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test.each(['ed25519', COMPOSITE_ALGORITHM])('display-name change publishes a new head carrying the new name while preserving the authenticated cohort (%s)', async (algorithm) => {
  const root = mkdtempSync(join(tmpdir(), `exact-rename-${algorithm}-`));
  const keys = join(root, 'keys');
  mkdirSync(keys, { recursive: true });
  try {
    const kg = runKeygen(['ren', '--algorithm', algorithm, '--keys', keys, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const app = { id: 'com.exact.rename', displayName: 'Admission', dir: root, manifest: { deploy: { signing: { key: 'ren', keys: { ren: publicKey } } } } };
    const signer = loadSigner(app, keys);
    const bundle = {
      ...bundleOf('same plan'),
      assets: [{ name: 'assets/icon.png', bytes: Buffer.from('same asset'), sha256: sha256(Buffer.from('same asset')) }],
    };
    const build = makeBuild(app.id, 'ren', publicKey, bundle);
    build.graph.artifacts.push({ name: 'assets/icon.png', requires: {}, sha256: bundle.assets[0].sha256, bytes: bundle.assets[0].bytes.length });
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const origin = memoryOrigin();

    // Seed seq 7 under the original display name with its asset index and signed release record.
    const idx = streamIndex(bundle);
    await origin.put(blobPath(idx.card.sha256), idx.bytes, { immutable: true });
    await origin.put(blobPath(bundle.assets[0].sha256), bundle.assets[0].bytes, { immutable: true });
    await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
    const [cohortBlob] = cohortFiles(cohortReceipt(build));
    await origin.put(blobPath(cohortBlob.sha256), cohortBlob.bytes, { immutable: true });
    const head7 = { ...streamHead({ app, bundle, stream, seq: 7, release: 'old' }), cohortReceipt: cohortBlob.card };
    head7.signature = await signer.sign(head7);
    const raw7 = Buffer.from(`${algorithm === COMPOSITE_ALGORITHM ? canonicalJson(head7) : JSON.stringify(head7)}\n`);
    await origin.putHead(stream, raw7);
    const rec7 = algorithm === COMPOSITE_ALGORITHM
      ? Buffer.from(`{\n  "platform": "linux",\n  "envelope": ${canonicalJson(head7)}\n}\n`)
      : Buffer.from(JSON.stringify({ platform: 'linux', envelope: head7 }));
    await origin.put(`${streamPath(stream)}/releases/old.json`, rec7, { immutable: true });

    // Rename app with unchanged bundle: classify must plan seq 8 and publishStream must emit the new name.
    const renamed = { ...app, displayName: 'Renamed' };
    const args = {
      app: renamed, opts: { platform: ['linux'], keys }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [], repo: root },
      release: 'rename', bundle, compat: { linux: build.compat }, builds: { linux: build }, platforms: ['linux'], wantOrigin: false,
    };
    const table = await classify(args);
    const row = table.rows.find((r) => r.kind === 'stream');
    expect(row).toMatchObject({ action: 'bundle', seq: 8 });
    const published = await publishStream({
      origin, row, bundle, compat: build.compat, app: renamed, signer, release: 'rename',
      snapshot: args.snapshot, opts: { keys }, log() {}, build,
    });
    expect(published).toMatchObject({ action: 'published', seq: 8 });
    const renamedHead = await origin.head(stream);
    expect(renamedHead.json.app.name).toBe('Renamed');
    expect(renamedHead.json.stream.seq).toBe(8);
    expect(inspectHead(renamedHead, renamed, stream)).toMatchObject({ usable: true, authenticated: true, seq: 8 });

    // Once published, the renamed app is current; an uncarried capability is still refused against the preserved cohort.
    expect((await classify({ ...args, release: 'again' })).rows.find((r) => r.kind === 'stream')).toMatchObject({ action: 'current', seq: 8 });
    const changed = structuredClone(build);
    changed.graph.artifacts[0].requires.sources = { camera: { params: [], result: 'String' } };
    const afterRename = await classify({ ...args, release: 'unsupported', builds: { linux: changed } });
    expect(afterRename.rows.find((r) => r.kind === 'stream').reason).toContain('sources.camera');
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('Ed25519 BOM release record preserves rollback floor and certificate-bearing Ed25519 PEMs load in either order', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-ed-compat-'));
  try {
    const kgEd = runKeygen(['ed-compat', '--algorithm', 'ed25519', '--keys', root, '--json']);
    const kgPq = runKeygen(['pq-compat', '--keys', root, '--json']);
    expect(kgEd.status).toBe(0);
    expect(kgPq.status).toBe(0);
    const edJson = JSON.parse(kgEd.stdout);
    const pqJson = JSON.parse(kgPq.stdout);
    const edPem = readFileSync(edJson.path, 'utf8');
    const pqPem = readFileSync(pqJson.path, 'utf8');

    // 1. Certificate-bearing, trailing-whitespace-header, Latin-1-preamble, and >64 KiB annotated/cert-bundle Ed25519 PEMs load; composite PEM stays strict and capped at 64 KiB.
    const cert = '-----BEGIN CERTIFICATE-----\nMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA\n-----END CERTIFICATE-----\n';
    const bag = 'Bag Attributes\n    friendlyName: release-key\n';
    const bigAnnotated = `${bag}${cert.repeat(40)}# ${'a'.repeat(70_134 - bag.length - cert.length * 40 - edPem.length - 3)}\n${edPem}`;
    expect(Buffer.byteLength(bigAnnotated)).toBe(70_134);
    const edApp = (key) => ({ id: 'com.exact.cert', displayName: 'Cert', dir: root, manifest: { deploy: { signing: { key, keys: { [key]: edJson.publicKey } } } } });
    for (const [name, pem] of [
      ['cert-then-key', Buffer.from(`${cert}${edPem}`)],
      ['key-then-cert', Buffer.from(`${edPem}${cert}`)],
      ['bag-chain-key', Buffer.from(`${bag}${cert}${cert}${bag}${edPem}`)],
      ['large-annotated-certs', Buffer.from(bigAnnotated)],
      ['trailing-space', Buffer.from(edPem.replace('-----BEGIN PRIVATE KEY-----', '-----BEGIN PRIVATE KEY----- ').replace('-----END PRIVATE KEY-----', '-----END PRIVATE KEY----- '))],
      ['trailing-tab', Buffer.from(edPem.replace('-----BEGIN PRIVATE KEY-----', '-----BEGIN PRIVATE KEY-----\t'))],
      ['latin1-bag', Buffer.concat([Buffer.from('Bag Attributes\n    friendlyName: caf'), Buffer.from([0xe9]), Buffer.from('\n'), Buffer.from(edPem)])],
    ]) {
      writeFileSync(join(root, `${name}.pem`), pem, { mode: 0o600 });
      const signer = loadSigner(edApp(name), root);
      expect(signer.algorithm).toBe('ed25519');
      expect(signer.publicKey).toBe(edJson.publicKey);
    }
    writeFileSync(join(root, 'cert-only.pem'), cert, { mode: 0o600 });
    expectRefusal(() => loadSigner(edApp('cert-only'), root), /not a PEM private key/i);
    writeFileSync(join(root, 'pq-oversize.pem'), `${' '.repeat(65_537)}\n${pqPem}`, { mode: 0o600 });
    expectRefusal(
      () => loadSigner({ id: 'com.exact.cert', displayName: 'Cert', dir: root, manifest: { deploy: { signing: { key: 'pq-oversize', keys: { 'pq-oversize': pqJson.publicKey } } } } }, root),
      /at most 65536/i,
    );
    writeFileSync(join(root, 'pq-cert.pem'), `${cert}${pqPem}`, { mode: 0o600 });
    expectRefusal(
      () => loadSigner({ id: 'com.exact.cert', displayName: 'Cert', dir: root, manifest: { deploy: { signing: { key: 'pq-cert', keys: { 'pq-cert': pqJson.publicKey } } } } }, root),
      /PEM blocks/i,
    );
    writeFileSync(join(root, 'pq-latin1.pem'), Buffer.concat([Buffer.from('caf'), Buffer.from([0xe9]), Buffer.from('\n'), Buffer.from(pqPem)]), { mode: 0o600 });
    expectRefusal(
      () => loadSigner({ id: 'com.exact.cert', displayName: 'Cert', dir: root, manifest: { deploy: { signing: { key: 'pq-latin1', keys: { 'pq-latin1': pqJson.publicKey } } } } }, root),
      /unexpected content outside PEM blocks/i,
    );
    // A file far past the bound whose PEM block never ends: a composite key's is refused by size before it is parsed,
    // an Ed25519 key's by its shape, and neither overflows the line collector.
    writeFileSync(join(root, 'unfinished.pem'), `-----BEGIN PRIVATE KEY-----\n${'A\n'.repeat(1_000_000)}`, { mode: 0o600 });
    const unfinished = (publicKey) => ({ id: 'com.exact.cert', displayName: 'Cert', dir: root, manifest: { deploy: { signing: { key: 'unfinished', keys: { unfinished: publicKey } } } } });
    expectRefusal(() => loadSigner(unfinished(pqJson.publicKey), root), /is over 65536 bytes/);
    expectRefusal(() => loadSigner(unfinished(edJson.publicKey), root), /not a PEM private key/);

    // 2. UTF-8 BOM on an Ed25519 release-record wrapper still raises the rollback floor above a live seq-3 head.
    const app = edApp('ed-compat');
    const signer = loadSigner(app, root);
    const stream = { channel: 'prod', compatibilityId: 'a'.repeat(32) };
    const bundle = bundleOf('bom floor plan');
    const mkHead = async (seq) => {
      const h = streamHead({ app, bundle, stream, seq, release: `r${seq}` });
      h.signature = await signer.sign(h);
      return h;
    };
    const head3 = await mkHead(3);
    const head10 = await mkHead(10);
    const bomRec10 = Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(JSON.stringify({ release: 'r10', envelope: head10 }))]);
    const origin = memoryOrigin();
    await origin.putHead(stream, Buffer.from(`${JSON.stringify(head3)}\n`));
    await origin.put(`${streamPath(stream)}/releases/r10.json`, bomRec10, { immutable: true });
    expect(await authenticatedReleaseFloor(origin, app, stream)).toEqual({ known: true, empty: false, floor: 10 });
    const adm3 = await admitHead(origin, await origin.head(stream), app, stream);
    expect(await originFloor(origin, app, stream, adm3, 'the head')).toBe(10);
    expect(await nextSeq(origin, app, stream, adm3, 'the head', 0, { keys: root })).toBe(11);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 60_000);

test('malformed verify-head reply ({}) raises VerifierError and stops composite floor discovery', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-bad-reply-'));
  try {
    // 1. Direct reply-shape validation refuses empty, conflicting, or incomplete objects with VerifierError.
    for (const bad of [
      {}, null, [], 'ok',
      { problem: '' },
      { problem: 'refused', authenticated: true },
      { problem: 'refused', foreignApp: false },
      { authenticated: true },
      { authenticated: 'yes', entryDigest: '0'.repeat(64), head: {}, inlineCohort: null, cohortCard: null },
      { authenticated: true, entryDigest: 'not-hex', head: { app: { id: 'a', name: 'A' }, plan: { url: './p', sha256: '0'.repeat(64), bytes: 4 }, stream: { app: 'a', channel: 'prod', compatibilityId: 'c', seq: 1 }, assets: null, sunset: null, release: null, signature: { keyId: 'k' } }, inlineCohort: null, cohortCard: null },
      { authenticated: true, entryDigest: '0'.repeat(64), head: { app: { id: 'a', name: 'A' }, plan: {}, stream: { app: 'a', channel: 'prod', compatibilityId: 'c', seq: 99 }, assets: null, sunset: null, release: null, signature: { keyId: 'k' } }, inlineCohort: null, cohortCard: null },
      { authenticated: true, entryDigest: '0'.repeat(64), head: { app: { id: 'a', name: 'A' }, plan: { url: './p', sha256: '0'.repeat(64), bytes: 4 }, stream: { app: 'a', channel: 'prod', compatibilityId: 'c', seq: 1 }, assets: {}, sunset: null, release: null, signature: { keyId: 'k' } }, inlineCohort: null, cohortCard: null },
      { authenticated: true, entryDigest: '0'.repeat(64), head: { app: { id: 'a', name: 'A' }, plan: { url: './p', sha256: '0'.repeat(64), bytes: 4 }, stream: { app: 'a', channel: 'prod', compatibilityId: 'c', seq: 1 }, assets: null, sunset: null, release: null, signature: null }, inlineCohort: null, cohortCard: null },
      { authenticated: false, entryDigest: '0'.repeat(64), head: { app: { id: 'a', name: 'A' }, plan: { url: './p', sha256: '0'.repeat(64), bytes: 4 }, stream: { app: 'a', channel: 'prod', compatibilityId: 'c', seq: 1 }, assets: null, sunset: null, release: null, signature: { keyId: 'k' } }, inlineCohort: null, cohortCard: null },
    ]) {
      let caught;
      try { validateVerifyReply(bad, 0); } catch (e) { caught = e; }
      expect(caught, JSON.stringify(bad)).toBeInstanceOf(VerifierError);
    }

    // 2. Genuine composite replies with empty-string plan.url or assets.url (accepted by exact-update's file_card)
    // pass verifyHeads, inspectHead, and authenticatedReleaseFloor instead of throwing VerifierError.
    const kg = runKeygen(['pq', '--keys', root, '--json']);
    expect(kg.status).toBe(0);
    const { publicKey } = JSON.parse(kg.stdout);
    const app = { id: 'com.exact.badreply', displayName: 'Bad', dir: root, manifest: { deploy: { signing: { key: 'pq', keys: { pq: publicKey } } } } };
    const signer = loadSigner(app, root);
    const stream = { channel: 'prod', compatibilityId: 'b'.repeat(32) };
    const emptyPlanUrlHead = {
      exact: 1, app: { id: app.id, name: app.displayName },
      plan: { url: '', sha256: '0'.repeat(64), bytes: 4 },
      release: 'r7', stream: { app: app.id, ...stream, seq: 7 },
    };
    emptyPlanUrlHead.signature = await signer.sign(emptyPlanUrlHead);
    const emptyPlanUrlBytes = Buffer.from(`${canonicalJson(emptyPlanUrlHead)}\n`);
    const emptyAssetsUrlHead = {
      exact: 1, app: { id: app.id, name: app.displayName },
      plan: { url: '', sha256: '0'.repeat(64), bytes: 4 },
      assets: { url: '', sha256: '1'.repeat(64), bytes: 2, count: 0 },
      release: 'r8', stream: { app: app.id, ...stream, seq: 8 },
    };
    emptyAssetsUrlHead.signature = await signer.sign(emptyAssetsUrlHead);
    const emptyAssetsUrlBytes = Buffer.from(`${canonicalJson(emptyAssetsUrlHead)}\n`);
    const [verdict7, verdict8] = verifyHeads([emptyPlanUrlBytes, emptyAssetsUrlBytes], app, stream, 'production');
    expect(verdict7).toMatchObject({ authenticated: true, head: { plan: { url: '' }, stream: { seq: 7 } } });
    expect(verdict8).toMatchObject({ authenticated: true, head: { assets: { url: '', count: 0 }, stream: { seq: 8 } } });
    expect(inspectHead({ bytes: emptyPlanUrlBytes, json: emptyPlanUrlHead, sha256: sha256(emptyPlanUrlBytes) }, app, stream))
      .toMatchObject({ usable: true, authenticated: true, seq: 7 });
    const emptyUrlOrigin = memoryOrigin();
    await emptyUrlOrigin.put(`${streamPath(stream)}/releases/r7.json`, Buffer.from(`{"envelope":${canonicalJson(emptyPlanUrlHead)}}\n`));
    await emptyUrlOrigin.put(`${streamPath(stream)}/releases/r8.json`, Buffer.from(`{"envelope":${canonicalJson(emptyAssetsUrlHead)}}\n`));
    expect(await authenticatedReleaseFloor(emptyUrlOrigin, app, stream)).toEqual({ known: true, empty: false, floor: 8 });

    // 3. Real verifyHeads + authenticatedReleaseFloor against malformed, duplicate-member,
    // invalid-UTF-8 (0xff inside problem), and BOM-prefixed verifier replies all throw VerifierError.
    // Stubbing node:child_process in an isolated Bun child keeps the test portable across Unix and Windows.
    const head10 = streamHead({ app, bundle: bundleOf('plan'), stream, seq: 10, release: 'r10' });
    head10.signature = await signer.sign(head10);
    const rec10 = `{"envelope":${canonicalJson(head10)}}\n`;

    const verifyUrl = pathToFileURL(resolve(ROOT, 'scripts/verify-heads.mjs')).href;
    const headsUrl = pathToFileURL(resolve(ROOT, 'scripts/deploy-heads.mjs')).href;
    const emptyPlanReply = JSON.stringify({
      authenticated: true, entryDigest: '0'.repeat(64),
      head: { app: { id: app.id, name: app.displayName }, plan: {}, stream: { app: app.id, ...stream, seq: 99 }, assets: null, sunset: null, release: 'r99', signature: { keyId: 'pq' } },
      inlineCohort: null, cohortCard: null,
    });
    const cases = [
      ['empty object', Buffer.from('{}\n'), 'malformed reply'],
      ['empty head.plan', Buffer.from(`${emptyPlanReply}\n`), 'invalid head.app/plan'],
      ['duplicate problem', Buffer.from('{"problem":false,"problem":"unreadable"}\n'), '"problem" repeats'],
      ['invalid utf8 0xff', Buffer.concat([Buffer.from('{"problem":"bad '), Buffer.from([0xff]), Buffer.from(' byte"}\n')]), 'invalid UTF-8'],
      ['utf8 bom', Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from('{"problem":"bom"}\n')]), 'byte-order mark'],
    ];
    const probe = `
      import { mock } from 'bun:test';
      import * as cp from 'node:child_process';
      let currentReply = Buffer.alloc(0);
      mock.module('node:child_process', () => ({
        ...cp,
        spawnSync(cmd, _args, opts) {
          if (cmd === 'cargo') {
            const out = JSON.stringify({ reason: 'compiler-artifact', target: { name: 'exact-bake', kind: ['bin'] }, executable: 'fake-bake' }) + '\\n';
            return { status: 0, stdout: opts?.encoding ? out : Buffer.from(out), stderr: opts?.encoding ? '' : Buffer.alloc(0) };
          }
          const out = opts?.encoding ? currentReply.toString(opts.encoding) : currentReply;
          return { status: 0, stdout: out, stderr: opts?.encoding ? '' : Buffer.alloc(0) };
        },
      }));
      const { VerifierError, verifyHeads } = await import(${JSON.stringify(verifyUrl)});
      const { authenticatedReleaseFloor } = await import(${JSON.stringify(headsUrl)});
      const app = ${JSON.stringify(app)};
      const stream = ${JSON.stringify(stream)};
      const headBuf = Buffer.from(${JSON.stringify(`${canonicalJson(head10)}\n`)});
      const recBuf = Buffer.from(${JSON.stringify(rec10)});
      const origin = { kind: 'memory', describe: () => 'mem', list: async () => ['r10.json'], get: async () => recBuf };
      const results = [];
      for (const [label, b64] of ${JSON.stringify(cases.map(([label, buf]) => [label, buf.toString('base64')]))}) {
        currentReply = Buffer.from(b64, 'base64');
        let direct = null, floor = null;
        try { verifyHeads([headBuf], app, stream, 'production'); }
        catch (e) { direct = { ok: e instanceof VerifierError, msg: e.message }; }
        try { await authenticatedReleaseFloor(origin, app, stream); }
        catch (e) { floor = { ok: e instanceof VerifierError, msg: e.message }; }
        results.push({ label, direct, floor });
      }
      console.log(JSON.stringify(results));
    `;
    const run = spawnSync(process.execPath, ['--eval', probe], { cwd: ROOT, encoding: 'utf8' });
    expect(run.status, run.stderr).toBe(0);
    const results = JSON.parse(run.stdout);
    for (let i = 0; i < cases.length; i++) {
      const [label, , expectedMsg] = cases[i];
      expect(results[i].direct, label).toMatchObject({ ok: true, msg: expect.stringContaining(expectedMsg) });
      expect(results[i].floor, label).toMatchObject({ ok: true, msg: expect.stringContaining(expectedMsg) });
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 60_000);

test('restoring a missing binary-input blob on a refused Ed25519 head verifies first and routes through repair', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-repair-restore-'));
  const keysFail = join(root, 'keys-fail');
  const keysRepair = join(root, 'keys-repair');
  mkdirSync(keysFail, { recursive: true });
  mkdirSync(keysRepair, { recursive: true });
  try {
    const kg = runKeygen(['ed-rep', '--algorithm', 'ed25519', '--keys', keysFail, '--json']);
    expect(kg.status).toBe(0);
    const { publicKey, path: pemPath } = JSON.parse(kg.stdout);
    writeFileSync(join(keysRepair, 'ed-rep.pem'), readFileSync(pemPath), { mode: 0o600 });
    // The manifest also names `stray`, which the stream's binary does not carry.
    const stray = generateKeyPairSync('ed25519');
    const strayPublic = stray.publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
    const app = { id: 'com.exact.rep', displayName: 'Rep', dir: root, manifest: { deploy: { signing: { key: 'ed-rep', keys: { 'ed-rep': publicKey, stray: strayPublic } } } } };
    const signerFail = loadSigner(app, keysFail);
    const signerRepair = loadSigner(app, keysRepair);
    const bundle = bundleOf('same plan');
    const build = {
      ...makeBuild(app.id, 'ed-rep', publicKey, bundle),
      binary: { sha256: '0'.repeat(64), sourceInputs: { version: 1, files: [], directories: [], absent: [], links: [], metadata: {} } },
    };
    const stream = { channel: 'prod', compatibilityId: build.compat.id };
    const head3 = streamHead({ app, bundle, stream, seq: 3, release: 'r3' });
    head3.cohort = cohortReceipt(build);
    // Signed by `stray`: the manifest's table verifies the head, and the binary's refuses it, so it is repaired above
    // the history `ed-rep` signed.
    head3.signature = { keyId: 'stray', ed25519: nodeSign(null, canonicalBytes(head3), stray.privateKey).toString('base64') };
    const strayBytes = Buffer.from(`${JSON.stringify(head3)}\n`);
    expect(verifyHeads([strayBytes], app, stream, 'production')[0].authenticated).toBe(true);
    expect(verifyHeads([strayBytes], app, stream, 'production', { inputs: build.compat.inputs })[0].problem).toContain('does not carry');
    const head2 = streamHead({ app, bundle, stream, seq: 2, release: 'r2' });
    head2.cohort = cohortReceipt(build);
    head2.signature = await signerRepair.sign(head2);
    const history = [`${streamPath(stream)}/releases/r2.json`, Buffer.from(JSON.stringify({ release: 'r2', envelope: head2 }))];

    // 1. If outgoing verification also fails during repair, zero blobs (including binaryInputs) are written.
    const badOrigin = memoryOrigin();
    await badOrigin.put(...history);
    await badOrigin.putHead(stream, strayBytes);
    await badOrigin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
    badOrigin.writes.blobs = badOrigin.writes.records = badOrigin.writes.heads = badOrigin.writes.total = 0;
    const corruptSigner = {
      ...signerFail,
      async sign(head) {
        const sig = await signerFail.sign(head);
        const raw = Buffer.from(sig.ed25519, 'base64');
        raw[0] ^= 0xff;
        return { keyId: sig.keyId, ed25519: raw.toString('base64') };
      },
    };
    await expectRefusalAsync(publishStream({
      origin: badOrigin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle, compat: build.compat, app, signer: corruptSigner, release: 'r4-fail',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: keysFail }, log() {}, build, recoveryBuild: build,
    }), /verify-head.*does not verify/);
    expect(badOrigin.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
    expect(readMark(keysFail, app, stream)).toBe(3);

    // 2. With a fresh mark and working signer, publishStream refuses current, routes through repair (seq 3), and restores binaryInputs.
    const origin = memoryOrigin();
    await origin.put(...history);
    await origin.putHead(stream, strayBytes);
    await origin.put(blobPath(bundle.plan.sha256), bundle.plan.bytes, { immutable: true });
    origin.writes.blobs = origin.writes.records = origin.writes.heads = origin.writes.total = 0;
    const repaired = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle, compat: build.compat, app, signer: signerRepair, release: 'r4-repair',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: keysRepair }, log() {}, build, recoveryBuild: build,
    });
    expect(repaired.action).toBe('published');
    expect(repaired.seq).toBe(3);
    expect(repaired.changes[0]).toMatchObject({ name: 'exact.json', change: 'repair', note: expect.stringContaining('does not carry') });
    const liveHead = await origin.head(stream);
    expect(verifyHeads([liveHead.bytes], app, stream, 'production')[0]).toMatchObject({ authenticated: true, head: { stream: { seq: 3 } } });
    expect(await origin.get(blobPath(head3.cohort.binaryInputs.sha256))).not.toBeNull();
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('composite inline cohort receipt with wide integer (> 2^53) carries verifier canonical bytes through inline-to-blob conversion', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-wide-cohort-'));
  try {
    const kg = runKeygen(['pq-wc', '--keys', root, '--json']);
    expect(kg.status, kg.stderr).toBe(0);
    const { publicKey, path } = JSON.parse(kg.stdout);
    const blocks = [...readFileSync(path, 'utf8').matchAll(/-----BEGIN PRIVATE KEY-----[\s\S]*?-----END PRIVATE KEY-----/g)].map((m) => m[0]);
    const pqKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[0]).export({ type: 'pkcs8', format: 'der' }), 'ML-DSA-65', false, ['sign']);
    const edKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[1]).export({ type: 'pkcs8', format: 'der' }), 'Ed25519', false, ['sign']);

    const app = { id: 'com.exact.widecohort', displayName: 'Wide Cohort', dir: root, manifest: { deploy: { signing: { key: 'pq-wc', keys: { 'pq-wc': publicKey } } } } };
    const signer = loadSigner(app, root);
    const bundle1 = bundleOf('plan v1');
    const bundle2 = bundleOf('plan v2');
    const bundle3 = bundleOf('plan v3');
    const wideInputs = { app: app.id, platform: 'linux', store: { L: 'A' }, executors: [], trust: 'production', keys: { 'pq-wc': publicKey }, wideInput: 9007199254740993n };
    const build = {
      version: 1, trust: 'production',
      compat: { id: compatDigest(wideInputs), target: 'x86_64-unknown-linux-gnu', inputs: wideInputs },
      graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle1.plan.sha256, bytes: bundle1.plan.bytes.length }] },
      binary: { sha256: '0'.repeat(64) },
    };
    const stream = { channel: 'prod', compatibilityId: build.compat.id };

    // Build a signed composite head at seq 1 with an inline cohort carrying 9007199254740993 and an omitted top-level signature field.
    const head1Base = streamHead({ app, bundle: bundle1, stream, seq: 1, release: 'r1' });
    head1Base.cohort = { ...cohortReceipt(build), signature: 'omitted-by-canonical', wide: 9007199254740993n };
    const unsigned1 = canonicalBytes(head1Base).toString('utf8');
    const sig1 = (await signComposite(pqKey, edKey, Buffer.from(unsigned1), UPDATE_HEAD_CONTEXT)).toString('base64');
    const insertAt = unsigned1.indexOf(',"stream":');
    const raw1 = `${unsigned1.slice(0, insertAt)},"signature":{"${COMPOSITE_ALGORITHM}":"${sig1}","keyId":"pq-wc"}${unsigned1.slice(insertAt)}`;
    const head1Bytes = Buffer.from(`${raw1}\n`);

    const [verdict1] = verifyHeads([head1Bytes], app, stream, 'production');
    expect(verdict1).toMatchObject({ authenticated: true });
    expect(verdict1.inlineCohort.canonical).toContain('"wide":9007199254740993');
    expect(verdict1.inlineCohort.canonical).toContain('"wideInput":9007199254740993');
    expect(verdict1.inlineCohort.canonical).not.toContain('omitted-by-canonical');
    const expectedCohortBytes = Buffer.from(verdict1.inlineCohort.canonical, 'utf8');

    const origin = memoryOrigin();
    await origin.putHead(stream, head1Bytes);
    await origin.put(`${streamPath(stream)}/releases/r1.json`, Buffer.from(`{"envelope":${raw1}}\n`), { immutable: true });
    await origin.put(blobPath(bundle1.plan.sha256), bundle1.plan.bytes, { immutable: true });

    // 1. inspectHead and admitHead preserve 9007199254740993n (not 9007199254740992) and carry canonical bytes.
    const adm1 = await admitHead(origin, await origin.head(stream), app, stream);
    expect(adm1.usable).toBe(true);
    expect(adm1.cohort.wide).toBe(9007199254740993n);
    expect(adm1.cohort.compat.inputs.wideInput).toBe(9007199254740993n);
    expect(adm1.inlineCohortBytes.equals(expectedCohortBytes)).toBe(true);

    // 2. Next publication converts the inline cohort to a blob with the verifier's exact canonical bytes.
    const build2 = { ...build, graph: { ...build.graph, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle2.plan.sha256, bytes: bundle2.plan.bytes.length }] } };
    const pub2 = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: bundle2, compat: adm1.cohort.compat, app, signer, release: 'r2',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: build2,
    });
    expect(pub2).toMatchObject({ action: 'published', seq: 2 });
    const head2 = await origin.head(stream);
    expect(head2.json.cohort).toBeUndefined();
    expect(head2.json.cohortReceipt).toMatchObject({ sha256: sha256(expectedCohortBytes), bytes: expectedCohortBytes.length });
    const storedCohortBlob = await origin.get(blobPath(head2.json.cohortReceipt.sha256));
    expect(storedCohortBlob.equals(expectedCohortBytes)).toBe(true);

    // 3. Reading the blob back preserves 9007199254740993n, and a third publication succeeds.
    const adm2 = await admitHead(origin, head2, app, stream);
    expect(adm2.usable).toBe(true);
    expect(adm2.cohort.wide).toBe(9007199254740993n);
    const build3 = { ...build, graph: { ...build.graph, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle3.plan.sha256, bytes: bundle3.plan.bytes.length }] } };
    const pub3 = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: bundle3, compat: adm2.cohort.compat, app, signer, release: 'r3',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: build3,
    });
    expect(pub3).toMatchObject({ action: 'published', seq: 3 });

    // 4. Deleting the cohort blob and recovering from r1's inline cohort restores the exact canonical bytes.
    origin.files.delete(blobPath(head2.json.cohortReceipt.sha256));
    const pub4 = await publishStream({
      origin, row: { kind: 'stream', platform: 'linux', ...stream, action: 'bundle', changes: [] },
      bundle: bundle3, compat: adm2.cohort.compat, app, signer, release: 'r4-recover',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: build3,
    });
    expect(pub4).toMatchObject({ action: 'published', seq: 4 });
    expect((await origin.get(blobPath(head2.json.cohortReceipt.sha256))).equals(expectedCohortBytes)).toBe(true);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('classify repairs an unchanged Ed25519 head the stream\'s binary refuses, push preflight refuses a stream at the largest seq, and composite heads use verdict.head', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r4-reg-'));
  try {
    const bakeTool = ensureBakeBinary();
    const kgEd = runKeygen(['ed-r4', '--algorithm', 'ed25519', '--keys', root, '--json']);
    const kgPq = runKeygen(['pq-r4', '--keys', root, '--json']);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    expect(kgPq.status, kgPq.stderr).toBe(0);
    const { publicKey: edPub } = JSON.parse(kgEd.stdout);
    const { publicKey: pqPub, path: pqPath } = JSON.parse(kgPq.stdout);

    // 1. An unchanged Ed25519 head at seq 3 signed by `stray`, a key the manifest names and the stream's binary does
    // not carry: dry-run classify reports a repair at seq 3, above the history `ed-r4` signed, not current at 3.
    const edApp = { id: 'com.exact.r4ed', displayName: 'R4', dir: root, manifest: { deploy: { signing: { key: 'ed-r4', keys: { 'ed-r4': edPub } } } } };
    const stray = generateKeyPairSync('ed25519');
    const strayPublic = stray.publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
    const strayApp = { ...edApp, manifest: { deploy: { signing: { key: 'ed-r4', keys: { 'ed-r4': edPub, stray: strayPublic } } } } };
    const edSigner = loadSigner(edApp, root);
    const bundle1 = bundleOf('unchanged plan');
    const buildLinux = makeBuild(edApp.id, 'ed-r4', edPub, bundle1, 'linux');
    const streamLinux = { channel: 'prod', compatibilityId: buildLinux.compat.id };
    const head3 = streamHead({ app: edApp, bundle: bundle1, stream: streamLinux, seq: 3, release: 'r3' });
    head3.cohort = cohortReceipt(buildLinux);
    head3.signature = { keyId: 'stray', ed25519: nodeSign(null, canonicalBytes(head3), stray.privateKey).toString('base64') };
    const head2 = streamHead({ app: edApp, bundle: bundle1, stream: streamLinux, seq: 2, release: 'r2' });
    head2.cohort = cohortReceipt(buildLinux);
    head2.signature = await edSigner.sign(head2);
    const origin1 = memoryOrigin();
    await origin1.put(`${streamPath(streamLinux)}/releases/r2.json`, Buffer.from(JSON.stringify({ release: 'r2', envelope: head2 })));
    await origin1.putHead(streamLinux, Buffer.from(`${JSON.stringify(head3)}\n`));
    const dry = await classify({
      app: strayApp, opts: { platform: ['linux'], keys: root }, origin: origin1, channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r4',
      bundle: bundle1, compat: { linux: buildLinux.compat }, builds: { linux: buildLinux }, platforms: ['linux'], wantOrigin: false,
    });
    expect(dry.rows[0]).toMatchObject({ action: 'bundle', seq: 3 });
    expect(dry.rows[0].changes[0]).toMatchObject({ name: 'exact.json', change: 'repair', note: expect.stringContaining('does not carry') });

    // 2. A stream at MAX_SAFE_INTEGER whose head names an older bundle: push refuses in preflight BEFORE advancing an
    // earlier stream.
    const buildIos = makeBuild(edApp.id, 'ed-r4', edPub, bundle1, 'ios');
    const streamIos = { channel: 'prod', compatibilityId: buildIos.compat.id };
    const bundleNext = bundleOf('changed plan for ios');
    const headIos1 = streamHead({ app: edApp, bundle: bundle1, stream: streamIos, seq: 1, release: 'r-ios-1' });
    headIos1.cohort = cohortReceipt(buildIos);
    headIos1.signature = await edSigner.sign(headIos1);
    const headMax = streamHead({ app: edApp, bundle: bundle1, stream: streamLinux, seq: Number.MAX_SAFE_INTEGER, release: 'r-max' });
    headMax.cohort = cohortReceipt(buildLinux);
    headMax.signature = await edSigner.sign(headMax);
    const origin2 = memoryOrigin();
    await origin2.putHead(streamIos, Buffer.from(`${JSON.stringify(headIos1)}\n`));
    await origin2.putHead(streamLinux, Buffer.from(`${JSON.stringify(headMax)}\n`));
    origin2.writes.blobs = origin2.writes.records = origin2.writes.heads = origin2.writes.total = 0;
    const { pusher } = makePusher({
      getApp: () => edApp, origin: origin2, getBuilds: () => [buildIos, buildLinux],
      getBundle: () => bundleNext, keysDir: root, bakeTool, nextRelease: () => 'r-push-max',
    });
    await expectRefusalAsync(pusher({ _: ['r4'], origin: 'memory://origin' }), /largest exact JavaScript seq/);
    expect(origin2.writes.total).toBe(0);
    expect((await origin2.head(streamIos)).json.stream.seq).toBe(1);
    expect(readMark(root, edApp, streamIos)).toBeNull();
    expect(readMark(root, edApp, streamLinux)).toBeNull();

    // 3. Composite head with non-string wide integer sunset.store (9007199254740993):
    // verify-head decodes store: null; admitHead/classify/publishStream use verdict.head without BigInt crash.
    const blocks = [...readFileSync(pqPath, 'utf8').matchAll(/-----BEGIN PRIVATE KEY-----[\s\S]*?-----END PRIVATE KEY-----/g)].map((m) => m[0]);
    const pqKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[0]).export({ type: 'pkcs8', format: 'der' }), 'ML-DSA-65', false, ['sign']);
    const edKey = await crypto.subtle.importKey('pkcs8', createPrivateKey(blocks[1]).export({ type: 'pkcs8', format: 'der' }), 'Ed25519', false, ['sign']);
    const pqApp = { id: 'com.exact.r4pq', displayName: 'R4PQ', dir: root, manifest: { deploy: { signing: { key: 'pq-r4', keys: { 'pq-r4': pqPub } } } } };
    const pqSigner = loadSigner(pqApp, root);
    const pqBuild = makeBuild(pqApp.id, 'pq-r4', pqPub, bundle1, 'linux');
    const pqStream = { channel: 'prod', compatibilityId: pqBuild.compat.id };
    const sunsetBase = streamHead({ app: pqApp, bundle: bundle1, stream: pqStream, seq: 1, release: 'r1', sunset: { message: 'Update soon', store: 'WIDE_STORE' } });
    sunsetBase.cohort = cohortReceipt(pqBuild);
    const unsignedSunset = canonicalBytes(sunsetBase).toString('utf8').replace('"WIDE_STORE"', '9007199254740993');
    const sunsetSig = (await signComposite(pqKey, edKey, Buffer.from(unsignedSunset), UPDATE_HEAD_CONTEXT)).toString('base64');
    const ins = unsignedSunset.indexOf(',"stream":');
    const sunsetRaw = `${unsignedSunset.slice(0, ins)},"signature":{"${COMPOSITE_ALGORITHM}":"${sunsetSig}","keyId":"pq-r4"}${unsignedSunset.slice(ins)}`;
    const origin3 = memoryOrigin();
    await origin3.putHead(pqStream, Buffer.from(`${sunsetRaw}\n`));
    const adm = await admitHead(origin3, await origin3.head(pqStream), pqApp, pqStream);
    expect(adm).toMatchObject({ usable: true, authenticated: true, seq: 1 });
    expect(adm.head.sunset).toEqual({ message: 'Update soon', store: null });
    const pqTable = await classify({
      app: pqApp, opts: { platform: ['linux'], keys: root }, origin: origin3, channel: 'prod',
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'r2',
      bundle: bundle1, compat: { linux: pqBuild.compat }, builds: { linux: pqBuild }, platforms: ['linux'], wantOrigin: false,
    });
    expect(pqTable.rows[0]).toMatchObject({ action: 'bundle', seq: 2 });
    expect(pqTable.rows[0].changes).toContainEqual({ name: 'sunset', change: 'removed' });
    const pub2 = await publishStream({
      origin: origin3, row: pqTable.rows[0], bundle: bundle1, compat: pqBuild.compat, app: pqApp,
      signer: pqSigner, release: 'r2', snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: pqBuild,
    });
    expect(pub2).toMatchObject({ action: 'published', seq: 2 });
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);

test('publishStream refuses mismatched cohort digest before signing and push preflights composite 64 KiB head size before advancing any stream', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-r5-reg-'));
  try {
    const bakeTool = ensureBakeBinary();
    const kgEd = runKeygen(['ed-r5', '--algorithm', 'ed25519', '--keys', root, '--json']);
    const kgPq = runKeygen(['pq-r5', '--keys', root, '--json']);
    expect(kgEd.status, kgEd.stderr).toBe(0);
    expect(kgPq.status, kgPq.stderr).toBe(0);
    const { publicKey: edPub } = JSON.parse(kgEd.stdout);
    const { publicKey: pqPub } = JSON.parse(kgPq.stdout);

    // 1. Mismatched build receipt retaining an Ed25519 cohort ID with composite keys refuses before signing or writing.
    const appId = 'com.exact.r5';
    const bundle = bundleOf('r5 plan');
    const edBuild = makeBuild(appId, 'ed-r5', edPub, bundle, 'linux');
    const mismatchedInputs = { ...edBuild.compat.inputs, keys: { 'pq-r5': pqPub } };
    const mismatchedBuild = { ...edBuild, compat: { ...edBuild.compat, id: edBuild.compat.id, inputs: mismatchedInputs } };
    const pqApp = { id: appId, displayName: 'R5', dir: root, manifest: { deploy: { signing: { key: 'pq-r5', keys: { 'pq-r5': pqPub } } } } };
    const realPqSigner = loadSigner(pqApp, root);
    let signCalls = 0;
    const countingSigner = { ...realPqSigner, async sign(head) { signCalls++; return realPqSigner.sign(head); } };
    const edStream = { channel: 'prod', compatibilityId: edBuild.compat.id };
    const origin1 = memoryOrigin();
    await expectRefusalAsync(publishStream({
      origin: origin1, row: { kind: 'stream', platform: 'linux', ...edStream, action: 'bundle', changes: [] },
      bundle, compat: mismatchedBuild.compat, app: pqApp, signer: countingSigner, release: 'r-mismatch',
      snapshot: { commit: '0'.repeat(40), dirty: false }, opts: { keys: root }, log() {}, build: mismatchedBuild,
    }), /compat\.inputs hashes to/);
    expect(signCalls).toBe(0);
    expect(origin1.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
    expect(readMark(root, pqApp, edStream)).toBeNull();

    // Direct verifyHeads with complete cohort inputs also refuses the forged composite head on the Ed25519 cohort ID.
    const forgedHead = streamHead({ app: pqApp, bundle, stream: edStream, seq: 1, release: 'r-forged' });
    forgedHead.signature = await realPqSigner.sign(forgedHead);
    const forgedBytes = Buffer.from(`${canonicalJson(forgedHead)}\n`);
    expect(verifyHeads([forgedBytes], pqApp, edStream, 'production', { inputs: mismatchedInputs })[0].problem)
      .toContain('compat.inputs hashes to');

    // 2. Two composite streams where stream 2 carries a 61 KiB sunset message (over 64 KiB with composite signature + cohort card):
    // push refuses in preflight BEFORE publishing stream 1, leaving zero writes and zero mark advances.
    const build1 = makeBuild(appId, 'pq-r5', pqPub, bundle, 'ios');
    const build2 = makeBuild(appId, 'pq-r5', pqPub, bundle, 'linux');
    const stream1 = { channel: 'prod', compatibilityId: build1.compat.id };
    const stream2 = { channel: 'prod', compatibilityId: build2.compat.id };
    const sunsetApp = {
      ...pqApp,
      manifest: {
        deploy: {
          signing: { key: 'pq-r5', keys: { 'pq-r5': pqPub } },
          sunset: { [stream2.compatibilityId]: { message: 'x'.repeat(61 * 1024) } },
        },
      },
    };
    const origin2 = memoryOrigin();
    const { pusher } = makePusher({
      getApp: () => sunsetApp, origin: origin2, getBuilds: () => [build1, build2],
      getBundle: () => bundle, keysDir: root, bakeTool, nextRelease: () => 'r-sunset-oversize',
    });
    await expectRefusalAsync(pusher({ _: ['r5'], origin: 'memory://origin' }), /the most is 64\.0 KiB/);
    expect(origin2.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
    expect(readMark(root, sunsetApp, stream1)).toBeNull();
    expect(readMark(root, sunsetApp, stream2)).toBeNull();

    // Also when stream 1 already has an authenticated seq 1 head with a cohortReceipt card and stream 2 gets the 61 KiB sunset:
    const [card1] = cohortFiles(cohortReceipt(build1));
    await origin2.put(blobPath(card1.sha256), card1.bytes, { immutable: true });
    const head1 = { ...streamHead({ app: pqApp, bundle: bundleOf('old plan'), stream: stream1, seq: 1, release: 'r1' }), cohortReceipt: card1.card };
    head1.signature = await realPqSigner.sign(head1);
    await origin2.putHead(stream1, Buffer.from(`${canonicalJson(head1)}\n`));
    origin2.writes.blobs = origin2.writes.records = origin2.writes.heads = origin2.writes.total = 0;
    await expectRefusalAsync(pusher({ _: ['r5'], origin: 'memory://origin' }), /the most is 64\.0 KiB/);
    expect(origin2.writes).toEqual({ blobs: 0, records: 0, heads: 0, total: 0 });
    expect((await origin2.head(stream1)).json.stream.seq).toBe(1);
    expect(readMark(root, sunsetApp, stream1)).toBeNull();
    expect(readMark(root, sunsetApp, stream2)).toBeNull();
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 600_000);
