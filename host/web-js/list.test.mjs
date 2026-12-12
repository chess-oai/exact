// App-owned virtual-list restoration through the browser runtime and real DOM geometry.
import { beforeAll, afterAll, test as bunTest, expect } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { cdpBrowser, chromium, DESKTOP_INPUT } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

const { unavailable } = chromium();
const test = need('chrome', unavailable, { test: bunTest });
let server, cdp, evaluate, call;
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
  const { sessionId } = await suite.page();
  call = (method, params) => cdp.send(method, params, sessionId);
  evaluate = async expression => {
    const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  await call('Page.navigate', { url: `http://127.0.0.1:${server.port}` });
  await evaluate(`Promise.all([import('/rt.js'), import('/list.js')]).then(([rt, list]) => { globalThis.rt = rt; globalThis.list = list; rt.clock.agent = true; })`);
}, 60_000); // hang bounds: Chrome's launch and exit are awaited as events, and take longer than 5 s under load
afterAll(async () => {
  await suite?.close();
  server?.stop(true);
}, 60_000);

test('a list replacing a focused route fills after its ancestor focusout commits', async () => {
  const result = await evaluate(`(async () => {
    const root = document.createElement('section');
    root.style.cssText = 'position:relative;width:400px;height:800px';
    document.getElementById('exact-root').append(root);
    const routes = rt.sig(['one']), focused = rt.sig(false), events = [];
    const rows = Array.from({length:200}, (_, i) => i);
    let port, link;
    const own = rt.scope(() => {
      for (const kind of ['focusin', 'focusout']) rt.on(root, kind, rt.act(event => {
        events.push({kind, event, attached:port.isConnected});
        rt.W(focused, kind === 'focusin');
      }), rt.onFocusWithin);
      rt.each(root, routes, route => route(), (parent, route) => {
        const page = rt.h(parent, 'div', 0, 0, 0);
        page.style.cssText = 'position:absolute;inset:0;display:flex;flex-direction:column';
        link = rt.h(page, 'a', 0, {id:'link-' + route(), href:'/' + route()}, 'Next');
        link.style.height = '20px';
        rt.on(link, 'press', rt.act(() => rt.W(routes, [route() === 'one' ? 'two' : 'one'])), rt.onPress);
        port = rt.h(page, 'div', 0, 0, 0);
        port.style.cssText = 'flex:1;min-height:0;overflow:auto';
        list.vl(port, () => rows, item => item(), (wrapper, item) => {
          const row = rt.h(wrapper, 'div', 0, 0, String(item()));
          row.style.height = '40px';
        }, {est:40, pw:[], ph:[]});
      }, 1);
    });
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();
    const windows = [];
    for (let i = 0; i < 2; i++) {
      link.focus(); link.click();
      await exact.lists.settle();
      windows.push({port:port.$list.geometry?.port_main ?? null,
        filled:port.$list.mounted.some(row => row.position === 19), focused:focused()});
    }
    rt.end(own); root.remove(); rt.settled();
    return {windows, events};
  })()`);
  expect(result.windows).toEqual(Array(2).fill({port:780, filled:true, focused:false}));
  expect(result.events).toEqual(['one', 'two'].flatMap(route => [
    {kind:'focusin', event:['link-' + route, null, false], attached:true},
    {kind:'focusout', event:['link-' + route, null, false], attached:true},
  ]));
}, 60_000);

test('adopted prefetched rows hold from their live mount, preserving insertion-triggered plays', async () => {
  const result = await evaluate(`(async () => {
    const style = document.head.appendChild(document.createElement('style'));
    style.textContent = '@keyframes adopted-draw {from {opacity:0.2} to {opacity:1}}';
    const port = document.createElement('div');
    port.style.cssText = 'width:200px;height:40px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const rows = Array.from({length:8}, (_, i) => i);
    port.innerHTML = rows.map(i => '<div role="listitem" data-listitemkey="n:'+i+'"><div style="height:20px;animation:adopted-draw 60s linear both"'+(i===4?' data-exact-animation-trigger="none"':'')+'></div></div>').join('');
    const original = [...port.children].map(w => w.firstElementChild);
    original.forEach(el => { el.getAnimations()[0].currentTime = 500; });
    const own = rt.scope(() => rt.adoptRow(port, () => list.vl(port, () => rows, i => i(), (wrapper, item) => {
      rt.h(wrapper, 'div', 0, item() === 4 ? {'data-exact-animation-trigger':'none'} : {}, 0);
    }, {est:20, pw:[200], ph:[40], animations:true})));
    const mounted = [0,3,4].map(i => ({same:port.$list.mounted.find(m => m.key === 'n:'+i)?.wrapper.firstElementChild === original[i],
      time:original[i].getAnimations()[0].currentTime, state:original[i].getAnimations()[0].playState}));
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();
    const held = original[3].getAnimations()[0].currentTime;
    rt.end(own); port.remove(); style.remove(); rt.settled();
    return {mounted, held};
  })()`);
  expect(result).toEqual({mounted:[
    {same:true,time:0,state:'paused'}, {same:true,time:0,state:'paused'}, {same:true,time:500,state:'running'},
  ],held:0});
}, 60_000);

test('paging keeps unchanged keyed row measurements and defers new overscan', async () => {
  const result = await evaluate(`(async () => {
    const el = document.createElement('div');
    el.style.cssText = 'height:320px;width:400px;overflow:auto';
    document.getElementById('exact-root').append(el);
    const rows = rt.sig(Array.from({length:100}, (_, i) => [i, 'message ' + i, 32]));
    let constructed = 0;
    const own = rt.scope(() => list.vl(el, rows, item => item()[0], (wrapper, item, index) => {
      constructed++;
      const row = document.createElement('div'); wrapper.append(row);
      rt.P(row, 'text', () => item()[1]);
      rt.S(row, 'height', 'px', () => item()[2] + (item()[0] === 55 ? index() : 0));
    }, {est:32, pw:[], ph:[320]}));
    rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    await new Promise(resolve => { el.addEventListener('scroll', resolve, {once:true}); el.scrollTop = 1600; });
    await exact.lists.settle();
    const c = el.$list;
    const before = new Map(c.mounted.map(m => [m.key, { epoch:m.epoch, element:m.wrapper }]));
    // A page shifts every item's array position, as the TypeScript converter's answers do
    rt.commit(() => rt.W(rows, [...Array.from({length:20}, (_, i) => [i - 20, 'older', 32]), ...rows().map(row => row.slice())]));
    const prepended = c.mounted.filter(m => before.has(m.key)).map(m => ({
      key:m.key,
      sameEpoch:m.epoch === before.get(m.key).epoch,
      sameElement:m.wrapper === before.get(m.key).element,
      measured:c.index.measured(m.key),
    }));
    await exact.lists.settle();
    const editedKey = c.mounted.find(m => m.position === c.index.rowAt(c.geometry.offset)).key;
    const epochs = new Map(c.mounted.map(m => [m.key, m.epoch]));
    rt.commit(() => rt.W(rows, rows().map(row => row[0] === Number(editedKey.slice(2)) ? [row[0], 'edited', 64] : row)));
    const edited = c.mounted.filter(m => m.epoch !== epochs.get(m.key)).map(m => m.key);
    await exact.lists.settle();
    await new Promise(resolve => { el.addEventListener('scroll', resolve, {once:true}); el.scrollTop = 0; });
    await exact.lists.settle();
    const unmounted = !c.mounted.some(m => m.key === 'n:55');
    const measuredBeforeMove = c.index.measured('n:55');
    rt.commit(() => rt.W(rows, [[-21, 'older still', 32], ...rows()]));
    const offscreenIndex = {unmounted, measuredBeforeMove, measuredAfterMove:c.index.measured('n:55')};
    await exact.lists.settle();
    const beforeReplace = constructed;
    rt.commit(() => rt.W(rows, rows().map(row => [row[0] + 1000, row[1], row[2]])));
    const immediate = {built:constructed - beforeReplace, pending:c.pending, visible:c.index.window(c.geometry.offset, c.geometry.port_main).visible};
    await exact.lists.settle();
    const settled = {built:constructed - beforeReplace, pending:c.pending};
    rt.end(own); el.remove(); rt.settled();
    return {prepended, edited, editedKey, offscreenIndex, immediate, settled};
  })()`);
  expect(result.prepended.length).toBeGreaterThan(0);
  expect(result.prepended.filter(row => row.key !== 'n:55').every(row => row.sameEpoch && row.sameElement && row.measured)).toBe(true);
  expect(result.prepended.find(row => row.key === 'n:55')).toMatchObject({sameEpoch:false, sameElement:true, measured:false});
  expect(result.edited).toEqual([result.editedKey]);
  expect(result.offscreenIndex).toEqual({unmounted:true, measuredBeforeMove:true, measuredAfterMove:false});
  expect(result.immediate.built).toBe(result.immediate.visible[1] - result.immediate.visible[0]);
  expect(result.immediate.pending).toBe(true);
  expect(result.settled.built).toBeGreaterThan(result.immediate.built);
  expect(result.settled.pending).toBe(false);
}, 60_000);

test('parent body inputs revive measured zero rows, including without a data change', async () => {
  const result = await evaluate(`(async () => {
    const el = document.createElement('div');
    el.style.cssText = 'height:320px;width:400px;overflow:auto';
    document.getElementById('exact-root').append(el);
    const rows = rt.sig(Array.from({length:100}, (_, i) => [i])), show = rt.sig(true);
    const own = rt.scope(() => list.vl(el, rows, item => item()[0], (wrapper, item) => {
      const row = document.createElement('div'); wrapper.append(row);
      rt.S(row, 'height', 'px', () => item()[0] === 0 && (!show() || rows().length === 100) ? 0 : 32);
    }, {est:32, pw:[], ph:[320], inputs:() => [rows(), show()]}));
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();
    const c = el.$list;
    const state = () => ({height:c.index.h[0], measured:c.index.measured('n:0'), mounted:c.mounted.some(m => m.key === 'n:0')});
    const initial = state();
    rt.commit(() => rt.W(rows, [...rows(), [100]])); await exact.lists.settle();
    const appended = state();
    rt.commit(() => rt.W(show, false)); await exact.lists.settle();
    const hidden = state();
    rt.commit(() => rt.W(show, true)); await exact.lists.settle();
    const shown = state();
    rt.end(own); el.remove(); rt.settled();
    return {initial, appended, hidden, shown};
  })()`);
  expect(result.initial).toEqual({height:0, measured:true, mounted:false});
  expect(result.appended).toEqual({height:32, measured:true, mounted:true});
  expect(result.hidden).toEqual(result.initial);
  expect(result.shown).toEqual(result.appended);
}, 60_000);

