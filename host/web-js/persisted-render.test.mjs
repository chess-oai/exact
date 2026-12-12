// LLP 1048.003 D5, LLP 1116 D5 (#2791 item 5): an anonymous rendered page waiting for
// interaction wakes automatically when a declared persisted slot is stored on the device
// (`persist` in localStorage or `persist window` in sessionStorage), while a first-time
// visitor or unrelated storage keys keep zero-JS interaction activation and blocked
// storage (SecurityError) never breaks load or click activation.
import { beforeAll, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { developmentStoreName, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable } from '../../scripts/coverage.mjs';
import { builtFile } from './content-names.mjs';
import { developmentStatePrefix, releaseStatePrefix } from './glue.mjs';
import { webCompiler } from './module.mjs';
import { renderer } from './render.mjs';
import { renderedPages, warmRustRenderer } from './rendered-pages.mjs';

const ROOT = resolve(import.meta.dir, '../..');

const APP_SOURCE = `routes nav
  build "/" render=build
  req "/request" render=request
  cached "/cached" render=cached
  explicit "/explicit" render=build activate=interaction

component App
  state tone = "default" persist
  state note = "empty" persist window
  action setDark
    tone = "dark"
  action setNote
    note = "draft"
  view
    main
      text \`Tone: \${tone}\` testId="tone"
      if tone == "dark"
        text "Dark branch" testId="branch"
      else
        text "Default branch" testId="branch"
      text \`Note: \${note}\` testId="note"
      button "Dark" press=setDark testId="set-dark"
      button "Draft" press=setNote testId="set-note"
`;

const PLAIN_SOURCE = `routes nav
  home "/" render=build activate=interaction

component App
  state count = 0
  action bump
    count = count + 1
  view
    main
      text \`Count: \${count}\` testId="count"
      button "Bump" press=bump testId="bump"
`;

const decided = page => page.evaluate(() => new Promise(done => {
  setTimeout(done, 20_000);
  new PerformanceObserver((_, o) => {
    o.disconnect();
    requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done)));
  }).observe({ type: 'paint', buffered: true });
}));

function buildApp(source, { appId, production = false }) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(ROOT, 'target/persisted-render-'));
  const dist = resolve(dir, 'dist');
  mkdirSync(dir, { recursive: true });
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    name: 'Persisted Render',
    app: { id: appId, name: 'Persisted Render' },
    host: { web: {} },
  }));
  writeFileSync(resolve(dir, 'app.contract'), source);
  const args = ['host/web-js/build.mjs', 'persisted-render', '--out', dist, '--render', 'js'];
  if (production) args.push('--production');
  const built = Bun.spawnSync([process.execPath, ...args], {
    cwd: ROOT,
    env: { ...process.env, EXACT_APP_DIR: dir },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  expect({ status: built.exitCode, out: built.stdout.toString() + built.stderr.toString() }).toEqual({ status: 0, out: expect.any(String) });
  return { dir, dist, entry: '/' + builtFile(dist, 'app.js') };
}

function serveRendered(dist) {
  const render = renderer(dist);
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const { pathname } = new URL(req.url);
      if (pathname === '/request' || pathname === '/cached') {
        const out = await render(pathname);
        return new Response(out.html, { status: out.status, headers: { 'Content-Type': 'text/html' } });
      }
      const target = pathname === '/' ? 'index.html'
        : pathname === '/explicit' ? 'explicit/index.html'
        : pathname.slice(1);
      const file = Bun.file(resolve(dist, target));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    },
  });
}

