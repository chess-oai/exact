// LLP 1048.003 D4 in a real browser at a phone's size: the scroller of a route the window shows alone is the page's
// (navigation/page-scroll.js, document-scroll.js `markDocument`), so the browser's own scroll bar runs at the window's edge.
// Its bar and a box between the bar and the scroller stay under the window's top as the page scrolls, fixed to the
// window (page-scroll.js `hold`), and the content starts below them, or under a clear bar, at the route's top; a push
// hands the route beneath its place, which Back gives the page again; a sheet leaves the page where it was, pinned to
// the window itself; a scroll handler hears the page's scrolls. A route with a box below its scroller, one whose
// scroller says `document=false`, and one with a box between a clear bar and its scroller keep their inner scroller.
import { test, expect } from 'bun:test';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { engineTests, need } from '../../scripts/coverage.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { renderedPages } from './rendered-pages.mjs';

const chromeTest = need('chrome', chromium().unavailable);
const engineTest = await engineTests();

const SOURCE = `routes nav
  home "/"
    detail "/detail"
    chat "/chat"
    log "/log"
    kept "/kept"
    sheet "/sheet"
    clear "/clear"
    gap "/gap"
    strip "/strip"

component Pages
  state heard = 0
  state opaque = false
  action openDetail
    nav = push(nav, path("detail"))
  action openChat
    nav = push(nav, path("chat"))
  action openLog
    nav = push(nav, path("log"))
  action openKept
    nav = push(nav, path("kept"))
  action openSheet
    nav = push(nav, path("sheet"))
  action openClear
    nav = push(nav, path("clear"))
  action openGap
    nav = push(nav, path("gap"))
  action openStrip
    nav = push(nav, path("strip"))
  action toggleBar
    opaque = not opaque
  action back
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  action moved(left: number, top: number)
    heard = top
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" testId="route-sheet"
            header
              text "Sheet" role="heading" aria-level=1
            text "A sheet" height=200
        else
          column navigationKey=\`\${e.id}\` navigationBar=((e.name == "clear" or e.name == "strip") and not opaque or e.name == "gap" ? "transparent" : "auto") position="absolute" inset=0 display="flex" flex-direction="column" testId=\`route-\${e.name}\`
            header backgroundMaterial=(e.name == "detail" ? "thin" : "none") margin-bottom=(e.name == "gap" ? 16 : none)
              text e.name role="heading" aria-level=1
              if e.name == "log"
                text \`heard \${heard}\` testId="heard"
            if e.name == "detail" or e.name == "strip"
              row height=40 testId="filters"
                text "Filters"
            if e.name == "log"
              scroll flex=1 min-height=0 scroll=moved testId="scroll-log"
                column height=1500
            else if e.name == "kept"
              scroll document=false flex=1 min-height=0 testId="scroll-kept"
                column height=1500
            else
              scroll flex=1 min-height=0 testId=\`scroll-\${e.name}\`
                column height=700
                if e.name == "home"
                  button "Detail" press=openDetail testId="open-detail"
                  button "Chat" press=openChat testId="open-chat"
                  button "Log" press=openLog testId="open-log"
                  button "Kept" press=openKept testId="open-kept"
                  button "Sheet" press=openSheet testId="open-sheet"
                  button "Clear" press=openClear testId="open-clear"
                  button "Gap" press=openGap testId="open-gap"
                  button "Strip" press=openStrip testId="open-strip"
                if e.name == "clear" or e.name == "strip"
                  button "Bar" press=toggleBar testId="toggle-bar"
                column height=900
            if e.name == "chat"
              row height=44 testId="composer"
                text "Composer"
`;

