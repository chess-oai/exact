import { test, expect } from 'bun:test';
import { existsSync } from 'node:fs';
import vm from 'node:vm';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { glueDeclarations, hostFixtureFile } from './glue-fixture.mjs';

function runtimeServer() {
  return Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    let path = new URL(request.url).pathname;
    if (path === '/host/web-js/shared.js') return new Response(
      "export * from './shared-runtime.js';\nexport const commit = tail => { globalThis.heldTail = tail; return true; };",
      { headers: { 'content-type': 'text/javascript' } },
    );
    if (path === '/host/web-js/shared-runtime.js') path = '/host/web-js/shared.js';
    if (path === '/favicon.ico') return new Response(null, { status: 204 });
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/' || path.startsWith('/item/')) return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    const local = new URL('../../..' + path, import.meta.url);
    const file = existsSync(local) ? local : new URL('../' + path.split('/').pop(), import.meta.url);
    return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
  } });
}

for (const launch of ['/', '/#top', '/item/a%7Cb', '/item/a%7Cb?view=one#top']) for (const deferred of [false, true]) test(`a link pop is journaled once, while pushes and Back buttons are quiet (launch: ${launch}, deferred: ${deferred})`, async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  const home = launch.startsWith('/item/') ? launch.split('#')[0].replace('%7C', '|') : '/';
  const detail = launch.startsWith('/item/') ? '/item/c' : '/detail';
  try {
    await page.goto(new URL(launch, server.url).href);
    await page.evaluate(async ({ launch, deferred, home, detail }) => {
      const rt = await import('/host/web-js/rt.js'), { navigation } = await import('/navigation.js');
      const { installDocumentScroll } = await import('/host/web-js/document-scroll.js');
      installDocumentScroll();
      rt.clock.agent = true;
      rt.routes([['home', '/', null, false, false], ['detail', '/detail', 0, false, false], ['item', '/item/:id', 0, false, false]]);
      const router = rt.sig(rt.launch(launch));
      rt.mount(root => {
        rt.effect(() => {
          const stack = router()[1][0][1];
          root.innerHTML = `<main navigationBack="back" navigationKey="${stack.at(-1)[0]}">${stack.map(([id, , url]) =>
            `<section navigationKey="${id}"><a href="${url === detail ? home : detail}">${url === detail ? 'Home' : 'Detail'}</a>
              <button id="back">Back</button></section>`).join('')}</main>`;
          root.querySelectorAll('button').forEach(b => b.onclick = () => rt.commit(() => rt.W(router, rt.x_back(router()))));
        });
        rt.router(router, navigation);
        // Simulate an authored `navigate` handler that pops on a link to an earlier visit so link-pop diagnostics fire
        rt.navigateTo(url => rt.commit(() => rt.W(router, url === detail ? rt.x_push(router(), url) : rt.x_back(router()))));
      });
      window.fixture = { rt, router, navigation, lines: () => rt.journal.filter(l => l.includes('popped the stack')) };
      if (deferred) { rt.useShared(); rt.pr(document.createElement('div')); await rt.pieces(); }
    }, { launch, deferred, home, detail });
    const release = async () => {
      const released = await page.evaluate(() => {
        const tail = globalThis.heldTail;
        globalThis.heldTail = null;
        if (tail) tail();
        return !!tail;
      });
      expect(released).toBe(deferred);
    };
    const click = async text => {
      await page.getByRole('link', { name: text, exact: true }).click();
      await release();
      await page.waitForFunction(() => history.state.id === fixture.router()[1][0][1].at(-1)[0]);
    };
    await click('Detail');
    expect(await page.evaluate(() => fixture.lines())).toEqual([]);
    await page.getByRole('button', { name: 'Back', exact: true }).click();
    await release();
    await page.waitForFunction(launch => history.state.url === launch, launch);
    expect(await page.evaluate(() => fixture.lines())).toEqual([]);
    await click('Detail');
    await click('Home');
    expect(await page.evaluate(() => history.state.url)).toBe(launch);
    const linkURL = await page.evaluate(home => { const url = new URL(home, location.href); return url.pathname + url.search + url.hash; }, home);
    expect(await page.evaluate(() => fixture.lines().map(l => l.replace(/^t=\S+ /, ''))))
      .toEqual([`navigation: link ${JSON.stringify(linkURL)} popped the stack to a retained visit`]);
    await click('Detail');
    await click('Home');
    expect(await page.evaluate(() => fixture.lines())).toHaveLength(1);
  } finally { await browser.close(); server.stop(true); }
});

