import { expect, jest, test } from 'bun:test';
import { compareWithFreshBuild, frameDifferences, placed, treeDifference } from './agent-rebuild.mjs';

const reply = (
  boxes,
  spaces,
  { scale = 2, origins = {}, sizes = {}, spaceOwners, spacers = {}, anchors = {}, stickies = {}, stickyRules = {}, timelines = {} } = {},
) => ({
  scale,
  boxes,
  origins,
  sizes,
  spaces,
  spaceOwners: spaceOwners ?? Object.fromEntries([...new Set(Object.values(spaces))].map((sid) => [sid, null])),
  spacers: Object.fromEntries(Object.entries(spacers).map(([id, spacer]) => [id, { gap: 0, ...spacer }])),
  anchors,
  stickies,
  stickyRules,
  timelines,
});
const allIn = (ids, space = 1) => Object.fromEntries(ids.map((id) => [id, space]));

test('one-sided spacers preserve sibling identity and contribute their extent and gap in either capture', () => {
  for (const axis of ['x', 'y']) {
    const gap = axis === 'x' ? 8 : 0;
    const box = (start, size) => axis === 'x' ? [start, 0, size, 20] : [0, start, 20, size];
    const capture = (leading, trailing, outsideTop = 90, stale = 0) => {
      const dataset = { 'exact-list-spacer': '' };
      const lead = { id: 2, parent: 1, type: 'View', props: { dataset: JSON.stringify(dataset) } };
      const trail = { id: 4, parent: 1, type: 'View', props: { dataset } };
      const tree = { nodes: [
        { id: 1, parent: null, type: 'List', props: {} },
        ...(leading ? [lead] : []),
        { id: 3, parent: 1, type: 'View', props: { testId: 'row' } },
        ...(trailing ? [trail] : []),
        { id: 5, parent: 1, type: 'View', props: { testId: 'footer' } },
        { id: 6, parent: null, type: 'View', props: { testId: 'outside' } },
      ] };
      const row = leading ? 40 + gap : 0;
      const afterRow = row + 20 + gap;
      return placed(tree, reply({
        1: [0, 0, 100, 100], 3: box(row, 20),
        5: box(afterRow + (trailing ? 56 + gap : 0) + stale, 20), 6: [0, outsideTop, 20, 20],
        ...(leading ? { 2: box(0, 40) } : {}),
        ...(trailing ? { 4: box(afterRow, 56) } : {}),
      }, allIn(tree.nodes.map((n) => n.id)), {
        spacers: {
          ...(leading ? { 2: { axis, extent: 40, gap } } : {}),
          ...(trailing ? { 4: { axis, extent: 56, gap } } : {}),
        },
      }));
    };
    const before = capture(false, true), fresh = capture(true, false);
    expect(treeDifference(before.nodes, fresh.nodes)).toBeNull();
    expect(frameDifferences(before, fresh)).toEqual([]);
    expect(frameDifferences(fresh, before)).toEqual([]);
    expect(frameDifferences(capture(false, true, 100, 1), fresh).map((l) => l.split(' is at')[0]))
      .toEqual(['footer', 'outside']);
  }
});

test('the drawn spacer and footer must agree with the runner extent and both snapped edges', () => {
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: {} },
    { id: 2, parent: 1, type: 'View', props: { dataset: '{"exact-list-spacer":""}' } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'footer' } },
  ] };
  const capture = (extent, { drawn = extent, footer = drawn, height = 10.5 } = {}) => placed(tree, {
    ...reply({
      1: [0, 0, 320, 740], 2: [0, 0, 320, drawn], 3: [0, footer, 320, height],
    }, { 1: 1, 2: 2, 3: 2 }, {
      spaceOwners: { 1: null, 2: 1 },
      origins: { 2: [0, 0], 3: [0, extent] },
      spacers: { 2: { axis: 'y', extent, gap: 0 } },
    }),
    sizes: { 3: [320, 10.25] },
  });
  const fresh = capture(112);
  expect(frameDifferences(capture(112, { drawn: 168 }), fresh).map((l) => l.split(' is at')[0]))
    .toEqual(['View#2', 'footer']);
  expect(frameDifferences(capture(155.25, { drawn: 155.5, height: 10 }), fresh)).toEqual([]);
  expect(frameDifferences(capture(155.25, { drawn: 155.5, height: 11 }), fresh).map((l) => l.split(' is at')[0]))
    .toEqual(['footer']);
});

test('a box a fresh build places elsewhere is named once, by its outermost node, whatever the rebuilt tree numbers it', () => {
  const tree = (ids) => ({ nodes: [
    { id: ids[0], parent: null, type: 'column', props: {} },
    { id: ids[1], parent: ids[0], type: 'list', props: { testId: 'info-list' } },
    { id: ids[2], parent: ids[1], type: 'row', props: {} },
    { id: ids[3], parent: ids[0], type: 'text', props: {} },
  ] });
  const frames = (ids, row) => ({ [ids[0]]: [0, 0, 364, 600], [ids[1]]: [0, 0, 364, 600], [ids[2]]: row, [ids[3]]: [16, 560, 100, 20.4] });
  const spaces = (ids) => ({ [ids[0]]: 1, [ids[1]]: 1, [ids[2]]: 2, [ids[3]]: 1 });
  const before = placed(tree([1, 2, 3, 4]), reply(frames([1, 2, 3, 4], [0, 10, 364, 44]), spaces([1, 2, 3, 4])));
  // The same screen built again, its nodes numbered anew and the text half a point off
  const same = placed(tree([9, 10, 11, 12]), reply({ ...frames([9, 10, 11, 12], [0, 10, 364, 44]), 12: [16, 560.5, 100, 20.4] }, spaces([9, 10, 11, 12])));
  expect(treeDifference(before.nodes, same.nodes)).toBeNull();
  expect(frameDifferences(before, same)).toEqual([]);
  // The row inset as UIKit insets it when built fresh
  const inset = placed(tree([9, 10, 11, 12]), reply(frames([9, 10, 11, 12], [20, 10, 324, 44]), spaces([9, 10, 11, 12])));
  const lines = frameDifferences(before, inset);
  expect(lines).toHaveLength(1);
  expect(lines[0]).toStartWith('row#3 is at (0, 10) 364×44 after the steps and at (20, 10) 324×44 when built fresh');
  // A list that moved names the list, not each row inside it
  const moved = placed(tree([9, 10, 11, 12]), reply({ ...frames([9, 10, 11, 12], [20, 10, 324, 44]), 10: [20, 0, 344, 600] }, spaces([9, 10, 11, 12])));
  expect(frameDifferences(before, moved).map((l) => l.split(' is at')[0])).toEqual(['info-list']);
});

test('a fold can move the document head without moving any content', () => {
  const capture = (y, title = 'Sections', row = 82) => placed({ nodes: [
    { id: 1, parent: null, type: 'View', props: {} },
    { id: 2, parent: 1, type: 'Head', props: { headTitle: title } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'results' } },
  ] }, reply({ 1: [0, 0, 547, 635], 2: [0, y, 0, 0], 3: [0, row, 547, 553] }, allIn([1, 2, 3])));
  const folded = capture(24);
  expect(frameDifferences(folded, capture(82))).toEqual([]);
  expect(treeDifference(folded.nodes, capture(82, 'Results').nodes)).not.toBeNull();
  expect(frameDifferences(folded, capture(82, 'Sections', 84)).map(line => line.split(' is at')[0])).toEqual(['results']);
});

