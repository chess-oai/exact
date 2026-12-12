// LLP 1127 D1 & D22 — three-column adaptive splits on BOTH web targets (JS and Wasm)
// in real Chromium: 3 -> 2 -> 1 column layout, trailing 2-column middle+detail with Back
// to root, non-middle sibling 2-column fallback, dual-column row selection, modal sheets,
// inspector, authored widths, authored middle placeholder, and RTL column order.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { renderedPages } from '../../web-js/rendered-pages.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const DIST = resolve(process.env.EXACT_WEB_DIST ?? resolve(ROOT, 'host/web/dist'));
const COMPILER = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), 'debug',
  process.platform === 'win32' ? 'contract.exe' : 'contract');
const missingChrome = chromium().unavailable;
const jsTest = need('chrome', missingChrome);
const missingWasm = !existsSync(resolve(DIST, 'app.wasm'))
  ? 'build the wasm fixture with bun host/web/build.mjs --wasm'
  : !existsSync(COMPILER) ? 'build contract with cargo build -p contract' : null;
const wasmTest = missingChrome ? need('chrome', missingChrome) : need('fixture', missingWasm);

const TRIPLE_APP = `routes nav
  dashboard "/"
    work "/work"
      detail "/work/:id"
        sub "/work/:id/sub"
        modal "/work/:id/modal"
        inspector "/work/:id/inspector"
    settings "/settings"
  notfound

component App
  action openWork
    nav = open(nav, path("work"))
  action openSettings
    nav = open(nav, path("settings"))
  action openItem(id: string)
    nav = open(nav, path("detail", id))
  action openSub(id: string)
    nav = push(nav, path("sub", id))
  action openModal(id: string)
    nav = push(nav, path("modal", id))
  action openInspector(id: string)
    nav = push(nav, path("inspector", id))
  action closeSheet
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main testId="nav" navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%" position="relative"
      for e in stack(nav) key=e.id
        if e.name == "dashboard"
          column testId="route-dashboard" navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Dashboard" role="heading" aria-level=1
            list testId="dashboard-list" flex=1 min-height=0
              button testId="row-work" press=openWork
                text "Work"
              button testId="row-settings" press=openSettings
                text "Settings"
        else if e.name == "work"
          column testId="route-work" navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Work List" role="heading" aria-level=2
            list testId="work-list" flex=1 min-height=0
              link testId="row-alpha" href=path("detail", "alpha")
                text "Alpha"
              button testId="row-beta" press=openItem("beta")
                text "Beta"
        else if e.name == "settings"
          column testId="route-settings" navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Settings" role="heading" aria-level=2
            text "Settings Body" testId="settings-body"
        else if e.name == "detail"
          column testId="route-detail" navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text \`Item \${e.params.id}\` role="heading" aria-level=2 testId="detail-heading"
            button "Open Sub" testId="open-sub" press=openSub(e.params.id)
            button "Open Modal" testId="open-modal" press=openModal(e.params.id)
            button "Open Inspector" testId="open-inspector" press=openInspector(e.params.id)
        else if e.name == "sub"
          column testId="route-sub" navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text \`Sub \${e.params.id}\` role="heading" aria-level=2
            text "Sub Body"
        else if e.name == "modal"
          column testId="route-modal" navigationKey=\`\${e.id}\` navigationPresentation="modal"
            header
              text "Modal Sheet" role="heading" aria-level=2
              button "Close" id="back" testId="close-modal" press=closeSheet
            text "Modal Body"
        else if e.name == "inspector"
          column testId="route-inspector" navigationKey=\`\${e.id}\` navigationPresentation="modal" navigationInspector=true
            header
              text "Inspector" role="heading" aria-level=2
              button "Close" id="back" testId="close-inspector" press=closeSheet
            text "Inspector Body"
`;

