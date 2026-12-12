// Wasm host adoption of a served symbol element (expo/exact#3120): `create` preserves
// the served `--exact-symbol-mask` (and optional fit tail) when authored CSS matches,
// and `refreshSymbols` skips rewriting custom properties whose value already matches.
import { expect, test } from 'bun:test';
import vm from 'node:vm';
import { symbolMask } from '../symbol-geometry.js';
import { wasmSource, glueCase, glueDeclarations } from './glue-fixture.mjs';

const declarations = glueDeclarations(wasmSource, ['adoptedStyleMatches', 'applyProps', 'refreshSymbols']);
const createCase = glueCase(wasmSource, 'create');

function makeElement(tag, attrs = {}) {
  const attrMap = new Map(Object.entries(attrs));
  const props = new Map();
  let cssTextWrites = 0;
  const propWrites = [];

  const syncFromStyleAttr = () => {
    props.clear();
    const raw = attrMap.get('style') ?? '';
    for (const part of raw.split(';')) {
      const idx = part.indexOf(':');
      if (idx < 0) continue;
      const k = part.slice(0, idx).trim();
      const v = part.slice(idx + 1).trim();
      if (k) props.set(k, v);
    }
  };
  syncFromStyleAttr();

  const el = {
    tagName: tag.toUpperCase(),
    isConnected: true,
    complete: true,
    dataset: {},
    get src() { return attrMap.get('src') ?? ''; },
    set src(v) { attrMap.set('src', String(v)); },
    get currentSrc() { return attrMap.get('src') ?? ''; },
    getAttribute: k => (attrMap.has(k) ? attrMap.get(k) : null),
    hasAttribute: k => attrMap.has(k),
    setAttribute(k, v) {
      attrMap.set(k, String(v));
      if (k === 'style') syncFromStyleAttr();
    },
    removeAttribute(k) {
      attrMap.delete(k);
      if (k === 'style') props.clear();
    },
    addEventListener() {},
    style: {
      get cssText() { return attrMap.get('style') ?? ''; },
      set cssText(v) {
        cssTextWrites++;
        attrMap.set('style', String(v));
        syncFromStyleAttr();
      },
      getPropertyValue: k => props.get(k) ?? '',
      setProperty(k, v) {
        propWrites.push([k, String(v)]);
        props.set(k, String(v));
      },
      removeProperty(k) {
        props.delete(k);
      },
    },
    stats: () => ({ cssTextWrites, propWrites: [...propWrites], style: attrMap.get('style') ?? '' }),
  };
  return el;
}

function harness(adoptedEl, { fontSize = 16, weight = 400, objectFit = 'contain', objectPosition = '50% 50%' } = {}) {
  class FakeImage {}
  Object.setPrototypeOf(adoptedEl, FakeImage.prototype);
  const views = new Map();
  const state = {
    HTMLImageElement: FakeImage,
    HTMLIFrameElement: class {},
    HTMLInputElement: class {},
    HTMLTextAreaElement: class {},
    HTMLSelectElement: class {},
    HTMLMediaElement: class {},
    views,
    host: { incarnation: 1, inputReady: true, page: { adopting: new Map([[1, adoptedEl]]) } },
    collectionOp: null,
    adoptVirtualRowPosition: () => {},
    carry: (_el, text) => text,
    noteFit: () => {},
    noteSymbolEffect: () => {},
    loadLiveTime: () => {},
    attach: () => {},
    nativeCreate: () => {},
    listView: () => {},
    rowChanged: () => {},
    syncMedia: () => {},
    syncMarkup: () => {},
    navigates: () => false,
    log: () => {},
    getComputedStyle: () => ({
      fontSize: `${fontSize}px`,
      fontWeight: String(weight),
      objectFit,
      objectPosition,
      direction: 'ltr',
      getPropertyValue: k => (k === '--exact-symbol-scale' ? '1' : ''),
    }),
  };
  vm.createContext(state);
  vm.runInContext(
    `${declarations}
     function create(op) { switch (op.op) { ${createCase} } return views.get(op.id); }`,
    state,
  );
  return {
    create: op => state.create(op),
    refreshSymbols: () => state.refreshSymbols(),
  };
}

