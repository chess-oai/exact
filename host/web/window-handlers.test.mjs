import { expect, test } from 'bun:test';
import vm from 'node:vm';
import { declaration, fixture } from './glue-fixture.mjs';
import { scrollDrag, scrollValues } from './navigation/scroll.js';

test.each(['destroy', 'reload', 'editor replacement'])('beforeunload listeners end on %s', async mode => {
  const f = fixture(false);
  const window = new EventTarget();
  const listeners = new Set();
  const heard = [];
  Object.assign(f, {
    AbortController,
    log: message => {
      throw new Error(message);
    },
    addEventListener(type, fn, options) {
      listeners.add(fn);
      options?.signal?.addEventListener('abort', () => listeners.delete(fn), { once: true });
      window.addEventListener(type, fn, options);
    },
    removeEventListener(type, fn) {
      listeners.delete(fn);
      window.removeEventListener(type, fn);
    },
    inputHandlers: { mouse: (el, kind, event, fire) => fire(36, ''), arrive() {} },
    keyEvent: null, prepareContexts() {}, listSelection: null, pendingStore: { flush() {} },
    focusAutofocus() {}, positionContexts() {}, markScrollDocument() {}, refreshSymbols() {}, syncLists() {},
    forgetList() {}, followScroll() {}, sheetLeaves: () => false, dismissalLeaves: () => false, dropSurface() {},
    markupPending: new WeakSet(), composing: new WeakSet(),
  });
  f.pieces.canvas2d = () => {};
  f.arrange.destroy = f.motion.destroy = () => {};
  f.navigation.project = () => {};
  f.collections.restyled = () => {};
  f.wasm.exact_dispatch = id => { heard.push(id); };
  vm.runInContext(['drainDue', 'attach', 'apply', 'syncMarkup'].map(declaration).join('\n'), f);
  const box = () => ({ localName: 'div', dataset: {}, isConnected: true, addEventListener() {}, remove() {} });
  const mount = async id => {
    const el = mode === 'editor replacement' ? Object.assign(new f.HTMLTextAreaElement(), box(), {
      localName: 'textarea', hasAttribute: () => false, getAttribute: name => name === 'markup' ? 'markdown' : null,
    }) : box();
    f.views.set(id, el);
    f.attach(el, id, ['beforeunload']);
    if (mode === 'editor replacement') {
      const installed = new Promise(resolve => {
        f.loadAfterPaint = async () => (el, { replace }) => {
          replace(box());
          resolve();
        };
      });
      f.markupModule = null;
      f.syncMarkup(el);
      await installed;
    }
  };
  const end = id => mode === 'reload' ? f.bootNow(new Uint8Array([1]), null, () => true, null, true)
    : f.apply({ ops: [{ op: 'destroy', id }] });
  f.views.clear();
  for (let id = 1; id <= 40; id++) {
    await mount(id);
    await end(id);
  }
  await mount(41);
  window.dispatchEvent(new Event('beforeunload'));
  expect(heard).toEqual([41]);
  expect(listeners.size).toBe(1);
  await end(41);
  expect(listeners.size).toBe(0);
});

// A pan's handler is retired with its view, at a `destroy` and at a reload, so a contact it holds goes with it.
test.each(['destroy', 'reload'])('a pan retires with its view on %s', async mode => {
  const f = fixture(false);
  const retired = [];
  Object.assign(f, {
    AbortController,
    log: message => {
      throw new Error(message);
    },
    addEventListener() {},
    removeEventListener() {},
    inputHandlers: { pan: (el, id) => Object.assign(() => {}, { retire: () => retired.push(id) }), arrive() {} },
    keyEvent: null, prepareContexts() {}, listSelection: null, pendingStore: { flush() {} },
    focusAutofocus() {}, positionContexts() {}, markScrollDocument() {}, refreshSymbols() {}, syncLists() {},
    forgetList() {}, followScroll() {}, sheetLeaves: () => false, dismissalLeaves: () => false, dropSurface() {},
    markupPending: new WeakSet(), composing: new WeakSet(),
  });
  f.pieces.canvas2d = () => {};
  f.arrange.destroy = f.motion.destroy = () => {};
  f.navigation.project = () => {};
  f.collections.restyled = () => {};
  vm.runInContext(['attach', 'apply'].map(declaration).join('\n'), f);
  const heard = {};
  const el = { localName: 'div', dataset: {}, isConnected: true, addEventListener(type, fn) { heard[type] = fn; }, remove() {} };
  f.views.clear();
  f.views.set(7, el);
  f.attach(el, 7, ['pan']);
  heard.pointerdown({});
  if (mode === 'reload') await f.bootNow(new Uint8Array([1]), null, () => true, null, true);
  else f.apply({ ops: [{ op: 'destroy', id: 7 }] });
  // The destroy's pre-pass and its op both run the view's teardown hooks; retiring twice is retiring.
  expect([...new Set(retired)]).toEqual([7]);
});

