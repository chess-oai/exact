// A JS-target plan with no `navigationBack` skips `[navigationBack]` DOM queries across commits while keeping history,
// titles, site-header marking and conformance clean; a plan with `navigationBack` keeps full navigation projection
// (LLP 1047.002 D2.1, #2652), after every commit, and a keystroke into a bound field reads none of a long chat's rows,
// though its commit rewrites a count's text, and beside a split's list reads only its first row and the one the detail
// shows; nor does a page that scrolls the document look for open modals on a keystroke (#3718).
import { afterAll, beforeAll, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { pageCut, uncut } from './conform-cut.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const chromeTest = need('chrome', chromium().unavailable);
const ROOT = resolve(import.meta.dir, '../..');

const ROOTLESS = `routes nav
  home "/"
  about "/about"
  notfound

component App
  state count = 0
  action bump
    count = count + 1
  action goAbout
    nav = go(nav, "/about")
  view
    column
      if top(nav).name == "about"
        head title="About"
      column navigationKey="site"
        header
          text "Site" role="heading"
      list
        text "Item"
      row role="tablist"
        text "Tab"
      text \`\${top(nav).name}:\${count}\` testId="status"
      button "Bump" press=bump testId="bump"
      button "About" press=goAbout testId="go-about"
`;

const ROOTED = `routes nav
  home "/"
    detail "/detail"
  notfound

component App
  action openDetail
    nav = push(nav, "/detail")
  action goBack
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="home-route"
            header
              text "Home Title" role="heading"
            button "Detail" press=openDetail testId="open-detail"
        if e.name == "detail"
          column navigationKey=\`\${e.id}\` testId="detail-route"
            header
              button "Back" id="back" press=goBack testId="back-btn"
              text "Detail Title" role="heading"
            text "Detail body" testId="detail-body"
`;

const ROOTED_TYPING = `routes nav
  home "/"
    detail "/detail"
  notfound

component App
  state draft = ""
  action write(value: string)
    draft = value
  action openDetail
    nav = push(nav, "/detail")
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="home-route"
            header
              text "Home Title" role="heading"
            textarea value=draft input=write aria-label="Draft" testId="draft"
            button "Detail" press=openDetail testId="open-detail"
        if e.name == "detail"
          column navigationKey=\`\${e.id}\` testId="detail-route"
            text draft testId="echo"
`;

const ROOTLESS_LOCKS = `routes nav
  home "/"
  notfound

component App
  view
    column
      list
        text "Item"
      column wakelock="screen" orientationlock="portrait" testId="holder"
        @media (min-width: 800px)
          display="none"
        text "Awake"
`;

const ROOTED_SPLIT_LOCKS = `routes nav
  home "/"
    detail "/detail"
  notfound

component App
  state mode = "hidden"
  action openDetail
    nav = push(nav, "/detail")
  action useSwap
    mode = "swap"
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" position="relative" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` navigationSplit="320" position="absolute" inset=0 testId="list-route"
            if mode == "hidden"
              column wakelock="screen" orientationlock="portrait" testId="hidden-holder"
                @media (min-width: 840px)
                  display="none"
                text "Hidden"
            if mode == "swap"
              column wakelock="screen" orientationlock="portrait" testId="list-holder"
                text "List"
            button "Detail" press=openDetail testId="open-detail"
        if e.name == "detail"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 testId="detail-route"
            button "Swap" press=useSwap testId="use-swap"
            if mode == "swap"
              column wakelock="screen" orientationlock="landscape" testId="detail-holder"
                @media (min-width: 800px)
                  display="none"
                text "Detail"
`;

// A chat pushed over a list of chats, neither asking for a split: the root keeps a tablist and a Back control its
// routes share, the rows carry test ids, the chat's route names its scroller, and each keystroke changes its count's
// text.
const CHAT_TYPING = `routes nav
  home "/"
    chat "/chat"
  notfound

component App
  state draft = ""
  action write(value: string)
    draft = value
  action openChat
    nav = push(nav, "/chat")
  action goBack
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      button "Back" id="back" press=goBack testId="back"
      row role="tablist" aria-label="Sections"
        button role="tab" aria-selected=true testId="tab"
          text "Chats"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="home-route"
            header
              text "Home" role="heading"
            button "Chat" press=openChat testId="open-chat"
            list id="chats" max-height=300 overflow="auto" testId="chats"
              for i in range(200) key=i
                column testId=\`chat-\${i}\`
                  text \`Chat \${i}\`
                  text "Preview"
        if e.name == "chat"
          column navigationKey=\`\${e.id}\` navigationScroll="transcript" testId="chat-route"
            header
              text "Chat" role="heading"
            list id="transcript" max-height=300 overflow="auto" testId="transcript"
              for i in range(200) key=i
                column testId=\`message-\${i}\`
                  text \`Message \${i}\`
                  text "Body"
            textarea value=draft input=write aria-label="Draft" testId="draft"
            text \`\${draft.length}\` testId="count"
`;
// A list of chats whose root route asks for a split, after a list of notes that opens nothing, each chat's row a link
// to it, and the chat beside it on a wide window, whose count's text each keystroke changes.
const SPLIT_TYPING = `routes nav
  home "/"
    chat "/chat/:id"
  notfound

component App
  state draft = ""
  action write(value: string)
    draft = value
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" position="relative" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 testId="home-route"
            header
              text "Chats" role="heading"
            list id="notes" max-height=100 overflow="auto" testId="notes"
              for i in range(200) key=i
                text \`Note \${i}\`
            list id="chats" max-height=600 overflow="auto" testId="chats"
              for i in range(200) key=i
                link href=path("chat", \`\${i}\`) testId=\`chat-\${i}\`
                  text \`Chat \${i}\`
        if e.name == "chat"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 testId="chat-route"
            header
              text "Chat" role="heading"
            textarea value=draft input=write aria-label="Draft" testId="draft"
            text \`\${draft.length}\` testId="count"
`;
// Its page module's container hatches, which hear each route mount and end.
const CHAT_HATCHES = `const heard = globalThis.__hatches = [];
export function route(r) { heard.push('route ' + r.element.dataset.testid); }
export function routeEnded(r) { heard.push('ended ' + r.element.dataset.testid); }
export function tabs() { heard.push('tabs'); }
`;

// A page the document scrolls, whose field's commits change its count's text until `show` writes the draft out.
const DOCUMENT_TYPING = `component App
  state draft = ""
  state shown = false
  action write(value: string)
    draft = value
  action show
    shown = true
  view
    scroll document flex=1 min-height=0 testId="page"
      text "Row"
      textarea value=draft input=write aria-label="Draft" testId="draft"
      text \`\${draft.length}\` testId="count"
      button "Show" press=show testId="show"
      if shown
        text draft testId="echo"
`;

// A route that fills the window, whose scroller's content is wider than the window until its field, sized to its
// value, is typed short: a keystroke's commit changes no element.
const PAGE_FIELD = `routes nav
  home "/"
  notfound

component App
  state draft = "${'w'.repeat(200)}"
  action write(value: string)
    draft = value
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
          scroll flex=1 min-height=0 testId="scroller"
            input value=draft input=write field-sizing="content" align-self="flex-start" aria-label="Draft" testId="draft"
`;

let workspace, rootlessDist, rootedDist, typingDist, locksDist, splitLocksDist, documentTypingDist, pageFieldDist, chatDist, splitTypingDist;

async function buildApp(name, source, production = true, pageModule = null) {
  const dir = resolve(workspace, name);
  const dist = resolve(dir, 'dist');
  mkdirSync(dir, { recursive: true });
  writeFileSync(resolve(dir, 'app.contract'), source);
  if (pageModule) {
    mkdirSync(resolve(dir, 'modules/web'), { recursive: true });
    writeFileSync(resolve(dir, 'modules/web/index.js'), pageModule);
  }
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    name, app: { id: `test.${name}`, name }, host: { web: {} },
  }));
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', name, '--out', dist, '--render', 'none', ...(production ? ['--production'] : [])], {
    cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ name, status, error: status ? stdout + stderr : '' }).toEqual({ name, status: 0, error: '' });
  return dist;
}

