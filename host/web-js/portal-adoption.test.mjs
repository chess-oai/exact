// A page with `portal` is served placed by either renderer and adopted in place (LLP 1013.002 D7): each mover where it
// is shown, or in the holder, with its placeholder at its declaration, both naming its instance key. The adopting
// runtime claims each by that key, wherever its destination is declared; what it cannot claim builds the page afresh.
import { beforeAll, expect } from 'bun:test';
import { resolve } from 'node:path';
import { engineTests } from '../../scripts/coverage.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { renderedPages, warmRustRenderer } from './rendered-pages.mjs';

const engineTest = await engineTests(['chromium', 'firefox', 'webkit']);
const chromeTest = engineTest.chromium;
beforeAll(warmRustRenderer, 1_800_000);

// Movers among same-tag siblings in `#dock`, declared before it in a row and after it, one whose destination is
// declared after it (`#later`), parked ones, and one that stays where it is declared. A press inside the docked one
// is `#home`'s, its declaration's, and not `#dock`'s. A parked one's head and page scroller are no page's: its holder
// is outside the root.
const SOURCE = `routes nav
  home "/" render=build activate=idle

component Page
  state rows = ["a", "b"]
  state counted = 0
  state docks = 0
  action count
    counted = counted + 1
  action dock
    docks = docks + 1
  view
    column
      head title="Main Title"
      box id="dock" press=dock
        text "Dock"
        for r in rows key=r
          text r
      column id="home" press=count
        column portal="dock" testId="docked"
          text "Docked" testId="docked-text"
        for r in rows key=r
          box portal="nowhere" testId=\`parked-\${r}\`
            text "parked"
          box portal="dock" testId=\`row-\${r}\`
            text "row"
        for r in rows key=r
          box portal="" testId=\`stays-\${r}\`
            text "stays"
        box portal="later" testId="to-later"
          text "later"
      box id="later"
        text "Later"
      text \`\${counted} \${docks}\` testId="counts"
      box portal="nowhere" testId="parked-head"
        head title="Gone"
        scroll document height=100
          text "Parked scroller"
`;

// The served root and the holder after it: their tags with only the attributes placement writes and names, sorted,
// and their comments.
const skeleton = html => /(<div id="exact-root".*?)\s*<script type="application\/vnd\.exact\.checkpoint"/s.exec(html)[1]
  .replace(/<!--(.*?)-->|<(\/?[\w-]+)([^>]*)>|[^<]+/gs, (all, comment, tag, attrs) => comment !== undefined ? all : tag
    ? `<${tag}${[...(attrs ?? '').matchAll(/\s(id|data-testid|data-exact-portal(?:s|-press)?)(="[^"]*")?/g)].map(m => m[0]).sort().join('')}>` : '');

// Each served element and its place, before the runtime runs; what the takeover adds or takes away in the root.
function watch() {
  document.addEventListener('readystatechange', () => {
    if (document.readyState !== 'interactive') return;
    const root = document.getElementById('exact-root');
    globalThis.__served = [...root.querySelectorAll('*')];
    globalThis.__changes = [];
    new MutationObserver(records => {
      for (const r of records) for (const n of [...r.addedNodes, ...r.removedNodes]) {
        if (n.nodeType === 1) __changes.push(n.dataset.testid ?? n.id ?? n.localName);
      }
    }).observe(root, { subtree: true, childList: true });
  });
}

// Serves the rendered page `html()` returns, and the build's files from `dist`.
const serve = (dist, html) => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: req => {
  const path = new URL(req.url).pathname;
  if (path === '/') return new Response(html(), { headers: { 'content-type': 'text/html' } });
  return new Response(Bun.file(resolve(dist, path.slice(1))));
} });

