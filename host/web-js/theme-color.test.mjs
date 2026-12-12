import { test, expect, afterEach } from 'bun:test';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';
import { glueDeclarations } from '../web/tests/glue-fixture.mjs';
import { syncThemeColor, cssThemeColor, resetThemeColor } from './theme-color.js';
import { themeColorInert } from './glue.mjs';
import { webThemeColors } from '../../scripts/app-icons.mjs';
import { webHead } from '../../scripts/web-head.mjs';
import { renderer } from './render.mjs';
import { renderedPages } from './rendered-pages.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const engineTest = await engineTests(['chromium']);

const ROOT = resolve(import.meta.dir, '../..');
const saved = {
  document: globalThis.document,
  getComputedStyle: globalThis.getComputedStyle,
  matchMedia: globalThis.matchMedia,
  OffscreenCanvas: globalThis.OffscreenCanvas,
  exact: globalThis.exact,
};

function makeFakeDom({ manifestTags = [], rootVars = {}, dark = false } = {}) {
  const listeners = [];
  let isDark = dark;
  let scheme = '';
  // Every write to the head's tags, a probe's included.
  let writes = 0;

  const makeMeta = (attrs = {}) => {
    const map = new Map(Object.entries(attrs));
    const el = {
      tagName: 'META',
      style: { color: '' },
      isConnected: false,
      get dataset() {
        return { exactTheme: map.get('data-exact-theme') };
      },
      get content() { return map.get('content') ?? ''; },
      set content(v) { writes++; map.set('content', String(v)); },
      getAttribute: k => (map.has(k) ? map.get(k) : null),
      setAttribute: (k, v) => { writes++; map.set(k, String(v)); },
      removeAttribute: k => { writes++; map.delete(k); },
      remove() {
        writes++;
        const i = headChildren.indexOf(el);
        if (i >= 0) headChildren.splice(i, 1);
        el.isConnected = false;
      },
    };
    return el;
  };

  const headChildren = manifestTags.map(attrs => {
    const el = makeMeta(attrs);
    el.isConnected = true;
    return el;
  });

  const head = {
    children: headChildren,
    append(el) { writes++; headChildren.push(el); el.isConnected = true; },
    prepend(el) { writes++; headChildren.unshift(el); el.isConnected = true; },
    querySelectorAll(sel) {
      if (sel === 'meta[name="theme-color"]') {
        return headChildren.filter(el => el.getAttribute('name') === 'theme-color');
      }
      if (sel === 'meta[name="theme-color"][data-exact-theme]') {
        return headChildren.filter(el => el.getAttribute('name') === 'theme-color' && el.getAttribute('data-exact-theme') != null);
      }
      return [];
    },
  };

  const resolveExpr = raw => {
    const s = String(raw ?? '').trim();
    if (!s || s === 'not-a-color') return '';
    if (s.startsWith('resolved(')) return s;
    const mVar = /^var\((--[a-z0-9-]+)\)$/i.exec(s);
    if (mVar) return resolveExpr(rootVars[mVar[1]] ?? '');
    const mLd = /^light-dark\(([^,]+),([^)]+)\)$/i.exec(s);
    if (mLd) {
      const effectiveDark = scheme === 'dark' || (scheme !== 'light' && isDark);
      return resolveExpr(effectiveDark ? mLd[2] : mLd[1]);
    }
    return `resolved(${s})`;
  };

  const html = {
    style: {
      get colorScheme() { return scheme; },
      set colorScheme(v) { scheme = v; },
      setProperty(k, v) { rootVars[k] = v; },
      removeProperty(k) { delete rootVars[k]; },
    },
  };

  globalThis.document = {
    head,
    documentElement: html,
    createElement: () => makeMeta(),
  };
  globalThis.getComputedStyle = el => {
    if (el === html) {
      const canvas = rootVars['--exact-root-background'] ?? '';
      return {
        getPropertyValue: name => (name === '--exact-root-background' ? canvas : ''),
        backgroundColor: canvas ? resolveExpr(canvas) : '',
      };
    }
    return { color: resolveExpr(el.style.color) };
  };
  globalThis.matchMedia = query => ({
    get matches() { return query === '(prefers-color-scheme: dark)' ? isDark : query !== 'not all'; },
    addEventListener: (_ev, fn) => listeners.push(fn),
  });
  // A 2D context's fill style: one form for a colour however it is written (here `white` and `#ffffff`, and a
  // computed colour with the one it resolves), and its last value kept when given what needs an element.
  globalThis.OffscreenCanvas = class {
    getContext() {
      let fill = '#000000';
      return {
        get fillStyle() { return fill; },
        set fillStyle(v) {
          const color = /^resolved\((.*)\)$/.exec(v)?.[1] ?? String(v);
          if (color && !/^(var|light-dark)\(|^not-a-color$/i.test(color)) fill = { white: '#ffffff', '#000': '#000000', '#fff': '#ffffff' }[color] ?? color;
        },
      };
    }
  };
  globalThis.exact = {};

  return {
    headChildren,
    rootVars,
    /** The writes since the last read. */
    writes() { const n = writes; writes = 0; return n; },
    setDark(next) { isDark = next; for (const fn of listeners) fn(); },
    setScheme(next) { html.style.colorScheme = next === 'system' ? '' : next; globalThis.exact.syncThemeColor?.(); },
  };
}

