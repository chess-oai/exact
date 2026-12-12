// @ref LLP 1166.002 D1 — verify's accessibility tree read over hand-written `tree --ax` replies (agent-ax.mjs `axFinish`
// computes their findings, as a real read's are): an unnamed field is a counted finding under its screen, app.json's
// `verify.accept` takes it, `--strict` fails on it, and an incomplete read keeps its findings and says it is incomplete.
// `bun test ./scripts/verify-ax.test.mjs`
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { axFindings, axFinish, axTree, webAx } from './agent-ax.mjs';
import { encodePng } from './png.mjs';
import { axHere, axRead } from './verify-ax.mjs';
import { report, testEnd } from './verify.mjs';

const plain = { nodes: [
  { id: 1, props: { testId: 'root' }, children: [2, 3, 4] },
  { id: 2, props: { testId: 'title' }, children: [] },
  { id: 3, props: { testId: 'save' }, children: [] },
  { id: 4, props: {}, children: [] }] };
const el = (i, id, role, name) => ({ i, parent: i ? 0 : null, id, via: 'self', role, name, states: {}, interactive: role !== 'main', native: { role } });
/** A Chrome read of `elements`, its findings computed as `tree --ax` computes them. */
const chrome = (elements, { complete = true, truncated, spanned } = {}) => axFinish({ epoch: 1, incarnation: 1, clock: 0, ...(spanned ? { spanned } : {}),
  ax: { source: 'chrome-cdp', platform: 'Chrome 1', order: 'tree', coverage: { roots: ['document'], complete, visited: elements.length },
    modal: { present: false }, elements, ...(truncated ? { truncated } : {}) } }, plain, null);
// A form whose title field has no name; its Save button and a checkbox with no testId are named.
const form = () => [el(0, 1, 'main', ''), el(1, 2, 'textbox', ''), el(2, 3, 'button', 'Save'), el(3, 4, 'checkbox', 'Done')];
const base = { host: 'web', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], shots: [], ms: 1000 };
const UNNAMED = '  unnamed  title: a textbox with no name: a screen reader says only its role; give it aria-label="…", or aria-labelledby="<id>" of the text that labels it';

test('an unnamed field is a finding under its screen, counted as check\'s are, failing the run only under --strict', () => {
  const read = axRead(chrome(form()), 'first screen');
  assert.equal(read.source, 'chrome-cdp');
  assert.equal(read.incomplete, undefined);
  assert.deepEqual(read.findings.map((f) => [f.kind, f.testId, f.node, f.line]), [['unnamed', 'title', 'title', UNNAMED]]);
  assert.deepEqual(read.accepted, []);
  // The same field at the relaunch is said once; one only a test end shows is tagged with its screen. The report groups
  // them by kind as it groups check's, and every line is in its full listing.
  const end = axRead(chrome([...form(), el(4, 9, 'button', '')]), 'adds a note');
  const r = report({ ...base, ax: [read, end, axRead(chrome(form()), 'relaunch')], listed: '.exact/verify/web-findings.txt' });
  const head = 'tree --ax first screen, 1 test end, relaunch: 2 findings';
  assert.deepEqual(r.lines.slice(1, 5), [head, '  unnamed ×2', `    ${UNNAMED.trim()}`, '    also #9']);
  assert.deepEqual(r.full, [head, UNNAMED,
    '  ("adds a note" only) unnamed  #9: a button with no name: a screen reader says only its role; give it aria-label="…", or aria-labelledby="<id>" of the text that labels it']);
  assert.equal(r.lines.at(-1), 'verify: 2 problems (2 findings; the tests passed) in 1.0 s');
  assert.equal(r.exit, 0);
  const strict = report({ ...base, ax: [read], strict: true });
  assert.equal(strict.exit, 1);
  assert.equal(strict.lines.at(-1), 'verify: 1 problem (1 finding; the tests passed) in 1.0 s');
  // A clean read says so in one line, and passes --strict; every screen's tree was read whole (`--json`'s `axUnread`).
  const clean = report({ ...base, ax: [axRead(chrome(form().slice(0, 1)), 'first screen')], strict: true });
  assert.deepEqual([clean.lines[1], clean.exit, clean.lines.at(-1), clean.axUnread], ['tree --ax first screen: no findings', 0, 'verify: clean in 1.0 s', 0]);
});

test('app.json\'s verify.accept takes an ax finding by its kind and the testId of the view it joined', async () => {
  const entry = { finding: 'unnamed', node: 'tit*', why: 'the reference has no label' };
  const read = axRead(chrome(form()), 'first screen', [entry, { finding: 'contrast', node: 'title', why: 'x' }]);
  assert.deepEqual(read.findings, []);
  assert.deepEqual(read.accepted.map((f) => [f.kind, f.accept, f.line]), [['unnamed', entry, '  unnamed  title: a textbox with no name; accepted: the reference has no label']]);
  // Another kind's entry, or a field with no testId, takes nothing.
  assert.equal(axRead(chrome(form()), 'first screen', [{ finding: 'exposed-hidden', node: 'title', why: 'x' }]).findings.length, 1);
  assert.equal(axRead(chrome([el(0, 1, 'main', ''), el(1, 4, 'textbox', '')]), 'first screen', [{ finding: 'unnamed', node: 'root', why: 'x' }]).findings.length, 1);
  const r = report({ ...base, ax: [read], accept: [entry, { finding: 'unnamed', node: 'gone', why: 'x' }], strict: true });
  assert.deepEqual(r.lines.slice(1), [
    'tree --ax first screen: no findings',
    'accepted (app.json verify.accept, not counted): 1 finding',
    '  unnamed  title: a textbox with no name; accepted: the reference has no label',
    '  accepts nothing: unnamed gone (no such finding in this run)',
    'open it: bun exact.mjs web (serves what verify checked)',
    'verify: clean in 1.0 s',
  ]);
  assert.equal(r.exit, 0);
  // An untargeted web read whose closing stamp advances on all three attempts keeps `spanned` and preserves `testId`
  // from the DOM snapshot that supplied the view ID so `verify.accept` still accepts it under `--strict`.
  const webStamps = [
    { nonce: 1, generation: 1, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 2, epoch: 1, incarnation: 1, clock: 0 },
    { nonce: 1, generation: 2, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 3, epoch: 1, incarnation: 1, clock: 0 },
    { nonce: 1, generation: 3, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 4, epoch: 1, incarnation: 1, clock: 0 },
  ];
  let webGen = 0;
  const webSnapshot = {
    strings: ['data-agent-view', '1', 'data-testid', 'play', 'BUTTON'],
    documents: [{
      nodes: { backendNodeId: [100], attributes: [[0, 1, 2, 3]], parentIndex: [-1], nodeType: [1], nodeName: [4] },
      layout: { nodeIndex: [], bounds: [] },
    }],
  };
  const webDriver = {
    carrier: {
      host: 'web', browser: 'chrome', axEnabled: 'Chrome 1',
      async evaluate() { return 'Chrome/1'; },
      async call(m) {
        return m === 'Accessibility.getFullAXTree'
          ? { nodes: [{ nodeId: 'r', role: { value: 'RootWebArea' }, childIds: ['b'] }, { nodeId: 'b', ignored: false, role: { value: 'button' }, name: { value: '' }, backendDOMNodeId: 100, childIds: [] }] }
          : webSnapshot;
      },
      async ask() { return webStamps.shift(); },
    },
    async op() { return { generation: ++webGen, epoch: 1, incarnation: 1, nodes: [{ id: 1, props: { testId: 'play' }, children: [] }] }; },
  };
  const playEntry = { finding: 'unnamed', node: 'play', why: 'icon button' };
  const webSpanned = await axHere({ host: 'web', tree: (t, o) => axTree(webDriver, t, o) }, 'first screen', [playEntry]);
  assert.deepEqual([webSpanned.findings, webSpanned.accepted.map((f) => [f.kind, f.testId]), webSpanned.incomplete], [[], [['unnamed', 'play']], 'the screen changed during the read']);
  const rWebSpanned = report({ ...base, host: 'web', ax: [webSpanned], accept: [playEntry], strict: true });
  assert.deepEqual([rWebSpanned.exit, rWebSpanned.problems, rWebSpanned.axUnread], [0, 0, 1]);
});

test('an incomplete read keeps its findings and says so beside them; with none the run is not called clean', () => {
  const cut = axRead(chrome(form(), { complete: false, truncated: { elements: 40, fields: 0 } }), 'adds a note');
  assert.deepEqual([cut.incomplete, cut.findings.map((f) => f.testId)], ['the reply was cut short', ['title']]);
  const r = report({ ...base, ax: [axRead(chrome(form().slice(0, 1)), 'first screen'), cut] });
  assert.deepEqual(r.lines.slice(1, 3), ['tree --ax first screen, 1 test end: 1 finding; coverage incomplete on "adds a note" (the reply was cut short): more may be unread there', '  ("adds a note" only) ' + UNNAMED.trim()]);
  assert.deepEqual([r.lines.at(-1), r.axUnread], ['verify: 1 problem (1 finding; the tests passed), and the accessibility tree was read incompletely on "adds a note" (the reply was cut short) in 1.0 s', 1]);
  // Found nothing, read incompletely: the closing line says so, though nothing is counted and --strict passes.
  const none = axRead(chrome(form().slice(0, 1), { spanned: true }), 'relaunch'), unsure = report({ ...base, ax: [none], strict: true });
  assert.equal(unsure.lines[1], 'tree --ax relaunch: no findings; coverage incomplete on relaunch (the screen changed during the read): not a clean result there');
  assert.deepEqual([unsure.lines.at(-1), unsure.exit, unsure.problems, unsure.axUnread], ['verify: clean, but the accessibility tree was read incompletely on relaunch (the screen changed during the read) in 1.0 s', 0, 0, 1]);
  // What the reply says it left out: a frame on the web; on iOS the host's reason, as for the native tab bar.
  const leaving = (excluded, source = 'chrome-cdp') => { const r = chrome(form()); r.ax.source = source; r.ax.coverage = { roots: ['document'], complete: false, excluded }; return axRead(r, 'first screen'); };
  assert.equal(leaving([{ frame: 'https://x.test/', reason: 'frame-scoped AX tree; the carrier attaches one page target' }]).incomplete, 'a frame is not read');
  const tabs = leaving([{ root: 'tab-bar', reason: 'the native tab bar is excluded by the view walk; its accessibility projection cannot be verified' }], 'uikit');
  assert.deepEqual([tabs.incomplete, tabs.findings.length], ['the native tab bar is excluded by the view walk', 1]);
  // Shortening a >200-char field alone does not make single-host coverage incomplete (#2970).
  const longNote = axRead(chrome([el(0, 1, 'main', ''), el(1, 3, 'StaticText', 'a'.repeat(199) + '…')], { truncated: { elements: 0, fields: 1 } }), 'first screen');
  assert.equal(longNote.incomplete, undefined);
  assert.deepEqual(longNote.findings, []);
  const cleanLong = report({ ...base, ax: [longNote], strict: true });
  assert.deepEqual([cleanLong.lines[1], cleanLong.exit, cleanLong.lines.at(-1), cleanLong.axUnread], ['tree --ax first screen: no findings', 0, 'verify: clean in 1.0 s', 0]);
  // Dropping excluded frames or ancestors under the byte cap still makes coverage incomplete.
  const droppedMeta = axRead(chrome(form().slice(0, 1), { truncated: { elements: 0, fields: 0, excluded: 1 } }), 'first screen');
  assert.equal(droppedMeta.incomplete, 'the reply was cut short');
});

