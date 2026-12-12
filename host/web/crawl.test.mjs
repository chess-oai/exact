import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { posix, resolve, win32 } from 'node:path';
import { buildPageFiles, renderEntryPages, writeCrawlerFiles } from './crawl.mjs';
import { listPublicFiles, publicFileCards, serveBuildTree, serveStatic, staticFile } from './serve.mjs';
import { webCompiler } from '../web-js/module.mjs';

const ORIGIN = 'https://site.invalid';
const page = (location, more = {}) => ({ location, notfound: false, status: 200, robots: null, page: '<html>', ...more });

// A render entry's `--build` output (exact_render::main_with): its pages from a run that succeeded; else every page's
// error and every line that is no page's, a last line cut short passed over, then the entry's stderr or its exit status
test("a render entry's build gives its pages, or every page's error and why the run failed", () => {
  const lines = (...pages) => pages.map(p => JSON.stringify(p) + '\n').join('');
  expect(renderEntryPages('app-render', { status: 0, stdout: lines(page('/')), stderr: '' })).toEqual([page('/')]);
  const run = more => () => renderEntryPages('app-render', { stdout: '', stderr: '', ...more });
  expect(run({ status: 1, stdout: lines(page('/'), { location: '/drawn', error: 'refused' }, { location: '/404.html', error: 'refused too' }) + '{"location":"/cu' }))
    .toThrow(new Error('app-render /drawn: refused\napp-render /404.html: refused too\napp-render exited with 1'));
  expect(run({ status: 101, stderr: 'error[E0425]: cannot find value\n' })).toThrow(new Error('error[E0425]: cannot find value'));
  expect(run({ status: null, signal: 'SIGKILL', stdout: lines(page('/')) + '{"loc' })).toThrow(new Error('app-render exited with SIGKILL'));
  expect(run({ status: 101, stdout: 'debug: asked\n42\nnull\n', stderr: "thread 'main' panicked\n" })).toThrow(new Error(
    ["app-render printed a line that is no page's: debug: asked", "app-render printed a line that is no page's: 42",
      "app-render printed a line that is no page's: null", "thread 'main' panicked"].join('\n')));
  expect(() => renderEntryPages('app-render', { error: new Error('spawnSync cargo ENOBUFS') })).toThrow(new Error('app-render: spawnSync cargo ENOBUFS'));
});
const written = (pages, origin = ORIGIN, before = () => {}, routes = []) => {
  const dir = mkdtempSync(resolve(tmpdir(), 'crawl-'));
  try {
    before(dir);
    const read = f => statSync(resolve(dir, f), { throwIfNoEntry: false })?.isFile() ? readFileSync(resolve(dir, f), 'utf8') : null;
    writeCrawlerFiles(dir, pages, origin, routes);
    return { robots: read('robots.txt'), sitemap: read('sitemap.xml') };
  } finally { rmSync(dir, { recursive: true, force: true }); }
};
const locs = sitemap => [...(sitemap ?? '').matchAll(/<loc>([^<]*)<\/loc>/g)].map(m => m[1]);

test('build page paths preserve encoded separators on POSIX and Windows', () => {
  const routes = [{ name: 'product', pattern: '/product/:id' }];
  const pages = ['/', '/about', '/product/plain', '/product/plain%2F', '/product/%252F', '/404.html'].map(location => page(location, { notfound: location === '/404.html' }));
  for (const [paths, dir] of [[posix, '/site/dist'], [win32, 'C:\\site\\dist']]) {
    expect(buildPageFiles(dir, pages, routes, paths)).toEqual([
      'index.html', 'about/index.html', 'product/plain/index.html', 'product/plain%2F/index.html', 'product/%252F/index.html', '404.html',
    ]);
    for (const location of ['/product/foo%2F..', '/product/a%2F.%2Fb', '/product/%zz', '/product/a%5Cb', '/product/%00']) {
      expect(() => buildPageFiles(dir, [page(location)], routes, paths)).toThrow('route `product`');
    }
    expect(() => buildPageFiles(dir, [page('/a'), page('/%61')], [], paths)).toThrow('same page file');
    expect(() => buildPageFiles(dir, [page('/a'), page('/a/index.html')], [], paths)).toThrow('inside the page file');
    expect(() => buildPageFiles(dir, [page('/404.html', { notfound: true }), page('/404.html')], [], paths)).toThrow('inside the page file');
  }
  expect(() => buildPageFiles('C:\\site\\dist', [page('/a'), page('/A')], [], win32)).toThrow('same page file');
});

