import { test, expect, spyOn } from 'bun:test';
import { spawnSync } from 'node:child_process';
import fs, { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, isAbsolute, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { webCompiler } from './module.mjs';
import { contentNames, deferredChunks, languageHead, reachableChunks, safeInlineScript } from './content-names.mjs';
import { createVirtualGen } from './build-cache.mjs';
import { open } from '../../scripts/agent.mjs';
import { chromium } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

// LLP 1153.004: a build names by content each file that only it, a renderer or code it bundles names, and `routes.json`
// `files` names each. A path never names two contents: a path two builds share has the same bytes, and the entry and the
// stylesheet, whose bytes change with a text and a style, get new ones. A development build renames the same files.
test('a build names its own files by their content, and no path names two contents', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-js-content-names-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Names', id: 'test.names', app: { id: 'test.names', name: 'Names' } }));
    const build = (name, text, args) => {
      writeFileSync(resolve(dir, 'app.contract'), `component App\n  view\n    column\n      input type="file"\n      text "${text}"${text === 'Two' ? ' padding=7' : ''}\n`);
      const out = resolve(dir, name), result = spawnSync(process.execPath, ['host/web-js/build.mjs', 'names', '--out', out, '--render', 'none', ...args], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
      });
      expect(result.status, result.stdout + result.stderr).toBe(0);
      return { out, files: JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8')).files };
    };
    const first = build('first', 'One', ['--production']), second = build('second', 'Two', ['--production']), dev = build('dev', 'One', []);
    for (const { out, files } of [first, second, dev]) for (const name of Object.values(files)) expect(existsSync(resolve(out, name)), name).toBe(true);
    // The documents glue is renamed too: in a build with no storage, no copied file imports it.
    const renamed = ({ files }) => Object.keys(files).filter(name => files[name] !== name).sort();
    expect([renamed(first), renamed(dev)]).toEqual([['app.js', 'documents-glue.js', 'picker-glue.js', 'style.css'], renamed(first)]);
    const shared = Object.values(first.files).filter(name => Object.values(second.files).includes(name));
    expect([shared.length > 0, shared.filter(name => !readFileSync(resolve(first.out, name)).equals(readFileSync(resolve(second.out, name))))]).toEqual([true, []]);
    expect(['app.js', 'style.css'].filter(name => second.files[name] === first.files[name])).toEqual([]);
    // The bundle names each renamed file it loads by its new name, and none by its old one. It loads no sheet: only the
    // entry of a page whose plan renders a document swaps one in (build.mjs `documents`), and this plan has no route.
    const code = Object.values(first.files).filter(name => name.endsWith('.js')).map(name => readFileSync(resolve(first.out, name), 'utf8')).join('\n');
    expect([['documents-glue.js', 'picker-glue.js'].filter(name => !code.includes(first.files[name])),
      /\b(?:new URL|import|fetch|load|__files)\(\s*[`'"](?:\.\/)?(?:documents-glue\.js|picker-glue\.js|style\.css)[`'"]/.exec(code)?.[0]]).toEqual([[], undefined]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 180_000);

// The bundle rewrites a file's name where Exact's runtime names the file, not a string that only spells it or a call to it,
// such as an app's id or a launch service's config that a generated module embeds; and an app's own module not at all.
test('the bundle rewrites a reference to a renamed file, not a string that spells its name', () => {
  const files = { 'style.css': 'style-Ab12Cd34.css', 'picker-glue.js': 'picker-glue-Ef56Gh78.js', 'markdown.wasm': 'markdown-Ij90Kl12.wasm' };
  const code = (style, picker, markdown) => `const appId = "style.css", config = { url: "fetch('style.css')" }, said = 'picker-glue.js';
const label = "é"; fetch('./${style}'); import(new URL("./${picker}", import.meta.url).href); globalThis.__files('${markdown}');`;
  expect([contentNames(files, () => true).transform(code('style.css', 'picker-glue.js', 'markdown.wasm'), '/gen/x.js'),
    contentNames(files, () => false).transform(code('style.css', 'picker-glue.js', 'markdown.wasm'), '/app/x.js')])
    .toEqual([code('style-Ab12Cd34.css', 'picker-glue-Ef56Gh78.js', 'markdown-Ij90Kl12.wasm'), null]);
});

const scriptData = () => /<(?=!--|\/script[\t\n\f\r />])/i;
test('an inline script\'s strings, templates and regexes keep their values and spell no HTML script-data tag', () => {
  const rewritten = safeInlineScript('const a="<!-- <script></script>",b=`<!-- <SCRIPT>x`,c=/<!--|<\\/script>/i,d="\\\\<!--";');
  expect(scriptData().test(rewritten)).toBe(false);
  expect(new Function(`${rewritten} return [a,b,c.test("<!--"),d];`)()).toEqual([
    '<!-- <script></script>', '<!-- <SCRIPT>x', true, '\\<!--',
  ]);
});

need('chrome', chromium().unavailable)('an --inline build neutralizes HTML script-data tags without diverging from app.js and boots once', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-js-inline-script-'));
  let browser, server;
  const appDir = process.env.EXACT_APP_DIR;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Inline', app: { id: 'test.inline', name: 'Inline' } }));
    // The button needs the input glue, which a build that splits its bundle loads as a chunk importing the entry's file.
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  state on = false\n  action flip\n    on = not on\n  view\n    column\n'
      + '      text "<!-- <script></script>" testId="a"\n      text "<!-- <SCRIPT>hello" testId="b"\n      button (on ? "on" : "off") testId="flip" press=flip\n');
    const out = resolve(dir, 'dist');
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'inline', '--out', out, '--inline', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const entryName = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8')).files['app.js'];
    const onDisk = readFileSync(resolve(out, entryName), 'utf8');
    const html = readFileSync(resolve(out, 'index.html'), 'utf8');
    const openTag = `<script type="module" data-entry="./${entryName}">`;
    const start = html.indexOf(openTag);
    expect(start).toBeGreaterThan(0);
    const end = html.indexOf('</script>', start + openTag.length);
    const inlined = html.slice(start + openTag.length, end);
    expect(inlined).toBe(onDisk);
    expect(scriptData().test(inlined)).toBe(false);

    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const p = new URL(req.url).pathname;
      const file = resolve(out, p === '/' ? 'index.html' : p.slice(1));
      return new Response(Bun.file(file));
    } });
    browser = await open({ host: 'web', url: server.url.href, webDist: out });
    // One of each: the page holds the whole bundle, so nothing it loads imports the entry's file as a second module.
    const shown = async () => { const { nodes } = await browser.tree(); return [nodes.map(n => n.props.testId).filter(Boolean), nodes.map(n => n.props.text).filter(Boolean)]; };
    expect(await shown()).toEqual([['a', 'b', 'flip'], ['<!-- <script></script>', '<!-- <SCRIPT>hello', 'off']]);
    await browser.tap('flip');
    expect(await shown()).toEqual([['a', 'b', 'flip'], ['<!-- <script></script>', '<!-- <SCRIPT>hello', 'on']]);
  } finally {
    if (appDir === undefined) delete process.env.EXACT_APP_DIR;
    else process.env.EXACT_APP_DIR = appDir;
    await browser?.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);

// A build stages the runtime in memory (build-cache.mjs `createVirtualGen`) and writes only a few of its modules to
// `gen`; the language head bundles `language-assets.js`, whose imports (`strings.js`, `mount.js`, `fetch-table.js`)
// live only in that virtual stage, so it resolves them through the stage's plugin (#3898, #3899).
test('the language head bundles modules the build staged only in memory', async () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-language-head-')));
  try {
    const gen = resolve(dir, 'build [1]', '.gen');
    mkdirSync(gen, { recursive: true });
    writeFileSync(
      resolve(gen, 'language-assets.js'),
      "import { staged } from './strings.js';\nimport { adopt } from './mount.js';\nimport { load } from './fetch-table.js';\nexport function languageHead(n, s, e) { globalThis.__lh = [staged, adopt, load, n, s, e]; }\n",
    );
    const vgen = createVirtualGen(dir, dir, gen, false);
    vgen.write('strings.js', "export const staged = 'from-memory-strings';\n");
    vgen.write('mount.js', "export const adopt = 'from-memory-mount';\n");
    vgen.write('fetch-table.js', "export const load = 'from-memory-fetch';\n");
    for (const file of ['strings.js', 'mount.js', 'fetch-table.js']) expect(existsSync(resolve(gen, file))).toBe(false);
    const script = await languageHead(gen, [['es', null], ['en', 'strings-en-12345678.json']], 'lang', 'app.js', [vgen.plugin()]);
    for (const name of ['strings', 'mount', 'fetch']) expect(script).toContain('from-memory-' + name);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('internal Rolldown host bundles and ambient checks ignore ancestor tsconfig.json (#2251)', async () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const { ambientDiagnostics } = await import('../../js/bake/src/typescript.mjs');
  const { bundleHostModule, bundleModuleGlue } = await import('./glue.mjs');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-ancestor-tsconfig-')));
  try {
    // A broken enclosing monorepo tsconfig.json must not affect Exact's internal Rolldown bundles.
    writeFileSync(resolve(dir, 'tsconfig.json'), JSON.stringify({ extends: 'nonexistent-monorepo/tsconfig.base' }));
    const gen = resolve(dir, 'gen');
    mkdirSync(gen, { recursive: true });
    writeFileSync(resolve(gen, 'language-assets.js'), 'export function languageHead(n, s, e) { globalThis.__lh = [n, s, e]; }\n');
    const head = await languageHead(gen, [['en', null]], 'lang', 'app.js');
    expect(head).toContain('<script>');

    // Host glue helpers also ignore an enclosing tsconfig.json when resolving local imports.
    const fakeSdk = resolve(dir, 'sdk');
    mkdirSync(resolve(fakeSdk, 'host/web'), { recursive: true });
    writeFileSync(resolve(fakeSdk, 'host/web/dep.js'), 'export const dep = 1;\n');
    writeFileSync(resolve(fakeSdk, 'host/web/module-glue.js'), "import { dep } from './dep.js';\nexport const glue = dep;\n");
    await bundleModuleGlue(fakeSdk, resolve(dir, 'module-glue.out.js'), { production: false, minify: true });
    expect(readFileSync(resolve(dir, 'module-glue.out.js'), 'utf8')).toContain('glue');
    expect(await bundleHostModule(fakeSdk, 'module-glue.js')).toContain('glue');

    // Ambient check ignores broken ancestor tsconfig.json, while still honoring an app-local tsconfig.json.
    const app = resolve(dir, 'app');
    mkdirSync(app, { recursive: true });
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Monorepo', app: { id: 'test.monorepo', name: 'Monorepo' } }));
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "ok"\n');
    writeFileSync(resolve(app, 'app.ts'), "export const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
    expect(await ambientDiagnostics(app)).toEqual([]);
    const aliased = resolve(dir, 'aliased');
    mkdirSync(aliased, { recursive: true });
    writeFileSync(resolve(aliased, 'tsconfig.json'), JSON.stringify({ compilerOptions: { paths: { '#helper': ['./helper.ts'] } } }));
    writeFileSync(resolve(aliased, 'helper.ts'), 'export const tick = () => setInterval(() => {}, 10);\n');
    writeFileSync(resolve(aliased, 'app.ts'), 'import { tick } from "#helper";\nexport const grants = "";\nexport function answer(): never { tick(); throw new Error("no sources"); }\n');
    expect((await ambientDiagnostics(aliased)).some(d => d.file === resolve(aliased, 'helper.ts'))).toBe(true);

    if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const tsOut = resolve(dir, 'dist-ts');
    const tsBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'monorepo', '--out', tsOut, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8',
    });
    expect(tsBuild.status, tsBuild.stdout + tsBuild.stderr).toBe(0);
    // Draining `typed` before Rolldown still aggregates both TypeScript and ambient bundler errors together.
    writeFileSync(resolve(app, 'app.ts'), "export const grants = '';\nconst bad: number = 'x';\nexport function answer(): never { setInterval(() => {}, 10); throw new Error(String(bad)); }\n");
    const both = spawnSync(process.execPath, ['host/web-js/build.mjs', 'monorepo', '--out', resolve(dir, 'dist-err'), '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8',
    });
    expect(both.status).not.toBe(0);
    expect(both.stderr).toContain('TS2322');
    expect(both.stderr).toContain('setInterval');
    rmSync(resolve(app, 'app.ts'));
    const plainOut = resolve(dir, 'dist-plain');
    const plainBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'monorepo', '--out', plainOut, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8',
    });
    expect(plainBuild.status, plainBuild.stdout + plainBuild.stderr).toBe(0);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

test('packageOrigin caches stage package maps across repeated lookups and invalidates on edits, invalidation, or deletion (#2251)', async () => {
  const { invalidatePackageOriginCache, packageOrigin } = await import('../../js/bake/src/__exact_env.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-package-origin-cache-'));
  const stage = resolve(dir, 'stage'), srcA = resolve(dir, 'src-a'), srcB = resolve(dir, 'src-b'), srcLonger = resolve(dir, 'src-longer-root'), app = resolve(dir, 'app');
  try {
    mkdirSync(stage, { recursive: true });
    const pkgMap = resolve(stage, '__exact_packages.json');
    const pathsMap = resolve(stage, '__exact_paths.json');
    writeFileSync(pkgMap, JSON.stringify({ packages: [['pkg-a', srcA]] }));
    writeFileSync(pathsMap, JSON.stringify({ app }));
    const fileA = resolve(stage, 'node_modules/.packages/pkg-a/index.js');
    const nmFile = resolve(stage, 'node_modules/other/index.js');

    const spy = spyOn(fs, 'readFileSync');
    try {
      const lookup = reads => {
        expect(packageOrigin(stage, fileA)).toBe(resolve(srcA, 'index.js'));
        expect(packageOrigin(stage, nmFile)).toBe(resolve(app, 'node_modules/other/index.js'));
        expect(spy.mock.calls.filter(([p]) => p === pkgMap || p === pathsMap).length).toBe(reads);
      };
      for (let i = 0; i < 21; i++) lookup(2);
      invalidatePackageOriginCache(pkgMap);
      lookup(3);
      invalidatePackageOriginCache();
      lookup(5);
    } finally { spy.mockRestore(); }

    // Same-size rewrite + explicit invalidation refreshes immediately even if timestamps match.
    writeFileSync(pkgMap, JSON.stringify({ packages: [['pkg-a', srcB]] }));
    invalidatePackageOriginCache(pkgMap);
    expect(packageOrigin(stage, fileA)).toBe(resolve(srcB, 'index.js'));

    // Rewriting with different metadata (size) refreshes automatically without manual invalidation.
    writeFileSync(pkgMap, JSON.stringify({ packages: [['pkg-a', srcLonger]] }));
    expect(packageOrigin(stage, fileA)).toBe(resolve(srcLonger, 'index.js'));

    // Removing a live cached package map evicts the cache and falls back cleanly.
    rmSync(pkgMap);
    expect(packageOrigin(stage, fileA)).toBe(resolve(app, 'node_modules/.packages/pkg-a/index.js'));

    // Malformed / null origin entry falls through instead of throwing.
    writeFileSync(pkgMap, JSON.stringify({ packages: [['pkg-a', null]] }));
    invalidatePackageOriginCache(pkgMap);
    expect(packageOrigin(stage, fileA)).toBe(resolve(app, 'node_modules/.packages/pkg-a/index.js'));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('deferredChunks prepares build splits (including merged cyclic splits) and their static imports, never authored-only chunks', () => {
  const own = id => id.startsWith('/gen/') && !id.startsWith('/gen/typescript/');
  const dynamic = {
    '/gen/main.js': ['/gen/ts-data.js', '/gen/ext-demo.js', '/gen/hatches.js', '/gen/cyc-a.js', '/gen/cyc-b.js', '/gen/typescript/dead-link.ts'],
    '/gen/hatches.js': ['/gen/native.js', '/gen/rt.js'],
    '/gen/ts-data.js': ['/gen/ts-stream.js'],
    '/gen/typescript/app.ts': ['/gen/typescript/lang-en.ts', '/gen/typescript/lang-ja.ts', '/gen/typescript/x.ts', '/gen/typescript/y.ts'],
    '/repo/packages/recording/web/index.js': ['/repo/packages/recording/web/clip.js'],
  };
  const moduleInfo = id => ({ dynamicallyImportedIds: dynamic[id] ?? [] });
  const chunks = {
    'app-1.js': { isEntry: true, isDynamicEntry: false, facadeModuleId: '/gen/main.js', imports: ['rt-1.js'], dynamicImports: ['ts-data-1.js', 'ext-demo-1.js', 'hatches-1.js', 'cyc-build-1.js'], moduleIds: ['/gen/main.js'] },
    'rt-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['app-1.js', 'node:external'], dynamicImports: [], moduleIds: ['/gen/rt.js'] },
    'ts-data-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/ts-data.js', imports: ['shared-1.js', 'rt-1.js'], dynamicImports: ['ts-stream-1.js', 'lang-en-1.js', 'lang-ja-1.js', 'cyc-auth-1.js'], moduleIds: ['/gen/typescript/app.ts', '/gen/ts-data.js'] },
    'ts-stream-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/ts-stream.js', imports: [], dynamicImports: [], moduleIds: ['/gen/ts-stream.js'] },
    'ext-demo-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/ext-demo.js', imports: ['shared-1.js'], dynamicImports: ['pkg-clip-1.js'], moduleIds: ['/repo/packages/recording/web/index.js', '/gen/ext-demo.js'] },
    'hatches-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/hatches.js', imports: ['deep-a-1.js'], dynamicImports: ['native-1.js', 'rt-facade-1.js'], moduleIds: ['/gen/hatches.js'] },
    'native-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/native.js', imports: [], dynamicImports: [], moduleIds: ['/gen/native.js'] },
    'rt-facade-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/rt.js', imports: ['rt-1.js'], dynamicImports: [], moduleIds: [] },
    'cyc-build-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['rolldown-rt-1.js'], dynamicImports: [], moduleIds: ['\0rolldown/runtime.js', '/gen/cyc-b.js', '/gen/cyc-a.js'] },
    'rolldown-rt-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: [], dynamicImports: [], moduleIds: ['\0rolldown/runtime.js'] },
    'shared-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: [], dynamicImports: [], moduleIds: ['/gen/shared.js'] },
    'deep-a-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['deep-b-1.js'], dynamicImports: [], moduleIds: ['/gen/deep-a.js'] },
    'deep-b-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['deep-a-1.js', 'app-1.js'], dynamicImports: [], moduleIds: ['/gen/deep-b.js'] },
    'lang-en-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/typescript/lang-en.ts', imports: ['authored-only-1.js', 'shared-1.js'], dynamicImports: [], moduleIds: ['/gen/typescript/lang-en.ts'] },
    'lang-ja-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/typescript/lang-ja.ts', imports: ['authored-only-1.js'], dynamicImports: [], moduleIds: ['/gen/typescript/lang-ja.ts'] },
    'cyc-auth-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['rolldown-rt-1.js'], dynamicImports: [], moduleIds: ['/gen/typescript/y.ts', '/gen/typescript/x.ts'] },
    'authored-only-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: ['authored-leaf-1.js'], dynamicImports: [], moduleIds: ['/gen/typescript/authored-only.ts'] },
    'authored-leaf-1.js': { isEntry: false, isDynamicEntry: false, facadeModuleId: null, imports: [], dynamicImports: [], moduleIds: ['/gen/typescript/authored-leaf.ts'] },
    'pkg-clip-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/repo/packages/recording/web/clip.js', imports: [], dynamicImports: [], moduleIds: ['/repo/packages/recording/web/clip.js'] },
    'dead-link-1.js': { isEntry: false, isDynamicEntry: true, facadeModuleId: '/gen/typescript/dead-link.ts', imports: [], dynamicImports: [], moduleIds: ['/gen/typescript/dead-link.ts'] },
  };
  expect(reachableChunks(['app-1.js'], name => chunks[name]?.imports)).toEqual(['app-1.js', 'rt-1.js']);
  expect(deferredChunks('app-1.js', chunks, own, moduleInfo)).toEqual([
    'cyc-build-1.js', 'deep-a-1.js', 'deep-b-1.js', 'ext-demo-1.js', 'hatches-1.js', 'native-1.js', 'rolldown-rt-1.js', 'rt-facade-1.js', 'shared-1.js', 'ts-data-1.js', 'ts-stream-1.js',
  ]);
  expect(() => deferredChunks('missing.js', chunks, own, moduleInfo)).toThrow('missing entry chunk');
  expect(() => deferredChunks('app-1.js', chunks, own, null)).toThrow('missing moduleInfo');
});

