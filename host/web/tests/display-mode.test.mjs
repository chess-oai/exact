// LLP 1039 D7: a compiled app reads the browser's display-mode, including
// transitions, through the same media reporter as the wasm target.
import { test, expect, afterAll } from 'bun:test';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { drivable } from '../../../scripts/coverage.mjs';
import { EXE } from '../../../scripts/paths.mjs';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));
let sharedWasmDist;
function interactionGalleryWasm() {
  if (sharedWasmDist) return sharedWasmDist;
  const dist = mkdtempSync(resolve(tmpdir(), 'exact-display-mode-wasm-'));
  const build = spawnSync(process.execPath, ['host/web/build.mjs', 'interaction-gallery', '--wasm'], {
    cwd: ROOT, encoding: 'utf8', maxBuffer: 64 << 20, env: { ...process.env, EXACT_WEB_DIST: dist },
  });
  expect(build.status, build.stderr + build.stdout).toBe(0);
  sharedWasmDist = dist;
  return dist;
}
afterAll(() => { if (sharedWasmDist) rmSync(sharedWasmDist, { recursive: true, force: true }); });
test('viewport media changes update resources, rendered text and packed facts', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-display-mode-'));
  let server, browser;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Display mode', app: { id: 'com.example.displaymode', name: 'Display mode' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), [
      'shape Viewport',
      '  displayMode: string',
      '  colorGamut: string',
      '  dynamicRange: string',
      '  devicePosture: string',
      '  horizontalViewportSegments: number',
      '  verticalViewportSegments: number',
      '  update: string',
      'component App',
      '  resource viewport = exactViewport() as shape Viewport',
      '  view',
      '    column',
      '      text viewport.displayMode testId="mode"',
      '      text viewport.devicePosture testId="posture"',
      '      text `${viewport.horizontalViewportSegments}/${viewport.verticalViewportSegments}` testId="segments"',
      '',
    ].join('\n'));
    const dist = resolve(dir, 'dist');
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'display-mode', '--out', dist, '--render', 'js'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(build.status, build.stderr + build.stdout).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const path = new URL(req.url).pathname;
      if (['/navigation.js', '/grant-admission.js'].includes(path)) return new Response(Bun.file(resolve(dist, '.gen', path.slice(1))));
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.addInitScript(() => {
      const real = matchMedia.bind(window), lists = [];
      window.matchMedia = query => {
        const list = real(query), mode = /^\(display-mode: (.+)\)$/.exec(query)?.[1];
        const update = /^\(update: (.+)\)$/.exec(query)?.[1];
        if (update) {
          Object.defineProperty(list, 'matches', { get: () => window.testUpdate === update });
          lists.push(list);
          return list;
        }
        if (mode || query.startsWith("(color-gamut:") || query === "(dynamic-range: high)") {
          const live = real(query);
          Object.defineProperty(list, 'matches', { get: () => {
            if (mode) return window.testDisplayMode == null ? live.matches : window.testDisplayMode === mode;
            if (query === '(dynamic-range: high)') return window.testHDR ?? live.matches;
            if (window.testGamut == null) return live.matches;
            return query === '(color-gamut: p3)' ? window.testGamut !== 'srgb' : window.testGamut === 'rec2020';
          } });
          lists.push(list);
        }
        return list;
      };
      window.changeUpdate = update => {
        window.testUpdate = update;
        for (const list of lists) list.dispatchEvent(new Event('change'));
      };
      window.changeDisplayMode = mode => {
        window.testDisplayMode = mode;
        for (const list of lists) list.dispatchEvent(new Event('change'));
      };
    });
    await page.goto(`http://127.0.0.1:${server.port}/?agent`);
    await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
    const agrees = async mode => {
      await page.waitForFunction(async expected => {
        const state = await exact.agentSettled({ op: 'state' });
        return state.resources.viewport.displayMode === expected;
      }, mode);
      const result = await page.evaluate(async expected => {
        const state = await exact.agentSettled({ op: 'state' });
        return [matchMedia(`(display-mode: ${expected})`).matches, state.resources.viewport.displayMode, state.device.displayMode];
      }, mode);
      expect(result).toEqual([true, mode, mode]);
      const packed = await page.evaluate(async () => {
        const { preferences, foldBits, fold } = await import('/navigation.js');
        const bits = (preferences() | foldBits()) >>> 0, f = fold();
        const state = await exact.agentSettled({ op: 'state' });
        const mode = ['standalone', 'browser', 'fullscreen', 'minimal-ui', 'window-controls-overlay', 'picture-in-picture', 'tabbed'][(bits >>> 29) & 7];
        const gamut = matchMedia('(color-gamut: rec2020)').matches ? 'rec2020' : matchMedia('(color-gamut: p3)').matches ? 'p3' : 'srgb';
        const hdr = matchMedia('(dynamic-range: high)').matches ? 'high' : 'standard';
        return {
          actual: [(bits >>> 9) & 255, (bits >>> 17) & 255, (bits >>> 8) & 1, mode, ['srgb', 'p3', 'rec2020', 'rec2020'][(bits >>> 26) & 3], bits & (1 << 28) ? 'high' : 'standard'],
          expected: [f.cols, f.rows, f.posture === 'folded' ? 1 : 0, state.resources.viewport.displayMode, gamut, hdr],
          resource: [state.resources.viewport.horizontalViewportSegments, state.resources.viewport.verticalViewportSegments, state.resources.viewport.colorGamut, state.resources.viewport.dynamicRange],
          expectedResource: [f.cols, f.rows, gamut, hdr],
        };
      });
      expect(packed.actual).toEqual(packed.expected);
      expect(packed.resource).toEqual(packed.expectedResource);
    };
    await agrees('browser');
    await page.evaluate(() => {
      const button = document.createElement('button');
      button.id = 'enter-fullscreen'; button.textContent = 'Enter fullscreen';
      button.onclick = () => document.documentElement.requestFullscreen();
      window.fullscreenChanged = new Promise(done => document.addEventListener('fullscreenchange', done, { once: true }));
      document.body.append(button);
    });
    await page.locator('#enter-fullscreen').click();
    // `document.fullscreenElement` is set before the display-mode media changes are sent, and `fullscreenchange` comes after them
    // (the headless shell changes display-mode to fullscreen; Chrome's full build on macOS keeps browser).
    await page.evaluate(() => window.fullscreenChanged);
    expect(await page.evaluate(() => !!document.fullscreenElement)).toBe(true);
    // Chrome on macOS may keep display-mode: browser for DOM fullscreen.
    // This fact follows its media query, not document.fullscreenElement.
    const current = () => page.evaluate(() => ['browser', 'fullscreen', 'standalone', 'minimal-ui', 'window-controls-overlay', 'picture-in-picture', 'tabbed'].find(v => matchMedia(`(display-mode: ${v})`).matches));
    await agrees(await current());
    await page.evaluate(() => new Promise(done => { document.addEventListener('fullscreenchange', done, { once: true }); document.exitFullscreen(); }));
    await agrees(await current());
    // Exercise change delivery even on a browser whose real window mode
    // stays browser, and modes that require an installed web application.
    for (const [i, mode] of ['fullscreen', 'window-controls-overlay', 'standalone', 'minimal-ui', 'picture-in-picture', 'tabbed', 'browser'].entries()) {
      await page.evaluate(async ({ i, mode }) => {
        const { preferFold } = await import('/navigation.js');
        preferFold({ cols: 4, rows: 2, posture: 'folded' });
        window.testGamut = ['srgb', 'p3', 'rec2020'][i % 3];
        window.testHDR = i % 2 === 0;
        changeDisplayMode(mode);
      }, { i, mode });
      await agrees(mode);
    }
    // LLP 1101.003 D6: `update` follows its media query, `fast` when neither `slow` nor `none` matches.
    for (const update of ['none', 'slow', 'fast']) {
      await page.evaluate(update => changeUpdate(update), update);
      await page.waitForFunction(async expected => {
        const state = await exact.agentSettled({ op: 'state' });
        return state.resources.viewport.update === expected;
      }, update);
    }

    // Keep the browser's CSS fold signals while removing both JavaScript interfaces
    await page.close();
    const foldPage = await browser.newPage();
    await foldPage.addInitScript(() => {
      Object.defineProperty(navigator, 'devicePosture', { value: undefined, configurable: true });
      Object.defineProperty(window, 'viewport', { value: undefined, configurable: true });
    });
    await foldPage.goto(`http://127.0.0.1:${server.port}/?agent`);
    await foldPage.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
    const cdp = await foldPage.context().newCDPSession(foldPage);
    const { width, height } = foldPage.viewportSize();
    for (const [orientation, cols, rows] of [['vertical', 2, 1], ['horizontal', 1, 2], [null, 1, 1]]) {
      const offset = Math.floor((orientation === 'vertical' ? width : height) / 2) - 10;
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width, height, deviceScaleFactor: 1, mobile: false,
        ...(orientation ? { displayFeature: { orientation, offset, maskLength: 20 } } : {}),
      });
      await cdp.send('Emulation.setDevicePostureOverride', { posture: { type: orientation ? 'folded' : 'continuous' } });
      await foldPage.waitForFunction(async expected => {
        const state = await exact.agentSettled({ op: 'state' });
        return state.resources.viewport.horizontalViewportSegments === expected.cols
          && state.resources.viewport.verticalViewportSegments === expected.rows
          && state.resources.viewport.devicePosture === expected.posture;
      }, { cols, rows, posture: orientation ? 'folded' : 'continuous' });
      await foldPage.waitForFunction(expected => document.querySelector('[data-testid="segments"]')?.textContent === expected, `${cols}/${rows}`);
      const result = await foldPage.evaluate(async () => {
        const { foldEnv, foldBits } = await import('/navigation.js');
        const env = foldEnv(), bits = foldBits();
        return { env, bits: [(bits >>> 9) & 255, (bits >>> 17) & 255, !!(bits & 256)], jsAbsent: !navigator.devicePosture && !window.viewport };
      });
      expect(result.jsAbsent).toBe(true);
      expect(result.bits).toEqual([cols, rows, !!orientation]);
      const rects = orientation === 'vertical' ? [[0, 0, offset, height], [offset + 20, 0, width - offset - 20, height]]
        : orientation === 'horizontal' ? [[0, 0, width, offset], [0, offset + 20, width, height - offset - 20]] : [];
      expect(result.env['viewport-segments']).toEqual(rects);
    }
    // A posture-only change must notify the app even when the viewport never resizes
    await cdp.send('Emulation.setDevicePostureOverride', { posture: { type: 'folded' } });
    await foldPage.waitForFunction(() => document.querySelector('[data-testid="posture"]')?.textContent === 'folded');
    // The agent's substitute reaches the app once the agent announces it (LLP 1078 D6): its copy of the navigation
    // module is not the page's, and the facts re-answer on the announcement alone
    const preferred = await foldPage.evaluate(() => exact.agentSettled({ op: 'prefer', fold: { cols: 3, rows: 1, gap: 0 } }));
    expect(preferred.fold?.['horizontal-viewport-segments']).toBe(3);
    await foldPage.waitForFunction(() => document.querySelector('[data-testid="segments"]')?.textContent === '3/1', null, { timeout: 10000 });
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180000);

