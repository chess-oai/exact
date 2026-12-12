import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { webCompiler } from './module.mjs';
import { hostFixtureFile, glueNode, glueDeclarations } from '../web/tests/glue-fixture.mjs';
import { test, expect } from 'bun:test';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable, engineTests } from '../../scripts/coverage.mjs';
import { builtFile } from './content-names.mjs';
import { engagement, whenRendered } from '../web/engagement.js';
import { agentParameters, editQuery } from '../web/agent-parameters.js';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const engineTest = await engineTests(['chromium']);

test('relaunch reloads the browser document and keeps committed storage', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? \"fixture\" : null; export const statePrefix = () => globalThis.testKey ?? \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/commands.js') return new Response(Bun.file(new URL('./commands.js', import.meta.url)));
    if (path === '/frame-messages.js') return new Response(Bun.file(new URL('../web/frame-messages.js', import.meta.url)));
    if (path === '/navigation.js') return new Response(hostFixtureFile(new URL('../web/navigation.js', import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    if (path === '/prompt-glue.js') return new Response(Bun.file(new URL('../web/prompt-glue.js', import.meta.url)));
    if (path === '/alert-message.js') return new Response(Bun.file(new URL('../web/alert-message.js', import.meta.url)));
    if (path === '/menu-rows.js') return new Response(Bun.file(new URL('../web/menu-rows.js', import.meta.url)));
    return new Response(`<button id="restart">Restart</button><output id="state"></output>
      <script type="module">
        import { relaunch } from '/commands.js';
        const boots = Number(sessionStorage.getItem('boots') ?? 0) + 1;
        sessionStorage.setItem('boots', boots);
        document.querySelector('#state').textContent = boots + ':' + (localStorage.getItem('saved') ?? '');
        document.querySelector('#restart').onclick = () => {
          localStorage.setItem('saved', 'written before relaunch');
          relaunch(console.error)();
        };
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => document.querySelector('#state').textContent === '1:');
    await Promise.all([page.waitForEvent('load'), page.locator('#restart').click()]);
    await page.waitForFunction(() => document.querySelector('#state').textContent === '2:written before relaunch');
    expect(await page.locator('#state').textContent()).toBe('2:written before relaunch');
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

// A prompt's Return commits the field's `change` before it presses the first
// action that is not destructive, so the action reads the new value and an
// action the change enables counts; while that action is disabled Return
// presses nothing, never the next one. A field with its own `submit` (the
// runtime marks its Enter `$submit`) keeps Return, and nothing is pressed.
// The page imports the glue as a plan with a dialog does (build.mjs `dialogs.flag`).
test("a prompt's Return commits its field, then presses its action", async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? \"fixture\" : null; export const statePrefix = () => globalThis.testKey ?? \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/commands.js') return new Response(Bun.file(new URL('./commands.js', import.meta.url)));
    if (path === '/frame-messages.js') return new Response(Bun.file(new URL('../web/frame-messages.js', import.meta.url)));
    if (path === '/navigation.js') return new Response(hostFixtureFile(new URL('../web/navigation.js', import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    if (path === '/prompt-glue.js') return new Response(Bun.file(new URL('../web/prompt-glue.js', import.meta.url)));
    if (path === '/alert-message.js') return new Response(Bun.file(new URL('../web/alert-message.js', import.meta.url)));
    if (path === '/menu-rows.js') return new Response(Bun.file(new URL('../web/menu-rows.js', import.meta.url)));
    return new Response(`<dialog role="alertdialog" open><input id="name">
        <button id="delete" data-exact-on="press" data-destructive="true">Delete</button>
        <button id="save" data-exact-on="press" disabled>Save</button>
        <button id="suggest" data-exact-on="press">Use Suggestion</button></dialog><output id="log"></output>
      <script type="module">
        import '/prompt-glue.js';
        let draft = '';
        const save = document.querySelector('#save'), log = document.querySelector('#log');
        document.querySelector('#name').addEventListener('change', e => { draft = e.target.value; save.disabled = draft === ''; });
        document.querySelector('#delete').onclick = () => { log.textContent = 'deleted'; };
        save.onclick = () => { log.textContent = 'saved ' + draft; };
        document.querySelector('#suggest').onclick = () => { log.textContent = 'suggested'; };
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    // Return queues the action on a zero-delay timer. Read after a timer
    // queued behind it, including when checking that no action ran.
    const log = () => page.evaluate(() => new Promise(resolve =>
      setTimeout(() => resolve(document.querySelector('#log').textContent))));
    await page.locator('#name').press('Enter');
    expect(await log()).toBe('');
    await page.locator('#name').fill('Kick');
    await page.locator('#name').press('Enter');
    expect(await log()).toBe('saved Kick');
    await page.evaluate(() => {
      const log = document.querySelector('#log');
      log.textContent = '';
      document.querySelector('#name').addEventListener('keydown', e => { if (e.key === 'Enter') { e.$submit = true; log.textContent = 'submitted'; } });
    });
    await page.locator('#name').press('Enter');
    expect(await log()).toBe('submitted');
    // A `change` that closes the prompt: its Save, still mounted, is not pressed.
    await page.evaluate(() => {
      const dialog = document.querySelector('dialog'), name = document.querySelector('#name');
      name.replaceWith(name.cloneNode());
      document.querySelector('#log').textContent = '';
      document.querySelector('#name').addEventListener('change', () => dialog.close());
    });
    await page.locator('#name').fill('Snare');
    await page.locator('#name').press('Enter');
    expect(await log()).toBe('');
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

// `openURL` hands the browser a scheme app.json's `open_url` declares (`exact.openSchemes`), whatever the case it is
// written in; an undeclared scheme, and one that runs or reads content even if declared, is refused, its journal line naming only the scheme; under the agent
// a declared one is journaled, not opened. `change` at a named element hears which.
test('openURL opens a declared scheme, refuses the rest, and journals under the agent', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? \"fixture\" : null; export const statePrefix = () => globalThis.testKey ?? \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<script type="module">
        import { openURL } from '/commands.js';
        globalThis.exact = { openSchemes: ['vscode', 'javascript'] };
        // Inside a press: outside one, an answered new tab is not opened (tested below).
        Object.defineProperty(navigator, 'userActivation', { value: { isActive: true }, configurable: true });
        const opened = [], said = [];
        window.open = (url) => { opened.push(url); };
        const page = openURL(line => said.push(line), () => false), agent = openURL(line => said.push(line), () => true);
        for (const url of ['vscode://vscode-remote/ssh-remote+devbox/p', 'VSCode://file/a', 'zed://ssh/devbox/p', 'javascript:alert(1)']) page(url);
        agent('vscode://file/b');
        const asked = document.body.appendChild(document.createElement('div')), heard = [];
        asked.id = 'asked';
        asked.addEventListener('change', e => heard.push(e.detail));
        page('https://example.com/', 'asked');
        page('zed://ssh/devbox/p', 'asked');
        page('https://example.com/', 'absent');
        for (const url of ['unknown:/route?token=private', '/route?token=private']) page(url);
        await new Promise(r => setTimeout(r));
        globalThis.result = { opened, said, heard };
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.result);
    const { opened, said, heard } = await page.evaluate(() => globalThis.result);
    expect(opened).toEqual(['vscode://vscode-remote/ssh-remote+devbox/p', 'vscode://file/a', 'https://example.com/', 'https://example.com/']);
    expect(heard).toEqual(['opened', 'failed']);
    expect(said).toHaveLength(6);
    expect(said[0]).toStartWith('openURL refused: zed: is not');
    expect(said[1]).toStartWith('openURL refused: javascript: is not');
    expect(said[2]).toBe('openURL vscode: vscode://file/b (journaled, not opened under the agent)');
    // A refusal names the scheme alone: a query can carry a token.
    expect(said[4]).toStartWith('openURL refused: unknown: is not');
    expect(said[5]).toStartWith('openURL refused: a URL with no scheme is not');
    expect(said.filter(line => line.includes('private'))).toEqual([]);
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

test('openURL target="_self" navigates via assign, refuses non-http(s), journals origin only under the agent, and preserves Back', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? "fixture" : null; export const statePrefix = () => globalThis.testKey ?? "exact.state.";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    if (path === '/checkout') return new Response('<main id="landed">checkout ok</main>', { headers: { 'content-type': 'text/html' } });
    if (path === '/real') return new Response(`<main id="start">start</main><script type="module">
        import { openURL } from '/commands.js';
        globalThis.go = openURL(() => {}, () => false);
      </script>`, { headers: { 'content-type': 'text/html' } });
    return new Response(`<script type="module">
        import { openURL } from '/commands.js';
        globalThis.exact = { openSchemes: ['vscode'] };
        const opened = [], assigned = [], said = [], heard = [];
        window.open = (url) => { opened.push(url); };
        const page = openURL(line => said.push(line), () => false, url => assigned.push(url));
        const agent = openURL(line => said.push(line), () => true, url => assigned.push(url));
        const asked = document.body.appendChild(document.createElement('div'));
        asked.id = 'asked';
        asked.addEventListener('change', e => heard.push(e.detail));
        page('https://checkout.example.com/pay?secret=tok1', 'asked', '_self');
        page('http://checkout.example.com/step', null, '_self');
        page('https://blank.example.com/ok', null, '_blank');
        for (const bad of ['mailto:a@b.com?secret=tok2', 'tel:+15551234', 'vscode://file/a?secret=tok3', 'javascript:alert(1)', 'app-settings:', '/relative?secret=tok4']) {
          page(bad, 'asked', '_self');
        }
        agent('https://checkout.example.com/pay?secret=tok5', 'asked', '_self');
        await new Promise(r => setTimeout(r));
        globalThis.result = { opened, assigned, said, heard };
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.result);
    const { opened, assigned, said, heard } = await page.evaluate(() => globalThis.result);
    expect(assigned).toEqual(['https://checkout.example.com/pay?secret=tok1', 'http://checkout.example.com/step']);
    expect(opened).toEqual(['https://blank.example.com/ok']);
    expect(heard).toEqual(['opened', 'failed', 'failed', 'failed', 'failed', 'failed', 'failed', 'opened']);
    expect(said[0]).toContain('mailto: is not an absolute http or https URL (target="_self")');
    expect(said[1]).toContain('tel: is not an absolute http or https URL (target="_self")');
    expect(said[2]).toContain('vscode: is not an absolute http or https URL (target="_self")');
    expect(said[3]).toContain('javascript: is not an absolute http or https URL (target="_self")');
    expect(said[4]).toContain('app-settings:');
    expect(said[5]).toContain('a URL with no scheme is not an absolute http or https URL (target="_self")');
    expect(said[6]).toBe('openURL _self https://checkout.example.com (journaled, not navigated under the agent)');
    expect(said.filter(line => line.includes('tok'))).toEqual([]);
    // Real browser location.assign + Back returns to the app.
    await page.goto(`${server.url.href}real`);
    await page.waitForFunction(() => typeof globalThis.go === 'function');
    await Promise.all([
      page.waitForURL(`${server.url.href}checkout`),
      page.evaluate((dest) => globalThis.go(dest, null, '_self'), `${server.url.href}checkout`),
    ]);
    expect(await page.textContent('#landed')).toBe('checkout ok');
    await Promise.all([page.waitForURL(`${server.url.href}real`), page.goBack()]);
    expect(await page.textContent('#start')).toBe('start');
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

// With `noopener` the browser does not say whether it opened a new tab, and its pop-up blocker opens one only inside a
// press's transient activation, so `openURL` hands an answered one to the browser only inside a press, an unanswered one always.
test('openURL answers failed for a new tab outside a press, and opens none', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = null; export const statePrefix = () => "exact.state.";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<button id="go">Go</button><script type="module">
        import { openURL } from '/commands.js';
        const go = document.getElementById('go'), opened = globalThis.opened = [], said = globalThis.said = [];
        window.open = (...args) => { opened.push(args); return null; };
        const open = openURL(line => said.push(line), () => false);
        const heard = () => new Promise(resolve => go.addEventListener('change', e => resolve(e.detail), { once: true }));
        go.onclick = () => { globalThis.inside = heard(); open('https://example.com/pay', 'go'); };
        globalThis.outside = (async () => {
          const outside = heard();
          open('https://example.com/pay?token=private', 'go');
          open('mailto:a@example.com');
          const answers = [await outside];
          // A browser without \`navigator.userActivation\` is asked: nothing says the press is over.
          Object.defineProperty(navigator, 'userActivation', { value: undefined, configurable: true });
          const older = heard();
          open('https://example.com/older', 'go');
          answers.push(await older);
          delete navigator.userActivation;
          return answers;
        })();
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    expect(await page.evaluate(() => globalThis.outside)).toEqual(['failed', 'opened']);
    // The journal names the scheme alone: a query can carry a token.
    expect(await page.evaluate(() => globalThis.said)).toEqual(['openURL refused: https: outside a press; a browser\'s pop-up blocker opens no window there, and a noopener open cannot say whether it did']);
    await page.click('#go');
    expect(await page.evaluate(() => globalThis.inside)).toBe('opened');
    // Unanswered, the browser decides, and its pop-up blocker can offer the person the tab it blocked.
    expect(await page.evaluate(() => globalThis.opened)).toEqual([
      ['mailto:a@example.com', '_blank', 'noopener,noreferrer'],
      ['https://example.com/older', '_blank', 'noopener,noreferrer'],
      ['https://example.com/pay', '_blank', 'noopener,noreferrer'],
    ]);
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

// A page cannot open the browser's developer tools (LLP 1020.002 D11): `openDevTools(id)` is refused in the journal.
test('openDevTools is refused on the web', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? \"fixture\" : null; export const statePrefix = () => globalThis.testKey ?? \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<iframe id="tab"></iframe><script type="module">
        import { openDevTools } from '/commands.js';
        const said = [];
        openDevTools(line => said.push(line))('tab');
        globalThis.result = said;
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.result);
    expect(await page.evaluate(() => globalThis.result)).toEqual([`openDevTools("tab") refused: a page cannot open the browser's developer tools; open them from the browser's menu`]);
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);

// The trace commands are the Apple hosts': the JS target refuses both in the journal, as the wasm host does.
test('the trace commands are refused in the journal', async () => {
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = globalThis.testDevelopment ? \"fixture\" : null; export const statePrefix = () => globalThis.testKey ?? \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<script type="module">
        import { startTrace_EXPERIMENTAL, stopTrace_EXPERIMENTAL } from '/commands.js';
        const said = [], say = line => said.push(line);
        startTrace_EXPERIMENTAL(say)();
        stopTrace_EXPERIMENTAL(say)(7500);
        globalThis.result = said;
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.result);
    expect(await page.evaluate(() => globalThis.result)).toEqual([
      "startTrace_EXPERIMENTAL refused: the web host does not record traces; use the browser's performance panel",
      "stopTrace_EXPERIMENTAL refused: the web host does not record traces; use the browser's performance panel",
    ]);
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 30000);


test.each([false, true])('a saved scheme waits beneath a grid copy pin (wasm: %s)', async wasm => {
  const source = path => readFileSync(new URL(path, import.meta.url), 'utf8');
  const scheme = source('../web/scheme.js');
  const command = glueDeclarations(source('../web/wasm/commit.js'), ['runCommand']);
  const boot = glueDeclarations(source('../web/wasm/boot.js'), ['restoreStore', 'bootNow', 'reportColors']);
  const client = glueNode(source('./dev.mjs'), n => n.type === 'VariableDeclarator' && n.id.name === 'client' && n.init);
  const boundary = glueNode(source('./dev.mjs'), n => n.type === 'FunctionDeclaration' && n.id.name === 'replacementBoundary' && n);
  const script = new Function('INSPECT_EVENTS', 'replacementBoundary', 'engagement', 'agentParameters', 'editQuery', 'whenRendered',
    `return (${client})(0, null, {epoch: 'fixture'})`)([], boundary, engagement, agentParameters, editQuery, whenRendered)
    .replace(/^<script>|<\/script>$/g, '');
  const pin = glueNode(wasm ? source('../web/dev.js') : script, n => n.type === 'VariableDeclarator' && n.id.name === 'pin' && n.init);
  const server = Bun.serve({ port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = \"fixture\"; export const statePrefix = () => \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/') return new Response('<iframe name="exact-copy-1" src="/copy"></iframe>', { headers: { 'content-type': 'text/html' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<meta name="exact-dev-generation" content="fixture"><meta name="exact-scheme" content="exact.state.#scheme" data-development data-wasm><style>:root{color-scheme:light dark}body{background:light-dark(white,black)}</style><script>localStorage.setItem('exact.state.#scheme','"dark"');${scheme}</script>`, { headers: { 'content-type': 'text/html' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ colorScheme: 'light' });
    await page.goto(server.url.href);
    const frame = page.frame({ name: 'exact-copy-1' });
    expect(await frame.evaluate(() => document.documentElement.style.colorScheme)).toBe('');
    const result = await frame.evaluate(async ({ wasm, pin, command, boot }) => {
      const x = globalThis.exact = {};
      const root = document.documentElement;
      const paint = () => [root.style.colorScheme, getComputedStyle(document.body).backgroundColor];
      let choose;
      if (wasm) {
        const noop = () => {}, services = {
          root: document.body, AGENT_ADMITTED: true, HAS_PACKAGE_VIEWS: false, agentMode: false, agentKeepsStore: false,
          bootAttempt: 0, incarnation: 0, devAssets: null,
          memory: { buffer: new ArrayBuffer(128) },
          wasm: { exact_in: () => 0, exact_plan_fonts: () => '[]', exact_set_screen_reader: noop, exact_boot_plan: () => JSON.stringify({
            ops: [{ op: 'command', name: 'setScheme', args: [JSON.parse(localStorage.getItem('exact.state.#scheme'))] }],
          }) },
          readOut: value => value, prepareFonts: async () => [], commitFonts: noop,
          encoder: new TextEncoder(), launchLocation: () => '/', launchVisits: () => [], preferences: () => 0, foldBits: () => 0, pageFacts: { screenReaderCode: () => 0 },
          navigation: { reset: noop }, arrange: { reset: noop }, motion: { reset: noop },
          collections: { reset: noop }, lists: new Map(), views: new Map(),
          followedScrolls: new Map(), pendingScrolls: new Map(), messageFrames: new Set(), messageViews: new Set(),
          controllers: new Set(), forgettable: new Map(), inflight: new Map(), heldAsks: new Map(),
          mediaAttaching: new Map(), sizes: new Map(),
          focus: { restart: (_, apply) => apply() }, followOffset: noop, now: () => 0,
          appRootFontSize: noop, startClock: noop, afterPaint: noop, loadGpuIfNeeded: noop,
        };
        services.host = services;
        const dispatch = new Function('host', 'AGENT_ADMITTED', `${command}\nreturn batch=>{for(const op of batch.ops) runCommand(op);}`)(services, true);
        services.applyBatch = dispatch;
        const bootNow = new Function(...Object.keys(services), `${boot}; return bootNow;`)(...Object.values(services));
        await bootNow(new Uint8Array([1]), null, () => true, null, true);
        choose = value => dispatch({ ops: [{ op: 'command', name: 'setScheme', args: [value] }] });
      } else {
        const { setScheme } = await import('/commands.js');
        choose = setScheme(console.error, () => false, () => 'exact.state.');
      }
      const waiting = [...paint(), x.asked?.scheme?.value ?? null];
      choose('dark');
      const fresh = paint();
      root.style.colorScheme = ''; // Pin installation must reapply the retained choice.
      // Run each loop's pin function with its channel/executor dependencies.
      const channel = { before: null, held: null }, asked = {};
      const make = wasm
        ? new Function('channel', 'asked', 'modes', 'holdFacts', 'wasmCall', 'hostSize', 'copy', 'report', 'status', `return (${pin})`)
        : new Function('ch', 'ready', 'cp', 'rep', 'status', `let liveQ=Promise.resolve();const pin=${pin};return async m=>{pin(m);await liveQ}`);
      const applyPin = wasm
        ? make(channel, asked, async () => ({}), async () => ({}), async () => ({}), () => 16, true, console.error, () => {})
        : make(channel, async () => {}, true, console.error, () => {});
      await applyPin({ pin: { scheme: 'light' }, revision: 1 });
      const pinned = paint();
      await applyPin({ pin: null, revision: 2 });
      const back = paint();
      choose('light');
      const later = paint();
      document.getElementById('exact-dev-pin').remove();
      root.style.colorScheme = '';
      if (wasm) choose('dark');
      else (await import('/commands.js')).setScheme(console.error, () => false, () => 'exact.state.');
      await applyPin({ pin: null, revision: 3 });
      const unpinned = paint();
      delete x.asked;
      document.getElementById('exact-dev-pin').remove();
      root.style.colorScheme = '';
      choose('light');
      const firstExplicit = paint();
      return { firstExplicit, waiting, fresh, pinned, back, later, unpinned };
    }, { wasm, pin, command, boot });
    expect(result).toEqual({ firstExplicit: ['light', 'rgb(255, 255, 255)'], waiting: ['', 'rgb(255, 255, 255)', 'dark'], fresh: ['dark', 'rgb(0, 0, 0)'], pinned: ['dark', 'rgb(255, 255, 255)'],
      back: ['dark', 'rgb(0, 0, 0)'], later: ['light', 'rgb(255, 255, 255)'], unpinned: [wasm ? 'dark' : 'light', wasm ? 'rgb(0, 0, 0)' : 'rgb(255, 255, 255)'] });
  } finally { await browser.close(); server.stop(true); }
});


test.each([[false, false, false, false], [true, false, false, false], [true, true, false, false], [false, false, true, false], [false, true, true, false], [false, false, false, true], [true, false, false, true], [false, false, true, true]])('a page restores its scheme before paint while the runtime waits (production: %s, interaction: %s, wasm: %s, client: %s)', async (production, interaction, wasm, client) => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/scheme-paint-')), dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Scheme', background_color: '#f1f2f3', color_scheme_dark: { background_color: '#101112' }, app: { id: wasm ? 'com.exact.caltrain' : 'test.scheme-paint', name: 'Scheme' } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build activate=${interaction ? 'interaction' : 'idle'}
component App
  action choose(value: string)
    setScheme(value)
  view
    main width="100%" height="100%" background-color="light-dark(#ffffff, #000000)" testId="page"
      button "Dark" press=choose("dark") testId="dark"
      button "System" press=choose("system") testId="system"
`);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'scheme', '--out', dist, '--render', client ? 'none' : 'js', ...(production ? ['--production'] : [])],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = \"fixture\"; export const statePrefix = () => \"exact.state.\";', { headers: { 'content-type': 'text/javascript' } });
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))), { headers: { 'cache-control': 'no-store' } });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage({ colorScheme: 'light', viewport: { width: 400, height: 300 } });
    await page.goto(server.url.href);
    await page.getByTestId('dark').click();
    await page.waitForFunction(() => document.documentElement.style.colorScheme === 'dark');
    let key = await page.evaluate(() => Object.keys(localStorage).find(k => k.endsWith('#scheme')));
    expect(key).toBeDefined();
    if (wasm && client) {
      writeFileSync(resolve(dir, 'app.ts'), "export const grants = ''; export function answer(): never { throw new Error('no sources'); }\n");
      const built = spawnSync(process.execPath, ['host/web/build.mjs', 'scheme', '--wasm'],
        { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: resolve(root, 'target'), EXACT_WEB_DIST: resolve(dir, 'wasm') }, encoding: 'utf8' });
      expect(built.status, built.stdout + built.stderr).toBe(0);
      writeFileSync(resolve(dist, 'index.html'), readFileSync(resolve(dir, 'wasm/index.html')));
      await page.evaluate(key => localStorage.setItem('exact.state.#scheme', localStorage.getItem(key)), key);
      key = 'exact.state.#scheme';
    } else if (wasm) {
      // The retained target's document composer, with its own origin-scoped runner key, built from this checkout and run
      // as host/web/build.mjs runs it.
      const rendered = spawnSync('cargo', ['run', '-q', '-p', 'caltrain-linux', '--bin', 'caltrain-render', '--', '--plan', resolve(dist, 'app.plan'),
        '--shell', resolve(root, 'host/web/index.html'), '--build'], { cwd: root, env: { ...process.env, BUN: process.execPath, EXACT_UPDATE_TRUST: 'development' }, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
      expect(rendered.status, rendered.stdout + rendered.stderr).toBe(0);
      const document = JSON.parse(rendered.stdout.trim());
      expect(document.error).toBeUndefined();
      writeFileSync(resolve(dist, 'index.html'), document.page);
      await page.evaluate(key => localStorage.setItem('exact.state.#scheme', localStorage.getItem(key)), key);
      key = 'exact.state.#scheme';
    }
    let loaded = false;
    await page.route(wasm ? '**/app.wasm*' : `**/${builtFile(dist, 'app.js')}`, async () => { loaded = true; });
    if (wasm) {
      await page.route('**/*glue.js', async () => {});
      await page.route('**/navigation.js', route => route.fulfill({ status: 200, body: '' }));
    }
    const painted = async () => {
      await page.reload({ waitUntil: 'commit' });
      if (client) {
        await page.locator('#exact-root').waitFor({ state: 'attached' });
        await page.evaluate(() => new Promise(requestAnimationFrame));
        expect(await page.locator('#exact-root').innerHTML()).toBe('');
        return page.evaluate(() => getComputedStyle(document.documentElement).backgroundColor);
      }
      await page.evaluate(() => new Promise(resolve => {
        if (performance.getEntriesByType('paint').length) return resolve();
        new PerformanceObserver((_, observer) => { observer.disconnect(); resolve(); }).observe({ type: 'paint', buffered: true });
      }));
      return page.getByTestId('page').evaluate(node => getComputedStyle(node).backgroundColor);
    };
    const dark = client ? 'rgb(16, 17, 18)' : 'rgb(0, 0, 0)', light = client ? 'rgb(241, 242, 243)' : 'rgb(255, 255, 255)';
    expect(await painted()).toBe(dark);
    expect(await page.locator('meta[name=exact-scheme]').getAttribute('content')).toBe(key);
    expect(await page.locator('script').evaluateAll(nodes => nodes.filter(node => !node.src && node.textContent.includes('exact-scheme')).length)).toBe(1);
    if (interaction) expect(loaded).toBe(false);
    const shot = await page.screenshot();
    expect(await page.evaluate(async bytes => {
      const image = await createImageBitmap(new Blob([new Uint8Array(bytes)], { type: 'image/png' }));
      const canvas = document.createElement('canvas'); canvas.width = image.width; canvas.height = image.height;
      const context = canvas.getContext('2d'); context.drawImage(image, 0, 0);
      return [...context.getImageData(380, 280, 1, 1).data];
    }, [...shot])).toEqual(client ? [16, 17, 18, 255] : [0, 0, 0, 255]);
    await page.evaluate(() => { window.name = 'exact-copy-1'; });
    expect(await painted()).toBe(dark);
    if (interaction) expect(loaded).toBe(false);
    await page.evaluate(() => { window.name = ''; });
    expect(await painted()).toBe(dark);
    for (const value of ['"invalid"', '{', '"system"']) {
      await page.evaluate(([key, value]) => localStorage.setItem(key, value), [key, value]);
      expect(await painted()).toBe(light);
    }
    await page.evaluate(key => { localStorage.removeItem(key); localStorage.setItem('other-' + key, '"dark"'); }, key);
    expect(await painted()).toBe(light);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 600000);

test.each([false, true])('named windows restore normally outside a development grid (wasm: %s)', async wasm => {
  const command = glueDeclarations(readFileSync(new URL('../web/wasm/commit.js', import.meta.url), 'utf8'), ['runCommand']);
  const scheme = readFileSync(new URL('../web/scheme.js', import.meta.url), 'utf8');
  const server = Bun.serve({ port: 0, fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = null; export const statePrefix = () => "exact.state.";', { headers: { 'content-type': 'text/javascript' } });
    for (const [name, file] of [['commands.js', './commands.js'], ['frame-messages.js', '../web/frame-messages.js'], ['navigation.js', '../web/navigation.js'], ['prompt-glue.js', '../web/prompt-glue.js'], ['alert-message.js', '../web/alert-message.js'], ['menu-rows.js', '../web/menu-rows.js']]) {
      if (url.pathname === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(`<meta name="exact-scheme" content="exact.state.#scheme"><script>self.name='exact-copy-1';localStorage.setItem('exact.state.#scheme','"dark"');${scheme}</script>`, { headers: { 'content-type': 'text/html' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ colorScheme: 'light' });
    await page.goto(server.url.href);
    expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
    const chosen = await page.evaluate(async ({ wasm, command }) => {
      globalThis.exact = {};
      document.documentElement.style.colorScheme = '';
      if (wasm) {
        const choose = new Function('value', 'restoring = false', `${command}\nconst host={restoringScheme:restoring};const AGENT_ADMITTED=false;runCommand({name:'setScheme',args:[value]});`);
        choose('dark', true);
        const restored = document.documentElement.style.colorScheme;
        choose('light');
        return [restored, document.documentElement.style.colorScheme];
      }
      const choose = (await import('/commands.js')).setScheme(console.error);
      const restored = document.documentElement.style.colorScheme;
      choose('light');
      return [restored, document.documentElement.style.colorScheme];
    }, { wasm, command });
    expect(chosen).toEqual(['dark', 'light']);
    const [framed] = await Promise.all([page.waitForEvent('frameattached'), page.evaluate(() => {
      const frame = document.createElement('iframe');
      frame.name = 'exact-copy-2'; frame.src = '/framed'; document.body.append(frame);
    })]);
    await framed.waitForLoadState();
    expect(await framed.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
  } finally { await browser.close(); server.stop(true); }
});

test('the early Wasm restore follows its build and agent storage policy', async () => {
  const scheme = readFileSync(new URL('../web/scheme.js', import.meta.url), 'utf8');
  const server = Bun.serve({ port: 0, fetch(request) {
    const url = new URL(request.url), development = url.pathname === '/development';
    return new Response(`<meta name="exact-scheme" content="exact.state.#scheme" data-wasm${development ? ' data-development' : ''}><script>self.name='exact-copy-1';localStorage.setItem('exact.state.#scheme','"dark"');${scheme}</script>`, { headers: { 'content-type': 'text/html' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ colorScheme: 'light' });
    for (const development of [false, true]) for (const query of ['', '?agent', '?agent&storage=fixture']) {
      await page.goto(`${server.url}${development ? 'development' : 'production'}${query}`);
      expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe(development && query === '?agent' ? '' : 'dark');
    }
  } finally { await browser.close(); server.stop(true); }
});

test('the development error shell restores the app scheme before its client', async () => {
  const source = readFileSync(new URL('./dev.mjs', import.meta.url), 'utf8');
  const shell = glueNode(source, n => n.type === 'TemplateLiteral' && n.quasis[0]?.value.raw.startsWith('<!doctype html><meta charset="utf-8">') && n);
  const { schemeHead } = await import('../web/look.mjs');
  const { developmentStatePrefix } = await import('./glue.mjs');
  const html = new Function('schemeHead', 'developmentStatePrefix', 'developmentStoreName', 'app', 'client', 'seq', 'logicRevision', `return ${shell}`)(schemeHead, developmentStatePrefix, id => id, { id: 'fixture' }, () => '', 0, null);
  const server = Bun.serve({ port: 0, fetch() { return new Response(html, { headers: { 'content-type': 'text/html' } }); } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.addInitScript(() => localStorage.setItem('exact.state.@fixture/#scheme', '"dark"'));
    await page.goto(server.url.href);
    expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
  } finally { await browser.close(); server.stop(true); }
});

// A field below the page's fold inside a scroller, with the JS target's
// commands and the wasm target's focus commands to drive it.
const focusPage = () => Bun.serve({ port: 0, fetch(request) {
  const path = new URL(request.url).pathname;
  if (path === '/rt.js') return new Response('export const Hosts = {}, KeyEvent = null, Propagating = null, clock = {}; export const DEVELOPMENT_STORE = null; export const statePrefix = () => "exact.state.";', { headers: { 'content-type': 'text/javascript' } });
  for (const [name, file] of [['commands.js', './commands.js'], ['navigation.js', '../web/navigation.js']]) {
    if (path === `/${name}`) return new Response(hostFixtureFile(new URL(file, import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
  }
  return new Response(`<!doctype html><style>body{margin:0}#page-spacer{height:2400px}#scroller{height:200px;overflow:auto}#inner-spacer{height:3000px}</style>
    <div id="exact-root">
      <button id="top">Top</button>
      <div id="page-spacer"></div>
      <div id="scroller"><div id="inner-spacer"></div><input id="field" value=""></div>
    </div>`, { headers: { 'content-type': 'text/html' } });
} });

engineTest.chromium.each([false, true])('focus(id, preventScroll=true) focuses without scrolling ancestor scroller or page (wasm: %s)', async wasm => {
  const server = focusPage();
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ viewport: { width: 420, height: 600 } });
    await page.goto(server.url.href);
    const result = await page.evaluate(async wasm => {
      const root = document.getElementById('exact-root');
      const scroller = document.getElementById('scroller');
      const field = document.getElementById('field');
      const run = wasm
        ? async (...args) => {
            const { runFocusCommands } = await import('/navigation.js');
            runFocusCommands([{ name: 'focus', args }], { root, ready: true, inertAncestor: () => false, log: () => {} });
          }
        : async (...args) => {
            const { focus } = await import('/commands.js');
            focus(() => {}, () => true)(...args);
          };
      const observe = async fn => {
        const samples = [];
        const record = () => samples.push([scroller.scrollTop, window.scrollY]);
        scroller.addEventListener('scroll', record);
        window.addEventListener('scroll', record);
        record();
        await fn();
        record();
        for (let i = 0; i < 3; i++) {
          await new Promise(r => requestAnimationFrame(r));
          record();
        }
        scroller.removeEventListener('scroll', record);
        window.removeEventListener('scroll', record);
        return { active: document.activeElement?.id ?? null, samples, scrollerTop: scroller.scrollTop, pageY: window.scrollY };
      };
      const prevented = await observe(() => run('field', true));
      const alreadyFocused = await observe(async () => {
        await run('field');
        await run('field', false);
      });
      field.blur();
      const explicitFalse = await observe(() => run('field', false));
      field.blur();
      scroller.scrollTop = 0;
      window.scrollTo(0, 0);
      const omitted = await observe(() => run('field'));
      return { prevented, alreadyFocused, explicitFalse, omitted };
    }, wasm);
    expect(result.prevented.active).toBe('field');
    expect(result.prevented.samples.every(([s, p]) => s === 0 && p === 0)).toBe(true);
    expect(result.alreadyFocused.active).toBe('field');
    expect(result.alreadyFocused.samples.every(([s, p]) => s === 0 && p === 0)).toBe(true);
    expect(result.explicitFalse.active).toBe('field');
    expect(result.explicitFalse.scrollerTop).toBeGreaterThan(2000);
    expect(result.explicitFalse.pageY).toBeGreaterThan(1500);
    expect(result.omitted.active).toBe('field');
    expect(result.omitted.scrollerTop).toBeGreaterThan(2000);
    expect(result.omitted.pageY).toBeGreaterThan(1500);
  } finally { await browser.close(); server.stop(true); }
}, 30000);

// Firefox and WebKit fire no `blur` when the focused element is removed; the
// record of a `preventScroll` focus must not keep that element alive.
test.each([false, true])('a removed preventScroll focus target can be collected (wasm: %s)', async wasm => {
  const server = focusPage();
  try {
    for (const engine of await drivable(['chromium', 'firefox', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      try {
        const page = await browser.newPage();
        await page.goto(server.url.href);
        expect(await page.evaluate(async wasm => {
          const field = document.getElementById('field');
          if (wasm) {
            const { runFocusCommands } = await import('/navigation.js');
            runFocusCommands([{ name: 'focus', args: ['field', true] }], { root: document.getElementById('exact-root'), ready: true, inertAncestor: () => false, log: () => {} });
          } else {
            (await import('/commands.js')).focus(() => {}, () => true)('field', true);
          }
          const focused = document.activeElement === field;
          window.removed = new WeakRef(field);
          field.remove();
          return focused;
        }, wasm), engine).toBe(true);
        for (let i = 0; i < 5; i++) await page.requestGC();
        expect(await page.evaluate(() => window.removed.deref() === undefined), engine).toBe(true);
      } finally { await browser.close(); }
    }
  } finally { server.stop(true); }
}, 60000);
