// A virtualized list's anchor correction across a commit that shortens the list (#3299): the browser clamps a port
// to a shorter list at the next layout read, and a write that lengthens it again before the glue reads the port
// leaves that clamp short of the end, where the glue would take it for the reader's scroll (list.js `hold`).
import { beforeAll, beforeEach, afterEach, afterAll, test as bunTest, expect } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { cdpBrowser, chromium, DESKTOP_INPUT } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

const { unavailable } = chromium();
const test = need('chrome', unavailable, { test: bunTest });
let server, cdp, evaluate, call, targetId;
// Register the shared browser's shutdown hook before beforeAll runs.
const suite = unavailable ? null : await cdpBrowser({ args: [DESKTOP_INPUT] });
beforeAll(async () => {
  if (unavailable) return;
  server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/names.js') return new Response('export const sourceTypes = {};', {headers: {'content-type':'text/javascript'}});
    // A module that re-exports the host's own reaches it through `../web/`.
    const file = path.startsWith('/web/') ? `..${path}` : existsSync(new URL(`.${path}`, import.meta.url)) ? `.${path}` : `../web${path}`;
    return new Response(path.endsWith('.js') ? readFileSync(new URL(file, import.meta.url)) : '<!doctype html><body><main id="exact-root"></main>', {
      headers: { 'content-type': path.endsWith('.js') ? 'text/javascript' : 'text/html' },
    });
  }});
  ({ cdp } = suite);
}, 60_000); // hang bounds: Chrome's launch and exit are awaited as events, and take longer than 5 s under load
beforeEach(async () => {
  if (unavailable) return;
  let sessionId;
  ({ targetId, sessionId } = await suite.page());
  call = (method, params) => cdp.send(method, params, sessionId);
  evaluate = async expression => {
    const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  await call('Page.navigate', { url: `http://127.0.0.1:${server.port}` });
  await evaluate(`Promise.all([import('/rt.js'), import('/list.js'), import('/pieces.js')]).then(async ([rt, list, pieces]) => {
    globalThis.rt = rt; globalThis.list = list; globalThis.pieces = pieces; rt.clock.agent = true;
    // Presence, whose exits a leaving row plays, measures layout in each commit
    pieces.pr(); await pieces.pieces();
    globalThis.settle = async () => { rt.settled(); await exact.lists.pending(); await exact.lists.settle(); };
    // A list of 30 rows of 52 px and the rows 100 to 139 after them, in a 390 by 336 port
    globalThis.rows = { above: Array.from({length:30}, (_, i) => i), below: Array.from({length:40}, (_, i) => 100 + i) };
    globalThis.port = (css = 'width:390px;height:336px;overflow:auto', parent = document.getElementById('exact-root')) => {
      const el = document.createElement('div');
      el.style.cssText = css;
      parent.append(el);
      return el;
    };
    globalThis.rowOf = height => (w, n) => {
      const row = document.createElement('div'); row.style.height = height + 'px'; row.textContent = n(); w.append(row);
    };
    globalThis.y = (port, key) => {
      const row = port.querySelector('[data-listitemkey="' + key + '"]');
      return row ? row.getBoundingClientRect().top - port.getBoundingClientRect().top : null;
    };
  })`);
}, 60_000);
afterEach(async () => {
  if (!targetId) return;
  const id = targetId; targetId = null;
  await cdp.send('Target.closeTarget', { targetId: id }).catch(() => {});
}, 60_000);
afterAll(async () => {
  await suite?.close();
  server?.stop(true);
}, 60_000);

// The reader's own move holds whether its scroll event has run or not.
test('an anchor holds through rows taken out before it though the extent grows back before the glue reads', async () => {
  const rounds = await evaluate(`(async () => {
    const el = port(), data = rt.sig(rows.below);
    const own = rt.scope(() => list.vl(el, data, n => n(), (w, n) => {
      const row = document.createElement('div'); row.style.height = '52px'; row.textContent = n(); w.append(row);
    }, {est:56, pw:[390], ph:[336]}));
    const spacer = document.createElement('div');
    spacer.style.height = '2000px';
    // A layout read and a write that lengthens the port's extent, both before the lists' commit
    const regrow = () => { el.scrollTop; el.append(spacer); };
    await settle();
    const rounds = [];
    for (const reader of ['still', 'unreported', 'moving']) {
      el.scrollTop = 1000; el.dispatchEvent(new Event('scroll'));
      await settle();
      const start = y(el, 'n:120');
      rt.commit(() => rt.W(data, rows.above.concat(rows.below)));
      await settle();
      const inserted = y(el, 'n:120');
      if (reader === 'unreported') el.scrollTop -= 40;
      if (reader === 'moving') for (let i = 0; i < 2; i++) { el.scrollTop -= 1; el.dispatchEvent(new Event('scroll')); }
      const moved = y(el, 'n:120');
      rt.After.unshift(regrow);
      try { rt.commit(() => rt.W(data, rows.below)); }
      finally { const i = rt.After.indexOf(regrow); if (i >= 0) rt.After.splice(i, 1); spacer.remove(); }
      await settle();
      rounds.push([reader, start, inserted, moved, y(el, 'n:120')]);
    }
    rt.end(own); el.remove(); rt.settled();
    return rounds;
  })()`);
  expect(rounds.flat()).not.toContain(null);
  expect(rounds).toEqual(rounds.map(([reader, start, , moved]) => [reader, start, start, moved, moved]));
  expect(rounds.map(([, , inserted, moved]) => inserted - moved)).toEqual([0, -40, -2]);
}, 60_000);

// A row's exit reads its box as it leaves, after the rows before it have left; the rows kept after them then arrive
// taller than their estimate.
test('an anchor holds though a leaving row reads layout as the rows before it leave', async () => {
  const result = await evaluate(`(async () => {
    const el = port(), data = rt.sig(rows.above.concat(rows.below));
    const own = rt.scope(() => list.vl(el, data, n => n(), (w, n) => {
      const row = document.createElement('div'); row.style.height = n() >= 134 ? '320px' : '52px'; row.textContent = n(); w.append(row);
      if (n() === 29) row.style.setProperty('--exact-exit-animation', 'fade 100ms linear');
    }, {est:52, pw:[390], ph:[336], keep: () => data().filter(n => n < 30 || n === 120 || (data()[0] === 100 && n >= 134))}));
    await settle();
    el.scrollTop = 2560; el.dispatchEvent(new Event('scroll'));
    await settle();
    const before = [el.scrollTop, y(el, 'n:120')];
    rt.commit(() => rt.W(data, rows.below));
    await settle();
    const after = [el.scrollTop, y(el, 'n:120')];
    rt.end(own); el.remove(); rt.settled();
    return { before, after };
  })()`);
  expect(result).toEqual({ before: [2560, 40], after: [2560 - 30 * 52, 40] });
}, 60_000);

// Rows leave before the rows that replace them arrive, and a focused one's blur handler reads layout between; a list
// that follows its end below a sibling, which grows back before the glue reads the shared port.
test('an anchor holds though layout is read before replacing rows arrive, and a followed end lands though its port grows back', async () => {
  const result = await evaluate(`(async () => {
    const out = {};
    {
      const el = port(), small = [200, 201].concat(rows.below), data = rt.sig(small);
      let input;
      const own = rt.scope(() => list.vl(el, data, n => n(), (w, n) => {
        rowOf(52)(w, n);
        if (n() === 29) { input = document.createElement('input'); input.onblur = () => el.scrollTop; w.firstChild.append(input); }
      }, {est:52, pw:[390], ph:[336], keep: () => data().filter(n => n < 30 || n >= 200 || n === 139)}));
      await settle();
      el.scrollTop = el.scrollHeight; el.dispatchEvent(new Event('scroll'));
      await settle();
      const start = y(el, 'n:139');
      rt.commit(() => rt.W(data, rows.above.concat(rows.below)));
      await settle();
      input.focus({preventScroll: true});
      rt.commit(() => rt.W(data, small));
      await settle();
      out.replaced = [start, y(el, 'n:139')];
      rt.end(own); el.remove(); rt.settled();
    }
    {
      const outer = port(), el = port('display:block', outer), foot = port('height:150px', outer);
      const data = rt.sig(rows.above.concat(rows.below));
      const own = rt.scope(() => list.vl(el, data, n => n(), rowOf(52), {est:52, pw:[390], ph:[], keep: () => [139], follow: () => true}));
      await settle();
      outer.scrollTop = 3304; outer.dispatchEvent(new Event('scroll'));
      await settle();
      const start = y(outer, 'n:139');
      const regrow = () => { outer.scrollTop; foot.style.height = '1150px'; };
      rt.After.unshift(regrow);
      try { rt.commit(() => rt.W(data, rows.below)); }
      finally { const i = rt.After.indexOf(regrow); if (i >= 0) rt.After.splice(i, 1); foot.style.height = '150px'; }
      await settle();
      out.followed = [start, y(outer, 'n:139')];
      rt.end(own); outer.remove(); rt.settled();
    }
    return out;
  })()`);
  expect(result).toEqual({ replaced: [284, 284], followed: [284, 284] });
}, 60_000);

// The list keeps its extent without reading layout, and only until the tree is in place: a mirrored offset that equals
// where the port was asks no jump, the other axis keeps its offset, a row list under the reader's hand, which is not
// corrected, is not clamped, an authored offset on an ancestor port meets the shorter list, and presence measures a
// neighbour where the shorter list puts it.
test('the extent a shortening commit keeps changes nothing the rest of the commit reads or writes', async () => {
  const result = await evaluate(`(async () => {
    const out = {};
    {
      const el = port(), data = rt.sig(rows.above.concat(rows.below)), grown = rt.sig(false), mirror = rt.sig(0);
      const own = rt.scope(() => {
        rt.P(el, 'scrollTop', mirror);
        list.vl(el, data, n => n(), (w, n) => {
          const row = document.createElement('div'); row.style.height = '52px'; row.textContent = n(); w.append(row);
          if (n() === 135) rt.S(row, 'height', 'px', () => grown() ? 1500 : 52);
        }, {est:52, pw:[390], ph:[336], keep: () => [135]});
      });
      await settle();
      el.scrollTop = 2560; el.dispatchEvent(new Event('scroll'));
      await settle();
      rt.commit(() => { rt.W(data, rows.below); rt.W(grown, true); rt.W(mirror, 2560); });
      await settle();
      out.mirrored = [el.scrollTop, y(el, 'n:120')];
      rt.end(own); el.remove(); rt.settled();
    }
    {
      const el = port(), data = rt.sig(rows.above.concat(rows.below)), grown = rt.sig(false);
      const own = rt.scope(() => list.vl(el, data, n => n(), (w, n) => {
        const row = document.createElement('div'); row.style.height = '52px'; row.textContent = n(); w.append(row);
        if (n() === 0) row.style.width = '1400px';
        if (n() === 120) rt.S(row, 'width', 'px', () => grown() ? 1400 : 200);
      }, {est:52, pw:[390], ph:[336], keep: () => [0, 120]}));
      await settle();
      el.scrollTop = 2560; el.scrollLeft = 500; el.dispatchEvent(new Event('scroll'));
      await settle();
      rt.commit(() => { rt.W(data, rows.below); rt.W(grown, true); });
      await settle();
      out.crossed = [el.scrollTop, el.scrollLeft];
      rt.end(own); el.remove(); rt.settled();
    }
    {
      const el = port('display:flex;flex-direction:row;width:336px;height:80px;overflow:auto');
      const data = rt.sig(rows.above.concat(rows.below)), grown = rt.sig(false);
      const own = rt.scope(() => list.vl(el, data, n => n(), (w, n) => {
        const card = document.createElement('div'); card.style.cssText = 'width:52px;height:52px'; card.textContent = n(); w.append(card);
        if (n() === 135) rt.S(card, 'width', 'px', () => grown() ? 1500 : 52);
      }, {x:true, est:52, pw:[336], ph:[80], keep: () => [135]}));
      await settle();
      el.scrollLeft = 2560; el.dispatchEvent(new Event('scroll'));
      await settle();
      el.scrollLeft -= 1; el.dispatchEvent(new Event('scroll'));
      rt.commit(() => { rt.W(data, rows.below); rt.W(grown, true); });
      const committed = el.scrollLeft;
      await settle();
      out.moving = [committed, el.scrollLeft];
      rt.end(own); el.remove(); rt.settled();
    }
    {
      const outer = port(), el = port('display:block', outer), data = rt.sig(rows.above.concat(rows.below)), authored = rt.sig(0);
      const own = rt.scope(() => {
        rt.P(outer, 'scrollTop', authored);
        list.vl(el, data, n => n(), rowOf(52), {est:52, pw:[390], ph:[], keep: () => [135]});
      });
      await settle();
      outer.scrollTop = 3304; outer.dispatchEvent(new Event('scroll'));
      await settle();
      rt.commit(() => { rt.W(data, rows.below); rt.W(authored, 1950); });
      await settle();
      out.authored = outer.scrollTop;
      rt.end(own); outer.remove(); rt.settled();
    }
    {
      // A port its content sizes, in a column with a neighbour that has a layout transition
      const box = port('display:flex;flex-direction:column;width:390px;height:700px');
      const el = port('flex:1 1 auto;min-height:0;overflow:auto', box);
      const mark = port('flex:0 0 40px;--exact-layout-transition:2000 0 linear', box);
      port('flex:1 1 auto;min-height:0;height:1400px', box);
      const data = rt.sig(rows.above.concat(rows.below));
      const own = rt.scope(() => { pieces.pr(mark); list.vl(el, data, n => n(), rowOf(52), {est:52, pw:[390], ph:[]}); });
      await settle();
      el.scrollTop = 2560; el.dispatchEvent(new Event('scroll'));
      await settle();
      const top = mark.offsetTop;
      rt.commit(() => rt.W(data, rows.below));
      out.neighbour = [top - mark.offsetTop, mark.getAnimations().some(a => a.id === 'exact-layout-move')];
      rt.end(own); box.remove(); rt.settled();
    }
    return out;
  })()`);
  expect(result).toEqual({ mirrored: [2560 - 30 * 52, 40], crossed: [2560 - 30 * 52, 500], moving: [2559, 2559],
    authored: 2080 - 336, neighbour: [83, true] });
}, 60_000);

// A tree update that throws before `settled()` releases any spacer `hold` inserted so nothing stays behind in the DOM.
test('a throwing tree update releases held spacers before returning', async () => {
  const result = await evaluate(`(async () => {
    const el = port(), data = rt.sig(rows.above.concat(rows.below)), boom = rt.sig(false);
    const own = rt.scope(() => {
      list.vl(el, data, n => n(), rowOf(52), {est:52, pw:[390], ph:[336]});
      rt.effect(() => { if (boom()) throw new Error('sibling failed'); });
    });
    await settle();
    el.scrollTop = 2560; el.dispatchEvent(new Event('scroll'));
    await settle();
    const ok = rt.commit(() => { rt.W(data, rows.below); rt.W(boom, true); });
    const spacers = [...el.querySelectorAll('[data-exact-list-spacer]')].map(s => [s.style.height, s.style.overflowAnchor]);
    rt.end(own); el.remove();
    return { ok, anchored: spacers.some(([, a]) => a === 'none'), spacers };
  })()`);
  expect(result.ok).toBe(false);
  expect(result.anchored).toBe(false);
}, 60_000);

// Focusing a kept last row with rows shorter than estimated-item-height (#2785): newly mounted overscan rows shrink
// the DOM past the relative correction's target, and keeping that clamp prevents double-subtracting the shrink.
test('focusing a kept last row reaches the end when rows lay out shorter than estimated-item-height', async () => {
  const result = await evaluate(`(async () => {
    const commands = await import('/commands.js');
    const focusCmd = commands.focus(() => {}, () => true);
    const items = Array.from({ length: 1000 }, (_, i) => i);
    const run = async opts => {
      const prevAgent = rt.clock.agent;
      rt.clock.agent = opts.agent;
      const kept = rt.sig('');
      const el = port(opts.css ?? 'width:300px;height:320px;overflow:auto;display:flex;flex-direction:column');
      el.id = 'rows';
      const own = rt.scope(() => list.vl(el, () => items, n => 'row-' + (n() + 1), (w, n) => {
        const row = document.createElement('div');
        row.id = 'row-' + (n() + 1);
        row.tabIndex = -1;
        row.style.cssText = opts.x
          ? 'width:' + opts.rowSize + 'px;height:60px;flex:0 0 auto;box-sizing:border-box;overflow:hidden'
          : 'height:' + opts.rowSize + 'px;padding:4px;box-sizing:border-box;overflow:hidden';
        row.textContent = 'Row ' + (n() + 1);
        w.append(row);
      }, {
        x: !!opts.x, est: opts.est, ...(opts.gap ? { gap: opts.gap } : {}),
        pw: opts.x ? [320] : [300], ph: opts.x ? [80] : [320],
        keep: () => kept() ? [kept()] : [],
      }));
      const waitQuiet = async () => {
        rt.settled();
        await exact.lists.pending();
        if (opts.agent) {
          await exact.lists.settle();
          await exact.lists.fireOwedScrolls();
        } else {
          const c = el.$list;
          for (let f = 0; f < 80; f++) {
            await new Promise(r => requestAnimationFrame(r));
            if (f >= 4 && !c.pending && !c.correction && c.mounted.every(m => c.index.measured(m.key))) break;
          }
        }
      };
      await waitQuiet();
      const target = opts.target ?? 'row-1000';
      rt.commit(() => rt.W(kept, target));
      focusCmd(target, !!opts.preventScroll);
      await waitQuiet();
      await waitQuiet();
      if (opts.scrollUp) {
        el.scrollTop = el.scrollTop - opts.scrollUp;
        el.dispatchEvent(new Event('scroll'));
        await waitQuiet();
      }
      const row = document.getElementById(target);
      const pr = el.getBoundingClientRect(), rr = row.getBoundingClientRect();
      const off = opts.x ? el.scrollLeft : el.scrollTop;
      const max = opts.x ? el.scrollWidth - el.clientWidth : el.scrollHeight - el.clientHeight;
      const endDelta = Math.round(((opts.x ? rr.right - pr.right : rr.bottom - pr.bottom)) * 10) / 10;
      const inside = opts.x ? rr.left >= pr.left - 0.5 && rr.right <= pr.right + 0.5 : rr.top >= pr.top - 0.5 && rr.bottom <= pr.bottom + 0.5;
      const active = document.activeElement?.id ?? null;
      rt.end(own); el.remove(); rt.settled();
      rt.clock.agent = prevAgent;
      return { atEnd: Math.abs(off - max) <= 0.5, off: Math.round(off), fromEnd: Math.round(max - off), endDelta, inside, active };
    };
    return {
      shortAgent: await run({ agent: true, est: 40, rowSize: 28 }),
      shortReal: await run({ agent: false, est: 40, rowSize: 28 }),
      paddedBorder: await run({ agent: true, est: 40, rowSize: 28, css: 'width:300px;height:320px;overflow:auto;display:flex;flex-direction:column;padding:12px 0 16px 0;border:4px solid black;box-sizing:border-box' }),
      horizGap: await run({ agent: true, x: true, est: 80, rowSize: 40, gap: 14, css: 'width:320px;height:80px;overflow:auto;display:flex;flex-direction:row;column-gap:14px;padding:0 16px 0 12px;border:4px solid black;box-sizing:border-box' }),
      tallAgent: await run({ agent: true, est: 20, rowSize: 48 }),
      midShort: await run({ agent: true, est: 40, rowSize: 28, target: 'row-500' }),
      preventScroll: await run({ agent: true, est: 40, rowSize: 28, preventScroll: true }),
      scrollUpAfter: await run({ agent: true, est: 40, rowSize: 28, scrollUp: 500 }),
    };
  })()`);
  expect(result.shortAgent).toMatchObject({ atEnd: true, endDelta: 0, inside: true, active: 'row-1000' });
  expect(result.shortReal).toMatchObject({ atEnd: true, endDelta: 0, inside: true, active: 'row-1000' });
  expect(result.paddedBorder).toMatchObject({ atEnd: true, endDelta: -20, inside: true, active: 'row-1000' });
  expect(result.horizGap).toMatchObject({ atEnd: true, endDelta: -20, inside: true, active: 'row-1000' });
  expect(result.tallAgent).toMatchObject({ atEnd: true, endDelta: 0, inside: true, active: 'row-1000' });
  expect(result.midShort).toMatchObject({ inside: true, active: 'row-500' });
  expect(result.preventScroll).toMatchObject({ off: 0, inside: false, active: 'row-1000' });
  expect(result.scrollUpAfter).toMatchObject({ fromEnd: 500, endDelta: 500, atEnd: false, active: 'row-1000' });
}, 60_000);
