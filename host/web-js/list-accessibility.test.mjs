import { test, expect } from 'bun:test';
import { EXE } from '../../scripts/paths.mjs';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { withLook } from '../web/look.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { createDocument } from './dom.js';
import { listItem, unwrapListItem } from '../web/navigation/lists.js';
import { renderedPages } from './rendered-pages.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const engineTest = await engineTests(['chromium', 'webkit']);
const targetDir = root => resolve(root, process.env.CARGO_TARGET_DIR || 'target');
const webJsBin = root => resolve(targetDir(root), `debug/exact-web-js${EXE}`);

test('the render DOM writes list items and unwraps their rows', () => {
  const previous = globalThis.document, doc = createDocument();
  globalThis.document = doc;
  try {
    const link = doc.createElement('a'); link.setAttribute('href', '#item'); link.textContent = 'Item';
    const wrapper = listItem(link); doc.root.append(wrapper);
    expect(wrapper.getAttribute('role')).toBe('listitem');
    expect(doc.rootHTML()).toContain('style="display:contents;"');
    expect(unwrapListItem(wrapper)).toBe(link);
    expect(doc.rootHTML()).toBe('<a href="#item">Item</a>');
  } finally { if (previous === undefined) delete globalThis.document; else globalThis.document = previous; }
});