// A host looks a page's file up by the path's decoded segments (`filePathOf`), so it gives the file to each spelling of
// the path, and one of those may be a literal route's (LLP 1048.000 D7). A route rendered per request is not looked up by
// file, and a parameter route's value at that spelling is a URL nothing needs to link.
test('build pages refuse a file that a literal route the browser draws is served from', () => {
  const listed = { name: 'product', pattern: '/product/:id', render: 'build' }, amp = render => ({ name: 'amp', pattern: '/product/a&b', render });
  for (const render of ['client', 'build']) {
    expect(() => buildPageFiles('/site/dist', [page('/product/a%26b')], [amp(render), listed])).toThrow('route `product` page "/product/a%26b" (value "a&b"): its file product/a&b/index.html is also served at "/product/a&b", which is route `amp`\'s');
  }
  expect(buildPageFiles('/site/dist', [page('/product/a&b')], [amp('build'), { ...listed, render: 'client' }])).toEqual(['product/a&b/index.html']);
  for (const render of ['request', 'cached']) {
    expect(buildPageFiles('/site/dist', [page('/product/a%26b')], [amp(render), listed])).toEqual(['product/a&b/index.html']);
  }
  for (const location of ['/product/plain', '/product/caf%C3%A9', '/product/a%2Fb', '/product/a%26c', '/product/50%25']) {
    expect(buildPageFiles('/site/dist', [page(location)], [amp('client'), listed])).toHaveLength(1);
  }
});

test('build pages keep hidden names and reject only dot path segments', () => {
  const locations = ['/.well-known/security.txt', '/product/.draft', '/product/%2Edraft'];
  for (const location of locations) {
    expect(buildPageFiles('/site/dist', [page(location)], [])).toEqual([
      location.replace('%2E', '.').slice(1) + '/index.html',
    ]);
  }
  for (const location of ['/a/.', '/a/..', '/a/%2e', '/a/.%2E', '/a/%2e.', '/a/%2E%2e']) {
    expect(() => buildPageFiles('/site/dist', [page(location)], [])).toThrow('unsafe page path');
  }
});

test('build pages reject case and Unicode aliases on macOS before writing', () => {
  for (const locations of [
    ['/product/Alice', '/product/alice'], ['/caf%C3%A9', '/cafe%CC%81'],
  ]) {
    expect(() => buildPageFiles('/site/dist', locations.map(location => page(location)), [], posix, 'darwin'))
      .toThrow('same page file');
  }
  expect(() => buildPageFiles('/site/dist', [page('/A'), page('/a/index.html')], [], posix, 'darwin'))
    .toThrow('inside the page file');
  // A control character's escape has two digits, so it is no other byte's escape followed by a letter.
  expect(buildPageFiles('/site/dist', [page('/p/%01a'), page('/p/%1A')], [], posix, 'darwin'))
    .toEqual(['p/%01a/index.html', 'p/%1A/index.html']);
});

