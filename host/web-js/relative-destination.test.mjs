import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { basename, join, resolve } from 'node:path';
import { Readable } from 'node:stream';
import { createApp } from '../../game/new.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { spawnOwned, stopAll } from '../../scripts/test-children.mjs';
import { generationOf, withGenerationBase } from '../web/generations.mjs';
import { serveBuildTree, serveStatic } from '../web/serve.mjs';
import { cleanURL, leavesApp, linkDestination, writeLinkHref } from '../web/navigation/urls.js';
import { createDocument } from './dom.js';
import { renderer, sitePages } from './render.mjs';
import { mountedHref } from './route-pattern.js';

const root = resolve(import.meta.dir, '../..');
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(root, 'target'));
const renderBin = join(target, 'host-dev', process.platform === 'win32' ? 'caltrain-render.exe' : 'caltrain-render');
const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);
const wasmBuildTimeoutMs = 900_000;

// LLP 1038 §3 resolves dot segments from the app root.
const destinations = [
  ['about', 'about', '/about', 'about'],
  ['guide', 'guide/7', '/guide/7', 'guide'],
  ['dot', './about', '/about', 'about'],
  ['up', '../x', '/x', 'destination'],
];
const references = [
  ['fragment', '#help'], ['query', '?tab=b'], ['root', '/about'],
  ['https', 'https://example.invalid/guide'], ['mail', 'mailto:a@example.invalid'],
  ['tel', 'tel:+15550100'], ['network', '//example.invalid/guide'],
];
const schemeLinks = [
  ['https-frag', 'https:#help'],
  ['http-path', 'http:docs.example/help'],
  ['https-path', 'https:/docs.example/help'],
  ['slash-backslash', '/\\docs.example/guide'],
];
const refused = ['refused', 'javascript:alert(1)'];
const links = [...destinations, ...references, ...schemeLinks, refused];
const literal = JSON.stringify;

const fixture = `routes nav
  home "/" render=build activate=idle
    deep "/guide/3" render=build activate=idle
    guide "/guide/:id"
    about "/about" render=build activate=idle
    destination "/x" render=build activate=idle
    large "/large" render=request activate=interaction
  notfound

component App
${links.map(([key, href]) => `  state href_${key} = ${literal(href)}`).join('\n')}
  state markdown = ${literal([
    ...links.filter(([key]) => key !== 'refused').map(([key, href]) => `[md-${key}](${href})`),
    '[md-nbsp](<\u00a0#help>)',
    '[md-space-frag](< #help>)',
    '[md-nbsp-slashes](<\u00a0//guide/7>)',
  ].join(' '))}
  action follow(url: string)
    nav = go(nav, url)
  action advance
    nav = go(nav, "/guide/7?tab=a")
  action revise
    nav = replace(nav, "/guide/7?tab=c")
  action returnHome
    nav = back(nav)
  action changeHref
    href_fragment = href_fragment == "#help" ? "/x" : href_fragment == "/x" ? "#other" : href_fragment == "#other" ? "" : href_fragment == "" ? "#last" : "javascript:alert(1)"
  view
    main navigationKey=\`\${top(nav).id}\` navigate=follow
      column
        link href="#help" testId="kept-fragment"
          text "Kept fragment"
        link href="?tab=b" testId="kept-query"
          text "Kept query"
        link href=href_fragment testId="kept-bound"
          text "Kept bound"
        button "Advance" press=advance testId="advance"
        button "Revise" press=revise testId="revise"
        button "Back" press=returnHome testId="back"
        button "Change href" press=changeHref testId="change-href"
        text "Kept target" id="help"
        svg width=16 height=16
          rect id="square" testId="square" width=8 height=8
          use href="#square" testId="use"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationSplit="split"
          text e.url testId=\`page-\${e.name}\`
          if e.id == top(nav).id && (e.name == "deep" || e.name == "home")
${links.map(([key, href]) => `            link href=${literal(href)} testId="static-${key}"
              text "static-${key}"
            link href=href_${key} testId="bound-${key}"
              text "bound-${key}"`).join('\n')}
            text
${links.filter(([key]) => key !== 'refused').map(([key, href]) => `              text "run-${key}" href=${literal(href)} testId="run-${key}"
              text " "`).join('\n')}
            link href=" #help" testId="static-space-frag"
              text "static-space-frag"
            link href=${literal('\u00a0//guide/7')} testId="static-nbsp-slashes"
              text "static-nbsp-slashes"
            text markdown markup="markdown" testId="markdown"
            list testId="fragment-list"
              link href="#help" testId="row-fragment"
                text "Row fragment"
`;

test('relative destinations use the app root without turning a path into an authority', () => {
  for (const [base, prefix] of [['/', ''], ['/app/', '/app']]) {
    for (const [, href, expected] of destinations) expect(mountedHref(href, base)).toBe(prefix + expected);
    expect(mountedHref('./about?tab=b#help', base)).toBe(prefix + '/about?tab=b#help');
  }
  expect(mountedHref('a/..//other.invalid', '/')).toBe('/.//other.invalid');
  for (const href of [' /./about ', ' #help ', ' ?tab=b ', ' ht\ttps://example.invalid ', '/\\docs.example/guide', '\\\\example.invalid\\guide']) {
    expect(mountedHref(href, '/')).toBe(href);
  }
  expect(cleanURL(' \t\n#he\tlp\r ')).toBe('#help');
  expect(leavesApp(mountedHref('\u00a0//guide/7', '/'))).toBe(false);
  expect(leavesApp(mountedHref('\u00a0https://example.invalid/guide', '/'))).toBe(false);
  expect(leavesApp(' //example.invalid/guide')).toBe(true);
  expect(leavesApp('ht\ttps://example.invalid/guide')).toBe(true);
  for (const href of ['https:#help', 'HTTPS:#help', 'https:/about', 'https:guide/7', 'https:?tab=b']) {
    expect(leavesApp(href, 'https:'), href).toBe(false);
  }
  expect(leavesApp('HTTP:docs.example/help', 'https:')).toBe(true);
  expect(leavesApp('HTTP:docs.example/help', undefined)).toBe(true);
  expect(leavesApp('https:/docs.example/help', 'http:')).toBe(true);
  expect(leavesApp('https:/docs.example/help', undefined)).toBe(true);
  expect(leavesApp('https:#help', 'http:')).toBe(false);
  expect(leavesApp('https:#help', undefined)).toBe(false);
  expect(leavesApp('http:?tab=b', undefined)).toBe(false);
  const padded = 'https://example.invalid/?' + ' '.repeat(32_768) + 'x';
  expect(cleanURL(' \x00' + padded + '\r\n ')).toBe(padded);
  expect(mountedHref(padded, '/')).toBe(padded);
  expect(leavesApp(padded)).toBe(true);
});

