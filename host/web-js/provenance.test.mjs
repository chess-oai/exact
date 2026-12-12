import { afterAll, beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { runtimeSource } from '../web/tests/stand-ins.mjs';
import { webCompiler } from './module.mjs';

const root = resolve(import.meta.dir, '../..');

function normalizedGrants(spec) {
  const { cmd, pre, env } = webCompiler();
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-prov-grants-'));
  const input = resolve(scratch, 'grants.txt');
  writeFileSync(input, spec);
  const run = spawnSync(cmd, [...pre, 'normalize-grants', input], { env, cwd: root, encoding: 'utf8' });
  rmSync(scratch, { recursive: true, force: true });
  if (run.status !== 0) throw new Error(run.stderr || 'normalize-grants failed');
  return JSON.parse(run.stdout);
}

const fixtureGrants = normalizedGrants('net.fetch http://192.168.1.40\nsecret.keep provenance');

function runtimeServer() {
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
      if (path === '/ts-source.js') {
        return new Response(
          `import { fetch } from '/host/web-js/ts-fetch.js';
async function writeStore(store) {
  const value = await new Promise(resolve => { globalThis.__resumeStoreWrite = resolve; });
  store.set('provenance', value);
  return value;
}
async function readStoreLater(store, read) {
  await Promise.resolve();
  const value = store.get('provenance') ?? '';
  const write = await new Promise(read);
  if (write !== undefined) store.set('provenance', write);
  return value;
}
export const answer = (name, args, store) => {
  if (name === 'hold') return new Promise(resolve => { globalThis.__resolveHold = resolve; });
  if (name === 'readStore') {
    const read = globalThis.__storeRead;
    if (!read) return store.get('provenance') ?? '';
    delete globalThis.__storeRead;
    return readStoreLater(store, read);
  }
  if (name === 'writeStore') return writeStore(store);
  if (name === 'writeAfterAnswer') {
    void writeStore(store);
    return 'done';
  }
  if (name === 'localFetch') return fetch('http://192.168.1.40/ping').then(() => 'sent', e => e.message);
  if (name === 'afterAwaitFetch') return new Promise(r => { globalThis.__resumeFetch = r; }).then(() => fetch('http://192.168.1.40/ping').then(() => 'sent', e => e.message));
  return 'ok';
};
export const tools = {
  async waitTool(args, store) {
    if (args.late) {
      void writeStore(store);
      return 'done';
    }
    const value = await new Promise(resolve => { globalThis.__resolveTool = resolve; });
    if (value !== undefined) store.set('provenance', value);
    return 'done';
  },
};`,
          { headers: { 'content-type': 'text/javascript' } },
        );
      }
      if (path === '/ts-data-fixture.js') {
        const body = runtimeSource('ts-data.js')
          .replace('__APP_TS__', '/ts-source.js')
          .replace('__AUTH_IMPORT__', '')
          .replace('__AUTH_INSTALL__', '')
          .replace("'__FETCH_MODULE__'", "'/host/web-js/ts-fetch.js'")
          .replaceAll("'./", "'/host/web-js/")
          .replaceAll('"./', '"/host/web-js/')
          .replaceAll("'../web/", "'/host/web/");
        return new Response(body, { headers: { 'content-type': 'text/javascript' } });
      }
      if (path === '/host/web-js/admission-data.js') {
        return new Response(
          `import { createGrantSet } from '/host/web-js/admission.js'; export const tsGrantSet = createGrantSet(${JSON.stringify(fixtureGrants)});`,
          { headers: { 'content-type': 'text/javascript' } },
        );
      }
      if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
      const local = resolve(root, '.' + path);
      const file = existsSync(local) ? local : resolve(root, 'host/web', path.split('/').pop());
      return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
    },
  });
}

let server, browser;
beforeAll(async () => {
  server = runtimeServer();
  browser = await suiteBrowser();
});
afterAll(async () => {
  await browser?.close();
  server?.stop(true);
});

async function inPage(fn, { originUrl = null } = {}) {
  const page = await browser.newPage();
  try {
    if (originUrl) {
      await page.route(`${originUrl}/**`, async route => {
        const url = new URL(route.request().url());
        const res = await fetch(new URL(url.pathname + url.search, server.url));
        await route.fulfill({
          status: res.status,
          headers: Object.fromEntries(res.headers),
          body: Buffer.from(await res.arrayBuffer()),
        });
      });
      await page.goto(`${originUrl}/?agent`);
    } else {
      await page.goto(server.url.href + '?agent');
    }
    return await page.evaluate(fn);
  } finally {
    await page.close();
  }
}

