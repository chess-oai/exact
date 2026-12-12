import { afterAll, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { webCompiler } from './module.mjs';
import { open as drive } from '../../scripts/agent.mjs';
import { chromium as chromiumFor, suiteBrowser, webNeeds } from '../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../scripts/coverage.mjs';
import { resolveApp } from '../../scripts/app.mjs';
import { EXE } from '../../scripts/paths.mjs';
import { leaveDialog } from '../web/navigation/dismissal.js';
import { inertAncestor } from '../web/navigation/layers.js';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// LLP 1063 D11: a popover closed by Escape, a click outside, `hidePopover` or `togglePopover` plays its
// `-exact-exit-animation` on itself, shown in the top layer, while its `toggle` and focus return come at once.
const app = `keyframes fade
  from opacity=1
  to opacity=0
keyframes spin
  from rotate=0
  to rotate=360
keyframes grow
  from scale=0.5
  to scale=1
component PopoverExit
  state shown = true
  state kept = true
  state listed = true
  state slow = true
  state directory = false
  state cleared = true
  state clearedExit = true
  state invoker = true
  state half = true
  state toggles = ""
  action hide
    hidePopover("pop")
  action toggle
    togglePopover("pop")
  action drop
    shown = false
  action dropKept
    kept = false
  action toggled(e: ToggleEvent)
    toggles = \`\${toggles}\${e.newState},\`
  action unlistOnClose(e: ToggleEvent)
    if e.newState == "closed"
      listed = false
  action quicken(e: ToggleEvent)
    if e.newState == "closed"
      slow = false
  action flipRole
    directory = not directory
  action clearExit(e: ToggleEvent)
    if e.newState == "closed"
      clearedExit = false
  action dropCleared
    cleared = false
  action dropInvoker(e: ToggleEvent)
    if e.newState == "closed"
      invoker = false
  action noop
    toggles = toggles
  view
    column
      button "Open" id="open" command="toggle-popover" commandfor="pop"
      row
        button "Open kept" id="open-kept" command="show-popover" commandfor="kept"
        button "Drop kept" id="drop-kept" press=dropKept
        button "Open listed" id="open-listed" command="show-popover" commandfor="listed"
        button "Open spin" id="open-spin" command="show-popover" commandfor="spin"
        button "Open bound" id="open-bound" command="show-popover" commandfor="bound"
        button "Flip role" id="flip-role" press=flipRole
        button "Open cleared" id="open-cleared" command="show-popover" commandfor="cleared"
        button "Drop cleared" id="drop-cleared" press=dropCleared
        button "Open inset" id="open-inset" command="show-popover" commandfor="inset"
        button "Open anchor inset" id="open-anchor-inset" command="show-popover" commandfor="anchor-inset"
      text toggles id="toggles"
      if shown
        column id="pop" popover="auto" toggle=toggled animation="fade 10s linear reverse both" -exact-exit-animation="fade 10s linear both"
          button "Inside" id="inside"
          button "Hide" id="hide" press=hide
          button "Toggle" id="toggle" press=toggle
          button "Drop" id="drop" press=drop
      if kept
        column id="kept" popover="auto" -exact-exit-animation="fade 10s linear both"
          text "Kept"
      list id="items" role=(directory ? "directory" : "list")
        text "Row"
        if listed
          column id="listed" popover="auto" toggle=unlistOnClose -exact-exit-animation="fade 10s linear both"
            text "Listed"
      column id="spin" popover="auto" animation="spin 1s linear infinite" -exact-exit-animation="fade 10s linear both"
        text "Spin"
      column id="bound" popover="auto" toggle=quicken -exact-exit-animation=(slow ? "fade 10s linear both" : "fade 20s ease-in both")
        text "Bound"
      if cleared
        column id="cleared" popover="auto" toggle=clearExit -exact-exit-animation=(clearedExit ? "fade 10s linear both" : "none")
          text "Cleared"
      column id="inset" popover="auto" position="fixed" left=750 top=560 width=120 height=80 -exact-exit-animation="fade 10s linear both"
        text "Inset"
      column id="anchor-inset" popover="auto" position="fixed" left=0 top="anchor(bottom)" -exact-exit-animation="fade 10s linear both"
        box id="turning" width=1 height=1 animation="spin 20s linear both"
      column id="auto" popover="auto" animation="fade 10s linear reverse both" -exact-exit-animation="fade 10s linear both"
        button "Auto" id="auto-field" autofocus=true
      column id="outer" popover="auto"
        column id="nested" popover="auto" -exact-exit-animation="fade 10s linear both"
          text "Nested"
      column id="moved" popover="auto" position="fixed" left=300 top=100 translate="100px 0" transition="translate 1s linear" -exact-exit-animation="fade 10s linear both"
        text "Moved"
      iframe id="zoomed" popover="auto" position="fixed" left=32 top=24 width=100 height=50 zoom=2 -exact-exit-animation="fade 10s linear both"
      column id="panel" popover="auto" -exact-exit-animation="fade 10s linear both"
        button "In panel" id="in-panel" command="show-popover" commandfor="tip-child"
      column id="tip" popover="hint"
        text "Tip"
        column id="tip-child" popover="hint"
          text "Child tip"
      box height=480
      row
        button "Menu" id="menu-button" command="toggle-popover" commandfor="menu"
        if invoker
          button "Placed" id="placed-button" command="toggle-popover" commandfor="placed"
        button "Half" id="half-button" command="toggle-popover" commandfor="half"
        button "Menu again" id="menu-again" command="show-popover" commandfor="menu"
      column id="half" popover="auto" width=(half ? "50%" : "40%") min-height="10%" -exact-exit-animation="fade 10s linear both"
        text "Half"
      column id="placed" role="menu" popover="auto" toggle=dropInvoker animation="grow 10s linear both" -exact-exit-animation="fade 10s linear both"
        button "Alpha" id="alpha"
        button "Beta" id="beta"
      column id="menu" role="menu" popover="auto" -exact-exit-animation="fade 10s linear both"
        button "One" id="one"
        button "Two" id="two"
        button "Three" id="three"
        button "Four" id="four"
      box contextPopover="context" width=300 height=60 id="area"
      column id="context" role="menu" popover="auto" -exact-exit-animation="fade 10s linear both"
        button "Copy" id="copy"
        button "Paste" id="paste"
      column id="press-scaled" popover="auto" press=noop position="fixed" left=120 top=80 width=100 height=40 scale=1.5 -exact-press-scale=0.95 -exact-exit-animation="fade 10s linear both"
        text "Scaled"
      column id="media-exit" popover="auto"
        @media (min-width: 600px)
          -exact-exit-animation="fade 10s linear both"
        text "Media"
      column -exact-exit-animation="fade 10s linear both"
        column id="child-no-exit" popover="auto"
          text "Child"
      button "Pct A" id="pct-a-btn" position="fixed" left=540 top=100 width=40 height=24 command="show-popover" commandfor="pct-a"
      column id="pct-a" popover="auto" width="90%" padding="5%" -exact-exit-animation="fade 10s linear both"
        text "Anchor pct" id="pct-a-text"
      button "Pct B" id="pct-b-btn" position="fixed" left=500 top=200 width=40 height=24 command="show-popover" commandfor="pct-b"
      column id="pct-b" popover="auto" width=100 height=50 padding="10%" -exact-exit-animation="fade 10s linear both"
        text "Fixed pct" id="pct-b-text"
`;

// A modal sheet holding a popover with an exit.
const sheets = `routes nav
  home "/"
    sheet "/sheet"
keyframes fade
  from opacity=1
  to opacity=0
component Sheets
  action present
    nav = push(nav, "/sheet")
  action dismiss
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\`
            button "Present" id="present" press=present
        if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" id="sheet"
            button "Done" id="done" press=dismiss
            button "Open tip" id="open-tip" command="show-popover" commandfor="tip"
            column id="tip" popover="auto" -exact-exit-animation="fade 10s linear both"
              text "Tip"
`;

// A list whose rows are popovers with an exit.
const rows = `keyframes fade
  from opacity=1
  to opacity=0
component Rows
  state items = ["a", "b"]
  action dropA
    items = ["b"]
  action dropAll
    items = []
  view
    column
      button "Drop a" id="drop-a" press=dropA
      button "Drop all" id="drop-all" press=dropAll
      list id="rows"
        for item in items key=item
          column id=\`pop-\${item}\` popover="auto" -exact-exit-animation="fade 10s linear both"
            text item
`;

// A popover whose animation is bound to an inactive named timeline scope (`data-exact-timeline-inactive`).
const inactiveTimeline = `keyframes fade
  from opacity=1
  to opacity=0
keyframes spin
  from rotate=0
  to rotate=360
component InactiveTimeline
  view
    column timeline-scope="--absent"
      box width=1 height=1 -exact-drag-timeline="--drag x"
      column id="inactive-tl" popover="auto" animation="spin 10s linear both" animation-timeline="--absent" -exact-exit-animation="fade 10s linear both"
        text "Inactive"
`;

const built = {};
afterAll(async () => {
  for (const build of Object.values(built)) {
    const fixture = await build.catch(() => null);
    if (!fixture) continue;
    fixture.server.stop(true);
    rmSync(fixture.dir, { recursive: true, force: true });
  }
});

function fixture(source = app) {
  const name = {
    [app]: 'popover-exit-test',
    [sheets]: 'popover-sheet-exit-test',
    [rows]: 'popover-rows-exit-test',
    [inactiveTimeline]: 'popover-inactive-timeline-exit-test',
  }[source];
  return built[name] ??= (async () => {
    if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const root = realpathSync(resolve(import.meta.dir, '../..'));
    mkdirSync(resolve(root, 'target'), { recursive: true });
    const dir = mkdtempSync(resolve(root, 'target/popover-exit-test-'));
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Popover Exit', app: { id: 'test.popover-exit', name: 'Popover Exit' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', name, '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      const file = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    return { dir, server };
  })();
}

// A page of the `source` fixture in `engine`, its runtime ready. `before` runs ahead of the page's own scripts, and
// `routing` sets the context's routes before it loads.
async function page(engine, { reducedMotion = 'no-preference', before, routing, source = app } = {}) {
  const { server } = await fixture(source);
  const browser = await suiteBrowser(engine);
  const context = await browser.newContext({ viewport: { width: 800, height: 600 }, reducedMotion });
  if (before) await context.addInitScript(before);
  await routing?.(context);
  const p = await context.newPage();
  await p.goto(server.url.href);
  await p.waitForFunction(() => globalThis.exact?.ready === true && document.querySelector('#exact-root > *') !== null);
  return { p, close: () => context.close() };
}

const frames = p => p.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
// What a popover shows: whether it is open, drawn, inert to a click at its centre, its exit's mark and hold, and the
// CSS animations it plays, in order, with their directions.
const seen = (p, selector) => p.evaluate(selector => {
  const el = document.querySelector(selector) ?? document.querySelector('[popover][data-exiting]');
  if (!el) return null;
  const r = el.getBoundingClientRect(), hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
  return {
    open: el.matches(':popover-open'), shown: getComputedStyle(el).display !== 'none', clickable: !!hit && el.contains(hit),
    dismissing: el.getAttribute('data-exact-dismissing'),
    held: Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'style').get.call(el).getPropertyValue('--exact-dismissal-duration'),
    exiting: el.hasAttribute('data-exiting'), box: [r.x, r.y, r.width, r.height].map(Math.round),
    playing: el.getAnimations().filter(a => a.animationName !== undefined).map(a => `${a.animationName} ${a.effect.getComputedTiming().direction}`),
  };
}, selector);
// Ends what plays on the popover, as its exit's end would.
const finish = (p, selector) => p.evaluate(async selector => {
  const el = document.querySelector(selector) ?? document.querySelector('[popover][data-exiting]');
  for (const a of el?.getAnimations() ?? []) if (a.animationName !== undefined && a.effect.getComputedTiming().endTime !== Infinity) a.finish();
  await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
}, selector);
const open = async p => {
  await p.click('#open');
  await p.waitForFunction(() => document.querySelector('#pop').matches(':popover-open'));
};

