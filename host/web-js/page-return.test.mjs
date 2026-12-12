// Back and Forward on a page the document scrolls put the page back where the reader left each history entry (LLP
// 1048.003 D4: host/web-js/document-scroll.js `Places`, host/web/navigation/routes.js), where a stack that mounts only
// its top route builds the route returned to anew. Build exact-web-js once before running this test (docs/testing.md).
import { expect } from 'bun:test';
import { createServer } from 'node:http';
import { drivable, need } from '../../scripts/coverage.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { renderedPages } from './rendered-pages.mjs';

const chromeTest = need('chrome', chromium().unavailable);
const BOTH = ['chromium', 'webkit'], RESTORATIONS = ['manual', 'auto'];

// Builds `source` with `files`, serves the build, and runs `test` on a new page of it for each of `engines`, each
// `history.scrollRestoration` of `restorations` (null leaves the browser's) and each of `kinds`. The page is `width` by
// 600, runs `scripts` before the app's own, and is opened at `path` and waited on until `ready` holds.
async function drive(source, { files = {}, engines = BOTH, restorations = [null], kinds = [null], width = 390, scripts = [], path = '', ready = () => globalThis.exact?.ready === true }, test) {
  await renderedPages(source, async (_, _html, dist) => {
    const server = await serve(dist);
    try {
      for (const engine of await drivable(engines)) for (const restoration of restorations) for (const kind of kinds) {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage({ viewport: { width, height: 600 } }), errors = [];
          page.on('pageerror', e => errors.push(e.message));
          if (restoration) await page.addInitScript(restoration => { history.scrollRestoration = restoration; }, restoration);
          for (const script of scripts) await page.addInitScript(script);
          await page.goto(server.url.href + path);
          await page.waitForFunction(ready, null, { timeout: 10000 });
          await test({ page, engine, restoration, kind, errors, ...pageHelpers(page) });
        } finally {
          await browser.close();
        }
      }
    } finally {
      await server.stop();
    }
  }, files, {}, 'js');
}

function pageHelpers(page) {
  // Runs `read` (by default, one that gives the path and place) in the page ten frames from now, after fragment.js's
  // late placement (about two frames after a traversal) and the runtime's (after the popstate task and the data's
  // arrival). `read` goes to the page as source text, so it uses nothing of the test's but `arg`.
  const settled = (read = () => [location.pathname, scrollY], arg) => page.evaluate(`(async () => {
    for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
    return (${read})(${JSON.stringify(arg) ?? ''});
  })()`);
  return {
    settled,
    // Waits for the page to be at `path` and `y`, giving up after five seconds so that the expect says where it is,
    // then reads where it settles
    at: async (path, y) => {
      await page.waitForFunction(([path, y]) => location.pathname === path && scrollY === y, [path, y], { timeout: 5000 }).catch(() => {});
      return settled();
    },
    // Scrolls the window to `y` and waits for its scroll event, which comes with the next frame
    scrolled: y => page.evaluate(async y => {
      scrollTo(0, y);
      for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
    }, y),
    // Clicks the element whose test ID is `id` from inside the page, where a pointer's click would first scroll it into
    // view
    press: id => page.evaluate(id => document.querySelector(`[data-testid="${id}"]`).click(), id),
  };
}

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

// The source of an app whose history drives its `main`: `routes` under `routes nav`, each built with the site and
// started when the browser is idle; `members`, the component's states, resources and actions besides `follow(url)`,
// which runs `follow`; and in `main`, `view`, by default each visit of `stack` in a column keyed by the visit holding
// `content`, then `fixed`. Each part is written without the indentation of its place, which `app` adds.
function app({ routes = under('detail'), members, follow = 'nav = go(nav, url)', stack = 'stack(nav).slice(-1)', content = '', view = null, fixed = '' }) {
  view ??= `for e in ${stack} key=e.id\n  column navigationKey=\`\${e.id}\` position="absolute" inset=0\n${indent(content, 4)}`;
  return `routes nav
${routes.split('\n').map(route => `  ${route} render=build activate=idle`).join('\n')}

component App
${indent(members, 2)}
  action follow(url: string)
${indent(follow, 4)}
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
${indent(view, 6)}
${fixed ? `${indent(fixed, 6)}\n` : ''}`;
}

// `home` at "/" with each of `names` under it at its own path
function under(...names) {
  return ['home "/"', ...names.map(name => `  ${name} "/${name}"`)].join('\n');
}

function indent(text, depth) {
  return text.replace(/^(?=.)/gm, ' '.repeat(depth));
}

// The files of an app whose answer imports each route's note, a module of its own, as the docs site imports a page's
function notes(...names) {
  const files = { 'app.ts': `import type { Answer } from './app.contract.d.ts';
export const appId = 'test.heads', grants = '';
const notes: Record<string, () => Promise<{ default: string }>> = { ${names.map(name => `${name}: () => import('./${name}-note.ts')`).join(', ')} };
export const answer: Answer = async (_s, [name]) => (await notes[String(name)]()).default;
` };
  for (const name of names) files[`${name}-note.ts`] = `export default '${name}';\n`;
  return files;
}

// Runs `test` with the files of an app whose answer fetches each route's note from a server of its own, which answers
// with the route's name, and with that server's `hold(name)`, which holds that route's answers (home's by default)
// until `release()`
async function withHeldData(test) {
  let gate = null, open = null, held = 'home';
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
    const name = new URL(req.url).pathname.slice(1);
    if (name === held && gate) await gate;
    return new Response(name, { headers: { 'access-control-allow-origin': '*' } });
  } });
  const files = { 'app.ts': `import type { Answer } from './app.contract.d.ts';
export const appId = 'test.heads', grants = 'net.fetch ${server.url.origin}';
export const answer: Answer = async (_s, [name]) => (await fetch('${server.url.origin}/' + String(name))).text();
` };
  try {
    await test(files, {
      hold: (name = 'home') => { held = name; gate = new Promise(resolve => { open = resolve; }); },
      release: () => { gate = null; open(); },
    });
  } finally {
    open?.();
    server.stop(true);
  }
}

// Holds the tree update of a view transition started while `holdUpdate` is set until the page calls `releaseUpdate`
const HOLD = () => {
  const native = Document.prototype.startViewTransition;
  if (!native) return;
  Document.prototype.startViewTransition = function (update) {
    if (!globalThis.holdUpdate) return native.call(this, update);
    const release = new Promise(resolve => { globalThis.releaseUpdate = resolve; });
    return native.call(this, () => release.then(update));
  };
};

// The top of the element `id` in the window, read in the page
const topOf = id => Math.round(document.getElementById(id).getBoundingClientRect().top);

// The app ready and home tall, which it is once its data has arrived
const tall = () => globalThis.exact?.ready === true && document.documentElement.scrollHeight > 1500;

// LLP 1048.003 D4: a route opened anew starts at the page's top, and one shown again goes back where the reader left
// it, also where the stack mounts only its top route, so the page's scroller leaves with the route it was in and comes
// back anew: an authored `scroll document`, or the route's own scroller, which the page then scrolls. The place is put
// back by Back, Forward and the app's own `back`, is the one the page had in the task that left it, and outlasts a
// route with no page scroller of its own. Going back to the top moves no box fixed to the window, since a layout
// transition measures such a box without the page's scroll; the app's own `scrollIntoView` of the fixed bar, as Back
// arrives, changes nothing. With the browser's own restoration off each place is the runtime's alone; on, as a reader
// has it, the browser restores by its own record first, which the echo of the app's own `back` makes differ.
for (const [kind, scroller] of [['an authored scroll document', 'scroll document'], ["the route's own scroller", 'scroll']]) {
  chromeTest(`a stack that mounts only its top route opens a new route at the page's top and puts back the old one's place on its return (${kind})`, async () => {
    const source = app({
      routes: under('detail', 'plain'),
      members: `action open
  nav = push(nav, path("detail"))
action openPlain
  nav = push(nav, path("plain"))
action close
  nav = back(nav)`,
      follow: 'nav = go(nav, url)\nscrollIntoView("bar")',
      content: `if e.name == "plain"
  column height=300 testId="plain-page"
else
  ${scroller} flex=1 min-height=0
    if e.name == "home"
      column height=700
      button "Open" press=open testId="open"
      button "Plain" press=openPlain testId="plain"
      column height=1300
    if e.name == "detail"
      column height=1000
      button "Close" press=close position="fixed" top=0 right=0 testId="close"`,
      fixed: 'view id="bar" position="fixed" top=0 left=0 width=40 height=40 -exact-layout-transition="2000ms linear" testId="bar"',
    });
    const ready = () => globalThis.exact?.ready === true && !!globalThis.exact.presenceLive;
    await drive(source, { restorations: RESTORATIONS, ready }, async ({ page, engine, restoration, at, scrolled }) => {
      // The buttons show at 500, so a press scrolls nothing before it
      await scrolled(500);
      await page.click('[data-testid="open"]');
      await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
      // The bar at the next frame, which a layout transition under way would have moved
      expect([engine, restoration, await page.evaluate(async () => {
        await new Promise(requestAnimationFrame);
        return [scrollY, document.querySelector('[data-testid="bar"]').getBoundingClientRect().top];
      })]).toEqual([engine, restoration, [0, 0]]);
      await scrolled(300);
      await page.goBack();
      expect([engine, restoration, await at('/', 500)]).toEqual([engine, restoration, ['/', 500]]);
      await page.goForward();
      expect([engine, restoration, await at('/detail', 300)]).toEqual([engine, restoration, ['/detail', 300]]);
      await page.click('[data-testid="close"]');
      expect([engine, restoration, await at('/', 500)]).toEqual([engine, restoration, ['/', 500]]);
      await page.goForward();
      expect([engine, restoration, await at('/detail', 300)]).toEqual([engine, restoration, ['/detail', 300]]);
      await page.goBack();
      expect([engine, restoration, await at('/', 500)]).toEqual([engine, restoration, ['/', 500]]);
      // A scroll and a push in one task: the place is the scroll's, which no scroll event has reported yet
      await page.evaluate(() => { scrollTo(0, 450); document.querySelector('[data-testid="open"]').click(); });
      await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
      await page.goBack();
      expect([engine, restoration, await at('/', 450)]).toEqual([engine, restoration, ['/', 450]]);
      await scrolled(520);
      await page.click('[data-testid="plain"]');
      await page.getByTestId('plain-page').waitFor();
      await page.goBack();
      expect([engine, restoration, await at('/', 520)]).toEqual([engine, restoration, ['/', 520]]);
    });
  }, 120000);
}

