// On the web a link adds a history entry, as a browser's does, also to a page the app holds beneath: `go` outside a
// traversal follows (`follow_`) without popping, while Back and Forward restore their entry's visit by id (LLP 1038 D7,
// LLP 1115.000 D4.3) and `back(nav)` still pops. The top's own location takes a new fragment in place, and another
// tab's top is selected.
import { expect, test } from 'bun:test';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable } from '../../scripts/coverage.mjs';
import { renderedPages } from './rendered-pages.mjs';

const SOURCE = `routes nav
  tab home "/"
    learn "/learn"
    a "/learn/a"
    b "/learn/b"
  tab more "/more"

component Links
  action follow(url: string)
    nav = go(nav, url)
  action pop
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      text nav.tab testId="tab"
      text \`\${depth(nav)}\` testId="depth"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.name}\`
          header
            h1
              text e.name
            if depth(nav) > 1
              button "Back" id="back" press=pop testId=\`back-\${e.id}\`
          for to in ["/", "/learn", "/learn/a", "/learn/b", "/more", "#notes"] key=to
            link href=to testId=\`link \${to}\`
              text to
          column height=1200
          text "Notes" id="notes"
      button "Pop" position="fixed" top=0 right=0 press=pop testId="pop"
`;

const NAME_KEYED_SOURCE = `routes nav
  tab home "/"
    a "/a"
    b "/b"

component NameKeyed
  state showLocal = false
  state lastBack = -1
  action follow(url: string)
    nav = go(nav, url)
  action popFrom(id: number)
    lastBack = id
    nav = back(nav)
  action toggleLocal
    showLocal = not showLocal
  view
    main navigationKey=(showLocal ? "local" : top(nav).name) navigationBack="back" navigate=follow testId="nav-root" width="100%" height="100%"
      text \`\${depth(nav)}\` testId="depth"
      text \`\${lastBack}\` testId="last-back"
      for e in stack(nav) key=e.id
        column navigationKey=e.name position="absolute" inset=0 background-color="#fff" testId=\`visit-\${e.id}\`
          header
            h1
              text \`\${e.name}-\${e.id}\`
            if depth(nav) > 1
              button "Back" id="back" press=popFrom(e.id) testId=\`back-\${e.id}\`
          for to in ["/", "/a", "/b"] key=to
            link href=to testId=\`link-\${e.id}-\${to}\`
              text to
      if showLocal
        column navigationKey="local" position="absolute" inset=0 background-color="#fff" testId="local-screen"
          header
            h1
              text "Local"
          button "Close local" press=toggleLocal testId="close-local"
      button "Toggle local" position="fixed" top=0 right=0 press=toggleLocal testId="toggle-local"
`;

const CROSS_TAB_RELOAD_SOURCE = `routes nav
  tab home "/"
    a "/a"
    b "/b"
    c "/c"
  tab more "/more"

component CrossTab
  state refuse = false
  state backPresses = 0
  state navigateCalls = 0
  action follow(url: string)
    navigateCalls = navigateCalls + 1
    if not refuse
      nav = go(nav, url)
  action pushTo(url: string)
    nav = push(nav, url)
  action replaceTo(url: string)
    nav = replace(nav, url)
  action pickTab(name: string)
    nav = select(nav, name)
  action moreB
    nav = push(select(nav, "more"), "/b")
  action homeReplaceC
    nav = replace(select(nav, "home"), "/c")
  action popBack
    backPresses = backPresses + 1
    nav = back(nav)
  action popTwice
    nav = back(back(nav))
  action armRefuse
    refuse = true
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      text nav.tab testId="tab"
      text \`\${backPresses}\` testId="back-presses"
      text \`\${navigateCalls}\` testId="navigate-calls"
      row position="fixed" top=0 right=0 z-index=10 gap=4
        button "More" press=pickTab("more") testId="tab-more"
        button "Home" press=pickTab("home") testId="tab-home"
        button "Push A" press=pushTo("/a") testId="push-a"
        button "Push B" press=pushTo("/b") testId="push-b"
        button "Push C" press=pushTo("/c") testId="push-c"
        button "Replace B" press=replaceTo("/b") testId="replace-b"
        button "More B" press=moreB testId="more-b"
        button "Home C" press=homeReplaceC testId="home-c"
        button "Pop" press=popBack testId="pop"
        button "Pop 2" press=popTwice testId="pop-twice"
        link href="/c" testId="link-c"
          text "/c"
        button "Arm refuse" press=armRefuse testId="arm-refuse"
      row role="tablist"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=\`panel-\${t.name}\` press=pickTab(t.name)
            text t.name
      for t in nav.tabs key=t.name
        column role="tabpanel" id=\`panel-\${t.name}\`
          for e in t.stack key=e.id
            column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
              header
                h1
                  text \`\${t.name}-\${e.name}\`
                if t.stack.length > 1
                  button "Back" id="back" press=popBack testId=\`back-\${e.id}\`
`;