const { chromium, firefox, webkit } = await engineTests(['chromium', 'firefox', 'webkit']);

// One with no exit closes at once with nothing more read: not reduced motion, which a page without `matchMedia` (as here)
// cannot answer.
test('a dialog with no exit closes at once without asking for reduced motion', () => {
  expect(leaveDialog({ open: true, style: { getPropertyValue: () => '' } })).toBe(false);
});

// What reads inertness by script reads it as the sheet does: a popover closed and still shown for its exit is inert, and
// opened again it is live, before the host ends that exit (a `beforetoggle` listener stopped the event).
test('a leaving popover is inert to script until it opens again', () => {
  const popover = open => ({
    localName: 'div', parentElement: null, hasAttribute: name => ['popover', 'data-exact-dismissing'].includes(name),
    matches: selector => selector === ':popover-open' && open,
  });
  const closed = popover(false);
  expect([inertAncestor(closed) === closed, inertAncestor(popover(true))]).toEqual([true, null]);
});

chromium('a popover closed by Escape, a click outside, hidePopover or togglePopover plays its exit, then goes', async () => {
  const { p, close } = await page('chromium');
  try {
    const ways = {
      Escape: () => p.keyboard.press('Escape'),
      'a click outside': () => p.mouse.click(790, 300),
      hidePopover: () => p.click('#hide'),
      togglePopover: () => p.click('#toggle'),
    };
    const out = {};
    for (const [way, dismiss] of Object.entries(ways)) {
      await open(p);
      await p.focus('#inside');
      const shownBox = (await seen(p, '#pop')).box;
      await dismiss();
      await p.waitForFunction(() => document.querySelector('#toggles').textContent.endsWith('closed,'));
      await frames(p);
      const during = await seen(p, '#pop');
      out[way] = {
        during: { ...during, box: during.box.join() === shownBox.join() },
        focus: await p.evaluate(() => document.activeElement.id),
      };
      await finish(p, '#pop');
      out[way].after = await seen(p, '#pop');
    }
    // Its exit follows its entrance, which plays on (LLP 1063 D5).
    const played = way => ({
      during: { open: false, shown: true, clickable: false, dismissing: 'play', held: '10000ms', exiting: false, box: true, playing: ['fade reverse', 'fade normal'] },
      // Light dismiss returns no focus (HTML, "light dismiss open popovers"): it stays where the person clicked.
      focus: way === 'a click outside' ? '' : 'open',
      after: { open: false, shown: false, clickable: false, dismissing: null, held: '', exiting: false, box: [0, 0, 0, 0], playing: [] },
    });
    expect(out).toEqual(Object.fromEntries(Object.keys(ways).map(way => [way, played(way)])));
    // A menu its invoker placed above it, near the window's bottom, and a context menu placed at the pointer keep
    // their places as they leave.
    const kept = async (selector, source, show) => {
      await show();
      await p.waitForFunction(selector => document.querySelector(selector).matches(':popover-open'), selector);
      const placed = await seen(p, selector), from = await p.locator(source).boundingBox();
      await p.keyboard.press('Escape');
      await frames(p);
      const leaving = await seen(p, selector);
      return { kept: leaving.box.join() === placed.box.join(), shown: leaving.shown, placed: placed.box, from };
    };
    const menu = await kept('#menu', '#menu-button', () => p.click('#menu-button'));
    const context = await kept('#context', '#area', () => p.click('#area', { button: 'right', position: { x: 250, y: 30 } }));
    expect({
      menu: { kept: menu.kept, shown: menu.shown, above: menu.placed[1] + menu.placed[3] <= menu.from.y },
      // (Near the window's bottom, it opens up from the pointer.)
      context: { kept: context.kept, shown: context.shown, atPointer: [context.placed[0], context.placed[1] + context.placed[3]].join() === [context.from.x + 250, context.from.y + 30].map(Math.round).join() },
    }).toEqual({ menu: { kept: true, shown: true, above: true }, context: { kept: true, shown: true, atPointer: true } });
  } finally {
    await close();
  }
}, 60_000);

