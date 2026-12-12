import { afterAll, beforeAll, expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { withLook } from '../look.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { webCompiler } from '../../web-js/module.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

const engineTest = await engineTests();

const WEB = resolve(import.meta.dir, '..');
const ROOT = resolve(WEB, '../..');
const style = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
let server;
beforeAll(() => {
  server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/favicon.ico') return new Response(null, { status: 404 });
    if (path === '/') return new Response(`<style>${style}</style><div id="exact-root"></div>
      <script type="module">
        import { createInputHandlers } from '/input-glue.js';
        createInputHandlers({ root: document.getElementById('exact-root'), views: new Map(), retiredViews: new Set(), agentMode: new URL(location.href).searchParams.has('agent'), ready: () => true, inertAncestor: el => el.closest('[inert]') !== null, dispatch() {} });
        window.ready = true;
      </script>`, { headers: { 'content-type': 'text/html' } });
    return new Response(Bun.file(resolve(WEB, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
  } });
});
afterAll(() => server?.stop(true));

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: native active properties add no implicit animation`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), results = [], pixel = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
      for (const held of [false, true]) {
        root.innerHTML = '<button data-native data-button-style="filled" data-exact-on="press" style="width:120px;height:44px;--exact-press:0.9;--exact-press-opacity-to:0.4;--exact-press-color:blue;--exact-press-background-color:red;scale:calc(1.25 * var(--exact-press-factor,1))"><span>Native</span></button>';
        const el = root.firstElementChild, box = el.getBoundingClientRect();
        const pointer = type => el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons: type === 'pointerdown' ? 1 : 0, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 }));
        if (held) exact.hold(el, 'active'); else pointer('pointerdown');
        await new Promise(requestAnimationFrame);
        const tracks = el.getAnimations();
        const durations = tracks.filter(a => a.effect.getKeyframes().some(f => Object.keys(f).some(k => k.endsWith('-progress')))).map(a => a.effect.getTiming().duration);
        tracks.find(a => a.effect.getKeyframes().some(f => '--exact-button-press' in f)).finish();
        const style = getComputedStyle(el);
        pixel.fillStyle = style.color; pixel.fillRect(0, 0, 1, 1);
        const color = Array.from(pixel.getImageData(0, 0, 1, 1).data).slice(0, 3);
        results.push([durations, Number(style.scale), Number(style.opacity), color, Number(getComputedStyle(el.firstElementChild).opacity)]);
        if (held) exact.hold(el, null); else pointer('pointerup');
        await new Promise(requestAnimationFrame);
        results.push([Number(getComputedStyle(el).scale), Number(getComputedStyle(el).opacity)]);
      }
      return results;
    });
    expect(seen).toEqual([[[0, 0, 0, 0], 1.125, 0.4, [0, 0, 255], 0.75], [1.25, 1], [[0, 0, 0, 0], 1.125, 0.4, [0, 0, 255], 0.75], [1.25, 1]]);
  } finally { await browser.close(); }
}, 60_000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: stationary physical and held presses follow computed scale targets`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), results = [];
      for (const held of [false, true]) for (const initial of [null, '0.97', 'var(--scale-token)']) {
        root.innerHTML = '<div data-exact-on="press" style="width:100px;height:100px;scale:calc(1.25 * var(--exact-press-factor, 1))">Scale</div>';
        const el = root.firstElementChild, token = document.createElement('style');
        token.textContent = ':root { --scale-token: 0.97 }'; document.head.append(token);
        if (initial != null) el.style.setProperty('--exact-press', initial);
        const box = el.getBoundingClientRect();
        const pointer = type => el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons: type === 'pointerdown' ? 1 : 0, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 }));
        const settle = async () => {
          await new Promise(requestAnimationFrame);
          el.getAnimations().forEach(a => a.finish());
          await new Promise(requestAnimationFrame);
        };
        const scale = () => Math.round(Number(getComputedStyle(el).scale) / 1.25 * 1000) / 1000;
        if (held) exact.hold(el, 'active'); else pointer('pointerdown');
        await settle();
        const before = scale();
        if (initial?.startsWith('var')) {
          token.sheet.cssRules[0].style.setProperty('--scale-token', '0.92');
          exact.repaintPress(); // CSSOM edits use the runtime's refresh hook
        } else el.style.setProperty('--exact-press', initial == null ? '0.8' : '0.92');
        await settle();
        const changed = scale();
        el.style.removeProperty('--exact-press');
        await settle();
        const cleared = scale();
        el.style.setProperty('--exact-press', 'var(--scale-token)');
        await settle();
        token.textContent = ':root { --scale-token: 0.88 }';
        await settle();
        const again = scale();
        if (held) exact.hold(el, null); else pointer('pointerup');
        await settle();
        results.push([held, initial, before, changed, cleared, again, scale()]);
        token.remove();
      }
      return results;
    });
    expect(seen).toEqual([false, true].flatMap(held => [null, '0.97', 'var(--scale-token)'].map(initial =>
      [held, initial, initial == null ? 1 : 0.97, initial == null ? 0.8 : 0.92, 1, 0.88, 1])));
  } finally {
    await browser.close();
  }
}, 60_000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: a composed motion sample clears static z and keeps the press offset`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      const { motionController } = await import('/motion-glue.js');
      const root = document.getElementById('exact-root');
      root.innerHTML = '<div data-exact-on="press" style="width:100px;height:80px;--exact-press-translate:4px 4px;--exact-translate-composes:1;--exact-translate-x:0px;--exact-translate-y:0px;--exact-translate-z:30px;--exact-press-x:4px;--exact-press-y:4px">Slab</div>';
      const el = root.firstElementChild;
      const motion = motionController({ views: new Map([[1, el]]), now: () => 0, generation: () => 1, request() {}, applyBatch() {}, inert: () => false });
      const base = el.getBoundingClientRect();
      motion.animate({ id: 1, property: 'translate', values: [[0, 0, 10, 0], [100, 60, 10, 0]], delay: 0, duration: 1000 });
      const animation = el.getAnimations()[0]; animation.pause(); animation.currentTime = 500;
      const read = () => { const b = el.getBoundingClientRect(); return [b.x - base.x, b.y - base.y, parseFloat(getComputedStyle(el).getPropertyValue('--exact-translate-z'))]; };
      const before = read();
      exact.hold(el, 'active');
      el.getAnimations().filter(a => a !== animation).forEach(a => a.finish());
      const during = read();
      await new Promise(requestAnimationFrame);
      exact.hold(el, null);
      el.getAnimations().filter(a => a !== animation).forEach(a => a.finish());
      const after = read();
      el.style.removeProperty("--exact-press-translate");
      const cleared = read();
      motion.reset();
      return [before, during, after, cleared];
    });
    expect(seen).toEqual([[60, 30, 0], [64, 34, 0], [60, 30, 0], [60, 30, 0]]);
  } finally { await browser.close(); }
}, 30_000);

engineTest.chromium('a compiled native button releases colours at once and uses platform timing for translate', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(ROOT, 'target/press-timing-'));
  const dist = resolve(dir, 'dist');
  let site, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Press timing', app: { id: 'test.press-timing', name: 'Press timing' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), `style Press
  :active
    background-color = "#ff0000"
    color = "#0000ff"
    translate = "0px 5px"
    transition = "translate 60ms ease-out"