const placed = () => {
  const at = id => document.querySelector(`[data-testid="${id}"]`);
  const holder = document.querySelector('[data-exact-portals]');
  return {
    dock: [...document.getElementById('dock').children].map(e => e.dataset.testid ?? e.textContent),
    later: [...document.getElementById('later').children].map(e => e.dataset.testid ?? e.textContent),
    held: holder ? [holder.parentElement.id || holder.parentElement.localName, ...[...holder.children].map(e => e.dataset.testid)] : null,
    home: [...document.getElementById('home').childNodes].map(n => n.nodeType === 8 ? n.data : n.dataset.testid),
    stays: ['stays-a', 'stays-b'].map(id => at(id).previousSibling.data),
    marked: document.querySelectorAll('[data-exact-portal]').length,
  };
};

chromeTest('both renderers serve a page with portal placed alike, and it is adopted in place or built afresh', async () => {
  const served = {};
  for (const how of ['js', 'rust']) await renderedPages(SOURCE, async (_, html, dist) => {
    const page0 = html('');
    served[how] = skeleton(page0);
    expect([how, /<title>([^<]*)<\/title>/.exec(page0)?.[1], /<html[^>]*data-scrolldocument/.test(page0)]).toEqual([how, 'Main Title', false]);
    let damage = null;
    const server = serve(dist, () => damage?.(page0) ?? page0);
    const browser = await suiteBrowser();
    let release;
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
      let requested;
      const entry = new Promise(ok => { requested = ok; }), gate = new Promise(ok => { release = ok; });
      await page.route('**/app-*.js', async route => { requested(); await gate; await route.continue(); });
      await page.addInitScript(watch);
      await page.goto(`${server.url.href}?agent=1`, { waitUntil: 'domcontentloaded' });
      await entry;
      await page.getByTestId('docked-text').click();
      release();
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
      await page.waitForFunction(() => document.querySelector('[data-testid="counts"]')?.textContent === '1 0', null, { timeout: 5000 });
      const adopted = await page.evaluate(() => ({
        rebuilt: __served.filter(e => !e.isConnected).map(e => e.dataset.testid ?? e.id ?? e.localName),
        changes: __changes,
        title: document.title,
      }));
      const want = {
        dock: ['Dock', 'a', 'b', 'docked', 'row-a', 'row-b'],
        later: ['Later', 'to-later'],
        held: ['body', 'parked-a', 'parked-b', 'parked-head'],
        home: [expect.stringMatching(/^portal \d+$/), 'e s1:a s1:b', 'r', expect.stringMatching(/^portal \d+ s1:a$/),
          expect.stringMatching(/^portal \d+ s1:a$/), '/r', 'r', expect.stringMatching(/^portal \d+ s1:b$/),
          expect.stringMatching(/^portal \d+ s1:b$/), '/r', '/e', 'e s1:a s1:b', 'r', expect.stringMatching(/^portal \d+ s1:a$/), 'stays-a', '/r',
          'r', expect.stringMatching(/^portal \d+ s1:b$/), 'stays-b', '/r', '/e', expect.stringMatching(/^portal \d+$/)],
        stays: [expect.stringMatching(/^portal \d+ s1:a$/), expect.stringMatching(/^portal \d+ s1:b$/)],
        marked: 0,
      };
      expect([how, adopted, await page.evaluate(placed)]).toEqual([how, { rebuilt: [], changes: [], title: 'Main Title' }, want]);
      await page.close();

      // Damaged, the page is no projection of its plan, and is built afresh: a served placeholder taken out, the keys of
      // two served elements exchanged, so that each stands where the other's placement puts it, an element in the holder
      // that no declaration placed, a second holder, a holder shown, or a served element of the declared tag in another
      // namespace. A checkpoint that does not read builds it afresh too. None leaves a served holder behind.
      const damages = {
        placeholder: [page => page.replace(/<!--portal [^-]*-->/, '')],
        exchanged: [page => page.replace(/data-exact-portal="(\d+) s1:a"(.*?)data-exact-portal="\1 s1:b"/s, 'data-exact-portal="$1 s1:b"$2data-exact-portal="$1 s1:a"')],
        stray: [page => page.replace(/(<div data-exact-portals[^>]*>)/, '$1<div></div>')],
        holders: [page => page.replace(/(<div data-exact-portals[^>]*>)/, '<div data-exact-portals inert style="display:none"></div>$1')],
        shown: [page => page.replace(/<div data-exact-portals[^>]*>/, '<div data-exact-portals>')],
        checkpoint: [page => page.replace(/(<script type="application\/vnd\.exact\.checkpoint"[^>]*>)[^<]*/, '$1{broken')],
        namespace: [page => page, () => document.addEventListener('readystatechange', () => {
          if (document.readyState !== 'interactive') return;
          const served = document.querySelector('[data-testid="docked"]');
          const other = document.createElementNS('http://www.w3.org/1998/Math/MathML', served.localName);
          for (const a of served.attributes) other.setAttribute(a.name, a.value);
          other.append(...served.childNodes);
          served.replaceWith(other);
        })],
        casing: [page => page, () => document.addEventListener('readystatechange', () => {
          if (document.readyState !== 'interactive') return;
          const served = document.querySelector('[data-testid="docked"]');
          const other = document.createElementNS('http://www.w3.org/1999/xhtml', served.localName.toUpperCase());
          for (const a of served.attributes) other.setAttribute(a.name, a.value);
          other.append(...served.childNodes);
          served.replaceWith(other);
        })],
      };
      for (const [name, [change, script]] of Object.entries(damages)) {
        expect([how, name, change(page0) !== page0 || !!script]).toEqual([how, name, true]);
        damage = change;
        const rebuilt = await browser.newPage({ viewport: { width: 390, height: 800 } });
        await rebuilt.addInitScript(watch);
        if (script) await rebuilt.addInitScript(script);
        await rebuilt.goto(`${server.url.href}?agent=1`);
        await rebuilt.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
        const afresh = await rebuilt.evaluate(() => ({ rebuilt: __served.every(e => !e.isConnected), holders: document.querySelectorAll('[data-exact-portals]').length }));
        expect([how, name, afresh, await rebuilt.evaluate(placed)]).toEqual([how, name, { rebuilt: true, holders: 1 },
          { ...want, home: want.home.map(n => (typeof n !== 'string' ? 'portal' : /^(?:e |\/e|r|\/r)/.test(n) ? '' : n)), stays: ['portal', 'portal'] }]);
        await rebuilt.close();
      }
    } finally {
      release?.();
      await browser.close();
      server.stop(true);
    }
  }, {}, {}, how);
  expect(served.rust).toBe(served.js);
}, 300000);

