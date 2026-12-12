import { beforeAll, test, expect } from 'bun:test';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable } from '../../scripts/coverage.mjs';
import { renderedPages, warmRustRenderer } from './rendered-pages.mjs';

beforeAll(warmRustRenderer, 1_800_000);

test('canvases follow parent justify-items before and after adoption and position writes', async () => {
  const source = `routes nav
  home "/" render=build

component CanvasDocument
  state items = "normal"
  state absolute = false
  action toggle
    items = items == "normal" ? "center" : "normal"
  action position
    absolute = not absolute
  view
    column
      button "Toggle" testId="toggle" press=toggle width=100 height=24
      button "Position" testId="position" press=position width=100 height=24
      box justify-items=items width=240 height=40
        canvas testId="bound" height=40
      box justify-items="center" width=240 height=60
        canvas testId="outer" height=50 justify-items="normal"
          canvas testId="inner" height=20
      box position="relative" justify-items="center" width=100 height=20
        canvas testId="absolute" position="absolute" width=20 height=10
      box position="relative" justify-items=items width=100 height=20
        canvas testId="bound-absolute" position="absolute" width=20 height=10
      box position="relative" justify-items="center" width=100 height=20
        canvas testId="position-bound" position=(absolute ? "absolute" : "relative") width=20 height=10
      box position="relative" justify-items="center" width=100 height=20
        canvas testId="inset" position="absolute" left=7 width=20 height=10
      box position="relative" direction="rtl" justify-items="left" width=100 height=20
        canvas testId="rtl-left" position="absolute" direction="ltr" width=20 height=10
      box position="relative" direction="rtl" justify-items="right" width=100 height=20
        canvas testId="rtl-right" position="absolute" direction="ltr" width=20 height=10
      row position="relative" justify-items="center" justify-content="flex-start" width=100 height=20
        canvas testId="flex-canvas" position="absolute" width=20 height=10
        progress testId="flex-progress" position="absolute" width=20 height=10
      box display=(absolute ? "grid" : "flex") position="relative" justify-items=items justify-content="flex-start" width=100 height=20
        canvas testId="display-bound" position="absolute" width=20 height=10
`;
  for (const renderer of ['rust', 'js']) await renderedPages(source, async (_, html, dist) => {
    let browser, suite;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    try {
      const measure = `[
        'bound','outer','inner','absolute','bound-absolute','position-bound','inset',
        'rtl-left','rtl-right','flex-canvas','flex-progress','display-bound',
      ].map(id => {
        const e = document.querySelector('[data-testid="'+id+'"]'), r = e.getBoundingClientRect(), p = e.parentElement.getBoundingClientRect();
        return { x: r.x - p.x, width: r.width };
      })`;
      const frames = (centered, grid = false) => [
        { x: centered ? 80 : 0, width: 80 }, { x: 70, width: 100 }, { x: 0, width: 40 },
        { x: 40, width: 20 }, { x: centered ? 40 : 0, width: 20 }, { x: 40, width: 20 }, { x: 7, width: 20 },
        { x: 80, width: 20 }, { x: 0, width: 20 }, { x: 0, width: 20 }, { x: 0, width: 20 },
        { x: grid && centered ? 40 : 0, width: 20 },
      ];
      suite = await suiteBrowser();
      const page = await suite.newPage({ javaScriptEnabled: false });
      await page.goto(server.url.href);
      expect(await page.evaluate(measure), renderer + ' before adoption').toEqual(frames(false));
      browser = await open({ host: 'web', url: server.url.href });
      expect(await browser.carrier.evaluate(`globalThis.exact.journal.some(l => l.endsWith('adopted the document'))`)).toBe(true);
      expect(await browser.carrier.evaluate(measure), renderer + ' after adoption').toEqual(frames(false));
      await browser.tap('position');
      expect(await browser.carrier.evaluate(measure), renderer + ' absolute').toEqual(frames(false, true));
      await browser.tap('toggle');
      expect(await browser.carrier.evaluate(measure), renderer + ' centered').toEqual(frames(true, true));
      await browser.tap('position');
      expect(await browser.carrier.evaluate(measure), renderer + ' relative').toEqual(frames(true));
      await browser.tap('toggle');
      expect(await browser.carrier.evaluate(measure), renderer + ' reset').toEqual(frames(false));
    } finally {
      await browser?.close(); await suite?.close(); server.stop(true);
    }
  }, {}, {}, renderer);
}, 180000);

