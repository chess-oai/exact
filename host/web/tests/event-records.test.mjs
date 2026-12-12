import { afterAll, beforeAll, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../../scripts/coverage.mjs';
import { webCompiler } from '../../web-js/module.mjs';
import { renderedPages } from '../../web-js/rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../../..');
const wasmDist = process.env.EXACT_WEB_DIST;
const engines = await engineTests();
let dir, jsServer, wasmServer;
beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  dir = mkdtempSync(resolve(root, 'target/event-records-'));
  const id = wasmDist ? JSON.parse(readFileSync(resolve(wasmDist, 'exact.json'))).app.id : 'test.event-records';
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Events', app: { id, name: 'Events' } }));
  writeFileSync(resolve(dir, 'app.contract'), `keyframes leave
  to opacity=0

component App
  state presses = ""
  state pointers = ""
  state menus = ""
  state left = ""
  state shownLeft = ""
  state order = ""
  state shownF = true
  state shownA = true
  state shownP = true
  state body = ""
  action pressed(e: MouseEvent)
    presses = \`\${presses}\${e.detail}:\${e.pointerType};\`
  action down(e: PointerEvent)
    pointers = \`\${pointers}\${e.pointerType}:\${e.isPrimary ? "yes" : "no"};\`
  action menu(e: PointerEvent)
    menus = \`\${menus}\${e.isPrimary ? "yes" : "no"};\`
  action leave(e: FocusEvent)
    left = \`\${left}\${e.within ? "in" : "out"};\`
  action shownLeave(e: FocusEvent)
    shownLeft = \`\${shownLeft}\${e.within ? "in" : "out"};\`
  action heard(who: string, e: FocusEvent)
    order = \`\${order}\${who}:\${e.within ? "in" : "out"};\`
  action dropF(e: FocusEvent)
    shownF = false
  action dropA
    shownA = false
  action dropP(key: string)
    shownP = false
  action edit(value: string)
    body = value
  view
    column
      button "Press" testId="button" press=pressed contextmenu=menu touch-action="manipulation"
      box testId="box" tabindex=0 press=pressed width=100 height=60
        text "Press"
      scroll width=160 height=90 -exact-max-zoom=3
        box testId="zoom-press" width=140 height=80 press=pressed
          text "Zoom content"
      row
        box testId="a" pointerdown=down width=100 height=60 touch-action="none"
        box testId="b" pointerdown=down width=100 height=60 touch-action="none"
      text presses testId="presses"
      text pointers testId="pointers"
      text menus testId="menus"
      column focusout=leave
        input testId="field"
        button "Inside" testId="inside"
        box portal="shown"
          button "Moved" testId="moved"
      button "Outside" testId="outside"
      box id="shown" focusout=shownLeave
      text left testId="left"
      text shownLeft testId="shown-left"
      column focusout=heard("w1")
        if shownF
          input testId="f1" focusout=dropF
        input testId="after1"
      column focusin=heard("w2")
        if shownA
          column -exact-exit-animation="leave 10s linear both"
            input testId="a2" blur=dropA
        input testId="b2"
      column focusout=heard("w3")
        if shownP
          column portal="shown3"
            input testId="p3" key=dropP
      column id="shown3" focusout=heard("shown3")
      column id="far"
      column id="B" focusout=heard("B") portal="X"
        column id="A" focusout=heard("A") portal="far"
          column portal="B"
            input testId="t4"
      column id="X" portal="A"
      column focusin=heard("w5") focusout=heard("w5")
        input testId="s5"
        textarea testId="md5" value=body input=edit markup="markdown" portal="shown5"
      column id="shown5" focusin=heard("shown5") focusout=heard("shown5")
      text order testId="order"
`);
  const dist = resolve(dir, 'dist');
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'event-records', '--out', dist], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect(status, stdout + stderr).toBe(0);
  const serve = (tree) => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    const file = path === '/event-records.plan' ? resolve(dist, 'app.plan')
      : resolve(tree, path === '/' ? 'index.html' : path.slice(1));
    return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
  } });
  jsServer = serve(dist);
  if (wasmDist) wasmServer = serve(wasmDist);
}, 180_000);

afterAll(() => {
  jsServer?.stop(true);
  wasmServer?.stop(true);
  if (dir) rmSync(dir, { recursive: true, force: true });
});

