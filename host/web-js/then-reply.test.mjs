// Reply-taking `then` continuations on the JS web target (LLP 1016.001 D2):
// rollback preservation, focus-command delivery order, two-reply coalescing,
// queue delivery and occupancy, owned child cleanup, and the reporter's shared
// `captureAckError(r: Ack)` driven end to end through `scripts/agent.mjs web`.
import { afterAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { stageRuntime } from '../web/tests/stand-ins.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webCompiler } from './module.mjs';

const root = mkdtempSync(resolve(tmpdir(), 'exact-then-reply-'));
afterAll(() => rmSync(root, { recursive: true, force: true }));

const REAL = [
  'rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js',
  'strings.js', 'request-send.js', 'presence-bindings.js', 'rows.js', 'uploads.js', 'held.js',
  'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js',
  'shape.js', 'resource-inspection.js', 'rt-link.js', 'each.js', 'commands.js',
];

const STATED = {
  'navigation.js': {
    testNodes: 'new Map()',
    liveById: 'id => testNodes.get(id) ?? null',
  },
};

let seq = 0;
async function makeRuntime(withShared = false) {
  const dir = resolve(root, `rt-${++seq}`);
  mkdirSync(dir);
  stageRuntime(dir, withShared ? [...REAL, 'shared.js', 'focus.js'] : REAL, STATED);
  if (withShared) {
    const pieces = pathToFileURL(resolve(dir, 'pieces.js')).href;
    appendFileSync(resolve(dir, 'pieces.js'), '\nexport const installSharedForTest = module => { Sh = installShared(module); };\n');
    const shared = await import(pathToFileURL(resolve(dir, 'shared.js')).href);
    (await import(pieces)).installSharedForTest({ ...shared, commit: tail => tail() });
  }
  const rt = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
  const nav = await import(pathToFileURL(resolve(dir, 'navigation.js')).href);
  const cmds = await import(pathToFileURL(resolve(dir, 'commands.js')).href);
  rt.clock.agent = true;
  rt.clock.now = 0;
  return { rt, nav, cmds };
}

test('a refused commit after an armed then leaves its captured reply intact', async () => {
  const { rt } = await makeRuntime();
  const { sig, mut, act, M, W, commit, advance, data, Origin, Refusal } = rt;
  data.answer = (source, args) => (source === 'bad' ? { v: ['wrong'] } : { v: [args[0]] });

  const slot = sig(null, '?{n}');
  const badSlot = sig(null, '?{n}');
  const seen = [];
  const seenCauses = [];
  let refuseThen = false;
  const m = mut('ack', slot, [], '{n}', 0, 1);
  const bad = mut('bad', badSlot, [], '{n}');
  m.then = act(r => {
    seen.push(r);
    seenCauses.push(Origin.cause());
    if (refuseThen) throw new Refusal('then refused');
  }, ['{n}']);

  // Parameterless mutation never retains its reply.
  const plainSlot = sig(null, '?{n}');
  const plainSeen = [];
  const plain = mut('plain', plainSlot, [], '{n}');
  plain.then = act(() => { plainSeen.push(plainSlot()); });

  const armedCause = Origin.person(true);
  const otherCause = Origin.none();
  expect(Origin.as(armedCause, () => commit(() => { M(m, 'ack', [7]); M(plain, 'ack', [3]); }))).toBe(true);
  expect(m.due).toBe(0);
  expect(m.thenCause).toBe(armedCause);
  expect(m.reply).toEqual([7]);
  expect(plain.due).toBe(0);
  expect(plain.reply).toBeUndefined();

  // 1. A refusal after `m.send` already wrote `[99]` and pushed to `Landed` rolls back `slot` and keeps `[7]`.
  expect(Origin.as(otherCause, () => commit(() => {
    M(m, 'ack', [99]);
    M(bad, 'bad', []);
  }))).toBe(false);
  expect(m.due).toBe(0);
  expect(m.thenCause).toBe(armedCause);
  expect(m.reply).toEqual([7]);
  expect(slot()).toEqual([7]);

  // 2. A refusal after `due`, `thenCause`, and `reply` themselves have changed restores all three from the checkpoint.
  expect(Origin.as(otherCause, () => commit(() => {
    m.due = 55;
    m.thenCause = otherCause;
    m.reply = [99];
    W(slot, null);
    throw new Refusal('rollback after continuation mutation');
  }))).toBe(false);
  expect(m.due).toBe(0);
  expect(m.thenCause).toBe(armedCause);
  expect(m.reply).toEqual([7]);
  expect(slot()).toEqual([7]);

  // Advancing delivers the preserved reply exactly once under its original cause and clears m.reply.
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual([[7]]);
  expect(seenCauses).toEqual([armedCause]);
  expect(plainSeen).toEqual([[3]]);
  expect(m.due).toBe(Infinity);
  expect(m.reply).toBeUndefined();

  // When `then` itself refuses, its reply is dropped and not retried.
  refuseThen = true;
  expect(commit(() => { M(m, 'ack', [8]); })).toBe(true);
  expect(m.reply).toEqual([8]);
  expect(typeof advance(0, false)).toBe('string');
  expect(m.due).toBe(Infinity);
  expect(m.reply).toBeUndefined();
  refuseThen = false;
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual([[7], [8]]);
});

test('a button sending 1 and calling focus("field") whose focus handler sends 2 delivers 1 then 2', async () => {
  const { rt, nav, cmds } = await makeRuntime();
  const { sig, mut, act, M, C, on, useCommands, advance, data } = rt;
  useCommands({ focus: cmds.focus });
  data.answer = (_source, args) => ({ v: args[0] });

  const slot = sig(null, '?n');
  const seen = [];
  const m = mut('quick', slot, [], 'n', 0, 1);
  m.then = act(n => { seen.push(n); }, ['n']);

  const listeners = Object.create(null);
  const field = {
    localName: 'input',
    type: 'text',
    isConnected: true,
    addEventListener(type, fn) { (listeners[type] ??= []).push(fn); },
    removeEventListener() {},
    focus() { for (const fn of listeners.focus ?? []) fn({ type: 'focus', target: this }); },
  };
  nav.testNodes.set('field', field);

  const onFocus = act(() => { M(m, 'send', [2]); });
  on(field, 'focus', onFocus);

  const press = act(() => {
    M(m, 'send', [1]);
    C('focus', ['field']);
  });

  expect(press()).toBe(true);
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual([1, 2]);
  expect(m.reply).toBeUndefined();
});

test('two replies admitted before one advance coalesce to the second, even after clearing or null option', async () => {
  const { rt } = await makeRuntime();
  const { sig, mut, act, M, W, commit, advance, data } = rt;

  // Synchronous two-reply coalescing + slot cleared before advance.
  data.answer = (_source, args) => ({ v: args[0] });
  const slot = sig(null, '?{n}');
  const seen = [];
  const m = mut('sync', slot, [], '{n}', 0, 1);
  m.then = act(r => { seen.push(r); }, ['{n}']);

  expect(commit(() => { M(m, 'ack', [[10]]); })).toBe(true);
  expect(commit(() => { M(m, 'ack', [[20]]); W(slot, null); })).toBe(true);
  expect(slot()).toBeNull();
  expect(m.due).toBe(0);
  expect(m.reply).toEqual([20]);
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual([[20]]);
  expect(m.reply).toBeUndefined();

  // Async two-reply coalescing: two promises resolve before one advance.
  const resolvers = [];
  data.answer = () => new Promise(resolve => resolvers.push(resolve));
  const asyncSlot = sig(null, '?{n}');
  const asyncSeen = [];
  const am = mut('async', asyncSlot, [], '{n}', 0, 1);
  am.then = act(r => { asyncSeen.push(r); }, ['{n}']);

  expect(commit(() => { M(am, 'later', []); })).toBe(true);
  resolvers.shift()([31]);
  await Promise.resolve();
  await Promise.resolve();
  expect(commit(() => { M(am, 'later', []); })).toBe(true);
  resolvers.shift()([32]);
  await Promise.resolve();
  await Promise.resolve();
  expect(am.reply).toEqual([32]);
  expect(advance(0, false)).toBe(false);
  expect(asyncSeen).toEqual([[32]]);
  expect(am.reply).toBeUndefined();

  // An option<string> reply of `none` (`null`) is passed as `null`, not skipped.
  data.answer = (_source, args) => ({ v: args[0] });
  const optSlot = sig(null, '??s');
  const optSeen = [];
  const om = mut('opt', optSlot, [], '?s', 0, 1);
  om.then = act(v => { optSeen.push(v); }, ['?s']);

  expect(commit(() => { M(om, 'opt', [null]); })).toBe(true);
  expect(om.reply).toBeNull();
  expect(advance(0, false)).toBe(false);
  expect(optSeen).toEqual([null]);
  expect(om.reply).toBeUndefined();
});

test('a queue of three delivers each reply in order and blocks re-entrant queue jumps during then selection', async () => {
  const { rt } = await makeRuntime();
  const { sig, mut, act, M, commit, advance, queues, Clocked, Origin, data } = rt;
  data.answer = (_source, args) => ({ v: args[0] });

  const slot = sig(null, '?n');
  const seen = [];
  const causes = [];
  const m = mut('q', slot, [], 'n', 1, 1);
  m.then = act(n => { seen.push(n); causes.push(Origin.cause()); }, ['n']);
  queues([[() => slot()]]);

  // A Clocked observer that triggers a commit and sends a 4th item while the first `then` is selected
  // must not arm `m.next` ahead of `then(10)` or jump ahead of queued sends.
  let poked = false;
  const firstCause = Origin.person(true);
  const observerCause = Origin.none();
  Clocked.push(() => {
    if (!poked && m.running != null) {
      poked = true;
      Origin.as(observerCause, () => commit(() => { M(m, 'q', [40]); }, 'clocked-send'));
      expect(m.next).toBe(Infinity);
    }
  });

  expect(Origin.as(firstCause, () => commit(() => {
    M(m, 'q', [10]);
    M(m, 'q', [20]);
    M(m, 'q', [30]);
  }))).toBe(true);
  expect(advance(0, false)).toBe(false);
  expect(poked).toBe(true);
  expect(seen).toEqual([10, 20, 30, 40]);
  expect(causes[0]).toBe(firstCause);
  expect(m.due).toBe(Infinity);
  expect(m.next).toBe(Infinity);
  expect(m.reply).toBeUndefined();
  expect(m.running).toBeNull();
  expect(m.arming).toBeFalsy();

  // A Clocked observer re-arming a newest-wins mutation under another origin after selection
  // must not overwrite the selected `then`'s captured origin.
  const nwSlot = sig(null, '?n');
  const nwRuns = [];
  const nw = mut('nw', nwSlot, [], 'n', 0, 1);
  nw.then = act(n => { nwRuns.push([n, Origin.cause()]); }, ['n']);
  let rearmed = false;
  Clocked.push(() => {
    if (!rearmed && nw.due === Infinity && nwSlot() === 1) {
      rearmed = true;
      Origin.as(observerCause, () => commit(() => { M(nw, 'nw', [2]); }, 'rearm'));
    }
  });
  expect(Origin.as(firstCause, () => commit(() => { M(nw, 'nw', [1]); }))).toBe(true);
  expect(advance(0, false)).toBe(false);
  expect(nwRuns).toEqual([[1, firstCause], [2, observerCause]]);
});

test('a queued answer occupies its mutation while its tree publishes synchronously', async () => {
  const { rt } = await makeRuntime();
  const trace = [];
  rt.data.answer = (_source, [n]) => { trace.push('send:' + n); return { v: n }; };
  const slot = rt.sig(null, '?n');
  const m = rt.mut('q', slot, [], 'n', 1, 1);
  m.then = rt.act(n => { trace.push('then:' + n); }, ['n']);
  rt.queues([[() => slot()]]);
  // A tree update can dispatch a load handler before the answer's commit returns.
  rt.Before.push(() => {
    if (slot() !== 1) return;
    rt.Before.pop();
    rt.commit(() => rt.M(m, 'q', [2]), 'load');
  });
  expect(rt.commit(() => rt.M(m, 'q', [1]))).toBe(true);
  expect(rt.advance(0, false)).toBe(false);
  expect(trace).toEqual(['send:1', 'then:1', 'send:2', 'then:2']);
});

test('focus-triggered advances share the outer advance’s firing limit', async () => {
  const { rt, nav, cmds } = await makeRuntime();
  rt.useCommands({ focus: cmds.focus });
  rt.data.answer = (_source, [n]) => ({ v: n });
  const a = rt.mut('a', rt.sig(null, '?n'), [], 'n', 0, 1);
  const b = rt.mut('b', rt.sig(null, '?n'), [], 'n', 0, 1);
  let fired = 0, focus;
  const field = {
    localName: 'input', type: 'text', isConnected: true,
    addEventListener(_type, f) { focus = f; },
    focus() { focus({ type: 'focus', target: this }); },
  };
  nav.testNodes.set('field', field);
  rt.on(field, 'focus', rt.act(() => {}), rt.onFocus);
  a.then = rt.act(n => {
    fired++;
    rt.M(b, 'b', [n]);
    if (n === 1) rt.C('focus', ['field']);
  }, ['n']);
  b.then = rt.act(n => { fired++; if (n < 2050) rt.M(a, 'a', [n + 1]); }, ['n']);

  expect(rt.commit(() => rt.M(a, 'a', [1]))).toBe(true);
  expect(rt.advance(0, false)).toContain('TIMER_FIRE_LIMIT');
  expect(fired).toBe(4096);
  expect(rt.advance(0, false)).toBe(false);
  expect(fired).toBe(4100);
});

test('an ended child instance clears m.reply and never runs then, while a live child passes rows, props, and reply', async () => {
  const { rt } = await makeRuntime();
  const { sig, mut, ownedMut, ownMut, act, scope, end, M, W, commit, advance, data, Refusal } = rt;
  data.answer = (_source, args) => ({ v: args[0] });

  const stub = ownedMut('saved#0');
  const seen = [];
  const onSaved = act((rows, tag, reply) => {
    seen.push(`${tag}/${rows.label()}:${reply[0]}`);
  }, ['s', '{n}'], 1);

  const makeChild = (tag, labelText) => {
    let rows, childMut;
    const s = scope(() => {
      rows = { label: sig(labelText, 's'), slot: sig(null, '?{n}') };
      childMut = ownMut(
        stub,
        name => mut(name, rows.slot, [], '{n}', 0, 1),
        onSaved.t(() => [rows, tag]),
      );
    });
    return { s, rows, m: childMut };
  };

  // Live child receives [rows, capturedProp, reply] even after slot cleared, and survives a refused commit.
  const live = makeChild('live', 'p');
  expect(commit(() => { M(live.m, 'save', [[4]]); W(live.rows.slot, null); })).toBe(true);
  expect(live.m.reply).toEqual([4]);
  expect(commit(() => { throw new Refusal('refused exit'); })).toBe(false);
  expect(live.m.reply).toEqual([4]);
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual(['live/p:4']);
  expect(live.m.reply).toBeUndefined();

  // Child ended in a later commit before advance clears m.reply and never runs then.
  const later = makeChild('later', 'q');
  expect(commit(() => { M(later.m, 'save', [[5]]); })).toBe(true);
  expect(later.m.due).toBe(0);
  expect(later.m.reply).toEqual([5]);
  end(later.s);
  expect(later.m.gone).toBe(true);
  expect(later.m.due).toBe(Infinity);
  expect(later.m.reply).toBeUndefined();
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual(['live/p:4']);

  // Child ended during flush of the same commit that answered synchronously never arms m.reply or runs then.
  const same = makeChild('same', 'r');
  const show = sig(true, 'b');
  rt.effect(() => { if (!show()) end(same.s); });
  expect(commit(() => { M(same.m, 'save', [[6]]); W(show, false); })).toBe(true);
  expect(same.m.gone).toBe(true);
  expect(same.m.due).toBe(Infinity);
  expect(same.m.reply).toBeUndefined();
  expect(advance(0, false)).toBe(false);
  expect(seen).toEqual(['live/p:4']);
});

const repo = resolve(import.meta.dir, '../..');
const chromeTest = need('chrome', chromium().unavailable);

async function inChrome(run) {
  let browser, server;
  try {
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      fetch(req) {
        const path = new URL(req.url).pathname;
        if (path === '/favicon.ico') return new Response(null, { status: 204 });
        if (path === '/')
          return new Response('<!doctype html><div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
        if (path.endsWith('/names.js'))
          return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
        const local = path.startsWith('/host/') ? resolve(repo, '.' + path) : resolve(repo, 'host', path.slice(1));
        const file = existsSync(local) ? local : resolve(repo, 'host/web-js', path.split('/').pop());
        const actual = existsSync(file) ? file : resolve(repo, 'host/web', path.split('/').pop());
        return new Response(hostFixtureFile(actual), { headers: { 'content-type': 'text/javascript' } });
      },
    });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.goto(new URL('?agent', server.url).href);
    return await run(page);
  } finally {
    await browser?.close();
    server?.stop(true);
  }
}

