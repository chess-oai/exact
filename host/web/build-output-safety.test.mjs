// Regression tests for web build and JS dev-loop output safety:
// default-output refusal before app setup, same-volume dev staging, dev destination
// ownership checks, `--check` preserving published sites, wasm `.previous` ownership,
// and direct JS static asset copies through symlinked `--out` parents.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { build as devBuild } from '../web-js/dev.mjs';
import { stopBuildWorker } from '../web-js/dev-incremental.mjs';
import { createOutputStage, WEB_OUTPUT_MARK } from '../../scripts/web-build.mjs';
import { foreignBeside } from './generations.mjs';
import { replaceBuild } from './serve.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const write = (dir, file, text) => {
  const path = resolve(dir, file);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  return path;
};

function makeFixture() {
  mkdirSync(resolve(ROOT, 'target'), { recursive: true });
  const dir = realpathSync(mkdtempSync(resolve(ROOT, 'target/web-output-safety-')));
  const app = resolve(dir, 'app');
  write(app, 'app.json', JSON.stringify({ name: 'Safety', app: { id: 'test.web-safety', name: 'Safety' } }));
  write(app, 'app.contract', 'routes nav\n  home "/"\ncomponent App\n  view\n    text "hello"\n');
  const run = (entry, args, { cwd = dir, env = {} } = {}) => {
    const res = spawnSync(process.execPath, [resolve(ROOT, entry), ...args], {
      cwd, env: { ...process.env, EXACT_APP_DIR: '', EXACT_WEB_DIST: '', ...env }, encoding: 'utf8', timeout: 120_000,
    });
    if (res.error) throw res.error;
    return res;
  };
  return { dir, app, run, close: () => rmSync(dir, { recursive: true, force: true }) };
}

test.skipIf(process.platform === 'win32')('default web output refusal runs before app lock and file: dependency refresh', () => {
  const { dir, app, run, close } = makeFixture();
  try {
    write(dir, 'pkg/package.json', JSON.stringify({ name: 'local-pkg', version: '1.0.0', main: 'index.js' }));
    write(dir, 'pkg/index.js', 'export const v = 2;\n');
    write(app, 'package.json', JSON.stringify({ name: 'safety', dependencies: { 'local-pkg': 'file:../pkg' } }));
    const keep = write(app, 'target/web-dist/keep.txt', 'keep');
    const res = run('host/web/build.mjs', [app, '--render', 'none'], { env: { CARGO_TARGET_DIR: resolve(app, 'target') } });
    expect(res.status).toBe(2);
    expect(res.stderr).toContain(`--out ${resolve(app, 'target/web-dist')} holds files this build did not write (keep.txt)`);
    expect(readFileSync(keep, 'utf8')).toBe('keep');
    expect(existsSync(resolve(app, 'target/.exact-app-use.lock'))).toBe(false);
    expect(existsSync(resolve(app, 'node_modules/local-pkg'))).toBe(false);
  } finally { close(); }
});

