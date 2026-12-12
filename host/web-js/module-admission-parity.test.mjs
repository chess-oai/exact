// Web JS module admission parity with the runner (LLP 1133.002 D14, LLP 1133.004 D5, LLP 1133.017 D3)
// and routeless route-matcher decoupling (LLP 1047.002 D1).
import { test, expect } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { rolldown } from 'rolldown';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const root = resolve(import.meta.dir, '../..');

function moduleServer() {
  return Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (path.endsWith('/admission-data.js')) return new Response("import { createGrantSet } from './admission.js'; export const tsGrantSet = createGrantSet(null);", { headers: { 'content-type': 'text/javascript' } });
    const local = resolve(root, '.' + path);
    const file = existsSync(local) ? local : resolve(root, 'host/web', path.split('/').at(-1));
    return existsSync(file) ? new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } }) : new Response('Not found', { status: 404 });
  } });
}

test('JS target matches runner admission on mixed-app scopes, undeclared options, record admits, and input+colour order', async () => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      const { createGrantSet, setAppGrantSet } = await import('/host/web-js/admission.js');
      const { networkGrantTuple } = await import('/host/web/navigation/network.js');
      const seal = entries => {
        const body = JSON.stringify({ version: 1, entries, error: null });
        const hash = new TextEncoder().encode(body).reduce((h, b) => BigInt.asUintN(64, (h ^ BigInt(b)) * 1099511628211n), 14695981039346656037n).toString(16).padStart(16, '0');
        return createGrantSet({ version: 1, entries, error: null, seal: hash });
      };
      rt.clock.agent = true;
      // Mixed app: app.ts holds only `fs.read app:/data`, while Rust holds `device.reach` and `net.fetch https://api.example`.
      const tsScope = seal([[1, 'fs.read app:/data', ['fs-read', 'app:', 'data'], null]]);
      const rustScope = seal([
        [1, 'device.reach', null, null],
        [2, 'net.fetch https://api.example', networkGrantTuple(['net.fetch', 'https://api.example']), null],
      ]);
      rt.data.grants = setAppGrantSet(tsScope, rustScope);

      const actionType = ['?', ['[', { id: 's', title: 's', destructive: ['?', 'b'] }]];
      modules({
        // 1. Mixed-app caller grant narrowing on an unsupported answerless send and a supported send.
        pin: ['reach.pin', true, { effect: true, nameGrants: ['device.reach'], unsupported: ['web'], set: { state: 'pinned', value: true } }, 'u', '', {}],
        read: ['reach.read', false, { nameGrants: ['device.reach'], default: 'ok' }, 's', '', {}],
        // 2. Declared-only option validation (`declares` / `declared`), both supported and unsupported.
        notify: ['notify.show', true, {
          effect: true,
          declares: { actions: true },
          declared: { actions: [[{ id: 'reply', title: 'Reply', destructive: null }]] },
          set: { state: 'notified', value: true },
        }, 'u', '', { actions: actionType }],
        notifyOff: ['notify.showOff', true, {
          effect: true,
          unsupported: ['web'],
          declares: { actions: true },
          declared: { actions: [[{ id: 'reply', title: 'Reply', destructive: null }]] },
        }, 'u', '', { actions: actionType }],
        // 3. Record-option URL and path grants (`admits`), including nested list fields (`parts[].path`).
        job: ['bg.job', true, {
          effect: true,
          admits: { requests: { url: 'net.fetch', 'parts[].path': 'fs.read' } },
          set: { state: 'queued', value: true },
        }, 'u', '', {}],
        // 4. `origin: "input"` + `colorOptions`: colour parsing runs before input origin, matching runner.
        paint: ['ui.paint', true, {
          effect: true,
          origin: 'input',
          colorOptions: ['accent'],
          set: { state: 'painted', value: true },
        }, 'u', '', { accent: 's' }],
      });

      const start = rt.journal.length;
      // Mixed app: TS scope lacks `device.reach`, so both unsupported effect and supported read refuse grant-missing without noting absence.
      const tsPin = await exact.extensions.call({ extension: 'reach', send: 'pin', args: {} }, () => true, false, tsScope);
      const tsRead = await exact.extensions.call({ extension: 'reach', source: 'read', args: {} }, () => true, false, tsScope);
      const mixedLines = rt.journal.slice(start);
      // Contract (unscoped, union grants) has `device.reach`, so the unsupported send notes absence once.
      const contractPin = await exact.extensions.call({ extension: 'reach', send: 'pin', args: {} });
      const afterContract = rt.journal.slice(start);

      // Undeclared option values.
      const undeclaredBad = await exact.extensions.call({ extension: 'notify', send: 'show', args: { actions: [{ id: 'other', title: 'Other' }] } });
      const undeclaredGood = await exact.extensions.call({ extension: 'notify', send: 'show', args: { actions: [{ id: 'reply', title: 'Reply' }] } });
      const undeclaredAbsent = await exact.extensions.call({ extension: 'notify', send: 'showOff', args: { actions: [{ id: 'other', title: 'Other' }] } });

      // Record option `admits`: userinfo, unlisted URL, unlisted nested path, narrowed TS scope missing net.fetch, and admitted union call.
      const admitUserinfo = await exact.extensions.call({ extension: 'bg', send: 'job', args: { requests: [{ url: 'https://user:pass@api.example/v1' }] } });
      const admitBadUrl = await exact.extensions.call({ extension: 'bg', send: 'job', args: { requests: [{ url: 'https://evil.example/v1' }] } });
      const admitBadPath = await exact.extensions.call({ extension: 'bg', send: 'job', args: { requests: [{ url: 'https://api.example/v1', parts: [{ path: 'app:/cache/nope.txt' }] }] } });
      const admitNarrowScope = await exact.extensions.call({ extension: 'bg', send: 'job', args: { requests: [{ url: 'https://api.example/v1', parts: [{ path: 'app:/data/ok.txt' }] }] } }, () => true, false, tsScope);
      const admitOk = await exact.extensions.call({ extension: 'bg', send: 'job', args: { requests: [{ url: 'https://api.example/v1', parts: [{ path: 'app:/data/ok.txt' }] }] } });

      // Input origin + colour option: invalid colour outside input rejects TypeError before input origin check, valid colour rejects person-required.
      const badColor = await exact.extensions.call({ extension: 'ui', send: 'paint', args: { accent: 'not-a-color' } }, () => true, false);
      const goodColorNoInput = await exact.extensions.call({ extension: 'ui', send: 'paint', args: { accent: '#ff0000' } }, () => true, false);

      return {
        tsPin,
        tsRead,
        notedOnTsRefusal: mixedLines.some(l => l.includes('not supported on web')),
        tsGrantRefusals: mixedLines.filter(l => l.includes('grant-missing (device.reach)')).length,
        contractPin,
        notedOnContract: afterContract.filter(l => l.includes('pin: not supported on web, where each call does nothing')).length,
        undeclaredBad,
        undeclaredGood,
        undeclaredAbsent,
        admitUserinfo,
        admitBadUrl,
        admitBadPath,
        admitNarrowScope,
        admitOk,
        badColor,
        goodColorNoInput,
      };
    });

    expect(result).toEqual({
      tsPin: { error: 'NotAllowedError' },
      tsRead: { error: 'NotAllowedError' },
      notedOnTsRefusal: false,
      tsGrantRefusals: 2,
      contractPin: { error: 'NotSupportedError' },
      notedOnContract: 1,
      undeclaredBad: { error: 'TypeError', message: 'actions not declared: only a literal the app\'s Contract writes declares them' },
      undeclaredGood: null,
      undeclaredAbsent: { error: 'NotSupportedError' },
      admitUserinfo: { error: 'NotAllowedError' },
      admitBadUrl: { error: 'NotAllowedError' },
      admitBadPath: { error: 'NotAllowedError' },
      admitNarrowScope: { error: 'NotAllowedError' },
      admitOk: null,
      badColor: { error: 'TypeError', message: 'accent is no CSS colour' },
      goodColorNoInput: { error: 'NotAllowedError', message: 'person-required' },
    });
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 60000);

