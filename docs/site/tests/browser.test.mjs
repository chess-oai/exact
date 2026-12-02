import { afterAll, beforeAll, expect, test } from 'bun:test';
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { networkInterfaces } from 'node:os';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { serveBuildTree } from '../../../host/web/serve.mjs';
import { site } from '../constants/site.ts';
import { markdownHeadings } from '../tools/markdown-headings.ts';

const dist = resolve(import.meta.dir, '../dist');
let browser, server, origin;

beforeAll(async () => {
  if (!existsSync(resolve(dist, 'llms.txt'))) throw new Error('run bun run build in docs/site before the browser tests');
  server = createServer((request, response) => serveBuildTree(dist, request, response));
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  origin = `http://127.0.0.1:${server.address().port}`;
  browser = await suiteBrowser();
});

afterAll(async () => {
  await browser?.close();
  server?.closeAllConnections();
  await new Promise(resolve => server ? server.close(resolve) : resolve());
});

async function visit(page, path, interactive = true) {
  await page.goto(origin + path);
  if (interactive) await page.waitForSelector('#exact-root[data-boot-ms]');
  await page.evaluate(() => document.fonts.ready);
}

async function withPage(options, run) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, ...options });
  context.setDefaultTimeout(15000);
  try { await run(await context.newPage()); } finally { await context.close(); }
}

async function headingInView(page) {
  await page.waitForFunction(() => {
    const box = document.querySelector('[data-testid="h-a-deep-link"]').getBoundingClientRect();
    return box.top >= 0 && box.bottom <= innerHeight;
  });
}

test('a table-of-contents link scrolls the article to its heading', () => withPage({}, async page => {
  await visit(page, '/recipes/website');
  const before = await page.getByTestId('h-a-deep-link').boundingBox();
  expect(before.y).toBeGreaterThan(900);
  await page.locator('[data-testid="toc"] a[href="/recipes/website#a-deep-link"]').click();
  await headingInView(page);
  expect(new URL(page.url()).hash).toBe('#a-deep-link');
}));

test('a fragment survives initial page activation', () => withPage({}, async page => {
  await page.clock.install();
  await visit(page, '/recipes/website#a-deep-link');
  await page.clock.runFor(350);
  await headingInView(page);
}));

test('the sidebar can be shown after a full reload with it hidden', () => withPage({}, async page => {
  await visit(page, '/start');
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(() => localStorage.getItem('exact.state.sidebar') === 'false');
  await page.reload();
  await page.waitForSelector('#exact-root[data-boot-ms]');
  await page.getByTestId('sidebar-show').click();
  await page.waitForFunction(() => {
    const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
    return sidebar && getComputedStyle(sidebar).visibility === 'visible' && sidebar.getBoundingClientRect().width > 200;
  });
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(new URL(page.url()).pathname).toBe('/recipes/website');
}));

test("a sidebar group's chevron sits at the right end of its row, after a one-line title too", () => withPage({}, async page => {
  await visit(page, '/reference/contract-grammar');
  const rows = await page.locator('[data-testid^="nav-toggle-"]').evaluateAll(toggles => toggles.map(toggle =>
    [toggle.previousElementSibling.textContent, Math.round(toggle.parentElement.getBoundingClientRect().right - toggle.getBoundingClientRect().right)]));
  expect(rows.map(([title]) => title)).toContain('Exact developer reference');
  expect(rows).toEqual(rows.map(([title]) => [title, 0]));
}));

for (const interactive of [false, true]) {
  for (const width of [959, 960, 961, 1279, 1280, 1281]) {
    test(`navigation and page actions are visible at ${width}px ${interactive ? 'after activation' : 'before JavaScript'}`, () =>
      withPage({ viewport: { width, height: 900 }, javaScriptEnabled: interactive }, async page => {
        await visit(page, '/recipes/website', interactive);
        const nav = page.getByTestId(width >= 960 ? 'sidebar-shown' : 'menu');
        const actions = page.getByTestId(width >= 1280 ? 'toc' : 'page-actions');
        for (const control of [nav, actions]) {
          const box = await control.boundingBox();
          expect(box?.width).toBeGreaterThan(30);
          expect(box?.height).toBeGreaterThan(20);
          if (interactive) expect(await control.evaluate(e => !!e.closest('[inert]'))).toBe(false);
        }
        if (interactive && width < 960) {
          await nav.click();
          await page.getByTestId('menu-nav-startHere').click();
          expect(new URL(page.url()).pathname).toBe('/start');
        }
      }));
  }
}

test('copying delivers the onboarding prompt and the current article after navigation', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  await visit(page, '/start');
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  const prompt = await page.evaluate(() => window.clipboardWrites[0]);
  expect(prompt).toContain('Exact');
  expect(prompt).toContain('setup --check');
  expect(prompt).toContain('feedback note');
  expect(prompt).toContain('https://github.com/expo/exact/blob/main/docs/start-here.md');
  expect(prompt).not.toContain('docs.exact.example');

  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 2);
  expect(await page.evaluate(() => window.clipboardWrites[1])).toStartWith('# Start here: building an app with Exact');
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 3);
  const markdown = await page.evaluate(() => window.clipboardWrites[2]);
  expect(markdown).toStartWith('# Recipe: a website');
  expect(markdown).toContain('## A deep link');
  expect(markdown).not.toContain('# Start here: building an app with Exact');
}));

