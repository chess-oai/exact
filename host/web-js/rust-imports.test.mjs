// Closed 4-import deterministic host table for Rust Wasm data modules across
// module.mjs, rust-host.js, and host/web/rust-glue.js (LLP 1069.005 D5, expo/exact#2840).
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { builtFile } from './content-names.mjs';
import { checkWasmModuleImports, givenModule, moduleGrants, moduleHostImports, webCompiler } from './module.mjs';
import { usesWasmGetrandom } from '../../scripts/cargo-dep-info.mjs';
import { rustRuntime } from '../web/rust-glue.js';
import { sealEnvelope } from '../../scripts/deploy-signing.mjs';
import { rustCards } from '../../scripts/rust.mjs';
import { webEnvelope } from '../web/serve.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const ROOT = resolve(import.meta.dir, '../..');
const ABI = 20;
const chromeTest = need('chrome', chromium().unavailable);

// Minimal Wasm binary encoder for focused import-table tests (no external wat binary required).
const leb = n => { const out = []; do { let b = n & 0x7f; n >>>= 7; if (n) b |= 0x80; out.push(b); } while (n); return out; };
const sec = (id, body) => [id, ...leb(body.length), ...body];
const str = s => { const b = [...new TextEncoder().encode(s)]; return [...leb(b.length), ...b]; };

function minimalImportModule(imports) {
  // Type 0: () -> (), Type 1: (i32, i32) -> (), Type 2: () -> f64
  const types = sec(1, [3, 0x60, 0, 0, 0x60, 2, 0x7f, 0x7f, 0, 0x60, 0, 1, 0x7c]);
  const imp = sec(2, [imports.length, ...imports.flatMap(([m, n, t]) => [...str(m), ...str(n), 0x00, t])]);
  return new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, ...types, ...imp]);
}

function encodeMeta(appId, grants) {
  const b = new TextEncoder(), a = b.encode(appId), g = b.encode(grants);
  const buf = new Uint8Array(5 + 4 + a.length + 4 + g.length), d = new DataView(buf.buffer);
  d.setUint32(0, ABI, true); buf[4] = 0;
  d.setUint32(5, a.length, true); buf.set(a, 9);
  d.setUint32(9 + a.length, g.length, true); buf.set(g, 13 + a.length);
  return [...buf];
}
function encodeUnit() {
  const buf = new Uint8Array(7), d = new DataView(buf.buffer);
  d.setUint32(0, ABI, true); buf[4] = 1; buf[5] = 0; buf[6] = 3;
  return [...buf];
}
function encodeNumberReply(val = 0) {
  // op 2 reply: abi(4) + kind=2(1) + obs=0(1) + topics=0(4) + draws=0(4) + facts=0(4) + writes=0(4) + readKeys=(1+4) + writtenKeys=(1+4) + ops=0(4) + over=0(1) + why=""(4) + tag=0(1) + numTag=0(1) + f64(8)
  const buf = new Uint8Array(51), d = new DataView(buf.buffer);
  d.setUint32(0, ABI, true); buf[4] = 2; buf[41] = 0; buf[42] = 0;
  d.setFloat64(43, val, true);
  return [...buf];
}

// The closed table, in the order `abiModuleWithImports` imports it (function indices 0..3).
const HOST_TABLE = [['exact_data', 'random'], ['exact_data', 'agent_seed'], ['exact_clock', 'now'], ['exact_clock', 'epoch']];

