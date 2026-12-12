import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// navigation/scroll.js `syncDocumentScrollLock` in Chromium (#3718, #3916): a commit's lock asks each of the document's
// dialogs and alertdialogs whether it is open now, allows touch drags along reversed flex and RTL axes inside locked
// layers while blocking boundary chaining, and applies scroll-lock `overscroll-behavior: contain` at zero specificity.
import { test, expect } from 'bun:test';
import { suiteBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';

const check = need('chrome', chromium().unavailable);
const source = readFileSync(new URL('../navigation.js', import.meta.url), 'utf8');
const baseSheet = readFileSync(new URL('../index.html', import.meta.url), 'utf8').match(/<style>([\s\S]*?)<\/style>/)[1];

/** A page the document scrolls, with the navigation module's lock on `window` as `commit()`, which locks as a commit
 * does and answers whether the page is locked, and `queries`, the document-wide queries for open modals. */
async function lockPage(browser) {
  const page = await browser.newPage();
  await page.setContent(`<!doctype html><html data-scrolldocument><body><div id="exact-root">
    <div id="page" data-scrolldocument="true" style="height: 3000px"></div></div><script type="module">${source}
    const page = document.getElementById('page');
    window.commit = () => (syncDocumentScrollLock([page]), isDocumentScrollLocked());
    window.queries = 0;
    const all = Document.prototype.querySelectorAll;
    Document.prototype.querySelectorAll = function (selector) { if (/:modal/.test(selector)) window.queries++; return all.call(this, selector); };
    window.ready = true;</script></body></html>`);
  await page.waitForFunction('window.ready === true');
  return page;
}

check('an open dialog moved into the document locks the next commit', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await lockPage(browser);
    const got = await page.evaluate(() => {
      const before = commit();
      const host = document.body.appendChild(document.createElement('div')), shadow = host.attachShadow({ mode: 'open' });
      const dialog = shadow.appendChild(document.createElement('dialog'));
      dialog.showModal();
      // A query over the document does not see into a shadow root.
      const shadowed = commit();
      document.body.moveBefore(dialog, null);
      const moved = [dialog.matches(':modal'), commit()];
      dialog.close();
      return { before, shadowed, moved, closed: commit(), queries };
    });
    expect(got).toEqual({ before: false, shadowed: false, moved: [true, true], closed: false, queries: 0 });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('an alertdialog popover shown after a commit in its beforetoggle locks the next commit, before its toggle', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await lockPage(browser);
    const got = await page.evaluate(() => {
      commit();
      const pop = document.body.appendChild(Object.assign(document.createElement('div'), { popover: 'manual' }));
      pop.setAttribute('role', 'alertdialog');
      const during = [];
      pop.addEventListener('beforetoggle', () => during.push(commit()));
      pop.showPopover();
      // `toggle` is queued: this commit runs before it.
      const shown = commit();
      pop.hidePopover();
      return { during, shown, hidden: commit(), queries };
    });
    expect(got).toEqual({ during: [false, true], shown: true, hidden: false, queries: 0 });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('a modal dialog another window made, adopted into the document, locks the next commit', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await lockPage(browser);
    const got = await page.evaluate(() => {
      const before = commit();
      const frame = document.body.appendChild(document.createElement('iframe'));
      const dialog = frame.contentDocument.createElement('dialog');
      document.body.append(dialog);
      dialog.showModal();
      const shown = [dialog instanceof Element, dialog.matches(':modal'), commit()];
      dialog.close();
      return { before, shown, closed: commit(), queries };
    });
    expect(got).toEqual({ before: false, shown: [false, true, true], closed: false, queries: 0 });
    await page.close();
  } finally { await browser.close(); }
}, 60000);

check('scroll lock allows touch drags on row-reverse (ltr and rtl) and column-reverse scrollers (#3916)', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const context = await browser.newContext({ viewport: { width: 412, height: 823 }, hasTouch: true });
    const page = await context.newPage();
    const cdp = await context.newCDPSession(page);
    await page.setContent(`<!doctype html><html data-scrolldocument><head><style>
      ${baseSheet}
      .chain { overscroll-behavior: auto; }
      .scroller { width: 200px; height: 120px; overflow: auto; }
      .hcard { min-width: 200px; height: 120px; flex-shrink: 0; }
      .vcard { width: 200px; min-height: 120px; flex-shrink: 0; }
    </style></head><body><div id="exact-root">
      <div id="page" data-scrolldocument="true" inert style="height: 3000px"></div>
      <div id="modal" role="dialog" aria-modal="true" style="position:fixed;inset:0;display:grid;grid-template-columns:1fr 1fr;gap:4px;align-content:start;background:#fff">
        <div id="ltr-rowrev" class="scroller" style="direction:ltr;display:flex;flex-direction:row-reverse"><div class="hcard">A</div><div class="hcard">B</div></div>
        <div id="ltr-inflex-rowrev" class="scroller" style="direction:ltr;display:inline-flex;flex-direction:row-reverse"><div class="hcard">A</div><div class="hcard">B</div></div>
        <div id="rtl-rowrev" class="scroller" style="direction:rtl;display:flex;flex-direction:row-reverse"><div class="hcard">A</div><div class="hcard">B</div></div>
        <div id="rtl-row" class="scroller" style="direction:rtl;display:flex;flex-direction:row"><div class="hcard">A</div><div class="hcard">B</div></div>
        <div id="ltr-colrev" class="scroller" style="direction:ltr;display:flex;flex-direction:column-reverse"><div class="vcard">A</div><div class="vcard">B</div></div>
        <div id="ltr-inflex-colrev" class="scroller" style="direction:ltr;display:inline-flex;flex-direction:column-reverse"><div class="vcard">A</div><div class="vcard">B</div></div>
        <div id="default-inner" data-scroll="true" style="width:80px;height:40px"></div>
        <div id="chained-inner" data-scroll="true" class="chain" style="width:80px;height:40px"></div>
      </div>
    </div><script type="module">${source}
      const page = document.getElementById('page');
      window.locked = (syncDocumentScrollLock([page]), isDocumentScrollLocked());
      window.prevented = 0;
      window.moves = 0;
      document.addEventListener('touchmove', (e) => {
        window.moves++;
        if (e.defaultPrevented) window.prevented++;
      });
      window.ready = true;
    </script></body></html>`);
    await page.waitForFunction('window.ready === true');
    expect(await page.evaluate(() => window.locked)).toBe(true);

    // Real CDP touch drag across a scroller's box from (x0, y0) to (x1, y1).
    async function touchDrag(id, dx, dy, steps = 10) {
      const box = await page.locator(`#${id}`).boundingBox();
      const x0 = box.x + box.width / 2 - dx / 2;
      const y0 = box.y + box.height / 2 - dy / 2;
      await page.evaluate(() => { window.prevented = 0; window.moves = 0; });
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: x0, y: y0, id: 1 }] });
      for (let i = 1; i <= steps; i++) {
        await cdp.send('Input.dispatchTouchEvent', {
          type: 'touchMove',
          touchPoints: [{ x: x0 + (dx * i) / steps, y: y0 + (dy * i) / steps, id: 1 }],
        });
      }
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
      return page.evaluate((elId) => {
        const el = document.getElementById(elId);
        return {
          moves: window.moves,
          prevented: window.prevented,
          scrollLeft: Math.round(el.scrollLeft),
          scrollTop: Math.round(el.scrollTop),
        };
      }, id);
    }

    // 1. ltr row-reverse (flex & inline-flex): starts at 0, rightward drag scrolls into negative scrollLeft.
    for (const id of ['ltr-rowrev', 'ltr-inflex-rowrev']) {
      const r = await touchDrag(id, 120, 0);
      expect(r.moves).toBeGreaterThan(0);
      expect(r.prevented).toBe(0);
      expect(r.scrollLeft).toBeLessThan(-40);
    }

    // 2. rtl row-reverse: rtl and row-reverse cancel out -> starts at 0, leftward drag scrolls into positive scrollLeft.
    const rtlRev = await touchDrag('rtl-rowrev', -120, 0);
    expect(rtlRev.moves).toBeGreaterThan(0);
    expect(rtlRev.prevented).toBe(0);
    expect(rtlRev.scrollLeft).toBeGreaterThan(40);

    // 3. rtl row: starts at 0, rightward drag scrolls into negative scrollLeft.
    const rtlRow = await touchDrag('rtl-row', 120, 0);
    expect(rtlRow.moves).toBeGreaterThan(0);
    expect(rtlRow.prevented).toBe(0);
    expect(rtlRow.scrollLeft).toBeLessThan(-40);

    // 4. column-reverse (flex & inline-flex): starts at 0, downward drag scrolls into negative scrollTop.
    for (const id of ['ltr-colrev', 'ltr-inflex-colrev']) {
      const r = await touchDrag(id, 0, 80);
      expect(r.moves).toBeGreaterThan(0);
      expect(r.prevented).toBe(0);
      expect(r.scrollTop).toBeLessThan(-20);
    }

    // 5. Boundary checks at both ends of reversed X, cancelled rtl row-reverse, and reversed Y.
    const boundaries = await page.evaluate(() => {
      const probe = (id, pos, isY, d0, d1) => {
        const el = document.getElementById(id);
        if (isY) el.scrollTop = pos; else el.scrollLeft = pos;
        const start = new Event('touchstart', { bubbles: true, cancelable: true });
        Object.defineProperty(start, 'touches', { value: [{ clientX: isY ? 50 : d0, clientY: isY ? d0 : 50 }] });
        el.dispatchEvent(start);
        const move = new Event('touchmove', { bubbles: true, cancelable: true });
        Object.defineProperty(move, 'touches', { value: [{ clientX: isY ? 50 : d1, clientY: isY ? d1 : 50 }] });
        el.dispatchEvent(move);
        el.dispatchEvent(new Event('touchend', { bubbles: true }));
        return move.defaultPrevented;
      };
      return {
        // ltr row-reverse: 0 .. -200
        rowRevAtOriginLeft: probe('ltr-rowrev', 0, false, 100, 60),
        rowRevAtOriginRight: probe('ltr-rowrev', 0, false, 100, 140),
        rowRevAtEndRight: probe('ltr-rowrev', -200, false, 100, 140),
        rowRevAtEndLeft: probe('ltr-rowrev', -200, false, 100, 60),
        // rtl row-reverse (cancelled): 0 .. +200
        rtlRowRevAtOriginRight: probe('rtl-rowrev', 0, false, 100, 140),
        rtlRowRevAtOriginLeft: probe('rtl-rowrev', 0, false, 100, 60),
        rtlRowRevAtEndLeft: probe('rtl-rowrev', 200, false, 100, 60),
        rtlRowRevAtEndRight: probe('rtl-rowrev', 200, false, 100, 140),
        // column-reverse: 0 .. -120
        colRevAtOriginUp: probe('ltr-colrev', 0, true, 100, 60),
        colRevAtOriginDown: probe('ltr-colrev', 0, true, 100, 140),
        colRevAtEndDown: probe('ltr-colrev', -120, true, 100, 140),
        colRevAtEndUp: probe('ltr-colrev', -120, true, 100, 60),
        // Zero-specificity lock overscroll-behavior: contain yields to a static authored class.
        defaultOverscroll: getComputedStyle(document.getElementById('default-inner')).overscrollBehavior,
        chainedOverscroll: getComputedStyle(document.getElementById('chained-inner')).overscrollBehavior,
      };
    });
    expect(boundaries).toEqual({
      rowRevAtOriginLeft: true,
      rowRevAtOriginRight: false,
      rowRevAtEndRight: true,
      rowRevAtEndLeft: false,
      rtlRowRevAtOriginRight: true,
      rtlRowRevAtOriginLeft: false,
      rtlRowRevAtEndLeft: true,
      rtlRowRevAtEndRight: false,
      colRevAtOriginUp: true,
      colRevAtOriginDown: false,
      colRevAtEndDown: true,
      colRevAtEndUp: false,
      defaultOverscroll: 'contain',
      chainedOverscroll: 'auto',
    });
    await context.close();
  } finally { await browser.close(); }
}, 60000);
