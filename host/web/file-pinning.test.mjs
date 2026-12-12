import { afterAll, beforeAll, describe, expect } from 'bun:test';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join, resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { waitAtMost } from '../../scripts/agent-wire.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { publishRoot } from '../../scripts/deploy.mjs';
import { DirectoryOrigin, webReleasePath } from '../../scripts/origin.mjs';
import { generationOf } from './generations.mjs';
import { buildFileCards, replaceBuild, serveBuildTree, serveStatic } from './serve.mjs';

const repo = resolve(import.meta.dir, '../..');
const target = join(repo, 'target');
const mount = '/site/';
const visit = '/visit/deep?campaign=one';
const fileTimeoutMs = 10_000;
const jsHashedFiles = [
  'app.js', 'assets/InterVariable.ttf', 'assets/card.svg', 'markup-editor.wasm', 'strings-de.json',
];
const jsChunkStems = [
  'canvas-capture', 'fragment', 'input-glue', 'lazy', 'markup-editor', 'native', 'runtime', 'storage-environment', 'ts-body-from',
];
const jsDevelopmentChunkStems = [
  'agent', 'agent-names', 'dev-data', 'frames', 'image-glue', 'ts-sqlite',
];
const jsFixedFiles = ['data/message.txt', 'modules/index.js', 'modules/later.js'];
const wasmRequests = [
  'address-space.js', 'alert-message.js', 'assets/InterVariable.ttf', 'assets/card.svg', 'atoms.js',
  'collection-glue.js', 'data/message.txt', 'dom-intrinsics.js', 'drag-accept.js', 'drag-in.js', 'faults.js', 'frames.js', 'geometry-glue.js',
  'glue.js', 'grant-admission.js', 'group-glue.js', 'http-body.js', 'input-glue.js',
  'markup-editor.js', 'markup-editor.wasm', 'menu-rows.js', 'module-binary.js', 'module-glue.js',
  'module-prelude.js', 'motion-glue.js', 'navigation.js', 'page-drag.js', 'presence-glue.js', 'prompt-glue.js',
  'shortcut-keys.js', 'timer-glue.js', 'timer-observations.js', 'timer-waits-glue.js', 'touch-action.js',
];
const wasmLaunchFiles = ['documents-glue.js', 'storage-environment.js'];

const source = `font "Fixture"
  400 = "assets/InterVariable.ttf"

routes nav
  home "/"
  visit "/visit/:name"

component App
  state opened = false
  resource fetched = fetched(opened) as shape string
  action open
    opened = true
  view
    column
      text t("title") font-family="Fixture" width=120 line-clamp=1 testId="title" hatch="files"
      textarea markup="markdown" value="**Editor**" testId="editor"
      button "Load files" press=open testId="load"
      if opened
        text fetched testId="fetched"
        image "assets/card.svg" testId="card"
`;

function save(dir, name, body) {
  const file = join(dir, name);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, body);
}

function appFiles(dir, base, version, { pageModule }) {
  save(dir, 'app.json', JSON.stringify({ name: 'File Pinning', app: { id: 'test.file-pinning', name: 'File Pinning' },
    host: { web: { base } }, ...(pageModule ? { hatches: { files: ['web'] } } : {}) }));
  save(dir, 'app.contract', pageModule ? source : source.replace(' hatch="files"', ''));
  save(dir, 'strings/en.json', JSON.stringify({ title: 'Files' }));
  // Additional languages split only when their compressed table exceeds 4 KiB.
  const padding = Array.from({ length: 160 }, (_, i) => createHash('sha256').update(String(i)).digest('hex')).join('');
  save(dir, 'strings/de.json', JSON.stringify({ title: `Dateien ${padding}` }));
  mkdirSync(join(dir, 'assets'), { recursive: true });
  copyFileSync(join(repo, 'host/apple/tests/fonts/InterVariable.ttf'), join(dir, 'assets/InterVariable.ttf'));
  save(dir, 'assets/card.svg', `<svg xmlns="http://www.w3.org/2000/svg" width="${version}" height="1"/>`);
  if (!pageModule) {
    rmSync(join(dir, 'modules'), { recursive: true, force: true });
    return;
  }
  save(dir, 'modules/web/index.js', `export const hatches = { files: { element() {} } };
export function connect() {
  globalThis.pinnedModule = () => import('./later.js').then(m => m.version);
}
export const element = connect;
`);
  save(dir, 'modules/web/later.js', `export const version = ${version};\n`);
}