chromeTest('an answer publishing without a transition supersedes an older then before a load can drain it', async () => {
  const result = await inChrome(page => page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const doc = document.getElementById('exact-root');
    const seen = [];
    const slot = rt.sig(null, '?n');
    const m = rt.mut('latest', slot, [], 'n', 0, 1);
    m.then = rt.act(n => { seen.push(`then:${n}`); }, ['n']);
    rt.data.answer = (_source, [n]) => ({ v: n });
    rt.mount(() => {
      rt.effect(() => {
        if (slot() !== 2) return;
        const frame = document.createElement('iframe');
        rt.on(frame, 'load', rt.act(() => { seen.push(`load:${slot()}`); }));
        doc.append(frame);
      });
    });
    rt.commit(() => rt.M(m, 'latest', [1]));
    rt.commit(() => rt.M(m, 'latest', [2]));
    rt.advance(0, false);
    return seen;
  }));
  expect(result).toEqual(['load:2', 'then:2']);
});

chromeTest('alternating continuations deliver every focus without nesting clock advances on the browser stack', async () => {
  const errors = [];
  const result = await inChrome(async page => {
    page.on('pageerror', error => errors.push(error.message));
    return page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const cmds = await import('/host/web-js/commands.js');
      rt.useCommands({ focus: cmds.focus });
      rt.data.answer = (_source, [n]) => ({ v: n });
      const a = rt.mut('a', rt.sig(null, '?n'), [], 'n');
      const b = rt.mut('b', rt.sig(null, '?n'), [], 'n');
      let n = 0;
      const focused = [], disabled = rt.sig(false, 'b');
      rt.mount(root => {
        for (const id of ['a', 'b']) {
          const field = rt.h(root, 'input', 0, { id }, 0);
          rt.on(field, 'focus', rt.act(() => { focused.push(id); if (id === 'a' && !n) rt.W(disabled, true); }), rt.onFocus);
          if (id === 'b') rt.effect(() => { field.disabled = disabled(); });
        }
      });
      rt.every(0, rt.act(() => { rt.C('focus', ['a']); rt.C('focus', ['b']); }), true, 'focus commands');
      rt.advance(0, false);
      const firstFocus = document.activeElement?.id;
      rt.commit(() => rt.W(disabled, false));
      document.activeElement.blur();
      focused.length = 0;
      a.then = rt.act(() => { rt.M(b, 'b', [++n]); rt.C('focus', ['a']); });
      b.then = rt.act(() => { if (n < 50) { rt.M(a, 'a', [n]); rt.C('focus', ['b']); } });
      rt.commit(() => rt.M(a, 'a', [0]));
      return { firstFocus, result: rt.advance(0, false), n, focused };
    });
  });
  expect(errors).toEqual([]);
  expect(result).toEqual({ firstFocus: 'a', result: false, n: 50, focused: [...'ab'.repeat(49), 'a'] });
});

