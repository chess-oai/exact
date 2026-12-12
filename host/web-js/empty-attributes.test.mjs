// Issue #2780 (landing 1): empty string ARIA attributes and HTML field hints are omitted from
// mounted, updated and served DOM, Chromium exposes no bogus 0 slider value, and adoption makes
// no attribute writes.
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { need } from '../../scripts/coverage.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { renderedPages } from './rendered-pages.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const chromeTest = need('chrome', chromium().unavailable);
const HINTS = ['spellcheck', 'autocapitalize', 'autocorrect', 'enterkeyhint', 'inputmode'];
// Every attribute `omits_empty` omits: [testId, DOM attr, agent tree prop (null if unmapped on main), filled value].
const OMITTED_TABLE = [
  ['list', 'aria-activedescendant', 'accessibilityActiveDescendant', 'apple'],
  ['link', 'aria-current', 'accessibilityCurrent', 'page'],
  ['save', 'aria-keyshortcuts', 'accessibilityKeyShortcuts', 'Control+S'],
  ['slider', 'aria-valuenow', 'accessibilityValueNow', '42'],
  ['extra', 'aria-valuemin', 'accessibilityValueMin', '1'],
  ['extra', 'aria-valuemax', 'accessibilityValueMax', '9'],
  ['extra', 'aria-valuetext', 'accessibilityValueText', 'half'],
  ['extra', 'aria-description', 'accessibilityHint', 'Details'],
  ['extra', 'aria-describedby', null, 'apple'],
  ['extra', 'aria-live', 'accessibilityLive', 'polite'],
  ['extra', 'aria-pressed', 'accessibilityPressed', 'true'],
  ['extra', 'aria-haspopup', null, 'menu'],
  ['extra', 'aria-sort', 'accessibilitySort', 'ascending'],
  ['extra', 'aria-actions', null, 'act'],
  ['field', 'spellcheck', null, 'false'],
  ['field', 'autocapitalize', null, 'words'],
  ['field', 'autocorrect', null, 'off'],
  ['field', 'enterkeyhint', null, 'search'],
  ['field', 'inputmode', null, 'tel'],
];
const OMITTED_GLOBAL = OMITTED_TABLE.map(([, attr]) => attr).filter(a => a !== 'aria-valuemin' && a !== 'aria-valuemax');
const ABSENT_HINTS = Object.fromEntries(HINTS.map(n => [n, null]));

const SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state on = false
  state now = ""
  state empty = ""
  state fresh = false
  action fill
    on = true
    now = "42"
  action zero
    now = "0"
  action clear
    on = false
    now = ""
  action mountFresh
    fresh = true
  view
    column
      column role="listbox" aria-label="Fruits" tabindex=0 aria-activedescendant=(on ? "apple" : "") testId="list"
        text "Apple" id="apple" role="option" aria-selected=false testId="apple"
      link href="/" aria-current=(on ? "page" : "") testId="link"
        text "Home"
      button "Save" id="act" aria-keyshortcuts=(on ? "Control+S" : "") press=fill testId="save"
      text "No value yet" role="slider" aria-label="Volume" aria-valuemin=0 aria-valuemax=100 aria-valuenow=now tabindex=0 testId="slider"
      box role="progressbar" aria-label="Loading" aria-valuemin=0 aria-valuemax=100 aria-valuenow=now width=100 height=8 testId="progress"
      column role="tree" aria-label="Files"
        text "notes.txt" role="treeitem" aria-expanded=false tabindex=0 testId="leaf"
      input value="" aria-label="Phone" spellcheck=(on ? "false" : "") autocapitalize=(on ? "words" : "") autocorrect=(on ? "off" : "") enterkeyhint=(on ? "search" : "") inputmode=(on ? "tel" : "") testId="field"
      button "More" aria-valuemin=(on ? "1" : "") aria-valuemax=(on ? "9" : "") aria-valuetext=(on ? "half" : "") aria-description=(on ? "Details" : "") aria-describedby=(on ? "apple" : "") aria-live=(on ? "polite" : "") aria-pressed=(on ? "true" : "") aria-haspopup=(on ? "menu" : "") aria-sort=(on ? "ascending" : "") aria-actions=(on ? "act" : "") testId="extra"
      input value="" aria-label="Literal" spellcheck="" autocapitalize="" autocorrect="" enterkeyhint="" inputmode="" aria-activedescendant="" aria-current="" aria-keyshortcuts="" aria-valuenow="" aria-valuemin="" aria-valuemax="" aria-valuetext="" aria-description="" aria-describedby="" aria-live="" aria-pressed="" aria-haspopup="" aria-sort="" aria-actions="" testId="literal"
      link href="/" aria-current="" testId="literal-link"
        text "Static"
      column writingsuggestions=false
        input value="" aria-label="SuggestBound" writingsuggestions=empty aria-invalid=empty testId="kept-bound"
        input value="" aria-label="SuggestLiteral" writingsuggestions="" testId="kept-literal"
      image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/%3E" width=1 height=1 alt="" testId="decor"
      if fresh
        input value="" aria-label="Fresh" spellcheck=(on ? "false" : "") autocapitalize=(on ? "words" : "") autocorrect=(on ? "off" : "") enterkeyhint=(on ? "search" : "") inputmode=(on ? "tel" : "") aria-activedescendant=(on ? "apple" : "") aria-valuenow=now testId="fresh"
      button "Zero" press=zero testId="zero"
      button "Clear" press=clear testId="clear"
      button "Fresh" press=mountFresh testId="mount-fresh"