const insidePath = (path, root) => { const child = relative(root, path); return child === '' || !isAbsolute(child) && child !== '..' && !child.startsWith('..' + sep); };

async function probeDeferred(dir, name, files) {
  const { rolldown } = await import('rolldown');
  const gen = resolve(dir, name), tsStage = resolve(gen, 'typescript');
  mkdirSync(tsStage, { recursive: true });
  for (const [file, code] of Object.entries(files)) writeFileSync(resolve(gen, file), code);
  const own = id => typeof id === 'string' && isAbsolute(id) && insidePath(id, gen) && !insidePath(id, tsStage);
  let renderDeferred, bundleDeferred, chunks;
  const bundle = await rolldown({
    input: resolve(gen, 'main.js'),
    plugins: [{
      name: 'probe-deferred',
      renderChunk(_code, chunk, _opts, meta) {
        if (!chunk.isEntry) return null;
        renderDeferred = deferredChunks(chunk.fileName, meta.chunks, own, id => this.getModuleInfo(id));
        return null;
      },
      generateBundle(_opts, out) {
        chunks = Object.fromEntries(Object.entries(out).filter(([, f]) => f.type === 'chunk'));
        const entry = Object.values(chunks).find(c => c.isEntry);
        bundleDeferred = deferredChunks(entry.fileName, chunks, own, id => this.getModuleInfo(id));
      },
    }],
  });
  try { await bundle.generate({ format: 'esm', minify: true, entryFileNames: 'app-[hash].js', chunkFileNames: '[name]-[hash].js' }); }
  finally { await bundle.close(); }
  return { gen, tsStage, renderDeferred, bundleDeferred, chunks };
}

