import { test, expect } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { webCompiler } from './module.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

test('navigation waits for unknown status capability', async () => {
  const { pageServer } = await import('./render.mjs');
  const page = pageServer('/unused', { begin: async () => ({
    policy: 'request', head: '<!doctype html>',
    finish: async () => ({ html: 'Missing', rest: 'Missing', status: 404, policy: 'request', failed: [], refused: [], location: '/missing' }),
  }) }, () => {});
  const response = await page('/missing', name => name === 'sec-fetch-dest' ? 'document' : undefined);
  expect(response.status).toBe(404);
});

// A phone's request and one that names no device differ only in the primary input (`viewportOf`'s `touch`).
test('a kept page is shared across primary inputs unless the plan reads one', async () => {
  const { pageServer } = await import('./render.mjs');
  for (const readsInput of [false, true]) {
    let renders = 0;
    const page = pageServer('/unused', { begin: async location => ({
      policy: 'cached', readsViewport: readsInput, readsInput, canSetStatus: false, head: '',
      finish: async () => (renders++, { html: 'Page', rest: 'Page', status: 200, policy: 'cached', failed: [], refused: [], location }),
    }) }, () => {});
    await page('/', () => undefined);
    await page('/', name => name === 'sec-ch-ua-mobile' ? '?1' : undefined);
    expect(renders).toBe(readsInput ? 2 : 1);
  }
});

test('viewport-varying pages name legacy Viewport-Width in Vary and not Accept-CH', async () => {
  const { pageServer } = await import('./render.mjs');
  for (const readsViewport of [false, true]) {
    const seenWidths = [];
    const page = pageServer('/unused', { begin: async (location, viewport) => {
      seenWidths.push(viewport.width);
      return {
        policy: 'cached', readsViewport, readsInput: false, canSetStatus: false, head: '<!doctype html>',
        finish: async () => ({ html: `w=${viewport.width}`, rest: `w=${viewport.width}`, status: 200, policy: 'cached', failed: [], refused: [], location }),
      };
    } }, () => {});
    const buffered = await page('/', name => name === 'viewport-width' ? '500' : undefined);
    const streamed = await page('/', name => name === 'sec-fetch-dest' ? 'document' : name === 'viewport-width' ? '1200' : undefined);
    const varyOf = res => res.headers.vary.split(', ');
    if (readsViewport) {
      expect(seenWidths).toEqual([500, 1200]);
      expect(varyOf(buffered)).toContain('Sec-CH-Viewport-Width');
      expect(varyOf(buffered)).toContain('Viewport-Width');
      expect(varyOf(streamed)).toContain('Viewport-Width');
      expect(buffered.headers['accept-ch'].split(', ')).toContain('Sec-CH-Viewport-Width');
      expect(buffered.headers['accept-ch'].split(', ')).not.toContain('Viewport-Width');
    } else {
      expect(varyOf(buffered)).toEqual(['Accept-Encoding']);
      expect(varyOf(streamed)).toEqual(['Accept-Encoding']);
      expect(buffered.headers['accept-ch']).toBeUndefined();
    }
  }
});

// The first root hears keys with nothing focused, so its `key` handler makes it no Tab stop (docs/contract-grammar.md,
// "Keys"): a click on the page's text leaves the focus on `<body>`, and Tab moves on from the click.
test('a click on the text of a root that hears keys leaves the focus, and Tab moves on from the click', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/root-keys-test-'));
  let browser, site;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Root Keys', app: { id: 'test.root-keys', name: 'Root Keys' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build

component App
  state heard = ""
  action down(k: string)
    heard = \`\${heard}\${k};\`
  view
    column key=down
      button "Before"
      text "Words"
      button "After"
      text heard testId="heard"
`);
    const dist = resolve(dir, 'dist');
    const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'root-keys-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname, file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(site.url.href);
    // The served text shows before the runtime hears a key.
    await page.waitForFunction(() => !!globalThis.exact?.ready);
    await page.getByText('Words', { exact: true }).click();
    expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
    // The root hears the key all the same, and Tab's own
    await page.keyboard.press('a');
    await page.waitForFunction(() => document.querySelector('[data-testid="heard"]')?.textContent === 'a;');
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => document.activeElement.textContent)).toBe('After');
  } finally {
    await browser?.close(); site?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test('an answered open stream settles its page, and the browser subscribes again and asks nothing else', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/stream-document-test-'));
  const streams = new Map(), encoder = new TextEncoder(), connected = Promise.withResolvers();
  const event = value => encoder.encode(`data: ${value}\n\n`);
  let labels = 0;
  const peer = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const name = new URL(request.url).pathname.slice(1);
    if (name === 'heartbeat') { return new Response(null, { status: 204 }); }
    if (name === 'label') { labels++; return Response.json('Label', { headers: { 'access-control-allow-origin': '*' } }); }
    const body = new ReadableStream({ start(controller) {
      const connections = streams.get(name) ?? [];
      connections.push(controller); streams.set(name, connections);
      if (name === 'home' && connections.length === 2) { connected.resolve(); }
      if (name !== 'silent') { controller.enqueue(event('first')); }
    } });
    return new Response(body, { headers: { 'content-type': 'text/event-stream', 'access-control-allow-origin': '*' } });
  } });
  let browser, site;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Stream Document', app: { id: 'test.stream-document', name: 'Stream Document' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request
  status "/status" render=request
  silent "/silent" render=request
  heartbeat "/heartbeat" render=request