engineTest.chromium('list role fallbacks agree with Chrome’s native accessibility tree', async () => {
  const previous = globalThis.document, doc = createDocument();
  globalThis.document = doc;
  const cases = [['future LIST group', 'widget LISTITEM note', 'listitem'], ['group list', 'note', 'note'], ['list', 'note listitem', 'listitem'], ['directory list', 'note', 'listitem'], ['doc-chapter list', 'note', 'note'], ['list', 'doc-tip listitem', 'listitem'], ['graphics-document list', 'note', 'note'], ['list', 'graphics-object listitem', 'listitem'], ['comment list', 'note', 'note'], ['list', 'mark listitem', 'listitem'], ['doc-invalid list', 'note', 'listitem']];
  try {
    for (const [i, [ownerRole, rowRole]] of cases.entries()) {
      const owner = doc.createElement('div'), row = doc.createElement('span');
      owner.setAttribute('id', `role-case-${i}`); owner.setAttribute('role', ownerRole); row.setAttribute('role', rowRole); row.textContent = 'Row';
      owner.append(listItem(row, owner)); doc.root.append(owner);
    }
  } finally { if (previous === undefined) delete globalThis.document; else globalThis.document = previous; }
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    await page.setContent(doc.rootHTML());
    const session = await page.context().newCDPSession(page);
    // ariaSnapshot parses DOM roles itself and treats uppercase tokens differently from Chrome.
    const { nodes } = await session.send('Accessibility.getFullAXTree');
    const byId = new Map(nodes.map(n => [n.nodeId, n]));
    const exposed = ids => (ids ?? []).flatMap(id => { const n = byId.get(id); return n.ignored ? exposed(n.childIds) : [n.role.value]; });
    const { root } = await session.send('DOM.getDocument');
    for (const [i, [, , expected]] of cases.entries()) {
      const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector: `#role-case-${i}` });
      const { node } = await session.send('DOM.describeNode', { nodeId });
      const owner = nodes.find(n => n.backendDOMNodeId === node.backendNodeId);
      expect(exposed(owner.childIds), `case ${i}`).toEqual([expected]);
    }
  } finally { await browser.close(); }
}, 60000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`list items keep links, layout and identity on ${engine}`, async () => {
  const root = resolve(import.meta.dir, '../..');
  const target = targetDir(root);
  mkdirSync(target, { recursive: true });
  const dir = mkdtempSync(resolve(target, 'list-items-'));
  const style = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
  let server, browser;
  try {
    const compiled = spawnSync(webJsBin(root), ['js', resolve(import.meta.dir, 'conformance/list-items.contract'), '-o', dir], { encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from '/app.js';app();</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => document.querySelector('[data-testid="row-Orchard"]'));
    await page.evaluate(async () => { await (await import('/rt.js')).pieces(); });
    const items = id => page.locator(`[data-testid="${id}"]`).ariaSnapshot();
    expect(await items('rows')).toMatch(/listitem:[\s\S]*link "Orchard:0"[\s\S]*listitem:[\s\S]*link "Harbor:0"[\s\S]*listitem:[\s\S]*link "Meadow:0"/);
    expect((await items('rows')).match(/listitem/g)).toHaveLength(3);
    expect((await items('virtual')).match(/listitem/g)).toHaveLength(3);
    expect((await items('conditional')).match(/listitem/g)).toHaveLength(3);
    expect((await items('role-list')).match(/listitem/g)).toHaveLength(1);
    expect(await items('role-fallbacks')).not.toContain('listitem');
    expect((await items('earlier-role')).match(/listitem/g)).toHaveLength(1);
    expect((await items('directory-role')).match(/listitem/g)).toHaveLength(1);
    for (const id of ['dpub-owner', 'graphics-owner', 'comment-owner']) expect(await page.locator(`[data-testid="${id}"] > [data-exact-list-item][role="listitem"]`).count()).toBe(0);
    for (const id of ['dpub-row', 'graphics-row', 'mark-row', 'unknown-owner']) expect(await page.locator(`[data-testid="${id}"] > [data-exact-list-item][role="listitem"]`).count()).toBe(1);
    const initial = await page.evaluate(() => {
      const node = id => document.querySelector(`[data-testid="${id}"]`);
      const boxes = id => { const p = node(id).getBoundingClientRect(); return [...node(id).querySelectorAll('a')].map(el => { const b = el.getBoundingClientRect(); return [b.x-p.x,b.y-p.y,b.width,b.height]; }); };
      globalThis.keptListLink = node('row-Orchard');
      return { grid: boxes('grid'), reference: boxes('reference'), inset: getComputedStyle(node('row-Orchard')).paddingLeft, separator: getComputedStyle(node('row-Orchard')).boxShadow, virtualWrapped: !!node('virtual').querySelector('[data-exact-list-item]') };
    });
    expect(initial.grid).toEqual(initial.reference);
    expect(initial.inset).toBe('16px');
    expect(initial.separator).not.toBe('none');
    expect(initial.virtualWrapped).toBe(false);
    expect(await page.evaluate(async () => {
      const { fitText, listItem } = await import('/navigation.js');
      return [false, true].map(wrapped => {
        const host = document.createElement('div'), text = document.createElement('span');
        host.style.width = '320px'; text.textContent = 'Short';
        text.style.cssText = 'display:block;--exact-fit:shrink';
        host.append(wrapped ? listItem(text) : text); document.body.append(host);
        fitText(text); const zoom = text.style.zoom; host.remove(); return zoom;
      });
    })).toEqual(['', '']);
    await page.locator('[data-testid="row-Harbor"]').hover();
    expect(await page.locator('[data-testid="row-Harbor"]').evaluate(el => getComputedStyle(el).backgroundImage)).not.toBe('none');
    await page.mouse.down();
    expect(await page.evaluate(() => ['Orchard', 'Harbor'].map(name => getComputedStyle(document.querySelector(`[data-testid="row-${name}"]`)).boxShadow))).toEqual(['none', 'none']);
    await page.mouse.up();
    await page.locator('[data-testid="row-Orchard"]').click();
    await page.evaluate(() => { keptListLink.focus(); document.querySelector('[data-testid="reverse"]').click(); });
    expect(await page.evaluate(() => ({ same: keptListLink === document.querySelector('[data-testid="row-Orchard"]'), focused: document.activeElement === keptListLink, label: keptListLink.textContent }))).toEqual({ same: true, focused: true, label: 'Orchard:1' });
    const leaving = await page.evaluate(async () => {
      const list = document.querySelector('[data-testid="rows"]');
      document.querySelector('[data-testid="drop"]').click();
      const ghosts = [...list.querySelectorAll('[data-exiting]')];
      const before = { items: list.querySelectorAll('[data-exact-list-item]').length, ghosts: ghosts.length, hidden: ghosts.every(el => el.inert && el.getAttribute('aria-hidden') === 'true') };
      await Promise.all(document.getAnimations().map(a => (a.finish(), a.finished)));
      return { ...before, remaining: list.querySelectorAll('[data-exiting]').length };
    });
    expect(leaving).toEqual({ items: 2, ghosts: 1, hidden: true, remaining: 0 });
    expect((await items('rows')).match(/listitem/g)).toHaveLength(2);
    await page.locator('[data-testid="toggle"]').click();
    expect((await items('conditional')).match(/listitem/g)).toHaveLength(2);
    expect(await items('role-list')).not.toContain('listitem');
    await page.locator('[data-testid="clear"]').click();
    await page.evaluate(async () => { await Promise.all(document.getAnimations().map(a => (a.finish(), a.finished))); });
    expect(await items('rows')).toBe('- list');
    expect(await page.locator('[data-testid="rows"] > [data-exact-list-item]').count()).toBe(0);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

engineTest.chromium('authored aria-posinset and aria-setsize render and unset out-of-range computed values', async () => {
  const root = resolve(import.meta.dir, '../..');
  const target = targetDir(root);
  mkdirSync(target, { recursive: true });
  const dir = mkdtempSync(resolve(target, 'set-position-'));
  const src = resolve(dir, 'app.contract');
  writeFileSync(src, `component Repro
  state place = 5
  state count = 5
  action clearPlace
    place = 0
  action restorePlace
    place = 3
  action setCount(v: number)
    count = v
  view
    column
      column role="listbox" aria-label="Fruits"
        text "Apple" role="option" aria-selected=false aria-posinset=5 aria-setsize=100 testId="apple"
        text "Pear" role="option" aria-setsize=-1 testId="pear"
        text "Plum" role="option" aria-posinset=place aria-setsize=100 testId="plum"
        text "Mango" role="option" aria-posinset=range(count).length aria-setsize=100 testId="mango"
        Child()
      button "Zero" press=clearPlace testId="zero"
      button "Three" press=restorePlace testId="three"
      button "Trap1" press=setCount(65537) testId="trap1"
      button "Trap2" press=setCount(65538) testId="trap2"
      button "ZeroCount" press=setCount(0) testId="zero-count"
      button "ValidCount" press=setCount(4) testId="valid-count"
component Child
  state place = 0
  view
    text "Fig" role="option" aria-posinset=place aria-setsize=100 testId="fig"
`);
  let server, browser;
  try {
    const compiled = spawnSync(webJsBin(root), ['js', src, '-o', dir], { encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<div id="exact-root"></div><script type="module">import app from '/app.js';import { journal } from '/rt.js';globalThis.__journal = journal;app();</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForSelector('[data-testid="apple"]');
    const read = () => page.evaluate(() => ({
      apple: ['aria-posinset', 'aria-setsize'].map(a => document.querySelector('[data-testid="apple"]').getAttribute(a)),
      pear: ['aria-posinset', 'aria-setsize'].map(a => document.querySelector('[data-testid="pear"]').getAttribute(a)),
      plum: ['aria-posinset', 'aria-setsize'].map(a => document.querySelector('[data-testid="plum"]').getAttribute(a)),
      mango: ['aria-posinset', 'aria-setsize'].map(a => document.querySelector('[data-testid="mango"]').getAttribute(a)),
      fig: ['aria-posinset', 'aria-setsize'].map(a => document.querySelector('[data-testid="fig"]').getAttribute(a)),
      journal: [...globalThis.__journal],
    }));
    const first = await read();
    expect(first.apple).toEqual(['5', '100']);
    expect(first.pear).toEqual([null, '-1']);
    expect(first.plum).toEqual(['5', '100']);
    expect(first.mango).toEqual(['5', '100']);
    expect(first.fig).toEqual([null, '100']);
    expect(first.journal.some(l => l.includes('invalid aria-posinset value 0; unset'))).toBe(true);
    await page.locator('[data-testid="zero"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="plum"]').hasAttribute('aria-posinset'));
    const zeroed = await read();
    expect(zeroed.plum).toEqual([null, '100']);
    expect(zeroed.journal.filter(l => l.includes('invalid aria-posinset value 0; unset')).length).toBeGreaterThanOrEqual(2);
    await page.locator('[data-testid="three"]').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="plum"]').getAttribute('aria-posinset') === '3');
    expect((await read()).plum).toEqual(['3', '100']);
    // A continuous trap in a metered binding logs one trap line and never journals `invalid ... null; unset`.
    await page.locator('[data-testid="trap1"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="mango"]').hasAttribute('aria-posinset'));
    const trapped1 = await read();
    expect(trapped1.mango).toEqual([null, '100']);
    expect(trapped1.journal.filter(l => l.includes('accessibilityPosInSet trapped Trap(IterationLimit')).length).toBe(1);
    expect(trapped1.journal.filter(l => l.includes('invalid aria-posinset value null; unset'))).toEqual([]);
    await page.locator('[data-testid="trap2"]').click();
    await page.locator('[data-testid="zero"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="plum"]').hasAttribute('aria-posinset'));
    const trapped2 = await read();
    expect(trapped2.mango).toEqual([null, '100']);
    expect(trapped2.journal.filter(l => l.includes('accessibilityPosInSet trapped Trap(IterationLimit')).length).toBe(1);
    expect(trapped2.journal.filter(l => l.includes('invalid aria-posinset value null; unset'))).toEqual([]);
    await page.locator('[data-testid="zero-count"]').click();
    await page.waitForFunction(() => globalThis.__journal.filter(l => l.includes('invalid aria-posinset value 0; unset')).length >= 4);
    await page.locator('[data-testid="valid-count"]').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="mango"]').getAttribute('aria-posinset') === '4');
    expect((await read()).mango).toEqual(['4', '100']);
    await page.locator('[data-testid="trap1"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="mango"]').hasAttribute('aria-posinset'));
    const trapped3 = await read();
    expect(trapped3.journal.filter(l => l.includes('accessibilityPosInSet trapped Trap(IterationLimit')).length).toBe(2);
    expect(trapped3.journal.filter(l => l.includes('invalid aria-posinset value null; unset'))).toEqual([]);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

engineTest.chromium('set positions on other roles, menu rows and sets in a virtualized row and row numbers render, and out-of-range row numbers unset', async () => {
  const root = resolve(import.meta.dir, '../..');
  const target = targetDir(root);
  mkdirSync(target, { recursive: true });
  const dir = mkdtempSync(resolve(target, 'row-numbers-'));
  const src = resolve(dir, 'app.contract');
  writeFileSync(src, `component Repro
  state count = 100
  state index = 40
  state same = "button"
  state many = true
  state selectRole = "combobox"
  state url = "/paste"
  state linkRole = "link"
  state inputRole = "radio"
  state items = ["a", "b"]
  action bad
    count = -1
    index = 0
  action good
    count = 7
    index = 3
  action toggleNative
    many = not many
    url = url == "" ? "/paste" : ""
    inputRole = inputRole == "radio" ? "option" : "radio"
  view
    column
      list virtualized=true height=120 aria-label="Rows" testId="vlist"
        for item in items key=item
          column testId=\`vrow-\${item}\`
            text item
            row role="tablist" aria-label="Views"
              button "Grid" role="tab" aria-posinset=3 aria-setsize=9 testId=\`vtab-\${item}\`
      row role="tablist" aria-label="Slides"
        button "Slide 2" role="tab" aria-posinset=2 aria-setsize=6 testId="tab"
      ul
        li aria-posinset=5 aria-setsize=12 testId="li"
          text "Item"
      table aria-label="Rows" aria-rowcount=count testId="tbl"
        tr aria-rowindex=index testId="tr"
          td
            text "Cell"
      column role="grid" aria-label="Grid" aria-rowcount=250 testId="grid"
        row role="row" aria-rowindex=12 testId="row"
          text "Cell" role="gridcell"
      column role="menu" aria-label="Edit"
        button "Cut" aria-posinset=1 aria-setsize=4 testId="cut"
        link href="/paste" role="menuitem" aria-posinset=2 aria-setsize=4 testId="paste"
          text "Paste"
        button "Bound" role=same testId="bound"
        link role="button" testId="static-link-btn"
          text "StaticLinkBtn"
        link role=same testId="bound-link-btn"
          text "BoundLinkBtn"
        link href=url role=linkRole testId="bound-link"
          text "MenuLink"
        button "BtnLink" href=url role=linkRole testId="bound-btn-link"
      link role=linkRole href=url testId="plain-link"
        text "PlainLink"
      select multiple=many role=selectRole testId="sel-a"
        option value="a"
          text "A"
      select role=selectRole multiple=many testId="sel-b"
        option value="a"
          text "A"
      input type="radio" role=inputRole aria-label="Choice" testId="bound-input"
      column role=\`menu\` aria-label="Folded"
        button "Copy" aria-posinset=3 aria-setsize=4 testId="copy"
      Menu(r="menu")
      Choice(kind="radio")
      button "Bad" press=bad testId="bad"
      button "Good" press=good testId="good"
      button "ToggleNative" press=toggleNative testId="toggle-native"

component Choice
  props
    kind: string
  view
    input type=kind checked=false aria-label="Pick" aria-posinset=2 aria-setsize=3 testId="radio"

component Menu
  props
    r: enum<"menu", "listbox">
  view
    column role=r aria-label="Typed"
      button "Find" aria-posinset=4 aria-setsize=4 testId="find"
`);
  let server, browser;
  try {
    const compiled = spawnSync(webJsBin(root), ['js', src, '-o', dir], { encoding: 'utf8' });
    expect(compiled.status, compiled.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<div id="exact-root"></div><script type="module">import app from '/app.js';import { journal } from '/rt.js';import '/menu-rows.js';globalThis.__journal = journal;app();globalThis.exact?.menuRows?.();</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForSelector('[data-testid="tbl"]');
    const read = () => page.evaluate(() => {
      const at = (id, names) => names.map(a => document.querySelector(`[data-testid="${id}"]`).getAttribute(a));
      return {
        tab: at('tab', ['aria-posinset', 'aria-setsize']),
        li: at('li', ['aria-posinset', 'aria-setsize']),
        menu: ['cut', 'paste', 'copy', 'find'].flatMap(id => at(id, ['role', 'aria-posinset', 'aria-setsize'])),
        radio: at('radio', ['type', 'aria-posinset', 'aria-setsize']),
        nested: [...at('vtab-a', ['aria-posinset', 'aria-setsize']), ...at('vtab-b', ['aria-posinset', 'aria-setsize'])],
        rows: [...at('tbl', ['aria-rowcount']), ...at('tr', ['aria-rowindex'])],
        grid: [...at('grid', ['aria-rowcount']), ...at('row', ['aria-rowindex'])],
        nativeRoles: {
          selA: at('sel-a', ['multiple', 'role']),
          selB: at('sel-b', ['multiple', 'role']),
          staticLinkBtn: at('static-link-btn', ['role', 'data-exact-menuitem']),
          boundLinkBtn: at('bound-link-btn', ['role', 'data-exact-menuitem']),
          menuLink: at('bound-link', ['href', 'role', 'data-exact-menuitem']),
          menuBtnLink: at('bound-btn-link', ['href', 'role', 'data-exact-menuitem']),
          plainLink: at('plain-link', ['href', 'role']),
          input: at('bound-input', ['type', 'role']),
        },
        journal: [...globalThis.__journal],
      };
    });
    await page.waitForSelector('[data-testid="vtab-b"]');
    // A role bound to the element's live native role is none, so a menu gives
    // its button and linked anchors `menuitem`.
    await page.waitForFunction(() => ['cut', 'copy', 'find', 'bound', 'bound-link', 'bound-btn-link'].every(id => document.querySelector(`[data-testid="${id}"]`).getAttribute('role') === 'menuitem'));
    const first = await read();
    expect(first.tab).toEqual(['2', '6']);
    expect(first.li).toEqual(['5', '12']);
    // A plain button in a menu, whose role is written as a template or given as
    // an enum, is its item, as is a link that says so; each keeps its numbers.
    expect(first.menu).toEqual(['menuitem', '1', '4', 'menuitem', '2', '4', 'menuitem', '3', '4', 'menuitem', '4', '4']);
    expect(first.radio).toEqual(['radio', '2', '3']);
    // A set inside a virtualized row keeps its own numbers; the list numbers the row.
    expect(first.nested).toEqual(['3', '9', '3', '9']);
    expect(first.rows).toEqual(['100', '40']);
    expect(first.grid).toEqual(['250', '12']);
    expect(first.nativeRoles).toEqual({
      selA: ['', 'combobox'],
      selB: ['', 'combobox'],
      staticLinkBtn: ['button', null],
      boundLinkBtn: ['button', null],
      menuLink: ['/paste', 'menuitem', ''],
      menuBtnLink: ['/paste', 'menuitem', ''],
      plainLink: ['/paste', null],
      input: ['radio', null],
    });
    await page.locator('[data-testid="toggle-native"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="sel-a"]').hasAttribute('role'));
    expect((await read()).nativeRoles).toEqual({
      selA: [null, null],
      selB: [null, null],
      staticLinkBtn: ['button', null],
      boundLinkBtn: ['button', null],
      menuLink: [null, 'link', null],
      menuBtnLink: [null, 'link', null],
      plainLink: [null, 'link'],
      input: ['radio', 'option'],
    });
    await page.locator('[data-testid="toggle-native"]').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="bound-link"]').getAttribute('role') === 'menuitem'
      && document.querySelector('[data-testid="sel-a"]').getAttribute('role') === 'combobox');
    expect((await read()).nativeRoles).toEqual({
      selA: ['', 'combobox'],
      selB: ['', 'combobox'],
      staticLinkBtn: ['button', null],
      boundLinkBtn: ['button', null],
      menuLink: ['/paste', 'menuitem', ''],
      menuBtnLink: ['/paste', 'menuitem', ''],
      plainLink: ['/paste', null],
      input: ['radio', null],
    });
    await page.locator('[data-testid="bad"]').click();
    await page.waitForFunction(() => !document.querySelector('[data-testid="tbl"]').hasAttribute('aria-rowcount'));
    const unset = await read();
    expect(unset.rows).toEqual([null, null]);
    expect(unset.journal.some(l => l.includes('invalid aria-rowcount value -1; unset'))).toBe(true);
    expect(unset.journal.some(l => l.includes('invalid aria-rowindex value 0; unset'))).toBe(true);
    await page.locator('[data-testid="good"]').click();
    await page.waitForFunction(() => document.querySelector('[data-testid="tbl"]').getAttribute('aria-rowcount') === '7');
    expect((await read()).rows).toEqual(['7', '3']);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

engineTest.chromium('prerender adoption clears omitted authored positions and row numbers, keeps virtualized positions and an adopted authored menuitem', async () => {
  const src = `routes nav
  home "/" render=build

component Repro
  state mode = "served" persist
  state same = "button"
  state url = "/paste"
  state linkRole = "link"
  state many = true
  state selectRole = "combobox"
  state dynPlace = 5
  state items = ["Alpha", "Beta"]
  action switchBranch
    mode = "restored"
  view
    column
      column role="listbox" aria-label="Fruits"
        if mode == "served"
          text "Apple" role="option" aria-posinset=5 aria-setsize=100 testId="item"
        else
          text "Apple" role="option" aria-setsize=-1 testId="item"
        if mode == "served"
          text "Orange" role="option" aria-posinset=5 aria-setsize=100 testId="cleared"
        else
          text "Orange" role="option" testId="cleared"
        text "Plum" role="option" aria-posinset=dynPlace aria-setsize=100 testId="dyn"
      if mode == "served"
        table aria-label="Rows" aria-rowcount=100 testId="tbl"
          tr aria-rowindex=40 testId="tr"
            td
              text "Cell"
      else
        table aria-label="Rows" testId="tbl"
          tr testId="tr"
            td
              text "Cell"
      if mode == "served"
        column role="menu" aria-label="Edit"
          button "Cut" aria-posinset=1 aria-setsize=4 testId="cut"
          button "Copy" role=same testId="bound"
          link href=url role=linkRole testId="bound-link"
            text "Paste"
      else
        column role="menubar" aria-label="Edit"
          button "Cut" role="menuitem" aria-posinset=1 aria-setsize=4 testId="cut"
          button "Copy" role=same testId="bound"
          link href=url role=linkRole testId="bound-link"
            text "Paste"
      select multiple=many role=selectRole testId="bound-select"
        option value="a"
          text "A"
      list virtualized=true height=120 role="listbox" aria-label="Virtual" testId="vlist"
        for item in items key=item
          text item role="option" testId=\`v-\${item}\`
      button "Switch" press=switchBranch testId="switch"
`;
  await renderedPages(src, async (_, html, dist) => {
    const servedHtml = html('');
    expect(servedHtml).toContain('aria-posinset="5"');
    expect(servedHtml).toContain('data-exact-list-position');
    expect(servedHtml).toMatch(/<button[^>]*role="menuitem"[^>]*data-exact-menuitem/);
    expect(servedHtml).toMatch(/<a[^>]*data-testid="bound-link"[^>]*role="menuitem"[^>]*data-exact-menuitem/);
    expect(servedHtml).toMatch(/<select[^>]*data-testid="bound-select"[^>]*multiple[^>]*role="combobox"/);
    let stripMarkers = false;
    const server = createServer((req, res) => {
      if (stripMarkers && (req.url === '/' || req.url === '/index.html')) {
        res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
        res.end(servedHtml.replace(/<!--(?:a[01]|\/a|e(?:! | [^>]*)?|\/e|r|\/r)?-->/g, ''));
        return;
      }
      serveBuildTree(dist, req, res);
    });
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    const url = `http://127.0.0.1:${server.address().port}/`;
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage();
      await page.addInitScript(() => {
        globalThis.__setAttrWrites = [];
        globalThis.__roleWrites = [];
        const obs = new MutationObserver(records => {
          for (const r of records) {
            const id = r.target.getAttribute?.('data-testid');
            if (r.attributeName === 'role') {
              if (id === 'bound' || id === 'bound-link' || id === 'bound-select') globalThis.__roleWrites.push([id, r.target.getAttribute('role')]);
            } else if (id === 'dyn' || id === 'v-Alpha') globalThis.__setAttrWrites.push([id, r.attributeName]);
          }
        });
        document.addEventListener('DOMContentLoaded', () => {
          const root = document.getElementById('exact-root');
          if (root) obs.observe(root, { subtree: true, attributes: true, attributeFilter: ['aria-posinset', 'aria-setsize', 'role'] });
        });
      });
      await page.goto(url);
      await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')));
      await page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
      const read = () => page.evaluate(() => {
        const pair = id => ['aria-posinset', 'aria-setsize'].map(a => document.querySelector(`[data-testid="${id}"]`)?.getAttribute(a) ?? null);
        return {
          adopted: exact.journal.some(l => l.endsWith('adopted the document')),
          item: pair('item'),
          cleared: pair('cleared'),
          dyn: pair('dyn'),
          vAlpha: pair('v-Alpha'),
          rows: [['tbl', 'aria-rowcount'], ['tr', 'aria-rowindex']].map(([id, a]) => document.querySelector(`[data-testid="${id}"]`)?.getAttribute(a) ?? null),
          cut: ['role', 'aria-posinset'].map(a => document.querySelector('[data-testid="cut"]').getAttribute(a)),
          bound: document.querySelector('[data-testid="bound"]').getAttribute('role'),
          boundLink: document.querySelector('[data-testid="bound-link"]').getAttribute('role'),
          boundSelect: document.querySelector('[data-testid="bound-select"]').getAttribute('role'),
          roleWrites: [...globalThis.__roleWrites],
          writes: [...globalThis.__setAttrWrites],
        };
      });
      const initial = await read();
      expect(initial.adopted).toBe(true);
      expect(initial.item).toEqual(['5', '100']);
      expect(initial.cleared).toEqual(['5', '100']);
      expect(initial.dyn).toEqual(['5', '100']);
      expect(initial.vAlpha).toEqual(['1', '2']);
      expect(initial.rows).toEqual(['100', '40']);
      expect(initial.cut).toEqual(['menuitem', '1']);
      // A role bound to the element's live native role is none, so the menu's
      // projection gives button and link `menuitem`, kept without a write.
      expect(initial.bound).toBe('menuitem');
      expect(initial.boundLink).toBe('menuitem');
      expect(initial.boundSelect).toBe('combobox');
      expect(initial.roleWrites).toEqual([]);
      expect(initial.writes).toEqual([]);
      await page.locator('[data-testid="switch"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="item"]').hasAttribute('aria-posinset'));
      const flipped = await read();
      expect(flipped.item).toEqual([null, '-1']);
      expect(flipped.cleared).toEqual([null, null]);
      expect(flipped.rows).toEqual([null, null]);
      expect(flipped.cut).toEqual(['menuitem', '1']);
      expect(flipped.bound).toBe(null);
      expect(flipped.boundLink).toBe(null);
      expect(flipped.boundSelect).toBe('combobox');
      // Marked pages abandon cross-arm adoption and rebuild cleanly; legacy unmarked pages clear stale attributes in place.
      const checkReloaded = (reloaded, adopted) => {
        expect(reloaded.adopted).toBe(adopted);
        expect(reloaded.item).toEqual([null, '-1']);
        expect(reloaded.cleared).toEqual([null, null]);
        expect(reloaded.dyn).toEqual(['5', '100']);
        expect(reloaded.vAlpha).toEqual(['1', '2']);
        expect(reloaded.rows).toEqual([null, null]);
        // The menubar's button says `menuitem` itself: the served page's mark for
        // the menu's projected role goes, so the menu rows leave it.
        expect(reloaded.cut).toEqual(['menuitem', '1']);
        expect(reloaded.bound).toBe(null);
        expect(reloaded.boundLink).toBe(null);
        expect(reloaded.boundSelect).toBe('combobox');
      };
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.ready === true && globalThis.exactMenuRows);
      await page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
      checkReloaded(await read(), false);

      stripMarkers = true;
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')) && globalThis.exactMenuRows);
      await page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
      const unmarked = await read();
      checkReloaded(unmarked, true);
      expect(unmarked.writes).toEqual([]);
    } finally { await browser.close(); server.close(); }
  }, {}, {}, 'js');
}, 60000);

