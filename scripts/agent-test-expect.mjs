// Tree-node expectations for authored tests (`agent-test.mjs`): pure reads over
// a `tree` reply's preorder `nodes` array.
import { unopenedHint } from './agent-compare.mjs';

/** The text `expect text` reads (kanban F19, shop F15): the node's own `text`, which is what it draws, else a checkbox's
 * `checked` as `true` or `false`, else a control's value (a select's options are its choices, not its text; LLP 1087
 * wizard trials), else its descendants' in order — the web's `textContent`, a button's label — else a field's value.
 * A descendant with a `text` speaks for what it holds: the kernel's hosts draw no run of a text that has a value, and
 * the web's tree gives such a text its runs' words too (agent.js). A `text` that draws nothing reads as "".
 * `nodes` is a `tree` reply's, in preorder. */
function readText(nodes, node, live = false) {
  if (node.props.text != null) return { text: node.props.text, runs: [] };
  // A checkbox or switch (only those take `checked`): `true` or `false`.
  if (node.type === 'Control' && node.props.checked != null) return { text: String(node.props.checked), runs: [] };
  if (node.type === 'Control' && node.props.value != null) return { text: node.props.value, runs: [] };
  const runs = runsOf(nodes, node, live);
  return runs.length
    ? { text: runs.join(''), runs }
    : { text: node.props.value ?? (/^(Text|SvgText|SvgTSpan)$/.test(node.type) ? '' : undefined), runs: [] };
}

export function textOf(nodes, node, live = false) {
  return readText(nodes, node, live).text;
}

// The descendants' texts `textOf` joins. `live`: only what an active screen shows (a covered descendant's text is not
// this node's name).
function runsOf(nodes, node, live = false) {
  const runs = [];
  for (let i = nodes.indexOf(node) + 1, under = Infinity; i < nodes.length && nodes[i].depth > node.depth; i++) {
    if (nodes[i].depth > under) continue;
    under = Infinity;
    if (nodes[i].props.text == null || live && nodes[i].inactive) continue;
    runs.push(nodes[i].props.text);
    under = nodes[i].depth;
  }
  return runs;
}

/** The node a test's target names in a tree: a covered screen's copy only when no active one carries it (shop F16). */
export const targetNode = (nodes, target) => {
  const matches = nodes.filter((n) => n.props.testId === target);
  return matches.find((m) => !m.inactive) ?? matches[0];
};

/** `expect text <target> == <value>` over a `tree` reply's nodes: null when it holds, else `{ message }` — with
 * `unshown` when the tree's text is right but the shipped app does not show the node: a header node the iOS
 * navigation bar leaves out, which the agent's own chrome still paints (LLP 1116 D2). No clock can change that. */
export function textExpectation(nodes, target, value) {
  const n = targetNode(nodes, target), { text: got, runs } = n ? readText(nodes, n) : { text: undefined, runs: [] };
  const parts = runs.length > 1 ? ` (joined from its descendants: ${runs.map((r) => JSON.stringify(r)).join(' + ')}; to assert one, give that text its own testId)` : '';
  if (got !== value) return { message: `text of "${target}" is ${n ? JSON.stringify(got) : `absent (no view carries that testId${unopenedHint(nodes)})`}, expected ${JSON.stringify(value)}${parts}` };
  return n.unshown ? { message: `text of "${target}" is ${JSON.stringify(got)}, but ${n.unshown}`, unshown: true } : null;
}

/** `expect tree <present|missing> <target>`, as `textExpectation`: a node present in the tree that the shipped app does not show is not present. */
export function treeExpectation(nodes, target, present) {
  const n = targetNode(nodes, target);
  if (!!n !== present) return { message: `expected testId "${target}" ${present ? 'present' : 'absent'}, it was ${n ? 'present' : `absent${unopenedHint(nodes)}`}` };
  return present && n.unshown ? { message: `testId "${target}" is in the tree, but ${n.unshown}`, unshown: true } : null;
}

