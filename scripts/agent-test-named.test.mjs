import { test, expect } from 'bun:test';
import { nodeNamed, textExpectation, textOf } from './agent-test.mjs';

// Two routes' card menus, each a popover holding a "Favorite" button: the closed one is drawn nowhere
const menus = (firstOpen) => [
  { id: 1, depth: 0, type: 'View', props: {}, parent: undefined },
  { id: 2, depth: 1, type: 'View', props: { id: 'menu-a', popover: 'auto' }, open: firstOpen, parent: 1 },
  { id: 3, depth: 2, type: 'Control', props: {}, handlers: ['press'], parent: 2 },
  { id: 4, depth: 3, type: 'Text', props: { text: 'Favorite' }, parent: 3 },
  { id: 5, depth: 1, type: 'View', props: { id: 'menu-b', popover: 'auto' }, open: true, parent: 1 },
  { id: 6, depth: 2, type: 'Control', props: {}, handlers: ['press'], parent: 5 },
  { id: 7, depth: 3, type: 'Text', props: { text: 'Favorite' }, parent: 6 },
];

test('A name leaves out a closed popover, which is drawn nowhere', () => {
  expect(nodeNamed(menus(false), 'Favorite')?.id).toBe(6);
});

test('A name still refuses two open popovers that both carry it', () => {
  expect(() => nodeNamed(menus(true), 'Favorite')).toThrow(/names 2 views/);
});

test('A name under a hidden box is left out of the live pass', () => {
  const nodes = menus(true);
  nodes[1] = { ...nodes[1], hidden: true };
  expect(nodeNamed(nodes, 'Favorite')?.id).toBe(6);
});

// The runner's tree for `row` > `text "x"` > `text "run"`: the kernel's hosts draw `x` alone (text_runs.rs).
test('A text with a value speaks for what it holds, and a text that draws nothing reads as empty', () => {
  const nodes = [
    { id: 1, depth: 0, type: 'View', props: { testId: 'row' } },
    { id: 2, depth: 1, type: 'Text', props: { text: 'x' } },
    { id: 3, depth: 2, type: 'Text', props: { text: 'run' } },
    { id: 4, depth: 1, type: 'Text', props: { text: '!' } },
    { id: 5, depth: 0, type: 'Text', props: {} },
    { id: 6, depth: 0, type: 'View', props: {} },
  ];
  expect([1, 2, 5, 6].map(id => textOf(nodes, nodes[id - 1]))).toEqual(['x!', 'x', '', undefined]);
  // A failure names the texts that were joined, not the run the valued text holds.
  expect(textExpectation(nodes, 'row', 'x')?.message).toBe('text of "row" is "x!", expected "x" (joined from its descendants: "x" + "!"; to assert one, give that text its own testId)');
  expect(nodeNamed(nodes, 'run')?.id).toBe(3);

  // A runner row whose joined children happen to equal its `value` still lists its contributors,
  // while a Control reading `checked` does not list descendant texts it did not join.
  const valued = [
    { id: 1, depth: 0, type: 'View', props: { testId: 'valued-row', value: 'x!' } },
    { id: 2, depth: 1, type: 'Text', props: { text: 'x' } },
    { id: 3, depth: 1, type: 'Text', props: { text: '!' } },
    { id: 4, depth: 0, type: 'Control', props: { testId: 'toggle', checked: true } },
    { id: 5, depth: 1, type: 'Text', props: { text: 'On' } },
    { id: 6, depth: 1, type: 'Text', props: { text: '!' } },
  ];
  expect(textExpectation(valued, 'valued-row', 'y')?.message).toBe('text of "valued-row" is "x!", expected "y" (joined from its descendants: "x" + "!"; to assert one, give that text its own testId)');
  expect(textExpectation(valued, 'toggle', 'false')?.message).toBe('text of "toggle" is "true", expected "false"');
});
