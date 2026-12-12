import { test, expect } from 'bun:test';
import { createServer } from 'node:http';
import { drivable, need } from '../../scripts/coverage.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { renderedPages } from './rendered-pages.mjs';

const chromeTest = need('chrome', chromium().unavailable);

// Serves the build at `dist` as a site's server does (serve.mjs `serveBuildTree`)
async function serve(dist) {
  const server = createServer((request, response) => serveBuildTree(dist, request, response));
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    url: new URL(`http://127.0.0.1:${server.address().port}/`),
    stop: () => {
      server.closeAllConnections();
      return new Promise(resolve => server.close(resolve));
    },
  };
}

// #2258: on a `scroll document` page, the browser scrolls `document.scrollingElement`
// and dispatches `scroll` and `scrollend` at `document` (bubbling to `window`), not on
// the element itself. Both handlers must still fire with document metrics, only for the
// active page scroller (not a hidden retained route), and switch cleanly when `document=`
// toggles between document and inner scrolling or unmounts.
chromeTest('scroll= and scrollend= fire on a scroll document page, skip offpage routes, and follow dynamic document= toggles', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
    detail "/detail" render=build activate=idle

component App
  state homeY = 0
  state homeCount = 0
  state homeEnds = 0
  state homeMetrics = ""
  state detailY = 0
  state detailCount = 0
  state detailEnds = 0
  state pageMode = true
  state shown = true

  action homeMoved(x: number, top: number, e: ScrollEvent)
    homeY = top
    homeCount = homeCount + 1
    homeMetrics = \`\${x},\${top},\${e.scrollHeight},\${e.clientHeight}\`

  action homeEnded
    homeEnds = homeEnds + 1

  action detailMoved(x: number, top: number)
    detailY = top
    detailCount = detailCount + 1

  action detailEnded
    detailEnds = detailEnds + 1

  action openDetail
    nav = push(nav, path("detail"))

  action back
    nav = back(nav)

  action toggleMode
    pageMode = not pageMode

  action unmountScroller
    shown = false

  action follow(url: string)
    nav = go(nav, url)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
          if e.name == "home"
            row height=40
              button "Mode" press=toggleMode testId="mode"
              button "Unmount" press=unmountScroller testId="unmount"
              text \`\${homeY}|\${homeCount}|\${homeEnds}|\${homeMetrics}\` testId="home-out"
              text \`\${detailY}|\${detailCount}|\${detailEnds}\` testId="detail-out"
            if shown
              scroll document=pageMode scroll=homeMoved scrollend=homeEnded flex=1 min-height=0 testId="home-scroll"
                column height=500
                button "Open" press=openDetail testId="open"
                column height=3500
          if e.name == "detail"
            row height=40
              text \`\${homeY}|\${homeCount}|\${homeEnds}\` testId="detail-home-out"
              text \`\${detailY}|\${detailCount}|\${detailEnds}\` testId="detail-self-out"
            scroll document scroll=detailMoved scrollend=detailEnded flex=1 min-height=0 testId="detail-scroll"
              column height=2500
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist);
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const read = id => page.evaluate(sel => document.querySelector(`[data-testid="${sel}"]`)?.textContent ?? '', id);

      await page.goto(server.url.href);
      await page.waitForFunction(() => !!globalThis.exact?.ready, null, { timeout: 10000 });
      expect(await page.evaluate(() => globalThis.exact.journal.some(l => l.endsWith('adopted the document')))).toBe(true);

      // 1. Document scroll and scrollend fire with document.scrollingElement metrics.
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 450);
      }));
      const homeAfterScroll = await read('home-out');
      const [y1, count1, ends1, metrics1] = homeAfterScroll.split('|');
      const [mx, my, mh, mch] = metrics1.split(',').map(Number);
      expect([Number(y1), Number(count1) >= 1, Number(ends1)]).toEqual([450, true, 1]);
      expect([mx, my, mh >= 4000, mch]).toEqual([0, 450, true, 600]);

      // Synthetic element scroll must not double-fire while scrolling via document.
      await page.evaluate(() => {
        document.querySelector('[data-testid="home-scroll"]').dispatchEvent(new Event('scroll'));
      });
      expect(Number((await read('home-out')).split('|')[1])).toBe(Number(count1));

      // 2. Push detail route: home becomes data-exact-offpage; scrolling detail fires only detail's handlers.
      await page.click('[data-testid="open"]');
      await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      const homeBeforeDetailScroll = await read('detail-home-out');
      const detailBeforeScroll = await read('detail-self-out');
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 320);
      }));
      const homeAfterDetailScroll = await read('detail-home-out');
      const detailAfterScroll = await read('detail-self-out');
      expect(homeAfterDetailScroll).toBe(homeBeforeDetailScroll);
      expect(Number(detailAfterScroll.split('|')[0])).toBe(320);
      expect(Number(detailAfterScroll.split('|')[1])).toBeGreaterThan(Number(detailBeforeScroll.split('|')[1]));
      expect(Number(detailAfterScroll.split('|')[2])).toBe(Number(detailBeforeScroll.split('|')[2]) + 1);

      // Pop back to home: detail is unmounted, scrolling home fires only home's handlers.
      const detailCountBeforeBack = Number(detailAfterScroll.split('|')[1]);
      await page.evaluate(() => history.back());
      await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
      await page.waitForFunction(() => Math.round(scrollY) === 450, null, { timeout: 5000 });
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 700);
      }));
      expect(Number((await read('home-out')).split('|')[0])).toBe(700);
      expect(Number((await read('detail-out')).split('|')[1])).toBe(detailCountBeforeBack);

      // 3. Toggle document=false: inner element scrolls and reports its own bounded viewport.
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.click('[data-testid="mode"]');
      await page.waitForFunction(() => !document.documentElement.hasAttribute('data-scrolldocument'), null, { timeout: 5000 });
      const countBeforeInner = Number((await read('home-out')).split('|')[1]);
      await page.evaluate(() => {
        window.dispatchEvent(new Event('scroll'));
      });
      expect(Number((await read('home-out')).split('|')[1])).toBe(countBeforeInner);
      await page.evaluate(() => new Promise(done => {
        const el = document.querySelector('[data-testid="home-scroll"]');
        el.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        el.scrollTop = 240;
      }));
      const innerParts = (await read('home-out')).split('|');
      const [, iy, , ich] = innerParts[3].split(',').map(Number);
      expect([Number(innerParts[0]), iy, ich]).toEqual([240, 240, 560]);

      // Toggle back to document=true: document scrolling works again.
      await page.click('[data-testid="mode"]');
      await page.waitForFunction(() => document.documentElement.hasAttribute('data-scrolldocument'), null, { timeout: 5000 });
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 520);
      }));
      expect(Number((await read('home-out')).split('|')[0])).toBe(520);

      // 4. Unmount the scroller: settle at top so the Unmount button is already in view,
      // then verify neither scroll nor scrollend fires after unmount.
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 0);
      }));
      const [, countBeforeUnmount, endsBeforeUnmount] = (await read('home-out')).split('|').map(Number);
      await page.click('[data-testid="unmount"]');
      await page.waitForFunction(() => !document.querySelector('[data-testid="home-scroll"]'), null, { timeout: 5000 });
      await page.evaluate(() => {
        window.dispatchEvent(new Event('scroll'));
        window.dispatchEvent(new Event('scrollend'));
      });
      const [, countAfterUnmount, endsAfterUnmount] = (await read('home-out')).split('|').map(Number);
      expect([countAfterUnmount, endsAfterUnmount]).toEqual([countBeforeUnmount, endsBeforeUnmount]);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// LLP 1048.003 D4: the viewport takes the scroll padding of the page's scroller while the document scrolls the page,
// so that a fragment and the focus stop clear of a fixed bar, and gives it up when that scroller stops scrolling the
// document, the same element still in the page.
chromeTest('the viewport has the scroll padding of the page\'s scroller while the document scrolls it, and none after', async () => {
  const source = `component App
  state page = true
  action toggle
    page = not page
  view
    scroll document=page scroll-padding-top=25 height="100%"
      button "Toggle" press=toggle testId="toggle"
      column height=2000
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist);
    try {
      for (const engine of await drivable(['chromium', 'webkit'])) {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
          await page.goto(server.url.href);
          await page.waitForFunction(() => !!globalThis.exact?.ready, null, { timeout: 10000 });
          const padding = () => page.evaluate(() => getComputedStyle(document.documentElement).scrollPaddingTop);
          expect([engine, await padding()]).toEqual([engine, '25px']);
          await page.click('[data-testid="toggle"]');
          await page.waitForFunction(() => getComputedStyle(document.documentElement).scrollPaddingTop === 'auto', null, { timeout: 5000 }).catch(() => {});
          expect([engine, await padding()]).toEqual([engine, 'auto']);
        } finally {
          await browser.close();
        }
      }
    } finally {
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

chromeTest('a scroll= action that synchronously switches routes does not deliver its scroll or scrollend to the incoming route', async () => {
  const source = `routes nav
  tab a "/" render=build activate=idle
  tab b "/b" render=build activate=idle

component App
  state aHits = 0
  state bHits = 0
  state bEnds = 0

  action aMoved(x: number, top: number)
    aHits = aHits + 1
    if top >= 200
      nav = select(nav, "b")

  action bMoved(x: number, top: number)
    bHits = bHits + 1

  action bEnded
    bEnds = bEnds + 1

  action pick(name: string)
    nav = select(nav, name)

  action follow(url: string)
    nav = go(nav, url)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      row role="tablist" height=40
        button "A" role="tab" aria-controls="panel-a" aria-selected=(nav.tab == "a") press=pick("a") testId="open-a"
        button "B" role="tab" aria-controls="panel-b" aria-selected=(nav.tab == "b") press=pick("b") testId="open-b"
        text \`\${aHits}|\${bHits}|\${bEnds}\` testId="hits"
      for t in nav.tabs key=t.name
        column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
          for e in t.stack key=e.id
            column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
              if e.name == "a"
                scroll document scroll=aMoved flex=1 min-height=0 testId="scroll-a"
                  column height=2000
              if e.name == "b"
                scroll document scroll=bMoved scrollend=bEnded flex=1 min-height=0 testId="scroll-b"
                  column height=2000
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist);
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const hits = () => page.evaluate(() => document.querySelector('[data-testid="hits"]')?.textContent ?? '');
      await page.goto(server.url.href);
      await page.waitForFunction(() => !!globalThis.exact?.ready, null, { timeout: 10000 });
      // Visit tab B and park its saved scroll position at 300 so switching back to B at scrollY=300 causes no restoration scroll.
      await page.click('[data-testid="open-b"]');
      await page.waitForFunction(() => location.pathname === '/b', null, { timeout: 5000 });
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 300);
      }));
      await page.evaluate(() => document.querySelector('[data-testid="open-a"]').click());
      await page.waitForFunction(() => location.pathname === '/' && Math.round(scrollY) === 0, null, { timeout: 5000 });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      const [aBefore, bBefore, bEndsBefore] = (await hits()).split('|').map(Number);

      // Real scroll on tab A to 300 switches synchronously to tab B; B must hear neither this scroll nor its scrollend.
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 300);
      }));
      await page.waitForFunction(() => location.pathname === '/b', null, { timeout: 5000 });
      const [aAfter, bAfter, bEndsAfter] = (await hits()).split('|').map(Number);
      expect(aAfter).toBe(aBefore + 1);
      expect([bAfter, bEndsAfter]).toEqual([bBefore, bEndsBefore]);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// #2259: `scroll document` locks document scroll automatically behind an open modal
// dialog, modal sheet route, or `inert` overlay while keeping scrollY intact and
// allowing inner modal/sheet scrollers to scroll normally.
chromeTest('scroll document automatically locks behind modal dialogs, modal sheets, and inert overlays while preserving scrollY', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
    sheet "/sheet" render=build activate=idle

component App
  state drawerOpen = false

  action openDialog(id: string)
    showModal(id)

  action closeDialog(id: string)
    close(id)

  action openSheet
    nav = push(nav, path("sheet"))

  action closeSheet
    nav = back(nav)

  action toggleDrawer
    drawerOpen = not drawerOpen

  action follow(url: string)
    nav = go(nav, url)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            column inert=drawerOpen flex=1 min-height=0 display="flex" flex-direction="column" testId="page-wrap"
              row height=48 gap=8 position="sticky" top=0 z-index=2
                button "Dialog" press=openDialog(\`dlg-\${e.id}\`) testId="open-dialog"
                button "Sheet" press=openSheet testId="open-sheet"
                button "Drawer" press=toggleDrawer testId="open-drawer"
              scroll document flex=1 min-height=0 testId="home-scroll"
                column height=3200
            dialog id=\`dlg-\${e.id}\` width=300 height=280 display="flex" flex-direction="column" testId="dlg"
              row height=44 testId="dlg-header"
                text "Modal title"
                button "Close" press=closeDialog(\`dlg-\${e.id}\`) testId="close-dialog"
              scroll flex=1 min-height=0 testId="dlg-scroll"
                column height=1000
            if drawerOpen
              column position="absolute" inset=0 z-index=10 testId="drawer"
                column position="sticky" top=0 height=400 display="flex" flex-direction="column"
                  button "Close Drawer" press=toggleDrawer testId="close-drawer"
                  scroll flex=1 min-height=0 testId="drawer-scroll"
                    column height=900
        if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" position="absolute" inset=0 display="flex" flex-direction="column" testId="sheet"
            row height=48
              button "Done" press=closeSheet testId="close-sheet"
            scroll flex=1 min-height=0 testId="sheet-scroll"
              column height=1200
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist);
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const lockState = () => page.evaluate(() => ({
        locked: document.documentElement.hasAttribute('data-exact-scroll-locked'),
        overflowY: getComputedStyle(document.documentElement).overflowY,
        scrollY: Math.round(window.scrollY),
      }));

      await page.goto(server.url.href);
      await page.waitForFunction(() => !!globalThis.exact?.ready, null, { timeout: 10000 });

      // Scroll the document down to 600px.
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 600);
      }));
      expect(await lockState()).toEqual({ locked: false, overflowY: 'visible', scrollY: 600 });

      // 1. Native modal <dialog>: locks document, keeps scrollY=600, clips below viewport,
      // allows inner scroll with overscroll-behavior: contain, guards boundary touchmove, unlocks on Escape.
      await page.click('[data-testid="open-dialog"]');
      await page.waitForFunction(() => document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: true, overflowY: 'hidden', scrollY: 600 });

      const clipOnDialog = await page.evaluate(() => {
        const sc = document.querySelector('[data-testid="home-scroll"]');
        const dlgSc = document.querySelector('[data-testid="dlg-scroll"]');
        const expected = Math.max(0, Math.ceil(sc.getBoundingClientRect().bottom - window.innerHeight));
        return {
          clipped: sc.hasAttribute('data-exact-scroll-clip'),
          clipBottom: sc.style.getPropertyValue('--exact-scroll-clip-bottom'),
          expected: `${expected}px`,
          innerOverscroll: getComputedStyle(dlgSc).overscrollBehaviorY,
        };
      });
      expect(clipOnDialog).toEqual({
        clipped: true,
        clipBottom: clipOnDialog.expected,
        expected: clipOnDialog.expected,
        innerOverscroll: 'contain',
      });

      // Wheel on dialog header must not scroll the locked background document.
      const hdrBox = await page.locator('[data-testid="dlg-header"]').boundingBox();
      await page.mouse.move(hdrBox.x + 10, hdrBox.y + 10);
      await page.mouse.wheel(0, 300);
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      expect(Math.round(await page.evaluate(() => window.scrollY))).toBe(600);

      // Inner dialog scroller still scrolls normally and prevents touch chaining at its top/bottom edges.
      const boundaryTouch = await page.evaluate(() => {
        const el = document.querySelector('[data-testid="dlg-scroll"]');
        const drag = (y0, y1) => {
          const start = new Event('touchstart', { bubbles: true, cancelable: true });
          Object.defineProperty(start, 'touches', { value: [{ clientX: 100, clientY: y0 }] });
          el.dispatchEvent(start);
          const move = new Event('touchmove', { bubbles: true, cancelable: true });
          Object.defineProperty(move, 'touches', { value: [{ clientX: 100, clientY: y1 }] });
          el.dispatchEvent(move);
          el.dispatchEvent(new Event('touchend', { bubbles: true }));
          return move.defaultPrevented;
        };
        el.scrollTop = 0;
        const atTopDown = drag(100, 140); // pulling down at top -> blocked
        const atTopUp = drag(100, 60);    // pulling up at top -> allowed
        el.scrollTop = 180;
        const midDown = drag(100, 140);
        const midUp = drag(100, 60);
        el.scrollTop = el.scrollHeight - el.clientHeight;
        const atBottomUp = drag(100, 60);   // pulling up at bottom -> blocked
        const atBottomDown = drag(100, 140); // pulling down at bottom -> allowed
        el.scrollTop = 180;
        return { scrollTop: Math.round(el.scrollTop), atTopDown, atTopUp, midDown, midUp, atBottomUp, atBottomDown };
      });
      expect(boundaryTouch).toEqual({
        scrollTop: 180,
        atTopDown: true,
        atTopUp: false,
        midDown: false,
        midUp: false,
        atBottomUp: true,
        atBottomDown: false,
      });

      // Touchmove guard blocks drags on non-scrollable dialog header and allows drags inside inner scroller.
      const touchPrevented = await page.evaluate(() => {
        const fire = sel => {
          const ev = new Event('touchmove', { bubbles: true, cancelable: true });
          document.querySelector(`[data-testid="${sel}"]`).dispatchEvent(ev);
          return ev.defaultPrevented;
        };
        return { header: fire('dlg-header'), inner: fire('dlg-scroll') };
      });
      expect(touchPrevented).toEqual({ header: true, inner: false });

      // Escape dismisses dialog, clears clip, and unlocks document at scrollY=600.
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => !document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: false, overflowY: 'visible', scrollY: 600 });
      expect(await page.evaluate(() => document.querySelectorAll('[data-exact-scroll-clip]').length)).toBe(0);

      // 2. Modal sheet route (`navigationPresentation="modal"`): covered route becomes inert, locking document at scrollY=600.
      await page.click('[data-testid="open-sheet"]');
      await page.waitForFunction(() => location.pathname === '/sheet' && document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: true, overflowY: 'hidden', scrollY: 600 });

      const sheetScrollTop = await page.evaluate(() => {
        const el = document.querySelector('[data-testid="sheet-scroll"]');
        el.scrollTop = 210;
        return Math.round(el.scrollTop);
      });
      expect(sheetScrollTop).toBe(210);
      expect(Math.round(await page.evaluate(() => window.scrollY))).toBe(600);

      await page.click('[data-testid="close-sheet"]');
      await page.waitForFunction(() => location.pathname === '/' && !document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: false, overflowY: 'visible', scrollY: 600 });

      // 3. Custom `inert` drawer overlay: locks and clips the covered inert wrapper while keeping sticky header and scrollY intact.
      await page.click('[data-testid="open-drawer"]');
      await page.waitForFunction(() => document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: true, overflowY: 'hidden', scrollY: 600 });
      const drawerCheck = await page.evaluate(() => {
        const wrap = document.querySelector('[data-testid="page-wrap"]');
        const stickyBtn = document.querySelector('[data-testid="open-dialog"]');
        const drawer = document.querySelector('[data-testid="drawer"]');
        return {
          wrapClipped: wrap.hasAttribute('data-exact-scroll-clip'),
          drawerClipped: drawer.hasAttribute('data-exact-scroll-clip'),
          stickyTop: Math.round(stickyBtn.closest('[style*="sticky"], [class]')?.getBoundingClientRect().top ?? -1),
        };
      });
      expect(drawerCheck.wrapClipped).toBe(true);
      expect(drawerCheck.drawerClipped).toBe(false);
      expect(drawerCheck.stickyTop).toBe(0);

      await page.click('[data-testid="close-drawer"]');
      await page.waitForFunction(() => !document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
      expect(await lockState()).toEqual({ locked: false, overflowY: 'visible', scrollY: 600 });
      expect(await page.evaluate(() => document.querySelectorAll('[data-exact-scroll-clip]').length)).toBe(0);

      // Document scrolling still works after unlock.
      await page.evaluate(() => new Promise(done => {
        window.addEventListener('scrollend', () => setTimeout(done, 0), { once: true });
        window.scrollTo(0, 820);
      }));
      expect(Math.round(await page.evaluate(() => window.scrollY))).toBe(820);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// #2647: a commit asks whether the realm scrolls a window without reading how far it has scrolled, which would
// bring style and layout up to date with the commit's writes in its own task.
chromeTest('a commit on a scroll document page reads no window scroll offset', async () => {
  await renderedPages(`routes nav
  home "/" render=build activate=idle

component App
  state n = 0
  action bump
    n = n + 1
  view
    scroll document=true flex=1 min-height=0 testId="page"
      button "Bump" press=bump testId="bump"
      text \`\${n}\` testId="count"
`, async (_, html, dist) => {
    const server = await serve(dist), browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      await page.waitForFunction(() => !!globalThis.exact?.ready, null, { timeout: 10000 });
      await page.evaluate(() => {
        globalThis.scrollReads = 0;
        for (const name of ['scrollX', 'scrollY', 'pageXOffset', 'pageYOffset']) {
          const own = Object.getOwnPropertyDescriptor(window, name);
          Object.defineProperty(window, name, { ...own, get() { scrollReads++; return own.get.call(this); } });
        }
      });
      for (let n = 1; n <= 4; n++) {
        await page.click('[data-testid="bump"]');
        await page.waitForFunction(n => document.querySelector('[data-testid="count"]').textContent === String(n), n, { timeout: 5000 });
      }
      expect(await page.evaluate(() => [document.documentElement.getAttribute('data-scrolldocument'), scrollReads])).toEqual(['', 0]);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// A plan with no route and no navigation root links page scrolling for its `scroll document` alone (emit.rs).
chromeTest('a page with no routes marks its scroll document and follows a bound document=', async () => {
  await renderedPages(`component App
  state on = true
  action toggle
    on = not on
  view
    column height="100%"
      button "Toggle" press=toggle testId="toggle"
      scroll document=on flex=1 min-height=0 testId="page"
        column height=3000
`, async (_, _html, dist) => {
    const server = await serve(dist), browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      const marked = on => page.waitForFunction(on => globalThis.exact?.ready === true && document.documentElement.hasAttribute('data-scrolldocument') === on, on, { timeout: 10000 });
      await marked(true);
      await page.click('[data-testid="toggle"]');
      await marked(false);
      await page.click('[data-testid="toggle"]');
      await marked(true);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// #2785 item 6: `scrollBy(x, y)` scrolls the document viewport, clamps at both ends,
// accepts zero travel with no refusal, and leaves scrollable children put.
chromeTest('scrollBy(x, y) scrolls the document, clamps, and leaves inner scrollers put', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
    short "/short" render=build activate=idle

component App
  action down
    scrollBy(0, 200)
  action toEnd
    scrollBy(0, 99999)
  action toStart
    scrollBy(0, -99999)
  action childDown
    scrollBy("child", 0, 80)
  action openShort
    nav = push(nav, path("short"))
  action back
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav).slice(-1) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\`
            button "Down" press=down testId="down"
            button "End" press=toEnd testId="end"
            button "Start" press=toStart testId="start"
            button "Child" press=childDown testId="child-down"
            button "Short" press=openShort testId="open-short"
            scroll id="child" testId="child" height=100
              column height=500
                text "inner"
            column height=2000
              text "spacer"
        if e.name == "short"
          column navigationKey=\`\${e.id}\`
            button "Down" press=down testId="short-down"
            button "Back" press=back testId="short-back"
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist), browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
      const settle = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      const scroll = () => page.evaluate(() => ({
        y: Math.round(window.scrollY),
        max: Math.round(document.scrollingElement.scrollHeight - document.scrollingElement.clientHeight),
        child: Math.round(document.getElementById('child')?.scrollTop ?? -1),
      }));

      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

      // 1. Page moves by the amount while a scrollable child's offset stays put; 3-arg moves child only.
      await page.getByTestId('child-down').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toMatchObject({ y: 0, child: 80 });
      await page.getByTestId('down').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toMatchObject({ y: 200, child: 80 });

      // 2. Clamped at both ends.
      await page.getByTestId('end').evaluate(button => button.click());
      await settle();
      const atEnd = await scroll();
      expect(atEnd.y).toBe(atEnd.max);
      expect(atEnd.max).toBeGreaterThan(1000);
      await page.getByTestId('start').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toMatchObject({ y: 0, child: 80 });

      // 3. Zero travel moves zero with no refusal.
      await page.click('[data-testid="open-short"]');
      await page.waitForFunction(() => location.pathname === '/short', null, { timeout: 5000 });
      await settle();
      const beforeJournal = await page.evaluate(() => globalThis.exact.journal.length);
      await page.click('[data-testid="short-down"]');
      await settle();
      expect(await page.evaluate(n => [Math.round(window.scrollY), globalThis.exact.journal.slice(n).filter(l => l.includes('refused'))], beforeJournal)).toEqual([0, []]);
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

chromeTest('a followed scroll document follows sibling growth and yields to scrollBy(x, y)', async () => {
  const source = `routes nav
  home "/" render=build activate=idle

component App
  state siblingTaller = false
  action growMore
    siblingTaller = true
  action scrollUp
    scrollBy(0, -200)
  action toEnd
    scrollBy(0, 99999)
  view
    column
      scroll document height=100 scrollFollowEnd=true testId="feed"
        column height=1210
          text "feed"
      box testId="sibling" height=(siblingTaller ? 440 : 0)
      button "More" testId="more" position="fixed" top=0 left=0 press=growMore
      button "Up" testId="up" position="fixed" top=0 left=80 press=scrollUp
      button "End" testId="end" position="fixed" top=0 left=160 press=toEnd
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist), browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
      const settle = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      const scroll = () => page.evaluate(() => ({
        y: Math.round(window.scrollY),
        max: Math.round(document.scrollingElement.scrollHeight - document.scrollingElement.clientHeight),
      }));

      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await settle();
      expect(await scroll()).toEqual({ y: 610, max: 610 });

      // Sibling outside the marked scroller grows asynchronously (no commit): ResizeObserver keeps the page at its end.
      await page.evaluate(() => { document.querySelector('[data-testid="sibling"]').style.height = '240px'; });
      await settle();
      expect(await scroll()).toEqual({ y: 850, max: 850 });

      // scrollBy(0, -200) yields the followed document so later sibling growth stays put.
      await page.getByTestId('up').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toEqual({ y: 650, max: 850 });
      await page.getByTestId('more').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toEqual({ y: 650, max: 1050 });

      // scrollBy(0, 99999) returns to the end so further sibling growth is followed again.
      await page.getByTestId('end').evaluate(button => button.click());
      await settle();
      expect(await scroll()).toEqual({ y: 1050, max: 1050 });
      await page.evaluate(() => { document.querySelector('[data-testid="sibling"]').style.height = '640px'; });
      await settle();
      expect(await scroll()).toEqual({ y: 1250, max: 1250 });
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);

// QUEUE.md: a content-box route padded for a fixed bar must count its vertical padding and borders once
// while the document scrolls, rather than adding them on top of `min-height: 100%`.
chromeTest('a padded content-box route counts its padding and border once while the document scrolls', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
    tall "/tall" render=build activate=idle
    boxed "/boxed" render=build activate=idle

component App
  state pageMode = true

  action openTall
    nav = push(nav, path("tall"))

  action openBoxed
    nav = push(nav, path("boxed"))

  action toggleMode
    pageMode = not pageMode

  action follow(url: string)
    nav = go(nav, url)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="home-route" position="absolute" inset=0 padding-top=57 padding-bottom=13 border-top="3px solid #000" min-height=120 display="flex" flex-direction="column"
            scroll document=pageMode flex=1 min-height=0 testId="home-scroll"
              button "Tall" press=openTall testId="open-tall"
              button "Boxed" press=openBoxed testId="open-boxed"
              button "Toggle" press=toggleMode testId="toggle"
              column height=120
        if e.name == "tall"
          column navigationKey=\`\${e.id}\` testId="tall-route" position="absolute" inset=0 padding-top=57 display="flex" flex-direction="column"
            scroll document flex=1 min-height=0 testId="tall-scroll"
              column height=1200
        if e.name == "boxed"
          column navigationKey=\`\${e.id}\` testId="boxed-route" position="absolute" inset=0 box-sizing="border-box" padding-top=57 display="flex" flex-direction="column"
            scroll document flex=1 min-height=0 testId="boxed-scroll"
              column height=120
`;
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist), browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 600 } });
      const metrics = () => page.evaluate(() => {
        const home = document.querySelector('[data-testid="home-route"]');
        return {
          scrollH: Math.round(document.scrollingElement.scrollHeight),
          clientH: Math.round(document.scrollingElement.clientHeight),
          homeMin: home?.style.getPropertyValue('min-height') ?? null,
          homeComputedMin: home ? getComputedStyle(home).minHeight : null,
          boxedMin: document.querySelector('[data-testid="boxed-route"]')?.style.getPropertyValue('min-height') ?? null,
        };
      });
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await metrics()).toMatchObject({ scrollH: 600, clientH: 600, homeMin: 'calc(100% - 73px)' });

      // Toggling document=false removes the frame adjustment and restores the authored min-height.
      await page.click('[data-testid="toggle"]');
      await page.waitForFunction(() => !document.documentElement.hasAttribute('data-scrolldocument'), null, { timeout: 5000 });
      expect(await metrics()).toMatchObject({ homeMin: '', homeComputedMin: '120px' });
      await page.click('[data-testid="toggle"]');
      await page.waitForFunction(() => document.documentElement.hasAttribute('data-scrolldocument'), null, { timeout: 5000 });
      expect(await metrics()).toMatchObject({ scrollH: 600, clientH: 600, homeMin: 'calc(100% - 73px)' });

      // A tall content-box route still expands past the viewport (padding + content).
      await page.click('[data-testid="open-tall"]');
      await page.waitForFunction(() => location.pathname === '/tall', null, { timeout: 5000 });
      expect((await metrics()).scrollH).toBe(1257);

      // A border-box route leaves inline min-height untouched and has 0 overflow.
      await page.goBack();
      await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
      await page.click('[data-testid="open-boxed"]');
      await page.waitForFunction(() => location.pathname === '/boxed', null, { timeout: 5000 });
      expect(await metrics()).toMatchObject({ scrollH: 600, clientH: 600, boxedMin: '' });
    } finally {
      await browser.close();
      await server.stop();
    }
  }, {}, {}, 'js');
}, 120000);