// Home and a detail, each showing its route's note, which comes again each time the route is built; home is tall only
// once its own note has arrived
const refetched = app({
  members: `resource note = note(top(nav).name) as shape string else empty()
action open
  nav = push(nav, path("detail"))`,
  content: `scroll document flex=1 min-height=0
  text note testId="note"
  if e.name == "home"
    column height=700
    button "Open" press=open testId="open"
    column height=(note == "home" ? 1300 : 10)
  if e.name == "detail"
    column height=1000`,
});

// Home is short until its refetched data arrives, which comes after Back's tree update even with the module already
// loaded.
chromeTest("Back restores a rebuilt page's place once its refetched data makes it tall enough", async () => {
  await drive(refetched, { files: notes('home', 'detail'), ready: tall }, async ({ page, engine, scrolled }) => {
    await scrolled(500);
    await page.click('[data-testid="open"]');
    // Back once the detail's own data has come, so that home's comes again after Back
    await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent === 'detail', null, { timeout: 5000 });
    await scrolled(300);
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && scrollY === 500, null, { timeout: 5000 }).catch(() => {});
    expect([engine, await page.evaluate(() => [location.pathname, scrollY])]).toEqual([engine, ['/', 500]]);
  });
}, 120000);

// LLP 1153 D5.1: a route's own scroller that says `scroll-restoration="manual"`, which the page scrolls, is not put
// back by Back: built anew, it starts at its own place, its top.
chromeTest('a route\'s own scroller that says scroll-restoration="manual" is not put back by Back', async () => {
  const source = app({
    members: `action open
  nav = push(nav, path("detail"))`,
    content: `scroll scroll-restoration="manual" flex=1 min-height=0
  if e.name == "home"
    column height=700
    button "Open" press=open testId="open"
    column height=1300
  if e.name == "detail"
    column height=1000`,
  });
  await drive(source, { restorations: ['manual'] }, async ({ page, engine, settled, scrolled }) => {
    await scrolled(500);
    await page.click('[data-testid="open"]');
    await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
    expect([engine, await settled(() => scrollY)]).toEqual([engine, 0]);
  });
}, 120000);

// A page left before its data has come back, its return still waiting, keeps the place it had for the next return,
// not the short page's. The browser's own restoration is on, as in a page a reader opens.
chromeTest('a return left before its data arrives keeps its place for the next return', () => withHeldData(async (files, data) => {
  await drive(refetched, { files, ready: tall }, async ({ page, engine, scrolled }) => {
    await scrolled(500);
    await page.click('[data-testid="open"]');
    await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent === 'detail', null, { timeout: 5000 });
    // Home's data held: Back shows home short, waiting to put it back, and Forward leaves it so
    data.hold();
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && document.documentElement.scrollHeight < 1000, null, { timeout: 5000 });
    await page.goForward();
    await page.waitForFunction(() => location.pathname === '/detail' && document.querySelector('[data-testid="note"]')?.textContent === 'detail', null, { timeout: 5000 });
    data.release();
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && scrollY === 500, null, { timeout: 5000 }).catch(() => {});
    expect([engine, await page.evaluate(() => [location.pathname, scrollY])]).toEqual([engine, ['/', 500]]);
  });
}), 120000);

// A page the app replaces in the entry Back came back to, while that entry's place still waits for its data, is a new
// page: it stays where the app's own `scrollIntoView` of its first element puts it, and is not moved to the old page's
// place once data arrives.
chromeTest('a page replaced while its entry\'s place waits for its data stays where the app puts it', () => withHeldData(async (files, data) => {
  const source = app({
    routes: under('detail', 'after'),
    members: `resource note = note(top(nav).name) as shape string else empty()
action open
  nav = push(nav, path("detail"))
action renew
  nav = replace(nav, path("after"))
  scrollIntoView("note", behavior="instant")`,
    content: `scroll document flex=1 min-height=0
  text note id="note" testId="note"
  if e.name == "home"
    column height=700
    button "Open" press=open testId="open"
    column height=(note == "home" ? 1300 : 10)
  if e.name == "detail"
    column height=1000
  if e.name == "after"
    column height=(note == "after" ? 3000 : 10)`,
    fixed: 'button "Replace" press=renew position="fixed" top=0 right=0 testId="replace"',
  });
  await drive(source, { files, ready: tall }, async ({ page, engine, settled, scrolled }) => {
    await scrolled(1000);
    await page.click('[data-testid="open"]');
    await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent === 'detail', null, { timeout: 5000 });
    // Home's data held: Back shows home short, waiting to go back to 1000, and the app replaces it
    data.hold();
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && document.documentElement.scrollHeight < 1000, null, { timeout: 5000 });
    await page.click('[data-testid="replace"]');
    await page.waitForFunction(() => location.pathname === '/after' && document.querySelector('[data-testid="note"]')?.textContent === 'after', null, { timeout: 5000 });
    data.release();
    expect([engine, await settled()]).toEqual([engine, ['/after', 0]]);
  });
}), 120000);

// A Back the app refuses (its route's Back control disabled) leaves the page in place, and the page's next departure,
// by the browser's Forward, takes the place it has then. The middle route keeps the one beneath it while it is on top,
// so the history owner presses its control; the third replaces it, so Back builds it anew.
chromeTest('a Back the app refuses leaves the page\'s next departure its own place', async () => {
  const source = app({
    routes: 'home "/"\n  middle "/middle"\n    third "/third"',
    members: `action toMiddle
  nav = push(nav, path("middle"))
action toThird
  nav = push(nav, path("third"))
action close
  nav = back(nav)`,
    stack: 'stack(nav).filter(e => top(nav).name == "middle" or e.id == top(nav).id)',
    content: `scroll document flex=1 min-height=0
  column height=2000`,
    fixed: `button "Back" id="back" disabled=true press=close position="fixed" top=0 left=0
button "Middle" press=toMiddle position="fixed" top=0 right=0 testId="to-middle"
button "Third" press=toThird position="fixed" top=0 right=80 testId="to-third"`,
  });
  await drive(source, {}, async ({ page, engine, at, scrolled }) => {
    await page.click('[data-testid="to-middle"]');
    await page.waitForFunction(() => location.pathname === '/middle', null, { timeout: 5000 });
    await scrolled(500);
    await page.click('[data-testid="to-third"]');
    await page.waitForFunction(() => location.pathname === '/third', null, { timeout: 5000 });
    await page.goBack();
    expect([engine, await at('/middle', 500)]).toEqual([engine, ['/middle', 500]]);
    // Refused: the history owner restores the middle entry
    await page.goBack();
    expect([engine, await at('/middle', 500)]).toEqual([engine, ['/middle', 500]]);
    await scrolled(650);
    await page.goForward();
    await page.waitForFunction(() => location.pathname === '/third', null, { timeout: 5000 });
    await page.goBack();
    expect([engine, await at('/middle', 650)]).toEqual([engine, ['/middle', 650]]);
  });
}, 120000);

