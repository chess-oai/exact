// Stateless bounded range read (`fs.readRange`, #3640) across web JS, web wasm,
// Rust web storage requests, IndexedDB (`ArrayBuffer` and `Blob` >12.58 MiB),
// chosen documents (`doc:/`), `expect`/`ECHANGED`, and no-store agent `ENOENT`.
import { expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { spawnSync } from 'node:child_process';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { compilerCargo } from '../../../scripts/tools.mjs';
import { builtFile } from '../../web-js/content-names.mjs';
import { webCompiler } from '../../web-js/module.mjs';
import { hostFixtureFile } from './glue-fixture.mjs';
import { runtimeSource, stageHostHelpers } from './stand-ins.mjs';
import { runtimeHarness } from './js-runtime-harness.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

const { unavailable } = chromium(), chromeTest = need('chrome', unavailable);
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const READ_BYTES = 12_582_900;

const cargo = compilerCargo('build', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js' });
const built = spawnSync(cargo.cmd, cargo.pre, { cwd: ROOT, env: cargo.env, encoding: 'utf8' });
if (built.status !== 0) throw new Error(built.stderr || 'grant normalizer build failed');
const normalizer = resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target', `debug/exact-web-js${process.platform === 'win32' ? '.exe' : ''}`);
function normalized(spec) {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-grants-')), input = resolve(scratch, 'grants.txt');
  writeFileSync(input, spec);
  const result = spawnSync(normalizer, ['normalize-grants', input], { cwd: ROOT, encoding: 'utf8' });
  rmSync(scratch, { recursive: true });
  if (result.status !== 0) throw new Error(result.stderr || 'grant normalizer failed');
  return JSON.parse(result.stdout);
}

test('storage-environment parses readRange arguments and lists readRange as an agent read', async () => {
  const env = await import('../storage-environment.js');
  expect(env.READ_BYTES).toBe(READ_BYTES);
  expect(env.agentReads).toContain('readRange');
  expect(() => env.emptyRead('readRange', 'app:/data/missing')).toThrow(/no such file or directory/);
  try { env.emptyRead('readRange', 'app:/data/missing'); } catch (e) { expect(e.code).toBe('ENOENT'); }
  for (const root of ['app:/data', 'app:/data/', 'app:/cache', 'app:/tmp']) {
    let caught;
    try { env.emptyRead('readRange', root); } catch (e) { caught = e; }
    expect(caught).toMatchObject({ kind: 'Unavailable', code: 'EISDIR' });
  }
  expect(env.emptyRead('readdir', 'app:/data')).toEqual([]);
  for (const trailing of ['app:/data/', 'app:/cache/', 'app:/tmp/']) {
    let caught;
    try { env.emptyRead('readdir', trailing); } catch (e) { caught = e; }
    expect(caught, trailing).toMatchObject({ kind: 'Unavailable', code: 'ENOENT' });
  }

  expect(env.parseReadRange(0, 10)).toEqual({ position: 0, length: 10, expect: null });
  expect(env.parseReadRange(Number.MAX_SAFE_INTEGER, 0, { expect: { modifiedMs: 123, size: 456 } }))
    .toEqual({ position: Number.MAX_SAFE_INTEGER, length: 0, expect: { modifiedMs: 123, size: 456 } });
  // Signed safe-integer modifiedMs (e.g. pre-1970 File.lastModified === -1) is valid.
  expect(env.parseReadRange(0, 1, { expect: { modifiedMs: -1, size: 4 } }))
    .toEqual({ position: 0, length: 1, expect: { modifiedMs: -1, size: 4 } });
  // Each expect field is read once before validating.
  let sizeReads = 0, mtimeReads = 0;
  expect(env.parseReadRange(0, 4, {
    expect: {
      get modifiedMs() { return ++mtimeReads === 1 ? -1 : Number.NaN; },
      get size() { return ++sizeReads === 1 ? 10 : -1; },
    },
  })).toEqual({ position: 0, length: 4, expect: { modifiedMs: -1, size: 10 } });
  expect([mtimeReads, sizeReads]).toEqual([1, 1]);
  for (const args of [
    [-1, 4], [1.5, 4], [Number.NaN, 4], [Infinity, 4], [1e21, 4], [Number.MAX_SAFE_INTEGER + 1, 4],
    [0, -1], [0, 1.5], [0, Number.NaN], [0, 1e21],
    [0, 4, null], [0, 4, 'bad'], [0, 4, { expect: null }],
    [0, 4, { expect: { modifiedMs: Number.MIN_SAFE_INTEGER - 1, size: 4 } }],
    [0, 4, { expect: { modifiedMs: 1.5, size: 4 } }],
    [0, 4, { expect: { modifiedMs: 1, size: -1 } }],
    [0, 4, { expect: { modifiedMs: 1, size: 1.5 } }],
  ]) {
    expect(() => env.parseReadRange(...args), JSON.stringify(args)).toThrow(TypeError);
  }
});

test('documents-glue and storage-request serve ranged reads on doc:/ including >12.58 MiB files and ECHANGED', async () => {
  globalThis.exact = {};
  const prevLocation = Object.getOwnPropertyDescriptor(globalThis, 'location');
  Object.defineProperty(globalThis, 'location', { configurable: true, value: { href: 'http://127.0.0.1/' } });
  try {
    await import(`../documents-glue.js?read-range-doc=${Date.now()}`);
    const { createStorageRequests } = await import('../storage-request.js');
    // Build a >12.58 MiB File handle without copying the whole thing on readRange.
    const bigBytes = new Uint8Array(READ_BYTES + 32);
    bigBytes.set(new TextEncoder().encode('HEAD'), 0);
    bigBytes.set(new TextEncoder().encode('TAIL!!'), READ_BYTES + 4);
    let bigModified = 1_700_000_000_000;
    let wholeReads = 0;
    const { mint } = globalThis.exact.documents;
    const queryPermission = async () => 'granted';
    const handle = (name, getFile) => ({ kind: 'file', name, getFile, queryPermission });
    const folder = (name, child) => {
      const get = kind => async n => {
        if (n !== child?.name) throw new DOMException(n, 'NotFoundError');
        if (child.kind !== kind) throw new DOMException(n, 'TypeMismatchError');
        return child;
      };
      return { kind: 'directory', name, queryPermission, getFileHandle: get('file'), getDirectoryHandle: get('directory') };
    };
    const docFile = mint(handle('rom.gba', async () => {
      const file = new File([bigBytes], 'rom.gba', { lastModified: bigModified });
      file.arrayBuffer = () => { wholeReads++; return bigBytes.buffer; };
      return file;
    }));
    const child = handle('child.txt', async () => new File(['hello-world'], 'child.txt'));
    const docFolder = mint(folder('chosen', folder('sub', child)));
    const docEisdirFolder = mint(folder('EISDIR-backups'));
    const docRoot = docFile.slice(0, docFile.lastIndexOf('/'));
    const grants = normalized('fs.read doc:/');
    const fs = globalThis.exact.documents.files(grants);
    const decode = (b) => new TextDecoder().decode(b);

    // TypeScript doc:/ reads: tail past 12.58 MiB, folder child, EOF, MAX_SAFE_INTEGER, length === 0.
    expect(decode(await fs.readRange(docFile, READ_BYTES + 4, 6))).toBe('TAIL!!');
    expect(decode(await fs.readRange(`${docFolder}/sub/child.txt`, 6, 50))).toBe('world');
    expect((await fs.readRange(docFile, bigBytes.length, 16)).byteLength).toBe(0);
    expect((await fs.readRange(docFile, Number.MAX_SAFE_INTEGER, 16)).byteLength).toBe(0);
    expect((await fs.readRange(docFile, 0, 0)).byteLength).toBe(0);

    // Expect matches; mutation or wrong size rejects ECHANGED (including length === 0).
    const stat = await fs.stat(docFile);
    expect(decode(await fs.readRange(docFile, 0, 4, { expect: stat }))).toBe('HEAD');
    bigModified += 1000;
    await expect(fs.readRange(docFile, 0, 0, { expect: stat })).rejects.toMatchObject({ kind: 'Unavailable', code: 'ECHANGED' });

    // Refusals: cap (enforced before document lookup), bad args, EISDIR (even length === 0), root, forgotten ENOENT, denied.
    await expect(fs.readRange(docFile, 0, READ_BYTES + 1)).rejects.toThrow('storage result exceeds its byte limit');
    await expect(fs.readRange('doc:/999999/gone', 0, READ_BYTES + 1)).rejects.toThrow('storage result exceeds its byte limit');
    await expect(fs.readRange(docFile, -1, 4)).rejects.toThrow(TypeError);
    await expect(fs.readRange(docFile, 0, 1.5)).rejects.toThrow(TypeError);
    await expect(fs.readRange(`${docFolder}/sub`, 0, 0)).rejects.toMatchObject({ kind: 'Unavailable', code: 'EISDIR' });
    await expect(fs.readRange(docRoot, 0, 4)).rejects.toMatchObject({ kind: 'Unavailable', code: 'EACCES' });
    await expect(fs.readRange(docRoot, 0, 0)).rejects.toMatchObject({ kind: 'Unavailable', code: 'EACCES' });
    await expect(fs.readRange('doc:/999999/gone', 0, 4)).rejects.toMatchObject({ kind: 'Unavailable', code: 'ENOENT' });
    const deniedFs = globalThis.exact.documents.files(normalized('fs.read app:/data'));
    await expect(deniedFs.readRange(docFile, 0, 4)).rejects.toMatchObject({ kind: 'Unavailable', code: 'denied' });
    await expect(deniedFs.readRange('doc:/999999/gone', 0, READ_BYTES + 1)).rejects.toMatchObject({ kind: 'Unavailable', code: 'denied' });

    // A picked File with negative lastModified (-1) round-trips `{ expect: await fs.stat(path) }`.
    let negModified = -1;
    const negDoc = mint(handle('old.bin', async () => new File(['OLD!'], 'old.bin', { lastModified: negModified })));
    const negStat = await fs.stat(negDoc);
    expect(negStat.modifiedMs).toBe(-1);
    expect(decode(await fs.readRange(negDoc, 0, 4, { expect: negStat }))).toBe('OLD!');
    negModified = -2;
    await expect(fs.readRange(negDoc, 0, 1, { expect: negStat })).rejects.toMatchObject({ kind: 'Unavailable', code: 'ECHANGED' });

    // Rust storage-request.js on doc:/
    const requests = createStorageRequests('test.range', grants);
    const run = async (args, op = 'fs.readRange') => JSON.parse(decode(await requests.run(JSON.stringify({ version: 1, op, args }))));
    expect(await run({ path: docFile }, 'fs.readFile')).toEqual({ error: 'storage result exceeds its byte limit' });
    expect(wholeReads).toBe(0);
    expect((await fs.readFile(docFile)).byteLength).toBe(bigBytes.length);
    expect(wholeReads).toBe(1);
    const tail = await run({ path: docFile, position: READ_BYTES + 4, length: 6 });
    expect(atob(tail.base64)).toBe('TAIL!!');
    expect((await run({ path: docFile, position: 0, length: 0, expect: stat })).error).toStartWith('document ECHANGED: ');
    expect((await run({ path: 'doc:/999999/gone', position: 0, length: 4 })).error).toStartWith('document ENOENT: ');
    expect((await run({ path: docFile, position: 0, length: READ_BYTES + 1 })).error).toBe('storage result exceeds its byte limit');
    expect((await run({ path: 'doc:/999999/gone', position: 0, length: READ_BYTES + 1 })).error).toBe('storage result exceeds its byte limit');
    const folderErr = (await run({ path: `${docFolder}/sub`, position: 0, length: 0 })).error;
    expect(folderErr).toStartWith('EISDIR: ');
    expect(folderErr).toContain('it is a folder');
    const namedFolderErr = (await run({ path: docEisdirFolder, position: 0, length: 0 })).error;
    expect(namedFolderErr).toStartWith('EISDIR: ');
    expect(namedFolderErr).toContain('EISDIR-backups');
    expect(namedFolderErr).toContain('it is a folder');
    const rootZeroErr = (await run({ path: docRoot, position: 0, length: 0 })).error;
    expect(rootZeroErr).toStartWith('EACCES: ');
    const rootReadErr = (await run({ path: docRoot, position: 0, length: 4 })).error;
    expect(rootReadErr).toStartWith('EACCES: ');
    expect((await run({ path: docFile, position: -1, length: 4 })).error).toContain('position');
    expect((await run({ path: docFile, position: 0, length: 4, expect: 'bad' })).error).toContain('expect');

    // Rust storage-request.js in ?agent mode without a scratch store checks args, grants, and byte cap before agent refusal.
    Object.defineProperty(globalThis, 'location', { configurable: true, value: { href: 'http://127.0.0.1/?agent' } });
    const agentReqs = createStorageRequests('test.range.agent', normalized('fs.read app:/data'));
    const runAgent = async (args) => JSON.parse(new TextDecoder().decode(await agentReqs.run(JSON.stringify({ version: 1, op: 'fs.readRange', args }))));
    expect((await runAgent({ path: 'app:/data/missing', position: 0, length: READ_BYTES + 1 })).error).toBe('storage result exceeds its byte limit');
    expect((await runAgent({ path: 'app:/cache/secret', position: 0, length: READ_BYTES + 1 })).error).toContain('denied: fs.read app:/cache/secret');
    expect((await runAgent({ path: 'app:/cache/secret', position: 0, length: 10 })).error).toContain('denied: fs.read app:/cache/secret');
    expect((await runAgent({ path: 'app:/data/missing', position: -1, length: 4 })).error).toContain('position');
    expect((await runAgent({ path: 'app:/data/missing', position: 0, length: 10 })).error).toContain('agent mode');
  } finally {
    delete globalThis.exact;
    if (prevLocation) Object.defineProperty(globalThis, 'location', prevLocation); else delete globalThis.location;
  }
});

test('memoryFile reuses one immutable File snapshot across readRange calls and replaces it on write close', async () => {
  globalThis.exact = {};
  const RealFile = globalThis.File;
  const constructed = [];
  class CountingFile extends RealFile {
    arrayBuffer() { throw new Error('append must not read the previous file'); }
    constructor(bits, name, options) {
      super(bits, name, options);
      constructed.push({ name, size: this.size });
    }
  }
  globalThis.File = CountingFile;
  try {
    await import(`../documents-glue.js?snapshot=${Date.now()}`);
    const total = 16 << 20;
    const raw = new Uint8Array(total);
    raw.set(new TextEncoder().encode('HEAD'), 0);
    raw.set(new TextEncoder().encode('TAIL!!'), total - 6);
    let doc;
    globalThis.exact.documents.install({
      generation: () => 0,
      dispatch: (_, _k, payload) => { doc = payload; },
      log() {},
      openFile: () => false,
    }).answer({ node: 1 }, 'showOpenFilePicker', [{ name: 'rom.gba', bytes: Buffer.from(raw).toString('base64') }]);

    expect(constructed).toEqual([{ name: 'rom.gba', size: total }]);
    constructed.length = 0;

    const fs = globalThis.exact.documents.files(normalized('fs.read doc:/\nfs.write doc:/'));
    const decode = (b) => new TextDecoder().decode(b);
    const s0 = await fs.stat(doc);
    expect(s0.size).toBe(total);
    expect((await fs.readRange(doc, 0, 0)).byteLength).toBe(0);
    expect(decode(await fs.readRange(doc, 0, 1))).toBe('H');
    expect(decode(await fs.readRange(doc, total - 6, 6))).toBe('TAIL!!');
    expect(decode(await fs.readRange(doc, 0, 4, { expect: s0 }))).toBe('HEAD');
    expect(constructed).toEqual([]);

    await fs.writeFile(doc, new TextEncoder().encode('UPDATED'));
    expect(constructed).toEqual([{ name: 'rom.gba', size: 7 }]);
    constructed.length = 0;

    const s1 = await fs.stat(doc);
    expect(s1.size).toBe(7);
    expect(s1.modifiedMs).toBeGreaterThan(s0.modifiedMs);
    expect(decode(await fs.readRange(doc, 0, 7, { expect: s1 }))).toBe('UPDATED');
    await expect(fs.readRange(doc, 0, 1, { expect: s0 })).rejects.toMatchObject({ kind: 'Unavailable', code: 'ECHANGED' });
    expect(constructed).toEqual([]);

    await fs.appendFile(doc, new TextEncoder().encode('!'));
    expect(constructed).toEqual([{ name: 'rom.gba', size: 8 }]);
    constructed.length = 0;
    expect(decode(await fs.readRange(doc, 0, 8))).toBe('UPDATED!');
    expect(constructed).toEqual([]);
  } finally {
    globalThis.File = RealFile;
    delete globalThis.exact;
  }
});

// The reply to a whole 12,582,900-byte range is 16,777,213 bytes of JSON, more than any call fits under the logic
// ABI's 16 MiB bound: on the JS target it crosses a Rust source's real module as the bytes it carries (tag 13).
test('a Rust module on the JS target parses the reply to a whole 12,582,900-byte range', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const grants = 'fs.read doc:/';
  const dir = mkdtempSync(resolve(ROOT, 'target/read-range-module-')), stage = mkdtempSync(resolve(tmpdir(), 'exact-read-range-module-'));
  const prevLocation = Object.getOwnPropertyDescriptor(globalThis, 'location');
  Object.defineProperty(globalThis, 'location', { configurable: true, value: { href: 'http://127.0.0.1/' } });
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Read Range', app: { id: 'test.read-range-module', name: 'Read Range' }, host: { web: {} },
      rust: { data: { crate: 'read-range-data', type: 'read_range_data::Ranges' } } }));
    writeFileSync(resolve(dir, 'app.contract'), 'shape Read\n  length: number\n  sum: number\n\ncomponent App\n  resource read = read() as shape Read else empty(length=0, sum=0)\n  view\n    text read.length.toString()\n');
    mkdirSync(resolve(dir, 'data/src'), { recursive: true });
    writeFileSync(resolve(dir, 'data/Cargo.toml'), '[package]\nname = "read-range-data"\nversion.workspace = true\nedition.workspace = true\nworkspace = "../.exact/shells"\n[dependencies]\nexact-runner.workspace = true\n');
    // The source answers with the read's length and a checksum of its bytes.
    writeFileSync(resolve(dir, 'data/src/lib.rs'), `use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store, Value};

#[derive(Default)]
pub struct Ranges;
impl DataSource for Ranges {
    fn app_id(&self) -> &str {
        "test.read-range-module"
    }
    fn grants(&self) -> &str {
        "${grants}"
    }
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::storage(
            br#"{"version":1,"op":"fs.readRange","args":{"path":"doc:/1/game.zip","position":1,"length":12582900}}"#.to_vec(),
        )))
    }
    fn parse(&mut self, _: &mut Store, _: &str, _: &[Value], outcome: Outcome) -> Result<Answer, DataError> {
        let Outcome::Storage(reply) = outcome else {
            return Err(DataError::Unavailable(format!("{outcome:?}")));
        };
        let read = std::str::from_utf8(&reply)
            .ok()
            .and_then(|r| r.strip_prefix(r#"{"base64":""#)?.strip_suffix(r#""}"#))
            .and_then(exact_runner::agent::unbase64)
            .ok_or_else(|| DataError::Unavailable("not a read's reply".into()))?;
        let sum = read.iter().fold(0u32, |sum, &b| sum.wrapping_mul(31).wrapping_add(b.into()));
        Ok(Answer::Now(Value::record(vec![Value::Number(read.len() as f64), Value::Number(sum.into())])))
    }
}
`);
    const dist = resolve(dir, 'dist');
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'read-range-module', '--out', dist], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target') },
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    // rust-data.js staged as rust-socket.test.mjs stages it, over the module the build made.
    for (const name of ['rust-data.js', 'admission.js', 'held.js']) {
      writeFileSync(resolve(stage, name), readFileSync(resolve(ROOT, 'host/web-js', name), 'utf8').replace(/'\.\.\/web\/([a-z-]+\.js)'/g, "'./$1'"));
    }
    stageHostHelpers(stage);
    for (const name of ['http-body.js', 'grant-admission.js', 'faults.js', 'navigation.js', 'address-space.js']) writeFileSync(resolve(stage, name), hostFixtureFile(resolve(ROOT, 'host/web', name)));
    writeFileSync(resolve(stage, 'admission-data.js'), `import {createGrantSet} from './admission.js';export const rustGrantSet=createGrantSet(${JSON.stringify(normalized(grants))}),tsGrantSet=createGrantSet(${JSON.stringify(normalized(''))});\n`);
    writeFileSync(resolve(stage, 'rt-link.js'), 'export const rt = { journal: [], clock: { now: 0 } };\n');
    const { install } = await import(pathToFileURL(resolve(stage, 'rust-data.js')).href);
    const data = { q: [] };
    await install(data, {}, async path => readFileSync(resolve(dist, builtFile(dist, path.slice(2)))));

    // The replies storage-request.js makes for ranges of a picked 16 MiB file: 8 MiB crosses as JSON (tag 5).
    globalThis.exact = {};
    await import(`../documents-glue.js?read-range-module=${Date.now()}`);
    const { createStorageRequests } = await import('../storage-request.js');
    const bytes = new Uint8Array(16 << 20);
    for (let n = 0; n < bytes.length; n++) bytes[n] = n % 251;
    const path = globalThis.exact.documents.mint({ kind: 'file', name: 'game.zip', async queryPermission() { return 'granted'; }, async getFile() { return new File([bytes], 'game.zip'); } });
    const requests = createStorageRequests('test.read-range-module', normalized(grants));
    const checksum = read => read.reduce((sum, b) => (Math.imul(sum, 31) + b) >>> 0, 0);
    for (const length of [8 << 20, READ_BYTES]) {
      const reply = await requests.run(JSON.stringify({ version: 1, op: 'fs.readRange', args: { path, position: 1, length } }));
      expect(data.parse('read', [], { storage: reply }, { map: new Map(), set() {} }).v).toEqual([length, checksum(bytes.subarray(1, 1 + length))]);
    }
    requests.dispose();
  } finally {
    delete globalThis.exact;
    if (prevLocation) Object.defineProperty(globalThis, 'location', prevLocation); else delete globalThis.location;
    rmSync(dir, { recursive: true, force: true });
    rmSync(stage, { recursive: true, force: true });
  }
}, 300000);