test('routeless plans link no router.js through reach.js, marks.js, or rt.js routeAt', async () => {
  const entry = [
    "import { reach } from './host/web-js/reach.js';",
    "import { Routes, routeAt, routeMatches } from './host/web-js/rt.js';",
    "globalThis.out = [reach, Routes.length, routeAt('/a'), routeMatches('/a')];",
  ].join('\n');
  const bundle = await rolldown({
    input: 'entry',
    cwd: root,
    tsconfig: false,
    external: [/navigation\.js$/],
    plugins: [{
      name: 'entry',
      resolveId(id, importer) {
        if (id === 'entry' || id === './names.js' || id === './draw.js') return id;
        if (importer && id.startsWith('./')) {
          const direct = resolve(importer, '..', id);
          if (existsSync(direct)) return direct;
          const web = resolve(root, 'host/web', id.slice(2));
          if (existsSync(web)) return web;
        }
        return null;
      },
      load(id) {
        if (id === 'entry') return entry;
        if (id === './names.js') return 'export const sourceTypes = {};';
        if (id === './draw.js') return 'export const drawer = null;';
        return null;
      },
    }],
  });
  try {
    const code = (await bundle.generate({ format: 'es', minify: true })).output[0].code;
    expect(code).not.toContain('carryRouter');
    expect(code).not.toContain('stripShareIdParam');
    expect(code).not.toContain('matchPattern');
  } finally {
    await bundle.close();
  }
});