// Chromium writes a link's `|` as `%7C`; a URL serializer that follows the standard (Bun's) keeps it, and the router's
// visit is still `/item/a%7Cb` (route-pattern.js `canonical`). The line compares the router's form and names the link.
test('a link pop is journaled when the URL serializer leaves the link\'s `|` unescaped', async () => {
  const { navigation } = await import('../navigation/routes.js'), { canonical } = await import('../../web-js/route-pattern.js');
  const names = ['document', 'location', 'history'], had = names.map(n => Object.getOwnPropertyDescriptor(globalThis, n));
  const clicks = [], lines = [];
  try {
    globalThis.document = { addEventListener(type, f) { if (type === 'click') clicks.push(f); } };
    globalThis.location = new URL('http://app.test/item/a%7Cb');
    globalThis.history = { state: null, go() {}, pushState(state) { this.state = state; }, replaceState(state) { this.state = state; } };
    expect(new URL('/item/a|b', location.href).pathname).toBe('/item/a|b');
    const root = { contains: () => true, querySelector: () => null, querySelectorAll: () => [] };
    navigation.connect(root, () => false, line => lines.push(line), null, null, () => true, false, canonical);
    const home = { op: 'router', top: 1, url: '/item/a%7Cb', removed: [], visits: [[1, '/item/a%7Cb']] };
    navigation.apply(home);
    expect(navigation.samePage('/item/a|b')).toBe(true);
    navigation.apply({ op: 'router', top: 2, url: '/item/c', removed: [], visits: [[1, '/item/a%7Cb'], [2, '/item/c']] });
    const link = {
      href: 'http://app.test/item/a|b#top', target: '', closest: () => link, hasAttribute: () => false,
      getAttribute: name => name === 'href' ? '/item/a|b#top' : null,
    };
    for (const capture of clicks) capture({ target: link, button: 0, eventPhase: 1, defaultPrevented: false });
    navigation.apply({ ...home, removed: [2] });
    expect(lines).toEqual(['navigation: link "/item/a|b#top" popped the stack to a retained visit']);
  } finally {
    navigation.reset();
    names.forEach((n, i) => had[i] ? Object.defineProperty(globalThis, n, had[i]) : delete globalThis[n]);
  }
});

test('a fragment traversal sees its destination, and a redirect in memory adds an entry', async () => {
  const server = runtimeServer(), browser = await suiteBrowser();
  try {
    for (const memory of [false, true]) {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      await page.locator('body').click({ position: { x: 1, y: 1 } });
      const result = await page.evaluate(async memory => {
        const { navigation } = await import('/navigation.js'), root = document.getElementById('exact-root');
        if (memory) history.pushState = history.replaceState = () => { throw new DOMException('History unavailable', 'SecurityError'); };
        // `traversal`: the Back or Forward a delivery answers, whose own change names it (history.js `applied`)
        const apply = (url, traversal) => navigation.apply({ top: 0, url, removed: [], visits: [[0, '/']], delivery: traversal?.delivery });
        let destination;
        navigation.connect(root, (url, traversal) => {
          destination = navigation.entry.url;
          apply(memory ? '/#redirect' : url, traversal);
          return true;
        }, () => {});
        apply('/');
        apply('/#second');
        await navigation.travel(null, -1);
        return [destination, navigation.entry.url, navigation.entry.exact];
      }, memory);
      expect(result).toEqual(memory ? ['/', '/#redirect', 2] : ['/', '/', 0]);
      await page.close();
    }
  } finally { await browser.close(); server.stop(true); }
});

test('the wasm history leaves a traversal to the router when its root hears no navigate, before queuing any input', () => {
  // The runner holds an input behind work due first: dispatched, it answers with no error, and says later that no
  // handler heard it (LLP 1038 D7)
  const source = glueDeclarations(hostFixtureFile(new URL('../glue.js', import.meta.url), 'utf8'), ['navigate']);
  for (const [handlers, want] of [[['press'], [false, 0]], [['press', 'navigate'], [true, 1]]]) {
    const dispatched = [];
    const context = vm.createContext({ root: { firstElementChild: { exactHandlers: handlers } }, exact: { navigate: (...a) => { dispatched.push(a); return { ops: [] }; } } });
    vm.runInContext(`${source}\nthis.navigate = navigate;`, context);
    const claimed = context.navigate('/a', { delivery: 1, held: true });
    expect([handlers, claimed !== false, dispatched.length]).toEqual([handlers, ...want]);
  }
});

