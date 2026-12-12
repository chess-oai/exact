// The JS target's decision to scroll to a fragment (host/web-js/router.js; LLP 1153 D5): a navigation counts only when a
// commit that lands assigns its very value to the router, and the scroll waits for every owned request in flight, a
// mutation's too, as the runner's `fragment_command` waits on `has_pending`. rt.js, router.js and document.js run beside stand-ins for the
// modules they import, and a fragment.js that records what it is asked.
import { afterAll, test, expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { stageRuntime } from './stand-ins.mjs';

const dir = mkdtempSync(resolve(tmpdir(), 'exact-js-fragment-'));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
const REAL = ['rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'strings.js', 'request-send.js', 'shape.js', 'held.js', 'font-family.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js', 'elements.js'];
stageRuntime(dir, [...REAL, 'document.js', 'document-scroll.js'], { 'navigation.js': { pageSaid: '() => []' } });
writeFileSync(resolve(dir, 'fragment.js'), `const asked = globalThis.fragmentAsked;
export const arm = (root, op) => asked.push(['arm', op.fragment, op.activation]);
export const scroll = (root, visit, fragment, log, activation) => asked.push(['scroll', fragment, activation]);
export const cancel = () => asked.push(['cancel']);`);

const turn = () => new Promise(r => setTimeout(r, 0));
const until = async ok => { for (let i = 0; i < 500 && !ok(); i++) await turn(); };

test('a fragment scrolls for a navigation a landed commit assigns the router, once its requests are answered', async () => {
  const page = globalThis.document;
  globalThis.document = { addEventListener() {}, getElementById: () => null, querySelector: () => null };
  const asked = globalThis.fragmentAsked = [], applied = [];
  try {
    const rt = await import(resolve(dir, 'rt.js'));
    const { installDocumentScroll } = await import(resolve(dir, 'document-scroll.js'));
    installDocumentScroll();
    await import(resolve(dir, 'fragment.js')); // loaded, so router.js's own import of it answers in a turn
    rt.routes([['home', '/', null, true, false], ['item', '/item/:id', 0, false, false]]);
    const nav = rt.sig(rt.launch('/item/7#moves'), null, 'nav');
    rt.router(nav, { apply: op => applied.push(op), connect() {}, activate() {}, project() {}, holdLink() { return null; }, personScrolls: 0 });
    await until(() => asked.length >= 2);
    expect(asked).toEqual([['arm', 'moves', 1], ['scroll', 'moves', 1]]); // the launch's
    const moves = () => rt.x_go(nav(), '/item/7#moves');

    // A navigation to the fragment shown, in a commit that is then refused, or computed and not assigned: nothing.
    expect(rt.commit(() => { rt.W(nav, moves()); throw new rt.Refusal('the save failed'); }, 'save')).toBe(false);
    rt.commit(() => { moves(); }, 'peek');
    await turn();
    expect([asked.length, applied.length]).toEqual([2, 1]);

    // Assigned, it is a change of its own to the history, and scrolls once the mutation it sent is answered.
    let answer;
    rt.data.answer = source => source === 'save' ? { promise: new Promise(r => { answer = r; }) } : null;
    const save = rt.mut('save', rt.sig(null, null, 'saved'), [], null);
    rt.commit(() => { rt.W(nav, moves()); rt.M(save, 'save', []); }, 'save');
    await turn();
    expect(applied.at(-1)).toMatchObject({ fragment: 'moves', scroll: true });
    expect(asked.slice(2)).toEqual([['arm', 'moves', 2]]);
    answer('ok');
    await until(() => asked.length >= 4);
    expect(asked.slice(2)).toEqual([['arm', 'moves', 2], ['scroll', 'moves', 2]]);

    // The app's own scrollIntoView ends a fragment's scroll held or yet to come.
    (globalThis.exact ??= {}).fragment = { cancel: (pending = true) => asked.push(['cancel', pending]) };
    rt.Hosts.scrollIntoView('row-1');
    expect(asked.at(-1)).toEqual(['cancel', true]);
    rt.Hosts.scrollBy('port', 0, 20);
    expect(asked.at(-1)).toEqual(['cancel', false]);

    // A scrollBy while data is pending leaves its activation armed.
    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.M(save, 'save', []); });
    await turn();
    rt.Hosts.scrollBy('port', 0, 20);
    expect(asked).toEqual([['arm', 'moves', 3], ['cancel', false]]);
    answer('ok');
    await until(() => asked.length >= 3);
    expect(asked.at(-1)).toEqual(['scroll', 'moves', 3]);

    // Replacing a resource's ordinary promise must not leave the old ticket holding the fragment.
    const choice = rt.sig(0), replies = [];
    rt.data.answer = (source, args) => source === 'detail' && args[0] === 1 ? { v: 'ready' }
      : { promise: new Promise(resolve => replies.push(resolve)) };
    let detail, region;
    rt.commit(() => {
      region = rt.scope(() => {
        detail = rt.res('detail', 'detail', () => [choice()], undefined, undefined, null, 'loading');
        rt.effect(() => detail());
      });
    });
    expect(detail.p()).toBe(true);
    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.W(choice, 1); });
    await turn();
    expect(detail()).toBe('ready');
    expect(asked).toEqual([['arm', 'moves', 4], ['scroll', 'moves', 4]]);

    // Leaving the resource's region retires its ticket even though the promise is still out.
    rt.commit(() => rt.W(choice, 2));
    expect(detail.p()).toBe(true);
    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.end(region); });
    await turn();
    expect(asked).toEqual([['arm', 'moves', 5], ['scroll', 'moves', 5]]);

    // A newest-winning mutation's old promise is obsolete; its replacement still holds the scroll.
    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.M(save, 'save', []); });
    rt.commit(() => rt.M(save, 'save', []));
    await turn();
    expect(asked).toEqual([['arm', 'moves', 6]]);
    replies.at(-1)('saved');
    await turn();
    expect(asked).toEqual([['arm', 'moves', 6], ['scroll', 'moves', 6]]);
    // Late obsolete replies neither scroll again nor replace the current value.
    for (const reply of replies) reply('obsolete');
    await turn();
    expect(detail()).toBe('ready');
    expect(asked).toHaveLength(2);

    // Every parallel send remains owned until it finishes, including one older than the latest send.
    const parallel = rt.mut('parallel', rt.sig(null), [], null, 2);
    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.M(parallel, 'save', []); rt.M(parallel, 'save', []); });
    await turn();
    expect(asked).toEqual([['arm', 'moves', 7]]);
    replies.at(-1)('newer');
    await turn();
    expect(asked).toHaveLength(1);
    replies.at(-2)('older');
    await turn();
    expect(asked).toEqual([['arm', 'moves', 7], ['scroll', 'moves', 7]]);

    asked.length = 0;
    rt.commit(() => { rt.W(nav, moves()); rt.M(save, 'save', []); });
    await turn();
    rt.commit(() => rt.W(nav, rt.x_go(nav(), '/')));
    await turn();
    expect(applied.at(-1).scroll).toBe(false);
    expect(asked).toEqual([['arm', 'moves', 8], ['cancel']]);
    replies.at(-1)('saved');
    await turn();
    expect(asked).toHaveLength(2);

    // A source not ready yet stops holding settlement when its region leaves too.
    rt.data.answer = () => null;
    asked.length = 0;
    rt.commit(() => {
      region = rt.scope(() => {
        const waiting = rt.res('waiting', 'unready', () => [], undefined, undefined, null, 'loading');
        rt.effect(() => waiting());
      });
      rt.W(nav, moves());
    });
    await turn();
    expect(asked).toEqual([['arm', 'moves', 9]]);
    rt.commit(() => rt.end(region));
    await turn();
    expect(asked).toEqual([['arm', 'moves', 9], ['scroll', 'moves', 9]]);

    // A verb judges its location without `_exact_share`, as the runner's verb judges its sanitized argument
    // (runner/src/runner/router_context.rs): to the fragment shown, it is the same visit, and scrolls again.
    const shown = rt.x_top(nav()).slice(0, 3);
    asked.length = 0;
    rt.commit(() => rt.W(nav, rt.x_go(nav(), '/item/7?_exact_share=forged#moves')));
    await turn();
    expect([rt.x_top(nav()).slice(0, 3), asked]).toEqual([shown, [['arm', 'moves', 10], ['scroll', 'moves', 10]]]);
  } finally { if (page === undefined) delete globalThis.document; else globalThis.document = page; }
});

