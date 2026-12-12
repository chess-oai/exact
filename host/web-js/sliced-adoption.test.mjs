// Sliced adoption across marked `when`/`match` arms and compiler-marked single-element subtrees (`sl`, LLP 1048.001 D5,
// expo/exact#2652): long adoption commits yield past the budget or when browser input is pending, keeping already-adopted
// controls responsive while preserving on-demand adoption, early-act replay, autofocus ordering, head/select settlement,
// and local mismatch recovery across Chromium and WebKit.
import { afterAll, beforeAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createApp } from '../../game/new.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const root = resolve(import.meta.dir, '../..');
const engines = ['chromium', 'webkit'];
const engineTest = await engineTests(engines);

async function fixture(run, engine = 'chromium') {
  let browser, server;
  try {
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname;
        if (path === '/favicon.ico') return new Response(null, { status: 204 });
        if (path === '/app.css') return new Response('');
        if (path === '/') {
          return new Response(
            '<!doctype html><html><head><title>Served</title></head><body><div id="exact-root"></div></body></html>',
            { headers: { 'content-type': 'text/html' } },
          );
        }
        if (path.endsWith('/names.js')) {
          return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', {
            headers: { 'content-type': 'text/javascript' },
          });
        }
        const local = path.startsWith('/host/') ? resolve(root, '.' + path) : resolve(root, 'host', path.slice(1));
        const file = existsSync(local) ? local : resolve(root, 'host/web-js', path.split('/').pop());
        const actual = existsSync(file) ? file : resolve(root, 'host/web', path.split('/').pop());
        return new Response(hostFixtureFile(actual), {
          headers: { 'content-type': path.endsWith('.css') ? 'text/css' : 'text/javascript' },
        });
      },
    });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', err => errors.push(err.message));
    page.on('console', msg => { if (msg.type() === 'error') errors.push(msg.text()); });
    await page.goto(server.url.href);
    await run(page, errors);
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    server?.stop(true);
  }
}

