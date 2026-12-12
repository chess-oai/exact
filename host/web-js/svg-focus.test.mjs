// LLP 1055.000 D17: SVG shape `focus`, `blur`, `tabindex`, `focus(id)`,
// Enter/Space keyboard activation of `press=`, dynamic `tabindex`, `<defs>`
// refusal, and `<use>` shadow-copy isolation on Web JS and `--wasm`.
import { afterAll, beforeAll, expect, test as bunTest } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webRequestURL } from '../../scripts/origin.mjs';
import { withLook } from '../web/look.mjs';
import { buildTreeFile, sendStaticBody, serveStatic, webContentType } from '../web/serve.mjs';
import { webCompiler } from './module.mjs';

const { unavailable } = chromium();
const jsTest = need('chrome', unavailable, { test: bunTest });
const wasmTest = unavailable
  ? jsTest
  : need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build', { test: bunTest });
const root = resolve(import.meta.dir, '../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1]
  .replace(/\/\*[\s\S]*?\*\//g, '').replace(/\s*\n\s*/g, '').replace(/\s*([{};,>])\s*/g, '$1').replace(/:\s+/g, ':').replace(/;}/g, '}');
const jsHtml = `<!doctype html><style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`;

const SOURCE = `component App
  state log = ""
  state pressed = ""
  state dynTab = 0
  action onFocus(tag: string)
    log = log == "" ? \`F:\${tag}\` : \`\${log} F:\${tag}\`
  action onBlur(tag: string)
    log = log == "" ? \`B:\${tag}\` : \`\${log} B:\${tag}\`
  action onPress(tag: string)
    pressed = pressed == "" ? tag : \`\${pressed} \${tag}\`
  action focusTriB
    focus("tri-b")
  action focusDef
    focus("def-circle")
  action dropFocus
    blur()
  action blurOther
    blur("tri-a")
  action blurLn
    blur("ln")
  action hideDyn
    dynTab = -1
  view
    main padding=16
      button "Before" testId="before"
      svg width=160 height=120 viewBox="0 0 160 120" testId="svg"
        defs
          circle id="def-circle" testId="def-circle" cx=10 cy=10 r=8 fill="#999999" tabindex=0 focus=onFocus("def") blur=onBlur("def")
          rect id="sym-box" x=0 y=0 width=20 height=20 fill="#8b5cf6" tabindex=0 focus=onFocus("sym") blur=onBlur("sym")
        path id="tri-a" testId="tri-a" d="M10 10 L90 10 L90 90 Z" fill="#2563eb" tabindex=0 focus=onFocus("a") blur=onBlur("a") press=onPress("a")
        path id="tri-b" testId="tri-b" d="M10 10 L10 90 L90 90 Z" fill="#16a34a" tabindex=-1 focus=onFocus("b") blur=onBlur("b") press=onPress("b")
        circle id="dyn" testId="dyn" cx=120 cy=30 r=14 fill="#f59e0b" tabindex=dynTab focus=onFocus("dyn") blur=onBlur("dyn")
        line id="ln" testId="ln" x1=100 y1=60 x2=150 y2=60 stroke="#111111" stroke-width=4 tabindex=0 focus=onFocus("ln") blur=onBlur("ln")
        use id="used" testId="used" href="#sym-box" x=110 y=70 tabindex=0 focus=onFocus("u") blur=onBlur("u") press=onPress("u")
        text "Slice" id="lbl" testId="lbl" textX=10 textY=112 fill="#111111" tabindex=0 focus=onFocus("txt") blur=onBlur("txt")
        rect id="gone" testId="gone" x=0 y=0 width=10 height=10 fill="#ef4444" display="none" tabindex=0 focus=onFocus("gone")
      button "After" testId="after"
      button "FocusB" testId="focus-b" press=focusTriB
      button "FocusDef" testId="focus-def" press=focusDef
      button "Blur" testId="blur-btn" press=dropFocus
      button "BlurOther" testId="blur-other" press=blurOther
      button "BlurLn" testId="blur-ln" press=blurLn
      button "HideDyn" testId="hide-dyn" press=hideDyn
      text log testId="log"
      text pressed testId="pressed"
`;

function usePlan(plan) {
  const instantiate = WebAssembly.instantiateStreaming;
  WebAssembly.instantiateStreaming = async (...args) => {
    const res = await instantiate(...args), w = res.instance.exports;
    if (!w.exact_boot) return res;
    let input;
    return {
      ...res,
      instance: {
        exports: {
          ...w,
          exact_in: n => (input = w.exact_in(n)),
          exact_boot(width, height, n, prefs) {
            const launch = new Uint8Array(w.memory.buffer, input, n).slice(), ptr = w.exact_in(plan.length + n);
            const mem = new Uint8Array(w.memory.buffer, ptr, plan.length + n);
            mem.set(plan);
            mem.set(launch, plan.length);
            return w.exact_boot_plan(plan.length, width, height, n, prefs);
          },
        },
      },
    };
  };
}

let dir, site, plan, browser;
const servers = {};
const listen = handler => new Promise((ok, fail) => {
  const server = createServer(handler);
  server.on('error', fail);
  server.listen(0, '127.0.0.1', () => ok({ server, url: `http://127.0.0.1:${server.address().port}/` }));
});
const serveDir = baseDir => listen((req, res) => {
  const path = req.url?.startsWith('/') && !req.url.startsWith('//') ? webRequestURL(req.url)?.pathname : null;
  const roots = path?.startsWith('/web/') ? [resolve(root, 'host')] : [baseDir, import.meta.dir, resolve(root, 'host/web')];
  const hit = path && roots.map(base => buildTreeFile(base, path)).find(Boolean);
  if (!hit) { res.writeHead(404); res.end('Not found'); return; }
  sendStaticBody(req, res, readFileSync(hit.path), { 'content-type': webContentType(hit.route), 'cache-control': 'no-store' });
});
const serve = target => target === 'wasm'
  ? listen((req, res) => serveStatic(resolve(process.env.EXACT_WEB_DIST), req, res))
  : serveDir(site);

beforeAll(async () => {
  if (unavailable) return;
  const { cmd, env } = webCompiler();
  if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-svg-focus-')));
  site = resolve(dir, 'site');
  mkdirSync(site);
  writeFileSync(resolve(site, 'index.html'), jsHtml);
  writeFileSync(resolve(site, 'app.contract'), SOURCE);
  const r = spawnSync(cmd, ['js', resolve(site, 'app.contract'), '-o', site], { encoding: 'utf8', env });
  if (r.status !== 0) throw new Error(`compile failed:\n${r.stdout}\n${r.stderr}`);
  plan = [...readFileSync(resolve(site, 'app.plan'))];
  servers.js = await serve('js');
  if (process.env.EXACT_WEB_DIST) servers.wasm = await serve('wasm');
  browser = await suiteBrowser();
}, 60_000);

afterAll(async () => {
  await browser?.close();
  await Promise.all(Object.values(servers).map(s => new Promise(ok => s.server.close(ok))));
  if (dir) rmSync(dir, { recursive: true, force: true });
}, 60_000);

for (const [target, runTest] of [['js', jsTest], ['wasm', wasmTest]]) {
  runTest(`SVG shapes support tabindex, focus/blur, focus(id), Enter/Space press, and use isolation (${target})`, async () => {
    const page = await browser.newPage({ viewport: { width: 420, height: 360 } });
    try {
      const errors = [];
      page.on('pageerror', err => errors.push(err.message));
      if (target === 'wasm') await page.addInitScript(usePlan, plan);
      await page.goto(servers[target].url);
      if (target === 'wasm') {
        await page.waitForFunction(() => Boolean(globalThis.exact?.ready));
        await page.evaluate(() => globalThis.exact.ready);
      }
      await page.getByTestId('svg').waitFor({ state: 'visible' });
      const activeTestId = () => page.evaluate(() => document.activeElement?.getAttribute('data-testid') ?? null);
      const read = id => page.getByTestId(id).textContent();

      // Static & dynamic tabindex attributes are emitted on rendering SVG shapes.
      expect(await page.getByTestId('tri-a').getAttribute('tabindex')).toBe('0');
      expect(await page.getByTestId('tri-b').getAttribute('tabindex')).toBe('-1');
      expect(await page.getByTestId('dyn').getAttribute('tabindex')).toBe('0');

      // Tab walks from Before through rendered SVG stops, skipping tabindex=-1, <defs>, and display:none.
      await page.getByTestId('before').focus();
      expect(await activeTestId()).toBe('before');
      for (const stop of ['tri-a', 'dyn', 'ln', 'used']) {
        await page.keyboard.press('Tab');
        expect(await activeTestId()).toBe(stop);
      }
      // Focusing `<use>` must never fire the referenced `<defs>` target's focus/blur handler.
      expect(await read('log')).not.toContain('F:sym');
      expect(await read('log')).not.toContain('B:sym');

      // Continue past `<use>` (its shadow copy in Chromium may take one extra Tab on `used`) to `lbl` and `after`.
      let cur = await activeTestId();
      for (let i = 0; i < 3 && cur !== 'lbl'; i++) {
        await page.keyboard.press('Tab');
        cur = await activeTestId();
      }
      expect(cur).toBe('lbl');
      await page.keyboard.press('Tab');
      expect(await activeTestId()).toBe('after');
      expect(await read('log')).not.toContain('F:sym');
      expect(await read('log')).not.toContain('F:def');
      expect(await read('log')).not.toContain('F:gone');

      // Focus tri-a via Tab: `:focus-visible` matches, Enter and Space (trusted + synthetic) activate `press=`.
      await page.getByTestId('before').focus();
      await page.keyboard.press('Tab');
      expect(await activeTestId()).toBe('tri-a');
      expect(await page.evaluate(() => document.querySelector('[data-testid="tri-a"]').matches(':focus-visible'))).toBe(true);
      await page.keyboard.press('Enter');
      await page.keyboard.press('Space');
      await page.evaluate(() => {
        document.querySelector('[data-testid="tri-a"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
      });
      expect(await read('pressed')).toBe('a a a');

      // Focus dyn (no press=): Enter/Space must not fire any press.
      await page.keyboard.press('Tab');
      expect(await activeTestId()).toBe('dyn');
      await page.keyboard.press('Enter');
      await page.keyboard.press('Space');
      expect(await read('pressed')).toBe('a a a');

      // Programmatic focus(id) reaches tabindex=-1 tri-b, fires focus=, and Space presses it.
      await page.getByTestId('focus-b').click();
      expect(await activeTestId()).toBe('tri-b');
      await page.keyboard.press('Space');
      expect(await read('pressed')).toBe('a a a b');
      expect(await read('log')).toContain('F:b');

      // Programmatic focus(id) on an element inside <defs> is refused.
      await page.getByTestId('focus-def').click();
      expect(await activeTestId()).not.toBe('def-circle');
      expect(await read('log')).not.toContain('F:def');

      // Dynamic tabindex change to -1 removes dyn from Tab order.
      await page.getByTestId('hide-dyn').click();
      expect(await page.getByTestId('dyn').getAttribute('tabindex')).toBe('-1');
      await page.getByTestId('tri-a').focus();
      await page.keyboard.press('Tab');
      expect(await activeTestId()).toBe('ln');

      // blur(other) keeps focus on `ln`; blur("ln") clears focus by authored SVG id and fires blur=.
      await page.getByTestId('ln').focus();
      expect(await activeTestId()).toBe('ln');
      await page.evaluate(() => document.querySelector('[data-testid="blur-other"]').click());
      expect(await activeTestId()).toBe('ln');
      await page.evaluate(() => document.querySelector('[data-testid="blur-ln"]').click());
      expect(await activeTestId()).not.toBe('ln');
      expect(await read('log')).toContain('B:ln');
      // bare blur() also drops focus on an SVG shape.
      await page.getByTestId('tri-b').focus();
      expect(await activeTestId()).toBe('tri-b');
      await page.evaluate(() => document.querySelector('[data-testid="blur-btn"]').click());
      expect(await read('log')).toContain('B:b');
      expect(errors).toEqual([]);
    } finally {
      await page.close();
    }
  }, 30_000);
}