test('the canonical link and og:url name the page a link opens, and the page Back returns to', () => withPage({}, async page => {
  const head = () => page.evaluate(() => [
    [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
    [...document.querySelectorAll('meta[property="og:url"]')].map(meta => meta.getAttribute('content')),
  ]);
  await visit(page, '/');
  expect(await head()).toEqual([[`${site.origin}/`], [`${site.origin}/`]]);
  await page.getByTestId('nav-recipeWebsite').click();
  await page.waitForFunction(() => document.title.startsWith('Recipe: a website'));
  expect(await head()).toEqual([[`${site.origin}/recipes/website`], [`${site.origin}/recipes/website`]]);
  await page.goBack();
  await page.waitForFunction(title => document.title === title, site.homeTitle);
  expect(await head()).toEqual([[`${site.origin}/`], [`${site.origin}/`]]);
}));

test('small labels have at least 4.5:1 contrast in light and dark (WCAG 1.4.3)', async () => {
  for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
    await visit(page, '/recipes/website');
    const ratios = await page.evaluate(() => {
      const channel = value => (value /= 255) <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
      const luminance = css => { const [r, g, b] = css.match(/[\d.]+/g).map(Number); return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b); };
      const backdrop = node => {
        for (let element = node; element; element = element.parentElement) {
          const color = getComputedStyle(element).backgroundColor;
          if (color !== 'transparent' && !/^rgba\(.*,\s*0\)$/.test(color)) return color;
        }
        return 'rgb(255, 255, 255)';
      };
      const contrast = node => {
        const [high, low] = [luminance(getComputedStyle(node).color), luminance(backdrop(node))].sort((a, b) => b - a);
        return Math.round(((high + 0.05) / (low + 0.05)) * 100) / 100;
      };
      const leaf = (scope, text) => [...document.querySelectorAll(`${scope} *`)].find(node => !node.childElementCount && node.textContent.trim() === text);
      return [['body', 'Previous'], ['body', 'Next'], ['body', 'Is this helpful'], ['body', 'On this page'], ['[data-testid="search-open"]', '⌘K'], ['[data-testid="sidebar-shown"]', 'Get started']]
        .map(([scope, text]) => [text, leaf(scope, text) ? contrast(leaf(scope, text)) : 'missing']);
    });
    expect([colorScheme, ratios.filter(([, ratio]) => !(ratio >= 4.5))]).toEqual([colorScheme, []]);
  });
});

test('a late Copy markdown answer copies nothing after a later copy or a page change', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  let held = Promise.withResolvers();
  await page.route('**/assets/markdown/*.md', route => held.resolve(route));
  const askMarkdown = async () => {
    held = Promise.withResolvers();
    await page.getByTestId('actions').click();
    await page.getByTestId('copy-markdown').click();
    return held.promise;
  };
  const release = async route => {
    const answered = page.waitForResponse(response => response.request() === route.request());
    await route.continue();
    await (await answered).finished();
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  };
  await visit(page, '/start');

  const beforeCopy = await askMarkdown();
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  await release(beforeCopy);
  expect(await page.evaluate(() => window.clipboardWrites.length)).toBe(1);
  expect(await page.getByTestId('copy-markdown').textContent()).toBe('Copy markdown');

  const beforeNavigation = await askMarkdown();
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  await release(beforeNavigation);
  expect(await page.evaluate(() => window.clipboardWrites.length)).toBe(1);
  expect(await page.getByTestId('copy-markdown').textContent()).toBe('Copy markdown');
}));

for (const kind of ['table of contents', 'permalink']) {
  test(`${kind} URLs retain their article without JavaScript`, () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/recipes/website', false);
    const link = kind === 'table of contents'
      ? page.getByTestId('toc').locator('a').filter({ hasText: 'A deep link' })
      : page.getByTestId('h-a-deep-link').locator('..').getByRole('link', { name: 'Link to this section' });
    const href = await link.evaluate(a => a.href);
    expect(new URL(href).pathname).toBe('/recipes/website');
    const opened = await page.context().newPage();
    await opened.goto(href);
    await headingInView(opened);
    expect(new URL(opened.url()).hash).toBe('#a-deep-link');
  }));
}

for (const width of [800, 1440]) {
  test(`the search shortcut works with the sidebar hidden at ${width}px`, () => withPage({ viewport: { width, height: 900 } }, async page => {
    await visit(page, '/start');
    if (width === 1440) await page.getByTestId('sidebar-hide').click();
    await page.keyboard.press('ControlOrMeta+k');
    await page.getByTestId('search-input').waitFor({ state: 'visible' });
    expect(await page.getByTestId('search-input').evaluate(e => e === document.activeElement)).toBe(true);
  }));
}

