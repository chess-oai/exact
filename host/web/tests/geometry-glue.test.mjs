// LLP 1039 D9 on the wasm target: the page's geometry (the safe-area insets,
// the segments, the keyboard's overlap) never reaches the runner before the
// size that brought it. The glue's own listeners run on real `resize` events
// of the window and the visual viewport: a rotation is one `exact_resize`
// carrying the geometry, whichever event comes first, and the geometry alone
// (the keys moving) is `exact_set_viewport_geometry` at the size already told.
// The root is fitted before the runner hears either event (`onVisualViewport`).
import { expect, test } from 'bun:test';
import { hostFixtureFile as readFileSync, glueDeclarations } from './glue-fixture.mjs';
import { parseSync } from 'rolldown/utils';
import vm from 'node:vm';

const source = readFileSync(new URL('../glue.js', import.meta.url), 'utf8');
const declarations = glueDeclarations(source, ['toldScreenReader', 'geometryChanged', 'pageChanged', 'resizeRunner', 'mediaChanged']);
const environment = readFileSync(new URL('../navigation/environment.js', import.meta.url), 'utf8');
const orientation = glueDeclarations(environment, ['r2', 'keyboardHeightOverride', 'readHostKeyboardInset', 'onKeyboard', 'screenOrientation', 'orientationCode', 'onPreferences', 'onVisualViewport']);
// Register the window, visual viewport, keyboard and preference listeners as the page does.
const registrations = parseSync('glue.js', source).program.body
  .filter(s => s.type === 'ExpressionStatement')
  .map(s => source.slice(s.start, s.end))
  .filter(text => /addEventListener\("resize"|^onPreferences\(|^onVisualViewport\(|^onKeyboard\(/.test(text));

function page() {
  const calls = [], batches = [], window = new EventTarget();
  const visualViewport = Object.assign(new EventTarget(), { height: 874, scale: 1, offsetTop: 0 });
  const virtualKeyboard = Object.assign(new EventTarget(), { boundingRect: { height: 0 } });
  const state = {
    innerWidth: 402, innerHeight: 874, JSON,
    screen: { orientation: Object.assign(new EventTarget(), {type: "portrait-primary", angle: 0}) },
    navigator: { virtualKeyboard },
    queries: () => [], updates: () => [], anyInputs: () => [], document: { body: {} }, visualViewport,
    addEventListener: window.addEventListener.bind(window),
    readOut: value => value, applyBatch: () => { batches.push('batch'); }, notifyKeyboardGeometry: () => { batches.push('notifyKeyboard'); }, presence: { resize: x => x },
    now: () => 0, preferences: () => 0, foldBits: () => 0, requestAnimationFrame: () => {}, positionContexts: () => {},
    pageFacts: { bits: () => 0, rootFontSize: () => 16, displayScale: () => 3,
      read: () => ({ 'screen-reader': state.reader ?? 'unknown' }),
      screenReaderCode: () => ['unknown', 'off', 'on'].indexOf(state.reader ?? 'unknown') },
    pageGeometry: () => JSON.stringify([[state.innerWidth > state.innerHeight ? 0 : 62, 0, 21, 0], [], 0]),
    writeIn: text => { calls.push(['write', text]); return text.length; },
    incarnation: 1, syncViewportFit: () => { calls.push(['fit']); },
    wasm: {
      exact_resize: (w, h, _now, _prefs, len) => { calls.push(['resize', w, h, len]); return state.refuse ? '{"ops":[],"error":"viewport: InvalidViewport"}' : '{}'; },
      exact_set_viewport_geometry: len => { calls.push(['geometry', state.innerWidth, state.innerHeight, len]); batches.push('geometry'); return '{}'; },
      exact_set_page: () => { batches.push('page'); return '{}'; },
      exact_set_root_font_size: () => { batches.push('rootFontSize'); return '{}'; },
      exact_set_display_scale: () => { batches.push('displayScale'); return '{}'; },
      exact_set_orientation: code => { state.orientationCodeRead = code; },
      exact_set_screen_reader: code => { state.readerCode = code; },
    },
  };
  state.host = state;
  vm.createContext(state);
  vm.runInContext(`${orientation}\n${declarations}\n${registrations.join('\n')}`, state);
  const rotate = () => { [state.innerWidth, state.innerHeight] = [state.innerHeight, state.innerWidth]; };
  return { calls, batches, window, visualViewport, virtualKeyboard, rotate, state,
    reader: value => { state.reader = value; vm.runInContext('pageChanged()', state); } };
}

test('a screen half-turn reaches wasm at the same window size', () => {
  const p = page();
  Object.assign(p.state.screen.orientation, {type: 'portrait-secondary', angle: 180});
  p.state.screen.orientation.dispatchEvent(new Event('change'));
  expect(p.state.orientationCodeRead).toBe(26);
  expect(p.calls.filter(([op]) => op === 'resize').map(row => row.slice(1, 3))).toEqual([[402, 874]]);
});

test('a screen-reader substitute reaches the viewport at the current size', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));
  expect(p.state.readerCode).toBe(0);
  for (const [value, code] of [['on', 2], ['off', 1], ['unknown', 0]]) {
    p.calls.length = 0;
    p.reader(value);
    expect(p.state.readerCode).toBe(code);
    expect(told(p.calls)[0]).toEqual(['resize', 402, 874, 18]);
  }
});

const told = calls => calls.filter(c => c[0] === 'resize' || c[0] === 'geometry');

test('the window glue registers its resize listeners', () => {
  expect(registrations.length).toBeGreaterThanOrEqual(2);
});

test('the root is fitted before the runner hears a resize of the window or of the visual viewport', () => {
  const p = page();
  for (const target of [p.window, p.visualViewport]) {
    p.calls.length = 0;
    p.rotate();
    target.dispatchEvent(new Event('resize'));
    expect(p.calls.map(c => c[0]).filter(op => op !== 'write').slice(0, 2)).toEqual(['fit', 'resize']);
  }
});

test('a rotation is one exact_resize with its geometry, then nothing at the old size', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));
  p.calls.length = 0;
  p.rotate();
  p.window.dispatchEvent(new Event('resize'));
  const after = told(p.calls);
  expect(after[0]).toEqual(['resize', 874, 402, 17]);
  // The geometry told after it is at the new size, never at the size before.
  expect(after.slice(1).every(c => c[0] === 'geometry' && c[1] === 874)).toBe(true);
});

