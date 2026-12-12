import { expect } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { chromium, suiteBrowser, webNeeds } from '../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../scripts/coverage.mjs';
import { resolveApp } from '../../scripts/app.mjs';
import { EXE } from '../../scripts/paths.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { createServer } from 'node:http';
import { renderedPages } from './rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const axBrowserOptions = { needs: ['accessibility'], args: ['--force-renderer-accessibility'] };
const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);
const axTest = need('chrome', chromium(axBrowserOptions).unavailable);
const count = 200;
const source = readFileSync(new URL('./fixtures/virtual-list-roles.contract', import.meta.url), 'utf8');
const cases = [...source.matchAll(/^ +\/\/ item (\S+) (\S+) (\S+) (\S+) (\S+)$/gm)]
  .map(([, ...fields]) => fields.map(field => field === '-' ? null : field));

function readRows() {
  return [...document.querySelectorAll('[data-exact-list][data-testid]')].map(list => [
    list.dataset.testid,
    [...list.querySelectorAll(':scope > [data-listitemkey]')].map(wrapper => {
      const describe = el => el === wrapper ? 'wrapper' : el.dataset.testid ?? el.localName;
      const pair = el => [el.getAttribute('aria-posinset'), el.getAttribute('aria-setsize')];
      const role = el => {
        return el.getAttribute('role') ?? (el.matches('input[type="radio"]') ? 'radio' : el.localName);
      };
      return {
        attrs: [wrapper, ...wrapper.querySelectorAll('*')].map(el => [
          el.localName, describe(el), el.getAttribute('role'), ...pair(el), el.getAttribute('tabindex'),
        ]),
        key: Number(wrapper.dataset.listitemkey.replace(/^n:/, '')),
        wrapper: wrapper.getAttribute('role'),
        swipe: wrapper.firstElementChild.hasAttribute('swipeContent'),
        roles: [wrapper, ...wrapper.querySelectorAll('[role], input, article')]
          .map(el => [describe(el), role(el)])
          .filter(([, role]) => ['option', 'listitem', 'menuitem', 'menuitemcheckbox', 'row', 'radio', 'article', 'treeitem'].includes(role)),
        positions: [wrapper, ...wrapper.querySelectorAll('[aria-posinset], [aria-setsize]')]
          .filter(el => pair(el).some(value => value !== null))
          .map(el => [describe(el), ...pair(el)]),
      };
    }),
  ]);
}

function checkRows(rows, path, phase, wide = false) {
  expect(rows.map(([id]) => id), path).toEqual(cases.map(([id]) => id));
  const updated = phase === 'prepended' || phase === 'scrolled';
  for (const [id, rowsInList] of rows) {
    const [, owner, itemRole, roleTarget, posTarget] = cases.find(([name]) => name === id);
    const clearedMenu = (id === 'inferred-menu' || id === 'menu-group' || id === 'conditional-menu-group') && phase !== 'initial';
    const disabledRadio = id === 'presentational-radio' && phase !== 'initial';
    const role = clearedMenu ? null : itemRole;
    const wrapper = owner === 'list' ? 'listitem' : 'presentation';
    const targetFor = target => id === 'transfer' ? (wide ? 'content' : 'scroller')
      : (id === 'replace' || id === 'nested') && phase !== 'initial' ? 'replacement' : target;
    const roleEl = role ? targetFor(roleTarget) : null;
    const bearer = clearedMenu || disabledRadio || !posTarget ? null : targetFor(posTarget);
    const keys = rowsInList.map(row => row.key);
    const label = `${path} ${phase} ${id}`;
    expect(keys, label).toContain(phase === 'scrolled' ? count - 2 : 0);
    if (phase === 'initial') expect(keys, label).not.toContain(count - 2);
    for (const { key, attrs: _, ...row } of rowsInList) {
      expect(row, `${path} ${phase} ${id}, key ${key}`).toEqual({
        wrapper,
        swipe: ['delete', 'swipe', 'replace', 'nested', 'transfer', 'button-article', 'presentational-list-delete'].includes(id),
        roles: role ? [[roleEl, role]] : [],
        positions: bearer
          ? [[bearer, String(key + (updated ? 2 : 1)), String(count + Number(updated))]]
          : [],
      });
    }
  }
}

