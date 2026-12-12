// LLP 1116.001 D1.4 (#3246): `-exact-fit="shrink"` measures unscaled min-content
// width offscreen, derives room from untransformed layout widths across flex rows
// and padded list rows, and writes `zoom` at most once without disturbing live
// layout, in-flight width transitions, or scroll positions.
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';
import { webCompiler } from '../../web-js/module.mjs';

const engineTest = await engineTests(['chromium']);
const root = resolve(import.meta.dir, '../../..');

engineTest.chromium('fitText measures offscreen, fits padded flex rows, and preserves transitions and scroll', async () => {
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(req) {
      const p = new URL(req.url).pathname.slice(1);
      if (!p) {
        return new Response(
          '<!doctype html><html lang="en"><head><meta charset="utf-8"><style>'
          + 'html,body{margin:0;padding:0;font:16px system-ui,sans-serif;}'
          + '#exact-root{font-synthesis:none;}'
          + '</style></head><body><div id="exact-root"></div></body></html>',
          { headers: { 'content-type': 'text/html' } },
        );
      }
      const file = resolve(root, 'host/web', p);
      return existsSync(file) ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    },
  });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 500, height: 900 } });
    await page.goto(server.url.href);
    for (const disableCSM of [false, true]) {
      const failures = await page.evaluate(async (noCSM) => {
        const savedCSM = Element.prototype.computedStyleMap;
        if (noCSM) Element.prototype.computedStyleMap = undefined;
        try {
          const { fitText, refitTexts, noteFit, listItem } = await import('/navigation.js');
          noteFit('--exact-fit:shrink');
          const host = document.getElementById('exact-root');
          const out = [];
          const assert = (name, ok, detail) => { if (!ok) out.push({ name, detail }); };
          const ink = el => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };

          // Reference of the pre-#3246 live-mutation rule on cases where it already fitted.
          function baselineFit(el) {
            el.style.zoom = '';
            const cs = getComputedStyle(el), px = v => parseFloat(v) || 0;
            if (cs.getPropertyValue('--exact-fit').trim() !== 'shrink' || cs.display === 'none' || !el.offsetWidth) return '';
            const k = el.getBoundingClientRect().width / el.offsetWidth || 1;
            const inset = px(cs.paddingLeft) + px(cs.paddingRight) + px(cs.borderLeftWidth) + px(cs.borderRightWidth);
            const content = () => el.getBoundingClientRect().width / k - inset, box = content(), { width, flexShrink } = el.style;
            el.style.width = 'min-content'; el.style.flexShrink = '0';
            const natural = content();
            el.style.width = width; el.style.flexShrink = flexShrink;
            const up = el.parentElement?.hasAttribute('data-exact-list-item') ? el.parentElement.parentElement : el.parentElement;
            const ps = up && getComputedStyle(up);
            const room = box + .5 < natural || !up ? box : up.clientWidth - px(ps.paddingLeft) - px(ps.paddingRight) - Math.max(0, px(cs.marginLeft)) - Math.max(0, px(cs.marginRight));
            if (!(natural > room + .01)) return '';
            const size = px(cs.fontSize), r = px(getComputedStyle(document.documentElement).fontSize);
            return String(Math.max(size > 0 && r > 0 ? Math.min(.5, r / size) : .5, Math.max(0, room) / natural));
          }

          const diffCases = [
            ['centered-readout', '<div style="display:flex;flex-direction:column;align-items:center;width:320px"><span id="t" style="display:block;font-size:64px;white-space:nowrap;font-variant-numeric:tabular-nums;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['centered-bound', '<div style="display:flex;flex-direction:column;align-items:center;width:320px"><span id="t" style="display:block;font-size:40px;white-space:nowrap;--exact-fit:shrink">A label too wide to fit</span></div>'],
            ['floor-half', '<div style="display:flex;flex-direction:column;align-items:center;width:50px"><span id="t" style="display:block;font-size:20px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['floor-root', '<div style="display:flex;flex-direction:column;align-items:center;width:50px"><span id="t" style="display:block;font-size:64px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['block-padded', '<div style="width:240px;padding:0 16px;box-sizing:border-box"><span id="t" style="display:block;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['self-padded-bb', '<div style="width:240px"><span id="t" style="display:block;padding:0 16px;box-sizing:border-box;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['explicit-px', '<div style="width:400px"><span id="t" style="display:block;width:150px;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['explicit-pct', '<div style="width:400px"><span id="t" style="display:block;width:50%;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['scaled-ancestor', '<div style="width:200px;transform:scale(0.5);transform-origin:0 0"><span id="t" style="display:block;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>'],
            ['wrapping-word', '<div style="display:flex;flex-direction:column;align-items:center;width:180px"><span id="t" style="display:block;font-size:40px;white-space:normal;--exact-fit:shrink">Lap 00:00:48.12</span></div>'],
            ['flex-grow-min-0', '<div style="display:flex;width:300px;padding:0 16px;box-sizing:border-box;gap:8px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;flex-grow:1;min-width:0;font-size:40px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>'],
          ];
          for (const [name, html] of diffCases) {
            host.innerHTML = html;
            const base = baselineFit(document.getElementById('t'));
            host.innerHTML = html;
            const el = document.getElementById('t');
            fitText(el);
            const z1 = el.style.zoom;
            fitText(el);
            const delta = Math.abs((base ? parseFloat(base) : 1) - (z1 ? parseFloat(z1) : 1));
            assert(`diff:${name}`, delta < 0.005, { base, z1, delta });
            assert(`stable:${name}`, z1 === el.style.zoom, { z1, z2: el.style.zoom });
          }

          // Padded flex row with flex:1 (flex-basis:0%) shrinks instead of measuring box === natural.
          host.innerHTML = '<div id="r" style="display:flex;width:300px;padding:0 16px;box-sizing:border-box;gap:8px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;flex:1;min-width:0;font-size:40px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const rFlex1 = document.getElementById('r'), tFlex1 = document.getElementById('t');
          fitText(tFlex1);
          assert('flex1-shrinks', parseFloat(tFlex1.style.zoom) < 1 && ink(tFlex1).right <= rFlex1.getBoundingClientRect().right - 16 + 0.5, { zoom: tFlex1.style.zoom, inkR: ink(tFlex1).right });

          // Padded flex row without min-width:0: shrinks to content box, zero mutations on repeat, unzooms on widen.
          host.innerHTML = '<div id="r" style="display:flex;width:358px;padding:0 16px;box-sizing:border-box;gap:12px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;font-size:44px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const pr = document.getElementById('r'), pt = document.getElementById('t');
          fitText(pt);
          assert('padded-row-fits', parseFloat(pt.style.zoom) < 1 && ink(pt).right <= pr.getBoundingClientRect().right - 16 + 0.5, { zoom: pt.style.zoom, inkR: ink(pt).right });
          let writes = 0;
          const mo = new MutationObserver(rs => { writes += rs.length; });
          mo.observe(pt, { attributes: true, attributeFilter: ['style'] });
          refitTexts();
          await new Promise(resolve => queueMicrotask(resolve));
          mo.disconnect();
          assert('steady-zero-writes', writes === 0, { writes });
          pr.style.width = '700px';
          fitText(pt);
          assert('padded-row-unzooms', pt.style.zoom === '', { zoom: pt.style.zoom });

          // Nested centered row and nested column without min-width:0 shrink to outer padded row and unzoom on widen.
          host.innerHTML = '<div id="o" style="display:flex;justify-content:center;width:358px;padding:0 16px;box-sizing:border-box"><div style="display:flex;gap:12px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;font-size:44px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div></div>';
          const o = document.getElementById('o'), nt = document.getElementById('t');
          fitText(nt);
          assert('nested-row-fits', parseFloat(nt.style.zoom) < 1 && ink(nt).right <= o.getBoundingClientRect().right - 16 + 0.5, { zoom: nt.style.zoom, inkR: ink(nt).right });
          o.style.width = '700px';
          fitText(nt);
          assert('nested-row-unzooms', nt.style.zoom === '', { zoom: nt.style.zoom });

          host.innerHTML = '<div id="r" style="display:flex;width:358px;padding:0 16px;box-sizing:border-box;gap:8px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><div style="display:flex;flex-direction:column;flex:1"><span id="t" style="display:block;font-size:44px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span><span style="display:block;font-size:14px">Live departures</span></div></div>';
          const rc = document.getElementById('r'), tc = document.getElementById('t');
          fitText(tc);
          assert('nested-col-fits', parseFloat(tc.style.zoom) < 1 && ink(tc).right <= rc.getBoundingClientRect().right - 16 + 0.5, { zoom: tc.style.zoom, inkR: ink(tc).right });
          rc.style.width = '700px';
          fitText(tc);
          assert('nested-col-unzooms', tc.style.zoom === '', { zoom: tc.style.zoom });

          // In-flight CSS width transitions on both the text and its parent survive refitTexts().
          host.innerHTML = '<div id="p" style="width:300px;transition:width 1000ms linear"><span id="t" style="display:block;width:300px;transition:width 1000ms linear;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>';
          const tp = document.getElementById('p'), tt = document.getElementById('t');
          const waitRun = el => new Promise(resolve => el.addEventListener('transitionrun', resolve, { once: true }));
          const running = Promise.all([waitRun(tp), waitRun(tt)]);
          tt.getBoundingClientRect();
          tp.style.width = '180px';
          tt.style.width = '180px';
          await running;
          const pBefore = tp.getAnimations().find(a => a.transitionProperty === 'width');
          const tBefore = tt.getAnimations().find(a => a.transitionProperty === 'width');
          refitTexts();
          const pAfter = tp.getAnimations().find(a => a.transitionProperty === 'width');
          const tAfter = tt.getAnimations().find(a => a.transitionProperty === 'width');
          assert('transition-parent-kept', pBefore && pAfter === pBefore && pAfter.playState === 'running', { pBefore: pBefore?.playState, pAfter: pAfter?.playState });
          assert('transition-self-kept', tBefore && tAfter === tBefore && tAfter.playState === 'running', { tBefore: tBefore?.playState, tAfter: tAfter?.playState });

          // Ancestor horizontal scrollLeft and sibling vertical scrollTop stay intact.
          host.innerHTML = '<div id="hs" style="width:200px;overflow-x:auto"><div style="display:flex;width:800px;gap:12px"><div style="width:300px;flex-shrink:0">Left</div><span id="t" style="display:block;font-size:32px;white-space:nowrap;--exact-fit:shrink">Wide text in scroller</span></div></div>';
          const hs = document.getElementById('hs');
          hs.scrollLeft = 150;
          refitTexts();
          assert('hscroll-kept', hs.scrollLeft === 150 && document.getElementById('t').style.zoom === '', { scrollLeft: hs.scrollLeft, zoom: document.getElementById('t').style.zoom });

          host.innerHTML = '<div style="display:flex;width:300px;align-items:stretch"><span id="t" style="display:block;width:200px;font-size:20px;--exact-fit:shrink">one two three four five six seven eight nine ten eleven twelve</span><div id="vs" style="width:100px;height:60px;overflow-y:auto"><div style="height:300px">tall</div></div></div>';
          const vs = document.getElementById('vs');
          vs.scrollTop = 100;
          refitTexts();
          assert('vscroll-sibling-kept', vs.scrollTop === 100, { scrollTop: vs.scrollTop });

          // Negative margin does not inflate room or clip the trailing edge.
          host.innerHTML = '<div id="box" style="width:200px;overflow:hidden"><span id="t" style="display:block;margin-left:-16px;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span></div>';
          const negT = document.getElementById('t');
          fitText(negT);
          assert('neg-margin-no-clip', ink(negT).right <= document.getElementById('box').getBoundingClientRect().right + 0.5, { inkR: ink(negT).right, zoom: negT.style.zoom });

          // Flexible siblings (spacer, flex-grow text, margin:auto) allow unzooming on widen.
          host.innerHTML = '<div id="r" style="display:flex;width:240px;gap:8px;align-items:center"><span style="display:block;flex-grow:1;min-width:0;font-size:16px">Status</span><span id="t" style="display:block;font-size:36px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const rf = document.getElementById('r'), tf = document.getElementById('t');
          fitText(tf);
          const zf = parseFloat(tf.style.zoom);
          rf.style.width = '700px';
          fitText(tf);
          assert('flex-grow-sibling-unzooms', zf < 1 && tf.style.zoom === '', { zf, after: tf.style.zoom });

          host.innerHTML = '<div id="r" style="display:flex;width:240px;align-items:center"><span id="t" style="display:block;margin:0 auto;font-size:44px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const rm = document.getElementById('r'), tm = document.getElementById('t');
          fitText(tm);
          const zm = parseFloat(tm.style.zoom);
          rm.style.width = '700px';
          fitText(tm);
          assert('margin-auto-unzooms', zm < 1 && tm.style.zoom === '', { zm, after: tm.style.zoom });

          // Optical sizing boundary (24px -> <20px), RTL, rich inline runs, display:contents, two fitted siblings, grid track.
          host.innerHTML = '<div id="r" style="display:flex;width:260px;padding:0 16px;box-sizing:border-box;gap:12px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;font-size:24px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const ro = document.getElementById('r'), to = document.getElementById('t');
          fitText(to);
          assert('optical-boundary-fits', ink(to).right <= ro.getBoundingClientRect().right - 16 + 0.5, { inkR: ink(to).right, zoom: to.style.zoom });

          host.innerHTML = '<div id="r" dir="rtl" style="display:flex;width:358px;padding:0 16px;box-sizing:border-box;gap:12px;align-items:center"><div style="width:48px;height:48px;flex-shrink:0"></div><span id="t" style="display:block;font-size:44px;white-space:nowrap;--exact-fit:shrink">Caltrain Schedule</span></div>';
          const rr = document.getElementById('r'), tr = document.getElementById('t');
          fitText(tr);
          assert('rtl-row-fits', parseFloat(tr.style.zoom) < 1 && ink(tr).left >= rr.getBoundingClientRect().left + 16 - 0.5, { inkL: ink(tr).left, zoom: tr.style.zoom });

          host.innerHTML = '<div id="r" style="display:flex;width:300px;padding:0 16px;box-sizing:border-box;gap:8px;align-items:center"><div style="width:40px;height:40px;flex-shrink:0"></div><span id="t" style="display:block;font-size:32px;white-space:nowrap;--exact-fit:shrink">Hello <b style="font-weight:800;letter-spacing:2px">Caltrain Express</b></span></div>';
          const ri = document.getElementById('r'), ti = document.getElementById('t');
          fitText(ti);
          assert('rich-inline-fits', parseFloat(ti.style.zoom) < 1 && ink(ti).right <= ri.getBoundingClientRect().right - 16 + 0.5, { inkR: ink(ti).right, zoom: ti.style.zoom });

          host.innerHTML = '<div id="r" style="display:flex;width:320px;padding:0 16px;box-sizing:border-box;gap:12px;align-items:center"></div>';
          const rdc = document.getElementById('r');
          const ldc = document.createElement('div'); ldc.style.cssText = 'width:48px;height:48px;flex-shrink:0';
          const tdc = document.createElement('span'); tdc.textContent = 'Caltrain Schedule'; tdc.style.cssText = 'display:block;font-size:44px;white-space:nowrap;--exact-fit:shrink';
          rdc.append(listItem(ldc), listItem(tdc));
          fitText(tdc);
          assert('display-contents-fits', parseFloat(tdc.style.zoom) < 1 && ink(tdc).right <= rdc.getBoundingClientRect().right - 16 + 0.5, { inkR: ink(tdc).right, zoom: tdc.style.zoom });

          host.innerHTML = '<div style="display:flex;width:300px;gap:12px"><span id="a" style="display:block;font-size:32px;white-space:nowrap;--exact-fit:shrink">First Long Label</span><span id="b" style="display:block;font-size:32px;white-space:nowrap;--exact-fit:shrink">Second Long Label</span></div>';
          const a = document.getElementById('a'), b = document.getElementById('b');
          refitTexts();
          const za = a.style.zoom, zb = b.style.zoom;
          refitTexts();
          assert('two-fitted-converge', a.style.zoom === za && b.style.zoom === zb && ink(b).right <= 300.5, { za, zb, za2: a.style.zoom, zb2: b.style.zoom, bR: ink(b).right });

          host.innerHTML = '<div style="display:grid;grid-template-columns:180px 1fr;width:400px"><span id="t" style="display:block;font-size:40px;white-space:nowrap;--exact-fit:shrink">00:00:48.12</span><div>R</div></div>';
          const tg = document.getElementById('t');
          fitText(tg);
          const zg = tg.style.zoom;
          fitText(tg);
          assert('grid-track-fits', parseFloat(zg) < 1 && tg.style.zoom === zg && ink(tg).right <= 180.5, { zg, zg2: tg.style.zoom, inkR: ink(tg).right });

          return out;
        } finally {
          Element.prototype.computedStyleMap = savedCSM;
        }
      }, disableCSM);
      expect(failures, `computedStyleMap=${!disableCSM}`).toEqual([]);
    }
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 60000);

engineTest.chromium('logo-and-title rows in a cardless list section fit at the largest text size', async () => {
  const { cmd, pre, env: toolEnv } = webCompiler();
  if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-fit-list-row-'));
  const src = resolve(dir, 'app.contract');
  const out = resolve(dir, 'out');
  mkdirSync(out, { recursive: true });
  writeFileSync(src, `component FitListRow
  view
    column width="100%" height="100%"
      list appearance="auto" listStyle="inset-grouped" flex=1 min-height=0
        section background-color="transparent"
          row testId="row-direct"
            view width=48 height=48 flex-shrink=0 background-color="#36c"
            text "Caltrain Schedule" font-size="1.5rem" white-space="nowrap" -exact-fit="shrink" testId="text-direct"
          row testId="row-nested"
            row gap=12 align-items="center"
              view width=48 height=48 flex-shrink=0 background-color="#36c"
              text "Caltrain Schedule" font-size="1.5rem" white-space="nowrap" -exact-fit="shrink" testId="text-nested"
          row testId="row-col"
            view width=48 height=48 flex-shrink=0 background-color="#36c"
            column flex=1
              text "Caltrain Schedule" font-size="1.5rem" white-space="nowrap" -exact-fit="shrink" testId="text-col"
              text "Live departures" font-size="0.875rem"
          row testId="row-zero-pad" padding=0
            row gap=12 align-items="center"
              view width=48 height=48 flex-shrink=0 background-color="#36c"
              text "Caltrain Schedule" font-size="1.5rem" white-space="nowrap" -exact-fit="shrink" testId="text-zero-pad"
      list testId="plain-list"
        row testId="row-plain" gap=12 align-items="center"
          view width=48 height=48 flex-shrink=0 background-color="#36c"
          text "Caltrain Schedule" font-size="1.5rem" white-space="nowrap" -exact-fit="shrink" testId="text-plain"
`);
  const compiled = spawnSync(cmd, [...pre, 'js', src, '-o', out], { env: toolEnv, encoding: 'utf8' });
  expect(compiled.status, compiled.stderr).toBe(0);
  const style = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) {
        return new Response(
          `<style>${style}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from '/app.js';app();</script>`,
          { headers: { 'content-type': 'text/html' } },
        );
      }
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [out, resolve(root, 'host/web-js'), resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    },
  });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
    await page.goto(server.url.href);
    await page.waitForSelector('[data-testid="text-plain"]');
    const measure = () => page.evaluate(() => ['direct', 'nested', 'col', 'zero-pad', 'plain'].map(k => {
      const row = document.querySelector(`[data-testid="row-${k}"]`);
      const text = document.querySelector(`[data-testid="text-${k}"]`);
      const rc = getComputedStyle(row);
      const rr = row.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(text);
      const inkRight = range.getBoundingClientRect().right;
      const contentRight = rr.right - parseFloat(rc.paddingRight) - parseFloat(rc.borderRightWidth);
      return { k, zoom: text.style.zoom, overContent: inkRight - contentRight };
    }));
    for (const r of await measure()) {
      expect(r.zoom, `16px ${r.k}`).toBe('');
      expect(r.overContent, `16px ${r.k}`).toBeLessThanOrEqual(0.5);
    }
    for (const rootPx of [32, 40]) {
      await page.evaluate(async px => {
        const { appRootFontSize } = await import('/navigation.js');
        appRootFontSize(px);
      }, rootPx);
      for (const r of await measure()) {
        expect(parseFloat(r.zoom), `${rootPx}px ${r.k}`).toBeLessThan(1);
        expect(r.overContent, `${rootPx}px ${r.k}`).toBeLessThanOrEqual(0.5);
      }
    }
    await page.evaluate(async () => {
      const { appRootFontSize } = await import('/navigation.js');
      appRootFontSize('medium');
    });
    for (const r of await measure()) {
      expect(r.zoom, `restored ${r.k}`).toBe('');
    }
  } finally {
    await browser.close();
    server.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

engineTest.chromium('installFits coalesces tree updates in rAF, batches reads/writes, and incurs zero idle layouts (#3906)', async () => {
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(req) {
      const p = new URL(req.url).pathname.slice(1);
      if (!p) {
        return new Response(
          '<!doctype html><html lang="en"><head><meta charset="utf-8"><style>'
          + 'html,body{margin:0;padding:0;font:16px system-ui,sans-serif;}'
          + '#exact-root{font-synthesis:none;}'
          + '</style><style id="dyn-css">.css-box{width:340px;}</style></head><body><div id="exact-root"></div></body></html>',
          { headers: { 'content-type': 'text/html' } },
        );
      }
      const file = resolve(root, 'host/web', p);
      return existsSync(file) ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    },
  });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 420, height: 900 } });
    const cdp = await page.context().newCDPSession(page);
    await page.goto(server.url.href);

    const mountStats = await page.evaluate(async () => {
      const { installFits, flushFits } = await import('/navigation.js');
      const after = [];
      installFits(after);
      const rootEl = document.getElementById('exact-root');
      const col = document.createElement('div');
      col.style.cssText = 'display:flex;flex-direction:column;width:360px;gap:4px';
      const ticker = document.createElement('span');
      ticker.textContent = 'Tick: 0';
      col.append(ticker);

      const list = document.createElement('div');
      list.style.cssText = 'display:flex;flex-direction:column;width:240px;gap:4px';
      const labels = [];
      for (let i = 0; i < 50; i++) {
        const s = document.createElement('span');
        s.style.cssText = 'display:block;font-size:40px;white-space:nowrap;--exact-fit:shrink';
        // Mix wide labels (that shrink) and short labels (that fit natively at zoom 1).
        s.textContent = i < 40 ? `$12,345.${String(i).padStart(2, '0')} — Label ${i}` : `OK ${i}`;
        list.append(s);
        labels.push(s);
      }
      col.append(list);
      rootEl.append(col);

      const owDesc = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetWidth');
      const origGCS = window.getComputedStyle;
      const origGBCR = Element.prototype.getBoundingClientRect;
      const stats = globalThis.__fitStats = { reads: 0, gcs: 0, probes: 0, writes: 0 };
      const mo = new MutationObserver(rs => { stats.writes += rs.length; });
      mo.observe(rootEl, { attributes: true, attributeFilter: ['style'], subtree: true });
      Object.defineProperty(HTMLElement.prototype, 'offsetWidth', {
        configurable: true,
        get() { stats.reads++; return owDesc.get.call(this); },
      });
      window.getComputedStyle = function (...a) { stats.gcs++; return origGCS.apply(this, a); };
      Element.prototype.getBoundingClientRect = function () {
        if (this.getRootNode() instanceof ShadowRoot) stats.probes++;
        return origGBCR.apply(this);
      };
      const nextFrames = (n = 2) => new Promise(r => {
        const step = () => (--n <= 0 ? r() : requestAnimationFrame(step));
        requestAnimationFrame(step);
      });
      const ink = el => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
      globalThis.__fitCtx = { after, flushFits, rootEl, ticker, list, labels, nextFrames, ink, stats };

      // Five commits in one frame coalesce into a single rAF pass.
      for (let k = 0; k < 5; k++) for (const f of after) f();
      await nextFrames(3);
      return {
        ...stats,
        wideShrunk: labels.slice(0, 40).every(l => parseFloat(l.style.zoom) < 1),
        shortUnzoomed: labels.slice(40).every(l => l.style.zoom === ''),
      };
    });
    expect(mountStats.wideShrunk).toBe(true);
    expect(mountStats.shortUnzoomed).toBe(true);
    expect(mountStats.reads).toBe(50);
    expect(mountStats.writes).toBe(40);

    // 10 unrelated ticker updates: 0 forced layouts in Chrome CDP and 0 reads/probes/writes.
    const traceEvents = [];
    cdp.on('Tracing.dataCollected', ({ value }) => traceEvents.push(...value));
    const traceDone = new Promise(r => cdp.once('Tracing.tracingComplete', r));
    await cdp.send('Tracing.start', { categories: 'devtools.timeline', transferMode: 'ReportEvents' });
    const idleStats = await page.evaluate(async () => {
      const { after, ticker, nextFrames, stats } = globalThis.__fitCtx;
      stats.reads = stats.gcs = stats.probes = stats.writes = 0;
      for (let t = 1; t <= 10; t++) {
        ticker.textContent = `Tick: ${t}`;
        for (const f of after) f();
        await nextFrames(2);
      }
      return { ...stats };
    });
    await cdp.send('Tracing.end');
    await traceDone;
    const forcedLayouts = traceEvents.filter(e => e.name === 'Layout' && e.args?.beginData?.stackTrace?.length);
    expect(idleStats).toEqual({ reads: 0, gcs: 0, probes: 0, writes: 0 });
    expect(forcedLayouts).toHaveLength(0);

    // Targeted dirtying, dynamic invalidations, ResizeObserver, flushFits, and teardown cleanup.
    const checks = await page.evaluate(async () => {
      const { after, flushFits, rootEl, ticker, labels, nextFrames, ink, stats } = globalThis.__fitCtx;
      const out = {};
      const commit = frames => {
        for (const f of after) f();
        return nextFrames(frames);
      };

      // Editing one label refits only that label.
      stats.reads = stats.gcs = stats.probes = stats.writes = 0;
      const original = labels[0].textContent;
      const z0Before = parseFloat(labels[0].style.zoom);
      labels[0].textContent = '$999,999,999.99 — Even Wider Label';
      await commit(2);
      out.singleEdit = { reads: stats.reads, writes: stats.writes, shrank: parseFloat(labels[0].style.zoom) < z0Before };

      // Restoring cached text must measure that text at scale, not the previous edit.
      labels[0].textContent = original;
      for (const f of after) f();
      const deferred = parseFloat(labels[0].style.zoom) < z0Before;
      flushFits();
      out.flushSync = { deferred, restored: parseFloat(labels[0].style.zoom) === z0Before };

      // Toggle --exact-fit off, verify idle tick does 0 work, then toggle back on.
      labels[1].style.setProperty('--exact-fit', 'none');
      await commit(2);
      const zoomOff = labels[1].style.zoom;
      stats.reads = stats.gcs = stats.probes = stats.writes = 0;
      ticker.textContent = 'Tick: off';
      await commit(2);
      const offIdle = { ...stats };
      labels[1].style.setProperty('--exact-fit', 'shrink');
      await commit(2);
      out.modeToggle = { zoomOff, offIdle, restored: parseFloat(labels[1].style.zoom) < 1 };

      // Font style change invalidates probe cache and refits.
      const z2Before = parseFloat(labels[2].style.zoom);
      labels[2].style.letterSpacing = '6px';
      await commit(2);
      out.fontChange = parseFloat(labels[2].style.zoom) < z2Before;

      // Pure stylesheet width change (no inline style or class mutation) refits via ResizeObserver.
      const cssBox = document.createElement('div');
      cssBox.className = 'css-box';
      const cssLabel = document.createElement('span');
      cssLabel.style.cssText = 'display:block;font-size:36px;white-space:nowrap;--exact-fit:shrink';
      cssLabel.textContent = 'Caltrain Schedule';
      cssBox.append(cssLabel);
      rootEl.append(cssBox);
      await commit(3);
      const wideZoom = cssLabel.style.zoom;
      document.getElementById('dyn-css').textContent = '.css-box{width:180px;}';
      await nextFrames(3);
      const narrowZoom = cssLabel.style.zoom;
      const narrowFits = ink(cssLabel).right <= cssBox.getBoundingClientRect().right + 0.5;
      document.getElementById('dyn-css').textContent = '.css-box{width:500px;}';
      await nextFrames(3);
      out.cssResize = { wideZoom, narrowShrank: parseFloat(narrowZoom) < 1 && narrowFits, unzoomed: cssLabel.style.zoom === '' };

      // Flex-row sibling growth and display:none -> block refit via ResizeObserver.
      const row = document.createElement('div');
      row.style.cssText = 'display:flex;width:350px;gap:8px;align-items:center';
      const sib = document.createElement('span');
      sib.style.cssText = 'flex-shrink:0;font-size:16px;white-space:nowrap';
      sib.textContent = 'OK';
      const hiddenSib = document.createElement('div');
      hiddenSib.style.cssText = 'display:none;width:48px;height:20px;flex-shrink:0';
      const rowLabel = document.createElement('span');
      rowLabel.style.cssText = 'display:block;font-size:32px;white-space:nowrap;--exact-fit:shrink';
      rowLabel.textContent = 'Caltrain Express';
      row.append(sib, hiddenSib, rowLabel);
      rootEl.append(row);
      await commit(3);
      const rowZoom1 = rowLabel.style.zoom ? parseFloat(rowLabel.style.zoom) : 1;
      sib.textContent = 'Long Status Badge';
      await nextFrames(3);
      const rowZoom2 = parseFloat(rowLabel.style.zoom);
      const rowFits2 = ink(rowLabel).right <= row.getBoundingClientRect().right + 0.5;
      hiddenSib.style.display = 'block';
      await nextFrames(3);
      const rowZoom3 = parseFloat(rowLabel.style.zoom);
      const rowFits3 = ink(rowLabel).right <= row.getBoundingClientRect().right + 0.5;
      out.flexSibling = { shrankOnGrow: rowZoom2 < rowZoom1 && rowFits2, shrankOnReveal: rowZoom3 < rowZoom2 && rowFits3 };

      // Fitted element hidden (display:none) then shown refits via ResizeObserver.
      const hid = document.createElement('span');
      hid.style.cssText = 'display:none;width:160px;font-size:40px;white-space:nowrap;--exact-fit:shrink';
      hid.textContent = '00:00:48.12';
      rootEl.append(hid);
      await commit(3);
      const hidWhileNone = hid.style.zoom;
      hid.style.display = 'block';
      await nextFrames(3);
      out.hiddenReveal = { hidWhileNone, revealedShrank: parseFloat(hid.style.zoom) < 1 };

      // Window resize event after :root font-size change refits.
      const remBox = document.createElement('div');
      remBox.style.cssText = 'width:260px';
      const remLabel = document.createElement('span');
      remLabel.style.cssText = 'display:block;font-size:1.5rem;white-space:nowrap;--exact-fit:shrink';
      remLabel.textContent = 'Caltrain Schedule';
      remBox.append(remLabel);
      rootEl.append(remBox);
      await commit(3);
      const remZoom16 = remLabel.style.zoom;
      document.documentElement.style.fontSize = '32px';
      window.dispatchEvent(new Event('resize'));
      await nextFrames(3);
      const remZoom32 = remLabel.style.zoom;
      document.documentElement.style.fontSize = '';
      window.dispatchEvent(new Event('resize'));
      await nextFrames(3);
      out.rootResize = { remZoom16, shrunkAt32: parseFloat(remZoom32) < 1, restored: remLabel.style.zoom === '' };

      // 8b. document.fonts loadingdone clears the probe cache and re-measures on the next frame.
      stats.reads = stats.gcs = stats.probes = stats.writes = 0;
      document.fonts?.dispatchEvent?.(new Event('loadingdone'));
      await nextFrames(3);
      out.fontsLoadingDone = stats.probes > 0;

      // Removing all fitted nodes cleans up state so subsequent ticks do 0 work.
      rootEl.textContent = '';
      await commit(2);
      stats.reads = stats.gcs = stats.probes = stats.writes = 0;
      await commit(2);
      out.afterRemove = { ...stats };
      return out;
    });

    expect(checks.singleEdit).toEqual({ reads: 1, writes: 1, shrank: true });
    expect(checks.modeToggle).toEqual({ zoomOff: '', offIdle: { reads: 0, gcs: 0, probes: 0, writes: 0 }, restored: true });
    expect(checks.fontChange).toBe(true);
    expect(checks.flushSync).toEqual({ deferred: true, restored: true });
    expect(checks.cssResize).toEqual({ wideZoom: '', narrowShrank: true, unzoomed: true });
    expect(checks.flexSibling).toEqual({ shrankOnGrow: true, shrankOnReveal: true });
    expect(checks.hiddenReveal).toEqual({ hidWhileNone: '', revealedShrank: true });
    expect(checks.rootResize).toEqual({ remZoom16: '', shrunkAt32: true, restored: true });
    expect(checks.fontsLoadingDone).toBe(true);
    expect(checks.afterRemove).toEqual({ reads: 0, gcs: 0, probes: 0, writes: 0 });
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 60000);
