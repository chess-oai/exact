// Which Swift capability products an Apple build links (`appleComposition`, LLP 1047.001 D4, D6, D10).
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { appleComposition } from './link.mjs';

test('production links the baked set; development links costly frameworks by use (LLP 1047.001.000 E, F)', () => {
  const graph = { uses: ['markdown', 'picker'] };
  const baked = linked => ({ inputs: { linked } });
  const auth = { inputs: { linked: ['auth_session', 'media_picker', 'numerals', 'tips', 'frame_health'] }, reach: { auth: { sessions: true } } };
  assert.deepEqual(appleComposition(graph, true, [], baked(graph.uses)), { link: 'markdown,picker', products: ['ExactMarkdown', 'ExactPickers'] });
  assert.deepEqual(appleComposition({ uses: [] }, true, [], baked([])), { link: 'none', products: [] });
  assert.deepEqual(appleComposition(graph, true, [], baked([...graph.uses, 'auth_session'])).products, ['ExactMarkdown', 'ExactPickers', 'ExactAuthSession']);
  assert.deepEqual(appleComposition(graph, false).products, ['ExactGroupedLists', 'ExactMarkdown', 'ExactCollections', 'ExactSurfaces', 'ExactDrag', 'ExactPickers', 'ExactPresence', 'ExactEffects', 'ExactSvg', 'ExactImages', 'ExactNativeViews', 'ExactControls', 'ExactFlights', 'ExactSticky', 'ExactNotifications', 'ExactHostEventMailbox', 'ExactActivities', 'ExactWakeCarriers', 'ExactGradients', 'ExactTraces', 'ExactWakeLock', 'ExactContentRegions', 'ExactVideo', 'ExactWebViews', 'ExactSound', 'ExactMIDI', 'ExactAnimations', 'ExactNavigation', 'ExactTextSelection', 'ExactWidgetPublication', 'ExactToolDoor', 'ExactIndexMirror', 'ExactDialogs', 'ExactSharing', 'ExactDragOut', 'ExactDragIn', 'ExactFrameHealth']);
  assert.deepEqual(appleComposition(graph, false, [], auth).products,
    ['ExactGroupedLists', 'ExactMarkdown', 'ExactCollections', 'ExactSurfaces', 'ExactDrag', 'ExactPickers', 'ExactAuthSession', 'ExactPresence', 'ExactEffects', 'ExactSvg', 'ExactImages', 'ExactNativeViews', 'ExactControls', 'ExactFlights', 'ExactSticky', 'ExactNotifications', 'ExactHostEventMailbox', 'ExactActivities', 'ExactWakeCarriers', 'ExactGradients', 'ExactTraces', 'ExactWakeLock', 'ExactContentRegions', 'ExactVideo', 'ExactWebViews', 'ExactSound', 'ExactMIDI', 'ExactAnimations', 'ExactNavigation', 'ExactTextSelection', 'ExactWidgetPublication', 'ExactToolDoor', 'ExactIndexMirror', 'ExactDialogs', 'ExactSharing', 'ExactDragOut', 'ExactDragIn', 'ExactFrameHealth']);
  assert.deepEqual(appleComposition({ uses: ['picker', 'media_picker'] }, false, [], auth).products,
    ['ExactGroupedLists', 'ExactMarkdown', 'ExactCollections', 'ExactSurfaces', 'ExactDrag', 'ExactPickers', 'ExactMediaPicker', 'ExactAuthSession', 'ExactPresence', 'ExactEffects', 'ExactSvg', 'ExactImages', 'ExactNativeViews', 'ExactControls', 'ExactFlights', 'ExactSticky', 'ExactNotifications', 'ExactHostEventMailbox', 'ExactActivities', 'ExactWakeCarriers', 'ExactGradients', 'ExactTraces', 'ExactWakeLock', 'ExactContentRegions', 'ExactVideo', 'ExactWebViews', 'ExactSound', 'ExactMIDI', 'ExactAnimations', 'ExactNavigation', 'ExactTextSelection', 'ExactWidgetPublication', 'ExactToolDoor', 'ExactIndexMirror', 'ExactDialogs', 'ExactSharing', 'ExactDragOut', 'ExactDragIn', 'ExactFrameHealth']);
  assert.equal(appleComposition(graph, false, ['auth_session']).products.includes('ExactAuthSession'), true);
  // Numerals, TipKit, SwiftUI and QuickLook cost every launch: linked in development too only by use.
  for (const [use, prod] of [['numerals', 'ExactNumerals'], ['tips', 'ExactTips'], ['show_file', 'ExactShowFile']]) {
    assert.deepEqual([appleComposition({ uses: [use] }, false).products.includes(prod), appleComposition(graph, false).products.includes(prod)], [true, false]);
  }
  assert.deepEqual(appleComposition({ uses: ['share'] }, true, [], baked(['share'])).products, ['ExactSharing']);
  assert.deepEqual(appleComposition({ uses: ['share', 'show_file'] }, true, [], baked(['share', 'show_file'])).products, ['ExactSharing', 'ExactShowFile']);
  assert.deepEqual([appleComposition(undefined, false).link, appleComposition(graph, true).link], ['all', 'all']);
  // Frame health follows the bake's set in development too, which leaves it out where app.json says `"mode": "off"`
  const health = (composition) => composition.products.includes('ExactFrameHealth');
  assert.deepEqual([health(appleComposition(graph, false, [], baked(['frame_health']))), health(appleComposition(graph, false, [], baked(['markdown']))),
    health(appleComposition(undefined, false, [], baked([])))], [true, false, false]);
});

test('presence links its Swift backend by grants or ahead in production and stays available in development', () => {
  const baked = linked => ({ inputs: { linked } });
  assert.deepEqual(appleComposition({ uses: ['io', 'presence'] }, true, [], baked(['io', 'presence'])),
    { link: 'io,presence', products: ['ExactPresence'] });
  assert.deepEqual(appleComposition({ uses: ['io'] }, true, [], baked(['io'])).products, []);
  assert.deepEqual(appleComposition({ uses: [] }, true, ['presence'], baked(['presence'])).products, ['ExactPresence']);
  assert.ok(appleComposition({ uses: [] }, false).products.includes('ExactPresence'));
});

test('production Swift follows the baked linked set when the grant ceiling is unknown', () => {
  const compat = { inputs: { grantCeiling: null, linked: ['io', 'presence', 'auth_session'] } };
  assert.deepEqual(appleComposition({ uses: [] }, true, [], compat),
    { link: 'io,presence,auth_session', products: ['ExactAuthSession', 'ExactPresence'] });
});