test('a read UIKit answered without its accessibility runtime is a note with the host\'s fix, and the run is not called clean', () => {
  const reason = "UIKit's accessibility runtime is not loaded (no assistive technology or automation is on), so it derives no labels, frames or field elements; on a simulator: xcrun simctl spawn <udid> defaults write com.apple.Accessibility ApplicationAccessibilityEnabled -bool true, then relaunch";
  const kit = (screen) => { const r = chrome(form()); r.ax.source = 'uikit'; r.ax.coverage = { roots: ['ExactView'], complete: false, excluded: [{ root: 'process', reason }] }; return axRead(r, screen); };
  assert.deepEqual(kit('first screen'), { screen: 'first screen', note: reason });
  const r = report({ ...base, host: 'ios', ax: ['first screen', 'adds a note', 'relaunch'].map(kit), strict: true });
  assert.deepEqual(r.lines.slice(1, 3), ['tree --ax: not read (not counted)', `  could not read first screen, "adds a note", relaunch: ${reason}`]);
  assert.deepEqual([r.exit, r.problems, r.axUnread, r.lines.at(-1)], [0, 0, 3, 'verify: clean, but the accessibility tree was not read on first screen, "adds a note", relaunch (UIKit\'s accessibility runtime is not loaded) in 1.0 s']);
  // Both at once: each said, with its screens.
  const both = report({ ...base, host: 'ios', ax: [kit('first screen'), axRead(chrome(form().slice(0, 1), { spanned: true }), 'relaunch')] });
  assert.deepEqual([both.lines.at(-1), both.axUnread], ['verify: clean, but the accessibility tree was not read on first screen (UIKit\'s accessibility runtime is not loaded) and was read incompletely on relaunch (the screen changed during the read) in 1.0 s', 2]);
  // A run with counted problems says it too: what it counted is not all there is.
  const failing = report({ ...base, host: 'ios', tested: { passed: 0, failed: 1, results: [{ name: 'adds', failures: ['line 2: no view "add"'] }] }, ax: [kit('first screen')] });
  assert.deepEqual([failing.lines.at(-1), failing.exit, failing.axUnread], ['verify: 1 problem (1 failed test), and the accessibility tree was not read on first screen (UIKit\'s accessibility runtime is not loaded) in 1.0 s', 1, 1]);
});

test('a host with no tree, or a read that fails, is a note and never a problem; Windows is not read', async () => {
  const firefox = axRead({ ax: { unavailable: true, reason: 'the Accessibility domain is CDP\'s; the firefox carrier has none' } }, 'first screen');
  const r = report({ ...base, ax: [firefox, axRead(chrome(form().slice(0, 1)), 'relaunch')] });
  assert.deepEqual(r.lines.slice(1, 3), ['tree --ax relaunch: no findings', '  could not read first screen: unavailable: the Accessibility domain is CDP\'s; the firefox carrier has none']);
  assert.deepEqual([r.lines.at(-1), r.axUnread], ['verify: clean, but the accessibility tree was not read on first screen (unavailable: the Accessibility domain is CDP\'s) in 1.0 s', 1]);
  assert.deepEqual(report({ ...base, ax: [firefox] }).lines.slice(1, 3), ['tree --ax: not read (not counted)', '  could not read first screen: unavailable: the Accessibility domain is CDP\'s; the firefox carrier has none']);
  const failing = { host: 'ios', tree: async () => { throw new Error('tree --ax: the reply cannot be bounded to 262144 bytes\nstack'); } };
  assert.deepEqual(await axHere(failing, 'relaunch'), { screen: 'relaunch', note: 'tree --ax: the reply cannot be bounded to 262144 bytes' });
  assert.equal(await axHere({ host: 'windows', tree: () => assert.fail('read') }, 'first screen'), null);
  // On Windows the report's own note says the tree is not read, the closing line is the plain one and `axUnread` is absent.
  const win = report({ ...base, host: 'windows' });
  assert.deepEqual([win.lines.at(-1), win.axUnread], ['verify: clean in 1.0 s', undefined]);
  // A read asks for the whole screen, at tree --ax's largest limit.
  let asked;
  await axHere({ host: 'web', tree: async (target, options) => { asked = [target, options]; return chrome(form()); } }, 'first screen');
  assert.deepEqual(asked, [undefined, { ax: true, limit: 2000 }]);
});