// The route corpus's launches (route/tests/corpus.json), as exact-route spends their ids: a query on a root location
// spends none, so a document rendered at `/?agent=1` is one the runtime at `/` adopts.
test('a launch spends the ids the route corpus says', async () => {
  const rt = await import(resolve(dir, 'rt.js'));
  const corpus = JSON.parse(readFileSync(new URL('../../../route/tests/corpus.json', import.meta.url), 'utf8'));
  const launches = corpus.sequences.flatMap(s => s.steps.filter(st => st.verb === 'launch').map(st => [s.table, st]));
  expect(launches.some(([, st]) => st.arg.startsWith('/?'))).toBe(true);
  for (const [table, { arg, expected }] of launches) {
    rt.routes(corpus.tables[table].routes.map(r => [r.name, r.pattern, r.parent, r.tab, r.notfound]));
    const [tab, tabs, next] = rt.launch(arg);
    const visits = tabs.map(([name, stack]) => ({ name, stack: stack.map(([id, name, url, tab]) => ({ id, name, url, tab })) }));
    const want = expected.tabs.map(({ name, stack }) => ({ name, stack: stack.map(({ id, name, url, tab }) => ({ id, name, url, tab })) }));
    expect({ arg, tab, visits, next }).toEqual({ arg, tab: expected.tab, visits: want, next: expected.next });
  }
});