test('deferredChunks keeps a Rolldown-merged cyclic build split prepared while omitting merged cyclic authored splits', async () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-rolldown-cyclic-split-')));
  try {
    const { gen, tsStage, renderDeferred, bundleDeferred, chunks } = await probeDeferred(dir, 'gen', {
      'a.js': 'import { bv } from "./b.js"; export const av = "A"; export const a = () => av + bv;\n',
      'b.js': 'import { av } from "./a.js"; export const bv = "B"; export const b = () => bv + av;\n',
      'ts-stream.js': 'export const stream = () => "STREAM";\n',
      'ts-data.js': 'import { runApp } from "./typescript/app.js"; export const ts = k => k === "s" ? import("./ts-stream.js") : runApp(k);\n',
      'typescript/x.js': 'import { yv } from "./y.js"; export const xv = "X"; export const x = () => xv + yv;\n',
      'typescript/y.js': 'import { xv } from "./x.js"; export const yv = "Y"; export const y = () => yv + xv;\n',
      'typescript/lang-en.js': 'export const en = () => "EN";\n',
      'typescript/app.js': 'export const runApp = k => k === "x" ? import("./x.js") : k === "y" ? import("./y.js") : import("./lang-en.js");\n',
      'main.js': [
        'function dead() { return import("./typescript/lang-en.js"); }',
        'export const go = k => k === "a" ? import("./a.js") : k === "b" ? import("./b.js") : import("./ts-data.js");', '',
      ].join('\n'),
    });
    const mergedBuild = Object.values(chunks).find(c => c.moduleIds.includes(resolve(gen, 'a.js')) && c.moduleIds.includes(resolve(gen, 'b.js')));
    const mergedAuthored = Object.values(chunks).find(c => c.moduleIds.includes(resolve(tsStage, 'x.js')) && c.moduleIds.includes(resolve(tsStage, 'y.js')));
    const langEn = Object.values(chunks).find(c => c.moduleIds.includes(resolve(tsStage, 'lang-en.js')));
    const tsData = Object.values(chunks).find(c => c.moduleIds.includes(resolve(gen, 'ts-data.js')));
    const tsStream = Object.values(chunks).find(c => c.moduleIds.includes(resolve(gen, 'ts-stream.js')));
    // Confirm Rolldown actually merged both cyclic pairs without dynamic-entry facades.
    expect([mergedBuild?.isDynamicEntry, mergedBuild?.facadeModuleId]).toEqual([false, null]);
    expect([mergedAuthored?.isDynamicEntry, mergedAuthored?.facadeModuleId]).toEqual([false, null]);
    expect(renderDeferred.length).toBe(bundleDeferred.length);
    for (const kept of [mergedBuild.fileName, ...mergedBuild.imports, tsData.fileName, tsStream.fileName]) {
      expect(bundleDeferred).toContain(kept);
    }
    for (const omitted of [mergedAuthored.fileName, langEn.fileName]) {
      expect(bundleDeferred).not.toContain(omitted);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('deferredChunks prepares empty-moduleIds build facades and preserves byte identity on build-only graphs', async () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-rolldown-facade-identity-')));
  try {
    // Empty-`moduleIds` facade chunk for a build module statically folded into the entry, alongside an authored `import()`.
    const facade = await probeDeferred(dir, 'facade', {
      'x.js': 'export const x = () => import("./main.js");\n',
      'other.js': 'export const load = () => import("./x.js");\n',
      'typescript/lang.js': 'export const lang = "en";\n',
      'typescript/app.js': 'export const loadLang = () => import("./lang.js");\n',
      'main.js': 'import { x } from "./x.js"; import { loadLang } from "./typescript/app.js"; export const run = () => [x(), loadLang(), import("./other.js")];\n',
    });
    const xChunk = Object.values(facade.chunks).find(c => c.facadeModuleId === resolve(facade.gen, 'x.js'));
    const otherChunk = Object.values(facade.chunks).find(c => c.facadeModuleId === resolve(facade.gen, 'other.js'));
    const langChunk = Object.values(facade.chunks).find(c => c.facadeModuleId === resolve(facade.tsStage, 'lang.js'));
    expect(xChunk?.moduleIds).toEqual([]);
    expect(facade.renderDeferred.length).toBe(facade.bundleDeferred.length);
    expect(facade.bundleDeferred).toEqual([otherChunk.fileName, xChunk.fileName].sort());
    expect(facade.bundleDeferred).not.toContain(langChunk.fileName);

    // Build-only graph with a tree-shaken bridge to a dynamic cycle still emitted by Rolldown keeps the original non-eager list.
    const buildCycle = await probeDeferred(dir, 'build-cycle', {
      'a.js': 'export const a = () => import("./b.js");\n',
      'b.js': 'export const b = () => import("./a.js");\n',
      'bridge.js': 'import { a } from "./a.js"; export const unused = () => a();\n',
      'main.js': 'import "./bridge.js"; export const ok = 1;\n',
    });
    const buildEntry = Object.values(buildCycle.chunks).find(c => c.isEntry);
    const buildAllNonEager = Object.keys(buildCycle.chunks).filter(name => name !== buildEntry.fileName).sort();
    expect(buildEntry.dynamicImports).toEqual([]);
    expect(buildAllNonEager.length).toBe(2);
    expect(buildCycle.renderDeferred.length).toBe(buildAllNonEager.length);
    expect(buildCycle.bundleDeferred).toEqual(buildAllNonEager);

    // The same emitted dead dynamic cycle in authored modules stays omitted.
    const authoredCycle = await probeDeferred(dir, 'authored-cycle', {
      'typescript/a.js': 'export const a = () => import("./b.js");\n',
      'typescript/b.js': 'export const b = () => import("./a.js");\n',
      'typescript/bridge.js': 'import { a } from "./a.js"; export const unused = () => a();\n',
      'typescript/app.js': 'import "./bridge.js"; export const ok = 1;\n',
      'main.js': 'import { ok } from "./typescript/app.js"; export const run = () => ok;\n',
    });
    expect(Object.keys(authoredCycle.chunks).length).toBe(3);
    expect(authoredCycle.renderDeferred).toEqual([]);
    expect(authoredCycle.bundleDeferred).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('runtime chunk split preserves runtime hash across a one-word copy edit and emits modulepreload', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-js-runtime-split-'));
  try {
    const app = resolve(dir, 'starter');
    const created = spawnSync(process.execPath, ['scripts/exact.mjs', 'new', app, '--bundle-id', 'com.example.split'], { cwd: root, encoding: 'utf8' });
    expect(created.status, created.stdout + created.stderr).toBe(0);
    const build = (name, extra = []) => {
      const out = resolve(dir, name);
      const r = spawnSync(process.execPath, ['host/web-js/build.mjs', 'starter', '--out', out, '--production', '--render', 'none', ...extra], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8',
      });
      expect(r.status, r.stdout + r.stderr).toBe(0);
      const files = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8')).files;
      return { out, files, runtime: Object.values(files).find(f => f.startsWith('runtime-') && f.endsWith('.js')) };
    };
    const first = build('first');
    expect(first.runtime).toMatch(/^runtime-[A-Za-z0-9_-]{8}\.js$/);
    const html = readFileSync(resolve(first.out, 'index.html'), 'utf8');
    expect(html).toContain(`<link rel="modulepreload" href="./${first.runtime}">`);
    const contractPath = resolve(app, 'app.contract');
    writeFileSync(contractPath, readFileSync(contractPath, 'utf8').replace('"Like"', '"Love"'));
    const second = build('second');
    expect(second.files['app.js']).not.toBe(first.files['app.js']);
    expect(second.runtime).toBe(first.runtime);
    const inline = build('inline', ['--inline']);
    expect(inline.runtime).toBeUndefined();
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);