function scrollLists() {
  const signals = AbortSignal.timeout(10000);
  return Promise.all([...document.querySelectorAll('[data-exact-list][data-testid]')].map(list => new Promise((resolve, reject) => {
    list.addEventListener('scroll', () => resolve(), { once: true, signal: signals });
    signals.addEventListener('abort', () => reject(new Error(`no scroll event for ${list.dataset.testid}`)), { once: true });
    list.scrollTop = list.scrollHeight;
  }))).then(() => {});
}

async function checkLive(evaluate, settle, path, wide) {
  checkRows(await evaluate(readRows), path, 'initial', wide);
  await evaluate(() => {
    globalThis.replacedRows = [...document.querySelectorAll('[data-testid="part"]')].map(part => part.closest('[data-listitemkey]'));
    document.querySelector('[data-testid="replace-rows"]').click();
  });
  await settle();
  expect(await evaluate(() => replacedRows.every(row => row.querySelector('[data-testid="replacement"]'))), path).toBe(true);
  checkRows(await evaluate(readRows), path, 'replaced', wide);
  await evaluate(() => document.querySelector('[data-testid="prepend"]').click());
  await settle();
  checkRows(await evaluate(readRows), path, 'prepended', wide);
  await evaluate(scrollLists);
  await settle();
  checkRows(await evaluate(readRows), path, 'scrolled', wide);
}

async function withPage(browser, url, options, run) {
  const page = await browser.newPage(options);
  try {
    await page.goto(url);
    return await run(page);
  } finally { await page.context().close(); }
}

function waitForLists(page) {
  return page.waitForFunction(() => !!globalThis.exact?.ready && !!exact.journal && !!exact.lists);
}

async function scrollPlainToMiddle(page) {
  const list = page.getByTestId('plain');
  const middle = Math.floor(count / 2);
  await waitForLists(page);
  await list.evaluate((el, offset) => { el.scrollTop = offset; }, 32 * middle);
  await list.getByText(`Virtual option ${middle}`, { exact: true }).waitFor();
  await page.evaluate(() => exact.lists.settle());
  const mounted = await list.locator(':scope > [data-listitemkey]').evaluateAll(rows => rows.map(row => {
    const option = row.querySelector('[role="option"]');
    return [
      Number(row.dataset.listitemkey.replace(/^n:/, '')),
      Number(option?.getAttribute('aria-posinset')),
      Number(option?.getAttribute('aria-setsize')),
    ];
  }));
  const keys = mounted.map(([key]) => key);
  expect(keys).toContain(middle);
  expect(keys[0]).toBeGreaterThan(keys.length);
  expect(mounted).toEqual(keys.map(key => [key, key + 1, count]));
  return keys;
}

async function checkChromiumAXTree(browser, url) {
  await withPage(browser, url, {}, async page => {
    const keys = await scrollPlainToMiddle(page);
    // Playwright exposes no platform accessibility tree on WebKit or Firefox (only DOM-derived ariaSnapshot);
    // Chromium's CDP Accessibility domain exposes the real computed roles (catching the `generic` defect).
    const cdp = await page.context().newCDPSession(page);
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    const byId = new Map(nodes.map(n => [n.nodeId, n]));
    const { root } = await cdp.send('DOM.getDocument');
    const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: root.nodeId, selector: '[data-testid="plain"]' });
    const { node } = await cdp.send('DOM.describeNode', { nodeId });
    const owner = nodes.find(n => n.backendDOMNodeId === node.backendNodeId);
    expect(owner?.role?.value).toBe('listbox');
    expect(owner?.name?.value).toBe('Virtual options');
    const exposed = ids => (ids ?? []).flatMap(id => {
      const n = byId.get(id);
      return !n || n.ignored ? exposed(n?.childIds) : [[n.role?.value, n.name?.value]];
    });
    expect(exposed(owner.childIds)).toEqual(keys.map(key => ['option', `Virtual option ${key}`]));
    // Focusable presentational rows (`keyed-article`, enabled `presentational-radio`) keep their native roles in Chromium.
    for (const [listId, wantRole] of [['keyed-article', 'article'], ['presentational-radio', 'radio'], ['presentational-article', null]]) {
      const { nodeId: lid } = await cdp.send('DOM.querySelector', { nodeId: root.nodeId, selector: `[data-testid="${listId}"]` });
      const { node: lnode } = await cdp.send('DOM.describeNode', { nodeId: lid });
      const axOwner = nodes.find(n => n.backendDOMNodeId === lnode.backendNodeId);
      const childRoles = exposed(axOwner.childIds).map(([r]) => r);
      if (wantRole) {
        expect(childRoles.length, listId).toBeGreaterThan(0);
        expect(childRoles.every(r => r === wantRole), `${listId}: ${childRoles}`).toBe(true);
      } else {
        expect(childRoles.includes('article'), listId).toBe(false);
      }
    }
  });
}

