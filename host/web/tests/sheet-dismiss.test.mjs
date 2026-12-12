import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// Clicking outside a web modal route's sheet dismisses it as on iOS and Android (#2987):
// narrow bottom sheets, wide centred cards, stacked sheets, pushed routes inside a sheet,
// while respecting closedby="none", disabled navigationBack, open popovers/dialogs,
// fullscreen routes, non-modal inspectors, drag-out selection, and right-clicks.
import { expect } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';
import { readyPage } from './page.mjs';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const style = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0];
const abs = 'position:absolute;inset:0;display:flex;flex-direction:column';

const page = '<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">' + style + `
<div id="exact-root">
  <main id="nav" navigationKey="1" navigationBack="back" style="width:100%;height:100%;position:relative">
    <div navigationKey="1" data-exact-visit="1" id="home" style="${abs}"><header><h1>Home</h1></header><button id="home-btn">Behind</button></div>
    <div navigationKey="2" data-exact-visit="2" id="sheet" navigationPresentation="modal" data-navigationdetent="medium" style="${abs}">
      <header><button id="back">Cancel</button><h2>Sheet</h2></header>
      <button id="inside-btn">Inside</button>
      <button id="open-pop" popovertarget="sheet-pop">Menu</button>
      <div id="sheet-pop" popover="auto" style="padding:12px">Popover item</div>
      <dialog id="sheet-dlg"><p>Modal dialog</p></dialog>
    </div>
    <div navigationKey="3" data-exact-visit="3" id="pushed" style="${abs}"><header><button id="back">Back</button><h2>Pushed</h2></header></div>
    <div navigationKey="4" data-exact-visit="4" id="over" navigationPresentation="modal" data-navigationdetent="300" style="${abs}"><header><button id="back">Close Over</button><h2>Over</h2></header></div>
    <div navigationKey="5" data-exact-visit="5" id="full" navigationPresentation="fullscreen" style="${abs};background:black"><header><button id="back">Close Full</button><h2>Full</h2></header></div>
    <div navigationKey="6" data-exact-visit="6" id="noback" navigationPresentation="modal" data-navigationdetent="medium" style="${abs}"><header><h2>No Back Button</h2></header></div>
  </main>
</div>
<script type="module">
  import { navigation } from './navigation.js';
  const root = document.getElementById('exact-root'), nav = document.getElementById('nav');
  window.events = [];
  window.stack = ['1'];
  const sync = () => { nav.setAttribute('navigationKey', stack.at(-1)); navigation.project(root, () => {}); };
  window.openStack = (keys) => { stack = [...keys]; sync(); };
  window.popTop = () => { if (stack.length > 1) { stack.pop(); sync(); } };
  navigation.connect(root, () => false, () => {}, (id) => { events.push('hostBack:' + id); popTop(); }, null, () => false, false);
  document.getElementById('home-btn').addEventListener('click', () => events.push('home-btn'));
  document.getElementById('inside-btn').addEventListener('click', () => events.push('inside-btn'));
  for (const id of ['sheet', 'pushed', 'over', 'full']) {
    document.querySelector('#' + id + ' #back').addEventListener('click', () => { events.push('back:' + id); popTop(); });
  }
  for (const id of ['sheet', 'over', 'full', 'noback']) {
    document.getElementById(id).addEventListener('cancel', (e) => {
      if (e.target === e.currentTarget) events.push('cancel:' + id);
    });
  }
  window.box = (id) => {
    const el = document.getElementById(id);
    el.getAnimations().forEach((a) => a.finish());
    const b = el.getBoundingClientRect();
    return { x: b.x, y: b.y, w: b.width, h: b.height };
  };
  sync();
  window.ready = true;
</script>`;

async function inChrome(test) {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(page); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(readFileSync(resolve(WEB, 'navigation.js')));
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=1100,844'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    await call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }, { name: 'prefers-reduced-motion', value: 'reduce' }] });
    const evaluate = async (expression) => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    const size = async (width, height) => {
      await call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
      await evaluate('new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))');
    };
    const click = async (x, y, button = 'left') => {
      await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
      await call('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button, buttons: button === 'left' ? 1 : 2, clickCount: 1 });
      await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button, buttons: 0, clickCount: 1 });
    };
    const drag = async (x1, y1, x2, y2) => {
      await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
      await call('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
      await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x2, y: y2, buttons: 1 });
      await call('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', buttons: 0, clickCount: 1 });
    };
    const key = async (name) => {
      const code = name === 'Escape' ? 27 : 0;
      for (const type of ['keyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key: name, code: name, windowsVirtualKeyCode: code });
    };
    await size(390, 844);
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    await test({ evaluate, size, click, drag, key });
  } finally {
    await suite.close();
    server.close();
  }
}

