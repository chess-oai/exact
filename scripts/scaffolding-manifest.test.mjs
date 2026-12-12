import { test, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { applyPattern, createApp } from '../game/new.mjs';
import { hatch } from './exact.mjs';
import { writeRustApp } from './app-rust.mjs';

const DUPLICATE_MANIFEST = `{
  "name": "Dup App",
  "app": { "id": "com.example.dup", "name": "Dup App" },
  "host": { "web": {}, "linux": {} },
  "deploy": {
    "keys": {
      "k1": { "algorithm": "ml-dsa-65+ed25519", "public": "aaa" },
      "k1": { "algorithm": "ed25519", "public": "bbb" }
    }
  }
}
`;

function makeApp(dir, { authoredWorkspace = false } = {}) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'app.json'), DUPLICATE_MANIFEST);
  writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
  writeFileSync(join(dir, 'app.ts'), 'export const grants = "";\n');
  if (authoredWorkspace) {
    writeFileSync(join(dir, 'Cargo.toml'), '[workspace]\nmembers = ["web", "linux"]\ndefault-members = ["web"]\n');
  }
}

test('CLI scaffolding refuses app.json with repeated JSON member names instead of collapsing them', () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-dup-manifest-'));
  try {
    // 1. game/new.mjs applyPattern
    const patternDir = join(root, 'pattern-app');
    makeApp(patternDir);
    expect(() => applyPattern(patternDir, 'one-screen', { force: true })).toThrow(/repeats/i);
    expect(readFileSync(join(patternDir, 'app.json'), 'utf8')).toBe(DUPLICATE_MANIFEST);

    // 2. game/new.mjs update (non-authored -> refreshManifestPaths)
    const updateDir = join(root, 'update-app');
    makeApp(updateDir);
    expect(() => createApp(updateDir, { update: true })).toThrow(/repeats/i);
    expect(readFileSync(join(updateDir, 'app.json'), 'utf8')).toBe(DUPLICATE_MANIFEST);

    // 3. game/new.mjs update --without (authored workspace -> dropPlatform)
    const dropDir = join(root, 'drop-app');
    makeApp(dropDir, { authoredWorkspace: true });
    expect(() => createApp(dropDir, { update: true, without: 'linux' })).toThrow(/repeats/i);
    expect(readFileSync(join(dropDir, 'app.json'), 'utf8')).toBe(DUPLICATE_MANIFEST);

    // 4. scripts/exact.mjs hatch
    const hatchDir = join(root, 'hatch-app');
    makeApp(hatchDir);
    expect(() => hatch(['avatar', hatchDir], () => {})).toThrow(/repeats/i);
    expect(readFileSync(join(hatchDir, 'app.json'), 'utf8')).toBe(DUPLICATE_MANIFEST);

    // 5. scripts/app-rust.mjs writeRustApp
    const rustDir = join(root, 'rust-app');
    makeApp(rustDir);
    expect(() => writeRustApp(rustDir, 'rust-app', 'Rust App')).toThrow(/repeats/i);
    expect(readFileSync(join(rustDir, 'app.json'), 'utf8')).toBe(DUPLICATE_MANIFEST);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
