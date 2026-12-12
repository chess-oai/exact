// End-to-end Chromium tests for literal popover block `anchor()` insets
// (LLP 1021 D2, #3150): reader card placement, flip-block, margins, scroll,
// resize, hidden/clipped/transformed sources, bound popover, bound-value
// runtime refusal, route-inactive vs authored-inert dismissal, and browser
// support warning. Build exact-web-js before running on a cold checkout.
import { expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
mkdirSync(join(import.meta.dir, '../../../target'), { recursive: true });

const root = fileURLToPath(new URL('../../..', import.meta.url));
const engine = await engineTests(['chromium']);

// [name, sourceY, cardAttrs, sourceAttrs, scrollY, viewportH, openRect, afterRect]
const { cases: CASES } = JSON.parse(
  readFileSync(new URL('./fixtures/popover-anchor-inset.json', import.meta.url), 'utf8'),
);

engine.chromium('literal block anchor() insets place and flip reader cards in Chromium', async () => {
  const app = mkdtempSync(join(root, 'target', 'exact-anchor-inset-'));
  const dist = join(app, 'dist');
  const source = `routes nav
  home "/"
    next "/next"
    settings "/settings"

fn edge(): string = "ANCHOR(bottom)"

component App
  state picked = ""
  state sourceInert = false
  state enabled = false
  state sourceDisplay = "block"
  state dynTop = "12px"
  action define(word: string)
    picked = word
    showPopover("reader-card", source=\`w-\${word}\`)
  action makeInert
    sourceInert = true
  action poisonTop
    dynTop = "\\\\61 nchor(top)"
  action back
    nav = back(nav)
  action next
    nav = go(nav, "/next")
  action settings
    nav = go(nav, "/settings")
  action enable
    enabled = true
    showPopover("enabled-card", source="routed-source")
  action openRouted
    showPopover("routed-card", source="routed-source")
  action openNextSource
    showPopover("routed-card", source="next-source")
  action openPlain
    showPopover("plain-pop", source="plain-source")
  action openImplied
    showPopover("implied-card", source="routed-source")
  action openHostReset(card: string)
    showPopover(card, source="fixed-word")
  action conceal
    sourceDisplay = "none"
  action open(n: string)
    showPopover(\`card-\${n}\`, source=\`source-\${n}\`)
  view
    main height="100%" navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationPresentation=(e.name == "settings" ? "popover" : "") navigationPopoverAnchor="pop-anchor" testId=e.name
          if e.name == "home"
            box id="pop-anchor" position="fixed" top=20 left=20 width=40 height=20
            box visibility="hidden" inert=sourceInert
              box id="routed-source" position="fixed" top=80 left=30 width=40 height=20 visibility="visible" display=sourceDisplay
            box id="plain-source" position="fixed" top=120 left=30 width=40 height=20 visibility=(sourceInert ? "hidden" : "visible")
          if e.name == "next"
            box id="next-source" position="fixed" top=120 left=30 width=40 height=20
          if e.name == "settings"
            text "Settings"
      text position="fixed" top=540 left=24 width=300 font-size=20 line-height=2
        for w, n in ["Slowing", "down", "can"] key=w
          if n > 0
            text " "
          text w id=\`w-\${w}\` testId=\`w-\${w}\` press=define(w)
      column id="reader-card" testId="reader-card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" height=80 padding=16 background-color="#ccddee"
        text picked testId="reader-picked"
      box id="computed-fn" position="fixed" top=edge()
      box id="computed-state" position="fixed" top=dynTop
      for value in ["8px", "anchor(bottom)"] key=value
        box testId=value position="fixed" top=value
      box id="comment" position="fixed" top="calc(1px /* anchor(top) */ + 2px)"
      button "Make inert" testId="make-inert" position="absolute" press=makeInert
      button "Poison" testId="poison" position="absolute" press=poisonTop
      button "Enable" testId="enable" position="absolute" press=enable
      button "Open routed" testId="open-routed" position="absolute" press=openRouted
      button "Open next source" testId="open-next-source" position="absolute" press=openNextSource
      button "Open plain" testId="open-plain" position="absolute" press=openPlain
      button "Open implied" testId="open-implied" position="absolute" press=openImplied
      button "Open btn" testId="open-btn-card" position="absolute" press=openHostReset("btn-card")
      button "Open styled btn" testId="open-styled-btn-card" position="absolute" press=openHostReset("styled-btn-card")
      button "Open slop" testId="open-slop-card" position="absolute" press=openHostReset("slop-card")
      button "Open input" testId="open-input-card" position="absolute" press=openHostReset("input-card")
      button "Conceal source" testId="conceal" position="absolute" press=conceal
      button "Next" testId="next-route" position="absolute" press=next
      button "Settings" testId="settings-route" position="absolute" press=settings
      button "Back" testId="back-route" position="absolute" press=back
      column id="enabled-card" popover=(enabled ? some("manual") : none) left=14 right=14 top="anchor(bottom)" height=60
      column id="routed-card" popover="manual" left=14 right=14 top="anchor(bottom)" height=60
      column id="plain-pop" popover="manual" width=80 height=40
      column id="implied-card" popover="manual" left=14 right=14 top="anchor(bottom)" height=60 backdrop-filter="blur(8px)"
        box position="absolute" top=4 right=4 width=10 height=10
      box id="fixed-word" position="fixed" top=540 left=24 width=60 height=20
      button "Card" id="btn-card" popover="auto" appearance="none" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" height=80 padding=0 border-width=0
      button "Card" id="styled-btn-card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" height=80 padding=0 border-width=0
      column id="slop-card" popover="auto" -exact-hit-slop=8 left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" height=80 padding=0 border-width=0
      input id="input-card" aria-label="Card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" height=80 padding=0 border-width=0
      box height=2000
      scroll testId="page" position="absolute" inset=0
        box height=1200
${CASES.map(([, y, attrs, sourceStyle], n) => `        box position="absolute" left=100 top=${y} width=40 height=20 ${sourceStyle}
          box id="source-${n}" width=40 height=20
        button "Open" testId="open-${n}" position="absolute" press=open("${n}")
        column id="card-${n}" popover="manual" padding=0 border-width=0 ${attrs}
`).join('')}`;
  let server;
  try {
    writeFileSync(join(app, 'app.contract'), source);
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      name: 'Anchor insets',
      app: { id: 'com.example.anchor-insets', name: 'Anchor insets' },
      host: { web: {} },
    }));
    const build = Bun.spawn(
      [process.execPath, 'host/web-js/build.mjs', 'anchor-insets', '--out', dist, '--render', 'none'],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, stderr: 'pipe', stdout: 'pipe' },
    );
    const [code, stdout, stderr] = await Promise.all([build.exited, build.stdout.text(), build.stderr.text()]);
    expect(code, stdout + stderr).toBe(0);
    server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      fetch(request) {
        const { pathname } = new URL(request.url);
        return new Response(Bun.file(join(dist, pathname === '/' ? 'index.html' : pathname)));
      },
    });
    const browser = await suiteBrowser('chromium');
    const context = await browser.newContext({ viewport: { width: 400, height: 600 } });
    const page = await context.newPage();
    const supportedWarnings = [];
    page.on('console', msg => {
      if (msg.type() === 'warning' && msg.text().includes('popover-anchor-inset')) supportedWarnings.push(msg.text());
    });
    try {
      await page.goto(server.url.href);

      // 1. Bound runtime refusals + valid CSS comment calc().
      await page.getByTestId('poison').evaluate(el => el.click());
      const bound = await page.evaluate(() => ({
        refused: [
          document.getElementById('computed-fn'),
          document.querySelector('[data-testid="anchor(bottom)"]'),
          document.getElementById('computed-state'),
        ].map(el => el.style.top),
        admitted: document.getElementById('comment').getBoundingClientRect().y,
        journal: window.exact.journal.filter(line => line.includes('popover-anchor-inset: anchor() requires a literal inset')).length,
      }));
      expect(bound).toEqual({ refused: ['unset', 'unset', 'unset'], admitted: 3, journal: 3 });

      // 2. Issue #3150 reader card: spans screen width (372 px), flips above a word near the bottom.
      await page.getByTestId('w-Slowing').evaluate(el => el.click());
      const reader = await page.evaluate(async () => {
        await new Promise(requestAnimationFrame);
        const w = document.getElementById('w-Slowing').getBoundingClientRect();
        const c = document.getElementById('reader-card').getBoundingClientRect();
        return {
          text: document.querySelector('[data-testid="reader-picked"]').textContent,
          cardX: c.x,
          cardWidth: c.width,
          cardHeight: c.height,
          aboveWord: Math.abs(c.bottom - w.top) < 1,
        };
      });
      expect(reader).toEqual({ text: 'Slowing', cardX: 14, cardWidth: 372, cardHeight: 112, aboveWord: true });
      await page.locator('#reader-card').evaluate(el => el.hidePopover());

      // 3. Placement table: margins, scroll, resize, clip-path, hidden, subpixel, align-self, overflow alignment, aspect-ratio.
      for (const [i, [name, , , , scroll, height, first, last]] of CASES.entries()) {
        await page.setViewportSize({ width: 400, height: 600 });
        const scroller = page.getByTestId('page');
        await scroller.evaluate(el => { el.scrollTop = 0; });
        await page.getByTestId(`open-${i}`).evaluate(el => el.click());
        const card = page.locator(`#card-${i}:popover-open`);
        const rect = () => card.evaluate(async el => {
          await new Promise(requestAnimationFrame);
          const { x, y, width, height } = el.getBoundingClientRect();
          return [x, y, width, height];
        });
        expect(await rect(), `${name} at open`).toEqual(first);
        if (scroll) {
          await scroller.evaluate(async (el, y) => {
            el.scrollTop = y;
            await new Promise(requestAnimationFrame);
          }, scroll);
        }
        if (height !== 600) await page.setViewportSize({ width: 400, height });
        expect(await rect(), `${name} after placement`).toEqual(last);
        await card.evaluate(el => el.hidePopover());
      }

      // 4. Bound popover and implied position (`backdrop-filter` + absolute child).
      await page.setViewportSize({ width: 400, height: 600 });
      await page.getByTestId('enable').evaluate(el => el.click());
      const enabledY = await page.locator('#enabled-card').evaluate(el => el.getBoundingClientRect().y);
      await page.locator('#enabled-card').evaluate(el => el.hidePopover());
      await page.getByTestId('open-implied').evaluate(el => el.click());
      const implied = await page.locator('#implied-card').evaluate(el => {
        const r = el.getBoundingClientRect();
        return [getComputedStyle(el).position, r.x, r.y, r.width];
      });
      await page.locator('#implied-card').evaluate(el => el.hidePopover());

      // 4b. Open anchor-inset popovers keep fixed positioning across document scroll
      // even on elements whose host reset or hit-slop rule writes `position`.
      const hostResets = {};
      for (const id of ['btn-card', 'styled-btn-card', 'slop-card', 'input-card']) {
        await page.evaluate(() => window.scrollTo(0, 0));
        await page.getByTestId(`open-${id}`).evaluate(el => el.click());
        const atZero = await page.locator(`#${id}:popover-open`).evaluate(async el => {
          await new Promise(requestAnimationFrame);
          const r = el.getBoundingClientRect();
          return [getComputedStyle(el).position, Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)];
        });
        await page.locator(`#${id}`).evaluate(el => el.hidePopover());
        const scrolledY = await page.evaluate(() => {
          window.scrollTo(0, 800);
          return Math.round(window.scrollY);
        });
        await page.getByTestId(`open-${id}`).evaluate(el => el.click());
        const afterScroll = await page.locator(`#${id}:popover-open`).evaluate(async el => {
          await new Promise(requestAnimationFrame);
          const r = el.getBoundingClientRect();
          return [getComputedStyle(el).position, Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)];
        });
        await page.locator(`#${id}`).evaluate(el => el.hidePopover());
        hostResets[id] = { scrolledY, atZero, afterScroll };
      }
      await page.evaluate(() => window.scrollTo(0, 0));
      expect(hostResets).toEqual({
        'btn-card': { scrolledY: 800, atZero: ['fixed', 14, 460, 372, 80], afterScroll: ['fixed', 14, 460, 372, 80] },
        'styled-btn-card': { scrolledY: 800, atZero: ['fixed', 14, 460, 372, 80], afterScroll: ['fixed', 14, 460, 372, 80] },
        'slop-card': { scrolledY: 800, atZero: ['fixed', 14, 460, 372, 80], afterScroll: ['fixed', 14, 460, 372, 80] },
        'input-card': { scrolledY: 800, atZero: ['fixed', 14, 460, 372, 80], afterScroll: ['fixed', 14, 460, 372, 80] },
      });

      // 5. Dismissal differential: anchor-inset card stays open across hidden parent,
      // authored inert, and display:none source, closes on route switch; ordinary popover
      // still closes when its source hides.
      await page.getByTestId('open-plain').evaluate(el => el.click());
      await page.getByTestId('open-routed').evaluate(el => el.click());
      const staysOpen = selector => page.locator(selector).evaluate(async el => {
        await new Promise(requestAnimationFrame);
        await new Promise(requestAnimationFrame);
        return el.matches(':popover-open');
      });
      const openUnderHiddenParent = await staysOpen('#routed-card');
      await page.getByTestId('make-inert').evaluate(el => el.click());
      const openUnderInertParent = await staysOpen('#routed-card');
      const plainClosedWhenSourceHidden = !(await staysOpen('#plain-pop'));
      await page.getByTestId('settings-route').evaluate(el => el.click());
      await page.waitForFunction(() => document.querySelector('[data-testid="settings"][data-exact-route-popover]:popover-open'));
      const homeInteractiveUnderPopoverRoute = await page.evaluate(() => !document.querySelector('[data-testid="home"]').inert);
      const openAfterPopoverRoute = await staysOpen('#routed-card');
      await page.getByTestId('back-route').evaluate(el => el.click());
      await page.waitForFunction(() => !document.querySelector('[data-testid="settings"]'));
      await page.getByTestId('open-routed').evaluate(el => el.click());
      const openAfterPopoverBack = await staysOpen('#routed-card');
      await page.getByTestId('conceal').evaluate(el => el.click());
      const openWithoutSourceBox = await staysOpen('#routed-card');
      const topWithoutSourceBox = await page.locator('#routed-card').evaluate(el => el.getBoundingClientRect().y);
      await page.getByTestId('next-route').evaluate(el => el.click());
      await page.waitForFunction(() => document.querySelector('[data-testid="home"][inert]'));
      const openAfterNavigation = await staysOpen('#routed-card');
      await page.getByTestId('open-next-source').evaluate(el => el.click());
      const openOnNext = await staysOpen('#routed-card');
      await page.getByTestId('back-route').evaluate(el => el.click());
      await page.waitForFunction(() => !document.getElementById('next-source'));
      const openAfterSourceRemoved = await staysOpen('#routed-card');

      // 6. Browser support warnings (simulated missing `position-anchor: auto` and ignored `{ source }`).
      await page.addInitScript(() => {
        const supported = CSS.supports.bind(CSS);
        if (location.search === '?no-auto') {
          CSS.supports = (...args) => args.join(':') !== 'position-anchor:auto' && supported(...args);
        } else {
          const show = HTMLElement.prototype.showPopover;
          HTMLElement.prototype.showPopover = function () { return show.call(this); };
        }
        window.anchorWarnings = [];
        console.warn = msg => window.anchorWarnings.push(msg);
      });
      const warnings = [];
      for (const query of ['no-auto', 'no-implicit-source']) {
        await page.goto(new URL(`?${query}`, server.url).href);
        await page.getByTestId('open-0').evaluate(el => el.click());
        warnings.push(await page.evaluate(() => window.anchorWarnings.filter(msg => msg.includes('popover-anchor-inset')).length));
      }
      expect({
        enabledY,
        implied,
        openUnderHiddenParent,
        openUnderInertParent,
        plainClosedWhenSourceHidden,
        homeInteractiveUnderPopoverRoute,
        openAfterPopoverRoute,
        openAfterPopoverBack,
        openWithoutSourceBox,
        topWithoutSourceBox,
        openAfterNavigation,
        openOnNext,
        openAfterSourceRemoved,
        warnings,
      }).toEqual({
        enabledY: 100,
        implied: ['fixed', 14, 100, 372],
        openUnderHiddenParent: true,
        openUnderInertParent: true,
        plainClosedWhenSourceHidden: true,
        homeInteractiveUnderPopoverRoute: true,
        openAfterPopoverRoute: false,
        openAfterPopoverBack: true,
        openWithoutSourceBox: true,
        topWithoutSourceBox: 0,
        openAfterNavigation: false,
        openOnNext: true,
        openAfterSourceRemoved: false,
        warnings: [1, 1],
      });
      expect(supportedWarnings).toEqual([]);
    } finally {
      await context.close();
    }
  } finally {
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 180000);