test('origin: {"none": [...]} refuses matching causes including joined sets, and foreground refuses action', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { modules } = await import('/host/web-js/modules.js');
    rt.clock.agent = true;
    rt.data.grants = 'device.lab';
    const labPerm = { name: 'lab', status: 'labStatus', field: 'state', denied: 'NotAllowedError', asks: { available: true } };
    modules({
      noToolWake: ['lab.noToolWake', true, { origin: { none: ['tool', 'wake'] }, default: { ok: true } }, { ok: 'b' }],
      noDevice: ['lab.noDevice', true, { origin: { none: ['device'] }, default: { ok: true } }, { ok: 'b' }],
      fgOnly: ['lab.fgOnly', true, { foreground: true, default: { ok: true } }, { ok: 'b' }],
      appOnly: ['lab.appOnly', true, { origin: 'app', default: { ok: true } }, { ok: 'b' }],
      labStatus: ['lab.labStatus', false, { permission: labPerm, default: { available: true, state: 'prompt' } }, { available: 'b', state: ['e', ['granted', 'prompt', 'denied', 'unknown']] }],
      promptCall: ['lab.promptCall', true, { origin: 'app', permission: labPerm, default: { ok: true } }, { ok: 'b' }, 'always'],
    });
    const callIn = (origin, send) => rt.Origin.run(origin, () => exact.extensions.call({ extension: 'lab', send }));
    const appOk = await callIn('app', 'noToolWake');
    const toolRefused = await callIn('tool', 'noToolWake');
    const wakeRefused = await callIn('wake', 'noToolWake');
    const devOnNoToolWake = await callIn('device', 'noToolWake');
    const devRefused = await callIn('device', 'noDevice');
    const actionFg = await callIn('action', 'fgOnly');
    // Join device + tool: folded origin is 'device', while 'tool' remains among causes.
    const joined = rt.Origin.join(rt.Origin.device(), rt.Origin.ofOrigin('tool'));
    const joinedRefused = await rt.Origin.as(joined, () => exact.extensions.call({ extension: 'lab', send: 'noToolWake' }));
    // A live background action passes origin: 'app' without UI, but still cannot open a permission prompt or foreground UI.
    const liveAction = rt.Origin.backgroundAction(-7);
    const savedWakeLive = rt.Origin.wakeLive;
    rt.Origin.wakeLive = id => id === -7;
    const liveActionApp = await rt.Origin.as(liveAction, () => exact.extensions.call({ extension: 'lab', send: 'appOnly' }));
    const liveActionPrompt = await rt.Origin.as(liveAction, () => exact.extensions.call({ extension: 'lab', send: 'promptCall' }));
    const liveActionFg = await rt.Origin.as(liveAction, () => exact.extensions.call({ extension: 'lab', send: 'fgOnly' }));
    rt.Origin.wakeLive = savedWakeLive;
    const endedActionApp = await rt.Origin.as(liveAction, () => exact.extensions.call({ extension: 'lab', send: 'appOnly' }));
    return { appOk, toolRefused, wakeRefused, devOnNoToolWake, devRefused, actionFg, joinedRefused, liveActionApp, liveActionPrompt, liveActionFg, endedActionApp };
  });
  expect(result.appOk).toEqual({ ok: true });
  expect(result.toolRefused).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.wakeRefused).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.devOnNoToolWake).toEqual({ ok: true });
  expect(result.devRefused).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.actionFg).toEqual({ error: 'NotAllowedError' });
  expect(result.joinedRefused).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.liveActionApp).toEqual({ ok: true });
  expect(result.liveActionPrompt).toEqual({ error: 'NotAllowedError' });
  expect(result.liveActionFg).toEqual({ error: 'NotAllowedError' });
  expect(result.endedActionApp).toEqual({ error: 'NotAllowedError', message: 'person-required' });
});