test('web wasm storage.js bridges readRange, enforces grants and cap before agent no-store ENOENT, and refuses known folders', async () => {
  const { createStorage } = await import('../storage.js');
  const win = { Error, Promise, structuredClone };
  let owner = {};
  // No scratch store (key = null): valid admitted read answers ENOENT, but grant refusal and byte cap precede ENOENT.
  const noStore = createStorage(win, { appId: 'test.wasm.range', grantSet: normalized('fs.read app:/data') }, () => owner, null);
  const p = noStore.capability.fs.readRange('app:/data/missing', 0, 10);
  await noStore.deliver(owner);
  await expect(p).rejects.toMatchObject({ kind: 'Unavailable', code: 'ENOENT' });

  const rootZero = noStore.capability.fs.readRange('app:/data', 0, 0);
  await noStore.deliver(owner);
  await expect(rootZero).rejects.toMatchObject({ kind: 'Unavailable', code: 'EISDIR' });

  const rootSlash = noStore.capability.fs.readRange('app:/data/', 0, 0);
  await noStore.deliver(owner);
  await expect(rootSlash).rejects.toMatchObject({ kind: 'Unavailable', code: 'EISDIR' });

  const readdirRoot = noStore.capability.fs.readdir('app:/data');
  await noStore.deliver(owner);
  expect(await readdirRoot).toEqual([]);

  const readdirSlash = noStore.capability.fs.readdir('app:/data/');
  await noStore.deliver(owner);
  await expect(readdirSlash).rejects.toMatchObject({ kind: 'Unavailable', code: 'ENOENT' });

  const rootOver = noStore.capability.fs.readRange('app:/data', 0, READ_BYTES + 1);
  await noStore.deliver(owner);
  await expect(rootOver).rejects.toMatchObject({ kind: 'Unavailable', code: 'failed', message: 'storage result exceeds its byte limit' });

  const over = noStore.capability.fs.readRange('app:/data/missing', 0, READ_BYTES + 1);
  await noStore.deliver(owner);
  await expect(over).rejects.toMatchObject({ kind: 'Unavailable', code: 'failed', message: 'storage result exceeds its byte limit' });

  const denied = noStore.capability.fs.readRange('app:/cache/secret', 0, READ_BYTES + 1);
  await noStore.deliver(owner);
  await expect(denied).rejects.toThrow(/^denied: fs\.read app:\/cache\/secret/);

  // Well-known folder is refused with NotSupportedError.
  const known = noStore.capability.fs.readRange('desktop:/shot.png', 0, 4);
  await noStore.deliver(owner);
  await expect(known).rejects.toMatchObject({ name: 'NotSupportedError', code: 'failed' });
  noStore.dispose();
});

