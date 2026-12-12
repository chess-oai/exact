import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// navigation/watch.js in Chromium (#3718): what the passes after each commit or batch read of a host root's tree, kept
// from a MutationObserver's records. The carriers of each attribute asked for are exactly the elements under the root
// that carry it, as Exact writes the name, and the generation moves only when something under the root changed. A
// document's elements with each id asked for are exactly those a query for it lists.
import { test, expect } from 'bun:test';
import { suiteBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';

const check = need('chrome', chromium().unavailable);
const source = readFileSync(new URL('../navigation.js', import.meta.url), 'utf8');

/** A page with the navigation module's `treeWatch` on `window`, and `after()`, a turn of the event loop. */
async function watchPage(browser) {
  const page = await browser.newPage();
  await page.setContent(`<!doctype html><div id="exact-root"></div><script type="module">${source}
    window.treeWatch = treeWatch;
    window.withId = withId;
    window.panelsOf = panelsOf;
    window.after = () => new Promise(done => setTimeout(done));
    window.ready = true;</script>`);
  await page.waitForFunction('window.ready === true');
  return page;
}

check('a watch keeps the carriers under its root as elements arrive, move and leave', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root), keys = () => watch.carrying('navigationKey').map(e => e.id);
      root.innerHTML = '<main id="nav" navigationBack="back" navigationKey="a"><div id="a" navigationKey="a"></div><div id="b" navigationKey="b"></div></main>';
      const out = { first: [keys(), watch.carrying('navigationBack').map(e => e.id)] };
      // Moved within the root it stays; moved out of it, still in the document, it goes.
      const nav = document.getElementById('nav'), a = document.getElementById('a');
      nav.append(a);
      out.moved = keys();
      document.body.append(a);
      out.out = keys();
      a.id = 'c';
      root.append(a);
      document.getElementById('b').removeAttribute('navigationKey');
      out.back = keys();
      // A root that is not in the document yet, then is.
      const detached = document.createElement('div');
      detached.innerHTML = '<div id="d" navigationKey="d"></div>';
      const later = treeWatch(detached);
      out.detached = later.carrying('navigationKey').map(e => e.id);
      document.body.append(detached);
      detached.insertAdjacentHTML('beforeend', '<div id="e" navigationKey="e"></div>');
      await after();
      out.attached = later.carrying('navigationKey').map(e => e.id);
      return out;
    });
    expect(got).toEqual({ first: [['nav', 'a', 'b'], ['nav']], moved: ['nav', 'b', 'a'], out: ['nav', 'b'], back: ['nav', 'c'], detached: ['d'], attached: ['d', 'e'] });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a route popped from a root that is never read again is not kept alive', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root);
      root.innerHTML = '<main navigationBack="back" navigationKey="0"></main>';
      watch.carrying('navigationKey');
      const nav = root.firstElementChild;
      window.popped = [];
      for (let i = 1; i <= 100; i++) {
        const route = document.createElement('div');
        route.setAttribute('navigationKey', String(i));
        nav.append(route);
        await after();
        route.remove();
        popped.push(new WeakRef(route));
      }
      await after();
    });
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('HeapProfiler.collectGarbage');
    expect(await page.evaluate(() => popped.filter(r => r.deref()).length)).toBe(0);
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a write that leaves an attribute or a text as it was does not move the generation', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root);
      root.innerHTML = '<div id="x" data-mark="on" style="color: red">text</div>';
      const x = root.firstElementChild, at = watch.generation(), moved = () => watch.generation() !== at;
      x.setAttribute('data-mark', 'on');
      x.setAttribute('data-alone', ''); x.setAttribute('data-alone', 'given'); x.removeAttribute('data-alone');
      x.style.setProperty('color', 'red');
      x.firstChild.data = 'text';
      const still = moved();
      await after();
      const stillLater = moved();
      x.setAttribute('data-mark', 'off');
      return [still, stillLater, moved()];
    });
    expect(got).toEqual([false, false, true]);
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a form whose controls shadow the DOM\'s properties is read as any element is', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root), keys = () => watch.carrying('navigationKey').map(e => e.id);
      root.innerHTML = '<div id="a" navigationKey="a"></div>';
      const first = keys();
      // Controls named after what the watch reads: a `<form>`'s named controls hide the form's own properties.
      const controls = ['hasAttribute', 'getAttribute', 'querySelectorAll', 'nodeType', 'contains', 'compareDocumentPosition']
        .map(name => `<input name="${name}">`).join('');
      root.insertAdjacentHTML('afterbegin', `<form id="f" navigationKey="f">${controls}<div id="inner" navigationKey="inner"></div></form>`);
      const arrived = keys();
      const form = document.getElementById('f'), at = watch.generation();
      form.style.opacity = '0.5';
      form.setAttribute('navigationKey', 'g');
      const written = [keys(), watch.generation() !== at];
      form.removeAttribute('navigationKey');
      return { first, arrived, written, cleared: keys() };
    });
    expect(got).toEqual({ first: ['a'], arrived: ['f', 'inner', 'a'], written: [['f', 'inner', 'a'], true], cleared: ['inner', 'a'] });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a watch queries only for the attribute asked for, and keeps no root that left', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const selectors = await page.evaluate(async () => {
      const asked = [], all = Element.prototype.querySelectorAll;
      Element.prototype.querySelectorAll = function (selector) { asked.push(selector); return all.call(this, selector); };
      const root = document.getElementById('exact-root'), watch = treeWatch(root);
      root.innerHTML = '<main navigationBack="back" navigationKey="a"><div navigationKey="a"></div></main>';
      watch.carrying('navigationKey');
      root.firstElementChild.append(Object.assign(document.createElement('div'), { innerHTML: '<div navigationKey="b"></div>' }));
      watch.carrying('navigationKey');
      Element.prototype.querySelectorAll = all;
      // Roots read and then removed, each with a change after it was read.
      window.left = [];
      for (let i = 0; i < 100; i++) {
        const gone = document.createElement('div');
        document.body.append(gone);
        treeWatch(gone).carrying('navigationKey');
        gone.setAttribute('data-n', String(i));
        treeWatch(gone).generation();
        gone.remove();
        left.push(new WeakRef(gone));
      }
      document.documentElement.setAttribute('data-after', '');
      await after();
      return asked;
    });
    expect(selectors).toEqual(['[navigationKey]', '[navigationKey]']);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('HeapProfiler.collectGarbage');
    expect(await page.evaluate(() => left.filter(r => r.deref()).length)).toBe(0);
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a generation for attributes moves only when one of them arrives, leaves or is written with another value', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root);
      root.innerHTML = '<div id="x" data-a="1" data-b="1">text</div>';
      const x = root.firstElementChild, at = () => watch.generation('data-a');
      const moves = (change) => { const was = at(); change(); return at() !== was; };
      return {
        text: moves(() => { x.firstChild.data = 'more'; }),
        other: moves(() => x.setAttribute('data-b', '2')),
        same: moves(() => x.setAttribute('data-a', '1')),
        rows: moves(() => x.insertAdjacentHTML('afterend', '<p>row</p>'.repeat(3))),
        written: moves(() => x.setAttribute('data-a', '2')),
        arrived: moves(() => root.insertAdjacentHTML('beforeend', '<p><span data-a="3"></span></p>')),
        left: moves(() => root.lastElementChild.remove()),
        cleared: moves(() => x.removeAttribute('data-a')),
      };
    });
    expect(got).toEqual({ text: false, other: false, same: false, rows: false, written: true, arrived: true, left: true, cleared: true });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a document element that replaces the one observed moves the generation, and its attributes do', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const watch = treeWatch(document.getElementById('exact-root')), was = document.documentElement;
      const moves = (change) => { const at = watch.generation(); change(); return watch.generation() !== at; };
      const fresh = document.createElement('html');
      return {
        replaced: moves(() => document.replaceChild(fresh, was)),
        fresh: moves(() => fresh.setAttribute('lang', 'fr')),
        old: moves(() => was.setAttribute('lang', 'de')),
      };
    });
    expect(got).toEqual({ replaced: true, fresh: true, old: false });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a text replaced reads no carrier, and an element that leaves reads only what it holds', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), watch = treeWatch(root);
      root.innerHTML = '<span id="count">0</span><div id="pair"><p data-testid="a"></p><p data-testid="b"></p></div>' +
        Array.from({ length: 300 }, (_, i) => `<p data-testid="row-${i}">Row</p>`).join('');
      const ids = () => watch.carrying('data-testid').length;
      const first = ids();
      const contains = Node.prototype.contains;
      let reads = 0;
      Node.prototype.contains = function (other) { reads++; return contains.call(this, other); };
      const read = (change) => { reads = 0; change(); watch.generation('data-testid'); return reads; };
      try {
        const out = { first };
        // As the wasm host writes a count: its text node is replaced.
        out.text = read(() => { document.getElementById('count').textContent = '1'; });
        out.left = read(() => document.getElementById('pair').remove());
        // Taken out, then its attribute removed before the records are taken.
        const row = root.querySelector('[data-testid="row-7"]');
        out.cleared = read(() => { row.remove(); row.removeAttribute('data-testid'); });
        out.kept = ids();
        return out;
      } finally { Node.prototype.contains = contains; }
    });
    expect(got).toEqual({ first: 302, text: 0, left: 1, cleared: 2, kept: 299 });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a first read of a document with no document element counts it, and the one that arrives', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(() => {
      const root = document.getElementById('exact-root'), html = document.documentElement;
      document.removeChild(html);
      const watch = treeWatch(root), at = watch.generation();
      document.appendChild(html);
      return [typeof at, watch.generation() !== at];
    });
    expect(got).toEqual(['number', true]);
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a document\'s elements with an id are those a query lists, as they arrive, move, leave and are renamed', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(async () => {
      const root = document.getElementById('exact-root'), all = Document.prototype.querySelectorAll, mismatches = [];
      const tag = el => el.dataset.t ?? el.localName;
      const same = (step) => {
        const kept = withId(document, 'back').map(tag), listed = [...all.call(document, '[id="back"]')].map(tag);
        if (JSON.stringify(kept) !== JSON.stringify(listed)) mismatches.push({ step, kept, listed });
        return kept;
      };
      root.innerHTML = '<section id="back" data-t="route"><p>Row</p></section><main><button id="back" data-t="shared"></button></main>';
      const out = { first: same('first') };
      let queries = 0;
      Document.prototype.querySelectorAll = function (selector) { queries++; return all.call(this, selector); };
      try {
        const route = root.querySelector('section'), shared = root.querySelector('button');
        route.querySelector('p').textContent = 'Typed';
        same('text');
        root.prepend(shared);
        out.moved = same('moved');
        route.id = 'other';
        same('renamed');
        route.id = 'back';
        same('named');
        shared.remove();
        out.left = same('left');
        const later = Object.assign(document.createElement('div'), { innerHTML: '<i id="back" data-t="inner"></i>' });
        document.body.append(later);
        out.arrived = same('arrived');
        later.remove();
        later.firstChild.id = 'gone';
        same('renamed out');
        // A form whose control shadows what the index reads, and an element another window made.
        root.insertAdjacentHTML('beforeend', '<form id="back" data-t="form"><input name="getAttribute"></form>');
        const frame = document.body.appendChild(document.createElement('iframe'));
        const foreign = frame.contentDocument.createElement('aside');
        foreign.id = 'back';
        root.append(foreign);
        out.last = same('foreign');
        frame.remove();
      } finally { Document.prototype.querySelectorAll = all; }
      out.queries = queries;
      // Past the ids it keeps, an id asked again is listed again.
      for (let i = 0; i < 70; i++) withId(document, 'id-' + i);
      out.again = same('again');
      return { ...out, mismatches };
    });
    expect(got).toEqual({
      first: ['route', 'shared'], moved: ['shared', 'route'], left: ['route'], arrived: ['route', 'inner'],
      last: ['route', 'form', 'aside'], queries: 0, again: ['route', 'form', 'aside'], mismatches: [],
    });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('panelsOf honors id shadowing inside routes without re-querying on route text edits', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(() => {
      const root = document.getElementById('exact-root');
      root.innerHTML = `<main id="nav" navigationBack="" navigationKey="first">
        <div role="tablist">
          <button role="tab" aria-controls="p1">One</button>
          <button role="tab" aria-controls="p2">Two</button>
        </div>
        <div role="tabpanel" id="p1"><div navigationKey="second"><p>Row</p></div></div>
        <div role="tabpanel" id="p2"><div navigationKey="first"></div></div>
      </main>`;
      const nav = document.getElementById('nav'), route = nav.querySelector('[navigationKey="second"]');
      const ids = () => panelsOf(nav).map(p => p.id);
      const before = ids();
      const all = Document.prototype.querySelectorAll;
      let queries = 0;
      Document.prototype.querySelectorAll = function (selector) { queries++; return all.call(this, selector); };
      let afterText, shadowed, restored;
      try {
        route.querySelector('p').textContent = 'Typed';
        afterText = ids();
        const shadow = document.createElement('div');
        shadow.id = 'p2';
        route.append(shadow);
        shadowed = ids();
        shadow.remove();
        restored = ids();
      } finally { Document.prototype.querySelectorAll = all; }
      return { before, afterText, shadowed, restored, queries };
    });
    expect(got).toEqual({
      before: ['p1', 'p2'],
      afterText: ['p1', 'p2'],
      shadowed: ['p1'],
      restored: ['p1', 'p2'],
      queries: 0,
    });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('panelsOf does not walk non-route descendants and updates when tablist/tabpanel/exiting/list-item/route boundary changes', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await watchPage(browser);
    const got = await page.evaluate(() => {
      const root = document.getElementById('exact-root');
      // A root with many non-route descendants (chrome + closed dialogs without navigationKey),
      // plus a tablist inside a nested route (must be ignored) and a root-owned tablist.
      const filler = Array.from({ length: 400 }, (_, i) => `<div><span>f${i}</span></div>`).join('');
      root.innerHTML = `<main id="nav" navigationBack="" navigationKey="a">
        <div id="chrome">${filler}</div>
        <dialog id="dlg">${filler}</dialog>
        <div navigationKey="nested-route">
          <div role="tablist"><button role="tab" aria-controls="p1">Nested</button></div>
        </div>
        <div id="root-tabs" role="tablist">
          <div id="tab-wrap" data-exact-list-item=""><button role="tab" aria-controls="p1">One</button></div>
          <button role="tab" aria-controls="p2">Two</button>
        </div>
        <div role="tabpanel" id="p1"><div navigationKey="a"></div></div>
        <div role="tabpanel" id="p2"><div navigationKey="b"></div></div>
      </main>`;
      const nav = document.getElementById('nav');
      const ids = () => panelsOf(nav).map(p => p.id);

      // Install the spy BEFORE the first panelsOf() call because lists.js caches Element.prototype.hasAttribute
      // on first use. Count calls during initial + repeated + text-edit calls.
      const origHas = Element.prototype.hasAttribute;
      let hasCalls = 0;
      Element.prototype.hasAttribute = function (name) {
        hasCalls++;
        return origHas.call(this, name);
      };
      let initial, repeated, afterTextEdit, afterRoleHide, afterRoleRestore, afterExiting, afterExitingClear, afterListItemPrepend, afterListItemRemove;
      try {
        initial = ids();
        repeated = ids();
        document.getElementById('chrome').firstChild.firstChild.textContent = 'edited';
        afterTextEdit = ids();
      } finally {
        Element.prototype.hasAttribute = origHas;
      }

      // Structural mutations still invalidate the cache and update panelsOf accurately.
      const tabs = document.getElementById('root-tabs');
      tabs.setAttribute('role', 'presentation');
      afterRoleHide = ids();
      tabs.setAttribute('role', 'tablist');
      afterRoleRestore = ids();
      const p2 = document.getElementById('p2');
      p2.setAttribute('data-exiting', '');
      afterExiting = ids();
      p2.removeAttribute('data-exiting');
      afterExitingClear = ids();

      // Prepending a plain element (carrying no tracked attribute) inside a data-exact-list-item wrapper
      // changes listRow(c) -> viewChildren(list) and must invalidate tabsCache.
      const tabWrap = document.getElementById('tab-wrap');
      const p2Tab = tabs.querySelector('[aria-controls="p2"]');
      p2Tab.remove();
      const beforePrepend = ids();
      const plain = document.createElement('span');
      tabWrap.prepend(plain);
      afterListItemPrepend = ids();
      plain.remove();
      afterListItemRemove = ids();

      return {
        initial,
        repeated,
        afterTextEdit,
        hasCalls,
        afterRoleHide,
        afterRoleRestore,
        afterExiting,
        afterExitingClear,
        beforePrepend,
        afterListItemPrepend,
        afterListItemRemove,
      };
    });
    expect(got.initial).toEqual(['p1', 'p2']);
    expect(got.repeated).toEqual(['p1', 'p2']);
    expect(got.afterTextEdit).toEqual(['p1', 'p2']);
    // Must not walk the 1,600+ non-route filler nodes (unpatched makes ~9,600+ hasAttribute calls across 3 calls).
    expect(got.hasCalls).toBeLessThan(200);
    expect(got.afterRoleHide).toEqual([]);
    expect(got.afterRoleRestore).toEqual(['p1', 'p2']);
    expect(got.afterExiting).toEqual(['p1']);
    expect(got.afterExitingClear).toEqual(['p1', 'p2']);
    expect(got.beforePrepend).toEqual(['p1']);
    expect(got.afterListItemPrepend).toEqual([]);
    expect(got.afterListItemRemove).toEqual(['p1']);
    await page.close();
  } finally { await browser.close(); }
}, 60000);
