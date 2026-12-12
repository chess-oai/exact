import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { withLook } from '../web/look.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// expo/exact#3616: the browser plays `@keyframes` that move a box's
// `clip-path`, literal or bound, and a box they play on stacks at rest, as
// it would while its clip is not `none` (CSS Masking 1 §5.1). The boxes
// mount on a press, after the test holds the clock.
const root = resolve(import.meta.dir, '../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
const source = `keyframes reveal
  from clip-path="inset(0 100% 0 0)"
  to clip-path="inset(0 0 0 0)"

component App
  state shown = false
  state bound = true
  action show
    shown = true
  view
    main
      button "Show" press=show testId="show"
      if shown
        view testId="literal" animation="reveal 600ms ease-out" width=200 height=100 background-color="AccentColor"
        view testId="bound" animation=(bound ? "reveal 600ms ease-out" : "none") width=200 height=100
`;

// Replace the carrier's plan before boot, so no carrier-app resource runs.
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

// `ease-out`, cubic-bezier(0, 0, 0.58, 1), at `x` (CSS Easing 1 §2.2).
function easeOut(x) {
  const bezier = (t, a, b) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
  let lo = 0, hi = 1;
  for (let i = 0; i < 60; i++) {
    const mid = (lo + hi) / 2;
    if (bezier(mid, 0, 0.58) < x) lo = mid; else hi = mid;
  }
  return bezier((lo + hi) / 2, 0, 1);
}

for (const target of ['js', 'wasm']) {
  const check = target === 'wasm' ? need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build') : test;
  check(`${target}: keyframes move a box's clip-path and leave it unclipped after`, async () => {
    const { cmd, env } = webCompiler();
    if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const dir = mkdtempSync(resolve(root, 'target/clip-keyframes-'));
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
      await page.waitForSelector('[data-testid="show"]');
      await page.evaluate(async () => {
        const { animationClock } = await import('/navigation.js');
        window.time = 0;
        const clock = animationClock(() => time, () => null, () => {});
        window.tick = to => { clock.register(time); time = to; clock.seek(time); };
      });
      // Each animation is held at its start in the microtask that mounts
      // it, before a frame can move it.
      await page.evaluate(() => new Promise(resolve => {
        const playing = id => document.querySelector(`[data-testid="${id}"]`)?.getAnimations().length > 0;
        const observer = new MutationObserver(() => {
          if (!playing('literal') || !playing('bound')) return;
          observer.disconnect();
          tick(0);
          resolve();
        });
        observer.observe(document.body, { childList: true, subtree: true, attributes: true });
        document.querySelector('[data-testid="show"]').click();
      }));
      const shown = at => page.evaluate(at => {
        tick(at);
        return ['literal', 'bound'].map(id => {
          const style = getComputedStyle(document.querySelector(`[data-testid="${id}"]`));
          return [style.clipPath, style.isolation];
        });
      }, at);
      for (const at of [0, 150, 300, 450]) {
        for (const [clip, isolation] of await shown(at)) {
          const edges = clip.match(/^inset\((.*)\)$/)?.[1].split(' ').map(parseFloat);
          expect(edges, `${at} ms: ${clip}`).toHaveLength(4);
          expect(edges[1]).toBeCloseTo(100 * (1 - easeOut(at / 600)), 1);
          expect([edges[0], edges[2], edges[3]]).toEqual([0, 0, 0]);
          expect(isolation).toBe('isolate');
        }
      }
      for (const at of [600, 700]) {
        expect(await shown(at)).toEqual([['none', 'isolate'], ['none', 'isolate']]);
      }
      expect(errors).toEqual([]);
    } finally {
      await browser?.close(); server?.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60000);
}

// Overlap precedence (LLP 1003.003 D4, LLP 1055 D5): a running `clip-path`
// transition stays in control of the clip (pixels and hit region) over
// `@keyframes` until the transition ends, after which the keyframes show at
// their own clock position. Tested on the JS target and the wasm glue path.
const overlapSource = `keyframes hold
  from clip-path="inset(40px)"
  to clip-path="inset(40px)"

keyframes short
  from clip-path="inset(40px)"
  to clip-path="inset(40px)"

component App
  state clip = "inset(0px)"
  state anim = "none"
  state tint = "#cc2222"
  action move
    clip = "inset(100px)"
  action startHold
    anim = "hold 1s linear"
  action startShortAndDivert
    anim = "short 200ms linear"
    clip = "inset(80px)"
  action restyle
    tint = "#2244cc"
  view
    main
      button "Move" press=move testId="move"
      button "Hold" press=startHold testId="hold"
      button "Divert" press=startShortAndDivert testId="divert"
      button "Restyle" press=restyle testId="restyle"
      view testId="box" width=200 height=200 background-color=tint clip-path=clip transition="clip-path 1s linear" animation=anim
`;

for (const target of ['js', 'wasm']) {
  const check = target === 'wasm' ? need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build') : test;
  check(`${target}: running clip-path transition wins over overlapping keyframes and preserves hit regions`, async () => {
    const { cmd, env } = webCompiler();
    if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const dir = mkdtempSync(resolve(root, 'target/clip-overlap-'));
    let browser, server;
    try {
      writeFileSync(resolve(dir, 'app.contract'), overlapSource);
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
      await page.waitForSelector('[data-testid="box"]');
      await page.evaluate(async () => {
        const { animationClock } = await import('/navigation.js');
        window.time = 0;
        const clock = animationClock(() => time, () => null, () => {});
        window.tick = to => { clock.register(time); time = to; clock.seek(time); };
        window.clickAndTick = (id, to) => {
          const el = document.querySelector('[data-testid="box"]');
          void getComputedStyle(el).clipPath;
          document.querySelector(`[data-testid="${id}"]`).click();
          void getComputedStyle(el).clipPath;
          clock.register(time);
          time = to;
          clock.seek(time);
        };
        window.probe = () => {
          const el = document.querySelector('[data-testid="box"]');
          const rect = el.getBoundingClientRect();
          const hitAt = dx => document.elementFromPoint(rect.left + dx, rect.top + 100) === el;
          return {
            clip: getComputedStyle(el).clipPath,
            hit20: hitAt(20),
            hit32: hitAt(32),
            hit45: hitAt(45),
          };
        };
      });
      // Start 0px -> 100px transition at t = 0 and advance to 250ms (25px).
      await page.evaluate(() => clickAndTick('move', 250));
      expect(await page.evaluate(() => probe())).toEqual({
        clip: 'inset(25px)',
        hit20: false,
        hit32: true,
        hit45: true,
      });
      // Start `hold` keyframes (inset(40px)) at t = 250ms: the running
      // transition keeps control of both style and hit region.
      await page.evaluate(() => clickAndTick('hold', 250));
      expect(await page.evaluate(() => probe())).toEqual({
        clip: 'inset(25px)',
        hit20: false,
        hit32: true,
        hit45: true,
      });
      // At 500ms the transition is at 50px; hit at 32px is now clipped out.
      await page.evaluate(() => tick(500));
      expect(await page.evaluate(() => probe().clip)).toBe('inset(50px)');
      // At 1000ms the transition finishes and `hold` (still in its 250..1250ms
      // interval) takes over at inset(40px): 32px misses, 45px hits.
      await page.evaluate(() => tick(1000));
      expect(await page.evaluate(() => probe())).toEqual({
        clip: 'inset(40px)',
        hit20: false,
        hit32: false,
        hit45: true,
      });
      // At 1250ms `hold` finishes (fill: none), leaving the box's 100px row.
      await page.evaluate(() => tick(1250));
      expect(await page.evaluate(() => probe().clip)).toBe('inset(100px)');

      // Divert under a shorter animation, let it end, then restyle: Chromium
      // keeps the running curve while the animation applies and retargets once
      // the animation ends, matching the native engine.
      await page.reload();
      await page.waitForSelector('[data-testid="box"]');
      await page.evaluate(async () => {
        const { animationClock } = await import('/navigation.js');
        window.time = 0;
        const clock = animationClock(() => time, () => null, () => {});
        window.tick = to => { clock.register(time); time = to; clock.seek(time); };
        window.clickAndTick = (id, to) => {
          const el = document.querySelector('[data-testid="box"]');
          void getComputedStyle(el).clipPath;
          document.querySelector(`[data-testid="${id}"]`).click();
          void getComputedStyle(el).clipPath;
          clock.register(time);
          time = to;
          clock.seek(time);
        };
        window.clip = () => getComputedStyle(document.querySelector('[data-testid="box"]')).clipPath;
      });
      await page.evaluate(() => clickAndTick('move', 100));
      expect(await page.evaluate(() => clip())).toBe('inset(10px)');
      await page.evaluate(() => clickAndTick('divert', 150));
      expect(await page.evaluate(() => clip())).toBe('inset(15px)');
      await page.evaluate(() => tick(300));
      expect(await page.evaluate(() => clip())).toBe('inset(30px)');
      await page.evaluate(() => tick(500));
      expect(await page.evaluate(() => clip())).toBe('inset(50px)');
      await page.evaluate(() => clickAndTick('restyle', 1000));
      expect(await page.evaluate(() => clip())).toBe('inset(65px)');

      // Real-clock JS target (without `animationClock`): `Before`/`After`
      // hooks keep a running clip transition above overlapping keyframes.
      if (target === 'js') {
        await page.reload();
        await page.waitForSelector('[data-testid="box"]');
        const cdp = await page.context().newCDPSession(page);
        try {
          await cdp.send('Animation.enable');
          await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
          const real = await page.evaluate(() => {
            const el = document.querySelector('[data-testid="box"]');
            void getComputedStyle(el).clipPath;
            document.querySelector('[data-testid="move"]').click();
            void getComputedStyle(el).clipPath;
            const tr = el.getAnimations().find(a => a.transitionProperty === 'clip-path');
            if (tr) tr.currentTime = 200;
            document.querySelector('[data-testid="hold"]').click();
            const rect = el.getBoundingClientRect();
            return {
              clip: getComputedStyle(el).clipPath,
              hit32: document.elementFromPoint(rect.left + 32, rect.top + 100) === el,
            };
          });
          expect(real).toEqual({ clip: 'inset(20px)', hit32: true });
        } finally {
          await cdp.send('Animation.setPlaybackRate', { playbackRate: 1 }).catch(() => {});
          await cdp.send('Animation.disable').catch(() => {});
          await cdp.detach().catch(() => {});
        }
      }
      expect(errors).toEqual([]);
    } finally {
      await browser?.close(); server?.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60000);
}

test('wasm glue: running clip-path transition wins over overlapping keyframes on real and virtual clocks', async () => {
  let browser, server;
  try {
    server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) {
        return new Response(`<!doctype html><style>body{margin:0}#box{width:200px;height:200px;background:#c22;}</style><div id="exact-root"><div id="box"></div></div>`, { headers: { 'content-type': 'text/html' } });
      }
      const file = resolve(root, 'host/web', path);
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { afterPaintPieces, animationClocks, animationClock } = await import('/navigation.js');
      const rootEl = document.getElementById('exact-root');
      const box = document.getElementById('box');
      const views = new Map([[1, box]]);
      const pieces = afterPaintPieces(async () => ({}), { views, now: () => 0, agent: () => false });
      const clocks = animationClocks(rootEl);
      // Mirror wasm/commit.js: `clocks.before?.()`, apply style op, then `clocks.sync()` (or `register`/`seek`).
      pieces.motion.keyframes('hold', 'from{clip-path:inset(40px)}to{clip-path:inset(40px)}');
      const commitReal = css => { clocks.before(); pieces.motion.style(1, css); clocks.sync(); };
      let time = 0;
      const clock = animationClock(() => time, () => null, () => {});
      const commitVirtual = (css, to) => {
        clocks.before();
        pieces.motion.style(1, css);
        clock.register(time);
        time = to;
        clock.seek(time);
      };
      const probe = () => {
        const rect = box.getBoundingClientRect();
        const hitAt = dx => document.elementFromPoint(rect.left + dx, rect.top + 100) === box;
        return { clip: getComputedStyle(box).clipPath, hit32: hitAt(32), hit45: hitAt(45) };
      };
      // Virtual clock path (agent / deterministic seek)
      commitVirtual('clip-path:inset(0px);transition:clip-path 1s linear;', 0);
      commitVirtual('clip-path:inset(100px);transition:clip-path 1s linear;', 250);
      commitVirtual('clip-path:inset(100px);transition:clip-path 1s linear;animation:hold 1s linear;', 250);
      const at250 = probe();
      time = 1000; clock.seek(time);
      const at1000 = probe();
      time = 1250; clock.seek(time);
      const at1250 = probe();

      // Real-clock path (`clocks.before()` + `motion.style` + `clocks.sync()`)
      commitReal('clip-path:inset(0px);transition:none;animation:none;');
      getComputedStyle(box).clipPath;
      commitReal('clip-path:inset(0px);transition:clip-path 2s linear;animation:none;');
      getComputedStyle(box).clipPath;
      commitReal('clip-path:inset(100px);transition:clip-path 2s linear;animation:none;');
      getComputedStyle(box).clipPath;
      commitReal('clip-path:inset(100px);transition:clip-path 2s linear;animation:hold 2s linear;');
      const realStart = getComputedStyle(box).clipPath;
      const realHit32 = document.elementFromPoint(32, 100) === box;
      return { at250, at1000, at1250, realStart, realHit32 };
    });
    expect(result.at250).toEqual({ clip: 'inset(25px)', hit32: true, hit45: true });
    expect(result.at1000).toEqual({ clip: 'inset(40px)', hit32: false, hit45: true });
    expect(result.at1250).toEqual({ clip: 'inset(100px)', hit32: false, hit45: false });
    const realInset = parseFloat(result.realStart.match(/^inset\(([^p]+)px/)?.[1] ?? 'NaN');
    expect(realInset).toBeLessThan(30);
    expect(result.realHit32).toBe(true);
  } finally {
    await browser?.close(); server?.stop(true);
  }
}, 60000);

// Bundled JS build (`build.mjs`) regression tests:
// 1. Page (`navigation.js`) and agent (`agent-navigation.js`) share one clip-shadow
//    owner across unrelated commits at 500ms -> 750ms.
// 2. Resizing across a `@media` breakpoint starts clip keyframes without an Exact
//    commit, and clip precedence reconciles before the next paint.
// 3. Computed animation longhands validate each part against its grammar before
//    composing, so `animation-duration="1s reveal, 1s"` on an SVG `rect` plays neither.
const bundledSource = `keyframes hold
  from clip-path="inset(40px)"
  to clip-path="inset(40px)"

keyframes reveal
  from clip-path="inset(0 100% 0 0)"
  to clip-path="inset(0 0 0 0)"

keyframes fade
  from opacity=0
  to opacity=1

component App
  state clip = "inset(0px)"
  state anim = "none"
  state tint = "#cc2222"
  state mediaClip = "inset(0px)"
  state svgDur = "1s reveal, 1s"
  action move
    clip = "inset(100px)"
  action startHold
    anim = "hold 1s linear"
  action restyle
    tint = "#2244cc"
  action moveMedia
    mediaClip = "inset(100px)"
  action fixSvgDur
    svgDur = "1s"
  view
    main
      button "Move" press=move testId="move"
      button "Hold" press=startHold testId="hold"
      button "Restyle" press=restyle testId="restyle"
      button "MoveMedia" press=moveMedia testId="move-media"
      button "FixSvgDur" press=fixSvgDur testId="fix-svg-dur"
      view testId="box" width=200 height=200 background-color=tint clip-path=clip transition="clip-path 1s linear" animation=anim
      view testId="media-box" width=200 height=200 background-color="#228844" clip-path=mediaClip transition="clip-path 1s linear"
        @media (max-width: 600px)
          animation="hold 1s linear"
      view testId="stack-wrap" width=100 height=100
        view testId="stack-first" width=100 height=100 background-color="#2266aa"
          @media (min-width: 1px)
            animation="reveal 600ms ease-out"
        view testId="stack-second" width=100 height=100 margin-top=-100 background-color="#aa6622"
      view testId="stack-bp-wrap" width=100 height=100
        view testId="stack-bp-first" width=100 height=100 background-color="#2266aa"
          @media (max-width: 600px)
            animation="reveal 600ms ease-out"
        view testId="stack-bp-second" width=100 height=100 margin-top=-100 background-color="#aa6622"
      svg width=60 height=60
        rect testId="svg-rect" x=0 y=0 width=50 height=50 animation-name="fade" animation-duration=svgDur
`;

test('bundled js: shared clip-shadow owner with agent, @media resize precedence, and validated computed longhands', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/clip-bundled-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Clip Bundled', app: { id: 'test.clipbundled', name: 'Clip Bundled' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), bundledSource);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'clip-bundled', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
      let path = new URL(req.url).pathname;
      if (path.endsWith('/')) path += 'index.html';
      const file = resolve(dist, '.' + path);
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    browser = await suiteBrowser();

    // Part A: Bundled agent (`?agent=1`): unrelated restyle at 500ms must keep
    // exactly one clip shadow, and advancing to 750ms must show `inset(75px)`.
    const page = await browser.newPage();
    await page.setViewportSize({ width: 800, height: 600 });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(`${server.url.href}?agent=1`);
    await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');

    // Part C check 1 (SVG computed longhand injection): `"1s reveal, 1s"` plays neither.
    const svgBefore = await page.evaluate(() =>
      document.querySelector('[data-testid="svg-rect"]').getAnimations().map(a => a.animationName ?? a.id)
    );
    expect(svgBefore).toEqual([]);
    await page.click('[data-testid="fix-svg-dur"]');
    const svgAfter = await page.evaluate(() =>
      document.querySelector('[data-testid="svg-rect"]').getAnimations().map(a => a.animationName ?? a.id)
    );
    expect(svgAfter).toEqual(['fade']);

    // Part A: 0px -> 100px transition, overlap at 250ms, restyle at 500ms, seek to 750ms.
    await page.click('[data-testid="move"]');
    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 250 }));
    await page.click('[data-testid="hold"]');
    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 500 }));
    await page.click('[data-testid="restyle"]');
    const at500 = await page.evaluate(() => {
      const el = document.querySelector('[data-testid="box"]');
      return {
        clip: getComputedStyle(el).clipPath,
        shadows: el.getAnimations().filter(a => a.id === '__exact_clip_shadow').length,
      };
    });
    expect(at500).toEqual({ clip: 'inset(50px)', shadows: 1 });

    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 750 }));
    const at750 = await page.evaluate(() => {
      const el = document.querySelector('[data-testid="box"]');
      return {
        clip: getComputedStyle(el).clipPath,
        shadows: el.getAnimations().filter(a => a.id === '__exact_clip_shadow').length,
      };
    });
    expect(at750).toEqual({ clip: 'inset(75px)', shadows: 1 });

    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 1000 }));
    expect(await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="box"]')).clipPath)).toBe('inset(40px)');

    // Part D: `@media`-declared `reveal` keeps its stacking context after it
    // finishes (600 ms) so the first overlapping box receives the hit, and a
    // `@media (max-width: 600px)` reveal toggles stacking across resizes.
    const hitIn = async (wrapId, firstId) => page.evaluate(([w, f]) => new Promise(resolve => requestAnimationFrame(() => {
      document.querySelector(`[data-testid="${w}"]`).scrollIntoView();
      const first = document.querySelector(`[data-testid="${f}"]`);
      const rect = first.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      resolve({
        hit: hit?.getAttribute('data-testid') ?? null,
        isolation: getComputedStyle(first).isolation,
      });
    })), [wrapId, firstId]);
    expect(await hitIn('stack-wrap', 'stack-first')).toEqual({ hit: 'stack-first', isolation: 'isolate' });
    expect(await hitIn('stack-bp-wrap', 'stack-bp-first')).toEqual({ hit: 'stack-bp-second', isolation: 'auto' });

    // Part B: `@media (max-width: 600px)` starts clip keyframes on resize with
    // no Exact commit; clip precedence must reconcile before the next paint.
    await page.click('[data-testid="move-media"]');
    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 1250 }));
    expect(await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="media-box"]')).clipPath)).toBe('inset(25px)');
    await page.setViewportSize({ width: 500, height: 600 });
    // Read after resize (next animation frame, NO agentSettled/Exact commit!).
    const afterMedia = await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => {
      const el = document.querySelector('[data-testid="media-box"]');
      resolve({
        clip: getComputedStyle(el).clipPath,
        anims: el.getAnimations().map(a => a.animationName ?? a.transitionProperty ?? a.id),
      });
    })));
    expect(afterMedia.clip, JSON.stringify(afterMedia)).toBe('inset(25px)');
    expect(afterMedia.anims).toContain('hold');
    // At 500 px, `stack-bp-first` matches `@media (max-width: 600px)` and keeps
    // its stacking context after its 600 ms reveal finishes; resizing back to
    // 800 px removes it again.
    await page.evaluate(() => globalThis.exact.agentSettled({ op: 'clock', to: 2000 }));
    expect(await hitIn('stack-bp-wrap', 'stack-bp-first')).toEqual({ hit: 'stack-bp-first', isolation: 'isolate' });
    await page.setViewportSize({ width: 800, height: 600 });
    expect(await hitIn('stack-bp-wrap', 'stack-bp-first')).toEqual({ hit: 'stack-bp-second', isolation: 'auto' });

    // Part B (non-agent page, no `?agent=1`): freeze Chromium's animation clock
    // via CDP at a known active transition time (250 ms) across the resize so
    // a scheduler pause can never let the transition finish before inspection.
    const live = await browser.newPage();
    live.on('pageerror', e => errors.push(e.message));
    await live.setViewportSize({ width: 800, height: 600 });
    await live.goto(server.url.href);
    await live.waitForSelector('[data-testid="move-media"]');
    const cdp = await live.context().newCDPSession(live);
    try {
      await cdp.send('Animation.enable');
      await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
      await live.click('[data-testid="move-media"]');
      const sought = await live.evaluate(() => {
        const el = document.querySelector('[data-testid="media-box"]');
        void getComputedStyle(el).clipPath;
        const tr = el.getAnimations().find(a => a.transitionProperty === 'clip-path');
        if (!tr) return null;
        tr.currentTime = 250;
        return { playState: tr.playState, clip: getComputedStyle(el).clipPath };
      });
      expect(sought).toEqual({ playState: 'running', clip: 'inset(25px)' });
      await live.setViewportSize({ width: 500, height: 600 });
      const liveAfterMedia = await live.evaluate(() => new Promise(resolve => requestAnimationFrame(() => {
        const el = document.querySelector('[data-testid="media-box"]');
        const anims = el.getAnimations();
        resolve({
          clip: getComputedStyle(el).clipPath,
          hasShadow: anims.some(a => a.id === '__exact_clip_shadow'),
          anims: anims.map(a => a.animationName ?? a.transitionProperty ?? a.id),
        });
      })));
      expect(liveAfterMedia.hasShadow, JSON.stringify(liveAfterMedia)).toBe(true);
      expect(liveAfterMedia.clip, JSON.stringify(liveAfterMedia)).toBe('inset(25px)');
      expect(liveAfterMedia.anims).toContain('hold');
    } finally {
      await cdp.send('Animation.setPlaybackRate', { playbackRate: 1 }).catch(() => {});
      await cdp.send('Animation.disable').catch(() => {});
      await cdp.detach().catch(() => {});
    }

    expect(errors).toEqual([]);
  } finally {
    await browser?.close(); server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
