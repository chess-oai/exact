// Authored drag checkpoint expectations (`tap … drag … during "expect …"`, #1766, LLP 1080.000 §11 AR6):
// verifies identical agent operations to plain `during` drags, checkpoint comparison and bounds,
// and the issue's drag-preview case end-to-end on web Chromium.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from './agent.mjs';
import { MalformedOperation } from './agent-keys.mjs';
import { checkMasked, evaluateDragCheckpoints, MAX_DURING_EXPECTS, MAX_MASK_WALK, planDragStep } from './agent-drag-during.mjs';
import { sessionInput } from './agent-input.mjs';
import { launchFacts } from './agent-launch.mjs';
import { formatStatePathError, layoutExpectation, resolveStatePath, runTests, stateExpectation, textExpectation, treeExpectation } from './agent-test.mjs';
import { engineTests } from './coverage.mjs';
import { contractTool } from './tools.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const engineTest = await engineTests(['chromium']);
const comparators = { resolveStatePath, formatStatePathError, stateExpectation, treeExpectation, textExpectation };

function allocateFixtureDir(parent, prefix) {
  mkdirSync(parent, { recursive: true });
  return mkdtempSync(join(parent, prefix));
}

test('checkpoint drags send the exact same agent operations as plain during drags', async () => {
  const recordSession = () => {
    const calls = [];
    const s = {
      clock: async (...args) => { calls.push(['clock', ...args]); return { clock: 50 }; },
      state: async (...args) => { calls.push(['state', ...args]); return { slots: { moves: 2 }, derives: {}, resources: {} }; },
      tree: async (...args) => { calls.push(['tree', ...args]); return { nodes: [] }; },
    };
    return { s, calls };
  };
  const plainStep = {
    op: 'drag', target: 'area', dx: 0, dy: -40, mouse: true, hold: 300,
    during: ['clock +50', 'state', 'tree', 'tree'],
    path: [{ dx: 0, dy: -40, over: 150, during: ['state'] }],
  };
  const expectStep = {
    op: 'drag', target: 'area', dx: 0, dy: -40, mouse: true, hold: 300,
    during: [
      'clock +50',
      { op: 'expect-state', name: 'moves', comparison: 'at-least', value: 1, line: 2 },
      { op: 'expect-tree', target: 'ghost', present: true, line: 2 },
      { op: 'expect-text', target: 'status', value: 'dragging', line: 2 },
    ],
    path: [{ dx: 0, dy: -40, over: 150, during: [{ op: 'expect-state', name: 'moves', comparison: 'at-least', value: 2, line: 2 }] }],
  };
  const a = recordSession(), b = recordSession();
  const plain = planDragStep(a.s, plainStep);
  const checked = planDragStep(b.s, expectStep);
  expect(checked.ops).toEqual(plain.ops);
  expect({ ...checked.drag, during: undefined, path: checked.drag.path.map(({ during: _, ...leg }) => leg) })
    .toEqual({ ...plain.drag, during: undefined, path: plain.drag.path.map(({ during: _, ...leg }) => leg) });
  for (const fn of [...plain.drag.during, ...plain.drag.path[0].during]) await fn();
  for (const fn of [...checked.drag.during, ...checked.drag.path[0].during]) await fn();
  expect(b.calls).toEqual(a.calls);
});

test('planDragStep and evaluateDragCheckpoints enforce bounds and name each failing leg', () => {
  const s = {};
  const exp = { op: 'expect-state', name: 'moves', comparison: 'at-least', value: 1, line: 2 };
  const layoutExp = { op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 };
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: 0, during: [exp] })).toThrow('stationary leg 1');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: 0, hold: 0, during: [layoutExp] })).toThrow('stationary leg 1');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, path: [{ dx: 0, dy: 0, during: [exp] }] })).toThrow('stationary leg 2');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, path: [{ dx: 0, dy: 0, hold: 0, during: [layoutExp] }] })).toThrow('stationary leg 2');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, during: [{ op: 'expect-focused', target: 'a', line: 2 }] })).toThrow('expect focused');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, during: [{ op: 'expect-open', target: 'a', open: true, line: 2 }] })).toThrow('expect open');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: 0, hold: 300, during: [{ op: 'expect-layout', target: 'label', dimension: 'baseline', comparison: 'at-least', value: 10, line: 2 }] })).toThrow('checkpoint 1: during does not admit expect layout baseline');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: 0, hold: 300, during: [{ op: 'expect-layout', target: 'label', dimension: 'baseline', comparison: 'equal', value: { target: 'label-at', dimension: 'baseline' }, line: 2 }] })).toThrow('checkpoint 1: during does not admit expect layout baseline');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, path: [{ dx: 0, dy: 0, hold: 200, during: [{ op: 'expect-layout', target: 'label', dimension: 'top', comparison: 'at-least', value: { target: 'label-at', dimension: 'baseline' }, line: 2 }] }] })).toThrow('checkpoint 2: during does not admit expect layout baseline');
  expect(() => planDragStep(s, { op: 'drag', target: 'a', dx: 0, dy: -40, during: Array(MAX_DURING_EXPECTS + 1).fill(exp) })).toThrow(`more than ${MAX_DURING_EXPECTS}`);
  expect(planDragStep(s, { op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [layoutExp] }).checkpoints).toHaveLength(1);
  expect(planDragStep(s, { op: 'drag', target: 'row', dx: 0, dy: -40, path: [{ dx: 0, dy: 0, hold: 200, during: [exp, layoutExp] }] }).checkpoints).toHaveLength(2);

  const { checkpoints } = planDragStep(s, {
    op: 'drag', target: 'a', dx: 0, dy: -40,
    during: ['clock +50', exp, { op: 'expect-tree', target: 'ghost', present: true, line: 2 }],
    path: [{ dx: 0, dy: -40, during: [{ op: 'expect-text', target: 'status', value: 'end', line: 2 }] }],
  });
  const bad = evaluateDragCheckpoints(checkpoints, {
    during: [
      { clock: 50 },
      { slots: { moves: 0 }, derives: {}, resources: {} },
      { nodes: [] },
      { nodes: [{ id: 1, depth: 0, type: 'Text', props: { testId: 'status', text: 'mid' } }] },
    ],
  }, comparators);
  expect(bad).toEqual([
    'checkpoint 1: moves is 0, expected >= 1',
    'checkpoint 1: expected testId "ghost" present, it was absent',
    'checkpoint 2: text of "status" is "mid", expected "end"',
  ]);
  expect(evaluateDragCheckpoints(checkpoints, { during: [] }, comparators)[0]).toContain('checkpoint 1: missing state sample');
  expect(evaluateDragCheckpoints(
    [{ checkpoint: 1, replyIndex: 0, kind: 'state', step: exp }],
    { drag: { dx: 0, dy: 0 }, during: [{ slots: { moves: 1 }, derives: {}, resources: {} }] },
    comparators,
    { to: true },
  )[0]).toContain('stationary leg');
});

test('evaluateDragCheckpoints refuses masked state operands without rejecting authored bullet literals', () => {
  const sample = {
    slots: {
      draft: '•••',
      confirm: '•••',
      visible: 'public-value',
      preview: 'dragging',
      nested: { secret: ['•••'], ok: 'plain' },
    },
    derives: {},
    resources: {},
  };
  const refusedSteps = [
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'draft', comparison: 'equal', state: 'confirm', line: 2 } },
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'draft', comparison: 'equal', value: 'hunter2', line: 2 } },
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'draft', comparison: 'not-equal', value: 'hunter2', line: 2 } },
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'visible', comparison: 'equal', state: 'draft', line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'nested', comparison: 'equal', state: 'nested', line: 2 } },
  ];
  const failures = evaluateDragCheckpoints(refusedSteps, { during: [sample] }, comparators);
  expect(failures).toHaveLength(5);
  expect(failures.slice(0, 4).every((m) => m.startsWith('checkpoint 1:'))).toBe(true);
  expect(failures[4].startsWith('checkpoint 2:')).toBe(true);
  const joined = failures.join('\n');
  expect(joined).toContain('masks password values');
  expect(joined).not.toContain('hunter2');
  expect(joined).not.toContain('public-value');
  expect(joined).not.toContain('•••');

  // Finding 3: redaction checks apply only to operands read from state, never to authored literals.
  expect(evaluateDragCheckpoints([
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'preview', comparison: 'in', value: ['dragging', '•••'], line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'nested.ok', comparison: 'equal', value: 'plain', line: 2 } },
  ], { during: [sample] }, comparators)).toEqual([]);
  const literalMismatch = evaluateDragCheckpoints([
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'visible', comparison: 'equal', value: '•••', line: 2 } },
  ], { during: [sample] }, comparators);
  expect(literalMismatch).toEqual(['checkpoint 2: visible is "public-value", expected "•••"']);
  const withRecord = { ...sample, badge: 3 };
  expect(evaluateDragCheckpoints([
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: '.badge', comparison: 'equal', value: 3, line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: '.badge', comparison: 'equal', value: 4, line: 2 } },
  ], { during: [withRecord] }, comparators)).toEqual(['checkpoint 2: state.badge is 3, expected 4']);
});