test('rendered root tabs clear the bottom inset on first paint and keep their layout at adoption', async () => {
  const source = `routes nav
  tab first "/" render=build activate=interaction
  tab second "/second" render=build activate=interaction

component Tabs
  state pressed = false
  action start
    pressed = true
  action pick(name: string)
    nav = select(nav, name)
  action back
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" viewport-fit="cover" height="100%" display="flex" flex-direction="column"
      column flex=1 min-height=0 position="relative" padding-bottom="var(--exact-safe-area-inset-bottom)" testId="panels"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=\`\${e.id}\`
                if t.name == "first"
                  button press=start testId="start"
                    text (pressed ? "Started" : "Start")
                  row role="tablist" position="fixed" testId="positioned"
                  row role="tablist" display="none" testId="hidden"
                else
                  text "Second panel"
      row role="tablist" testId="bar"
        button role="tab" aria-controls="panel-first" aria-selected=(nav.tab == "first") press=pick("first") flex=1
          text "First"
        button role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=pick("second") flex=1
          text "Second"
      dialog id="about" aria-label="About"
        text "About"
`;
  const engines = await drivable(['chromium', 'webkit']);
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, html, dist) => {
    expect(html(''), renderer).toContain('data-activate="interaction"');
    expect(html(''), renderer).not.toMatch(/\sdata-exact-tab-bar-placed(?:[=\s>])/);
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    const layout = () => {
      const bar = document.querySelector('[data-testid="bar"]'), panels = document.querySelector('[data-testid="panels"]');
      const box = el => el.getBoundingClientRect().toJSON();
      const { padding, overflowX } = getComputedStyle(bar);
      return {
        bar: { box: box(bar), padding, overflowX },
        panels: { box: box(panels), inset: getComputedStyle(panels).getPropertyValue('--exact-safe-area-inset-bottom').trim() },
        tabs: [...bar.querySelectorAll('[role="tab"]')].map(tab => ({ box: box(tab), padding: getComputedStyle(tab).padding })),
      };
    };
    const unstarted = () => !globalThis.exact?.ready && !document.querySelector('[data-exact-tab-bar-placed]');
    const inset = async page => {
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: 0, left: 0, right: 0, bottom: 34 } });
      return cdp;
    };
    try {
      for (const engine of engines) {
        const suite = await suiteBrowser(engine), label = `${renderer} in ${engine}`;
        try {
          const chromium = engine === 'chromium';
          const page = await suite.newPage({ viewport: { width: 390, height: 844 }, hasTouch: true, ...(chromium ? { isMobile: true } : {}) });
          if (chromium) await inset(page);
          await page.goto(server.url.href);
          expect(await page.evaluate(unstarted), label).toBe(true);
          expect(await page.evaluate(() => matchMedia('(any-pointer: coarse)').matches), label).toBe(true);
          expect(await page.getByTestId('positioned').getAttribute('data-exact-said'), label).toBe('position');
          expect(await page.getByTestId('hidden').getAttribute('data-exact-hidden'), label).toBe('');
          const before = await page.evaluate(layout);
          expect(before.bar.overflowX, label).toBe('auto');
          expect(before.panels.inset, label).toBe('0px');
          if (chromium) expect(before.bar.padding, label).toBe('7px 0px 27px');
          expect(await page.getByRole('tab').first().evaluate(tab => getComputedStyle(tab).paddingBottom), label).toBe('0px');
          const placed = () => globalThis.exact?.journal?.some(line => line.endsWith('adopted the document')) &&
            !!document.querySelector('main[data-exact-tab-bar-placed]');
          await page.getByTestId('start').tap();
          await page.waitForFunction(placed);
          expect(await page.evaluate(layout), label).toEqual(before);

          // A page whose plan's sheet fails keeps its own, which holds the placed bar's rules too
          const own = await suite.newPage({ viewport: { width: 390, height: 844 }, hasTouch: true, ...(chromium ? { isMobile: true } : {}) });
          if (chromium) await inset(own);
          await own.route('**/style-*.css', route => route.abort());
          await own.goto(server.url.href);
          expect(await own.evaluate(layout), label).toEqual(before);
          await own.getByTestId('start').tap();
          await own.waitForFunction(placed);
          expect(await own.evaluate(() => !!document.querySelector('style[data-exact-page]')), label).toBe(true);
          expect(await own.evaluate(layout), label).toEqual(before);

          // A wide window, where the runtime makes the bar the sidebar, has none of the bar's rules
          const wide = await suite.newPage({ viewport: { width: 1000, height: 844 }, hasTouch: true });
          const cdp = chromium && await inset(wide);
          await wide.goto(server.url.href);
          expect(await wide.evaluate(unstarted), label).toBe(true);
          expect(await wide.evaluate(layout), label).toMatchObject({ bar: { overflowX: 'visible' }, tabs: [{ padding: '6px 8px' }, { padding: '6px 8px' }] });
          if (chromium) {
            expect(await wide.evaluate(layout), label).toMatchObject({ bar: { padding: '0px' }, panels: { inset: '34px' } });
            // Folded down its middle, neither half is wide, so it is the bar along the bottom
            await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1000, height: 844, deviceScaleFactor: 1, mobile: false,
              displayFeature: { orientation: 'vertical', offset: 500, maskLength: 0 } });
            await wide.reload();
            expect(await wide.evaluate(unstarted), label).toBe(true);
            expect(await wide.evaluate(layout), label).toMatchObject({ bar: { padding: '7px 0px 27px' }, panels: { inset: '0px' } });
          }
        } finally { await suite.close(); }
      }
    } finally { server.stop(true); }
  }, {}, {}, renderer);
}, 180000);

