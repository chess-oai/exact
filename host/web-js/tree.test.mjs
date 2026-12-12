import { expect, test } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

// The runtime's modules in Chrome, over an empty `#exact-root`.
const root = resolve(import.meta.dir, '../..');
async function fixture(run, engine = 'chromium', { dev = false } = {}) {
  let browser, server;
  try {
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path === '/app.css') return new Response('');
      if (path === '/') return new Response('<!doctype html><link rel="stylesheet" href="/app.css"><div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
      if (path.endsWith('/names.js')) return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
      const local = path.startsWith('/host/') ? resolve(root, '.' + path) : resolve(root, 'host', path.slice(1));
      const file = existsSync(local) ? local : resolve(root, 'host/web-js', path.split('/').pop());
      const actual = existsSync(file) ? file : resolve(root, 'host/web', path.split('/').pop());
      const body = dev && path.endsWith('/rt.js')
        ? readFileSync(actual, 'utf8').replace('const DEVELOPMENT_STORE = null;', 'const DEVELOPMENT_STORE = "/dev";')
        : hostFixtureFile(actual);
      return new Response(body, { headers: { 'content-type': path.endsWith('.css') ? 'text/css' : 'text/javascript' } });
    } });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    const errors = [];
    page.on('console', msg => { if (msg.type() === 'error') errors.push(msg.text()); });
    await page.goto(server.url.href);
    await run(page, browser, errors);
  } finally { await browser?.close(); server?.stop(true); }
}

test.each([false, true])('keyed moves preserve row identity and handlers (several roots: %s)', multi => fixture(async page => {
  const result = await page.evaluate(async multi => {
    const rt = await import('/host/web-js/rt.js');
    rt.clock.agent = true;
    const items = rt.sig([1, 2, 3, 4]), picked = [];
    rt.mount(() => rt.each(document.getElementById('exact-root'), items, item => item(), (p, item) => {
      const button = rt.h(p, 'button', 0, { 'data-row': String(item()) }, String(item()));
      button.addEventListener('click', () => picked.push(item()));
      if (multi) rt.h(p, 'span', 0, { 'data-tail': String(item()) }, 'tail');
    }, 1));
    const original = [...document.querySelectorAll('button')];
    const moves = [];
    for (const next of [[4, 1, 2, 3], [3, 2, 1, 4], [1, 3, 4, 2]]) {
      rt.commit(() => rt.W(items, next));
      const buttons = [...document.querySelectorAll('button')];
      moves.push(buttons.map(e => e === original[Number(e.dataset.row) - 1]));
      for (const e of buttons) e.click();
    }
    return { moves, picked, order: [...document.querySelectorAll('[data-row], [data-tail]')].map(e => e.dataset.row ?? 'tail' + e.dataset.tail) };
  }, multi);
  expect(result.moves.flat().every(Boolean)).toBe(true);
  expect(result.picked).toEqual([4, 1, 2, 3, 3, 2, 1, 4, 1, 3, 4, 2]);
  expect(result.order).toEqual([1, 3, 4, 2].flatMap(n => multi ? [String(n), 'tail' + n] : [String(n)]));
}));

test('a style binding writes the live style once, including its first value and refusals', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const { css } = await import('/host/web-js/rt.js');
    const el = document.createElement('span'), writes = [];
    const set = el.style.setProperty, remove = el.style.removeProperty;
    el.style.setProperty = function(...args) { writes.push(args); return set.apply(this, args); };
    el.style.removeProperty = function(...args) { writes.push(args); return remove.apply(this, args); };
    const colors = [], counts = [];
    for (const value of ['rgb(12, 34, 56)', 'not-a-color', 'rgb(23, 45, 67)', 'rgb(23, 45, 67)', '', null]) {
      writes.length = 0;
      css(el, 'color', '', value);
      colors.push(el.style.color); counts.push(writes.length);
    }
    el.style.color = 'rgb(34, 56, 78)'; writes.length = 0;
    css(el, 'color', '', 'rgb(34, 56, 78)', true);
    const adopted = writes.length;
    css(el, '--empty', '', '');
    return { colors, counts, adopted, empty: el.style.getPropertyValue('--empty') };
  });
  expect(result.colors).toEqual(['rgb(12, 34, 56)', 'unset', 'rgb(23, 45, 67)', 'rgb(23, 45, 67)', 'unset', '']);
  expect(result.counts).toEqual([1, 1, 1, 0, 1, 1]);
  expect(result.adopted).toBe(0);
  expect(result.empty).toBe('');
}));

// The mount looks at the document once; after that a commit looks only while a field built or bound may be waiting.
test('a commit looks for autofocus fields only while one may be waiting', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root'), query = root.querySelectorAll;
    const scans = [];
    let n = 0;
    root.querySelectorAll = function(selector) {
      if (selector.includes('[autofocus]')) n++;
      return query.call(this, selector);
    };
    const step = (name, f) => { const was = n; f(); scans.push([name, n - was]); };
    const label = rt.sig('first'), enabled = rt.sig(false);
    let first, second;
    step('mount', () => rt.mount(() => rt.P(rt.h(root, 'span', 0, 0, 0), 'text', label)));
    step('text', () => rt.commit(() => rt.W(label, 'second')));
    step('literal', () => { first = rt.h(root, 'input', 0, { autofocus: 'true' }, 0); rt.commit(() => {}); });
    const literal = document.activeElement === first;
    first.blur();
    step('after', () => rt.commit(() => rt.W(label, 'third')));
    step('quiet', () => rt.commit(() => rt.W(label, 'fourth')));
    step('bound', () => { second = rt.h(root, 'input', 0, 0, 0); rt.P(second, 'autofocus', enabled); rt.commit(() => rt.W(enabled, true)); });
    return { scans, literal, bound: document.activeElement === second };
  });
  expect(result.literal).toBe(true);
  expect(result.bound).toBe(true);
  // `after` looks once more and finds every field offered.
  expect(result.scans).toEqual([['mount', 1], ['text', 0], ['literal', 1], ['after', 1], ['quiet', 0], ['bound', 1]]);
}));

test('autofocus candidates follow DOM order after a move and are offered only once', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js'), root = document.getElementById('exact-root');
    const back = rt.h(root, 'input', 0, { autofocus: 'true' }, 0);
    const front = rt.h(root, 'input', 0, { autofocus: 'true' }, 0);
    root.insertBefore(front, back);
    rt.commit(() => {});
    const first = document.activeElement === front;
    front.blur();
    rt.commit(() => {});
    const second = document.activeElement === back;
    back.blur();
    rt.commit(() => {});
    return { first, second, done: document.activeElement === document.body };
  });
  expect(result).toEqual({ first: true, second: true, done: true });
}));

