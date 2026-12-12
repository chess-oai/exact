// A dialog's `cancel` on the wasm target (LLP 1021 §4, #2782 item 4): Escape and a backdrop press under
// `closedby="any"` run the `cancel` action inside the browser's `cancel` event, after any work due then (a `change()`
// task), so its `preventDefault()` keeps the dialog open and no `close` fires; unrefused, the dialog closes and `close`
// fires. `close(id)` fires no `cancel`, and a `cancel` action that calls `close(id)` closes the dialog once. The plan is
// swapped into a wasm dist of Caltrain, which EXACT_WEB_DIST names (`EXACT_WEB_LINK=all bun host/web/build.mjs caltrain
// --wasm`); the JS target's own suite is host/web-js/dialog-cancel.test.mjs.
import { afterAll, test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from '../../../scripts/agent.mjs';
import { chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { jsTargetBuild } from '../serve.mjs';

const ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));
const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), 'debug', process.platform === 'win32' ? 'contract.exe' : 'contract');
const scratch = mkdtempSync(join(tmpdir(), 'exact-dialog-cancel-'));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));
const { unavailable } = chromium();
const wasmDist = process.env.EXACT_WEB_DIST;
const check = unavailable ? need('chrome', unavailable) : need('fixture', wasmDist ? null : 'no wasm dist of Caltrain: name one with EXACT_WEB_DIST');

const EDITOR = `component Editor
  state refuse = true
  state shut = false
  state focusOnCancel = false
  state dropOnChange = false
  state mounted = true
  state armed = 0
  state chained = 0
  state log = ""
  action asked
    log = \`\${log}cancel,\`
    if refuse
      preventDefault()
    if focusOnCancel
      focusOnCancel = false
      focus("discard")
    if shut
      close("editor")
  action closed
    log = \`\${log}close,\`
  action typed(k: string)
    log = \`\${log}key,\`
    armed = armed + 1
  action changed
    log = \`\${log}change,\`
    if dropOnChange
      mounted = false
    else
      chained = armed
  action changed2
    log = \`\${log}change2,\`
  action discard
    close("editor")
  action allow
    refuse = false
  action closeInCancel
    refuse = true
    shut = true
  action enableFocusOnCancel
    focusOnCancel = true
  action enableDropOnChange
    dropOnChange = true
  task watch when armed > 0 key=armed
    change(changed)
  task watch2 when chained > 0 key=chained
    change(changed2)
  view
    column padding=8 gap=8 key=typed
      button "Open" testId="open" command="show-modal" commandfor="editor"
      text log testId="log"
      if mounted
        dialog id="editor" testId="editor" closedby="any" cancel=asked close=closed aria-label="Editor"
          text "Unsaved changes" testId="note"
          button "Discard" id="discard" testId="discard" press=discard
          button "Allow" testId="allow" press=allow
          button "Close in cancel" testId="shut" press=closeInCancel
          button "Focus on cancel" testId="focus-cancel" press=enableFocusOnCancel
          button "Drop on change" testId="drop-change" press=enableDropOnChange
`;