for (const engine of engines) {
  engineTest[engine](`marked when/match arms and sl() subtrees slice with zero mutations, head/select settlement, and isInputPending yield (${engine})`, () => fixture(async page => {
    const result = await page.evaluate(async () => {
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js');
      const root = document.getElementById('exact-root');
      root.innerHTML = [
        '<div>',
        '<input data-testid="q" data-exact-on="input">',
        '<!--a0--><header data-testid="first-arm"><span>Top</span></header><!--/a-->',
        '<!--a0--><section data-testid="when-arm">',
        '<article data-testid="card-0"><span>Card 0</span></article>',
        '<article data-testid="card-1"><span>Card 1</span></article>',
        '<article data-testid="card-2"><span>Card 2</span></article>',
        '<!---->',
        '</section><!--/a-->',
        '<!--a0--><aside data-testid="match-arm"><select data-testid="pick"><option value="a">A</option><option value="b">B</option></select></aside><!--/a-->',
        '</div>',
      ].join('');
      const served = [...root.querySelectorAll('input, header, section, article, span, aside, select, option')];
      rt.checkpoint().kept = new Map();

      const mutations = [];
      const mo = new MutationObserver(recs => mutations.push(...recs));
      mo.observe(root, { childList: true, subtree: true });

      const slices = [];
      const origNow = performance.now.bind(performance);
      const origScheduler = Object.getOwnPropertyDescriptor(globalThis, 'scheduler');
      const origScheduling = Object.getOwnPropertyDescriptor(Navigator.prototype, 'scheduling');
      let nowMs = 1000, stepMs = 100, pendingInput = false;
      performance.now = () => (nowMs += stepMs);
      Object.defineProperty(globalThis, 'scheduler', {
        value: { postTask(f) { return new Promise(ok => slices.push(() => ok(f()))); } },
        configurable: true,
      });
      Object.defineProperty(Navigator.prototype, 'scheduling', {
        value: { isInputPending: () => pendingInput },
        configurable: true,
      });

      const show = rt.sig(true), picked = rt.sig('b'), opt = rt.sig('hello');
      try {
        rt.mount(r => {
          const wrap = rt.h(r, 'div', 0, 0, 0);
          rt.h(wrap, 'input', 0, { 'data-testid': 'q', 'data-exact-on': 'input' }, 0);
          rt.when(wrap, () => true, p => {
            const hd = rt.h(p, 'header', 0, { 'data-testid': 'first-arm' }, 0);
            rt.h(hd, 'span', 0, 0, 'Top');
          });
          rt.when(wrap, show, p => {
            const sec = rt.h(p, 'section', 0, { 'data-testid': 'when-arm' }, 0);
            for (let i = 0; i < 3; i++) {
              rt.sl(sec, p2 => {
                const art = rt.h(p2, 'article', 0, { 'data-testid': `card-${i}` }, 0);
                rt.h(art, 'span', 0, 0, `Card ${i}`);
              });
            }
            rt.hd(sec, { headTitle: () => 'Deferred Title' });
          });
          rt.match(wrap, opt, (p, bound) => {
            const aside = rt.h(p, 'aside', 0, { 'data-testid': 'match-arm' }, 0);
            const sel = rt.h(aside, 'select', 0, { 'data-testid': 'pick' }, 0);
            rt.P(sel, 'value', picked);
            rt.h(sel, 'option', 0, { value: 'a' }, 'A');
            rt.h(sel, 'option', 0, { value: 'b' }, 'B');
            bound();
          });
        });

        const afterBoot = {
          slicesQueued: slices.length,
          inflight: rt.inflight.n,
          rowsWait: rt.rowsWait(),
          inputAdopted: !!root.querySelector('[data-testid="q"]').$exactTree,
          whenAdopted: !!root.querySelector('[data-testid="when-arm"]').$exactTree,
          matchAdopted: !!root.querySelector('[data-testid="match-arm"]').$exactTree,
          titleBefore: document.title,
        };

        // Slice 2: stepMs = 1 (well within SLICE_MS = 8), but flip isInputPending = true after slice starts so card-0..2 defer!
        stepMs = 1;
        pendingInput = true;
        slices.shift()();
        const afterInputYield = {
          slicesQueued: slices.length,
          whenAdopted: !!root.querySelector('[data-testid="when-arm"]').$exactTree,
          card0Adopted: !!root.querySelector('[data-testid="card-0"]').$exactTree,
          card1Adopted: !!root.querySelector('[data-testid="card-1"]').$exactTree,
          matchAdopted: !!root.querySelector('[data-testid="match-arm"]').$exactTree,
        };

        // Drain remaining slices with no pending input.
        pendingInput = false;
        let drained = 0;
        while (slices.length && drained < 50) { slices.shift()(); drained++; }

        const afterDrain = {
          drained,
          inflight: rt.inflight.n,
          rowsWait: rt.rowsWait(),
          allAdopted: served.every(e => e.isConnected && e.$exactTree),
          titleAfter: document.title,
          headTitle: rt.Head.headTitle,
          selectValue: root.querySelector('[data-testid="pick"]').value,
          mutations: mutations.length + mo.takeRecords().length,
        };

        // Verify live commits still toggle the adopted arms cleanly.
        rt.commit(() => rt.W(show, false));
        const afterToggleOff = {
          whenPresent: !!root.querySelector('[data-testid="when-arm"]'),
          matchPresent: !!root.querySelector('[data-testid="match-arm"]'),
        };
        rt.commit(() => rt.W(show, true));
        const afterToggleOn = {
          whenPresent: !!root.querySelector('[data-testid="when-arm"]'),
          cardCount: root.querySelectorAll('article').length,
        };
        return { afterBoot, afterInputYield, afterDrain, afterToggleOff, afterToggleOn };
      } finally {
        mo.disconnect();
        performance.now = origNow;
        if (origScheduler) Object.defineProperty(globalThis, 'scheduler', origScheduler);
        else delete globalThis.scheduler;
        if (origScheduling) Object.defineProperty(Navigator.prototype, 'scheduling', origScheduling);
        else delete Navigator.prototype.scheduling;
      }
    });

    expect(result.afterBoot).toEqual({
      slicesQueued: 1,
      inflight: 1,
      rowsWait: true,
      inputAdopted: true,
      whenAdopted: false,
      matchAdopted: false,
      titleBefore: 'Served',
    });
    // `isInputPending()` caused the slice to stop early after adopting the outer `when` arm shell without adopting all inner cards & match arm.
    expect(result.afterInputYield.slicesQueued).toBe(1);
    expect(result.afterInputYield.whenAdopted).toBe(true);
    expect(result.afterInputYield.card0Adopted).toBe(false);
    expect(result.afterInputYield.matchAdopted).toBe(false);
    expect(result.afterDrain).toEqual({
      drained: expect.any(Number),
      inflight: 0,
      rowsWait: false,
      allAdopted: true,
      titleAfter: 'Deferred Title',
      headTitle: 'Deferred Title',
      selectValue: 'b',
      mutations: 0,
    });
    expect(result.afterToggleOff).toEqual({ whenPresent: false, matchPresent: true });
    expect(result.afterToggleOn).toEqual({ whenPresent: true, cardCount: 3 });
  }, engine));

  engineTest[engine](`on-demand tap, arm switch cancellation, mismatch recovery, early replay, and autofocus order (${engine})`, () => fixture(async page => {
    const result = await page.evaluate(async () => {
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js');
      const root = document.getElementById('exact-root');
      root.innerHTML = [
        '<div>',
        '<input data-testid="top" value="">',
        '<!--a0--><header data-testid="lead"><span>Lead</span></header><!--/a-->',
        '<!--a0--><section data-testid="arm-click"><button data-testid="tap-me" data-exact-on="press">Tap</button></section><!--/a-->',
        '<!--a0--><section data-testid="arm-cancel"><span>Old arm</span></section><!--/a-->',
        '<!--a0--><section data-testid="arm-mismatch"><b>Wrong tag</b></section><!--/a-->',
        '<article data-testid="el-mismatch"><i>Wrong inner</i></article>',
        '<div data-testid="el-early"><button data-testid="early-btn" data-exact-on="press">Early</button></div>',
        '<input data-testid="late-auto" autofocus>',
        '</div>',
      ].join('');
      const top = root.querySelector('[data-testid="top"]');
      top.focus();
      top.value = 'typed';
      top.setSelectionRange(2, 5);
      const earlyBtn = root.querySelector('[data-testid="early-btn"]');
      globalThis.exact = { taps: () => [{ type: 'click', target: earlyBtn }] };
      rt.checkpoint().kept = new Map();

      const slices = [];
      const origNow = performance.now.bind(performance);
      const origScheduler = Object.getOwnPropertyDescriptor(globalThis, 'scheduler');
      let nowMs = 1000, stepMs = 100;
      performance.now = () => (nowMs += stepMs);
      Object.defineProperty(globalThis, 'scheduler', {
        value: { postTask(f) { return new Promise(ok => slices.push(() => ok(f()))); } },
        configurable: true,
      });

      const showCancel = rt.sig(true);
      const heard = [];
      try {
        rt.mount(r => {
          const wrap = rt.h(r, 'div', 0, 0, 0);
          rt.h(wrap, 'input', 0, { 'data-testid': 'top' }, 0);
          rt.when(wrap, () => true, p => {
            const h = rt.h(p, 'header', 0, { 'data-testid': 'lead' }, 0);
            rt.h(h, 'span', 0, 0, 'Lead');
          });
          rt.when(wrap, () => true, p => {
            const s = rt.h(p, 'section', 0, { 'data-testid': 'arm-click' }, 0);
            const b = rt.h(s, 'button', 0, { 'data-testid': 'tap-me', 'data-exact-on': 'press' }, 'Tap');
            rt.on(b, 'press', () => heard.push('tap-me'), rt.onPress);
          });
          rt.when(wrap, showCancel, p => {
            const s = rt.h(p, 'section', 0, { 'data-testid': 'arm-cancel' }, 0);
            rt.h(s, 'span', 0, 0, 'Old arm');
          }, p => {
            const s = rt.h(p, 'section', 0, { 'data-testid': 'arm-new' }, 0);
            rt.h(s, 'span', 0, 0, 'New arm');
          });
          rt.when(wrap, () => true, p => {
            const s = rt.h(p, 'section', 0, { 'data-testid': 'arm-mismatch' }, 0);
            // Server had <b>, client expects <p> -> triggers local arm rebuild inside slice!
            rt.h(s, 'p', 0, 0, 'Rebuilt arm');
          });
          rt.sl(wrap, p => {
            const a = rt.h(p, 'article', 0, { 'data-testid': 'el-mismatch' }, 0);
            // Server had <i>, client expects <em> -> triggers local element rebuild inside slice!
            rt.h(a, 'em', 0, 0, 'Rebuilt element');
          });
          rt.sl(wrap, p => {
            const d = rt.h(p, 'div', 0, { 'data-testid': 'el-early' }, 0);
            const b = rt.h(d, 'button', 0, { 'data-testid': 'early-btn', 'data-exact-on': 'press' }, 'Early');
            rt.on(b, 'press', () => heard.push('early-btn'), rt.onPress);
          });
          rt.h(wrap, 'input', 0, { 'data-testid': 'late-auto', autofocus: '' }, 0);
        });

        // Early click on `early-btn` adopted its waiting `sl()` element and replayed once.
        const earlyHeard = [...heard];
        const earlyAdopted = !!root.querySelector('[data-testid="el-early"]').$exactTree;
        // `arm-click` is still waiting until clicked.
        const clickAdoptedBefore = !!root.querySelector('[data-testid="arm-click"]').$exactTree;
        root.querySelector('[data-testid="tap-me"]').click();
        const clickAdoptedAfter = !!root.querySelector('[data-testid="arm-click"]').$exactTree;

        // Flip `showCancel` BEFORE its waiting arm slice runs: cancels waiting arm cleanly.
        rt.commit(() => rt.W(showCancel, false));
        const switchedText = root.querySelector('[data-testid="arm-new"]')?.textContent ?? null;
        const oldArmGone = !root.querySelector('[data-testid="arm-cancel"]');

        // Drain slices: arm-mismatch and el-mismatch rebuild locally without touching `top`!
        stepMs = 1;
        while (slices.length) slices.shift()();

        return {
          earlyHeard,
          earlyAdopted,
          clickAdoptedBefore,
          clickAdoptedAfter,
          heard,
          switchedText,
          oldArmGone,
          rebuiltArmText: root.querySelector('[data-testid="arm-mismatch"] p')?.textContent ?? null,
          rebuiltElText: root.querySelector('[data-testid="el-mismatch"] em')?.textContent ?? null,
          topConnected: top.isConnected,
          topValue: top.value,
          topSel: [top.selectionStart, top.selectionEnd],
          inflight: rt.inflight.n,
          rowsWait: rt.rowsWait(),
          journalArmRebuilt: rt.journal.some(l => l.includes('when: an arm built afresh')),
          journalElRebuilt: rt.journal.some(l => l.includes('mount: an element built afresh')),
        };
      } finally {
        performance.now = origNow;
        if (origScheduler) Object.defineProperty(globalThis, 'scheduler', origScheduler);
        else delete globalThis.scheduler;
      }
    });

    expect(result.earlyHeard).toEqual(['early-btn']);
    expect(result.earlyAdopted).toBe(true);
    expect(result.clickAdoptedBefore).toBe(false);
    expect(result.clickAdoptedAfter).toBe(true);
    expect(result.heard).toEqual(['early-btn', 'tap-me']);
    expect(result.switchedText).toBe('New arm');
    expect(result.oldArmGone).toBe(true);
    expect(result.rebuiltArmText).toBe('Rebuilt arm');
    expect(result.rebuiltElText).toBe('Rebuilt element');
    expect(result.topConnected).toBe(true);
    expect(result.topValue).toBe('typed');
    expect(result.topSel).toEqual([2, 5]);
    expect(result.inflight).toBe(0);
    expect(result.rowsWait).toBe(false);
    expect(result.journalArmRebuilt).toBe(true);
    expect(result.journalElRebuilt).toBe(true);
  }, engine));

  engineTest[engine](`autofocus after a waiting arm waits until earlier slices finish; small and portal pages stay synchronous (${engine})`, () => fixture(async page => {
    const result = await page.evaluate(async () => {
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js');
      const root = document.getElementById('exact-root');
      const slices = [];
      const origNow = performance.now.bind(performance);
      const origScheduler = Object.getOwnPropertyDescriptor(globalThis, 'scheduler');
      let nowMs = 1000, stepMs = 100;
      performance.now = () => (nowMs += stepMs);
      Object.defineProperty(globalThis, 'scheduler', {
        value: { postTask(f) { return new Promise(ok => slices.push(() => ok(f()))); } },
        configurable: true,
      });
      try {
        // 1. Autofocus after a waiting arm waits until the arm slice adopts.
        root.innerHTML = '<div><!--a0--><header><span>Lead</span></header><!--/a--><!--a0--><section><p>Wait</p></section><!--/a--><input data-testid="after" autofocus></div>';
        rt.checkpoint().kept = new Map();
        rt.mount(r => {
          const d = rt.h(r, 'div', 0, 0, 0);
          rt.when(d, () => true, p => {
            const h = rt.h(p, 'header', 0, 0, 0);
            rt.h(h, 'span', 0, 0, 'Lead');
          });
          rt.when(d, () => true, p => {
            const s = rt.h(p, 'section', 0, 0, 0);
            rt.h(s, 'p', 0, 0, 'Wait');
          });
          rt.h(d, 'input', 0, { 'data-testid': 'after', autofocus: '' }, 0);
        });
        const focusWhileWaiting = document.activeElement?.dataset?.testid ?? null;
        stepMs = 1;
        while (slices.length) slices.shift()();
        const focusAfterSlice = document.activeElement?.dataset?.testid ?? null;

        // 2. Small page within budget: 0 slices.
        stepMs = 0;
        root.innerHTML = '<div><!--a0--><header><span>Lead</span></header><!--/a--><!--a0--><section><p>Fast</p></section><!--/a--></div>';
        rt.mount(r => {
          const d = rt.h(r, 'div', 0, 0, 0);
          rt.when(d, () => true, p => {
            const h = rt.h(p, 'header', 0, 0, 0);
            rt.h(h, 'span', 0, 0, 'Lead');
          });
          rt.when(d, () => true, p => {
            const s = rt.h(p, 'section', 0, 0, 0);
            rt.h(s, 'p', 0, 0, 'Fast');
          });
        });
        const smallSlices = slices.length;

        // 3. Portal page stays synchronous even when clock steps past ADOPT_MS.
        stepMs = 100;
        rt.usePortals({ index() {}, claimed() {}, abandon() {}, place() {}, rescue() {}, captured: h => h, replaysAt: h => h });
        root.innerHTML = '<div><!--a0--><header><span>Lead</span></header><!--/a--><!--a0--><section><p>Portal</p></section><!--/a--></div>';
        rt.mount(r => {
          const d = rt.h(r, 'div', 0, 0, 0);
          rt.when(d, () => true, p => {
            const h = rt.h(p, 'header', 0, 0, 0);
            rt.h(h, 'span', 0, 0, 'Lead');
          });
          rt.when(d, () => true, p => {
            const s = rt.h(p, 'section', 0, 0, 0);
            rt.h(s, 'p', 0, 0, 'Portal');
          });
        });
        const portalSlices = slices.length;
        rt.usePortals(null);
        return { focusWhileWaiting, focusAfterSlice, smallSlices, portalSlices, inflight: rt.inflight.n };
      } finally {
        performance.now = origNow;
        if (origScheduler) Object.defineProperty(globalThis, 'scheduler', origScheduler);
        else delete globalThis.scheduler;
      }
    });
    expect(result).toEqual({
      focusWhileWaiting: null,
      focusAfterSlice: 'after',
      smallSlices: 0,
      portalSlices: 0,
      inflight: 0,
    });
  }, engine));

  engineTest[engine](`host commands targeting waiting sl() dialogs and served elements adopt only their target unit without flushing unrelated slices (${engine})`, () => fixture(async page => {
    const result = await page.evaluate(async () => {
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js');
      const cmds = await import('/host/web-js/commands.js');
      rt.useCommands({ showModal: cmds.showModal, close: cmds.close, focus: cmds.focus });
      const root = document.getElementById('exact-root');
      root.innerHTML = [
        '<div>',
        '<button data-testid="launch" data-exact-on="press">Launch</button>',
        '<dialog id="search" data-exact-on="close"><!--a1--><!--/a--></dialog>',
        '<section data-testid="served-section"><input id="served-input" type="text"></section>',
        '<section data-testid="other-section"><span>Other</span></section>',
        '</div>',
      ].join('');
      rt.checkpoint().kept = new Map();

      const slices = [];
      const origNow = performance.now.bind(performance);
      const origScheduler = Object.getOwnPropertyDescriptor(globalThis, 'scheduler');
      let nowMs = 1000, stepMs = 100;
      performance.now = () => (nowMs += stepMs);
      Object.defineProperty(globalThis, 'scheduler', {
        value: { postTask(f) { return new Promise(ok => slices.push(() => ok(f()))); } },
        configurable: true,
      });

      const dialogOpen = rt.sig(false);
      let closeHeard = 0;
      let servedFocusHeard = 0;
      const openSearch = rt.act(() => {
        rt.W(dialogOpen, true);
        rt.C('showModal', ['search']);
        rt.C('focus', ['search-input']);
      });
      const closeSearch = rt.act(() => {
        rt.C('close', ['search']);
      });
      const focusMissing = rt.act(() => {
        rt.C('focus', ['no-such-id']);
        rt.C('close', ['no-such-dialog']);
      });
      const focusServed = rt.act(() => {
        rt.C('focus', ['served-input']);
      });

      try {
        rt.mount(r => {
          const wrap = rt.h(r, 'div', 0, 0, 0);
          const btn = rt.h(wrap, 'button', 0, { 'data-testid': 'launch', 'data-exact-on': 'press' }, 'Launch');
          rt.on(btn, 'press', () => openSearch(), rt.onPress);
          rt.sl(wrap, p => {
            const dlg = rt.h(p, 'dialog', 0, { id: 'search', 'data-exact-on': 'close' }, 0);
            rt.on(dlg, 'close', () => {
              closeHeard++;
              rt.commit(() => rt.W(dialogOpen, false));
            });
            rt.when(dlg, dialogOpen, p2 => {
              rt.h(p2, 'input', 0, { id: 'search-input', type: 'text' }, 0);
            });
          });
          rt.sl(wrap, p => {
            const sec = rt.h(p, 'section', 0, { 'data-testid': 'served-section' }, 0);
            const inp = rt.h(sec, 'input', 0, { id: 'served-input', type: 'text' }, 0);
            rt.on(inp, 'focus', () => { servedFocusHeard++; });
          });
          rt.sl(wrap, p => {
            const sec = rt.h(p, 'section', 0, { 'data-testid': 'other-section' }, 0);
            rt.h(sec, 'span', 0, 0, 'Other');
          });
        });

        openSearch();
        const modal = document.getElementById('search');
        const openAfterCommand = modal?.open ?? false;
        const activeInModal = document.activeElement?.id ?? null;
        const otherStillWaitingAfterModal = !root.querySelector('[data-testid="other-section"]').$exactTree;

        const closed = new Promise(ok => modal.addEventListener('close', ok, { once: true }));
        closeSearch();
        await Promise.race([closed, new Promise(ok => setTimeout(ok, 500))]);
        const openAfterClose = document.getElementById('search')?.open ?? true;
        const inputGoneAfterClose = !document.getElementById('search-input');

        focusMissing();
        const otherStillWaitingAfterMissing = !root.querySelector('[data-testid="other-section"]').$exactTree;

        focusServed();
        const activeInServed = document.activeElement?.id ?? null;
        const otherStillWaitingAfterServed = !root.querySelector('[data-testid="other-section"]').$exactTree;

        stepMs = 1;
        while (slices.length) slices.shift()();

        return {
          openAfterCommand,
          activeInModal,
          otherStillWaitingAfterModal,
          closeHeard,
          openAfterClose,
          inputGoneAfterClose,
          otherStillWaitingAfterMissing,
          activeInServed,
          servedFocusHeard,
          otherStillWaitingAfterServed,
          inflight: rt.inflight.n,
          rowsWait: rt.rowsWait(),
        };
      } finally {
        performance.now = origNow;
        if (origScheduler) Object.defineProperty(globalThis, 'scheduler', origScheduler);
        else delete globalThis.scheduler;
      }
    });
    expect(result).toEqual({
      openAfterCommand: true,
      activeInModal: 'search-input',
      otherStillWaitingAfterModal: true,
      closeHeard: 1,
      openAfterClose: false,
      inputGoneAfterClose: true,
      otherStillWaitingAfterMissing: true,
      activeInServed: 'served-input',
      servedFocusHeard: 1,
      otherStillWaitingAfterServed: true,
      inflight: 0,
      rowsWait: false,
    });
  }, engine));
}

