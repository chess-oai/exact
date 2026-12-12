import { glueCase, glueDeclarations } from './glue-fixture.mjs';
import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// A `contextmenu` in a real browser (LLP 1021 §5.1; issues/closed/20261012-web-an-exact-contextmenu-inside-a.md): a
// right-click, or on a Mac a Control-click, runs the nearest handler, which hides the browser's own menu only by
// calling `preventDefault()` (#2778); a node's `contextPopover` hides it and opens. A checkbox, switch, radio, range,
// date or time input inside a node with `contextmenu` runs that node's handler: Chrome sends the event from each of
// them and macOS runs the node's. A text field and a textarea keep the browser's edit menu: no handler runs and
// nothing prevents it (review b5-b 3). The app is compiled from Contract and driven by the agent on each target: the
// JS target built here, as `exact` builds it, and the wasm target when EXACT_WEB_DIST names a wasm dist of Caltrain
// (`EXACT_WEB_LINK=all bun host/web/build.mjs caltrain --wasm`), with the plan swapped in.
import { afterAll, test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync as readBytes, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { open } from '../../../scripts/agent.mjs';
import { chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { jsTargetBuild, serveBuildTree } from '../serve.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));
const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), 'debug', process.platform === 'win32' ? 'contract.exe' : 'contract');
// A fixture's build can fail before the `try` that removes its directory.
const scratches = [];
const scratch = (prefix) => { const dir = mkdtempSync(join(tmpdir(), prefix)); scratches.push(dir); return dir; };
afterAll(() => { for (const dir of scratches) rmSync(dir, { recursive: true, force: true }); });
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const MENUS = `component Menus
  state heard = ""
  state changes = 0
  state armed = 0
  state soon = 0
  state refocusing = 0
  state priming = 0
  state vanishing = 0
  state showVanish = true
  state n = 1
  action menu(name: string)
    heard = \`\${heard}\${name};\`
  action claim(name: string)
    heard = \`\${heard}\${name};\`
    preventDefault()
  action moves(name: string)
    heard = \`\${heard}\${name};\`
    focus("probe")
  action probed
    heard = \`\${heard}probed;\`
    preventDefault()
  action arm(e: PointerEvent)
    armed = armed + 1
  action changed
    heard = \`\${heard}changed;\`
  action schedule(e: PointerEvent)
    soon = soon + 1
  action sneak
    heard = \`\${heard}sneak;\`
    preventDefault()
  task watch when armed > 0 key=armed
    change(changed)
  task later when soon > 0 key=soon
    change(sneak)
  action startVanish(e: PointerEvent)
    vanishing = vanishing + 1
  action hideVanish
    heard = \`\${heard}gone;\`
    showVanish = false
  task vanishTask when vanishing > 0 key=vanishing
    change(hideVanish)
  action rearm(e: PointerEvent)
    refocusing = refocusing + 1
  action refocused
    heard = \`\${heard}refocused;\`
    focus("again")
  task refocus when refocusing > 0 key=refocusing
    change(refocused)
  action prime(over: bool)
    if over
      priming = priming + 1
  action primed
    heard = \`\${heard}primed;\`
  task primes when priming > 0 key=priming
    change(primed)
  action grab(e: PointerEvent)
    heard = \`\${heard}grab;\`
    preventDefault()
  action checked(value: bool)
    changes = changes + 1
  action picked(value: string)
    changes = changes + 1
  action boom(e: PointerEvent)
    preventDefault()
    n = -1
  action openFocusBoom(e: PointerEvent)
    preventDefault()
    showPopover("boomPop")
    focus("boomField")
  action failFocus
    n = -1
  view
    column testId="root" gap=8 padding=8
      row disabled=true contextmenu=menu("row") testId="row" gap=8 padding=8 align-items="center" flex-wrap="wrap"
        input type="checkbox" change=checked aria-label="Check" testId="check"
        input type="checkbox" switch change=checked aria-label="Switch" testId="switch"
        input type="radio" name="r" value="a" change=picked aria-label="Radio" testId="radio"
        input type="range" min=0 max=100 value=20 aria-label="Level" width=120 testId="range"
        input type="date" value="2026-10-12" change=picked aria-label="Day" testId="date"
        input type="time" value="09:30" change=picked aria-label="Hour" testId="time"
      row contextmenu=menu("fields") testId="fields" gap=8 padding=8 align-items="center"
        input value="" change=picked aria-label="Notes" testId="field"
        textarea value="" change=picked aria-label="Body" testId="area" height=40
      row gap=8 flex-wrap="wrap"
        box contextmenu=menu("listens") testId="listens" width=80 height=32 background-color="#ddd"
        box contextmenu=claim("claims") dblclick=claim("double") testId="claims" width=80 height=32 background-color="#ddd"
        box contextmenu=menu("names") contextPopover="named" testId="names" width=80 height=32 background-color="#ddd"
        box contextmenu=moves("moves") testId="moves" width=80 height=32 background-color="#ddd"
        input id="probe" value="" focus=probed aria-label="Probe" testId="probe" width=60
        box pointerdown=schedule contextmenu=menu("late") testId="late" width=80 height=32 background-color="#ddd"
        box pointerdown=arm contextmenu=claim("chained") testId="chained" width=80 height=32 background-color="#ddd"
        box pointerdown=rearm contextmenu=claim("refocus") testId="refocus" width=80 height=32 background-color="#ddd"
        input id="again" value="" focus=probed aria-label="Again" testId="again" width=60
        box hover=prime pointerdown=grab contextmenu=menu("inherits") testId="inherits" width=80 height=32 background-color="#ddd"
        if showVanish
          box pointerdown=startVanish contextmenu=claim("vanish") testId="vanish" width=80 height=32 background-color="#ddd"
        box contextmenu=boom testId="boom" width=80 height=32 background-color="#ddd"
        box contextmenu=openFocusBoom testId="focusBoom" width=80 height=32 background-color="#ddd"
      for i in range(n) key=i
        text \`\${i}\`
      row disabled=true contextPopover="pop" testId="held" gap=8 padding=8 align-items="center"
        text "Held"
        input type="checkbox" change=checked aria-label="Other" testId="other"
      text heard testId="heard"
      text \`\${changes}\` testId="changes"
      column id="named" popover="auto" testId="named" padding=8
        text "Named"
      column id="pop" popover="auto" testId="pop" padding=8
        text "Popover"
      column id="boomPop" popover="auto" testId="boomPop" padding=8
        input id="boomField" value="" focus=failFocus aria-label="BoomField" testId="boomField" width=60
`;