// Home, a detail, and the page that the app's `replaceBack` puts in home's entry as it goes back from the detail,
// revealed at its top
const replacing = {
  routes: under('detail', 'after'),
  members: `action open
  nav = push(nav, path("detail"))
action replaceBack
  nav = replace(back(nav), path("after"))
  scrollIntoView("after-target", behavior="instant")`,
  content: `scroll document flex=1 min-height=0
  text e.name testId="page"
  if e.name == "detail"
    column height=850
  if e.name == "home"
    column height=2500
  if e.name == "after"
    text "Replacement top" id="after-target"
    column height=2500`,
};

// A Back whose tree update a view transition holds moves the history before the tree: the page's place is put back
// once the tree shows the entry, not into the page still shown. And a Back the app makes while it puts another page in
// the entry it goes back to (`replace(back(nav), …)`) shows that page where the app's own reveal puts it.
chromeTest('a place waits for a held tree update, and a page replaced as the app goes back gets none', async () => {
  const source = app({
    ...replacing,
    follow: 'nav = go(nav, url)\nstartViewTransition()',
    fixed: `button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Back and replace" position="fixed" top=0 left=0 press=replaceBack testId="replace-back"`,
  });
  await drive(source, { engines: ['chromium'], kinds: ['held', 'replaced'], width: 1000, scripts: [HOLD] }, async ({ page, engine, kind, settled, scrolled }) => {
    await scrolled(1500);
    await page.click('[data-testid="open"]');
    await page.getByTestId('page').filter({ hasText: 'detail' }).waitFor();
    await page.evaluate(() => scrollTo(0, 150));
    if (kind === 'held') {
      await page.evaluate(() => { globalThis.holdUpdate = true; history.back(); });
      await page.waitForFunction(() => location.pathname === '/' && typeof globalThis.releaseUpdate === 'function', null, { timeout: 5000 });
      await settled();
      await page.evaluate(() => globalThis.releaseUpdate());
      await page.getByTestId('page').filter({ hasText: 'home' }).waitFor();
      expect([engine, kind, await settled()]).toEqual([engine, kind, ['/', 1500]]);
    } else {
      await page.click('[data-testid="replace-back"]');
      await page.waitForURL('**/after');
      expect([engine, kind, await settled(topOf, 'after-target')]).toEqual([engine, kind, 0]);
    }
  });
}, 120000);

// A route's own scroller kept beneath the route shown, moved while covered, goes back to where it is kept, not to the
// place its entry had as the page left it.
chromeTest('a covered route\'s own scroller moved while covered goes back to where it is kept', async () => {
  const source = app({
    members: `action open
  nav = push(nav, path("detail"))
action move
  scrollBy("page-home", 0, 150)`,
    stack: 'stack(nav)',
    content: `scroll id=\`page-\${e.name}\` flex=1 min-height=0
  text e.name
  column height=2000`,
    fixed: `button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Move covered route" position="fixed" top=0 left=0 press=move testId="move"`,
  });
  await drive(source, { restorations: ['manual'] }, async ({ page, engine, settled, scrolled }) => {
    await scrolled(500);
    await page.click('[data-testid="open"]');
    await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
    await page.click('[data-testid="move"]');
    await page.waitForFunction(() => document.getElementById('page-home').scrollTop === 650, null, { timeout: 5000 });
    // Its scroll event heard, which comes with the next frame
    await page.evaluate(async () => { for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame); });
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
    expect([engine, await settled(() => scrollY)]).toEqual([engine, 650]);
  });
}, 120000);

// A route kept beneath, come back to, goes to where it is kept once; a Back from there between two fragments of its
// visit goes to that entry's own place.
chromeTest('a kept route come back to, then a Back between its fragments, goes to each entry\'s place', async () => {
  const source = app({
    members: `action open
  nav = push(nav, path("detail"))`,
    stack: 'stack(nav)',
    content: `scroll id=\`page-\${e.name}\` flex=1 min-height=0
  text e.name
  column height=300
  text "One" id="one"
  column height=500
  text "Two" id="two"
  column height=1700`,
    fixed: `button "Open" position="fixed" top=0 right=0 press=open testId="open"
link href="#two" position="fixed" top=0 left=180 testId="two-link"
  text "Two"`,
  });
  const ready = () => globalThis.exact?.ready === true && !!globalThis.exact?.fragment;
  await drive(source, { restorations: RESTORATIONS, path: '#one', ready }, async ({ page, engine, restoration, settled, scrolled }) => {
    const where = () => settled(() => [location.pathname + location.hash, scrollY]);
    await where();
    await scrolled(450);
    await page.click('[data-testid="two-link"]');
    await page.waitForURL('**/#two');
    await where();
    await scrolled(900);
    await page.click('[data-testid="open"]');
    await page.waitForURL('**/detail');
    await where();
    await page.goBack();
    expect([engine, restoration, await where()]).toEqual([engine, restoration, ['/#two', 900]]);
    await page.goBack();
    expect([engine, restoration, await where()]).toEqual([engine, restoration, ['/#one', 450]]);
  });
}, 120000);

// The browser's Back that presses a route's Back control whose action puts a new page in the entry it goes back to
// (`replace(back(nav), …)`) shows that page where the app's own reveal puts it: the browser's record of the entry, the
// old page's, is left out.
chromeTest('a Back control that replaces the page it goes back to leaves it where the app reveals it', async () => {
  const source = app({
    ...replacing,
    stack: 'stack(nav)',
    fixed: `button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Back and replace" id="back" position="fixed" top=0 left=0 press=replaceBack testId="replace-back"`,
  });
  await drive(source, { restorations: RESTORATIONS, width: 1000 }, async ({ page, engine, restoration, settled, scrolled }) => {
    await scrolled(1500);
    await page.click('[data-testid="open"]');
    await page.waitForURL('**/detail');
    await page.evaluate(() => scrollTo(0, 150));
    await page.goBack();
    await page.waitForURL('**/after');
    expect([engine, restoration, await settled(topOf, 'after-target')]).toEqual([engine, restoration, 0]);
  });
}, 120000);

// A Forward to an entry this document has not written, one a reload left ahead of the page, is the browser's to place:
// the history owner takes it with no error and stamps it as its own.
chromeTest('Forward after a reload takes the entry ahead with no error', async () => {
  const source = app({
    members: `action open
  nav = push(nav, path("detail"))`,
    content: `scroll document flex=1 min-height=0
  text e.name testId="page"
  column height=2000`,
    fixed: 'button "Open" position="fixed" top=0 right=0 press=open testId="open"',
  });
  await drive(source, {}, async ({ page, engine, errors, settled }) => {
    await page.click('[data-testid="open"]');
    await page.waitForURL('**/detail');
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    await page.reload();
    await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
    await page.goForward();
    await page.getByTestId('page').filter({ hasText: 'detail' }).waitFor();
    const entry = await settled(() => [location.pathname, Number.isInteger(history.state?.exact), history.state?.url]);
    expect([engine, errors, entry]).toEqual([engine, [], ['/detail', true, '/detail']]);
  });
}, 120000);

// A route kept beneath the next, and one scroller that shows each visit in turn (its route's key the top visit's):
// a new visit starts at its top, Back returns to where the page was in the task that left it, though its scroll
// event had last reported another place, and Forward to where the new visit was left.
for (const kind of ['kept', 'shared']) chromeTest(`a page left in the task that scrolled it comes back there by Back (${kind === 'kept' ? 'a route kept beneath' : 'one scroller for every visit'})`, async () => {
  const source = app({
    members: `action open
  nav = push(nav, path("detail"))`,
    ...kind === 'kept' ? {
      stack: 'stack(nav)',
      content: `scroll document flex=1 min-height=0
  text e.name testId="page"
  column height=3000`,
    } : {
      view: `column navigationKey=\`\${top(nav).id}\` position="absolute" inset=0
  scroll document flex=1 min-height=0
    text top(nav).name testId="page"
    column height=3000`,
    },
    fixed: 'button "Open" position="fixed" top=0 right=0 press=open testId="open"',
  });
  await drive(source, { width: 1000 }, async ({ page, engine, settled, scrolled }) => {
    await scrolled(300);
    await page.evaluate(() => { scrollTo(0, 900); document.querySelector('[data-testid="open"]').click(); });
    const opened = await settled();
    await scrolled(50);
    await page.goBack();
    const back = await settled();
    await page.goForward();
    expect([engine, opened, back, await settled()]).toEqual([engine, ['/detail', 0], ['/', 900], ['/detail', 50]]);
  });
}, 120000);

