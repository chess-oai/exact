// Geometry used to address input, including nodes the presenter does not mirror.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { main, open } from './agent.mjs';
import { sessionInput } from './agent-input.mjs';
import { tapWords } from './agent-keys.mjs';
import { launchFacts } from './agent-launch.mjs';
mkdirSync(join(import.meta.dir, '../target'), { recursive: true });

test('authored tap points reach the session and report the line that failed', () => {
  const target = 'reader pad';
  const parseTap = tail => tapWords([target, ...tail.split(' ')]);
  const tails = ['at 0.05 2', 'contextmenu at 22 31', 'dblclick at 52 16'];
  const operations = tails.map(tail => `tap "${target}" ${tail}`);
  const tapCalls = [
    ...tails.map(parseTap),
    parseTap('contextmenu at -1 2'),
  ];
  const root = join(import.meta.dir, '..'), scratch = join(root, 'target');
  mkdirSync(scratch, { recursive: true });
  const dir = mkdtempSync(join(scratch, 'authored-taps-')), file = join(dir, 'app.test.contract');
  const refusal = 'contextmenu at must be inside the target box';
  const lines = [
    'always "ready"', '  expect state ready == true',
    ...operations.flatMap((op, i) => [`test "tap ${i + 1}"`, `  ${op}`]),
    'test "refused point"', '  perf', `    tap "${target}" contextmenu at -1 2`,
    `  tap "${target}" at 1 2`,
  ];
  try {
    writeFileSync(join(dir, 'app.contract'), 'component App\n  state ready = true\n  view\n    text "Test"\n');
    writeFileSync(file, lines.join('\n') + '\n');
    // A private module registry keeps the session stub local to this run.
    const child = spawnSync(process.execPath, ['--eval', `
      import { mock } from 'bun:test';
      import * as agent from './scripts/agent.mjs';
      const calls = [];
      mock.module('./scripts/agent.mjs', () => ({ ...agent, open: async () => {
        let ready = true;
        return {
          host: 'web', now: 0,
          async tap(...args) {
            calls.push(args);
            if (args[1]?.at?.[0] < 0) return { error: ${JSON.stringify(refusal)} };
            ready = false;
          },
          async perf() { return { sites: [] }; },
          async state() { return { slots: { ready }, mutationRequests: 0 }; },
          async op() { return { lines: [] }; },
          async layout() {}, async declaration() {}, async clock() {}, async close() {},
        };
      } }));
      const { runTests } = await import('./scripts/agent-test.mjs');
      const { results } = await runTests({
        host: 'web', browser: 'safari', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(file)},
        url: 'http://fixture.invalid/',
        env: { EXACT_AGENT_TIMING: 'agent' },
      });
      console.log(JSON.stringify({ calls, results }));
    `], { cwd: root, encoding: 'utf8', timeout: 60_000 });
    assert.equal(child.status, 0, child.stderr || child.error?.message);
    const { calls, results } = JSON.parse(child.stdout);
    assert.deepEqual(calls, tapCalls);
    for (const [i, op] of operations.entries()) {
      const [failure] = results[i].failures;
      assert.ok(failure.includes(`  at step 1: ${op} (`), failure);
    }
    assert.deepEqual(results.at(-1).failures, [`refused point: line ${lines.length - 1}: ${refusal}`]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);

test('a point on a viewless iOS node uses its layout and is revealed before input', async () => {
  const calls = [], box = { x: 10, y: 1000, w: 44, h: 44 }, viewport = { w: 420, h: 900 };
  let layoutOnly = true;
  const node = { id: 1, props: {}, depth: 0, type: 'View' };
  const carrier = { host: 'ios', browser: 'chrome', launchFacts: launchFacts({}), reset() {},
    async ask(req) {
      if (req.op === 'layout') return { nodes: [], viewport,
        ...(req.id === 1 ? { node: { ...node, space: { viewport: { ...box } }, native: { layoutOnly } } } : {}) };
      return req.op === 'clock' ? { clock: 0 } : { nodes: [node] };
    },
    async input(id, kind, opts) { calls.push([kind, opts.at]); return { at: [32, 406] }; },
    async reveal() { calls.push(['reveal']); const from = box.y; box.y = 400; return { scrolled: true, from, to: box.y }; },
  };
  const s = await open({ reuse: carrier });
  s.landed = async r => r;
  const reply = await s.tap(1, { at: [22, 6] });
  assert.deepEqual(reply.scrolled, { from: 1000, to: 400 });
  assert.deepEqual(calls, [['reveal'], ['press', [22, 6]]]);
  calls.length = 0;
  await assert.rejects(() => s.tap(1, { at: [44, 0] }), /inside the target box/);
  assert.deepEqual(calls, []);
  layoutOnly = false;
  await assert.rejects(() => s.tap(1, { at: [22, 6] }), /inside the target box/);
  assert.deepEqual(calls, []);
});

// An Android keyboard that leaves between the reveal and the press gives the page its height back and the navigation
// bar its room, which can park the revealed target under the bar: the host refuses the press as covered.
const coveredOnce = ({ moves = true, refusals = 1 } = {}) => {
  const calls = [], box = { x: 16, y: 1038, w: 328, h: 52 }, viewport = { w: 360, h: 708 };
  const node = { id: 248, props: { testId: 'car-save' }, depth: 3, type: 'Pressable' };
  let refused = 0;
  const carrier = { host: 'android', browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
    async ask(req) {
      if (req.op === 'layout') return { nodes: [{ id: 248, ...box }], viewport, ...(req.id === 248 ? { node: { ...node, space: { viewport: { ...box } } } } : {}) };
      return req.op === 'clock' ? { clock: 0 } : { nodes: [node] };
    },
    async input(id, kind, opts) {
      calls.push([kind, opts.at]);
      if (refused++ < refusals) throw new Error(`view ${id} is covered or not hit at its projected center`);
      return { at: [180, 584.67] };
    },
    async reveal() {
      calls.push(['reveal']);
      if (!moves && calls.length > 1) return { scrolled: false };
      const from = box.y + 26; box.y = 558.67; return { scrolled: true, from: [180, from], to: [180, box.y + 26] };
    },
  };
  return { calls, carrier };
};

test('a press refused as covered after the window moved its target is revealed again and pressed once more', async () => {
  const { calls, carrier } = coveredOnce();
  const s = await open({ reuse: carrier });
  s.landed = async r => r;
  const reply = await s.tap(248);
  assert.deepEqual(calls, [['reveal'], ['press', undefined], ['reveal'], ['press', undefined]]);
  assert.deepEqual(reply.at, [180, 584.67]);
  assert.ok(reply.revealedAgain, 'the reply says the target was revealed again');
});

test('a press that stays covered, with nothing to scroll it clear, is refused as before', async () => {
  const { calls, carrier } = coveredOnce({ moves: false, refusals: 2 });
  const s = await open({ reuse: carrier });
  s.landed = async r => r;
  await assert.rejects(() => s.tap(248), /covered or not hit at its projected center/);
  assert.deepEqual(calls, [['reveal'], ['press', undefined], ['reveal']]);
});

test('a press refused as covered twice is refused, revealed again only once', async () => {
  const { calls, carrier } = coveredOnce({ refusals: 2 });
  const s = await open({ reuse: carrier });
  s.landed = async r => r;
  await assert.rejects(() => s.tap(248), /covered or not hit at its projected center/);
  assert.deepEqual(calls, [['reveal'], ['press', undefined], ['reveal'], ['press', undefined]]);
});

test('a press at a named point is never pressed again: the point is the author\'s', async () => {
  const { calls, carrier } = coveredOnce();
  const s = await open({ reuse: carrier });
  s.landed = async r => r;
  await assert.rejects(() => s.tap(248, { at: [10, 10] }), /covered or not hit at its projected center/);
  assert.equal(calls.filter(([k]) => k === 'press').length, 1);
});

test('a drag from outside the app aimed at a world entity is refused before any input', async () => {
  const calls = [];
  const carrier = {
    async input(...args) { calls.push(['input', ...args]); return { delivery: 'platform' }; },
    async reveal() { calls.push(['reveal']); return { scrolled: false }; },
  };
  const s = { host: 'web', now: 0, async target() { return { id: 9, entity: 'box' }; }, async op(req) { calls.push(['op', req.op]); return {}; },
    async tagged(r) { return r; }, async landed(r) { return r; } };
  Object.assign(s, sessionInput(s, { carrier, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
  for (const opts of [{ drop: [], items: [{ type: 'x-exact/landmark', data: '7' }] }, { dragenter: [], text: 'a' }, { dragleave: true }])
    await assert.rejects(() => s.tap('scene:box', opts), /world entity, which takes no drag; aim it at the view that holds the world, scene/);
  assert.deepEqual(calls, []);
});

test('a drag aimed at a held request is refused before the request is answered', async () => {
  const calls = [];
  const s = { close() {}, async tap(...args) { calls.push(args); return {}; } };
  await assert.rejects(() => main(['web', 'tap @7 drop --item x-exact/landmark=7'], { open: async () => s }), (e) => e.malformed === true && /takes one choice/.test(e.message));
  assert.deepEqual(calls, []);
  // A choice of several words is quoted, and arrives whole; one word and no word arrive as before
  for (const op of ['tap @7 "Save a copy"', 'tap @7 cancel', 'tap @7']) await main(['web', op], { open: async () => s });
  assert.deepEqual(calls, [['@7', { choice: 'Save a copy' }], ['@7', { choice: 'cancel' }], ['@7', { choice: undefined }]]);
  const asked = [];
  const session = { host: 'web', now: 0, async op(req) { asked.push(req); return {}; }, async tagged(r) { return r; }, async landed(r) { return r; } };
  Object.assign(session, sessionInput(session, { carrier: { async input(...args) { asked.push(args); return {}; } }, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
  for (const opts of [{ drop: [], items: [{ type: 'x-exact/landmark', data: '7' }] }, { dragenter: [], text: 'a' }, { dragleave: true }])
    await assert.rejects(() => session.tap('@7', opts), (e) => e.malformed === true && /held request, which takes a choice; aim a drag at a view/.test(e.message));
  assert.deepEqual(asked, []);
});

test('a drag from outside the app aimed at a part is refused before the part is aimed', async () => {
  const calls = [];
  const nodes = [{ id: 1, depth: 0, type: 'View', props: { testId: 'badge' } }];
  const carrier = {
    host: 'macos', browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
    async ask(req) {
      if (req.op === 'tree') return { nodes };
      if (req.op === 'clock') return { clock: 0 };
      calls.push(['op', req]);
      return {};
    },
    async input(...args) { calls.push(['input', ...args]); return {}; },
    async reveal() { calls.push(['reveal']); return { scrolled: false }; },
  };
  const s = await open({ reuse: carrier });
  Object.assign(s, sessionInput(s, { carrier, host: 'macos', timing: 'agent', touch: 'agent', app: {} }));
  for (const opts of [{ drop: [], items: [{ type: 'x-exact/landmark', data: '7' }] }, { dragenter: [], text: 'a' }, { dragleave: true }])
    await assert.rejects(() => s.tap('badge/seal', opts), (e) => e.malformed === true && /badge\/seal is a part, which takes a pointer; aim the drag at the view that holds it, badge/.test(e.message));
  assert.deepEqual(calls, []);
});

test('tap resolves whole testId/id before <node>/<part>, then label/text, and names both readings on a missing part', async () => {
  const makeSession = async ({ host = 'web', touch = 'agent', nodes, parts = {}, onAim } = {}) => {
    const asks = [], inputs = [];
    const carrier = {
      host, browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
      async ask(req) {
        asks.push(req);
        if (req.op === 'tree') return { nodes };
        if (req.op === 'layout') return { viewport: { w: 400, h: 400 }, nodes: nodes.map(n => ({ id: n.id, x: 0, y: 0, w: 80, h: 40 })) };
        if (req.op === 'tap' && req.part != null) {
          const entry = parts[`${req.id}/${req.part}`];
          if (!entry) return { error: `part ${req.part}: view ${req.id} has no live part of that id` };
          if (entry.error) return { error: entry.error };
          if (req.aim) {
            const reply = { aimed: { at: entry.at, token: `tok-${req.id}-${req.part}` } };
            onAim?.(req);
            return reply;
          }
          if (req.landed === `tok-${req.id}-${req.part}`) return { tapped: req.id, part: req.part, delivery: 'platform', landed: 'part' };
          return { error: `part ${req.part}: stale token` };
        }
        return req.op === 'clock' ? { clock: 0 } : {};
      },
      async input(id, kind, opts) { inputs.push([id, kind, opts]); return { at: [10, 10], delivery: 'platform' }; },
      async reveal() { return { scrolled: false }; },
    };
    const s = await open({ reuse: carrier });
    if (host !== 'web' || touch !== 'agent') Object.assign(s, sessionInput(s, { carrier, host, timing: 'agent', touch, app: {} }));
    s.landed = async r => r;
    return { s, asks, inputs };
  };

  const fullTrees = asks => asks.filter(r => r.op === 'tree' && r.target === undefined).length;

  // Whole testId and prefix both live: taps the whole-id node, sends no part, and shares the one tree read.
  const navNodes = [
    { id: 2, depth: 0, type: 'Pressable', props: { testId: 'plain' }, handlers: ['press'] },
    { id: 3, depth: 0, type: 'Pressable', props: { testId: 'nav-/admin' }, handlers: ['press'] },
    { id: 4, depth: 0, type: 'Pressable', props: { testId: 'nav-/admin/orders' }, handlers: ['press'] },
  ];
  for (const [host, touch] of [['web', 'agent'], ['linux', 'agent'], ['ios', 'agent']]) {
    const { s, asks, inputs } = await makeSession({ host, touch, nodes: navNodes });
    const reply = await s.tap('nav-/admin/orders');
    assert.equal(reply.tapped, 4);
    assert.equal(reply.part, undefined);
    assert.deepEqual(inputs.map(([id, kind]) => [id, kind]), [[4, 'press']]);
    assert.equal(asks.some(r => r.op === 'tap' && r.part != null), false);
    assert.equal(fullTrees(asks), 1);
  }

  // A target with no slash makes no extra tree read.
  {
    const { s, asks, inputs } = await makeSession({ nodes: navNodes });
    const reply = await s.tap('plain');
    assert.equal(reply.tapped, 2);
    assert.deepEqual(inputs.map(([id, kind]) => [id, kind]), [[2, 'press']]);
    assert.equal(fullTrees(asks), 1);
  }

  // Prefix live and whole absent: sends the part aim as today, even if another node has matching label/text.
  const partNodes = [
    { id: 3, depth: 0, type: 'View', props: { testId: 'dot' } },
    { id: 5, depth: 0, type: 'Text', props: { text: 'dot/seal' } },
  ];
  {
    const { s, asks, inputs } = await makeSession({ nodes: partNodes, parts: { '3/seal': { at: [12, 8] } } });
    const reply = await s.tap('dot/seal');
    assert.equal(reply.tapped, 3);
    assert.equal(reply.part, 'seal');
    assert.equal(reply.landed, 'part');
    assert.deepEqual(asks.filter(r => r.op === 'tap'), [
      { op: 'tap', id: 3, part: 'seal', aim: true },
      { op: 'tap', id: 3, part: 'seal', landed: 'tok-3-seal' },
    ]);
    assert.deepEqual(inputs.map(([id, kind, opts]) => [id, kind, opts.at]), [[3, 'clicks', [12, 8]]]);
    // One tree read in partTap serves both the whole-target and prefix lookups before aim.
    const aimAt = asks.findIndex(r => r.op === 'tap' && r.aim);
    assert.equal(fullTrees(asks.slice(0, aimAt)), 1);
  }

  // A part on a view whose own testId holds `/` still lands on that view, even when an earlier prefix is also live.
  {
    const nestedNodes = [
      { id: 2, depth: 0, type: 'View', props: { testId: 'nav-' } },
      { id: 3, depth: 0, type: 'View', props: { testId: 'nav-/admin' } },
    ];
    const { s, inputs } = await makeSession({ nodes: nestedNodes, parts: { '3/seal': { at: [14, 9] } } });
    const reply = await s.tap('nav-/admin/seal');
    assert.equal(reply.tapped, 3);
    assert.equal(reply.part, 'seal');
    assert.equal(reply.landed, 'part');
    assert.deepEqual(inputs.map(([id, kind, opts]) => [id, kind, opts.at]), [[3, 'clicks', [14, 9]]]);
  }

  // Prefix live and whole absent on a host without a part carrier stays unsupported.
  for (const [host, touch] of [['linux', 'agent'], ['ios', 'agent']]) {
    const { s, asks, inputs } = await makeSession({ host, touch, nodes: partNodes });
    const reply = await s.tap('dot/seal');
    assert.equal(reply.delivery, 'unsupported');
    assert.equal(reply.tapped, 3);
    assert.equal(reply.part, 'seal');
    assert.deepEqual(inputs, []);
    assert.equal(fullTrees(asks), 1);
  }

  // Missing part error names both readings while keeping the host's part diagnostic intact; covered errors stay unchanged,
  // including a covered part whose own id contains the missing-part phrase.
  {
    const tricky = 'has no live part of that id';
    const { s } = await makeSession({
      nodes: partNodes,
      parts: {
        '3/covered': { error: 'part covered: covered by div' },
        [`3/${tricky}`]: { error: `part ${tricky}: covered by div` },
      },
    });
    await assert.rejects(
      () => s.tap('dot/nope'),
      { message: /^no view has testId "dot\/nope", and on "dot", part nope: view 3 has no live part of that id$/ },
    );
    await assert.rejects(
      () => s.tap('3/nope'),
      { message: /^no view has testId "3\/nope", and part nope: view 3 has no live part of that id$/ },
    );
    await assert.rejects(() => s.tap('dot/covered'), { message: /^tap: part covered: covered by div$/ });
    await assert.rejects(
      () => s.tap(`dot/${tricky}`),
      { message: /^tap: part has no live part of that id: covered by div$/ },
    );
    const { s: missingTricky } = await makeSession({ nodes: partNodes });
    await assert.rejects(
      () => missingTricky.tap(`dot/${tricky}`),
      { message: /^no view has testId "dot\/has no live part of that id", and on "dot", part has no live part of that id: view 3 has no live part of that id$/ },
    );
  }

  // Apple's missing-view aim reply (`part <name>: no view <id>`, e.g. a layout-only wrapper on iOS --touch platform)
  // names both readings too, while a covered part whose own name is `no view 3` keeps its covered refusal unchanged.
  {
    const wrapperNodes = [{ id: 3, depth: 0, type: 'View', props: { testId: 'nav-/admin' } }];
    const { s } = await makeSession({
      host: 'ios', touch: 'platform', nodes: wrapperNodes,
      parts: {
        '3/seal': { error: 'part seal: no view 3' },
        '3/orders': { error: 'part orders: no view 3' },
        '3/no view 3': { error: 'part no view 3: covered by UIView' },
      },
    });
    await assert.rejects(
      () => s.tap('3/seal'),
      { message: /^no view has testId "3\/seal", and part seal: no view 3$/ },
    );
    await assert.rejects(
      () => s.tap('nav-/admin/orders'),
      { message: /^no view has testId "nav-\/admin\/orders", and on "nav-\/admin", part orders: no view 3$/ },
    );
    await assert.rejects(
      () => s.tap('nav-/admin/no view 3'),
      { message: /^tap: part no view 3: covered by UIView$/ },
    );
  }

  // Owner identity and diagnostics are preserved between aim and delivery: if the aimed owner loses its name,
  // moves to another view id, or is disabled, no pointer event is delivered and diagnostics name the owner.
  {
    const renamedNodes = [{ id: 3, depth: 0, type: 'Pressable', props: { testId: 'dot', text: 'dot' }, handlers: ['press'] }];
    const renamedParts = { '3/seal': { at: [12, 8] } };
    const { s: renamed, inputs: renamedInputs } = await makeSession({
      nodes: renamedNodes, parts: renamedParts,
      onAim() { renamedNodes[0] = { id: 3, depth: 0, type: 'Pressable', props: { testId: 'other', text: 'dot' }, handlers: ['press'] }; delete renamedParts['3/seal']; },
    });
    await assert.rejects(() => renamed.tap('dot/seal'), /no view matches dot/);
    assert.deepEqual(renamedInputs, []);

    const movedNodes = [{ id: 3, depth: 0, type: 'View', props: { testId: 'dot' } }];
    const movedParts = { '3/seal': { at: [12, 8] } };
    const { s: moved, inputs: movedInputs } = await makeSession({
      nodes: movedNodes, parts: movedParts,
      onAim() {
        movedNodes[0] = { id: 3, depth: 0, type: 'View', props: { testId: 'other' } };
        movedNodes.push({ id: 9, depth: 0, type: 'View', props: { testId: 'dot' } });
        delete movedParts['3/seal'];
      },
    });
    await assert.rejects(() => moved.tap('dot/seal'), /part seal: "dot" changed from view 3 to view 9 between the aim and the delivery/);
    assert.deepEqual(movedInputs, []);

    const disabledNodes = [{ id: 3, depth: 0, type: 'Pressable', props: { testId: 'dot', disabled: true }, handlers: ['press'] }];
    const { s: disabled, inputs: disabledInputs } = await makeSession({
      nodes: disabledNodes, parts: { '3/seal': { at: [12, 8] } },
    });
    await assert.rejects(
      () => disabled.tap('dot/seal'),
      { message: 'dot is disabled: a press does nothing (`expect disabled "dot"` asserts it)' },
    );
    assert.deepEqual(disabledInputs, []);

    const slashMovedNodes = [
      { id: 2, depth: 0, type: 'View', props: { testId: 'Admin' } },
      { id: 4, depth: 0, type: 'View', props: { accessibilityLabel: 'Admin/Panel' } },
    ];
    const { s: slashMoved, inputs: slashMovedInputs } = await makeSession({
      nodes: slashMovedNodes, parts: { '4/seal': { at: [15, 6] } },
      onAim() { slashMovedNodes[1] = { id: 4, depth: 0, type: 'View', props: { accessibilityLabel: 'Other/Panel' } }; },
    });
    await assert.rejects(() => slashMoved.tap('Admin/Panel/seal'), /no view matches Admin\/Panel/);
    assert.deepEqual(slashMovedInputs, []);
  }

  // Label-addressed owner: `dot/seal` lands on the part when `dot` is the owner's unique accessibility label,
  // even if another button's label is `dot/seal`; a whole testId `dot/seal` still wins over the part.
  {
    const labelOwnerNodes = [
      { id: 3, depth: 0, type: 'View', props: { accessibilityLabel: 'dot' } },
      { id: 5, depth: 0, type: 'Pressable', props: { accessibilityLabel: 'dot/seal' }, handlers: ['press'] },
    ];
    const { s, asks, inputs } = await makeSession({ nodes: labelOwnerNodes, parts: { '3/seal': { at: [11, 7] } } });
    const reply = await s.tap('dot/seal');
    assert.equal(reply.tapped, 3);
    assert.equal(reply.part, 'seal');
    assert.equal(reply.landed, 'part');
    assert.deepEqual(inputs.map(([id, kind, opts]) => [id, kind, opts.at]), [[3, 'clicks', [11, 7]]]);
    const aimAt = asks.findIndex(r => r.op === 'tap' && r.aim);
    assert.equal(fullTrees(asks.slice(0, aimAt)), 1);

    const wholeWinsNodes = [
      { id: 3, depth: 0, type: 'View', props: { accessibilityLabel: 'dot' } },
      { id: 5, depth: 0, type: 'Pressable', props: { testId: 'dot/seal' }, handlers: ['press'] },
    ];
    const { s: wholeWins, asks: wholeAsks, inputs: wholeInputs } = await makeSession({ nodes: wholeWinsNodes, parts: { '3/seal': { at: [11, 7] } } });
    const wholeReply = await wholeWins.tap('dot/seal');
    assert.equal(wholeReply.tapped, 5);
    assert.equal(wholeReply.part, undefined);
    assert.deepEqual(wholeInputs.map(([id, kind]) => [id, kind]), [[5, 'press']]);
    assert.equal(wholeAsks.some(r => r.op === 'tap' && r.part != null), false);
    assert.equal(fullTrees(wholeAsks), 1);
  }

  // Label-addressed owner whose own label contains `/` does not re-split during the inner click.
  {
    const slashLabelOwner = [
      { id: 2, depth: 0, type: 'View', props: { testId: 'Admin' } },
      { id: 4, depth: 0, type: 'View', props: { accessibilityLabel: 'Admin/Panel' } },
    ];
    const { s, inputs } = await makeSession({ nodes: slashLabelOwner, parts: { '4/seal': { at: [15, 6] } } });
    const reply = await s.tap('Admin/Panel/seal');
    assert.equal(reply.tapped, 4);
    assert.equal(reply.part, 'seal');
    assert.equal(reply.landed, 'part');
    assert.deepEqual(inputs.map(([id, kind, opts]) => [id, kind, opts.at]), [[4, 'clicks', [15, 6]]]);
  }

  // Whole label/text containing `/` resolves when the prefix matches nothing or is ambiguous.
  for (const labelNodes of [
    [{ id: 4, depth: 0, type: 'Pressable', props: { accessibilityLabel: 'Admin/Orders' }, handlers: ['press'] }],
    [
      { id: 2, depth: 0, type: 'Text', props: { text: 'Admin' } },
      { id: 3, depth: 0, type: 'Text', props: { text: 'Admin' } },
      { id: 4, depth: 0, type: 'Pressable', props: { accessibilityLabel: 'Admin/Orders' }, handlers: ['press'] },
    ],
  ]) {
    const { s, asks, inputs } = await makeSession({ nodes: labelNodes });
    const reply = await s.tap('Admin/Orders');
    assert.equal(reply.tapped, 4);
    assert.deepEqual(inputs.map(([id, kind]) => [id, kind]), [[4, 'press']]);
    assert.equal(asks.some(r => r.op === 'tap' && r.part != null), false);
  }
});

test('hover at <x> <y> forwards the explicit point (including candidate SVG overflow) and rejects out-of-box points on non-SVG views', async () => {
  const box = { x: 10, y: 20, w: 100, h: 100 }, viewport = { w: 320, h: 480 };
  const svgNode = { id: 5, depth: 0, type: 'Svg', props: { testId: 'chart' } };
  const slashSvgNode = { id: 7, depth: 0, type: 'Svg', props: { testId: 'charts/donut' } };
  const boxNode = { id: 6, depth: 0, type: 'View', props: { testId: 'card' } };
  for (const host of ['web', 'macos', 'ios', 'linux', 'android', 'windows']) {
    const calls = [];
    const carrier = {
      host, browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
      async ask(req) {
        if (req.op === 'layout') return { nodes: [{ id: 5, ...box }, { id: 6, ...box }, { id: 7, ...box }], viewport };
        return req.op === 'clock' ? { clock: 0 } : { nodes: [svgNode, boxNode, slashSvgNode] };
      },
      async input(id, kind, opts) { calls.push([id, kind, opts.at]); return { tapped: id, hover: true, at: opts.at }; },
      async reveal() { return { scrolled: false }; },
    };
    const s = await open({ reuse: carrier });
    s.landed = async r => r;
    const [target, opts] = tapWords(['chart', 'hover', 'at', '70', '30']);
    const reply = await s.tap(target, opts);
    assert.equal(reply.hover, true, host);
    // Candidate SVG overflow point inside viewport passes through to host hit testing.
    const over = await s.tap(...tapWords(['chart', 'hover', 'at', '110', '50']));
    assert.equal(over.hover, true, host);
    // A slash-containing SVG testId resolved through `partTap` keeps `type: 'Svg'` for overflow hover and press.
    const slashHover = await s.tap(...tapWords(['charts/donut', 'hover', 'at', '110', '50']));
    assert.equal(slashHover.hover, true, host);
    const slashPress = await s.tap(...tapWords(['charts/donut', 'at', '110', '50']));
    assert.equal(slashPress.tapped, 7, host);
    assert.deepEqual(
      calls,
      [[5, 'hover', [70, 30]], [5, 'hover', [110, 50]], [7, 'hover', [110, 50]], [7, 'press', [110, 50]]],
      host,
    );
    // Non-SVG views still reject out-of-box points up front; out-of-viewport points still reject on SVG.
    await assert.rejects(() => s.tap('card', { hover: true, at: [100, 30] }), /hover at must be inside the target box/, host);
    await assert.rejects(() => s.tap('chart', { hover: true, at: [400, 30] }), /outside the 320×480 viewport/, host);
  }
  // Real stdio carrier wire forwarding: `{ op: 'tap', id, hover: true, at }` reaches the host process intact.
  const dir = mkdtempSync(join(import.meta.dir, '..', 'target', 'hover-at-stdio-'));
  const bin = join(dir, 'fake-host.mjs');
  const prevBin = process.env.EXACT_LINUX_BIN;
  try {
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'hover-stdio', app: { id: 'test.hover-stdio', name: 'Hover Stdio' } }));
    writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
    writeFileSync(bin, `#!${process.execPath}
import { createInterface } from 'node:readline';
console.log(JSON.stringify({ ready: true }));
for await (const line of createInterface({ input: process.stdin })) {
  const req = JSON.parse(line);
  if (req.op === 'tree') console.log(JSON.stringify({ nodes: [{ id: 5, depth: 0, type: 'Svg', props: { testId: 'chart' } }] }));
  else if (req.op === 'layout') console.log(JSON.stringify({ nodes: [{ id: 5, x: 10, y: 20, w: 100, h: 100 }], viewport: { w: 320, h: 480 } }));
  else if (req.op === 'state') console.log(JSON.stringify({ slots: {}, mutationRequests: 0 }));
  else if (req.op === 'clock') console.log(JSON.stringify({ clock: 0 }));
  else if (req.op === 'tap') console.log(JSON.stringify({ tapped: req.id, hover: req.hover, receivedAt: req.at ?? null }));
  else console.log(JSON.stringify({ ok: true }));
}
`, { mode: 0o755 });
    process.env.EXACT_LINUX_BIN = bin;
    const s = await open({ host: 'linux', app: dir });
    try {
      const reply = await s.tap(...tapWords(['chart', 'hover', 'at', '70', '30']));
      assert.equal(reply.hover, true);
      assert.deepEqual(reply.receivedAt, [70, 30]);
    } finally {
      await s.close();
    }
    // Real iOS carrier wire forwarding (`scripts/agent-ios.mjs`): `hover` includes `at` on the socket wire.
    const iosCheck = spawnSync(process.execPath, ['--eval', `
      import assert from 'node:assert/strict';
      import { mock } from 'bun:test';
      import { EventEmitter } from 'node:events';
      import { mkdirSync, writeFileSync } from 'node:fs';
      import { dirname, resolve } from 'node:path';
      import * as net from 'node:net';
      import * as devices from './host/apple/devices.mjs';
      import * as builds from './host/apple/build.mjs';
      import * as launch from './scripts/agent-launch.mjs';
      import * as wire from './scripts/agent-wire.mjs';
      import * as touches from './host/apple/touches.mjs';
      import * as assets from './host/apple/assets.mjs';
      import { resolveApp } from './scripts/app.mjs';
      const dir = ${JSON.stringify(dir)}, app = resolveApp(dir);
      const paths = builds.appleArtifacts(app, { destination: 'ios-simulator' });
      mkdirSync(paths.bundle, { recursive: true });
      mkdirSync(dirname(resolve(paths.products, 'receipt.json')), { recursive: true });
      writeFileSync(resolve(paths.products, 'receipt.json'), JSON.stringify({ target: paths.target, started: new Date(Date.now() + 60000).toISOString(), build: { trust: 'development' } }));
      const sent = [];
      mock.module('node:net', () => ({ ...net, connect() { const s = new EventEmitter(); s.end = () => s.emit('close'); queueMicrotask(() => s.emit('connect')); return s; } }));
      mock.module('./scripts/agent-launch.mjs', () => ({ ...launch, receiptChanges: () => [], exclusiveIOS: (_u, _i, fn) => fn() }));
      mock.module('./host/apple/devices.mjs', () => ({ ...devices,
        simulator: () => ({ udid: 'SIM', name: 'Sim', state: 'Booted' }),
        bootSimulator: async () => ({ udid: 'SIM', name: 'Sim', bootedHere: false }),
        withSoftwareKeyboard: (_d, fn) => fn(), showSimulator() {}, crashWatch: () => () => [],
        keepInstalledRelease: () => ({ install: false }),
        simulatorAppContainer: () => dir,
        simulatorLaunch: () => ({ pid: 1 }),
      }));
      mock.module('./host/apple/assets.mjs', () => ({ ...assets, simulatorAssetRoot: d => d }));
      mock.module('./host/apple/touches.mjs', () => ({ ...touches, withAccessibilityRuntime: (_u, _e, fn) => fn() }));
      mock.module('./scripts/agent-wire.mjs', () => ({ ...wire,
        simulatorConsole: () => ({ done: false, retry: () => false, exited: Promise.resolve(0), process: { kill() {} } }),
        jsonLines: () => ({ next: async () => ({ ready: true }), ask: async (req) => (sent.push(req), { tapped: req.id, hover: true }), fail() {} }),
      }));
      const { openIOS } = await import('./scripts/agent-ios.mjs');
      const carrier = await openIOS({ app: dir });
      try {
        await carrier.input(5, 'hover', { hover: true, at: [70, 30] });
        await carrier.input(5, 'hover', { hover: true });
      } finally {
        await carrier.close();
      }
      assert.deepEqual(sent.filter(r => r.op === 'tap'), [
        { op: 'tap', id: 5, hover: true, at: [70, 30] },
        { op: 'tap', id: 5, hover: true },
      ]);
    `], { cwd: join(import.meta.dir, '..'), encoding: 'utf8', timeout: 30_000 });
    assert.equal(iosCheck.status, 0, iosCheck.stderr || iosCheck.stdout || iosCheck.error?.message);
  } finally {
    if (prevBin === undefined) delete process.env.EXACT_LINUX_BIN; else process.env.EXACT_LINUX_BIN = prevBin;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('tap "midi" at 40 30 taps the view named midi instead of sending MIDI bytes', async () => {
  const calls = [];
  const s = { close() {}, async tap(...args) { calls.push(args); return {}; } };
  await main(['web', 'tap "midi" at 40 30'], { open: async () => s });
  await main(['web', 'tap midi at 40 30'], { open: async () => s });
  await main(['web', 'tap midi "at" 90 3c 64'], { open: async () => s });
  assert.deepEqual(calls, [
    ['midi', { at: [40, 30] }],
    ['midi', { at: [40, 30] }],
    [null, { midi: { input: 'at', data: [0x90, 0x3c, 0x64] } }],
  ]);
  await assert.rejects(() => main(['web', 'tap "midi" keys 90 3c 64'], { open: async () => s }), (e) => e.malformed === true);
});

test('out-of-bounds positioned drop and dragenter name their own form instead of a press', async () => {
  for (const host of ['web', 'macos', 'ios']) {
    const inputs = [];
    const carrier = {
      async input(...args) { inputs.push(args); return { delivery: 'platform' }; },
      async reveal() { return { scrolled: false }; },
    };
    const s = {
      host, now: 0,
      async target() { return { id: 4, type: 'View' }; },
      async layout() { return { viewport: { w: 400, h: 400 }, nodes: [{ id: 4, x: 20, y: 20, w: 80, h: 40 }] }; },
      async op() { return {}; },
      async tagged(r) { return r; },
      async landed(r) { return r; },
    };
    Object.assign(s, sessionInput(s, { carrier, host, timing: 'agent', touch: 'agent', app: {} }));
    await assert.rejects(() => s.tap('zone', { drop: ['a.txt'], at: [-1, 0] }), /drop at must be inside the target box/);
    await assert.rejects(() => s.tap('zone', { dragenter: [], text: 'hi', at: [80, 10] }), /dragenter at must be inside the target box/);
    assert.deepEqual(inputs, []);
    await s.tap('zone', { drop: ['a.txt'], at: [10, 10] });
    assert.equal(inputs.length, 1);
  }
});

test('an entity tap checks an explicit point against its screen box and hits there', async () => {
  const ops = [], inputs = [];
  const carrier = {
    async input(...args) { inputs.push(args); return { delivery: 'platform' }; },
    async reveal() { return { scrolled: false }; },
  };
  const s = {
    host: 'web', now: 0,
    async target() { return { id: 9, entity: 'cube' }; },
    async op(req) {
      ops.push(req);
      if (req.op === 'layout' && req.world) return { hit: { id: 'cube-1', name: 'cube' } };
      if (req.op === 'layout') return { entity: { id: 'cube-1', visible: { inFrustum: true, behindCamera: false }, screen: { x: 100, y: 50, w: 40, h: 20 } } };
      return {};
    },
    async tagged(r) { return r; },
    async landed(r) { return r; },
  };
  Object.assign(s, sessionInput(s, { carrier, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
  await assert.rejects(() => s.tap('scene:cube', { at: [-1, 0] }), /a press at must be inside the target box/);
  await assert.rejects(() => s.tap('scene:cube', { at: [40, 10] }), /a press at must be inside the target box/);
  assert.deepEqual(inputs, []);
  const reply = await s.tap('scene:cube', { at: [10, 8] });
  assert.deepEqual(reply.at, [110, 58]);
  assert.deepEqual(ops.filter((r) => r.world), [{ op: 'layout', id: 9, world: true, x: 110, y: 58 }]);
  assert.deepEqual(inputs[0], [9, 'down', { x: 110, y: 58 }]);
});

test('a hatch part tap refuses an explicit point before aiming or clicking', async () => {
  const calls = [];
  const nodes = [{ id: 1, depth: 0, type: 'View', props: { testId: 'panel' } }];
  const carrier = {
    host: 'web', browser: 'chrome', launchFacts: launchFacts({}), reset() {}, close() {},
    async ask(req) {
      if (req.op === 'tree') return { nodes };
      if (req.op === 'clock') return { clock: 0 };
      calls.push(['op', req]);
      return {};
    },
    async input(...args) { calls.push(['input', ...args]); return {}; },
    async reveal() { calls.push(['reveal']); return { scrolled: false }; },
  };
  const s = await open({ reuse: carrier });
  Object.assign(s, sessionInput(s, { carrier, host: 'web', timing: 'agent', touch: 'agent', app: {} }));
  for (const at of [[-1, 0], [5, 5]]) {
    await assert.rejects(
      () => s.tap('panel/button', { at }),
      (e) => e.malformed === true && /panel\/button is a part, which the host aims at its middle/.test(e.message),
    );
  }
  assert.deepEqual(calls, []);
});
