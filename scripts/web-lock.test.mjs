import { test, expect } from 'bun:test';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { webLockDigest, webLockInputChanged, webLockInventory, webLockProjection, webLockSeeds } from './web-lock.mjs';
import { pendingBuildInputs } from './app.mjs';
import { binaryInputChanges } from './publisher.mjs';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function writeWorkspaceFixture(root, { mapsVersion = '1.0.0', rolldownVersion = '1.2.9', oxcVersion = '0.150.0', undiciVersion = '8.12.2', playwrightVersion = '1.65.1', extraWorkspace = null } = {}) {
  const pkg = {
    name: 'exact2',
    private: true,
    packageManager: 'bun@1.4.2',
    engines: { bun: '>=1.4.2' },
    workspaces: ['packages/*'],
    devDependencies: {
      '@sqlite.org/sqlite-wasm': '3.54.1-build1',
      'playwright-core': playwrightVersion,
      rolldown: rolldownVersion,
      snapback4: '0.4.33',
      typescript: '7.0.2',
    },
    overrides: { undici: undiciVersion },
    dependencies: {
      '@exact/maps': 'workspace:*',
      '@exact/camera': 'workspace:*',
      ...(extraWorkspace ? { [extraWorkspace]: 'workspace:*' } : {}),
    },
  };
  const lock = {
    lockfileVersion: 1,
    configVersion: 0,
    workspaces: {
      '': { name: 'exact2', dependencies: pkg.dependencies, devDependencies: pkg.devDependencies },
      'packages/maps': { name: '@exact/maps', version: mapsVersion },
      'packages/camera': { name: '@exact/camera', version: '1.0.0' },
      ...(extraWorkspace ? { [`packages/${extraWorkspace.split('/')[1]}`]: { name: extraWorkspace, version: '1.0.0' } } : {}),
    },
    overrides: { undici: undiciVersion },
    packages: {
      '@exact/maps': ['@exact/maps@workspace:packages/maps'],
      '@exact/camera': ['@exact/camera@workspace:packages/camera'],
      ...(extraWorkspace ? { [extraWorkspace]: [`${extraWorkspace}@workspace:packages/${extraWorkspace.split('/')[1]}`] } : {}),
      '@oxc-project/types': [`@oxc-project/types@${oxcVersion}`, '', {}, `sha512-oxc-${oxcVersion}`],
      '@sqlite.org/sqlite-wasm': ['@sqlite.org/sqlite-wasm@3.54.1-build1', '', {}, 'sha512-sqlite'],
      'playwright-core': [`playwright-core@${playwrightVersion}`, '', {}, `sha512-pw-${playwrightVersion}`],
      rolldown: [`rolldown@${rolldownVersion}`, '', { dependencies: { '@oxc-project/types': `=${oxcVersion}` } }, `sha512-rd-${rolldownVersion}`],
      snapback4: ['snapback4@0.4.33', '', { dependencies: { undici: '8.11.2' }, peerDependencies: { 'playwright-core': '>=1.55.1 <2' }, optionalPeers: ['playwright-core'] }, 'sha512-sb4'],
      typescript: ['typescript@7.0.2', '', {}, 'sha512-ts'],
      undici: [`undici@${undiciVersion}`, '', {}, `sha512-undici-${undiciVersion}`],
    },
  };
  writeFileSync(join(root, 'package.json'), JSON.stringify(pkg, null, 2) + '\n');
  writeFileSync(join(root, 'bun.lock'), JSON.stringify(lock, null, 2) + '\n');
}