chromium('a leaving popover opened again, refused its opening, removed or dismissed leaves no mark, hold or listener behind', async () => {
  const { p, close } = await page('chromium');
  try {
    // Opened again halfway through its exit: open at once, with its entrance from its start, though the entrance names
    // the exit's keyframes, and nothing left to close it when the exit would have ended.
    await open(p);
    await p.click('#hide');
    await p.evaluate(() => { for (const a of document.querySelector('#pop').getAnimations()) if (a.animationName === 'fade') a.currentTime = 5000; });
    await p.click('#open');
    await frames(p);
    const reopened = await p.evaluate(() => {
      const el = document.querySelector('#pop'), fades = el.getAnimations().filter(a => a.animationName === 'fade');
      return {
        open: el.matches(':popover-open'), dismissing: el.getAttribute('data-exact-dismissing'), held: /--exact-dismissal/.test(el.style.cssText),
        holds: el.getAnimations().filter(a => a.transitionProperty !== undefined).length,
        entrance: fades.length === 1 && fades[0].effect.getComputedTiming().direction === 'reverse' && fades[0].currentTime < 1000,
      };
    });
    expect(reopened).toEqual({ open: true, dismissing: null, held: false, holds: 0, entrance: true });
    await p.keyboard.press('Escape');
    await finish(p, '#pop');

    // One its invoker places by `anchor()` insets, opened again by a script, with no source, as it leaves: what its
    // contents play starts again too.
    await p.click('#open-anchor-inset');
    await p.waitForFunction(() => document.querySelector('#anchor-inset').matches(':popover-open'));
    await p.evaluate(() => { document.querySelector('#turning').getAnimations()[0].currentTime = 9000; document.querySelector('#anchor-inset').hidePopover(); });
    await frames(p);
    await p.evaluate(() => document.querySelector('#anchor-inset').showPopover());
    await frames(p);
    expect(await p.evaluate(() => ({
      anchorInset: document.querySelector('#anchor-inset').hasAttribute('data-exact-anchor-inset'),
      restarted: document.querySelector('#turning').getAnimations()[0].currentTime < 1000,
    }))).toEqual({ anchorInset: true, restarted: true });
    await p.keyboard.press('Escape');
    await finish(p, '#anchor-inset');

    // Its opening stopped, not refused, by a listener of its own halfway through its exit, three times: open and live
    // at once, its autofocus control focused by the browser and its entrance from its start, with one listener of the
    // host's on it however many times. A menu opened so by another invoker takes the focus to its first row and marks
    // that invoker open.
    const cdp = await p.context().newCDPSession(p);
    const beforetoggles = async () => {
      const { result } = await cdp.send('Runtime.evaluate', { expression: "document.querySelector('#auto')" });
      const { listeners } = await cdp.send('DOMDebugger.getEventListeners', { objectId: result.objectId });
      return listeners.filter(l => l.type === 'beforetoggle').length;
    };
    const stopped = [];
    for (let i = 0; i < 3; i++) {
      await p.evaluate(() => document.querySelector('#auto').showPopover());
      await p.keyboard.press('Escape');
      await p.evaluate(() => {
        const el = document.querySelector('#auto');
        for (const a of el.getAnimations()) if (a.animationName === 'fade') a.currentTime = 5000;
        el.addEventListener('beforetoggle', e => e.stopImmediatePropagation(), { once: true });
        el.showPopover();
      });
      await frames(p);
      stopped.push(await p.evaluate(() => {
        const el = document.querySelector('#auto'), fades = el.getAnimations().filter(a => a.animationName === 'fade');
        return {
          open: el.matches(':popover-open'), dismissing: el.getAttribute('data-exact-dismissing'), focus: document.activeElement.id,
          entrance: fades.length === 1 && fades[0].effect.getComputedTiming().direction === 'reverse' && fades[0].currentTime < 1000,
        };
      }));
      await p.keyboard.press('Escape');
      await finish(p, '#auto');
    }
    await p.click('#menu-button');
    await p.waitForFunction(() => document.querySelector('#menu').matches(':popover-open'));
    await p.keyboard.press('Escape');
    await frames(p);
    await p.evaluate(() => document.querySelector('#menu').addEventListener('beforetoggle', e => e.stopImmediatePropagation(), { once: true }));
    await p.click('#menu-again');
    await frames(p);
    const menu = await p.evaluate(() => {
      const el = document.querySelector('#menu');
      return {
        dismissing: el.getAttribute('data-exact-dismissing'), focus: document.activeElement.id, tabindex: el.getAttribute('tabindex'),
        invoker: [...document.querySelectorAll('[data-exact-open]')].map(e => e.id),
      };
    });
    await p.keyboard.press('Escape');
    await finish(p, '#menu');
    expect({ stopped, menu, listeners: await beforetoggles() }).toEqual({
      stopped: Array(3).fill({ open: true, dismissing: null, focus: 'auto-field', entrance: true }),
      menu: { dismissing: null, focus: 'one', tabindex: null, invoker: ['menu-again'] },
      listeners: 1,
    });

    // Stopped `beforetoggle` reopen followed synchronously by `hidePopover()` clears the stale exit and starts fresh.
    await open(p);
    await p.click('#hide');
    await p.evaluate(() => {
      const el = document.querySelector('#pop');
      for (const a of el.getAnimations()) if (a.animationName === 'fade') a.currentTime = 5000;
      el.addEventListener('beforetoggle', e => e.stopImmediatePropagation(), { once: true });
      el.showPopover();
      el.hidePopover();
    });
    await frames(p);
    const reclosed = await p.evaluate(() => {
      const el = document.querySelector('#pop'), fades = el.getAnimations().filter(a => a.animationName === 'fade');
      return {
        dismissing: el.getAttribute('data-exact-dismissing'),
        fresh: fades.length === 2 && fades.every(a => a.currentTime < 1000),
      };
    });
    expect(reclosed).toEqual({ dismissing: 'play', fresh: true });
    await finish(p, '#pop');

    // Window capture `stopPropagation()` on `beforetoggle` reopen still finishes dismissal on `toggle` using `toggle.source`.
    await p.click('#menu-button');
    await p.waitForFunction(() => document.querySelector('#menu').matches(':popover-open'));
    await p.keyboard.press('Escape');
    await frames(p);
    await p.evaluate(() => window.addEventListener('beforetoggle', e => e.stopPropagation(), { once: true, capture: true }));
    await p.click('#menu-again');
    await frames(p);
    const windowStopped = await p.evaluate(() => {
      const el = document.querySelector('#menu');
      return {
        open: el.matches(':popover-open'),
        dismissing: el.getAttribute('data-exact-dismissing'),
        held: /--exact-dismissal/.test(el.style.cssText),
        focus: document.activeElement.id,
        invoker: [...document.querySelectorAll('[data-exact-open]')].map(e => e.id),
      };
    });
    expect(windowStopped).toEqual({ open: true, dismissing: null, held: false, focus: 'one', invoker: ['menu-again'] });
    await p.keyboard.press('Escape');
    await finish(p, '#menu');

    // Its opening refused by a listener of its own as it leaves: it plays its exit on.
    await open(p);
    await p.click('#hide');
    await p.evaluate(() => document.querySelector('#pop').addEventListener('beforetoggle', e => e.preventDefault(), { once: true }));
    await p.click('#open');
    await frames(p);
    expect({ ...(await seen(p, '#pop')), box: undefined, clickable: undefined })
      .toEqual({ open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['fade reverse', 'fade normal'] });
    await finish(p, '#pop');

    // Removed by an `if` as it leaves: the exit it began plays on from where it is to its end, and then it is gone.
    await p.click('#open-kept');
    await p.waitForFunction(() => document.querySelector('#kept')?.matches(':popover-open'));
    await p.keyboard.press('Escape');
    await frames(p);
    await p.evaluate(() => { window.fade = document.querySelector('#kept').getAnimations().find(a => a.animationName === 'fade'); window.fade.currentTime = 5000; });
    await p.click('#drop-kept');
    await p.waitForFunction(() => document.querySelector('[popover][data-exiting]') !== null);
    await frames(p);
    const removed = await seen(p, '#kept');
    const exit = await p.evaluate(() => {
      const fades = document.querySelector('[popover][data-exiting]').getAnimations().filter(a => a.animationName === 'fade');
      return { same: fades.length === 1 && fades[0] === window.fade, continued: window.fade.currentTime >= 5000 };
    });
    expect({ ...removed, box: undefined, ...exit }).toEqual({
      open: false, shown: true, clickable: false, dismissing: 'play', held: '10000ms', exiting: true, box: undefined, playing: ['fade normal'], same: true, continued: true,
    });
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => document.querySelectorAll('[data-exiting], [data-exact-dismissing], [style*="--exact-dismissal"]').length)).toBe(0);

    // Its bound exit written `none` by its `toggle` as it closes, then removed by an `if`: the exit it began plays on.
    await p.click('#open-cleared');
    await p.waitForFunction(() => document.querySelector('#cleared')?.matches(':popover-open'));
    await p.keyboard.press('Escape');
    await p.waitForFunction(() => !document.querySelector('#cleared').style.getPropertyValue('--exact-exit-animation').includes('fade'));
    await p.click('#drop-cleared');
    await p.waitForFunction(() => !document.querySelector('#cleared'));
    await frames(p);
    expect({ ...(await seen(p, '#cleared')), box: undefined }).toEqual({
      open: false, shown: true, clickable: false, dismissing: 'play', held: '10000ms', exiting: true, box: undefined, playing: ['fade normal'],
    });
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => document.querySelectorAll('[data-exiting], [data-exact-dismissing], [style*="--exact-dismissal"]').length)).toBe(0);

    // A list's, removed by its own `toggle` as it closes: it and its wrapper stay where they are until the exit ends.
    await p.click('#open-listed');
    await p.waitForFunction(() => document.querySelector('#listed')?.matches(':popover-open'));
    await p.keyboard.press('Escape');
    await p.waitForFunction(() => document.querySelector('[popover][data-exiting]') !== null);
    await frames(p);
    const listed = await p.evaluate(() => {
      const item = document.querySelector('[popover][data-exiting]').parentElement;
      return { item: item.getAttribute('data-exact-list-item'), itemLeaving: item.hasAttribute('data-exiting'), inList: item.parentElement.id === 'items' };
    });
    expect({ ...(await seen(p, '#listed')), box: undefined, ...listed }).toEqual({
      open: false, shown: true, clickable: false, dismissing: 'play', held: '10000ms', exiting: true, box: undefined, playing: ['fade normal'], item: 'layer', itemLeaving: true, inList: true,
    });
    // The list's role changes meanwhile: its rows follow it, the leaving one's wrapper keeps what it had.
    const flipped = async role => {
      await p.click('#flip-role');
      await p.waitForFunction(role => document.querySelector('#items').getAttribute('role') === role || [...globalThis.exact.journal].some(line => line.includes('poisoned')), role);
      return p.evaluate(() => [document.querySelector('#items').getAttribute('role'), ...[...globalThis.exact.journal].filter(line => line.includes('poisoned'))]);
    };
    expect([await flipped('directory'), await flipped('list')]).toEqual([['directory'], ['list']]);
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => [document.querySelectorAll('[data-exiting], [data-exact-dismissing], [style*="--exact-dismissal"]').length, document.querySelector('#items').children.length]))
      .toEqual([0, 1]);

    // Removed by an `if` first, then closed by Escape as it leaves: held until the exit it plays ends, then gone.
    await open(p);
    await p.click('#drop');
    await p.waitForFunction(() => document.querySelector('[popover][data-exiting]') !== null);
    await p.keyboard.press('Escape');
    await frames(p);
    expect(await seen(p, '[popover][data-exiting]')).toMatchObject({ open: false, shown: true, dismissing: 'hold', exiting: true });
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => document.querySelectorAll('[data-exiting], [data-exact-dismissing], [style*="--exact-dismissal"]').length)).toBe(0);

    // One inside a popover with no exit, both closed by another's opening: it goes with the one it is in, which is no
    // longer drawn, and nothing is left on it.
    await p.evaluate(() => { for (const id of ['outer', 'nested', 'spin']) document.getElementById(id).showPopover(); });
    await frames(p);
    expect({ ...(await seen(p, '#nested')), box: undefined, clickable: undefined }).toEqual({
      open: false, shown: false, dismissing: null, held: '', exiting: false, box: undefined, clickable: undefined, playing: [],
    });
    await p.keyboard.press('Escape');
    await finish(p, '#spin');
  } finally {
    await close();
  }
}, 60_000);