chromeTest('a route the window shows alone scrolls the page, and each route keeps its place', async () => {
  await renderedPages(SOURCE, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const id = (testId) => `[data-testid="${testId}"]`;
      // The page's scroller, the page's offset and its height, and each route's own offset and position
      const state = () => page.evaluate(() => ({
        page: document.querySelector('[data-exact-page-scroller]')?.getAttribute('data-testid') ?? null,
        mode: document.documentElement.getAttribute('data-scrolldocument'),
        root: getComputedStyle(document.getElementById('exact-root')).display,
        y: Math.round(scrollY),
        own: Object.fromEntries([...document.querySelectorAll('[data-testid^="scroll-"]')].map((e) => [e.getAttribute('data-testid'), Math.round(e.scrollTop)])),
        position: Object.fromEntries([...document.querySelectorAll('[data-testid^="route-"]')].map((e) => [e.getAttribute('data-testid'), getComputedStyle(e).position])),
      }));
      const top = (testId) => page.evaluate((s) => Math.round(document.querySelector(s).getBoundingClientRect().top), id(testId));
      const bottom = (testId) => page.evaluate((s) => Math.round(document.querySelector(s).getBoundingClientRect().bottom), id(testId));
      const settle = (path) => page.waitForFunction((path) => location.pathname === path && !!globalThis.exact?.ready, path, { timeout: 5000 });
      await page.goto(server.url.href);
      await settle('/');
      expect(await state()).toMatchObject({ page: 'scroll-home', mode: 'route' });
      // The page scrolls under the bar, which stays at the window's top
      await page.evaluate(() => scrollTo(0, 500));
      expect([await state(), await top('route-home')]).toMatchObject([{ y: 500 }, -500]);
      expect(await page.evaluate(() => Math.round(document.querySelector('[data-testid="route-home"] > header').getBoundingClientRect().top))).toBe(0);
      // A push: the detail's scroller is the page's from its top, under its frosted bar; home, pinned to the window,
      // keeps its place itself
      await page.click(id('open-detail'));
      await settle('/detail');
      expect(await state()).toMatchObject({ page: 'scroll-detail', y: 0, own: { 'scroll-home': 500 }, position: { 'route-home': 'fixed', 'route-detail': 'relative' } });
      // The box between the bar and the scroller stays under the bar, fixed to the window, and the content starts below it
      const under = await top('filters');
      expect([await top('scroll-detail'), await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="filters"]')).position)]).toEqual([await bottom('filters'), 'fixed']);
      await page.evaluate(() => scrollTo(0, 300));
      expect([await state(), await top('filters')]).toMatchObject([{ y: 300 }, under]);
      // Back gives the page home's place again
      await page.evaluate(() => history.back());
      await settle('/');
      await page.waitForFunction(() => scrollY === 500, null, { timeout: 5000 }).catch(() => {});
      expect(await state()).toMatchObject({ page: 'scroll-home', y: 500 });
      // A sheet leaves the page where it was, and shows on the window
      await page.click(id('open-sheet'));
      await settle('/sheet');
      // Once it has slid up
      await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 });
      expect([await state(), await top('route-sheet') >= 0, await bottom('route-sheet') <= 600]).toMatchObject([{ page: 'scroll-home', y: 500, position: { 'route-sheet': 'fixed' } }, true, true]);
      await page.evaluate(() => history.back());
      await settle('/');
      // A scroller whose app hears its scroll is the page's too, and hears the page's scrolls
      await page.click(id('open-log'));
      await settle('/log');
      expect(await state()).toMatchObject({ page: 'scroll-log', y: 0 });
      await page.evaluate(() => scrollTo(0, 400));
      await page.waitForFunction(() => document.querySelector('[data-testid="heard"]')?.textContent === 'heard 400', null, { timeout: 5000 }).catch(() => {});
      expect(await page.textContent(id('heard'))).toBe('heard 400');
      await page.evaluate(() => history.back());
      await settle('/');
      // A clear bar lies over the page's top: the content starts at the route's top, under the bar, whose ground
      // comes as the page scrolls under it
      const bar = (name) => `[data-testid="route-${name}"] > header`;
      const clear = (name, mark) => page.waitForFunction(([bar, mark]) => document.querySelector(bar).getAttribute('data-exact-clear') === mark, [bar(name), mark], { timeout: 5000 });
      const barBottom = (name) => page.evaluate((bar) => Math.round(document.querySelector(bar).getBoundingClientRect().bottom), bar(name));
      const ground = () => page.evaluate((bar) => { const style = getComputedStyle(document.querySelector(bar)); return [style.position, style.backgroundColor]; }, bar('clear'));
      await page.click(id('open-clear'));
      await settle('/clear');
      await clear('clear', '');
      expect([await state(), await top('scroll-clear'), await ground()]).toMatchObject([{ page: 'scroll-clear', y: 0 }, 0, ['fixed', 'rgba(0, 0, 0, 0)']]);
      await page.evaluate(() => scrollTo(0, 300));
      await clear('clear', 'scrolled');
      expect([await top('scroll-clear'), (await ground())[1]]).toEqual([-300, await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="route-home"] > header')).backgroundColor)]);
      // The route makes its bar opaque while it scrolls the page, and the content starts below the bar; clear again,
      // under it
      await page.evaluate(() => scrollTo(0, 0));
      await page.evaluate((button) => document.querySelector(button).click(), id('toggle-bar'));
      await clear('clear', null);
      expect([await state(), await top('scroll-clear')]).toMatchObject([{ page: 'scroll-clear', y: 0 }, await barBottom('clear')]);
      await page.evaluate((button) => document.querySelector(button).click(), id('toggle-bar'));
      await clear('clear', '');
      expect(await top('scroll-clear')).toBe(0);
      await page.evaluate(() => history.back());
      await settle('/');
      // A clear bar whose author gives it a bottom margin keeps what follows below it, as its inner scroller would be
      await page.click(id('open-gap'));
      await settle('/gap');
      await clear('gap', '');
      expect([await state(), await top('scroll-gap')]).toMatchObject([{ page: 'scroll-gap', y: 0 }, await barBottom('gap') + 16]);
      await page.evaluate(() => history.back());
      await settle('/');
      // A box between a clear bar and the scroller, which held would lie over the bar, keeps the route's own scroller,
      // through the bar turning opaque, when the route scrolls the page with the box held under the bar, and clear again
      await page.click(id('open-strip'));
      await settle('/strip');
      await clear('strip', '');
      const inner = await state();
      expect(inner).toMatchObject({ page: null, mode: null });
      await page.evaluate((button) => document.querySelector(button).click(), id('toggle-bar'));
      await clear('strip', null);
      // The root keeps its `display` as the page turns to the route's scroller: a change of it builds every box again
      expect([await state(), await top('filters'), await top('scroll-strip')]).toMatchObject([{ page: 'scroll-strip', mode: 'route', root: inner.root }, await barBottom('strip'), await bottom('filters')]);
      await page.evaluate((button) => document.querySelector(button).click(), id('toggle-bar'));
      await clear('strip', '');
      expect(await state()).toMatchObject({ page: null, mode: null });
      await page.evaluate(() => history.back());
      await settle('/');
      // A composer below the scroller, and a scroller marked `document=false`, keep the route's own scroller
      for (const name of ['chat', 'kept']) {
        await page.click(id(`open-${name}`));
        await settle(`/${name}`);
        expect([name, await state()]).toMatchObject([name, { page: null, mode: null, y: 0 }]);
        await page.evaluate(() => history.back());
        await settle('/');
      }
    } finally { await browser.close(); server.stop(true); }
  });
}, 240000);

const SPLIT = `routes nav
  home "/"
    alpha "/a"

component Split
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column" testId=\`route-\${e.name}\`
          header
            text e.name role="heading" aria-level=1
          scroll flex=1 min-height=0 testId=\`scroll-\${e.name}\`
            if e.name == "home"
              list
                link href="/a" testId="row-alpha"
                  text "Alpha"
            column height=2000
`;

