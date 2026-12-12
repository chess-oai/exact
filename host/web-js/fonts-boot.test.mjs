// The JS target's declared fonts are `font-display: optional` faces
// (src/faces.rs): a face first needed while it still loads is never used on
// the page. On the clone (one Inter file, a face per weight) the faces past
// the one its preload served were fetched at their first use, inside a long
// first render, and served without a cache (conform's `no-store`) came too
// late: its names and tabs kept the fallback's width, where the wasm page,
// which waits up to 100 ms for its faces before its first render (glue.js
// prepareFonts), drew Inter. The JS page now does the same (build.mjs's
// main.js): every face starts loading before the first render, which waits
// for them up to 100 ms.
import { beforeAll, test, expect } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { extname, resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { webCompiler } from './module.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable } from '../../scripts/coverage.mjs';
import { warmRustRenderer } from './rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.ttf': 'font/ttf', '.wasm': 'application/wasm' };

beforeAll(warmRustRenderer, 1_800_000);

// `how`: Bun's renderer over an app of its own, or the render host (`rust`) over Caltrain with this contract.
async function built(contract, faces, picture, files = {}, how = 'js') {
  const dir = mkdtempSync(resolve(root, 'target/fonts-boot-test-'));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Fonts Boot Test', app: { id: 'test.fontsboot', name: 'Fonts Boot Test' }, host: { web: {} } }));
  mkdirSync(resolve(dir, 'assets'));
  if (faces) cpSync(resolve(root, 'host/apple/tests/fonts/InterVariable.ttf'), resolve(dir, 'assets/InterVariable.ttf'));
  if (picture) writeFileSync(resolve(dir, 'assets/icon.png'), Buffer.from(picture, 'base64'));
  writeFileSync(resolve(dir, 'app.contract'), contract);
  for (const [path, body] of Object.entries(files)) { mkdirSync(resolve(dir, path, '..'), { recursive: true }); writeFileSync(resolve(dir, path), body); }
  const app = how === 'rust' ? ['caltrain', '--contract', resolve(dir, 'app.contract'), '--render', 'rust'] : ['fonts-boot-test'];
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', ...app, '--out', resolve(dir, 'dist')], {
    cwd: root, env: how === 'rust' ? process.env : { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
  return dir;
}

// `hold`, when given, is a promise the responses of one kind wait for: the fonts', unless `held` names another.
function serve(dir, hold, held = '.ttf') {
  return Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(req) {
    let path = new URL(req.url).pathname;
    if (path.endsWith('/')) path += 'index.html';
    const file = Bun.file(resolve(dir, 'dist', '.' + path));
    if (!(await file.exists())) return new Response('', { status: 404 });
    if (extname(path) === held && hold) await hold;
    return new Response(file, { headers: { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream', 'cache-control': 'no-store' } });
  } });
}

// When each face's load began and settled, and when the root got its first
// node, from the page's own clock.
const watch = () => {
  globalThis.__fonts = { loads: [], mounted: null, early: null };
  // `globalThis.exact` as last seen before the runtime's state (the font
  // wait): its `ready` must be a promise the boot settles.
  const look = setInterval(() => {
    const x = globalThis.exact;
    if (x && !x.state) {
      __fonts.early = { ready: typeof x.ready?.then };
      if (x.ready?.then && !x.ready.watched) { x.ready.watched = true; x.ready.then(() => { __fonts.readyAt = performance.now(); }); }
    }
    if (x?.state) clearInterval(look);
  }, 1);
  const load = FontFace.prototype.load;
  FontFace.prototype.load = function () {
    const row = { weight: this.weight, began: performance.now(), done: null };
    __fonts.loads.push(row);
    return load.call(this).finally(() => { row.done = performance.now(); });
  };
  new MutationObserver((_, o) => {
    const el = document.getElementById('exact-root');
    if (el?.firstElementChild) { __fonts.mounted = performance.now(); o.disconnect(); }
  }).observe(document, { childList: true, subtree: true });
};

const INTER = [
  'font "Inter"',
  '  400 = "assets/InterVariable.ttf"',
  '  600 = "assets/InterVariable.ttf"',
  '  700 = "assets/InterVariable.ttf"',
  'component App',
  '  view',
  '    column',
  '      text "EXACT" font-family="Inter" font-size=24',
  '      text "EXACT EXACT" testId="word" font-family="Inter" font-size=24 font-weight=600',
  '',
].join('\n');

test('every declared face starts loading before the first render, which waits for them up to 100 ms', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built(INTER, true);
  let browser, fast, slow;
  try {
    browser = await suiteBrowser();
    // Served at once: each face is loaded before the root's first node, and
    // the word draws in Inter (a canvas measures the same face; the fallback
    // is wider apart).
    fast = serve(dir, null);
    let page = await browser.newPage();
    await page.addInitScript(watch);
    await page.goto(fast.url.href);
    await page.waitForSelector('[data-testid="word"]');
    const quick = await page.evaluate(() => {
      const el = document.querySelector('[data-testid="word"]'), s = getComputedStyle(el), range = document.createRange();
      range.selectNodeContents(el);
      const ctx = document.createElement('canvas').getContext('2d');
      ctx.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily.split(',')[0]}`;
      const face = ctx.measureText(el.textContent).width;
      ctx.font = `${s.fontWeight} ${s.fontSize} system-ui`;
      return { ...__fonts, shown: range.getBoundingClientRect().width, face, fallback: ctx.measureText(el.textContent).width };
    });
    // One variable file pinned at 400, 600 and 700 is one face over 400–700
    // (LLP 1019 D2, bafdeea824): loaded once.
    expect(quick.loads.map(l => l.weight).sort()).toEqual(['400 700']);
    // Each face loaded before the first node, and the word is drawn in it;
    // or the 100 ms ran out first (a busy machine), and the first node waited
    // for them.
    const began = Math.min(...quick.loads.map(l => l.began));
    if (quick.loads.every(l => l.done != null && l.done <= quick.mounted)) {
      expect(Math.abs(quick.face - quick.fallback)).toBeGreaterThan(2);
      expect(Math.abs(quick.shown - quick.face)).toBeLessThan(0.5);
    } else expect(quick.mounted - began).toBeGreaterThanOrEqual(95);
    await page.close();
    // A font file that never comes in time: the first render waits about
    // 100 ms after the loads begin, not for the file.
    let release;
    slow = serve(dir, new Promise(r => { release = r; }));
    // Its own context: no font the first page loaded is in its memory.
    page = await (await browser.newContext()).newPage();
    // An early `globalThis.exact`, as the TypeScript data module makes one
    // before the runtime boots (ts-data.js).
    await page.addInitScript(() => { globalThis.exact = { early: true }; });
    await page.addInitScript(watch);
    await page.goto(slow.url.href);
    // The font file held until the page has rendered: it rendered without
    // it, about 100 ms after the loads began.
    await page.waitForSelector('[data-testid="word"]');
    const late = await page.evaluate(() => __fonts);
    release();
    const start = Math.min(...late.loads.map(l => l.began));
    expect(late.loads.every(l => l.done == null || l.done > late.mounted)).toBe(true);
    expect(late.mounted - start).toBeGreaterThanOrEqual(95);
    // A reader finding the early `globalThis.exact` meanwhile waited on a
    // `ready` the boot settled, once it had rendered.
    expect(late.early?.ready).toBe('function');
    expect(late.readyAt).toBeGreaterThanOrEqual(late.mounted);
  } finally { await browser?.close(); fast?.stop(true); slow?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

test('a page with no declared fonts loads none', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built('component App\n  view\n    text "hello" testId="word"\n', false);
  let browser, server;
  try {
    browser = await suiteBrowser();
    server = serve(dir, null);
    const page = await browser.newPage();
    await page.addInitScript(watch);
    await page.goto(server.url.href);
    await page.waitForSelector('[data-testid="word"]');
    expect((await page.evaluate(() => __fonts)).loads).toEqual([]);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// GitHub #3490. A rendered page's runtime replaces the page's sheet with the plan's before its first render, here
// after the page has loaded (`activate=idle`). The faces are in neither sheet (build.mjs `faces`): a face the plan's
// sheet declared would be a new one at the swap, and Chromium would ask for its file again. Text painted in the font
// would then fall back where a host revalidates the file or sends it uncached, and text painted in the fallback, its
// file late, would turn to the font where the file is cached. Two of the column's paddings keep comments whose
// braces open and close no rule, one of which reads as a face's rule: the build takes only the sheet's `@font-face`
// rules for faces, and the plan's sheet holds the column's rule, the third padding with it.
const SWAPPED = [
  'font "Inter" = "assets/InterVariable.ttf"',
  'routes nav',
  '  home "/" render=build activate=idle',
  'component App',
  '  view',
  '    column font-family="Inter" padding-top="8px" padding-left="env(safe-area-inset-left, 8px /* @font-face{ */)" padding-right="env(safe-area-inset-right, 8px /* }}@font-face{} */)"',
  '      text "Find a name" role="heading" aria-level=1',
  '      text "below" testId="below"',
  '',
].join('\n');

for (const how of ['js', 'rust']) test(`the sheet swap of a page ${how === 'js' ? "Bun's renderer" : 'the render host'} served asks for no font again and leaves its text in the font it painted`, async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built(SWAPPED, true, undefined, {}, how);
  // The font is served under `cache`, with an entity tag a revalidation gets a 304 for, once `held` settles.
  let cache, held, asked;
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(req) {
    let path = new URL(req.url).pathname;
    if (path.endsWith('/')) path += 'index.html';
    // Caltrain's build copies Caltrain's assets, so there the font is the fixture's own file.
    const font = extname(path) === '.ttf', file = Bun.file(resolve(dir, font && how === 'rust' ? '.' : 'dist', '.' + path));
    if (!(await file.exists())) return new Response('', { status: 404 });
    const headers = { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream', etag: '"1"', 'cache-control': font ? cache : 'no-store' };
    const status = font && req.headers.get('if-none-match') === headers.etag ? 304 : 200;
    if (font) { asked.push(status); await held; }
    return new Response(status === 304 ? null : file, { status, headers });
  } });
  try {
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      try {
        // `late`: the font's file comes only once the page has painted, so its text is the fallback's for this view.
        // In WebKit, holding the file past the optional block period sets the plan face's status to `error` (rAF waits
        // on the held load there, so poll on a timer); boot deletes errored face rules and holds their slots with
        // failed buffer-backed `FontFace` stubs before swapping sheets (#3657).
        for (const [policy, late] of [['public, max-age=0, must-revalidate', false], ['no-store', false], ['public, max-age=31536000, immutable', true]]) {
          let release;
          cache = policy; asked = []; held = late ? new Promise(r => { release = r; }) : null;
          const page = await browser.newPage();
          // Where the heading's text and the line after it are laid out, now and at the page's load.
          await page.addInitScript(() => {
            globalThis.__laid = () => {
              const range = document.createRange();
              range.selectNodeContents(document.querySelector('h1'));
              const { width, left, top } = range.getBoundingClientRect();
              return { width, left, top, below: document.querySelector('[data-testid="below"]').getBoundingClientRect().top };
            };
            addEventListener('load', () => { globalThis.__loaded = { ...__laid(), sheet: !!document.querySelector('style[data-exact-page]') }; });
            // Whether every face the page declares had loaded by the first frame that holds the heading.
            requestAnimationFrame(function first() {
              if (document.querySelector('h1')) globalThis.__faced = [...document.fonts].every(face => face.status === 'loaded');
              else requestAnimationFrame(first);
            });
          });
          const frames = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
          const loading = page.goto(server.url.href);
          if (late) {
            await page.waitForSelector('h1');
            if (engine === 'webkit') await page.waitForFunction(() => [...document.fonts].some(f => /^"?ExactPlanStack\d+"?$/.test(f.family) && f.status === 'error'), null, { polling: 50 });
            else await frames();
            release();
          }
          await loading;
          await page.waitForFunction(() => globalThis.exact?.views); // the first render stands, after the swap
          await frames();
          const { loaded, after, sheet, faced, padding } = await page.evaluate(() => ({ loaded: __loaded, after: __laid(), sheet: !!document.querySelector('style[data-exact-page]'), faced: __faced,
            padding: getComputedStyle(document.querySelector('h1').parentElement).paddingTop }));
          // The page's sheet stood at the load and is gone: the swap fell between the two readings.
          expect({ engine, policy, loaded: loaded.sheet, after: sheet, asked, padding }).toEqual({ engine, policy, loaded: true, after: false, asked: [200], padding: '8px' });
          delete loaded.sheet;
          expect({ engine, policy, ...after }).toEqual({ engine, policy, ...loaded });
          // The heading is as wide as in a face the test loads itself where the file came at once, and not where a
          // late file left the fallback painted: a page that kept the preload and lost its faces would paint the
          // fallback in every case. A file that came at once and still after the heading's first frame, as on a busy
          // machine, may leave the fallback too (`font-display: optional`), so that page view says nothing.
          if (!late && !faced) { await page.close(); continue; }
          const inFont = Math.abs(loaded.width - await page.evaluate(async () => {
            const heading = document.querySelector('h1'), style = getComputedStyle(heading), ctx = document.createElement('canvas').getContext('2d');
            document.fonts.add(await new FontFace('probe', `url(${document.querySelector('link[as="font"]').href})`, { weight: '100 900' }).load());
            ctx.font = `${style.fontWeight} ${style.fontSize} probe`;
            return ctx.measureText(heading.textContent).width;
          })) <= 2;
          expect({ engine, policy, inFont }).toEqual({ engine, policy, inFont: !late });
          await page.close();
        }
      } finally { await browser.close(); }
    }
  } finally { server.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 180000);

// What a page does once whatever its state runs ahead of the first render (mount.js `ahead`): the first `Intl` read
// (`exactTime`'s place) and the safe-area probe (`exactViewport`'s insets). A tinted picture asks for none: the build
// names the classes that tint (symbols.rs `Sheet`), so no sheet's rules are scanned for them.
const ONCE = [
  'routes nav',
  '  home "/" render=build activate=idle',
  'shape Time',
  '  timeZone: string',
  'shape Viewport',
  '  width: number',
  '  safeAreaTop: number',
  'component App',
  '  resource time = exactTime() as shape Time',
  '  resource viewport = exactViewport() as shape Viewport',
  '  view',
  '    column',
  '      text time.timeZone testId="zone"',
  '      text `${viewport.safeAreaTop}` testId="inset"',
  '      image "assets/icon.png" -exact-tint-color="currentcolor" width=16 height=16 alt=""',
  '',
].join('\n');
const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

// Each piece as it runs, a task as it is posted (`post`) and as it starts (`task`), and the first render's first
// write (`mount`, which finds the root first). The first render reads the probe before that, for every reader of
// `exactViewport` its boot answers (facts.js `viewport`).
const order = () => {
  const log = (globalThis.__order = []);
  const options = Intl.DateTimeFormat.prototype.resolvedOptions;
  Intl.DateTimeFormat.prototype.resolvedOptions = function () { log.push('intl'); return options.call(this); };
  // A scan of a sheet for the rules that tint would read each rule's selector.
  const selector = Object.getOwnPropertyDescriptor(CSSStyleRule.prototype, 'selectorText');
  Object.defineProperty(CSSStyleRule.prototype, 'selectorText', { ...selector, get() { log.push('scan'); return selector.get.call(this); } });
  const computed = globalThis.getComputedStyle;
  globalThis.getComputedStyle = (e, ...rest) => { if (e.style?.cssText.includes('safe-area')) log.push('probe'); return computed(e, ...rest); };
  const post = scheduler.postTask;
  scheduler.postTask = function (f, o) { log.push('post'); return post.call(this, () => { log.push('task'); return f(); }, o); };
  const byId = Document.prototype.getElementById;
  Document.prototype.getElementById = function (id) { if (id === 'exact-root') log.push('mount'); return byId.call(this, id); };
};

// What ran before the first render's `mount`, a run of one step as one, and the distinct steps after it. `early` runs
// in the page before its own scripts.
async function steps(browser, url, early = () => {}) {
  const page = await browser.newPage();
  await page.addInitScript(order);
  await page.addInitScript(early);
  await page.goto(url);
  await page.waitForFunction(() => globalThis.exact?.views); // the entry's, once the first render stands
  const log = await page.evaluate(() => __order);
  await page.close();
  const at = log.indexOf('mount'), runs = list => list.filter((step, i) => step !== list[i - 1]);
  return { before: runs(log.slice(0, at)), after: [...new Set(log.slice(at + 1))].sort() };
}

test("a page's one-time work runs in a task before the first render's, and in the first render under the agent", async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built(ONCE, false, PIXEL);
  let browser, server;
  try {
    browser = await suiteBrowser();
    server = serve(dir, null);
    // Each piece once and in order, then a task of its own for the first render. No sheet is scanned.
    const reader = await steps(browser, server.url.href);
    expect(reader.before).toEqual(['intl', 'probe', 'post', 'task', 'probe']);
    expect(reader.after).not.toContain('scan');
    // Under the agent the first render is the entry's own task, and does that work itself (the place is the drive's).
    const agent = await steps(browser, server.url.href + '?agent');
    expect(agent.before).toEqual(['probe']);
    expect(agent.after).not.toContain('scan');
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// GitHub #2652. A plan that reads the viewport reads the keyboard's height as it starts (facts.js `layoutFacts`), which
// brings layout up to date: after a served page's sheet is swapped for the plan's, that is the whole page's restyle.
// The read is made once ahead, so the restyle is that task's and the first render's own read finds it done.
const KEYS = [
  'routes nav',
  '  home "/" render=build activate=idle',
  'shape Viewport',
  '  width: number',
  'component App',
  '  resource viewport = exactViewport() as shape Viewport',
  '  view',
  '    text `${viewport.width}` testId="width"',
  '',
].join('\n');

test("a page that reads the viewport reads the keyboard's height in a task before the first render's", async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built(KEYS, false, null);
  let browser, server;
  try {
    browser = await suiteBrowser();
    server = serve(dir, null);
    const reader = await steps(browser, server.url.href, () => {
      const height = Object.getOwnPropertyDescriptor(VisualViewport.prototype, 'height');
      Object.defineProperty(VisualViewport.prototype, 'height', { ...height, get() { __order.push('keys'); return height.get.call(this); } });
    });
    expect(reader.before).toEqual(['keys', 'post', 'task', 'keys']);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// A page whose language tables are files stops waiting for its sheet at the language deadline, which an entry that
// runs late finds already past (language-assets.js `launchLanguage`). The one-time work keeps its own task then.
test("a page past its language deadline does its one-time work in a task before the first render's", async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  // Tables large enough that the build keeps them out of the plan (content-names.mjs `splitLanguages`).
  const padding = createHash('shake256', { outputLength: 12000 }).update('padding').digest('hex');
  const tables = Object.fromEntries(['en', 'de'].map(lang => [`strings/${lang}.json`, JSON.stringify({ hello: lang, padding })]));
  const dir = await built(ONCE + '      text t("hello")\n      text t("padding")\n', false, PIXEL, tables);
  let browser, server, release;
  try {
    browser = await suiteBrowser();
    server = serve(dir, new Promise(r => { release = r; }), '.css');
    const late = await steps(browser, server.url.href, () => { globalThis.exact = { get languageDeadline() { return 0; }, set languageDeadline(at) {} }; });
    // The first render's task reads the place again for its language, which costs little after the first read.
    expect(late.before).toEqual(['intl', 'probe', 'post', 'task', 'intl']);
    expect(late.after).not.toContain('scan');
  } finally { release?.(); await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// GitHub #3007. A component the boot reaches after it has written asks its `exactViewport` and `exactPage` then: here
// `Facts`, after the width the page was rendered at (390) is written as the window's.
const READERS = [
  'shape Viewport',
  '  width: number',
  '  keyboardHeight: number',
  'shape Page',
  '  visibilityState: string',
  'routes nav',
  '  home "/" render=build activate=idle',
  'component App',
  '  resource vp = exactViewport() as shape Viewport',
  '  view',
  '    column',
  '      text `${vp.width}` testId="width"',
  '      for i in range(300) key=i',
  '        row',
  '          text `${i}`',
  '      Facts()',
  'component Facts',
  '  resource vp = exactViewport() as shape Viewport',
  '  resource page = exactPage() as shape Page',
  '  view',
  '    text `${vp.keyboardHeight} ${page.visibilityState}` testId="facts"',
  '',
].join('\n');

// `__forced`: each read of the page's layout that follows a write to the document in its own run of script. Such a
// read brings style and layout up to date with the write, and the browser makes no pass of its own before the run
// ends, at the microtask checkpoint that empties `written`.
const forcedReads = () => {
  const forced = (globalThis.__forced = []), writes = new MutationObserver(() => {});
  writes.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  let written = 0;
  const read = name => {
    if (!written && writes.takeRecords().length) queueMicrotask(() => { written = 0; writes.takeRecords(); });
    else if (!written) return;
    written++;
    forced.push(name);
  };
  const computed = globalThis.getComputedStyle;
  globalThis.getComputedStyle = function (...rest) { read('getComputedStyle'); return computed.apply(this, rest); };
  for (const [owner, name] of [[globalThis, 'innerWidth'], [globalThis, 'innerHeight'], [Element.prototype, 'clientHeight'], [VisualViewport.prototype, 'height'], [VisualViewport.prototype, 'offsetTop']]) {
    const property = Object.getOwnPropertyDescriptor(owner, name);
    Object.defineProperty(owner, name, { ...property, get() { read(name); return property.get.call(this); } });
  }
};

// `fitted`: the root says `resizes-content`, so the entry fits it to the visual viewport, a write, before anything else.
for (const fitted of [false, true]) test(`the boot answers its viewport and page readers from the layout read before its first write${fitted ? ', a fitted root\'s included' : ''}`, async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = await built(fitted ? READERS.replace('    column\n', '    column interactive-widget="resizes-content"\n') : READERS, false);
  let server;
  try {
    server = serve(dir, null);
    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      try {
        // `refused`: the document's last element is not the plan's, so the boot refuses to adopt it and builds afresh.
        // `keys`: what the keyboard covers of the visual viewport as the page boots, which the fit marks on the root.
        // `folded`: two viewport segments that only CSS tells of, which the page reads from a probe it writes for each
        // (environment.js `foldRects`): once, before the fit, whose own four reads then follow the probe's write and
        // none a write of the boot's. Chromium emulates the fold.
        for (const { refused = false, keys = 0, folded = false } of fitted ? [{}, { keys: 300 }, { folded: true }] : [{}, { refused: true }]) {
          if (folded && engine !== 'chromium') continue;
          const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
          if (folded) {
            await (await page.context().newCDPSession(page)).send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 720, deviceScaleFactor: 1, mobile: false, displayFeature: { orientation: 'vertical', offset: 630, maskLength: 20 } });
            await page.addInitScript(() => Object.defineProperty(window, 'viewport', { get: () => undefined }));
          }
          await page.addInitScript(keys => {
            const height = Object.getOwnPropertyDescriptor(VisualViewport.prototype, 'height');
            if (keys) Object.defineProperty(VisualViewport.prototype, 'height', { ...height, get() { return height.get.call(this) - keys; } });
          }, keys);
          await page.addInitScript(forcedReads);
          if (refused) await page.route(server.url.href, async route => {
            const response = await route.fetch();
            route.fulfill({ response, body: (await response.text()).replace(/<div([^>]*data-testid="facts"[^>]*>[^<]*)<\/div>/, '<span$1</span>') });
          });
          await page.goto(server.url.href);
          await page.waitForFunction(() => globalThis.exact?.views);
          expect(await page.evaluate(() => ({
            forced: [...__forced],
            shown: ['width', 'facts'].map(id => document.querySelector(`[data-testid="${id}"]`).textContent),
            boot: exact.journal.map(line => / (adopted the document|adoption abandoned)/.exec(line)?.[1]).find(Boolean),
            above: document.getElementById('exact-root').hasAttribute('data-exact-above-keys'),
            segments: exact.fold.env()['horizontal-viewport-segments'],
          }))).toEqual({ forced: folded ? ['getComputedStyle', 'getComputedStyle', 'clientHeight', 'height', 'innerHeight', 'height'] : [], shown: ['1280', `${keys} visible`], boot: refused ? 'adoption abandoned' : 'adopted the document', above: keys > 0, segments: folded ? 2 : 1 });
          // Past the boot an answer reads the page: the window's new width.
          await page.setViewportSize({ width: 900, height: 720 });
          await page.waitForFunction(() => document.querySelector('[data-testid="width"]').textContent === '900');
          await page.close();
        }
      } finally { await browser.close(); }
    }
  } finally { server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 180000);