// Each click, from the platform at the target's middle: what the app heard, whether a control changed, whether the
// event's default (the browser's own menu, or its double-click) was prevented and, for a node that names one, whether
// its popover opened; every case is compared at once.
async function drive(s, target, openFresh) {
  // Whether each `contextmenu` and `dblclick` was prevented, read after every listener has run.
  const recordPrevented = `(() => { window.prevented = []; for (const type of ['contextmenu', 'dblclick']) addEventListener(type, e => setTimeout(() => { prevented.push(e.defaultPrevented); window.onPrevented?.(e.defaultPrevented); }), true); })()`;
  await s.carrier.evaluate(recordPrevented);
  const got = [], want = [];
  let heard = '';
  const click = async (how, id, menu, prevented, popover) => {
    await s.tap(id, { 'right-click': { contextmenu: true }, 'Control-click': { modifiers: 'Control' }, 'double-click': { dblclick: true } }[how]);
    await s.clock('+16');
    const { slots } = await s.state(), added = slots.heard.slice(heard.length);
    heard = slots.heard;
    // A popover read open is shut again, so that it covers no later target.
    const open = popover ? ` · ${popover} open ${await s.carrier.evaluate(`(() => { const p = document.querySelector('[data-testid=${popover}]'), open = p.matches(':popover-open'); if (open) p.hidePopover(); return open; })()`)}` : '';
    got.push(`${how} ${id}: ${added || '-'} · changes ${slots.changes} · prevented ${await s.carrier.evaluate('prevented.at(-1)')}${open}`);
    want.push(`${how} ${id}: ${menu} · changes 0 · prevented ${prevented}${popover ? ` · ${popover} open true` : ''}`);
  };
  // A handler that only listens leaves the browser's menu; one that calls `preventDefault()` hides it, and so does a
  // `contextPopover` on the node, whose handler runs first.
  await click('right-click', 'listens', 'listens;', false);
  await click('right-click', 'claims', 'claims;', true);
  await click('right-click', 'names', 'names;', true, 'named');
  // The focus action that one's `focus()` runs is another event's: its `preventDefault()` leaves the menu alone.
  await click('right-click', 'moves', 'moves;probed;', false);
  // A `change()` task due as the menu arrives runs first on both targets; then the menu runs synchronously inside its
  // DOM listener so only its own `preventDefault()` hides the browser's menu (LLP 1021 §5.1, #2778).
  await click('right-click', 'late', 'sneak;late;', false);
  await click('right-click', 'chained', 'changed;chained;', true);
  await click('right-click', 'refocus', 'refocused;probed;refocus;', true);
  // A held `pointerdown` that called `preventDefault()` on the same node runs before the menu without canceling it.
  await click('right-click', 'inherits', 'primed;grab;inherits;', false);
  // When a due `change()` removes the node before its menu runs, the detached node's action never runs and leaves the browser's menu.
  await click('right-click', 'vanish', 'gone;', false);
  // A `dblclick` action's `preventDefault()` (Messages' `select` is bound to both) prevents what was already prevented.
  await click('double-click', 'claims', 'double;', true);
  // A container's disabled attribute suppresses neither its context action nor its popover on either target.
  const controls = ['check', 'switch', 'radio', 'range', 'date', 'time'];
  for (const id of controls) await click('right-click', id, 'row;', false);
  // A Control-click is the Mac's secondary click, which Chrome sends as `contextmenu` there (the range's own down
  // moves its value first, as Chrome's does).
  if (process.platform === 'darwin') for (const id of controls) await click('Control-click', id, 'row;', false);
  // A text field's own edit menu stays the browser's, and the handler above it does not run.
  for (const id of ['field', 'area']) await click('right-click', id, '-', false);
  // The popover a node names opens from a control inside it, and the control stays as it was.
  await click('right-click', 'other', '-', true, 'pop');
  expect(got).toEqual(want);
  // A claiming contextmenu whose synchronous render fails poisons the runner and discards the cancellation on both targets.
  const beforeBoom = await s.carrier.evaluate('prevented.length');
  await s.tap('boom', { contextmenu: true });
  const boomPrevented = await s.carrier.evaluate(`prevented.length > ${beforeBoom} ? prevented.at(-1) : new Promise(r => { window.onPrevented = v => { window.onPrevented = null; r(v); }; })`);
  const { lines, host } = await s.logs({ all: true });
  expect(boomPrevented).toBe(false);
  expect([...lines, ...host].some(line => /range|poison/i.test(line))).toBe(true);
  // A claiming contextmenu whose own render succeeds keeps its preventDefault() even if a post-render focus= handler fails and poisons.
  const s2 = await openFresh();
  try {
    await s2.carrier.evaluate(recordPrevented);
    const beforeFocusBoom = await s2.carrier.evaluate('prevented.length');
    await s2.tap('focusBoom', { contextmenu: true });
    const focusBoomPrevented = await s2.carrier.evaluate(`prevented.length > ${beforeFocusBoom} ? prevented.at(-1) : new Promise(r => { window.onPrevented = v => { window.onPrevented = null; r(v); }; })`);
    const ui = await s2.carrier.evaluate(`({ open: document.querySelector('[data-testid="boomPop"]').matches(':popover-open'), active: document.activeElement?.id ?? '' })`);
    const logs2 = await s2.logs({ all: true });
    expect(focusBoomPrevented).toBe(true);
    expect(ui).toEqual({ open: true, active: 'boomField' });
    expect([...logs2.lines, ...logs2.host].some(line => /range|poison/i.test(line))).toBe(true);
  } finally {
    await s2.close();
  }
}

