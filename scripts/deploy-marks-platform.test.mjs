// Platform durability, AppDrop, Win32 write-through replacement, lock hardening, and CLI/preflight
// tests for the publisher's per-stream sequence mark (LLP 1030.000 D3 item 5, expo/exact#3148).
import { expect, test } from 'bun:test';
import { generateKeyPairSync, sign } from 'node:crypto';
import { chmodSync, existsSync, linkSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, truncateSync, unlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { classify, renderTable } from './deploy.mjs';
import { cohortReceipt, nextSeq, originFloor } from './deploy-heads.mjs';
import { behindMarkNotice, markPath, needsMarkAdvance, readMark, recordCurrentMark, reserveMark, resolveKeysDir, verifyMarksWritable } from './deploy-marks.mjs';
import { compatibilityId as compatDigest } from './app.mjs';
import { Refusal, canonicalBytes, loadSigner, stringifyExactJson } from './deploy-signing.mjs';
import { headChanges, publishStream, streamHead, streamHeadValidator, streams, sunsetFor, validateCohort } from './publisher.mjs';
import { streamBundle } from './texture-families.mjs';
import { AppDropOrigin, OriginUnavailable, appdropOrigin, channelOf, checkAppdropSigning, sha256, streamPath, validateChannel } from './origin.mjs';
import { within } from './paths.mjs';

const PUSH_SOURCE = readFileSync(fileURLToPath(new URL('./push.mjs', import.meta.url)), 'utf8');
const DEPLOY_SOURCE = readFileSync(fileURLToPath(new URL('./deploy.mjs', import.meta.url)), 'utf8');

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

function makeFixture(id) {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const raw = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
  const app = { id, name: 'marks', displayName: 'Marks', manifest: { deploy: { signing: { key: 'test', keys: { test: raw } } } } };
  const signer = { keyId: 'test', sign: (head) => ({ keyId: 'test', ed25519: sign(null, canonicalBytes(head), privateKey).toString('base64') }) };
  const inputs = { app: id, platform: 'ios', store: { L: 'A' }, executors: [], trust: 'production', keys: { test: raw } };
  const stream = { channel: 'prod', compatibilityId: compatDigest(inputs) };
  const row = { kind: 'stream', platform: 'ios', ...stream, action: 'bundle', changes: [] };
  const bundleOf = (text) => {
    const bytes = Buffer.from(text);
    return { plan: { bytes, sha256: sha256(bytes), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
  };
  const buildOf = (bundle) => ({
    version: 1, trust: 'production',
    compat: { id: stream.compatibilityId, target: 'aarch64-apple-ios', inputs },
    graph: { version: 1, sources: {}, artifacts: [{ name: 'app.plan', requires: {}, sha256: bundle.plan.sha256, bytes: bundle.plan.bytes.length }] },
    binary: { sha256: '0'.repeat(64) },
  });
  return { privateKey, raw, app, signer, stream, row, bundleOf, buildOf, compatDigest };
}

function memoryOrigin() {
  const files = new Map();
  const origin = {
    kind: 'memory', writable: true, files, writes: 0, describe: () => 'memory://origin',
    get: async (path) => files.get(path) ?? null,
    list: async (prefix) => {
      const names = new Set(), head = `${prefix}/`;
      for (const key of files.keys()) if (key.startsWith(head)) names.add(key.slice(head.length).split('/', 1)[0]);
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

function makePusher({ app, origin, keys, streamCandidates, streams: listStreams, readBuilds, logs = [], errors = [], release = 'r-push', watch: watchFn = () => {}, onLog, onError }) {
  const bindings = {
    spawnSync: () => ({ status: 0, stdout: '0'.repeat(40) }),
    ROOT: resolve(import.meta.dir, '..'),
    existsSync, realpathSync, watch: watchFn, homedir, resolve, relative,
    Refusal, refuse: (m) => { throw new Refusal(m); },
    originFloor, needsMarkAdvance, readMark, resolveKeysDir, verifyMarksWritable,
    loadSigner, binaryCommand: () => 'a new binary', defaultRelease: () => (typeof release === 'function' ? release() : release),
    headChanges, publishStream, streamHeadValidator, validateCohort, publishTools: () => ({}), streamCandidates, streams: listStreams, sunsetFor,
    classifyArtifacts: () => ({ bundle: true }), readBuilds,
    resolveApp: () => app, requireReleasePins() {}, RustBaker: class { close() {} },
    appdropOrigin, channelOf, channelOrigin: () => 'memory://origin', checkAppdropSigning, openOrigin: () => origin, validateChannel,
    process: { env: { EXACT_SIGNING_KEY_DIR: keys } },
    console: {
      log: (...args) => { const line = args.join(' '); logs.push(line); onLog?.(line); },
      error: (...args) => { const line = args.join(' '); errors.push(line); onError?.(line); },
    },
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

function startAppDropServer(keyId) {
  const files = new Map(), prefix = `/u/${keyId}/`;
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const { pathname } = new URL(req.url);
      if (!pathname.startsWith(prefix)) return new Response('not found', { status: 404 });
      const rel = pathname.slice(prefix.length);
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
        return Response.json({ written });
      }
      return new Response('method not allowed', { status: 405 });
    },
  });
  return { url: `http://127.0.0.1:${server.port}/u/${keyId}`, files, stop: () => server.stop(true) };
}

test('hard-linked .lock refuses without truncating mark, nextSeq ignores mark override, and signing errors emit notices', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-r5-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf, compatDigest } = makeFixture('com.exact.r5');
    const origin = memoryOrigin();
    const file = markPath(keys, app, stream), lockFile = `${file}.lock`;
    mkdirSync(dirname(file), { recursive: true });

    // 1. Hard-linked .lock -> mark (1000) refuses before locking or writing; mark stays 1000 and origin gets zero writes.
    writeFileSync(file, '1000\n');
    linkSync(file, lockFile);
    const bundle = bundleOf('v1'), build = buildOf(bundle);
    let signed = 0;
    const countingSigner = { keyId: signer.keyId, sign: (h) => { signed++; return signer.sign(h); } };
    await expectRefusalAsync(verifyMarksWritable(keys, app, [stream]), lockFile);
    await expectRefusalAsync(reserveMark(keys, app, stream, { originSeq: 1 }, () => { signed++; }), lockFile);
    await expectRefusalAsync(recordCurrentMark(keys, app, stream, 1000, { authenticated: true }), lockFile);
    await expectRefusalAsync(publishStream({
      origin, row, bundle, compat: build.compat, app, signer: countingSigner, release: 'r-hardlink',
      snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
    }), lockFile);
    expect(readFileSync(file, 'utf8')).toBe('1000\n');
    expect(readMark(keys, app, stream)).toBe(1000);
    expect(signed).toBe(0);
    expect(origin.writes).toBe(0);
    rmSync(lockFile);

    // Normal reservation leaves .lock empty (never truncating or writing PID).
    expect((await reserveMark(keys, app, stream, { originSeq: 1 })).seq).toBe(1001);
    expect(statSync(lockFile).size).toBe(0);

    // 2. nextSeq ignores any mark override and always reads the durable floor.
    const stream2 = { channel: 'prod', compatibilityId: 'b'.repeat(32) };
    const file2 = markPath(keys, app, stream2);
    mkdirSync(dirname(file2), { recursive: true });
    writeFileSync(file2, '4\n');
    expect(await nextSeq(origin, app, stream2, { seq: 3 }, 'the head', 0, { keys })).toBe(5);
    expect(await nextSeq(origin, app, stream2, { seq: 3 }, 'the head', 0, { keys, mark: null })).toBe(5);
    expect(await nextSeq(origin, app, stream2, { seq: 3 }, 'the head', 0, { keys, mark: 0 })).toBe(5);

    // 3. Signing error after durable mark write still emits the one-time first-use notice (and rollback notice).
    const inputs3 = { ...build.compat.inputs, tag: 3 };
    const stream3 = { channel: 'prod', compatibilityId: compatDigest(inputs3) };
    const row3 = { ...row, compatibilityId: stream3.compatibilityId };
    const head3 = streamHead({ app, bundle, stream: stream3, seq: 3, release: 'r3' });
    head3.cohort = cohortReceipt({ ...build, compat: { ...build.compat, id: stream3.compatibilityId, inputs: inputs3 } });
    head3.signature = await signer.sign(head3);
    origin.files.set(`${streamPath(stream3)}/exact.json`, Buffer.from(JSON.stringify(head3)));
    origin.files.set(`${streamPath(stream3)}/releases/r3.json`, Buffer.from(JSON.stringify({ envelope: head3 })));
    const firstNotices = [], behindNotices = [];
    const failingSigner = { keyId: signer.keyId, sign: () => { throw new Error('HSM unavailable'); } };
    const failPub = (release, notices) => publishStream({
      origin, row: row3, bundle: bundleOf('v2'), compat: { ...build.compat, id: stream3.compatibilityId, inputs: inputs3 },
      app, signer: failingSigner, release, snapshot: { commit: '0'.repeat(40), dirty: true },
      opts: { keys }, log() {}, onNotice: (n) => notices.push(n),
    });
    await expect(failPub('r-signfail', firstNotices)).rejects.toThrow('HSM unavailable');
    expect(readMark(keys, app, stream3)).toBe(4);
    expect(firstNotices).toHaveLength(1);
    expect(firstNotices[0]).toContain('no record of signing this stream');
    expect(origin.writes).toBe(0);

    await expect(failPub('r-signfail2', behindNotices)).rejects.toThrow('HSM unavailable');
    expect(readMark(keys, app, stream3)).toBe(5);
    expect(behindNotices).toEqual([behindMarkNotice(stream3, 3, 4, 5)]);
    expect(origin.writes).toBe(0);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 600_000);

test('AppDrop publish enforces the durable mark with an isolated cache and hardened Win32 lock', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-appdrop-'));
  const cache = join(keys, 'cache');
  const prevXdg = process.env.XDG_CACHE_HOME;
  const { privateKey, raw, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.appdrop');
  const server = startAppDropServer(sha256(Buffer.from(raw, 'base64')).slice(0, 32));
  process.env.XDG_CACHE_HOME = cache;
  try {
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    const signer = loadSigner(app, keys), origin = new AppDropOrigin(server.url).useSigner(signer), base = streamPath(stream);
    const publish = (text, release) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release, build,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
      });
    };
    await verifyMarksWritable(keys, app, [stream], { signer });
    expect((await publish('v1', 'r1')).seq).toBe(1);
    const head1 = Buffer.from(server.files.get(`${base}/exact.json`));
    expect((await publish('v2', 'r2')).seq).toBe(2);
    expect((await publish('v3', 'r3')).seq).toBe(3);
    server.files.set(`${base}/exact.json`, head1);
    server.files.delete(`${base}/releases/r2.json`);
    server.files.delete(`${base}/releases/r3.json`);
    const pub4 = await publish('v1', 'r4');
    expect(pub4.seq).toBe(4);
    expect(pub4.notes).toEqual([behindMarkNotice(stream, 1, 3, 4)]);
    expect(readMark(keys, app, stream)).toBe(4);
    if (process.platform !== 'win32') {
      // On POSIX hosts, also verify host/web/build-lock.mjs's Win32 kernel32.dll lock hardening via FFI stub.
      const lockFile = join(keys, 'win.lock');
      const lockUrl = pathToFileURL(resolve(import.meta.dir, '../host/web/build-lock.mjs')).href;
      const winScript = `
        import * as fs from 'node:fs';
        Object.defineProperty(process, 'platform', { value: 'win32' });
        const decodeW = (buf) => { const s = Buffer.from(buf).toString('utf16le'); const z = s.indexOf('\\0'); return z >= 0 ? s.slice(0, z) : s; };
        let nextH = 100n, lastErr = 0, forceAttrs = 0x80, forceLinks = 1, failLock = 0;
        const handles = new Map(), log = { lockFlags: [], lockWrites: 0 };
        globalThis.__testFfi = { dlopen: () => ({ symbols: {
          CreateFileW(pBuf, access, _s, _sec, disp, flags) {
            const p = decodeW(pBuf); log.lockFlags.push(flags);
            try {
              const fd = fs.openSync(p, disp === 4 ? fs.constants.O_CREAT | fs.constants.O_RDWR : fs.constants.O_RDONLY, 0o600), h = nextH++;
              handles.set(h, { p, fd }); return h;
            } catch (e) { lastErr = e.code === 'ENOENT' ? 2 : 5; return 0xffffffffffffffffn; }
          },
          GetFileInformationByHandle(_h, out) {
            const v = new DataView(out.buffer);
            v.setUint32(0, forceAttrs, true); v.setUint32(40, forceLinks, true); return 1;
          },
          LockFileEx() { if (failLock) { lastErr = failLock; return 0; } return 1; },
          WriteFile() { log.lockWrites++; return 1; },
          SetEndOfFile() { log.lockWrites++; return 1; },
          CloseHandle(h) { const e = handles.get(BigInt(h)); handles.delete(BigInt(h)); fs.closeSync(e.fd); return 1; },
          GetLastError: () => lastErr,
        } }), read: { i32: () => 0 } };
        Bun.plugin({ name: 'stub-win32-lock', setup(b) {
          b.onLoad({ filter: /build-lock\\.mjs$/ }, ({ path }) => ({
            contents: fs.readFileSync(path, 'utf8').replaceAll("import.meta.require('bun:ffi')", 'globalThis.__testFfi'),
            loader: 'js',
          }));
        } });
        const { takeLock } = await import(${JSON.stringify(lockUrl)});
        const lockFile = ${JSON.stringify(lockFile)};
        const release = takeLock(lockFile, { noFollow: true, writePid: false }); release();
        const cap = (fn) => { try { fn(); return null; } catch (e) { return e.message; } };
        forceAttrs = 0x480; const reparseErr = cap(() => takeLock(lockFile, { noFollow: true, writePid: false }));
        forceAttrs = 0x10; const dirErr = cap(() => takeLock(lockFile, { noFollow: true, writePid: false }));
        forceAttrs = 0x80; forceLinks = 2; const linksErr = cap(() => takeLock(lockFile, { noFollow: true, writePid: false }));
        forceLinks = 1; failLock = 5; const deniedErr = cap(() => takeLock(lockFile, { noFollow: true, writePid: false }));
        console.log(JSON.stringify({ log, reparseErr, dirErr, linksErr, deniedErr, openHandles: handles.size }));
      `;
      const proc = Bun.spawn([process.execPath, '--eval', winScript], { env: { ...process.env, XDG_CACHE_HOME: cache }, stdout: 'pipe', stderr: 'pipe' });
      const [exitCode, stdout, stderr] = await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
      expect(exitCode, stderr).toBe(0);
      const out = JSON.parse(stdout);
      expect(out.log.lockWrites).toBe(0);
      expect(out.log.lockFlags.every((f) => f === 0x200080)).toBe(true);
      expect(out.reparseErr).toContain('reparse point');
      expect(out.dirErr).toContain('not a regular file');
      expect(out.linksErr).toContain('multiple links');
      expect(out.deniedErr).toContain('Win32 error 5');
      expect(out.openHandles).toBe(0);
    }
  } finally {
    server.stop();
    if (prevXdg === undefined) delete process.env.XDG_CACHE_HOME; else process.env.XDG_CACHE_HOME = prevXdg;
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('ENOSPC after preflight and flush/fsync EINVAL refuse before signing or uploading any blob', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-durable-'));
  try {
    const { app, stream, buildOf, bundleOf } = makeFixture('com.exact.durable');
    const file = markPath(keys, app, stream);
    const urlOf = (name) => pathToFileURL(resolve(import.meta.dir, name)).href;
    const runCase = (mode) => {
      const script = `
        import { mock } from 'bun:test';
        import * as fs from 'node:fs';
        const mode = ${JSON.stringify(mode)};
        let failReserve = false;
        const fsUrl = ${JSON.stringify(urlOf('filesystem.mjs'))};
        const origFsHelper = await import(fsUrl);
        const realFilesystem = origFsHelper.filesystem;
        if (mode === 'enospc' || mode === 'fs-einval') {
          mock.module(fsUrl, () => ({
            ...origFsHelper,
            filesystem(input) {
              if (mode === 'enospc' && input.op === 'put' && failReserve) throw Object.assign(new Error('no space left'), { code: 'ENOSPC' });
              if (mode === 'fs-einval' && input.op === 'put') throw Object.assign(new Error('invalid argument'), { code: 'EINVAL' });
              return realFilesystem(input);
            },
          }));
        } else {
          const origFsync = fs.fsyncSync, origFstat = fs.fstatSync;
          mock.module('node:fs', () => ({ ...fs, fsyncSync(fd) { if (origFstat(fd).isDirectory()) throw Object.assign(new Error('invalid argument'), { code: 'EINVAL' }); return origFsync(fd); } }));
        }
        const marks = await import(${JSON.stringify(urlOf('deploy-marks.mjs'))});
        const { publishStream } = await import(${JSON.stringify(urlOf('publisher.mjs'))});
        const { Refusal } = await import(${JSON.stringify(urlOf('deploy-signing.mjs'))});
        const app = { id: ${JSON.stringify(app.id)}, displayName: 'Durable', manifest: ${JSON.stringify(app.manifest)} };
        const stream = ${JSON.stringify(stream)}, keysDir = ${JSON.stringify(keys)};
        const row = { kind: 'stream', platform: 'ios', ...stream, action: 'bundle', changes: [] };
        const bundle = { plan: { bytes: Buffer.from('plan'), sha256: '0'.repeat(64), formatVersion: 4, kernelSchema: '0'.repeat(16) }, assets: [] };
        let writes = 0, signed = 0;
        const origin = { kind: 'memory', writable: true, describe: () => 'memory://durable', get: async () => null, list: async () => [], head: async () => null, withLock: async (_s, fn) => fn(), put: async () => { writes++; return 'written'; }, putHead: async () => { writes++; } };
        const signer = { keyId: 'test', sign: () => { signed++; return { keyId: 'test', ed25519: Buffer.alloc(64).toString('base64') }; } };
        const cap = (fn) => { try { fn(); return null; } catch (e) { return { refusal: e instanceof Refusal, message: e.message }; } };
        const capAsync = async (fn) => { try { await fn(); return null; } catch (e) { return { refusal: e instanceof Refusal, message: e.message }; } };
        const pub = () => capAsync(() => publishStream({ origin, row, bundle, compat: ${JSON.stringify(buildOf(bundleOf('plan')).compat)}, app, signer, release: 'r-' + mode, snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: keysDir }, log() {} }));
        if (mode === 'enospc') { await marks.verifyMarksWritable(keysDir, app, [stream]); failReserve = true; console.log(JSON.stringify({ pubErr: await pub(), writes, signed })); }
        else console.log(JSON.stringify({ checkErr: await capAsync(() => marks.verifyMarksWritable(keysDir, app, [stream])), resErr: await capAsync(() => marks.reserveMark(keysDir, app, stream, { originSeq: 0 }, () => { signed++; })), pubErr: await pub(), writes, signed }));
      `;
      const proc = Bun.spawnSync([process.execPath, '--eval', script], { stdout: 'pipe', stderr: 'pipe' });
      expect(proc.exitCode, proc.stderr.toString()).toBe(0);
      return JSON.parse(proc.stdout.toString());
    };
    const fsEinval = runCase('fs-einval');
    for (const err of [fsEinval.checkErr, fsEinval.resErr, fsEinval.pubErr]) {
      expect(err?.refusal).toBe(true);
      expect(err?.message).toContain(file);
      expect(err?.message).toContain('EINVAL');
    }
    expect(fsEinval.writes).toBe(0);
    expect(fsEinval.signed).toBe(0);
    if (process.platform !== 'win32') {
      rmSync(join(keys, 'floors'), { recursive: true, force: true });
      const posixEinval = runCase('posix-einval');
      for (const err of [posixEinval.checkErr, posixEinval.resErr, posixEinval.pubErr]) {
        expect(err?.refusal).toBe(true);
        expect(err?.message).toContain(file);
        expect(err?.message).toContain('EINVAL');
      }
      expect(posixEinval.writes).toBe(0);
      expect(posixEinval.signed).toBe(0);
    }
    rmSync(join(keys, 'floors'), { recursive: true, force: true });
    const enospc = runCase('enospc');
    expect(enospc.pubErr?.refusal).toBe(true);
    expect(enospc.pubErr?.message).toContain(file);
    expect(enospc.pubErr?.message).toContain('ENOSPC');
    expect(enospc.writes).toBe(0);
    expect(enospc.signed).toBe(0);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
}, 20_000);

test('loaded signer binds its mark directory and refuses a conflicting opts.keys before signing', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-signer-bind-'));
  const dirA = join(root, 'keys-a'), dirB = join(root, 'keys-b'), missingB = join(root, 'keys-missing');
  const linkA = join(root, 'keys-a-link');
  mkdirSync(dirA); mkdirSync(dirB);
  if (process.platform !== 'win32') symlinkSync(dirA, linkA);
  const prevEnv = process.env.EXACT_SIGNING_KEY_DIR;
  try {
    const { privateKey, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.bind');
    writeFileSync(join(dirA, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    const loaded = loadSigner(app, dirA);
    const origin = memoryOrigin(), base = streamPath(stream);
    let signed = 0;
    const signer = { ...loaded, sign: (h) => { signed++; return loaded.sign(h); } };
    const pub = (text, release, opts = {}) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer, release, build,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts, log() {},
      });
    };
    expect((await pub('v1', 'r1', { keys: dirA })).seq).toBe(1);
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    expect((await pub('v2', 'r2', { keys: dirA })).seq).toBe(2);
    expect((await pub('v3', 'r3', { keys: dirA })).seq).toBe(3);
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r2.json`);
    origin.files.delete(`${base}/releases/r3.json`);

    // Conflicting explicit keys directory (existing empty dirB or nonexistent missingB) refuses before signing.
    signed = 0;
    const writesBefore = origin.writes;
    for (const conflict of [dirB, missingB]) {
      expectRefusal(() => resolveKeysDir(conflict, signer), 'does not match');
      await expectRefusalAsync(verifyMarksWritable(conflict, app, [stream], { signer }), 'does not match');
      await expectRefusalAsync(pub('v4', 'r-conflict', { keys: conflict }), 'does not match');
    }
    expectRefusal(() => resolveKeysDir(dirA, { keysDir: dirA, path: join(dirB, 'test.pem') }), 'does not match');
    expect(signed).toBe(0);
    expect(origin.writes).toBe(writesBefore);
    expect(readdirSync(dirB)).toEqual([]);
    expect(existsSync(missingB)).toBe(false);

    // Omitted opts.keys (even when EXACT_SIGNING_KEY_DIR points to dirB) stays bound to dirA and signs seq 4.
    process.env.EXACT_SIGNING_KEY_DIR = dirB;
    const pub4 = await pub('v4', 'r4', {});
    expect(pub4.seq).toBe(4);
    expect(readMark(dirA, app, stream)).toBe(4);
    expect(readdirSync(dirB)).toEqual([]);

    // A symlinked alias of dirA matches and continues at seq 5.
    if (process.platform !== 'win32') {
      expect((await pub('v5', 'r5', { keys: linkA })).seq).toBe(5);
      expect(readMark(dirA, app, stream)).toBe(5);
    }
  } finally {
    if (prevEnv === undefined) delete process.env.EXACT_SIGNING_KEY_DIR; else process.env.EXACT_SIGNING_KEY_DIR = prevEnv;
    rmSync(root, { recursive: true, force: true });
  }
});

test('unchanged push succeeds without reading release history when release listing is unavailable', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-current-nolist-'));
  const keys = join(root, 'keys');
  mkdirSync(keys);
  try {
    const { privateKey, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.nolist');
    app.dir = root; app.workspace = root; app.target = root; app.manifest.host = { ios: {} };
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    const signer = loadSigner(app, keys);
    const bundle = bundleOf('v3'), build = buildOf(bundle), cohort = cohortReceipt(build);
    const head3 = streamHead({ app, bundle, stream, seq: 3, release: 'r3' });
    head3.cohort = cohort;
    head3.signature = await signer.sign(head3);
    const origin = memoryOrigin();
    origin.files.set(`${streamPath(stream)}/exact.json`, Buffer.from(JSON.stringify(head3)));
    let listCalls = 0, listAvailable = false;
    origin.list = async () => {
      listCalls++;
      if (!listAvailable) throw new OriginUnavailable('release listing unavailable');
      return [];
    };

    const logs = [];
    let currentBundle = bundle, currentBuild = build;
    const pusherFn = makePusher({
      app, origin, keys, logs, release: 'r-check',
      streamCandidates: async () => [{ row: { ...row, receipt: cohort }, bundle: currentBundle, compat: currentBuild.compat, build: currentBuild, superseded: [], nativeData: [] }],
      streams: async () => [{ stream, head: (await origin.head(stream)).json, cohort, platform: 'ios' }],
      readBuilds: () => [currentBuild],
    });

    // First unchanged push with no local mark: succeeds as already current, records mark 3, never lists releases.
    expect(await pusherFn({ _: ['marks'], origin: 'memory://origin' })).toBe(0);
    expect(listCalls).toBe(0);
    expect(readMark(keys, app, stream)).toBe(3);
    expect(logs.some((l) => l.includes('already current'))).toBe(true);
    expect(logs.some((l) => l.includes('no record of signing this stream'))).toBe(true);

    // Second unchanged push with mark 3: still succeeds without listing releases and emits no notice.
    logs.length = 0;
    expect(await pusherFn({ _: ['marks'], origin: 'memory://origin' })).toBe(0);
    expect(listCalls).toBe(0);
    expect(logs.some((l) => l.includes('already current'))).toBe(true);
    expect(logs.some((l) => l.includes('no record of signing this stream'))).toBe(false);

    // When --seq-above, a higher mark, or a changed payload requires a new sequence, release history IS read.
    await expect(pusherFn({ _: ['marks'], origin: 'memory://origin', seqAbove: 3 })).rejects.toThrow('release listing unavailable');
    expect(listCalls).toBe(1);
    writeFileSync(markPath(keys, app, stream), '4\n');
    await expect(pusherFn({ _: ['marks'], origin: 'memory://origin' })).rejects.toThrow('release listing unavailable');
    expect(listCalls).toBe(2);
    listAvailable = true;
    expect(await pusherFn({ _: ['marks'], origin: 'memory://origin' })).toBe(0);
    expect((await origin.head(stream)).json.stream.seq).toBe(5);
    expect(readMark(keys, app, stream)).toBe(5);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('push.mjs emits each stream notice live when its mark is recorded even if a later stream or upload fails', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-live-notice-'));
  const keys = join(root, 'keys');
  mkdirSync(keys);
  try {
    const { privateKey, app, stream: streamA, bundleOf, buildOf, compatDigest } = makeFixture('com.exact.livenotice');
    app.dir = root; app.workspace = root; app.target = root; app.manifest.host = { ios: {}, macos: {} };
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    const signer = loadSigner(app, keys);
    const oldBundle = bundleOf('v2'), newBundle = bundleOf('v3');
    const buildA = buildOf(newBundle), inputsB = { ...buildA.compat.inputs, platform: 'macos' };
    const streamB = { channel: 'prod', compatibilityId: compatDigest(inputsB) };
    const rowA = { kind: 'stream', platform: 'ios', ...streamA, action: 'bundle', changes: [] };
    const rowB = { kind: 'stream', platform: 'macos', ...streamB, action: 'bundle', changes: [] };
    const buildB = { ...buildOf(newBundle), compat: { ...buildA.compat, id: streamB.compatibilityId, inputs: inputsB } };
    const origin = memoryOrigin();
    for (const [s, b] of [[streamA, buildA], [streamB, buildB]]) {
      const h = streamHead({ app, bundle: oldBundle, stream: s, seq: 2, release: 'r2' });
      h.cohort = cohortReceipt(b); h.signature = await signer.sign(h);
      origin.files.set(`${streamPath(s)}/exact.json`, Buffer.from(JSON.stringify(h)));
      origin.files.set(`${streamPath(s)}/releases/r2.json`, Buffer.from(JSON.stringify({ envelope: h })));
    }
    const rawPutHead = origin.putHead.bind(origin);
    origin.putHead = async (s, bytes) => { if (s.compatibilityId === streamB.compatibilityId) throw new Error('injected stream B head failure'); return rawPutHead(s, bytes); };
    const pushLogs = [];
    const pusherFn = makePusher({
      app, origin, keys, logs: pushLogs, release: 'r-live',
      streamCandidates: async () => [
        { row: { ...rowA, receipt: cohortReceipt(buildA) }, bundle: newBundle, compat: buildA.compat, build: buildA, superseded: [], nativeData: [] },
        { row: { ...rowB, receipt: cohortReceipt(buildB) }, bundle: newBundle, compat: buildB.compat, build: buildB, superseded: [], nativeData: [] },
      ],
      streams: async () => [
        { stream: streamA, head: (await origin.head(streamA)).json, cohort: cohortReceipt(buildA), platform: 'ios' },
        { stream: streamB, head: (await origin.head(streamB)).json, cohort: cohortReceipt(buildB), platform: 'macos' },
      ],
      readBuilds: () => [buildA, buildB],
    });
    await expect(pusherFn({ _: ['marks'], origin: 'memory://origin' })).rejects.toThrow('injected stream B head failure');
    expect(readMark(keys, app, streamA)).toBe(3);
    expect(readMark(keys, app, streamB)).toBe(3);
    expect(pushLogs.some((line) => line.includes(streamPath(streamA)) && line.includes('no record of signing this stream'))).toBe(true);
    expect(pushLogs.some((line) => line.includes(streamPath(streamB)) && line.includes('no record of signing this stream'))).toBe(true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('classify ignores local mark exhaustion on binary-only rows and deploy --only origin / --help ignore empty EXACT_SIGNING_KEY_DIR', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-binary-row-'));
  const keys = join(root, 'keys');
  mkdirSync(keys);
  try {
    const { app, signer, stream: iosStream, bundleOf, buildOf, compatDigest } = makeFixture('com.exact.binaryrow');
    const oldBundle = bundleOf('v1'), nextBundle = bundleOf('v2');
    const iosBuild = buildOf(oldBundle), macInputs = { ...iosBuild.compat.inputs, platform: 'macos' };
    const macStream = { channel: 'prod', compatibilityId: compatDigest(macInputs) };
    const macBuild = { ...buildOf(nextBundle), compat: { ...iosBuild.compat, id: macStream.compatibilityId, inputs: macInputs } };
    const incompatibleIos = structuredClone(buildOf(nextBundle));
    incompatibleIos.graph.artifacts[0].requires.sources = { camera: { params: [], result: 'String' } };
    const origin = memoryOrigin();
    for (const [s, b, seq] of [[iosStream, iosBuild, 1], [macStream, macBuild, 2]]) {
      const h = streamHead({ app, bundle: oldBundle, stream: s, seq, release: `r${seq}` });
      h.cohort = cohortReceipt(b); h.signature = await signer.sign(h);
      origin.files.set(`${streamPath(s)}/exact.json`, Buffer.from(JSON.stringify(h)));
    }
    const exhaustedFile = markPath(keys, app, iosStream);
    mkdirSync(dirname(exhaustedFile), { recursive: true });
    writeFileSync(exhaustedFile, `${Number.MAX_SAFE_INTEGER}\n`);
    for (const [label, bundle] of [['changed', nextBundle], ['unchanged', oldBundle]]) {
      const table = await classify({
        app, opts: { keys, platform: ['ios', 'macos'] }, origin, channel: 'prod',
        snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: `r-${label}`,
        bundle, compat: { ios: iosBuild.compat, macos: macBuild.compat },
        builds: { ios: incompatibleIos, macos: macBuild }, platforms: ['ios', 'macos'], wantOrigin: false,
      });
      const iosRow = table.rows.find((r) => r.kind === 'stream' && r.platform === 'ios');
      const macRow = table.rows.find((r) => r.kind === 'stream' && r.platform === 'macos');
      expect(iosRow).toMatchObject({ action: 'binary' });
      expect(iosRow.reason).toContain('sources.camera');
      expect(macRow).toMatchObject(label === 'changed' ? { action: 'bundle', seq: 3 } : { action: 'current', seq: 2 });
    }
    // --only origin (both dry run and --yes) succeeds with EXACT_SIGNING_KEY_DIR='' through real classify() even when the app names native platforms.
    const webDir = join(root, 'web-root');
    mkdirSync(webDir);
    writeFileSync(join(webDir, 'index.html'), '<!doctype html><title>Marks</title>\n');
    let publishedWeb = 0;
    const prevKeyDir = process.env.EXACT_SIGNING_KEY_DIR;
    process.env.EXACT_SIGNING_KEY_DIR = '';
    try {
      const { deployCaptured, capsule } = makeDeployCaptured(root, app, origin, {
        process: { env: { EXACT_SIGNING_KEY_DIR: '' }, stderr: { write() {} } },
        nativePlatforms: () => ['ios'], namesNative: () => true,
        bake: () => webDir, bakeJs: () => webDir,
        readBundle: () => ({ plan: oldBundle.plan, assets: [] }),
        readBuilds: () => [{ trust: 'production', compat: { id: 'w'.repeat(32), target: 'wasm32-unknown-unknown', inputs: { platform: 'web' } }, graph: { artifacts: [] } }],
        publishRoot: async () => { publishedWeb++; return { kind: 'origin', action: 'published' }; },
      });
      expect(await deployCaptured({ _: ['marks'], only: 'origin', platform: [], json: true, yes: false }, capsule('r-origin-dry'))).toBe(0);
      expect(await deployCaptured({ _: ['marks'], only: 'origin', platform: [], json: true, yes: true }, capsule('r-origin-yes'))).toBe(0);
      expect(publishedWeb).toBe(1);
    } finally {
      if (prevKeyDir === undefined) delete process.env.EXACT_SIGNING_KEY_DIR;
      else process.env.EXACT_SIGNING_KEY_DIR = prevKeyDir;
    }
    const deployScript = resolve(import.meta.dir, 'deploy.mjs'), emptyEnv = { ...process.env, EXACT_SIGNING_KEY_DIR: '' };
    const helpProc = Bun.spawnSync([process.execPath, deployScript, '--help'], { env: emptyEnv, stdout: 'pipe', stderr: 'pipe' });
    expect(helpProc.exitCode, helpProc.stderr.toString()).toBe(0);
    expect(helpProc.stdout.toString()).toContain('usage: bun scripts/deploy.mjs');
    const noArgProc = Bun.spawnSync([process.execPath, deployScript], { env: emptyEnv, stdout: 'pipe', stderr: 'pipe' });
    expect(noArgProc.exitCode, noArgProc.stderr.toString()).toBe(2);
    expect(noArgProc.stdout.toString()).toContain('usage: bun scripts/deploy.mjs');
    const keygenProc = Bun.spawnSync([process.execPath, deployScript, 'keygen', 'test'], { env: emptyEnv, stdout: 'pipe', stderr: 'pipe' });
    expect(keygenProc.exitCode).toBe(1);
    expect(keygenProc.stderr.toString()).toContain('EXACT_SIGNING_KEY_DIR');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('keys directory beneath a search-only Unix ancestor publishes and enforces marks while refusing symlinked descendants', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-searchonly-'));
  const anc = join(root, 'search-only'), keys = join(anc, 'keys'), linkedKeys = join(anc, 'keys-link');
  const badKeys = join(anc, 'keys-bad'), outside = join(root, 'outside');
  mkdirSync(keys, { recursive: true, mode: 0o700 });
  mkdirSync(badKeys, { recursive: true, mode: 0o700 });
  mkdirSync(outside, { recursive: true, mode: 0o700 });
  if (process.platform !== 'win32') {
    symlinkSync(keys, linkedKeys);
    symlinkSync(outside, join(badKeys, 'floors'));
  }
  const nonRootUnix = process.platform !== 'win32' && process.getuid?.() !== 0;
  try {
    const { privateKey, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.searchonly');
    app.dir = root;
    writeFileSync(join(keys, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    if (nonRootUnix) chmodSync(anc, 0o111);

    const signer = loadSigner(app, keys);
    expect(signer.keysDir).toBe(realpathSync(keys));
    expect(readMark(keys, app, stream)).toBeNull();
    const origin = memoryOrigin(), base = streamPath(stream);
    const b1 = bundleOf('v1'), build1 = buildOf(b1);
    const dry = await classify({
      app, opts: { keys, platform: ['ios'] }, origin, channel: stream.channel,
      snapshot: { commit: '0'.repeat(40), dirty: false, changes: [] }, release: 'dry',
      bundle: b1, compat: { ios: build1.compat }, builds: { ios: build1 }, platforms: ['ios'], wantOrigin: false,
    });
    expect(dry.rows[0]).toMatchObject({ action: 'bundle', seq: 1 });
    await verifyMarksWritable(keys, app, [stream], { signer });

    const pub = (text, release, useSigner = signer, opts = { keys }) => {
      const bundle = bundleOf(text), build = buildOf(bundle);
      return publishStream({
        origin, row, bundle, compat: build.compat, app, signer: useSigner, release, build,
        snapshot: { commit: '0'.repeat(40), dirty: true }, opts, log() {},
      });
    };
    expect((await pub('v1', 'r1')).seq).toBe(1);
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    expect((await pub('v2', 'r2')).seq).toBe(2);
    expect((await pub('v3', 'r3')).seq).toBe(3);
    expect(readMark(keys, app, stream)).toBe(3);

    // Rollback under the search-only ancestor advances to seq 4 and prints the rollback line.
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/r2.json`);
    origin.files.delete(`${base}/releases/r3.json`);
    const pub4 = await pub('v1', 'r4');
    expect(pub4.seq).toBe(4);
    expect(pub4.notes).toEqual([behindMarkNotice(stream, 1, 3, 4)]);
    expect(readMark(keys, app, stream)).toBe(4);

    if (process.platform !== 'win32') {
      const linkedSigner = loadSigner(app, linkedKeys);
      expect(linkedSigner.keysDir).toBe(realpathSync(keys));
      expect((await pub('v5', 'r5', linkedSigner, { keys: linkedKeys })).seq).toBe(5);
      expect(readMark(keys, app, stream)).toBe(5);
      // Symlinked descendants inside a keys dir beneath a search-only ancestor still refuse.
      expectRefusal(() => readMark(badKeys, app, stream), 'symlink');
      await expectRefusalAsync(verifyMarksWritable(badKeys, app, [stream]), 'symlink');
    }
  } finally {
    if (nonRootUnix) try { chmodSync(anc, 0o700); } catch {}
    rmSync(root, { recursive: true, force: true });
  }
});

test('loadSigner resolves symlinked keysDir once so retargeting the link during push --watch refuses instead of moving the mark', async () => {
  if (process.platform === 'win32') return;
  const root = mkdtempSync(join(tmpdir(), 'exact-marks-retarget-'));
  const dirA = join(root, 'keys-a'), dirB = join(root, 'keys-b'), link = join(root, 'keys-link');
  mkdirSync(dirA); mkdirSync(dirB);
  symlinkSync(dirA, link);
  try {
    const { privateKey, app, stream, row, bundleOf, buildOf } = makeFixture('com.exact.retarget');
    app.dir = root; app.workspace = root; app.target = root; app.manifest.host = { ios: {} };
    writeFileSync(join(dirA, 'test.pem'), privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });

    const realDirA = realpathSync(dirA);
    const signer = loadSigner(app, link);
    expect(signer.keysDir).toBe(realDirA);
    expect(signer.path).toBe(join(realDirA, 'test.pem'));

    const origin = memoryOrigin(), base = streamPath(stream);
    let currentBundle = bundleOf('v1'), currentBuild = buildOf(currentBundle);
    let relSeq = 0, watchCb = null;
    const waitEvent = () => {
      let done;
      const promise = new Promise((r) => { done = r; });
      return { promise, done };
    };
    let onNextLog = null, onNextError = null;
    const logs = [], errors = [];
    const watchReady = waitEvent();
    const pusherFn = makePusher({
      app, origin, keys: link, logs, errors,
      release: () => `r-watch-${++relSeq}`,
      streamCandidates: async () => [{ row: { ...row, receipt: cohortReceipt(currentBuild) }, bundle: currentBundle, compat: currentBuild.compat, build: currentBuild, superseded: [], nativeData: [] }],
      streams: async () => {
        const cur = await origin.head(stream);
        return [{ stream, head: cur?.json ?? null, cohort: cohortReceipt(currentBuild), platform: 'ios' }];
      },
      readBuilds: () => [currentBuild],
      watch: (_dir, _opts, cb) => { watchCb = cb; watchReady.done(); },
      onLog: (line) => { if (line.startsWith('pushed ') && onNextLog) { const fn = onNextLog; onNextLog = null; fn(line); } },
      onError: (line) => { if (onNextError) { const fn = onNextError; onNextError = null; fn(line); } },
    });

    // Launch push --watch against the symlinked keys directory: publishes seq 1, 2, 3 in dirA.
    void pusherFn({ _: ['marks'], origin: 'memory://origin', keys: link, watch: true });
    await watchReady.promise;
    expect((await origin.head(stream)).json.stream.seq).toBe(1);
    const head1 = Buffer.from(origin.files.get(`${base}/exact.json`));
    expect(readMark(dirA, app, stream)).toBe(1);

    for (const [text, expectedSeq] of [['v2', 2], ['v3', 3]]) {
      currentBundle = bundleOf(text); currentBuild = buildOf(currentBundle);
      const pushed = waitEvent();
      onNextLog = pushed.done;
      watchCb('change', 'app.contract');
      await pushed.promise;
      expect((await origin.head(stream)).json.stream.seq).toBe(expectedSeq);
    }
    expect(readMark(dirA, app, stream)).toBe(3);

    // Retarget keysLink -> dirB (empty) and roll origin back to seq 1.
    unlinkSync(link);
    symlinkSync(dirB, link);
    origin.files.set(`${base}/exact.json`, head1);
    origin.files.delete(`${base}/releases/p-watch-2.json`);
    origin.files.delete(`${base}/releases/p-watch-3.json`);

    // Next watch push must refuse instead of using dirB and signing seq 2.
    currentBundle = bundleOf('v4'); currentBuild = buildOf(currentBundle);
    const writesBefore = origin.writes;
    const refused = waitEvent();
    onNextError = refused.done;
    watchCb('change', 'app.contract');
    const errLine = await refused.promise;
    expect(errLine).toContain('push refused:');
    expect(errLine).toContain('does not match');
    expect((await origin.head(stream)).json.stream.seq).toBe(1);
    expect(origin.writes).toBe(writesBefore);
    expect(readdirSync(dirB)).toEqual([]);
    expect(readMark(dirA, app, stream)).toBe(3);

    // Direct publishStream with retargeted opts.keys refuses; omitted opts.keys stays pinned to dirA (seq 4).
    await expectRefusalAsync(publishStream({
      origin, row, bundle: currentBundle, compat: currentBuild.compat, app, signer, release: 'r-retarget-refuse',
      build: currentBuild, snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys: link }, log() {},
    }), 'does not match');
    expect(origin.writes).toBe(writesBefore);
    expect(readdirSync(dirB)).toEqual([]);

    const directPub = await publishStream({
      origin, row, bundle: currentBundle, compat: currentBuild.compat, app, signer, release: 'r-pinned',
      build: currentBuild, snapshot: { commit: '0'.repeat(40), dirty: true }, opts: {}, log() {},
    });
    expect(directPub.seq).toBe(4);
    expect(readMark(dirA, app, stream)).toBe(4);
    expect(readdirSync(dirB)).toEqual([]);

    // Restoring keysLink -> dirA lets push --watch resume cleanly at seq 5.
    unlinkSync(link);
    symlinkSync(dirA, link);
    currentBundle = bundleOf('v5'); currentBuild = buildOf(currentBundle);
    const resumed = waitEvent();
    onNextLog = resumed.done;
    watchCb('change', 'app.contract');
    await resumed.promise;
    expect((await origin.head(stream)).json.stream.seq).toBe(5);
    expect(readMark(dirA, app, stream)).toBe(5);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('oversized corrupt mark is refused on the open file at the 64-byte bound without reading the whole file', async () => {
  const keys = mkdtempSync(join(tmpdir(), 'exact-marks-bounded-'));
  try {
    const { app, signer, stream, row, bundleOf, buildOf } = makeFixture('com.exact.bounded');
    const origin = memoryOrigin();
    const file = markPath(keys, app, stream);
    mkdirSync(dirname(file), { recursive: true });

    // Exactly 64 bytes passes the read bound and fails integer parsing.
    writeFileSync(file, `${'0'.repeat(63)}\n`);
    expectRefusal(() => readMark(keys, app, stream), 'invalid stream mark');

    // 65 bytes is refused by the bounded open-file read before base64/UTF-8 decoding.
    writeFileSync(file, '1'.repeat(65));
    expectRefusal(() => readMark(keys, app, stream), file);
    expectRefusal(() => readMark(keys, app, stream), 'exceeds 64 bytes');

    // A 1 GiB sparse corrupt mark refuses immediately by path without exhausting memory or writing to the origin.
    truncateSync(file, 1024 * 1024 * 1024);
    const bundle = bundleOf('v1'), build = buildOf(bundle);
    expectRefusal(() => readMark(keys, app, stream), 'exceeds 64 bytes');
    await expectRefusalAsync(verifyMarksWritable(keys, app, [stream]), 'exceeds 64 bytes');
    await expectRefusalAsync(publishStream({
      origin, row, bundle, compat: build.compat, app, signer, release: 'r-huge', build,
      snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {},
    }), 'exceeds 64 bytes');
    expect(origin.writes).toBe(0);
  } finally {
    rmSync(keys, { recursive: true, force: true });
  }
});
