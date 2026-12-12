// #2778: JS target `pointerup` `preventDefault()` cancels the DOM event, and pointer offsets
// are measured after work due at arrival (`advanceBeforeInput`) moves the node.
import { expect, mock, test } from 'bun:test';

mock.module('./navigation.js', () => import('../web/navigation.js'));
mock.module('./names.js', () => ({ sourceTypes: {} }));

const { setEvents, on, onPointer } = await import('./events.js');
const { preventDefault } = await import('./commands.js');
const { clock, every, Tasks } = await import('./clock.js');

test('JS target preventDefault cancels both pointerdown and pointerup (#2778)', () => {
  const cmd = preventDefault();
  const make = type => ({ type, called: 0, preventDefault() { this.called++; } });
  for (const [type, expected] of [['pointerdown', 1], ['pointerup', 1], ['pointercancel', 0]]) {
    const ev = make(type);
    setEvents(null, ev);
    try { cmd(); } finally { setEvents(null, null); }
    expect(ev.called).toBe(expected);
  }
});

test('JS target pointer offsets reflect layout moved by work due at arrival (#2778)', () => {
  const prevWindow = globalThis.window;
  const prevDocument = globalThis.document;
  const prevGetComputedStyle = globalThis.getComputedStyle;
  const prevElement = globalThis.Element;
  globalThis.Element = class {};
  const docListeners = new Map();
  const makeTarget = () => {
    const map = new Map();
    return {
      isConnected: true,
      offsetWidth: 100,
      offsetHeight: 40,
      closest: () => null,
      matches: () => false,
      hasAttribute: () => false,
      addEventListener(type, fn) { (map.get(type) ?? map.set(type, []).get(type)).push(fn); },
      removeEventListener(type, fn) { const l = map.get(type); if (l) map.set(type, l.filter(x => x !== fn)); },
      fire(type, ev) { for (const fn of [...(map.get(type) ?? [])]) fn(ev); },
    };
  };
  const el = makeTarget();
  let rectLeft = 10, rectTop = 20;
  el.getBoundingClientRect = () => ({ left: rectLeft, top: rectTop, width: 100, height: 40 });
  const doc = {
    addEventListener(type, fn) { (docListeners.get(type) ?? docListeners.set(type, []).get(type)).push(fn); },
    removeEventListener(type, fn) { const l = docListeners.get(type); if (l) docListeners.set(type, l.filter(x => x !== fn)); },
    fire(type, ev) { for (const fn of [...(docListeners.get(type) ?? [])]) fn(ev); },
  };
  globalThis.window = {
    addEventListener() {},
    removeEventListener() {},
  };
  globalThis.document = doc;
  globalThis.getComputedStyle = () => ({ borderLeftWidth: '0px', paddingLeft: '0px', borderTopWidth: '0px', paddingTop: '0px' });
  const prevAgent = clock.agent, prevNow = clock.now, prevTimers = clock.timers.splice(0), prevTasks = Tasks.splice(0);
  try {
    clock.agent = true;
    clock.now = 0;
    const seen = [];
    on(el, 'pointerdown', r => seen.push(['down', r[0], r[1]]), onPointer);
    on(el, 'pointerup', r => seen.push(['up', r[0], r[1]]), onPointer);
    // Due timer at arrival moves the element from (10, 20) to (60, 80).
    every(50, () => { rectLeft = 60; rectTop = 80; }, true, 'move1');
    clock.now = 100;
    const downEv = {
      type: 'pointerdown', pointerId: 1, pointerType: 'mouse', button: 0, buttons: 1,
      pressure: 0.5, clientX: 100, clientY: 120, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
      isPrimary: true, target: el, composedPath: () => [el], preventDefault() {},
    };
    doc.fire('pointerdown', downEv);
    expect(seen).toEqual([['down', 40, 40]]);

    // A second due timer moves the element again before pointerup.
    every(10, () => { rectLeft = 30; rectTop = 50; }, true, 'move2');
    clock.now = 120;
    const upEv = {
      type: 'pointerup', pointerId: 1, pointerType: 'mouse', button: 0, buttons: 0,
      pressure: 0, clientX: 100, clientY: 120, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
      isPrimary: true, target: el, composedPath: () => [el], preventDefault() {},
    };
    doc.fire('pointerup', upEv);
    expect(seen).toEqual([['down', 40, 40], ['up', 70, 70]]);
  } finally {
    clock.agent = prevAgent;
    clock.now = prevNow;
    clock.timers.splice(0, clock.timers.length, ...prevTimers);
    Tasks.splice(0, Tasks.length, ...prevTasks);
    globalThis.window = prevWindow;
    globalThis.document = prevDocument;
    globalThis.getComputedStyle = prevGetComputedStyle;
    globalThis.Element = prevElement;
  }
});