const compiled = () => {
  const dir = scratch('exact-contextmenu-'), contract = join(dir, 'app.contract'), plan = join(dir, 'app.plan');
  writeFileSync(contract, MENUS);
  const compile = spawnSync(compiler, ['build', contract, '-o', plan], { cwd: ROOT, encoding: 'utf8' });
  expect(compile.status, compile.stderr).toBe(0);
  return { dir, plan };
};

check('JS target: a contextmenu action hides the browser\'s menu only by preventDefault(); a text field keeps it', async () => {
  const { dir, plan } = compiled(), dist = join(dir, 'dist');
  const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'caltrain', '--plan', plan, '--out', dist, '--render', 'none'], { cwd: ROOT, encoding: 'utf8' });
  expect(build.status, build.stderr).toBe(0);
  const server = createServer((request, response) => serveBuildTree(dist, request, response));
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  let s;
  try {
    const openFresh = () => open({ host: 'web', url: `http://127.0.0.1:${server.address().port}/` });
    s = await openFresh();
    await drive(s, 'JS', openFresh);
  } finally {
    await s?.close();
    server.close();
  }
}, 120000);

const wasmDist = process.env.EXACT_WEB_DIST;
(unavailable ? check : need('fixture', wasmDist ? null : 'no wasm dist of Caltrain: name one with EXACT_WEB_DIST'))('wasm target: a contextmenu action hides the browser\'s menu only by preventDefault(); a text field keeps it', async () => {
  expect(jsTargetBuild(resolve(wasmDist)), 'EXACT_WEB_DIST names a build of the JS target').toBe(false);
  const { plan } = compiled();
  const openFresh = () => open({ host: 'web', plan, webDist: resolve(wasmDist) });
  const s = await openFresh();
  try { await drive(s, 'wasm', openFresh); } finally { await s.close(); }
}, 240000);