afterEach(() => {
  resetThemeColor();
  globalThis.document = saved.document;
  globalThis.getComputedStyle = saved.getComputedStyle;
  globalThis.matchMedia = saved.matchMedia;
  globalThis.OffscreenCanvas = saved.OffscreenCanvas;
  globalThis.exact = saved.exact;
});

test('cssThemeColor normalizes Exact semantic color tokens including inside light-dark()', () => {
  expect(cssThemeColor('-exact-background')).toBe('var(--exact-background)');
  expect(cssThemeColor('light-dark(-exact-background, #14110d)')).toBe('light-dark(var(--exact-background), #14110d)');
  expect(cssThemeColor('var(--brand)')).toBe('var(--brand)');
});

test('strict 3-level precedence: head themeColor > manifest theme_color (dual media) > canvas', () => {
  const dom = makeFakeDom({
    manifestTags: [
      { name: 'theme-color', content: '#000000', media: '(prefers-color-scheme: dark)' },
      { name: 'theme-color', content: '#ffffff' },
    ],
    rootVars: { '--exact-root-background': '#f5e663', '--brand': 'light-dark(#aa0000, #00aa00)' },
  });

  // Level 2 wins over Level 3: canvas never overwrites explicit manifest theme_color.
  syncThemeColor(null);
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('media'), el.getAttribute('data-exact-theme')])).toEqual([
    ['#000000', '(prefers-color-scheme: dark)', null],
    ['#ffffff', null, null],
  ]);

  // Level 1 overrides manifest: disables both dual media tags and resolves var()/light-dark().
  syncThemeColor('var(--brand)');
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('media'), el.getAttribute('data-exact-theme')])).toEqual([
    ['resolved(#aa0000)', null, 'head'],
    ['#000000', 'not all', null],
    ['#ffffff', 'not all', null],
  ]);

  // Scheme change re-resolves active head themeColor while keeping manifest tags disabled.
  dom.setDark(true);
  expect(dom.headChildren[0].content).toBe('resolved(#00aa00)');
  dom.setScheme('light');
  expect(dom.headChildren[0].content).toBe('resolved(#aa0000)');

  // Leaving the route restores exact manifest dual media tags verbatim.
  syncThemeColor(null);
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('media'), el.getAttribute('data-exact-theme')])).toEqual([
    ['#000000', '(prefers-color-scheme: dark)', null],
    ['#ffffff', null, null],
  ]);
});

test('level 3 auto-syncs resolved --exact-root-background when manifest omits theme_color', () => {
  const dom = makeFakeDom({
    manifestTags: [],
    rootVars: { '--exact-root-background': 'light-dark(#f5e663, #14110d)' },
  });

  syncThemeColor();
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('data-exact-theme')])).toEqual([
    ['resolved(#f5e663)', 'canvas'],
  ]);

  // Dynamic root background update + prefers-color-scheme + setScheme re-sync automatically.
  dom.setDark(true);
  expect(dom.headChildren[0].content).toBe('resolved(#14110d)');
  dom.setScheme('light');
  expect(dom.headChildren[0].content).toBe('resolved(#f5e663)');

  dom.rootVars['--exact-root-background'] = '#f1f0ec';
  syncThemeColor();
  expect(dom.headChildren[0].content).toBe('resolved(#f1f0ec)');

  // Active head themeColor overrides canvas, then leaving returns to canvas.
  syncThemeColor('#336699');
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('data-exact-theme')])).toEqual([
    ['resolved(#336699)', 'head'],
  ]);
  syncThemeColor(null);
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('data-exact-theme')])).toEqual([
    ['resolved(#f1f0ec)', 'canvas'],
  ]);

  // Clearing root background removes the synthesized canvas meta tag.
  delete dom.rootVars['--exact-root-background'];
  syncThemeColor();
  expect(dom.headChildren.length).toBe(0);
});