// A split's detail scrolls the page beside its list, which stays where it is as the page scrolls; a resize into the split
// and out of it keeps the page's place, since the same scroller is the page's in both: its content stays where it was in
// the window as the bar's height changes. The bar is fixed to the window (page-scroll.js `hold`), and in the split it
// reaches under the list to the window's start, so Safari colors its toolbar from it, while its title stays in the
// detail and the list takes a tap at its own top.
chromeTest('a split\'s detail scrolls the page beside its list, through a resize', async () => {
  await splitPage(async (page, server) => {
    const state = () => page.evaluate(() => {
      const box = (id, inside = '') => { const b = document.querySelector(`[data-testid="${id}"]${inside}`).getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map(Math.round); };
      return {
        page: document.querySelector('[data-exact-page-scroller]')?.getAttribute('data-testid') ?? null,
        y: Math.round(scrollY),
        split: document.querySelector('[data-testid="route-alpha"]').getAttribute('data-exact-split'),
        list: box('route-home'),
        detailLeft: box('route-alpha')[0],
        bar: box('route-alpha', ' > header[data-exact-page-held]'),
        title: box('route-alpha', ' > header [role="heading"]')[0],
        listTop: document.elementFromPoint(100, 10)?.closest('[data-testid^="route-"]')?.getAttribute('data-testid'),
        content: box('scroll-alpha')[1],
        wide: document.documentElement.scrollWidth > document.documentElement.clientWidth,
      };
    });
    await page.goto(new URL('/a', server.url).href);
    await page.waitForFunction(() => !!globalThis.exact?.ready && !!document.querySelector('[data-exact-page-scroller]'), null, { timeout: 5000 });
    const { content } = await state();
    await page.evaluate(() => scrollTo(0, 700));
    const phone = await state();
    expect(phone).toMatchObject({ page: 'scroll-alpha', y: 700, split: null, bar: [0, 0, 390, expect.any(Number)], content: content - 700 });
    await page.setViewportSize({ width: 1100, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="route-alpha"]').getAttribute('data-exact-split') === 'detail', null, { timeout: 5000 });
    const split = await state();
    expect(split).toMatchObject({ page: 'scroll-alpha', split: 'detail', list: [0, 0, 320, 600], detailLeft: 320, bar: [0, 0, 1100, expect.any(Number)], title: 320 + phone.title, listTop: 'route-home', content: phone.content, wide: false });
    await page.evaluate(() => scrollTo(0, 300));
    expect(await state()).toMatchObject({ page: 'scroll-alpha', y: 300, list: [0, 0, 320, 600], detailLeft: 320, bar: [0, 0, 1100, split.bar[3]], listTop: 'route-home', content: phone.content + split.y - 300 });
    // A wheel over the list scrolls it to its end, and one more there goes no further: the detail keeps its place
    await page.mouse.move(160, 300);
    await page.mouse.wheel(0, 5000);
    await page.waitForFunction(() => { const list = document.querySelector('[data-testid="scroll-home"]'); return list.scrollTop + list.clientHeight >= list.scrollHeight - 1; }, null, { timeout: 5000 });
    await page.mouse.wheel(0, 400);
    await page.waitForTimeout(500);
    expect(await state()).toMatchObject({ y: 300 });
    await page.setViewportSize({ width: 390, height: 600 });
    await page.waitForFunction(() => !document.querySelector('[data-testid="route-alpha"]').hasAttribute('data-exact-split'), null, { timeout: 5000 });
    expect(await state()).toMatchObject({ page: 'scroll-alpha', split: null, detailLeft: 0, bar: phone.bar, content: phone.content + split.y - 300, wide: false });
  });
}, 240000);

// The list alone scrolls the page on a phone, in flow while it does; widened, it splits again, as the route its author
// placed, and narrowed, it scrolls the page again
chromeTest('a list that scrolled the page alone splits again as the window widens', async () => {
  await splitPage(async (page, server) => {
    const state = () => page.evaluate(() => ({
      page: document.querySelector('[data-exact-page-scroller]')?.getAttribute('data-testid') ?? null,
      split: document.querySelector('[data-testid="route-home"]').getAttribute('data-exact-split'),
    }));
    await page.goto(new URL('/', server.url).href);
    await page.waitForFunction(() => !!globalThis.exact?.ready && !!document.querySelector('[data-exact-page-scroller]'), null, { timeout: 5000 });
    expect(await state()).toEqual({ page: 'scroll-home', split: null });
    await page.setViewportSize({ width: 1100, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="route-home"]').hasAttribute('data-exact-split'), null, { timeout: 5000 });
    expect(await state()).toEqual({ page: null, split: 'list' });
    await page.setViewportSize({ width: 390, height: 600 });
    await page.waitForFunction(() => !!document.querySelector('[data-exact-page-scroller]'), null, { timeout: 5000 });
    expect(await state()).toEqual({ page: 'scroll-home', split: null });
  });
}, 240000);

/** `run(page, server)` with the split fixture served and a page 390 by 600. */
async function splitPage(run) {
  await renderedPages(SPLIT, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      await run(await browser.newPage({ viewport: { width: 390, height: 600 } }), server);
    } finally { await browser.close(); server.stop(true); }
  });
}

// A percentage height under the page's route resolves against the window's height while the content ends within the
// window, as it did in the route's own scroller (page-scroll.js `fit`); past that each frame is as tall as the content.
const FRAMES = `routes nav
  home "/"

component Frames
  state rows = 1
  action more
    rows = 30
  action four
    rows = 4
  action fewer
    rows = 1
  state far = false
  action place
    far = not far
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` height="100%" testId="route"
          column height="100%" testId="frame"
            scroll height="100%" position="relative" testId="scroller"
              button "More" press=more testId="more"
              button "Four" press=four testId="four"
              button "Fewer" press=fewer testId="fewer"
              button "Far" press=place testId="place"
              column height=(rows * 100)
              if far
                column position="absolute" top=900 height=50 width=50
