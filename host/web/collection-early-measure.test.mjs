// Regression tests for #2281: rows mounted above the port by early reports are measured before paint.
import { beforeAll, afterAll, test as bunTest, expect } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { cdpBrowser, chromium, DESKTOP_INPUT } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

const { unavailable } = chromium();
const test = need('chrome', unavailable, { test: bunTest });
let server, cdp, evaluate, call;
const suite = unavailable ? null : await cdpBrowser({ args: [DESKTOP_INPUT] });

beforeAll(async () => {
  if (unavailable) return;
  server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/names.js') return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    const file = path.startsWith('/web/') ? `..${path}` : existsSync(new URL(`../web-js${path}`, import.meta.url)) ? `../web-js${path}` : `.${path}`;
    return new Response(path.endsWith('.js') ? readFileSync(new URL(file, import.meta.url)) : '<!doctype html><body><main id="exact-root"></main>', {
      headers: { 'content-type': path.endsWith('.js') ? 'text/javascript' : 'text/html' },
    });
  }});
  ({ cdp } = suite);
  const { sessionId } = await suite.page();
  call = (method, params) => cdp.send(method, params, sessionId);
  evaluate = async expression => {
    const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  await call('Page.navigate', { url: `http://127.0.0.1:${server.port}` });
  await evaluate(`Promise.all([import('/rt.js'), import('/list.js'), import('/collection-glue.js')]).then(([rt, list, glue]) => { globalThis.rt = rt; globalThis.list = list; globalThis.glue = glue; })`);
}, 60_000);

afterAll(async () => {
  await suite?.close();
  server?.stop(true);
}, 60_000);

test('final early report uses limit 0 so newly mounted optional rows are measured before paint', async () => {
  const result = await evaluate(`(async () => {
    const root = document.createElement('div');
    root.innerHTML = '<div data-view="1" style="height:200px;width:300px;overflow:auto"><div data-view="2" style="height:280px"></div><div data-view="3" style="height:280px"></div><div data-view="4" style="height:280px"></div><div style="height:4000px"></div></div>';
    document.getElementById('exact-root').append(root);
    const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [+el.dataset.view, el]));
    const frames = [], limits = [];
    let clock = 1000, rev = 1, mounted = [{ view: 2, root: 2, index: 0, start: 0, size: 32, epoch: '1' }], nextView = 3;
    const snap = () => ({ view: 1, revision: String(rev), scrollSequence: '0', totalExtent: 4000, count: 100, pending: nextView <= 4, rows: mounted.map(r => ({ ...r })), correction: null });
    const controller = glue.collectionController({
      root, views, now: () => clock,
      requestFrame(fn) { frames.push(fn); return frames.length; },
      cancelFrame() {},
      report(_bytes, facts, fill) {
        limits.push({ limit: fill.limit, measured: facts.measurements.map(m => [m.view, m.size]) });
        if (fill.limit > 0 && nextView <= 4) {
          const v = nextView++;
          mounted.push({ view: v, root: v, index: mounted.length, start: mounted.length * 32, size: 32, epoch: '1' });
          rev++;
          controller.commit([snap()]);
        } else {
          // Record measured sizes, mount no optional rows on limit === 0.
          mounted = mounted.map(r => {
            const m = facts.measurements.find(x => x.view === r.view);
            return m ? { ...r, size: m.size } : r;
          });
          rev++;
          controller.commit([snap()]);
        }
        return true;
      },
    });
    controller.commit([snap()]);
    frames.splice(0).forEach(fn => fn());
    await new Promise(r => setTimeout(r, 0));
    const unmeasured = mounted.filter(r => r.size !== 280).map(r => r.view);
    controller.dispose(); root.remove();
    return { limits, unmeasured };
  })()`);
  expect(result.limits.length).toBe(3);
  expect(result.limits[0].limit).toBeGreaterThanOrEqual(1);
  expect(result.limits[1].limit).toBeGreaterThanOrEqual(1);
  expect(result.limits[2].limit).toBe(0);
  expect(result.unmeasured).toEqual([]);
});

