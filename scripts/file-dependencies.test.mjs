// A `file:` package's sources reach the next build without a `bun install` by hand (#115), in each of Bun's layouts.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, unlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileDependencies, ignoredPackageTest, installDifference, installedFileDependencies, mixedCheckoutWarnings } from './file-dependencies.mjs';
import { directoryInputSnapshot, packageTests, sameWatchedDirectory } from './cargo-dep-info.mjs';
import { notBuildInput } from './agent-launch.mjs';
import { installLock, withInstallLock } from './filesystem.mjs';

// Makes a package inside the app a copy: Bun's own choice is a clone on macOS, which keeps the source's time, and hard
// links elsewhere.
const COPY = process.platform === 'darwin' ? [] : ['--backend=copyfile'];

/** An app at `<dir>/app` with `@x/p` from `file:<spec>` (relative to the app), installed by the pinned Bun with `flags`. */
function installed(spec, flags = COPY) {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-file-dep-')));
  const app = resolve(dir, 'app'), source = resolve(app, spec);
  mkdirSync(resolve(source, 'apple'), { recursive: true });
  mkdirSync(app, { recursive: true });
  writeFileSync(resolve(source, 'package.json'), '{"name":"@x/p","version":"1.0.0"}');
  writeFileSync(resolve(source, 'apple/P.swift'), 'let a = 1\n');
  writeFileSync(resolve(source, 'README.md'), 'p\n');
  writeFileSync(resolve(app, 'package.json'), JSON.stringify({ name: 'app', private: true, dependencies: { '@x/p': `file:${spec}` } }));
  const bun = spawnSync(process.execPath, ['install', ...flags], { cwd: app, encoding: 'utf8' });
  assert.equal(bun.status, 0, bun.stderr);
  return { dir, app, source, copy: resolve(app, 'node_modules/@x/p') };
}