// Build a Wasm module that imports all 4 closed host functions (or only the first `imported`, defining
// the rest in their places, each answering 0) and:
// - op 0 -> meta("test.imports", "secret.keep k")
// - op 1/2 -> unit
// - op 3 -> if source first char == 'g' grows memory by 1 page then draws 16 bytes into page 1;
//           if 'b' draws 65537 bytes (refused); if 'o' draws OOB; if 't' traps;
//           else draws 16 bytes + reads agent_seed + returns epoch() + now()
// - op 5 -> calls exact_clock.now() (refused in overlay)
function abiModuleWithImports(imported = 4) {
  const meta = encodeMeta('test.imports', 'secret.keep k');
  const unit = encodeUnit();
  const ans = encodeNumberReply(0);
  const f64Addr = 256 + ans.length - 8;
  // Types:
  // 0: (i32, i32) -> ()      [exact_data.random]
  // 1: () -> f64             [agent_seed, now, epoch]
  // 2: () -> i32             [abi, create]
  // 3: (i32) -> ()           [destroy]
  // 4: (i32) -> i32          [alloc, output, output_len]
  // 5: (i32, i32, i32) -> i32 [call]
  const types = sec(1, [
    6,
    0x60, 2, 0x7f, 0x7f, 0,
    0x60, 0, 1, 0x7c,
    0x60, 0, 1, 0x7f,
    0x60, 1, 0x7f, 0,
    0x60, 1, 0x7f, 1, 0x7f,
    0x60, 3, 0x7f, 0x7f, 0x7f, 1, 0x7f,
  ]);
  // Imports (func indices 0..3): random=0, seed=1, now=2, epoch=3
  const imports = sec(2, [imported, ...HOST_TABLE.slice(0, imported).flatMap(([module, name], i) => [...str(module), ...str(name), 0x00, i ? 1 : 0])]);
  // Defined funcs: those of 1..3 not imported, then (indices 4..11) abi=4, create=5, destroy=6, alloc=7, dealloc=8,
  // call=9, out=10, out_len=11
  const defined = 4 - imported;
  const funcs = sec(3, [defined + 8, ...Array(defined).fill(1), 2, 2, 3, 4, 0, 5, 4, 4]);
  const memory = sec(5, [1, 0x00, 1]);
  // Globals: 0=$out (mut i32), 1=$len (mut i32)
  const globals = sec(6, [2, 0x7f, 1, 0x41, 0, 0x0b, 0x7f, 1, 0x41, 0, 0x0b]);
  const exports = sec(7, [
    9,
    ...str('memory'), 0x02, 0,
    ...str('exact_logic_abi'), 0x00, 4,
    ...str('exact_logic_create'), 0x00, 5,
    ...str('exact_logic_destroy'), 0x00, 6,
    ...str('exact_logic_alloc'), 0x00, 7,
    ...str('exact_logic_dealloc'), 0x00, 8,
    ...str('exact_logic_call'), 0x00, 9,
    ...str('exact_logic_output'), 0x00, 10,
    ...str('exact_logic_output_len'), 0x00, 11,
  ]);
  const body = (locals, code) => { const b = [...locals, ...code, 0x0b]; return [...leb(b.length), ...b]; };
  const i32Const = n => {
    const out = [];
    let more = true;
    while (more) {
      let b = n & 0x7f; n >>= 7;
      if ((n === 0 && (b & 0x40) === 0) || (n === -1 && (b & 0x40) !== 0)) more = false;
      else b |= 0x80;
      out.push(b);
    }
    return [0x41, ...out];
  };
  const callBody = [
    // local 3 = op = load8_u(ptr + 4)
    0x20, 1, 0x2d, 0x00, 4, 0x21, 3,
    // if op == 0 -> meta
    0x20, 3, 0x45, 0x04, 0x40,
      ...i32Const(0), 0x24, 0, ...i32Const(meta.length), 0x24, 1, ...i32Const(0), 0x0f,
    0x0b,
    // if op <= 2 -> unit
    0x20, 3, ...i32Const(2), 0x4d, 0x04, 0x40,
      ...i32Const(128), 0x24, 0, ...i32Const(unit.length), 0x24, 1, ...i32Const(0), 0x0f,
    0x0b,
    // if op == 5 (overlay) -> call now(); return 0
    0x20, 3, ...i32Const(5), 0x46, 0x04, 0x40,
      0x10, 2, 0x1a, ...i32Const(0), 0x0f,
    0x0b,
    // local 4 = first char of source name = load8_u(ptr + 9)
    0x20, 1, 0x2d, 0x00, 9, 0x21, 4,
    // 'b' (98): random(1024, 65537)
    0x20, 4, ...i32Const(98), 0x46, 0x04, 0x40,
      ...i32Const(1024), ...i32Const(65537), 0x10, 0, ...i32Const(0), 0x0f,
    0x0b,
    // 'o' (111): random(65530, 32)
    0x20, 4, ...i32Const(111), 0x46, 0x04, 0x40,
      ...i32Const(65530), ...i32Const(32), 0x10, 0, ...i32Const(0), 0x0f,
    0x0b,
    // 't' (116): unreachable trap
    0x20, 4, ...i32Const(116), 0x46, 0x04, 0x40, 0x00, 0x0b,
    // 'g' (103): memory.grow(1) then random(65536, 16) in new page!
    0x20, 4, ...i32Const(103), 0x46, 0x04, 0x40,
      ...i32Const(1), 0x40, 0x00, 0x1a,
      ...i32Const(65536), ...i32Const(16), 0x10, 0,
      ...i32Const(f64Addr), 0x10, 1, 0x39, 0x03, 0,
      ...i32Const(256), 0x24, 0, ...i32Const(ans.length), 0x24, 1, ...i32Const(0), 0x0f,
    0x0b,
    // default: random(1024, 16), seed(), store epoch() + now()
    ...i32Const(1024), ...i32Const(16), 0x10, 0,
    0x10, 1, 0x1a,
    ...i32Const(f64Addr), 0x10, 3, 0x10, 2, 0xa0, 0x39, 0x03, 0,
    ...i32Const(256), 0x24, 0, ...i32Const(ans.length), 0x24, 1, ...i32Const(0),
  ];
  const code = sec(10, [
    defined + 8,
    ...Array(defined).fill(body([0], [0x44, 0, 0, 0, 0, 0, 0, 0, 0])).flat(), // f64.const 0
    ...body([0], i32Const(ABI)),
    ...body([0], i32Const(1)),
    ...body([0], []),
    ...body([0], i32Const(4096)),
    ...body([0], []),
    ...body([1, 2, 0x7f], callBody),
    ...body([0], [0x23, 0]),
    ...body([0], [0x23, 1]),
  ]);
  const dataSeg = (offset, bytes) => [0x00, ...i32Const(offset), 0x0b, ...leb(bytes.length), ...bytes];
  const data = sec(11, [3, ...dataSeg(0, meta), ...dataSeg(128, unit), ...dataSeg(256, ans)]);
  return new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, ...types, ...imports, ...funcs, ...memory, ...globals, ...exports, ...code, ...data]);
}