/** Whether a tree node is a disabled control: every host's tree reports the prop as `true`. `aria-disabled`
 * (`accessibilityDisabled`) reads as disabled for an expectation, but its press still dispatches, so only
 * a truly disabled control has its press refused (`refuseDisabled`). */
const propTrue = (n, key) => n?.props?.[key] === true || n?.props?.[key] === 'true';
export const isDisabled = (n) => propTrue(n, 'disabled');
const readsDisabled = (n) => isDisabled(n) || propTrue(n, 'accessibilityDisabled');

/** `expect disabled|enabled <target>` (LLP 1116.010 D3): null when the control the target names is as asked, else `{ message }`. */
export function disabledExpectation(nodes, target, disabled) {
  const n = targetNode(nodes, target), word = disabled ? 'disabled' : 'enabled';
  if (!n) return { message: `expected "${target}" ${word}, no view carries that testId` };
  return readsDisabled(n) === disabled ? null : { message: `expected "${target}" ${word}, it was ${disabled ? 'enabled' : 'disabled'}` };
}

const isOpenable = (n) => n?.props?.popover != null || n?.props?.semanticTag === 'dialog';

function enclosingOpenable(nodes, node) {
  const idx = nodes.indexOf(node);
  if (idx > 0 && typeof node.depth === 'number') {
    let depth = node.depth;
    for (let i = idx - 1; i >= 0; i--) {
      const cur = nodes[i];
      if (typeof cur.depth === 'number' && cur.depth < depth) {
        depth = cur.depth;
        if (typeof cur.open === 'boolean' || isOpenable(cur)) return cur;
        if (depth === 0) break;
      }
    }
    return null;
  }
  if (node.parent == null) return null;
  const byId = new Map(nodes.map((n) => [n.id, n]));
  for (let cur = byId.get(node.parent); cur; cur = cur.parent != null ? byId.get(cur.parent) : null) {
    if (typeof cur.open === 'boolean' || isOpenable(cur)) return cur;
  }
  return null;
}

/** `expect open|closed <target>`: null when the popover or dialog the target names is as asked, else `{ message }`. */
export function openExpectation(nodes, target, open) {
  const n = targetNode(nodes, target), word = open ? 'open' : 'closed';
  if (!n) return { message: `expected "${target}" ${word}, no view carries that testId${unopenedHint(nodes)}` };
  if (typeof n.open !== 'boolean') {
    if (isOpenable(n)) return { message: `expected "${target}" ${word}, the host did not report open state for "${target}"` };
    const anc = enclosingOpenable(nodes, n);
    if (anc) {
      const kind = anc.props?.semanticTag === 'dialog' ? 'dialog' : 'popover';
      const state = typeof anc.open === 'boolean' ? ` (currently ${anc.open ? 'open' : 'closed'})` : '';
      const hint = anc.props?.testId != null
        ? `its enclosing ${kind} is "${anc.props.testId}"${state}; write \`expect ${word} "${anc.props.testId}"\``
        : `it sits inside ${anc.props?.id ? `${kind} #${anc.props.id}` : `a ${kind} (${anc.type}#${anc.id})`}${state}; put a testId on that ${kind} and target it`;
      return { message: `expected "${target}" ${word}, "${target}" is not a popover or dialog (${hint})` };
    }
    return { message: `expected "${target}" ${word}, "${target}" is not a popover or dialog` };
  }
  return n.open === open ? null : { message: `expected "${target}" ${word}, it was ${n.open ? 'open' : 'closed'}` };
}

/** `expect focused <target>`: null when a node the target names holds the focus, which every host's tree marks
 * (`focused`), else `{ message }` naming what holds it. */
export function focusedExpectation(nodes, target) {
  if (nodes.some((n) => n.props.testId === target && n.focused)) return null;
  const holder = nodes.find((n) => n.focused);
  const was = !targetNode(nodes, target) ? 'no view carries that testId' : !holder ? 'nothing has the focus' : `${holder.props.testId != null ? JSON.stringify(holder.props.testId) : `${holder.type}#${holder.id}`} has it`;
  return { message: `expected "${target}" focused, ${was}` };
}
