// Deploy worktree exclusions and bridging symlinks (LLP 1030.000 D3, LLP 1091 D10).
import { afterAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve, sep } from 'node:path';
import { assertCapturedPackageDependencies, contractCompiler, defaultDeployCache, disposeSnapshot, materializeSnapshot, snapshotOf, sourcePaths } from './deploy.mjs';
import { pinned } from './test-workspace.mjs';

const parent = realpathSync.native(tmpdir());
const fixture = mkdtempSync(join(parent, 'exact-deploy-worktrees-'));
afterAll(() => {
  if (dirname(resolve(fixture)) !== parent) throw new Error('Refusing fixture cleanup outside its owned parent');
  rmSync(fixture, { recursive: true, force: true });
});

let cachedStubCompiler = null;
function stubCompiler() {
  if (cachedStubCompiler) return cachedStubCompiler;
  const root = mkdtempSync(join(fixture, 'compiler-'));
  mkdirSync(join(root, 'src'));
  writeFileSync(join(root, 'Cargo.toml'), '[package]\nname="contract"\nversion="0.1.0"\nedition="2021"\n');
  writeFileSync(join(root, 'src/main.rs'), 'fn main() { print!(r#"{{"packages":[],"sources":[],"consulted":[],"errors":[]}}"#); }\n');
  pinned(root);
  const lock = spawnSync('cargo', ['generate-lockfile', '--offline'], { cwd: root, encoding: 'utf8' });
  expect(lock.status).toBe(0);
  cachedStubCompiler = contractCompiler(root);
  return cachedStubCompiler;
}

function bridgingHarness(prefix) {
  const root = mkdtempSync(join(fixture, prefix));
  const linkKind = process.platform === 'win32' ? 'junction' : 'dir';
  const compiler = stubCompiler();
  const run = (cwd, command, ...args) => {
    const result = spawnSync(command, args, { cwd, encoding: 'utf8' });
    expect(result.status, result.stderr).toBe(0);
  };
  const git = (repo, ...args) => run(repo, 'git', '-c', 'init.defaultBranch=main', '-c', 'user.name=Exact Test', '-c', 'user.email=exact@example.invalid', ...args);
  const write = (path, text) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, text); };
  const commit = (repo, msg = 'fixture') => { git(repo, 'add', '-A'); git(repo, 'commit', '-qm', msg); };
  return { root, linkKind, compiler, run, git, write, commit };
}

test('a deploy leaves out live worktrees and stages bridging links for an app worktree', () => {
  const { root, linkKind, compiler, run, git, write, commit } = bridgingHarness('worktrees-');
  const pin = join(root, 'exact-pins', 'abc1234'), uncaptured = join(root, 'exact-pins', 'other999');
  const main = join(root, 'app'), phone = join(main, '.claude/worktrees/phone'), customWt = join(main, '.worktrees/extra');
  write(join(pin, 'apps/test/app.contract'), 'app Test\n');
  write(join(pin, 'packages/oauth/package.json'), '{"name":"oauth","version":"1.0.0"}\n');
  write(join(pin, 'snapback4/ts/driver.ts'), 'export const driver = "pin";\n');
  for (const name of ['pin-dep', 'helper-dep', 'patched-dep']) {
    write(join(pin, `crates/${name}/Cargo.toml`), `[package]\nname="${name}"\nversion="0.1.0"\nedition="2021"\n`);
    write(join(pin, `crates/${name}/src/lib.rs`), `pub const VALUE: &str = "${name}";\n`);
  }
  git(pin, 'init', '-q'); commit(pin, 'pin');
  write(join(uncaptured, 'packages/secret/package.json'), '{"name":"secret","version":"1.0.0"}\n');
  write(join(main, 'app.contract'), 'app External\n');
  write(join(main, '.gitignore'), '/.claude/worktrees\n/.worktrees\n/node_modules\n/target\n');
  for (const name of ['ts-pins', 'cargo-pins', 'helper-pins', 'patch-pins']) {
    symlinkSync(join(root, 'exact-pins'), join(root, name), linkKind);
  }
  write(join(main, 'app.json'), JSON.stringify({ name: 'Test', app: { id: 'com.exact.test', name: 'Test' }, typescript: { sources: { snapback4: '../ts-pins/abc1234/snapback4/ts' } } }));
  write(join(main, 'package.json'), '{"name":"app","dependencies":{"oauth":"file:../exact-pins/abc1234/packages/oauth"}}\n');
  write(join(main, 'Cargo.toml'), '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n[dependencies]\npin-dep={path="../cargo-pins/abc1234/crates/pin-dep"}\nhelper={path="crates/helper"}\npatched-dep="0.1.0"\n[patch.crates-io]\npatched-dep={path="../patch-pins/abc1234/crates/patched-dep"}\n');
  write(join(main, 'src/lib.rs'), 'pub fn value() -> &\'static str { pin_dep::VALUE }\n');
  write(join(main, 'crates/helper/Cargo.toml'), '[package]\nname="helper"\nversion="0.1.0"\nedition="2021"\n[dependencies]\nhelper-dep={path="../../../helper-pins/abc1234/crates/helper-dep"}\n');
  write(join(main, 'crates/helper/src/lib.rs'), 'pub fn value() -> &\'static str { helper_dep::VALUE }\n');
  pinned(main);
  run(main, process.execPath, 'install');
  run(main, 'cargo', 'generate-lockfile', '--offline');
  git(main, 'init', '-q'); commit(main, 'app');
  // Live agent worktree beside separate bridging links for package.json, app.json, direct Cargo, non-member helper, and [patch],
  // plus a linked worktree outside `.claude/worktrees`.
  git(main, 'worktree', 'add', '-q', '-b', 'phone', phone);
  git(main, 'worktree', 'add', '-q', '-b', 'extra', customWt);
  for (const name of ['exact-pins', 'ts-pins', 'cargo-pins', 'helper-pins', 'patch-pins']) {
    symlinkSync(join(root, 'exact-pins'), join(main, '.claude/worktrees', name), linkKind);
  }
  const alias = join(root, 'phone-alias');
  symlinkSync(phone, alias, linkKind);
  for (const [label, dir] of [['main', main], ['phone', phone], ['alias', alias]]) {
    const app = { name: 'test', dir, workspace: dir, manifest: {} };
    const snapshot = snapshotOf(app, { compiler }, pin);
    try {
      expect(snapshot.dirty).toBe(false);
      const captured = materializeSnapshot(snapshot, join(root, `run-${label}`), app);
      if (label === 'main') {
        expect(existsSync(join(captured.app.dir, '.claude/worktrees'))).toBe(false);
        expect(existsSync(join(captured.app.dir, '.worktrees/extra'))).toBe(false);
      }
      const installed = join(captured.app.dir, 'node_modules/oauth/package.json');
      expect(readFileSync(installed, 'utf8')).toContain('"oauth"');
      expect(realpathSync(installed).startsWith(captured.sourceRoot + sep)).toBe(true);
      expect(realpathSync(resolve(captured.app.dir, '../ts-pins/abc1234/snapback4/ts'))).toBe(join(captured.exactRoot, 'snapback4/ts'));
      expect(realpathSync(resolve(captured.app.dir, '../cargo-pins/abc1234/crates/pin-dep'))).toBe(join(captured.exactRoot, 'crates/pin-dep'));
      expect(realpathSync(resolve(captured.app.dir, '../helper-pins/abc1234/crates/helper-dep'))).toBe(join(captured.exactRoot, 'crates/helper-dep'));
      expect(realpathSync(resolve(captured.app.dir, '../patch-pins/abc1234/crates/patched-dep'))).toBe(join(captured.exactRoot, 'crates/patched-dep'));
    } finally { disposeSnapshot(snapshot); }
  }
  // An uncaptured sibling repo under the linked pins directory stays absent in the staged tree.
  write(join(phone, 'package.json'), '{"name":"app","dependencies":{"oauth":"file:../exact-pins/abc1234/packages/oauth","secret":"file:../exact-pins/other999/packages/secret"}}\n');
  run(phone, process.execPath, 'install');
  const blocked = snapshotOf({ name: 'test', dir: phone, workspace: phone, manifest: {} }, { compiler, dirty: true }, pin);
  try {
    expect(() => materializeSnapshot(blocked, join(root, 'run-blocked'), { name: 'test', dir: phone, workspace: phone, manifest: {} }))
      .toThrow('bun install --frozen-lockfile failed');
  } finally { disposeSnapshot(blocked); }
  // A stale linked worktree replaced with an independent Git repo or another repo's worktree is refused, not silently omitted.
  rmSync(customWt, { recursive: true, force: true });
  write(join(customWt, 'file.txt'), 'independent\n');
  git(customWt, 'init', '-q'); commit(customWt, 'independent');
  expect(() => snapshotOf({ name: 'test', dir: main, workspace: main, manifest: {} }, { compiler, dirty: true }, pin))
    .toThrow(/\.worktrees\/extra is an uncaptured Git submodule/);
  rmSync(customWt, { recursive: true, force: true });
  const foreign = join(root, 'foreign');
  write(join(foreign, 'file.txt'), 'foreign\n');
  git(foreign, 'init', '-q'); commit(foreign, 'foreign');
  git(foreign, 'worktree', 'add', '-q', '-b', 'foreign-wt', customWt);
  expect(() => snapshotOf({ name: 'test', dir: main, workspace: main, manifest: {} }, { compiler, dirty: true }, pin))
    .toThrow(/\.worktrees\/extra is an uncaptured Git submodule/);
  git(foreign, 'worktree', 'remove', '--force', customWt);
  // An unrelated nested Git repository still requires explicit capture.
  const nestedRepo = join(main, 'vendor/untracked-sub');
  write(join(nestedRepo, 'file.txt'), 'sub\n');
  git(nestedRepo, 'init', '-q'); commit(nestedRepo, 'sub');
  expect(() => snapshotOf({ name: 'test', dir: main, workspace: main, manifest: {} }, { compiler, dirty: true }, pin))
    .toThrow(/vendor\/untracked-sub is an uncaptured Git submodule/);
  rmSync(nestedRepo, { recursive: true, force: true });
  const marker = '.claude/worktrees/.gitkeep';
  write(join(main, marker), 'tracked\n');
  git(main, 'add', '--force', marker);
  git(main, 'commit', '-qm', 'track worktree directory marker');
  const app = { name: 'test', dir: main, workspace: main, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, pin);
  try {
    const captured = materializeSnapshot(snapshot, join(root, 'run-marker'), app);
    expect(readFileSync(join(captured.app.dir, marker), 'utf8')).toBe('tracked\n');
    expect(existsSync(join(captured.app.dir, '.claude/worktrees/phone'))).toBe(false);
    expect(existsSync(join(captured.app.dir, '.claude/worktrees/exact-pins'))).toBe(false);
  } finally { disposeSnapshot(snapshot); }
  write(join(main, marker), 'edited\n');
  expect(() => snapshotOf(app, { compiler }, pin)).toThrow('M  .claude/worktrees/.gitkeep');
}, 60000);