`;

for (const engine of ['chromium', 'webkit']) engineTest[engine](`a percentage height under the page's route fills the window, and follows content taller than it (${engine})`, async () => {
  await renderedPages(FRAMES, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      // What the window reports of the page: a resize observer's undelivered notifications are an `error` event
      await page.addInitScript(() => { globalThis.errors = []; addEventListener('error', (event) => globalThis.errors.push(event.message)); });
      // The page's mode, the root's `display`, the route's and the frame's heights, and the document's
      const heights = () => page.evaluate(() => [document.documentElement.getAttribute('data-scrolldocument'), getComputedStyle(document.getElementById('exact-root')).display,
        ...['route', 'frame'].map((id) => Math.round(document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect().height)), document.scrollingElement.scrollHeight]);
      // The frame is as tall as `tall` says: the content (true), else the route's own height
      const settled = (tall, own = 600) => page.waitForFunction(([tall, own]) => { const frame = document.querySelector('[data-testid="frame"]').getBoundingClientRect().height;
        return frame > own + 1 === tall && Math.abs(frame - (tall ? document.querySelector('[data-testid="scroller"]').getBoundingClientRect().height : own)) < 1; }, [tall, own], { timeout: 5000 }).catch(() => {});
      await page.goto(server.url.href);
      await page.waitForFunction(() => document.documentElement.getAttribute('data-scrolldocument') === 'route', null, { timeout: 10000 });
      await settled(false);
      expect(await heights()).toEqual(['route', 'block', 600, 600, 600]);
      await page.click('[data-testid="more"]');
      await settled(true);
      const [, , route, frame, all] = await heights();
      expect([all > 3000, route, frame]).toEqual([true, all, all]);
      await page.click('[data-testid="fewer"]');
      await settled(false);
      expect(await heights()).toEqual(['route', 'block', 600, 600, 600]);
      // A box placed past the window's end is in no frame's height: the page scrolls to it and the frames fill the
      // window, as under the grid's row of an authored `scroll document`
      await page.click('[data-testid="place"]');
      await page.waitForFunction(() => document.scrollingElement.scrollHeight === 950, null, { timeout: 5000 }).catch(() => {});
      expect(await heights()).toEqual(['route', 'block', 600, 600, 950]);
      await page.click('[data-testid="place"]');
      await page.waitForFunction(() => document.scrollingElement.scrollHeight === 600, null, { timeout: 5000 }).catch(() => {});
      // A window shorter than the content, and tall again
      await page.setViewportSize({ width: 390, height: 120 });
      await settled(true, 120);
      const short = await heights();
      expect([short[2] > 120, short[3]]).toEqual([true, short[2]]);
      await page.setViewportSize({ width: 390, height: 600 });
      await settled(false);
      expect([await heights(), await page.evaluate(() => globalThis.errors)]).toEqual([['route', 'block', 600, 600, 600], []]);
      // The height the shell gives the route is the small viewport's, which on an iPhone is less than the window's
      // while Safari's toolbar is hidden. Here it is 300 px of a 600 px window: content between the two does not fit.
      await page.addStyleTag({ content: 'html[data-scrolldocument="route"] [data-exact-frame][navigationKey] { min-height: 300px !important; } html[data-scrolldocument="route"] [data-exact-frame][data-exact-page-fits] { height: 300px !important; }' });
      await settled(false, 300);
      expect((await heights()).slice(2, 4)).toEqual([300, 300]);
      await page.click('[data-testid="four"]');
      await settled(true, 300);
      const content = await page.evaluate(() => Math.round(document.querySelector('[data-testid="scroller"]').getBoundingClientRect().height));
      expect([content > 400 && content < 600, (await heights()).slice(2, 4)]).toEqual([true, [content, content]]);
      await page.click('[data-testid="fewer"]');
      await settled(false, 300);
      expect([(await heights()).slice(2, 4), await page.evaluate(() => globalThis.errors)]).toEqual([[300, 300], []]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// A `flex=1` scroller inside a `height="100%"` flex column shrinking past the window's height, and a sibling held
// header growing while `data-exact-page-fits` is set, both resize an observed scroller; writing the mark and room
// outside the ResizeObserver delivery avoids a resize loop error on the window.
const FLEX_SCROLLER = `routes nav
  home "/"
    barred "/bar"

component FlexScroller
  state tall = true
  state bigBar = false
  action shrink
    tall = false
  action grow
    tall = true
  action toggleBar
    bigBar = not bigBar
  action openBar
    nav = push(nav, path("barred"))
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 height="100%" display="flex" flex-direction="column" testId="route"
            column height="100%" display="flex" flex-direction="column" testId="frame"
              scroll flex=1 min-height=0 testId="scroller"
                button "Shrink" press=shrink testId="shrink"
                button "Grow" press=grow testId="grow"
                button "Bar" press=openBar testId="open-bar"
                column height=(tall ? 900 : 120)
        else
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 height="100%" display="flex" flex-direction="column" testId="route-bar"
            header
              text "Bar" role="heading" aria-level=1
              if bigBar
                column height=60
            scroll flex=1 min-height=0 testId="scroller-bar"
              button "Shrink" press=shrink testId="shrink-bar"
              button "BigBar" press=toggleBar testId="big-bar"
              column height=(tall ? 900 : 120)
`;

for (const engine of ['chromium', 'webkit']) engineTest[engine](`shrinking a flex scroller or growing a sibling held bar reports no resize loop error (${engine})`, async () => {
  await renderedPages(FLEX_SCROLLER, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      await page.addInitScript(() => { globalThis.errors = []; addEventListener('error', (event) => globalThis.errors.push(event.message)); });
      const frames = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(done)))));
      const read = (routeId, scrollerId) => page.evaluate(([r, s]) => [
        document.querySelector(`[data-testid="${r}"]`).hasAttribute('data-exact-page-fits'),
        Math.round(document.querySelector(`[data-testid="${s}"]`).getBoundingClientRect().height),
        globalThis.errors.slice(),
      ], [routeId, scrollerId]);
      await page.goto(server.url.href);
      await page.waitForFunction(() => document.documentElement.getAttribute('data-scrolldocument') === 'route', null, { timeout: 10000 });
      await frames();
      expect((await read('route', 'scroller'))[0]).toBe(false);
      await page.click('[data-testid="shrink"]');
      await page.waitForFunction(() => document.querySelector('[data-testid="route"]').hasAttribute('data-exact-page-fits'), null, { timeout: 5000 });
      await frames();
      expect(await read('route', 'scroller')).toEqual([true, 600, []]);
      await page.click('[data-testid="grow"]');
      await page.waitForFunction(() => !document.querySelector('[data-testid="route"]').hasAttribute('data-exact-page-fits'), null, { timeout: 5000 });
      await frames();
      const [fitsAfterGrow, heightAfterGrow, growErrors] = await read('route', 'scroller');
      expect([fitsAfterGrow, heightAfterGrow > 900, growErrors]).toEqual([false, true, []]);
      await page.click('[data-testid="open-bar"]');
      await page.waitForFunction(() => !!document.querySelector('[data-testid="scroller-bar"][data-exact-page-scroller]'), null, { timeout: 5000 });
      await page.click('[data-testid="shrink-bar"]');
      await page.waitForFunction(() => document.querySelector('[data-testid="route-bar"]').hasAttribute('data-exact-page-fits'), null, { timeout: 5000 });
      await frames();
      const [barFitsBefore, barHeightBefore, barShrinkErrors] = await read('route-bar', 'scroller-bar');
      expect([barFitsBefore, barShrinkErrors]).toEqual([true, []]);
      await page.click('[data-testid="big-bar"]');
      await frames();
      const [barFitsAfter, barHeightAfter, barGrowErrors] = await read('route-bar', 'scroller-bar');
      expect([barFitsAfter, barHeightBefore - barHeightAfter, barGrowErrors]).toEqual([true, 60, []]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// Boot builds a page in place of the one it was served: a static host's home page at the path of a route the client
// draws, a page whose named answers did not come, and a page that is not the plan's projection (here by a stored
// state the render never had). The served page's author scrolls the document, so `<html>` is served marked and the
// root a grid. What is built is first measured under the `display` the root then keeps: the mark is that page's own
// before a box of it is built (document-scroll.js `markDocument`).
const DISCARDED = `routes nav
  home "/" render=build activate=idle
  other "/other" render=client
  bound "/bound" render=client
  third "/third" render=client

component Discarded
  state plain = 0 persist
  action flatten
    plain = plain + 1
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home" and plain > 0
          column navigationKey=\`\${e.id}\` testId="route-bare"
            button "Bare"
        else if e.name == "other"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-other"
            scroll flex=1 min-height=0
              column height=1500
        else if e.name == "bound"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-bound"
            scroll scrollTop=200 flex=1 min-height=0 testId="scroller-bound"
              column height=1500
        else
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column" testId=\`route-\${e.name}\`
            scroll document flex=1 min-height=0
              button \`Plain \${plain}\` press=flatten testId="flatten"
              column height=1500
`;

/** `run(shown, served)` over the pages of `DISCARDED`. `shown(at, route)` opens `at` and answers `[page, state]`, the
 * state being the root's `display` at the first read of layout that finds the element `route`, the last write of the
 * page's mark, the mark, the root's `display`, and what the boot said of the served page. `served.named`: the home page
 * names its answers, which are no longer kept (LLP 1048.007 D10). */
async function discardedPages(engine, run) {
  await renderedPages(DISCARDED, async (_, html, dist) => {
    expect(html('')).toMatch(/<html[^>]* data-scrolldocument/);
    const served = { named: false };
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      if (path.startsWith('/.exact/checkpoint/')) return new Response('gone', { status: 404 });
      if (/\.\w+$/.test(path) && existsSync(file)) return new Response(Bun.file(file));
      const page = await Bun.file(resolve(dist, 'index.html')).text();
      return new Response(served.named ? page.replace(/(<script type="application\/vnd\.exact\.checkpoint"[^>]*)>[^<]*</, '$1 data-src="/.exact/checkpoint/gone.json"><') : page, { headers: { 'content-type': 'text/html' } });
    } });
    const browser = await suiteBrowser(engine);
    try {
      const context = await browser.newContext({ viewport: { width: 390, height: 600 } });
      await context.addInitScript(() => {
        globalThis.firsts = []; globalThis.marks = [];
        const seen = new WeakSet(), computed = getComputedStyle;
        let reading = false;
        const note = () => {
          for (const route of reading ? [] : document.querySelectorAll('#exact-root [data-testid^="route-"]')) {
            if (seen.has(route)) continue;
            seen.add(route); reading = true;
            globalThis.firsts.push([route.dataset.testid, computed(document.getElementById('exact-root')).display]);
            reading = false;
          }
        };
        globalThis.getComputedStyle = function () { note(); return computed.apply(this, arguments); };
        for (const name of ['getBoundingClientRect', 'getClientRects']) {
          const own = Element.prototype[name];
          Element.prototype[name] = function () { note(); return own.apply(this, arguments); };
        }
        for (const [proto, names] of [[Element.prototype, ['clientHeight', 'clientWidth', 'scrollHeight', 'scrollWidth', 'scrollTop']], [HTMLElement.prototype, ['offsetHeight', 'offsetWidth', 'offsetTop']]]) {
          for (const name of names) {
            const own = Object.getOwnPropertyDescriptor(proto, name);
            Object.defineProperty(proto, name, { ...own, get() { note(); return own.get.call(this); } });
          }
        }
        for (const name of ['setAttribute', 'removeAttribute', 'toggleAttribute']) {
          const own = Element.prototype[name];
          Element.prototype[name] = function (attribute, value) {
            if (attribute === 'data-scrolldocument' && this === document.documentElement) globalThis.marks.push(name === 'setAttribute' ? value : name === 'toggleAttribute' && (value ?? !this.hasAttribute(attribute)) ? '' : null);
            return own.apply(this, arguments);
          };
        }
      });
      await run(async (at, route) => {
        const page = await context.newPage();
        await page.goto(new URL(at, server.url).href);
        await page.waitForFunction((route) => !!globalThis.exact?.ready && globalThis.firsts.some(([id]) => id === route), route, { timeout: 10000 }).catch(() => {});
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        return [page, await page.evaluate((route) => [globalThis.firsts.findLast(([id]) => id === route)?.[1], globalThis.marks.at(-1), document.documentElement.getAttribute('data-scrolldocument'),
          getComputedStyle(document.getElementById('exact-root')).display, globalThis.exact.journal.map((line) => /rendering fresh|adoption abandoned|adopted the document/.exec(line)?.[0]).filter(Boolean).join()], route)];
      }, served);
    } finally { await browser.close(); server.stop(true); }
  });
}