test('opaque body inputs remeasure on app commits without invalidating each measurement reply', async () => {
  const result = await evaluate(`(async () => {
    const el = document.createElement('div');
    el.style.cssText = 'height:320px;width:400px;overflow:auto';
    document.getElementById('exact-root').append(el);
    let height = 0;
    const own = rt.scope(() => list.vl(el, () => [0, 1], item => item(), (wrapper, item) => {
      const row = document.createElement('div'); wrapper.append(row);
      rt.S(row, 'height', 'px', () => item() === 0 ? height : 32);
    }, {est:32, pw:[], ph:[320], inputs:() => [], opaque:true}));
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();
    height = 32;
    rt.commit(() => {}); await exact.lists.settle();
    const c = el.$list, epoch = c.index.token('n:0');
    await exact.lists.settle();
    const result = {height:c.index.h[0], measured:c.index.measured('n:0'), stableEpoch:epoch === c.index.token('n:0')};
    rt.end(own); el.remove(); rt.settled();
    return result;
  })()`);
  expect(result).toEqual({height:32, measured:true, stableEpoch:true});
}, 60_000);

test('a scroll event saves a row and an explicit restore survives remount and new measurements', async () => {
  const result = await evaluate(`(async () => {
    const root = document.getElementById('exact-root');
    const mount = changed => {
      const el = document.createElement('div');
      el.id = 'feed'; el.style.cssText = 'height:600px;width:400px;overflow:auto';
      root.append(el);
      let heard;
      rt.onScroll(el, 'scroll', (x, y, e) => { heard = e; }, (kind, f) => el.addEventListener(kind, f));
      const own = rt.scope(() => list.vl(el, () => Array.from({length:1000}, (_, i) => i), i => i(), (w, i) => {
        const row = document.createElement('div'); row.textContent = String(i());
        row.style.height = (changed ? 80 + i() % 3 * 20 : 100) + 'px'; w.append(row);
      }, {est:100, pw:[], ph:[600]}));
      return {el, own, read:() => heard};
    };
    const first = mount(false);
    await exact.lists.pending(); await exact.lists.settle();
    await new Promise(resolve => { first.el.addEventListener('scroll', resolve, {once:true}); first.el.scrollTop = 1861; });
    await exact.lists.settle();
    first.el.dispatchEvent(new Event('scroll'));
    const saved = first.read();
    rt.end(first.own); first.el.remove(); rt.settled();
    const second = mount(true);
    rt.Hosts.scrollIntoView('feed', saved[6], null, null, null, null, saved[7]);
    await exact.lists.settle();
    const row = second.el.querySelector('[data-listitemkey="n:18"]');
    const within = row ? second.el.getBoundingClientRect().top - row.getBoundingClientRect().top : null;
    const status = exact.lists.intoView().at(-1)?.status;
    rt.end(second.own); second.el.remove(); rt.settled();
    return {key:saved[6], offset:saved[7], within, status};
  })()`);
  expect(result.key).toBe('18');
  expect(result.offset).toBe(61);
  expect(result.within).toBeCloseTo(61, 0);
  expect(result.status).toBe('done');
}, 60_000);

test('agent alignments are malformed with or without a view; authored refusals stay journaled', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div'); port.id = 'alignment-feed';
    port.style.cssText = 'height:200px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => [0], i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '50px'; w.append(row);
    }, {est:50, pw:[], ph:[200]}));
    await exact.lists.pending(); await exact.lists.settle();
    const errors = [];
    for (const view of [port.$list.view, null, undefined]) for (const [block, inline] of [['banana', 'nearest'], ['start', 'banana']]) {
      try { exact.lists.into(view, '0', block, inline); errors.push(null); }
      catch (e) { errors.push({message:e.message, malformed:e.malformed}); }
    }
    rt.Hosts.scrollIntoView('alignment-feed', 0, 'banana', 'nearest', 'instant', null, null);
    const authored = exact.lists.intoView().at(-1);
    exact.lists.into(-1, '0', 'start', 'nearest');
    const missing = exact.lists.intoView().at(-1);
    rt.end(own); port.remove(); rt.settled();
    return {errors, authored, missing};
  })()`);
  expect(result.errors).toEqual(Array.from({length:6}, () => ({ message:'no alignment banana: start, center, end or nearest', malformed:true })));
  expect(result.authored).toEqual({list:'alignment-feed', status:'refused: no alignment banana'});
  expect(result.missing).toEqual({list:'#-1', status:'refused: view -1 is not a mounted virtualized list'});
}, 60_000);

test('refused keys keep their original text in state', async () => {
  const keys = ['C:\\notes\\c.txt', 'first\nsecond', 'say "hi"', '\t\r\0\b\f\u001fé🦀', 'c.txt'];
  const result = await evaluate(`(() => {
    const port = document.createElement('div'); port.id = 'refused-files';
    port.style.cssText = 'height:100px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const files = rt.sig(['a.txt', 'b.txt']);
    const own = rt.scope(() => list.vl(port, files, item => item(), (wrapper, item) => {
      const row = document.createElement('div'); row.textContent = item();
      row.style.height = '20px'; wrapper.append(row);
    }, {est:20, pw:[], ph:[100]}));
    const out = [];
    try {
      for (const key of ${JSON.stringify(keys)}) for (const duplicate of [false, true]) {
        rt.commit(() => rt.W(files, duplicate ? [key, key] : ['a.txt', 'b.txt']));
        rt.Hosts.scrollIntoView('refused-files', key, null, null, null, null, null);
        out.push(exact.lists.intoView().at(-1));
      }
      return out;
    } finally {
      rt.end(own); port.remove(); rt.settled();
    }
  })()`);
  expect(result).toEqual(keys.flatMap(key => [
    {list:'refused-files', status:`refused: no row keyed s:${key} in the list`},
    {list:'refused-files', status:`refused: the list holds s:${key} more than once`},
  ]));
});

test('element jumps use Chrome scroll padding and margins and settle once', async () => {
  const result = await evaluate(`(async () => {
    const root = document.getElementById('exact-root');
    const port = document.createElement('div');
    port.style.cssText = 'width:200px;height:200px;overflow:auto;scroll-padding:24px 0 12px';
    port.innerHTML = '<div style="height:400px"></div><div id="scroll-target" style="height:50px;scroll-margin:8px 0 6px"></div><div style="height:550px"></div>';
    root.append(port);
    let ends = 0;
    rt.onScroll(port, 'scrollend', () => { ends++; }, (kind, f) => port.addEventListener(kind, f));
    const jump = async align => {
      const end = new Promise(resolve => port.addEventListener('scrollend', resolve, {once:true}));
      rt.Hosts.scrollIntoView('scroll-target', align, 'nearest', 'instant');
      await end; return port.scrollTop;
    };
    const nearest = await jump('nearest'), start = await jump('start');
    rt.Hosts.scrollIntoView('scroll-target', 'nearest', 'nearest', 'instant');
    const still = port.scrollTop;
    port.remove();
    return {nearest, start, still, ends};
  })()`);
  expect(result).toEqual({nearest:268, start:368, still:368, ends:2});
}, 60_000);

test.each([['24px', 2468], ['var(--inset)', 2472]])
('a keyed row jump includes scroll margin and %s scroll padding', async (padding, start) => {
  const result = await evaluate(`(async () => {
    const root = document.getElementById('exact-root');
    const port = document.createElement('div'); port.id = 'margin-feed';
    port.style.cssText = 'height:200px;width:200px;overflow:auto;scroll-padding:24px 0 12px';
    port.style.setProperty('--inset', 'max(10%, 8px)');
    port.style.scrollPaddingTop = ${JSON.stringify(padding)};
    root.append(port);
    const own = rt.scope(() => list.vl(port, () => Array.from({length:100}, (_, i) => i), i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i());
      row.style.cssText = 'height:50px;scroll-margin:8px 0 6px'; w.append(row);
    }, {est:50, pw:[], ph:[200]}));
    await exact.lists.pending(); await exact.lists.settle();
    rt.Hosts.scrollIntoView('margin-feed', 50, 'start', 'nearest', 'instant', null, null);
    await exact.lists.settle();
    const start = port.scrollTop;
    rt.Hosts.scrollIntoView('margin-feed', 50, 'end', 'nearest', 'instant', null, null);
    await exact.lists.settle();
    const end = port.scrollTop;
    rt.end(own); port.remove(); rt.settled();
    return {start, end};
  })()`);
  expect(result).toEqual({start, end:2368});
}, 60_000);

test('nested smooth element jumps align both ports at their destinations', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:200px;width:200px;overflow:auto';
    port.innerHTML = '<div style="height:300px"></div><div id="inner" style="height:200px;overflow:auto"><div style="height:400px"></div><div id="nested-target" style="height:50px"></div><div style="height:550px"></div></div><div style="height:700px"></div>';
    document.getElementById('exact-root').append(port);
    const inner = port.querySelector('#inner');
    const ends = [port, inner].map(p => new Promise(resolve => p.addEventListener('scrollend', resolve, {once:true})));
    rt.Hosts.scrollIntoView('nested-target', 'start', 'nearest', 'smooth');
    await Promise.all(ends);
    const result = [inner.scrollTop, port.scrollTop]; port.remove(); return result;
  })()`);
  expect(result).toEqual([400, 300]);
}, 60_000);