test.each([false, true])('deferred adoption preserves autofocus suppression (carried reload: %s)', carried => fixture(async page => {
  const result = await page.evaluate(async carried => {
    await import('/host/web-js/page-checkpoint.js'); // hears the reader's acts on waiting rows
    const rt = await import('/host/web-js/rt.js');
    const { prepareDev } = await import('/host/web-js/checkpoint.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div></div>'.repeat(9999) + '<div><input autofocus style="display:none"></div>';
    // Let the browser flush the served document's own autofocus candidate while the field is hidden, as happens before
    // the runtime loads on a rendered page.
    await new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)));
    const field = root.lastElementChild.firstChild;
    if (carried) {
      const cp = document.createElement('script');
      cp.type = 'application/vnd.exact.dev-checkpoint';
      cp.textContent = '{}';
      document.head.append(cp);
    }
    rt.checkpoint().kept = new Map();
    const restore = prepareDev(), now = performance.now.bind(performance);
    let elapsed = now(), adopted = 0;
    // Exhaust the adoption budget after the first row without depending on machine speed.
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => rt.each(root, () => Array.from({ length: 10000 }, (_, i) => i), item => item(), (p, item) => {
        adopted++;
        const row = rt.h(p, 'div', 0, 0, 0);
        if (item() === 9999) rt.h(row, 'input', 0, { autofocus: 'true' }, 0);
      }, 1));
    } finally { performance.now = now; }
    restore();
    const initial = adopted;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    const deferred = adopted;
    field.style.display = '';
    rt.commit(() => {});
    // Earlier rows still wait for their adoption slice, so the offer waits until they apply their bindings.
    const beforeSlices = document.activeElement === field;
    while (rt.inflight.n) await new Promise(r => setTimeout(r, 0));
    return { initial, deferred, beforeSlices, identity: root.lastElementChild.firstChild === field, focused: document.activeElement === field };
  }, carried);
  expect(result).toEqual({ initial: 1, deferred: 2, beforeSlices: false, identity: true, focused: !carried });
}));

// A candidate at or after a row still waiting for its adoption slice waits until earlier rows have adopted and applied
// their live bindings, so a later field cannot steal autofocus ahead of an earlier waiting row.
test.each(['earlier', 'parsed'])('autofocus waits for earlier pending rows before offering (%s)', mode => fixture(async page => {
  const result = await page.evaluate(async mode => {
    await import('/host/web-js/page-checkpoint.js'); // hears the reader's acts on waiting rows
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div>' + '<div></div>'.repeat(5) + '<div><input autofocus></div>' + '<div></div>'.repeat(4) + '</div><input autofocus>';
    const waiting = root.firstChild.children[5].firstChild, after = root.lastChild;
    // The browser's own autofocus focuses the first field, as while it parses a served page, and makes no other later.
    // On a page that was focused so, the capture script keeps its arrival, marked as the browser's autofocus; on one
    // where it was not, nothing holds the focus at the boot.
    await new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)));
    if (document.activeElement !== waiting) throw new Error('the browser made no autofocus');
    if (mode === 'parsed') globalThis.exact = { taps: () => [{ type: 'focus', target: waiting, related: null, auto: true }] };
    else waiting.blur();
    rt.checkpoint().kept = new Map();
    const now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    let fieldFocused = 0, listFocusin = 0;
    try {
      rt.mount(() => {
        const list = rt.h(root, 'div', 0, 0, 0);
        rt.on(list, 'focusin', () => { listFocusin++; }, rt.onFocusWithin);
        rt.each(list, () => Array.from({ length: 10 }, (_, i) => i), item => item(), (p, item) => {
          const row = rt.h(p, 'div', 0, 0, 0);
          if (item() === 5) rt.on(rt.h(row, 'input', 0, { autofocus: 'true' }, 0), 'focus', () => { fieldFocused++; }, rt.onFocus);
        }, 1);
        rt.h(root, 'input', 0, { autofocus: 'true' }, 0);
      });
    } finally { performance.now = now; }
    const atMount = document.activeElement === waiting ? 'waiting' : document.activeElement === after ? 'after' : 'body';
    while (rt.inflight.n) await new Promise(r => setTimeout(r, 0));
    const afterSlices = document.activeElement === waiting ? 'waiting' : document.activeElement === after ? 'after' : 'other';
    const mountHeard = [fieldFocused, listFocusin];
    if (mode === 'parsed') waiting.blur();
    rt.commit(() => {});
    const afterCommit = document.activeElement === waiting ? 'waiting' : document.activeElement === after ? 'after' : 'body';
    return { atMount, afterSlices, afterCommit, identity: root.firstChild.children[5].firstChild === waiting, mountHeard };
  }, mode);
  // While earlier rows wait, the field after the list does not steal focus; once slices adopt through row 5, the
  // waiting field takes focus once and its `focus` and list's `focusin` hear it once; the field after waits its turn.
  expect(result).toEqual({ atMount: 'body', afterSlices: 'waiting', afterCommit: mode === 'parsed' ? 'after' : 'waiting', identity: true, mountHeard: [1, 1] });
}));

// A mount hook that moves focus away from the served field and returns to it during the mount commit runs the field's
// `focus` handler once; `early()` tracks focus from handoff through mount commit so the stale arrival is not replayed.
test('a mount hook bouncing focus back to the served field does not replay the stale arrival', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><input id="first" autofocus data-exact-on="focus"><input id="second" data-exact-on="focus"></div>';
    const first = document.getElementById('first');
    first.focus();
    // Simulate a reader pressing End in the served autofocus field before boot (`moved: 1`, so `parserAuto` is false).
    globalThis.exact = { taps: () => [{ type: 'focus', target: first, related: null, auto: true, moved: 1 }] };
    rt.checkpoint().kept = new Map();
    const heard = [];
    rt.mount(() => {
      const box = rt.h(root, 'div', 0, 0, 0);
      const f1 = rt.h(box, 'input', 0, { id: 'first', autofocus: 'true', 'data-exact-on': 'focus' }, 0);
      rt.on(f1, 'focus', () => heard.push('first'), rt.onFocus);
      const f2 = rt.h(box, 'input', 0, { id: 'second', 'data-exact-on': 'focus' }, 0);
      rt.on(f2, 'focus', () => heard.push('second'), rt.onFocus);
      rt.onMount(() => {
        f2.focus();
        f1.focus();
      });
    });
    return { heard, active: document.activeElement.id };
  });
  expect(result).toEqual({ heard: ['second', 'first'], active: 'first' });
}));

// A synthetic `FocusEvent` dispatched during mount does not move focus, so it must not suppress replaying the served
// field's arrival.
test('a synthetic focus event during mount does not suppress replaying the active field arrival', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><input id="first" autofocus data-exact-on="focus"></div>';
    const first = document.getElementById('first');
    first.focus();
    globalThis.exact = { taps: () => [{ type: 'focus', target: first, related: null, auto: true, moved: 1 }] };
    rt.checkpoint().kept = new Map();
    const heard = [];
    rt.mount(() => {
      const box = rt.h(root, 'div', 0, 0, 0);
      const f1 = rt.h(box, 'input', 0, { id: 'first', autofocus: 'true', 'data-exact-on': 'focus' }, 0);
      rt.on(f1, 'focus', () => heard.push('first'), rt.onFocus);
      rt.onMount(() => {
        box.dispatchEvent(new FocusEvent('focus'));
      });
    });
    return { heard, active: document.activeElement.id };
  });
  expect(result).toEqual({ heard: ['first'], active: 'first' });
}));

// On a non-adopted boot (`Adopted === false`) of a rendered plan, a mount hook focusing a control whose `focus`
// handler blurs back to `body` still suppresses the boot autofocus offer for `f1`.
test('a mount hook focusing and blurring on a non-adopted boot suppresses boot autofocus', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    globalThis.exact = { taps: () => [] };
    rt.checkpoint().kept = null;
    const heard = [];
    rt.mount(() => {
      const box = rt.h(root, 'div', 0, 0, 0);
      const f1 = rt.h(box, 'input', 0, { id: 'f1', autofocus: 'true', 'data-exact-on': 'focus' }, 0);
      rt.on(f1, 'focus', () => heard.push('f1'), rt.onFocus);
      const f2 = rt.h(box, 'input', 0, { id: 'f2', 'data-exact-on': 'focus' }, 0);
      rt.on(f2, 'focus', () => { heard.push('f2'); f2.blur(); }, rt.onFocus);
      rt.onMount(() => {
        f2.focus();
      });
    });
    return { heard, active: document.activeElement.id || document.activeElement.localName };
  });
  expect(result).toEqual({ heard: ['f2'], active: 'body' });
}));