chromeTest('deferred view transitions preserve then priority for newest-wins and queued mutations', async () => {
  const result = await inChrome(page => page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const pieces = await import('/host/web-js/pieces.js');
    const cmds = await import('/host/web-js/commands.js');
    rt.clock.agent = true;
    rt.clock.now = 0;
    rt.useCommands({ startViewTransition: cmds.startViewTransition });
    const qLog = [], qSeen = [], nwLog = [], nwSeen = [], nwAt = [], selections = [];
    const draft = rt.sig('old', 's');
    let field;
    rt.data.answer = (source, args) => {
      (source === 'q' ? qLog : nwLog).push(`send:${args[0]}`);
      return { v: args[0] };
    };
    const qSlot = rt.sig(null, '?n');
    const q = rt.mut('q', qSlot, [], 'n', 1, 1);
    q.then = rt.act(n => { qSeen.push(n); qLog.push(`then:${n}`); }, ['n']);
    const nwSlot = rt.sig(null, '?n');
    const nw = rt.mut('nw', nwSlot, [], 'n', 0, 1);
    nw.then = rt.act(n => { nwSeen.push(n); nwAt.push(rt.clock.now); nwLog.push(`then:${n}`); }, ['n']);
    rt.queues([[() => qSlot()]]);
    rt.useShared();
    rt.mount(() => {
      const box = rt.h(document.getElementById('exact-root'), 'div', 0, 0, 'ok');
      rt.pr(box);
      field = rt.h(box, 'input', 0, { value: 'old' }, 0);
      rt.on(field, 'input', rt.act(value => rt.W(draft, value), ['s']), rt.onValue);
      rt.onSelect(field, rt.act(() => { selections.push(draft()); }));
    });
    await pieces.pieces();
    rt.clock.agent = true;
    rt.clock.now = 0;
    if (!pieces.Sh) throw new Error('shared.js did not load');

    // Hold each document.startViewTransition callback explicitly so the test exercises
    // the deferred window without wall-time polling.
    const held = [];
    document.startViewTransition = cb => {
      let done;
      const p = new Promise(r => { done = r; });
      held.push(() => { cb(); done(); });
      return { ready: p, updateCallbackDone: p, finished: p, skipTransition() { done(); } };
    };

    // 1. Queued mutation: send 1 starts a transition; competing timer send 2 and an explicit
    //    commit send 3 while held must wait behind then(1).
    rt.every(10, rt.act(() => { qLog.push('t1'); rt.M(q, 'q', [1]); rt.C('startViewTransition', []); }), true, 'qt1');
    rt.every(10, rt.act(() => { qLog.push('t2'); rt.M(q, 'q', [2]); }), true, 'qt2');
    rt.advance(10, false);
    const heldAfterQ = held.length;
    field.value = 'edited';
    field.dispatchEvent(new Event('input'));
    field.dispatchEvent(new Event('select'));
    const qLogBeforeExternal = [...qLog];
    rt.commit(() => { rt.M(q, 'q', [3]); }, 'q-ext');
    const qHeldState = {
      heldAfterQ,
      qLogBeforeExternal,
      qLogWhileHeld: [...qLog],
      qWaiting: q.wait.length,
      qSeenWhileHeld: [...qSeen],
    };
    held.shift()?.();
    rt.advance(10, false);
    await Promise.resolve();

    // 2. Newest-wins mutation: two timers due at 20 ms, first starts a transition; advance(100)
    //    must stop at 20 ms so then(1) runs at 20 ms before task2 sends 2.
    rt.every(10, rt.act(() => { nwLog.push('task1'); rt.M(nw, 'nw', [1]); rt.C('startViewTransition', []); }), true, 'nwt1');
    rt.every(10, rt.act(() => { nwLog.push('task2'); rt.M(nw, 'nw', [2]); }), true, 'nwt2');
    rt.advance(100, false);
    const nwHeldState = {
      heldCount: held.length,
      clockWhileHeld: rt.clock.now,
      nwLogWhileHeld: [...nwLog],
      nwSeenWhileHeld: [...nwSeen],
    };
    held.shift()?.();
    rt.advance(100, false);

    return {
      qHeldState,
      qSeen,
      qLog,
      selections,
      qDone: !q.arming?.length && q.running == null && q.due === Infinity && q.reply === undefined,
      nwHeldState,
      nwSeen,
      nwAt,
      nwLog,
      clockEnd: rt.clock.now,
      nwDone: !nw.arming?.length && nw.due === Infinity && nw.reply === undefined,
    };
  }));
  expect(result).toEqual({
    qHeldState: {
      heldAfterQ: 1,
      qLogBeforeExternal: ['t1', 'send:1'],
      qLogWhileHeld: ['t1', 'send:1'],
      qWaiting: 1,
      qSeenWhileHeld: [],
    },
    qSeen: [1, 3, 2],
    selections: ['edited'],
    qLog: ['t1', 'send:1', 'then:1', 'send:3', 'then:3', 't2', 'send:2', 'then:2'],
    qDone: true,
    nwHeldState: {
      heldCount: 1,
      clockWhileHeld: 20,
      nwLogWhileHeld: ['task1', 'send:1'],
      nwSeenWhileHeld: [],
    },
    nwSeen: [1, 2],
    nwAt: [20, 20],
    nwLog: ['task1', 'send:1', 'then:1', 'task2', 'send:2', 'then:2'],
    clockEnd: 100,
    nwDone: true,
  });
}, 60_000);

