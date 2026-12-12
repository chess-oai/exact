import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { expect } from 'bun:test';
import { existsSync } from 'node:fs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

const chromeTest = need('chrome', chromium().unavailable);

// The runtime's own modules, served from this checkout; a page imports what it drives.
function runtimeServer() {
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path.endsWith('/names.js')) return new Response('export default [[], [], []]; export const types = [[], [], []], sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
      if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
      const local = new URL('../..' + path, import.meta.url);
      const file = existsSync(local) ? local : new URL('../..' + path.replace(/^\/host\/web-js\//, '/host/web/'), import.meta.url);
      return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
    },
  });
}

// A fresh page on the runtime's own modules: `run` is evaluated in it.
async function inRuntime(run) {
  const browser = await suiteBrowser('chromium');
  const server = runtimeServer();
  try {
    const p = await browser.newPage();
    await p.goto(server.url.href);
    return await p.evaluate(run);
  } finally {
    await browser.close();
    server.stop(true);
  }
}

// A command keeps the event it was issued under. Under none, `preventDefault()` runs in the order the action issued it,
// after the tree update, as every other command does; under a key, before the commit returns, as the key's dispatch has
// not ended.
chromeTest('a preventDefault issued under no event runs in order after the tree update', async () => {
  const res = await inRuntime(async () => {
    await import('/host/web-js/resources.js');
    const rt = await import('/host/web-js/rt.js');
    const ev = await import('/host/web-js/events.js');
    const cmds = await import('/host/web-js/commands.js');
    const order = [];
    rt.useCommands({
      focus: () => () => order.push('focus'),
      preventDefault: (...a) => { const run = cmds.preventDefault(...a); return () => { order.push('preventDefault'); run(); }; },
    });
    const action = () => { rt.C('focus', ['a']); rt.C('preventDefault', []); };
    rt.commit(action, 'press');
    const none = order.splice(0);
    const key = new KeyboardEvent('keydown', { cancelable: true });
    ev.withEvent(key, null, () => rt.commit(action, 'key'));
    return { none, key: order.splice(0), keyPrevented: key.defaultPrevented };
  });
  expect(res).toEqual({ none: ['focus', 'preventDefault'], key: ['preventDefault', 'focus'], keyPrevented: true });
}, 30_000);

// An authored exit plays only on the opening a close request was for. A listener ahead of the exit's closes the dialog
// and opens it again, by `close()` and `showModal()`, by its `open` attribute, or by both, and one asks to close the new
// opening, which a capture listener refuses: a plain dialog stays open, as HTML's closing ends the close watcher the
// request was for, and so does this one, with no exit begun. A descendant's `cancel` asks nothing of the dialog.
chromeTest('an authored exit plays only on the opening a close request was for', async () => {
  const res = await inRuntime(async () => {
    const { placePopovers } = await import('/host/web/navigation/popover.js');
    placePopovers();
    document.head.insertAdjacentHTML('beforeend', '<style>@keyframes fade { to { opacity: 0 } } dialog[data-exact-dismissing="play"] { animation: fade 10s linear both; }</style>');
    let refusing = false;
    document.addEventListener('cancel', e => { if (refusing) e.preventDefault(); }, true);
    const cases = {
      none: null,
      closeAndShowModal: d => { d.close(); d.showModal(); },
      attributeAndShowModal: d => { d.open = false; d.showModal(); },
      attributeOnly: d => { d.open = false; d.open = true; },
      refusedRequest: d => { d.close(); d.showModal(); refusing = true; d.requestClose(); refusing = false; },
    };
    const out = {};
    for (const [name, reopen] of Object.entries(cases)) {
      const d = document.createElement('dialog');
      d.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
      document.body.append(d);
      if (reopen) d.addEventListener('cancel', () => reopen(d), { once: true });
      d.showModal();
      d.requestClose();
      out[name] = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
      d.remove();
    }
    const d = document.createElement('dialog'), field = document.createElement('input');
    d.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
    d.append(field);
    document.body.append(d);
    d.showModal();
    field.dispatchEvent(new Event('cancel', { bubbles: true, cancelable: true }));
    out.descendant = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
    return out;
  });
  const kept = { open: true, dismissing: null };
  expect(res).toEqual({
    none: { open: true, dismissing: 'play' },
    closeAndShowModal: kept,
    attributeAndShowModal: kept,
    attributeOnly: kept,
    refusedRequest: kept,
    descendant: kept,
  });
}, 30_000);

