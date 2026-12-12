// Narrowed `bun.lock` + root `package.json` dependency-graph projection for web WASM `bake.json` receipts
// (#3305): only the build toolchain packages and the app's own declared dependencies contribute to `binary.sha256`,
// so bumping an unrelated workspace package does not churn receipts for apps that do not depend on it.
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

const DEP_FIELDS = ['dependencies', 'optionalDependencies', 'peerDependencies'];

function canonical(value) {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (value && typeof value === 'object') {
    return `{${Object.keys(value).sort().map(k => `${JSON.stringify(k)}:${canonical(value[k])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function parseLock(text) {
  if (typeof Bun !== 'undefined' && typeof Bun.JSONC?.parse === 'function') return Bun.JSONC.parse(text);
  return JSON.parse(text.replace(/,(\s*[}\]])/g, '$1'));
}

function readJson(path) {
  return existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) : null;
}

/** Package names in the root lockfile that a web WASM bake for `app` actually depends on. */
export function webLockSeeds({ app, root, compat, bundleGraph, usedPackages = [] }) {
  const seeds = new Set(['rolldown']);
  const hasAppTs = existsSync(resolve(app.dir, 'app.ts'));
  if (hasAppTs) seeds.add('typescript');
  if (hasAppTs || /^\s*(?:fs\.|sqlite\.)/m.test(compat?.inputs?.grantCeiling ?? '')) {
    seeds.add('@sqlite.org/sqlite-wasm');
  }
  if (Object.values(app.manifest?.typescript?.sources ?? {}).some(p => /(?:^|\/)snapback4(?:\/|$)/.test(p))) {
    seeds.add('snapback4');
  }
  for (const name of [...Object.keys(app.manifest?.packages ?? {}), ...Object.values(bundleGraph?.extensions ?? {}), ...usedPackages]) {
    if (typeof name === 'string' && name) seeds.add(name);
  }
  const rootManifest = resolve(root, 'package.json');
  for (let dir = resolve(app.dir); ; dir = dirname(dir)) {
    const candidate = resolve(dir, 'package.json');
    if (candidate === rootManifest) break;
    if (existsSync(candidate)) {
      const pkg = readJson(candidate);
      for (const field of DEP_FIELDS) {
        for (const name of Object.keys(pkg?.[field] ?? {})) seeds.add(name);
      }
      break;
    }
    if (dirname(dir) === dir) break;
  }
  return [...seeds].sort();
}

/** Transitive projection of `lockPath` (`bun.lock`) and its sibling `package.json` reachable from `seeds`. */
export function webLockProjection(lockPath, seeds) {
  const lock = parseLock(readFileSync(lockPath, 'utf8'));
  const manifest = readJson(resolve(dirname(lockPath), 'package.json')) ?? {};
  const lockPackages = lock.packages ?? {}, lockWorkspaces = lock.workspaces ?? {};
  const workspaceByName = new Map();
  for (const [wsPath, ws] of Object.entries(lockWorkspaces)) {
    if (wsPath && ws?.name) workspaceByName.set(ws.name, wsPath);
  }
  const seen = new Set(), queue = [...new Set(seeds)].sort();
  const packages = {}, workspaces = {};
  const enqueueDeps = (obj) => {
    if (!obj || typeof obj !== 'object') return;
    const optionalPeers = new Set(Array.isArray(obj.optionalPeers) ? obj.optionalPeers : []);
    for (const field of DEP_FIELDS) {
      for (const dep of Object.keys(obj[field] ?? {})) {
        if (field === 'peerDependencies' && optionalPeers.has(dep)) continue;
        if (!seen.has(dep)) queue.push(dep);
      }
    }
  };
  while (queue.length) {
    const name = queue.shift();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    const entry = lockPackages[name];
    if (entry !== undefined) {
      packages[name] = entry;
      if (typeof entry[0] === 'string') {
        const at = entry[0].indexOf('@workspace:');
        if (at > 0) {
          const wsPath = entry[0].slice(at + '@workspace:'.length);
          if (lockWorkspaces[wsPath] !== undefined) {
            workspaces[wsPath] = lockWorkspaces[wsPath];
            enqueueDeps(lockWorkspaces[wsPath]);
          }
        }
      }
      enqueueDeps(entry[2]);
    } else if (workspaceByName.has(name)) {
      const wsPath = workspaceByName.get(name);
      workspaces[wsPath] = lockWorkspaces[wsPath];
      enqueueDeps(lockWorkspaces[wsPath]);
    }
    const prefix = `${name}/`;
    for (const key of Object.keys(lockPackages)) {
      if (key.startsWith(prefix) && !seen.has(key)) queue.push(key);
    }
  }
  const rootSpecs = {};
  for (const seed of [...new Set(seeds)].sort()) {
    for (const field of ['dependencies', 'devDependencies', 'optionalDependencies']) {
      if (manifest[field]?.[seed] !== undefined) {
        (rootSpecs[field] ??= {})[seed] = manifest[field][seed];
      }
    }
  }
  const overrides = {};
  for (const [name, value] of Object.entries(manifest.overrides ?? {})) {
    if (seen.has(name)) overrides[name] = value;
  }
  const lockOverrides = {};
  for (const [name, value] of Object.entries(lock.overrides ?? {})) {
    if (seen.has(name)) lockOverrides[name] = value;
  }
  return {
    lockfileVersion: lock.lockfileVersion ?? null,
    configVersion: lock.configVersion ?? null,
    packageManager: manifest.packageManager ?? null,
    engines: manifest.engines ?? null,
    rootSpecs,
    ...(Object.keys(overrides).length ? { overrides } : {}),
    ...(Object.keys(lockOverrides).length ? { lockOverrides } : {}),
    workspaces,
    packages,
  };
}

export function webLockDigest(lockPath, seeds) {
  return createHash('sha256').update(canonical(webLockProjection(lockPath, seeds))).digest('hex');
}

export function webLockInventory({ app, root, compat, bundleGraph, usedPackages = [], nameOf }) {
  const path = resolve(root, 'bun.lock');
  const seeds = webLockSeeds({ app, root, compat, bundleGraph, usedPackages });
  return { kind: 'web-lock', name: nameOf(path), path, identity: { seeds, sha256: webLockDigest(path, seeds) } };
}

export function webLockInputChanged(lockPath, identity) {
  try {
    return webLockDigest(lockPath, identity.seeds ?? []) !== identity.sha256;
  } catch {
    return true;
  }
}