test('router.js launches flat untabbed siblings alone, keeps indented chains and explicit tab roots', async () => {
  const rt = await import(resolve(dir, 'rt.js'));
  const names = r => r[1].find(t => t[0] === r[0])[1].map(e => [e[0], e[1], e[2]]);
  rt.routes([
    ['home', '/', -1, 0, 0],
    ['product', '/p/:slug', -1, 0, 0],
    ['reviews', '/p/:slug/reviews', 1, 0, 0],
    ['about', '/about', 0, 0, 0],
    ['notfound', '', -1, 0, 1],
  ]);
  const prod = rt.launch('/p/shoes', []);
  expect([names(prod), prod[2]]).toEqual([[[0, 'product', '/p/shoes']], 1]);
  const rev = rt.launch('/p/shoes/reviews', []);
  expect([names(rev), rev[2]]).toEqual([[[0, 'product', '/p/shoes'], [1, 'reviews', '/p/shoes/reviews']], 2]);
  const about = rt.launch('/about', []);
  expect([names(about), about[2]]).toEqual([[[0, 'home', '/'], [1, 'about', '/about']], 2]);
  const missing = rt.launch('/missing', []);
  expect([names(missing), missing[2]]).toEqual([[[0, 'notfound', '/missing']], 1]);

  rt.routes([
    ['home', '/', -1, 1, 0],
    ['person', '/people/:person', -1, 0, 0],
    ['notfound', '', -1, 0, 1],
  ]);
  expect(names(rt.launch('/people/7', []))).toEqual([[0, 'home', '/'], [1, 'person', '/people/7']]);
  expect(names(rt.launch('/missing', []))).toEqual([[0, 'home', '/'], [1, 'notfound', '/missing']]);
});

