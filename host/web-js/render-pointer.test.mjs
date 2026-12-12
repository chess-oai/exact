import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { webCompiler } from './module.mjs';
import { renderer } from './render.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const kinds = ['pointerdown', 'pointerup', 'pointermove', 'pointercancel'];
let dir, server, url;
beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  dir = mkdtempSync(resolve(root, 'target/render-pointer-test-'));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Render Pointer', app: { id: 'test.render-pointer', name: 'Render Pointer' }, host: { web: {} } }));
  writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request
  multi "/multi" render=request
${kinds.map(kind => `  ${kind} "/${kind}" render=request`).join('\n')}

component App
  state heard = 0
  state pressed = 0
  state trace = ""
  action hear
    heard = heard + 1
  action press
    pressed = pressed + 1
  action note(tag: string, e: PointerEvent)
    trace = \`\${trace} \${tag}:\${e.pointerId}\`
  action stopFirst(tag: string, e: PointerEvent)
    trace = \`\${trace} \${tag}:\${e.pointerId}\`
    if e.pointerId == 30
      stopPropagation()
  view
    column
${kinds.map(kind => `      if top(nav).name == "${kind}"
        button ${kind}=hear press=press testId="target" width=160 height=80
          text "Pointer"`).join('\n')}
      if top(nav).name == "multi"
        row
          box pointerdown=note("a-down") pointermove=note("a-move") pointerup=note("a-up") pointercancel=note("a-cancel") testId="pad-a" width=120 height=80 touch-action="none"
            text "A"
          box pointerdown=note("b-down") pointermove=note("b-move") pointerup=note("b-up") pointercancel=note("b-cancel") testId="pad-b" width=120 height=80 touch-action="none"
            text "B"
        box pointerdown=note("o-down") pointercancel=note("o-cancel") testId="blur-outer" width=120 height=80 touch-action="none"
          box pointerdown=note("i-down") pointercancel=stopFirst("i-cancel") testId="blur-inner" width=100 height=60 touch-action="none"
            text "Inner"
        text trace testId="trace"
      text \`heard=\${heard}, pressed=\${pressed}\` testId="result"
`);
  const dist = resolve(dir, 'dist');
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-pointer-test', '--out', dist, '--render', 'js'], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect(status, stdout + stderr).toBe(0);
  const render = renderer(dist); render.ahead = false;
  server = createServer((req, res) => serveBuildTree(dist, req, res, {
    pages: async (_id, location) => ({ ...await render(location), cacheControl: 'no-store' }),
  }));
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  url = `http://127.0.0.1:${server.address().port}`;
}, 120000);
afterAll(async () => {
  if (server) await new Promise(ok => server.close(ok));
  if (dir) rmSync(dir, { recursive: true, force: true });
});

for (const kind of kinds) test(`${kind}: a request renders and the adopted button delivers pointer and press events`, async () => {
  const response = await fetch(`${url}/${kind}`), html = await response.text();
  expect(response.status, html).toBe(200);
  expect(html).toContain('heard=0, pressed=0');
  expect(html).toContain('application/vnd.exact.checkpoint');
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(`${url}/${kind}`);
    await page.waitForFunction(() => !!document.querySelector('[data-testid="target"]')?.$pointer);
    const target = page.locator('[data-testid="target"]');
    const box = await target.boundingBox();
    await page.mouse.move(box.x + 30, box.y + 30);
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(resolve)));
    if (kind === 'pointercancel') {
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + 30, y: box.y + 30 }] });
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      await page.waitForFunction(() => document.querySelector('[data-testid="result"]').textContent === 'heard=1, pressed=0');
    }
    await page.mouse.down();
    await page.mouse.up();
    await page.waitForFunction(() => document.querySelector('[data-testid="result"]').textContent === 'heard=1, pressed=1');
    expect(await page.locator('[data-testid="result"]').textContent()).toBe('heard=1, pressed=1');
    if (kind === 'pointermove') {
      // The first move in a frame goes out in its own event; later ones in that frame wait for the next, which
      // sends the latest (#543).
      const sent = await page.evaluate(() => new Promise(done => requestAnimationFrame(() => {
        const el = document.querySelector('[data-testid="target"]'), r = el.getBoundingClientRect(), s = el.$pointer, send = s.pointermove;
        const xs = [];
        s.pointermove = (record, ...rest) => { xs.push(Math.round(record[0])); return send(record, ...rest); };
        const move = x => el.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, isPrimary: true, pointerId: 1, clientX: r.x + x, clientY: r.y + 5 }));
        move(1); const first = xs.length; move(2); move(3); const held = xs.length;
        requestAnimationFrame(() => { s.pointermove = send; done([first, held, xs]); });
      })));
      expect(sent).toEqual([1, 1, [1, 3]]);
    }
    expect(errors).toEqual([]);
  } finally { await browser.close(); }
}, 30000);