for (const engine of ['chromium', 'webkit']) engineTest[engine](`a page built in place of the one served is first measured under the root's display it keeps (${engine})`, async () => {
  await discardedPages(engine, async (shown, served) => {
    // Adopted, the served page keeps its mark, which nothing writes
    expect((await shown('/', 'route-home'))[1]).toEqual(['grid', undefined, '', 'grid', 'adopted the document']);
    // Another route's page: one whose route scrolls the page with its own scroller, one with a bound inner scrollTop,
    // and one that says `scroll document` too.
    expect((await shown('/other', 'route-other'))[1]).toEqual(['block', 'route', 'route', 'block', 'rendering fresh']);
    const [boundPage, boundState] = await shown('/bound', 'route-bound');
    expect(boundState).toEqual(['block', null, null, 'block', 'rendering fresh']);
    expect(await boundPage.evaluate(() => Math.round(document.querySelector('[data-testid="scroller-bound"]').scrollTop))).toBe(200);
    const [third, authored] = await shown('/third', 'route-third');
    expect(authored).toEqual(['grid', undefined, '', 'grid', 'rendering fresh']);
    // The stored state gives the home page a route with no scroller, holding another element than the one served:
    // the page is built afresh where its answers did not come, and otherwise once its adoption is abandoned
    await third.click('[data-testid="flatten"]');
    await third.waitForFunction(() => document.querySelector('[data-testid="flatten"]').textContent === 'Plain 1', null, { timeout: 5000 });
    served.named = true;
    expect((await shown('/', 'route-bare'))[1]).toEqual(['block', null, null, 'block', 'rendering fresh']);
    served.named = false;
    expect((await shown('/', 'route-bare'))[1]).toEqual(['block', null, null, 'block', 'adoption abandoned']);
  });
}, 180000);

