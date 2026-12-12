import { expect, test } from 'bun:test';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, truncateSync, unlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { classifyArtifacts } from './app.mjs';
import { need } from './coverage.mjs';
import { inspectHead, originFloor, readCohortReceiptBlob } from './deploy-heads.mjs';
import { needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
import { Refusal, canonicalBytes, canonicalJson, loadSigner } from './deploy-signing.mjs';
import { AppDropOrigin, DirectoryOrigin, MAX_FILE_BYTES, OriginUnavailable, appdropOrigin, blobPath, channelOf, channelOrigin, checkAppdropSigning, openOrigin, sha256, streamPath, validateChannel } from './origin.mjs';
import { EXE } from './paths.mjs';
import { binaryCommand, headChanges, publishStream, streamHeadValidator, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { verifyRetiredHead } from './verify-heads.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const BAKE_BIN = resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target', `debug/exact-bake${EXE}`);
const builtBake = () => (existsSync(BAKE_BIN) ? null : 'exact-bake not built: cargo build -p exact-bake');

const compatDigest = (inputs) => createHash('sha256')
  .update(`exact2 compatibility id v1\n${canonicalJson(inputs)}`)
  .digest('hex').slice(0, 32);

function makeEdKey(keyId) {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const pub = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
  const signer = {
    keyId,
    sign: (head) => ({ keyId, ed25519: sign(null, canonicalBytes(head), privateKey).toString('base64') }),
  };
  return { keyId, pub, privateKey, signer };
}

function writeKey(keysDir, key) {
  writeFileSync(join(keysDir, `${key.keyId}.pem`), key.privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
}

function memoryOrigin() {
  const files = new Map();
  const puts = [];
  return {
    kind: 'memory', writable: true, files, puts,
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
    put: async (path, bytes) => { puts.push(path); files.set(path, Buffer.from(bytes)); return 'written'; },
    putHead: async (s, bytes) => {
      const path = `${streamPath(s)}/exact.json`;
      puts.push(path);
      files.set(path, Buffer.from(bytes));
    },
  };
}

function bundleOf(text) {
  const bytes = Buffer.from(text);
  return { plan: { bytes, sha256: sha256(bytes), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
}

function makeBuild(key, bundle, platform = 'ios') {
  const inputs = {
    app: 'com.exact.rotate', platform, store: { L: 'A' }, executors: [],
    trust: 'production', keys: { [key.keyId]: key.pub },
  };
  return {
    version: 1, trust: 'production',
    compat: { id: compatDigest(inputs), target: platform === 'ios' ? 'aarch64-apple-ios' : 'aarch64-apple-darwin', inputs },
    graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
    binary: { sha256: '0'.repeat(64) },
  };
}

function makePusher({ app, resolveApp: getApp = () => app, origin, builds = [], getBuilds = () => builds, bundle, getBundle = () => bundle, keysDir, bakeTool = BAKE_BIN, publishTools: makeTools = () => ({ graph: bakeTool }), requireReleasePins = () => {}, watch = () => {}, onLog, onError, nextRelease = () => 'r-push-next', channelOrigin: getChannelOrigin = () => 'memory://origin', openOrigin: open = () => origin, loadSigner: getSigner = loadSigner, appdropOrigin: getAppdropOrigin = appdropOrigin, checkAppdropSigning: checkAppdrop = checkAppdropSigning }) {
  const logs = [], errors = [];
  const pushSource = readFileSync(new URL('./push.mjs', import.meta.url), 'utf8');
  const bindings = {
    spawnSync: () => ({ status: 0, stdout: '0'.repeat(40) }),
    ROOT, existsSync, realpathSync, watch, homedir, resolve, relative,
    Refusal, refuse: (m) => { throw new Refusal(m); },
    originFloor, needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable,
    loadSigner: getSigner, binaryCommand, defaultRelease: nextRelease,
    headChanges, publishStream, streamHeadValidator, validateCohort, publishTools: makeTools,
    streamCandidates: async (_app, _origin, found) => found.map((entry) => {
      expect(entry.cohort, 'retired streams must be removed before streamCandidates').toBeDefined();
      const targetKeys = getApp().manifest.deploy?.signing?.keys ?? {};
      const superseded = canonicalJson(entry.cohort.compat.inputs.keys) !== canonicalJson(targetKeys) ? ['keys'] : [];
      const currentBundle = getBundle();
      const currentBuilds = getBuilds();
      return {
        row: { kind: 'stream', platform: entry.platform, ...entry.stream, action: 'bundle', receipt: entry.cohort },
        bundle: currentBundle, compat: entry.cohort.compat,
        build: { ...(currentBuilds.find((b) => b.compat.id === entry.cohort.compat.id) ?? currentBuilds[0] ?? { version: 1, trust: 'production', graph: { version: 1, sources: {}, artifacts: [] }, binary: { sha256: '0'.repeat(64) } }), compat: entry.cohort.compat },
        superseded, nativeData: [],
      };
    }),
    streams, sunsetFor, classifyArtifacts,
    readBuilds: getBuilds, resolveApp: getApp, requireReleasePins,
    RustBaker: class { close() {} },
    appdropOrigin: getAppdropOrigin, channelOf, channelOrigin: getChannelOrigin, checkAppdropSigning: checkAppdrop, openOrigin: open, validateChannel,
    process: { env: { EXACT_SIGNING_KEY_DIR: keysDir } },
    console: {
      log: (...args) => { const line = args.join(' '); logs.push(line); onLog?.(line); },
      error: (...args) => { const line = args.join(' '); errors.push(line); onError?.(line); },
    },
  };
  const pusher = new Function(
    ...Object.keys(bindings),
    pushSource.slice(pushSource.indexOf('const USAGE ='), pushSource.indexOf('\nif (process.argv[1]'))
      .replace('export async function pusher', 'async function pusher') + '\nreturn pusher;',
  )(...Object.values(bindings));
  return { pusher, logs, errors };
}

function makeSentinel(dir) {
  const marker = join(dir, 'spawned.flag');
  const script = join(dir, 'sentinel.sh');
  writeFileSync(script, `#!/bin/sh\necho spawned > ${JSON.stringify(marker)}\nexit 1\n`, { mode: 0o755 });
  chmodSync(script, 0o755);
  return { script, marker };
}

async function assertDeployDifferential(origin, app, builds, sentinel) {
  // An origin that fails while a stream's history is read refuses deploy too: the outcome, value or refusal, is compared.
  const outcome = (opts) => streams(origin, app, 'prod', { deploying: true, platforms: ['ios'], builds, ...opts })
    .then((value) => ({ value }), (error) => ({ error: error.message }));
  expect(await outcome({ bakeTool: sentinel.script })).toEqual(await outcome({}));
  expect(existsSync(sentinel.marker), 'deploying: true must never spawn exact-bake').toBe(false);
}

async function setupRotatedOrigin(dir, { sameKeyId = false } = {}) {
  const keyA = makeEdKey('a');
  const keyB = makeEdKey(sameKeyId ? 'a' : 'b');
  const keysDirA = join(dir, 'keys-a'), keysDirB = join(dir, 'keys-b');
  mkdirSync(keysDirA, { recursive: true });
  mkdirSync(keysDirB, { recursive: true });
  writeKey(keysDirA, keyA);
  writeKey(keysDirB, keyB);
  const v1 = bundleOf('plan-v1'), v2 = bundleOf('plan-v2');
  const buildA = makeBuild(keyA, v1), buildB = makeBuild(keyB, v1);
  const streamA = { channel: 'prod', compatibilityId: buildA.compat.id };
  const streamB = { channel: 'prod', compatibilityId: buildB.compat.id };
  const appA = {
    id: 'com.exact.rotate', name: 'rotate', displayName: 'Rotate', dir, target: dir,
    manifest: { deploy: { signing: { key: keyA.keyId, keys: { [keyA.keyId]: keyA.pub } } } },
  };
  const appB = {
    ...appA,
    manifest: { deploy: { signing: { key: keyB.keyId, keys: { [keyB.keyId]: keyB.pub } } } },
  };
  const origin = memoryOrigin();
  await publishStream({
    origin, app: appA, signer: keyA.signer,
    row: { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle' },
    bundle: v1, compat: buildA.compat, build: buildA, release: 'r-a1', snapshot: {}, opts: { keys: keysDirA }, log() {},
  });
  origin.puts.length = 0;
  return { keyA, keyB, keysDirA, keysDirB, v1, v2, buildA, buildB, streamA, streamB, appA, appB, origin };
}

need('fixture', builtBake())('push freezes a proven old-key stream, publishes the new one, and ignores a stale receipt of the old id', async () => {
  for (const sameKeyId of [false, true]) {
    const dir = mkdtempSync(join(tmpdir(), 'exact-push-retired-ok-'));
    try {
      const { keysDirB, v1, buildA, buildB, streamA, streamB, appA, appB, origin } = await setupRotatedOrigin(dir, { sameKeyId });
      const sentinel = makeSentinel(dir);
      const headABefore = Buffer.from(origin.files.get(`${streamPath(streamA)}/exact.json`));
      const releasesABefore = await origin.list(`${streamPath(streamA)}/releases`);

      // Include a stale production build receipt of the old id beside the new one: it must start no stream.
      const { pusher, logs } = makePusher({ app: appB, origin, builds: [buildA, buildB], bundle: v1, keysDir: keysDirB });
      expect(await pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDirB })).toBe(0);

      // Frozen line matches origin/main's shape with `(keys)` and nothing was written under streamA's path.
      const prefixA = streamA.compatibilityId.slice(0, 8);
      expect(logs).toContain(`  ios ${prefixA} — frozen: its binary predates these sources (keys); a new binary: bun scripts/deploy.mjs rotate starts a new stream`);
      expect(origin.puts.filter((p) => p.startsWith(streamPath(streamA)))).toEqual([]);
      expect(origin.files.get(`${streamPath(streamA)}/exact.json`)).toEqual(headABefore);
      expect(await origin.list(`${streamPath(streamA)}/releases`)).toEqual(releasesABefore);

      // The new stream was published under keyB.
      const headB = await origin.head(streamB);
      expect(headB.json.stream.seq).toBe(1);
      expect(headB.json.signature.keyId).toBe(appB.manifest.deploy.signing.key);

      // Discovery from the old manifest still admits the old stream (and does not spawn when every head authenticates).
      const oldFound = await streams(origin, appA, 'prod', { bakeTool: BAKE_BIN });
      const oldEntry = oldFound.find((e) => e.stream.compatibilityId === streamA.compatibilityId);
      expect(oldEntry?.head?.stream?.seq).toBe(1);
      expect(oldEntry?.cohort?.compat?.id).toBe(streamA.compatibilityId);

      // One-sidedness: when every head authenticates, `streams` never spawns the retired verifier.
      const singleOrigin = memoryOrigin();
      for (const [k, v] of origin.files) if (!k.startsWith(streamPath(streamB))) singleOrigin.files.set(k, v);
      await streams(singleOrigin, appA, 'prod', { bakeTool: sentinel.script });
      expect(existsSync(sentinel.marker)).toBe(false);

      await assertDeployDifferential(origin, appB, [buildA, buildB], sentinel);
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }
});

need('fixture', builtBake())('only frozen streams refuse push, --check exits 1 listing them, and --stream <old id> refuses', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-retired-only-'));
  try {
    const { keyA, keysDirA, keysDirB, v1, buildA, buildB, streamA, appA, appB, origin } = await setupRotatedOrigin(dir);
    const buildAMac = makeBuild(keyA, v1, 'macos');
    const streamAMac = { channel: 'prod', compatibilityId: buildAMac.compat.id };
    await publishStream({
      origin, app: appA, signer: keyA.signer,
      row: { kind: 'stream', platform: 'macos', ...streamAMac, action: 'bundle' },
      bundle: v1, compat: buildAMac.compat, build: buildAMac, release: 'r-amac1', snapshot: {}, opts: { keys: keysDirA }, log() {},
    });
    origin.puts.length = 0;
    const prefixA = streamA.compatibilityId.slice(0, 8);
    const prefixMac = streamAMac.compatibilityId.slice(0, 8);

    // Only frozen streams on channel: refused naming each, nothing written.
    {
      const { pusher } = makePusher({ app: appB, origin, builds: [], bundle: v1, keysDir: keysDirB });
      let err = null;
      try { await pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDirB }); }
      catch (caught) { err = caught; }
      expect(err).not.toBeNull();
      expect(err.message).toContain('no stream on the channel prod can take this as an update:');
      expect(err.message).toContain(`ios ${prefixA}: its binary predates these sources (keys)`);
      expect(err.message).toContain(`macos ${prefixMac}: its binary predates these sources (keys)`);
      expect(origin.puts).toEqual([]);
    }

    // --check exits 1 and lists every frozen stream without writing anything.
    {
      const { pusher, logs } = makePusher({ app: appB, origin, builds: [], bundle: v1, keysDir: keysDirB });
      expect(await pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDirB, check: true })).toBe(1);
      expect(logs.some((l) => l.includes(`ios ${prefixA} — check: cannot take this update`) && l.includes('(keys)'))).toBe(true);
      expect(logs.some((l) => l.includes(`macos ${prefixMac} — check: cannot take this update`) && l.includes('(keys)'))).toBe(true);
      expect(logs).toContain('check only: nothing published (0 of 2 stream(s) can take it)');
      expect(origin.puts).toEqual([]);
    }

    // --stream <old id> beside a current stream refuses and writes nothing.
    {
      const { pusher } = makePusher({ app: appB, origin, builds: [buildB], bundle: v1, keysDir: keysDirB });
      await expect(pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDirB, stream: prefixA }))
        .rejects.toThrow(`no stream on the channel prod can take this as an update: ios ${prefixA}: its binary predates these sources (keys)`);
      expect(origin.puts).toEqual([]);
    }

    // Stale receipt of old id alone does not turn the frozen stream current.
    {
      const { pusher } = makePusher({ app: appB, origin, builds: [buildA], bundle: v1, keysDir: keysDirB });
      await expect(pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDirB }))
        .rejects.toThrow(`ios ${prefixA}: its binary predates these sources (keys)`);
      expect(origin.puts).toEqual([]);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