`;

function watchAttributes() {
  const writes = (globalThis.__attrWrites = {});
  const record = records => {
    const root = document.getElementById('exact-root');
    for (const m of records) if (m.type === 'attributes' && m.target !== root) {
      const key = `${m.target.dataset?.testid ?? m.target.localName}:${m.attributeName}`;
      writes[key] = (writes[key] ?? 0) + 1;
    }
  };
  document.addEventListener('readystatechange', () => {
    if (document.readyState !== 'interactive') return;
    const root = document.getElementById('exact-root');
    globalThis.__startedBefore = globalThis.exact?.ready === true;
    globalThis.__served = Object.fromEntries([...root.querySelectorAll('[data-testid]')].map(e => [e.dataset.testid, e]));
    const obs = new MutationObserver(record);
    obs.observe(root, { subtree: true, attributes: true });
    globalThis.__drainWrites = () => { record(obs.takeRecords()); return writes; };
  });
}

chromeTest('empty ARIA and field hint attributes are omitted, toggle live, and adopt without writes', async () => {
  await renderedPages(SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    for (const attr of OMITTED_GLOBAL) expect(rootHtml).not.toContain(attr);
    for (const kept of ['aria-expanded="false"', 'aria-selected="false"', 'aria-valuemin="0"', 'aria-valuemax="100"']) expect(rootHtml).toContain(kept);
    const tagOf = id => rootHtml.match(new RegExp(`<[^>]*data-testid="${id}"[^>]*>`))?.[0] ?? '';
    for (const [, attr] of OMITTED_TABLE) {
      expect(tagOf('extra')).not.toContain(attr);
      expect(tagOf('literal')).not.toContain(attr);
    }
    expect(tagOf('kept-bound')).toContain('aria-invalid');
    expect(tagOf('kept-bound')).toContain('writingsuggestions');
    expect(tagOf('kept-literal')).toContain('writingsuggestions');

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.addInitScript(watchAttributes);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      expect(await page.evaluate(() => ({
        startedBefore: globalThis.__startedBefore,
        adopted: globalThis.exact?.ready === true && globalThis.exact?.views instanceof Map,
        reusedList: globalThis.__served?.list !== null && document.querySelector('[data-testid="list"]') === globalThis.__served.list,
        reusedField: globalThis.__served?.field !== null && document.querySelector('[data-testid="field"]') === globalThis.__served.field,
        writes: globalThis.__drainWrites(),
      }))).toEqual({ startedBefore: false, adopted: true, reusedList: true, reusedField: true, writes: {} });

      const readAria = id => page.evaluate(t => Object.fromEntries([...document.querySelector(`[data-testid="${t}"]`).attributes].filter(a => a.name.startsWith('aria-')).map(a => [a.name, a.value])), id);
      const readHints = id => page.evaluate(([t, names]) => Object.fromEntries(names.map(n => [n, document.querySelector(`[data-testid="${t}"]`).getAttribute(n)])), [id, HINTS]);
      const readAgentProps = () => page.evaluate(async () => {
        const read = (globalThis.__readAgent ??= await globalThis.exact.attachReads());
        return Object.fromEntries((await read({ op: 'tree' })).nodes.filter(n => n.props?.testId).map(n => [n.props.testId, n.props]));
      });
      const checkOmittedTable = async filled => {
        const [{ dom, literal }, agent] = await Promise.all([
          page.evaluate(rows => {
            const lit = document.querySelector('[data-testid="literal"]');
            return {
              dom: rows.map(([id, attr]) => [id, attr, document.querySelector(`[data-testid="${id}"]`)?.getAttribute(attr) ?? null]),
              literal: rows.map(([, attr]) => [attr, lit?.getAttribute(attr) ?? null]),
            };
          }, OMITTED_TABLE),
          readAgentProps(),
        ]);
        for (let i = 0; i < OMITTED_TABLE.length; i++) {
          const [id, attr, prop, value] = OMITTED_TABLE[i];
          expect(dom[i], `dom ${id} ${attr}`).toEqual([id, attr, filled ? value : null]);
          expect(literal[i], `dom literal ${attr}`).toEqual([attr, null]);
          if (prop) {
            expect(agent[id]?.[prop], `agent ${id}.${prop}`).toBe(filled ? value : undefined);
            expect(agent.literal?.[prop], `agent literal.${prop}`).toBeUndefined();
          }
        }
        expect(agent['literal-link']?.accessibilityCurrent).toBeUndefined();
        return agent;
      };
      const axValue = async (role, name) => {
        const cdp = await page.context().newCDPSession(page);
        try { return (await cdp.send('Accessibility.getFullAXTree')).nodes.find(n => n.role?.value === role && n.name?.value === name)?.value?.value ?? null; }
        finally { await cdp.detach(); }
      };

      await checkOmittedTable(false);
      expect(await readAria('list')).toEqual({ 'aria-label': 'Fruits' });
      expect(await readAria('link')).toEqual({});
      expect(await readAria('save')).toEqual({});
      expect(await readAria('slider')).toEqual({ 'aria-label': 'Volume', 'aria-valuemin': '0', 'aria-valuemax': '100' });
      expect(await readAria('leaf')).toEqual({ 'aria-expanded': 'false' });
      expect(await readHints('field')).toEqual(ABSENT_HINTS);
      expect(await readAria('literal')).toEqual({ 'aria-label': 'Literal' });
      expect(await readHints('literal')).toEqual(ABSENT_HINTS);
      expect(await readAria('literal-link')).toEqual({});
      expect(await page.evaluate(() => {
        const bound = document.querySelector('[data-testid="kept-bound"]');
        const lit = document.querySelector('[data-testid="kept-literal"]');
        return {
          invalidAttr: bound.getAttribute('aria-invalid'),
          invalidMatches: bound.matches('[aria-invalid]'),
          wsBoundAttr: bound.getAttribute('writingsuggestions'),
          wsBoundEffective: bound.writingSuggestions,
          wsLitAttr: lit.getAttribute('writingsuggestions'),
          wsLitEffective: lit.writingSuggestions,
        };
      })).toEqual({
        invalidAttr: '',
        invalidMatches: true,
        wsBoundAttr: '',
        wsBoundEffective: 'true',
        wsLitAttr: '',
        wsLitEffective: 'true',
      });
      expect(await page.evaluate(() => { const i = document.querySelector('[data-testid="decor"]'); return [i.hasAttribute('alt'), i.getAttribute('alt')]; })).toEqual([true, '']);
      expect(await axValue('slider', 'Volume')).toBe(50);
      expect(await axValue('progressbar', 'Loading')).toBeNull();

      await page.locator('[data-testid="mount-fresh"]').click();
      await page.waitForSelector('[data-testid="fresh"]');
      expect(await readAria('fresh')).toEqual({ 'aria-label': 'Fresh' });
      expect(await readHints('fresh')).toEqual(ABSENT_HINTS);
      const freshAgent = (await readAgentProps()).fresh;
      for (const prop of ['accessibilityActiveDescendant', 'accessibilityValueNow']) {
        expect(freshAgent?.[prop], `agent fresh.${prop}`).toBeUndefined();
      }

      await page.locator('[data-testid="save"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="list"]')?.getAttribute('aria-activedescendant') === 'apple');
      await checkOmittedTable(true);
      expect(await readAria('list')).toEqual({ 'aria-label': 'Fruits', 'aria-activedescendant': 'apple' });
      expect(await readAria('link')).toEqual({ 'aria-current': 'page' });
      expect(await readAria('save')).toEqual({ 'aria-keyshortcuts': 'Control+S' });
      expect(await readAria('slider')).toEqual({ 'aria-label': 'Volume', 'aria-valuemin': '0', 'aria-valuemax': '100', 'aria-valuenow': '42' });
      expect(await readHints('field')).toEqual({ spellcheck: 'false', autocapitalize: 'words', autocorrect: 'off', enterkeyhint: 'search', inputmode: 'tel' });
      expect([await axValue('slider', 'Volume'), await axValue('progressbar', 'Loading')]).toEqual([42, 42]);

      await page.locator('[data-testid="zero"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="slider"]')?.getAttribute('aria-valuenow') === '0');
      expect((await readAgentProps()).slider?.accessibilityValueNow).toBe('0');
      expect([await axValue('slider', 'Volume'), await axValue('progressbar', 'Loading')]).toEqual([0, 0]);

      await page.locator('[data-testid="clear"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="list"]')?.hasAttribute('aria-activedescendant'));
      await checkOmittedTable(false);
      expect(await readAria('list')).toEqual({ 'aria-label': 'Fruits' });
      expect(await readAria('link')).toEqual({});
      expect(await readAria('save')).toEqual({});
      expect(await readAria('slider')).toEqual({ 'aria-label': 'Volume', 'aria-valuemin': '0', 'aria-valuemax': '100' });
      expect(await readHints('field')).toEqual(ABSENT_HINTS);
      expect([await axValue('slider', 'Volume'), await axValue('progressbar', 'Loading')]).toEqual([50, null]);
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const MARKDOWN_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state on = false
  action fill
    on = true
  action clear
    on = false
  view
    column autocorrect="off" spellcheck="false"
      textarea value="hello" markup="markdown" autocorrect=(on ? "off" : "") spellcheck=(on ? "false" : "") autocapitalize=(on ? "words" : "") testId="md"
      button "Fill" press=fill testId="fill"
      button "Clear" press=clear testId="clear"
`;