/** `dir` removed, and the install lock each directory in it may have left in TMPDIR (filesystem.mjs `installLock`). */
function removeFixture(dir) {
  const dirs = [dir, ...readdirSync(dir, { recursive: true, withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => resolve(e.parentPath, e.name))];
  for (const each of dirs) rmSync(installLock(each), { force: true });
  rmSync(dir, { recursive: true, force: true });
}

/** The real install, counted. */
const counted = (flags = COPY) => {
  const calls = [];
  return { calls, install: (root) => { calls.push(root); return spawnSync(process.execPath, ['install', '--frozen-lockfile', ...flags], { cwd: root, stdio: 'ignore' }).status === 0; } };
};

for (const [layout, spec] of [['a copy (inside the app)', './packages/p'], ['links (outside the app)', '../lib/p']]) {
  test(`a file: package installed as ${layout} is installed again when its source has an edit, a new file or a removed one`, () => {
    const { dir, app, source, copy } = installed(spec);
    try {
      assert.deepEqual(fileDependencies(app).map(d => [d.name, d.source, d.installed]), [['@x/p', source, copy]]);
      assert.equal(installDifference(fileDependencies(app)[0]), null);
      const run = counted();
      installedFileDependencies(app, run);
      assert.equal(run.calls.length, 0, 'an install that matches its sources is left alone');

      appendFileSync(resolve(source, 'apple/P.swift'), 'let b = 2\n');
      // A link is the source file itself; a copy is stale until installed again.
      const copied = spec.startsWith('./');
      assert.equal(installDifference(fileDependencies(app)[0]), copied ? 'apple/P.swift differs' : null);
      writeFileSync(resolve(source, 'apple/Q.swift'), 'let c = 3\n');
      assert.equal(installDifference(fileDependencies(app)[0]), copied ? 'apple/P.swift differs' : 'apple/Q.swift is not installed');
      // An edit older than a build that read the old copy: the new copy is dated now, so a build that judges by time
      // sees it; a link is the source itself, whose time is left alone.
      const old = new Date(1_700_000_000_000), started = Date.now() - 1000;
      utimesSync(resolve(source, 'apple/P.swift'), old, old);
      installedFileDependencies(app, run);
      assert.deepEqual(run.calls, [app]);
      assert.equal(readFileSync(resolve(copy, 'apple/P.swift'), 'utf8'), 'let a = 1\nlet b = 2\n');
      assert.equal(readFileSync(resolve(copy, 'apple/Q.swift'), 'utf8'), 'let c = 3\n');
      if (copied) assert.ok(statSync(resolve(copy, 'apple/P.swift')).mtimeMs >= started);
      assert.equal(statSync(resolve(source, 'apple/P.swift')).mtimeMs, old.getTime());

      rmSync(resolve(source, 'README.md'));
      assert.equal(installDifference(fileDependencies(app)[0]), 'README.md is installed but no longer in the source');
      installedFileDependencies(app, run);
      assert.equal(run.calls.length, 2);
      assert.ok(!readdirSync(copy).includes('README.md'));
      installedFileDependencies(app, run);
      assert.equal(run.calls.length, 2, 'once installed, nothing differs');
    } finally { removeFixture(dir); }
  }, 30_000);
}

// Where Bun hard-links by default.
test.skipIf(process.platform !== 'linux')('a file: package installed as hard links has an edit made in place, and is installed again when a file is replaced', () => {
  const { dir, app, source, copy } = installed('./packages/p', []);
  try {
    const from = resolve(source, 'apple/P.swift'), to = resolve(copy, 'apple/P.swift');
    assert.equal(statSync(to).ino, statSync(from).ino);
    const run = counted([]);
    appendFileSync(from, 'let b = 2\n');
    installedFileDependencies(app, run);
    assert.equal(run.calls.length, 0, 'the edit is already in the install');
    // As an editor saves: a new file, renamed over the old one.
    writeFileSync(`${from}~`, 'let z = 1\n');
    renameSync(`${from}~`, from);
    assert.equal(installDifference(fileDependencies(app)[0]), 'apple/P.swift differs');
    installedFileDependencies(app, run);
    assert.deepEqual(run.calls, [app]);
    assert.equal(readFileSync(to, 'utf8'), 'let z = 1\n');
    assert.equal(statSync(to).ino, statSync(from).ino);
  } finally { removeFixture(dir); }
}, 30_000);

test('a copy differing only in its time is the same; one of the same size and time is taken as the same', () => {
  const { dir, app, source, copy } = installed('./packages/p');
  try {
    const later = new Date(Date.now() + 60_000);
    utimesSync(resolve(source, 'apple/P.swift'), later, later);
    assert.equal(installDifference(fileDependencies(app)[0]), null, 'the bytes are compared when the times differ');
    // An edit of the same length is caught: the times differ, so the bytes are compared.
    writeFileSync(resolve(source, 'apple/P.swift'), 'let z = 1\n');
    assert.equal(installDifference(fileDependencies(app)[0]), 'apple/P.swift differs');
    // The package's own installs and repository are not its sources.
    mkdirSync(resolve(source, 'node_modules/q'), { recursive: true });
    mkdirSync(resolve(source, '.git'));
    writeFileSync(resolve(source, '.git/HEAD'), 'ref\n');
    writeFileSync(resolve(copy, 'apple/P.swift'), 'let z = 1\n');
    const t = new Date(1_700_000_000_000);
    utimesSync(resolve(source, 'apple/P.swift'), t, t); utimesSync(resolve(copy, 'apple/P.swift'), t, t);
    assert.equal(installDifference(fileDependencies(app)[0]), null);
  } finally { removeFixture(dir); }
}, 30_000);

test('an install that leaves a package differing is said; one that fails refuses the build with the remedy', () => {
  const { dir, app, source, copy } = installed('./packages/p');
  try {
    appendFileSync(resolve(source, 'apple/P.swift'), 'let b = 2\n');
    // An install whose result still differs (here, one that adds a file the source lacks): the build reads it, said.
    const odd = (root) => { const ok = counted().install(root); writeFileSync(resolve(copy, 'extra.txt'), 'x'); return ok; };
    const said = [], error = console.error;
    console.error = (line) => said.push(line);
    try { installedFileDependencies(app, { install: odd }); } finally { console.error = error; }
    assert.match(said.at(-1), /still differs .*the build reads what is installed \(@x\/p \(file:\.\/packages\/p\): extra\.txt is installed but no longer in the source\)/);
    appendFileSync(resolve(source, 'apple/P.swift'), 'let c = 3\n');
    assert.throws(() => installedFileDependencies(app, { install: () => false }), /bun install --frozen-lockfile failed .*run bun install there/);
    // The stale install was set aside for Bun to make again, so what is left is no package: the resolver's to report.
    assert.deepEqual(fileDependencies(app), []);
  } finally { removeFixture(dir); }
}, 30_000);

test('a declared directory that is gone refuses the build, though its last install is still in node_modules', () => {
  const { dir, app, source, copy } = installed('./packages/p');
  try {
    rmSync(source, { recursive: true });
    const run = counted();
    assert.throws(() => installedFileDependencies(app, run), /@x\/p is file:\.\/packages\/p in .*package\.json, and .*packages\/p is not a directory, so the build would read the copy .* restore the directory/);
    assert.equal(run.calls.length, 0);
    assert.equal(readFileSync(resolve(copy, 'apple/P.swift'), 'utf8'), 'let a = 1\n', 'nothing was removed');
  } finally { removeFixture(dir); }
}, 30_000);

test('an install lock is waited for while its holder lives, however long it holds it, and is free once the holder is killed', async () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-install-lock-')));
  const lock = resolve(dir, 'install.lock'), done = resolve(dir, 'done');
  const holder = (ms) => {
    const code = `const { withInstallLock } = await import(${JSON.stringify(resolve(import.meta.dir, 'filesystem.mjs'))});
      withInstallLock(${JSON.stringify(lock)}, () => { console.log('held'); Bun.sleepSync(${ms}); require('node:fs').writeFileSync(${JSON.stringify(done)}, ''); });`;
    const child = spawn(process.execPath, ['-e', code], { stdio: ['ignore', 'pipe', 'inherit'] });
    return new Promise((held) => child.stdout.once('data', () => held(child)));
  };
  try {
    await holder(1500);
    // Older than any install: an age is no reason to take a live holder's lock.
    const old = new Date(Date.now() - 3_600_000);
    utimesSync(lock, old, old);
    withInstallLock(lock, () => assert.ok(existsSync(done), 'the holder finished before this ran'));
    rmSync(done);
    const killed = await holder(60_000);
    killed.kill('SIGKILL');
    const started = Date.now();
    withInstallLock(lock, () => assert.ok(!existsSync(done)));
    assert.ok(Date.now() - started < 10_000);
  } finally { removeFixture(dir); }
}, 30_000);