const serveDist = (dist, base = '/') => Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  async fetch(req) {
    let path = new URL(req.url).pathname;
    if (base !== '/' && path.startsWith(base)) path = '/' + path.slice(base.length);
    const file = Bun.file(resolve(dist, path.includes('.') ? path.slice(1) : 'index.html'));
    return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
  },
});

async function runReloadJumpCheck(dist, base) {
  const server = serveDist(dist, base);
  const full = p => base === '/' ? p : base.slice(0, -1) + p;
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const state = () => page.evaluate(() => [
          location.pathname,
          Number(document.querySelector('[data-testid=depth]')?.textContent),
          history.length,
          history.state?.id ?? null,
        ]);
        const clickLink = async (href, wantPath) => {
          await page.evaluate(href => {
            const routes = [...document.querySelectorAll('[data-testid^="route-"]')];
            routes.at(-1).querySelector(`[data-testid="link ${href}"]`).click();
          }, href);
          await page.waitForFunction(w => location.pathname === w, wantPath, { timeout: 5000 });
        };

        await page.goto(new URL(full('/'), server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // / -> /learn -> /learn/a -> /learn -> /learn/b
        for (const to of ['/learn', '/learn/a', '/learn', '/learn/b']) {
          await clickLink(to, full(to));
        }
        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        const lenAfterReload = (await state())[2];
        expect([engine, base, (await state()).slice(0, 2)]).toEqual([engine, base, [full('/learn/b'), 5]]);

        // Jump 3 entries back to the first /learn (depth 2, not the second /learn at depth 4).
        await page.evaluate(() => history.go(-3));
        await page.waitForFunction(w => location.pathname === w && Number(document.querySelector('[data-testid=depth]')?.textContent) === 2, full('/learn'), { timeout: 5000 });
        expect([engine, base, (await state()).slice(0, 3)]).toEqual([engine, base, [full('/learn'), 2, lenAfterReload]]);

        // App's own back(nav) must land on Home (/) and keep Forward intact (same history.length).
        await page.click('[data-testid="pop"]');
        await page.waitForFunction(w => location.pathname === w && Number(document.querySelector('[data-testid=depth]')?.textContent) === 1, full('/'), { timeout: 5000 });
        expect([engine, base, (await state()).slice(0, 3)]).toEqual([engine, base, [full('/'), 1, lenAfterReload]]);

        // Forward steps cleanly through every visit again without truncating history.
        for (const [to, wantDepth] of [
          ['/learn', 2],
          ['/learn/a', 3],
          ['/learn', 4],
          ['/learn/b', 5],
        ]) {
          await page.goForward();
          await page.waitForFunction(([w, d]) => location.pathname === w && Number(document.querySelector('[data-testid=depth]')?.textContent) === d, [full(to), wantDepth], { timeout: 5000 });
          expect([engine, base, (await state()).slice(0, 3)]).toEqual([engine, base, [full(to), wantDepth, lenAfterReload]]);
        }
        expect([engine, base, errors]).toEqual([engine, base, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}

test('a link to a page beneath adds an entry, and Back, Forward and app back step through every one', () => renderedPages(SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const at = () => page.evaluate(() => [
          location.pathname + location.hash,
          document.querySelector('[data-testid=tab]')?.textContent,
          history.state?.exact ?? null,
          history.state?.id ?? null,
        ]);
        const clickLink = async (href, want) => {
          await page.evaluate(href => {
            const routes = [...document.querySelectorAll('[data-testid^="route-"]')];
            const link = routes.at(-1).querySelector(`[data-testid="link ${href}"]`);
            link.click();
          }, href);
          await page.waitForFunction(w => location.pathname + location.hash === w, want, { timeout: 5000 });
        };

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        const ids = [(await at())[3]];

        // Docs-site sequence: Home -> Learn -> page A -> page B -> Learn tab
        for (const to of ['/learn', '/learn/a', '/learn/b', '/learn']) {
          await clickLink(to, to);
          ids.push((await at())[3]);
        }
        // Every link added a fresh visit and history entry, including the second /learn.
        expect([engine, new Set(ids).size, (await at())[2]]).toEqual([engine, 5, 4]);

        // Browser Back steps through every page shown in reverse order, keeping each visit's id.
        for (const [step, wantPath, wantIdx] of [
          [3, '/learn/b', 3],
          [2, '/learn/a', 2],
          [1, '/learn', 1],
          [0, '/', 0],
        ]) {
          await page.goBack();
          await page.waitForFunction(([p, idx]) => location.pathname === p && history.state?.exact === idx, [wantPath, wantIdx], { timeout: 5000 });
          expect([engine, await at()]).toEqual([engine, [wantPath, 'home', wantIdx, ids[step]]]);
        }

        // Browser Forward steps forward through every page again, remounting dropped visits.
        for (const [wantPath, wantIdx] of [
          ['/learn', 1],
          ['/learn/a', 2],
          ['/learn/b', 3],
          ['/learn', 4],
        ]) {
          await page.goForward();
          await page.waitForFunction(([p, idx]) => location.pathname === p && history.state?.exact === idx, [wantPath, wantIdx], { timeout: 5000 });
          expect([engine, (await at()).slice(0, 3)]).toEqual([engine, [wantPath, 'home', wantIdx]]);
        }

        // App's own `back(nav)` still pops and steps the browser back through each entry.
        const lenBeforePop = await page.evaluate(() => history.length);
        await page.click('[data-testid="pop"]');
        await page.waitForFunction(() => location.pathname === '/learn/b' && history.state?.exact === 3, null, { timeout: 5000 });
        expect([engine, await page.evaluate(() => history.length)]).toEqual([engine, lenBeforePop]);

        // Top's own fragment updates in place (same visit id); another tab's top selects that tab.
        const bId = (await at())[3];
        await clickLink('#notes', '/learn/b#notes');
        expect([engine, await at()]).toEqual([engine, ['/learn/b#notes', 'home', 4, bId]]);
        await clickLink('/more', '/more');
        expect([engine, (await at()).slice(0, 3)]).toEqual([engine, ['/more', 'more', 5]]);

        // Reload on a path reached with duplicate visits preserves earlier entries and Back steps through each.
        await page.goBack();
        await page.waitForFunction(() => location.pathname + location.hash === '/learn/b#notes', null, { timeout: 5000 });
        await page.goBack();
        await page.waitForFunction(() => location.pathname + location.hash === '/learn/b', null, { timeout: 5000 });
        await clickLink('/learn', '/learn');
        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        for (const wantPath of ['/learn/b', '/learn/a', '/learn', '/']) {
          await page.goBack();
          await page.waitForFunction(p => location.pathname === p, wantPath, { timeout: 5000 });
        }
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);

test('after reload, jumping back to an earlier duplicate visit selects that visit and app Back keeps Forward at / and /guide/', async () => {
  await renderedPages(SOURCE, async (_, __, dist) => runReloadJumpCheck(dist, '/'));
  await renderedPages(SOURCE, async (_, __, dist) => runReloadJumpCheck(dist, '/guide/'), {}, { host: { web: { base: '/guide/' } } });
}, 180_000);

test('name-keyed retained stack resolves duplicate visits to the active visit and keeps local screen selection', () => renderedPages(NAME_KEYED_SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const activeVisit = () => page.evaluate(() => {
          const nav = document.querySelector('[data-testid=nav-root]');
          const visits = [...document.querySelectorAll('[data-testid^="visit-"]')].map(el => ({
            id: el.getAttribute('data-exact-visit'),
            hidden: el.style.visibility === 'hidden',
            inert: el.inert,
          }));
          return {
            path: location.pathname,
            depth: Number(document.querySelector('[data-testid=depth]')?.textContent),
            rootVisit: nav?.getAttribute('data-exact-visit'),
            rootKey: nav?.getAttribute('navigationKey'),
            visits,
          };
        });

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // Follow / -> /a (visit 1) -> /b (visit 2) -> /a (visit 3).
        await page.click('[data-testid="link-0-/a"]');
        await page.waitForFunction(() => location.pathname === '/a' && Number(document.querySelector('[data-testid=depth]')?.textContent) === 2, null, { timeout: 5000 });
        await page.click('[data-testid="link-1-/b"]');
        await page.waitForFunction(() => location.pathname === '/b' && Number(document.querySelector('[data-testid=depth]')?.textContent) === 3, null, { timeout: 5000 });
        await page.click('[data-testid="link-2-/a"]');
        await page.waitForFunction(() => location.pathname === '/a' && Number(document.querySelector('[data-testid=depth]')?.textContent) === 4, null, { timeout: 5000 });

        // Visit 3 is visible and interactive; earlier visit 1 with the same navigationKey="a" is hidden and inert.
        const atThird = await activeVisit();
        expect([engine, atThird.rootKey, atThird.rootVisit]).toEqual([engine, 'a', '3']);
        expect([engine, atThird.visits]).toEqual([engine, [
          { id: '0', hidden: true, inert: true },
          { id: '1', hidden: true, inert: true },
          { id: '2', hidden: true, inert: true },
          { id: '3', hidden: false, inert: false },
        ]]);

        // Visit 3's app bar Back button (drawn for visit 3's Back control) presses back-3 and pops to visit 2 (/b).
        const backClick = await page.evaluate(() => {
          const btn = document.querySelector('[data-testid="visit-3"] header')?.shadowRoot?.querySelector('button[part="back"]');
          if (!btn || btn.hidden) return false;
          btn.click();
          return true;
        });
        expect([engine, backClick]).toEqual([engine, true]);
        await page.waitForFunction(() => location.pathname === '/b' && Number(document.querySelector('[data-testid=depth]')?.textContent) === 3, null, { timeout: 5000 });
        expect([engine, (await activeVisit()).rootVisit, await page.textContent('[data-testid=last-back]')]).toEqual([engine, '2', '3']);

        // Browser Back from visit 2 goes to visit 1 (/a), pressing back-2 and making visit 1 visible and active.
        await page.goBack();
        await page.waitForFunction(() => location.pathname === '/a' && Number(document.querySelector('[data-testid=depth]')?.textContent) === 2, null, { timeout: 5000 });
        const atFirst = await activeVisit();
        expect([engine, atFirst.rootVisit, await page.textContent('[data-testid=last-back]'), atFirst.visits]).toEqual([engine, '1', '2', [
          { id: '0', hidden: true, inert: true },
          { id: '1', hidden: false, inert: false },
        ]]);

        // Conditional local arm clears data-exact-visit on root and selects the local screen by authored key.
        await page.click('[data-testid="toggle-local"]');
        await page.waitForFunction(() => document.querySelector('[data-testid=local-screen]') && !document.querySelector('[data-testid=local-screen]').inert, null, { timeout: 5000 });
        expect([engine, await page.evaluate(() => [
          document.querySelector('[data-testid=nav-root]')?.getAttribute('data-exact-visit'),
          document.querySelector('[data-testid=local-screen]')?.style.visibility === 'hidden',
          document.querySelector('[data-testid=visit-1]')?.inert,
        ])]).toEqual([engine, [null, false, true]]);
        await page.click('[data-testid="close-local"]');
        await page.waitForFunction(() => document.querySelector('[data-testid=nav-root]')?.getAttribute('data-exact-visit') === '1', null, { timeout: 5000 });
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);

test('after reload, a cross-tab entry with a mismatched recorded tab honors navigate refusal instead of pressing Back', () => renderedPages(CROSS_TAB_RELOAD_SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const read = () => page.evaluate(() => [
          location.pathname,
          document.querySelector('[data-testid=tab]')?.textContent,
          Number(document.querySelector('[data-testid=back-presses]')?.textContent),
          Number(document.querySelector('[data-testid=navigate-calls]')?.textContent),
        ]);

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // Visit /a on More, switch to Home, push /a and /b on Home, then reload at /b.
        await page.click('[data-testid="tab-more"]');
        await page.waitForFunction(() => location.pathname === '/more', null, { timeout: 5000 });
        await page.click('[data-testid="push-a"]');
        await page.waitForFunction(() => location.pathname === '/a', null, { timeout: 5000 });
        await page.click('[data-testid="tab-home"]');
        await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
        await page.click('[data-testid="push-a"]');
        await page.waitForFunction(() => location.pathname === '/a', null, { timeout: 5000 });
        await page.click('[data-testid="push-b"]');
        await page.waitForFunction(() => location.pathname === '/b', null, { timeout: 5000 });

        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        // Replay on reload lands on More because More's top matched /a before /b was pushed;
        // the reloaded browser entry's recorded tab was Home, so Back to the old Home /a must
        // route through navigate (and respect its refusal), never press More's Back control.
        await page.click('[data-testid="arm-refuse"]');
        await page.evaluate(() => history.back());
        await page.waitForFunction(() => Number(document.querySelector('[data-testid=navigate-calls]')?.textContent) === 1 && location.pathname === '/b', null, { timeout: 5000 });
        expect([engine, await read()]).toEqual([engine, ['/b', 'more', 0, 1]]);
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);

test('after reload, in-app back preserves another tab entry instead of overwriting it', () => renderedPages(CROSS_TAB_RELOAD_SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // Home / -> Home /b -> Home /a -> More /more -> More /a -> select Home -> replace top with /b.
        await page.click('[data-testid="push-b"]');
        await page.waitForFunction(() => location.pathname === '/b', null, { timeout: 5000 });
        await page.click('[data-testid="push-a"]');
        await page.waitForFunction(() => location.pathname === '/a', null, { timeout: 5000 });
        await page.click('[data-testid="tab-more"]');
        await page.waitForFunction(() => location.pathname === '/more', null, { timeout: 5000 });
        await page.click('[data-testid="push-a"]');
        await page.waitForFunction(() => location.pathname === '/a' && document.querySelector('[data-testid=tab]')?.textContent === 'more', null, { timeout: 5000 });
        const moreEntryKey = await page.evaluate(() => globalThis.navigation?.currentEntry?.key ?? null);
        await page.click('[data-testid="tab-home"]');
        await page.waitForFunction(() => location.pathname === '/a' && document.querySelector('[data-testid=tab]')?.textContent === 'home', null, { timeout: 5000 });
        await page.click('[data-testid="replace-b"]');
        await page.waitForFunction(() => location.pathname === '/b' && document.querySelector('[data-testid=tab]')?.textContent === 'home', null, { timeout: 5000 });

        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        const lenBefore = await page.evaluate(() => history.length);
        const idxBefore = await page.evaluate(() => globalThis.navigation?.currentEntry?.index ?? null);

        // Authored back(nav) reveals Home /a, verifies browser index-1 is More /a (mismatched tab),
        // restores Home /b, and pushes Home /a as a fresh entry without overwriting More /a.
        await page.click('[data-testid="pop"]');
        await page.waitForFunction(([wantLen]) => location.pathname === '/a' && history.length === wantLen, [lenBefore + 1], { timeout: 5000 });
        const afterPop = await page.evaluate(() => [
          location.pathname,
          document.querySelector('[data-testid=tab]')?.textContent,
          history.length,
          globalThis.navigation?.currentEntry?.index ?? null,
          history.state?.tab ?? null,
        ]);
        expect([engine, afterPop]).toEqual([engine, ['/a', 'home', lenBefore + 1, idxBefore === null ? null : idxBefore + 1, 'home']]);

        // Jumping back 2 lands on More's original /a entry, still carrying its original tab "more" stamp and key.
        await page.click('[data-testid="arm-refuse"]');
        const moreEntry = await page.evaluate((wantKey) => new Promise((resolve) => {
          addEventListener('popstate', (e) => {
            if (globalThis.navigation?.currentEntry?.key === wantKey) {
              resolve([location.pathname, e.state?.tab ?? null, globalThis.navigation?.currentEntry?.key ?? null]);
            }
          });
          history.go(-2);
        }), moreEntryKey);
        expect([engine, moreEntry]).toEqual([engine, ['/a', 'more', moreEntryKey]]);
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);

test('after reload, multi-step back(back(nav)) does not skip an unverified reconstructed entry from another tab', () => renderedPages(CROSS_TAB_RELOAD_SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // Home / -> Home /c -> Home /a -> More /b (single commit) -> select Home + replace /c (single commit), reload.
        await page.click('[data-testid="push-c"]');
        await page.waitForFunction(() => location.pathname === '/c', null, { timeout: 5000 });
        await page.click('[data-testid="push-a"]');
        await page.waitForFunction(() => location.pathname === '/a', null, { timeout: 5000 });
        await page.click('[data-testid="more-b"]');
        await page.waitForFunction(() => location.pathname === '/b' && document.querySelector('[data-testid=tab]')?.textContent === 'more', null, { timeout: 5000 });
        const moreBKey = await page.evaluate(() => globalThis.navigation?.currentEntry?.key ?? null);
        await page.click('[data-testid="home-c"]');
        await page.waitForFunction(() => location.pathname === '/c' && document.querySelector('[data-testid=tab]')?.textContent === 'home', null, { timeout: 5000 });

        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        const lenBefore = await page.evaluate(() => history.length);

        // back(back(nav)) reveals Home /a without jumping across More's unverified /b entry,
        // and the next ordinary link to /c keeps More's /b key in browser history.
        await page.click('[data-testid="pop-twice"]');
        await page.waitForFunction(wantLen => location.pathname === '/a' && history.length === wantLen, lenBefore + 1, { timeout: 5000 });
        await page.click('[data-testid="link-c"]');
        await page.waitForFunction(wantLen => location.pathname === '/c' && history.length === wantLen, lenBefore + 2, { timeout: 5000 });
        const hasMoreB = await page.evaluate(k => !k || globalThis.navigation.entries().some(e => e.key === k), moreBKey);
        expect([engine, hasMoreB]).toEqual([engine, true]);
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);

const RELOAD_ENTRY_MAP_SOURCE = `routes nav
  tab home "/"
    a "/a"
    b "/b"
  tab more "/more"
    x "/more/x"

component ReloadEntryMap
  action follow(url: string)
    nav = go(nav, url)
  action pickTab(name: string)
    nav = select(nav, name)
  action pop
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      text nav.tab testId="tab"
      text \`\${depth(nav)}\` testId="depth"
      text \`\${top(nav).id}\` testId="top-id"
      text top(nav).fragment testId="fragment"
      row role="tablist"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=\`panel-\${t.name}\` press=pickTab(t.name)
            text t.name
      for t in nav.tabs key=t.name
        column role="tabpanel" id=\`panel-\${t.name}\`
          for e in t.stack key=e.id
            column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
              header
                h1
                  text \`\${t.name}-\${e.name}\`
                if t.stack.length > 1
                  button "Back" id="back" press=pop testId=\`back-\${e.id}\`
              column flex=1 min-height=0 overflow-y="auto" testId=\`scroller-\${e.id}\`
                for to in ["/", "/a", "#notes", "/b", "/more", "/more/x"] key=to
                  link href=to testId=\`link \${to}\`
                    text to
                column height=240 flex-shrink=0 overflow-y="auto" testId=\`inner-\${e.id}\`
                  box height=1200 flex-shrink=0
                box height=1600 flex-shrink=0
                box id="notes" height=100 flex-shrink=0
`;

async function runReloadFragmentScrollCheck(dist, base) {
  const server = serveDist(dist, base);
  const full = p => base === '/' ? p : base.slice(0, -1) + p;
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const read = () => page.evaluate(() => [
          location.pathname + location.hash,
          document.querySelector('[data-testid=tab]')?.textContent,
          Number(document.querySelector('[data-testid=depth]')?.textContent),
          Number(document.querySelector('[data-testid=top-id]')?.textContent),
          document.querySelector('[data-testid=fragment]')?.textContent ?? '',
        ]);
        const clickLink = async (href, want) => {
          await page.evaluate(href => {
            const id = document.querySelector('[data-testid=top-id]')?.textContent;
            document.querySelector(`[data-testid="route-${id}"] [data-testid="link ${href}"]`).click();
          }, href);
          await page.waitForFunction(w => location.pathname + location.hash === w, want, { timeout: 5000 });
        };
        const scrollBoth = (id, innerTop, pageTop) => page.evaluate(([id, innerTop, pageTop]) => Promise.all([
          new Promise(resolve => {
            const el = document.querySelector(`[data-testid="inner-${id}"]`);
            if (Math.abs(el.scrollTop - innerTop) < 1) return resolve(el.scrollTop);
            el.addEventListener('scroll', () => resolve(el.scrollTop), { once: true });
            el.scrollTop = innerTop;
          }),
          new Promise(resolve => {
            if (Math.abs(window.scrollY - pageTop) < 1) return resolve(window.scrollY);
            addEventListener('scroll', () => resolve(window.scrollY), { once: true });
            window.scrollTo({ top: pageTop, behavior: 'instant' });
          }),
        ]), [id, innerTop, pageTop]);
        const scrollStateOf = id => page.evaluate(id => [
          Math.round(document.querySelector(`[data-testid="inner-${id}"]`)?.scrollTop ?? -1),
          Math.round(window.scrollY),
        ], id);

        await page.goto(new URL(full('/'), server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // / -> /a -> /a#notes -> /b, then reload at /b.
        await clickLink('/a', full('/a'));
        await clickLink('#notes', full('/a#notes'));
        await clickLink('/b', full('/b'));
        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        expect([engine, base, (await read()).slice(0, 3)]).toEqual([engine, base, [full('/b'), 'home', 3]]);

        // Jumping 2 entries back from /b must land on /a without #notes, not /a#notes.
        await page.evaluate(() => history.go(-2));
        await page.waitForFunction(w => location.pathname + location.hash === w && Number(document.querySelector('[data-testid=depth]')?.textContent) === 2, full('/a'), { timeout: 5000 });
        const atA = await read();
        expect([engine, base, atA[0], atA[1], atA[2], atA[4]]).toEqual([engine, base, full('/a'), 'home', 2, '']);
        const aId = atA[3];

        // Forward 1 shares visit `aId` with fragment `notes`, and scroll restoration pairs each entry separately
        // (both fragment.js inner scroller and document-scroll.js page scroller).
        await page.goForward();
        await page.waitForFunction(w => location.pathname + location.hash === w && document.querySelector('[data-testid=fragment]')?.textContent === 'notes', full('/a#notes'), { timeout: 5000 });
        expect([engine, base, await read()]).toEqual([engine, base, [full('/a#notes'), 'home', 2, aId, 'notes']]);

        await scrollBoth(aId, 520, 440);
        await page.goBack();
        await page.waitForFunction(w => location.pathname + location.hash === w && (document.querySelector('[data-testid=fragment]')?.textContent ?? '') === '', full('/a'), { timeout: 5000 });
        await scrollBoth(aId, 90, 110);

        await page.goForward();
        await page.waitForFunction(([w, id]) => location.pathname + location.hash === w
          && Math.abs((document.querySelector(`[data-testid="inner-${id}"]`)?.scrollTop ?? 0) - 520) < 2
          && Math.abs(window.scrollY - 440) < 2, [full('/a#notes'), aId], { timeout: 5000 });
        expect([engine, base, await scrollStateOf(aId)]).toEqual([engine, base, [520, 440]]);

        await page.goBack();
        await page.waitForFunction(([w, id]) => location.pathname + location.hash === w
          && Math.abs((document.querySelector(`[data-testid="inner-${id}"]`)?.scrollTop ?? 0) - 90) < 2
          && Math.abs(window.scrollY - 110) < 2, [full('/a'), aId], { timeout: 5000 });
        expect([engine, base, await scrollStateOf(aId)]).toEqual([engine, base, [90, 110]]);

        // Pop to /, then Forward 2 to /a#notes (rebuilding the visit), and verify shared-visit scroll across the rebind.
        await page.goBack();
        await page.waitForFunction(w => location.pathname + location.hash === w && Number(document.querySelector('[data-testid=depth]')?.textContent) === 1, full('/'), { timeout: 5000 });
        await page.evaluate(() => history.go(2));
        await page.waitForFunction(w => location.pathname + location.hash === w && document.querySelector('[data-testid=fragment]')?.textContent === 'notes', full('/a#notes'), { timeout: 5000 });
        const reboundA = await read();
        const aId2 = reboundA[3];
        expect([engine, base, aId2 > aId, reboundA[2], reboundA[4]]).toEqual([engine, base, true, 2, 'notes']);
        await scrollBoth(aId2, 410, 360);
        await page.goBack();
        await page.waitForFunction(w => location.pathname + location.hash === w && (document.querySelector('[data-testid=fragment]')?.textContent ?? '') === '', full('/a'), { timeout: 5000 });
        expect([engine, base, (await read())[3]]).toEqual([engine, base, aId2]);
        await scrollBoth(aId2, 60, 75);
        await page.goForward();
        await page.waitForFunction(([w, id]) => location.pathname + location.hash === w
          && Math.abs((document.querySelector(`[data-testid="inner-${id}"]`)?.scrollTop ?? 0) - 410) < 2
          && Math.abs(window.scrollY - 360) < 2, [full('/a#notes'), aId2], { timeout: 5000 });
        expect([engine, base, await scrollStateOf(aId2)]).toEqual([engine, base, [410, 360]]);
        await page.goBack();
        await page.waitForFunction(([w, id]) => location.pathname + location.hash === w
          && Math.abs((document.querySelector(`[data-testid="inner-${id}"]`)?.scrollTop ?? 0) - 60) < 2
          && Math.abs(window.scrollY - 75) < 2, [full('/a'), aId2], { timeout: 5000 });
        expect([engine, base, await scrollStateOf(aId2)]).toEqual([engine, base, [60, 75]]);
        expect([engine, base, errors]).toEqual([engine, base, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}

test('after reload, / -> /a -> /a#notes -> /b shares one visit, jumps -2 to /a, and restores scroll per entry at / and /guide/', async () => {
  await renderedPages(RELOAD_ENTRY_MAP_SOURCE, async (_, __, dist) => runReloadFragmentScrollCheck(dist, '/'));
  await renderedPages(RELOAD_ENTRY_MAP_SOURCE, async (_, __, dist) => runReloadFragmentScrollCheck(dist, '/guide/'), {}, { host: { web: { base: '/guide/' } } });
}, 180_000);

test('after reload across tabs with fragments, jumping back across tabs restores the earlier tab visit without its later fragment', () => renderedPages(RELOAD_ENTRY_MAP_SOURCE, async (_, __, dist) => {
  const server = serveDist(dist);
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
      try {
        const page = await context.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const read = () => page.evaluate(() => [
          location.pathname + location.hash,
          document.querySelector('[data-testid=tab]')?.textContent,
          Number(document.querySelector('[data-testid=depth]')?.textContent),
          Number(document.querySelector('[data-testid=top-id]')?.textContent),
          document.querySelector('[data-testid=fragment]')?.textContent ?? '',
        ]);
        const clickLink = async (href, want) => {
          await page.evaluate(href => {
            const id = document.querySelector('[data-testid=top-id]')?.textContent;
            document.querySelector(`[data-testid="route-${id}"] [data-testid="link ${href}"]`).click();
          }, href);
          await page.waitForFunction(w => location.pathname + location.hash === w, want, { timeout: 5000 });
        };

        await page.goto(new URL('/', server.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });

        // Home / -> Home /a -> Home /a#notes -> More /more -> More /more/x, reload at /more/x.
        await clickLink('/a', '/a');
        await clickLink('#notes', '/a#notes');
        await clickLink('/more', '/more');
        await clickLink('/more/x', '/more/x');
        await page.reload();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
        const atMoreX = await read();
        expect([engine, atMoreX[0], atMoreX[1], atMoreX[2]]).toEqual([engine, '/more/x', 'more', 2]);
        const moreXId = atMoreX[3];

        // Jump 3 entries back across tabs straight to Home /a (no #notes).
        await page.evaluate(() => history.go(-3));
        await page.waitForFunction(() => location.pathname + location.hash === '/a' && document.querySelector('[data-testid=tab]')?.textContent === 'home', null, { timeout: 5000 });
        const atHomeA = await read();
        expect([engine, atHomeA[0], atHomeA[1], atHomeA[2], atHomeA[4]]).toEqual([engine, '/a', 'home', 2, '']);
        const homeAId = atHomeA[3];

        // Forward 1 shares Home /a's visit with fragment `notes`, and Forward 2 returns to More /more/x's same visit.
        await page.goForward();
        await page.waitForFunction(() => location.pathname + location.hash === '/a#notes' && document.querySelector('[data-testid=fragment]')?.textContent === 'notes', null, { timeout: 5000 });
        expect([engine, await read()]).toEqual([engine, ['/a#notes', 'home', 2, homeAId, 'notes']]);

        await page.evaluate(() => history.go(2));
        await page.waitForFunction(() => location.pathname + location.hash === '/more/x' && document.querySelector('[data-testid=tab]')?.textContent === 'more', null, { timeout: 5000 });
        expect([engine, await read()]).toEqual([engine, ['/more/x', 'more', 2, moreXId, '']]);
        expect([engine, errors]).toEqual([engine, []]);
      } finally {
        await context.close();
      }
    }
  } finally {
    server.stop(true);
  }
}), 120_000);