for (const [engine, wasm] of [['chromium', false], ['firefox', false], ['webkit', false], ['chromium', true]]) {
  const check = wasm && !wasmDist ? need('fixture', 'build a wasm web dist and name it with EXACT_WEB_DIST') : engines[engine];
  check(`${engine} ${wasm ? 'wasm' : 'JS'} delivers click count, device and primary status`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ hasTouch: true });
      await page.goto(new URL('?agent', (wasm ? wasmServer : jsServer).url).href);
      if (wasm) {
        await page.waitForFunction(() => globalThis.exact?.reload && document.getElementById('exact-root')?.dataset.bootMs != null);
        await page.evaluate(async () => {
          await exact.ready;
          await exact.reload(new Uint8Array(await (await fetch('/event-records.plan')).arrayBuffer()), true);
        });
      }
      const button = page.getByTestId('button');
      const box = page.getByTestId('box');
      const heard = (name, value) => page.waitForFunction(([id, expected]) =>
        document.querySelector(`[data-testid="${id}"]`)?.textContent === expected, [name, value], { timeout: 5000 });
      await page.waitForFunction(() => document.querySelector('[data-testid="a"]')?.$pointer || document.querySelector('[data-testid="a"]')?.exactPointerDown);
      await button.click();
      await heard('presses', '1:mouse;');
      await button.dblclick();
      await heard('presses', '1:mouse;1:mouse;2:mouse;');
      for (const target of [button, box]) {
        await target.focus();
        await page.keyboard.press('Enter');
        await page.keyboard.press('Space');
      }
      await button.evaluate(el => el.click());
      await heard('presses', '1:mouse;1:mouse;2:mouse;0:;0:;0:;0:;0:;');
      await button.tap();
      await heard('presses', '1:mouse;1:mouse;2:mouse;0:;0:;0:;0:;0:;1:touch;');
      await button.evaluate(el => el.dispatchEvent(new PointerEvent('click', { bubbles: true, detail: -1, pointerType: 'pen' })));
      await heard('presses', '1:mouse;1:mouse;2:mouse;0:;0:;0:;0:;0:;1:touch;-1:pen;');
      await button.click({ button: 'right' });
      await heard('menus', 'no;');
      if (engine === 'chromium') await button.press('Shift+F10');
      else await button.evaluate(el => el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      await heard('menus', 'no;no;');
      await page.evaluate(() => {
        const emit = (node, type, id, isPrimary) => node.dispatchEvent(new PointerEvent(`pointer${type}`, {
          bubbles: true, pointerId: id, pointerType: 'touch', isPrimary,
          button: 0, buttons: type === 'down' ? 1 : 0,
        }));
        const [a, b] = ['a', 'b'].map(id => document.querySelector(`[data-testid="${id}"]`));
        emit(a, 'down', 20, true);
        emit(b, 'down', 21, false);
        emit(a, 'up', 20, true);
        emit(a, 'down', 22, false);
      });
      await page.getByTestId('a').click();
      await heard('pointers', 'touch:yes;touch:no;touch:no;mouse:yes;');
    } finally { await browser.close(); }
  }, 30_000);
  // #2782: a wrapper's `focusout` tells a move inside it from one out of it with no `id` on either side. A `portal`
  // element shown elsewhere is inside the wrapper that declares it, whose handlers hear its focus while those of the
  // box that shows it do not (LLP 1013.002 D1). A page's `<form>` whose controls shadow `parentNode` and the expandos
  // the walk reads is outside it.
  check(`${engine} ${wasm ? 'wasm' : 'JS'} FocusEvent.within answers for each listener`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage();
      await page.goto(new URL('?agent', (wasm ? wasmServer : jsServer).url).href);
      if (wasm) {
        await page.waitForFunction(() => globalThis.exact?.reload && document.getElementById('exact-root')?.dataset.bootMs != null);
        await page.evaluate(async () => {
          await exact.ready;
          await exact.reload(new Uint8Array(await (await fetch('/event-records.plan')).arrayBuffer()), true);
        });
      }
      await page.waitForFunction(() => document.getElementById('shown')?.contains(document.querySelector('[data-testid="moved"]')));
      await page.evaluate(() => {
        const form = document.createElement('form');
        form.innerHTML = '<input id="parentNode"><input name="$portal"><input name="exactPortalParent"><input name="dataset">';
        document.body.append(form);
      });
      for (const step of ['field', 'inside', 'outside', 'field', 'blur', 'field', 'moved', 'outside', 'field', 'form']) {
        await page.evaluate(id => id === 'blur' ? document.activeElement.blur()
          : id === 'form' ? document.getElementById('parentNode').focus()
          : document.querySelector(`[data-testid="${id}"]`).focus(), step);
      }
      await page.waitForFunction(() => document.querySelector('[data-testid="left"]')?.textContent.split(';').length > 6, null, { timeout: 5000 });
      expect(await page.getByTestId('left').textContent()).toBe('in;out;out;in;out;out;');
      expect(await page.getByTestId('shown-left').textContent()).toBe('');
    } finally { await browser.close(); }
  }, 30_000);
  // #2782: the handlers on a focus event's declaration path hear it once each, in that order, with `within` read as
  // each runs (LLP 1013.002 D1). The path is read before a handler can change the tree, so a field whose `focusout`
  // removes it still reaches its wrapper; a field a `blur` removes, though an exit keeps it on the page, is inside
  // nothing; nested movers hear in declaration order; a Markdown editor is moved in its field's place.
  check(`${engine} ${wasm ? 'wasm' : 'JS'} focus events go up their declaration path in order`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage();
      await page.goto(new URL('?agent', (wasm ? wasmServer : jsServer).url).href);
      if (wasm) {
        await page.waitForFunction(() => globalThis.exact?.reload && document.getElementById('exact-root')?.dataset.bootMs != null);
        await page.evaluate(async () => {
          await exact.ready;
          await exact.reload(new Uint8Array(await (await fetch('/event-records.plan')).arrayBuffer()), true);
        });
      }
      await page.waitForFunction(() => document.getElementById('shown5')?.querySelector('.exact-markdown-editor'));
      const order = page.getByTestId('order');
      const heard = async (steps, expected) => {
        const before = await order.textContent();
        for (const step of steps) {
          if (step === 'key') await page.keyboard.press('x');
          else await page.evaluate(id => (id === 'editor' ? document.querySelector('.exact-markdown-editor')
            : document.querySelector(`[data-testid="${id}"]`)).focus(), step);
        }
        await page.waitForFunction(length => document.querySelector('[data-testid="order"]').textContent.length >= length,
          before.length + expected.length, { timeout: 5000 });
        expect((await order.textContent()).slice(before.length)).toBe(expected);
      };
      await heard(['f1', 'after1'], 'w1:in;');
      await heard(['a2', 'b2'], 'w1:out;w2:out;w2:out;');
      // Chromium fires `focusout` as it removes the focused element; Firefox fires none.
      await heard(['p3', 'key'], engine === 'chromium' ? 'w3:out;' : '');
      await heard(['t4', 'outside'], 'A:out;B:out;');
      await heard(['s5', 'editor', 'outside'], 'w5:out;w5:in;w5:in;w5:out;');
      expect(await page.evaluate(() => document.getElementById('shown5').querySelectorAll('textarea').length)).toBe(0);
    } finally { await browser.close(); }
  }, 30_000);
}