test('scroll-start=end fling toward older mixed-height rows paints zero unmeasured rows above the port', async () => {
  const result = await evaluate(`(async () => {
    const prevAgent = rt.clock.agent;
    rt.clock.agent = false;
    const port = document.createElement('div');
    port.style.cssText = 'width:393px;height:600px;overflow:auto;display:flex;flex-direction:column';
    document.getElementById('exact-root').append(port);
    const heights = Array.from({ length: 300 }, (_, i) => [44, 120, 279, 68, 360, 92, 410, 56][i % 8]);
    const items = rt.sig(heights.map((h, i) => ({ id: 'r' + i, h })));
    const own = rt.scope(() => {
      list.vl(port, () => items(), item => item().id, (wrapper, item) => {
        const row = rt.h(wrapper, 'div', 0, { 'data-row': item().id }, item().id);
        row.style.height = item().h + 'px';
      }, { est: 32, pw: [], ph: [], atEnd: true });
    });
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();

    const unmeasuredAbove = [];
    const jumps = [];
    const postPaint = () => new Promise(resolve => {
      const ch = new MessageChannel();
      ch.port1.onmessage = () => resolve();
      ch.port2.postMessage(null);
    });
    const visibleTops = () => {
      const pr = port.getBoundingClientRect();
      const map = new Map();
      for (const m of port.$list.mounted) {
        const r = m.wrapper.getBoundingClientRect();
        if (r.bottom > pr.top && r.top < pr.bottom) map.set(m.key, r.top);
      }
      return map;
    };

    let prevTops = visibleTops();
    for (let fling = 0; fling < 4; fling++) {
      let v = 100;
      for (let step = 0; step < 18 && port.scrollTop > 0; step++) {
        await new Promise(resolve => requestAnimationFrame(resolve));
        const before = port.scrollTop;
        port.scrollTop = Math.max(0, before - v);
        const moved = before - port.scrollTop;
        v *= 0.95;
        await postPaint();
        // After rAF + early measurement microtasks complete before paint:
        // 1. Every mounted row at or above the port's bottom must already be measured.
        const c = port.$list;
        const limit = (c.geometry?.offset ?? port.scrollTop) + (c.geometry?.port_main ?? port.clientHeight);
        for (const m of c.mounted) {
          if (c.index.prefix(m.position) <= limit && !c.index.measured(m.key)) {
            unmeasuredAbove.push({ fling, step, key: m.key, pos: m.position });
          }
        }
        // 2. Visible rows should shift by ~moved px, never jumping by an unmeasured row height.
        const nowTops = visibleTops();
        const deltas = [];
        for (const [k, top] of nowTops) {
          if (prevTops.has(k)) deltas.push(Math.abs((top - prevTops.get(k)) - moved));
        }
        if (deltas.length >= 2) {
          deltas.sort((a, b) => a - b);
          const median = deltas[deltas.length >> 1];
          if (median > 2) jumps.push({ fling, step, median: Math.round(median) });
        }
        prevTops = nowTops;
      }
    }
    rt.end(own); port.remove(); rt.settled();
    rt.clock.agent = prevAgent;
    return { unmeasuredAbove, jumps };
  })()`);
  expect(result.unmeasuredAbove).toEqual([]);
  expect(result.jumps).toEqual([]);
});