test('wasm scroll document forwards window scroll and scrollend only to live non-offpage scrollers and stops on retire', () => {
  const f = fixture(false);
  const windowTarget = new EventTarget();
  const dispatched = [];
  const docAttrs = new Set();
  const scrollingElement = { scrollLeft: 12, scrollTop: 340, scrollWidth: 390, scrollHeight: 4000, clientWidth: 390, clientHeight: 600 };
  const docEl = {
    hasAttribute: name => docAttrs.has(name),
    toggleAttribute: (name, on) => (on ? docAttrs.add(name) : docAttrs.delete(name)),
    scrollLeft: 0, scrollTop: 0, scrollWidth: 0, scrollHeight: 0, clientWidth: 0, clientHeight: 0,
  };
  const doc = { documentElement: docEl, scrollingElement };
  const makeNode = (attrs = {}, parent = null) => {
    const map = new Map(Object.entries(attrs));
    const listeners = {};
    return {
      localName: 'div',
      dataset: {},
      isConnected: true,
      parentElement: parent,
      style: { getPropertyValue: () => '' },
      scrollLeft: 5, scrollTop: 80, scrollWidth: 390, scrollHeight: 1200, clientWidth: 390, clientHeight: 500,
      getAttribute: name => map.get(name) ?? null,
      setAttribute: (name, value) => map.set(name, String(value)),
      removeAttribute: name => map.delete(name),
      hasAttribute: name => map.has(name),
      contains: () => true,
      addEventListener: (type, fn) => { listeners[type] = fn; },
      remove() { this.isConnected = false; },
      listeners,
    };
  };
  Object.assign(f, {
    document: doc,
    pagePath: [],
    docScrollListening: false,
    pageScroller: el =>
      !!el?.isConnected &&
      el.getAttribute?.('data-scrolldocument') === 'true' &&
      !el.hasAttribute?.('data-exact-offpage') &&
      docEl.hasAttribute('data-scrolldocument'),
    scrollPort: el => (f.pageScroller(el) ? scrollingElement : el),
    isDocumentScroll: ev => ev.target === doc || ev.target === windowTarget || ev.target === scrollingElement || ev.target === docEl,
    scrollDrag, scrollValues,
    addEventListener: (type, fn, opts) => windowTarget.addEventListener(type, fn, opts),
    removeEventListener: (type, fn, opts) => windowTarget.removeEventListener(type, fn, opts),
    log: message => { throw new Error(message); },
    writeIn: value => value,
    keyEvent: null, prepareContexts() {}, listSelection: null, pendingStore: { flush() {} },
    focusAutofocus() {}, positionContexts() {}, refreshSymbols() {}, syncLists() {},
    forgetList() {}, followScroll() {}, sheetLeaves: () => false, dismissalLeaves: () => false, dropSurface() {},
    markupPending: new WeakSet(), composing: new WeakSet(),
  });
  f.pieces.canvas2d = () => {};
  f.arrange.destroy = f.motion.destroy = () => {};
  f.navigation.project = () => {};
  f.collections.restyled = () => {};
  f.wasm.exact_dispatch = (id, kind, payload) => { dispatched.push([id, kind, payload]); };
  vm.runInContext(
    ['hiddenScrollDoc', 'docScrolling', 'dispatchDocScroll', 'scrollDocs', 'markScrollDocument', 'attach', 'apply'].map(declaration).join('\n') +
      '\nObject.assign(globalThis, { scrollDocs, markScrollDocument });',
    f,
  );
  f.views.clear();

  const hiddenRoute = { style: { getPropertyValue: p => (p === 'visibility' ? 'hidden' : '') }, parentElement: null, hasAttribute: () => false, setAttribute() {}, removeAttribute() {} };
  const active = makeNode({ 'data-scrolldocument': 'true' });
  const offpage = makeNode({ 'data-scrolldocument': 'true' }, hiddenRoute);
  f.views.set(2, active);
  f.views.set(1, offpage);
  // Register `active` before `offpage` so a live-iteration loop would visit `offpage` after `active` unhides it.
  f.scrollDocs.add(active);
  f.scrollDocs.add(offpage);
  f.attach(active, 2, ['scroll', 'scrollend']);
  f.attach(offpage, 1, ['scroll', 'scrollend']);
  f.markScrollDocument();

  expect(offpage.hasAttribute('data-exact-offpage')).toBe(true);
  expect(active.hasAttribute('data-exact-offpage')).toBe(false);
  expect(docEl.hasAttribute('data-scrolldocument')).toBe(true);

  windowTarget.dispatchEvent(new Event('scroll'));
  windowTarget.dispatchEvent(new Event('scrollend'));
  // Element scroll on active must not double-fire while document owns scrolling.
  active.listeners.scroll({});
  expect(dispatched).toEqual([
    [2, 13, '12,340,390,4000,390,600'],
    [2, 51, 0],
  ]);

  // Dynamic toggle off: falls back to element scroll, ignores document scroll.
  dispatched.length = 0;
  active.setAttribute('data-scrolldocument', 'false');
  f.markScrollDocument();
  expect(docEl.hasAttribute('data-scrolldocument')).toBe(false);
  windowTarget.dispatchEvent(new Event('scroll'));
  active.listeners.scroll({});
  active.listeners.scrollend({});
  expect(dispatched).toEqual([
    [2, 13, '5,80,390,1200,390,500'],
    [2, 51, 0],
  ]);

  // Toggle back on, then verify:
  // 1) Synchronous route switch inside scroll= does not deliver the same event to the newly shown route.
  dispatched.length = 0;
  active.setAttribute('data-scrolldocument', 'true');
  f.markScrollDocument();
  let routeVisibility = 'hidden';
  hiddenRoute.style.getPropertyValue = p => (p === 'visibility' ? routeVisibility : '');
  const baseDispatch = f.wasm.exact_dispatch;
  f.wasm.exact_dispatch = (id, kind, payload) => {
    baseDispatch(id, kind, payload);
    if (id === 2 && kind === 13) {
      routeVisibility = '';
      active.style.getPropertyValue = p => (p === 'visibility' ? 'hidden' : '');
      f.markScrollDocument();
    }
  };
  windowTarget.dispatchEvent(new Event('scroll'));
  windowTarget.dispatchEvent(new Event('scrollend'));
  expect(dispatched).toEqual([[2, 13, '12,340,390,4000,390,600']]);
  f.wasm.exact_dispatch = baseDispatch;

  // 2) Connected-but-retired scroller (kept alive during an exit animation) is marked offpage and excluded from markScrollDocument and scroll dispatch.
  dispatched.length = 0;
  f.sheetLeaves = () => true;
  f.apply({ ops: [{ op: 'destroy', id: 1 }] });
  expect(offpage.isConnected).toBe(true);
  expect(f.retiredViews.has(offpage)).toBe(true);
  expect(offpage.hasAttribute('data-exact-offpage')).toBe(true);
  expect(docEl.hasAttribute('data-scrolldocument')).toBe(false);
  windowTarget.dispatchEvent(new Event('scroll'));
  windowTarget.dispatchEvent(new Event('scrollend'));
  expect(dispatched).toEqual([]);

  // 3) A disconnected element fires no element or document `scrollend` (lifetime parity with rt.js).
  const detached = makeNode({});
  f.views.set(3, detached);
  f.attach(detached, 3, ['scrollend']);
  detached.isConnected = false;
  detached.listeners.scrollend({});
  for (const fn of detached.exactDocScrollEnd ?? []) fn();
  expect(dispatched).toEqual([]);
  f.views.delete(3);
});