component App
  state n = 0
  state timing = "none"
  action hit
    n = n + 1
  action invalidate
    timing = "translate bogus"
  view
    main padding="80px 24px"
      button class=Press testId="platform" press=hit
        text "Platform release"
      button class=Press testId="immediate" press=hit transition="none"
        text "Immediate release"
      button testId="change-timing" press=invalidate
        text "Change timing"
      column testId="computed" press=hit
        :active
          translate = "0px 5px"
          transition = timing
        text "Computed press"
      column testId="timing-only" press=hit
        :active
          transition = timing
        text "Timing only"
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'press-timing', '--out', dist, '--render', 'none'], {
      cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(site.url.href);
    await page.waitForFunction(() => window.exact?.repaintPress);
    for (const [id, malformed, downMs, releaseMs] of [
      ['platform', false, 60, 120],
      ['immediate', false, 60, 0],
      ['platform', true, 0, 0],
    ]) {
      const timings = await page.locator(`button[data-button-style][data-testid="${id}"]`).evaluate(async (el, malformed) => {
        if (malformed) el.style.setProperty('--exact-press-timing-in', '{"translate":42}');
        const tracks = () => ['--exact-pressed', '--exact-press-background-progress', '--exact-press-color-progress']
          .map(name => el.getAnimations().find(a => a.effect.getKeyframes().some(k => name in k)));
        const durations = animations => animations.map(a => a?.effect.getTiming().duration ?? 0);
        const { x, y, width, height } = el.getBoundingClientRect();
        const pointer = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons,
          clientX: x + width / 2, clientY: y + height / 2,
        }));
        pointer('pointerdown', 1);
        const goingIn = tracks();
        await new Promise(requestAnimationFrame);
        goingIn.forEach(a => a?.finish());
        pointer('pointerup', 0);
        const release = tracks();
        release.forEach(a => a?.finish());
        return [durations(goingIn), durations(release)];
      }, malformed);
      expect(timings, `${id}, malformed: ${malformed}`).toEqual([[downMs, 0, 0], [releaseMs, 0, 0]]);
    }
    const journal = () => page.evaluate(() => exact.journal.filter(line => line.includes('invalid press-transition value')));
    const timing = () => page.getByTestId('computed').evaluate(el => el.style.getPropertyValue('--exact-press-timing-in'));
    const timingOnly = () => page.getByTestId('timing-only').evaluate(el => el.style.getPropertyValue('--exact-press-timing-in'));
    expect(await timing()).toBe('{}');
    expect(await timingOnly()).toBe('');
    expect(await journal()).toEqual([]);
    await page.getByTestId('change-timing').click();
    expect(await timing()).toBe('{}');
    expect(await timingOnly()).toBe('');
    expect(await journal()).toEqual([
      expect.stringMatching(/view \d+: invalid press-transition value "translate bogus"; unset$/),
      expect.stringMatching(/view \d+: invalid press-transition value "translate bogus"; unset$/),
    ]);
  } finally {
    await browser?.close();
    site?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

engineTest.chromium('a translated touch lift outside the painted box cannot click', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ hasTouch: true });
    await page.goto(new URL('?agent', server.url).href);
    await page.waitForFunction(() => window.ready);
    await page.evaluate(() => {
      const root = document.getElementById('exact-root');
      root.innerHTML = '<button type="button" data-exact-on="press" style="position:absolute;left:20px;top:20px;width:60px;height:30px;--exact-press-translate:100px;--exact-press-x:100px;--exact-translate-composes:1">Move</button>';
      window.clicks = 0;
      root.addEventListener('click', () => clicks++);
    });
    const cdp = await page.context().newCDPSession(page);
    const { x, y, width, height } = await page.locator('button').boundingBox();
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: x + width / 2, y: y + height / 2 }] });
    expect((await page.locator('button').boundingBox()).x).toBe(x + 100);
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    expect(await page.evaluate(() => clicks)).toBe(0);
  } finally { await browser.close(); }
}, 30_000);

