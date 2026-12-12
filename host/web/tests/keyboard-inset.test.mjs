// @ref LLP 1123 D7, D17; LLP 1039 D9 — the page's docked keyboard as the web reads it from the visual viewport: a pinch
// zoom shrinks the visual viewport with nothing below it, so it reads no keyboard; keys below an unzoomed or zoomed visual
// viewport read as the layout viewport's height they cover, the layout viewport being the root's client box, which a page
// wider than the device does not stretch as it does `innerHeight`; and the page's keyboard policy, its viewport meta's.
import { expect, test } from 'bun:test';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { fitVisualViewport, keyboardInset, keyboardPolicy, onKeyboard, onVisualViewport } from '../navigation/environment.js';

// An 800-point layout viewport and a visual viewport `height` tall at `scale`, panned down by `offsetTop`
const page = (height, scale, offsetTop = 0) => ({ innerHeight: 800, visualViewport: { height, scale, offsetTop } });

test('a pinch zoom reads no keyboard; keys read the layout height they cover', () => {
  // Zoomed to 2 with no keys: the 400-point visual viewport fills the screen
  expect(keyboardInset(page(400, 2))).toBe(0);
  // 300 points of keys, unzoomed, and with the visual viewport panned 100 down, which leaves 200 of the layout under them
  expect(keyboardInset(page(500, 1))).toBe(300);
  expect(keyboardInset(page(500, 1, 100))).toBe(200);
  // The same keys at a zoom of 2 cover 150 points of the layout
  expect(keyboardInset(page(250, 2))).toBe(150);
  // A page twice the device's width: `innerHeight` 1600, the layout viewport 800 and all of it shown
  expect(keyboardInset({ innerHeight: 1600, document: { documentElement: { clientHeight: 800 } }, visualViewport: { height: 800, scale: 1, offsetTop: 0 } })).toBe(0);
  // The VirtualKeyboard API's own rect, where the page overlays the keys
  expect(keyboardInset({ ...page(800, 1), navigator: { virtualKeyboard: { boundingRect: { height: 280 } } } })).toBe(280);
});

test('a pan that changes what the keys cover tells the page; one that does not, and a resize, do not', () => {
  const listeners = {};
  const target = (name) => ({ addEventListener: (type, f) => { listeners[`${name}:${type}`] = f; } });
  const platform = { ...target('window'), innerHeight: 800, visualViewport: { ...target('vv'), height: 500, scale: 1, offsetTop: 0 } };
  let told = 0;
  onKeyboard(() => told++, platform);
  platform.visualViewport.offsetTop = 100;
  listeners['vv:scroll']();
  expect(told).toBe(1);
  listeners['vv:scroll']();
  expect(told).toBe(1);
  // A resize's own listeners tell of it; the pan after it is compared with what the resize left
  platform.visualViewport.height = 600;
  listeners['vv:resize']();
  expect(told).toBe(1);
  platform.visualViewport.offsetTop = 0;
  listeners['vv:scroll']();
  expect(told).toBe(2);
});

test('a pan after the VirtualKeyboard API moved the keys is compared with what it moved them to', () => {
  const listeners = {};
  const target = (name) => ({ addEventListener: (type, f) => { listeners[`${name}:${type}`] = f; } });
  const virtualKeyboard = { ...target('keys'), boundingRect: { height: 0 } };
  const platform = { ...target('window'), innerHeight: 800, navigator: { virtualKeyboard }, visualViewport: { ...target('vv'), height: 800, scale: 1, offsetTop: 0 } };
  let told = 0;
  onKeyboard(() => told++, platform);
  virtualKeyboard.boundingRect = { height: 280 };
  listeners['keys:geometrychange']();
  expect(told).toBe(1);
  // The rectangle still 280, a pan changes nothing the page reads
  platform.visualViewport.offsetTop = 40;
  listeners['vv:scroll']();
  expect(told).toBe(1);
});