test('data-code module calls fold held tickets, open streams, awaiting tool handlers, ignore let-go tickets, and refuse with no cause', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    await import('/host/web-js/ts-link.js');
    const { modules } = await import('/host/web-js/modules.js');
    const tsData = await import('/ts-data-fixture.js');
    rt.clock.agent = true;
    rt.data.grants = 'device.cam device.model';
    const seen = [];
    const camPerm = { name: 'camera', status: 'camStatus', field: 'state', denied: 'NotAllowedError', asks: { available: true } };
    let handleInvoke = null;
    modules(
      {
        camStatus: ['cam.camStatus', false, { permission: camPerm, default: { available: true, state: 'granted' } }, { available: 'b', state: ['e', ['granted', 'prompt', 'denied', 'unknown']] }],
        snap: ['cam.snap', true, { origin: 'app', permission: camPerm, default: { ok: true } }, { ok: 'b' }, 'always'],
        noTool: ['cam.noTool', true, { origin: { none: ['tool'] }, default: { ok: true } }, { ok: 'b' }],
        noDevice: ['cam.noDevice', true, { origin: { none: ['device'] }, default: { ok: true } }, { ok: 'b' }],
        openSession: ['model.openSession', true, { handles: { id: 'session' }, handlers: 'tools[]', implementation: true }, { id: 's' }, '', { tools: '[s' }],
        forkSession: ['model.forkSession', true, { handles: { id: 'session' }, handlersFrom: 'from', implementation: true }, { id: 's' }, '', { from: 's' }],
      },
      {
        model: async () => ({
          implementation: ctx => {
            handleInvoke = ctx.invoke;
            return {
              openSession: () => ({ id: 's1' }),
              forkSession: () => ({ id: 's2' }),
            };
          },
        }),
      },
    );
    exact.extensions.prefer({ permission: { camera: 'granted' } });
    tsData.install(rt.data);
    const flush = async () => { for (let i = 0; i < 16; i++) await Promise.resolve(); };
    // 1. No cause and nothing in flight -> refused person-required (device origin).
    const uncaused = await exact.extensions.call({ extension: 'cam', send: 'snap' });
    // 2. Pending tool ticket in Resources vs let-go tool ticket.
    const arg = rt.sig(0);
    let resolveToolReq, resolveAppReq, streamDeliver;
    const origAnswer = rt.data.answer;
    rt.data.answer = (source, args, ...rest) => {
      if (source === 'pending') {
        return { promise: new Promise(resolve => { if (args[0] === 1) resolveToolReq = resolve; else resolveAppReq = resolve; }) };
      }
      if (source === 'liveStream') {
        return {
          stream: (deliver, ctl) => {
            streamDeliver = deliver;
            return new Promise(() => {});
          },
        };
      }
      if (source === 'par') {
        return { promise: new Promise(resolve => { seen.push(resolve); }) };
      }
      return origAnswer(source, args, ...rest);
    };
    let r, s, par;
    rt.mount(() => {
      r = rt.res('r', 'pending', () => [arg()], 'init', [0], 's', '', true);
      s = rt.res('s', 'liveStream', () => [arg()], 'init', [0], 's', '', true);
      par = rt.mut('par', rt.sig(''), [], 's', 2);
      r();
      s();
    });
    // Ask r under tool origin so its ticket is held with tool cause.
    rt.Origin.run('tool', () => rt.commit(() => rt.W(arg, 1)));
    const whileToolTicket = await exact.extensions.call({ extension: 'cam', send: 'snap' });
    // Deliver the first stream message on s so the stream stays open.
    streamDeliver({ v: 'msg1', more: true });
    await flush();
    // Let go of r's tool ticket by switching arg to 2 under app; the old tool promise stays unsettled.
    rt.Origin.run('app', () => rt.commit(() => { rt.W(arg, 2); }));
    const afterToolLetGo = await exact.extensions.call({ extension: 'cam', send: 'snap' });
    // Open a device-origin stream and deliver its first message so it stays open beside r's app ticket.
    rt.Origin.run('device', () => rt.commit(() => rt.R(s)));
    streamDeliver({ v: 'dev-msg', more: true });
    await flush();
    const whileOpenDeviceStream = await exact.extensions.call({ extension: 'cam', send: 'snap' });
    // Close the device stream by refreshing s under app and resolving it immediately.
    rt.Origin.run('app', () => rt.commit(() => rt.R(s)));
    streamDeliver({ v: 'app-end', more: false });
    await flush();
    // Parallel mutation with a held tool ticket alongside an app ticket.
    rt.Origin.run('tool', () => rt.commit(() => rt.M(par, 'par', [])));
    const whileParallelTool = await exact.extensions.call({ extension: 'cam', send: 'snap' });
    seen.pop()('done');
    await flush();
    // Resolve app ticket on r so nothing is in flight before testing data.tool handler.
    resolveAppReq('done');
    await flush();
    // 3. Awaiting module-invoked data.tool handler whose handle came from a device call + handlersFrom.
    await rt.Origin.run('device', () => exact.extensions.call({ extension: 'model', send: 'openSession', args: { tools: ['waitTool'] } }));
    await rt.Origin.run('app', () => exact.extensions.call({ extension: 'model', send: 'forkSession', args: { from: 's1' } }));
    const handlerPromise = handleInvoke('s2', 'waitTool', {});
    await flush();
    const whileHandlerNoTool = await exact.extensions.call({ extension: 'cam', send: 'noTool' });
    const whileHandlerNoDevice = await exact.extensions.call({ extension: 'cam', send: 'noDevice' });
    globalThis.__resolveTool();
    await handlerPromise;
    return {
      uncaused,
      whileToolTicket,
      afterToolLetGo,
      whileOpenDeviceStream,
      whileParallelTool,
      whileHandlerNoTool,
      whileHandlerNoDevice,
    };
  });
  expect(result.uncaused).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.whileToolTicket).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.afterToolLetGo).toEqual({ ok: true });
  expect(result.whileOpenDeviceStream).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.whileParallelTool).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.whileHandlerNoTool).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.whileHandlerNoDevice).toEqual({ error: 'NotAllowedError', message: 'person-required' });
});

test('data-code fetches with prompt risk take the least privileged cause in flight and refuse with no cause', async () => {
  const result = await inPage(async () => {
    globalThis.fetch = async (url, init) => {
      const req = new Request(url, init);
      const res = new Response('sent');
      Object.defineProperty(res, 'url', { value: req.url });
      return res;
    };
    const rt = await import('/host/web-js/rt.js');
    await import('/host/web-js/ts-link.js');
    const tsData = await import('/ts-data-fixture.js');
    const tsFetch = await import('/host/web-js/ts-fetch.js');
    const spaces = await import('/host/web/address-space.js');
    rt.clock.agent = true;
    spaces.setSpaceState('local', 'prompt');
    spaces.setSpaceState('loopback', 'prompt');
    tsData.install(rt.data);
    const arg = rt.sig(0), fetchArg = rt.sig(0);
    let holdRes, fetchRes;
    rt.mount(() => {
      holdRes = rt.res('h', 'hold', () => [arg()], 'init', [0], 's', '', true);
      fetchRes = rt.res('f', 'afterAwaitFetch', () => [fetchArg()], 'init', [0], 's', '', true);
      holdRes();
      fetchRes();
    });
    const settled = r => new Promise(resolve => {
      if (!r.p()) return resolve();
      const check = () => { if (!r.p()) { rt.After.splice(rt.After.indexOf(check), 1); resolve(); } };
      rt.After.push(check);
    });
    // 1. Standalone fetch with no cause and nothing in flight is refused person-required.
    const uncaused = await tsFetch.fetch('http://192.168.1.40/ping').then(() => 'sent', e => e.message);
    // 2. App fetch after await while a tool ticket is in flight is refused person-required.
    rt.Origin.run('tool', () => rt.commit(() => rt.W(arg, 1)));
    rt.Origin.run('app', () => rt.commit(() => rt.W(fetchArg, 1)));
    const wait1 = settled(fetchRes);
    globalThis.__resumeFetch();
    await wait1;
    const whileToolHeld = fetchRes();
    // 3. Letting go of the tool ticket without settling __resolveHold lets the app fetch through.
    rt.Origin.run('app', () => rt.commit(() => { rt.W(arg, 0); rt.W(fetchArg, 2); }));
    const wait2 = settled(fetchRes);
    globalThis.__resumeFetch();
    await wait2;
    const afterToolLetGo = fetchRes();
    return { uncaused, whileToolHeld, afterToolLetGo };
  }, { originUrl: 'https://public.example' });
  expect(result).toEqual({
    uncaused: 'NotAllowedError: person-required',
    whileToolHeld: 'NotAllowedError: person-required',
    afterToolLetGo: 'sent',
  });
});