// The package suites' fixtures install packages packed as a registry carries them; every build of one was refused.
test('a file: tarball is no directory to keep installed: the build goes on, before and after the tarball is removed', () => {
  const { dir, app, source } = installed('../lib/p');
  try {
    const packed = resolve(dir, 'packed');
    mkdirSync(packed);
    const pack = spawnSync(process.execPath, ['pm', 'pack', '--destination', packed, '--quiet'], { cwd: source, encoding: 'utf8' });
    assert.equal(pack.status, 0, pack.stderr);
    const tarball = resolve(packed, readdirSync(packed).find(f => f.endsWith('.tgz')));
    writeFileSync(resolve(app, 'package.json'), JSON.stringify({ name: 'app', private: true, dependencies: { '@x/p': `file:${tarball}` } }));
    const bun = spawnSync(process.execPath, ['install'], { cwd: app, encoding: 'utf8' });
    assert.equal(bun.status, 0, bun.stderr);
    assert.deepEqual(fileDependencies(app), []);
    const run = counted();
    installedFileDependencies(app, run);
    rmSync(packed, { recursive: true });
    installedFileDependencies(app, run);
    assert.equal(run.calls.length, 0);
  } finally { removeFixture(dir); }
}, 30_000);

// Two installs outside the app's own node_modules directory: a Bun workspace member's package, which Bun 1.4.2 links
// from the member's node_modules into the workspace's store (`node_modules/.bun`, its default isolated linker), and
// a package installed only in an ancestor's node_modules, which the resolver finds walking up as Node does.
test('a file: package installed in a workspace store or an ancestor node_modules is found as the resolver finds it, and installed again there', () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-file-dep-ancestor-')));
  try {
    for (const layout of ['workspace', 'ancestor']) {
      const top = resolve(dir, layout), app = resolve(top, 'app'), source = resolve(app, 'packages/p');
      mkdirSync(resolve(source, 'apple'), { recursive: true });
      writeFileSync(resolve(source, 'package.json'), '{"name":"@x/p","version":"1.0.0"}');
      writeFileSync(resolve(source, 'apple/P.swift'), 'let a = 1\n');
      writeFileSync(resolve(app, 'package.json'), JSON.stringify({ name: 'app', private: true, dependencies: { '@x/p': 'file:./packages/p' } }));
      writeFileSync(resolve(top, 'package.json'), JSON.stringify(layout === 'workspace'
        ? { name: 'top', private: true, workspaces: ['app'] }
        : { name: 'top', private: true, dependencies: { '@x/p': 'file:./app/packages/p' } }));
      const bun = spawnSync(process.execPath, ['install'], { cwd: top, encoding: 'utf8' });
      assert.equal(bun.status, 0, bun.stderr);
      const [dependency] = fileDependencies(app);
      const installedAt = layout === 'workspace' ? resolve(app, 'node_modules/@x/p') : resolve(top, 'node_modules/@x/p');
      assert.equal(dependency.installed, installedAt, layout);
      if (layout === 'workspace') assert.ok(realpathSync(installedAt).includes('/node_modules/.bun/'), 'the member links into the store');
      writeFileSync(resolve(source, 'apple/Q.swift'), 'let c = 3\n');
      rmSync(resolve(source, 'apple/P.swift'));
      assert.equal(installDifference(fileDependencies(app)[0]), 'apple/Q.swift is not installed', layout);
      const run = counted();
      installedFileDependencies(app, run);
      // The workspace member's install from the member, Bun finding its workspace; the ancestor's where it is.
      assert.deepEqual(run.calls, [layout === 'workspace' ? app : top], layout);
      assert.deepEqual(readdirSync(resolve(installedAt, 'apple')), ['Q.swift'], layout);
      assert.equal(installDifference(fileDependencies(app)[0]), null, layout);
    }
  } finally { removeFixture(dir); }
}, 60_000);