test("the keyboard policy is the viewport meta's, overlaid where the VirtualKeyboard API says so", () => {
  const meta = (content) => ({ document: { querySelector: () => (content == null ? null : { content }) } });
  expect(keyboardPolicy(meta(null))).toBe('resizes-visual');
  expect(keyboardPolicy(meta('width=device-width, initial-scale=1'))).toBe('resizes-visual');
  expect(keyboardPolicy(meta('width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content'))).toBe('resizes-content');
  // A value CSS does not define, as the browser takes it
  expect(keyboardPolicy(meta('width=device-width, interactive-widget=nonsense'))).toBe('resizes-visual');
  expect(keyboardPolicy(meta('width=device-width, interactive-widget=overlays-content!'))).toBe('resizes-visual');
  expect(keyboardPolicy({ ...meta('interactive-widget=resizes-visual'), navigator: { virtualKeyboard: { overlaysContent: true } } })).toBe('overlays-content');
});

test('fitVisualViewport reveals shadow-DOM editors and tall contenteditable carets without a browser', () => {
  const prev = {
    document: globalThis.document,
    visualViewport: globalThis.visualViewport,
    innerHeight: globalThis.innerHeight,
    navigator: globalThis.navigator,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    getComputedStyle: globalThis.getComputedStyle,
  };
  try {
    const rafs = [];
    globalThis.requestAnimationFrame = (fn) => rafs.push(fn);
    globalThis.innerHeight = 800;
    globalThis.visualViewport = { height: 500, scale: 1, offsetTop: 0 };
    globalThis.navigator = { virtualKeyboard: { overlaysContent: false } };

    // 1. Focused input inside an open shadow root is scrolled into view when covered by the keyboard.
    let scrolledOpts = null;
    const shadowInput = {
      tagName: 'INPUT',
      matches: (s) => s === ':read-write',
      getBoundingClientRect: () => ({ top: 620, bottom: 650, height: 30 }),
      scrollIntoView: (opts) => { scrolledOpts = opts; },
    };
    const host = { shadowRoot: { activeElement: shadowInput } };
    const root = {
      style: { height: '' },
      attrs: {},
      toggleAttribute(name, on) { this.attrs[name] = !!on; },
      contains: (node) => node === host,
      getBoundingClientRect: () => ({ top: 0, bottom: 500, height: 500 }),
    };
    globalThis.document = {
      activeElement: host,
      documentElement: { clientHeight: 800, hasAttribute: () => false },
    };
    fitVisualViewport(root, true);
    expect(root.style.height).toBe('500px');
    expect(root.attrs['data-exact-above-keys']).toBe(true);
    expect(rafs.length).toBe(1);
    rafs.shift()();
    expect(scrolledOpts).toEqual({ block: 'center', inline: 'nearest', behavior: 'instant' });

    // 2. Same-origin iframe holding a focused editor scrolls the iframe container into view.
    let iframeScrolled = null;
    const iframe = {
      tagName: 'IFRAME',
      contentDocument: { activeElement: { tagName: 'TEXTAREA', matches: (s) => s === ':read-write' } },
      getBoundingClientRect: () => ({ top: 550, bottom: 650, height: 100 }),
      scrollIntoView: (opts) => { iframeScrolled = opts; },
    };
    root.style.height = '';
    root.contains = (node) => node === iframe;
    globalThis.document.activeElement = iframe;
    fitVisualViewport(root, true);
    expect(rafs.length).toBe(1);
    rafs.shift()();
    expect(iframeScrolled).toEqual({ block: 'center', inline: 'nearest', behavior: 'instant' });

    // 3. Tall contenteditable editor scrolls its scroller to the caret instead of centering the whole box.
    let boxScrolled = false;
    const scroller = { scrollHeight: 1200, clientHeight: 500, scrollTop: 0, parentElement: null };
    const caretNode = { nodeType: 3, parentElement: null };
    const editor = {
      tagName: 'DIV',
      matches: (s) => s === ':read-write',
      parentElement: scroller,
      contains: (n) => n === caretNode || n === editor,
      getRootNode: () => ({
        getSelection: () => ({
          rangeCount: 1,
          focusNode: caretNode,
          getRangeAt: () => ({ getBoundingClientRect: () => ({ top: 640, bottom: 660, height: 20 }) }),
        }),
      }),
      getBoundingClientRect: () => ({ top: 0, bottom: 900, height: 900 }),
      scrollIntoView: () => { boxScrolled = true; },
    };
    root.style.height = '';
    root.contains = (node) => node === editor;
    globalThis.document.activeElement = editor;
    globalThis.getComputedStyle = (el) => ({ overflowY: el === scroller ? 'auto' : 'visible' });
    fitVisualViewport(root, true);
    expect(rafs.length).toBe(1);
    rafs.shift()();
    expect(boxScrolled).toBe(false);
    expect(scroller.scrollTop).toBe(400);
  } finally {
    Object.assign(globalThis, prev);
  }
});