// A root that says `portal=""`; a mover placed in its own declaration parent, after that parent's other children; one
// whose destination's id needs a CSS escape (`1-dock`), shown away from the press its declaration takes; a list's
// children, one of them a row; a parked iframe; and one shown in a destination that takes a press its declaration does
// not. The route waits for the reader's first press, which a press on that last one is not (its iframe would start it
// at once otherwise).
const EDGES = `routes nav
  home "/" render=build activate=interaction

component Page
  state shown = false
  state counted = 0
  action count
    counted = counted + 1
  action show
    shown = true
  view
    column portal="" testId="page"
      box id="1-dock"
        text "Digit dock"
      box id="pressdock" press=count
        text "Press dock"
      if shown
        box id="later"
          text "Later"
      column id="home" press=count
        box portal="home" testId="own"
          text "own"
        text "After" testId="after"
        box portal="1-dock" testId="digit"
          text "digit" testId="digit-text"
        box portal="later" testId="waits"
          iframe testId="frame" width=10 height=10
      list
        text "first"
        box portal="" testId="item"
          text "item"
        for r in ["x", "y"] key=r
          box portal="" testId=\`li-\${r}\`
            text r
      box portal="pressdock" testId="unpressed"
        text "unpressed" testId="unpressed-text"
      button "Show" testId="show" press=show
      text \`\${counted}\` testId="counts"
`;

