import { named } from './agent-check.mjs';
import { readBox } from './agent-inspect.mjs';

/**
 * Compares the screen test `name` ended on with a fresh build of the same state: a box that differs is layout the
 * host kept from what happened before, which a person sees until something re-renders. Each difference is a failure;
 * a screen that cannot be compared is a note.
 */
export async function compareWithFreshBuild(s, name, notes, failures) {
  try {
    const { differences, unkept, skipped } = await freshBuildDifferences(s);
    if (skipped) notes.push(`not compared with a fresh build: ${skipped}`);
    else if (unkept) notes.push(`not compared with a fresh build: the screen holds state a restart does not keep (${unkept}), so a rebuild shows another screen`);
    for (const line of differences) failures.push(`${name}: ${line}`);
  } catch (e) { failures.push(`${name}: the comparison with a fresh build: ${e.message}`); }
}

/**
 * The screen a test ended on against a fresh build of it (`boxes`, `rebuild`): each shown node's box where the
 * steps left it and where the same state, booted again with every view built new, puts it. A box that differs by a
 * point or more is layout the host kept from what happened before (a fold and back, a swipe let go), which a
 * person sees until something re-renders. The restart keeps the app's state but not a component's own `state`, so
 * the boxes are compared only when the tree it builds is the one the steps left (each node's type, props and focus);
 * otherwise `unkept` names the first node that differs. A screen that does not settle, a plan that does not
 * apply again (a request or host transition that holds replacement past `rebuild`'s retries), or a keyboard
 * the fresh build does not raise or lower as the steps left it, is `skipped`, with the reason. Returns
 * `{ differences, unkept, skipped }`, the outermost box first.
 */
export async function freshBuildDifferences(s) {
  const read = async () => {
    if ((await s.clock('settle'))?.settled === false) return null;
    const [reply, tree] = await Promise.all([s.op({ op: 'boxes' }), s.op({ op: 'tree' })]);
    if (reply?.error) throw new Error(reply.error);
    if (tree?.error) throw new Error(`tree: ${tree.error}`);
    return placed(tree, reply);
  };
  // The docked keyboard is the host's, as focus is, and the screen's layout follows it (LLP 1123 D7)
  const keys = async () => (await s.op({ op: 'state' }))?.keyboard?.visible === true;
  const before = await read();
  if (!before) return { differences: [], skipped: 'the screen the test ended on did not settle' };
  const keysBefore = await keys();
  const refused = await rebuild(s);
  if (refused) return { differences: [], skipped: refused };
  // What the fresh build sets off after it settles (the keyboard coming back for the focus it kept) is read
  // again until two reads agree; a box the host kept from before stays where it is
  let after = await read();
  for (let tries = 0; after && tries < 8; tries++) {
    if (treeDifference(before.nodes, after.nodes) || !frameDifferences(before, after).length) break;
    await new Promise((done) => setTimeout(done, 100));
    const next = await read();
    if (next && !treeDifference(after.nodes, next.nodes) && !frameDifferences(after, next).length) break;
    after = next;
  }
  if (!after) return { differences: [], skipped: 'the fresh build did not settle' };
  // A fresh build raises the keyboard again only for a focus it can give back (a bar's search field opens on a tap)
  if (keysBefore !== await keys()) return { differences: [], skipped: `the keyboard ${keysBefore ? 'up' : 'down'} when the steps ended is not ${keysBefore ? 'up' : 'down'} in the fresh build` };
  const unkept = treeDifference(before.nodes, after.nodes);
  return { differences: unkept ? [] : frameDifferences(before, after), unkept };
}

/**
 * Asks the host to rebuild, retrying briefly (up to two seconds) while the host refuses with an error reply
 * (for example, a transient wall-clock UIKit transition holding replacement). `s.op` throws error replies via
 * `operationReply`; malformed or transport errors still throw. Returns null once rebuilt, else the last refusal.
 */
async function rebuild(s) {
  for (let tries = 0; ; tries++) {
    let refusal = null;
    try {
      const r = await s.op({ op: 'rebuild' });
      if (typeof r?.error === 'string') refusal = r.error;
      else return null;
    } catch (e) {
      if (e?.malformed === true || typeof e?.reply?.error !== 'string') throw e;
      refusal = e.reply.error;
    }
    if (tries >= 20) return refusal;
    await new Promise((done) => setTimeout(done, 100));
  }
}