test('published Markdown feedback follows the app policy', async () => {
  const response = await fetch(origin + '/start', { headers: { Accept: 'text/markdown' } });
  expect(response.headers.get('content-type')).toContain('text/markdown');
  const instructions = (await response.text()).match(/<AgentInstructions>([\s\S]*?)<\/AgentInstructions>/)?.[1] ?? '';
  expect(instructions).toContain('bun exact.mjs feedback status');
  expect(instructions).toContain('bun exact.mjs feedback note');
  expect(instructions).toContain('never');
  expect(instructions).toContain('EXACT_FEEDBACK=0');
  expect(instructions).not.toContain('npx');
  expect(instructions).not.toContain('curl');
});

test('the home page copies the required repository guide', () => withPage({}, async page => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.copiedGuide = text; return Promise.resolve(); } },
    });
  });
  await visit(page, '/');
  await page.getByTestId('agent-pill').getByRole('button').click();
  await page.waitForFunction(() => typeof window.copiedGuide === 'string');
  expect(await page.evaluate(() => window.copiedGuide)).toContain('https://github.com/expo/exact/blob/main/docs/start-here.md');
}));

test('the prompt follows every introductory paragraph', () => withPage({}, async page => {
  await visit(page, '/recipes/porting-and-release');
  const last = page.getByText('What ships.', { exact: true });
  await last.waitFor();
  expect(await last.evaluate(e => !!(e.compareDocumentPosition(document.querySelector('[data-testid="agent-prompt-copy"]')) & Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
}));

for (const path of ['/start?from=https%3A%2F%2Fevil.example%2Flogin', '/recipes/website?from=%2Fstart-here']) {
  test(`the redirect banner rejects an unrelated source on ${path}`, () => withPage({}, async page => {
    await visit(page, path);
    await page.getByRole('heading', { level: 1, name: path.startsWith('/start') ? 'Start here: building an app with Exact' : 'Recipe: a website', exact: true }).waitFor();
    expect(await page.getByTestId('redirected').count()).toBe(0);
  }));
}

test('a page whose module fails to download offers to try again, not a 404', () => withPage({}, async page => {
  await visit(page, '/no-such-page');
  await page.getByTestId('not-found').waitFor();
  // Every page preloads every page's module, so the request fails from the start.
  const chunk = /\/recipeWebsite-[\w-]+\.js$/;
  await page.route(chunk, route => route.abort('internetdisconnected'));
  await visit(page, '/start');
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('load-failed').waitFor();
  expect(await page.getByTestId('not-found').count()).toBe(0);
  expect(new URL(page.url()).pathname).toBe('/recipes/website');
  await page.unroute(chunk);
  await page.getByTestId('load-retry').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(await page.getByTestId('load-failed').count()).toBe(0);
}));

test('a known moved page keeps its redirect banner', () => withPage({}, async page => {
  await visit(page, '/start-here');
  await page.getByTestId('redirected').waitFor();
  expect(new URL(page.url()).pathname).toBe('/start');
  expect(await page.getByTestId('redirected').innerText()).toContain('/start-here');
}));

test('Open in AI uses the public page or its repository source', () => withPage({}, async page => {
  await visit(page, '/recipes/website');
  await page.getByTestId('actions').click();
  const href = await page.getByTestId('open-chatgpt').getAttribute('href');
  const prompt = new URL(href).searchParams.get('q');
  if (site.origin) expect(prompt).toContain(site.origin + '/recipes/website.md');
  else {
    expect(prompt).toContain('https://github.com/expo/exact/blob/main/docs/recipes/website.md');
  }
  expect(prompt).not.toContain('docs.exact.example');
}));

async function visitWithTools(page, path = '/start') {
  await page.addInitScript(() => {
    window.offered = [];
    Object.defineProperty(Document.prototype, 'modelContext', {
      configurable: true,
      value: { registerTool: (tool, { signal }) => {
        window.offered.push(tool);
        signal.addEventListener('abort', () => { window.offered = window.offered.filter(other => other !== tool); });
        return Promise.resolve();
      } },
    });
  });
  await visit(page, path);
  await page.waitForFunction(() => window.offered.length === 6);
  return (name, input) => page.evaluate(([name, input]) => window.offered.find(tool => tool.name === name).execute(input), [name, input]);
}

const searchHit = { objectID: '1', url: 'https://exact.expo.dev/recipes/website#a-deep-link', hierarchy: { lvl0: 'Recipes', lvl1: 'Recipe: a website', lvl2: 'A deep link' } };
const searchHeaders = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*' };
const searchAnswer = JSON.stringify([{ title: 'Recipes > Recipe: a website > A deep link', path: '/recipes/website#a-deep-link' }]);

test('search puts the reader\'s section first, then the others by name, each page with its description or matching text', () => withPage({}, async page => {
  const hit = (objectID, path, hierarchy, more) => ({ objectID, url: `https://exact.expo.dev${path}`, hierarchy, ...more });
  const game = { lvl0: 'Recipes', lvl1: 'Recipe: a game' };
  const requests = [];
  await page.route('https://*.algolia.net/**', route => {
    requests.push(route.request().postDataJSON());
    return route.fulfill({ headers: searchHeaders, json: { hits: [
      hit('1', '/recipes/game#the-loop', { ...game, lvl2: 'The loop' }, { description: 'A starter game that plays.' }),
      hit('2', '/learn/contract-for-humans', { lvl0: 'Learn', lvl1: 'Contract: a guide for humans' }, {
        description: 'The language of an Exact app.', _snippetResult: { content: { value: 'a \u0001game\u0002 loop' } } }),
      hit('3', '/reference/game-pitfalls', { lvl0: 'Reference', lvl1: 'Pitfalls when writing Exact games' }, { _snippetResult: { content: { value: 'run new &lt;path&gt; --game' } } }),
      hit('4', '/recipes/game', game, { description: 'A starter game that plays.' }),
    ] } });
  });
  await visit(page, '/reference/game-pitfalls');
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').fill('game');
  await page.getByTestId('search-hit-3-page').waitFor();
  expect(requests.at(-1)).toMatchObject({ optionalFilters: ['section:"Reference"', 'mainSection:"Reference"'], sumOrFiltersScores: true });
  expect(await page.locator('[role="group"][data-testid^="search-section-"]').evaluateAll(groups => groups.map(group => group.getAttribute('aria-label')))).toEqual(['Reference', 'Home › Recipes', 'Learn']);
  expect(await page.getByTestId('search-hit-1-page').getAttribute('href')).toBe('/recipes/game');
  expect(await page.getByTestId('search-hit-1-page').innerText()).toContain('A starter game that plays.');
  expect(await page.getByTestId('search-hit-1').getAttribute('href')).toBe('/recipes/game#the-loop');
  expect(await page.getByTestId('search-hit-2-page').innerText()).toContain('a game loop');
  expect(await page.getByTestId('search-hit-3-page').innerText()).toContain('run new <path> --game');
}));

test('a page offers its tools to a browser\'s agent, and each tool answers a call', () => withPage({}, async page => {
  await page.route('https://*.algolia.net/**', route => route.fulfill({ json: { hits: [searchHit] }, headers: searchHeaders }));
  const call = await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.map(tool => [tool.name, tool.annotations.readOnlyHint]))).toEqual([
    ['search_docs', true], ['get_page_markdown', true], ['get_page_info', true], ['get_site_overview', true], ['list_sections', true], ['navigate_page', false]]);

  expect(await call('search_docs', { query: 'deep link', limit: 3 })).toMatchObject({
    outcome: 'ok', value: searchAnswer });
  expect((await call('get_page_markdown', { path: '', section: '' })).value).toStartWith('# Start here: building an app with Exact');
  expect((await call('get_page_markdown', { path: `${site.origin || origin}/recipes/website.md`, section: 'a deep link' })).value).toStartWith('# Recipe: a website\n## A deep link');
  expect(JSON.parse((await call('get_page_info', { path: '/recipes/website/' })).value)).toMatchObject({
    path: '/recipes/website', title: 'Recipe: a website', modificationDate: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
    headings: expect.arrayContaining([{ level: 2, text: 'A deep link' }]) });
  expect((await call('get_site_overview', {})).value).toBe(readFileSync(resolve(dist, 'llms.txt'), 'utf8'));
  expect(JSON.parse((await call('list_sections', { area: '', section: '' })).value).map(area => area.area)).toEqual(['home', 'learn', 'reference']);
  expect(JSON.parse((await call('list_sections', { area: 'home', section: 'Get started' })).value)[0]).toEqual({
    section: 'Get started', title: 'Start here: building an app with Exact', path: '/start' });
  expect(await call('get_page_markdown', { path: '/no-such-page', section: '' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No page is at /no-such-page') });

  expect(await call('navigate_page', { path: '/recipes/website' })).toMatchObject({ outcome: 'ok', value: 'Opened /recipes/website.' });
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(await call('navigate_page', { path: '/no-such-page' })).toMatchObject({ outcome: 'failed' });
  expect(new URL(page.url()).pathname).toBe('/recipes/website');
}));

test('a WebMCP search retries the same request after a transient failure', () => withPage({}, async page => {
  const requests = [];
  await page.route('https://*.algolia.net/**', route => {
    requests.push(route.request().postDataJSON());
    return route.fulfill({
      status: requests.length === 1 ? 503 : 200,
      json: { hits: [searchHit] },
      headers: searchHeaders,
    });
  });
  const call = await visitWithTools(page);
  const input = { query: ' deep link ', limit: 3 };
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'failed', value: 'Search answered 503.' });
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'ok', value: searchAnswer });
  expect(requests).toEqual(Array(2).fill({ query: 'deep link', hitsPerPage: 3 }));
}));