chromeTest('both renderers serve a page with portal at a root, a list child, an escaped id and a pressed declaration alike, adopted in place', async () => {
  const served = {};
  for (const how of ['js', 'rust']) await renderedPages(EDGES, async (_, html, dist) => {
    const page0 = html('');
    served[how] = skeleton(page0);
    const server = serve(dist, () => page0);
    const browser = await suiteBrowser();
    try {
      // No `?agent=1`: the reader's press on the moved element starts the runtime, as on any page that waits for it.
      const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
      await page.addInitScript(watch);
      await page.goto(server.url.href);
      await page.getByTestId('unpressed-text').click();
      const waiting = await page.evaluate(() => {
        document.querySelector('[data-testid="frame"]').contentWindow.__kept = true;
        return { booted: document.getElementById('exact-root').dataset.bootMs ?? null, started: globalThis.exact?.ready !== undefined };
      });
      await page.getByTestId('digit-text').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="counts"]')?.textContent === '1', null, { timeout: 10000 });
      const place = () => {
        const kids = id => [...document.getElementById(id).childNodes].map(n => n.nodeType === 8 ? n.data.replace(/\d+/, 'K') : n.dataset?.testid ?? n.textContent);
        const holder = document.querySelector('[data-exact-portals]');
        return {
          dock: kids('1-dock'),
          home: kids('home'),
          item: [...document.querySelector('[data-testid="item"]').parentNode.childNodes].map(n => n.nodeType === 8 ? n.data.replace(/\d+/, 'K') : n.dataset.testid),
          row: [...document.querySelector('[data-testid="li-x"]').parentNode.childNodes].map(n => n.nodeType === 8 ? n.data.replace(/\d+/, 'K') : n.dataset.testid),
          unpressed: document.querySelector('[data-testid="unpressed"]').parentNode.id,
          page: document.querySelector('[data-testid="page"]').previousSibling?.data?.replace(/\d+/, 'K') ?? null,
          held: holder && [holder.parentElement.id || holder.parentElement.localName, ...[...holder.children].map(e => e.dataset.testid)],
          frame: document.querySelector('[data-testid="frame"]').contentWindow?.__kept ?? null,
          marked: document.querySelectorAll('[data-exact-portal],[data-exact-portal-press]').length,
        };
      };
      const adopted = await page.evaluate(() => ({
        rebuilt: __served.filter(e => !e.isConnected).map(e => e.dataset.testid ?? e.id ?? e.localName),
        changes: __changes,
      }));
      expect([how, waiting, adopted, await page.evaluate(place)]).toEqual([how, { booted: null, started: false }, { rebuilt: [], changes: [] }, {
        dock: ['Digit dock', 'digit'],
        home: ['portal K', 'after', 'portal K', 'portal K', 'own'],
        item: ['portal K', 'item'],
        row: ['portal K s1:x', 'li-x'],
        unpressed: 'pressdock',
        page: 'portal K',
        held: ['body', 'waits'],
        frame: true,
        marked: 0,
      }]);
      // Shown, its destination takes the parked iframe, still the same; the emptied holder goes.
      await page.getByTestId('show').click();
      await page.waitForFunction(() => document.getElementById('later')?.contains(document.querySelector('[data-testid="waits"]')), null, { timeout: 5000 });
      expect([how, await page.evaluate(place)]).toEqual([how, expect.objectContaining({ held: null, frame: true })]);
      await page.close();
    } finally {
      await browser.close();
      server.stop(true);
    }
  }, {}, {}, how);
  expect(served.rust).toBe(served.js);
}, 300000);