/** `value` with every object's keys in order: a host may write a node's props in any order (a Swift dictionary has none). */
const ordered = (value) =>
  Array.isArray(value) ? value.map(ordered)
  : value !== null && typeof value === 'object' ? Object.fromEntries(Object.keys(value).sort().map((k) => [k, ordered(value[k])]))
  : value;

const plainObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
/** Swift `InspectionValue.r2` in integer hundredths of a point (half away from zero). */
const r2Cents = (n) => (Math.sign(n) * Math.round(Math.abs(n) * 100)) || 0;
/** UIKit `PixelGrid.units` (1/64 pt, half away from zero) and `PixelGrid.pixel` (half up). */
const gridUnits = (v) => (Math.sign(v) * Math.round(Math.abs(v) * 64)) || 0;
const gridPixel = (v, scale) => Math.floor((2 * gridUnits(v) * scale + 64) / 128);

function readPoint(value, nodeId, field) {
  if (!Array.isArray(value) || value.length !== 2 || !value.every((v) => typeof v === 'number' && Number.isFinite(v))) {
    throw new Error(`boxes: invalid ${field} for #${nodeId}`);
  }
  return value;
}

function readSpaceOwner(value, spaceId, keys) {
  if (value === null) return null;
  if (Number.isSafeInteger(value) && keys.has(value)) return keys.get(value);
  throw new Error(`boxes: invalid space owner ${JSON.stringify(value)} for space ${spaceId}`);
}

function readSpacer(value, nodeId) {
  if (!plainObject(value) || (value.axis !== 'x' && value.axis !== 'y')
      || !Number.isFinite(value.extent) || value.extent < 0
      || !Number.isFinite(value.gap) || value.gap < 0) {
    throw new Error(`boxes: invalid spacer for #${nodeId}`);
  }
  return value;
}

function hasSpacerMarker(dataset) {
  try {
    const data = typeof dataset === 'string' ? JSON.parse(dataset) : dataset;
    return plainObject(data) && Object.hasOwn(data, 'exact-list-spacer');
  } catch (e) {
    if (!(e instanceof SyntaxError)) throw e;
    return false;
  }
}

function readAnchor(value, nodeId, keys) {
  if (!Array.isArray(value) || value.length !== 2) throw new Error(`boxes: invalid anchor for #${nodeId}`);
  return value.map((entry) => {
    if (entry === 'flow' || entry === null) return entry;
    if (Number.isSafeInteger(entry) && keys.has(entry)) return keys.get(entry);
    throw new Error(`boxes: invalid anchor ${JSON.stringify(entry)} for #${nodeId}`);
  });
}

/**
 * Each node's place in the tree (its type and index under its parent, from the root), as a rebuilt tree may number
 * its nodes anew: `scale`, the display pixel scale; `nodes`, each place's type, props and focus; `boxes`, each shown
 * node's box and coordinate space by its place; `origins` and `sizes`, the unsnapped layout rectangle;
 * `spaceOwners`, each coordinate space's owning node place (or `null` for the window/viewport); `order`, every
 * node's place, parent place and containing-block anchor in preorder; `timelines`, the offset of the scroller each
 * scroll or view timeline's consumer follows, by the consumer's place; and `byId`, the tree's nodes.
 */
