import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';
import { webCompiler } from '../../web-js/module.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

// expo/exact#2788 (LLP 1001 §1): `inset-inline-start`, `inset-inline-end` and
// `inset-inline` resolve against the element's own `direction` on both web
// targets (JS and wasm) and match bare CSS in Chromium.
const root = resolve(import.meta.dir, '../../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];

const source = `component App
  state rtl = false
  state wide = false
  action flipDir
    rtl = not rtl
  action flipWide
    wide = not wide
  view
    main width=420 height=360
      row gap=8
        button "Dir" press=flipDir testId="dir-btn"
        button "Wide" press=flipWide testId="wide-btn"
      view testId="stage" direction=(rtl ? "rtl" : "ltr") position="relative" width=400 height=220
        view testId="start" position="absolute" top=0 inset-inline-start=10 width=40 height=20
        view testId="end" position="absolute" top=20 inset-inline-end=15 width=40 height=20
        view testId="stretch" position="absolute" top=40 inset-inline="10 30" height=20
        view testId="sym" position="absolute" top=60 inset-inline=12 height=20
        view testId="pct" position="absolute" top=80 inset-inline-start="10%" width=40 height=20
        view testId="calc" position="absolute" top=100 inset-inline-start="calc(10% + 4px)" width=40 height=20
        view testId="neg" position="absolute" top=120 inset-inline-end="-8px" width=40 height=20
        view testId="own-ltr" direction="ltr" position="absolute" top=140 inset-inline-start=10 width=40 height=20
        view testId="override" position="absolute" inset=0 inset-inline-start=25 height=20
        view testId="bound" position="absolute" top=160 inset-inline-start=(wide ? 24 : 8) inset-inline-end=(wide ? 12 : none) width=(wide ? "auto" : 40) height=20
        view testId="rel" position="relative" inset-inline-start=12 width=40 height=20
`;

const cases = ['start', 'end', 'stretch', 'sym', 'pct', 'calc', 'neg', 'own-ltr', 'override', 'bound', 'rel'];

const oracleHtml = (rtl, wide) => `<!doctype html><style>
  body { margin: 0; }
  #stage { position: relative; width: 400px; height: 220px; direction: ${rtl ? 'rtl' : 'ltr'}; }
  .a { position: absolute; height: 20px; }
</style><div id="stage">
  <div id="start" class="a" style="top:0;inset-inline-start:10px;width:40px"></div>
  <div id="end" class="a" style="top:20px;inset-inline-end:15px;width:40px"></div>
  <div id="stretch" class="a" style="top:40px;inset-inline:10px 30px"></div>
  <div id="sym" class="a" style="top:60px;inset-inline:12px"></div>
  <div id="pct" class="a" style="top:80px;inset-inline-start:10%;width:40px"></div>
  <div id="calc" class="a" style="top:100px;inset-inline-start:calc(10% + 4px);width:40px"></div>
  <div id="neg" class="a" style="top:120px;inset-inline-end:-8px;width:40px"></div>
  <div id="own-ltr" class="a" style="direction:ltr;top:140px;inset-inline-start:10px;width:40px"></div>
  <div id="override" class="a" style="inset:0;inset-inline-start:25px"></div>
  <div id="bound" class="a" style="top:160px;inset-inline-start:${wide ? 24 : 8}px;${wide ? 'inset-inline-end:12px;width:auto' : 'width:40px'}"></div>
  <div id="rel" style="position:relative;inset-inline-start:12px;width:40px;height:20px"></div>
</div>`;

function usePlan(plan) {
  const instantiate = WebAssembly.instantiateStreaming;
  WebAssembly.instantiateStreaming = async (...args) => {
    const result = await instantiate(...args), wasm = result.instance.exports;
    if (!wasm.exact_boot) return result;
    let input;
    return { ...result, instance: { exports: { ...wasm,
      exact_in(n) { input = wasm.exact_in(n); return input; },
      exact_boot(width, height, n, preferences) {
        const launch = new Uint8Array(wasm.memory.buffer, input, n).slice();
        const ptr = wasm.exact_in(plan.length + n), bytes = new Uint8Array(wasm.memory.buffer, ptr, plan.length + n);
        bytes.set(plan); bytes.set(launch, plan.length);
        return wasm.exact_boot_plan(plan.length, width, height, n, preferences);
      },
    } } };
  };
}

for (const target of ['js', 'wasm']) {
  const check = target === 'wasm' ? need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build') : test;
  check(`${target}: inset-inline* matches bare CSS across ltr, rtl and bound updates`, async () => {
    const { cmd, env } = webCompiler();
    if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const dir = mkdtempSync(resolve(root, 'target/inset-inline-'));
    let browser, server;
    try {
      writeFileSync(resolve(dir, 'app.contract'), source);
      const compile = spawnSync(cmd, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8', env });
      expect(compile.status, compile.stderr).toBe(0);
      const dist = target === 'js' ? dir : resolve(process.env.EXACT_WEB_DIST);
      server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
        const path = new URL(request.url).pathname.slice(1);
        if (!path && target === 'js') return new Response(`<style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`, { headers: { 'content-type': 'text/html' } });
        const bases = target === 'wasm' ? [dist] : path.startsWith('web/') ? [resolve(root, 'host')] : [dir, resolve(root, 'host/web-js'), resolve(root, 'host/web')];
        const file = bases.map(base => resolve(base, path || 'index.html')).find(existsSync);
        return file ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
      } });
      browser = await suiteBrowser();
      const page = await browser.newPage();
      const oracle = await browser.newPage();
      const errors = [];
      page.on('pageerror', e => errors.push(e.message));
      if (target === 'wasm') await page.addInitScript(usePlan, [...readFileSync(resolve(dir, 'app.plan'))]);
      await page.goto(server.url.href);
      await page.waitForSelector('[data-testid="dir-btn"]');

      const measure = (p, attr) => p.evaluate(([ids, key]) => {
        const stage = document.querySelector(`[${key}="stage"]`).getBoundingClientRect();
        return Object.fromEntries(ids.map(id => {
          const r = document.querySelector(`[${key}="${id}"]`).getBoundingClientRect();
          return [id, [Math.round(r.left - stage.left), Math.round(r.width)]];
        }));
      }, [cases, attr]);

      const checkParity = async (rtl, wide) => {
        await oracle.setContent(oracleHtml(rtl, wide));
        const got = await measure(page, 'data-testid');
        const want = await measure(oracle, 'id');
        expect(got).toEqual(want);
      };

      // 1. Initial LTR, narrow bound.
      await checkParity(false, false);
      // 2. Dynamic toggle to RTL (ancestor direction flips without rewriting child rows).
      await page.click('[data-testid="dir-btn"]');
      await checkParity(true, false);
      // 3. Dynamic bound inset-inline-start + inset-inline-end in RTL.
      await page.click('[data-testid="wide-btn"]');
      await checkParity(true, true);
      // 4. Back to LTR while bound wide is active.
      await page.click('[data-testid="dir-btn"]');
      await checkParity(false, true);

      expect(errors).toEqual([]);
    } finally {
      await browser?.close();
      server?.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60000);
}