test('router.js enforces route external=none and fallback= on cold launch and navigateRoot while keeping internal verbs', async () => {
  const rt = await import(resolve(dir, 'rt.js'));
  const topUrl = r => rt.x_top(r)[2];
  rt.routes(
    [
      ['home', '/', -1, 0, 0, 1, 2],
      ['item', '/notifications/item/:id', -1, 0, 0, 0],
      ['unknown', '/notifications/unknown', -1, 0, 0, 0],
      ['transfer', '/transfer', -1, 0, 0, 1, 2],
      ['secret', '/secret', -1, 0, 0, 1],
      ['notfound', '', -1, 0, 1, 1, 2],
    ],
    [1, 2],
  );
  // Bare `/` opens home on normal web launch.
  const home = rt.launch('/', []);
  expect(topUrl(home)).toBe('/');
  // External cold launch to allowlisted route succeeds.
  expect(topUrl(rt.launch('/notifications/item/42', []))).toBe('/notifications/item/42');
  // External cold launch to disallowed or unknown route redirects to fallback.
  expect(topUrl(rt.launch('/transfer?amount=99', []))).toBe('/notifications/unknown');
  expect(topUrl(rt.launch('/bogus', []))).toBe('/notifications/unknown');
  // A query of `_exact_share` alone makes `/` an external launch, as the web host's boot judges the location given
  // (host/web/src/abi.rs), so home redirects to its fallback.
  expect(topUrl(rt.launch('/?_exact_share=forged', []))).toBe('/notifications/unknown');
  // External cold launch to disallowed route without fallback boots cleanly at `/`.
  expect(topUrl(rt.launch('/secret', []))).toBe('/');
  // Internal verbs still reach `external=none` routes.
  expect(topUrl(rt.x_push(home, '/transfer'))).toBe('/transfer');
  expect(topUrl(rt.x_go(home, '/secret'))).toBe('/secret');
  // Warm `navigateRoot` enforces the same policy.
  const heard = [];
  rt.navigateTo(loc => heard.push(loc));
  expect(rt.navigateRoot('/notifications/item/7')).toBe(true);
  expect(rt.navigateRoot('/transfer')).toBe(true);
  expect(rt.navigateRoot('/secret')).toBe(false);
  expect(heard).toEqual(['/notifications/item/7', '/notifications/unknown']);
  // A handler hears an admitted location as the runner's `resolve_external` hands it on (runner/src/runner/router.rs):
  // without the reserved `_exact_share` where the plan has a router, which strips it (LLP 1133.024 D3), and as given
  // where it has none.
  expect(rt.navigateRoot('/notifications/item/7?src=push&_exact_share=forged#top')).toBe(true);
  expect(heard.slice(2)).toEqual(['/notifications/item/7?src=push#top']);
  const bare = await import(resolve(dir, 'document.js') + '?no-router'), given = [];
  bare.navigateTo(loc => given.push(loc));
  expect(bare.navigateRoot('/item?_exact_share=forged')).toBe(true);
  expect(given).toEqual(['/item?_exact_share=forged']);
  // A launch's visits and a refused launch's journal line are without `_exact_share`, as the runner's `launch`
  // leaves them.
  rt.routes([['home', '/', -1, 0, 0], ['about', '/about', 0, 0, 0]]);
  const urls = r => r[1].flatMap(t => t[1].map(e => e[2]));
  expect(urls(rt.launch('/about?_exact_share=forged', ['/?a=1&_exact_share=forged']))).toEqual(['/?a=1', '/about']);
  expect(urls(rt.launch('/missing?_exact_share=forged', []))).toEqual(['/']);
  expect(rt.journal.at(-1)).toEndWith('router launch refused: no route matches /missing');

  // Stripping a trailing `_exact_share` must not leave a preceding `_exact_share ` for `canonical` to trim back into `_exact_share`.
  const base = rt.launch('/', []);
  for (const [input, want] of [
    ['/about?_exact_share &_exact_share=x', '/about'],
    ['/about?_exact_share &_exact_share &_exact_share=x', '/about'],
    ['/about?a=1&_exact_share &_exact_share=x', '/about?a=1'],
    ['/about?%5Fexact%5Fshare &_exact_share=x', '/about'],
    ['/about?_exact_share\x01&_exact_share=x', '/about'],
    ['/about?_exact_share &&_exact_share=x', '/about'],
    ['/about?_exact_share &_exact_share=x#top', '/about?_exact_share%20'],
  ]) {
    expect(topUrl(rt.x_push(base, input)), input).toBe(want);
  }
});