test('web JS ts-data.js enforces readRange validation, overlay, grants, cap before agent no-store ENOENT, and known folders', async () => {
  const { dir } = runtimeHarness();
  const stub = (file, text) => writeFileSync(resolve(dir, file), text);
  stub('storage-environment.js', readFileSync(resolve(ROOT, 'host/web/storage-environment.js'), 'utf8')
    .replace('export function storageKey(', 'export function _unusedStorageKey(')
    + '\nexport const storageKey = () => null;\n');
  stub('storage-fs.js', `export * from ${JSON.stringify(resolve(ROOT, 'host/web/storage-fs.js'))};\n`);
  stub('grant-admission.js', `export * from ${JSON.stringify(resolve(ROOT, 'host/web/grant-admission.js'))};\n`);
  stub('admission-data.js', `export const tsGrantSet = ${JSON.stringify(normalized('fs.read app:/data'))};\n`);
  stub('app.mjs', `export const appId = 'test.js.range';
    export async function answer(source, [op], store, storage) {
      if (op === 'no-store') return storage.fs.readRange('app:/data/x', 0, 10).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'no-store-root') return storage.fs.readRange('app:/data', 0, 0).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'no-store-root-slash') return storage.fs.readRange('app:/data/', 0, 0).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'readdir-root') return storage.fs.readdir('app:/data').then(v => JSON.stringify(v), e => e.kind + ':' + e.code);
      if (op === 'readdir-root-slash') return storage.fs.readdir('app:/data/').then(v => JSON.stringify(v), e => e.kind + ':' + e.code);
      if (op === 'no-store-over') return storage.fs.readRange('app:/data/x', 0, ${READ_BYTES + 1}).then(() => 'ok', e => e.kind + ':' + e.code + ':' + e.message);
      if (op === 'no-store-denied') return storage.fs.readRange('app:/cache/secret', 0, ${READ_BYTES + 1}).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'bad-pos') return storage.fs.readRange('app:/data/x', -1, 10).then(() => 'ok', e => e.constructor.name);
      if (op === 'bad-len') return storage.fs.readRange('app:/data/x', 0, 1.5).then(() => 'ok', e => e.constructor.name);
      if (op === 'bad-exp') return storage.fs.readRange('app:/data/x', 0, 4, { expect: { modifiedMs: NaN, size: 1 } }).then(() => 'ok', e => e.constructor.name);
      if (op === 'known') return storage.fs.readRange('desktop:/note', 0, 4).then(() => 'ok', e => e.name + ':' + e.code);
      if (op === 'capture') { globalThis.__rangeStorage = storage; return 'captured'; }
      return 'idle';
    }`);
  const tsDataSrc = "import './ts-link.js';\n" + runtimeSource('ts-data.js')
    .replace("'__APP_TS__'", JSON.stringify(resolve(dir, 'app.mjs')))
    .replace('__AUTH_IMPORT__', '')
    .replace('__AUTH_INSTALL__', '')
    .replace("'__FETCH_MODULE__'", "'./ts-fetch.js'");
  writeFileSync(resolve(dir, 'ts-data.js'), tsDataSrc);

  const page = globalThis.document;
  globalThis.document = { querySelector: () => null, getElementById: () => ({}) };
  try {
    const { data } = await import(resolve(dir, 'rt.js'));
    const { overlaying } = await import(resolve(dir, 'admission.js'));
    const { install } = await import(resolve(dir, 'ts-data.js'));
    install(data);
    const ask = (op) => data.ts('work', [op], new Map()).promise;
    expect(await ask('no-store')).toBe('Unavailable:ENOENT');
    expect(await ask('no-store-root')).toBe('Unavailable:EISDIR');
    expect(await ask('no-store-root-slash')).toBe('Unavailable:EISDIR');
    expect(await ask('readdir-root')).toBe('[]');
    expect(await ask('readdir-root-slash')).toBe('Unavailable:ENOENT');
    expect(await ask('no-store-over')).toBe('Unavailable:failed:storage result exceeds its byte limit');
    expect(await ask('no-store-denied')).toBe('Unavailable:denied');
    expect(await ask('bad-pos')).toBe('TypeError');
    expect(await ask('bad-len')).toBe('TypeError');
    expect(await ask('bad-exp')).toBe('TypeError');
    expect(await ask('known')).toBe('NotSupportedError:failed');
    expect(await ask('capture')).toBe('captured');
    overlaying.on = true;
    try {
      await expect(globalThis.__rangeStorage.fs.readRange('app:/data/x', 0, 4))
        .rejects.toThrow('storage.readRange()');
    } finally {
      overlaying.on = false;
      delete globalThis.__rangeStorage;
    }
  } finally {
    if (page === undefined) delete globalThis.document; else globalThis.document = page;
  }
});