// A virtualized list's row adopts apart from the page (mount.js `adoptRow`), but on a page whose plan says `portal` a row
// that is no projection of its plan builds the whole page afresh: it cannot give back what it claimed, and built alone
// it would show its mover beside the served one. Its served mover has another tag, or the page serves its mover with
// neither marker nor placeholder. A row's root that says `portal` adopts as any row's root does, and the holder keeps a
// virtualized list's parked ones in declaration order, its fixed part's first. Each row has a height: the window takes
// no row of none (list.js `window`), and one whose content all moves away would have none.
chromeTest('a row whose served portal element is no projection of its plan builds the page afresh', async () => {
  for (const how of ['js', 'rust']) await renderedPages(`routes nav
  home "/" render=build

component Page
  state rows = ["a", "b"]
  view
    column
      box id="dock"
      list virtualized=true height=80
        for r in rows key=r
          column height=20
            box portal="dock" testId=\`v-\${r}\`
              text r
      list virtualized=true role="listbox" height=80
        for r in rows key=r
          box role="option" portal="" testId=\`option-\${r}\`
            text r
      list virtualized=true appearance="none" height=80
        column
          box portal="nowhere" testId="fixed-parked"
            text "fixed"
        for r in rows key=r
          column height=20
            box portal="nowhere" testId=\`row-parked-\${r}\`
              text r
`, async (_, html, dist) => {
    const page0 = html('');
    const damages = {
      none: page0,
      tag: page0.replace(/<div([^>]*data-testid="v-a"[^>]*)>(<(\w+)[^>]*>a<\/\3>)<\/div>/, '<section$1>$2</section>'),
      unmarked: page0.replace(/<!--portal [^>]*-->/g, '').replace(/ data-exact-portal="[^"]*"/g, ''),
    };
    let damaged;
    const server = serve(dist, () => damaged);
    const browser = await suiteBrowser();
    try {
      for (const [name, page] of Object.entries(damages)) {
        expect([how, name, page === page0]).toEqual([how, name, name === 'none']);
        damaged = page;
        const tab = await browser.newPage({ viewport: { width: 390, height: 800 } });
        await tab.addInitScript(watch);
        await tab.goto(`${server.url.href}?agent=1`);
        await tab.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
        expect([how, name, await tab.evaluate(() => {
          const holder = document.querySelector('[data-exact-portals]');
          return {
            rebuilt: __served.every(e => !e.isConnected),
            sections: document.querySelectorAll('section').length,
            moved: ['v-a', 'v-b'].map(id => document.querySelectorAll(`#dock > [data-testid="${id}"]`).length),
            held: holder.parentElement === document.body && [...holder.children].map(e => e.dataset.testid),
            served: document.querySelectorAll('[data-exact-list-position]').length,
            abandoned: exact.journal.some(line => line.includes('adoption abandoned')),
          };
        })]).toEqual([how, name, {
          rebuilt: name !== 'none', sections: 0, moved: [1, 1], held: ['fixed-parked', 'row-parked-a', 'row-parked-b'], served: 0,
          abandoned: name !== 'none',
        }]);
        await tab.close();
      }
    } finally {
      await browser.close();
      server.stop(true);
    }
  }, {}, {}, how);
}, 300000);

