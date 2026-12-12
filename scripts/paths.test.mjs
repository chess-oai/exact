import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { posix, win32 } from 'node:path';
import { mkdirSync, mkdtempSync, readlinkSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, parse, relative, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { pathFrom, pathWithin, slashRelative, systemChrome, within } from './paths.mjs';
import { chromium } from './agent-launch.mjs';
import * as paths from './paths.mjs';

test('a path is within a directory by its own platform separator', () => {
  assert.ok(within('/w/app', '/w/app', posix));
  assert.ok(within('/w/app', '/w/app/src/lib.rs', posix));
  assert.ok(within('/', '/w', posix));
  assert.ok(!within('/w/app', '/w/apps/x', posix));
  assert.ok(!within('/w/app', '/w', posix));
  assert.ok(within('C:\\w\\app', 'C:\\w\\app\\src\\lib.rs', win32));
  assert.ok(within('C:\\w\\app', 'C:/w/app/src/lib.rs', win32));
  assert.ok(within('C:\\w\\app', 'c:\\W\\App\\src', win32));
  assert.ok(within('C:\\', 'C:\\w', win32));
  assert.ok(!within('C:\\w\\app', 'C:\\w\\apps\\x', win32));
  assert.ok(!within('C:\\w\\app', 'C:\\w', win32));
  assert.ok(!within('C:\\w\\app', 'D:\\w\\app\\x', win32));
});

test('a relative path is written with slashes on either platform', () => {
  assert.equal(slashRelative('/w/app', '/w/app/assets/a.png', posix), 'assets/a.png');
  assert.equal(slashRelative('C:\\w\\app', 'C:\\w\\app\\assets\\a.png', win32), 'assets/a.png');
  assert.equal(slashRelative('C:\\w\\app', 'C:\\w\\other', win32), '../other');
});

test('a written path from the filesystem root has one leading separator', () => {
  const cwd = parse(process.cwd()).root;
  const script = `import { writtenPath } from ${JSON.stringify(import.meta.resolve('./paths.mjs'))}; console.log(writtenPath('tools'));`;
  const result = spawnSync(process.execPath, ['-e', script], { cwd, encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), resolve(cwd, 'tools'));
});

test('a direct build selects the checkout before sharing a fresh workspace (#3684)', () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-first-lease-')));
  const app = resolve(dir, 'app'), first = resolve(dir, 'first'), second = resolve(dir, 'second');
  try {
    for (const path of [app, first, second]) mkdirSync(path);
    const release = paths.useShellCheckout(app, first);
    try {
      assert.throws(() => paths.useShellCheckout(app, second)(), /From the app, run `EXACT=/);
      assert.equal(realpathSync(resolve(app, '.exact/checkout')), first);
      const another = paths.useShellCheckout(app, first);
      another();
    } finally { release(); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('bootstrap replaces an indirect checkout link with the physical path (#3684)', () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-indirect-checkout-')));
  const app = resolve(dir, 'app'), first = resolve(dir, 'first'), second = resolve(dir, 'second');
  const alias = resolve(dir, 'current'), link = resolve(app, '.exact/checkout');
  const type = process.platform === 'win32' ? 'junction' : 'dir';
  try {
    for (const path of [dirname(link), first, second]) mkdirSync(path, { recursive: true });
    symlinkSync(first, alias, type);
    symlinkSync(alias, link, type);
    assert.throws(() => paths.useShellCheckout(app, first)(), /must point directly/);
    paths.selectCheckout(app, alias);
    const release = paths.useShellCheckout(app, first);
    try {
      rmSync(alias);
      symlinkSync(second, alias, type);
      assert.equal(realpathSync(link), first);
      assert.equal(readlinkSync(link), first);
    } finally { release(); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('the process command recovers the invoked checkout entry on each platform', () => {
  const root = resolve(import.meta.dir, '..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const parent = realpathSync(mkdtempSync(resolve(root, "target/path reference's-")));
  try {
    const app = resolve(parent, 'repo/mobile'), sdk = resolve(parent, 'sdk');
    mkdirSync(app, { recursive: true }); mkdirSync(sdk);
    symlinkSync(sdk, resolve(parent, 'repo/checkout'), 'dir');
    const file = resolve(sdk, 'entry.mjs'), entry = resolve(parent, 'repo/checkout/entry.mjs');
    writeFileSync(file, '');
    const argv = ['bun', file, 'new', 'an app'];
    for (const [platform, command] of [
      ['darwin', `bun ${entry} new an app\n`],
      ['linux', ['bun', entry, 'new', 'an app', ''].join('\0')],
      ['win32', `"bun" "${entry}" new "an app"\r\n`],
    ]) assert.equal(paths.commandPath(file, command, argv, platform), entry);
    assert.equal(paths.commandPath(file, 'bun /missing/entry.mjs new an app\n', argv, 'darwin'), file);
  } finally { rmSync(parent, { recursive: true, force: true }); }
});

test.each([false, true])('committed references use the local link while build paths are physical (linked: %s)', linkedTree => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-worktree-reference-')));
  const main = resolve(parent, 'repo'), linked = linkedTree ? resolve(parent, 'nested/trees/topic') : main;
  const git = (cwd, ...args) => {
    const result = spawnSync('git', ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
  };
  try {
    mkdirSync(main); git(main, 'init', '-q'); git(main, 'commit', '--allow-empty', '-qm', 'Create the fixture');
    if (linkedTree) git(main, 'worktree', 'add', '-q', '--detach', linked);
    const app = resolve(linked, 'mobile');
    mkdirSync(resolve(app, '.exact'), { recursive: true });
    writeFileSync(resolve(app, 'app.json'), '{}');
    // Both Astra's sibling checkout and an external checkout have the same committed reference.
    for (const sdk of [resolve(linked, 'sdk'), resolve(parent, 'external')]) {
      mkdirSync(resolve(sdk, 'packages/probe'), { recursive: true });
      symlinkSync(sdk, resolve(app, '.exact/checkout'), process.platform === 'win32' ? 'junction' : 'dir');
      for (const [from, expected] of [[app, '.exact/checkout'], [resolve(app, 'data'), '../.exact/checkout']]) {
        const value = pathFrom(from, resolve(sdk, 'packages/probe'));
        assert.equal(value, expected + '/packages/probe');
        assert.equal(realpathSync(resolve(from, value)), resolve(sdk, 'packages/probe'));
      }
      const shell = resolve(app, '.exact/shells');
      assert.equal(pathWithin(shell, resolve(app, '.exact/checkout/packages/probe')), slashRelative(shell, resolve(sdk, 'packages/probe')));
      rmSync(resolve(app, '.exact/checkout'));
    }
    const local = resolve(linked, 'packages/local');
    mkdirSync(local, { recursive: true });
    assert.equal(pathFrom(app, local), '../packages/local');
  } finally { rmSync(parent, { recursive: true, force: true }); }
});

// LLP 1156.006.000 D9: a Chrome installed here is named as the CHROME to set beside a missing pinned browser, and
// never launched unasked.
test('a missing pinned browser names the Chrome installed here', () => {
  const full = '/absent/ms-playwright/chromium-1248/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing';
  const at = (system) => chromium({ environment: {}, platform: 'darwin', arch: 'arm64', full, system });
  assert.match(at(() => undefined).unavailable, /headless shell is missing .*install chromium-headless-shell, or set CHROME to a browser$/);
  const here = at(() => '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome');
  assert.ok(here.unavailable.endsWith("install chromium-headless-shell, or set CHROME='/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' to use the Chrome installed here (not the pinned revision)"), here.unavailable);
  assert.match(here.executable, /chrome-headless-shell$/);
  const onPath = '/opt/tools/bin/chromium';
  assert.equal(systemChrome({ environment: { PATH: dirname(onPath) }, platform: 'linux', executable: (path) => path === onPath }), onPath);
  assert.equal(systemChrome({ environment: { PATH: dirname(onPath) }, platform: 'linux', executable: () => false }), undefined);
  assert.equal(systemChrome({ environment: {}, platform: 'darwin', executable: (path) => path.endsWith('/Chromium') }), '/Applications/Chromium.app/Contents/MacOS/Chromium');
  assert.equal(systemChrome({ environment: { PATH: resolve('/x') }, platform: 'win32', executable: () => true }), undefined);
});

test.skipIf(process.platform === 'win32')('physicalPath resolves POSIX paths with literal backslashes and returns null on loops or non-directories', () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-phys-')));
  try {
    mkdirSync(resolve(dir, 'real/nested'), { recursive: true });
    mkdirSync(resolve(dir, 'dir\\literal'), { recursive: true });
    writeFileSync(resolve(dir, 'real/notes.contract'), '');
    writeFileSync(resolve(dir, 'dir\\literal/file.txt'), '');
    symlinkSync(resolve(dir, 'real/nested'), resolve(dir, 'link\\dir'));
    symlinkSync(resolve(dir, 'loop-b'), resolve(dir, 'loop-a'));
    symlinkSync(resolve(dir, 'loop-a'), resolve(dir, 'loop-b'));
    symlinkSync('real/notes.contract/', resolve(dir, 'file-dir-link'));
    assert.equal(paths.physicalPath(`${dir}/link\\dir/../notes.contract`), resolve(dir, 'real/notes.contract'));
    assert.equal(paths.physicalPath(`${dir}/dir\\literal/file.txt`), resolve(dir, 'dir\\literal/file.txt'));
    assert.equal(paths.physicalPath(`${dir}/loop-a`), null);
    assert.equal(paths.physicalPath(`${dir}/file-dir-link`), null);
    assert.equal(paths.physicalPath(`${dir}/real/notes.contract/..`), null);
    assert.equal(paths.physicalPath(''), null);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('checkout Git lookups ignore ambient repository-selection env while keeping Git config controls (#3152)', async () => {
  const { checkoutLine, commitMismatchWarning } = await import('./app-cli.mjs');
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-git-iso-')));
  const checkoutRepo = resolve(parent, 'checkout'), appRepo = resolve(parent, 'app');
  const initRepo = (dir, msg) => {
    mkdirSync(dir, { recursive: true });
    const run = (...args) => {
      const r = spawnSync('git', ['-C', dir, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgsign=false', ...args], { encoding: 'utf8' });
      assert.equal(r.status, 0, r.stderr);
      return r.stdout.trim();
    };
    run('init', '-q');
    run('commit', '--allow-empty', '-qm', msg);
    return run('rev-parse', 'HEAD');
  };
  const saved = Object.fromEntries(
    ['GIT_DIR', 'GIT_WORK_TREE', 'GIT_COMMON_DIR', 'GIT_OBJECT_DIRECTORY', 'GIT_CONFIG_PARAMETERS'].map(k => [k, process.env[k]]),
  );
  try {
    const checkoutSha = initRepo(checkoutRepo, 'checkout');
    const appSha = initRepo(appRepo, 'app');
    assert.notEqual(checkoutSha, appSha);
    process.env.GIT_DIR = resolve(appRepo, '.git');
    process.env.GIT_WORK_TREE = appRepo;
    process.env.GIT_COMMON_DIR = resolve(appRepo, '.git');
    process.env.GIT_OBJECT_DIRECTORY = resolve(appRepo, '.git/objects');
    process.env.GIT_CONFIG_PARAMETERS = "'core.abbrev=9'";

    const cleaned = paths.checkoutGitEnv(process.env);
    assert.equal(cleaned.GIT_DIR, undefined);
    assert.equal(cleaned.GIT_WORK_TREE, undefined);
    assert.equal(cleaned.GIT_COMMON_DIR, undefined);
    assert.equal(cleaned.GIT_OBJECT_DIRECTORY, undefined);
    assert.equal(cleaned.GIT_CONFIG_PARAMETERS, "'core.abbrev=9'");

    assert.equal(paths.checkoutHead(checkoutRepo), checkoutSha);
    assert.equal(checkoutLine(checkoutRepo), `Exact checkout: ${checkoutRepo} at ${checkoutSha.slice(0, 9)}`);
    assert.equal(commitMismatchWarning(checkoutSha, checkoutRepo), null);
    assert.match(commitMismatchWarning(appSha, checkoutRepo) ?? '', new RegExp(`at ${checkoutSha.slice(0, 9)}`));
  } finally {
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    rmSync(parent, { recursive: true, force: true });
  }
});