test('evaluateDragCheckpoints checks both operands for masking before formatting missing-index diagnostics', () => {
  const roles = ['•••', 'editor'];
  const sample = {
    slots: {
      roles,
      groups: [roles],
      plainGroups: [['viewer']],
      draft: '•••',
      preview: 'dragging',
      small: [1, 2, 3, 4],
      moves: 0,
    },
    derives: {},
    resources: {},
  };
  const maskedSteps = [
    // Reviewer case: missing index on the right must not print the masked left or right container.
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'roles', comparison: 'equal', state: 'groups.9', line: 2 } },
    // Mirror: missing index on the left must not print the masked container or right operand.
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'groups.9', comparison: 'equal', state: 'roles', line: 2 } },
    // Missing index on an unmasked container paired with a masked operand (both directions).
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'roles', comparison: 'equal', state: 'plainGroups.9', line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'plainGroups.9', comparison: 'equal', state: 'roles', line: 2 } },
    // Missing index or field on a masked value compared to a literal or missing root.
    { checkpoint: 3, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'groups.9', comparison: 'equal', value: 'editor', line: 2 } },
    { checkpoint: 3, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'draft.foo', comparison: 'equal', value: 'hunter2', line: 2 } },
    { checkpoint: 3, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'missingRoot', comparison: 'equal', state: 'roles', line: 2 } },
    { checkpoint: 3, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'roles', comparison: 'equal', state: 'missingRoot', line: 2 } },
  ];
  const failures = evaluateDragCheckpoints(maskedSteps, { during: [sample] }, comparators);
  expect(failures).toHaveLength(maskedSteps.length);
  for (const [i, msg] of failures.entries()) {
    expect(msg).toStartWith(`checkpoint ${maskedSteps[i].checkpoint}:`);
    expect(msg).toContain('masks password values');
    expect(msg).not.toContain('•••');
    expect(msg).not.toContain('editor');
    expect(msg).not.toContain('viewer');
    expect(msg).not.toContain('hunter2');
    expect(msg).not.toContain('it is');
  }

  // Unmasked missing-index paths still emit the standard path diagnostic once mask checks pass.
  const unmasked = evaluateDragCheckpoints([
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'preview', comparison: 'equal', state: 'plainGroups.9', line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'plainGroups.9', comparison: 'equal', state: 'preview', line: 2 } },
  ], { during: [sample] }, comparators);
  expect(unmasked).toEqual([
    'checkpoint 1: plainGroups has no field "9" (it is [["viewer"]])',
    'checkpoint 2: plainGroups has no field "9" (it is [["viewer"]])',
  ]);

  // A missing-index container past the mask-walk bound is refused before formatting on either side.
  const boundedMissing = evaluateDragCheckpoints([
    { checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'small.9', comparison: 'equal', state: 'moves', line: 2 } },
    { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'moves', comparison: 'equal', state: 'small.9', line: 2 } },
  ], { during: [sample] }, comparators, { maskWalkLimit: 4 });
  expect(boundedMissing).toEqual([
    'checkpoint 1: cannot compare state small.9 with state moves: operand exceeded 4-node mask-check bound',
    'checkpoint 2: cannot compare state moves with state small.9: operand exceeded 4-node mask-check bound',
  ]);
});

test('evaluateDragCheckpoints supports range(65536) and preserves leg number on mask-walk bound errors', () => {
  expect(MAX_MASK_WALK).toBe(16_777_216);
  const rows = Array.from({ length: 65_536 }, (_, i) => i);
  const sample = { slots: { rows, maskedTail: [...rows.slice(0, 65_535), '•••'], small: [1, 2, 3, 4], moves: 0 }, derives: {}, resources: {} };
  expect(evaluateDragCheckpoints(
    [{ checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'rows', comparison: 'equal', state: 'rows', line: 2 } }],
    { during: [sample] },
    comparators,
  )).toEqual([]);
  const tail = evaluateDragCheckpoints(
    [{ checkpoint: 1, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'maskedTail', comparison: 'equal', state: 'maskedTail', line: 2 } }],
    { during: [sample] },
    comparators,
  );
  expect(tail).toHaveLength(1);
  expect(tail[0]).toContain('checkpoint 1:');
  expect(tail[0]).toContain('masks password values');

  // Exceeding the walk bound returns a checkpoint-prefixed failure without throwing or halting later checks.
  expect(checkMasked([1, 2, 3, 4], 4)).toEqual({ masked: false, exceeded: true });
  expect(checkMasked([1, 2, 3], 4)).toEqual({ masked: false });
  const bounded = evaluateDragCheckpoints(
    [
      { checkpoint: 2, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'small', comparison: 'equal', state: 'small', line: 2 } },
      { checkpoint: 3, replyIndex: 0, kind: 'state', step: { op: 'expect-state', name: 'moves', comparison: 'at-least', value: 1, line: 2 } },
    ],
    { during: [sample] },
    comparators,
    { maskWalkLimit: 4 },
  );
  expect(bounded).toEqual([
    'checkpoint 2: cannot compare state small with state small: operand exceeded 4-node mask-check bound',
    'checkpoint 3: moves is 0, expected >= 1',
  ]);
});

test('drag-to checkpoint validation runs once inside dragTap after capability check and single reveal before down', async () => {
  const exp = { op: 'expect-state', name: 'pressed', comparison: 'equal', value: 0, line: 2 };
  const makeSession = ({ host = 'web', boxes, revealEffect, mountAfterReveal = false }) => {
    const calls = [];
    let current = boxes;
    let mounted = !mountAfterReveal;
    const carrier = {
      async reveal(id) {
        calls.push(['reveal', id]);
        if (revealEffect) {
          current = revealEffect();
          mounted = true;
          return { scrolled: true, from: [50, 850], to: [50, 150] };
        }
        return { scrolled: false };
      },
      async input(id, kind, opts) {
        calls.push(['input', id, kind, opts]);
        if (kind === 'down') return { at: [opts.x, opts.y], delivery: 'platform', clock: 0 };
        if (kind === 'move') return { at: [opts.x, opts.y], delivery: 'platform', clock: 16 };
        if (kind === 'up') return { at: [0, 0], delivery: 'platform', clock: 16 };
        return { delivery: 'platform' };
      },
    };
    const s = {
      host,
      now: 0,
      async target(name) {
        calls.push(['target', name]);
        if (name === 'scene:box') return { id: 9, entity: 'box' };
        return { id: name === 'area' ? 1 : 2 };
      },
      async find(name) {
        calls.push(['find', name]);
        if (name === 'missing') return undefined;
        if (name === 'reveal-dst') return mounted ? { id: 2 } : undefined;
        return { id: name === 'area' ? 1 : 2 };
      },
      async layout() {
        calls.push(['layout']);
        return { viewport: { w: 400, h: 400 }, nodes: current };
      },
      async state() {
        calls.push(['state']);
        return { slots: { pressed: 0 }, derives: {}, resources: {} };
      },
      async clock() { return { clock: 16 }; },
      async op(req) {
        if (req.op === 'logs') return { next: 0, lines: [] };
        return { nodes: [] };
      },
      async tagged(r) { return r; },
      async landed(r) { return r; },
    };
    Object.assign(s, sessionInput(s, { carrier, host, timing: 'agent', touch: 'agent', app: {} }));
    return { s, calls };
  };

  // Revealing the source mounts the destination at the same center: single reveal, refused before down.
  const revealMount = makeSession({
    boxes: [{ id: 1, x: 0, y: 800, w: 100, h: 100 }],
    mountAfterReveal: true,
    revealEffect: () => [{ id: 1, x: 0, y: 100, w: 100, h: 100 }, { id: 2, x: 0, y: 100, w: 100, h: 100 }],
  });
  const revealStep = { op: 'drag', target: 'area', to: 'reveal-dst', mouse: true, during: [exp] };
  const revealPlan = planDragStep(revealMount.s, revealStep);
  await expect(revealMount.s.tap('area', { drag: revealPlan.drag })).rejects.toThrow('stationary leg');
  expect(revealMount.calls.filter(([op]) => op === 'reveal')).toHaveLength(1);
  expect(revealMount.calls.some(([op]) => op === 'input')).toBe(false);

  // Linux with modifiers "Shift" and off-screen source refuses via capability check without scrolling, matching plain `during "state"`.
  const linuxPlain = makeSession({
    host: 'linux',
    boxes: [{ id: 1, x: 0, y: 800, w: 100, h: 100 }, { id: 2, x: 200, y: 100, w: 100, h: 100 }],
    revealEffect: () => [{ id: 1, x: 0, y: 100, w: 100, h: 100 }, { id: 2, x: 200, y: 100, w: 100, h: 100 }],
  });
  const linuxCheck = makeSession({
    host: 'linux',
    boxes: [{ id: 1, x: 0, y: 800, w: 100, h: 100 }, { id: 2, x: 200, y: 100, w: 100, h: 100 }],
    revealEffect: () => [{ id: 1, x: 0, y: 100, w: 100, h: 100 }, { id: 2, x: 200, y: 100, w: 100, h: 100 }],
  });
  const plainShift = planDragStep(linuxPlain.s, { op: 'drag', target: 'area', to: 'knob', modifiers: 'Shift', during: ['state'] });
  const checkShiftStep = { op: 'drag', target: 'area', to: 'knob', modifiers: 'Shift', during: [exp] };
  const checkShift = planDragStep(linuxCheck.s, checkShiftStep);
  const plainReply = await linuxPlain.s.tap('area', { drag: plainShift.drag });
  const checkReply = await linuxCheck.s.tap('area', { drag: checkShift.drag });
  expect(plainReply.delivery).toBe('unsupported');
  expect(checkReply.delivery).toBe('unsupported');
  expect(checkReply.reason).toBe(plainReply.reason);
  expect(linuxPlain.calls.some(([op]) => op === 'reveal')).toBe(false);
  expect(linuxCheck.calls.some(([op]) => op === 'reveal')).toBe(false);

  // Moving drag-to resolves once (one reveal, one find), preserves `drag.to`, and executes the exact delta.
  const moving = makeSession({
    boxes: [{ id: 1, x: 0, y: 0, w: 100, h: 100 }, { id: 2, x: 100, y: 100, w: 40, h: 40 }],
  });
  const movingStep = { op: 'drag', target: 'area', to: 'knob', mouse: true, over: 16, during: [exp] };
  const movingPlan = planDragStep(moving.s, movingStep);
  const movingReply = await moving.s.tap('area', { drag: movingPlan.drag });
  expect(movingReply.drag.dx).toBe(70);
  expect(movingReply.drag.dy).toBe(70);
  expect(movingReply.drag.to).toBe('knob');
  expect(moving.calls.filter(([op]) => op === 'reveal')).toHaveLength(1);
  expect(moving.calls.filter(([op]) => op === 'find')).toHaveLength(1);

  // Unmounted and off-screen destinations fail immediately on the single lookup before down.
  const off = makeSession({
    boxes: [{ id: 1, x: 0, y: 0, w: 100, h: 100 }, { id: 2, x: 0, y: 900, w: 40, h: 40 }],
  });
  const offStep = { op: 'drag', target: 'area', to: 'knob', mouse: true, during: [exp] };
  const offPlan = planDragStep(off.s, offStep);
  await expect(off.s.tap('area', { drag: offPlan.drag })).rejects.toThrow('off screen');
  expect(off.calls.some(([op]) => op === 'input')).toBe(false);

  const missingStep = { op: 'drag', target: 'area', to: 'missing', mouse: true, during: [exp] };
  const missingPlan = planDragStep(off.s, missingStep);
  await expect(off.s.tap('area', { drag: missingPlan.drag })).rejects.toThrow('not mounted');
  expect(off.calls.some(([op]) => op === 'input')).toBe(false);
});