test('webLockSeeds narrows root bun.lock to toolchain and app dependencies (#3305)', () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-weblock-seeds-'));
  try {
    writeWorkspaceFixture(root);
    const plain = join(root, 'apps/plain');
    mkdirSync(plain, { recursive: true });
    expect(webLockSeeds({
      app: { dir: plain, manifest: {} },
      root,
      compat: { inputs: { grantCeiling: '' } },
      bundleGraph: { extensions: {} },
    })).toEqual(['rolldown']);

    const rich = join(root, 'apps/rich');
    mkdirSync(rich, { recursive: true });
    writeFileSync(join(rich, 'app.ts'), 'export const grants = "";\n');
    writeFileSync(join(rich, 'package.json'), JSON.stringify({ dependencies: { '@exact/camera': 'workspace:*' } }));
    expect(webLockSeeds({
      app: { dir: rich, manifest: { packages: { '@exact/maps': {} }, typescript: { sources: { snapback4: '../snapback4/ts' } } } },
      root,
      compat: { inputs: { grantCeiling: 'fs.read app:/' } },
      bundleGraph: { extensions: { maps: '@exact/maps' } },
      usedPackages: ['@exact/reading'],
    })).toEqual(['@exact/camera', '@exact/maps', '@exact/reading', '@sqlite.org/sqlite-wasm', 'rolldown', 'snapback4', 'typescript']);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('bumping an unrelated workspace package in bun.lock keeps web-lock digest stable while app deps invalidate it (#3305)', () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-weblock-digest-'));
  try {
    writeWorkspaceFixture(root);
    const lockPath = join(root, 'bun.lock');
    const plainApp = { dir: join(root, 'apps/plain'), manifest: {} };
    const mapsApp = { dir: join(root, 'apps/maps'), manifest: { packages: { '@exact/maps': {} } } };
    const sb4App = { dir: join(root, 'apps/sb4'), manifest: { typescript: { sources: { snapback4: '../snapback4/ts' } } } };
    for (const a of [plainApp, mapsApp, sb4App]) mkdirSync(a.dir, { recursive: true });

    const nameOf = (p) => `exact/${resolve(p).slice(resolve(root).length + 1)}`;
    const plainInv = webLockInventory({ app: plainApp, root, compat: { inputs: {} }, bundleGraph: { extensions: {} }, nameOf });
    const mapsInv = webLockInventory({ app: mapsApp, root, compat: { inputs: {} }, bundleGraph: { extensions: { maps: '@exact/maps' } }, nameOf });
    const sb4Inv = webLockInventory({ app: sb4App, root, compat: { inputs: {} }, bundleGraph: { extensions: {} }, nameOf });

    // 1. Bumping @exact/maps and adding a new unrelated workspace package leaves plainApp and sb4App untouched,
    // while mapsApp invalidates.
    writeWorkspaceFixture(root, { mapsVersion: '1.0.1', extraWorkspace: '@exact/extra' });
    expect(webLockInputChanged(lockPath, plainInv.identity)).toBe(false);
    expect(webLockDigest(lockPath, plainInv.identity.seeds)).toBe(plainInv.identity.sha256);
    expect(webLockInputChanged(lockPath, sb4Inv.identity)).toBe(false);
    expect(webLockInputChanged(lockPath, mapsInv.identity)).toBe(true);

    // 2. Bumping an optional peer (playwright-core) leaves even a snapback4 app untouched.
    writeWorkspaceFixture(root, { playwrightVersion: '1.66.0' });
    expect(webLockProjection(lockPath, sb4Inv.identity.seeds).packages['playwright-core']).toBeUndefined();
    expect(webLockInputChanged(lockPath, sb4Inv.identity)).toBe(false);

    // 3. Bumping undici (dependency + override of snapback4) invalidates sb4App, not plainApp.
    writeWorkspaceFixture(root, { undiciVersion: '8.13.0' });
    expect(webLockInputChanged(lockPath, plainInv.identity)).toBe(false);
    expect(webLockInputChanged(lockPath, sb4Inv.identity)).toBe(true);

    // 4. Bumping a transitive dep of rolldown (@oxc-project/types) invalidates all web apps.
    writeWorkspaceFixture(root, { oxcVersion: '0.151.0' });
    expect(webLockInputChanged(lockPath, plainInv.identity)).toBe(true);
    expect(webLockInputChanged(lockPath, mapsInv.identity)).toBe(true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('pendingBuildInputs and binaryInputChanges evaluate web-lock inventory rows', () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-weblock-inputs-'));
  try {
    writeWorkspaceFixture(root);
    const appDir = join(root, 'apps/plain');
    mkdirSync(appDir, { recursive: true });
    const lockPath = join(root, 'bun.lock');
    const inv = webLockInventory({
      app: { dir: appDir, manifest: {} },
      root,
      compat: { inputs: {} },
      bundleGraph: { extensions: {} },
      nameOf: () => 'exact/bun.lock',
    });
    const build = {
      binary: {
        inputs: [],
        missing: [],
        directories: [],
        watchOutputs: [],
        inventories: [inv],
      },
      compat: { inputs: { platform: 'web' } },
    };

    // Unrelated workspace bump -> no pending build input.
    writeWorkspaceFixture(root, { mapsVersion: '2.0.0' });
    expect(pendingBuildInputs(build)).toEqual([]);

    // Toolchain dep bump -> pendingBuildInputs reports exact/bun.lock.
    writeWorkspaceFixture(root, { rolldownVersion: '1.3.0' });
    expect(pendingBuildInputs(build)).toEqual(['exact/bun.lock']);

    // Verify publisher's binaryInputChanges recognises kind: 'web-lock' against the real checkout bun.lock.
    const realRoot = resolve(import.meta.dir, '..');
    const realLock = resolve(realRoot, 'bun.lock');
    const realSeeds = ['rolldown'];
    const realIdentity = { seeds: realSeeds, sha256: webLockDigest(realLock, realSeeds) };
    const metadata = { host: {}, icons: [], delivery: {}, store: { L: '0' }, keys: {} };
    const compat = { target: 'wasm32-unknown-unknown', delivery: {}, inputs: { platform: 'web', store: { L: '0' }, keys: {} } };
    const app = { dir: appDir, target: join(appDir, 'target'), manifest: { host: { web: {} } } };
    const evidence = (identity) => ({
      version: 1,
      metadata,
      files: [],
      directories: [],
      absent: [],
      links: [],
      inventories: [{ root: 'exact', path: 'bun.lock', kind: 'web-lock', identity }],
    });
    const bytes = Buffer.from(JSON.stringify(evidence(realIdentity)));
    expect(binaryInputChanges(bytes, app, compat, [], evidence(realIdentity))).toEqual([]);
    const stale = { seeds: realSeeds, sha256: sha256(readFileSync(realLock)) };
    expect(binaryInputChanges(bytes, app, compat, [], evidence(stale))).toEqual(['exact/bun.lock']);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