test('web JS ts-data.js with empty grants and no scratch store rejects readRange as denied without agent journaling', async () => {
  const { dir } = runtimeHarness();
  const stub = (file, text) => writeFileSync(resolve(dir, file), text);
  stub('storage-environment.js', readFileSync(resolve(ROOT, 'host/web/storage-environment.js'), 'utf8')
    .replace('export function storageKey(', 'export function _unusedStorageKey(')
    + '\nexport const storageKey = () => null;\n');
  stub('grant-admission.js', `export * from ${JSON.stringify(resolve(ROOT, 'host/web/grant-admission.js'))};\n`);
  stub('admission.js', `export { hasGrant, coversPath } from './grant-admission.js';
    export const createSecretFacade = () => ({ read: false });
    export const appGrantSet = () => null;
    export const setAppGrantSet = g => g;
    export const overlaying = { on: false };
    export const inOverlay = api => new Error(api);\n`);
  stub('admission-data.js', `import { createGrantSet } from './grant-admission.js';
    export const tsGrantSet = createGrantSet(${JSON.stringify(normalized(''))});\n`);
  stub('app.mjs', `export const appId = 'test.js.empty.grants';
    export async function answer(source, [op], store, storage) {
      if (op === 'small') return storage.fs.readRange('app:/data/game.zip', 0, 1).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'over') return storage.fs.readRange('app:/data/game.zip', 0, ${READ_BYTES + 1}).then(() => 'ok', e => e.kind + ':' + e.code);
      if (op === 'unknown') return storage.fs.readRange('app:/unknown/game.zip', 0, 1).then(() => 'ok', e => e.kind + ':' + e.code);
      return 'idle';
    }`);
  const tsDataSrc = "import './ts-link.js';\n" + runtimeSource('ts-data.js')
    .replace("'__APP_TS__'", JSON.stringify(resolve(dir, 'app.mjs')))
    .replace('__AUTH_IMPORT__', '')
    .replace('__AUTH_INSTALL__', '')
    .replace("'__FETCH_MODULE__'", "'./ts-fetch.js'");
  writeFileSync(resolve(dir, 'ts-data.js'), tsDataSrc);

  const page = globalThis.document;
  globalThis.document = { querySelector: () => null, getElementById: () => ({}) };
  try {
    const { data, journal } = await import(resolve(dir, 'rt.js'));
    const { install } = await import(resolve(dir, 'ts-data.js'));
    install(data);
    const ask = (op) => data.ts('work', [op], new Map()).promise;
    expect(await ask('small')).toBe('Unavailable:denied');
    expect(await ask('over')).toBe('Unavailable:denied');
    expect(await ask('unknown')).toBe('Unavailable:denied');
    expect(journal.filter(line => line.includes('storage refused (agent)'))).toEqual([]);

    // SSR must match the live facade's zero-grant refusal before validating the app directory.
    globalThis.__exactRender = true;
    try {
      expect(await ask('small')).toBe('Unavailable:denied');
      expect(await ask('over')).toBe('Unavailable:denied');
      expect(await ask('unknown')).toBe('Unavailable:denied');
      expect(journal.filter(line => line.includes('storage refused (render)'))).toEqual([]);
    } finally {
      delete globalThis.__exactRender;
    }
  } finally {
    if (page === undefined) delete globalThis.document; else globalThis.document = page;
  }
});