test('a late store write has the cause of a data-code call made then, capped by the answer that wrote', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    await import('/host/web-js/ts-link.js');
    await import('/host/web-js/store.js');
    const { install } = await import('/ts-data-fixture.js');
    const { modules } = await import('/host/web-js/modules.js');
    const { gated } = await import('/host/web-js/schedule.js');
    const { dropTimers } = await import('/host/web-js/ts-fetch.js');
    install(rt.data);
    rt.data.grants = 'device.model';
    let handleInvoke;
    modules({
      appOnly: ['lab.appOnly', true, { origin: 'app', default: { ok: true } }, { ok: 'b' }],
      openSession: ['model.openSession', true, { handles: { id: 'session' }, handlers: 'tools[]', implementation: true }, { id: 's' }, '', { tools: '[s' }],
    }, {
      model: async () => ({ implementation: ctx => {
        handleInvoke = ctx.invoke;
        return { openSession: () => ({ id: 's1' }) };
      } }),
    });

    const allowed = rt.sig(null), useWaitingReader = rt.sig(false);
    const waitingArgs = Object.assign(() => [], { gate: useWaitingReader });
    let reader, waitingReader, writer, held, probe, cause;
    rt.mount(() => {
      reader = rt.res('reader', 'readStore', () => [], undefined, undefined, 's', '');
      waitingReader = rt.res('waitingReader', 'readStore', waitingArgs, undefined, undefined, 's', '');
      writer = rt.mut('writer', rt.sig(''), [], 's');
      held = rt.mut('held', rt.sig(''), [], 's');
      probe = rt.mut('probe', allowed, [], { ok: 'b' });
      reader();
      waitingReader();
    });
    const shown = () => useWaitingReader() ? waitingReader() : reader();
    gated(1, () => rt.commit(() => {
      const { origin, none, input } = rt.Origin.cause();
      cause = { origin, none, input };
      rt.M(probe, 'appOnly', []);
    }), true, false, () => shown() !== '', shown, 'probe');

    const after = condition => new Promise(resolve => {
      if (condition()) return resolve();
      const check = () => {
        if (!condition()) return;
        rt.After.splice(rt.After.indexOf(check), 1);
        resolve();
      };
      rt.After.push(check);
    });
    const checkWrite = async (value, publish) => {
      cause = null;
      const reread = after(() => shown() === value);
      await publish(value);
      await reread;
      rt.advance(rt.clock.now + 1, false);
      await after(() => !probe.p() && !writer.p());
      return { ...cause, outcome: probe.e()?.[1] ?? allowed()?.[0] };
    };
    const send = (slot, source) => rt.commit(() => rt.M(slot, source, []));
    const startWrite = (origin, slot = writer, input = false) => {
      rt.Origin.run(origin, () => send(slot, 'writeStore'), input);
      return globalThis.__resumeStoreWrite;
    };
    const resumeApp = startWrite('app', writer, true);
    const sentWithInput = writer.ticket.call.input;
    const app = await checkWrite('app', resumeApp);
    const peer = await checkWrite('peer', value => rt.Store.peer('provenance', value));
    const peerAsk = reader.r.askCause.origin;

    const directWrite = value => rt.Store.set('provenance', value);
    rt.Origin.asNone(() => send(held, 'hold'));
    const noCauseTicket = await checkWrite('no-cause ticket', directWrite);
    const noCauseAsk = reader.r.askCause.origin;
    const appWithUnrelatedTicket = await checkWrite('app with a held ticket', startWrite('app'));
    const appWithUnrelatedTicketAsk = reader.r.askCause.origin;
    const finishHold = async () => {
      globalThis.__resolveHold('done');
      await after(() => !held.p());
    };
    await finishHold();
    const uncaused = await checkWrite('direct', directWrite);

    rt.Origin.run('app', () => send(writer, 'writeAfterAnswer'));
    const settledFacade = await checkWrite('settled facade', globalThis.__resumeStoreWrite);

    await rt.Origin.as(rt.Origin.modelTool(), () => exact.extensions.call({ extension: 'model', send: 'openSession', args: { tools: ['waitTool'] } }));
    rt.Origin.run('app', () => send(held, 'hold'));
    await handleInvoke('s1', 'waitTool', { late: true });
    const toolHandler = await checkWrite('settled tool handler', globalThis.__resumeStoreWrite);
    const noCause = await checkWrite('no-cause scope', value => rt.Origin.asNone(() => directWrite(value)));
    const noCauseScopeAsk = reader.r.askCause.origin;
    const untracedWithAppTicket = await checkWrite('untraced with app ticket', directWrite);

    const batch = await checkWrite('batch', value => {
      // Only the middle write adds a restriction. Its tool scope ends before the flush.
      directWrite('before tool');
      rt.Origin.as(rt.Origin.modelTool(), () => directWrite('after tool'));
      directWrite(value);
    });
    await finishHold();

    const resumeLetGo = startWrite('tool', held);
    const letGoCall = held.ticket.call;
    rt.Origin.run('app', () => send(held, 'hold'));
    dropTimers(letGoCall, true);
    const letGo = await checkWrite('let go', resumeLetGo);

    const askWaitingReader = change => {
      const storeRead = new Promise(resolve => { globalThis.__storeRead = resolve; });
      rt.Origin.run('app', () => rt.commit(change));
      return storeRead;
    };
    // The first ask reads after yielding, so only the ticket has seen the read when the tool writes.
    const finishRead = await askWaitingReader(() => rt.W(useWaitingReader, true));
    const readTicket = waitingReader.r.ticket;
    rt.Origin.asNone(() => directWrite('no cause, reader in flight'));
    await Promise.resolve();
    const noCauseKept = readTicket.cause.origin;
    const handler = handleInvoke('s1', 'waitTool', {});
    let sameTicket, keptAsk, keptCall;
    const inFlight = await checkWrite('in flight', async value => {
      globalThis.__resolveTool(value);
      await handler;
      sameTicket = waitingReader.p() && waitingReader.r.ticket === readTicket;
      keptAsk = waitingReader.r.askCause.origin;
      keptCall = readTicket.cause.call;
      finishRead();
    });

    const refreshReader = () => rt.R(waitingReader);
    const resumeRetiredReader = await askWaitingReader(refreshReader);
    startWrite('tool')('before refresh');
    await after(() => !writer.p());
    rt.Origin.run('app', () => rt.commit(refreshReader));
    // The app ticket gives the retired reader's write an app floor. Its old ticket still carries the tool cause.
    const retiredReader = await checkWrite('retired reader', resumeRetiredReader);
    await finishHold();
    return {
      sentWithInput, app, peer, peerAsk, noCauseTicket, noCauseAsk, appWithUnrelatedTicket, appWithUnrelatedTicketAsk,
      uncaused, settledFacade, toolHandler, noCause, noCauseScopeAsk, untracedWithAppTicket, batch, letGo,
      noCauseKept, sameTicket, keptAsk, keptCall, inFlight, retiredReader,
    };
  });
  const refused = 'lab.appOnly: NotAllowedError: person-required';
  const app = { origin: 'app', none: false, input: false, outcome: true };
  const tool = { origin: 'tool', none: false, input: false, outcome: refused };
  const device = { origin: 'device', none: false, input: false, outcome: refused };
  const none = { ...device, none: true };
  expect(result).toEqual({
    sentWithInput: true,
    app,
    peer: none,
    peerAsk: 'app',
    noCauseTicket: device,
    noCauseAsk: 'device',
    appWithUnrelatedTicket: device,
    appWithUnrelatedTicketAsk: 'device',
    uncaused: device,
    settledFacade: device,
    toolHandler: tool,
    noCause: none,
    noCauseScopeAsk: 'tool',
    untracedWithAppTicket: app,
    batch: tool,
    letGo: tool,
    noCauseKept: 'app',
    sameTicket: true,
    keptAsk: 'tool',
    keptCall: false,
    inFlight: tool,
    retiredReader: tool,
  });
});