test('persisted state wakes render=build, render=request, render=cached and explicit interaction routes across engines and modes', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const appId = 'test.persisted.wake';
  for (const production of [false, true]) {
    const { dir, dist, entry } = buildApp(APP_SOURCE, { appId, production });
    const prefix = production ? releaseStatePrefix(appId) : developmentStatePrefix(developmentStoreName(appId));
    const server = serveRendered(dist);
    try {
      const indexHtml = readFileSync(resolve(dist, 'index.html'), 'utf8');
      expect(indexHtml).toContain(`<meta name="exact-state" content="${prefix}" data-app="tone" data-window="note">`);
      expect(indexHtml).toContain('data-activate="interaction"');

      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          for (const path of ['/', '/request', '/cached', '/explicit']) {
            const at = `${production ? 'prod' : 'dev'}/${engine}${path}`;
            const context = await browser.newContext();
            try {
              const page = await context.newPage();
              const errors = [], requests = [];
              page.on('pageerror', e => errors.push(String(e)));
              page.on('request', req => requests.push(new URL(req.url()).pathname));

              // First-time visitor: no persisted storage, stays on zero-JS interaction activation.
              await page.goto(server.url.origin + path);
              await decided(page);
              expect([at, await page.evaluate(() => !!globalThis.exact?.ready), requests.includes(entry)], at).toEqual([at, false, false]);
              expect(await page.getByTestId('tone').textContent(), at).toBe('Tone: default');
              expect(await page.getByTestId('branch').textContent(), at).toBe('Default branch');
              expect(await page.getByTestId('note').textContent(), at).toBe('Note: empty');

              // Persist app-scoped state via user interaction, then reload with no input.
              await page.getByTestId('set-dark').click();
              await page.waitForFunction(() => document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: dark', null, { timeout: 10_000 });
              expect(await page.getByTestId('branch').textContent(), at).toBe('Dark branch');

              await page.reload();
              await page.waitForFunction(
                () => !!globalThis.exact?.ready
                  && document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: dark'
                  && document.querySelector('[data-testid="branch"]')?.textContent === 'Dark branch',
                null,
                { timeout: 10_000 },
              );

              // Persist window-scoped state, clear localStorage, then reload in the same tab with no input.
              await page.getByTestId('set-note').click();
              await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent === 'Note: draft', null, { timeout: 10_000 });
              await page.evaluate(() => localStorage.clear());

              await page.reload();
              await page.waitForFunction(
                () => !!globalThis.exact?.ready
                  && document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: default'
                  && document.querySelector('[data-testid="branch"]')?.textContent === 'Default branch'
                  && document.querySelector('[data-testid="note"]')?.textContent === 'Note: draft',
                null,
                { timeout: 10_000 },
              );
              expect(errors, at).toEqual([]);
            } finally {
              await context.close();
            }
          }
        } finally {
          await browser.close();
        }
      }
    } finally {
      server.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }
}, 240_000);

