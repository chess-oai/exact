import { hostFixtureFile as readFileSync } from './tests/glue-fixture.mjs';
import { test, expect } from 'bun:test';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdpBrowser, chromium } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { readyPage } from './tests/page.mjs';

import { layoutBoxes, agentInput, viewBox, flowRun } from './agent-input.js';
import { fixture } from './glue-fixture.mjs';

const WEB = resolve(fileURLToPath(new URL('.', import.meta.url)));

// The wasm host loads the agent's helpers as `agentInput` and binds each by name (glue.js `agentInputReady`): a name
// it binds that `agentInput` lacks is undefined at the first call, as `scrollRange` once was in every `layout <target>`.
test('the wasm host binds no agent helper that agent-input.js does not hand it', () => {
  const glue = readFileSync(new URL('./wasm/agent.js', import.meta.url), 'utf8');
  const bound = /\(\{([^}]+)\} = helpers\)/.exec(glue)?.[1].split(',').map(binding => binding.trim().split(':')[0]);
  expect(bound).toContain('scrollRange');
  for (const name of bound) expect([name, typeof agentInput[name]]).toEqual([name, 'function']);
});

test('the wasm host\'s layout reports a scroller\'s range beside its offset, a hidden overflow\'s too (LLP 1012 rx/ry)', () => {
  const saved = { style: globalThis.getComputedStyle, frame: globalThis.HTMLIFrameElement };
  globalThis.getComputedStyle = () => ({ display: 'block' });
  globalThis.HTMLIFrameElement ??= class {};
  try {
    const element = (dataset, size) => ({ isConnected: true, dataset, scrollLeft: 0, scrollTop: 40, ...size, hasAttribute: () => false, getBoundingClientRect: () => ({ x: 0, y: 0, width: 400, height: 600 }) });
    const [plain, wide, fits] = layoutBoxes(new Map([
      [1, element({}, {})],
      // `overflow-x: hidden` over content 84 wider: a programmatic range all the same
      [2, element({ scroll: 'true' }, { scrollWidth: 484, clientWidth: 400, scrollHeight: 1200, clientHeight: 600 })],
      [3, element({ scroll: 'true' }, { scrollWidth: 300, clientWidth: 400, scrollHeight: 600, clientHeight: 600 })],
    ]));
    expect(plain.rx).toBeUndefined();
    expect(wide).toMatchObject({ sx: 0, sy: 40, rx: 84, ry: 600 });
    expect(fits).toMatchObject({ rx: 0, ry: 0 });
  } finally {
    globalThis.getComputedStyle = saved.style;
    globalThis.HTMLIFrameElement = saved.frame;
  }
});

// A held `expect layout` checkpoint refuses a box of negative size as a protocol fault (scripts/agent-compare.mjs), so a
// folded text whose parent's padding exceeds the parent's rectangle reports an empty content box.
test('a folded text\'s box is empty, never of negative size, when its parent\'s padding exceeds its rectangle', () => {
  const saved = { style: globalThis.getComputedStyle, doc: globalThis.document, rect: globalThis.DOMRect };
  const styles = new Map();
  globalThis.DOMRect = class { constructor(x, y, width, height) { Object.assign(this, { x, y, width, height }); } };
  globalThis.getComputedStyle = el => styles.get(el);
  globalThis.document = { createRange: () => ({ selectNodeContents() {}, getBoundingClientRect: () => ({ x: 0, y: 0, width: 0, height: 0 }) }) };
  const pad = { paddingLeft: '10px', paddingRight: '10px', paddingTop: '10px', paddingBottom: '10px' };
  try {
    // A `display: none` parent: no rectangle, its computed padding all the same.
    for (const [display, size] of [['none', 'width'], ['flex', 'height']]) {
      const parent = { getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }) };
      const text = { parentElement: parent, hasAttribute: () => false };
      styles.set(parent, { display, flexDirection: 'row', alignItems: 'normal', ...pad });
      styles.set(text, { display: 'contents' });
      expect(viewBox(text)[size]).toBe(0);
    }
  } finally {
    Object.assign(globalThis, { getComputedStyle: saved.style, document: saved.doc, DOMRect: saved.rect });
  }
});