// Held-batch wasm behaviour (LLP 1021 §5.1, #2778):
// 1. While `presence-glue.js` is loading and holding an exit batch, `wheel`, `keydown`, and `pointerdown` stay
//    unprevented (matching `origin/main` event for event), `contextmenu` prevents the browser's menu because it is
//    queued behind an existing hold, and releasing `presence-glue.js` preserves both the exiting node's animation and
//    a surviving sibling's layout transition. Once loaded, each event's own `preventDefault()` decides.
// 2. A held `pointerdown` removing an animated node while `presence-glue.js` loads does not cancel a listening `wheel`,
//    and a `contextmenu` arriving behind that hold prevents the menu while keeping both exit animations.
// 3. When nothing is held yet, a listening `contextmenu` whose own exit animation creates the first held batch leaves
//    the browser's menu open; a subsequent listening `contextmenu` behind that hold prevents, and a claiming one prevents.
(unavailable ? check : need('fixture', wasmDist ? null : 'no wasm dist of Caltrain: name one with EXACT_WEB_DIST'))('wasm target: with a batch held, wheel/key/pointer match main, contextmenu prevents, and presence animations stay intact', async () => {
  const dist = resolve(wasmDist);
  expect(jsTargetBuild(dist), 'EXACT_WEB_DIST names a build of the JS target').toBe(false);
  const compileFixture = (src, tag) => {
    const dir = scratch(`exact-ctx-${tag}-`), contract = join(dir, 'app.contract'), plan = join(dir, 'app.plan');
    writeFileSync(contract, src);
    const res = spawnSync(compiler, ['build', contract, '-o', plan], { cwd: ROOT, encoding: 'utf8' });
    expect(res.status, res.stderr).toBe(0);
    return [...readBytes(plan)];
  };
  const runPage = async (planBytes, { holdPresence = false } = {}, fn) => {
    let releasePresence, heldPresence = 0;
    const gate = new Promise(r => { releasePresence = r; });
    const server = createServer((req, res) => {
      const url = new URL(req.url, 'http://127.0.0.1');
      if (holdPresence && url.pathname.endsWith('presence-glue.js')) {
        heldPresence++;
        gate.then(() => serveBuildTree(dist, req, res));
        return;
      }
      serveBuildTree(dist, req, res);
    });
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const context = await browser.newContext();
      const page = await context.newPage();
      await page.goto(`http://127.0.0.1:${server.address().port}/shell.html`, { waitUntil: 'domcontentloaded' });
      await page.evaluate(() => globalThis.exact.ready);
      await page.evaluate(bytes => globalThis.exact.reload(new Uint8Array(bytes), true), planBytes);
      await page.waitForFunction(() => typeof globalThis.exact?.pickerOpened === 'function');
      const result = await fn(page, { releasePresence, held: () => heldPresence });
      await context.close();
      return result;
    } finally {
      await browser.close();
      server.close();
    }
  };

  // 1. Hold an exit + sibling layout-transition batch while `presence-glue.js` loads; drive wheel, key, pointer, menu.
  const heldPlan = compileFixture(`keyframes fade
  to opacity=0
component HeldParity
  state shown = true
  state log = ""
  action hide
    shown = false
  action wListen(e: WheelEvent)
    log = \`\${log}wL;\`
  action wClaim(e: WheelEvent)
    log = \`\${log}wC;\`
    preventDefault()
  action kListen(k: string)
    log = \`\${log}kL;\`
  action kClaim(k: string)
    log = \`\${log}kC;\`
    preventDefault()
  action pListen(e: PointerEvent)
    log = \`\${log}pL;\`
  action pClaim(e: PointerEvent)
    log = \`\${log}pC;\`
    preventDefault()
  action mListen(e: PointerEvent)
    log = \`\${log}mL;\`
  action mClaim(e: PointerEvent)
    log = \`\${log}mC;\`
    preventDefault()
  view
    column gap=8 padding=8
      button "Hide" press=hide testId="hide"
      row width=300 height=60
        if shown
          box testId="ghost" width=150 height=40 background-color="#f00" -exact-exit-animation="fade 10s linear both"
        box testId="sibling" width=80 height=40 background-color="#0a0" -exact-layout-transition="all 10s linear"
      row gap=4
        button "L" testId="listen" wheel=wListen key=kListen pointerdown=pListen contextmenu=mListen
        button "C" testId="claim" wheel=wClaim key=kClaim pointerdown=pClaim contextmenu=mClaim
      text log testId="log"
`, 'held');
  const r1 = await runPage(heldPlan, { holdPresence: true }, async (page, { releasePresence, held }) => {
    const driveSet = () => {
      const run = (sel) => {
        const el = document.querySelector(sel);
        const w = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 10 });
        el.dispatchEvent(w);
        el.focus();
        const k = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: 'a', code: 'KeyA' });
        el.dispatchEvent(k);
        const p = new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerType: 'mouse', isPrimary: true });
        el.dispatchEvent(p);
        const m = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
        el.dispatchEvent(m);
        return { wheel: w.defaultPrevented, key: k.defaultPrevented, pointer: p.defaultPrevented, menu: m.defaultPrevented };
      };
      return { listen: run('[data-testid="listen"]'), claim: run('[data-testid="claim"]') };
    };
    const whileHeld = await page.evaluate((fn) => {
      document.querySelector('[data-testid="hide"]').click();
      return eval(`(${fn})`)();
    }, driveSet.toString());
    releasePresence();
    await page.waitForFunction(() => (document.querySelector('[data-testid="ghost"]')?.getAnimations().length ?? 0) > 0);
    const afterRelease = await page.evaluate((fn) => {
      const logHeld = document.querySelector('[data-testid="log"]').textContent;
      const ghostAnims = document.querySelector('[data-testid="ghost"]')?.getAnimations().map(a => a.animationName) ?? [];
      const siblingAnims = document.querySelector('[data-testid="sibling"]')?.getAnimations().length ?? 0;
      const afterLoad = eval(`(${fn})`)();
      return { logHeld, ghostAnims, siblingAnims, afterLoad };
    }, driveSet.toString());
    return { held: held(), whileHeld, afterRelease };
  });
  expect(r1.held).toBe(1);
  // While held: wheel/key/pointer all stay unprevented (matching `origin/main`), and contextmenu prevents.
  expect(r1.whileHeld).toEqual({
    listen: { wheel: false, key: false, pointer: false, menu: true },
    claim: { wheel: false, key: false, pointer: false, menu: true },
  });
  // After release: all inputs ran in order, exit and sibling layout animations both run, and unheld inputs answer accurately.
  expect(r1.afterRelease.logHeld).toBe('wL;kL;pL;mL;wC;kC;pC;mC;');
  expect(r1.afterRelease.ghostAnims).toEqual(['fade']);
  expect(r1.afterRelease.siblingAnims).toBeGreaterThan(0);
  expect(r1.afterRelease.afterLoad).toEqual({
    listen: { wheel: false, key: false, pointer: false, menu: false },
    claim: { wheel: true, key: true, pointer: true, menu: true },
  });

  // 2. Held pointerdown (preventDefault + exit while presence-glue.js loads) must not cancel a listening wheel,
  //    and a contextmenu arriving behind that existing hold prevents the browser menu while keeping both exit animations.
  const ownExitPlan = compileFixture(`keyframes fade
  to opacity=0
component OwnExit
  state primed = 0
  state shownA = true
  state shownB = true
  state shownC = true
  state log = ""
  action over(h: bool)
    if h
      primed = primed + 1
  action prep
    log = \`\${log}prep;\`
  task t when primed > 0 key=primed
    change(prep)
  action down(e: PointerEvent)
    log = \`\${log}down;\`
    shownA = false
    preventDefault()
  action rolled(e: WheelEvent)
    log = \`\${log}wheel;\`
  action menuHide(e: PointerEvent)
    log = \`\${log}menu;\`
    shownB = false
  action menuClaimHide(e: PointerEvent)
    log = \`\${log}claim;\`
    shownC = false
    preventDefault()
  action menuListen(e: PointerEvent)
    log = \`\${log}listen;\`
  view
    column gap=8 padding=8
      box testId="pad" width=120 height=80 background-color="#ddd" hover=over pointerdown=down wheel=rolled
      box testId="menuPad" width=120 height=80 background-color="#ccc" contextmenu=menuHide
      box testId="claimPad" width=120 height=80 background-color="#bbb" contextmenu=menuClaimHide
      box testId="listenPad" width=120 height=80 background-color="#aaa" contextmenu=menuListen
      if shownA
        box testId="ghostA" width=60 height=40 background-color="#f00" -exact-exit-animation="fade 10s linear both"
      if shownB
        box testId="ghostB" width=60 height=40 background-color="#00f" -exact-exit-animation="fade 10s linear both"
      if shownC
        box testId="ghostC" width=60 height=40 background-color="#0a0" -exact-exit-animation="fade 10s linear both"
      text log testId="log"
`, 'own-exit');
  const r2 = await runPage(ownExitPlan, { holdPresence: true }, async (page, { releasePresence, held }) => {
    const before = await page.evaluate(() => {
      const pad = document.querySelector('[data-testid="pad"]');
      pad.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse', isPrimary: true }));
      pad.dispatchEvent(new PointerEvent('pointerenter', { bubbles: false, pointerType: 'mouse', isPrimary: true }));
      pad.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerType: 'mouse', isPrimary: true }));
      const w = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 10 });
      pad.dispatchEvent(w);
      const m = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
      document.querySelector('[data-testid="menuPad"]').dispatchEvent(m);
      return { wheel: w.defaultPrevented, menu: m.defaultPrevented };
    });
    releasePresence();
    await page.waitForFunction(() => (document.querySelector('[data-testid="ghostB"]')?.getAnimations().length ?? 0) > 0);
    const anims = await page.evaluate(() => ({
      a: document.querySelector('[data-testid="ghostA"]')?.getAnimations().map(a => a.animationName) ?? [],
      b: document.querySelector('[data-testid="ghostB"]')?.getAnimations().map(a => a.animationName) ?? [],
    }));
    return { held: held(), before, anims };
  });
  expect(r2).toEqual({ held: 1, before: { wheel: false, menu: true }, anims: { a: ['fade'], b: ['fade'] } });

  // 3. When nothing is held yet, a listening contextmenu whose own exit animation creates the first held batch still
  //    leaves the browser's menu open; a subsequent listening contextmenu behind that existing hold falls back to
  //    preventing, and a claiming contextmenu creating the first held batch prevents.
  const r3 = await runPage(ownExitPlan, { holdPresence: true }, async (page, { releasePresence, held }) => {
    const before = await page.evaluate(() => {
      const first = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
      document.querySelector('[data-testid="menuPad"]').dispatchEvent(first);
      const behind = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
      document.querySelector('[data-testid="listenPad"]').dispatchEvent(behind);
      return { first: first.defaultPrevented, behind: behind.defaultPrevented };
    });
    releasePresence();
    await page.waitForFunction(() => (document.querySelector('[data-testid="ghostB"]')?.getAnimations().length ?? 0) > 0);
    const anims = await page.evaluate(() => ({
      b: document.querySelector('[data-testid="ghostB"]')?.getAnimations().map(a => a.animationName) ?? [],
      log: document.querySelector('[data-testid="log"]').textContent,
    }));
    return { held: held(), before, anims };
  });
  expect(r3).toEqual({ held: 1, before: { first: false, behind: true }, anims: { b: ['fade'], log: 'menu;listen;' } });

  const r4 = await runPage(ownExitPlan, { holdPresence: true }, async (page, { releasePresence, held }) => {
    const claimed = await page.evaluate(() => {
      const m = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
      document.querySelector('[data-testid="claimPad"]').dispatchEvent(m);
      return m.defaultPrevented;
    });
    releasePresence();
    await page.waitForFunction(() => (document.querySelector('[data-testid="ghostC"]')?.getAnimations().length ?? 0) > 0);
    const anims = await page.evaluate(() => document.querySelector('[data-testid="ghostC"]')?.getAnimations().map(a => a.animationName) ?? []);
    return { held: held(), claimed, anims };
  });
  expect(r4).toEqual({ held: 1, claimed: true, anims: ['fade'] });

  // 5. Behind a due `change()` task (no held batch), cancelable inputs (`keydown`, `wheel`, `beforeinput`, `paste`,
  //    `pointerdown`) answer synchronously inside their DOM listeners for both `preventDefault()` and
  //    `stopPropagation()`, while a `change()` task's own `preventDefault()` never cancels the arriving event (#2778).
  const duePlan = compileFixture(`component DueCancelable
  state armed = 0
  state dropTarget = false
  state showTarget = true
  state log = ""
  action arm
    armed = armed + 1
  action armDrop
    dropTarget = true
    armed = armed + 1
  action sneak
    log = \`\${log}sneak;\`
    preventDefault()
    if dropTarget
      dropTarget = false
      showTarget = false
  task watch when armed > 0 key=armed
    change(sneak)
  action outerKey(k: string)
    log = \`\${log}outerKey;\`
  action innerKey(k: string)
    log = \`\${log}innerKey;\`
    preventDefault()
    stopPropagation()
  action listenKey(k: string)
    log = \`\${log}listenKey;\`
  action outerWheel(e: WheelEvent)
    log = \`\${log}outerWheel;\`
  action innerWheel(e: WheelEvent)
    log = \`\${log}innerWheel;\`
    preventDefault()
    stopPropagation()
  action onBefore(e: InputEvent)
    log = \`\${log}before;\`
    preventDefault()
  action onPaste(e: ClipboardEvent)
    log = \`\${log}paste;\`
    preventDefault()
  action outerDown(e: PointerEvent)
    log = \`\${log}outerDown;\`
  action innerDown(e: PointerEvent)
    log = \`\${log}innerDown;\`
    preventDefault()
    stopPropagation()
  view
    column gap=8 padding=8
      button "Arm" press=arm testId="arm"
      button "ArmDrop" press=armDrop testId="armDrop"
      box key=outerKey wheel=outerWheel pointerdown=outerDown testId="outer"
        if showTarget
          button "Inner" key=innerKey wheel=innerWheel pointerdown=innerDown paste=onPaste testId="inner"
        button "Listen" key=listenKey testId="listen"
        input value="abc" aria-label="Field" beforeinput=onBefore testId="field"
      text log testId="log"
`, 'due-cancelable');
  const r5 = await runPage(duePlan, {}, async (page) => {
    return page.evaluate(() => {
      const arm = () => document.querySelector('[data-testid="arm"]').click();
      const inner = document.querySelector('[data-testid="inner"]');
      const listen = document.querySelector('[data-testid="listen"]');
      const field = document.querySelector('[data-testid="field"]');

      arm();
      inner.focus();
      const k = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: 'a', code: 'KeyA' });
      inner.dispatchEvent(k);

      arm();
      listen.focus();
      const kListen = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: 'b', code: 'KeyB' });
      listen.dispatchEvent(kListen);

      arm();
      const w = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 12 });
      inner.dispatchEvent(w);

      arm();
      field.focus();
      const bi = new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertText', data: 'z' });
      field.dispatchEvent(bi);

      arm();
      inner.focus();
      const dt = new DataTransfer();
      dt.setData('text/plain', 'hi');
      const p = new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: dt });
      inner.dispatchEvent(p);

      arm();
      const pd = new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerType: 'mouse', isPrimary: true });
      inner.dispatchEvent(pd);

      document.querySelector('[data-testid="armDrop"]').click();
      const dropped = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 12 });
      inner.dispatchEvent(dropped);

      return {
        key: k.defaultPrevented,
        listenKey: kListen.defaultPrevented,
        wheel: w.defaultPrevented,
        beforeinput: bi.defaultPrevented,
        paste: p.defaultPrevented,
        pointerdown: pd.defaultPrevented,
        dropped: dropped.defaultPrevented,
        log: document.querySelector('[data-testid="log"]').textContent,
      };
    });
  });
  expect(r5).toEqual({
    key: true,
    listenKey: false,
    wheel: true,
    beforeinput: true,
    paste: true,
    pointerdown: true,
    dropped: false,
    log: 'sneak;innerKey;sneak;listenKey;outerKey;sneak;innerWheel;sneak;before;sneak;paste;sneak;innerDown;sneak;outerWheel;',
  });
}, 240000);