// The reader's early presses on a page with `portal` go, once the runtime runs, to the control each was queued for, as
// a live press would: one whose label the press before it replaced still hears its own, and one in a moved element
// goes through its declaration, where a disabled box between the two stops it as it stops a live press. A moved
// checkbox's press is its declaration's, once, and the toggle the reader's click made stands.
chromeTest('early presses on a page with portal replay on their controls, a moved one through its declaration', async () => {
  await renderedPages(`routes nav
  home "/" render=build

component Page
  state changed = false
  state seconds = 0
  state hits = 0
  state ticks = 0
  action first
    changed = true
  action second
    seconds = seconds + 1
  action hit
    hits = hits + 1
  action tick
    ticks = ticks + 1
  view
    column
      box id="dock"
      button "First" testId="first" press=first
      row testId="second" press=second
        if changed
          text "Changed" testId="changed"
        else
          text "Label" testId="label"
      column press=hit
        box disabled=true
          box portal="dock" testId="mover"
            text "Mover" testId="mover-text"
      column press=tick
        input type="checkbox" portal="dock" aria-label="Check" testId="check"
      text \`\${seconds} \${hits} \${ticks}\` testId="counts"
`, async (_, html, dist) => {
    const page0 = html('');
    const server = serve(dist, () => page0);
    const browser = await suiteBrowser();
    let release;
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
      let requested;
      const entry = new Promise(ok => { requested = ok; }), gate = new Promise(ok => { release = ok; });
      await page.route('**/app-*.js', async route => { requested(); await gate; await route.continue(); });
      await page.addInitScript(watch);
      await page.goto(`${server.url.href}?agent=1`, { waitUntil: 'domcontentloaded' });
      await entry;
      for (const id of ['first', 'label', 'mover-text', 'check']) await page.getByTestId(id).click();
      release();
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
      expect(await page.evaluate(() => ({
        rebuilt: __served.filter(e => !e.isConnected).map(e => e.dataset.testid ?? e.localName),
        counts: document.querySelector('[data-testid="counts"]').textContent,
        docked: ['mover', 'check'].map(id => document.querySelector(`[data-testid="${id}"]`).parentNode.id),
        checked: document.querySelector('[data-testid="check"]').checked,
      }))).toEqual({ rebuilt: ['label'], counts: '1 0 1', docked: ['dock', 'dock'], checked: true });
    } finally {
      release?.();
      await browser.close();
      server.stop(true);
    }
  });
}, 300000);

// A box declared in a button is the `<span>` its declaration builds, wherever it is shown; neither a box inside a
// button nor a box in a list's section receives moved content (D3, portal.rs), so elements sent there wait in the
// holder; and a virtualized list's fixed children stand after their placeholders. Either renderer's page is adopted in
// place, and the reader's focus, put on a field before the runtime runs, stays there. (The Bun render alone wraps a
// virtualized list's fixed children in item wrappers, which adoption takes or not, so the two pages' skeletons differ
// there.)
const SHAPES = `routes nav
  home "/" render=build

component Page
  state target = "cell"
  state buttonTarget = "inner"
  state presses = 0
  action press
    presses = presses + 1
  view
    column
      input id="name" aria-label="Name" value=""
      box id="dock"
      button press=press testId="button"
        column
          box id="inner"
          box portal="dock" testId="spanned"
            text "Spanned"
      box portal=buttonTarget testId="buttoned"
        text "Buttoned"
      list
        section
          box id="cell"
            text "Cell"
      box portal=target testId="celled"
        text "Celled"
      list virtualized=true appearance="none" height=80
        box portal="" testId="lead"
          text "Lead"
        for r in ["a", "b"] key=r
          text r
        box portal="" testId="trail"
          text "Trail"
`;

chromeTest('either renderer serves a moved box from a button, a box inside a button, a section cell and a virtualized list fixed child as placed', async () => {
  for (const how of ['js', 'rust']) await renderedPages(SHAPES, async (_, html, dist) => {
    const page0 = html('');
    const server = serve(dist, () => page0);
    const browser = await suiteBrowser();
    let release;
    try {
      const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
      let requested;
      const entry = new Promise(ok => { requested = ok; }), gate = new Promise(ok => { release = ok; });
      await page.route('**/app-*.js', async route => { requested(); await gate; await route.continue(); });
      await page.addInitScript(watch);
      await page.goto(`${server.url.href}?agent=1`, { waitUntil: 'domcontentloaded' });
      await entry;
      await page.focus('#name');
      release();
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
      expect([how, await page.evaluate(() => {
        const at = id => document.querySelector(`[data-testid="${id}"]`);
        return {
          rebuilt: __served.filter(e => !e.isConnected).map(e => e.dataset.testid ?? e.id ?? e.localName),
          focused: document.activeElement?.id ?? null,
          spanned: [at('spanned').localName, at('spanned').parentElement.id],
          buttoned: at('buttoned').parentElement.hasAttribute('data-exact-portals'),
          celled: at('celled').parentElement.hasAttribute('data-exact-portals'),
          fixed: ['lead', 'trail'].map(id => at(id).previousSibling.data?.replace(/\d+/, 'K')),
        };
      })]).toEqual([how, { rebuilt: [], focused: 'name', spanned: ['span', 'dock'], buttoned: true, celled: true, fixed: ['portal K', 'portal K'] }]);
    } finally {
      release?.();
      await browser.close();
      server.stop(true);
    }
  }, {}, {}, how);
}, 300000);