test('writeLinkHref validates scheme-dependent literals against document.baseURI and linkDestination returns null on invalid URLs', () => {
  const prevDoc = Object.getOwnPropertyDescriptor(globalThis, 'document');
  const prevLoc = Object.getOwnPropertyDescriptor(globalThis, 'location');
  try {
    for (const [base, kept] of [['http://127.0.0.1/', null], ['https://site.invalid/', 'https:#help']]) {
      const doc = createDocument();
      doc.baseURI = base;
      Object.defineProperty(globalThis, 'document', { configurable: true, value: doc });
      Object.defineProperty(globalThis, 'location', { configurable: true, value: new URL(base) });
      const created = doc.createElement('a');
      writeLinkHref(created, 'https:#help', 'https:#help');
      expect(created.getAttribute('href'), `create on ${base}`).toBe(kept);
      const adopted = doc.createElement('a');
      adopted.setAttribute('href', 'https:#help');
      writeLinkHref(adopted, 'https:#help', 'https:#help');
      expect(adopted.getAttribute('href'), `adopt on ${base}`).toBe(kept);
      if (kept === null) {
        const bad = doc.createElement('a');
        Object.defineProperty(bad, 'href', { value: 'https:#help' });
        expect(linkDestination(bad, '/')).toBeNull();
      }
    }
  } finally {
    if (prevDoc) Object.defineProperty(globalThis, 'document', prevDoc);
    else delete globalThis.document;
    if (prevLoc) Object.defineProperty(globalThis, 'location', prevLoc);
    else delete globalThis.location;
  }
});

test('a srcdoc link keeps its authored reference when the address has no path', () => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'location');
  Object.defineProperty(globalThis, 'location', {
    configurable: true, value: new URL('about:srcdoc'),
  });
  try {
    const anchor = createDocument().createElement('a');
    writeLinkHref(anchor, ' #help', '#help');
    expect(anchor.getAttribute('href')).toBe(' #help');
    expect(anchor.getAttribute('data-exact-href')).toBe(' #help');
    Object.defineProperty(anchor, 'href', { value: 'https://parent.invalid/frame#help' });
    expect(linkDestination(anchor, '/shown').href).toBe(anchor.href);
  } finally {
    if (previous) Object.defineProperty(globalThis, 'location', previous);
    else delete globalThis.location;
  }
});

mkdirSync(join(root, 'target'), { recursive: true });
const workspace = mkdtempSync(join(root, 'target/relative-destination-'));
afterAll(async () => {
  await stopAll();
  rmSync(workspace, { recursive: true, force: true });
});

async function run(command, args, env = process.env, timeout = 600_000) {
  const child = spawnOwned(command, args, { cwd: root, env, stdio: ['ignore', 'pipe', 'pipe'], timeout });
  const exited = new Promise((ok, no) => {
    child.once('exit', ok);
    child.once('error', no);
  }).finally(() => child.stop(1_000));
  const [status, stdout, stderr] = await Promise.all([
    exited, new Response(Readable.toWeb(child.stdout)).text(), new Response(Readable.toWeb(child.stderr)).text(),
  ]);
  return { status, stdout, stderr };
}

async function build(dir, dist, args) {
  return run(process.execPath, ['host/web/build.mjs', dir, ...args], {
    ...process.env, CARGO_TARGET_DIR: target, EXACT_WEB_DIST: dist,
  }, args.includes('--wasm') ? wasmBuildTimeoutMs : undefined);
}

const noRoutes = `component App
  view
    column
      link href="#help" testId="kept-fragment"
        text "Help"
      link href="?tab=b" testId="kept-query"
        text "Tab b"
      text "Help section" id="help"
`;

const tabs = `routes nav
  tab home "/"
  tab second "/b"

component App
  action selectSecond
    nav = select(nav, "second")
  view
    main navigationKey=\`\${top(nav).id}\`
      row role="tablist"
        button "Home" role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home")
        button "Second" role="tab" aria-controls="panel-second" aria-selected=(nav.tab == "second") press=selectSecond testId="second"
      for t in nav.tabs key=t.name
        column role="tabpanel" id=\`panel-\${t.name}\`
          for e in t.stack key=e.id
            column navigationKey=\`\${e.id}\`
              if e.name == "second"
                Second()
              else
                text "Home"

component Second
  state ticks = 0
  action tick
    ticks = ticks + 1
  task ticker when true
    every(1000, tick)
  view
    column
      link href="#help" testId="tab-fragment"
        text "Help"
      text "[Query](?tab=b)" markup="markdown"
      text "Help section" id="help"
`;

function writeFixture(dir, base, source = fixture) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'app.json'), literal({
    name: 'Relative destinations',
    app: { id: 'com.exact.caltrain', name: 'Relative destinations', origin: 'https://site.invalid' },
    host: { web: { base } },
  }));
  writeFileSync(join(dir, 'app.contract'), source);
}

function anchorAttrs(html) {
  return [...html.matchAll(/<a\b[^>]*>/g)].map(([a]) => [
    / href="([^"]*)"/.exec(a)?.[1] ?? null,
    / target="([^"]*)"/.exec(a)?.[1] ?? null,
    / rel="([^"]*)"/.exec(a)?.[1] ?? null,
    / data-exact-href="([^"]*)"/.exec(a)?.[1] ?? null,
  ]);
}