const WIDTHS_APP = (rootW, midW, dir = 'ltr') => `routes nav
  dashboard "/"
    work "/work"
      detail "/work/:id"
  notfound

component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main testId="nav" direction="${dir}" navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%" position="relative"
      for e in stack(nav) key=e.id
        if e.name == "dashboard"
          column testId="route-dashboard" navigationKey=\`\${e.id}\` navigationSplit="${rootW}" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Dashboard" role="heading" aria-level=1
            list flex=1 min-height=0
              link testId="row-work" href=path("work")
                text "Work"
        else if e.name == "work"
          column testId="route-work" navigationKey=\`\${e.id}\` navigationSplit="${midW}" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Work List" role="heading" aria-level=2
            list flex=1 min-height=0
              link testId="row-alpha" href=path("detail", "alpha")
                text "Alpha"
            column navigationSplit="placeholder" testId="mid-placeholder"
              text "Pick a task"
        else
          column testId="route-detail" navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text \`Item \${e.params.id}\` role="heading" aria-level=2
            text "Detail Body"
`;

async function withJsApp(source, startPath, viewport, run) {
  await renderedPages(source, async (_head, _html, dist) => {
    const server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      async fetch(req) {
        const p = new URL(req.url).pathname;
        const candidates = [resolve(dist, '.' + p), resolve(dist, '.' + p, 'index.html'), resolve(dist, 'index.html')];
        const hit = candidates.find((c) => existsSync(c) && statSync(c).isFile());
        return hit ? new Response(Bun.file(hit)) : new Response(null, { status: 404 });
      },
    });
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage({ viewport });
      await page.goto(new URL(startPath, server.url).href, { waitUntil: 'load' });
      await page.waitForFunction(() => document.querySelector('[data-testid="nav"]') != null, null, { timeout: 10000 });
      await settle(page);
      await run(page);
    } finally {
      await browser.close();
      server.stop(true);
    }
  });
}

async function withWasmApp(source, startPath, viewport, run) {
  const temp = mkdtempSync(resolve(tmpdir(), 'exact-wasm-triple-'));
  let browser, server;
  try {
    const entry = resolve(temp, 'app.contract'), plan = resolve(temp, 'app.plan');
    writeFileSync(entry, source);
    const compile = spawnSync(COMPILER, ['build', entry, '-o', plan], { cwd: ROOT, encoding: 'utf8' });
    expect(compile.status, compile.error?.message ?? compile.stderr).toBe(0);
    server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      async fetch(req) {
        const p = new URL(req.url).pathname;
        const target = p === '/__plan' ? plan : resolve(DIST, '.' + (p === '/' ? '/index.html' : p));
        const file = Bun.file(existsSync(target) ? target : resolve(DIST, 'index.html'));
        return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
      },
    });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage({ viewport });
    await page.goto(new URL(startPath, server.url).href, { waitUntil: 'commit' });
    await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 30000 });
    await page.evaluate(async () => {
      await globalThis.exact.ready;
      const res = await fetch('/__plan');
      if (!res.ok) throw new Error(`plan fetch failed: ${res.status}`);
      await globalThis.exact.reload(new Uint8Array(await res.arrayBuffer()), true);
    });
    await page.waitForFunction(() => document.querySelector('[data-testid="nav"]') != null, null, { timeout: 10000 });
    await settle(page);
    await run(page);
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(temp, { recursive: true, force: true });
  }
}

const settle = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));

const finishFold = (page) => page.evaluate(() => {
  for (const a of document.getAnimations()) if (a.id === 'exact-split-move') a.finish();
});

async function resize(page, width, height = 800) {
  await page.setViewportSize({ width, height });
  await settle(page);
}

const readState = (page) => page.evaluate(() => {
  const by = (id) => document.querySelector(`[data-testid="${id}"]`);
  const info = (id) => {
    const el = by(id);
    if (!el) return null;
    const b = el.getBoundingClientRect();
    const backBtn = el.querySelector(':scope > header')?.shadowRoot?.querySelector('button[part="back"]');
    return {
      split: el.getAttribute('data-exact-split'),
      box: [b.x, b.y, b.width, b.height].map(Math.round),
      visible: getComputedStyle(el).visibility === 'visible',
      inert: !!el.closest('[inert]'),
      back: !!backBtn && !backBtn.hidden,
    };
  };
  const nav = by('nav');
  const emptyBefore = nav && nav.hasAttribute('data-exact-split-empty') ? getComputedStyle(nav, '::before') : null;
  return {
    dashboard: info('route-dashboard'),
    work: info('route-work'),
    detail: info('route-detail'),
    sub: info('route-sub'),
    settings: info('route-settings'),
    modal: info('route-modal'),
    inspector: info('route-inspector'),
    selectedRows: [...document.querySelectorAll('[data-exact-split-row]')].map((e) => e.dataset.testid),
    scrim: nav?.getAttribute('data-exact-scrim') ?? null,
    empty: nav?.hasAttribute('data-exact-split-empty') ?? false,
    emptyDetail: nav?.hasAttribute('data-exact-split-empty') ? Math.round(parseFloat(nav.style.getPropertyValue('--exact-split-detail'))) : null,
    emptyLeft: emptyBefore && emptyBefore.content !== 'none' ? Math.round(parseFloat(emptyBefore.left)) : null,
    detailHeading: by('detail-heading')?.textContent ?? null,
  };
});

