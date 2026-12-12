import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createDocument } from './dom.js';
import { linkUse } from './links.js';
import { renderedPages } from './rendered-pages.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const engineTest = await engineTests(['chromium']);

// LLP 1030.004 D1: a bound `target` reaches the DOM as a literal one does, so the browser opens the window it names.
test('a bound target is written to the link', () => {
  const document = createDocument(), { made, prop } = linkUse();
  const a = document.createElement('a');
  a.setAttribute('href', '/compose');
  made(a, { href: '/compose' });
  prop(a, 'target', 'compose');
  expect(a.getAttribute('target')).toBe('compose');
  expect(a.getAttribute('rel')).toBe(null);
  prop(a, 'target', '_BLANK');
  expect([a.getAttribute('target'), a.getAttribute('rel')]).toEqual(['_BLANK', 'noopener']);
  // A name an author cannot write literally names no window.
  prop(a, 'target', '_inspector');
  expect([a.getAttribute('target'), a.getAttribute('rel')]).toEqual(['_blank', 'noopener']);
  prop(a, 'target', null);
  expect(a.getAttribute('target')).toBe(null);
  // Unset again, a link out of the app opens a new browsing context by default.
  prop(a, 'href', 'https://example.com/');
  expect([a.getAttribute('target'), a.getAttribute('rel')]).toEqual(['_blank', 'external noopener']);
  prop(a, 'target', 'help');
  expect([a.getAttribute('target'), a.getAttribute('rel')]).toEqual(['help', null]);
});

// The cases element_tests.rs runs through element.rs `props_of`: one `target` and `rel` for the same authored props,
// whichever of them a link binds and in whatever order their first values arrive.
const field = f => f === '-' ? null : f === '""' ? '' : f;
const cases = readFileSync(new URL('../web/src/link_cases.tsv', import.meta.url), 'utf8').split('\n')
  .filter(line => line && !line.startsWith('#')).map(line => Array.from({ length: 6 }, (_, i) => field(line.split('\t')[i] ?? '-')));
const orders = names => names.length < 2 ? [names] : names.flatMap(first => orders(names.filter(n => n !== first)).map(rest => [first, ...rest]));
const subsets = ['href', 'target', 'rel'].reduce((all, name) => all.concat(all.map(s => [...s, name])), [[]]);

/** A link with `attrs`, counting the attribute writes that change it. */
function roleless(attrs) {
  const a = createDocument().createElement('a'), writes = [];
  for (const [name, v] of Object.entries(attrs)) a.setAttribute(name, v);
  const { setAttribute, removeAttribute } = a;
  a.setAttribute = (name, v) => { writes.push(name); setAttribute.call(a, name, v); };
  a.removeAttribute = name => { if (a.hasAttribute(name)) writes.push(name); removeAttribute.call(a, name); };
  return { a, writes, shown: () => [a.getAttribute('target'), a.getAttribute('rel')] };
}
const present = attrs => Object.fromEntries(Object.entries(attrs).filter(([, v]) => v != null));

test.each(cases)('href %p target %p rel %p writes target %p rel %p', (href, target, rel, wroteTarget, wroteRel, role) => {
  const { made, prop } = linkUse(), authored = { href, target, rel }, wrote = [wroteTarget, wroteRel];
  const link = attrs => roleless(present({ ...attrs, role }));
  // A link that binds none: the template has what `props_of` wrote.
  const whole = present({ href, target: wroteTarget, rel: wroteRel }), fixed = link(whole);
  made(fixed.a, whole);
  expect([fixed.shown(), fixed.writes]).toEqual([wrote, []]);
  for (const bound of subsets.slice(1)) for (const order of orders(bound)) {
    // The template has the author's own props, less the bound ones (style.rs) and a tab's `rel` (commands.rs).
    const attrs = present(Object.fromEntries(Object.entries(authored).filter(([name]) => !bound.includes(name) && !(role === 'tab' && name === 'rel'))));
    const created = link(attrs);
    made(created.a, attrs);
    for (const name of order) prop(created.a, name, authored[name]);
    expect([order, created.shown()]).toEqual([order, wrote]);
    // Adopted from a page rendered with the same props: nothing is written.
    const served = link(whole), mounts = [];
    made(served.a, attrs, mount => mounts.push(mount));
    for (const name of order) prop(served.a, name, authored[name]);
    for (const mount of mounts) mount();
    expect([order, served.shown(), served.writes]).toEqual([order, wrote, []]);
  }
});

test('an adopted link is written once, when its bound props have their first values', () => {
  const { made, prop } = linkUse(), mounts = [];
  // Rendered with another `href` and `target` than the page now has.
  const { a, writes, shown } = roleless({ href: '/c/42', rel: 'noreferrer' });
  made(a, { rel: 'noreferrer' }, mount => mounts.push(mount));
  prop(a, 'href', 'https://example.com/');
  expect([shown(), writes]).toEqual([[null, 'noreferrer'], ['href']]);
  prop(a, 'target', '_self');
  expect(shown()).toEqual([null, 'noreferrer']);
  mounts[0]();
  expect([shown(), writes]).toEqual([['_self', 'noreferrer'], ['href', 'target']]);
  // From then on each change is written as it arrives.
  prop(a, 'target', null);
  expect(shown()).toEqual(['_blank', 'noreferrer external noopener']);
});

