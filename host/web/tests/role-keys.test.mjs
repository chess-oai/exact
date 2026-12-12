import { hostFixtureFile as readFileSync, hostFixtureModule } from './glue-fixture.mjs';
// LLP 1166.000 D2 in a real browser: the cases the kernel's `role_step` and `role_tab_stop` answer
// (kernel/tables/role-key-cases.json, which kernel/tests/it/role_keys.rs runs) put to the web's own
// implementation, the input piece both web targets load (input-glue.js). Each case's tree is plain DOM under the
// root the piece watches, as radio-group.test.mjs mounts its group, and the keys are real ones (CDP key events), so
// the browser's own focus rules and Tab order apply.
// A node's `visibility`, like its `direction`, is its inline style.
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync as readPlainFile, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { open } from '../../../scripts/agent.mjs';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { withLook } from '../look.mjs';
import { serveBuildTree } from '../serve.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { readyPage } from './page.mjs';
import { fileURLToPath } from 'node:url';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const ROOT = resolve(WEB, '../..');
const { cases } = JSON.parse(readFileSync(new URL('../../../kernel/tables/role-key-cases.json', import.meta.url), 'utf8'));
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const page = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root"></div>
<script type="module">
  import { createInputHandlers } from './input-glue.js';
  const root = document.getElementById('exact-root');
  // What a key did: each press in the root (recorded before any listener; a link's navigation is held back), and
  // whether a listener consumed the key (read after them all).
  window.pressed = [];
  addEventListener('click', e => { if (root.contains(e.target)) { pressed.push(e.target.id); e.preventDefault(); } }, true);
  addEventListener('keydown', e => { window.consumed = e.defaultPrevented; });
  // A case's node as the hosts write one: its tag, \`role\`, literal attributes and \`direction\`. \`hidden\` is
  // \`display: none\` (the cases' \`_about\`), and a boolean attribute is present when true. A leaf's text is its id.
  const build = ({ id, tag = 'div', contract, role, attrs = {}, direction, visibility, children = [] }) => {
    const el = document.createElement(tag);
    el.id = id;
    if (role) el.setAttribute('role', role);
    for (const [name, value] of Object.entries(attrs)) {
      if (name === 'hidden') { if (value) el.style.display = 'none'; }
      else if (name === 'disabled' || name === 'inert') el.toggleAttribute(name, value === true);
      // Contract renders an empty destination as an anchor without href.
      else if (!(contract && name === 'href' && value === '')) el.setAttribute(name, String(value));
    }
    if (direction) el.style.direction = direction;
    if (visibility) el.style.visibility = visibility;
    if (children.length) el.append(...children.map(build)); else el.textContent = id;
    return el;
  };
  // A button before the group and one after it, to Tab from. When the case's \`axis\` is vertical, the group
  // has the mark the navigation glue gives a root tab bar when it draws the bar as a sidebar.
  window.mount = (tree, sidebar) => {
    const holder = document.createElement('div'), button = id => Object.assign(document.createElement('button'), { id, textContent: id });
    const group = build(tree);
    group.toggleAttribute('data-exact-sidebar-tabs', sidebar);
    holder.append(group);
    root.replaceChildren(button('before'), holder, button('after'));
    pressed.length = 0;
  };
  createInputHandlers({ root, views: new Map(), retiredViews: new Set(), ready: () => true, inertAncestor: el => el.closest('[inert]'), dispatch() {} });
  window.ready = true;
