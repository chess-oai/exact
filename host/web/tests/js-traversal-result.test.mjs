// A Back or Forward's result reaches the history before the commit's tree update, which a view transition may defer
// (LLP 1038 D7): a `go` to the fragment the top already shows changes no value, and its change is published from the
// settled commit, not after the tree. rt.js, router.js and document.js run beside stand-ins for the modules they import;
// the view transition's piece (shared.js) holds each commit's tree update until the test lets it run.
import { afterAll, test, expect } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { stageRuntime } from './stand-ins.mjs';

const dir = mkdtempSync(resolve(tmpdir(), 'exact-js-traversal-'));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
const REAL = ['rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'strings.js', 'request-send.js', 'shape.js', 'held.js', 'font-family.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js', 'elements.js'];
stageRuntime(dir, [...REAL, 'document.js', 'document-scroll.js'], { 'navigation.js': { pageSaid: '() => []' } });
writeFileSync(resolve(dir, 'fragment.js'), 'export const arm = () => {}, scroll = () => {}, cancel = () => {};');
writeFileSync(resolve(dir, 'shared.js'), 'export const commit = tail => { globalThis.heldTails.push(tail); };');
writeFileSync(resolve(dir, 'presence-glue.js'), 'globalThis.exact.presence = () => ({ before() {}, after() {}, snap() {}, exit() {} });');

const turn = () => new Promise(r => setTimeout(r, 0));
const until = async ok => { for (let i = 0; i < 500 && !ok(); i++) await turn(); };

test('a traversal to the fragment shown reaches the history before a view transition runs its tree update', async () => {
  const page = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  globalThis.document = { addEventListener() {}, getElementById: () => null, querySelector: () => null };
  globalThis.requestAnimationFrame = f => setTimeout(f, 0);
  const held = globalThis.heldTails = [], applied = [];
  try {
    const rt = await import(resolve(dir, 'rt.js'));
    const pieces = await import(resolve(dir, 'pieces.js'));
    (await import(resolve(dir, 'document-scroll.js'))).installDocumentScroll();
    await import(resolve(dir, 'fragment.js')); // loaded, so router.js's own import of it answers in a turn
    rt.routes([['home', '/', null, true, false], ['item', '/item/:id', 0, false, false]]);
    const nav = rt.sig(rt.launch('/item/7#moves'), null, 'nav');
    const history = { traversing: null, apply: op => applied.push(op), connect() {}, activate() {}, project() {}, holdLink() { return null; }, personScrolls: 0 };
    rt.router(nav, history);
    // The view transition's piece, as a plan that calls `startViewTransition()` links it
    pieces.useShared();
    pieces.pr();
    await until(() => pieces.Sh);
    expect(!!pieces.Sh).toBe(true);
    const visit = rt.x_top(nav())[0], before = applied.length;
    const follow = rt.act(url => rt.W(nav, rt.x_go(nav(), url)));
    const t = { delivery: 7, from: visit, visit, tab: '', url: '/item/7#moves', beneath: [] };
    history.traversing = { record: t, ua: false };
    rt.withTraversal(t, () => follow('/item/7#moves'));
    history.traversing = null;
    expect(held.length).toBe(1);
    expect(applied.slice(before).map(({ top, url, delivery, scroll }) => ({ top, url, delivery, scroll })))
      .toEqual([{ top: visit, url: '/item/7#moves', delivery: 7, scroll: true }]);
    // The tree update, once it runs, publishes nothing more
    held[0]();
    await turn();
    expect(applied.length).toBe(before + 1);
  } finally {
    globalThis.document = page.document;
    globalThis.requestAnimationFrame = page.requestAnimationFrame;
  }
});

test('x_open answers a matching Back/Forward traversal with a rebinding receipt and redirects otherwise', async () => {
  const page = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  globalThis.document = { addEventListener() {}, getElementById: () => null, querySelector: () => null };
  globalThis.requestAnimationFrame = f => setTimeout(f, 0);
  const held = globalThis.heldTails = [], applied = [];
  try {
    const rt = await import(resolve(dir, 'rt.js'));
    (await import(resolve(dir, 'document-scroll.js'))).installDocumentScroll();
    rt.routes([
      ['sections', '/', null, true, false],
      ['demo', '/demo/:section', 0, false, false],
      ['safe', '/demo/:section/:scenario', 1, false, false],
    ]);
    const nav = rt.sig(rt.launch('/demo/safe-areas/toolbar'), null, 'nav');
    const history = { traversing: null, apply: op => applied.push(op), connect() {}, activate() {}, project() {}, holdLink() { return null; }, personScrolls: 0 };
    rt.router(nav, history);
    const openRoute = rt.act(url => rt.W(nav, rt.x_open(nav(), url)));
    const initial = rt.x_stack(nav()).map(e => e[0]);
    expect(initial).toEqual([0, 1, 2]);
    // Non-traversal open replaces /demo/safe-areas/toolbar with /demo/typography (no traversed receipt).
    openRoute('/demo/typography');
    const typoId = rt.x_top(nav())[0];
    expect(rt.x_stack(nav()).map(e => [e[0], e[2]])).toEqual([[0, '/'], [typoId, '/demo/typography']]);
    expect(applied.at(-1).traversed).toBeUndefined();
    // Back traversal answered by x_open rebuilds the dropped visits and emits a rebinding receipt.
    const back = { delivery: 21, from: typoId, visit: 2, tab: 'sections', url: '/demo/safe-areas/toolbar', beneath: [[0, '/'], [1, '/demo/safe-areas']] };
    history.traversing = { record: back, ua: false };
    rt.withTraversal(back, () => openRoute('/demo/safe-areas/toolbar'));
    history.traversing = null;
    const afterBack = rt.x_stack(nav()).map(e => e[0]);
    expect(applied.at(-1).traversed).toEqual({
      delivery: 21,
      top: afterBack[2],
      rebound: [[1, afterBack[1]], [2, afterBack[2]]],
    });
    // Forward traversal back to /demo/typography rebinds typoId cleanly.
    const forward = { delivery: 22, from: afterBack[2], visit: typoId, tab: 'sections', url: '/demo/typography', beneath: [[0, '/']] };
    history.traversing = { record: forward, ua: false };
    rt.withTraversal(forward, () => openRoute('/demo/typography'));
    history.traversing = null;
    const afterForward = rt.x_top(nav())[0];
    expect(applied.at(-1).traversed).toEqual({
      delivery: 22,
      top: afterForward,
      rebound: [[typoId, afterForward]],
    });
    // Redirecting to a different URL during a traversal emits no traversed receipt.
    const redirect = { delivery: 23, from: afterForward, visit: afterBack[2], tab: 'sections', url: '/demo/safe-areas/toolbar', beneath: [[0, '/'], [afterBack[1], '/demo/safe-areas']] };
    history.traversing = { record: redirect, ua: false };
    rt.withTraversal(redirect, () => openRoute('/demo/hdr'));
    history.traversing = null;
    expect(applied.at(-1).url).toBe('/demo/hdr');
    expect(applied.at(-1).traversed).toBeUndefined();
    for (const tail of held) tail();
  } finally {
    globalThis.document = page.document;
    globalThis.requestAnimationFrame = page.requestAnimationFrame;
  }
});