test('multi-touch: simultaneous touches on siblings and same node track independent pointerIds and blur cancels all (#3002)', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(`${url}/multi`);
    await page.waitForFunction(() => !!document.querySelector('[data-testid="pad-a"]')?.$pointer && !!document.querySelector('[data-testid="pad-b"]')?.$pointer);
    // Sibling simultaneous touches (including isPrimary: false) + lifting first while second moves & lifts.
    await page.evaluate(() => {
      const a = document.querySelector('[data-testid="pad-a"]'), b = document.querySelector('[data-testid="pad-b"]');
      const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect();
      const fire = (target, type, opts) => target.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'touch', ...opts }));
      fire(a, 'pointerdown', { pointerId: 10, isPrimary: true, button: 0, buttons: 1, clientX: ra.x + 10, clientY: ra.y + 10 });
      fire(b, 'pointerdown', { pointerId: 11, isPrimary: false, button: 0, buttons: 1, clientX: rb.x + 10, clientY: rb.y + 10 });
      fire(document, 'pointerup', { pointerId: 10, isPrimary: true, button: 0, buttons: 0, clientX: ra.x + 10, clientY: ra.y + 10 });
      fire(document, 'pointermove', { pointerId: 11, isPrimary: false, button: -1, buttons: 1, clientX: rb.x + 30, clientY: rb.y + 10 });
      fire(document, 'pointerup', { pointerId: 11, isPrimary: false, button: 0, buttons: 0, clientX: rb.x + 30, clientY: rb.y + 10 });
    });
    await page.waitForFunction(() => (document.querySelector('[data-testid="trace"]')?.textContent ?? '').includes('b-up:11'));
    expect((await page.locator('[data-testid="trace"]').textContent()).trim()).toBe('a-down:10 b-down:11 a-up:10 b-move:11 b-up:11');
    // Same-node two fingers + window blur cancels both active contacts.
    await page.evaluate(() => {
      const a = document.querySelector('[data-testid="pad-a"]'), ra = a.getBoundingClientRect();
      const fire = (id, x) => a.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', pointerId: id, isPrimary: id === 20, button: 0, buttons: 1, clientX: ra.x + x, clientY: ra.y + 10 }));
      fire(20, 8);
      fire(21, 24);
      window.dispatchEvent(new Event('blur'));
    });
    await page.waitForFunction(() => (document.querySelector('[data-testid="trace"]')?.textContent ?? '').includes('a-cancel:21'));
    expect((await page.locator('[data-testid="trace"]').textContent()).trim()).toBe('a-down:10 b-down:11 a-up:10 b-move:11 b-up:11 a-down:20 a-down:21 a-cancel:20 a-cancel:21');
    // Two touches on a nested node + window blur: stopPropagation() on touch 30 stops only touch 30's bubbling,
    // without dropping touch 31's pointercancel (#2778).
    await page.evaluate(() => {
      const inner = document.querySelector('[data-testid="blur-inner"]'), ri = inner.getBoundingClientRect();
      const fire = (id, x) => inner.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', pointerId: id, isPrimary: id === 30, button: 0, buttons: 1, clientX: ri.x + x, clientY: ri.y + 10 }));
      fire(30, 8);
      fire(31, 24);
      window.dispatchEvent(new Event('blur'));
    });
    await page.waitForFunction(() => (document.querySelector('[data-testid="trace"]')?.textContent ?? '').includes('o-cancel:31'));
    expect((await page.locator('[data-testid="trace"]').textContent()).trim()).toEndWith('i-down:30 o-down:30 i-down:31 o-down:31 i-cancel:30 i-cancel:31 o-cancel:31');
    expect(errors).toEqual([]);
  } finally { await browser.close(); }
}, 30000);