// The wasm host's twin of `syncThemeColor` (document-glue.js), with state of its own.
const twinDeclarations = glueDeclarations(readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8'),
  ['themeBaseline', 'activeHeadTheme', 'watchingThemeScheme', 'themeInk', 'syncThemeColor']);
const hosts = [
  ['the JS target', () => { resetThemeColor(); return syncThemeColor; }],
  ['the wasm host', () => new Function(`${twinDeclarations}\nreturn syncThemeColor;`)()],
];

test.each(hosts)('%s: a served light and dark canvas pair stands until it gives the wrong colour', (_, start) => {
  let syncThemeColor;
  const served = (canvas = 'light-dark(#ffffff, #14110d)') => {
    const dom = makeFakeDom({
      manifestTags: [
        { name: 'theme-color', content: '#14110d', media: '(prefers-color-scheme: dark)', 'data-exact-theme': 'canvas' },
        { name: 'theme-color', content: '#ffffff', 'data-exact-theme': 'canvas' },
      ],
      rootVars: { '--exact-root-background': canvas },
    });
    syncThemeColor = start();
    return dom;
  };
  const tags = dom => dom.headChildren.map(el => [el.content, el.getAttribute('media'), el.getAttribute('data-exact-theme')]);
  const pair = [['#14110d', '(prefers-color-scheme: dark)', 'canvas'], ['#ffffff', null, 'canvas']];

  // The start and a change of the system's scheme write nothing: the browser takes the right tag by its media.
  let dom = served();
  syncThemeColor(null);
  dom.setDark(true);
  dom.setDark(false);
  expect([tags(dom), dom.writes()]).toEqual([pair, 0]);

  // `setScheme` against the system's scheme: the pair's media would give the other half, so one resolved tag
  // replaces it, and follows the scheme from then on.
  dom.setScheme('dark');
  expect(tags(dom)).toEqual([['resolved(#14110d)', null, 'canvas']]);
  dom.setScheme('system');
  expect(tags(dom)).toEqual([['resolved(#ffffff)', null, 'canvas']]);
  dom.setDark(true);
  expect(tags(dom)).toEqual([['resolved(#14110d)', null, 'canvas']]);
  // Its own tag, once right, is not written again.
  dom.writes();
  syncThemeColor();
  expect(dom.writes()).toBe(0);

  // `setScheme` to the scheme the system has keeps the pair until the system leaves it.
  dom = served();
  dom.setScheme('light');
  syncThemeColor(null);
  expect(tags(dom)).toEqual(pair);
  dom.setDark(true);
  expect(tags(dom)).toEqual([['resolved(#ffffff)', null, 'canvas']]);

  // A `head themeColor` takes the pair's place; leaving it returns to the canvas in the scheme shown.
  dom = served();
  syncThemeColor('#336699');
  expect(tags(dom)).toEqual([['resolved(#336699)', null, 'head']]);
  syncThemeColor(null);
  expect(tags(dom)).toEqual([['resolved(#ffffff)', null, 'canvas']]);
  dom.setDark(true);
  expect(tags(dom)).toEqual([['resolved(#14110d)', null, 'canvas']]);

  // A root background the pair does not give replaces it.
  dom = served();
  dom.rootVars['--exact-root-background'] = '#f1f0ec';
  syncThemeColor(null);
  expect(tags(dom)).toEqual([['resolved(#f1f0ec)', null, 'canvas']]);

  // So does one whose other half the pair does not give: the browser would take that tag when the scheme changes.
  for (const dark of [false, true]) {
    dom = served();
    dom.setDark(dark);
    dom.rootVars['--exact-root-background'] = dark ? 'light-dark(#f1f0ec, #14110d)' : 'light-dark(#ffffff, #303030)';
    syncThemeColor(null);
    expect(tags(dom)).toEqual([[dark ? 'resolved(#14110d)' : 'resolved(#ffffff)', null, 'canvas']]);
  }

  // The pair stands for the same colours written another way.
  dom = served('light-dark(white, #14110d)');
  syncThemeColor(null);
  dom.setDark(true);
  expect([tags(dom), dom.writes()]).toEqual([pair, 0]);

  // Where no 2D context can be made, colours written differently are taken as different: one resolved tag.
  dom = served('light-dark(white, #14110d)');
  globalThis.OffscreenCanvas = class { getContext() { return null; } };
  syncThemeColor(null);
  expect(tags(dom)).toEqual([['resolved(white)', null, 'canvas']]);
});