test('a visible instant replacement stops a smooth element jump', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:200px;width:200px;overflow:auto;position:relative';
    port.innerHTML = '<div id="visible-target" style="position:absolute;height:1px;width:100px"></div><div style="height:400px"></div><div id="far-target" style="height:50px"></div><div style="height:550px"></div>';
    document.getElementById('exact-root').append(port);
    let ends = 0; port.addEventListener('scrollend', () => ends++);
    const moved = new Promise(resolve => port.addEventListener('scroll', resolve, {once:true}));
    rt.Hosts.scrollIntoView('far-target', 'start', 'nearest', 'smooth'); await moved;
    const at = port.scrollTop;
    port.querySelector('#visible-target').style.top = (at + 50) + 'px';
    rt.Hosts.scrollIntoView('visible-target', 'nearest', 'nearest', 'instant');
    // Observe through a longer independent animation: a no-op replacement
    // cancels motion in Chrome without emitting scrollend.
    const probe = port.cloneNode(true); port.after(probe);
    const end = new Promise(resolve => probe.addEventListener('scrollend', resolve, {once:true}));
    probe.scrollTo({top:800, behavior:'smooth'}); await end; probe.remove();
    const result = {at, after:port.scrollTop, ends}; port.remove(); return result;
  })()`);
  expect(result.at).toBeGreaterThan(0);
  expect(result.at).toBeLessThan(400);
  expect(result.after).toBe(result.at);
  expect(result.ends).toBe(0);
}, 60_000);

test('bordered element scrollports resolve percentage padding inside the border', async () => {
  const result = await evaluate(`(() => {
    const port = document.createElement('div');
    port.style.cssText = 'height:200px;width:200px;overflow:auto;border-top:20px solid black;border-left:10px solid black;scroll-padding:25%';
    port.innerHTML = '<div style="height:400px;width:1000px"></div><div id="border-target" style="height:50px;width:50px;margin-left:400px"></div><div style="height:550px;width:1000px"></div>';
    document.getElementById('exact-root').append(port);
    const width = port.clientWidth, height = port.clientHeight;
    rt.Hosts.scrollIntoView('border-target', 'start', 'nearest', 'instant');
    const start = [port.scrollLeft, port.scrollTop];
    rt.Hosts.scrollIntoView('border-target', 'end', 'end', 'instant');
    const end = [port.scrollLeft, port.scrollTop]; port.remove(); return {start, end, width, height};
  })()`);
  // Percentage padding uses the scrollport, excluding borders and classic
  // scrollbars. Nearest aligns the target's right edge with the padded end.
  const {width, height} = result;
  const right = Math.round(450 - width * 0.75);
  expect(result.start).toEqual([right, Math.round(400 - height * 0.25)]);
  expect(result.end).toEqual([right, Math.round(450 - height * 0.75)]);
}, 60_000);

test('bordered snap and element alignment use the same scrollport on either axis', async () => {
  const rows = await evaluate(`(() => {
    const rows = [];
    for (const vertical of [false, true]) {
      const port = document.createElement('div'), axis = vertical ? 'y' : 'x', side = vertical ? 'top' : 'left';
      const last = vertical ? 'bottom' : 'right', size = vertical ? 'height' : 'width', offset = vertical ? 'scrollTop' : 'scrollLeft';
      port.style.cssText = 'position:relative;width:300px;height:300px;box-sizing:border-box;overflow:hidden;border:0 solid';
      port.style.setProperty('border-' + side + '-width', '8px');
      port.style.setProperty('border-' + last + '-width', '12px');
      const track = document.createElement('div');
      track.style[size] = '1200px'; port.append(track);
      for (const [i, align] of ['start', 'center', 'end'].entries()) {
        const marker = document.createElement('div');
        marker.style.cssText = 'position:absolute;width:80px;height:80px;scroll-snap-align:' + align;
        marker.style[side] = (88 + 300 * i) + 'px'; track.append(marker);
      }
      document.body.append(port);
      for (const trailing of ['10%', '6px']) {
        port.style.setProperty('scroll-padding-' + side, '10%');
        port.style.setProperty('scroll-padding-' + last, trailing);
        port.style.scrollSnapType = axis + ' mandatory';
        const snaps = [50, 300, 510].map(n => { port[offset] = n; return port[offset]; });
        port.style.scrollSnapType = 'none';
        const jumps = ['start', 'end'].map(align => {
          track.children[1].scrollIntoView({block:align, inline:align, behavior:'instant'});
          return port[offset];
        });
        rows.push([...snaps, ...jumps]);
      }
      port.remove();
    }
    return rows;
  })()`);
  const pure = [60, 288, 516, 360, 216], mixed = [60, 277, 494, 360, 194];
  expect(rows).toEqual([pure, mixed, pure, mixed]);
});

test('a horizontal wheel leaves a vertical Chrome jump running to one scrollend', async () => {
  const point = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'position:fixed;top:0;left:0;height:200px;width:200px;overflow-y:scroll;overflow-x:hidden';
    port.innerHTML = '<div style="height:400px"></div><div id="wheel-target" style="height:50px"></div><div style="height:550px"></div>';
    document.body.append(port);
    globalThis.wheelJump = {port, ends:0};
    port.addEventListener('scrollend', () => wheelJump.ends++);
    const moved = new Promise(resolve => port.addEventListener('scroll', resolve, {once:true}));
    rt.Hosts.scrollIntoView('wheel-target', 'start', 'nearest', 'smooth'); await moved;
    return {x:100, y:100};
  })()`);
  await call('Input.dispatchMouseEvent', {type:'mouseWheel', ...point, deltaX:40, deltaY:0});
  const result = await evaluate(`(async () => {
    const {port} = wheelJump;
    const probe = port.cloneNode(true); probe.style.left = '250px'; document.body.append(probe);
    const end = new Promise(resolve => probe.addEventListener('scrollend', resolve, {once:true}));
    probe.scrollTo({top:800, behavior:'smooth'}); await end;
    const result = {top:port.scrollTop, left:port.scrollLeft, ends:wheelJump.ends};
    port.remove(); probe.remove(); delete globalThis.wheelJump; return result;
  })()`);
  expect(result.top).toBeGreaterThan(0);
  expect(result.top).toBe(400);
  expect(result.left).toBe(0);
  expect(result.ends).toBe(1);
}, 60_000);