chromeTest('focus blur during flush or route projection keeps FIFO order and fresh replies', async () => {
  const result = await inChrome(page => page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const docScroll = await import('/host/web-js/document-scroll.js');
    const cmds = await import('/host/web-js/commands.js');
    const nav = await import('/host/web/navigation.js');
    docScroll.installDocumentScroll();
    rt.useCommands({ focus: cmds.focus });
    const log = [], seen = [], qLog = [], qSeen = [], focusOrder = [], routeLog = [], routeSeen = [];
    rt.data.answer = (source, args) => {
      const target = source === 'q' ? qLog : source === 'r' ? routeLog : log;
      target.push(`send:${args[0]}`);
      return { v: args[0] };
    };
    const slot = rt.sig(null, '?n'), qSlot = rt.sig(null, '?n'), rSlot = rt.sig(null, '?n');
    const disabled1 = rt.sig(false, 'b'), disabled2 = rt.sig(false, 'b'), disabledA = rt.sig(false, 'b');
    const routeKey = rt.sig('r1', 's');
    const m = rt.mut('m', slot, [], 'n', 0, 1);
    m.then = rt.act(n => { seen.push(n); log.push(`then:${n}`); }, ['n']);
    const q = rt.mut('q', qSlot, [], 'n', 1, 1);
    q.then = rt.act(n => { qSeen.push(n); qLog.push(`then:${n}`); }, ['n']);
    const rm = rt.mut('r', rSlot, [], 'n', 0, 1);
    rm.then = rt.act(n => { routeSeen.push(n); routeLog.push(`then:${n}`); }, ['n']);
    rt.queues([[() => qSlot()]]);
    rt.clock.agent = true;
    rt.clock.now = 0;
    let inp1, inp2, fieldA, fieldB, routeField;
    let ancestorFocused = false;
    rt.mount(() => {
      const root = document.getElementById('exact-root');
      inp1 = rt.h(root, 'input', 0, { id: 'f1' }, 0);
      rt.P(inp1, 'disabled', () => (disabled1() ? 'true' : 'false'));
      rt.on(inp1, 'blur', rt.act(() => { log.push('blur'); rt.M(m, 'm', [2]); }), rt.onFocus);
      inp2 = rt.h(root, 'input', 0, { id: 'f2' }, 0);
      rt.P(inp2, 'disabled', () => (disabled2() ? 'true' : 'false'));
      rt.on(inp2, 'blur', rt.act(() => { qLog.push('blur'); rt.M(q, 'q', [2]); }), rt.onFocus);

      // Disabling focused field A whose blur calls focus("B") must deliver focusout A before focus B / focusin B.
      const box = rt.h(root, 'div', 0, { id: 'focus-box' }, 0);
      rt.on(box, 'focusin', rt.act(ev => { ancestorFocused = true; focusOrder.push(`focusin ${ev[0]}`); }, ['{s?sb}']), rt.onFocusWithin);
      rt.on(box, 'focusout', rt.act(ev => { ancestorFocused = false; focusOrder.push(`focusout ${ev[0]}`); }, ['{s?sb}']), rt.onFocusWithin);
      fieldA = rt.h(box, 'input', 0, { id: 'A' }, 0);
      rt.P(fieldA, 'disabled', () => (disabledA() ? 'true' : 'false'));
      rt.on(fieldA, 'blur', rt.act(() => { focusOrder.push('blur A'); rt.C('focus', ['B']); }), rt.onFocus);
      fieldB = rt.h(box, 'input', 0, { id: 'B' }, 0);
      rt.on(fieldB, 'focus', rt.act(() => { focusOrder.push('focus B'); }), rt.onFocus);

      // Switching routes projects the old route inert; its blur handler's send must not be overwritten by the outer commit.
      const navEl = rt.h(root, 'div', 0, { id: 'nav', navigationBack: '' }, 0);
      rt.P(navEl, 'navigationKey', () => routeKey());
      const r1 = rt.h(navEl, 'div', 0, { id: 'route-1', navigationKey: 'r1' }, 0);
      routeField = rt.h(r1, 'input', 0, { id: 'rf' }, 0);
      rt.on(routeField, 'blur', rt.act(() => { routeLog.push('blur'); rt.M(rm, 'r', [2]); }), rt.onFocus);
      rt.h(navEl, 'div', 0, { id: 'route-2', navigationKey: 'r2' }, 0);
    });
    rt.navigationRoots(nav.navigation);

    inp1.focus();
    rt.commit(() => { rt.M(m, 'm', [1]); rt.W(disabled1, true); }, 'disable-nw');
    rt.advance(rt.clock.now, false);
    inp2.focus();
    rt.commit(() => { rt.M(q, 'q', [1]); rt.W(disabled2, true); }, 'disable-q');
    rt.advance(rt.clock.now, false);

    fieldA.focus();
    focusOrder.length = 0;
    rt.commit(() => { rt.W(disabledA, true); }, 'disable-A-focus-B');
    rt.advance(rt.clock.now, false);
    const focusSnapshot = [...focusOrder];
    const ancestorFocusedAfter = ancestorFocused;

    routeField.focus();
    rt.commit(() => { rt.M(rm, 'r', [1]); rt.W(routeKey, 'r2'); }, 'route-switch');
    rt.advance(rt.clock.now, false);

    return {
      seen,
      log,
      qSeen,
      qLog,
      focusOrder: focusSnapshot,
      ancestorFocused: ancestorFocusedAfter,
      routeSlot: rSlot(),
      routeSeen,
      routeLog,
    };
  }));
  expect(result).toEqual({
    seen: [1, 2],
    log: ['send:1', 'then:1', 'blur', 'send:2', 'then:2'],
    qSeen: [1, 2],
    qLog: ['send:1', 'then:1', 'blur', 'send:2', 'then:2'],
    focusOrder: ['blur A', 'focusout A', 'focus B', 'focusin B'],
    ancestorFocused: true,
    routeSlot: 2,
    routeSeen: [1, 2],
    routeLog: ['send:1', 'then:1', 'blur', 'send:2', 'then:2'],
  });
}, 60_000);

test('out-of-order settleLanded, declaration-order ties, future arming, and zero-progress held advance', async () => {
  const { rt } = await makeRuntime(true);
  const { sig, mut, act, M, commit, advance, every, Origin, data } = rt;
  data.answer = (_source, args) => ({ v: args[0] });

  // 1. Out-of-order settleLanded keeps the newer reply and cause instead of clobbering with stale data.
  const s1 = sig(null, '?n');
  const seen1 = [];
  const m = mut('m', s1, [], 'n', 0, 1);
  m.then = act(n => { seen1.push([n, Origin.cause()]); }, ['n']);
  const c1 = Origin.person(true);
  const c2 = Origin.none();
  const { holdLanded, settleLanded } = rt.Mut;
  const staleLanded = [[m, 1]];
  holdLanded(staleLanded);
  expect(Origin.as(c2, () => commit(() => { M(m, 'm', [2]); }))).toBe(true);
  settleLanded(staleLanded, true, c1);
  expect(m.reply).toBe(2);
  expect(m.thenCause).toBe(c2);
  expect(advance(0, false)).toBe(false);
  expect(seen1).toEqual([[2, c2]]);

  // 2. Declaration-order tie-breaking across armed and held continuations + stale m.due with m.arming > to.
  const sa = sig(null, '?n');
  const sb = sig(null, '?n');
  const order = [];
  const ma = mut('A', sa, [], 'n', 0, 1);
  const mb = mut('B', sb, [], 'n', 0, 1);
  ma.then = act(n => { order.push(`A:${n}`); }, ['n']);
  mb.then = act(n => { order.push(`B:${n}`); }, ['n']);

  rt.clock.now = 10;
  expect(commit(() => { M(mb, 'b', [2]); })).toBe(true);
  const holdA = [[ma, 1]];
  holdLanded(holdA);
  expect(advance(10, false)).toBe(false);
  expect(order).toEqual([]);
  settleLanded(holdA, true, c1);
  expect(advance(10, false)).toBe(false);
  expect(order).toEqual(['A:1', 'B:2']);

  // Earlier-declared A (settled at 10) runs ahead of later-declared B (held at 10), then stops before 20.
  order.length = 0;
  expect(commit(() => { M(ma, 'a', [3]); })).toBe(true);
  const holdB = [[mb, 4]];
  holdLanded(holdB);
  expect(advance(20, false)).toBe(false);
  expect(order).toEqual(['A:3']);
  expect(rt.clock.now).toBe(10);
  settleLanded(holdB, true, c1);
  expect(advance(20, false)).toBe(false);
  expect(order).toEqual(['A:3', 'B:4']);
  expect(rt.clock.now).toBe(20);

  // Stale m.due <= to must not fire while m.arming > to is still pending on the same mutation.
  order.length = 0;
  ma.due = 25;
  ma.reply = 99;
  ma.arming = [35];
  expect(advance(30, false)).toBe(false);
  expect(order).toEqual([]);
  expect(rt.clock.now).toBe(20);
  ma.due = Infinity;
  ma.reply = undefined;
  ma.arming = null;

  // 3. The driver waits for the transition in flight after the timer, then reports a stalled jump if it is still held.
  const holdM = [[ma, 7]];
  every(5, act(() => {
    holdLanded(holdM);
    rt.inflight.n++;
  }), true, 'stall-vt');
  const before = rt.inflight.n;
  expect(advance(100, false, () => rt.inflight.n > before)).toBe(true);
  expect(advance(100, false, () => false)).toContain('refused advance: a mutation awaits a deferred tree update');
  expect(rt.clock.now).toBe(25);
  rt.inflight.n--;
  settleLanded(holdM, true, c1);
  expect(advance(100, false)).toBe(false);
  expect(order).toEqual(['A:7']);
  expect(rt.clock.now).toBe(100);
});