async function clickBarBack(page, routeTestId) {
  await page.evaluate((id) => {
    const btn = document.querySelector(`[data-testid="${id}"] > header`)?.shadowRoot?.querySelector('button[part="back"]');
    if (!btn || btn.hidden) throw new Error(`no visible bar Back on ${id}`);
    btn.click();
  }, routeTestId);
  await settle(page);
}

async function runCoreTripleMatrix(page) {
  // 1. Wide 1280x800: all three columns side by side, both leading rows selected, no Back on work/detail.
  let s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: false });
  expect(s.detailHeading).toBe('Item alpha');
  expect(s.selectedRows).toEqual(['row-alpha']); // deep-linked without clicking action row in dashboard

  // Click Beta (action row) in middle column: updates detail in place, keeps all 3 columns, highlights row-beta.
  await page.getByTestId('row-beta').click();
  await settle(page);
  s = await readState(page);
  expect(s.detailHeading).toBe('Item beta');
  expect(s.work.split).toBe('middle');
  expect(s.detail.box).toEqual([640, 0, 640, 800]);
  expect(s.selectedRows).toEqual(['row-beta']);

  // Click Settings (non-middle sibling) in primary: collapses cleanly to 2 columns, no spurious middle column.
  await page.getByTestId('row-settings').click();
  await settle(page);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toBeNull();
  expect(s.settings).toEqual({ split: 'detail', box: [320, 0, 960, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-settings']);

  // Click Work (action row) in primary: shows 3 columns with empty detail placeholder at 640px and row-work highlighted.
  await page.getByTestId('row-work').click();
  await settle(page);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toBeNull();
  expect(s.emptyLeft).toBe(640);
  expect(s.selectedRows).toEqual(['row-work']);

  // Click Alpha (link row) in middle: all 3 columns live AND both leading rows highlighted.
  await page.getByTestId('row-alpha').click();
  await settle(page);
  s = await readState(page);
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-work', 'row-alpha']);

  // 2. Push 4th route (sub) inside detail column: sub gets Back; dashboard & work stay visible with both rows marked.
  await page.getByTestId('open-sub').click();
  await settle(page);
  s = await readState(page);
  expect(s.dashboard.visible && !s.dashboard.inert).toBe(true);
  expect(s.work.visible && !s.work.inert).toBe(true);
  expect(s.detail.visible).toBe(false);
  expect(s.sub).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: true });
  expect(s.selectedRows).toEqual(['row-work', 'row-alpha']);
  await clickBarBack(page, 'route-sub');
  s = await readState(page);
  expect(s.sub).toBeNull();
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: false });

  // 3. Modal sheet over 3-column split: all 3 columns stay visible and inert behind the scrim.
  await page.getByTestId('open-modal').click();
  await settle(page);
  s = await readState(page);
  expect(s.scrim).toBe('on');
  expect(s.modal.visible && !s.modal.inert).toBe(true);
  expect(s.dashboard.visible && s.dashboard.inert).toBe(true);
  expect(s.work.visible && s.work.inert).toBe(true);
  expect(s.detail.visible && s.detail.inert).toBe(true);
  await page.getByTestId('close-modal').click();
  await settle(page);

  // 4. Inspector beside 3-column split at 1400px (640 + 320 + 320 = 1280), modal sheet at 1100px.
  await resize(page, 1400);
  await page.getByTestId('open-inspector').click();
  await settle(page);
  s = await readState(page);
  expect(s.scrim).toBe('off');
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 440, 800], visible: true, inert: false, back: false });
  expect(s.inspector).toEqual({ split: 'inspector', box: [1080, 0, 320, 800], visible: true, inert: false, back: false });
  await resize(page, 1100);
  s = await readState(page);
  expect(s.scrim).toBe('on');
  expect(s.inspector.split).toBeNull();
  expect(s.dashboard.inert && s.work.inert && s.detail.inert).toBe(true);
  await page.getByTestId('close-inspector').click();
  await settle(page);

  // 5. Boundary resize 960 -> 959 -> 900: 3 columns at 960, trailing 2 columns (work + detail) at 959 and 900.
  await resize(page, 960);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 320, 800], visible: true, inert: false, back: false });

  await resize(page, 959);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: null, box: [0, 0, 959, 800], visible: false, inert: true, back: false });
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: true });
  expect(s.detail).toEqual({ split: 'detail', box: [320, 0, 639, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-alpha']);

  // Back on Work List in 2-column middle+detail mode reaches Dashboard.
  await resize(page, 900);
  await clickBarBack(page, 'route-work');
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toBeNull();
  expect(s.detail).toBeNull();
  expect(s.empty).toBe(true);
  expect(s.emptyDetail).toBe(320);

  // At 900px, [dashboard, work] shows primary beside middle (no Back on work), then picking Beta shifts to middle+detail with row-beta marked.
  await page.getByTestId('row-work').click();
  await settle(page);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'detail', box: [320, 0, 580, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-work']);

  await page.getByTestId('row-beta').click();
  await settle(page);
  s = await readState(page);
  expect(s.dashboard.visible).toBe(false);
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: true });
  expect(s.detail).toEqual({ split: 'detail', box: [320, 0, 580, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-beta']);

  // 6. Compact 390x844: single pushed stack across all 3 levels, Back walks detail -> work -> dashboard.
  await resize(page, 390, 844);
  s = await readState(page);
  expect(s.dashboard.visible).toBe(false);
  expect(s.work.visible).toBe(false);
  expect(s.detail).toEqual({ split: null, box: [0, 0, 390, 844], visible: true, inert: false, back: true });
  expect(s.selectedRows).toEqual([]);

  await clickBarBack(page, 'route-detail');
  s = await readState(page);
  expect(s.detail).toBeNull();
  expect(s.work).toEqual({ split: null, box: [0, 0, 390, 844], visible: true, inert: false, back: true });

  await clickBarBack(page, 'route-work');
  s = await readState(page);
  expect(s.work).toBeNull();
  expect(s.dashboard).toEqual({ split: null, box: [0, 0, 390, 844], visible: true, inert: false, back: false });

  // Rebuild 3-level stack while compact, then expand 390 -> 900 -> 1280 keeping visits intact.
  await page.getByTestId('row-work').click();
  await settle(page);
  await page.getByTestId('row-alpha').click();
  await settle(page);
  await resize(page, 900, 800);
  s = await readState(page);
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: true });
  expect(s.detail).toEqual({ split: 'detail', box: [320, 0, 580, 800], visible: true, inert: false, back: false });

  // 4-deep stack at 900px: Back on sub steps to detail; Back on work jumps straight to dashboard.
  await page.getByTestId('open-sub').click();
  await settle(page);
  s = await readState(page);
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: true });
  expect(s.sub).toEqual({ split: 'detail', box: [320, 0, 580, 800], visible: true, inert: false, back: true });
  await clickBarBack(page, 'route-sub');
  s = await readState(page);
  expect(s.sub).toBeNull();
  expect(s.detail).toEqual({ split: 'detail', box: [320, 0, 580, 800], visible: true, inert: false, back: false });
  await page.getByTestId('open-sub').click();
  await settle(page);
  await clickBarBack(page, 'route-work');
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toBeNull();
  expect(s.detail).toBeNull();
  expect(s.sub).toBeNull();

  // Fold (two side-by-side viewport segments): [dashboard, work] splits at fold, [dashboard, work, detail] shows trailing 2 columns at fold.
  await page.getByTestId('row-work').click();
  await settle(page);
  await resize(page, 1280, 800);
  await page.evaluate(() => {
    Object.defineProperty(window, 'viewport', {
      configurable: true,
      value: { segments: [new DOMRect(0, 0, 620, 800), new DOMRect(660, 0, 620, 800)] },
    });
    window.dispatchEvent(new Event('resize'));
  });
  await settle(page);
  await finishFold(page);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 620, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'detail', box: [660, 0, 620, 800], visible: true, inert: false, back: false });
  await page.getByTestId('row-alpha').click();
  await settle(page);
  await finishFold(page);
  s = await readState(page);
  expect(s.dashboard.visible).toBe(false);
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 620, 800], visible: true, inert: false, back: true });
  expect(s.detail).toEqual({ split: 'detail', box: [660, 0, 620, 800], visible: true, inert: false, back: false });
  await page.evaluate(() => { delete window.viewport; window.dispatchEvent(new Event('resize')); });
  await settle(page);
  await finishFold(page);
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: false });
  expect(s.selectedRows).toEqual(['row-work', 'row-alpha']);
}