test('a table-of-contents link scrolls to its heading while a WebMCP search waits for its answer', () => withPage({}, async page => {
  let asked;
  const searching = new Promise(resolve => { asked = resolve; });
  await page.route('https://*.algolia.net/**', () => asked());
  const call = await visitWithTools(page, '/recipes/website');
  call('search_docs', { query: 'deep link', limit: 3 }).catch(() => {});
  await searching;
  await page.locator('[data-testid="toc"] a[href="/recipes/website#a-deep-link"]').click();
  await headingInView(page);
  expect(new URL(page.url()).hash).toBe('#a-deep-link');
}));

test('WebMCP search and section tools explain invalid inputs', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  expect(await call('search_docs', { query: ' ', limit: 3 })).toMatchObject({ outcome: 'failed', value: 'query must not be empty.' });
  expect(await call('search_docs', { query: 'tabs', limit: 21 })).toMatchObject({ outcome: 'failed', value: 'limit must be a whole number from 1 to 20.' });
  expect(await call('list_sections', { area: 'unknown', section: '' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No area is "unknown".') });
  expect(await call('list_sections', { area: 'home', section: 'unknown' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No section of home is "unknown".') });
}));

test('WebMCP reads headings after an inline code span that starts with three backticks', () => withPage({}, async page => {
  const path = '/reference/developer/generate-typescript-data-source-types';
  const call = await visitWithTools(page, path);
  const info = await call('get_page_info', { path });
  const section = await call('get_page_markdown', { path, section: 'Notifications' });
  expect(JSON.parse(info.value).headings).toContainEqual({ level: 2, text: 'Notifications' });
  expect(section).toMatchObject({ outcome: 'ok', value: expect.stringContaining('\n## Notifications\n') });
  await page.getByRole('heading', { level: 2, name: 'Notifications', exact: true }).waitFor();
  expect(await page.getByTestId('toc').getByRole('link', { name: 'Notifications', exact: true }).getAttribute('href')).toBe(`${path}#notifications`);
}));

test('WebMCP page info uses metadata and headings from one build', () => withPage({}, async page => {
  await page.route('**/assets/markdown/**/*.md', route => route.fulfill({ body: '# A newer recipe\n\n## A newer heading\n' }));
  await page.addInitScript(() => {
    const parse = Date.parse;
    Date.parse = value => String(value).endsWith(' UTC') ? NaN : parse(value);
  });
  const call = await visitWithTools(page);
  const pages = JSON.parse(readFileSync(resolve(import.meta.dir, '../content/pages.json'), 'utf8'));
  const { title, description, updated } = pages.find(page => page.route === 'recipeWebsite');
  const result = await call('get_page_info', { path: '/recipes/website' });
  expect(result.outcome).toBe('ok');
  expect(JSON.parse(result.value)).toMatchObject({
    title, description, modificationDate: updated,
    headings: expect.arrayContaining([{ level: 2, text: 'A deep link' }]),
  });
}));

test('WebMCP rereads section offsets when a deployment replaces the Markdown', () => withPage({}, async page => {
  const body = '# A newer recipe\n\nAn introduction in the new build.\n\n## A setting\n\nNew text.\n\n## A deep link\n\nA separate section.\n';
  const digest = createHash('sha256').update(body).digest('hex');
  let metadataReads = 0;
  const requests = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/assets/markdown/')) requests.push(path);
  });
  await page.route('**/assets/markdown/tools/recipeWebsite.json', route => {
    if (++metadataReads === 1) return route.continue();
    return route.fulfill({ json: { digest, headings: markdownHeadings(body) } });
  });
  await page.route('**/assets/markdown/recipeWebsite.md', route => route.fulfill({ body }));
  const call = await visitWithTools(page);
  expect(await call('get_page_markdown', { path: '/recipes/website', section: 'A setting' })).toMatchObject({
    outcome: 'ok', value: '# A newer recipe\n## A setting\n\nNew text.',
  });
  expect(requests).toEqual([
    '/assets/markdown/tools/recipeWebsite.json', '/assets/markdown/recipeWebsite.md',
    '/assets/markdown/tools/recipeWebsite.json', '/assets/markdown/recipeWebsite.md',
  ]);
}));

test('WebMCP navigation is a consequential write', () => withPage({}, async page => {
  await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.find(tool => tool.name === 'navigate_page').annotations)).toMatchObject({
    readOnlyHint: false, consequentialHint: true,
  });
}));