test('a deferred view-transition tail restores its commit origin and causes', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { tools } = await import('/host/web-js/calls.js');
    rt.clock.agent = true;
    const seen = [];
    rt.useCommands({
      postMessage: () => name => { seen.push([name, rt.Origin.now(), rt.Origin.current?.call ?? false, rt.Invocation.id]); },
    });
    const side = rt.sig(false);
    const panel = text => parent => {
      const el = document.createElement('div');
      el.textContent = text;
      el.dataset.sharedElement = 'panel';
      el.style.setProperty('--exact-layout-transition', '20 0 linear');
      parent.append(el);
      rt.useShared(); rt.pr(el);
    };
    rt.mount(root => rt.when(root, side, panel('new'), panel('old')));
    await rt.pieces();
    const gate = Promise.withResolvers();
    document.startViewTransition = cb => {
      const ready = gate.promise.then(() => { cb(); });
      return { ready, finished: ready, updateCallbackDone: ready, skipTransition() {} };
    };
    tools({
      flip: [() => rt.act(() => { rt.W(side, true); rt.C('postMessage', ['flipped']); }), {}, 'writes', [false, false, true], 'Flip.'],
    });
    // Also check a deferred wake commit (invocation id 0, origin 'wake').
    const { call } = exact.calls.call({ tool: 'flip' });
    for (let i = 0; i < 16; i++) await Promise.resolve();
    rt.Origin.run('app', () => rt.commit(() => {}));
    gate.resolve();
    for (let i = 0; i < 32; i++) await Promise.resolve();
    const gate2 = Promise.withResolvers();
    document.startViewTransition = cb => {
      const ready = gate2.promise.then(() => { cb(); });
      return { ready, finished: ready, updateCallbackDone: ready, skipTransition() {} };
    };
    rt.Origin.run('wake', () => rt.commit(() => { rt.W(side, false); rt.C('postMessage', ['woke']); }));
    rt.Origin.run('app', () => rt.commit(() => {}));
    gate2.resolve();
    for (let i = 0; i < 32; i++) await Promise.resolve();
    return { seen, callState: exact.calls.called(call).outcome };
  });
  expect(result.seen).toEqual([
    ['flipped', 'tool', true, 1],
    ['woke', 'wake', false, 0],
  ]);
  expect(result.callState).toBe('ok');
});