// Rows wait under two lists and under a list inside the first list's rows, with every slice held.
test('a deferred row mismatch journals both attempts and alerts once on the development console', () => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><span></span><i></i></div><div><span></span></div>';
    rt.checkpoint().kept = new Map();
    const old = root.lastElementChild, now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => rt.each(root, () => [0, 1], item => item(), (p, item) => {
        const row = rt.h(p, 'div', 0, 0, 0);
        const text = rt.h(row, 'span', 0, 0, 0);
        rt.P(text, 'text', tg(text, 1, 'text', () => {
          if (item()) throw new Trap('IterationLimit', 1);
          return 'First';
        }));
        rt.h(row, 'i', 0, 0, 0);
      }, 1));
    } finally { performance.now = now; }
    const initiallyAdopted = old.isConnected;
    old.firstElementChild.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    return { initiallyAdopted, replaced: !old.isConnected, alerts: rt.journal.filter(line => line.includes('trapped')) };
  });
  expect(result).toEqual({
    initiallyAdopted: true,
    replaced: true,
    alerts: [
      expect.stringMatching(/site 1: text trapped .*; unset$/),
      expect.stringMatching(/site 1: text trapped .*; unset$/),
    ],
  });
  expect(errors).toEqual([expect.stringMatching(/^exact: site 1: text trapped .*; unset$/)]);
}, 'chromium', { dev: true }));

test('a deferred row synchronous resource failure journals both attempts and alerts once on the development console', () => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    rt.data.answer = () => { throw new Error('row failure'); };
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><span></span><i></i></div><div><span></span></div>';
    rt.checkpoint().kept = new Map();
    const old = root.lastElementChild, now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => rt.each(root, () => [0, 1], item => item(), (p, item) => {
        const row = rt.h(p, 'div', 0, 0, 0);
        const text = rt.h(row, 'span', 0, 0, 0);
        if (item()) {
          const r = rt.res('r', 'src', () => [], undefined, undefined, null, 'fallback');
          rt.P(text, 'text', () => r());
        } else {
          rt.P(text, 'text', () => 'First');
        }
        rt.h(row, 'i', 0, 0, 0);
      }, 1));
    } finally { performance.now = now; }
    old.firstElementChild.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    return {
      replaced: !old.isConnected,
      rebuilt: rt.journal.some(line => line.includes('each: a row built afresh:')),
      failures: rt.journal.filter(line => line.includes('resource r failed:')),
    };
  });
  expect(result).toEqual({
    replaced: true,
    rebuilt: true,
    failures: [
      expect.stringMatching(/resource r failed: row failure$/),
      expect.stringMatching(/resource r failed: row failure$/),
    ],
  });
  expect(errors).toEqual(['exact: resource r failed: row failure']);
}, 'chromium', { dev: true }));

test('a deferred row mismatch preserves a surviving root resource failure while whole-page abandon alerts once', () => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    let asks = 0;
    rt.data.answer = () => { asks++; return { v: 'wrong' }; };
    const feed = rt.res('feed', 'src', () => [], undefined, undefined, 'n', 0);
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><span></span><i></i></div><div><span></span></div>';
    rt.checkpoint().kept = new Map();
    const old = root.lastElementChild, now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => rt.each(root, () => [0, 1], item => item(), (p, item) => {
        const row = rt.h(p, 'div', 0, 0, 0);
        const text = rt.h(row, 'span', 0, 0, 0);
        rt.P(text, 'text', () => (item() ? String(feed()) : 'First'));
        rt.h(row, 'i', 0, 0, 0);
      }, 1));
    } finally { performance.now = now; }
    old.firstElementChild.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    return {
      asks,
      text: root.lastElementChild.firstElementChild.textContent,
      rebuilt: rt.journal.some(line => line.includes('each: a row built afresh:')),
      failures: rt.journal.filter(line => line.includes('resource feed failed:')),
    };
  });
  expect(result).toEqual({
    asks: 1,
    text: '0',
    rebuilt: true,
    failures: [expect.stringMatching(/resource feed failed: .*does not conform to its shape$/)],
  });
  expect(errors.splice(0)).toEqual([expect.stringMatching(/^exact: resource feed failed: .*does not conform to its shape$/)]);
  const abandoned = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    let asks = 0;
    rt.data.answer = () => { asks++; return { v: 'wrong' }; };
    const feed = rt.res('feed2', 'src', () => [], undefined, undefined, 'n', 0);
    const root = document.getElementById('exact-root');
    delete root.$n;
    root.innerHTML = '<div><span></span></div>';
    rt.checkpoint().kept = new Map();
    const start = rt.journal.length;
    rt.mount(() => {
      const row = rt.h(root, 'div', 0, 0, 0);
      const text = rt.h(row, 'span', 0, 0, 0);
      rt.P(text, 'text', () => String(feed()));
      rt.h(row, 'i', 0, 0, 0);
    });
    const lines = rt.journal.slice(start);
    return {
      asks,
      text: root.querySelector('span').textContent,
      abandoned: lines.some(line => line.includes('adoption abandoned')),
      failures: lines.filter(line => line.includes('resource feed2 failed:')),
    };
  });
  expect(abandoned).toEqual({
    asks: 2,
    text: '0',
    abandoned: true,
    failures: [
      expect.stringMatching(/resource feed2 failed: .*does not conform to its shape$/),
      expect.stringMatching(/resource feed2 failed: .*does not conform to its shape$/),
    ],
  });
  expect(errors).toEqual([expect.stringMatching(/^exact: resource feed2 failed: .*does not conform to its shape$/)]);
}, 'chromium', { dev: true }));

test('focusout during row adoption stops at the 4096 timer-fire limit and preserves sibling traps across rebuild', () => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><span>First</span><i></i></div><div><input id="f"></div>';
    rt.clock.agent = true;
    rt.checkpoint().kept = new Map();
    const trip = rt.sig(false);
    const input = root.lastElementChild.firstElementChild;
    let firings = 0;
    const now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => {
        rt.every(1, () => { firings++; });
        rt.each(root, () => [0, 1], item => item(), (p, item) => {
          const row = rt.h(p, 'div', 0, 0, 0);
          if (item()) {
            const inp = rt.h(row, 'input', 0, 0, 0);
            rt.on(inp, 'focusout', () => {
              rt.advanceBeforeInput(rt.clock.now + 4097, false);
              rt.commit(() => rt.W(trip, true), 'action');
            });
            rt.P(inp, 'disabled', () => true);
          } else {
            const span = rt.h(row, 'span', 0, 0, 0);
            rt.P(span, 'text', tg(span, 1, 'text', () => {
              if (trip()) throw new Trap('IterationLimit', 1);
              return 'First';
            }));
          }
          rt.h(row, 'i', 0, 0, 0);
        }, 1);
      });
    } finally { performance.now = now; }
    const start = rt.journal.start + rt.journal.length;
    input.focus();
    return {
      firings,
      siblingText: root.firstElementChild.firstElementChild.textContent,
      journal: rt.journal.slice(Math.max(0, start - rt.journal.start)),
    };
  });
  expect(result.firings).toBe(4096);
  expect(result.siblingText).toBe('');
  expect(result.journal).toContainEqual(expect.stringMatching(/site 1: text trapped .*; unset$/));
  expect(result.journal).toContainEqual(expect.stringMatching(/each: a row built afresh:/));
  expect(errors).toEqual([expect.stringMatching(/^exact: site 1: text trapped .*; unset$/)]);
}, 'chromium', { dev: true }));