async function checkChromiumPlatformSetSize(browser, url) {
  await withPage(browser, url, {}, async page => {
    const keys = await scrollPlainToMiddle(page);
    // CDP's Accessibility domain omits posinset and setsize; chrome://accessibility/ exposes them on full Chromium.
    const inspector = await page.context().newPage();
    await inspector.goto('chrome://accessibility/');
    const linux = process.platform === 'linux';
    if (linux) await inspector.locator('#apiType').selectOption('linux');
    const target = inspector.locator('#pages .row').filter({ has: inspector.getByText(page.url(), { exact: true }) });
    await target.getByRole('button', { name: /^Show accessibility tree/ }).click();
    const tree = target.locator('pre');
    const owner = await tree.getByText(/name='Virtual options'/).innerText();
    expect(owner).toContain(linux ? 'xml-roles:listbox' : "role='listbox'");
    const exposed = (await tree.innerText()).split('\n').flatMap(line => {
      const key = line.match(/name='Virtual option (\d+)'/)?.[1];
      if (key === undefined || !line.includes(linux ? 'xml-roles:option' : "role='option'")) return [];
      return [[Number(key), Number(line.match(/\bposinset[=:](\d+)/i)?.[1]), Number(line.match(/\bsetsize[=:](\d+)/i)?.[1])]];
    });
    expect(exposed).toEqual(keys.map(key => [key, key + 1, count]));
  });
}

async function checkPrerenderAdoption(browser, url, label) {
  const before = await withPage(browser, url, { javaScriptEnabled: false }, page => page.evaluate(readRows));
  checkRows(before, `${label} prerender`, 'initial');
  await withPage(browser, url, { viewport: { width: 600, height: 800 } }, async page => {
    await waitForLists(page);
    expect(await page.evaluate(() => exact.journal.some(line => line.endsWith('adopted the document')))).toBe(true);
    await page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
    const after = new Map(await page.evaluate(readRows));
    for (const [id, rows] of before) {
      const adopted = new Map(after.get(id).map(row => [row.key, row.attrs]));
      // Measuring the live port can retire prerendered rows.
      const retained = rows.filter(({ key }) => adopted.has(key));
      expect(retained.map(({ key }) => key), `${label} ${id}`).toContain(0);
      for (const { key, attrs } of retained) expect(adopted.get(key), `${label} ${id}, key ${key}`).toEqual(attrs);
    }
  });
}