test('deploy installs a member with its own lock when the enclosing workspace has no lock', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('member-lock-');
  const workspace = join(root, 'workspace'), dir = join(workspace, 'apps/client'), exact = join(root, 'exact');
  write(join(exact, 'apps/test/app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact);
  write(join(workspace, 'local/package.json'), '{"name":"local-lib","version":"1.0.0"}\n');
  write(join(workspace, '.gitignore'), 'node_modules/\n');
  write(join(dir, 'app.contract'), 'app Client\n');
  write(join(dir, 'package.json'), '{"name":"client","dependencies":{"local-lib":"file:../../local"}}\n');
  run(dir, process.execPath, 'install');
  write(join(dir, 'node_modules/.live-only'), 'live install output\n');
  write(join(workspace, 'package.json'), '{"name":"workspace","private":true,"workspaces":["apps/*"]}\n');
  git(workspace, 'init', '-q'); commit(workspace);
  const app = { name: 'test', dir, workspace, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, exact);
  try {
    const captured = materializeSnapshot(snapshot, join(root, 'run'), app);
    expect(readFileSync(join(captured.app.dir, 'node_modules/local-lib/package.json'), 'utf8')).toContain('"local-lib"');
    expect(existsSync(join(captured.app.dir, 'node_modules/.live-only'))).toBe(false);
  } finally { disposeSnapshot(snapshot); }
}, 30000);

test('deploy ignores hidden workspace drafts with and without a lock', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('selected-manifests-');
  const exact = join(root, 'exact'), workspace = join(root, 'workspace');
  write(join(exact, 'apps/test/app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact);
  write(join(workspace, 'app.contract'), 'app Test\n');
  write(join(workspace, '.gitignore'), 'node_modules/\n');
  write(join(workspace, 'package.json'), '{"name":"workspace","private":true,"workspaces":["packages/**"]}\n');
  write(join(workspace, 'packages/group/client/package.json'), '{"name":"client","version":"1.0.0"}\n');
  write(join(workspace, 'packages/.draft/package.json'), '{"name":"draft","dependencies":{"unused":"link:unused"}}\n');
  run(workspace, process.execPath, 'install');
  const lock = Bun.JSONC.parse(readFileSync(join(workspace, 'bun.lock'), 'utf8'));
  expect(lock.workspaces['packages/group/client']).toBeDefined();
  expect(lock.workspaces['packages/.draft']).toBeUndefined();
  git(workspace, 'init', '-q'); commit(workspace);

  const app = { name: 'test', dir: workspace, workspace, manifest: {} };
  for (const dirty of [false, true]) {
    if (dirty) rmSync(join(workspace, 'bun.lock'));
    const snapshot = snapshotOf(app, { compiler, dirty }, exact);
    try { materializeSnapshot(snapshot, join(root, 'run'), app); }
    finally { disposeSnapshot(snapshot); }
  }
}, 30000);

test('deploy ignores an unselected override in a manifest without a lock', () => {
  const { root, compiler, git, write, commit } = bridgingHarness('unlocked-override-');
  const exact = join(root, 'exact'), dir = join(root, 'app');
  write(join(exact, 'apps/test/app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact);
  write(join(dir, 'app.contract'), 'app Test\n');
  write(join(dir, 'package.json'), '{"name":"app","devDependencies":{"typescript":"^5.0.0"},"overrides":{"unrelated":"link:unused"}}\n');
  git(dir, 'init', '-q'); commit(dir);
  const app = { name: 'test', dir, workspace: dir, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, exact);
  try { materializeSnapshot(snapshot, join(root, 'run'), app); }
  finally { disposeSnapshot(snapshot); }
}, 30000);

test('deploy checks a local archive after the preceding root restores it', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('install-archive-order-');
  const exact = join(root, 'exact'), dir = join(root, 'app'), pack = join(root, 'pack');
  const bundle = join(exact, 'bundle');
  write(join(pack, 'package.json'), '{"name":"tool","version":"1.0.0"}\n');
  write(join(bundle, 'package.json'), '{"name":"bundles","version":"1.0.0"}\n');
  run(pack, process.execPath, 'pm', 'pack', '--destination', bundle);
  write(join(exact, '.gitignore'), 'node_modules/\n');
  write(join(exact, 'package.json'), '{"name":"exact","dependencies":{"bundles":"file:./bundle"}}\n');
  run(exact, process.execPath, 'install');
  git(exact, 'init', '-q'); commit(exact);
  write(join(dir, 'app.contract'), 'app Test\n');
  write(join(dir, '.gitignore'), 'node_modules/\n');
  write(join(dir, 'package.json'), '{"name":"app","dependencies":{"tool":"file:../exact/node_modules/bundles/tool-1.0.0.tgz"}}\n');
  run(dir, process.execPath, 'install');
  git(dir, 'init', '-q'); commit(dir);
  const app = { name: 'test', dir, workspace: dir, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, exact);
  try {
    const captured = materializeSnapshot(snapshot, join(root, 'run'), app);
    expect(readFileSync(join(captured.app.dir, 'node_modules/tool/package.json'), 'utf8')).toContain('"tool"');
  } finally { disposeSnapshot(snapshot); }
}, 30000);

test('bridging links cover snapshot digests, enclosing Exact checkouts, Bun workspaces, peerDependencies, and multi-level links', () => {
  const { root, linkKind, compiler, run, git, write, commit } = bridgingHarness('bridging-all-');
  // 1. Multi-level symlinks and a link above the repositories' common parent.
  const multiPin = join(root, 'work/real-pins/abc1234'), multiApp = join(root, 'work/app');
  write(join(multiPin, 'packages/oauth/package.json'), '{"name":"oauth","version":"1.0.0"}\n');
  git(multiPin, 'init', '-q'); commit(multiPin, 'pin');
  mkdirSync(join(root, 'holder'), { recursive: true });
  symlinkSync(multiPin, join(root, 'holder/current'), linkKind);
  symlinkSync(join(root, 'holder'), join(root, 'pins-link'), linkKind);
  write(join(multiApp, 'app.contract'), 'app External\n');
  write(join(multiApp, '.gitignore'), '/node_modules\n');
  write(join(multiApp, 'package.json'), '{"name":"app","dependencies":{"oauth":"file:../../pins-link/current/packages/oauth"}}\n');
  run(multiApp, process.execPath, 'install');
  git(multiApp, 'init', '-q'); commit(multiApp, 'app');
  const multi = snapshotOf({ name: 'test', dir: multiApp, workspace: multiApp, manifest: {} }, { compiler }, multiPin);
  try {
    expect(multi.dirty).toBe(false);
    const captured = materializeSnapshot(multi, join(root, 'run-multi'), { name: 'test', dir: multiApp, workspace: multiApp, manifest: {} });
    const installed = join(captured.app.dir, 'node_modules/oauth/package.json');
    expect(readFileSync(installed, 'utf8')).toContain('"oauth"');
    expect(realpathSync(installed).startsWith(captured.sourceRoot + sep)).toBe(true);
  } finally { disposeSnapshot(multi); }

  // 2. Snapshot digest tracks bridging targets; Bun workspaces, peerDependencies, and JSONC manifests stage cleanly.
  const pin = join(root, 'ws-pin'), main = join(root, 'ws-app'), phone = join(main, '.claude/worktrees/phone');
  write(join(pin, 'packages/a/package.json'), '{"name":"oauth","version":"1.0.0","description":"A"}\n');
  write(join(pin, 'packages/b/package.json'), '{"name":"oauth","version":"1.0.0","description":"B"}\n');
  write(join(pin, 'packages/peer/package.json'), '{"name":"peer-pkg","version":"1.0.0"}\n');
  write(join(pin, 'packages/member/package.json'), '{"name":"ws-pkg","version":"1.0.0"}\n');
  git(pin, 'init', '-q'); commit(pin, 'pin');
  write(join(main, 'app.contract'), 'app Workspace\n');
  write(join(main, '.gitignore'), '/.claude/worktrees\n/node_modules\npackages/*/node_modules\n');
  git(main, 'init', '-q'); commit(main, 'app');
  git(main, 'worktree', 'add', '-q', '-b', 'phone', phone);
  symlinkSync(join(pin, 'packages/a'), join(main, '.claude/worktrees/selected'), linkKind);
  symlinkSync(join(pin, 'packages/peer'), join(main, '.claude/worktrees/peer-link'), linkKind);
  symlinkSync(join(pin, 'packages/member'), join(main, '.claude/worktrees/ws-link'), linkKind);
  write(join(phone, 'package.json'), '// JSONC manifest\n{"name":"root","private":true,"workspaces":["packages/*"],"dependencies":{"oauth":"file:../selected"},"peerDependencies":{"peer-pkg":"file:../peer-link"}}\n');
  write(join(phone, 'packages/client/package.json'), '{"name":"client","dependencies":{"ws-pkg":"file:../../../ws-link"}}\n');
  run(phone, process.execPath, 'install');
  rmSync(join(phone, 'packages/client/node_modules'), { recursive: true, force: true });
  commit(phone, 'ws');
  const wsApp = { name: 'test', dir: phone, workspace: phone, manifest: {} };
  const s1 = snapshotOf(wsApp, { compiler }, pin);
  try {
    expect(s1.dirty).toBe(false);
    const same = snapshotOf(wsApp, { compiler, snapshot: s1.id }, pin);
    try { expect(same.id).toBe(s1.id); } finally { disposeSnapshot(same); }
    const cap1 = materializeSnapshot(s1, join(root, 'run-ws-1'), wsApp);
    for (const rel of ['node_modules/oauth/package.json', 'node_modules/peer-pkg/package.json', 'packages/client/node_modules/ws-pkg/package.json']) {
      const installed = join(cap1.app.dir, rel);
      expect(existsSync(installed)).toBe(true);
      expect(realpathSync(installed).startsWith(cap1.sourceRoot + sep)).toBe(true);
    }
    expect(readFileSync(join(cap1.app.dir, 'node_modules/oauth/package.json'), 'utf8')).toContain('"A"');
  } finally { disposeSnapshot(s1); }
  rmSync(join(main, '.claude/worktrees/selected'));
  symlinkSync(join(pin, 'packages/b'), join(main, '.claude/worktrees/selected'), linkKind);
  expect(() => snapshotOf(wsApp, { compiler, snapshot: s1.id }, pin)).toThrow(/not --snapshot/);
  const s2 = snapshotOf(wsApp, { compiler }, pin);
  try {
    expect(s2.id).not.toBe(s1.id);
    const cap2 = materializeSnapshot(s2, join(root, 'run-ws-2'), wsApp);
    expect(readFileSync(join(cap2.app.dir, 'node_modules/oauth/package.json'), 'utf8')).toContain('"B"');
  } finally { disposeSnapshot(s2); }

  // 3. A sibling link inside an enclosing checkout that also supplies Exact is excluded from capture and still staged.
  const exact = join(root, 'enclosing-exact'), nestedPhone = join(exact, '.claude/worktrees/phone');
  write(join(exact, 'packages/oauth/package.json'), '{"name":"oauth","version":"1.0.0","description":"E1"}\n');
  write(join(exact, 'packages/oauth2/package.json'), '{"name":"oauth","version":"1.0.0","description":"E2"}\n');
  write(join(exact, 'app.contract'), 'app Enclosing\n');
  write(join(exact, '.gitignore'), '/.claude/worktrees\n/node_modules\n');
  git(exact, 'init', '-q'); commit(exact, 'exact');
  git(exact, 'worktree', 'add', '-q', '-b', 'phone', nestedPhone);
  symlinkSync(join(exact, 'packages/oauth'), join(exact, '.claude/worktrees/selected'), linkKind);
  write(join(nestedPhone, 'package.json'), '{"name":"app","dependencies":{"oauth":"file:../selected"}}\n');
  run(nestedPhone, process.execPath, 'install');
  commit(nestedPhone, 'lock');
  const encApp = { name: 'test', dir: nestedPhone, workspace: nestedPhone, manifest: {} };
  const enc1 = snapshotOf(encApp, { compiler }, exact);
  try {
    expect(enc1.dirty).toBe(false);
    const cap = materializeSnapshot(enc1, join(root, 'run-enclosing'), encApp);
    const installed = join(cap.app.dir, 'node_modules/oauth/package.json');
    expect(readFileSync(installed, 'utf8')).toContain('"E1"');
    expect(realpathSync(installed).startsWith(cap.sourceRoot + sep)).toBe(true);
  } finally { disposeSnapshot(enc1); }
  rmSync(join(exact, '.claude/worktrees/selected'));
  symlinkSync(join(exact, 'packages/oauth2'), join(exact, '.claude/worktrees/selected'), linkKind);
  expect(() => snapshotOf(encApp, { compiler, snapshot: enc1.id }, exact)).toThrow(/not --snapshot/);
}, 60000);

test('deploy validates lockfile-selected overrides, excludes worktrees from live workspace discovery, and normalizes Bun local paths', () => {
  const { root, linkKind, compiler, run, git, write, commit } = bridgingHarness('lock-and-norm-');

  // 1. Overridden workspace member dependency: member declares missing file:, root overrides with valid local/bridged paths.
  const pin = join(root, 'real-pins/abc');
  write(join(pin, 'apps/test/app.contract'), 'app Test\n');
  write(join(pin, 'pkg-bare/package.json'), '{"name":"pkg-bare","version":"1.0.0"}\n');
  write(join(pin, 'pkg-norm/package.json'), '{"name":"pkg-norm","version":"1.0.0"}\n');
  write(join(pin, 'pkg-override/package.json'), '{"name":"pkg-override","version":"1.0.0"}\n');
  write(join(pin, 'ts-src/driver.ts'), 'export const ok = true;\n');
  write(join(pin, 'crates/pin-dep/Cargo.toml'), '[package]\nname="pin-dep"\nversion="0.1.0"\nedition="2021"\n');
  write(join(pin, 'crates/pin-dep/src/lib.rs'), 'pub const VALUE: &str = "ok";\n');
  git(pin, 'init', '-q'); commit(pin, 'pin');

  const main = join(root, 'ws-main');
  write(join(main, 'app.contract'), 'app WorkspaceMain\n');
  write(join(main, '.gitignore'), '/packages/phone\n/.claude/worktrees\n/node_modules\nmembers/*/node_modules\npackages/*/node_modules\n');
  write(join(main, 'valid/package.json'), '{"name":"oauth","version":"1.0.0"}\n');
  write(join(main, 'members/client/package.json'), '{"name":"client","dependencies":{"oauth":"file:/missing/oauth"}}\n');
  write(join(main, 'packages/real/package.json'), '{"name":"real","version":"1.0.0"}\n');
  write(join(main, 'package.json'), JSON.stringify({
    name: 'ws-main',
    private: true,
    workspaces: ['members/*', 'packages/*'],
    overrides: { oauth: 'file:./valid' },
  }));
  pinned(main);
  run(main, process.execPath, 'install');
  rmSync(join(main, 'members/client/node_modules'), { recursive: true, force: true });
  git(main, 'init', '-q'); commit(main, 'main');

  // 2. Linked worktree under packages/phone matching `workspaces: ["packages/*"]` with an unfinished manifest
  // (broken JSON, then unrelocatable `link:`) must not prevent main from deploying.
  const nestedWt = join(main, 'packages/phone');
  git(main, 'worktree', 'add', '-q', '-b', 'phone', nestedWt);
  for (const broken of ['{"name": "unfinished", broken\n', '{"name":"phone","dependencies":{"foo":"link:../bar"}}\n']) {
    write(join(nestedWt, 'package.json'), broken);
    const app = { name: 'test', dir: main, workspace: main, manifest: {} };
    const snap = snapshotOf(app, { compiler }, pin);
    try {
      expect(snap.dirty).toBe(false);
      const cap = materializeSnapshot(snap, join(root, `run-main-${broken.length}`), app);
      expect(existsSync(join(cap.app.dir, 'packages/phone'))).toBe(false);
      const installed = join(cap.app.dir, 'members/client/node_modules/oauth/package.json');
      expect(readFileSync(installed, 'utf8')).toContain('"oauth"');
      expect(realpathSync(installed).startsWith(cap.sourceRoot + sep)).toBe(true);
    } finally { disposeSnapshot(snap); }
  }
  // A lockfile-selected override that points outside the capture is still refused by assertCapturedPackageDependencies.
  const escapeRoot = mkdtempSync(join(root, 'escape-check-'));
  const capRoot = join(escapeRoot, 'source'), capApp = join(capRoot, 'app'), outside = join(escapeRoot, 'live');
  write(join(outside, 'package.json'), '{"name":"oauth","version":"1.0.0"}\n');
  write(join(capApp, 'members/client/package.json'), '{"name":"client","dependencies":{"oauth":"file:./missing"}}\n');
  write(join(capApp, 'package.json'), '{"name":"root","private":true,"workspaces":["members/*"],"overrides":{"oauth":"file:../../live"}}\n');
  write(join(capApp, 'bun.lock'), JSON.stringify({
    lockfileVersion: 2,
    workspaces: { '': { name: 'root' }, 'members/client': { name: 'client' } },
    packages: { client: ['client@workspace:members/client'], 'client/oauth': ['oauth@file:../../live', {}] },
  }));
  expect(() => assertCapturedPackageDependencies(capApp, capRoot)).toThrow('outside the captured snapshot');

  // 3. Bare relative paths (`../pins/abc/pkg`) and unnormalized paths (`file:../unused/../pins/abc/pkg`)
  // across package.json, overrides, app.json, and Cargo.toml install and materialize from a worktree.
  const phone = join(main, '.claude/worktrees/phone-norm');
  git(main, 'worktree', 'add', '-q', '-b', 'phone-norm', phone);
  symlinkSync(join(root, 'real-pins'), join(main, '.claude/worktrees/pins'), linkKind);
  symlinkSync(join(root, 'real-pins'), join(main, '.claude/worktrees/ts-pins'), linkKind);
  symlinkSync(join(root, 'real-pins'), join(main, '.claude/worktrees/cargo-pins'), linkKind);
  write(join(phone, 'app.json'), JSON.stringify({
    name: 'Test',
    app: { id: 'com.exact.test', name: 'Test' },
    typescript: { sources: { driver: '../unused/../ts-pins/abc/ts-src' } },
  }));
  write(join(phone, 'Cargo.toml'), '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n[dependencies]\npin-dep={path="../unused/../cargo-pins/abc/crates/pin-dep"}\n');
  write(join(phone, 'src/lib.rs'), 'pub fn value() -> &\'static str { pin_dep::VALUE }\n');
  write(join(phone, 'members/client/package.json'), '{"name":"client","dependencies":{"oauth":"file:./missing","pkg-override":"file:./missing2"}}\n');
  write(join(phone, 'package.json'), JSON.stringify({
    name: 'ws-phone',
    private: true,
    workspaces: ['members/*'],
    dependencies: {
      'pkg-bare': '../pins/abc/pkg-bare',
      'pkg-norm': 'file:../unused/../pins/abc/pkg-norm',
    },
    overrides: {
      oauth: 'file:./valid',
      'pkg-override': '../unused/../pins/abc/pkg-override',
    },
  }));
  run(phone, process.execPath, 'install');
  run(phone, 'cargo', 'generate-lockfile', '--offline');
  rmSync(join(phone, 'members/client/node_modules'), { recursive: true, force: true });
  commit(phone, 'norm');
  const phoneApp = { name: 'test', dir: phone, workspace: phone, manifest: {} };
  const phoneSnap = snapshotOf(phoneApp, { compiler }, pin);
  try {
    expect(phoneSnap.dirty).toBe(false);
    const cap = materializeSnapshot(phoneSnap, join(root, 'run-phone-norm'), phoneApp);
    for (const [rel, expected] of [
      ['node_modules/pkg-bare/package.json', '"pkg-bare"'],
      ['node_modules/pkg-norm/package.json', '"pkg-norm"'],
      ['members/client/node_modules/oauth/package.json', '"oauth"'],
      ['members/client/node_modules/pkg-override/package.json', '"pkg-override"'],
    ]) {
      const installed = join(cap.app.dir, rel);
      expect(readFileSync(installed, 'utf8')).toContain(expected);
      expect(realpathSync(installed).startsWith(cap.sourceRoot + sep)).toBe(true);
    }
    expect(realpathSync(resolve(cap.app.dir, '../unused/../ts-pins/abc/ts-src'))).toBe(join(cap.exactRoot, 'ts-src'));
    expect(realpathSync(resolve(cap.app.dir, '../unused/../cargo-pins/abc/crates/pin-dep'))).toBe(join(cap.exactRoot, 'crates/pin-dep'));
  } finally { disposeSnapshot(phoneSnap); }
}, 60000);

test.skipIf(process.platform === 'win32')('a captured relative symlink can reach a staged bridge', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('captured-link-');
  const pins = join(root, 'pins'), pin = join(pins, 'rev'), main = join(root, 'app');
  const phone = join(main, '.claude/worktrees/phone');
  write(join(pin, 'packages/oauth/package.json'), '{"name":"oauth","version":"1.0.0"}\n');
  git(pin, 'init', '-q'); commit(pin);
  write(join(main, 'app.contract'), 'app Test\n');
  write(join(main, '.gitignore'), '/.claude/worktrees\n/node_modules\n');
  write(join(main, 'package.json'), '{"name":"app","dependencies":{"oauth":"file:./sdk/packages/oauth"}}\n');
  symlinkSync('../exact-pins/rev', join(main, 'sdk'), 'dir');
  symlinkSync(pins, join(root, 'exact-pins'), 'dir');
  run(main, process.execPath, 'install');
  git(main, 'init', '-q'); commit(main);
  git(main, 'worktree', 'add', '-q', '-b', 'phone', phone);
  const bridge = join(dirname(phone), 'exact-pins');
  symlinkSync(pins, bridge, 'dir');
  const app = { name: 'test', dir: phone, workspace: phone, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, pin);
  try {
    expect(snapshot.dirty).toBe(false);
    const captured = materializeSnapshot(snapshot, join(root, 'run'), app);
    expect(realpathSync(join(captured.app.dir, 'sdk'))).toBe(captured.exactRoot);
    expect(readFileSync(join(captured.app.dir, 'node_modules/oauth/package.json'), 'utf8')).toContain('"oauth"');
  } finally { disposeSnapshot(snapshot); }
  rmSync(bridge);
  mkdirSync(join(root, 'unowned/rev/packages/oauth'), { recursive: true });
  symlinkSync(join(root, 'unowned'), bridge, 'dir');
  expect(() => snapshotOf(app, { compiler }, pin)).toThrow('escapes the captured source repositories');

  // Multi-hop captured relative symlinks are walked inside the staged tree: in-repo chains and dangling
  // in-repo links pass, while chains that escape the staged root or loop are refused.
  const chain = join(root, 'chain-app');
  write(join(chain, 'app.contract'), 'app Chain\n');
  mkdirSync(join(chain, 'a/b/c'), { recursive: true });
  symlinkSync('../../..', join(chain, 'a/b/c/link'));
  symlinkSync('a/b/c/link/app.contract', join(chain, 'ok'));
  symlinkSync('./not-yet.txt', join(chain, 'dangling'));
  git(chain, 'init', '-q'); commit(chain);
  const chainApp = { name: 'test', dir: chain, workspace: chain, manifest: {} };
  const okSnap = snapshotOf(chainApp, { compiler }, pin);
  disposeSnapshot(okSnap);
  symlinkSync('a/b/c/link/../../outside', join(chain, 'sneaky'));
  expect(() => snapshotOf(chainApp, { compiler, dirty: true }, pin)).toThrow('escapes the captured source repositories');
  rmSync(join(chain, 'sneaky'));
  symlinkSync('cycle-b', join(chain, 'cycle-a'));
  symlinkSync('cycle-a', join(chain, 'cycle-b'));
  expect(() => snapshotOf(chainApp, { compiler, dirty: true }, pin)).toThrow('exceeds the symlink depth limit');
});

test('deploy checks root and workspace archives against their captured paths', () => {
  const { root, linkKind, compiler, run, git, write, commit } = bridgingHarness('local-archives-');
  const pkg = join(root, 'pkg'), pin = join(root, 'pin'), archives = join(root, 'archives');
  const otherExact = join(root, 'other-exact');
  write(join(otherExact, 'app.contract'), 'app Exact\n');
  git(otherExact, 'init', '-q'); commit(otherExact);
  write(join(pkg, 'package.json'), '{"name":"archive-fixture","version":"1.0.0"}\n');
  mkdirSync(join(pin, 'archives'), { recursive: true });
  run(pkg, process.execPath, 'pm', 'pack', '--destination', join(pin, 'archives'));
  git(pin, 'init', '-q'); commit(pin);
  symlinkSync(join(pin, 'archives'), archives, linkKind);
  for (const [label, workspaceMember] of [['root', false], ['member', true]]) {
    const dir = join(root, label), member = join(dir, 'members/client');
    const declDir = workspaceMember ? member : dir;
    const parents = workspaceMember ? '../../..' : '..';
    const dependencies = { 'archive-fixture': `file:${parents}/archives/archive-fixture-1.0.0.tgz` };
    write(join(dir, '.gitignore'), 'node_modules/\n');
    write(join(dir, 'app.contract'), 'app Test\n');
    if (workspaceMember) {
      write(join(dir, 'package.json'), JSON.stringify({ name: 'app', private: true, workspaces: ['members/*'] }));
    }
    write(join(declDir, 'package.json'), JSON.stringify({ name: workspaceMember ? 'client' : 'app', dependencies }));
    run(dir, process.execPath, 'install');
    if (workspaceMember) rmSync(join(member, 'node_modules'), { recursive: true, force: true });
    expect(() => assertCapturedPackageDependencies(dir, dir)).toThrow('outside the captured snapshot');
    git(dir, 'init', '-q'); commit(dir);
    const app = { name: 'test', dir, workspace: dir, manifest: {} };
    const snapshot = snapshotOf(app, { compiler }, pin);
    try {
      const captured = materializeSnapshot(snapshot, join(root, `run-${label}`), app);
      expect(realpathSync(resolve(captured.app.dir, '../archives'))).toBe(join(captured.exactRoot, 'archives'));
    } finally { disposeSnapshot(snapshot); }
    const missingArchive = snapshotOf(app, { compiler }, otherExact);
    try {
      expect(() => materializeSnapshot(missingArchive, join(root, `run-missing-${label}`), app))
        .toThrow('a local package dependency missing from the captured snapshot');
    } finally { disposeSnapshot(missingArchive); }
  }
}, 60000);

test('deploy honors bare member archives, workspace-member app roots, member-ignored overrides, and Bun dependency precedence', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('ws-member-rules-');
  const exact = join(root, 'exact');
  write(join(exact, 'app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact);

  // Pack a tarball fixture for bare local archive declarations beside a workspace member.
  const tarSrc = join(root, 'bar-src');
  write(join(tarSrc, 'package.json'), '{"name":"bar","version":"1.0.0"}\n');

  // 1. Workspace-member app.dir under app.workspace (no member bun.lock):
  //    - bare local archive in member ("bundles/bar-1.0.0.tgz")
  //    - absolute and missing relative member dependencies overridden by root package.json + bun.lock
  //    - ignored member overrides ("link:unused")
  //    - dependencies/devDependencies shadowed by optionalDependencies
  const ws = join(root, 'ws'), appDir = join(ws, 'apps/my-app'), helperDir = join(ws, 'packages/helper');
  mkdirSync(join(helperDir, 'bundles'), { recursive: true });
  run(tarSrc, process.execPath, 'pm', 'pack', '--destination', join(helperDir, 'bundles'));
  write(join(ws, '.gitignore'), 'node_modules/\napps/*/node_modules/\npackages/*/node_modules/\n');
  write(join(ws, 'valid-abs/package.json'), '{"name":"abs-dep","version":"1.0.0"}\n');
  write(join(ws, 'valid-rel/package.json'), '{"name":"rel-dep","version":"1.0.0"}\n');
  write(join(ws, 'valid-opt/package.json'), '{"name":"opt-dep","version":"1.0.0"}\n');
  write(join(ws, 'valid-devopt/package.json'), '{"name":"devopt-dep","version":"1.0.0"}\n');
  write(join(ws, 'valid-member-opt/package.json'), '{"name":"member-opt","version":"1.0.0"}\n');
  write(join(appDir, 'app.contract'), 'app MemberApp\n');
  write(join(ws, 'package.json'), JSON.stringify({
    name: 'ws-root',
    private: true,
    workspaces: ['apps/*', 'packages/*'],
    dependencies: { 'opt-dep': 'link:unused' },
    devDependencies: { 'devopt-dep': 'link:unused' },
    optionalDependencies: {
      'opt-dep': 'file:./valid-opt',
      'devopt-dep': 'file:./valid-devopt',
    },
    overrides: {
      'abs-dep': 'file:./valid-abs',
      'my-app': { 'rel-dep': 'file:./valid-rel' },
    },
  }));
  write(join(appDir, 'package.json'), JSON.stringify({
    name: 'my-app',
    dependencies: {
      'abs-dep': '/absent/foo',
      'rel-dep': 'file:./missing',
      'member-opt': 'file:../../valid-member-opt',
    },
    optionalDependencies: {
      'member-opt': 'link:unused',
    },
    overrides: { unused: 'link:unused' },
  }));
  write(join(helperDir, 'package.json'), JSON.stringify({
    name: 'helper',
    dependencies: { bar: 'bundles/bar-1.0.0.tgz' },
    overrides: { unused: 'link:unused' },
  }));
  run(ws, process.execPath, 'install');
  rmSync(join(appDir, 'node_modules'), { recursive: true, force: true });
  rmSync(join(helperDir, 'node_modules'), { recursive: true, force: true });
  git(ws, 'init', '-q'); commit(ws);

  const memberApp = { name: 'test', dir: appDir, workspace: ws, manifest: {} };
  const snap = snapshotOf(memberApp, { compiler }, exact);
  try {
    expect(snap.dirty).toBe(false);
    const cap = materializeSnapshot(snap, join(root, 'run-member'), memberApp);
    for (const [base, rel] of [
      [cap.app.workspace, 'node_modules/opt-dep/package.json'],
      [cap.app.workspace, 'node_modules/devopt-dep/package.json'],
      [cap.app.dir, 'node_modules/abs-dep/package.json'],
      [cap.app.dir, 'node_modules/rel-dep/package.json'],
      [cap.app.dir, 'node_modules/member-opt/package.json'],
      [join(cap.app.workspace, 'packages/helper'), 'node_modules/bar/package.json'],
    ]) {
      const found = existsSync(join(base, rel)) ? join(base, rel) : join(cap.app.workspace, rel);
      expect(existsSync(found), rel).toBe(true);
      expect(realpathSync(found).startsWith(cap.sourceRoot + sep)).toBe(true);
    }
  } finally { disposeSnapshot(snap); }

  // 2. Removing the member's bare archive from the checkout still fails capture verification even when cached.
  rmSync(join(helperDir, 'bundles/bar-1.0.0.tgz'));
  const missingTgz = snapshotOf(memberApp, { compiler, dirty: true }, exact);
  try {
    expect(() => materializeSnapshot(missingTgz, join(root, 'run-missing-tgz'), memberApp))
      .toThrow('a local package dependency missing from the captured snapshot');
  } finally { disposeSnapshot(missingTgz); }

  // 3. Unrelocatable specs Bun still resolves (active root overrides, non-optional peerDependencies, or
  //    dependencies+devDependencies without optionalDependencies) are still refused.
  const checkRefused = (label, pkg) => {
    const dir = join(root, label);
    write(join(dir, 'app.contract'), 'app Refused\n');
    write(join(dir, 'valid/package.json'), '{"name":"foo","version":"1.0.0"}\n');
    write(join(dir, 'package.json'), JSON.stringify(pkg));
    git(dir, 'init', '-q'); commit(dir);
    expect(() => snapshotOf({ name: 'test', dir, workspace: dir, manifest: {} }, { compiler }, exact))
      .toThrow('would be read live after the snapshot');
  };
  checkRefused('refuse-active-override', { name: 'app', dependencies: { foo: 'file:./valid' }, overrides: { foo: 'link:unused' } });
  checkRefused('refuse-peer-link', { name: 'app', peerDependencies: { foo: 'link:unused' }, optionalDependencies: { foo: 'file:./valid' } });
  checkRefused('refuse-dep-dev-link', { name: 'app', dependencies: { foo: 'file:./valid' }, devDependencies: { foo: 'link:unused' } });
  const wsRefuse = join(root, 'refuse-member-dep-opt');
  write(join(wsRefuse, 'app.contract'), 'app Refused\n');
  write(join(wsRefuse, 'valid/package.json'), '{"name":"foo","version":"1.0.0"}\n');
  write(join(wsRefuse, 'package.json'), JSON.stringify({ name: 'ws', private: true, workspaces: ['packages/*'] }));
  write(join(wsRefuse, 'packages/m/package.json'), JSON.stringify({
    name: 'm',
    dependencies: { foo: 'link:unused' },
    optionalDependencies: { foo: 'file:../../valid' },
  }));
  git(wsRefuse, 'init', '-q'); commit(wsRefuse);
  expect(() => snapshotOf({ name: 'test', dir: wsRefuse, workspace: wsRefuse, manifest: {} }, { compiler }, exact))
    .toThrow('would be read live after the snapshot');
}, 60000);

test('deploy digests moved bridged repos, preserves Exact-first install order, and honors bunfig install selection', () => {
  const { root, linkKind, compiler, run, git, write, commit } = bridgingHarness('digest-order-prod-');

  // 1. Moving a captured dependency checkout from `pins/rev` to `pins` behind `selected -> pins`
  //    changes which bytes `file:../selected/rev/pkg` installs and must change the snapshot ID.
  const a1 = join(root, 'a1');
  const dep = join(a1, 'pins/rev');
  write(join(dep, 'pkg/package.json'), '{"name":"pkg","version":"1.0.0","description":"OUTER"}\n');
  write(join(dep, 'rev/pkg/package.json'), '{"name":"pkg","version":"1.0.0","description":"INNER"}\n');
  git(dep, 'init', '-q'); commit(dep, 'dep');
  const app1Dir = join(a1, 'app');
  write(join(app1Dir, 'app.contract'), 'app MoveDigest\n');
  write(join(app1Dir, '.gitignore'), 'node_modules/\n');
  symlinkSync(join(a1, 'pins'), join(a1, 'selected'), linkKind);
  write(join(app1Dir, 'package.json'), '{"name":"app","dependencies":{"pkg":"file:../selected/rev/pkg"}}\n');
  run(app1Dir, process.execPath, 'install');
  git(app1Dir, 'init', '-q'); commit(app1Dir, 'app');
  const app1 = { name: 'test', dir: app1Dir, workspace: app1Dir, manifest: {} };
  let firstId;
  const s1 = snapshotOf(app1, { compiler }, dep);
  try {
    firstId = s1.id;
    const cap1 = materializeSnapshot(s1, join(a1, 'run-1'), app1);
    expect(readFileSync(join(cap1.app.dir, 'node_modules/pkg/package.json'), 'utf8')).toContain('"OUTER"');
  } finally { disposeSnapshot(s1); }
  const movedTmp = join(a1, 'tmp-dep');
  renameSync(dep, movedTmp);
  rmSync(join(a1, 'pins'), { recursive: true, force: true });
  renameSync(movedTmp, join(a1, 'pins'));
  expect(() => snapshotOf(app1, { compiler, snapshot: firstId }, join(a1, 'pins'))).toThrow(/not --snapshot/);
  const s2 = snapshotOf(app1, { compiler }, join(a1, 'pins'));
  try {
    expect(s2.id).not.toBe(firstId);
    const cap2 = materializeSnapshot(s2, join(a1, 'run-2'), app1);
    expect(readFileSync(join(cap2.app.dir, 'node_modules/pkg/package.json'), 'utf8')).toContain('"INNER"');
  } finally { disposeSnapshot(s2); }

  // 2. Independent install roots keep Exact, workspace, app order even when the app path is shorter than Exact's.
  const a2 = join(root, 'a2');
  const longExact = join(a2, 'exact-pins/very-long-pin-name');
  write(join(longExact, 'app.contract'), 'app Exact\n');
  write(join(longExact, '.gitignore'), 'node_modules/\n');
  write(join(longExact, 'tool/package.json'), '{"name":"pin-tool","version":"1.0.0"}\n');
  write(join(longExact, 'tool/index.js'), 'export const ready = true;\n');
  write(join(longExact, 'package.json'), '{"name":"exact","dependencies":{"pin-tool":"file:./tool"}}\n');
  run(longExact, process.execPath, 'install');
  git(longExact, 'init', '-q'); commit(longExact, 'exact');
  const shortAppDir = join(a2, 'a');
  write(join(shortAppDir, 'app.contract'), 'app Short\n');
  write(join(shortAppDir, '.gitignore'), 'node_modules/\n');
  write(join(shortAppDir, 'dummy/package.json'), '{"name":"dummy","version":"1.0.0"}\n');
  write(join(shortAppDir, 'package.json'), JSON.stringify({
    name: 'a',
    dependencies: { dummy: 'file:./dummy' },
    scripts: {
      postinstall: 'bun -e "import { existsSync } from \'node:fs\'; if (!existsSync(\'../exact-pins/very-long-pin-name/node_modules/pin-tool/index.js\')) process.exit(1);"',
    },
  }));
  run(shortAppDir, process.execPath, 'install');
  git(shortAppDir, 'init', '-q'); commit(shortAppDir, 'app');
  const shortApp = { name: 'test', dir: shortAppDir, workspace: shortAppDir, manifest: {} };
  const orderSnap = snapshotOf(shortApp, { compiler }, longExact);
  try {
    const cap = materializeSnapshot(orderSnap, join(a2, 'run'), shortApp);
    expect(existsSync(join(cap.exactRoot, 'node_modules/pin-tool/index.js'))).toBe(true);
    expect(existsSync(join(cap.app.dir, 'node_modules/dummy/package.json'))).toBe(true);
  } finally { disposeSnapshot(orderSnap); }

  // 3. With `[install] production = true`, omitted locked devDependencies (file and archive) do not block deploy,
  //    while missing selected dependencies are still refused.
  const a3 = join(root, 'a3');
  const exact = join(a3, 'exact');
  write(join(exact, 'app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact, 'exact');
  const tgzSrc = join(a3, 'dev-tgz-src');
  write(join(tgzSrc, 'package.json'), '{"name":"dev-tgz","version":"1.0.0"}\n');
  mkdirSync(join(a3, 'dev-tarballs'), { recursive: true });
  run(tgzSrc, process.execPath, 'pm', 'pack', '--destination', join(a3, 'dev-tarballs'));
  write(join(a3, 'dev-tool/package.json'), '{"name":"dev-tool","version":"1.0.0"}\n');
  const prodAppDir = join(a3, 'app');
  write(join(prodAppDir, 'app.contract'), 'app Prod\n');
  write(join(prodAppDir, '.gitignore'), 'node_modules/\n');
  write(join(prodAppDir, 'prod-lib/package.json'), '{"name":"prod-lib","version":"1.0.0"}\n');
  write(join(prodAppDir, 'package.json'), JSON.stringify({
    name: 'prod-app',
    dependencies: { 'prod-lib': 'file:./prod-lib' },
    devDependencies: {
      'dev-tool': 'file:../dev-tool',
      'dev-tgz': 'file:../dev-tarballs/dev-tgz-1.0.0.tgz',
    },
  }));
  run(prodAppDir, process.execPath, 'install');
  write(join(prodAppDir, 'bunfig.toml'), '[install]\nproduction = true\n');
  git(prodAppDir, 'init', '-q'); commit(prodAppDir, 'prod');
  const prodApp = { name: 'test', dir: prodAppDir, workspace: prodAppDir, manifest: {} };
  const prodSnap = snapshotOf(prodApp, { compiler }, exact);
  try {
    const cap = materializeSnapshot(prodSnap, join(a3, 'run-prod'), prodApp);
    expect(existsSync(join(cap.app.dir, 'node_modules/prod-lib/package.json'))).toBe(true);
    expect(existsSync(join(cap.app.dir, 'node_modules/dev-tool'))).toBe(false);
    expect(existsSync(join(cap.app.dir, 'node_modules/dev-tgz'))).toBe(false);
  } finally { disposeSnapshot(prodSnap); }
  // Without `production = true`, the absent devDependency still fails materialization.
  rmSync(join(prodAppDir, 'bunfig.toml'));
  const devSnap = snapshotOf(prodApp, { compiler, dirty: true }, exact);
  try {
    expect(() => materializeSnapshot(devSnap, join(a3, 'run-dev'), prodApp))
      .toThrow('a local package dependency missing from the captured snapshot');
  } finally { disposeSnapshot(devSnap); }
}, 60000);

test('deploy honors semver overrides, optional peers, unused overrides, slash-scoped catalogs, and scoped archive overrides', () => {
  const { root, compiler, run, git, write, commit } = bridgingHarness('overrides-peers-catalogs-');
  const exact = join(root, 'exact');
  write(join(exact, 'app.contract'), 'app Exact\n');
  git(exact, 'init', '-q'); commit(exact, 'exact');

  // 1. Semver-range override (`parent@^1.0.0`), optional peers (`link:unused`), unused root override,
  //    slash-scoped catalog override (`m@1.0.0/dep: "catalog:"`), and unrelated scoped archive override
  //    all install and materialize cleanly.
  const tgzSrc = join(root, 'bar-src');
  write(join(tgzSrc, 'package.json'), '{"name":"bar","version":"1.0.0"}\n');
  for (const field of ['overrides', 'resolutions']) {
    const ws = join(root, `ws-${field}`);
    mkdirSync(join(ws, 'packages/a/bundles'), { recursive: true });
    run(tgzSrc, process.execPath, 'pm', 'pack', '--destination', join(ws, 'packages/a/bundles'));
    write(join(ws, 'app.contract'), 'app OverrideOk\n');
    write(join(ws, '.gitignore'), 'node_modules/\npackages/*/node_modules/\n');
    write(join(ws, 'valid-foo/package.json'), '{"name":"foo","version":"1.0.0"}\n');
    write(join(ws, 'valid-dep/package.json'), '{"name":"dep","version":"1.0.0"}\n');
    const overrideMap = field === 'overrides'
      ? {
        'parent@^1.0.0': { foo: 'file:./valid-foo' },
        'm@1.0.0/dep': 'catalog:',
        unused: 'link:unused',
        other: { bar: 'bundles/bar-1.0.0.tgz' },
      }
      : {
        'parent@^1.0.0/foo': 'file:./valid-foo',
        'm@1.0.0/dep': 'catalog:',
        unused: 'link:unused',
        'other/bar': 'bundles/bar-1.0.0.tgz',
      };
    write(join(ws, 'package.json'), JSON.stringify({
      name: 'ws',
      private: true,
      workspaces: ['packages/*'],
      catalog: { m: 'link:unused', dep: 'file:./valid-dep' },
      peerDependencies: { 'opt-peer': 'link:unused' },
      peerDependenciesMeta: { 'opt-peer': { optional: true } },
      [field]: overrideMap,
    }));
    write(join(ws, 'packages/parent/package.json'), JSON.stringify({
      name: 'parent',
      version: '1.2.3',
      dependencies: { foo: '/absent/foo' },
      peerDependencies: { 'member-opt-peer': 'link:unused' },
      peerDependenciesMeta: { 'member-opt-peer': { optional: true } },
    }));
    write(join(ws, 'packages/m/package.json'), JSON.stringify({
      name: 'm',
      version: '1.0.0',
      dependencies: { dep: '^1.0.0' },
    }));
    write(join(ws, 'packages/a/package.json'), JSON.stringify({
      name: 'a',
      dependencies: { bar: 'bundles/bar-1.0.0.tgz' },
    }));
    run(ws, process.execPath, 'install');
    for (const member of ['parent', 'm', 'a']) rmSync(join(ws, `packages/${member}/node_modules`), { recursive: true, force: true });
    git(ws, 'init', '-q'); commit(ws, field);
    const app = { name: 'test', dir: ws, workspace: ws, manifest: {} };
    const snap = snapshotOf(app, { compiler }, exact);
    try {
      expect(snap.dirty).toBe(false);
      const cap = materializeSnapshot(snap, join(root, `run-${field}`), app);
      for (const rel of [
        'packages/parent/node_modules/foo/package.json',
        'packages/m/node_modules/dep/package.json',
        'node_modules/bar/package.json',
      ]) {
        const at = existsSync(join(cap.app.dir, rel)) ? join(cap.app.dir, rel) : join(cap.app.dir, 'packages/a', rel);
        expect(existsSync(at), `${field}: ${rel}`).toBe(true);
        expect(realpathSync(at).startsWith(cap.sourceRoot + sep)).toBe(true);
      }
      expect(existsSync(join(cap.app.dir, 'node_modules/opt-peer'))).toBe(false);
      expect(existsSync(join(cap.app.dir, 'node_modules/member-opt-peer'))).toBe(false);
    } finally { disposeSnapshot(snap); }
  }

  // 2. Unused root override without a lockfile also passes.
  const unusedNoLock = join(root, 'unused-no-lock');
  write(join(unusedNoLock, 'app.contract'), 'app UnusedNoLock\n');
  write(join(unusedNoLock, 'package.json'), JSON.stringify({ name: 'app', overrides: { unused: 'link:unused' } }));
  git(unusedNoLock, 'init', '-q'); commit(unusedNoLock);
  const unusedSnap = snapshotOf({ name: 'test', dir: unusedNoLock, workspace: unusedNoLock, manifest: {} }, { compiler }, exact);
  disposeSnapshot(unusedSnap);

  // 3. Refuse a slash-scoped catalog override when a workspace member selects it.
  for (const field of ['overrides', 'resolutions']) {
    const dir = join(root, `refuse-slash-catalog-${field}`);
    write(join(dir, 'app.contract'), 'app SlashRefuse\n');
    write(join(dir, 'package.json'), JSON.stringify({
      name: 'app',
      workspaces: ['packages/*'],
      dependencies: { m: '^1.0.0' },
      catalog: { dep: 'link:unused' },
      [field]: { 'm/dep': 'catalog:' },
    }));
    write(join(dir, 'packages/m/package.json'), '{"name":"m","version":"1.0.0","dependencies":{"dep":"^1.0.0"}}\n');
    git(dir, 'init', '-q'); commit(dir);
    expect(() => snapshotOf({ name: 'test', dir, workspace: dir, manifest: {} }, { compiler }, exact))
      .toThrow('would be read live after the snapshot');
  }

  // 4. A semver-range override that resolves to an absolute path is still refused even when bun.lock relativizes it,
  //    and a non-matching range override leaves `/absent/foo` refused.
  const absOv = join(root, 'refuse-abs-range-override');
  const liveDep = join(root, 'live-abs-dep');
  write(join(liveDep, 'package.json'), '{"name":"foo","version":"1.0.0"}\n');
  write(join(absOv, 'app.contract'), 'app AbsOv\n');
  write(join(absOv, '.gitignore'), 'node_modules/\npackages/*/node_modules/\n');
  write(join(absOv, 'package.json'), JSON.stringify({
    name: 'ws',
    private: true,
    workspaces: ['packages/*'],
    overrides: { 'parent@^1.0.0': { foo: `file:${liveDep}` } },
  }));
  write(join(absOv, 'packages/parent/package.json'), JSON.stringify({
    name: 'parent',
    version: '1.2.3',
    dependencies: { foo: '^1.0.0' },
  }));
  run(absOv, process.execPath, 'install');
  rmSync(join(absOv, 'packages/parent/node_modules'), { recursive: true, force: true });
  git(absOv, 'init', '-q'); commit(absOv);
  expect(() => snapshotOf({ name: 'test', dir: absOv, workspace: absOv, manifest: {} }, { compiler }, exact))
    .toThrow('would be read live after the snapshot');

  const missRange = join(root, 'refuse-miss-range');
  write(join(missRange, 'app.contract'), 'app MissRange\n');
  write(join(missRange, 'valid/package.json'), '{"name":"foo","version":"1.0.0"}\n');
  write(join(missRange, 'package.json'), JSON.stringify({
    name: 'ws',
    private: true,
    workspaces: ['packages/*'],
    overrides: { 'parent@^2.0.0': { foo: 'file:./valid' } },
  }));
  write(join(missRange, 'packages/parent/package.json'), JSON.stringify({
    name: 'parent',
    version: '1.2.3',
    dependencies: { foo: '/absent/foo' },
  }));
  git(missRange, 'init', '-q'); commit(missRange);
  expect(() => snapshotOf({ name: 'test', dir: missRange, workspace: missRange, manifest: {} }, { compiler }, exact))
    .toThrow('would be read live after the snapshot');

  // 5. A scoped override matching a registry package in `lock.packages` (metadata at `entry[2]`) resolves its
  //    tarball at the workspace root and refuses when that root archive is absent.
  const regTgz = join(root, 'reg-archive-check');
  const capRoot = join(regTgz, 'source'), capApp = join(capRoot, 'ws');
  mkdirSync(join(capApp, 'packages/a/bundles'), { recursive: true });
  run(tgzSrc, process.execPath, 'pm', 'pack', '--destination', join(capApp, 'packages/a/bundles'));
  write(join(capApp, 'package.json'), JSON.stringify({
    name: 'ws',
    private: true,
    workspaces: ['packages/*'],
    dependencies: { reg: '^1.0.0' },
    overrides: { 'reg@^1.0.0': { bar: 'bundles/bar-1.0.0.tgz' } },
  }));
  write(join(capApp, 'packages/a/package.json'), JSON.stringify({ name: 'a', dependencies: { bar: 'bundles/bar-1.0.0.tgz' } }));
  write(join(capApp, 'bun.lock'), JSON.stringify({
    lockfileVersion: 3,
    workspaces: {
      '': { name: 'ws', dependencies: { reg: '^1.0.0' } },
      'packages/a': { name: 'a', dependencies: { bar: 'bundles/bar-1.0.0.tgz' } },
    },
    overrides: { 'reg@^1.0.0': { bar: 'bundles/bar-1.0.0.tgz' } },
    packages: {
      a: ['a@workspace:packages/a'],
      reg: ['reg@1.2.3', '', { dependencies: { bar: '^1.0.0' } }, 'sha512-dummy'],
      'reg/bar': ['bar@bundles/bar-1.0.0.tgz', {}, 'sha512-dummy'],
    },
  }));
  expect(() => assertCapturedPackageDependencies(capApp, capRoot))
    .toThrow('a local package dependency missing from the captured snapshot');
  mkdirSync(join(capApp, 'bundles'), { recursive: true });
  run(tgzSrc, process.execPath, 'pm', 'pack', '--destination', join(capApp, 'bundles'));
  expect(() => assertCapturedPackageDependencies(capApp, capRoot)).not.toThrow();
}, 60000);

test('deploy uses the real cache path and refuses either path inside the app repository', () => {
  const root = mkdtempSync(join(fixture, 'cache-'));
  const app = join(root, 'app'), disk = join(root, 'disk');
  const linkKind = process.platform === 'win32' ? 'junction' : 'dir';
  const cache = home => defaultDeployCache([app], { XDG_CACHE_HOME: home });
  expect(spawnSync('git', ['init', '-q', app]).status).toBe(0);
  mkdirSync(disk);
  symlinkSync(disk, join(root, 'exact'), linkKind);
  expect(cache(root)).toBe(join(disk, 'deploy'));
  symlinkSync(disk, join(app, 'exact'), linkKind);
  expect(cache(app)).toBeNull();
  symlinkSync(mkdtempSync(join(app, 'inside-')), join(disk, 'deploy'), linkKind);
  expect(cache(root)).toBeNull();
});

test('sourcePaths escapes glob characters in app directory names (#2884)', () => {
  const repo = mkdtempSync(join(fixture, 'glob-root-'));
  const git = (...args) => {
    const res = spawnSync('git', ['-C', repo, ...args], { encoding: 'utf8' });
    expect(res.status, res.stderr).toBe(0);
    return res.stdout;
  };
  const bracketDir = join(repo, 'apps/demo[1]');
  const siblingDir = join(repo, 'apps/demo1');
  mkdirSync(join(bracketDir, 'target'), { recursive: true });
  mkdirSync(join(bracketDir, 'dist.stage-a1'), { recursive: true });
  mkdirSync(join(siblingDir, 'target'), { recursive: true });
  mkdirSync(join(siblingDir, 'dist.stage-a1'), { recursive: true });
  writeFileSync(join(bracketDir, 'app.contract'), 'component App\n  view\n    text "A"\n');
  writeFileSync(join(bracketDir, 'target/out.txt'), 'artifact\n');
  writeFileSync(join(bracketDir, 'dist.stage-a1/app.js'), 'staged\n');
  writeFileSync(join(siblingDir, 'target/keep.txt'), 'source\n');
  writeFileSync(join(siblingDir, 'dist.stage-a1/keep.js'), 'source\n');
  git('init', '-q');
  git('add', '-A');
  const app = { dir: bracketDir, workspace: bracketDir, manifest: { game: true } };
  const { pathspec } = sourcePaths(repo, app, repo);
  const listed = git('ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', ...pathspec).split('\0').filter(Boolean);
  expect(listed).not.toContain('apps/demo[1]/target/out.txt');
  expect(listed).not.toContain('apps/demo[1]/dist.stage-a1/app.js');
  expect(listed).toContain('apps/demo1/target/keep.txt');
  expect(listed).toContain('apps/demo1/dist.stage-a1/keep.js');
});

test('snapshotOf captures a third-repository file: package that supplies only a GPU surface', () => {
  const root = mkdtempSync(join(fixture, 'gpu-file-pkg-'));
  const compiler = stubCompiler();
  const git = (cwd, ...args) => {
    const res = spawnSync('git', ['-C', cwd, ...args], { encoding: 'utf8' });
    expect(res.status, res.stderr).toBe(0);
    return res.stdout;
  };
  const initRepo = (cwd) => {
    git(cwd, 'init', '-q');
    git(cwd, 'add', '-A');
    git(cwd, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'init');
  };
  const exact = join(root, 'exact');
  const appDir = join(root, 'app');
  const skyDir = join(root, 'sky');
  mkdirSync(exact, { recursive: true });
  mkdirSync(appDir, { recursive: true });
  mkdirSync(skyDir, { recursive: true });
  writeFileSync(join(exact, 'README.md'), 'exact\n');
  initRepo(exact);
  writeFileSync(join(skyDir, 'package.json'), JSON.stringify({ name: 'sky', version: '0.1.0' }) + '\n');
  writeFileSync(join(skyDir, 'exact.json'), JSON.stringify({ gpu: { crate: 'crate', surfaces: ['sky'] } }) + '\n');
  initRepo(skyDir);
  writeFileSync(join(appDir, 'app.contract'), 'component App\n  view\n    canvas surface=sky() width=100 height=100\n');
  writeFileSync(join(appDir, 'app.json'), JSON.stringify({ name: 'App', app: { id: 'com.exact.skyapp', name: 'App' } }) + '\n');
  writeFileSync(join(appDir, 'package.json'), JSON.stringify({ name: 'app', private: true, dependencies: { sky: 'file:../sky' } }) + '\n');
  const installed = spawnSync(process.execPath, ['install'], { cwd: appDir, encoding: 'utf8' });
  expect(installed.status, installed.stderr).toBe(0);
  writeFileSync(join(appDir, '.gitignore'), 'node_modules/\n');
  initRepo(appDir);
  const app = { name: 'app', dir: appDir, workspace: appDir, manifest: {} };
  const snapshot = snapshotOf(app, { compiler }, exact);
  try {
    expect(snapshot.sources.map((s) => s.repo)).toContain(realpathSync(skyDir));
    const materialized = materializeSnapshot(snapshot, join(root, 'run'), app);
    expect(existsSync(join(materialized.app.dir, 'node_modules', 'sky', 'exact.json'))).toBe(true);
  } finally {
    disposeSnapshot(snapshot);
  }
}, 60000);

test('snapshotOf gives two checkouts at the same commits the same id despite different .exact/checkout paths', () => {
  const compiler = stubCompiler();
  const git = (cwd, ...args) => {
    const res = spawnSync('git', ['-C', cwd, ...args], { encoding: 'utf8' });
    expect(res.status, res.stderr).toBe(0);
    return res.stdout;
  };
  const makeMachine = (label) => {
    const base = mkdtempSync(join(fixture, `machine-${label}-`));
    const exact = join(base, 'exact');
    const appDir = join(base, 'app');
    mkdirSync(exact, { recursive: true });
    mkdirSync(join(appDir, '.exact'), { recursive: true });
    writeFileSync(join(exact, 'README.md'), 'exact\n');
    writeFileSync(join(appDir, 'app.contract'), 'component App\n  view\n    text "ok"\n');
    writeFileSync(join(appDir, 'app.json'), JSON.stringify({ name: 'App', app: { id: 'com.exact.same', name: 'App' } }) + '\n');
    const commitEnv = {
      ...process.env,
      GIT_AUTHOR_DATE: '2026-12-01T00:00:00Z',
      GIT_COMMITTER_DATE: '2026-12-01T00:00:00Z',
    };
    const initFixed = (cwd) => {
      git(cwd, 'init', '-q');
      git(cwd, 'add', '-A');
      const res = spawnSync('git', ['-C', cwd, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'init'], { encoding: 'utf8', env: commitEnv });
      expect(res.status, res.stderr).toBe(0);
    };
    initFixed(exact);
    initFixed(appDir);
    symlinkSync(realpathSync(exact), join(appDir, '.exact/checkout'), process.platform === 'win32' ? 'junction' : 'dir');
    return { exact, appDir };
  };
  const a = makeMachine('a');
  const b = makeMachine('b');
  const snapA = snapshotOf({ name: 'app', dir: a.appDir, workspace: a.appDir, manifest: {} }, { compiler }, a.exact);
  const snapB = snapshotOf({ name: 'app', dir: b.appDir, workspace: b.appDir, manifest: {} }, { compiler }, b.exact);
  try {
    expect(snapA.dirty).toBe(false);
    expect(snapB.dirty).toBe(false);
    expect(snapA.id).toBe(snapB.id);
    expect(snapA.sources.map((s) => s.workingSha256)).toEqual(snapB.sources.map((s) => s.workingSha256));
  } finally {
    disposeSnapshot(snapA);
    disposeSnapshot(snapB);
  }
}, 60000);
