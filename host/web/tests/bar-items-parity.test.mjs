// Shared header-bar parity test: `kernel/tests/bar-headers.json` is evaluated against
// `host/web/navigation/routes.js` `barItems` here and against `kernel/src/bars.rs` `Walk::walk`
// in `kernel/tests/it/bar_headers.rs`, plus live-browser `@media` `display: none` coverage.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { createDocument } from '../../web-js/dom.js';
import { bundleHostModule } from '../../web-js/glue.mjs';
import { barItems } from '../navigation/routes.js';

const ROOT = resolve(import.meta.dir, '../../..');
const CASES = JSON.parse(readFileSync(resolve(ROOT, 'kernel/tests/bar-headers.json'), 'utf8'));
const engineTest = await engineTests(['chromium']);

function buildNode(doc, spec) {
  let tag;
  const attrs = {};
  switch (spec.kind) {
    case 'view':
      tag = spec.tag ?? 'div';
      break;
    case 'text':
      tag = spec.tag ?? 'div';
      attrs['data-exact-text'] = '';
      break;
    case 'heading':
      tag = 'h2';
      attrs.role = 'heading';
      attrs['data-exact-text'] = '';
      break;
    case 'button':
      tag = 'button';
      attrs.type = 'button';
      break;
    case 'link':
      tag = 'a';
      attrs['data-view'] = '';
      if (spec.href) attrs.href = spec.href;
      break;
    case 'search':
      tag = 'input';
      attrs.type = 'search';
      break;
    case 'tablist':
      tag = 'div';
      attrs.role = 'tablist';
      break;
    case 'status':
      tag = 'div';
      attrs.role = 'status';
      break;
    case 'image':
      tag = 'img';
      break;
    case 'popover':
      tag = 'div';
      attrs.popover = 'auto';
      break;
    case 'dialog':
      tag = 'dialog';
      break;
    default:
      throw new Error(`unknown node kind: ${spec.kind}`);
  }
  if (spec.id) attrs.id = spec.id;
  if (spec.press) attrs['data-exact-on'] = 'press';
  if (spec.disabled) attrs.disabled = '';
  if (spec.appearanceNone) attrs['data-exact-said'] = 'appearance';
  if (spec.hidden) attrs['data-exact-hidden'] = '';
  const el = doc.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
  for (const child of spec.children ?? []) el.append(buildNode(doc, child));
  return el;
}

test('barItems matches kernel Walk::walk on every shared header-bar fixture', () => {
  const saved = globalThis.document;
  try {
    for (const c of CASES) {
      const doc = createDocument();
      globalThis.document = doc;
      const route = doc.createElement('div');
      route.setAttribute('navigationKey', '1');
      if (c.navBar) route.setAttribute('data-navigationbar', c.navBar);
      const header = doc.createElement('header');
      if (c.headerAppearanceNone) header.setAttribute('data-exact-said', 'appearance');
      for (const child of c.children) header.append(buildNode(doc, child));
      route.append(header);
      doc.root.append(route);

      const got = barItems(route, header);
      expect(got !== null, `bar mismatch on case: ${c.name}`).toBe(c.bar);
      if (got !== null) {
        expect(got.map((el) => el.getAttribute('id')), `items mismatch on case: ${c.name}`).toEqual(c.items);
      }
    }
  } finally {
    globalThis.document = saved;
  }
});

engineTest.chromium('barItems ignores elements hidden by @media display:none in a real browser', async () => {
  const navCode = await bundleHostModule(ROOT, 'navigation.js');
  const html = `<!doctype html><head><style>
    @media (min-width: 500px) { .hide-wide { display: none; } }
  </style></head><body><div id="exact-root">
    <main navigationKey="1" navigationBack="back">
      <div navigationKey="1" id="r1">
        <header>
          <div data-exact-text data-exact-media="1" class="hide-wide">Extra text</div>
          <button type="button" data-exact-on="press" id="add">Add</button>
        </header>
      </div>
    </main>
  </div>
  <script type="module">${navCode}
    const shell = document.getElementById('exact-root');
    navigation.connect(shell, () => false, () => {});
    window.check = () => { navigation.project(shell, () => {}); return document.querySelector('#r1 > header').hasAttribute('data-exact-bar'); };
    window.ready = true;
  </script></body>`;
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    await page.setContent(html);
    await page.waitForFunction(() => window.ready);
    expect(await page.evaluate(() => window.check())).toBe(false);
    await page.setViewportSize({ width: 600, height: 600 });
    expect(await page.evaluate(() => window.check())).toBe(true);
  } finally {
    await browser.close();
  }
}, 60000);
