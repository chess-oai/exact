import { afterAll, beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from './agent-launch.mjs';
import { render } from './agent-inspect.mjs';
import { openExpectation, runTests } from './agent-test.mjs';
import { need } from './coverage.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));

test('openExpectation checks popover and dialog open state and explains non-top-layer targets', () => {
  const nodes = [
    { id: 1, depth: 0, type: 'View', props: { testId: 'page' } },
    { id: 2, depth: 1, type: 'View', props: { id: 'menu', popover: 'manual', testId: 'menu' }, open: false },
    { id: 3, depth: 2, type: 'Text', props: { testId: 'menu-text', text: 'menu' } },
    { id: 4, depth: 1, type: 'View', props: { id: 'unnamed-pop', popover: 'auto' }, open: true },
    { id: 5, depth: 2, type: 'Text', props: { testId: 'inner-label', text: 'hi' } },
    { id: 6, depth: 1, type: 'View', props: { semanticTag: 'dialog', testId: 'dlg' }, open: true },
    { id: 7, depth: 2, type: 'Text', props: { testId: 'dlg-text', text: 'body' } },
    { id: 8, depth: 1, type: 'View', props: { popover: 'auto', testId: 'unreported' } },
    { id: 9, depth: 1, type: 'View', props: { popover: 'auto', testId: 'dup' }, inactive: true, open: true },
    { id: 10, depth: 1, type: 'View', props: { popover: 'auto', testId: 'dup' }, open: false },
  ];

  expect(openExpectation(nodes, 'menu', false)).toBeNull();
  expect(openExpectation(nodes, 'menu', true).message).toBe('expected "menu" open, it was closed');
  expect(openExpectation(nodes, 'dlg', true)).toBeNull();
  expect(openExpectation(nodes, 'dlg', false).message).toBe('expected "dlg" closed, it was open');
  expect(openExpectation(nodes, 'dup', false)).toBeNull();
  expect(openExpectation(nodes, 'dup', true).message).toBe('expected "dup" open, it was closed');

  expect(openExpectation(nodes, 'gone', true).message).toBe('expected "gone" open, no view carries that testId');
  expect(openExpectation(nodes, 'page', false).message).toBe('expected "page" closed, "page" is not a popover or dialog');
  expect(openExpectation(nodes, 'menu-text', false).message).toBe(
    'expected "menu-text" closed, "menu-text" is not a popover or dialog (its enclosing popover is "menu" (currently closed); write `expect closed "menu"`)',
  );
  expect(openExpectation(nodes, 'inner-label', true).message).toBe(
    'expected "inner-label" open, "inner-label" is not a popover or dialog (it sits inside popover #unnamed-pop (currently open); put a testId on that popover and target it)',
  );
  expect(openExpectation(nodes, 'dlg-text', false).message).toBe(
    'expected "dlg-text" closed, "dlg-text" is not a popover or dialog (its enclosing dialog is "dlg" (currently open); write `expect closed "dlg"`)',
  );
  expect(openExpectation(nodes, 'unreported', true).message).toBe(
    'expected "unreported" open, the host did not report open state for "unreported"',
  );

  // Parent-linked nodes without depth still find their enclosing popover.
  const parentOnly = [
    { id: 10, parent: null, type: 'View', props: { popover: 'auto', testId: 'pop' }, open: false },
    { id: 11, parent: 10, type: 'Text', props: { testId: 'leaf', text: 'x' } },
  ];
  expect(openExpectation(parentOnly, 'leaf', false).message).toContain('write `expect closed "pop"`');

  // Unopened tab panel hint rides along when missing.
  const tabbed = [{ id: 1, depth: 0, type: 'View', props: {}, unopened: true }];
  expect(openExpectation(tabbed, 'menu', true).message).toContain('tab');
});

test('render tree marks open and closed popovers/dialogs and leaves ordinary views unmarked', () => {
  const out = render('tree', {
    generation: 1, epoch: 1, incarnation: 1, clock: 0,
    nodes: [
      { id: 1, depth: 0, type: 'View', props: { testId: 'page' } },
      { id: 2, depth: 1, type: 'View', props: { popover: 'manual', testId: 'menu' }, open: false },
      { id: 3, depth: 1, type: 'View', props: { semanticTag: 'dialog', testId: 'dlg' }, open: true },
    ],
  });
  expect(out).toContain('View#1 [page]\n');
  expect(out).toContain('View#2 [menu] [closed]');
  expect(out).toContain('View#3 [dlg] [open]');
});

const APP_CONTRACT = `keyframes fadeOut
  from opacity=1
  to opacity=0

component App
  action present
    showPopover("menu")
  action follow(entry: IntersectionObserverEntry)
    if !entry.isIntersecting
      hidePopover("menu")
  action openDlg
    showModal("dlg")
  action closeDlg
    close("dlg")
  action openLeaving
    showModal("leaving-dlg")
  action closeLeaving
    close("leaving-dlg")
  view
    scroll testId="page" height="100%" overflow-y="scroll"
      button "Open" press=present testId="launch"
      button "Auto" popovertarget="auto-menu" testId="open-auto"
      button "Dialog" press=openDlg testId="open-dlg"
      button "Leaving" press=openLeaving testId="open-leaving"
      button "Outside" testId="outside"
      column intersect=follow testId="anchor"
        text "anchor"
      column height="3000px"
        text "Below"
      column id="menu" popover="manual" testId="menu"
        text "menu" testId="menu-text"
      column id="auto-menu" popover="auto" testId="auto-menu"
        text "auto body"
      dialog id="dlg" testId="dlg"
        text "dialog body"
        button "Done" press=closeDlg testId="close-dlg"
      dialog id="leaving-dlg" testId="leaving-dlg" -exact-exit-animation="fadeOut 60s linear both"
        text "leaving body"
        button "Dismiss" press=closeLeaving testId="close-leaving"
`;

const TEST_CONTRACT = `test "manual popover opens and closes on scroll without app state (#3713)"
  expect closed "menu"
  tap "launch"
  expect open "menu"
  tap "page" wheel 0 2000
  expect tree has "menu"
  expect closed "menu"

test "auto popover opens via popovertarget and closes on light dismiss"
  expect closed "auto-menu"
  tap "open-auto"
  expect open "auto-menu"
  tap "outside"
  expect closed "auto-menu"

test "dialog opens via showModal and closes via close and back"
  expect closed "dlg"
  tap "open-dlg"
  expect open "dlg"
  tap "close-dlg"
  expect closed "dlg"
  tap "open-dlg"
  expect open "dlg"
  back
  expect closed "dlg"

test "dialog with exit animation reads closed while dismissing"
  tap "open-leaving"
  expect open "leaving-dlg"
  tap "close-leaving"
  expect closed "leaving-dlg"

test "wrong open state fails cleanly"
  tap "launch"
  expect closed "menu"

test "descendant target names its enclosing popover"
  expect closed "menu-text"
`;

let dir, appDir, testFile, jsDist, wasmDist;
beforeAll(() => {
  if (chromium().unavailable) return;
  const builtCli = spawnSync('cargo', ['build', '-q', '-p', 'contract', '--bin', 'contract'], { cwd: ROOT, encoding: 'utf8' });
  if (builtCli.status !== 0) throw new Error(`building contract failed:\n${builtCli.stderr}`);
  dir = mkdtempSync(resolve(tmpdir(), 'exact-expect-open-'));
  appDir = resolve(dir, 'app');
  mkdirSync(appDir, { recursive: true });
  writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({
    name: 'Open fixture',
    app: { id: 'com.example.openfixture', name: 'Open fixture' },
    host: { web: {} },
    rust: false,
  }));
  writeFileSync(resolve(appDir, 'app.ts'), "export const appId = 'com.example.openfixture';\nexport const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
  writeFileSync(resolve(appDir, 'app.contract'), APP_CONTRACT);
  testFile = resolve(appDir, 'app.test.contract');
  writeFileSync(testFile, TEST_CONTRACT);
  jsDist = resolve(dir, 'js-dist');
  wasmDist = resolve(dir, 'wasm-dist');
  for (const [dist, extra] of [[jsDist, []], [wasmDist, ['--wasm']]]) {
    const r = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none', ...extra], {
      cwd: ROOT, encoding: 'utf8', maxBuffer: 64 << 20,
      env: { ...process.env, EXACT_APP_DIR: appDir, EXACT_WEB_DIST: dist, ...(extra.includes('--wasm') ? { EXACT_WEB_LINK: 'all' } : {}) },
    });
    if (r.status !== 0) throw new Error(`build (${extra.join(' ') || 'js'}) failed:\n${r.stderr}\n${r.stdout}`);
  }
}, 360_000);

afterAll(() => { if (dir) rmSync(dir, { recursive: true, force: true }); });

for (const target of ['js', 'wasm']) {
  need('chromium', chromium().unavailable)(`Chromium (${target}): expect open and expect closed work across popovers and dialogs`, async () => {
    const dist = target === 'js' ? jsDist : wasmDist;
    const { results } = await runTests({ host: 'web', app: appDir, webDist: dist, file: testFile, workers: 1 });
    const byName = Object.fromEntries(results.map((r) => [r.name, r]));
    expect(byName['manual popover opens and closes on scroll without app state (#3713)'].failures).toEqual([]);
    expect(byName['auto popover opens via popovertarget and closes on light dismiss'].failures).toEqual([]);
    expect(byName['dialog opens via showModal and closes via close and back'].failures).toEqual([]);
    expect(byName['dialog with exit animation reads closed while dismissing'].failures).toEqual([]);
    expect(byName['wrong open state fails cleanly'].failures[0]).toContain('expected "menu" closed, it was open');
    expect(byName['descendant target names its enclosing popover'].failures[0]).toContain(
      '"menu-text" is not a popover or dialog (its enclosing popover is "menu" (currently closed); write `expect closed "menu"`)',
    );
  }, 180_000);
}