test('checkWasmModuleImports permits only the closed 4-import table and gives actionable bindgen guidance', () => {
  expect(() => checkWasmModuleImports(minimalImportModule([]))).not.toThrow();
  expect(() => checkWasmModuleImports(minimalImportModule([
    ['exact_data', 'random', 1],
    ['exact_data', 'agent_seed', 2],
    ['exact_clock', 'now', 2],
    ['exact_clock', 'epoch', 2],
  ]))).not.toThrow();
  expect(() => checkWasmModuleImports(minimalImportModule([
    ['wbg', '__wbindgen_throw', 1],
  ]), 'demo.wasm')).toThrow(/wbg\.__wbindgen_throw.*getrandom.*exact_data::time/);
  expect(() => checkWasmModuleImports(minimalImportModule([
    ['wasi_snapshot_preview1', 'fd_write', 0],
  ]), 'demo.wasm')).toThrow(/wasi_snapshot_preview1\.fd_write/);
  // A module named as a member of `Object.prototype` is no member of the table.
  expect(() => checkWasmModuleImports(minimalImportModule([['constructor', 'keys', 1]]), 'demo.wasm')).toThrow(/constructor\.keys/);
});

test('moduleGrants inspects a module using the closed 4-import table', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-wasm-imports-'));
  try {
    const file = resolve(dir, 'app.module.wasm');
    writeFileSync(file, abiModuleWithImports());
    expect(await moduleGrants(file)).toBe('secret.keep k');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('moduleHostImports names the loader with the table for a module that imports any of it, and the clock for one that imports the seed or the clock', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-wasm-host-imports-'));
  try {
    const of = imports => {
      writeFileSync(resolve(dir, 'app.module.wasm'), minimalImportModule(imports));
      const { loader, clock } = moduleHostImports(resolve(dir, 'app.module.wasm'));
      return { loader, clock };
    };
    expect(of([])).toEqual({ loader: 'rust-data.js', clock: false });
    expect(of([['exact_data', 'random', 1]])).toEqual({ loader: 'rust-host.js', clock: false });
    expect(of([['exact_data', 'agent_seed', 2]])).toEqual({ loader: 'rust-host.js', clock: true });
    expect(of([['exact_clock', 'now', 2]])).toEqual({ loader: 'rust-host.js', clock: true });
    expect(of([['exact_data', 'random', 1], ['exact_clock', 'epoch', 2]])).toEqual({ loader: 'rust-host.js', clock: true });
    expect(() => of([['wbg', 'agent_seed', 2]])).toThrow(/wbg\.agent_seed/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('givenModule reads the module under `--data` before the bake\'s, and in a release the bake\'s first where it has one', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-given-module-'));
  try {
    const at = name => resolve(dir, name, 'rust/wasm/app.module.wasm'), [data, bake, bare] = ['data', 'bake', 'bare'].map(name => resolve(dir, name));
    for (const name of ['data', 'bake']) { mkdirSync(dirname(at(name)), { recursive: true }); writeFileSync(at(name), ''); }
    expect(givenModule(data, bake, false)).toBe(at('data'));
    expect(givenModule(data, bake, true)).toBe(at('bake'));
    expect(givenModule(data, bare, true)).toBe(at('data'));
    expect(givenModule(null, bake, false)).toBe(at('bake'));
    // A `--data` with no module is not passed over for the bake's: the build compiles the app's.
    expect(givenModule(bare, bake, false)).toBe(null);
    expect(givenModule(null, null, true)).toBe(null);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// rust-host.js answers the seed and the clock off the runtime link, which rust-link.js fills in an entry whose module
// imports one (LLP 1047.002 D4.3): the build links both by the module's imports, and the page reads the launch's.
// rust-module-load.test.mjs has the build of a module that imports nothing.
chromeTest('an entry links the seed and the launch epoch where its Rust module imports them, and answers them from the launch', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(ROOT, 'target/rust-link-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Link', app: { id: 'test.imports', name: 'Link' }, rust: { data: { crate: 'link-data', type: 'link_data::Link', source: 'link_data::Link' } } }));
    // The module answers a source by its name's first letter: `g…` the seed, any other the epoch and the clock.
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource grow = grow() as shape number\n  resource valid = valid() as shape number\n  view\n    column\n      text `${grow}` testId="seed"\n      text `${valid}` testId="epoch"\n');
    const build = (name, imported, ...flags) => {
      const data = resolve(dir, name), out = resolve(dir, `${name}-dist`);
      mkdirSync(resolve(data, 'rust/wasm'), { recursive: true });
      writeFileSync(resolve(data, 'rust/wasm/app.module.wasm'), abiModuleWithImports(imported));
      const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'rust-link', '--data', data, '--out', out, '--render', 'none', ...flags], { cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
      expect(built.status, built.stdout + built.stderr).toBe(0);
      return out;
    };
    const entry = out => readFileSync(resolve(out, builtFile(out, 'app.js')), 'utf8');
    // `epochAtZero` is the launch epoch's own read (clock.js `launchEpoch`). The second module imports the entropy draw
    // alone, which reads nothing of the runtime's. Both import from the table, which each page ships.
    const clock = build('clock', 4, '--production'), entropy = build('entropy', 1, '--production');
    expect(entry(clock)).toContain('epochAtZero');
    expect(entry(entropy)).not.toContain('epochAtZero');
    for (const out of [clock, entropy]) {
      expect(readdirSync(out).filter(f => f.endsWith('.js')).some(f => readFileSync(resolve(out, f), 'utf8').includes('overlay must be deterministic'))).toBe(true);
    }
    const dist = build('driven', 4);
    // A release over a bake ships the bake's module, whatever `--data` holds, so it links what that one imports.
    expect(entry(build('over', 1, '--production', '--plan', resolve(dist, 'app.plan')))).toContain('epochAtZero');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(`${server.url.href}?agent&seed=7&epoch=1000`);
    await page.waitForFunction(() => document.querySelector('[data-testid="seed"]')?.textContent === '7');
    expect(await page.getByTestId('epoch').textContent()).toBe('1000');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

test('production --plan build stages exact.json.rust cards for both linking and publication against tampering and TOCTOU swaps', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(ROOT, 'target/rust-stage-'));
  const sha = (b) => createHash('sha256').update(b).digest('hex');
  try {
    const app = resolve(dir, 'app'), bake = resolve(dir, 'bake'), dist = resolve(dir, 'dist');
    mkdirSync(app, { recursive: true });
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Link', app: { id: 'test.imports', name: 'Link' }, rust: { data: { crate: 'link-data', type: 'link_data::Link', source: 'link_data::Link' } } }));
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  resource grow = grow() as shape number\n  view\n    text `${grow}`\n');
    const wasm1 = Buffer.from(abiModuleWithImports(4)), wasm2 = Buffer.from(abiModuleWithImports(1));
    const native1 = Buffer.from('native-v1'), native2 = Buffer.from('native-v2-swapped');
    const mkReceipt = (executor, file, bytes, extra = {}) => Buffer.from(JSON.stringify({ executor, module: { file, bytes: bytes.length, sha256: sha(bytes) }, ...extra }));
    const rWasm1 = mkReceipt('wasm', 'app.module.wasm', wasm1);
    const rWasm2 = mkReceipt('wasm', 'app.module.wasm', wasm2, { note: 'swapped-longer-receipt' });
    const rNat1 = mkReceipt('native', 'app.module.dylib', native1, { target: 'aarch64-apple-darwin' });
    const rNat2 = mkReceipt('native', 'app.module.dylib', native2, { target: 'aarch64-apple-darwin', note: 'swapped' });
    const set1 = new Map([
      ['rust/wasm/app.module.wasm', wasm1], ['rust/wasm/app.module.json', rWasm1],
      ['rust/native/aarch64-apple-darwin/app.module.dylib', native1], ['rust/native/aarch64-apple-darwin/app.module.json', rNat1],
    ]);
    const set2 = new Map([
      ['rust/wasm/app.module.wasm', wasm2], ['rust/wasm/app.module.json', rWasm2],
      ['rust/native/aarch64-apple-darwin/app.module.dylib', native2], ['rust/native/aarch64-apple-darwin/app.module.json', rNat2],
    ]);
    // Compile app.plan once via a dev build, then populate bake with rust1 + exact.json.
    mkdirSync(resolve(dir, 'seed/rust/wasm'), { recursive: true });
    writeFileSync(resolve(dir, 'seed/rust/wasm/app.module.wasm'), wasm1);
    const seed = spawnSync(process.execPath, ['host/web-js/build.mjs', 'rust-stage', '--data', resolve(dir, 'seed'), '--out', bake, '--render', 'none'], { cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8' });
    expect(seed.status, seed.stdout + seed.stderr).toBe(0);
    const planBytes = readFileSync(resolve(bake, 'app.plan'));
    const writeSet = (rootDir, files) => { for (const [k, v] of files) { mkdirSync(dirname(resolve(rootDir, k)), { recursive: true }); writeFileSync(resolve(rootDir, k), v); } };
    const meta = { id: 'test.imports', displayName: 'Link' };
    const env1 = sealEnvelope({ ...webEnvelope(meta, planBytes, []), rust: rustCards(set1) }).bytes;
    const env2 = sealEnvelope({ ...webEnvelope(meta, planBytes, []), rust: rustCards(set2) }).bytes;
    writeSet(bake, set1);
    writeFileSync(resolve(bake, 'exact.json'), env1);
    const runProd = (out) => spawnSync(process.execPath, ['host/web-js/build.mjs', 'rust-stage', '--plan', resolve(bake, 'app.plan'), '--out', out, '--production', '--render', 'none'], { cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: app, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8' });

    // Pre-staging receipt or module tampering and symlinks are refused without publishing.
    writeFileSync(resolve(bake, 'rust/wasm/app.module.json'), rWasm2);
    const badReceipt = runProd(resolve(dir, 'bad-receipt'));
    expect(badReceipt.status).toBe(1);
    expect(badReceipt.stderr).toContain('staged rust rust/wasm/app.module.json does not match exact.json');
    expect(existsSync(resolve(dir, 'bad-receipt/index.html'))).toBe(false);
    writeFileSync(resolve(bake, 'rust/wasm/app.module.json'), rWasm1);

    writeFileSync(resolve(bake, 'rust/wasm/app.module.wasm'), wasm2);
    const badWasm = runProd(resolve(dir, 'bad-wasm'));
    expect(badWasm.status).toBe(1);
    expect(badWasm.stderr).toContain('staged rust rust/wasm/app.module.wasm does not match exact.json');
    expect(existsSync(resolve(dir, 'bad-wasm/index.html'))).toBe(false);
    writeFileSync(resolve(bake, 'rust/wasm/app.module.wasm'), wasm1);

    if (process.platform !== 'win32') {
      rmSync(resolve(bake, 'rust/wasm/app.module.json'));
      const outside = resolve(dir, 'outside.json');
      writeFileSync(outside, rWasm1);
      symlinkSync(outside, resolve(bake, 'rust/wasm/app.module.json'));
      const sym = runProd(resolve(dir, 'bad-sym'));
      expect(sym.status).toBe(1);
      expect(existsSync(resolve(dir, 'bad-sym/index.html'))).toBe(false);
      rmSync(resolve(bake, 'rust/wasm/app.module.json'));
      writeFileSync(resolve(bake, 'rust/wasm/app.module.json'), rWasm1);
    }

    // Post-staging swap of rust receipt, rust wasm, native artifact, and exact.json cannot reach linking or dist.
    const swapDir = resolve(dir, 'swap');
    writeSet(swapDir, set2);
    writeFileSync(resolve(swapDir, 'exact.json'), env2);
    const toctou = `
      import { mock } from 'bun:test';
      import { readFileSync, writeFileSync } from 'node:fs';
      const modPath = ${JSON.stringify(resolve(ROOT, 'host/web-js/module.mjs'))};
      const actual = await import(modPath), orig = actual.stageBakePlans;
      mock.module(modPath, () => ({ ...actual, stageBakePlans(...args) {
        const res = orig(...args);
        for (const f of ['exact.json', 'rust/wasm/app.module.json', 'rust/wasm/app.module.wasm', 'rust/native/aarch64-apple-darwin/app.module.json', 'rust/native/aarch64-apple-darwin/app.module.dylib'])
          writeFileSync(${JSON.stringify(bake)} + '/' + f, readFileSync(${JSON.stringify(swapDir)} + '/' + f));
        return res;
      } }));
      process.argv = [process.execPath, ${JSON.stringify(resolve(ROOT, 'host/web-js/build.mjs'))}, 'rust-stage', '--plan', ${JSON.stringify(resolve(bake, 'app.plan'))}, '--out', ${JSON.stringify(dist)}, '--production', '--render', 'none'];
      await import(${JSON.stringify(resolve(ROOT, 'host/web-js/build.mjs'))});
    `;
    const ok = spawnSync(process.execPath, ['-e', toctou], { cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: app, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8' });
    expect(ok.status, ok.stdout + ok.stderr).toBe(0);
    // Linked entry reflects staged wasm1 (clock/epoch import), not swapped wasm2 (entropy only).
    expect(readFileSync(resolve(dist, builtFile(dist, 'app.js')), 'utf8')).toContain('epochAtZero');
    const shippedEnv = JSON.parse(readFileSync(resolve(dist, 'exact.json'), 'utf8'));
    for (const [rel, expected] of set1) {
      const published = readFileSync(resolve(dist, rel));
      expect(published.equals(expected)).toBe(true);
    }
    expect(shippedEnv.rust.wasm.receipt.bytes).toBe(rWasm1.length);
    expect(shippedEnv.rust.wasm.receipt.sha256).toBe(sha(rWasm1));
    expect(shippedEnv.rust.wasm.module.bytes).toBe(wasm1.length);
    expect(shippedEnv.rust.wasm.module.sha256).toBe(sha(wasm1));
    expect(shippedEnv.rust.native.module.bytes).toBe(native1.length);
    expect(shippedEnv.rust.native.module.sha256).toBe(sha(native1));
    expect(readFileSync(resolve(bake, 'rust/wasm/app.module.json')).equals(rWasm2)).toBe(true);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

test('rust-host.js wires closed 4-import table across initial load, memory.grow, tainting, overlay refusal and trap recovery, and rust-data.js alone refuses a module that imports any of it', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-rust-data-imports-'));
  const prevEntropy = globalThis.__exactAmbientEntropy;
  const prevClock = globalThis.__exactClock;
  try {
    for (const name of ['rust-data.js', 'rust-host.js', 'held.js', 'rt-link.js']) {
      copyFileSync(resolve(ROOT, 'host/web-js', name), resolve(dir, name));
    }
    writeFileSync(resolve(dir, 'admission.js'), 'export const admitsSecret = () => true; export const createRequestExecutor = () => async () => ({}); export const fetchHostAsset = async () => { throw new Error("unused"); }; export const sameGrantDeclaration = () => true;\n');
    writeFileSync(resolve(dir, 'admission-data.js'), "export const rustGrantSet = { entries: [['', '', ['secret-keep', 'k']]] };\n");
    writeFileSync(resolve(dir, 'http-body.js'), 'export const boundedHttpBody = async () => new Uint8Array(); export const longPollRefusal = () => null; export const streamed = async () => ({});\n');
    const { rt } = await import(pathToFileURL(resolve(dir, 'rt-link.js')).href);
    Object.assign(rt, { clock: { now: 125, agent: true }, time() {}, agentSeed: () => 42, epoch: () => 1767225600000, journal: [] });
    const { install } = await import(pathToFileURL(resolve(dir, 'rust-host.js')).href);
    const bytes = abiModuleWithImports(), load = async p => p.endsWith('.wasm') ? bytes.buffer.slice(0) : new ArrayBuffer(0);
    let entropyCalls = 0, clockCalls = 0;
    globalThis.__exactAmbientEntropy = () => { entropyCalls++; };
    globalThis.__exactClock = () => { clockCalls++; };
    const data = { q: [] };
    await install(data, { valid: '|n', grow: '|n', big: '|n', oob: '|n', trap: '|n' }, load);

    const store = { map: new Map(), set() {} };
    expect(data.answer('valid', [], store, 'valid').v).toBe(1767225600125);
    expect(entropyCalls).toBeGreaterThan(0);
    expect(clockCalls).toBeGreaterThan(0);

    // memory.grow + live memory.buffer re-read + agent_seed value.
    expect(data.answer('grow', [], store, 'grow').v).toBe(42);

    // Bounds checks: > 65536 and OOB refused cleanly; instance recovers with imports wired.
    expect(() => data.answer('big', [], store, 'big')).toThrow(/65536/);
    expect(() => data.answer('oob', [], store, 'oob')).toThrow(/out of bounds/);

    // Overlay refuses ambient clock/entropy reads and recovers cleanly.
    expect(() => data.overlay('valid', [], 1, [])).toThrow(/overlay must be deterministic/);

    // Trap recovery preserves all 4 imports on the fresh instance.
    expect(() => data.answer('trap', [], store, 'trap')).toThrow();
    rt.clock.now = 500;
    expect(data.answer('valid', [], store, 'valid').v).toBe(1767225600500);

    // A page whose module imported nothing when it was built installs it with rust-data.js alone, which has no table
    // and names each import it refuses.
    const alone = await import(pathToFileURL(resolve(dir, 'rust-data.js')).href);
    await expect(alone.install({ q: [] }, {}, load)).rejects.toThrow('Rust module has unsupported imports: exact_data.random, exact_data.agent_seed, exact_clock.now, exact_clock.epoch');
    // The table refuses by name a module named as a member of `Object.prototype`, and, in an entry that linked no
    // answer to the seed and the clock (rust-link.js), a module that imports them.
    const odd = minimalImportModule([['constructor', 'keys', 1]]);
    await expect(install({ q: [] }, {}, async p => p.endsWith('.wasm') ? odd.buffer.slice(0) : new ArrayBuffer(0))).rejects.toThrow('Rust module has unsupported imports: constructor.keys');
    delete rt.epoch;
    await expect(install({ q: [] }, {}, load)).rejects.toThrow('Rust module has unsupported imports: exact_data.agent_seed, exact_clock.now, exact_clock.epoch');
  } finally {
    globalThis.__exactAmbientEntropy = prevEntropy;
    globalThis.__exactClock = prevClock;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('host/web/rust-glue.js wires closed 4-import table and refuses overlay ambient calls and disallowed imports', () => {
  const mem = new WebAssembly.Memory({ initial: 2 });
  const runtime = rustRuntime(() => mem, { agentSeed: () => 99, clockNow: () => 250, clockEpoch: () => 1000 });
  const write = bytes => { new Uint8Array(mem.buffer, 0, bytes.length).set(bytes); return bytes.length; };

  // Disallowed import returns 0 (load refused), and the console names it, a member of `Object.prototype` too.
  const said = [], error = console.error;
  console.error = (...parts) => said.push(parts.join(' '));
  try {
    for (const bad of [['wbg', '__wbindgen_throw', 1], ['constructor', 'keys', 1]]) expect(runtime.load(0, write(minimalImportModule([bad])), ABI)).toBe(0);
  } finally { console.error = error; }
  expect(said.map(line => line.split('unsupported imports: ')[1])).toEqual(['wbg.__wbindgen_throw', 'constructor.keys']);

  // Valid 4-import module loads and answers op 0 (meta) and op 3 (call), refuses op 5 (overlay).
  const good = abiModuleWithImports();
  const id = runtime.load(0, write(good), ABI);
  expect(id).toBeGreaterThan(0);

  const req = (op, src = 'ok') => {
    const s = new TextEncoder().encode(src), b = new Uint8Array(9 + s.length), d = new DataView(b.buffer);
    d.setUint32(0, ABI, true); b[4] = op; d.setUint32(5, s.length, true); b.set(s, 9);
    return b;
  };
  const callReq = req(3, 'valid');
  const replyLen = runtime.call(id, 0, write(callReq));
  expect(replyLen).toBe(51);
  expect(runtime.read(id, 1024, replyLen)).toBe(0);
  expect(new DataView(mem.buffer, 1024, replyLen).getFloat64(43, true)).toBe(1250);

  // Overlay op 5 calling exact_clock.now fails (returns 0xffffffff).
  const overlayReq = req(5, 'valid');
  expect(runtime.call(id, 0, write(overlayReq))).toBe(0xffffffff);
  runtime.drop(id);
});

test('usesWasmGetrandom detects only normal wasm32 getrandom 0.3/0.4 dependencies', () => {
  const meta = (target, kind = null, version = '0.3.4') => ({
    packages: [{ id: 'app', name: 'app', version: '0.1.0' }, { id: 'gr', name: 'getrandom', version }],
    resolve: { root: 'app', nodes: [{ id: 'app', deps: [{ pkg: 'gr', dep_kinds: [{ kind, target }] }] }, { id: 'gr', deps: [] }] },
  });
  expect(usesWasmGetrandom(meta(null))).toBe(true);
  expect(usesWasmGetrandom(meta('cfg(target_arch = "wasm32")', null, '0.4.3'))).toBe(true);
  expect(usesWasmGetrandom(meta('cfg(not(target_arch = "wasm32"))'))).toBe(false);
  expect(usesWasmGetrandom(meta('cfg(unix)'))).toBe(false);
  expect(usesWasmGetrandom(meta(null, 'build'))).toBe(false);
  expect(usesWasmGetrandom(meta(null, 'dev'))).toBe(false);
  expect(usesWasmGetrandom(meta(null, null, '0.2.17'))).toBe(false);
  expect(usesWasmGetrandom({ packages: [], resolve: { nodes: [] } })).toBe(false);
});