async function serve(dist) {
  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  return {
    url: `http://127.0.0.1:${server.address().port}/`,
    stop: () => new Promise(ok => server.close(ok)),
  };
}

beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  workspace = mkdtempSync(resolve(ROOT, 'target/nav-roots-skip-'));
  [rootlessDist, rootedDist, typingDist, locksDist, splitLocksDist, documentTypingDist, pageFieldDist, chatDist, splitTypingDist] = await Promise.all([
    buildApp('rootless', ROOTLESS),
    buildApp('rooted', ROOTED),
    buildApp('rooted-typing', ROOTED_TYPING),
    buildApp('rootless-locks', ROOTLESS_LOCKS),
    buildApp('split-locks', ROOTED_SPLIT_LOCKS),
    buildApp('document-typing', DOCUMENT_TYPING),
    buildApp('page-field', PAGE_FIELD),
    // A development build, whose projections inspect test ids.
    buildApp('chat-typing', CHAT_TYPING, false, CHAT_HATCHES),
    buildApp('split-typing', SPLIT_TYPING),
  ]);
}, 120_000);

afterAll(() => {
  if (workspace) rmSync(workspace, { recursive: true, force: true });
});

chromeTest('a JS build without navigationBack skips [navigationBack] DOM queries across commits', async () => {
  const cut = pageCut(rootlessDist);
  const server = await serve(rootlessDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.addInitScript(() => {
      globalThis.__navQueries = { all: 0, one: 0, docAll: 0, docOne: 0 };
      for (const [proto, allKey, oneKey] of [
        [Element.prototype, 'all', 'one'],
        [Document.prototype, 'docAll', 'docOne'],
      ]) {
        const origAll = proto.querySelectorAll, origOne = proto.querySelector;
        proto.querySelectorAll = function (sel) {
          if (/navigationback/i.test(sel)) globalThis.__navQueries[allKey]++;
          return origAll.call(this, sel);
        };
        proto.querySelector = function (sel) {
          if (/navigationback/i.test(sel)) globalThis.__navQueries[oneKey]++;
          return origOne.call(this, sel);
        };
      }
    });
    await page.goto(server.url);
    await page.waitForFunction(() => document.querySelector('[data-testid="status"]')?.textContent === 'home:0', null, { timeout: 10_000 });
    // Wait until after-paint input-glue.js has loaded so post-paint commits exercise Input.arrive() too.
    await page.waitForFunction(() => typeof globalThis.exact?.createInputHandlers === 'function', null, { timeout: 10_000 });
    expect(await page.evaluate(() => document.title)).toBe('rootless');

    await page.getByTestId('bump').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="status"]')?.textContent === 'home:1', null, { timeout: 10_000 });
    await page.getByTestId('bump').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="status"]')?.textContent === 'home:2', null, { timeout: 10_000 });
    await page.getByTestId('go-about').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="status"]')?.textContent === 'about:2' && location.pathname === '/about', null, { timeout: 10_000 });
    expect(await page.evaluate(() => document.title)).toBe('About');

    await page.evaluate(() => history.back());
    await page.waitForFunction(() => document.querySelector('[data-testid="status"]')?.textContent === 'home:2' && location.pathname === '/', null, { timeout: 10_000 });

    expect(await page.evaluate(() => globalThis.__navQueries)).toEqual({ all: 0, one: 0, docAll: 0, docOne: 0 });
    expect(cut.behaviours).toContain('NAV_ROOTS');
    expect(cut.behaviours).toContain('TABS');
    expect(cut.behaviours).toContain('SPLITS');
    // The site's header keeps its marking, whose lookup of routes asks for no root.
    expect(cut.behaviours).not.toContain('BARS');
    expect(await uncut(expr => page.evaluate(expr), cut)).toEqual([]);
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