chromeTest('Markdown editor preserves absent field hints on install and after clearing so ancestor settings apply', async () => {
  await renderedPages(MARKDOWN_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const textareaTag = pageHtml.match(/<textarea[^>]*>/)?.[0] ?? '';
    for (const attr of ['autocorrect', 'spellcheck', 'autocapitalize']) expect(textareaTag).not.toContain(attr);

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true && !!document.querySelector('[data-testid="md"]')?.exactMarkup, null, { timeout: 10000 });
      const read = () => page.evaluate(() => {
        const el = document.querySelector('[data-testid="md"]');
        return {
          autocorrect: el.getAttribute('autocorrect'),
          spellcheck: el.getAttribute('spellcheck'),
          autocapitalize: el.getAttribute('autocapitalize'),
          writingsuggestions: el.getAttribute('writingsuggestions'),
          effectiveSpellcheck: el.spellcheck,
        };
      });
      expect(await read()).toEqual({
        autocorrect: null, spellcheck: null, autocapitalize: null, writingsuggestions: null, effectiveSpellcheck: false,
      });
      await page.locator('[data-testid="fill"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.getAttribute('autocorrect') === 'off');
      expect(await read()).toEqual({
        autocorrect: 'off', spellcheck: 'false', autocapitalize: 'words', writingsuggestions: null, effectiveSpellcheck: false,
      });
      await page.locator('[data-testid="clear"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.getAttribute('autocorrect') === null);
      expect(await read()).toEqual({
        autocorrect: null, spellcheck: null, autocapitalize: null, writingsuggestions: null, effectiveSpellcheck: false,
      });
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const REFERENCES_AND_TABS_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state empty = ""
  state custom = false
  state sameHeading = false
  action fill
    custom = true
    sameHeading = false
  action fillSame
    custom = false
    sameHeading = true
  action clear
    custom = false
    sameHeading = false
  view
    column navigationBack="nav" navigationKey="sheet"
      row role="tablist" aria-orientation=(custom ? "vertical" : "") testId="tablist"
        button role="tab" aria-controls=(custom ? "panel-c" : "") testId="empty-tab"
          text "First"
        button role="tab" aria-controls="panel-b" aria-selected=true testId="second-tab"
          text "Second"
      column role="tabpanel" id=empty testId="empty-panel"
        column navigationKey="first"
          text "First route" testId="first-route-text"
      column role="tabpanel" id="panel-b" testId="second-panel"
        column navigationKey="base"
          header
            h1 "Base"
        column navigationKey="sheet" navigationPresentation="modal" aria-labelledby=(sameHeading ? "sheet-heading" : (custom ? "custom-heading" : "")) aria-label=(sameHeading ? "Fallback" : "") testId="sheet"
          header
            h2 "Sheet Title" id="sheet-heading"
          text "Custom Heading" id="custom-heading"
          button "Action" aria-label=(custom ? "Custom Action" : "") testId="empty-label"
          image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/%3E" width=1 height=1 alt=(custom ? "Photo" : "") testId="decor-bound"
          button "Fill" press=fill testId="fill-refs"
          button "Same" press=fillSame testId="fill-same-heading"
          button "Clear" press=clear testId="clear-refs"
`;

const SHEET_SHELL_WRITES = new Set([
  'div:data-exact-tab-bar-placed', 'div:data-exact-sidebar', 'tablist:data-exact-sidebar-tabs',
  'second-panel:data-exact-scrim', 'tablist:inert', 'div:data-exact-covered',
  'sheet:data-exact-dialog', 'sheet:role', 'sheet:aria-modal', 'sheet:aria-labelledby',
]);

chromeTest('empty ARIA references, orientation and labels omit on mount/update, never pair empty tab ids, and preserve decorative img alt=""', async () => {
  await renderedPages(REFERENCES_AND_TABS_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    const tagOf = id => rootHtml.match(new RegExp(`<[^>]*data-testid="${id}"[^>]*>`))?.[0] ?? '';
    expect(tagOf('tablist')).not.toContain('aria-orientation');
    expect(tagOf('empty-tab')).not.toContain('aria-controls');
    expect(tagOf('sheet')).not.toContain('aria-labelledby');
    expect(tagOf('empty-label')).not.toContain('aria-label');
    expect(tagOf('decor-bound')).toContain(' alt');
    // An empty `aria-controls=""` must not pair with a `tabpanel` whose `id` is `""`.
    expect(tagOf('empty-panel')).not.toContain('inert');
    expect(tagOf('empty-panel')).not.toContain('visibility:hidden');
    expect(rootHtml).toContain('First route');

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
      await page.addInitScript(watchAttributes);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await page.waitForFunction(
        () => document.querySelector('[data-testid="sheet"]')?.getAttribute('aria-modal') === 'true',
        null,
        { timeout: 10000 },
      );
      const snapshot = () => page.evaluate(() => {
        const q = id => document.querySelector(`[data-testid="${id}"]`);
        const img = q('decor-bound');
        return {
          orientation: q('tablist').getAttribute('aria-orientation'),
          controls: q('empty-tab').getAttribute('aria-controls'),
          emptyPanelInert: q('empty-panel').hasAttribute('inert'),
          emptyPanelText: q('first-route-text')?.textContent ?? null,
          sheetLabelledBy: q('sheet').getAttribute('aria-labelledby'),
          sheetLabel: q('sheet').getAttribute('aria-label'),
          sheetDialog: q('sheet').getAttribute('data-exact-dialog'),
          label: q('empty-label').getAttribute('aria-label'),
          imgHasAlt: img.hasAttribute('alt'),
          imgAlt: img.getAttribute('alt'),
        };
      });
      const adoption = await page.evaluate(() => ({
        startedBefore: globalThis.__startedBefore,
        reused: ['tablist', 'empty-tab', 'empty-panel', 'sheet', 'empty-label', 'decor-bound'].every(
          id => globalThis.__served?.[id] && document.querySelector(`[data-testid="${id}"]`) === globalThis.__served[id],
        ),
        writes: globalThis.__drainWrites(),
      }));
      expect(adoption.startedBefore).toBe(false);
      expect(adoption.reused).toBe(true);
      const nonShellWrites = Object.fromEntries(Object.entries(adoption.writes).filter(([k]) => !SHEET_SHELL_WRITES.has(k)));
      expect(nonShellWrites).toEqual({});
      expect(await snapshot()).toEqual({
        orientation: null,
        controls: null,
        emptyPanelInert: false,
        emptyPanelText: 'First route',
        sheetLabelledBy: 'sheet-heading',
        sheetLabel: null,
        sheetDialog: 'named',
        label: null,
        imgHasAlt: true,
        imgAlt: '',
      });

      // Author explicitly binds `aria-labelledby` to the same ID the host's
      // fallback already wrote, alongside `aria-label="Fallback"`: the authored
      // `aria-labelledby` must survive instead of being stripped as host-owned.
      await page.locator('[data-testid="fill-same-heading"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="sheet"]')?.getAttribute('aria-label') === 'Fallback');
      expect(await snapshot()).toEqual({
        orientation: null,
        controls: null,
        emptyPanelInert: false,
        emptyPanelText: 'First route',
        sheetLabelledBy: 'sheet-heading',
        sheetLabel: 'Fallback',
        sheetDialog: '',
        label: null,
        imgHasAlt: true,
        imgAlt: '',
      });

      await page.locator('[data-testid="fill-refs"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="empty-tab"]')?.getAttribute('aria-controls') === 'panel-c');
      expect(await snapshot()).toEqual({
        orientation: 'vertical',
        controls: 'panel-c',
        emptyPanelInert: false,
        emptyPanelText: 'First route',
        sheetLabelledBy: 'custom-heading',
        sheetLabel: null,
        sheetDialog: '',
        label: 'Custom Action',
        imgHasAlt: true,
        imgAlt: 'Photo',
      });

      await page.locator('[data-testid="clear-refs"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="empty-tab"]')?.hasAttribute('aria-controls'));
      expect(await snapshot()).toEqual({
        orientation: null,
        controls: null,
        emptyPanelInert: false,
        emptyPanelText: 'First route',
        sheetLabelledBy: 'sheet-heading',
        sheetLabel: null,
        sheetDialog: 'named',
        label: null,
        imgHasAlt: true,
        imgAlt: '',
      });
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const PERSISTED_BRANCH_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state empty = false persist
  action toggle
    empty = !empty
  view
    column
      if empty
        input value="" aria-label="Field" spellcheck="" aria-activedescendant="" testId="fld"
      else
        input value="" aria-label="Field" spellcheck="true" aria-activedescendant="apple" testId="fld"
      if empty
        text "Plain" testId="drop"
      else
        text "WithEmpty" aria-current="" testId="drop"
      button "Toggle" press=toggle testId="toggle"
`;

chromeTest('persisted-branch adoption clears stale literal-omitted attributes on a reused element', async () => {
  await renderedPages(PERSISTED_BRANCH_SOURCE, async (_, html, dist) => {
    const servedTag = html('').match(/<input[^>]*data-testid="fld"[^>]*>/)?.[0] ?? '';
    expect(servedTag).toContain('spellcheck="true"');
    expect(servedTag).toContain('aria-activedescendant="apple"');

    let stripMarkers = false;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === '/' && stripMarkers) {
        return new Response(html('').replace(/<!--(?:a[01]|\/a|e(?:! | [^>]*)?|\/e|r|\/r)?-->/g, ''), { headers: { 'content-type': 'text/html' } });
      }
      return new Response(Bun.file(resolve(dist, path.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.addInitScript(watchAttributes);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      const read = () => page.evaluate(async () => {
        const el = document.querySelector('[data-testid="fld"]');
        const drop = document.querySelector('[data-testid="drop"]');
        const readAgent = (globalThis.__readAgent ??= await globalThis.exact.attachReads());
        const nodes = (await readAgent({ op: 'tree' })).nodes;
        const props = nodes.find(n => n.props?.testId === 'fld')?.props ?? {};
        const dropProps = nodes.find(n => n.props?.testId === 'drop')?.props ?? {};
        return {
          reused: globalThis.__served?.fld != null && el === globalThis.__served.fld,
          reusedDrop: globalThis.__served?.drop != null && drop === globalThis.__served.drop,
          dom: { spellcheck: el.getAttribute('spellcheck'), active: el.getAttribute('aria-activedescendant') },
          activeProp: props.accessibilityActiveDescendant,
          dropCurrent: dropProps.accessibilityCurrent,
        };
      });
      expect(await read()).toEqual({
        reused: true,
        reusedDrop: true,
        dom: { spellcheck: 'true', active: 'apple' },
        activeProp: 'apple',
        dropCurrent: undefined,
      });
      expect(await page.evaluate(() => globalThis.__drainWrites())).toEqual({});

      await page.locator('[data-testid="toggle"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="fld"]')?.hasAttribute('spellcheck'));
      const afterToggle = await read();
      expect(afterToggle.dom).toEqual({ spellcheck: null, active: null });
      expect(afterToggle.activeProp).toBeUndefined();
      expect(afterToggle.dropCurrent).toBeUndefined();

      // Marked pages abandon cross-arm adoption and rebuild cleanly; legacy unmarked pages clear stale attributes in place.
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await read()).toEqual({
        reused: false,
        reusedDrop: false,
        dom: { spellcheck: null, active: null },
        activeProp: undefined,
        dropCurrent: undefined,
      });

      stripMarkers = true;
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await read()).toEqual({
        reused: true,
        reusedDrop: true,
        dom: { spellcheck: null, active: null },
        activeProp: undefined,
        dropCurrent: undefined,
      });
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const LAZY_ROWS_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state items = ["first", "second", "third"]
  state cur = ""
  state hint = ""
  action fill
    cur = "page"
    hint = "false"
  view
    column
      text "**Bold** *italic*" markup="markdown" aria-description="" testId="md-text"
      text markup="markdown" aria-description="" testId="md-runs"
        text "One" aria-keyshortcuts="" testId="md-run-1"
        text "Two" testId="md-run-2"
      list
        text "Lead" aria-keyshortcuts="" testId="list-lead"
        for item in items key=item
          column aria-current=cur testId=("li-" + item)
            input value="" aria-label=item spellcheck=hint testId=("li-" + item + "-input")
      column
        for item in items key=item
          column aria-current=cur aria-activedescendant="" testId=item
            text markup="markdown"
              text "Run A"
              text "Run B"
            text item
            input value="" aria-label=item spellcheck=hint autocapitalize="" testId=(item + "-input")
      button "Fill" press=fill testId="fill"
`;

chromeTest('held-adoption keyed rows omit empty attributes with no checkpoint side-record and zero adoption writes', async () => {
  await renderedPages(LAZY_ROWS_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    for (const attr of ['aria-current', 'aria-activedescendant', 'aria-description', 'aria-keyshortcuts', 'spellcheck', 'autocapitalize']) {
      expect(rootHtml).not.toContain(attr);
    }
    const checkpointJson = JSON.parse(/<script type="application\/vnd\.exact\.checkpoint"[^>]*>([\s\S]*?)<\/script>/.exec(pageHtml)?.[1] ?? '{}');
    expect(checkpointJson.omitted).toBeUndefined();

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.addInitScript(watchAttributes);
      await page.addInitScript(() => {
        const pending = (globalThis.__pendingAdoptionTasks = []);
        const origNow = performance.now.bind(performance);
        const origPostTask = globalThis.scheduler?.postTask?.bind(globalThis.scheduler);
        let step = 0;
        globalThis.__restoreAdoptionClock = () => { performance.now = origNow; };
        performance.now = () => {
          const root = document.getElementById('exact-root');
          if (root?.firstElementChild?.$exactTree) return origNow() + (step += 25);
          return origNow();
        };
        Object.defineProperty(globalThis, 'scheduler', {
          value: {
            postTask(fn, opts) {
              if (document.getElementById('exact-root')?.firstElementChild?.$exactTree) {
                return new Promise(resolve => pending.push(() => resolve(fn())));
              }
              return origPostTask ? origPostTask(fn, opts) : Promise.resolve().then(fn);
            },
          },
          configurable: true,
        });
        // Verify startup (`read` + `mount`) never scans waiting rows' descendants.
        globalThis.__waitingChildReads = 0;
        document.addEventListener('readystatechange', () => {
          if (document.readyState !== 'interactive') return;
          for (const id of ['second', 'third', 'li-second', 'li-third']) {
            const el = document.querySelector(`[data-testid="${id}"]`);
            if (!el) continue;
            for (const prop of ['children', 'childNodes', 'firstElementChild']) {
              const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)
                ?? Object.getOwnPropertyDescriptor(Node.prototype, prop);
              Object.defineProperty(el, prop, {
                configurable: true,
                get() {
                  if (!globalThis.exact?.ready) globalThis.__waitingChildReads++;
                  return desc.get.call(this);
                },
              });
            }
          }
        });
      });
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await page.evaluate(() => globalThis.__waitingChildReads)).toBe(0);

      const readState = () => page.evaluate(async () => {
        const readAgent = (globalThis.__readAgent ??= await globalThis.exact.attachReads());
        const nodes = (await readAgent({ op: 'tree' })).nodes;
        const byId = Object.fromEntries(nodes.filter(n => n.props?.testId).map(n => [n.props.testId, n.props]));
        const secondNode = nodes.find(n => n.props?.testId === 'second');
        const secondDetail = secondNode ? (await readAgent({ op: 'layout', id: secondNode.id })).node?.props ?? {} : {};
        const el = id => document.querySelector(`[data-testid="${id}"]`);
        return {
          pending: globalThis.__pendingAdoptionTasks.length,
          adopted: ['first', 'second', 'third', 'li-second'].map(id => el(id)?.$exactTree === true),
          domRows: ['first', 'second', 'third'].map(id => [el(id)?.getAttribute('aria-current'), el(id)?.getAttribute('aria-activedescendant')]),
          agentRows: ['first', 'second', 'third'].map(id => [byId[id]?.accessibilityCurrent, byId[id]?.accessibilityActiveDescendant]),
          liSecondCurrent: byId['li-second']?.accessibilityCurrent,
          secondLayout: [secondDetail.accessibilityCurrent, secondDetail.accessibilityActiveDescendant],
          domInputs: ['first', 'second', 'third'].map(id => [el(id + '-input')?.getAttribute('spellcheck'), el(id + '-input')?.getAttribute('autocapitalize')]),
          mdDesc: byId['md-text']?.accessibilityHint,
          mdRunsDesc: byId['md-runs']?.accessibilityHint,
          leadShortcut: byId['list-lead']?.accessibilityKeyShortcuts,
        };
      });

      // Before releasing the pending adoption task: row 0 adopted, rows 1 and 2 await adoption,
      // and passive `tree`/`layout` report what the DOM carries consistently across all rows.
      expect(await readState()).toEqual({
        pending: 1,
        adopted: [true, false, false, false],
        domRows: [[null, null], [null, null], [null, null]],
        agentRows: [[undefined, undefined], [undefined, undefined], [undefined, undefined]],
        liSecondCurrent: undefined,
        secondLayout: [undefined, undefined],
        domInputs: [[null, null], [null, null], [null, null]],
        mdDesc: undefined,
        mdRunsDesc: undefined,
        leadShortcut: undefined,
      });

      // Release the pending adoption task and verify zero DOM attribute writes and identical tree props.
      await page.evaluate(() => {
        globalThis.__restoreAdoptionClock();
        const tasks = globalThis.__pendingAdoptionTasks;
        for (let i = 0; tasks.length && i < 16; i++) tasks.shift()();
      });
      await page.waitForFunction(() => globalThis.exact.inflight.n === 0, null, { timeout: 10000 });
      expect(await readState()).toEqual({
        pending: 0,
        adopted: [true, true, true, true],
        domRows: [[null, null], [null, null], [null, null]],
        agentRows: [[undefined, undefined], [undefined, undefined], [undefined, undefined]],
        liSecondCurrent: undefined,
        secondLayout: [undefined, undefined],
        domInputs: [[null, null], [null, null], [null, null]],
        mdDesc: undefined,
        mdRunsDesc: undefined,
        leadShortcut: undefined,
      });
      expect(await page.evaluate(() => globalThis.__drainWrites())).toEqual({});

      // Updating bound values propagates to every adopted row while keeping literal "" omitted.
      await page.locator('[data-testid="fill"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="third"]')?.getAttribute('aria-current') === 'page');
      expect(await readState()).toEqual({
        pending: 0,
        adopted: [true, true, true, true],
        domRows: [['page', null], ['page', null], ['page', null]],
        agentRows: [['page', undefined], ['page', undefined], ['page', undefined]],
        liSecondCurrent: 'page',
        secondLayout: ['page', undefined],
        domInputs: [['false', null], ['false', null], ['false', null]],
        mdDesc: undefined,
        mdRunsDesc: undefined,
        leadShortcut: undefined,
      });
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const PRODUCTION_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state on = false
  state empty = false persist
  action fill
    on = true
  action clear
    on = false
  action toggleBranch
    empty = !empty
  view
    column autocorrect="off" spellcheck="false"
      input value="" aria-label="Lit" spellcheck="" aria-activedescendant="" testId="lit"
      input value="" aria-label="Dyn" spellcheck=(on ? "false" : "") aria-current=(on ? "page" : "") testId="dyn"
      if empty
        input value="" aria-label="Branch" spellcheck="" testId="branch"
      else
        input value="" aria-label="Branch" spellcheck="true" testId="branch"
      textarea value="hello" markup="markdown" spellcheck=(on ? "false" : "") testId="md"
      button "Fill" press=fill testId="fill"
      button "Clear" press=clear testId="clear"
      button "Branch" press=toggleBranch testId="toggle-branch"
`;

chromeTest('production builds ship no omitted-attribute record while keeping empty-attribute removal', async () => {
  const root = resolve(import.meta.dir, '../..');
  const tmp = mkdtempSync(resolve(root, 'target/prod-omitted-'));
  const browser = await suiteBrowser();
  try {
    writeFileSync(resolve(tmp, 'app.json'), JSON.stringify({ name: 'Prod Omitted', app: { id: 'test.prod.omitted', name: 'Prod Omitted' }, host: { web: {} } }));
    writeFileSync(resolve(tmp, 'app.contract'), PRODUCTION_SOURCE);
    for (const renderMode of ['none', 'js']) {
      const dist = resolve(tmp, `dist-${renderMode}`);
      mkdirSync(dist, { recursive: true });
      const built = spawnSync(
        process.execPath,
        ['host/web-js/build.mjs', 'prod-omitted', '--out', dist, '--render', renderMode, '--production'],
        { cwd: root, env: { ...process.env, EXACT_APP_DIR: tmp }, encoding: 'utf8' },
      );
      expect({ renderMode, status: built.status, err: built.status ? built.stdout + built.stderr : '' }).toEqual({ renderMode, status: 0, err: '' });
      for (const file of readdirSync(dist).filter(f => f.endsWith('.js'))) {
        const code = readFileSync(resolve(dist, file), 'utf8');
        for (const symbol of ['$omitted', '$omittedTree', '$servedOmitted', 'waitingOmitted']) {
          expect(code, `${renderMode} ${file} must not ship ${symbol}`).not.toContain(symbol);
        }
      }
      if (renderMode === 'js') {
        const pageHtml = readFileSync(resolve(dist, 'index.html'), 'utf8');
        const cp = /<script type="application\/vnd\.exact\.checkpoint"[^>]*>([\s\S]*?)<\/script>/.exec(pageHtml)?.[1] ?? '';
        expect(cp).not.toContain('"omitted"');
      }
      const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
        return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
      } });
      try {
        const page = await browser.newPage();
        await page.goto(server.url.href);
        await page.waitForFunction(() => globalThis.exact?.ready === true && !!document.querySelector('[data-testid="md"]')?.exactMarkup, null, { timeout: 10000 });
        const snap = () => page.evaluate(() => {
          const el = id => document.querySelector(`[data-testid="${id}"]`);
          return {
            lit: [el('lit').getAttribute('spellcheck'), el('lit').getAttribute('aria-activedescendant'), el('lit').$omitted],
            dyn: [el('dyn').getAttribute('spellcheck'), el('dyn').getAttribute('aria-current'), el('dyn').$omitted],
            branch: [el('branch').getAttribute('spellcheck'), el('branch').$omitted],
            md: [el('md').getAttribute('spellcheck'), el('md').spellcheck, el('md').$omitted],
          };
        });
        expect(await snap()).toEqual({
          lit: [null, null, undefined],
          dyn: [null, null, undefined],
          branch: ['true', undefined],
          md: [null, false, undefined],
        });
        await page.locator('[data-testid="fill"]').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="dyn"]')?.getAttribute('spellcheck') === 'false');
        expect(await snap()).toEqual({
          lit: [null, null, undefined],
          dyn: ['false', 'page', undefined],
          branch: ['true', undefined],
          md: ['false', false, undefined],
        });
        await page.locator('[data-testid="clear"]').click();
        await page.waitForFunction(() => !document.querySelector('[data-testid="dyn"]')?.hasAttribute('spellcheck'));
        expect(await snap()).toEqual({
          lit: [null, null, undefined],
          dyn: [null, null, undefined],
          branch: ['true', undefined],
          md: [null, false, undefined],
        });
        if (renderMode === 'js') {
          await page.locator('[data-testid="toggle-branch"]').click();
          await page.waitForFunction(() => !document.querySelector('[data-testid="branch"]')?.hasAttribute('spellcheck'));
          await page.reload();
          await page.waitForFunction(() => globalThis.exact?.ready === true && !!document.querySelector('[data-testid="md"]')?.exactMarkup, null, { timeout: 10000 });
          expect(await page.evaluate(() => {
            const b = document.querySelector('[data-testid="branch"]');
            return [b.getAttribute('spellcheck'), b.$omitted];
          })).toEqual([null, undefined]);
        }
        await page.close();
      } finally { server.stop(true); }
    }
  } finally {
    await browser.close();
    rmSync(tmp, { recursive: true, force: true });
  }
}, 180_000);

const OPTION_BOOL_ARIA_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state opt: option<bool> = none
  state hasChildren = false
  state open = false
  state dropBranch = false persist
  action toFalse
    opt = some(false)
    hasChildren = true
    open = false
  action toTrue
    opt = some(true)
    hasChildren = true
    open = true
  action clear
    opt = none
    hasChildren = false
  action toggleBranch
    dropBranch = !dropBranch
  view
    column
      column role="tree" aria-label="Files"
        text "notes.txt" role="treeitem" aria-expanded=none tabindex=0 testId="leaf-lit"
        text "folder" role="treeitem" aria-expanded=(hasChildren ? some(open) : none) tabindex=0 testId="leaf-dyn"
        text "expanded.txt" role="treeitem" aria-expanded=some(true) tabindex=0 testId="leaf-true"
        text "collapsed.txt" role="treeitem" aria-expanded=some(false) tabindex=0 testId="leaf-false"
      column testId="all-opt" aria-checked=opt aria-selected=opt aria-expanded=opt aria-disabled=opt aria-busy=opt aria-hidden=opt aria-modal=opt aria-required=opt aria-atomic=opt aria-pressed=opt aria-invalid=opt aria-haspopup=opt aria-current=opt
      box role="checkbox" aria-checked=opt background-color="rgb(10, 20, 30)" testId="chk-box"
        :checked
          background-color = "rgb(100, 110, 120)"
      box role="option" aria-selected=opt background-color="rgb(10, 20, 30)" testId="sel-box"
        :checked
          background-color = "rgb(130, 140, 150)"
      box role="button" aria-pressed=opt background-color="rgb(10, 20, 30)" testId="prs-box"
        :checked
          background-color = "rgb(160, 170, 180)"
      if dropBranch
        text "Branch" role="treeitem" aria-expanded=none tabindex=0 testId="branch"
      else
        text "Branch" role="treeitem" aria-expanded=some(true) tabindex=0 testId="branch"
      button "False" press=toFalse testId="to-false"
      button "True" press=toTrue testId="to-true"
      button "Clear" press=clear testId="clear"
      button "ToggleBranch" press=toggleBranch testId="toggle-branch"
`;

const OPTION_BOOL_ATTRS = [
  'aria-checked',
  'aria-selected',
  'aria-expanded',
  'aria-disabled',
  'aria-busy',
  'aria-hidden',
  'aria-modal',
  'aria-required',
  'aria-atomic',
  'aria-pressed',
  'aria-invalid',
  'aria-haspopup',
  'aria-current',
];

chromeTest('option<bool> ARIA attributes omit on none, flip live, drive :checked and Chromium AX tree, and adopt without writes', async () => {
  await renderedPages(OPTION_BOOL_ARIA_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    const tagOf = id => rootHtml.match(new RegExp(`<[^>]*data-testid="${id}"[^>]*>`))?.[0] ?? '';
    expect(tagOf('leaf-lit')).not.toContain('aria-expanded');
    expect(tagOf('leaf-dyn')).not.toContain('aria-expanded');
    expect(tagOf('leaf-true')).toContain('aria-expanded="true"');
    expect(tagOf('leaf-false')).toContain('aria-expanded="false"');
    for (const attr of OPTION_BOOL_ATTRS) expect(tagOf('all-opt')).not.toContain(attr);
    expect(tagOf('branch')).toContain('aria-expanded="true"');

    let stripMarkers = false;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === '/' && stripMarkers) {
        return new Response(html('').replace(/<!--(?:a[01]|\/a|e(?:! | [^>]*)?|\/e|r|\/r)?-->/g, ''), { headers: { 'content-type': 'text/html' } });
      }
      return new Response(Bun.file(resolve(dist, path.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.addInitScript(watchAttributes);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      expect(await page.evaluate(() => ({
        startedBefore: globalThis.__startedBefore,
        reusedLeaf: globalThis.__served?.['leaf-dyn'] != null && document.querySelector('[data-testid="leaf-dyn"]') === globalThis.__served['leaf-dyn'],
        reusedAll: globalThis.__served?.['all-opt'] != null && document.querySelector('[data-testid="all-opt"]') === globalThis.__served['all-opt'],
        writes: globalThis.__drainWrites(),
      }))).toEqual({ startedBefore: false, reusedLeaf: true, reusedAll: true, writes: {} });

      const readAria = id => page.evaluate(t => Object.fromEntries([...document.querySelector(`[data-testid="${t}"]`).attributes].filter(a => a.name.startsWith('aria-')).map(a => [a.name, a.value])), id);
      const readBg = id => page.evaluate(t => getComputedStyle(document.querySelector(`[data-testid="${t}"]`)).backgroundColor, id);
      const readAgent = () => page.evaluate(async () => {
        const read = (globalThis.__readAgent ??= await globalThis.exact.attachReads());
        return Object.fromEntries((await read({ op: 'tree' })).nodes.filter(n => n.props?.testId).map(n => [n.props.testId, n.props]));
      });
      const axExpanded = async name => {
        const cdp = await page.context().newCDPSession(page);
        try {
          const node = (await cdp.send('Accessibility.getFullAXTree')).nodes.find(n => n.role?.value === 'treeitem' && n.name?.value === name);
          if (!node) return 'MISSING';
          const prop = node.properties?.find(p => p.name === 'expanded');
          return prop ? prop.value.value : null;
        } finally { await cdp.detach(); }
      };

      expect(await readAria('leaf-lit')).toEqual({});
      expect(await readAria('leaf-dyn')).toEqual({});
      expect(await readAria('leaf-true')).toEqual({ 'aria-expanded': 'true' });
      expect(await readAria('leaf-false')).toEqual({ 'aria-expanded': 'false' });
      expect(await readAria('all-opt')).toEqual({});
      expect([await axExpanded('notes.txt'), await axExpanded('folder'), await axExpanded('expanded.txt'), await axExpanded('collapsed.txt')])
        .toEqual([null, null, true, false]);
      expect([await readBg('chk-box'), await readBg('sel-box'), await readBg('prs-box')])
        .toEqual(['rgb(10, 20, 30)', 'rgb(10, 20, 30)', 'rgb(10, 20, 30)']);
      const agentNone = (await readAgent())['all-opt'];
      for (const k of ['accessibilityDisabled', 'accessibilityBusy', 'accessibilityElementsHidden', 'accessibilityModal', 'accessibilityPressed', 'accessibilityInvalid', 'accessibilityCurrent']) {
        expect(agentNone?.[k], `none ${k}`).toBeUndefined();
      }

      await page.locator('[data-testid="to-false"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="leaf-dyn"]')?.getAttribute('aria-expanded') === 'false');
      expect(await readAria('leaf-dyn')).toEqual({ 'aria-expanded': 'false' });
      expect(await readAria('all-opt')).toEqual(Object.fromEntries(OPTION_BOOL_ATTRS.map(a => [a, 'false'])));
      expect(await axExpanded('folder')).toBe(false);
      expect([await readBg('chk-box'), await readBg('sel-box'), await readBg('prs-box')])
        .toEqual(['rgb(10, 20, 30)', 'rgb(10, 20, 30)', 'rgb(10, 20, 30)']);
      const agentFalse = (await readAgent())['all-opt'];
      expect([agentFalse?.accessibilityPressed, agentFalse?.accessibilityInvalid, agentFalse?.accessibilityCurrent]).toEqual(['false', 'false', 'false']);

      await page.locator('[data-testid="to-true"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="leaf-dyn"]')?.getAttribute('aria-expanded') === 'true');
      expect(await readAria('leaf-dyn')).toEqual({ 'aria-expanded': 'true' });
      expect(await readAria('all-opt')).toEqual(Object.fromEntries(OPTION_BOOL_ATTRS.map(a => [a, 'true'])));
      expect(await axExpanded('folder')).toBe(true);
      expect([await readBg('chk-box'), await readBg('sel-box'), await readBg('prs-box')])
        .toEqual(['rgb(100, 110, 120)', 'rgb(130, 140, 150)', 'rgb(160, 170, 180)']);
      const agentTrue = (await readAgent())['all-opt'];
      for (const k of ['accessibilityDisabled', 'accessibilityBusy', 'accessibilityElementsHidden', 'accessibilityModal']) {
        expect(agentTrue?.[k], `true ${k}`).toBe(true);
      }
      expect([agentTrue?.accessibilityPressed, agentTrue?.accessibilityInvalid, agentTrue?.accessibilityCurrent]).toEqual(['true', 'true', 'true']);

      await page.locator('[data-testid="clear"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="leaf-dyn"]')?.hasAttribute('aria-expanded'));
      expect(await readAria('leaf-dyn')).toEqual({});
      expect(await readAria('all-opt')).toEqual({});
      expect(await axExpanded('folder')).toBeNull();
      expect([await readBg('chk-box'), await readBg('sel-box'), await readBg('prs-box')])
        .toEqual(['rgb(10, 20, 30)', 'rgb(10, 20, 30)', 'rgb(10, 20, 30)']);
      const agentCleared = (await readAgent())['all-opt'];
      for (const k of ['accessibilityDisabled', 'accessibilityBusy', 'accessibilityElementsHidden', 'accessibilityModal', 'accessibilityPressed', 'accessibilityInvalid', 'accessibilityCurrent']) {
        expect(agentCleared?.[k], `cleared ${k}`).toBeUndefined();
      }

      // Persisted branch reload: marked pages rebuild fresh, legacy unmarked pages clear stale aria-expanded in place.
      await page.locator('[data-testid="toggle-branch"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="branch"]')?.hasAttribute('aria-expanded'));
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await page.evaluate(() => ({
        reused: globalThis.__served?.branch != null && document.querySelector('[data-testid="branch"]') === globalThis.__served.branch,
        attr: document.querySelector('[data-testid="branch"]')?.getAttribute('aria-expanded'),
      }))).toEqual({ reused: false, attr: null });
      stripMarkers = true;
      await page.reload();
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      expect(await page.evaluate(() => ({
        reused: globalThis.__served?.branch != null && document.querySelector('[data-testid="branch"]') === globalThis.__served.branch,
        attr: document.querySelector('[data-testid="branch"]')?.getAttribute('aria-expanded'),
      }))).toEqual({ reused: true, attr: null });
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const MARKDOWN_ARIA_DISABLED_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state text = "Hello"
  state off = false
  state ad: option<bool> = none
  action setAdTrue
    ad = some(true)
  action setAdFalse
    ad = some(false)
  action clearAd
    ad = none
  action toggleDisabled
    off = !off
  view
    column
      textarea value=text markup="markdown" aria-label="Notes" disabled=off aria-disabled=ad testId="md"
      input type="checkbox" checked=true aria-checked=none aria-label="Optional checkbox" testId="cb-none"
      input type="checkbox" checked=true aria-checked=false aria-label="Bool checkbox" testId="cb-bool"
      button "AdTrue" press=setAdTrue testId="ad-true"
      button "AdFalse" press=setAdFalse testId="ad-false"
      button "AdClear" press=clearAd testId="ad-clear"
      button "ToggleDis" press=toggleDisabled testId="toggle-dis"
`;

chromeTest('Markdown editor preserves authored aria-disabled and applies disabled override only while disabled, and a checkbox exposes its checked state whatever aria-checked says', async () => {
  await renderedPages(MARKDOWN_ARIA_DISABLED_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    const tagOf = id => rootHtml.match(new RegExp(`<[^>]*data-testid="${id}"[^>]*>`))?.[0] ?? '';
    expect(tagOf('md')).not.toContain('aria-disabled');
    expect(tagOf('cb-none')).toContain('aria-checked="true"');
    expect(tagOf('cb-bool')).toContain('aria-checked="true"');

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true && !!document.querySelector('[data-testid="md"]')?.exactMarkup, null, { timeout: 10000 });

      const mdAttr = () => page.evaluate(() => document.querySelector('[data-testid="md"]')?.getAttribute('aria-disabled'));
      expect(await page.evaluate(() => ({
        none: document.querySelector('[data-testid="cb-none"]')?.getAttribute('aria-checked'),
        bool: document.querySelector('[data-testid="cb-bool"]')?.getAttribute('aria-checked'),
      }))).toEqual({ none: 'true', bool: 'true' });
      const cdp = await page.context().newCDPSession(page);
      try {
        const ax = (await cdp.send('Accessibility.getFullAXTree')).nodes;
        const checkedOf = name => ax.find(n => n.role?.value === 'checkbox' && n.name?.value === name)
          ?.properties?.find(p => p.name === 'checked')?.value?.value;
        expect([checkedOf('Optional checkbox'), checkedOf('Bool checkbox')]).toEqual(['true', 'true']);
      } finally { await cdp.detach(); }

      // Enabled editor with aria-disabled=none -> some(true) -> none.
      expect(await mdAttr()).toBeNull();
      await page.locator('[data-testid="ad-true"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.getAttribute('aria-disabled') === 'true');
      expect(await mdAttr()).toBe('true');
      await page.locator('[data-testid="ad-clear"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="md"]')?.hasAttribute('aria-disabled'));
      expect(await mdAttr()).toBeNull();

      // disabled=true overrides aria-disabled to "true", and disabled=false restores absent.
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      expect(await mdAttr()).toBe('true');
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      expect(await mdAttr()).toBeNull();

      // disabled=true over aria-disabled=some(false) restores "false" on re-enable.
      await page.locator('[data-testid="ad-false"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.getAttribute('aria-disabled') === 'false');
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      expect(await mdAttr()).toBe('true');
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      expect(await mdAttr()).toBe('false');

      // Author sets aria-disabled=some(true) while disabled=true; re-enabling preserves "true".
      await page.locator('[data-testid="ad-clear"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="md"]')?.hasAttribute('aria-disabled'));
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      await page.locator('[data-testid="ad-true"]').click();
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      await page.locator('[data-testid="toggle-dis"]').click();
      await page.waitForFunction(() => !document.querySelector('[data-testid="md"]')?.hasAttribute('disabled'));
      expect(await mdAttr()).toBe('true');
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);

const ARIA_STATES_SOURCE = `routes nav
  home "/" render=build activate=idle

component Repro
  state checked = "mixed"
  state desc = "slide"
  state multi: option<bool> = some(true)
  state ro: option<bool> = some(true)
  action flip
    checked = "true"
    desc = "   "
    multi = none
    ro = none
  action clearChecked
    checked = ""
    desc = "deck"
  view
    column
      button "Select all" role="checkbox" aria-checked=checked testId="chk"
      column role="listbox" aria-label="Fruits" aria-multiselectable=multi aria-readonly=ro testId="lb"
        text "Apple" role="option" aria-selected=true
      box role="textbox" aria-label="Note" aria-readonly=ro testId="tb"
        text "Read only"
      section aria-label="Intro" aria-roledescription=desc testId="sec"
        text "Hello"
      button "Flip" press=flip testId="flip"
      button "Clear" press=clearChecked testId="clear"
`;

chromeTest('aria-checked="mixed", aria-multiselectable, aria-readonly and aria-roledescription reach DOM, agent tree and Chromium AX tree with zero adoption writes', async () => {
  await renderedPages(ARIA_STATES_SOURCE, async (_, html, dist) => {
    const pageHtml = html('');
    const rootHtml = pageHtml.slice(pageHtml.indexOf('<div id="exact-root">'), pageHtml.indexOf('<script type="application/vnd.exact.checkpoint"'));
    expect(rootHtml).toContain('aria-checked="mixed"');
    expect(rootHtml).toContain('aria-multiselectable="true"');
    expect(rootHtml).toContain('aria-readonly="true"');
    expect(rootHtml).toContain('aria-roledescription="slide"');

    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      return new Response(Bun.file(resolve(dist, new URL(req.url).pathname.slice(1) || 'index.html')));
    } });
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      await page.addInitScript(watchAttributes);
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10000 });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      expect(await page.evaluate(() => ({
        startedBefore: globalThis.__startedBefore,
        writes: globalThis.__drainWrites(),
      }))).toEqual({ startedBefore: false, writes: {} });

      const attrs = () => page.evaluate(() => ({
        chk: document.querySelector('[data-testid="chk"]')?.getAttribute('aria-checked'),
        multi: document.querySelector('[data-testid="lb"]')?.getAttribute('aria-multiselectable'),
        ro: document.querySelector('[data-testid="lb"]')?.getAttribute('aria-readonly'),
        desc: document.querySelector('[data-testid="sec"]')?.getAttribute('aria-roledescription'),
      }));
      const readAgent = () => page.evaluate(async () => {
        const read = (globalThis.__readAgent ??= await globalThis.exact.attachReads());
        return Object.fromEntries((await read({ op: 'tree' })).nodes.filter(n => n.props?.testId).map(n => [n.props.testId, n.props]));
      });
      expect(await attrs()).toEqual({ chk: 'mixed', multi: 'true', ro: 'true', desc: 'slide' });
      const initialAgent = await readAgent();
      expect(initialAgent.chk?.accessibilityChecked).toBe('mixed');
      expect(initialAgent.lb?.accessibilityMultiselectable).toBe(true);
      expect(initialAgent.lb?.accessibilityReadOnly).toBe(true);
      expect(initialAgent.sec?.accessibilityRoleDescription).toBe('slide');

      const cdp = await page.context().newCDPSession(page);
      const axProp = async (role, name, prop) => {
        const nodes = (await cdp.send('Accessibility.getFullAXTree')).nodes;
        return nodes.find(n => n.role?.value === role && n.name?.value === name)
          ?.properties?.find(p => p.name === prop)?.value?.value ?? null;
      };
      try {
        expect(await axProp('checkbox', 'Select all', 'checked')).toBe('mixed');
        expect(await axProp('listbox', 'Fruits', 'multiselectable')).toBe(true);
        expect(await axProp('textbox', 'Note', 'readonly')).toBe(true);
        expect(await axProp('region', 'Intro', 'roledescription')).toBe('slide');

        await page.locator('[data-testid="flip"]').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="chk"]')?.getAttribute('aria-checked') === 'true');
        expect(await attrs()).toEqual({ chk: 'true', multi: null, ro: null, desc: null });
        expect(await axProp('checkbox', 'Select all', 'checked')).toBe('true');
        expect(await axProp('listbox', 'Fruits', 'multiselectable')).toBe(false);
        expect(await axProp('textbox', 'Note', 'readonly')).toBe(false);
        expect(await axProp('region', 'Intro', 'roledescription')).toBeNull();

        await page.locator('[data-testid="clear"]').click();
        await page.waitForFunction(() => !document.querySelector('[data-testid="chk"]')?.hasAttribute('aria-checked'));
        expect(await attrs()).toEqual({ chk: null, multi: null, ro: null, desc: 'deck' });
        expect(await axProp('region', 'Intro', 'roledescription')).toBe('deck');
      } finally { await cdp.detach(); }
      await page.close();
    } finally { await browser.close(); server.stop(true); }
  }, {}, {}, 'js');
}, 180_000);