// The same CSS also supplies the independently measured kernel cases.
test('calculated grid tracks survive web build, adoption, resize and a bound write', async () => {
  const cards = 'repeat(auto-fill, minmax(min(100%, 200px), 1fr))';
  const source = `routes nav
  home "/" render=build
component App
  state columns = "${cards}"
  state wide = false
  action resize
    wide = not wide
  action change
    columns = "calc(5e-1 * 100% - 10px) calc(5e-1 * 100% - 10px)"
  view
    view
      button "Resize" press=resize testId="resize"
      button "Change" press=change testId="change"
      view display="grid" width=(wide ? 650 : 150) grid-template-columns=columns testId="cards"
        view min-height=30
        view min-height=30
        view min-height=30
      view display="grid" width=100 height=200 grid-template-rows="clamp(20px, 25%, 80px) max(10px, 20%)" testId="rows"
        view
        view
`;
  await renderedPages(source, async (_, html, dist) => {
    expect(html('')).toContain(cards);
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    let browser;
    try {
      browser = await open({ host: 'web', url: server.url.href });
      const widths = () => browser.carrier.evaluate(`Array.from(document.querySelector('[data-testid="cards"]').children, e => e.getBoundingClientRect().width)`);
      expect(await widths()).toEqual([150, 150, 150]);
      expect(await browser.carrier.evaluate(`getComputedStyle(document.querySelector('[data-testid="rows"]')).gridTemplateRows`)).toBe('50px 40px');
      await browser.tap('resize');
      expect(await widths()).toEqual([216.65625, 216.671875, 216.671875]);
      await browser.tap('change');
      expect(await widths()).toEqual([315, 315, 315]);
      await browser.tap('resize');
      expect(await widths()).toEqual([65, 65, 65]);
      expect(await browser.carrier.evaluate(`globalThis.exact.journal.filter(l => l.includes('unset grid-template'))`)).toEqual([]);
    } finally { await browser?.close(); server.stop(true); }
  });
}, 180000);