test('retained adoption binding alerts flush before settlement refusal so the refusal stays in the journal', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<span></span>'.repeat(4096);
    rt.checkpoint().kept = new Map();
    rt.memo(() => { throw new Trap('IterationLimit', 9); });
    let threw = '';
    try {
      rt.mount(() => {
        for (let i = 0; i < 4096; i++) {
          const el = rt.h(root, 'span', 0, 0, 0);
          rt.P(el, 'text', tg(el, i + 1, 'text', () => { throw new Trap('IterationLimit', 1); }));
        }
      });
    } catch (e) { threw = e.message; }
    return {
      threw,
      len: rt.journal.length,
      start: rt.journal.start,
      first: rt.journal[0],
      last: rt.journal.at(-1),
      beforeLast: rt.journal.at(-2),
    };
  });
  expect(result.threw).toMatch(/^boot refused while settling.*Trap\(IterationLimit \{ pc: 9 \}\)/);
  expect(result.len).toBe(4096);
  expect(result.start).toBeGreaterThanOrEqual(1);
  expect(result.first).toMatch(/site \d+: text trapped Trap\(IterationLimit \{ pc: 1 \}\)/);
  expect(result.beforeLast).toMatch(/site 4096: text trapped Trap\(IterationLimit \{ pc: 1 \}\)/);
  expect(result.last).toMatch(/refused adopt: Trap\(IterationLimit \{ pc: 9 \}\)$/);
}));

test('successful adoption preserves event order across 4096 binding traps and a repeated row key', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<span></span>'.repeat(4096) + '<div><span></span><span></span></div>';
    rt.checkpoint().kept = new Map();
    rt.mount(() => {
      for (let i = 0; i < 4096; i++) {
        const el = rt.h(root, 'span', 0, 0, 0);
        rt.P(el, 'text', tg(el, i + 1, 'text', () => { throw new Trap('IterationLimit', 1); }));
      }
      const list = rt.h(root, 'div', 0, 0, 0);
      rt.each(list, () => [0, 0], item => item(), p => { rt.h(p, 'span', 0, 0, 0); }, 1);
    });
    return {
      len: rt.journal.length,
      tail: rt.journal.slice(-4),
    };
  });
  expect(result.len).toBe(4096);
  expect(result.tail).toEqual([
    expect.stringMatching(/site 4096: text trapped Trap\(IterationLimit \{ pc: 1 \}\)/),
    expect.stringMatching(/^each: repeated key d/),
    expect.stringMatching(/boot: /),
    expect.stringMatching(/adopted the document$/),
  ]);
}));

test('a lazily adopted row keeps its binding trap alert when the enclosing commit rolls back', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = '<div><span>First</span></div><div><span>Second</span></div>';
    rt.checkpoint().kept = new Map();
    const items = rt.sig([0, 1]), bad = rt.sig(false);
    const old = root.lastElementChild, now = performance.now.bind(performance);
    let elapsed = now();
    performance.now = () => elapsed += 100;
    try {
      rt.mount(() => rt.each(root, () => items(), item => item(), (p, item) => {
        const row = rt.h(p, 'div', 0, 0, 0);
        const text = rt.h(row, 'span', 0, 0, 0);
        rt.P(text, 'text', tg(text, 1, 'text', () => {
          if (item()) throw new Trap('IterationLimit', 1);
          return 'First';
        }));
      }, 1));
    } finally { performance.now = now; }
    // A list edit adopts the waiting row during the commit before a later gate refuses the commit.
    const committed = rt.commit(() => {
      rt.W(items, [0, 1, 2]);
      rt.W(bad, true);
      old.firstElementChild.dispatchEvent(new Event('pointerdown', { bubbles: true }));
      throw new rt.Refusal('invalid task key');
    });
    return {
      committed,
      mounted: old.isConnected,
      text: old.firstElementChild.textContent,
      alerts: rt.journal.filter(line => line.includes('trapped')),
    };
  });
  expect(result).toEqual({
    committed: false,
    mounted: true,
    text: '',
    alerts: [expect.stringMatching(/site 1: text trapped .*; unset$/)],
  });
}));

test.each(['refused commit', 'transition probe'])('suppresses console errors on probe-only traps while keeping journal onsets after a %s', timing => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async timing => {
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const root = document.getElementById('exact-root');
    rt.useShared(); rt.pr(); await rt.pieces();
    const value = rt.sig(0);
    let reads = 0, el;
    rt.mount(() => {
      el = rt.h(root, 'span', 0, 0, 0);
      rt.P(el, 'id', tg(el, 1, 'id', () => {
        const v = value();
        if (v === 1 && (timing === 'refused commit' || ++reads === 1) || v === 2)
          throw new Trap('IterationLimit', 1);
        return 'original';
      }));
    });
    const alerts = () => rt.journal.filter(line => line.includes('trapped')).length;
    if (timing === 'transition probe') {
      rt.commit(() => rt.W(value, 1));
      const before = [el.id, alerts(), reads];
      rt.commit(() => rt.W(value, 2));
      return { before, after: [el.id, alerts()] };
    }
    let flush;
    document.startViewTransition = update => {
      flush = update;
      const waiting = new Promise(() => {});
      return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
    };
    rt.useCommands({ startViewTransition: () => () => {} });
    rt.commit(() => { rt.W(value, 1); rt.C('startViewTransition', []); });
    const before = [el.id, alerts(), typeof flush];
    rt.commit(() => { throw new rt.Refusal('invalid task key'); });
    const after = [el.id, alerts()];
    flush();
    return { before, after, final: [el.id, alerts()] };
  }, timing);
  if (timing === 'transition probe') {
    expect(result).toEqual({ before: ['original', 1, 2], after: ['', 2] });
    expect(errors).toEqual([expect.stringMatching(/^exact: site 1: id trapped .*; unset$/)]);
  } else {
    expect(result).toEqual({ before: ['original', 0, 'function'], after: ['', 1], final: ['', 1] });
    expect(errors).toEqual([expect.stringMatching(/^exact: site 1: id trapped .*; unset$/)]);
  }
}, 'chromium', { dev: true }));