test('drop anchoring preserves visible rows and cancellation in the DOM', async () => {
  const {sessionId, targetId} = await suite.page();
  const call = (method, params) => cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const r = await call('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  await call('Page.navigate', {url: `http://127.0.0.1:${server.port}`});
  await evaluate(`Promise.all([import('/rt.js'), import('/list.js')]).then(([rt, list]) => { globalThis.rt = rt; globalThis.list = list; rt.clock.agent = true; })`);
  const result = await evaluate(`(async () => {
    const results = [];
    for (const [offset, item, y, cancel, grouped] of [[200,10,300,false,false], [207,10,300,false,false], [0,0,100,false,false], [500,25,600,false,false], [200,10,300,true,false], [200,10,300,false,true]]) {
      const port = document.createElement('div'); port.id = 'arrange';
      if (grouped) port.dataset.reordergroup = 'cards';
      port.style.cssText = 'height:100px;width:320px;overflow:auto';
      document.getElementById('exact-root').append(port);
      const rows = rt.sig(Array.from({length:30}, (_, i) => String(i)));
      rt.onDrop(port, (item, before) => {
        const next = rows().filter(k => k !== item);
        next.splice(before === null ? next.length : next.indexOf(before), 0, item);
        rt.W(rows, next);
      });
      const own = rt.scope(() => list.vl(port, rows, i => i(), (w, i) => {
        const row = document.createElement('div'); row.textContent = i();
        row.dataset.reorderfor = 'arrange'; row.dataset.view = rt.viewId(row); row.style.height = '20px'; w.append(row);
      }, {est:20, pw:[], ph:[100], follow:() => true}));
      rt.settled();
      await exact.lists.pending(); await exact.lists.settle();
      const { install } = await import('/reorder.js');
      const reorder = install(exact.lists, {}, rt.After);
      if (offset) await new Promise(resolve => { port.addEventListener('scroll', resolve, {once:true}); port.scrollTop = offset; });
      await exact.lists.settle();
      const row = port.querySelector('[data-listitemkey="s1:' + item + '"]').firstElementChild;
      row.dispatchEvent(new PointerEvent('pointerdown', {bubbles:true, pointerId:1}));
      await exact.lists.settle();
      const binding = reorder.binding(rt.viewId(row)), geometry = reorder.geometry(binding.list);
      const start = grouped ? reorder.beginGroup(binding, geometry, false) : reorder.begin(binding, geometry);
      if (!start) throw Error(JSON.stringify({binding, geometry, pin:port.$list.geometry.interaction_view, preview:port.$list.preview}));
      const token = start.token;
      const preview = reorder.preview(token, geometry, y);
      let dropped;
      rt.commit(() => {
        if (cancel) { reorder.cancel(token); port.$reorderdrop(action => action(String(item), '15')); dropped = false; }
        else dropped = grouped ? reorder.dropGroup(token, geometry, 0) : reorder.drop(token, geometry);
      });
      const corrected = port.$list.geometry.offset, moved = rows().indexOf(String(item));
      reorder.finish(token);
      row.dispatchEvent(new PointerEvent('pointerup', {bubbles:true, pointerId:1}));
      await exact.lists.settle();
      const successor = port.querySelector('[data-listitemkey="s1:' + (item + 1) + '"]');
      const top = successor.getBoundingClientRect().top - port.getBoundingClientRect().top;
      const scrollTop = port.scrollTop;
      rt.end(own); port.remove(); rt.settled();
      results.push({preview, dropped, moved, offset:corrected, top, scrollTop});
    }
    return results;
  })()`);
  await cdp.send('Target.closeTarget', {targetId});
  expect(result).toEqual([
    {preview:'accepted', dropped:true, moved:14, offset:180, top:20, scrollTop:180},
    {preview:'accepted', dropped:true, moved:14, offset:187, top:13, scrollTop:187},
    {preview:'accepted', dropped:true, moved:4, offset:0, top:0, scrollTop:0},
    {preview:'accepted', dropped:true, moved:29, offset:480, top:20, scrollTop:480},
    {preview:'accepted', dropped:false, moved:14, offset:280, top:-80, scrollTop:280},
    {preview:'accepted', dropped:true, moved:14, offset:180, top:20, scrollTop:180},
  ]);
}, 60_000);

test('relative corrections and drop eligibility survive later commits', async () => {
  const {sessionId, targetId} = await suite.page();
  const call = (method, params) => cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const r = await call('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  await call('Page.navigate', {url: `http://127.0.0.1:${server.port}`});
  const results = await evaluate(`(async () => {
    const rt = await import('/rt.js'), list = await import('/list.js'), {install} = await import('/reorder.js');
    rt.clock.agent = true;
    const results = [];
    for (const mode of ['trim', 'same-slot', 'same-slot-group', 'refuse', 'refuse-cancel', 'refuse-write', 'refuse-group', 'refuse-write-group', 'pending-cancel', 'pending', 'pending-group', 'landed-group']) {
      const port = document.createElement('div'); port.id = 'arrange';
      const grouped = mode.endsWith('-group');
      if (grouped) port.dataset.reordergroup = 'cards';
      port.style.cssText = 'height:100px;width:320px;overflow:auto';
      document.getElementById('exact-root').append(port);
      const rows = rt.sig(Array.from({length:30}, (_, i) => String(i)));
      const move = (item, before) => {
        const next = rows().filter(k => k !== item);
        next.splice(before === null ? next.length : next.indexOf(before), 0, item);
        rt.W(rows, next);
      };
      const invalid = rt.sig(0, 'n');
      rt.onDrop(port, (item, before) => {
        if (mode.startsWith('refuse-write')) { rt.W(invalid, 'wrong'); return; }
        if (mode.startsWith('refuse')) throw new rt.Refusal('refused drop');
        if (!mode.startsWith('pending')) move(item, before);
      });
      const own = rt.scope(() => list.vl(port, rows, i => i(), (w, i) => {
        const row = document.createElement('div'); row.textContent = i();
        row.dataset.reorderfor = 'arrange'; row.dataset.view = rt.viewId(row); row.style.height = '20px'; w.append(row);
      }, {est:20, pw:[], ph:[100]}));
      rt.settled(); await exact.lists.pending(); await exact.lists.settle();
      const reorder = install(exact.lists, {}, rt.After);
      await new Promise(resolve => { port.addEventListener('scroll', resolve, {once:true}); port.scrollTop = 200; });
      await exact.lists.settle();
      const c = port.$list;
      if (mode === 'trim') {
        const ix = new c.index.constructor(20); ix.replace(['s:a', 's:b', 's:c']); ix.leading = 20;
        const boundaries = [-21, -20, 0, 40, 41].map(offset => {
          const a = ix.anchorAt('s:a', offset);
          return [ix.restoreAnchor(a, 20), ix.keptRow(a, 20)];
        });
        results.push({mode:'boundaries', values:boundaries});
        port.scrollTop = 210; // Ten pixels of fling travel after the last geometry report.
        rt.commit(() => rt.W(rows, rows().slice(10)));
        const correction = {offset:c.geometry.offset, from:c.correction?.from};
        await exact.lists.settle();
        results.push({mode, ...correction, scroll:port.scrollTop});
      } else {
        const row = port.querySelector('[data-listitemkey="s1:10"]').firstElementChild;
        row.dispatchEvent(new PointerEvent('pointerdown', {bubbles:true, pointerId:1}));
        await exact.lists.settle();
        const binding = reorder.binding(rt.viewId(row)), geometry = reorder.geometry(binding.list);
        const {token} = grouped ? reorder.beginGroup(binding, geometry, false) : reorder.begin(binding, geometry);
        reorder.preview(token, geometry, mode.startsWith('same-slot') ? 200 : 300);
        const accepted = rt.commit(() => grouped ? reorder.dropGroup(token, geometry, 0) : reorder.drop(token, geometry));
        if (grouped && mode.startsWith('refuse')) results.push({mode:mode + '-hold', phase:reorder.session().phase, ending:reorder.session().ending});
        if (mode === 'refuse-cancel' || mode === 'pending-cancel') reorder.cancel(token);
        if (mode === 'landed-group') {
          results.push({mode, offset:c.geometry.offset, pending:!!c.dropAnchor()});
        } else {
          rt.commit(() => move('10', mode.startsWith('refuse') || mode === 'pending-cancel' ? '15' : '12'));
          const first = c.geometry.offset;
          let landed;
          if (mode === 'pending') {
            await exact.lists.settle();
            rt.commit(() => move('10', '15'));
            landed = c.geometry.offset;
          }
          results.push({mode, accepted, first, ...(landed === undefined ? {} : {landed})});
        }
        if (grouped) reorder.reconcileGroup();
        reorder.finish(token);
        row.dispatchEvent(new PointerEvent('pointerup', {bubbles:true, pointerId:1}));
      }
      rt.end(own); port.remove(); rt.settled();
    }
    return results;
  })()`);
  await cdp.send('Target.closeTarget', {targetId});
  expect(results).toEqual([
    {mode:'boundaries', values:[[-20,false], [-20,true], [0,true], [40,true], [40,false]]},
    {mode:'trim', offset:0, from:200, scroll:10},
    {mode:'same-slot', accepted:true, first:220},
    {mode:'same-slot-group', accepted:true, first:220},
    {mode:'refuse', accepted:false, first:280},
    {mode:'refuse-cancel', accepted:false, first:280},
    {mode:'refuse-write', accepted:false, first:280},
    {mode:'refuse-group-hold', phase:'settling', ending:null},
    {mode:'refuse-group', accepted:false, first:280},
    {mode:'refuse-write-group-hold', phase:'settling', ending:null},
    {mode:'refuse-write-group', accepted:false, first:280},
    {mode:'pending-cancel', accepted:true, first:280},
    {mode:'pending', accepted:true, first:220, landed:200},
    {mode:'pending-group', accepted:true, first:220},
    {mode:'landed-group', offset:180, pending:false},
  ]);
}, 60_000);

// Rows of 100.3 px: a keyed jump to row 18 asks for 1805.4, which the
// browser rounds to the device pixel at 1805. The 0.4 px of row 17 above
// the port's start is painted nowhere (edges snap to device pixels), so the
// first visible row is 18, as the reader sees it.
test('a jump reports the row it put at the start, not a sliver above it', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div'); port.id = 'sliver-feed';
    port.style.cssText = 'height:300px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    let heard;
    rt.onScroll(port, 'scroll', (x, y, e) => { heard = e; }, (kind, f) => port.addEventListener(kind, f));
    const own = rt.scope(() => list.vl(port, () => Array.from({length:100}, (_, i) => i), i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '100.3px'; w.append(row);
    }, {est:100.3, pw:[], ph:[300]}));
    await exact.lists.pending(); await exact.lists.settle();
    rt.Hosts.scrollIntoView('sliver-feed', 18, 'start', 'nearest', 'instant', null, null);
    await exact.lists.settle();
    port.dispatchEvent(new Event('scroll'));
    const top = port.scrollTop, row = port.querySelector('[data-listitemkey="n:18"]');
    const drawn = row.getBoundingClientRect().top - port.getBoundingClientRect().top;
    rt.end(own); port.remove(); rt.settled();
    return {top, drawn, key:heard[6], offset:heard[7]};
  })()`);
  expect(result.top).toBe(1805);
  expect(result.key).toBe('18');
  expect(result.offset).toBe(0);
}, 60_000);

// Rows 150 px tall under an estimate of 100: lists opened at their ends
// are first placed at the ends their estimates give; each one's rows are
// measured, and the port moved to their end, before the next frame, whose
// scroll events therefore hear the ends (collection-glue.js `commit`).
// Three open at once, as one budget a frame would not reach them all.
test('lists opened at their ends report only their ends while their rows measure', async () => {
  const result = await evaluate(`(async () => {
    const lists = Array.from({length:3}, () => {
      const port = document.createElement('div');
      port.style.cssText = 'height:300px;width:200px;overflow:auto';
      document.getElementById('exact-root').append(port);
      const heard = [];
      rt.onScroll(port, 'scroll', (x, y, e) => { heard.push(Math.round(e[3] - e[1] - e[5])); }, (kind, f) => port.addEventListener(kind, f));
      const own = rt.scope(() => list.vl(port, () => Array.from({length:100}, (_, i) => i), i => i(), (w, i) => {
        const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '150px'; w.append(row);
      }, {est:100, pw:[], ph:[300], atEnd:true}));
      return {port, heard, own};
    });
    rt.settled();
    for (let f = 0; f < 10; f++) await new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
    const out = lists.map(({port, heard}) => ({heard, gap: port.scrollHeight - port.scrollTop - port.clientHeight}));
    for (const {port, own} of lists) { rt.end(own); port.remove(); }
    rt.settled();
    return out;
  })()`);
  for (const {heard, gap} of result) {
    expect(gap).toBe(0);
    expect(heard.length).toBeGreaterThan(0);
    expect(heard).toEqual(heard.map(() => 0));
  }
}, 60_000);

test('measured virtual rows count construction and retirement without eager realization', async () => {
  const result = await evaluate(`(async () => {
    const perf = await import('/perf.js'), root = document.getElementById('exact-root');
    perf.install(root);
    const el = document.createElement('div'); el.dataset.site = '93';
    el.style.cssText = 'height:320px;width:400px;overflow:auto'; root.append(el);
    const own = rt.scope(() => list.vl(el, () => Array.from({length:3000}, (_, i) => i), i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '32px'; w.append(row);
    }, {est:32,pw:[],ph:[320]}));
    await exact.lists.pending(); await exact.lists.settle();
    const before = perf.reply(root, {}).sites.find(s => s.site === 93);
    exact.lists.into(el.$list.view, 500);
    await exact.lists.settle();
    const moved = perf.reply(root, {}).sites.find(s => s.site === 93);
    rt.end(own); el.remove(); rt.settled();
    const after = perf.reply(root, {}).sites.find(s => s.site === 93);
    return {before,moved,after};
  })()`);
  expect(result.before.rowConstructed).toBeGreaterThan(0);
  expect(result.before.rowConstructed).toBeLessThan(100);
  expect(result.moved.rowRetired).toBeGreaterThan(0);
  expect(result.after.rowRetired).toBe(result.after.rowConstructed);
}, 60_000);

// into_view.rs: a request the port already satisfies is done and moves nothing; where the host's animation leaves the
// port is unknown until a report says, and meanwhile a request waits and an update anchors nothing.
// In the page: a list of 200 rows of 32 px in a 320 px port, mounted and settled. `report(offset, fill)` hands it a
// host's report at `offset`, its mounted rows measured; `remove()` takes it down.
async function rowList() {
  const el = document.createElement('div');
  el.style.cssText = 'height:320px;width:400px;overflow:auto';
  document.getElementById('exact-root').append(el);
  const rows = rt.sig(Array.from({length:200}, (_, i) => i));
  const own = rt.scope(() => list.vl(el, rows, i => i(), (w, i) => {
    const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '32px'; w.append(row);
  }, {est:32, pw:[], ph:[320]}));
  rt.settled();
  await exact.lists.pending(); await exact.lists.settle();
  const c = [...exact.lists.internals.Lists.values()].find(c => c.el === el);
  const report = (offset, fill = {}) => {
    const f = { ...c.geometry, revision: c.revision, scroll_sequence: c.geometry.scroll_sequence + 1, offset,
      measurements: c.mounted.map(m => ({ view: m.view, epoch: m.epoch, size: 32 })) };
    const byView = c.prepare(f);
    if (byView) c.feedback(f, byView, { limit: null, ...fill });
  };
  return { c, rows, report, remove() { rt.end(own); el.remove(); rt.settled(); } };
}

test('a satisfied request moves nothing, and an unknown port holds requests and anchors until a report', async () => {
  const result = await evaluate(`(async () => {
    const { c, rows, report, remove } = await (${rowList})();
    const go = n => c.intoView(c.resolve(n)[0], 'start');
    const drop = n => { rt.commit(() => rt.W(rows, rows().filter(i => i !== n))); rt.settled(); };
    const out = {};
    // UIKit's deceleration reports travel and no scroll under way. Row 10 starts at 320.
    for (let n = 0; n < 3; n++) report(320, { velocity: 2000 });
    go(10);
    out.satisfied = [c.status[1], c.correction, c.target];
    // Made while the host animates, alongside the reader's scroll: it waits, and an update anchors nothing.
    report(1000, { animating: true, scrolling: true });
    go(5); drop(0);
    out.unknown = [c.requestWaits(), c.correction];
    report(450, { scrolling: true });
    drop(1);
    out.known = c.correction?.from != null;
    report(450);
    out.landed = c.correction?.offset;
    report(96); report(96);
    out.done = c.status[1];
    // One that ends unconverged while the host animates leaves the port unknown too.
    go(150);
    for (let n = 0; n < 8; n++) report(500, { animating: true });
    out.unconverged = c.status[1];
    drop(2);
    out.after = c.correction;
    remove();
    return out;
  })()`);
  expect(result).toEqual({ satisfied: ['done', null, null], unknown: [true, null], known: true, landed: 96, done: 'done',
    unconverged: 'unconverged', after: null });
}, 60_000);

// LLP 1070.000 §6.2: a smooth request's corrections are smooth, the one that admits it and the one where its wait
// ends; the glue runs them as the browser's smooth scroll. An "auto" request's are not.
test('a smooth request\'s corrections are smooth, from its admission and where its wait ends', async () => {
  const result = await evaluate(`(async () => {
    const { c, report, remove } = await (${rowList})();
    c.el.id = 'smooth-rows';
    const go = behavior => rt.Hosts.scrollIntoView('smooth-rows', 150, 'start', null, behavior, null, null);
    report(0); go('auto');
    const auto = c.correction != null && c.correction.smooth !== true;
    report(0); go('smooth');
    const admitted = c.correction?.smooth === true;
    report(0, { scrolling: true }); go('smooth');
    const waits = c.requestWaits();
    report(0);
    const landed = c.correction?.smooth === true;
    remove();
    return { auto, admitted, waits, landed };
  })()`);
  expect(result).toEqual({ auto: true, admitted: true, waits: true, landed: true });
}, 60_000);

// into_view.rs `begin_into_view`: a request made while the host animates is not judged at the animation's destination,
// which is all its reports give; the next report says where the port is.
test('a request made during the host\'s animation is not judged at its destination', async () => {
  const result = await evaluate(`(async () => {
    const { c, report, remove } = await (${rowList})();
    // Row 10 starts at 320
    for (let n = 0; n < 2; n++) report(320, { animating: true });
    c.intoView(c.resolve(10)[0], 'start');
    // It waits, and the unknown port asks for the report that ends the wait (into_view.rs \`asks_report\`)
    const waits = c.requestWaits(), asks = c.snapshot().pending && !c.pending;
    report(200);
    const admitted = c.correction?.offset;
    remove();
    return { waits, asks, admitted };
  })()`);
  expect(result).toEqual({ waits: true, asks: true, admitted: 320 });
}, 60_000);

// LLP 1070.000 §2.4: waiting uses none of a request's six corrections; the move that lands it where its wait ends is
// uncounted, as the one that admits a request made at rest is.
test('a request that waited has its six corrections after it lands', async () => {
  const result = await evaluate(`(async () => {
    const { c, report, remove } = await (${rowList})();
    report(0, { scrolling: true });
    c.intoView(c.resolve(150)[0], 'start');
    report(0);
    // The port never moves: each report corrects again
    for (let n = 0; n < 6; n++) report(0);
    const sixth = c.status[1];
    report(0);
    const seventh = c.status[1];
    remove();
    return { sixth, seventh };
  })()`);
  expect(result).toEqual({ sixth: 'pending', seventh: 'unconverged' });
}, 60_000);

// LLP 1070.000 §2.6: the port satisfies a request only with no mounted row unmeasured between its start and the target,
// whose real size could still move the target.
test('a mounted row left unmeasured before the target keeps a request from being already satisfied', async () => {
  const result = await evaluate(`(async () => {
    const { c, report, remove } = await (${rowList})();
    report(0); report(0);
    c.index.invalidateRow(c.index.order[3]);
    c.intoView(c.resolve(5)[0], 'nearest');
    const status = c.status[1];
    remove();
    return { status };
  })()`);
  expect(result).toEqual({ status: 'pending' });
}, 60_000);

// into_view.rs `settle_target` and `follow_into_view`: a request whose wait ends is judged as one made at rest, done
// where the port satisfies it, otherwise admitted, which counts as its move; once it has moved the port, the
// reader's scroll ends it, though the host reports no travel then.
test('a request whose wait ends is judged as at rest, and the reader\'s scroll after its move ends it', async () => {
  const result = await evaluate(`(async () => {
    const { c, report, remove } = await (${rowList})();
    const near = n => c.intoView(c.resolve(n)[0], 'nearest');
    const out = {};
    // Row 20 is 640 to 672, shown whole by a port start in [352, 640]: not at the first report, then where the
    // reader's scroll ends
    report(0, { scrolling: true });
    near(20);
    report(100, { scrolling: true });
    out.waits = c.requestWaits();
    report(400, { scrolling: true }); report(400);
    out.satisfied = [c.status[1], c.correction];
    // Row 150 is 4800 to 4832: the scroll ends at 4600 in one report, before the row is mounted, so the request is
    // admitted there; the reader's scroll after it ends it
    report(400, { scrolling: true });
    near(150);
    report(500, { scrolling: true });
    report(4600);
    out.admitted = c.status[1];
    report(4700, { scrolling: true });
    out.scrolled = [c.status[1], c.correction?.from == null ? c.correction : null];
    // At rest a request is admitted at once and is done on its second aligned report, not its first; the reader's
    // scroll the next report says is under way ends one
    report(4700);
    c.intoView(c.resolve(10)[0], 'start');
    report(320); out.first = c.status[1];
    report(320); out.second = c.status[1];
    c.intoView(c.resolve(20)[0], 'start');
    report(640, { scrolling: true });
    out.atRest = c.status[1];
    remove();
    return out;
  })()`);
  expect(result).toEqual({ waits: true, satisfied: ['done', null], admitted: 'pending', scrolled: ['cancelled', null],
    first: 'pending', second: 'done', atRest: 'cancelled' });
}, 60_000);

// into_view.rs's gesture: a report that says the reader began a gesture (the glue's bit 6) ends the request where the
// reader is, whether it waits or has been admitted, and whether or not the port moved: it plans no move.
test('a gesture a report carries cancels the request, waiting or admitted, and moves nothing', async () => {
  const result = await evaluate(`(async () => {
    const out = {};
    const run = async (name, steps) => {
      const { c, report, remove } = await (${rowList})();
      // Row 150 is 4800 to 4832; the request is made during the reader's scroll and waits
      report(0, { scrolling: true });
      c.intoView(c.resolve(150)[0], 'nearest');
      report(500, { scrolling: true });
      out[name] = steps(report, () => [c.status[1], c.correction?.from == null ? c.correction : null]);
      remove();
    };
    // The scroll ends at 4600 in one report, before row 150 is mounted, so the request is admitted there, not done
    await run('admitted', (report, state) => { report(4600); const admitted = state()[0]; report(4600, { gesture: true }); return [admitted, ...state()]; });
    // A gesture while the request waits, the port moving on, or where the last report left it
    await run('waiting', (report, state) => { report(600, { scrolling: true, gesture: true }); return state(); });
    await run('still', (report, state) => { report(500, { scrolling: true }); report(500, { scrolling: true, gesture: true }); return state(); });
    // A gesture in the report where the wait ends
    await run('atEnd', (report, state) => { report(4600, { gesture: true }); return state(); });
    return out;
  })()`);
  expect(result).toEqual({ admitted: ['pending', 'cancelled', null], waiting: ['cancelled', null], still: ['cancelled', null],
    atEnd: ['cancelled', null] });
}, 60_000);

// @ref LLP 1010 §6.11 — `keep-mounted` keeps its rows mounted wherever the window is, as the runner's keep.rs.
test('keep-mounted keeps the first, last and playing rows mounted as the window moves', async () => {
  const result = await evaluate(`(async () => {
    const el = document.createElement('div');
    el.style.cssText = 'height:320px;width:400px;overflow:auto';
    document.getElementById('exact-root').append(el);
    const rows = rt.sig(Array.from({length:200}, (_, i) => i)), playing = rt.sig(100);
    const own = rt.scope(() => list.vl(el, rows, i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '32px'; w.append(row);
    }, {est:32, pw:[], ph:[320], keep: () => [0, rows().length - 1, playing(), null]}));
    rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    const c = [...exact.lists.internals.Lists.values()].find(c => c.el === el);
    const mounted = () => c.mounted.map(m => m.position).filter(p => p < 20 || p > 60).join(' ');
    const out = [mounted()];
    await new Promise(resolve => { el.addEventListener('scroll', resolve, {once:true}); el.scrollTop = 6080; });
    await exact.lists.settle();
    out.push(mounted());
    rt.commit(() => rt.W(playing, 150));
    rt.settled();
    out.push(mounted());
    // The kept last key and the data change in one commit: one pass, one revision.
    const before = c.revision;
    rt.commit(() => rt.W(rows, [...rows(), ...Array.from({length:20}, (_, i) => 200 + i)]));
    rt.settled();
    out.push(c.mounted.some(m => m.position === 219), c.mounted.some(m => m.position === 199) === c.mounted.some(m => m.position === 198), c.revision - before);
    rt.end(own); el.remove(); rt.settled();
    return out;
  })()`);
  const [start, end, played, ...grown] = result;
  // At the start, the window's first rows, the playing row and the last row.
  expect(start.split(' ').map(Number)).toEqual(expect.arrayContaining([0, 100, 199]));
  // At the end: the first row and the playing one are still there; the window's rows near the start went.
  expect(end.split(' ').map(Number)).toEqual(expect.arrayContaining([0, 100]));
  expect(end.split(' ').map(Number)).not.toContain(10);
  // A new playing row mounts and the old one goes.
  expect(played.split(' ').map(Number)).toEqual(expect.arrayContaining([0, 150]));
  expect(played.split(' ').map(Number)).not.toContain(100);
  // The new last row is kept; 199 is now an ordinary row of the window.
  expect(grown).toEqual([true, true, 1]);
}, 60_000);

// @ref LLP 1010 §6.11 — a kept row before a jump's target does not hold the jump open (into_view.rs `settle_target`).
test('a jump past a kept row settles', async () => {
  const result = await evaluate(`(async () => {
    const out = [];
    for (const keep of [undefined, () => [0]]) {
      const el = document.createElement('div'); el.id = 'kept-jump';
      el.style.cssText = 'height:320px;width:400px;overflow:auto';
      document.getElementById('exact-root').append(el);
      const own = rt.scope(() => list.vl(el, () => Array.from({length:200}, (_, i) => i), i => i(), (w, i) => {
        const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '32px'; w.append(row);
      }, {est:32, pw:[], ph:[320], keep}));
      rt.settled();
      await exact.lists.pending(); await exact.lists.settle();
      rt.Hosts.scrollIntoView('kept-jump', 150, 'start', 'nearest', 'instant', null, null);
      for (let f = 0; f < 4; f++) { await exact.lists.settle(); await new Promise(r => requestAnimationFrame(() => setTimeout(r, 0))); }
      const c = [...exact.lists.internals.Lists.values()].find(c => c.el === el);
      out.push([exact.lists.intoView().find(e => e.list === c.view)?.status, el.scrollTop]);
      rt.end(own); el.remove(); rt.settled();
    }
    return out;
  })()`);
  expect(result).toEqual([['done', 4800], ['done', 4800]]);
}, 60_000);


test('vertical rubber-band travel does not trigger collection scroll corrections', async () => {
  const result = await evaluate(`(async () => {
    const results = [];
    for (const nested of [false, true]) {
      const port = document.createElement('div');
      port.style.cssText = 'height:100px;width:200px;overflow:auto';
      document.getElementById('exact-root').append(port);
      const el = nested ? document.createElement('div') : port;
      if (nested) {
        const before = document.createElement('div'); before.style.height = '50px'; port.append(before, el);
      }
      const own = rt.scope(() => list.vl(el, () => Array.from({length:40}, (_, i) => i), i => i(), (wrapper, item) => {
        const row = document.createElement('div'); row.textContent = String(item()); row.style.height = '20px'; wrapper.append(row);
      }, {est:20, pw:[], ph:[100]}));
      rt.settled();
      await exact.lists.pending(); await exact.lists.settle();
      const maximum = port.scrollHeight - port.clientHeight;
      const native = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
      const scrollTo = port.scrollTo.bind(port), writes = [], offsets = [];
      const rect = el.getBoundingClientRect.bind(el);
      let bounced;
      port.scrollTo = options => {
        writes.push(options.top); bounced = Math.max(0, Math.min(options.top, maximum)); scrollTo(options);
      };
      for (const edge of [0, maximum]) {
        native.set.call(port, edge);
        await exact.lists.settle();
        bounced = edge;
        Object.defineProperty(port, 'scrollTop', { configurable:true, get:() => bounced, set:value => {
          writes.push(value); bounced = Math.max(0, Math.min(value, maximum)); native.set.call(port, bounced);
        }});
        if (nested) el.getBoundingClientRect = () => {
          const r = rect(), bounce = bounced - Math.max(0, Math.min(bounced, maximum));
          return new DOMRect(r.x, r.y - bounce, r.width, r.height);
        };
        // Model Safari's out-of-range reads during a pull and its return to the edge
        for (const distance of [10, 30, 60, 40, 20, 5, 0]) {
          bounced = edge + (edge === 0 ? -distance : distance);
          port.dispatchEvent(new Event('scroll'));
          await exact.lists.settle();
          offsets.push(el.$list.geometry.offset);
        }
        delete port.scrollTop;
        if (nested) delete el.getBoundingClientRect;
      }
      rt.end(own); port.remove(); rt.settled();
      results.push({maximum, writes, offsets});
    }
    return results;
  })()`);
  expect(result.map(arm => arm.maximum)).toEqual([700, 750]);
  for (const arm of result) {
    expect(arm.writes).toEqual([]);
    expect(arm.offsets).toEqual([...Array(7).fill(0), ...Array(7).fill(700)]);
  }
}, 60000);

// @ref runner/src/instance/collection/index_tests.rs `an_anchor_past_the_end_keeps_its_overshoot`
// (7b0352262f), case by case on the JS target's size index, with one more case for each other branch that commit added.
test('an anchor past the end keeps its overshoot, as the runner\'s does', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:100px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => [0, 1], i => i(), (w, i) => { const row = document.createElement('div'); row.style.height = '20px'; w.append(row); }, {est:20, pw:[], ph:[100]}));
    rt.settled();
    const C = port.$list.index.constructor;
    rt.end(own); port.remove(); rt.settled();
    // index_tests.rs \`index\`: rows k0… measured at these heights.
    const index = hs => { const ix = new C(100); ix.replace(hs.map((_, i) => 'k' + i)); hs.forEach((h, i) => ix.setMeasured('k' + i, ix.token('k' + i), h)); return ix; };
    const out = {};
    const ix = index([100, 100, 100, 100]), viewport = 150, max = ix.maxOffset(viewport), pulled = max + 19;
    const anchor = ix.anchor(pulled, viewport, false);
    out.pulled = [ix.restoreAnchor(anchor, viewport), pulled, ix.keptRow(anchor, viewport)];
    ix.setMeasured('k0', ix.token('k0'), 110);
    out.grown = [ix.restoreAnchor(anchor, viewport), pulled + 10];
    // An end it follows keeps it too, past the end the rows now have.
    const following = ix.anchor(pulled + 10, viewport, true);
    out.following = [following.follows, ix.restoreAnchor(following, viewport), pulled + 10];
    ix.setMeasured('k3', ix.token('k3'), 125);
    out.followingGrown = [ix.restoreAnchor(following, viewport), pulled + 35];
    // With no row to anchor: a short list, a padded one, a port in the padding after the rows.
    const short = index([100]), padded = index([100, 100, 100, 100, 100]), after = index([100, 100]);
    padded.leading = 92; padded.trailing = 83; after.trailing = 300;
    out.rowless = [[short, viewport, 19], [padded, 600, 0], [padded, 600, 19], [after, 100, 450], [after, 100, 300]].map(([l, p, at]) => [l.restoreAnchor(l.anchor(at, p, false), p), at]);
    const shortAnchor = short.anchor(19, viewport, false);
    short.setMeasured('k0', short.token('k0'), 400);
    out.shortGrown = [short.restoreAnchor(shortAnchor, viewport), 19];
    // anchor_at: a key's anchor carries no overshoot.
    const keyed = index([100, 100, 100, 100]), at = keyed.anchorAt('k1', 5);
    out.anchorAt = [at.beyond, at.raw, keyed.restoreAnchor(at, viewport), 105];
    // A row anchor whose rows are all gone restores to the start, past the end or not.
    const gone = index([100, 100, 100, 100]), past = gone.anchor(gone.maxOffset(viewport) + 19, viewport, false);
    gone.replace(['n0', 'n1']);
    out.gone = [gone.restoreAnchor(past, viewport), 0];
    return out;
  })()`);
  expect(result.pulled).toEqual([result.pulled[1], result.pulled[1], true]);
  expect(result.grown[0]).toBe(result.grown[1]);
  expect(result.following).toEqual([true, result.following[2], result.following[2]]);
  expect(result.followingGrown[0]).toBe(result.followingGrown[1]);
  for (const [restored, at] of result.rowless) expect({ at, restored }).toEqual({ at, restored: at });
  expect(result.shortGrown[0]).toBe(19);
  expect(result.anchorAt).toEqual([0, 0, 105, 105]);
  expect(result.gone[0]).toBe(0);
}, 60_000);