test('a correction or jump clamped by newly mounted short rows keeps the unclamped target for the next report', async () => {
  const result = await evaluate(`(() => {
    const setup = (domHeight, totalExtent, pad = '0px') => {
      const root = document.createElement('div');
      root.innerHTML = '<div data-view="1" style="height:320px;width:300px;overflow:auto;padding:' + pad + ';box-sizing:border-box"><div data-view="2" style="height:28px"></div><div style="height:' + (domHeight - 28) + 'px"></div></div>';
      document.getElementById('exact-root').append(root);
      const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [+el.dataset.view, el]));
      const list = views.get(1), tail = list.lastElementChild, frames = [], seen = [];
      let onReport = null;
      const controller = glue.collectionController({
        root, views,
        requestFrame(fn) { frames.push(fn); return frames.length; },
        cancelFrame() {},
        report(_bytes, facts) {
          seen.push({ offset: facts.offset, sequence: String(facts.scroll_sequence), shown: list.scrollTop });
          return onReport?.(seen.at(-1));
        },
      });
      const snap = (rev, extra = {}) => ({
        view: 1, revision: String(rev), scrollSequence: '0', totalExtent, count: 1000,
        rows: [{ view: 2, root: 2, index: 999, start: totalExtent - 28, size: 28, epoch: '1' }],
        correction: null, ...extra,
      });
      const flush = () => frames.splice(0).forEach(fn => fn());
      const cleanup = () => { controller.dispose(); root.remove(); };
      return { controller, list, tail, seen, snap, flush, cleanup, setOnReport(fn) { onReport = fn; } };
    };

    // 1. Relative anchor correction clamped by newly mounted unmeasured short rows (-60 px).
    const rel = setup(39712, 39712);
    rel.controller.commit([rel.snap(1)]); rel.flush();
    rel.list.scrollTop = 39392; rel.list.dispatchEvent(new Event('scroll')); rel.flush();
    const seq1 = rel.seen.at(-1).sequence;
    rel.tail.style.height = (39460 - 28) + 'px';
    rel.controller.commit([rel.snap(2, {
      scrollSequence: seq1, totalExtent: 39520, pending: true,
      correction: { scrollSequence: seq1, offset: 39200, from: 39392 },
    })]);
    rel.flush();
    const relativeClamped = rel.seen.at(-1);
    rel.cleanup();

    // 2. Relative correction past max with zero DOM shortfall does not invent a clamp.
    const exact = setup(1000, 1000);
    exact.controller.commit([exact.snap(1)]); exact.flush();
    exact.list.scrollTop = 680; exact.list.dispatchEvent(new Event('scroll')); exact.flush();
    const seq2 = exact.seen.at(-1).sequence;
    exact.controller.commit([exact.snap(2, {
      scrollSequence: seq2, totalExtent: 1000, pending: true,
      correction: { scrollSequence: seq2, offset: 750, from: 680 },
    })]);
    exact.flush();
    const noShortfall = exact.seen.at(-1);
    exact.cleanup();

    // 3. Absolute correction (and scroll-start="end" extent overshoot) clamped by short rows caps at max + shortfall.
    const abs = setup(39460, 39520);
    abs.controller.commit([abs.snap(1, { totalExtent: 39520, pending: true, correction: { scrollSequence: '0', offset: 39520 } })]);
    abs.flush();
    const absoluteCapped = abs.seen.at(-1);
    abs.cleanup();

    // 4. Authored jump clamped when the reply mounts unmeasured short rows (-204 px).
    const jmp = setup(39724, 39724);
    jmp.controller.commit([jmp.snap(1)]); jmp.flush();
    jmp.setOnReport(() => {
      jmp.setOnReport(null);
      jmp.tail.style.height = (39520 - 28) + 'px';
      jmp.controller.commit([jmp.snap(2, { totalExtent: 39724, pending: true })]);
    });
    jmp.controller.jump(1, 99999);
    jmp.flush();
    const jumpClamped = jmp.seen.at(-1);
    jmp.cleanup();

    return { relativeClamped, noShortfall, absoluteCapped, jumpClamped };
  })()`);
  expect(result.relativeClamped).toEqual({ offset: 39200, sequence: '1', shown: 39140 });
  expect(result.noShortfall).toEqual({ offset: 680, sequence: '1', shown: 680 });
  expect(result.absoluteCapped).toEqual({ offset: 39200, sequence: '0', shown: 39140 });
  expect(result.jumpClamped).toEqual({ offset: 39404, sequence: '1', shown: 39200 });
});