test('WebMCP navigation resolves paths against the published pages', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const cases = [
    ['/recipes/website/#a-deep-link', 'ok', 'Opened /recipes/website.', '/recipes/website#a-deep-link'],
    ['', 'ok', 'Opened /recipes/website.', '/recipes/website#a-deep-link'],
    ['/start-here', 'ok', 'Opened /start.', '/start'],
    ['/_components', 'failed', expect.stringContaining('No page is at /_components.'), '/start'],
    ['#a-deep-link', 'failed', expect.stringContaining('path must start with'), '/start'],
    [`${site.origin || origin}/recipes/website.md#a-deep-link`, 'ok', 'Opened /recipes/website.', '/recipes/website#a-deep-link'],
  ];
  for (const [path, outcome, value, location] of cases) {
    expect(await call('navigate_page', { path })).toMatchObject({ outcome, value });
    await page.waitForURL(origin + location);
  }
  await headingInView(page);
}));

test('WebMCP accepts uppercase URL schemes on the docs origin', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const path = `${site.origin || origin}/start`.replace(/^https?:/, scheme => scheme.toUpperCase());
  expect(await call('get_page_info', { path })).toMatchObject({ outcome: 'ok' });
  expect(await call('get_page_markdown', { path, section: '' })).toMatchObject({ outcome: 'ok' });
  expect(await call('navigate_page', { path })).toMatchObject({ outcome: 'ok' });
  expect(await call('navigate_page', { path: 'HTTPS://example.invalid/start' })).toMatchObject({
    outcome: 'failed', value: expect.stringContaining('path must start with'),
  });
}));