chromium('a dismissed popover plays its exit after what it plays, as both were when it closed', async () => {
  const { p, close } = await page('chromium');
  const shown = selector => seen(p, selector).then(s => ({ ...s, box: undefined, clickable: undefined }));
  try {
    // A spinning popover spins on as it fades (LLP 1063 D5), and its hold waits for the fade alone.
    await p.click('#open-spin');
    await p.waitForFunction(() => document.querySelector('#spin').matches(':popover-open'));
    await p.evaluate(() => { window.spin = document.querySelector('#spin').getAnimations().find(a => a.animationName === 'spin'); });
    await p.keyboard.press('Escape');
    await frames(p);
    expect({ ...(await shown('#spin')), spin: await p.evaluate(() => window.spin.playState) }).toEqual({
      open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['spin normal', 'fade normal'], spin: 'running',
    });
    await finish(p, '#spin');
    expect(await shown('#spin')).toMatchObject({ shown: false, dismissing: null, held: '' });

    // Its `toggle` rewrites its bound exit as it closes: the exit it began plays on.
    await p.click('#open-bound');
    await p.waitForFunction(() => document.querySelector('#bound').matches(':popover-open'));
    await p.keyboard.press('Escape');
    await p.waitForFunction(() => document.querySelector('#bound').style.getPropertyValue('--exact-exit-animation').includes('20s'));
    await frames(p);
    expect({
      ...(await shown('#bound')),
      durations: await p.evaluate(() => document.querySelector('#bound').getAnimations().filter(a => a.animationName !== undefined).map(a => a.effect.getComputedTiming().duration)),
    }).toEqual({ open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['fade normal'], durations: [10000] });
    await finish(p, '#bound');

    // A popover a control in it opened, closing it, stays open once its exit ends, as one with no exit does.
    await p.evaluate(() => { document.querySelector('#panel').showPopover(); document.querySelector('#tip').showPopover(); });
    await p.focus('#in-panel');
    await p.keyboard.press('Enter');
    await p.waitForFunction(() => document.querySelector('#tip-child').matches(':popover-open'));
    const opened = () => p.evaluate(() => ['panel', 'tip', 'tip-child'].filter(id => document.getElementById(id).matches(':popover-open')));
    // (Frames in which its sweep, menu-rows.js, sees the leaving popover)
    await frames(p);
    expect({ opened: await opened(), panel: (await shown('#panel')).dismissing }).toEqual({ opened: ['tip', 'tip-child'], panel: 'play' });
    await finish(p, '#panel');
    await frames(p);
    expect(await opened()).toEqual(['tip', 'tip-child']);

    // A `@media`-cascaded exit plays while a descendant popover without its own exit does not inherit an ancestor's.
    await p.evaluate(() => document.querySelector('#media-exit').showPopover());
    await p.keyboard.press('Escape');
    await frames(p);
    const mediaDuring = await shown('#media-exit');
    await finish(p, '#media-exit');
    await p.evaluate(() => document.querySelector('#child-no-exit').showPopover());
    await p.keyboard.press('Escape');
    await frames(p);
    const childDuring = await shown('#child-no-exit');
    expect({ mediaDuring, childDuring }).toEqual({
      mediaDuring: { open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['fade normal'] },
      childDuring: { open: false, shown: false, dismissing: null, held: '', exiting: false, box: undefined, clickable: undefined, playing: [] },
    });
  } finally {
    await close();
  }
}, 60_000);