test('a rebuild that shows another tree is told apart from one that shows the same', () => {
  const empty = reply({}, {});
  const tree = (editing) => ({ nodes: [
    { id: 1, parent: null, type: 'column', props: {} },
    { id: 2, parent: 1, type: editing ? 'input' : 'text', props: editing ? { value: 'Towering Peaks' } : {} },
  ] });
  const editing = placed(tree(true), empty), shown = placed(tree(false), empty);
  expect(treeDifference(editing.nodes, shown.nodes)).toBe('/column0/input0');
  expect(treeDifference(editing.nodes, placed(tree(true), empty).nodes)).toBeNull();
  const relabeled = placed({ nodes: [{ id: 1, parent: null, type: 'column', props: {} }, { id: 2, parent: 1, type: 'input', props: { value: 'Peaks' } }] }, empty);
  expect(treeDifference(editing.nodes, relabeled.nodes)).toBe('/column0/input0');
  // A field the rebuild left without its focus: the keyboard went down with it
  const focused = placed({ nodes: [{ id: 1, parent: null, type: 'column', props: {} }, { id: 2, parent: 1, type: 'input', props: { value: 'Towering Peaks' }, focused: true }] }, empty);
  expect(treeDifference(focused.nodes, editing.nodes)).toBe('/column0/input0');
});

test('a box with null coordinates (behind a perspective eye) is skipped by the fresh-build comparison while finite siblings still compare', () => {
  const tree = { nodes: [
    { id: 1, parent: null, type: 'column', props: {} },
    { id: 2, parent: 1, type: 'box', props: { testId: 'wide' } },
    { id: 3, parent: 1, type: 'box', props: { testId: 'sibling' } },
  ] };
  const sp = allIn([1, 2, 3]);
  const before = placed(tree, reply({ 1: [0, 0, 390, 844], 2: [null, null, null, null], 3: [60, 240, 120, 44] }, sp));
  expect(before.boxes.has('/column0/box0')).toBe(false);
  expect(before.boxes.has('/column0/box1')).toBe(true);
  const same = placed(tree, reply({ 1: [0, 0, 390, 844], 2: [null, null, null, null], 3: [60, 240, 120, 44] }, sp));
  expect(frameDifferences(before, same)).toEqual([]);
  const shifted = placed(tree, reply({ 1: [0, 0, 390, 844], 2: [null, null, null, null], 3: [80, 240, 120, 44] }, sp));
  expect(frameDifferences(before, shifted).map((l) => l.split(' is at')[0])).toEqual(['sibling']);
});

test('fresh-build comparison fails when a boxes reply omits required maps or per-box space ids', async () => {
  const tree = { nodes: [
    { id: 1, parent: null, type: 'column', props: {} },
    { id: 2, parent: 1, type: 'box', props: { testId: 'sibling' } },
  ] };
  const boxes = { 1: [0, 0, 390, 844], 2: [60, 240, 120, 44] };
  const spaces = allIn([1, 2]);
  expect(() => placed(tree, undefined)).toThrow('boxes: missing boxes map');
  expect(() => placed(tree, null)).toThrow('boxes: missing boxes map');
  expect(() => placed(tree, { boxes })).toThrow('boxes: invalid scale');
  expect(() => placed(tree, { scale: 0, boxes })).toThrow('boxes: invalid scale');
  expect(() => placed(tree, { scale: 2, boxes })).toThrow('boxes: missing origins map');
  for (const map of ['sizes', 'spaces', 'spaceOwners', 'spacers', 'anchors', 'stickies', 'stickyRules', 'timelines']) {
    const incomplete = reply(boxes, spaces);
    delete incomplete[map];
    expect(() => placed(tree, incomplete)).toThrow(`boxes: missing ${map} map`);
  }
  expect(() => placed(tree, reply(boxes, { 1: 1 }))).toThrow('boxes: missing space id for #2');
  expect(() => placed(tree, reply(boxes, { 1: 1, 2: 0 }))).toThrow('boxes: missing space id for #2');
  expect(() => placed(tree, reply(boxes, spaces, { spaceOwners: {} }))).toThrow('boxes: missing space owner for space 1');
  expect(() => placed(tree, reply(boxes, spaces, { spaceOwners: { 1: 99 } }))).toThrow('boxes: invalid space owner 99 for space 1');
  expect(() => placed(tree, reply(boxes, spaces, { origins: { 2: [1] } }))).toThrow('boxes: invalid origin for #2');
  expect(() => placed(tree, reply(boxes, spaces, { spacers: { 2: { axis: 'z', extent: 10 } } }))).toThrow('boxes: invalid spacer for #2');
  expect(() => placed(tree, reply(boxes, spaces, { spacers: { 2: { axis: 'y', extent: Number.NaN } } }))).toThrow('boxes: invalid spacer for #2');
  expect(() => placed(tree, reply(boxes, spaces, { anchors: { 2: [99, 'flow'] } }))).toThrow('boxes: invalid anchor 99 for #2');
  expect(() => placed(tree, reply(boxes, spaces, { anchors: { 2: ['flow'] } }))).toThrow('boxes: invalid anchor for #2');
  expect(() => placed(tree, reply(boxes, spaces, {
    stickies: { 2: { offset: [0, null], sources: [2] } },
    stickyRules: { 2: [1, 0, null, null, null] },
  }))).toThrow('boxes: invalid sticky offset for #2');

  let boxesCalls = 0;
  const session = {
    clock: async () => ({ settled: true }),
    op: async ({ op }) => {
      if (op === 'tree') return tree;
      if (op === 'state') return { keyboard: { visible: false } };
      if (op === 'rebuild') return { rebuilt: true };
      if (op === 'boxes') return ++boxesCalls === 1 ? { generation: 1, ...reply(boxes, spaces) } : { generation: 2 };
      return {};
    },
  };
  const notes = [], failures = [];
  await compareWithFreshBuild(session, 'missing boxes', notes, failures);
  expect(notes).toEqual([]);
  expect(failures).toHaveLength(1);
  expect(failures[0]).toContain('missing boxes: the comparison with a fresh build: boxes: missing boxes map');
});