test('wasm nodeDetail and layoutBoxes inspect detached flowed inline runs and still reject genuinely stale nodes', () => {
  const f = fixture();
  const rect1 = { x: 64, y: 12, left: 64, top: 12, right: 140, bottom: 30, width: 76, height: 18 };
  const rect2 = { x: 10, y: 32, left: 10, top: 32, right: 90, bottom: 50, width: 80, height: 18 };
  const detached = { isConnected: false, localName: 'span', dataset: {}, clientWidth: 0, clientHeight: 0, parentElement: null, hasAttribute: () => false, getClientRects: () => [] };
  const stale = { isConnected: false, localName: 'span', dataset: {}, clientWidth: 0, clientHeight: 0, parentElement: null, hasAttribute: () => false, getClientRects: () => [] };
  const owner = { isConnected: true, localName: 'span', dataset: {}, parentElement: null, exactFlowOriginals: [detached], querySelector: sel => sel === ':scope > [data-flow-fragment]' ? fragment : null, checkVisibility: () => true, getBoundingClientRect: () => ({ left: 0, top: 0, right: 300, bottom: 200 }) };
  const fragment = { parentElement: owner };
  const clone1 = { exactFlowOriginal: detached, closest: () => fragment, getClientRects: () => [rect1], checkVisibility: () => true };
  const clone2 = { exactFlowOriginal: detached, closest: () => fragment, getClientRects: () => [rect2], checkVisibility: () => true };
  f.DOMRect = class { constructor(x = 0, y = 0, width = 0, height = 0) { Object.assign(this, { x, y, width, height, left: x, top: y, right: x + width, bottom: y + height }); } };
  f.document.querySelectorAll = sel => sel === '[data-flow-fragment] *' ? [clone1, clone2] : sel === '[data-exact-text]' ? [owner] : [];
  f.INHERITED_CSS = { font_size: 'font-size' };
  f.getComputedStyle = el => el === clone1
    ? { overflowX: 'visible', overflowY: 'visible', clipPath: 'none', getPropertyValue: p => (p === 'font-size' ? '15px' : '') }
    : { overflowX: 'visible', overflowY: 'visible', clipPath: 'none', getPropertyValue: () => '' };
  f.textBaseline = el => (el === clone1 ? 26 : undefined);
  f.views.set(2, owner);
  f.views.set(3, detached);
  f.views.set(4, stale);

  const detail = f.nodeDetail(3);
  expect(detail.error).toBeUndefined();
  expect(detail.space.viewport).toEqual({ x: 10, y: 12, w: 130, h: 38 });
  expect(detail.space.baseline).toBe(26);
  expect(detail.visible).toEqual({ hidden: false, inert: false, inViewport: true, clipped: false });
  expect(detail.browser.font_size).toBe('15px');
  expect(f.nodeDetail(4)).toEqual({ error: 'stale node #4' });

  const saved = { doc: globalThis.document, rect: globalThis.DOMRect };
  globalThis.DOMRect = f.DOMRect;
  globalThis.document = f.document;
  try {
    expect(flowRun(detached)).toEqual({ owner, top: detached, clones: [clone1, clone2] });
    expect(flowRun(stale)).toBe(null);
    const box = viewBox(detached);
    expect([box.x, box.y, box.width, box.height]).toEqual([10, 12, 130, 38]);
  } finally {
    globalThis.document = saved.doc;
    globalThis.DOMRect = saved.rect;
  }
});