const PATH = 'M2 12H22';
const SERVED_MASK = symbolMask(PATH, false, false, '0 0 24 24', 16, 16, 400, false);

test('adopting a served symbol preserves its style and mask without rewriting either', () => {
  const servedStyle = `color:red;--exact-symbol-mask:${SERVED_MASK};`;
  const el = makeElement('img', {
    'data-symbol-source': 'symbol:icon||0 0 24 24|M2 12H22|icons/line.svg',
    'data-symbol-path': PATH,
    'data-symbol-viewbox': '0 0 24 24',
    src: "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='16'/%3E",
    style: servedStyle,
  });
  const h = harness(el);

  h.create({
    op: 'create',
    id: 1,
    tag: 'img',
    css: 'color:red;',
    props: {
      'data-symbol-source': 'symbol:icon||0 0 24 24|M2 12H22|icons/line.svg',
      'data-symbol-path': PATH,
      'data-symbol-viewbox': '0 0 24 24',
    },
    handlers: [],
  });
  expect(el.stats().cssTextWrites).toBe(0);
  expect(el.stats().style).toBe(servedStyle);

  h.refreshSymbols();
  expect(el.stats().propWrites.filter(([k]) => k === '--exact-symbol-mask')).toEqual([]);
  expect(el.style.getPropertyValue('--exact-symbol-mask')).toBe(SERVED_MASK);
  // A second refresh writes no fit or position properties either.
  const afterFirst = el.stats().propWrites.length;
  h.refreshSymbols();
  expect(el.stats().propWrites.length).toBe(afterFirst);
});

test('adoptedStyleMatches accepts empty CSS, data-action touch-action, and fit tails, and rejects mismatches', () => {
  const cases = [
    // Empty authored CSS + served mask.
    { attrs: { 'data-symbol-path': PATH, style: `--exact-symbol-mask:${SERVED_MASK};` }, css: '', wantWrites: 0 },
    // Authored CSS + data-action + served mask + --exact-symbol-fit tail.
    {
      attrs: { 'data-action': '1', 'data-symbol-path': PATH, style: `color:red;touch-action:none;--exact-symbol-mask:${SERVED_MASK};--exact-symbol-fit:16px 12px;` },
      css: 'color:red;',
      wantWrites: 0,
    },
    // Authored CSS + served mask + --exact-tint-fit tail (scale-down).
    {
      attrs: { 'data-symbol-path': PATH, style: `color:red;--exact-symbol-mask:${SERVED_MASK};--exact-tint-fit:min(100%,16px) min(100%,12px);` },
      css: 'color:red;',
      wantWrites: 0,
    },
    // Different authored CSS must replace style and let refreshSymbols rewrite the mask.
    {
      attrs: { 'data-symbol-path': PATH, style: `color:red;--exact-symbol-mask:${SERVED_MASK};` },
      css: 'color:blue;',
      wantWrites: 1,
    },
    // Stale extra declaration before the mask must replace style.
    {
      attrs: { 'data-symbol-path': PATH, style: `color:red;opacity:0.5;--exact-symbol-mask:${SERVED_MASK};` },
      css: 'color:red;',
      wantWrites: 1,
    },
    // Non-symbol element with a stray mask property must still replace style.
    {
      attrs: { style: `color:red;--exact-symbol-mask:${SERVED_MASK};` },
      css: 'color:red;',
      wantWrites: 1,
    },
  ];

  for (const { attrs, css, wantWrites } of cases) {
    const el = makeElement('img', attrs);
    const h = harness(el);
    h.create({ op: 'create', id: 1, tag: 'img', css, props: {}, handlers: [] });
    expect(el.stats().cssTextWrites).toBe(wantWrites);
    if (wantWrites === 1 && attrs['data-symbol-path']) {
      h.refreshSymbols();
      expect(el.stats().propWrites.filter(([k]) => k === '--exact-symbol-mask')).toEqual([['--exact-symbol-mask', SERVED_MASK]]);
    }
  }
});