// A served row that waits for its adoption (mount.js, "Adoption in slices") may hold the page's scroller, so the
// mark `<html>` was served with stays while one waits. Once the last is adopted, by a slice or as the reader's
// pointer reaches it, the mark is the view's: here a stored state the render never had leaves the row's scroller
// `document` false, or the row another element's, so that it is built afresh. The rows adopted before it were laid
// out under the served mark, so this change of the root's `display` is made with their boxes built.
const LATE = `routes nav
  home "/" render=build activate=idle

component Late
  state plain = 0 persist
  action flatten
    plain = plain + 1
  view
    column position="absolute" inset=0 display="flex" flex-direction="column"
      for part in [1, 2] key=part
        column flex=(part == 2 ? 1 : 0) min-height=(part == 2 ? 0 : 60) display="flex" flex-direction="column" testId=\`part-\${part}\`
          if part == 1
            button \`Plain \${plain}\` press=flatten testId="flatten"
          else if plain < 2
            scroll document=(plain == 0) flex=1 min-height=0 testId="scroller"
              column height=1500
          else
            button "Bare" testId="bare"
`;

for (const engine of ['chromium', 'webkit']) engineTest[engine](`the last waiting row adopted, the page's mark is the view's (${engine})`, async () => {
  await renderedPages(LATE, async (_, html, dist) => {
    expect(html('')).toMatch(/<html[^>]* data-scrolldocument/);
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser(engine);
    try {
      const context = await browser.newContext({ viewport: { width: 390, height: 600 } });
      // While `late`, each read of the clock is 20 ms after the last: the boot adopts the list's first row, past its
      // budget by the second, and no slice adopts a row
      await context.addInitScript(() => {
        const now = performance.now.bind(performance);
        let ahead = 0;
        globalThis.late = true;
        performance.now = () => now() + (globalThis.late ? (ahead += 20) : ahead);
      });
      const open = async () => {
        const page = await context.newPage();
        await page.goto(server.url.href);
        await page.waitForFunction(() => globalThis.exact?.journal?.some((line) => line.includes('adopted the document')), null, { timeout: 10000 });
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        return page;
      };
      // The page's mark, the root's `display`, and whether the second row is still the one served
      const state = (page) => page.evaluate(() => [document.documentElement.getAttribute('data-scrolldocument'), getComputedStyle(document.getElementById('exact-root')).display,
        document.querySelector('[data-testid="scroller"]')?.getAttribute('data-scrolldocument') === 'true']);
      // The second row adopted: by the slices once the clock runs, else as the pointer reaches it
      const adopted = async (page, slices) => {
        expect(await state(page)).toEqual(['', 'grid', true]);
        if (slices) await page.evaluate(() => { globalThis.late = false; });
        else await page.hover('[data-testid="part-2"]');
        await page.waitForFunction(() => document.querySelector('[data-testid="scroller"]')?.getAttribute('data-scrolldocument') !== 'true', null, { timeout: 5000 }).catch(() => {});
        return [await state(page), await page.evaluate(() => globalThis.exact.journal.some((line) => line.includes('a row built afresh')))];
      };
      const flatten = async (page, to) => { await page.click('[data-testid="flatten"]'); await page.waitForFunction((to) => document.querySelector('[data-testid="flatten"]').textContent === to, `Plain ${to}`, { timeout: 5000 }); };
      await flatten(await open(), 1);
      // Adopted in place, its scroller no longer the page's
      expect(await adopted(await open(), true)).toEqual([[null, 'block', false], false]);
      const reached = await open();
      expect(await adopted(reached, false)).toEqual([[null, 'block', false], false]);
      await flatten(reached, 2);
      // Built afresh, with no scroller
      expect(await adopted(await open(), true)).toEqual([[null, 'block', false], true]);
      expect(await adopted(await open(), false)).toEqual([[null, 'block', false], true]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 180000);

// GitHub #2652: adopting a `scroll document=false` view while a served row still holds the page's `scroll document`
// must keep `<html>`'s served mark intact until the last waiting row adopts, avoiding a grid -> block -> grid flash.
const LATE_TRACKED = `routes nav
  home "/" render=build activate=idle

component LateTracked
  state plain = 0 persist
  action flatten
    plain = plain + 1
  view
    column position="absolute" inset=0 display="flex" flex-direction="column"
      for part in [1, 2] key=part
        column flex=(part == 2 ? 1 : 0) min-height=(part == 2 ? 0 : 80) display="flex" flex-direction="column" testId=\`part-\${part}\`
          if part == 1
            button \`Plain \${plain}\` press=flatten testId="flatten"
            scroll document=false height=40 testId="other-scroller"
              column height=120
          else
            scroll document=(plain == 0) flex=1 min-height=0 testId="scroller"
              column height=1500
`;

chromeTest('adopting a scroll document=false view while a served row waits keeps the served mark intact', async () => {
  await renderedPages(LATE_TRACKED, async (_, html, dist) => {
    expect(html('')).toMatch(/<html[^>]* data-scrolldocument/);
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser('chromium');
    try {
      const context = await browser.newContext({ viewport: { width: 390, height: 600 } });
      await context.addInitScript(() => {
        const now = performance.now.bind(performance);
        let ahead = 0;
        globalThis.late = true;
        globalThis.marks = [];
        performance.now = () => now() + (globalThis.late ? (ahead += 20) : ahead);
        for (const name of ['setAttribute', 'removeAttribute', 'toggleAttribute']) {
          const own = Element.prototype[name];
          Element.prototype[name] = function (attribute, value) {
            if (attribute === 'data-scrolldocument' && this === document.documentElement) globalThis.marks.push(name === 'setAttribute' ? value : name === 'toggleAttribute' && (value ?? !this.hasAttribute(attribute)) ? '' : null);
            return own.apply(this, arguments);
          };
        }
      });
      const open = async () => {
        const page = await context.newPage();
        await page.goto(server.url.href);
        await page.waitForFunction(() => globalThis.exact?.journal?.some((line) => line.includes('adopted the document')), null, { timeout: 10000 });
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        return page;
      };
      const state = (page) => page.evaluate(() => [
        document.documentElement.getAttribute('data-scrolldocument'),
        getComputedStyle(document.getElementById('exact-root')).display,
        globalThis.marks.slice(),
      ]);
      // Row 1 adopted `scroll document=false` while row 2's served `scroll document` still waits: mark stays intact.
      const keep = await open();
      expect(await state(keep)).toEqual(['', 'grid', []]);
      await keep.evaluate(() => { globalThis.late = false; });
      await keep.waitForFunction(() => globalThis.exact.inflight.n === 0, null, { timeout: 5000 });
      await keep.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      expect(await state(keep)).toEqual(['', 'grid', []]);
      // Once persisted state flips row 2 to document=false, waiting keeps the served mark and adoption removes it.
      await keep.click('[data-testid="flatten"]');
      await keep.waitForFunction(() => document.querySelector('[data-testid="flatten"]').textContent === 'Plain 1', null, { timeout: 5000 });
      const drop = await open();
      expect(await state(drop)).toEqual(['', 'grid', []]);
      await drop.evaluate(() => { globalThis.late = false; });
      await drop.waitForFunction(() => !document.documentElement.hasAttribute('data-scrolldocument'), null, { timeout: 5000 });
      expect(await state(drop)).toEqual([null, 'block', [null]]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// GitHub #2652. Where the author scrolls the document, the scroller the route's bar follows is the author's, as on the
// other hosts (host/painted `content_scroller`), though the shell lays it out `overflow: visible`. A projection
// looks for no scroller inside it: a strip there that scrolls sideways is not the route's, and a commit reads the
// style of nothing under it.
const AUTHORED = `routes nav
  home "/"

component Authored
  state n = 0
  action bump
    n = n + 1
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationBar="transparent" position="absolute" inset=0 display="flex" flex-direction="column" testId="route"
          header
            text "Home" role="heading" aria-level=1
          scroll document flex=1 min-height=0 testId="page"
            row overflow-x="auto" testId="strip"
              column width=900 height=40
            button \`Bump \${n}\` press=bump testId="bump"
            column height=1500
`;

for (const engine of ['chromium', 'webkit']) engineTest[engine](`a bar follows the document its author scrolls, and a commit reads no style inside that scroller (${engine})`, async () => {
  await renderedPages(AUTHORED, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const clear = (mark) => page.waitForFunction((mark) => document.querySelector('[data-testid="route"] > header')?.getAttribute('data-exact-clear') === mark, mark, { timeout: 5000 }).catch(() => {});
      const bar = () => page.evaluate(() => [document.documentElement.getAttribute('data-scrolldocument'), document.querySelector('[data-testid="route"] > header').getAttribute('data-exact-clear'), scrollY > 0]);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await clear('');
      expect(await bar()).toEqual(['', '', false]);
      await page.evaluate(() => scrollTo(0, 300));
      await clear('scrolled');
      expect(await bar()).toEqual(['', 'scrolled', true]);
      // The press's commit and the frame after it
      const read = await page.evaluate(async () => {
        const computed = globalThis.getComputedStyle, scroller = document.querySelector('[data-testid="page"]'), read = [];
        globalThis.getComputedStyle = (el, ...rest) => { if (el !== scroller && scroller.contains(el)) read.push(el.getAttribute('data-testid') ?? el.localName); return computed(el, ...rest); };
        try {
          document.querySelector('[data-testid="bump"]').click();
          await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        } finally { globalThis.getComputedStyle = computed; }
        return [document.querySelector('[data-testid="bump"]').textContent, read];
      });
      expect(read).toEqual(['Bump 1', []]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// GitHub #2652: a transparent bar skips a hidden `scroll document` (marked `data-exact-offpage`) ahead of the route's
// visible scroller, and refreshes `data-exact-offpage` when a covered route with a visible `scroll document` returns so
// projection does not mistake an inner scroller for the route's scroller.
const HIDDEN_DOC = `routes nav
  home "/"
    detail "/detail"

component HiddenDoc
  state hideDoc = true
  action toggle
    hideDoc = not hideDoc
  action openDetail
    nav = push(nav, path("detail"))
  action pop
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` navigationBar="transparent" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-home"
            header
              text "Home" role="heading" aria-level=1
            scroll document visibility=(hideDoc ? "hidden" : "visible") height=40 flex-shrink=0 min-height=0 testId="doc-scroller"
              button "Toggle Doc" press=toggle testId="toggle-doc"
              button "Open Detail" press=openDetail testId="open-detail"
              column height=1500
            scroll flex=1 min-height=0 testId="inner-scroller"
              button "Toggle" press=toggle testId="toggle"
              column height=1500
        else
          column navigationKey=\`\${e.id}\` navigationBar="transparent" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-detail"
            header
              text "Detail" role="heading" aria-level=1
            scroll flex=1 min-height=0 testId="detail-scroller"
              button "Back" margin-top=80 press=pop testId="back"
              column height=1500
`;

chromeTest('a transparent bar skips an offpage scroll document ahead of a visible scroller and follows a returning route scroller', async () => {
  await renderedPages(HIDDEN_DOC, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const clear = (route, mark) => page.waitForFunction(([r, m]) => document.querySelector(`[data-testid="${r}"] > header`)?.getAttribute('data-exact-clear') === m, [route, mark], { timeout: 5000 }).catch(() => {});
      const state = () => page.evaluate(() => ({
        docAttr: document.documentElement.getAttribute('data-scrolldocument'),
        offpage: document.querySelector('[data-testid="doc-scroller"]')?.hasAttribute('data-exact-offpage') ?? null,
        pageScroller: document.querySelector('[data-exact-page-scroller]')?.getAttribute('data-testid') ?? null,
        clear: document.querySelector('[data-testid="route-home"] > header')?.getAttribute('data-exact-clear') ?? null,
      }));
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await clear('route-home', '');
      expect(await state()).toEqual({ docAttr: null, offpage: true, pageScroller: null, clear: '' });
      // Scrolling the visible inner scroller to 300 px updates the transparent bar, skipping the hidden `scroll document`.
      await page.evaluate(() => { document.querySelector('[data-testid="inner-scroller"]').scrollTop = 300; });
      await clear('route-home', 'scrolled');
      expect(await state()).toEqual({ docAttr: null, offpage: true, pageScroller: null, clear: 'scrolled' });
      await page.evaluate(() => { document.querySelector('[data-testid="inner-scroller"]').scrollTop = 0; });
      await clear('route-home', '');
      // Showing the `scroll document` switches the bar to the document scroller.
      await page.click('[data-testid="toggle"]');
      await page.waitForFunction(() => document.documentElement.getAttribute('data-scrolldocument') === '', null, { timeout: 5000 });
      await page.evaluate(() => scrollTo(0, 300));
      await clear('route-home', 'scrolled');
      expect(await state()).toEqual({ docAttr: '', offpage: false, pageScroller: null, clear: 'scrolled' });
      await page.evaluate(() => scrollTo(0, 0));
      await clear('route-home', '');
      // Covering `home` marks `doc-scroller` offpage; popping back refreshes the mark before projection runs so `home`
      // does not offer `inner-scroller` and its transparent bar keeps following the document.
      await page.click('[data-testid="open-detail"]');
      await page.waitForFunction(() => document.querySelector('[data-testid="doc-scroller"]')?.hasAttribute('data-exact-offpage') === true, null, { timeout: 5000 });
      await page.click('[data-testid="back"]');
      await page.waitForFunction(() => !document.querySelector('[data-testid="route-detail"]'), null, { timeout: 5000 });
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      expect(await state()).toEqual({ docAttr: '', offpage: false, pageScroller: null, clear: '' });
      await page.evaluate(() => scrollTo(0, 300));
      await clear('route-home', 'scrolled');
      expect(await state()).toEqual({ docAttr: '', offpage: false, pageScroller: null, clear: 'scrolled' });
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// A route that is itself the scroller (`column navigationKey=... position="absolute" inset=0 overflow-y="auto"`,
// as RealWorld's routes are) carries `data-exact-frame` alongside `data-exact-page-scroller` so it is not pinned
// `position: fixed`, expands when content loads asynchronously, scrolls via the document, holds a sticky app bar
// above its flow without overlapping content, and restores its scroll offset across push/pop.
const SELF_SCROLLER = `routes nav
  home "/"
    bar "/bar"

component SelfScroller
  state loaded = false
  action load
    loaded = true
  action openBar
    nav = push(nav, path("bar"))
  action back
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%" position="relative" display="flex" flex-direction="column"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 overflow-y="auto" testId="route-home"
            header
              nav aria-label="Site"
                link href="/"
                  text "Home"
                link href="/bar"
                  text "Bar"
            button "Load" press=load testId="load"
            button "Bar" press=openBar testId="open-bar"
            if loaded
              column height=1600 testId="tall-feed"
                text "Loaded feed"
            else
              column height=120 testId="short-feed"
                text "Loading..."
        else
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 overflow-y="auto" testId="route-bar"
            header
              text "App Bar" role="heading" aria-level=1
            column height=1600 testId="bar-body"
              text "Under bar"
`;

chromeTest('a route that is its own scroller scrolls the page, grows asynchronously, and holds its sticky bar', async () => {
  await renderedPages(SELF_SCROLLER, async (_, __, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname, file = resolve(dist, path.slice(1));
      return new Response(Bun.file(/\.\w+$/.test(path) && existsSync(file) ? file : resolve(dist, 'index.html')));
    } });
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 700 } });
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await page.waitForFunction(() =>
        document.documentElement.getAttribute('data-scrolldocument') === 'route'
        && document.querySelector('[data-testid="route-home"]')?.hasAttribute('data-exact-page-scroller'), null, { timeout: 5000 });
      const short = await page.evaluate(() => {
        const route = document.querySelector('[data-testid="route-home"]'), cs = getComputedStyle(route);
        return {
          frame: route.hasAttribute('data-exact-frame'),
          fits: route.hasAttribute('data-exact-page-fits'),
          position: cs.position,
          overflowY: cs.overflowY,
        };
      });
      expect(short).toEqual({ frame: true, fits: false, position: 'relative', overflowY: 'visible' });

      // Grow asynchronously from short loading state to 1600 px feed and wheel-scroll the page.
      await page.click('[data-testid="load"]');
      await page.waitForSelector('[data-testid="tall-feed"]', { timeout: 5000 });
      await page.mouse.move(195, 350);
      await page.mouse.wheel(0, 500);
      await page.waitForFunction(() => scrollY >= 400, null, { timeout: 5000 });
      const scrolledHome = await page.evaluate(() => ({
        docHeight: document.scrollingElement.scrollHeight,
        routeHeight: Math.round(document.querySelector('[data-testid="route-home"]').getBoundingClientRect().height),
        y: Math.round(scrollY),
      }));
      expect(scrolledHome.docHeight).toBeGreaterThan(1500);
      expect(scrolledHome.routeHeight).toBeGreaterThan(1500);
      expect(scrolledHome.y).toBeGreaterThanOrEqual(400);

      // Push a self-scrolling route with a sticky app bar: bar stays fixed at top: 0 and content starts below it.
      await page.evaluate(() => document.querySelector('[data-testid="open-bar"]').click());
      await page.waitForFunction(() =>
        document.querySelector('[data-testid="route-bar"]')?.hasAttribute('data-exact-page-scroller'), null, { timeout: 5000 });
      const barTop = await page.evaluate(() => {
        const route = document.querySelector('[data-testid="route-bar"]');
        const header = route.querySelector(':scope > header');
        const body = document.querySelector('[data-testid="bar-body"]');
        const hr = header.getBoundingClientRect(), br = body.getBoundingClientRect();
        return {
          frame: route.hasAttribute('data-exact-frame'),
          held: header.hasAttribute('data-exact-page-held'),
          headerPos: getComputedStyle(header).position,
          headerTop: Math.round(hr.top),
          gap: Math.round(br.top - hr.bottom),
          homeFixed: getComputedStyle(document.querySelector('[data-testid="route-home"]')).position,
        };
      });
      expect(barTop).toEqual({ frame: true, held: true, headerPos: 'fixed', headerTop: 0, gap: 0, homeFixed: 'fixed' });

      await page.mouse.wheel(0, 400);
      await page.waitForFunction(() => scrollY >= 300, null, { timeout: 5000 });
      expect(await page.evaluate(() => Math.round(document.querySelector('[data-testid="route-bar"] > header').getBoundingClientRect().top))).toBe(0);

      // Popping back restores the first self-scrolling route and its previous document scroll offset.
      await page.evaluate(() => history.back());
      await page.waitForFunction(() =>
        document.querySelector('[data-testid="route-home"]')?.hasAttribute('data-exact-page-scroller') && Math.abs(scrollY - 500) <= 5, null, { timeout: 5000 });
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);