async function runWidthsAndPlaceholderMatrix(page) {
  // 240 + 280 + 320 = 840px: 3 columns fit right at 840px, with work's own placeholder filling [520, 320].
  let s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 240, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [240, 0, 280, 800], visible: true, inert: false, back: false });
  expect(s.emptyLeft).toBeNull();
  const ph = await page.evaluate(() => {
    const el = document.querySelector('[data-testid="mid-placeholder"]');
    const b = el.getBoundingClientRect();
    return { marked: el.hasAttribute('data-exact-split-placeholder'), box: [b.x, b.y, b.width, b.height].map(Math.round) };
  });
  expect(ph).toEqual({ marked: true, box: [520, 0, 320, 800] });

  // Opening detail hides placeholder and places detail at [520, 320].
  await page.getByTestId('row-alpha').click();
  await settle(page);
  s = await readState(page);
  expect(s.detail).toEqual({ split: 'detail', box: [520, 0, 320, 800], visible: true, inert: false, back: false });
  expect(await page.evaluate(() => document.querySelector('[data-testid="mid-placeholder"]').hasAttribute('data-exact-split-placeholder'))).toBe(false);

  // At 839px (< 840px wide threshold), collapses to 1 column.
  await resize(page, 839);
  s = await readState(page);
  expect(s.dashboard.visible).toBe(false);
  expect(s.work.visible).toBe(false);
  expect(s.detail).toEqual({ split: null, box: [0, 0, 839, 800], visible: true, inert: false, back: true });
}