engines.chromium('zoom holds a single tap and delivers its original click count and device', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ hasTouch: true });
    await page.goto(new URL('?agent', jsServer.url).href);
    await page.waitForFunction(() => document.querySelector('[data-exact-zoom-layer]') && typeof globalThis.exact?.agentSettled === 'function');
    await page.evaluate(() => {
      globalThis.clicks = [];
      addEventListener('click', event => clicks.push([event.detail, event.pointerType ?? '', event.isTrusted]), true);
    });
    await page.getByTestId('zoom-press').tap();
    expect(await page.evaluate(() => clicks)).toEqual([[1, 'touch', true]]);
    expect(await page.getByTestId('presses').textContent()).toBe('');
    await page.evaluate(() => exact.agentSettled({ op: 'clock', to: 299 }));
    expect(await page.evaluate(() => clicks)).toEqual([[1, 'touch', true]]);
    expect(await page.getByTestId('presses').textContent()).toBe('');
    await page.evaluate(() => exact.agentSettled({ op: 'clock', to: 300 }));
    expect(await page.evaluate(() => clicks)).toEqual([[1, 'touch', true], [1, '', false]]);
    expect(await page.getByTestId('presses').textContent()).toBe('1:touch;');
  } finally { await browser.close(); }
});

engines.chromium('a rendered page retains the press sample that wakes it, including with a connected page module', async () => {
  const fixture = `routes nav
  home "/" render=build activate=interaction

component App
  state sample = ""
  state opened = false
  state focused = false
  action picked(e: MouseEvent)
    sample = \`\${sample}\${e.detail}:\${e.pointerType}:\${e.clientX}:\${e.clientY}:\${e.shiftKey ? "shift" : ""};\`
  action open
    opened = true
  action focusField
    focused = true
  view
    column
      button "Press" press=picked
      button "Open" press=open
      if opened
        input autofocus=true focus=focusField
      text (focused ? "focused" : "") testId="focused"
      text sample testId="sample"
`;
  const module = 'modules/web/index.js';
  for (const files of [{}, { [module]: 'export function connect() { globalThis.connected = true; }' }]) {
    await renderedPages(fixture, async (_, html, dist) => {
      const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
        const path = new URL(request.url).pathname;
        if (path === '/') return new Response(html(''), { headers: { 'Content-Type': 'text/html' } });
        const file = Bun.file(resolve(dist, path.slice(1)));
        return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
      } });
      const browser = await suiteBrowser('chromium');
      try {
        const page = await browser.newPage();
        await page.goto(server.url.href);
        if (files[module]) await page.waitForFunction(() => globalThis.connected);
        expect(await page.evaluate(() => self.exact.ready)).toBeUndefined();
        await page.getByRole('button', { name: 'Press' }).click({ modifiers: ['Shift'] });
        await page.waitForFunction(() => document.querySelector('[data-testid="sample"]').textContent);
        expect(await page.getByTestId('sample').textContent()).toBe('1:mouse:0:0:;');
        await page.goto(server.url.href);
        if (files[module]) await page.waitForFunction(() => globalThis.connected);
        await page.evaluate(() => {
          const button = document.querySelector('button');
          const event = new PointerEvent('click', {
            bubbles: true, cancelable: true, detail: 2, pointerType: 'pen',
          });
          button.dispatchEvent(event);
          button.dispatchEvent(event);
        });
        await page.waitForFunction(() => document.querySelector('[data-testid="sample"]').textContent.split(';').length > 2);
        expect(await page.getByTestId('sample').textContent()).toBe('2:pen:0:0:;2:pen:0:0:;');
        await page.goto(server.url.href);
        await page.getByRole('button', { name: 'Open' }).click();
        await page.locator('input').waitFor();
        expect(await page.evaluate(() => document.activeElement.textContent)).toBe('Open');
        expect(await page.getByTestId('focused').textContent()).toBe('');
      } finally {
        await browser.close();
        server.stop(true);
      }
    }, files);
  }
}, 60_000);