test('props differing only in object key order at any depth compare as the same tree, while array order and nested value changes still differ', () => {
  const empty = reply({}, {});
  const tree = (props) => ({ nodes: [
    { id: 1, parent: null, type: 'View', props: {} },
    { id: 2, parent: 1, type: 'TextInput', props },
  ] });
  const topA = placed(tree({ id: 'open-file', value: '' }), empty);
  const topB = placed(tree({ value: '', id: 'open-file' }), empty);
  expect(treeDifference(topA.nodes, topB.nodes)).toBeNull();
  expect(topA.nodes.get('/View0/TextInput0')).toBe('[{"id":"open-file","value":""},false]');
  expect(topB.nodes.get('/View0/TextInput0')).toBe(topA.nodes.get('/View0/TextInput0'));

  const nestedA = placed(tree({
    id: 'field',
    meta: { z: 1, nested: { b: true, a: null }, '10': 'ten', '2': 'two' },
    items: [{ y: 2, x: 1 }, { d: 4, c: 3 }],
    extra: undefined,
  }), empty);
  const nestedB = placed(tree({
    items: [{ x: 1, y: 2 }, { c: 3, d: 4 }],
    meta: { '2': 'two', nested: { a: null, b: true }, '10': 'ten', z: 1 },
    id: 'field',
  }), empty);
  expect(treeDifference(nestedA.nodes, nestedB.nodes)).toBeNull();
  expect(nestedA.nodes.get('/View0/TextInput0')).toBe('[{"id":"field","items":[{"x":1,"y":2},{"c":3,"d":4}],"meta":{"2":"two","10":"ten","nested":{"a":null,"b":true},"z":1}},false]');
  expect(nestedB.nodes.get('/View0/TextInput0')).toBe(nestedA.nodes.get('/View0/TextInput0'));

  const nest = (depth, flip, leaf = 1) => {
    let cur = flip ? { b: 2, a: leaf } : { a: leaf, b: 2 };
    for (let i = 0; i < depth; i++) cur = flip ? { level: i, child: cur } : { child: cur, level: i };
    return cur;
  };
  const deepA = placed(tree({ meta: nest(80, false) }), empty);
  const deepB = placed(tree({ meta: nest(80, true) }), empty);
  const deepChanged = placed(tree({ meta: nest(80, true, 99) }), empty);
  expect(treeDifference(deepA.nodes, deepB.nodes)).toBeNull();
  expect(treeDifference(deepA.nodes, deepChanged.nodes)).toBe('/View0/TextInput0');

  const reorderedArray = placed(tree({
    id: 'field',
    meta: { z: 1, nested: { a: null, b: true }, '10': 'ten', '2': 'two' },
    items: [{ c: 3, d: 4 }, { x: 1, y: 2 }],
  }), empty);
  expect(treeDifference(nestedA.nodes, reorderedArray.nodes)).toBe('/View0/TextInput0');

  const changedNested = placed(tree({
    id: 'field',
    meta: { z: 1, nested: { a: null, b: false }, '10': 'ten', '2': 'two' },
    items: [{ x: 1, y: 2 }, { c: 3, d: 4 }],
  }), empty);
  expect(treeDifference(nestedA.nodes, changedNested.nodes)).toBe('/View0/TextInput0');

  const missingNestedKey = placed(tree({
    id: 'field',
    meta: { z: 1, nested: { a: null }, '10': 'ten', '2': 'two' },
    items: [{ x: 1, y: 2 }, { c: 3, d: 4 }],
  }), empty);
  expect(treeDifference(nestedA.nodes, missingNestedKey.nodes)).toBe('/View0/TextInput0');
});

test('fresh-build comparison runs and catches layout drift when a host returns props in different key orders', async () => {
  const trees = [
    { nodes: [
      { id: 1, parent: null, type: 'View', props: {} },
      { id: 2, parent: 1, type: 'TextInput', props: { value: '', id: 'open-file', meta: { b: 2, a: 1 } } },
    ] },
    { nodes: [
      { id: 9, parent: null, type: 'View', props: {} },
      { id: 10, parent: 9, type: 'TextInput', props: { meta: { a: 1, b: 2 }, id: 'open-file', value: '' } },
    ] },
    { nodes: [
      { id: 9, parent: null, type: 'View', props: {} },
      { id: 10, parent: 9, type: 'TextInput', props: { id: 'open-file', meta: { b: 2, a: 1 }, value: '' } },
    ] },
  ];
  const replies = [
    reply({ 1: [0, 0, 390, 844], 2: [0, 10, 364, 44] }, allIn([1, 2])),
    reply({ 9: [0, 0, 390, 844], 10: [0, 30, 364, 44] }, allIn([9, 10])),
    reply({ 9: [0, 0, 390, 844], 10: [0, 30, 364, 44] }, allIn([9, 10])),
  ];
  let treeReads = 0, boxReads = 0;
  const session = {
    clock: async () => ({ settled: true }),
    op: async ({ op }) => {
      if (op === 'tree') return trees[Math.min(treeReads++, trees.length - 1)];
      if (op === 'boxes') return replies[Math.min(boxReads++, replies.length - 1)];
      if (op === 'state') return { keyboard: { visible: false } };
      if (op === 'rebuild') return { rebuilt: true };
      return {};
    },
  };
  const notes = [], failures = [];
  jest.useFakeTimers();
  try {
    let settled = false, retries = 0;
    const compared = compareWithFreshBuild(session, 'reordered props', notes, failures).finally(() => { settled = true; });
    for (let steps = 0; !settled && steps < 10; steps++) {
      for (let ticks = 0; !settled && jest.getTimerCount() === 0 && ticks < 32; ticks++) await Promise.resolve();
      if (!settled && jest.getTimerCount() > 0) {
        retries++;
        jest.advanceTimersByTime(100);
      }
    }
    expect(settled).toBe(true);
    await compared;
    expect(retries).toBe(1);
  } finally {
    jest.useRealTimers();
  }
  expect(notes).toEqual([]);
  expect(failures).toHaveLength(1);
  expect(failures[0]).toContain('TextInput#2 is at (0, 10) 364×44 after the steps and at (0, 30) 364×44 when built fresh');
  expect(treeReads).toBe(3);
});

test("a virtualized list's spacer, sized from estimates when built fresh and from measured rows after the steps, is no difference, nor is the shift it gives what follows it", async () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  const tree = { nodes: [
    { id: 1, parent: null, type: 'column', props: {} },
    { id: 2, parent: 1, type: 'list', props: { testId: 'diary', estimatedItemHeight: 56 } },
    { id: 3, parent: 2, type: 'View', props: {} },
    { id: 4, parent: 3, type: 'text', props: { testId: 'meal-3-title' } },
    { id: 5, parent: 2, type: 'View', props: { dataset: spacerData } },
    { id: 6, parent: 2, type: 'View', props: {} },
    { id: 7, parent: 6, type: 'button', props: { testId: 'add-meal' } },
    { id: 8, parent: 1, type: 'View', props: { testId: 'outside-footer' } },
  ] };
  const spaces = { 1: 1, 2: 1, 3: 2, 4: 2, 5: 2, 6: 2, 7: 2, 8: 1 };
  const spaceOwners = { 1: null, 2: 2 };
  const snap = (spacerHeight, trailTop, footerTop = 700, overrides = {}) => reply(
    {
      1: [0, 0, 320, 740], 2: [0, 0, 320, 700], 3: [0, 1100, 320, 77], 4: [20, 1116, 120, 19],
      5: [0, 1177, 320, spacerHeight], 6: [0, trailTop, 320, 293], 7: [96, trailTop + 200, 127, 44],
      8: [0, footerTop, 320, 40], ...overrides,
    },
    spaces,
    { spaceOwners, spacers: { 5: { axis: 'y', extent: spacerHeight } } },
  );
  // Positive and negative main-axis deltas (measured taller or shorter than estimate) both match
  const before = placed(tree, snap(155, 1332)), fresh = placed(tree, snap(112, 1289));
  expect(frameDifferences(before, fresh)).toEqual([]);
  expect(frameDifferences(placed(tree, snap(60, 1237)), fresh)).toEqual([]);

  // A row before the spacer, trailing content off beyond the spacer shift, or stuck trailing content still differ
  const kept = placed(tree, snap(112, 1289, 700, { 3: [0, 1100, 320, 90] }));
  expect(frameDifferences(before, kept).map((l) => l.split(' is at')[0])).toEqual(['View#3']);
  const trail = placed(tree, snap(112, 1280));
  expect(frameDifferences(before, trail)).toEqual([
    "View#6 is at (0, 1332) 320×293 after the steps ((0, 1289) 320×293 after the list spacer's shift) and at (0, 1280) 320×293 when built fresh: the host kept layout from what happened before, which a person sees until something re-renders",
  ]);
  const stuck = placed(tree, snap(112, 1332));
  expect(frameDifferences(before, stuck)).toEqual([
    "View#6 is at (0, 1332) 320×293 after the steps ((0, 1289) 320×293 after the list spacer's shift) and at (0, 1332) 320×293 when built fresh: the host kept layout from what happened before, which a person sees until something re-renders",
  ]);
  // A sibling outside the list never receives the list's spacer shift
  const outsideMoved = placed(tree, snap(112, 1289, 657));
  expect(frameDifferences(before, outsideMoved).map((l) => l.split(' is at')[0])).toEqual(['outside-footer']);

  // End-to-end fresh-build comparison settles immediately with no retry sleep even when rebuilt IDs and space IDs change
  const rebuiltTree = { nodes: tree.nodes.map((n) => ({ ...n, id: n.id + 10, parent: n.parent == null ? null : n.parent + 10 })) };
  const rebuiltBoxes = Object.fromEntries(Object.entries(snap(112, 1289).boxes).map(([k, v]) => [Number(k) + 10, v]));
  const rebuiltSpaces = { 11: 9, 12: 9, 13: 10, 14: 10, 15: 10, 16: 10, 17: 10, 18: 9 };
  let treeReads = 0, boxReads = 0;
  const session = {
    clock: async () => ({ settled: true }),
    op: async ({ op }) => {
      if (op === 'tree') return treeReads++ === 0 ? tree : rebuiltTree;
      if (op === 'boxes') return boxReads++ === 0
        ? snap(155, 1332)
        : reply(rebuiltBoxes, rebuiltSpaces, { spaceOwners: { 9: null, 10: 12 }, spacers: { 15: { axis: 'y', extent: 112 } } });
      if (op === 'state') return { keyboard: { visible: false } };
      if (op === 'rebuild') return { rebuilt: true };
      return {};
    },
  };
  const notes = [], failures = [];
  await compareWithFreshBuild(session, 'diary', notes, failures);
  expect(notes).toEqual([]);
  expect(failures).toEqual([]);
  expect(treeReads).toBe(2);
  expect(boxReads).toBe(2);
});