test('shared transition probes count in perf, keep journal onsets, and alert only when the tree traps', () => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const { probe } = await import('/host/web-js/rt-link.js');
    const perf = await import('/host/web-js/perf.js');
    const root = document.getElementById('exact-root');
    globalThis.exact ??= {};
    rt.useShared(); rt.pr(); await rt.pieces();
    const value = rt.sig('a');
    let trapProbe = false, probeReads = 0, trapReal = false, el;
    const binding = tg(el = rt.h(root, 'span', 0, { 'data-site': '1' }, 0), 1, 'id', () => {
      const v = value();
      if (trapReal || (trapProbe && ++probeReads === 1)) throw new Trap('IterationLimit', 1);
      return v;
    });
    rt.mount(() => {
      rt.P(el, 'id', perf.pf(1, binding));
    });
    perf.install(root);
    const evaluated = () => perf.reply(root, {}).sites.find(s => s.site === 1)?.evaluated ?? 0;
    const alerts = () => rt.journal.filter(line => line.includes('trapped')).length;
    rt.commit(() => rt.W(value, 'b'));
    const afterChange = { id: el.id, evaluated: evaluated(), alerts: alerts() };
    trapProbe = true;
    rt.commit(() => rt.W(value, 'c'));
    const afterProbeTrap = { id: el.id, evaluated: evaluated(), alerts: alerts() };
    // A binding that traps during the probe and also traps on the real flush still prints once.
    trapProbe = false;
    trapReal = true;
    rt.commit(() => rt.W(value, 'd'));
    const afterRealTrap = { id: el.id, alerts: alerts() };
    // A probe that sees a valid value clears `$tg` for the journal, but leaves the console's onset marker (`$tgc`) intact
    // so a binding that traps again before the flush does not print a second console alert.
    trapReal = false;
    probe(binding);
    trapReal = true;
    binding();
    const afterProbeRecovery = { alerts: alerts() };
    return { afterChange, afterProbeTrap, afterRealTrap, afterProbeRecovery };
  });
  expect(result).toEqual({
    afterChange: { id: 'b', evaluated: 2, alerts: 0 },
    afterProbeTrap: { id: 'c', evaluated: 4, alerts: 1 },
    afterRealTrap: { id: '', alerts: 2 },
    afterProbeRecovery: { alerts: 3 },
  });
  expect(errors).toEqual([
    expect.stringMatching(/^exact: site 1: id trapped .*; unset$/),
  ]);
}, 'chromium', { dev: true }));

test('a list that changes adopts its own waiting rows and leaves the other lists\' to their slices', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js'); // hears the reader's acts on waiting rows
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    const group = '<section>' + '<b></b>'.repeat(3) + '</section>';
    root.innerHTML = `<div>${group.repeat(6)}</div><div>${'<p></p>'.repeat(4)}</div>`;
    const rendered = [...root.querySelectorAll('section, b, p')];
    rt.checkpoint().kept = new Map();
    const now = performance.now.bind(performance), postTask = scheduler.postTask;
    let elapsed = now(), slice = null;
    const built = { group: 0, inner: 0, other: 0 }, steps = [];
    let lists;
    // Whether each list still holds rows that wait (`each`'s record for shared.js).
    const waiting = n => [...(n.$r ? [n.$r().lazy] : []), ...(n.kids ?? []).flatMap(waiting)];
    const step = name => steps.push([name, built.group, built.inner, built.other]);
    const inner = rt.sig([0, 1, 2]), other = rt.sig([0, 1, 2, 3]);
    performance.now = () => elapsed += 100;
    scheduler.postTask = f => { slice = f; return new Promise(() => {}); };
    try {
      rt.mount(() => lists = rt.scope(() => {
        rt.each(rt.h(root, 'div', 0, 0, 0), () => [0, 1, 2, 3, 4, 5], item => item(), (p, item) => {
          built.group++;
          rt.each(rt.h(p, 'section', 0, 0, 0), item() ? () => [0, 1, 2] : inner, item => item(), p => { built.inner++; rt.h(p, 'b', 0, 0, 0); }, 1);
        }, 1);
        rt.each(rt.h(root, 'div', 0, 0, 0), other, item => item(), p => { built.other++; rt.h(p, 'p', 0, 0, 0); }, 1);
      }));
      performance.now = now;
      step('mount');
      rt.commit(() => rt.W(other, [3, 0, 1, 2, 4]));
      step('the second list changes');
      rt.commit(() => rt.W(inner, [2, 1]));
      step('the first group\'s list changes');
      root.firstChild.children[4].lastChild.dispatchEvent(new Event('pointerdown', { bubbles: true }));
      step('a press in the fifth group');
      while (slice) { const f = slice; slice = null; f(); }
      step('the slices');
    } finally { performance.now = now; scheduler.postTask = postTask; }
    const kept = rendered.filter(e => e.isConnected);
    return { steps, kept: kept.length, adopted: kept.every(e => e.$exactTree), settled: rt.inflight.n, waiting: waiting(lists),
      shape: [...root.children].map(list => [...list.children].map(e => e.children.length)),
      afresh: rt.journal.filter(line => line.includes('afresh')) };
  });
  expect(result.steps).toEqual([
    ['mount', 1, 1, 1],
    ['the second list changes', 1, 1, 5],
    ['the first group\'s list changes', 1, 3, 5],
    ['a press in the fifth group', 2, 6, 5],
    ['the slices', 6, 18, 5],
  ]);
  // Every rendered element but the removed `b` is the one the plan now owns, and no list holds a row that waited.
  expect(result).toMatchObject({ kept: 27, adopted: true, settled: 0, afresh: [], waiting: [false, false, false, false, false, false, false, false],
    shape: [[2, 3, 3, 3, 3, 3], [0, 0, 0, 0, 0]] });
}));

// Three groups of 20 rows. The boot's budget ends with the first group's first row, so the other groups wait whole.
// In the slices every clock read is 1 ms after the last: the slice reads it before each row it takes, and a list
// adopting inside one before each row past its first.
test('a row that adopts in a slice adopts the rows of its own list that fit the slice', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js'); // hears the reader's acts on waiting rows
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root');
    root.innerHTML = `<div>${('<section>' + '<b></b>'.repeat(20) + '</section>').repeat(3)}</div>`;
    const rendered = [...root.querySelectorAll('section, b')];
    rt.checkpoint().kept = new Map();
    const now = performance.now.bind(performance), postTask = scheduler.postTask;
    let elapsed = now(), tick = 100, slice = null, built = 0;
    const slices = [];
    performance.now = () => elapsed += tick;
    scheduler.postTask = f => { slice = f; return new Promise(() => {}); };
    try {
      rt.mount(() => rt.each(rt.h(root, 'div', 0, 0, 0), () => [0, 1, 2], item => item(), p =>
        rt.each(rt.h(p, 'section', 0, 0, 0), () => Array.from({ length: 20 }, (_, i) => i), item => item(), p => { built++; rt.h(p, 'b', 0, 0, 0); }, 1), 1));
      tick = 1;
      while (slice) {
        const f = slice, was = built;
        slice = null;
        f();
        slices.push(built - was);
      }
    } finally { performance.now = now; scheduler.postTask = postTask; }
    return { slices, adopted: rendered.every(e => e.isConnected && e.$exactTree), settled: rt.inflight.n,
      afresh: rt.journal.filter(line => line.includes('afresh')) };
  });
  // The third slice ends the first group's rows and begins the second group, and the fourth begins the third group.
  expect(result).toEqual({ slices: [7, 7, 8, 8, 7, 7, 7, 7, 1], adopted: true, settled: 0, afresh: [] });
}));