test.each([false, true])('an unsupported statement does nothing, notes once, and admits first (agent: %p)', async agent => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async agent => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = agent;
      rt.data.grants = 'device.hint\n';
      let hintCalls = 0, askCalls = 0;
      const note = 'hint: not supported on web, where each call does nothing';
      modules({
        hint: ['hint.hint', true, { effect: true, implementation: true, unsupported: ['web'], nameGrants: ['device.hint'], checks: [{ nonEmpty: ['label'], error: 'TypeError' }], set: { state: 'seen', value: true } }, 'u', '', { label: 's' }],
        ask: ['hint.ask', true, { unsupported: ['web'], default: false }, 'b', '', {}],
      }, { hint: async () => ({ implementation: () => ({ hint() { hintCalls++; }, ask() { askCalls++; return true; } }) }) });
      const start = rt.journal.length;
      rt.Hosts.hint('app', { label: 'ok' });
      rt.Hosts.hint('app', { label: '' });
      const fromData = await exact.extensions.call({ extension: 'hint', send: 'hint', args: { label: '' } });
      const lines = rt.journal.slice(start);
      const declared = exact.extensions.declared();
      const askAnswer = await exact.extensions.call({ extension: 'hint', send: 'ask', args: {} });
      rt.data.grants = '';
      modules({ gated: ['gated.gated', true, { effect: true, unsupported: ['web'], nameGrants: ['device.gated'] }, 'u', '', {}] }, {});
      const gatedStart = rt.journal.length;
      rt.Hosts.gated('app', {});
      const gatedData = await exact.extensions.call({ extension: 'gated', send: 'gated', args: {} });
      const gatedLines = rt.journal.slice(gatedStart);
      return {
        noteCount: lines.filter(l => l.includes(note)).length,
        anyRefused: lines.some(l => l.includes('refused')),
        hintCalls,
        askCalls,
        fromData,
        seen: declared.seen,
        askAnswer,
        gatedData,
        gatedGrantMissing: gatedLines.filter(l => l.includes('refused, grant-missing (device.gated)')).length,
        gatedNoted: gatedLines.some(l => l.includes('not supported on web')),
      };
    }, agent);
    expect(result).toEqual({
      noteCount: 1,
      anyRefused: false,
      hintCalls: 0,
      askCalls: agent ? 0 : 1,
      fromData: { error: 'NotSupportedError' },
      seen: null,
      askAnswer: agent ? { error: 'NotSupportedError' } : true,
      gatedData: { error: 'NotAllowedError' },
      gatedGrantMissing: 2,
      gatedNoted: false,
    });
  } finally { await browser.close(); server.stop(true); }
});