test('web wasm storage.js with empty grants rejects readRange as denied before validating the app directory', async () => {
  const { createStorage } = await import('../storage.js');
  const win = { Error, Promise, structuredClone };
  const owner = {};
  // With no scratch store (key = null) and with one: the same refusal as the JS target's, before any adapter loads.
  for (const key of [null, 'test-key']) {
    const storage = createStorage(win, { appId: 'test.wasm.empty.grants', grantSet: normalized('') }, () => owner, key);
    for (const [path, length] of [['app:/data/game.zip', 1], ['app:/data/game.zip', READ_BYTES + 1], ['app:/unknown/game.zip', 1], ['doc:/1/game.zip', 1]]) {
      const read = storage.capability.fs.readRange(path, 0, length);
      await storage.deliver(owner);
      await expect(read).rejects.toMatchObject({ kind: 'Unavailable', code: 'denied', message: 'denied: fs.readRange' });
    }
    storage.dispose();
  }
});

test('web JS ts-data.js forwards readRange, snapshots expect at call time, preserves ECHANGED, and guards SSR', async () => {
  const { dir } = runtimeHarness();
  const stub = (file, text) => writeFileSync(resolve(dir, file), text);
  stub('storage-environment.js', readFileSync(resolve(ROOT, 'host/web/storage-environment.js'), 'utf8')
    .replace('export function storageKey(', 'export function _unusedStorageKey(')
    + "\nexport const storageKey = () => 'test.js.live';\n");
  stub('grant-admission.js', `export * from ${JSON.stringify(resolve(ROOT, 'host/web/grant-admission.js'))};\n`);
  stub('admission-data.js', `export const tsGrantSet = ${JSON.stringify(normalized('fs.read app:/data'))};\n`);
  stub('storage-fs.js', `export const createFileSystem = () => ({
    readRange: async (path, position, length, options) => {
      if (options?.expect && options.expect.size !== 10)
        throw Object.assign(new Error('filesystem: ECHANGED: ' + path), { kind: 'Unavailable', code: 'ECHANGED' });
      return new TextEncoder().encode('0123456789').slice(position, position + length).buffer;
    },
  });\n`);
  stub('app.mjs', `export const appId = 'test.js.live';
    export async function answer(source, [op], store, storage) {
      if (op === 'snap') {
        const opts = { expect: { modifiedMs: 1000, size: 10 } };
        const p = storage.fs.readRange('app:/data/x', 2, 4, opts);
        opts.expect.size = 999; // mutated after call; must not affect queued read
        return new TextDecoder().decode(await p);
      }
      if (op === 'once') {
        let reads = 0;
        const p = storage.fs.readRange('app:/data/x', 2, 4, {
          expect: { modifiedMs: -1, get size() { return ++reads === 1 ? 10 : -1; } },
        });
        return new TextDecoder().decode(await p) + ':' + reads;
      }
      if (op === 'throw-str') {
        return storage.fs.readRange('app:/data/x', 0, 4, { get expect() { throw 'boom'; } })
          .then(() => 'ok', e => 'rej:' + String(e));
      }
      if (op === 'stale') {
        return storage.fs.readRange('app:/data/x', 0, 2, { expect: { modifiedMs: 1000, size: 1 } })
          .then(() => 'ok', e => e.kind + ':' + e.code);
      }
      if (op === 'ssr-bad') {
        return storage.fs.readRange('app:/data/x', -1, 4).then(() => 'ok', e => e.constructor.name);
      }
      if (op === 'ssr-denied') {
        return storage.fs.readRange('app:/cache/secret', 0, ${READ_BYTES + 1})
          .then(() => 'ok', e => e.kind + ':' + e.code);
      }
      if (op === 'ssr-over') {
        return storage.fs.readRange('app:/data/x', 0, ${READ_BYTES + 1})
          .then(() => 'ok', e => e.kind + ':' + e.code + ':' + e.message);
      }
      if (op === 'ssr-throw') {
        return storage.fs.readRange('app:/data/x', 0, 4, { get expect() { throw 'boom'; } })
          .then(() => 'ok', e => 'rej:' + String(e));
      }
      if (op === 'ssr-known') {
        return storage.fs.readRange('desktop:/note.txt', 0, 4)
          .then(() => 'ok', e => e.name + ':' + e.kind + ':' + e.code);
      }
      if (op === 'ssr-ok') {
        return storage.fs.readRange('app:/data/x', 0, 4).then(() => 'resolved');
      }
      if (op === 'capture') { globalThis.__liveStorage = storage; return 'captured'; }
      return 'idle';
    }`);
  const tsDataSrc = "import './ts-link.js';\n" + runtimeSource('ts-data.js')
    .replace("'__APP_TS__'", JSON.stringify(resolve(dir, 'app.mjs')))
    .replace('__AUTH_IMPORT__', '')
    .replace('__AUTH_INSTALL__', '')
    .replace("'__FETCH_MODULE__'", "'./ts-fetch.js'");
  writeFileSync(resolve(dir, 'ts-data.js'), tsDataSrc);

  const page = globalThis.document;
  globalThis.document = { querySelector: () => null, getElementById: () => ({}) };
  try {
    const rt = await import(resolve(dir, 'rt.js'));
    const { answering } = await import(resolve(dir, 'ts-fetch.js'));
    const { overlaying } = await import(resolve(dir, 'admission.js'));
    const { data } = rt;
    const { install } = await import(resolve(dir, 'ts-data.js'));
    install(data);
    const ask = (op) => data.ts('work', [op], new Map()).promise;
    expect(await ask('snap')).toBe('2345');
    expect(await ask('once')).toBe('2345:1');
    expect(await ask('throw-str')).toBe('rej:boom');
    expect(await ask('stale')).toBe('Unavailable:ECHANGED');

    // Stream mapper parity with native Hermes: bad args reject TypeError with no journal line;
    // valid args reject Unavailable and journal storage refused.
    expect(await ask('capture')).toBe('captured');
    const beforeMapper = rt.journal.length;
    answering.mapperCall = { settled: true };
    try {
      await expect(globalThis.__liveStorage.fs.readRange('app:/data/x', -1, 4)).rejects.toThrow(TypeError);
      expect(rt.journal.slice(beforeMapper)).toEqual([]);
      await expect(globalThis.__liveStorage.fs.readRange('app:/data/x', 0, 4))
        .rejects.toMatchObject({ kind: 'Unavailable', message: expect.stringContaining("in a stream's mapper") });
      expect(rt.journal.slice(beforeMapper).some(l => l.includes('storage refused:'))).toBe(true);
    } finally {
      answering.mapperCall = null;
      delete globalThis.__liveStorage;
    }

    // Under SSR (__exactRender), bad args, denied grants, oversized length, and throwing getters reject directly
    // while valid calls record the render refusal and stay pending without wall-clock sleeps.
    globalThis.__exactRender = true;
    try {
      expect(await ask('ssr-bad')).toBe('TypeError');
      expect(await ask('ssr-denied')).toBe('Unavailable:denied');
      expect(await ask('ssr-over')).toBe('Unavailable:failed:storage result exceeds its byte limit');
      expect(await ask('ssr-throw')).toBe('rej:boom');
      expect(await ask('ssr-known')).toBe('NotSupportedError:Unavailable:failed');
      // Under SSR, overlays reject before argument validation (never invoking expect getters),
      // and stream mappers reject after argument validation without deferring to the client.
      const ssrCap = data.ts('work', ['capture'], new Map());
      expect(await ssrCap.promise).toBe('captured');
      let expectReads = 0;
      const beforeSsrOverlay = rt.journal.length;
      overlaying.on = true;
      try {
        await expect(globalThis.__liveStorage.fs.readRange('app:/data/x', 0, 1, {
          get expect() { expectReads++; throw new Error('getter ran in overlay'); },
        })).rejects.toThrow('storage.readRange()');
      } finally {
        overlaying.on = false;
      }
      expect(expectReads).toBe(0);
      expect(ssrCap.call.refused).toBeUndefined();
      expect(rt.journal.slice(beforeSsrOverlay).some(l => l.includes('storage refused (render)'))).toBe(false);

      const beforeSsrMapper = rt.journal.length;
      answering.mapperCall = { settled: true };
      try {
        await expect(globalThis.__liveStorage.fs.readRange('app:/data/x', -1, 1)).rejects.toThrow(TypeError);
        expect(rt.journal.slice(beforeSsrMapper)).toEqual([]);
        expect(ssrCap.call.refused).toBeUndefined();
        let mapperErr = null;
        globalThis.__liveStorage.fs.readRange('app:/data/x', 0, 1).then(
          () => { mapperErr = 'resolved'; },
          e => { mapperErr = e; },
        );
        await Promise.resolve();
        await Promise.resolve();
        expect(mapperErr).toMatchObject({ kind: 'Unavailable', message: expect.stringContaining("in a stream's mapper") });
        expect(rt.journal.slice(beforeSsrMapper).some(l => l.includes('storage refused:'))).toBe(true);
        expect(rt.journal.slice(beforeSsrMapper).some(l => l.includes('storage refused (render)'))).toBe(false);
        expect(ssrCap.call.refused).toBeUndefined();
      } finally {
        answering.mapperCall = null;
        delete globalThis.__liveStorage;
      }

      const ssr = data.ts('work', ['ssr-ok'], new Map());
      let settled = false;
      ssr.promise.then(() => { settled = true; }, () => { settled = true; });
      await Promise.resolve();
      await Promise.resolve();
      expect(settled).toBe(false);
      expect(ssr.call.refused).toBe('storage.fs.readRange()');
      expect(rt.journal.some(l => l.includes('storage refused (render)') && l.includes('storage.fs.readRange()'))).toBe(true);
    } finally {
      delete globalThis.__exactRender;
    }
  } finally {
    if (page === undefined) delete globalThis.document; else globalThis.document = page;
  }
});