// LLP 1078 D6, D7: the wasm target's agent applies a `prefer` fold group and announces it once to the page's fold
// listeners, and an empty group drops the substitute, so the browser's own fold returns
test("the wasm agent announces each fold preference once and an empty one restores the browser's fold", async () => {
  // Any app's wasm build has the agent: Interaction Gallery's
  const dist = interactionGalleryWasm();
  let server, browser;
  try {
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.port}/?agent`);
    await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
    await page.evaluate(() => exact.ready);
    // The browser's own fold: two segments either side of a 20 px hinge
    const cdp = await page.context().newCDPSession(page);
    const { width, height } = page.viewportSize(), offset = Math.floor(width / 2) - 10;
    await cdp.send('Emulation.setDeviceMetricsOverride', {
      width, height, deviceScaleFactor: 1, mobile: false, displayFeature: { orientation: 'vertical', offset, maskLength: 20 },
    });
    await cdp.send('Emulation.setDevicePostureOverride', { posture: { type: 'folded' } });
    await page.waitForFunction(() => matchMedia('(horizontal-viewport-segments: 2)').matches);
    // Each announcement, with the substitute's columns the page holds as it is heard (0 for none)
    await page.evaluate(() => { globalThis.folds = []; addEventListener('exact-fold', () => globalThis.folds.push(exact.foldSubstitute?.cols ?? 0)); });
    const prefer = request => page.evaluate(r => exact.agentSettled({ op: 'prefer', ...r }), request);
    const folds = () => page.evaluate(() => globalThis.folds);
    expect((await prefer({ fold: { cols: 3, rows: 1, gap: 0 } })).fold['horizontal-viewport-segments']).toBe(3);
    expect(await folds()).toEqual([3]);
    expect((await prefer({ fold: {} })).fold).toEqual({
      'device-posture': 'folded', 'horizontal-viewport-segments': 2, 'vertical-viewport-segments': 1,
      'viewport-segments': [[0, 0, offset, height], [offset + 20, 0, width - offset - 20, height]],
    });
    expect(await folds()).toEqual([3, 0]);
    // A preference without a fold group, applied, announces none
    expect((await prefer({ page: { online: 'false' } })).page.online).toBe(false);
    expect(await folds()).toEqual([3, 0]);
  } finally {
    await browser?.close();
    server?.stop(true);
  }
}, 600000);

// LLP 1039 D7: `exactViewport().fullscreen` tracks `document.fullscreenElement === document.documentElement`
// on both web targets across engines, ignores `<video>` fullscreen and `prefer display-mode fullscreen`,
// and leaves `displayMode` following the page's `display-mode` media query.
test('exactViewport().fullscreen tracks root fullscreen on both web targets without moving on video or prefer display-mode', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fullscreen-web-'));
  const jsDist = resolve(dir, 'js-dist'), plan = resolve(dir, 'app.plan');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Fullscreen', app: { id: 'com.exact.interaction-gallery', name: 'Fullscreen' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), [
      'shape Viewport',
      '  width: number',
      '  height: number',
      '  fullscreen: bool',
      '  displayMode: string',
      'component App',
      '  resource viewport = exactViewport() as shape Viewport',
      '  state armTimer = false',
      '  action toggle',
      '    if viewport.fullscreen',
      '      exitFullscreen()',
      '    else',
      '      requestFullscreen()',
      '  action enter',
      '    requestFullscreen()',
      '  action scheduleEnter',
      '    armTimer = true',
      '  task delayed when armTimer',
      '    after(10, enter)',
      '  view',
      '    column',
      '      text (viewport.fullscreen ? "full" : "window") testId="fs"',
      '      text viewport.displayMode testId="mode"',
      '      text `${viewport.width}x${viewport.height}:${viewport.fullscreen}` testId="snap"',
      '      button "Toggle" press=toggle testId="toggle"',
      '      button "Enter" press=enter testId="enter"',
      '      button "Timer" press=scheduleEnter testId="timer"',
      '      video src="" id="clip" width=160 height=90',
      '',
    ].join('\n'));
    const jsBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'fullscreen', '--out', jsDist, '--render', 'js'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(jsBuild.status, jsBuild.stderr + jsBuild.stdout).toBe(0);
    const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), `debug/contract${EXE}`);
    const planBuild = existsSync(compiler)
      ? spawnSync(compiler, ['build', resolve(dir, 'app.contract'), '-o', plan], { cwd: ROOT, encoding: 'utf8' })
      : spawnSync('cargo', ['run', '-q', '-p', 'contract', '--', 'build', resolve(dir, 'app.contract'), '-o', plan], { cwd: ROOT, encoding: 'utf8' });
    expect(planBuild.status, planBuild.stderr + planBuild.stdout).toBe(0);
    const wasmDist = interactionGalleryWasm();
    const modes = ['browser', 'fullscreen', 'standalone', 'minimal-ui', 'window-controls-overlay', 'picture-in-picture', 'tabbed'];
    const open = async (target, page, url) => {
      await page.goto(url);
      await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
      if (target === 'wasm') {
        await page.evaluate(async () => {
          await exact.ready;
          const bytes = await fetch('/__plan').then(r => r.arrayBuffer());
          await exact.reload(new Uint8Array(bytes), true);
        });
      }
    };
    for (const [target, dist] of [['js', jsDist], ['wasm', wasmDist]]) {
      const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
        const path = new URL(req.url).pathname;
        if (path === '/__plan') return new Response(Bun.file(plan));
        return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
      } });
      try {
        for (const engine of engines) {
          const browser = await suiteBrowser(engine);
          try {
            const page = await browser.newPage();
            await open(target, page, `http://127.0.0.1:${server.port}/?agent`);
            const read = () => page.evaluate(async modes => {
              const state = await exact.agentSettled({ op: 'state' });
              const media = modes.find(v => matchMedia(`(display-mode: ${v})`).matches);
              return {
                vpFull: state.resources.viewport.fullscreen,
                devFull: state.device.fullscreen,
                vpMode: state.resources.viewport.displayMode,
                devMode: state.device.displayMode,
                text: document.querySelector('[data-testid="fs"]')?.textContent,
                media,
                tag: document.fullscreenElement?.tagName ?? null,
              };
            }, modes);
            const initial = await read();
            expect([target, engine, initial.vpFull, initial.devFull, initial.text, initial.vpMode, initial.devMode])
              .toEqual([target, engine, false, false, 'window', initial.media, initial.media]);
            const pageErrors = [];
            page.on('pageerror', e => pageErrors.push(e.message));

            // Root full screen entry from a click.
            await page.evaluate(() => {
              const make = (id, label, run) => {
                const b = document.createElement('button');
                b.id = id; b.textContent = label;
                b.onclick = () => {
                  window.fsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
                  try { window.fsReq = Promise.resolve(run()).then(() => 'ok', e => `err:${e?.name ?? e}`); }
                  catch (e) { window.fsReq = Promise.resolve(`err:${e?.name ?? e}`); }
                };
                document.body.append(b);
              };
              make('enter-root', 'Enter root', () => document.documentElement.requestFullscreen());
              make('enter-video', 'Enter video', () => document.querySelector('video').requestFullscreen());
            });
            await page.locator('#enter-root').click();
            const rootStatus = await page.evaluate(() => window.fsReq);
            if (engine === 'chromium') expect(rootStatus, `${target}/${engine}`).toBe('ok');
            if (rootStatus === 'ok') {
              await page.evaluate(() => window.fsChanged);
              await page.waitForFunction(async () => (await exact.agentSettled({ op: 'state' })).resources.viewport.fullscreen === true);
              const inRoot = await read();
              expect([target, engine, inRoot.tag, inRoot.vpFull, inRoot.devFull, inRoot.text, inRoot.vpMode, inRoot.devMode])
                .toEqual([target, engine, 'HTML', true, true, 'full', inRoot.media, inRoot.media]);
              // Exit with Escape where the engine binds it, else `document.exitFullscreen()`.
              // Arm `fullscreenchange` before Escape, then check and call `document.exitFullscreen()`
              // atomically in one evaluate so a concurrent exit cannot hang.
              await page.evaluate(() => {
                window.fsExited = new Promise(r => {
                  if (!document.fullscreenElement) return r('already');
                  document.addEventListener('fullscreenchange', () => r('event'), { once: true });
                });
              });
              await page.keyboard.press('Escape');
              await page.evaluate(() => {
                if (!document.fullscreenElement) return window.fsExited;
                return Promise.all([
                  window.fsExited,
                  Promise.resolve().then(() => document.exitFullscreen()).catch(() => {}),
                ]);
              });
              await page.waitForFunction(async () => (await exact.agentSettled({ op: 'state' })).resources.viewport.fullscreen === false);
              const exited = await read();
              expect([target, engine, exited.tag, exited.vpFull, exited.devFull, exited.text, exited.vpMode, exited.devMode])
                .toEqual([target, engine, null, false, false, 'window', exited.media, exited.media]);

              // A `<video>` in full screen keeps `fullscreen` false.
              await page.locator('#enter-video').click();
              const videoStatus = await page.evaluate(() => window.fsReq);
              if (engine === 'chromium') expect(videoStatus, `${target}/${engine}`).toBe('ok');
              if (videoStatus === 'ok') {
                await page.evaluate(() => window.fsChanged);
                const inVideo = await read();
                expect([target, engine, inVideo.tag, inVideo.vpFull, inVideo.devFull, inVideo.text, inVideo.vpMode, inVideo.devMode])
                  .toEqual([target, engine, 'VIDEO', false, false, 'window', inVideo.media, inVideo.media]);
                await page.evaluate(() => {
                  if (!document.fullscreenElement) return;
                  const done = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
                  return Promise.all([done, Promise.resolve().then(() => document.exitFullscreen()).catch(() => {})]);
                });
                const afterVideo = await read();
                expect([target, engine, afterVideo.vpFull, afterVideo.devFull]).toEqual([target, engine, false, false]);
              }

              // Bare Contract `requestFullscreen()` / `exitFullscreen()` toggle from a user gesture
              // and repeated entry no-op while already full screen.
              await page.evaluate(() => { window.fsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true })); });
              await page.getByTestId('toggle').click();
              await page.evaluate(() => window.fsChanged);
              await page.waitForFunction(() => document.querySelector('[data-testid="fs"]')?.textContent === 'full');
              const cmdFull = await read();
              expect([target, engine, cmdFull.tag, cmdFull.vpFull, cmdFull.devFull, cmdFull.text])
                .toEqual([target, engine, 'HTML', true, true, 'full']);
              const beforeRepeat = await page.evaluate(async () => (await exact.agentSettled({ op: 'logs' })).next);
              await page.getByTestId('enter').click();
              const repeatLogs = await page.evaluate(async since => (await exact.agentSettled({ op: 'logs', since })).lines, beforeRepeat);
              expect(repeatLogs.some(l => l.includes('requestFullscreen refused')), `${target}/${engine} repeat`).toBe(false);
              await page.evaluate(() => { window.fsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true })); });
              await page.getByTestId('toggle').click();
              await page.evaluate(() => window.fsChanged);
              await page.waitForFunction(() => document.querySelector('[data-testid="fs"]')?.textContent === 'window');
              const cmdExited = await read();
              expect([target, engine, cmdExited.tag, cmdExited.vpFull, cmdExited.devFull, cmdExited.text, pageErrors])
                .toEqual([target, engine, null, false, false, 'window', []]);
            }

            // `prefer display-mode fullscreen` sets `displayMode` to `fullscreen` and leaves `fullscreen` false.
            await page.evaluate(() => exact.agentSettled({ op: 'prefer', media: { 'display-mode': 'fullscreen' } }));
            await page.waitForFunction(async () => (await exact.agentSettled({ op: 'state' })).resources.viewport.displayMode === 'fullscreen');
            const preferred = await read();
            expect([target, engine, preferred.vpMode, preferred.devMode, preferred.vpFull, preferred.devFull, preferred.text])
              .toEqual([target, engine, 'fullscreen', 'fullscreen', false, false, 'window']);
            await page.close();

            // Timer-driven `requestFullscreen()` without user activation refuses cleanly without flipping `fullscreen`.
            // Driven inside an init script before any `page.evaluate` so Playwright's synthetic CDP userGesture is absent.
            const timerPage = await browser.newPage();
            const timerErrors = [];
            timerPage.on('pageerror', e => timerErrors.push(e.message));
            await timerPage.addInitScript(t => {
              window.timerRefusal = (async () => {
                const end = performance.now() + 15000;
                while (typeof globalThis.exact?.agentSettled !== 'function' && performance.now() < end) {
                  await new Promise(r => setTimeout(r, 10));
                }
                if (t === 'wasm') {
                  await exact.ready;
                  const bytes = await fetch('/__plan').then(r => r.arrayBuffer());
                  await exact.reload(new Uint8Array(bytes), true);
                }
                const since = (await exact.agentSettled({ op: 'logs' })).next;
                document.querySelector('[data-testid="timer"]').click();
                await exact.agentSettled({ op: 'clock', to: 50 });
                let lines = [];
                while (performance.now() < end) {
                  ({ lines } = await exact.agentSettled({ op: 'logs', since }));
                  if (lines.some(l => l.includes('requestFullscreen refused:'))) break;
                  await new Promise(r => setTimeout(r, 10));
                }
                const state = await exact.agentSettled({ op: 'state' });
                const result = {
                  refused: lines.some(l => l.includes('requestFullscreen refused:')),
                  lines,
                  tag: document.fullscreenElement?.tagName ?? null,
                  vpFull: state.resources.viewport.fullscreen,
                  devFull: state.device.fullscreen,
                  text: document.querySelector('[data-testid="fs"]')?.textContent,
                };
                console.log('exact-timer-refusal-done');
                return result;
              })();
            }, target);
            const timerDone = timerPage.waitForEvent('console', m => m.text() === 'exact-timer-refusal-done');
            await timerPage.goto(`http://127.0.0.1:${server.port}/?agent`);
            await timerDone;
            const afterTimer = await timerPage.evaluate(() => window.timerRefusal);
            expect([target, engine, afterTimer.refused, afterTimer.tag, afterTimer.vpFull, afterTimer.devFull, afterTimer.text, timerErrors], `${target}/${engine} timer: ${afterTimer.lines.join(' | ')}`)
              .toEqual([target, engine, true, null, false, false, 'window', []]);
            await timerPage.close();

            // LLP 1039 D2, D7: on the web, a full-screen transition and the resize it causes are
            // separate browser events and commit in the order the engine delivers them without
            // delay. Pin each engine's observed `(width, height, fullscreen)` commit order.
            const orderCtx = await browser.newContext({ viewport: null });
            try {
              const orderPage = await orderCtx.newPage();
              if (engine === 'chromium') {
                const cdp = await orderCtx.newCDPSession(orderPage);
                const { windowId } = await cdp.send('Browser.getWindowForTarget');
                await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 654, height: 450, windowState: 'normal' } });
              }
              await open(target, orderPage, `http://127.0.0.1:${server.port}/?agent`);
              const before = await orderPage.evaluate(async () => {
                const state = await exact.agentSettled({ op: 'state' });
                const snapEl = document.querySelector('[data-testid="snap"]');
                let bw = innerWidth, bh = innerHeight, bfull = document.fullscreenElement === document.documentElement;
                let lastBrowser = `${bw}x${bh}:${bfull}`, lastApp = snapEl.textContent;
                window.browserSteps = [];
                window.appSteps = [];
                const pushBrowser = () => {
                  const s = `${bw}x${bh}:${bfull}`;
                  if (s !== lastBrowser) { lastBrowser = s; window.browserSteps.push(s); }
                };
                addEventListener('resize', () => { bw = innerWidth; bh = innerHeight; pushBrowser(); });
                document.addEventListener('fullscreenchange', () => { bfull = document.fullscreenElement === document.documentElement; pushBrowser(); });
                new MutationObserver(() => {
                  const s = snapEl.textContent;
                  if (s !== lastApp) { lastApp = s; window.appSteps.push(s); }
                }).observe(snapEl, { characterData: true, childList: true, subtree: true });
                const b = document.createElement('button');
                b.id = 'enter-root'; b.textContent = 'Enter root';
                b.onclick = () => {
                  window.fsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
                  try { window.fsReq = Promise.resolve(document.documentElement.requestFullscreen()).then(() => 'ok', e => `err:${e?.name ?? e}`); }
                  catch (e) { window.fsReq = Promise.resolve(`err:${e?.name ?? e}`); }
                };
                document.body.append(b);
                return { w0: innerWidth, h0: innerHeight, sw: screen.width, sh: screen.height, snap0: snapEl.textContent, vp: state.resources.viewport };
              });
              expect([target, engine, before.snap0]).toEqual([target, engine, `${before.w0}x${before.h0}:false`]);
              await orderPage.locator('#enter-root').click();
              const orderStatus = await orderPage.evaluate(() => window.fsReq);
              if (engine === 'chromium') expect(orderStatus, `${target}/${engine} order`).toBe('ok');
              if (orderStatus === 'ok') {
                await orderPage.evaluate(() => window.fsChanged);
                await orderPage.waitForFunction(async () => {
                  const st = await exact.agentSettled({ op: 'state' });
                  return st.resources.viewport.fullscreen === true
                    && st.resources.viewport.width === innerWidth
                    && st.resources.viewport.height === innerHeight
                    && document.querySelector('[data-testid="snap"]')?.textContent === `${innerWidth}x${innerHeight}:true`;
                });
                const enter = await orderPage.evaluate(() => ({
                  w: innerWidth, h: innerHeight,
                  app: window.appSteps.splice(0),
                  browser: window.browserSteps.splice(0),
                }));
                const resized = enter.w !== before.w0 || enter.h !== before.h0;
                if (engine === 'chromium' && !process.env.CHROME && before.sw > before.w0) {
                  expect(resized, `${target}/${engine} headless shell resizes on fullscreen`).toBe(true);
                }
                expect([target, engine, enter.app]).toEqual([target, engine, enter.browser]);
                if (engine === 'chromium' && resized) {
                  // Chromium headless shell fires `resize` before `fullscreenElement` flips: two commits.
                  expect([target, engine, enter.app]).toEqual([target, engine, [`${enter.w}x${enter.h}:false`, `${enter.w}x${enter.h}:true`]]);
                } else if (!resized) {
                  expect([target, engine, enter.app]).toEqual([target, engine, [`${before.w0}x${before.h0}:true`]]);
                }
                await orderPage.evaluate(({ w0, h0, resized }) => {
                  const fsDone = !document.fullscreenElement
                    ? Promise.resolve()
                    : new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
                  const sizeDone = !resized || (innerWidth === w0 && innerHeight === h0)
                    ? Promise.resolve()
                    : new Promise(r => {
                      const onResize = () => { if (innerWidth === w0 && innerHeight === h0) { removeEventListener('resize', onResize); r(); } };
                      addEventListener('resize', onResize);
                    });
                  return Promise.all([
                    fsDone,
                    sizeDone,
                    document.fullscreenElement ? Promise.resolve().then(() => document.exitFullscreen()).catch(() => {}) : Promise.resolve(),
                  ]);
                }, { w0: before.w0, h0: before.h0, resized });
                await orderPage.waitForFunction(async ({ w0, h0 }) => {
                  const st = await exact.agentSettled({ op: 'state' });
                  return st.resources.viewport.fullscreen === false
                    && st.resources.viewport.width === w0
                    && st.resources.viewport.height === h0
                    && document.querySelector('[data-testid="snap"]')?.textContent === `${w0}x${h0}:false`;
                }, { w0: before.w0, h0: before.h0 });
                const exit = await orderPage.evaluate(() => ({
                  app: window.appSteps.splice(0),
                  browser: window.browserSteps.splice(0),
                }));
                expect([target, engine, exit.app]).toEqual([target, engine, exit.browser]);
                if (engine === 'chromium' && resized) {
                  expect([target, engine, exit.app]).toEqual([target, engine, [`${before.w0}x${before.h0}:true`, `${before.w0}x${before.h0}:false`]]);
                } else if (!resized) {
                  expect([target, engine, exit.app]).toEqual([target, engine, [`${before.w0}x${before.h0}:false`]]);
                }

                // Exit where the DOM already reports `fullscreenElement === null` when `resize` arrives:
                // both targets must keep `fullscreen === true` in the resize commit and publish `false`
                // on `fullscreenchange` (two commits in browser order, never collapsed).
                await orderPage.locator('#enter-root').click();
                if ((await orderPage.evaluate(() => window.fsReq)) === 'ok') {
                  await orderPage.evaluate(() => window.fsChanged);
                  await orderPage.waitForFunction(async () => (await exact.agentSettled({ op: 'state' })).resources.viewport.fullscreen === true);
                  const splitExit = await orderPage.evaluate(async () => {
                    window.appSteps.length = 0;
                    const h = innerHeight, w1 = innerWidth === 640 ? 641 : 640;
                    Object.defineProperty(document, 'fullscreenElement', { configurable: true, get: () => null });
                    Object.defineProperty(window, 'innerWidth', { configurable: true, get: () => w1 });
                    try {
                      dispatchEvent(new Event('resize'));
                      const afterResize = await exact.agentSettled({ op: 'state' });
                      document.dispatchEvent(new Event('fullscreenchange'));
                      const afterFs = await exact.agentSettled({ op: 'state' });
                      return {
                        w1, h,
                        afterResize: [afterResize.resources.viewport.width, afterResize.resources.viewport.fullscreen, afterResize.device.fullscreen],
                        afterFs: [afterFs.resources.viewport.width, afterFs.resources.viewport.fullscreen, afterFs.device.fullscreen],
                        steps: window.appSteps.slice(),
                      };
                    } finally {
                      delete document.fullscreenElement;
                      delete window.innerWidth;
                    }
                  });
                  expect([target, engine, splitExit.afterResize]).toEqual([target, engine, [splitExit.w1, true, true]]);
                  expect([target, engine, splitExit.afterFs]).toEqual([target, engine, [splitExit.w1, false, false]]);
                  expect([target, engine, splitExit.steps]).toEqual([target, engine, [`${splitExit.w1}x${splitExit.h}:true`, `${splitExit.w1}x${splitExit.h}:false`]]);
                  await orderPage.evaluate(() => document.fullscreenElement && document.exitFullscreen().catch(() => {}));
                }
              }
            } finally {
              await orderCtx.close();
            }
          } finally {
            await browser.close();
          }
        }
      } finally {
        server.stop(true);
      }
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 600000);