// The helper both targets call: real HTML popover methods, including omitted
// source and the browser's queued, coalesced ToggleEvent.
check('popover commands preserve HTML source, focus, idempotence and toggle coalescing', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.setContent('<main id="root"><button id="trigger" data-view="1">Menu</button><div popover="auto" id="menu" data-view="2"><button id="first">Done</button></div></main>');
    const source = readFileSync(resolve(ROOT, 'host/web/navigation.js')).toString('base64');
    const result = await page.evaluate(async source => {
      const { popoverCommand: command, navigation } = await import('data:text/javascript;base64,' + source);
      const menu = document.getElementById('menu'), root = document.getElementById('root'), events = [], errors = [];
      menu.addEventListener('toggle', e => events.push([e.oldState, e.newState]));
      const changed = () => new Promise(resolve => menu.addEventListener('toggle', resolve, { once: true }));
      const run = (method, id, source) => command(method, id, source, message => errors.push(message));
      let next = changed();
      run('showPopover', 'menu', 'trigger'); run('showPopover', 'menu', 'trigger');
      document.getElementById('first').focus();
      const focus = document.activeElement.id, open = navigation.observation(root).popover;
      if (errors.length) throw new Error(errors.join('; '));
      await next;
      next = changed(); run('hidePopover', 'menu'); await next;
      next = changed(); run('showPopover', 'menu');
      const unsourced = navigation.observation(root).popover;
      run('hidePopover', 'menu');
      if (errors.length) throw new Error(errors.join('; '));
      await next;
      run('showPopover', 'absent'); run('hidePopover', 'trigger'); run('showPopover', 'menu', 'absent');
      return { focus, open, unsourced, events, errors };
    }, source);
    expect(result.focus).toBe('first');
    expect(result.open).toEqual({ phase: 'open', popover: 2, source: 1 });
    expect(result.unsourced).toEqual({ phase: 'open', popover: 2, source: null });
    expect(result.events).toEqual([['closed', 'open'], ['open', 'closed'], ['closed', 'closed']]);
    expect(result.errors).toHaveLength(3);
    expect(result.errors.every(message => message.includes('refused:'))).toBe(true);
  } finally { await browser.close(); }
}, 60000);

