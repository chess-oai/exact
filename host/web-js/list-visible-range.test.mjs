// Real-browser verification of `visiblerangechange` on virtualized lists
// (`host/web-js/list.js` + `list-visible.js` + `host/web/collection-glue.js`,
// plus end-to-end compiled `.contract` via `host/web-js/build.mjs`).
import { beforeAll, afterAll, test as bunTest, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { cdpBrowser, chromium, DESKTOP_INPUT } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webCompiler } from './module.mjs';

const { unavailable } = chromium();
const test = need('chrome', unavailable, { test: bunTest });
let server, cdp, evaluate, call;
const suite = unavailable ? null : await cdpBrowser({ args: [DESKTOP_INPUT] });

beforeAll(async () => {
  if (unavailable) return;
  server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/names.js') return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    const file = path.startsWith('/web/') ? `..${path}` : existsSync(new URL(`.${path}`, import.meta.url)) ? `.${path}` : `../web${path}`;
    return new Response(path.endsWith('.js') ? readFileSync(new URL(file, import.meta.url)) : '<!doctype html><body style="margin:0"><main id="exact-root"></main>', {
      headers: { 'content-type': path.endsWith('.js') ? 'text/javascript' : 'text/html' },
    });
  } });
  ({ cdp } = suite);
  const { sessionId } = await suite.page();
  call = (method, params) => cdp.send(method, params, sessionId);
  evaluate = async expression => {
    const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  await call('Page.navigate', { url: `http://127.0.0.1:${server.port}` });
  await evaluate(`Promise.all([import('/rt.js'), import('/list.js')]).then(([rt, list]) => { globalThis.rt = rt; globalThis.list = list; rt.clock.agent = true; })`);
}, 60_000);

afterAll(async () => {
  await suite?.close();
  server?.stop(true);
}, 60_000);

test('4000-row virtualized list fires once at first port, stays silent inside a row, and tracks cross-row, resize, measurement, data, fixed content, and gap', async () => {
  const result = await evaluate(`(async () => {
    const root = document.getElementById('exact-root');
    root.innerHTML = '';
    const el = document.createElement('div');
    el.style.cssText = 'height:850px;width:400px;overflow-y:auto;overflow-x:hidden;display:block';
    root.append(el);
    const items = rt.sig(Array.from({ length: 4000 }, (_, i) => i));
    const rowHeight = rt.sig(170);
    const log = [];
    const own = rt.scope(() => list.vl(el, () => items(), i => i(), (w, i) => {
      const row = document.createElement('div');
      row.textContent = String(i());
      rt.effect(() => { row.style.height = rowHeight() + 'px'; });
      w.append(row);
    }, {
      est: 170, pw: [], ph: [850],
      keep: () => [0, 3999],
      range: (s, e) => { log.push([s, e]); },
    }));
    rt.settled();
    const settle = async () => {
      await exact.lists.pending();
      for (let i = 0; i < 4; i++) {
        await exact.lists.settle();
        await new Promise(r => requestAnimationFrame(r));
      }
    };
    await settle();
    const initial = log.slice();

    // Scroll 1 px: row 5 enters -> [0, 6].
    el.scrollTop = 1;
    await settle();
    const afterOne = log.slice();

    // 20 sub-row scroll steps inside (1, 169): ZERO extra calls!
    const countBefore = log.length;
    for (let y = 10; y <= 165; y += 8) {
      el.scrollTop = y;
      await settle();
    }
    const countAfterSubRow = log.length;

    // Cross row 0's end at y = 170 -> [1, 6].
    el.scrollTop = 170;
    await settle();
    const afterCross = log.at(-1);

    // Jump deep to row 2000 (y = 340000) -> [2000, 2005].
    el.scrollTop = 340000;
    await settle();
    const afterDeep = log.at(-1);

    // Resize port 850 -> 510 -> [2000, 2003].
    el.style.height = '510px';
    await settle();
    const afterResize = log.at(-1);

    // Back to top, then row measurement shrinks 170 -> 85 -> [0, 6].
    el.scrollTop = 0;
    await settle();
    rt.act(() => rt.W(rowHeight, 85))();
    await settle();
    const afterShrink = log.at(-1);

    // Data shrinks 4000 -> 2 -> [0, 2], then clears -> [0, 0].
    rt.act(() => rt.W(items, [0, 1]))();
    await settle();
    const afterTwo = log.at(-1);
    rt.act(() => rt.W(items, []))();
    await settle();
    const afterEmpty = log.at(-1);

    // Data grows 0 -> 10 -> [0, 6] (510 / 85 = 6).
    rt.act(() => rt.W(items, Array.from({ length: 10 }, (_, i) => i)))();
    await settle();
    const afterRegrow = log.at(-1);

    rt.end(own);
    el.remove();
    rt.settled();

    // Empty list on first mount fires [0, 0] exactly once.
    const emptyEl = document.createElement('div');
    emptyEl.style.cssText = 'height:300px;width:400px;overflow-y:auto;display:block';
    root.append(emptyEl);
    const emptyLog = [];
    const emptyOwn = rt.scope(() => list.vl(emptyEl, () => [], i => i(), (w, i) => {
      const row = document.createElement('div'); row.style.height = '100px'; w.append(row);
    }, { est: 100, pw: [], ph: [300], range: (s, e) => { emptyLog.push([s, e]); } }));
    rt.settled();
    await settle();
    await settle();
    rt.end(emptyOwn);
    emptyEl.remove();
    rt.settled();

    return { initial, afterOne, subRowDelta: countAfterSubRow - countBefore, afterCross, afterDeep, afterResize, afterShrink, afterTwo, afterEmpty, afterRegrow, emptyLog };
  })()`);

  expect(result.initial).toEqual([[0, 5]]);
  expect(result.afterOne).toEqual([[0, 5], [0, 6]]);
  expect(result.subRowDelta).toBe(0);
  expect(result.afterCross).toEqual([1, 6]);
  expect(result.afterDeep).toEqual([2000, 2005]);
  expect(result.afterResize).toEqual([2000, 2003]);
  expect(result.afterShrink).toEqual([0, 6]);
  expect(result.afterTwo).toEqual([0, 2]);
  expect(result.afterEmpty).toEqual([0, 0]);
  expect(result.afterRegrow).toEqual([0, 6]);
  expect(result.emptyLog).toEqual([[0, 0]]);
}, 60_000);