test('WebMCP same-visit navigation keeps the helpful vote and active heading', () => withPage({}, async page => {
  const call = await visitWithTools(page, '/recipes/website');
  await page.getByTestId('helpful-yes').click();
  const active = page.getByTestId('toc-active');
  const heading = await active.getAttribute('href');
  expect(await call('navigate_page', { path: '' })).toMatchObject({ outcome: 'ok', value: 'Opened /recipes/website.' });
  expect(await page.evaluate(() => ({
    vote: document.querySelector('[data-testid="helpful-thanks"]')?.textContent,
    heading: document.querySelector('[data-testid="toc-active"]')?.getAttribute('href'),
  }))).toEqual({ vote: 'Thanks for the feedback.', heading });

  expect(await call('navigate_page', { path: '/recipes/website#a-deep-link' })).toMatchObject({ outcome: 'ok' });
  await headingInView(page);
  expect(await page.getByTestId('helpful-thanks').textContent()).toBe('Thanks for the feedback.');
}));

const websiteChunk = /\/recipeWebsite-[\w-]+\.js$/;

test('WebMCP navigation retries the current page after a failed download', () => withPage({}, async page => {
  await page.route(websiteChunk, route => route.abort('internetdisconnected'));
  const call = await visitWithTools(page);
  const input = { path: '/recipes/website' };
  const result = await call('navigate_page', input);
  await page.getByTestId('load-failed').waitFor();
  expect(result).toMatchObject({ outcome: 'failed', value: 'The page at /recipes/website did not load.' });
  await page.unroute(websiteChunk);
  expect(await call('navigate_page', input)).toMatchObject({ outcome: 'ok', value: 'Opened /recipes/website.' });
  await page.getByTestId('h-a-deep-link').waitFor();
}));

test('WebMCP navigation reports a pending current-page download that fails', () => withPage({}, async page => {
  const release = Promise.withResolvers();
  await page.addInitScript(() => sessionStorage.setItem('exact.generation-reload', '1'));
  await page.route(websiteChunk, async route => {
    await release.promise;
    await route.abort('internetdisconnected');
  });
  try {
    await visitWithTools(page);
    await page.getByTestId('nav-recipeWebsite').click();
    await page.waitForURL('**/recipes/website');
    const invocation = await page.evaluateHandle(() => ({
      result: window.offered.find(tool => tool.name === 'navigate_page').execute({ path: '/recipes/website#a-deep-link' }),
    }));
    await page.waitForURL('**/recipes/website#a-deep-link');
    release.resolve();
    expect(await invocation.evaluate(({ result }) => result)).toMatchObject({
      outcome: 'failed', value: 'The page at /recipes/website did not load.',
    });
    await page.getByTestId('load-failed').waitFor();
  } finally {
    release.resolve();
  }
}));

test('WebMCP navigation to a fragment just after the tools register ends at its heading on a slow download', () => withPage({}, async page => {
  await page.route(websiteChunk, async route => {
    await Bun.sleep(600);
    await route.continue();
  });
  await page.addInitScript(() => {
    Object.defineProperty(Document.prototype, 'modelContext', {
      configurable: true,
      value: { registerTool: tool => {
        if (tool.name === 'navigate_page') window.navigated = new Promise(done => setTimeout(() => done(tool.execute({ path: '/recipes/website#a-deep-link' }))));
        return Promise.resolve();
      } },
    });
  });
  await visit(page, '/start');
  expect(await page.evaluate(() => window.navigated)).toMatchObject({ outcome: 'ok', value: 'Opened /recipes/website.' });
  await headingInView(page);
}));

test('WebMCP navigation stays unavailable when the search dialog closes and opens again in one turn', () => withPage({}, async page => {
  await visitWithTools(page);
  const navigate = await page.evaluateHandle(() => window.offered.find(tool => tool.name === 'navigate_page').execute);
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').waitFor({ state: 'visible' });
  expect(await page.evaluate(async () => {
    const dialog = document.getElementById('search');
    const closed = new Promise(done => dialog.addEventListener('close', done, { once: true }));
    dialog.close();
    document.querySelector('[data-testid="search-open"]').click();
    await closed;
    await new Promise(requestAnimationFrame);
    return dialog.open;
  })).toBe(true);
  expect(await navigate.evaluate(execute => execute({ path: '/recipes/website' }))).toMatchObject({ outcome: 'refused', reason: 'unavailable' });
  expect(new URL(page.url()).pathname).toBe('/start');
}));