// Exercise the wasm dispatch arm and its end-of-batch queue over real DOM focus.
check('wasm popover and focus commands preserve authored order', async () => {
  const glue = readFileSync(resolve(ROOT, 'host/web/glue.js'), 'utf8');
  const dispatch = glueCase(glue, 'command');
  const commands = glueDeclarations(glue, ['focusCommands', 'needsLayout', 'runCommand', 'runQueuedCommands']);
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.setContent('<main id="root"><button id="trigger">Menu</button><div popover="auto" id="menu"><input id="first" autofocus></div></main>');
    const navigation = readFileSync(resolve(ROOT, 'host/web/navigation.js')).toString('base64');
    const result = await page.evaluate(async ({ navigation, commands, dispatch }) => {
      const { popoverCommand, runFocusCommands, inertAncestor } = await import('data:text/javascript;base64,' + navigation);
      const root = document.getElementById('root'), log = message => { throw new Error(message); };
      const apply = new Function('ops', 'root', 'popoverCommand', 'runFocusCommands', 'inertAncestor', 'log',
        commands + '; const host = { inputReady: true }, domCommands = []; let firstRelativeScroll = Infinity; for (const op of ops) { switch ("command") { ' + dispatch + ' } } runQueuedCommands(domCommands, firstRelativeScroll);');
      const command = (name, ...args) => ({ name, args });
      const run = ops => { apply(ops, root, popoverCommand, runFocusCommands, inertAncestor, log); return document.activeElement.id; };
      const forward = run([command('focus', 'trigger'), command('showPopover', 'menu')]);
      document.getElementById('menu').hidePopover();
      const reverse = run([command('showPopover', 'menu'), command('focus', 'trigger')]);
      return [forward, reverse];
    }, { navigation, commands, dispatch });
    expect(result).toEqual(['first', 'trigger']);
  } finally { await browser.close(); }
}, 60000);

