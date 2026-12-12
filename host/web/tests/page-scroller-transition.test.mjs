import { expect } from 'bun:test';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { moduleRoute, serveModules } from './module-server.mjs';

const { chromium: test } = await engineTests(['chromium']);
const PRESENCE = resolve(import.meta.dirname, '../presence-glue.js');

const page = `<!doctype html><style>
  body { margin: 0 }
  #root { position: relative; width: 800px; min-height: 600px }
  .scroller { position: absolute; top: 0; background: #eee }
</style>
<div id="root"></div>
<script>globalThis.exact = {};</script>
<script type="module">
  await import('./presence-glue.js');
  window.runCheck = () => {
    const root = document.getElementById('root');
    const live = exact.presence(root);
    const views = new Map();
    const make = (id, attr, left, width, height) => {
      const el = document.createElement('div');
      el.className = 'scroller';
      el.dataset.view = String(id);
      if (attr === 'page') el.setAttribute('data-exact-page-scroller', '');
      else el.setAttribute('data-scrolldocument', 'true');
      el.style.cssText = \`left:\${left}px;width:\${width}px;height:\${height}px;--exact-layout-transition:240 0 ease\`;
      root.append(el);
      views.set(id, el);
      return el;
    };
    const a = make(1, 'page', 0, 600, 400);
    const b = make(2, 'doc', 0, 600, 400);
    const created = { ops: [{ op: 'create', id: 1 }, { op: 'create', id: 2 }] };
    live.before(created, views);
    live.after(created, views);

    // 1. Growing content height alone must start no layout transition or surface stand-in on page scrollers.
    const grow = { ops: [
      { op: 'style', id: 1, css: 'left:0px;width:600px;height:1200px;--exact-layout-transition:240 0 ease' },
      { op: 'style', id: 2, css: 'left:0px;width:600px;height:1200px;--exact-layout-transition:240 0 ease' },
    ] };
    live.before(grow, views);
    a.style.height = '1200px';
    b.style.height = '1200px';
    live.after(grow, views);
    const heightOnlyAnimations = [a.getAnimations().length, b.getAnimations().length];
    const heightOnlyStandIns = [
      !!a.previousElementSibling?.hasAttribute('data-exiting'),
      !!b.previousElementSibling?.hasAttribute('data-exiting'),
    ];

    // 2. Shifting horizontally and narrowing inline width (as when a sidebar opens) still animates.
    const slide = { ops: [
      { op: 'style', id: 1, css: 'left:200px;width:400px;height:900px;--exact-layout-transition:240 0 ease' },
    ] };
    live.before(slide, views);
    a.style.left = '200px';
    a.style.width = '400px';
    a.style.height = '900px';
    live.after(slide, views);
    const slideAnimations = a.getAnimations().map(anim => anim.id);
    const standBoxMarginBottom = a.previousElementSibling?.querySelector('[style]')?.getAnimations?.()
      .flatMap(anim => anim.effect?.getKeyframes?.().map(k => k.marginBottom) ?? []) ?? [];
    return { heightOnlyAnimations, heightOnlyStandIns, slideAnimations, standBoxMarginBottom };
  };
  window.ready = true;
</script>`;

test('a page scroller layout transition ignores content height changes while keeping horizontal moves', async () => {
  const server = await serveModules({ '/': [page, 'text/html'], '/presence-glue.js': moduleRoute(PRESENCE) });
  let browser;
  try {
    browser = await suiteBrowser('chromium');
    const p = await browser.newPage();
    await p.goto(server.url, { waitUntil: 'load' });
    await p.waitForFunction(() => window.ready);
    const result = await p.evaluate(() => window.runCheck());
    expect(result.heightOnlyAnimations).toEqual([0, 0]);
    expect(result.heightOnlyStandIns).toEqual([false, false]);
    expect(result.slideAnimations).toContain('exact-layout-move');
    expect(result.standBoxMarginBottom.every(v => v === '0px' || v === undefined)).toBe(true);
  } finally {
    await browser?.close();
    server.close();
  }
}, 60_000);