test('a wasm batch held for presence retains its link after click dispatch ends', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  const commit = glueDeclarations(hostFixtureFile(new URL('../glue.js', import.meta.url), 'utf8'), ['heldLinks', 'heldOutputs', 'applyBatch']);
  try {
    await page.goto(server.url.href);
    await page.evaluate(async commit => {
      const { navigation, presenceLoader } = await import('/navigation.js');
      globalThis.exact = {};
      const root = document.getElementById('exact-root'), lines = [], applied = [];
      root.innerHTML = '<a href="/">Home</a>';
      const log = line => lines.push(line), host = {}, agentMode = false;
      const motion = { commit() {} }, arrange = { commit() {} }, clocks = { sync() {} };
      const letGo = () => {}, refitTexts = () => {}, playSymbolEffects = () => {}, flowBatch = () => {}, settleGeometry = () => {};
      // Exercise the wasm batch's hold and release with only its router op applied.
      const apply = batch => {
        for (const op of batch.ops) if (op.op === 'router') { navigation.apply(op); applied.push(op.top); }
        return batch.timers;
      };
      let ready;
      const loading = new Promise(resolve => { ready = resolve; });
      const presence = presenceLoader(() => loading, root, batch => applyBatch(batch), log);
      const bindings = { navigation, host, agentMode, motion, arrange, clocks, letGo, refitTexts, playSymbolEffects, flowBatch, settleGeometry, presence, apply };
      const applyBatch = new Function(...Object.keys(bindings), `${commit}; return applyBatch;`)(...Object.values(bindings));
      navigation.connect(root, () => false, log, null, null, () => true);
      const boot = { op: 'router', top: 1, url: '/', removed: [], visits: [[1, '/']] };
      const detail = { op: 'router', top: 2, url: '/detail', removed: [], visits: [[1, '/'], [2, '/detail']] };
      const home = { ...boot, removed: [2] };
      applyBatch({ ops: [boot] });
      applyBatch({ ops: [detail] });
      let click;
      root.querySelector('a').onclick = event => {
        click = event;
        event.preventDefault();
        applyBatch({ ops: [{ op: 'exit', id: 2 }, home] });
      };
      window.fixture = { applied, lines, navigation,
        phase: () => click.eventPhase,
        later: () => applyBatch({ ops: [detail] }),
        release: async () => { ready(() => ({})); await presence.pending(); },
        back: () => applyBatch({ ops: [home] }) };
    }, commit);
    await page.getByRole('link', { name: 'Home', exact: true }).click();
    expect(await page.evaluate(() => fixture.phase())).toBe(0);
    expect(await page.evaluate(() => fixture.applied)).toEqual([1, 2]);
    expect(await page.evaluate(() => fixture.lines)).toEqual([]);
    // A later batch waits behind the exit without inheriting its link.
    await page.evaluate(() => fixture.later());
    await page.evaluate(() => fixture.release());
    await page.waitForFunction(() => history.state.id === 2);
    expect(await page.evaluate(() => fixture.applied)).toEqual([1, 2, 1, 2]);
    expect(await page.evaluate(() => fixture.lines))
      .toEqual(['navigation: link "/" popped the stack to a retained visit']);
    await page.evaluate(() => fixture.back());
    await page.waitForFunction(() => history.state.id === 1);
    expect(await page.evaluate(() => fixture.lines)).toHaveLength(1);
  } finally { await browser.close(); server.stop(true); }
});