// End-to-end production test of #2652: 500 reactive panels inside a single `if` arm with a search field at the top.
// Runs in Chromium at 6x CPU throttling (bounding script duration and preserving typed keys during startup) and in
// WebKit (exercising the MessageChannel fallback when `scheduler.postTask` is absent).
const panelSource = (() => {
  const panels = Array.from({ length: 500 }, (_, i) => `          Panel(n=${i}, q=q)`).join('\n');
  return `routes nav
  home "/" render=build activate=idle

component App
  state q = ""
  state tab = "home"
  action setQ(value: string)
    q = value
  view
    column
      input value=q input=setQ aria-label="Search" testId="q"
      if tab == "home"
        column
${panels}
      if tab != "home"
        text "Other"

component Panel
  props
    n: number
    q: string
  state open = false
  action toggle
    open = not open
  view
    column gap=4 padding=8
      text \`Heading \${n} \${q}\` font-size=20
      text open ? "Expanded body copy" : "Compact body copy" testId=\`body-\${n}\`
      row gap=4
        button "Toggle" press=toggle testId=\`toggle-\${n}\`
        text \`Row \${n}\`
`;
})();

let prodParent, prodDist, prodServer;
beforeAll(() => {
  prodParent = mkdtempSync(resolve(tmpdir(), 'sliced-2652-'));
  const dir = resolve(prodParent, 'repro-app');
  prodDist = resolve(prodParent, 'dist');
  createApp(dir, { name: 'Sliced 2652', bundleId: 'dev.exact.sliced2652' });
  rmSync(resolve(dir, 'app.ts'), { force: true });
  writeFileSync(resolve(dir, 'app.contract'), panelSource);
  const built = spawnSync(
    process.execPath,
    [resolve(root, 'host/web-js/build.mjs'), 'repro-app', '--production', '--render', 'js', '--out', prodDist],
    { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8', timeout: 120_000 },
  );
  expect(built.status, built.stdout + built.stderr).toBe(0);
  expect(readFileSync(resolve(prodDist, '.gen/app.js'), 'utf8')).toContain('sl(');
  prodServer = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(prodDist, path === '/' ? 'index.html' : path.slice(1))));
    },
  });
});