// @ref runner/src/instance/collection/index_report_tests.rs: a row the report measures for the first time yields the
// place to the next row the port shows, its top at the port's top included; one the report does not list keeps it, as
// does a listed row with no other to yield to; at a new estimate a row it keeps, or one with a measured or recalled
// size, keeps its size and mark, and any other takes the estimate (`a_row_is_estimated_until_a_layout_measures_it`).
test('a report anchors past a row it measures for the first time, as the runner\'s does', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:100px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => [0, 1], i => i(), (w, i) => { const row = document.createElement('div'); row.style.height = '20px'; w.append(row); }, {est:20, pw:[], ph:[100]}));
    rt.settled();
    const C = port.$list.index.constructor;
    rt.end(own); port.remove(); rt.settled();
    const keys = ['k0', 'k1', 'k2', 'k3', 'k4'];
    const index = () => { const ix = new C(10); ix.replace(keys); keys.forEach(k => ix.setMeasured(k, ix.token(k), 20)); ix.replace(['new', ...keys]); return ix; };
    const restored = (offset, first) => {
      const ix = index(), a = ix.anchorReported(offset, 30, false, first);
      ix.setMeasured('new', ix.token('new'), 30);
      return ix.restoreAnchor(a, 30);
    };
    // Every row the port shows listed: the first anchor, not the offset
    const fresh = new C(10); fresh.replace(keys);
    const all = fresh.anchorReported(5, 30, false, keys);
    keys.forEach(k => fresh.setMeasured(k, fresh.token(k), 40));
    const marked = index(); marked.resize(12, 0, new Set([1]));
    // Past a first-measured row behind a 100 px lead (100 + 32.1 - 100 finds it once more), and past a hidden row
    const lead = new C(32.1); lead.replace(keys); lead.fixed = [100, 0];
    const leadRow = lead.anchorReported(116, 100, false, ['k0']).row; lead.setMeasured('k1', lead.token('k1'), 0);
    // A card that is only its gap holds no place: k1 at no width, k0 and k2 first measured, k3 holds it
    const cards = new C(30, 10); cards.replace(keys); cards.setMeasured('k1', cards.token('k1'), 10); ['k3', 'k4'].forEach(k => cards.setMeasured(k, cards.token(k), 30));
    // A first-measured row whose top is exactly the port's yields the place too: k1 stays 10 px below the top
    const at = new C(10); at.replace(keys); keys.forEach(k => at.setMeasured(k, at.token(k), 20)); at.replace(['k0', 'new', ...keys.slice(1)]);
    const atTop = at.anchorReported(20, 30, false, ['new']); at.setMeasured('new', at.token('new'), 30);
    return { above: restored(5, ['new']), unlisted: restored(5, []), pixel: restored(0.33, ['new']), all: [all.row, fresh.restoreAnchor(all, 30)], guess: marked.guess, sizes: marked.h, lead: [leadRow, lead.anchorReported(116, 100, false, ['k0', 'k2']).row], atTop: at.restoreAnchor(atTop, 30), cards: cards.anchorReported(10, 100, false, ['k0', 'k2']).row };
  })()`);
  expect(result).toEqual({ above: 25, unlisted: 5, pixel: 20.33, all: [0, 5], guess: [true, false, false, false, false, false], sizes: [12, 20, 20, 20, 20, 20], lead: [1, 3], atTop: 40, cards: 3 });
}, 60_000);

// @ref mod.rs `first_measured` and runner/tests/it/end_anchor.rs `a_row_measured_again_taller_keeps_its_readers_place` and
// `a_page_row_measured_at_the_estimate_yields_the_place_too`:
// through the list's own report, a row measured for the first time with the port's top inside it yields the place to
// the measured row after it, and a row measured before keeps it as it grows.
test('a list\'s report yields the place only past a row it measures for the first time', async () => {
  const result = await evaluate(`(() => {
    const run = (first, grown) => {
      const port = document.createElement('div'); document.querySelector('main').append(port);
      const own = rt.scope(() => list.vl(port, () => [0, 1, 2, 3, 4, 5, 6, 7], i => i(), () => {}, {est:20, pw:[300], ph:[50]}));
      const c = port.$list;
      const report = (offset, sizes) => {
        const byView = new Map(c.mounted.map((m, i) => [m.view, i]));
        const measurements = c.mounted.flatMap(m => sizes[m.position] === undefined ? [] : [{view: m.view, size: sizes[m.position]}]);
        c.feedback({offset, port_main:50, port_cross:300, cross:300, padding:[0,0], measurements}, byView, {});
      };
      // The first report finds the width and keeps no measurement (mod.rs changed_width)
      report(0, first);
      report(0, first);
      report(30, grown);
      const offset = c.correction?.offset ?? 30;
      rt.end(own); port.remove();
      return offset;
    };
    return {
      // The port's top 10 into row 1, at the estimate, which measures 40: row 2, 10 below the top, stays there
      estimated: run({2: 20, 3: 20, 4: 20}, {1: 40}),
      // Row 1 measured at 20 before, now 40: it keeps the place
      measured: run({0: 20, 1: 20, 2: 20, 3: 20, 4: 20}, {1: 40}),
      // Row 1 measured for the first time at the estimate, row 2 at 40: row 3, the first measured before, holds it
      atEstimate: run({3: 20, 4: 20}, {1: 20, 2: 40}),
    };
  })()`);
  expect(result).toEqual({ estimated: 50, measured: 30, atEstimate: 50 });
}, 60_000);

// @ref runner/src/instance/collection/start.rs `anchor_offset`: an opening list's anchor is taken at its
// end in its port, `max_offset(port)`, so it carries no overshoot (once it has opened it no longer follows its end).
test('a list opened at its end anchors at its end with no overshoot', async () => {
  const result = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:300px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => Array.from({length:40}, (_, i) => i), i => i(), (w, i) => {
      const row = document.createElement('div'); row.style.height = '50px'; w.append(row);
    }, {est:50, pw:[], ph:[300], atEnd:true}));
    rt.settled(); await exact.lists.pending(); await exact.lists.settle();
    const c = port.$list, gap = port.scrollHeight - port.scrollTop - port.clientHeight;
    // Its anchor while it opens (start.rs): the opening phase, as the collection is in it before its rows settle.
    c.atEnd = true;
    const g = c.geometry, a = c.anchor();
    // An input past the end too (the extent), where an identity would not give the end.
    const opening = { atEnd: c.atEnd, beyond: a.beyond, offset: c.anchorOffset(g.offset, g.port_main), offEnd: c.anchorOffset(c.index.extent, g.port_main), max: c.index.maxOffset(g.port_main), restored: c.index.restoreAnchor(a, g.port_main) };
    const pending = c.snapshot().pending;
    c.feedback({...g, revision:c.revision, measurements:[]}, new Map(c.mounted.map((m, i) => [m.view, i])), {});
    const acknowledged = !c.atEnd && !c.snapshot().pending;
    const empty = port.cloneNode(false); port.after(empty);
    const emptyOwner = rt.scope(() => list.vl(empty, () => [], i => i(), () => {}, {est:50, pw:[], ph:[300], atEnd:true}));
    rt.settled(); const emptyPending = empty.$list.snapshot().pending;
    rt.end(emptyOwner); empty.remove();
    const out = { opening, gap, pending, acknowledged, emptyPending };
    rt.end(own); port.remove(); rt.settled();
    return out;
  })()`);
  expect(result.pending).toBe(true);
  expect(result.acknowledged).toBe(true);
  expect(result.emptyPending).toBe(false);
  expect(result.opening).not.toBeNull();
  expect(result.opening.atEnd).toBe(true);
  expect(result.opening.beyond).toBe(0);
  expect(result.opening.offset).toBe(result.opening.max);
  expect(result.opening.offEnd).toBe(result.opening.max);
  expect(result.opening.restored).toBe(result.opening.max);
  expect(result.gap).toBe(0);
}, 60_000);