test('hydrating from a prerendered head override restores manifest baseline on route leave', () => {
  const dom = makeFakeDom({
    manifestTags: [
      { name: 'theme-color', content: '#000000', 'data-exact-media': '(prefers-color-scheme: dark)', media: 'not all' },
      { name: 'theme-color', content: '#ffffff', 'data-exact-media': '', media: 'not all' },
      { name: 'theme-color', content: '#f5e663', 'data-exact-theme': 'head' },
    ],
  });

  // The served head tag already gives the colour, and stands as written.
  syncThemeColor('#f5e663');
  expect(dom.headChildren.find(el => el.getAttribute('data-exact-theme') === 'head')?.content).toBe('#f5e663');

  // Navigating away to a route without head themeColor restores the manifest baseline cleanly.
  syncThemeColor(null);
  expect(dom.headChildren.map(el => [el.content, el.getAttribute('media'), el.getAttribute('data-exact-media')])).toEqual([
    ['#000000', '(prefers-color-scheme: dark)', null],
    ['#ffffff', null, null],
  ]);
});

test('render.mjs complete prerenders obey head themeColor > manifest theme_color > root canvas', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-theme-color-'));
  try {
    const buildAndRender = async (manifestExtra, contractSource, path = '/') => {
      const appDir = join(dir, Math.random().toString(36).slice(2));
      const outDir = join(appDir, 'dist');
      mkdirSync(appDir, { recursive: true });
      writeFileSync(join(appDir, 'app.json'), JSON.stringify({
        name: 'ThemeColor',
        app: { id: 'com.exact.themecolor', name: 'ThemeColor' },
        ...manifestExtra,
      }));
      writeFileSync(join(appDir, 'app.contract'), contractSource);
      execFileSync(process.execPath, [resolve(ROOT, 'host/web-js/build.mjs'), appDir, '--out', outDir, '--render', 'js'], {
        cwd: ROOT,
        env: { ...process.env, EXACT_WEB_COMPILER: resolve(ROOT, 'target/debug/exact-web-js') },
        stdio: 'pipe',
      });
      const render = renderer(outDir);
      return await render(path);
    };

    // 1. head themeColor disables manifest theme_color (preserving data-exact-media) and emits head tag.
    const override = await buildAndRender(
      { theme_color: '#ffffff', color_scheme_dark: { theme_color: '#000000' } },
      'routes nav\n  home "/" render=build\ncomponent App\n  view\n    column background-color="#111111"\n      head title="Promo" themeColor="#f5e663"\n      text "promo"\n',
    );
    expect(override.html).toContain('<meta name="theme-color" content="#000000" data-exact-media="(prefers-color-scheme: dark)" media="not all">');
    expect(override.html).toContain('<meta name="theme-color" content="#ffffff" data-exact-media="" media="not all">');
    expect(override.html).toContain('<meta name="theme-color" content="#f5e663" data-exact-theme="head">');

    // 2. Explicit manifest theme_color is never overwritten by root background-color.
    const manifestWins = await buildAndRender(
      { theme_color: '#336699' },
      'routes nav\n  home "/" render=build\ncomponent App\n  view\n    column background-color="#f5e663"\n      text "home"\n',
    );
    expect(manifestWins.html).toContain('<meta name="theme-color" content="#336699">');
    expect(manifestWins.html).not.toContain('data-exact-theme="canvas"');

    // 3. No manifest theme_color & no head themeColor -> prerender emits resolved root canvas.
    const canvasFallback = await buildAndRender(
      {},
      'routes nav\n  home "/" render=build\ncomponent App\n  view\n    column background-color="#f5e663"\n      text "home"\n',
    );
    expect(canvasFallback.html).toContain('data-exact-theme="canvas"');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// The rule on a real page: what a browser gives back for a declared colour is what it computes for the canvas.
const servedApp = canvas => `routes nav
  home "/" render=build

component App
  state promo = false
  state deep = false
  action scheme(to: string)
    setScheme(to)
  action toggle
    promo = !promo
  action deepen
    deep = true
  view
    column background-color=${canvas}
      if promo
        head themeColor="#336699"
      button "Dark" press=scheme("dark") testId="dark"
      button "System" press=scheme("system") testId="system"
      button "Promo" press=toggle testId="promo"
      button "Deepen" press=deepen testId="deepen"
`;
/** A light page of the app once it has adopted its document: `tags()` is the head's theme-color tags and every
 *  change to them since the last read, and `press` a button followed until the first tag gives `content`. */
const served = (canvas, check) => renderedPages(servedApp(canvas), async (_, html, dist) => {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
    const path = new URL(req.url).pathname;
    return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ colorScheme: 'light' });
    // Every change to the head's theme-color tags once the parser has written them.
    await page.addInitScript(() => {
      const theme = node => node.nodeName === 'META' && node.name === 'theme-color';
      globalThis.themeWrites = [];
      new MutationObserver(records => {
        for (const r of records) {
          if (document.readyState === 'loading' && r.type === 'childList' && !r.removedNodes.length) continue;
          if (theme(r.target) || [...r.addedNodes, ...r.removedNodes].some(theme)) themeWrites.push(r.attributeName ?? r.type);
        }
      }).observe(document, { subtree: true, childList: true, attributes: true });
    });
    const tags = () => page.evaluate(() => [[...document.head.querySelectorAll('meta[name="theme-color"]')].map(el => [el.content, el.getAttribute('media'), el.dataset.exactTheme]), themeWrites.splice(0)]);
    const press = async (id, content) => {
      await page.click(`[data-testid="${id}"]`);
      await page.waitForFunction(content => document.head.querySelector('meta[name="theme-color"]').content === content, content, { timeout: 10000 });
      return (await tags())[0];
    };
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')), null, { timeout: 10000 });
    await check({ page, tags, press, html: html('') });
  } finally { await browser.close(); server.stop(true); }
});

