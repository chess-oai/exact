import { glueDeclarations, hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// exact2's menu rule in a real browser (LLP 1021; theme2 2026-10-21 19:47,
// 22:05): a popover a row of a menu (`role="menu"`) opens is opened as if by
// the menu's own invoker, so the menu closing as its row is chosen doesn't
// take it along; a submenu, itself a menu, stays nested in its menu; a row
// that hides its menu is unchanged. Both web targets run host/web/menu-rows.js.
import { expect } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { readyPage } from './page.mjs';
import { fileURLToPath } from 'node:url';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const applyPropsSource = `import { authorRole, projectedRole, navigates, htmlAnchor } from '/navigation.js';
const syncMedia = () => {}, syncMarkup = () => {}, host = { inputReady: true };
${glueDeclarations(readFileSync(resolve(WEB, 'wasm/views.js'), 'utf8'), ['applyProps'])}
export { applyProps };`;
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const page = `<!doctype html>
<input id="draft" aria-label="Draft">
<button id="opener" popovertarget="menu">Message</button>
<div id="menu" popover role="menu">
  <button id="react" popovertarget="picker">Add Reaction…</button>
  <button id="commanded" commandfor="picker" command="show-popover">Pick (command)</button>
  <button id="fallback" commandfor="" popovertarget="picker">Pick (no command target)</button>
  <button id="switch" popovertarget="submenu">Switches to the picker</button>
  <button id="toggle" popovertarget="manual">Toggle the manual one</button>
  <button id="more" popovertarget="submenu">More</button>
  <button id="close" popovertarget="menu" popovertargetaction="hide">Close</button>
  <button id="confirm" commandfor="sure" command="show-modal">Clear…</button>
  <button id="toDialog" popovertarget="picker">Becomes the dialog's</button>
  <button id="notDialog" commandfor="plain" command="show-modal">A dialog's command on no dialog</button>
  <button id="cancelled" commandfor="picker" command="show-popover">Its command event cancelled</button>
  <fieldset id="fs"><button id="fsRow" popovertarget="picker">Its press disables its fieldset</button></fieldset>
</div>
<div id="plain">Plain</div>
<dialog id="sure">Sure?</dialog>
<div id="submenu" popover role="menu"><button id="deep">Deep</button><button id="deeper" popovertarget="picker">Pick from the submenu</button></div>
<div id="picker" popover><button id="emoji">👍</button></div>
<div id="manual" popover="manual">Manual</div>
<script type="module">
  import '/menu-rows.js';
  globalThis.exact.menuRows();
  window.pressed = [];
  document.getElementById('react').addEventListener('click', () => pressed.push('react'));
  // A press that changes what its row opens, from a submenu to the picker.
  document.getElementById('switch').addEventListener('click', e => e.currentTarget.setAttribute('popovertarget', 'picker'));
  // A press that retargets its row from a popover to a dialog's command (the stated limit: what it named at the click).
  document.getElementById('toDialog').addEventListener('click', e => { e.currentTarget.removeAttribute('popovertarget'); e.currentTarget.setAttribute('commandfor', 'sure'); e.currentTarget.setAttribute('command', 'show-modal'); });
  window.commands = [];
  document.getElementById('picker').addEventListener('command', e => { commands.push('picker ' + e.command + ' ' + e.source.id); if (e.source.id === 'cancelled') e.preventDefault(); });
  document.getElementById('fsRow').addEventListener('click', () => { document.getElementById('fs').disabled = true; });
  document.getElementById('plain').addEventListener('command', e => commands.push('plain ' + e.command));
  document.getElementById('sure').addEventListener('command', e => commands.push(e.command));
  window.open = () => ['menu', 'submenu', 'picker', 'manual'].filter(id => document.getElementById(id).matches(':popover-open'));
  // What opened each popover, as its beforetoggle says.
  window.sources = {};
  document.addEventListener('beforetoggle', e => { if (e.newState === 'open') sources[e.target.id] = e.source?.id ?? null; }, true);
  window.ready = true;
</script>`;

async function inChrome(test) {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(page); return; }
    if (req.url === '/props.js') { res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(applyPropsSource); return; }
    const file = ['menu-rows.js', 'navigation.js', 'grant-admission.js', 'input-glue.js', 'shortcut-keys.js', 'dom-intrinsics.js', 'drag-in.js', 'drag-accept.js', 'page-drag.js', 'prompt-glue.js', 'alert-message.js'].find(name => req.url === '/' + name);
    if (!file) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(readFileSync(resolve(WEB, file)));
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,900'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    const evaluate = async expression => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    const press = async id => {
      const at = await evaluate(`(() => { const r = document.getElementById(${JSON.stringify(id)}).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
      for (const type of ['mousePressed', 'mouseReleased']) await call('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, ...at });
    };
    const enter = async id => {
      await evaluate(`document.getElementById(${JSON.stringify(id)}).focus()`);
      for (const type of ['keyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' ? { text: '\r' } : {}) });
    };
    // Until `expression` is `want` (the rule opens after the row's press, a task later).
    const until = async (expression, want) => {
      for (let i = 0; i < 100; i++) { if (JSON.stringify(await evaluate(expression)) === JSON.stringify(want)) return; await evaluate('new Promise(requestAnimationFrame)'); }
      expect(await evaluate(expression)).toEqual(want);
    };
    await test(evaluate, press, until, enter, call);
  } finally {
    await suite.close();
    server.close();
  }
}

check('a menu row opens its popover from the menu\'s invoker, the menu closes and the popover stays', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('react');
  await until('open()', ['picker']);
  expect(await evaluate('pressed')).toEqual(['react']);
  expect(await evaluate('sources.picker')).toBe('opener');
  // A press in the picker keeps it open: the menu, now closed, was never its ancestor.
  await press('emoji');
  await until('open()', ['picker']);
}), 60000);

check('menu focus follows opening and dismissal, while authored focus and light dismissal win', () => inChrome(async (evaluate, press, until, enter) => {
  const focused = 'document.activeElement.id';
  await enter('opener');
  await until(focused, 'react');
  await enter('more');
  await until(focused, 'deep');
  await evaluate(`document.getElementById('submenu').hidePopover()`);
  await until(focused, 'more');
  await evaluate(`document.getElementById('menu').hidePopover()`);
  await until(focused, 'opener');

  await evaluate(`document.getElementById('more').autofocus = true`);
  await enter('opener');
  await until('open()', ['menu']);
  expect(await evaluate(focused)).toBe('more');
  // A real outside press closes the menu and keeps the control it focused.
  await evaluate(`document.body.insertAdjacentHTML('beforeend', '<button id="outside">Outside</button>')`);
  await press('outside');
  await until('open()', []);
  expect(await evaluate(focused)).toBe('outside');

  // Without an eligible row the menu itself takes focus, without changing its authored tabindex.
  await evaluate(`{ const m = document.getElementById('menu'), b = document.getElementById('opener'); m.replaceChildren(); b.focus(); m.showPopover({ source: b }); }`);
  await until(focused, 'menu');
  await evaluate(`document.getElementById('menu').hidePopover()`);
  await until(focused, 'opener');
  expect(await evaluate(`document.getElementById('menu').getAttribute('tabindex')`)).toBe(null);
}), 60000);

check('a menu a press opens waits with no highlight, and one a key opens, or whose row has no wash to hold back, does not', () => inChrome(async (evaluate, press, until, enter, call) => {
  const waits = `[document.activeElement.id, document.getElementById('menu').hasAttribute('data-exact-quiet')]`, hide = `document.getElementById('menu').hidePopover()`;
  // A row with no button style has no wash: its highlight is the browser's ring.
  await press('opener');
  await until(waits, ['react', false]);
  await evaluate(`{ ${hide}; document.getElementById('react').setAttribute('data-button-style', 'plain'); }`);
  await press('opener');
  await until(waits, ['react', true]);
  await evaluate(hide);
  await until(waits, ['opener', false]);
  await enter('opener');
  await until(waits, ['react', false]);
  await evaluate(hide);
  // A click the browser makes with no pointer is a key's, as assistive technology's is: here Space's, after a
  // script's pointer event.
  const space = type => call('Input.dispatchKeyEvent', { type, key: ' ', code: 'Space', windowsVirtualKeyCode: 32, ...(type === 'keyDown' ? { text: ' ' } : {}) });
  await evaluate(`document.getElementById('opener').focus()`);
  await space('keyDown');
  await evaluate(`dispatchEvent(new PointerEvent('pointerdown'))`);
  await space('keyUp');
  await until(waits, ['react', false]);
  await evaluate(hide);
  await call('Emulation.setEmulatedMedia', { features: [{ name: 'forced-colors', value: 'active' }] });
  await press('opener');
  await until(waits, ['react', false]);
}), 60000);

check('removing an open menu restores its focusable source or prior focus, unless focus moved elsewhere', () => inChrome(async (evaluate, press, until) => {
  const focused = 'document.activeElement.id';
  for (const source of ['opener', null, 'plain']) {
    const options = source ? `{ source: document.getElementById('${source}') }` : '';
    await evaluate(`{
      document.getElementById('draft').focus();
      window.keptMenu = document.getElementById('menu');
      keptMenu.showPopover(${options});
    }`);
    await until(focused, 'react');
    await evaluate('keptMenu.remove()');
    await until(focused, source === 'opener' ? 'opener' : 'draft');
    await evaluate('document.body.appendChild(keptMenu)');
  }
  await press('opener');
  await until(focused, 'react');
  await evaluate(`{ const plain = document.getElementById('plain'); plain.tabIndex = -1; plain.focus(); keptMenu.remove(); }`);
  await until(`document.getElementById('opener').hasAttribute('data-exact-open')`, false);
  expect(await evaluate(focused)).toBe('plain');
}), 60000);

check('a button is marked open while the popover it opened is open, a submenu\'s row too', () => inChrome(async (evaluate, press, until) => {
  const marked = `['opener', 'more', 'react'].filter(id => document.getElementById(id).hasAttribute('data-exact-open'))`;
  await press('opener');
  await until(marked, ['opener']);
  await press('more');
  await until(marked, ['opener', 'more']);
  await press('plain');
  await until(marked, []);
  // The picker a row opens is the menu's invoker's, so the invoker stays marked as the menu gives way to it.
  await press('opener');
  await press('react');
  await until('open()', ['picker']);
  await until(marked, ['opener']);
  await press('plain');
  await until(marked, []);
  // Shown again from another button in the same task, only that one is marked; and a context menu marks none.
  await evaluate(`document.getElementById('menu').showPopover({ source: document.getElementById('opener') })`);
  await until(marked, ['opener']);
  await evaluate(`{ const m = document.getElementById('menu'); m.hidePopover(); m.showPopover({ source: document.getElementById('react') }); }`);
  await until(marked, ['react']);
  await evaluate(`{ const m = document.getElementById('menu'); m.hidePopover(); m.style.setProperty('--exact-context-x', '0px'); m.showPopover({ source: document.getElementById('opener') }); }`);
  await until('open()', ['menu']);
  expect(await evaluate(marked)).toEqual([]);
  await evaluate(`{ const m = document.getElementById('menu'); m.hidePopover(); m.style.removeProperty('--exact-context-x'); }`);
  // Two open popovers from one button: it stays marked until both close.
  await evaluate(`document.body.insertAdjacentHTML('beforeend', '<div id="manual2" popover="manual">Manual 2</div>'); for (const id of ['manual', 'manual2']) document.getElementById(id).showPopover({ source: document.getElementById('opener') })`);
  await until(marked, ['opener']);
  await evaluate(`document.getElementById('manual').hidePopover()`);
  await until('open()', []);
  expect(await evaluate(marked)).toEqual(['opener']);
  await evaluate(`document.getElementById('manual2').hidePopover()`);
  await until(marked, []);
  // A popover removed while open, which closes with no toggle.
  await evaluate(`document.getElementById('picker').showPopover({ source: document.getElementById('opener') })`);
  await until(marked, ['opener']);
  await evaluate(`document.getElementById('picker').remove()`);
  await until(marked, []);
}), 60000);

check('a popover closes when the control that opened it leaves the screen: hidden, or removed', () => inChrome(async (evaluate, press, until) => {
  // A route switched away from is `visibility: hidden` (navigation.js), an undisplayed one `display: none`; one popped
  // removes its controls (Back).
  for (const hide of ['visibility = "hidden"', 'display = "none"']) {
    await press('opener');
    await until('open()', ['menu']);
    await evaluate(`document.getElementById('opener').style.${hide}`);
    await until('open()', []);
    await evaluate(`document.getElementById('opener').removeAttribute('style')`);
  }
  await press('opener');
  await until('open()', ['menu']);
  await evaluate(`document.getElementById('opener').remove()`);
  await until('open()', []);
}), 60000);

check('with no navigation root a move to another page closes the popovers a light dismiss would', () => inChrome(async (evaluate, press, until) => {
  // The page is the history entry's path, which a runtime's router ops move (navigation.js `apply`).
  await evaluate(`import('/navigation.js').then(({ navigation }) => {
    navigation.connect(document.body, () => false, () => {});
    window.move = (top, url) => navigation.apply({ top, url, removed: [], visits: [[top, url]] });
    move(1, '/');
  })`);
  const frames = () => evaluate('new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)))');
  const both = async () => { await press('opener'); await evaluate(`document.getElementById('manual').showPopover()`); await until('open()', ['menu', 'manual']); };
  await both();
  await evaluate(`move(1, '/?q=a')`);
  await frames();
  expect(await evaluate('open()')).toEqual(['menu', 'manual']);
  await evaluate(`move(2, '/other')`);
  await until('open()', ['manual']);
  // A <form popover="auto|hint"> with a control named "popover" shadows form.popover,
  // yet still closes on path change while manual and invalid ("bogus") modes stay open.
  await evaluate(`(() => {
    for (const mode of ['auto', 'hint', 'manual', 'bogus']) {
      const f = document.createElement('form');
      f.id = 'form-' + mode; f.setAttribute('popover', mode);
      const inp = document.createElement('input'); inp.name = 'popover';
      f.append(inp); document.body.append(f);
    }
  })()`);
  for (const [mode, closes] of [['auto', true], ['hint', true], ['manual', false], ['bogus', false]]) {
    const info = await evaluate(`(() => {
      const f = document.getElementById('form-${mode}');
      f.showPopover({ source: document.getElementById('opener') });
      return [f.popover === f.firstChild, f.matches(':popover-open')];
    })()`);
    expect(info, mode).toEqual([true, true]);
    await evaluate(`move(10 + ${['auto', 'hint', 'manual', 'bogus'].indexOf(mode)}, '/path-${mode}')`);
    if (closes) await until(`document.getElementById('form-${mode}').matches(':popover-open')`, false);
    else { await frames(); expect(await evaluate(`document.getElementById('form-${mode}').matches(':popover-open')`), mode).toBe(true); }
    await evaluate(`document.getElementById('form-${mode}').remove()`);
  }
  // Under a navigation root the route is the screen, and the menu's opener is still shown.
  await evaluate(`document.body.appendChild(document.createElement('main')).setAttribute('navigationBack', 'back')`);
  await press('opener');
  await until('open()', ['menu', 'manual']);
  await evaluate(`move(3, '/')`);
  await frames();
  expect(await evaluate('open()')).toEqual(['menu', 'manual']);
}), 60000);

check('a dialog is no popover: opening one starts no sweep', () => inChrome(async evaluate => {
  // Every frame the page asks for as the dialog opens, whatever its callback; the waits here use the browser's own.
  await evaluate(`window.asked = 0; window.frame = requestAnimationFrame; window.requestAnimationFrame = fn => { asked++; return frame(fn); }`);
  // A dialog's `toggle` is a task of its own.
  await evaluate(`new Promise(ok => { const d = document.getElementById('sure'); d.addEventListener('toggle', () => frame(() => frame(ok))); d.showModal(); })`);
  expect(await evaluate('asked')).toBe(0);
}), 60000);

check('one sweep looks at the open popovers each frame, however often one reopens', () => inChrome(async (evaluate, press, until) => {
  await evaluate(`window.sweeps = 0; const raf = requestAnimationFrame; window.requestAnimationFrame = fn => raf(t => { if (fn.name === 'sweep') sweeps++; fn(t); })`);
  // Hidden and shown again from another button in one task, five times: one toggle each, open to open.
  await evaluate(`{ const m = document.getElementById('menu'); m.showPopover({ source: document.getElementById('opener') }); }`);
  await until('open()', ['menu']);
  for (let i = 0; i < 5; i++) await evaluate(`{ const m = document.getElementById('menu'); m.hidePopover(); m.showPopover({ source: document.getElementById(${i % 2 ? "'opener'" : "'react'"}) }); }`);
  await evaluate('new Promise(requestAnimationFrame)');
  const per = await evaluate(`new Promise(ok => { const before = sweeps; requestAnimationFrame(() => requestAnimationFrame(() => ok((sweeps - before) / 2))); })`);
  expect(per).toBe(1);
}), 60000);

check('a click the input glue swallows as stray opens nothing, though this rule heard it first', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  // As the input glue does when this rule registered first: it says the click is stray, then swallows it.
  await evaluate(`globalThis.exact.strayClick = () => true; addEventListener('click', e => { if (exact.strayClick(e)) { e.preventDefault(); e.stopImmediatePropagation(); } }, true)`);
  await press('react');
  await evaluate('new Promise(ok => setTimeout(ok, 50))');
  expect(await evaluate('open()')).not.toContain('picker');
}), 60000);

check('a commandfor row and a key\'s press take the rule too', () => inChrome(async (evaluate, press, until, enter) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('commanded');
  await until('open()', ['picker']);
  expect(await evaluate('commands')).toEqual(['picker show-popover commanded']);
  expect(await evaluate('sources.picker')).toBe('opener');
  await evaluate(`document.getElementById('picker').hidePopover()`);
  await press('opener');
  await until('open()', ['menu']);
  await enter('react');
  await until('open()', ['picker']);
}), 60000);

check('a submenu stays nested in its menu, and a row that hides the menu hides it', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('more');
  await until('open()', ['menu', 'submenu']);
  await evaluate(`document.getElementById('menu').hidePopover()`);
  await until('open()', []);
  await press('opener');
  await until('open()', ['menu']);
  await press('close');
  await until('open()', []);
}), 60000);

check('what a row opens after its press, a commandfor naming nothing, and a toggle that closes', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('switch');
  await until('open()', ['picker']);
  expect(await evaluate('sources.picker')).toBe('opener');
  await evaluate(`document.getElementById('picker').hidePopover(); document.getElementById('switch').setAttribute('popovertarget', 'submenu')`);
  await press('opener');
  await until('open()', ['menu']);
  await press('fallback');
  await until('open()', ['picker']);
  await evaluate(`document.getElementById('picker').hidePopover(); document.getElementById('manual').showPopover()`);
  await press('opener');
  await until('open()', ['menu', 'manual']);
  await press('toggle');
  await until('open()', ['menu']); // the manual one toggled closed; the menu, as HTML has it, stays
}), 60000);

check('a submenu\'s row opens its popover from the outermost menu\'s invoker, and both menus close', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('more');
  await until('open()', ['menu', 'submenu']);
  await press('deeper');
  await until('open()', ['picker']);
  expect(await evaluate('sources.picker')).toBe('opener');
}), 60000);

check('a menu\'s button and link rows are menu items, and a role the author writes is theirs', () => inChrome(async (evaluate, press, until, enter, call) => {
  // Chrome's accessibility tree, as a screen reader meets each node.
  const roles = async ids => {
    const { root } = await call('DOM.getDocument', { depth: 0 }), out = [];
    for (const id of ids) {
      const { nodeId } = await call('DOM.querySelector', { nodeId: root.nodeId, selector: '#' + id });
      out.push((await call('Accessibility.getPartialAXTree', { nodeId, fetchRelatives: false })).nodes[0]?.role?.value);
    }
    return out;
  };
  const attrs = ids => evaluate(`${JSON.stringify(ids)}.map(id => { const el = document.getElementById(id); return [el.getAttribute('role'), el.hasAttribute('data-exact-menuitem')]; })`);
  await evaluate(`document.getElementById('menu').insertAdjacentHTML('beforeend', '<a id="site" href="#site">Site</a><button id="pinned" role="menuitemcheckbox" aria-checked="true">Pinned</button><div id="inside" popover><button id="inner">Inner</button></div>')`);
  await press('opener');
  await until('open()', ['menu']);
  expect(await roles(['react', 'site', 'pinned', 'opener', 'menu'])).toEqual(['menuitem', 'menuitem', 'menuitemcheckbox', 'button', 'menu']);
  // A popover the menu holds that is no menu holds no items; nor does a popover outside it.
  expect(await attrs(['inner', 'emoji'])).toEqual([[null, false], [null, false]]);
  // A role the author writes replaces the host's; taken away, the host's comes back.
  await evaluate(`document.getElementById('react').setAttribute('role', 'menuitemradio')`);
  expect(await attrs(['react'])).toEqual([['menuitemradio', false]]);
  await evaluate(`document.getElementById('react').removeAttribute('role')`);
  expect(await attrs(['react'])).toEqual([['menuitem', true]]);
  // A link without its `href`, and a row that leaves the menu, are no items; a row added to the open menu is one.
  await evaluate(`document.getElementById('site').removeAttribute('href'); document.body.append(document.getElementById('more')); document.getElementById('menu').append(Object.assign(document.createElement('button'), { id: 'added', textContent: 'Added' }))`);
  expect(await attrs(['site', 'more', 'added'])).toEqual([[null, false], [null, false], ['menuitem', true]]);
  expect(await roles(['added'])).toEqual(['menuitem']);
}), 60000);

check('a row that invokes no popover, a dialog\'s command, keeps HTML\'s own activation', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('confirm');
  await until(`document.getElementById('sure').open && document.getElementById('sure').matches(':modal')`, true);
}), 60000);

check('a row its press retargets from a popover to a dialog acts on the popover it named at the click', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('toDialog');
  await until('open()', ['picker']);
  expect(await evaluate('sources.picker')).toBe('opener');
  expect(await evaluate(`document.getElementById('sure').open`)).toBe(false);
}), 60000);

check('a dialog\'s command on what is no dialog does nothing and fires no event', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('notDialog');
  await evaluate('new Promise(r => setTimeout(() => setTimeout(r)))'); // past the rule's task
  expect(await evaluate('commands')).toEqual([]);
  expect(await evaluate('open()')).toEqual(['menu']);
}), 60000);

check('a cancelled command event, and a row its press disables by its fieldset, open nothing', () => inChrome(async (evaluate, press, until) => {
  await press('opener');
  await until('open()', ['menu']);
  await press('cancelled');
  await evaluate('new Promise(r => setTimeout(() => setTimeout(r)))'); // past the rule's task
  expect(await evaluate('commands')).toEqual(['picker show-popover cancelled']);
  expect(await evaluate(`document.getElementById('picker').matches(':popover-open')`)).toBe(false);
  await evaluate(`document.getElementById('menu').hidePopover()`);
  await press('opener');
  await until('open()', ['menu']);
  await press('fsRow');
  await evaluate('new Promise(r => setTimeout(() => setTimeout(r)))');
  expect(await evaluate(`document.getElementById('picker').matches(':popover-open')`)).toBe(false);
}), 60000);

check('a popover whose own show hides its source stays open until that source is removed', () => inChrome(async (evaluate, press, until, enter) => {
  await evaluate(`document.body.insertAdjacentHTML('beforeend',
    '<div id="panel" popover="auto" style="inset:auto;left:20px;top:20px"><button id="in-panel" popovertarget="tip-child">In panel</button></div>' +
    '<div id="tip" popover="hint" style="inset:auto;left:220px;top:20px">Tip<div id="tip-child" popover="hint" style="inset:auto;left:220px;top:80px">Child tip</div><div id="tip-auto" popover="auto" style="inset:auto;left:220px;top:140px">Auto child</div></div>')`);
  const shown = `['panel', 'tip', 'tip-child', 'tip-auto'].filter(id => document.getElementById(id).matches(':popover-open'))`;
  const frames = () => evaluate('new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(ok))))');
  const panelAndTip = async () => {
    await evaluate(`document.getElementById('panel').showPopover(); document.getElementById('tip').showPopover();`);
    await until(shown, ['panel', 'tip']);
  };

  // Keyboard-activated invoker inside closing auto panel opening a child hint of an independent hint.
  await panelAndTip();
  await enter('in-panel');
  await until(shown, ['tip', 'tip-child']);
  await frames();
  expect(await evaluate(shown)).toEqual(['tip', 'tip-child']);
  expect(await evaluate(`document.getElementById('in-panel').hasAttribute('data-exact-open')`)).toBe(true);
  await evaluate(`document.getElementById('tip').hidePopover()`);
  await until(shown, []);

  // Programmatic showPopover({ source }) for an auto child of an independent hint from the closing panel.
  await panelAndTip();
  await evaluate(`document.getElementById('tip-auto').showPopover({ source: document.getElementById('in-panel') })`);
  await until(shown, ['tip', 'tip-auto']);
  await frames();
  expect(await evaluate(shown)).toEqual(['tip', 'tip-auto']);
  await evaluate(`document.getElementById('tip').hidePopover()`);
  await until(shown, []);

  // A <form popover> whose control is named "contains" holds the source just the same.
  await evaluate(`document.body.insertAdjacentHTML('beforeend', '<form id="form-panel" popover="auto" style="inset:auto;left:20px;top:200px"><input name="contains"><button type="button" id="in-form" popovertarget="tip-child">In form</button></form>');
    document.getElementById('form-panel').showPopover(); document.getElementById('tip').showPopover();`);
  await until(shown, ['tip']);
  expect(await evaluate(`document.getElementById('form-panel').matches(':popover-open')`)).toBe(true);
  await enter('in-form');
  await until(shown, ['tip', 'tip-child']);
  await frames();
  expect(await evaluate(shown)).toEqual(['tip', 'tip-child']);
  await evaluate(`document.getElementById('tip').hidePopover(); document.getElementById('form-panel').remove()`);
  await until(shown, []);

  // A <form popover> whose controls shadow DOM properties (`hasAttribute`, `parentElement`, `getAttribute`,
  // `matches`, `isConnected`, `popover`) must not throw in `live`, `routeInactive`, `syncMenuItem` or `sweep`.
  await evaluate(`window.shadowErrors = []; window.addEventListener('error', e => window.shadowErrors.push(e.message));
    document.body.insertAdjacentHTML('beforeend',
      '<span id="unrelated-src">Unrelated</span>' +
      '<form id="shadow-form" popover="auto" style="inset:auto;left:20px;top:200px">' +
        '<input name="hasAttribute"><input name="parentElement"><input name="getAttribute">' +
        '<input name="matches"><input name="isConnected"><input name="popover">' +
        '<span id="in-shadow-form">In shadow form</span><button type="button" id="shadow-btn">Btn</button>' +
      '</form>');
    document.getElementById('shadow-form').showPopover();
    document.getElementById('tip').showPopover();
    document.getElementById('manual').showPopover({ source: document.getElementById('unrelated-src') });`);
  await until(shown, ['tip']);
  await evaluate(`document.getElementById('tip-child').showPopover({ source: document.getElementById('in-shadow-form') })`);
  await until(shown, ['tip', 'tip-child']);
  await frames();
  expect(await evaluate(shown)).toEqual(['tip', 'tip-child']);
  expect(await evaluate(`document.getElementById('manual').matches(':popover-open')`)).toBe(true);
  expect(await evaluate(`window.shadowErrors`)).toEqual([]);
  await evaluate(`document.getElementById('in-shadow-form').remove(); document.getElementById('unrelated-src').remove();`);
  await until(shown, ['tip']);
  await until(`document.getElementById('manual').matches(':popover-open')`, false);
  expect(await evaluate(`window.shadowErrors`)).toEqual([]);
  await evaluate(`document.getElementById('tip').hidePopover(); document.getElementById('shadow-form').remove()`);
  await until(shown, []);

  // A source hidden before the show was not hidden by it: the sweep closes its popover.
  await panelAndTip();
  await evaluate(`document.getElementById('in-panel').style.display = 'none'; document.getElementById('tip-child').showPopover({ source: document.getElementById('in-panel') })`);
  await until(shown, ['tip']);
  await evaluate(`document.getElementById('in-panel').removeAttribute('style'); document.getElementById('tip').hidePopover()`);
  await until(shown, []);

  // Spared its own show's hiding, a popover still closes when its source is removed, anchor-inset or not.
  for (const [id, inset] of [['tip-child', false], ['tip-auto', true]]) {
    await evaluate(`document.getElementById('tip-auto').toggleAttribute('data-exact-anchor-inset', ${inset})`);
    await panelAndTip();
    await evaluate(`document.getElementById('${id}').showPopover({ source: document.getElementById('in-panel') })`);
    await until(shown, ['tip', id]);
    await frames();
    expect(await evaluate(shown)).toEqual(['tip', id]);
    await evaluate(`document.getElementById('in-panel').remove()`);
    await until(shown, ['tip']);
    await evaluate(`document.getElementById('tip').hidePopover(); document.getElementById('panel').insertAdjacentHTML('beforeend', '<button id="in-panel" popovertarget="tip-child">In panel</button>')`);
    await until(shown, []);
  }

  // Once its source shows again, that source's hiding closes it as any other's.
  await panelAndTip();
  await evaluate(`document.getElementById('tip-child').showPopover({ source: document.getElementById('in-panel') })`);
  await until(shown, ['tip', 'tip-child']);
  await evaluate(`document.body.append(document.getElementById('in-panel'))`);
  await frames();
  expect(await evaluate(shown)).toEqual(['tip', 'tip-child']);
  await evaluate(`document.getElementById('in-panel').style.display = 'none'`);
  await until(shown, ['tip']);
  await evaluate(`const b = document.getElementById('in-panel'); b.removeAttribute('style'); document.getElementById('panel').append(b); document.getElementById('tip').hidePopover()`);
  await until(shown, []);

  // Hiding a visible source *after* opening still closes its popover on the sweep.
  await evaluate(`document.getElementById('tip').showPopover({ source: document.getElementById('opener') }); document.getElementById('opener').style.display = 'none';`);
  await until(shown, []);
  await evaluate(`document.getElementById('opener').removeAttribute('style')`);
}), 60000);

check('menu arrows and menuFocus skip non-focusable menuitem rows and ignore layout-induced pointerover beneath a stationary cursor', () => inChrome(async (evaluate, press, until, enter, call) => {
  await evaluate(`(async () => {
    const { createInputHandlers } = await import('/input-glue.js');
    const root = document.createElement('div');
    root.id = 'exact-root';
    root.innerHTML = \`
      <button id="nf-btn" popovertarget="nf-menu" style="position:fixed;top:16px;left:16px">Menu</button>
      <div id="nf-menu" popover="auto" role="menu" style="position:fixed;inset:auto;top:60px;left:16px;margin:0;padding:4px;display:flex;flex-direction:column;gap:4px">
        <span id="nf-head" role="menuitem">Header</span>
        <button id="nf-a" data-button-style="plain">Alpha</button>
        <button id="nf-b" data-button-style="plain">Beta</button>
        <button id="nf-c" data-button-style="plain">Gamma</button>
        <span id="nf-tail" role="menuitem">Footer</span>
      </div>
      <button id="static-btn" popovertarget="static-menu" style="position:fixed;top:16px;left:120px">Static</button>
      <div id="static-menu" popover="auto" role="menu" style="position:fixed;inset:auto;top:60px;left:120px;margin:0;padding:4px">
        <span id="static-only" role="menuitem">Read-only</span>
      </div>\`;
    document.body.append(root);
    createInputHandlers({ root, views: new Map(), retiredViews: new WeakSet(), ready: () => true, inertAncestor: () => false, editMenu: () => false, dispatch() {} });
  })()`);
  const frames = () => evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
  const sendKey = async (key, code, vk, extra = {}) => {
    for (const type of ['keyDown', 'keyUp']) {
      await call('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, ...(type === 'keyDown' ? extra : {}) });
    }
    await frames();
  };

  // 1) Non-focusable menuitem rows at start/end are skipped on ArrowUp/ArrowDown opening, roveArrow entry/wrapping, and type-ahead.
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 599, y: 599 });
  await evaluate(`document.getElementById('nf-btn').focus()`);
  await sendKey('ArrowUp', 'ArrowUp', 38);
  expect(await evaluate(`[document.getElementById('nf-menu').matches(':popover-open'), document.activeElement.id]`)).toEqual([true, 'nf-c']);
  await sendKey('ArrowDown', 'ArrowDown', 40);
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-a');
  await sendKey('ArrowUp', 'ArrowUp', 38);
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-c');
  await sendKey('f', 'KeyF', 70, { text: 'f' });
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-c');
  await sendKey('Escape', 'Escape', 27);

  // Quiet pointer-opened menu: ArrowUp enters at last focusable row (skipping nf-tail) and clears data-exact-quiet.
  await press('nf-btn');
  await frames();
  expect(await evaluate(`document.getElementById('nf-menu').hasAttribute('data-exact-quiet')`)).toBe(true);
  await sendKey('ArrowUp', 'ArrowUp', 38);
  expect(await evaluate(`[document.activeElement.id, document.getElementById('nf-menu').hasAttribute('data-exact-quiet')]`)).toEqual(['nf-c', false]);
  await sendKey('Escape', 'Escape', 27);

  // A menu whose only rows are non-focusable focuses the menu container itself instead of leaving focus on the invoker.
  await evaluate(`document.getElementById('static-btn').focus()`);
  await sendKey('ArrowDown', 'ArrowDown', 40);
  expect(await evaluate(`[document.getElementById('static-menu').matches(':popover-open'), document.activeElement.id]`)).toEqual([true, 'static-menu']);
  await sendKey('Escape', 'Escape', 27);

  // 2) Opening a menu by Enter, Space, ArrowDown or ArrowUp beneath a parked stationary cursor does not steal focus to the row under the cursor.
  await evaluate(`document.getElementById('nf-menu').showPopover({ source: document.getElementById('nf-btn') })`);
  const middleBox = await evaluate(`(() => { const r = document.getElementById('nf-b').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
  await evaluate(`document.getElementById('nf-menu').hidePopover()`);
  await frames();
  // Park the pointer directly over where #nf-b will open.
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: middleBox.x, y: middleBox.y });
  await frames();
  for (const [key, code, vk, extra, expected] of [
    ['Enter', 'Enter', 13, { text: '\r' }, 'nf-a'],
    [' ', 'Space', 32, { text: ' ' }, 'nf-a'],
    ['ArrowDown', 'ArrowDown', 40, {}, 'nf-a'],
    ['ArrowUp', 'ArrowUp', 38, {}, 'nf-c'],
  ]) {
    await evaluate(`document.getElementById('nf-btn').focus()`);
    await sendKey(key, code, vk, extra);
    expect(await evaluate(`[document.getElementById('nf-menu').matches(':popover-open'), document.activeElement.id]`)).toEqual([true, expected]);
    await sendKey('Escape', 'Escape', 27);
  }
  // Real pointer movement over #nf-b after opening moves focus to #nf-b, and moving off returns focus to #nf-btn.
  await evaluate(`document.getElementById('nf-btn').focus()`);
  await sendKey('ArrowDown', 'ArrowDown', 40);
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-a');
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: middleBox.x + 2, y: middleBox.y });
  await frames();
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-b');
  await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 599, y: 599 });
  await frames();
  expect(await evaluate(`document.activeElement.id`)).toBe('nf-btn');
}), 60000);

check('duplicate swipeContent buttons in a virtualized menu row all get menuitem while one bears positions', () => inChrome(async (evaluate, press, until, enter, call) => {
  await evaluate(`(async () => {
    const { syncVirtualRow } = await import('/navigation.js');
    const menu = document.createElement('div');
    menu.id = 'vmenu';
    menu.setAttribute('role', 'menu');
    menu.setAttribute('data-exact-list', '');
    const wrapper = document.createElement('div');
    wrapper.setAttribute('data-listitemkey', 'a');
    wrapper.$listPosition = [1, 2];
    const row = document.createElement('div');
    row.setAttribute('swipeContent', 'body');
    const first = document.createElement('button');
    first.id = 'body';
    first.dataset.testid = 'first';
    first.textContent = 'First';
    row.append(first);
    wrapper.append(row);
    menu.append(wrapper);
    document.body.append(menu);
    syncVirtualRow(wrapper, menu);
    window.__vmenu = { menu, wrapper, row, first, syncVirtualRow };
  })()`);
  const read = () => evaluate(`['first', 'second'].map(t => {
    const el = document.querySelector(\`[data-testid="\${t}"]\`);
    return el ? [el.getAttribute('role'), el.hasAttribute('data-exact-menuitem'), el.getAttribute('aria-posinset'), el.getAttribute('aria-setsize')] : null;
  })`);
  expect(await read()).toEqual([['menuitem', true, '1', '2'], null]);

  // Appending a second plain button sharing `swipeContent` id (as a portal does) triggers menu-rows.js -> syncMenuItem -> syncVirtualRow.
  await evaluate(`(() => {
    const second = document.createElement('button');
    second.id = 'body';
    second.dataset.testid = 'second';
    second.textContent = 'Second';
    window.__vmenu.second = second;
    window.__vmenu.row.append(second);
  })()`);
  await evaluate('new Promise(r => queueMicrotask(() => setTimeout(r)))');
  expect(await read()).toEqual([
    ['menuitem', true, '1', '2'],
    ['menuitem', true, null, null],
  ]);

  // Verify Chromium's AXTree exposes both as menuitem.
  const { root } = await call('DOM.getDocument', { depth: 0 });
  const axRoles = [];
  for (const t of ['first', 'second']) {
    const { nodeId } = await call('DOM.querySelector', { nodeId: root.nodeId, selector: `[data-testid="${t}"]` });
    axRoles.push((await call('Accessibility.getPartialAXTree', { nodeId, fetchRelatives: false })).nodes[0]?.role?.value);
  }
  expect(axRoles).toEqual(['menuitem', 'menuitem']);

  // Moving the second button out of the menu clears its projected menuitem role while the first keeps both role and position.
  await evaluate(`document.body.append(window.__vmenu.second)`);
  await evaluate('new Promise(r => queueMicrotask(() => setTimeout(r)))');
  expect(await read()).toEqual([
    ['menuitem', true, '1', '2'],
    [null, false, null, null],
  ]);

  // Moving it back in and changing the list's role from menu to menubar clears projected menuitem on both buttons.
  await evaluate(`window.__vmenu.row.append(window.__vmenu.second)`);
  await evaluate('new Promise(r => queueMicrotask(() => setTimeout(r)))');
  expect(await read()).toEqual([
    ['menuitem', true, '1', '2'],
    ['menuitem', true, null, null],
  ]);
  await evaluate(`window.__vmenu.menu.setAttribute('role', 'menubar'); window.__vmenu.syncVirtualRow(window.__vmenu.wrapper, window.__vmenu.menu);`);
  await evaluate('new Promise(r => queueMicrotask(() => setTimeout(r)))');
  expect(await read()).toEqual([
    [null, false, null, null],
    [null, false, null, null],
  ]);
}), 60000);

check('wasm applyProps marks authored menuitem roles and preserves projected menuitem on clear', () => inChrome(async evaluate => {
  const result = await evaluate(`(async () => {
    const { applyProps } = await import('/props.js');
    const menu = document.createElement('div');
    menu.setAttribute('role', 'menu');
    const btn = document.createElement('button');
    btn.textContent = 'Copy';
    menu.append(btn);
    document.body.append(menu);
    const wait = () => new Promise(r => queueMicrotask(() => setTimeout(r)));
    const state = () => [btn.getAttribute('role'), btn.hasAttribute('data-exact-menuitem')];
    await wait();
    const projected = state();
    // Clearing role on a projected menuitem keeps the menu projection in place.
    applyProps(btn, {}, ['role']);
    await wait();
    const afterProjectedClear = state();
    // Authoring role="menuitem" over a projected menuitem drops the projection mark so it survives leaving the menu.
    applyProps(btn, { role: 'menuitem' }, []);
    await wait();
    const authored = state();
    menu.setAttribute('role', 'menubar');
    await wait();
    const authoredInMenubar = state();
    // Returning to menu and clearing the authored role lets menu-rows.js restore the projected menuitem.
    menu.setAttribute('role', 'menu');
    applyProps(btn, {}, ['role']);
    await wait();
    const restoredProjected = state();
    menu.setAttribute('role', 'menubar');
    await wait();
    const clearedInMenubar = state();
    return { projected, afterProjectedClear, authored, authoredInMenubar, restoredProjected, clearedInMenubar };
  })()`);
  expect(result).toEqual({
    projected: ['menuitem', true],
    afterProjectedClear: ['menuitem', true],
    authored: ['menuitem', false],
    authoredInMenubar: ['menuitem', false],
    restoredProjected: ['menuitem', true],
    clearedInMenubar: [null, false],
  });
}), 60000);