// A page with no navigation root is the route of the visit on top, as a website's page is (LLP 1153 D5). A link to
// another page opens it at its top; Back and Forward put back each entry's place, also between two fragments of one
// visit; a replace that changes only the query keeps the place, and one at another path starts over; a fragment's
// target comes to the top, also at launch; a commit that shows no other visit leaves the page where it is; and a push
// that lets go of a lock (an `inert` page) starts the next page at its top, not at the place the lock kept.
chromeTest('a page with no navigation root opens each visit at its top or fragment and puts back each entry\'s place', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
  about "/about" render=build activate=idle

component App
  state count = 0
  state locked = false
  action requery
    nav = replace(nav, "/about?q=1")
  action renew
    nav = replace(nav, "/")
  action bump
    count = count + 1
  action lock
    locked = true
  action leave
    locked = false
    nav = push(nav, "/")
  view
    column height="100%"
      column inert=locked flex=1 min-height=0
        scroll document flex=1 min-height=0
          text top(nav).name testId="page"
          column height=1250
          text "Part" id="part"
          column height=1750
      link href="/about" position="fixed" top=0 left=0 testId="to-about"
        text "About"
      link href="/about#part" position="fixed" top=0 left=80 testId="to-part"
        text "Part"
      link href="#part" position="fixed" top=0 left=160 testId="to-here"
        text "Here"
      button "Requery" press=requery position="fixed" top=0 right=0 testId="requery"
      button "Renew" press=renew position="fixed" top=0 right=100 testId="renew"
      button \`Bump \${count}\` press=bump position="fixed" top=0 right=200 testId="bump"
      button "Lock" press=lock position="fixed" top=0 right=300 testId="lock"
      button "Leave" press=leave position="fixed" top=0 right=400 testId="leave"
`;
  // Where the page is, or where the part is in the window
  const place = () => [location.pathname + location.search + location.hash, scrollY];
  const part = () => [location.pathname + location.hash, Math.round(document.getElementById('part').getBoundingClientRect().top)];
  await drive(source, { restorations: RESTORATIONS, width: 800 }, async ({ page, engine, restoration, settled, scrolled, press }) => {
    // Does `act`, waits for the app at `address`, and reads where the page settles
    const after = async (act, address, read = place) => {
      await act();
      const shown = address => globalThis.exact?.ready === true && location.pathname + location.search + location.hash === address;
      await page.waitForFunction(shown, address, { timeout: 10000 });
      return settled(read);
    };
    const seen = [];
    await scrolled(2000);
    seen.push(await after(() => press('to-about'), '/about'));
    await scrolled(500);
    seen.push(await after(() => page.goBack(), '/'));
    seen.push(await after(() => page.goForward(), '/about'));
    seen.push(await after(() => press('requery'), '/about?q=1'));
    seen.push(await after(() => press('renew'), '/'));
    await scrolled(800);
    seen.push(await after(() => press('to-here'), '/#part', part));
    seen.push(await after(() => page.goBack(), '/'));
    seen.push(await after(() => page.goForward(), '/#part', part));
    seen.push(await after(() => press('to-part'), '/about#part', part));
    // A load of another document at the fragment
    const launch = new URL('/about#part', page.url()).href;
    await page.goto('about:blank');
    seen.push(await after(() => page.goto(launch), '/about#part', part));
    await scrolled(300);
    await press('bump');
    await page.getByText('Bump 1').waitFor();
    seen.push(await settled(place));
    await press('lock');
    await page.waitForFunction(() => document.documentElement.hasAttribute('data-exact-scroll-locked'));
    seen.push(await after(() => press('leave'), '/'));
    seen.push(await after(() => page.goBack(), '/about#part'));
    expect([engine, restoration, ...seen]).toEqual([engine, restoration,
      ['/about', 0], ['/', 2000], ['/about', 500], ['/about?q=1', 500], ['/', 0],
      ['/#part', 0], ['/', 800], ['/#part', 0], ['/about#part', 0], ['/about#part', 0], ['/about#part', 300],
      ['/', 0], ['/about#part', 300],
    ]);
  });
}, 120000);

// A page with no navigation root whose pages each keep their own scroller mounted, the one not shown hidden: the
// launched page stays where the reader left it when a second scroller goes, which shows no other visit; a scroller
// shown again for a new visit starts over, and Back puts back the place of the entry, not of the scroller's later
// visit; a page swapped in by `replace` starts at its own `scrollTop`, not at a hidden page's.
chromeTest('a page with no navigation root gives a scroller shown for another visit that visit\'s place', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
  about "/about" render=build activate=idle

component App
  state extra = true
  action trim
    extra = false
  action swap
    nav = replace(nav, "/about")
  view
    column height="100%"
      column display=(top(nav).name == "home" ? "flex" : "none")
        scroll document min-height=0
          column height=3000
      column display=(top(nav).name == "about" ? "flex" : "none")
        scroll document min-height=0 scrollTop=125
          column height=3300
      if extra
        scroll document height=100 testId="extra"
          column height=300
      link href="/about" position="fixed" top=0 left=0 testId="to-about"
        text "About"
      link href="/" position="fixed" top=0 left=80 testId="to-home"
        text "Home"
      button "Trim" press=trim position="fixed" top=0 right=0 testId="trim"
      button "Swap" press=swap position="fixed" top=0 right=100 testId="swap"
`;
  await drive(source, { restorations: RESTORATIONS, width: 800 }, async ({ page, engine, restoration, settled, scrolled, press }) => {
    // Does `act`, waits for the app at `path`, and reads where the page settles
    const after = async (act, path) => {
      await act();
      await page.waitForFunction(path => globalThis.exact?.ready === true && location.pathname === path, path, { timeout: 10000 });
      return settled();
    };
    const seen = [];
    await scrolled(700);
    await press('trim');
    await page.locator('[data-testid="extra"]').waitFor({ state: 'detached' });
    seen.push(await settled());
    seen.push(await after(() => press('to-about'), '/about'));
    await scrolled(400);
    seen.push(await after(() => press('to-home'), '/'));
    await scrolled(200);
    seen.push(await after(() => page.goBack(), '/about'));
    seen.push(await after(() => page.goBack(), '/'));
    seen.push(await after(() => press('swap'), '/about'));
    expect([engine, restoration, ...seen]).toEqual([engine, restoration,
      ['/', 700], ['/about', 125], ['/', 0], ['/about', 400], ['/', 700], ['/about', 125],
    ]);
  });
}, 120000);

// After a reload, a Forward whose tree update a view transition holds is placed by the browser's own restoration, which
// nothing then moves: the entry is no visit the app opened. And a Back the app answers by putting another page in the
// entry (`replace` in its `navigate`) gives that page's later departure its own place, not the Back's sample.
chromeTest('a Forward after a reload keeps the browser\'s place, and a Back the app redirects lends its place to nothing', async () => {
  const source = app({
    routes: under('detail', 'redirected', 'third'),
    members: `action open
  nav = push(nav, path("detail"))
action third
  nav = push(nav, path("third"))
state redirect = false
action redirecting
  redirect = true`,
    follow: `if url == "/" and top(nav).name == "detail" and redirect
  nav = replace(nav, path("redirected"))
else
  nav = go(nav, url)
  startViewTransition()`,
    content: `scroll document flex=1 min-height=0
  text e.name testId="page"
  column height=3000`,
    fixed: `button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Third" position="fixed" top=0 left=0 press=third testId="third"
button "Redirect" position="fixed" top=0 left=100 press=redirecting testId="redirect"`,
  });
  // Records the page's own scrolls while `scrolls` is a list
  const recordScrolls = () => {
    const to = window.scrollTo;
    window.scrollTo = function (...args) { globalThis.scrolls?.push(args); return to.apply(this, args); };
  };
  await drive(source, { width: 1000, scripts: [recordScrolls, HOLD] }, async ({ page, engine, settled, scrolled }) => {
    await page.click('[data-testid="open"]');
    await page.waitForURL('**/detail');
    await scrolled(800);
    await page.goBack();
    await page.getByTestId('page').filter({ hasText: 'home' }).waitFor();
    await page.reload();
    await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
    await page.evaluate(() => { globalThis.holdUpdate = true; history.forward(); });
    await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
    // The browser restores its place for the entry while the tree update waits; the runtime scrolls nothing
    const held = await settled();
    await page.evaluate(() => { globalThis.scrolls = []; globalThis.holdUpdate = false; globalThis.releaseUpdate?.(); });
    await page.getByTestId('page').filter({ hasText: 'detail' }).waitFor();
    const forward = await settled(), runtime = await page.evaluate(() => { const done = globalThis.scrolls; globalThis.scrolls = null; return done; });
    // The app now answers a Back from detail by putting /redirected in that entry
    await page.click('[data-testid="redirect"]');
    await scrolled(200);
    await page.goBack();
    await page.waitForURL('**/redirected');
    await settled();
    await scrolled(1100);
    await page.click('[data-testid="third"]');
    await page.waitForURL('**/third');
    await settled();
    await page.goBack();
    await page.waitForURL('**/redirected');
    expect([engine, held, forward, runtime, await settled()]).toEqual([engine, ['/detail', 800], ['/detail', 800], [], ['/redirected', 1100]]);
  });
}, 120000);

// Two entries of one visit, differing by their fragment, show different pages: a Back between them whose tree update a
// view transition holds is put back once the tree shows the entry gone back to, not into the page of the other.
chromeTest('a held Back between two fragments of one visit puts the page back once its own tree shows', async () => {
  const source = app({
    routes: under(),
    members: `action open
  nav = push(nav, "/#short")`,
    follow: 'nav = go(nav, url)\nstartViewTransition()',
    content: `scroll document flex=1 min-height=0
  text (fragment(e) == "short" ? "short" : "long") testId="page" id="short"
  column height=(fragment(e) == "short" ? 720 : 3000)`,
    fixed: 'button "Open" position="fixed" top=0 right=0 press=open testId="open"',
  });
  await drive(source, { width: 1000, scripts: [HOLD] }, async ({ page, engine, settled, scrolled }) => {
    const where = () => settled(() => [location.pathname + location.hash, scrollY]);
    await scrolled(900);
    await page.click('[data-testid="open"]');
    await page.getByTestId('page').filter({ hasText: 'short' }).waitFor();
    await where();
    await page.evaluate(() => { globalThis.holdUpdate = true; history.back(); });
    await page.waitForFunction(() => typeof globalThis.releaseUpdate === 'function', null, { timeout: 5000 });
    await where();
    await page.evaluate(() => { globalThis.holdUpdate = false; globalThis.releaseUpdate(); });
    await page.getByTestId('page').filter({ hasText: 'long' }).waitFor();
    expect([engine, await where()]).toEqual([engine, ['/', 900]]);
  });
}, 120000);

// The page of an entry the app opened starts where its `scrollTop` puts it, though its scroller comes only with its
// data, or its tree before the history takes the push, queued behind the echo of the app's own `back`.
chromeTest('a page the app opens starts where its scrollTop puts it, its scroller late or its push queued', async () => {
  const source = app({
    routes: under('detail', 'third'),
    members: `resource note = note(top(nav).name) as shape string else empty()
action open
  nav = push(nav, path("detail"))
action third
  nav = push(nav, path("third"))
action pop
  nav = back(nav)`,
    content: `if e.name != "detail" or note == "detail"
  scroll document flex=1 min-height=0 scrollTop=(e.name == "home" ? 0 : 450)
    text e.name testId="page"
    column height=3000
else
  text "Loading" testId="wait"`,
    fixed: `button "Pop" position="fixed" top=0 left=50 press=pop testId="pop"
button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Third" position="fixed" top=0 left=0 press=third testId="third"`,
  });
  // The note is a module of its own, which the answer imports, so the detail's scroller comes in a later commit
  const files = notes('home', 'detail', 'third');
  await drive(source, { files, restorations: RESTORATIONS, width: 1000 }, async ({ page, engine, restoration, settled, scrolled }) => {
    await scrolled(900);
    await page.click('[data-testid="open"]');
    await page.getByTestId('page').filter({ hasText: 'detail' }).waitFor();
    const late = await settled();
    await scrolled(200);
    // The app's own Back and a push in one task: the push waits for the Back's echo
    await page.evaluate(() => { document.querySelector('[data-testid="pop"]').click(); document.querySelector('[data-testid="third"]').click(); });
    await page.waitForURL('**/third');
    const queued = await settled();
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect([engine, restoration, late, queued, await settled()]).toEqual([engine, restoration, ['/detail', 450], ['/third', 450], ['/', 900]]);
  });
}, 120000);