engineTest.chromium('inertness and a native style change clear the appropriate live press tracks', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const states = await page.evaluate(async () => {
      const root = document.getElementById('exact-root');
      root.innerHTML = '<button type="button" data-native data-button-style="plain">Text</button>';
      const b = root.firstElementChild;
      const state = () => [b.hasAttribute('data-pressed'), b.hasAttribute('data-exact-button-press'), b.getAnimations().length];
      b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, isPrimary: true, button: 0, buttons: 1 }));
      const before = state();
      b.removeAttribute('data-button-style');
      await Promise.resolve();
      const restyled = state();
      root.inert = true;
      await Promise.resolve();
      return [before, restyled, state()];
    });
    expect(states).toEqual([[true, true, 1], [true, false, 0], [false, false, 0]]);
  } finally { await browser.close(); }
}, 30_000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a native button tapped within the scroll delay shows its highlight for a frame`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage({ hasTouch: true });
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const quick = await page.evaluate(async () => {
      const root = document.getElementById('exact-root');
      root.innerHTML = '<div style="height:36px;overflow:auto"><button type="button" data-native data-button-style="plain"><span>Text</span></button><div style="height:100px"></div></div>';
      const b = root.querySelector('button'), face = b.firstElementChild;
      const { x, y } = b.getBoundingClientRect();
      const pointer = (type, buttons) => b.dispatchEvent(new PointerEvent(type, {
        bubbles: true, pointerType: 'touch', pointerId: 1, isPrimary: true, button: 0, buttons, clientX: x + 5, clientY: y + 5,
      }));
      const read = () => [b.hasAttribute('data-exact-button-press'), Number(getComputedStyle(face).opacity)];
      const frame = () => new Promise(requestAnimationFrame);
      // Lift in the same turn so both edges occur inside the scroll delay.
      pointer('pointerdown', 1);
      const down = read();
      pointer('pointerup', 0);
      await frame();
      const first = read();
      await frame();
      const [release] = b.getAnimations();
      return [down, first, release?.effect.getTiming().duration ?? null];
    });
    expect(quick).toEqual([[false, 1], [true, .75], 120]);
  } finally { await browser.close(); }
}, 30_000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: ordinary touch release refreshes the control's box`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    expect(await page.evaluate(() => {
      const root = document.getElementById('exact-root');
      root.innerHTML = '<button data-exact-on="press" style="position:absolute;left:40px;top:40px;width:100px;height:80px">Press</button>';
      const el = root.firstElementChild;
      const pointer = type => el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'touch', pointerId: 1, isPrimary: true, button: 0, clientX: 90, clientY: 80 }));
      pointer('pointerdown');
      el.style.left = '240px';
      pointer('pointerup');
      return exact.strayClick({ isTrusted: true, detail: 1 });
    })).toBe(true);
  } finally { await browser.close(); }
}, 30_000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: quick taps show the pressed endpoints for a frame`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    for (const agent of [false, true]) {
      await page.goto(`${server.url.href}${agent ? '?agent' : ''}`);
      await page.waitForFunction(() => window.ready);
      const seen = await page.evaluate(async () => {
        const root = document.getElementById('exact-root');
        root.innerHTML = `<div data-exact-on="press" style="width:100px;height:80px;--exact-press:0.5;
          --exact-press-translate:40px 20px;--exact-press-x:40px;--exact-press-y:20px;--exact-translate-composes:1;
          --exact-press-opacity:0.5;scale:calc(var(--exact-press-factor,1))">Slab</div>`;
        const el = root.firstElementChild, frame = () => new Promise(requestAnimationFrame);
        const pointer = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons, clientX: 40, clientY: 30,
        }));
        const read = () => {
          const s = getComputedStyle(el);
          return [el.hasAttribute('data-pressed'), Number(s.scale), parseFloat(s.translate), Number(s.opacity)];
        };
        pointer('pointerdown', 1);
        const down = read();
        pointer('pointerup', 0);
        await frame();
        const first = read();
        await frame();
        const tracks = el.getAnimations();
        const release = tracks.map(a => a.effect.getTiming().duration);
        tracks.forEach(a => a.finish());
        const rest = read();
        pointer('pointerdown', 1);
        pointer('pointerup', 0);
        pointer('pointerdown', 1);
        await frame(); await frame();
        const repressed = el.hasAttribute('data-pressed');
        el.setAttribute('disabled', '');
        await Promise.resolve();
        return { down, first, release, rest, repressed, disabled: read() };
      });
      expect(seen).toEqual(agent ? {
        down: [true, .5, 40, .5], first: [false, 1, 0, 1], release: [], rest: [false, 1, 0, 1], repressed: true, disabled: [false, 1, 0, 1],
      } : {
        down: [true, 1, 0, 1], first: [true, .5, 40, .5], release: [120, 120, 120], rest: [false, 1, 0, 1], repressed: true, disabled: [false, 1, 0, 1],
      });
    }
  } finally { await browser.close(); }
}, 30_000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: press tracks use the lowered timing for each property and shorten repeated reversals`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      const root = document.getElementById('exact-root');
      root.innerHTML = `<div data-exact-on="press" style="
        --exact-press:0.5;--exact-press-translate:40px 20px;--exact-press-x:40px;--exact-press-y:20px;
        --exact-translate-composes:1;scale:calc(var(--exact-press-factor,1));
        --exact-press-background-color:blue;--exact-press-color:red;--exact-press-opacity:0.5;
        --exact-press-timing:{&quot;scale&quot;:[400.0,0.0,&quot;linear&quot;],&quot;translate&quot;:[800.0,-80.0,&quot;linear&quot;],&quot;color&quot;:[100.0,40.0,&quot;steps(2,jump-end)&quot;],&quot;opacity&quot;:[200.0,0.0,&quot;linear&quot;]};
        background-color:white;color:black;
        transition:scale 0s, --exact-scale 400ms linear, translate 0s, --exact-translate-x 800ms linear -80ms, color 100ms steps(2) 40ms, opacity 200ms linear">
        Press
      </div>`;
      const el = root.firstElementChild;
      const track = name => el.getAnimations().find(a => a.effect.getKeyframes().some(k => name in k));
      const seek = (a, time) => { a.pause(); a.currentTime = time; return a.effect.getTiming(); };
      const sample = (time, name) => {
        const a = track(name);
        if (!a) return null;
        const { duration, delay } = seek(a, time);
        return [duration, delay];
      };
      const read = () => {
        const cs = getComputedStyle(el), paint = exact.pressShown(el) ?? cs;
        return [Number(cs.scale), parseFloat(cs.translate), Number(paint.opacity), paint.color, paint.backgroundColor];
      };
      exact.hold(el, 'active');
      await new Promise(requestAnimationFrame);
      const timings = [
        sample(100, '--exact-press-scale-progress'), sample(120, '--exact-pressed'),
        sample(50, '--exact-press-opacity-progress'), sample(100, '--exact-press-color-progress'),
      ];
      const held = read();
      exact.hold(el, null);
      const reversing = sample(25, '--exact-press-scale-progress');
      const offsetBack = sample(0, '--exact-pressed');
      exact.hold(el, 'active');
      const repeated = sample(0, '--exact-press-scale-progress');
      const transitions = el.getAnimations().filter(a => a.transitionProperty).length;
      await new Promise(requestAnimationFrame);
      el.style.setProperty('--exact-press-timing', '{}');
      exact.hold(el, null);
      const rest = read();
      exact.hold(el, 'active');
      return { timings, held, reversing, offsetBack, repeated, transitions, rest, immediate: read() };
    });
    expect(seen.timings).toEqual([[400, 0], [800, -80], [200, 0], [100, 40]]);
    expect(seen.held).toEqual([0.875, 10, 0.875, 'rgb(128, 0, 0)', 'rgb(0, 0, 255)']);
    expect(seen.reversing).toEqual([100, 0]);
    expect(seen.offsetBack).toEqual([200, -20]);
    expect(seen.repeated).toEqual([325, 0]);
    expect(seen.transitions).toBe(0);
    expect(seen.rest).toEqual([1, 0, 1, 'rgb(0, 0, 0)', 'rgb(255, 255, 255)']);
    expect(seen.immediate).toEqual([0.5, 40, 0.5, 'rgb(255, 0, 0)', 'rgb(0, 0, 255)']);

    // CSS-wide keywords (e.g. `unset` from a cleared row) must not throw JSON.parse
    // or count as authored press rows (#2127).
    const cleared = await page.evaluate(async () => {
      const root = document.getElementById('exact-root');
      const errors = [];
      const onError = e => errors.push(String(e.error ?? e.message ?? e));
      window.addEventListener('error', onError);
      try {
        const keywords = [
          'unset', 'initial', 'inherit', 'revert', 'revert-layer',
          '{"scale":42}', '{"scale":[120,0,"cubic-bezier(0.2,inf,0.8,1)"]}',
          '{"scale":[240,0,"linear,ease"]}', '{"scale":[240,0,"inherit"]}', '{"scale":[240,0,"var(--x)"]}',
        ];
        const results = [];
        for (const kw of keywords) {
          root.innerHTML = `<div data-exact-on="press" style="--exact-press:0.5;scale:calc(var(--exact-press-factor,1));width:80px;height:40px">Press</div>`;
          const el = root.firstElementChild, box = el.getBoundingClientRect();
          el.style.setProperty('--exact-press-timing', kw);
          const pointer = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
            bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons,
            clientX: box.x + box.width / 2, clientY: box.y + box.height / 2,
          }));
          pointer('pointerdown', 1);
          const a = el.getAnimations().find(x => x.effect.getKeyframes().some(k => '--exact-press-scale-progress' in k));
          const duration = a?.effect.getTiming().duration ?? null;
          pointer('pointerup', 0);
          results.push({ kw, duration });
        }
        // Cleared press rows holding `unset` must not register authored press tracks,
        // and removing cleared inline press properties restores default dim eligibility.
        root.innerHTML = `<div data-exact-on="press" style="--exact-press:unset;--exact-press-translate:unset;--exact-press-opacity:unset;--exact-press-color:unset;--exact-press-background-color:unset;--exact-press-timing:unset;width:80px;height:40px">Unset</div>`;
        const clearedEl = root.firstElementChild;
        exact.hold(clearedEl, 'active');
        const clearedShown = exact.pressShown(clearedEl);
        const clearedTracks = clearedEl.getAnimations().map(a => Object.keys(a.effect.getKeyframes()[0]));
        exact.hold(clearedEl, null);
        for (const p of ['--exact-press', '--exact-press-translate', '--exact-press-opacity', '--exact-press-color', '--exact-press-background-color']) {
          clearedEl.style.removeProperty(p);
        }
        const restoredDims = Number(getComputedStyle(clearedEl).getPropertyValue('--exact-dims'));
        return { errors, results, clearedShown, clearedTracks, restoredDims };
      } finally {
        window.removeEventListener('error', onError);
      }
    });
    expect(cleared.errors).toEqual([]);
    expect(cleared.results).toEqual([
      { kw: 'unset', duration: 120 },
      { kw: 'initial', duration: 120 },
      { kw: 'inherit', duration: 120 },
      { kw: 'revert', duration: 120 },
      { kw: 'revert-layer', duration: 120 },
      { kw: '{"scale":42}', duration: 120 },
      { kw: '{"scale":[120,0,"cubic-bezier(0.2,inf,0.8,1)"]}', duration: 120 },
      { kw: '{"scale":[240,0,"linear,ease"]}', duration: 120 },
      { kw: '{"scale":[240,0,"inherit"]}', duration: 120 },
      { kw: '{"scale":[240,0,"var(--x)"]}', duration: 120 },
    ]);
    expect(cleared.clearedShown).toBeNull();
    expect(cleared.clearedTracks).toEqual([]);
    expect(cleared.restoredDims).toBe(1);
  } finally {
    await browser.close();
  }
}, 30_000);

// A list row washes while pressed unless the pressed node writes its own press (neutral.css). The sheet finds
// that by `data-exact-press-own`, which the input glue keeps beside `data-pressed` as the node's style changes.
engineTest.chromium('a pressed row that writes its own press is marked and takes no wash', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      document.getElementById('exact-root').innerHTML = '<div data-listrows="true"><div id="plain" data-exact-on="press" style="height:40px">Plain</div><div id="own" data-exact-on="press" style="height:40px;--exact-press-color:red">Own</div></div>';
      const pointer = (el, type) => { const box = el.getBoundingClientRect(); el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons: type === 'pointerdown' ? 1 : 0, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 })); };
      const marks = el => [el.hasAttribute('data-pressed'), el.hasAttribute('data-exact-press-own'), getComputedStyle(el).backgroundImage.startsWith('linear-gradient(')];
      // The glue hears a style change in a mutation observer, a microtask after it.
      const written = async (el, change) => { change(el.style); await Promise.resolve(); return marks(el); };
      const plain = document.getElementById('plain'), own = document.getElementById('own'), results = {};
      pointer(plain, 'pointerdown');
      results.plain = marks(plain);
      results.added = await written(plain, style => style.setProperty('--exact-press', '0.9'));
      results.removed = await written(plain, style => style.removeProperty('--exact-press'));
      pointer(plain, 'pointerup');
      await new Promise(done => { const wait = () => plain.hasAttribute('data-pressed') ? requestAnimationFrame(wait) : done(); wait(); });
      results.released = marks(plain);
      pointer(own, 'pointerdown');
      results.own = marks(own);
      // The sheet reads the mark, not the style's text: without the mark the row washes, its press property still written.
      own.removeAttribute('data-exact-press-own');
      results.unmarked = marks(own);
      pointer(own, 'pointerup');
      return results;
    });
    expect(seen).toEqual({ plain: [true, false, true], added: [true, true, false], removed: [true, false, true], released: [false, false, false], own: [true, true, false], unmarked: [true, false, true] });
  } finally { await browser.close(); }
}, 30_000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: :active transition times going in and node transition (or platform 120ms) times release`, async () => {
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    const seen = await page.evaluate(async () => {
      const root = document.getElementById('exact-root');
      const frame = () => new Promise(requestAnimationFrame);
      const track = (el, name) => el.getAnimations().find(a => a.effect.getKeyframes().some(k => name in k));
      const readY = el => {
        const t = getComputedStyle(el).translate.trim();
        return t === 'none' ? 0 : parseFloat(t.split(/\s+/)[1] ?? '0');
      };
      const pointer = (el, type, buttons) => {
        const r = el.getBoundingClientRect();
        el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons,
          clientX: r.x + r.width / 2, clientY: r.y + r.height / 2,
        }));
      };

      // 1. Issue #3306 style: 60ms ease-out going in, 280ms overshoot spring coming back.
      root.innerHTML = `<button data-exact-on="press" style="
        --exact-press-translate:0px 5px;--exact-press-x:0px;--exact-press-y:5px;--exact-translate-composes:1;
        --exact-press-timing:{&quot;translate&quot;:[280.0,0.0,&quot;cubic-bezier(0.34,1.56,0.64,1)&quot;]};
        --exact-press-timing-in:{&quot;translate&quot;:[60.0,0.0,&quot;ease-out&quot;]};
        width:100px;height:40px">Press me</button>`;
      const el = root.firstElementChild;
      pointer(el, 'pointerdown', 1);
      await frame();
      const aIn = track(el, '--exact-pressed');
      aIn.pause();
      aIn.currentTime = 30;
      const inTiming = [aIn.effect.getTiming().duration, aIn.effect.getTiming().easing];
      const yIn30 = readY(el);
      // Release at 30ms reverses on the release list, shortened by progress.
      pointer(el, 'pointerup', 0);
      const aRev = track(el, '--exact-pressed');
      aRev.pause();
      const revTiming = [aRev.effect.getTiming().duration, aRev.effect.getTiming().easing];
      aRev.finish();
      await frame();
      // Full press then release plays the full 280ms overshoot curve.
      pointer(el, 'pointerdown', 1);
      await frame();
      track(el, '--exact-pressed').finish();
      pointer(el, 'pointerup', 0);
      const aOut = track(el, '--exact-pressed');
      aOut.pause();
      aOut.currentTime = 140;
      const outTiming = [aOut.effect.getTiming().duration, aOut.effect.getTiming().easing];
      const yOut140 = readY(el);
      aOut.finish();
      await frame();
      // Quick tap before first frame shows pressed endpoint for one frame, then releases on 280ms.
      pointer(el, 'pointerdown', 1);
      pointer(el, 'pointerup', 0);
      await frame();
      const quickFirst = [el.hasAttribute('data-pressed'), readY(el)];
      await frame();
      const aQuick = track(el, '--exact-pressed');
      const quickOut = aQuick ? [aQuick.effect.getTiming().duration, aQuick.effect.getTiming().easing] : null;
      aQuick?.finish();
      await frame();

      // 2. `:active` alone writes a transition: in on its list, back on the web's 120ms.
      root.innerHTML = `<button data-exact-on="press" style="
        --exact-press-translate:0px 5px;--exact-press-x:0px;--exact-press-y:5px;--exact-translate-composes:1;
        --exact-press-timing-in:{&quot;translate&quot;:[60.0,0.0,&quot;ease-out&quot;]};
        width:100px;height:40px">In only</button>`;
      const only = root.firstElementChild;
      pointer(only, 'pointerdown', 1);
      await frame();
      const aOnlyIn = track(only, '--exact-pressed');
      const onlyIn = [aOnlyIn.effect.getTiming().duration, aOnlyIn.effect.getTiming().easing];
      aOnlyIn.finish();
      pointer(only, 'pointerup', 0);
      const aOnlyOut = track(only, '--exact-pressed');
      const onlyOut = [aOnlyOut.effect.getTiming().duration, aOnlyOut.effect.getTiming().easing];
      aOnlyOut.finish();
      await frame();

      // 3. Uncovered property in `:active` list lands at once going in (never falls back to node list),
      //    and cleared (`unset`) `--exact-press-timing-in` falls back to node list.
      root.innerHTML = `<div data-exact-on="press" style="
        --exact-press-translate:0px 5px;--exact-press-x:0px;--exact-press-y:5px;--exact-translate-composes:1;
        --exact-press-opacity:0.5;
        --exact-press-timing:{&quot;translate&quot;:[280.0,0.0,&quot;linear&quot;],&quot;opacity&quot;:[280.0,0.0,&quot;linear&quot;]};
        --exact-press-timing-in:{&quot;opacity&quot;:[60.0,0.0,&quot;linear&quot;]};
        width:100px;height:40px">Partial</div>`;
      const partial = root.firstElementChild;
      pointer(partial, 'pointerdown', 1);
      await frame();
      const partialIn = [
        track(partial, '--exact-press-opacity-progress')?.effect.getTiming().duration ?? null,
        track(partial, '--exact-pressed')?.effect.getTiming().duration ?? null,
      ];
      partial.getAnimations().forEach(a => a.finish());
      pointer(partial, 'pointerup', 0);
      const partialOut = [
        track(partial, '--exact-press-opacity-progress')?.effect.getTiming().duration ?? null,
        track(partial, '--exact-pressed')?.effect.getTiming().duration ?? null,
      ];
      partial.getAnimations().forEach(a => a.finish());
      await frame();
      partial.style.setProperty('--exact-press-timing-in', 'unset');
      pointer(partial, 'pointerdown', 1);
      const fallbackIn = track(partial, '--exact-pressed')?.effect.getTiming().duration ?? null;
      pointer(partial, 'pointerup', 0);

      return { inTiming, yIn30, revTiming, outTiming, yOut140, quickFirst, quickOut, onlyIn, onlyOut, partialIn, partialOut, fallbackIn };
    });
    expect(seen.inTiming).toEqual([60, 'ease-out']);
    expect(seen.yIn30).toBeCloseTo(3.423, 2);
    expect(seen.revTiming[0]).toBeCloseTo(191.7, 0);
    expect(seen.revTiming[1]).toBe('cubic-bezier(0.34, 1.56, 0.64, 1)');
    expect(seen.outTiming).toEqual([280, 'cubic-bezier(0.34, 1.56, 0.64, 1)']);
    expect(seen.yOut140).toBeCloseTo(-0.437, 2);
    expect(seen.quickFirst).toEqual([true, 5]);
    expect(seen.quickOut).toEqual([280, 'cubic-bezier(0.34, 1.56, 0.64, 1)']);
    expect(seen.onlyIn).toEqual([60, 'ease-out']);
    expect(seen.onlyOut).toEqual([120, 'cubic-bezier(0.16, 1, 0.3, 1)']);
    expect(seen.partialIn).toEqual([60, 0]);
    expect(seen.partialOut).toEqual([280, 280]);
    expect(seen.fallbackIn).toBe(280);
  } finally { await browser.close(); }
}, 30_000);