// LLP 1048.001 D5. The adoption budget runs out after the first row and later slices never run. The browser's
// own input drives the waiting rows.
const engineTest = await engineTests(['chromium', 'webkit']);
// WebKit's Tab stops at fields only. Option also stops at buttons.
const TAB = { chromium: 'Tab', webkit: 'Alt+Tab' };
for (const engine of ['chromium', 'webkit']) engineTest[engine](`waiting rows preserve keyboard focus and drop unproven early acts on ${engine}`, () => fixture(async (page, browser) => {
  const render = () => {
    const root = document.getElementById('exact-root');
    const pick = i => `<button data-exact-on="press" data-testid="pick-${i}">Pick ${i}</button>`;
    const field = i => `<input data-exact-on="input" data-testid="field-${i}">`;
    const stale = i => `<section>${pick(i)}${field(i)}</section>`;
    root.innerHTML = '<div>' + [
      `<div>${pick(0)}${field(0)}</div>`,
      `<div>${pick(1)}${field(1)}</div>`,
      // Another button stands where this one was rendered.
      `<div><button data-exact-on="press" data-testid="archive-2">Apply</button><i></i></div>`,
      `<div>${pick(3)}${field(3)}<b></b></div>`,
      stale(4),
      `<section><input type="checkbox" data-exact-on="change" data-testid="check-5"></section>`,
      `<section><input type="range" data-exact-on="input" data-testid="range-6"></section>`,
      `<div>${field(7)}<i></i></div>`,
      stale(8), stale(9), stale(10), stale(11), stale(12),
      // A link with no handler of its own.
      `<section><a href="#thirteen" data-testid="link-13">Thirteen</a></section>`,
      stale(14), '<section>' + pick(15).replace('Pick 15', 'Choose') + field(15) + '</section>',
    ].join('') + '</div>';
    for (const e of root.firstChild.children) e.dataset.rendered = '';
    // What the reader typed and selected before the runtime ran.
    const typed = root.querySelector('[data-testid=field-3]');
    typed.value = 'early';
    typed.focus();
    typed.setSelectionRange(1, 3);
  };
  const mount = async (early = [['click', 'archive-2'], ['click', 'pick-3'], ['input', 'field-3']]) => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const root = document.getElementById('exact-root'), at = name => root.querySelector(`[data-testid=${name}]`);
    // What capture.js kept of the reader's acts before the runtime ran.
    globalThis.exact = { taps: () => early.map(([type, name]) => {
      const target = at(name);
      return type === 'click' ? { type, target }
        : { type, target, s: [target.value, target.checked, target.selectionStart, target.selectionEnd, target.selectionDirection] };
    }) };
    rt.checkpoint().kept = new Map();
    at('pick-15').setAttribute('data-exact-replay', '0 n:15');
    const heard = [];
    root.addEventListener('focusin', ev => ev.target.dataset.testid === 'field-7' && heard.push('focusin field-7'));
    root.addEventListener('beforeinput', ev => heard.push(`beforeinput ${ev.target.dataset.testid} ${ev.data}`));
    root.addEventListener('click', ev => ev.target.localName === 'a' && heard.push(`click ${ev.target.dataset.testid}`));
    globalThis.state = () => ({
      heard: heard.splice(0),
      afresh: [...root.firstChild.children].flatMap((e, i) => 'rendered' in e.dataset ? [] : [i]),
      dropped: rt.journal.filter(line => line.includes(' dropped ')).map(line => line.slice(line.indexOf(' ') + 1)),
      focus: document.activeElement.dataset.testid ?? null,
    });
    const now = performance.now.bind(performance), scheduler = globalThis.scheduler;
    let elapsed = now();
    // The adoption's budget ends with the first row, and no slice runs.
    performance.now = () => elapsed += 100;
    Object.defineProperty(globalThis, 'scheduler', { value: { postTask: () => new Promise(() => {}) }, configurable: true });
    try {
      rt.mount(() => rt.each(rt.h(root, 'div', 0, 0, 0), () => Array.from({ length: 16 }, (_, i) => i), item => item(), (p, item) => {
        const i = item(), row = rt.h(p, 'div', 0, 0, 0);
        if (i === 13) return rt.h(row, 'a', 0, { href: '#thirteen', 'data-testid': 'link-13' }, 'Number thirteen');
        const value = (type, kind, name) => {
          const attrs = { 'data-exact-on': kind, 'data-testid': `${name}-${i}` };
          if (type) attrs.type = type;
          if (i === 14) attrs.value = 'fresh';
          rt.on(rt.h(row, 'input', 0, attrs, 0), kind, value => heard.push(`${name} ${i} ${value}`), rt.onValue);
        };
        if (i === 5) return value('checkbox', 'change', 'check');
        if (i === 6) return value('range', 'input', 'range');
        if (i !== 7) {
          const button = rt.h(row, 'button', 0, { 'data-exact-on': 'press', 'data-testid': i === 2 ? 'delete-2' : `pick-${i}` }, i === 2 ? 'Apply' : `Pick ${i}`);
          rt.controlSite(button, i === 2 ? 1 : 0);
          rt.on(button, 'press',
            ([shift, , , , x]) => heard.push(`${i === 2 ? 'delete' : 'pick'} ${i}${shift ? ' shift' : ''}${x > 0 ? ' at' : ''}`), rt.onPress);
        }
        value(0, 'input', 'field');
        if (i === 3 || i === 7) rt.h(row, 'b', 0, 0, 0);
      }, 1));
    } finally {
      performance.now = now;
      Object.defineProperty(globalThis, 'scheduler', { value: scheduler, configurable: true });
    }
  };
  // The driver's own `click` and `tap` act again when their target leaves the document under them, so these press at
  // a point.
  const center = async (on, name) => { const box = await on.getByTestId(name).boundingBox(); return [box.x + box.width / 2, box.y + box.height / 2]; };
  const state = (on = page) => on.evaluate(() => state());
  await page.evaluate(render);
  // The pointer rests on a waiting row as the runtime starts.
  await page.mouse.move(...await center(page, 'pick-10'));
  await page.evaluate(mount);
  // The retained field keeps the reader's edit and selection. The row under the pointer is built afresh at boot.
  expect(await state()).toEqual({ heard: ['pick 3', 'field 3 early'], afresh: [2, 10], dropped: ['document: an early click was dropped (its control could not be matched)'], focus: 'field-3' });
  expect(await page.getByTestId('field-3').evaluate(e => [e.value, e.selectionStart, e.selectionEnd])).toEqual(['early', 1, 3]);
  // A key in the retained field edits the selection.
  await page.keyboard.press('k');
  expect(await state()).toMatchObject({ heard: ['beforeinput field-3 k', 'field 3 ekly'], focus: 'field-3' });
  // A press with no move before it finds the new button.
  await page.mouse.down();
  await page.mouse.up();
  expect(await state()).toMatchObject({ heard: ['pick 10 at'], afresh: [2, 10] });
  // A row that is the plan's projection is adopted in place.
  await page.getByTestId('pick-1').click();
  expect(await state()).toMatchObject({ heard: ['pick 1 at'], afresh: [2, 10] });
  // The pointer reaching a row builds it afresh, so the press is the browser's own on the new button, with its keys.
  await page.keyboard.down('Shift');
  await page.mouse.click(...await center(page, 'pick-4'));
  await page.keyboard.up('Shift');
  expect(await state()).toMatchObject({ heard: ['pick 4 shift at'], afresh: [2, 4, 10] });
  // Shift let go while the button is held changes nothing but the click's keys.
  await page.mouse.move(...await center(page, 'pick-11'));
  await page.keyboard.down('Shift');
  await page.mouse.down();
  await page.keyboard.up('Shift');
  await page.mouse.up();
  expect(await state()).toMatchObject({ heard: ['pick 11 at'], afresh: [2, 4, 10, 11] });
  // A box is checked and a slider dragged as on any row.
  await page.mouse.click(...await center(page, 'check-5'));
  expect(await state()).toMatchObject({ heard: ['check 5 true'], afresh: [2, 4, 5, 10, 11] });
  const slider = await page.getByTestId('range-6').boundingBox();
  await page.mouse.move(slider.x + 4, slider.y + slider.height / 2);
  await page.mouse.down();
  for (const x of [40, 80, 120]) await page.mouse.move(slider.x + x, slider.y + slider.height / 2);
  await page.mouse.up();
  const dragged = await state();
  expect(dragged.heard.length).toBeGreaterThan(1);
  expect(dragged.heard.every(line => line.startsWith('range 6 '))).toBe(true);
  // One Tab reaches the replacement field and the list hears the focus arrive once.
  await page.getByTestId('range-6').focus();
  await page.keyboard.press('Tab');
  expect(await state()).toMatchObject({ heard: ['focusin field-7'], afresh: [2, 4, 5, 6, 7, 10, 11], focus: 'field-7' });
  // An act with no pointer or focus before it is lost on a row built afresh, and the journal says so.
  await page.getByTestId('pick-9').evaluate(e => e.click());
  await page.getByTestId('field-12').evaluate(e => e.dispatchEvent(new Event('input', { bubbles: true })));
  await page.getByTestId('link-13').evaluate(e => e.click());
  expect(await state()).toMatchObject({ heard: [], afresh: [2, 4, 5, 6, 7, 9, 10, 11, 12, 13], dropped: ['document: an early click was dropped (its control could not be matched)',
    'document: a click was dropped (its row was built afresh)', 'document: an input was dropped (its row was built afresh)', 'document: a click was dropped (its row was built afresh)'] });
  expect(new URL(page.url()).hash).toBe('');
  const keys = await browser.newPage();
  await keys.goto(page.url());
  await keys.evaluate(render);
  await keys.getByTestId('field-14').evaluate(e => {
    e.value = 'draft';
    e.focus();
    e.setSelectionRange(1, 3, 'backward');
  });
  await keys.evaluate(mount, [['input', 'field-14']]);
  expect(await state(keys)).toEqual({ heard: [], afresh: [14], focus: 'field-14',
    dropped: ['document: an early input was dropped (its control could not be matched)'] });
  expect(await keys.getByTestId('field-14').evaluate(e => [e.value, e.selectionStart, e.selectionEnd, e.selectionDirection]))
    .toEqual(['fresh', 1, 3, 'backward']);
  await keys.keyboard.press(TAB[engine]);
  expect(await state(keys)).toMatchObject({ heard: [], afresh: [14, 15], focus: 'pick-15' });
  await keys.keyboard.press('Enter');
  // WebKit puts the keyboard click at the button's center.
  expect(await state(keys)).toMatchObject({ heard: [engine === 'webkit' ? 'pick 15 at' : 'pick 15'], focus: 'pick-15' });
  const changed = await browser.newPage();
  await changed.goto(page.url());
  await changed.evaluate(render);
  await changed.evaluate(mount, []);
  await changed.getByTestId('archive-2').evaluate(e => e.focus());
  expect(await state(changed)).toMatchObject({ heard: [], afresh: [2], focus: null,
    dropped: ['document: a focus was dropped (its row was built afresh)'] });
  await changed.getByTestId('link-13').evaluate(e => e.focus());
  expect(await state(changed)).toMatchObject({ heard: [], afresh: [2, 13], focus: 'link-13',
    dropped: ['document: a focus was dropped (its row was built afresh)'] });
  // A finger's tap is the new button's.
  const touch = await browser.newPage({ hasTouch: true });
  await touch.goto(page.url());
  await touch.evaluate(render);
  await touch.evaluate(mount);
  await state(touch);
  await touch.touchscreen.tap(...await center(touch, 'pick-8'));
  expect(await state(touch)).toMatchObject({ heard: ['pick 8 at'], afresh: [2, 8] });
}, engine), 30000);

