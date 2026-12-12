// The JS dev loop watches Cargo path dependencies outside the app even when the
// first build fails, without resetting prior watch inputs on failure.
import { afterEach, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolveApp } from '../../scripts/app.mjs';
import { spawnOwned, stopAll } from '../../scripts/test-children.mjs';
import { build } from './dev.mjs';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

afterEach(() => stopAll());

function makeAppWithSiblingCrate(parent, { brokenContract = true } = {}) {
  const siblingDir = join(parent, 'sibling-dep');
  const appDir = join(parent, 'app');
  mkdirSync(join(siblingDir, 'src'), { recursive: true });
  mkdirSync(join(appDir, 'mod/src'), { recursive: true });
  writeFileSync(join(siblingDir, 'Cargo.toml'),
    '[package]\nname = "sibling-dep"\nversion = "0.1.0"\nedition = "2021"\n');
  writeFileSync(join(siblingDir, 'src/lib.rs'), 'pub fn answer() -> u32 { 1 }\n');
  const vendor = name => JSON.stringify(resolve(ROOT, 'vendor', name));
  writeFileSync(join(appDir, 'Cargo.toml'), [
    '[workspace]',
    'members = ["mod"]',
    'resolver = "2"',
    '',
    '[patch.crates-io]',
    `accesskit_windows = { path = ${vendor('accesskit-windows')} }`,
    `taffy = { path = ${vendor('taffy')} }`,
    `parley = { path = ${vendor('parley')} }`,
    `fontique = { path = ${vendor('fontique')} }`,
    `wgpu-hal = { path = ${vendor('wgpu-hal')} }`,
    '',
  ].join('\n'));
  copyFileSync(resolve(ROOT, 'rust-toolchain.toml'), join(appDir, 'rust-toolchain.toml'));
  writeFileSync(join(appDir, 'mod/Cargo.toml'),
    '[package]\nname = "app-mod"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nsibling-dep = { path = "../../sibling-dep" }\n');
  writeFileSync(join(appDir, 'mod/src/lib.rs'), 'pub fn check() -> u32 { sibling_dep::answer() }\n');
  const lock = spawnSync('cargo', ['generate-lockfile', '--offline'], { cwd: appDir, encoding: 'utf8' });
  if (lock.status !== 0) throw new Error(`cargo generate-lockfile failed: ${lock.stderr}`);
  writeFileSync(join(appDir, 'app.json'), JSON.stringify({
    name: 'DevSibling',
    app: { id: 'test.dev-sibling', name: 'DevSibling' },
    rust: { module: { package: 'app-mod' } },
  }));
  writeFileSync(join(appDir, 'app.contract'), brokenContract
    ? 'component App\n  view\n    unknown_broken_tag\n'
    : 'component App\n  view\n    text "ok"\n');
  return { appDir, siblingDir };
}

test('a failed JS build still reports Cargo path dependency roots outside the app as incomplete', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-dev-failed-roots-'));
  const dist = join(dir, 'dist');
  try {
    const { appDir, siblingDir } = makeAppWithSiblingCrate(dir, { brokenContract: true });
    const app = resolveApp(appDir);
    const result = await build(app, dist);
    expect(result.error).toBeTruthy();
    expect(result.packages.complete).toBe(false);
    const roots = (result.packages.roots ?? []).map(r => (typeof r === 'string' && existsSync(r) ? realpathSync(r) : r));
    expect(roots).toContain(realpathSync(siblingDir));
    const manifest = realpathSync(join(appDir, 'Cargo.toml'));
    expect(result.packages.sources.filter(existsSync).map(s => realpathSync(s))).toContain(manifest);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);

test('the JS dev loop triggers a rebuild when an outside path dependency is edited after a failed initial build', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-dev-failed-watch-')));
  const distParent = realpathSync(mkdtempSync(join(tmpdir(), 'exact-dev-failed-dist-')));
  const dist = join(distParent, 'dist');
  let dev;
  try {
    const { appDir, siblingDir } = makeAppWithSiblingCrate(dir, { brokenContract: true });
    const listener = createServer();
    await new Promise(ok => listener.listen(0, '127.0.0.1', ok));
    const port = listener.address().port;
    await new Promise(ok => listener.close(ok));

    dev = spawnOwned(process.execPath, [resolve(ROOT, 'host/web/dev.mjs'), '--app', appDir, '--port', String(port)], {
      cwd: ROOT,
      env: { ...process.env, EXACT_WEB_DIST: dist },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let out = '', err = '';
    const waiters = new Set();
    const wake = () => { for (const check of [...waiters]) check(); };
    dev.stdout.on('data', d => { out += d; wake(); });
    dev.stderr.on('data', d => { err = (err + d).slice(-4000); });
    const waitFor = (needle, timeoutMs = 60_000) => new Promise((ok, fail) => {
      const check = () => {
        if (!out.includes(needle)) return;
        clearTimeout(timer);
        waiters.delete(check);
        dev.off('exit', onExit);
        ok();
      };
      const onExit = code => {
        clearTimeout(timer);
        waiters.delete(check);
        fail(new Error(`dev exited ${code}\nstdout:\n${out}\nstderr:\n${err}`));
      };
      const timer = setTimeout(() => {
        waiters.delete(check);
        dev.off('exit', onExit);
        fail(new Error(`timed out waiting for ${JSON.stringify(needle)}\nstdout:\n${out}\nstderr:\n${err}`));
      }, timeoutMs);
      waiters.add(check);
      dev.once('exit', onExit);
      check();
    });

    await waitFor('plan ready');
    expect(out).toContain('does not build');

    // Editing only the sibling crate outside appDir must wake the watcher and trigger a rebuild.
    // On macOS, a recursive FSEvents stream on a fresh temp directory can take a moment to arm,
    // so nudge the outside file again if the first write landed before registration finished.
    let rev = 2;
    const nudge = setInterval(() => {
      if (out.includes('edit → building')) { clearInterval(nudge); return; }
      writeFileSync(join(siblingDir, 'src/lib.rs'), `pub fn answer() -> u32 { ${rev++} }\n`);
    }, 500);
    try {
      await new Promise(ok => setTimeout(ok, 250));
      writeFileSync(join(siblingDir, 'src/lib.rs'), `pub fn answer() -> u32 { ${rev++} }\n`);
      await waitFor('edit → building', 15_000);
    } finally {
      clearInterval(nudge);
    }
    await waitFor('build failed in', 30_000);
  } finally {
    await dev?.stop(15_000);
    rmSync(dir, { recursive: true, force: true });
    rmSync(dirname(dist), { recursive: true, force: true });
  }
}, 90_000);