engineTest.chromium('a browser adopts a served canvas pair without writing the head', () => served('"light-dark(#ffffff, #14110d)"', async ({ page, tags, press, html }) => {
  // The compiler's form of the two colours, which is not the browser's.
  const pair = [['rgba(20,17,13,1)', '(prefers-color-scheme: dark)', 'canvas'], ['rgba(255,255,255,1)', null, 'canvas']];
  expect(html.match(/<meta name="theme-color"[^>]*>/g)).toEqual([
    '<meta name="theme-color" content="rgba(20,17,13,1)" media="(prefers-color-scheme: dark)" data-exact-theme="canvas">',
    '<meta name="theme-color" content="rgba(255,255,255,1)" data-exact-theme="canvas">',
  ]);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.emulateMedia({ colorScheme: 'light' });
  expect(await tags()).toEqual([pair, []]);
  expect(await press('dark', 'rgb(20, 17, 13)')).toEqual([['rgb(20, 17, 13)', null, 'canvas']]);
  expect(await press('system', 'rgb(255, 255, 255)')).toEqual([['rgb(255, 255, 255)', null, 'canvas']]);
  expect(await press('promo', 'rgb(51, 102, 153)')).toEqual([['rgb(51, 102, 153)', null, 'head']]);
  expect(await press('promo', 'rgb(255, 255, 255)')).toEqual([['rgb(255, 255, 255)', null, 'canvas']]);
}), 120000);

// A background computed at run time is served as its author wrote it.
engineTest.chromium('a browser keeps a served pair of named colours until the canvas leaves either', () => served('(deep ? "light-dark(white, #303030)" : "light-dark(white, black)")', async ({ page, tags, press }) => {
  const pair = [['black', '(prefers-color-scheme: dark)', 'canvas'], ['white', null, 'canvas']];
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.emulateMedia({ colorScheme: 'light' });
  expect(await tags()).toEqual([pair, []]);
  // The light tag still gives the canvas; the dark one, which the browser takes when the system turns dark, does not.
  await page.click('[data-testid="deepen"]');
  await page.waitForFunction(() => document.head.querySelectorAll('meta[name="theme-color"]').length === 1, null, { timeout: 10000 });
  expect((await tags())[0]).toEqual([['rgb(255, 255, 255)', null, 'canvas']]);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.waitForFunction(() => document.head.querySelector('meta[name="theme-color"]').content === 'rgb(48, 48, 48)', null, { timeout: 10000 });
}), 120000);