// @ref index_tests.rs `twenty_25k_traversals_with_zero_samples_keep_selection_and_metadata_bounded`'s #1095 line:
// an anchor taken anywhere, past the end included, restores to the clamped offset plus its overshoot. The formula
// holds where max >= 0 (rows longer than the port, as here); a padded list shorter than its port (max < 0, raw 0) is
// the rowless cases' in the test above.
test('an anchor restores to its clamped offset plus its overshoot, anywhere', async () => {
  const traversal = await evaluate(`(async () => {
    const port = document.createElement('div');
    port.style.cssText = 'height:100px;width:200px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => [0, 1], i => i(), (w, i) => { const row = document.createElement('div'); row.style.height = '20px'; w.append(row); }, {est:20, pw:[], ph:[100]}));
    rt.settled(); await exact.lists.pending();
    const C = port.$list.index.constructor;
    rt.end(own); port.remove(); rt.settled();
    // Rows of seeded heights, zeros among them, and offsets across the rows and past the end.
    let seed = 7; const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
    const ix = new C(40), keys = Array.from({length:500}, (_, i) => 'r' + i);
    ix.replace(keys);
    for (const k of keys) ix.setMeasured(k, ix.token(k), next() < 0.2 ? 0 : Math.round(next() * 90));
    const port100 = 100, max = ix.maxOffset(port100), misses = [];
    let checked = 0, finite = 0;
    for (let n = 0; n < 2000; n++) {
      const offset = next() * (max + 300);
      const restored = ix.restoreAnchor(ix.anchor(offset, port100, false), port100), want = ix.clamp(offset, port100) + Math.max(0, offset - max);
      checked++;
      // A NaN or an undefined is a miss, not a pass (|NaN - x| > e is false).
      if (Number.isFinite(restored) && Number.isFinite(want)) finite++;
      if (!(Number.isFinite(restored) && Math.abs(restored - want) <= 1e-6) && misses.length < 5) misses.push([offset, restored, want]);
    }
    return { max, checked, finite, misses };
  })()`);
  expect(traversal.max).toBeGreaterThanOrEqual(0);
  expect([traversal.checked, traversal.finite]).toEqual([2000, 2000]);
  expect(traversal.misses).toEqual([]);
}, 60_000);