component App
  resource live = feed(top(nav).name) as shape string else empty()
  resource label = label() as shape string
  view
    main
      if top(nav).name == "status" && live != ""
        head status=410
      text live testId="live"
      text label
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${peer.url.origin}';
export const answer = (name: string, args: string[]): any => name === 'label' ? fetch('${peer.url.origin}/label').then(response => response.json()) : fetch('${peer.url.origin}/' + args[0], {
  exactStream: (event: any) => event.data,
  ...(args[0] === 'heartbeat' ? { exactLongPoll: { cursor: 'since', from: 'seq' } } : {}),
} as RequestInit);
`);
    const dist = resolve(dir, 'dist');
    const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'stream-document-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const pages = new Map();
    for (const [path, expected] of [['/', 200], ['/status', 410], ['/silent', 503], ['/heartbeat', 503]]) {
      // Give a page that must settle a long deadline: the renderer returns as soon as nothing is in flight
      const reply = await render(path, expected === 503 ? 500 : 10000);
      expect([reply.status, reply.settled], path).toEqual([expected, expected !== 503]);
      expect(reply.html).toContain('data-activate="eager"');
      // A page at its deadline has every answer asked again; a settled one, only its open stream, `live`'s answer, the
      // first (`open` holds 0)
      expect(reply.html.includes('"revalidate":true'), path).toBe(expected === 503);
      expect(reply.html).toContain(expected === 503 ? '"pending":["live"]' : '"pending":[],"open":[0]');
      pages.set(path, reply);
    }
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname, page = pages.get(path);
      if (page) { return new Response(page.html, { status: page.status, headers: { 'content-type': 'text/html' } }); }
      const asset = Bun.file(resolve(dist, path.slice(1)));
      return await asset.exists() ? new Response(asset) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    const rendered = labels;
    await page.goto(site.url.href);
    await page.waitForFunction(() => document.querySelector('[data-testid="live"]')?.textContent === 'first');
    let bound;
    try {
      await Promise.race([connected.promise, new Promise((_, reject) => { bound = setTimeout(() => reject(new Error('the browser did not subscribe')), 5000); })]);
    } finally { clearTimeout(bound); }
    streams.get('home')[1].enqueue(event('second'));
    await page.waitForFunction(() => document.querySelector('[data-testid="live"]')?.textContent === 'second');
    // The label the page was rendered with stands: the browser asked it nothing while it subscribed again
    expect(await page.evaluate(() => document.querySelector('main')?.textContent)).toContain('Label');
    expect(labels).toBe(rendered);
  } finally {
    await browser?.close(); site?.stop(true); peer.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test('a page holds each list element\'s answer, and the browser takes them and subscribes again to its open stream alone', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/list-document-test-'));
  const asked = [], kept = [], encoder = new TextEncoder(), connections = [], waiting = new Map();
  let keptWaiting;
  // Wait until `count()` reaches `n`; the counter's owner resolves `wait`, and 30 s is the limit
  const reached = (count, n, wait, what) => {
    const bound = setTimeout(() => wait.reject(new Error(`${what}: ${count()}, not ${n}`)), 30000);
    if (count() >= n) { wait.resolve(); }
    return wait.promise.finally(() => clearTimeout(bound));
  };
  const connected = n => { const wait = Promise.withResolvers(); waiting.set(n, wait); return reached(() => connections.length, n, wait, 'stream connections'); };
  const keptCalls = n => { keptWaiting = { n, wait: Promise.withResolvers() }; return reached(() => kept.length, n, keptWaiting.wait, 'kept calls'); };
  const peer = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, fetch(request) {
    const u = new URL(request.url).pathname.slice(1);
    if (u.startsWith('kept/')) {
      kept.push(decodeURIComponent(u.slice(5)));
      if (keptWaiting && kept.length >= keptWaiting.n) { keptWaiting.wait.resolve(); }
      return new Response(null, { status: 204, headers: { 'access-control-allow-origin': '*' } });
    }
    asked.push(u);
    if (u !== 's') { return Response.json(`got-${u}`, { headers: { 'access-control-allow-origin': '*' } }); }
    const body = new ReadableStream({ start(controller) {
      connections.push(controller);
      waiting.get(connections.length)?.resolve();
      controller.enqueue(encoder.encode('data: first\n\n'));
    } });
    return new Response(body, { headers: { 'content-type': 'text/event-stream', 'access-control-allow-origin': '*' } });
  } });
  let browser, site;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'List Document', app: { id: 'test.list-document', name: 'List Document' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request

shape Done
  ok: bool

component App
  state urls: string[] = ["a", "s", "b"]
  resource first = echo("z") as shape string
  resource heard = echo(u) for u in urls as shape string
  resource last = echo("y") as shape string
  mutation signed as shape Done
  action drop
    urls = urls.filter(u => u != "a")
  action add
    urls = urls.concat(["a"])
  action sign
    send signed = sign()
  view
    main
      text heard.join(",") testId="heard"
      text \`\${first} \${last}\`
      button press=drop testId="drop"
        text "Drop"
      button press=add testId="add"
        text "Add"
      button press=sign testId="sign"
        text "Sign in"
`);
    // `b`'s answer reads the store, and `sign` writes it
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = ${JSON.stringify(`net.fetch ${peer.url.origin}\nsecret.keep token`)};
type Store = { get(name: string): string | null; set(name: string, value: string): void };
export function answer(name: string, [u]: string[], store: Store): any {
  if (name === 'sign') {
    store.set('token', 'ada');
    return { ok: true };
  }
  if (u === 'b') {
    store.get('token');
  }
  return u === 's'
    ? fetch('${peer.url.origin}/s', { exactStream: (event: any) => event.data } as RequestInit)
    : fetch('${peer.url.origin}/' + u).then(response => response.json());
}
// The answers the page was rendered with, each told to the peer
export const kept = (source: string, [u]: string[], value: string): void => { fetch('${peer.url.origin}/kept/' + encodeURIComponent(source + ' ' + u + ' ' + value)); };
`);
    const dist = resolve(dir, 'dist');
    const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'list-document-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    const reply = await render('/', 10000);
    expect([reply.status, reply.settled]).toEqual([200, true]);
    // Each element's answer under the list's name, in the plan's order, with `s`'s stream open and `b`'s answer a
    // store reader's
    const written = /<script type="application\/vnd\.exact\.checkpoint"[^>]*>([^<]*)<\/script>/.exec(reply.html)[1];
    const checkpoint = JSON.parse(written);
    expect(checkpoint.answers.map(([name, , args, value]) => [name, args, value])).toEqual([
      ['first', ['z'], 'got-z'], ['heard', ['a'], 'got-a'], ['heard', ['s'], 'first'], ['heard', ['b'], 'got-b'], ['last', ['y'], 'got-y'],
    ]);
    const named = indices => (indices ?? []).map(k => checkpoint.answers[k][2][0]);
    expect([checkpoint.pending, named(checkpoint.open), named(checkpoint.readers)]).toEqual([[], ['s'], ['b']]);
    expect(reply.html).toContain('data-activate="eager"');
    // The page with its elements' answers in the other order, and the page with the answers of `first` and `a` replaced
    // by ones that no longer fit and `last`'s by another source's
    const page = answers => {
      const moved = { ...checkpoint, answers };
      for (const field of ['open', 'readers']) { moved[field] = checkpoint[field].map(k => answers.indexOf(checkpoint.answers[k])); }
      return reply.html.replace(written, JSON.stringify(moved));
    };
    const [first, a, s, b, last] = checkpoint.answers;
    const pages = {
      rendered: reply.html,
      moved: page([first, b, s, a, last]),
      misfit: page([['first', 'echo', ['z'], 7], ['heard', 'echo', ['a'], 7], s, b, ['last', 'other', ['y'], 'got-y']]),
      // the open stream's answer, in place, one its next message contradicts
      stale: reply.html.replace(written, JSON.stringify({ ...checkpoint, answers: [first, a, ['heard', 'echo', ['s'], 'stale'], b, last] })),
    };
    let served = 'rendered';
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/') { return new Response(pages[served], { headers: { 'content-type': 'text/html' } }); }
      const asset = Bun.file(resolve(dist, path.slice(1)));
      return await asset.exists() ? new Response(asset) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser();
    // Open the page served now, and wait until the stream is subscribed again and its next message shows
    const visit = async () => {
      const page = await browser.newPage();
      // What the list shows, from before the runtime starts
      await page.addInitScript(() => {
        globalThis.__shown = [];
        new MutationObserver(() => {
          const text = document.querySelector('[data-testid="heard"]')?.textContent;
          if (text !== undefined && text !== globalThis.__shown.at(-1)) { globalThis.__shown.push(text); }
        }).observe(document, { subtree: true, childList: true, characterData: true });
      });
      asked.length = kept.length = 0;
      const subscribed = connected(connections.length + 1);
      await page.goto(site.url.href);
      await subscribed;
      connections.at(-1).enqueue(encoder.encode('data: second\n\n'));
      await page.waitForFunction(() => document.querySelector('[data-testid="heard"]')?.textContent === 'got-a,second,got-b');
      return page;
    };
    const rendered = await visit();
    expect(await rendered.evaluate(() => globalThis.__shown)).toEqual(['got-a,first,got-b', 'got-a,second,got-b']);
    expect(asked).toEqual(['s']);
    // The open stream's page answer, asked again, is journaled as the page's, never as a build-time answer (LLP 1102
    // §3.17, as the runner's `revalidated`); which message lands first is the browser's
    const journal = page => page.evaluate(() => globalThis.exact.journal);
    expect((await journal(rendered)).filter(l => l.includes(' heard ') && l.includes('build-time'))).toEqual([]);
    // An element that joins after the boot asks, though the page answered it
    await rendered.click('[data-testid="drop"]');
    await rendered.waitForFunction(() => document.querySelector('[data-testid="heard"]')?.textContent === 'second,got-b');
    await rendered.click('[data-testid="add"]');
    await rendered.waitForFunction(() => document.querySelector('[data-testid="heard"]')?.textContent === 'second,got-b,got-a');
    expect(asked).toEqual(['s', 'a']);
    // The module was given each answer the page used, once
    await keptCalls(checkpoint.answers.length);
    expect(kept.toSorted()).toEqual(['echo a got-a', 'echo b got-b', 'echo s first', 'echo y got-y', 'echo z got-z']);
    served = 'moved';
    const moved = await visit();
    expect(await moved.evaluate(() => globalThis.__shown)).toEqual(['got-a,first,got-b', 'got-a,second,got-b']);
    expect(asked).toEqual(['s']);
    // A page answer the stream's next message contradicts is journaled as the page's
    served = 'stale';
    const stale = await visit();
    expect((await journal(stale)).some(l => l.endsWith("heard answered differently from the page's answer: the first frame showed the rendered page's value until its source answered")), (await journal(stale)).join('\n')).toBe(true);
    // An answer that no longer fits or names another source is asked, a declared resource's and an element's, as the
    // runner asks them
    served = 'misfit';
    const fitting = await visit();
    expect(await fitting.evaluate(() => globalThis.__shown)).toContain(',first,got-b');
    await fitting.waitForFunction(() => document.querySelector('main')?.textContent.includes('got-z got-y'));
    expect(asked.toSorted()).toEqual(['a', 's', 'y', 'z']);
    // A store write asks again the element whose page answer read the store
    await fitting.click('[data-testid="sign"]');
    await fitting.waitForFunction(count => performance.getEntriesByType('resource').filter(e => e.name.endsWith('/b')).length === count, 1);
    expect(asked.toSorted()).toEqual(['a', 'b', 's', 'y', 'z']);
    // The rendered page, opened again on that device, whose store now holds the app's own entries, asks at boot the
    // element whose page answer read the store, besides the open stream
    served = 'rendered';
    await fitting.waitForFunction(() => Object.keys(localStorage).some(key => key.startsWith('exact.secret.')));
    asked.length = 0;
    const subscribed = connected(connections.length + 1);
    await fitting.goto(site.url.href);
    await subscribed;
    await fitting.waitForFunction(() => performance.getEntriesByType('resource').some(e => e.name.endsWith('/b')));
    expect(asked.toSorted()).toEqual(['b', 's']);
  } finally {
    await browser?.close(); site?.stop(true); peer.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test('a refused settlement restores renderer pending state', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/rollback-document-test-'));
  const peer = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    return new URL(request.url).pathname === '/trigger' ? Response.json(1) : new Response(null, { status: 204 });
  } });
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Rollback Document', app: { id: 'test.rollback-document', name: 'Rollback Document' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=request

component App
  resource trigger = trigger() as shape number
  resource later = later(trigger) as shape number
  resource bad = bad(trigger) as shape number
  view
    main
      head title="Retained" status=410
      text \`\${trigger} \${later} \${bad}\`
`);
    writeFileSync(resolve(dir, 'app.ts'), `export const grants = 'net.fetch ${peer.url.origin}';
export const answer = (name: string, [value]: number[]): any => {
  if (name === 'trigger') return fetch('${peer.url.origin}/trigger').then(response => response.json());
  if (name === 'later' && value === 0) return fetch('${peer.url.origin}/heartbeat', {
    exactStream: (event: any) => Number(event.data), exactLongPoll: { cursor: 'since', from: 'seq' },
  } as RequestInit);
  if (name === 'bad' && value === 1) throw Object.assign(new Error('source refused'), { refuse: true });
  return 0;
};
`);
    const dist = resolve(dir, 'dist');
    const built = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'rollback-document-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([built.exited, new Response(built.stdout).text(), new Response(built.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const { renderer } = await import('./render.mjs');
    const render = renderer(dist); render.ahead = false;
    // Give the render a long deadline: it returns once the refused settlement has rolled back and nothing is in flight
    const reply = await render('/', 10000);
    expect([reply.status, reply.settled]).toEqual([503, false]);
    expect(reply.html).toContain('0 0 0');
    expect(reply.html).toContain('"pending":["later"]');
  } finally { peer.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 30000);