// expo/exact#2782: the `role="link"` an author wrote, which commands.rs `link_role` hands to a bound `href`.
test('an authored link role is written while the link has no href, and no other role is touched', async () => {
  const { made, prop } = linkUse(), { a } = roleless({}), role = () => a.getAttribute('role');
  made(a, {});
  prop(a, 'href', null, 'link');
  expect(role()).toBe('link');
  prop(a, 'href', '/docs', 'link');
  expect(role()).toBe(null);
  // A role the page gave the link is neither written over nor removed.
  a.setAttribute('role', 'menuitem');
  prop(a, 'href', null, 'link');
  await Promise.resolve();
  expect(role()).toBe('menuitem');
  prop(a, 'href', '/docs', 'link');
  expect(role()).toBe('menuitem');
  // A menu takes its role back once the `href` has gone (menu-rows.js `menuItem`), and the link is read again.
  prop(a, 'href', null, 'link');
  a.removeAttribute('role');
  await Promise.resolve();
  expect(role()).toBe('link');
  // Adopted from a page rendered with no `href`: nothing is written.
  const served = roleless({ role: 'link' });
  made(served.a, {}, () => {});
  prop(served.a, 'href', null, 'link');
  expect(served.writes).toEqual([]);
  // A link whose author wrote no role is given none.
  const plain = roleless({});
  made(plain.a, {});
  prop(plain.a, 'href', null);
  expect(plain.a.hasAttribute('role')).toBe(false);
});

// A real build: the compiler's templates, a rendered page, and the runtime adopting it.
engineTest.chromium('a browser adopts rendered links without writing them, and makes a link the same', async () => {
  await renderedPages(`routes nav
  home "/" render=build

component App
  state url = "https://example.com/"
  state home = "/"
  state where = "_self"
  state more = false
  action show
    more = true
  view
    column
      link href=url rel="noopener noreferrer" testId="out"
        text "Out"
      link href=home target="_self" rel="noopener" testId="in"
        text "Home"
      link href="https://example.com/" target=where rel="external" testId="named"
        text "Named"
      link href="https://example.com/a" testId="plain"
        text "Plain"
      link href=home role="tab" rel="search" testId="tab"
        text "Tab"
      link href=(more ? "/docs" : "") role="link" aria-disabled=(not more) testId="off"
        text "Docs"
      button "More" press=show testId="more"
      if more
        link href=url rel="noreferrer" testId="made"
          text "Made"
        link href="https://example.com/b" rel=where testId="made-rel"
          text "Made too"
`, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      // Every write to a link's attributes once the parser has made it.
      await page.addInitScript(() => {
        globalThis.linkWrites = [];
        new MutationObserver(records => {
          for (const r of records) if (r.target.localName === 'a') linkWrites.push(`${r.target.dataset.testid} ${r.attributeName}`);
        }).observe(document, { subtree: true, attributeFilter: ['href', 'rel', 'target', 'role'] });
      });
      const links = () => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('a')].map(a => [a.dataset.testid, [a.getAttribute('target'), a.getAttribute('rel')]])));
      const rendered = { out: ['_blank', 'noopener noreferrer external'], in: ['_self', 'noopener'], named: ['_self', 'external'], plain: ['_blank', 'external noopener'], tab: [null, null], off: [null, null] };
      await page.goto(server.url.href);
      expect(await links()).toEqual(rendered);
      // expo/exact#2782: a link with no `href` reads as the disabled link its author wrote, in the page as served.
      const cdp = await page.context().newCDPSession(page);
      const off = async () => {
        const { root } = await cdp.send('DOM.getDocument', { depth: 0 });
        const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: root.nodeId, selector: '[data-testid="off"]' });
        const [node] = (await cdp.send('Accessibility.getPartialAXTree', { nodeId, fetchRelatives: false })).nodes;
        return [node.role.value, node.name.value, node.properties.find(p => p.name === 'disabled')?.value.value ?? false,
          ...await page.evaluate(() => { const a = document.querySelector('[data-testid="off"]'); return [a.getAttribute('role'), a.getAttribute('href')]; })];
      };
      expect(await off()).toEqual(['link', 'Docs', true, 'link', null]);
      // The press starts the runtime, which adopts the page and then makes the two links. Its action gives the disabled
      // link an `href`, with which the anchor has the role itself: the only writes.
      await page.click('[data-testid="more"]');
      await page.waitForSelector('[data-testid="made-rel"]');
      expect([await links(), await page.evaluate(() => [exact.journal.some(l => l.endsWith('adopted the document')), linkWrites])]).toEqual([
        { ...rendered, made: ['_blank', 'noreferrer external noopener'], 'made-rel': ['_blank', '_self external noopener'] }, [true, ['off href', 'off role']]]);
      expect(await off()).toEqual(['link', 'Docs', false, null, '/docs']);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);

