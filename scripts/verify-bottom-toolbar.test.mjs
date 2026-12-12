import { expect, test } from 'bun:test';
import { largestText } from './verify.mjs';

const view = (id, props = {}, children = []) => ({ id, type: 'View', props, children });
const bottom = { accessibilityRole: 'toolbar', toolbarPlacement: 'bottom' };
const origin = { navigationKey: 'home', navigationBack: 'back' };
const label = (id, testId) => ({ id, type: 'Text', props: { testId, text: testId } });
const bar = (id, testId, props = bottom) => [view(id, props, [id + 1]), label(id + 1, testId)];

async function findings(nodes, manifest = { host: { ios: {}, web: {} } }) {
  const items = nodes.filter(n => n.type === 'Text').map(({ id, props }, index) => ({
    id, x: 16, y: 30 + index * 64, w: 60, h: 53, text: props.text, over: [32, 0],
  }));
  const s = { host: 'web', state: async () => ({}), resize: async () => {}, prefer: async () => {}, clock: async () => {},
    op: async ({ op }) => op === 'tree' ? { nodes } : { viewport: { w: 390, h: 844 }, items } };
  const result = await largestText(s, 'home', { manifest });
  expect(result.error).toBeUndefined();
  return result.lines.map(line => /^  clipped\s+(\S+)/.exec(line)?.[1]);
}

test('the largest-text pass omits route bottom toolbars when the app targets iOS', async () => {
  const nodes = [view(1, origin, [2]), view(2, { navigationKey: 'home', navigationBar: 'none' }, [10, 12, 14, 16]),
    label(10, 'body'), ...bar(12, 'ordinary', { accessibilityRole: 'toolbar' }),
    ...bar(14, 'keyboard', { ...bottom, toolbarPlacement: 'keyboard' }), ...bar(16, 'bottom')];
  expect(await findings(nodes)).toEqual(['body', 'ordinary', 'keyboard']);
  expect(await findings(nodes, { deploy: { store: { ios: '0' } } })).toEqual(['body', 'ordinary', 'keyboard']);
  for (const host of [{ web: {} }, { android: {} }, {}]) {
    expect(await findings(nodes, { host })).toEqual(['body', 'ordinary', 'keyboard', 'bottom']);
  }
});

test('the largest-text pass omits only visible bottom toolbar rows directly in a native route', async () => {
  const nodes = [view(1, origin, [2, 6]), view(2, { navigationKey: 'home' }, [3, 10, 12, 14, 16, 18, 20]),
    view(3, {}, [4]), ...bar(4, 'nested'), ...bar(6, 'on-root'),
    ...bar(10, 'wrong-role', { ...bottom, accessibilityRole: 'group' }),
    ...bar(12, 'not-displayed'), ...bar(14, 'hidden'), ...bar(16, 'collapsed'),
    ...bar(18, 'first'), ...bar(20, 'second')];
  nodes.find(n => n.id === 12).style = { display: { value: 'none' } };
  nodes.find(n => n.id === 14).style = { visibility: { value: 'hidden' } };
  nodes.find(n => n.id === 16).style = { visibility: { value: 'collapse' } };
  const kept = ['nested', 'on-root', 'wrong-role', 'not-displayed', 'hidden', 'collapsed'];
  expect(await findings(nodes)).toEqual(kept);
  expect(await findings([view(0), ...nodes])).toEqual([...kept, 'first', 'second']);
  expect(await findings([view(1, { navigationKey: 'home' }, [2, 6]), ...nodes.slice(1)])).toEqual([...kept, 'first', 'second']);
});

test('the largest-text pass reads bottom toolbars in the panels named by the first root tablist', async () => {
  const panel = (id, name, key, button) => [view(id, { accessibilityRole: 'tabpanel', id: name }, [id + 1]),
    view(id + 1, { navigationKey: key }, [id + 2]), ...bar(id + 2, button)];
  const list = (id, name) => [view(id, { accessibilityRole: 'tablist' }, [id + 1]),
    view(id + 1, { accessibilityRole: 'tab', accessibilityControls: name })];
  const nodes = [view(1, origin, [2, 7, 9, 14, 18, 22]), view(2, { navigationKey: 'home' }, [3]), ...bar(3, 'outside-panels'),
    ...list(7, 'missing'), ...list(9, 'shown'), ...panel(14, 'shown', 'home', 'projected'),
    ...panel(18, 'other', 'other', 'other-panel'), ...list(22, 'other')];
  expect(await findings(nodes)).toEqual(['outside-panels', 'other-panel']);
  expect(await findings([view(1, { ...origin, navigationKey: 'other' }, nodes[0].children), ...nodes.slice(1)]))
    .toEqual(['outside-panels', 'projected', 'other-panel']);
});
