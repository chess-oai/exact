// Issue #3769: a modal route with `cancel=action` runs that action when a user
// dismissal attempt (Escape, outside click, or browser Back) is refused by
// `closedby="none"` or a disabled `navigationBack` control, while keeping the
// sheet mounted so the app can open an `alertdialog` over it. Tested on both
// the Web JS target and (when built) the Web Wasm target.
import { afterAll, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { webCompiler } from '../../web-js/module.mjs';
import { withLook } from '../look.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const TARGET = resolve(ROOT, 'target');
const defaultWasmDist = resolve(ROOT, 'host/web/dist');
const wasmDist = process.env.EXACT_WEB_DIST ?? (existsSync(resolve(defaultWasmDist, 'app.wasm')) ? defaultWasmDist : null);

const APP = `routes nav
  home "/"
    edit "/edit"

component App
  state dirty = true
  state backDisabled = false
  state cancels = 0
  state closed = 0

  action openEdit
    nav = push(nav, "/edit")
  action makeClean
    dirty = false
  action makeDirty
    dirty = true
  action setBackDisabled(v: bool)
    backDisabled = v
  action closeSheet
    closed = closed + 1
    nav = back(nav)
  action askToSave
    cancels = cancels + 1
    showModal("discard")
  action discardChanges
    dirty = false
    closed = closed + 1
    nav = back(nav)

  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` testId="route-home" position="absolute" inset=0 padding=16 gap=8
            text \`cancels=\${cancels} closed=\${closed}\` testId="status"
            button press=openEdit testId="open-edit"
              text "Edit"
            button press=makeClean testId="make-clean"
              text "Clean"
            button press=makeDirty testId="make-dirty"
              text "Dirty"
            button press=setBackDisabled(true) testId="disable-back"
              text "Disable Back"
            button press=setBackDisabled(false) testId="enable-back"
              text "Enable Back"
        if e.name == "edit"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" navigationDetent="medium" closedby=(dirty ? "none" : "any") cancel=askToSave testId="route-edit" position="absolute" inset=0 padding=16 gap=8
            header display="flex" align-items="center" justify-content="space-between"
              button id="back" press=closeSheet disabled=backDisabled testId="edit-back"
                text "Cancel"
              text "Edit Note" role="heading"
            text \`sheet cancels=\${cancels}\` testId="sheet-status"
            box id="inner-child" testId="inner-child"
              text "Draft"
      dialog id="discard" role="alertdialog" aria-label="Discard changes?" testId="discard-alert"
        text "Unsaved edits will be lost."
        button press=discardChanges destructive=true commandfor="discard" command="close" testId="confirm-discard"
          text "Discard"
        button commandfor="discard" command="close" testId="confirm-keep"
          text "Keep editing"
`;

const style = withLook(readFileSync(resolve(ROOT, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
const tmpDirs = [];
afterAll(() => {
  for (const dir of tmpDirs) rmSync(dir, { recursive: true, force: true });
});

function serveJsApp() {
  mkdirSync(TARGET, { recursive: true });
  const dir = mkdtempSync(resolve(TARGET, 'modal-cancel-js-'));
  tmpDirs.push(dir);
  writeFileSync(resolve(dir, 'app.contract'), APP);
  const comp = webCompiler();
  if (comp.cmd === 'cargo') throw new Error('build exact-web-js first: cargo build -p exact-web-js');
  const compiled = spawnSync(comp.cmd, [...(comp.prefix ?? []), 'js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
  expect(compiled.status, compiled.stderr).toBe(0);
  const server = Bun.serve({
    port: 0,
    hostname: '127.0.0.1',
    fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path || path === 'edit') {
        return new Response(
          `<meta name="viewport" content="width=device-width, initial-scale=1"><style>${style}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from '/app.js';app();</script>`,
          { headers: { 'content-type': 'text/html' } },
        );
      }
      const bases = path.startsWith('web/') ? [resolve(ROOT, 'host')] : [dir, resolve(ROOT, 'host/web-js'), resolve(ROOT, 'host/web')];
      const file = bases.map((base) => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    },
  });
  return { url: server.url.href, stop: () => server.stop(true) };
}

function serveWasmApp() {
  mkdirSync(TARGET, { recursive: true });
  const dir = mkdtempSync(resolve(TARGET, 'modal-cancel-wasm-'));
  tmpDirs.push(dir);
  writeFileSync(resolve(dir, 'app.contract'), APP);
  const built = spawnSync('cargo', ['run', '-q', '-p', 'contract', '--', 'build', resolve(dir, 'app.contract'), '-o', resolve(dir, 'app.plan')], { cwd: ROOT, encoding: 'utf8' });
  expect(built.status, built.stderr).toBe(0);
  const server = Bun.serve({
    port: 0,
    hostname: '127.0.0.1',
    fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path || path === 'edit') return new Response(Bun.file(resolve(wasmDist, 'index.html')));
      if (path === '__plan') return new Response(Bun.file(resolve(dir, 'app.plan')));
      const fromDist = resolve(wasmDist, path);
      if (existsSync(fromDist)) return new Response(Bun.file(fromDist));
      const fromWeb = resolve(ROOT, 'host/web', path);
      return existsSync(fromWeb) ? new Response(Bun.file(fromWeb)) : new Response('Not found', { status: 404 });
    },
  });
  return { url: server.url.href, stop: () => server.stop(true) };
}

async function runModalCancelScenario(page, baseUrl, wasm = false) {
  await page.goto(baseUrl);
  if (wasm) {
    await page.waitForFunction(() => globalThis.exact?.reload && document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10_000 });
    await page.evaluate(async () => {
      await exact.ready;
      await exact.reload(new Uint8Array(await (await fetch('/__plan')).arrayBuffer()), true);
    });
  }
  await page.getByTestId('open-edit').waitFor({ state: 'visible' });

  // 1. Open dirty edit sheet (closedby="none").
  await page.getByTestId('open-edit').click();
  await page.getByTestId('route-edit').waitFor({ state: 'visible' });

  // Escape is refused -> fires cancel=askToSave -> opens alertdialog over the still-open sheet.
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=1');
  expect(await page.getByTestId('route-edit').isVisible()).toBe(true);

  // Dismiss alert via "Keep editing": sheet remains open.
  await page.getByTestId('confirm-keep').click();
  await page.waitForFunction(() => !document.querySelector('#discard')?.open);
  expect(await page.getByTestId('route-edit').isVisible()).toBe(true);

  // Outside backdrop click above the medium sheet is refused -> fires cancel=askToSave again.
  await page.mouse.click(195, 40);
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=2');
  await page.getByTestId('confirm-keep').click();
  await page.waitForFunction(() => !document.querySelector('#discard')?.open);

  // Browser Back while dirty is refused -> URL stays on /edit and cancel=askToSave runs.
  await page.evaluate(() => history.back());
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=3');
  expect(new URL(page.url()).pathname).toBe('/edit');
  await page.getByTestId('confirm-keep').click();
  await page.waitForFunction(() => !document.querySelector('#discard')?.open);

  // A bubbling cancel from a descendant (such as a file input) must not fire the modal route's cancel.
  await page.evaluate(() => {
    document.getElementById('inner-child').dispatchEvent(new Event('cancel', { bubbles: true }));
  });
  await page.waitForTimeout(50);
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=3');
  expect(await page.evaluate(() => document.querySelector('#discard')?.open)).toBe(false);

  // Discard closes both alert and sheet.
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  await page.getByTestId('confirm-discard').click();
  await page.waitForFunction(() => !document.querySelector('[data-testid="route-edit"]'));
  expect(await page.getByTestId('status').textContent()).toBe('cancels=4 closed=1');

  // 2. Clean sheet (closedby="any") with enabled Back: Escape closes without firing cancel.
  await page.getByTestId('open-edit').click();
  await page.getByTestId('route-edit').waitFor({ state: 'visible' });
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => !document.querySelector('[data-testid="route-edit"]'));
  expect(await page.getByTestId('status').textContent()).toBe('cancels=4 closed=2');

  // 3. Clean sheet (closedby="any") with disabled Back: Escape and outside click fire cancel.
  await page.getByTestId('disable-back').click();
  await page.getByTestId('open-edit').click();
  await page.getByTestId('route-edit').waitFor({ state: 'visible' });
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=5');
  await page.getByTestId('confirm-keep').click();
  await page.waitForFunction(() => !document.querySelector('#discard')?.open);
  await page.mouse.click(195, 40);
  await page.waitForFunction(() => document.querySelector('#discard')?.matches(':modal'));
  expect(await page.getByTestId('sheet-status').textContent()).toBe('sheet cancels=6');
}

test('Web JS: refused modal route dismissal fires cancel and opens alert over sheet', async () => {
  const server = serveJsApp();
  const browser = await suiteBrowser('chromium');
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, reducedMotion: 'reduce' });
  try {
    const page = await context.newPage();
    await runModalCancelScenario(page, server.url, false);
  } finally {
    await context.close();
    server.stop();
  }
}, 60_000);

const wasmTest = need('fixture', wasmDist ? null : 'build a wasm web dist first (bun host/web/build.mjs caltrain-web --wasm)');
wasmTest('Web Wasm: refused modal route dismissal fires cancel and opens alert over sheet', async () => {
  const server = serveWasmApp();
  const browser = await suiteBrowser('chromium');
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, reducedMotion: 'reduce' });
  try {
    const page = await context.newPage();
    await runModalCancelScenario(page, server.url, true);
  } finally {
    await context.close();
    server.stop();
  }
}, 60_000);