test('web JS admission.js validates Rust fs.readRange grants, args, and cap before SSR deferral', async () => {
  const { createGrantSet, createRequestExecutor } = await import('../../web-js/admission.js');
  const grants = createGrantSet(normalized('fs.read app:/data\nfs.read doc:/'));
  const exec = createRequestExecutor('test.ssr.rust', grants);
  const run = (args) => exec({ storage: JSON.stringify({ version: 1, op: 'fs.readRange', args }) });
  const decodeErr = (res) => JSON.parse(new TextDecoder().decode(res.storage)).error;

  globalThis.__exactRender = true;
  try {
    // Oversized admitted app:/ and doc:/ fail immediately with RESULT_LIMIT rather than deferring.
    const appOver = await run({ path: 'app:/data/missing', position: 0, length: READ_BYTES + 1 });
    expect(appOver.refused).toBeUndefined();
    expect(decodeErr(appOver)).toBe('storage result exceeds its byte limit');

    const docOver = await run({ path: 'doc:/999/gone', position: 0, length: READ_BYTES + 1 });
    expect(docOver.refused).toBeUndefined();
    expect(decodeErr(docOver)).toBe('storage result exceeds its byte limit');

    // Grant check runs before byte cap.
    const denied = await run({ path: 'app:/cache/secret', position: 0, length: READ_BYTES + 1 });
    expect(denied.refused).toBeUndefined();
    expect(decodeErr(denied)).toContain('denied: fs.read app:/cache/secret');

    // Invalid args fail immediately rather than deferring.
    const badPos = await run({ path: 'app:/data/missing', position: -1, length: 4 });
    expect(badPos.refused).toBeUndefined();
    expect(decodeErr(badPos)).toContain('position');

    // Valid admitted fs.readRange still defers to the reader's device during SSR.
    expect(await run({ path: 'app:/data/missing', position: 0, length: 16 })).toEqual({ refused: 'storage request' });
  } finally {
    delete globalThis.__exactRender;
  }
});