export function placed(tree, reply) {
  if (!plainObject(reply) || !plainObject(reply.boxes)) throw new Error('boxes: missing boxes map');
  if (!Number.isSafeInteger(reply.scale) || reply.scale < 1) throw new Error('boxes: invalid scale');
  if (!plainObject(reply.origins)) throw new Error('boxes: missing origins map');
  if (!plainObject(reply.sizes)) throw new Error('boxes: missing sizes map');
  if (!plainObject(reply.spaces)) throw new Error('boxes: missing spaces map');
  if (!plainObject(reply.spaceOwners)) throw new Error('boxes: missing spaceOwners map');
  if (!plainObject(reply.spacers)) throw new Error('boxes: missing spacers map');
  if (!plainObject(reply.anchors)) throw new Error('boxes: missing anchors map');
  if (!plainObject(reply.stickies)) throw new Error('boxes: missing stickies map');
  if (!plainObject(reply.stickyRules)) throw new Error('boxes: missing stickyRules map');
  if (!plainObject(reply.timelines)) throw new Error('boxes: missing timelines map');
  const { scale, boxes: frames, origins: rawOrigins, sizes: rawSizes, spaces,
    spaceOwners: rawOwners, spacers, anchors, stickies: rawStickies, stickyRules: rawRules } = reply;
  const nodes = tree.nodes ?? [], keys = new Map(), counts = new Map();
  const order = new Map(), boxes = new Map(), origins = new Map(), sizes = new Map(), treeNodes = new Map();
  for (const n of nodes) { // preorder: a parent's key exists before its children
    const idKey = String(n.id);
    const spacer = Object.hasOwn(spacers, idKey) ? readSpacer(spacers[idKey], n.id) : null;
    const index = counts.get(n.parent) ?? 0;
    const parent = keys.get(n.parent);
    const key = `${parent ?? ''}/${spacer ? '@spacer' : n.type}${index}`;
    if (spacer) {
      if (parent == null || !hasSpacerMarker(n.props?.dataset) || order.has(key)) {
        throw new Error(`boxes: unexpected list spacer #${n.id}`);
      }
    } else {
      counts.set(n.parent, index + 1);
      treeNodes.set(key, JSON.stringify(ordered([n.props ?? {}, n.focused === true])));
    }
    keys.set(n.id, key);
    const anchor = Object.hasOwn(anchors, idKey) ? readAnchor(anchors[idKey], n.id, keys) : null;
    order.set(key, { parent, anchor, spacer });
    if (Object.hasOwn(rawOrigins, idKey)) origins.set(key, readPoint(rawOrigins[idKey], n.id, 'origin'));
    if (Object.hasOwn(rawSizes, idKey)) sizes.set(key, readPoint(rawSizes[idKey], n.id, 'size'));
    if (readBox(frames[idKey])) {
      const space = spaces[idKey];
      if (!Number.isSafeInteger(space) || space <= 0) throw new Error(`boxes: missing space id for #${n.id}`);
      if (!Object.hasOwn(rawOwners, String(space))) throw new Error(`boxes: missing space owner for space ${space}`);
      boxes.set(key, { node: n, box: frames[idKey], parent, space, spacer });
    }
  }
  const spaceOwners = new Map();
  for (const [sidKey, ownerId] of Object.entries(rawOwners)) {
    const sid = Number(sidKey);
    if (!Number.isSafeInteger(sid) || sid <= 0) throw new Error(`boxes: invalid space id ${JSON.stringify(sidKey)}`);
    spaceOwners.set(sid, readSpaceOwner(ownerId, sid, keys));
  }
  const stickyRules = new Map();
  for (const [id, rule] of Object.entries(rawRules)) {
    const key = keys.get(Number(id));
    if (key === undefined || !Array.isArray(rule) || rule.length !== 5 || !keys.has(rule[0])
        || !rule.slice(1).every((n) => n === null || Number.isFinite(n))) {
      throw new Error(`boxes: invalid sticky rule for #${id}`);
    }
    stickyRules.set(Number(id), JSON.stringify([key, keys.get(rule[0]), ...rule.slice(1)]));
  }
  for (const [id, sticky] of Object.entries(rawStickies)) {
    const box = boxes.get(keys.get(Number(id)));
    if (!box) continue;
    if (!plainObject(sticky) || !Array.isArray(sticky.sources) || !sticky.sources.length
        || !sticky.sources.every((source) => stickyRules.has(source))) {
      throw new Error(`boxes: invalid sticky sources for #${id}`);
    }
    box.sticky = readPoint(sticky.offset, id, 'sticky offset');
    box.stickyRules = sticky.sources.map((source) => stickyRules.get(source)).join('\n');
  }
  const timelines = new Map();
  for (const [id, offset] of Object.entries(reply.timelines)) {
    const key = keys.get(Number(id));
    if (key === undefined || !Number.isFinite(offset)) throw new Error(`boxes: invalid timeline offset for #${id}`);
    timelines.set(key, offset);
  }
  return { scale, nodes: treeNodes, boxes, origins, sizes, spaceOwners, order, timelines, byId: new Map(nodes.map((n) => [n.id, n])) };
}

/** The first place whose node is missing, added, or holds other props or focus in the second tree, or null when the trees are the same. */
export function treeDifference(before, after) {
  for (const [key, props] of before) if (after.get(key) !== props) return key;
  for (const key of after.keys()) if (!before.has(key)) return key;
  return null;
}

/**
 * Expected `before` coordinate in `Agent.r2` hundredths of a point for a node drawn at `afterCoord` in the fresh
 * build that moves by `deltaPx` integer device pixels at display pixel scale `scale`. Preserves exact `1/3` and
 * `2/3` sub-point phases on 3x displays.
 */