chromium('an inactive named timeline stays suppressed when a popover closes with an exit', async () => {
  const { p, close } = await page('chromium', { source: inactiveTimeline });
  try {
    await p.waitForFunction(() => document.querySelector('#inactive-tl').hasAttribute('data-exact-timeline-inactive'));
    await p.evaluate(() => document.querySelector('#inactive-tl').showPopover());
    await p.keyboard.press('Escape');
    await frames(p);
    expect({ ...(await seen(p, '#inactive-tl')), box: undefined, clickable: undefined }).toEqual({
      open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['fade normal'],
    });
    await finish(p, '#inactive-tl');
  } finally {
    await close();
  }
}, 60_000);

chromium('a dismissed popover stands where it stood as it closed, though what placed it goes', async () => {
  const { p, close } = await page('chromium');
  const box = selector => p.evaluate(selector => {
    const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
    return [x, y, width, height];
  }, selector);
  const same = (a, b) => a.every((v, i) => Math.abs(v - b[i]) < 0.1);
  const grow = time => p.evaluate(time => { document.querySelector('#placed').getAnimations().find(a => a.animationName === 'grow').currentTime = time; }, time);
  try {
    // A menu whose `toggle` removes its invoker as it closes, closed halfway through its entrance, which scales it: as
    // that entrance ends during the exit, it fills the box it had open.
    await p.click('#placed-button');
    await p.waitForFunction(() => document.querySelector('#placed').matches(':popover-open'));
    await grow(10000);
    const placed = await box('#placed');
    await grow(5000);
    await p.keyboard.press('Escape');
    await p.waitForFunction(() => !document.querySelector('#placed-button'));
    await frames(p);
    await grow(10000);
    const menu = { dismissing: (await seen(p, '#placed')).dismissing, kept: same(await box('#placed'), placed) };
    await finish(p, '#placed');
    // One its author placed by `left` and `top`, flipped into the window from that point: it keeps that place.
    await p.click('#open-inset');
    await p.waitForFunction(() => document.querySelector('#inset').matches(':popover-open'));
    const inset = await box('#inset');
    await p.keyboard.press('Escape');
    await frames(p);
    expect({ menu, inset: { dismissing: (await seen(p, '#inset')).dismissing, flipped: inset[0] < 750 && inset[1] < 560, kept: same(await box('#inset'), inset) } })
      .toEqual({ menu: { dismissing: 'play', kept: true }, inset: { dismissing: 'play', flipped: true, kept: true } });
    await finish(p, '#inset');
    // One its invoker places, sized by percentages of its anchor's cell; one translated, with a transition on
    // `translate`; a zoomed frame; a pressable popover scaled with `-exact-press-scale`; and anchored popovers with
    // percentage padding: each keeps its border box and inner content placement.
    const boxes = {};
    for (const [id, show, inner] of [
      ['half', () => p.click('#half-button')],
      ['moved', () => p.evaluate(() => document.querySelector('#moved').showPopover())],
      ['zoomed', () => p.evaluate(() => document.querySelector('#zoomed').showPopover())],
      ['press-scaled', () => p.evaluate(() => document.querySelector('#press-scaled').showPopover())],
      ['pct-a', () => p.click('#pct-a-btn'), '#pct-a-text'],
      ['pct-b', () => p.click('#pct-b-btn'), '#pct-b-text'],
    ]) {
      await show();
      await p.waitForFunction(id => document.getElementById(id).matches(':popover-open'), id);
      const shown = await box(`#${id}`), shownInner = inner ? await box(inner) : null;
      await p.keyboard.press('Escape');
      await frames(p);
      boxes[id] = {
        dismissing: (await seen(p, `#${id}`)).dismissing,
        kept: same(await box(`#${id}`), shown),
        ...(inner ? { innerKept: same(await box(inner), shownInner) } : {}),
      };
      await finish(p, `#${id}`);
    }
    expect(boxes).toEqual({
      half: { dismissing: 'play', kept: true },
      moved: { dismissing: 'play', kept: true },
      zoomed: { dismissing: 'play', kept: true },
      'press-scaled': { dismissing: 'play', kept: true },
      'pct-a': { dismissing: 'play', kept: true, innerKept: true },
      'pct-b': { dismissing: 'play', kept: true, innerKept: true },
    });
  } finally {
    await close();
  }
}, 60_000);