chromeTest('synchronous change on disable/remove and Traversal bypass preserve reply order', async () => {
  const result = await inChrome(async page => {
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const pieces = await import('/host/web-js/pieces.js');
      const cmds = await import('/host/web-js/commands.js');
      rt.clock.agent = true;
      rt.clock.now = 0;
      rt.useCommands({ startViewTransition: cmds.startViewTransition });
      const disLog = [], disSeen = [], remLog = [], remSeen = [], travSeen = [];
      rt.data.answer = (source, args) => {
        if (source === 'd') disLog.push(`send:${args[0]}`);
        if (source === 'r') remLog.push(`send:${args[0]}`);
        return { v: args[0] };
      };
      const disSlot = rt.sig(null, '?n'), remSlot = rt.sig(null, '?n'), travSlot = rt.sig(null, '?n');
      const disabled = rt.sig(false, 'b'), shown = rt.sig(true, 'b');
      const md = rt.mut('d', disSlot, [], 'n', 0, 1);
      md.then = rt.act(n => { disSeen.push(n); disLog.push(`then:${n}`); }, ['n']);
      const mr = rt.mut('r', remSlot, [], 'n', 0, 1);
      mr.then = rt.act(n => { remSeen.push(n); remLog.push(`then:${n}`); }, ['n']);
      const mt = rt.mut('t', travSlot, [], 'n', 0, 1);
      mt.then = rt.act(n => { travSeen.push(n); }, ['n']);
      rt.useShared();
      rt.mount(() => {
        const root = document.getElementById('exact-root');
        const i1 = rt.h(root, 'input', 0, { id: 'ch-dis' }, 0);
        rt.pr(i1);
        rt.P(i1, 'disabled', () => (disabled() ? 'true' : 'false'));
        rt.on(i1, 'change', rt.act(v => { disLog.push(`change:${v}`); rt.M(md, 'd', [2]); }, ['s']), rt.onValue);
        rt.on(i1, 'key', rt.act(k => { if (k === 'Enter') { rt.M(md, 'd', [1]); rt.W(disabled, true); } }, ['s']), rt.onKey);

        const i2 = rt.h(root, 'input', 0, { id: 'ch-rem' }, 0);
        rt.on(i2, 'change', rt.act(v => { remLog.push(`change:${v}`); rt.M(mr, 'r', [2]); }, ['s']), rt.onValue);
        rt.on(i2, 'key', rt.act(k => { if (k === 'Enter') { rt.M(mr, 'r', [1]); rt.W(shown, false); } }, ['s']), rt.onKey);
        rt.effect(() => { if (!shown()) i2.remove(); });
      });
      await pieces.pieces();
      if (!pieces.Sh) throw new Error('shared.js did not load');
      rt.clock.agent = true;
      rt.clock.now = 0;
      window.__state = { rt, disSlot, disSeen, disLog, remSlot, remSeen, remLog, mt, travSlot, travSeen };
    });

    await page.click('#ch-dis');
    await page.keyboard.type('abc');
    await page.keyboard.press('Enter');
    await page.click('#ch-rem');
    await page.keyboard.type('xyz');
    await page.keyboard.press('Enter');

    return await page.evaluate(() => {
      const { rt, disSlot, disSeen, disLog, remSlot, remSeen, remLog, mt, travSlot, travSeen } = window.__state;
      rt.advance(rt.clock.now, false);

      // Out-of-order settle via Traversal bypass while a view transition holds commit 1.
      const held = [];
      document.startViewTransition = cb => {
        let done;
        const p = new Promise(r => { done = r; });
        held.push(() => { cb(); done(); });
        return { ready: p, updateCallbackDone: p, finished: p, skipTransition() { done(); } };
      };
      let isTrav = false;
      rt.useTraversal(() => isTrav);
      rt.commit(() => { rt.M(mt, 't', [1]); rt.C('startViewTransition', []); }, 'vt-1');
      const travHeld = held.length;
      isTrav = true;
      rt.commit(() => { rt.M(mt, 't', [2]); }, 'trav-2');
      isTrav = false;
      held.shift()?.();
      rt.advance(rt.clock.now, false);

      return {
        disSlot: disSlot(),
        disSeen,
        disLog,
        remSlot: remSlot(),
        remSeen,
        remLog,
        travHeld,
        travSlot: travSlot(),
        travSeen,
      };
    });
  });
  expect(result).toEqual({
    disSlot: 2,
    disSeen: [1, 2],
    disLog: ['send:1', 'then:1', 'change:abc', 'send:2', 'then:2'],
    remSlot: 2,
    remSeen: [1, 2],
    remLog: ['send:1', 'then:1', 'change:xyz', 'send:2', 'then:2'],
    travHeld: 1,
    travSlot: 2,
    travSeen: [2],
  });
}, 60_000);

chromeTest('queued then transition, paint frame deferral, and declaration-order ties match runner', async () => {
  const result = await inChrome(page => page.evaluate(async () => {
    const rt = await import('/host/web-js/rt.js');
    const pieces = await import('/host/web-js/pieces.js');
    const cmds = await import('/host/web-js/commands.js');
    rt.clock.agent = true;
    rt.clock.now = 0;
    rt.useCommands({ startViewTransition: cmds.startViewTransition });
    const qLog = [], qSeen = [], abSeen = [], fLog = [], fSeen = [];
    rt.data.answer = (source, args) => {
      if (source === 'q') qLog.push(`send:${args[0]}`);
      if (source === 'f') fLog.push(`send:${args[0]}`);
      return { v: args[0] };
    };
    const qSlot = rt.sig(null, '?n'), aSlot = rt.sig(null, '?n'), bSlot = rt.sig(null, '?n'), fSlot = rt.sig(null, '?n');
    const q = rt.mut('q', qSlot, [], 'n', 1, 1);
    q.then = rt.act(n => {
      qSeen.push(n);
      qLog.push(`then:${n}`);
      if (n === 1) rt.C('startViewTransition', []);
    }, ['n']);
    const ma = rt.mut('A', aSlot, [], 'n', 0, 1);
    const mb = rt.mut('B', bSlot, [], 'n', 0, 1);
    ma.then = rt.act(n => { abSeen.push(`A:${n}`); }, ['n']);
    mb.then = rt.act(n => { abSeen.push(`B:${n}`); }, ['n']);
    const mf = rt.mut('f', fSlot, [], 'n', 0, 1);
    mf.then = rt.act(n => { fSeen.push(n); fLog.push(`then:${n}`); }, ['n']);
    rt.queues([[() => qSlot()]]);
    rt.useShared();
    rt.mount(() => {
      const box = rt.h(document.getElementById('exact-root'), 'div', 0, 0, 'ok');
      rt.pr(box);
    });
    await pieces.pieces();
    rt.clock.agent = true;
    rt.clock.now = 0;

    const held = [];
    document.startViewTransition = cb => {
      let done;
      const p = new Promise(r => { done = r; });
      held.push(() => { cb(); done(); });
      return { ready: p, updateCallbackDone: p, finished: p, skipTransition() { done(); } };
    };

    // 1. Queue 1 & 2 at t=0; then(1) calls startViewTransition(); timer at 5 ms must wait and read 2.
    rt.every(5, rt.act(() => { qLog.push(`timer:${qSlot()}`); }), true, 'read-q');
    rt.commit(() => { rt.M(q, 'q', [1]); rt.M(q, 'q', [2]); }, 'queue-two');
    rt.advance(10, false);
    const qWhileHeld = { held: held.length, now: rt.clock.now, log: [...qLog] };
    held.shift()?.();
    rt.advance(10, false);

    // 2. Declaration-order tie across real shared.js: B settled at 10, A deferred at 10 -> delivers A then B.
    rt.commit(() => { rt.M(mb, 'b', [2]); }, 'land-b');
    rt.commit(() => { rt.M(ma, 'a', [1]); rt.C('startViewTransition', []); }, 'land-a-vt');
    rt.advance(10, false);
    const abWhileHeld = [...abSeen];
    held.shift()?.();
    rt.advance(10, false);

    // 3. Wall-clock paint(): due timer sends 1 + startViewTransition(); every(frame) sending 2 must wait for then(1).
    rt.clock.agent = false;
    let frameSent = false;
    rt.every(1, rt.act(() => { rt.M(mf, 'f', [1]); rt.C('startViewTransition', []); }), true, 'wall-one');
    rt.frames(rt.act(() => {
      if (frameSent) return;
      frameSent = true;
      rt.M(mf, 'f', [2]);
    }), 'wall-frame');
    for (let i = 0; i < 60 && held.length === 0; i++) await new Promise(r => requestAnimationFrame(r));
    // Give one extra frame tick while transition is still held to prove every(frame) stays deferred.
    await new Promise(r => requestAnimationFrame(r));
    const frameWhileHeld = { held: held.length, frameSent, fLog: [...fLog], fSeen: [...fSeen] };
    held.shift()?.();
    for (let i = 0; i < 120 && fSeen.length < 2; i++) await new Promise(r => requestAnimationFrame(r));
    rt.pauseTimers();

    return {
      qWhileHeld,
      qSeen,
      qLog,
      abWhileHeld,
      abSeen,
      frameWhileHeld,
      fSeen,
      fLog,
    };
  }));
  expect(result).toEqual({
    qWhileHeld: { held: 1, now: 0, log: ['send:1', 'then:1'] },
    qSeen: [1, 2],
    qLog: ['send:1', 'then:1', 'send:2', 'then:2', 'timer:2'],
    abWhileHeld: [],
    abSeen: ['A:1', 'B:2'],
    frameWhileHeld: { held: 1, frameSent: false, fLog: ['send:1'], fSeen: [] },
    fSeen: [1, 2],
    fLog: ['send:1', 'then:1', 'send:2', 'then:2'],
  });
}, 60_000);