check('wasm target: a dialog\'s cancel action refuses a close request by preventDefault()', async () => {
  const dist = resolve(wasmDist);
  expect(jsTargetBuild(dist), 'EXACT_WEB_DIST names a build of the JS target').toBe(false);
  const contract = join(scratch, 'app.contract'), plan = join(scratch, 'app.plan');
  writeFileSync(contract, EDITOR);
  const compile = spawnSync(compiler, ['build', contract, '-o', plan], { cwd: ROOT, encoding: 'utf8' });
  expect(compile.status, compile.stderr).toBe(0);
  const s = await open({ host: 'web', plan, webDist: dist });
  try {
    const { call, evaluate } = s.carrier;
    // Trusted input: Escape is cancelable only after a user activation (HTML's close watchers), so each follows a click.
    const click = async ([x, y]) => {
      for (const type of ['mousePressed', 'mouseReleased']) await call('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    };
    const press = async (key, code, windowsVirtualKeyCode) => {
      for (const type of ['rawKeyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode });
    };
    const escape = () => press('Escape', 'Escape', 27);
    const corner = id => evaluate(`(() => { const r = document.querySelector('[data-testid="${id}"]').getBoundingClientRect(); return [r.x + 4, r.y + 4]; })()`);
    const dialog = `document.querySelector('[data-testid="editor"]')`;
    // What the page heard, each listener after the app's: a `cancel` and whether it was refused, a `close`, and each
    // key's `keydown` and whether anything prevented it.
    await evaluate(`(() => {
      globalThis.heard = [];
      globalThis.activeCancel = null;
      ${dialog}.addEventListener('cancel', e => { globalThis.activeCancel = e; }, true);
      ${dialog}.addEventListener('cancel', e => { heard.push(e.defaultPrevented ? 'cancel refused' : 'cancel'); globalThis.activeCancel = null; });
      ${dialog}.addEventListener('close', () => { heard.push('close'); globalThis.onClose?.(); });
      document.querySelector('[data-testid="discard"]').addEventListener('focus', () => {
        if (globalThis.activeCancel) heard.push(globalThis.activeCancel.defaultPrevented ? 'focus saw prevented' : 'focus saw unprevented');
      });
      addEventListener('keydown', e => heard.push(\`key \${e.key}\${e.defaultPrevented ? ' prevented' : ''}\`));
    })()`);
    // The page once `act` has run, its `close` (a task the browser queues as it closes the dialog) has been delivered
    // and the app has settled; what it heard is taken.
    const after = async act => {
      await act();
      await evaluate(`${dialog}?.open || !${dialog} || heard.includes('close') || new Promise(done => { globalThis.onClose = done; })`, 30000);
      await s.clock('settle');
      return evaluate(`({ open: Boolean(${dialog}?.open), log: document.querySelector('[data-testid="log"]').textContent, heard: heard.splice(0) })`);
    };
    let log = '';
    const expectStep = async (act, open, logged, heard) => {
      log += logged;
      expect(await after(act)).toEqual({ open, log, heard });
    };
    await expectStep(async () => click(await corner('open')), true, '', []);
    // Each key arms a `change()` task which chains a second `change()` task, both due when Escape's `cancel` arrives.
    // Both tasks run first, inside the browser's dispatch, so `cancel` still answers, and its `preventDefault()` reaches no later key.
    await expectStep(async () => {
      await click(await corner('note'));
      await escape();
      await press('a', 'KeyA', 65);
    }, true, 'key,change,change2,cancel,key,change,change2,', ['key Escape', 'cancel refused', 'key a']);
    // The same with no turn between the keys and the close request (a script's `requestClose()`, always cancelable).
    await expectStep(() => evaluate(`(() => {
      const d = ${dialog}, key = k => d.querySelector('button').dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
      key('x');
      d.requestClose();
      key('a');
    })()`), true, 'key,change,change2,cancel,key,change,change2,', ['key x', 'cancel refused', 'key a']);
    // A `cancel` action calling `preventDefault()` and `focus("discard")` marks the DOM event prevented before focus runs.
    await expectStep(async () => {
      await click(await corner('focus-cancel'));
      await escape();
    }, true, 'key,change,change2,cancel,', ['key Escape', 'focus saw prevented', 'cancel refused']);
    await expectStep(() => click([2, 2]), true, 'cancel,', ['cancel refused']);
    await expectStep(async () => click(await corner('discard')), false, 'close,', ['close']);
    // Unrefused, Escape closes the dialog; a `cancel` that calls `close(id)` closes it once.
    for (const button of ['allow', 'shut']) {
      await click(await corner('open'));
      await expectStep(async () => {
        await click(await corner(button));
        await escape();
      }, false, 'key,change,change2,cancel,close,', ['key Escape', button === 'allow' ? 'cancel' : 'cancel refused', 'close']);
    }
    // A due `change()` task that removes the dialog's `if` branch skips dispatching `cancel` without logging `UnknownView`.
    await click(await corner('open'));
    await click(await corner('drop-change'));
    await expectStep(() => evaluate(`(() => {
      const d = ${dialog};
      d.querySelector('button').dispatchEvent(new KeyboardEvent('keydown', { key: 'x', bubbles: true, cancelable: true }));
      d.requestClose();
    })()`), false, 'key,change,', ['key x', 'cancel']);
    const { lines = [], browser = [] } = await s.logs();
    expect([...lines, ...browser].filter(line => /UnknownView|refused/i.test(line))).toEqual([]);
  } finally {
    await s.close();
  }
}, 120000);
