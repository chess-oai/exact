// #3851: `data-exact-hidden` marks `display: none` on both web targets (static, dynamic, and SSR/adoption)
// so index.html and neutral.css never test `style` inside `:has()`, eliminating inline-style `:has()`
// subtree invalidations and removing leading-symbol separator indents when the symbol is hidden.
import { beforeAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { drivable, engineTests, need } from '../../../scripts/coverage.mjs';
import { EXE } from '../../../scripts/paths.mjs';
import { renderedPages, warmRustRenderer } from '../../web-js/rendered-pages.mjs';
import { withLook } from '../look.mjs';
import { serveStatic } from '../serve.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

const ROOT = resolve(import.meta.dir, '../../..');
const engineTest = await engineTests(['chromium', 'webkit']);
const wasmDist = resolve(process.env.EXACT_WEB_DIST ?? resolve(ROOT, 'host/web/dist'));
const hasWasmAll = () => existsSync(resolve(wasmDist, 'app.wasm'))
  && existsSync(resolve(wasmDist, 'bake.json'))
  && JSON.parse(readFileSync(resolve(wasmDist, 'bake.json'), 'utf8')).binary?.configuration?.flags?.EXACT_WEB_LINK === 'all';
const wasmCheck = process.env.EXACT_GLUE_FAST === '1'
  ? null
  : need('fixture', hasWasmAll() ? null : 'build Caltrain with EXACT_WEB_LINK=all bun host/web/build.mjs caltrain-web --wasm');

beforeAll(warmRustRenderer, 1_800_000);

const LIVE_SOURCE = `component App
  state sym = "none"
  state tail1 = "none"
  state tail2 = "flex"
  state tabs = "none"
  action setSym(v: string)
    sym = v
  action hideTail2
    tail2 = "none"
  action showTail1
    tail1 = "flex"
  action setTabs(v: string)
    tabs = v
  view
    column height="100%"
      row
        button "ShowSym" press=setSym("block") testId="show-sym"
        button "HideSym" press=setSym("none") testId="hide-sym"
        button "ClearSym" press=setSym("") testId="clear-sym"
        button "HideTail2" press=hideTail2 testId="hide-tail2"
        button "ShowTail1" press=showTail1 testId="show-tail1"
        button "ShowTabs" press=setTabs("flex") testId="show-tabs"
        button "HideTabs" press=setTabs("none") testId="hide-tabs"
        button "ClearTabs" press=setTabs("") testId="clear-tabs"
      list appearance="auto" listStyle="inset-grouped"
        section
          row testId="row-static-hidden"
            image "symbol:star" display="none" testId="sym-static-hidden"
            text "Static hidden"
          row testId="row-static-shown"
            image "symbol:star" testId="sym-static-shown"
            text "Static shown"
          row testId="row-bound"
            image "symbol:star" display=sym testId="sym-bound"
            text "Bound symbol"
          row testId="row-before-tail"
            text "Before tail"
          row display=tail1 testId="row-tail-1"
            text "Tail 1"
          row display=tail2 testId="row-tail-2"
            text "Tail 2"
      row role="tablist" display=tabs testId="dyn-tabs"
        button role="tab" aria-selected=true
          text "One"
        button role="tab" aria-selected=false
          text "Two"
      select value="a" aria-label="Pick"
        option "A" value="a" testId="opt-a"
`;

async function openFixture(runtime, engine, source, run, pageOptions = { viewport: { width: 390, height: 844 } }) {
  const dir = mkdtempSync(resolve(ROOT, 'target/hidden-mark-'));
  let server, wasmServer, browser;
  try {
    const contract = resolve(dir, 'app.contract');
    writeFileSync(contract, source);
    const built = spawnSync(resolve(ROOT, `target/debug/exact-web-js${EXE}`), ['js', contract, '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    if (runtime === 'wasm') {
      wasmServer = createServer((req, res) => {
        if (req.url === '/__plan') { res.end(readFileSync(resolve(dir, 'app.plan'))); return; }
        serveStatic(wasmDist, req, res);
      });
      await new Promise(ok => wasmServer.listen(0, '127.0.0.1', ok));
      browser = await suiteBrowser(engine);
      const page = await browser.newPage(pageOptions);
      await page.goto(`http://127.0.0.1:${wasmServer.address().port}/?agent=1`);
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null);
      await page.evaluate(async () => {
        await exact.ready;
        await exact.reload(new Uint8Array(await fetch('/__plan').then(r => r.arrayBuffer())), true);
      });
      await page.waitForSelector('[data-testid="row-static-hidden"]');
      await run(page);
    } else {
      const shell = withLook(readFileSync(resolve(ROOT, 'host/web/index.html'), 'utf8'));
      const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
      server = Bun.serve({
        hostname: '127.0.0.1',
        port: 0,
        fetch(request) {
          const path = new URL(request.url).pathname.slice(1);
          if (!path) {
            return new Response(
              `<!doctype html><html><head><style>${style}</style><link rel="stylesheet" href="/app.css"></head><body><div id="exact-root"></div><script type="module">import app from '/app.js';app();window.__ready=true;</script></body></html>`,
              { headers: { 'content-type': 'text/html' } },
            );
          }
          const bases = path.startsWith('web/') ? [resolve(ROOT, 'host')] : [dir, resolve(ROOT, 'host/web-js'), resolve(ROOT, 'host/web')];
          const file = bases.map(base => resolve(base, path)).find(existsSync);
          if (!file) return new Response('Not found', { status: 404 });
          const type = path.endsWith('.css') ? 'text/css' : 'text/javascript';
          return new Response(readFileSync(file), { headers: { 'content-type': type } });
        },
      });
      browser = await suiteBrowser(engine);
      const page = await browser.newPage(pageOptions);
      await page.goto(server.url.href);
      await page.waitForFunction(() => window.__ready && !!document.querySelector('[data-testid="row-static-hidden"]'));
      await run(page);
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    wasmServer?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

async function verifyLiveHiddenBehavior(page, label) {
  const read = () => page.evaluate(() => {
    const byId = id => document.querySelector(`[data-testid="${id}"]`);
    const lead = id => getComputedStyle(byId(id)).getPropertyValue('--exact-separator-lead').trim();
    const hidden = id => byId(id).getAttribute('data-exact-hidden');
    const bg = id => getComputedStyle(byId(id)).backgroundImage;
    return {
      staticHiddenSym: hidden('sym-static-hidden'),
      staticHiddenLead: lead('row-static-hidden'),
      staticShownSym: hidden('sym-static-shown'),
      staticShownLead: lead('row-static-shown'),
      boundSym: hidden('sym-bound'),
      boundLead: lead('row-bound'),
      tail1Hidden: hidden('row-tail-1'),
      tail2Hidden: hidden('row-tail-2'),
      beforeTailHasSep: bg('row-before-tail') !== 'none',
      tabsHidden: hidden('dyn-tabs'),
      optionHidden: hidden('opt-a'),
    };
  });
  const click = async id => {
    await page.getByTestId(id).click();
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
  };

  const initial = await read();
  expect(initial.staticHiddenSym, label).toBe('');
  expect(initial.staticHiddenLead, label).toBe('0px');
  expect(initial.staticShownSym, label).toBe(null);
  expect(initial.staticShownLead, label).toBe('39px');
  expect(initial.boundSym, label).toBe('');
  expect(initial.boundLead, label).toBe('0px');
  expect(initial.tail1Hidden, label).toBe('');
  expect(initial.tail2Hidden, label).toBe(null);
  expect(initial.beforeTailHasSep, label).toBe(true);
  expect(initial.tabsHidden, label).toBe('');
  expect(initial.optionHidden, label).toBe(null);

  // Dynamic leading symbol: none -> block -> none -> "" (clear/unset).
  await click('show-sym');
  expect(await read(), `${label} show-sym`).toMatchObject({ boundSym: null, boundLead: '39px' });
  await click('hide-sym');
  expect(await read(), `${label} hide-sym`).toMatchObject({ boundSym: '', boundLead: '0px' });
  await click('clear-sym');
  expect(await read(), `${label} clear-sym`).toMatchObject({ boundSym: null, boundLead: '39px' });

  // Dynamic grouped rows: hiding the last visible trailing row removes the preceding row's separator.
  await click('hide-tail2');
  expect(await read(), `${label} hide-tail2`).toMatchObject({ tail1Hidden: '', tail2Hidden: '', beforeTailHasSep: false });
  await click('show-tail1');
  expect(await read(), `${label} show-tail1`).toMatchObject({ tail1Hidden: null, tail2Hidden: '', beforeTailHasSep: true });

  // Dynamic tablist: none -> flex -> "" -> none.
  await click('show-tabs');
  expect((await read()).tabsHidden, `${label} show-tabs`).toBe(null);
  await click('clear-tabs');
  expect((await read()).tabsHidden, `${label} clear-tabs`).toBe(null);
  await click('hide-tabs');
  expect((await read()).tabsHidden, `${label} hide-tabs`).toBe('');
}

for (const engine of await drivable(['chromium', 'webkit'])) {
  engineTest[engine](`Web JS marks static and dynamic display:none with data-exact-hidden in ${engine}`, async () => {
    await openFixture('js', engine, LIVE_SOURCE, page => verifyLiveHiddenBehavior(page, `js/${engine}`));
  }, 60_000);
}

if (wasmCheck) {
  wasmCheck('Web Wasm marks static and dynamic display:none with data-exact-hidden in Chromium', async () => {
    await openFixture('wasm', 'chromium', LIVE_SOURCE, page => verifyLiveHiddenBehavior(page, 'wasm/chromium'));
  }, 60_000);
}

engineTest.chromium('SSR and browser adoption keep data-exact-hidden with zero attribute writes and exclude media-only display:none', async () => {
  const source = `routes nav
  tab first "/" render=build activate=interaction
  tab second "/second" render=build activate=interaction

component HiddenSSR
  state hide = true
  state woken = false
  action wake
    woken = true
  action toggle
    hide = not hide
  action pick(name: string)
    nav = select(nav, name)
  action back
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" viewport-fit="cover" height="100%" display="flex" flex-direction="column"
      column flex=1 min-height=0 position="relative" padding-bottom="var(--exact-safe-area-inset-bottom)" testId="panels"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=\`\${e.id}\`
                if t.name == "first"
                  button press=wake testId="wake"
                    text (woken ? "Woken" : "Wake")
                  button "Toggle" press=toggle testId="toggle"
                  list appearance="auto" listStyle="inset-grouped"
                    section
                      row testId="ssr-static-row"
                        image "symbol:star" display="none" testId="ssr-static-sym"
                        text "Static"
                      row testId="ssr-bound-row"
                        image "symbol:star" display=(hide ? "none" : "block") testId="ssr-bound-sym"
                        text "Bound"
                      row testId="ssr-media-row"
                        @media (max-width: 600px)
                          display = "none"
                        text "Media"
                else
                  text "Second"
      row role="tablist" display=(hide ? "none" : "flex") testId="bar"
        button role="tab" aria-controls="panel-first" aria-selected=(nav.tab == "first") press=pick("first") flex=1
          text "First"
        button role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=pick("second") flex=1
          text "Second"
`;
  const watchHidden = () => {
    globalThis.__hiddenWrites = 0;
    document.addEventListener('readystatechange', () => {
      if (document.readyState !== 'interactive') return;
      const root = document.getElementById('exact-root');
      new MutationObserver(records => {
        for (const m of records) {
          if (m.type === 'attributes' && m.attributeName === 'data-exact-hidden') globalThis.__hiddenWrites++;
        }
      }).observe(root, { subtree: true, attributes: true, attributeFilter: ['data-exact-hidden'] });
    });
  };
  const engines = await drivable(['chromium', 'webkit']);
  for (const renderer of ['js', 'rust']) {
    await renderedPages(source, async (_, html, dist) => {
      const server = Bun.serve({
        hostname: '127.0.0.1',
        port: 0,
        fetch(req) {
          const path = new URL(req.url).pathname;
          return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
        },
      });
      try {
        for (const engine of engines) {
          const browser = await suiteBrowser(engine), label = `${renderer}/${engine}`;
          try {
            const page = await browser.newPage({ viewport: { width: 390, height: 844 }, hasTouch: true, ...(engine === 'chromium' ? { isMobile: true } : {}) });
            if (engine === 'chromium') {
              const cdp = await page.context().newCDPSession(page);
              await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: 0, left: 0, right: 0, bottom: 34 } });
            }
            await page.addInitScript(watchHidden);
            await page.goto(server.url.href);
            // Before activation/adoption: served marks already control separator lead and exclude hidden tablist.
            const before = await page.evaluate(() => {
              const byId = id => document.querySelector(`[data-testid="${id}"]`);
              return {
                started: !!globalThis.exact?.ready,
                staticSym: byId('ssr-static-sym').getAttribute('data-exact-hidden'),
                staticLead: getComputedStyle(byId('ssr-static-row')).getPropertyValue('--exact-separator-lead').trim(),
                boundSym: byId('ssr-bound-sym').getAttribute('data-exact-hidden'),
                boundLead: getComputedStyle(byId('ssr-bound-row')).getPropertyValue('--exact-separator-lead').trim(),
                mediaAttr: byId('ssr-media-row').getAttribute('data-exact-hidden'),
                mediaDisplay: getComputedStyle(byId('ssr-media-row')).display,
                barHidden: byId('bar').getAttribute('data-exact-hidden'),
                barPadding: getComputedStyle(byId('bar')).paddingTop + ' ' + getComputedStyle(byId('bar')).paddingBottom,
                panelsInset: getComputedStyle(byId('panels')).getPropertyValue('--exact-safe-area-inset-bottom').trim(),
              };
            });
            expect(before.started, label).toBe(false);
            expect(before.staticSym, label).toBe('');
            expect(before.staticLead, label).toBe('0px');
            expect(before.boundSym, label).toBe('');
            expect(before.boundLead, label).toBe('0px');
            expect(before.mediaAttr, label).toBe(null);
            expect(before.mediaDisplay, label).toBe('none');
            expect(before.barHidden, label).toBe('');
            expect(before.barPadding, label).toBe('0px 0px');
            if (engine === 'chromium') expect(before.panelsInset, label).toBe('34px');

            // Activate without mutating `hide`: adoption performs 0 `data-exact-hidden` writes and does not rebuild.
            await page.getByTestId('wake').tap();
            await page.waitForFunction(() => globalThis.exact?.journal?.some(line => line.endsWith('adopted the document')), null, { timeout: 10_000 });
            await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
            expect(await page.evaluate(() => globalThis.__hiddenWrites), `${label} adoption writes`).toBe(0);

            // Toggle after adoption: bound symbol and tablist become visible, separator lead updates to 39px.
            await page.getByTestId('toggle').tap();
            await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
            const after = await page.evaluate(() => {
              const byId = id => document.querySelector(`[data-testid="${id}"]`);
              return {
                staticLead: getComputedStyle(byId('ssr-static-row')).getPropertyValue('--exact-separator-lead').trim(),
                boundSym: byId('ssr-bound-sym').getAttribute('data-exact-hidden'),
                boundLead: getComputedStyle(byId('ssr-bound-row')).getPropertyValue('--exact-separator-lead').trim(),
                barHidden: byId('bar').getAttribute('data-exact-hidden'),
                mediaAttr: byId('ssr-media-row').getAttribute('data-exact-hidden'),
              };
            });
            expect(after, label).toEqual({
              staticLead: '0px',
              boundSym: null,
              boundLead: '39px',
              barHidden: null,
              mediaAttr: null,
            });
          } finally {
            await browser.close();
          }
        }
      } finally {
        server.stop(true);
      }
    }, {}, {}, renderer);
  }
}, 240_000);

async function checkNoInlineStyleHasInvalidation(runtime) {
  await openFixture(runtime, 'chromium', LIVE_SOURCE, async page => {
    const cdp = await page.context().newCDPSession(page);
    const events = [];
    let done;
    const ended = new Promise(r => { done = r; });
    cdp.on('Tracing.dataCollected', ({ value }) => { if (value) events.push(...value); });
    cdp.on('Tracing.tracingComplete', () => done());
    await cdp.send('Tracing.start', {
      traceConfig: {
        includedCategories: ['devtools.timeline', 'disabled-by-default-devtools.timeline.invalidationTracking'],
        recordMode: 'recordUntilFull',
      },
      transferMode: 'ReportEvents',
    });
    await page.evaluate(() => {
      const targets = [
        document.querySelector('[data-testid="row-static-hidden"]'),
        document.querySelector('[data-testid="sym-static-shown"]'),
        document.querySelector('[data-testid="row-before-tail"]'),
        document.querySelector('[data-testid="dyn-tabs"]'),
      ];
      for (const el of targets) {
        el.style.opacity = '0.5';
        void getComputedStyle(el).opacity;
        el.style.opacity = '1';
        void getComputedStyle(el).opacity;
      }
    });
    await cdp.send('Tracing.end');
    await ended;
    const invalidations = events.filter(e => e.name === 'StyleRecalcInvalidationTracking');
    const hasInvalidations = invalidations.filter(e => /Affected by :has\(\)/i.test(e.args?.data?.reason ?? ''));
    const subtreeInvalidations = invalidations.filter(e => e.args?.data?.subtree === true);
    expect(hasInvalidations, `${runtime} :has() invalidations`).toEqual([]);
    expect(subtreeInvalidations, `${runtime} subtree invalidations`).toEqual([]);
  });
}

engineTest.chromium('unrelated inline style writes trigger zero :has() or subtree invalidations on Web JS', async () => {
  await checkNoInlineStyleHasInvalidation('js');
}, 60_000);

if (wasmCheck) {
  wasmCheck('unrelated inline style writes trigger zero :has() or subtree invalidations on Web Wasm', async () => {
    await checkNoInlineStyleHasInvalidation('wasm');
  }, 60_000);
}