need('chrome', chromium().unavailable)('viewBox measures folded text in parent local coordinates matching an unfolded block child', async () => {
  const html = `<!doctype html><style>
    body { margin: 0; font: 16px sans-serif; }
    .case { position: relative; height: 220px; }
    .case > div { position: absolute; left: 100px; top: 40px; }
    .case > div::-webkit-scrollbar { width: 14px; }
  </style>
  <main id="exact-root">
    <div class="case" data-k="scale-pad">
      <div class="f" style="width:20px;padding-right:40px;transform:scale(0.1)"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="width:20px;padding-right:40px;transform:scale(0.1)"><div>Hello</div></div>
    </div>
    <div class="case" data-k="scale-pad-border-box">
      <div class="f" style="box-sizing:border-box;width:20px;padding-right:40px;transform:scale(0.1)"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="box-sizing:border-box;width:20px;padding-right:40px;transform:scale(0.1)"><div>Hello</div></div>
    </div>
    <div class="case" data-k="rotate-90">
      <div class="f" style="width:200px;rotate:90deg"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="width:200px;rotate:90deg"><div>Hello</div></div>
    </div>
    <div class="case" data-k="line-height-40">
      <div class="f" style="width:200px;line-height:40px"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="width:200px;line-height:40px"><div>Hello</div></div>
    </div>
    <div class="case" data-k="line-height-40-multiline">
      <div class="f" style="width:60px;line-height:40px"><span data-exact-text style="display:contents">Hello world again</span></div>
      <div class="u" style="width:60px;line-height:40px"><div>Hello world again</div></div>
    </div>
    <div class="case" data-k="line-height-10">
      <div class="f" style="width:200px;line-height:10px"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="width:200px;line-height:10px"><div>Hello</div></div>
    </div>
    <div class="case" data-k="scrollbar-gutter-stable">
      <div class="f" style="width:150px;height:80px;overflow-y:auto;scrollbar-gutter:stable"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="width:150px;height:80px;overflow-y:auto;scrollbar-gutter:stable"><div>Hello</div></div>
    </div>
    <div class="case" data-k="rtl-scrollbar-gutter">
      <div class="f" style="direction:rtl;width:150px;height:80px;overflow-y:auto;scrollbar-gutter:stable;padding-left:10px;padding-right:20px"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="direction:rtl;width:150px;height:80px;overflow-y:auto;scrollbar-gutter:stable;padding-left:10px;padding-right:20px"><div>Hello</div></div>
    </div>
    <div class="case" data-k="rotate-30-scale">
      <div class="f" style="width:120px;padding:10px;border:5px solid black;transform:rotate(30deg) scale(1.5);line-height:28px"><span data-exact-text style="display:contents">Hello world wrapping line two</span></div>
      <div class="u" style="width:120px;padding:10px;border:5px solid black;transform:rotate(30deg) scale(1.5);line-height:28px"><div>Hello world wrapping line two</div></div>
    </div>
    <div class="case" data-k="flex-row-stretch">
      <div class="f" style="display:flex;flex-direction:row;width:200px;height:80px;padding:10px;line-height:40px;rotate:30deg"><span data-exact-text style="display:contents">Hello</span></div>
      <div class="u" style="display:flex;flex-direction:row;width:200px;height:80px;padding:10px;line-height:40px;rotate:30deg"><div>Hello</div></div>
    </div>
    <div class="case" data-k="inline-touch-rotated">
      <div class="f" style="width:180px;padding:12px;line-height:36px;rotate:90deg;touch-action:none"><span data-exact-text style="display:inline">Hello</span></div>
      <div class="u" style="width:180px;padding:12px;line-height:36px;rotate:90deg;touch-action:none"><div>Hello</div></div>
    </div>
    <div class="case" data-k="scrolled">
      <div class="f" style="width:150px;height:40px;overflow-y:auto;padding:8px;line-height:30px"><span data-exact-text style="display:contents">One two three four five six seven eight nine ten</span></div>
      <div class="u" style="width:150px;height:40px;overflow-y:auto;padding:8px;line-height:30px"><div>One two three four five six seven eight nine ten</div></div>
    </div>
    <div class="case" data-k="empty">
      <div class="f" style="width:200px;padding:10px"><span data-exact-text style="display:contents"></span></div>
      <div class="u" style="width:200px;padding:10px"><div></div></div>
    </div>
  </main>
  <script type="module">
    import { viewBox } from './agent-input.js';
    for (const el of document.querySelectorAll('[data-k="scrolled"] > div')) el.scrollTop = 25;
    window.runCases = () => {
      const out = {};
      for (const node of document.querySelectorAll('.case')) {
        const f = viewBox(node.querySelector('.f').firstElementChild);
        const u = node.querySelector('.u').firstElementChild.getBoundingClientRect();
        out[node.dataset.k] = {
          folded: [f.x, f.y, f.width, f.height],
          unfolded: [u.x, u.y, u.width, u.height],
        };
      }
      return out;
    };
    window.ready = true;
  </script>`;
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === '/') return new Response(html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
      if (path.endsWith('.js')) {
        return new Response(readFileSync(resolve(WEB, path.slice(1)), 'utf8'), {
          headers: { 'content-type': 'text/javascript; charset=utf-8' },
        });
      }
      return new Response('not found', { status: 404 });
    },
  });
  const browser = await cdpBrowser({ width: 600, height: 3200 });
  try {
    const { targetId } = await browser.cdp.send('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await browser.cdp.send('Target.attachToTarget', { targetId, flatten: true });
    await readyPage(browser.cdp, sessionId, server.url.href);
    const { result } = await browser.cdp.send('Runtime.evaluate', { expression: 'window.runCases()', returnByValue: true }, sessionId);
    const cases = result.value;
    for (const [name, { folded, unfolded }] of Object.entries(cases)) {
      for (let i = 0; i < 4; i++) {
        expect(Math.abs(folded[i] - unfolded[i]), `${name}[${i}]: ${folded[i]} vs ${unfolded[i]}`).toBeLessThanOrEqual(0.25);
      }
    }
    expect(cases['scale-pad'].folded[2]).toBeCloseTo(2, 2);
    expect(cases['rotate-90'].folded[3]).toBeCloseTo(200, 2);
    expect(cases['line-height-40'].folded[3]).toBeCloseTo(40, 2);
    expect(cases['scrollbar-gutter-stable'].folded[2]).toBeLessThan(150);
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 60_000);
