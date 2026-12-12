import { expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { rootOf, tokens } from './page-style.mjs';
import { renderedPages } from './rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const target = resolve(process.env.CARGO_TARGET_DIR ?? resolve(root, 'target'));

async function start(command, cwd) {
  const child = Bun.spawn(command, { cwd, stdout: 'pipe', stderr: 'pipe' });
  const errors = new Response(child.stderr).text();
  const lines = createInterface({ input: (await import('node:stream')).Readable.fromWeb(child.stdout) });
  const ready = new Promise((ready, failed) => {
    lines.on('line', line => { const url = /http:\/\/[^/]+\//.exec(line)?.[0]; if (url) ready(url); });
    child.exited.then(async () => failed(new Error(`renderer ended before listening: ${await errors}`)));
  });
  return { url: await ready, async close() { child.kill('SIGTERM'); await child.exited; lines.close(); } };
}

// LLP 1048.007 D10, host/render and host/web-js/render.mjs: named answers load with the runtime.
test.each(['rust', 'js'])('%s document pages defer large answers and recover after eviction', async how => {
  const dir = mkdtempSync(resolve(root, 'target/document-checkpoints-'));
  let server, browser;
  try {
    const source = resolve(dir, 'app.contract'), dist = resolve(dir, 'dist');
    writeFileSync(source, `shape Departure
  id: string
  train: number
  service: string
  headsign: string
  at: number

routes nav
  home "/" render=request
  small "/small" render=request
  cached "/cached" render=cached
  built "/built" render=build
  idle "/idle" render=request activate=idle
  fill "/fill/:id" render=request

component App
  state n = 0
  resource items = board("mv", "north", top(nav).name == "small" ? 1787961600000 : 1787875200000) as shape Departure[]
  action more
    n = n + 1
  view
    main
      button press=more testId="more"
        text \`pressed \${n}\`
      for it in items key=it.id
        text it.service testId=\`item-\${it.id}\`
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'caltrain', '--contract', source, '--out', dist, '--render', how], { cwd: root, stdout: 'pipe', stderr: 'pipe' });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    expect(readFileSync(resolve(dist, 'built/index.html'), 'utf8')).not.toContain('data-src=');
    // The internal builder leaves the receipt to its caller; serve uses it to identify the JS target.
    if (how === 'js') writeFileSync(resolve(dist, '.exact-build.json'), JSON.stringify({ target: 'js' }));
    const command = how === 'rust'
      ? [resolve(target, 'host-dev', process.platform === 'win32' ? 'caltrain-render.exe' : 'caltrain-render'), '--serve', dist, '--port', '0']
      : [process.execPath, resolve(root, 'host/web/serve.mjs'), dist, '--loopback', '--port', '0'];
    server = await start(command, root);
    // A page made per request holds no element with a tag or an attribute the sheet was cut for (LLP 1047.003 D1).
    const cut = new Set(JSON.parse(readFileSync(resolve(dist, '.gen/sheet-cut.json'), 'utf8')));
    expect(cut.size).toBeGreaterThan(0);
    const get = async path => {
      const response = await fetch(new URL(path, server.url));
      expect(response.status).toBe(200);
      const html = await response.text();
      expect([path, [...tokens(rootOf(html))].filter(t => cut.has(t))]).toEqual([path, []]);
      return html;
    };
    const checkpoint = html => /<script type="application\/vnd\.exact\.checkpoint"([^>]*)>([^<]*)<\/script>/.exec(html);
    const src = html => /data-src="([^"]+)"/.exec(checkpoint(html)[1])?.[1];
    for (const path of ['/small', '/idle']) {
      const html = await get(path);
      expect(src(html)).toBeUndefined();
      expect(JSON.parse(checkpoint(html)[2]).answers.length).toBeGreaterThan(0);
    }
    for (const path of ['/', '/cached']) {
      const html = await get(path), named = src(html);
      expect(named).toMatch(/^\/\.exact\/checkpoint\/[0-9a-f]{32}\.json$/);
      expect(checkpoint(html)[2]).toBe('');
      const answers = await fetch(new URL(named, server.url));
      expect([answers.status, answers.headers.get('content-type'), answers.headers.get('cache-control')])
        .toEqual([200, 'application/json', 'private, max-age=3600, immutable']);
      expect((await answers.json()).location).toBe(path);
    }
    browser = await suiteBrowser();
    for (const kept of [true, false]) {
      const tab = await browser.newPage({ viewport: { width: 390, height: 800 } });
      await tab.goto(server.url);
      const named = await tab.evaluate(() => {
        const c = document.querySelector('script[type="application/vnd.exact.checkpoint"]'), items = [...document.querySelectorAll('[data-testid^="item-"]')];
        for (const item of items) item.$mark = true;
        return [c.dataset.src, c.textContent, !!globalThis.exact?.ready, items.map(item => item.dataset.testid)];
      });
      expect(named[0]).toMatch(/^\/\.exact\/checkpoint\/[0-9a-f]{32}\.json$/);
      expect(named.slice(1, 3)).toEqual(['', false]);
      if (!kept) {
        for (let i = 0; i < 513; i++) await get(`/fill/${i}`);
        const gone = await fetch(new URL(named[0], server.url));
        expect([gone.status, gone.headers.get('cache-control'), await gone.text()])
          .toEqual([404, 'no-store', 'These answers are no longer kept; the page builds itself afresh.\n']);
      }
      await tab.click('[data-testid="more"]');
      // Kept, the answers fill the checkpoint and the page adopts its document. Evicted, the page is built afresh and
      // asks its source again: each item is there once, in a new element.
      await tab.waitForFunction(kept => kept ? document.querySelector('[data-testid="more"]')?.textContent === 'pressed 1'
        : globalThis.exact?.journal?.some(line => line.includes(' boot: ')) && document.querySelector('[data-testid^="item-"]'), kept, { timeout: 10000 });
      expect(await tab.evaluate(() => {
        const items = [...document.querySelectorAll('[data-testid^="item-"]')];
        return [items.map(item => item.dataset.testid), items.filter(item => item.$mark).length, document.querySelector('script[type="application/vnd.exact.checkpoint"]').textContent !== ''];
      })).toEqual([named[3], kept ? named[3].length : 0, kept]);
      await tab.close();
    }
  } finally {
    await browser?.close(); await server?.close(); rmSync(dir, { recursive: true, force: true });
  }
}, 600000);

test('the wasm document entry fetches named answers on intent and leaves missing answers empty', async () => {
  const html = `<!doctype html><div id="exact-root"><button data-view="1" data-exact-on="press">Act</button></div>
    <script type="application/vnd.exact.checkpoint" data-activate="interaction" data-digest="digest" data-src="/answers"></script>
    <script type="module" src="/document-glue.js"></script>`;
  const glue = readFileSync(resolve(root, 'host/web/document-glue.js'), 'utf8');
  const runtime = `const page = exact.documentPage; await page.answers; globalThis.checkpoint = page.checkpoint;`;
  let fetched = 0, kept = true;
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    switch (new URL(req.url).pathname) {
      case '/': return new Response(html, { headers: { 'content-type': 'text/html' } });
      case '/document-glue.js': return new Response(glue, { headers: { 'content-type': 'text/javascript' } });
      case '/glue.js': return new Response(runtime, { headers: { 'content-type': 'text/javascript' } });
      case '/answers': fetched++; return new Response(kept ? '{}' : 'gone', { status: kept ? 200 : 404 });
      default: return new Response('', { status: 404 });
    }
  } });
  const browser = await suiteBrowser();
  try {
    for (kept of [true, false]) {
      const tab = await browser.newPage();
      await tab.goto(server.url.href);
      await tab.waitForFunction(() => !!globalThis.exact?.documentPage);
      const before = fetched;
      expect(before).toBe(kept ? 0 : 1);
      expect(await tab.evaluate(() => globalThis.checkpoint)).toBeUndefined();
      await tab.click('button');
      await tab.waitForFunction(() => globalThis.checkpoint !== undefined);
      expect(fetched).toBe(before + 1);
      expect(await tab.evaluate(() => globalThis.checkpoint)).toBe(kept ? 'digest\n{}' : '');
      await tab.close();
    }
  } finally { await browser.close(); server.stop(true); }
});

test('the wasm document entry preloads a deferred checkpoint’s data module before the runtime loads', async () => {
  const html = `<!doctype html><div id="exact-root"><button data-view="1" data-exact-on="press">Act</button></div>
    <script type="application/vnd.exact.checkpoint" data-activate="interaction" data-src="/answers"></script>
    <script type="module" src="/document-glue.js"></script>`;
  const glue = readFileSync(resolve(root, 'host/web/document-glue.js'), 'utf8');
  const checkpoint = JSON.stringify({ logic: 'data', answers: ['x'.repeat(1025)] });
  let releaseAnswers, releaseRuntime;
  const answers = new Promise(resolve => { releaseAnswers = resolve; });
  const runtime = new Promise(resolve => { releaseRuntime = resolve; });
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
    switch (new URL(req.url).pathname) {
      case '/': return new Response(html, { headers: { 'content-type': 'text/html' } });
      case '/document-glue.js': return new Response(glue, { headers: { 'content-type': 'text/javascript' } });
      case '/answers': await answers; return new Response(checkpoint, { headers: { 'content-type': 'application/json' } });
      case '/glue.js': await runtime; return new Response('globalThis.runtimeLoaded = true;', { headers: { 'content-type': 'text/javascript' } });
      case '/app.wasm': await runtime; return new Response(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]), { headers: { 'content-type': 'application/wasm' } });
      default: return new Response('', { headers: { 'content-type': 'text/javascript' } });
    }
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const tab = await browser.newPage();
    await tab.goto(server.url.href);
    await tab.waitForFunction(() => !!globalThis.exact?.documentPage);
    expect(await tab.locator('link[rel="preload"],link[rel="modulepreload"]').count()).toBe(0);
    const started = Promise.all(['/answers', '/app.wasm', '/navigation.js', '/glue.js'].map(path =>
      tab.waitForRequest(request => new URL(request.url()).pathname === path)));
    await tab.click('button');
    await started;
    expect(await tab.evaluate(() => document.querySelector('script[type="application/vnd.exact.checkpoint"]').textContent)).toBe('');
    releaseAnswers();
    const preloads = await tab.evaluate(async () => {
      await exact.documentPage.answers;
      return [...document.querySelectorAll('link[rel="preload"],link[rel="modulepreload"]')].map(link => new URL(link.href).pathname);
    });
    expect(preloads).toEqual(expect.arrayContaining(['/app.wasm', '/navigation.js', '/input-glue.js', '/timer-glue.js', '/module-glue.js', '/http-body.js']));
    await tab.waitForFunction(() => document.querySelector('link[href$="module-prelude.js"]') && document.querySelector('link[href$="module-binary.js"]'));
    expect(await tab.evaluate(() => globalThis.runtimeLoaded)).toBeUndefined();
    await tab.close();
  } finally {
    releaseAnswers(); releaseRuntime();
    await browser?.close(); server.stop(true);
  }
}, 60000);

test('production documents and deferred checkpoints omit signed intermediate URLs', async () => {
  const { renderer, deferredAnswers } = await import('./render.mjs');
  const dir = mkdtempSync(resolve(root, 'target/private-checkpoints-'));
  let requests = 0;
  const backend = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    requests++;
    const url = new URL(req.url);
    if (url.pathname === '/discover') return Response.json({url: new URL('/download?signature=private-credential', backend.url).href});
    expect(url.searchParams.get('signature')).toBe('private-credential');
    return Response.json({text: 'Summary only'});
  } });
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({name: 'Private Checkpoint', app: {id: 'test.private-checkpoint', name: 'Private Checkpoint'}, host: {web: {}}, rust: false}));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request activate=idle
  large "/large" render=request activate=interaction
shape Summary
  text: string
component App
  resource summary = summary(top(nav).name == "large") as shape Summary
  view
    text summary.text
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${backend.url.origin}';
export async function answer(name: string, args: unknown[]) {
  const {url} = await (await fetch('${backend.url}discover')).json();
  const {text} = await (await fetch(url)).json();
  return {text: args[0] ? text.repeat(200) : text};
}`);
    for (const production of [false, true]) {
      const dist = resolve(dir, production ? 'production' : 'development');
      const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'private-checkpoint', '--out', dist, '--render', 'js', ...(production ? ['--production'] : [])], {cwd: root, env: {...process.env, EXACT_APP_DIR: dir}, stdout: 'pipe', stderr: 'pipe'});
      const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
      expect(status, stdout + stderr).toBe(0);
      const render = renderer(dist); render.ahead = false;
      for (const path of ['/', '/large']) {
        const page = await render(path);
        expect(page.failed).toEqual([]);
        expect(page.html).toContain('Summary only');
        const match = /<script type="application\/vnd\.exact\.checkpoint"([^>]*)>([^<]*)<\/script>/.exec(page.html);
        const hash = /data-src="\/\.exact\/checkpoint\/([0-9a-f]+)\.json"/.exec(match[1])?.[1];
        expect(!!hash).toBe(path === '/large');
        const checkpoint = hash ? deferredAnswers(hash) : match[2];
        expect(checkpoint.includes('private-credential')).toBe(!production);
        expect(Object.hasOwn(JSON.parse(checkpoint), 'urls')).toBe(!production);
        if (production) expect(page.html).not.toContain('private-credential');
      }
    }
    expect(requests).toBe(8);
  } finally { backend.stop(true); rmSync(dir, {recursive: true, force: true}); }
}, 180_000);

test('checkpoint replay credits each captured press once', async () => {
  const checkpoint = readFileSync(resolve(root, 'host/web-js/page-checkpoint.js'), 'utf8');
  const modules = {
    '/page-checkpoint.js': checkpoint,
    '/web/faults.js': 'export const checkpointFaults = () => [];',
    '/mount.js': 'export const REPLAY_SITE = "data-exact-replay", Portals = undefined, documents = d => { globalThis.replay = () => d.early({ at: () => {}, done: () => {} }, document.body)(() => {}); };',
    '/focus.js': 'export const focusable = () => true, markOffered = () => {};',
    '/navigation.js': 'export const clickFromInput = (target, input) => credits.push(input), authoredHref = el => el.getAttribute("href");',
    '/clock.js': 'export const clock = {}, agentMode = () => false;',
    '/route-pattern.js': 'export const canonical = s => s, documentPath = s => s;',
    '/rt.js': 'export const say = () => {}, equal = Object.is;',
  };
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response('<button data-exact-on="press">Press</button>', { headers: { 'content-type': 'text/html' } });
    return new Response(modules[path], { status: modules[path] ? 200 : 404, headers: { 'content-type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.evaluate(async () => {
      await import('/page-checkpoint.js');
      const taps = [];
      globalThis.exact = { taps: () => taps };
      globalThis.credits = [];
      document.querySelector('button').onclick = event => {
        const tap = { type: 'click', target: event.currentTarget, event };
        taps.push(tap, { ...tap });
      };
    });
    await page.getByText('Press').click();
    await page.getByText('Press').click();
    expect(await page.evaluate(() => { replay(); return credits; })).toEqual([true, false, true, false]);
  } finally { await browser.close(); server.stop(true); }
});

test('a driven JS page opened without failFetch loads source schemas before checkpoint answers run', async () => {
  const { renderer } = await import('./render.mjs');
  const dir = mkdtempSync(resolve(root, 'target/checkpoint-schema-'));
  let server, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Schema', app: { id: 'test.schema', name: 'Schema' }, host: { web: {} }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request
shape Row
  label: string
component App
  state q = "a"
  resource row = feed(q) as shape Row else empty(label="WAIT")
  resource extra = feed("boot") as shape Row else empty(label="WAIT")
  action next
    q = "b"
  view
    main
      text (failed(row) ? "FAILED" : row.label) testId="label"
      text (failed(extra) ? "FAILED" : extra.label) testId="extra"
      button "Next" press=next testId="next"
`);
    writeFileSync(resolve(dir, 'app.ts'), 'export const grants = "";\nexport function answer() { return { label: "LIVE" }; }\n');
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'schema', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const render = renderer(dist); render.ahead = false;
    const rendered = await render('/');
    // Inject a checkpoint carrying a record `answer source` rule and its settled `row`, as a Rust render writes it,
    // leaving `extra` to ask `feed("boot")` at boot and `row` to ask `feed("b")` when `q` changes.
    const carried = JSON.stringify({
      location: '/', time: 0, logic: null, answers: [], urls: [], pending: [],
      faults: 'feed\t-\t-\t1\t1\t{"source":true,"answer":{"label":"OK"}}\t0\n',
      faultRows: [[['row', 'feed', ['a'], { r: ['OK'] }], null, false, false, false, false, null, false, true]],
    }).replace(/</g, '\\u003c');
    const html = rendered.html.replace(
      /(<script type="application\/vnd\.exact\.checkpoint"[^>]*>)[^<]*(<\/script>)/,
      `$1${carried}$2`,
    );
    const types = { js: 'text/javascript', css: 'text/css', json: 'application/json', html: 'text/html; charset=utf-8' };
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === '/') return new Response(html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
      const file = resolve(dist, path.slice(1)), ext = path.split('.').pop();
      return new Response(Bun.file(file), { headers: { 'content-type': types[ext] ?? 'application/octet-stream' } });
    } });
    browser = await suiteBrowser();
    const tab = await browser.newPage();
    await tab.goto(new URL('/?agent=1', server.url).href);
    await tab.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
    const before = await tab.evaluate(async () => ({
      label: document.querySelector('[data-testid="label"]')?.textContent,
      extra: document.querySelector('[data-testid="extra"]')?.textContent,
      state: await globalThis.exact.agentSettled({ op: 'state' }),
    }));
    expect([before.label, before.extra, before.state.failed]).toEqual(['OK', 'OK', undefined]);
    await tab.click('[data-testid="next"]');
    await tab.waitForFunction(() => globalThis.exact.journal.filter(l => l.includes('source answered (driver fixture): feed')).length >= 2);
    const after = await tab.evaluate(async () => ({
      label: document.querySelector('[data-testid="label"]')?.textContent,
      state: await globalThis.exact.agentSettled({ op: 'state' }),
    }));
    expect([after.label, after.state.failed]).toEqual(['OK', undefined]);
    await tab.close();
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 180_000);

const REBUILT_ROW = `routes nav
  home "/" render=build activate=idle
  many "/many" render=build activate=idle

shape Viewport
  width: number

component Page
  resource viewport = exactViewport() as shape Viewport
  state saved = 0
  state removed = 0
  action save
    saved = saved + 1
  action archive
    removed = removed + 1
  action deleteItem
    removed = removed + 10
  view
    column
      column
        for item in (top(nav).name == "many" ? range(128) : [0, 1e21]) key=item
          column
            button "Save" press=save testId="save"
            column blur=save
              input value="initial" testId="draft"
            link href="#home" testId="home-link"
              text (viewport.width < 640 ? "Home (served)" : "Home (client)")
            button "Delete" press=deleteItem testId="confirm"
            if item == 0 or viewport.width < 640
              column
                button "Archive" press=archive testId="confirm"
            else
              button "Delete" press=deleteItem testId="confirm"
      text \`\${saved}|\${removed}\` testId="result"
`;

test('a rebuilt waiting row replays only the same served control', async () => {
  await renderedPages(REBUILT_ROW, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const path = new URL(req.url).pathname;
      return path === '/' || path === '/many' ? new Response(html(path.slice(1)), { headers: { 'content-type': 'text/html' } })
        : new Response(Bun.file(resolve(dist, path.slice(1))));
    } });
    const browser = await suiteBrowser();
    try {
      const results = {};
      for (const mode of ['intact', 'swapped', 'duplicate', 'duplicate-at-capture', 'swapped-markers', 'changed-focus',
        'matched-focus', 'reattached', 'unchanged', 'many']) {
        const page = await browser.newPage({ viewport: { width: mode === 'unchanged' || mode === 'many' ? 390 : 800, height: 600 } });
        try {
          await page.addInitScript(mode => {
            document.addEventListener('readystatechange', () => {
              if (document.readyState !== 'interactive') return;
              // Leave the second row to a slice so the captured acts reach it first.
              const now = performance.now;
              let ms = now.call(performance);
              performance.now = () => ms += 100;
              const root = document.getElementById('exact-root');
              let afterBoot;
              const booted = new MutationObserver(() => {
                performance.now = now;
                afterBoot?.();
                booted.disconnect();
              });
              booted.observe(root, { attributeFilter: ['data-boot-ms'] });
              if (mode === 'many') {
                const drafts = [...root.querySelectorAll('[data-testid="draft"]')];
                const rows = new Set(drafts.map(e => e.parentElement.parentElement));
                const contains = Element.prototype.contains;
                let checks = 0;
                Element.prototype.contains = function (target) {
                  if (rows.has(this)) checks++;
                  return contains.call(this, target);
                };
                for (const draft of drafts) {
                  draft.value = 'queued draft';
                  draft.dispatchEvent(new Event('input', { bubbles: true }));
                }
                let replayed = 0;
                root.addEventListener('input', () => replayed++);
                afterBoot = () => {
                  Element.prototype.contains = contains;
                  globalThis.replayChecks = { checks, rows: rows.size, replayed,
                    draftsKept: drafts.every(e => e.isConnected && e.value === 'queued draft') };
                };
                return;
              }
              const second = name => document.querySelectorAll(`[data-testid="${name}"]`)[1];
              const save = second('save');
              const [, , remove, archive] = document.querySelectorAll('[data-testid="confirm"]');
              const draft = second('draft');
              globalThis.queuedControls = [save, archive, draft, second('home-link')];
              globalThis.servedControls = new Set(root.querySelectorAll('[data-exact-replay]'));
              globalThis.replayedEdits = [];
              globalThis.reconnectedClicks = 0;
              root.addEventListener('input', ({ target }) => {
                if (target !== draft) replayedEdits.push(target.value);
              });
              if (mode === 'changed-focus' || mode === 'duplicate-at-capture') archive.focus();
              else if (mode === 'matched-focus') save.focus();
              else second('home-link').focus();
              save.click();
              if (mode === 'duplicate-at-capture') archive.setAttribute('data-exact-replay', remove.getAttribute('data-exact-replay'));
              archive.click();
              draft.value = 'my draft';
              draft.dispatchEvent(new Event('input', { bubbles: true }));
              if (mode === 'swapped') {
                const place = document.createComment('');
                remove.replaceWith(place);
                archive.replaceWith(remove);
                place.replaceWith(archive);
              } else if (mode === 'duplicate') {
                archive.setAttribute('data-exact-replay', save.getAttribute('data-exact-replay'));
              } else if (mode === 'duplicate-at-capture') {
                remove.remove();
              } else if (mode === 'swapped-markers' || mode === 'changed-focus') {
                const site = archive.getAttribute('data-exact-replay');
                archive.setAttribute('data-exact-replay', remove.getAttribute('data-exact-replay'));
                remove.setAttribute('data-exact-replay', site);
              } else if (mode === 'reattached') {
                root.addEventListener('click', () => root.append(archive), { capture: true, once: true });
                archive.addEventListener('click', () => reconnectedClicks++);
              }
              globalThis.markerWrites = 0;
              new MutationObserver(records => markerWrites += records.length)
                .observe(root, { subtree: true, attributeFilter: ['data-exact-replay'] });
            });
          }, mode);
          await page.goto(new URL(mode === 'many' ? 'many' : '', server.url).href);
          await page.waitForFunction(() => globalThis.exact?.ready === true);
          if (mode === 'many') {
            const { checks, ...observed } = await page.evaluate(() => replayChecks);
            expect(checks).toBeLessThanOrEqual(observed.rows * 2);
            results.many = observed;
            continue;
          }
          results[mode] = await page.evaluate(() => ({
            result: document.querySelector('[data-testid="result"]').textContent,
            draft: document.querySelectorAll('[data-testid="draft"]')[1].value,
            edits: replayedEdits,
            focus: document.activeElement === document.body ? null : document.activeElement.textContent,
            detached: queuedControls.filter(control => !control.isConnected).length,
            reconnected: queuedControls[1].parentNode === document.getElementById('exact-root'),
            reconnectedClicks,
            markerWrites,
            replacementMarked: [...document.querySelectorAll('[data-exact-replay]')].some(control => !servedControls.has(control)),
            drops: exact.journal.filter(line => line.includes('an early') && line.includes('was dropped')).length,
          }));
          if (mode === 'changed-focus' || mode === 'duplicate-at-capture') {
            await page.keyboard.press('Enter');
            results[mode].afterEnter = await page.getByTestId('result').textContent();
          }
        } finally { await page.close(); }
      }
      const expected = { result: '1|0', draft: 'my draft', edits: ['my draft'], focus: 'Home (client)', detached: 4,
        reconnected: false, reconnectedClicks: 0, markerWrites: 0, replacementMarked: false, drops: 1 };
      expect(results).toEqual({
        intact: expected,
        swapped: expected,
        duplicate: { ...expected, result: '0|0', drops: 2 },
        'duplicate-at-capture': { ...expected, focus: null, afterEnter: '1|0' },
        'swapped-markers': expected,
        'changed-focus': { ...expected, focus: null, afterEnter: '1|0' },
        'matched-focus': { ...expected, focus: 'Save' },
        reattached: { ...expected, detached: 3, reconnected: true },
        unchanged: { ...expected, result: '1|1', edits: [], focus: 'Home (served)', detached: 0, drops: 0 },
        many: { rows: 128, replayed: 128, draftsKept: true },
      });
    } finally { await browser.close(); server.stop(true); }
  });
}, 240000);