jsTest('web-js: three-column split adapts 3 -> 2 -> 1 -> 2 -> 3 with selection, Back, modal, inspector and non-middle sibling', () =>
  withJsApp(TRIPLE_APP, '/work/alpha', { width: 1280, height: 800 }, runCoreTripleMatrix), 90000);

wasmTest('web-wasm: three-column split adapts 3 -> 2 -> 1 -> 2 -> 3 with selection, Back, modal, inspector and non-middle sibling', () =>
  withWasmApp(TRIPLE_APP, '/work/alpha', { width: 1280, height: 800 }, runCoreTripleMatrix), 90000);

jsTest('web-js: authored widths (240 + 280) and middle placeholder fit at 840px and collapse below 840px', () =>
  withJsApp(WIDTHS_APP('240', '280'), '/work', { width: 840, height: 800 }, runWidthsAndPlaceholderMatrix), 90000);

wasmTest('web-wasm: authored widths (240 + 280) and middle placeholder fit at 840px and collapse below 840px', () =>
  withWasmApp(WIDTHS_APP('240', '280'), '/work', { width: 840, height: 800 }, runWidthsAndPlaceholderMatrix), 90000);

const PLATFORM_ROUTER_APP = `routes nav
  dashboard "/" render=build activate=idle
    work "/work" render=build activate=idle
      detail "/work/:id"
  notfound

component App
  view
    main testId="nav" navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%" position="relative"
      for e in stack(nav) key=e.id
        if e.name == "dashboard"
          column testId="route-dashboard" navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Dashboard" role="heading" aria-level=1
            list flex=1 min-height=0
              link testId="row-work" href=path("work")
                text "Work"
        else if e.name == "work"
          column testId="route-work" navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text "Work List" role="heading" aria-level=2
            list flex=1 min-height=0
              link testId="row-alpha" href=path("detail", "alpha")
                text "Alpha"
        else
          column testId="route-detail" navigationKey=\`\${e.id}\` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              text \`Item \${e.params.id}\` role="heading" aria-level=2 testId="detail-heading"
            text "Detail Body"
`;