// The status cases' view. An app has one navigation root, its view's root, and a root that holds
// tabs keeps its routes in its panels, so each row builds an app of its own cases' branches only:
// `root` names the root a branch needs and `key` what it selects.
const STATUS_BRANCHES = [
  { names: ['plain', 'discardedPlain'], body: `
head title="Plain"` },
  { names: ['sharedStatus', 'discardedStatus', 'discardedHeldStatus', 'discardedLooseStatus', 'discardedDetachedStatus', 'discardedClient', 'discardedTimerStatus', 'discardedLateTimerStatus', 'backgroundSync', 'backgroundHeldSync', 'backgroundAnswer', 'backgroundHeldAnswer', 'backgroundClient'], body: `
if status
  head title="Missing" status=404
else
  head title="Checking"
if top(nav).name == "discardedClient" or top(nav).name == "backgroundClient"
  button press=flip testId="recovery-press"
    text "Change"` },
  // The tabs inside the first route are no panels of the root.
  { names: ['conditionalInactive'], root: 'stack', key: '"first"', body: `
view navigationKey="first"
  head title="First"
  row role="tablist"
    button role="tab" aria-controls="unrelated-panel"
      text "Unrelated"
  view role="tabpanel" id="unrelated-panel"
    text "Unrelated page"
if page.ready
  view navigationKey="second"
    head title="Missing" status=404` },
  { names: ['inactiveData'], root: 'stack', key: 'selected', body: `
view navigationKey="first"
  head title="First"
view navigationKey="second" id=(page.ready ? "changed" : "initial")
  if page.ready
    view role="group"
      head title="Missing" status=404` },
  { names: ['conditionalInactiveTab'], root: 'tabs', key: '"first"', body: `
if false
  row role="tablist"
    button role="tab" aria-controls="fixed-second-panel"
      text "Unreachable"
if true
  row role="tablist"
    if true
      button role="tab" aria-controls="fixed-first-panel"
        text "First"
      button role="tab" aria-controls="fixed-second-panel"
        text "Second"
view role="tabpanel" id="fixed-first-panel"
  view navigationKey="first"
    head title="First"
if page.ready
  view role="tabpanel" id="fixed-second-panel"
    view navigationKey="second"
      head title="Missing" status=404` },
  { names: ['idShadow', 'idConditional', 'idRows'], root: 'tabs', key: '"first"', body: `
row role="tablist"
  button role="tab" aria-controls="id-status-panel"
    text "Status"
  button role="tab" aria-controls="id-plain-panel"
    text "Plain"
if top(nav).name == "idShadow"
  view id=(page.ready ? "id-status-panel" : "unused")
if top(nav).name == "idRows"
  view
    for code in page.rows key=code
      view id="id-status-panel"
view role="tabpanel" id="id-status-panel"
  view navigationKey="second"
    head title="Missing" status=404
    if top(nav).name == "idConditional" and page.ready
      view id="id-plain-panel"
view role="tabpanel" id="id-plain-panel"
  view navigationKey="first"
    head title="First"` },
  { names: ['repeatedPanel'], root: 'tabs', key: '"first"', body: `
row role="tablist"
  button role="tab" aria-controls="repeated-first-panel"
    text "First"
  button role="tab" aria-controls="repeated-second-panel"
    text "Second"
view role="tabpanel" id="repeated-first-panel"
  view navigationKey="first"
    head title="First"
for code in page.rows key=code
  view role="tabpanel" id="repeated-second-panel"
    view navigationKey="second"
      head title="Missing" status=404` },
  { names: ['client'], body: `
if pressed
  head title="Client missing" status=404
else
  head title="Client"
button press=flip testId="flip"
  text "Change head"` },
  { names: ['inactive', 'selection'], root: 'stack', key: '(top(nav).name == "selection" ? page.key : "first")', body: `
view navigationKey="first"
  head title="First"
  text "First"
view navigationKey="second"
  head title="Missing" status=404
  text "Missing"` },
  { names: ['gone'], body: `
if page.ready
  head title="Gone" status=410` },
  { names: ['unavailable', 'cachedUnavailable'], body: `
if page.ready
  head title="Unavailable" status=503` },
  { names: ['static'], body: `
head title="Static" status=410` },
  { names: ['childSelection'], root: 'stack', key: '"second"', body: `
view navigationKey=page.key
  head title="Missing" status=404
view navigationKey=(page.ready ? "first" : "second")
  head title="First"` },
  { names: ['tabSelection', 'panelRole', 'panelId', 'tabControls'], root: 'tabs', key: '(top(nav).name == "tabSelection" ? "second" : "first")', body: `
row role="tablist"
  button role="tab" aria-controls=(top(nav).name == "tabControls" and page.ready ? "unused" : "status-panel")
    text "Status"
  button role="tab" aria-controls="plain-panel"
    text "Plain"
view role=(top(nav).name == "panelRole" and page.ready ? "group" : "tabpanel") id=(top(nav).name == "panelId" and page.ready ? "unused" : "status-panel")
  view navigationKey=(top(nav).name == "tabSelection" ? page.key : "second")
    head title="Missing" status=404
view role="tabpanel" id="plain-panel"
  view navigationKey=(top(nav).name == "tabSelection" and not page.ready ? "second" : "first")
    head title="First"` },
  { names: ['siblingSelection', 'siblingRemoval'], root: 'stack', key: '"first"', body: `
if top(nav).name == "siblingSelection"
  view navigationKey=(page.ready ? "third" : "first")
    text "Plain"
else if not page.ready
  view navigationKey="first"
    text "Plain"
view navigationKey="second"
  head title="Missing" status=404` },
  { names: ['conditionalTab', 'conditionalMatch', 'conditionalRows', 'conditionalNaming'], root: 'tabs', key: '"first"', body: `
view role="tabpanel" id="future-panel"
  if top(nav).name == "conditionalNaming"
    if page.ready
      row role="tablist"
        button role="tab" aria-controls="future-panel"
          text "Future"
    view navigationKey="second"
      head title="Missing" status=404
  else if top(nav).name == "conditionalTab"
    if page.ready
      view navigationKey="first"
        head title="Missing" status=404
  else if top(nav).name == "conditionalMatch"
    match (page.ready ? some(page.label) : none)
      case some(label)
        view navigationKey="first"
          head title=label status=404
      case none
        text "Waiting"
  else
    for code in page.rows key=code
      view navigationKey="first"
        head title="Missing" status=404
view role="tabpanel" id="current-panel"
  view navigationKey="first"
    head title="First"
row role="tablist"
  button role="tab" aria-controls="future-panel"
    text "Future"
  button role="tab" aria-controls="current-panel"
    text "Current"` },
  { names: ['matched'], body: `
match (page.ready ? some(page.label) : none)
  case some(label)
    head title=label status=404
  case none
    text "Waiting"` },
  { names: ['rows'], body: `
for code in page.rows key=code
  view
    head title="Row" status=410
    text "Row"` },
  { names: ['virtual'], body: `
list virtualized=true height=200
  for code in page.rows key=code
    view height=24
      head title="Virtual row" status=410
      text "Virtual row"` },
];