test('mixedCheckoutWarnings warns only when an @exact/* file: package belongs to another Exact checkout (LLP 1156.008.000 D10.10)', () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-mixed-checkout-')));
  try {
    const active = resolve(dir, 'checkout-a'), other = resolve(dir, 'checkout-b');
    for (const root of [active, other]) {
      mkdirSync(resolve(root, 'scripts'), { recursive: true });
      writeFileSync(resolve(root, 'scripts/exact.mjs'), '');
      mkdirSync(resolve(root, 'packages/passkeys'), { recursive: true });
    }
    const own = [{ name: '@exact/passkeys', source: resolve(active, 'packages/passkeys') }];
    const stale = [{ name: '@exact/passkeys', source: resolve(other, 'packages/passkeys') }];
    const thirdParty = [{ name: '@acme/pkg', source: resolve(other, 'packages/passkeys') }];
    assert.deepEqual(mixedCheckoutWarnings(own, active), []);
    assert.deepEqual(mixedCheckoutWarnings(thirdParty, active), []);
    const warnings = mixedCheckoutWarnings(stale, active);
    assert.equal(warnings.length, 1);
    assert.ok(warnings[0].includes(other) && warnings[0].includes(active) && warnings[0].includes('bun exact.mjs update'), warnings[0]);
  } finally { removeFixture(dir); }
});