engines.chromium('a web module emitting press delivers a neutral MouseEvent', async () => {
  const cases = [
    ['expanded', 'log = `${log}${e.detail}:${e.pointerType}:${e.clientX}:${e.clientY};`', '0::0:0;'],
    ['legacy', 'log = `${log}${e.clientX}:${e.clientY};`', '0:0;'],
  ];
  const browser = await suiteBrowser('chromium');
  try {
    for (const [name, body, expected] of cases) {
      const appDir = mkdtempSync(resolve(root, `target/event-records-module-${name}-`));
      let server;
      try {
        writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({
          name: 'Module Press', app: { id: `test.module-press-${name}`, name: 'Module Press' }, modules: ['press-module'],
        }));
        writeFileSync(resolve(appDir, 'app.contract'), `component App
  state log = ""
  action pressed(e: MouseEvent)
    ${body}
  view
    column
      press-module press=pressed
      text log testId="log"
`);
        mkdirSync(resolve(appDir, 'modules/web'), { recursive: true });
        writeFileSync(resolve(appDir, 'modules/web/index.js'), `
          export const abi = 1;
          export const roster = { 'press-module': { snapshot: false } };
          export function create(_tag, _element, _props, event) {
            globalThis.emitNativePress = () => event(0);
            return {};
          }
          export function setProps() {}
          export function destroy() {}
        `);
        const dist = resolve(appDir, 'dist');
        const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', `module-press-${name}`, '--out', dist], {
          cwd: root, env: { ...process.env, EXACT_APP_DIR: appDir }, stdout: 'pipe', stderr: 'pipe',
        });
        const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
        expect(status, stdout + stderr).toBe(0);
        server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
          const path = new URL(request.url).pathname;
          const file = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
          return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
        } });
        const page = await browser.newPage();
        await page.goto(new URL('?agent', server.url).href);
        await page.waitForFunction(() => typeof globalThis.emitNativePress === 'function' && typeof globalThis.exact?.agentSettled === 'function');
        await page.evaluate(() => globalThis.emitNativePress());
        await page.waitForFunction(() => document.querySelector('[data-testid="log"]')?.textContent || exact.journal.some(line => line.includes('refused')), null, { timeout: 5000 });
        expect(await page.getByTestId('log').textContent(), name).toBe(expected);
        const logs = await page.evaluate(() => exact.agentSettled({ op: 'logs' }));
        expect(logs.lines.filter(line => line.includes('refused')), name).toEqual([]);
        await page.close();
      } finally {
        server?.stop(true);
        rmSync(appDir, { recursive: true, force: true });
      }
    }
  } finally { await browser.close(); }
}, 60_000);