// Recorded on a Pixel 10 Pro XL (Android 16, API 36, TalkBack off) by `agent.mjs android --reader --json "tree --ax"`.
// Pre-4ab4a9b02 captures carried `spanned: true` (missing top-level `generation`); `pixelReply` adds `generation: 1`
// and clears `spanned` for the post-4ab4a9b02 reader shape unless `spanned: true` is asked for.
const PIXEL_FIRST_RAW = {
  epoch: 1, incarnation: 1, clock: 0,
  ax: {
    source: 'android', platform: 'Android 16 (API 36)', order: 'tree', observes: ['checked', 'disabled', 'expanded'],
    coverage: { roots: ['window'], complete: true, visited: 5 },
    modal: { present: false },
    elements: [
      { i: 0, parent: null, id: 3, via: 'self', role: 'heading', name: 'Probe 3307 (count=0, choice=none)', states: {}, interactive: false, frame: { x: 24.21, y: 80, w: 395.08, h: 24.21, source: 'accessibility' }, native: { class: 'android.widget.TextView', heading: true, actions: [] }, testId: 'heading' },
      { i: 1, parent: null, id: 5, via: 'self', role: 'button', name: '', states: {}, interactive: true, frame: { x: 24.21, y: 120.21, w: 48, h: 48, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'unnamed-btn' },
      { i: 2, parent: null, id: 7, via: 'self', role: 'button', name: 'Close', states: {}, interactive: true, frame: { x: 84.1, y: 120.21, w: 48, h: 48, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'named-btn' },
      { i: 3, parent: null, id: 9, via: 'self', role: 'button', name: 'Open alertdialog', states: {}, interactive: true, frame: { x: 24.21, y: 184.21, w: 395.08, h: 42.67, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'open-alert' },
      { i: 4, parent: null, id: 11, via: 'self', role: 'button', name: 'Open painted dialog', states: {}, interactive: true, frame: { x: 24.21, y: 242.87, w: 395.08, h: 43.08, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'open-dialog' },
    ],
    intent: {
      1: {}, 2: { parent: 1 }, 3: { testId: 'heading', parent: 2 }, 4: { parent: 2 },
      5: { handlers: ['press'], testId: 'unnamed-btn', parent: 4 }, 7: { handlers: ['press'], testId: 'named-btn', parent: 4 },
      9: { handlers: ['press'], testId: 'open-alert', parent: 2 }, 11: { handlers: ['press'], testId: 'open-dialog', parent: 2 },
    },
    findings: [{ kind: 'unnamed', i: 1, id: 5, testId: 'unnamed-btn', detail: 'button' }],
  },
  spanned: true,
};

const PIXEL_SURFACE_RAW = {
  epoch: 1, incarnation: 1, clock: 0,
  ax: {
    source: 'android', platform: 'Android 16 (API 36)', order: 'tree', observes: ['checked', 'disabled', 'expanded'],
    coverage: { roots: ['surface window'], complete: true, visited: 4 },
    modal: { present: true, by: 'window' },
    elements: [
      { i: 0, parent: null, id: 13, via: 'self', role: 'group', name: '', states: {}, interactive: false, frame: { x: 23.79, y: 445.95, w: 395.08, h: 136.21, source: 'accessibility' }, native: { class: 'android.view.ViewGroup', actions: [] }, testId: 'confirm-dialog' },
      { i: 1, parent: 0, id: null, via: 'none', role: 'heading', name: 'Delete draft?', states: {}, interactive: false, frame: { x: 48, y: 470.15, w: 134.56, h: 32, source: 'accessibility' }, native: { class: 'android.widget.TextView', heading: true, actions: [] } },
      { i: 2, parent: 0, id: 16, via: 'self', role: 'button', name: 'Cancel', states: {}, interactive: true, frame: { x: 254.77, y: 518.15, w: 68.1, h: 40.21, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'confirm-cancel' },
      { i: 3, parent: 0, id: 18, via: 'self', role: 'button', name: 'Delete', states: {}, interactive: true, frame: { x: 331.08, y: 518.15, w: 64, h: 40.21, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'confirm-ok' },
    ],
    intent: {
      1: {}, 2: { parent: 1 }, 13: { dialog: true, testId: 'confirm-dialog', parent: 2 }, 15: { parent: 13 },
      16: { testId: 'confirm-cancel', parent: 15 }, 18: { handlers: ['press'], testId: 'confirm-ok', parent: 15 },
    },
    findings: [],
  },
  spanned: true,
};

const PIXEL_PAINTED_DIALOG_RAW = {
  epoch: 1, incarnation: 1, clock: 0,
  ax: {
    source: 'android', platform: 'Android 16 (API 36)', order: 'tree', observes: ['checked', 'disabled', 'expanded'],
    coverage: { roots: ['window'], complete: true, visited: 3 },
    modal: { present: false },
    elements: [
      { i: 0, parent: null, id: 20, via: 'self', role: 'group', name: '', states: {}, interactive: false, frame: { x: 57.44, y: 436.51, w: 328.21, h: 112.82, source: 'accessibility' }, native: { class: 'android.view.ViewGroup', actions: [] }, testId: 'painted-dialog' },
      { i: 1, parent: 0, id: 22, via: 'self', role: 'StaticText', name: 'Painted modal', states: {}, interactive: false, frame: { x: 77.54, y: 456.62, w: 288, h: 21.74, source: 'accessibility' }, native: { class: 'android.widget.TextView', actions: [] }, testId: 'painted-title' },
      { i: 2, parent: 0, id: 23, via: 'self', role: 'button', name: 'Done', states: {}, interactive: true, frame: { x: 77.54, y: 490.67, w: 288, h: 38.97, source: 'accessibility' }, native: { class: 'android.widget.Button', actions: ['click'] }, testId: 'painted-close' },
    ],
    intent: {
      1: {}, 2: { parent: 1 }, 20: { dialog: true, testId: 'painted-dialog', parent: 2 }, 21: { parent: 20 },
      22: { testId: 'painted-title', parent: 21 }, 23: { handlers: ['press'], testId: 'painted-close', parent: 21 },
    },
    findings: [],
  },
  spanned: true,
};

const PIXEL_FIRST_PLAIN = {
  generation: 1, epoch: 1, incarnation: 1, clock: 0,
  nodes: [
    { id: 1, parent: null, props: {}, children: [2] },
    { id: 2, parent: 1, props: {}, children: [3, 4, 9, 11] },
    { id: 3, parent: 2, props: { testId: 'heading' }, children: [] },
    { id: 4, parent: 2, props: {}, children: [5, 7] },
    { id: 5, parent: 4, props: { testId: 'unnamed-btn' }, handlers: ['press'], children: [] },
    { id: 7, parent: 4, props: { testId: 'named-btn' }, handlers: ['press'], children: [] },
    { id: 9, parent: 2, props: { testId: 'open-alert' }, handlers: ['press'], children: [] },
    { id: 11, parent: 2, props: { testId: 'open-dialog' }, handlers: ['press'], children: [] },
  ],
};

const PIXEL_DIALOG_PLAIN = {
  generation: 1, epoch: 1, incarnation: 1, clock: 0,
  nodes: [
    { id: 1, parent: null, props: {}, children: [2] },
    { id: 2, parent: 1, props: {}, children: [4, 20] },
    { id: 4, parent: 2, props: {}, children: [7] },
    { id: 7, parent: 4, props: { testId: 'named-btn' }, handlers: ['press'], children: [] },
    { id: 20, parent: 2, props: { semanticTag: 'dialog', testId: 'painted-dialog' }, children: [21] },
    { id: 21, parent: 20, props: {}, children: [22, 23] },
    { id: 22, parent: 21, props: { testId: 'painted-title' }, children: [] },
    { id: 23, parent: 21, props: { testId: 'painted-close' }, handlers: ['press'], children: [] },
  ],
};

const pixelReply = (raw, { spanned = false, mutate } = {}) => {
  const copy = structuredClone(raw);
  copy.generation = 1;
  if (!spanned) delete copy.spanned;
  if (mutate) {
    mutate(copy);
    copy.ax.findings = axFindings(copy);
  }
  return copy;
};

const rawPixel = (raw, mutate) => {
  const reply = pixelReply(raw, mutate ? { mutate } : {});
  for (const e of reply.ax.elements) delete e.testId;
  delete reply.ax.intent;
  delete reply.ax.findings;
  return reply;
};

/** Android session whose `tree(..., { ax: true })` runs the real `axTree` -> `readAx` -> `axFinish` pipeline. */
const androidDriverSession = (raw, { plainTree = PIXEL_FIRST_PLAIN, surface = null, sheet = null, bars = { sheet }, hatches, stateError = null, stateGen = 1, tagsGen = 1, mutate } = {}) => {
  const stamp = { generation: 1, epoch: 1, incarnation: 1, clock: 0 };
  const driver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp, generation: tagsGen };
      if (req.op === 'state') {
        if (stateError) throw new Error(stateError);
        return { ...stamp, generation: stateGen, surface, bars, ...(hatches !== undefined ? { hatches } : {}) };
      }
      if (req.ax) return rawPixel(raw, mutate);
      return structuredClone(plainTree);
    },
  };
  return { host: 'android', tree: (target, options) => axTree(driver, target, options) };
};

const ANDROID_UNNAMED = '  unnamed  unnamed-btn: a button with no name: a screen reader says only its role; give it aria-label="…", or aria-labelledby="<id>" of the text that labels it';

test('Android axHere reads recorded Pixel 10 Pro XL replies, counts findings, honours verify.accept and --strict, and emits no not-on-Android notice', async () => {
  let asked;
  const session = (reply) => ({ host: 'android', tree: async (target, options) => { asked = [target, options]; return reply; } });
  const read = await axHere(session(pixelReply(PIXEL_FIRST_RAW)), 'first screen');
  assert.deepEqual(asked, [undefined, { ax: true, limit: 2000 }]);
  assert.equal(read.source, 'android');
  assert.equal(read.incomplete, undefined);
  assert.deepEqual(read.findings.map((f) => [f.kind, f.testId, f.node, f.line]), [['unnamed', 'unnamed-btn', 'unnamed-btn', ANDROID_UNNAMED]]);

  const strict = report({ ...base, host: 'android', ax: [read], strict: true });
  assert.equal(strict.lines[1], 'tree --ax first screen: 1 finding');
  assert.equal(strict.lines[2], ANDROID_UNNAMED);
  assert.ok(!strict.lines.some((l) => l.includes('not on Android yet:')), strict.lines.join('\n'));
  assert.deepEqual([strict.exit, strict.problems, strict.axUnread, strict.lines.at(-1)], [1, 1, 0, 'verify: 1 problem (1 finding; the tests passed) in 1.0 s']);

  // Naming the button makes the read clean; an in-page painted modal dialog walked on `window` with its modal node
  // joined (`state.surface`) is also clean when nothing outside the modal is exposed.
  const named = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { mutate: (r) => { r.ax.elements[1].name = 'Add'; } }), 'first screen');
  const paintedState = { kind: 'dialog', modal: true, node: 20 };
  const painted = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: PIXEL_DIALOG_PLAIN, surface: paintedState }), 'opens painted dialog');
  const clean = report({ ...base, host: 'android', ax: [named, painted], strict: true });
  assert.equal(clean.lines[1], 'tree --ax first screen, 1 test end: no findings');
  assert.deepEqual([clean.exit, clean.problems, clean.axUnread, clean.lines.at(-1)], [0, 0, 0, 'verify: clean in 1.0 s']);

  // A leaked background sibling beside an open Android painted modal is flagged `outside-modal` and fails `--strict`.
  const addSibling = (r) => {
    const sibling = structuredClone(PIXEL_FIRST_RAW.ax.elements[2]);
    sibling.i = 3;
    sibling.parent = null;
    r.ax.elements.push(sibling);
    r.ax.coverage.visited = 4;
  };
  const leaked = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: PIXEL_DIALOG_PLAIN, surface: paintedState, mutate: addSibling }), 'opens painted dialog');
  assert.equal(leaked.incomplete, undefined);
  assert.deepEqual(leaked.findings.map((f) => [f.kind, f.testId, f.basis]), [['outside-modal', 'named-btn', 'platform']]);
  const rLeaked = report({ ...base, host: 'android', ax: [leaked], strict: true });
  assert.deepEqual([rLeaked.exit, rLeaked.problems, rLeaked.axUnread], [1, 1, 0]);
  assert.ok(rLeaked.lines[2].includes('outside-modal named-btn: button "Close" is reachable while a modal is open (platform)'), rLeaked.lines.join('\n'));
  // A non-modal painted popover does not flag siblings as outside-modal.
  const nonModal = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: PIXEL_DIALOG_PLAIN, surface: { kind: 'popover', modal: false, node: 20 }, mutate: addSibling }), 'opens popover');
  assert.deepEqual([nonModal.findings, nonModal.incomplete], [[], undefined]);

  // A modeless popover with `aria-modal=true` (`state.surface.modal === false`, reader `modal.present === false`)
  // preserves observed platform modality (never fails `--strict` on its live sibling) and reports uncertainty.
  const ariaPlain = structuredClone(PIXEL_DIALOG_PLAIN);
  ariaPlain.nodes[4].props = { accessibilityRole: 'dialog', accessibilityModal: true, testId: 'painted-dialog' };
  const popoverAria = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: ariaPlain, surface: { kind: 'popover', modal: false, node: 20 }, mutate: addSibling }), 'opens aria popover');
  assert.deepEqual([popoverAria.findings, popoverAria.incomplete], [[], 'aria-modal is declared without platform modality, so outside-modal cannot be judged']);
  const rPopoverAria = report({ ...base, host: 'android', ax: [popoverAria], strict: true });
  assert.deepEqual([rPopoverAria.exit, rPopoverAria.problems, rPopoverAria.axUnread], [0, 0, 1]);
  // A bare `role="dialog" aria-modal=true` overlay (no `state.surface`, no platform modality) also reports uncertainty.
  const ariaOnly = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: ariaPlain, mutate: addSibling }), 'opens aria modal');
  assert.deepEqual([ariaOnly.findings, ariaOnly.incomplete], [[], 'aria-modal is declared without platform modality, so outside-modal cannot be judged']);
  assert.deepEqual([report({ ...base, host: 'android', ax: [ariaOnly], strict: true }).exit, report({ ...base, host: 'android', ax: [ariaOnly], strict: true }).axUnread], [0, 1]);

  // The presenter's top sheet (`state.bars.sheet`, a `navigationPresentation="modal"` route) with no `state.surface`:
  // clean when only sheet elements are exposed; flags leaked covered-route buttons as `outside-modal`; incomplete if unjoined.
  const sheetPlain = {
    generation: 1, epoch: 1, incarnation: 1, clock: 0,
    nodes: [
      { id: 1, parent: null, props: { navigationBack: 'back', navigationKey: 'sheet' }, children: [2, 10] },
      { id: 2, parent: 1, props: { navigationKey: 'home', testId: 'home' }, inactive: true, children: [7] },
      { id: 7, parent: 2, props: { testId: 'home-btn' }, inactive: true, handlers: ['press'], children: [] },
      { id: 10, parent: 1, props: { navigationKey: 'sheet', navigationPresentation: 'modal', testId: 'route-sheet' }, children: [22, 23] },
      { id: 22, parent: 10, props: { testId: 'sheet-title' }, children: [] },
      { id: 23, parent: 10, props: { testId: 'sheet-close' }, handlers: ['press'], children: [] },
    ],
  };
  const sheetOnlyEls = (r) => {
    r.ax.elements = PIXEL_PAINTED_DIALOG_RAW.ax.elements.slice(1).map((e, i) => ({ ...structuredClone(e), i, parent: null }));
    r.ax.coverage.visited = r.ax.elements.length;
  };
  const cleanSheet = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, { plainTree: sheetPlain, sheet: 10, mutate: sheetOnlyEls }), 'opens sheet');
  assert.deepEqual([cleanSheet.findings, cleanSheet.incomplete], [[], undefined]);
  assert.equal(report({ ...base, host: 'android', ax: [cleanSheet], strict: true }).axUnread, 0);
  const leakedSheet = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: sheetPlain, sheet: 10,
    mutate: (r) => { sheetOnlyEls(r); addSibling(r); r.ax.elements.at(-1).i = 2; r.ax.coverage.visited = 3; },
  }), 'opens sheet');
  assert.equal(leakedSheet.incomplete, undefined);
  assert.deepEqual(leakedSheet.findings.map((f) => [f.kind, f.testId, f.basis]), [['outside-modal', 'home-btn', 'sheet']]);
  assert.equal(report({ ...base, host: 'android', ax: [leakedSheet], strict: true }).exit, 1);
  const unjoinedSheet = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: sheetPlain, sheet: 10,
    mutate: (r) => { r.ax.elements = []; r.ax.coverage.visited = 0; },
  }), 'opens sheet');
  assert.deepEqual([unjoinedSheet.findings, unjoinedSheet.incomplete], [[], 'the open modal could not be joined, so outside-modal cannot be judged']);
  assert.equal(report({ ...base, host: 'android', ax: [unjoinedSheet], strict: true }).axUnread, 1);

  // Root-level non-modal painted popover open over an active Android sheet is above the sheet, not outside-modal;
  // a leaked covered-route control is still flagged `outside-modal` (`basis: 'sheet'`).
  const sheetWithPopoverPlain = structuredClone(sheetPlain);
  sheetWithPopoverPlain.nodes[0].children.push(30);
  sheetWithPopoverPlain.nodes.push(
    { id: 30, parent: 1, props: { popover: 'auto', testId: 'root-popover' }, children: [31] },
    { id: 31, parent: 30, props: { testId: 'popover-action' }, handlers: ['press'], children: [] },
  );
  const popoverOverSheetEls = (r) => {
    sheetOnlyEls(r);
    r.ax.elements.push({ ...structuredClone(PIXEL_FIRST_RAW.ax.elements[2]), i: 2, parent: null, id: 31, name: 'Share' });
    r.ax.coverage.visited = 3;
  };
  const popoverOverSheet = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: sheetWithPopoverPlain, sheet: 10, surface: { kind: 'popover', modal: false, node: 30 }, mutate: popoverOverSheetEls,
  }), 'popover over sheet');
  assert.deepEqual([popoverOverSheet.findings, popoverOverSheet.incomplete], [[], undefined]);
  assert.deepEqual([report({ ...base, host: 'android', ax: [popoverOverSheet], strict: true }).exit, report({ ...base, host: 'android', ax: [popoverOverSheet], strict: true }).axUnread], [0, 0]);
  const popoverOverSheetLeak = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: sheetWithPopoverPlain, sheet: 10, surface: { kind: 'popover', modal: false, node: 30 },
    mutate: (r) => { popoverOverSheetEls(r); addSibling(r); r.ax.elements.at(-1).i = 3; r.ax.coverage.visited = 4; },
  }), 'popover over sheet');
  assert.deepEqual(popoverOverSheetLeak.findings.map((f) => [f.kind, f.testId, f.basis]), [['outside-modal', 'home-btn', 'sheet']]);
  assert.equal(report({ ...base, host: 'android', ax: [popoverOverSheetLeak], strict: true }).exit, 1);

  // Two `popover="manual"` panels above the sheet: each `state.surface.open` names is presented above it, so both are
  // clean; once the presenter reports one closed, a control the reader still exposes from it is outside the modal.
  const twoPopSheetPlain = structuredClone(sheetWithPopoverPlain);
  twoPopSheetPlain.nodes[0].children.push(32);
  twoPopSheetPlain.nodes.push(
    { id: 32, parent: 1, props: { popover: 'manual', testId: 'pop-second' }, children: [33] },
    { id: 33, parent: 32, props: { testId: 'second-action' }, handlers: ['press'], children: [] },
  );
  twoPopSheetPlain.nodes.find((n) => n.id === 30).props.popover = 'manual';
  const twoPopOverSheetEls = (r) => {
    popoverOverSheetEls(r);
    r.ax.elements.push({ ...structuredClone(PIXEL_FIRST_RAW.ax.elements[2]), i: 3, parent: null, id: 33, name: 'Pin' });
    r.ax.coverage.visited = 4;
  };
  const popEntry = (node, serial) => ({ kind: 'popover', modal: false, node, serial });
  const bothOpen = { kind: 'popover', modal: false, node: 32, open: [popEntry(30, 1), popEntry(32, 2)] };
  const twoPopOverSheet = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: twoPopSheetPlain, sheet: 10, surface: bothOpen, mutate: twoPopOverSheetEls,
  }), 'two manual popovers over sheet');
  assert.deepEqual([twoPopOverSheet.findings, twoPopOverSheet.incomplete], [[], undefined]);
  const oneClosed = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: twoPopSheetPlain, sheet: 10, surface: { ...bothOpen, open: [popEntry(32, 2)] }, mutate: twoPopOverSheetEls,
  }), 'one manual popover closed over sheet');
  assert.deepEqual([oneClosed.findings.map((f) => [f.kind, f.testId, f.basis]), oneClosed.incomplete], [[['outside-modal', 'popover-action', 'sheet']], undefined]);
  assert.equal(report({ ...base, host: 'android', ax: [oneClosed], strict: true }).exit, 1);

  // Sheet state the presenter did not report leaves outside-modal unjudged: findings stay, coverage is incomplete.
  const noSheetState = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: sheetPlain, bars: { unavailable: true },
    mutate: (r) => { sheetOnlyEls(r); addSibling(r); r.ax.elements.at(-1).i = 2; r.ax.coverage.visited = 3; },
  }), 'opens sheet');
  assert.deepEqual([noSheetState.findings, noSheetState.incomplete], [[], 'sheet state could not be read, so outside-modal cannot be judged']);
  assert.deepEqual([report({ ...base, host: 'android', ax: [noSheetState], strict: true }).exit, report({ ...base, host: 'android', ax: [noSheetState], strict: true }).axUnread], [0, 1]);

  // If the open painted modal's container emits no AX element (only its child does), coverage is incomplete as unjoined modal.
  const unjoinedModal = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: PIXEL_DIALOG_PLAIN,
    surface: { kind: 'dialog', modal: true, node: 20 },
    mutate: (r) => {
      r.ax.elements = r.ax.elements.slice(1).map((e, i) => ({ ...e, i, parent: null }));
      r.ax.coverage.visited = r.ax.elements.length;
    },
  }), 'opens painted dialog');
  assert.deepEqual([unjoinedModal.findings, unjoinedModal.incomplete], [[], 'the open modal could not be joined, so outside-modal cannot be judged']);
  const rUnjoinedModal = report({ ...base, host: 'android', ax: [unjoinedModal], strict: true });
  assert.deepEqual([rUnjoinedModal.exit, rUnjoinedModal.problems, rUnjoinedModal.axUnread], [0, 0, 1]);
  assert.equal(rUnjoinedModal.lines[1], 'tree --ax 1 test end: no findings; coverage incomplete on "opens painted dialog" (the open modal could not be joined, so outside-modal cannot be judged): not a clean result there');

  // app.json `verify.accept` takes an Android ax finding by kind and testId, just like on web and iOS.
  const entry = { finding: 'unnamed', node: 'unnamed-btn', why: 'probe fixture' };
  const accepted = await axHere(session(pixelReply(PIXEL_FIRST_RAW)), 'first screen', [entry]);
  assert.deepEqual(accepted.findings, []);
  const ok = report({ ...base, host: 'android', ax: [accepted], accept: [entry], strict: true });
  assert.equal(ok.lines[1], 'tree --ax first screen: no findings');
  assert.equal(ok.lines[2], 'accepted (app.json verify.accept, not counted): 1 finding');
  assert.equal(ok.lines[3], '  unnamed  unnamed-btn: a button with no name; accepted: probe fixture');
  assert.deepEqual([ok.exit, ok.problems, ok.axUnread, ok.lines.at(-1)], [0, 0, 0, 'verify: clean in 1.0 s']);
});

