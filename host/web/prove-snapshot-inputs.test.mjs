import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { webSourceRoots } from './build.mjs';
import { webChanges, webInputDigests } from '../../scripts/agent-launch.mjs';

const write = (base, rel, body = '') => {
  const path = resolve(base, rel);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, body);
  return path;
};

const writeGameWorkspace = base => {
  write(base, 'app.json', JSON.stringify({ game: { assets: true } }));
  const contract = write(base, 'app.contract', 'component App\n  text "ok"\n');
  write(base, 'Cargo.toml', '[workspace]\nmembers = [".shells/web", ".shells/gpu"]\nresolver = "2"\n');
  write(
    base,
    'Cargo.lock',
    'version = 4\n\n[[package]]\nname = "sample-game-web"\nversion = "0.1.0"\n\n[[package]]\nname = "sample-game-gpu"\nversion = "0.1.0"\n',
  );
  write(base, '.shells/web/Cargo.toml', '[package]\nname = "sample-game-web"\nversion = "0.1.0"\nedition = "2021"\n');
  write(base, '.shells/web/src/lib.rs', '');
  write(base, '.shells/gpu/Cargo.toml', '[package]\nname = "sample-game-gpu"\nversion = "0.1.0"\nedition = "2021"\n');
  write(base, '.shells/gpu/src/lib.rs', '');
  return contract;
};

test('game web build inputs exclude ephemeral artifacts/prove/run-* snapshots in shared target', () => {
  const dir = mkdtempSync(join(realpathSync(tmpdir()), 'exact-prove-snapshot-inputs-'));
  try {
    const game = resolve(dir, 'sample-game');
    const target = resolve(game, 'target');
    const dist = resolve(game, 'artifacts/web-dist');
    const runA = resolve(game, 'artifacts/prove/run-aaa111');
    const runB = resolve(game, 'artifacts/prove/run-bbb222');

    writeGameWorkspace(game);

    // Simulate a prove run that compiled `run-aaa111/src` into the shared `game/target` directory.
    write(target, 'wasm32-unknown-unknown/debug/.cargo-lock', '');
    const snapContractA = write(runA, 'src/app.contract', 'component App\n  text "ok"\n');
    const snapArtA = write(runA, 'src/art/fox.glb', 'glb');
    write(
      target,
      'wasm32-unknown-unknown/debug/build/sample-game-web/0123456789abcdef/run/stdout',
      `cargo:rerun-if-changed=${snapContractA}\ncargo:rerun-if-changed=${snapArtA}\n`,
    );

    const app = {
      dir: game,
      workspace: game,
      target,
      manifest: { game: { assets: true } },
      crate: kind => `sample-game-${kind}`,
    };
    const inputRoots = webSourceRoots(app, false);
    const inputs = webInputDigests(app, false, inputRoots);
    const recordedPaths = [
      ...inputRoots.map(entry => (typeof entry === 'string' ? entry : entry.file ?? entry.exclude ?? '')),
      ...Object.keys(inputs),
    ];
    expect(recordedPaths.some(p => p.includes('artifacts/prove/run-'))).toBe(false);

    write(dist, '.exact-build.json', JSON.stringify({ inputs, inputRoots, inputsAt: Date.now() }));
    // Deleting the ephemeral prove run snapshot must not make the game's web dist stale.
    rmSync(runA, { recursive: true, force: true });
    expect(webChanges(dist, app).all).toEqual([]);

    // Conversely, building inside `run-bbb222/src` keeps its own files while excluding sibling `run-aaa111/src`.
    const snapSrcB = resolve(runB, 'src');
    const snapContractB = writeGameWorkspace(snapSrcB);
    write(
      target,
      'wasm32-unknown-unknown/debug/build/sample-game-web/fedcba9876543210/run/stdout',
      `cargo:rerun-if-changed=${snapContractB}\n`,
    );
    const snapAppB = {
      dir: snapSrcB,
      workspace: snapSrcB,
      target,
      manifest: { game: { assets: true } },
      crate: kind => `sample-game-${kind}`,
    };
    const snapRootsB = webSourceRoots(snapAppB, false);
    const snapFilesB = snapRootsB.map(entry => (typeof entry === 'string' ? entry : entry.file ?? ''));
    expect(snapFilesB).toContain(snapContractB);
    expect(snapFilesB.some(p => p.includes('run-aaa111'))).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