test('unrelated keys, other app prefixes, #scheme/#locale and SecurityError do not wake or break interaction pages', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const appId = 'test.persisted.scope';
  const persistedBuild = buildApp(APP_SOURCE, { appId, production: false });
  const prodBuild = buildApp(APP_SOURCE, { appId, production: true });
  const plainBuild = buildApp(PLAIN_SOURCE, { appId, production: false });
  const devPrefix = developmentStatePrefix(developmentStoreName(appId));
  const prodPrefix = releaseStatePrefix(appId);
  expect(readFileSync(resolve(plainBuild.dist, 'index.html'), 'utf8')).not.toContain('meta name="exact-state"');

  const devServer = serveRendered(persistedBuild.dist);
  const prodServer = serveRendered(prodBuild.dist);
  const plainServer = serveRendered(plainBuild.dist);
  try {
    for (const engine of engines) {
      const browser = await suiteBrowser(engine);
      try {
        // Unrelated keys, other apps' prefixes, reserved #scheme/#locale, and obsolete slots must not wake.
        for (const [label, server, entry, ownPrefix] of [
          ['dev', devServer, persistedBuild.entry, devPrefix],
          ['prod', prodServer, prodBuild.entry, prodPrefix],
          ['plain', plainServer, plainBuild.entry, devPrefix],
        ]) {
          const context = await browser.newContext();
          try {
            const page = await context.newPage();
            const errors = [], requests = [];
            page.on('pageerror', e => errors.push(String(e)));
            page.on('request', req => requests.push(new URL(req.url()).pathname));
            await page.addInitScript(([own, labelName]) => {
              localStorage.setItem('unrelated', '1');
              localStorage.setItem('exact.state.tone', '"dark"');
              localStorage.setItem('exact.state.@000000000000/tone', '"dark"');
              localStorage.setItem('exact.app/com.other.app/state.tone', '"dark"');
              localStorage.setItem(own + '#scheme', '"dark"');
              localStorage.setItem(own + '#locale', '"de"');
              localStorage.setItem(own + 'removedSlot', '"dark"');
              sessionStorage.setItem('exact.state.@000000000000/#window.note', '"draft"');
              sessionStorage.setItem(own + '#window.removedNote', '"draft"');
              if (labelName === 'plain') {
                localStorage.setItem(own + 'tone', '"dark"');
                sessionStorage.setItem(own + '#window.note', '"draft"');
              }
            }, [ownPrefix, label]);
            await page.goto(server.url.origin + '/');
            await decided(page);
            expect([`${label}/${engine}`, await page.evaluate(() => !!globalThis.exact?.ready), requests.includes(entry)])
              .toEqual([`${label}/${engine}`, false, false]);
            expect(errors, `${label}/${engine}`).toEqual([]);
          } finally {
            await context.close();
          }
        }

        // SecurityError on both localStorage and sessionStorage: page loads dormant and still activates on click.
        {
          const context = await browser.newContext();
          try {
            const page = await context.newPage();
            const errors = [];
            page.on('pageerror', e => errors.push(String(e)));
            await page.addInitScript(() => {
              const deny = { get() { throw new DOMException('denied', 'SecurityError'); }, configurable: true };
              Object.defineProperty(window, 'localStorage', deny);
              Object.defineProperty(window, 'sessionStorage', deny);
            });
            await page.goto(devServer.url.origin + '/');
            await decided(page);
            expect([engine, await page.evaluate(() => !!globalThis.exact?.ready)]).toEqual([engine, false]);
            await page.getByTestId('set-dark').click();
            await page.waitForFunction(() => document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: dark', null, { timeout: 10_000 });
            expect(errors, `${engine} both denied`).toEqual([]);
          } finally {
            await context.close();
          }
        }

        // SecurityError on localStorage alone still allows sessionStorage persist-window wake.
        {
          const context = await browser.newContext();
          try {
            const page = await context.newPage();
            const errors = [];
            page.on('pageerror', e => errors.push(String(e)));
            await page.addInitScript(prefix => {
              sessionStorage.setItem(prefix + '#window.note', '"draft"');
              Object.defineProperty(window, 'localStorage', {
                get() { throw new DOMException('denied', 'SecurityError'); },
                configurable: true,
              });
            }, devPrefix);
            await page.goto(devServer.url.origin + '/');
            await page.waitForFunction(
              () => !!globalThis.exact?.ready && document.querySelector('[data-testid="note"]')?.textContent === 'Note: draft',
              null,
              { timeout: 10_000 },
            );
            expect(errors, `${engine} localStorage denied`).toEqual([]);
          } finally {
            await context.close();
          }
        }
      } finally {
        await browser.close();
      }
    }
  } finally {
    devServer.stop(true);
    prodServer.stop(true);
    plainServer.stop(true);
    rmSync(persistedBuild.dir, { recursive: true, force: true });
    rmSync(prodBuild.dir, { recursive: true, force: true });
    rmSync(plainBuild.dir, { recursive: true, force: true });
  }
}, 240_000);

