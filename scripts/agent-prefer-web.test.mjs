// Refused `prefer` commands leave Chromium (JS and wasm targets) and Playwright
// unchanged from both launch and already-preferred states, including after reload.
import { test, expect, beforeAll, afterAll } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from './agent.mjs';
import { chromium, suiteBrowser } from './agent-launch.mjs';
import { preferGroups } from './agent-prefer.mjs';
import { preferPlaywright } from './agent-playwright.mjs';
import { engineTests, need } from './coverage.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const engineTest = await engineTests(['firefox', 'webkit']);

const FIXTURE_FORMA = `forma fixture

axes
  density = cozy | compact | sparse
  tone = warm | cool

theme
  surface.page = light-dark(#ffffff, #111111)
    when density=compact: light-dark(#f0f0f0, #222222)
    when density=sparse: light-dark(#e0e0e0, #333333)
`;

const FIXTURE_CONTRACT = `shape Segment
  x: number
  y: number
  width: number
  height: number

shape Viewport
  prefersReducedMotion: bool
  prefersColorScheme: string
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
  displayMode: string
  gpuTier: string
  devicePosture: string
  horizontalViewportSegments: number
  verticalViewportSegments: number
  segments: Segment[]
  safeAreaTop: number
  safeAreaRight: number
  safeAreaBottom: number
  safeAreaLeft: number

shape Page
  onLine: bool
  presented: bool

component App
  resource vp = exactViewport() as shape Viewport
  resource pg = exactPage() as shape Page
  view
    column background-color="surface.page" testId="root"
      text \`\${vp.prefersReducedMotion}|\${vp.prefersColorScheme}|\${vp.pointer}|\${vp.hover}|\${vp.displayMode}|\${vp.gpuTier}|\${vp.devicePosture}|\${vp.horizontalViewportSegments}x\${vp.verticalViewportSegments}|\${vp.safeAreaTop},\${vp.safeAreaRight},\${vp.safeAreaBottom},\${vp.safeAreaLeft}\` testId="vp"
      text \`\${vp.anyPointer.join(",")}|\${vp.anyHover}\` testId="any"
      text \`\${vp.segments.map((s) => s.width).join(",")}\` testId="segw"
      text \`\${pg.onLine}|\${pg.presented}\` testId="pg"
      view width="1rem" height="1rem" testId="rem"
`;

const ROWS = [
  { name: 'prefers-reduced-motion', launch: { 'prefers-reduced-motion': 'reduce' }, pre: { 'prefers-reduced-motion': 'reduce' }, afterPre: { 'prefers-reduced-motion': 'no-preference' } },
  { name: 'prefers-color-scheme', launch: { 'prefers-color-scheme': 'dark' }, pre: { 'prefers-color-scheme': 'dark' }, afterPre: { 'prefers-color-scheme': 'light' } },
  { name: 'pointer+hover', launch: { pointer: 'coarse', hover: 'none' }, pre: { pointer: 'coarse', hover: 'none' }, afterPre: { pointer: 'fine', hover: 'hover' } },
  { name: 'display-mode', launch: { 'display-mode': 'fullscreen' }, pre: { 'display-mode': 'standalone' }, afterPre: { 'display-mode': 'fullscreen' } },
  { name: 'online', launch: { online: 'false' }, pre: { online: 'false' }, afterPre: { online: 'true' } },
  { name: 'root-font-size', launch: { 'root-font-size': '20' }, pre: { 'root-font-size': '24' }, afterPre: { 'root-font-size': '20' } },
  { name: 'presented', launch: { presented: 'false' }, pre: { presented: 'false' }, afterPre: { presented: 'true' } },
  { name: 'gpu-tier', launch: { 'gpu-tier': 'low' }, pre: { 'gpu-tier': 'mid' }, afterPre: { 'gpu-tier': 'low' } },
  { name: 'posture', launch: { posture: 'folded' }, pre: { posture: 'folded' }, afterPre: { posture: 'continuous' } },
  { name: 'segments+gap', launch: { segments: '2x1', gap: '40' }, pre: { segments: '1x2', gap: '20' }, afterPre: { segments: '2x1', gap: '40' } },
  { name: 'mode', launch: { mode: 'density=compact' }, pre: { mode: 'density=sparse' }, afterPre: { mode: 'density=compact' } },
  { name: 'safe-area', launch: { 'safe-area': '47 0 34 0' }, pre: { 'safe-area': '10 20 30 40' }, afterPre: { 'safe-area': '47 0 34 0' } },
];

const COLUMNS = [
  { name: 'display-scale mismatch', groups: { page: { 'display-scale': 2 } }, match: /display-scale 2/, malformed: false },
  { name: 'pointer none', groups: { media: { pointer: 'none' } }, match: /Chrome prefer cannot emulate pointer none/, malformed: false },
  { name: 'gap wider than viewport', groups: { fold: { cols: 2, rows: 1, gap: 500 } }, match: /gap is wider than the viewport/, malformed: false },
  { name: 'bold-text true', groups: { page: { 'bold-text': true } }, match: /bold-text: true is not a page fact/, malformed: false },
  { name: 'unknown mode pin', groups: { mode: { bogus: 'nope' } }, match: /prefer mode:.*bogus=nope/, malformed: false },
  { name: 'malformed posture', groups: { fold: { posture: 'sideways' } }, match: /posture: sideways is folded or continuous/, malformed: true },
  { name: 'negative gap on 1x1', groups: { fold: { cols: 1, rows: 1, gap: -5 } }, match: /gap -5 is not a length/, malformed: true },
  { name: 'late refusal with valid fold', groups: { fold: { cols: 2, rows: 1, gap: 40 } }, match: /injected late cross-product refusal/, malformed: false, lateRefusal: true },
];

const ALL_PRE = Object.assign({}, ...ROWS.map(r => r.pre));
const mergeGroups = (a, b) => ({
  media: { ...a.media, ...b.media }, page: { ...a.page, ...b.page }, fold: { ...a.fold, ...b.fold }, mode: { ...a.mode, ...b.mode },
});

const stripTags = ({ epoch, incarnation, clock, generation, ...rest }) => rest;

async function observe(session) {
  const preferEmpty = stripTags(await session.prefer({}));
  const dom = await session.carrier.evaluate(() => ({
    vp: document.querySelector('[data-testid="vp"]')?.textContent ?? '',
    segw: document.querySelector('[data-testid="segw"]')?.textContent ?? '',
    pg: document.querySelector('[data-testid="pg"]')?.textContent ?? '',
    rem: Math.round(document.querySelector('[data-testid="rem"]')?.getBoundingClientRect().width ?? 0),
    displayGlobal: globalThis.__exactDisplayMode ?? null,
    foldSub: globalThis.exact?.foldSubstitute ?? null,
  }));
  const pageState = stripTags(await session.carrier.ask({ op: 'prefer', page: {}, mode: {} }));
  const { env } = await session.layout();
  return {
    preferEmpty,
    dom,
    page: pageState.page,
    fold: pageState.fold,
    mode: pageState.mode,
    env: {
      posture: env['device-posture'], hSeg: env['horizontal-viewport-segments'], vSeg: env['vertical-viewport-segments'],
      segments: env['viewport-segments'], safeTop: env['safe-area-inset-top'], safeRight: env['safe-area-inset-right'],
      safeBottom: env['safe-area-inset-bottom'], safeLeft: env['safe-area-inset-left'],
    },
  };
}