// LLP 1070.000 §2.6: Chrome carries a touch fling on through `scrollTo`, so a
// jump to the end made while the reader's fling runs waits for the fling to
// end, then lands. Under the agent's clock, which this page runs, the glue
// lands a smooth request at once too (§11), so one run covers both.
test('a jump that meets a touch fling waits for it and lands at the end', async () => {
  const at = await evaluate(`(async () => {
    const port = document.createElement('div'); port.id = 'fling-feed';
    port.style.cssText = 'position:fixed;top:0;left:0;height:400px;width:300px;overflow:auto';
    document.getElementById('exact-root').append(port);
    const own = rt.scope(() => list.vl(port, () => Array.from({length:300}, (_, i) => i), i => i(), (w, i) => {
      const row = document.createElement('div'); row.textContent = String(i()); row.style.height = '60px'; w.append(row);
    }, {est:60, pw:[], ph:[400]}));
    await exact.lists.pending(); await exact.lists.settle();
    rt.Hosts.scrollIntoView('fling-feed', 299, null, null, 'instant', null, 1000000);
    await exact.lists.settle();
    for (let f = 0; f < 4; f++) await new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
    globalThis.fling = {port, own};
    return {top: port.scrollTop};
  })()`);
  expect(at.top).toBeGreaterThan(0);
  // A finger dragging the content down 500 px in 60 ms, then lifting: Chrome flings on toward the start.
  const t0 = Date.now() / 1000, x = 150, y = 100;
  await call('Input.dispatchTouchEvent', {type:'touchStart', touchPoints:[{x, y}], timestamp:t0});
  for (let i = 1; i <= 4; i++) {
    await call('Input.dispatchTouchEvent', {type:'touchMove', touchPoints:[{x, y: y + 125 * i}], timestamp:t0 + 0.015 * i});
    await new Promise(r => setTimeout(r, 15));
  }
  await call('Input.dispatchTouchEvent', {type:'touchEnd', touchPoints:[], timestamp:t0 + 0.068});
  const result = await evaluate(`(async () => {
    const {port, own} = fling;
    const frame = () => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
    for (let f = 0; f < 3; f++) await frame();
    const moving = port.scrollTop, gaps = [], statuses = new Set();
    port.addEventListener('scroll', () => gaps.push(port.scrollHeight - port.scrollTop - port.clientHeight));
    rt.Hosts.scrollIntoView('fling-feed', 299, null, null, 'instant', null, 1000000);
    // Until the request ends: the fling's end is the event it waits for.
    let status = 'pending';
    for (let f = 0; f < 600 && status === 'pending'; f++) {
      await frame();
      status = exact.lists.intoView().find(s => s.key === 'n:299')?.status;
      statuses.add(status);
    }
    for (let f = 0; f < 10; f++) await frame();
    const gap = port.scrollHeight - port.scrollTop - port.clientHeight;
    rt.end(own); port.remove(); rt.settled(); delete globalThis.fling;
    // The scroll events' distances from the end: the fling's, moving away, then the landing, after which nothing
    // moves the port off the end.
    const landing = gaps.findIndex((g, i) => i > 0 && g < gaps[i - 1]), coast = landing < 0 ? gaps : gaps.slice(0, landing);
    return {moving, status, gap, landing, receding: coast.every((g, i) => i === 0 || g >= coast[i - 1]),
      pulled: gaps.slice(gaps.lastIndexOf(0)).filter(g => g !== 0), gaps: gaps.map(Math.round).join(' ')};
  })()`);
  expect(result.moving).toBeLessThan(at.top - 500);
  expect({status: result.status, gap: result.gap}).toEqual({status: 'done', gap: 0});
  expect(result.landing).toBeGreaterThan(1);
  expect({receding: result.receding, gaps: result.gaps}).toEqual({receding: true, gaps: result.gaps});
  expect(result.pulled).toEqual([]);
}, 60_000);