function installLockStubs() {
  const locks = globalThis.__locks = { wakeRequested: 0, wakeReleased: 0, wakeHeld: false, orientLocked: [], orientUnlocked: 0 };
  Object.defineProperty(navigator, 'wakeLock', {
    configurable: true,
    get: () => ({
      request() {
        locks.wakeRequested++;
        locks.wakeHeld = true;
        const sentinel = new EventTarget();
        sentinel.released = false;
        sentinel.release = async () => {
          if (!sentinel.released) {
            sentinel.released = true;
            locks.wakeReleased++;
            locks.wakeHeld = false;
            sentinel.dispatchEvent(new Event('release'));
          }
        };
        return Promise.resolve(sentinel);
      },
    }),
  });
  const orient = {
    type: 'portrait-primary',
    angle: 0,
    lock(type) { locks.orientLocked.push(type); return Promise.resolve(); },
    unlock() { locks.orientUnlocked++; },
  };
  Object.defineProperty(screen, 'orientation', { configurable: true, get: () => orient });
}

chromeTest('a rootless JS page with a list still updates wake and orientation locks across @media resizes and posture folds', async () => {
  const cut = pageCut(locksDist);
  expect(cut.behaviours).toContain('NAV_ROOTS');
  expect(cut.behaviours).toContain('SPLITS');

  const server = await serve(locksDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.addInitScript(installLockStubs);
    await page.goto(server.url);
    await page.waitForFunction(() => globalThis.__locks.wakeHeld && globalThis.__locks.orientLocked.length === 1, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 1, wakeReleased: 0, wakeHeld: true, orientLocked: ['portrait'], orientUnlocked: 0,
    });

    // Resize past `@media (min-width: 800px)`: the sole holder becomes `display: none` with no commit.
    await page.setViewportSize({ width: 900, height: 600 });
    await page.waitForFunction(() => !globalThis.__locks.wakeHeld && globalThis.__locks.orientUnlocked === 1, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 1, wakeReleased: 1, wakeHeld: false, orientLocked: ['portrait'], orientUnlocked: 1,
    });

    // Resize back below 800 px: the holder is displayed again and both locks re-acquire without a commit.
    await page.setViewportSize({ width: 400, height: 600 });
    await page.waitForFunction(() => globalThis.__locks.wakeHeld && globalThis.__locks.orientLocked.length === 2, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 2, wakeReleased: 1, wakeHeld: true, orientLocked: ['portrait', 'portrait'], orientUnlocked: 1,
    });

    // Fold posture change at fixed viewport size (no `resize` event): `@media (device-posture: folded)` hides the holder.
    await page.addStyleTag({ content: '@media (device-posture: folded) { [data-testid="holder"] { display: none !important; } }' });
    await page.evaluate(() => { globalThis.__resizes = 0; addEventListener('resize', () => globalThis.__resizes++); });
    const cdp = await page.context().newCDPSession(page);
    try {
      await cdp.send('Emulation.setDevicePostureOverride', { posture: { type: 'folded' } });
      await page.waitForFunction(() => !globalThis.__locks.wakeHeld && globalThis.__locks.orientUnlocked === 2, null, { timeout: 3_000 });
      expect(await page.evaluate(() => [globalThis.__resizes, globalThis.__locks])).toEqual([0, {
        wakeRequested: 2, wakeReleased: 2, wakeHeld: false, orientLocked: ['portrait', 'portrait'], orientUnlocked: 2,
      }]);

      await cdp.send('Emulation.clearDevicePostureOverride');
      await page.waitForFunction(() => globalThis.__locks.wakeHeld && globalThis.__locks.orientLocked.length === 3, null, { timeout: 3_000 });
      expect(await page.evaluate(() => [globalThis.__resizes, globalThis.__locks])).toEqual([0, {
        wakeRequested: 3, wakeReleased: 2, wakeHeld: true, orientLocked: ['portrait', 'portrait', 'portrait'], orientUnlocked: 2,
      }]);
    } finally {
      await cdp.detach();
    }
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a JS build with navigationBack keeps full navigation projection and passes conform-cut', async () => {
  const cut = pageCut(rootedDist);
  expect(cut.behaviours).not.toContain('NAV_ROOTS');

  const server = await serve(rootedDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.goto(server.url);
    await page.waitForFunction(() => document.querySelector('[data-testid="open-detail"]') != null && document.title === 'Home Title', null, { timeout: 10_000 });
    expect(await uncut(expr => page.evaluate(expr), cut)).toEqual([]);

    await page.getByTestId('open-detail').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="detail-body"]') != null && document.title === 'Detail Title', null, { timeout: 10_000 });
    const pushed = await page.evaluate(() => {
      const home = document.querySelector('[data-testid="home-route"]');
      const detail = document.querySelector('[data-testid="detail-route"]');
      return {
        homeHidden: home.style.visibility === 'hidden',
        homeInert: home.inert,
        detailVisible: detail.style.visibility === '' && !detail.inert,
        path: location.pathname,
      };
    });
    expect(pushed).toEqual({ homeHidden: true, homeInert: true, detailVisible: true, path: '/detail' });
    expect(await uncut(expr => page.evaluate(expr), cut)).toEqual([]);

    await page.evaluate(() => history.back());
    await page.waitForFunction(() => document.title === 'Home Title' && location.pathname === '/', null, { timeout: 10_000 });
    const popped = await page.evaluate(() => {
      const home = document.querySelector('[data-testid="home-route"]');
      return { homeVisible: home.style.visibility === '' && !home.inert, detailCount: document.querySelectorAll('[data-testid="detail-route"]').length };
    });
    expect(popped).toEqual({ homeVisible: true, detailCount: 0 });
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a rooted JS page queries none of its tree on keystrokes, and projects a push', async () => {
  const server = await serve(typingDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    // A query for every match over a box that holds the field (the route, the root, the document) reads as many
    // elements as the rows beside it, as in a long chat.
    await page.addInitScript(() => {
      globalThis.__treeQueries = [];
      const find = Document.prototype.getElementsByTagName, contains = Node.prototype.contains;
      for (const proto of [Element.prototype, Document.prototype]) {
        const all = proto.querySelectorAll;
        proto.querySelectorAll = function (sel) {
          const field = find.call(document, 'textarea')[0];
          if (field && contains.call(this, field)) globalThis.__treeQueries.push(sel);
          return all.call(this, sel);
        };
      }
    });
    await page.goto(server.url);
    await page.waitForFunction(() => document.title === 'Home Title' && typeof globalThis.exact?.createInputHandlers === 'function', null, { timeout: 10_000 });
    const field = page.getByTestId('draft');
    await field.focus();
    await page.keyboard.type('a');
    const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await frames();
    await page.evaluate(() => { globalThis.__treeQueries = []; });
    await page.keyboard.type('bcd');
    await frames();
    expect(await page.evaluate(() => globalThis.__treeQueries)).toEqual([]);

    await page.getByTestId('open-detail').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="echo"]')?.textContent === 'abcd', null, { timeout: 10_000 });
    await frames();
    const pushed = await page.evaluate(() => {
      const home = document.querySelector('[data-testid="home-route"]');
      const detail = document.querySelector('[data-testid="detail-route"]');
      return { homeHidden: home.style.visibility === 'hidden', homeInert: home.inert, detailShown: detail.style.visibility === '' && !detail.inert };
    });
    expect(pushed).toEqual({ homeHidden: true, homeInert: true, detailShown: true });
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a keystroke into a chat pushed over a list reads none of its rows', async () => {
  const cut = pageCut(chatDist);
  expect(['TABS', 'SPLITS', 'BARS'].filter(flag => cut.behaviours.includes(flag))).toEqual([]);
  const server = await serve(chatDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 800 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    // Each read whose cost grows with the rows: a query or a listing over a box that holds a list, a search that
    // passes through one, and a style read of an element inside one.
    await page.addInitScript(() => {
      const reads = globalThis.__rowReads = [];
      const byId = Document.prototype.getElementById, contains = Node.prototype.contains, position = Node.prototype.compareDocumentPosition;
      const lists = () => ['chats', 'transcript'].map(id => byId.call(document, id)).filter(Boolean), find = Document.prototype.querySelector;
      // The test's own look, which reads nothing it counts.
      globalThis.__find = sel => find.call(document, sel);
      const holds = node => lists().some(list => contains.call(node, list));
      for (const proto of [Element.prototype, Document.prototype]) {
        const all = proto.querySelectorAll, one = proto.querySelector, tags = proto.getElementsByTagName;
        proto.querySelectorAll = function (sel) { if (holds(this)) reads.push(`querySelectorAll ${sel}`); return all.call(this, sel); };
        proto.getElementsByTagName = function (tag) { if (holds(this)) reads.push(`getElementsByTagName ${tag}`); return tags.call(this, tag); };
        proto.querySelector = function (sel) {
          const found = one.call(this, sel), passed = list => contains.call(this, list) && (found === null || position.call(list, found) & Node.DOCUMENT_POSITION_FOLLOWING);
          if (lists().some(passed)) reads.push(`querySelector ${sel}`);
          return found;
        };
      }
      const style = globalThis.getComputedStyle;
      globalThis.getComputedStyle = function (el, pseudo) {
        if (lists().some(list => el !== list && contains.call(list, el))) reads.push('getComputedStyle');
        return style.call(this, el, pseudo);
      };
    });
    await page.goto(server.url);
    await page.waitForFunction(() => document.title === 'Home' && typeof globalThis.exact?.createInputHandlers === 'function' && typeof globalThis.exact?.onProject === 'function', null, { timeout: 10_000 });
    await page.getByTestId('open-chat').click();
    await page.waitForFunction(() => document.title === 'Chat' && document.querySelectorAll('[data-testid^="message-"]').length === 200, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__hatches)).toEqual(['tabs', 'route home-route', 'route chat-route']);
    const field = page.getByTestId('draft');
    await field.focus();
    await page.keyboard.type('a');
    const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await frames();
    await page.evaluate(() => { globalThis.__rowReads.length = 0; });
    await page.keyboard.type('bcd');
    await page.waitForFunction(() => globalThis.__find('[data-testid="count"]')?.textContent === '4', null, { timeout: 10_000 });
    await frames();
    expect(await page.evaluate(() => globalThis.__rowReads)).toEqual([]);
    await page.evaluate(() => history.back());
    await page.waitForFunction(() => document.title === 'Home' && globalThis.__hatches.length === 4, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__hatches.at(-1))).toBe('ended chat-route');
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a keystroke into a split\'s detail reads the style of no row but the first and the one it shows', async () => {
  expect(pageCut(splitTypingDist).behaviours).not.toContain('SPLITS');
  const server = await serve(splitTypingDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    // The row each style read inside the list of chats belongs to, or holds, each style read inside the list of notes,
    // and each query over a box that holds either list. Iterators have no `some`, as in a browser without iterator
    // helpers (Safari before 18.4), where pressing a row still selects it.
    await page.addInitScript(() => {
      delete globalThis.Iterator?.prototype.some;
      const rows = globalThis.__styledRows = [], queries = globalThis.__listQueries = [], style = globalThis.getComputedStyle, byId = Document.prototype.getElementById;
      const contains = Node.prototype.contains, closest = Element.prototype.closest, one = Element.prototype.querySelector;
      const inside = (id, el) => { const list = byId.call(document, id); return !!list && el !== list && contains.call(list, el); };
      for (const proto of [Element.prototype, Document.prototype]) {
        const all = proto.querySelectorAll;
        proto.querySelectorAll = function (sel) {
          if (['chats', 'notes'].some(id => { const list = byId.call(document, id); return list && contains.call(this, list); })) queries.push(sel);
          return all.call(this, sel);
        };
      }
      globalThis.getComputedStyle = function (el, pseudo) {
        if (inside('notes', el)) rows.push('note');
        if (inside('chats', el)) {
          const row = closest.call(el, '[data-testid^="chat-"]') ?? one.call(el, '[data-testid^="chat-"]');
          rows.push(row?.getAttribute('data-testid') ?? 'none');
        }
        return style.call(this, el, pseudo);
      };
    });
    await page.goto(server.url);
    await page.waitForFunction(() => document.title === 'Chats' && document.querySelectorAll('[data-testid^="chat-"]').length === 200, null, { timeout: 10_000 });
    await page.getByTestId('chat-150').click();
    await page.waitForFunction(() => document.title === 'Chat', null, { timeout: 10_000 });
    const field = page.getByTestId('draft');
    await field.focus();
    await page.keyboard.type('a');
    const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await frames();
    await page.evaluate(() => { globalThis.__styledRows.length = 0; globalThis.__listQueries.length = 0; });
    await page.keyboard.type('bcd');
    await page.waitForFunction(() => document.querySelector('[data-testid="count"]')?.textContent === '4', null, { timeout: 10_000 });
    await frames();
    const read = await page.evaluate(() => [...new Set(globalThis.__styledRows)].sort());
    expect(read).toEqual(['chat-0', 'chat-150']);
    expect(await page.evaluate(() => globalThis.__listQueries)).toEqual([]);
    // The split still shows the chat's row as its own.
    expect(await page.evaluate(() => [...document.querySelectorAll('[data-exact-split-row]')].map(el => el.dataset.testid))).toEqual(['chat-150']);
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a page the document scrolls looks for no open modal on keystrokes', async () => {
  const server = await serve(documentTypingDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.addInitScript(() => {
      globalThis.__modalQueries = 0;
      for (const proto of [Element.prototype, Document.prototype]) {
        const all = proto.querySelectorAll;
        proto.querySelectorAll = function (sel) {
          if (/dialog/.test(sel)) globalThis.__modalQueries++;
          return all.call(this, sel);
        };
      }
    });
    await page.goto(server.url);
    await page.waitForFunction(() => document.documentElement.hasAttribute('data-scrolldocument') && globalThis.exact?.ready === true, null, { timeout: 10_000 });
    const field = page.getByTestId('draft');
    await field.focus();
    await page.keyboard.type('a');
    const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await frames();
    expect(await page.evaluate(() => globalThis.__modalQueries)).toBeGreaterThan(0);
    await page.evaluate(() => { globalThis.__modalQueries = 0; });
    await page.keyboard.type('bcd');
    await frames();
    expect(await page.evaluate(() => globalThis.__modalQueries)).toBe(0);
    await page.getByTestId('show').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="echo"]')?.textContent === 'abcd', null, { timeout: 10_000 });
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

// A route whose scroller's content fits across the window scrolls the page (page-scroll.js `measure`). A field sized
// to its value decides that here, and a keystroke changes its size but no element, so only a projection after every
// commit, which reads the layout the keystroke made, offers the scroller then.
chromeTest('a keystroke that changes no element is projected: the route scrolls the page once its field fits', async () => {
  const server = await serve(pageFieldDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.goto(server.url);
    await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
    const pageScroller = () => document.querySelector('[data-testid="scroller"]').hasAttribute('data-exact-page-scroller');
    const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    await frames();
    expect(await page.evaluate(pageScroller)).toBe(false);
    await page.getByTestId('draft').fill('w');
    await frames();
    expect(await page.evaluate(pageScroller)).toBe(true);
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);

chromeTest('a rooted split JS page samples @media lock holders only after navigation projects route visibility', async () => {
  const cut = pageCut(splitLocksDist);
  expect(cut.behaviours).not.toContain('NAV_ROOTS');
  expect(cut.behaviours).not.toContain('SPLITS');

  const server = await serve(splitLocksDist);
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 1000, height: 600 } });
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.addInitScript(installLockStubs);
    await page.goto(server.url);
    await page.waitForFunction(() => document.querySelector('[data-testid="open-detail"]') != null && globalThis.exact?.ready === true, null, { timeout: 10_000 });
    await page.getByTestId('open-detail').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="use-swap"]') != null && document.querySelector('[data-testid="list-route"]')?.getAttribute('data-exact-split') === 'list', null, { timeout: 10_000 });

    // Mode "hidden": holder in list route is display:none at >= 840 px and hidden by split projection below 840 px.
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 0, wakeReleased: 0, wakeHeld: false, orientLocked: [], orientUnlocked: 0,
    });
    await page.setViewportSize({ width: 500, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="list-route"]')?.style.visibility === 'hidden', null, { timeout: 10_000 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 0, wakeReleased: 0, wakeHeld: false, orientLocked: [], orientUnlocked: 0,
    });
    await page.setViewportSize({ width: 1000, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="list-route"]')?.style.visibility === '', null, { timeout: 10_000 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 0, wakeReleased: 0, wakeHeld: false, orientLocked: [], orientUnlocked: 0,
    });

    // Mode "swap": list holds portrait while wide, detail holds landscape while compact; never displayed together, wake stays held.
    await page.getByTestId('use-swap').click();
    await page.waitForFunction(() => globalThis.__locks.wakeHeld && globalThis.__locks.orientLocked.length === 1, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 1, wakeReleased: 0, wakeHeld: true, orientLocked: ['portrait'], orientUnlocked: 0,
    });

    await page.setViewportSize({ width: 600, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="list-route"]')?.style.visibility === 'hidden' && globalThis.__locks.orientLocked.at(-1) === 'landscape', null, { timeout: 10_000 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 1, wakeReleased: 0, wakeHeld: true, orientLocked: ['portrait', 'landscape'], orientUnlocked: 0,
    });

    await page.setViewportSize({ width: 1000, height: 600 });
    await page.waitForFunction(() => document.querySelector('[data-testid="list-route"]')?.style.visibility === '' && globalThis.__locks.orientLocked.at(-1) === 'portrait', null, { timeout: 10_000 });
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    expect(await page.evaluate(() => globalThis.__locks)).toEqual({
      wakeRequested: 1, wakeReleased: 0, wakeHeld: true, orientLocked: ['portrait', 'landscape', 'portrait'], orientUnlocked: 0,
    });
    expect(await page.evaluate(() => (globalThis.exact?.journal ?? []).filter(l => l.includes('conflict')))).toEqual([]);
    expect(await uncut(expr => page.evaluate(expr), cut)).toEqual([]);
    expect(errors).toEqual([]);
    await page.close();
  } finally {
    await browser.close();
    await server.stop();
  }
}, 60_000);