// A tab kept beside the other, selected again, goes back to its own place: the history's entry for the selection does
// not start it over.
chromeTest('a tab selected again goes back to its own place', async () => {
  const source = app({
    routes: 'tab a "/"\ntab b "/b"',
    members: `action pick(name: string)
  nav = select(nav, name)`,
    view: `row role="tablist" height=40
  button "A" role="tab" aria-controls="panel-a" aria-selected=(nav.tab == "a") press=pick("a") testId="open-a"
  button "B" role="tab" aria-controls="panel-b" aria-selected=(nav.tab == "b") press=pick("b") testId="open-b"
for t in nav.tabs key=t.name
  column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
    for e in t.stack key=e.id
      column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
        scroll document flex=1 min-height=0
          column height=2000`,
  });
  await drive(source, { width: 900 }, async ({ page, engine, settled, scrolled, press }) => {
    await scrolled(800);
    await press('open-b');
    await page.waitForURL('**/b');
    await settled();
    await scrolled(350);
    await press('open-a');
    await page.waitForURL(url => new URL(url).pathname === '/');
    const a = await settled();
    await press('open-b');
    await page.waitForURL('**/b');
    expect([engine, a, await settled()]).toEqual([engine, ['/', 800], ['/b', 350]]);
  });
}, 120000);