chromium('a popover removed as it leaves stays for its exit before the presence piece arrives', async () => {
  let release;
  const arrived = new Promise(resolve => { release = resolve; });
  const { p, close } = await page('chromium', { routing: context => context.route(/presence-glue/, route => arrived.then(() => route.continue())) });
  try {
    await p.click('#open-kept');
    await p.waitForFunction(() => document.querySelector('#kept')?.matches(':popover-open'));
    await p.keyboard.press('Escape');
    await frames(p);
    await p.click('#drop-kept');
    await p.waitForFunction(() => !document.querySelector('#kept'));
    await frames(p);
    expect({ ...(await seen(p, '#kept')), box: undefined }).toEqual({
      open: false, shown: true, clickable: false, dismissing: 'play', held: '10000ms', exiting: true, box: undefined, playing: ['fade normal'],
    });
    release();
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => document.querySelectorAll('[data-exiting], [data-exact-dismissing], [style*="--exact-dismissal"]').length)).toBe(0);
  } finally {
    release();
    await close();
  }
}, 60_000);

// With the presence piece held back, a row removed as its popover leaves keeps its wrapper in the list, and an update
// that then empties the list keeps it too, until the exit ends.
chromium('a list emptied while a row it removed leaves keeps that row for its exit before the presence piece arrives', async () => {
  let release;
  const arrived = new Promise(resolve => { release = resolve; });
  const { p, close } = await page('chromium', { source: rows, routing: context => context.route(/presence-glue/, route => arrived.then(() => route.continue())) });
  const leaving = () => p.evaluate(() => [...document.querySelectorAll('#rows > [data-exiting] > [popover][data-exiting]')].map(el => el.getAttribute('data-exact-dismissing')));
  try {
    await p.evaluate(() => document.querySelector('#pop-a').showPopover());
    await p.keyboard.press('Escape');
    await frames(p);
    await p.click('#drop-a');
    await p.waitForFunction(() => !document.querySelector('#pop-a'));
    const dropped = await leaving();
    await p.click('#drop-all');
    await p.waitForFunction(() => !document.querySelector('#pop-b'));
    await frames(p);
    expect({ dropped, emptied: await leaving() }).toEqual({ dropped: ['play'], emptied: ['play'] });
    release();
    await finish(p, '[popover][data-exiting]');
    expect(await p.evaluate(() => document.querySelector('#rows').children.length)).toBe(0);
  } finally {
    release();
    await close();
  }
}, 60_000);