test('WebMCP navigation is unavailable while the search dialog is modal', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const navigate = await page.evaluateHandle(() => window.offered.find(tool => tool.name === 'navigate_page').execute);
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').waitFor({ state: 'visible' });
  const result = await navigate.evaluate(execute => execute({ path: '/recipes/website' }));
  expect(result).toMatchObject({ outcome: 'refused', reason: 'unavailable' });
  expect(await page.evaluate(() => window.offered.some(tool => tool.name === 'navigate_page'))).toBe(false);
  expect(new URL(page.url()).pathname).toBe('/start');

  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.offered.some(tool => tool.name === 'navigate_page'));
  expect(await call('navigate_page', { path: '/recipes/website' })).toMatchObject({ outcome: 'ok' });
  await page.getByTestId('h-a-deep-link').waitFor();
}));

for (const mode of ['default', '--loopback', '--lan']) {
  test(`start serves the published site on the requested port (${mode})`, async () => {
    const fixture = mkdtempSync(resolve(import.meta.dir, '../../../target/docs-start-'));
    let child;
    try {
      cpSync(resolve(import.meta.dir, '..'), fixture, { recursive: true, preserveTimestamps: true, filter: path => !path.split('/').some(part => ['node_modules', 'target', '.exact'].includes(part)) });
      const reservation = createServer();
      await new Promise(resolve => reservation.listen(0, '0.0.0.0', resolve));
      const port = reservation.address().port;
      await new Promise(resolve => reservation.close(resolve));
      const command = JSON.parse(readFileSync(resolve(fixture, 'package.json'), 'utf8')).scripts.start.split(' ');
      expect(command.shift()).toBe('bun');
      command.push('--port', String(port), ...(mode === 'default' ? [] : [mode]));
      child = spawn(process.execPath, command, { cwd: fixture, env: { ...process.env, PORT: '0', EXACT_LOOPBACK: mode === '--lan' ? '1' : '0', CARGO_BUILD_JOBS: '2' }, stdio: ['ignore', 'pipe', 'pipe'] });
      let output = '';
      const url = await new Promise((resolve, reject) => {
        const limit = setTimeout(() => reject(new Error(`start did not listen: ${output}`)), 30000);
        child.on('exit', code => { clearTimeout(limit); reject(new Error(`start exited ${code}: ${output}`)); });
        child.stderr.on('data', data => { output += data; });
        child.stdout.on('data', data => {
          output += data;
          const match = output.match(/http:\/\/127\.0\.0\.1:\d+/);
          if (match) { clearTimeout(limit); resolve(match[0]); }
        });
      });
      expect((await fetch(url + '/', { headers: { Accept: 'text/html' } })).status).toBe(200);
      const index = await fetch(url + '/llms.txt');
      expect(index.status).toBe(200);
      expect(await index.text()).toContain('# Exact Docs');
      expect((await fetch(url + '/start.md')).headers.get('content-type')).toContain('text/markdown');
      const lan = Object.values(networkInterfaces()).flat().find(a => a && !a.internal && a.family === 'IPv4');
      if (!lan) throw new Error('the LAN binding check needs a non-loopback IPv4 interface');
      const response = await fetch(`http://${lan.address}:${new URL(url).port}/llms.txt`, { signal: AbortSignal.timeout(2000) }).catch(() => null);
      if (mode === '--lan') expect(response?.status).toBe(200);
      else expect(response).toBeNull();
      expect(new URL(url).port).toBe(String(port));
    } finally {
      if (child && child.exitCode === null) {
        const exited = new Promise(resolve => child.once('exit', resolve));
        child.kill('SIGTERM');
        await exited;
      }
      rmSync(fixture, { recursive: true, force: true });
    }
  }, 120000);
}

for (const [from, label, path, title] of [
  ['/recipes/permissions', 'error alert', '/recipes/error-alert', 'Recipe: tell the person something failed'],
  ['/recipes/app-json', 'Release', '/recipes/porting-and-release', 'Recipe: porting an app, a release build, splitting the work'],
]) {
  test(`the short recipe label ${label} opens its titled page`, () => withPage({}, async page => {
    await visit(page, from);
    await page.getByRole('link', { name: label, exact: true }).click();
    await page.getByRole('heading', { name: title, level: 1, exact: true }).waitFor();
    expect(new URL(page.url()).pathname).toBe(path);
  }));
}