test('Android incomplete reads and open surface windows keep findings and never say clean', async () => {
  const session = (reply) => ({ host: 'android', tree: async () => reply });
  // Spanned reply (exact pre-4ab4a9b02 capture): findings are kept and coverage is reported incomplete.
  const spanned = await axHere(session(structuredClone(PIXEL_FIRST_RAW)), 'first screen');
  assert.deepEqual([spanned.incomplete, spanned.findings.map((f) => f.testId)], ['the screen changed during the read', ['unnamed-btn']]);
  const rSpanned = report({ ...base, host: 'android', ax: [spanned] });
  assert.equal(rSpanned.lines[1], 'tree --ax first screen: 1 finding; coverage incomplete on first screen (the screen changed during the read): more may be unread there');
  assert.deepEqual([rSpanned.axUnread, rSpanned.lines.at(-1)], [1, 'verify: 1 problem (1 finding; the tests passed), and the accessibility tree was read incompletely on first screen (the screen changed during the read) in 1.0 s']);

  // Cut reply with no findings: never a clean result.
  const cut = await axHere(session(pixelReply(PIXEL_FIRST_RAW, {
    mutate: (r) => { r.ax.elements[1].name = 'Add'; r.ax.coverage.complete = false; r.ax.truncated = { elements: 3, fields: 0 }; },
  })), 'relaunch');
  assert.deepEqual([cut.incomplete, cut.findings], ['the reply was cut short', []]);
  const rCut = report({ ...base, host: 'android', ax: [cut], strict: true });
  assert.equal(rCut.lines[1], 'tree --ax relaunch: no findings; coverage incomplete on relaunch (the reply was cut short): not a clean result there');
  assert.deepEqual([rCut.exit, rCut.problems, rCut.axUnread, rCut.lines.at(-1)], [0, 0, 1, 'verify: clean, but the accessibility tree was read incompletely on relaunch (the reply was cut short) in 1.0 s']);

  // Failed view join (`id: null, via: "none"` on an authored control): axFindings skips it, so coverage is incomplete
  // and verify never calls it clean; joined elements' findings are still preserved alongside the note.
  const unjoinedOnly = await axHere(session(pixelReply(PIXEL_FIRST_RAW, {
    mutate: (r) => { r.ax.elements[1].id = null; r.ax.elements[1].via = 'none'; delete r.ax.elements[1].testId; },
  })), 'first screen');
  assert.deepEqual([unjoinedOnly.incomplete, unjoinedOnly.findings], ['some elements could not be joined to views', []]);
  const rUnjoinedOnly = report({ ...base, host: 'android', ax: [unjoinedOnly], strict: true });
  assert.equal(rUnjoinedOnly.lines[1], 'tree --ax first screen: no findings; coverage incomplete on first screen (some elements could not be joined to views): not a clean result there');
  assert.deepEqual([rUnjoinedOnly.exit, rUnjoinedOnly.problems, rUnjoinedOnly.axUnread, rUnjoinedOnly.lines.at(-1)], [0, 0, 1, 'verify: clean, but the accessibility tree was read incompletely on first screen (some elements could not be joined to views) in 1.0 s']);

  const unjoinedWithFinding = await axHere(session(pixelReply(PIXEL_FIRST_RAW, {
    mutate: (r) => { r.ax.elements[2].id = null; r.ax.elements[2].via = 'none'; delete r.ax.elements[2].testId; },
  })), 'first screen');
  assert.deepEqual([unjoinedWithFinding.incomplete, unjoinedWithFinding.findings.map((f) => f.testId)], ['some elements could not be joined to views', ['unnamed-btn']]);
  const rUnjoinedWithFinding = report({ ...base, host: 'android', ax: [unjoinedWithFinding], strict: true });
  assert.equal(rUnjoinedWithFinding.lines[1], 'tree --ax first screen: 1 finding; coverage incomplete on first screen (some elements could not be joined to views): more may be unread there');
  assert.deepEqual([rUnjoinedWithFinding.exit, rUnjoinedWithFinding.problems, rUnjoinedWithFinding.axUnread], [1, 1, 1]);

  // Named Android button whose view ID (`id: 7, via: "self"`) is missing from the plain tree was never joined to
  // `ax.intent` (so hidden ancestry was never checked): never clean, and joined findings still survive.
  const plainWithout7 = { ...PIXEL_FIRST_PLAIN, nodes: PIXEL_FIRST_PLAIN.nodes.filter((n) => n.id !== 7) };
  const missingIntentClean = await axHere(androidDriverSession(PIXEL_FIRST_RAW, {
    plainTree: plainWithout7,
    mutate: (r) => { r.ax.elements[1].name = 'Add'; },
  }), 'first screen');
  assert.deepEqual([missingIntentClean.incomplete, missingIntentClean.findings], ['some elements could not be joined to views', []]);
  assert.equal(report({ ...base, host: 'android', ax: [missingIntentClean], strict: true }).axUnread, 1);

  // When `op: 'state'` fails after reading the Android AX tree, keep findings (e.g. unnamed-btn) so `--strict`
  // still fails, and report modal coverage incomplete.
  const stateFailed = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { stateError: 'state failed' }), 'first screen');
  assert.equal(stateFailed.note, undefined);
  assert.deepEqual(stateFailed.findings.map((f) => f.testId), ['unnamed-btn']);
  assert.equal(stateFailed.incomplete, 'modal state could not be read, so outside-modal cannot be judged');
  const rStateFailed = report({ ...base, host: 'android', ax: [stateFailed], strict: true });
  assert.deepEqual([rStateFailed.exit, rStateFailed.problems, rStateFailed.axUnread], [1, 1, 1]);
  assert.equal(rStateFailed.lines[1], 'tree --ax first screen: 1 finding; coverage incomplete on first screen (modal state could not be read, so outside-modal cannot be judged): more may be unread there');

  // Reader synthetic chrome (`Navigate up` ImageButton and root ScrollView) with `id: null, via: "none"` stays clean.
  const withChrome = await axHere(session(pixelReply(PIXEL_FIRST_RAW, {
    mutate: (r) => {
      r.ax.elements[1].name = 'Add';
      r.ax.elements.unshift(
        { i: 0, parent: null, id: null, via: 'none', role: 'button', name: 'Navigate up', states: {}, interactive: true, native: { class: 'android.widget.ImageButton', actions: ['click'] } },
        { i: 1, parent: null, id: null, via: 'none', role: 'group', name: '', states: {}, interactive: true, native: { class: 'android.widget.ScrollView', actions: ['scrollForward'] } },
      );
      r.ax.elements.forEach((e, idx) => { e.i = idx; if (idx >= 2) e.parent = 1; });
    },
  })), 'detail screen');
  assert.deepEqual([withChrome.incomplete, withChrome.findings], [undefined, []]);

  // Open Android surface window (alertdialog / menu / select): walks only the front surface window, so outside-modal
  // cannot be judged clean even when `coverage.complete` is true and `spanned` is absent.
  const surface = await axHere(session(pixelReply(PIXEL_SURFACE_RAW)), 'opens alert');
  assert.deepEqual([surface.source, surface.findings, surface.incomplete], ['android', [], 'only the front surface window is read, so outside-modal cannot be judged']);
  const rSurface = report({ ...base, host: 'android', ax: [surface], strict: true });
  assert.equal(rSurface.lines[1], 'tree --ax 1 test end: no findings; coverage incomplete on "opens alert" (only the front surface window is read, so outside-modal cannot be judged): not a clean result there');
  assert.deepEqual([rSurface.exit, rSurface.problems, rSurface.axUnread, rSurface.lines.at(-1)], [0, 0, 1, 'verify: clean, but the accessibility tree was read incompletely on "opens alert" (only the front surface window is read, so outside-modal cannot be judged) in 1.0 s']);

  // A finding inside an open surface window is still reported alongside the incompleteness note.
  const surfaceUnnamed = await axHere(session(pixelReply(PIXEL_SURFACE_RAW, { mutate: (r) => { r.ax.elements[3].name = ''; } })), 'opens menu');
  assert.deepEqual([surfaceUnnamed.findings.map((f) => f.testId), surfaceUnnamed.incomplete], [['confirm-ok'], 'only the front surface window is read, so outside-modal cannot be judged']);
  const rSurfaceUnnamed = report({ ...base, host: 'android', ax: [surfaceUnnamed], strict: true });
  assert.equal(rSurfaceUnnamed.lines[1], 'tree --ax 1 test end: 1 finding; coverage incomplete on "opens menu" (only the front surface window is read, so outside-modal cannot be judged): more may be unread there');
  assert.deepEqual([rSurfaceUnnamed.exit, rSurfaceUnnamed.problems, rSurfaceUnnamed.axUnread], [1, 1, 1]);

  // Reader-reported omitted hosted views (`WebView`, `NativeView`, `Hatch` from `ExactActivity.ax`) mark coverage
  // incomplete, while an `iframe`, `NativeView`, or non-hosting `hatch` kept in the plain tree under `display: none`
  // (not omitted by the reader) never invalidates a clean screen.
  const withHiddenHosted = structuredClone(PIXEL_FIRST_PLAIN);
  withHiddenHosted.nodes[1].children.push(30, 31, 32);
  withHiddenHosted.nodes.push(
    { id: 30, parent: 2, type: 'WebView', props: { src: 'https://embed.test/form', testId: 'guest' }, children: [] },
    { id: 31, parent: 2, type: 'NativeView', props: { nativeViewModuleName: 'map-view', testId: 'map' }, children: [] },
    { id: 32, parent: 2, type: 'View', props: { hatch: 'avatar', testId: 'avatar-host' }, children: [] },
  );
  const displayNoneRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { plainTree: withHiddenHosted, mutate: (r) => { r.ax.elements[1].name = 'Add'; } }), 'first screen');
  assert.deepEqual([displayNoneRead.findings, displayNoneRead.incomplete], [[], undefined]);
  const omitHosted = (entry) => (r) => {
    r.ax.elements[1].name = 'Add';
    r.ax.coverage = { ...r.ax.coverage, complete: false, excluded: [entry] };
  };
  const iframeRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { plainTree: withHiddenHosted, mutate: omitHosted({ frame: 'https://embed.test/form', reason: 'hosted WebView is not read by tree --ax' }) }), 'first screen');
  assert.deepEqual([iframeRead.findings, iframeRead.incomplete], [[], 'a frame is not read']);
  const rIframe = report({ ...base, host: 'android', ax: [iframeRead], strict: true });
  assert.deepEqual([rIframe.exit, rIframe.axUnread], [0, 1]);
  assert.ok(rIframe.lines.at(-1).includes('a frame is not read'), rIframe.lines.at(-1));
  const nativeRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { plainTree: withHiddenHosted, mutate: omitHosted({ root: 'native-view:map-view', reason: 'hosted native view is not read by tree --ax' }) }), 'first screen');
  assert.deepEqual([nativeRead.findings, nativeRead.incomplete], [[], 'hosted native view is not read by tree --ax']);
  assert.equal(report({ ...base, host: 'android', ax: [nativeRead], strict: true }).axUnread, 1);
  const hatchRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { plainTree: withHiddenHosted, mutate: omitHosted({ root: 'hatch:avatar', reason: 'hosted hatch view is not read by tree --ax' }) }), 'first screen');
  assert.deepEqual([hatchRead.findings, hatchRead.incomplete], [[], 'hosted hatch view is not read by tree --ax']);
  assert.equal(report({ ...base, host: 'android', ax: [hatchRead], strict: true }).axUnread, 1);

  // A reader-omitted Android NativeView named `"process"` never triggers UIKit's missing-runtime check or drops findings.
  const processNativeRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, {
    plainTree: withHiddenHosted,
    mutate: (r) => { r.ax.coverage = { ...r.ax.coverage, complete: false, excluded: [{ root: 'native-view:process', reason: 'hosted native view is not read by tree --ax' }] }; },
  }), 'first screen');
  assert.equal(processNativeRead.note, undefined);
  assert.deepEqual(processNativeRead.findings.map((f) => f.testId), ['unnamed-btn']);
  assert.equal(processNativeRead.incomplete, 'hosted native view is not read by tree --ax');
  const rProcessNative = report({ ...base, host: 'android', ax: [processNativeRead], strict: true });
  assert.deepEqual([rProcessNative.exit, rProcessNative.problems, rProcessNative.axUnread], [1, 1, 1]);
  // Even a raw non-UIKit reply carrying `root: 'process'` keeps its findings instead of taking UIKit's runtime note path.
  const rawProcess = pixelReply(PIXEL_FIRST_RAW, { mutate: (r) => { r.ax.coverage = { roots: ['window'], complete: false, visited: 5, excluded: [{ root: 'process', reason: 'custom view' }] }; } });
  const rawProcessRead = axRead(rawProcess, 'first screen');
  assert.equal(rawProcessRead.note, undefined);
  assert.deepEqual([rawProcessRead.findings.map((f) => f.testId), rawProcessRead.incomplete], [['unnamed-btn'], 'custom view']);

  // Matching plain tree, AX reply, and `state.surface` (all gen 1) when ONLY the closing `tags` drifts to gen 2:
  // retain the matching surface and still report `outside-modal` alongside `spanned` (`the screen changed during the read`).
  const addDialogSibling = (r) => {
    const sibling = structuredClone(PIXEL_FIRST_RAW.ax.elements[2]);
    sibling.i = 3;
    sibling.parent = null;
    r.ax.elements.push(sibling);
    r.ax.coverage.visited = 4;
  };
  const tagsOnlyDrift = await axHere(
    androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
      plainTree: PIXEL_DIALOG_PLAIN,
      surface: { kind: 'dialog', modal: true, node: 20 },
      stateGen: 1,
      tagsGen: 2,
      mutate: addDialogSibling,
    }),
    'opens painted dialog',
  );
  assert.equal(tagsOnlyDrift.incomplete, 'the screen changed during the read');
  assert.deepEqual(tagsOnlyDrift.findings.map((f) => [f.kind, f.testId, f.basis]), [['outside-modal', 'named-btn', 'platform']]);
  const rTagsOnlyDrift = report({ ...base, host: 'android', ax: [tagsOnlyDrift], strict: true });
  assert.deepEqual([rTagsOnlyDrift.exit, rTagsOnlyDrift.problems, rTagsOnlyDrift.axUnread], [1, 1, 1]);

  // Matching plain tree (gen 1) and AX reply (gen 1) when only `state`/`tags` drift to gen 2:
  // keep the gen-1 join (`testId` for `verify.accept`, `exposed-hidden`), discard drifted state, and keep `spanned`.
  const inertPlain = structuredClone(PIXEL_FIRST_PLAIN);
  inertPlain.nodes[3].props = { inert: true }; // #4 wraps #5 (unnamed-btn) and #7 (named-btn)
  const driftRead = await axHere(
    androidDriverSession(PIXEL_FIRST_RAW, { plainTree: inertPlain, surface: { kind: 'dialog', modal: true, node: 999 }, stateGen: 2, tagsGen: 2 }),
    'first screen',
    [{ finding: 'unnamed', node: 'unnamed-btn', why: 'accepted on matching plain tree' }],
  );
  assert.equal(driftRead.incomplete, 'the screen changed during the read');
  assert.deepEqual(driftRead.accepted.map((f) => [f.kind, f.testId]), [['unnamed', 'unnamed-btn']]);
  assert.deepEqual(driftRead.findings.map((f) => [f.kind, f.testId, f.under]), [['exposed-hidden', 'unnamed-btn', 4], ['exposed-hidden', 'named-btn', 4]]);
  const rDrift = report({ ...base, host: 'android', ax: [driftRead], accept: [{ finding: 'unnamed', node: 'unnamed-btn', why: 'accepted on matching plain tree' }], strict: true });
  assert.deepEqual([rDrift.exit, rDrift.problems, rDrift.axUnread], [1, 2, 1]);

  // Generation mismatch between plain tree (gen 1) and AX reply (gen 2): never copy gen-1 testId onto gen-2 elements,
  // so a verify.accept entry for the old button cannot swallow a new unnamed button and `--strict` fails.
  const mismatchDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { generation: 2, epoch: 1, incarnation: 1, clock: 0 };
      if (req.op === 'state') return { generation: 2, epoch: 1, incarnation: 1, clock: 0, surface: null };
      if (req.ax) return { ...rawPixel(PIXEL_FIRST_RAW), generation: 2 };
      return structuredClone(PIXEL_FIRST_PLAIN);
    },
  };
  const mismatched = await axHere({ host: 'android', tree: (t, o) => axTree(mismatchDriver, t, o) }, 'first screen', [{ finding: 'unnamed', node: 'unnamed-btn', why: 'old gen button' }]);
  assert.equal(mismatched.incomplete, 'the screen changed during the read');
  assert.deepEqual(mismatched.accepted, []);
  assert.deepEqual(mismatched.findings.map((f) => [f.kind, f.id, f.testId]), [['unnamed', 5, undefined]]);
  const rMismatch = report({ ...base, host: 'android', ax: [mismatched], accept: [{ finding: 'unnamed', node: 'unnamed-btn', why: 'old gen button' }], strict: true });
  assert.deepEqual([rMismatch.exit, rMismatch.problems, rMismatch.axUnread], [1, 1, 1]);
});