chromeTest('publication order, keystroke transition deferral, disable FIFO, and wall-clock timerWaits preserve replies', async () => {
  const result = await inChrome(async page => {
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const pieces = await import('/host/web-js/pieces.js');
      const cmds = await import('/host/web-js/commands.js');
      const docScroll = await import('/host/web-js/document-scroll.js');
      const nav = await import('/host/web/navigation.js');
      docScroll.installDocumentScroll();
      rt.clock.agent = true;
      rt.clock.now = 0;
      rt.useCommands({ startViewTransition: cmds.startViewTransition });

      // 1. Route-switch blur during settled(true) must not let `then` dispatch ahead of outer requests or LetGo.
      const pubOrder = [];
      rt.data.fetch = req => {
        pubOrder.push(`${req.method ?? 'GET'} ${req.url}`);
        return Promise.resolve({ status: 200, body: 'ok' });
      };
      const keyLog = [], keySeen = [], edLog = [], edSeen = [];
      rt.data.answer = (source, args) => {
        if (source === 'outer') return { req: { method: 'POST', url: '/outer' } };
        if (source === 'inner') return { req: { method: 'POST', url: '/inner' } };
        if (source === 'pub') return { v: 1 };
        if (source === 'key') { keyLog.push(`send:${args[0]}`); return { v: args[0] }; }
        if (source === 'ed') { edLog.push(`send:${args[0]}`); return { v: args[0] }; }
        return { v: args[0] };
      };
      rt.data.parse = () => ({ v: 1 });

      const routeKey = rt.sig('r1', 's');
      const outerSlot = rt.sig(null, '?n'), innerSlot = rt.sig(null, '?n'), pubSlot = rt.sig(null, '?n');
      const mOuter = rt.mut('outer', outerSlot, [], 'n');
      const mInner = rt.mut('inner', innerSlot, [], 'n');
      const mPub = rt.mut('pub', pubSlot, [], 'n', 0, 1);
      mPub.then = rt.act(() => { pubOrder.push('then'); rt.M(mInner, 'inner', []); }, ['n']);

      // 2. Single keystroke with key -> startViewTransition() and input -> send(2).
      const keySlot = rt.sig(null, '?n');
      const mKey = rt.mut('key', keySlot, [], 'n', 0, 1);
      mKey.then = rt.act(n => { keySeen.push(n); keyLog.push(`then:${n}`); }, ['n']);

      // 3. Disabling an edited field on Enter with a synchronous reply must keep change -> blur -> focusout FIFO.
      const edSlot = rt.sig(null, '?n'), edDisabled = rt.sig(false, 'b'), edDraft = rt.sig('', 's');
      const mEd = rt.mut('ed', edSlot, [], 'n', 0, 1);
      mEd.then = rt.act(n => { edSeen.push(n); edLog.push(`then:${n}`); }, ['n']);

      rt.useShared();
      let routeField;
      rt.mount(() => {
        const root = document.getElementById('exact-root');
        const navEl = rt.h(root, 'div', 0, { id: 'nav', navigationBack: '' }, 0);
        rt.P(navEl, 'navigationKey', () => routeKey());
        const r1 = rt.h(navEl, 'div', 0, { id: 'route-1', navigationKey: 'r1' }, 0);
        routeField = rt.h(r1, 'input', 0, { id: 'rf' }, 0);
        rt.on(routeField, 'blur', rt.act(() => { pubOrder.push('blur'); }), rt.onFocus);
        rt.h(navEl, 'div', 0, { id: 'route-2', navigationKey: 'r2' }, 0);

        const keyInput = rt.h(root, 'input', 0, { id: 'key-vt' }, 0);
        rt.pr(keyInput);
        rt.on(keyInput, 'key', rt.act(k => { keyLog.push(`key:${k}`); rt.M(mKey, 'key', [1]); rt.C('startViewTransition', []); }, ['s']), rt.onKey);
        rt.on(keyInput, 'input', rt.act(v => { keyLog.push(`input:${v}`); rt.M(mKey, 'key', [2]); }, ['s']), rt.onValue);

        const edBox = rt.h(root, 'div', 0, { id: 'ed-box' }, 0);
        rt.on(edBox, 'focusout', rt.act(() => { edLog.push(`focusout:${edDraft()}`); }), rt.onFocusWithin);
        const edInput = rt.h(edBox, 'input', 0, { id: 'ed-field' }, 0);
        rt.P(edInput, 'disabled', () => (edDisabled() ? 'true' : 'false'));
        rt.on(edInput, 'change', rt.act(v => { rt.W(edDraft, v); edLog.push(`change:${v}`); rt.M(mEd, 'ed', [2]); }, ['s']), rt.onValue);
        rt.on(edInput, 'blur', rt.act(() => { edLog.push(`blur:${edDraft()}`); }), rt.onFocus);
        rt.on(edInput, 'key', rt.act(k => { if (k === 'Enter') { rt.M(mEd, 'ed', [1]); rt.W(edDisabled, true); } }, ['s']), rt.onKey);
      });
      await pieces.pieces();
      if (!pieces.Sh) throw new Error('shared.js did not load');
      rt.navigationRoots(nav.navigation);
      rt.clock.agent = true;
      rt.clock.now = 0;

      // Run case 1.
      let letGoRan = false;
      const letGo = () => { if (!letGoRan) { letGoRan = true; pubOrder.push('letGo'); } };
      rt.LetGo.push(letGo);
      routeField.focus();
      rt.commit(() => { rt.M(mOuter, 'outer', []); rt.M(mPub, 'pub', []); rt.W(routeKey, 'r2'); }, 'pub-switch');
      rt.advance(rt.clock.now, false);
      rt.LetGo.splice(rt.LetGo.indexOf(letGo), 1);

      window.__r5 = { rt, pubOrder, keyLog, keySeen, edLog, edSeen };
    });

    // Run case 2 (real Chromium startViewTransition across one keystroke).
    await page.click('#key-vt');
    await page.keyboard.type('a');
    await page.evaluate(async () => {
      await globalThis.exact?.viewTransition?.();
      await Promise.resolve();
      window.__r5.rt.advance(window.__r5.rt.clock.now, false);
    });

    // Run case 3 (edit field, then disable on Enter with synchronous reply).
    await page.click('#ed-field');
    await page.keyboard.type('abc');
    await page.keyboard.press('Enter');

    const firstThree = await page.evaluate(() => {
      const { rt, pubOrder, keyLog, keySeen, edLog, edSeen } = window.__r5;
      rt.advance(rt.clock.now, false);
      return { pubOrder, keySeen, keyLog, edSeen, edLog };
    });

    // Run case 4 on a clean wall-clock page: wait=frame and wait=settle must not overtake a held continuation.
    await page.goto(new URL('/', page.url()).href);
    const waitResult = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const pieces = await import('/host/web-js/pieces.js');
      const cmds = await import('/host/web-js/commands.js');
      let now = 0, serial = 0;
      performance.now = () => now;
      rt.useCommands({ startViewTransition: cmds.startViewTransition, focus: cmds.focus });
      rt.timerWaits();
      const log = [], seen = [];
      rt.data.answer = (_s, args) => { log.push(`send:${args[0]}`); return { v: args[0] }; };
      const slot = rt.sig(null, '?n');
      const m = rt.mut('m', slot, [], 'n', 0, 1);
      m.then = rt.act(n => { seen.push(n); log.push(`then:${n}`); }, ['n']);
      rt.useShared();
      rt.mount(root => {
        const field = rt.h(root, 'input', 0, { id: 'wait-field' }, 0);
        rt.on(field, 'focus', rt.act(() => { log.push('wait focus'); }), rt.onFocus);
        rt.pr(field);
      });
      await pieces.pieces();
      rt.pauseTimers();
      const wakes = new Map(), frames = new Map();
      window.setTimeout = (run, delay = 0) => {
        wakes.set(++serial, { run, at: now + delay });
        return serial;
      };
      window.clearTimeout = id => wakes.delete(id);
      window.requestAnimationFrame = run => { frames.set(++serial, run); return serial; };
      window.cancelAnimationFrame = id => frames.delete(id);
      const wake = () => {
        const [id, task] = [...wakes].sort((a, b) => a[1].at - b[1].at)[0];
        if (task.at > now) throw new Error('timer woke before its deadline');
        wakes.delete(id);
        task.run();
      };
      const held = [];
      document.startViewTransition = cb => {
        let done;
        const p = new Promise(r => { done = r; });
        held.push(() => { cb(); done(); });
        return { ready: p, updateCallbackDone: p, finished: p, skipTransition() { done(); } };
      };
      rt.every(2, rt.act(() => { log.push('t1'); rt.M(m, 'm', [1]); rt.C('startViewTransition', []); }), true, 't1');
      rt.every(1, rt.act(() => { log.push('t2'); rt.M(m, 'm', [2]); }), true, 't2', 1, 1000);
      rt.every(2, rt.act(() => { log.push('t3'); rt.M(m, 'm', [3]); }), true, 't3', 3, 1000);
      rt.every(4, rt.act(() => {
        const index = rt.clock.timers.findIndex(t => t.name === 't3');
        if (index >= 0) rt.clock.timers.splice(index, 1);
        log.push('later timer');
      }), true, 'later');
      now = 3;
      wake();
      const whileHeld = { held: held.length, wakes: [...wakes.values()].map(task => task.at), log: [...log], seen: [...seen] };
      now = 10;
      held.shift()();
      wake();
      for (const [id, run] of [...frames]) { frames.delete(id); run(now); }
      if (wakes.size) wake();
      const completed = { whileHeld, seen: [...seen], log: [...log] };
      log.length = 0;
      rt.every(2, rt.act(() => {
        log.push('first wait');
        rt.M(m, 'm', [4]);
        rt.C('focus', ['wait-field']);
      }), true, 'first-wait', 1);
      rt.every(2, rt.act(() => { log.push('second wait'); }), true, 'second-wait', 1);
      now += 2;
      (await import('/host/web-js/rt-link.js')).rt.timerWait.check(true);
      if (wakes.size) wake();
      const admission = [...log];
      log.length = 0;
      now += 3;
      rt.commit(() => { rt.M(m, 'm', [5]); rt.C('startViewTransition', []); });
      rt.clock.timers.push({ due: now - 2, change: true, ready: true, once: true, action: rt.act(() => { log.push('change'); }) });
      rt.drive();
      const changeWakes = [...wakes.values()].map(task => task.at);
      held.shift()();
      wake();
      if (wakes.size) wake();
      rt.pauseTimers();
      return { ...completed, admission, changeWakes, afterChange: log };
    });

    return { ...firstThree, waitResult };
  });

  expect(result).toEqual({
    pubOrder: ['POST /outer', 'letGo', 'then', 'POST /inner', 'blur'],
    keySeen: [1, 2],
    keyLog: ['key:a', 'send:1', 'then:1', 'input:a', 'send:2', 'then:2'],
    edSeen: [1, 2],
    edLog: ['send:1', 'then:1', 'change:abc', 'send:2', 'then:2', 'blur:abc', 'focusout:abc'],
    waitResult: {
      whileHeld: { held: 1, wakes: [], log: ['t1', 'send:1'], seen: [] },
      seen: [1, 3, 2],
      log: ['t1', 'send:1', 'then:1', 't3', 'send:3', 'later timer', 'then:3', 't2', 'send:2', 'then:2'],
      admission: ['first wait', 'send:4', 'wait focus', 'second wait', 'then:4'],
      changeWakes: [],
      afterChange: ['send:5', 'then:5', 'change'],
    },
  });
}, 60_000);