need('fixture', builtBake())('forged, damaged, missing-receipt and verifier-failure heads refuse everything with main prefix and put nothing', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-retired-bad-'));
  try {
    const sentinel = makeSentinel(dir);
    const expectRefused = async ({ label, app, origin, stream, builds, keysDir, bundle, bakeTool = BAKE_BIN, detailNeedle, expectPlatform = null, onRefused }) => {
      origin.puts.length = 0;
      const found = await origin.head(stream);
      const mainPrefix = `${streamPath(stream)}: the head is not admissible (${inspectHead(found, app, stream).problem}); run deploy`;
      const { pusher } = makePusher({ app, origin, builds, bundle, keysDir, bakeTool });
      let err = null;
      try { await pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysDir }); }
      catch (caught) { err = caught; }
      expect(err, label).toBeInstanceOf(Refusal);
      expect(err.message.startsWith(mainPrefix), `${label}: ${err.message}`).toBe(true);
      expect(err.message, label).toContain('It is not a stream of another key table either:');
      if (detailNeedle) expect(err.message, label).toContain(detailNeedle);
      if (expectPlatform) expect(err.message, label).toContain(expectPlatform);
      expect(origin.puts, `${label}: must write nothing`).toEqual([]);
      onRefused?.();
      await assertDeployDifferential(origin, app, builds, sentinel);
    };

    // 1. Old stream's head re-signed with the manifest's new key material (keeping keyId 'a'),
    //    or with an unknown key 'c', refuses everything and puts nothing; `verifyRetiredHead`
    //    also refuses a head re-signed under keyId 'b' (which `origin/main`'s `inspectHead`
    //    authenticates against `appB`'s manifest keys before `!cohort`).
    {
      const { keyB, keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'resigned'));
      const origHead = (await origin.head(streamA)).json;
      const unsigned = { ...origHead };
      delete unsigned.signature;
      const withKeyIdA = { ...unsigned, signature: { keyId: 'a', ed25519: sign(null, canonicalBytes(unsigned), keyB.privateKey).toString('base64') } };
      origin.files.set(`${streamPath(streamA)}/exact.json`, Buffer.from(JSON.stringify(withKeyIdA)));
      await expectRefused({ label: 'resigned with manifest key under old keyId', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, detailNeedle: 'does not verify' });

      const keyC = makeEdKey('c');
      const withKeyC = { ...unsigned, signature: keyC.signer.sign(unsigned) };
      origin.files.set(`${streamPath(streamA)}/exact.json`, Buffer.from(JSON.stringify(withKeyC)));
      await expectRefused({ label: 'resigned with unknown key', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, detailNeedle: 'does not carry' });

      const withKeyIdB = Buffer.from(JSON.stringify({ ...unsigned, signature: keyB.signer.sign(unsigned) }));
      const receiptBlob = await readCohortReceiptBlob(origin, { bytes: withKeyIdB }, appB, streamA);
      const verdict = verifyRetiredHead(BAKE_BIN, withKeyIdB, receiptBlob, appB, streamA);
      expect(verdict.retired).toBe(false);
      expect(verdict.problem).toContain('does not carry');
    }

    // 2. One byte of old stream's head changed.
    {
      const { keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'onebyte'));
      const headPath = `${streamPath(streamA)}/exact.json`;
      const raw = origin.files.get(headPath).toString('utf8');
      origin.files.set(headPath, Buffer.from(raw.replace('r-a1', 'r-a2')));
      await expectRefused({ label: 'one byte altered', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, detailNeedle: 'does not verify' });
    }

    // 3. Receipt blob changed, then removed.
    {
      const { keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'blob'));
      const card = (await origin.head(streamA)).json.cohortReceipt;
      const receiptPath = blobPath(card.sha256);
      origin.files.set(receiptPath, Buffer.concat([origin.files.get(receiptPath), Buffer.from(' ')]));
      await expectRefused({ label: 'receipt blob altered', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, detailNeedle: 'does not match' });
      origin.files.delete(receiptPath);
      await expectRefused({ label: 'receipt blob removed', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, detailNeedle: 'missing' });
    }

    // 4. Changed head on the manifest's own stream, with a local production build receipt of that id.
    {
      const { keysDirA, v1, buildA, streamA, appA, origin } = await setupRotatedOrigin(join(dir, 'current-damaged'));
      const headPath = `${streamPath(streamA)}/exact.json`;
      const raw = origin.files.get(headPath).toString('utf8');
      origin.files.set(headPath, Buffer.from(raw.replace('r-a1', 'r-a2')));
      await expectRefused({ label: 'damaged current stream', app: appA, origin, stream: streamA, builds: [buildA], keysDir: keysDirA, bundle: v1, detailNeedle: 'does not verify', expectPlatform: 'ios' });
    }

    // 5. Verifier absent, failing, or answering anything but one proof line.
    {
      const { keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'tool-fail'));
      await expectRefused({ label: 'tool absent', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: join(dir, 'no-such-bake') });
      const badReply = join(dir, 'bad-reply.sh');
      writeFileSync(badReply, '#!/bin/sh\necho \'{"retired":true,"platform":"ios"}\'\necho \'{"retired":true,"platform":"ios"}\'\n', { mode: 0o755 });
      chmodSync(badReply, 0o755);
      await expectRefused({ label: 'two reply lines', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: badReply, detailNeedle: 'one reply line' });
      const bogusJson = join(dir, 'bogus.sh');
      writeFileSync(bogusJson, '#!/bin/sh\necho \'{"retired":true,"platform":123}\'\n', { mode: 0o755 });
      chmodSync(bogusJson, 0o755);
      await expectRefused({ label: 'malformed proof reply', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: bogusJson, detailNeedle: 'did not prove retirement' });
      for (const [label, body] of [
        ['duplicate retired member', '{"retired":false,"retired":true,"platform":"ios"}'],
        ['escaped duplicate retired member', '{"retired":false,"\\u0072etired":true,"platform":"ios"}'],
      ]) {
        const dupReply = join(dir, `${label.replaceAll(' ', '-')}.sh`);
        writeFileSync(dupReply, `#!/bin/sh\nprintf '%s\\n' '${body}'\n`, { mode: 0o755 });
        chmodSync(dupReply, 0o755);
        await expectRefused({ label, app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: dupReply, detailNeedle: 'the member name "retired" repeats' });
      }
      const badUtf8 = join(dir, 'bad-utf8.sh');
      writeFileSync(badUtf8, '#!/bin/sh\nprintf \'{"retired":true,"platform":"ios\\377"}\\n\'\n', { mode: 0o755 });
      chmodSync(badUtf8, 0o755);
      await expectRefused({ label: 'invalid UTF-8 in proof reply', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: badUtf8, detailNeedle: 'utf-8' });
      const bomReply = join(dir, 'bom-reply.sh');
      writeFileSync(bomReply, '#!/bin/sh\nprintf \'\\357\\273\\277{"retired":true,"platform":"ios"}\\n\'\n', { mode: 0o755 });
      chmodSync(bomReply, 0o755);
      await expectRefused({ label: 'UTF-8 BOM in proof reply', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: bomReply, detailNeedle: 'byte-order mark' });
    }

    // 6. Oversized head (> 64 KiB) and oversized receipt (> 64 MiB) fail closed before framing/spawning.
    {
      const { keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'oversized'));
      const noSpawn = makeSentinel(join(dir, 'oversized'));
      const oversized = Buffer.from(`${JSON.stringify({ app: { id: appB.id }, pad: 'x'.repeat(70_000) })}`);
      origin.files.set(`${streamPath(streamA)}/exact.json`, oversized);
      await expectRefused({ label: 'oversized head', app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: noSpawn.script, detailNeedle: '65536' });
      expect(existsSync(noSpawn.marker), 'oversized head must be rejected before spawning verifier').toBe(false);
    }

    // 7. Simulated EIO reading the receipt routes through the stream refusal with original admission and local receipt platform.
    {
      const { keysDirB, v1, buildA, buildB, streamA, appB, origin } = await setupRotatedOrigin(join(dir, 'eio'));
      const noSpawn = makeSentinel(join(dir, 'eio'));
      const card = (await origin.head(streamA)).json.cohortReceipt;
      const receiptPath = blobPath(card.sha256);
      const baseGet = origin.get;
      origin.get = async (path) => {
        if (path === receiptPath) throw new OriginUnavailable(`memory://origin/${path}: EIO`);
        return baseGet(path);
      };
      await expectRefused({
        label: 'receipt read EIO', app: appB, origin, stream: streamA, builds: [buildA, buildB],
        keysDir: keysDirB, bundle: v1, bakeTool: noSpawn.script, detailNeedle: 'EIO',
        expectPlatform: 'This checkout has a production ios build receipt for this id.',
      });
      expect(existsSync(noSpawn.marker), 'receipt read error must not spawn verifier').toBe(false);
    }

    // 8. DirectoryOrigin uses the filesystem helper's bounded get (plain, bound, or wrapped `get`) when a card declares 1 KiB but the file exceeds 64 MiB.
    {
      const subDir = join(dir, 'dir-oversized');
      const originDir = join(subDir, 'origin');
      mkdirSync(originDir, { recursive: true });
      const { keyA, keysDirA, keysDirB, v1, buildA, buildB, streamA, appA, appB } = await setupRotatedOrigin(subDir);
      const dirOrigin = new DirectoryOrigin(originDir);
      await publishStream({
        origin: dirOrigin, app: appA, signer: keyA.signer,
        row: { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle' },
        bundle: v1, compat: buildA.compat, build: buildA, release: 'r-a1', snapshot: {}, opts: { keys: keysDirA }, log() {},
      });
      expect(await streams(dirOrigin, appB, 'prod', { bakeTool: BAKE_BIN }))
        .toEqual([{ stream: streamA, platform: 'ios', superseded: ['keys'] }]);
      const card = (await dirOrigin.head(streamA)).json.cohortReceipt;
      expect(card.bytes).toBeLessThan(2048);
      const receiptPath = blobPath(card.sha256);
      truncateSync(join(originDir, receiptPath), MAX_FILE_BYTES + 1);
      const noSpawn = makeSentinel(subDir);
      const found = await dirOrigin.head(streamA);
      const mainPrefix = `${streamPath(streamA)}: the head is not admissible (${inspectHead(found, appB, streamA).problem}); run deploy`;
      const rawOperation = dirOrigin.operation.bind(dirOrigin);
      for (const [label, prepare] of [
        ['plain DirectoryOrigin', () => { delete dirOrigin.get; }],
        ['DirectoryOrigin with bound get', () => { dirOrigin.get = DirectoryOrigin.prototype.get.bind(dirOrigin); }],
        ['DirectoryOrigin with wrapped get', () => { const base = DirectoryOrigin.prototype.get.bind(dirOrigin); dirOrigin.get = (path) => base(path); }],
      ]) {
        prepare();
        const ops = [];
        dirOrigin.operation = (input) => { ops.push(input); return rawOperation(input); };
        const { pusher } = makePusher({ app: appB, origin: dirOrigin, builds: [buildA, buildB], bundle: v1, keysDir: keysDirB, bakeTool: noSpawn.script });
        let err = null;
        try { await pusher({ _: ['rotate'], origin: originDir, keys: keysDirB }); }
        catch (caught) { err = caught; }
        expect(err, label).toBeInstanceOf(Refusal);
        expect(err.message.startsWith(mainPrefix), `${label}: ${err.message}`).toBe(true);
        expect(err.message, label).toContain(`file exceeds ${MAX_FILE_BYTES} bytes`);
        expect(err.message, label).toContain('This checkout has a production ios build receipt for this id.');
        expect(ops.filter((o) => o.op === 'get' && o.path === receiptPath), label).toEqual([{ op: 'get', path: receiptPath, maxBytes: MAX_FILE_BYTES }]);
        expect(ops.filter((o) => o.op === 'put' || o.op === 'head'), `${label}: must write nothing`).toEqual([]);
        expect(existsSync(noSpawn.marker), `${label}: oversized directory receipt must not spawn verifier`).toBe(false);
      }
      delete dirOrigin.get;
      dirOrigin.operation = rawOperation;
      await assertDeployDifferential(dirOrigin, appB, [buildA, buildB], sentinel);
    }

    // 9. Invalid receipt card URLs propagate the URL validation refusal instead of "blob is missing", with zero reads and no verifier spawn.
    {
      const subDir = join(dir, 'bad-card-url');
      const { keysDirB, v1, buildB, streamA, appB, origin } = await setupRotatedOrigin(subDir);
      const noSpawn = makeSentinel(subDir);
      const origHead = (await origin.head(streamA)).json;
      const baseGet = origin.get;
      const reads = [];
      origin.get = async (path) => { reads.push(path); return baseGet(path); };
      for (const [label, url, detailNeedle] of [
        ['whitespace card URL', './cohort receipt.json', 'must name an HTTP file on the stream origin'],
        ['cross-origin card URL', 'https://evil.example/blob', 'must name an HTTP file on the stream origin'],
        ['parent-climbing card URL', '../../../../etc/passwd', 'climbs above the stream origin'],
      ]) {
        reads.length = 0;
        const tampered = { ...origHead, cohortReceipt: { ...origHead.cohortReceipt, url } };
        origin.files.set(`${streamPath(streamA)}/exact.json`, Buffer.from(JSON.stringify(tampered)));
        await expectRefused({
          label, app: appB, origin, stream: streamA, builds: [buildB], keysDir: keysDirB, bundle: v1, bakeTool: noSpawn.script, detailNeedle,
          onRefused: () => expect(reads, `${label}: push must not read origin`).toEqual([]),
        });
        expect(existsSync(noSpawn.marker), `${label}: must not spawn verifier`).toBe(false);
      }
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

need('fixture', builtBake())('push --watch refreshes manifest and signer together after a key rotation', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-retired-watch-'));
  try {
    const { keyA, keyB, v1, v2, buildA, buildB, streamA, streamB, appA, appB, origin } = await setupRotatedOrigin(dir);
    const sharedKeys = join(dir, 'keys-shared');
    const keysLink = join(dir, 'keys-link');
    mkdirSync(sharedKeys, { recursive: true });
    writeKey(sharedKeys, keyA);
    writeKey(sharedKeys, keyB);
    symlinkSync(sharedKeys, keysLink);
    let currentApp = appA, currentBundle = v1, seqRelease = 0;
    let listener = null, waitForEvent = null;
    const notify = (kind, line) => {
      if (!waitForEvent) return;
      if (waitForEvent.match(kind, line)) {
        const resolveWait = waitForEvent.resolve;
        waitForEvent = null;
        resolveWait(line);
      } else if (kind === 'error' && line.startsWith('push refused:')) {
        const rejectWait = waitForEvent.reject;
        waitForEvent = null;
        rejectWait(new Error(`unexpected ${kind}: ${line}`));
      }
    };
    const nextEvent = (match) => new Promise((resolveEvent, rejectEvent) => {
      const timer = setTimeout(() => rejectEvent(new Error('timed out waiting for watch push')), 15_000);
      waitForEvent = {
        match,
        resolve: (line) => { clearTimeout(timer); resolveEvent(line); },
        reject: (error) => { clearTimeout(timer); rejectEvent(error); },
      };
    });
    const { pusher, logs } = makePusher({
      app: appA, resolveApp: () => currentApp, origin, builds: [], bundle: v1, getBundle: () => currentBundle,
      keysDir: keysLink, nextRelease: () => `r-watch-${++seqRelease}`,
      watch: (_dir, _opts, cb) => { listener = cb; },
      onLog: (line) => notify('log', line), onError: (line) => notify('error', line),
    });
    const signerUpdates = [];
    origin.useSigner = (signer, manifest) => signerUpdates.push([signer.keyId, manifest?.deploy?.signing?.key]);
    const ready = nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
    pusher({ _: ['rotate'], origin: 'memory://origin', keys: keysLink, watch: true });
    await ready;
    expect(listener).toBeTypeOf('function');
    expect(signerUpdates).toEqual([[keyA.keyId, keyA.keyId]]);

    // Deploy stream B under key B, then rotate app.json to key B and update the bundle while the watcher stays running.
    await publishStream({
      origin, app: appB, signer: keyB.signer,
      row: { kind: 'stream', platform: 'ios', ...streamB, action: 'bundle' },
      bundle: v1, compat: buildB.compat, build: buildB, release: 'r-b1', snapshot: {}, opts: { keys: sharedKeys }, log() {},
    });
    origin.puts.length = 0;
    const headABefore = Buffer.from(origin.files.get(`${streamPath(streamA)}/exact.json`));
    currentApp = appB;
    currentBundle = v2;
    const rotated = nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    listener('change', 'app.json');
    await rotated;

    const prefixA = streamA.compatibilityId.slice(0, 8);
    expect(signerUpdates).toEqual([[keyA.keyId, keyA.keyId], [keyB.keyId, keyB.keyId]]);
    expect(logs).toContain(`  ios ${prefixA} — frozen: its binary predates these sources (keys); a new binary: bun scripts/deploy.mjs rotate starts a new stream`);
    expect(origin.puts.filter((p) => p.startsWith(streamPath(streamA)))).toEqual([]);
    expect(origin.files.get(`${streamPath(streamA)}/exact.json`)).toEqual(headABefore);
    const headB = await origin.head(streamB);
    expect(headB.json.stream.seq).toBe(2);
    expect(headB.json.signature.keyId).toBe(keyB.keyId);
    expect(headB.json.plan.sha256).toBe(v2.plan.sha256);

    // An invalid signing edit (missing private key) refuses without writing or corrupting watcher state.
    const keyC = makeEdKey('c');
    origin.puts.length = 0;
    currentApp = { ...appB, manifest: { deploy: { signing: { key: keyC.keyId, keys: { [keyC.keyId]: keyC.pub } } } } };
    const refused = nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'));
    listener('change', 'app.json');
    expect(await refused).toContain('no signing key at');
    expect(origin.puts).toEqual([]);
    expect(signerUpdates).toEqual([[keyA.keyId, keyA.keyId], [keyB.keyId, keyB.keyId]]);

    // Retargeting a symlinked keysDir to another directory holding keyC still refuses even alongside a signing edit.
    const otherKeys = join(dir, 'keys-other');
    mkdirSync(otherKeys, { recursive: true });
    writeKey(otherKeys, keyC);
    unlinkSync(keysLink);
    symlinkSync(otherKeys, keysLink);
    const retargeted = nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'));
    listener('change', 'app.json');
    expect(await retargeted).toContain('does not match');
    expect(origin.puts).toEqual([]);
    unlinkSync(keysLink);
    symlinkSync(sharedKeys, keysLink);

    const v3 = bundleOf('plan-v3');
    currentApp = appB;
    currentBundle = v3;
    const recovered = nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    listener('change', 'app.json');
    await recovered;
    expect((await origin.head(streamB)).json.stream.seq).toBe(3);
    expect((await origin.head(streamB)).json.plan.sha256).toBe(v3.plan.sha256);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

function startAppDropServer() {
  const buckets = new Map();
  const puts = [];
  const bucketOf = (id) => {
    if (!buckets.has(id)) buckets.set(id, new Map());
    return buckets.get(id);
  };
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const match = /^\/u\/([0-9a-f]{32})\/(.*)$/.exec(new URL(req.url).pathname);
      if (!match) return new Response('not found', { status: 404 });
      const [, id, rel] = match;
      const files = bucketOf(id);
      if (req.method === 'GET' && rel.endsWith('/')) {
        const names = new Set();
        for (const k of files.keys()) if (k.startsWith(rel)) names.add(k.slice(rel.length).split('/', 1)[0]);
        return Response.json({ names: [...names].sort() });
      }
      if (req.method === 'GET') {
        const data = files.get(rel);
        if (!data) return new Response('not found', { status: 404 });
        return new Response(data, { headers: { etag: `"${sha256(data)}"` } });
      }
      if (req.method === 'PUT') {
        const body = Buffer.from(await req.arrayBuffer());
        const have = files.get(rel);
        if (req.headers.get('if-none-match') === '*' && have) return Response.json({ error: 'already exists' }, { status: 412 });
        if (req.headers.get('if-match') && (!have || req.headers.get('if-match') !== `"${sha256(have)}"`)) return Response.json({ error: 'etag mismatch' }, { status: 412 });
        const written = !have || !rel.startsWith('.exact/blobs/');
        if (written) files.set(rel, body);
        puts.push(`${id}/${rel}`);
        return Response.json({ written });
      }
      return new Response('method not allowed', { status: 405 });
    },
  });
  return { base: `http://127.0.0.1:${server.port}`, buckets, puts, stop: () => server.stop(true) };
}

need('fixture', builtBake())('push --watch keeps startup channel and destination pinned, refreshes key-derived appdrop URLs on signing changes, and isolates cache writes', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-watch-appdrop-'));
  const server = startAppDropServer();
  const prevOrigin = process.env.EXACT_APPDROP_ORIGIN;
  const prevXdg = process.env.XDG_CACHE_HOME;
  const cacheDir = join(dir, 'cache');
  process.env.EXACT_APPDROP_ORIGIN = server.base;
  process.env.XDG_CACHE_HOME = cacheDir;
  try {
    const keyA = makeEdKey('a'), keyB = makeEdKey('b');
    const keysDir = join(dir, 'keys');
    mkdirSync(keysDir, { recursive: true });
    writeKey(keysDir, keyA);
    writeKey(keysDir, keyB);
    const idA = sha256(Buffer.from(keyA.pub, 'base64')).slice(0, 32);
    const idB = sha256(Buffer.from(keyB.pub, 'base64')).slice(0, 32);
    const urlA = `${server.base}/u/${idA}`, urlB = `${server.base}/u/${idB}`;
    const v1 = bundleOf('appdrop-v1'), v2 = bundleOf('appdrop-v2'), v3 = bundleOf('appdrop-v3'), v4 = bundleOf('appdrop-v4'), v5 = bundleOf('appdrop-v5');
    const buildA = makeBuild(keyA, v1), buildB = makeBuild(keyB, v1);
    const streamA = { channel: 'prod', compatibilityId: buildA.compat.id };
    const streamB = { channel: 'prod', compatibilityId: buildB.compat.id };
    const appBase = { id: 'com.exact.rotate', name: 'rotate', displayName: 'Rotate', dir, target: dir };
    const appA = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'a', keys: { a: keyA.pub } } } } };
    const appB = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'b', keys: { b: keyB.pub } } } } };
    const originA = new AppDropOrigin(urlA).useSigner(loadSigner(appA, keysDir), appA.manifest);
    const originB = new AppDropOrigin(urlB).useSigner(loadSigner(appB, keysDir), appB.manifest);
    await publishStream({
      origin: originA, app: appA, signer: loadSigner(appA, keysDir),
      row: { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle' },
      bundle: v1, compat: buildA.compat, build: buildA, release: 'r-ad-a1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });
    await publishStream({
      origin: originB, app: appB, signer: loadSigner(appB, keysDir),
      row: { kind: 'stream', platform: 'ios', ...streamB, action: 'bundle' },
      bundle: v1, compat: buildB.compat, build: buildB, release: 'r-ad-b1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });
    expect(existsSync(join(cacheDir, 'exact/release-seqs'))).toBe(true);

    const startWatch = (watchOpts, state, dirKeys = keysDir) => {
      let listener = null, waitForEvent = null;
      const notify = (kind, line) => {
        if (!waitForEvent) return;
        if (waitForEvent.match(kind, line)) {
          const resolveWait = waitForEvent.resolve;
          waitForEvent = null;
          resolveWait(line);
        } else if (kind === 'error' && line.startsWith('push refused:')) {
          const rejectWait = waitForEvent.reject;
          waitForEvent = null;
          rejectWait(new Error(`unexpected ${kind}: ${line}`));
        }
      };
      const nextEvent = (match) => new Promise((resolveEvent, rejectEvent) => {
        const timer = setTimeout(() => rejectEvent(new Error('timed out waiting for watch event')), 60_000);
        waitForEvent = {
          match,
          resolve: (line) => { clearTimeout(timer); resolveEvent(line); },
          reject: (error) => { clearTimeout(timer); rejectEvent(error); },
        };
      });
      const { pusher, logs, errors } = makePusher({
        app: state.app, resolveApp: () => state.app, getBuilds: () => state.builds ?? [], getBundle: () => state.bundle,
        keysDir: dirKeys, channelOrigin, openOrigin, nextRelease: () => `r-ad-${++state.seq}`,
        watch: (_dir, _opts, cb) => { listener = cb; },
        onLog: (line) => notify('log', line), onError: (line) => notify('error', line),
      });
      const ready = nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
      pusher({ _: ['rotate'], keys: dirKeys, watch: true, ...watchOpts });
      return { ready, nextEvent, trigger: (file = 'app.json') => listener('change', file), logs, errors };
    };

    // 1. Key-derived "appdrop" startup: rotating key A -> B refreshes to /u/<idB>; ordinary channel/origin edits keep the pinned destination; invalid signing refuses without corrupting watch state.
    {
      server.puts.length = 0;
      const state = { app: appA, bundle: v1, seq: 1 };
      const w = startWatch({}, state);
      await w.ready;

      server.puts.length = 0;
      state.app = appB;
      state.bundle = v2;
      const rotated = w.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
      w.trigger('app.json');
      await rotated;
      expect(server.puts.some((p) => p.startsWith(`${idB}/`))).toBe(true);
      expect(server.puts.filter((p) => p.startsWith(`${idA}/`))).toEqual([]);
      const headB = await originB.head(streamB);
      expect(headB.json.stream.seq).toBe(2);
      expect(headB.json.signature.keyId).toBe('b');
      expect(headB.json.plan.sha256).toBe(v2.plan.sha256);

      // Ordinary manifest edits (changing deploy.channel or deploy.channels.prod without changing deploy.signing) stay pinned on prod at /u/<idB>.
      server.puts.length = 0;
      state.app = { ...appBase, manifest: { deploy: { channel: 'beta', channels: { prod: 'https://readonly.example', beta: urlA }, signing: { key: 'b', keys: { b: keyB.pub } } } } };
      state.bundle = v3;
      const stayed = w.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
      w.trigger('app.json');
      await stayed;
      expect(server.puts.some((p) => p.startsWith(`${idB}/`))).toBe(true);
      expect(server.puts.filter((p) => p.startsWith(`${idA}/`))).toEqual([]);
      expect((await originB.head(streamB)).json.stream.seq).toBe(3);
      expect((await originB.head(streamB)).json.plan.sha256).toBe(v3.plan.sha256);

      // Rotating to a composite key on a key-derived AppDrop watcher refuses before replacing watch state.
      const compPub = JSON.parse(readFileSync(resolve(ROOT, 'update/tests/it/fixtures/trust/bun-composite-head.json'), 'utf8')).publicKey;
      server.puts.length = 0;
      state.app = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'c', keys: { c: compPub } } } } };
      const refused = w.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'));
      w.trigger('app.json');
      expect(await refused).toContain('Ed25519');
      expect(server.puts).toEqual([]);

      // Restoring appB publishes to /u/<idB> at seq 4 cleanly.
      server.puts.length = 0;
      state.app = appB;
      state.bundle = v4;
      const resumed = w.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
      w.trigger('app.json');
      await resumed;
      expect((await originB.head(streamB)).json.stream.seq).toBe(4);
      expect((await originB.head(streamB)).json.plan.sha256).toBe(v4.plan.sha256);
    }

    // 2. Explicit AppDrop URL (via --origin or deploy.channels.prod = urlA) stays pinned: rotating to key B refuses without corrupting watch state, and reverting to key A resumes.
    for (const [label, watchOpts, appStart, seqStart, startBundle, resumeBundle, expectedSeq] of [
      ['--origin', { origin: urlA }, appA, 20, v2, v3, 3],
      ['explicit manifest URL', {}, { ...appBase, manifest: { deploy: { channels: { prod: urlA }, signing: { key: 'a', keys: { a: keyA.pub } } } } }, 30, v4, v5, 5],
    ]) {
      server.puts.length = 0;
      const state = { app: appStart, bundle: startBundle, seq: seqStart };
      const w = startWatch(watchOpts, state);
      await w.ready;
      expect((await originA.head(streamA)).json.stream.seq, `${label} initial push`).toBe(expectedSeq - 1);

      server.puts.length = 0;
      state.app = appB;
      state.bundle = v3;
      const refused = w.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'));
      w.trigger('app.json');
      expect(await refused, `${label} rotation refusal`).toContain('belongs to another update key');
      expect(server.puts, `${label} refused writes`).toEqual([]);

      state.app = appStart;
      state.bundle = resumeBundle;
      const resumed = w.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
      w.trigger('app.json');
      await resumed;
      expect((await originA.head(streamA)).json.stream.seq, `${label} resumed seq`).toBe(expectedSeq);
      expect((await originA.head(streamA)).json.plan.sha256, `${label} resumed plan`).toBe(resumeBundle.plan.sha256);
    }

    // 3. Channel and directory destination stay pinned across ordinary saves even when --channel and --origin were omitted.
    {
      const dirProd = join(dir, 'dir-prod'), dirBeta = join(dir, 'dir-beta'), keysDirChan = join(dir, 'keys-chan');
      mkdirSync(dirProd, { recursive: true });
      mkdirSync(dirBeta, { recursive: true });
      mkdirSync(keysDirChan, { recursive: true });
      writeKey(keysDirChan, keyA);
      const manifestFor = (ch, prodOrigin = dirProd) => ({ deploy: { channel: ch, channels: { prod: prodOrigin, beta: dirBeta }, signing: { key: 'a', keys: { a: keyA.pub } } } });
      const state = { app: { ...appBase, manifest: manifestFor('prod') }, builds: [buildA], bundle: v1, seq: 40 };
      const w = startWatch({}, state, keysDirChan);
      await w.ready;
      expect((await new DirectoryOrigin(dirProd).head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.stream.seq).toBe(1);

      state.app = { ...appBase, manifest: manifestFor('beta', dirBeta) };
      state.bundle = v2;
      const stayed = w.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
      w.trigger('app.json');
      await stayed;
      expect((await new DirectoryOrigin(dirProd).head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.stream.seq).toBe(2);
      expect((await new DirectoryOrigin(dirProd).head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.plan.sha256).toBe(v2.plan.sha256);
      expect(await new DirectoryOrigin(dirBeta).head({ channel: 'beta', compatibilityId: buildA.compat.id })).toBeNull();
      expect(await new DirectoryOrigin(dirBeta).head({ channel: 'prod', compatibilityId: buildA.compat.id })).toBeNull();
    }
  } finally {
    server.stop();
    if (prevOrigin === undefined) delete process.env.EXACT_APPDROP_ORIGIN;
    else process.env.EXACT_APPDROP_ORIGIN = prevOrigin;
    if (prevXdg === undefined) delete process.env.XDG_CACHE_HOME;
    else process.env.XDG_CACHE_HOME = prevXdg;
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

need('fixture', builtBake())('push --watch pins the physical app directory across symlink retargets and checks release pins after building tools', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-watch-pin-'));
  try {
    const dirA = join(dir, 'app-a'), dirB = join(dir, 'app-b'), current = join(dir, 'current');
    mkdirSync(dirA, { recursive: true });
    mkdirSync(dirB, { recursive: true });
    symlinkSync(dirA, current);
    const keyA = makeEdKey('a'), keyB = makeEdKey('b');
    const keysDir = join(dir, 'keys');
    mkdirSync(keysDir, { recursive: true });
    writeKey(keysDir, keyA);
    writeKey(keysDir, keyB);
    const v1 = bundleOf('pin-v1'), v2 = bundleOf('pin-v2');
    const buildA = makeBuild(keyA, v1);
    const buildB = {
      ...makeBuild(keyB, v1),
      compat: (() => {
        const inputs = { app: 'com.exact.other', platform: 'ios', store: { L: 'A' }, executors: [], trust: 'production', keys: { b: keyB.pub } };
        return { id: compatDigest(inputs), target: 'aarch64-apple-ios', inputs };
      })(),
    };
    const appA = { id: 'com.exact.rotate', name: 'app-a', displayName: 'App A', dir: current, target: dirA, manifest: { deploy: { signing: { key: 'a', keys: { a: keyA.pub } } } } };
    const appB = { id: 'com.exact.other', name: 'app-b', displayName: 'App B', dir: realpathSync(dirB), target: dirB, manifest: { deploy: { signing: { key: 'b', keys: { b: keyB.pub } } } } };
    const realA = realpathSync(dirA), realB = realpathSync(dirB);
    const origin = memoryOrigin();
    const resolvedSelectors = [];
    let watchedDir = null, listener = null, waitForEvent = null, currentBundle = v1, seq = 0, hijackDir = false;
    const notify = (kind, line) => {
      if (!waitForEvent) return;
      if (waitForEvent.match(kind, line)) {
        const done = waitForEvent.resolve;
        waitForEvent = null;
        done(line);
      } else if (kind === 'error' && line.startsWith('push refused:')) {
        const fail = waitForEvent.reject;
        waitForEvent = null;
        fail(new Error(`unexpected ${kind}: ${line}`));
      }
    };
    const nextEvent = (match) => new Promise((resolveEvent, rejectEvent) => {
      const timer = setTimeout(() => rejectEvent(new Error('timed out waiting for watch event')), 10_000);
      waitForEvent = {
        match,
        resolve: (line) => { clearTimeout(timer); resolveEvent(line); },
        reject: (error) => { clearTimeout(timer); rejectEvent(error); },
      };
    });
    const resolveByPath = (selector) => {
      resolvedSelectors.push(selector);
      if (hijackDir) return appB;
      const target = realpathSync(selector);
      return target === realA ? { ...appA, dir: target } : target === realB ? appB : (() => { throw new Error(`unexpected app ${selector}`); })();
    };
    const { pusher } = makePusher({
      app: appA,
      resolveApp: (selector) => (selector === undefined ? appA : resolveByPath(selector)),
      origin,
      getBuilds: () => [buildA],
      getBundle: () => currentBundle,
      keysDir,
      nextRelease: () => `r-pin-${++seq}`,
      watch: (dirWatched, _opts, cb) => { watchedDir = dirWatched; listener = cb; },
      onLog: (line) => notify('log', line),
      onError: (line) => notify('error', line),
    });

    const ready = nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
    pusher({ _: [current], origin: 'memory://origin', keys: keysDir, watch: true });
    await ready;
    expect(watchedDir).toBe(realA);
    expect((await origin.head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.stream.seq).toBe(1);

    // Retarget ./current -> app-b, then save in app-a: refresh must resolve realA, never ./current or app-b.
    unlinkSync(current);
    symlinkSync(dirB, current);
    origin.puts.length = 0;
    currentBundle = v2;
    const pushed = nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    listener('change', 'app.contract');
    await pushed;
    expect(resolvedSelectors).toEqual([current, realA]);
    expect((await origin.head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.stream.seq).toBe(2);
    expect((await origin.head({ channel: 'prod', compatibilityId: buildA.compat.id })).json.plan.sha256).toBe(v2.plan.sha256);
    expect(await origin.head({ channel: 'prod', compatibilityId: buildB.compat.id })).toBeNull();

    // If the physical directory itself ever resolves to another directory on refresh, watch refuses with zero writes.
    hijackDir = true;
    origin.puts.length = 0;
    const moved = nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'));
    listener('change', 'app.contract');
    expect(await moved).toContain(`${realA} moved to ${realB}`);
    expect(origin.puts).toEqual([]);
    hijackDir = false;

    // First push re-checks release pins after publishTools builds the publisher (differential with origin/main).
    let pinsValid = true, pinChecks = 0;
    const pinOrigin = memoryOrigin();
    const { pusher: pinPusher } = makePusher({
      app: { ...appA, dir: realA },
      origin: pinOrigin,
      builds: [buildA],
      bundle: v1,
      keysDir,
      publishTools: () => { pinsValid = false; return { graph: BAKE_BIN }; },
      requireReleasePins: () => {
        pinChecks++;
        if (!pinsValid) throw new Refusal('game release pins changed during build');
      },
    });
    let pinErr = null;
    try { await pinPusher({ _: ['app-a'], origin: 'memory://origin', keys: keysDir }); }
    catch (caught) { pinErr = caught; }
    expect(pinChecks).toBe(2);
    expect(pinErr?.message).toContain('game release pins changed during build');
    expect(pinOrigin.puts).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

test('readCohortReceiptBlob fetches same-origin unchunked and chunked cards, returns null for absent/missing blobs, and rejects invalid URLs', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-retired-unit-'));
  try {
    const requested = [];
    const chunk0 = Buffer.from('{"ok":'), chunk1 = Buffer.from('1}');
    const c0Sha = sha256(chunk0), c1Sha = sha256(chunk1);
    const manifest = Buffer.from(JSON.stringify({
      chunks: [
        { url: `./${c0Sha}`, sha256: c0Sha, bytes: chunk0.length },
        { url: `./${c1Sha}`, sha256: c1Sha, bytes: chunk1.length },
      ],
    }));
    const mSha = sha256(manifest);
    const blobs = new Map([
      ['1'.repeat(64), Buffer.from('{"ok":1}')],
      [mSha, manifest],
      [c0Sha, chunk0],
      [c1Sha, chunk1],
    ]);
    const origin = {
      url: 'https://updates.example/',
      getURL: async (url) => { requested.push(url); return blobs.get(url.split('/').at(-1)) ?? null; },
    };
    const app = { id: 'com.exact.x', manifest: {} };
    const stream = { channel: 'prod', compatibilityId: 'a'.repeat(32) };
    const card = { url: '../../blobs/' + '1'.repeat(64), sha256: '1'.repeat(64), bytes: 8 };

    expect(await readCohortReceiptBlob(origin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: card })) }, app, stream))
      .toEqual(Buffer.from('{"ok":1}'));
    expect(requested).toHaveLength(1);

    // Chunked receipt fetches its manifest and every chunk in order.
    requested.length = 0;
    const chunkedCard = { url: `../../blobs/${mSha}`, sha256: mSha, bytes: manifest.length, chunked: true };
    expect(await readCohortReceiptBlob(origin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: chunkedCard })) }, app, stream))
      .toEqual({ manifest, chunks: [chunk0, chunk1] });
    expect(requested).toHaveLength(3);

    // Missing chunk returns null; empty head returns null without fetching.
    requested.length = 0;
    expect(await readCohortReceiptBlob(origin, { bytes: Buffer.from('{}') }, app, stream)).toBeNull();
    expect(requested).toEqual([]);
    const missingChunkOrigin = { url: 'https://updates.example/', getURL: async (url) => (url.endsWith(c1Sha) ? null : blobs.get(url.split('/').at(-1)) ?? null) };
    expect(await readCohortReceiptBlob(missingChunkOrigin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: chunkedCard })) }, app, stream)).toBeNull();

    const missingOrigin = { url: 'https://updates.example/', getURL: async () => null };
    expect(await readCohortReceiptBlob(missingOrigin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: card })) }, app, stream)).toBeNull();

    for (const [badCard, needle] of [
      [{ ...card, chunked: false }, 'invalid chunked flag'],
      [{ ...card, url: './cohort receipt.json' }, 'must name an HTTP file on the stream origin'],
      [{ ...card, url: 'https://evil.example/blob' }, 'must name an HTTP file on the stream origin'],
      [{ ...card, url: '../../../../etc/passwd' }, 'climbs above the stream origin'],
      [{ ...card, bytes: MAX_FILE_BYTES + 1 }, `the most is ${MAX_FILE_BYTES}`],
    ]) {
      await expect(readCohortReceiptBlob(origin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: badCard })) }, app, stream))
        .rejects.toThrow(needle);
    }
    expect(requested).toEqual([]);

    const oversizedOrigin = { url: 'https://updates.example/', getURL: async () => Buffer.alloc(MAX_FILE_BYTES + 1) };
    await expect(readCohortReceiptBlob(oversizedOrigin, { bytes: Buffer.from(JSON.stringify({ cohortReceipt: card })) }, app, stream))
      .rejects.toThrow(`the most is ${MAX_FILE_BYTES}`);

    const noSpawn = makeSentinel(dir);
    expect(verifyRetiredHead('', Buffer.from('{}'), null, app, stream).retired).toBe(false);
    const overHead = verifyRetiredHead(noSpawn.script, Buffer.alloc(65_537), null, app, stream);
    expect(overHead.retired).toBe(false);
    expect(overHead.problem).toContain('65536');
    const overReceipt = verifyRetiredHead(noSpawn.script, Buffer.from('{}'), new Uint8Array(MAX_FILE_BYTES + 1), app, stream);
    expect(overReceipt.retired).toBe(false);
    expect(overReceipt.problem).toContain(String(MAX_FILE_BYTES));
    const overChunk = verifyRetiredHead(noSpawn.script, Buffer.from('{}'), { manifest: Buffer.from('{}'), chunks: [new Uint8Array(MAX_FILE_BYTES + 1)] }, app, stream);
    expect(overChunk.retired).toBe(false);
    expect(overChunk.problem).toContain(String(MAX_FILE_BYTES));
    expect(existsSync(noSpawn.marker), 'oversized buffers must be rejected before framing or spawning').toBe(false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

function watchHarness() {
  let listener = null, waitForEvent = null;
  const notify = (kind, line) => {
    if (!waitForEvent) return;
    if (waitForEvent.match(kind, line)) {
      const done = waitForEvent.resolve;
      waitForEvent = null;
      done(line);
    } else if ((kind === 'error' && line.startsWith('push refused:')) || (waitForEvent.failOnPush && kind === 'log' && line.startsWith('pushed '))) {
      const fail = waitForEvent.reject;
      waitForEvent = null;
      fail(new Error(`unexpected ${kind}: ${line}`));
    }
  };
  const nextEvent = (match, { failOnPush = false } = {}) => new Promise((resolveEvent, rejectEvent) => {
    const timer = setTimeout(() => rejectEvent(new Error('timed out waiting for watch event')), 20_000);
    waitForEvent = {
      match,
      failOnPush,
      resolve: (line) => { clearTimeout(timer); resolveEvent(line); },
      reject: (error) => { clearTimeout(timer); rejectEvent(error); },
    };
  });
  return {
    watch: (_dir, _opts, cb) => { listener = cb; },
    onLog: (line) => notify('log', line),
    onError: (line) => notify('error', line),
    nextEvent,
    trigger: (file = 'app.json') => listener('change', file),
  };
}

need('fixture', builtBake())('push --watch pins startup app.id and refuses identity changes before stream discovery', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-watch-appid-'));
  try {
    const keyA = makeEdKey('a');
    const keysDir = join(dir, 'keys');
    mkdirSync(keysDir, { recursive: true });
    writeKey(keysDir, keyA);
    const v1 = bundleOf('id-v1'), v2 = bundleOf('id-v2');
    const makeAppBuild = (appId, bundle) => {
      const inputs = { app: appId, platform: 'ios', store: { L: 'A' }, executors: [], trust: 'production', keys: { a: keyA.pub } };
      return {
        version: 1, trust: 'production',
        compat: { id: compatDigest(inputs), target: 'aarch64-apple-ios', inputs },
        graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
        binary: { sha256: '0'.repeat(64) },
      };
    };
    const buildA = makeAppBuild('com.exact.app-a', v1), buildB = makeAppBuild('com.exact.app-b', v1);
    const streamA = { channel: 'prod', compatibilityId: buildA.compat.id };
    const streamB = { channel: 'prod', compatibilityId: buildB.compat.id };
    const manifest = { deploy: { signing: { key: 'a', keys: { a: keyA.pub } } } };
    const appA = { id: 'com.exact.app-a', name: 'shared', displayName: 'App A', dir, target: dir, manifest };
    const appB = { id: 'com.exact.app-b', name: 'shared', displayName: 'App B', dir, target: dir, manifest };
    const origin = memoryOrigin();
    await publishStream({
      origin, app: appA, signer: keyA.signer, row: { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle' },
      bundle: v1, compat: buildA.compat, build: buildA, release: 'r-a1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });
    await publishStream({
      origin, app: appB, signer: keyA.signer, row: { kind: 'stream', platform: 'ios', ...streamB, action: 'bundle' },
      bundle: v1, compat: buildB.compat, build: buildB, release: 'r-b1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });

    let listCalls = 0, headCalls = 0, currentApp = appA, currentBundle = v1, seq = 0;
    const baseList = origin.list, baseHead = origin.head;
    origin.list = async (...args) => { listCalls++; return baseList(...args); };
    origin.head = async (...args) => { headCalls++; return baseHead(...args); };

    const wh = watchHarness();
    const { pusher } = makePusher({
      app: appA, resolveApp: () => currentApp, origin, builds: [], getBundle: () => currentBundle,
      keysDir, nextRelease: () => `r-id-${++seq}`, watch: wh.watch, onLog: wh.onLog, onError: wh.onError,
    });
    const ready = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
    pusher({ _: ['shared'], origin: 'memory://origin', keys: keysDir, watch: true });
    await ready;

    // Switching branches in the same directory to another app sharing origin + signing key refuses before discovery.
    origin.puts.length = 0;
    listCalls = 0;
    headCalls = 0;
    currentApp = appB;
    currentBundle = v2;
    const refused = wh.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'), { failOnPush: true });
    wh.trigger('app.json');
    const refusalLine = await refused;
    expect(refusalLine).toContain('com.exact.app-a');
    expect(refusalLine).toContain('com.exact.app-b');
    expect(listCalls).toBe(0);
    expect(headCalls).toBe(0);
    expect(origin.puts).toEqual([]);
    expect((await baseHead(streamB)).json.stream.seq).toBe(1);

    // Switching back to app A resumes cleanly on app A's stream only.
    currentApp = appA;
    currentBundle = v2;
    const resumed = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await resumed;
    expect((await baseHead(streamA)).json.stream.seq).toBe(2);
    expect((await baseHead(streamA)).json.plan.sha256).toBe(v2.plan.sha256);
    expect((await baseHead(streamB)).json.stream.seq).toBe(1);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

need('fixture', builtBake())('push --watch --origin <dir> pins the directory startup public URL for receipt cards across channel edits', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-watch-dirurl-'));
  try {
    const originDir = join(dir, 'origin');
    const keysDir = join(dir, 'keys');
    mkdirSync(originDir, { recursive: true });
    mkdirSync(keysDir, { recursive: true });
    const keyA = makeEdKey('a'), keyB = makeEdKey('b');
    writeKey(keysDir, keyA);
    writeKey(keysDir, keyB);
    const v1 = bundleOf('dirurl-v1'), v2 = bundleOf('dirurl-v2'), v3 = bundleOf('dirurl-v3');
    const buildA = makeBuild(keyA, v1), buildB = makeBuild(keyB, v1);
    const streamA = { channel: 'prod', compatibilityId: buildA.compat.id };
    const streamB = { channel: 'prod', compatibilityId: buildB.compat.id };
    const appBase = { id: 'com.exact.rotate', name: 'rotate', displayName: 'Rotate', dir, target: dir };
    const appStart = { ...appBase, manifest: { deploy: { channels: { prod: 'https://updates-a.example/sub' }, signing: { key: 'a', keys: { a: keyA.pub } } } } };

    // Publish stream A to DirectoryOrigin, then rewrite its head with an absolute same-origin receipt URL under updates-a.example/sub.
    const dirOrigin = new DirectoryOrigin(originDir);
    await publishStream({
      origin: dirOrigin, app: appStart, signer: keyA.signer, row: { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle' },
      bundle: v1, compat: buildA.compat, build: buildA, release: 'r-dir-1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });
    const head1 = (await dirOrigin.head(streamA)).json;
    const absUrl = `https://updates-a.example/sub/.exact/blobs/${head1.cohortReceipt.sha256}`;
    const unsigned = { ...head1, cohortReceipt: { ...head1.cohortReceipt, url: absUrl } };
    delete unsigned.signature;
    const signedHead = { ...unsigned, signature: keyA.signer.sign(unsigned) };
    await dirOrigin.putHead(streamA, Buffer.from(`${JSON.stringify(signedHead)}\n`), { previousDigest: (await dirOrigin.head(streamA)).sha256 });
    writeFileSync(join(originDir, `${streamPath(streamA)}/releases/r-dir-1.json`), `${JSON.stringify({ envelope: signedHead })}\n`);

    let currentApp = appStart, currentBuilds = [], currentBundle = v1, seq = 1;
    const wh = watchHarness();
    const { pusher, logs } = makePusher({
      app: appStart, resolveApp: () => currentApp, getBuilds: () => currentBuilds, getBundle: () => currentBundle,
      keysDir, channelOrigin, openOrigin, nextRelease: () => `r-dir-${++seq}`,
      watch: wh.watch, onLog: wh.onLog, onError: wh.onError,
    });
    const ready = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
    pusher({ _: ['rotate'], origin: originDir, keys: keysDir, watch: true });
    await ready;
    expect((await dirOrigin.head(streamA)).json.cohortReceipt.url).toBe(absUrl);

    // Changing deploy.channels.prod to another HTTPS URL keeps the startup public URL pinned for card checks.
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'https://updates-b.example/other' }, signing: { key: 'a', keys: { a: keyA.pub } } } } };
    currentBundle = v2;
    const published = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await published;
    const head2 = (await dirOrigin.head(streamA)).json;
    expect(head2.stream.seq).toBe(2);
    expect(head2.plan.sha256).toBe(v2.plan.sha256);
    expect(head2.cohortReceipt.url).toBe(absUrl);

    // Rotating to key B under the edited channel URL still proves stream A retired via readCohortReceiptBlob using the pinned startup URL.
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'https://updates-b.example/other' }, signing: { key: 'b', keys: { b: keyB.pub } } } } };
    currentBuilds = [buildB];
    currentBundle = v3;
    const rotated = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await rotated;
    expect(logs.some((l) => l.includes(`ios ${streamA.compatibilityId.slice(0, 8)} — frozen:`) && l.includes('(keys)'))).toBe(true);
    expect((await dirOrigin.head(streamA)).json.stream.seq).toBe(2);
    expect((await dirOrigin.head(streamB)).json.stream.seq).toBe(1);
    expect((await dirOrigin.head(streamB)).json.plan.sha256).toBe(v3.plan.sha256);

    // Conversely, a card naming the edited channel URL (not the startup URL) is still rejected as cross-origin.
    const headB = await dirOrigin.head(streamB);
    const badCardB = { ...headB.json, cohortReceipt: { ...headB.json.cohortReceipt, url: `https://updates-b.example/other/.exact/blobs/${headB.json.cohortReceipt.sha256}` } };
    delete badCardB.signature;
    await dirOrigin.putHead(streamB, Buffer.from(`${JSON.stringify({ ...badCardB, signature: keyB.signer.sign(badCardB) })}\n`), { previousDigest: headB.sha256 });
    const crossOrigin = wh.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'), { failOnPush: true });
    wh.trigger('app.json');
    expect(await crossOrigin).toContain('must name an HTTP file on the stream origin');
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

need('fixture', builtBake())('push --watch ignores formatting-only deploy.signing reordering and avoids reloading an unavailable PEM', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-push-watch-reorder-'));
  const server = startAppDropServer();
  const prevOrigin = process.env.EXACT_APPDROP_ORIGIN;
  const prevXdg = process.env.XDG_CACHE_HOME;
  process.env.EXACT_APPDROP_ORIGIN = server.base;
  process.env.XDG_CACHE_HOME = join(dir, 'cache');
  try {
    const keyA = makeEdKey('a'), keyA2 = makeEdKey('a'), keyB = makeEdKey('b'), keyC = makeEdKey('c');
    const keysDir = join(dir, 'keys');
    mkdirSync(keysDir, { recursive: true });
    writeKey(keysDir, keyA);
    writeKey(keysDir, keyB);
    const idA = sha256(Buffer.from(keyA.pub, 'base64')).slice(0, 32);
    const idB = sha256(Buffer.from(keyB.pub, 'base64')).slice(0, 32);
    const urlA = `${server.base}/u/${idA}`, urlB = `${server.base}/u/${idB}`;
    const v1 = bundleOf('ord-v1'), v2 = bundleOf('ord-v2'), v3 = bundleOf('ord-v3'), v4 = bundleOf('ord-v4');
    const buildFor = (keys, bundle) => {
      const inputs = { app: 'com.exact.rotate', platform: 'ios', store: { L: 'A' }, executors: [], trust: 'production', keys };
      return {
        version: 1, trust: 'production',
        compat: { id: compatDigest(inputs), target: 'aarch64-apple-ios', inputs },
        graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
        binary: { sha256: '0'.repeat(64) },
      };
    };
    const buildAB = buildFor({ a: keyA.pub, b: keyB.pub }, v1);
    const buildABC = buildFor({ a: keyA.pub, b: keyB.pub, c: keyC.pub }, v1);
    const buildB = buildFor({ b: keyB.pub }, v1);
    const streamAB = { channel: 'prod', compatibilityId: buildAB.compat.id };
    const streamABC = { channel: 'prod', compatibilityId: buildABC.compat.id };
    const streamB = { channel: 'prod', compatibilityId: buildB.compat.id };
    const appBase = { id: 'com.exact.rotate', name: 'rotate', displayName: 'Rotate', dir, target: dir };
    const appStart = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'a', keys: { a: keyA.pub, b: keyB.pub } } } } };
    const appBOnly = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'b', keys: { b: keyB.pub } } } } };
    const originA = new AppDropOrigin(urlA).useSigner(loadSigner(appStart, keysDir), appStart.manifest);
    const originB = new AppDropOrigin(urlB).useSigner(loadSigner(appBOnly, keysDir), appBOnly.manifest);
    await publishStream({
      origin: originA, app: appStart, signer: loadSigner(appStart, keysDir), row: { kind: 'stream', platform: 'ios', ...streamAB, action: 'bundle' },
      bundle: v1, compat: buildAB.compat, build: buildAB, release: 'r-ord-1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });
    await publishStream({
      origin: originB, app: appBOnly, signer: loadSigner(appBOnly, keysDir), row: { kind: 'stream', platform: 'ios', ...streamB, action: 'bundle' },
      bundle: v1, compat: buildB.compat, build: buildB, release: 'r-ord-b1', snapshot: {}, opts: { keys: keysDir }, log() {},
    });

    let loadSignerCalls = 0, appdropOriginCalls = 0;
    let currentApp = appStart, currentBuilds = [], currentBundle = v1, seq = 1;
    const wh = watchHarness();
    const { pusher } = makePusher({
      app: appStart, resolveApp: () => currentApp, getBuilds: () => currentBuilds, getBundle: () => currentBundle,
      keysDir, channelOrigin, openOrigin, nextRelease: () => `r-ord-${++seq}`,
      loadSigner: (...args) => { loadSignerCalls++; return loadSigner(...args); },
      appdropOrigin: (...args) => { appdropOriginCalls++; return appdropOrigin(...args); },
      watch: wh.watch, onLog: wh.onLog, onError: wh.onError,
    });
    const ready = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('watching '));
    pusher({ _: ['rotate'], keys: keysDir, watch: true });
    await ready;
    expect(loadSignerCalls).toBe(1);

    // Remove a.pem after startup so any reload of signer 'a' fails immediately.
    unlinkSync(join(keysDir, 'a.pem'));
    loadSignerCalls = 0;
    appdropOriginCalls = 0;
    server.puts.length = 0;

    // 1. Formatting-only reordering of key/keys and entries inside keys succeeds with zero signer/AppDrop reloads.
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { keys: { b: keyB.pub, a: keyA.pub }, key: 'a' } } } };
    currentBundle = v2;
    const reordered = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await reordered;
    expect(loadSignerCalls).toBe(0);
    expect(appdropOriginCalls).toBe(0);
    expect((await originA.head(streamAB)).json.stream.seq).toBe(2);
    expect((await originA.head(streamAB)).json.plan.sha256).toBe(v2.plan.sha256);

    // 2. Adding a non-selected Ed25519 key keeps the loaded signer without reading a.pem or recomputing the AppDrop URL.
    server.puts.length = 0;
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'a', keys: { c: keyC.pub, a: keyA.pub, b: keyB.pub } } } } };
    currentBuilds = [buildABC];
    currentBundle = v3;
    const addedOther = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await addedOther;
    expect(loadSignerCalls).toBe(0);
    expect(appdropOriginCalls).toBe(0);
    expect((await originA.head(streamABC)).json.stream.seq).toBe(1);
    expect((await originA.head(streamABC)).json.plan.sha256).toBe(v3.plan.sha256);

    // 3. Adding a composite key beside the unchanged selected key still refuses on AppDrop.
    const compPub = JSON.parse(readFileSync(resolve(ROOT, 'update/tests/it/fixtures/trust/bun-composite-head.json'), 'utf8')).publicKey;
    server.puts.length = 0;
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'a', keys: { a: keyA.pub, comp: compPub } } } } };
    const compRefused = wh.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'), { failOnPush: true });
    wh.trigger('app.json');
    expect(await compRefused).toContain('Ed25519');
    expect(loadSignerCalls).toBe(0);
    expect(server.puts).toEqual([]);

    // 4. Changing the selected key's public key (same keyId 'a') reloads signer and refuses because a.pem is absent.
    server.puts.length = 0;
    currentApp = { ...appBase, manifest: { deploy: { channels: { prod: 'appdrop' }, signing: { key: 'a', keys: { a: keyA2.pub } } } } };
    const pubChanged = wh.nextEvent((kind, line) => kind === 'error' && line.startsWith('push refused:'), { failOnPush: true });
    wh.trigger('app.json');
    expect(await pubChanged).toContain('no signing key at');
    expect(loadSignerCalls).toBe(1);
    expect(appdropOriginCalls).toBe(1);
    expect(server.puts).toEqual([]);

    // 5. Switching selected key to 'b' (whose b.pem is present) reloads signer and moves the key-derived AppDrop URL to /u/<idB>.
    server.puts.length = 0;
    currentApp = appBOnly;
    currentBuilds = [];
    currentBundle = v4;
    const switchedB = wh.nextEvent((kind, line) => kind === 'log' && line.startsWith('pushed '));
    wh.trigger('app.json');
    await switchedB;
    expect(loadSignerCalls).toBe(2);
    expect(appdropOriginCalls).toBe(2);
    expect(server.puts.some((p) => p.startsWith(`${idB}/`))).toBe(true);
    expect((await originB.head(streamB)).json.stream.seq).toBe(2);
    expect((await originB.head(streamB)).json.plan.sha256).toBe(v4.plan.sha256);
  } finally {
    server.stop();
    if (prevOrigin === undefined) delete process.env.EXACT_APPDROP_ORIGIN;
    else process.env.EXACT_APPDROP_ORIGIN = prevOrigin;
    if (prevXdg === undefined) delete process.env.XDG_CACHE_HOME;
    else process.env.XDG_CACHE_HOME = prevXdg;
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