// Any page whose plan says `portal` adopts every row with the page, past the boot's budget too, and not in a later
// slice: both a row holding a mover declaration (where an unmarked page builds afresh whole) and a row holding only a
// portal destination even when zero movers are served initially (`Portals.index` returns false, LLP 1013.002 D7).
// The CPU is slowed so that the rows outlast the budget.
chromeTest('every row on a portal page adopts with the page, declarations and destinations alike', async () => {
  const rows = Array.from({ length: 1000 }, (_, i) => `"r${i}"`).join(', ');
  await renderedPages(`routes nav
  home "/" render=build

component Page
  state rows = [${rows}]
  state open = false
  state hits = 0
  action reveal
    open = true
  action hit
    hits = hits + 1
  view
    column
      box id="dock"
      button "Reveal" testId="reveal" press=reveal
      if open
        column press=hit
          box portal="late-dock" testId="to-late"
            text "Late" testId="to-late-text"
      text \`\${hits}\` testId="hits"
      for d in rows key=d
        column
          text d
          if d == "r999"
            box id="late-dock"
      for r in rows key=r
        column
          text r
          if r == "r999"
            box portal="dock" testId="mover"
              text "Moved"
`, async (_, html, dist) => {
    const page0 = html('');
    const unmarked = page0.replace(/<!--portal [^>]*-->/g, '').replace(/ data-exact-portal(?:-press)?(?:="[^"]*")?/g, '');
    expect(unmarked).not.toBe(page0);
    let served = page0;
    const server = serve(dist, () => served);
    const browser = await suiteBrowser();
    let release;
    try {
      // Valid served page: `for d` declares no `portal` of its own, only destination `#late-dock` in row r999.
      const adopted = await browser.newPage({ viewport: { width: 390, height: 800 } });
      await (await adopted.context().newCDPSession(adopted)).send('Emulation.setCPUThrottlingRate', { rate: 4 });
      let requested;
      const entry = new Promise(ok => { requested = ok; }), gate = new Promise(ok => { release = ok; });
      await adopted.route('**/app-*.js', async route => { requested(); await gate; await route.continue(); });
      await adopted.addInitScript(watch);
      await adopted.goto(`${server.url.href}?agent=1`, { waitUntil: 'domcontentloaded' });
      await entry;
      await adopted.getByTestId('reveal').click();
      release();
      await adopted.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 30000 });
      await adopted.waitForFunction(() => document.getElementById('late-dock')?.contains(document.querySelector('[data-testid="to-late"]')), null, { timeout: 10000 });
      await adopted.getByTestId('to-late-text').click();
      await adopted.waitForFunction(() => document.querySelector('[data-testid="hits"]')?.textContent === '1', null, { timeout: 10000 });
      expect(await adopted.evaluate(() => ({
        rebuilt: __served.filter(e => !e.isConnected).length,
        inLateDock: document.getElementById('late-dock')?.contains(document.querySelector('[data-testid="to-late"]')) ?? false,
        abandoned: exact.journal.some(line => line.includes('adoption abandoned')),
        row: exact.journal.some(line => line.includes('a row built afresh')),
      }))).toEqual({ rebuilt: 0, inLateDock: true, abandoned: false, row: false });
      await adopted.close();

      // Unmarked served page: `Portals.index` finds zero markers yet `sync` on portal/id lists keeps adoption synchronous and abandons whole, never per-row.
      served = unmarked;
      const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
      await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: 4 });
      await page.addInitScript(watch);
      await page.goto(`${server.url.href}?agent=1`);
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 30000 });
      expect(await page.evaluate(() => ({
        movers: document.querySelectorAll('[data-testid="mover"]').length,
        abandoned: exact.journal.some(line => line.includes('adoption abandoned')),
        row: exact.journal.some(line => line.includes('a row built afresh')),
      }))).toEqual({ movers: 1, abandoned: true, row: false });
      await page.close();
    } finally {
      release?.();
      await browser.close();
      server.stop(true);
    }
  });
}, 300000);