async function runPlatformRouterMatrix(page) {
  let s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toEqual({ split: 'middle', box: [320, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.detail).toEqual({ split: 'detail', box: [640, 0, 640, 800], visible: true, inert: false, back: false });
  // Without an app navigate= handler, Back on Work List in 2-col middle+detail mode uses hostGo to reach Dashboard.
  await resize(page, 900, 800);
  s = await readState(page);
  expect(s.work).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: true });
  await clickBarBack(page, 'route-work');
  s = await readState(page);
  expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
  expect(s.work).toBeNull();
  expect(s.detail).toBeNull();
}

jsTest('web-js: platform router (no navigate handler) and render=build SSR stay clean and adopt into 3 columns', async () => {
  await renderedPages(PLATFORM_ROUTER_APP, async (_head, html, dist) => {
    const served = html('work');
    // Served SSR HTML carries zero split projection attributes or JS oracle markers.
    expect(served).not.toMatch(/\sdata-exact-split[\w-]*[=\s>]|--exact-split|\$st|\$sm/i);
    const server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      async fetch(req) {
        const p = new URL(req.url).pathname;
        const candidates = [resolve(dist, '.' + p), resolve(dist, '.' + p, 'index.html'), resolve(dist, 'index.html')];
        const hit = candidates.find((c) => existsSync(c) && statSync(c).isFile());
        return hit ? new Response(Bun.file(hit)) : new Response(null, { status: 404 });
      },
    });
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
      await page.goto(new URL('/work', server.url).href, { waitUntil: 'load' });
      await page.waitForFunction(() => document.querySelector('[data-testid="route-work"]')?.getAttribute('data-exact-split') === 'middle', null, { timeout: 10000 });
      await page.getByTestId('row-alpha').click();
      await settle(page);
      await runPlatformRouterMatrix(page);
    } finally {
      await browser.close();
      server.stop(true);
    }
  });
}, 90000);

wasmTest('web-wasm: platform router (no navigate handler) Back on Work List reaches Dashboard via hostGo', () =>
  withWasmApp(PLATFORM_ROUTER_APP, '/work/alpha', { width: 1280, height: 800 }, runPlatformRouterMatrix), 90000);

jsTest('web-js: wide middle column collapses to 1 column when w1 + 320 does not fit, and RTL places columns right-to-left', async () => {
  await withJsApp(WIDTHS_APP('320', '600'), '/work/alpha', { width: 900, height: 800 }, async (page) => {
    // 600 + 320 = 920 > 900: collapses to 1 column rather than squeezing detail below 320px.
    let s = await readState(page);
    expect(s.dashboard.visible).toBe(false);
    expect(s.work.visible).toBe(false);
    expect(s.detail).toEqual({ split: null, box: [0, 0, 900, 800], visible: true, inert: false, back: true });
    // At 920px: trailing 2 columns [600 | 320].
    await resize(page, 920);
    s = await readState(page);
    expect(s.work).toEqual({ split: 'list', box: [0, 0, 600, 800], visible: true, inert: false, back: true });
    expect(s.detail).toEqual({ split: 'detail', box: [600, 0, 320, 800], visible: true, inert: false, back: false });
    // At 1240px (320 + 600 + 320): all 3 columns.
    await resize(page, 1240);
    s = await readState(page);
    expect(s.dashboard).toEqual({ split: 'list', box: [0, 0, 320, 800], visible: true, inert: false, back: false });
    expect(s.work).toEqual({ split: 'middle', box: [320, 0, 600, 800], visible: true, inert: false, back: false });
    expect(s.detail).toEqual({ split: 'detail', box: [920, 0, 320, 800], visible: true, inert: false, back: false });
  });
  await withJsApp(WIDTHS_APP('split', 'split', 'rtl'), '/work/alpha', { width: 1280, height: 800 }, async (page) => {
    const s = await readState(page);
    expect(s.dashboard).toEqual({ split: 'list', box: [960, 0, 320, 800], visible: true, inert: false, back: false });
    expect(s.work).toEqual({ split: 'middle', box: [640, 0, 320, 800], visible: true, inert: false, back: false });
    expect(s.detail).toEqual({ split: 'detail', box: [0, 0, 640, 800], visible: true, inert: false, back: false });
  });
}, 90000);