async function build(args, env = process.env) {
  const child = Bun.spawn([process.execPath, ...args], { cwd: repo, env, stdout: 'pipe', stderr: 'pipe' });
  const [code, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  expect(code, stdout + stderr).toBe(0);
}

function fetchSource(dir, result) {
  save(dir, 'app.ts', `export const grants = 'net.fetch self';
export async function answer(_source: string, [opened]: [boolean]) {
  if (!opened) return '';
  const response = await fetch('data/message.txt');
  return ${result}response.status + ':' + await response.text();
}
`);
}

async function buildJs(dir, out, base, version, { development = false } = {}) {
  appFiles(dir, base, version, { pageModule: true });
  fetchSource(dir, "(await import('./lazy.ts')).version + ':' + ");
  save(dir, 'lazy.ts', `export const version = ${version};\n`);
  await build(['host/web-js/build.mjs', dir, '--out', out, '--render', 'none', development ? '--dev' : '--production'], {
    ...process.env, EXACT_UPDATE_TRUST: development ? 'development' : 'production',
  });
  // The site hosts a data document alongside its build (LLP 1016 D6).
  save(out, 'data/message.txt', String(version));
}

function receipt(dist) {
  save(dist, '.exact-build.json', JSON.stringify({ exactBuild: 1, target: 'js', files: buildFileCards(dist) }));
}

function jsRequestPaths(dist, { development = false } = {}) {
  const { files } = JSON.parse(readFileSync(join(dist, 'routes.json'), 'utf8'));
  const hashed = jsHashedFiles.map(name => {
    const path = files[name];
    const dot = name.lastIndexOf('.');
    const pattern = new RegExp(`^${name.slice(0, dot)}-[A-Za-z0-9_-]{8}\\.${name.slice(dot + 1)}$`);
    expect(path, `${dist}: emitted path for ${name}`).toMatch(pattern);
    return path;
  });
  const emitted = Object.values(files);
  // Rolldown's chunks are keyed by their emitted names in the inventory.
  const stems = development ? [...jsChunkStems, ...jsDevelopmentChunkStems] : jsChunkStems;
  const chunks = stems.map(stem => {
    const prefix = stem + '-';
    const matches = emitted.filter(path => path.startsWith(prefix) && /^[\w-]{8}\.js$/.test(path.slice(prefix.length)));
    expect(matches, `${dist}: expected one emitted ${stem} chunk`).toHaveLength(1);
    return matches[0];
  });
  return [...hashed, ...chunks, ...jsFixedFiles];
}

async function serving(handler, run) {
  const server = createServer(handler);
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  try { await run(`http://127.0.0.1:${server.address().port}`); }
  finally { server.closeAllConnections(); await new Promise(ok => server.close(ok)); }
}

async function open(browser, url, { pageModule = true, agent = false } = {}) {
  const page = await browser.newPage({ locale: 'de-DE' });
  page.setDefaultTimeout(fileTimeoutMs);
  const requests = [];
  const pending = new Set();
  page.on('request', request => {
    if (request.isNavigationRequest() && request.url() === url) return;
    requests.push(request);
    pending.add(request);
  });
  page.on('requestfinished', request => pending.delete(request));
  page.on('requestfailed', request => pending.delete(request));
  expect((await page.goto(url)).status(), url).toBe(200);
  await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent.startsWith('Dateien'));
  if (pageModule) await page.waitForFunction(() => typeof globalThis.pinnedModule === 'function');
  await page.waitForFunction(() => document.querySelector('[data-testid="editor"]')?.exactMarkup != null);
  if (agent) await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
  return { page, requests, pending };
}

async function expectRequests({ page, requests, pending }, fileRoot, expected, name) {
  const missing = () => {
    const urls = requests.map(request => request.url());
    return expected.filter(path => {
      const index = urls.indexOf(fileRoot + path);
      if (index < 0) return true;
      urls.splice(index, 1);
      return false;
    });
  };
  const ready = Promise.withResolvers();
  const check = () => { if (pending.size === 0 && missing().length === 0) ready.resolve(); };
  page.on('requestfinished', check);
  page.on('requestfailed', check);
  try {
    check();
    await waitAtMost(ready.promise, fileTimeoutMs, () => {
      const outside = requests.map(request => request.url()).filter(url => !url.startsWith(fileRoot));
      const unfinished = [...pending].map(request => request.url());
      throw new Error(`${name}: file requests did not settle under ${fileRoot}\n` +
        `missing: ${JSON.stringify(missing())}\nunfinished: ${JSON.stringify(unfinished)}\n` +
        `outside: ${JSON.stringify(outside)}`);
    });
  } finally {
    page.off('requestfinished', check);
    page.off('requestfailed', check);
  }
  const outcomes = await Promise.all(requests.map(async request => {
    const response = await request.response();
    if (response && !response.ok()) return `${request.url()} returned HTTP ${response.status()}`;
    const failure = request.failure()?.errorText;
    if (!response || failure) return `${request.url()} failed: ${failure ?? 'no response'}`;
    return null;
  }));
  const urls = requests.map(request => request.url());
  expect(urls.filter(url => !url.startsWith(fileRoot)), `${name}: requests outside ${fileRoot}`).toEqual([]);
  expect(urls.slice(outcomes.length), `${name}: requests after the fixture settled`).toEqual([]);
  expect(outcomes.filter(Boolean), `${name}: unsuccessful file loads`).toEqual([]);
  expect(urls.map(url => url.slice(fileRoot.length)).sort(), `${name}: requested paths`).toEqual([...expected].sort());
}