// A page the app opens and places itself in the same action (`scrollIntoView`), or opens at a fragment, keeps that
// place, also when its push waits behind the echo of the app's own `back`: its `scrollTop` does not start it over.
chromeTest('a page opened and placed by the app or its fragment keeps that place', async () => {
  const source = app({
    routes: under('detail', 'third'),
    members: `action open
  nav = push(nav, path("detail"))
  scrollIntoView("override")
action third
  nav = push(nav, "/third#spot")
action pop
  nav = back(nav)`,
    content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "home" ? 0 : 450)
  text e.name testId="page"
  column height=700
  text "Spot" id="spot"
  column height=500
  text "Override" id="override"
  column height=2000`,
    fixed: `button "Pop" position="fixed" top=0 left=50 press=pop testId="pop"
button "Open" position="fixed" top=0 right=0 press=open testId="open"
button "Third" position="fixed" top=0 left=0 press=third testId="third"`,
  });
  await drive(source, { restorations: RESTORATIONS, width: 900 }, async ({ page, engine, restoration, settled }) => {
    await page.click('[data-testid="open"]');
    await page.waitForURL('**/detail');
    const authored = await settled(topOf, 'override');
    // The app's own Back and a push to a fragment in one task: the push waits for the Back's echo
    await page.evaluate(() => { document.querySelector('[data-testid="pop"]').click(); document.querySelector('[data-testid="third"]').click(); });
    await page.waitForURL('**/third#spot');
    expect([engine, restoration, authored, await settled(topOf, 'spot')]).toEqual([engine, restoration, 0, 0]);
  });
}, 120000);

// A page the app opens starts where its `scrollTop` puts it, as its tree is updated; the app's own `scrollIntoView` in
// the same action places it from there, where the target moves with the page (inside a transformed column, its own
// `position: fixed` contained there). A reveal that moves no page, of a missing id or of a row in a list fixed to the
// window, leaves the start.
const revealed = (reveal, target) => app({
  members: `action open
  nav = push(nav, "/detail")${reveal ? `\n  ${reveal}` : ''}`,
  content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "detail" ? 450 : 0)
  text e.name testId="page"
  column height=1200
  ${target}
  column height=2000`,
  fixed: `column position="fixed" top=0 left=75 width=150 height=70
  list id="side" virtualized=true estimated-item-height=40 height=70 overflow-y="scroll"
    for item in ["a","b","c","d","e","f","g","h","i","j"] key=item
      text item height=40
button "Open" position="fixed" top=0 right=0 press=open testId="open"`,
});
for (const [kind, reveal, target] of [
  ['no reveal', '', 'text "Override" id="override"'],
  ['a target in a transformed column', 'scrollIntoView("override")', 'column transform="translateX(0px)" height=100\n    text "Override" position="fixed" top=0 id="override"'],
  ['a missing id', 'scrollIntoView("override")', 'text "Override"'],
  ['a row of a list fixed to the window', 'scrollIntoView("side", "g", block="start")', 'text "Override" id="override"'],
]) chromeTest(`a page the app opens and reveals in the same action is placed by the reveal where it moves the page (${kind})`, async () => {
  const transformed = kind === 'a target in a transformed column';
  await drive(revealed(reveal, target), { width: 900 }, async ({ page, engine, settled, press }) => {
    await page.evaluate(() => scrollTo(0, 800));
    await press('open');
    await page.waitForURL('**/detail');
    expect([engine, await settled(transformed ? topOf : () => scrollY, 'override')]).toEqual([engine, transformed ? 0 : 450]);
  });
}, 120000);

// A tab whose scroller is built only while it is selected starts it, built again, where its `scrollTop` puts it, though
// the app had revealed a place in it before.
chromeTest('a tab whose scroller is built again starts where its scrollTop puts it', async () => {
  const source = app({
    routes: 'tab a "/"\ntab b "/b"',
    members: `action reveal
  scrollIntoView("anchor")
action pick(name: string)
  nav = select(nav, name)`,
    view: `row role="tablist" height=40
  button "A" role="tab" aria-controls="panel-a" aria-selected=(nav.tab == "a") press=pick("a") testId="open-a"
  button "B" role="tab" aria-controls="panel-b" aria-selected=(nav.tab == "b") press=pick("b") testId="open-b"
for t in nav.tabs key=t.name
  column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
    for e in t.stack key=e.id
      column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
        if t.name == nav.tab
          scroll document flex=1 min-height=0 scrollTop=(e.name == "a" ? 450 : 0)
            column height=1200
            text "Anchor" id="anchor"
            column height=1700`,
    fixed: 'button "Reveal" press=reveal position="fixed" top=40 right=50 testId="reveal"',
  });
  await drive(source, { width: 900 }, async ({ page, engine, settled, scrolled, press }) => {
    await press('reveal');
    await scrolled(800);
    await press('open-b');
    await page.waitForURL('**/b');
    await scrolled(350);
    await press('open-a');
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect([engine, await settled()]).toEqual([engine, ['/', 450]]);
  });
}, 120000);

// A page the app opens starts where its `scrollTop` puts it also after a page that scrolls none of the document, and a
// scroller mounted on a page that a Back brought, once that page is back, starts the same way. A Back the app answers
// by opening another page shows that page at its start, or where its own reveal puts it, whatever the browser restores.
const homes = {
  'a page with no scroller': 'text "Home"',
  'a page that says document=false': 'scroll document=false flex=1 min-height=0\n    column height=2700',
  'a scrolled page': 'if swapped\n    scroll document flex=1 min-height=0 scrollTop=450 testId="replacement"\n      column height=3000\n  else\n    scroll document flex=1 min-height=0 testId="original"\n      column height=3000',
};
const lifetime = (home, follow = 'nav = go(nav, url)') => app({
  routes: under('detail', 'redirected'),
  members: `state swapped = false
action swap
  swapped = true
action open
  nav = push(nav, path("detail"))`,
  follow,
  content: `if e.name != "home"
  scroll document flex=1 min-height=0 scrollTop=450 testId="reader"
    text e.name
    column height=1250
    text "Middle" id="middle"
    column height=1700
if e.name == "home"
  ${homes[home]}`,
  fixed: `button "Open" press=open position="fixed" top=0 right=0 testId="open"
button "Swap" press=swap position="fixed" top=0 left=0 testId="swap"`,
});
for (const home of ['a page with no scroller', 'a page that says document=false']) chromeTest(`a page the app opens after ${home} starts where its scrollTop puts it`, async () => {
  await drive(lifetime(home), { width: 900 }, async ({ page, engine, settled, press }) => {
    await press('open');
    await page.waitForURL('**/detail');
    expect([engine, await settled(() => scrollY)]).toEqual([engine, 450]);
  });
}, 120000);

for (const [kind, follow] of [
  ['a scroller mounted after a Back', 'nav = go(nav, url)'],
  ['a Back answered by another page', 'if url == "/" and top(nav).name == "detail"\n  nav = push(nav, path("redirected"))\nelse\n  nav = go(nav, url)'],
  ['a Back answered by another page and its reveal', 'if url == "/" and top(nav).name == "detail"\n  nav = push(nav, path("redirected"))\n  scrollIntoView("middle")\nelse\n  nav = go(nav, url)'],
]) chromeTest(`a page placed after a Back starts at its scrollTop or its reveal (${kind})`, async () => {
  await drive(lifetime('a scrolled page', follow), { restorations: RESTORATIONS, width: 900 }, async ({ page, engine, restoration, settled, scrolled, press }) => {
    await scrolled(900);
    await press('open');
    await page.waitForURL('**/detail');
    await settled();
    await scrolled(225);
    await page.goBack();
    if (kind === 'a scroller mounted after a Back') {
      await page.getByTestId('original').waitFor();
      const back = await settled();
      await press('swap');
      await page.getByTestId('replacement').waitFor();
      expect([engine, restoration, [back, await settled()]]).toEqual([engine, restoration, [['/', 900], ['/', 450]]]);
    } else {
      await page.waitForURL('**/redirected');
      const reveals = kind.endsWith('its reveal');
      expect([engine, restoration, await settled(reveals ? topOf : () => scrollY, 'middle')]).toEqual([engine, restoration, reveals ? 0 : 450]);
    }
  });
}, 120000);

// A Back redirected to a fresh visit at the destination URL, to another path on the destination's visit id, or to a
// fresh fragment starts at the new page's initial scrollTop or reveals its fragment in both restoration modes.
for (const [kind, follow, expectUrl, check] of [
  ['same URL fresh visit', 'if url == "/" and top(nav).name == "detail"\n  nav = push(nav, "/")\nelse\n  nav = go(nav, url)', '/', 'scroll'],
  ['same visit id at another path', 'if url == "/" and top(nav).name == "detail"\n  nav = replace(back(nav), path("redirected"))\nelse\n  nav = go(nav, url)', '/redirected', 'scroll'],
  ['fresh fragment reveal', 'if url == "/" and top(nav).name == "detail"\n  nav = push(nav, "/redirected#marker")\nelse\n  nav = go(nav, url)', '/redirected#marker', 'fragment'],
]) chromeTest(`a redirected Back places the redirected page cleanly (${kind})`, async () => {
  const source = app({
    routes: under('detail', 'redirected'),
    members: `action open
  nav = push(nav, path("detail"))`,
    follow,
    content: `scroll document flex=1 min-height=0 scrollTop=(e.id == 0 and e.name == "home" ? 0 : 450)
  text e.name testId="page"
  column height=1250
  text "Marker" id="marker"
  column height=1700`,
    fixed: 'button "Open" press=open position="fixed" top=0 right=0 testId="open"',
  });
  await drive(source, { restorations: RESTORATIONS, width: 900 }, async ({ page, engine, restoration, settled, scrolled, press }) => {
    await scrolled(900);
    await press('open');
    await page.waitForURL('**/detail');
    await settled();
    await scrolled(650);
    await page.goBack();
    await page.waitForFunction(want => location.pathname + location.hash === want, expectUrl, { timeout: 5000 });
    if (check === 'fragment') {
      expect([engine, restoration, await settled(topOf, 'marker')]).toEqual([engine, restoration, 0]);
    } else {
      expect([engine, restoration, await settled()]).toEqual([engine, restoration, [expectUrl, 450]]);
    }
  });
}, 120000);

// A `replace` at another path keeps the visit's id, so its route keeps its `navigationKey` and its scroller. The page
// still starts over at its `scrollTop` (or its start) in the tree update that shows it, with its data still held: the
// fragment module's start-over waits for the data. One that changes only the query keeps the page's place, as does
// `scroll-restoration="manual"`.
for (const [kind, restoration, to, want] of [
  ['another path', '', 'path("after")', ['/after', 450]],
  ['another path, back to its start', '', 'path("plain")', ['/plain', 0]],
  ['the query only', '', '"/?q=2"', ['/', 900]],
  ['manual restoration', ' scroll-restoration="manual"', 'path("after")', ['/after', 900]],
]) chromeTest(`a replace places the page it shows, before its data arrives (${kind})`, () => withHeldData(async (files, data) => {
  const source = app({
    routes: under('after', 'plain'),
    members: `resource note = note(top(nav).name) as shape string else empty()
action renew
  nav = replace(nav, ${to})`,
    content: `scroll document${restoration} flex=1 min-height=0 scrollTop=(e.name == "after" ? 450 : 0)
  text note testId="note"
  column height=3000`,
    fixed: 'button "Replace" press=renew position="fixed" top=0 right=0 testId="replace"',
  });
  await drive(source, { files, ready: () => globalThis.exact?.ready === true && document.querySelector('[data-testid="note"]')?.textContent === 'home' }, async ({ page, engine, settled, scrolled, press }) => {
    await scrolled(900);
    data.hold(want[0].slice(1) || 'home');
    await press('replace');
    await page.waitForFunction(want => location.pathname + location.search === want, want[0] + (kind === 'the query only' ? '?q=2' : ''), { timeout: 5000 });
    const held = await settled();
    data.release();
    await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent !== '', null, { timeout: 5000 });
    expect([engine, held, await settled()]).toEqual([engine, want, want]);
  });
}), 120000);