check('clicking outside a modal sheet dismisses it narrow and wide, via navigationBack or host Back', () => inChrome(async ({ evaluate, size, click }) => {
  // Narrow viewport: bottom sheet with medium detent (top ~428 px); click dimmed strip above it.
  await evaluate(`events = []; openStack(['1', '2'])`);
  const narrow = await evaluate(`box('sheet')`);
  expect(narrow.y).toBeGreaterThan(100);
  await click(195, Math.round(narrow.y / 2));
  expect(await evaluate(`[stack, events]`)).toEqual([['1'], ['back:sheet']]);

  // Modal route without a navigationBack control falls back to host Back.
  await evaluate(`events = []; openStack(['1', '6'])`);
  await click(195, 40);
  expect(await evaluate(`[stack, events]`)).toEqual([['1'], ['hostBack:6']]);

  // Clicking inside the sheet keeps it open and activates inner controls.
  await evaluate(`events = []; openStack(['1', '2'])`);
  const btn = await evaluate(`box('inside-btn')`);
  await click(Math.round(btn.x + btn.w / 2), Math.round(btn.y + btn.h / 2));
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], ['inside-btn']]);

  // Wide viewport: centred card; clicking beside it dismisses it.
  await size(1100, 800);
  await evaluate(`events = []; openStack(['1', '2'])`);
  const wide = await evaluate(`box('sheet')`);
  expect(wide.x).toBeGreaterThan(40);
  await click(Math.round(wide.x / 2), Math.round(wide.y + wide.h / 2));
  expect(await evaluate(`[stack, events]`)).toEqual([['1'], ['back:sheet']]);
}), 60000);

check('closedby="none", disabled navigationBack, drag-out, drag-in, right-click, and fullscreen stay open', () => inChrome(async ({ evaluate, size, click, drag }) => {
  await size(390, 844);
  await evaluate(`events = []; openStack(['1', '2'])`);
  const sheet = await evaluate(`box('sheet')`);
  const outX = 195, outY = 40, inX = 195, inY = Math.round(sheet.y + 80);

  // Drag starting inside and ending outside (e.g. text selection) does not dismiss.
  await drag(inX, inY, outX, outY);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], []]);

  // Drag starting outside and ending inside does not dismiss.
  await drag(outX, outY, inX, inY);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], []]);

  // Right-click on the dimmed area does not dismiss.
  await click(outX, outY, 'right');
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], []]);

  // closedby="none" refuses outside dismissal and fires cancel on the modal route.
  await evaluate(`document.getElementById('sheet').setAttribute('closedby', 'none')`);
  await click(outX, outY);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], ['cancel:sheet']]);
  await evaluate(`events = []; document.getElementById('sheet').removeAttribute('closedby')`);

  // Disabled navigationBack control refuses outside dismissal and fires cancel on the modal route.
  await evaluate(`document.querySelector('#sheet #back').disabled = true`);
  await click(outX, outY);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], ['cancel:sheet']]);
  await evaluate(`events = []; document.querySelector('#sheet #back').disabled = false`);

  // Fullscreen presentation never closes on outside click.
  await evaluate(`events = []; openStack(['1', '5'])`);
  await click(5, 5);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '5'], []]);

  // Non-modal trailing inspector column never closes on outside click.
  await evaluate(`events = []; openStack(['1', '2']); document.getElementById('sheet').setAttribute('data-exact-split', 'inspector')`);
  await click(outX, outY);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], []]);
  await evaluate(`document.getElementById('sheet').removeAttribute('data-exact-split')`);
}), 60000);