test('leading and multiple spacers accumulate unsnapped extents along the collection axis, including 1-point-high horizontal lists, and catch cross-axis or origin drift', () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  // Vertical list with leading spacer, mounted row, trailing spacer, and trailing fixed content
  const vTree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'feed', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: {} },
    { id: 4, parent: 3, type: 'Text', props: { testId: 'row-title' } },
    { id: 5, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 6, parent: 1, type: 'View', props: { testId: 'trail' } },
  ] };
  const vSpaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2, 6: 2 };
  const vBefore = placed(vTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 4000], 3: [0, 4000, 320, 80], 4: [16, 4010, 200, 20], 5: [0, 4080, 320, 1810], 6: [0, 5890, 320, 100] },
    vSpaces,
    { spacers: { 2: { axis: 'y', extent: 4000 }, 5: { axis: 'y', extent: 1810 } } },
  ));
  const vFresh = placed(vTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 2500], 3: [0, 2500, 320, 80], 4: [16, 2510, 200, 20], 5: [0, 2580, 320, 1750], 6: [0, 4330, 320, 100] },
    vSpaces,
    { spacers: { 2: { axis: 'y', extent: 2500 }, 5: { axis: 'y', extent: 1750 } } },
  ));
  expect(frameDifferences(vBefore, vFresh)).toEqual([]);

  // A vertical spacer's own cross-axis width drift is reported and does not shift following siblings on x
  const wideSpacer = placed(vTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 360, 2500], 3: [0, 2500, 320, 80], 4: [16, 2510, 200, 20], 5: [0, 2580, 320, 1750], 6: [0, 4330, 320, 100] },
    vSpaces,
    { spacers: { 2: { axis: 'y', extent: 2500 }, 5: { axis: 'y', extent: 1750 } } },
  ));
  expect(frameDifferences(wideSpacer, vFresh).map((l) => l.split(' is at')[0])).toEqual(['View#2']);

  // A vertical spacer's own x-origin drift is reported while its height delta still accounts for trailing y
  const shiftedOrigin = placed(vTree, reply(
    { 1: [0, 0, 320, 740], 2: [20, 0, 320, 4000], 3: [0, 4000, 320, 80], 4: [16, 4010, 200, 20], 5: [0, 4080, 320, 1810], 6: [0, 5890, 320, 100] },
    vSpaces,
    { spacers: { 2: { axis: 'y', extent: 4000 }, 5: { axis: 'y', extent: 1810 } } },
  ));
  expect(frameDifferences(shiftedOrigin, vFresh).map((l) => l.split(' is at')[0])).toEqual(['View#2']);

  // 2x display pixel-snapped spacers: alternating 49.75-point spacers with 50.25-point kept rows vs 50-point
  // fresh estimates all draw 50 points tall in both builds, yet the fourth spacer starts at 300 vs 301.
  const snapTree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'snapped', virtualized: true, estimatedItemHeight: 50 } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: {} },
    { id: 4, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 5, parent: 1, type: 'View', props: {} },
    { id: 6, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 7, parent: 1, type: 'View', props: {} },
    { id: 8, parent: 1, type: 'View', props: { dataset: spacerData } },
  ] };
  const snapSpaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2, 6: 2, 7: 2, 8: 2 };
  const snapOwners = { 1: null, 2: 1 };
  const snapBefore = placed(snapTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 50], 3: [0, 50, 320, 50], 4: [0, 100, 320, 50], 5: [0, 150, 320, 50], 6: [0, 200, 320, 50], 7: [0, 250, 320, 50], 8: [0, 300, 320, 50] },
    snapSpaces,
    {
      scale: 2,
      spaceOwners: snapOwners,
      origins: { 1: [0, 0], 2: [0, 0], 3: [0, 49.75], 4: [0, 100], 5: [0, 149.75], 6: [0, 200], 7: [0, 249.75], 8: [0, 300] },
      spacers: { 2: { axis: 'y', extent: 49.75 }, 4: { axis: 'y', extent: 49.75 }, 6: { axis: 'y', extent: 49.75 }, 8: { axis: 'y', extent: 49.75 } },
    },
  ));
  const snapFresh = placed(snapTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 50], 3: [0, 50, 320, 50.5], 4: [0, 100.5, 320, 50], 5: [0, 150.5, 320, 50], 6: [0, 200.5, 320, 50], 7: [0, 250.5, 320, 50.5], 8: [0, 301, 320, 50] },
    snapSpaces,
    {
      scale: 2,
      spaceOwners: snapOwners,
      origins: { 1: [0, 0], 2: [0, 0], 3: [0, 50], 4: [0, 100.25], 5: [0, 150.25], 6: [0, 200.5], 7: [0, 250.5], 8: [0, 300.75] },
      spacers: { 2: { axis: 'y', extent: 50 }, 4: { axis: 'y', extent: 50 }, 6: { axis: 'y', extent: 50 }, 8: { axis: 'y', extent: 50 } },
    },
  ));
  expect(frameDifferences(snapBefore, snapFresh)).toEqual([]);
  // Genuine drift on the fourth spacer still fails
  const snapDrifted = placed(snapTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 50], 3: [0, 50, 320, 50], 4: [0, 100, 320, 50], 5: [0, 150, 320, 50], 6: [0, 200, 320, 50], 7: [0, 250, 320, 50], 8: [0, 299, 320, 50] },
    snapSpaces,
    {
      scale: 2,
      spaceOwners: snapOwners,
      origins: { 1: [0, 0], 2: [0, 0], 3: [0, 49.75], 4: [0, 100], 5: [0, 149.75], 6: [0, 200], 7: [0, 249.75], 8: [0, 299] },
      spacers: { 2: { axis: 'y', extent: 49.75 }, 4: { axis: 'y', extent: 49.75 }, 6: { axis: 'y', extent: 49.75 }, 8: { axis: 'y', extent: 49.75 } },
    },
  ));
  expect(frameDifferences(snapDrifted, snapFresh).map((l) => l.split(' is at')[0])).toEqual(['View#8']);

  // 1-point-high horizontal virtualized list using default estimate: axis comes from CollectionSnapshot.horizontal
  const hTree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'strip', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'card' } },
    { id: 4, parent: 3, type: 'Text', props: { testId: 'card-label' } },
  ] };
  const hSpaces = { 1: 1, 2: 2, 3: 2, 4: 2 };
  const hBefore = placed(hTree, reply(
    { 1: [0, 0, 320, 1], 2: [0, 0, 400, 1], 3: [400, 0, 140, 1], 4: [412, 0, 100, 1] },
    hSpaces,
    { spacers: { 2: { axis: 'x', extent: 400 } } },
  ));
  const hFresh = placed(hTree, reply(
    { 1: [0, 0, 320, 1], 2: [0, 0, 300, 1], 3: [300, 0, 140, 1], 4: [312, 0, 100, 1] },
    hSpaces,
    { spacers: { 2: { axis: 'x', extent: 300 } } },
  ));
  expect(frameDifferences(hBefore, hFresh)).toEqual([]);
  const hBadCard = placed(hTree, reply(
    { 1: [0, 0, 320, 1], 2: [0, 0, 300, 1], 3: [315, 0, 140, 1], 4: [327, 0, 100, 1] },
    hSpaces,
    { spacers: { 2: { axis: 'x', extent: 300 } } },
  ));
  expect(frameDifferences(hBefore, hBadCard).map((l) => l.split(' is at')[0])).toEqual(['card']);
  const hBadSpacerHeight = placed(hTree, reply(
    { 1: [0, 0, 320, 1], 2: [0, 0, 400, 2], 3: [400, 0, 140, 1], 4: [412, 0, 100, 1] },
    hSpaces,
    { spacers: { 2: { axis: 'x', extent: 400 } } },
  ));
  expect(frameDifferences(hBadSpacerHeight, hFresh).map((l) => l.split(' is at')[0])).toEqual(['View#2']);
  // Mismatched spacer axes between builds are never treated as a valid spacer shift
  const hWrongAxis = placed(hTree, reply(
    { 1: [0, 0, 320, 1], 2: [0, 0, 300, 1], 3: [300, 0, 140, 1], 4: [312, 0, 100, 1] },
    hSpaces,
    { spacers: { 2: { axis: 'y', extent: 1 } } },
  ));
  expect(frameDifferences(hBefore, hWrongAxis).map((l) => l.split(' is at')[0])).toEqual(['View#2', 'card']);
});