// expo/exact#2782: authored link roles survive refused literals, modal routes and reorder grips;
// unauthored empty/bare links carry no `role="link"`; unusual literal and bound URLs match;
// a menu link starting with no `href` projects `menuitem` once its `href` arrives.
engineTest.chromium('link roles and unusual hrefs match across literal, bound, modal, grip and menu links', async () => {
  await renderedPages(`routes nav
  home "/" render=build

component App
  state url = "/ok"
  state q = "http:?section=home"
  state badV6 = "http://[a]/invalid"
  state menuUrl = ""
  state rows = ["a"]
  action clearUrl
    url = ""
  action refuseUrl
    url = "ftp://example.com/"
  action restoreUrl
    url = "/ok"
  action fillMenu
    menuUrl = "/open"
  action moved(item: string, before: option<string>)
    rows = rows
  view
    column navigationBack="root"
      link testId="bare"
        text "Bare"
      link href="" testId="empty"
        text "Empty"
      link href="ftp://example.com/" role="link" testId="refused-authored"
        text "Refused"
      link href="http:?section=home" testId="lit-q"
        text "LitQ"
      link href=q testId="bound-q"
        text "BoundQ"
      link href="http://[a]/invalid" testId="lit-v6"
        text "LitV6"
      link href=badV6 testId="bound-v6"
        text "BoundV6"
      link href=url role="link" navigationKey="m1" navigationPresentation="modal" testId="modal-authored"
        text "ModalA"
      link href=url navigationKey="m2" navigationPresentation="modal" testId="modal-plain"
        text "ModalP"
      list id="rows" virtualized=true estimated-item-height=40 height=200 reorderGroup="cards" reorderdrop=moved testId="rows"
        for item in rows key=item
          row height=40
            link href=url role="link" reorderFor="rows" testId="grip-authored"
              text "GripA"
            link href=url reorderFor="rows" testId="grip-plain"
              text "GripP"
      column role="menu"
        link href=menuUrl testId="menu-link"
          text "MenuLink"
      button "Clear" press=clearUrl testId="clear"
      button "Refuse" press=refuseUrl testId="refuse"
      button "Restore" press=restoreUrl testId="restore"
      button "Fill" press=fillMenu testId="fill"
`, async (_, _html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      // Activate runtime via a neutral click so host projections (dialog, grip, menu) and bound hrefs run.
      await page.click('[data-testid="restore"]');
      await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')));
      await page.waitForFunction(() => document.querySelector('[data-testid="grip-plain"]')?.getAttribute('role') === 'button');
      const snap = () => page.evaluate(() => {
        const one = tid => {
          const el = document.querySelector(`[data-testid="${tid}"]`);
          return [el.localName, el.getAttribute('href'), el.getAttribute('role'), el.getAttribute('target'), el.getAttribute('rel')];
        };
        return Object.fromEntries(['bare', 'empty', 'refused-authored', 'lit-q', 'bound-q', 'lit-v6', 'bound-v6',
          'modal-authored', 'modal-plain', 'grip-authored', 'grip-plain', 'menu-link'].map(tid => [tid, one(tid)]));
      });
      const initial = await snap();
      expect(initial.bare).toEqual(['button', null, null, null, null]);
      expect(initial.empty).toEqual(['a', null, null, null, null]);
      expect(initial['refused-authored']).toEqual(['a', null, 'link', null, null]);
      // On http://127.0.0.1, literal and bound `http:?section=home` and `http://[a]/invalid` match identically.
      expect(initial['lit-q']).toEqual(initial['bound-q']);
      expect(initial['lit-v6']).toEqual(['a', null, null, null, null]);
      expect(initial['bound-v6']).toEqual(['a', null, null, null, null]);
      // Authored `role="link"` on modal route root and reorder grip is never overwritten; unauthored gets dialog/button.
      expect(initial['modal-authored'][2]).toBe('link');
      expect(initial['modal-plain'][2]).toBe('dialog');
      expect(initial['grip-authored'][2]).toBe('link');
      expect(initial['grip-plain'][2]).toBe('button');
      expect(initial['menu-link']).toEqual(['a', null, null, null, null]);
      // Transitions: empty -> refused -> valid keep roles intact on modal/grip links.
      const press = tid => page.evaluate(id => document.querySelector(`[data-testid="${id}"]`).click(), tid);
      for (const btn of ['clear', 'refuse', 'restore']) {
        await press(btn);
        const s = await snap();
        expect(s['modal-authored'][2], btn).toBe('link');
        expect(s['modal-plain'][2], btn).toBe('dialog');
        expect(s['grip-authored'][2], btn).toBe('link');
        expect(s['grip-plain'][2], btn).toBe('button');
      }
      // Menu link starting empty becomes `menuitem` once its `href` arrives.
      await press('fill');
      await page.waitForFunction(() => document.querySelector('[data-testid="menu-link"]')?.getAttribute('role') === 'menuitem');
      expect((await snap())['menu-link']).toEqual(['a', '/open', 'menuitem', null, null]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120000);