// A replace at another path that also lets go of what locked the page (an `inert` overlay closed in the same action)
// starts the page over too: the lock's let-go does not put back the place the page had under it.
chromeTest('a replace that closes an overlay locking the page starts the page over', () => withHeldData(async (files, data) => {
  const source = app({
    routes: under('after'),
    members: `resource note = note(top(nav).name) as shape string else empty()
state covered = false
action cover
  covered = true
action renew
  covered = false
  nav = replace(nav, path("after"))`,
    content: `column inert=covered flex=1 min-height=0 display="flex" flex-direction="column"
  scroll document flex=1 min-height=0 scrollTop=(e.name == "after" ? 450 : 0)
    text note testId="note"
    column height=3000`,
    fixed: `button "Cover" press=cover position="fixed" top=0 left=0 testId="cover"
button "Replace" press=renew position="fixed" top=0 right=0 testId="replace"`,
  });
  await drive(source, { files, ready: () => globalThis.exact?.ready === true && document.querySelector('[data-testid="note"]')?.textContent === 'home' }, async ({ page, engine, settled, scrolled, press }) => {
    await scrolled(900);
    await press('cover');
    await page.waitForFunction(() => document.documentElement.hasAttribute('data-exact-scroll-locked'), null, { timeout: 5000 });
    // The new route's data held, so only the tree update that shows it places the page
    data.hold('after');
    await press('replace');
    await page.waitForURL('**/after');
    const held = await settled();
    data.release();
    expect([engine, held]).toEqual([engine, ['/after', 450]]);
  });
}), 120000);

// A Back to an entry of the visit shown, which a replace has since moved to another path, goes back to that entry's
// place, also where a view transition holds its tree update past the Back's dispatch: it is no replace.
chromeTest('a held Back to an earlier entry of the visit shown goes back to its place', async () => {
  const source = app({
    routes: under('after'),
    members: `action mark
  nav = push(nav, "/#marker")
action renew
  nav = replace(nav, path("after"))`,
    follow: 'nav = go(nav, url)\nstartViewTransition()',
    content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "after" ? 450 : 0)
  text e.name testId="page"
  column height=1250
  text "Marker" id="marker"
  column height=1700`,
    fixed: `button "Mark" press=mark position="fixed" top=0 left=0 testId="mark"
button "Replace" press=renew position="fixed" top=0 right=0 testId="replace"`,
  });
  await drive(source, { engines: ['chromium'], scripts: [HOLD] }, async ({ page, engine, settled, scrolled, press }) => {
    await scrolled(300);
    await press('mark');
    await page.waitForFunction(() => location.hash === '#marker', null, { timeout: 5000 });
    await settled();
    await press('replace');
    await page.waitForURL('**/after');
    await settled();
    await page.evaluate(() => { globalThis.holdUpdate = true; history.back(); });
    await page.waitForFunction(() => typeof globalThis.releaseUpdate === 'function', null, { timeout: 5000 });
    // Every place the page takes from the held update on, up to where it settles
    const places = await page.evaluate(async () => {
      const seen = [], to = window.scrollTo;
      window.scrollTo = function (...args) { seen.push(typeof args[0] === 'object' ? args[0].top : args[1]); return to.apply(this, args); };
      globalThis.releaseUpdate();
      for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
      window.scrollTo = to;
      return seen.filter(y => y !== 300);
    });
    expect([engine, places, await settled()]).toEqual([engine, [], ['/', 300]]);
  });
}, 120000);

// A route the window shows alone offers its scroller as the page's only once the projection after the tree update
// has measured it (page-scroll.js): a replace at another path that lets the route offer it (here by dropping the bar
// below it) starts it over too, not at the place it last had as an inner scroller.
chromeTest('a replace at another path that lets the route offer its scroller starts it over', () => withHeldData(async (files, data) => {
  const source = app({
    routes: under('after'),
    members: `resource note = note(top(nav).name) as shape string else empty()
action renew
  nav = replace(nav, path("after"))`,
    content: `scroll flex=1 min-height=0 testId="scroller"
  text note testId="note"
  column height=3000
if e.name == "home"
  row height=44 testId="footer"
    button "Replace" press=renew testId="replace"`,
  });
  await drive(source, { files, ready: () => globalThis.exact?.ready === true && document.querySelector('[data-testid="note"]')?.textContent === 'home' }, async ({ page, engine, settled, press }) => {
    await page.evaluate(async () => {
      document.querySelector('[data-testid="scroller"]').scrollTo(0, 700);
      for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
    });
    data.hold('after');
    await press('replace');
    await page.waitForURL('**/after');
    const held = await settled(() => [location.pathname, scrollY, !!document.querySelector('[data-exact-page-scroller]')]);
    data.release();
    expect([engine, held]).toEqual([engine, ['/after', 0, true]]);
  });
}), 120000);

// The app's own `back` keeps its entry's place for the page it returns to until the history's echo settles; a replace
// at another path made before then is a new page and starts over, not that entry's place.
chromeTest('a replace made while the app\'s own back still settles starts the page over', () => withHeldData(async (files, data) => {
  const source = app({
    routes: under('detail', 'after'),
    stack: 'stack(nav)',
    members: `resource note = note(top(nav).name) as shape string else empty()
action open
  nav = push(nav, path("detail"))
action close
  nav = back(nav)
action renew
  nav = replace(nav, path("after"))`,
    content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "after" ? 450 : 0)
  text note testId=\`note-\${e.name}\`
  column height=3000`,
    fixed: `button "Open" press=open position="fixed" top=0 right=0 testId="open"
button "Close and replace" press=close position="fixed" top=0 left=0 testId="close"
button "Replace" press=renew position="fixed" top=0 left=120 testId="replace"`,
  });
  await drive(source, { files, ready: () => globalThis.exact?.ready === true && document.querySelector('[data-testid="note-home"]')?.textContent === 'home' }, async ({ page, engine, settled, scrolled, press }) => {
    await scrolled(900);
    await press('open');
    await page.waitForURL('**/detail');
    await settled();
    data.hold('after');
    // Both in one task: the replace commits while the back's echo is still to come
    await page.evaluate(() => { document.querySelector('[data-testid="close"]').click(); document.querySelector('[data-testid="replace"]').click(); });
    await page.waitForFunction(() => location.pathname === '/after', null, { timeout: 5000 });
    const held = await settled();
    data.release();
    expect([engine, held]).toEqual([engine, ['/after', 450]]);
  });
}), 120000);