check('wasm input-glue mouse delivers contextmenu, dblclick and wheel on a disabled container while keeping disabled refusal on drops and form controls', async () => {
  const browser = await suiteBrowser();
  const server = createServer((req, res) => {
    const name = req.url.slice(1);
    const allowed = ['input-glue.js', 'navigation.js', 'shortcut-keys.js', 'dom-intrinsics.js', 'drag-in.js', 'drag-accept.js', 'page-drag.js', 'prompt-glue.js', 'alert-message.js', 'grant-admission.js'];
    if (req.url === '/') {
      res.writeHead(200, { 'content-type': 'text/html' });
      res.end('<!doctype html><div id="exact-root"><div id="box" disabled style="width:80px;height:40px"></div><button id="btn" disabled>Off</button></div>');
      return;
    }
    if (!allowed.includes(name)) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' });
    res.end(readFileSync(resolve(ROOT, 'host/web', name)));
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  try {
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    const got = await page.evaluate(async () => {
      const { createInputHandlers } = await import('/input-glue.js');
      const root = document.getElementById('exact-root');
      const box = document.getElementById('box'), btn = document.getElementById('btn');
      const handlers = createInputHandlers({ root, views: new Map(), retiredViews: new WeakSet(), ready: () => true, inertAncestor: () => false, editMenu: () => false, dispatch() {} });
      const fired = [];
      const fire = (kind) => { fired.push(kind); return true; };
      for (const el of [box, btn]) {
        for (const kind of ['contextmenu', 'dblclick', 'wheel']) {
          el.addEventListener(kind, e => handlers.mouse(el, kind, e, fire));
        }
      }
      box.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      box.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
      box.dispatchEvent(new WheelEvent('wheel', { deltaX: 0, deltaY: 40, bubbles: true, cancelable: true }));
      handlers.mouse(box, 'dragenter', { target: box, clientX: 0, clientY: 0, exactLine: '0,0', exactTypes: [] }, fire);
      handlers.mouse(box, 'drop', { target: box, clientX: 0, clientY: 0, preventDefault() {}, stopPropagation() {}, dataTransfer: { types: [], items: [], files: [] } }, fire);
      btn.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      btn.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
      btn.dispatchEvent(new WheelEvent('wheel', { deltaX: 0, deltaY: 40, bubbles: true, cancelable: true }));
      return fired;
    });
    expect(got).toEqual([10, 11, 37]);
  } finally {
    await browser.close();
    server.close();
  }
}, 60000);