check('open popover or modal dialog takes the first outside click; stacked sheets and pushed routes dismiss cleanly', () => inChrome(async ({ evaluate, size, click }) => {
  await size(390, 844);
  // Open popover="auto" inside sheet: first click outside closes only the popover; second closes the sheet.
  await evaluate(`events = []; openStack(['1', '2']); document.getElementById('sheet-pop').showPopover()`);
  expect(await evaluate(`document.getElementById('sheet-pop').matches(':popover-open')`)).toBe(true);
  await click(195, 40);
  expect(await evaluate(`[document.getElementById('sheet-pop').matches(':popover-open'), stack, events]`)).toEqual([false, ['1', '2'], []]);
  await click(195, 40);
  expect(await evaluate(`[stack, events]`)).toEqual([['1'], ['back:sheet']]);

  // Open dialog:modal inside sheet: click outside does not close the sheet beneath.
  await evaluate(`events = []; openStack(['1', '2']); document.getElementById('sheet-dlg').showModal()`);
  await click(195, 40);
  expect(await evaluate(`[document.getElementById('sheet-dlg').open, stack, events]`)).toEqual([true, ['1', '2'], []]);
  await evaluate(`document.getElementById('sheet-dlg').close()`);

  // Stacked modal sheets: clicking dimmed area dismisses only the top sheet.
  await evaluate(`events = []; openStack(['1', '2', '4'])`);
  const over = await evaluate(`box('over')`);
  await click(195, Math.round(over.y / 2));
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2'], ['back:over']]);

  // Route pushed inside a modal sheet: clicking outside dismisses the whole sheet, unless the sheet is closedby="none" (which fires cancel on the modal).
  await evaluate(`events = []; document.getElementById('sheet').setAttribute('closedby', 'none'); openStack(['1', '2', '3'])`);
  await click(195, 40);
  expect(await evaluate(`[stack, events]`)).toEqual([['1', '2', '3'], ['cancel:sheet']]);
  await evaluate(`events = []; document.getElementById('sheet').removeAttribute('closedby')`);
  await click(195, 40);
  expect(await evaluate(`[stack, events]`)).toEqual([['1'], ['back:pushed', 'back:sheet']]);
}), 60000);

check('Escape over a shadowed <form popover> and chooser Cancel visibility follow HTML reflected popover mode', () => inChrome(async ({ evaluate, size, key }) => {
  await size(390, 844);
  // #3617: a <form popover="auto|hint"> with <input name="popover"> shadows form.popover,
  // yet Escape over a sheet dismisses only the popover; "bogus" reflects as "manual" and lets Escape close the sheet.
  for (const [mode, blocksSheet] of [['auto', true], ['hint', true], ['bogus', false]]) {
    const setup = await evaluate(`(() => {
      events = []; openStack(['1', '2']);
      const f = document.createElement('form');
      f.id = 'shadow-form'; f.setAttribute('popover', ${JSON.stringify(mode)});
      const inp = document.createElement('input'); inp.name = 'popover';
      f.append(inp); document.getElementById('sheet').append(f);
      f.showPopover();
      document.getElementById('inside-btn').focus();
      return [f.popover === inp, f.matches(':popover-open')];
    })()`);
    expect(setup, mode).toEqual([true, true]);
    await key('Escape');
    const got = await evaluate(`[document.getElementById('shadow-form').matches(':popover-open'), stack, events]`);
    expect(got, mode).toEqual(blocksSheet ? [false, ['1', '2'], []] : [true, ['1'], ['back:sheet']]);
    await evaluate(`document.getElementById('shadow-form').remove()`);
  }

  // #3617: chooser Cancel button is hidden only for light-dismiss reflected modes ("", "auto", "hint"),
  // and stays visible for "manual" and invalid attribute values like "bogus" or " auto ".
  await evaluate(`openStack(['1'])`);
  for (const [attr, shown] of [['', false], ['auto', false], ['AUTO', false], ['hint', false], ['manual', true], ['MANUAL', true], ['bogus', true], [' auto ', true]]) {
    const res = await evaluate(`(() => {
      const c = document.createElement('div');
      c.setAttribute('role', 'alertdialog');
      c.setAttribute('popover', ${JSON.stringify(attr)});
      const act = document.createElement('button'); act.setAttribute('data-exact-on', 'press'); act.textContent = 'Delete';
      const cancel = document.createElement('button'); cancel.id = 'test-cancel'; cancel.textContent = 'Cancel';
      c.append(act, cancel); document.getElementById('exact-root').append(c);
      c.showPopover({ source: document.getElementById('home-btn') });
      const out = [c.hasAttribute('data-exact-chooser'), cancel.getClientRects().length > 0];
      c.remove();
      return out;
    })()`);
    expect(res, `popover=${JSON.stringify(attr)}`).toEqual([true, shown]);
  }
}), 60000);
