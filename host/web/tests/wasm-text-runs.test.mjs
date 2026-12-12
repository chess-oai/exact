// Wasm web host valued text holding inline runs (`host/web/wasm/views.js` and `host/web/wasm/agent.js`):
// updating/clearing `text` updates the leading text node while preserving child run elements, and the
// agent reports the element's drawn words consistently with the JS host.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { textOf } from '../../../scripts/agent-test-expect.mjs';
import { glueDeclarations } from './glue-fixture.mjs';

const viewsSource = readFileSync(new URL('../wasm/views.js', import.meta.url), 'utf8');
const agentSource = readFileSync(new URL('../wasm/agent.js', import.meta.url), 'utf8');

test('wasm views.js updates a valued text beside its runs and wasm agent.js reports the drawn words', async () => {
  const applyDecl = glueDeclarations(viewsSource, ['applyProps']);
  const treeDecl = glueDeclarations(agentSource, ['tree', 'nodeDetail']);
  const harnessModule = `
const syncMedia = () => {}, syncMarkup = () => {}, followScroll = () => {}, settleValue = () => {}, writeValue = () => {},
  writeDraggable = () => {}, appFrameSource = () => false, appSource = () => null, localAssetURL = v => v,
  navigates = () => false, frameURL = () => true, navigableURL = () => true, linkHref = v => v, htmlAnchor = () => false,
  writeLinkHref = () => {}, refuseURL = () => {}, dataURL = () => false, commitGuestOrigin = () => {},
  syncViewportFit = () => {}, holdWake = () => {}, holdOrientation = () => {}, documentsGlue = () => Promise.resolve(),
  resolveShortcuts = v => v, editMenu = () => false, inertAncestor = () => false, contextAt = () => {},
  liveById = () => null, openPopover = () => false, DATA_LIMIT = 1024 * 1024,
  scrollDocs = new Set(), pendingScrolls = new Map(), iframeLoading = new Map(), authoredDisabled = new Map(),
  views = new Map(), root = document.getElementById('exact-root'),
  INHERITED_CSS = {}, shownValue = el => el.value, now = () => 0,
  routeFlags = () => () => 0;
let askImpl = () => ({ nodes: [] });
const ask = req => askImpl(req);
const host = {
  inputReady: true,
  viewBox: el => el.getBoundingClientRect(),
  textBaseline: () => 0,
  scrollRange: () => ({ rx: 0, ry: 0 }),
  guestOutline: () => null,
  textflow: null,
};
globalThis.exact = {};
${applyDecl}
${treeDecl}
export { applyProps, tree, nodeDetail, views, host };
export function setAsk(fn) { askImpl = fn; }
`;
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/harness.js') return new Response(harnessModule, { headers: { 'content-type': 'text/javascript' } });
    return new Response('<!doctype html><body><div id="exact-root"></div></body>', { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser('chromium', { timeout: 10000 });
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { applyProps, tree, nodeDetail, views, host, setAsk } = await import('/harness.js');
      const root = document.getElementById('exact-root');

      // 1. Valued text holding visible run, display:none run, nested strong > em, and a leaving run.
      const p = document.createElement('div');
      p.setAttribute('data-exact-text', '');
      applyProps(p, { text: 'x' }, []);
      const run = document.createElement('span');
      run.textContent = 'run';
      const hidden = document.createElement('span');
      hidden.style.display = 'none';
      hidden.textContent = 'hidden';
      const outer = document.createElement('strong');
      applyProps(outer, { text: 'a' }, []);
      const inner = document.createElement('em');
      applyProps(inner, { text: 'b' }, []);
      outer.append(inner);
      const leaving = document.createElement('span');
      leaving.setAttribute('data-exiting', '');
      leaving.textContent = 'gone';
      p.append(run, hidden, outer, leaving);
      root.append(p);

      // 2. Unvalued paragraph with a run.
      const unvalued = document.createElement('div');
      unvalued.setAttribute('data-exact-text', '');
      const unvaluedRun = document.createElement('span');
      unvaluedRun.textContent = 'only';
      unvalued.append(unvaluedRun);
      root.append(unvalued);

      // 3. Markdown paragraph must keep its source text untouched by child elements.
      const md = document.createElement('div');
      md.setAttribute('data-exact-text', '');
      md.setAttribute('markup', 'markdown');
      const mdChild = document.createElement('strong');
      mdChild.textContent = 'bold';
      md.append(mdChild);
      root.append(md);

      // 4. Flowed valued paragraph whose original children are held detached by textflow-glue.
      const flowed = document.createElement('div');
      flowed.setAttribute('data-exact-text', '');
      const frag = document.createElement('span');
      frag.setAttribute('data-flow-fragment', '');
      frag.textContent = 'f-frag';
      flowed.append(frag);
      root.append(flowed);
      const flowedRun = document.createElement('span');
      flowedRun.textContent = 'frun';
      const flowedHidden = document.createElement('span');
      flowedHidden.textContent = 'fhid';
      const flowedOriginals = [document.createTextNode('fx'), flowedRun, flowedHidden];
      const flowedHiddenSet = new Set([flowedHidden]);
      host.textflow = {
        facts: () => null,
        originals: id => (id === 8 ? { nodes: flowedOriginals, hidden: flowedHiddenSet } : null),
        isHidden: el => flowedHiddenSet.has(el),
      };

      views.set(1, p);
      views.set(2, run);
      views.set(3, outer);
      views.set(4, inner);
      views.set(5, unvalued);
      views.set(6, unvaluedRun);
      views.set(7, md);
      views.set(8, flowed);
      views.set(9, flowedRun);

      let pVal = 'x';
      const makeNodes = () => [
        { id: 1, type: 'Text', depth: 0, props: { testId: 'p', text: pVal }, children: [2, 3] },
        { id: 2, parent: 1, type: 'Text', depth: 1, props: { testId: 'run', text: 'run' }, children: [] },
        { id: 3, parent: 1, type: 'Text', depth: 1, props: { testId: 'outer', text: 'a' }, children: [4] },
        { id: 4, parent: 3, type: 'Text', depth: 2, props: { testId: 'inner', text: 'b' }, children: [] },
        { id: 5, type: 'Text', depth: 0, props: { testId: 'unvalued' }, children: [6] },
        { id: 6, parent: 5, type: 'Text', depth: 1, props: { testId: 'unvalued-run', text: 'only' }, children: [] },
        { id: 7, type: 'Text', depth: 0, props: { testId: 'md', text: '**bold**' }, children: [] },
        { id: 8, type: 'Text', depth: 0, props: { testId: 'flowed', text: 'fx' }, children: [9] },
        { id: 9, parent: 8, type: 'Text', depth: 1, props: { testId: 'flowed-run', text: 'frun' }, children: [] },
      ];
      setAsk(req => (req.op === 'node' ? makeNodes().find(n => n.id === req.id) : { nodes: makeNodes() }));

      const initialTree = tree({ op: 'tree' }).nodes;
      const initialDetail = nodeDetail(1).props.text;

      // Update value while child run elements exist: leading text updates in place, child elements stay.
      pVal = 'y';
      applyProps(p, { text: 'y' }, []);
      const afterUpdate = {
        sameChildren: p.children[0] === run && p.children[2] === outer,
        leadingData: p.firstChild?.nodeType === 3 ? p.firstChild.data : null,
        treeText: tree({ op: 'tree' }).nodes.find(n => n.id === 1).props.text,
        detailText: nodeDetail(1).props.text,
      };

      // Update to empty string, then clear: leading text node is removed, child elements stay intact.
      pVal = '';
      applyProps(p, { text: '' }, []);
      const afterEmpty = {
        sameChildren: p.firstChild === run && p.children[2] === outer,
        treeText: tree({ op: 'tree' }).nodes.find(n => n.id === 1).props.text,
      };
      applyProps(p, {}, ['text']);
      const afterClear = { sameChildren: p.firstChild === run && p.children[2] === outer };

      // Set a new value after empty/clear: leading text node is prepended before the first run.
      pVal = 'z';
      applyProps(p, { text: 'z' }, []);
      const afterPrepend = {
        sameChildren: p.firstChild?.nodeType === 3 && p.firstChild.data === 'z' && p.firstChild.nextSibling === run,
        treeText: tree({ op: 'tree' }).nodes.find(n => n.id === 1).props.text,
      };

      // Markdown text writes/clears leave rendered markdown children untouched.
      applyProps(md, { text: 'ignored' }, []);
      applyProps(md, {}, ['text']);
      const mdKept = md.firstChild === mdChild;

      return { initialTree, initialDetail, afterUpdate, afterEmpty, afterClear, afterPrepend, mdKept };
    });

    const by = id => result.initialTree.find(n => n.props?.testId === id);
    expect({
      p: [by('p').props.text, textOf(result.initialTree, by('p'))],
      outer: [by('outer').props.text, textOf(result.initialTree, by('outer'))],
      inner: [by('inner').props.text, textOf(result.initialTree, by('inner'))],
      unvalued: [by('unvalued').props.text, textOf(result.initialTree, by('unvalued'))],
      md: [by('md').props.text, textOf(result.initialTree, by('md'))],
      flowed: [by('flowed').props.text, textOf(result.initialTree, by('flowed'))],
      initialDetail: result.initialDetail,
      afterUpdate: result.afterUpdate,
      afterEmpty: result.afterEmpty,
      afterClear: result.afterClear,
      afterPrepend: result.afterPrepend,
      mdKept: result.mdKept,
    }).toEqual({
      p: ['xrunab', 'xrunab'],
      outer: ['ab', 'ab'],
      inner: ['b', 'b'],
      unvalued: [undefined, 'only'],
      md: ['**bold**', '**bold**'],
      flowed: ['fxfrun', 'fxfrun'],
      initialDetail: 'xrunab',
      afterUpdate: { sameChildren: true, leadingData: 'y', treeText: 'yrunab', detailText: 'yrunab' },
      afterEmpty: { sameChildren: true, treeText: 'runab' },
      afterClear: { sameChildren: true },
      afterPrepend: { sameChildren: true, treeText: 'zrunab' },
      mdKept: true,
    });
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 60_000);