test('coordinate comparisons use integer hundredths so exact one-point drift is never lost to float subtraction', () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { virtualized: true, estimatedItemHeight: 47 } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'trail' } },
  ] };
  const spaces = { 1: 1, 2: 2, 3: 2 };
  // Spacer 56.67 vs 47 (delta 9.67) and trailing origin 128.67 vs 118: residual is exactly 1.00 pt
  // (float subtraction gave 0.9999999999999858).
  const before = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 56.67], 3: [0, 128.67, 320, 44] },
    spaces,
    { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 128.67] }, spacers: { 2: { axis: 'y', extent: 56.67 } } },
  ));
  const fresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 47], 3: [0, 118, 320, 44] },
    spaces,
    { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 118] }, spacers: { 2: { axis: 'y', extent: 47 } } },
  ));
  expect(frameDifferences(before, fresh)).toEqual([
    "trail is at (0, 128.67) 320×44 after the steps ((0, 119) 320×44 after the list spacer's shift) and at (0, 118) 320×44 when built fresh: the host kept layout from what happened before, which a person sees until something re-renders",
  ]);
  // 0.99 pt residual still passes
  const within = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 47], 3: [0, 118.01, 320, 44] },
    spaces,
    { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 118.01] }, spacers: { 2: { axis: 'y', extent: 47 } } },
  ));
  expect(frameDifferences(before, within)).toEqual([]);

  // 2x display: spacers of 112.2 and 112 starting at zero both snap to drawn y=112.
  // A stale footer at y=113 must FAIL against fresh y=112 rather than hiding behind a 0.2 unsnapped subtraction.
  const snap2xBefore = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 113, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 113] }, spacers: { 2: { axis: 'y', extent: 112.2 } } },
  ));
  const snap2xFresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 112] }, spacers: { 2: { axis: 'y', extent: 112 } } },
  ));
  expect(frameDifferences(snap2xBefore, snap2xFresh).map((l) => l.split(' is at')[0])).toEqual(['trail']);
  const snap2xClean = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 112.2] }, spacers: { 2: { axis: 'y', extent: 112.2 } } },
  ));
  expect(frameDifferences(snap2xClean, snap2xFresh)).toEqual([]);

  // 2x display where a +0.2 spacer delta pushes a 162.1 origin across a pixel boundary to 162.3 -> drawn 162.5
  const crossFresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 162, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 162.1] }, spacers: { 2: { axis: 'y', extent: 112 } } },
  ));
  const crossClean = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 162.5, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 162.3] }, spacers: { 2: { axis: 'y', extent: 112.2 } } },
  ));
  expect(frameDifferences(crossClean, crossFresh)).toEqual([]);
  const crossDrifted = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 163.5, 320, 44] },
    spaces,
    { scale: 2, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 163.3] }, spacers: { 2: { axis: 'y', extent: 112.2 } } },
  ));
  expect(frameDifferences(crossDrifted, crossFresh).map((l) => l.split(' is at')[0])).toEqual(['trail']);

  // 3x display: +1 device pixel (+1/3 pt) from 337/3 (r2 = 112.33) expects 338/3 (r2 = 112.67); both ±1.00 pt fail
  const thirdFresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 100], 3: [0, 112.33, 320, 44] },
    spaces,
    { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 337 / 3] }, spacers: { 2: { axis: 'y', extent: 100 } } },
  ));
  const thirdClean = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 100.33], 3: [0, 112.67, 320, 44] },
    spaces,
    { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 338 / 3] }, spacers: { 2: { axis: 'y', extent: 100 + 1 / 3 } } },
  ));
  expect(frameDifferences(thirdClean, thirdFresh)).toEqual([]);
  for (const badY of [111.67, 113.67]) {
    const thirdBad = placed(tree, reply(
      { 1: [0, 0, 320, 740], 2: [0, 0, 320, 100.33], 3: [0, badY, 320, 44] },
      spaces,
      { scale: 3, spaceOwners: { 1: null, 2: 1 }, origins: { 1: [0, 0], 2: [0, 0], 3: [0, badY] }, spacers: { 2: { axis: 'y', extent: 100 + 1 / 3 } } },
    ));
    expect(frameDifferences(thirdBad, thirdFresh).map((l) => l.split(' is at')[0])).toEqual(['trail']);
  }

  // Non-spacer fast path also catches 1.00 pt float-subtraction cases like 1.2 vs 0.2
  const plain = { nodes: [{ id: 1, parent: null, type: 'View', props: { testId: 'box' } }] };
  const pa = placed(plain, reply({ 1: [0, 1.2, 100, 40] }, { 1: 1 }));
  const pb = placed(plain, reply({ 1: [0, 0.2, 100, 40] }, { 1: 1 }));
  expect(frameDifferences(pa, pb).map((l) => l.split(' is at')[0])).toEqual(['box']);
});