test('JS dev loop stages on the output volume and refuses unowned destinations without modifying them', async () => {
  const { dir, app, run, close } = makeFixture();
  const separateRoot = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-dev-separate-dist-')));
  try {
    // 1. Stage is created beside dist (on dist's volume), not under app.target.
    const dist = resolve(separateRoot, 'web-out');
    const staged = createOutputStage(dist, foreignBeside);
    try {
      expect(dirname(staged.stage)).toBe(dirname(dist));
      expect(staged.stage.startsWith(`${dist}.stage-`)).toBe(true);
      expect(staged.stage.startsWith(resolve(app, 'target'))).toBe(false);
    } finally { rmSync(staged.stage, { recursive: true, force: true }); }

    // 2. Real JS dev build publishes to a dist outside app.target using a sibling stage on dist's volume.
    const appObj = {
      dir: app, target: resolve(app, 'target'), name: 'safety', id: 'test.web-safety', displayName: 'Safety',
      manifest: { name: 'Safety', app: { id: 'test.web-safety', name: 'Safety' } },
    };
    const built = await devBuild(appObj, dist);
    expect(built.error).toBeNull();
    expect(existsSync(resolve(dist, 'index.html'))).toBe(true);
    expect(existsSync(resolve(dist, '.exact-web-output'))).toBe(true);
    expect(existsSync(resolve(dist, '.exact-build.json'))).toBe(true);
    expect(readdirSync(separateRoot).filter(n => n.startsWith('web-out.stage-'))).toEqual([]);

    // 3. Direct devBuild refuses a source directory before creating any stage or lock.
    const srcDir = resolve(dir, 'src-dir');
    const note = write(srcDir, 'main.ts', 'export const keep = 1;\n');
    const refused = await devBuild(appObj, srcDir);
    expect(refused.error).toContain(`--out ${srcDir} holds files this build did not write (main.ts)`);
    expect(readFileSync(note, 'utf8')).toBe('export const keep = 1;\n');
    expect(readdirSync(dir).filter(n => n.startsWith('src-dir.'))).toEqual([]);

    // 4. `host/web/dev.mjs` with EXACT_WEB_DIST pointing at a source directory or foreign .previous exits 2 immediately.
    const cliSrc = run('host/web/dev.mjs', ['--app', app], { env: { EXACT_WEB_DIST: srcDir } });
    expect(cliSrc.status).toBe(2);
    expect(cliSrc.stderr).toContain(`--out ${srcDir} holds files this build did not write (main.ts)`);
    expect(readFileSync(note, 'utf8')).toBe('export const keep = 1;\n');
    expect(readdirSync(dir).filter(n => n.startsWith('src-dir.'))).toEqual([]);

    const foreignPrevDist = resolve(separateRoot, 'with-foreign-prev');
    const prevKeep = write(`${foreignPrevDist}.previous`, 'user.txt', 'do not delete');
    const cliPrev = run('host/web/dev.mjs', ['--app', app], { env: { EXACT_WEB_DIST: foreignPrevDist } });
    expect(cliPrev.status).toBe(2);
    expect(cliPrev.stderr).toContain(`${foreignPrevDist}.previous`);
    expect(readFileSync(prevKeep, 'utf8')).toBe('do not delete');

    // 5. Mid-build swap race: beforeSwap under replaceBuild's lock refuses if dist turned foreign.
    const raced = resolve(separateRoot, 'raced');
    const { target, stage, checkOutput } = createOutputStage(raced, foreignBeside);
    try {
      write(stage, 'index.html', '<p>new</p>');
      write(stage, WEB_OUTPUT_MARK, '');
      const foreign = write(raced, 'user-file.txt', 'mine');
      expect(() => replaceBuild(stage, target, checkOutput)).toThrow(`--out ${raced} holds files this build did not write (user-file.txt)`);
      expect(readFileSync(foreign, 'utf8')).toBe('mine');
    } finally { rmSync(stage, { recursive: true, force: true }); }
  } finally {
    await stopBuildWorker();
    rmSync(separateRoot, { recursive: true, force: true });
    close();
  }
}, 180_000);

test('direct JS --check --out <dist> preserves an existing published site', () => {
  const { dir, app, run, close } = makeFixture();
  try {
    write(app, 'assets/logo.txt', 'logo');
    const dist = resolve(dir, 'dist');
    const full = run('host/web-js/build.mjs', [app, '--render', 'none', '--out', dist]);
    expect(full.status, full.stdout + full.stderr).toBe(0);
    const snapshot = () => Object.fromEntries(
      readdirSync(dist, { recursive: true, withFileTypes: true })
        .filter(e => e.isFile())
        .map(e => {
          const fullPath = resolve(e.parentPath, e.name);
          return [fullPath.slice(dist.length + 1), readFileSync(fullPath, 'utf8')];
        })
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
    );
    const before = snapshot();
    expect(Object.keys(before)).toContain('index.html');
    expect(Object.keys(before)).toContain('app.plan');
    expect(Object.keys(before)).toContain('assets/logo.txt');

    // Passing --check leaves the published site untouched.
    const okCheck = run('host/web-js/build.mjs', [app, '--check', '--out', dist]);
    expect(okCheck.status, okCheck.stdout + okCheck.stderr).toBe(0);
    expect(snapshot()).toEqual(before);

    // Failing --check also leaves the published site untouched.
    write(app, 'app.ts', 'export const grants = ""; export const answer: number = "not a number";\n');
    const badCheck = run('host/web-js/build.mjs', [app, '--check', '--out', dist]);
    expect(badCheck.status).toBe(1);
    expect(snapshot()).toEqual(before);

    // Input flags inside --out are still refused even under --check.
    const inside = run('host/web-js/build.mjs', [app, '--check', '--plan', 'dist/app.plan', '--out', 'dist']);
    expect(inside.status).toBe(2);
    expect(inside.stderr).toContain('--plan dist/app.plan is inside --out dist');
    expect(snapshot()).toEqual(before);
  } finally { close(); }
}, 180_000);