chromeTest('input waits for its reply without missing DOM cancellation or reordering queued events', async () => {
  const result = await inChrome(async page => {
    await page.goto(new URL('/', page.url()).href);
    const queued = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const pieces = await import('/host/web-js/pieces.js');
      const cmds = await import('/host/web-js/commands.js');
      let now = 0;
      performance.now = () => now;
      rt.useCommands({ startViewTransition: cmds.startViewTransition, preventDefault: cmds.preventDefault, stopPropagation: cmds.stopPropagation, focus: cmds.focus });
      rt.data.answer = (_source, [v]) => ({ v });
      const shown = rt.sig(true, 'b'), m = rt.mut('m', rt.sig(null, '?n'), [], 'n', 0, 1);
      const log = [];
      m.then = rt.act(n => {
        log.push(`then:${n}`);
        rt.W(shown, false);
        if (n !== 5) rt.C('preventDefault', []);
      }, ['n']);
      const send = n => { rt.M(m, 'm', [n]); rt.C('startViewTransition', []); };
      let stale, removedField, first, second, field;
      rt.useShared();
      rt.mount(root => {
        field = rt.h(root, 'input', 0, { id: 'field' }, 0);
        rt.pr(field);
        rt.on(field, 'focus', rt.act(() => { log.push('focus'); }), rt.onFocus);
        rt.on(field, 'key', rt.act(key => { if (key === 'x') send(3); else log.push(`key:${key}`); }, ['s']), rt.onKey);
        rt.on(field, 'focusin', rt.act(() => { log.push('focusin'); rt.C('stopPropagation', []); }), rt.onFocusWithin);
        rt.on(root, 'focusin', rt.act(() => { log.push('ancestor focusin'); }), rt.onFocusWithin);
        rt.on(field, 'beforeinput', rt.act(() => { log.push('beforeinput'); rt.C('preventDefault', []); }), rt.onBeforeInput);
        const button = (parent, fn) => {
          const el = rt.h(parent, 'button', 0, 0, 0);
          rt.on(el, 'press', rt.act(fn), rt.onPress);
          return el;
        };
        rt.when(root, shown, parent => {
          stale = button(parent, () => { log.push('removed press'); });
          removedField = rt.h(parent, 'input', 0, 0, 0);
          rt.on(removedField, 'input', rt.act(() => { log.push('removed input'); }), rt.onValue);
          rt.on(removedField, 'key', rt.act(() => { log.push('removed key'); rt.C('preventDefault', []); }), rt.onKey);
        });
        first = button(root, () => { log.push('first'); rt.C('focus', ['field']); });
        second = button(root, () => { log.push('second'); });
      });
      await pieces.pieces();
      document.startViewTransition = () => {
        let done;
        const p = new Promise(r => { done = r; });
        return { ready: p, updateCallbackDone: p, finished: p, skipTransition() { done(); } };
      };
      rt.every(10, rt.act(() => { log.push('timer'); }), true, 'later');
      rt.pauseTimers();
      now = 2;
      rt.commit(() => send(1));
      now = 5;
      stale.click();
      removedField.value = 'stale';
      removedField.dispatchEvent(new InputEvent('input'));
      field.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
      first.click();
      second.click();
      const beforeRelease = [...log];
      const dispatchKey = key => field.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key }));
      const replayKeyAccepted = dispatchKey('b');
      const afterRelease = [...log];
      now = 15;
      rt.pauseTimers();
      rt.commit(() => send(2));
      const keyAccepted = dispatchKey('a');
      window.cancelledEdit = () => ({ value: field.value, log: log.slice(afterRelease.length) });
      window.fillHeldInputs = () => {
        const from = log.length;
        rt.commit(() => send(4));
        for (let i = 0; i < 4097; i++) second.click();
        field.dispatchEvent(new InputEvent('beforeinput', { cancelable: true }));
        return {
          presses: log.slice(from).filter(entry => entry === 'second').length,
          last: log.at(-1),
          refused: rt.journal.some(line => line.includes('held input queue is full')),
        };
      };
      window.dispatchRetiredKey = () => {
        rt.commit(() => rt.W(shown, true));
        const from = log.length;
        rt.commit(() => send(5));
        const accepted = removedField.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: 'r' }));
        return { accepted, removed: !removedField.isConnected, log: log.slice(from) };
      };
      return { beforeRelease, afterRelease, removed: !stale.isConnected && !removedField.isConnected, replayKeyAccepted, keyAccepted };
    });
    await page.keyboard.type('x');
    return { ...queued, ...await page.evaluate(() => ({
      edit: window.cancelledEdit(), overflow: window.fillHeldInputs(), retiredKey: window.dispatchRetiredKey(),
    })) };
  });
  expect(result).toEqual({
    beforeRelease: [],
    afterRelease: ['then:1', 'focusin', 'first', 'focus', 'focusin', 'second', 'key:b'],
    removed: true,
    replayKeyAccepted: true,
    // Due work before a keydown runs under no event and cancels nothing (baa9bf4ecd, LLP 1021 §4).
    keyAccepted: true,
    edit: { value: '', log: ['timer', 'then:2', 'key:a', 'then:3', 'beforeinput'] },
    overflow: { presses: 4096, last: 'beforeinput', refused: true },
    retiredKey: { accepted: true, removed: true, log: ['then:5'] },
  });
}, 60_000);