// Each inspection walks every test id on the page, so only a projection after a route or a test id changed makes one,
// and a root makes 32 at most.
test('duplicate testIds across covered routes are inspected for only 32 changes per root', async () => {
  const server = runtimeServer(), browser = await suiteBrowser(), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { navigation } = await import('/navigation.js'), root = document.getElementById('exact-root'), lines = [];
      root.innerHTML = `<main navigationBack="back" navigationKey="2">
        <section navigationKey="1"><p data-testid="repeated">Previous</p><p data-testid="same-route"></p><p data-testid="same-route"></p></section>
        <section navigationKey="2" navigationPresentation="modal"><p data-testid="repeated">Current</p><p data-testid="other"></p></section>
        <section navigationKey="3" data-exiting><p data-testid="other"></p></section>
      </main>`;
      navigation.connect(root, () => false, l => lines.push(l), null, null, () => false, true);
      const query = root.querySelectorAll.bind(root); let scans = 0;
      root.querySelectorAll = selector => { if (selector === '[data-testid]') scans++; return query(selector); };
      // Inspection must neither read nor expire on the wall clock.
      const now = performance.now.bind(performance);
      performance.now = () => { throw new Error('projection read the wall clock'); };
      try {
        for (let i = 0; i < 100; i++) navigation.project(root, l => lines.push(l));
        const beforeActivation = scans;
        navigation.activate(root, l => lines.push(l));
        const first = lines.slice();
        for (let i = 0; i < 100; i++) navigation.project(root, l => lines.push(l));
        const unchanged = scans;
        const renamed = root.querySelector('section[navigationKey="2"] [data-testid="other"]');
        for (let i = 1; i < 32; i++) {
          renamed.setAttribute('data-testid', `other-${i}`);
          navigation.project(root, l => lines.push(l));
        }
        root.querySelector('section').insertAdjacentHTML('beforeend', '<p data-testid="late"></p>');
        root.querySelector('section[navigationKey="2"]').insertAdjacentHTML('beforeend', '<p data-testid="late"></p>');
        for (let i = 0; i < 100; i++) navigation.project(root, l => lines.push(l));
        const other = document.createElement('div');
        other.innerHTML = root.innerHTML;
        document.body.append(other);
        navigation.project(other, l => lines.push(l));
        return { first, lines, scans, beforeActivation, unchanged };
      } finally { performance.now = now; }
    });
    const message = 'navigation: testId "repeated" occurs on multiple routes; covered routes remain mounted';
    expect(result.beforeActivation).toBe(0);
    expect(result.first).toEqual([message]);
    expect(result.unchanged).toBe(1);
    expect(result.scans).toBe(32);
    expect(result.lines).toEqual([message, message, 'navigation: testId "late" occurs on multiple routes; covered routes remain mounted']);
  } finally { await browser.close(); server.stop(true); }
});

// GitHub #2652: each inspection walks every test id on the page, and a served page's first commits each project.
// A development page staying on one route (or with only an exiting second route) must neither query routes nor spend
// its 32 walks on subsequent projections.
const engineTest = await engineTests(['chromium', 'webkit']);
for (const engine of ['chromium', 'webkit']) engineTest[engine](`a root with fewer than two live routes under it is not inspected, queries no routes on repeat projections, and keeps its inspections for when it has two (${engine})`, async () => {
  const server = runtimeServer(), browser = await suiteBrowser(engine), page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const { navigation } = await import('/navigation.js'), root = document.getElementById('exact-root'), lines = [];
      root.innerHTML = `<main navigationBack="back" navigationKey="1">
        <p data-testid="repeated">The root's own</p>
        <section navigationKey="1"><p data-testid="repeated">Home</p><p data-testid="repeated">Home again</p></section>
      </main>`;
      navigation.connect(root, () => false, l => lines.push(l), null, null, () => false, true);
      navigation.activate(root, l => lines.push(l));
      const rootQuery = root.querySelectorAll.bind(root), protoQuery = Element.prototype.querySelectorAll;
      let scans = 0, routeQueries = 0;
      root.querySelectorAll = selector => { if (selector === '[data-testid]') scans++; return rootQuery(selector); };
      Element.prototype.querySelectorAll = function (selector) {
        if (this === root && String(selector).includes('navigationKey')) routeQueries++;
        return protoQuery.call(this, selector);
      };
      try {
        // Each projection follows a change to a test id, which a root with one live route does not inspect or query routes for.
        const home = root.querySelector('section p');
        const changed = n => { for (let i = 0; i < n; i++) { home.setAttribute('data-testid', i % 2 ? 'repeated' : 'renamed'); navigation.project(root, l => lines.push(l)); } };
        changed(40);
        const alone = [scans, routeQueries, lines.slice()];
        // A route kept for its exit animation does not count toward the two live routes.
        root.querySelector('main').insertAdjacentHTML('beforeend', '<section navigationKey="exiting" data-exiting><p data-testid="repeated">Exiting</p></section>');
        changed(40);
        const withExiting = [scans, routeQueries, lines.slice()];
        // Once a second live route arrives, all 32 inspections remain available and report the duplicate test id.
        root.querySelector('main').setAttribute('navigationKey', '2');
        root.querySelector('main').insertAdjacentHTML('beforeend', '<section navigationKey="2"><p data-testid="repeated">Detail</p></section>');
        changed(40);
        return { alone, withExiting, scans, lines };
      } finally { Element.prototype.querySelectorAll = protoQuery; root.querySelectorAll = rootQuery; }
    });
    expect(result.alone).toEqual([0, 0, []]);
    expect(result.withExiting).toEqual([0, 0, []]);
    expect([result.scans, result.lines]).toEqual([32, ['navigation: testId "repeated" occurs on multiple routes; covered routes remain mounted']]);
  } finally { await browser.close(); server.stop(true); }
});
