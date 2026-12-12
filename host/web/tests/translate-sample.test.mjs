// A hold adopts the `translate` the page shows (motion-glue.js `sample`), in px: an axis
// that is a length, a percentage, or the `calc()` of both that the glue's own spring
// writes from a px offset to a % rest. A percentage is of the untransformed reference
// box (CSS Transforms 2 §5, `transform-box`), not the element's transformed bounds.
import { beforeAll, afterAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';

const engineTest = await engineTests(['chromium', 'webkit']);

const WEB = resolve(import.meta.dir, '..');
const ROOT = resolve(WEB, '../..');
const prodStyle = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0];
const { unavailable } = chromium();
const check = need('chrome', unavailable);
let server, browser;
const fixture = `<!doctype html>
<style>body{margin:0}</style>
<div id="box" style="position:absolute;left:300px;top:20px;width:180px;height:80px;padding:10px;border:0 solid"></div>
<div id="scaled" style="position:absolute;left:300px;top:200px;scale:0.5"><div id="inner" style="width:200px;height:100px"></div></div>
<div id="row" style="position:absolute;left:300px;top:400px;width:200px;height:44px;touch-action:pan-y"></div>
<div id="sized" style="position:absolute;left:600px;top:20px;width:200px;height:100px;padding:10px 20px;border:5px solid;box-sizing:border-box"></div>
<svg id="art" viewBox="0 0 400 200" style="position:absolute;left:0;top:500px;width:200px;height:100px">
  <rect id="rect" x="10" y="10" width="40" height="20" stroke="black" stroke-width="4"/>
</svg>
<script type="module">
  import { motionController } from './motion-glue.js';
  const byId = id => document.getElementById(id);
  const views = new Map([[1, byId('box')], [2, byId('inner')], [3, byId('row')], [4, byId('rect')], [5, byId('sized')]]);
  window.calls = [];
  let serial = 0;
  window.motion = motionController({ views, now: () => performance.now(), generation: () => 1,
    inert: () => false, applyBatch() {}, request(r) {
      if (r.op === 'gesture') return { slop: 4, knee: 64, resistance: 0.2 };
      calls.push(r);
      if (r.op === 'begin') return { token: String(++serial), value: [r.x, r.y] };
      return { accepted: true };
    } });
  byId('row').exactHandlers = ['swiperight', 'swipeleft'];
  motion.attachSwipe(byId('row'), 3, (type, fn) => byId('row').addEventListener(type, fn));
  // The value a hold on view \`id\` begins at, with \`style\` set on it first.
  window.caught = (id, style) => {
    const el = views.get(id);
    el.style.cssText += style;
    calls.length = 0;
    const h = motion.begin(id, 'translate');
    if (h) motion.end(h, [0, 0], true);
    el.style.removeProperty('translate'); el.style.removeProperty('scale'); el.style.removeProperty('rotate');
    el.style.removeProperty('transform-box');
    const begin = calls.find(c => c.op === 'begin');
    return begin ? [begin.x, begin.y].map(v => Math.round(v * 1000) / 1000) : null;
  };
</script>`;

const viewportFixture = `<!doctype html>${prodStyle}<div id="exact-root"></div>
<script type="module">
  import { createInputHandlers } from './input-glue.js';
  createInputHandlers({ root: document.getElementById('exact-root'), views: new Map(), retiredViews: new Set(), agentMode: true, ready: () => true, inertAncestor: () => false, dispatch() {} });
  window.ready = true;
</script>`;

beforeAll(async () => {
  if (unavailable) return;
  server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/') return new Response(fixture, { headers: { 'content-type': 'text/html' } });
    if (path === '/viewport') return new Response(viewportFixture, { headers: { 'content-type': 'text/html' } });
    if (path === '/mobile-root') return new Response('<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1"><style>body{margin:0;transform:translateZ(0)}</style><div></div>', { headers: { 'content-type': 'text/html' } });
    if (path === '/favicon.ico') return new Response(null, { status: 404 });
    return new Response(Bun.file(new URL('..' + path, import.meta.url)));
  } });
  browser = await suiteBrowser();
});
afterAll(async () => {
  await browser?.close();
  server?.stop(true);
});

async function open() {
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(`http://127.0.0.1:${server.port}/`);
  await page.waitForFunction(() => window.caught);
  return { page, errors };
}