</script>`;

/** The page in headless Chrome: `test(evaluate, key)`, where `key(name, shift)` presses a real key, Shift held when `shift`. */
async function inChrome(test) {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(page); return; }
    const module = hostFixtureModule(req.url.slice(1));
    if (module === null) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(module);
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,400'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    const evaluate = async (expression) => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    const key = async (name, shift = false) => {
      for (const type of ['keyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key: name, code: name, windowsVirtualKeyCode: CODES[name], modifiers: shift ? 8 : 0 });
    };
    await test(evaluate, key);
  } finally {
    await suite.close();
    server.close();
  }
}

const CODES = { Tab: 9, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40 };
const ids = node => [node.id, ...(node.children ?? []).flatMap(ids)];
const nodes = node => [node, ...(node.children ?? []).flatMap(nodes)];
// The attributes kernel/tests/it/role_keys.rs maps; it refuses any other, and so does this.
const ATTRIBUTES = ['disabled', 'aria-disabled', 'aria-checked', 'aria-selected', 'aria-orientation', 'tabindex', 'inert', 'href', 'hidden'];
const mount = c => {
  if (c.axis !== undefined && c.axis !== 'vertical') throw new Error(`${c.name}: unknown orientation override ${c.axis}`);
  const unknown = nodes(c.tree).flatMap(n => Object.keys(n.attrs ?? {})).filter(name => !ATTRIBUTES.includes(name));
  if (unknown.length) throw new Error(`${c.name}: unknown case attribute ${unknown.join(', ')}`);
  return `mount(${JSON.stringify(c.tree)}, ${c.axis === 'vertical'})`;
};
/** Focuses the case's member, refusing a case whose member the browser will not focus. */
async function focus(evaluate, c) {
  const at = await evaluate(`${mount(c)}; document.getElementById(${JSON.stringify(c.focus)}).focus(); document.activeElement.id`);
  if (at !== c.focus) throw new Error(`${c.name}: ${c.focus} took no focus (${at} has it)`);
}

// A key case: the member the focus lands on and whether it is pressed, or `null` for a key that is not the group's,
// which moves nothing and is left to the page (not consumed). A destination that is the focused member is a key the
// group consumes without moving.
check('each key case moves the focus and presses as the kernel answers', () => inChrome(async (evaluate, key) => {
  const differ = [], keyed = cases.filter(c => c.key !== undefined);
  expect(keyed.length).toBeGreaterThan(0);
  for (const c of keyed) {
    await focus(evaluate, c);
    await evaluate('window.consumed = null');
    await key(c.key);
    const got = await evaluate('({ focus: document.activeElement.id, pressed: pressed.splice(0), consumed })');
    const { target, press } = c.expected;
    const want = target === null ? { focus: c.focus, pressed: [], consumed: false } : { focus: target, pressed: press ? [target] : [], consumed: true };
    if (!Bun.deepEquals(got, want)) differ.push(`${c.name}: got ${JSON.stringify(got)}, expected ${JSON.stringify(want)}`);
  }
  expect(differ).toEqual([]);
}), 120000);

// A Tab-stop case, as a person finds the stop: with nothing in the group focused, Tab from the button before it and
// Shift-Tab from the one after it each stop at the case's member and then leave, or pass the group when it has none.
// With a member focused, the stop is the member the piece leaves in the Tab order (a `tabIndex` of 0 or more) as Tab
// goes down, and the focus leaves the group. A menu sets no stop (D1), which on the web leaves each item its own: Tab
// reaches every one in turn.
check('each Tab-stop case stops where the kernel answers', () => inChrome(async (evaluate, key) => {
  const differ = [], stopped = cases.filter(c => c.stop !== undefined);
  expect(stopped.length).toBeGreaterThan(0);
  /** The members a walk of Tab (or Shift-Tab) from `from` to `to` focuses; any other place it reaches ends it. */
  const walk = async (members, from, to, shift) => {
    const seen = [];
    await evaluate(`document.getElementById('${from}').focus()`);
    for (let i = 0; i <= members.length; i++) {
      await key('Tab', shift);
      const at = await evaluate('document.activeElement.id');
      if (!members.includes(at)) return at === to ? seen : [...seen, `(${at || 'body'})`];
      seen.push(at);
    }
    return [...seen, '(no exit)'];
  };
  for (const c of stopped) {
    const members = ids(c.tree).slice(1), menu = c.tree.role === 'menu';
    if (menu && c.stop !== null) throw new Error(`${c.name}: a menu sets no stop`);
    let got, want;
    if (c.focus === null) {
      await evaluate(mount(c));
      const enter = menu ? members : c.stop === null ? [] : [c.stop];
      got = { tab: await walk(members, 'before', 'after', false), shiftTab: await walk(members, 'after', 'before', true) };
      want = { tab: enter, shiftTab: [...enter].reverse() };
    } else {
      await focus(evaluate, c);
      await key('Tab');
      got = await evaluate(`({ stops: ${JSON.stringify(members)}.filter(id => document.getElementById(id).tabIndex >= 0), focus: document.activeElement.id })`);
      want = menu ? { stops: members, focus: members[members.indexOf(c.focus) + 1] ?? 'after' } : { stops: c.stop === null ? [] : [c.stop], focus: 'after' };
    }
    if (!Bun.deepEquals(got, want)) differ.push(`${c.name}: got ${JSON.stringify(got)}, expected ${JSON.stringify(want)}`);
  }
  expect(differ).toEqual([]);
}), 120000);

// #550: a letter in a menu moves the focus to the next item whose label starts with what was typed in the last half
// second, as the WAI-ARIA menu pattern's type-ahead does: the same letter again goes on, wrapping, past a disabled item,
// and more letters refine the match. A letter no item starts is left to the page, and Space presses as before.
check('a letter in a menu moves the focus to the item it starts', () => inChrome(async (evaluate, key) => {
  const item = (id, attrs) => ({ id, tag: 'button', role: 'menuitem', ...(attrs ? { attrs } : {}) });
  await evaluate(`mount(${JSON.stringify({ id: 'bots', role: 'menu', children: [item('Ada'), item('Bishop'), item('Cortana'), item('Dax', { disabled: true }), item('Data'), item('Dora'), item('Eve')] })}, false); document.getElementById('Cortana').focus()`);
  const typed = async (name, wait = 0) => {
    if (wait) await Bun.sleep(wait);
    await evaluate('window.consumed = null');
    await key(name);
    return evaluate('[document.activeElement.id, consumed, pressed.splice(0).length]');
  };
  for (const id of ['Data', 'Dora', 'Data']) expect(await typed('d')).toEqual([id, true, 0]);
  expect(await typed('a', 600)).toEqual(['Ada', true, 0]);
  expect(await typed('D', 600)).toEqual(['Data', true, 0]);
  expect(await typed('o')).toEqual(['Dora', true, 0]);
  expect(await typed('z', 600)).toEqual(['Dora', false, 0]);
  expect(await typed(' ', 600)).toEqual(['Dora', false, 1]);

  // Menu arrows, Home/End and type-ahead skip rows disabled by an ancestor <fieldset disabled>
  // (while keeping a button inside the fieldset's first <legend>, which HTML leaves enabled).
  const fs = (id, children) => ({ id, tag: 'fieldset', attrs: { disabled: true }, children });
  await evaluate(`mount(${JSON.stringify({
    id: 'fs-menu', role: 'menu', children: [
      fs('fs-top', [item('TopDisabled')]),
      item('Alpha'),
      fs('fs-mid', [{ id: 'leg', tag: 'legend', children: [item('BetaLegend')] }, item('CharlieDisabled'), item('DeltaDisabled')]),
      item('DoraEnabled'),
      fs('fs-end', [item('EndDisabled')]),
    ],
  })}, false); document.getElementById('Alpha').focus()`);
  await key('ArrowDown'); expect(await evaluate('document.activeElement.id')).toBe('BetaLegend');
  await key('ArrowDown'); expect(await evaluate('document.activeElement.id')).toBe('DoraEnabled');
  await key('ArrowUp'); expect(await evaluate('document.activeElement.id')).toBe('BetaLegend');
  await key('End'); expect(await evaluate('document.activeElement.id')).toBe('DoraEnabled');
  await key('Home'); expect(await evaluate('document.activeElement.id')).toBe('Alpha');
  expect(await typed('c', 600)).toEqual(['Alpha', false, 0]);
  expect(await typed('d', 600)).toEqual(['DoraEnabled', true, 0]);

  // Type-ahead buffers are scoped to one menu (and its opening): switching to a submenu or reopening
  // within 500 ms starts fresh, and Space activates instead of appending to the previous menu's buffer.
  await evaluate(`(() => {
    const root = document.getElementById('exact-root');
    const makeMenu = (id, labels) => {
      const m = document.createElement('div'); m.id = id; m.setAttribute('role', 'menu');
      for (const label of labels) {
        const b = document.createElement('button'); b.id = id + '-' + label; b.setAttribute('role', 'menuitem'); b.textContent = label;
        m.append(b);
      }
      return m;
    };
    const outer = makeMenu('outer', ['Alpha', 'Bravo']);
    const sub = makeMenu('sub', ['Apple', 'Banana', 'Cherry', '🍎Red', '🍎Green']);
    outer.exactOpened = 1; sub.exactOpened = 2;
    root.replaceChildren(outer, sub);
    document.getElementById('outer-Alpha').focus();
    pressed.length = 0;
  })()`);
  expect(await typed('b')).toEqual(['outer-Bravo', true, 0]);
  await evaluate(`document.getElementById('sub-Cherry').focus()`);
  // Within 500 ms in the submenu: 'a' matches Apple (not 'ba' -> Banana).
  expect(await typed('a')).toEqual(['sub-Apple', true, 0]);
  // Back in outer menu within 500 ms: Space activates instead of continuing the submenu's buffer.
  await evaluate(`document.getElementById('outer-Bravo').focus()`);
  expect(await typed(' ')).toEqual(['outer-Bravo', false, 1]);
  // Reopening the same menu within 500 ms resets its buffer.
  await evaluate(`document.getElementById('sub-Cherry').focus()`);
  expect(await typed('b')).toEqual(['sub-Banana', true, 0]);
  await evaluate(`document.getElementById('sub').exactOpened = 3; document.getElementById('sub-Cherry').focus()`);
  expect(await typed('a')).toEqual(['sub-Apple', true, 0]);
  expect(await typed('🍎', 600)).toEqual(['sub-🍎Red', true, 0]);
  expect(await typed('🍎')).toEqual(['sub-🍎Green', true, 0]);
}), 60000);

// #3621: on the web JS target, ArrowDown and ArrowUp on a focused menu button open a closed `role="menu"` popover
// with the button as its source, highlighted on its first or last usable row, without changing Enter/Space,
// key= preventDefault(), non-menu popovers, hide invokers, submenu rows, modifiers, repeat, or contextPopover sources.
check('ArrowDown and ArrowUp on a menu button open the menu at its first and last usable rows', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-menu-button-keys-'));
  const dist = resolve(dir, 'dist');
  let server, session;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Menu button keys', app: { id: 'com.example.menukeys', name: 'Menu button keys' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state picked = ""
  state flipTarget = "m-flip-a"
  state flipCmdTarget = "m-flip-a"
  state flipPlainTarget = "m-flip-a"
  action pick(v: string)
    picked = v
  action guardKey(k: string)
    if k == "ArrowDown"
      preventDefault()
  action openWorkaround(k: string)
    if k == "ArrowDown"
      preventDefault()
      showPopover("m", source="workaround-btn")
      focus("two-btn")
  action flipToB
    flipTarget = "m-flip-b"
  action flipCmdToB
    flipCmdTarget = "m-flip-b"
  action flipToPlain
    flipPlainTarget = "plain-pop"
  action focusOutside
    focus("outside-btn")
  action tabKey(k: string)
    if k == "Home" or k == "End"
      focus("outside-btn")
  view
    main
      button popovertarget="m" testId="menu-button"
        text "More"
      view id="m" popover="auto" role="menu" aria-label="Actions"
        button press=pick("one") popovertarget="m" popovertargetaction="hide" testId="one"
          text "One"
        button id="two-btn" press=pick("two") popovertarget="m" popovertargetaction="hide" testId="two"
          text "Two"
      button popovertarget="m-tail" testId="tail-button"
        text "Tail"
      view id="m-tail" popover="auto" role="menu" aria-label="Tail"
        button testId="a"
          text "A"
        button testId="b"
          text "B"
        button disabled=true testId="c"
          text "C"
      button popovertarget="m-empty" testId="empty-button"
        text "Empty"
      view id="m-empty" popover="auto" role="menu" aria-label="Empty"
        button disabled=true testId="only-off"
          text "Off"
      button popovertarget="m-auto" testId="auto-button"
        text "Autofocus"
      view id="m-auto" popover="auto" role="menu" aria-label="Autofocus"
        button testId="auto-one"
          text "Auto 1"
        button autofocus=true testId="auto-two"
          text "Auto 2"
      button popovertarget="m" key=guardKey testId="guarded"
        text "Guarded"
      button id="workaround-btn" popovertarget="m" key=openWorkaround testId="workaround"
        text "Workaround"
      button commandfor="m" command="show-popover" testId="cmd-show"
        text "Command show"
      button commandfor="m" command="toggle-popover" testId="cmd-toggle"
        text "Command toggle"
      button commandfor="m" command="hide-popover" testId="cmd-hide"
        text "Command hide"
      button popovertarget="plain-pop" testId="plain-button"
        text "Plain"
      view id="plain-pop" popover="auto"
        button testId="plain-row"
          text "Plain row"
      button commandfor="dlg" command="show-modal" testId="dlg-button"
        text "Dialog"
      dialog id="dlg"
        button commandfor="dlg" command="close" testId="dlg-close"
          text "Close"
      button popovertarget="sel" testId="sel-button"
        text "Select"
      select id="sel" aria-label="Choose"
        option "Alpha" value="a"
      button popovertarget="m" popovertargetaction="hide" testId="hide-button"
        text "Hide"
      button popovertarget="m" aria-disabled="true" testId="aria-off"
        text "Aria off"
      button contextPopover="m" testId="ctx-button"
        text "Context"
      button popovertarget="m" contextPopover="m-tail" testId="dual-ctx-button"
        text "Dual"
      button popovertarget="m-sub" testId="sub-opener"
        text "With sub"
      view id="m-sub" popover="auto" role="menu" aria-label="Parent"
        button popovertarget="sub-menu" testId="sub-trigger"
          text "More"
        button testId="sub-after"
          text "After"
      view id="sub-menu" popover="auto" role="menu" aria-label="Sub"
        button testId="sub-item"
          text "Sub"
      button popovertarget=flipTarget press=flipToB testId="flip-button"
        text "Flip"
      button commandfor=flipCmdTarget command="show-popover" press=flipCmdToB testId="flip-cmd-button"
        text "Flip cmd"
      button popovertarget=flipPlainTarget press=flipToPlain testId="flip-plain-button"
        text "Flip plain"
      button popovertarget="m" press=focusOutside testId="press-focus-btn"
        text "Press focus"
      view id="m-flip-a" popover="auto" role="menu" aria-label="Flip A"
        button testId="fa-one"
          text "FA1"
        button testId="fa-two"
          text "FA2"
      view id="m-flip-b" popover="auto" role="menu" aria-label="Flip B"
        button testId="fb-one"
          text "FB1"
        button testId="fb-two"
          text "FB2"
      view role="tablist"
        button role="tab" aria-selected="true" key=tabKey testId="tab-first"
          text "Tab 1"
        button role="tab" aria-selected="false" popovertarget="m" testId="tab-menu"
          text "Tab menu"
        button role="tab" aria-selected="false" key=tabKey testId="tab-last"
          text "Tab 2"
      button id="outside-btn" testId="outside-btn"
        text "Outside"
      text picked testId="picked"
`);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'menukeys', '--out', dist, '--render', 'none'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = createServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    session = await open({ host: 'web', app: dir, url: `http://127.0.0.1:${server.address().port}/`, size: [600, 800] });
    await session.clock('settle');
    const evaluate = expr => session.carrier.evaluate(expr);
    await evaluate(`(() => {
      window.toggles = [];
      window.beforeToggles = [];
      window.commands = [];
      window.cancelCommand = false;
      window.focusOutsideOnOpen = false;
      addEventListener('beforetoggle', e => {
        if (e.newState === 'open') window.beforeToggles.push([e.target.id, e.source?.dataset?.testid ?? null]);
      }, true);
      document.getElementById('m').addEventListener('beforetoggle', e => {
        if (e.newState === 'open' && window.focusOutsideOnOpen) document.getElementById('outside-btn').focus({ preventScroll: true });
      });
      addEventListener('toggle', e => { if (e.newState === 'open') window.toggles.push([e.target.id, e.source?.dataset?.testid ?? null]); }, true);
      document.getElementById('m').addEventListener('command', e => {
        window.commands.push([e.command, e.source?.dataset?.testid ?? null, e.isTrusted, e.composed]);
        if (window.cancelCommand || !e.isTrusted || !e.composed) e.preventDefault();
      });
      document.getElementById('m-flip-b').addEventListener('command', e => {
        window.commands.push([e.command, e.source?.dataset?.testid ?? null, e.isTrusted, e.composed]);
      });
      Object.defineProperty(window, 'consumed', { get: () => window.lastKey?.defaultPrevented ?? null });
      addEventListener('keydown', e => {
        if (window.blockWindowKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) e.preventDefault();
        window.lastKey = e;
      });
    })()`);
    const sendKey = async (name, { modifiers = 0, text, autoRepeat = false } = {}) => {
      const code = { Enter: 13, Escape: 27, ' ': 32, ...CODES }[name];
      const keyCode = name === ' ' ? 'Space' : name;
      await evaluate('window.lastKey = null; window.toggles.length = 0; window.beforeToggles.length = 0; window.commands.length = 0;');
      for (const type of ['keyDown', 'keyUp']) {
        await session.carrier.call('Input.dispatchKeyEvent', {
          type, key: name, code: keyCode, windowsVirtualKeyCode: code, modifiers,
          ...(type === 'keyDown' && autoRepeat ? { autoRepeat: true } : {}),
          ...(type === 'keyDown' && text ? { text } : {}),
        });
      }
      await session.clock('settle');
    };
    const focusButton = id => evaluate(`document.querySelector('[data-testid="${id}"]').focus()`);
    const menuState = (menuId, buttonId) => evaluate(`(() => {
      const m = document.getElementById(${JSON.stringify(menuId)}), b = document.querySelector('[data-testid="${buttonId}"]'), a = document.activeElement, r = m.getBoundingClientRect();
      return {
        open: m.matches(':popover-open'),
        focused: a?.dataset?.testid ?? a?.id ?? null,
        quiet: m.hasAttribute('data-exact-quiet'),
        washed: a?.matches?.('button') ? getComputedStyle(a).backgroundImage !== 'none' : false,
        marked: b.hasAttribute('data-exact-open'),
        beforeToggle: window.beforeToggles.at(-1) ?? null,
        toggle: window.toggles.at(-1) ?? null,
        rect: [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)],
        consumed: window.consumed,
      };
    })()`);

    // Baseline Enter and Space: open on first row, highlighted, source recorded, placement measured.
    await focusButton('menu-button');
    await sendKey('Enter', { text: '\r' });
    const byEnter = await menuState('m', 'menu-button');
    expect(byEnter).toMatchObject({ open: true, focused: 'one', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'menu-button'], toggle: ['m', 'menu-button'] });
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('menu-button');

    await sendKey(' ', { text: ' ' });
    expect(await menuState('m', 'menu-button')).toMatchObject({ open: true, focused: 'one', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'menu-button'], toggle: ['m', 'menu-button'], rect: byEnter.rect });
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('menu-button');

    // After a pointer open sets keyboard=false, ArrowDown still opens highlighted with identical source and placement.
    await session.tap('menu-button');
    await session.clock('settle');
    expect(await evaluate('document.getElementById("m").hasAttribute("data-exact-quiet")')).toBe(true);
    await sendKey('Escape');
    await sendKey('ArrowDown');
    const byDown = await menuState('m', 'menu-button');
    expect(byDown).toEqual({ open: true, focused: 'one', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'menu-button'], toggle: ['m', 'menu-button'], rect: byEnter.rect, consumed: true });
    await sendKey('Escape');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([false, 'menu-button']);

    // ArrowUp opens on last usable row, highlighted, identical source and placement; Escape returns focus.
    await sendKey('ArrowUp');
    const byUp = await menuState('m', 'menu-button');
    expect(byUp).toEqual({ open: true, focused: 'two', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'menu-button'], toggle: ['m', 'menu-button'], rect: byEnter.rect, consumed: true });
    await sendKey('Escape');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([false, 'menu-button']);

    // Disabled last row: ArrowUp lands on last usable row.
    await focusButton('tail-button');
    await sendKey('ArrowUp');
    expect(await menuState('m-tail', 'tail-button')).toMatchObject({ open: true, focused: 'b', quiet: false, washed: true, marked: true, toggle: ['m-tail', 'tail-button'] });
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('tail-button');

    // Empty / all-disabled menu: menu itself takes focus as on Enter, and Escape restores button focus and tabindex.
    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await focusButton('empty-button');
      await sendKey(arrow);
      expect(await menuState('m-empty', 'empty-button')).toMatchObject({ open: true, focused: 'm-empty', marked: true, toggle: ['m-empty', 'empty-button'], consumed: true });
      await sendKey('Escape');
      expect(await evaluate('[document.activeElement.dataset.testid, document.getElementById("m-empty").getAttribute("tabindex")]')).toEqual(['empty-button', null]);
    }

    // Authored autofocus and handler focus set while opening win over the arrow's default row.
    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await focusButton('auto-button');
      await sendKey(arrow);
      expect(await menuState('m-auto', 'auto-button')).toMatchObject({ open: true, focused: 'auto-two', quiet: false, marked: true, toggle: ['m-auto', 'auto-button'], consumed: true });
      await sendKey('Escape');
      expect(await evaluate('document.activeElement.dataset.testid')).toBe('auto-button');
    }
    await evaluate('window.focusOutsideOnOpen = true');
    await focusButton('menu-button');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, 'outside-btn']);
    await evaluate('window.focusOutsideOnOpen = false');
    await sendKey('Escape');

    // A button whose press handler focuses an outside control (including passing it as showPopover source) or blurs keeps that focus when ArrowUp/ArrowDown opens its menu.
    for (const arrow of ['ArrowUp', 'ArrowDown']) {
      await focusButton('press-focus-btn');
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `press focus ${arrow}`).toEqual([true, 'outside-btn']);
      await sendKey('Escape');
    }
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const srcBtn = document.createElement('button');
      srcBtn.setAttribute('popovertarget', 'm');
      srcBtn.setAttribute('popovertargetaction', 'show');
      srcBtn.dataset.testid = 'press-source-btn';
      srcBtn.textContent = 'Press source';
      srcBtn.addEventListener('click', () => {
        const out = document.getElementById('outside-btn');
        out.focus({ preventScroll: true });
        document.getElementById('m').showPopover({ source: out });
      });
      const blurBtn = document.createElement('button');
      blurBtn.setAttribute('popovertarget', 'm');
      blurBtn.dataset.testid = 'press-blur-btn';
      blurBtn.textContent = 'Press blur';
      blurBtn.addEventListener('click', () => blurBtn.blur());
      root.append(srcBtn, blurBtn);
    })()`);
    for (const arrow of ['ArrowUp', 'ArrowDown']) {
      await focusButton('press-source-btn');
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `press source ${arrow}`).toEqual([true, 'outside-btn']);
      await sendKey('Escape');
      await focusButton('press-blur-btn');
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement === document.body]'), `press blur ${arrow}`).toEqual([true, true]);
      await sendKey('Escape');
    }

    // A button whose press opens a manual menu before native activation opens its target menu focuses only the top menu.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const manual = document.createElement('div');
      manual.id = 'm-manual';
      manual.setAttribute('popover', 'manual');
      manual.setAttribute('role', 'menu');
      for (const [id, label] of [['man-one', 'Man 1'], ['man-two', 'Man 2']]) {
        const item = document.createElement('button');
        item.dataset.testid = id; item.textContent = label;
        manual.append(item);
      }
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm');
      btn.dataset.testid = 'manual-then-target';
      btn.textContent = 'Manual then target';
      btn.addEventListener('click', () => manual.showPopover());
      root.append(manual, btn);
    })()`);
    for (const [arrow, want] of [['ArrowUp', 'two'], ['ArrowDown', 'one']]) {
      await focusButton('manual-then-target');
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m-manual").matches(":popover-open"), document.getElementById("m").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `manual+target ${arrow}`).toEqual([true, true, want]);
      await sendKey('Escape');
      await evaluate('document.getElementById("m-manual").hidePopover()');
    }

    // Two manual menus opened in one click where the upper closes in a microtask before either toggle:
    // the surviving menu receives the requested first or last row focus, matching Enter.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const top = document.createElement('div');
      top.id = 'm-manual-top';
      top.setAttribute('popover', 'manual');
      top.setAttribute('role', 'menu');
      for (const id of ['mt-one', 'mt-two']) {
        const item = document.createElement('button');
        item.dataset.testid = id; item.textContent = id;
        top.append(item);
      }
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-manual');
      btn.dataset.testid = 'two-manuals-btn';
      btn.textContent = 'Two manuals';
      btn.addEventListener('click', e => {
        e.preventDefault();
        document.getElementById('m-manual').showPopover();
        top.showPopover();
        queueMicrotask(() => top.hidePopover());
      });
      root.append(top, btn);
    })()`);
    for (const [key, extra, want] of [['Enter', { text: '\r' }, 'man-one'], ['ArrowDown', {}, 'man-one'], ['ArrowUp', {}, 'man-two']]) {
      await focusButton('two-manuals-btn');
      await sendKey(key, extra);
      expect(await evaluate('[document.getElementById("m-manual").matches(":popover-open"), document.getElementById("m-manual-top").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `two manuals ${key}`).toEqual([true, false, want]);
      await evaluate('document.getElementById("m-manual").hidePopover()');
    }

    // A window-level bubble keydown handler calling preventDefault() (registered after createInputHandlers) suppresses menu opening with zero clicks.
    await evaluate(`(() => {
      window.winBlockClicks = 0;
      document.querySelector('[data-testid="menu-button"]').addEventListener('click', () => { window.winBlockClicks++; });
      window.blockWindowKey = true;
    })()`);
    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await evaluate('window.winBlockClicks = 0');
      await focusButton('menu-button');
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null, window.winBlockClicks]'), `window prevent ${arrow}`).toEqual([false, 'menu-button', 0]);
    }
    await evaluate('window.blockWindowKey = false');

    // Authored key= handler preventing ArrowDown keeps menu closed; unprevented ArrowUp opens it; a key= workaround keeps working.
    await focusButton('guarded');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([false, 'guarded']);
    await sendKey('ArrowUp');
    expect(await menuState('m', 'guarded')).toMatchObject({ open: true, focused: 'two', toggle: ['m', 'guarded'] });
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('guarded');
    await focusButton('workaround');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, 'two']);
    await sendKey('Escape');

    // commandfor show-popover and toggle-popover open via native trusted, composed command activation; hide-popover and cancelled commands do not.
    await focusButton('cmd-show');
    await sendKey('Enter', { text: '\r' });
    expect(await menuState('m', 'cmd-show')).toMatchObject({ open: true, focused: 'one', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'cmd-show'], toggle: ['m', 'cmd-show'] });
    expect(await evaluate('window.commands')).toEqual([['show-popover', 'cmd-show', true, true]]);
    await sendKey('Escape');
    await sendKey('ArrowDown');
    expect(await menuState('m', 'cmd-show')).toMatchObject({ open: true, focused: 'one', quiet: false, washed: true, marked: true, beforeToggle: ['m', 'cmd-show'], toggle: ['m', 'cmd-show'] });
    expect(await evaluate('window.commands')).toEqual([['show-popover', 'cmd-show', true, true]]);
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('cmd-show');
    await sendKey('ArrowUp');
    expect(await menuState('m', 'cmd-show')).toMatchObject({ open: true, focused: 'two', beforeToggle: ['m', 'cmd-show'], toggle: ['m', 'cmd-show'] });
    expect(await evaluate('window.commands')).toEqual([['show-popover', 'cmd-show', true, true]]);
    await sendKey('Escape');
    await evaluate('window.cancelCommand = true');
    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await sendKey(arrow);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed, window.commands]')).toEqual([false, 'cmd-show', true, [['show-popover', 'cmd-show', true, true]]]);
    }
    await evaluate('window.cancelCommand = false');
    await focusButton('cmd-toggle');
    await sendKey('ArrowUp');
    expect(await menuState('m', 'cmd-toggle')).toMatchObject({ open: true, focused: 'two', beforeToggle: ['m', 'cmd-toggle'], toggle: ['m', 'cmd-toggle'] });
    expect(await evaluate('window.commands')).toEqual([['toggle-popover', 'cmd-toggle', true, true]]);
    await sendKey('Escape');
    await focusButton('cmd-hide');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed]')).toEqual([false, 'cmd-hide', false]);

    // Press action retargeting popovertarget/commandfor from menu A to menu B applies entry direction to B; retargeting to a plain popover applies no menu focus.
    await focusButton('flip-button');
    await sendKey('ArrowUp');
    expect(await evaluate('document.getElementById("m-flip-a").matches(":popover-open")')).toBe(false);
    expect(await menuState('m-flip-b', 'flip-button')).toMatchObject({ open: true, focused: 'fb-two', quiet: false, washed: true, marked: true, toggle: ['m-flip-b', 'flip-button'] });
    await sendKey('Escape');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('flip-button');
    await focusButton('flip-cmd-button');
    await sendKey('ArrowUp');
    expect(await menuState('m-flip-b', 'flip-cmd-button')).toMatchObject({ open: true, focused: 'fb-two', quiet: false, washed: true, marked: true, toggle: ['m-flip-b', 'flip-cmd-button'] });
    expect(await evaluate('window.commands')).toEqual([['show-popover', 'flip-cmd-button', true, true]]);
    await sendKey('Escape');
    await focusButton('flip-plain-button');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("plain-pop").matches(":popover-open"), document.getElementById("m-flip-a").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, false, 'flip-plain-button']);
    await sendKey('Escape');

    // Home on the first tab / End on the last tab preserves base `next === event.target` no-move when a key= handler moves focus outside.
    for (const [tab, k] of [['tab-first', 'Home'], ['tab-last', 'End']]) {
      await focusButton(tab);
      await sendKey(k);
      expect(await evaluate('document.activeElement.dataset.testid'), `${tab} ${k}`).toBe('outside-btn');
    }

    // One-sidedness: plain popover, dialog, select, hide, aria-disabled, contextPopover, tablist button, plain button, modifiers and repeat leave everything untouched.
    for (const [btn, checkOpen] of [
      ['plain-button', 'document.getElementById("plain-pop").matches(":popover-open")'],
      ['dlg-button', 'document.getElementById("dlg").open'],
      ['sel-button', 'document.getElementById("sel").matches(":open")'],
      ['hide-button', 'document.getElementById("m").matches(":popover-open")'],
      ['aria-off', 'document.getElementById("m").matches(":popover-open")'],
      ['ctx-button', 'document.getElementById("m").matches(":popover-open")'],
      ['tab-menu', 'document.getElementById("m").matches(":popover-open")'],
      ['outside-btn', 'document.getElementById("m").matches(":popover-open")'],
    ]) {
      for (const arrow of ['ArrowDown', 'ArrowUp']) {
        await focusButton(btn);
        await sendKey(arrow);
        expect(await evaluate(`[${checkOpen}, document.activeElement.dataset.testid, window.consumed]`), `${btn} ${arrow}`).toEqual([false, btn, false]);
      }
    }
    for (const modifiers of [1, 2, 4, 8]) {
      await focusButton('menu-button');
      await sendKey('ArrowDown', { modifiers });
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed]'), `mod ${modifiers}`).toEqual([false, 'menu-button', false]);
    }
    for (const arrow of ['ArrowDown', 'ArrowUp']) {
      await focusButton('menu-button');
      await sendKey(arrow, { autoRepeat: true });
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed]'), `repeat ${arrow}`).toEqual([false, 'menu-button', false]);
    }
    // A form's submit or reset button does not invoke a popover.
    await evaluate(`(() => {
      const f = document.createElement('form');
      f.addEventListener('submit', e => e.preventDefault());
      for (const type of ['submit', 'reset']) {
        const b = document.createElement('button');
        b.type = type; b.setAttribute('popovertarget', 'm'); b.dataset.testid = 'form-' + type; b.textContent = type;
        f.append(b);
      }
      document.getElementById('exact-root').append(f);
    })()`);
    for (const btn of ['form-submit', 'form-reset']) {
      await focusButton(btn);
      await sendKey('ArrowDown');
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed]'), btn).toEqual([false, btn, false]);
    }
    // Inherited aria-disabled="true" refuses activation without clicking; a nearer aria-disabled="false" restores it.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      window.inhClicks = 0;
      const wrap = document.createElement('div');
      wrap.setAttribute('aria-disabled', 'true');
      const off = document.createElement('button');
      off.setAttribute('popovertarget', 'm'); off.dataset.testid = 'inh-off'; off.textContent = 'Inherited off';
      off.addEventListener('click', () => { window.inhClicks++; });
      const empty = document.createElement('button');
      empty.setAttribute('popovertarget', 'm'); empty.setAttribute('aria-disabled', ''); empty.dataset.testid = 'inh-empty'; empty.textContent = 'Empty override';
      empty.addEventListener('click', () => { window.inhClicks++; });
      const onSelf = document.createElement('button');
      onSelf.setAttribute('popovertarget', 'm'); onSelf.setAttribute('aria-disabled', 'false'); onSelf.dataset.testid = 'inh-on-self'; onSelf.textContent = 'Self override';
      const mid = document.createElement('div');
      mid.setAttribute('aria-disabled', 'false');
      const onMid = document.createElement('button');
      onMid.setAttribute('popovertarget', 'm'); onMid.dataset.testid = 'inh-on-mid'; onMid.textContent = 'Mid override';
      mid.append(onMid);
      wrap.append(off, empty, onSelf, mid);
      root.append(wrap);
    })()`);
    for (const btn of ['inh-off', 'inh-empty']) {
      for (const arrow of ['ArrowDown', 'ArrowUp']) {
        await evaluate('window.inhClicks = 0');
        await focusButton(btn);
        await sendKey(arrow);
        expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed, window.inhClicks]'), `${btn} ${arrow}`).toEqual([false, btn, false, 0]);
      }
    }
    for (const btn of ['inh-on-self', 'inh-on-mid']) {
      for (const [arrow, want] of [['ArrowDown', 'one'], ['ArrowUp', 'two']]) {
        await focusButton(btn);
        await sendKey(arrow);
        expect(await menuState('m', btn), `${btn} ${arrow}`).toMatchObject({ open: true, focused: want, quiet: false, marked: true, consumed: true });
        await sendKey('Escape');
      }
    }

    // Menu rows inside role="group" aria-disabled="true" are skipped (including empty aria-disabled=""), while a descendant aria-disabled="false" override stays usable.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const mkMenu = (btnId, menuId) => {
        const b = document.createElement('button');
        b.setAttribute('popovertarget', menuId); b.dataset.testid = btnId; b.textContent = btnId;
        const m = document.createElement('div');
        m.id = menuId; m.setAttribute('popover', 'auto'); m.setAttribute('role', 'menu');
        root.append(b, m);
        return m;
      };
      const mkItem = (id, parent, attr) => {
        const b = document.createElement('button');
        b.dataset.testid = id; b.textContent = id;
        if (attr !== undefined) b.setAttribute('aria-disabled', attr);
        parent.append(b);
      };
      const mDis = mkMenu('grp-dis-btn', 'm-grp-dis');
      mkItem('gd-one', mDis);
      const gDis = document.createElement('div');
      gDis.setAttribute('role', 'group'); gDis.setAttribute('aria-disabled', 'true');
      mkItem('gd-off', gDis);
      mkItem('gd-empty', gDis, '');
      mDis.append(gDis);
      const mOvr = mkMenu('grp-ovr-btn', 'm-grp-ovr');
      const gOvr = document.createElement('div');
      gOvr.setAttribute('role', 'group'); gOvr.setAttribute('aria-disabled', 'true');
      mkItem('go-off-first', gOvr);
      mkItem('go-on', gOvr, 'false');
      mkItem('go-off-last', gOvr);
      mOvr.append(gOvr);
    })()`);
    await focusButton('grp-dis-btn');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("m-grp-dis").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), 'grp-dis ArrowUp').toEqual([true, 'gd-one']);
    await sendKey('Escape');
    for (const [key, extra] of [['Enter', { text: '\r' }], ['ArrowDown', {}], ['ArrowUp', {}]]) {
      await focusButton('grp-ovr-btn');
      await sendKey(key, extra);
      expect(await evaluate('[document.getElementById("m-grp-ovr").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `grp-ovr ${key}`).toEqual([true, 'go-on']);
      await sendKey('Escape');
    }

    // While a menu is already open, an arrow from a closed menu's button outside enters the open menu on top instead of opening its own.
    await session.tap('menu-button');
    await session.clock('settle');
    await focusButton('tail-button');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.getElementById("m-tail").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, false, 'one']);
    await sendKey('Escape');
    await session.tap('menu-button');
    await session.clock('settle');
    await focusButton('tail-button');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.getElementById("m-tail").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, false, 'two']);
    await sendKey('Escape');

    // Inside an open menu, ArrowDown on a submenu trigger moves to the next row without opening the submenu.
    await focusButton('sub-opener');
    await sendKey('ArrowDown');
    expect(await evaluate('document.activeElement.dataset.testid')).toBe('sub-trigger');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("sub-menu").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([false, 'sub-after']);
    await sendKey('Escape');

    // A button with both popovertarget and contextPopover keeps primary menu-button arrows for its popovertarget and never opens the contextPopover.
    for (const [key, extra, want] of [['Enter', { text: '\r' }, 'one'], ['ArrowDown', {}, 'one'], ['ArrowUp', {}, 'two']]) {
      await focusButton('dual-ctx-button');
      await sendKey(key, extra);
      expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.getElementById("m-tail").matches(":popover-open"), document.activeElement.dataset.testid]'), `dual ${key}`).toEqual([true, false, want]);
      await sendKey('Escape');
    }

    // One key activates a button at most once even with contenteditable="false" and a command listener that cancels and opens another menu; contenteditable="true" leaves arrows to editing.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const ceFalse = document.createElement('button');
      ceFalse.setAttribute('contenteditable', 'false');
      ceFalse.setAttribute('commandfor', 'm');
      ceFalse.setAttribute('command', 'show-popover');
      ceFalse.dataset.testid = 'ce-false';
      ceFalse.textContent = 'CE False';
      window.ceClicks = 0;
      window.redirectCommand = false;
      ceFalse.addEventListener('click', () => {
        window.ceClicks++;
        if (window.ceClicks >= 3) document.getElementById('outside-btn').focus();
      });
      document.getElementById('m').addEventListener('command', e => {
        if (!window.redirectCommand) return;
        e.preventDefault();
        document.getElementById('m-tail').showPopover();
      });
      const ceTrue = document.createElement('button');
      ceTrue.setAttribute('contenteditable', 'true');
      ceTrue.setAttribute('popovertarget', 'm');
      ceTrue.dataset.testid = 'ce-true';
      ceTrue.textContent = 'CE True';
      root.append(ceFalse, ceTrue);
    })()`);
    await session.carrier.call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 599, y: 799 });
    await evaluate('window.ceClicks = 0; window.redirectCommand = true');
    await focusButton('ce-false');
    await sendKey('ArrowUp');
    expect(await evaluate('[window.ceClicks, window.commands.length, document.getElementById("m").matches(":popover-open"), document.getElementById("m-tail").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([1, 1, false, true, 'b']);
    await evaluate('window.redirectCommand = false');
    await sendKey('Escape');
    // While another menu is already open, a contenteditable="false" menu button does not open its own menu.
    await session.tap('tail-button');
    await session.clock('settle');
    await evaluate('window.ceClicks = 0');
    await focusButton('ce-false');
    await sendKey('ArrowDown');
    expect(await evaluate('[window.ceClicks, document.getElementById("m").matches(":popover-open"), document.getElementById("m-tail").matches(":popover-open")]')).toEqual([0, false, true]);
    await sendKey('Escape');
    // Park the pointer off any menu opened below (the pre-existing layout-induced pointerover focus theft is queued separately).
    await session.carrier.call('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 599, y: 799 });
    await focusButton('ce-true');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement.dataset.testid, window.consumed]')).toEqual([false, 'ce-true', false]);

    // Opening focus preserves page scroll and menu placement identically to Enter.
    await evaluate(`(() => {
      document.body.style.height = '3000px';
      const root = document.getElementById('exact-root');
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-pos');
      btn.dataset.testid = 'pos-btn';
      btn.textContent = 'Positioned';
      btn.style.cssText = 'position:absolute;top:1480px;left:20px';
      const pop = document.createElement('div');
      pop.id = 'm-pos';
      pop.setAttribute('popover', 'auto');
      pop.setAttribute('role', 'menu');
      pop.style.cssText = 'position:absolute;inset:auto;top:1400px;left:20px;margin:0';
      for (const [id, label] of [['pos-one', 'One'], ['pos-two', 'Two']]) {
        const item = document.createElement('button');
        item.dataset.testid = id;
        item.textContent = label;
        pop.append(item);
      }
      root.append(btn, pop);
    })()`);
    const openPositioned = async (key, extra) => {
      await evaluate('window.scrollTo(0, 1440); document.querySelector("[data-testid=pos-btn]").focus({ preventScroll: true })');
      await sendKey(key, extra);
      const state = await evaluate(`(() => {
        const r = document.getElementById('m-pos').getBoundingClientRect();
        return { scrollY: Math.round(window.scrollY), focused: document.activeElement?.dataset?.testid ?? null, rect: [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)] };
      })()`);
      await sendKey('Escape');
      return state;
    };
    const posEnter = await openPositioned('Enter', { text: '\r' });
    const posDown = await openPositioned('ArrowDown', {});
    const posUp = await openPositioned('ArrowUp', {});
    expect(posEnter).toMatchObject({ scrollY: 1440, focused: 'pos-one' });
    expect(posDown).toEqual({ scrollY: 1440, focused: 'pos-one', rect: posEnter.rect });
    expect(posUp).toEqual({ scrollY: 1440, focused: 'pos-two', rect: posEnter.rect });
    await evaluate('window.scrollTo(0, 0); document.body.style.height = ""');

    // Eligibility matches menuFocus: rows in a modal dialog beneath an inert ancestor are usable, and buttons in a disabled fieldset are skipped.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const wrap = document.createElement('div');
      wrap.inert = true;
      const dlg = document.createElement('dialog');
      dlg.id = 'inert-modal';
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-modal');
      btn.dataset.testid = 'modal-menu-btn';
      btn.textContent = 'Modal menu';
      const pop = document.createElement('div');
      pop.id = 'm-modal';
      pop.setAttribute('popover', 'auto');
      pop.setAttribute('role', 'menu');
      for (const [id, label] of [['modal-one', 'One'], ['modal-two', 'Two']]) {
        const item = document.createElement('button');
        item.dataset.testid = id;
        item.textContent = label;
        pop.append(item);
      }
      dlg.append(btn, pop);
      wrap.append(dlg);
      const fsBtn = document.createElement('button');
      fsBtn.setAttribute('popovertarget', 'm-fs');
      fsBtn.dataset.testid = 'fs-menu-btn';
      fsBtn.textContent = 'Fieldset menu';
      const fsPop = document.createElement('div');
      fsPop.id = 'm-fs';
      fsPop.setAttribute('popover', 'auto');
      fsPop.setAttribute('role', 'menu');
      for (const [id, label] of [['fs-one', 'One'], ['fs-two', 'Two']]) {
        const item = document.createElement('button');
        item.dataset.testid = id;
        item.textContent = label;
        fsPop.append(item);
      }
      const fs = document.createElement('fieldset');
      fs.disabled = true;
      const fsOff = document.createElement('button');
      fsOff.dataset.testid = 'fs-off';
      fsOff.textContent = 'Disabled';
      fs.append(fsOff);
      fsPop.append(fs);
      root.append(wrap, fsBtn, fsPop);
    })()`);
    await evaluate('document.getElementById("inert-modal").showModal()');
    await focusButton('modal-menu-btn');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("m-modal").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, 'modal-two']);
    await sendKey('Escape');
    await focusButton('modal-menu-btn');
    await sendKey('ArrowDown');
    expect(await evaluate('[document.getElementById("m-modal").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, 'modal-one']);
    await sendKey('Escape');
    await evaluate('document.getElementById("inert-modal").close()');
    await focusButton('fs-menu-btn');
    await sendKey('ArrowUp');
    expect(await evaluate('[document.getElementById("m-fs").matches(":popover-open"), document.activeElement.dataset.testid]')).toEqual([true, 'fs-two']);
    await sendKey('Escape');

    // Focusing the entry row happens during the opening toggle, matching Enter: a row whose focus listener hides the menu emits closed->open then open->closed (never coalesced closed->closed).
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-hide-focus');
      btn.dataset.testid = 'hf-btn';
      btn.textContent = 'Hide on focus';
      const pop = document.createElement('div');
      pop.id = 'm-hide-focus';
      pop.setAttribute('popover', 'auto');
      pop.setAttribute('role', 'menu');
      window.hfEvents = [];
      addEventListener('keydown', e => {
        if (e.target === btn) window.hfEvents.push('keydown-end:' + (document.activeElement?.dataset?.testid ?? null));
      });
      pop.addEventListener('toggle', e => window.hfEvents.push('toggle:' + e.oldState + '->' + e.newState));
      for (const [id, label] of [['hf-one', 'One'], ['hf-two', 'Two']]) {
        const item = document.createElement('button');
        item.dataset.testid = id;
        item.textContent = label;
        item.addEventListener('focus', () => {
          window.hfEvents.push('focus:' + id);
          pop.hidePopover();
        });
        pop.append(item);
      }
      root.append(btn, pop);
    })()`);
    const openHideOnFocus = async (key, extra) => {
      await evaluate('window.hfEvents.length = 0');
      await focusButton('hf-btn');
      await sendKey(key, extra);
      return evaluate('[document.getElementById("m-hide-focus").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null, window.hfEvents.slice()]');
    };
    expect(await openHideOnFocus('Enter', { text: '\r' })).toEqual([false, 'hf-btn', ['keydown-end:hf-btn', 'focus:hf-one', 'toggle:closed->open', 'toggle:open->closed']]);
    expect(await openHideOnFocus('ArrowDown', {})).toEqual([false, 'hf-btn', ['keydown-end:hf-btn', 'focus:hf-one', 'toggle:closed->open', 'toggle:open->closed']]);
    expect(await openHideOnFocus('ArrowUp', {})).toEqual([false, 'hf-btn', ['keydown-end:hf-btn', 'focus:hf-two', 'toggle:closed->open', 'toggle:open->closed']]);

    // Opening a scrollable menu by ArrowUp or ArrowDown reveals the focused row inside the menu's scroll container(s) without scrolling the page.
    await evaluate(`(() => {
      document.body.style.height = '3000px';
      const root = document.getElementById('exact-root');
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-scroll');
      btn.dataset.testid = 'scroll-btn';
      btn.textContent = 'Scrollable';
      btn.style.cssText = 'position:absolute;top:1480px;left:20px';
      const pop = document.createElement('div');
      pop.id = 'm-scroll';
      pop.setAttribute('popover', 'auto');
      pop.setAttribute('role', 'menu');
      pop.style.cssText = 'position:absolute;inset:auto;top:1510px;left:20px;margin:0;height:80px;overflow-y:auto';
      for (let i = 1; i <= 25; i++) {
        const item = document.createElement('button');
        item.dataset.testid = 'ms-' + i;
        item.textContent = 'Item ' + i;
        item.style.cssText = 'display:block;height:32px';
        pop.append(item);
      }
      const leadBtn = document.createElement('button');
      leadBtn.setAttribute('popovertarget', 'm-scroll-lead');
      leadBtn.dataset.testid = 'scroll-lead-btn';
      leadBtn.textContent = 'Scrollable lead';
      leadBtn.style.cssText = 'position:absolute;top:1480px;left:160px';
      const leadPop = document.createElement('div');
      leadPop.id = 'm-scroll-lead';
      leadPop.setAttribute('popover', 'auto');
      leadPop.setAttribute('role', 'menu');
      leadPop.style.cssText = 'position:absolute;inset:auto;top:1510px;left:160px;margin:0;overflow:visible';
      const inner = document.createElement('div');
      inner.id = 'm-scroll-inner';
      inner.style.cssText = 'height:80px;overflow-y:auto';
      for (let i = 1; i <= 25; i++) {
        const item = document.createElement('button');
        item.dataset.testid = 'msl-' + i;
        item.textContent = 'Item ' + i;
        item.style.cssText = 'display:block;height:32px';
        if (i <= 22) item.disabled = true;
        inner.append(item);
      }
      leadPop.append(inner);
      const hidBtn = document.createElement('button');
      hidBtn.setAttribute('popovertarget', 'm-scroll-hidden');
      hidBtn.dataset.testid = 'scroll-hidden-btn';
      hidBtn.textContent = 'Hidden scroll';
      hidBtn.style.cssText = 'position:absolute;top:1480px;left:300px';
      const hidPop = document.createElement('div');
      hidPop.id = 'm-scroll-hidden';
      hidPop.setAttribute('popover', 'auto');
      hidPop.setAttribute('role', 'menu');
      hidPop.style.cssText = 'position:absolute;inset:auto;top:1510px;left:300px;margin:0;height:45px;overflow:hidden;scroll-behavior:smooth';
      for (let i = 1; i <= 5; i++) {
        const item = document.createElement('button');
        item.dataset.testid = 'msh-' + i; item.textContent = 'H ' + i; item.style.cssText = 'display:block;height:30px';
        hidPop.append(item);
      }
      const rotBtn = document.createElement('button');
      rotBtn.setAttribute('popovertarget', 'm-scroll-rot');
      rotBtn.dataset.testid = 'scroll-rot-btn';
      rotBtn.textContent = 'Rotated scroll';
      rotBtn.style.cssText = 'position:absolute;top:1480px;left:420px';
      const rotPop = document.createElement('div');
      rotPop.id = 'm-scroll-rot';
      rotPop.setAttribute('popover', 'auto');
      rotPop.setAttribute('role', 'menu');
      rotPop.style.cssText = 'position:absolute;inset:auto;top:1550px;left:420px;margin:0;width:100px;height:45px;overflow:auto;transform:rotate(90deg)';
      for (let i = 1; i <= 5; i++) {
        const item = document.createElement('button');
        item.dataset.testid = 'msr-' + i; item.textContent = 'R ' + i; item.style.cssText = 'display:block;height:30px';
        rotPop.append(item);
      }
      const tyBtn = document.createElement('button');
      tyBtn.setAttribute('popovertarget', 'm-scroll-ty');
      tyBtn.dataset.testid = 'scroll-ty-btn';
      tyBtn.textContent = 'Transformed row';
      tyBtn.style.cssText = 'position:absolute;top:1480px;left:20px';
      const tyPop = document.createElement('div');
      tyPop.id = 'm-scroll-ty';
      tyPop.setAttribute('popover', 'auto');
      tyPop.setAttribute('role', 'menu');
      tyPop.style.cssText = 'position:absolute;inset:auto;top:1510px;left:20px;margin:0;padding:0;border:0;width:120px;height:60px;overflow-y:auto';
      for (const [id, extra] of [['mty-1', ''], ['mty-2', 'transform:translateY(160px)']]) {
        const item = document.createElement('button');
        item.dataset.testid = id; item.textContent = id; item.style.cssText = 'display:block;height:25px;' + extra;
        tyPop.append(item);
      }
      const rot45Btn = document.createElement('button');
      rot45Btn.setAttribute('popovertarget', 'm-scroll-rot45');
      rot45Btn.dataset.testid = 'scroll-rot45-btn';
      rot45Btn.textContent = 'Rotated 45';
      rot45Btn.style.cssText = 'position:absolute;top:1480px;left:220px';
      const rot45Pop = document.createElement('div');
      rot45Pop.id = 'm-scroll-rot45';
      rot45Pop.setAttribute('popover', 'auto');
      rot45Pop.setAttribute('role', 'menu');
      rot45Pop.style.cssText = 'position:absolute;inset:auto;top:1560px;left:220px;margin:0;padding:0;border:0;width:100px;height:60px;overflow:auto;rotate:45deg;scale:1.5';
      for (const [id, extra] of [['mr45-1', ''], ['mr45-2', 'transform:translateY(160px) scale(1.2) rotate(15deg)']]) {
        const item = document.createElement('button');
        item.dataset.testid = id; item.textContent = id; item.style.cssText = 'display:block;width:80px;height:25px;' + extra;
        rot45Pop.append(item);
      }
      const mkPersp = (id, tid, left, popCss, boxId, boxCss, pref) => {
        const b = document.createElement('button'), p = document.createElement('div'), box = document.createElement('div');
        b.setAttribute('popovertarget', id); b.dataset.testid = tid; b.textContent = tid; b.style.cssText = 'position:absolute;top:1480px;left:' + left + 'px';
        p.id = id; p.setAttribute('popover', 'auto'); p.setAttribute('role', 'menu');
        p.style.cssText = 'position:absolute;inset:auto;top:1520px;left:' + left + 'px;margin:0;padding:0;border:0;' + popCss;
        if (boxId) box.id = boxId; box.style.cssText = boxCss;
        for (let i = 1; i <= 15; i++) {
          const item = document.createElement('button');
          item.dataset.testid = pref + i; item.textContent = pref + i; item.style.cssText = 'display:block;width:100%;height:30px;margin:0;padding:0;border:0';
          box.append(item);
        }
        p.append(box); return [b, p];
      };
      root.append(btn, pop, leadBtn, leadPop, hidBtn, hidPop, rotBtn, rotPop, tyBtn, tyPop, rot45Btn, rot45Pop,
        ...mkPersp('m-scroll-persp', 'scroll-persp-btn', 340, 'perspective:400px;overflow:visible', 'm-scroll-persp-box', 'width:120px;height:60px;overflow-y:auto;translate:0 0 -400px', 'mp-'),
        ...mkPersp('m-scroll-persp-in', 'scroll-persp-in-btn', 470, 'width:120px;height:60px;overflow-y:auto;perspective:400px', '', 'translate:0 0 -400px', 'mpi-'));
    })()`);
    await evaluate('window.scrollTo(0, 1440); document.querySelector("[data-testid=scroll-btn]").focus({ preventScroll: true })');
    await sendKey('ArrowUp');
    const scrollUp = await evaluate(`(() => {
      const m = document.getElementById('m-scroll'), a = document.activeElement, mr = m.getBoundingClientRect(), ir = a.getBoundingClientRect();
      return {
        scrollY: Math.round(window.scrollY),
        focused: a?.dataset?.testid ?? null,
        scrollTop: m.scrollTop,
        visible: ir.top >= mr.top + m.clientTop - 0.5 && ir.bottom <= mr.top + m.clientTop + m.clientHeight + 0.5,
      };
    })()`);
    expect(scrollUp).toMatchObject({ scrollY: 1440, focused: 'ms-25', visible: true });
    expect(scrollUp.scrollTop).toBeGreaterThan(0);
    await sendKey('Escape');
    await evaluate('window.scrollTo(0, 1440); document.querySelector("[data-testid=scroll-lead-btn]").focus({ preventScroll: true })');
    await sendKey('ArrowDown');
    const scrollDown = await evaluate(`(() => {
      const c = document.getElementById('m-scroll-inner'), a = document.activeElement, cr = c.getBoundingClientRect(), ir = a.getBoundingClientRect();
      return {
        scrollY: Math.round(window.scrollY),
        focused: a?.dataset?.testid ?? null,
        scrollTop: c.scrollTop,
        visible: ir.top >= cr.top + c.clientTop - 0.5 && ir.bottom <= cr.top + c.clientTop + c.clientHeight + 0.5,
      };
    })()`);
    expect(scrollDown).toMatchObject({ scrollY: 1440, focused: 'msl-23', visible: true });
    expect(scrollDown.scrollTop).toBeGreaterThan(0);
    await sendKey('Escape');
    // Overflow:hidden (programmatic scroll container), rotated, transformed, and perspective-projected menu scrollers reveal the focused row in container coordinates without scrolling the page.
    for (const [btnId, scrollerId, want, wantScrollTop] of [
      ['scroll-hidden-btn', 'm-scroll-hidden', 'msh-5', null],
      ['scroll-rot-btn', 'm-scroll-rot', 'msr-5', null],
      ['scroll-ty-btn', 'm-scroll-ty', 'mty-2', null],
      ['scroll-rot45-btn', 'm-scroll-rot45', 'mr45-2', null],
      ['scroll-persp-btn', 'm-scroll-persp-box', 'mp-15', 390],
      ['scroll-persp-in-btn', 'm-scroll-persp-in', 'mpi-15', 360],
    ]) {
      await evaluate(`window.scrollTo(0, 1440); document.querySelector("[data-testid=${btnId}]").focus({ preventScroll: true })`);
      await sendKey('ArrowUp');
      const revealed = await evaluate(`(() => {
        const m = document.getElementById(${JSON.stringify(scrollerId)}), a = document.activeElement, mr = m.getBoundingClientRect(), ir = a.getBoundingClientRect();
        return {
          scrollY: Math.round(window.scrollY),
          focused: a?.dataset?.testid ?? null,
          scrollTop: Math.round(m.scrollTop),
          visible: ir.left >= mr.left - 0.5 && ir.right <= mr.right + 0.5 && ir.top >= mr.top - 0.5 && ir.bottom <= mr.bottom + 0.5,
        };
      })()`);
      expect(revealed, scrollerId).toMatchObject({ scrollY: 1440, focused: want, visible: true });
      if (wantScrollTop !== null) expect(revealed.scrollTop, scrollerId).toBe(wantScrollTop);
      else expect(revealed.scrollTop, scrollerId).toBeGreaterThan(0);
      await sendKey('Escape');
    }
    await evaluate('window.scrollTo(0, 0); document.body.style.height = ""');

    // Reflected popoverTargetElement / commandForElement targets and empty/invalid command fallback to popovertarget match Enter.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const m = document.getElementById('m'), dlg = document.getElementById('dlg');
      const mk = (id, label) => {
        const b = document.createElement('button');
        b.dataset.testid = id; b.textContent = label;
        root.append(b);
        return b;
      };
      mk('prop-pop', 'Prop pop').popoverTargetElement = m;
      const propCmd = mk('prop-cmd', 'Prop cmd');
      propCmd.commandForElement = m; propCmd.command = 'show-popover';
      const propDlg = mk('prop-dlg', 'Prop dlg');
      propDlg.setAttribute('popovertarget', 'm'); propDlg.commandForElement = dlg; propDlg.command = 'show-modal';
      const emptyCmd = mk('empty-cmd', 'Empty cmd');
      emptyCmd.setAttribute('commandfor', 'plain-pop'); emptyCmd.setAttribute('command', ''); emptyCmd.setAttribute('popovertarget', 'm');
      const bogusCmd = mk('bogus-cmd', 'Bogus cmd');
      bogusCmd.setAttribute('commandfor', 'plain-pop'); bogusCmd.setAttribute('command', 'bogus'); bogusCmd.setAttribute('popovertarget', 'm');
      const customCmd = mk('custom-cmd', 'Custom cmd');
      customCmd.setAttribute('commandfor', 'plain-pop'); customCmd.setAttribute('command', '--custom'); customCmd.setAttribute('popovertarget', 'm');
      const nonDialog = document.createElement('div');
      nonDialog.id = 'non-dialog'; nonDialog.textContent = 'Non dialog';
      const svgTarget = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      svgTarget.id = 'svg-target';
      root.append(nonDialog, svgTarget);
      const divModalCmd = mk('div-modal-cmd', 'Div modal');
      divModalCmd.setAttribute('commandfor', 'non-dialog'); divModalCmd.setAttribute('command', 'show-modal'); divModalCmd.setAttribute('popovertarget', 'm');
      const divCloseCmd = mk('div-close-cmd', 'Div close');
      divCloseCmd.setAttribute('commandfor', 'non-dialog'); divCloseCmd.setAttribute('command', 'close'); divCloseCmd.setAttribute('popovertarget', 'm');
      const svgPopCmd = mk('svg-pop-cmd', 'SVG popover');
      svgPopCmd.setAttribute('commandfor', 'svg-target'); svgPopCmd.setAttribute('command', 'show-popover'); svgPopCmd.setAttribute('popovertarget', 'm');
      const divPopCmd = mk('div-pop-cmd', 'Div popover');
      divPopCmd.setAttribute('commandfor', 'non-dialog'); divPopCmd.setAttribute('command', 'show-popover'); divPopCmd.setAttribute('popovertarget', 'm');
    })()`);
    for (const btn of ['prop-pop', 'prop-cmd', 'empty-cmd', 'bogus-cmd', 'div-modal-cmd', 'div-close-cmd', 'svg-pop-cmd']) {
      for (const [k, extra, want] of [['Enter', { text: '\r' }, 'one'], ['ArrowDown', {}, 'one'], ['ArrowUp', {}, 'two']]) {
        await focusButton(btn);
        await sendKey(k, extra);
        expect(await evaluate('[document.getElementById("m").matches(":popover-open"), document.activeElement?.dataset?.testid ?? null]'), `${btn} ${k}`).toEqual([true, want]);
        await sendKey('Escape');
      }
    }
    for (const [btn, checkOther] of [
      ['prop-dlg', 'document.getElementById("dlg").open'],
      ['custom-cmd', 'document.getElementById("plain-pop").matches(":popover-open")'],
      ['div-pop-cmd', 'false'],
    ]) {
      for (const arrow of ['ArrowDown', 'ArrowUp']) {
        await focusButton(btn);
        await sendKey(arrow);
        expect(await evaluate(`[document.getElementById("m").matches(":popover-open"), ${checkOther}, document.activeElement?.dataset?.testid ?? null, window.consumed]`), `${btn} ${arrow}`).toEqual([false, false, btn, false]);
      }
    }

    // Large menu entry focus short-circuits at the first or last usable row instead of checking every row.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const btn = document.createElement('button');
      btn.setAttribute('popovertarget', 'm-big');
      btn.dataset.testid = 'big-btn';
      btn.textContent = 'Big';
      const pop = document.createElement('div');
      pop.id = 'm-big';
      pop.setAttribute('popover', 'auto');
      pop.setAttribute('role', 'menu');
      const frag = document.createDocumentFragment();
      for (let i = 1; i <= 10000; i++) {
        const item = document.createElement('button');
        item.dataset.testid = 'big-' + i;
        item.textContent = String(i);
        frag.append(item);
      }
      pop.append(frag);
      root.append(btn, pop);
    })()`);
    try {
      for (const [key, extra, want] of [['Enter', { text: '\r' }, 'big-1'], ['ArrowDown', {}, 'big-1'], ['ArrowUp', {}, 'big-10000']]) {
        await evaluate(`(() => {
          const orig = Element.prototype.checkVisibility, m = document.getElementById('m-big');
          window.origCheckVisibility = orig;
          window.bigChecks = 0;
          Element.prototype.checkVisibility = function(...a) {
            if (this !== m && m.contains(this)) window.bigChecks++;
            return orig.apply(this, a);
          };
        })()`);
        await focusButton('big-btn');
        await sendKey(key, extra);
        const got = await evaluate(`(() => {
          Element.prototype.checkVisibility = window.origCheckVisibility;
          return [document.activeElement?.dataset?.testid ?? null, window.bigChecks];
        })()`);
        expect(got, `big menu ${key}`).toEqual([want, 1]);
        await sendKey('Escape');
      }
    } finally {
      await evaluate(`if (window.origCheckVisibility) Element.prototype.checkVisibility = window.origCheckVisibility; document.querySelector('[data-testid=big-btn]')?.remove(); document.getElementById('m-big')?.remove();`);
    }

    // Tablist navigation skips a tab disabled by an ancestor <fieldset disabled>.
    await evaluate(`(() => {
      const root = document.getElementById('exact-root');
      const list = document.createElement('div');
      list.setAttribute('role', 'tablist');
      const t1 = document.createElement('button'); t1.setAttribute('role', 'tab'); t1.dataset.testid = 't-fs-1'; t1.textContent = 'T1';
      const fs = document.createElement('fieldset'); fs.disabled = true;
      const t2 = document.createElement('button'); t2.setAttribute('role', 'tab'); t2.dataset.testid = 't-fs-2'; t2.textContent = 'T2';
      fs.append(t2);
      const t3 = document.createElement('button'); t3.setAttribute('role', 'tab'); t3.dataset.testid = 't-fs-3'; t3.textContent = 'T3';
      list.append(t1, fs, t3);
      root.append(list);
    })()`);
    await focusButton('t-fs-1');
    await sendKey('ArrowRight');
    expect(await evaluate('document.activeElement?.dataset?.testid ?? null')).toBe('t-fs-3');
  } finally {
    await session?.close();
    server?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);