function expectedCoordCents(afterCoord, deltaPx, scale) {
  const afterCents = r2Cents(afterCoord);
  if (deltaPx === 0) return afterCents;
  const basePx = Math.round(afterCoord * scale);
  if (r2Cents(basePx / scale) === afterCents) {
    return r2Cents((basePx + deltaPx) / scale);
  }
  return r2Cents(afterCoord + deltaPx / scale);
}

const zero = [0, 0];
const axisIndex = (spacer) => spacer.axis === 'x' ? 0 : 1;

function spacerPrefixes(capture, other, accepted) {
  const preceding = new Map(), prefixes = new Map();
  for (const [key, { parent, spacer }] of capture.order) {
    const prefix = preceding.get(parent) ?? zero;
    prefixes.set(key, prefix);
    if (!spacer || !accepted.has(key)) continue;
    const next = [...prefix];
    // A one-sided spacer adds a flex item and the gap beside it.
    next[axisIndex(spacer)] += spacer.extent + (other.order.has(key) ? 0 : spacer.gap);
    preceding.set(parent, next);
  }
  return prefixes;
}

function spacerDisplacements(before, after, spacers) {
  const layoutShift = new Map(), drawnShift = new Map(), drawnSizeShift = new Map();
  if (spacers.size === 0) return { drawnShift, drawnSizeShift };
  const beforePrefixes = spacerPrefixes(before, after, spacers);
  const afterPrefixes = spacerPrefixes(after, before, spacers);
  for (const [key, { parent, anchor }] of before.order) {
    const parentShift = layoutShift.get(parent) ?? zero;
    const preceding = beforePrefixes.get(key), freshPreceding = afterPrefixes.get(key) ?? preceding;
    const freshAnchor = after.order.get(key)?.anchor;
    const shift = zero.map((_, axis) => {
      const was = anchor ? anchor[axis] : 'flow';
      const now = freshAnchor ? freshAnchor[axis] : 'flow';
      if (was !== now || was === null) return 0;
      if (was === 'flow') return parentShift[axis] + (preceding[axis] - freshPreceding[axis]);
      return layoutShift.get(was)?.[axis] ?? 0;
    });
    layoutShift.set(key, shift);
    const origin = after.origins.get(key);
    const size = after.sizes.get(key);
    const frame = after.boxes.get(key)?.box;
    const scale = after.scale;
    const startShift = shift.map((delta, axis) => {
      if (delta === 0) return 0;
      const start = origin?.[axis] ?? frame?.[axis];
      if (start === undefined) return drawnShift.get(parent)?.[axis] ?? 0;
      return gridPixel(start + delta, scale) - gridPixel(start, scale);
    });
    drawnShift.set(key, startShift);
    if (origin && size && shift.some((delta) => delta !== 0)) {
      // The leading and trailing edges can change pixel phase by different amounts.
      drawnSizeShift.set(key, shift.map((delta, axis) => {
        const end = origin[axis] + size[axis];
        return gridPixel(end + delta, scale) - gridPixel(end, scale) - startShift[axis];
      }));
    }
  }
  return { drawnShift, drawnSizeShift };
}

function spacerSizeError(capture, key, entry, when) {
  if (!entry?.spacer) return null;
  const axis = axisIndex(entry.spacer);
  const start = (capture.origins.get(key) ?? entry.box)[axis];
  const expectedPx = gridPixel(start + entry.spacer.extent, capture.scale) - gridPixel(start, capture.scale);
  const expected = r2Cents(expectedPx / capture.scale);
  if (Math.abs(r2Cents(entry.box[axis + 2]) - expected) < 100) return null;
  return `${named(entry.node.id, capture.byId)} is at ${formatBox(entry.box)} ${when}: the runner's list spacer should draw ${expected / 100} points ${axis === 0 ? 'wide' : 'tall'}`;
}

/**
 * The places a scroll offset draws elsewhere in the two captures: each consumer of a scroll or view timeline whose
 * scroller stands at another offset (a fresh build starts every scroller at its start), and every place under one.
 */
function scrollDriven(before, after) {
  const driven = new Set();
  for (const [key, { parent }] of before.order) { // preorder: a parent is decided before its children
    const was = before.timelines.get(key), now = after.timelines.get(key);
    const moved = was === undefined || now === undefined ? was !== now : Math.abs(r2Cents(was) - r2Cents(now)) >= 1;
    if (moved || driven.has(parent)) driven.add(key);
  }
  return driven;
}