let dir, appDir, jsDist, wasmDist;
beforeAll(() => {
  const hasChromium = !chromium().unavailable;
  const needJs = hasChromium || engineTest.firefox === test || engineTest.webkit === test;
  if (!needJs) return;
  dir = mkdtempSync(resolve(tmpdir(), 'exact-prefer-web-'));
  appDir = resolve(dir, 'app');
  mkdirSync(appDir, { recursive: true });
  writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ name: 'Prefer fixture', app: { id: 'com.example.preferfixture', name: 'Prefer fixture' }, host: { web: {} }, rust: false }));
  writeFileSync(resolve(appDir, 'app.ts'), "export const appId = 'com.example.preferfixture';\nexport const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
  writeFileSync(resolve(appDir, 'app.forma'), FIXTURE_FORMA);
  writeFileSync(resolve(appDir, 'app.contract'), FIXTURE_CONTRACT);
  jsDist = resolve(dir, 'js-dist');
  wasmDist = resolve(dir, 'wasm-dist');
  const build = (dist, extra) => {
    const r = spawnSync(process.execPath, ['host/web/build.mjs', ...extra], {
      cwd: ROOT, encoding: 'utf8', maxBuffer: 64 << 20,
      env: { ...process.env, EXACT_APP_DIR: appDir, EXACT_WEB_DIST: dist, ...(extra.includes('--wasm') ? { EXACT_WEB_LINK: 'all' } : {}) },
    });
    if (r.status !== 0) throw new Error(`build (${extra.join(' ') || 'js'}) failed:\n${r.stderr}\n${r.stdout}`);
  };
  build(jsDist, []);
  if (hasChromium) build(wasmDist, ['--wasm']);
}, 360_000);

afterAll(() => { if (dir) rmSync(dir, { recursive: true, force: true }); });

