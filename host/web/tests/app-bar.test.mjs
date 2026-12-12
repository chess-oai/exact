import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// LLP 1116.000 D4 in a real browser: a default build's stylesheet and the
// navigation glue's projection (navigation.js, which both web targets run)
// over nodes as the hosts write them. A pushed route's app bar draws Back,
// in the app's accent (a route above its stack's root, not a sheet), for the
// root's `navigationBack` control, which a header holding it does not show, and a block `link` of
// text is in the accent with the pointing hand while an authored colour, a
// row inside it, a `role` or a `buttonStyle` keeps the author's look. The
// browser's Back with no `navigate` handler is the platform's own whatever the
// routes are keyed by (LLP 1115 D5). A root whose key names no route keeps
// what is left of the stack it showed (LLP 1035.001 D1), so a closed sheet
// never leaves the route beneath it inert.
import { test, expect } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { withLook } from '../look.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { readyPage } from './page.mjs';
import { fileURLToPath } from 'node:url';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const { unavailable } = chromium();
const check = need('chrome', unavailable);

// A root with two tabs. The first tab's stack: a root, a pushed route, one
// whose Back control is in its content, and a sheet. The second's: a root
// with a long title, a pushed route, and one whose header holds its control.
// Under the stylesheet a default build's page has (look.mjs).
const page = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root">
  <main id="nav" navigationKey="2" navigationBack="back" style="display:block">
    <div role="tabpanel" id="p1">
      <div navigationKey="1" data-exact-visit="1" id="r1"><header><h1>People</h1></header></div>
      <div navigationKey="2" data-exact-visit="2" id="r2">
        <header style="display:flex;align-items:center"><h2 id="title2">Ada</h2></header>
        <div id="links" style="color:rgb(1, 2, 3)">
          <a data-view href="tel:555" id="l-text"><div data-exact-text>555</div></a>
          <a data-view href="mailto:a@b.c" id="l-symbol"><img alt=""><div data-exact-text>Mail</div></a>
          <a data-view href="tel:556" id="l-authored" style="color:rgb(204, 0, 0)"><div data-exact-text>Red</div></a>
          <a data-view href="mailto:r@b.c" id="l-row"><div><img alt=""><div data-exact-text>A row</div></div></a>
          <a data-view href="mailto:b@b.c" id="l-role" role="button"><div data-exact-text>Button</div></a>
          <a data-view href="mailto:s@b.c" id="l-style" data-button-style="plain"><div data-exact-text>Styled</div></a>
          <div style="--exact-accent:rgb(10, 20, 30)"><a data-view href="tel:557" id="l-accent"><div data-exact-text>Tinted</div></a></div>
          <div data-exact-text>An <a data-view href="/x" id="l-run" style="color:LinkText">inline run</a>, <a data-view id="l-plain" style="color:inherit">a run whose href is empty</a>.</div>
          <a data-view id="l-blank"><div data-exact-text>A block link whose href is empty</div></a>
          <span id="ink" style="color:var(--exact-label)"></span><span id="accent" style="color:var(--exact-accent, AccentColor)"></span>
        </div>
      </div>
      <div navigationKey="3" data-exact-visit="3" id="r3"><header><h2>More</h2></header><button id="back">Done</button></div>
      <div navigationKey="4" data-exact-visit="4" id="r4" navigationPresentation="modal"><header><button id="back">Cancel</button><h2>New</h2></header></div>
    </div>
    <div role="tabpanel" id="p2">
      <div navigationKey="10" data-exact-visit="10" id="t1"><header><h1>Favorites of everyone</h1></header></div>
      <div navigationKey="11" data-exact-visit="11" id="t2"><header><h2>Favorite</h2></header></div>
      <div navigationKey="12" data-exact-visit="12" id="t3"><header><button id="back" data-exact-on="press">Mine</button><h2 role="heading" data-exact-text>Own</h2></header></div>
    </div>
    <div role="tablist"><button role="tab" aria-controls="p1">People</button><button role="tab" aria-controls="p2">Favorites</button></div>
  </main>
</div>
<script type="module">
  import { navigation } from './navigation.js';
  const root = document.getElementById('exact-root'), nav = document.getElementById('nav');
  window.calls = []; window.heard = false;
  navigation.connect(root, location => { calls.push('navigate ' + location); return heard; }, line => calls.push('log ' + line), id => calls.push('host back ' + id));
  for (const id of ['r3', 't3']) document.querySelector('#' + id + ' #back').addEventListener('click', () => calls.push('pressed ' + id));
  window.select = key => { nav.setAttribute('navigationKey', key); navigation.project(root, () => {}); };
  window.backs = () => [...document.querySelectorAll('header')].map(h => { const b = h.shadowRoot?.querySelector('button'); return b && !b.hidden ? h.parentElement.id + ':' + b.textContent + '|' + b.getAttribute('aria-label') : null; }).filter(Boolean);
  window.press = id => document.querySelector('#' + id + ' > header').shadowRoot.querySelector('button').click();
  select('2');
  window.ready = true;