// Replacing a page with another path and pushing over it in one action discards the old page's place and starts the
// replacement at its own scrollTop (or reveals its fragment) on first display across rebuilt and retained stacks,
// browser Back and app back, and held view transitions, then restores the replacement's own scroll on later returns.
// A same-path query replace-and-push keeps the page's place.
for (const [mount, stack] of [['rebuilt', 'stack(nav).slice(-1)'], ['retained', 'stack(nav)']]) {
  for (const kind of ['browser Back', 'app back', 'fragment browser Back', 'fragment app back', 'same-path query']) {
    chromeTest(`replace then push in one action places the replaced entry cleanly (${mount}, ${kind})`, async () => {
      const hasFragment = kind.startsWith('fragment');
      const isQuery = kind === 'same-path query';
      const replacement = isQuery ? '"/detail?q=2"' : hasFragment ? '"/redirected#marker"' : 'path("redirected")';
      const source = app({
        routes: under('detail', 'redirected', 'third'),
        stack,
        members: `action open
  nav = push(nav, path("detail"))
action replaceAndPush
  nav = push(replace(nav, ${replacement}), path("third"))
action toThird
  nav = push(nav, path("third"))
action close
  nav = back(nav)`,
        content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "redirected" ? 450 : 0)
  text e.name testId="page"
  column height=1250
  text "Marker" id="marker"
  column height=1700`,
        fixed: `button "Open" press=open position="fixed" top=0 right=0 testId="open"
button "ReplacePush" press=replaceAndPush position="fixed" top=0 left=0 testId="replace-push"
button "Third" press=toThird position="fixed" top=0 left=130 testId="third"
button "Close" press=close position="fixed" top=0 left=210 testId="close"`,
      });
      await drive(source, { restorations: RESTORATIONS, width: 900 }, async ({ page, engine, restoration, settled, scrolled, press }) => {
        await press('open');
        await page.waitForURL('**/detail');
        await settled();
        await scrolled(650);
        await press('replace-push');
        await page.waitForURL('**/third');
        await settled();
        await scrolled(800);
        if (kind.endsWith('app back')) await press('close');
        else await page.goBack();
        if (isQuery) {
          await page.waitForFunction(() => location.pathname + location.search === '/detail?q=2', null, { timeout: 5000 });
          expect([engine, restoration, await settled(() => [location.pathname + location.search, scrollY])]).toEqual([engine, restoration, ['/detail?q=2', 650]]);
        } else {
          const want = hasFragment ? '/redirected#marker' : '/redirected';
          await page.waitForFunction(u => location.pathname + location.hash === u, want, { timeout: 5000 });
          const firstReturn = hasFragment ? await settled(topOf, 'marker') : await settled();
          // Once displayed, scrolling /redirected and leaving it saves its own place for the next Back.
          await scrolled(720);
          await press('third');
          await page.waitForURL('**/third');
          await settled();
          await page.goBack();
          await page.waitForFunction(u => location.pathname + location.hash === u, want, { timeout: 5000 });
          const secondReturn = await settled(() => [location.pathname + location.hash, scrollY]);
          expect([engine, restoration, firstReturn, secondReturn]).toEqual([engine, restoration, hasFragment ? 0 : ['/redirected', 450], [want, 720]]);
        }
      });
    }, 120000);
  }
}

// A retained route replaced while covered still starts at its authored scrollTop when history settles before its tree
// update (held by a view transition).
chromeTest('replace then push on a retained stack starts fresh when a view transition holds the Back update', async () => {
  const source = app({
    routes: under('detail', 'redirected', 'third'),
    stack: 'stack(nav)',
    members: `action open
  nav = push(nav, path("detail"))
action replaceAndPush
  nav = push(replace(nav, path("redirected")), path("third"))`,
    follow: 'nav = go(nav, url)\nstartViewTransition()',
    content: `scroll document flex=1 min-height=0 scrollTop=(e.name == "redirected" ? 450 : 0)
  text e.name testId="page"
  column height=3000`,
    fixed: `button "Open" press=open position="fixed" top=0 right=0 testId="open"
button "ReplacePush" press=replaceAndPush position="fixed" top=0 left=0 testId="replace-push"`,
  });
  await drive(source, { width: 900, scripts: [HOLD] }, async ({ page, engine, settled, scrolled, press }) => {
    await press('open');
    await page.waitForURL('**/detail');
    await settled();
    await scrolled(650);
    await press('replace-push');
    await page.waitForURL('**/third');
    await settled();
    await scrolled(800);
    await page.evaluate(() => { globalThis.holdUpdate = true; history.back(); });
    await page.waitForFunction(() => typeof globalThis.releaseUpdate === 'function', null, { timeout: 5000 });
    await settled();
    await page.evaluate(() => { globalThis.holdUpdate = false; globalThis.releaseUpdate(); });
    await page.waitForFunction(() => location.pathname === '/redirected', null, { timeout: 5000 });
    expect([engine, await settled()]).toEqual([engine, ['/redirected', 450]]);
  });
}, 120000);

// A top-only stack keyed by `e.name` (named routes) rebuilds its scroller on Back and Forward; both document-scroll.js
// and fragment.js match visits via `data-exact-visit` while keeping `navigationKey` for view selection.
chromeTest('named routes restore document scroll on Back and Forward when the scroller is rebuilt', async () => {
  const source = `routes nav
  home "/" render=build activate=idle
    detail "/detail" render=build activate=idle

component App
  action open
    nav = push(nav, path("detail"))
  action openMid
    nav = push(nav, "/detail#mid")
  action back
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=top(nav).name navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav).slice(-1) key=e.id
        column navigationKey=e.name position="absolute" inset=0
          scroll document flex=1 min-height=0 testId=\`scroll-\${e.name}\`
            text e.name testId="page"
            column height=800
            text "Mid" id="mid"
            column height=2200
      button "Open" press=open position="fixed" top=0 right=0 testId="open"
      button "Mid" press=openMid position="fixed" top=0 left=0 testId="open-mid"
`;
  await drive(source, { engines: BOTH, restorations: RESTORATIONS }, async ({ page, engine, restoration, settled, scrolled, press }) => {
    await scrolled(500);
    await press('open');
    await page.waitForURL('**/detail');
    expect([engine, restoration, await settled()]).toEqual([engine, restoration, ['/detail', 0]]);
    await scrolled(700);
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
    expect([engine, restoration, await settled()]).toEqual([engine, restoration, ['/', 500]]);
    await page.goForward();
    await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
    expect([engine, restoration, await settled()]).toEqual([engine, restoration, ['/detail', 700]]);
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/', null, { timeout: 5000 });
    await settled();
    await press('open-mid');
    await page.waitForFunction(() => location.pathname + location.hash === '/detail#mid', null, { timeout: 5000 });
    const midTop = await settled(() => Math.round(document.getElementById('mid')?.getBoundingClientRect().top ?? -999));
    expect([engine, restoration, Math.abs(midTop) <= 2]).toEqual([engine, restoration, true]);
  });
}, 120000);

// A kept scroller shown again by a return merges its own place into Return.place so leaving while the return waits
// keeps that place for a later return; showing a kept scroller without a return drops Own so a later return does not
// jump back to an earlier offset.
chromeTest('a kept scroller return left while waiting keeps its own place, and a non-return re-show drops Own', () => withHeldData(async (files, data) => {
  const source = app({
    stack: 'stack(nav)',
    members: `resource note = note(top(nav).name) as shape string else empty()
state showFeed = true
state fresh = false
action toggleFeed
  showFeed = not showFeed
action open
  nav = push(nav, path("detail"))
action toMid
  nav = push(nav, "/#mid")
action rebuild
  fresh = true`,
    follow: `if url == "/"
  showFeed = true
nav = go(nav, url)`,
    content: `if e.name == "home"
  if not fresh
    scroll document=showFeed flex=1 min-height=0 display=(showFeed ? "block" : "none") testId="home-feed"
      text note testId="note"
      column height=700
      text "Mid" id="mid"
      column height=(note == "home" ? 1300 : 10)
    if not showFeed
      scroll document flex=1 min-height=0 testId="home-alt"
        column height=900
  if fresh
    scroll document flex=1 min-height=0 testId="home-fresh"
      text note testId="note-fresh"
      column height=2000
if e.name == "detail"
  scroll document flex=1 min-height=0 testId="detail-scroll"
    text note testId="detail-note"
    column height=1200`,
    fixed: `button "Toggle" press=toggleFeed position="fixed" top=0 left=0 testId="toggle"
button "Open" press=open position="fixed" top=0 left=80 testId="open"
button "Mid" press=toMid position="fixed" top=0 left=150 testId="mid-btn"
button "Fresh" press=rebuild position="fixed" top=0 right=0 testId="fresh"`,
  });
  await drive(source, { files, ready: tall }, async ({ page, engine, scrolled, press }) => {
    // 1. Showing a kept scroller again without a return drops Own so a later same-visit Back uses the entry's place.
    await scrolled(600);
    await press('toggle');
    await page.waitForFunction(() => !!document.querySelector('[data-testid="home-alt"]'), null, { timeout: 5000 });
    await press('toggle');
    await page.waitForFunction(() => !document.querySelector('[data-testid="home-alt"]') && scrollY === 600, null, { timeout: 5000 });
    await scrolled(150);
    await press('mid-btn');
    await page.waitForFunction(() => location.hash === '#mid', null, { timeout: 5000 });
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && !location.hash && scrollY === 150, null, { timeout: 5000 }).catch(() => {});
    expect([engine, 'non-return', await page.evaluate(() => [location.pathname, location.hash, scrollY])]).toEqual([engine, 'non-return', ['/', '', 150]]);

    // 2. Leave Home while its kept scroller's return waits for data: sample() keeps the kept scroller's own place (480)
    // instead of the entry's prior place (0 from home-alt), so a later return with a rebuilt scroller lands at 480.
    await scrolled(480);
    await press('toggle');
    await page.waitForFunction(() => !!document.querySelector('[data-testid="home-alt"]'), null, { timeout: 5000 });
    await scrolled(0);
    await press('open');
    await page.waitForFunction(() => location.pathname === '/detail' && document.querySelector('[data-testid="detail-note"]')?.textContent === 'detail', null, { timeout: 5000 });
    data.hold();
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && document.documentElement.scrollHeight < 1000, null, { timeout: 5000 });
    await page.goForward();
    await page.waitForFunction(() => location.pathname === '/detail', null, { timeout: 5000 });
    await press('fresh');
    data.release();
    await page.goBack();
    await page.waitForFunction(() => location.pathname === '/' && !!document.querySelector('[data-testid="home-fresh"]') && scrollY === 480, null, { timeout: 5000 }).catch(() => {});
    expect([engine, 'waiting-kept', await page.evaluate(() => [location.pathname, scrollY])]).toEqual([engine, 'waiting-kept', ['/', 480]]);
  });
}), 120000);
