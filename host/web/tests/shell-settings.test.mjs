import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// LLP 1115.000 D4.11, D4.12 and D4.14 in a real browser: what the shell's stylesheet (index.html, both web
// targets) and the navigation glue do. A material the host
// paints honours the person's settings: with Reduce Transparency the bar is opaque and does not blur, and
// under forced colours each drawn control is the browser's own again; an effect the author wrote is not
// touched. The shell carries the resets a careful web app ships (text inflation, the double-tap zoom on a
// control, a drag moving the whole page). A symbol, and an image in something pressable, is not
// dragged out as a picture; the select's chevron and the switch's thumb follow the page's direction; and a
// plain `dialog` has no padding of the user agent's. The nodes are as the hosts write them.
import { test, expect } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { withLook } from '../look.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { decodePng } from '../../../scripts/png.mjs';
import { readyPage } from './page.mjs';
import { fileURLToPath } from 'node:url';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const sheet = () => withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0];
// A segment or tab as the hosts write it, its label large and bold so some pixel of a stem is whole ink.
const segment = (role, id, on, state = '', label = 'Day') => `<button type="button" role="${role}" ${role === 'tab' ? 'aria-selected' : 'aria-checked'}="${on}" data-native data-button-style="bordered" id="${id}" style="font-size:40px;font-weight:700" ${state}><span data-exact-text id="${id}-label">${label}</span></button>`;
const body = `
<div id="exact-root">
  <main id="nav" navigationKey="1" navigationBack="back" style="display:flex;flex-direction:column;height:300px">
    <div role="tabpanel" id="p1">
      <div navigationKey="1" id="r1"><header id="bar"><h1>Inbox</h1></header></div>
      <div navigationKey="2" id="r2"><header id="bar-said" style="backdrop-filter:blur(4px);background-color:rgba(1, 2, 3, 0.5)"><h2>Said</h2></header></div>
    </div>
    <div role="tablist" id="tabs"><button type="button" role="tab" aria-controls="p1" aria-selected="true" data-native data-button-style="bordered" id="tab">Inbox</button></div>
  </main>
  <div id="selection-fixture">
    <div style="display:flex"><div role="radiogroup" id="group" style="display:flex">${segment('radio', 'chosen', true)}${segment('radio', 'other', false)}</div><div role="radiogroup" style="display:flex"><button type="button" role="radio" aria-checked="true" id="authored-chosen" style="font-size:40px;font-weight:700;padding:0 12px;background-color:rgb(255, 0, 0);border:none"><span data-exact-text id="authored-chosen-label">Week</span></button><button type="button" role="radio" aria-checked="false" id="authored-other" style="font-size:40px;font-weight:700;padding:0 12px;border:none"><span data-exact-text>Month</span></button></div></div>
    <div role="radiogroup" style="display:flex">${segment('radio', 'disabled-chosen', true, 'disabled', '<span style="color:GrayText">Day</span>')}${segment('radio', 'disabled-other', false, 'disabled')}</div>
    <div role="tablist">${segment('tab', 'disabled-content-tab', true, 'disabled')}</div>
    <div role="tablist" style="display:flex">${segment('tab', 'bar-tab', true, 'aria-controls="inbox"')}${segment('tab', 'badged-tab', true, 'aria-controls="inbox"', 'Inbox</span><div id="tab-badge"><span data-exact-text id="tab-badge-text">3</span></div><span style="display:none"')}${segment('tab', 'disabled-bar-tab', true, 'aria-controls="inbox" disabled')}${segment('tab', 'disabled-other-tab', false, 'aria-controls="inbox" disabled')}</div>
    <div role="tablist" data-exact-sidebar-tabs>${segment('tab', 'side-tab', true, 'aria-controls="inbox"')}${segment('tab', 'disabled-side-tab', true, 'aria-controls="inbox" disabled')}</div>
    <div role="tabpanel" id="inbox" hidden></div>
  </div>
  <button type="button" data-native data-button-style="bordered" id="button" style="display:grid"><img alt="" data-symbol-source="symbol:add" id="symbol"><span data-exact-text>Add</span></button>
  <button type="button" id="bare"><img alt="" id="in-button"></button>
  <a data-view href="/x" id="link"><img alt="" id="in-link"></a>
  <div data-exact-on="press" id="pressable"><img alt="" id="in-pressable"></div>
  <div id="plain"><img alt="" id="content"></div>
  <div data-exact-on="press" id="panned" style="touch-action:none"></div>
  <input data-native id="field"><textarea data-native id="area"></textarea>
  <select id="select"><option>One</option></select>
  <input type="checkbox" switch data-exact-switch id="switch"><input type="checkbox" switch data-exact-switch checked id="switch-on">
  <progress value="40" max="100" id="progress"></progress><div data-exact-progress id="spinner" style="display:grid;width:20px;height:20px"></div>
  <div dir="rtl"><select id="rtl-select"><option>One</option></select><input type="checkbox" switch data-exact-switch id="rtl-switch"><input type="checkbox" switch data-exact-switch checked id="rtl-switch-on"></div>
  <dialog id="dialog" open><div data-exact-text>Its own box</div></dialog>
  <dialog id="alert" role="alertdialog" aria-label="Sure?" open><div data-exact-text>It cannot be undone.</div></dialog>
</div>
<script type="module">
  import { navigation } from './navigation.js';
  const root = document.getElementById('exact-root');
  // What an author wrote on two labels: a colour on one, and a ground behind a run of another colour.
  document.getElementById('chosen-label').style.color = 'rgb(255, 0, 0)';
  document.getElementById('disabled-chosen-label').style.backgroundColor = 'rgb(0, 0, 255)';
  navigation.connect(root, () => false, () => {});
  navigation.project(root, () => {});
  window.drags = [];
  addEventListener('dragstart', event => drags.push(event.target.id + ':' + event.defaultPrevented));
  // An image drawn, with \`-webkit-user-drag\` set back to \`auto\` so Chrome takes the path of an engine without the property,
  // and the point of its middle.
  window.unstyled = async id => {
    const img = document.getElementById(id), c = document.createElement('canvas');
    c.width = c.height = 20; c.getContext('2d').fillRect(0, 0, 20, 20);
    await new Promise(loaded => { img.onload = loaded; img.width = img.height = 20; img.src = c.toDataURL(); });
    img.style.webkitUserDrag = 'auto';
    const r = img.getBoundingClientRect();
    return [r.x + r.width / 2, r.y + r.height / 2];
  };
  window.css = (id, property, pseudo) => getComputedStyle(document.getElementById(id), pseudo)[property];
  window.ready = true;
</script>`;