async function loadFiles(page, { pageModule = true } = {}) {
  const image = page.getByTestId('card');
  await page.getByTestId('load').click();
  const [answer, width, module] = await Promise.all([
    page.waitForFunction(() => document.querySelector('[data-testid="fetched"]')?.textContent || false).then(handle => handle.jsonValue()),
    image.evaluate(async img => { await img.decode(); return img.naturalWidth; }),
    pageModule ? page.evaluate(() => globalThis.pinnedModule()) : null,
  ]);
  return { answer, width, module };
}

const engineTest = await engineTests();
const engines = ['chromium', 'firefox', 'webkit'];
describe('JS target', () => {
  let workspace, root, mounted, development, next, published, release, rootPaths, mountedPaths, developmentPaths;
  beforeAll(async () => {
    mkdirSync(target, { recursive: true });
    workspace = mkdtempSync(join(target, 'file-pinning-'));
    root = join(workspace, 'root');
    mounted = join(workspace, 'mounted');
    development = join(workspace, 'development');
    next = join(workspace, 'next');
    await buildJs(join(workspace, 'app'), root, '/', 11);
    await buildJs(join(workspace, 'mounted-app'), mounted, mount, 11);
    await buildJs(join(workspace, 'app'), development, '/', 11, { development: true });
    await buildJs(join(workspace, 'next-app'), next, '/', 22);
    rootPaths = jsRequestPaths(root);
    mountedPaths = jsRequestPaths(mounted);
    developmentPaths = jsRequestPaths(development, { development: true });
    published = join(workspace, 'origin');
    const result = await publishRoot({ origin: new DirectoryOrigin(published), row: {}, web: root });
    release = `/${webReleasePath(result.root)}/`;
  }, 120_000);
  afterAll(() => { if (workspace) rmSync(workspace, { recursive: true, force: true }); });

  for (const engine of engines) {
    engineTest[engine](`${engine}: file requests stay under the root, mount, generation and release`, async () => {
      const browser = await suiteBrowser(engine);
      const stage = join(workspace, `${engine}-stage`), dist = join(workspace, `${engine}-dist`);
      cpSync(development, stage, { recursive: true });
      receipt(stage);
      replaceBuild(stage, dist);
      const generation = `/.exact/gen/${generationOf(dist)}/`;
      try {
        for (const [name, base, prefix, paths, handler] of [
          ['root', '/', '/', rootPaths, (req, res) => serveBuildTree(root, req, res)],
          ['mount', mount, mount, mountedPaths, (req, res) => serveBuildTree(mounted, req, res)],
          ['generation', '/', generation, developmentPaths, (req, res) => serveBuildTree(dist, req, res)],
          ['release', '/', release, rootPaths, (req, res) => serveStatic(published, req, res)],
        ]) await serving(handler, async origin => {
          const agent = name === 'generation';
          const url = origin + base.slice(0, -1) + visit + (agent ? '&agent=1&locale=de-DE' : '');
          const loaded = await open(browser, url, { agent });
          expect(await loadFiles(loaded.page)).toEqual({ answer: '11:200:11', width: 11, module: 11 });
          const expected = engine === 'webkit' && !agent ? [...paths, 'manifest.json'] : paths;
          await expectRequests(loaded, origin + prefix, expected, name);
        });
      } finally { await browser.close(); }
    }, 60_000);

    engineTest[engine](`${engine}: an open page keeps its lazy module, image and data after publication`, async () => {
      const browser = await suiteBrowser(engine);
      const dist = join(workspace, `${engine}-swap`), stage = join(workspace, `${engine}-next`);
      cpSync(root, dist, { recursive: true });
      cpSync(next, stage, { recursive: true });
      receipt(dist);
      receipt(stage);
      const earlier = generationOf(dist);
      try {
        await serving((req, res) => serveBuildTree(dist, req, res), async origin => {
          const { page, requests } = await open(browser, origin + visit);
          const firstRequests = requests.length;
          replaceBuild(stage, dist);
          expect(generationOf(dist)).not.toBe(earlier);

          const held = await loadFiles(page);
          expect(held).toEqual({ answer: '11:200:11', width: 11, module: 11 });
          const { files } = JSON.parse(readFileSync(join(root, 'routes.json'), 'utf8'));
          const late = ['data/message.txt', files['assets/card.svg'], 'modules/later.js'];
          const urls = requests.map(request => request.url());
          for (const path of late) {
            const url = `${origin}/.exact/gen/${earlier}/${path}`;
            expect(urls.slice(0, firstRequests)).not.toContain(url);
            expect(urls.slice(firstRequests)).toContain(url);
          }
          const fresh = await open(browser, origin + visit);
          expect(await loadFiles(fresh.page)).toEqual({ answer: '22:200:22', width: 22, module: 22 });
        });
      } finally { await browser.close(); }
    }, 60_000);
  }
});