// expo/exact#543: a box whose transform changes frame after frame is its own compositor layer while it changes, and
// is not once the transform has held for 200 ms; one change, or another property's, promotes nothing.
test('a box whose transform changes every frame is promoted while it changes', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const { css } = await import('/host/web-js/rt.js');
    const box = document.getElementById('exact-root').appendChild(document.createElement('div'));
    const frame = () => new Promise(ok => requestAnimationFrame(() => ok()));
    const hint = () => box.style.getPropertyValue('will-change').split(', ').sort().join(', ');
    css(box, 'scale', '', 1.5);
    await frame();
    css(box, 'width', 'px', 10);
    await frame();
    css(box, 'width', 'px', 20);
    const once = hint();
    for (let i = 0; i < 4; i++) {
      await frame();
      css(box, 'scale', '', 1.5 + i / 10);
      css(box, 'translate', '', `${i}px 0px`);
    }
    const moving = hint();
    await new Promise(ok => setTimeout(ok, 120));
    const held = hint();
    await new Promise(ok => setTimeout(ok, 200));
    return { once, moving, held, settled: hint() };
  });
  expect(result).toEqual({ once: '', moving: 'scale, translate', held: 'scale, translate', settled: '' });
}), 60_000);

test('owned checkpoint answers with colliding paths take linear work in page order', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { keptOwned } = await import('/host/web-js/each.js');
    const path = '0=s:a/1=s:b/1=s:c', other = '0=s:other';
    let visits = 0, argumentReads = 0;
    const answers = Array.from({ length: 128 }, (_, i) => [[i], `answer ${i}`, false, false, path]);
    const candidates = new Proxy(answers.map((_, i) => i), {
      get(target, key, receiver) {
        if (/^\d+$/.test(String(key))) visits++;
        return Reflect.get(target, key, receiver);
      },
    });
    const kept = { source: 'mirror', answers, next: 0, byPath: new Map([[path, candidates]]) };
    rt.checkpoint().kept = new Map([['answer', kept]]);
    const read = (i, at = path) => keptOwned('answer', 'mirror', () => { argumentReads++; return [i]; }, 's', at)?.[1] ?? null;
    const values = [];
    let reordered, wrongPath, moved, missing, typed, orderedVisits, orderedReads, missingReads;
    rt.mount(() => {
      for (let i = 0; i < answers.length; i++) values.push(read(i));
      orderedVisits = visits;
      orderedReads = argumentReads;
      // The cursor can point at another instance, even when its arguments match.
      answers.push([[0], 'other instance', false, false, other]);
      kept.byPath.set(other, [128]);
      wrongPath = read(0);
      reordered = read(100);
      moved = read(128);
      const beforeMissing = argumentReads;
      missing = read(0, 'absent');
      missingReads = argumentReads - beforeMissing;
      kept.next = answers.length;
      candidates.push(answers.length, answers.length + 1);
      answers.push([[7], 42, false, false, path], [[7], 'typed answer', false, false, path]);
      typed = read(7);
    });
    return { values, visits: orderedVisits, argumentReads: orderedReads, wrongPath, reordered, moved, missing, missingReads, typed };
  });
  expect(result.values).toEqual(Array.from({ length: 128 }, (_, i) => `answer ${i}`));
  expect(result.argumentReads).toBe(128);
  expect(result.visits).toBeLessThanOrEqual(128);
  expect(result.wrongPath).toBe('answer 0');
  expect(result.reordered).toBe('answer 100');
  expect(result.moved).toBeNull();
  expect(result.missing).toBeNull();
  expect(result.missingReads).toBe(0);
  expect(result.typed).toBe('typed answer');
}));