// A dialog opened in the document, closed, moved into a shadow root and reopened still plays its authored exit on
// Escape and on a synchronous requestClose(), while a listener before the exit that closes and reopens it still leaves
// the new opening open.
chromeTest('an authored exit plays when a dialog moves into a shadow root and reopens', async () => {
  const browser = await suiteBrowser('chromium');
  const server = runtimeServer();
  try {
    const p = await browser.newPage();
    await p.goto(server.url.href);
    await p.evaluate(async () => {
      const { placePopovers } = await import('/host/web/navigation/popover.js');
      placePopovers();
      const css = window.__css = '<style>@keyframes fade { to { opacity: 0 } } dialog[data-exact-dismissing="play"] { animation: fade 10s linear both; }</style>';
      document.head.insertAdjacentHTML('beforeend', css);
      const make = (mode, beforeOpen) => {
        const d = document.createElement('dialog');
        d.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
        let reopen = false;
        if (beforeOpen) d.addEventListener('cancel', () => { if (reopen) { reopen = false; d.close(); d.showModal(); } });
        document.body.append(d);
        d.showModal();
        d.close();
        const host = document.createElement('div');
        document.body.append(host);
        const shadow = host.attachShadow({ mode });
        shadow.innerHTML = window.__css;
        shadow.append(d);
        return { d, armReopen: () => { reopen = true; } };
      };
      window.__openShadow = make('open', false);
      window.__openShadow.d.showModal();
      window.__make = make;
    });
    await p.keyboard.press('Escape');
    const res = await p.evaluate(() => {
      const out = {};
      {
        const { d } = window.__openShadow;
        out.escapePlay = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
        d.getAnimations().forEach(a => a.finish());
      }
      {
        const { d } = window.__make('closed', false);
        d.showModal();
        d.requestClose();
        out.closedSync = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
        d.close();
      }
      {
        const { d, armReopen } = window.__make('open', true);
        d.showModal();
        armReopen();
        d.requestClose();
        out.shadowReopenSync = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
        d.close();
      }
      {
        const d = document.createElement('dialog');
        d.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
        const host = document.createElement('div');
        document.body.append(d, host);
        const shadow = host.attachShadow({ mode: 'closed' });
        shadow.innerHTML = window.__css;
        d.addEventListener('cancel', () => { d.open = false; shadow.append(d); d.open = true; }, { once: true });
        d.showModal();
        d.requestClose();
        out.moveDuringCancel = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
        d.remove();
      }
      {
        const d = document.createElement('dialog'), pop = document.createElement('div');
        pop.setAttribute('popover', 'manual');
        d.append(pop);
        d.style.setProperty('--exact-exit-animation', 'fade 10s linear both');
        const host = document.createElement('div');
        document.body.append(d, host);
        d.showModal();
        pop.showPopover();
        const shadow = host.attachShadow({ mode: 'open' });
        shadow.innerHTML = window.__css;
        shadow.moveBefore(d, null);
        shadow.addEventListener('cancel', () => pop.hidePopover(), true);
        d.requestClose();
        out.moveBeforeMidDispatchWatch = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
        d.remove();
      }
      window.__shadowReopen = window.__make('closed', true);
      window.__shadowReopen.d.showModal();
      window.__shadowReopen.armReopen();
      return out;
    });
    await p.keyboard.press('Escape');
    res.shadowReopenEscape = await p.evaluate(() => {
      const { d } = window.__shadowReopen;
      return { open: d.open, dismissing: d.getAttribute('data-exact-dismissing') };
    });
    expect(res).toEqual({
      escapePlay: { open: true, dismissing: 'play' },
      closedSync: { open: true, dismissing: 'play' },
      shadowReopenSync: { open: true, dismissing: null },
      moveDuringCancel: { open: true, dismissing: null },
      moveBeforeMidDispatchWatch: { open: true, dismissing: 'play' },
      shadowReopenEscape: { open: true, dismissing: null },
    });
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 30_000);

// A nested DOM event dispatched while another commit is writing joins that commit with no active event: its
// preventDefault() and stopPropagation() neither mutate the inner event after dispatchEvent() returns nor reorder
// ahead of earlier commands and the tree update, and never touch the outer event.
chromeTest('a nested keydown during an active commit neither mutates the event nor reorders commands', async () => {
  const res = await inRuntime(async () => {
    await import('/host/web-js/resources.js');
    const rt = await import('/host/web-js/rt.js');
    const ev = await import('/host/web-js/events.js');
    const cmds = await import('/host/web-js/commands.js');
    const order = [];
    rt.useCommands({
      focus: () => () => order.push('focus'),
      preventDefault: (...a) => { const run = cmds.preventDefault(...a); return () => { order.push('preventDefault'); run(); }; },
      stopPropagation: (...a) => { const run = cmds.stopPropagation(...a); return () => { order.push('stopPropagation'); run(); }; },
    });
    const el = document.createElement('button');
    document.querySelector('#exact-root').append(el);
    ev.on(el, 'key', () => rt.commit(() => {
      rt.C('focus', ['a']);
      rt.C('preventDefault', []);
      rt.C('stopPropagation', []);
    }, 'key'), ev.onKey);
    const out = {};
    {
      const inner = new KeyboardEvent('keydown', { key: 'a', cancelable: true });
      let dispatched, preventedAtReturn, stoppedAtReturn;
      rt.commit(() => {
        dispatched = el.dispatchEvent(inner);
        preventedAtReturn = inner.defaultPrevented;
        stoppedAtReturn = !!inner.$stopped;
      }, 'outer');
      out.noOuterEvent = {
        dispatched,
        preventedAtReturn,
        stoppedAtReturn,
        preventedAfter: inner.defaultPrevented,
        stoppedAfter: !!inner.$stopped,
        order: order.splice(0),
      };
    }
    {
      const outer = new KeyboardEvent('keydown', { key: 'b', cancelable: true });
      const inner = new KeyboardEvent('keydown', { key: 'a', cancelable: true });
      ev.withEvent(outer, null, () => rt.commit(() => {
        el.dispatchEvent(inner);
      }, 'outer-key'));
      out.outerNotMutated = {
        outerPrevented: outer.defaultPrevented,
        outerStopped: !!outer.$stopped,
        innerPrevented: inner.defaultPrevented,
        innerStopped: !!inner.$stopped,
        order: order.splice(0),
      };
    }
    {
      const outer = new KeyboardEvent('keydown', { key: 'c', cancelable: true });
      const inner = new KeyboardEvent('keydown', { key: 'a', cancelable: true });
      ev.withEvent(outer, null, () => rt.commit(() => {
        el.dispatchEvent(inner);
        rt.C('preventDefault', []);
      }, 'outer-key-veto'));
      out.outerStillActs = {
        outerPrevented: outer.defaultPrevented,
        innerPrevented: inner.defaultPrevented,
        order: order.splice(0),
      };
    }
    return out;
  });
  expect(res).toEqual({
    noOuterEvent: {
      dispatched: true,
      preventedAtReturn: false,
      stoppedAtReturn: false,
      preventedAfter: false,
      stoppedAfter: false,
      order: ['focus', 'preventDefault', 'stopPropagation'],
    },
    outerNotMutated: {
      outerPrevented: false,
      outerStopped: false,
      innerPrevented: false,
      innerStopped: false,
      order: ['focus', 'preventDefault', 'stopPropagation'],
    },
    outerStillActs: {
      outerPrevented: true,
      innerPrevented: false,
      order: ['preventDefault', 'focus', 'preventDefault', 'stopPropagation'],
    },
  });
}, 30_000);

// A dialog whose owner ended (for instance, inside an exiting `if` ancestor) or was retired by work due when cancel
// arrived cannot veto Escape; a host command (focus) runs after Writes, so a focus listener calling requestClose()
// can still be refused by cancel.
chromeTest('a retired dialog cannot veto Escape while a post-Writes focus requestClose can still be refused', async () => {
  const res = await inRuntime(async () => {
    await import('/host/web-js/resources.js');
    const rt = await import('/host/web-js/rt.js');
    const ev = await import('/host/web-js/events.js');
    const cmds = await import('/host/web-js/commands.js');
    rt.useCommands({
      preventDefault: cmds.preventDefault,
      focus: cmds.focus,
    });
    const root = document.querySelector('#exact-root');
    const out = {};
    // 1. Owner ends while dialog stays connected (as under an exiting `if` ancestor): listener is unregistered.
    {
      const d = document.createElement('dialog');
      root.append(d);
      let vetoCalls = 0, plainCalls = 0;
      const own = rt.scope(() => {
        ev.on(d, 'cancel', () => rt.commit(() => { vetoCalls++; rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
        ev.on(d, 'cancel', () => rt.commit(() => { plainCalls++; }, 'cancel-plain'));
      });
      d.showModal();
      rt.end(own);
      d.requestClose();
      out.retiredConnected = { open: d.open, vetoCalls, plainCalls };
      d.remove();
    }
    // 2. Work due when cancel arrives retires the dialog's owner while keeping it connected: gated after drainDue().
    {
      rt.clock.agent = true;
      rt.clock.now = 0;
      const d = document.createElement('dialog');
      root.append(d);
      let vetoCalls = 0;
      const own = rt.scope(() => {
        ev.on(d, 'cancel', () => rt.commit(() => { vetoCalls++; rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
      });
      d.showModal();
      rt.every(0, () => { rt.end(own); return true; }, false, 'retire');
      d.requestClose();
      out.retiredByDue = { open: d.open, vetoCalls };
      d.remove();
      rt.clock.agent = false;
    }
    // 3. A host command (focus) runs after Writes ends, so a DOM focus listener calling requestClose() can still be vetoed.
    {
      const d = document.createElement('dialog'), btn = document.createElement('button'), field = document.createElement('input');
      field.id = 'post-writes-field';
      d.append(btn, field);
      root.append(d);
      let vetoCalls = 0;
      ev.on(d, 'cancel', () => rt.commit(() => { vetoCalls++; rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
      d.showModal();
      field.addEventListener('focus', () => d.requestClose(), { once: true });
      rt.commit(() => { rt.C('focus', ['post-writes-field']); }, 'focus-cmd');
      out.postWritesFocus = { open: d.open, vetoCalls };
      d.remove();
      field.remove();
    }
    return out;
  });
  expect(res).toEqual({
    retiredConnected: { open: false, vetoCalls: 0, plainCalls: 0 },
    retiredByDue: { open: false, vetoCalls: 0 },
    postWritesFocus: { open: true, vetoCalls: 1 },
  });
}, 30_000);

// A dialog's cancel action refuses inside the browser's dispatch. A close request made while another commit is writing
// joins that commit, as any event's action does then, so it refuses nothing: the dialog closes at once, keeping its
// returnValue, and later requests, a close on the same dialog and the next commit come after it in order.
chromeTest('a close request made while another commit writes joins that commit and is not refused', async () => {
  const res = await inRuntime(async () => {
    // resources.js first: rt.js then loads before it, and must not read the provenance resources.js declares.
    await import('/host/web-js/resources.js');
    const rt = await import('/host/web-js/rt.js');
    const ev = await import('/host/web-js/events.js');
    const cmds = await import('/host/web-js/commands.js');
    rt.useCommands({ preventDefault: cmds.preventDefault });
    const root = document.querySelector('#exact-root'), out = {};
    const dialog = () => {
      const d = document.createElement('dialog');
      root.append(d);
      d.showModal();
      return d;
    };
    const refusing = (d, n) => ev.on(d, 'cancel', () => rt.commit(() => { rt.W(n, n() + 1); rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
    const seen = d => {
      const events = [];
      d.addEventListener('cancel', e => events.push([e.cancelable, e.defaultPrevented]));
      return events;
    };
    {
      const d = dialog(), n = rt.sig(0);
      refusing(d, n);
      const events = seen(d);
      d.requestClose('discard');
      out.alone = { open: d.open, n: n(), events };
    }
    {
      const d = dialog(), n = rt.sig(0);
      refusing(d, n);
      const events = seen(d);
      let openAtReturn = null;
      rt.commit(() => { d.requestClose('discard'); openAtReturn = d.open; }, 'outer');
      out.nested = { openAtReturn, open: d.open, returnValue: d.returnValue, n: n(), events };
    }
    {
      const d = dialog(), order = [];
      ev.on(d, 'cancel', () => rt.commit(() => { order.push('cancel'); rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
      ev.on(d, 'close', () => rt.commit(() => { order.push('close'); }, 'close'));
      rt.commit(() => { d.requestClose(); d.dispatchEvent(new Event('close')); }, 'outer');
      out.order = order;
    }
    {
      const first = Array.from({ length: 400 }, dialog), then = Array.from({ length: 400 }, dialog), later = rt.sig(0);
      let ran = 0, followed = 0;
      first.forEach((d, i) => ev.on(d, 'cancel', () => rt.commit(() => { ran++; then[i].requestClose(); rt.C('preventDefault', []); }, 'first'), ev.onCancel));
      then.forEach(d => ev.on(d, 'cancel', () => rt.commit(() => { followed++; rt.C('preventDefault', []); }, 'then'), ev.onCancel));
      rt.commit(() => { for (const d of first) d.requestClose(); }, 'outer');
      rt.commit(() => { rt.W(later, 1); }, 'later');
      out.many = { ran, followed, open: [...first, ...then].filter(d => d.open).length, later: later(), poisoned: rt.Poisoned };
    }
    return out;
  });
  expect(res).toEqual({
    alone: { open: true, n: 1, events: [[true, true]] },
    nested: { openAtReturn: false, open: false, returnValue: 'discard', n: 1, events: [[true, false]] },
    order: ['cancel', 'close'],
    many: { ran: 400, followed: 400, open: 0, later: 1, poisoned: false },
  });
}, 30_000);

// An `id` two live elements carry names the first in tree order, as `getElementById` takes it, and the journal says
// so, as on the native hosts: for `showModal`, `close`, and a popover command's source. A leaving element is not one.
chromeTest('a shared id names the first in tree order and the journal says so', async () => {
  const res = await inRuntime(async () => {
    const { modalCommand, popoverCommand } = await import('/host/web/navigation/popover.js');
    const { liveById } = await import('/host/web/navigation/routes.js');
    document.body.insertAdjacentHTML('beforeend', '<dialog id="edit"></dialog><dialog id="edit"></dialog>'
      + '<div id="menu" popover></div><div id="menu" popover data-exiting></div><button id="at"></button><button id="at"></button>');
    const said = [];
    const say = (line) => said.push(line);
    modalCommand(liveById('edit'), 'edit', 'showModal', say);
    const opened = [...document.querySelectorAll('dialog')].map((d) => d.open);
    modalCommand(liveById('edit'), 'edit', 'close', say);
    popoverCommand('showPopover', 'menu', 'at', say);
    return { opened, closed: [...document.querySelectorAll('dialog')].some((d) => d.open), said };
  });
  const note = (what) => `${what}: 2 elements have that id; it names the first in tree order`;
  expect(res).toEqual({
    opened: [true, false],
    closed: false,
    said: [note('showModal "edit"'), note('close "edit"'), note('showPopover source "at"')],
  });
}, 30_000);

// A nested commit triggered during `settle()` (e.g. a custom element constructed while `PrepareTasks` prepares a
// branch) lands its writes, sends and derives in the same commit; a nested refusal or cycle rolls back the whole
// commit cleanly with no uncaught page errors, and a nested commit during rollback is refused.
chromeTest('nested commits during settle land writes, roll back on failure, and refuse cycles', async () => {
  const res = await inRuntime(async () => {
    const rt = await import('/host/web-js/rt.js');
    const ev = await import('/host/web-js/events.js');
    const cmds = await import('/host/web-js/commands.js');
    const sched = await import('/host/web-js/schedule.js');
    rt.useCommands({ preventDefault: cmds.preventDefault });
    sched.ownedTasks();
    const root = document.querySelector('#exact-root');
    const pageErrors = [];
    addEventListener('error', e => pageErrors.push(e.message));
    const out = {};

    // 1. Custom element in a PrepareTasks branch triggers both focus() and dialog.requestClose() during settle().
    {
      const show = rt.sig(false), focused = rt.sig(0), cancelled = rt.sig(0);
      const summary = rt.memo(() => `${focused()}:${cancelled()}`);
      const d = document.createElement('dialog'), field = document.createElement('input');
      d.append(document.createElement('button'), field);
      root.append(d);
      d.showModal();
      ev.on(field, 'focus', () => rt.commit(() => { rt.W(focused, focused() + 1); rt.C('preventDefault', []); }, 'focus'), ev.onFocus);
      ev.on(d, 'cancel', () => rt.commit(() => { rt.W(cancelled, cancelled() + 1); rt.C('preventDefault', []); }, 'cancel'), ev.onCancel);
      let trigger = null;
      customElements.define('x-settle-trigger', class extends HTMLElement {
        constructor() { super(); trigger?.(); }
      });
      const host = document.createElement('div');
      root.append(host);
      rt.when(host, show, p => { p.append(document.createElement('x-settle-trigger')); });
      rt.commit(() => {}, 'mount');
      trigger = () => { field.focus(); d.requestClose(); };
      const ok = rt.commit(() => rt.W(show, true), 'open');
      out.landed = { ok, show: show(), focused: focused(), cancelled: cancelled(), summary: summary(), open: d.open };
      d.remove(); host.remove();
    }

    // 2. A nested commit during settle() that throws a Refusal inside dispatchEvent rolls back the outer commit without page errors.
    {
      const show = rt.sig(false), outer = rt.sig('before'), nested = rt.sig(0);
      const d = document.createElement('dialog');
      root.append(d);
      d.showModal();
      ev.on(d, 'cancel', () => rt.commit(() => {
        rt.W(nested, 1);
        throw new rt.Refusal('nested cancel failed');
      }, 'cancel'), ev.onCancel);
      let arm = false;
      customElements.define('x-settle-fail', class extends HTMLElement {
        constructor() { super(); if (arm) { arm = false; d.requestClose(); } }
      });
      const host = document.createElement('div');
      root.append(host);
      rt.when(host, show, p => { p.append(document.createElement('x-settle-fail')); });
      rt.commit(() => {}, 'mount');
      arm = true;
      const ok = rt.commit(() => { rt.W(outer, 'after'); rt.W(show, true); }, 'outer-fail');
      out.refused = { ok, outer: outer(), show: show(), nested: nested(), why: rt.refused()?.message };
      d.remove(); host.remove();
    }

    // 3. An infinite cycle of nested commits during settle() refuses at the pass bound and rolls back cleanly.
    {
      const step = rt.sig(0);
      const bump = rt.memo(() => {
        const n = step();
        if (n > 0) rt.commit(() => rt.W(step, n + 1), 'loop');
        return n;
      });
      rt.commit(() => {}, 'mount');
      const ok = rt.commit(() => rt.W(step, 1), 'start-loop');
      out.cycle = { ok, step: step(), bump: bump(), why: rt.refused()?.message, poisoned: rt.Poisoned };
    }

    // 4. A nested commit attempted during rollback (Restoring) is refused without clobbering the outer refusal.
    {
      const gate = rt.sig(0), side = rt.sig(0);
      let armed = false, rollbackResult = null;
      rt.memo(() => {
        const g = gate();
        if (g === 1) throw new rt.Refusal('outer boom');
        if (armed && g === 0 && rollbackResult === null) rollbackResult = rt.commit(() => rt.W(side, 99), 'during-restore');
        return g;
      });
      rt.commit(() => {}, 'mount');
      armed = true;
      const ok = rt.commit(() => rt.W(gate, 1), 'trigger-rollback');
      out.restoring = { ok, gate: gate(), side: side(), rollbackResult, why: rt.refused()?.message };
    }

    out.pageErrors = pageErrors;
    return out;
  });
  expect(res).toEqual({
    landed: { ok: true, show: true, focused: 1, cancelled: 1, summary: '1:1', open: false },
    refused: { ok: false, outer: 'before', show: false, nested: 0, why: 'nested cancel failed' },
    cycle: { ok: false, step: 0, bump: 0, why: 'nested commits did not settle', poisoned: false },
    restoring: { ok: false, gate: 0, side: 0, rollbackResult: false, why: 'outer boom' },
    pageErrors: [],
  });
}, 30_000);
