import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { withLook } from '../web/look.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// LLP 1055.000 D5 / expo/exact#3322: 2D CSS `transform` animations and
// transitions on boxes run natively in Chromium on both Web JS and Web Wasm
// targets, matching exact-motion's matched-primitive and QR-decomposed
// interpolation at t = 0, 0.25, 0.5, 0.75, 1.0.
const root = resolve(import.meta.dir, '../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];

const source = `keyframes awning
  from transform="skewX(-3deg) scaleY(1.06)"
  to transform="none"

keyframes mismatch
  from transform="rotate(30deg)"
  to transform="skewX(15deg)"

component App
  state mounted = false
  state open = false
  action mount
    mounted = true
  action toggle
    open = not open
  view
    main
      button "Mount" press=mount testId="mount"
      button "Toggle" press=toggle testId="toggle"
      if mounted
        box testId="awning" width=120 height=60 background-color="#2563eb" animation="awning 1s linear both"
        box testId="mismatch" width=120 height=60 background-color="#ef4444" animation="mismatch 1s linear both"
      box testId="tr-skew" width=120 height=60 background-color="#10b981" transform=(open ? "skew(30deg, 20deg)" : "skew(10deg)") transition="transform 1s linear"
      box testId="tr-tx" width=120 height=60 background-color="#f59e0b" transform=(open ? "translate(40px)" : "none") transition="transform 1s linear"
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

function parseMatrix(css) {
  if (css === 'none') return [1, 0, 0, 1, 0, 0];
  const m = /^matrix\(([^)]+)\)$/.exec(css);
  if (!m) throw new Error(`unexpected transform: ${css}`);
  return m[1].split(',').map(s => Number(s.trim()));
}

function expectMatrixClose(actual, expected, label, tol = 2e-4) {
  expect(actual.length, label).toBe(6);
  for (let i = 0; i < 6; i++) {
    expect(Math.abs(actual[i] - expected[i]), `${label}[${i}]: got ${actual[i]}, want ${expected[i]}`).toBeLessThan(tol);
  }
}

// Reference 2D QR decomposition matching exact-motion and Chromium's gfx::DecomposeTransform2D.
function decompose2d([a, b, c, d, e, f]) {
  let sx = Math.hypot(a, b);
  let [r00, r10] = sx ? [a / sx, b / sx] : [1, 0];
  let shear = r00 * c + r10 * d;
  let [r01, r11] = [c - r00 * shear, d - r10 * shear];
  let sy = Math.hypot(r01, r11);
  if (sy) { r01 /= sy; r11 /= sy; shear /= sy; }
  if (a * d - b * c < 0) {
    if (a < d) { sx = -sx; r00 = -r00; r10 = -r10; shear = -shear; }
    else { sy = -sy; shear = -shear; }
  }
  return { tx: e, ty: f, sx, sy, skew: shear, angle: Math.atan2(r10, r00) };
}

function recompose2d({ tx, ty, sx, sy, skew, angle }) {
  const cos = Math.cos(angle), sin = Math.sin(angle);
  const a = cos * sx, b = sin * sx;
  const c = (cos * skew - sin) * sy, d = (sin * skew + cos) * sy;
  return [a, b, c, d, tx, ty];
}

function lerpDecomposed(ma, mb, t) {
  const da = decompose2d(ma), db = decompose2d(mb);
  let aa = da.angle, ab = db.angle;
  if (ab - aa > Math.PI) aa += 2 * Math.PI;
  else if (aa - ab > Math.PI) ab += 2 * Math.PI;
  return recompose2d({
    tx: da.tx + (db.tx - da.tx) * t,
    ty: da.ty + (db.ty - da.ty) * t,
    sx: da.sx + (db.sx - da.sx) * t,
    sy: da.sy + (db.sy - da.sy) * t,
    skew: da.skew + (db.skew - da.skew) * t,
    angle: aa + (ab - aa) * t,
  });
}

for (const target of ['js', 'wasm']) {
  const check = target === 'wasm'
    ? need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build')
    : test;

  check(`${target}: 2D transform keyframes and transitions match exact-motion at t = 0..1`, async () => {
    const { cmd, env } = webCompiler();
    if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const dir = mkdtempSync(resolve(root, 'target/box-transform-motion-'));
    let browser, server;
    try {
      writeFileSync(resolve(dir, 'app.contract'), source);
      const compile = spawnSync(cmd, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8', env });
      expect(compile.status, compile.stderr).toBe(0);
      const dist = target === 'js' ? dir : resolve(process.env.EXACT_WEB_DIST);
      server = Bun.serve({
        port: 0,
        hostname: '127.0.0.1',
        fetch(request) {
          const path = new URL(request.url).pathname.slice(1);
          if (!path && target === 'js') {
            return new Response(
              `<style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`,
              { headers: { 'content-type': 'text/html' } },
            );
          }
          const bases = target === 'wasm'
            ? [dist]
            : path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
          const file = bases.map(base => resolve(base, path || 'index.html')).find(existsSync);
          return file ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
        },
      });
      browser = await suiteBrowser();
      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', e => errors.push(e.message));
      if (target === 'wasm') await page.addInitScript(usePlan, [...readFileSync(resolve(dir, 'app.plan'))]);
      await page.goto(server.url.href);
      await page.waitForSelector('[data-testid="mount"]');

      // Mount keyframe boxes and pause their Web Animations so we can scrub exact times.
      await page.click('[data-testid="mount"]');
      await page.waitForSelector('[data-testid="awning"]');
      await page.waitForSelector('[data-testid="mismatch"]');

      const rot30 = [Math.cos(Math.PI / 6), Math.sin(Math.PI / 6), -Math.sin(Math.PI / 6), Math.cos(Math.PI / 6), 0, 0];
      const skew15 = [1, 0, Math.tan(15 * Math.PI / 180), 1, 0, 0];

      for (const t of [0, 0.25, 0.5, 0.75, 1.0]) {
        const got = await page.evaluate(ms => {
          for (const id of ['awning', 'mismatch']) {
            const el = document.querySelector(`[data-testid="${id}"]`);
            for (const a of el.getAnimations()) {
              a.pause();
              a.currentTime = ms;
            }
          }
          return {
            awning: getComputedStyle(document.querySelector('[data-testid="awning"]')).transform,
            mismatch: getComputedStyle(document.querySelector('[data-testid="mismatch"]')).transform,
          };
        }, t * 1000);

        const deg = -3 * (1 - t);
        const sy = 1.06 + (1 - 1.06) * t;
        const expectedAwning = [1, 0, Math.tan(deg * Math.PI / 180) * sy, sy, 0, 0];
        expectMatrixClose(parseMatrix(got.awning), expectedAwning, `${target} awning t=${t}`);
        expectMatrixClose(parseMatrix(got.mismatch), lerpDecomposed(rot30, skew15, t), `${target} mismatch t=${t}`);
      }

      // Toggle transition boxes: verify `skew(10deg)` -> `skew(30deg, 20deg)` stays
      // primitive `skew` (linear angles 20deg, 10deg at t=0.5) and `translate(40px)`
      // transitions smoothly on `transform` (not rewritten away to `translate`).
      await page.click('[data-testid="toggle"]');
      const trGot = await page.evaluate(() => {
        const read = id => {
          const el = document.querySelector(`[data-testid="${id}"]`);
          const tr = el.getAnimations().find(a => a.transitionProperty === 'transform');
          if (!tr) return null;
          tr.pause();
          tr.currentTime = 500;
          return getComputedStyle(el).transform;
        };
        return { skew: read('tr-skew'), tx: read('tr-tx') };
      });
      expect(trGot.skew, `${target}: tr-skew started a transform transition`).not.toBeNull();
      expect(trGot.tx, `${target}: tr-tx started a transform transition`).not.toBeNull();
      expectMatrixClose(
        parseMatrix(trGot.skew),
        [1, Math.tan(10 * Math.PI / 180), Math.tan(20 * Math.PI / 180), 1, 0, 0],
        `${target} tr-skew midpoint`,
      );
      expectMatrixClose(
        parseMatrix(trGot.tx),
        [1, 0, 0, 1, 20, 0],
        `${target} tr-tx midpoint`,
      );
      expect(errors).toEqual([]);
    } finally {
      await browser?.close();
      server?.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  });
}