test('a named checkpoint answering 200 with HTML boots afresh without leaving a page without languages inert', async () => {
  const { renderer } = await import('./render.mjs');
  const dir = mkdtempSync(resolve(root, 'target/html-checkpoint-'));
  let server, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'HtmlCheckpoint', app: { id: 'test.html-checkpoint', name: 'HtmlCheckpoint' }, host: { web: {} }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request activate=interaction

component App
  state n = 0
  resource payload = payload() as shape string
  action more
    n = n + 1
  view
    main
      button press=more testId="more"
        text \`pressed \${n}\`
      text payload testId="payload"
`);
    writeFileSync(resolve(dir, 'app.ts'), "export const grants = '';\nexport function answer() { return 'ok:' + 'x'.repeat(2048); }\n");
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'html-checkpoint', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const render = renderer(dist); render.ahead = false;
    const rendered = await render('/');
    const namedSrc = /data-src="([^"]+)"/.exec(rendered.html)?.[1];
    expect(namedSrc).toMatch(/^\/\.exact\/checkpoint\/[0-9a-f]{32}\.json$/);
    const types = { js: 'text/javascript', css: 'text/css', json: 'application/json', html: 'text/html; charset=utf-8' };
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === '/') return new Response(rendered.html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
      if (path === namedSrc) return new Response('<!doctype html><html><body>proxy fallback</body></html>', { status: 200, headers: { 'content-type': 'text/html' } });
      const file = resolve(dist, path.slice(1)), ext = path.split('.').pop();
      return new Response(Bun.file(file), { headers: { 'content-type': types[ext] ?? 'application/octet-stream' } });
    } });
    browser = await suiteBrowser();
    const tab = await browser.newPage();
    const pageErrors = [];
    tab.on('pageerror', e => pageErrors.push(String(e)));
    await tab.goto(server.url.href);
    await tab.click('[data-testid="more"]');
    await tab.waitForFunction(() => globalThis.exact?.ready === true && document.querySelector('[data-testid="payload"]')?.textContent?.length === 2051, null, { timeout: 10000 });
    await tab.click('[data-testid="more"]');
    await tab.waitForFunction(() => document.querySelector('[data-testid="more"]')?.textContent === 'pressed 1', null, { timeout: 5000 });
    const state = await tab.evaluate(() => ({
      button: document.querySelector('[data-testid="more"]')?.textContent,
      payloadLen: document.querySelector('[data-testid="payload"]')?.textContent?.length,
      unreadable: globalThis.exact.journal.some(l => l.includes("the checkpoint doesn't read")),
    }));
    expect([pageErrors, state]).toEqual([[], { button: 'pressed 1', payloadLen: 2051, unreadable: true }]);
    await tab.close();
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 180_000);

