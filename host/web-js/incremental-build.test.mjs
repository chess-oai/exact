// Incremental web-build and JS dev loop tests (#3706): byte-for-byte output
// parity against `EXACT_NO_CACHE=1` across every input class, corrupt-cache
// recovery across all cache buckets, `EXACT_NO_CACHE=1` bypass, warm dev
// worker multi-edit + error recovery + clean teardown, and cargo watcher dedup.

import { afterEach, expect, test } from 'bun:test';
import {
  existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync,
  rmSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runBuild } from './build.mjs';
import { createBuildCache } from './build-cache.mjs';
import { build as devBuild } from './dev.mjs';
import { createCargoWatcher, stopBuildWorker } from './dev-incremental.mjs';
import { resolveApp } from '../../scripts/app.mjs';
import { launch } from '../../scripts/tools.mjs';
import { webCompiler } from './module.mjs';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

const temps = [];
function makeTemp(prefix) {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
}

afterEach(async () => {
  await stopBuildWorker();
  for (const dir of temps.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function resolveCompiler() {
  if (process.env.EXACT_WEB_COMPILER && existsSync(process.env.EXACT_WEB_COMPILER)) {
    return launch(process.env.EXACT_WEB_COMPILER);
  }
  const hostDev = resolve(ROOT, 'target/host-dev/exact-web-js');
  if (existsSync(hostDev)) return launch(hostDev);
  return webCompiler({ sayKept() {} });
}

function snapshotTree(dir, { ignore = new Set(['.gen', '.exact-build.json', '.exact-dev-logic.json']) } = {}) {
  const out = new Map();
  const walk = (cur, rel = '') => {
    for (const entry of readdirSync(cur, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (ignore.has(entry.name)) continue;
      const full = join(cur, entry.name);
      const next = rel ? `${rel}/${entry.name}` : entry.name;
      if (entry.isDirectory()) walk(full, next);
      else out.set(next, readFileSync(full));
    }
  };
  walk(dir);
  return out;
}

function expectSameOutput(actualDir, expectedDir, label) {
  const actual = snapshotTree(actualDir);
  const expected = snapshotTree(expectedDir);
  expect([...actual.keys()], `${label}: file list`).toEqual([...expected.keys()]);
  for (const [rel, bytes] of expected) {
    expect(actual.get(rel).equals(bytes), `${label}: byte parity for ${rel}`).toBe(true);
  }
}

async function runBuildQuiet(args, { appDir, cacheDir, noCache = false, compiler }) {
  const saved = {
    EXACT_APP_DIR: process.env.EXACT_APP_DIR,
    EXACT_WEB_CACHE_DIR: process.env.EXACT_WEB_CACHE_DIR,
    EXACT_NO_CACHE: process.env.EXACT_NO_CACHE,
    SOURCE_DATE_EPOCH: process.env.SOURCE_DATE_EPOCH,
  };
  const origOut = process.stdout.write;
  const origErr = process.stderr.write;
  let captured = '';
  process.env.EXACT_APP_DIR = appDir;
  process.env.EXACT_WEB_CACHE_DIR = cacheDir;
  process.env.SOURCE_DATE_EPOCH = '1700000000';
  if (noCache) process.env.EXACT_NO_CACHE = '1';
  else delete process.env.EXACT_NO_CACHE;

  process.stdout.write = chunk => { captured += String(chunk); return true; };
  process.stderr.write = chunk => { captured += String(chunk); return true; };
  try {
    const cache = createBuildCache(ROOT, process.env);
    await runBuild(args, { inProcess: true, cache, compiler, provenance: [null, null] });
    return { ok: true, log: captured };
  } catch (err) {
    return { ok: false, error: err, log: captured };
  } finally {
    process.stdout.write = origOut;
    process.stderr.write = origErr;
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}

function writeRichApp(appDir, {
  title = 'IncApp',
  leafText = 'Leaf v1',
  sharedText = 'Shared v1',
  accent = '#2563eb',
  enGreeting = 'Hello',
  frGreeting = null,
  helperReply = 'from-helper-v1',
  appTsExtra = '',
  withExtra = false,
} = {}) {
  mkdirSync(join(appDir, 'strings'), { recursive: true });
  writeFileSync(join(appDir, 'app.json'), JSON.stringify({
    name: 'inc',
    app: { id: 'dev.exact.inc', name: title },
  }));
  writeFileSync(join(appDir, 'app.forma'), `forma inc\n\ntheme\n  surface.card = light-dark(#f1f3f5, ${accent})\n`);
  writeFileSync(join(appDir, 'strings/en.json'), JSON.stringify({ greeting: enGreeting }));
  if (frGreeting !== null) {
    writeFileSync(join(appDir, 'strings/fr.json'), JSON.stringify({ greeting: frGreeting }));
  } else {
    rmSync(join(appDir, 'strings/fr.json'), { force: true });
  }
  writeFileSync(join(appDir, 'shared.contract'), `component Shared\n  view\n    text "${sharedText}"\n`);
  writeFileSync(join(appDir, 'leaf.contract'), `component Leaf\n  view\n    column background-color="surface.card"\n      text "${leafText}"\n`);
  if (withExtra) {
    writeFileSync(join(appDir, 'extra.contract'), `component Extra\n  view\n    text "Extra module"\n`);
  } else {
    rmSync(join(appDir, 'extra.contract'), { force: true });
  }
  const extraUse = withExtra ? 'use Extra from "./extra.contract"\n' : '';
  const extraCall = withExtra ? '      Extra()\n' : '';
  writeFileSync(join(appDir, 'app.contract'), [
    'use Shared from "./shared.contract"',
    'use Leaf from "./leaf.contract"',
    extraUse.trimEnd(),
    'component App',
    '  resource loaded = note() as shape string',
    '  view',
    '    column',
    '      text t("greeting")',
    '      text loaded',
    '      Shared()',
    '      Leaf()',
    extraCall.trimEnd(),
  ].filter(Boolean).join('\n') + '\n');
  writeFileSync(join(appDir, 'helper.ts'), `export function formatNote(): string {\n  return ${JSON.stringify(helperReply)};\n}\n`);
  writeFileSync(join(appDir, 'app.ts'), [
    "import { formatNote } from './helper';",
    "import type { TypeScriptAnswer } from './app.contract.d.ts';",
    "export const grants = 'net.fetch https://example.com';",
    'export const answer: TypeScriptAnswer = (_source: string) => formatNote();',
    appTsExtra,
  ].join('\n') + '\n');
}

test('web-build caches match EXACT_NO_CACHE=1 byte-for-byte across every input edit', async () => {
  const compiler = resolveCompiler();
  const dir = makeTemp('exact-inc-parity-');
  const appDir = join(dir, 'app');
  const cacheDir = join(dir, 'cache');
  mkdirSync(appDir, { recursive: true });

  const state = {
    title: 'IncApp',
    leafText: 'Leaf v1',
    sharedText: 'Shared v1',
    accent: '#2563eb',
    enGreeting: 'Hello',
    frGreeting: null,
    helperReply: 'from-helper-v1',
    appTsExtra: '',
    withExtra: false,
  };

  let step = 0;
  const checkStep = async (label) => {
    step++;
    const outCached = join(dir, `out-cached-${step}`);
    const outCold = join(dir, `out-cold-${step}`);
    const rCached = await runBuildQuiet(['--out', outCached, '--render', 'none'], { appDir, cacheDir, compiler });
    expect(rCached.ok, `${label} cached build failed: ${rCached.error?.message}\n${rCached.log}`).toBe(true);
    const rCold = await runBuildQuiet(['--out', outCold, '--render', 'none'], { appDir, cacheDir, noCache: true, compiler });
    expect(rCold.ok, `${label} cold build failed: ${rCold.error?.message}\n${rCold.log}`).toBe(true);
    expectSameOutput(outCached, outCold, label);
  };

  writeRichApp(appDir, state);
  await checkStep('initial cold-to-cache');
  await checkStep('unchanged warm hit');

  state.leafText = 'Leaf v2';
  writeRichApp(appDir, state);
  await checkStep('leaf .contract edit');

  state.sharedText = 'Shared v2';
  writeRichApp(appDir, state);
  await checkStep('shared .contract edit');

  state.accent = '#16a34a';
  writeRichApp(appDir, state);
  await checkStep('app.forma edit');

  state.enGreeting = 'Welcome';
  state.frGreeting = 'Bonjour';
  writeRichApp(appDir, state);
  await checkStep('strings edit + add fr.json');

  state.frGreeting = null;
  writeRichApp(appDir, state);
  await checkStep('strings delete fr.json');

  state.title = 'IncApp Renamed';
  writeRichApp(appDir, state);
  await checkStep('app.json edit');

  state.helperReply = 'from-helper-v2';
  writeRichApp(appDir, state);
  await checkStep('imported helper.ts edit');

  // A TypeScript type error must fail cleanly and never poison the cache.
  state.appTsExtra = 'const broken: number = "not-a-number";';
  writeRichApp(appDir, state);
  const bad = await runBuildQuiet(['--out', join(dir, 'out-bad'), '--render', 'none'], { appDir, cacheDir, compiler });
  expect(bad.ok).toBe(false);

  state.appTsExtra = '';
  state.withExtra = true;
  writeRichApp(appDir, state);
  await checkStep('add imported extra.contract');

  state.withExtra = false;
  writeRichApp(appDir, state);
  await checkStep('remove imported extra.contract');
}, 180_000);

test('corrupt cache entries in every bucket recover cleanly with byte-identical output', async () => {
  const compiler = resolveCompiler();
  const dir = makeTemp('exact-inc-corrupt-');
  const appDir = join(dir, 'app');
  const cacheDir = join(dir, 'cache');
  mkdirSync(appDir, { recursive: true });
  writeRichApp(appDir);

  const seed = await runBuildQuiet(['--out', join(dir, 'out-seed'), '--render', 'none'], { appDir, cacheDir, compiler });
  expect(seed.ok, `seed failed: ${seed.log}`).toBe(true);

  const buckets = ['writers', 'page-style', 'host-modules', 'grants', 'typecheck', 'plans'];
  for (const bucket of buckets) {
    const bucketDir = join(cacheDir, bucket);
    expect(existsSync(bucketDir), `bucket ${bucket} should be populated`).toBe(true);
    const entries = readdirSync(bucketDir);
    expect(entries.length, `bucket ${bucket} should be non-empty`).toBeGreaterThan(0);
    for (const name of entries) {
      const full = join(bucketDir, name);
      if (bucket === 'plans') {
        // Corrupt a nested output file inside files/ without touching _meta.json.
        const filesDir = join(full, 'files');
        if (existsSync(filesDir)) {
          const first = readdirSync(filesDir).find(f => f.endsWith('.js') || f.endsWith('.json'));
          if (first) writeFileSync(join(filesDir, first), '<<<TRUNCATED');
        }
      } else if (bucket === 'typecheck') {
        const appTs = join(full, 'stage', 'app.ts');
        if (existsSync(appTs)) writeFileSync(appTs, '<<<CORRUPT');
      } else {
        writeFileSync(full, '{"v":1,"truncated":');
      }
    }
  }

  const outRecovered = join(dir, 'out-recovered');
  const outCold = join(dir, 'out-cold');
  const rRec = await runBuildQuiet(['--out', outRecovered, '--render', 'none'], { appDir, cacheDir, compiler });
  expect(rRec.ok, `recovery build failed: ${rRec.log}`).toBe(true);
  const rCold = await runBuildQuiet(['--out', outCold, '--render', 'none'], { appDir, cacheDir, noCache: true, compiler });
  expect(rCold.ok).toBe(true);
  expectSameOutput(outRecovered, outCold, 'corrupt-cache recovery');
}, 120_000);

test('EXACT_NO_CACHE=1 neither creates nor reads cache entries', async () => {
  const compiler = resolveCompiler();
  const dir = makeTemp('exact-inc-nocache-');
  const appDir = join(dir, 'app');
  const cacheDir = join(dir, 'never-created-cache');
  mkdirSync(appDir, { recursive: true });
  writeRichApp(appDir);

  const res = await runBuildQuiet(['--out', join(dir, 'out-1'), '--render', 'none'], { appDir, cacheDir, noCache: true, compiler });
  expect(res.ok, res.log).toBe(true);
  expect(existsSync(cacheDir)).toBe(false);
}, 60_000);

test('warm dev build worker handles multi-edit sequence, error recovery, and receipt parity', async () => {
  const compiler = resolveCompiler();
  const dir = makeTemp('exact-inc-devworker-');
  const appDir = join(dir, 'app');
  const cacheDir = join(dir, 'cache');
  const distWarm = join(dir, 'dist-warm');
  const distCold = join(dir, 'dist-cold');
  mkdirSync(appDir, { recursive: true });
  writeRichApp(appDir, { leafText: 'Dev v1', helperReply: 'helper-1' });

  const saved = {
    EXACT_APP_DIR: process.env.EXACT_APP_DIR,
    EXACT_WEB_COMPILER: process.env.EXACT_WEB_COMPILER,
    EXACT_WEB_CACHE_DIR: process.env.EXACT_WEB_CACHE_DIR,
    EXACT_NO_CACHE: process.env.EXACT_NO_CACHE,
    SOURCE_DATE_EPOCH: process.env.SOURCE_DATE_EPOCH,
  };
  process.env.EXACT_APP_DIR = appDir;
  process.env.EXACT_WEB_COMPILER = compiler.cmd;
  process.env.EXACT_WEB_CACHE_DIR = cacheDir;
  process.env.SOURCE_DATE_EPOCH = '1700000000';
  delete process.env.EXACT_NO_CACHE;

  try {
    const app = resolveApp(null);
    const tick = () => new Promise(ok => setTimeout(ok, 15));

    // 1. Cold build starts warm worker + resident compile-serve.
    await tick();
    let res = await devBuild(app, distWarm, () => false, compiler.cmd, null);
    expect(res.error ?? null).toBeNull();
    expect(res.superseded ?? false).toBe(false);

    // 2. Edit leaf.contract (reuses worker + typecheck cache + AST cache).
    writeRichApp(appDir, { leafText: 'Dev v2', helperReply: 'helper-1' });
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();
    expect(res.superseded ?? false).toBe(false);

    // 3. Edit helper.ts (invalidates typecheck cache while keeping plan cache).
    writeRichApp(appDir, { leafText: 'Dev v2', helperReply: 'helper-2' });
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();
    expect(res.superseded ?? false).toBe(false);

    // 4. Introduce a Contract syntax error -> fails cleanly, leaves last good dist.
    const beforeErrorHtml = readFileSync(join(distWarm, 'index.html'), 'utf8');
    writeFileSync(join(appDir, 'leaf.contract'), 'component Leaf\n  view\n    text (\n');
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error).toBeTruthy();
    expect(readFileSync(join(distWarm, 'index.html'), 'utf8')).toBe(beforeErrorHtml);

    // 5. Fix error -> recovers cleanly.
    writeRichApp(appDir, { leafText: 'Dev v3', helperReply: 'helper-2' });
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();
    expect(res.superseded ?? false).toBe(false);

    await stopBuildWorker();

    // 6. Compare against EXACT_NO_CACHE=1 dev build (outputs + build receipt).
    process.env.EXACT_NO_CACHE = '1';
    await tick();
    const cold = await devBuild(app, distCold, () => false, compiler.cmd, null);
    expect(cold.error ?? null).toBeNull();
    expectSameOutput(distWarm, distCold, 'warm dev worker vs no-cache');

    const warmReceipt = JSON.parse(readFileSync(join(distWarm, '.exact-build.json'), 'utf8'));
    const coldReceipt = JSON.parse(readFileSync(join(distCold, '.exact-build.json'), 'utf8'));
    expect(warmReceipt.typescriptSources).toEqual(coldReceipt.typescriptSources);
  } finally {
    await stopBuildWorker();
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}, 120_000);

test('createCargoWatcher skips files covered by recursive directory roots and groups uncovered files', () => {
  const dir = makeTemp('exact-cargo-watch-');
  const crateDir = join(dir, 'crate');
  const outsideA = join(dir, 'outside-a');
  const outsideB = join(dir, 'outside-b');
  mkdirSync(join(crateDir, 'src'), { recursive: true });
  mkdirSync(outsideA, { recursive: true });
  mkdirSync(outsideB, { recursive: true });

  const opened = [];
  const events = [];
  const mockWatch = (at, opts, cb) => {
    const rec = { at, recursive: Boolean(opts?.recursive), cb, closed: false };
    opened.push(rec);
    return { close() { rec.closed = true; } };
  };
  const mockChanged = (base) => (_ev, name) => { events.push([base, name]); };

  const packages = new Set();
  const watchers = [];
  const watchCargoRoots = createCargoWatcher({
    packages,
    watchers,
    watch: mockWatch,
    changed: mockChanged,
    skipped: /^$/,
    compilerInput: () => true,
  });

  const active = [
    crateDir,
    ...Array.from({ length: 20 }, (_, i) => ({ file: join(crateDir, 'src', `f${i}.rs`) })),
    { file: join(outsideA, 'Cargo.toml') },
    { file: join(outsideA, 'Cargo.lock') },
    { file: join(outsideB, 'config.toml') },
  ];
  watchCargoRoots(active, () => null);

  // 1 recursive dir watcher + 2 grouped non-recursive parent watchers (not 24!).
  expect(opened).toHaveLength(3);
  expect(opened.filter(w => w.recursive).map(w => w.at)).toEqual([crateDir]);
  expect(opened.filter(w => !w.recursive).map(w => w.at).sort()).toEqual([outsideA, outsideB].sort());

  // Uncovered watcher ignores unrelated siblings and forwards tracked files.
  const outAWatch = opened.find(w => w.at === outsideA);
  outAWatch.cb('change', 'unrelated.txt');
  expect(events).toEqual([]);
  outAWatch.cb('change', 'Cargo.lock');
  expect(events).toEqual([[outsideA, 'Cargo.lock']]);

  // Adding another file in outsideA reuses the existing watcher rather than opening a new one.
  watchCargoRoots([...active, { file: join(outsideA, 'rust-toolchain.toml') }], () => null);
  expect(opened).toHaveLength(3);
  outAWatch.cb('change', 'rust-toolchain.toml');
  expect(events).toEqual([[outsideA, 'Cargo.lock'], [outsideA, 'rust-toolchain.toml']]);
});

// Regression for #3898 and #3899: an app whose non-base translation tables split
// out (gzip >= 4 KiB) bundles `language-head.js` against the virtual `.gen`
// stage across cold, warm cached, string-edit, and production builds.
test('split-language web builds resolve virtual .gen modules across cold, warm, and edited rebuilds (#3898, #3899)', async () => {
  const compiler = resolveCompiler();
  if (compiler.cmd === 'cargo') throw new Error('build exact-web-js first');

  const dir = makeTemp('exact-lang-vgen-');
  const appDir = join(dir, 'app');
  const cacheDir = join(dir, 'cache');
  const distCold = join(dir, 'dist-cold');
  const distWarm1 = join(dir, 'dist-warm-1');
  const distWarm2 = join(dir, 'dist-warm-2');
  const distEdited = join(dir, 'dist-edited');
  const distProd = join(dir, 'dist-prod');
  mkdirSync(join(appDir, 'strings'), { recursive: true });

  writeFileSync(join(appDir, 'app.json'), JSON.stringify({
    name: 'LangApp',
    app: { id: 'test.lang.vgen', name: 'LangApp' },
    strings: { base: 'es' },
    host: { web: {} },
  }, null, 2));

  let seed = 1;
  const nextRand = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
  const word = () => Array.from({ length: 4 + Math.floor(nextRand() * 6) }, () => 'abcdefghijklmnopqrstuvwxyz'[Math.floor(nextRand() * 26)]).join('');
  const tables = {};
  for (const lang of ['es', 'en', 'fr']) {
    const table = {};
    for (let i = 0; i < 150; i++) table[`line${i}`] = Array.from({ length: 8 }, word).join(' ');
    tables[lang] = table;
    writeFileSync(join(appDir, `strings/${lang}.json`), JSON.stringify(table, null, 1));
  }
  const lines = Array.from({ length: 150 }, (_, i) => `      text t("line${i}")`).join('\n');
  writeFileSync(join(appDir, 'app.contract'), `component App\n  view\n    column\n${lines}\n`);

  const cold = await runBuildQuiet(['lang-app', '--out', distCold, '--render', 'none'], { appDir, cacheDir, noCache: true, compiler });
  expect(cold.ok, cold.error?.stack ?? cold.log).toBe(true);

  const warm1 = await runBuildQuiet(['lang-app', '--out', distWarm1, '--render', 'none'], { appDir, cacheDir, compiler });
  expect(warm1.ok, warm1.error?.stack ?? warm1.log).toBe(true);
  const warm2 = await runBuildQuiet(['lang-app', '--out', distWarm2, '--render', 'none'], { appDir, cacheDir, compiler });
  expect(warm2.ok, warm2.error?.stack ?? warm2.log).toBe(true);

  expectSameOutput(distWarm1, distCold, 'split-languages warm1 vs no-cache');
  expectSameOutput(distWarm2, distCold, 'split-languages warm2 vs no-cache');

  const routes = JSON.parse(readFileSync(join(distWarm2, 'routes.json'), 'utf8'));
  expect(routes.files['strings-en.json']).toMatch(/^strings-en-[A-Za-z0-9_-]{8}\.json$/);
  expect(routes.files['strings-fr.json']).toMatch(/^strings-fr-[A-Za-z0-9_-]{8}\.json$/);
  expect(existsSync(join(distWarm2, routes.files['strings-en.json']))).toBe(true);
  expect(existsSync(join(distWarm2, routes.files['strings-fr.json']))).toBe(true);
  const html = readFileSync(join(distWarm2, 'index.html'), 'utf8');
  expect(html).toContain('languageDeadline');
  expect(html).toContain(routes.files['strings-en.json']);
  expect(html).toContain(routes.files['strings-fr.json']);

  // Editing a split translation invalidates the cache and emits a new content-hashed table.
  tables.fr.line0 = 'bonjour monde mis a jour';
  writeFileSync(join(appDir, 'strings/fr.json'), JSON.stringify(tables.fr, null, 1));
  const edited = await runBuildQuiet(['lang-app', '--out', distEdited, '--render', 'none'], { appDir, cacheDir, compiler });
  expect(edited.ok, edited.error?.stack ?? edited.log).toBe(true);
  const editedRoutes = JSON.parse(readFileSync(join(distEdited, 'routes.json'), 'utf8'));
  expect(editedRoutes.files['strings-fr.json']).not.toBe(routes.files['strings-fr.json']);
  expect(readFileSync(join(distEdited, editedRoutes.files['strings-fr.json']), 'utf8')).toContain('bonjour monde mis a jour');

  // Production build gates agent mode out of the language head while still bundling from virtual .gen.
  const prod = await runBuildQuiet(['lang-app', '--out', distProd, '--render', 'none', '--production'], { appDir, cacheDir, compiler });
  expect(prod.ok, prod.error?.stack ?? prod.log).toBe(true);
  const prodHead = readFileSync(join(distProd, 'index.html'), 'utf8').split('<script>').slice(1).map(s => s.split('</script>')[0]).find(s => s.includes('languageDeadline'));
  expect(prodHead).toBeDefined();
  expect(/\.get\((['"`])agent\1\)/.test(prodHead)).toBe(false);
}, 120_000);

// Regression for #3706: repeated component uses (Button x 250) across label, style,
// and component-body edits stay byte-for-byte identical to EXACT_NO_CACHE=1 in both
// the warm dev worker and web-build paths, and multi-file leaf edits match cold builds.
test('repeated component uses and multi-file leaf edits keep byte-for-byte parity vs EXACT_NO_CACHE=1 (#3706)', async () => {
  const compiler = resolveCompiler();
  if (compiler.cmd === 'cargo') throw new Error('build exact-web-js first');

  const dir = makeTemp('exact-inc-3706-');
  const appDir = join(dir, 'buttons');
  const cacheDir = join(dir, 'cache-buttons');
  const distWarm = join(dir, 'dist-warm');
  const distCold = join(dir, 'dist-cold');
  mkdirSync(appDir, { recursive: true });
  writeFileSync(join(appDir, 'app.json'), JSON.stringify({
    name: 'buttons',
    app: { id: 'dev.exact.buttons3706', name: 'Buttons' },
  }));

  const writeButtons = ({ firstLabel = 'Item 0', bg = '#2563eb', pad = 8, count = 250 }) => {
    const uses = Array.from({ length: count }, (_, i) => `      Button(label=${JSON.stringify(i === 0 ? firstLabel : `Item ${i}`)})`);
    writeFileSync(join(appDir, 'app.contract'), [
      'style B',
      `  padding = ${pad}`,
      `  background-color = ${JSON.stringify(bg)}`,
      '  color = "#ffffff"',
      '  border-radius = 6',
      '',
      'component App',
      '  view',
      '    column',
      ...uses,
      '',
      'component Button',
      '  props',
      '    label: string',
      '  view',
      '    button class=B',
      '      text label',
      '',
    ].join('\n'));
  };

  const saved = {
    EXACT_APP_DIR: process.env.EXACT_APP_DIR,
    EXACT_WEB_COMPILER: process.env.EXACT_WEB_COMPILER,
    EXACT_WEB_CACHE_DIR: process.env.EXACT_WEB_CACHE_DIR,
    EXACT_NO_CACHE: process.env.EXACT_NO_CACHE,
    SOURCE_DATE_EPOCH: process.env.SOURCE_DATE_EPOCH,
  };
  process.env.EXACT_APP_DIR = appDir;
  process.env.EXACT_WEB_COMPILER = compiler.cmd;
  process.env.EXACT_WEB_CACHE_DIR = cacheDir;
  process.env.SOURCE_DATE_EPOCH = '1700000000';
  delete process.env.EXACT_NO_CACHE;

  try {
    const tick = () => new Promise(ok => setTimeout(ok, 15));
    writeButtons({ firstLabel: 'Item 0', bg: '#2563eb', pad: 8 });
    const app = resolveApp(null);

    await tick();
    let res = await devBuild(app, distWarm, () => false, compiler.cmd, null);
    expect(res.error ?? null).toBeNull();

    // Edit 1 label text
    writeButtons({ firstLabel: 'Updated 0', bg: '#2563eb', pad: 8 });
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();

    // Edit shared style B
    writeButtons({ firstLabel: 'Updated 0', bg: '#1d4ed8', pad: 12 });
    await tick();
    res = await devBuild(app, distWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();

    await stopBuildWorker();

    process.env.EXACT_NO_CACHE = '1';
    await tick();
    const cold = await devBuild(app, distCold, () => false, compiler.cmd, null);
    expect(cold.error ?? null).toBeNull();
    expectSameOutput(distWarm, distCold, 'repeated Button edits warm dev vs EXACT_NO_CACHE=1');
    delete process.env.EXACT_NO_CACHE;

    // Multi-file leaf edit parity
    const mfDir = join(dir, 'multifile');
    const mfCache = join(dir, 'cache-mf');
    const mfWarm = join(dir, 'dist-mf-warm');
    const mfCold = join(dir, 'dist-mf-cold');
    mkdirSync(mfDir, { recursive: true });
    writeFileSync(join(mfDir, 'app.json'), JSON.stringify({
      name: 'multifile',
      app: { id: 'dev.exact.mf3706', name: 'MultiFile' },
    }));
    const imports = [];
    const calls = [];
    for (let i = 0; i < 30; i++) {
      imports.push(`use Leaf${i} from "./leaf${i}.contract"`);
      calls.push(`      Leaf${i}()`);
      writeFileSync(join(mfDir, `leaf${i}.contract`), `component Leaf${i}\n  view\n    column padding=8\n      text "Leaf ${i}"\n`);
    }
    writeFileSync(join(mfDir, 'app.contract'), [...imports, '', 'component App', '  view', '    column', ...calls, ''].join('\n'));

    process.env.EXACT_APP_DIR = mfDir;
    process.env.EXACT_WEB_CACHE_DIR = mfCache;
    const mfApp = resolveApp(null);
    await tick();
    res = await devBuild(mfApp, mfWarm, () => false, compiler.cmd, null);
    expect(res.error ?? null).toBeNull();

    writeFileSync(join(mfDir, 'leaf0.contract'), 'component Leaf0\n  view\n    column padding=12\n      text "Leaf 0 edited"\n');
    await tick();
    res = await devBuild(mfApp, mfWarm, () => false, compiler.cmd, () => false);
    expect(res.error ?? null).toBeNull();
    await stopBuildWorker();

    process.env.EXACT_NO_CACHE = '1';
    await tick();
    const mfColdRes = await devBuild(mfApp, mfCold, () => false, compiler.cmd, null);
    expect(mfColdRes.error ?? null).toBeNull();
    expectSameOutput(mfWarm, mfCold, 'multi-file leaf edit warm dev vs EXACT_NO_CACHE=1');
  } finally {
    await stopBuildWorker();
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}, 120_000);

test('a table added during compile cannot validate the old plan', () => {
  const appDir = makeTemp('exact-table-'), gen = join(appDir, 'gen'), source = join(appDir, 'app.contract');
  const cache = createBuildCache(ROOT, { EXACT_WEB_CACHE_DIR: join(appDir, 'cache') });
  const key = () => cache.planKey({ source, appDir });
  mkdirSync(gen);
  writeFileSync(source, 'component App\n  view\n    text t("hello")\n');
  mkdirSync(join(appDir, 'strings'));
  writeFileSync(join(appDir, 'strings/en.json'), '{"hello":"Hello"}');
  const before = key();
  writeFileSync(join(gen, 'plan-sources.json'), '[]');
  writeFileSync(join(appDir, 'strings/fr.json'), '{"hello":"Bonjour"}');
  cache.savePlan(before, { gen, appDir });
  expect(cache.restorePlan(key(), join(appDir, 'restored'))).toBeNull();
});

test.each(['app.forma', 'leaf.contract'])('a change to %s during compile invalidates the plan', file => {
  const appDir = makeTemp('exact-input-'), gen = join(appDir, 'gen'), path = join(appDir, file);
  const cache = createBuildCache(ROOT, { EXACT_WEB_CACHE_DIR: join(appDir, 'cache') });
  const key = () => cache.planKey({ source: join(appDir, 'app.contract'), appDir });
  mkdirSync(gen);
  const design = file === 'app.forma';
  if (!design) writeFileSync(path, 'component Leaf\n  view\n    text "Hi"\n');
  const before = key();
  writeFileSync(join(gen, 'plan-sources.json'), JSON.stringify(design ? [] : [[path, Bun.SHA256.hash(readFileSync(path), 'hex')]]));
  if (design) writeFileSync(path, 'forma demo\n'); else rmSync(path);
  cache.savePlan(before, { gen, appDir });
  expect(cache.restorePlan(key(), join(appDir, 'restored'))).toBeNull();
});

test('cargo run can rebuild the compiler without changing the command', () => {
  const appDir = makeTemp('exact-cargo-'), source = join(appDir, 'app.contract');
  const cache = createBuildCache(ROOT, { EXACT_WEB_CACHE_DIR: join(appDir, 'cache') });
  const compiler = launch('cargo', ['run', '-p', 'exact-web-js', '--']);
  const compile = version => cache.normalizeGrants(compiler, '', () => ({ version }));
  expect(compile(1).version).toBe(1);
  expect(compile(2).version).toBe(2);
  expect(cache.planKey({ compiler, source, appDir })).toBeNull();
});

test.each([false, true])('source receipts skip built-ins and detect a missed design (present=%p)', present => {
  const appDir = makeTemp('exact-receipt-'), gen = join(appDir, 'gen'), design = join(appDir, 'app.forma');
  const cache = createBuildCache(ROOT, { EXACT_WEB_CACHE_DIR: join(appDir, 'cache') });
  mkdirSync(gen);
  if (present) writeFileSync(design, 'forma demo\n');
  const key = cache.planKey({ source: join(appDir, 'app.contract'), appDir });
  // A save may move the design aside during compilation and restore it before this scan.
  writeFileSync(join(gen, 'plan-sources.json'), JSON.stringify(present ? [] : [['exact:motion', 'a'.repeat(64)]]));
  cache.savePlan(key, { gen, appDir });
  expect(cache.restorePlan(key, join(appDir, 'restored')) !== null).toBe(!present);
});