// #3621: on wasm, input-glue.js and menu-rows.js load independently; ArrowUp works as soon as input-glue.js installs,
// and when menu-rows.js finishes loading it focuses the last usable row (while ignoring a stale arrow claim if closed and reopened by Enter).
check('ArrowUp on a menu button acts once input-glue.js is installed even while menu-rows.js is still loading', async () => {
  const html = withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0] + `
<div id="exact-root">
  <button id="b1" popovertarget="m1">First</button>
  <div id="m1" popover="auto" role="menu"><button id="m1-a">A</button><button id="m1-b">B</button></div>
  <button id="b2" popovertarget="m2">Second</button>
  <div id="m2" popover="manual" role="menu"><button id="m2-a">A</button><button id="m2-b">B</button></div>
</div>
<script type="module">
  import { createInputHandlers } from './input-glue.js';
  const root = document.getElementById('exact-root');
  Object.defineProperty(window, 'consumed', { get: () => window.lastKey?.defaultPrevented ?? null });
  addEventListener('keydown', e => {
    if (window.blockWindowKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) e.preventDefault();
    window.lastKey = e;
  });
  createInputHandlers({ root, views: new Map(), retiredViews: new Set(), ready: () => true, inertAncestor: el => el.closest('[inert]'), dispatch() {} });
  window.ready = true;
</script>`;
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(html); return; }
    const module = hostFixtureModule(req.url.slice(1));
    if (module === null) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(module);
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,400'] }), { cdp } = suite;
  try {
    const runPage = async fn => {
      const { sessionId } = await suite.page();
      const call = (method, params) => cdp.send(method, params, sessionId);
      const evaluate = async expression => {
        const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
        if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
        return reply.result.value;
      };
      await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
      const pressKey = async (name, extra = {}) => {
        const code = { Enter: 13, ...CODES }[name];
        await evaluate('window.lastKey = null');
        for (const type of ['keyDown', 'keyUp']) {
          await call('Input.dispatchKeyEvent', { type, key: name, code: name, windowsVirtualKeyCode: code, ...(type === 'keyDown' ? extra : {}) });
        }
      };
      await fn(evaluate, pressKey);
    };
    // Active ArrowUp while menu-rows.js is delayed: key is consumed and m1 opens at once; once menu-rows.js arrives it focuses m1's last row.
    await runPage(async (evaluate, pressKey) => {
      await evaluate('document.getElementById("b1").focus()');
      await pressKey('ArrowUp');
      expect(await evaluate('[window.consumed, document.getElementById("m1").matches(":popover-open")]')).toEqual([true, true]);
      await evaluate(`import('./menu-rows.js').then(() => globalThis.exact.menuRows())`);
      expect(await evaluate('[document.getElementById("m1").matches(":popover-open"), document.activeElement.id, document.getElementById("m1").hasAttribute("data-exact-quiet")]')).toEqual([true, 'm1-b', false]);
    });
    // Pending-toggle race: if menu-rows.js installs in a microtask after ArrowUp opens m1 but before the opening toggle fires,
    // entry focus waits for toggle so a row focus handler closing m1 preserves closed->open then open->closed (never closed->closed).
    await runPage(async (evaluate, pressKey) => {
      await evaluate(`import('./menu-rows.js').then(() => {
        const m = document.getElementById('m1'), last = document.getElementById('m1-b');
        window.pendingEvents = [];
        window.pendingDone = new Promise(ok => { window.resolvePendingDone = ok; });
        m.addEventListener('beforetoggle', e => {
          if (e.newState === 'open') queueMicrotask(() => globalThis.exact.menuRows());
        }, true);
        m.addEventListener('toggle', e => {
          window.pendingEvents.push('toggle:' + e.oldState + '->' + e.newState);
          if (e.newState === 'closed') window.resolvePendingDone();
        });
        last.addEventListener('focus', () => {
          window.pendingEvents.push('focus:m1-b');
          m.hidePopover();
        });
      })`);
      await evaluate('document.getElementById("b1").focus()');
      await pressKey('ArrowUp');
      await evaluate('window.pendingDone');
      expect(await evaluate('[document.getElementById("m1").matches(":popover-open"), document.activeElement.id, window.pendingEvents]')).toEqual([
        false, 'b1', ['focus:m1-b', 'toggle:closed->open', 'toggle:open->closed'],
      ]);
    });
    // Pending-toggle race with an autofocused menu opened without source: removing the open menu restores focus to the invoker.
    await runPage(async (evaluate, pressKey) => {
      await evaluate(`import('./menu-rows.js').then(() => {
        const b = document.getElementById('b1'), m = document.getElementById('m1');
        document.getElementById('m1-b').autofocus = true;
        window.openedDone = new Promise(ok => {
          m.addEventListener('toggle', e => { if (e.newState === 'open') ok(); }, { once: true });
        });
        b.addEventListener('click', e => { e.preventDefault(); m.showPopover(); });
        m.addEventListener('beforetoggle', e => {
          if (e.newState === 'open') queueMicrotask(() => globalThis.exact.menuRows());
        }, true);
      })`);
      await evaluate('document.getElementById("b1").focus()');
      await pressKey('ArrowDown');
      await evaluate('window.openedDone');
      expect(await evaluate('document.activeElement.id')).toBe('m1-b');
      await evaluate('document.getElementById("m1").remove()');
      await evaluate('new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)))');
      expect(await evaluate('document.activeElement.id')).toBe('b1');
    });
    // Window-level bubble keydown handler registered before createInputHandlers calling preventDefault() suppresses activation.
    await runPage(async (evaluate, pressKey) => {
      await evaluate(`window.blockWindowKey = true; window.b1Clicks = 0; document.getElementById('b1').addEventListener('click', () => { window.b1Clicks++; });`);
      await evaluate('document.getElementById("b1").focus()');
      await pressKey('ArrowUp');
      expect(await evaluate('[document.getElementById("m1").matches(":popover-open"), document.activeElement.id, window.b1Clicks]')).toEqual([false, 'b1', 0]);
    });
    // Delayed menu-rows.js also respects focus moved during activation (even when showPopover passed the new target as source).
    await runPage(async (evaluate, pressKey) => {
      await evaluate(`(() => {
        const out = document.createElement('button');
        out.id = 'out'; out.textContent = 'Out';
        document.getElementById('exact-root').append(out);
        const b1 = document.getElementById('b1'), m1 = document.getElementById('m1');
        b1.setAttribute('popovertargetaction', 'show');
        b1.addEventListener('click', () => { out.focus(); m1.showPopover({ source: out }); });
      })()`);
      await evaluate('document.getElementById("b1").focus()');
      await pressKey('ArrowUp');
      await evaluate(`import('./menu-rows.js').then(() => globalThis.exact.menuRows())`);
      expect(await evaluate('[document.getElementById("m1").matches(":popover-open"), document.activeElement.id]')).toEqual([true, 'out']);
    });
    // Stale claim check: open m2 by ArrowUp, close it, reopen by Enter before menu-rows.js arrives -> menu-rows.js focuses the first row, not the last.
    await runPage(async (evaluate, pressKey) => {
      await evaluate('document.getElementById("b2").focus()');
      await pressKey('ArrowUp');
      expect(await evaluate('[window.consumed, document.getElementById("m2").matches(":popover-open")]')).toEqual([true, true]);
      await evaluate('document.getElementById("m2").hidePopover(); document.getElementById("b2").focus()');
      await pressKey('Enter', { text: '\r' });
      expect(await evaluate('document.getElementById("m2").matches(":popover-open")')).toBe(true);
      await evaluate(`import('./menu-rows.js').then(() => globalThis.exact.menuRows())`);
      expect(await evaluate('[document.getElementById("m2").matches(":popover-open"), document.activeElement.id]')).toEqual([true, 'm2-a']);
    });
  } finally {
    await suite.close();
    server.close();
  }
}, 60000);

// #3621: a dialog-only production JS build leaves out ROVING and ships none of openMenuButton or menuArrow in any bundle.
test('a dialog-only production build leaves out ROVING and omits menu-button arrow opening from its shipped JS', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-dialog-only-roving-'));
  const dist = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Dialog only', app: { id: 'com.example.dialogonly', name: 'Dialog only' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), `component App
  view
    main
      button commandfor="d" command="show-modal"
        text "Open"
      dialog id="d"
        button commandfor="d" command="close"
          text "Close"
`);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'dialogonly', '--production', '--out', dist, '--render', 'none'], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const leftOut = JSON.parse(readPlainFile(resolve(dist, '.gen', 'left-out.json'), 'utf8'));
    expect(leftOut).toContain('ROVING');
    const js = readdirSync(dist).filter(f => f.endsWith('.js')).map(f => readPlainFile(resolve(dist, f), 'utf8')).join('\n');
    for (const token of ['openMenuButton', 'popoverTargetElement', 'commandForElement', 'revealInMenu', 'linearTransform', 'trackingToggle', 'pendingMenuKey', 'menuArrow', 'watchMenuHover']) {
      expect(js.includes(token), token).toBe(false);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