test('mounting rows during grid scroll performs zero layout reads or forced recalcs inside commit (#3088)', async () => {
  const events = [];
  let traceDone;
  const ended = new Promise(resolve => { traceDone = resolve; });
  const listener = msg => {
    if (msg.method === 'Tracing.dataCollected' && msg.params?.value) events.push(...msg.params.value);
    else if (msg.method === 'Tracing.tracingComplete') traceDone();
  };
  cdp.listeners.push(listener);
  let tracing = false;
  try {
    await evaluate(`(async () => {
      const prevAgent = rt.clock.agent;
      rt.clock.agent = false;
      const port = document.createElement('div');
      port.id = 'grid-3088';
      port.style.cssText = 'width:1200px;height:800px;overflow:auto;display:flex;flex-direction:column';
      document.getElementById('exact-root').append(port);
      const rows = Array.from({ length: 100 }, (_, r) => ({ id: 'r' + r, r }));
      const items = rt.sig(rows);
      const own = rt.scope(() => {
        list.vl(port, () => items(), item => item().id, (wrapper, item) => {
          const row = rt.h(wrapper, 'div', 0, { style: 'display:flex;gap:12px;padding:6px' });
          for (let c = 0; c < 5; c++) {
            const card = rt.h(row, 'div', 0, { style: 'flex:1;height:174px' }, 'Card ' + (item().r * 5 + c));
            void card;
          }
        }, { est: 190, pw: [], ph: [] });
      });
      rt.settled(); await exact.lists.pending(); await exact.lists.settle();
      globalThis.__grid3088 = { port, own, prevAgent };
    })()`);

    await cdp.send('Tracing.start', {
      traceConfig: {
        includedCategories: ['devtools.timeline', 'disabled-by-default-devtools.timeline', 'disabled-by-default-devtools.timeline.stack'],
        recordMode: 'recordUntilFull',
      },
      transferMode: 'ReportEvents',
    });
    tracing = true;

    const result = await evaluate(`(async () => {
      const { port } = globalThis.__grid3088;
      const ctrl = exact.lists.internals.controller();
      const origCommit = ctrl.commit.bind(ctrl);
      let inCommit = 0, commitCalls = 0, commitStyleWrites = 0;
      const commitReads = { scrollTop: 0, scrollHeight: 0, clientHeight: 0, getBoundingClientRect: 0, getComputedStyle: 0 };
      const restore = [];
      for (const name of ['scrollTop', 'scrollHeight', 'clientHeight']) {
        const d = Object.getOwnPropertyDescriptor(Element.prototype, name);
        Object.defineProperty(Element.prototype, name, {
          ...d,
          get() { if (inCommit > 0) commitReads[name]++; return d.get.call(this); },
        });
        restore.push(() => Object.defineProperty(Element.prototype, name, d));
      }
      const origRect = Element.prototype.getBoundingClientRect;
      Element.prototype.getBoundingClientRect = function() { if (inCommit > 0) commitReads.getBoundingClientRect++; return origRect.call(this); };
      restore.push(() => { Element.prototype.getBoundingClientRect = origRect; });
      const origStyle = window.getComputedStyle;
      window.getComputedStyle = function(...args) { if (inCommit > 0) commitReads.getComputedStyle++; return origStyle.apply(this, args); };
      restore.push(() => { window.getComputedStyle = origStyle; });
      const mo = new MutationObserver(records => { commitStyleWrites += records.length; });
      mo.observe(port, { attributes: true, attributeFilter: ['style'] });
      ctrl.commit = (...args) => { commitCalls++; inCommit++; try { return origCommit(...args); } finally { inCommit--; } };
      try {
        for (let i = 0; i < 12; i++) {
          port.scrollTop += 326;
          port.dispatchEvent(new Event('scroll'));
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        }
        const c = port.$list;
        const unmeasured = c.mounted.filter(m => !c.index.measured(m.key)).length;
        return {
          commitCalls,
          commitReads,
          commitStyleWrites,
          scrollTop: Math.round(port.scrollTop),
          overflowAnchor: port.style.overflowAnchor,
          mountedCount: c.mounted.length,
          unmeasured,
        };
      } finally {
        ctrl.commit = origCommit;
        mo.disconnect();
        for (const fn of restore) fn();
      }
    })()`);

    await cdp.send('Tracing.end');
    tracing = false;
    await ended;

    const getStack = e => e.args?.beginData?.stackTrace || e.args?.data?.stackTrace || [];
    const commitRecalcs = events.filter(e =>
      (e.name === 'UpdateLayoutTree' || e.name === 'Layout') && e.ph === 'X'
      && getStack(e).some(f => f.functionName === 'commit'));

    expect(result.commitCalls).toBeGreaterThanOrEqual(12);
    expect(result.commitReads).toEqual({ scrollTop: 0, scrollHeight: 0, clientHeight: 0, getBoundingClientRect: 0, getComputedStyle: 0 });
    expect(result.commitStyleWrites).toBe(0);
    expect(result.scrollTop).toBe(12 * 326);
    expect(result.overflowAnchor).toBe('none');
    expect(result.mountedCount).toBeGreaterThan(0);
    expect(result.unmeasured).toBe(0);
    expect(commitRecalcs.length).toBe(0);
  } finally {
    if (tracing) await cdp.send('Tracing.end').catch(() => {});
    const i = cdp.listeners.indexOf(listener);
    if (i >= 0) cdp.listeners.splice(i, 1);
    await evaluate(`(() => {
      const g = globalThis.__grid3088;
      if (!g) return;
      rt.end(g.own); g.port.remove(); rt.settled();
      rt.clock.agent = g.prevAgent;
      delete globalThis.__grid3088;
    })()`).catch(() => {});
  }
});

