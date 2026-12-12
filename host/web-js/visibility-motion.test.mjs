import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { withLook } from '../web/look.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// expo/exact#2788: `visibility` in `transition` and `@keyframes` flips to
// `visible` at the start and to `hidden` at the end, gating painting, hit
// testing and accessibility on both web targets (JS and wasm).
const root = resolve(import.meta.dir, '../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];

const source = `keyframes blink
  from visibility="hidden"
  to visibility="visible"

component App
  state hidden = false
  state delayed = true
  state animating = false
  state clicks = 0
  state keepClicks = 0
  action toggleHide
    hidden = not hidden
  action showDelayed
    delayed = false
  action startAnim
    animating = true
  action hitTarget
    clicks = clicks + 1
  action hitKeep
    keepClicks = keepClicks + 1
  view
    main width=320 height=420
      column gap=8
        row gap=8
          button "Hide" press=toggleHide testId="hide-btn"
          button "Show" press=showDelayed testId="show-btn"
          button "Anim" press=startAnim testId="anim-btn"
        text \`\${clicks} \${keepClicks}\` testId="counts"
        view testId="parent" width=240 height=70 background-color="#ff0000" visibility=(hidden ? "hidden" : "visible") transition="opacity 200ms linear, visibility 200ms linear" opacity=(hidden ? 0 : 1)
          row gap=8
            button "Target" press=hitTarget testId="target" width=90 height=40
            button "Keep" press=hitKeep testId="keep" visibility="visible" width=90 height=40
        button "Delayed" press=hitTarget testId="delayed" width=100 height=40 visibility=(delayed ? "hidden" : "visible") transition="visibility 200ms linear 100ms"
        button "Keyed" press=hitTarget testId="keyed" width=100 height=40 animation=(animating ? "blink 200ms linear forwards" : "none")
`;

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
  check(`${target}: visibility transitions and keyframes gate hit-testing and accessibility`, async () => {
    const { cmd, env } = webCompiler();
    if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const dir = mkdtempSync(resolve(root, 'target/visibility-motion-'));
    let browser, server;
    try {
      writeFileSync(resolve(dir, 'app.contract'), source);
      const compile = spawnSync(cmd, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8', env });
      expect(compile.status, compile.stderr).toBe(0);
      const dist = target === 'js' ? dir : resolve(process.env.EXACT_WEB_DIST);
      server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
        const path = new URL(request.url).pathname.slice(1);
        if (!path && target === 'js') return new Response(`<style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`, { headers: { 'content-type': 'text/html' } });
        const bases = target === 'wasm' ? [dist] : path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
        const file = bases.map(base => resolve(base, path || 'index.html')).find(existsSync);
        return file ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
      } });
      browser = await suiteBrowser();
      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', e => errors.push(e.message));
      if (target === 'wasm') await page.addInitScript(usePlan, [...readFileSync(resolve(dir, 'app.plan'))]);
      await page.goto(server.url.href);
      await page.waitForSelector('[data-testid="hide-btn"]');

      const probe = (testId, seekMs = null) => page.evaluate(([id, ms]) => {
        const el = document.querySelector(`[data-testid="${id}"]`);
        if (ms !== null) {
          for (const anim of el.getAnimations()) {
            anim.pause();
            anim.currentTime = ms;
          }
        }
        const vis = getComputedStyle(el).visibility;
        const r = el.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { vis, hitsSelf: Boolean(hit && (hit === el || el.contains(hit))) };
      }, [testId, seekMs]);

      // 1. visible -> hidden (200ms linear): stays visible, hittable, and in ARIA at 100ms; flips hidden at 200ms.
      await page.click('[data-testid="hide-btn"]');
      const mid = await probe('parent', 100);
      expect(mid.vis).toBe('visible');
      const midTarget = await probe('target');
      expect(midTarget).toEqual({ vis: 'visible', hitsSelf: true });
      expect(await page.getByRole('button', { name: 'Target' }).count()).toBe(1);

      const end = await probe('parent', 200);
      expect(end.vis).toBe('hidden');
      const endTarget = await probe('target');
      expect(endTarget).toEqual({ vis: 'hidden', hitsSelf: false });
      expect(await page.getByRole('button', { name: 'Target' }).count()).toBe(0);
      const endKeep = await probe('keep');
      expect(endKeep).toEqual({ vis: 'visible', hitsSelf: true });
      expect(await page.getByRole('button', { name: 'Keep' }).count()).toBe(1);

      // Click explicit visibility="visible" child while parent is hidden.
      await page.click('[data-testid="keep"]');
      expect(await page.textContent('[data-testid="counts"]')).toBe('0 1');

      // 2. Delayed hidden -> visible (delay 100ms, duration 200ms).
      await page.click('[data-testid="show-btn"]');
      const duringDelay = await probe('delayed', 50);
      expect(duringDelay).toEqual({ vis: 'hidden', hitsSelf: false });
      expect(await page.getByRole('button', { name: 'Delayed' }).count()).toBe(0);
      const afterDelay = await probe('delayed', 110);
      expect(afterDelay).toEqual({ vis: 'visible', hitsSelf: true });
      expect(await page.getByRole('button', { name: 'Delayed' }).count()).toBe(1);

      // 3. @keyframes animating visibility (hidden -> visible forwards).
      await page.click('[data-testid="anim-btn"]');
      const animStart = await probe('keyed', 0);
      expect(animStart).toEqual({ vis: 'hidden', hitsSelf: false });
      expect(await page.getByRole('button', { name: 'Keyed' }).count()).toBe(0);
      const animActive = await probe('keyed', 50);
      expect(animActive).toEqual({ vis: 'visible', hitsSelf: true });
      expect(await page.getByRole('button', { name: 'Keyed' }).count()).toBe(1);

      expect(errors).toEqual([]);
    } finally {
      await browser?.close();
      server?.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60000);
}