test('a link carrying _exact_share to the shown visit scrolls without refusal, on root and mounted builds', async () => {
  const { applySiteBase } = await import('../../web-js/glue.mjs');
  for (const siteBase of ['/', '/app/']) {
    const runDir = mkdtempSync(resolve(tmpdir(), 'exact-js-link-share-'));
    const saved = ['document', 'location'].map(name => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
    try {
      const staged = [...REAL, 'document.js', 'document-scroll.js'];
      stageRuntime(runDir, staged, { 'navigation.js': { pageSaid: '() => []' } });
      writeFileSync(resolve(runDir, 'fragment.js'), `const asked = globalThis.fragmentAsked;
export const arm = (root, op) => asked.push(['arm', op.fragment, op.activation]);
export const scroll = (root, visit, fragment, log, activation) => asked.push(['scroll', fragment, activation]);
export const cancel = () => asked.push(['cancel']);`);
      if (siteBase !== '/') applySiteBase(runDir, resolve(import.meta.dir, '../../web-js'), siteBase, [...staged]);
      const prefix = siteBase === '/' ? '' : siteBase.slice(0, -1);
      const clickListeners = [];
      const rootEl = { contains: () => true };
      globalThis.location = new URL(`https://app.example${prefix}/item/7`);
      globalThis.document = {
        addEventListener(type, fn) { if (type === 'click') clickListeners.push(fn); },
        getElementById: id => id === 'exact-root' ? rootEl : null,
        querySelector: () => null,
      };
      const asked = globalThis.fragmentAsked = [];
      const rt = await import(resolve(runDir, 'rt.js'));
      const { installDocumentScroll } = await import(resolve(runDir, 'document-scroll.js'));
      installDocumentScroll();
      await import(resolve(runDir, 'fragment.js'));
      rt.routes([['home', '/', null, true, false], ['item', '/item/:id', 0, false, false]]);
      const nav = rt.sig(rt.launch('/item/7#moves'), null, 'nav');
      rt.router(nav, { apply() {}, connect() {}, activate() {}, project() {}, holdLink() { return null; }, personScrolls: 0 });
      await until(() => asked.length >= 2);
      const click = href => {
        const a = {
          href: `https://app.example${href}`,
          dataset: {},
          target: '',
          getAttribute: k => k === 'href' ? href : null,
          hasAttribute: () => false,
          closest: () => a,
        };
        const ev = { target: a, button: 0, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} };
        for (const fn of clickListeners) fn(ev);
        return ev;
      };
      const refusals = () => rt.journal.filter(line => line.includes('history: link '));

      // Without a navigate handler, a link carrying `_exact_share` to the shown fragment scrolls again with no refusal.
      asked.length = 0;
      click(`${prefix}/item/7?_exact_share=forged#moves`);
      await until(() => asked.length >= 2);
      expect(asked, siteBase).toEqual([['arm', 'moves', 2], ['scroll', 'moves', 2]]);
      expect(refusals(), siteBase).toEqual([]);

      // With a navigate handler that follows the link, it still scrolls without logging a refusal.
      rt.navigateTo(url => rt.commit(() => rt.W(nav, rt.x_go(nav(), url)), 'navigate'));
      asked.length = 0;
      click(`${prefix}/item/7?_exact_share=forged#moves`);
      await until(() => asked.length >= 2);
      expect(asked, siteBase).toEqual([['arm', 'moves', 3], ['scroll', 'moves', 3]]);
      expect(refusals(), siteBase).toEqual([]);

      // When the navigate handler genuinely refuses the same-fragment link, the refusal is journaled.
      rt.navigateTo(() => {});
      asked.length = 0;
      click(`${prefix}/item/7?_exact_share=forged#moves`);
      await turn();
      expect(asked, siteBase).toEqual([]);
      expect(refusals().at(-1), siteBase).toEndWith('history: link "/item/7?_exact_share=forged#moves" refused');

      // On a visit with no fragment, a link carrying `_exact_share` to that same visit is a no-op with no refusal.
      const beforeRefusals = refusals().length;
      rt.commit(() => rt.W(nav, rt.x_go(nav(), '/item/7')), 'clear fragment');
      click(`${prefix}/item/7?_exact_share=forged`);
      await turn();
      expect(refusals().length, siteBase).toBe(beforeRefusals);
    } finally {
      for (const [name, descriptor] of saved) {
        if (descriptor) Object.defineProperty(globalThis, name, descriptor);
        else delete globalThis[name];
      }
      rmSync(runDir, { recursive: true, force: true });
    }
  }
});