test('Android checkHere reads tree --ax once before light/dark checks and attaches it as non-enumerable runs.ax', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-verify-ax-android-'));
  const png = encodePng({ width: 1, height: 1, data: new Uint8Array([255, 255, 255, 255]) });
  const order = [], written = [];
  let scheme = 'light', rootFont = 16;
  try {
    const s = {
      host: 'android',
      tagged: (r) => r,
      carrier: {
        screenshot: async (path) => { order.push('screenshot'); written.push(path); writeFileSync(path, png); return { screenshot: path, w: 443, h: 986 }; },
        reveal: async () => ({ scrolled: false }),
      },
      clock: async () => {},
      state: async () => ({}),
      layout: async () => ({ viewport: { w: 443, h: 986 } }),
      prefer: async (facts = {}) => {
        if (facts['prefers-color-scheme']) { scheme = facts['prefers-color-scheme']; order.push(`prefer:${scheme}`); }
        if (facts['root-font-size'] != null) { rootFont = facts['root-font-size']; order.push(`font:${rootFont}`); }
        return { media: { 'prefers-color-scheme': scheme }, page: { 'root-font-size': rootFont } };
      },
      op: async (req) => {
        if (req.op === 'check') {
          order.push(`check:${scheme}`);
          return { scheme, target: 48, viewport: { x: 0, y: 0, w: 443, h: 986 }, capture: { x: 0, y: 0, w: 443, h: 986 }, items: [] };
        }
        return { nodes: [] };
      },
      logs: async () => ({ lines: [] }),
      tree: async (_target, opts) => {
        if (opts?.ax) { order.push('tree --ax'); return pixelReply(PIXEL_FIRST_RAW); }
        return { nodes: [] };
      },
    };
    const end = await testEnd('android', dir, [])(s, { name: 'probe screen', index: 0, failures: [] });
    assert.equal(end.runs.length, 2);
    assert.deepEqual(Object.keys(end.runs), ['0', '1']);
    assert.equal(end.runs.ax?.source, 'android');
    assert.deepEqual(end.runs.ax?.findings.map((f) => f.testId), ['unnamed-btn']);
    assert.ok(order.indexOf('tree --ax') >= 0 && order.indexOf('tree --ax') < order.indexOf('check:light'), order.join(' -> '));
    assert.equal(end.large?.rootFontSize, 32);
    assert.equal(rootFont, 16);

    // If a painted dialog closes between testEnd's earlier `state` read and `tree --ax` (same tags), verify uses
    // the modal decision from `axTree` and never reapplies the stale modal onto the closed screen.
    const closedDriver = androidDriverSession(PIXEL_FIRST_RAW, { mutate: (r) => { r.ax.elements[1].name = 'Add'; } });
    const sClosed = {
      ...s,
      state: async () => ({ generation: 1, epoch: 1, incarnation: 1, surface: { kind: 'dialog', modal: true, node: 20 } }),
      tree: async (target, opts) => (opts?.ax ? closedDriver.tree(target, opts) : { nodes: [] }),
    };
    const closedEnd = await testEnd('android', dir, [])(sClosed, { name: 'closed dialog', index: 1, failures: [] });
    assert.deepEqual([closedEnd.runs.ax?.findings, closedEnd.runs.ax?.incomplete], [[], undefined]);
  } finally {
    for (const p of written) rmSync(p, { force: true });
    rmSync(dir, { recursive: true, force: true });
  }
});

