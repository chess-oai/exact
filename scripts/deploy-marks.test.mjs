// The publisher's per-stream sequence mark (LLP 1030.000 D3 item 5, expo/exact#3148):
// a publisher never signs a sequence at or below one it has already signed for that stream,
// whatever the origin shows.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { generateKeyPairSync, sign } from 'node:crypto';
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { lockHeld } from '../host/web/build-lock.mjs';
import { classify, renderTable } from './deploy.mjs';
import { admitHead, cohortReceipt, nextSeq, originFloor, recoverCohort } from './deploy-heads.mjs';
import { behindMarkNotice, markPath, needsMarkAdvance, readMark, recordCurrentMark, reserveMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
import { compatibilityId as compatDigest } from './app.mjs';
import { Refusal, canonicalBytes, loadSigner, stringifyExactJson } from './deploy-signing.mjs';
import { headChanges, publishStream, streamHead, streamHeadValidator, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { streamBundle } from './texture-families.mjs';
import { appdropOrigin, channelOf, channelOrigin, checkAppdropSigning, sha256, streamPath, validateChannel } from './origin.mjs';
import { within } from './paths.mjs';

function expectRefusal(fn, expected) {
  let caught;
  try { fn(); } catch (error) { caught = error; }
  expect(caught).toBeInstanceOf(Refusal);
  expect(caught.message).toContain(expected);
}

async function expectRefusalAsync(promise, expected) {
  let caught;
  try { await promise; } catch (error) { caught = error; }
  expect(caught).toBeInstanceOf(Refusal);
  expect(caught.message).toContain(expected);
}

function makeFixture(id = 'com.exact.marks') {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const raw = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
  const app = {
    id,
    name: 'marks',
    displayName: 'Marks',
    manifest: { deploy: { signing: { key: 'test', keys: { test: raw } } } },
  };
  const signer = {
    keyId: 'test',
    sign: (head) => ({ keyId: 'test', ed25519: sign(null, canonicalBytes(head), privateKey).toString('base64') }),
  };
  const inputs = { app: id, platform: 'ios', store: { L: 'A' }, executors: [], trust: 'production', keys: { test: raw } };
  const stream = { channel: 'prod', compatibilityId: compatDigest(inputs) };
  const row = { kind: 'stream', platform: 'ios', ...stream, action: 'bundle', changes: [] };
  const bundleOf = (text) => {
    const bytes = Buffer.from(text);
    return { plan: { bytes, sha256: sha256(bytes), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
  };
  const buildOf = (bundle) => ({
    version: 1,
    trust: 'production',
    compat: { id: stream.compatibilityId, target: 'aarch64-apple-ios', inputs },
    graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
    binary: { sha256: '0'.repeat(64) },
  });
  return { privateKey, raw, app, signer, stream, row, bundleOf, buildOf, compatDigest };
}

function memoryOrigin() {
  const files = new Map();
  const origin = {
    kind: 'memory',
    writable: true,
    files,
    writes: 0,
    describe: () => 'memory://origin',
    get: async (path) => files.get(path) ?? null,
    list: async (prefix) => {
      const names = new Set();
      const head = `${prefix}/`;
      for (const key of files.keys()) {
        if (!key.startsWith(head)) continue;
        names.add(key.slice(head.length).split('/', 1)[0]);
      }
      return [...names].sort();
    },
    head: async (stream) => {
      const bytes = files.get(`${streamPath(stream)}/exact.json`);
      return bytes ? { bytes, sha256: sha256(bytes), json: JSON.parse(bytes.toString('utf8')) } : null;
    },
    withLock: async (_stream, fn) => fn(),
    put: async (path, bytes) => { origin.writes++; files.set(path, Buffer.from(bytes)); return 'written'; },
    putHead: async (stream, bytes) => { origin.writes++; files.set(`${streamPath(stream)}/exact.json`, Buffer.from(bytes)); },
  };
  return origin;
}

function snapshotTree(root) {
  const out = [];
  const walk = (dir, prefix = '') => {
    for (const name of readdirSync(dir).sort()) {
      const full = join(dir, name);
      const rel = prefix ? `${prefix}/${name}` : name;
      const stat = lstatSync(full);
      if (stat.isDirectory()) {
        out.push(['dir', rel]);
        walk(full, rel);
      } else if (stat.isSymbolicLink()) {
        out.push(['link', rel]);
      } else {
        out.push(['file', rel, readFileSync(full).toString('hex')]);
      }
    }
  };
  walk(root);
  return out;
}

const PUSH_SOURCE = readFileSync(fileURLToPath(new URL('./push.mjs', import.meta.url)), 'utf8');
const DEPLOY_SOURCE = readFileSync(fileURLToPath(new URL('./deploy.mjs', import.meta.url)), 'utf8');

function makePusher({ app, origin, keys, streamCandidates, streams: listStreams, readBuilds, logs = [], release = 'r-push' }) {
  const bindings = {
    spawnSync: () => ({ status: 0, stdout: '0'.repeat(40) }),
    ROOT: resolve(import.meta.dir, '..'),
    existsSync, realpathSync, watch() {}, homedir, resolve, relative,
    Refusal, refuse: (m) => { throw new Refusal(m); },
    originFloor, needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable,
    loadSigner, binaryCommand: () => 'a new binary', defaultRelease: () => release,
    headChanges, publishStream, streamHeadValidator, validateCohort, publishTools: () => ({}), streamCandidates, streams: listStreams, sunsetFor,
    classifyArtifacts: () => ({ bundle: true }), readBuilds,
    resolveApp: () => app, requireReleasePins() {}, RustBaker: class { close() {} },
    appdropOrigin, channelOf, channelOrigin: () => 'memory://origin', checkAppdropSigning, openOrigin: () => origin, validateChannel,
    process: { env: { EXACT_SIGNING_KEY_DIR: keys } },
    console: { log: (...args) => logs.push(args.join(' ')) },
  };
  return new Function(
    ...Object.keys(bindings),
    PUSH_SOURCE.slice(PUSH_SOURCE.indexOf('const USAGE ='), PUSH_SOURCE.indexOf('\nif (process.argv[1]')).replace('export async function pusher', 'async function pusher') + '\nreturn pusher;',
  )(...Object.values(bindings));
}

function makeDeployCaptured(root, app, origin, overrides = {}) {
  const sourceRoot = resolve(root, 'exact-source-capture-fixture/source'), exactRoot = resolve(sourceRoot, 'exact');
  const deployApp = { ...app, dir: exactRoot, workspace: exactRoot, target: root };
  const bindings = {
    ROOT: exactRoot, stringifyExactJson, canonicalPath: (x) => x, basename, dirname, inside: within,
    process: { env: {}, stderr: { write() {} } }, console: { log() {} },
    resolveApp: () => deployApp, requireReleasePins() {}, channelOf: () => 'prod', validateChannel: (x) => x,
    channelOrigin: () => 'memory://origin', openOrigin: () => origin, nativePlatforms: () => ['ios'],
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
  return { deployCaptured: fn, capsule, deployApp };
}

test('withholding origin serving seq 1 without records 2 and 3 gets seq 4 and prints the line for changed and unchanged payloads', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-repro-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture();
    const origin = memoryOrigin();
    const base = streamPath(stream);
    const logs = [];
    const publish = (text, release, extraOpts = {}) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys, ...extraOpts }, log: (line) => logs.push(line),
      });
    };

    const r1 = await publish('v1', 'r1');
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    const r2 = await publish('v2', 'r2');
    const r3 = await publish('v3', 'r3');
    expect([r1.seq, r2.seq, r3.seq]).toEqual([1, 2, 3]);
    expect(readMark(keys, app, stream)).toBe(3);

    // Serve the genuine seq 1 head and withhold records 2 and 3.
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r2.json`);
    origin.files.delete(`${base}/releases/r3.json`);

    // 1. Dry-run classify with unchanged payload ("v1"): NOT current, plans seq 4, notes the rollback, writes nothing.
    const unchangedBundle = bundleOf('v1'), unchangedBuild = buildOf(unchangedBundle);
    const signedHead1 = JSON.parse(head1.toString('utf8'));
    signedHead1.cohort = cohortReceipt(unchangedBuild);
    signedHead1.signature = signer.sign(signedHead1);
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(signedHead1)));
    const beforeDry = snapshotTree(keys);
    const dryTable = await classify({
      app, opts: { keys, platform: ['ios'] }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry',
      bundle: unchangedBundle, compat: { ios: unchangedBuild.compat }, builds: { ios: unchangedBuild },
      platforms: ['ios'], wantOrigin: false,
    });
    const expectedLine = behindMarkNotice(stream, 1, 3, 4);
    expect(expectedLine).toBe(`${base}: the origin shows seq 1 and this machine has signed seq 3; publishing seq 4. An earlier publish did not reach the origin, or the origin is serving an old head.`);
    expect(dryTable.rows[0]).toMatchObject({ action: 'bundle', seq: 4 });
    expect(dryTable.notes).toContain(expectedLine);
    expect(renderTable(dryTable)).toContain(expectedLine);
    expect(JSON.parse(JSON.stringify(dryTable)).notes).toContain(expectedLine);
    expect(snapshotTree(keys)).toEqual(beforeDry);

    // 2. Publish unchanged payload ("v1"): NOT current, signs seq 4 and prints the line.
    logs.length = 0;
    const r4 = await publish('v1', 'r4');
    expect(r4.action).toBe('published');
    expect(r4.seq).toBe(4);
    expect((await origin.head(stream)).json.stream.seq).toBe(4);
    expect(r4.notes).toEqual([expectedLine]);
    expect(logs).toContain(expectedLine);
    expect(readMark(keys, app, stream)).toBe(4);

    // 3. Roll back again and publish a changed payload ("v5"): signs seq 5 and prints the line.
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r4.json`);
    logs.length = 0;
    const r5 = await publish('v5', 'r5');
    const expectedLine5 = `${base}: the origin shows seq 1 and this machine has signed seq 4; publishing seq 5. An earlier publish did not reach the origin, or the origin is serving an old head.`;
    expect(r5.action).toBe('published');
    expect(r5.seq).toBe(5);
    expect(r5.notes).toEqual([expectedLine5]);
    expect(logs).toContain(expectedLine5);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 600_000);

