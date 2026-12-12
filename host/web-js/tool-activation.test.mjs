import { test, expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { drivable } from '../../scripts/coverage.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { webCompiler } from './module.mjs';
import { renderedPages } from './rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// Builds `source` as a JS-rendered app with `intents` in its manifest and returns each route's `data-activate`, and
// whether its head names the WebMCP tools before the capture script (`webmcp`) or not at all (`none`).
async function activations(source, intents, paths, flags = []) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/tool-activation-test-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Tool Activation Test', app: { id: 'test.tools', name: 'Tool Activation Test' }, host: { web: {} }, intents }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'tool-activation-test', '--out', resolve(dir, 'dist'), '--render', 'js', ...flags], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    return paths.map(path => {
      const html = readFileSync(resolve(dir, 'dist', path, 'index.html'), 'utf8');
      const meta = html.indexOf('<meta name="exact-webmcp">'), capture = html.indexOf('<script>');
      return [/data-activate="([a-z]+)"/.exec(html)?.[1], meta < 0 ? 'none' : meta < capture ? 'webmcp' : 'late'];
    });
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

// LLP 1048.007 D1: a page that would wait for the reader is `idle` where the app offers a tool to a browser's agent,
// which only the runtime registers (LLP 1133.023 D8); a face that leaves out the web door, or a declared activation,
// changes nothing. Only a page that does not wait for interaction names its tools in its head, where the capture
// script asks the agent to wait for them (WebMCP `waitForToolsUntil`).
test('an undeclared route of an app offering tools on the web is idle', async () => {
  const source = (activate = '') => `routes nav
  home "/" render=build
  other "/other" render=build${activate}

component App
  state n = 0
  tool add writes additive closed "Add one to the count." = add
  action add
    n = n + 1
  view
    main
      text "Count"
      button "Add" press=add
`;
  for (const [doors, activate, expected, flags] of [[undefined, '', [['idle', 'webmcp'], ['idle', 'webmcp']]],
    [undefined, '', [['idle', 'webmcp'], ['idle', 'webmcp']], ['--inline']],
    [['apple'], '', [['interaction', 'none'], ['interaction', 'none']]],
    [undefined, ' activate=interaction', [['idle', 'webmcp'], ['interaction', 'none']]]]) {
    const intents = { tools: { add: { title: 'Add', ...(doors ? { doors } : {}) } } };
    expect([doors, activate, flags, ...await activations(source(activate), intents, ['', 'other'], flags)]).toEqual([doors, activate, flags, ...expected]);
  }
}, 180000);

test('a page offering tools holds the agent from its head until they register, its load fails or 10 s pass', async () => {
  if (!(await drivable(['chromium'])).length) return;
  await renderedPages(`routes nav
  idle "/" render=build activate=idle
  wait "/wait" render=build activate=interaction

component App
  state n = 0
  tool add writes additive closed "Add one to the count." = add
  action add
    n = n + 1
  view
    main
      button "Add" press=add
`, async (_, html, dist) => {
    const entry = '/' + JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).files['app.js'];
    let failing = false;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname } = new URL(req.url);
      if (pathname === '/' || pathname === '/wait') return new Response(html(pathname.slice(1)), { headers: { 'Content-Type': 'text/html' } });
      if (failing && pathname === entry) return new Response(null, { status: 503 });
      const file = Bun.file(resolve(dist, pathname.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    const browser = await suiteBrowser('chromium');
    const open = async (path, { registers = true, clock = false } = {}) => {
      const page = await browser.newPage();
      if (clock) {
        await page.clock.install({ time: 1000 });
        await page.clock.pauseAt(1100);
      }
      await page.addInitScript(registers => {
        self.waits = [];
        self.registered = 0;
        Object.defineProperty(Document.prototype, 'modelContext', { configurable: true, value: {
          registerTool: () => registers ? Promise.resolve().then(() => { self.registered++; }) : new Promise(() => {}),
          waitForToolsUntil: promise => {
            const wait = { readyState: document.readyState, registered: self.registered, settled: null };
            self.waits.push(wait);
            promise.then(() => { wait.settled = self.registered; });
          },
        } });
      }, registers);
      await page.goto(new URL(path, server.url).href);
      return page;
    };
    const asked = page => page.evaluate(() => [self.waits, 'webmcpReady' in self.exact]);
    const head = { readyState: 'loading', registered: 0 };
    try {
      let page = await open('/');
      await page.waitForFunction(() => self.waits.length === 2 && self.waits.every(w => w.settled !== null), null, { timeout: 5000 });
      expect(await asked(page)).toEqual([[{ ...head, settled: 1 }, { readyState: 'complete', registered: 0, settled: 1 }], false]);

      page = await open('/wait');
      expect(await asked(page)).toEqual([[], false]);

      page = await open('/', { registers: false, clock: true });
      await page.clock.runFor(9_999);
      await page.waitForFunction(() => self.waits.length === 2, null, { timeout: 5000 });
      expect(await asked(page)).toEqual([[{ ...head, settled: null }, { readyState: 'complete', registered: 0, settled: null }], true]);
      await page.clock.runFor(1);
      await page.waitForFunction(() => self.waits[0].settled !== null, null, { timeout: 5000 });
      expect(await asked(page)).toEqual([[{ ...head, settled: 0 }, { readyState: 'complete', registered: 0, settled: null }], false]);

      failing = true;
      page = await open('/');
      await page.waitForFunction(() => self.waits.length === 1 && self.waits[0].settled !== null, null, { timeout: 5000 });
      expect(await asked(page)).toEqual([[{ ...head, settled: 0 }], false]);
    } finally {
      await browser.close();
      server.stop(true);
    }
  }, {}, { intents: { tools: { add: { title: 'Add' } } } });
}, 120000);