test('a statement is held to its input or person origin, where it exists and where it is declared absent', async () => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const results = await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      const prevPersonRequired = rt.Origin.personRequired;
      const out = [];
      try {
        for (const agent of [false, true]) {
          rt.clock.agent = agent;
          rt.data.grants = '';
          let implCalls = 0;
          const personRequired = [];
          rt.Origin.personRequired = owner => personRequired.push(owner);
          modules({
            inputOk: ['gate.inputOk', true, { effect: true, origin: 'input', set: { state: 'inputOk', value: true } }, 'u', '', {}],
            inputOff: ['gate.inputOff', true, { effect: true, origin: 'input', unsupported: ['web'], set: { state: 'inputOff', value: true } }, 'u', '', {}],
            personOk: ['gate.personOk', true, { effect: true, origin: 'person', set: { state: 'personOk', value: true } }, 'u', '', {}],
            personOff: ['gate.personOff', true, { effect: true, origin: 'person', unsupported: ['web'], set: { state: 'personOff', value: true } }, 'u', '', {}],
          }, {
            gate: async () => ({
              implementation: () => ({
                inputOk() { implCalls++; },
                inputOff() { implCalls++; },
                personOk() { implCalls++; },
                personOff() { implCalls++; },
              }),
            }),
          });
          const refusedStart = rt.journal.length;
          rt.Hosts.inputOk(rt.Origin.person(false), {});
          rt.Hosts.inputOff(rt.Origin.person(false), {});
          const inputOkData = await exact.extensions.call({ extension: 'gate', send: 'inputOk', args: {}, origin: 'app' });
          const inputOffData = await exact.extensions.call({ extension: 'gate', send: 'inputOff', args: {}, origin: 'app' });
          rt.Hosts.personOk(rt.Origin.callCause(7), {});
          rt.Hosts.personOff(rt.Origin.callCause(7), {});
          const personOkData = await exact.extensions.call({ extension: 'gate', send: 'personOk', args: {}, origin: 'tool' });
          const personOffData = await exact.extensions.call({ extension: 'gate', send: 'personOff', args: {}, origin: 'tool' });
          const refusedLines = rt.journal.slice(refusedStart);
          const declaredAfterRefused = exact.extensions.declared();

          const admittedStart = rt.journal.length;
          rt.Hosts.inputOff(rt.Origin.person(true), {});
          const inputOffAdmitted = await exact.extensions.call({ extension: 'gate', send: 'inputOff', args: {}, cause: rt.Origin.person(true) });
          rt.Hosts.personOff('app', {});
          const personOffAdmitted = await exact.extensions.call({ extension: 'gate', send: 'personOff', args: {}, origin: 'app' });
          const admittedLines = rt.journal.slice(admittedStart);

          out.push({
            agent,
            implCalls,
            personRequired,
            inputOkData,
            inputOffData,
            personOkData,
            personOffData,
            inputOkRefused: refusedLines.filter(l => l.includes('gate.inputOk: refused, person-required (app origin)')).length,
            inputOffRefused: refusedLines.filter(l => l.includes('gate.inputOff: refused, person-required (app origin)')).length,
            personOkRefused: refusedLines.filter(l => l.includes('gate.personOk: refused, person-required (tool origin)')).length,
            personOffRefused: refusedLines.filter(l => l.includes('gate.personOff: refused, person-required (tool origin)')).length,
            notedOnRefusal: refusedLines.some(l => l.includes('not supported on web')),
            declaredAfterRefused,
            inputOffAdmitted,
            personOffAdmitted,
            inputOffNotes: admittedLines.filter(l => l.includes('inputOff: not supported on web, where each call does nothing')).length,
            personOffNotes: admittedLines.filter(l => l.includes('personOff: not supported on web, where each call does nothing')).length,
          });
        }
      } finally {
        rt.Origin.personRequired = prevPersonRequired;
      }
      return out;
    });
    for (const r of results) {
      expect(r).toEqual({
        agent: r.agent,
        implCalls: 0,
        personRequired: [0, 0, 0, 0, 7, 7, 0, 0],
        inputOkData: { error: 'NotAllowedError', message: 'person-required' },
        inputOffData: { error: 'NotAllowedError', message: 'person-required' },
        personOkData: { error: 'PERMISSION_DENIED', message: 'person-required' },
        personOffData: { error: 'PERMISSION_DENIED', message: 'person-required' },
        inputOkRefused: 2,
        inputOffRefused: 2,
        personOkRefused: 2,
        personOffRefused: 2,
        notedOnRefusal: false,
        declaredAfterRefused: { inputOk: null, inputOff: null, personOk: null, personOff: null },
        inputOffAdmitted: { error: 'NotSupportedError' },
        personOffAdmitted: { error: 'NotSupportedError' },
        inputOffNotes: 1,
        personOffNotes: 1,
      });
    }
  } finally { await browser.close(); server.stop(true); }
});