test('a resource ask waiting for data.ready keeps, joins, replaces, and clears its deferred cause', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    rt.clock.agent = true;
    const asked = [];
    let ready = false;
    rt.data.answer = (source, args) => {
      if (!ready) return null;
      asked.push([source, args[0], rt.Origin.now(), rt.Origin.current?.causes ?? null]);
      return { v: `${source}:${args[0]}` };
    };
    const open = rt.sig(false), a1 = rt.sig(1), a2 = rt.sig(1), a3 = rt.sig(1), gateOpen = rt.sig(true);
    let r1, r2, r3, r4;
    rt.mount(() => {
      r1 = rt.res('r1', 's1', Object.assign(() => [a1()], { gate: () => open() }), undefined, undefined, 's', 'ph');
      r2 = rt.res('r2', 's2', () => [a2()], undefined, undefined, 's', 'ph');
      r3 = rt.res('r3', 's3', Object.assign(() => [a3()], { gate: () => open() }), undefined, undefined, 's', 'ph');
      r4 = rt.res('r4', 's4', Object.assign(() => [1], { gate: () => gateOpen() }), undefined, undefined, 's', 'ph');
      r1(); r2(); r3(); r4();
    });
    // r1: asked under tool before data.ready; asks under tool at data.ready.
    rt.Origin.run('tool', () => rt.commit(() => rt.W(open, true)));
    // r2: asked at boot under app, then re-asked at [1] under wake before ready; joins wake + app.
    rt.Origin.run('wake', () => rt.commit(() => rt.R(r2)));
    // r3: asked under tool at [1], then app changes args to [2] before ready; replaced with app.
    rt.Origin.run('app', () => rt.commit(() => rt.W(a3, 2)));
    // r4: asked at boot, re-asked under device, then gate closes before ready; cleared before reopening under app.
    rt.Origin.run('device', () => rt.commit(() => rt.R(r4)));
    rt.Origin.run('app', () => rt.commit(() => rt.W(gateOpen, false)));
    ready = true;
    for (const f of rt.data.q.splice(0)) f();
    // Re-open r4 under app after data.ready.
    rt.Origin.run('app', () => rt.commit(() => rt.W(gateOpen, true)));
    return asked;
  });
  const bySource = Object.fromEntries(result.map(([s, arg, origin, causes]) => [s, { arg, origin, causes }]));
  expect(bySource.s1.origin).toBe('tool');
  expect(bySource.s2.origin).toBe('wake');
  expect(bySource.s2.causes & 18).toBe(18); // wake (2) | app (16)
  expect(bySource.s3.origin).toBe('app');
  expect(bySource.s3.arg).toBe(2);
  expect(bySource.s4.origin).toBe('app');
});

test('D7a: tool-armed gated task, timer, and sequence ended keep tool cause and skip commands even after call ends', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { tools } = await import('/host/web-js/calls.js');
    const { modules } = await import('/host/web-js/modules.js');
    const { gated } = await import('/host/web-js/schedule.js');
    const { install: installSounds } = await import('/host/web-js/sounds.js');
    const { sequence } = await import('/host/web-js/transport.js');
    installSounds([]);
    rt.clock.agent = true;
    rt.data.grants = 'device.camera';
    const field = document.createElement('input');
    field.id = 'field';
    document.body.append(field);
    rt.useCommands({ focus: () => id => document.getElementById(id)?.focus() });
    const camPerm = { name: 'camera', status: 'cameraStatus', field: 'state', denied: 'NotAllowedError', asks: { available: true } };
    modules({
      cameraStatus: ['camera.cameraStatus', false, { permission: camPerm, default: { available: true, state: 'prompt' } }, { available: 'b', state: ['e', ['granted', 'prompt', 'denied', 'unknown']] }],
      getUserMedia: ['camera.getUserMedia', true, { origin: 'app', permission: camPerm, default: { ok: true } }, { ok: 'b' }, 'always'],
    });
    const ticking = rt.sig(false), playing = rt.sig(false);
    let camMut, camErr = null, seqFocusWorked = null, timerOrigin = null;
    rt.mount(() => {
      camMut = rt.mut('cam', rt.sig(null), [], { ok: 'b' });
    });
    gated(2000, () => rt.commit(() => {
      rt.C('focus', ['field']);
      rt.M(camMut, 'getUserMedia', [{}]);
    }, 'beat'), true, false, ticking, null, 'countdown');
    sequence([[
      playing,
      null,
      () => [[[[0, 1, 60, 0.5, 'sine', 0, 0]]], 120, 0, 0, '', ''],
      () => rt.commit(() => { rt.C('focus', ['field']); seqFocusWorked = document.activeElement?.id === 'field'; }, 'seq ended'),
      'intro',
    ]]);
    tools({
      start: [() => rt.act(() => {
        rt.W(ticking, true);
        rt.W(playing, true);
        rt.every(500, () => { timerOrigin = rt.Origin.now(); return true; }, true, 'oneShot');
      }), {}, 'writes', [false, false, true], 'Start countdown.'],
    });
    const { call } = exact.calls.call({ tool: 'start' });
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const callAfterStart = exact.calls.called(call);
    // The tool call has ended (`ok`); advance 2500 ms so the one-shot timer, sequence ended, and countdown fire.
    rt.advance(2500, false);
    for (let i = 0; i < 32; i++) await Promise.resolve();
    camErr = camMut.e();
    return {
      callOutcome: callAfterStart.outcome,
      callSkipped: callAfterStart.skipped,
      activeId: document.activeElement?.id ?? '',
      timerOrigin,
      holds: exact.extensions.holds().length,
      camErr,
      journalFocus: rt.journal.filter(l => l.includes('focus: skipped in a tool call')).length,
    };
  });
  expect(result.callOutcome).toBe('ok');
  expect(result.callSkipped).toEqual([]);
  expect(result.activeId).toBe('');
  expect(result.timerOrigin).toBe('tool');
  expect(result.holds).toBe(0);
  expect(result.camErr?.[0]).toBe('NotAllowedError');
  expect(result.journalFocus).toBeGreaterThanOrEqual(2); // countdown + sequence ended
});

