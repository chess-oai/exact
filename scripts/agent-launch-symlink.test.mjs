import { expect, test } from 'bun:test';
import { lstatSync, mkdirSync, mkdtempSync, realpathSync, rmSync, statSync, symlinkSync, unlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { webChanges, webInputDigests, webInputPresent } from './agent-launch.mjs';

test('a game build receipt hashes a directory symlink by its target and invalidates when repointed or removed', () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-game-dir-link-')));
  const dist = join(dir, 'dist');
  const firstTarget = join(dir, 'target-a');
  const secondTarget = join(dir, 'target-b');
  const linkPath = join(dir, 'art', 'linked-dir');
  try {
    mkdirSync(dist, { recursive: true });
    mkdirSync(join(dir, 'art'), { recursive: true });
    mkdirSync(firstTarget, { recursive: true });
    mkdirSync(secondTarget, { recursive: true });
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'GameLink', game: { entry: 'app.contract' } }));
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
    writeFileSync(join(firstTarget, 'a.txt'), 'a');
    writeFileSync(join(secondTarget, 'b.txt'), 'b');
    symlinkSync(firstTarget, linkPath, 'dir');

    const app = { dir, manifest: { game: { entry: 'app.contract' } } };
    const digests = webInputDigests(app, false, []);
    expect(typeof digests[linkPath]).toBe('string');
    expect(digests[linkPath].startsWith('link:')).toBe(true);
    const dirLinks = Object.entries(digests).filter(([k]) => {
      try { return lstatSync(k).isSymbolicLink() && statSync(k).isDirectory(); } catch { return false; }
    });
    expect(dirLinks.length).toBeGreaterThanOrEqual(1);
    expect(dirLinks.every(([, v]) => typeof v === 'string' && v.startsWith('link:'))).toBe(true);
    expect(webInputPresent(app, linkPath)).toBe(true);

    const marker = join(dist, '.exact-build.json');
    const writeReceipt = inputsAt => writeFileSync(marker, JSON.stringify({
      target: 'wasm',
      inputsAt,
      inputRoots: [],
      inputs: digests,
    }));
    const now = Date.now();
    writeReceipt(now + 10_000);
    expect(webChanges(dist, app, () => []).all).toEqual([]);

    // Repoint the directory symlink to an older directory: even with target mtime older than inputsAt,
    // the recorded `link:` digest detects the target change.
    const old = new Date(now - 60_000);
    utimesSync(secondTarget, old, old);
    unlinkSync(linkPath);
    symlinkSync(secondTarget, linkPath, 'dir');
    expect(webChanges(dist, app, () => []).all).toContain(linkPath);

    // Removing the directory symlink also invalidates the build receipt.
    unlinkSync(linkPath);
    expect(webInputPresent(app, linkPath)).toBe(false);
    expect(webChanges(dist, app, () => []).all).toContain(linkPath);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