test('onVisualViewport listens to visualViewport resize, window resize, and virtualKeyboard geometrychange', () => {
  const prev = {
    visualViewport: globalThis.visualViewport,
    addEventListener: globalThis.addEventListener,
    navigator: globalThis.navigator,
  };
  try {
    const registered = [];
    globalThis.visualViewport = { addEventListener: (t) => registered.push(`vv:${t}`) };
    globalThis.addEventListener = (t) => registered.push(`win:${t}`);
    globalThis.navigator = { virtualKeyboard: { addEventListener: (t) => registered.push(`vk:${t}`) } };
    onVisualViewport(() => {});
    expect(registered).toEqual(['vv:resize', 'win:resize', 'vk:geometrychange']);
  } finally {
    Object.assign(globalThis, prev);
  }
});

// A mobile Chromium page 780 wide on a 390-point screen, its body focused and no keys showing: none, whatever the zoom
test('a page wider than the device reads no keyboard in mobile Chromium', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const context = await browser.newContext({ viewport: { width: 390, height: 800 }, isMobile: true, hasTouch: true });
    const page = await context.newPage();
    const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/agent-parameters.js') return new Response(Bun.file(resolve(import.meta.dir, '../agent-parameters.js')), { headers: { 'content-type': 'text/javascript' } });
      if (path === '/environment.js' || /^\/[\w-]+\.js$/.test(path)) return new Response(Bun.file(resolve(import.meta.dir, '../navigation' + path)), { headers: { 'content-type': 'text/javascript' } });
      return new Response('<!doctype html><meta name="viewport" content="width=device-width, initial-scale=1"><body style="margin:0;width:780px;height:2000px" tabindex="-1"></body>', { headers: { 'content-type': 'text/html' } });
    } });
    try {
      await page.goto(server.url.href);
      const read = await page.evaluate(async () => {
        const { keyboardInset } = await import('/environment.js');
        document.body.focus();
        return { keys: keyboardInset(), inner: innerHeight, client: document.documentElement.clientHeight };
      });
      expect(read.keys).toBe(0);
    } finally {
      server.stop(true);
    }
  } finally {
    await browser.close();
  }
}, 30_000);