test('themeColorInert identifies when theme-color.js can write nothing', () => {
  const check = extra => themeColorInert({
    otherWriter: null,
    plan: '',
    planCss: '',
    planPath: null,
    production: true,
    stagedBake: { links: [] },
    manifest: {},
    webThemeColors,
    webHead,
    ...extra,
  });

  // Manifest theme_color suppresses canvas writes unless a head declares themeColor or another writer exists.
  expect(check({ manifest: { theme_color: '#1e3a5f' }, planCss: ':root{--exact-root-background:#111;}' })).toBe(true);
  expect(check({ manifest: { theme_color: '#1e3a5f' }, plan: 'hd(r,{"headThemeColor":"#f5e663"})' })).toBe(false);
  expect(check({ manifest: { theme_color: '#1e3a5f' }, otherWriter: 'page module' })).toBe(false);

  // Without manifest theme_color, inert only when nothing sets --exact-root-background.
  expect(check({})).toBe(true);
  expect(check({ planCss: ':root{--exact-root-background:#111;}' })).toBe(false);
  expect(check({ plan: 'P(document.documentElement,"--exact-root-background","",()=>canvasColor(c))' })).toBe(false);
  expect(check({ manifest: { host: { web: { head: [{ script: { text: "document.documentElement.style.setProperty('--exact-root-background','#111')" } }] } } } })).toBe(false);

  // Baked production plans read manifest theme-color from stagedBake.links; dev bakes have none.
  expect(check({ planPath: '/bake/app.plan', stagedBake: { links: ['<meta content="#fff" name="theme-color">'] }, planCss: ':root{--exact-root-background:#111;}' })).toBe(true);
  expect(check({ planPath: '/bake/app.plan', production: false, stagedBake: { links: ['<meta name="theme-color" content="#fff">'] }, planCss: ':root{--exact-root-background:#111;}' })).toBe(false);
  expect(check({ planPath: '/bake/app.plan', stagedBake: { links: ['<link rel="manifest" href="./manifest.json">'] }, planCss: ':root{--exact-root-background:#111;}' })).toBe(false);
});

test('production builds omit theme-color.js when inert while keeping canvasColor and dynamic themeColor live', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-theme-color-shake-'));
  try {
    const build = (name, manifestExtra, contractSource) => {
      const appDir = join(dir, name);
      const outDir = join(appDir, 'dist');
      mkdirSync(appDir, { recursive: true });
      writeFileSync(join(appDir, 'app.json'), JSON.stringify({
        name: 'ThemeShake',
        app: { id: `com.exact.themeshake.${name}`, name: 'ThemeShake' },
        ...manifestExtra,
      }));
      writeFileSync(join(appDir, 'app.contract'), contractSource);
      execFileSync(process.execPath, [resolve(ROOT, 'host/web-js/build.mjs'), appDir, '--out', outDir, '--production', '--render', 'none'], {
        cwd: ROOT,
        stdio: 'pipe',
      });
      return {
        modules: Object.keys(JSON.parse(readFileSync(join(outDir, '.gen/modules.json'), 'utf8'))),
        html: readFileSync(join(outDir, 'index.html'), 'utf8'),
      };
    };

    // 1. Manifest theme_color + bound root background + head title (no head themeColor):
    //    theme-color.js is dropped, while said.js (canvasColor) and manifest <meta name="theme-color"> stay.
    const manifestOnly = build(
      'manifest-only',
      { theme_color: '#1e3a5f' },
      'component App\n  state dark = false\n  action toggle\n    dark = !dark\n  view\n    column background-color=(dark ? "#111111" : "#ffffff")\n      head title="Home"\n      button "Toggle" press=toggle\n',
    );
    expect(manifestOnly.modules).not.toContain('theme-color.js');
    expect(manifestOnly.modules).toContain('said.js');
    expect(manifestOnly.html).toContain('<meta name="theme-color" content="#1e3a5f">');

    // 2. No manifest theme_color, no root background, head title only: theme-color.js is dropped.
    const bareHead = build(
      'bare-head',
      {},
      'component App\n  view\n    column\n      head title="Bare"\n      text "hello"\n',
    );
    expect(bareHead.modules).not.toContain('theme-color.js');

    // 3. Manifest theme_color + head themeColor: theme-color.js stays linked.
    const dynamicHead = build(
      'dynamic-head',
      { theme_color: '#1e3a5f' },
      'component App\n  view\n    column background-color="#111111"\n      head title="Promo" themeColor="#f5e663"\n      text "promo"\n',
    );
    expect(dynamicHead.modules).toContain('theme-color.js');

    // 4. No manifest theme_color + root background: theme-color.js stays linked for Level 3 canvas sync.
    const canvasOnly = build(
      'canvas-only',
      {},
      'component App\n  view\n    column background-color="#f5e663"\n      text "canvas"\n',
    );
    expect(canvasOnly.modules).toContain('theme-color.js');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);