test('the visual viewport resizing first still sends the size with the geometry', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));
  p.calls.length = 0;
  p.rotate();
  p.visualViewport.dispatchEvent(new Event('resize'));
  expect(told(p.calls)[0]).toEqual(['resize', 874, 402, 17]);
  expect(told(p.calls).some(c => c[0] === 'geometry' && c[1] !== 874)).toBe(false);
});

test('the keys moving at the told size send the geometry alone', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));
  p.calls.length = 0;
  p.visualViewport.dispatchEvent(new Event('resize'));
  expect(told(p.calls)).toEqual([['geometry', 402, 874, 18]]);
});

test('a refused size is not taken as told: the geometry never follows it alone', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));
  p.calls.length = 0;
  p.state.refuse = true;
  p.rotate();
  p.window.dispatchEvent(new Event('resize'));
  p.visualViewport.dispatchEvent(new Event('resize'));
  const after = told(p.calls);
  expect(after.length).toBeGreaterThan(0);
  expect(after.every(c => c[0] === 'resize' && c[1] === 874)).toBe(true);
  // Taken at last: the geometry alone follows at that size.
  p.state.refuse = false;
  p.calls.length = 0;
  p.visualViewport.dispatchEvent(new Event('resize'));
  expect(told(p.calls)[0]).toEqual(['resize', 874, 402, 17]);
  p.calls.length = 0;
  p.visualViewport.dispatchEvent(new Event('resize'));
  expect(told(p.calls)).toEqual([['geometry', 874, 402, 17]]);
});

test('a visual-viewport scroll or VirtualKeyboard change sends only one geometry batch', () => {
  const p = page();
  p.window.dispatchEvent(new Event('resize'));

  // Simulate software keyboard shrinking the visual viewport, then panning it.
  p.visualViewport.height = 574;
  p.visualViewport.dispatchEvent(new Event('resize'));
  p.calls.length = 0;
  p.batches.length = 0;
  p.visualViewport.offsetTop = 80;
  p.visualViewport.dispatchEvent(new Event('scroll'));
  expect(told(p.calls)).toEqual([['geometry', 402, 874, 18]]);
  expect(p.batches).toEqual(['geometry', 'batch', 'notifyKeyboard']);

  // VirtualKeyboard API geometrychange also sends geometry alone, without page/font/scale batches.
  p.calls.length = 0;
  p.batches.length = 0;
  p.virtualKeyboard.boundingRect = { height: 240 };
  p.virtualKeyboard.dispatchEvent(new Event('geometrychange'));
  expect(told(p.calls)).toEqual([['geometry', 402, 874, 18]]);
  expect(p.batches).toEqual(['geometry', 'batch', 'notifyKeyboard']);
});