for (const target of ['js', 'wasm']) {
  need('chromium', chromium().unavailable)(`Chromium (${target}): cross product, reload persistence, and direct page checks`, async () => {
    const dist = target === 'js' ? jsDist : wasmDist;
    const session = await open({ host: 'web', app: appDir, webDist: dist });
    try {
      // 1. Direct page requests on each target: atomicity and reply tagging across page, fold, display-mode and mode.
      const tagShape = { generation: expect.any(Number), epoch: expect.any(Number), incarnation: expect.any(Number), clock: expect.any(Number) };
      const beforeDirect = await observe(session);
      const foldRefused = await session.carrier.evaluate(() => exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { posture: 'sideways' } }));
      expect(foldRefused).toMatchObject({ ...tagShape, malformed: true, error: expect.stringMatching(/posture: sideways is folded or continuous/) });
      expect((await observe(session)).page.online).toBe(true);
      expect(await observe(session)).toEqual(beforeDirect);

      const displayRefused = await session.carrier.evaluate(() => exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { posture: 'folded' }, media: { 'display-mode': 'kiosk' } }));
      expect(displayRefused).toMatchObject({ ...tagShape, malformed: true, error: expect.stringMatching(/kiosk is not a display mode/) });
      expect(await observe(session)).toEqual(beforeDirect);

      const modeRefused = await session.carrier.evaluate(() => exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { posture: 'folded' }, mode: { bogus: 'nope' } }));
      expect(modeRefused).toMatchObject({ ...tagShape, error: expect.stringMatching(/prefer mode:/) });
      expect(await observe(session)).toEqual(beforeDirect);

      const badModeRefused = await session.carrier.evaluate(() => exact.agentSettled({ op: 'prefer', mode: { 'a,b': '1' } }));
      expect(badModeRefused).toMatchObject({ ...tagShape, error: expect.stringMatching(/prefer mode:/) });
      if (target === 'wasm') expect(badModeRefused.malformed).toBe(true);

      // 2. Cross product from launch and from pre-preferred, with a reload check after each cell.
      const launchBaseline = await observe(session);
      for (const start of ['launch', 'pre-preferred']) {
        let reloadBaseline = launchBaseline;
        if (start === 'pre-preferred') {
          await session.prefer(ALL_PRE);
          await session.carrier.reset({ keep: true });
          reloadBaseline = await observe(session);
          await session.prefer(ALL_PRE);
        }
        const expectedBefore = await observe(session);
        for (const row of ROWS) {
          const rowGroups = preferGroups(start === 'launch' ? row.launch : row.afterPre);
          for (const col of COLUMNS) {
            const combined = mergeGroups(rowGroups, col.groups);
            if (col.name === 'pointer none') delete combined.media.hover;
            if (col.lateRefusal) {
              await session.carrier.evaluate(() => {
                const orig = exact.agentSettled;
                exact.agentSettled = async req => { exact.agentSettled = orig; return { error: 'injected late cross-product refusal' }; };
              });
            }
            const error = await session.carrier.prefer(combined.media, combined.page, combined.fold, combined.mode).then(() => null, e => e);
            expect(error, `${target} / ${start} / ${row.name} x ${col.name}`).toBeTruthy();
            expect(error.message, `${target} / ${start} / ${row.name} x ${col.name}`).toMatch(col.match);
            expect(error.malformed === true, `${target} / ${start} / ${row.name} x ${col.name}`).toBe(col.malformed);
            expect(await observe(session), `${target} / ${start} / ${row.name} x ${col.name}`).toEqual(expectedBefore);
            // Reload after every cell that reached CDP or a display-mode script (and once per row for upfront checks).
            await session.carrier.reset({ keep: true });
            expect(await observe(session), `${target} / ${start} / ${row.name} x ${col.name} after reload`).toEqual(reloadBaseline);
            if (start === 'pre-preferred') await session.prefer(ALL_PRE);
          }
        }
      }

      // 3. Upfront checks: bold-text, unknown mode pin, negative 1x1 gap, and malformed posture fire zero (pointer: coarse) change events in Chromium.
      await session.prefer({ posture: 'continuous', segments: '1x1', gap: '0' });
      await session.carrier.reset({ session: true });
      await session.carrier.evaluate(() => {
        globalThis.__coarseEvents = [];
        globalThis.__coarseQuery = matchMedia('(pointer: coarse)');
        globalThis.__coarseQuery.addEventListener('change', e => globalThis.__coarseEvents.push(e.matches));
      });
      const boldErr = await session.prefer({ pointer: 'coarse', 'bold-text': 'true' }).then(() => null, e => e);
      expect(boldErr?.message).toMatch(/bold-text: true is not a page fact/);
      expect(await session.carrier.evaluate(() => globalThis.__coarseEvents)).toEqual([]);
      const modeErr = await session.prefer({ pointer: 'coarse', mode: 'bogus=nope' }).then(() => null, e => e);
      expect(modeErr?.message).toMatch(/prefer mode:.*bogus=nope/);
      expect(await session.carrier.evaluate(() => globalThis.__coarseEvents)).toEqual([]);
      const negGapErr = await session.carrier.prefer({ pointer: 'coarse' }, {}, { cols: 1, rows: 1, gap: -5 }, {}).then(() => null, e => e);
      expect(negGapErr?.message).toMatch(/gap -5 is not a length/);
      expect(negGapErr?.malformed).toBe(true);
      expect(await session.carrier.evaluate(() => globalThis.__coarseEvents)).toEqual([]);
      const badPostureErr = await session.carrier.prefer({ pointer: 'coarse' }, {}, { posture: 'sideways' }, {}).then(() => null, e => e);
      expect(badPostureErr?.message).toMatch(/posture: sideways is folded or continuous/);
      expect(badPostureErr?.malformed).toBe(true);
      expect(await session.carrier.evaluate(() => globalThis.__coarseEvents)).toEqual([]);

      // 4. Fold emulations across reload: keep retains posture + segments; session clears Emulation.setDevicePostureOverride and displayFeature.
      await session.prefer({ posture: 'folded', segments: '2x1', gap: '40' });
      for (const resetOpts of [{ keep: true }, { session: true }]) {
        await session.carrier.reset(resetOpts);
        const beforeReloadRefusal = await observe(session);
        const postReset = resetOpts.keep ? 'folded' : 'continuous';
        expect(beforeReloadRefusal.env.posture).toBe(postReset);
        expect(beforeReloadRefusal.env.hSeg).toBe(resetOpts.keep ? 2 : 1);
        expect(beforeReloadRefusal.env.segments.length).toBe(resetOpts.keep ? 2 : 0);
        expect(await session.carrier.evaluate(`matchMedia('(device-posture: ${postReset})').matches`)).toBe(true);
        expect(await session.carrier.evaluate(`matchMedia('(horizontal-viewport-segments: 2)').matches`)).toBe(Boolean(resetOpts.keep));
        const opposite = postReset === 'folded' ? 'continuous' : 'folded';
        await session.carrier.evaluate(() => {
          const orig = exact.agentSettled;
          exact.agentSettled = async req => { exact.agentSettled = orig; return { error: 'late posture refusal' }; };
        });
        const err = await session.prefer({ posture: opposite }).then(() => null, e => e);
        expect(err?.message).toContain('late posture refusal');
        expect(await observe(session)).toEqual(beforeReloadRefusal);
        expect(await session.carrier.evaluate(`matchMedia('(device-posture: ${postReset})').matches`)).toBe(true);
      }
      await session.prefer({ posture: 'continuous' });

      // 5. Segments after tap resize: resize clears the single-divider override; post-emulation refusal leaves 1x1 intact (including 64x64).
      for (const [initGap, resizeTo, nextGap] of [['40', [800, 600], '20'], ['80', [64, 64], '10']]) {
        await session.prefer({ segments: '2x1', gap: initGap });
        await session.carrier.ask({ op: 'tap', resize: resizeTo });
        const beforeResized = await observe(session);
        expect(beforeResized.env.hSeg).toBe(1);
        expect(beforeResized.env.segments).toEqual([]);
        await session.carrier.evaluate(() => {
          const orig = exact.agentSettled;
          exact.agentSettled = async req => { exact.agentSettled = orig; return { error: 'late segments refusal' }; };
        });
        const err = await session.prefer({ segments: '1x2', gap: nextGap }).then(() => null, e => e);
        expect(err?.message).toContain('late segments refusal');
        expect(await observe(session)).toEqual(beforeResized);
      }
      await session.carrier.ask({ op: 'tap', resize: [420, 900] });

      // 6. Display-mode rollback restores live document and startup script independently, including across mid-prefer reload.
      for (const startMode of [null, 'standalone']) {
        await session.carrier.reset({ session: true });
        if (startMode) await session.prefer({ 'display-mode': startMode });
        const { identifier: reloadRefuser } = await session.carrier.call('Page.addScriptToEvaluateOnNewDocument', {
          source: `(() => {
            if (sessionStorage.getItem('__reloadedOnce') !== '1') return;
            let cur;
            Object.defineProperty(globalThis, 'exact', {
              configurable: true,
              get() { return cur; },
              set(v) {
                cur = v;
                if (v && typeof v === 'object') {
                  let fn = v.agentSettled;
                  const wrap = f => async req => {
                    if (req.op === 'prefer' && sessionStorage.getItem('__reloadedOnce') === '1') {
                      sessionStorage.setItem('__reloadedOnce', 'refused');
                      return { error: 'late post-reload refusal' };
                    }
                    return f(req);
                  };
                  Object.defineProperty(v, 'agentSettled', {
                    configurable: true,
                    get() { return fn; },
                    set(f) { fn = typeof f === 'function' ? wrap(f) : f; },
                  });
                  if (typeof fn === 'function') v.agentSettled = fn;
                }
              },
            });
          })();`,
        });
        try {
          await session.carrier.evaluate(() => {
            globalThis.__beforeReload = true;
            sessionStorage.removeItem('__reloadedOnce');
            addEventListener('resize', () => {
              if (!sessionStorage.getItem('__reloadedOnce')) {
                sessionStorage.setItem('__reloadedOnce', '1');
                location.reload();
              }
            });
          });
          // safe-area fires resize -> location.reload(); the valid fold/page request then fails during or after reload.
          const err = await session.carrier.prefer({ 'display-mode': 'fullscreen' }, { 'safe-area': '47 0 34 0', online: false }, { cols: 2, rows: 1, gap: 40 }, {}).then(() => null, e => e);
          expect(err).toBeTruthy();
        } finally {
          await session.carrier.call('Page.removeScriptToEvaluateOnNewDocument', { identifier: reloadRefuser });
        }
        const deadline = Date.now() + 30_000;
        let booted = null;
        while (booted == null) {
          if (Date.now() > deadline) throw new Error('reloaded page never booted');
          booted = await session.carrier.evaluate("!globalThis.__beforeReload ? (document.getElementById('exact-root')?.dataset.bootMs ?? null) : null").catch(() => null);
          if (booted == null) await Bun.sleep(15);
        }
        await session.carrier.evaluate('exact.ready');
        expect(['1', 'refused']).toContain(await session.carrier.evaluate(() => sessionStorage.getItem('__reloadedOnce')));
        expect(await session.carrier.evaluate(() => globalThis.__exactDisplayMode ?? null)).toBe(startMode);
        const afterReload = await session.prefer({});
        expect(afterReload.media['display-mode']).toBe(startMode ?? 'browser');
        const vpDisplay = await session.carrier.evaluate(() => document.querySelector('[data-testid="vp"]')?.textContent.split('|')[4]);
        expect(vpDisplay).toBe(startMode ?? 'browser');
      }

      // 7. Direct page standalone substitute (no startup script) stays intact on refused carrier display-mode fullscreen.
      await session.carrier.reset({ session: true });
      await session.carrier.ask({ op: 'prefer', media: { 'display-mode': 'standalone' } });
      expect(await session.carrier.evaluate(() => globalThis.__exactDisplayMode)).toBe('standalone');
      await session.carrier.evaluate(() => {
        const orig = exact.agentSettled;
        exact.agentSettled = async req => { exact.agentSettled = orig; return { error: 'late display-mode refusal' }; };
      });
      const dmErr = await session.prefer({ 'display-mode': 'fullscreen', online: 'false' }).then(() => null, e => e);
      expect(dmErr?.message).toContain('late display-mode refusal');
      expect(await session.carrier.evaluate(() => globalThis.__exactDisplayMode)).toBe('standalone');
      expect((await session.prefer({})).media['display-mode']).toBe('standalone');
      await session.carrier.reset({ keep: true });
      expect((await session.prefer({})).media['display-mode']).toBe('browser');

      // 8. CSS !important font-size priority and empty inline `--exact-host-font-size: !important` presence survive rollback in a real browser.
      await session.carrier.reset({ session: true });
      await session.carrier.evaluate(() => {
        const s = document.createElement('style');
        s.id = '__prio-test';
        s.textContent = ':root { font-size: 12px !important; --exact-host-font-size: 12px !important; }';
        document.head.append(s);
        document.documentElement.style.cssText = 'font-size: 24px !important; --exact-host-font-size: !important;';
      });
      if (target === 'wasm') {
        await session.carrier.evaluate(() => {
          globalThis.exact.gpu = { settled: async () => [], drainRecords() {}, beforeStyle() {}, afterStyle() {}, retier() { throw new Error('injected retier refusal'); } };
        });
        const r = await session.carrier.ask({ op: 'prefer', page: { 'root-font-size': 20, 'gpu-tier': 'low' } });
        expect(r.error).toContain('injected retier refusal');
        await session.carrier.evaluate(() => { delete globalThis.exact.gpu; });
      } else {
        // On JS: (a) narrow a 420px iframe to 100px during root-font-size's resize (while also writing an unrelated
        // inline style and unnamed mode axis) so the fold apply throws and rolls back without clobbering either;
        // (b) widen a 100px iframe to 420px during root-font-size's resize or an online: false commit so segments
        // 2x1 gap 200 succeeds with two 110px segments; (c) syntax errors still refuse upfront before commits/resizes;
        // (d) narrowing a 420px iframe to 100px during an online: false commit refuses and rolls back online.
        const iframeResult = await session.carrier.evaluate(async () => {
          const bootIframe = async width => {
            const frame = document.createElement('iframe');
            frame.style.cssText = `position:fixed;left:0;top:0;width:${width}px;height:300px;border:0;`;
            frame.src = location.href;
            document.body.append(frame);
            const deadline = Date.now() + 30_000;
            while (frame.contentDocument?.getElementById('exact-root')?.dataset.bootMs == null) {
              if (Date.now() > deadline) throw new Error('iframe never booted');
              await new Promise(r => setTimeout(r, 15));
            }
            await frame.contentWindow.exact.ready;
            return frame;
          };
          const f1 = await bootIframe(420), w1 = f1.contentWindow;
          const st = w1.document.createElement('style');
          st.textContent = ':root { font-size: 12px !important; --exact-host-font-size: 12px !important; }';
          w1.document.head.append(st);
          w1.document.documentElement.style.cssText = 'font-size: 24px !important; --exact-host-font-size: !important;';
          w1.addEventListener('resize', () => {
            f1.style.width = '100px';
            w1.document.documentElement.style.colorScheme = 'dark';
            w1.exact.modes.set([['tone', 'cool']]);
          }, { once: true });
          const narrowReply = await w1.exact.agentSettled({ op: 'prefer', page: { online: false, 'root-font-size': 20 }, fold: { cols: 2, rows: 1, gap: 200 }, mode: { density: 'compact' } });
          const afterNarrow = await w1.exact.agentSettled({ op: 'prefer', page: {}, mode: {} });
          const narrow = {
            reply: narrowReply,
            online: afterNarrow.page.online,
            rootFont: afterNarrow.page['root-font-size'],
            mode: afterNarrow.mode,
            colorScheme: w1.document.documentElement.style.getPropertyValue('color-scheme'),
            inlineVal: w1.document.documentElement.style.getPropertyValue('font-size'),
            inlinePrio: w1.document.documentElement.style.getPropertyPriority('font-size'),
            hostPresent: Array.from(w1.document.documentElement.style).includes('--exact-host-font-size'),
            hostVal: w1.document.documentElement.style.getPropertyValue('--exact-host-font-size'),
            hostPrio: w1.document.documentElement.style.getPropertyPriority('--exact-host-font-size'),
            computed: w1.getComputedStyle(w1.document.documentElement).fontSize,
            computedHost: w1.getComputedStyle(w1.document.documentElement).getPropertyValue('--exact-host-font-size'),
          };
          f1.remove();

          const f2 = await bootIframe(100), w2 = f2.contentWindow;
          let resizeCount = 0;
          w2.addEventListener('resize', () => { resizeCount++; f2.style.width = '420px'; });
          const syntaxReply = await w2.exact.agentSettled({ op: 'prefer', page: { 'root-font-size': 20 }, fold: { cols: 2, rows: 1, gap: -5 } });
          const syntaxResizes = resizeCount;
          const widenReply = await w2.exact.agentSettled({ op: 'prefer', page: { 'root-font-size': 20 }, fold: { cols: 2, rows: 1, gap: 200 } });
          f2.remove();

          const f3 = await bootIframe(100), w3 = f3.contentWindow;
          let commitCount = 0;
          w3.exact.After.push(() => {
            commitCount++;
            if (w3.document.querySelector('[data-testid="pg"]')?.textContent?.startsWith('false|')) f3.style.width = '420px';
          });
          const onlineSyntaxReply = await w3.exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { cols: 2, rows: 1, gap: -5 } });
          const onlineSyntaxCommits = commitCount;
          const onlineWidenReply = await w3.exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { cols: 2, rows: 1, gap: 200 } });
          f3.remove();

          const f4 = await bootIframe(420), w4 = f4.contentWindow;
          let narrowedOnce = false;
          w4.exact.After.push(() => {
            if (!narrowedOnce && w4.document.querySelector('[data-testid="pg"]')?.textContent?.startsWith('false|')) {
              narrowedOnce = true;
              f4.style.width = '100px';
            }
          });
          const onlineNarrowReply = await w4.exact.agentSettled({ op: 'prefer', page: { online: false }, fold: { cols: 2, rows: 1, gap: 200 } });
          const afterOnlineNarrow = await w4.exact.agentSettled({ op: 'prefer', page: {} });
          f4.remove();
          return { narrow, syntaxReply, syntaxResizes, widenReply, onlineSyntaxReply, onlineSyntaxCommits, onlineWidenReply, onlineNarrowReply, afterOnlineNarrow };
        });
        expect(iframeResult.narrow.reply.error).toMatch(/gap 200: the gap is wider than the viewport/);
        expect(iframeResult.narrow.online).toBe(true);
        expect(iframeResult.narrow.rootFont).toBe(16);
        expect(iframeResult.narrow.mode).toEqual({ density: 'cozy', tone: 'cool' });
        expect(iframeResult.narrow.colorScheme).toBe('dark');
        expect(iframeResult.narrow.inlineVal).toBe('24px');
        expect(iframeResult.narrow.inlinePrio).toBe('important');
        expect(iframeResult.narrow.hostPresent).toBe(true);
        expect(iframeResult.narrow.hostVal).toBe('');
        expect(iframeResult.narrow.hostPrio).toBe('important');
        expect(iframeResult.narrow.computed).toBe('24px');
        expect(iframeResult.narrow.computedHost).toBe('');
        expect(iframeResult.syntaxReply.error).toMatch(/gap -5 is not a length/);
        expect(iframeResult.syntaxResizes).toBe(0);
        expect(iframeResult.widenReply.error).toBeUndefined();
        expect(iframeResult.widenReply.fold['viewport-segments']).toEqual([[0, 0, 110, 300], [310, 0, 110, 300]]);
        expect(iframeResult.onlineSyntaxReply.error).toMatch(/gap -5 is not a length/);
        expect(iframeResult.onlineSyntaxCommits).toBe(0);
        expect(iframeResult.onlineWidenReply.error).toBeUndefined();
        expect(iframeResult.onlineWidenReply.fold['viewport-segments']).toEqual([[0, 0, 110, 300], [310, 0, 110, 300]]);
        expect(iframeResult.onlineNarrowReply.error).toMatch(/gap 200: the gap is wider than the viewport/);
        expect(iframeResult.afterOnlineNarrow.page.online).toBe(true);
      }
      if (target === 'wasm') {
        const fontAfter = await session.carrier.evaluate(() => ({
          val: document.documentElement.style.getPropertyValue('font-size'),
          prio: document.documentElement.style.getPropertyPriority('font-size'),
          hostPresent: Array.from(document.documentElement.style).includes('--exact-host-font-size'),
          hostVal: document.documentElement.style.getPropertyValue('--exact-host-font-size'),
          hostPrio: document.documentElement.style.getPropertyPriority('--exact-host-font-size'),
          computed: getComputedStyle(document.documentElement).fontSize,
          computedHost: getComputedStyle(document.documentElement).getPropertyValue('--exact-host-font-size'),
        }));
        expect(fontAfter).toEqual({ val: '24px', prio: 'important', hostPresent: true, hostVal: '', hostPrio: 'important', computed: '24px', computedHost: '' });
      }
      await session.carrier.evaluate(() => {
        document.getElementById('__prio-test')?.remove();
        document.documentElement.style.removeProperty('font-size');
        document.documentElement.style.removeProperty('--exact-host-font-size');
      });

      // 8b. Plain `font` shorthand, unsplit `font: var(...) !important`, and pre-split `font: var(...) !important`
      // all preserve sibling longhands written before or during apply and keep computed font-size intact after rollback.
      await session.carrier.reset({ session: true });
      const fontCases = await session.carrier.evaluate(`(${async wasm => {
        const root = document.documentElement, st = root.style;
        const runCase = async (setup, during) => {
          root.removeAttribute('style');
          setup(root, st);
          const page = { 'root-font-size': 20, ...(wasm ? { 'gpu-tier': 'low' } : { 'visibility-state': 'hidden' }) };
          let ran = false;
          const hook = () => { if (!ran) { ran = true; during?.(st); } };
          if (wasm) globalThis.exact.gpu = { settled: async () => [], drainRecords() {}, beforeStyle() {}, afterStyle() {}, retier(tier) { if (tier === 'low') { hook(); throw new Error('injected refusal'); } } };
          else {
            addEventListener('resize', hook, { once: true });
            const own = exact.foreground; exact.foreground = () => { exact.foreground = own; throw new Error('injected refusal'); };
          }
          const reply = await exact.agentSettled({ op: 'prefer', page });
          if (wasm) delete globalThis.exact.gpu;
          const cs = getComputedStyle(root);
          return {
            error: reply.error,
            font: st.getPropertyValue('font'),
            fontPrio: st.getPropertyPriority('font'),
            hostPresent: Array.from(st).includes('--exact-host-font-size'),
            colorScheme: st.getPropertyValue('color-scheme'),
            computedSize: cs.fontSize,
            computedWeight: cs.fontWeight,
            computedFamily: cs.fontFamily,
          };
        };
        const plain = await runCase(
          (_el, s) => { s.cssText = 'font: 24px serif;'; },
          s => { s.fontWeight = 'bold'; s.colorScheme = 'dark'; },
        );
        const rule = document.createElement('style');
        rule.textContent = ':root { font-size: 12px !important; }';
        document.head.append(rule);
        const varUnsplit = await runCase(
          (_el, s) => { s.cssText = '--app-font: 24px serif; font: var(--app-font) !important;'; },
          s => { s.colorScheme = 'dark'; },
        );
        const varWithWeight = await runCase(
          (_el, s) => { s.cssText = '--app-font: 24px serif; font: var(--app-font) !important;'; },
          s => { s.fontWeight = 'bold'; s.colorScheme = 'dark'; },
        );
        st.setProperty('--app-font', '30px serif');
        const varDynamicSize = getComputedStyle(root).fontSize;
        const splitAttr = await runCase(
          el => { el.setAttribute('style', '--app-font: 24px serif; font: var(--app-font) !important; font-weight: bold !important;'); },
          s => { s.colorScheme = 'dark'; },
        );
        st.setProperty('--app-font', '30px serif');
        const splitAttrDynamicSize = getComputedStyle(root).fontSize;
        const splitCssom = await runCase(
          (_el, s) => { s.cssText = '--app-font: 24px serif; font: var(--app-font) !important;'; s.fontWeight = 'bold'; },
          s => { s.colorScheme = 'dark'; },
        );
        st.setProperty('--app-font', '30px serif');
        const splitCssomDynamicSize = getComputedStyle(root).fontSize;
        rule.remove();
        let splitCssomNormalDuringSize = null;
        const splitCssomNormal = await runCase(
          (_el, s) => { s.cssText = '--app-font: 24px serif; font: var(--app-font);'; s.fontWeight = 'bold'; },
          s => { splitCssomNormalDuringSize = getComputedStyle(root).fontSize; s.colorScheme = 'dark'; },
        );
        st.setProperty('--app-font', '30px serif');
        const splitCssomNormalDynamicSize = getComputedStyle(root).fontSize;
        root.removeAttribute('style');
        return { plain, varUnsplit, varWithWeight, varDynamicSize, splitAttr, splitAttrDynamicSize, splitCssom, splitCssomDynamicSize, splitCssomNormal, splitCssomNormalDuringSize, splitCssomNormalDynamicSize };
      }})(${target === 'wasm'})`);
      expect(fontCases.plain).toMatchObject({ error: expect.stringContaining('injected refusal'), computedSize: '24px', computedWeight: '700', computedFamily: 'serif', colorScheme: 'dark', hostPresent: false });
      expect(fontCases.varUnsplit).toEqual({
        error: expect.stringContaining('injected refusal'),
        font: 'var(--app-font)',
        fontPrio: 'important',
        hostPresent: false,
        colorScheme: 'dark',
        computedSize: '24px',
        computedWeight: '400',
        computedFamily: 'serif',
      });
      expect(fontCases.varWithWeight).toMatchObject({ error: expect.stringContaining('injected refusal'), computedSize: '24px', computedWeight: '700', computedFamily: 'serif', colorScheme: 'dark', hostPresent: false });
      expect(fontCases.varDynamicSize).toBe('30px');
      expect(fontCases.splitAttr).toMatchObject({ error: expect.stringContaining('injected refusal'), computedSize: '24px', computedWeight: '700', computedFamily: 'serif', colorScheme: 'dark', hostPresent: false });
      expect(fontCases.splitAttrDynamicSize).toBe('30px');
      expect(fontCases.splitCssom).toMatchObject({ error: expect.stringContaining('injected refusal'), computedSize: '24px', computedWeight: '700', computedFamily: 'serif', colorScheme: 'dark', hostPresent: false });
      expect(fontCases.splitCssomDynamicSize).toBe('30px');
      expect(fontCases.splitCssomNormalDuringSize).toBe('20px');
      expect(fontCases.splitCssomNormal).toMatchObject({ error: expect.stringContaining('injected refusal'), computedSize: '24px', computedWeight: '700', computedFamily: 'serif', colorScheme: 'dark', hostPresent: false });
      expect(fontCases.splitCssomNormalDynamicSize).toBe('30px');

      // 9. Chromium rollback finishes disabling touch even when an intermediate safe-area frame wait throws under touch.
      await session.carrier.reset({ session: true });
      await session.carrier.evaluate(() => {
        globalThis.__origRaf = globalThis.requestAnimationFrame;
        globalThis.requestAnimationFrame = cb => {
          if (matchMedia('(pointer: coarse)').matches) throw new Error('raf blocked under coarse pointer');
          return globalThis.__origRaf(cb);
        };
      });
      const touchErr = await session.prefer({ 'safe-area': '47 0 34 0', pointer: 'coarse' }).then(() => null, e => e);
      await session.carrier.evaluate(() => { globalThis.requestAnimationFrame = globalThis.__origRaf; delete globalThis.__origRaf; });
      expect(touchErr?.message).toContain('raf blocked under coarse pointer');
      expect(touchErr?.message).toContain('rollback failed:');
      const afterTouchRollback = await observe(session);
      expect(afterTouchRollback.preferEmpty.media.pointer).toBe('fine');
      expect(afterTouchRollback.preferEmpty.media.hover).toBe('hover');
      expect(afterTouchRollback.env.safeTop).toBe(0);
      expect(afterTouchRollback.env.safeBottom).toBe(0);

      // 10. The session tags a carrier's `prefer` reply, as on main: its clock follows the page's, and the tags come last.
      await session.carrier.reset({ session: true });
      await session.op({ op: 'clock', to: 5000 });
      await session.prefer({ online: 'false' });
      expect((await session.clock('+10')).clock).toBe(5010);
      expect(Object.keys(await session.prefer({ 'safe-area': '47 0 34 0' })).slice(0, 3)).toEqual(['media', 'page', 'generation']);

      // 11. On JS target with exact.writeIn + exact.wasm (2D canvas / GPU surface, no readOut), mode pre-check still fires zero touch events.
      if (target === 'js') {
        await session.carrier.reset({ session: true });
        await session.carrier.evaluate(() => {
          globalThis.exact.writeIn = () => 0;
          globalThis.exact.wasm = {};
          globalThis.__coarseEvents = [];
          globalThis.__coarseQuery = matchMedia('(pointer: coarse)');
          globalThis.__coarseQuery.addEventListener('change', e => globalThis.__coarseEvents.push(e.matches));
        });
        const canvasModeErr = await session.prefer({ pointer: 'coarse', mode: 'bogus=nope' }).then(() => null, e => e);
        expect(canvasModeErr?.message).toMatch(/prefer mode:.*bogus=nope/);
        expect(await session.carrier.evaluate(() => globalThis.__coarseEvents)).toEqual([]);
      }

      // 12. Reply decoration/tagging runs once inside the page transaction, and mode rollback touches only named axes.
      await session.carrier.reset({ session: true });
      if (target === 'wasm') {
        const wasmTx = await session.carrier.evaluate(async () => {
          let calls = 0, throwAt = 2, refuse = null, setTone = false, throwRetier = false;
          globalThis.exact.gpu = {
            settled: async () => [], drainRecords() {}, beforeStyle() {}, afterStyle() {},
            retier() {
              if (setTone) { setTone = false; exact.wasm.exact_set_mode(exact.writeIn('tone=cool')); }
              if (throwRetier) { throwRetier = false; throw new Error('retier before mode'); }
            },
            decorate(_req, reply) {
              calls++;
              if (calls === throwAt) throw new Error(`decorate threw at #${calls}`);
              return refuse ?? reply;
            },
          };
          // Throwing on a hypothetical 2nd decorate call does not trigger because decorate runs once.
          const onceReply = await exact.agentSettled({ op: 'prefer', page: { online: false } });
          const onceCalls = calls;
          calls = 0; throwAt = 0;
          await exact.agentSettled({ op: 'prefer', page: { online: true } });

          // Throwing on the 1st decorate call rolls back online=false and resolves to { error }.
          calls = 0; throwAt = 1;
          const failDecorate = await exact.agentSettled({ op: 'prefer', page: { online: false } });
          const failDecorateCalls = calls;
          calls = 0; throwAt = 0;
          const afterFailDecorate = await exact.agentSettled({ op: 'prefer', page: {} });

          // Mode rollback only restores named axes: retier sets tone=cool, density=compact runs, decorate refuses -> density=cozy, tone=cool.
          setTone = true; refuse = { error: 'gpu refused after mode' };
          const modeAfterReply = await exact.agentSettled({ op: 'prefer', page: { 'gpu-tier': 'low' }, mode: { density: 'compact' } });
          refuse = null;
          const afterModeAfter = await exact.agentSettled({ op: 'prefer', mode: {} });

          // Reset tone=warm; retier sets tone=cool and throws BEFORE mode setter runs -> tone stays cool, density stays cozy.
          await exact.agentSettled({ op: 'prefer', mode: { tone: 'warm' } });
          setTone = true; throwRetier = true;
          const modeBeforeReply = await exact.agentSettled({ op: 'prefer', page: { 'gpu-tier': 'low' }, mode: { density: 'compact' } });
          const afterModeBefore = await exact.agentSettled({ op: 'prefer', mode: {} });

          // agentNow does not read gpu.decorate a second time after a handled prefer reply.
          let decorateReads = 0;
          globalThis.exact.gpu = {
            settled: async () => [], drainRecords() {}, beforeStyle() {}, afterStyle() {},
            get decorate() {
              decorateReads++;
              if (decorateReads > 1) throw new Error('decorate read twice in agentNow');
              return (_req, reply) => reply;
            },
          };
          const getterReply = await exact.agentSettled({ op: 'prefer', page: { online: false } });
          const getterReads = decorateReads;
          delete globalThis.exact.gpu;
          await exact.agentSettled({ op: 'prefer', page: { online: true } });
          return { onceReply, onceCalls, failDecorate, failDecorateCalls, onlineAfterFail: afterFailDecorate.page.online, modeAfterReply, modeAfter: afterModeAfter.mode, modeBeforeReply, modeBefore: afterModeBefore.mode, getterReply, getterReads };
        });
        expect(wasmTx.onceReply.error).toBeUndefined();
        expect(wasmTx.onceReply.page.online).toBe(false);
        expect(wasmTx.onceCalls).toBe(1);
        expect(wasmTx.failDecorate.error).toContain('decorate threw at #1');
        expect(wasmTx.failDecorateCalls).toBe(1);
        expect(wasmTx.onlineAfterFail).toBe(true);
        expect(wasmTx.modeAfterReply.error).toBe('gpu refused after mode');
        expect(wasmTx.modeAfter).toEqual({ density: 'cozy', tone: 'cool' });
        expect(wasmTx.modeBeforeReply.error).toContain('retier before mode');
        expect(wasmTx.modeBefore).toEqual({ density: 'cozy', tone: 'cool' });
        expect(wasmTx.getterReply.error).toBeUndefined();
        expect(wasmTx.getterReply.page.online).toBe(false);
        expect(wasmTx.getterReads).toBe(1);
      } else {
        const jsTx = await session.carrier.evaluate(async () => {
          const origDesc = Object.getOwnPropertyDescriptor(exact.clock, 'generation');
          let genReads = 0;
          addEventListener('resize', () => { exact.modes.set([['tone', 'cool']]); }, { once: true });
          Object.defineProperty(exact.clock, 'generation', {
            configurable: true,
            get() { genReads++; throw new Error('generation read failed'); },
          });
          let reply;
          try {
            reply = await exact.agentSettled({ op: 'prefer', page: { online: false, 'root-font-size': 20 }, mode: { density: 'compact' } });
          } finally {
            Object.defineProperty(exact.clock, 'generation', origDesc);
          }
          const after = await exact.agentSettled({ op: 'prefer', page: {}, mode: {} });

          // Clearing a fold substitute restores the previous substitute if reading the browser's viewport throws.
          await exact.agentSettled({ op: 'prefer', fold: { cols: 2, rows: 1, gap: 40 } });
          const installedSub = structuredClone(exact.foldSubstitute);
          const origViewport = Object.getOwnPropertyDescriptor(window, 'viewport');
          let threwOnce = false;
          Object.defineProperty(window, 'viewport', {
            configurable: true,
            get() {
              if (!threwOnce) { threwOnce = true; throw new Error('viewport read failed'); }
              return origViewport?.get ? origViewport.get.call(this) : origViewport?.value;
            },
          });
          let clearReply;
          try {
            clearReply = await exact.agentSettled({ op: 'prefer', fold: {} });
          } finally {
            if (origViewport) Object.defineProperty(window, 'viewport', origViewport);
            else delete window.viewport;
          }
          const subAfterClearFail = structuredClone(exact.foldSubstitute);
          const foldAfterClearFail = (await exact.agentSettled({ op: 'prefer', page: {} })).fold;
          await exact.agentSettled({ op: 'prefer', fold: {} });
          return { reply, genReads, online: after.page.online, rootFont: after.page['root-font-size'], mode: after.mode, installedSub, clearReply, subAfterClearFail, foldAfterClearFail };
        });
        expect(jsTx.reply.error).toBe('generation read failed');
        expect(jsTx.genReads).toBe(1);
        expect(jsTx.online).toBe(true);
        expect(jsTx.rootFont).toBe(16);
        expect(jsTx.mode).toEqual({ density: 'cozy', tone: 'cool' });
        expect(jsTx.clearReply.error).toContain('viewport read failed');
        expect(jsTx.subAfterClearFail).toEqual(jsTx.installedSub);
        expect(jsTx.foldAfterClearFail['horizontal-viewport-segments']).toBe(2);
      }

      // 13. Same-count gap-only CDP fold rollback dispatches exact-fold so live exactViewport().segments and DOM return to 190px.
      await session.carrier.reset({ session: true });
      await session.prefer({ segments: '2x1', gap: '40' });
      const beforeGap = await observe(session);
      expect(beforeGap.dom.segw).toBe('190,190');
      if (target === 'wasm') {
        await session.carrier.evaluate(() => {
          globalThis.exact.gpu = { settled: async () => [], drainRecords() {}, beforeStyle() {}, afterStyle() {}, retier(tier) { if (tier === 'low') throw new Error('retier after fold commit'); } };
        });
      } else {
        await session.carrier.evaluate(() => {
          const orig = exact.modes.set;
          exact.modes.set = pins => { exact.modes.set = orig; throw new Error('mode after fold commit'); };
        });
      }
      const gapErr = await session.prefer(
        target === 'wasm' ? { segments: '2x1', gap: '100', 'gpu-tier': 'low' } : { segments: '2x1', gap: '100', mode: 'density=compact' },
      ).then(() => null, e => e);
      if (target === 'wasm') await session.carrier.evaluate(() => { delete globalThis.exact.gpu; });
      expect(gapErr?.message).toMatch(/after fold commit/);
      expect(await observe(session)).toEqual(beforeGap);
      expect((await session.carrier.evaluate(() => document.querySelector('[data-testid="segw"]')?.textContent))).toBe('190,190');
      await session.prefer({ segments: '1x1', gap: '0' });

      // `prefer any-pointer` and `prefer any-hover` (LLP 1069.000 D6): substitute, survive reload,
      // clear when primary changes alone, refuse inconsistent pairs, roll back on late refusal, and clear on session reset.
      const readAny = () => session.carrier.evaluate(() => document.querySelector('[data-testid="any"]')?.textContent);
      expect(await readAny()).toBe('fine|hover');
      const rHybrid = await session.prefer({ 'any-pointer': 'fine coarse' });
      expect([rHybrid.media['any-pointer'], rHybrid.media['any-hover'], await readAny()]).toEqual(['coarse fine', 'hover', 'coarse,fine|hover']);
      await session.carrier.reset({ keep: true });
      expect(await readAny()).toBe('coarse,fine|hover');

      // Conflict with primary pointer or hover refuses without changing the live page.
      await expect(session.prefer({ 'any-pointer': 'coarse' })).rejects.toThrow('primary pointer (fine)');
      await expect(session.prefer({ 'any-hover': 'none' })).rejects.toThrow('primary input hovers');
      expect(await readAny()).toBe('coarse,fine|hover');

      // Changing primary pointer + hover without naming any-pointer / any-hover resets both overrides.
      const rTouch = await session.prefer({ pointer: 'coarse', hover: 'none' });
      expect([rTouch.media['any-pointer'], rTouch.media['any-hover'], await readAny()]).toEqual(['coarse', 'none', 'coarse|none']);

      // Coarse primary with secondary fine + hover, then late refusal rollback preserves it across reload.
      const rMixed = await session.prefer({ 'any-pointer': 'coarse fine', 'any-hover': 'hover' });
      expect([rMixed.media['any-pointer'], rMixed.media['any-hover'], await readAny()]).toEqual(['coarse fine', 'hover', 'coarse,fine|hover']);
      await expect(session.prefer({ pointer: 'fine', hover: 'hover', 'any-pointer': 'fine', mode: 'bogus=nope' })).rejects.toThrow(/prefer mode:/);
      expect(await readAny()).toBe('coarse,fine|hover');
      await session.carrier.reset({ keep: true });
      expect(await readAny()).toBe('coarse,fine|hover');

      // Session reset clears anyInput and touch emulation back to desktop defaults.
      await session.carrier.reset({ session: true });
      expect(await readAny()).toBe('fine|hover');

      // Post-apply tag read failure rolls back both page state (via rollback: true) and browser emulations.
      const beforeTagFail = await observe(session);
      await session.carrier.evaluate(() => {
        const orig = exact.agentSettled;
        exact.agentSettled = async req => {
          if (req.op === 'tags') { exact.agentSettled = orig; return { error: 'injected post-prefer tags failure' }; }
          return orig(req);
        };
      });
      const tagErr = await session.prefer({ 'prefers-color-scheme': 'dark', pointer: 'coarse', hover: 'none', online: 'false', 'root-font-size': '22', mode: 'density=compact' }).then(() => null, e => e);
      expect(tagErr?.message).toContain('injected post-prefer tags failure');
      expect(tagErr?.message).not.toContain('prefer applied');
      expect(await observe(session)).toEqual(beforeTagFail);
    } finally { await session.close(); }
  }, 240_000);
}