for (const engine of ['firefox', 'webkit']) {
  engineTest[engine](`${engine} adopts served portal placement in place, replays early presses and rebuilds on mismatch`, async () => {
    await renderedPages(SOURCE, async (_, html, dist) => {
      const page0 = html('');
      let damage = null;
      const server = serve(dist, () => damage?.(page0) ?? page0);
      const browser = await suiteBrowser(engine);
      let release;
      try {
        const page = await browser.newPage({ viewport: { width: 390, height: 800 } });
        let requested;
        const entry = new Promise(ok => { requested = ok; }), gate = new Promise(ok => { release = ok; });
        await page.route('**/app-*.js', async route => { requested(); await gate; await route.continue(); });
        await page.addInitScript(watch);
        await page.goto(`${server.url.href}?agent=1`, { waitUntil: 'domcontentloaded' });
        await entry;
        await page.getByTestId('docked-text').click();
        release();
        await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
        await page.waitForFunction(() => document.querySelector('[data-testid="counts"]')?.textContent === '1 0', null, { timeout: 5000 });
        const adopted = await page.evaluate(() => ({
          rebuilt: __served.filter(e => !e.isConnected).map(e => e.dataset.testid ?? e.id ?? e.localName),
          changes: __changes,
          title: document.title,
        }));
        const want = {
          dock: ['Dock', 'a', 'b', 'docked', 'row-a', 'row-b'],
          later: ['Later', 'to-later'],
          held: ['body', 'parked-a', 'parked-b', 'parked-head'],
          home: [expect.stringMatching(/^portal \d+$/), 'e s1:a s1:b', 'r', expect.stringMatching(/^portal \d+ s1:a$/),
            expect.stringMatching(/^portal \d+ s1:a$/), '/r', 'r', expect.stringMatching(/^portal \d+ s1:b$/),
            expect.stringMatching(/^portal \d+ s1:b$/), '/r', '/e', 'e s1:a s1:b', 'r', expect.stringMatching(/^portal \d+ s1:a$/), 'stays-a', '/r',
            'r', expect.stringMatching(/^portal \d+ s1:b$/), 'stays-b', '/r', '/e', expect.stringMatching(/^portal \d+$/)],
          stays: [expect.stringMatching(/^portal \d+ s1:a$/), expect.stringMatching(/^portal \d+ s1:b$/)],
          marked: 0,
        };
        expect([engine, adopted, await page.evaluate(placed)]).toEqual([engine, { rebuilt: [], changes: [], title: 'Main Title' }, want]);
        await page.close();

        // Missing placeholder triggers full rebuild with a single fresh holder.
        damage = p => p.replace(/<!--portal [^-]*-->/, '');
        const rebuilt = await browser.newPage({ viewport: { width: 390, height: 800 } });
        await rebuilt.addInitScript(watch);
        await rebuilt.goto(`${server.url.href}?agent=1`);
        await rebuilt.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10000 });
        const afresh = await rebuilt.evaluate(() => ({ rebuilt: __served.every(e => !e.isConnected), holders: document.querySelectorAll('[data-exact-portals]').length }));
        expect([engine, afresh, await rebuilt.evaluate(placed)]).toEqual([engine, { rebuilt: true, holders: 1 },
          { ...want, home: want.home.map(n => (typeof n !== 'string' ? 'portal' : /^(?:e |\/e|r|\/r)/.test(n) ? '' : n)), stays: ['portal', 'portal'] }]);
        await rebuilt.close();
      } finally {
        release?.();
        await browser.close();
        server.stop(true);
      }
    });
  }, 300000);
}