test('spacer shifts follow each descendant’s containing block, stay inside one coordinate space, and ignore non-spacer nodes', () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  // List (1) -> Spacer (2, +43) -> Static footer (3) ->
  //   - abs-top (4, position: absolute; top: 10, CB = List 1) -> abs-top-child (5)
  //   - abs-static-y (6, position: absolute; right: 10; top/bottom auto, static Y in footer 3)
  //   - overflow-strip (7) -> strip-chip (8, inner scroller space 3)
  //   - hoisted-modal (9, window space 1)
  //   -> Relative footer (10) -> abs-in-rel (11, position: absolute; top: 10, CB = footer 10)
  //   -> Direct abs child of list (12, position: absolute; top: 12, CB = List 1)
  //   -> Transformed footer (13) -> fixed-in-cb (14, position: fixed; top: 8, CB = footer 13)
  //   -> Null-box wrapper (15) -> wrap-child (16)
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'outer', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'static-footer' } },
    { id: 4, parent: 3, type: 'View', props: { testId: 'abs-top' } },
    { id: 5, parent: 4, type: 'Text', props: { testId: 'abs-top-child' } },
    { id: 6, parent: 3, type: 'View', props: { testId: 'abs-static-y' } },
    { id: 7, parent: 3, type: 'View', props: { testId: 'overflow-strip' } },
    { id: 8, parent: 7, type: 'View', props: { testId: 'strip-chip' } },
    { id: 9, parent: 3, type: 'View', props: { testId: 'hoisted-modal' } },
    { id: 10, parent: 1, type: 'View', props: { testId: 'rel-footer' } },
    { id: 11, parent: 10, type: 'View', props: { testId: 'abs-in-rel' } },
    { id: 12, parent: 1, type: 'View', props: { testId: 'direct-abs' } },
    { id: 13, parent: 1, type: 'View', props: { testId: 'cb-footer' } },
    { id: 14, parent: 13, type: 'View', props: { testId: 'fixed-in-cb' } },
    { id: 15, parent: 1, type: 'View', props: { testId: 'perspective-wrap' } },
    { id: 16, parent: 15, type: 'View', props: { testId: 'wrap-child' } },
  ] };
  const anchors = {
    4: [1, 1],
    6: [1, 'flow'],
    9: [null, null],
    11: [10, 10],
    12: [1, 1],
    14: [13, 13],
  };
  const beforeSpaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2, 6: 2, 7: 2, 8: 3, 9: 1, 10: 2, 11: 2, 12: 2, 13: 2, 14: 2, 15: 2, 16: 2 };
  const freshSpaces = { 1: 9, 2: 10, 3: 10, 4: 10, 5: 10, 6: 10, 7: 10, 8: 11, 9: 9, 10: 10, 11: 10, 12: 10, 13: 10, 14: 10, 15: 10, 16: 10 };
  const beforeOwners = { 1: null, 2: 1, 3: 7 };
  const freshOwners = { 9: null, 10: 1, 11: 7 };
  const makeBoxes = (spacerH, overrides = {}) => ({
    1: [0, 0, 320, 740],
    2: [0, 0, 320, spacerH],
    3: [0, spacerH, 320, 100],
    4: [10, 10, 20, 20],
    5: [12, 12, 16, 16],
    6: [290, spacerH, 20, 20],
    7: [0, spacerH + 20, 320, 44],
    8: [12, 8, 80, 28],
    9: [40, 200, 240, 180],
    10: [0, spacerH + 100, 320, 80],
    11: [10, spacerH + 110, 20, 20],
    12: [0, 12, 20, 20],
    13: [0, spacerH + 180, 320, 60],
    14: [0, spacerH + 188, 20, 20],
    15: [null, null, null, null],
    16: [16, spacerH + 240, 288, 44],
    ...overrides,
  });
  const before = placed(tree, reply(makeBoxes(155), beforeSpaces, { spaceOwners: beforeOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors }));
  const fresh = placed(tree, reply(makeBoxes(112), freshSpaces, { spaceOwners: freshOwners, spacers: { 2: { axis: 'y', extent: 112 } }, anchors }));
  expect(frameDifferences(before, fresh)).toEqual([]);

  // An absolutely positioned badge anchored to the list that erroneously moved by 43 pt with the static footer FAILS
  const badBadge = placed(tree, reply(
    makeBoxes(155, { 4: [10, 53, 20, 20], 5: [12, 55, 16, 16] }),
    beforeSpaces,
    { spaceOwners: beforeOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(badBadge, fresh).map((l) => l.split(' is at')[0])).toEqual(['abs-top']);

  // A badge whose vertical position is static (auto top/bottom) in the static footer that failed to move FAILS
  const stuckStaticY = placed(tree, reply(
    makeBoxes(155, { 6: [290, 112, 20, 20] }),
    beforeSpaces,
    { spaceOwners: beforeOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(stuckStaticY, fresh).map((l) => l.split(' is at')[0])).toEqual(['abs-static-y']);

  // A direct absolute child of the list that erroneously moved with the spacer FAILS
  const badDirectAbs = placed(tree, reply(
    makeBoxes(155, { 12: [0, 55, 20, 20] }),
    beforeSpaces,
    { spaceOwners: beforeOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(badDirectAbs, fresh).map((l) => l.split(' is at')[0])).toEqual(['direct-abs']);

  // A node whose coordinate space owner disagrees between builds does not take the spacer's shift
  const wrongSpace = placed(tree, reply(
    makeBoxes(112),
    { ...freshSpaces, 16: 9 },
    { spaceOwners: freshOwners, spacers: { 2: { axis: 'y', extent: 112 } }, anchors },
  ));
  expect(frameDifferences(before, wrongSpace).map((l) => l.split(' is at')[0])).toEqual(['wrap-child']);

  // Disagreement on a node's containing-block anchor between builds never masks a shift
  const wrongAnchor = placed(tree, reply(
    makeBoxes(112),
    freshSpaces,
    { spaceOwners: freshOwners, spacers: { 2: { axis: 'y', extent: 112 } }, anchors: { ...anchors, 11: [1, 1] } },
  ));
  expect(frameDifferences(before, wrongAnchor).map((l) => l.split(' is at')[0])).toEqual(['abs-in-rel']);

  // Horizontal list: absolute badge with left:10 (CB=List) stays put, absolute badge with only top:10 (auto X) shifts with card
  const hTree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'hlist', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'card' } },
    { id: 4, parent: 3, type: 'View', props: { testId: 'abs-left' } },
    { id: 5, parent: 3, type: 'View', props: { testId: 'abs-top-only' } },
  ] };
  const hSpaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2 };
  const hOwners = { 1: null, 2: 1 };
  const hAnchors = { 4: [1, 1], 5: [3, 1] };
  const hb = placed(hTree, reply(
    { 1: [0, 0, 320, 120], 2: [0, 0, 400, 120], 3: [400, 0, 100, 120], 4: [10, 10, 20, 20], 5: [400, 10, 20, 20] },
    hSpaces,
    { spaceOwners: hOwners, spacers: { 2: { axis: 'x', extent: 400 } }, anchors: hAnchors },
  ));
  const hf = placed(hTree, reply(
    { 1: [0, 0, 320, 120], 2: [0, 0, 300, 120], 3: [300, 0, 100, 120], 4: [10, 10, 20, 20], 5: [300, 10, 20, 20] },
    hSpaces,
    { spaceOwners: hOwners, spacers: { 2: { axis: 'x', extent: 300 } }, anchors: hAnchors },
  ));
  expect(frameDifferences(hb, hf)).toEqual([]);

  // Slack spacers and authored data do not have a generated spacer's identity.
  for (const dataset of [{ 'exact-list-slack': '' }, { 'exact-list-spacer': '' }, { note: 'exact-list-spacer' }]) {
    const nonSpacer = { nodes: [
      { id: 1, parent: null, type: 'List', props: {} },
      { id: 2, parent: 1, type: 'View', props: { dataset: JSON.stringify(dataset) } },
    ] };
    const a = placed(nonSpacer, reply({ 1: [0, 0, 320, 740], 2: [0, 0, 320, 155] }, { 1: 1, 2: 2 }, { spaceOwners: { 1: null, 2: 1 } }));
    const b = placed(nonSpacer, reply({ 1: [0, 0, 320, 740], 2: [0, 0, 320, 112] }, { 1: 1, 2: 2 }, { spaceOwners: { 1: null, 2: 1 } }));
    expect(frameDifferences(a, b).map((l) => l.split(' is at')[0])).toEqual(['View#2']);
  }
});