test('a publish that fails after reservation leaves the mark raised, retries skip one number, and the local lock spans signing but not origin writes', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-fail-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.fail');
    const origin = memoryOrigin();
    const lockFile = `${markPath(keys, app, stream)}.lock`;
    let lockHeldDuringOrigin = false;
    let lockHeldDuringSign = false;
    let failOn = null;

    const rawPut = origin.put.bind(origin);
    origin.put = async (path, bytes) => {
      if (lockHeld(lockFile)) lockHeldDuringOrigin = true;
      if (failOn === 'blob' && path.includes('/blobs/')) throw new Error('injected blob failure');
      if (failOn === 'record' && path.includes('/releases/')) throw new Error('injected record failure');
      return rawPut(path, bytes);
    };
    const rawHead = origin.putHead.bind(origin);
    origin.putHead = async (s, bytes) => {
      if (lockHeld(lockFile)) lockHeldDuringOrigin = true;
      if (failOn === 'head') throw new Error('injected head failure');
      return rawHead(s, bytes);
    };
    const checkedSigner = {
      keyId: signer.keyId,
      sign: (head) => {
        if (lockHeld(lockFile)) lockHeldDuringSign = true;
        if (failOn === 'sign') throw new Error('injected sign failure');
        return signer.sign(head);
      },
    };
    const publish = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer: checkedSigner, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
      });
    };

    expect((await publish('v1', 'r1')).seq).toBe(1);
    expect(readMark(keys, app, stream)).toBe(1);

    // Fail during signer.sign (after reservation): mark is already 2; retry gets 3.
    failOn = 'sign';
    await expect(publish('v2', 'r2-sign')).rejects.toThrow('injected sign failure');
    expect(readMark(keys, app, stream)).toBe(2);
    expect((await origin.head(stream)).json.stream.seq).toBe(1);
    failOn = null;
    expect((await publish('v2', 'r2-ok')).seq).toBe(3);

    // Fail during blob upload (after reservation): mark is already 4; retry skips 4 and publishes 5.
    failOn = 'blob';
    await expect(publish('v2b', 'r2b-blob')).rejects.toThrow('injected blob failure');
    expect(readMark(keys, app, stream)).toBe(4);
    expect((await origin.head(stream)).json.stream.seq).toBe(3);
    failOn = null;
    expect((await publish('v2b', 'r2b-ok')).seq).toBe(5);

    // Fail during release record write: mark is 6; retry skips 6 and publishes 7.
    failOn = 'record';
    await expect(publish('v3', 'r3-rec')).rejects.toThrow('injected record failure');
    expect(readMark(keys, app, stream)).toBe(6);
    expect((await origin.head(stream)).json.stream.seq).toBe(5);
    failOn = null;
    expect((await publish('v3', 'r3-ok')).seq).toBe(7);

    // Fail during putHead: mark is 8; retry skips 8 and publishes 9.
    failOn = 'head';
    await expect(publish('v4', 'r4-head')).rejects.toThrow('injected head failure');
    expect(readMark(keys, app, stream)).toBe(8);
    expect((await origin.head(stream)).json.stream.seq).toBe(7);
    failOn = null;
    expect((await publish('v4', 'r4-ok')).seq).toBe(9);

    // Oversized envelope refuses before raising the mark or writing any blobs.
    const writesBeforeOversized = origin.writes;
    await expectRefusalAsync(publish('v5', 'r'.repeat(70_000)), 'envelope');
    expect(readMark(keys, app, stream)).toBe(9);
    expect(origin.writes).toBe(writesBeforeOversized);

    expect(lockHeldDuringSign).toBe(true);
    expect(lockHeldDuringOrigin).toBe(false);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('--seq-above above the mark wins, below it the mark wins, and a move to an empty second origin continues above the mark with no flag', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-above-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.above');
    const originA = memoryOrigin();
    const publishTo = (origin, text, release, seqAbove) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true },
        opts: { keys, ...(seqAbove !== undefined ? { seqAbove } : {}) }, log() {},
      });
    };

    expect((await publishTo(originA, 'v1', 'r1')).seq).toBe(1);
    expect((await publishTo(originA, 'v2', 'r2')).seq).toBe(2);
    expect((await publishTo(originA, 'v3', 'r3')).seq).toBe(3);
    // --seq-above above mark (3) wins.
    expect((await publishTo(originA, 'v4', 'r4', 10)).seq).toBe(11);
    expect(readMark(keys, app, stream)).toBe(11);
    // --seq-above below mark (11) loses to the mark.
    expect((await publishTo(originA, 'v5', 'r5', 5)).seq).toBe(12);
    expect(readMark(keys, app, stream)).toBe(12);

    // Move to an empty second origin with no --seq-above flag: continues at 13.
    const originB = memoryOrigin();
    expect(await nextSeq(originB, app, stream, null, 'the head', 0, { keys })).toBe(13);
    const moved = await publishTo(originB, 'v6', 'r6');
    expect(moved.seq).toBe(13);
    expect(moved.notes).toEqual([behindMarkNotice(stream, 0, 12, 13)]);
    expect(readMark(keys, app, stream)).toBe(13);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('no mark on an existing stream prints once and records the mark; corrupt marks and unwritable directories refuse without writing to the origin', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-edge-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.edge');
    const origin = memoryOrigin();
    const base = streamPath(stream);
    const initialBundle = bundleOf('v5');
    const initialHead = streamHead({ app, bundle: initialBundle, stream, seq: 5, release: 'r5' });
    initialHead.signature = signer.sign(initialHead);
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(initialHead)));
    origin.files.set(`${base}/releases/r5.json`, Buffer.from(JSON.stringify({ envelope: initialHead })));

    const publish = (text, release, dir = keys) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: dir }, log() {},
      });
    };

    // First publish with no mark on an origin already at seq 5 publishes seq 6, writes mark, prints once.
    const first = await publish('v6', 'r6');
    expect(first.seq).toBe(6);
    expect(readMark(keys, app, stream)).toBe(6);
    expect(first.notes).toHaveLength(1);
    expect(first.notes[0]).toContain('no record of signing this stream');

    // Second publish with mark present emits no notice.
    const second = await publish('v7', 'r7');
    expect(second.seq).toBe(7);
    expect(second.notes).toBeUndefined();

    // Mark below origin (simulating another machine advancing origin to 9): one-sidedness holds.
    const head9 = streamHead({ app, bundle: bundleOf('v9'), stream, seq: 9, release: 'r9' });
    head9.signature = signer.sign(head9);
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(head9)));
    expect((await publish('v9', 'r9-same')).action).toBe('current');
    const r10 = await publish('v10', 'r10');
    expect(r10.seq).toBe(10);
    expect(r10.notes).toBeUndefined();
    expect(readMark(keys, app, stream)).toBe(10);

    // Corrupt marks refuse with Refusal by path and write nothing to the origin.
    const file = markPath(keys, app, stream);
    for (const bad of ['', '\n', 'abc', '-1', '3.5', '01', ' 4', '9007199254740992', '1'.repeat(80)]) {
      writeFileSync(file, bad);
      const writesBefore = origin.writes;
      expectRefusal(() => readMark(keys, app, stream), file);
      await expectRefusalAsync(nextSeq(origin, app, stream, null, 'the head', 0, { keys }), file);
      await expectRefusalAsync(publish('corrupt', `r-corrupt-${writesBefore}`), file);
      expect(origin.writes).toBe(writesBefore);
    }
    // Mark at MAX_SAFE_INTEGER refuses safely without writing to origin.
    writeFileSync(file, `${Number.MAX_SAFE_INTEGER}\n`);
    const writesAtMax = origin.writes;
    await expectRefusalAsync(publish('max', 'r-max'), 'largest exact JavaScript seq');
    expect(origin.writes).toBe(writesAtMax);

    // Directory, symlink, and FIFO at mark or lock path refuse immediately by path without writing to origin.
    rmSync(file);
    mkdirSync(file);
    const writesDir = origin.writes;
    await expectRefusalAsync(publish('dir', 'r-dir'), file);
    expect(origin.writes).toBe(writesDir);
    rmSync(file, { recursive: true });
    symlinkSync('/etc/hosts', file);
    await expectRefusalAsync(publish('link', 'r-link'), file);
    expect(origin.writes).toBe(writesDir);
    rmSync(file);
    if (process.platform !== 'win32') {
      expect(spawnSync('mkfifo', [file]).status).toBe(0);
      expectRefusal(() => readMark(keys, app, stream), file);
      await expectRefusalAsync(publish('fifo', 'r-fifo'), file);
      expect(origin.writes).toBe(writesDir);
      rmSync(file);
      const lockFile = `${file}.lock`;
      rmSync(lockFile, { force: true });
      expect(spawnSync('mkfifo', [lockFile]).status).toBe(0);
      await expectRefusalAsync(verifyMarksWritable(keys, app, [stream]), lockFile);
      await expectRefusalAsync(publish('lock-fifo', 'r-lock-fifo'), lockFile);
      expect(origin.writes).toBe(writesDir);
      rmSync(lockFile);
    }

    // Filesystem read OS error (e.g. EIO/EBUSY) wraps as Refusal naming the mark path on every platform.
    writeFileSync(file, '10\n');
    const fsModuleUrl = pathToFileURL(resolve(import.meta.dir, 'filesystem.mjs')).href;
    const eioScript = `
      import { mock } from 'bun:test';
      const origFs = await import(${JSON.stringify(fsModuleUrl)});
      const realFilesystem = origFs.filesystem;
      mock.module(${JSON.stringify(fsModuleUrl)}, () => ({
        ...origFs,
        filesystem(input) {
          if (input.op === 'get') throw Object.assign(new Error('input/output error'), { code: 'EIO' });
          return realFilesystem(input);
        },
      }));
      const { readMark } = await import(${JSON.stringify(pathToFileURL(resolve(import.meta.dir, 'deploy-marks.mjs')).href)});
      const { Refusal } = await import(${JSON.stringify(pathToFileURL(resolve(import.meta.dir, 'deploy-signing.mjs')).href)});
      try { readMark(${JSON.stringify(keys)}, ${JSON.stringify(app.id)}, ${JSON.stringify(stream)}); process.exit(2); }
      catch (e) { console.log(JSON.stringify({ refusal: e instanceof Refusal, message: e.message })); }
    `;
    const eioProc = Bun.spawnSync([process.execPath, '--eval', eioScript], { stdout: 'pipe', stderr: 'pipe' });
    expect(eioProc.exitCode, eioProc.stderr.toString()).toBe(0);
    const eioOut = JSON.parse(eioProc.stdout.toString());
    expect(eioOut.refusal).toBe(true);
    expect(eioOut.message).toContain(file);
    expect(eioOut.message).toContain('EIO');

    // Unwritable directory (blocking regular file at <keys>/floors): both verifyMarksWritable and publish refuse with Refusal.
    const blockedKeys = mkdtempSync(join(tmpdir(), 'exact-marks-blocked-'));
    try {
      writeFileSync(join(blockedKeys, 'floors'), 'not a directory');
      const blockedFile = markPath(blockedKeys, app, stream);
      const before = origin.writes;
      await expectRefusalAsync(verifyMarksWritable(blockedKeys, app, [stream]), blockedFile);
      await expectRefusalAsync(reserveMark(blockedKeys, app, stream, { originSeq: 0 }), blockedFile);
      await expectRefusalAsync(publish('blocked', 'r-blocked', blockedKeys), blockedFile);
      expect(origin.writes).toBe(before);
    } finally { rmSync(blockedKeys, { recursive: true, force: true }); }

    // Unwritable, unsearchable (0o000), and unsyncable-ancestor (0o111) directories refuse with Refusal and zero origin writes.
    if (process.platform !== 'win32' && process.getuid?.() !== 0) {
      const roKeys = mkdtempSync(join(tmpdir(), 'exact-marks-ro-'));
      try {
        const roFile = markPath(roKeys, app, stream);
        chmodSync(roKeys, 0o000);
        await expectRefusalAsync(verifyMarksWritable(roKeys, app, [stream]), roFile);
        await expectRefusalAsync(reserveMark(roKeys, app, stream, { originSeq: 0 }), roFile);

        chmodSync(roKeys, 0o555);
        const before = origin.writes;
        await expectRefusalAsync(verifyMarksWritable(roKeys, app, [stream]), roFile);
        await expectRefusalAsync(publish('ro', 'r-ro', roKeys), roFile);
        expect(origin.writes).toBe(before);

        // Existing valid mark inside a 0o555 or 0o000 stream directory: refuse with Refusal without writing.
        chmodSync(roKeys, 0o700);
        mkdirSync(dirname(roFile), { recursive: true });
        writeFileSync(roFile, '10\n');
        chmodSync(dirname(roFile), 0o000);
        await expectRefusalAsync(verifyMarksWritable(roKeys, app, [stream]), roFile);
        await expectRefusalAsync(reserveMark(roKeys, app, stream, { originSeq: 10 }), roFile);
        chmodSync(dirname(roFile), 0o555);
        expect(readMark(roKeys, app, stream)).toBe(10);
        await expectRefusalAsync(publish('ro-existing', 'r-ro-existing', roKeys), roFile);
        expect(origin.writes).toBe(before);

        // Ancestor directories (keys, floors, app) must be fsynced before signing.
        chmodSync(dirname(roFile), 0o700);
        for (const ancestor of [roKeys, join(roKeys, 'floors'), join(roKeys, 'floors', app.id)]) {
          let signed = false;
          chmodSync(ancestor, 0o111);
          try {
            await expectRefusalAsync(verifyMarksWritable(roKeys, app, [stream]), roFile);
            await expectRefusalAsync(reserveMark(roKeys, app, stream, { originSeq: 10 }, () => { signed = true; }), roFile);
            expect(signed).toBe(false);
          } finally { chmodSync(ancestor, 0o700); }
        }
      } finally {
        try { chmodSync(roKeys, 0o700); } catch {}
        try { chmodSync(join(roKeys, 'floors'), 0o700); } catch {}
        try { chmodSync(join(roKeys, 'floors', app.id), 0o700); } catch {}
        try { chmodSync(dirname(markPath(roKeys, app, stream)), 0o700); } catch {}
        rmSync(roKeys, { recursive: true, force: true });
      }
    }
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('first push finding an authenticated current head records the mark once and blocks a later rollback', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-current-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.current');
    const origin = memoryOrigin();
    const base = streamPath(stream);
    const head1 = streamHead({ app, bundle: bundleOf('v1'), stream, seq: 1, release: 'r1' });
    head1.signature = signer.sign(head1);
    const head3 = streamHead({ app, bundle: bundleOf('v3'), stream, seq: 3, release: 'r3' });
    head3.signature = signer.sign(head3);
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(head3)));
    origin.files.set(`${base}/releases/r3.json`, Buffer.from(JSON.stringify({ envelope: head3 })));

    const logs = [];
    const publish = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log: (line) => logs.push(line),
      });
    };

    // First push finds unchanged authenticated head at seq 3: initializes mark and emits first-use notice once.
    const first = await publish('v3', 'r3-check');
    expect(first.action).toBe('current');
    expect(first.seq).toBe(3);
    expect(readMark(keys, app, stream)).toBe(3);
    expect(first.notes).toHaveLength(1);
    expect(first.notes[0]).toContain('no record of signing this stream');
    expect(first.notes[0]).toContain('recording seq 3');
    expect(logs).toContain(first.notes[0]);

    // Second unchanged push emits no notice.
    logs.length = 0;
    const again = await publish('v3', 'r3-check2');
    expect(again.action).toBe('current');
    expect(again.notes).toBeUndefined();
    expect(logs).toEqual([]);

    // Later rollback to seq 1 (records 2 and 3 dropped) now publishes seq 4, never 2.
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(head1)));
    origin.files.delete(`${base}/releases/r3.json`);
    const afterRollback = await publish('v4', 'r4');
    expect(afterRollback.action).toBe('published');
    expect(afterRollback.seq).toBe(4);
    expect(afterRollback.notes).toEqual([behindMarkNotice(stream, 1, 3, 4)]);
    expect(readMark(keys, app, stream)).toBe(4);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
});