test('data selects the heading tag at creation and its ARIA attributes stay live', async () => {
  const source = `routes nav
  home "/" render=build

component App
  state level = 3
  action change
    level = 5
  view
    main
      button "Change" press=change testId="change"
      text "Fixed" testId="fixed" role="heading" aria-level=level
      text "Default" testId="default" role=(level == 3 ? "heading" : "note")
      text "Level only" testId="plain" aria-level=level
      text "Note" testId="note" role=(level == 3 ? "note" : "heading") aria-level=level
      text
        text "Inline" testId="inline" role="heading" aria-level=level
      for depth in [1, 2, 3, 4, 5, 6, 7] key=depth
        text "Section" testId="section" role="heading" aria-level=depth
      if level == 5
        text "New" testId="new" role="heading" aria-level=level
`;
  const sectionTags = ['h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'div'];
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, html, dist) => {
    const tags = id => [...html('').matchAll(/<([a-z\d]+)\b([^>]*)>/g)]
      .filter(([, , attrs]) => attrs.includes(`data-testid="${id}"`)).map(([, tag]) => tag);
    expect(['fixed', 'default', 'plain', 'note', 'inline', 'section'].map(tags))
      .toEqual([['h3'], ['h2'], ['div'], ['div'], ['span'], sectionTags]);
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    let browser;
    try {
      browser = await open({ host: 'web', url: server.url.href });
      const read = expr => browser.carrier.evaluate(expr);
      expect(await read("globalThis.exact.journal.some(l => l.endsWith('adopted the document'))")).toBe(true);
      await read("globalThis.initialHeading = document.querySelector('[data-testid=fixed]'); true");
      await browser.tap('change');
      expect(await read(`[initialHeading === document.querySelector('[data-testid=fixed]'), initialHeading.localName,
        initialHeading.getAttribute('aria-level'), document.querySelector('[data-testid=default]').getAttribute('role'),
        document.querySelector('[data-testid=new]').localName]`)).toEqual([true, 'h3', '5', 'note', 'h5']);
    } finally { await browser?.close(); server.stop(true); }
  }, {}, {}, renderer);
}, 180000);

// A head has no element among its parent's children (LLP 1048.003 D1), so a rule of the page's sheet that counts
// children reads a route that begins with a head and then its header as one that begins with its header: on the page
// as each renderer serves it, read with scripts off, and on the page the runtime adopted.
test("a head before a route's header leaves the header's box and its heading's margins as they are without it", async () => {
  const source = `routes nav
  still "/" render=build activate=never
  live "/live" render=build activate=idle

component Page
  view
    column
      column navigationKey="led" testId="led"
        head description="Led"
        header
          text "Title" role="heading" aria-level=1
      column navigationKey="plain" testId="plain"
        header
          text "Title" role="heading" aria-level=1
        head description="Plain"
`;
  const engines = await drivable(['chromium', 'webkit']);
  const measure = () => ['led', 'plain'].map(id => {
    const header = document.querySelector(`[data-testid="${id}"] > header`), heading = getComputedStyle(header.firstElementChild);
    return [header.getBoundingClientRect().height, heading.marginTop, heading.marginBottom, heading.minHeight];
  });
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, (/\.\w+$/.test(path) ? path : `${path}/index.html`).replace(/^\/+/, ''))));
    } });
    try {
      for (const engine of engines) {
        const suite = await suiteBrowser(engine);
        try {
          for (const path of ['', 'live']) {
            const page = await suite.newPage({ viewport: { width: 390, height: 844 }, javaScriptEnabled: !!path }), label = `${renderer} in ${engine} at /${path}`;
            await page.goto(server.url.href + path);
            if (path) await page.waitForFunction(() => globalThis.exact?.journal?.some(line => line.endsWith('adopted the document')));
            const [led, plain] = await page.evaluate(measure);
            expect(plain[0], label).toBeGreaterThan(0);
            expect(led, label).toEqual(plain);
          }
        } finally { await suite.close(); }
      }
    } finally { server.stop(true); }
  }, {}, {}, renderer);
}, 180000);

