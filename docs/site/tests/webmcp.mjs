import { expect, test } from 'bun:test';

export function registerWebMcpTests({ withPage, withProduction, visitProduction, visitWithTools, until, named, production }) {
  test('analytics posts each WebMCP tool call with its tool, its outcome and the page it started on', () => withPage({}, async page => {
    const seen = await withProduction(page);
    const call = await visitWithTools(page, '/docs/start', visitProduction);
    await call('get_page_markdown', { path: '', section: '' });
    await until(() => named(seen, 'webmcp_tool_call').length === 1);
    await call('navigate_page', { path: '/no-such-page' });
    await until(() => named(seen, 'webmcp_tool_call').length === 2);
    const posted = (tool, outcome) => ({ page_location: `${production}/docs/start`, page_title: expect.any(String), webmcp_tool_name: tool, webmcp_outcome: outcome, webmcp_tool_page: '/docs/start' });
    expect(named(seen, 'webmcp_tool_call')).toEqual([posted('get_page_markdown', 'ok'), posted('navigate_page', 'failed')]);
  }));

  test('a page asks a browser\'s agent from its head to wait until its six tools register, and analytics still reports each call', () => withPage({}, async page => {
    const seen = await withProduction(page);
    await page.addInitScript(() => {
      window.offered = [];
      window.waits = [];
      window.registered = 0;
      Object.defineProperty(Document.prototype, 'modelContext', {
        configurable: true,
        value: {
          registerTool: (tool, { signal }) => {
            window.offered.push(tool);
            signal.addEventListener('abort', () => { window.offered = window.offered.filter(other => other !== tool); });
            return new Promise(done => setTimeout(() => { window.registered++; done(); }, 20));
          },
          waitForToolsUntil: promise => {
            const wait = { readyState: document.readyState, offered: window.offered.length, registered: window.registered, settled: null };
            window.waits.push(wait);
            promise.then(() => { wait.settled = window.registered; });
          },
        },
      });
    });
    await visitProduction(page, '/docs/start');
    const waits = async count => {
      await page.waitForFunction(count => window.waits.length === count && window.waits.every(wait => wait.settled !== null), count);
      return page.evaluate(() => [window.waits, 'webmcpReady' in window.exact]);
    };
    expect(await waits(2)).toEqual([[
      { readyState: 'loading', offered: 0, registered: 0, settled: 6 },
      { readyState: 'complete', offered: 6, registered: 0, settled: 6 },
    ], false]);

    await page.keyboard.press('ControlOrMeta+k');
    await page.getByTestId('search-input').waitFor({ state: 'visible' });
    await page.keyboard.press('Escape');
    expect((await waits(3))[0][2]).toEqual({ readyState: 'complete', offered: 6, registered: 6, settled: 7 });

    const call = (name, input) => page.evaluate(([name, input]) => window.offered.find(tool => tool.name === name).execute(input), [name, input]);
    expect(await call('get_page_markdown', { path: '', section: '' })).toMatchObject({ outcome: 'ok' });
    await until(() => named(seen, 'webmcp_tool_call').length === 1);
    expect(named(seen, 'webmcp_tool_call')).toEqual([{ page_location: `${production}/docs/start`, page_title: expect.any(String),
      webmcp_tool_name: 'get_page_markdown', webmcp_outcome: 'ok', webmcp_tool_page: '/docs/start' }]);
  }));
}