test('Android testEnd ending on a system alert reads the front window once and keeps both alert and ax findings', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-verify-ax-android-alert-'));
  try {
    for (const [label, mutate, expectedFindings] of [
      ['named alert buttons', null, []],
      ['unnamed alert button', (r) => { r.ax.elements[3].name = ''; }, ['confirm-ok']],
    ]) {
      let axCalls = 0;
      const s = {
        host: 'android',
        clock: async () => {},
        state: async () => ({ surface: { serial: 1, kind: 'alert', node: 13 } }),
        layout: async () => ({ viewport: { w: 443, h: 986 } }),
        prefer: async () => ({ media: { 'prefers-color-scheme': 'light' } }),
        screenshot: async () => {},
        logs: async () => ({ lines: [] }),
        tree: async (_target, opts) => {
          if (opts?.ax) { axCalls++; return pixelReply(PIXEL_SURFACE_RAW, mutate ? { mutate } : {}); }
          return { nodes: [] };
        },
      };
      const end = await testEnd('android', dir, [])(s, { name: label, index: 0, failures: [] });
      assert.equal(axCalls, 1);
      assert.equal(end.runs.length, 1);
      assert.deepEqual(Object.keys(end.runs), ['0']);
      assert.equal(end.runs[0].findings[0].kind, 'alert');
      assert.equal(end.runs.ax?.source, 'android');
      assert.equal(end.runs.ax?.incomplete, 'only the front surface window is read, so outside-modal cannot be judged');
      assert.deepEqual(end.runs.ax?.findings.map((f) => f.testId), expectedFindings);
      const r = report({ ...base, host: 'android', checks: [...end.runs], ax: [end.runs.ax], strict: true });
      assert.equal(r.axUnread, 1);
      assert.equal(r.problems, 1 + expectedFindings.length);
      assert.equal(r.exit, 1);
      assert.ok(r.lines.some((l) => l.includes('only the front surface window is read, so outside-modal cannot be judged')), r.lines.join('\n'));
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('Android verify handles keyed dialog iframes, mid-walk surface dismissal, broken sheet intent chains, and an aria-hidden navigation root', async () => {
  const stamp = { generation: 1, epoch: 1, incarnation: 1, clock: 0 };
  const makeBtn = (i, id, name, parent = null) => ({ ...structuredClone(PIXEL_FIRST_RAW.ax.elements[2]), i, parent, id, name });
  // 1. Keyed modal dialog whose reader reply omits a hosted WebView under `surface: null` reports an unread frame, not clean.
  const keyedDialogPlain = {
    ...stamp,
    nodes: [
      { id: 1, parent: null, props: { navigationBack: 'back', navigationKey: 'sheet' }, children: [2, 10] },
      { id: 2, parent: 1, props: { navigationKey: 'home' }, inactive: true, children: [7] },
      { id: 7, parent: 2, props: { testId: 'home-btn' }, inactive: true, children: [] },
      { id: 10, parent: 1, props: { semanticTag: 'dialog', navigationKey: 'sheet', navigationPresentation: 'modal', testId: 'sheet' }, children: [30, 23] },
      { id: 30, parent: 10, type: 'WebView', props: { src: 'https://embed.test/keyed', testId: 'guest' }, children: [] },
      { id: 23, parent: 10, props: { testId: 'sheet-close' }, handlers: ['press'], children: [] },
    ],
  };
  const keyedRead = await axHere(androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: keyedDialogPlain,
    surface: null,
    mutate: (r) => {
      r.ax.elements = [makeBtn(0, 23, 'Done')];
      r.ax.coverage = { roots: ['window'], complete: false, visited: 1, excluded: [{ frame: 'https://embed.test/keyed', reason: 'hosted WebView is not read by tree --ax' }] };
    },
  }), 'keyed modal dialog');
  assert.deepEqual([keyedRead.findings, keyedRead.incomplete], [[], 'a frame is not read']);
  const rKeyed = report({ ...base, host: 'android', ax: [keyedRead], strict: true });
  assert.deepEqual([rKeyed.exit, rKeyed.problems, rKeyed.axUnread], [0, 0, 1]);

  // 2. Painted dialog dismissed between AX walk and `state` with identical stamps never reports clean and keeps unnamed findings.
  let stateCalls = 0;
  const dialogSurface = { kind: 'dialog', modal: true, node: 20 };
  const dismissDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp };
      if (req.op === 'state') return { ...stamp, surface: stateCalls++ % 2 === 0 ? dialogSurface : null };
      if (req.ax) return rawPixel(PIXEL_PAINTED_DIALOG_RAW, (r) => {
        r.ax.elements.push(makeBtn(3, 7, 'Close'), { ...structuredClone(PIXEL_FIRST_RAW.ax.elements[1]), i: 4, parent: null, id: 5 });
        r.ax.coverage.visited = 5;
      });
      const p = structuredClone(PIXEL_DIALOG_PLAIN);
      p.nodes[2].children.unshift(5);
      p.nodes.push({ id: 5, parent: 4, props: { testId: 'unnamed-btn' }, handlers: ['press'], children: [] });
      return p;
    },
  };
  const dismissed = await axHere({ host: 'android', tree: (t, o) => axTree(dismissDriver, t, o) }, 'dismissed mid-walk');
  assert.equal(dismissed.incomplete, 'the screen changed during the read');
  assert.deepEqual(dismissed.findings.map((f) => [f.kind, f.testId]), [['unnamed', 'unnamed-btn']]);
  const rDismissed = report({ ...base, host: 'android', ax: [dismissed], strict: true });
  assert.deepEqual([rDismissed.exit, rDismissed.problems, rDismissed.axUnread], [1, 1, 1]);

  // 3. Sheet Save button whose intermediate parent is missing from `ax.intent` reports incomplete join, not `--strict` outside-modal.
  const brokenSheet = pixelReply(PIXEL_PAINTED_DIALOG_RAW, {
    mutate: (r) => {
      r.ax.modal = { present: true, id: 10, by: 'sheet' };
      r.ax.elements = [
        { ...structuredClone(PIXEL_PAINTED_DIALOG_RAW.ax.elements[1]), i: 0, parent: null, id: 22, testId: 'sheet-title' },
        { ...makeBtn(1, 23, 'Save'), testId: 'save' },
      ];
      r.ax.intent = { 1: {}, 10: { parent: 1 }, 22: { parent: 10, testId: 'sheet-title' }, 23: { parent: 15, testId: 'save' } };
      r.ax.coverage.visited = 2;
    },
  });
  const brokenRead = axRead(brokenSheet, 'broken intent sheet');
  assert.deepEqual([brokenRead.findings, brokenRead.incomplete], [[], 'some elements could not be joined to views']);
  const rBroken = report({ ...base, host: 'android', ax: [brokenRead], strict: true });
  assert.deepEqual([rBroken.exit, rBroken.problems, rBroken.axUnread], [0, 0, 1]);

  // 4. Open Android alert in `state.surface` (kind: "alert", serial) while AX walked only the page window retries,
  // then retains page findings alongside an incompleteness note (and never reports clean when the page has none).
  const alertWindowDisagree = await axHere(androidDriverSession(PIXEL_FIRST_RAW, { surface: { serial: 1, kind: 'alert', node: 13 } }), 'open alert mismatch');
  assert.equal(alertWindowDisagree.incomplete, 'open alert window was not walked by tree --ax');
  assert.deepEqual(alertWindowDisagree.findings.map((f) => [f.kind, f.testId]), [['unnamed', 'unnamed-btn']]);
  const rAlertDisagree = report({ ...base, host: 'android', ax: [alertWindowDisagree], strict: true });
  assert.deepEqual([rAlertDisagree.exit, rAlertDisagree.problems, rAlertDisagree.axUnread], [1, 1, 1]);
  const alertWindowCleanPage = await axHere(androidDriverSession(PIXEL_FIRST_RAW, {
    surface: { serial: 1, kind: 'alert', node: 13 },
    mutate: (r) => { r.ax.elements[1].name = 'Add'; },
  }), 'open alert mismatch clean page');
  assert.deepEqual([alertWindowCleanPage.findings, alertWindowCleanPage.incomplete], [[], 'open alert window was not walked by tree --ax']);
  assert.deepEqual([report({ ...base, host: 'android', ax: [alertWindowCleanPage], strict: true }).exit, report({ ...base, host: 'android', ax: [alertWindowCleanPage], strict: true }).axUnread], [0, 1]);

  // 5. Spanned Chrome read where `data-testid` changes from `action` to `approved` between AX and snapshot cannot be
  // suppressed by `verify.accept` for `approved`; corroborated `aria-hidden` `exposed-hidden` still fails `--strict`.
  const spannedWeb = ({ axNodes, snapshot, plainNodes }) => {
    const stamps = [
      { nonce: 1, generation: 1, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 2, epoch: 1, incarnation: 1, clock: 0 },
      { nonce: 1, generation: 2, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 3, epoch: 1, incarnation: 1, clock: 0 },
      { nonce: 1, generation: 3, epoch: 1, incarnation: 1, clock: 0 }, { nonce: 1, generation: 4, epoch: 1, incarnation: 1, clock: 0 },
    ];
    let gen = 0;
    const driver = {
      carrier: {
        host: 'web', browser: 'chrome', axEnabled: 'Chrome 1',
        async evaluate() { return 'Chrome/1'; },
        async ask() { return stamps.shift(); },
        async call(m) { return m === 'Accessibility.getFullAXTree' ? { nodes: [{ nodeId: 'r', role: { value: 'RootWebArea' }, childIds: axNodes.map((n) => n.nodeId) }, ...axNodes] } : snapshot; },
      },
      async op() { return { generation: ++gen, epoch: 1, incarnation: 1, nodes: structuredClone(plainNodes) }; },
    };
    return { host: 'web', tree: (t, o) => axTree(driver, t, o) };
  };
  const acceptApproved = [{ finding: 'unnamed', node: 'approved', why: 'different control' }];
  const driftedTestId = await axHere(spannedWeb({
    axNodes: [{ nodeId: 'b', ignored: false, role: { value: 'button' }, name: { value: '' }, backendDOMNodeId: 100, childIds: [] }],
    snapshot: { strings: ['data-agent-view', '1', 'data-testid', 'approved', 'BUTTON'], documents: [{ nodes: { backendNodeId: [100], attributes: [[0, 1, 2, 3]], parentIndex: [-1], nodeType: [1], nodeName: [4] }, layout: { nodeIndex: [], bounds: [] } }] },
    plainNodes: [{ id: 1, parent: null, props: { testId: 'action' }, children: [] }],
  }), 'first screen', acceptApproved);
  assert.deepEqual([driftedTestId.findings.map((f) => [f.kind, f.id, f.testId]), driftedTestId.accepted, driftedTestId.incomplete], [[['unnamed', 1, undefined]], [], 'the screen changed during the read']);
  const rDriftedTestId = report({ ...base, host: 'web', ax: [driftedTestId], accept: acceptApproved, strict: true });
  assert.deepEqual([rDriftedTestId.exit, rDriftedTestId.problems, rDriftedTestId.axUnread], [1, 1, 1]);

  const spannedHidden = await axHere(spannedWeb({
    axNodes: [{ nodeId: 'b', ignored: false, role: { value: 'button' }, name: { value: 'Save' }, backendDOMNodeId: 100, childIds: [] }],
    snapshot: { strings: ['data-agent-view', '1', '2', 'aria-hidden', 'true', 'data-testid', 'save', 'DIV', 'BUTTON'], documents: [{ nodes: { backendNodeId: [99, 100], attributes: [[0, 1, 3, 4], [0, 2, 5, 6]], parentIndex: [-1, 0], nodeType: [1, 1], nodeName: [7, 8] }, layout: { nodeIndex: [], bounds: [] } }] },
    plainNodes: [{ id: 1, parent: null, props: { accessibilityElementsHidden: true }, children: [2] }, { id: 2, parent: 1, props: { testId: 'save' }, children: [] }],
  }), 'first screen');
  assert.deepEqual([spannedHidden.findings.map((f) => [f.kind, f.testId, f.under]), spannedHidden.incomplete], [[['exposed-hidden', 'save', 1]], 'the screen changed during the read']);
  const rSpannedHidden = report({ ...base, host: 'web', ax: [spannedHidden], strict: true });
  assert.deepEqual([rSpannedHidden.exit, rSpannedHidden.problems, rSpannedHidden.axUnread], [1, 1, 1]);

  // 6. The top sheet under an `aria-hidden` navigation root, which the reader leaves out, cannot be joined: incomplete.
  const hiddenNavPlain = {
    ...stamp,
    nodes: [
      { id: 0, parent: null, props: {}, children: [1, 99] },
      { id: 1, parent: 0, props: { navigationBack: 'back', navigationKey: 'sheet', accessibilityElementsHidden: true }, children: [2, 10] },
      { id: 2, parent: 1, props: { navigationKey: 'home' }, inactive: true, children: [] },
      { id: 10, parent: 1, props: { navigationKey: 'sheet', navigationPresentation: 'modal' }, children: [23] },
      { id: 23, parent: 10, props: { testId: 'sheet-done' }, children: [] },
      { id: 99, parent: 0, props: { testId: 'outside-btn' }, children: [] },
    ],
  };
  const hiddenNavRead = await axHere(androidDriverSession(PIXEL_FIRST_RAW, {
    plainTree: hiddenNavPlain, sheet: 10,
    mutate: (r) => { r.ax.elements = [makeBtn(0, 99, 'Outside')]; r.ax.coverage.visited = 1; },
  }), 'aria-hidden nav root');
  assert.deepEqual([hiddenNavRead.findings, hiddenNavRead.incomplete], [[], 'the open modal could not be joined, so outside-modal cannot be judged']);
  const rHiddenNav = report({ ...base, host: 'android', ax: [hiddenNavRead], strict: true });
  assert.deepEqual([rHiddenNav.exit, rHiddenNav.problems, rHiddenNav.axUnread], [0, 0, 1]);
});

