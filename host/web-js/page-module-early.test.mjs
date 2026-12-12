import { expect, test } from 'bun:test';
import { resolve } from 'node:path';
import { drivable } from '../../scripts/coverage.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { renderedPages } from './rendered-pages.mjs';

const contractWithTs = `routes nav
  home "/" render=build activate=interaction
  idle "/idle" render=build activate=idle

shape Reading
  n: number

component App
  resource reading = read() as shape Reading else empty()
  state count = 0
  action add
    count = count + 1
  view
    main
      text \`Read \${reading.n}\`
      button press=add
        text \`Count \${count}\`
      button press=add testId="again"
        text "Again"
`;

const contractPlain = `routes nav
  home "/" render=build activate=interaction
  idle "/idle" render=build activate=idle

component App
  state count = 0
  action add
    count = count + 1
  view
    main
      button press=add
        text \`Count \${count}\`
      button press=add testId="again"
        text "Again"
`;

const moduleSource = `export function connect({ replayed }) {
  globalThis.connected = (globalThis.connected ?? 0) + 1;
  globalThis.replayed = replayed;
  addEventListener('click', event => {
    (globalThis.heard ??= []).push(\`click \${replayed(event)} \${replayed()}\`);
    if (globalThis.clickAgain && event.target.dataset.testid !== 'again') {
      globalThis.clickAgain = false;
      document.querySelector('[data-testid=again]').click();
    }
  }, true);
}
`;

const tsData = `import type { Answer } from './app.contract.d.ts';
export const grants = '';
export const answer: Answer = () => ({ n: 1 });
`;

// #3008: a press made before a page's module connects reaches the module once it connects after `early()`,
// without re-running the runtime's own press handler.
test('a press made before a page module connects reaches the module after early() runs', async () => {
  const engines = await drivable(['chromium']);
  for (const withTs of [true, false]) {
    const files = withTs
      ? { 'app.ts': tsData, 'modules/web/index.js': moduleSource }
      : { 'modules/web/index.js': moduleSource };
    await renderedPages(withTs ? contractWithTs : contractPlain, async (_, html, dist) => {
      let heldModule = null;
      const holdModule = () => {
        let release, arrived;
        const came = new Promise(r => { arrived = r; });
        heldModule = { arrived, until: new Promise(r => { release = r; }) };
        return { came, release };
      };
      const server = Bun.serve({
        hostname: '127.0.0.1',
        port: 0,
        async fetch(req) {
          const { pathname } = new URL(req.url);
          if (pathname === '/' || pathname === '/idle') {
            return new Response(html(pathname.slice(1)), { headers: { 'Content-Type': 'text/html' } });
          }
          if (pathname === '/modules/index.js' && heldModule) {
            heldModule.arrived();
            await heldModule.until;
          }
          const file = Bun.file(resolve(dist, pathname.slice(1)));
          return await file.exists()
            ? new Response(file, { headers: { 'Cache-Control': 'no-store' } })
            : new Response(null, { status: 404 });
        },
      });
      try {
        for (const engine of engines) {
          const browser = await suiteBrowser(engine);
          try {
            for (const path of ['/', '/idle']) {
              const page = await browser.newPage();
              const mod = holdModule();
              await page.goto(new URL(path, server.url).href);
              await page.getByRole('button', { name: 'Count 0' }).click();
              await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
              // Module has not connected yet while runtime has already handled the press.
              expect(await page.evaluate(() => globalThis.connected ?? 0)).toBe(0);
              heldModule = null;
              mod.release();
              await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
              expect([withTs, path, await page.evaluate(() => ({
                heard: globalThis.heard ?? [],
                count: document.querySelector('button').textContent,
                replayed: globalThis.replayed(),
              }))]).toEqual([withTs, path, {
                heard: ['click false false'],
                count: 'Count 1',
                replayed: false,
              }]);
              await page.close();
            }
            // A re-entrant click emitted by the module's listener during late flush still runs the runtime's handler.
            if (withTs) {
              const page = await browser.newPage();
              await page.addInitScript(() => { globalThis.clickAgain = true; });
              const mod = holdModule();
              await page.goto(server.url.href);
              await page.getByRole('button', { name: 'Count 0' }).click();
              await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
              heldModule = null;
              mod.release();
              await page.getByRole('button', { name: 'Count 2' }).waitFor({ timeout: 5000 });
              expect(await page.evaluate(() => globalThis.heard)).toEqual(['click false false', 'click false false']);
              await page.close();
            }
          } finally {
            await browser.close();
          }
        }
      } finally {
        server.stop(true);
      }
    }, files);
  }
}, 120_000);