for (const [layout, spec] of [['a copy (inside the app)', './packages/p'], ['links (outside the app)', '../lib/p']]) {
  test(`package test/ edits stay out of build inputs for ${layout} while keeping symlink, nested package.json and missing declaration cases`, () => {
    const { dir, app, source, copy } = installed(spec);
    try {
      mkdirSync(resolve(source, 'test/sub'), { recursive: true });
      writeFileSync(resolve(source, 'test/suite.mjs'), 'export const a = 1;\n');
      writeFileSync(resolve(app, 'app.json'), JSON.stringify({ app: { id: 'com.exact.test-pkg', name: 'Test Pkg' } }));
      // Unreferenced test/ edits must neither trigger bun install nor count as local build inputs.
      const run = counted();
      assert.equal(installDifference(fileDependencies(app)[0]), null);
      installedFileDependencies(app, run);
      assert.equal(run.calls.length, 0);
      writeFileSync(resolve(source, 'test/suite.mjs'), 'export const a = 2;\n');
      writeFileSync(resolve(source, 'test/extra.swift'), 'let x = 1\n');
      assert.equal(installDifference(fileDependencies(app)[0]), null);
      if (spec.startsWith('./')) {
        assert.equal(ignoredPackageTest(app)(resolve(source, 'test/suite.mjs')), true);
        assert.equal(notBuildInput(app)(resolve(source, 'test/extra.swift')), true);
      }

      // Case 1: a file under test/ reached via a symlink from outside test/ still counts, even when retargeted at equal size and mtime.
      const sameTime = new Date(1_700_000_000_000);
      writeFileSync(resolve(source, 'test/impl-a.js'), 'export const v = 1;\n');
      writeFileSync(resolve(source, 'test/impl-b.js'), 'export const v = 2;\n');
      utimesSync(resolve(source, 'test/impl-a.js'), sameTime, sameTime);
      utimesSync(resolve(source, 'test/impl-b.js'), sameTime, sameTime);
      mkdirSync(resolve(source, 'src'), { recursive: true });
      symlinkSync('../test/impl-a.js', resolve(source, 'src/index.js'));
      writeFileSync(resolve(source, 'package.json'), JSON.stringify({ name: '@x/p', version: '1.0.0', exports: { '.': './src/index.js' } }));
      const beforeSrcSnap = directoryInputSnapshot(resolve(source, 'src'));
      if (spec.startsWith('./')) {
        installedFileDependencies(app, run);
        assert.equal(installDifference(fileDependencies(app)[0]), null);
        assert.equal(ignoredPackageTest(app)(resolve(source, 'test/impl-a.js')), false);
      }
      // Retarget the symlink to impl-b.js (same size & mtime, different bytes).
      unlinkSync(resolve(source, 'src/index.js'));
      symlinkSync('../test/impl-b.js', resolve(source, 'src/index.js'));
      assert.equal(sameWatchedDirectory(beforeSrcSnap, directoryInputSnapshot(resolve(source, 'src')), () => false), false);
      if (spec.startsWith('./')) {
        assert.ok(installDifference(fileDependencies(app)[0]) !== null, 'retargeted symlink must be detected');
        installedFileDependencies(app, run);
        assert.equal(readFileSync(resolve(copy, 'src/index.js'), 'utf8'), 'export const v = 2;\n');
      } else {
        // Bun skips symlinks when linking outside-app file: packages; remove the symlink before testing cases 2 & 3 on that layout.
        unlinkSync(resolve(source, 'src/index.js'));
      }

      // Case 2: a nested package.json without "name" between an imported test/ file and package root still counts (sideEffects).
      writeFileSync(resolve(source, 'test/package.json'), JSON.stringify({ sideEffects: false }));
      writeFileSync(resolve(source, 'test/sub/helper.js'), 'export const h = 1;\n');
      assert.equal(packageTests(resolve(source, 'test')), resolve(source, 'test'), 'nameless test/package.json must not shadow package root');
      assert.equal(packageTests(resolve(source, 'test/sub')), resolve(source, 'test'));
      mkdirSync(resolve(app, '.exact'), { recursive: true });
      writeFileSync(resolve(app, '.exact/typescript-inputs.json'), JSON.stringify({
        modules: [['node_modules/@x/p/test/sub/helper.js', resolve(copy, 'test/sub/helper.js')]],
        types: [],
        resolution: [],
        // Case 3: an absent declaration probed for an import stays a watch input.
        reads: [
          { kind: 'file', path: resolve(copy, 'test/sub/helper.js') },
          { kind: 'absent', path: resolve(copy, 'test/sub/helper.d.ts') },
        ],
      }));
      installedFileDependencies(app, run);
      assert.equal(installDifference(fileDependencies(app)[0]), null);
      if (spec.startsWith('./')) {
        assert.equal(ignoredPackageTest(app)(resolve(source, 'test/package.json')), false);
        assert.equal(ignoredPackageTest(app)(resolve(source, 'test/sub/helper.js')), false);
        assert.equal(ignoredPackageTest(app)(resolve(source, 'test/sub/helper.d.ts')), false);
      }
      writeFileSync(resolve(source, 'test/package.json'), JSON.stringify({ sideEffects: true }));
      if (spec.startsWith('./')) {
        assert.equal(installDifference(fileDependencies(app)[0]), 'test/package.json differs');
        installedFileDependencies(app, run);
        assert.equal(JSON.parse(readFileSync(resolve(copy, 'test/package.json'), 'utf8')).sideEffects, true);
      }
      // Case 3: creating the previously absent declaration triggers reinstall and is not ignored.
      writeFileSync(resolve(source, 'test/sub/helper.d.ts'), 'export declare const h: number;\n');
      assert.equal(installDifference(fileDependencies(app)[0]), 'test/sub/helper.d.ts is not installed');
      installedFileDependencies(app, run);
      assert.equal(readFileSync(resolve(copy, 'test/sub/helper.d.ts'), 'utf8'), 'export declare const h: number;\n');
    } finally { removeFixture(dir); }
  }, 30_000);
}