/** A mouse drag from the middle of image `id`, left draggable by style, under Chrome's drag interception so nothing
 * leaves the page, and the `dragstart`s the page heard. */
async function mouseDrag(evaluate, call, id) {
  const [x, y] = await evaluate(`unstyled(${JSON.stringify(id)})`);
  await call('Input.setInterceptDrags', { enabled: true });
  const mouse = (type, dy, buttons) => call('Input.dispatchMouseEvent', { type, x, y: y + dy, button: 'left', buttons, clickCount: 1 });
  await mouse('mouseMoved', 0, 0);
  await mouse('mousePressed', 0, 1);
  for (let dy = 3; dy <= 30; dy += 3) await mouse('mouseMoved', dy, 1);
  await call('Input.dispatchDragEvent', { type: 'dragCancel', x, y: y + 30, data: { items: [], dragOperationsMask: 1 } }).catch(() => {});
  await mouse('mouseReleased', 30, 0);
  return evaluate('drags.splice(0)');
}

/** The page under the web's stylesheet in headless Chrome: `test(evaluate, call)` with its `Runtime.evaluate` and its CDP session. */
async function inChrome(test) {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(sheet() + body); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(readFileSync(resolve(WEB, 'navigation.js')));
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,900'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    await prefer(call, {});
    const evaluate = async (expression) => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    await test(evaluate, call);
  } finally {
    await suite.close();
    server.close();
  }
}
const css = (evaluate, id, property, pseudo) => evaluate(`css(${JSON.stringify(id)}, ${JSON.stringify(property)}${pseudo ? `, ${JSON.stringify(pseudo)}` : ''})`);
// The light look these checks expect, in whatever appearance this machine has, unless `features` say otherwise
const prefer = (call, features) => call('Emulation.setEmulatedMedia', { features: Object.entries({ 'prefers-color-scheme': 'light', ...features }).map(([name, value]) => ({ name, value })) });
const opaque = (color) => /^rgb\(/.test(color);

// The ground just inside a button's box (clear of a tab's 8 px padding), the ink of its label (the pixel farthest from
// the ground in luminance), and the WCAG contrast ratio between them, as painted.
function sampleButton({ width, data }, [left, top, right, bottom]) {
  const pixel = (x, y) => { const i = (y * width + x) * 4; return [...data.subarray(i, i + 3)]; };
  const linear = v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  const luminance = ([r, g, b]) => 0.2126 * linear(r / 255) + 0.7152 * linear(g / 255) + 0.0722 * linear(b / 255);
  const ground = pixel(left + 3, Math.floor((top + bottom) / 2)), base = luminance(ground);
  let ink = ground, distance = 0;
  for (let y = top + 5; y < bottom - 5; y++) for (let x = left + 5; x < right - 5; x++) {
    const rgb = pixel(x, y), difference = Math.abs(luminance(rgb) - base);
    if (difference > distance) { ink = rgb; distance = difference; }
  }
  const foreground = luminance(ink);
  return { ground, ink, contrast: (Math.max(base, foreground) + 0.05) / (Math.min(base, foreground) + 0.05) };
}

check(`a material the host paints honours the person's settings: opaque with Reduce Transparency, the browser's own controls under forced colours`, () => inChrome(async (evaluate, call) => {
  // The neutral bar is opaque and unblurred before any setting changes.
  expect(await css(evaluate, 'bar', 'backdropFilter')).toBe('none');
  for (const id of ['bar', 'tabs']) expect([id, opaque(await css(evaluate, id, 'backgroundColor'))]).toEqual([id, true]);
  await prefer(call, { 'prefers-reduced-transparency': 'reduce' });
  expect(await css(evaluate, 'bar', 'backdropFilter')).toBe('none');
  const whole = 'rgb(255, 255, 255)';
  for (const id of ['bar', 'tabs']) expect([id, await css(evaluate, id, 'backgroundColor')]).toEqual([id, whole]);
  // The author's own effect on a header is the author's.
  expect(await css(evaluate, 'bar-said', 'backdropFilter')).toBe('blur(4px)');
  expect(await css(evaluate, 'bar-said', 'backgroundColor')).toBe('rgba(1, 2, 3, 0.5)');
  await prefer(call, {});

  // Forced colours restore the browser's controls and visible borders.
  expect(await css(evaluate, 'button', 'borderTopStyle')).toBe('solid');
  expect([await css(evaluate, 'switch', 'appearance'), await css(evaluate, 'switch', 'content', '::before')]).toEqual(['none', '""']);
  expect(await css(evaluate, 'select', 'appearance')).toBe('none');
  expect(await css(evaluate, 'dialog', 'borderTopStyle')).toBe('none');
  await prefer(call, { 'forced-colors': 'active' });
  // A button and a dialog have the user agent's border, so an edge the theme can paint.
  for (const id of ['button', 'dialog']) expect([id, await css(evaluate, id, 'borderTopStyle') !== 'none', parseFloat(await css(evaluate, id, 'borderTopWidth')) > 0]).toEqual([id, true, true]);
  // The switch, the select and the progress bar are the browser's controls.
  expect([await css(evaluate, 'switch', 'appearance'), await css(evaluate, 'switch', 'content', '::before')]).toEqual(['auto', 'none']);
  expect(await css(evaluate, 'select', 'appearance')).toBe('auto');
  expect((await css(evaluate, 'select', 'backgroundImage')).split(', ').every((layer) => layer === 'none')).toBe(true); // no layer draws a chevron beside the browser's own
  expect(await css(evaluate, 'progress', 'appearance')).toBe('auto');
  // The spinner, which no browser draws, is a ring of borders: a gradient would be gone.
  expect(await css(evaluate, 'spinner', 'backgroundImage', '::before')).toBe('none');
  expect(parseFloat(await css(evaluate, 'spinner', 'borderLeftWidth', '::before'))).toBeGreaterThan(0);
  // A selected segment or tab is the system's selection over the look and over what its label's author wrote, and a
  // disabled one is `Canvas` text on a `GrayText` chip: sampled as painted, in both of Chromium's palettes.
  for (const id of ['chosen', 'tab']) expect([id, await css(evaluate, id, 'forcedColorAdjust')]).toEqual([id, 'none']);
  await call('Emulation.setDeviceMetricsOverride', { width: 600, height: 900, deviceScaleFactor: 1, mobile: false });
  const cases = [
    ['chosen', 'SelectedItem', 'SelectedItemText'], ['bar-tab', 'SelectedItem', 'SelectedItemText'], ['side-tab', 'SelectedItem', 'SelectedItemText'],
    ['authored-chosen', 'SelectedItem', 'SelectedItemText'],
    ['disabled-chosen', 'GrayText', 'Canvas'], ['disabled-content-tab', 'GrayText', 'Canvas'], ['disabled-bar-tab', 'GrayText', 'Canvas'], ['disabled-side-tab', 'GrayText', 'Canvas'],
    // An unselected one has no fill, which is what tells the selected one beside it.
    ['other', 'Canvas', 'ButtonText'], ['authored-other', 'Canvas', 'ButtonText'], ['disabled-other', 'Canvas', 'GrayText'], ['disabled-other-tab', 'Canvas', 'GrayText'],
  ];
  for (const scheme of ['light', 'dark']) {
    await prefer(call, { 'forced-colors': 'active', 'prefers-color-scheme': scheme });
    const { palette, boxes } = await evaluate(`(() => {
      const probe = document.body.appendChild(document.createElement('span'));
      probe.style.forcedColorAdjust = 'none';
      const palette = Object.fromEntries(['SelectedItem', 'SelectedItemText', 'GrayText', 'Canvas', 'ButtonText'].map(name => {
        probe.style.color = name;
        return [name, getComputedStyle(probe).color.match(/[0-9]+/g).map(Number)];
      }));
      probe.remove();
      const boxes = Object.fromEntries([...document.querySelectorAll('#selection-fixture button')].map(button => {
        const { left, top, right, bottom } = button.getBoundingClientRect();
        return [button.id, [Math.ceil(left), Math.ceil(top), Math.floor(right), Math.floor(bottom)]];
      }));
      return { palette, boxes };
    })()`);
    const shot = decodePng(Buffer.from((await call('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    for (const [id, fill, text] of cases) {
      const { ground, ink, contrast } = sampleButton(shot, boxes[id]);
      expect([scheme, id, ground, ink]).toEqual([scheme, id, palette[fill], palette[text]]);
      expect(contrast, `${scheme} ${id}`).toBeGreaterThanOrEqual(4.5);
    }
    // The look's shadow under the chip is gone with its fill, and the ground its author wrote behind a label.
    expect([scheme, await css(evaluate, 'disabled-chosen', 'boxShadow'), await css(evaluate, 'chosen', 'boxShadow'), await css(evaluate, 'disabled-chosen-label', 'backgroundColor')]).toEqual([scheme, 'none', 'none', 'rgba(0, 0, 0, 0)']);
    // A selected tab's badge uses an explicit system colour pair (Canvas / CanvasText) instead of system red and white.
    const badgeBg = await evaluate(`getComputedStyle(document.getElementById('tab-badge')).backgroundColor.match(/[0-9]+/g).map(Number)`);
    const badgeFg = await evaluate(`getComputedStyle(document.getElementById('tab-badge-text')).color.match(/[0-9]+/g).map(Number)`);
    const canvasText = await evaluate(`(() => { const p = document.body.appendChild(document.createElement('span')); p.style.forcedColorAdjust = 'none'; p.style.color = 'CanvasText'; const c = getComputedStyle(p).color.match(/[0-9]+/g).map(Number); p.remove(); return c; })()`);
    expect([scheme, badgeBg, badgeFg]).toEqual([scheme, palette.Canvas, canvasText]);
  }
}), 60000);

check(`the shell carries the resets a careful web app ships`, () => inChrome(async (evaluate) => {
  // A phone does not inflate the text in landscape.
  expect(await evaluate('getComputedStyle(document.documentElement).textSizeAdjust')).toBe('100%');
  // A control answers a tap at once; content does not change, and a node that said its own keeps it.
  for (const id of ['button', 'bare', 'link', 'pressable', 'field', 'area', 'select', 'switch']) expect([id, await css(evaluate, id, 'touchAction')]).toEqual([id, 'manipulation']);
  expect(await css(evaluate, 'plain', 'touchAction')).toBe('auto');
  expect(await css(evaluate, 'panned', 'touchAction')).toBe('none');
  // A shell that scrolls inside itself stays put, without even its own bounce; a `scroll document` page is the browser's.
  const ends = 'JSON.stringify([getComputedStyle(document.documentElement).overscrollBehaviorY, getComputedStyle(document.body).overscrollBehaviorY])';
  expect(await evaluate(ends)).toBe('["none","none"]');
  expect(await evaluate(`document.documentElement.setAttribute('data-scrolldocument', ''); ${ends}`)).toBe('["auto","auto"]');
}), 60000);

check(`the small ones: a control's image is not dragged out, the chevron and the thumb follow the page's direction, a plain dialog has no padding`, () => inChrome(async (evaluate, call) => {
  for (const id of ['symbol', 'in-button', 'in-link', 'in-pressable']) {
    expect([id, await css(evaluate, id, 'webkitUserDrag')]).toEqual([id, 'none']);
    // Where an engine has no such property, the drag that starts is cancelled: Chrome with the property overridden.
    expect(await mouseDrag(evaluate, call, id)).toEqual([`${id}:true`]);
  }
  // An image that is content is the browser's, as on any page, and a script's `dragstart` is no drag to cancel.
  expect(await css(evaluate, 'content', 'webkitUserDrag')).toBe('auto');
  expect(await mouseDrag(evaluate, call, 'content')).toEqual(['content:false']);
  expect(await evaluate(`document.getElementById('in-button').dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true }))`)).toBe(true);

  // Left to right: room for the select's chevron at the right, where it is drawn; the switch's thumb starts at the left.
  expect([await css(evaluate, 'select', 'paddingLeft'), await css(evaluate, 'select', 'paddingRight')]).toEqual(['12px', '32px']);
  expect(await css(evaluate, 'select', 'backgroundPosition')).toMatch(/^calc\(100% - 16px\) 50%, calc\(100% - 12px\) 50%/);
  const [start, end] = ['0px 0px', '16px 0px'];
  expect(await css(evaluate, 'switch', 'backgroundPosition', '::before')).toBe(start);
  expect(await css(evaluate, 'switch-on', 'backgroundPosition', '::before')).toBe(end);
  // Right to left: both mirrored.
  expect([await css(evaluate, 'rtl-select', 'paddingLeft'), await css(evaluate, 'rtl-select', 'paddingRight')]).toEqual(['32px', '12px']);
  expect(await css(evaluate, 'rtl-select', 'backgroundPosition')).toMatch(/^12px 50%, 16px 50%/);
  expect(await css(evaluate, 'rtl-switch', 'backgroundPosition', '::before')).toBe(end);
  expect(await css(evaluate, 'rtl-switch-on', 'backgroundPosition', '::before')).toBe(start);
  // A plain dialog's box is its author's; an alert keeps the padding the page gives it.
  expect(await css(evaluate, 'dialog', 'padding')).toBe('0px');
  expect(await css(evaluate, 'alert', 'padding')).toBe('24px');
}), 60000);

check('accent-color:auto resets --exact-accent-said for spinners across static, SSR and dynamic styles', () => inChrome(async (evaluate) => {
  const result = await evaluate(`(() => {
    const root = document.getElementById('exact-root');
    const probe = document.createElement('div');
    probe.innerHTML = \`
      <div id="probe-default" data-exact-progress style="display:grid;width:20px;height:20px"></div>
      <div style="accent-color:#ff0000;--exact-accent:#ff0000;--exact-accent-said:#ff0000">
        <div id="probe-authored" data-exact-progress style="display:grid;width:20px;height:20px"></div>
        <div style="accent-color:auto;--exact-accent:AccentColor;--exact-accent-said:var(--exact-accent-design)">
          <div id="probe-auto-explicit" data-exact-progress style="display:grid;width:20px;height:20px"></div>
        </div>
        <div style="accent-color:auto;--exact-accent:AccentColor;">
          <div id="probe-auto-ssr" data-exact-progress style="display:grid;width:20px;height:20px"></div>
        </div>
        <div id="probe-auto-dyn-host">
          <div id="probe-auto-dyn" data-exact-progress style="display:grid;width:20px;height:20px"></div>
        </div>
      </div>
      <div style="accent-color:auto;--exact-accent:AccentColor;">
        <div id="probe-ssr-bare" data-exact-progress style="display:grid;width:20px;height:20px"></div>
      </div>
    \`;
    root.append(probe);
    const dyn = document.getElementById('probe-auto-dyn-host');
    dyn.style.setProperty('accent-color', 'auto');
    dyn.style.setProperty('--exact-accent', 'AccentColor');
    const bg = id => getComputedStyle(document.getElementById(id), '::before').backgroundImage;
    const withoutDesign = {
      defaultBg: bg('probe-default'),
      authored: bg('probe-authored'),
      autoExplicit: bg('probe-auto-explicit'),
      autoSsr: bg('probe-auto-ssr'),
      autoDyn: bg('probe-auto-dyn'),
      ssrBare: bg('probe-ssr-bare'),
    };
    document.documentElement.style.setProperty('--exact-accent-design', 'rgb(0, 128, 0)');
    document.documentElement.style.setProperty('--exact-accent-said', 'var(--exact-accent-design)');
    const withDesign = {
      defaultBg: bg('probe-default'),
      authored: bg('probe-authored'),
      autoExplicit: bg('probe-auto-explicit'),
      autoSsr: bg('probe-auto-ssr'),
      autoDyn: bg('probe-auto-dyn'),
      ssrBare: bg('probe-ssr-bare'),
    };
    document.documentElement.style.removeProperty('--exact-accent-design');
    document.documentElement.style.removeProperty('--exact-accent-said');
    probe.remove();
    return { withoutDesign, withDesign };
  })()`);
  expect(result.withoutDesign.authored).toContain('rgb(255, 0, 0)');
  expect(result.withoutDesign.authored).not.toBe(result.withoutDesign.defaultBg);
  expect(result.withoutDesign.autoExplicit).toBe(result.withoutDesign.defaultBg);
  expect(result.withoutDesign.autoSsr).toBe(result.withoutDesign.defaultBg);
  expect(result.withoutDesign.autoDyn).toBe(result.withoutDesign.defaultBg);
  expect(result.withoutDesign.ssrBare).toBe(result.withoutDesign.defaultBg);
  expect(result.withDesign.defaultBg).toContain('rgb(0, 128, 0)');
  expect(result.withDesign.authored).toContain('rgb(255, 0, 0)');
  expect(result.withDesign.autoExplicit).toBe(result.withDesign.defaultBg);
  expect(result.withDesign.autoSsr).toBe(result.withDesign.defaultBg);
  expect(result.withDesign.autoDyn).toBe(result.withDesign.defaultBg);
  expect(result.withDesign.ssrBare).toBe(result.withDesign.defaultBg);
}), 60000);