chromeTest('real IndexedDB, OPFS SQLite, and storage-request readRange across Blob (>12.58 MiB), ArrayBuffer, doc:/, and wasm bridge', async () => {
  const grants = normalized('fs.read doc:/\nfs.read app:/data\nfs.write app:/data\nsqlite.open app:/data');
  const dir = resolve(ROOT, 'host/web');
  const sqliteDir = resolve(ROOT, 'node_modules/@sqlite.org/sqlite-wasm/dist');
  const page = Bun.serve({ port: 0, fetch(request) {
    const name = new URL(request.url).pathname === '/' ? '' : decodeURIComponent(new URL(request.url).pathname.slice(1));
    if (!name) return new Response('<!doctype html><title>readRange</title>', { headers: { 'content-type': 'text/html' } });
    if (name === 'sqlite3.mjs') return new Response(Bun.file(resolve(sqliteDir, 'index.mjs')), { headers: { 'content-type': 'text/javascript' } });
    if (name === 'sqlite3.wasm') return new Response(Bun.file(resolve(sqliteDir, 'sqlite3.wasm')), { headers: { 'content-type': 'application/wasm' } });
    if (name === 'storage-worker.js') {
      const worker = readFileSync(resolve(dir, 'storage-worker.js'), 'utf8')
        .replace(
          'const mainFile = \'/main.sqlite\';',
          "let forbidExport = false, forbidPayloadRead = false, forbidAnyRead = false; const testExportCh = new BroadcastChannel('test-read-range-export'); testExportCh.onmessage = ({ data }) => { if (data && typeof data === 'object' && 'forbid' in data) { forbidExport = !!data.forbid; testExportCh.postMessage({ ack: forbidExport }); } if (data && typeof data === 'object' && 'forbidPayload' in data) { forbidPayloadRead = !!data.forbidPayload; testExportCh.postMessage({ ackPayload: forbidPayloadRead }); } if (data && typeof data === 'object' && 'forbidAnyRead' in data) { forbidAnyRead = !!data.forbidAnyRead; testExportCh.postMessage({ ackAnyRead: forbidAnyRead }); } };\nconst mainFile = '/main.sqlite';"
        )
        .replaceAll(
          'pool.exportFile(mainFile)',
          '(forbidExport ? (() => { throw new Error("exportFile called during readRange"); })() : pool.exportFile(mainFile))'
        )
        .replace(
          '          db.checkRc(w.functionEntry(methods.$xRead)(file.pointer, out, 4, 24n));',
          '          if (forbidAnyRead) throw new Error("$xRead called during zero/eof readRange");\n          db.checkRc(w.functionEntry(methods.$xRead)(file.pointer, out, 4, 24n));'
        )
        .replace(
          '      const available = Math.min(length, size - position);',
          '      if (forbidPayloadRead || forbidAnyRead) throw new Error("payload $xRead called unexpectedly");\n      const available = Math.min(length, size - position);'
        );
      return new Response(worker, { headers: { 'content-type': 'text/javascript' } });
    }
    const file = resolve(dir, name);
    if (!file.startsWith(dir + sep) || !existsSync(file)) return new Response('not found', { status: 404 });
    return new Response(Bun.file(file), { headers: { 'content-type': 'text/javascript' } });
  } });
  let suite;
  try {
    suite = await cdpBrowser();
    const { cdp } = suite, { sessionId } = await suite.page();
    const call = (method, params = {}) => cdp.send(method, params, sessionId);
    await call('Page.enable');
    let listener;
    const loaded = new Promise((r) => cdp.listeners.push(listener = (msg) => { if (msg.sessionId === sessionId && msg.method === 'Page.loadEventFired') r(); }));
    await call('Page.navigate', { url: page.url.href });
    await loaded;
    cdp.listeners.splice(cdp.listeners.indexOf(listener), 1);

    const expression = `(async () => {
      const READ_BYTES = ${READ_BYTES};
      globalThis.exact = {};
      await import('/documents-glue.js');
      const { createFileSystem, createFileStore, holdLock, mutationLock, poolLock } = await import('/storage-fs.js');
      const { createSqlite } = await import('/storage-sqlite.js');
      const { createStorageRequests } = await import('/storage-request.js');
      const { createStorage } = await import('/storage.js');
      const appId = 'test.readRange.' + Date.now();
      const grants = ${JSON.stringify(grants)};
      const fs = createFileSystem(appId, grants);
      const store = createFileStore(appId);
      const dec = b => new TextDecoder().decode(b);
      const enc = s => new TextEncoder().encode(s);

      // 1. ArrayBuffer-backed app file
      await fs.writeFile('app:/data/small.bin', enc('0123456789abcdef'));
      const smallStat = await fs.stat('app:/data/small.bin');
      const abMid = dec(await fs.readRange('app:/data/small.bin', 4, 6));
      const abExpect = dec(await fs.readRange('app:/data/small.bin', 0, 4, { expect: smallStat }));
      let abChanged = '';
      try { await fs.readRange('app:/data/small.bin', 0, 0, { expect: { modifiedMs: smallStat.modifiedMs, size: 1 } }); }
      catch (e) { abChanged = e.kind + ':' + e.code; }

      // 2. Blob-backed app file >12.58 MiB (16 MiB)
      const blobBuf = new Uint8Array(16 << 20);
      blobBuf.set(enc('GBA!'), 0);
      blobBuf.set(enc('PK0506'), (16 << 20) - 6);
      await store.putBlob('app:/data/rom.zip', new Blob([blobBuf]));
      const blobStat = await fs.stat('app:/data/rom.zip');
      const blobHead = dec(await fs.readRange('app:/data/rom.zip', 0, 4, { expect: blobStat }));
      const blobTail = dec(await fs.readRange('app:/data/rom.zip', (16 << 20) - 6, 100));
      const blobEof = (await fs.readRange('app:/data/rom.zip', 16 << 20, 10)).byteLength;
      const blobMax = (await fs.readRange('app:/data/rom.zip', Number.MAX_SAFE_INTEGER, 10)).byteLength;
      const blobZero = (await fs.readRange('app:/data/rom.zip', 0, 0)).byteLength;
      let blobOver = '';
      try { await fs.readRange('app:/data/rom.zip', 0, READ_BYTES + 1); }
      catch (e) { blobOver = e.message; }
      let dirErr = '';
      try { await fs.readRange('app:/data', 0, 0); }
      catch (e) { dirErr = e.code; }
      let deniedErr = '';
      try { await fs.readRange('app:/cache/secret', 0, READ_BYTES + 1); }
      catch (e) { deniedErr = e.message.startsWith('denied:') ? 'denied' : e.message; }

      // 3. Rust storage-request.js on both ArrayBuffer and >12.58 MiB Blob
      const reqs = createStorageRequests(appId, grants);
      const ask = async args => JSON.parse(dec(await reqs.run(JSON.stringify({ version: 1, op: 'fs.readRange', args }))));
      const reqTail = atob((await ask({ path: 'app:/data/rom.zip', position: (16 << 20) - 6, length: 6, expect: blobStat })).base64);
      const reqChanged = (await ask({ path: 'app:/data/rom.zip', position: 0, length: 4, expect: { modifiedMs: 0, size: blobStat.size } })).error;
      const reqOver = (await ask({ path: 'app:/data/rom.zip', position: 0, length: READ_BYTES + 1 })).error;

      // 4. Web WASM storage.js bridge with flattened prelude args (path, pos, len, mtime, size)
      const wasm = createStorage(window, { appId, grantSet: grants }, () => 'owner', appId);
      const wasmPromise = wasm.capability.fs.readRange('app:/data/rom.zip', (16 << 20) - 6, 6, blobStat.modifiedMs, blobStat.size);
      await wasm.deliver('owner');
      const wasmTail = dec(await wasmPromise);
      const wasmStaleP = wasm.capability.fs.readRange('app:/data/rom.zip', 0, 0, 0, blobStat.size);
      await wasm.deliver('owner');
      let wasmStale = '';
      try { await wasmStaleP; } catch (e) { wasmStale = e.kind + ':' + e.code; }

      // 5. OPFS SQLite range read (open and closed) without whole-database export,
      // plus concurrent directory replacement returning EISDIR rather than TypeError.
      const sqlite = createSqlite(appId, grants);
      const db = await sqlite.open('app:/data/opfs.db');
      await db.execute('CREATE TABLE items (id INTEGER PRIMARY KEY, body TEXT)');
      const bigText = 'x'.repeat(20_000);
      for (let i = 0; i < 5; i++) await db.execute('INSERT INTO items (body) VALUES (?)', [i + ':' + bigText]);
      const fullDb = new Uint8Array(await fs.readFile('app:/data/opfs.db'));
      const opfsStat = await fs.stat('app:/data/opfs.db');
      const toggle = new BroadcastChannel('test-read-range-export');
      const setForbidExport = forbid => new Promise(resolve => {
        toggle.onmessage = ({ data }) => { if (data?.ack === forbid) resolve(); };
        toggle.postMessage({ forbid });
      });
      const setForbidPayload = forbidPayload => new Promise(resolve => {
        toggle.onmessage = ({ data }) => { if (data?.ackPayload === forbidPayload) resolve(); };
        toggle.postMessage({ forbidPayload });
      });
      const setForbidAnyRead = forbidAnyRead => new Promise(resolve => {
        toggle.onmessage = ({ data }) => { if (data?.ackAnyRead === forbidAnyRead) resolve(); };
        toggle.postMessage({ forbidAnyRead });
      });
      await setForbidExport(true);
      const sameBytes = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
      const openHeader = dec(await fs.readRange('app:/data/opfs.db', 0, 16, { expect: opfsStat }));
      const openMid = new Uint8Array(await fs.readRange('app:/data/opfs.db', 100, 70_000));
      const openMidMatch = sameBytes(openMid, fullDb.subarray(100, 70_100));
      const openZero = (await fs.readRange('app:/data/opfs.db', 0, 0, { expect: opfsStat })).byteLength;
      // Zero-length and past-EOF reads without expect must not call $xRead at all (not even offset 24).
      await setForbidAnyRead(true);
      const openZeroNoRead = (await fs.readRange('app:/data/opfs.db', 0, 0)).byteLength;
      const openEofNoRead = (await fs.readRange('app:/data/opfs.db', fullDb.length, 16)).byteLength;
      await setForbidAnyRead(false);
      let openChanged = '';
      try { await fs.readRange('app:/data/opfs.db', 0, 4, { expect: { modifiedMs: opfsStat.modifiedMs, size: 1 } }); }
      catch (e) { openChanged = e.kind + ':' + e.code; }
      // Matching size + stale modifiedMs must reject ECHANGED before executing payload $xRead (both open and closed).
      await setForbidPayload(true);
      let openStaleMtime = '';
      try { await fs.readRange('app:/data/opfs.db', 100, 16, { expect: { modifiedMs: opfsStat.modifiedMs - 1, size: opfsStat.size } }); }
      catch (e) { openStaleMtime = e.kind + ':' + e.code + ':' + e.message; }
      await db.close();
      let closedStaleMtime = '';
      try { await fs.readRange('app:/data/opfs.db', 100, 16, { expect: { modifiedMs: opfsStat.modifiedMs - 1, size: opfsStat.size } }); }
      catch (e) { closedStaleMtime = e.kind + ':' + e.code + ':' + e.message; }
      await setForbidPayload(false);
      await setForbidAnyRead(true);
      const closedZeroNoRead = (await fs.readRange('app:/data/opfs.db', 0, 0)).byteLength;
      await setForbidAnyRead(false);
      // Closed OPFS SQLite range read still avoids exportFile and matches full bytes.
      const closedMid = new Uint8Array(await fs.readRange('app:/data/opfs.db', 100, 70_000, { expect: opfsStat }));
      const closedMidMatch = sameBytes(closedMid, fullDb.subarray(100, 70_100));
      const closedTail = new Uint8Array(await fs.readRange('app:/data/opfs.db', fullDb.length - 10, 100));
      const closedTailMatch = sameBytes(closedTail, fullDb.subarray(fullDb.length - 10));
      const closedEof = (await fs.readRange('app:/data/opfs.db', fullDb.length, 16)).byteLength;
      await setForbidExport(false);
      toggle.close();

      // Older tab holding poolLock listening only for { read } ignores { readRange }:
      // never exports whole file, waits until poolLock releases, then reads exact range.
      // And a malformed reply on the range channel rejects instead of producing false EOF.
      const idb0 = await new Promise((resolve, reject) => {
        const req = indexedDB.open('exact-storage:' + encodeURIComponent(appId), 1);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const opfsRecord = await new Promise((resolve, reject) => {
        const tx = idb0.transaction('files', 'readonly');
        const req = tx.objectStore('files').get('app:/data/opfs.db');
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      idb0.close();
      let oldTabExports = 0, oldTabSawRange = false, oldTabAfterRelease = '', badReplyErr = '', shortReplyErr = '', longReplyErr = '', unexpectedChangedErr = '';
      if (opfsRecord?.kind === 'sqlite-opfs') {
        const key = poolLock(opfsRecord.pool);
        const releasePool = await holdLock(key);
        const oldTabCh = new BroadcastChannel(key);
        let gotRangeMsg;
        const sawRangeMsg = new Promise(resolve => { gotRangeMsg = resolve; });
        oldTabCh.onmessage = ({ data }) => {
          if (typeof data?.read === 'string') { oldTabExports++; return; }
          if (typeof data?.readRange === 'string') { oldTabSawRange = true; gotRangeMsg(); }
        };
        const waitingRead = fs.readRange('app:/data/opfs.db', 0, 16);
        await sawRangeMsg;
        while (!(await navigator.locks.query()).pending.some(l => l.name === key)) {}
        oldTabCh.close();
        await releasePool();
        oldTabAfterRelease = dec(await waitingRead);

        // Malformed replies (raw ArrayBuffer, short false-EOF buffer, oversized buffer,
        // and unexpected changed:true without expect) all reject cleanly.
        const probeRogue = async (replyValue) => {
          const release = await holdLock(key);
          const ch = new BroadcastChannel(key);
          ch.onmessage = ({ data }) => {
            if (typeof data?.readRange === 'string') {
              const r = new BroadcastChannel(key + ':' + data.readRange);
              r.postMessage({ value: replyValue });
              r.close();
            }
          };
          try {
            await fs.readRange('app:/data/opfs.db', 0, 16);
            return 'ok';
          } catch (e) {
            return e.message;
          } finally {
            ch.close();
            await release();
          }
        };
        badReplyErr = await probeRogue(new ArrayBuffer(32));
        shortReplyErr = await probeRogue({ size: 4096, counter: 1, changed: false, bytes: new ArrayBuffer(0) });
        longReplyErr = await probeRogue({ size: 4096, counter: 1, changed: false, bytes: new ArrayBuffer(32) });
        unexpectedChangedErr = await probeRogue({ size: 4096, counter: 1, changed: true, bytes: new ArrayBuffer(0) });
      }

      // Concurrent replacement of an OPFS SQLite file by a directory during readRange(path, 0, 0) yields EISDIR.
      const raceDb = await sqlite.open('app:/data/race.db');
      await raceDb.execute('CREATE TABLE t (x INT)');
      await raceDb.close();
      const idb = await new Promise((resolve, reject) => {
        const req = indexedDB.open('exact-storage:' + encodeURIComponent(appId), 1);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const raceRecord = await new Promise((resolve, reject) => {
        const tx = idb.transaction('files', 'readonly');
        const req = tx.objectStore('files').get('app:/data/race.db');
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      let raceErr = '';
      if (raceRecord?.kind === 'sqlite-opfs') {
        const lockName = mutationLock(raceRecord.pool);
        const releaseMutation = await holdLock(lockName);
        const pendingRead = fs.readRange('app:/data/race.db', 0, 0);
        // Wait until readRange has read the sqlite-opfs record and queued on mutationLock inside imageEntry.
        while (!(await navigator.locks.query()).pending.some(l => l.name === lockName)) {}
        await new Promise((resolve, reject) => {
          const tx = idb.transaction('files', 'readwrite');
          tx.objectStore('files').put({ path: 'app:/data/race.db', kind: 'directory', modifiedMs: Date.now() });
          tx.oncomplete = resolve;
          tx.onabort = () => reject(tx.error);
        });
        await releaseMutation();
        try { await pendingRead; }
        catch (e) { raceErr = e.kind + ':' + e.code; }
      } else {
        raceErr = 'no-opfs';
      }
      idb.close();

      sqlite.dispose(); wasm.dispose(); reqs.dispose(); fs.dispose(); store.close();
      return JSON.stringify({
        abMid, abExpect, abChanged, blobHead, blobTail, blobEof, blobMax, blobZero, blobOver, dirErr, deniedErr,
        reqTail, reqChanged: reqChanged.includes('ECHANGED'), reqOver, wasmTail, wasmStale,
        openHeader, openMidMatch, openZero, openZeroNoRead, openEofNoRead, openChanged,
        openStaleMtime: openStaleMtime.startsWith('Unavailable:ECHANGED:'),
        closedStaleMtime: closedStaleMtime.startsWith('Unavailable:ECHANGED:'),
        closedZeroNoRead, closedMidMatch, closedTailMatch, closedEof,
        oldTabExports, oldTabSawRange, oldTabAfterRelease, badReplyErr, shortReplyErr, longReplyErr, unexpectedChangedErr, raceErr,
      });
    })()`;
    const out = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    expect(out.exceptionDetails, JSON.stringify(out.exceptionDetails)).toBeUndefined();
    expect(JSON.parse(out.result.value)).toEqual({
      abMid: '456789',
      abExpect: '0123',
      abChanged: 'Unavailable:ECHANGED',
      blobHead: 'GBA!',
      blobTail: 'PK0506',
      blobEof: 0,
      blobMax: 0,
      blobZero: 0,
      blobOver: 'storage result exceeds its byte limit',
      dirErr: 'EISDIR',
      deniedErr: 'denied',
      reqTail: 'PK0506',
      reqChanged: true,
      reqOver: 'storage result exceeds its byte limit',
      wasmTail: 'PK0506',
      wasmStale: 'Unavailable:ECHANGED',
      openHeader: 'SQLite format 3\0',
      openMidMatch: true,
      openZero: 0,
      openZeroNoRead: 0,
      openEofNoRead: 0,
      openChanged: 'Unavailable:ECHANGED',
      openStaleMtime: true,
      closedStaleMtime: true,
      closedZeroNoRead: 0,
      closedMidMatch: true,
      closedTailMatch: true,
      closedEof: 0,
      oldTabExports: 0,
      oldTabSawRange: true,
      oldTabAfterRelease: 'SQLite format 3\0',
      badReplyErr: 'invalid SQLite range snapshot reply',
      shortReplyErr: 'invalid SQLite range snapshot reply',
      longReplyErr: 'invalid SQLite range snapshot reply',
      unexpectedChangedErr: 'invalid SQLite range snapshot reply',
      raceErr: 'Unavailable:EISDIR',
    });
  } finally {
    await suite?.close();
    page.stop(true);
  }
}, 60_000);