test('compiled Contract app delivers visiblerangechange end-to-end on Web JS target', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/visible-range-web-'));
  let appServer;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Visible Range Web', app: { id: 'test.visible-range', name: 'Visible Range Web' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state start = -1
  state end = -1
  state calls = 0
  action shown(s: number, e: number)
    start = s
    end = e
    calls = calls + 1
  view
    column width="100%" height=890
      text \`\${start}:\${end}:\${calls}\` testId="status" height=40
      list id="grid" testId="grid" virtualized=true height=850 estimated-item-height=170 visiblerangechange=shown
        for r in range(4000) key=r
          row height=170
            text \`\${r}\`
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'visible-range-web', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    appServer = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      if (path.startsWith('/shared/')) return new Response(Bun.file(resolve(root, 'host/web', path.slice('/shared/'.length))));
      const file = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    const { sessionId } = await suite.page();
    const appEval = async expr => {
      const res = await cdp.send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true }, sessionId);
      if (res.exceptionDetails) throw Error(res.exceptionDetails.exception?.description ?? res.exceptionDetails.text);
      return res.result.value;
    };
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 800, height: 1000, deviceScaleFactor: 1, mobile: false }, sessionId);
    await cdp.send('Page.navigate', { url: appServer.url.href }, sessionId);
    const out = await appEval(`(async () => {
      for (let i = 0; i < 100 && !globalThis.exact?.lists; i++) await new Promise(r => setTimeout(r, 20));
      const settle = async () => {
        await globalThis.exact.lists.pending();
        for (let i = 0; i < 4; i++) {
          await globalThis.exact.lists.settle();
          await new Promise(r => requestAnimationFrame(r));
        }
      };
      await settle();
      const read = () => document.querySelector('[data-testid="status"]')?.textContent?.trim();
      const grid = document.querySelector('[data-testid="grid"]');
      const s0 = read();
      grid.scrollTop = 10;
      await settle();
      const s1 = read();
      for (const y of [20, 50, 100, 150, 169]) {
        grid.scrollTop = y;
        await settle();
      }
      const s2 = read();
      grid.scrollTop = 170;
      await settle();
      const s3 = read();
      return { s0, s1, s2, s3 };
    })()`);
    expect(out).toEqual({ s0: '0:5:1', s1: '0:6:2', s2: '0:6:2', s3: '1:6:3' });
  } finally {
    appServer?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);