need('chromium', chromium().unavailable)('Playwright prefer checks bold-text and mode upfront and rolls back real emulateMedia on late refusal', async () => {
  const session = await open({ host: 'web', app: appDir, webDist: jsDist });
  const browser = await suiteBrowser('chromium');
  const page = await browser.newPage();
  try {
    await page.goto(`http://127.0.0.1:${session.carrier.port}/?agent=1`);
    await page.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function');
    await page.evaluate(() => exact.ready);
    const frame = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))));
    let failAsk = null;
    const ask = req => failAsk ? Promise.resolve({ error: failAsk }) : page.evaluate(r => exact.agentSettled(r), req);
    const emulated = { 'prefers-color-scheme': 'light', 'prefers-reduced-motion': 'no-preference', 'prefers-contrast': 'no-preference' };
    let emulateCalls = 0;
    const origEmulate = page.emulateMedia.bind(page);
    page.emulateMedia = (opts) => { emulateCalls++; return origEmulate(opts); };
    const prefer = (media, pageFacts, fold = {}, mode = {}) => preferPlaywright({ name: 'firefox', emulated, page, frame, ask, media, pageFacts, mode });
    await origEmulate({ colorScheme: 'light', reducedMotion: 'no-preference', contrast: 'no-preference' });
    await frame();
    for (const [startScheme, nextScheme] of [['light', 'dark'], ['dark', 'light']]) {
      if (startScheme === 'dark') {
        await prefer({ 'prefers-color-scheme': 'dark' }, {}, {}, {});
      }
      await page.evaluate(() => {
        globalThis.__schemeEvents = [];
        globalThis.__schemeQuery = matchMedia('(prefers-color-scheme: dark)');
        globalThis.__schemeQuery.addEventListener('change', e => globalThis.__schemeEvents.push(e.matches));
      });
      emulateCalls = 0;
      const boldErr = await prefer({ 'prefers-color-scheme': nextScheme }, { 'bold-text': true }, {}, {}).then(() => null, e => e);
      expect(boldErr?.message).toContain('bold-text: true is not a page fact');
      expect(emulateCalls).toBe(0);
      const modeErr = await prefer({ 'prefers-color-scheme': nextScheme }, {}, {}, { bogus: 'nope' }).then(() => null, e => e);
      expect(modeErr?.message).toContain('bogus=nope');
      expect(emulateCalls).toBe(0);
      expect(await page.evaluate(() => globalThis.__schemeEvents)).toEqual([]);
      // Late ask failure exercises real page.emulateMedia rollback.
      failAsk = 'late playwright page refusal';
      const lateErr = await prefer({ 'prefers-color-scheme': nextScheme }, { online: false }, {}, {}).then(() => null, e => e);
      failAsk = null;
      expect(lateErr?.message).toContain('late playwright page refusal');
      expect(emulateCalls).toBe(2);
      expect(emulated['prefers-color-scheme']).toBe(startScheme);
      expect(await page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches)).toBe(startScheme === 'dark');
      expect(await page.evaluate(() => document.querySelector('[data-testid="vp"]')?.textContent.split('|')[1])).toBe(startScheme);
    }
  } finally { await browser.close(); await session.close(); }
}, 60_000);

for (const engine of ['firefox', 'webkit']) {
  engineTest[engine](`Playwright (${engine}): bold-text true after a media fact leaves media unchanged`, async () => {
    const session = await open({ host: 'web', browser: engine, app: appDir, webDist: jsDist });
    try {
      for (const [startScheme, nextScheme] of [['light', 'dark'], ['dark', 'light']]) {
        if (startScheme === 'dark') await session.prefer({ 'prefers-color-scheme': 'dark' });
        const before = await observe(session);
        const err = await session.prefer({ 'prefers-color-scheme': nextScheme, 'bold-text': 'true' }).then(() => null, e => e);
        expect(err?.message).toContain('bold-text: true is not a page fact');
        expect(await observe(session)).toEqual(before);
      }
    } finally { await session.close(); }
  }, 60_000);
}