test('deferring commit reads preserves pre-request scrolls, pre-paint port resizes, and underflow self-port budget caps', async () => {
  const result = await evaluate(`(async () => {
    const out = {};

    // 1. A DOM scroll before a new request starts (without a scroll event) is consumed before seeking begins,
    //    so flush() does not falsely cancel the new request with gesture=true.
    {
      const root = document.createElement('div');
      root.innerHTML = '<div data-view="1" style="height:180px;width:320px;overflow:auto"><div data-view="2" style="height:40px"></div><div style="height:4000px"></div></div>';
      document.getElementById('exact-root').append(root);
      const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [+el.dataset.view, el]));
      const port = views.get(1), frames = [], flags = [];
      const ctrl = glue.collectionController({
        root, views,
        requestFrame(fn) { frames.push(fn); return frames.length; }, cancelFrame() {},
        report(bytes) { flags.push(new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint32(92, true)); return true; },
      });
      const snap = (rev, extra = {}) => ({ view: 1, revision: String(rev), scrollSequence: '0', totalExtent: 4040, count: 100,
        rows: [{ view: 2, root: 2, index: 0, start: 0, size: 40, epoch: '1' }], correction: null, ...extra });
      ctrl.commit([snap(1)]); frames.splice(0).forEach(fn => fn());
      port.scrollTop = 200; // no scroll event yet
      ctrl.commit([snap(2, { request: 1, seeking: true })]);
      frames.splice(0).forEach(fn => fn());
      const last = flags.at(-1);
      out.preRequest = { scrolling: !!(last & 32), gesture: !!(last & 64) };
      ctrl.dispose(); root.remove();
    }

    // 2. After a correction-free commit on an overflowing self-port, external port growth triggers pre-paint flush.
    {
      const root = document.createElement('div');
      root.innerHTML = '<div data-view="1" style="height:180px;width:320px;overflow:auto"><div data-view="2" style="height:40px"></div><div style="height:4000px"></div></div>';
      document.getElementById('exact-root').append(root);
      const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [+el.dataset.view, el]));
      const port = views.get(1), frames = [], heights = [];
      const ctrl = glue.collectionController({
        root, views,
        requestFrame(fn) { frames.push(fn); return frames.length; }, cancelFrame() {},
        report(_bytes, facts) { heights.push(facts.port_main); return true; },
      });
      const snap = rev => ({ view: 1, revision: String(rev), scrollSequence: '0', totalExtent: 4040, count: 100,
        rows: [{ view: 2, root: 2, index: 0, start: 0, size: 40, epoch: '1' }], correction: null });
      ctrl.commit([snap(1)]); frames.splice(0).forEach(fn => fn());
      ctrl.commit([snap(2)]); // correction-free commit keeps port baseline
      const before = heights.length;
      port.style.height = '260px';
      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      out.prePaintResize = { reportedBeforeFrame: heights.length > before, height: heights.at(-1) };
      ctrl.dispose(); root.remove();
    }

    // 3. An underflowing self-port (height:auto; max-height:500px; overflow:auto) growing during report()
    //    cannot replenish its own budget past two dependent passes.
    {
      const root = document.createElement('div');
      root.innerHTML = '<div data-view="1" style="max-height:500px;width:320px;overflow:auto"><div data-view="2" style="height:40px"></div></div>';
      document.getElementById('exact-root').append(root);
      const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [+el.dataset.view, el]));
      const row = views.get(2), frames = [], reports = [];
      let rev = 1;
      const snap = r => ({ view: 1, revision: String(r), scrollSequence: '0', totalExtent: 40, count: 1,
        rows: [{ view: 2, root: 2, index: 0, start: 0, size: 40, epoch: '1' }], correction: null });
      const ctrl = glue.collectionController({
        root, views,
        requestFrame(fn) { frames.push(fn); return frames.length; }, cancelFrame() {},
        report(_bytes, facts) {
          reports.push(facts.measurements[0].size);
          row.style.height = (40 + rev * 10) + 'px';
          ctrl.commit([snap(++rev)]);
          return true;
        },
      });
      ctrl.commit([snap(1)]);
      for (let i = 0; i < 6; i++) {
        frames.splice(0).forEach(fn => fn());
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      }
      out.underflowCap = { count: reports.length, sizes: reports };
      ctrl.dispose(); root.remove();
    }

    return out;
  })()`);
  expect(result.preRequest).toEqual({ scrolling: true, gesture: false });
  expect(result.prePaintResize).toEqual({ reportedBeforeFrame: true, height: 260 });
  expect(result.underflowCap).toEqual({ count: 2, sizes: [40, 50] });
});