test('a wasm build serves and inventories its generated crawler files', async () => {
  mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });
  const dir = mkdtempSync(resolve(import.meta.dir, '../../target/crawl-serve-'));
  const server = createServer((req, res) => serveStatic(dir, req, res));
  try {
    writeCrawlerFiles(dir, [page('/')], ORIGIN, []);
    expect(listPublicFiles(dir)).toEqual(['robots.txt', 'sitemap.xml']);
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    for (const [name, type] of [['robots.txt', 'text/plain'], ['sitemap.xml', 'application/xml']]) {
      expect(staticFile(dir, '/' + name)?.route).toBe('/' + name);
      const response = await fetch(`http://127.0.0.1:${server.address().port}/${name}`);
      expect(response.status).toBe(200);
      expect(response.headers.get('content-type')).toContain(type);
      expect(await response.text()).toBe(readFileSync(resolve(dir, name), 'utf8'));
    }
  } finally {
    await new Promise(ok => server.close(ok));
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a wasm build inventories, digests, and serves its page modules under modules/', async () => {
  mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });
  const dir = mkdtempSync(resolve(import.meta.dir, '../../target/modules-serve-'));
  const server = createServer((req, res) => serveStatic(dir, req, res));
  try {
    mkdirSync(resolve(dir, 'modules/sub'), { recursive: true });
    writeFileSync(resolve(dir, 'modules/index.js'), 'export const page = 1;\n');
    writeFileSync(resolve(dir, 'modules/sub/helper.js'), 'export const helper = 2;\n');
    expect(listPublicFiles(dir)).toEqual(['modules/index.js', 'modules/sub/helper.js']);
    const cards = await publicFileCards(dir);
    expect(cards.map(c => c.name)).toEqual(['modules/index.js', 'modules/sub/helper.js']);
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    for (const file of ['modules/index.js', 'modules/sub/helper.js']) {
      expect(staticFile(dir, '/' + file)?.route).toBe('/' + file);
      const response = await fetch(`http://127.0.0.1:${server.address().port}/${file}`);
      expect(response.status).toBe(200);
      expect(await response.text()).toBe(readFileSync(resolve(dir, file), 'utf8'));
    }
  } finally {
    await new Promise(ok => server.close(ok));
    rmSync(dir, { recursive: true, force: true });
  }
});

// The sitemap keeps what the render server's keeps (serve.rs `indexed`): a page whose status is 200 or 503 and that
// says neither `noindex` nor `none`. A canonical URL naming another page does not leave a page out, as on the server.
test('the sitemap lists the pages a crawler should index, against the origin', () => {
  const { robots, sitemap } = written([
    page('/'), page('/late', { status: 503 }), page('/gone', { status: 410 }), page('/missing', { notfound: true, status: 404 }),
    page('/hidden', { robots: 'noindex, follow' }), page('/none', { robots: 'none' }),
    page('/copy', { page: '<link rel="canonical" href="https://site.invalid/">' }),
    page('/self', { page: '<link rel="canonical" href="https://site.invalid/self">' }),
    page('/a%20b?x=1&y=2'),
  ], ORIGIN + '/');
  expect(locs(sitemap)).toEqual(['https://site.invalid/', 'https://site.invalid/late', 'https://site.invalid/copy', 'https://site.invalid/self', 'https://site.invalid/a%20b?x=1&amp;y=2']);
  expect(robots).toBe('User-agent: *\nAllow: /\nSitemap: https://site.invalid/sitemap.xml\n');
});

test('without an origin or a page to list there is no sitemap, and robots.txt names none', () => {
  for (const [pages, origin] of [[[page('/')], null], [[page('/missing', { notfound: true, status: 404 })], ORIGIN], [[], ORIGIN]]) {
    expect(written(pages, origin)).toEqual({ robots: 'User-agent: *\nAllow: /\n', sitemap: null });
  }
});

// A route at /sitemap.xml or /robots.txt is the app's page there: its directory stays, and nothing is written over it.
test('a route the app renders at either path keeps it', () => {
  const routed = dir => { for (const f of ['sitemap.xml', 'robots.txt']) mkdirSync(resolve(dir, f)); };
  expect(written([page('/')], ORIGIN, routed)).toEqual({ robots: null, sitemap: null });
});