// Web `check.js` (`observe`) and web agents (`state.keyboard.policy`): overlap uses `keyboardInset()`,
// and `policy` reads only `#exact-root`'s root element, ignoring descendant `interactiveWidget` attributes.
test('web check overlap uses keyboardInset and web agents ignore descendant interactiveWidget', async () => {
  const { mkdtempSync, rmSync, writeFileSync, mkdirSync, readFileSync, existsSync } = await import('node:fs');
  const { spawnSync } = await import('node:child_process');
  const { webCompiler } = await import('../../web-js/module.mjs');
  const rootDir = resolve(import.meta.dir, '../../..');
  const webDir = resolve(import.meta.dir, '..'), webJsDir = resolve(import.meta.dir, '../../web-js');
  const browser = await suiteBrowser('chromium');
  const tmp = mkdtempSync(resolve(rootDir, 'target/keyboard-policy-test-'));
  try {
    // 1. `host/web-js/check.js` (`observe`) uses `keyboardInset()`: pinch zoom => none, panned => 200, VK => 280.
    const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
    const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/') {
        return new Response(`<!doctype html>
          <meta name="viewport" content="width=device-width, initial-scale=1">
          <body style="margin:0"><div id="exact-root"><div id="app" style="height:800px"><input id="field" interactiveWidget="overlays-content" style="position:fixed;left:20px;top:620px;width:200px;height:40px"></div></div></body>`,
        { headers: { 'content-type': 'text/html' } });
      }
      if (path === '/navigation.js') return new Response(Bun.file(resolve(webDir, 'navigation.js')), { headers: { 'content-type': 'text/javascript' } });
      if (path.startsWith('/navigation/')) return new Response(Bun.file(resolve(webDir, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
      for (const base of [webJsDir, webDir]) {
        const candidate = resolve(base, path.slice(1));
        if (existsSync(candidate)) return new Response(Bun.file(candidate), { headers: { 'content-type': 'text/javascript' } });
      }
      return new Response('', { status: 404 });
    } });
    try {
      await page.goto(server.url.href);
      const checked = await page.evaluate(async () => {
        const { observe } = await import('/check.js');
        const app = document.getElementById('app'), field = document.getElementById('field');
        const views = new Map([[1, app], [2, field]]);
        let vv = { height: 400, scale: 2, offsetTop: 0 }, vkHeight = 0;
        Object.defineProperty(window, 'visualViewport', { configurable: true, get: () => vv });
        Object.defineProperty(navigator, 'virtualKeyboard', { configurable: true, get: () => ({ overlaysContent: false, boundingRect: { height: vkHeight } }) });
        const pinch = observe(views).keyboard;
        vv = { height: 500, scale: 1, offsetTop: 100 };
        const panned = observe(views).keyboard;
        vv = { height: 800, scale: 1, offsetTop: 0 };
        vkHeight = 280;
        const vk = observe(views).keyboard;
        return { pinch, panned, vk };
      });
      expect(checked).toEqual({ pinch: undefined, panned: 600, vk: 520 });
    } finally {
      server.stop(true);
    }

    // 2. Both web targets' `state.keyboard.policy` read `#exact-root`'s root element, ignoring a descendant's `interactiveWidget`.
    expect(readFileSync(resolve(webDir, 'wasm/agent.js'), 'utf8')).toContain('root.firstElementChild?.getAttribute("interactiveWidget")');
    if (webCompiler().cmd !== 'cargo') {
      const appDir = resolve(tmp, 'app'), dist = resolve(tmp, 'dist');
      mkdirSync(appDir, { recursive: true });
      writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ name: 'KbPolicy', app: { id: 'test.kb-policy', name: 'KbPolicy' }, host: { web: {} } }));
      writeFileSync(resolve(appDir, 'app.contract'), `component App
  view
    column testId="root"
      column interactive-widget="overlays-content" testId="child"
        text "Child"
`);
      const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'kb-policy', '--out', dist, '--render', 'none'], {
        cwd: rootDir, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: appDir },
      });
      expect(built.status, built.stderr).toBe(0);
      const appServer = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
        const file = new URL(request.url).pathname.slice(1) || 'index.html';
        const full = resolve(dist, file);
        return existsSync(full) ? new Response(Bun.file(full)) : new Response('', { status: 404 });
      } });
      try {
        await page.goto(`${appServer.url.href}?agent=1`);
        await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
        const policies = await page.evaluate(async () => {
          const before = (await exact.agentSettled({ op: 'state' })).keyboard.policy;
          document.getElementById('exact-root').firstElementChild.setAttribute('interactiveWidget', 'overlays-content');
          const after = (await exact.agentSettled({ op: 'state' })).keyboard.policy;
          return { before, after };
        });
        expect(policies).toEqual({ before: 'resizes-visual', after: 'overlays-content' });
      } finally {
        appServer.stop(true);
      }
    }
  } finally {
    await browser.close();
    rmSync(tmp, { recursive: true, force: true });
  }
}, 60_000);