test('D7a: person DOM press runs as app while device/wake requests are in flight, while data code folds them', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { modules } = await import('/host/web-js/modules.js');
    const { on, onPress } = await import('/host/web-js/events.js');
    rt.clock.agent = true;
    rt.data.grants = 'device.camera device.sensor';
    const camPerm = { name: 'camera', status: 'cameraStatus', field: 'state', denied: 'NotAllowedError', asks: { available: true } };
    let resolveDeviceReq, raisePing;
    rt.data.answer = () => ({ promise: new Promise(resolve => { resolveDeviceReq = resolve; }) });
    let pingMut, camMut, btn;
    modules(
      {
        cameraStatus: ['camera.cameraStatus', false, { permission: camPerm, default: { available: true, state: 'prompt' } }, { available: 'b', state: ['e', ['granted', 'prompt', 'denied', 'unknown']] }],
        getUserMedia: ['camera.getUserMedia', true, { origin: 'app', permission: camPerm, default: { ok: true } }, { ok: 'b' }, 'always'],
        startSensor: ['sensor.startSensor', true, { implementation: true }, { ok: 'b' }],
      },
      {
        sensor: async () => ({
          implementation: ctx => {
            raisePing = () => ctx.emit('ping', []);
            return { startSensor: () => ({ ok: true }) };
          },
        }),
      },
      {},
      { 'sensor.ping': [() => rt.act(() => rt.M(pingMut, 'deviceWork', [])), 'emit', 4, [], 'onPing'] },
    );
    rt.mount(root => {
      pingMut = rt.mut('ping', rt.sig(''), [], 's');
      camMut = rt.mut('cam', rt.sig(null), [], { ok: 'b' });
      btn = document.createElement('button');
      on(btn, 'press', rt.act(() => rt.M(camMut, 'getUserMedia', [{}])), onPress);
      root.append(btn);
    });
    // Load sensor implementation and emit a genuine device event whose handler sends an in-flight request.
    await rt.Origin.run('app', () => exact.extensions.call({ extension: 'sensor', send: 'startSensor' }));
    raisePing();
    for (let i = 0; i < 16; i++) await Promise.resolve();
    // 1. Data-code call while device request is in flight is refused person-required (device origin).
    const dataWhileDevice = await exact.extensions.call({ extension: 'camera', send: 'getUserMedia' });
    // 2. Person click on a DOM button while device request is in flight runs as app and holds for permission.
    btn.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const holdsAfterPress = exact.extensions.holds().length;
    const camErrAfterPress = camMut.e();
    resolveDeviceReq('done');
    return { dataWhileDevice, holdsAfterPress, camErrAfterPress };
  });
  expect(result.dataWhileDevice).toEqual({ error: 'NotAllowedError', message: 'person-required' });
  expect(result.holdsAfterPress).toBe(1);
  expect(result.camErrAfterPress).toBeNull();
});

test('D7a: observed events (img load, exactPage) run as app while page shows and device while hidden', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { modules } = await import('/host/web-js/modules.js');
    const { on } = await import('/host/web-js/events.js');
    const { page } = await import('/host/web-js/facts.js');
    rt.clock.agent = true;
    rt.data.grants = 'device.camera';
    const camPerm = { name: 'camera', status: 'cameraStatus', field: 'state', denied: 'NotAllowedError', asks: { available: true } };
    modules({
      cameraStatus: ['camera.cameraStatus', false, { permission: camPerm, default: { available: true, state: 'prompt' } }, { available: 'b', state: ['e', ['granted', 'prompt', 'denied', 'unknown']] }],
      getUserMedia: ['camera.getUserMedia', true, { origin: 'app', permission: camPerm, default: { ok: true } }, { ok: 'b' }, 'always'],
    });
    page({ pg: [['visibilityState']] });
    const seen = [];
    let camMut, img, pgRes;
    rt.mount(root => {
      pgRes = rt.res('pg', 'exactPage', () => [], undefined, undefined, ['s'], '');
      pgRes();
      camMut = rt.mut('cam', rt.sig(null), [], { ok: 'b' });
      img = document.createElement('img');
      on(img, 'load', rt.act(() => {
        seen.push(rt.Origin.now());
        rt.M(camMut, 'getUserMedia', [{}]);
      }));
      root.append(img);
    });
    // 1. Page visible: img load runs as app and holds camera permission.
    img.dispatchEvent(new Event('load'));
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const visibleHolds = exact.extensions.holds().length;
    exact.extensions.answer({ op: 'tap', ticket: exact.extensions.holds()[0].ticket, choice: 'cancel' });
    for (let i = 0; i < 16; i++) await Promise.resolve();
    // 2. Page hidden: img load runs as device and refuses camera person-required.
    exact.page.prefer({ 'visibility-state': 'hidden' });
    img.dispatchEvent(new Event('load'));
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const hiddenHolds = exact.extensions.holds().length;
    const hiddenErr = camMut.e();
    return { seen, visibleHolds, hiddenHolds, hiddenErr };
  });
  expect(result.seen).toEqual(['app', 'device']);
  expect(result.visibleHolds).toBe(1);
  expect(result.hiddenHolds).toBe(0);
  expect(result.hiddenErr?.[0]).toBe('NotAllowedError');
});

