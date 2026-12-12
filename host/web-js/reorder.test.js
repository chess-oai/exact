import { test, expect, mock } from 'bun:test';
import { arrangeController } from '../web/motion-glue.js';

test('idle Arrange reconciliation and reset tolerate a collection controller that has not loaded', () => {
  let controller = null;
  const collections = new Proxy({}, { get: (_, key) => controller?.[key] });
  const arrange = arrangeController({ views: new Map(), collections });
  expect(() => arrange.commit()).not.toThrow();
  expect(() => arrange.reset()).not.toThrow();
  controller = { reporting: () => false };
  expect(() => arrange.commit()).not.toThrow();
  expect(() => arrange.reset()).not.toThrow();
});

const clock = { now: 0, timers: [] };
mock.module('./rt-link.js', () => ({ rt: { clock, journal: [], commit(action, what, finished) { const result = action(); finished?.(true); return result; }, every(ms, action) { clock.timers.push({ due: clock.now + ms, action }); } } })); // (reorder.js takes the runtime's objects there: rt-link.js)
const [nav, motionGlue, groupGlue] = await Promise.all([
  import('../web/navigation.js'),
  import('../web/motion-glue.js'),
  import('../web/group-glue.js'),
]);
mock.module('./navigation.js', () => nav);
mock.module('./motion-glue.js', () => motionGlue);
mock.module('./group-glue.js', () => groupGlue);
const { install } = await import('./reorder.js');
const { arrangeDrags } = await import('./arrange.js');

function board() {
  const binding = { handle: 1, list: 2, wrapper: 3, root: 4, rowEpoch: 5 };
  const geometry = { list: 2, revision: 1, scrollSequence: 1, scrollTop: 0, portWidth: 100, portHeight: 100, rowWidth: 100, totalExtent: 20 };
  const targets = [], drops = [];
  const list = {
    hasAttribute: () => false, $reorderdrop(run) { return run((...args) => drops.push(args)); },
    $reordertargetchange(on) { targets.push(on); }, dataset: { reordergroup: 'cards' }, id: 'cards', isConnected: true,
  };
  const grip = { hasAttribute: () => false, parentElement: list, dataset: { reorderfor: 'cards' }, isConnected: true, closest: () => null, getClientRects: () => [1] };
  class Collection {}
  const c = new Collection();
  Object.assign(c, {
    view: 2, el: list, reorderGeometry: () => geometry, reorderBinding: () => binding,
    beginPreview(binding, token) { this.preview = { binding, token, pinOwned: true, terminal: false, height: 20 }; return true; },
    previewItem: () => 's:a', setHidden() {}, holdDrop: () => ['a', null], placeOf: () => [null, null],
  });
  list.$list = c;
  const Lists = new Map([[2, c]]), Views = new Map([[1, grip]]);
  return { binding, geometry, targets, drops, list, grip, c, lists: { internals: { Collection, Lists, Views, settled() {}, controller() {} } } };
}

test('grouped hold starts at release and clears the receiving list', async () => {
  const { binding, geometry, targets, drops, lists } = board();
  const timers = clock.timers.length, previous = clock.now;
  clock.now = 0;
  try {
    const reorder = install(lists, {}, []);
    const token = reorder.beginGroup(binding, geometry, true).token;
    expect(reorder.dropGroup(token, geometry, NaN)).toBe(false);
    expect(clock.now).toBe(0);
    expect(reorder.dropGroup(token, geometry, 3000)).toBe(true);
    expect(reorder.session().deadline).toBe(4000);
    expect(clock.timers.at(-1).due).toBe(4000);
    expect(drops).toEqual([['a', null, ['cards', 'cards']]]);
    await Promise.resolve();
    expect(targets).toEqual([true, false]);
  } finally {
    clock.timers.splice(timers);
    clock.now = previous;
  }
});

test('a grouped key lift can finish after its source list leaves', () => {
  const { binding, geometry, list, grip, c, lists } = board();
  c.mounted = [];
  c.index = { pos: new Map() };
  const { Lists, Views } = lists.internals, After = [];
  const previousDocument = globalThis.document, previousExact = globalThis.exact;
  globalThis.document = { getElementById: () => null };
  globalThis.exact = { lists };
  try {
    const { request, before } = arrangeDrags({ views: Views, lower: () => [], ops: ops => ({ ops }), hooks: {}, After });
    const packet = { ...geometry, runtime: '1', handleKey: binding.handle, listKey: binding.list, wrapperKey: binding.wrapper,
      rootKey: binding.root, rowEpoch: binding.rowEpoch, now: 0 };
    const begin = () => request({ ...packet, op: 'reorder-begin', flags: 2 });
    const lift = begin();
    expect(lift).toMatchObject({ accepted: true, phase: 'active' });
    const finish = () => request({ ...packet, op: 'reorder-finish', token: lift.token });
    expect(finish()).toEqual({ accepted: false });

    Lists.delete(binding.list);
    list.isConnected = grip.isConnected = false;
    before();
    expect(finish()).toEqual({ accepted: true, batch: { ops: [] } });
    for (const after of After) after();

    list.isConnected = grip.isConnected = true;
    Lists.set(binding.list, c);
    expect(begin()).toMatchObject({ accepted: true, phase: 'active' });
  } finally {
    if (previousDocument === undefined) delete globalThis.document;
    else globalThis.document = previousDocument;
    if (previousExact === undefined) delete globalThis.exact;
    else globalThis.exact = previousExact;
  }
});

test('a pending drop with unchanged order does not scan keys', () => {
  class Collection {}
  install({ internals: { Collection, Lists: new Map(), Views: new Map() } }, {}, []);
  const c = new Collection(), order = Array.from({length:10_000}, (_, i) => `s:${i}`);
  let scans = 0;
  order.indexOf = function (key) { scans++; return Array.prototype.indexOf.call(this, key); };
  c.index = { order, pos:new Map(order.map((key, i) => [key, i])) };
  c.pendingDrops = new Map([[1, {source:'s:9990', before:'s:9991'}]]);
  const ordinary = {}, drop = {drops:[['s:9990', 's:9991']], anchors:[{order}]};
  expect(c.committedAnchor(ordinary, drop)).toBe(ordinary);
  expect(scans).toBe(0);
});
