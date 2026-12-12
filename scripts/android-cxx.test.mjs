import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { androidToolchainEnv, keptLibrary, loadAlignment, loadedImage } from './agent-android.mjs';
import { ANDROID_ABIS, androidAbis, androidHermesDir, ndkClangPrefix, soundLibraryCommand } from './android-abi.mjs';
import { PINNED_RUST, cargoProductClaims } from './app.mjs';
import { ANDROID_PAGE_SIZE, ANDROID_RELR, androidCargo } from './cargo-check.mjs';

// C++ that a data crate's build script compiles with the cc crate (as c++_static, `androidToolchainEnv`) and that
// throws: libc++_static.a leaves the exception runtime to libc++abi.a, and a shared library links with it undefined,
// which the device refuses to load.
let androidCxx;
try { androidCxx = spawnSync('rustup', ['target', 'list', '--installed', '--toolchain', PINNED_RUST], { encoding: 'utf8' }).stdout.split('\n').includes('aarch64-linux-android') && androidToolchainEnv(); } catch {}
test.skipIf(!androidCxx)('an Android library with C++ exceptions resolves the C++ runtime at its link', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-cxx-'));
  try {
    mkdirSync(resolve(dir, 'src'));
    writeFileSync(resolve(dir, 'Cargo.toml'), '[package]\nname = "cxx"\nversion = "0.1.0"\nedition = "2024"\n[lib]\ncrate-type = ["cdylib"]\n[build-dependencies]\ncc = "1"\n[workspace]\n');
    writeFileSync(resolve(dir, 'build.rs'), 'fn main() { cc::Build::new().cpp(true).file("throw.cpp").compile("throw"); }\n');
    writeFileSync(resolve(dir, 'throw.cpp'), '#include <stdexcept>\nextern "C" int throws(int n) { try { if (n) throw std::length_error("n"); } catch (const std::length_error &) { return 1; } return 0; }\n');
    writeFileSync(resolve(dir, 'src/lib.rs'), 'unsafe extern "C" { fn throws(n: i32) -> i32; }\n#[unsafe(no_mangle)]\npub extern "C" fn fixture(n: i32) -> i32 { unsafe { throws(n) } }\n');
    // The workspace's lock, so the build takes the cc it already has, offline.
    writeFileSync(resolve(dir, 'Cargo.lock'), readFileSync(resolve(import.meta.dir, '../Cargo.lock')));
    const env = { ...androidCxx, RUSTUP_TOOLCHAIN: PINNED_RUST, CARGO_TARGET_DIR: resolve(dir, 'target') };
    const built = spawnSync(...androidCargo('cargo', ['build', '--offline', '--target', 'aarch64-linux-android'], { cwd: dir, env, encoding: 'utf8' }));
    expect(built.status, built.stderr).toBe(0);
    const symbols = spawnSync(env.AR_aarch64_linux_android.replace(/llvm-ar(?=[^/\\]*$)/, 'llvm-nm'), ['-D', '--undefined-only', resolve(dir, 'target/aarch64-linux-android/debug/libcxx.so')], { encoding: 'utf8' });
    expect(symbols.status).toBe(0);
    expect(symbols.stdout.split('\n').filter((line) => /_ZTI|_ZTV|_ZNSt|__cxa_(throw|begin)/.test(line))).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

// Android 10 (API 29, `host.android.minimumOS` "10") reads packed relative relocations only from the DT_ANDROID_RELR
// tags; it ignores the standard DT_RELR ones, which API 30 added, runs the library's constructors unrelocated and dies
// in the linker (https://android.googlesource.com/platform/ndk/+/master/docs/BuildSystemMaintainers.md#relr-and-relocation-packing).
test.skipIf(!androidCxx)('an Android library packs its relative relocations under the tags Android 10 reads', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-relr-'));
  try {
    mkdirSync(resolve(dir, 'src'));
    writeFileSync(resolve(dir, 'Cargo.toml'), '[package]\nname = "relr"\nversion = "0.1.0"\nedition = "2024"\n[lib]\ncrate-type = ["cdylib"]\n[workspace]\n');
    // Pointers in data: each is a relative relocation.
    writeFileSync(resolve(dir, 'src/lib.rs'), 'static WORDS: [&str; 4] = ["a", "b", "c", "d"];\n#[unsafe(no_mangle)]\npub extern "C" fn fixture(n: usize) -> usize { WORDS[n % 4].len() }\n');
    const env = { ...androidCxx, RUSTUP_TOOLCHAIN: PINNED_RUST, CARGO_TARGET_DIR: resolve(dir, 'target') };
    const built = spawnSync(...androidCargo('cargo', ['build', '--offline', '--target', 'aarch64-linux-android'], { cwd: dir, env, encoding: 'utf8' }));
    expect(built.status, built.stderr).toBe(0);
    const dynamic = spawnSync(env.AR_aarch64_linux_android.replace(/llvm-ar(?=[^/\\]*$)/, 'llvm-readelf'), ['-d', resolve(dir, 'target/aarch64-linux-android/debug/librelr.so')], { encoding: 'utf8' });
    expect(dynamic.status).toBe(0);
    const tags = dynamic.stdout.split('\n').map((line) => /^\s*0x[0-9a-f]+ \((\w+)\)/.exec(line)?.[1]).filter(Boolean);
    expect(tags.filter((tag) => /RELR/.test(tag)).sort()).toEqual(['ANDROID_RELR', 'ANDROID_RELRENT', 'ANDROID_RELRSZ']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

test('armeabi-v7a resolves NDK armv7a compilers, Cargo flags, locks and Hermes policy', () => {
  const target = 'armv7-linux-androideabi';
  expect(ANDROID_ABIS['armeabi-v7a']).toBe(target);
  expect(ndkClangPrefix(target)).toBe('armv7a-linux-androideabi');
  expect(ndkClangPrefix('aarch64-linux-android')).toBe('aarch64-linux-android');
  expect(androidAbis()).toEqual(['arm64-v8a']);
  expect(androidAbis('arm64-v8a,armeabi-v7a')).toEqual(['arm64-v8a', 'armeabi-v7a']);
  expect(() => androidAbis('mips')).toThrow('--abis');

  const [, argv, options] = androidCargo('cargo', ['build', `--target=${target}`],
    { env: { CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_RUSTFLAGS: '-llog' } });
  expect(argv).toContain(`build.rustflags=["${ANDROID_PAGE_SIZE}","${ANDROID_RELR}","-Clink-arg=-lc++abi"]`);
  expect(options.env.CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_RUSTFLAGS).toBe(`-llog ${ANDROID_PAGE_SIZE} ${ANDROID_RELR} -Clink-arg=-lc++abi`);

  const locks = cargoProductClaims({ target: '/tmp/exact-target' }, target, [{ name: 'caltrain-android' }]);
  expect(locks).toEqual(['/tmp/exact-target/.android-cargo-locks/armv7-linux-androideabi/libcaltrain_android.lock']);

  const noCargo = resolve(tmpdir(), 'exact-no-hermes-cargo');
  expect(androidHermesDir({ HERMES_LEAN_SYS_DIR: '/host', CARGO_HOME: noCargo }, '/arm64', target)).toBeNull();
  expect(androidHermesDir({ HERMES_LEAN_SYS_DIR_armv7_linux_androideabi: '/armv7' }, '/arm64', target)).toBe('/armv7');

  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-armv7-ndk-'));
  try {
    const macBin = resolve(dir, 'toolchains/llvm/prebuilt/darwin-x86_64/bin');
    mkdirSync(macBin, { recursive: true });
    writeFileSync(resolve(macBin, 'armv7a-linux-androideabi29-clang'), '');
    const macEnv = androidToolchainEnv({ ANDROID_NDK_HOME: dir }, 'darwin', 29, target);
    expect(macEnv.CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER).toBe(resolve(macBin, 'armv7a-linux-androideabi29-clang'));
    expect(macEnv.CC_armv7_linux_androideabi).toBe(resolve(macBin, 'armv7a-linux-androideabi29-clang'));
    expect(macEnv.CXX_armv7_linux_androideabi).toBe(resolve(macBin, 'armv7a-linux-androideabi29-clang++'));
    expect(soundLibraryCommand('libexact_sound.so', macEnv, target)[0]).toBe(macEnv.CC_armv7_linux_androideabi);

    const winBin = resolve(dir, 'toolchains/llvm/prebuilt/windows-x86_64/bin');
    mkdirSync(winBin, { recursive: true });
    writeFileSync(resolve(winBin, 'armv7a-linux-androideabi29-clang.cmd'), '');
    const winEnv = androidToolchainEnv({ ANDROID_NDK_HOME: dir }, 'win32', 29, target);
    expect(soundLibraryCommand('libexact_sound.so', winEnv, target).slice(0, 2)).toEqual([
      resolve(winBin, 'clang.exe'),
      '--target=armv7a-linux-androideabi29',
    ]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('ELF32 loadAlignment, loadedImage and keptLibrary read 32-bit program headers', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-elf32-'));
  try {
    const elf32Align = (aligns) => {
      const bytes = Buffer.alloc(52 + 32 * aligns.length);
      bytes[4] = 1; // ELFCLASS32
      bytes.writeUInt32LE(52, 0x1c); bytes.writeUInt16LE(32, 0x2a); bytes.writeUInt16LE(aligns.length, 0x2c);
      aligns.forEach(([type, align], i) => {
        bytes.writeUInt32LE(type, 52 + 32 * i);
        bytes.writeUInt32LE(align, 52 + 32 * i + 0x1c);
      });
      const path = resolve(dir, `${aligns.length}.so`);
      writeFileSync(path, bytes);
      return path;
    };
    expect(loadAlignment(elf32Align([[1, 0x4000], [1, 0x4000], [6, 4]]))).toBe(16384);
    expect(loadAlignment(elf32Align([[1, 0x4000], [1, 0x1000], [2, 4], [1, 0x4000]]))).toBe(4096);

    const elf32 = (code, { tail = 0, shoff = 0 } = {}) => {
      const head = Buffer.alloc(52 + 32 * 3), text = Buffer.from(code);
      head[4] = 1; // ELFCLASS32
      head.writeUInt32LE(52, 0x1c); head.writeUInt32LE(shoff, 0x20); head.writeUInt16LE(32, 0x2a); head.writeUInt16LE(3, 0x2c);
      const load = (i, offset, length) => {
        head.writeUInt32LE(1, 52 + 32 * i);
        head.writeUInt32LE(offset, 52 + 32 * i + 0x04);
        head.writeUInt32LE(length, 52 + 32 * i + 0x10);
      };
      load(0, 0, head.length); load(1, head.length, text.length); head.writeUInt32LE(4, 52 + 32 * 2);
      return Buffer.concat([head, text, Buffer.alloc(tail, 7)]);
    };
    const staged = elf32('one armv7 build');
    expect(loadedImage(staged)).toMatch(/^[0-9a-f]{64}$/);
    expect(keptLibrary(staged, elf32('one armv7 build', { shoff: 4096 }), ['app', 'canvas'])).toBe(null);
    expect(keptLibrary(elf32('one armv7 build', { tail: 4096 }), staged, ['app', 'canvas'])).toBe(null);
    expect(keptLibrary(staged, elf32('other armv7 build'), ['app', 'canvas'])).toContain('is not the one this build made');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

let androidArmv7;
try {
  androidArmv7 = spawnSync('rustup', ['target', 'list', '--installed', '--toolchain', PINNED_RUST], { encoding: 'utf8' })
    .stdout.split('\n').includes('armv7-linux-androideabi')
    && androidToolchainEnv(process.env, process.platform, undefined, 'armv7-linux-androideabi');
} catch {}
test.skipIf(!androidArmv7)('an armv7 Android library is ELF32, 16 KB aligned, and uses DT_ANDROID_RELR', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-armv7-relr-'));
  try {
    mkdirSync(resolve(dir, 'src'));
    writeFileSync(resolve(dir, 'Cargo.toml'), '[package]\nname = "relr32"\nversion = "0.1.0"\nedition = "2024"\n[lib]\ncrate-type = ["cdylib"]\n[workspace]\n');
    writeFileSync(resolve(dir, 'src/lib.rs'), 'static WORDS: [&str; 4] = ["a", "b", "c", "d"];\n#[unsafe(no_mangle)]\npub extern "C" fn fixture(n: usize) -> usize { WORDS[n % 4].len() }\n');
    const env = { ...androidArmv7, RUSTUP_TOOLCHAIN: PINNED_RUST, CARGO_TARGET_DIR: resolve(dir, 'target') };
    const built = spawnSync(...androidCargo('cargo', ['build', '--offline', '--target', 'armv7-linux-androideabi'], { cwd: dir, env, encoding: 'utf8' }));
    expect(built.status, built.stderr).toBe(0);
    const library = resolve(dir, 'target/armv7-linux-androideabi/debug/librelr32.so');
    expect(loadAlignment(library)).toBe(16384);
    expect(loadedImage(readFileSync(library))).toMatch(/^[0-9a-f]{64}$/);
    const readelf = env.AR_armv7_linux_androideabi.replace(/llvm-ar(?=[^/\\]*$)/, 'llvm-readelf');
    const header = spawnSync(readelf, ['-h', library], { encoding: 'utf8' });
    expect(header.status).toBe(0);
    expect(header.stdout).toContain('ELF32');
    expect(header.stdout).toContain('ARM');
    const dynamic = spawnSync(readelf, ['-d', library], { encoding: 'utf8' });
    expect(dynamic.status).toBe(0);
    const tags = dynamic.stdout.split('\n').map((line) => /^\s*0x[0-9a-f]+ \((\w+)\)/.exec(line)?.[1]).filter(Boolean);
    expect(tags.filter((tag) => /RELR/.test(tag)).sort()).toEqual(['ANDROID_RELR', 'ANDROID_RELRENT', 'ANDROID_RELRSZ']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);