test('D7a (#710): JS target refuses hidden-page window-showing commands from tool timers, background actions, and cold calls', async () => {
  const result = await inPage(async () => {
    const rt = await import('/host/web-js/rt.js');
    const { tools } = await import('/host/web-js/calls.js');
    const { page } = await import('/host/web-js/facts.js');
    rt.clock.agent = true;
    const field = document.createElement('input');
    field.id = 'field';
    document.body.append(field);
    const ran = [];
    rt.useCommands({
      focus: () => id => {
        if (id == null) ran.push('window:focus');
        else {
          ran.push(`el:focus:${id}`);
          document.getElementById(id)?.focus();
        }
      },
      reload: () => id => ran.push(id == null ? 'window:reload' : `frame:reload:${id}`),
      relaunch: () => () => ran.push('window:relaunch'),
      panel: () => () => ran.push('window:panel'),
      openDevTools: () => id => ran.push(`window:devtools:${id}`),
    });
    page({ pg: [['visibilityState']] });
    rt.mount(() => {
      const pg = rt.res('pg', 'exactPage', () => [], undefined, undefined, ['s'], '');
      pg();
    });
    tools({
      arm: [() => rt.act(() => {
        rt.every(50, () => rt.commit(() => {
          rt.C('focus', []);
          rt.C('focus', ['field']);
          rt.C('reload', []);
          rt.C('relaunch', []);
          rt.C('panel', []);
          rt.C('openDevTools', ['frame']);
        }, 'tool timer'), true, 'bring');
      }), {}, 'writes', [false, false, true], 'Arm timer.'],
      showNow: [() => rt.act(() => {
        rt.C('focus', []);
      }), {}, 'writes', [false, false, true], 'Show now.'],
    });

    // 1. Tool arms a timer, call ends, page hides, timer fires bare focus() and other window commands.
    const { call } = exact.calls.call({ tool: 'arm' });
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const armOutcome = exact.calls.called(call).outcome;
    exact.page.prefer({ 'visibility-state': 'hidden' });
    rt.advance(50, false);
    const ranAfterToolTimer = [...ran];

    // 2. Background action on a hidden page refuses bare focus() and window commands, keeps element focus and frame reload.
    rt.Origin.as(rt.Origin.backgroundAction(0), () => rt.commit(() => {
      rt.C('focus', []);
      rt.C('focus', ['field']);
      rt.C('reload', []);
      rt.C('reload', ['frame']);
      rt.C('relaunch', []);
    }, 'bg hidden'));
    const ranAfterBg = [...ran];

    // 3. Cold hidden call records `focus` in `skipped` AND logs hidden-page refusal.
    const cold = exact.calls.call({ tool: 'showNow', cold: true, hidden: true });
    for (let i = 0; i < 16; i++) await Promise.resolve();
    const coldReceipt = exact.calls.called(cold.call);

    // 4. Person and device causes are still allowed bare focus() on a hidden page.
    rt.Origin.as(rt.Origin.person(), () => rt.commit(() => rt.C('focus', []), 'person hidden'));
    rt.Origin.as(rt.Origin.device(), () => rt.commit(() => rt.C('focus', []), 'device hidden'));

    return {
      armOutcome,
      ranAfterToolTimer,
      ranAfterBg,
      ranFinal: ran,
      coldReceipt,
      toolHiddenFocus: rt.journal.filter(l => l.includes('focus: refused: hidden page (tool call)')).length,
      toolHiddenReload: rt.journal.filter(l => l.includes('reload: refused: hidden page (tool call)')).length,
      toolHiddenRelaunch: rt.journal.filter(l => l.includes('relaunch: refused: hidden page (tool call)')).length,
      toolHiddenPanel: rt.journal.filter(l => l.includes('panel: refused: hidden page (tool call)')).length,
      toolHiddenDevtools: rt.journal.filter(l => l.includes('openDevTools: refused: hidden page (tool call)')).length,
      bgHiddenFocus: rt.journal.filter(l => l.includes('focus: refused: hidden page (background action)')).length,
      bgHiddenRelaunch: rt.journal.filter(l => l.includes('relaunch: refused: hidden page (background action)')).length,
    };
  });
  expect(result.armOutcome).toBe('ok');
  expect(result.ranAfterToolTimer).toEqual([]);
  expect(result.ranAfterBg).toEqual(['el:focus:field', 'frame:reload:frame']);
  expect(result.ranFinal).toEqual(['el:focus:field', 'frame:reload:frame', 'window:focus', 'window:focus']);
  expect(result.coldReceipt.skipped).toEqual(['focus']);
  expect(result.toolHiddenFocus).toBe(2); // timer + cold call
  expect(result.toolHiddenReload).toBe(1);
  expect(result.toolHiddenRelaunch).toBe(1);
  expect(result.toolHiddenPanel).toBe(1);
  expect(result.toolHiddenDevtools).toBe(1);
  expect(result.bgHiddenFocus).toBe(1);
  expect(result.bgHiddenRelaunch).toBe(1);
});

test('D7a (#710): JS target cold --call URL boots hidden under tool cause so startup timers cannot show the window', async () => {
  const page = await browser.newPage();
  try {
    await page.goto(new URL('/?agent=1&coldCall=1', server.url).href);
    const result = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { tools } = await import('/host/web-js/calls.js');
      const { page } = await import('/host/web-js/facts.js');
      const ran = [];
      rt.useCommands({ focus: () => id => ran.push(id == null ? 'window:focus' : `el:${id}`) });
      page({ pg: [['visibilityState']] });
      let pg;
      rt.mount(() => {
        pg = rt.res('pg', 'exactPage', () => [], undefined, undefined, { visibilityState: 's' }, ['']);
        pg();
        rt.every(5, () => rt.commit(() => rt.C('focus', []), 'startup bring'), true, 'bring');
      });
      const bootVis = pg()?.[0] ?? null;
      const reportedVis = exact.page.read()['visibility-state'];
      tools({
        nop: [() => rt.act(() => {}), {}, 'writes', [false, false, true], 'No-op.'],
      });
      const { call } = exact.calls.call({ tool: 'nop', cold: true, hidden: true });
      for (let i = 0; i < 16; i++) await Promise.resolve();
      const outcome = exact.calls.called(call).outcome;
      rt.advance(5, false);
      return {
        bootVis,
        reportedVis,
        outcome,
        ran,
        refused: rt.journal.filter(l => l.includes('focus: refused: hidden page (tool call)')).length,
      };
    });
    expect(result.bootVis).toBe('hidden');
    expect(result.reportedVis).toBe('hidden');
    expect(result.outcome).toBe('ok');
    expect(result.ran).toEqual([]);
    expect(result.refused).toBe(1);
  } finally {
    await page.close();
  }
});