// LLP 1039 D7: a waiting server-rendered page that reads `exactViewport().fullscreen`
// starts asleep at `false`, ignores non-root `fullscreenchange`, and wakes when the
// document root enters full screen (without `?agent`), for both inferred and explicit
// `activate=interaction` routes and on the wasm `document-glue.js` waiting host; a plan
// without `fullscreen` ships the exact base inline capture script with zero extra bytes.
test('a waiting rendered page wakes when the document root enters fullscreen', async () => {
  const engines = await drivable(['chromium']);
  if (!engines.length) return;
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fullscreen-ssr-'));
  const dist = resolve(dir, 'dist');
  const widthFullDir = resolve(dir, 'width-full');
  const widthFullDist = resolve(dir, 'width-full-dist');
  const plainDir = resolve(dir, 'plain');
  const plainDist = resolve(dir, 'plain-dist');
  let server, wfServer, wasmServer, browser;
  try {
    const manifest = name => JSON.stringify({ name, app: { id: `com.example.${name}`, name }, host: { web: {} } });
    writeFileSync(resolve(dir, 'app.json'), manifest('fullscreen.ssr'));
    writeFileSync(resolve(dir, 'app.contract'), [
      'routes nav',
      '  home "/" render=build',
      '  explicit "/explicit" render=build activate=interaction',
      'shape Viewport',
      '  fullscreen: bool',
      'component App',
      '  resource viewport = exactViewport() as shape Viewport',
      '  view',
      '    main',
      '      text (viewport.fullscreen ? "full" : "window") testId="fs"',
      '',
    ].join('\n'));
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'fullscreen-ssr', '--out', dist, '--render', 'js'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(build.status, build.stderr + build.stdout).toBe(0);

    // Explicit `activate=interaction` reading whole `width` beside `fullscreen` still wakes on root fullscreen.
    mkdirSync(widthFullDir, { recursive: true });
    writeFileSync(resolve(widthFullDir, 'app.json'), manifest('widthfull.ssr'));
    writeFileSync(resolve(widthFullDir, 'app.contract'), [
      'routes nav',
      '  home "/" render=build activate=interaction',
      'shape Viewport',
      '  width: number',
      '  fullscreen: bool',
      'component App',
      '  resource viewport = exactViewport() as shape Viewport',
      '  view',
      '    main',
      '      text `${viewport.width}:${viewport.fullscreen ? "full" : "window"}` testId="fs"',
      '',
    ].join('\n'));
    const wfBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'widthfull-ssr', '--out', widthFullDist, '--render', 'js'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: widthFullDir },
    });
    expect(wfBuild.status, wfBuild.stderr + wfBuild.stdout).toBe(0);

    // No-fullscreen differential: emitted page's inline capture script matches base `scheme.js + capture.js` byte-for-byte.
    mkdirSync(plainDir, { recursive: true });
    writeFileSync(resolve(plainDir, 'app.json'), manifest('plain.ssr'));
    writeFileSync(resolve(plainDir, 'app.contract'), 'routes nav\n  home "/" render=build activate=interaction\ncomponent App\n  view\n    main\n      text "plain"\n');
    const plainBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'plain-ssr', '--out', plainDist, '--render', 'js'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: plainDir },
    });
    expect(plainBuild.status, plainBuild.stderr + plainBuild.stdout).toBe(0);
    const baseCapture = (readFileSync(resolve(ROOT, 'host/web/scheme.js'), 'utf8') + readFileSync(resolve(ROOT, 'host/web-js/capture.js'), 'utf8')).trim();
    const plainHtml = readFileSync(resolve(plainDist, 'index.html'), 'utf8');
    expect(plainHtml).toContain(`<script>${baseCapture}</script>`);
    expect(plainHtml).not.toContain('fullscreenchange');

    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const p = new URL(req.url).pathname;
      const file = p === '/' ? 'index.html' : p === '/explicit' ? 'explicit/index.html' : p.slice(1);
      return new Response(Bun.file(resolve(dist, file)));
    } });
    wfServer = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const p = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(widthFullDist, p === '/' ? 'index.html' : p.slice(1))));
    } });
    browser = await suiteBrowser('chromium');
    for (const [label, url, suffix] of [
      ['/', `http://127.0.0.1:${server.port}/`, false],
      ['/explicit', `http://127.0.0.1:${server.port}/explicit`, false],
      ['width+fullscreen explicit', `http://127.0.0.1:${wfServer.port}/`, true],
    ]) {
      const page = await browser.newPage();
      await page.goto(url);
      // Wait until paint has fired and capture.js has evaluated the wake table (as document-render.test.mjs `decided`).
      await page.evaluate(() => new Promise(done => {
        setTimeout(done, 20_000);
        new PerformanceObserver((_, o) => { o.disconnect(); requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done))); })
          .observe({ type: 'paint', buffered: true });
      }));
      const before = await page.evaluate(() => {
        const cp = document.querySelector('script[type="application/vnd.exact.checkpoint"]');
        return {
          activate: cp?.dataset.activate,
          wake: JSON.parse(cp?.dataset.wake || '[]'),
          ready: !!globalThis.exact?.ready,
          text: document.querySelector('[data-testid="fs"]')?.textContent,
        };
      });
      expect(before.activate, label).toBe('interaction');
      expect(before.wake, label).toContainEqual(['fullscreen', false]);
      expect(before.ready, label).toBe(false);
      expect(suffix ? before.text.endsWith(':window') : before.text === 'window', label).toBe(true);

      await page.evaluate(() => {
        const video = document.createElement('video');
        video.id = 'ext-video';
        document.body.append(video);
        const add = (id, run) => {
          const b = document.createElement('button');
          b.id = id;
          b.onclick = () => {
            window.ssrFsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
            window.ssrFsReq = Promise.resolve(run()).then(() => 'ok', e => `err:${e?.name ?? e}`);
          };
          document.body.append(b);
        };
        add('ssr-video', () => document.getElementById('ext-video').requestFullscreen());
        add('ssr-root', () => document.documentElement.requestFullscreen());
      });

      // Non-root (`<video>`) full screen leaves the waiting page asleep.
      await page.locator('#ssr-video').click();
      expect(await page.evaluate(() => window.ssrFsReq)).toBe('ok');
      await page.evaluate(() => window.ssrFsChanged);
      expect(await page.evaluate(s => [!!globalThis.exact?.ready, s ? document.querySelector('[data-testid="fs"]')?.textContent.endsWith(':window') : document.querySelector('[data-testid="fs"]')?.textContent === 'window'], suffix)).toEqual([false, true]);
      await page.evaluate(() => {
        if (!document.fullscreenElement) return;
        const done = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
        return Promise.all([done, Promise.resolve().then(() => document.exitFullscreen()).catch(() => {})]);
      });

      // Root full screen from an external DOM button wakes the runtime and updates the page.
      await page.locator('#ssr-root').click();
      expect(await page.evaluate(() => window.ssrFsReq)).toBe('ok');
      await page.evaluate(() => window.ssrFsChanged);
      await page.waitForFunction(s => {
        const t = document.querySelector('[data-testid="fs"]')?.textContent ?? '';
        return s ? t.endsWith(':full') : t === 'full';
      }, suffix);
      expect(await page.evaluate(() => !!globalThis.exact?.ready)).toBe(true);
      await page.evaluate(() => {
        if (!document.fullscreenElement) return;
        const done = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
        return Promise.all([done, Promise.resolve().then(() => document.exitFullscreen()).catch(() => {})]);
      });
      await page.waitForFunction(s => {
        const t = document.querySelector('[data-testid="fs"]')?.textContent ?? '';
        return s ? t.endsWith(':window') : t === 'window';
      }, suffix);
      await page.close();
    }

    // Wasm waiting host (`document-glue.js`) wakes only for `fullscreen`: stays asleep on `<video>`,
    // wakes on root, and a width-only `activate=interaction` page stays asleep across 700 px.
    const docGlue = readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8');
    wasmServer = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const p = new URL(req.url).pathname;
      if (p === '/document-glue.js') return new Response(docGlue, { headers: { 'content-type': 'text/javascript' } });
      if (p === '/glue.js') return new Response('window.wasmWoke = true;', { headers: { 'content-type': 'text/javascript' } });
      if (p === '/navigation.js') return new Response('', { headers: { 'content-type': 'text/javascript' } });
      if (p === '/app.wasm') return new Response(new Uint8Array(), { headers: { 'content-type': 'application/wasm' } });
      if (p === '/width-only') return new Response('<!doctype html><div id="exact-root"><span>narrow</span></div><script type="application/vnd.exact.checkpoint" data-digest="0" data-activate="interaction" data-wasm="./app.wasm" data-wake="[[&quot;(width >= 700px)&quot;,false]]">{}</script><script type="module" src="./document-glue.js"></script>', { headers: { 'content-type': 'text/html' } });
      return new Response('<!doctype html><div id="exact-root"><span>window</span></div><script type="application/vnd.exact.checkpoint" data-digest="0" data-activate="interaction" data-wasm="./app.wasm" data-wake="[[&quot;fullscreen&quot;,false]]">{}</script><script type="module" src="./document-glue.js"></script>', { headers: { 'content-type': 'text/html' } });
    } });
    const widthPage = await browser.newPage({ viewport: { width: 600, height: 600 } });
    await widthPage.goto(`http://127.0.0.1:${wasmServer.port}/width-only`);
    await widthPage.waitForFunction(() => !!globalThis.exact?.documentPage);
    expect(await widthPage.evaluate(() => !!window.wasmWoke)).toBe(false);
    await widthPage.setViewportSize({ width: 800, height: 600 });
    await widthPage.waitForFunction(() => matchMedia('(width >= 700px)').matches);
    await widthPage.evaluate(() => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0))));
    expect(await widthPage.evaluate(() => !!window.wasmWoke)).toBe(false);
    await widthPage.close();
    const wpage = await browser.newPage();
    await wpage.goto(`http://127.0.0.1:${wasmServer.port}/`);
    await wpage.waitForFunction(() => !!globalThis.exact?.documentPage);
    expect(await wpage.evaluate(() => !!window.wasmWoke)).toBe(false);
    await wpage.evaluate(() => {
      const video = document.createElement('video');
      video.id = 'w-video';
      document.body.append(video);
      const add = (id, run) => {
        const b = document.createElement('button');
        b.id = id;
        b.onclick = () => {
          window.wFsChanged = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
          window.wFsReq = Promise.resolve(run()).then(() => 'ok', e => `err:${e?.name ?? e}`);
        };
        document.body.append(b);
      };
      add('w-btn-video', () => document.getElementById('w-video').requestFullscreen());
      add('w-btn-root', () => document.documentElement.requestFullscreen());
    });
    await wpage.locator('#w-btn-video').click();
    expect(await wpage.evaluate(() => window.wFsReq)).toBe('ok');
    await wpage.evaluate(() => window.wFsChanged);
    expect(await wpage.evaluate(() => !!window.wasmWoke)).toBe(false);
    await wpage.evaluate(() => {
      if (!document.fullscreenElement) return;
      const done = new Promise(r => document.addEventListener('fullscreenchange', r, { once: true }));
      return Promise.all([done, Promise.resolve().then(() => document.exitFullscreen()).catch(() => {})]);
    });
    await wpage.locator('#w-btn-root').click();
    expect(await wpage.evaluate(() => window.wFsReq)).toBe('ok');
    await wpage.evaluate(() => window.wFsChanged);
    await wpage.waitForFunction(() => window.wasmWoke === true);
    await wpage.close();
  } finally {
    await browser?.close();
    wasmServer?.stop(true);
    wfServer?.stop(true);
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180000);