test('explicit null anchors stay at zero displacement even inside the spacer coordinate space', () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'list', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'footer' } },
    { id: 4, parent: 3, type: 'View', props: { testId: 'root-anchored' } },
  ] };
  const spaces = { 1: 1, 2: 2, 3: 2, 4: 2 };
  const spaceOwners = { 1: null, 2: 1 };
  const anchors = { 4: [null, null] };
  const fresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 100], 4: [10, 50, 40, 40] },
    spaces,
    { spaceOwners, spacers: { 2: { axis: 'y', extent: 112 } }, anchors },
  ));
  const clean = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155], 3: [0, 155, 320, 100], 4: [10, 50, 40, 40] },
    spaces,
    { spaceOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(clean, fresh)).toEqual([]);

  const drifted = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155], 3: [0, 155, 320, 100], 4: [10, 93, 40, 40] },
    spaces,
    { spaceOwners, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(drifted, fresh).map((l) => l.split(' is at')[0])).toEqual(['root-anchored']);
});

test('nested scroller movement is subtracted from containing-block displacement, including nested virtualized lists and fractional grid shifts', () => {
  const spacerData = JSON.stringify({ 'exact-list-spacer': '' });
  // Outer list (1) -> spacer (2, +43) -> static footer (3) -> static nested scroller (4, y=155 vs 112) ->
  //   - abs-to-outer (5, position: absolute; top: 200, CB=outer list 1): local y=45 vs 88 (-43)
  //   - abs-child (6, child of 5): local y=47 vs 90 (-43)
  //   - in-flow-item (7): local y=8 vs 8 (0)
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'outer', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'footer' } },
    { id: 4, parent: 3, type: 'View', props: { testId: 'nested-scroller' } },
    { id: 5, parent: 4, type: 'View', props: { testId: 'abs-to-outer' } },
    { id: 6, parent: 5, type: 'Text', props: { testId: 'abs-child' } },
    { id: 7, parent: 4, type: 'View', props: { testId: 'in-flow-item' } },
  ] };
  const spaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 3, 6: 3, 7: 3 };
  const spaceOwners = { 1: null, 2: 1, 3: 4 };
  const anchors = { 5: [1, 1] };
  const before = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155], 3: [0, 155, 320, 120], 4: [0, 155, 320, 80], 5: [10, 45, 20, 20], 6: [12, 47, 16, 16], 7: [12, 8, 80, 24] },
    spaces,
    { spaceOwners, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 155], 4: [0, 155], 5: [10, 200], 6: [12, 202], 7: [12, 163] }, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  const fresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 120], 4: [0, 112, 320, 80], 5: [10, 88, 20, 20], 6: [12, 90, 16, 16], 7: [12, 8, 80, 24] },
    spaces,
    { spaceOwners, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 112], 4: [0, 112], 5: [10, 200], 6: [12, 202], 7: [12, 120] }, spacers: { 2: { axis: 'y', extent: 112 } }, anchors },
  ));
  expect(frameDifferences(before, fresh)).toEqual([]);

  // If abs-to-outer erroneously stayed at local y=88 instead of 45, it FAILS
  const badAbs = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155], 3: [0, 155, 320, 120], 4: [0, 155, 320, 80], 5: [10, 88, 20, 20], 6: [12, 90, 16, 16], 7: [12, 8, 80, 24] },
    spaces,
    { spaceOwners, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 155], 4: [0, 155], 5: [10, 243], 6: [12, 245], 7: [12, 163] }, spacers: { 2: { axis: 'y', extent: 155 } }, anchors },
  ));
  expect(frameDifferences(badAbs, fresh).map((l) => l.split(' is at')[0])).toEqual(['abs-to-outer']);

  // Fractional 2x shift (+43.25) on nested scroller (112.0->155.25 = +43.5 drawn) and in-flow child (120.25->163.50 = +43.0 drawn)
  // yields exact -0.5 pt local drawn shift (8.5 -> 8.0) with zero residual
  const fracFresh = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 120], 4: [0, 112, 320, 80], 5: [10, 88, 20, 20], 6: [12, 90, 16, 16], 7: [12, 8.5, 80, 24] },
    spaces,
    { scale: 2, spaceOwners, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 112], 4: [0, 112], 5: [10, 200], 6: [12, 202], 7: [12, 120.25] }, spacers: { 2: { axis: 'y', extent: 112 } }, anchors },
  ));
  const fracBefore = placed(tree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155.5], 3: [0, 155.5, 320, 120], 4: [0, 155.5, 320, 80], 5: [10, 44.5, 20, 20], 6: [12, 46.5, 16, 16], 7: [12, 8, 80, 24] },
    spaces,
    { scale: 2, spaceOwners, origins: { 1: [0, 0], 2: [0, 0], 3: [0, 155.25], 4: [0, 155.25], 5: [10, 200], 6: [12, 202], 7: [12, 163.5] }, spacers: { 2: { axis: 'y', extent: 155.25 } }, anchors },
  ));
  expect(frameDifferences(fracBefore, fracFresh)).toEqual([]);

  // Nested virtualized list (inner spacer +20) inside outer virtualized list (outer spacer +43)
  const nestedListTree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'outer', virtualized: true } },
    { id: 2, parent: 1, type: 'View', props: { dataset: spacerData } },
    { id: 3, parent: 1, type: 'List', props: { testId: 'inner', virtualized: true } },
    { id: 4, parent: 3, type: 'View', props: { dataset: spacerData } },
    { id: 5, parent: 3, type: 'View', props: { testId: 'inner-row' } },
    { id: 6, parent: 3, type: 'View', props: { testId: 'abs-outer' } },
  ] };
  const nlSpaces = { 1: 1, 2: 2, 3: 2, 4: 3, 5: 3, 6: 3 };
  const nlOwners = { 1: null, 2: 1, 3: 3 };
  const nlAnchors = { 6: [1, 1] };
  const nlBefore = placed(nestedListTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 155], 3: [0, 155, 320, 200], 4: [0, 0, 320, 120], 5: [0, 120, 320, 40], 6: [10, 45, 20, 20] },
    nlSpaces,
    { spaceOwners: nlOwners, spacers: { 2: { axis: 'y', extent: 155 }, 4: { axis: 'y', extent: 120 } }, anchors: nlAnchors },
  ));
  const nlFresh = placed(nestedListTree, reply(
    { 1: [0, 0, 320, 740], 2: [0, 0, 320, 112], 3: [0, 112, 320, 200], 4: [0, 0, 320, 100], 5: [0, 100, 320, 40], 6: [10, 88, 20, 20] },
    nlSpaces,
    { spaceOwners: nlOwners, spacers: { 2: { axis: 'y', extent: 112 }, 4: { axis: 'y', extent: 100 } }, anchors: nlAnchors },
  ));
  expect(frameDifferences(nlBefore, nlFresh)).toEqual([]);
});