// A `<form popover>` (as a page module may render) whose control is named `style` shadows `form.style`.
chromium('a form popover whose control is named style plays its exit', async () => {
  const { p, close } = await page('chromium');
  const errors = [];
  p.on('pageerror', e => errors.push(e.message));
  try {
    await p.evaluate(() => {
      const form = document.createElement('form');
      form.id = 'form-pop';
      form.popover = 'auto';
      form.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
      form.innerHTML = '<input name="style"><input name="x" id="form-x">';
      document.querySelector('#exact-root').append(form);
      form.showPopover();
      form.hidePopover();
    });
    await frames(p);
    expect({ ...(await seen(p, '#form-pop')), box: undefined, clickable: undefined, errors })
      .toEqual({ open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, box: undefined, clickable: undefined, playing: ['fade normal'], errors: [] });
    await finish(p, '#form-pop');
    expect(await p.evaluate(() => document.querySelector('#form-pop').hasAttribute('data-exact-dismissing'))).toBe(false);
  } finally {
    await close();
  }
}, 60_000);

chromium('a sheet holding a popover still shown for its exit closes at once, as one holding an open popover does', async () => {
  const { p, close } = await page('chromium', { source: sheets });
  try {
    await p.click('#present');
    await p.waitForFunction(() => document.querySelector('#sheet') !== null);
    await p.click('#open-tip');
    await p.waitForFunction(() => document.querySelector('#tip').matches(':popover-open'));
    await p.keyboard.press('Escape');
    await frames(p);
    expect((await seen(p, '#tip')).dismissing).toBe('play');
    await p.click('#done');
    await p.waitForFunction(() => document.querySelector('#present') !== null && !document.querySelector('#sheet:not([data-exiting])'));
    expect(await p.evaluate(() => document.querySelectorAll('[navigationPresentation="modal"], [popover]').length)).toBe(0);
  } finally {
    await close();
  }
}, 60_000);

chromium('under reduced motion, or in a browser without CSS overlay, a dismissed popover closes at once', async () => {
  const at = async (options, dismissals) => {
    const { p, close } = await page('chromium', options);
    try {
      const out = [];
      for (let i = 0; i < dismissals; i++) {
        await open(p);
        await p.keyboard.press('Escape');
        await frames(p);
        out.push(await seen(p, '#pop'));
      }
      const journal = await p.evaluate(() => [...globalThis.exact.journal].filter(line => line.includes('dismissed popover')).length);
      return { closed: out.every(s => !s.open && !s.shown && s.dismissing === null && s.held === '' && !s.playing.length), journal };
    } finally {
      await close();
    }
  };
  expect({
    reduced: await at({ reducedMotion: 'reduce' }, 1),
    noOverlay: await at({ before: () => {
      const supports = CSS.supports;
      CSS.supports = (...a) => (a.length === 2 && a[0] === 'overlay' ? false : supports.apply(CSS, a));
    } }, 2),
  }).toEqual({ reduced: { closed: true, journal: 0 }, noOverlay: { closed: true, journal: 1 } });

  // Under reduced motion, one an `if` is removing, playing the exit that removal plays, closes at once too.
  const { p, close } = await page('chromium', { reducedMotion: 'reduce' });
  try {
    await open(p);
    await p.click('#drop');
    await p.waitForFunction(() => document.querySelector('[popover][data-exiting]') !== null);
    await p.keyboard.press('Escape');
    await frames(p);
    expect(await p.evaluate(() => [...document.querySelectorAll('[popover][data-exiting], [data-exact-dismissing]')]
      .map(el => [el.getAttribute('data-exact-dismissing'), getComputedStyle(el).display !== 'none']))).toEqual([]);
  } finally {
    await close();
  }
}, 60_000);