for (const engine of engines) engineTest[engine](`${engine}: virtualized row roles survive a fresh mount and Rust prerender adoption`, async () => {
  await renderedPages(source, async (_, __, dist) => {
    const server = createServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    const url = `http://127.0.0.1:${server.address().port}`;
    const browser = await suiteBrowser(engine, engine === 'chromium' ? {} : { timeout: 30_000 });
    try {
      await checkPrerenderAdoption(browser, url, 'Rust');
      for (const [path, location] of [['fresh JS', '/fresh'], ['adopted Rust', '/']]) {
        await withPage(browser, url + location, { viewport: { width: 1000, height: 800 } }, async page => {
          await waitForLists(page);
          if (location === '/') expect(await page.evaluate(() => exact.journal.some(line => line.endsWith('adopted the document')))).toBe(true);
          const settle = () => page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
          await settle();
          await checkLive(fn => page.evaluate(fn), settle, path, true);
        });
      }
      if (engine === 'chromium') {
        await checkChromiumAXTree(browser, url + '/fresh');
        await renderedPages(source, async (_, __, jsDist) => {
          const jsServer = createServer((req, res) => serveBuildTree(jsDist, req, res));
          await new Promise(done => jsServer.listen(0, '127.0.0.1', done));
          const jsUrl = `http://127.0.0.1:${jsServer.address().port}`;
          try {
            await checkPrerenderAdoption(browser, jsUrl, 'JS');
          } finally { jsServer.close(); }
        }, {}, {}, 'js');
      }
    } finally { await browser.close(); server.close(); }
  }, {}, {}, 'rust');
}, 1_800_000);

axTest('chromium: platform accessibility tree exposes scrolled option positions and full set size', async () => {
  await renderedPages(source, async (_, __, dist) => {
    const server = createServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    const url = `http://127.0.0.1:${server.address().port}`;
    const browser = await suiteBrowser('chromium', axBrowserOptions);
    try {
      await checkChromiumPlatformSetSize(browser, url + '/fresh');
    } finally { await browser.close(); server.close(); }
  }, {}, {}, 'rust');
}, 1_800_000);

const wasmDist = process.env.EXACT_WEB_DIST;
const compiler = resolve(process.env.CARGO_TARGET_DIR ?? 'target', `debug/contract${EXE}`);
const wasmBrowser = chromium({ needs: webNeeds(resolveApp('caltrain')) }).unavailable;
const wasmTest = wasmBrowser ? need('chrome', wasmBrowser) : need('fixture', wasmDist && existsSync(compiler)
  ? null : 'a Caltrain wasm build (EXACT_WEB_DIST) and the debug contract binary are required');
const portalSource = `component Page
  state target = ""
  state keys = [0, 1]
  state mounted = true
  action noop
    let unchanged = 0
  action toRow0
    target = "slot-0"
  action toRow1
    target = "slot-1"
  action toHome
    target = ""
  action toMissing
    target = "missing-slot"
  action retireRow0
    keys = [1]
  action unmountMoved
    mounted = false
  view
    column
      button "To 0" press=toRow0 testId="to-0"
      button "To 1" press=toRow1 testId="to-1"
      button "Home" press=toHome testId="to-home"
      button "Missing" press=toMissing testId="to-missing"
      button "Retire 0" press=retireRow0 testId="retire-0"
      button "Unmount" press=unmountMoved testId="unmount-moved"
      if mounted
        row id="shared-body" role="option" portal=target testId="moved"
          text "Moved"
      list virtualized=true appearance="none" role="listbox" height=96 width="20rem" estimated-item-height=32 testId="portal"
        for n in keys key=n
          scroll height=32 swipeContent="shared-body" swipeTrailing=\`action-\${n}\` overflow-x="scroll" overflow-y="hidden"
            row
              row id=\`slot-\${n}\`
            if n == 1
              row id="shared-body" role="option" testId="fallback"
                text "Fallback"
            button id=\`action-\${n}\` press=noop
              text "Delete"
`;