test('sticky boxes and their descendants compare at the translation expected by each scroller', () => {
  const tree = { nodes: [
    { id: 1, parent: null, type: 'List', props: { testId: 'list' } },
    { id: 2, parent: 1, type: 'View', props: { dataset: { 'exact-list-spacer': '' } } },
    { id: 3, parent: 1, type: 'View', props: { testId: 'footer' } },
    { id: 4, parent: 3, type: 'View', props: { testId: 'sticky-header' } },
    { id: 5, parent: 4, type: 'Text', props: { testId: 'sticky-label' } },
    { id: 6, parent: 4, type: 'View', props: { testId: 'inner-scroller' } },
    { id: 7, parent: 6, type: 'Text', props: { testId: 'inner-label' } },
  ] };
  const spaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2, 6: 2, 7: 3 };
  const spaceOwners = { 1: null, 2: 1, 3: 6 };
  const capture = (extent, pinnedTop, stickyOffset, labelTop = pinnedTop + 10, top = 0) => placed(
    extent === null ? { nodes: tree.nodes.filter((node) => node.id !== 2) } : tree,
    reply({
      1: [0, 0, 320, 400],
      ...(extent === null ? {} : { 2: [0, 0, 320, extent] }),
      3: [0, extent ?? 0, 320, 400],
      4: [0, pinnedTop, 320, 60],
      5: [16, labelTop, 100, 20],
      6: [0, pinnedTop + 35, 100, 20],
      7: [0, 0, 100, 20],
    }, spaces, {
      spaceOwners,
      spacers: extent === null ? {} : { 2: { axis: 'y', extent } },
      stickies: Object.fromEntries([4, 5, 6].map((id) => [id, { offset: [0, stickyOffset], sources: [4] }])),
      stickyRules: { 4: [1, top, null, null, null] },
    }),
  );

  const before = capture(155, 280, 125);
  const fresh = capture(112, 280, 168);
  expect(frameDifferences(before, fresh)).toEqual([]);
  expect(frameDifferences(before, capture(112, 112, 0))).toEqual([]);
  expect(frameDifferences(capture(155, 323, 125), fresh).map((l) => l.split(' is at')[0])).toEqual(['sticky-header']);
  expect(frameDifferences(capture(155, 280, 125, 291), fresh).map((l) => l.split(' is at')[0])).toEqual(['sticky-label']);
  const withoutSpacer = capture(null, 100, 100);
  expect(frameDifferences(capture(null, 120, 120, 130, 20), withoutSpacer).map((l) => l.split(' is at')[0]))
    .toEqual(['sticky-header']);
  expect(frameDifferences(capture(null, 120, 100), withoutSpacer).map((l) => l.split(' is at')[0]))
    .toEqual(['sticky-header']);

  // A 20-point offset in the transformed footer's local space can cancel 40 points in the scroller.
  expect(frameDifferences(capture(152, 220, 48), capture(112, 220, 88))).toEqual([]);
});

test("a scroll or view timeline's consumer and what is under it are compared only where its scroller stands at the same offset", () => {
  const tree = { nodes: [
    { id: 1, parent: null, type: 'ScrollView', props: { testId: 'page' } },
    { id: 2, parent: 1, type: 'View', props: { testId: 'sky' } },
    { id: 3, parent: 2, type: 'View', props: { testId: 'layer' } },
    { id: 4, parent: 3, type: 'Text', props: { testId: 'cloud' } },
    { id: 5, parent: 1, type: 'Text', props: { testId: 'row' } },
  ] };
  const spaces = { 1: 1, 2: 2, 3: 2, 4: 2, 5: 2 };
  const capture = (offset, layerTop, { cloudLeft = 20, rowTop = 400 } = {}) => placed(tree, reply({
    1: [0, 0, 402, 874],
    2: [0, 0, 402, 400],
    3: [0, layerTop, 402, 400],
    4: [cloudLeft, layerTop + 30, 80, 20],
    5: [0, rowTop, 402, 54],
  }, spaces, { spaceOwners: { 1: null, 2: 1 }, timelines: offset === null ? {} : { 3: offset } }));
  const names = (lines) => lines.map((l) => l.split(' is at')[0]);
  const fresh = capture(0, 0);

  // Scrolled 420 points, the layer is drawn 140 lower, and its text with it.
  expect(frameDifferences(capture(420, 140), fresh)).toEqual([]);
  // What no timeline places is still compared.
  expect(names(frameDifferences(capture(420, 140, { rowTop: 420 }), fresh))).toEqual(['row']);
  // At the same offset the consumer and its text are held to the fresh build.
  expect(names(frameDifferences(capture(0, 140), fresh))).toEqual(['layer']);
  expect(names(frameDifferences(capture(0, 0, { cloudLeft: 60 }), fresh))).toEqual(['cloud']);
  // A timeline placed in one capture alone is another offset.
  expect(frameDifferences(capture(null, 140), fresh)).toEqual([]);

  expect(() => placed(tree, reply({}, {}, { timelines: { 3: null } }))).toThrow('boxes: invalid timeline offset for #3');
  expect(() => placed(tree, reply({}, {}, { timelines: { 9: 0 } }))).toThrow('boxes: invalid timeline offset for #9');
});

test('a refused rebuild retries until it applies, skips with a note if refusal persists, and still fails on malformed or transport errors', async () => {
  const tree = { nodes: [{ id: 1, parent: null, type: 'View', props: {} }, { id: 2, parent: 1, type: 'Text', props: {} }] };
  const boxes = reply({ 1: [0, 0, 390, 844], 2: [0, 10, 390, 20] }, allIn([1, 2]));
  const held = "rebuild: the running plan did not boot again with the app's state";

  const compare = async (onRebuild) => {
    let rebuilds = 0;
    const session = {
      clock: async () => ({ settled: true }),
      op: async ({ op }) => {
        if (op === 'tree') return tree;
        if (op === 'boxes') return boxes;
        if (op === 'state') return { keyboard: { visible: false } };
        if (op === 'rebuild') return onRebuild(++rebuilds);
        return {};
      },
    };
    const notes = [], failures = [];
    jest.useFakeTimers();
    try {
      let settled = false;
      const compared = compareWithFreshBuild(session, 'search', notes, failures).finally(() => { settled = true; });
      for (let steps = 0; !settled && steps < 40; steps++) {
        for (let ticks = 0; !settled && jest.getTimerCount() === 0 && ticks < 32; ticks++) await Promise.resolve();
        if (!settled) jest.advanceTimersByTime(100);
      }
      await compared;
    } finally {
      jest.useRealTimers();
    }
    return { notes, failures, rebuilds };
  };

  // Thrown host error reply (as `operationReply` throws): retries until applied.
  expect(await compare((n) => {
    if (n <= 3) throw Object.assign(new Error(`rebuild: ${held}`), { reply: { error: held } });
    return { rebuilt: true };
  })).toEqual({ notes: [], failures: [], rebuilds: 4 });

  // Persistent thrown host error reply becomes a documented skip note, not a failure.
  expect(await compare(() => {
    throw Object.assign(new Error(`rebuild: ${held}`), { reply: { error: held } });
  })).toEqual({ notes: [`not compared with a fresh build: ${held}`], failures: [], rebuilds: 21 });

  // Direct `{ error }` reply object also skips cleanly once retries expire.
  expect(await compare(() => ({ error: held })))
    .toEqual({ notes: [`not compared with a fresh build: ${held}`], failures: [], rebuilds: 21 });

  // Malformed or transport errors fail immediately without retrying.
  expect(await compare(() => {
    throw Object.assign(new Error('rebuild: bad'), { malformed: true, reply: { malformed: true, error: 'bad' } });
  })).toEqual({ notes: [], failures: ['search: the comparison with a fresh build: rebuild: bad'], rebuilds: 1 });

  expect(await compare(() => {
    throw new Error('carrier closed');
  })).toEqual({ notes: [], failures: ['search: the comparison with a fresh build: carrier closed'], rebuilds: 1 });
});