test('declared request routes keep crawler paths even without built pages', () => {
  for (const path of ['/robots.txt', '/sitemap.xml']) {
    const routes = [{ pattern: path, render: 'request', notfound: false }];
    const files = written([page('/')], ORIGIN, () => {}, routes);
    expect(files[path.slice(1).split('.')[0]]).toBeNull();
  }
});

test('a route with a parameter does not claim either path', () => {
  const files = written([page('/')], ORIGIN, () => {}, [{ pattern: '/:slug', render: 'request', notfound: false }]);
  expect(files.robots).toContain('Allow: /');
  expect(locs(files.sitemap)).toEqual(['https://site.invalid/']);
});


test('robots directives use their names, not values', () => {
  const { sitemap } = written([
    page('/preview', { robots: 'max-image-preview:none' }),
    page('/other', { robots: 'follow, noarchive:none' }),
    page('/hidden', { robots: 'follow, NoIndex' }),
    page('/none', { robots: 'NoNe:example' }),
  ]);
  expect(locs(sitemap)).toEqual(['https://site.invalid/preview', 'https://site.invalid/other']);
});

// No page file is a name Windows refuses: a device name, with any extension or in any case, keeps its first letter
// escaped, as the servers look it up.
test('a page at a Windows device name is written with its first letter escaped', () => {
  const pages = ['/docs/con', '/CON', '/aux.html', '/x/Nul', '/com1', '/lpt9.txt', '/com%C2%B9', '/console', '/com10', '/con-tact'].map((location) => page(location));
  for (const [paths, dir] of [[posix, '/site/dist'], [win32, 'C:\\site\\dist']]) {
    expect(buildPageFiles(dir, pages, [], paths)).toEqual(['docs/%63on/index.html', '%43ON/index.html', '%61ux.html/index.html', 'x/%4Eul/index.html',
      '%63om1/index.html', '%6Cpt9.txt/index.html', '%63om¹/index.html', 'console/index.html', 'com10/index.html', 'con-tact/index.html']);
  }
});

// expo/exact#414: a route declared percent-encoded, one in Unicode as written and one at a device name are in the
// sitemap at their URLs, and each URL serves its page.
test('a render=build page is served at its sitemap URL however its route spells the path', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(tmpdir(), 'crawl-site-')), out = resolve(dir, 'dist');
  let server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Site', app: { id: 'test.site', name: 'Site', origin: 'https://site.invalid' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), 'routes nav\n  home "/" render=build\n  encoded "/item/caf%C3%A9" render=build\n  literal "/word/naïve" render=build\n'
      + '  device "/docs/con" render=build\n\ncomponent App\n  view\n    text `Page ${top(nav).name}`\n');
    const built = spawnSync(process.execPath, ['host/web/build.mjs', dir, '--out', out, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    expect(['item/café/index.html', 'word/naïve/index.html', 'docs/%63on/index.html'].map((file) => existsSync(resolve(out, file)))).toEqual([true, true, true]);
    const urls = ['/item/caf%C3%A9', '/word/na%C3%AFve', '/docs/con'];
    expect(locs(readFileSync(resolve(out, 'sitemap.xml'), 'utf8'))).toEqual(['https://site.invalid/', ...urls.map((u) => `https://site.invalid${u}`)]);
    server = createServer((req, res) => serveBuildTree(out, req, res));
    await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
    for (const [path, name] of [[urls[0], 'encoded'], [urls[1], 'literal'], [urls[2], 'device']]) {
      const r = await fetch(`http://127.0.0.1:${server.address().port}${path}`, { headers: { accept: 'text/html' } });
      expect([path, r.status, (await r.text()).includes(`Page ${name}`)]).toEqual([path, 200, true]);
    }
  } finally {
    if (server) { server.closeAllConnections(); await new Promise((ok) => server.close(ok)); }
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);