function lineReader(stream) {
  const reader = stream.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  const queued = [];
  return {
    async next(timeoutMs = 15000) {
      while (!queued.length) {
        let timer;
        const chunk = await Promise.race([
          reader.read(),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error('timed out waiting for worker event')), timeoutMs);
          }),
        ]).finally(() => clearTimeout(timer));
        if (chunk.done) {
          if (buffer) { queued.push(buffer); buffer = ''; break; }
          throw new Error('worker closed stdout unexpectedly');
        }
        buffer += decoder.decode(chunk.value, { stream: true });
        for (let i = buffer.indexOf('\n'); i !== -1; i = buffer.indexOf('\n')) {
          queued.push(buffer.slice(0, i));
          buffer = buffer.slice(i + 1);
        }
      }
      return queued.shift();
    },
  };
}

test('two concurrent publishers across processes and in one process always get distinct sequences in signing order', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-race-'));
  const procs = [];
  try {
    const { privateKey, app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.race');
    const signedLog = join(keys, 'signed.log');
    const lockFile = `${markPath(keys, app, stream)}.lock`;
    const publisherModule = pathToFileURL(resolve(import.meta.dir, 'publisher.mjs')).href;
    const signingModule = pathToFileURL(resolve(import.meta.dir, 'deploy-signing.mjs')).href;
    const lockModule = pathToFileURL(resolve(import.meta.dir, '../host/web/build-lock.mjs')).href;
    const keyPem = privateKey.export({ type: 'pkcs8', format: 'pem' });
    const worker = `
      import { appendFileSync, readSync, writeSync } from 'node:fs';
      import { createHash, createPrivateKey, sign as cryptoSign } from 'node:crypto';
      import { publishStream } from ${JSON.stringify(publisherModule)};
      import { canonicalBytes } from ${JSON.stringify(signingModule)};
      import { lockHeld } from ${JSON.stringify(lockModule)};
      const privateKey = createPrivateKey(${JSON.stringify(keyPem)});
      const app = ${JSON.stringify({ id: app.id, displayName: app.displayName, manifest: app.manifest })};
      const row = ${JSON.stringify(row)};
      const compat = ${JSON.stringify(buildOf(bundleOf('v1')).compat)};
      const keys = ${JSON.stringify(keys)};
      const signedLog = ${JSON.stringify(signedLog)};
      const lockFile = ${JSON.stringify(lockFile)};
      const byte = Buffer.alloc(1);
      function readLine() {
        let line = '';
        while (true) {
          const n = readSync(0, byte, 0, 1, null);
          if (n <= 0) return null;
          const ch = byte.toString('utf8', 0, n);
          if (ch === '\\n') return line;
          line += ch;
        }
      }
      const send = (msg) => writeSync(1, msg + '\\n');
      let seqRun = 0;
      async function runOne(pause) {
        const id = ++seqRun;
        const files = new Map();
        let pausedBeforeReserve = false;
        const origin = {
          kind: 'memory', writable: true, describe: () => 'memory://race',
          get: async (p) => files.get(p) ?? null,
          list: async () => {
            if (pause && !pausedBeforeReserve) {
              pausedBeforeReserve = true;
              send('AT_RESERVE');
              const go = readLine();
              if (go === 'CONTEND') {
                if (!lockHeld(lockFile)) throw new Error('expected peer to hold mark lock before contending');
                send('CONTENDING');
              } else if (go !== 'PROCEED') {
                throw new Error('unexpected reserve command: ' + go);
              }
            }
            return [];
          },
          head: async () => null,
          withLock: async (_s, fn) => fn(),
          put: async (p, b) => {
            files.set(p, Buffer.from(b));
            return 'written';
          },
          putHead: async () => {},
        };
        const signer = {
          keyId: 'test',
          sign(head) {
            appendFileSync(signedLog, 'START ' + head.stream.seq + '\\n');
            if (pause) {
              send('IN_SIGN ' + head.stream.seq);
              const rel = readLine();
              if (rel !== 'RELEASE') throw new Error('unexpected sign command: ' + rel);
            }
            appendFileSync(signedLog, 'END ' + head.stream.seq + '\\n');
            return { keyId: 'test', ed25519: cryptoSign(null, canonicalBytes(head), privateKey).toString('base64') };
          },
        };
        const bytes = Buffer.from(process.pid + '-' + id);
        const sha = createHash('sha256').update(bytes).digest('hex');
        const bundle = { plan: { bytes, sha256: sha, formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
        return publishStream({
          origin, row, bundle, compat, app, signer, release: 'r-' + process.pid + '-' + id,
          snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
        });
      }
      send('READY');
      while (true) {
        const cmd = readLine();
        if (!cmd || cmd === 'EXIT') break;
        if (cmd === 'HOLD') {
          const res = await runOne(true);
          send('DONE ' + res.seq);
        } else if (cmd === 'BURST') {
          const out = [];
          for (let i = 0; i < 10; i++) out.push((await runOne(false)).seq);
          send('BURST_DONE ' + JSON.stringify(out));
        }
      }
    `;
    const spawnWorker = () => {
      const p = Bun.spawn([process.execPath, '--eval', worker], { stdin: 'pipe', stdout: 'pipe', stderr: 'pipe' });
      procs.push(p);
      return { proc: p, out: lineReader(p.stdout), send: (line) => { p.stdin.write(`${line}\n`); p.stdin.flush(); } };
    };
    const w1 = spawnWorker(), w2 = spawnWorker();
    expect(await Promise.all([w1.out.next(), w2.out.next()])).toEqual(['READY', 'READY']);

    // Event-driven contention handshake: holder pauses inside signer.sign holding the OS lock,
    // contender confirms lockHeld === true and enters reserveMark, then holder releases on event.
    const handshakeSeqs = [];
    for (const [holder, contender, firstSeq, secondSeq] of [[w1, w2, 1, 2], [w2, w1, 3, 4]]) {
      holder.send('HOLD');
      contender.send('HOLD');
      expect(await Promise.all([holder.out.next(), contender.out.next()])).toEqual(['AT_RESERVE', 'AT_RESERVE']);
      holder.send('PROCEED');
      expect(await holder.out.next()).toBe(`IN_SIGN ${firstSeq}`);
      expect(lockHeld(lockFile)).toBe(true);
      contender.send('CONTEND');
      expect(await contender.out.next()).toBe('CONTENDING');
      holder.send('RELEASE');
      const [holderDone, contenderSign] = await Promise.all([holder.out.next(), contender.out.next()]);
      expect(holderDone).toBe(`DONE ${firstSeq}`);
      expect(contenderSign).toBe(`IN_SIGN ${secondSeq}`);
      expect(lockHeld(lockFile)).toBe(true);
      contender.send('RELEASE');
      expect(await contender.out.next()).toBe(`DONE ${secondSeq}`);
      handshakeSeqs.push(firstSeq, secondSeq);
    }

    // Synchronized simultaneous burst from a barrier (no sleeps).
    w1.send('BURST');
    w2.send('BURST');
    const [b1, b2] = await Promise.all([w1.out.next(), w2.out.next()]);
    w1.send('EXIT');
    w2.send('EXIT');
    const [err1, err2, code1, code2] = await Promise.all([
      new Response(w1.proc.stderr).text(), new Response(w2.proc.stderr).text(),
      w1.proc.exited, w2.proc.exited,
    ]);
    expect(code1, err1).toBe(0);
    expect(code2, err2).toBe(0);

    const expected24 = Array.from({ length: 24 }, (_, i) => i + 1);
    const burst = [...JSON.parse(b1.slice('BURST_DONE '.length)), ...JSON.parse(b2.slice('BURST_DONE '.length))];
    expect([...handshakeSeqs, ...burst].sort((a, b) => a - b)).toEqual(expected24);
    const expectedLog = expected24.flatMap((n) => [`START ${n}`, `END ${n}`]);
    expect(readFileSync(signedLog, 'utf8').trim().split('\n')).toEqual(expectedLog);
    expect(readMark(keys, app, stream)).toBe(24);

    // Also two concurrent publishStream calls on an unlocked origin in one process.
    const origin = memoryOrigin();
    const publish = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
      });
    };
    const [a, b] = await Promise.all([publish('pa', 'ra'), publish('pb', 'rb')]);
    expect([a.seq, b.seq].sort((x, y) => x - y)).toEqual([25, 26]);
    expect(readMark(keys, app, stream)).toBe(26);
  } finally {
    for (const p of procs) try { p.kill(); } catch {}
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('a dry run leaves an empty or populated keys directory byte-identical', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-dry-'));
  try {
    const { app, stream, bundleOf, buildOf } = makeFixture('com.exact.dry');
    const origin = memoryOrigin();
    const bundle = bundleOf('v1'), build = buildOf(bundle);

    expect(snapshotTree(keys)).toEqual([]);
    expect(await nextSeq(origin, app, stream, null, 'the head', 0, { keys })).toBe(1);
    await classify({
      app, opts: { keys, platform: ['ios'] }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry1',
      bundle, compat: { ios: build.compat }, builds: { ios: build }, platforms: ['ios'], wantOrigin: false,
    });
    expect(snapshotTree(keys)).toEqual([]);

    // Populate a mark file and verify a dry run leaves every file and byte unchanged.
    const file = markPath(keys, app, stream);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, '4\n');
    const before = snapshotTree(keys);
    const table = await classify({
      app, opts: { keys, platform: ['ios'] }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry2',
      bundle, compat: { ios: build.compat }, builds: { ios: build }, platforms: ['ios'], wantOrigin: false,
    });
    expect(table.rows[0].seq).toBe(5);
    expect(snapshotTree(keys)).toEqual(before);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
});