const rootDist = join(workspace, 'js-root'), mountDist = join(workspace, 'js-mount');
const wasmDist = join(workspace, 'wasm');
const jsUnrouted = join(workspace, 'js-unrouted'), wasmUnrouted = join(workspace, 'wasm-unrouted');
const jsTabs = join(workspace, 'js-tabs');
const builds = [
  { dist: rootDist, base: '/', route: '/guide/3', name: 'deep' },
  { dist: mountDist, base: '/app/', route: '/guide/3', name: 'deep' },
  { dist: rootDist, base: '/', route: '/', name: 'home', generation: true },
  { dist: rootDist, base: '/', route: '/guide/3', name: 'deep', generation: true },
];

async function withPage(engine, config, check) {
  const { dist, generation, wasm, https } = config;
  const dir = generation && !wasm ? dist : mkdtempSync(join(workspace, 'served-'));
  if (dir !== dist) {
    cpSync(dist, dir, { recursive: true });
    if (!generation) rmSync(join(dir, '.exact-build.json'));
  }
  const wasmPrefix = wasm && generation ? `/.exact/gen/${generationOf(dist)}/` : null;
  if (wasmPrefix) {
    const index = join(dir, 'index.html');
    writeFileSync(index, withGenerationBase(readFileSync(index, 'utf8'), generationOf(dist)));
  }
  const serve = wasm ? serveStatic : serveBuildTree;
  const server = createServer((req, res) => {
    if (wasmPrefix && req.url.startsWith(wasmPrefix)) req.url = req.url.slice(wasmPrefix.length - 1);
    serve(dir, req, res).catch(error => res.destroy(error));
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const localOrigin = `http://127.0.0.1:${server.address().port}`;
  const origin = https ? 'https://site.invalid' : localOrigin;
  const browser = await suiteBrowser(engine);
  const context = await browser.newContext();
  if (https) {
    await context.route('https://site.invalid/**', async route => {
      const request = route.request();
      const url = new URL(request.url());
      const reply = await fetch(localOrigin + url.pathname + url.search, {
        headers: { accept: request.headers().accept ?? '*/*' },
      });
      const headers = Object.fromEntries(reply.headers.entries());
      await route.fulfill({ status: reply.status, headers, body: Buffer.from(await reply.arrayBuffer()) });
    });
  }
  try {
    await check(context, origin);
  } finally {
    await context.close();
    server.closeAllConnections();
    await new Promise(ok => server.close(ok));
    if (dir !== dist) rmSync(dir, { recursive: true, force: true });
  }
}

async function verifyLinks(engine, config) {
  const { dist, base, route, name, generation } = config;
  const prefix = base.slice(0, -1), start = prefix + route;
  await withPage(engine, config, async (context, origin) => {
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(origin + start);
    await page.waitForFunction(() => !!globalThis.exact?.ready);
    await page.evaluate(() => exact.ready.then ? exact.ready.then(() => true) : true);
    await page.getByTestId(`page-${name}`).waitFor();
    expect(await page.evaluate(() => document.baseURI)).toBe(
      origin + base + (generation ? `.exact/gen/${generationOf(dist)}/` : ''),
    );
    const link = (group, key) => group === 'md'
      ? page.getByTestId('markdown').getByRole('link', { name: `md-${key}`, exact: true })
      : page.getByTestId(`${group}-${key}`);
    const exactHrefs = await page.locator('#exact-root a').evaluateAll(nodes =>
      nodes.map(a => [a.textContent, a.getAttribute('href'), a.href, a.getAttribute('target'), a.getAttribute('rel'), a.dataset.exactHref]));
    const byName = new Map(exactHrefs.map(([name, ...attrs]) => [name, attrs]));
    const groups = ['static', 'bound', 'run', 'md'];
    for (const group of groups) {
      for (const [key, , destination] of destinations) {
        expect(byName.get(`${group}-${key}`), `${start} ${group}-${key}`).toEqual([prefix + destination, origin + prefix + destination, null, null, undefined]);
      }
      for (const [key, href] of references) {
        const pageRelative = key === 'fragment' || key === 'query';
        const attr = pageRelative ? start + href : key === 'root' ? prefix + href : href;
        const observed = byName.get(`${group}-${key}`);
        expect(observed?.[0], `${start} ${group}-${key}`).toBe(attr);
        expect(observed?.[4]).toBe(pageRelative ? href : undefined);
        if (pageRelative) expect(observed?.slice(1, 4)).toEqual([origin + attr, null, null]);
      }
      for (const key of ['https', 'network']) {
        expect(byName.get(`${group}-${key}`)?.slice(2, 4), `${start} ${group}-${key} target/rel`).toEqual(['_blank', 'external noopener']);
      }
    }
    expect(byName.get('md-nbsp'), `${start} md-nbsp`).toEqual([prefix + '/%C2%A0#help', origin + prefix + '/%C2%A0#help', null, null, undefined]);
    for (const label of ['md-space-frag', 'static-space-frag'])
      expect(byName.get(label), `${start} ${label}`).toEqual([start + '#help', origin + start + '#help', null, null, ' #help']);
    for (const group of ['static', 'bound']) expect(await link(group, 'refused').getAttribute('href')).toBeNull();
    const row = page.getByTestId('row-fragment');
    expect(await addressOf(row)).toEqual([start + '#help', origin + start + '#help', '#help']);
    const square = await page.getByTestId('square').getAttribute('id');
    expect(await page.getByTestId('use').evaluate(el => [el.getAttribute('href'), el.dataset.exactHref])).toEqual(['#' + square, undefined]);

    await page.evaluate(() => { globalThis.testDocument = true; });
    const sameTabPopups = [];
    context.on('page', p => sameTabPopups.push(p));
    for (const anchor of [link('md', 'space-frag'), link('static', 'space-frag'), row]) {
      await anchor.click();
      await page.waitForURL(origin + start + '#help');
      expect(await page.evaluate(() => globalThis.testDocument)).toBe(true);
      expect(sameTabPopups).toEqual([]);
      await page.goBack();
      await page.waitForURL(origin + start);
      await page.getByTestId(`page-${name}`).waitFor();
    }
    for (const [i, [key, , path, routeName]] of destinations.entries()) {
      const anchor = link(groups[i], key), to = origin + prefix + path;
      const [popup] = await Promise.all([
        context.waitForEvent('page', { timeout: 10_000 }),
        anchor.click({ modifiers: ['ControlOrMeta'] }),
      ]);
      await popup.waitForURL(to, { timeout: 10_000 });
      await popup.getByTestId(`page-${routeName}`).waitFor({ timeout: 10_000 });
      await popup.close();
      sameTabPopups.length = 0;
      expect(page.url()).toBe(origin + start);

      await anchor.click();
      await page.waitForURL(to);
      const destination = page.getByTestId(`page-${routeName}`);
      await destination.waitFor();
      expect(await destination.textContent()).toBe(path);
      expect(await page.evaluate(() => globalThis.testDocument)).toBe(true);
      await page.goBack();
      await page.waitForURL(origin + start);
      await page.getByTestId(`page-${name}`).waitFor();
    }
    // Navigating away and back within the app exercises live creation of `https:#help` on an HTTP page; clicking it
    // and an injected invalid anchor must not throw `Invalid URL` in either navigation capture handler.
    await link('static', 'about').click();
    await page.waitForURL(origin + prefix + '/about');
    await link('static', 'https-frag').waitFor({ state: 'detached' });
    await page.goBack();
    await page.waitForURL(origin + start);
    await page.getByTestId(`page-${name}`).waitFor();
    expect(await page.evaluate(() => globalThis.testDocument)).toBe(true);
    for (const group of ['static', 'bound', 'run']) {
      const anchor = link(group, 'https-frag');
      expect(await anchor.getAttribute('href'), `${start} live ${group}-https-frag`).toBeNull();
      await anchor.click();
    }
    await page.getByTestId('kept-query').evaluate(kept => {
      const bad = document.createElement('a');
      bad.setAttribute('href', 'https:#help');
      bad.textContent = 'Injected bad scheme';
      // Bubble preventDefault runs after both capture handlers (`routes.js` and `router.js`) and stops Chromium from leaving for about:blank#blocked.
      bad.addEventListener('click', ev => ev.preventDefault());
      kept.after(bad);
    });
    await page.getByText('Injected bad scheme', { exact: true }).click();
    expect(errors).toEqual([]);

    await link('md', 'nbsp-slashes').click();
    await page.waitForURL(origin + prefix + '/%C2%A0//guide/7');
    expect(sameTabPopups).toEqual([]);
    expect(errors).toEqual([]);
    for (const group of groups) {
      expect(byName.get(`${group}-https-path`), `${start} ${group}-https-path`).toEqual(
        ['https:/docs.example/help', 'https://docs.example/help', '_blank', 'external noopener', undefined],
      );
      expect(byName.get(`${group}-http-path`)?.slice(2, 4), `${start} ${group}-http-path target/rel`).toEqual([null, null]);
      expect(byName.get(`${group}-https-frag`)?.[0] ?? null, `${start} ${group}-https-frag stripped on http`).toBeNull();
      const sb = byName.get(`${group}-slash-backslash`);
      if (prefix) {
        expect(sb, `${start} ${group}-slash-backslash`).toEqual([prefix + '//docs.example/guide', origin + prefix + '//docs.example/guide', null, null, undefined]);
      } else {
        expect(sb, `${start} ${group}-slash-backslash`).toEqual(['/\\docs.example/guide', 'http://docs.example/guide', '_blank', 'external noopener', undefined]);
      }
    }
    for (const label of ['md-nbsp-slashes', 'static-nbsp-slashes']) {
      expect(byName.get(label), `${start} ${label}`).toEqual([prefix + '/%C2%A0//guide/7', origin + prefix + '/%C2%A0//guide/7', null, null, undefined]);
    }
  });
}

const addressOf = locator => locator.evaluate(a => [a.getAttribute('href'), a.href, a.dataset.exactHref]);

async function browserFallback(engine, config, route) {
  await withPage(engine, config, async (context, origin) => {
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const start = origin + route + '?tab=a';
    for (const [id, authored, expected, sameDocument] of [
      ['kept-fragment', '#help', start + '#help', true],
      ['kept-query', '?tab=b', origin + route + '?tab=b', false],
    ]) {
      await page.goto(start);
      const link = page.getByTestId(id);
      await link.waitFor();
      await page.waitForFunction(() => !!globalThis.exact?.ready);
      await page.evaluate(() => { globalThis.testDocument = true; });
      const written = await addressOf(link);
      const [popup] = await Promise.all([
        context.waitForEvent('page', { timeout: 10_000 }),
        link.click({ modifiers: ['ControlOrMeta'] }),
      ]);
      await popup.waitForLoadState('domcontentloaded');
      const opened = popup.url();
      await popup.close();
      await Promise.all([page.waitForEvent('framenavigated'), link.click()]);
      expect(written).toEqual([expected.slice(origin.length), expected, authored]);
      expect(opened).toBe(expected);
      expect(page.url()).toBe(expected);
      expect(await page.evaluate(() => globalThis.testDocument === true)).toBe(sameDocument);
    }
    if (config.dist === jsUnrouted || config.dist === wasmUnrouted) {
      await page.evaluate(() => history.pushState(null, '', '/other?tab=c'));
      expect(await addressOf(page.getByTestId('kept-fragment'))).toEqual(['/other?tab=c#help', origin + '/other?tab=c#help', '#help']);
      await page.goBack();
      expect(await addressOf(page.getByTestId('kept-fragment'))).toEqual([route + '?tab=b#help', origin + route + '?tab=b#help', '#help']);
    }
  });
}

async function updatesLinks(engine, config) {
  await withPage(engine, config, async (context, origin) => {
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const prefix = config.base.slice(0, -1), start = prefix + '/';
    await page.goto(origin + start);
    const fragment = page.getByTestId('kept-fragment'), query = page.getByTestId('kept-query'), bound = page.getByTestId('kept-bound');
    await fragment.evaluate(a => { globalThis.keptFragment = a; });
    const read = async (path, search) => {
      await page.waitForURL(origin + path + search);
      expect(await fragment.evaluate(a => a === globalThis.keptFragment)).toBe(true);
      expect(await addressOf(fragment)).toEqual([path + search + '#help', origin + path + search + '#help', '#help']);
      expect(await addressOf(query)).toEqual([path + '?tab=b', origin + path + '?tab=b', '?tab=b']);
    };
    await page.getByTestId('advance').click();
    await read(prefix + '/guide/7', '?tab=a');
    for (const [anchor, suffix] of [[fragment, '?tab=a#help'], [query, '?tab=b']]) {
      const [popup] = await Promise.all([
        context.waitForEvent('page', { timeout: 10_000 }),
        anchor.click({ modifiers: ['ControlOrMeta'] }),
      ]);
      try { await popup.waitForURL(origin + prefix + '/guide/7' + suffix, { timeout: 10_000 }); }
      finally { await popup.close(); }
      expect(page.url()).toBe(origin + prefix + '/guide/7?tab=a');
    }
    await page.getByTestId('revise').click();
    await read(prefix + '/guide/7', '?tab=c');
    await page.getByTestId('back').click();
    await read(start, '');
    await page.evaluate(url => history.replaceState(history.state, '', url), prefix + '/driver?tab=d');
    await read(prefix + '/driver', '?tab=d');
    for (const [written, marker] of [[prefix + '/x', undefined], [prefix + '/driver?tab=d#other', '#other'],
      [null, undefined], [prefix + '/driver?tab=d#last', '#last'], [null, undefined]]) {
      await page.getByTestId('change-href').click();
      expect(await addressOf(bound)).toEqual([written, written == null ? '' : origin + written, marker]);
    }
    if (!prefix) {
      await page.evaluate(() => history.replaceState(history.state, '', '/.//guide/7?tab=a'));
      expect(await addressOf(fragment)).toEqual(['/.//guide/7?tab=a#help', origin + '//guide/7?tab=a#help', '#help']);
      expect(await addressOf(query)).toEqual(['/.//guide/7?tab=b', origin + '//guide/7?tab=b', '?tab=b']);
    }
    // The address bar was moved by the driver. This plain click uses the visit the app still shows.
    await query.click();
    await page.waitForURL(origin + prefix + '/?tab=b');
    await page.getByTestId('page-home').filter({ hasText: '/?tab=b' }).waitFor();
  });
}

async function verifySameSchemeFragment(engine, dist, { wasm = false } = {}) {
  await withPage(engine, { dist, https: true, wasm }, async (context, origin) => {
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    await page.goto(origin + '/');
    await page.waitForFunction(() => !!globalThis.exact?.ready);
    await page.evaluate(() => exact.ready.then ? exact.ready.then(() => true) : true);
    await page.evaluate(() => { globalThis.testDocument = true; });
    const link = (group, key) => group === 'md'
      ? page.getByRole('link', { name: `md-${key}`, exact: true })
      : page.getByTestId(`${group}-${key}`);
    const clickFragment = async group => {
      const fragment = link(group, 'https-frag');
      expect(await fragment.evaluate(a => [a.getAttribute('href'), a.href, a.target, a.rel])).toEqual(['https:#help', origin + '/#help', '', '']);
      await fragment.click();
      await page.waitForURL(origin + '/#help');
      expect(await page.evaluate(() => globalThis.testDocument)).toBe(true);
      expect(context.pages().length).toBe(1);
      await page.goBack();
      await page.waitForURL(origin + '/');
    };
    const outside = 'http://docs.example/help';
    await context.route(outside, request => request.fulfill({ contentType: 'text/html', body: '<p>External destination</p>' }));
    const crossScheme = async group => {
      const anchor = link(group, 'http-path');
      expect(await anchor.evaluate(a => [a.href, a.target, a.rel])).toEqual([outside, '_blank', 'external noopener']);
      const [popup] = await Promise.all([page.waitForEvent('popup'), anchor.click()]);
      try {
        await popup.getByText('External destination').waitFor();
        expect(popup.url()).toBe(outside);
        expect(page.url()).toBe(origin + '/');
      } finally { await popup.close(); }
    };
    for (const group of ['static', 'bound', 'run', 'md']) {
      expect(await link(group, 'https-path').evaluate(a => [a.href, a.target, a.rel])).toEqual([origin + '/docs.example/help', '', '']);
      await clickFragment(group);
      await crossScheme(group);
    }
    // Leaving the route unmounts the link, so returning exercises the live writer.
    await page.getByTestId('static-about').click();
    await page.waitForURL(origin + '/about');
    await link('md', 'https-frag').waitFor({ state: 'detached' });
    await page.goBack();
    await page.waitForURL(origin + '/');
    await clickFragment('md');
    await crossScheme('md');
  });
}

describe('JS target', () => {
  beforeAll(async () => {
    for (const [name, base, dist, source] of [
      ['root', '/', rootDist], ['mount', '/app/', mountDist], ['unrouted', '/', jsUnrouted, noRoutes], ['tabs', '/', jsTabs, tabs],
    ]) {
      const dir = join(workspace, name);
      writeFixture(dir, base, source);
      const { status, stdout, stderr } = await build(dir, dist, ['--render', 'js']);
      expect(status, stdout + stderr).toBe(0);
    }
  }, 600_000);

  test('the JS and Rust renderers write identical anchor link attributes', async () => {
    expect(existsSync(renderBin), 'build the renderer with cargo build --profile host-dev -p caltrain-linux --bin caltrain-render').toBe(true);
    const { status, stdout, stderr } = await run(renderBin, [
      '--plan', join(rootDist, 'app.plan'), '--shell', join(rootDist, 'shell.html'), '--origin', 'https://site.invalid', '/guide/3',
    ]);
    expect(status, stderr).toBe(0);
    const { page } = JSON.parse(stdout);
    const js = anchorAttrs(readFileSync(join(rootDist, 'guide/3/index.html'), 'utf8'));
    expect(js).toContainEqual(['/guide/7', null, null, null]);
    expect(js).toContainEqual(['/%C2%A0#help', null, null, null]);
    expect(js).toContainEqual(['/%C2%A0//guide/7', null, null, null]);
    expect(js).toContainEqual(['https:#help', null, null, null]);
    expect(js).toContainEqual(['http:docs.example/help', '_blank', 'external noopener', null]);
    expect(js).toEqual(anchorAttrs(page));
  }, 600_000);

  test('the JS and Rust renderers write identical page-relative anchor attributes', async () => {
    expect(existsSync(renderBin), 'build the renderer with cargo build --profile host-dev -p caltrain-linux --bin caltrain-render').toBe(true);
    const location = '/guide/a|b?tab=a';
    const guide = '/guide/3?tab=a';
    const emptyQuery = '/guide/7?';
    const { status, stdout, stderr } = await run(renderBin, [
      '--plan', join(rootDist, 'app.plan'), '--shell', join(rootDist, 'shell.html'), '--origin', 'https://site.invalid', location, guide, emptyQuery,
    ]);
    expect(status, stderr).toBe(0);
    const [deepPage, guidePage, emptyQueryPage] = stdout.trim().split('\n').map(line => JSON.parse(line).page);
    const render = renderer(rootDist, { buildOrigin: 'https://site.invalid' });
    const jsAtLocation = await render(new URL(location, 'https://site.invalid'));
    expect(jsAtLocation.status).toBe(200);
    const deepAttrs = anchorAttrs(jsAtLocation.html);
    expect(deepAttrs).toContainEqual(['/guide/a|b?tab=a#help', null, null, '#help']);
    expect(deepAttrs).toContainEqual(['/guide/a|b?tab=b', null, null, '?tab=b']);
    expect(deepAttrs).toEqual(anchorAttrs(deepPage));

    const js = anchorAttrs((await render(guide)).html);
    expect(js).toContainEqual(['/guide/3?tab=a#help', null, null, '#help']);
    expect(js).toContainEqual(['/guide/3?tab=b', null, null, '?tab=b']);
    const pageRelative = attrs => attrs.filter(([, , , authored]) => authored !== null);
    expect(pageRelative(js)).toEqual(pageRelative(anchorAttrs(guidePage)));

    const emptyQueryAttrs = anchorAttrs((await render(new URL(emptyQuery, 'https://site.invalid'))).html);
    expect(emptyQueryAttrs).toContainEqual(['/guide/7?#help', null, null, '#help']);
    expect(emptyQueryAttrs).toEqual(anchorAttrs(emptyQueryPage));
  }, 600_000);

  test('serveBuildTree preserves an empty query delimiter in the render location', async () => {
    for (const [dist, prefix, generation] of [
      [rootDist, '', false],
      [rootDist, '', true],
      [mountDist, '/app', false],
    ]) {
      const pages = sitePages(dist);
      const server = createServer((req, res) => {
        serveBuildTree(dist, req, res, { pages }).catch(error => res.destroy(error));
      });
      await new Promise(ok => server.listen(0, '127.0.0.1', ok));
      try {
        const origin = `http://127.0.0.1:${server.address().port}`;
        const pathPrefix = generation ? `${prefix}/.exact/gen/${generationOf(dist)}` : prefix;
        const cases = [
          [`${pathPrefix}/large?`, `${prefix}/large?#help`, `${prefix}/large?tab=b`],
          [`${pathPrefix}/large`, `${prefix}/large#help`, `${prefix}/large?tab=b`],
          [`${pathPrefix}/large?tab=a`, `${prefix}/large?tab=a#help`, `${prefix}/large?tab=b`],
        ];
        for (const [requestPath, expectedFragment, expectedQuery] of cases) {
          for (const headers of [
            { accept: 'text/html' },
            { accept: 'text/html', 'sec-fetch-dest': 'document' },
          ]) {
            const response = await fetch(origin + requestPath, { headers });
            expect(response.status, requestPath).toBe(200);
            const attrs = anchorAttrs(await response.text());
            expect(attrs, requestPath).toContainEqual([expectedFragment, null, null, '#help']);
            expect(attrs, requestPath).toContainEqual([expectedQuery, null, null, '?tab=b']);
          }
        }
      } finally {
        server.closeAllConnections();
        await new Promise(ok => server.close(ok));
      }
    }
  }, 120_000);

  for (const engine of engines) {
    engineTest[engine](`${engine} refreshes links in a newly mounted tab`, async () => {
      await withPage(engine, { dist: jsTabs, generation: true }, async (context, origin) => {
        const page = await context.newPage();
        await page.goto(origin);
        const fragment = page.getByTestId('tab-fragment');
        expect(await fragment.count()).toBe(0);
        await page.getByTestId('second').click();
        await page.waitForURL(origin + '/b');
        expect(await addressOf(fragment)).toEqual(['/b#help', origin + '/b#help', '#help']);
        expect(await addressOf(page.getByRole('link', { name: 'Query' }))).toEqual(['/b?tab=b', origin + '/b?tab=b', '?tab=b']);
        const [popup] = await Promise.all([
          context.waitForEvent('page', { timeout: 10_000 }),
          fragment.click({ modifiers: ['ControlOrMeta'] }),
        ]);
        try { await popup.waitForURL(origin + '/b#help', { timeout: 10_000 }); }
        finally { await popup.close(); }
      });
    }, 120_000);
    engineTest[engine](`${engine} browser fallback for page-relative links`, async () => {
      await browserFallback(engine, { dist: rootDist, generation: true }, '/missing');
      await browserFallback(engine, { dist: jsUnrouted, generation: true }, '/guide/7');
    }, 120_000);
    for (const config of [builds[1], builds[2]])
      engineTest[engine](`${engine} updates persistent page-relative links at ${config.base}`,
        () => updatesLinks(engine, config), 120_000);
    for (const config of builds) {
      const base = config.generation ? 'generation' : config.base;
      engineTest[engine](`${engine} follows links from ${config.route} with base ${base}`,
        () => verifyLinks(engine, config), 120_000);
    }
    engineTest[engine](`${engine} follows an HTTPS fragment in the same tab`,
      () => verifySameSchemeFragment(engine, rootDist), 120_000);
  }

  engineTest.chromium('refreshes links on Navigation API commits', async () => {
    await withPage('chromium', { dist: jsUnrouted, generation: true }, async (context, origin) => {
      const page = await context.newPage();
      await page.addInitScript(() => { globalThis.savedReplace = history.replaceState.bind(history); });
      await page.goto(origin + '/guide/10');
      const fragment = page.getByTestId('kept-fragment'), query = page.getByTestId('kept-query');
      await fragment.waitFor();
      const [afterNavigate, afterReplace] = await fragment.evaluate(async a => {
        const read = () => [location.pathname + location.search, a.getAttribute('href')];
        navigation.addEventListener('navigate', e => e.intercept(), { once: true });
        await navigation.navigate('/guide/11?tab=b').finished;
        const navigated = read();
        savedReplace(null, '', '/guide/12?tab=c');
        return [navigated, read()];
      });
      expect([afterNavigate, afterReplace]).toEqual([
        ['/guide/11?tab=b', '/guide/11?tab=b#help'],
        ['/guide/12?tab=c', '/guide/12?tab=c#help'],
      ]);
      expect(await addressOf(query)).toEqual(['/guide/12?tab=b', origin + '/guide/12?tab=b', '?tab=b']);
    });
  }, 120_000);

  engineTest.chromium('keeps an empty query on a browser-owned fragment navigation', async () => {
    await withPage('chromium', { dist: jsUnrouted, generation: true }, async (context, origin) => {
      const page = await context.newPage();
      await page.goto(origin + '/guide/7');
      const fragment = page.getByTestId('kept-fragment');
      await fragment.waitFor();
      await page.evaluate(() => exact.ready.then ? exact.ready.then(() => true) : true);
      await page.evaluate(() => {
        history.replaceState(null, '', '/guide/7?');
        globalThis.testDocument = true;
      });
      await Promise.all([page.waitForEvent('framenavigated'), fragment.click()]);
      expect([page.url(), await page.evaluate(() => globalThis.testDocument === true)]).toEqual([
        origin + '/guide/7?#help', true,
      ]);
    });
  }, 30_000);

  engineTest.chromium('routes a web module anchor to its browser-resolved URL', async () => {
    await withPage('chromium', { dist: rootDist, base: '/' }, async (context, origin) => {
      const page = await context.newPage();
      await page.goto(origin + '/guide/7?tab=a');
      await page.getByTestId('page-guide').waitFor();
      await page.getByTestId('kept-query').evaluate(kept => {
        const anchor = document.createElement('a');
        anchor.setAttribute('href', '?tab=b');
        anchor.textContent = 'Module query';
        kept.after(anchor);
      });
      const anchor = page.getByRole('link', { name: 'Module query' });
      expect(await addressOf(anchor)).toEqual(['?tab=b', origin + '/?tab=b', undefined]);
      await anchor.click();
      expect(page.url()).toBe(origin + '/?tab=b');
    });
  }, 30_000);

  engineTest.chromium('without app.origin, http:host/path keeps _blank before activation on HTTPS and matches Rust SSR', async () => {
    const noOriginDir = join(workspace, 'no-origin');
    const noOriginDist = join(workspace, 'no-origin-dist');
    const source = `routes nav
  home "/" render=build activate=interaction

component App
  state bound = "http:docs.example/help"
  view
    column
      link href="http:docs.example/help" testId="static-http"
        text "static-http"
      link href=bound testId="bound-http"
        text "bound-http"
      text
        text "run-http" href="http:docs.example/help" testId="run-http"
      text "[md-http](http:docs.example/help)" markup="markdown" testId="md-http"
`;
    mkdirSync(noOriginDir, { recursive: true });
    writeFileSync(join(noOriginDir, 'app.json'), literal({
      name: 'No origin links',
      app: { id: 'com.exact.caltrain', name: 'No origin links' },
      host: { web: { base: '/' } },
    }));
    writeFileSync(join(noOriginDir, 'app.contract'), source);
    const built = await build(noOriginDir, noOriginDist, ['--render', 'js']);
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const jsAttrs = anchorAttrs(readFileSync(join(noOriginDist, 'index.html'), 'utf8'));
    expect(jsAttrs).toEqual([
      ['http:docs.example/help', '_blank', 'external noopener', null],
      ['http:docs.example/help', '_blank', 'external noopener', null],
      ['http:docs.example/help', '_blank', 'external noopener', null],
      ['http:docs.example/help', '_blank', 'external noopener', null],
    ]);
    if (existsSync(renderBin)) {
      const rust = await run(renderBin, [
        '--plan', join(noOriginDist, 'app.plan'), '--shell', join(noOriginDist, 'shell.html'), '/',
      ]);
      expect(rust.status, rust.stderr).toBe(0);
      expect(anchorAttrs(JSON.parse(rust.stdout).page)).toEqual(jsAttrs);
    }
    await withPage('chromium', { dist: noOriginDist, https: true }, async (context, origin) => {
      const outside = 'http://docs.example/help';
      await context.route(outside, route => route.fulfill({ contentType: 'text/html', body: '<p>Outside</p>' }));
      const page = await context.newPage();
      await page.goto(origin + '/');
      expect(await page.evaluate(() => !self.exact?.ready)).toBe(true);
      const [popup] = await Promise.all([page.waitForEvent('popup'), page.getByTestId('static-http').click()]);
      try {
        await popup.getByText('Outside').waitFor();
        expect(popup.url()).toBe(outside);
        expect(page.url()).toBe(origin + '/');
      } finally { await popup.close(); }
    });
  }, 120_000);

  engineTest.chromium('built app client-rendered anchors preserve non-relative hrefs (realworld)', async () => {
    const rwDist = join(workspace, 'realworld');
    const { status, stdout, stderr } = await build(join(root, 'apps/realworld'), rwDist, []);
    expect(status, stdout + stderr).toBe(0);
    await withPage('chromium', { dist: rwDist, base: '/', route: '/', name: 'home' }, async (context, origin) => {
      await context.route('https://api.realworld.show/api/**', route => {
        const path = new URL(route.request().url()).pathname;
        if (path === '/api/user') {
          return route.fulfill({ json: { user: { username: 'ada', email: 'ada@example.invalid', bio: '', image: '' } } });
        }
        if (path === '/api/tags') return route.fulfill({ json: { tags: ['exact'] } });
        if (path === '/api/articles' || path === '/api/articles/feed') {
          return route.fulfill({
            json: {
              articles: [{
                slug: 'hello-world', title: 'Hello', description: 'Desc', body: 'Body',
                tagList: ['exact'], createdAt: '2026-01-01T00:00:00Z', updatedAt: '2026-01-01T00:00:00Z',
                favorited: false, favoritesCount: 0, author: { username: 'ada', bio: '', image: '', following: false },
              }],
              articlesCount: 1,
            },
          });
        }
        return route.fulfill({ status: 404, json: {} });
      });
      const readAnchors = page => page.locator('#exact-root a[href]').evaluateAll(nodes =>
        nodes.map(a => [a.dataset.testid ?? '', a.getAttribute('href'), a.getAttribute('target'), a.getAttribute('rel')]));

      const anon = await context.newPage();
      await anon.goto(origin + '/');
      await anon.waitForFunction(() => !!globalThis.exact?.ready);
      await anon.getByTestId('nav-login').waitFor();
      const anonLinks = await readAnchors(anon);
      expect(anonLinks).toContainEqual(['brand', '/', null, null]);
      expect(anonLinks).toContainEqual(['nav-home', '/', null, null]);
      expect(anonLinks).toContainEqual(['nav-login', '/login', null, null]);
      expect(anonLinks).toContainEqual(['nav-register', '/register', null, null]);
      await anon.close();

      const signed = await context.newPage();
      await signed.addInitScript(() => {
        globalThis.__exactSeedStored = (_, secretPrefix) => localStorage.setItem(secretPrefix + 'realworld.jwt', 'fixture');
      });
      await signed.goto(origin + '/');
      await signed.waitForFunction(() => !!globalThis.exact?.ready);
      await signed.getByTestId('nav-editor').waitFor();
      await signed.locator('a[href="/article/hello-world"]').first().waitFor();
      await signed.locator('a[href="/tag/exact"]').first().waitFor();
      const signedLinks = await readAnchors(signed);
      expect(signedLinks).toContainEqual(['nav-editor', '/editor', null, null]);
      expect(signedLinks).toContainEqual(['nav-settings', '/settings', null, null]);
      expect(signedLinks).toContainEqual(['nav-profile', '/profile/ada', null, null]);
      expect(signedLinks.some(([, href, target, rel]) => href === '/?feed=following' && target === null && rel === null)).toBe(true);
      expect(signedLinks.some(([, href, target, rel]) => href === '/article/hello-world' && target === null && rel === null)).toBe(true);
      expect(signedLinks.some(([, href, target, rel]) => href === '/tag/exact' && target === null && rel === null)).toBe(true);
      await signed.close();
    });
  }, 120_000);
});

test('the Wasm build refuses a mount by name', async () => {
  const dir = join(workspace, 'wasm-mounted');
  writeFixture(dir, '/app/');
  const { status, stderr } = await build(dir, wasmDist, ['--wasm']);
  expect(status).not.toBe(0);
  expect(stderr).toContain('host.web.base: the wasm target and native update store require /');
});

describe.skipIf(process.env.EXACT_SLOW_TESTS !== '1')('Wasm target', () => {
  beforeAll(async () => {
    const dir = join(workspace, basename(workspace).toLowerCase());
    createApp(dir, { id: 'com.exact.caltrain' });
    writeFixture(dir, '/');
    writeFileSync(join(dir, 'app.ts'), "export const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
    for (const [dist, source] of [[wasmDist, fixture], [wasmUnrouted, noRoutes]]) {
      writeFixture(dir, '/', source);
      const { status, stdout, stderr } = await build(dir, dist, ['--wasm']);
      expect(status, stdout + stderr).toBe(0);
    }
  }, 2 * wasmBuildTimeoutMs + 10_000);

  for (const engine of engines) {
    engineTest[engine](`${engine} browser fallback for Wasm page-relative links`, async () => {
      await browserFallback(engine, { dist: wasmDist, wasm: true, generation: true }, '/missing');
      await browserFallback(engine, { dist: wasmUnrouted, wasm: true, generation: true }, '/guide/7');
    }, 120_000);
    engineTest[engine](`${engine} updates persistent Wasm page-relative links`,
      () => updatesLinks(engine, { ...builds[2], dist: wasmDist, wasm: true }), 120_000);
    for (const config of builds.filter(({ base }) => base === '/')) {
      const base = config.generation ? 'generation' : config.base;
      engineTest[engine](`${engine} follows links from ${config.route} with base ${base}`,
        () => verifyLinks(engine, { ...config, dist: wasmDist, wasm: true }), 120_000);
    }
    engineTest[engine](`${engine} follows an HTTPS fragment in the same tab`,
      () => verifySameSchemeFragment(engine, wasmDist, { wasm: true }), 120_000);
  }
});