/** The view of an app serving `names`: under a root that is the navigation root when a branch has routes, the one
 * branch every name takes, or else an `if` arm per branch and the default. A root's selection is fixed at compile time
 * only by a literal key and routes no arm hides, so a lone branch keeps both. */
function statusView(names) {
  const branches = STATUS_BRANCHES.filter(b => b.names.some(n => names.includes(n)));
  const rooted = branches.filter(b => b.root);
  if (new Set(rooted.map(b => b.root)).size > 1) throw new Error(`one root cannot hold both a stack and tabs: ${names.join(', ')}`);
  const named = b => b.names.map(n => `top(nav).name == "${n}"`).join(' or ');
  const key = rooted.length === 1 ? rooted[0].key : rooted.reduceRight((rest, b) => `(${named(b)} ? ${b.key} : ${rest})`, '"none"');
  const indent = (text, by) => text.split('\n').filter(Boolean).map(line => ' '.repeat(by) + line).join('\n');
  const lone = branches.length === 1 && names.every(n => branches[0].names.includes(n));
  const body = lone ? indent(branches[0].body, 6) : [
    ...branches.map((b, i) => `      ${i ? 'else if' : 'if'} ${named(b)}\n${indent(b.body, 8)}`),
    `      ${branches.length ? 'else' : 'if true'}\n        if page.ready\n          head title="Result" status=404`,
  ].join('\n');
  return `    main${rooted.length ? ` navigationBack="" navigationKey=${key}` : ''}
${body}
      text page.label testId="loaded"
      text mode testId="mode"
      text (pending(discarded) ? "pending" : "answered") testId="discarded"
`;
}