for (const path of ['/', '/recipes/website', '/learn/website-recipe', '/_components']) {
  test(`no link on ${path} takes the accent colour or an underline on hover`, () => withPage({}, async page => {
    await visit(page, path);
    const devtools = await page.context().newCDPSession(page);
    const { root } = await devtools.send('DOM.getDocument');
    await devtools.send('CSS.enable');
    const { nodeIds } = await devtools.send('DOM.querySelectorAll', { nodeId: root.nodeId, selector: '#exact-root a[data-view][href]' });
    expect(nodeIds.length).toBeGreaterThan(0);
    for (const nodeId of nodeIds) await devtools.send('CSS.forcePseudoState', { nodeId, forcedPseudoClasses: ['hover', 'focus-visible'] });
    const textLinks = await page.evaluate(() => {
      const accent = document.createElement('span');
      accent.style.color = 'var(--exact-accent, AccentColor)';
      document.getElementById('exact-root').append(accent);
      const drawnAsTextLink = a => getComputedStyle(a).color === getComputedStyle(accent).color || getComputedStyle(a).textDecorationLine.includes('underline');
      const links = [...document.querySelectorAll('#exact-root a[data-view][href]')].filter(a => !a.closest('[data-exact-text]') && drawnAsTextLink(a));
      accent.remove();
      return links.map(a => a.getAttribute('href'));
    });
    expect(textLinks).toEqual([]);
  }));
}

const PRODUCTION = 'https://exact.expo.dev';
const FETCH_ATTEMPTS = 5;

// Answers https://exact.expo.dev from the local build, so the script's host check runs as in production, and
// records each event the page posts and each request that leaves the two hosts.
async function withProduction(page) {
  const seen = { events: [], elsewhere: [] };
  page.on('request', request => {
    const { origin: from } = new URL(request.url());
    if (from !== PRODUCTION && from !== origin && !request.url().startsWith('data:')) seen.elsewhere.push(request.url());
  });
  await page.route(`${PRODUCTION}/**`, async route => {
    const { pathname, search } = new URL(route.request().url());
    for (let attempt = 1; attempt <= FETCH_ATTEMPTS; attempt++) {
      try {
        return await route.fulfill({ response: await route.fetch({ url: origin + pathname + search }) });
      } catch {
        await new Promise(resolve => setTimeout(resolve, 20 * attempt));
      }
    }
    await route.abort().catch(() => {});
  });
  // Registered last, so it answers the event path before the route above.
  await page.route(`${PRODUCTION}/_event`, route => {
    seen.events.push(JSON.parse(route.request().postData()));
    return route.fulfill({ status: 204 });
  });
  return seen;
}

async function visitProduction(page, path) {
  await page.goto(PRODUCTION + path);
  await page.waitForSelector('#exact-root[data-boot-ms]');
}

const named = (seen, name) => seen.events.filter(e => e.name === name).map(e => e.params);

// The events arrive in this process as the page posts them.
async function until(check) {
  for (const end = Date.now() + 10000; !check();) {
    if (Date.now() > end) throw new Error(`timed out: ${check}`);
    await new Promise(done => setTimeout(done, 25));
  }
}

test('analytics posts page views, home page clicks and section views, and page votes to exact.expo.dev itself', () => withPage({}, async page => {
  const seen = await withProduction(page);
  await visitProduction(page, '/');
  await until(() => named(seen, 'page_view').length === 1);
  await page.getByTestId('for-agents').scrollIntoViewIfNeeded();
  await until(() => named(seen, 'home_section_view').some(p => p.section === 'for-ai-agents'));
  await page.getByTestId('card-startHere').click();
  await page.waitForURL(/\/start$/);
  await until(() => named(seen, 'page_view').length === 2);
  await page.getByTestId('helpful-yes').click();
  await until(() => named(seen, 'page_vote_up').length === 1);

  const [home, start] = named(seen, 'page_view');
  expect(home).toMatchObject({ page_location: `${PRODUCTION}/`, page_referrer: '' });
  expect(start).toEqual({ page_location: `${PRODUCTION}/start`, page_title: expect.stringMatching(/^Start here/) });
  expect(named(seen, 'home_click')[0]).toEqual({ page_location: `${PRODUCTION}/`, page_title: expect.any(String), section: 'explore-the-docs', link_text: expect.stringContaining('Start here'), link_url: `${PRODUCTION}/start` });
  expect(named(seen, 'page_vote_up')).toEqual([{ page_location: `${PRODUCTION}/start`, page_title: start.page_title, event_category: 'Page vote', value: '/start' }]);
  // One session for the page's life, no cookie, and no request to another host.
  expect(new Set(seen.events.map(e => e.session)).size).toBe(1);
  expect(seen.elsewhere).toEqual([]);
  expect(await page.context().cookies()).toEqual([]);
}));

test('analytics posts nothing away from exact.expo.dev, or under Global Privacy Control', async () => {
  for (const [label, open] of [
    ['a local build', page => visit(page, '/start')],
    ['Global Privacy Control', async page => {
      await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', { get: () => true }));
      await visitProduction(page, '/start');
    }],
  ]) {
    await withPage({}, async page => {
      const seen = await withProduction(page);
      const posts = [];
      page.on('request', request => { if (request.method() === 'POST') posts.push(request.url()); });
      await open(page);
      await page.getByTestId('helpful-no').click();
      await page.waitForFunction(() => document.querySelector('script[src="/assets/analytics.js"]'));
      expect({ label, events: seen.events, posts }).toEqual({ label, events: [], posts: [] });
    });
  }
});