test.each(['existing-dist-dir', 'existing-dist-symlink', 'existing-dist-dangling', 'absent-dist-dir'])(
  'wasm web build refuses foreign .previous (%s) at startup before removing it',
  mode => {
    const { dir, app, run, close } = makeFixture();
    try {
      const dist = resolve(dir, 'dist');
      const previous = `${dist}.previous`;
      if (mode.startsWith('existing-dist')) {
        write(dist, WEB_OUTPUT_MARK, '');
        write(dist, 'app.plan', 'plan');
        write(dist, '.exact-build.json', '{"exactBuild":1}');
      }
      const unrelated = resolve(dir, 'unrelated');
      const keep = write(unrelated, 'keep.txt', 'precious');
      if (mode.endsWith('-dir')) write(previous, 'keep.txt', 'precious');
      else if (mode.endsWith('-symlink')) symlinkSync(unrelated, previous, 'junction');
      else symlinkSync(resolve(dir, 'missing-target'), previous, 'junction');

      const res = run('host/web/build.mjs', [app, '--wasm'], {
        env: { EXACT_WEB_DIST: dist, CARGO_TARGET_DIR: resolve(app, 'target') },
      });
      expect(res.status).toBe(2);
      expect(res.stderr).toContain(previous);
      expect(Boolean(lstatSync(previous, { throwIfNoEntry: false }))).toBe(true);
      if (mode.endsWith('-dir')) expect(readFileSync(resolve(previous, 'keep.txt'), 'utf8')).toBe('precious');
      else expect(lstatSync(previous).isSymbolicLink()).toBe(true);
      expect(readFileSync(keep, 'utf8')).toBe('precious');
      expect(existsSync(resolve(app, 'target/.exact-app-use.lock'))).toBe(false);
    } finally { close(); }
  },
  120_000,
);

test('direct JS build copies static assets and deck through a symlinked --out parent while rejecting internal links', () => {
  const { dir, app, run, close } = makeFixture();
  try {
    write(app, 'assets/static.txt', 'static asset');
    write(app, 'deck/slide.html', '<p>slide</p>');
    mkdirSync(resolve(dir, 'real'));
    symlinkSync(resolve(dir, 'real'), resolve(dir, 'alias'), 'junction');

    for (const outRel of ['alias/site', 'alias/site', 'alias/nested/site']) {
      const res = run('host/web-js/build.mjs', [app, '--render', 'none', '--out', outRel]);
      expect(res.status, res.stdout + res.stderr).toBe(0);
    }
    expect(readFileSync(resolve(dir, 'real/site/assets/static.txt'), 'utf8')).toBe('static asset');
    expect(readFileSync(resolve(dir, 'real/site/deck/slide.html'), 'utf8')).toBe('<p>slide</p>');
    expect(readFileSync(resolve(dir, 'real/nested/site/assets/static.txt'), 'utf8')).toBe('static asset');
    expect(readFileSync(resolve(dir, 'real/nested/site/deck/slide.html'), 'utf8')).toBe('<p>slide</p>');

    // Symlinks inside assets/ or deck/ remain rejected.
    write(dir, 'outside.txt', 'secret');
    symlinkSync(resolve(dir, 'outside.txt'), resolve(app, 'assets/escape.txt'));
    const assetLink = run('host/web-js/build.mjs', [app, '--render', 'none', '--out', 'alias/site']);
    expect(assetLink.status).not.toBe(0);
    expect(assetLink.stderr).toMatch(/symlink/i);
    rmSync(resolve(app, 'assets/escape.txt'));

    symlinkSync(resolve(dir, 'outside.txt'), resolve(app, 'deck/escape.html'));
    const deckLink = run('host/web-js/build.mjs', [app, '--render', 'none', '--out', 'alias/site']);
    expect(deckLink.status).not.toBe(0);
    expect(deckLink.stderr).toMatch(/symlink/i);
  } finally { close(); }
}, 180_000);