/**
 * Compare drawn boxes to a point, reporting the outermost differences. A fresh build sizes unmounted rows by
 * estimate, so only a spacer's main-axis size may differ. Accumulate that size difference in layout points,
 * snap the expected displacement on UIKit's pixel grid and express it relative to the enclosing scroller.
 * A scroll or view timeline's consumer whose scroller stands at another offset is not compared, nor is anything
 * under it: the offset places it, and the boxes are read without the offset.
 */
export function frameDifferences(before, after) {
  const spacers = new Set(), differs = new Map();
  const driven = scrollDriven(before, after);
  const ownerOf = (capture, entry) => capture.spaceOwners.get(entry?.space);
  const sameScale = before.scale === after.scale;
  if (sameScale) {
    for (const [key, { spacer }] of before.order) {
      if (!spacer) continue;
      const fresh = after.order.get(key)?.spacer;
      const was = before.boxes.get(key), now = after.boxes.get(key);
      if (fresh && (fresh.axis !== spacer.axis || (was && now && ownerOf(before, was) !== ownerOf(after, now)))) continue;
      spacers.add(key);
    }
    for (const [key, { spacer }] of after.order) {
      if (spacer && !before.order.has(key)) spacers.add(key);
    }
  }
  const { drawnShift, drawnSizeShift } = spacerDisplacements(before, after, spacers);
  const scale = after.scale;
  for (const [key, was] of before.boxes) {
    // The document head supplies metadata and has no visible position (LLP 1048.003 D1)
    if (was.node.type === 'Head' || driven.has(key)) {
      continue;
    }
    const now = after.boxes.get(key);
    const badSpacerSize = spacerSizeError(before, key, was, 'after the steps')
      ?? spacerSizeError(after, key, now, 'when built fresh');
    if (badSpacerSize) {
      differs.set(key, { parent: was.parent, line: badSpacerSize });
      continue;
    }
    if (!now) continue;
    const owner = ownerOf(before, was);
    let frameX = 0, frameY = 0, stickyX = 0, stickyY = 0;
    let sizeShift = zero;
    if (sameScale && owner === ownerOf(after, now)) {
      const shift = drawnShift.get(key) ?? zero;
      const scroller = drawnShift.get(owner) ?? zero;
      frameX = shift[0] - scroller[0];
      frameY = shift[1] - scroller[1];
      sizeShift = drawnSizeShift.get(key) ?? zero;
      if (was.sticky && was.stickyRules === now.stickyRules) {
        stickyX = (was.sticky[0] - now.sticky[0]) * scale;
        stickyY = (was.sticky[1] - now.sticky[1]) * scale;
      }
    }
    const expX = expectedCoordCents(now.box[0], frameX + stickyX, scale);
    const expY = expectedCoordCents(now.box[1], frameY + stickyY, scale);
    const expected = [expX, expY, expectedCoordCents(now.box[2], sizeShift[0], scale),
      expectedCoordCents(now.box[3], sizeShift[1], scale)];
    const mainSize = spacers.has(key) ? axisIndex(was.spacer) + 2 : -1;
    const mismatch = was.box.some((v, i) => i !== mainSize && Math.abs(r2Cents(v) - expected[i]) >= 100);
    if (!mismatch) continue;

    const adjustmentCents = expected.map((value, i) => i === mainSize ? 0 : value - r2Cents(now.box[i]));
    let adjustment = '';
    if (adjustmentCents.some((value) => value !== 0)) {
      const moved = was.box.map((value, i) => (r2Cents(value) - adjustmentCents[i]) / 100);
      const reason = stickyX || stickyY
        ? (frameX || frameY ? 'the list spacer and sticky shifts' : 'the sticky shift')
        : "the list spacer's shift";
      adjustment = ` (${formatBox(moved)} after ${reason})`;
    }
    differs.set(key, { parent: was.parent, line:
      `${named(was.node.id, before.byId)} is at ${formatBox(was.box)} after the steps${adjustment} and at ${formatBox(now.box)} when built fresh: the host kept layout from what happened before, which a person sees until something re-renders` });
  }
  for (const [key, now] of after.boxes) {
    if (before.boxes.has(key)) continue;
    const line = spacerSizeError(after, key, now, 'when built fresh');
    if (line) differs.set(key, { parent: now.parent, line });
  }
  return [...differs.values()].filter(({ parent }) => !differs.has(parent)).map(({ line }) => line);
}

const formatBox = ([x, y, w, h]) => `(${x}, ${y}) ${w}×${h}`;