test.each([
  ['navigation waits for a page that can declare its status', [
    ['plain', '/', 200, false],
    ['missing', '/missing', 404, true], ['gone', '/gone', 410, true], ['unavailable', '/unavailable', 503, true],
    ['static', '/static', 410, true], ['matched', '/matched', 404, true], ['rows', '/rows', 410, true],
    ['virtual', '/virtual', 410, true],
    ['cachedUnavailable', '/cached-unavailable', 503, true], ['cachedUnavailable', '/cached-unavailable', 503, true],
    ['cachedOk', '/cached-ok', 200, true], ['client', '/client', 200, false],
  ]],
  ['navigation waits for a route that can declare its status', [
    ['inactive', '/inactive', 200, false], ['selection', '/selection', 404, true],
    ['childSelection', '/child-selection', 404, true],
    ['siblingSelection', '/sibling-selection', 404, true], ['siblingRemoval', '/sibling-removal', 404, true],
  ]],
  ['navigation waits for a tab that can declare its status', [
    ['tabSelection', '/tab-selection', 404, true],
    ['panelRole', '/panel-role', 404, true], ['panelId', '/panel-id', 404, true], ['tabControls', '/tab-controls', 404, true],
  ]],
  ['navigation waits for a status answer resolved by another source', [['sharedStatus', '/shared-status', 404, true]]],
  ['navigation waits for a discarded request that can change status', [['discardedStatus', '/discarded-status', 404, true]]],
  ['navigation waits for discarded held requests', [['discardedHeldStatus', '/discarded-held-status', 404, true]]],
  ['navigation waits for fetches started in a plain continuation', [
    ['discardedLooseStatus', '/discarded-loose-status', 404, true],
    ['discardedDetachedStatus', '/discarded-detached-status', 404, true],
  ]],
  ['navigation waits for I/O that outlives a source answer', [
    ['backgroundSync', '/background-sync', 404, true], ['backgroundHeldSync', '/background-held-sync', 404, true],
    ['backgroundAnswer', '/background-answer', 404, true], ['backgroundHeldAnswer', '/background-held-answer', 404, true],
  ]],
  ['I/O remains unfinished after the source answers', [
    ['backgroundSync', '/background-sync', 503, true, { deadline: 0 }],
    ['backgroundHeldSync', '/background-held-sync', 503, true, { deadline: 0 }],
    ['backgroundAnswer', '/background-answer', 503, true, { deadline: 0 }],
    ['backgroundHeldAnswer', '/background-held-answer', 503, true, { deadline: 0 }],
  ]],
  ['an inferred page recovers when I/O outlives its answer', [['backgroundClient', '/background-client', 503, true, { deadline: 0, recover: true }]]],
  ['discarded work keeps a render unsettled at the deadline', [
    ['discardedStatus', '/discarded-status', 503, true, { deadline: 0 }],
    ['discardedHeldStatus', '/discarded-held-status', 503, true, { deadline: 0 }],
    ['discardedLooseStatus', '/discarded-loose-status', 503, true, { deadline: 0 }],
    ['discardedDetachedStatus', '/discarded-detached-status', 503, true, { deadline: 0 }],
  ]],
  ['an inferred page recovers from a discarded-work deadline', [['discardedClient', '/discarded-client', 503, true, { deadline: 0, recover: true }]]],
  ['a status-free snapshot keeps discarded held work off its wait', [['discardedPlain', '/discarded-plain', 200, false, { deadline: 0, settled: true }]]],
  ['a discarded timer does not hold a settled status page', [
    ['discardedTimerStatus', '/discarded-timer-status', 200, true, { deadline: 100, settled: true, timer: true }],
    ['discardedLateTimerStatus', '/discarded-late-timer-status', 200, true, { deadline: 100, settled: true, timer: true }],
  ]],
  ['navigation tracks id candidates across ownership boundaries', [
    ['idShadow', '/id-shadow', 404, true], ['idConditional', '/id-conditional', 404, true], ['idRows', '/id-rows', 404, true],
  ]],
  ['navigation waits for a route mounted in an inactive tab', [
    ['conditionalTab', '/conditional-tab', 404, true],
    ['conditionalMatch', '/conditional-match', 404, true],
    ['conditionalRows', '/conditional-rows', 404, true],
    ['conditionalNaming', '/conditional-naming', 404, true],
  ]],
  ['navigation sends its head before an unselectable conditional status', [['conditionalInactive', '/conditional-inactive', 200, false]]],
  ['navigation sends its head before an unselectable conditional tab', [['conditionalInactiveTab', '/conditional-inactive-tab', 200, false]]],
  ['navigation ignores data confined to an inactive route', [['inactiveData', '/inactive-data', 200, false]]],
  ['navigation waits for an unnamed copy of a repeated panel', [['repeatedPanel', '/repeated-panel', 404, true]]],
])('%s', async (_name, cases) => {
  if (webCompiler().cmd === 'cargo') { throw new Error('build the compiler first: cargo build -p exact-web-js'); }
  const root = resolve(import.meta.dirname, '../..'), dir = mkdtempSync(resolve(root, 'target/status-document-test-'));
  const held = new Set(), waiting = new Map(), expiredPages = new Map();
  let arrived, site, browser;
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    if (request.method === 'OPTIONS') { return new Response(null, { status: 204, headers: { 'access-control-allow-origin': '*', 'access-control-allow-methods': 'GET', 'access-control-allow-headers': '*' } }); }
    const name = new URL(request.url).pathname.slice(1);
    return new Promise(done => {
      const release = () => {
        held.delete(release);
        done(Response.json({ ready: name !== 'cachedOk', key: 'second', label: name + ' loaded', rows: name === 'repeatedPanel' ? [410, 503] : [410] }, { headers: { 'cache-control': 'no-store', 'access-control-allow-origin': '*' } }));
      };
      held.add(release);
      waiting.set(name, release);
      arrived?.(name);
    });
  } });
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Status Document Test', app: { id: 'test.status-document', name: 'Status Document Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `shape Page
  ready: bool
  key: string
  label: string
  rows: number[]

routes nav
  plain "/" render=request activate=never
  missing "/missing" render=request activate=never
  gone "/gone" render=request activate=never
  unavailable "/unavailable" render=request activate=never
  static "/static" render=request activate=never
  matched "/matched" render=request activate=never
  rows "/rows" render=request activate=never
  virtual "/virtual" render=request activate=never
  inactive "/inactive" render=request activate=never
  conditionalInactive "/conditional-inactive" render=request activate=never
  sharedStatus "/shared-status" render=request activate=never
  discardedStatus "/discarded-status" render=request activate=never
  discardedHeldStatus "/discarded-held-status" render=request activate=never
  discardedLooseStatus "/discarded-loose-status" render=request activate=never
  discardedDetachedStatus "/discarded-detached-status" render=request activate=never
  discardedClient "/discarded-client" render=request
  discardedPlain "/discarded-plain" render=request activate=never
  discardedTimerStatus "/discarded-timer-status" render=request activate=never
  discardedLateTimerStatus "/discarded-late-timer-status" render=request activate=never
  backgroundSync "/background-sync" render=request activate=never
  backgroundHeldSync "/background-held-sync" render=request activate=never
  backgroundAnswer "/background-answer" render=request activate=never
  backgroundHeldAnswer "/background-held-answer" render=request activate=never
  backgroundClient "/background-client" render=request
  idShadow "/id-shadow" render=request activate=never
  idConditional "/id-conditional" render=request activate=never
  idRows "/id-rows" render=request activate=never
  conditionalInactiveTab "/conditional-inactive-tab" render=request activate=never
  repeatedPanel "/repeated-panel" render=request activate=never
  selection "/selection" render=request activate=never
  childSelection "/child-selection" render=request activate=never
  siblingSelection "/sibling-selection" render=request activate=never
  siblingRemoval "/sibling-removal" render=request activate=never
  tabSelection "/tab-selection" render=request activate=never
  conditionalTab "/conditional-tab" render=request activate=never
  conditionalMatch "/conditional-match" render=request activate=never
  conditionalRows "/conditional-rows" render=request activate=never
  conditionalNaming "/conditional-naming" render=request activate=never
  inactiveData "/inactive-data" render=request activate=never
  panelRole "/panel-role" render=request activate=never
  panelId "/panel-id" render=request activate=never
  tabControls "/tab-controls" render=request activate=never
  cachedUnavailable "/cached-unavailable" render=cached activate=never
  cachedOk "/cached-ok" render=cached activate=never
  client "/client" render=request activate=idle

component App
  state pressed = false
  state selected = "first"
  resource page = page(top(nav).name) as shape Page else empty(key="first")
  resource status = status(top(nav).name) as shape bool
  resource mode = mode(top(nav).name) as shape string
  resource discarded = discarded(mode, top(nav).name) as shape number
  resource initialized = initialized(top(nav).name) as shape number
  action flip
    pressed = not pressed
  view
${statusView(cases.map(([name]) => name))}`);
    writeFileSync(resolve(dir, 'app.ts'), `import type { Answer } from './app.contract.d.ts';
export const appId = 'test.status-document';
export const grants = ${JSON.stringify('net.fetch ' + api.url.origin)};
// A render's store refuses writes (LLP 1048.000 D9). Shared answers let another source settle status and replace
// a discarded answer's arguments without using storage.
let finishStatus: (value: boolean) => void, initialize: (value: string) => void;
const status = new Promise<boolean>(done => { finishStatus = done; });
const mode = new Promise<string>(done => { initialize = done; });
// Adoption can carry the replacement mode; its fresh module still starts its work once.
let started = false;
export const answer: Answer = (source, args) => {
  const [name] = args;
  if (source === 'status') {
    return (name === 'sharedStatus' || String(name).startsWith('discarded') || String(name).startsWith('background') ? status : false) as never;
  }
  if (source === 'mode') { return (String(name).startsWith('discarded') ? mode : 'old') as never; }
  if (source === 'initialized') {
    if (String(name).startsWith('discarded')) { initialize('new'); }
    return 0 as never;
  }
  if (source === 'discarded') {
    const [, page] = args;
    const background = String(page).startsWith('background');
    if ((!String(page).startsWith('discarded') && !background) || started) { return 0 as never; }
    started = true;
    if (page === 'discardedTimerStatus' || page === 'discardedLateTimerStatus') {
      return new Promise(done => setTimeout(() => { finishStatus(true); done(0); }, page === 'discardedTimerStatus' ? 0 : 10_000)) as never;
    }
    if (page === 'discardedHeldStatus' || page === 'discardedLooseStatus') { setTimeout(() => {}, 10_000); }
    const request = () => fetch(${JSON.stringify(api.url.origin)} + '/' + page, { cache: 'no-store', exactHeld: !['discardedStatus', 'backgroundSync', 'backgroundAnswer'].includes(String(page)) });
    const loose = page === 'discardedLooseStatus' || page === 'discardedDetachedStatus';
    const answer = (loose ? Promise.resolve().then(request) : request()).then(() => {
      finishStatus(true);
      return 0;
    });
    if (page === 'discardedDetachedStatus' || background) {
      answer.catch(() => {});
      return (page === 'backgroundAnswer' || page === 'backgroundHeldAnswer' ? Promise.resolve(0) : 0) as never;
    }
    return answer as never;
  }
  if (String(name).startsWith('discarded') || String(name).startsWith('background')) {
    return { ready: false, key: 'first', label: name + ' loaded', rows: [] } as never;
  }
  return (async () => {
    const value = await (await fetch(${JSON.stringify(api.url.origin)} + '/' + name, { cache: 'no-store' })).json();
    if (name === 'sharedStatus') { finishStatus(true); }
    return value;
  })() as never;
};
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'status-document-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    const { pageServer, renderer } = await import('./render.mjs');
    const serve = pageServer(dist, undefined, () => {});
    site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') { return new Response(null, { status: 404 }); }
      const asset = Bun.file(resolve(dist, path.slice(1)));
      if (path.includes('.') && await asset.exists()) { return new Response(asset); }
      if (expiredPages.has(path)) { const reply = expiredPages.get(path); return new Response(reply.html, { status: reply.status, headers: { 'content-type': 'text/html' } }); }
      const reply = await serve(path, name => request.headers.get(name) ?? undefined);
      return new Response(reply.body, { status: reply.status, headers: reply.headers });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    for (const [name, path, expected, waits, options] of cases) {
      let seen = new Promise(done => { arrived = found => { if (found === name) { done(); } }; });
      const waitForData = () => {
        let bound;
        return Promise.race([seen, new Promise((_, reject) => {
          bound = setTimeout(() => reject(new Error(name + ' never asked for its data')), 10_000);
        })]).finally(() => clearTimeout(bound));
      };
      if (options?.deadline !== undefined) {
        const render = renderer(dist); render.ahead = false;
        const begun = await render.begin(path);
        if (!options.timer) { await waitForData().catch(e => { begun.dispose(); throw e; }); }
        const reply = await begun.finish(options.deadline);
        expect({ status: reply.status, settled: reply.settled }).toEqual({ status: expected, settled: options.settled ?? false });
        expect(reply.failed).toEqual([]);
        if (name.startsWith('discarded')) {
          expect(reply.html).toMatch(/data-testid="mode"[^>]*>new</);
          expect(reply.html).toMatch(/data-testid="discarded"[^>]*>answered</);
        }
        if (!options.timer) { waiting.get(name)(); waiting.delete(name); }
        if (options.recover) {
          expiredPages.set(path, reply);
          seen = new Promise(done => { arrived = found => { if (found === name) { done(); } }; });
          expect((await page.goto(site.url.origin + path, { waitUntil: 'commit' })).status()).toBe(expected);
          await waitForData();
          waiting.get(name)(); waiting.delete(name);
          await page.waitForFunction(() => document.title === 'Missing');
        }
        continue;
      }
      let headers = false;
      const navigation = page.goto(site.url.origin + path, { waitUntil: 'commit' }).then(response => { headers = true; return response; });
      navigation.catch(() => {});
      await waitForData();
      if (waits) {
        expect(headers, name + ' commits its status after the data answers').toBe(false);
      } else {
        expect((await navigation).status(), name + ' sends its head before the data answers').toBe(200);
      }
      waiting.get(name)();
      const response = await navigation;
      expect(response.status(), name).toBe(expected);
      if (expected !== 200) { expect(response.headers()['cache-control'], name).toBe('no-store'); }
      if (expected === 503) { expect(response.headers()['retry-after'], name).toBe('1'); }
      if (name === 'cachedOk') { expect(response.headers()['cache-control']).toBe('public, max-age=0, s-maxage=60'); }
      await page.locator('[data-testid="loaded"]').waitFor({ state: 'attached' });
      expect(await page.locator('[data-testid="loaded"]').textContent()).toBe(name + ' loaded');
      if (name.startsWith('discarded')) {
        expect(await page.locator('[data-testid="mode"]').textContent()).toBe('new');
        expect(await page.locator('[data-testid="discarded"]').textContent()).toBe('answered');
      }
      if (name === 'client') {
        await page.locator('[data-testid="flip"]').click();
        await page.waitForFunction(() => document.title === 'Client missing');
      }
      waiting.delete(name);
    }
  } finally {
    for (const release of held) { release(); }
    await browser?.close(); site?.stop(true); api.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

test('a JavaScript-rendered direct detail selects its retained href at boot', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/split-document-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Split Document Agent Test', app: { id: 'test.split-document', name: 'Split Document Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build
    alpha "/a" render=build

component SplitDocumentAgent
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%" position="relative" testId="navigation"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 testId=\`route-\${e.name}\`
          if e.name == "home"
            list
              link href="/a" testId="row-alpha"
                text "Alpha"
          if e.name == "alpha"
            text "Alpha detail"
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'split-document-agent-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path === '/a' ? 'a/index.html' : path.slice(1)));
      // (the agent asks a page's /exact.json, a dev envelope this build doesn't write)
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', url: new URL('a', server.url).href, size: [1280, 844] });
    const state = await browser.state();
    expect(state.navigation).toMatchObject({ url: '/a', route: '1', stack: ['0', '1'] });
    expect(await browser.carrier.evaluate(`(() => ({
      list: document.querySelector('[data-testid="route-home"]').getAttribute('data-exact-split'),
      detail: document.querySelector('[data-testid="route-alpha"]').getAttribute('data-exact-split'),
      selected: document.querySelector('[data-testid="row-alpha"]').hasAttribute('data-exact-split-row'),
    }))()`)).toEqual({ list: 'list', detail: 'detail', selected: true });
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 30000);

// @ref LLP 1075.003 §9.14, LLP 1038 D5 — a `render=build` page holds every tab panel, an
// unselected tab's route in it left unbuilt. The boot that adopts it builds every panel over what was rendered, so
// none waits on that page, and builds that route in the commit that first selects its tab; each tab's presses work.
test('an adopted page builds every tab panel over the rendered ones, and an unselected tab\'s route when it is first selected', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/tabs-document-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Tabs Document Agent Test', app: { id: 'test.tabs-document', name: 'Tabs Document Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  tab a "/" render=build
  tab b "/b"

component TabsDocument
  state n = 0
  action pick(name: string)
    nav = select(nav, name)
  action bump
    n = n + 1
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column"
      column flex=1 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=\`panel-\${t.name}\` testId=\`panel-\${t.name}\` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=\`\${e.id}\` position="absolute" inset=0
                button press=bump testId=\`bump-\${e.name}\`
                  text \`\${e.name} \${n}\`
      row role="tablist"
        button role="tab" aria-controls="panel-a" aria-selected=(nav.tab == "a") press=pick("a") testId="tab-a"
          text "A"
        button role="tab" aria-controls="panel-b" aria-selected=(nav.tab == "b") press=pick("b") testId="tab-b"
          text "B"
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'tabs-document-agent-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    const html = readFileSync(resolve(dist, 'index.html'), 'utf8');
    const rendered = id => html.includes(`data-testid="${id}"`);
    expect([rendered('bump-a'), rendered('panel-b'), rendered('bump-b'), /\sdata-exact-unbuilt(?=[\s>=])/.test(html)]).toEqual([true, true, false, true]);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
      // (the agent asks a page's /exact.json, a dev envelope this build doesn't write)
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', url: server.url.href, size: [420, 900] });
    expect(await browser.carrier.evaluate('exact.journal.some(l => l.endsWith("adopted the document"))')).toBe(true);
    const panels = async () => Object.fromEntries((await browser.tree()).nodes.filter(n => n.props.accessibilityRole === 'tabpanel').map(n => [n.props.testId, !!n.unopened]));
    // The routes still unbuilt, and whether the other tab's button is in the document.
    const tabB = () => browser.carrier.evaluate('[document.querySelectorAll("[data-exact-unbuilt]").length, !!document.querySelector(\'[data-testid="bump-b"]\')]');
    expect([await panels(), await tabB()]).toEqual([{ 'panel-a': false, 'panel-b': false }, [1, false]]);
    await browser.tap('bump-a');
    // A commit that selects no tab builds none.
    expect([(await browser.state()).slots, await tabB()]).toMatchObject([{ n: 1 }, [1, false]]);
    await browser.tap('tab-b');
    expect(await tabB()).toEqual([0, true]);
    await browser.tap('bump-b');
    expect((await browser.state()).slots).toMatchObject({ n: 2 });
    expect(await panels()).toEqual({ 'panel-a': false, 'panel-b': false });
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 30000);

// LLP 1048.000 D6 — a page adopts only at its own location: a static host's fallback to `/` serves another location's
// document, which the launch would otherwise adopt with that location's text and elements.
test('a page served at another location renders fresh', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/unclaimed-document-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Unclaimed Document Agent Test', app: { id: 'test.unclaimed-document', name: 'Unclaimed Document Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build
  other "/other"

component UnclaimedDocument
  view
    column testId="page"
      if top(nav).name == "home"
        text "first" testId="first"
        text "second" testId="second"
        text "third" testId="third"
      if top(nav).name == "other"
        text "only" testId="only"
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'unclaimed-document-agent-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    expect(readFileSync(resolve(dist, 'index.html'), 'utf8')).toContain('data-testid="third"');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      // `/other` is served the page rendered for `/`, as a static host falls back to it
      const file = Bun.file(resolve(dist, path === '/' || path === '/other' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', url: new URL('other', server.url).href, size: [420, 900] });
    expect((await browser.state()).navigation).toMatchObject({ url: '/other' });
    const shown = await browser.carrier.evaluate(`[...document.querySelectorAll('[data-testid="page"] [data-testid]')].map(e => e.dataset.testid + ' ' + e.textContent)`);
    const journal = await browser.carrier.evaluate('exact.journal.filter(l => / document: | adopted the document$/.test(l)).map(l => l.slice(l.indexOf(" ") + 1))');
    expect([shown, journal]).toEqual([['only only'], ['document: rendered at /, not /other; rendering fresh']]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 30000);

// LLP 1048.000 D6, D11 — one URL per page: a static host that gives a directory's page at `/item/` (it redirects `/item`
// there) serves the page of `/item`, which the runtime adopts and boots at `/item`, the browser's query and fragment kept.
test('a page served with a trailing slash is adopted at its own location', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/slash-document-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Slash Document Agent Test', app: { id: 'test.slash-document', name: 'Slash Document Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/" render=build
    item "/item" render=build

component SlashDocument
  view
    main navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text e.name testId=\`name-\${e.name}\`
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'slash-document-agent-test', '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dist, path.endsWith('/') ? `.${path}index.html` : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', url: new URL('item/?q=1#part', server.url).href, size: [420, 900] });
    const journal = await browser.carrier.evaluate('exact.journal.filter(l => / document: | adopted the document$/.test(l)).map(l => l.slice(l.indexOf(" ") + 1))');
    const here = await browser.carrier.evaluate('location.pathname + location.hash');
    expect([journal, (await browser.state()).navigation.url, here]).toEqual([['adopted the document'], '/item?q=1#part', '/item#part']);
    expect(await browser.carrier.evaluate(`document.querySelector('[data-testid="name-item"]')?.textContent`)).toBe('item');
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 30000);

// LLP 1153 D8 — a flowed paragraph's runs are held off the page while its fragments paint (flow.js), so the tree
// gives them their paragraph's route flags: hidden under a pushed route, inactive under a sheet.
test('a flowed paragraph\'s runs keep their route\'s flags', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/flow-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Flow Agent Test', app: { id: 'test.flow-agent', name: 'Flow Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/"
    detail "/detail"
    sheet "/sheet"

component FlowAgent
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` position="absolute" inset=0 navigationPresentation=(e.name == "sheet" ? "modal" : "auto")
          if e.name == "home"
            box display="block" position="relative" width=300 height=160
              text width=300 height=160 testId="prose"
                text "Words that flow around a square, " testId="run-a"
                text "and more words after them." testId="run-b"
              box position="absolute" left=0 top=0 width=60 height=60 wrap-flow="both"
            button press=open("/detail") testId="open-detail"
              text "Detail"
            button press=open("/sheet") testId="open-sheet"
              text "Sheet"
          else
            button press=back testId=\`back-\${e.name}\`
              text "Back"
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'flow-agent-test', '--out', resolve(dir, 'dist'), '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(resolve(dir, 'dist', path.includes('.') ? path.slice(1) : 'index.html'));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', url: server.url.href, size: [420, 900] });
    const flowed = () => browser.carrier.evaluate('!!document.querySelector(\'[data-testid="prose"] > [data-flow-fragment]\') && !document.querySelector(\'[data-testid="run-a"]\')?.isConnected');
    // The first layout read awaits `exact.flowSettle()` and inspects detached flowed inline runs without stale errors.
    const initialTree = await browser.tree();
    const proseId = initialTree.nodes.find((n) => n.props.testId === 'prose').id;
    const runAId = initialTree.nodes.find((n) => n.props.testId === 'run-a').id;
    const runBId = initialTree.nodes.find((n) => n.props.testId === 'run-b').id;
    expect(await flowed()).toBe(true);
    const runALayout = await browser.layout(runAId);
    expect(runALayout.error).toBeUndefined();
    expect(runALayout.node.id).toBe(runAId);
    expect(runALayout.node.parent).toBe(proseId);
    expect(runALayout.node.space.viewport.w).toBeGreaterThan(0);
    expect(runALayout.node.space.viewport.h).toBeGreaterThan(0);
    expect(runALayout.node.space.baseline).toBeGreaterThan(0);
    expect(runALayout.node.visible).toEqual({ hidden: false, inert: false, inViewport: true, clipped: false });
    expect(runALayout.node.browser.font_size).toMatch(/px$/);
    const batchRuns = await browser.carrier.evaluate('exact.agentSettled({ op: "layout", targets: ["run-a", "run-b"] })');
    expect(batchRuns.details.map((d) => [d.id, d.error ?? null, d.space.viewport.w > 0, d.visible.hidden])).toEqual([
      [runAId, null, true, false],
      [runBId, null, true, false],
    ]);
    const runs = async () => {
      const { nodes } = await browser.tree();
      return ['run-a', 'run-b'].map((id) => nodes.find((n) => n.props.testId === id)).map((n) => [!!n.inactive, !!n.hidden]);
    };
    expect(await runs()).toEqual([[false, false], [false, false]]);
    await browser.tap('open-detail');
    await browser.clock('settle');
    expect(await flowed()).toBe(true);
    expect(await runs()).toEqual([[true, true], [true, true]]);
    await browser.tap('back-detail');
    await browser.clock('settle');
    await browser.tap('open-sheet');
    await browser.clock('settle');
    expect(await flowed()).toBe(true);
    expect(await runs()).toEqual([[true, false], [true, false]]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

for (const render of ['none', 'js']) for (const literal of [false, true]) {
  test(`${render} navigation preserves ${literal ? 'literal' : 'bound'} inert on its tabs`, async () => {
    if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/inert-tabs-test-'));
    let browser, server;
    try {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Inert Tabs', app: { id: 'test.inert-tabs', name: 'Inert Tabs' }, host: { web: {} } }));
      writeFileSync(resolve(dir, 'app.contract'), `routes nav
  tab a "/" render=build
  tab b "/b"

component InertTabs
  state covered = false
  action cover
    covered = not covered
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=\`\${top(nav).id}\` width="100%" height="100%" display="flex" flex-direction="column"
      column flex=1 position="relative"
        for tab in nav.tabs key=tab.name
          column role="tabpanel" id=\`panel-\${tab.name}\` position="absolute" inset=0
            for entry in tab.stack key=entry.id
              column navigationKey=\`\${entry.id}\` position="absolute" inset=0
                text entry.name
      row role="tablist" appearance="none" inert=${literal ? 'true' : 'covered'} testId="tabs"
        button role="tab" aria-controls="panel-a" aria-selected=(nav.tab == "a") press=pick("a") testId="tab-a"
          text "A"
        button role="tab" aria-controls="panel-b" aria-selected=(nav.tab == "b") press=pick("b") testId="tab-b"
          text "B"
      button press=cover testId="cover"
        text "Toggle cover"
`);
      const dist = resolve(dir, 'dist');
      const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'inert-tabs-test', '--out', dist, '--render', render], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
      });
      const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
      expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
      server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
        const path = new URL(req.url).pathname;
        const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
        return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
      } });
      browser = await open({ host: 'web', url: server.url.href, size: [420, 900] });
      if (render === 'js') expect(await browser.carrier.evaluate('exact.journal.some(l => l.endsWith("adopted the document"))')).toBe(true);
      await browser.tap('cover');
      expect(await browser.carrier.evaluate('document.querySelector("[data-testid=tabs]").inert')).toBe(true);
      const { x, y } = await browser.carrier.evaluate('(()=>{const r=document.querySelector("[data-testid=tab-b]").getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2}})()');
      await browser.carrier.call('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
      await browser.carrier.call('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 });
      await browser.clock('settle');
      expect((await browser.state()).navigation.url).toBe('/');
      await expect(browser.tap('tab-b')).rejects.toThrow(/hidden or inert/);
      await browser.tap('cover');
      expect(await browser.carrier.evaluate('document.querySelector("[data-testid=tabs]").inert')).toBe(literal);
      if (!literal) {
        await browser.tap('tab-b');
        expect((await browser.state()).navigation.url).toBe('/b');
      }
    } finally {
      await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
    }
  }, 30000);
}