test('wasm document-glue wakes on declared persisted state and handles SecurityError cleanly', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const glue = readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8');
  const cases = [
    ['empty', '', false],
    ['unrelated', 'localStorage.setItem("exact.state.other", "\\"x\\""); localStorage.setItem("exact.state.#scheme", "\\"dark\\"");', false],
    ['app-persist', 'localStorage.setItem("exact.state.tone", "\\"dark\\"");', true],
    ['window-persist', 'sessionStorage.setItem("exact.state.#window.note", "\\"draft\\"");', true],
    ['local-denied-window-set', 'sessionStorage.setItem("exact.state.#window.note", "\\"draft\\""); Object.defineProperty(window, "localStorage", { get() { throw new DOMException("denied", "SecurityError"); } });', true],
    ['both-denied', 'const d = { get() { throw new DOMException("denied", "SecurityError"); } }; Object.defineProperty(window, "localStorage", d); Object.defineProperty(window, "sessionStorage", d);', false],
  ];
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === '/document-glue.js') return new Response(glue, { headers: { 'Content-Type': 'text/javascript' } });
      if (url.pathname === '/glue.js') return new Response('globalThis.__started = true;', { headers: { 'Content-Type': 'text/javascript' } });
      if (url.pathname === '/input-glue.js' || url.pathname === '/navigation.js') return new Response('', { headers: { 'Content-Type': 'text/javascript' } });
      if (url.pathname === '/app.wasm') return new Response('', { headers: { 'Content-Type': 'application/wasm' } });
      return new Response(`<!doctype html><html><head><meta charset="utf-8"><meta name="exact-state" content="exact.state." data-app="tone" data-window="note"></head><body><div id="exact-root"><div>Tone: default</div></div><script type="application/vnd.exact.checkpoint" data-digest="0" data-activate="interaction">{}</script><script type="module" src="/document-glue.js"></script></body></html>`, { headers: { 'Content-Type': 'text/html' } });
    },
  });
  try {
    for (const engine of engines) {
      const browser = await suiteBrowser(engine);
      try {
        for (const [name, setup, shouldStart] of cases) {
          const context = await browser.newContext();
          try {
            const page = await context.newPage();
            const errors = [];
            page.on('pageerror', e => errors.push(String(e)));
            if (setup) await page.addInitScript(setup);
            await page.goto(server.url.origin + '/');
            await page.waitForFunction(() => Boolean(globalThis.exact?.documentPage), null, { timeout: 10_000 });
            if (shouldStart) {
              await page.waitForFunction(() => globalThis.__started === true, null, { timeout: 10_000 });
            } else {
              const started = await page.evaluate(() => Promise.race([
                globalThis.exact.documentPage.started.then(() => true),
                new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(false)))),
              ]));
              expect(started, `${engine}/${name}`).toBe(false);
            }
            expect([`${engine}/${name}`, Boolean(await page.evaluate(() => globalThis.__started)), errors])
              .toEqual([`${engine}/${name}`, shouldStart, []]);
          } finally {
            await context.close();
          }
        }
      } finally {
        await browser.close();
      }
    }
  } finally {
    server.stop(true);
  }
}, 120_000);

describe('rust renderer', () => {
  beforeAll(warmRustRenderer, 1_800_000);

  test('rust-rendered JS pages preserve exact-state meta and wake when persisted state is stored', async () => {
    const engines = await drivable(['chromium']);
    if (!engines.length) return;
    await renderedPages(`routes nav
  home "/" render=build

component App
  state tone = "default" persist
  action setDark
    tone = "dark"
  view
    main
      text \`Tone: \${tone}\` testId="tone"
      button "Dark" press=setDark testId="set-dark"
`, async (_, html, dist) => {
      const pageHtml = html('');
      expect(pageHtml).toContain('data-activate="interaction"');
      expect(pageHtml).toContain('meta name="exact-state"');
      expect(pageHtml).toContain('data-app="tone"');
      const server = Bun.serve({
        hostname: '127.0.0.1',
        port: 0,
        fetch(req) {
          const path = new URL(req.url).pathname;
          return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
        },
      });
      const browser = await suiteBrowser('chromium');
      try {
        const page = await browser.newPage();
        await page.goto(server.url.origin + '/');
        await decided(page);
        expect(await page.evaluate(() => !!globalThis.exact?.ready)).toBe(false);
        await page.getByTestId('set-dark').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: dark', null, { timeout: 10_000 });
        await page.reload();
        await page.waitForFunction(
          () => !!globalThis.exact?.ready && document.querySelector('[data-testid="tone"]')?.textContent === 'Tone: dark',
          null,
          { timeout: 10_000 },
        );
      } finally {
        await browser.close();
        server.stop(true);
      }
    }, {}, {}, 'rust');
  }, 180_000);
});