async function buildWasm(dir, dist, pageModule) {
  appFiles(dir, '/', 11, { pageModule });
  fetchSource(dir, '');
  await build(['host/web/build.mjs', 'file-pinning-web', '--wasm'], {
    ...process.env, EXACT_UPDATE_TRUST: 'development', EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist, EXACT_WEB_LINK: 'all',
  });
  const hash = createHash('sha256').update(readFileSync(join(dist, 'app.wasm'))).digest('hex').slice(0, 16);
  return `app.wasm?v=${hash}`;
}

// The hourly web-build-test step owns the wasm builds.
if (process.env.EXACT_GLUE_FAST !== '1') describe('wasm target', () => {
  let workspace, root, published, release, rootWasm, releaseWasm;
  beforeAll(async () => {
    mkdirSync(target, { recursive: true });
    workspace = mkdtempSync(join(target, 'file-pinning-wasm-'));
    const dir = join(workspace, 'file-pinning');
    root = join(workspace, 'root');
    const dist = join(workspace, 'dist');
    rootWasm = await buildWasm(dir, root, true);
    // The wasm deploy inventory omits page modules. Exercise the module on the standalone build.
    releaseWasm = await buildWasm(dir, dist, false);
    published = join(workspace, 'origin');
    const result = await publishRoot({ origin: new DirectoryOrigin(published), row: {}, web: dist });
    release = `/${webReleasePath(result.root)}/`;
  }, 600_000);
  afterAll(() => { if (workspace) rmSync(workspace, { recursive: true, force: true }); });

  for (const engine of engines) {
    engineTest[engine](`${engine}: file requests stay under the root and release`, async () => {
      const browser = await suiteBrowser(engine);
      try {
        for (const [name, tree, prefix, wasm] of [['root', root, '/', rootWasm], ['release', published, release, releaseWasm]]) {
          const pageModule = name === 'root';
          const timerRequested = Promise.withResolvers();
          const releaseTimer = Promise.withResolvers();
          await serving(async (req, res) => {
            // The site's same-origin data endpoint lives alongside the published files.
            if (req.url === prefix + 'data/message.txt') return res.end('wasm fixture data');
            // Hold the module that discovers the timer dependencies after boot.
            if (name === 'root' && req.url === '/timer-glue.js') {
              timerRequested.resolve();
              await releaseTimer.promise;
            }
            return serveStatic(tree, req, res);
          }, async origin => {
            try {
              const load = await open(browser, origin + visit, { pageModule });
              const { page, requests } = load;
              const loaded = await loadFiles(page, { pageModule });
              expect(loaded).toEqual({ answer: '200:wasm fixture data', width: 11, module: pageModule ? 11 : null });
              const hasLaunchQueue = await page.evaluate(() => Boolean(globalThis.launchQueue));
              if (hasLaunchQueue) await page.waitForFunction(() => globalThis.exact?.documents != null);
              const modules = pageModule ? ['native-glue.js', 'modules/index.js', 'modules/later.js'] : [];
              const shared = pageModule || hasLaunchQueue ? ['load-once.js'] : [];
              // WebKit requests the preload and the runtime fetch separately.
              const core = engine === 'webkit' ? [wasm, wasm] : [wasm];
              if (name === 'root') {
                await waitAtMost(timerRequested.promise, fileTimeoutMs, () => { throw new Error('timer-glue.js was not requested'); });
                expect(requests.map(request => request.url())).not.toContain(origin + '/timer-waits-glue.js');
              }
              const expected = [...core, ...wasmRequests, ...modules, ...shared, ...(hasLaunchQueue ? wasmLaunchFiles : [])];
              releaseTimer.resolve();
              await page.waitForFunction(() => typeof globalThis.exact?.createTimerScheduler === 'function');
              await expectRequests(load, origin + prefix, expected, name);
            } finally { releaseTimer.resolve(); }
          });
        }
      } finally { await browser.close(); }
    }, 60_000);
  }
});