</script>`;

/** The page (`html`) in headless Chrome: `test(evaluate, call)` with its `Runtime.evaluate` and its CDP session. */
async function inChrome(test, html = page) {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(html); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(readFileSync(resolve(WEB, 'navigation.js')));
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,900'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    // The light look these checks expect, in whatever appearance this machine has; no motion, as the helpers remove a
    // route by hand and do not pass over a sheet that is still sliding away (neutral-look.test.mjs holds the motion).
    await call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }, { name: 'prefers-reduced-motion', value: 'reduce' }] });
    const evaluate = async (expression) => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    await test(evaluate, call, cdp);
  } finally {
    await suite.close();
    server.close();
  }
}

/** How many times Chrome laid the page out while `expression` ran, from a trace of it. */
async function layoutsDuring(evaluate, call, cdp, expression) {
  const events = [];
  let complete;
  const ended = new Promise(resolve => { complete = resolve; });
  const listener = message => {
    if (message.method === 'Tracing.dataCollected') events.push(...message.params.value);
    if (message.method === 'Tracing.tracingComplete') complete();
  };
  cdp.listeners.push(listener);
  try {
    await call('Tracing.start', { categories: 'devtools.timeline,blink.user_timing', transferMode: 'ReportEvents' });
    await evaluate(`performance.mark('traced-start'); ${expression}; performance.mark('traced-end')`);
    await call('Tracing.end');
    await ended;
  } finally { cdp.listeners.splice(cdp.listeners.indexOf(listener), 1); }
  const start = events.find(e => e.name === 'traced-start'), end = events.find(e => e.name === 'traced-end');
  if (!start || !end) throw new Error('the trace holds no mark for the traced expression');
  return events.filter(e => e.name === 'Layout' && e.pid === start.pid && e.tid === start.tid && e.ts >= start.ts && e.ts < end.ts).length;
}

check('a pushed route draws Back at its app bar\'s leading edge, and goes back as the browser\'s Back does', () => inChrome(async (evaluate, call) => {
  // Pushed routes only: neither stack's root nor the sheet. The words are "Back", named for the route beneath, or the
  // control's, which a header holding it does not show.
  expect(await evaluate('backs()')).toEqual(['r2:Back|Back to People', 'r3:Done|Done', 't2:Back|Back to Favorites of everyone', 't3:Mine|Mine']);
  expect(await evaluate(`['r3', 't3'].map(id => document.querySelector('#' + id + ' #back').getClientRects().length)`)).toEqual([1, 0]);
  // A disabled control is no way back, as iOS hides its Back button; enabled again, it is.
  expect(await evaluate(`document.querySelector('#r3 #back').disabled = true; select('2'); backs()`)).toEqual(['r2:Back|Back to People', 't2:Back|Back to Favorites of everyone', 't3:Mine|Mine']);
  expect(await evaluate(`document.querySelector('#r3 #back').disabled = false; select('2'); backs().length`)).toBe(4);
  // Until the page is interactive the wasm glue disables every control (`aria-busy`), which is not the author's.
  expect(await evaluate(`const busy = document.getElementById('exact-root'); busy.setAttribute('aria-busy', 'true'); document.querySelector('#r3 #back').disabled = true; select('2'); const n = backs().length; busy.removeAttribute('aria-busy'); document.querySelector('#r3 #back').disabled = false; n`)).toBe(4);
  // The renderer's children stay its own: the button is the header's shadow root's, before its slot, at the leading edge.
  expect(await evaluate(`[document.querySelector('#r2 > header').children.length, document.querySelector('#r2 > header').shadowRoot.querySelector('button').getBoundingClientRect().right <= document.getElementById('title2').getBoundingClientRect().left]`)).toEqual([1, true]);
  // It is in the bar's label ink, as a web app's Back is, not the accent UIKit tints its Back with.
  expect(await evaluate(`[getComputedStyle(document.querySelector('#r2 > header').shadowRoot.querySelector('button')).color === getComputedStyle(document.getElementById('ink')).color, getComputedStyle(document.getElementById('accent')).color === getComputedStyle(document.getElementById('ink')).color]`)).toEqual([true, false]);

  // Keyboard: the first Tab stop of the shown route; Enter goes back (the runner's own, with no entry beneath known).
  await evaluate('document.activeElement.blur()');
  await call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
  expect(await evaluate(`[document.activeElement.parentElement.id, document.activeElement.shadowRoot?.activeElement?.textContent]`)).toEqual(['r2', 'Back']);
  await call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
  expect(await evaluate('calls.splice(0)')).toEqual(['host back 2']);
  // With the entry beneath in the history, Back is the root's `navigate` with its location, as the browser's Back
  // (`popped`); unheard, the runner's own.
  expect(await evaluate(`(async () => { const { navigation } = await import('./navigation.js'); navigation.apply({ top: 1, url: '/', removed: [] }); navigation.apply({ top: 2, url: '/people/ada', removed: [] }); heard = true; press('r2'); heard = false; press('r2'); return calls.splice(0); })()`))
    .toEqual(['navigate /', 'navigate /', 'host back 2']);
  // A control elsewhere in the route is what Back presses; only the shown route's Back acts.
  expect(await evaluate(`select('3'); press('r3'); press('r2'); calls.splice(0)`)).toEqual(['pressed r3']);
  // So is one the header holds and does not show.
  expect(await evaluate(`select('12'); press('t3'); calls.splice(0)`)).toEqual(['pressed t3']);
}), 60000);

// A browser without `:popover-open` (Safari 16, Firefox 124) throws on a selector that names it and presents a popover
// route as a sheet; Escape still closes a sheet there (LLP 1123 D17)
const unknownPopoverOpen = `<script>
  for (const proto of [Document.prototype, Element.prototype]) for (const name of ['querySelector', 'querySelectorAll']) {
    const own = proto[name];
    proto[name] = function (selector) { if (String(selector).includes(':popover-open')) throw new DOMException(selector, 'SyntaxError'); return own.call(this, selector); };
  }
  const supports = CSS.supports.bind(CSS);
  CSS.supports = (...args) => String(args[0]).includes(':popover-open') ? false : supports(...args);
</script>`;
check('Escape closes a sheet in a browser that does not know :popover-open', () => inChrome(async (evaluate, call) => {
  await evaluate(`document.querySelector('#r4 #back').addEventListener('click', () => calls.push('pressed r4')); select('4'); calls.splice(0)`);
  await call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  expect(await evaluate('calls.splice(0)')).toEqual(['pressed r4']);
}, page.replace('<script type="module">', unknownPopoverOpen + '<script type="module">')), 60000);

check('Escape closes a sheet as its Cancel does; with no Cancel the root names, as the app bar\'s Back does', () => inChrome(async (evaluate, call) => {
  const escape = async () => {
    await call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    return evaluate('calls.splice(0)');
  };
  await evaluate(`document.querySelector('#r4 #back').addEventListener('click', () => calls.push('pressed r4')); select('4'); calls.splice(0)`);
  expect(await escape()).toEqual(['pressed r4']);
  // While an input method composes text in a field of the sheet, Escape is the input method's: it cancels the
  // composition and the sheet stays, as AppKit and UIKit give a composing field every key. Composition over, it closes.
  await evaluate(`{ const field = document.createElement('input'); field.id = 'field'; document.getElementById('r4').append(field); field.focus(); }`);
  await call('Input.imeSetComposition', { text: 'にほん', selectionStart: 3, selectionEnd: 3 });
  expect(await escape()).toEqual([]);
  await call('Input.imeSetComposition', { text: '', selectionStart: 0, selectionEnd: 0 });
  expect(await escape()).toEqual(['pressed r4']);
  // WebKit ends a composition before the keydown of the key that ended it, which then says so only by keyCode 229.
  expect(await evaluate(`document.getElementById('field').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', keyCode: 229, bubbles: true, cancelable: true })); calls.splice(0)`)).toEqual([]);
  await evaluate(`document.getElementById('field').remove()`);
  // It presses a Cancel in the sheet header's closed menu too, as iOS presses the control wherever it is.
  await evaluate(`{ const menu = document.createElement('div'); menu.popover = 'manual'; document.querySelector('#r4 > header').append(menu); menu.append(document.querySelector('#r4 #back')); } select('4')`);
  expect(await escape()).toEqual(['pressed r4']);
  // A Cancel whose id the root does not name (LLP 1129's probe): the runner's own back, as iOS's swipe down takes it.
  await evaluate(`document.querySelector('#r4 #back').id = 'cancel'; select('4')`);
  expect(await escape()).toEqual(['host back 4']);
  // The innermost shown sheet is the one Escape closes, and one that closes only by its own buttons stays: a sheet
  // inside it that says `closedby="none"` is not passed over for this one.
  await evaluate(`document.getElementById('r4').insertAdjacentHTML('beforeend', '<main id="inner" navigationKey="31" navigationBack="back"><div navigationKey="30"></div><div navigationKey="31" navigationPresentation="modal" closedby="none"></div></main>'); select('4')`);
  expect(await escape()).toEqual([]);
  await evaluate(`document.getElementById('inner').remove(); select('4')`);
  // A sheet that is not shown is passed over for the one that is.
  await evaluate(`document.getElementById('r4').insertAdjacentHTML('beforeend', '<div id="hidden" style="visibility:hidden"><main navigationKey="51" navigationBack="back"><div navigationKey="50"></div><div navigationKey="51" navigationPresentation="modal"></div></main></div>'); select('4')`);
  expect(await escape()).toEqual(['host back 4']);
  await evaluate(`document.getElementById('hidden').remove(); select('4')`);
  // Nor an inert one.
  await evaluate(`nav.inert = true`);
  expect(await escape()).toEqual([]);
  await evaluate(`nav.inert = false; document.getElementById('r4').setAttribute('closedby', 'none'); select('4')`);
  expect(await escape()).toEqual([]);
  // A sheet with nothing beneath it is closed by its named control.
  await evaluate(`select('2'); document.getElementById('exact-root').insertAdjacentHTML('beforeend', '<main navigationKey="40" navigationBack="back"><div navigationKey="40" navigationPresentation="fullscreen"><button id="back">Close</button></div></main>'); document.querySelector('[navigationKey="40"] > #back').addEventListener('click', () => calls.push('pressed 40'))`);
  expect(await escape()).toEqual(['pressed 40']);
}), 60000);