test('loadSigner, push.mjs and deployCaptured --json enforce the mark and emit the notices', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-e2e-'));
  const keys = join(root, 'keys');
  mkdirSync(keys);
  try {
    const { privateKey, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.e2e');
    app.dir = root;
    app.workspace = root;
    app.target = root;
    app.manifest.host = { ios: {} };
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    const realSigner = loadSigner(app, keys);
    const origin = memoryOrigin();
    const base = streamPath(stream);

    // 1. publishStream derives keysDir from realSigner.path even when opts.keys is omitted.
    const publishWithSigner = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer: realSigner, release, build,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: {}, log() {},
      });
    };
    expect((await publishWithSigner('v1', 'r1')).seq).toBe(1);
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    expect((await publishWithSigner('v2', 'r2')).seq).toBe(2);
    expect((await publishWithSigner('v3', 'r3')).seq).toBe(3);
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r2.json`);
    origin.files.delete(`${base}/releases/r3.json`);

    // 2. Run push.mjs's pusher with the real publishStream and observe printed seq 4 + rollback line.
    const pushLogs = [];
    let currentBundle = bundleOf('v4'), currentBuild = buildOf(currentBundle);
    const pusherFn = makePusher({
      app, origin, keys, logs: pushLogs, release: 'r-push4',
      streamCandidates: async () => [{ row: { ...row, receipt: cohortReceipt(currentBuild) }, bundle: currentBundle, compat: currentBuild.compat, build: currentBuild, superseded: [], nativeData: [] }],
      streams: async () => [{ stream, head: (await origin.head(stream)).json, cohort: cohortReceipt(currentBuild), platform: 'ios' }],
      readBuilds: () => [currentBuild],
    });
    expect(await pusherFn({ _: ['marks'], origin: 'memory://origin' })).toBe(0);
    expect((await origin.head(stream)).json.stream.seq).toBe(4);
    expect(readMark(keys, app, stream)).toBe(4);
    expect(pushLogs.some((line) => line.includes(behindMarkNotice(stream, 1, 3, 4)))).toBe(true);

    // 3. Run deploy.mjs's deployCaptured with --yes --json against a rolled-back head,
    // simulating another publisher reserving seq 5 between classify and publishStream:
    // JSON must report only the actual reservation notice (seq 6), never the stale prediction (seq 5).
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/p-push4.json`);
    const deployOutput = [], deployStderr = [];
    let raceOnce = true;
    const { deployCaptured, capsule } = makeDeployCaptured(root, app, origin, {
      process: { env: {}, stderr: { write: (text) => deployStderr.push(text) } },
      console: { log: (text) => deployOutput.push(text) },
      readBundle: () => currentBundle,
      readBuilds: () => [{ ...currentBuild, compat: { ...currentBuild.compat, inputs: { ...currentBuild.compat.inputs, platform: 'web' } } }],
      buildFor: () => currentBuild,
      streamCandidates: async () => [{ row: { ...row, receipt: cohortReceipt(currentBuild) }, build: currentBuild, bundle: currentBundle }],
      publishStream: async (args) => {
        if (raceOnce) { raceOnce = false; await reserveMark(keys, app, stream, { originSeq: 1 }); }
        return publishStream(args);
      },
    });
    expect(await deployCaptured({ _: ['marks'], platform: ['ios'], keys, json: true, yes: true }, capsule('r-deploy6'))).toBe(0);
    const outcome = JSON.parse(deployOutput.at(-1));
    const expectedLine6 = behindMarkNotice(stream, 1, 5, 6);
    expect(outcome.failed).toEqual([]);
    expect(outcome.published[0]).toMatchObject({ action: 'published', seq: 6, notes: [expectedLine6] });
    expect(outcome.notes.filter((n) => n.includes('the origin shows seq 1'))).toEqual([expectedLine6]);
    expect(readMark(keys, app, stream)).toBe(6);

    // Plain --yes deploy also emits the rollback notice once (at reservation, not duplicated by classify).
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r-deploy6.json`);
    deployOutput.length = 0;
    deployStderr.length = 0;
    expect(await deployCaptured({ _: ['marks'], platform: ['ios'], keys, json: false, yes: true }, capsule('r-deploy7'))).toBe(0);
    const expectedLine7 = behindMarkNotice(stream, 1, 6, 7);
    const plainLines = [...deployOutput, ...deployStderr].join('\n').split('\n').filter((l) => l.includes('the origin shows seq 1'));
    expect(plainLines).toEqual([expectedLine7]);
    expect(readMark(keys, app, stream)).toBe(7);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('publishStream, classify, and nextSeq never bypass EXACT_SIGNING_KEY_DIR when opts.keys and signer.path are absent', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-env-'));
  const previous = process.env.EXACT_SIGNING_KEY_DIR;
  try {
    process.env.EXACT_SIGNING_KEY_DIR = keys;
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.env');
    expect(signer.path).toBeUndefined();
    const origin = memoryOrigin();
    const base = streamPath(stream);
    const publish = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: {}, log() {},
      });
    };
    expect((await publish('v1', 'r1')).seq).toBe(1);
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    expect((await publish('v2', 'r2')).seq).toBe(2);
    expect(readMark(null, app, stream)).toBe(2);

    // Roll back to seq 1: classify, nextSeq, and publishStream with opts: {} all enforce the mark from EXACT_SIGNING_KEY_DIR.
    const unchanged = bundleOf('v1'), build = buildOf(unchanged);
    const rolledHead = JSON.parse(head1.toString('utf8'));
    rolledHead.cohort = cohortReceipt(build);
    rolledHead.signature = signer.sign(rolledHead);
    origin.files.set(`${base}/exact.json`, Buffer.from(JSON.stringify(rolledHead)));
    origin.files.delete(`${base}/releases/r2.json`);

    expect(await nextSeq(origin, app, stream, null, 'the head')).toBe(3);
    const table = await classify({
      app, opts: { platform: ['ios'] }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry',
      bundle: unchanged, compat: { ios: build.compat }, builds: { ios: build }, platforms: ['ios'], wantOrigin: false,
    });
    expect(table.rows[0]).toMatchObject({ action: 'bundle', seq: 3 });
    const published = await publish('v1', 'r3');
    expect(published).toMatchObject({ action: 'published', seq: 3 });
    expect(readMark(keys, app, stream)).toBe(3);

    // Empty explicit keys or EXACT_SIGNING_KEY_DIR refuses instead of resolving cwd.
    expectRefusal(() => resolveKeysDir(''), 'nonempty path');
    expectRefusal(() => resolveKeysDir(null, null, { EXACT_SIGNING_KEY_DIR: '' }), 'EXACT_SIGNING_KEY_DIR');
  } finally {
    if (previous === undefined) delete process.env.EXACT_SIGNING_KEY_DIR; else process.env.EXACT_SIGNING_KEY_DIR = previous;
    rmSync(keys, { recursive: true, force: true });
  }
});

test('case-distinct channels, app ids, reserved names, and dotted compatibility ids never collide on case-insensitive volumes', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-case-'));
  try {
    const { app, signer, stream, bundleOf, buildOf } = makeFixture('com.exact.case');
    const compat = stream.compatibilityId;
    const channels = ['prod', 'Prod', 'PROD', '%50rod', 'prod.', 'con', 'CON', 'aux.1', 'A'.repeat(100), 'a'.repeat(200)];
    const folded = new Set(channels.map((channel) => markPath(keys, app, { channel, compatibilityId: compat }).toLowerCase()));
    expect(folded.size).toBe(channels.length);

    const appPaths = ['com.exact.app', 'com.exact.App', 'com.exact.APP'].map((id) => markPath(keys, id, { channel: 'prod', compatibilityId: compat }).toLowerCase());
    expect(new Set(appPaths).size).toBe(3);

    const compatPlain = markPath(keys, app, { channel: 'prod', compatibilityId: 'abc' });
    const compatLockName = markPath(keys, app, { channel: 'prod', compatibilityId: 'abc.lock' });
    expect(compatLockName.toLowerCase()).not.toBe(`${compatPlain}.lock`.toLowerCase());

    // Publishing prod through seq 3 leaves fresh Prod starting at seq 1 with no false rollback notice.
    const origin = memoryOrigin();
    const publishOn = (channel, text, release) => {
      const stream = { channel, compatibilityId: compat };
      const row = { kind: 'stream', platform: 'ios', ...stream, action: 'bundle', changes: [] };
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
      });
    };
    expect((await publishOn('prod', 'v1', 'r1')).seq).toBe(1);
    expect((await publishOn('prod', 'v2', 'r2')).seq).toBe(2);
    expect((await publishOn('prod', 'v3', 'r3')).seq).toBe(3);

    const freshUpper = await publishOn('Prod', 'u1', 'u1');
    expect(freshUpper.seq).toBe(1);
    expect(freshUpper.notes).toBeUndefined();
    expect(readMark(keys, app, { channel: 'prod', compatibilityId: compat })).toBe(3);
    expect(readMark(keys, app, { channel: 'Prod', compatibilityId: compat })).toBe(1);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
});

test('symlinked descendants under keysDir refuse on read and write while a symlinked keysDir itself works', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-links-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.links');
    const origin = memoryOrigin();
    const cache = join(root, 'cache');
    mkdirSync(cache);
    const bundle = bundleOf('v1'), build = buildOf(bundle);

    // Test symlinks at floors/, floors/<app>, and floors/<app>/<channel> (both live target and dangling).
    const cases = [
      ['floors', []],
      ['app', ['floors']],
      ['channel', ['floors', app.id]],
    ];
    for (const [label, parents] of cases) {
      for (const dangling of [false, true]) {
        const keys = join(root, `keys-${label}-${dangling}`);
        mkdirSync(join(keys, ...parents), { recursive: true });
        const linkName = label === 'floors' ? 'floors' : label === 'app' ? app.id : stream.channel;
        const linkPath = join(keys, ...parents, linkName);
        const target = dangling ? join(root, `missing-${label}`) : join(cache, `${label}-${dangling}`);
        if (!dangling) mkdirSync(target);
        symlinkSync(target, linkPath);

        const writesBefore = origin.writes;
        expectRefusal(() => readMark(keys, app, stream), 'symlink');
        await expectRefusalAsync(verifyMarksWritable(keys, app, [stream]), 'symlink');
        let signed = false;
        await expectRefusalAsync(reserveMark(keys, app, stream, { originSeq: 0 }, () => { signed = true; }), 'symlink');
        expect(signed).toBe(false);
        await expectRefusalAsync(publishStream({
          origin, row, bundle, compat: build.compat, app, signer, release: `r-${label}-${dangling}`,
          snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
        }), 'symlink');
        await expectRefusalAsync(classify({
          app, opts: { keys, platform: ['ios'] }, origin, channel: stream.channel,
          snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry',
          bundle, compat: { ios: build.compat }, builds: { ios: build }, platforms: ['ios'], wantOrigin: false,
        }), 'symlink');
        expect(origin.writes).toBe(writesBefore);
        if (!dangling) expect(readdirSync(target)).toEqual([]);
      }
    }

    // A symlinked keysDir itself with real descendants is permitted.
    const realKeys = join(root, 'real-keys');
    const linkedKeys = join(root, 'linked-keys');
    mkdirSync(realKeys);
    symlinkSync(realKeys, linkedKeys);
    const res = await publishStream({
      origin, row, bundle, compat: build.compat, app, signer, release: 'r-linked-root',
      snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: linkedKeys }, log() {},
    });
    expect(res.seq).toBe(1);
    expect(readMark(linkedKeys, app, stream)).toBe(1);
    expect(readMark(realKeys, app, stream)).toBe(1);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('verifyMarksWritable replaces an existing mark without advancing it and refuses sticky-dir EPERM before uploading blobs', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-replace-'));
  try {
    const { app, stream, buildOf, bundleOf } = makeFixture('com.exact.replace');
    const file = markPath(keys, app, stream);

    // Without an existing mark, verifyMarksWritable keeps the mark file absent so first-use notices and receipt repairs stay intact.
    await verifyMarksWritable(keys, app, [stream]);
    expect(existsSync(file)).toBe(false);
    expect(readMark(keys, app, stream)).toBeNull();

    // With an existing mark, verifyMarksWritable atomically replaces the actual file (new inode) while preserving seq 7.
    writeFileSync(file, '7\n');
    const beforeIno = lstatSync(file).ino;
    await verifyMarksWritable(keys, app, [stream]);
    expect(readMark(keys, app, stream)).toBe(7);
    expect(lstatSync(file).ino).not.toBe(beforeIno);

    // Simulate a sticky directory where temp/probe writes work but replacing the existing mark fails with EPERM.
    const fsModuleUrl = pathToFileURL(resolve(import.meta.dir, 'filesystem.mjs')).href;
    const relTarget = relative(keys, file).replaceAll('\\', '/');
    const epermScript = `
      import { mock } from 'bun:test';
      const origFs = await import(${JSON.stringify(fsModuleUrl)});
      const realFilesystem = origFs.filesystem;
      const target = ${JSON.stringify(relTarget)};
      mock.module(${JSON.stringify(fsModuleUrl)}, () => ({
        ...origFs,
        filesystem(input) {
          if (input.op === 'put' && input.path === target) throw Object.assign(new Error('operation not permitted'), { code: 'EPERM' });
          return realFilesystem(input);
        },
      }));
      const { verifyMarksWritable } = await import(${JSON.stringify(pathToFileURL(resolve(import.meta.dir, 'deploy-marks.mjs')).href)});
      const { publishStream } = await import(${JSON.stringify(pathToFileURL(resolve(import.meta.dir, 'publisher.mjs')).href)});
      const { Refusal } = await import(${JSON.stringify(pathToFileURL(resolve(import.meta.dir, 'deploy-signing.mjs')).href)});
      let checkErr = null;
      try { await verifyMarksWritable(${JSON.stringify(keys)}, ${JSON.stringify(app.id)}, [${JSON.stringify(stream)}]); }
      catch (e) { checkErr = { refusal: e instanceof Refusal, message: e.message }; }
      let writes = 0;
      const origin = {
        kind: 'memory', writable: true, describe: () => 'memory://sticky',
        get: async () => null, list: async () => [], head: async () => null,
        withLock: async (_s, fn) => fn(),
        put: async () => { writes++; return 'written'; },
        putHead: async () => { writes++; },
      };
      const bytes = Buffer.from('plan');
      const bundle = { plan: { bytes, sha256: '0'.repeat(64), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
      const row = { kind: 'stream', platform: 'ios', ...${JSON.stringify(stream)}, action: 'bundle', changes: [] };
      const signer = { keyId: 'test', sign: () => ({ keyId: 'test', ed25519: Buffer.alloc(64).toString('base64') }) };
      let pubErr = null;
      try {
        await publishStream({
          origin, row, bundle, compat: ${JSON.stringify(buildOf(bundleOf('plan')).compat)},
          app: { id: ${JSON.stringify(app.id)}, displayName: 'Replace', manifest: ${JSON.stringify(app.manifest)} },
          signer, release: 'r-sticky', snapshot: { commit: '0'.repeat(40), dirty: true },
          opts: { keys: ${JSON.stringify(keys)} }, log() {},
        });
      } catch (e) { pubErr = { refusal: e instanceof Refusal, message: e.message }; }
      console.log(JSON.stringify({ checkErr, pubErr, writes }));
    `;
    const proc = Bun.spawnSync([process.execPath, '--eval', epermScript], { stdout: 'pipe', stderr: 'pipe' });
    expect(proc.exitCode, proc.stderr.toString()).toBe(0);
    const out = JSON.parse(proc.stdout.toString());
    expect(out.checkErr?.refusal, JSON.stringify(out)).toBe(true);
    expect(out.checkErr?.message, JSON.stringify(out)).toContain(file);
    expect(out.checkErr?.message, JSON.stringify(out)).toContain('EPERM');
    expect(out.pubErr?.refusal, JSON.stringify(out)).toBe(true);
    expect(out.pubErr?.message, JSON.stringify(out)).toContain(file);
    expect(out.pubErr?.message, JSON.stringify(out)).toContain('EPERM');
    expect(out.writes).toBe(0);
    expect(readMark(keys, app, stream)).toBe(7);
    expect(readdirSync(dirname(file)).filter((n) => n.startsWith('.tmp-') || n.endsWith('.tmp') || n.endsWith('.probe'))).toEqual([]);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
});

test('push and deploy --yes validate all selected stream marks before the first origin or web-root write', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-preflight-'));
  const keys = join(root, 'keys');
  mkdirSync(keys);
  try {
    const { privateKey, app, stream: streamA, bundleOf, buildOf, compatDigest } = makeFixture('com.exact.preflight');
    app.dir = root;
    app.workspace = root;
    app.target = root;
    app.manifest.host = { ios: {}, macos: {} };
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });

    const bundle = bundleOf('v1');
    const buildA = buildOf(bundle);
    const inputsB = { ...buildA.compat.inputs, platform: 'macos' };
    const streamB = { channel: 'prod', compatibilityId: compatDigest(inputsB) };
    const rowA = { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle', changes: [] };
    const rowB = { kind: 'stream', platform: 'macos', ...streamB, action: 'bundle', changes: [] };
    const buildB = { ...buildOf(bundle), compat: { ...buildA.compat, id: streamB.compatibilityId, inputs: inputsB } };

    // 1. push.mjs: corrupt mark on second stream refuses before first stream publishes or writes anything.
    const badFileB = markPath(keys, app, streamB);
    mkdirSync(dirname(badFileB), { recursive: true });
    writeFileSync(badFileB, 'corrupt\n');

    const pushOrigin = memoryOrigin();
    let headB = null, bundleB = bundle;
    const pusherFn = makePusher({
      app, origin: pushOrigin, keys, release: 'r-preflight',
      streamCandidates: async () => [
        { row: { ...rowA, receipt: cohortReceipt(buildA) }, bundle, compat: buildA.compat, build: buildA, superseded: [], nativeData: [] },
        { row: { ...rowB, receipt: cohortReceipt(buildB) }, bundle: bundleB, compat: buildB.compat, build: buildB, superseded: [], nativeData: [] },
      ],
      streams: async () => [
        { stream: streamA, head: null, cohort: cohortReceipt(buildA), platform: 'ios' },
        { stream: streamB, head: headB, cohort: cohortReceipt(buildB), platform: 'macos' },
      ],
      readBuilds: () => [buildA, buildB],
    });
    await expectRefusalAsync(pusherFn({ _: ['marks'], origin: 'memory://origin' }), badFileB);
    expect(pushOrigin.writes).toBe(0);
    expect(existsSync(markPath(keys, app, streamA))).toBe(false);
    expect(existsSync(`${markPath(keys, app, streamA)}.lock`)).toBe(false);

    // 1b. push.mjs: exhausted mark on second stream refuses before first stream publishes,
    // both when stream B needs a new head and when stream B is unchanged behind its mark,
    // while an already-current head at Number.MAX_SAFE_INTEGER still succeeds.
    const signer = loadSigner(app, keys);
    writeFileSync(badFileB, `${Number.MAX_SAFE_INTEGER}\n`);
    await expectRefusalAsync(pusherFn({ _: ['marks'], origin: 'memory://origin' }), 'largest exact JavaScript seq');
    expect(pushOrigin.writes).toBe(0);
    expect(existsSync(markPath(keys, app, streamA))).toBe(false);

    const hBehind = streamHead({ app, bundle, stream: streamB, seq: 1, release: 'r-b1' });
    hBehind.cohort = cohortReceipt(buildB);
    hBehind.signature = await signer.sign(hBehind);
    pushOrigin.files.set(`${streamPath(streamB)}/exact.json`, Buffer.from(JSON.stringify(hBehind)));
    headB = (await admitHead(pushOrigin, await pushOrigin.head(streamB), app, streamB)).head;
    await expectRefusalAsync(pusherFn({ _: ['marks'], origin: 'memory://origin' }), 'largest exact JavaScript seq');
    expect(pushOrigin.writes).toBe(0);

    // Changed payload on stream B with mark 1, origin seq 1, and signed release record at MAX_SAFE_INTEGER -> refuses before stream A.
    writeFileSync(badFileB, '1\n');
    bundleB = bundleOf('v2');
    const hMaxRec = streamHead({ app, bundle, stream: streamB, seq: Number.MAX_SAFE_INTEGER, release: 'r-max' });
    hMaxRec.cohort = cohortReceipt(buildB);
    hMaxRec.signature = await signer.sign(hMaxRec);
    pushOrigin.files.set(`${streamPath(streamB)}/releases/r-max.json`, Buffer.from(JSON.stringify({ envelope: hMaxRec })));
    await expectRefusalAsync(pusherFn({ _: ['marks'], origin: 'memory://origin' }), 'largest exact JavaScript seq');
    expect(pushOrigin.writes).toBe(0);
    pushOrigin.files.delete(`${streamPath(streamB)}/releases/r-max.json`);

    // Already-current head on stream B at MAX_SAFE_INTEGER with matching mark and unchanged payload -> succeeds.
    bundleB = bundle;
    writeFileSync(badFileB, `${Number.MAX_SAFE_INTEGER}\n`);
    pushOrigin.files.set(`${streamPath(streamB)}/exact.json`, Buffer.from(JSON.stringify(hMaxRec)));
    headB = (await admitHead(pushOrigin, await pushOrigin.head(streamB), app, streamB)).head;
    expect(await pusherFn({ _: ['marks'], origin: 'memory://origin' })).toBe(0);
    expect((await pushOrigin.head(streamA)).json.stream.seq).toBe(1);
    expect(readMark(keys, app, streamA)).toBe(1);
    expect(readMark(keys, app, streamB)).toBe(Number.MAX_SAFE_INTEGER);
    headB = null;
    pushOrigin.writes = 0;

    // 2. deploy.mjs: unwritable native mark directory refuses before publishRoot replaces the web root.
    if (process.platform !== 'win32' && process.getuid?.() !== 0) {
      rmSync(badFileB);
      const roKeys = join(root, 'ro-keys');
      mkdirSync(roKeys);
      writeFileSync(join(roKeys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
      const roMark = markPath(roKeys, app, streamA);
      mkdirSync(dirname(roMark), { recursive: true });
      writeFileSync(roMark, '2\n');
      chmodSync(dirname(roMark), 0o555);
      try {
        const deployOrigin = memoryOrigin();
        let webRootPublished = false;
        const { deployCaptured, capsule, deployApp } = makeDeployCaptured(root, app, deployOrigin, {
          readBundle: () => bundle,
          readBuilds: () => [{ ...buildA, compat: { ...buildA.compat, inputs: { ...buildA.compat.inputs, platform: 'web' } } }],
          buildFor: () => buildA,
          streamCandidates: async () => [{ row: { ...rowA, receipt: cohortReceipt(buildA) }, build: buildA, bundle }],
          classify: async () => ({
            release: 'r-ro-deploy', snapshot: { id: 'snapshot', commit: '0'.repeat(40), dirty: false, changes: [] },
            app: { id: deployApp.id, name: deployApp.displayName }, channel: 'prod',
            origin: { kind: 'memory', location: 'memory://origin' }, dryRun: false, notes: [],
            rows: [
              { kind: 'origin', action: 'publish', files: { new: ['index.html'], changed: [], current: [], removed: [] } },
              { ...rowA, seq: 3 },
            ],
            reach: [],
          }),
          publishRoot: async () => { webRootPublished = true; return { kind: 'origin', action: 'published' }; },
        });
        expect(await deployCaptured({ _: ['marks'], platform: ['web', 'ios'], keys: roKeys, json: true, yes: false }, capsule('r-ro-deploy'))).toBe(0);
        await expectRefusalAsync(deployCaptured({ _: ['marks'], platform: ['web', 'ios'], keys: roKeys, json: true, yes: true }, capsule('r-ro-deploy')), roMark);
        expect(webRootPublished).toBe(false);
        expect(deployOrigin.writes).toBe(0);
        await expectRefusalAsync(pusherFn({ _: ['marks'], origin: 'memory://origin', keys: roKeys }), roMark);
        expect(pushOrigin.writes).toBe(0);
      } finally {
        try { chmodSync(dirname(roMark), 0o700); } catch {}
      }
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('in-process async mark queue shares one key across symlinked absent ancestors and serializes preflight and current checks without deadlocking', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-async-queue-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.queue');
    const realParent = join(root, 'real-parent');
    const linkParent = join(root, 'link-parent');
    mkdirSync(realParent);
    if (process.platform !== 'win32') symlinkSync(realParent, linkParent);
    const absentKeys = join(process.platform === 'win32' ? realParent : linkParent, 'new-keys');

    // 1. Two concurrent reservations when keysDir does not yet exist beneath a symlinked ancestor.
    let firstEntered, releaseFirst;
    const entered = new Promise((ok) => { firstEntered = ok; });
    const gate = new Promise((ok) => { releaseFirst = ok; });
    let call = 0;
    const pausedSigner = {
      keyId: signer.keyId,
      async sign(head) {
        if (++call === 1) { firstEntered(); await gate; }
        return signer.sign(head);
      },
    };
    const origin = memoryOrigin();
    const pub = (text, release, keysDir = absentKeys) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer: pausedSigner, release,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: keysDir }, log() {},
      });
    };

    const p1 = pub('v1', 'r1', absentKeys);
    await entered;
    // keysDir now exists; a second call via the real path must queue behind p1 (started via symlink),
    // and preflight + recordCurrentMark must also queue cleanly without deadlocking.
    const p2 = reserveMark(join(realParent, 'new-keys'), app, stream, { originSeq: 0 }, async () => 'r2');
    const p3 = pub('v3', 'r3', join(realParent, 'new-keys'));
    let preflightDone = false, currentDone = false;
    const preflight = verifyMarksWritable(absentKeys, app, [stream]).then(() => { preflightDone = true; });
    const current = recordCurrentMark(absentKeys, app, stream, 1, { authenticated: true }).then((res) => { currentDone = true; return res; });
    expect(preflightDone).toBe(false);
    expect(currentDone).toBe(false);

    releaseFirst();
    const [r1, r2, r3, cur] = await Promise.all([p1, p2, p3, current, preflight]);
    expect([r1.seq, r2.seq, r3.seq]).toEqual([1, 2, 3]);
    expect(preflightDone).toBe(true);
    expect(currentDone).toBe(true);
    expect(cur).toMatchObject({ current: false, mark: 2 });
    expect(readMark(absentKeys, app, stream)).toBe(3);

    // 2. Concurrent reserveMark + publishStream hitting recordCurrentMark on an unchanged head.
    let holdEntered, releaseHold;
    const heldReady = new Promise((ok) => { holdEntered = ok; });
    const heldGate = new Promise((ok) => { releaseHold = ok; });
    const latestHead = await origin.head(stream);
    const hold = reserveMark(absentKeys, app, stream, { originSeq: latestHead.json.stream.seq }, async () => {
      holdEntered();
      await heldGate;
      return 'held';
    });
    await heldReady;
    const unchanged = publishStream({
      origin, row, bundle: bundleOf('v3'), compat: buildOf(bundleOf('v3')).compat, app, signer, release: 'r-unchanged',
      snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: absentKeys }, log() {},
    });
    releaseHold();
    const [heldRes, unchangedRes] = await Promise.all([hold, unchanged]);
    expect(heldRes.seq).toBe(4);
    // recordCurrentMark saw mark raised to 4 by `hold`, so unchanged head at seq 3 advances to seq 5.
    expect(unchangedRes.action).toBe('published');
    expect(unchangedRes.seq).toBe(5);
    expect(readMark(absentKeys, app, stream)).toBe(5);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}, 20_000);

