// Root-named fs.watch events in the JS dev loop (host/web-js/dev.mjs):
// an event naming the watched directory itself (e.g. `host/web-js` -> `web-js`)
// is treated as a nameless scan so nothing rebuilds unless an actual input moved.
import { afterEach, expect, test } from 'bun:test';
import { lstatSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { findMovedInput } from '../web/dev-watch.mjs';
import { createCargoWatcher, earlyEventMoved, normalizeWatchName, resolveWatchEvent } from './dev-incremental.mjs';

const temps = [];
afterEach(() => {
  while (temps.length) rmSync(temps.pop(), { recursive: true, force: true });
});

function makeDir(prefix) {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
}

function movedSince(path, since) {
  try {
    const entry = lstatSync(path);
    const now = Date.now() + 1;
    const stats = entry.isSymbolicLink() ? [entry, statSync(path)] : [entry];
    return stats.some(s => [s.mtimeMs, s.ctimeMs].some(t => t >= since && t <= now));
  } catch {
    return true;
  }
}

function makeBaseOpts(dir, overrides = {}) {
  return {
    base: dir,
    rawName: null,
    fresh: true,
    only: null,
    scanRoot: dir,
    since: Date.now() + 50,
    appDir: false,
    appRoot: dir,
    ignored: () => false,
    isFrameOnly: () => false,
    backendFile: () => false,
    backendMovedCheck: () => false,
    movedSince,
    findMovedInput,
    presentSources: new Set(),
    skipDir: () => false,
    known: () => false,
    ...overrides,
  };
}

test('a watch event naming the watched directory itself triggers no build when no input moved', () => {
  const root = makeDir('exact-watch-root-');
  const dir = join(root, 'web-js');
  mkdirSync(dir);
  const file = join(dir, 'app.contract');
  writeFileSync(file, 'component App\n  view\n    text "hi"\n');
  // Capture `since` strictly after file creation (avoiding utimesSync bumping ctime).
  const since = Date.now() + 50;

  expect(normalizeWatchName(dir, 'web-js')).toBeNull();
  // `resolve(dir, 'web-js')` does not exist; `movedSince` would treat it as moved if not normalized.
  expect(movedSince(resolve(dir, 'web-js'), since)).toBe(true);
  expect(resolveWatchEvent(makeBaseOpts(dir, { rawName: 'web-js', since }))).toBeNull();
  // Package-tree watcher (`fresh: false`) also ignores a root-named event when nothing moved.
  expect(resolveWatchEvent(makeBaseOpts(dir, { rawName: 'web-js', fresh: false, since }))).toBeNull();
  // Startup earlyWatch ignores a root-named event when nothing moved.
  expect(earlyEventMoved(dir, 'web-js', since, {
    input: () => true,
    skipped: /^$/,
    movedSince,
    findMovedInput,
  })).toBe(false);
});

test('a root-named watch event still triggers a build when an input inside the root moved', () => {
  const root = makeDir('exact-watch-moved-');
  const dir = join(root, 'web-js');
  mkdirSync(dir);
  const file = join(dir, 'app.contract');
  writeFileSync(file, 'component App\n  view\n    text "hi"\n');
  const since = Date.now() - 1_000;

  const hit = resolveWatchEvent(makeBaseOpts(dir, { rawName: 'web-js', since }));
  expect(hit).not.toBeNull();
  expect(hit.name).toBe('app.contract');
  expect(hit.path).toBe(file);

  expect(earlyEventMoved(dir, 'web-js', since, {
    input: () => true,
    skipped: /^$/,
    movedSince,
    findMovedInput,
  })).toBe(true);
});

test('a real entry or deleted known source sharing the root basename is preserved', () => {
  const root = makeDir('exact-watch-same-');
  const dir = join(root, 'widget');
  mkdirSync(dir);
  const real = join(dir, 'widget');
  writeFileSync(real, 'x');
  const since = Date.now() - 1_000;

  // Existing file `<dir>/<basename>` stays named and triggers.
  expect(normalizeWatchName(dir, 'widget')).toBe('widget');
  const hit = resolveWatchEvent(makeBaseOpts(dir, { rawName: 'widget', since }));
  expect(hit).toEqual({ name: 'widget', path: real, backendMoved: false });

  // Deleted known compiler input `<dir>/<basename>` stays named and triggers.
  rmSync(real);
  expect(normalizeWatchName(dir, 'widget', { known: p => p === real })).toBe('widget');
  const gone = resolveWatchEvent(makeBaseOpts(dir, {
    rawName: 'widget',
    since,
    known: p => p === real,
  }));
  expect(gone).toEqual({ name: 'widget', path: real, backendMoved: false });

  // Single-file watcher (`only`) never strips its watched filename.
  const only = join(dir, 'index.html');
  expect(normalizeWatchName(dir, 'index.html', { only })).toBe('index.html');
});

test('createCargoWatcher forwards a root-named event as nameless instead of dropping it', () => {
  const root = makeDir('exact-watch-cargo-');
  const dir = join(root, 'crate-a');
  mkdirSync(dir);
  const seen = [];
  let listener = null;
  const watchCargo = createCargoWatcher({
    packages: new Set(),
    watchers: [],
    watch: (_path, _opts, cb) => { listener = cb; return { close() {} }; },
    changed: () => (_event, name) => seen.push(name),
    skipped: /^$/,
    compilerInput: () => false,
  });
  watchCargo([dir], p => p);
  expect(listener).not.toBeNull();
  listener('rename', 'crate-a');
  expect(seen).toEqual([null]);
});