check('a block link of text is in the accent and points; the author\'s look wins', () => inChrome(async (evaluate) => {
  // A link of text (or a symbol and text) is in the accent, the app's when it names one; an authored colour, a row
  // inside it, a role or a buttonStyle keeps the author's look; an inline run keeps its LinkText row. Every link points.
  // (The page's accent is the look's: the browser's own hue, fitted to read as text. Each engine words it its own way.)
  // An `href` that turns out empty is not written (LLP 1115 §3): that `<a>` is no link, so it does not point and is not
  // in the accent; the run's `inherit` is the compiler's row for an empty value.
  const accent = await evaluate(`getComputedStyle(document.getElementById('accent')).color`);
  expect(['rgb(1, 2, 3)', 'rgb(0, 0, 0)', 'rgba(0, 0, 0, 0)'].includes(accent)).toBe(false);
  expect(await evaluate(`['l-text', 'l-symbol', 'l-authored', 'l-row', 'l-role', 'l-style', 'l-accent', 'l-run', 'l-plain', 'l-blank'].map(id => { const s = getComputedStyle(document.getElementById(id)); return id + ' ' + s.color + ' ' + s.cursor + ' ' + s.display + ' ' + s.textDecorationLine; })`)).toEqual([
    `l-text ${accent} pointer block none`,
    `l-symbol ${accent} pointer block none`,
    'l-authored rgb(204, 0, 0) pointer block none',
    'l-row rgb(1, 2, 3) pointer block none',
    'l-role rgb(1, 2, 3) pointer block none',
    'l-style rgb(1, 2, 3) pointer block none',
    'l-accent rgb(10, 20, 30) pointer block none',
    'l-run rgb(0, 0, 238) pointer inline none',
    'l-plain rgb(1, 2, 3) auto inline none',
    'l-blank rgb(1, 2, 3) auto block none',
  ]);
}), 60000);