afterAll(() => {
  prodServer?.stop(true);
  if (prodParent) rmSync(prodParent, { recursive: true, force: true });
});

engineTest.chromium('production rendered single-arm panel grid slices adoption in Chromium (6x CPU) and via MessageChannel fallback', async () => {
  let chrome;
  try {
    chrome = await suiteBrowser('chromium');
    // 1. Chromium at 6x CPU throttling: verify slices yield via postTask, script stays bounded, and typed keys survive startup.
    const cctx = await chrome.newContext({ viewport: { width: 1280, height: 900 } });
    const cpage = await cctx.newPage();
    const cdp = await cctx.newCDPSession(cpage);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 6 });

    let entrySeen, releaseEntry;
    const entryReady = new Promise(ok => { entrySeen = ok; });
    const entryGate = new Promise(ok => { releaseEntry = ok; });
    await cpage.route('**/app-*.js', async route => {
      entrySeen();
      await entryGate;
      await route.continue();
    });
    await cpage.addInitScript(() => {
      globalThis.__postTasks = 0;
      const orig = globalThis.scheduler?.postTask?.bind(globalThis.scheduler);
      if (orig) {
        globalThis.scheduler.postTask = function (fn, opts) {
          globalThis.__postTasks++;
          return orig(fn, opts);
        };
      }
      globalThis.__maxScript = 0;
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) {
            for (const s of e.scripts ?? []) globalThis.__maxScript = Math.max(globalThis.__maxScript, s.duration);
          }
        }).observe({ type: 'long-animation-frame', buffered: true });
      } catch {}
    });

    await cpage.goto(prodServer.url.href, { waitUntil: 'domcontentloaded' });
    await cpage.locator('[data-testid="q"]').click();
    await entryReady;
    releaseEntry();

    for (const ch of 'hello2652') {
      await cpage.keyboard.type(ch, { delay: 0 });
      await new Promise(r => setTimeout(r, 20));
    }
    await cpage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 30_000 });
    await cpage.locator('[data-testid="toggle-499"]').click();
    const cdata = await cpage.evaluate(() => ({
      value: document.querySelector('[data-testid="q"]')?.value,
      postTasks: globalThis.__postTasks,
      maxScript: globalThis.__maxScript,
      lastPanel: document.querySelector('[data-testid="body-499"]')?.textContent ?? '',
    }));
    expect(cdata.value).toBe('hello2652');
    expect(cdata.postTasks).toBeGreaterThanOrEqual(2);
    expect(cdata.maxScript).toBeLessThan(65);
    expect(cdata.lastPanel).toContain('Expanded body copy');
    await cctx.close();

    // 2. MessageChannel fallback when `scheduler.postTask` is absent.
    const mctx = await chrome.newContext({ viewport: { width: 1280, height: 900 } });
    const mpage = await mctx.newPage();
    const mcdp = await mctx.newCDPSession(mpage);
    await mcdp.send('Emulation.setCPUThrottlingRate', { rate: 6 });
    await mpage.addInitScript(() => {
      Object.defineProperty(globalThis, 'scheduler', { value: undefined, configurable: true });
      const OrigMC = globalThis.MessageChannel;
      globalThis.__mcTasks = 0;
      globalThis.MessageChannel = function () {
        globalThis.__mcTasks++;
        return new OrigMC();
      };
    });
    await mpage.goto(prodServer.url.href, { waitUntil: 'domcontentloaded' });
    await mpage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 30_000 });
    await mpage.locator('[data-testid="q"]').fill('mc');
    await mpage.locator('[data-testid="toggle-499"]').click();
    const mdata = await mpage.evaluate(() => ({
      mcTasks: globalThis.__mcTasks,
      value: document.querySelector('[data-testid="q"]')?.value,
      lastPanel: document.querySelector('[data-testid="body-499"]')?.textContent ?? '',
    }));
    expect(mdata.mcTasks).toBeGreaterThanOrEqual(2);
    expect(mdata.value).toBe('mc');
    expect(mdata.lastPanel).toContain('Expanded body copy');
    await mctx.close();
  } finally {
    await chrome?.close();
  }
}, 120_000);

engineTest.webkit('production rendered single-arm panel grid adopts cleanly via MessageChannel on WebKit', async () => {
  let webkit;
  try {
    webkit = await suiteBrowser('webkit');
    const wpage = await webkit.newPage();
    const werrors = [];
    wpage.on('pageerror', err => werrors.push(err.message));
    await wpage.goto(prodServer.url.href, { waitUntil: 'domcontentloaded' });
    await wpage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 30_000 });
    await wpage.locator('[data-testid="q"]').fill('webkit');
    await wpage.locator('[data-testid="toggle-499"]').click();
    const wdata = await wpage.evaluate(() => ({
      hasPostTask: !!globalThis.scheduler?.postTask,
      value: document.querySelector('[data-testid="q"]')?.value,
      lastPanel: document.querySelector('[data-testid="body-499"]')?.textContent ?? '',
    }));
    expect(wdata.hasPostTask).toBe(false);
    expect(wdata.value).toBe('webkit');
    expect(wdata.lastPanel).toContain('Expanded body copy');
    expect(werrors).toEqual([]);
  } finally {
    await webkit?.close();
  }
}, 120_000);