test('Android verify brackets front-window alerts, judges an aria-hidden popover above a sheet, and keeps AX-parented target children', async () => {
  const stamp = { generation: 1, epoch: 1, incarnation: 1, clock: 0 };
  const makeBtn = (i, id, name, parent = null) => ({ ...structuredClone(PIXEL_FIRST_RAW.ax.elements[2]), i, parent, id, name });
  const makeGrp = (i, id, parent = null) => ({ ...structuredClone(PIXEL_SURFACE_RAW.ax.elements[0]), i, parent, id, name: '' });

  // 1. Front-window alert B in `state.surface` while reader returns alert A: persistent mismatch adds surface-disagreement
  // note beside front-window note; transient race retries and fails `--strict` on alert B's unnamed button.
  const alertsPlain = { ...stamp, nodes: [
    { id: 1, parent: null, props: {}, children: [13, 20] },
    { id: 13, parent: 1, props: { semanticTag: 'dialog', testId: 'alert-a' }, children: [16] },
    { id: 16, parent: 13, props: { testId: 'a-ok' }, children: [] },
    { id: 20, parent: 1, props: { semanticTag: 'dialog', testId: 'alert-b' }, children: [21] },
    { id: 21, parent: 20, props: { testId: 'b-unnamed' }, children: [] },
  ] };
  const persistentAlertRead = await axHere(androidDriverSession(PIXEL_SURFACE_RAW, {
    plainTree: alertsPlain,
    surface: { serial: 2, kind: 'alert', node: 20 },
    mutate: (r) => { r.ax.elements = [makeGrp(0, 13), makeBtn(1, 16, 'OK', 0)]; r.ax.coverage.visited = 2; },
  }), 'stale alert window');
  assert.deepEqual([persistentAlertRead.findings, persistentAlertRead.incomplete],
    [[], 'only the front surface window is read, so outside-modal cannot be judged; open alert window did not match state.surface']);
  assert.equal(report({ ...base, host: 'android', ax: [persistentAlertRead], strict: true }).axUnread, 1);

  let raceAttempts = 0;
  const raceDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp };
      if (req.op === 'state') return { ...stamp, surface: { serial: 2, kind: 'alert', node: 20 } };
      if (req.ax) return rawPixel(PIXEL_SURFACE_RAW, (r) => {
        r.ax.elements = ++raceAttempts === 1 ? [makeGrp(0, 13), makeBtn(1, 16, 'OK', 0)] : [makeGrp(0, 20), makeBtn(1, 21, '', 0)];
        r.ax.coverage.visited = 2;
      });
      return structuredClone(alertsPlain);
    },
  };
  const raceRead = await axHere({ host: 'android', tree: (t, o) => axTree(raceDriver, t, o) }, 'alert B race');
  assert.equal(raceAttempts, 2);
  assert.deepEqual(raceRead.findings.map((f) => [f.kind, f.testId]), [['unnamed', 'b-unnamed']]);
  assert.equal(raceRead.incomplete, 'only the front surface window is read, so outside-modal cannot be judged');
  assert.deepEqual([report({ ...base, host: 'android', ax: [raceRead], strict: true }).exit, report({ ...base, host: 'android', ax: [raceRead], strict: true }).problems], [1, 1]);

  // 2. An `aria-hidden=true` manual popover open above a sheet reports only `exposed-hidden` (it is presented above the
  // sheet, so not `outside-modal`), and accepting that finding passes `--strict` with the read complete.
  const hiddenManualPlain = { ...stamp, nodes: [
    { id: 1, parent: null, props: { navigationBack: 'back', navigationKey: 'sheet' }, children: [10, 30, 32] },
    { id: 10, parent: 1, props: { navigationKey: 'sheet', navigationPresentation: 'modal' }, children: [23] },
    { id: 23, parent: 10, props: { testId: 'done' }, children: [] },
    { id: 30, parent: 1, props: { popover: 'manual', accessibilityElementsHidden: true, testId: 'pop-a' }, children: [31] },
    { id: 31, parent: 30, props: { testId: 'pop-a-btn' }, children: [] },
    { id: 32, parent: 1, props: { popover: 'manual', testId: 'pop-b' }, children: [33] },
    { id: 33, parent: 32, props: { testId: 'pop-b-btn' }, children: [] },
  ] };
  const acceptHidden = [{ finding: 'exposed-hidden', node: 'pop-a-btn', why: 'known TalkBack leak' }];
  const hiddenPopSession = () => androidDriverSession(PIXEL_PAINTED_DIALOG_RAW, {
    plainTree: hiddenManualPlain, sheet: 10,
    surface: { kind: 'popover', modal: false, node: 32, open: [30, 32].map((node, k) => ({ kind: 'popover', modal: false, node, serial: k + 1 })) },
    mutate: (r) => { r.ax.elements = [makeBtn(0, 23, 'Done'), makeBtn(1, 31, 'HiddenPop'), makeBtn(2, 33, 'VisiblePop')]; r.ax.coverage.visited = 3; },
  });
  const unacceptedPop = await axHere(hiddenPopSession(), 'aria-hidden manual popover');
  assert.deepEqual(unacceptedPop.findings.map((f) => [f.kind, f.testId]), [['exposed-hidden', 'pop-a-btn']]);
  assert.equal(unacceptedPop.incomplete, undefined);
  assert.equal(report({ ...base, host: 'android', ax: [unacceptedPop], strict: true }).exit, 1);
  const acceptedPop = await axHere(hiddenPopSession(), 'aria-hidden manual popover', acceptHidden);
  assert.deepEqual(acceptedPop.findings, []);
  assert.deepEqual(acceptedPop.accepted.map((f) => [f.kind, f.testId]), [['exposed-hidden', 'pop-a-btn']]);
  const rAcceptedPop = report({ ...base, host: 'android', ax: [acceptedPop], accept: acceptHidden, strict: true });
  assert.deepEqual([rAcceptedPop.exit, rAcceptedPop.problems, rAcceptedPop.axUnread], [0, 0, 0]);

  // 3. Targeting a sheet with an AX-parented unnamed button absent from plain tree preserves both finding and join gap.
  const targetSheetPlain = { ...stamp, nodes: [
    { id: 1, parent: null, props: { navigationBack: 'back', navigationKey: 'sheet' }, children: [10] },
    { id: 10, parent: 1, props: { navigationKey: 'sheet', navigationPresentation: 'modal', testId: 'sheet' }, children: [] },
  ] };
  const targetSheetDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp };
      if (req.op === 'state') return { ...stamp, surface: null, bars: { sheet: 10 } };
      if (req.ax) return rawPixel(PIXEL_PAINTED_DIALOG_RAW, (r) => {
        r.ax.elements = [makeGrp(0, 10), makeBtn(1, 999, '', 0)];
        r.ax.coverage.visited = 2;
      });
      if (req.target != null) return { ...stamp, roots: [10], nodes: [targetSheetPlain.nodes[1]] };
      return structuredClone(targetSheetPlain);
    },
  };
  const targetedReply = await axTree(targetSheetDriver, 'sheet');
  const targetedRead = axRead(targetedReply, 'targeted sheet');
  assert.deepEqual(targetedRead.findings.map((f) => [f.kind, f.id]), [['unnamed', 999]]);
  assert.equal(targetedRead.incomplete, 'some elements could not be joined to views');
  const rTargeted = report({ ...base, host: 'android', ax: [targetedRead], strict: true });
  assert.deepEqual([rTargeted.exit, rTargeted.problems, rTargeted.axUnread], [1, 1, 1]);

  // 4. Spanned Chrome swapped buttons under one `aria-hidden` ancestor keep both `exposed-hidden` findings in `verify` with their testIds.
  const swapStamps = Array.from({ length: 6 }, (_, i) => ({ nonce: 1, generation: Math.floor((i + 1) / 2) + 1, epoch: 1, incarnation: 1, clock: 0 }));
  let swapGen = 0;
  const swappedWeb = await webAx({
    browser: 'chrome', axEnabled: 'Chrome 1',
    async ask() { return swapStamps.shift(); },
    async call(m) {
      return m === 'Accessibility.getFullAXTree'
        ? { nodes: [{ nodeId: 'r', role: { value: 'RootWebArea' }, childIds: ['b4', 'b5'] },
            { nodeId: 'b4', ignored: false, role: { value: 'button' }, name: { value: 'A' }, backendDOMNodeId: 104, childIds: [] },
            { nodeId: 'b5', ignored: false, role: { value: 'button' }, name: { value: 'B' }, backendDOMNodeId: 105, childIds: [] }] }
        : { strings: ['data-agent-view', '1', '2', '3', '4', '5', 'aria-hidden', 'true', 'data-testid', 'btn-a', 'btn-b', 'DIV', 'BUTTON'],
            documents: [{ nodes: {
              backendNodeId: [101, 102, 103, 104, 105],
              attributes: [[0, 1, 6, 7], [0, 2], [0, 3], [0, 4, 8, 9], [0, 5, 8, 10]],
              parentIndex: [-1, 0, 0, 2, 1],
              nodeType: [1, 1, 1, 1, 1],
              nodeName: [11, 11, 11, 12, 12],
            }, layout: { nodeIndex: [], bounds: [] } }] };
    },
  }, {}, async () => ({ generation: ++swapGen, epoch: 1, incarnation: 1, nodes: [
    { id: 1, parent: null, props: { accessibilityElementsHidden: true }, children: [2, 3] },
    { id: 2, parent: 1, props: {}, children: [4] },
    { id: 3, parent: 1, props: {}, children: [5] },
    { id: 4, parent: 2, props: { testId: 'btn-a' }, children: [] },
    { id: 5, parent: 3, props: { testId: 'btn-b' }, children: [] },
  ] }));
  const swappedRead = axRead(axFinish(swappedWeb.reply, swappedWeb.plain, null), 'swapped spanned web');
  assert.deepEqual(swappedRead.findings.map((f) => [f.kind, f.testId]), [['exposed-hidden', 'btn-a'], ['exposed-hidden', 'btn-b']]);
  assert.equal(swappedRead.incomplete, 'the screen changed during the read');
});