test.each([false, true])('an overridden implementation statement stays refused (agent: %p)', async agent => {
  const server = moduleServer(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const result = await page.evaluate(async agent => {
      const rt = await import('/host/web-js/rt.js');
      const { modules } = await import('/host/web-js/modules.js');
      rt.clock.agent = agent;
      rt.data.grants = 'device.hint\n';
      let calls = 0;
      const sub = {
        effect: true,
        implementation: true,
        owner: '@fixture/second',
        implementationTargets: ['web'],
        implementationOverrides: ['web'],
        nameGrants: ['device.hint'],
        checks: [{ nonEmpty: ['label'], error: 'TypeError' }],
        set: { state: 'nudged', value: true },
      };
      modules({ nudge: ['hint.nudge', true, sub, 'u', '', { label: 's' }] }, {
        hint: async () => ({ implementation: () => ({ nudge() { calls++; } }) }),
      });
      const start = rt.journal.length;
      rt.Hosts.nudge('app', { label: '' });
      rt.Hosts.nudge('app', { label: 'ok' });
      const statementLines = rt.journal.slice(start);
      const fromData = await exact.extensions.call({ extension: 'hint', owner: '@fixture/second', send: 'nudge', args: { label: '' } });
      const allLines = rt.journal.slice(start);
      rt.data.grants = '';
      const deniedStart = rt.journal.length;
      const deniedData = await exact.extensions.call({ extension: 'hint', owner: '@fixture/second', send: 'nudge', args: { label: 'ok' } });
      const deniedLines = rt.journal.slice(deniedStart);
      return {
        statementRefused: statementLines.filter(l => l.includes('nudge: refused: NotSupportedError')).length,
        totalRefused: allLines.filter(l => l.includes('nudge: refused: NotSupportedError')).length,
        anyNoted: allLines.some(l => l.includes('not supported on')),
        calls,
        nudged: exact.extensions.declared().nudged,
        fromData,
        deniedData,
        deniedGrantMissing: deniedLines.some(l => l.includes('refused, grant-missing (device.hint)')),
      };
    }, agent);
    expect(result).toEqual({
      statementRefused: 2,
      totalRefused: 3,
      anyNoted: false,
      calls: 0,
      nudged: null,
      fromData: { error: 'NotSupportedError' },
      deniedData: { error: 'NotAllowedError' },
      deniedGrantMissing: true,
    });
  } finally { await browser.close(); server.stop(true); }
});