test('Rust-rendered spinners follow parent display after adoption without a position binding', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/progress-document-agent-test-'));
  let browser, server;
  try {
    const source = resolve(dir, 'app.contract'), dist = resolve(dir, 'dist');
    writeFileSync(source, `routes nav
  home "/" render=build

component ProgressDocument
  state grid = false
  action toggle
    grid = not grid
  view
    column
      button "Toggle" testId="toggle" press=toggle width=100 height=24
      box display=(grid ? "grid" : "block") width=240 height=40
        progress testId="spinner"
      box display=(grid ? "grid" : "block") justify-items="center" width=240 height=40
        progress testId="sized" width=20 height=20
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'caltrain', '--contract', source, '--out', dist, '--render', 'rust'], {
      cwd: root, env: process.env, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    expect(readFileSync(resolve(dist, 'index.html'), 'utf8')).toContain('justify-self:start;');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await open({ host: 'web', url: server.url.href });
    expect(await browser.carrier.evaluate(`globalThis.exact.journal.some(l => l.endsWith('adopted the document'))`)).toBe(true);
    const frames = () => browser.carrier.evaluate(`['spinner','sized'].map(id => {
      const e = document.querySelector('[data-testid="'+id+'"]'), r = e.getBoundingClientRect(), p = e.parentElement.getBoundingClientRect();
      return { x: r.x - p.x, width: r.width };
    })`);
    // A block parent's `justify-items: center` centres the sized one, as the kernel's block layout does.
    expect(await frames()).toEqual([{ x: 0, width: 20 }, { x: 110, width: 20 }]);
    await browser.tap('toggle');
    expect(await frames()).toEqual([{ x: 0, width: 240 }, { x: 110, width: 20 }]);
    await browser.tap('toggle');
    expect(await frames()).toEqual([{ x: 0, width: 20 }, { x: 110, width: 20 }]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 180000);