test('page-checkpoint and renderedAnswers rethrow intentional launchFaults and recover inline bad checkpoints', async () => {
  const dir = mkdtempSync(resolve(root, 'target/checkpoint-fault-unit-'));
  const saved = ['document', 'exact', 'fetch'].map(k => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  try {
    let checkpointRead, said = [], faultError = null;
    writeFileSync(resolve(dir, 'page-checkpoint.js'), readFileSync(resolve(root, 'host/web-js/page-checkpoint.js'), 'utf8').replace('../web/faults.js', './faults.js'));
    writeFileSync(resolve(dir, 'language-assets.js'), readFileSync(resolve(root, 'host/web-js/language-assets.js'), 'utf8'));
    writeFileSync(resolve(dir, 'faults.js'), 'export const checkpointFaults = () => { if (globalThis.__testFault) throw globalThis.__testFault; return []; };');
    writeFileSync(resolve(dir, 'navigation.js'), 'export const authoredHref = () => null, clickFromInput = () => {};');
    writeFileSync(resolve(dir, 'focus.js'), 'export const focusable = () => false, markOffered = () => {};');
    writeFileSync(resolve(dir, 'route-pattern.js'), 'export const canonical = s => s, documentPath = s => s;');
    writeFileSync(resolve(dir, 'clock.js'), 'export const clock = { now: 0 }, agentMode = () => true;');
    writeFileSync(resolve(dir, 'rt.js'), 'export const Chosen = {}, strings = () => {}, locale = () => "en", commit = f => f(), stood = () => {}, say = m => globalThis.__testSaid.push(m), inflight = { n: 0 }, journal = [], resolvedLocale = () => "en", W = () => {}, R = () => {}, Resources = [];');
    writeFileSync(resolve(dir, 'strings.js'), 'export const LocaleSlot = {};');
    writeFileSync(resolve(dir, 'fetch-table.js'), 'export const fetchTable = () => Promise.resolve({});');
    writeFileSync(resolve(dir, 'mount.js'), 'let reader; export const REPLAY_SITE = "data-exact-replay", Portals = undefined, adoptAll = () => {}, documents = d => { reader = d; globalThis.__testReader = d; }, checkpoint = strict => reader.read(strict);');

    globalThis.__testSaid = said;
    const el = { dataset: { src: '/answers.json' }, textContent: '<!doctype html>' };
    globalThis.document = { querySelector: () => el, documentElement: { lang: 'en' } };
    await import(resolve(dir, 'page-checkpoint.js'));
    const { renderedAnswers } = await import(resolve(dir, 'language-assets.js'));
    checkpointRead = globalThis.__testReader.read;

    // Non-strict read falls back to fresh render on non-JSON 200 HTML.
    expect(checkpointRead(false)).toEqual({ kept: null, afresh: true });
    expect(said.at(-1)).toContain("the checkpoint doesn't read");

    // Strict read throws on non-JSON 200 HTML so `renderedAnswers` can retry a named checkpoint.
    expect(() => checkpointRead(true)).toThrow();

    // Intentional agent `launchFault` throws are never swallowed by `read(false)` or `renderedAnswers`.
    faultError = Object.assign(new Error('fetch fixtures are missing from the browser carrier'), { launchFault: true });
    globalThis.__testFault = faultError;
    el.textContent = '{"location":"/","answers":[]}';
    expect(() => checkpointRead(false)).toThrow('fetch fixtures are missing');

    const reports = [];
    globalThis.exact = { answers: Promise.resolve('{"location":"/","answers":[]}'), languageLaunch: { report: m => reports.push(m), reveal() {} } };
    await expect(renderedAnswers(el)).rejects.toThrow('fetch fixtures are missing');
    expect(reports).toEqual([]);

    // Inline malformed checkpoint on a language page builds afresh instead of retrying static DOM forever.
    globalThis.__testFault = null;
    const inlineEl = { dataset: {}, textContent: '<!doctype html>' };
    globalThis.document = { querySelector: () => inlineEl, documentElement: { lang: 'en' } };
    globalThis.exact = { languageLaunch: { report: m => reports.push(m), reveal() {} } };
    await expect(renderedAnswers(inlineEl)).resolves.toBeUndefined();
    expect(reports).toEqual([]);
  } finally {
    delete globalThis.__testFault; delete globalThis.__testSaid; delete globalThis.__testReader;
    for (const [k, d] of saved) { if (d) Object.defineProperty(globalThis, k, d); else delete globalThis[k]; }
    rmSync(dir, { recursive: true, force: true });
  }
});