chromeTest('held wall-clock input keeps its reply deadline, target and observation cause', async () => {
  const result = await inChrome(async page => {
    await page.goto(new URL('/', page.url()).href);
    return page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const pieces = await import('/host/web-js/pieces.js');
      const { startViewTransition, preventDefault } = await import('/host/web-js/commands.js');
      let now = 0, visibility = 'hidden';
      performance.now = () => now;
      Object.defineProperty(document, 'visibilityState', { get: () => visibility });
      rt.useCommands({ startViewTransition, preventDefault });
      rt.data.answer = (_source, [v]) => ({ v });
      const shown = rt.sig(true, 'b'), broken = rt.sig(false, 'b');
      const mutation = rt.mut('save', rt.sig(null, '?n'), [], 'n', 0, 1);
      const log = [], observations = [];
      mutation.then = rt.act(reply => {
        log.push(`then:${reply}`);
        if (reply === 3 || reply === 4) rt.W(shown, false);
        if (reply === 3) rt.C('startViewTransition', []);
        if (reply === 5) rt.W(broken, true);
      }, ['n']);
      const send = n => rt.M(mutation, 'save', [n]);
      const holdReply = n => rt.commit(() => { send(n); rt.C('startViewTransition', []); });
      let first, second, stale, field, observed;
      rt.useShared();
      rt.mount(root => {
        const button = (parent, action) => {
          const el = rt.h(parent, 'button', 0, 0, 0);
          rt.on(el, 'press', rt.act(action), rt.onPress);
          return el;
        };
        first = button(root, () => { log.push('first'); send(1); });
        second = button(root, () => { log.push('second'); send(2); });
        rt.when(root, shown, parent => {
          stale = button(parent, () => { log.push('stale'); });
          field = rt.h(parent, 'input', 0, 0, 0);
          rt.on(field, 'beforeinput', rt.act(() => { log.push('edit'); rt.C('preventDefault', []); }), rt.onBeforeInput);
        });
        observed = rt.h(root, 'div', 0, 0, 0);
        rt.pr(observed);
        rt.on(observed, 'load', rt.act(() => {
          const { origin, owner } = rt.Origin.cause();
          observations.push([origin, owner]);
        }));
        rt.when(root, broken, () => { throw new Error('test tree failure'); });
      });
      await pieces.pieces();
      if (!pieces.Sh || rt.clock.agent) throw new Error('test needs the shared piece on the wall clock');
      const held = [];
      document.startViewTransition = cb => {
        let done;
        const settled = new Promise(resolve => { done = resolve; });
        held.push(() => { cb(); done(); });
        return { ready: settled, updateCallbackDone: settled, finished: settled, skipTransition: done };
      };
      const press = (button, at) => { now = at; button.click(); };
      const release = async () => {
        held.shift()();
        await globalThis.exact.viewTransition();
      };

      now = 1;
      holdReply(0);
      press(first, 2);
      press(second, 3);
      now = 4;
      rt.Origin.as(rt.Origin.callCause(9), () => observed.dispatchEvent(new Event('load')));
      visibility = 'visible';
      observed.dispatchEvent(new Event('load'));
      visibility = 'hidden';
      now = 10;
      await release();
      rt.advance(now, true);
      const ordered = log.splice(0);

      holdReply(3);
      stale.click();
      held.shift()();
      await Promise.resolve();
      const waiting = [held.length, stale.isConnected, ...log];
      await release();
      const published = [stale.isConnected, ...log.splice(0)];

      rt.commit(() => rt.W(shown, true));
      holdReply(4);
      const accepted = field.dispatchEvent(new InputEvent('beforeinput', { cancelable: true }));
      const detached = [accepted, field.isConnected, ...log.splice(0)];
      // The synchronous drain already finished the transition's tree update.
      await release();

      holdReply(5);
      first.click();
      await release();
      rt.pauseTimers();
      return {
        ordered, observations, waiting, published, detached, poisoned: rt.Poisoned,
        inflight: rt.inflight.n, afterPoison: log,
        refusedPress: rt.journal.some(line => line.includes('refused action') && line.includes('poisoned')),
      };
    });
  });
  expect(result).toEqual({
    ordered: ['then:0', 'first', 'then:1', 'second', 'then:2'],
    observations: [['tool', 9], ['app', 0]],
    waiting: [1, true, 'then:3'],
    published: [false, 'then:3'],
    detached: [true, false, 'then:4'],
    poisoned: true,
    inflight: 0,
    afterPoison: ['then:5'],
    refusedPress: false,
  });
}, 60_000);

chromeTest('reporter shared captureAckError(r: Ack) runs on the JS target via scripts/agent.mjs web', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');

  const appDir = resolve(root, 'c1-ack');
  const distDir = resolve(appDir, 'dist');
  mkdirSync(appDir, { recursive: true });
  writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({
    name: 'Ack Shared',
    id: 'com.exact.test.ackshared',
    app: { id: 'com.exact.test.ackshared', name: 'Ack Shared' },
    typescript: { placement: 'main' },
  }));
  writeFileSync(resolve(appDir, 'app.contract'), `shape Ack
  ok: bool
  error: string

component App
  state actionError = ""
  state rev = 0
  resource workspace = loadWorkspace(rev) as shape string else empty()
  mutation decided as shape Ack refreshes workspace then captureAckError
  mutation policyRevoked as shape Ack refreshes workspace then captureAckError
  mutation aborted as shape Ack refreshes workspace then captureAckError
  action captureAckError(r: Ack)
    if r.error != ""
      actionError = r.error
  action decide
    send decided = doDecide()
  action revoke
    send policyRevoked = doRevoke()
  action abort
    send aborted = doAbort()
  view
    column testId="root" padding=10 gap=6
      text workspace testId="workspace"
      text actionError testId="action-error"
      button press=decide testId="decide"
        text "Decide"
      button press=revoke testId="revoke"
        text "Revoke"
      button press=abort testId="abort"
        text "Abort"
`);
  writeFileSync(resolve(appDir, 'app.ts'), `export const appId = 'com.exact.test.ackshared';
export const grants = '';
let calls = 0;
export function answer(source: string) {
  if (source === 'loadWorkspace') return 'ws:' + (++calls);
  if (source === 'doDecide') return { ok: false, error: 'decision denied' };
  if (source === 'doRevoke') return { ok: true, error: '' };
  if (source === 'doAbort') return Promise.resolve({ ok: false, error: 'already aborted' });
  throw new Error('unknown source: ' + source);
}
`);

  const build = spawnSync(
    process.execPath,
    ['host/web/build.mjs', '--render', 'none'],
    { cwd: repo, env: { ...process.env, EXACT_APP_DIR: appDir, EXACT_WEB_DIST: distDir }, encoding: 'utf8' },
  );
  expect({ status: build.status, err: build.status ? build.stdout + build.stderr : '' }).toEqual({ status: 0, err: '' });

  const drive = spawnSync(
    process.execPath,
    ['scripts/agent.mjs', 'web', '--json', 'tap decide', 'state', 'tap revoke', 'state', 'tap abort', 'clock data', 'state'],
    { cwd: repo, env: { ...process.env, EXACT_APP_DIR: appDir, EXACT_WEB_DIST: distDir }, encoding: 'utf8' },
  );
  expect({ status: drive.status, err: drive.status ? drive.stdout + drive.stderr : '' }).toEqual({ status: 0, err: '' });
  const states = drive.stdout
    .split('\n')
    .filter(line => line.trim().startsWith('{'))
    .map(line => JSON.parse(line))
    .filter(obj => obj && obj.slots && 'actionError' in obj.slots);
  expect(states.map(s => s.slots.actionError)).toEqual([
    'decision denied',
    'decision denied',
    'already aborted',
  ]);
  expect(states.at(-1).resources.workspace).toBe('ws:4');
}, 120_000);