// LLP 1115.000 D4.15: a head is no child to the rule that finds a route's bar either, so a header after one is marked
// `data-exact-bar` on the page each renderer serves, read with scripts off, as the runtime marks it. Its symbol is
// the bar's size before the page adopts and after, and adopting writes no mark.
test("a head before a route's header leaves the header the route's bar on the served page", async () => {
  const source = `routes nav
  home "/" render=build activate=idle

component Page
  state added = 0
  action add
    added = added + 1
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          head description="Led"
          header
            text "Title" role="heading" aria-level=1
            button press=add
              image "symbol:add"
`;
  const engines = await drivable(['chromium', 'webkit']);
  const measure = () => {
    const header = document.querySelector('[navigationkey] > header');
    return [header.hasAttribute('data-exact-bar'), header.querySelector('button img').getBoundingClientRect().width];
  };
  // The writes of a header's bar mark, counted from before the runtime starts.
  const marks = () => document.addEventListener('readystatechange', () => {
    if (document.readyState !== 'interactive') return;
    globalThis.__marks = 0;
    new MutationObserver(records => { __marks += records.length; }).observe(document.getElementById('exact-root'), { subtree: true, attributeFilter: ['data-exact-bar'] });
  });
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    try {
      for (const engine of engines) {
        const suite = await suiteBrowser(engine);
        try {
          const still = await suite.newPage({ viewport: { width: 390, height: 844 }, javaScriptEnabled: false }), label = `${renderer} in ${engine}`;
          await still.goto(server.url.href);
          const served = await still.evaluate(measure);
          expect(served, label).toEqual([true, expect.any(Number)]);
          const page = await suite.newPage({ viewport: { width: 390, height: 844 } });
          await page.addInitScript(marks);
          await page.goto(server.url.href);
          await page.waitForFunction(() => globalThis.exact?.journal?.some(line => line.endsWith('adopted the document')));
          expect([await page.evaluate(measure), await page.evaluate(() => __marks)], label).toEqual([served, 0]);
        } finally { await suite.close(); }
      }
    } finally { server.stop(true); }
  }, {}, {}, renderer);
}, 180000);

// A server-rendered route with `navigationBar="transparent"` paints its bar clear over its content before
// JavaScript runs, keeps content at y = 0 with zero jump after adoption and measurement, and paints its
// ground once the content scrolls under it.
test('a served transparent route bar is clear over its content before activation and adopts with zero jump', async () => {
  const source = `routes nav
  home "/" render=build activate=idle

component Page
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationBar="transparent" position="absolute" inset=0 display="flex" flex-direction="column" testId="route"
          header
            text "Photo" role="heading" aria-level=1
          scroll flex=1 min-height=0 testId="scroller"
            column height=1400 testId="hero"
              text "Hero"
`;
  const engines = await drivable(['chromium', 'webkit']);
  const read = () => {
    const route = document.querySelector('[data-testid="route"]');
    const header = route.querySelector(':scope > header');
    const scroller = document.querySelector('[data-testid="scroller"]');
    const hs = getComputedStyle(header), rr = route.getBoundingClientRect(), sr = scroller.getBoundingClientRect();
    return {
      clearAttr: header.getAttribute('data-exact-clear'),
      routeAttr: route.getAttribute('data-exact-bar-route'),
      bg: hs.backgroundColor,
      border: hs.borderBottomColor,
      contentTop: Math.round(sr.top - rr.top),
      headerHeight: Math.round(header.getBoundingClientRect().height),
    };
  };
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    try {
      for (const engine of engines) {
        const suite = await suiteBrowser(engine);
        try {
          const still = await suite.newPage({ viewport: { width: 390, height: 844 }, javaScriptEnabled: false }), label = `${renderer} in ${engine}`;
          await still.goto(server.url.href);
          const served = await still.evaluate(read);
          expect([served.clearAttr, served.routeAttr, served.bg, served.border, served.contentTop], label)
            .toEqual(['ssr', 'ssr', 'rgba(0, 0, 0, 0)', 'rgba(0, 0, 0, 0)', 0]);
          expect(served.headerHeight, label).toBeGreaterThan(30);

          const page = await suite.newPage({ viewport: { width: 390, height: 844 } });
          await page.goto(server.url.href);
          await page.waitForFunction(() => globalThis.exact?.journal?.some(line => line.endsWith('adopted the document')));
          await page.waitForFunction(() => document.querySelector('[data-testid="route"] > header')?.getAttribute('data-exact-clear') === '');
          const adopted = await page.evaluate(read);
          expect([adopted.clearAttr, adopted.routeAttr, adopted.bg, adopted.border, adopted.contentTop, adopted.headerHeight], label)
            .toEqual(['', '', 'rgba(0, 0, 0, 0)', 'rgba(0, 0, 0, 0)', 0, served.headerHeight]);

          await page.evaluate(() => window.scrollTo(0, 200));
          await page.waitForFunction(() => document.querySelector('[data-testid="route"] > header')?.getAttribute('data-exact-clear') === 'scrolled');
          const scrolled = await page.evaluate(read);
          expect(scrolled.bg, label).not.toBe('rgba(0, 0, 0, 0)');
        } finally { await suite.close(); }
      }
    } finally { server.stop(true); }
  }, {}, {}, renderer);
}, 180000);