test('a row list lays its gap out between the cards and reads a new gap and estimate', async () => {
  const result = await evaluate(`(async () => {
    const strip = document.createElement('div');
    strip.style.cssText = 'display:flex;height:120px;width:320px;overflow-x:scroll;overflow-y:hidden;column-gap:14px';
    document.getElementById('exact-root').append(strip);
    const width = rt.sig(100), gap = rt.sig(14);
    const own = rt.scope(() => list.vl(strip, rt.sig(Array.from({length:1000}, (_, j) => j)), j => j(), (cw, j) => {
      const card = document.createElement('div'); card.style.cssText = 'height:100px;flex:none'; cw.append(card);
      rt.S(card, 'width', 'px', () => width());
    }, {x: true, est: () => width(), gap: () => gap(), pw: [320], ph: [120]}));
    rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    const c = strip.$list;
    // Where each mounted card lays out, against where the index starts it.
    const laid = () => c.mounted.map(m => {
      const x = m.wrapper.getBoundingClientRect().left - strip.getBoundingClientRect().left + strip.scrollLeft;
      return [Math.round(x), c.index.prefix(m.position)];
    });
    const out = { first: laid(), total: c.index.total, sizes: c.snapshot().rows.map(r => r.size) };
    rt.commit(() => { rt.W(gap, 4); strip.style.columnGap = '4px'; }); rt.settled();
    await exact.lists.settle();
    out.regapped = laid(); out.regappedTotal = c.index.total;
    rt.commit(() => rt.W(width, 150)); rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    out.wider = laid(); out.widerTotal = c.index.total;
    rt.end(own); strip.remove(); rt.settled();
    return out;
  })()`);
  expect(result.first.length).toBeGreaterThan(2);
  for (const [x, start] of [...result.first, ...result.regapped, ...result.wider]) expect(x).toBe(start);
  expect(result.first.map(([x]) => x)).toEqual(result.first.map((_, i) => i * 114));
  expect(result.sizes.every(s => s === 100)).toBe(true);
  expect(result.total).toBe(1000 * 114 - 14);
  expect(result.regappedTotal).toBe(1000 * 104 - 4);
  expect(result.widerTotal).toBe(1000 * 154 - 4);
}, 60_000);

test('a card that is not displayed has no gap around it, as in a flex row', async () => {
  const result = await evaluate(`(async () => {
    const strip = document.createElement('div');
    strip.style.cssText = 'display:flex;height:120px;width:320px;overflow-x:scroll;overflow-y:hidden;column-gap:14px';
    document.getElementById('exact-root').append(strip);
    const hide = rt.sig(false), gap = rt.sig(14);
    const own = rt.scope(() => list.vl(strip, rt.sig(Array.from({length:1000}, (_, j) => j)), j => j(), (cw, j) => {
      const card = document.createElement('div'); card.style.cssText = 'width:100px;height:100px;flex:none'; cw.append(card);
      rt.S(card, 'display', '', () => hide() && j() % 3 === 1 ? 'none' : 'block');
    }, {x: true, est: 100, gap: () => gap(), pw: [320], ph: [120], inputs: () => [hide()]}));
    rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    const c = strip.$list;
    // Each shown card's left in the strip, and where a flex row of the shown cards alone puts it.
    const laid = () => c.mounted.filter(m => getComputedStyle(m.wrapper.firstElementChild).display !== 'none').map(m => {
      const x = m.wrapper.getBoundingClientRect().left - strip.getBoundingClientRect().left + strip.scrollLeft;
      const shown = Array.from({length: m.position}, (_, i) => i).filter(i => !(hide() && i % 3 === 1)).length;
      return [Math.round(x), shown * (100 + gap()), Math.round(c.index.prefix(m.position))];
    });
    rt.commit(() => rt.W(hide, true)); rt.settled();
    await exact.lists.pending(); await exact.lists.settle(); await exact.lists.settle();
    const hidden = laid(), wrappers = c.mounted.filter(m => m.position % 3 === 1).map(m => m.wrapper.style.display);
    // A new gap moves the shown cards; a hidden one, of no extent, takes none.
    rt.commit(() => { rt.W(gap, 4); strip.style.columnGap = '4px'; }); rt.settled();
    const moved = laid().map(([, css, start]) => [start, css]);
    await exact.lists.settle(); await exact.lists.settle();
    const regapped = laid();
    rt.commit(() => { rt.W(gap, 14); strip.style.columnGap = '14px'; }); rt.settled();
    await exact.lists.settle(); await exact.lists.settle();
    rt.commit(() => rt.W(hide, false)); rt.settled();
    await exact.lists.pending(); await exact.lists.settle(); await exact.lists.settle();
    const shown = laid();
    rt.end(own); strip.remove(); rt.settled();
    return { hidden, wrappers, moved, regapped, shown };
  })()`);
  expect(result.hidden.length).toBeGreaterThan(2);
  expect(result.regapped.length).toBeGreaterThan(2);
  for (const [start, css] of result.moved) expect(start).toBe(css);
  for (const [x, css, start] of [...result.hidden, ...result.regapped, ...result.shown]) expect([x, start]).toEqual([css, css]);
  expect(result.wrappers.every(d => d === 'none')).toBe(true);
}, 60_000);

test('a list scrolled while a hidden card is mounted fills its window', async () => {
  const result = await evaluate(`(async () => {
    const strip = document.createElement('div');
    strip.style.cssText = 'display:flex;height:120px;width:320px;overflow-x:scroll;overflow-y:hidden;column-gap:14px';
    document.getElementById('exact-root').append(strip);
    const hide = rt.sig(false);
    const own = rt.scope(() => list.vl(strip, rt.sig(Array.from({length:1000}, (_, j) => j)), j => j(), (cw, j) => {
      const card = document.createElement('div'); card.style.cssText = 'width:100px;height:100px;flex:none'; cw.append(card);
      rt.S(card, 'display', '', () => hide() && j() % 3 === 1 ? 'none' : 'block');
    }, {x: true, est: 100, gap: 14, pw: [320], ph: [120], inputs: () => [hide()]}));
    rt.settled();
    await exact.lists.pending(); await exact.lists.settle();
    rt.commit(() => rt.W(hide, true)); rt.settled();
    const c = strip.$list, out = [];
    c.syncUndisplayed();
    const hiddenMounted = c.mounted.some(m => m.undisplayed);
    for (const left of [2000, 5000]) {
      await new Promise(resolve => { strip.addEventListener('scroll', resolve, {once:true}); strip.scrollLeft = left; });
      await exact.lists.settle(); await exact.lists.settle();
      // The shown cards the port sees, by where they lay out.
      const port = strip.getBoundingClientRect();
      const seen = c.mounted.filter(m => getComputedStyle(m.wrapper.firstElementChild).display !== 'none')
        .map(m => m.wrapper.getBoundingClientRect()).filter(r => r.right > port.left && r.left < port.right);
      out.push({ seen: seen.length, covered: Math.round(Math.max(...seen.map(r => r.right)) - port.left) });
    }
    rt.end(own); strip.remove(); rt.settled();
    return { hiddenMounted, out };
  })()`);
  expect(result.hiddenMounted).toBe(true);
  for (const r of result.out) {
    expect(r.seen).toBeGreaterThan(1);
    expect(r.covered).toBeGreaterThanOrEqual(320 - 14);
  }
}, 60_000);
