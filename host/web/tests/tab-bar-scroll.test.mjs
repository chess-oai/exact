// Root tab bar placement (`host/web/navigation/tab-bar.js`): non-overlay bottom scrollbars,
// `html[data-scrolldocument]` content-sized host roots, and window-height changes without box resizes.
import { expect, test } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdpBrowser, chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';
import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
import { readyPage } from './page.mjs';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const { unavailable } = chromium();
const check = need('chrome', unavailable);
const style = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0];

function fixtureServer(html) {
  const server = createServer((req, res) => {
    if (req.url === '/') {
      res.writeHead(200, { 'content-type': 'text/html' });
      res.end(html);
      return;
    }
    res.writeHead(200, { 'content-type': 'text/javascript' });
    res.end(readFileSync(resolve(WEB, 'navigation.js')));
  });
  return server;
}

check('root tab bar is marked when a non-overlay horizontal scrollbar shrinks clientHeight', async () => {
  const manyTabs = Array.from({ length: 32 }, (_, i) =>
    `<button role="tab" id="tab${i}" aria-controls="p${i % 2 + 1}" aria-selected="${i === 0}" data-button-style="bordered" data-native style="flex:0 0 60px"><span data-exact-text>Tab ${i}</span></button>`,
  ).join('');
  const html = `<!doctype html><html><head>${style}</head><body><div id="exact-root">
    <main id="nav" navigationKey="1" navigationBack="back" style="width:100%;height:100%;display:flex;flex-direction:column;position:relative">
      <div id="panels" style="flex:1 1 0%;min-height:0;position:relative">
        <div role="tabpanel" id="p1" style="position:absolute;inset:0"><div navigationKey="1" data-exact-visit="1" style="position:absolute;inset:0">One</div></div>
        <div role="tabpanel" id="p2" style="position:absolute;inset:0"><div navigationKey="2" data-exact-visit="2" style="position:absolute;inset:0">Two</div></div>
      </div>
      <div role="tablist" id="bar" style="display:flex;flex-direction:row">${manyTabs}</div>
    </main></div>
    <script type="module">
      import { navigation } from './navigation.js';
      const root = document.getElementById('exact-root');
      navigation.connect(root, () => false, () => {}, () => {});
      navigation.project(root, () => {});
      window.ready = true;
    </script></body></html>`;
  const server = fixtureServer(html);
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser('chromium', {
    args: ['--disable-features=OverlayScrollbar'],
    ignoreDefaultArgs: ['--hide-scrollbars'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.waitForFunction(() => window.ready);
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    const got = await page.evaluate(() => ({
      innerHeight: window.innerHeight,
      clientHeight: document.documentElement.clientHeight,
      barBottom: Math.round(document.getElementById('bar').getBoundingClientRect().bottom),
      barMarked: document.getElementById('bar').hasAttribute('data-exact-tab-bar'),
      panelMarked: document.getElementById('panels').hasAttribute('data-exact-above-tab-bar'),
    }));
    expect(got.innerHeight).toBe(800);
    expect(got.clientHeight).toBeLessThan(800);
    expect(got.barBottom).toBe(got.clientHeight);
    expect(got.barMarked).toBe(true);
    expect(got.panelMarked).toBe(true);
  } finally {
    await browser.close();
    server.close();
  }
}, 45_000);

check('scrolling document tab bar avoids ResizeObserver loop and follows window-height resizes', async () => {
  const html = `<!doctype html><html data-scrolldocument><head>${style}</head><body><div id="exact-root">
    <main id="nav" navigationKey="1" navigationBack="back" style="width:100%;display:flex;flex-direction:column;position:relative">
      <div id="panels" style="height:749px;position:relative">
        <div role="tabpanel" id="p1" style="position:absolute;inset:0"><div navigationKey="1" data-exact-visit="1" style="position:absolute;inset:0">One</div></div>
        <div role="tabpanel" id="p2" style="position:absolute;inset:0"><div navigationKey="2" data-exact-visit="2" style="position:absolute;inset:0">Two</div></div>
      </div>
      <div role="tablist" id="bar" style="display:flex;flex-direction:row">
        <button role="tab" id="tab1" aria-controls="p1" aria-selected="true" data-button-style="bordered" data-native style="flex:1 1 0%"><span data-exact-text>One</span></button>
        <button role="tab" id="tab2" aria-controls="p2" aria-selected="false" data-button-style="bordered" data-native style="flex:1 1 0%"><span data-exact-text>Two</span></button>
      </div>
    </main></div>
    <script type="module">
      import { navigation } from './navigation.js';
      const root = document.getElementById('exact-root');
      window.errors = [];
      addEventListener('error', event => window.errors.push(event.message));
      navigation.connect(root, () => false, () => {}, () => {});
      navigation.project(root, () => {});
      window.ready = true;
    </script></body></html>`;
  const server = fixtureServer(html);
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,900'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    const evaluate = async expression => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    const resize = async height => {
      await call('Emulation.setDeviceMetricsOverride', { width: 390, height, deviceScaleFactor: 1, mobile: false });
      await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
    };
    const read = () => evaluate(`(() => ({
      errors: window.errors.slice(),
      barBottom: Math.round(document.getElementById('bar').getBoundingClientRect().bottom),
      rootHeight: Math.round(document.getElementById('exact-root').getBoundingClientRect().height),
      barMarked: document.getElementById('bar').hasAttribute('data-exact-tab-bar'),
      panelMarked: document.getElementById('panels').hasAttribute('data-exact-above-tab-bar'),
    }))()`);

    await resize(820);
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    // Measure natural unmarked bottom height (749 + bar height).
    const initial = await read();
    const exactH = initial.barBottom;
    expect(initial.barMarked).toBe(false);

    // 1. With safe-area 0, shrinking the window to exactH marks the bar even though no watched box resized.
    await resize(exactH);
    const atExact = await read();
    expect(atExact.errors).toEqual([]);
    expect([atExact.barMarked, atExact.panelMarked]).toEqual([true, true]);

    // Growing back unmarks it.
    await resize(exactH + 1);
    expect((await read()).barMarked).toBe(false);

    // 2. With 34px safe-area bottom inset, shrinking from exactH + 1 to exactH must neither trigger a
    // ResizeObserver loop nor leave the bar marked pushed past the viewport bottom.
    await call('Emulation.setSafeAreaInsetsOverride', { insets: { top: 0, left: 0, right: 0, bottom: 34 } });
    await resize(exactH + 1);
    await resize(exactH);
    const withInset = await read();
    expect(withInset.errors).toEqual([]);
    expect(withInset.barMarked).toBe(false);
    expect(withInset.barBottom).toBe(exactH);
    expect(withInset.rootHeight).toBe(exactH);
  } finally {
    await suite.close();
    server.close();
  }
}, 45_000);