check('a hold begins at a translate of px, %, or calc() of both', async () => {
  const { page, errors } = await open();
  try {
    // #box: a 200×100 border box (180×80 content and 10px padding).
    const cases = [
      ['translate: 30px', [30, 0]],
      ['translate: 50%', [100, 0]],
      ['translate: calc(50% + 10px)', [110, 0]],
      ['translate: calc(10px + -50%) calc(25% - 5px)', [-90, 20]],
      ['translate: calc(-50% - 60px)', [-160, 0]],
      ['translate: 1.5e1px 0.5e1%', [15, 5]],
    ];
    for (const [style, want] of cases) expect([style, await page.evaluate(([id, s]) => caught(id, s), [1, style])]).toEqual([style, want]);
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
});

check('a percentage is of the untransformed box, under its own and its ancestors\' transforms', async () => {
  const { page, errors } = await open();
  try {
    for (const style of ['translate: 50%', 'translate: 50%; scale: 2', 'translate: 50%; rotate: 90deg'])
      expect([style, await page.evaluate(s => caught(1, s), style)]).toEqual([style, [100, 0]]);
    // A box's `transform-box` (CSS Transforms 1 §5): content-box and fill-box are its content box; border-box,
    // stroke-box and view-box its border box. #box sizes its content (180×80, 10px padding); #sized its border box
    // (200×100, 10px and 20px padding, 5px border: a 150×70 content box).
    for (const [box, wants] of [['content-box', [[90, 40], [75, 35]]], ['fill-box', [[90, 40], [75, 35]]], ['border-box', [[100, 50], [100, 50]]],
      ['stroke-box', [[100, 50], [100, 50]]], ['view-box', [[100, 50], [100, 50]]]]) {
      const style = `translate: 50% 50%; transform-box: ${box}`;
      expect([style, await page.evaluate(s => [caught(1, s), caught(5, s)], style)]).toEqual([style, wants]);
    }
    // #inner is 200×100 inside an ancestor drawn at half size.
    expect(await page.evaluate(() => caught(2, 'translate: 50% 50%'))).toEqual([100, 50]);
    // An SVG element's box is its `transform-box`: the view box by default, else its bounding box (CSS Transforms 1 §4).
    expect(await page.evaluate(() => caught(4, 'translate: 50% 50%'))).toEqual([200, 100]);
    expect(await page.evaluate(() => caught(4, 'translate: 50% 50%; transform-box: fill-box'))).toEqual([20, 10]);
    expect(await page.evaluate(() => caught(4, 'translate: 50% 50%; transform-box: stroke-box'))).toEqual([22, 12]);
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
});

check('the glue\'s own spring from a px offset to a % rest is caught where it shows', async () => {
  const { page, errors } = await open();
  try {
    const shown = await page.evaluate(() => {
      // Keyframes as the engine lowers them: [x, y, x%, y%].
      motion.animate({ id: 1, property: 'translate', delay: 0, duration: 1000,
        values: [[-120, 0, 0, 0], [-60, 0, -50, 0], [0, 0, -100, 0]] });
      const [animation] = document.getElementById('box').getAnimations();
      animation.pause(); animation.currentTime = 500;
      return getComputedStyle(document.getElementById('box')).translate;
    });
    expect(shown).toMatch(/^calc\(/);
    expect(await page.evaluate(() => caught(1, ''))).toEqual([-160, 0]);
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
});

check('a swipe claims a row whose translate is calc() of px and %', async () => {
  const { page, errors } = await open();
  try {
    // A 200px row shown at -50% - 60px (x 140 to 340): a swipe right moves it back toward rest.
    await page.evaluate(() => { document.getElementById('row').style.translate = 'calc(-50% - 60px)'; calls.length = 0; });
    await page.mouse.move(200, 422);
    await page.mouse.down();
    await page.mouse.move(210, 422);
    await page.mouse.move(250, 422);
    const begin = await page.evaluate(() => calls.find(c => c.op === 'begin'));
    expect(begin && [begin.x, begin.y]).toEqual([-160, 0]);
    expect(await page.evaluate(() => calls.map(c => c.op))).not.toContain('cancel');
    await page.mouse.up();
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
});

// Presence's own transform (presence-glue.js `own`) reads the same computed translate.
check('presence measures a translate of calc() in its reference box', async () => {
  const { page, errors } = await open();
  try {
    const moved = await page.evaluate(async () => {
      const { own } = await import('./presence-glue.js');
      const el = document.getElementById('sized'), at = [];
      for (const style of ['translate: calc(50% + 10px) calc(-25% - 5px)', 'translate: 50% 50%; transform-box: content-box']) {
        el.style.cssText += style;
        const m = own(el, getComputedStyle(el));
        at.push([m.e, m.f].map(v => Math.round(v * 1000) / 1000));
        el.style.removeProperty('translate'); el.style.removeProperty('transform-box');
      }
      return at;
    });
    expect(moved).toEqual([[110, -30], [75, 35]]);
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
});

let emittedCache;
function emittedViewportTranslate() {
  return emittedCache ??= (async () => {
    const build = Bun.spawn(
      ['cargo', 'test', '-p', 'exact-web-js', '--bin', 'exact-web-js', '--no-run', '--message-format=json-render-diagnostics'],
      { cwd: ROOT, stdout: 'pipe', stderr: 'pipe', timeout: 360_000 },
    );
    const [out, err, status] = await Promise.all([build.stdout.text(), build.stderr.text(), build.exited]);
    expect(status, err).toBe(0);
    const manifest = realpathSync(resolve(ROOT, 'host/web-js/Cargo.toml'));
    const artifact = out.trim().split('\n').filter(Boolean).map(line => JSON.parse(line)).find(row =>
      row.reason === 'compiler-artifact' && row.profile?.test && row.executable
      && realpathSync(row.manifest_path) === manifest);
    expect(artifact, 'Cargo should report the exact-web-js unit-test executable').toBeDefined();
    const run = spawnSync(
      artifact.executable,
      ['--exact', 'emit::rows::tests::retained_viewport_translate_emits_web_wasm_and_js_targets', '--nocapture'],
      { cwd: ROOT, encoding: 'utf8', timeout: 60_000 },
    );
    expect([run.status, run.stderr], run.stdout + run.stderr).toEqual([0, '']);
    const match = run.stdout.match(/(?:^|\s)VIEWPORT_TRANSLATE_EMISSION (\{[^\r\n]+\})/);
    expect(match, run.stdout).not.toBeNull();
    return JSON.parse(match[1]);
  })();
}

// Authored viewport translate emitted from the same retained kernel value on both web
// targets (wasm `css_text` and web-JS `parts_with` + `presence_decls`) matches the
// browser oracle across CSSTransition resizes and `index.html`'s production press rule.
check('authored viewport translate follows resizes and press composition in Chromium', async () => {
  const emitted = await emittedViewportTranslate();
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.setViewportSize({ width: 400, height: 200 });
    await page.goto(`http://127.0.0.1:${server.port}/viewport`);
    await page.waitForFunction(() => window.ready);

    // CSSTransition resize oracle vs wasm and JS emitters from the same retained 0 50vh value:
    // 100px at height 200, 200px halfway to 300px at height 600, and a replacement transition
    // starting from 200px when resized again to height 1000.
    const startY = await page.evaluate(emitted => {
      const root = document.getElementById('exact-root');
      const sheet = document.createElement('style');
      sheet.textContent = `#exact-root#exact-root{.c1{${emitted.js.transition.classCss}}.c2{${emitted.js.press.classCss}}}`;
      document.head.append(sheet);
      window.__make = (id, cls, css, pressable = false) => {
        const el = document.createElement('div');
        el.id = id;
        if (cls) el.className = cls;
        if (pressable) el.setAttribute('data-exact-on', 'press');
        if (css) el.style.cssText = css;
        root.append(el);
        return el;
      };
      window.__translateXY = el => {
        const raw = getComputedStyle(el).translate.trim();
        if (!raw || raw === 'none') return [0, 0];
        const parts = raw.split(/\s+/);
        return [parseFloat(parts[0]) || 0, parseFloat(parts[1] ?? '0') || 0];
      };
      const targets = {
        oracle: window.__make('tr-oracle', '', 'width:200px;height:100px;position:absolute;top:0px;left:0px;translate:0px 50vh;transition:translate 1s linear;'),
        wasm: window.__make('tr-wasm', '', emitted.wasm.transition),
        js: window.__make('tr-js', 'c1', emitted.js.transition.inlineStyle),
      };
      window.__translateTargets = targets;
      window.__firstTransitions = {};
      return Object.fromEntries(Object.entries(targets).map(([k, el]) => [k, window.__translateXY(el)[1]]));
    }, emitted);
    expect(startY).toEqual({ oracle: 100, wasm: 100, js: 100 });

    // Freeze Chromium's animation clock before resizing so the 1s transitions cannot advance
    // or finish on wall time before getAnimations() runs; seek each transition explicitly.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    await page.setViewportSize({ width: 400, height: 600 });
    const mid = await page.evaluate(() => Object.fromEntries(Object.entries(window.__translateTargets).map(([k, el]) => {
      void getComputedStyle(el).translate;
      const tr = el.getAnimations().find(a => a instanceof CSSTransition && a.transitionProperty === 'translate');
      if (!tr) return [k, null];
      tr.pause();
      tr.currentTime = 500;
      window.__firstTransitions[k] = tr;
      return [k, window.__translateXY(el)[1]];
    })));
    expect(mid).toEqual({ oracle: 200, wasm: 200, js: 200 });

    await page.setViewportSize({ width: 400, height: 1000 });
    const retargeted = await page.evaluate(() => Object.fromEntries(Object.entries(window.__translateTargets).map(([k, el]) => {
      void getComputedStyle(el).translate;
      const tr = el.getAnimations().find(a => a instanceof CSSTransition && a.transitionProperty === 'translate');
      if (!tr) return [k, null];
      tr.pause();
      tr.currentTime = 0;
      const atStart = window.__translateXY(el)[1];
      tr.currentTime = 1000;
      const atEnd = window.__translateXY(el)[1];
      return [k, { replaced: tr !== window.__firstTransitions[k], atStart, atEnd }];
    })));
    const wantRetarget = { replaced: true, atStart: 200, atEnd: 500 };
    expect(retargeted).toEqual({ oracle: wantRetarget, wasm: wantRetarget, js: wantRetarget });

    await cdp.send('Animation.setPlaybackRate', { playbackRate: 1 });
    await cdp.send('Animation.disable');
    await cdp.detach();

    // Press-composed authored viewport units through index.html's production press rule and input-glue.js.
    await page.setViewportSize({ width: 400, height: 200 });
    const composed = await page.evaluate(emitted => {
      const oracle = window.__make('press-oracle', '', 'width:200px;height:100px;position:absolute;top:0px;left:0px;translate:10% 50vh 20px;');
      const wasm = window.__make('press-wasm', '', emitted.wasm.press, true);
      const js = window.__make('press-js', 'c2', emitted.js.press.inlineStyle, true);
      window.__pressTargets = { oracle, wasm, js };
      const read = el => {
        const r = el.getBoundingClientRect();
        return {
          css: getComputedStyle(el).translate,
          xy: [Math.round(r.left * 1000) / 1000, Math.round(r.top * 1000) / 1000],
        };
      };
      window.__readPress = read;
      const unpressed = { oracle: read(oracle), wasm: read(wasm), js: read(js) };
      oracle.style.translate = 'calc(10% + 5vw) calc(50vh + 10dvh + 25%) 20px';
      exact.hold(wasm, 'active');
      const pressedWasm = read(wasm);
      exact.hold(js, 'active');
      const pressedJs = read(js);
      return { unpressed, pressed: { oracle: read(oracle), wasm: pressedWasm, js: pressedJs } };
    }, emitted);
    // 200x100 box in 400x200 viewport: 10% = 20px, 50vh = 100px; + 5vw = 20px, 10dvh + 25% = 20px + 25px = 45px.
    for (const target of ['oracle', 'wasm', 'js']) {
      expect([target, composed.unpressed[target].xy]).toEqual([target, [20, 100]]);
      expect(composed.unpressed[target].css).toMatch(/ 20px$/);
      expect([target, composed.pressed[target].xy]).toEqual([target, [40, 145]]);
      expect(composed.pressed[target].css).toMatch(/ 20px$/);
    }

    await page.setViewportSize({ width: 400, height: 600 });
    const afterResize = await page.evaluate(() => {
      const { oracle, wasm, js } = window.__pressTargets, read = window.__readPress;
      const pressedOracle = read(oracle);
      const pressedJs = read(js); // held across the resize
      exact.hold(wasm, 'active');
      const pressedWasm = read(wasm);
      exact.hold(null);
      oracle.style.translate = '10% 50vh 20px';
      return {
        pressed: { oracle: pressedOracle, wasm: pressedWasm, js: pressedJs },
        released: { oracle: read(oracle), wasm: read(wasm), js: read(js) },
      };
    });
    // At height 600: 50vh = 300px, 10dvh + 25% = 60px + 25px = 85px => y = 385px pressed, 300px released.
    for (const target of ['oracle', 'wasm', 'js']) {
      expect([target, afterResize.pressed[target].xy]).toEqual([target, [40, 385]]);
      expect(afterResize.pressed[target].css).toMatch(/ 20px$/);
      expect([target, afterResize.released[target].xy]).toEqual([target, [20, 300]]);
      expect(afterResize.released[target].css).toMatch(/ 20px$/);
    }

    // Every non-container viewport unit emitted by both targets resolves to the expected px at 400x200.
    await page.setViewportSize({ width: 400, height: 200 });
    const unitResults = await page.evaluate(units => {
      const el = window.__make('vp-unit', '', '');
      const read = css => { el.style.cssText = css; return window.__translateXY(el); };
      const out = units.map(({ unit, wasm, js }) => ({ unit, wasm: read(wasm), js: read(js) }));
      el.remove();
      return out;
    }, emitted.units);
    for (const { unit, wasm, js } of unitResults) {
      const want = /w$|max$/.test(unit) ? [50, -200] : [25, -100];
      expect([unit, wasm, js]).toEqual([unit, want, want]);
    }
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
}, 180_000);

// Authored `rem` and `calc()` of `rem`, `px`, and `%` in `translate` and `:active translate`
// emitted from the same retained kernel value on both web targets (wasm `css_text` and web-JS
// `parts_with` + `presence_decls`) match a Chromium oracle across root font size changes.
check('emitted rem translate and :active translate follow root font size in Chromium', async () => {
  const emitted = await emittedViewportTranslate();
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.setViewportSize({ width: 400, height: 200 });
    await page.goto(`http://127.0.0.1:${server.port}/viewport`);
    await page.waitForFunction(() => window.ready);

    const out = await page.evaluate(emitted => {
      const root = document.getElementById('exact-root');
      const sheet = document.createElement('style');
      sheet.textContent = `#exact-root#exact-root{.c-rem{${emitted.js.remPress.classCss}}}`;
      document.head.append(sheet);
      const make = (id, cls, css, pressable) => {
        const el = document.createElement('div');
        el.id = id;
        if (cls) el.className = cls;
        if (pressable) el.setAttribute('data-exact-on', 'press');
        if (css) el.style.cssText = css;
        root.append(el);
        return el;
      };
      const oracle = make('rem-oracle', '', 'position:absolute;top:0px;left:0px;width:200px;height:100px;translate:calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px);', false);
      const wasm = make('rem-wasm', '', emitted.wasm.remPress, true);
      const js = make('rem-js', 'c-rem', emitted.js.remPress.inlineStyle, true);
      const read = el => {
        const r = el.getBoundingClientRect();
        return {
          xy: [Math.round(r.left * 1000) / 1000, Math.round(r.top * 1000) / 1000],
          z: getComputedStyle(el).translate.split(/\s+/).at(-1),
        };
      };
      const at16 = {
        rest: { oracle: read(oracle), wasm: read(wasm), js: read(js) },
      };
      oracle.style.translate = 'calc(50% + 2rem - 8px) calc(-0.5rem + 25%) calc(2rem - 6px)';
      exact.hold(wasm, 'active');
      const pressedWasm16 = read(wasm);
      exact.hold(js, 'active');
      const pressedJs16 = read(js);
      at16.pressed = { oracle: read(oracle), wasm: pressedWasm16, js: pressedJs16 };

      // Switch root font size to 24px while pressed, then release.
      document.documentElement.style.fontSize = '24px';
      const pressedJs24 = read(js);
      exact.hold(wasm, 'active');
      const pressedWasm24 = read(wasm);
      const at24 = {
        pressed: { oracle: read(oracle), wasm: pressedWasm24, js: pressedJs24 },
      };
      exact.hold(null);
      oracle.style.translate = 'calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)';
      at24.rest = { oracle: read(oracle), wasm: read(wasm), js: read(js) };
      return { at16, at24 };
    }, emitted);
    // 200x100 box: 50% = 100px, 25% = 25px.
    // At 16px root: 1rem - 4px = 12px, -0.5rem = -8px, z = 2rem - 6px = 26px.
    // At 24px root: 1rem - 4px = 20px, -0.5rem = -12px, z = 2rem - 6px = 42px.
    for (const target of ['oracle', 'wasm', 'js']) {
      expect([target, out.at16.rest[target]]).toEqual([target, { xy: [112, -8], z: '26px' }]);
      expect([target, out.at16.pressed[target]]).toEqual([target, { xy: [124, 17], z: '26px' }]);
      expect([target, out.at24.pressed[target]]).toEqual([target, { xy: [140, 13], z: '42px' }]);
      expect([target, out.at24.rest[target]]).toEqual([target, { xy: [120, -12], z: '42px' }]);
    }
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }
}, 180_000);

// Compiled web-js app in Chromium: dynamic `:active translate` validation, `calc(min(1rem, 2rem) - 4px)`
// springs, direct browser `:root` font-size changes, preserved `-exact-translate-velocity`, and
// agent virtual-clock pausing + drag-timeline sync on `prefer root-font-size` and `setRootFontSize`.
check('compiled web-js rem translate bindings, springs, velocity, :root watch and agent clock in Chromium', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'rem-translate-webjs-'));
  const dist = resolve(dir, 'dist');
  let appServer;
  const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.wasm': 'application/wasm' };
  const source = `keyframes fade
  from opacity=0
  to opacity=1

component App
  state on = false
  state rootOn = true
  state lhOn = false
  state escOn = false
  state infOn = false
  state commentAxisOn = false
  state commentTailOn = false
  state subOn = true
  state tinySubOn = true
  state pressExpr = "calc(1rem - 4px) 25%"
  action flip
    on = not on
  action flipRoot
    rootOn = not rootOn
  action flipLh
    lhOn = not lhOn
  action flipEsc
    escOn = not escOn
  action flipInf
    infOn = not infOn
  action flipCommentAxis
    commentAxisOn = not commentAxisOn
  action flipCommentTail
    commentTailOn = not commentTailOn
  action flipSub
    subOn = not subOn
  action flipTinySub
    tinySubOn = not tinySubOn
  action grow
    setRootFontSize(24)
  action shrink
    setRootFontSize(16)
  action setPress(expr: string)
    pressExpr = expr
  action noop
    let x = 1
  view
    main timeline-scope="--remdrag"
      view testId="track" press=flip role="switch" aria-checked=on width="2.5rem" height="1.5rem"
        view testId="thumb" width="1.125rem" height="1.125rem" translate=(on ? "calc(min(1rem, 2rem) - 4px) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="root-track" press=flipRoot width=200 height=40
        view testId="root-thumb" width=20 height=20 translate=(rootOn ? "1rem 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="lh-track" press=flipLh width=200 height=40 line-height="40px"
        view testId="lh-thumb" width=20 height=20 line-height="40px" translate=(lhOn ? "calc(1rem + 1lh) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="esc-track" press=flipEsc width=200 height=40
        view testId="esc-thumb" width=20 height=20 translate=(escOn ? "calc(1r\\\\65m - 4px) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="inf-track" press=flipInf width=200 height=40
        view testId="inf-thumb" width=20 height=20 translate=(infOn ? "calc(1px / 0) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="comment-axis-track" press=flipCommentAxis width=200 height=60
        view testId="comment-axis-thumb" translate=(commentAxisOn ? "calc(1rem - 4px)/*x 10px" : "0px 0px") width=40 height=40 transition="translate -exact-spring(400, 40, 1)"
      view testId="comment-tail-track" press=flipCommentTail width=200 height=60
        view testId="comment-tail-thumb" translate=(commentTailOn ? "calc(1rem - 4px)/*unclosed" : "0px 0px") width=40 height=40 transition="translate -exact-spring(400, 40, 1)"
      view testId="sub-track" press=flipSub width=200 height=40
        view testId="sub-thumb" width=20 height=20 translate=(subOn ? "calc(1000rem - 16000px) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="tiny-sub-track" press=flipTinySub width=200 height=40
        view testId="tiny-sub-thumb" width=20 height=20 translate=(tinySubOn ? "calc(1048576rem - 16777216px) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
      view testId="vel-thumb" width=20 height=20 translate="1rem 0px" -exact-translate-velocity="0 400" transition="translate -exact-spring(400, 40, 1)"
      view testId="vp-track" width=200 height=40
        view testId="vp-thumb" width=20 height=20 translate="0 50vh" transition="translate -exact-spring(400, 40, 1)"
      view testId="vp-rem-track" width=200 height=40
        view testId="vp-rem-thumb" width=20 height=20 translate="1rem 50vh" transition="translate -exact-spring(400, 40, 1)"
      view testId="vp-pct-track" width=200 height=40
        view testId="vp-pct-thumb" width=100 height=20 translate="calc(50svh - 25%) 0px" transition="translate -exact-spring(400, 40, 1)"
      view testId="press-wrap" width=200 height=100
        view testId="press-target" press=noop width=200 height=100 line-height="40px"
          :active
            translate = pressExpr
      view testId="dragger" width=20 height=20 -exact-drag-timeline="--remdrag x" translate="2rem 0px"
      view testId="follower" width=20 height=20 opacity=1 animation="fade 1s linear both" animation-timeline="--remdrag" animation-range="0px 100px"
      button "grow" testId="grow" press=grow
      button "shrink" testId="shrink" press=shrink
      button "p-rem" testId="p-rem" press=setPress("calc(1rem - 4px) 25%")
      button "p-eof" testId="p-eof" press=setPress("calc(1rem - 4px")
      button "p-esc" testId="p-esc" press=setPress("calc(1r\\\\65m - 4px) 25%")
      button "p-lh" testId="p-lh" press=setPress("calc(1rem + 1lh) 0px")
      button "p-comment-axis" testId="p-comment-axis" press=setPress("calc(1rem - 4px)/*x 10px")
      button "p-comment-tail" testId="p-comment-tail" press=setPress("calc(1rem - 4px)/*unclosed")
      button "p-vp" testId="p-vp" press=setPress("10vw calc(10dvh + 25%)")
      button "p-vp-esc" testId="p-vp-esc" press=setPress("calc(10v\\\\77) calc(10d\\\\76h + 25%")
      button "p-3d" testId="p-3d" press=setPress("1rem 0px 1rem")
      button "p-em" testId="p-em" press=setPress("2em 0px")
      button "p-cqw" testId="p-cqw" press=setPress("10cqw 0px")
      button "p-vp-px" testId="p-vp-px" press=setPress("calc(50vh - 12px) 0px")
      button "p-vp-mix" testId="p-vp-mix" press=setPress("calc(10vw + 10vh) 0px")
      button "p-vp-z" testId="p-vp-z" press=setPress("0 0 10vh")
      button "p-inherit" testId="p-inherit" press=setPress("inherit")
      button "p-comment" testId="p-comment" press=setPress("/* a */ none")
      button "p-mixed" testId="p-mixed" press=setPress("min(1rem, 20px) 0px")
`;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Rem Translate Test', app: { id: 'test.remtranslate', name: 'Rem Translate Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'rem-translate-webjs', '--out', dist, '--render', 'none'], {
      cwd: ROOT,
      env: { ...process.env, EXACT_APP_DIR: dir },
      encoding: 'utf8',
      timeout: 180_000,
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    appServer = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      async fetch(req) {
        let path = new URL(req.url).pathname;
        if (path.endsWith('/')) path += 'index.html';
        const file = Bun.file(resolve(dist, '.' + path));
        if (!(await file.exists())) return new Response('Not found', { status: 404 });
        return new Response(file, { headers: { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream', 'cache-control': 'no-store' } });
      },
    });
    // 1. Live browser clock: dynamic :active translate, calc(min(1rem, 2rem) - 4px) spring,
    //    preserved -exact-translate-velocity on root-font update, and browser :root observation.
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    try {
      await page.goto(appServer.url.href);
      await page.waitForSelector('[data-testid="thumb"]');
      await page.waitForFunction(() => typeof globalThis.exact?.settleAt === 'function' && typeof globalThis.exact?.repaintPress === 'function');
      const offsetOf = (parentId, childId) => page.evaluate(([p, c]) => {
        const pr = document.querySelector(`[data-testid="${p}"]`).getBoundingClientRect();
        const cr = document.querySelector(`[data-testid="${c}"]`).getBoundingClientRect();
        return [Math.round((cr.left - pr.left) * 100) / 100, Math.round((cr.top - pr.top) * 100) / 100];
      }, [parentId, childId]);
      const waitSettled = id => page.evaluate(async tid => {
        const el = document.querySelector(`[data-testid="${tid}"]`);
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      }, id);

      // Dynamic :active translate: valid rem+px+% moves at 16px, refused values do not move.
      const pressDelta = () => page.evaluate(async () => {
        const wrap = document.querySelector('[data-testid="press-wrap"]').getBoundingClientRect();
        const el = document.querySelector('[data-testid="press-target"]');
        const r = el.getBoundingClientRect();
        const fire = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, button: 0, buttons, pointerId: 1, isPrimary: true, pointerType: 'mouse',
          clientX: r.left + r.width / 2, clientY: r.top + r.height / 2,
        }));
        fire('pointerdown', 1);
        for (const a of el.getAnimations()) a.finish();
        const pressed = el.getBoundingClientRect();
        const hasProp = el.style.getPropertyValue('--exact-press-translate').trim() !== '';
        await new Promise(requestAnimationFrame);
        fire('pointerup', 0);
        for (const a of el.getAnimations()) a.finish();
        return {
          hasProp,
          xy: [Math.round((pressed.left - wrap.left) * 100) / 100, Math.round((pressed.top - wrap.top) * 100) / 100],
        };
      });
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 25] });
      const pressPolicy = () => page.evaluate(() => {
        const el = document.querySelector('[data-testid="press-target"]');
        return Object.values(el.$pf ?? {}).reduce((a, b) => a | b, 0) & 4;
      });
      expect(await pressPolicy()).toBe(4);
      for (const btn of ['p-3d', 'p-em', 'p-cqw', 'p-vp-px', 'p-vp-mix', 'p-vp-z', 'p-inherit', 'p-comment', 'p-mixed']) {
        await page.locator(`[data-testid="${btn}"]`).click();
        expect([btn, await pressDelta(), await pressPolicy()]).toEqual([btn, { hasProp: false, xy: [0, 0] }, 0]);
      }
      // CSS escapes, EOF-closed calc(), and normalized `lh` cell units work in `:active translate`.
      await page.locator('[data-testid="p-eof"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 0] });
      expect(await pressPolicy()).toBe(4);
      await page.locator('[data-testid="p-esc"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 25] });
      await page.locator('[data-testid="p-lh"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [32, 0] });
      // Unclosed CSS comments normalize so following axes and sibling inline declarations survive.
      await page.locator('[data-testid="p-comment-axis"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 10] });
      expect(await pressPolicy()).toBe(4);
      await page.locator('[data-testid="p-comment-tail"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 0] });
      expect(await pressPolicy()).toBe(4);
      await page.locator('[data-testid="p-rem"]').click();
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [12, 25] });

      // Bound unclosed CSS comments in `translate`: y axis (10px) and sibling width (40px) survive.
      await page.locator('[data-testid="comment-axis-track"]').click();
      await waitSettled('comment-axis-thumb');
      expect(await offsetOf('comment-axis-track', 'comment-axis-thumb')).toEqual([12, 10]);
      expect(await page.evaluate(() => Math.round(document.querySelector('[data-testid="comment-axis-thumb"]').getBoundingClientRect().width))).toBe(40);
      await page.locator('[data-testid="comment-tail-track"]').click();
      await waitSettled('comment-tail-thumb');
      expect(await offsetOf('comment-tail-track', 'comment-tail-thumb')).toEqual([12, 0]);
      expect(await page.evaluate(() => Math.round(document.querySelector('[data-testid="comment-tail-thumb"]').getBoundingClientRect().width))).toBe(40);

      const xyOf = t => t?.replace(/\s+var\(--exact-translate-z,\s*0px\)$/, '') ?? t;
      // Bound `calc(1rem + 1lh)` with `line-height: 40px`: normalized CSS and spring target both land at 32px.
      await page.locator('[data-testid="lh-track"]').click();
      const lhSpringEnd = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="lh-thumb"]').getAnimations();
        return anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null;
      });
      expect(['32px', '32px 0px']).toContain(xyOf(lhSpringEnd));
      await waitSettled('lh-thumb');
      expect((await offsetOf('lh-track', 'lh-thumb'))[0]).toBe(32);

      // Bound `calc(1r\65m - 4px)`: CSS escape decodes identically for CSS and motion.wasm (12px at 16px root).
      await page.locator('[data-testid="esc-track"]').click();
      const escSpringEnd = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="esc-thumb"]').getAnimations();
        return anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null;
      });
      expect(['12px', '12px 0px']).toContain(xyOf(escSpringEnd));
      await waitSettled('esc-thumb');
      expect((await offsetOf('esc-track', 'esc-thumb'))[0]).toBe(12);

      // Bound `calc(1px / 0)`: both normalized CSS and spring target clamp to LARGEST (33554432px).
      await page.locator('[data-testid="inf-track"]').click();
      const infCheck = await page.evaluate(() => {
        const el = document.querySelector('[data-testid="inf-thumb"]');
        const anims = el.getAnimations();
        return {
          css: el.style.getPropertyValue('translate'),
          springEnd: anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null,
        };
      });
      expect(Math.abs(parseFloat(infCheck.css) - 33554432)).toBeLessThanOrEqual(100);
      expect(Math.abs(parseFloat(infCheck.springEnd) - 33554432)).toBeLessThanOrEqual(100);
      expect(Math.abs(parseFloat(infCheck.springEnd) - parseFloat(infCheck.css))).toBeLessThanOrEqual(100);
      await waitSettled('inf-thumb');

      // calc(min(1rem, 2rem) - 4px) spring at 16px root: spring starts targeting 12px (not 0).
      expect((await offsetOf('track', 'thumb'))[0]).toBe(0);
      await page.locator('[data-testid="track"]').click();
      const firstSpringEnd = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="thumb"]').getAnimations();
        return anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null;
      });
      expect(['12px', '12px 0px']).toContain(xyOf(firstSpringEnd));
      await waitSettled('thumb');
      expect((await offsetOf('track', 'thumb'))[0]).toBe(12);

      // setRootFontSize(24) updates both spring target (20px), press target (20px, 25px),
      // and preserves -exact-translate-velocity="0 400" (vertical overshoot > 1px).
      await page.locator('[data-testid="grow"]').click();
      const velPeakY = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="vel-thumb"]').getAnimations();
        if (!anims.length) return 0;
        let peak = 0;
        for (const kf of anims[0].effect.getKeyframes()) {
          const parts = String(kf.translate ?? '').trim().split(/\s+/);
          const y = Math.abs(parseFloat(parts[1] ?? '0') || 0);
          if (y > peak) peak = y;
        }
        return peak;
      });
      expect(velPeakY).toBeGreaterThan(1);
      await waitSettled('thumb');
      await waitSettled('vel-thumb');
      expect((await offsetOf('track', 'thumb'))[0]).toBe(20);
      expect(await pressDelta()).toEqual({ hasProp: true, xy: [20, 25] });

      // Toggle off and back on at 24px root: spring animates to 20px.
      await page.locator('[data-testid="track"]').click();
      await waitSettled('thumb');
      expect((await offsetOf('track', 'thumb'))[0]).toBe(0);
      await page.locator('[data-testid="track"]').click();
      const secondSpringEnd = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="thumb"]').getAnimations();
        return anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null;
      });
      expect(['20px', '20px 0px']).toContain(xyOf(secondSpringEnd));
      await waitSettled('thumb');
      expect((await offsetOf('track', 'thumb'))[0]).toBe(20);

      // Direct browser `:root` font-size change (no setRootFontSize): reset to 16px first,
      // then mutate `:root` directly to 24px and verify the next spring to 0px starts at 24px.
      await page.locator('[data-testid="shrink"]').click();
      await waitSettled('root-thumb');
      expect((await offsetOf('root-track', 'root-thumb'))[0]).toBe(16);
      await page.evaluate(async () => {
        document.getElementById('exact-root-font-size')?.remove();
        document.documentElement.style.fontSize = '24px';
        // Wait two frames so ResizeObserver delivers the 1rem change, then settle the spring.
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const el = document.querySelector('[data-testid="root-thumb"]');
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      });
      expect((await offsetOf('root-track', 'root-thumb'))[0]).toBe(24);
      await page.locator('[data-testid="root-track"]').click();
      const directSpringStart = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="root-thumb"]').getAnimations();
        return anims.length ? anims[0].effect.getKeyframes()[0]?.translate : null;
      });
      expect(['24px', '24px 0px']).toContain(xyOf(directSpringStart));
      await waitSettled('root-thumb');
      expect((await offsetOf('root-track', 'root-thumb'))[0]).toBe(0);

      // Sub-pixel `:root` change via stylesheet (16px -> 16.005px): a 1rem probe rounds to 16px,
      // while the 10000rem probe detects the 50px delta and updates `calc(1000rem - 16000px)` from 0px to 5px.
      await page.evaluate(async () => {
        document.documentElement.style.removeProperty('font-size');
        const style = document.createElement('style');
        style.id = 'subpx-root';
        style.textContent = ':root{font-size:16px}';
        document.head.append(style);
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const el = document.querySelector('[data-testid="sub-thumb"]');
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      });
      expect((await offsetOf('sub-track', 'sub-thumb'))[0]).toBe(0);
      await page.evaluate(async () => {
        document.getElementById('subpx-root').textContent = ':root{font-size:16.005px}';
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const el = document.querySelector('[data-testid="sub-thumb"]');
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      });
      expect(Math.round((await offsetOf('sub-track', 'sub-thumb'))[0])).toBe(5);
      await page.locator('[data-testid="sub-track"]').click();
      const subSpringStart = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="sub-thumb"]').getAnimations();
        return anims.length ? parseFloat(String(anims[0].effect.getKeyframes()[0]?.translate ?? '0')) : 0;
      });
      expect(Math.round(subSpringStart)).toBe(5);
      await waitSettled('sub-thumb');

      // Ultra-small sub-pixel `:root` change (16px -> 16.000003814697266px): `getComputedStyle`
      // rounds back to `"16px"`, while `computedStyleMap()` preserves the exact px so
      // `calc(1048576rem - 16777216px)` updates both CSS and spring target from 0px to 4px.
      await page.evaluate(async () => {
        document.getElementById('subpx-root').textContent = ':root{font-size:16px}';
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const el = document.querySelector('[data-testid="tiny-sub-thumb"]');
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      });
      expect((await offsetOf('tiny-sub-track', 'tiny-sub-thumb'))[0]).toBe(0);
      const gcsAfterTiny = await page.evaluate(async () => {
        document.getElementById('subpx-root').textContent = ':root{font-size:16.000003814697266px}';
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const el = document.querySelector('[data-testid="tiny-sub-thumb"]');
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
        return getComputedStyle(document.documentElement).fontSize;
      });
      expect(gcsAfterTiny).toBe('16px');
      expect(Math.round((await offsetOf('tiny-sub-track', 'tiny-sub-thumb'))[0])).toBe(4);
      await page.locator('[data-testid="tiny-sub-track"]').click();
      const tinySpringStart = await page.evaluate(() => {
        const anims = document.querySelector('[data-testid="tiny-sub-thumb"]').getAnimations();
        return anims.length ? parseFloat(String(anims[0].effect.getKeyframes()[0]?.translate ?? '0')) : 0;
      });
      expect(Math.round(tinySpringStart)).toBe(4);
      await waitSettled('tiny-sub-thumb');
      expect(errors).toEqual([]);
    } finally { await page.context().close(); }

    // 1b. Viewport-relative `translate` and `:active translate` across resizes (and combined `1rem 50vh`).
    const vpPage = await browser.newPage({ viewport: { width: 400, height: 200 } });
    const vpErrors = [];
    vpPage.on('pageerror', error => vpErrors.push(error.message));
    try {
      await vpPage.goto(appServer.url.href);
      await vpPage.waitForSelector('[data-testid="vp-thumb"]');
      await vpPage.waitForFunction(() => typeof globalThis.exact?.settleAt === 'function' && typeof globalThis.exact?.repaintPress === 'function');
      const vpOffsetOf = (parentId, childId) => vpPage.evaluate(([p, c]) => {
        const pr = document.querySelector(`[data-testid="${p}"]`).getBoundingClientRect();
        const cr = document.querySelector(`[data-testid="${c}"]`).getBoundingClientRect();
        return [Math.round((cr.left - pr.left) * 100) / 100, Math.round((cr.top - pr.top) * 100) / 100];
      }, [parentId, childId]);
      const vpWaitSettled = id => vpPage.evaluate(async tid => {
        const el = document.querySelector(`[data-testid="${tid}"]`);
        await Promise.all(el.getAnimations().map(a => a.finished.catch(() => {})));
      }, id);
      const vpPressDelta = () => vpPage.evaluate(async () => {
        const wrap = document.querySelector('[data-testid="press-wrap"]').getBoundingClientRect();
        const el = document.querySelector('[data-testid="press-target"]');
        const r = el.getBoundingClientRect();
        const fire = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, button: 0, buttons, pointerId: 1, isPrimary: true, pointerType: 'mouse',
          clientX: r.left + r.width / 2, clientY: r.top + r.height / 2,
        }));
        fire('pointerdown', 1);
        for (const a of el.getAnimations()) a.finish();
        const pressed = el.getBoundingClientRect();
        const hasProp = el.style.getPropertyValue('--exact-press-translate').trim() !== '';
        await new Promise(requestAnimationFrame);
        fire('pointerup', 0);
        for (const a of el.getAnimations()) a.finish();
        return {
          hasProp,
          xy: [Math.round((pressed.left - wrap.left) * 100) / 100, Math.round((pressed.top - wrap.top) * 100) / 100],
        };
      });

      // Boot at 400x200: settled immediately with no boot animation.
      expect(await vpOffsetOf('vp-track', 'vp-thumb')).toEqual([0, 100]);
      expect(await vpOffsetOf('vp-rem-track', 'vp-rem-thumb')).toEqual([16, 100]);
      expect(await vpOffsetOf('vp-pct-track', 'vp-pct-thumb')).toEqual([75, 0]);
      await vpPage.locator('[data-testid="p-vp"]').click();
      expect(await vpPressDelta()).toEqual({ hasProp: true, xy: [40, 45] });
      await vpPage.locator('[data-testid="p-vp-esc"]').click();
      expect(await vpPressDelta()).toEqual({ hasProp: true, xy: [40, 45] });

      // Resize 400x200 -> 400x600: WAAPI springs lower 100px -> 300px, and dynamic :active tracks 10dvh.
      const resizeTo = async (p, width, height) => {
        await p.evaluate(() => {
          globalThis.__vpResized = new Promise(done => addEventListener('resize', () => done(), { once: true }));
        });
        await p.setViewportSize({ width, height });
        await p.evaluate(() => globalThis.__vpResized);
      };
      await resizeTo(vpPage, 400, 600);
      const resizedEnds = await vpPage.evaluate(() => {
        const end = tid => {
          const anims = document.querySelector(`[data-testid="${tid}"]`).getAnimations();
          return anims.length ? anims[0].effect.getKeyframes().at(-1)?.translate : null;
        };
        return { vp: end('vp-thumb'), vpRem: end('vp-rem-thumb') };
      });
      const stripZ = t => t?.replace(/\s+var\(--exact-translate-z,\s*0px\)$/, '') ?? t;
      expect(stripZ(resizedEnds.vp)).toBe('0px 300px');
      expect(stripZ(resizedEnds.vpRem)).toBe('16px 300px');
      await vpWaitSettled('vp-thumb');
      await vpWaitSettled('vp-rem-thumb');
      await vpWaitSettled('vp-pct-thumb');
      expect(await vpOffsetOf('vp-track', 'vp-thumb')).toEqual([0, 300]);
      expect(await vpOffsetOf('vp-rem-track', 'vp-rem-thumb')).toEqual([16, 300]);
      expect(await vpOffsetOf('vp-pct-track', 'vp-pct-thumb')).toEqual([275, 0]);
      expect(await vpPressDelta()).toEqual({ hasProp: true, xy: [40, 85] });

      // `1rem 50vh` also responds to `setRootFontSize(24)` without losing its viewport y offset.
      await vpPage.locator('[data-testid="grow"]').click();
      await vpWaitSettled('vp-rem-thumb');
      expect(await vpOffsetOf('vp-rem-track', 'vp-rem-thumb')).toEqual([24, 300]);

      // Resize width only (400x600 -> 800x600): `0 50vh` keeps its target without starting a spring,
      // while `:active` `10vw` grows from 40px to 80px.
      await resizeTo(vpPage, 800, 600);
      expect(await vpPage.evaluate(() => document.querySelector('[data-testid="vp-thumb"]').getAnimations().length)).toBe(0);
      expect(await vpPressDelta()).toEqual({ hasProp: true, xy: [80, 85] });
      expect(vpErrors).toEqual([]);
    } finally { await vpPage.context().close(); }

    // 2. Agent virtual clock (?agent=1): `prefer root-font-size`, `setRootFontSize`, and viewport
    //    resize pause newly lowered WAAPI springs at `exact.clock.now` and sync drag-timeline consumers.
    const agentPage = await browser.newPage({ viewport: { width: 400, height: 200 } });
    const agentErrors = [];
    agentPage.on('pageerror', error => agentErrors.push(error.message));
    try {
      await agentPage.goto(`${appServer.url.href}?agent=1`);
      await agentPage.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function' && typeof globalThis.exact?.settleAt === 'function');
      const ask = req => agentPage.evaluate(r => exact.agentSettled(r), req);
      const thumbX = () => agentPage.evaluate(() => {
        const pr = document.querySelector('[data-testid="track"]').getBoundingClientRect();
        const cr = document.querySelector('[data-testid="thumb"]').getBoundingClientRect();
        return Math.round((cr.left - pr.left) * 100) / 100;
      });
      const animState = tid => agentPage.evaluate(id => {
        const a = document.querySelector(`[data-testid="${id}"]`).getAnimations()[0];
        return a ? { playState: a.playState, currentTime: a.currentTime } : null;
      }, tid);
      const followerOpacity = () => agentPage.evaluate(() => Math.round(parseFloat(getComputedStyle(document.querySelector('[data-testid="follower"]')).opacity) * 100) / 100);

      expect(await followerOpacity()).toBe(0.32);
      await agentPage.locator('[data-testid="track"]').click();
      await ask({ op: 'clock', settle: true });
      expect(await thumbX()).toBe(12);

      const twoFrames = () => agentPage.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));

      // `prefer root-font-size 24`: spring stays paused at 0 on virtual clock, and drag timeline syncs immediately.
      await ask({ op: 'prefer', page: { 'root-font-size': 24 } });
      expect(await animState('thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      expect(await followerOpacity()).toBe(0.48);
      await twoFrames();
      expect(await animState('thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      await ask({ op: 'clock', settle: true });
      expect(await thumbX()).toBe(20);

      // Post-commit `setRootFontSize(16)` command: spring stays paused at 0 on virtual clock, and drag timeline syncs.
      await agentPage.locator('[data-testid="shrink"]').click();
      expect(await animState('thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      expect(await followerOpacity()).toBe(0.32);
      await twoFrames();
      expect(await animState('thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      await ask({ op: 'clock', settle: true });
      expect(await thumbX()).toBe(12);

      // Viewport resize on virtual clock: newly lowered viewport spring pauses at currentTime 0 until `clock settle`.
      await agentPage.evaluate(() => {
        globalThis.__vpResized = new Promise(done => addEventListener('resize', () => done(), { once: true }));
      });
      await agentPage.setViewportSize({ width: 400, height: 600 });
      await agentPage.evaluate(() => globalThis.__vpResized);
      expect(await animState('vp-thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      await twoFrames();
      expect(await animState('vp-thumb')).toEqual({ playState: 'paused', currentTime: 0 });
      await ask({ op: 'clock', settle: true });
      const vpY = await agentPage.evaluate(() => {
        const pr = document.querySelector('[data-testid="vp-track"]').getBoundingClientRect();
        const cr = document.querySelector('[data-testid="vp-thumb"]').getBoundingClientRect();
        return Math.round((cr.top - pr.top) * 100) / 100;
      });
      expect(vpY).toBe(300);
      expect(agentErrors).toEqual([]);
    } finally { await agentPage.context().close(); }
  } finally {
    appServer?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);

// Shared `pageReporter` root-font-size observation (used by the web wasm target's `glue.js`):
// direct `:root` changes (24px, sub-pixel 16.005px) trigger `onChange` with the live host size
// while ignoring app-owned `!important` overrides (`appRootFontSize`).
check('shared pageReporter observes direct and sub-pixel :root font-size changes in Chromium', async () => {
  const { page, errors } = await open();
  try {
    const result = await page.evaluate(async () => {
      const { pageReporter, appRootFontSize } = await import('./navigation.js');
      const reporter = pageReporter(false);
      const seen = [];
      reporter.onChange(() => seen.push(reporter.rootFontSize()));
      const twoFrames = () => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      await twoFrames();
      const initialCount = seen.length;

      // App override via `setRootFontSize(20)` changes computed `:root` to 20px, but host size
      // beneath `#exact-root-font-size` stays 16px, so `onChange` does not fire redundantly.
      appRootFontSize(20);
      await twoFrames();
      const afterAppOverride = [...seen];
      appRootFontSize('medium');
      await twoFrames();

      // Direct `:root` stylesheet change to 24px fires `onChange` with 24.
      const style = document.createElement('style');
      style.id = 'test-root-font';
      style.textContent = ':root{font-size:24px}';
      document.head.append(style);
      await twoFrames();
      const after24 = [...seen];

      // Sub-pixel change 16px -> 16.005px (undetectable by a 1rem probe) fires `onChange` with 16.005.
      style.textContent = ':root{font-size:16px}';
      await twoFrames();
      seen.length = 0;
      style.textContent = ':root{font-size:16.005px}';
      await twoFrames();
      const afterSubPx = [...seen];

      // Ultra-small sub-pixel change 16px -> 16.000003814697266px: `getComputedStyle` still says "16px",
      // while `computedStyleMap()` preserves the exact value so `onChange` fires.
      style.textContent = ':root{font-size:16px}';
      await twoFrames();
      seen.length = 0;
      style.textContent = ':root{font-size:16.000003814697266px}';
      await twoFrames();
      const afterTinySubPx = { gcs: getComputedStyle(document.documentElement).fontSize, seen: [...seen] };

      // Underlying `:root` change matching an active app override (16px -> app 24px -> stylesheet 24px ->
      // app "medium"): the probe stays 24px throughout, and releasing the override still delivers 24px.
      style.textContent = ':root{font-size:16px}';
      await twoFrames();
      seen.length = 0;
      appRootFontSize(24);
      await twoFrames();
      style.textContent = ':root{font-size:24px}';
      await twoFrames();
      const beforeRelease = [...seen];
      appRootFontSize('medium');
      await twoFrames();
      const afterRelease = [...seen];
      style.remove();
      return { initialCount, afterAppOverride, after24, afterSubPx, afterTinySubPx, beforeRelease, afterRelease };
    });
    expect(result.initialCount).toBe(0);
    expect(result.afterAppOverride).toEqual([]);
    expect(result.after24).toEqual([24]);
    expect(result.afterSubPx).toEqual([Math.fround(16.005)]);
    expect(result.afterTinySubPx).toEqual({ gcs: '16px', seen: [16.000003814697266] });
    expect(result.beforeRelease).toEqual([]);
    expect(result.afterRelease).toEqual([24]);
    expect(errors).toEqual([]);
  } finally { await page.context().close(); }

  // Mobile viewport with `body { transform: translateZ(0) }` (body establishes the fixed containing
  // block): the hidden 10000rem probe must stay clipped inside a zero-size wrapper without widening
  // `scrollWidth` or `innerWidth`, while still reporting `:root` font-size changes.
  const mobileCtx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  const mobilePage = await mobileCtx.newPage();
  const mobileErrors = [];
  mobilePage.on('pageerror', error => mobileErrors.push(error.message));
  try {
    await mobilePage.goto(`http://127.0.0.1:${server.port}/mobile-root`);
    const mobile = await mobilePage.evaluate(async () => {
      const before = {
        scrollWidth: document.documentElement.scrollWidth,
        bodyScrollWidth: document.body.scrollWidth,
        innerWidth: window.innerWidth,
      };
      const { pageReporter } = await import('./navigation.js');
      const reporter = pageReporter(false);
      const seen = [];
      reporter.onChange(() => seen.push(reporter.rootFontSize()));
      const twoFrames = () => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      await twoFrames();
      const afterInstall = {
        scrollWidth: document.documentElement.scrollWidth,
        bodyScrollWidth: document.body.scrollWidth,
        innerWidth: window.innerWidth,
      };
      const style = document.createElement('style');
      style.textContent = ':root{font-size:24px}';
      document.head.append(style);
      await twoFrames();
      style.remove();
      return { before, afterInstall, seen };
    });
    expect(mobile.before).toEqual({ scrollWidth: 390, bodyScrollWidth: 390, innerWidth: 390 });
    expect(mobile.afterInstall).toEqual({ scrollWidth: 390, bodyScrollWidth: 390, innerWidth: 390 });
    expect(mobile.seen).toEqual([24]);
    expect(mobileErrors).toEqual([]);
  } finally { await mobileCtx.close(); }
});

// #2788 & #2781: translate springs keep authored `z` depth live mid-spring (both plain and press-composed)
// and anchor WAAPI `startTime` to the document timeline rather than `performance.now()`.
for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: translate springs keep live z depth (#2788) and anchor startTime to document.timeline (#2781)`, async () => {
  const browser = await suiteBrowser(engine);
  const page = await browser.newPage({ viewport: { width: 400, height: 300 } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.goto(`http://127.0.0.1:${server.port}/`);
    const result = await page.evaluate(async () => {
      const { motionController } = await import('./motion-glue.js');
      const root = document.createElement('div');
      root.id = 'exact-root';
      document.body.append(root);
      const makeEl = (composes) => {
        const el = document.createElement('div');
        el.style.cssText = 'width:40px;height:40px;translate:0px 0px 40px;--exact-translate-z:40px;' +
          (composes ? '--exact-translate-composes:1;--exact-translate-x:0px;--exact-translate-y:0px;--exact-press-x:0px;--exact-press-y:0px;' : '');
        root.append(el);
        return el;
      };
      const plain = makeEl(false), composed = makeEl(true);
      const views = new Map([[1, plain], [2, composed]]);
      // Offset `performance.now()` far ahead of `document.timeline.currentTime` (as Playwright's clock does).
      const realNow = performance.now.bind(performance);
      const skew = 10_000;
      let clockNow = 0;
      performance.now = () => realNow() + skew;
      try {
        const m = motionController({ views, now: () => clockNow, generation: () => 1, inert: () => false, applyBatch() {}, request: () => ({ accepted: true }) });
        const play = (id) => m.animate({
          id, property: 'translate', at: clockNow, delay: 0, duration: 300,
          values: [[0, 0, 0, 0], [45, 0, 0, 0], [90, 0, 0, 0]],
        });
        const tlBefore = document.timeline.currentTime;
        play(1);
        play(2);
        const aPlain = plain.getAnimations()[0], aComp = composed.getAnimations()[0];
        const startDelta = Math.abs(aPlain.startTime - tlBefore);
        const startVsSkewed = Math.abs(aPlain.startTime - (tlBefore + skew));
        aPlain.pause(); aComp.pause();
        aPlain.currentTime = 100; aComp.currentTime = 100;
        const zOf = (el) => {
          const t = getComputedStyle(el).translate;
          const parts = t.trim().split(/\s+/);
          return parts.length >= 3 ? parseFloat(parts[2]) : 0;
        };
        const midPlain = zOf(plain), midComp = zOf(composed);
        // Updating `--exact-translate-z` mid-spring updates live depth without restarting the spring.
        plain.style.setProperty('--exact-translate-z', '95px');
        composed.style.setProperty('--exact-translate-z', '95px');
        const livePlain = zOf(plain), liveComp = zOf(composed);
        return { startDelta, startVsSkewed, midPlain, midComp, livePlain, liveComp };
      } finally {
        performance.now = realNow;
        root.remove();
      }
    });
    expect(result.startDelta).toBeLessThan(200);
    expect(result.startVsSkewed).toBeGreaterThan(5000);
    expect(result.midPlain).toBe(40);
    expect(result.midComp).toBe(40);
    expect(result.livePlain).toBe(95);
    expect(result.liveComp).toBe(95);
    expect(errors).toEqual([]);
  } finally { await browser.close(); }
}, 30_000);