// A stack whose root route is keyed by a name, not its visit id, as the list-detail pattern keys its list
// (`navigationKey="items"`), over a stand-in runner: each visit a route, each change the router's op, the runner's own
// `back` (`host back`) popping the selected top, and a `navigate` handler, when heard, `go` to the location. With
// `byVisit` the root names the visit at the stack's root too (`${top(nav).id}`), which no route carries.
const keyed = '<title>Starter</title>' + page.match(/<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root"><main id="nav" navigationKey="items" navigationBack="back" style="display:block">
  <div navigationKey="items"><header><h1>Items</h1></header></div>
</main></div>
<script type="module">
  import { navigation } from './navigation.js';
  const root = document.getElementById('exact-root'), nav = document.getElementById('nav');
  window.calls = []; window.heard = false; window.byVisit = false; window.stack = [[0, '/']];
  // traversal: the Back or Forward a delivery answers, whose own change names it (history.js applied)
  // remade: the runner's own go made the entry's dropped visit again, which its receipt says (LLP 1038 §3)
  const show = window.show = (removed, traversal, remade = false) => {
    const [top, url] = stack.at(-1);
    nav.setAttribute('navigationKey', stack.length === 1 && !byVisit ? 'items' : String(top));
    const traversed = remade && traversal?.visit != null ? { delivery: traversal.delivery, top, rebound: [[traversal.visit, top]] } : undefined;
    navigation.project(root, line => calls.push('log ' + line)); navigation.apply({ top, url, removed, visits: stack.map(visit => [...visit]), roots: [stack[0][0]], tab: 'items', delivery: traversal?.delivery, traversed });
  };
  window.pop = traversal => { const [id] = stack.pop(); nav.lastElementChild.remove(); show([id], traversal); };
  window.push = (id, url, sheet = false, traversal, remade = false) => {
    const route = document.createElement('div');
    route.setAttribute('navigationKey', String(id));
    route.setAttribute('data-exact-visit', String(id));
    if (sheet) { route.setAttribute('navigationPresentation', 'modal'); route.innerHTML = '<header><button id="back">Cancel</button><h2>New</h2></header>'; }
    else route.innerHTML = '<header><h2>' + url + '</h2></header>';
    route.querySelector('#back')?.addEventListener('click', e => { calls.push('pressed ' + id); pop(e.exactTraversal); });
    nav.append(route); stack.push([id, url]); show([], traversal, remade);
  };
  navigation.connect(root, (location, traversal) => {
    calls.push('navigate ' + location);
    if (heard) while (stack.length > 1 && stack.at(-1)[1] !== location) pop(traversal);
    return heard;
  }, line => calls.push('log ' + line), (id, traversal) => { calls.push('host back ' + id); if (stack.length > 1 && stack.at(-1)[0] === id) pop(traversal); },
  // The runner's own go: to a location in the stack, else a push; window.lost names a location no route matches.
  (location, traversal) => {
    calls.push('host go ' + location);
    if (location === window.lost) return;
    if (stack.some(([, url]) => url === location)) while (stack.at(-1)[1] !== location) pop(traversal); else push(100 + stack.length, location, false, traversal, true);
  });
  show([]);
  // The browser's Back (Forward, or any number of entries), after the popstates it causes (a restored entry is a second).
  window.back = (pops = 1, by = -1) => new Promise(ok => {
    const heardPop = () => { if (--pops === 0) { removeEventListener('popstate', heardPop); ok([calls.splice(0), location.pathname, stack.length]); } };
    addEventListener('popstate', heardPop); history.go(by);
  });
  window.ready = true;
</script>`;

check('the browser\'s Back with no navigate handler is the router\'s own restore, however the routes are keyed', () => inChrome(async (evaluate) => {
  // The route beneath is keyed "items", not visit 0: unheard, Back one entry down is the router's, the runner's own `go`
  // to the entry's location with its stamp (LLP 1038 D7), accepted where it landed.
  expect(await evaluate(`push(1, '/item/1'); back()`)).toEqual([['navigate /', 'host go /'], '/', 1]);
  // A `navigate` handler still wins: it is the Back, and the runner does nothing of its own.
  expect(await evaluate(`heard = true; push(2, '/item/2'); back().finally(() => { heard = false; })`)).toEqual([['navigate /'], '/', 1]);
  // A sheet's Back control is what Back presses, before the root's `navigate`, as iOS presses it wherever it is: in the
  // sheet header's closed menu too.
  expect(await evaluate(`push(3, '/add', true); back()`)).toEqual([['pressed 3'], '/', 1]);
  expect(await evaluate(`push(5, '/add', true); { const header = document.querySelector('[navigationKey="5"] > header'), menu = document.createElement('div'); menu.popover = 'manual'; header.append(menu); menu.append(header.querySelector('#back')); } back()`))
    .toEqual([['pressed 5'], '/', 1]);
  // A disabled one refuses, and the entry is restored.
  expect(await evaluate(`push(4, '/add', true); document.querySelector('[navigationKey="4"] #back').disabled = true; back(2)`))
    .toEqual([['log history: Back refused: its id="back" control is disabled or inert; restoring the entry'], '/add', 2]);
}, keyed), 60000);

check('the browser\'s Forward with no navigate handler is the runner\'s own go', () => inChrome(async (evaluate) => {
  // LLP 1115.000 D4.3. Back pops two pushed routes, one entry at a time; Forward then re-pushes each: unheard, the
  // runner's own `go` to the entry's location, accepted where it landed (no restoring traversal, nothing refused).
  await evaluate(`push(1, '/item/1'); push(2, '/item/1/more'); back()`);
  expect(await evaluate('back()')).toEqual([['navigate /', 'host go /'], '/', 1]);
  expect(await evaluate('back(1, 1)')).toEqual([['navigate /item/1', 'host go /item/1'], '/item/1', 2]);
  expect(await evaluate('back(1, 1)')).toEqual([['navigate /item/1/more', 'host go /item/1/more'], '/item/1/more', 3]);
  // Two entries back at once is not "the route beneath": the runner's `go` to that location, which pops to it.
  expect(await evaluate('back(1, -2)')).toEqual([['navigate /', 'host go /'], '/', 1]);
}, keyed), 60000);

check('Forward to a location the runner\'s own go refuses restores the entry', () => inChrome(async (evaluate) => {
  expect(await evaluate(`push(1, '/item/1'); back()`)).toEqual([['navigate /', 'host go /'], '/', 1]);
  expect(await evaluate(`lost = '/item/1'; back(2, 1)`)).toEqual([['navigate /item/1', 'host go /item/1',
    'log history: navigate "/item/1" refused: the navigation root has no navigate handler (navigate=…), and the runner\'s own go there committed no router change; restoring the entry'], '/', 1]);
}, keyed), 60000);

check('the page\'s title follows the route: the head\'s, else the route header\'s heading, else the app\'s name', () => inChrome(async (evaluate) => {
  // LLP 1115.000 D4.1. The selected route's header's heading, at the root, on a pushed route and on a sheet; back again.
  expect(await evaluate('document.title')).toBe('Items');
  expect(await evaluate(`push(1, '/item/1'); document.title`)).toBe('/item/1');
  expect(await evaluate(`push(2, '/add', true); document.title`)).toBe('New');
  expect(await evaluate(`pop(); pop(); document.title`)).toBe('Items');
  // A route whose header has no heading is the app's name: the page's own title, before any route's.
  expect(await evaluate(`push(3, '/bare'); document.querySelector('[navigationKey="3"] h2').remove(); show([]); document.title`)).toBe('Starter');
  // An authored head's title wins on every route, as each target's head writer passes it; without it the route's is back.
  expect(await evaluate(`(async () => { const { pageTitle } = await import('./navigation.js'); pageTitle('From the head'); const said = [document.title]; pop(); said.push(document.title); pageTitle(null); return [...said, document.title]; })()`))
    .toEqual(['From the head', 'From the head', 'Items']);
}, keyed), 60000);

check('a closed sheet or a popped screen leaves the route beneath it live when the root names no route there', () => inChrome(async (evaluate) => {
  // The root names visit 0, which no route carries (chat-rooms in bake-off round 6): nothing is projected at first.
  const beneath = `(r => [r.inert, r.style.visibility, r.hasAttribute('data-exact-covered')])(document.querySelector('[navigationKey="items"]'))`;
  expect(await evaluate(`byVisit = true; show([]); calls.splice(0); ${beneath}`)).toEqual([false, '', false]);
  // A sheet covers it, shown and inert; Cancel closes the sheet and the route beneath is live again, not left inert.
  expect(await evaluate(`push(1, '/add', true); ${beneath}`)).toEqual([true, '', true]);
  expect(await evaluate(`document.querySelector('[navigationKey="1"] #back').click(); ${beneath}`)).toEqual([false, '', false]);
  // A pushed screen hides it; popped, it shows again.
  expect(await evaluate(`push(2, '/item/2'); ${beneath}`)).toEqual([true, 'hidden', false]);
  expect(await evaluate(`pop(); ${beneath}`)).toEqual([false, '', false]);
  // The key that names no route is still a refusal, journaled each time the root comes back to it.
  const refusal = 'log navigationKey "0" matches no route among the root\'s children or those of the tabpanels its tablist names; the stack is unchanged';
  expect(await evaluate(`calls.filter(c => c.startsWith('log '))`)).toEqual([refusal, refusal]);
}, keyed), 60000);

check('the bar says its own word, "Back", only on a page in English; elsewhere the arrow alone, named by the title beneath', () => inChrome(async (evaluate) => {
  // LLP 1115.000 D4.14. No `lang` reads as English, as every app here is until it says otherwise.
  const english = ['r2:Back|Back to People', 'r3:Done|Done', 't2:Back|Back to Favorites of everyone', 't3:Mine|Mine'];
  expect(await evaluate('backs()')).toEqual(english);
  // In another language the Back control's words stay and are its name; the bar's word is not said, so with no
  // control the arrow is alone, named by the title beneath, as it is in English after "Back to".
  expect(await evaluate(`document.documentElement.lang = 'de'; select('2'); backs()`)).toEqual(['r2:|People', 'r3:Done|Done', 't2:|Favorites of everyone', 't3:Mine|Mine']);
  expect(await evaluate(`(b => [b.lastChild.hidden, b.hidden])(document.querySelector('#t2 > header').shadowRoot.querySelector('button'))`)).toEqual([true, false]);
  for (const lang of ['en-GB', 'EN', '']) expect([lang, await evaluate(`document.documentElement.lang = ${JSON.stringify(lang)}; select('2'); backs()`)]).toEqual([lang, english]);
}), 60000);

// LLP 1115.000 D4.8: a sheet whose header holds its heading and buttons is a web dialog: the title at the start of its
// top, the buttons its actions at the end of its foot in the order written, whatever flow its author gave the header
// (an iOS bar's). Any other header stays a bar, its title leading, and so does a page's. Buttons 60 px wide, so the
// edges are exact.
const bars = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0] + `<div id="exact-root">
  ${[
    ['s1', 'modal', '', '', '<button id="s1-cancel">Cancel</button>', '<button id="s1-save">Save</button>'],
    ['s2', 'modal', 'data-exact-said="justify-content"', 'justify-content:space-between', '<button id="s2-cancel">Cancel</button>', ''],
    ['s3', 'modal', '', '', '', ''],
    ['s4', 'modal', '', '', '<button>Back</button>', '<input aria-label="Search">'],
    ['s5', 'modal', '', '', '', '<button id="s5-close" aria-label="Close" data-button-style="plain"><img alt="" data-symbol-source="symbol:close"></button>'],
    ['p1', null, '', '', '<button>Back</button>', ''],
  ].map(([id, how, mark, flow, before, after]) => `<div navigationKey="${id}" id="${id}"${how ? ` navigationPresentation="${how}"` : ''} style="display:flex;flex-direction:column">
    <header style="display:flex;align-items:center;padding:8px 16px;${flow}" ${mark}>${before.replace('<button', '<button style="flex:none;width:60px"')}<h2 id="${id}-title">Create an event</h2>${after.replace('<button', '<button style="flex:none;width:60px"')}</header><div style="height:100px"><input id="${id}-field" aria-label="Field"></div></div>`).join('\n  ')}
</div>
<script type="module">
  import { syncDialogFrame } from './navigation.js';
  for (const el of document.querySelectorAll('[navigationKey]')) syncDialogFrame(el);
  // Where each part is in the route: a title by its words, which its padding moves, a button by its box.
  window.place = id => {
    const r = document.getElementById(id).getBoundingClientRect(), range = document.createRange();
    const b = el => {
      const n = document.getElementById(el);
      if (!n) return undefined;
      if (n.localName === 'h2') range.selectNodeContents(n);
      const e = (n.localName === 'h2' ? range : n).getBoundingClientRect();
      return { left: Math.round(e.left - r.left), right: Math.round(r.right - e.right), top: Math.round(e.top - r.top), bottom: Math.round(e.bottom - r.top) };
    };
    return { title: b(id + '-title'), cancel: b(id + '-cancel'), save: b(id + '-save'), close: b(id + '-close') };
  };
  window.ready = true;
</script>`;

check('a sheet\'s header is a dialog\'s title and actions; any other stays a bar, its title leading', () => inChrome(async (evaluate, call) => {
  // Cancel then Save at the foot's end, under the content; the title's words at the top's start.
  const s1 = await evaluate(`place('s1')`);
  expect([s1.title.left, s1.title.top]).toEqual([24, 24]);
  expect(s1.save.right).toBe(24);
  expect(s1.cancel.right).toBe(24 + 60 + 8);
  expect(s1.cancel.top).toBeGreaterThan(s1.title.bottom + 100);
  expect(s1.cancel.top).toBe(s1.save.top);
  // A header its author laid out as an iOS bar (`space-between`) is a dialog all the same.
  const s2 = await evaluate(`place('s2')`);
  expect([s2.title.left, s2.cancel.right, s2.cancel.top > s2.title.bottom + 100]).toEqual([24, 24, true]);
  // No buttons, or something beside them that is no button: a bar, its title leading.
  expect((await evaluate(`place('s3')`)).title.left).toBe(16);
  expect((await evaluate(`place('s4')`)).title.left).toBe(16 + 60);
  expect((await evaluate(`place('p1')`)).title.left).toBe(16 + 60);
  // A close symbol after the title is a web dialog's close button: at the top's end, still a symbol.
  const s5 = await evaluate(`[place('s5'), getComputedStyle(document.querySelector('#s5-close > img')).display, getComputedStyle(document.getElementById('s5-close'), '::after').content]`);
  expect([s5[0].title.left, s5[0].close.top, s5[0].close.right, s5[1], s5[2]]).toEqual([24, 12, 12, 'block', 'none']);
  // The keyboard reaches the actions after the content, as it sees them (Chrome's `reading-order`).
  await evaluate(`document.getElementById('s1-field').focus()`);
  await call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
  expect(await evaluate('document.activeElement.id')).toBe('s1-cancel');
}, bars), 60000);

check('an app bar Back control remains live inside a modal beneath an inert ancestor', () => inChrome(async evaluate => {
  await evaluate(`
    const nav = document.getElementById('nav'), dialog = document.createElement('dialog');
    nav.before(dialog); dialog.append(nav); dialog.showModal();
    document.getElementById('exact-root').inert = true;
    select('3');
  `);
  expect(await evaluate(`press('r3'); calls.splice(0)`)).toEqual(['pressed r3']);
  expect(await evaluate(`document.querySelector('#r3 #back').inert = true; press('r3'); calls.splice(0)`))
    .toEqual(['log app bar: Back refused: its id="back" control is disabled or inert']);
  expect(await evaluate(`document.querySelector('#r3 #back').inert = false; document.querySelector('dialog').inert = true; press('r3'); calls.splice(0)`))
    .toEqual(['log app bar: Back refused: its id="back" control is disabled or inert']);
}), 60000);

// Focus leaves a route the projection hides, and the blur handler commits: `leave(key, change)` shows route `key`
// from the focused field's route, the handler making `change` and projecting it as a commit does.
const leaving = page.match(/^<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root">
  <main id="nav" navigationKey="4" navigationBack="back">
    <section navigationKey="1" id="under">Underneath</section>
    <section navigationKey="2" id="cover" navigationPresentation="fullscreen">Cover</section>
    <section navigationKey="3" id="detail"><header style="display:none"><button id="back" data-exact-on="press">Go Back</button><h2 role="heading" data-exact-text>Detail</h2></header></section>
    <section navigationKey="4"><input id="field"></section>
  </main>
</div>
<script type="module">
  import { navigation } from './navigation.js';
  const root = document.getElementById('exact-root'), nav = document.getElementById('nav'), field = document.getElementById('field');
  navigation.connect(root, () => false, () => {});
  const project = () => navigation.project(root, () => {});
  window.leave = (key, change) => {
    nav.setAttribute('navigationKey', '4'); project(); field.focus();
    field.onblur = () => { change(); project(); };
    nav.setAttribute('navigationKey', key); project();
    return document.activeElement === document.body;
  };
  project();
  window.ready = true;
</script>`;

check('a commit made as focus leaves a hidden route keeps its projection', () => inChrome(async evaluate => {
  // The handler writes a full-screen route's background, so the page beneath it shows.
  const beneath = await evaluate(`[leave('2', () => { document.getElementById('cover').style.backgroundColor = 'rgba(255, 0, 0, .5)'; }), getComputedStyle(document.getElementById('under')).visibility]`);
  // The handler shows the header that holds the route's Back, so the bar draws Back and hides the author's.
  const backs = await evaluate(`[leave('3', () => { document.querySelector('#detail > header').style.display = 'flex'; }),
    ...[document.querySelector('#detail > header').shadowRoot?.querySelector('button'), document.getElementById('back')].map(b => !!b?.checkVisibility({ visibilityProperty: true }))]`);
  // The handler goes on to another route, which is the one shown.
  const onward = await evaluate(`[leave('2', () => document.getElementById('nav').setAttribute('navigationKey', '1')),
    getComputedStyle(document.getElementById('cover')).visibility, document.getElementById('under').inert]`);
  expect([beneath, backs, onward]).toEqual([[true, 'visible'], [true, true, false], [true, 'hidden', false]]);
}, leaving), 60000);

// A route that says `navigationBar="transparent"` lays its bar over its top, clear, as iOS draws the bar's scroll-edge
// appearance: its content starts under the bar and reads the bar's height in its top inset, and the bar's ground and
// line come while its scroller's content is under it. A header drawn as written keeps its place.
const clear = page.match(/^<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root">
  <main id="nav" navigationKey="2" navigationBack="back" style="display:block;position:relative;height:600px">
    <div navigationKey="1"><header><h1>Photos</h1></header></div>
    <div navigationKey="2" id="photo" data-navigationbar="transparent" style="position:absolute;inset:0;display:flex;flex-direction:column">
      <header style="display:flex;align-items:center"><h2>Photo</h2></header>
      <div id="scroller" style="flex:1;min-height:0;overflow-y:auto"><div style="height:1600px"></div></div>
      <span id="below" style="position:absolute;top:var(--exact-safe-area-inset-top)"></span>
    </div>
  </main>
</div>
<script type="module">
  import { navigation, treeWatch } from './navigation.js';
  const root = document.getElementById('exact-root');
  navigation.connect(root, () => false, () => {});
  window.project = () => navigation.project(root, () => {});
  // The generation of the host's tree (navigation/watch.js), which the passes after a commit compare.
  window.generation = () => treeWatch(root).generation();
  window.look = () => {
    const header = document.querySelector('#photo > header'), style = getComputedStyle(header), top = document.getElementById('photo').getBoundingClientRect().top;
    return { ground: style.backgroundColor, line: style.borderBottomColor, header: header.getBoundingClientRect().height, content: document.getElementById('scroller').getBoundingClientRect().top - top, below: document.getElementById('below').getBoundingClientRect().top - top };
  };
  window.scrolled = (y) => new Promise((done) => { document.getElementById('scroller').scrollTop = y; requestAnimationFrame(() => requestAnimationFrame(() => done(look()))); });
  project();
  window.ready = true;
</script>`;

// The focus's arrival and picture discovery skip a commit whose tree is as the last one left it (#3718), and every
// commit projects. Measuring a clear bar in the frame after a projection writes what its route and header already
// have, which changes nothing.
check('a clear bar measured after each projection leaves the tree as it was', () => inChrome(async (evaluate) => {
  expect(await evaluate(`(async () => {
    const frames = () => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    for (let i = 0; i < 2; i++) { project(); await frames(); }
    const at = generation();
    for (let i = 0; i < 5; i++) { project(); await frames(); }
    return [generation() - at, document.querySelector('#photo > header').getAttribute('data-exact-clear')];
  })()`)).toEqual([0, '']);
}, clear), 60000);

// A root whose tabs share a Back control in no route, after a pushed route that carries the control's id itself, and
// a form among the root's own elements whose controls shadow the form's `children` and `getAttribute`.
const shared = page.match(/^<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root">
  <main id="nav" navigationKey="2" navigationBack="back" style="display:block">
    <form id="form"><input name="children"><input name="getAttribute"></form>
    <div role="tabpanel" id="p1">
      <div navigationKey="1" data-exact-visit="1" id="r1"><header><h1>Chats</h1></header></div>
      <section navigationKey="2" data-exact-visit="2" id="back"><header><h2>Chat</h2></header><p>Body</p></section>
    </div>
    <div role="tabpanel" id="p2"><div navigationKey="10" data-exact-visit="10" id="t1"><header><h1>Other</h1></header></div></div>
    <div role="tablist"><button role="tab" aria-controls="p1">Chats</button><button role="tab" aria-controls="p2">Other</button></div>
    <footer><button id="back" data-t="shared">Back</button></footer>
  </main>
</div>
<script type="module">
  import { navigation, panelsOf, routeScroller } from './navigation.js';
  const root = document.getElementById('exact-root'), nav = document.getElementById('nav');
  window.routeScroller = routeScroller;
  window.calls = [];
  // Each query for an id over a box that holds the route, which reads every row such a box holds.
  window.queries = [];
  const contains = Node.prototype.contains, body = document.querySelector('section > p');
  for (const proto of [Element.prototype, Document.prototype]) for (const name of ['querySelector', 'querySelectorAll']) {
    const own = proto[name];
    proto[name] = function (selector) { if (String(selector).includes('id=') && contains.call(this, body)) queries.push(selector); return own.call(this, selector); };
  }
  navigation.connect(root, () => false, line => calls.push('log ' + line), id => calls.push('host back ' + id));
  document.querySelector('[data-t="shared"]').addEventListener('click', () => calls.push('pressed shared'));
  document.getElementById('back').addEventListener('click', event => { if (event.target === event.currentTarget) calls.push('pressed route'); });
  window.project = () => navigation.project(root, () => {});
  window.panels = () => panelsOf(nav).map(panel => panel.id);
  window.press = () => document.querySelector('section > header').shadowRoot.querySelector('button').click();
  window.ready = true;
</script>`;

// A route's Back control is the first in it with the root's name, else the first in the document in no route (LLP
// 1035.001 D1), and its named scroller the first in it that scrolls, neither the route itself. Each is found among the
// document's elements with the id (#3718), not by a query over the route and the document on each projection; and
// the tab walk reads a form as any element.
check('a shared Back control is pressed though the route itself carries its id, found with no query', () => inChrome(async (evaluate) => {
  expect(await evaluate(`(() => {
    project();
    queries.length = 0;
    for (let i = 0; i < 3; i++) project();
    const projected = queries.splice(0);
    press();
    const route = document.getElementById('t1');
    route.setAttribute('data-navigationscroll', 't1');
    route.style.overflowY = 'auto';
    const alone = routeScroller(route);
    const inner = route.appendChild(Object.assign(document.createElement('div'), { id: 't1' }));
    inner.style.overflowY = 'auto';
    // A route rendered as a <form> with an input shadowing contains still resolves Back and its scroller.
    const formRoute = document.createElement('form');
    formRoute.setAttribute('navigationKey', '3');
    formRoute.setAttribute('data-exact-visit', '3');
    formRoute.setAttribute('data-navigationscroll', 'feed');
    formRoute.innerHTML = '<header><h2>Form</h2></header><input name="contains"><button id="back" type="button">Back</button><div id="feed" style="overflow-y:auto"></div>';
    formRoute.querySelector('#back').addEventListener('click', () => calls.push('pressed form'));
    document.getElementById('p1').append(formRoute);
    nav.setAttribute('navigationKey', '3');
    project();
    formRoute.querySelector('header').shadowRoot.querySelector('button').click();
    const formScroller = routeScroller(formRoute) === formRoute.querySelector('#feed');
    return { panels: panels(), projected, calls: calls.splice(0), scroller: [alone, routeScroller(route) === inner, formScroller] };
  })()`)).toEqual({ panels: ['p1', 'p2'], projected: [], calls: ['pressed shared', 'pressed form'], scroller: [null, true, true] });
}, shared), 60000);

// With a top inset of 47 a route's bar holds the band: its box starts at the route's top, and its title and Back
// stand below 47. What follows an opaque bar starts at the bar's bottom and still reads 47. What follows a transparent
// one starts at the route's top and reads the bar's height, 47 more than at a zero inset, and the scrolled bar's
// ground covers the band. Where an author's padding leaves the bar shorter than the band, what follows reads the band.
// A header drawn as written pads by nothing of the shell's, and a sheet's bar, the bar of a route that says
// `navigationBar="none"` and the bar of a route the browser shows as a popover pad by no band.
check('a route\'s bar, opaque or transparent, holds the window\'s top inset', () => inChrome(async (evaluate, call) => {
  const setInsets = top => call('Emulation.setSafeAreaInsetsOverride', { insets: { top, right: 16, bottom: 34, left: 24 } });
  const measure = (scrollTop = 0) => evaluate(`(async () => {
    const layout = await scrolled(${scrollTop});
    const route = document.getElementById('photo'), header = route.querySelector('header');
    const routeTop = route.getBoundingClientRect().top;
    return {
      ...layout,
      band: parseFloat(getComputedStyle(route).getPropertyValue('--exact-safe-area-inset-top')),
      barTop: header.getBoundingClientRect().top - routeTop,
      barBottom: header.getBoundingClientRect().bottom - routeTop,
      titleTop: header.querySelector('h2').getBoundingClientRect().top - routeTop,
      backTop: header.shadowRoot.querySelector('button').getBoundingClientRect().top - routeTop,
    };
  })()`);
  await setInsets(0);
  const zero = await measure();
  expect(zero.band).toBe(0);
  expect(zero.below).toBe(zero.header);

  await setInsets(47);
  await evaluate(`document.getElementById('photo').removeAttribute('data-navigationbar'); project()`);
  const opaque = await measure();
  expect(opaque.band).toBe(47);
  expect(opaque.barTop).toBe(0);
  expect(opaque.titleTop).toBeGreaterThanOrEqual(47);
  expect(opaque.backTop).toBeGreaterThanOrEqual(47);
  expect(opaque.content).toBe(opaque.barBottom);
  expect(opaque.below).toBe(47);
  // Route bar clears window side safe areas (left 24 > 16, right 16 == 16)
  expect(await evaluate(`{ const s = getComputedStyle(document.querySelector('#photo > header')); [s.paddingLeft, s.paddingRight]; }`)).toEqual(['24px', '16px']);
  // A route nested below an opaque outer bar does not pad its own bar by the window top band again
  expect(await evaluate(`(async () => {
    const scroller = document.getElementById('scroller');
    scroller.insertAdjacentHTML('beforeend', '<main id="inner-opaque-nav" navigationKey="inner" navigationBack="inner-back"><section id="inner-opaque" navigationKey="inner"><header><h2>Inner</h2></header></section></main>');
    project();
    const pad = getComputedStyle(document.querySelector('#inner-opaque > header')).paddingTop;
    document.getElementById('inner-opaque-nav').remove();
    project();
    return pad;
  })()`)).toBe('6px');

  await evaluate(`document.getElementById('photo').setAttribute('data-navigationbar', 'transparent'); project()`);
  const transparent = await measure();
  expect(transparent.barTop).toBe(0);
  expect(transparent.titleTop).toBeGreaterThanOrEqual(47);
  expect(transparent.backTop).toBeGreaterThanOrEqual(47);
  expect(transparent.content).toBe(0);
  expect(transparent.header).toBe(zero.header + 47);
  expect(transparent.below).toBe(transparent.header);
  expect(transparent.ground).toBe('rgba(0, 0, 0, 0)');

  const scrolled = await measure(200);
  expect(scrolled.barTop).toBe(0);
  expect(scrolled.barBottom).toBe(transparent.barBottom);
  expect(scrolled.ground).toBe(opaque.ground);
  expect(scrolled.ground).not.toBe(transparent.ground);

  await evaluate(`document.querySelector('#photo > header').style.paddingTop = '0px'`);
  const authored = await measure();
  expect(authored.header).toBeLessThan(47);
  expect(authored.below).toBe(47);

  expect(await evaluate(`{
    const header = document.querySelector('#photo > header'), padding = () => getComputedStyle(header).paddingTop;
    header.style.paddingTop = '';
    const bar = padding(), photo = document.getElementById('photo');
    const marked = (el, name, value) => { el.setAttribute(name, value); const seen = padding(); el.removeAttribute(name); return seen; };
    const written = [marked(header, 'data-exact-said', 'appearance'), marked(header, 'data-exact-site', '')];
    const sheet = marked(photo, 'navigationPresentation', 'modal');
    photo.setAttribute('data-navigationbar', 'none');
    const none = padding();
    photo.setAttribute('data-navigationbar', 'transparent');
    photo.setAttribute('popover', 'manual'); photo.setAttribute('data-exact-route-popover', ''); photo.showPopover();
    [bar, written, sheet, none, padding(), getComputedStyle(photo).getPropertyValue('--exact-safe-area-inset-top')];
  }`)).toEqual(['53px', ['0px', '0px'], '6px', '6px', '6px', '47px']);
}, '<meta name="viewport" content="width=device-width, viewport-fit=cover">' + clear), 60000);

check('nested transparent bars retain inherited insets through resize and projection', () => inChrome(async evaluate => {
  const measured = `new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(look()))))`;
  await evaluate(`document.getElementById('photo').insertAdjacentHTML('beforeend',
    '<main navigationKey="inner" navigationBack="inner-back"><section id="inner" navigationKey="inner" data-navigationbar="transparent"><header><h2>Inner</h2></header><span id="inner-below" style="position:absolute;top:var(--exact-safe-area-inset-top)"></span></section></main>');
    window.nested = () => ({
      inset: parseFloat(getComputedStyle(document.getElementById('inner-below')).top),
      outer: document.querySelector('#photo > header').offsetHeight,
      inner: document.querySelector('#inner > header').offsetHeight
    }); project()`);
  await evaluate(measured);
  const initial = await evaluate('nested()');
  expect(initial.inner).toBeGreaterThan(initial.outer);
  expect(initial.inset).toBe(initial.inner);
  await evaluate(`document.querySelector('#inner > header').style.minHeight = '90px'`);
  await evaluate(measured);
  const resized = await evaluate('nested()');
  expect(resized.inner).toBeGreaterThan(initial.inner);
  expect(resized.inset).toBe(resized.inner);
  await evaluate('project()');
  await evaluate(measured);
  expect(await evaluate('nested()')).toEqual(resized);
  // Width-only resize reports do not remove and rewrite either route's unchanged inset.
  expect(await evaluate(`(async () => {
    const photo = document.getElementById('photo');
    photo.style.width = '590px';
    let writes = 0;
    const seen = new MutationObserver(records => { writes += records.length; });
    seen.observe(photo, { subtree: true, attributes: true, attributeFilter: ['style'] });
    await ${measured};
    writes += seen.takeRecords().length;
    seen.disconnect();
    return writes;
  })()`)).toBe(0);
}, clear), 60000);

for (const narrow of [true, false]) {
  check(`nested transparent bars update inherited insets when ${narrow ? 'their width transitions' : 'only the outer bar grows'}`, () => inChrome(async evaluate => {
    await evaluate(`
      const photo = document.getElementById('photo');
      photo.style.width = '600px';
      photo.querySelector('h2').textContent = 'A long outer title whose words wrap onto more lines as the route becomes narrower';
      photo.querySelector('h2').style.whiteSpace = 'normal';
      photo.insertAdjacentHTML('beforeend',
        '<main navigationKey="inner" navigationBack="inner-back"><section id="inner" navigationKey="inner" data-navigationbar="transparent"><header><h2>Inner</h2></header><span id="inner-below" style="position:absolute;top:var(--exact-safe-area-inset-top)"></span></section></main>');
      window.nested = () => ({
        inset: parseFloat(getComputedStyle(document.getElementById('inner-below')).top),
        outer: photo.querySelector('header').offsetHeight,
        inner: document.querySelector('#inner > header').offsetHeight
      });
      window.measured = () => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(nested()))));
      project();
    `);
    const before = await evaluate('measured()');
    expect(before.inner).toBeGreaterThan(before.outer);
    expect(before.inset).toBe(before.inner);
    if (narrow) {
      await evaluate(`new Promise(resolve => {
        photo.style.transition = 'width 80ms linear';
        photo.addEventListener('transitionend', resolve, { once: true });
        photo.style.width = '300px';
      })`);
    } else {
      await evaluate(`photo.querySelector('header').style.minHeight = '193px'`);
    }
    const after = await evaluate('measured()');
    expect(after.outer).toBeGreaterThan(before.outer);
    expect(after.inner - after.outer).toBe(before.inner - before.outer);
    expect(after.inset).toBe(after.inner);
  }, clear), 60000);
}

// The bar reads its route's band and what follows it the bar's height (LLP 1123 D17), so a bar that pads by its top
// inset keeps its height frame after frame; a popover in the top layer reads the window's band, which is 0 in a
// desktop browser, not the bar's.
check('a transparent bar reads its route\'s band, and the top layer the window\'s', () => inChrome(async evaluate => {
  const measured = `new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(look()))))`;
  await evaluate(`document.querySelector('#photo > header').style.paddingTop = 'calc(var(--exact-safe-area-inset-top) + 10px)';
    document.getElementById('scroller').insertAdjacentHTML('beforeend', '<div id="pop" popover><span id="pop-top" style="position:absolute;top:var(--exact-safe-area-inset-top)"></span></div>');
    project()`);
  const first = await evaluate(measured), again = await evaluate(`project(); ${measured}`);
  expect([again.header, again.below]).toEqual([first.header, first.header]);
  expect(await evaluate(`document.getElementById('pop').showPopover(); parseFloat(getComputedStyle(document.getElementById('pop-top')).top)`)).toBe(0);
}, clear), 60000);

// With a band of 30 coming in, the route, its bar and a sibling before the bar that is leaving read 30, and what
// follows the bar reads the bar's height, which holds the 30 (LLP 1123 D17).
check('a transparent bar composes its band only for what follows it', () => inChrome(async evaluate => {
  const measured = `new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(look()))))`;
  await evaluate(`document.getElementById('nav').style.setProperty('--exact-safe-area-inset-top', '30px');
    document.querySelector('#photo > header').insertAdjacentHTML('beforebegin', '<span id="before" data-exiting style="position:absolute"></span>');
    project()`);
  const look = await evaluate(measured);
  const top = (el) => `parseFloat(getComputedStyle(${el}).getPropertyValue('--exact-safe-area-inset-top'))`;
  // What follows the bar reads an unresolved `max()`, so its probe's resolved `top` stands for it
  expect([...await evaluate(`[${top("document.getElementById('photo')")}, ${top("document.querySelector('#photo > header')")}, ${top("document.getElementById('before')")}]`), look.below])
    .toEqual([30, 30, 30, look.header]);
}, clear), 60000);

check('a transparent bar lies clear over its route until the content scrolls under it', () => inChrome(async (evaluate, call, cdp) => {
  const measured = `new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(look()))))`;
  const none = 'rgba(0, 0, 0, 0)', top = await evaluate(measured);
  expect([top.ground, top.line, top.content, top.below === top.header && top.header > 0]).toEqual([none, none, 0, true]);
  // The bar is measured in the next frame: the task that projects a route whose header grew lays nothing out.
  expect(await layoutsDuring(evaluate, call, cdp, `document.querySelector('#photo > header').style.minHeight = '90px'; project()`)).toBe(0);
  const taller = await evaluate(measured);
  expect(taller.header).toBeGreaterThan(top.header);
  expect([taller.below, taller.content]).toEqual([taller.header, 0]);
  await evaluate(`document.getElementById('photo').style.setProperty('--exact-safe-area-inset-top', '7px'); project(); project()`);
  expect((await evaluate(measured)).below).toBe(taller.header + 7);
  await evaluate(`project(); project()`);
  expect((await evaluate(measured)).below).toBe(taller.header + 7);
  await evaluate(`document.getElementById('photo').style.cssText = 'position:absolute;inset:0;display:flex;flex-direction:column'; project()`);
  expect((await evaluate(measured)).below).toBe(taller.header);
  const under = await evaluate('scrolled(200)');
  expect([under.ground, under.line].map(c => c !== none)).toEqual([true, true]);
  expect((await evaluate('scrolled(0)')).ground).toBe(none);
  // A route that stops saying it, or whose header is drawn as written, has the plain bar above its content.
  for (const change of [`document.getElementById('photo').removeAttribute('data-navigationbar')`, `document.querySelector('#photo > header').setAttribute('data-exact-said', 'appearance')`]) {
    const plain = await evaluate(`${change}; project(); look()`);
    expect([plain.content === plain.header, plain.below]).toEqual([true, 0]);
    await evaluate(`document.getElementById('photo').setAttribute('data-navigationbar', 'transparent'); document.querySelector('#photo > header').removeAttribute('data-exact-said'); project()`);
    await evaluate(measured);
  }
  // A bar shown again is measured once, and its height written once: the observer's first report of the header finds
  // that height written.
  expect(await evaluate(`(async () => {
    let writes = 0;
    const photo = document.getElementById('photo'), seen = new MutationObserver(records => { writes += records.length; });
    photo.removeAttribute('data-navigationbar'); project();
    seen.observe(photo, { attributes: true, attributeFilter: ['style'] });
    photo.setAttribute('data-navigationbar', 'transparent'); project();
    await ${measured};
    return writes + seen.takeRecords().length;
  })()`)).toBe(1);
  // An inline header in a block route has a height in layout, and none a ResizeObserver reports.
  await evaluate(`document.getElementById('photo').style.display = 'block'; document.querySelector('#photo > header').style.cssText = 'display:inline'; project()`);
  const inline = await evaluate(measured);
  expect([inline.header > 0, inline.below]).toEqual([true, inline.header]);
}, clear), 60000);
