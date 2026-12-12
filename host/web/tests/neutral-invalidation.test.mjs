// Style invalidation and cascade invariants for `host/web/neutral.css` (#3088):
// Mounting or retiring DOM subtrees under the full shell and neutral stylesheet must not
// trigger Blink whole-subtree/sibling invalidation or WebKit `:has()` invalidation stalls,
// while preserving exact matching and unlayered specificity-0 cascade priority.
import { expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { withLook } from '../look.mjs';
import { navigationSource } from './glue-fixture.mjs';

const web = resolve(import.meta.dir, '..');
const engineTest = await engineTests(['chromium', 'webkit']);
const sheet = withLook(readFileSync(resolve(web, 'index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];

async function traceEvents(cdp, fn, arg) {
  const events = [];
  let done;
  const ended = new Promise(r => { done = r; });
  const onData = ({ value }) => { if (value) events.push(...value); };
  const onComplete = () => done();
  cdp.on('Tracing.dataCollected', onData);
  cdp.on('Tracing.tracingComplete', onComplete);
  await cdp.send('Tracing.start', {
    traceConfig: { includedCategories: ['devtools.timeline', 'disabled-by-default-devtools.timeline.invalidationTracking'], recordMode: 'recordUntilFull' },
    transferMode: 'ReportEvents',
  });
  const result = await fn(arg);
  await cdp.send('Tracing.end');
  await ended;
  cdp.off('Tracing.dataCollected', onData);
  cdp.off('Tracing.tracingComplete', onComplete);
  return { events, result };
}

engineTest.chromium('mounting and retiring virtualized list rows avoids subtree invalidation while preserving neutral.css semantics and cascade priority', async () => {
  const browser = await suiteBrowser('chromium');
  const context = await browser.newContext({ viewport: { width: 1426, height: 906 }, colorScheme: 'light' });
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  try {
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style>
      <style>
        :where(.msg-override) { margin-bottom: 4px; }
        :where(.after-override) { --exact-safe-area-inset-top: 8px; }
      </style>
    </head><body><div id="exact-root">
      <div id="bar-route" data-exact-bar-route style="--exact-safe-area-inset-top:10px;--exact-bar-height:52px">
        <div id="before-bar">before</div>
        <header id="clear-bar" data-exact-clear=""><h1>Title</h1></header>
        <div id="after-bar">after</div>
        <div id="after-bar-override" class="after-override">after override</div>
        <div id="bar-grid" role="list" style="height:400px;overflow:auto">
          <div data-exact-list-spacer aria-hidden="true" style="height:100px"></div>
          <div id="bar-trail" data-exact-list-spacer aria-hidden="true" style="height:1000px"></div>
        </div>
      </div>
      <div id="bar-exiting-route" data-exact-bar-route style="--exact-safe-area-inset-top:10px;--exact-bar-height:52px">
        <header data-exact-clear="" data-exiting=""><h1>Leaving</h1></header>
        <div id="after-exiting">after exiting</div>
      </div>
      <div id="bar-wrapped-route" data-exact-bar-route style="--exact-safe-area-inset-top:10px;--exact-bar-height:52px">
        <div data-exact-list-item><header data-exact-clear=""><h1>Wrapped</h1></header></div>
        <div id="after-wrapped">after wrapped</div>
      </div>
      <dialog id="alert" role="alertdialog" open>
        <div id="alert-msg" data-exact-text>Message</div>
        <button id="alert-ok" data-native data-button-style="bordered"><span data-exact-text>OK</span></button>
        <div id="alert-tail" data-exact-text>After button</div>
      </dialog>
      <dialog id="alert-authored" role="alertdialog" data-exact-authored-dialog open>
        <div id="alert-authored-msg" data-exact-text>Authored</div>
        <button data-native data-button-style="bordered"><span data-exact-text>OK</span></button>
      </dialog>
      <dialog id="alert-override" role="alertdialog" open>
        <div id="alert-msg-override" class="msg-override" data-exact-text>Message</div>
        <button data-native data-button-style="bordered"><span data-exact-text>OK</span></button>
      </dialog>
      <section navigationPresentation="modal">
        <header>
          <button id="sheet-lead-close" data-native data-button-style="bordered" aria-label="Cancel"><img id="sheet-lead-close-img" data-symbol-source="symbol:close" data-symbol-path="M0 0"></button>
          <h2>Sheet</h2>
          <button id="sheet-save" data-native data-button-style="bordered" aria-label="Save"><img id="sheet-save-img" data-symbol-source="symbol:checkmark" data-symbol-path="M0 0"></button>
          <button id="sheet-close" data-native data-button-style="bordered" aria-label="Close"><img id="sheet-close-img" data-symbol-source="symbol:close" data-symbol-path="M0 0"></button>
        </header>
        <div>Body</div>
      </section>
      <section navigationPresentation="popover">
        <div>
          <header>
            <div role="heading" aria-level="2">Pop</div>
            <button id="pop-close" data-native data-button-style="plain" aria-label="Close"><img id="pop-close-img" data-symbol-source="symbol:close" data-symbol-path="M0 0"></button>
          </header>
        </div>
      </section>
      <button id="plain-icon" data-native data-button-style="plain" aria-label="Star"><img id="plain-icon-img" data-symbol-source="symbol:star" data-symbol-path="M0 0"></button>
      <div id="grid" role="list" style="height:500px;overflow:auto">
        <div data-exact-list-spacer aria-hidden="true" style="height:100px"></div>
        <div id="trail" data-exact-list-spacer aria-hidden="true" style="height:1000px"></div>
      </div>
      <div id="listrows" role="list" data-listrows="true" style="height:300px;overflow:auto">
        <div data-exact-list-spacer aria-hidden="true" style="height:100px"></div>
        <div id="lr-trail" data-exact-list-spacer aria-hidden="true" style="height:1000px"></div>
      </div>
    </div></body></html>`);

    await page.evaluate(() => {
      const populate = (container, trail, withButtons) => {
        for (let i = 0; i < 40; i++) {
          const row = document.createElement('div');
          row.setAttribute('role', 'listitem');
          row.setAttribute('data-listitemkey', `n:${i}`);
          for (let c = 0; c < 5; c++) {
            const card = document.createElement('div');
            if (withButtons) {
              const btn = document.createElement('button');
              btn.setAttribute('data-button-style', 'plain');
              btn.setAttribute('aria-label', `Card ${c}`);
              btn.textContent = `Card ${c}`;
              card.append(btn);
            } else {
              const span = document.createElement('span');
              span.textContent = `Card ${c}`;
              card.append(span);
            }
            row.append(card);
          }
          container.insertBefore(row, trail);
        }
        void container.offsetHeight;
      };
      populate(document.getElementById('grid'), document.getElementById('trail'), true);
      populate(document.getElementById('bar-grid'), document.getElementById('bar-trail'), true);
      populate(document.getElementById('listrows'), document.getElementById('lr-trail'), false);
    });

    const semantics = await page.evaluate(() => ({
      beforeBar: getComputedStyle(document.getElementById('before-bar')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      clearBar: getComputedStyle(document.getElementById('clear-bar')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      afterBar: getComputedStyle(document.getElementById('after-bar')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      afterBarOverride: getComputedStyle(document.getElementById('after-bar-override')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      afterExiting: getComputedStyle(document.getElementById('after-exiting')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      afterWrapped: getComputedStyle(document.getElementById('after-wrapped')).getPropertyValue('--exact-safe-area-inset-top').trim(),
      alertMsgMb: getComputedStyle(document.getElementById('alert-msg')).marginBottom,
      alertTailMb: getComputedStyle(document.getElementById('alert-tail')).marginBottom,
      alertAuthoredMb: getComputedStyle(document.getElementById('alert-authored-msg')).marginBottom,
      alertMsgOverrideMb: getComputedStyle(document.getElementById('alert-msg-override')).marginBottom,
      leadCloseImgDisplay: getComputedStyle(document.getElementById('sheet-lead-close-img')).display,
      leadCloseAfter: getComputedStyle(document.getElementById('sheet-lead-close'), '::after').content,
      saveImgDisplay: getComputedStyle(document.getElementById('sheet-save-img')).display,
      saveAfter: getComputedStyle(document.getElementById('sheet-save'), '::after').content,
      closeImgDisplay: getComputedStyle(document.getElementById('sheet-close-img')).display,
      closeImgPe: getComputedStyle(document.getElementById('sheet-close-img')).pointerEvents,
      closeOverflow: getComputedStyle(document.getElementById('sheet-close')).overflow,
      closeAfter: getComputedStyle(document.getElementById('sheet-close'), '::after').content,
      popCloseImgDisplay: getComputedStyle(document.getElementById('pop-close-img')).display,
      popCloseAfter: getComputedStyle(document.getElementById('pop-close'), '::after').content,
      plainIconOverflow: getComputedStyle(document.getElementById('plain-icon')).overflow,
      plainIconPe: getComputedStyle(document.getElementById('plain-icon-img')).pointerEvents,
    }));
    expect(semantics).toEqual({
      beforeBar: '10px',
      clearBar: '10px',
      afterBar: 'max(10px, 52px)',
      afterBarOverride: '8px',
      afterExiting: '10px',
      afterWrapped: 'max(10px, 52px)',
      alertMsgMb: '16px',
      alertTailMb: '0px',
      alertAuthoredMb: '0px',
      alertMsgOverrideMb: '4px',
      leadCloseImgDisplay: 'none',
      leadCloseAfter: '"Cancel"',
      saveImgDisplay: 'none',
      saveAfter: '"Save"',
      closeImgDisplay: 'block',
      closeImgPe: 'none',
      closeOverflow: 'visible',
      closeAfter: 'none',
      popCloseImgDisplay: 'block',
      popCloseAfter: 'none',
      plainIconOverflow: 'visible',
      plainIconPe: 'none',
    });

    const mountAndRetire = ({ id, trailId, withButtons }) => {
      const g = document.getElementById(id), trail = document.getElementById(trailId);
      const row = document.createElement('div');
      row.setAttribute('role', 'listitem');
      row.setAttribute('data-listitemkey', 'n:999');
      for (let c = 0; c < 5; c++) {
        const card = document.createElement('div');
        if (withButtons) {
          const btn = document.createElement('button');
          btn.setAttribute('data-button-style', 'plain');
          btn.setAttribute('aria-label', 'New');
          btn.textContent = 'New';
          card.append(btn);
        } else {
          const span = document.createElement('span');
          span.textContent = 'New';
          card.append(span);
        }
        row.append(card);
      }
      g.insertBefore(row, trail);
      void g.scrollTop;
      row.remove();
      void g.scrollTop;
    };

    const traceOp = async (arg) => {
      const { events } = await traceEvents(cdp, a => page.evaluate(mountAndRetire, a), arg);
      const lts = events.filter(e => e.name === 'UpdateLayoutTree' && e.ph === 'X');
      const sub = events.filter(e => e.name === 'StyleRecalcInvalidationTracking' && e.args?.data?.subtree === true).length;
      return { elems: lts.map(e => e.args?.elementCount ?? 0), sub };
    };

    // Standalone virtualized grid and a grid inside `[data-exact-bar-route]` restyle only the 11 new elements.
    const gridResult = await traceOp({ id: 'grid', trailId: 'trail', withButtons: true });
    expect(gridResult.sub).toBe(0);
    expect(Math.max(0, ...gridResult.elems)).toBeLessThanOrEqual(20);

    const barGridResult = await traceOp({ id: 'bar-grid', trailId: 'bar-trail', withButtons: true });
    expect(barGridResult.sub).toBe(0);
    expect(Math.max(0, ...barGridResult.elems)).toBeLessThanOrEqual(20);

    // Default-appearance `data-listrows` virtualized list: 0 subtree invalidations.
    const listrowsResult = await traceOp({ id: 'listrows', trailId: 'lr-trail', withButtons: false });
    expect(listrowsResult.sub).toBe(0);
    expect(Math.max(0, ...listrowsResult.elems)).toBeLessThan(100);

    // A later bare `*` rule (specificity 0,0,0) overrides both unlayered rules, while a later `@layer reset` loses.
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style><style>* { margin-bottom: 0; --exact-safe-area-inset-top: 0px; }</style></head><body><div id="exact-root">
      <div data-exact-bar-route style="--exact-safe-area-inset-top:10px;--exact-bar-height:52px">
        <header data-exact-clear=""><h1>Title</h1></header>
        <div id="star-after">after</div>
      </div>
      <dialog role="alertdialog" open><div id="star-msg">Message</div><button>OK</button></dialog>
    </div></body></html>`);
    expect(await page.evaluate(() => ({
      msgMb: getComputedStyle(document.getElementById('star-msg')).marginBottom,
      afterTop: getComputedStyle(document.getElementById('star-after')).getPropertyValue('--exact-safe-area-inset-top').trim(),
    }))).toEqual({ msgMb: '0px', afterTop: '0px' });

    await page.setContent(`<!doctype html><html><head><style>${sheet}</style><style>@layer reset { * { margin: 0; --exact-safe-area-inset-top: 0px; } }</style></head><body><div id="exact-root">
      <div data-exact-bar-route style="--exact-safe-area-inset-top:10px;--exact-bar-height:52px">
        <header data-exact-clear=""><h1>Title</h1></header>
        <div id="layer-after">after</div>
      </div>
      <dialog role="alertdialog" open><div id="layer-msg">Message</div><button>OK</button></dialog>
    </div></body></html>`);
    expect(await page.evaluate(() => ({
      msgMb: getComputedStyle(document.getElementById('layer-msg')).marginBottom,
      afterTop: getComputedStyle(document.getElementById('layer-after')).getPropertyValue('--exact-safe-area-inset-top').trim(),
    }))).toEqual({ msgMb: '16px', afterTop: 'max(10px, 52px)' });
  } finally {
    await browser.close();
  }
}, 60_000);

engineTest.webkit('DOM mutations avoid WebKit :has() invalidation stalls while preserving dialog, list-row, and tab-bar semantics', async () => {
  const browser = await suiteBrowser('webkit');
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, colorScheme: 'light' });
  const page = await context.newPage();
  try {
    // Wide semantics: direct and wrapped dialog sheets, stacked sheet-alone expansion, inspector exclusion, list-row press.
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style></head><body><div id="exact-root">
      <section id="direct-dialog" navigationPresentation="modal" data-exact-sheet-stacked="">
        <header><h2>Direct</h2><button data-button-style="bordered">Save</button></header>
        <div style="height:120px">Body</div>
      </section>
      <section id="wrapped-dialog" navigationPresentation="modal" data-exact-sheet-stacked="">
        <div id="wrapped-frame"><header><h2>Wrapped</h2><button data-button-style="bordered">Save</button></header><div style="height:120px">Body</div></div>
      </section>
      <section id="inspector-dialog" navigationPresentation="modal" data-exact-split="inspector">
        <header><h2>Inspector</h2><button data-button-style="bordered">Close</button></header>
        <div style="height:120px">Body</div>
      </section>
      <section id="card-sheet" navigationPresentation="modal">
        <header><h2>Card</h2><button data-button-style="bordered">Done</button></header>
        <div>Body 1</div>
        <div>Body 2</div>
      </section>
      <section id="ssr-stale" navigationPresentation="modal" data-exact-dialog-frame="box">
        <div id="ssr-stale-inner" data-exact-dialog-frame="inner"><header><h2>Card</h2></header><div>Body</div></div>
      </section>
      <div id="rows" role="list" data-listrows="true">
        <div data-exact-list-item><button id="r0" data-exact-on="press">Row 0</button></div>
        <div data-exact-list-item><button id="r1" data-exact-on="press">Row 1</button></div>
        <div data-exact-list-item><button id="r2" data-exact-on="press">Row 2</button></div>
      </div>
    </div><script type="module">${navigationSource}
      for (const el of document.querySelectorAll('[navigationPresentation]')) syncDialogFrame(el);
      window.__synced = true;
    </script></body></html>`);
    await page.waitForFunction(() => window.__synced === true);

    const wide = await page.evaluate(() => {
      const direct = document.getElementById('direct-dialog');
      const wrapped = document.getElementById('wrapped-dialog');
      const frame = document.getElementById('wrapped-frame');
      const inspector = document.getElementById('inspector-dialog');
      const card = document.getElementById('card-sheet');
      const stale = document.getElementById('ssr-stale');
      const staleInner = document.getElementById('ssr-stale-inner');
      const r0 = document.getElementById('r0'), r1 = document.getElementById('r1');
      const row3 = el => parseFloat(getComputedStyle(el).gridTemplateRows.split(' ')[2]);
      const stacked = [row3(direct), row3(frame)];
      direct.setAttribute('data-exact-sheet-alone', '');
      wrapped.setAttribute('data-exact-sheet-alone', '');
      frame.setAttribute('data-exact-sheet-alone', '');
      const alone = [row3(direct), row3(frame)];
      direct.removeAttribute('data-exact-sheet-alone');
      wrapped.removeAttribute('data-exact-sheet-alone');
      frame.removeAttribute('data-exact-sheet-alone');
      const sepBefore = [getComputedStyle(r0).boxShadow !== 'none', getComputedStyle(r1).boxShadow !== 'none'];
      r1.setAttribute('data-pressed', '');
      const sepPressed = [getComputedStyle(r0).boxShadow === 'none', getComputedStyle(r1).boxShadow === 'none'];
      r1.removeAttribute('data-pressed');
      const sepAfter = [getComputedStyle(r0).boxShadow !== 'none', getComputedStyle(r1).boxShadow !== 'none'];
      return {
        marks: [
          direct.getAttribute('data-exact-dialog-frame'),
          wrapped.getAttribute('data-exact-dialog-frame'),
          frame.getAttribute('data-exact-dialog-frame'),
          inspector.getAttribute('data-exact-dialog-frame'),
          card.getAttribute('data-exact-dialog-frame'),
          stale.getAttribute('data-exact-dialog-frame'),
          staleInner.getAttribute('data-exact-dialog-frame'),
        ],
        directFits: getComputedStyle(direct).getPropertyValue('--exact-sheet-stack-fits').trim(),
        wrappedFits: getComputedStyle(wrapped).getPropertyValue('--exact-sheet-stack-fits').trim(),
        wrappedDisplay: getComputedStyle(wrapped).display,
        frameMinHeight: getComputedStyle(frame).minHeight,
        inspectorFits: getComputedStyle(inspector).getPropertyValue('--exact-sheet-stack-fits').trim(),
        stacked,
        alone,
        sepBefore,
        sepPressed,
        sepAfter,
      };
    });
    expect(wide).toEqual({
      marks: ['route', 'box', 'inner', null, null, null, null],
      directFits: 'route',
      wrappedFits: 'box',
      wrappedDisplay: 'grid',
      frameMinHeight: '0px',
      inspectorFits: '',
      stacked: [0, 0],
      alone: [20, 20],
      sepBefore: [true, true],
      sepPressed: [true, true],
      sepAfter: [true, true],
    });

    // Narrow semantics and DOM mutation speed (with both narrow tab-bar and sheet rules active).
    await page.setViewportSize({ width: 390, height: 844 });
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style></head><body><div id="exact-root" style="--exact-safe-area-inset-bottom:20px;--exact-grouped-separator:rgb(128, 128, 128)">
      <div id="tab-nav" navigationKey="1" navigationBack="back">
        <div id="above-bar">Panel</div>
        <div role="tablist"><button role="tab" aria-controls="p1" data-button-style="bordered">Tab</button></div>
      </div>
      <div id="plain-nav" navigationKey="1" navigationBack="back">
        <div id="plain-route" navigationKey="1"><main id="plain-main"></main></div>
      </div>
      <div id="listrows" role="list" data-listrows="true"></div>
      <section id="modal" navigationPresentation="modal" data-exact-dialog-frame="box">
        <div data-exact-dialog-frame="inner"><header><h2>Edit</h2><button data-button-style="bordered">Done</button></header><div id="modal-body"></div></div>
      </section>
    </div></body></html>`);

    const narrow = await page.evaluate(() => {
      const aboveBar = getComputedStyle(document.getElementById('above-bar')).getPropertyValue('--exact-safe-area-inset-bottom').trim();
      const plainRoute = getComputedStyle(document.getElementById('plain-route')).getPropertyValue('--exact-safe-area-inset-bottom').trim();

      // Populate realistic subtrees: 100-block (~2,100-node) article, 120-row list, 60-row modal body.
      const main = document.getElementById('plain-main');
      for (let i = 0; i < 100; i++) {
        const block = document.createElement('div');
        for (let j = 0; j < 20; j++) { const s = document.createElement('span'); s.textContent = 'x'; block.append(s); }
        main.append(block);
      }
      const list = document.getElementById('listrows');
      for (let i = 0; i < 120; i++) {
        const item = document.createElement('div');
        item.setAttribute('data-exact-list-item', '');
        const btn = document.createElement('button');
        btn.setAttribute('data-exact-on', 'press');
        btn.textContent = `Row ${i}`;
        item.append(btn);
        list.append(item);
      }
      const mbody = document.getElementById('modal-body');
      for (let i = 0; i < 60; i++) {
        const r = document.createElement('div');
        for (let j = 0; j < 15; j++) { const s = document.createElement('span'); s.textContent = 'x'; r.append(s); }
        mbody.append(r);
      }
      void document.body.offsetHeight;

      const median = (fn) => {
        const samples = [];
        for (let i = 0; i < 3; i++) {
          const t0 = performance.now();
          fn();
          samples.push(performance.now() - t0);
        }
        return samples.sort((a, b) => a - b)[1];
      };

      const mainKids = [...main.children];
      const articleMs = median(() => { for (const k of mainKids) k.remove(); for (const k of mainKids) main.appendChild(k); });
      const nav = document.getElementById('plain-nav'), route = document.getElementById('plain-route');
      const routeMs = median(() => { route.remove(); nav.prepend(route); });
      const listKids = [...list.children].slice(0, 60);
      const listMs = median(() => { for (const k of listKids) k.remove(); for (const k of listKids) list.appendChild(k); });
      const modalKids = [...mbody.children];
      const modalMs = median(() => { for (const k of modalKids) k.remove(); for (const k of modalKids) mbody.appendChild(k); });

      return { aboveBar, plainRoute, articleMs, routeMs, listMs, modalMs };
    });

    expect(narrow.aboveBar).toBe('0px');
    expect(narrow.plainRoute).toBe('20px');
    // WebKit :has() invalidation regressions blow these mutations past hundreds or thousands of milliseconds.
    expect(narrow.articleMs).toBeLessThan(150);
    expect(narrow.routeMs).toBeLessThan(150);
    expect(narrow.listMs).toBeLessThan(100);
    expect(narrow.modalMs).toBeLessThan(150);

    // Full unpruned stylesheet (all grouped-separator, tablist, menu, and dialog rules active):
    // 2,400-row flat sibling clear + append into either a route or a modal sheet must avoid O(N^2) WebKit `:has()` stalls
    // (previously >300 ms across dialog, grouped-row, narrow tab-bar, and nested menu rules).
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style></head><body><div id="exact-root">
      <div id="plain-nav" navigationKey="1" navigationBack="back">
        <div id="plain-route" navigationKey="1"><main id="plain-main"><div id="flat-route"></div></main></div>
      </div>
      <section id="modal" navigationPresentation="modal" data-exact-dialog-frame="box">
        <div data-exact-dialog-frame="inner"><header><h2>Edit</h2><button data-button-style="bordered">Done</button></header><div id="flat-modal"></div></div>
      </section>
    </div></body></html>`);
    const flat = await page.evaluate(() => {
      const buildRows = (n) => {
        const frag = document.createDocumentFragment();
        for (let i = 0; i < n; i++) {
          const row = document.createElement('div');
          row.textContent = `Row ${i}`;
          frag.appendChild(row);
        }
        return frag;
      };
      const median = (fn) => {
        const samples = [];
        for (let i = 0; i < 3; i++) {
          const t0 = performance.now();
          fn();
          samples.push(performance.now() - t0);
        }
        return samples.sort((a, b) => a - b)[1];
      };
      const flatRoute = document.getElementById('flat-route');
      const flatModal = document.getElementById('flat-modal');
      flatRoute.appendChild(buildRows(2400));
      flatModal.appendChild(buildRows(2400));
      void document.body.offsetHeight;
      const flatPageMs = median(() => { flatRoute.textContent = ''; flatRoute.appendChild(buildRows(2400)); });
      const flatSheetMs = median(() => { flatModal.textContent = ''; flatModal.appendChild(buildRows(2400)); });
      return { flatPageMs, flatSheetMs };
    });
    expect(flat.flatPageMs).toBeLessThan(60);
    expect(flat.flatSheetMs).toBeLessThan(60);
  } finally {
    await browser.close();
  }
}, 60_000);

for (const engine of ['chromium', 'webkit']) engineTest[engine](`grouped separators, narrow unplaced tab bar, and menu checkmarks match without O(N^2) :has() (${engine})`, async () => {
  const browser = await suiteBrowser(engine);
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, colorScheme: 'light' });
  const page = await context.newPage();
  try {
    await page.setContent(`<!doctype html><html><head><style>${sheet}</style></head><body><div id="exact-root" style="--exact-safe-area-inset-bottom:20px;--exact-grouped-separator:rgb(128, 128, 128)">
      <div id="card1">
        <div id="g1" data-groupedrowseparator>Row 1</div>
        <div id="g2" data-groupedrowseparator>Row 2</div>
        <div id="g3" data-groupedrowseparator data-exact-hidden style="display:none">Hidden</div>
      </div>
      <div id="card2">
        <div id="h1" data-groupedrowseparator>Row 1</div>
        <div id="h2" data-groupedrowseparator data-exact-hidden style="display:none">Hidden</div>
        <div id="h3">Trailing sibling</div>
      </div>
      <div id="nav-ok" navigationKey="1" navigationBack="back">
        <div id="above-ok">Panel</div>
        <div id="tl-ok" role="tablist"><button role="tab" aria-controls="p1" data-button-style="bordered">Tab</button></div>
        <dialog></dialog>
      </div>
      <div id="nav-after" navigationKey="1" navigationBack="back">
        <div id="above-after">Panel</div>
        <div id="tl-after" role="tablist"><button role="tab" aria-controls="p1" data-button-style="bordered">Tab</button></div>
        <div>Footer</div>
      </div>
      <div id="nav-two" navigationKey="1" navigationBack="back">
        <div role="tablist"><button role="tab" data-button-style="bordered">Seg</button></div>
        <div id="above-two">Panel</div>
        <div id="tl-two" role="tablist"><button role="tab" aria-controls="p1" data-button-style="bordered">Tab</button></div>
      </div>
      <div role="menu">
        <button id="m1" data-button-style="plain" aria-checked="true">Checked</button>
        <div data-exact-list-item><button id="m2" data-button-style="plain" aria-checked="false">Unchecked</button></div>
        <div data-exact-list-item><button id="m3" aria-checked="true"><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw="><span data-exact-text>Raster</span></button></div>
        <button id="m4"><div>Custom</div></button>
      </div>
    </div></body></html>`);

    const got = await page.evaluate(() => {
      const hasSep = id => getComputedStyle(document.getElementById(id)).backgroundImage.includes('linear-gradient');
      const inset = id => getComputedStyle(document.getElementById(id)).getPropertyValue('--exact-safe-area-inset-bottom').trim();
      const after = id => {
        const s = getComputedStyle(document.getElementById(id), '::after');
        return [s.content, s.backgroundColor !== 'rgba(0, 0, 0, 0)'];
      };
      return {
        card1: [hasSep('g1'), hasSep('g2'), hasSep('g3')],
        card2: [hasSep('h1'), hasSep('h2')],
        insets: [inset('above-ok'), inset('above-after'), inset('above-two')],
        menu: ['m1', 'm2', 'm3', 'm4'].map(after),
      };
    });
    expect(got).toEqual({
      card1: [true, false, false],
      card2: [true, false],
      insets: ['0px', '20px', '20px'],
      menu: [['""', true], ['""', false], ['""', true], ['none', false]],
    });
  } finally {
    await browser.close();
  }
}, 60_000);