engineTest.chromium('virtualized duplicate swipeContent buttons, focusable none roles, and dynamic button/select roles agree with Chromium AXTree', async () => {
  const src = `routes nav
  home "/" render=build

component Repro
  state portalTarget = "menu-slot-0"
  state menuRole = "menu"
  state btnRole = "button"
  state many = false
  state radioOff = false
  state keys = [0, 1]
  action noop
    let unused = 0
  action ignoreKey(name: string)
    let unused = name
  action portalHome
    portalTarget = ""
  action portalIn
    portalTarget = "menu-slot-0"
  action toMenubar
    menuRole = "menubar"
  action toMenu
    menuRole = "menu"
  action toTab
    btnRole = "tab"
  action toMenuItem
    btnRole = "menuitem"
  action toButton
    btnRole = "button"
  action toggleMany
    many = not many
  action toggleRadioOff
    radioOff = not radioOff
  view
    column
      button "Moved" id="menu-body" portal=portalTarget press=noop testId="moved-btn"
      list virtualized=true appearance="none" role=menuRole height=96 width="20rem" estimated-item-height=32 testId="vmenu"
        for n in keys key=n
          scroll height=32 swipeContent="menu-body" swipeTrailing=\`act-\${n}\` overflow-x="scroll" overflow-y="hidden"
            row
              button \`Primary \${n}\` id="menu-body" press=noop testId=\`primary-\${n}\`
              row id=\`menu-slot-\${n}\`
            button "Delete" id=\`act-\${n}\` press=noop
      list virtualized=true appearance="none" role="feed" height=96 width="20rem" estimated-item-height=32 testId="vfeed"
        for n in keys key=n
          article role="none" key=ignoreKey height=32 testId=\`feed-key-\${n}\`
            text \`Story \${n}\`
      list virtualized=true appearance="none" role="feed" height=96 width="20rem" estimated-item-height=32 testId="vfeed-plain"
        for n in keys key=n
          article role="none" height=32 testId=\`feed-plain-\${n}\`
            text \`Plain \${n}\`
      list virtualized=true appearance="none" role="radiogroup" height=96 width="20rem" estimated-item-height=32 testId="vrg"
        for n in keys key=n
          input type="radio" role="none" disabled=radioOff height=32 testId=\`rg-\${n}\`
      list virtualized=true appearance="none" role="radiogroup" height=96 width="20rem" estimated-item-height=32 testId="vrg-dis"
        for n in keys key=n
          input type="radio" role="none" disabled=true height=32 testId=\`rg-dis-\${n}\`
      column role=menuRole aria-label="Dynamic"
        button "Dynamic" role=btnRole press=noop testId="dyn-btn"
      select multiple=many role="combobox" aria-label="Picker" testId="dyn-sel"
        option value="a"
          text "A"
      button "PortalHome" press=portalHome testId="portal-home"
      button "PortalIn" press=portalIn testId="portal-in"
      button "Menubar" press=toMenubar testId="to-menubar"
      button "Menu" press=toMenu testId="to-menu"
      button "Tab" press=toTab testId="to-tab"
      button "MenuItem" press=toMenuItem testId="to-menuitem"
      button "Button" press=toButton testId="to-button"
      button "ToggleMany" press=toggleMany testId="toggle-many"
      button "RadioOff" press=toggleRadioOff testId="toggle-radio"
`;
  await renderedPages(src, async (_, html, dist) => {
    const served = html('');
    expect(served).toMatch(/<article[^>]*data-testid="feed-key-0"[^>]*aria-posinset="1"[^>]*aria-setsize="2"/);
    expect(served).not.toMatch(/<article[^>]*data-testid="feed-plain-0"[^>]*aria-posinset=/);
    expect(served).toMatch(/<input[^>]*data-testid="rg-0"[^>]*aria-posinset="1"[^>]*aria-setsize="2"/);
    expect(served).toMatch(/<button[^>]*data-testid="dyn-btn"[^>]*role="menuitem"[^>]*data-exact-menuitem/);

    const server = createServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage();
      await page.goto(`http://127.0.0.1:${server.address().port}/`);
      await page.waitForFunction(() => globalThis.exact?.ready === true && globalThis.exactMenuRows);
      const settle = () => page.evaluate(async () => {
        await exact.lists.pending();
        await exact.lists.settle();
        await new Promise(r => queueMicrotask(() => setTimeout(r)));
      });
      await settle();

      const info = id => page.evaluate(t => {
        const el = document.querySelector(`[data-testid="${t}"]`);
        return [el.getAttribute('role'), el.hasAttribute('data-exact-menuitem'), el.getAttribute('aria-posinset'), el.getAttribute('aria-setsize')];
      }, id);

      // Duplicate swipeContent buttons in virtualized menu: both get menuitem, only primary carries positions.
      expect(await info('primary-0')).toEqual(['menuitem', true, '1', '2']);
      expect(await info('moved-btn')).toEqual(['menuitem', true, null, null]);

      // Focusable role="none" rows get positions; plain or disabled role="none" rows do not.
      expect(await info('feed-key-0')).toEqual(['none', false, '1', '2']);
      expect(await info('feed-plain-0')).toEqual(['none', false, null, null]);
      expect(await info('rg-0')).toEqual(['none', false, '1', '2']);
      expect(await info('rg-dis-0')).toEqual(['none', false, null, null]);

      // Verify Chromium AXTree matches: focusable article & radio keep native roles; moved button is menuitem.
      const cdp = await page.context().newCDPSession(page);
      const axRoleOf = async testId => {
        const { root } = await cdp.send('DOM.getDocument', { depth: 0 });
        const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: root.nodeId, selector: `[data-testid="${testId}"]` });
        const { node } = await cdp.send('DOM.describeNode', { nodeId });
        const { nodes } = await cdp.send('Accessibility.getFullAXTree');
        const ax = nodes.find(n => n.backendDOMNodeId === node.backendNodeId);
        return ax && !ax.ignored ? ax.role?.value : null;
      };
      try {
        expect(await axRoleOf('primary-0')).toBe('menuitem');
        expect(await axRoleOf('moved-btn')).toBe('menuitem');
        expect(await axRoleOf('feed-key-0')).toBe('article');
        expect(await axRoleOf('feed-plain-0')).toBeNull();
        expect(await axRoleOf('rg-0')).toBe('radio');
        expect(await axRoleOf('rg-dis-0')).toBeNull();

        // Moving the portaled button out clears its menuitem role; moving it back restores it.
        await page.locator('[data-testid="portal-home"]').click();
        await settle();
        expect(await info('moved-btn')).toEqual([null, false, null, null]);
        expect(await info('primary-0')).toEqual(['menuitem', true, '1', '2']);
        await page.locator('[data-testid="portal-in"]').click();
        await settle();
        expect(await info('moved-btn')).toEqual(['menuitem', true, null, null]);

        // Disabling the radio clears its position; re-enabling restores it.
        await page.locator('[data-testid="toggle-radio"]').click();
        await settle();
        expect(await info('rg-0')).toEqual(['none', false, null, null]);
        await page.locator('[data-testid="toggle-radio"]').click();
        await settle();
        expect(await info('rg-0')).toEqual(['none', false, '1', '2']);
        expect(await axRoleOf('rg-0')).toBe('radio');

        // Dynamic `button role=btnRole` cycles button (projected) -> tab -> menuitem (authored, survives menubar) -> button.
        expect(await info('dyn-btn')).toEqual(['menuitem', true, null, null]);
        await page.locator('[data-testid="to-tab"]').click();
        await settle();
        expect(await info('dyn-btn')).toEqual(['tab', false, null, null]);
        await page.locator('[data-testid="to-menuitem"]').click();
        await settle();
        expect(await info('dyn-btn')).toEqual(['menuitem', false, null, null]);
        await page.locator('[data-testid="to-menubar"]').click();
        await settle();
        expect(await info('dyn-btn')).toEqual(['menuitem', false, null, null]);
        expect(await info('primary-0')).toEqual([null, false, null, null]);
        expect(await info('moved-btn')).toEqual([null, false, null, null]);
        await page.locator('[data-testid="to-menu"]').click();
        await page.locator('[data-testid="to-button"]').click();
        await settle();
        expect(await info('dyn-btn')).toEqual(['menuitem', true, null, null]);
        await page.locator('[data-testid="to-menubar"]').click();
        await settle();
        expect(await info('dyn-btn')).toEqual([null, false, null, null]);

        // Dynamic `select multiple=many role="combobox"` strips native role when single and writes it when multiple.
        expect(await info('dyn-sel')).toEqual([null, false, null, null]);
        await page.locator('[data-testid="toggle-many"]').click();
        await settle();
        expect(await info('dyn-sel')).toEqual(['combobox', false, null, null]);
        await page.locator('[data-testid="toggle-many"]').click();
        await settle();
        expect(await info('dyn-sel')).toEqual([null, false, null, null]);
      } finally { await cdp.detach(); }
    } finally { await browser.close(); server.close(); }
  }, {}, {}, 'js');
}, 60000);