// A head's node is an empty comment at its place (mount.js `hd`): a sheet's rule that counts children does not count
// it, and the agent's tree has its `Head` node there, as the runner's has, with an id, a zero box and no view, so
// `perf` of that id is refused as a target that matches no view is.
test("a head's place is no child to the sheet, and the agent's Head node with no view", () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js'), { install } = await import('/host/web-js/agent.js');
    rt.clock.agent = true;
    const title = rt.sig('one');
    let column;
    rt.mount(root => {
      column = rt.h(root, 'div', 0, { 'data-testid': 'column' }, 0);
      rt.hd(column, { headTitle: () => title() });
      rt.h(column, 'header', 0, { 'data-testid': 'bar' }, 'Bar');
    });
    const exact = globalThis.exact;
    Object.assign(exact, { clock: rt.clock, After: rt.After, views: rt.Views, viewId: rt.viewId, resources: rt.Resources, mutations: rt.Mutations, state: [[], [], []] });
    install(exact);
    const tree = await exact.agentSettled({ op: 'tree' }), head = tree.nodes.find(n => n.type === 'Head');
    const layout = await exact.agentSettled({ op: 'layout' });
    const perf = await exact.agentSettled({ op: 'perf', target: head.id }).catch(e => ({ threw: String(e) }));
    rt.commit(() => rt.W(title, 'two'));
    return { nodes: tree.nodes.map(n => [n.depth, n.type, n.props.testId ?? null, n.children.length]),
      box: layout.nodes.find(n => n.id === head.id), id: head.id, view: rt.Views.has(head.id), perf: perf.threw ?? perf.error,
      place: [...column.childNodes].map(n => n.nodeType), first: column.querySelector('header').matches(':first-child'), title: rt.Head.headTitle };
  });
  expect(result).toEqual({ nodes: [[0, 'View', 'column', 2], [1, 'Head', null, 0], [1, 'View', 'bar', 0]],
    box: { id: result.id, x: 0, y: 0, w: 0, h: 0 }, id: expect.any(Number), view: false, perf: `no view matches ${result.id}`,
    place: [8, 1], first: true, title: 'two' });
}));

engineTest.chromium('the agent tree reports bottom toolbar placement and computed visibility', () => fixture(async page => {
  const rows = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js'), { install } = await import('/host/web-js/agent.js');
    rt.clock.agent = true;
    rt.mount(root => {
      const wrapper = rt.h(root, 'div', 0, {}, 0);
      wrapper.style.visibility = 'hidden';
      const row = { role: 'toolbar', 'data-toolbarplacement': 'bottom' };
      rt.h(wrapper, 'div', 0, { ...row, 'data-testid': 'hidden' }, 0);
      const shown = rt.h(wrapper, 'div', 0, { ...row, 'data-testid': 'shown' }, 0);
      shown.style.visibility = 'visible';
      const absent = rt.h(wrapper, 'div', 0, { ...row, 'data-testid': 'absent' }, 0);
      absent.style.display = 'none';
    });
    const exact = globalThis.exact;
    Object.assign(exact, { clock: rt.clock, After: rt.After, views: rt.Views, viewId: rt.viewId,
      resources: rt.Resources, mutations: rt.Mutations, state: [[], [], []] });
    install(exact);
    const { nodes } = await exact.agentSettled({ op: 'tree' });
    return nodes.filter(n => n.props.testId).map(({ props, style }) =>
      [props.testId, props.toolbarPlacement, style?.display?.value, style?.visibility?.value]);
  });
  expect(rows).toEqual([
    ['hidden', 'bottom', 'block', 'hidden'], ['shown', 'bottom', 'block', 'visible'], ['absent', 'bottom', 'none', 'hidden'],
  ]);
}));

test('keyed reveal refusals are observable on a page without virtualized lists', () => fixture(async page => {
  const result = await page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js'), { install } = await import('/host/web-js/agent.js');
    let port;
    rt.mount(root => {
      port = rt.h(root, 'div', 0, {}, 0);
      port.style.cssText = 'height:40px;overflow:auto';
      rt.h(port, 'div', 0, {}, 0).style.height = '300px';
      rt.h(port, 'div', 0, { id: 'strip' }, 'Ordinary target');
    });
    const exact = globalThis.exact;
    Object.assign(exact, { clock: rt.clock, After: rt.After, views: rt.Views, viewId: rt.viewId,
      resources: rt.Resources, mutations: rt.Mutations, state: [[], [], []] });
    install(exact);
    for (const [row, offset] of [[null, null], [80, null], [80, Infinity]]) {
      rt.Hosts.scrollIntoView('strip', 1, 'start', 'nearest', 'auto', row, offset);
    }
    const state = await exact.agentSettled({ op: 'state' });
    return { offset: port.scrollTop, lists: !!exact.lists, refusals: state.scrollIntoView,
      journal: rt.journal.filter(line => line.startsWith('scrollIntoView strip refused:')) };
  });
  const reasons = ['no virtualized list has id strip', 'no virtualized list holds a row keyed n:80',
    'offset must be a finite number of CSS pixels'];
  expect(result).toEqual({ offset: 0, lists: false,
    refusals: reasons.map(why => ({ list: 'strip', status: 'refused: ' + why })),
    journal: reasons.map(why => 'scrollIntoView strip refused: ' + why) });
}));

test.each(['id', 'subject', 'key'])('a nested reveal routes %s traps through tree evaluation', binding => fixture(async (page, _browser, errors) => {
  const result = await page.evaluate(async binding => {
    const rt = await import('/host/web-js/rt.js');
    const { vl } = await import('/host/web-js/list.js');
    const { tg, Trap } = await import('/host/web-js/budget.js');
    const { queues } = await import('/host/web-js/schedule.js');
    rt.clock.agent = true;
    const mutation = rt.mut('saved', rt.sig(null), [], undefined, 1);
    queues([]);
    const trap = () => { throw new Trap('IterationLimit', 1); };
    const items = Array.from({ length: 100 }, (_, i) => i);
    let port, mounted = false;
    rt.mount(root => {
      port = rt.h(root, 'div', 0, {}, 0);
      port.style.cssText = 'height:100px;overflow:auto';
      vl(port, () => items, n => n(), (p, n) => {
        if (n() === 80) mounted = true;
        rt.h(p, 'div', 0, {}, 'row').style.height = '20px';
      }, { ph: [100], pw: [], est: 20, reveal: (_item, _index, id, inspect) => {
        const actual = binding === 'id' ? tg({}, 1, 'id', trap)() : 'inner';
        if (actual === id) return inspect(binding === 'subject' ? trap : () => [0], binding === 'key' ? trap : n => n());
      } });
    });
    mutation.wait.push(['save', [], rt.Origin.cause()]);
    mutation.next = 100;
    const reveal = rt.act(() => rt.C('scrollIntoView', ['inner', 0, 'start', 'nearest', 'instant', 80, null]),
      [], 0, [], 'reveal');
    reveal();
    if (binding === 'id') reveal();
    const next = rt.sig(false);
    rt.commit(() => rt.W(next, true));
    return { mounted, offset: port.scrollTop, continued: next(), waiting: mutation.wait.length, armed: Number.isFinite(mutation.next),
      forgot: rt.journal.filter(line => line.endsWith('forgot 1 waiting send (saved)')).length,
      refused: rt.journal.some(line => line.startsWith('scrollIntoView inner refused:')),
      poisoned: rt.journal.some(line => /poisoned \(reveal\): .*IterationLimit/.test(line)) };
  }, binding);
  expect(result).toEqual({ mounted: false, offset: 0, continued: binding === 'id',
    waiting: binding === 'id' ? 1 : 0, armed: binding === 'id', forgot: binding === 'id' ? 0 : 1,
    refused: binding === 'id', poisoned: binding !== 'id' });
  expect(errors).toEqual(binding === 'id' ? [] : [expect.stringMatching(/poisoned \(reveal\): .*IterationLimit/)]);
}, 'chromium', { dev: true }));