test('Android verify reads again while the reader is behind, preserves bare aria-modal across targets, and bounds surface retries and inert chains', async () => {
  const stamp = { generation: 1, epoch: 1, incarnation: 1, clock: 0 };
  const makeBtn = (i, id, name, parent = null) => ({
    i, parent, id, via: 'self', role: 'button', name, states: {}, interactive: true,
    native: { class: 'android.widget.Button', actions: ['click'] },
  });
  const makeGrp = (i, id, parent = null) => ({
    i, parent, id, via: 'self', role: 'group', name: '', states: {}, interactive: false,
    native: { class: 'android.view.ViewGroup', actions: [] },
  });

  // 1. A reader holding back the statement that cleared a label replies `spanned` over its older tree: the read is
  // taken again and finds the unnamed button; a reader that stays behind leaves the screen unjudged after 3 walks.
  const behindRun = async (persistent) => {
    let axCalls = 0;
    const driver = {
      carrier: { host: 'android' },
      async op(req) {
        if (req.op === 'tags') return { ...stamp };
        if (req.op === 'state') return { ...stamp, surface: null, bars: { sheet: null } };
        if (req.ax) {
          const behind = ++axCalls === 1 || persistent;
          return { ...rawPixel(PIXEL_FIRST_RAW, behind ? (r) => { r.ax.elements[1].name = 'Save'; } : undefined), ...(behind ? { spanned: true } : {}) };
        }
        return structuredClone(PIXEL_FIRST_PLAIN);
      },
    };
    return { read: await axHere({ host: 'android', tree: (t, o) => axTree(driver, t, o) }, 'label cleared'), axCalls };
  };
  const caughtUp = await behindRun(false);
  assert.equal(caughtUp.axCalls, 2);
  assert.deepEqual([caughtUp.read.findings.map((f) => [f.kind, f.testId]), caughtUp.read.incomplete], [[['unnamed', 'unnamed-btn']], undefined]);
  const stillBehind = await behindRun(true);
  assert.equal(stillBehind.axCalls, 3);
  assert.deepEqual([stillBehind.read.findings, stillBehind.read.incomplete], [[], 'the screen changed during the read']);
  assert.deepEqual([report({ ...base, host: 'android', ax: [stillBehind.read], strict: true }).exit, report({ ...base, host: 'android', ax: [stillBehind.read], strict: true }).axUnread], [0, 1]);

  // A keyed dialog the presenter reports as its top sheet walks once and stays clean.
  const keyedDlgPlain = {
    ...stamp,
    nodes: [
      { id: 1, parent: null, props: { navigationBack: 'back', navigationKey: 'sheet' }, children: [10] },
      { id: 10, parent: 1, props: { semanticTag: 'dialog', navigationKey: 'sheet', navigationPresentation: 'modal' }, children: [23] },
      { id: 23, parent: 10, props: { testId: 'done' }, children: [] },
    ],
  };
  let keyedAxCalls = 0;
  const keyedDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp };
      if (req.op === 'state') return { ...stamp, surface: null, bars: { sheet: 10 } };
      if (req.ax) {
        keyedAxCalls++;
        return rawPixel(PIXEL_PAINTED_DIALOG_RAW, (r) => {
          r.ax.elements = [makeGrp(0, 10), makeBtn(1, 23, 'Done', 0)];
          r.ax.coverage.visited = 2;
        });
      }
      return structuredClone(keyedDlgPlain);
    },
  };
  const keyedRead = await axHere({ host: 'android', tree: (t, o) => axTree(keyedDriver, t, o) }, 'keyed dialog sheet');
  assert.equal(keyedAxCalls, 1);
  assert.deepEqual([keyedRead.findings, keyedRead.incomplete], [[], undefined]);

  // 2. Targeting a background button beside an exposed bare `aria-modal="true"` dialog preserves incomplete coverage.
  const ariaTargetPlain = structuredClone(PIXEL_DIALOG_PLAIN);
  ariaTargetPlain.nodes[4].props = { accessibilityRole: 'dialog', accessibilityModal: true, testId: 'painted-dialog' };
  const ariaDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp };
      if (req.op === 'state') return { ...stamp, surface: null, bars: { sheet: null } };
      if (req.ax) return rawPixel(PIXEL_PAINTED_DIALOG_RAW, (r) => {
        r.ax.elements.push(makeBtn(3, 7, 'Close'));
        r.ax.coverage.visited = 4;
      });
      if (req.shallow && req.target === 'named-btn') return { ...stamp, roots: [7], nodes: [ariaTargetPlain.nodes[3]] };
      return structuredClone(ariaTargetPlain);
    },
  };
  const targetedAria = await axTree(ariaDriver, 'named-btn');
  const targetedAriaRead = axRead(JSON.parse(JSON.stringify(targetedAria)), 'named-btn');
  assert.deepEqual([targetedAriaRead.findings, targetedAriaRead.incomplete], [[], 'aria-modal is declared without platform modality, so outside-modal cannot be judged']);

  // 3. Nested `inert` chains in `axFindings` stay O(N) via memoized hidden ancestry (1,000 intent reads vs 501,500).
  const measureInert = (allInert) => {
    const raw = {}, els = [];
    for (let i = 1; i <= 1000; i++) {
      raw[i] = { ...(allInert || i === 1 ? { inert: true } : {}), ...(i > 1 ? { parent: i - 1 } : {}) };
      els.push({ i: i - 1, parent: i > 1 ? i - 2 : null, id: i, via: 'self', role: 'button', name: 'B', states: {}, interactive: true });
    }
    let reads = 0;
    const intent = new Proxy(raw, { get(t, k, r) { reads++; return Reflect.get(t, k, r); } });
    const findings = axFindings({ ax: { source: 'chrome-cdp', modal: { present: false }, elements: els, intent } }).length;
    return { reads, findings };
  };
  assert.deepEqual(measureInert(true), { reads: 1000, findings: 1000 });
  const rootInert = measureInert(false);
  assert.equal(rootInert.findings, 1);
  assert.ok(rootInert.reads <= 2100, `expected O(N) intent reads for root-inert chain, got ${rootInert.reads}`);

  // 4. Corroborated surface disagreement enforces the 2-walk limit even when closing `tags` advances on each attempt.
  let tagWalks = 0, tagGen = 1;
  const twoAlertPlain = {
    ...stamp,
    nodes: [
      { id: 1, parent: null, props: {}, children: [13, 20] },
      { id: 13, parent: 1, props: { semanticTag: 'dialog', testId: 'alert-a' }, children: [14] },
      { id: 14, parent: 13, props: { testId: 'a-ok' }, children: [] },
      { id: 20, parent: 1, props: { semanticTag: 'dialog', testId: 'alert-b' }, children: [21] },
      { id: 21, parent: 20, props: { testId: 'b-ok' }, children: [] },
    ],
  };
  const tagDriftDriver = {
    carrier: { host: 'android' },
    async op(req) {
      if (req.op === 'tags') return { ...stamp, generation: ++tagGen };
      if (req.op === 'state') return { ...stamp, generation: tagGen, surface: { serial: 2, kind: 'alert', node: 20 } };
      if (req.ax) {
        tagWalks++;
        return {
          ...rawPixel(PIXEL_SURFACE_RAW, (r) => {
            r.ax.elements = [makeGrp(0, 13), makeBtn(1, 14, 'OK', 0)];
            r.ax.coverage.visited = 2;
          }),
          generation: tagGen,
        };
      }
      return { ...structuredClone(twoAlertPlain), generation: tagGen };
    },
  };
  const tagDriftRes = await axTree(tagDriftDriver);
  assert.equal(tagWalks, 2);
  assert.equal(tagDriftRes.spanned, true);
  assert.deepEqual(tagDriftRes.ax.coverage.excluded, [{ root: 'surface', reason: 'open alert window did not match state.surface' }]);
});