async function checkPortalMoves(evaluate, settle, label) {
  const read = () => evaluate(() => {
    const pair = el => [el?.getAttribute('aria-posinset') ?? null, el?.getAttribute('aria-setsize') ?? null];
    const moved = document.querySelector('[data-testid="moved"]');
    const fallback = document.querySelector('[data-testid="fallback"]');
    const rows = [...document.querySelectorAll('[data-testid="portal"] > [data-listitemkey]')].map(wrapper => [
      Number(wrapper.dataset.listitemkey.replace(/^n:/, '')),
      !!moved && wrapper.contains(moved),
    ]);
    return { moved: pair(moved), fallback: pair(fallback), rows };
  });
  const click = async id => {
    await evaluate(testId => document.querySelector(`[data-testid="${testId}"]`).click(), id);
    await settle();
  };
  expect(await read(), `${label} initial`).toEqual({ moved: [null, null], fallback: ['2', '2'], rows: [[0, false], [1, false]] });
  await click('to-0');
  expect(await read(), `${label} into row 0`).toEqual({ moved: ['1', '2'], fallback: ['2', '2'], rows: [[0, true], [1, false]] });
  await click('to-1');
  expect(await read(), `${label} row 0 to row 1`).toEqual({ moved: ['2', '2'], fallback: [null, null], rows: [[0, false], [1, true]] });
  await click('to-0');
  expect(await read(), `${label} row 1 to row 0`).toEqual({ moved: ['1', '2'], fallback: ['2', '2'], rows: [[0, true], [1, false]] });
  await click('to-home');
  expect(await read(), `${label} back home`).toEqual({ moved: [null, null], fallback: ['2', '2'], rows: [[0, false], [1, false]] });
  await click('to-0');
  await click('to-missing');
  expect(await read(), `${label} to hidden holder`).toEqual({ moved: [null, null], fallback: ['2', '2'], rows: [[0, false], [1, false]] });
  await click('to-0');
  expect(await read(), `${label} back into row 0`).toEqual({ moved: ['1', '2'], fallback: ['2', '2'], rows: [[0, true], [1, false]] });
  await click('retire-0');
  expect(await read(), `${label} after retiring row 0`).toEqual({ moved: [null, null], fallback: ['1', '1'], rows: [[1, false]] });
  await click('to-1');
  expect(await read(), `${label} into remaining row 1`).toEqual({ moved: ['1', '1'], fallback: [null, null], rows: [[1, true]] });
  await click('unmount-moved');
  expect(await read(), `${label} after unmounting mover`).toEqual({ moved: [null, null], fallback: ['1', '1'], rows: [[1, false]] });
}

engineTest.chromium('chromium: portal moves update virtualized swipeContent positions', async () => {
  await renderedPages(portalSource, async (_, __, dist) => {
    const server = createServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    const url = `http://127.0.0.1:${server.address().port}`;
    const browser = await suiteBrowser('chromium');
    try {
      await withPage(browser, url, {}, async page => {
        await waitForLists(page);
        const settle = () => page.evaluate(async () => { await exact.lists.pending(); await exact.lists.settle(); });
        await settle();
        await checkPortalMoves((fn, arg) => page.evaluate(fn, arg), settle, 'JS portal');
      });
    } finally { await browser.close(); server.close(); }
  }, {}, {}, 'js');
}, 120_000);

wasmTest('virtualized row roles survive a wasm mount and its children ops', async () => {
  const dir = mkdtempSync(resolve('target/list-roles-'));
  let session;
  try {
    const path = resolve(dir, 'app.contract'), plan = resolve(dir, 'app.plan');
    writeFileSync(path, source);
    const built = Bun.spawnSync([compiler, 'build', path, '-o', plan]);
    expect(built.exitCode, built.stderr.toString()).toBe(0);
    session = await open({ host: 'web', webDist: realpathSync(wasmDist), plan });
    const settle = () => session.clock('settle');
    await settle();
    await checkLive(fn => session.carrier.evaluate(`(${fn})()`), settle, 'fresh wasm');
    await session.close();
    session = null;
    const portalPath = resolve(dir, 'portal.contract'), portalPlan = resolve(dir, 'portal.plan');
    writeFileSync(portalPath, portalSource);
    const portalBuilt = Bun.spawnSync([compiler, 'build', portalPath, '-o', portalPlan]);
    expect(portalBuilt.exitCode, portalBuilt.stderr.toString()).toBe(0);
    session = await open({ host: 'web', webDist: realpathSync(wasmDist), plan: portalPlan });
    await settle();
    await checkPortalMoves((fn, arg) => session.carrier.evaluate(`(${fn})(${JSON.stringify(arg)})`), settle, 'wasm portal');
  } finally { await session?.close(); rmSync(dir, { recursive: true, force: true }); }
}, 120000);