// The agent's clock owns the hold as it owns the exit, and it refuses what the person cannot press.
chromium('the agent finds a leaving popover inert and its exit on the clock', async () => {
  const { dir, server } = await fixture();
  const browser = await drive({ host: 'web', url: server.url.href, app: dir, webDist: resolve(dir, 'dist'), size: [800, 600] });
  try {
    await browser.tap('Open');
    await browser.type('Inside', { key: 'Escape' });
    const refused = await browser.tap('Drop').then(() => null, e => e.message);
    const toggles = (await browser.state()).slots.toggles;
    const settled = await browser.clock('settle');
    expect({ refused, toggles, settled: settled.clock, hidden: (await browser.layout('Inside')).node.visible.hidden })
      .toEqual({ refused: expect.stringContaining('hidden or inert'), toggles: 'open,closed,', settled: 10000, hidden: true });
  } finally {
    await browser.close();
  }
}, 60_000);

for (const [engine, test] of [['firefox', firefox], ['webkit', webkit]]) {
  test(`${engine}: a dismissed popover plays its exit only where the browser has CSS overlay`, async () => {
    const { p, close } = await page(engine);
    try {
      const overlay = await p.evaluate(() => CSS.supports('overlay', 'auto') && CSS.supports('transition-behavior', 'allow-discrete'));
      await open(p);
      await p.keyboard.press('Escape');
      await p.waitForFunction(() => document.querySelector('#toggles').textContent.endsWith('closed,'));
      await frames(p);
      const journal = await p.evaluate(() => [...globalThis.exact.journal].filter(line => line.includes('dismissed popover')).length);
      const inherited = await p.evaluate(() => getComputedStyle(document.querySelector('#child-no-exit')).getPropertyValue('--exact-exit-animation').trim());
      expect({ ...(await seen(p, '#pop')), box: undefined, clickable: undefined, journal, inherited }).toEqual(overlay
        ? { open: false, shown: true, dismissing: 'play', held: '10000ms', exiting: false, playing: ['fade reverse', 'fade normal'], journal: 0, inherited: '' }
        : { open: false, shown: false, dismissing: null, held: '', exiting: false, playing: [], journal: 1, inherited: '' });
    } finally {
      await close();
    }
  }, 60_000);
}

// The wasm target removes a view by the kernel's `destroy`, with an `exit` op when the removed root's exit is not empty.
const wasmDist = process.env.EXACT_WEB_DIST;
const compiler = resolve(import.meta.dir, '../..', process.env.CARGO_TARGET_DIR ?? 'target', `debug/contract${EXE}`);
const wasmBrowser = chromiumFor({ needs: webNeeds(resolveApp('caltrain')) }).unavailable;
const wasmTest = wasmBrowser ? need('chrome', wasmBrowser) : need('fixture', wasmDist && existsSync(compiler)
  ? null : 'a Caltrain wasm build (EXACT_WEB_DIST) and the debug contract binary are required');

wasmTest('wasm target: a popover removed as it leaves stays for its exit, with or without an exit op', async () => {
  const dir = mkdtempSync(resolve(import.meta.dir, '../../target/popover-exit-wasm-'));
  let session;
  try {
    const path = resolve(dir, 'app.contract'), plan = resolve(dir, 'app.plan');
    writeFileSync(path, app);
    const built = Bun.spawnSync([compiler, 'build', path, '-o', plan]);
    expect(built.exitCode, built.stderr.toString()).toBe(0);
    session = await drive({ host: 'web', webDist: realpathSync(wasmDist), plan, size: [800, 600] });
    const page = fn => session.carrier.evaluate(`(${fn})()`);
    const leaving = () => page(() => [...document.querySelectorAll('[popover][data-exiting]')].map(el => [el.getAttribute('data-exact-dismissing'), getComputedStyle(el).display !== 'none']));
    const out = {};
    for (const [id, drop] of [['kept', 'Drop kept'], ['cleared', 'Drop cleared']]) {
      await page(`() => document.getElementById('${id}').showPopover()`);
      await page(`() => document.getElementById('${id}').hidePopover()`);
      await session.clock('+16');
      const exit = await page(`() => !!document.getElementById('${id}').style.getPropertyValue('--exact-exit-animation')`);
      await session.tap(drop);
      out[id] = { exit, leaving: await leaving() };
      await session.clock('settle');
      out[id].after = await leaving();
    }
    // Wasm inline `scale: calc(...) !important` with `-exact-press-scale` is suppressed during measurement too.
    await page(() => document.getElementById('press-scaled').showPopover());
    const pressOpen = await page(() => {
      const r = document.getElementById('press-scaled').getBoundingClientRect();
      return [r.x, r.y, r.width, r.height];
    });
    await page(() => document.getElementById('press-scaled').hidePopover());
    await session.clock('+16');
    const pressDuring = await page(() => {
      const el = document.getElementById('press-scaled'), r = el.getBoundingClientRect();
      return { dismissing: el.getAttribute('data-exact-dismissing'), box: [r.x, r.y, r.width, r.height] };
    });
    await session.clock('settle');
    expect({
      out,
      pressDismissing: pressDuring.dismissing,
      pressKept: pressDuring.box.every((v, i) => Math.abs(v - pressOpen[i]) < 0.1),
    }).toEqual({
      out: {
        kept: { exit: true, leaving: [['play', true]], after: [] },
        // (Its exit written `none` by its `toggle`, the kernel sends no `exit` op as it removes it)
        cleared: { exit: false, leaving: [['play', true]], after: [] },
      },
      pressDismissing: 'play',
      pressKept: true,
    });
  } finally {
    await session?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);