test('Finding 1: failed drag-to destination lookup is never retried before down', async () => {
  const exp = { op: 'expect-state', name: 'moves', comparison: 'at-least', value: 1, line: 2 };
  const runCase = async (mode, withDuring) => {
    let finds = 0, layouts = 0;
    const inputs = [];
    const carrier = {
      async reveal() { return { scrolled: false }; },
      async input(id, kind, opts) {
        inputs.push([id, kind, opts]);
        return { at: [opts.x ?? 50, opts.y ?? 50], delivery: 'platform', clock: 0 };
      },
    };
    const s = {
      host: 'web',
      now: 0,
      async target() { return { id: 1 }; },
      async find() {
        finds++;
        if (mode === 'absent-then-mounts') return finds === 1 ? undefined : { id: 2 };
        return { id: 2 };
      },
      async layout() {
        layouts++;
        const dstBox = mode === 'offscreen-then-overlaps' && layouts === 1
          ? { id: 2, x: 0, y: 900, w: 100, h: 100 }
          : { id: 2, x: 0, y: 0, w: 100, h: 100 };
        return { viewport: { w: 400, h: 400 }, nodes: [{ id: 1, x: 0, y: 0, w: 100, h: 100 }, dstBox] };
      },
      async state() { return { slots: { moves: 0 }, derives: {}, resources: {} }; },
      async op() { return { next: 0, lines: [] }; },
      async tagged(r) { return r; },
      async landed(r) { return r; },
    };
    Object.assign(s, sessionInput(s, { carrier, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
    const step = { op: 'drag', target: 'area', to: 'dst', mouse: true, ...(withDuring ? { during: [exp] } : {}) };
    const plan = planDragStep(s, step);
    try {
      const reply = await s.tap('area', { drag: plan.drag });
      return { ok: true, finds, inputs, reply };
    } catch (error) {
      return { ok: false, finds, inputs, error: error.message };
    }
  };
  for (const mode of ['absent-then-mounts', 'offscreen-then-overlaps']) {
    const plain = await runCase(mode, false);
    const checked = await runCase(mode, true);
    expect(plain.ok).toBe(false);
    expect(checked).toEqual(plain);
    expect(checked.finds).toBe(1);
    expect(checked.inputs).toEqual([]);
  }
});

test('Finding 2: partTap starts drags at the aimed part and forwards during replies', async () => {
  const inputs = [];
  const nodes = [{ id: 1, depth: 0, type: 'Column', props: { testId: 'hatched-badge' } }];
  const carrier = {
    host: 'web', browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
    async ask(req) {
      if (req.op === 'tree') return { nodes };
      if (req.op === 'layout') return { viewport: { w: 400, h: 400 }, nodes: [{ id: 1, x: 20, y: 160, w: 80, h: 40 }] };
      if (req.op === 'clock') return { clock: 16 };
      if (req.op === 'tap' && req.part === 'seal' && req.aim) return { aimed: { at: [60, 20], token: 'tok' } };
      if (req.op === 'tap' && req.part === 'seal' && req.landed === 'tok') return { tapped: 1, part: 'seal', delivery: 'platform', landed: 'part' };
      return { next: 0, lines: [] };
    },
    async reveal() { return { scrolled: false }; },
    async input(id, kind, opts) {
      inputs.push([id, kind, opts]);
      return { at: [opts.x ?? 0, opts.y ?? 0], delivery: 'platform', clock: 0 };
    },
  };
  const s = await open({ reuse: carrier });
  s.tagged = async (r) => r;
  s.landed = async (r) => r;
  const step = {
    op: 'drag',
    target: 'hatched-badge/seal',
    dx: 40,
    dy: -30,
    mouse: true,
    over: 16,
    during: [{ op: 'expect-tree', target: 'hatched-badge', present: true, line: 2 }],
  };
  const plan = planDragStep(s, step);
  const reply = await s.tap(step.target, { drag: plan.drag });
  expect(inputs[0]).toEqual([1, 'down', { x: 80, y: 180, mouse: true }]);
  expect(reply.landed).toBe('part');
  expect(reply.drag).toMatchObject({ dx: 40, dy: -30, mouse: true });
  expect(reply.during).toHaveLength(1);
  expect(evaluateDragCheckpoints(plan.checkpoints, reply, comparators)).toEqual([]);
});

test('Finding 4: fixture directory allocation creates missing parent directories recursively', () => {
  const scratch = allocateFixtureDir(join(ROOT, 'target'), 'drag-parent-check-');
  const nestedParent = join(scratch, 'missing/nested');
  try {
    expect(existsSync(nestedParent)).toBe(false);
    const dir = allocateFixtureDir(nestedParent, 'drag-during-');
    expect(existsSync(dir)).toBe(true);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

const DIFF_APP = `component App
  state events: string[] = []
  state moves = 0
  state dragging = false
  state gen = 0
  state preview = "dragging"
  action onDown(e: PointerEvent)
    events = events.concat([\`down:\${round(e.clientX)},\${round(e.clientY)}\`])
    dragging = true
  action onMove(e: PointerEvent)
    moves = moves + 1
    events = events.concat([\`move:\${round(e.clientX)},\${round(e.clientY)}\`])
  action onUp(e: PointerEvent)
    events = events.concat([\`up:\${round(e.clientX)},\${round(e.clientY)}\`])
    dragging = false
  action onCancel(e: PointerEvent)
    events = events.concat(["cancel"])
    dragging = false
  action onCoverDown(e: PointerEvent)
    events = events.concat([\`cover-down:\${round(e.clientX)},\${round(e.clientY)}\`])
  action onCoverUp(e: PointerEvent)
    events = events.concat([\`cover-up:\${round(e.clientX)},\${round(e.clientY)}\`])
  action reset
    events = []
    moves = 0
    dragging = false
    gen = gen + 1
  view
    box width=400 height=400 position="relative" user-select="none" testId="root"
      box width=400 height=400 position="relative" pointerdown=onDown pointermove=onMove pointerup=onUp pointercancel=onCancel touch-action="none" testId="board"
        box position="absolute" left=20 top=20 width=60 height=60 background-color="#ef4444" testId="src"
        box position="absolute" left=200 top=120 width=60 height=60 background-color="#3b82f6" testId="dst"
        box position="absolute" left=120 top=240 width=80 height=60 background-color="#14b8a6" testId="dst2"
        box position="absolute" left=260 top=240 width=60 height=60 background-color="#8b5cf6" testId="covered-dst"
        column position="absolute" left=260 top=240 width=60 height=60 hatch="badge" testId="covered-badge"
        column position="absolute" left=20 top=160 width=80 height=40 background-color="#f59e0b" hatch="badge" testId="hatched-badge"
        if gen % 2 == 0
          scroll position="absolute" left=20 top=310 width=140 height=70 testId="scroller"
            column
              box width=140 height=220
              box width=60 height=40 background-color="#22c55e" testId="scroll-src"
              box width=140 height=220
        else
          scroll position="absolute" left=20 top=310 width=140 height=70 testId="scroller"
            column
              box width=140 height=220
              box width=60 height=40 background-color="#22c55e" testId="scroll-src"
              box width=140 height=220
        box position="absolute" left=20 top=700 width=60 height=60 background-color="#f97316" testId="offscreen-dst"
        if dragging
          text "dragging" position="absolute" left=120 top=10 testId="status"
          box position="absolute" left=190 top=10 width=10 height=10 background-color="#84cc16" testId="ghost"
      box position="absolute" left=250 top=230 width=80 height=80 background-color="#6b7280" pointerdown=onCoverDown pointerup=onCoverUp touch-action="none" testId="cover"
      button position="absolute" left=340 top=10 width=50 height=30 press=reset testId="reset"
        text "R"
`;

const DIFF_WEB_HATCH = `export const abi = 1;
export const roster = {};
export function element(e) {
  if (e.hatch !== 'badge') return;
  let seal = e.element.querySelector('[data-fixture-seal]');
  if (!seal) {
    seal = document.createElement('div');
    seal.setAttribute('data-fixture-seal', '');
    seal.setAttribute('role', 'button');
    seal.setAttribute('aria-label', 'Seal');
    seal.style.cssText = 'position:absolute;left:50px;top:10px;width:20px;height:20px;background:#fff;touch-action:none';
    e.element.append(seal);
    e.owns(seal, 'seal');
    e.parts = [{ id: 'seal', element: seal, role: 'button', label: 'Seal' }];
  }
}
`;

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function generateDifferentialCases() {
  const rand = mulberry32(0x1766);
  const int = (lo, hi) => lo + Math.floor(rand() * (hi - lo + 1));
  const checkMoves = (n) => ({ op: 'expect-state', name: 'moves', comparison: 'at-least', value: n, line: 2 });
  const checkGhost = { op: 'expect-tree', target: 'ghost', present: true, line: 2 };
  const checkStatus = { op: 'expect-text', target: 'status', value: 'dragging', line: 2 };
  const checkBadge = { op: 'expect-tree', target: 'hatched-badge', present: true, line: 2 };
  const checkLiteralBullets = { op: 'expect-state', name: 'preview', comparison: 'in', value: ['dragging', '•••'], line: 2 };
  const delivered = (samples) => ({
    web: { kind: 'delivered', delivery: 'platform', samples },
    linux: { kind: 'delivered', delivery: 'presenter', samples },
  });
  const linuxNoPart = { kind: 'unsupported', match: /no real pointer carrier for a part/ };
  const partDelivered = (samples) => ({
    web: { kind: 'delivered', delivery: 'platform', landed: 'part', samples },
    linux: linuxNoPart,
  });
  const partRefused = (match) => ({
    web: { kind: 'refused', match },
    linux: linuxNoPart,
  });
  const refused = (match) => ({
    web: { kind: 'refused', match },
    linux: { kind: 'refused', match },
  });

  const cases = [
    // Element to element (including reveal-before-resolve).
    { name: 'elem-to-elem src->dst', target: 'src', to: 'dst', mouse: true, over: 32, during: [checkMoves(1), checkGhost, checkStatus, checkLiteralBullets], expected: delivered(4) },
    { name: 'elem-to-elem src->dst2 with from', target: 'src', to: 'dst2', from: [int(8, 50), int(8, 50)], mouse: true, over: 32, during: [checkMoves(1), checkGhost], expected: delivered(2) },
    { name: 'elem-to-elem scroll-src->dst (reveal first)', target: 'scroll-src', to: 'dst', mouse: true, over: 32, during: [checkMoves(1), checkGhost], expected: delivered(2) },
    // To a point (`drag to ... at x y` and relative 1..3 waypoints).
    { name: 'to-point src->dst at generated point', target: 'src', to: 'dst', at: [int(6, 54), int(6, 54)], mouse: true, over: 32, during: [checkMoves(1), checkStatus], expected: delivered(2) },
    { name: 'to-point src->dst2 at generated point', target: 'src', to: 'dst2', from: [int(10, 50), int(10, 50)], at: [int(6, 74), int(6, 54)], mouse: true, over: 32, during: [checkMoves(1), checkGhost], expected: delivered(2) },
    // Named part (Finding 2 named cases).
    { name: 'part hatched-badge/seal 1-waypoint', target: 'hatched-badge/seal', dx: 40, dy: -30, mouse: true, over: 32, during: [checkBadge, checkMoves(1), checkStatus], expected: partDelivered(3) },
    { name: 'part hatched-badge/seal touch 1-waypoint', target: 'hatched-badge/seal', dx: 40, dy: -30, over: 32, during: [checkBadge, checkMoves(1), checkStatus], expected: partDelivered(3) },
    { name: 'part hatched-badge/seal 2-waypoint', target: 'hatched-badge/seal', dx: 30, dy: -20, mouse: true, over: 32, during: [checkBadge, checkMoves(1)], path: [{ dx: 30, dy: 25, over: 32, during: [checkBadge, checkMoves(2)] }], expected: partDelivered(4) },
    { name: 'part hatched-badge/seal 3-waypoint', target: 'hatched-badge/seal', dx: 25, dy: -20, mouse: true, over: 16, during: [checkBadge, checkMoves(1)], path: [{ dx: 25, dy: 20, over: 16, during: [checkBadge, checkMoves(2)] }, { dx: 20, dy: -15, over: 16, during: [checkBadge, checkMoves(3)] }], expected: partDelivered(6) },
    { name: 'part hatched-badge/seal drag-to dst', target: 'hatched-badge/seal', to: 'dst', mouse: true, over: 32, during: [checkBadge, checkMoves(1)], expected: partDelivered(2) },
    { name: 'part hatched-badge/seal drag-to dst at point', target: 'hatched-badge/seal', to: 'dst', at: [12, 18], mouse: true, over: 32, during: [checkBadge, checkMoves(1)], expected: partDelivered(2) },
    { name: 'part hatched-badge/seal drag-to absent', target: 'hatched-badge/seal', to: 'missing', mouse: true, over: 32, during: [checkBadge], expected: partRefused(/drag to: missing is not mounted/) },
    { name: 'part hatched-badge/seal drag-to offscreen', target: 'hatched-badge/seal', to: 'offscreen-dst', mouse: true, over: 32, during: [checkBadge], expected: partRefused(/drag to: offscreen-dst is off screen/) },
    { name: 'part absent hatched-badge/nope', target: 'hatched-badge/nope', dx: 20, dy: 20, mouse: true, over: 32, during: [checkBadge], expected: partRefused(/part nope:.*no live part/) },
    { name: 'part covered covered-badge/seal', target: 'covered-badge/seal', dx: -20, dy: -20, mouse: true, over: 32, during: [checkBadge], expected: partRefused(/part seal: covered/) },
    { name: 'touch drag src->dst', target: 'src', to: 'dst', over: 32, during: [checkMoves(1), checkGhost], expected: delivered(2) },
    // Absent, off-screen, and covered destinations.
    { name: 'absent destination', target: 'src', to: 'missing', mouse: true, over: 32, during: [checkMoves(1)], expected: refused(/drag to: missing is not mounted/) },
    { name: 'absent destination with at', target: 'src', to: 'missing', at: [10, 10], mouse: true, over: 32, during: [checkMoves(1)], expected: refused(/drag to: missing is not mounted/) },
    { name: 'offscreen destination', target: 'src', to: 'offscreen-dst', mouse: true, over: 32, during: [checkMoves(1)], expected: refused(/drag to: offscreen-dst is off screen/) },
    { name: 'offscreen destination with at', target: 'src', to: 'offscreen-dst', at: [10, 10], mouse: true, over: 32, during: [checkMoves(1)], expected: refused(/drag to: offscreen-dst is off screen/) },
    { name: 'covered destination', target: 'src', to: 'covered-dst', mouse: true, over: 32, during: [checkMoves(1), checkGhost], expected: delivered(2) },
    { name: 'covered destination at point', target: 'src', to: 'covered-dst', at: [int(8, 52), int(8, 52)], mouse: true, over: 32, during: [checkMoves(1), checkStatus], expected: delivered(2) },
    // Refusals before input (viewport bounds and host modifier gap).
    { name: 'refusal leaves viewport', target: 'src', dx: 500, dy: 0, mouse: true, over: 32, during: [checkMoves(1)], expected: refused(/leaves the viewport/) },
    { name: 'modifiers Shift', target: 'src', to: 'dst', mouse: true, modifiers: 'Shift', over: 32, during: [checkMoves(1)], expected: { web: { kind: 'delivered', delivery: 'platform', samples: 1 }, linux: { kind: 'unsupported', match: /does not carry modifiers/ } } },
  ];

  // Generated 1-, 2-, and 3-waypoint drags staying inside the 400×400 viewport.
  for (let waypoints = 1; waypoints <= 3; waypoints++) {
    for (let sample = 0; sample < 2; sample++) {
      let x = 50, y = 50;
      const legs = [];
      for (let w = 0; w < waypoints; w++) {
        const nx = int(40, 320), ny = int(40, 290);
        const dx = nx === x ? 24 : nx - x;
        const dy = ny === y ? 18 : ny - y;
        x += dx;
        y += dy;
        legs.push({
          dx,
          dy,
          over: 16 * int(1, 2),
          hold: int(0, 1) * 16,
          during: w === 0 ? [checkMoves(1), checkGhost] : [checkMoves(w + 1), checkStatus],
        });
      }
      const [first, ...rest] = legs;
      cases.push({
        name: `generated ${waypoints}-waypoint #${sample + 1}`,
        target: 'src',
        mouse: true,
        ...first,
        ...(rest.length ? { path: rest } : {}),
        expected: delivered(waypoints * 2),
      });
    }
  }
  return cases;
}

function normalizeReply(reply, remounted = false) {
  if (!reply) return reply;
  return {
    delivery: reply.delivery,
    reason: reply.reason,
    target: reply.target,
    tapped: remounted ? typeof reply.tapped : reply.tapped,
    part: reply.part,
    landed: reply.landed,
    drag: reply.drag,
    at: reply.at,
    lifted: reply.lifted,
    scrolled: reply.scrolled,
  };
}

async function runDifferentialPair(s, spec, host) {
  const want = spec.expected?.[host];
  expect(want, `${spec.name}: missing expected outcome for host ${host}`).toBeDefined();
  const { expected: _, name: __, ...dragSpec } = spec;
  const plainStep = {
    op: 'drag',
    ...dragSpec,
    during: undefined,
    ...(dragSpec.path ? { path: dragSpec.path.map(({ during: _, ...leg }) => leg) } : {}),
  };
  const checkedStep = { op: 'drag', ...dragSpec };

  const execute = async (step) => {
    await s.tap('reset');
    const plan = planDragStep(s, step);
    try {
      const reply = await s.tap(step.target, { drag: plan.drag });
      const events = (await s.state()).slots.events;
      return { ok: true, reply, events, checkpoints: plan.checkpoints };
    } catch (error) {
      const events = (await s.state()).slots.events;
      return { ok: false, error: error.message, events, checkpoints: plan.checkpoints };
    }
  };

  const plain = await execute(plainStep);
  const checked = await execute(checkedStep);
  expect(checked.ok, `${spec.name}: ok mismatch (plain=${JSON.stringify(plain)}, checked=${JSON.stringify(checked)})`).toBe(plain.ok);
  expect(checked.events, `${spec.name}: delivered input events diverged`).toEqual(plain.events);

  if (want.kind === 'refused') {
    expect(plain.ok, `${spec.name}: expected refusal on ${host}, got ${JSON.stringify(plain.reply)}`).toBe(false);
    expect(plain.error, `${spec.name}: unexpected refusal text on ${host}`).toMatch(want.match);
    expect(checked.error, `${spec.name}: refusal text diverged`).toBe(plain.error);
    expect(plain.events, `${spec.name}: refusal sent pointer input on ${host}`).toEqual([]);
    return;
  }

  expect(plain.ok, `${spec.name}: unexpected refusal on ${host}: ${plain.error}`).toBe(true);
  const remounted = spec.target === 'scroll-src';
  expect(normalizeReply(checked.reply, remounted), `${spec.name}: reply fields diverged`).toEqual(normalizeReply(plain.reply, remounted));

  if (want.kind === 'unsupported') {
    expect(plain.reply.delivery, `${spec.name}: expected unsupported on ${host}`).toBe('unsupported');
    expect(plain.reply.reason, `${spec.name}: unexpected unsupported reason on ${host}`).toMatch(want.match);
    expect(plain.events, `${spec.name}: unsupported drag sent pointer input on ${host}`).toEqual([]);
    return;
  }

  expect(want.kind, `${spec.name}: unknown expected kind ${want.kind}`).toBe('delivered');
  expect(plain.reply.delivery, `${spec.name}: unexpected delivery on ${host}`).toBe(want.delivery);
  if (want.landed) expect(plain.reply.landed, `${spec.name}: unexpected landing on ${host}`).toBe(want.landed);
  expect(plain.events.length, `${spec.name}: expected delivered input events on ${host}`).toBeGreaterThan(0);
  expect(plain.events[0], `${spec.name}: expected pointerdown first on ${host}`).toMatch(/^down:/);
  expect(plain.events.at(-1), `${spec.name}: expected pointerup last on ${host}`).toMatch(/^up:/);
  expect(checked.checkpoints, `${spec.name}: planned checkpoint count mismatch`).toHaveLength(want.samples);
  expect(Array.isArray(checked.reply.during), `${spec.name}: missing during replies`).toBe(true);
  expect(checked.reply.during, `${spec.name}: checkpoint sample count mismatch`).toHaveLength(want.samples);
  const failures = evaluateDragCheckpoints(checked.checkpoints, checked.reply, comparators, { to: spec.to != null });
  expect(failures, `${spec.name}: checkpoint failures`).toEqual([]);
}

test('differential cases reject a session that refuses every drag', async () => {
  const cases = generateDifferentialCases();
  const refusingSessions = [
    {
      name: 'throws on every drag',
      async tap(target, opts) { if (opts?.drag) throw new Error('refused'); return { delivery: 'platform' }; },
      async state() { return { slots: { events: [] }, derives: {}, resources: {} }; },
    },
    {
      name: 'returns unsupported on every drag',
      async tap(target, opts) { if (opts?.drag) return { delivery: 'unsupported', reason: 'refused' }; return { delivery: 'platform' }; },
      async state() { return { slots: { events: [] }, derives: {}, resources: {} }; },
    },
  ];
  for (const session of refusingSessions) {
    for (const host of ['web', 'linux']) {
      for (const spec of cases) {
        let failed = false;
        try {
          await runDifferentialPair(session, spec, host);
        } catch {
          failed = true;
        }
        expect(failed, `${spec.name} on ${host} passed vacuously when session ${session.name}`).toBe(true);
      }
    }
  }
});

function buildDiffFixture() {
  const dir = allocateFixtureDir(join(ROOT, 'target'), 'drag-diff-');
  mkdirSync(join(dir, 'modules/web'), { recursive: true });
  writeFileSync(join(dir, 'app.contract'), DIFF_APP);
  writeFileSync(join(dir, 'modules/web/index.js'), DIFF_WEB_HATCH);
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'DragDiffTest',
    app: { name: 'DragDiffTest', id: 'com.exact.carousel' },
    hatches: { badge: ['web'] },
  }));
  return dir;
}

async function openLinuxWithPlan(plan) {
  const opts = { host: 'linux', app: 'carousel', plan, size: [400, 400] };
  try {
    return await open(opts);
  } catch (error) {
    if (!error?.missingBuild && !/linux build is stale/.test(error?.message ?? '')) throw error;
    const built = spawnSync(process.execPath, ['scripts/build-linux.mjs', 'carousel'], {
      cwd: ROOT,
      env: process.env,
      encoding: 'utf8',
      timeout: 300_000,
    });
    expect(built.status, built.stderr + built.stdout).toBe(0);
    return open(opts);
  }
}

engineTest.chromium('differential on web: drags with and without during deliver identical input events, refusals, and replies', async () => {
  const dir = buildDiffFixture();
  let s;
  try {
    const built = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none'], {
      cwd: ROOT,
      env: { ...process.env, EXACT_APP_DIR: dir },
      encoding: 'utf8',
    });
    expect(built.status, built.stderr + built.stdout).toBe(0);
    s = await open({ host: 'web', app: dir, size: [400, 400] });
    for (const spec of generateDifferentialCases()) {
      await runDifferentialPair(s, spec, 'web');
    }
    // Named Finding 2 check: the part drag starts on `seal` (80, 180), not badge center (60, 180), and fails naming checkpoint 1 on wrong expectation.
    await s.tap('reset');
    const badPart = planDragStep(s, {
      op: 'drag',
      target: 'hatched-badge/seal',
      dx: 40,
      dy: -30,
      mouse: true,
      over: 32,
      during: [{ op: 'expect-state', name: 'moves', comparison: 'at-least', value: 9999, line: 2 }],
    });
    const partReply = await s.tap('hatched-badge/seal', { drag: badPart.drag });
    const partEvents = (await s.state()).slots.events;
    expect(partReply.landed).toBe('part');
    expect(partEvents[0]).toBe('down:80,180');
    expect(evaluateDragCheckpoints(badPart.checkpoints, partReply, comparators)[0]).toContain('checkpoint 1: moves is');
  } finally {
    await s?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);

test('differential on native Linux: drags with and without during deliver identical input events, refusals, and replies', async () => {
  const dir = buildDiffFixture();
  const plan = join(dir, 'app.plan');
  let s;
  try {
    const tool = contractTool();
    expect(tool, 'contract compiler is required').not.toBeNull();
    const compiled = spawnSync(tool.cmd, [...tool.pre, 'build', join(dir, 'app.contract'), '-o', plan], {
      cwd: ROOT,
      env: tool.env,
      encoding: 'utf8',
    });
    expect(compiled.status, compiled.stderr + compiled.stdout).toBe(0);
    s = await openLinuxWithPlan(plan);
    for (const spec of generateDifferentialCases()) {
      await runDifferentialPair(s, spec, 'linux');
    }
  } finally {
    await s?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 300_000);

engineTest.chromium('authored drag checkpoints assert held state on web and fail naming the leg', async () => {
  const dir = allocateFixtureDir(join(ROOT, 'target'), 'drag-during-');
  const app = join(dir, 'app.contract');
  const file = join(dir, 'app.test.contract');
  try {
    writeFileSync(app, `component App
  state y = 0
  state moves = 0
  state pressed = 0
  state ups = 0
  state dragging = false
  state revealMounted = false
  state rows: number[] = []
  state draft = "alpha-secret"
  state confirm = "beta-secret"
  state publicText = "visible-note"
  action down(e: PointerEvent)
    pressed = pressed + 1
    y = e.clientY
    dragging = true
  action move(e: PointerEvent)
    moves = moves + 1
    y = e.clientY
  action up(e: PointerEvent)
    ups = ups + 1
    y = e.clientY
    dragging = false
  action holdOnly(e: PointerEvent)
    y = e.clientY
  action onScroll(scrollLeft: number, scrollTop: number)
    if scrollTop > 0
      revealMounted = true
  action fillRows
    rows = range(65536)
  view
    column
      column width=400 height=400 padding=100 pointerdown=down pointermove=move pointerup=up touch-action="none" testId="area"
        column width=40 height=40 background-color="red" pointerdown=holdOnly touch-action="none" testId="knob"
        column width=80 height=40 position="relative" background-color="#f59e0b" hatch="badge" testId="hatched-badge"
        if dragging
          text "dragging" testId="status"
          box width=20 height=20 background-color="blue" testId="ghost"
      input type="password" value=draft aria-label="Draft password" testId="pw-draft"
      input type="password" value=confirm aria-label="Confirm password" testId="pw-confirm"
      button press=fillRows testId="fill-rows"
        text "Fill rows"
      scroll width=200 height=200 scroll=onScroll testId="scroller"
        column
          box width=200 height=600
          box width=100 height=100 background-color="green" pointerdown=down pointerup=up touch-action="none" testId="scroll-src"
            if revealMounted
              box width=100 height=100 background-color="orange" testId="reveal-dst"
          box width=200 height=600
`);
    writeFileSync(file, `test "held preview passes across waypoints"
  tap "area" drag 0 -40 mouse hold 300 during "expect state moves >= 1" "expect tree has \\"ghost\\"" "expect text \\"status\\" == \\"dragging\\"" then 0 -40 over 150 during "expect state moves >= 2" "expect text \\"status\\" == \\"dragging\\""
  expect tree missing "ghost"
  expect state y >= 0

test "down-only knob fails checkpoint 1"
  tap "knob" drag 0 -40 mouse hold 300 during "expect state moves >= 1"

test "wrong second waypoint fails checkpoint 2"
  tap "area" drag 0 -40 mouse hold 300 during "expect state moves >= 1" then 0 -40 over 150 during "expect state moves >= 9999"

test "masked password state comparisons are refused without printing values"
  tap "area" drag 0 -40 mouse hold 300 during "expect state draft == state confirm" "expect state draft == \\"alpha-secret\\"" "expect state draft != \\"alpha-secret\\"" then 0 -40 over 150 during "expect state publicText == state draft" "expect state publicText == \\"visible-note\\""

test "stationary drag to is refused before sending pointer input"
  tap "area" drag to "area" mouse during "expect state pressed == 0"
  expect state pressed == 0

test "moving drag to passes checkpoint"
  tap "area" drag to "knob" mouse hold 300 during "expect state moves >= 1"

test "reveal-mounted stationary drag to is refused before down and up"
  tap "scroll-src" drag to "reveal-dst" mouse during "expect state pressed == 0"

test "range(65536) state passes checkpoint comparison"
  tap "fill-rows"
  tap "area" drag 0 -40 mouse hold 300 during "expect state rows == state rows"

test "authored bullet literals and named parts pass checkpoints"
  tap "hatched-badge/seal" drag 0 -40 mouse hold 300 during "expect tree has \\"hatched-badge\\"" "expect state publicText in \\"visible-note\\" \\"•••\\""
`);
    mkdirSync(join(dir, 'modules/web'), { recursive: true });
    writeFileSync(join(dir, 'modules/web/index.js'), DIFF_WEB_HATCH);
    writeFileSync(join(dir, 'app.json'), JSON.stringify({
      name: 'DragDuringTest',
      app: { name: 'DragDuringTest', id: 'dev.exact.dragduringtest' },
      hatches: { badge: ['web'] },
    }));
    const built = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none'], {
      cwd: ROOT,
      env: { ...process.env, EXACT_APP_DIR: dir },
      encoding: 'utf8',
    });
    expect(built.status, built.stderr + built.stdout).toBe(0);
    const result = await runTests({
      host: 'web',
      file,
      app: dir,
      atEnd: async (s) => {
        const { pressed, ups, revealMounted } = (await s.state()).slots;
        return { pressed, ups, revealMounted };
      },
    });
    expect(result.results[0].failures).toEqual([]);
    expect(result.results[1].failures.join('\n')).toContain('checkpoint 1: moves is 0, expected >= 1');
    expect(result.results[2].failures.join('\n')).toContain('checkpoint 2: moves is');
    const maskedFailures = result.results[3].failures;
    expect(maskedFailures).toHaveLength(4);
    expect(maskedFailures[0]).toContain('checkpoint 1:');
    expect(maskedFailures[1]).toContain('checkpoint 1:');
    expect(maskedFailures[2]).toContain('checkpoint 1:');
    expect(maskedFailures[3]).toContain('checkpoint 2:');
    const maskedText = maskedFailures.join('\n');
    expect(maskedText).toContain('mask');
    expect(maskedText).not.toContain('alpha-secret');
    expect(maskedText).not.toContain('beta-secret');
    expect(maskedText).not.toContain('visible-note');
    expect(maskedText).not.toContain('•••');
    expect(result.results[4].failures).toHaveLength(1);
    expect(result.results[4].failures[0]).toContain('checkpoint 1:');
    expect(result.results[4].failures[0]).toContain('stationary leg');
    expect(result.results[4].end.pressed).toBe(0);
    expect(result.results[5].failures).toEqual([]);
    expect(result.results[5].end.pressed).toBe(1);
    expect(result.results[6].failures).toHaveLength(1);
    expect(result.results[6].failures[0]).toContain('checkpoint 1:');
    expect(result.results[6].failures[0]).toContain('stationary leg');
    expect(result.results[6].end).toEqual({ pressed: 0, ups: 0, revealMounted: true });
    expect(result.results[7].failures).toEqual([]);
    expect(result.results[8].failures).toEqual([]);
    expect(result.passed).toBe(4);
    expect(result.failed).toBe(5);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);

test('expect layout checkpoints resolve targeted reads, preflight post-reveal before down, and match layoutExpectation', async () => {
  const makeSession = ({ tree, spaces, onDown, onLayoutSnapshot, onLayoutTargets, revealEffect, generation = 1, epoch = 1, incarnation = 1 }) => {
    const calls = [];
    let currentTree = tree;
    let currentSpaces = spaces;
    let currentGeneration = generation;
    let currentEpoch = epoch;
    let currentIncarnation = incarnation;
    const detailFor = (id, snapSpaces = currentSpaces, snapTree = currentTree, snapTags = { generation: currentGeneration, epoch: currentEpoch, incarnation: currentIncarnation }) => {
      const sp = snapSpaces[id];
      if (sp?.error) return { error: sp.error };
      const n = snapTree.find((node) => node.id === id);
      return {
        generation: sp?.generation !== undefined ? sp.generation : snapTags.generation,
        epoch: sp?.epoch !== undefined ? sp.epoch : snapTags.epoch,
        incarnation: sp?.incarnation !== undefined ? sp.incarnation : snapTags.incarnation,
        id: sp?.replyId ?? id,
        ...(sp?.omitType ? {} : { type: sp?.type !== undefined ? sp.type : (n?.type ?? 'Box') }),
        props: sp?.props !== undefined ? sp.props : (n?.props ?? {}),
        space: sp ?? null,
      };
    };
    const resolveTargetIds = (snapTree, targets) => {
      const ids = [], seenTargets = new Set(), seenIds = new Set();
      for (const target of targets) {
        if (seenTargets.has(target)) continue;
        seenTargets.add(target);
        const matches = snapTree.filter((n) => n?.props?.testId === target);
        const active = matches.filter((n) => !n.inactive);
        const candidates = active.length ? active : matches;
        if (candidates.length !== 1 || candidates[0].unshown || seenIds.has(candidates[0].id)) continue;
        seenIds.add(candidates[0].id);
        ids.push(candidates[0].id);
      }
      return ids;
    };
    const carrier = {
      async reveal(id) {
        calls.push(['reveal', id]);
        if (revealEffect) {
          ({ tree: currentTree, spaces: currentSpaces } = revealEffect());
          return { scrolled: true, from: [50, 850], to: [50, 150] };
        }
        return { scrolled: false };
      },
      async input(id, kind, opts) {
        calls.push(['input', id, kind]);
        if (kind === 'down') {
          if (onDown) ({ tree: currentTree, spaces: currentSpaces, incarnation: currentIncarnation = currentIncarnation } = onDown());
          return { at: [opts.x, opts.y], delivery: 'platform', clock: 0 };
        }
        if (kind === 'hold' || kind === 'move') return { at: [50, 50], delivery: 'platform', clock: 300 };
        if (kind === 'up' || kind === 'cancel') return { at: [50, 50], delivery: 'platform', clock: 600 };
        throw new Error(`unexpected input ${kind}`);
      },
    };
    const s = {
      host: 'web',
      now: 0,
      contact: null,
      held: null,
      async op(req) {
        calls.push(['op', req.op, req.targets ?? req.id ?? null]);
        if (req.op === 'logs') return { next: 0, lines: [] };
        if (req.op === 'layout' && Array.isArray(req.targets)) {
          const override = onLayoutTargets ? onLayoutTargets(req.targets, { tree: currentTree, spaces: currentSpaces, calls }) : null;
          const snapTree = override?.tree ?? currentTree;
          const snapSpaces = override?.spaces ?? (onLayoutSnapshot ? onLayoutSnapshot(req.targets, currentSpaces) : currentSpaces);
          const ids = resolveTargetIds(snapTree, req.targets);
          for (const id of ids) {
            if (snapSpaces[id]?.throwError) throw snapSpaces[id].throwError;
          }
          const snapTags = {
            generation: override?.generation ?? currentGeneration,
            epoch: override?.epoch ?? currentEpoch,
            incarnation: override?.incarnation ?? currentIncarnation,
          };
          return {
            ...snapTags,
            tree: snapTree,
            ids,
            details: ids.map((id) => detailFor(id, snapSpaces, snapTree, snapTags)),
          };
        }
        throw new Error(`unexpected op ${req.op}`);
      },
      async tree() {
        calls.push(['tree']);
        return { generation: currentGeneration, epoch: currentEpoch, incarnation: currentIncarnation, nodes: currentTree };
      },
      async target(name) {
        calls.push(['target', name]);
        const matches = currentTree.filter((n) => n.props?.testId === name);
        const hit = matches.find((m) => !m.inactive) ?? matches[0];
        return { id: hit.id };
      },
      async find(target) {
        calls.push(['find', target]);
        const matches = currentTree.filter((n) => n.props?.testId === target);
        return matches.find((m) => !m.inactive) ?? matches[0];
      },
      async layout(id) {
        calls.push(['layout', id ?? null]);
        if (id == null) {
          return {
            viewport: { w: 400, h: 600 },
            nodes: Object.entries(currentSpaces)
              .filter(([, sp]) => sp?.viewport)
              .map(([k, sp]) => ({ id: Number(k), ...sp.viewport })),
          };
        }
        const sp = currentSpaces[id];
        if (sp?.throwError) throw sp.throwError;
        if (sp?.error) return { error: sp.error };
        return {
          incarnation: sp?.incarnation ?? currentIncarnation,
          node: detailFor(id),
        };
      },
      async tagged(r) { return r; },
      async landed(r) { return r; },
      async clock() { return { clock: 300 }; },
    };
    Object.assign(s, sessionInput(s, { carrier, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
    return { s, calls };
  };

  const baseTree = [
    { id: 1, type: 'Button', props: { testId: 'row' } },
    { id: 2, type: 'Box', props: { testId: 'row-at' } },
    { id: 3, type: 'Text', props: { testId: 'label' } },
    { id: 4, type: 'Box', props: { testId: 'covered' }, inactive: true },
    { id: 5, type: 'Box', props: { testId: 'covered' } },
    { id: 6, type: 'Box', props: { testId: 'dup' } },
    { id: 7, type: 'Box', props: { testId: 'dup' } },
    { id: 8, type: 'Box', props: { testId: 'unshown' }, unshown: 'omitted by the navigation bar' },
    { id: 9, type: 'Box', props: { testId: 'unavail' } },
    { id: 10, type: 'Box', props: { testId: 'boxless' } },
    { id: 11, type: 'Box', props: { testId: 'null-rect' } },
    { id: 12, type: 'Text', props: { testId: 'stale-run' } },
  ];
  const baseSpaces = {
    1: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
    2: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
    3: { viewport: { x: 20, y: 80, w: 120, h: 20 }, baseline: 94.5 },
    4: { viewport: { x: 0, y: 300, w: 100, h: 40 } },
    5: { viewport: { x: 0, y: 100, w: 100, h: 40 } },
    6: { viewport: { x: 0, y: 10, w: 40, h: 20 } },
    7: { viewport: { x: 0, y: 40, w: 40, h: 20 } },
    9: { unavailable: 'native swipe action is not revealed' },
    10: {},
    11: { viewport: { x: null, y: 20, w: 120, h: 40 } },
    12: { throwError: Object.assign(new Error('layout: stale node #12'), { reply: { error: 'stale node #12' } }) },
  };

  // Held stationary press: preflight passes, pointerdown translates row by +6, checkpoint passes.
  const held = makeSession({
    tree: baseTree,
    spaces: baseSpaces,
    onDown: () => ({
      tree: baseTree,
      spaces: { ...baseSpaces, 1: { viewport: { x: 20, y: 26, w: 120, h: 40 } }, 3: { viewport: { x: 20, y: 86, w: 120, h: 20 }, baseline: 100.5 } },
    }),
  });
  const step = {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300,
    during: [
      { op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 },
      { op: 'expect-layout', target: 'covered', dimension: 'top', comparison: 'equal', value: 100, line: 2 },
      // Same target on both sides: targeted layout called once inside that checkpoint sample.
      { op: 'expect-layout', target: 'row', dimension: 'width', comparison: 'at-least', value: { target: 'row', dimension: 'height' }, line: 2 },
    ],
  };
  const { drag, checkpoints } = planDragStep(held.s, step);
  const reply = await held.s.tap('row', { drag });
  expect(evaluateDragCheckpoints(checkpoints, reply, comparators)).toEqual([]);
  const downIdx = held.calls.findIndex((c) => c[0] === 'input' && c[2] === 'down');
  const upIdx = held.calls.findIndex((c) => c[0] === 'input' && c[2] === 'up');
  const layoutSnapshotsDuringHold = held.calls.slice(downIdx, upIdx).filter((c) => c[0] === 'op' && c[1] === 'layout');
  expect(layoutSnapshotsDuringHold).toEqual([
    ['op', 'layout', ['row', 'row-at']],
    ['op', 'layout', ['covered']],
    ['op', 'layout', ['row']],
  ]);
  expect(held.calls.slice(downIdx, upIdx).filter((c) => c[0] === 'tree' || c[0] === 'layout')).toEqual([]);

  // Preflight refuses unlisted, ambiguous, unshown, unavailable, boxless, non-finite, and stale operands before `down`.
  const preflightCases = [
    [{ op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'missing-marker', dimension: 'top', offset: 2 }, line: 2 }, 'checkpoint 1: top of "missing-marker" is absent'],
    [{ op: 'expect-layout', target: 'dup', dimension: 'width', comparison: 'equal', value: 40, line: 2 }, 'checkpoint 1: width of "dup" is ambiguous (2 active views carry testId "dup")'],
    [{ op: 'expect-layout', target: 'unshown', dimension: 'width', comparison: 'equal', value: 40, line: 2 }, 'checkpoint 1: testId "unshown" is in the tree, but omitted by the navigation bar'],
    [{ op: 'expect-layout', target: 'unavail', dimension: 'width', comparison: 'equal', value: 0, line: 2 }, 'checkpoint 1: width of "unavail" is unknown: native swipe action is not revealed'],
    [{ op: 'expect-layout', target: 'boxless', dimension: 'width', comparison: 'equal', value: 0, line: 2 }, 'checkpoint 1: width of "boxless" is unknown: the host reports no box for it'],
    [{ op: 'expect-layout', target: 'null-rect', dimension: 'width', comparison: 'equal', value: 120, line: 2 }, 'checkpoint 1: width of "null-rect" is unknown:'],
    [{ op: 'expect-layout', target: 'stale-run', dimension: 'width', comparison: 'at-least', value: 10, line: 2 }, 'checkpoint 1: layout read failed: stale node #12'],
  ];
  for (const [badLayout, expected] of preflightCases) {
    const sess = makeSession({ tree: baseTree, spaces: baseSpaces });
    const plan = planDragStep(sess.s, { op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [badLayout] });
    await expect(sess.s.tap('row', { drag: plan.drag })).rejects.toThrow(expected);
    expect(sess.calls.some((c) => c[0] === 'input')).toBe(false);
  }

  // Zero-travel `drag to` stays refused even when `hold > 0`.
  const zeroTo = makeSession({ tree: baseTree, spaces: baseSpaces });
  const zeroToPlan = planDragStep(zeroTo.s, {
    op: 'drag', target: 'row', to: 'row', hold: 300,
    during: [{ op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: 0, line: 2 }],
  });
  await expect(zeroTo.s.tap('row', { drag: zeroToPlan.drag })).rejects.toThrow('stationary leg');
  expect(zeroTo.calls.some((c) => c[0] === 'input')).toBe(false);

  // Post-reveal unmount of marker is refused before `down`.
  const offReveal = makeSession({
    tree: baseTree,
    spaces: { ...baseSpaces, 1: { viewport: { x: 20, y: 800, w: 120, h: 40 } } },
    revealEffect: () => ({
      tree: baseTree.filter((n) => n.id !== 2),
      spaces: { ...baseSpaces, 1: { viewport: { x: 20, y: 120, w: 120, h: 40 } } },
    }),
  });
  const revealPlan = planDragStep(offReveal.s, {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300,
    during: [{ op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 }],
  });
  await expect(offReveal.s.tap('row', { drag: revealPlan.drag })).rejects.toThrow('checkpoint 1: top of "row-at" is absent');
  expect(offReveal.calls.some((c) => c[0] === 'reveal')).toBe(true);
  expect(offReveal.calls.some((c) => c[0] === 'input')).toBe(false);

  // Mid-hold unmount and incarnation change fail cleanly after lift without aborting the drag.
  const midGone = makeSession({
    tree: baseTree,
    spaces: baseSpaces,
    onDown: () => ({ tree: baseTree.filter((n) => n.id !== 2), spaces: baseSpaces }),
  });
  const midPlan = planDragStep(midGone.s, {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300,
    during: [{ op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 }],
  });
  const midReply = await midGone.s.tap('row', { drag: midPlan.drag });
  expect(midGone.calls.some((c) => c[0] === 'input' && c[2] === 'up')).toBe(true);
  expect(evaluateDragCheckpoints(midPlan.checkpoints, midReply, comparators)).toEqual([
    'checkpoint 1: top of "row-at" is absent (no view carries that testId)',
  ]);

  // Differential against ordinary `layoutExpectation`: identical pass/failure messages across dimensions, offsets, rounding, and errors.
  const diffTree = [
    { id: 1, type: 'Box', props: { testId: 'a' } },
    { id: 2, type: 'Box', props: { testId: 'b' } },
    { id: 3, type: 'Text', props: { testId: 't' } },
    { id: 4, type: 'Box', props: { testId: 'u' }, unshown: 'hidden by bar' },
    { id: 5, type: 'Box', props: { testId: 'na' } },
  ];
  const diffSpaces = {
    1: { viewport: { x: 20.125, y: 26.0, w: 120.125, h: 40 } },
    2: { viewport: { x: 20.0, y: 20.0, w: 120.0, h: 40 } },
    3: { viewport: { x: 10, y: 50, w: 80, h: 18 }, baseline: 63.25 },
    5: { unavailable: 'window toolbar' },
  };
  const diffSteps = [
    { op: 'expect-layout', target: 'a', dimension: 'top', comparison: 'at-least', value: { target: 'b', dimension: 'top', offset: 2 }, line: 2 },
    { op: 'expect-layout', target: 'a', dimension: 'top', comparison: 'at-least', value: { target: 'b', dimension: 'top', offset: 8 }, line: 2 },
    { op: 'expect-layout', target: 'a', dimension: 'right', comparison: 'equal', value: 140.25, line: 2 },
    { op: 'expect-layout', target: 'a', dimension: 'centerX', comparison: 'equal', value: 80.19, line: 2 },
    { op: 'expect-layout', target: 'u', dimension: 'width', comparison: 'equal', value: 10, line: 2 },
    { op: 'expect-layout', target: 'na', dimension: 'width', comparison: 'equal', value: 10, line: 2 },
    { op: 'expect-layout', target: 'absent', dimension: 'width', comparison: 'equal', value: 10, line: 2 },
  ];
  const diffSess = makeSession({ tree: diffTree, spaces: diffSpaces });
  for (const ds of diffSteps) {
    const ordinary = await layoutExpectation(diffSess.s, diffTree, ds);
    const { drag: d, checkpoints: cps } = planDragStep(diffSess.s, { op: 'drag', target: 'a', dx: 0, dy: 0, hold: 100, during: [ds] });
    const sampled = await d.during[0]();
    const checkpointMsgs = evaluateDragCheckpoints(cps, { during: [sampled] }, comparators);
    expect(checkpointMsgs).toEqual(ordinary ? [`checkpoint 1: ${ordinary.message}`] : []);
  }
  // Ordinary `expect layout` keeps supporting `baseline` outside `during`.
  expect(await layoutExpectation(diffSess.s, diffTree, { op: 'expect-layout', target: 't', dimension: 'baseline', comparison: 'equal', value: 63.25, line: 2 })).toBeNull();
  expect((await layoutExpectation(diffSess.s, diffTree, { op: 'expect-layout', target: 't', dimension: 'baseline', comparison: 'equal', value: 70, line: 2 }))?.message).toBe(
    'baseline of "t" is 63.25, expected 70 (its box is 80×18)',
  );

  // Round 6 Finding 1: moving common parent shifts upward on every host layout read
  // while epoch/incarnation stay constant; held checkpoints measure both operands in one snapshot so equal tops fail.
  let frameTop = 192;
  const movingParent = makeSession({
    tree: baseTree.slice(0, 2),
    spaces: {
      1: { viewport: { x: 20, y: 192, w: 120, h: 40 } },
      2: { viewport: { x: 20, y: 192, w: 120, h: 40 } },
    },
    onLayoutSnapshot: () => {
      frameTop -= 8;
      return {
        1: { viewport: { x: 20, y: frameTop, w: 120, h: 40 } },
        2: { viewport: { x: 20, y: frameTop, w: 120, h: 40 } },
      };
    },
  });
  const cmpStep = { op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 };
  const movingPlan = planDragStep(movingParent.s, {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [cmpStep],
  });
  const movingReply = await movingParent.s.tap('row', { drag: movingPlan.drag });
  // Preflight consumes 184; held checkpoint reads one snapshot at 176 for both nodes.
  expect(evaluateDragCheckpoints(movingPlan.checkpoints, movingReply, comparators)).toEqual([
    'checkpoint 1: top of "row" is 176, expected >= top of "row-at" + 2 (176 + 2 = 178) (its box is 120×40)',
  ]);

  // A detail whose testId, node id or type contradicts its tree entry aborts a held drag:
  // in preflight before pointer down, and mid-hold (cancelling the contact).
  const identityTree = [
    { id: 1, type: 'Button', props: { testId: 'row' } },
    { id: 7, type: 'Box', props: { testId: 'row-at' } },
  ];
  const identityMutations = [
    [{ props: { testId: 'other' } }, 'node #7 now carries testId "other"'],
    [{ props: {} }, 'node #7 has no testId'],
    [{ replyId: 99 }, 'expected node #7, got #99'],
    [{ type: 'Text' }, 'expected Box, got Text'],
  ];
  for (const [override, expectedDetail] of identityMutations) {
    const spaces = {
      1: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
      7: { viewport: { x: 20, y: 10, w: 120, h: 40 }, ...override },
    };
    const preflightSess = makeSession({ tree: identityTree, spaces });
    const plan = planDragStep(preflightSess.s, {
      op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [cmpStep],
    });
    await expect(preflightSess.s.tap('row', { drag: plan.drag })).rejects.toThrow(
      `layout: target "row-at" changed during inspection (${expectedDetail})`,
    );
    expect(preflightSess.calls.some((c) => c[0] === 'input')).toBe(false);

    // Mid-hold mutation: preflight passes with matching identity, then node 7's detail contradicts the tree of
    // its own reply after down. The drag aborts and cancels the contact rather than deferring a checkpoint.
    const midHoldSess = makeSession({
      tree: identityTree,
      spaces: {
        1: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
        7: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
      },
      onDown: () => ({ tree: identityTree, spaces }),
    });
    const midHoldPlan = planDragStep(midHoldSess.s, {
      op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [cmpStep],
    });
    await expect(midHoldSess.s.tap('row', { drag: midHoldPlan.drag })).rejects.toThrow(
      `layout: target "row-at" changed during inspection (${expectedDetail})`,
    );
    expect(midHoldSess.calls.filter((c) => c[0] === 'input').map((c) => c[2])).toEqual(['down', 'hold', 'cancel']);
  }

  // A layout detail omitting `type` must throw before using its geometry in held preflight (with zero pointer input).
  const noTypeTree = [
    { id: 1, type: 'View', props: { testId: 'row' } },
    { id: 2, type: 'View', props: { testId: 'row-at' } },
  ];
  const noTypeStep = { op: 'expect-layout', target: 'row', dimension: 'width', comparison: 'equal', value: 40, line: 2 };
  const noTypeSess = makeSession({
    tree: noTypeTree,
    spaces: {
      1: { viewport: { x: 0, y: 0, w: 40, h: 40 }, omitType: true },
      2: { viewport: { x: 0, y: 0, w: 40, h: 40 } },
    },
  });
  const noTypePlan = planDragStep(noTypeSess.s, {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [noTypeStep],
  });
  await expect(noTypeSess.s.tap('row', { drag: noTypePlan.drag })).rejects.toThrow(
    'layout: target "row" changed during inspection (expected View, got no type)',
  );
  expect(noTypeSess.calls.some((c) => c[0] === 'input')).toBe(false);

  // Round 7 Finding 2: ordinary `layoutExpectation` throws on stale-node host refusals while keeping numerical mismatches as assertion failures.
  const staleDetailSess = makeSession({
    tree: [{ id: 1, type: 'Button', props: { testId: 'row' } }],
    spaces: { 1: { error: 'stale node #1' } },
  });
  await expect(layoutExpectation(
    staleDetailSess.s,
    [{ id: 1, type: 'Button', props: { testId: 'row' } }],
    { op: 'expect-layout', target: 'row', dimension: 'width', comparison: 'equal', value: 40, line: 2 },
  )).rejects.toThrow('layout: stale node #1');
  const staleThrowSess = makeSession({
    tree: [{ id: 12, type: 'Text', props: { testId: 'stale-run' } }],
    spaces: baseSpaces,
  });
  await expect(layoutExpectation(
    staleThrowSess.s,
    [{ id: 12, type: 'Text', props: { testId: 'stale-run' } }],
    { op: 'expect-layout', target: 'stale-run', dimension: 'width', comparison: 'equal', value: 40, line: 2 },
  )).rejects.toThrow('stale node #12');

  // Round 7 Finding 3: a host read refusal (such as UIKit's moving-target error) on leg 2 is captured
  // as that leg's sample and reported after lift without discarding leg 1; transport/malformed errors stay fatal.
  let targetRead = 0;
  const movingTargets = makeSession({
    tree: baseTree.slice(0, 2),
    spaces: {
      1: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
      2: { viewport: { x: 20, y: 20, w: 120, h: 40 } },
    },
    onLayoutTargets: () => {
      targetRead++;
      if (targetRead === 3) {
        throw Object.assign(
          new Error('layout: The UIKit targets are moving. Run clock settle first.'),
          { reply: { error: 'The UIKit targets are moving. Run clock settle first.' } },
        );
      }
      return null;
    },
  });
  const twoLegPlan = planDragStep(movingTargets.s, {
    op: 'drag', target: 'row', dx: 0, dy: 20, over: 100, hold: 100,
    during: [cmpStep],
    path: [{ dx: 0, dy: 20, over: 100, hold: 100, during: [cmpStep] }],
  });
  const twoLegReply = await movingTargets.s.tap('row', { drag: twoLegPlan.drag });
  expect(movingTargets.calls.some((c) => c[0] === 'input' && c[2] === 'up')).toBe(true);
  expect(evaluateDragCheckpoints(twoLegPlan.checkpoints, twoLegReply, comparators)).toEqual([
    'checkpoint 1: top of "row" is 20, expected >= top of "row-at" + 2 (20 + 2 = 22) (its box is 120×40)',
    'checkpoint 2: layout read failed: The UIKit targets are moving. Run clock settle first.',
  ]);

  // Preflight host read refusal stops before pointer down naming the checkpoint.
  const preflightMoving = makeSession({
    tree: baseTree.slice(0, 2),
    spaces: baseSpaces,
    onLayoutTargets: () => {
      throw Object.assign(
        new Error('layout: The UIKit targets are moving. Run clock settle first.'),
        { reply: { error: 'The UIKit targets are moving. Run clock settle first.' } },
      );
    },
  });
  const preflightMovingPlan = planDragStep(preflightMoving.s, {
    op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300, during: [cmpStep],
  });
  await expect(preflightMoving.s.tap('row', { drag: preflightMovingPlan.drag })).rejects.toThrow(
    'checkpoint 1: layout read failed: The UIKit targets are moving. Run clock settle first.',
  );
  expect(preflightMoving.calls.some((c) => c[0] === 'input')).toBe(false);

  // Transport failures and malformed protocol errors on leg 2 remain fatal.
  for (const fatal of [
    new Error('socket closed'),
    Object.assign(new Error('touch runner died'), { transport: true, reply: { error: 'died' } }),
    Object.assign(new MalformedOperation('layout: bad targets'), { reply: { malformed: true, error: 'bad targets' } }),
  ]) {
    let n = 0;
    const broken = makeSession({
      tree: baseTree.slice(0, 2),
      spaces: baseSpaces,
      onLayoutTargets: () => { if (++n === 3) throw fatal; return null; },
    });
    const brokenPlan = planDragStep(broken.s, {
      op: 'drag', target: 'row', dx: 0, dy: 20, over: 100, hold: 100,
      during: [cmpStep],
      path: [{ dx: 0, dy: 20, over: 100, hold: 100, during: [cmpStep] }],
    });
    await expect(broken.s.tap('row', { drag: brokenPlan.drag })).rejects.toThrow(fatal.message);
  }
});
