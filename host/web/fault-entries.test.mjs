import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import * as faultHelpers from './faults.js';
import { fixture as wasmAgentFixture } from './glue-fixture.mjs';
import { stageRuntime } from './tests/stand-ins.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const { faultOp, faultSpecOf, parseFaults, takeSourceAnswer } = faultHelpers;
afterEach(() => { delete globalThis.__exactFaults; });

// Wire replies from the runner's source_fault_operation_replies_match_the_wire_snapshots.
const runnerSourceReplies = new Map([
  ['{"failSource":"feedWindow","times":2,"message":"down"}', '{"prefix":"feedWindow","family":"source","message":"down","times":2,"left":2,"hits":0,"armed":true,"failureHits":0}'],
  ['{"answerSource":"feedWindow","value":"ready"}', '{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":true,"failureHits":0,"hasAnswer":true,"answer":"ready"}'],
  ['{"failSource":"feedWindow"}', '{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":true,"failureHits":0}'],
  ['{"passSource":"feedWindow"}', '{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":false,"failureHits":0}'],
]);

async function withFaultAgent(target, run) {
  const saved = new Map(['document', 'location', '__exactLaunchFaults', '__exactSourceTypes', '__exact_gate_decode'].map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  mkdirSync(resolve(ROOT, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(ROOT, 'target/fault-agent-'));
  try {
    let send, direct, drops = 0;
    const runnerRequests = [];
    if (target === 'JS') {
      stageRuntime(dir, ['agent.js'], {
        'navigation.js': { animationClock: '() => ({ register() {}, seek() {} })' },
        'held.js': { Open: 'new Set()' },
        'perf.js': {},
      });
      writeFileSync(resolve(dir, 'names.js'), "export default {}; export const types = {}; export const sourceTypes = { feedWindow: [[], 's'] };");
      writeFileSync(resolve(dir, 'faults.js'), 'export * from ' + JSON.stringify(new URL('./faults.js', import.meta.url).href));
      const { Open } = await import(resolve(dir, 'held.js'));
      Open.add({ ctl: { signal: {}, active: () => true, streamUrl: '/stream', abort: () => { drops++; } } });
      globalThis.document = { querySelector: () => null, querySelectorAll: () => [], addEventListener() {} };
      const exact = { clock: { now: 0 }, After: [], resources: [], commit: fn => fn() };
      const { install } = await import(resolve(dir, 'agent.js'));
      send = async op => { if (!exact.agentSettled) install(exact); return exact.agentSettled(op); };
    } else {
      const f = wasmAgentFixture(), ask = f.ask;
      f.loadAfterPaint = async () => faultHelpers;
      // The runner's routes are observable at the browser-to-wasm boundary.
      f.ask = req => {
        if (req.op !== 'prefer') return ask(req);
        if (req.faults?.bytes === true && Object.keys(req.faults).length === 1) {
          return { faultBytes: 0, hasPayload: false };
        }
        runnerRequests.push(req);
        if ('dropStream' in req.faults) { drops++; return { ops: [] }; }
        const reply = runnerSourceReplies.get(JSON.stringify(req.faults));
        if (reply === undefined) throw new Error('unexpected runner fault request');
        return JSON.parse(`{"faults":[${reply}],"generation":1,"epoch":1,"incarnation":1,"clock":0}`);
      };
      direct = faults => f.exact.agent({ op: 'prefer', faults });
      send = op => f.exact.agentSettled(op);
    }
    await run({ prefer: faults => send({ op: 'prefer', faults }), direct, drops: () => drops, runnerRequests });
  } finally {
    for (const [key, desc] of saved) {
      if (desc) Object.defineProperty(globalThis, key, desc);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
}

const faultResponse = { status: 201, headers: {}, body: 'ok' };
const faultStream = { status: 200, headers: {}, mode: 'events', steps: [{ kind: 'end', afterMs: 2 }] };
const knownFaultOps = [
  [{}, {}],
  [{ fail: '/fetch', times: 2 }],
  [{ answer: '/fetch', method: 'post', response: faultResponse }],
  [{ pass: '/fetch' }, { fail: '/fetch' }],
  [{ hold: '/fetch', method: 'post' }],
  [{ release: '/fetch', method: 'post' }, { hold: '/fetch', method: 'post' }],
  [{ answerStream: '/stream', method: 'post', stream: faultStream }],
  [{ passStream: '/stream' }, { answerStream: '/stream', stream: faultStream }],
  [{ failSource: 'feedWindow', times: 2, message: 'down' }],
  [{ answerSource: 'feedWindow', value: 'ready' }],
  [{ passSource: 'feedWindow' }, { failSource: 'feedWindow' }],
  [{ dropStream: '/stream' }],
];

test('known web fault operations and launch entries retain their wire representation', async () => {
  const results = [];
  for (const target of ['JS', 'wasm']) {
    await withFaultAgent(target, async ({ prefer }) => {
      for (const [op, setup] of knownFaultOps) {
        delete globalThis.__exactFaults;
        if (setup) await prefer(setup);
        results.push(JSON.stringify(await prefer(op)));
      }
    });
  }
  const entries = [
    { prefix: '/fail' },
    { family: 'fetch', prefix: '/answer', method: 'POST', response: faultResponse },
    { family: 'hold', prefix: '/hold', method: 'POST' },
    { family: 'stream', prefix: '/stream', stream: faultStream },
    { family: 'source', prefix: 'brokenSource', message: 'down' },
    { family: 'source', prefix: 'feedWindow', hasAnswer: true, answer: 'ready' },
  ].map(f => ({ times: null, left: null, hits: 1, armed: true, ...f }));
  const spec = faultSpecOf(entries);
  expect(results.join('\n')).toMatchInlineSnapshot(`
    "{"clock":0,"incarnation":1,"faults":[]}
    {"clock":0,"incarnation":1,"faults":[{"prefix":"/fetch","times":2,"left":2,"hits":0,"failureHits":0,"armed":true}]}
    {"clock":0,"incarnation":1,"faults":[{"prefix":"/fetch","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":true,"response":{"status":201,"headers":{},"body":"ok"}}]}
    {"clock":0,"incarnation":1,"faults":[{"prefix":"/fetch","times":null,"left":null,"hits":0,"failureHits":0,"armed":false}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"hold","prefix":"/fetch","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":true,"parked":0}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"hold","prefix":"/fetch","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":false,"parked":0}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"stream","prefix":"/stream","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":true,"stream":{"status":200,"headers":{"content-type":"text/event-stream"},"mode":"events","steps":[{"kind":"end","afterMs":2}]}}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"stream","prefix":"/stream","times":null,"left":null,"hits":0,"failureHits":0,"armed":false,"stream":{"status":200,"headers":{"content-type":"text/event-stream"},"mode":"events","steps":[{"kind":"end","afterMs":2}]}}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"source","prefix":"feedWindow","message":"down","times":2,"left":2,"hits":0,"failureHits":0,"armed":true}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"source","prefix":"feedWindow","hasAnswer":true,"answer":"ready","times":null,"left":null,"hits":0,"failureHits":0,"armed":true}]}
    {"clock":0,"incarnation":1,"faults":[{"family":"source","prefix":"feedWindow","times":null,"left":null,"hits":0,"failureHits":0,"armed":false}]}
    {"clock":0,"incarnation":1,"dropped":true}
    {"faults":[],"epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"/fetch","times":2,"left":2,"hits":0,"failureHits":0,"armed":true}],"epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"/fetch","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":true,"response":{"status":201,"headers":{},"body":"ok"}}],"epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"/fetch","times":null,"left":null,"hits":0,"failureHits":0,"armed":false}],"epoch":2,"incarnation":1,"clock":0}
    {"error":"hold fetch / release fetch is not supported on the wasm web host; use the JS web host or a native host","epoch":2,"incarnation":1,"clock":0}
    {"error":"hold fetch / release fetch is not supported on the wasm web host; use the JS web host or a native host","epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"family":"stream","prefix":"/stream","method":"POST","times":null,"left":null,"hits":0,"failureHits":0,"armed":true,"stream":{"status":200,"headers":{"content-type":"text/event-stream"},"mode":"events","steps":[{"kind":"end","afterMs":2}]}}],"epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"family":"stream","prefix":"/stream","times":null,"left":null,"hits":0,"failureHits":0,"armed":false,"stream":{"status":200,"headers":{"content-type":"text/event-stream"},"mode":"events","steps":[{"kind":"end","afterMs":2}]}}],"epoch":2,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"feedWindow","family":"source","message":"down","times":2,"left":2,"hits":0,"armed":true,"failureHits":0}],"generation":1,"epoch":1,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":true,"failureHits":0,"hasAnswer":true,"answer":"ready"}],"generation":1,"epoch":1,"incarnation":1,"clock":0}
    {"faults":[{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":false,"failureHits":0}],"generation":1,"epoch":1,"incarnation":1,"clock":0}
    {"dropped":true,"epoch":2,"incarnation":1,"clock":0}"
  `);
  expect(spec).toMatchInlineSnapshot(`
    "/fail	-	-	1	1		1
    /answer	-	-	1	1	{"status":201,"headers":{},"body":"ok"}	0	POST
    /hold	-	-	1	1	{"hold":true}	0	POST
    /stream	-	-	1	1	{"stream":{"status":200,"headers":{},"mode":"events","steps":[{"kind":"end","afterMs":2}]}}	0
    brokenSource	-	-	1	1	{"source":true,"message":"down"}	1
    feedWindow	-	-	1	1	{"source":true,"answer":"ready"}	0"
  `);
  expect(JSON.stringify(parseFaults(spec))).toMatchInlineSnapshot(`"[{"prefix":"/fail","times":null,"left":null,"hits":1,"failureHits":1,"armed":true},{"prefix":"/answer","method":"POST","times":null,"left":null,"hits":1,"failureHits":0,"armed":true,"response":{"status":201,"headers":{},"body":"ok"}},{"family":"hold","prefix":"/hold","method":"POST","times":null,"left":null,"hits":1,"failureHits":0,"armed":true},{"family":"stream","prefix":"/stream","times":null,"left":null,"hits":1,"failureHits":0,"armed":true,"stream":{"status":200,"headers":{"content-type":"text/event-stream"},"mode":"events","steps":[{"kind":"end","afterMs":2}]}},{"family":"source","prefix":"brokenSource","message":"down","times":null,"left":null,"hits":1,"failureHits":1,"armed":true},{"family":"source","prefix":"feedWindow","hasAnswer":true,"answer":"ready","times":null,"left":null,"hits":1,"failureHits":0,"armed":true}]"`);
});

test.each(['JS', 'wasm'])('%s fault operations refuse unknown keys before applying any known key', async target => {
  await withFaultAgent(target, async ({ prefer, drops, runnerRequests }) => {
    const before = await prefer({ fail: '/original', times: 2 });
    for (const [key, entry, known] of [
      ['holdSource', 'feedWindow', {}],
      ['releaseSource', 'feedWindow', {}],
      ['anwser', '/new', {}],
      ['holdSource', 'feedWindow', { pass: '/original' }],
      ['releaseSource', 'feedWindow', { failSource: 'feedWindow' }],
      ['anwser', '/new', { dropStream: '/stream' }],
    ]) {
      const reply = await prefer({ ...known, [key]: entry });
      expect(reply.error).toBe(`fault operation \`${key}\` is unavailable on the web`);
      expect(JSON.stringify(await prefer({}))).toBe(JSON.stringify(before));
      expect(drops()).toBe(0);
      expect(runnerRequests).toEqual([]);
    }
  });
});

test.each(['JS', 'wasm'])('%s carries delimiter-bearing fetch failure prefixes across reload', async target => {
  const { faultSpec } = await import('../../scripts/agent-launch-facts.mjs');
  await withFaultAgent(target, async ({ prefer }) => {
    for (const prefix of ['/feed\rcursor', '/feed\tsegment', '/feed\nsegment', '/feed\r\nsegment']) {
      delete globalThis.__exactFaults;
      const armed = await prefer({ fail: prefix, times: 2 });
      expect(armed.faults).toEqual([{ prefix, times: 2, left: 2, hits: 0, failureHits: 0, armed: true }]);
      const spec = faultSpecOf(armed.faults);
      if (prefix === '/feed\rcursor') expect(spec).toBe('/feed\rcursor\t2\t2\t0\t1\t\t0');
      expect(parseFaults(faultSpec(spec))).toEqual(armed.faults);
    }
    expect(() => parseFaults('/feed\t-\t-\t0\t1\t{"prefix":true}\t0')).toThrow(/^fault entry kind `prefix` is unavailable$/);
    expect(() => faultSpec('/feed\t-\t-\t0\t1\t{"prefix":true}\t0')).toThrow(/^fault entry kind `prefix` is unavailable$/);
    expect(() => parseFaults('\t-\t-\t0\t1\t{"prefix":"/feed\\tsegment","sourceHold":true}\t0')).toThrow(/^fault entry kind `sourceHold` is unavailable$/);
    for (const nonDelimiter of ['\t-\t-\t0\t1\t{"prefix":"/api"}\t0', '\t-\t-\t0\t1\t{"prefix":"/feed\\rcursor"}\t0']) {
      expect(() => parseFaults(nonDelimiter)).toThrow('fail fetch: each line names a non-empty prefix');
      expect(() => faultSpec(nonDelimiter)).toThrow('fail fetch: each fault names a non-empty URL prefix');
    }
  });
});

test('escaped-prefix fault tables reserve hit-count growth within the 64 KiB budget', async () => {
  const { faultSpec } = await import('../../scripts/agent-launch-facts.mjs');
  const second = { prefix: 'https://example.test/', times: null, left: null, hits: 0, failureHits: 0, armed: true };
  const baseBytes = new TextEncoder().encode(faultSpecOf([
    { prefix: '/a\t', times: null, left: null, hits: 0, failureHits: 0, armed: true },
    second,
  ])).length;
  const fullPrefix = '/a\t' + 'b'.repeat(65536 - baseBytes);
  const fullSpec = faultSpecOf([{ prefix: fullPrefix, times: null, left: null, hits: 0, failureHits: 0, armed: true }, second]);
  expect(new TextEncoder().encode(fullSpec).length).toBe(65536);
  expect(() => parseFaults(fullSpec)).toThrow('answer fetch: launch fixtures exceed 64 KiB');
  expect(() => faultSpec(fullSpec)).toThrow('answer fetch: launch fixtures exceed 64 KiB');
  const before = faultOp({ fail: second.prefix });
  expect(faultOp({ fail: fullPrefix })).toEqual({ malformed: true, error: 'answer fetch: launch fixtures exceed 64 KiB' });
  expect(faultOp({})).toEqual(before);

  delete globalThis.__exactFaults;
  // Two zero-hit rows reserve 36 growth bytes plus 1 trailing newline byte.
  const fitPrefix = '/a\t' + 'b'.repeat(65536 - baseBytes - 37);
  expect(faultOp({ fail: fitPrefix }).error).toBeUndefined();
  const armed = faultOp({ fail: second.prefix });
  expect(armed.error).toBeUndefined();
  const carried = parseFaults(faultSpec(faultSpecOf(armed.faults)));
  carried[1].hits = 10;
  carried[1].failureHits = 10;
  expect(parseFaults(faultSpec(faultSpecOf(carried)))).toEqual(carried);
});

test('the ready wasm agent replies synchronously to runner, unsupported hold and unknown fault operations', async () => {
  await withFaultAgent('wasm', async ({ direct }) => {
    for (const [op] of knownFaultOps.slice(8)) {
      expect(direct(op)).toMatchObject('dropStream' in op ? { dropped: true } : { faults: expect.any(Array) });
    }
    for (const faults of [{ hold: '/feed' }, { release: '/feed' }]) {
      expect(direct(faults).error).toBe('hold fetch / release fetch is not supported on the wasm web host; use the JS web host or a native host');
    }
    const unknown = direct({ holdSource: 'feedWindow' });
    expect(unknown?.then).toBeUndefined();
    expect(unknown).toEqual({
      error: 'fault operation `holdSource` is unavailable on the web',
      epoch: 2,
      incarnation: 1,
      clock: 0,
    });
  });
});

test('launch validates payload keys before selecting the existing fixture kind', async () => {
  const { launchFacts } = await import('../../scripts/agent-launch-facts.mjs');
  const { open } = await import('../../scripts/agent-session.mjs');
  const line = obj => '/feed\t-\t-\t0\t1\t' + JSON.stringify(obj);
  const unknown = line({ message: 'waiting', sourceHold: true });
  await expect(open({ host: 'ios', failFetch: unknown })).rejects.toThrow(/^fault entry kind `sourceHold` is unavailable$/);
  const spec = line({ ...faultResponse, source: false });
  expect(parseFaults(spec)).toEqual(parseFaults(line(faultResponse)));
  expect(launchFacts({ failFetch: spec, platform: 'ios' }).failFetch).toBe(spec);
});

test('set-cookie fixtures are accepted on native hosts and refused on the web (#3525)', async () => {
  const { DRIVEN_NATIVE_HOSTS, agentPage, faultSpec, launchFacts, withFaults } = await import('../../scripts/agent-launch-facts.mjs');
  const { open } = await import('../../scripts/agent-session.mjs');
  const fetchCookie = faultSpecOf([{
    prefix: 'http://127.0.0.1:4311/v1/auth/email-otp/verify',
    method: 'POST',
    hits: 0,
    armed: true,
    response: { status: 200, headers: { 'set-cookie': 'app.session=tok; Path=/; HttpOnly', 'content-type': 'application/json' }, body: '{"account_id":"a1"}' },
  }]);
  const fetchCookiePairs = faultSpecOf([{
    prefix: 'http://127.0.0.1:4311/v1/auth/multi',
    method: 'POST',
    hits: 0,
    armed: true,
    response: { status: 200, headers: [['set-cookie', 'sid=1; HttpOnly'], ['set-cookie', 'csrf=2'], ['set-cookie2', 'old=3']], body: '{}' },
  }]);
  const streamCookie = faultSpecOf([{
    family: 'stream',
    prefix: 'http://127.0.0.1:4311/v1/auth/stream',
    method: 'POST',
    hits: 0,
    armed: true,
    stream: { status: 200, headers: [['set-cookie', 's1=a'], ['set-cookie2', 's2=b']], mode: 'events', steps: [{ kind: 'end', afterMs: 0 }] },
  }]);
  const badCookieValue = faultSpecOf([{
    prefix: 'http://127.0.0.1:4311/v1/auth/bad',
    hits: 0,
    armed: true,
    response: { status: 200, headers: { 'set-cookie': 'sid=1\r\nEvil: 1' }, body: '' },
  }]);
  const fetchRefusal = 'answer fetch: set-cookie and set-cookie2 headers cannot be exposed on the web host; scope cookie tests to native hosts';
  const streamRefusal = 'answer stream: set-cookie and set-cookie2 headers cannot be exposed on the web host; scope cookie tests to native hosts';

  const nativeHosts = ['android', 'host', 'host-ios', 'ios', 'linux', 'mac', 'macos', 'windows'];
  expect([...DRIVEN_NATIVE_HOSTS].sort()).toEqual(nativeHosts);
  for (const host of nativeHosts) {
    for (const spec of [fetchCookie, fetchCookiePairs, streamCookie]) {
      expect(faultSpec(spec, host)).toBe(spec);
      expect(launchFacts({ failFetch: spec }, host).failFetch).toBe(spec);
    }
    expect(() => faultSpec(badCookieValue, host)).toThrow('answer fetch: invalid header name or value');
  }

  for (const [spec, message] of [[fetchCookie, fetchRefusal], [fetchCookiePairs, fetchRefusal], [streamCookie, streamRefusal]]) {
    expect(() => parseFaults(spec)).toThrow(message);
    expect(() => faultSpec(spec)).toThrow(message);
    expect(() => faultSpec(spec, 'web')).toThrow(message);
    expect(() => faultSpec(spec, 'tvos')).toThrow(message);
    expect(() => faultSpec(spec, 'unknown-host')).toThrow(message);
    expect(() => launchFacts({ failFetch: spec })).toThrow(message);
    expect(() => launchFacts({ failFetch: spec, platform: 'ios' }, 'web')).toThrow(message);
    expect(() => withFaults('http://127.0.0.1:9/?agent=1', spec)).toThrow(message);
    expect(() => agentPage(new URL('http://127.0.0.1:9/'), { facts: launchFacts({ failFetch: spec }, 'ios'), env: {} })).toThrow(message);
    await expect(open({ host: 'web', failFetch: spec })).rejects.toThrow(message);
    await expect(open({ host: 'tvos', failFetch: spec })).rejects.toThrow(message);
  }
});

test('unknown fault entries are refused during launch and reload without changing the table', async () => {
  const { faultSpec } = await import('../../scripts/agent-launch-facts.mjs');
  const before = faultOp({ fail: '/original', times: 2 });
  const spec = faultSpecOf(before.faults);
  const unknownLaunch = spec + '\n/feed\t-\t-\t0\t1\t{"sourceHold":true}\t0';
  const mixedLaunch = unknownLaunch.replace('{"sourceHold":true}', '{"source":true,"sourceHold":true}');
  const unknownCarry = [...before.faults, { ...before.faults[0], family: 'sourceHold' }];
  for (const use of [() => parseFaults(unknownLaunch), () => parseFaults(mixedLaunch), () => faultSpec(unknownLaunch), () => faultSpecOf(unknownCarry)]) {
    expect(use).toThrow(/^fault entry kind `sourceHold` is unavailable$/);
    expect(faultOp({})).toEqual(before);
  }
});

test.each(['JS', 'wasm'])('%s reload refuses an unknown carried entry before resetting the page', async target => {
  const { reloadWeb } = await import('../../scripts/agent-test.mjs');
  await withFaultAgent(target, async ({ prefer }) => {
    const before = await prefer({ fail: '/original', times: 2 });
    for (const fields of [{ family: 'sourceHold' }, { sourceHold: true }]) {
      const faults = [...before.faults, { prefix: 'feedWindow', hits: 0, armed: true, ...fields }];
      let resets = 0;
      await expect(reloadWeb({
        host: 'web', state: async () => ({ faults }), carrier: { reset: async () => { resets++; } },
      })).rejects.toThrow(/^fault entry kind `sourceHold` is unavailable$/);
      expect(resets).toBe(0);
      expect(await prefer({})).toEqual(before);
    }
  });
});

test('the JS agent refuses an unknown launch fault on startup', async () => {
  await withFaultAgent('JS', async ({ prefer }) => {
    globalThis.location = new URL('https://fixture.invalid/?agent=1&failFetch=1');
    globalThis.__exactLaunchFaults = '/feed\t-\t-\t0\t1\t{"sourceHold":true}\t0';
    await expect(prefer({})).rejects.toThrow('fault entry kind `sourceHold` is unavailable on the web');
    expect(globalThis.__exactFaults).toBeUndefined();
  });
});

test('a JS development render refuses unknown launch entries directly and over HTTP', async () => {
  const { pageServer, renderer, sitePages } = await import('../web-js/render.mjs');
  const { serveBuildTree } = await import('./serve.mjs');
  mkdirSync(resolve(ROOT, 'target'), { recursive: true });
  const dist = mkdtempSync(resolve(ROOT, 'target/fault-render-'));
  const pages = sitePages(dist);
  const server = createServer((req, res) => serveBuildTree(dist, req, res, { pages }));
  try {
    mkdirSync(resolve(dist, '.gen'));
    writeFileSync(resolve(dist, '.gen/server.js'), "globalThis.__start = async () => ({ activate: 'eager', installed: globalThis.__exactLaunchFaults ?? null });");
    writeFileSync(resolve(dist, '.gen/page-style.json'), '[]');
    writeFileSync(resolve(dist, 'shell.html'), '<html><head><title>Test</title><meta name="viewport" content="width=device-width">\n</head><body><div id="exact-root"></div><script type="module" data-entry src="app.js"></script></body></html>');
    writeFileSync(resolve(dist, 'app.version.json'), '{"production":false}');
    writeFileSync(resolve(dist, 'routes.json'), JSON.stringify({ routes: [{ pattern: '/', render: 'request' }] }));
    const spec = '/feed\t-\t-\t0\t1\t{"<b>sourceHold</b>":true}';
    const zeroTimesUnknown = '/feed\t0\t0\t0\t1\t{"sourceHold":true}\t0';
    const crlfUnknown = '/feed\t-\t-\t0\t1\t{"sourceHold":true}\t0\tGET\r\n';
    const crlfKnown = '/feed\t-\t-\t0\t1\t{"status":200,"headers":{},"body":"ok"}\t0\tGET\r\n';
    expect(() => parseFaults(zeroTimesUnknown)).toThrow(/^fault entry kind `sourceHold` is unavailable$/);
    expect(() => parseFaults(crlfUnknown)).toThrow(/^fault entry kind `sourceHold` is unavailable$/);
    expect(() => parseFaults(crlfKnown)).toThrow('answer fetch: method must be an HTTP token');
    await expect(renderer(dist).begin('/', undefined, spec).then(page => {
      page.dispose();
    })).rejects.toThrow(/^fault entry kind `<b>sourceHold<\/b>` is unavailable$/);
    let customCalls = 0;
    const customPage = pageServer(dist, {
      production: false,
      async begin() {
        customCalls++;
        throw new Error('custom renderer must not be called for invalid faults');
      },
    }, () => {});
    const customPayload = Buffer.from('/feed\t-\t-\t0\t1\t{"sourceHold":true}\t0').toString('base64');
    const customReply = await customPage('/?agent=1&failFetch=1', name => name === 'x-exact-faults' ? customPayload : undefined);
    expect(customCalls).toBe(0);
    expect(customReply.status).toBe(400);
    expect(customReply.headers['content-type']).toBe('text/plain; charset=utf-8');
    expect(customReply.body).toBe('fault entry kind `sourceHold` is unavailable on the web\n');
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    for (const [body, expectedStatus, expectedType, expectedText] of [
      [spec, 400, 'text/plain; charset=utf-8', 'fault entry kind `<b>sourceHold</b>` is unavailable on the web\n'],
      [zeroTimesUnknown, 400, 'text/plain; charset=utf-8', 'fault entry kind `sourceHold` is unavailable on the web\n'],
      [crlfUnknown, 400, 'text/plain; charset=utf-8', 'fault entry kind `sourceHold` is unavailable on the web\n'],
      [crlfKnown, 400, 'text/html; charset=utf-8', 'Invalid fetch fixtures.\n'],
    ]) {
      const reply = await fetch(`http://127.0.0.1:${server.address().port}/?agent=1&failFetch=1`, {
        headers: { accept: 'text/html', 'x-exact-faults': Buffer.from(body).toString('base64') },
      });
      expect(reply.status).toBe(expectedStatus);
      expect(reply.headers.get('content-type')).toBe(expectedType);
      expect(await reply.text()).toBe(expectedText);
    }
    // Direct production renders ignore launch faults instead of validating or installing them.
    writeFileSync(resolve(dist, 'app.version.json'), '{"production":true}');
    for (const ignored of ['/feed\t-\t-\t0\t1\t{"status":99}', spec]) {
      const begun = await renderer(dist).begin('/', undefined, ignored);
      try { expect(begun.installed).toBeNull(); }
      finally { begun.dispose(); }
    }
  } finally {
    await new Promise(ok => server.close(ok));
    rmSync(dist, { recursive: true, force: true });
  }
});

test('holdSource entries round-trip on native hosts and stay refused on the web', async () => {
  const { DRIVEN_NATIVE_HOSTS, agentPage, faultSpec, launchFacts, withFaults } = await import('../../scripts/agent-launch-facts.mjs');
  const { open } = await import('../../scripts/agent-session.mjs');
  const { reloadWeb } = await import('../../scripts/agent-test.mjs');
  const armed = {
    prefix: 'feedWindow',
    family: 'holdSource',
    times: null,
    left: null,
    hits: 3,
    armed: true,
    failureHits: 0,
  };
  const disarmed = {
    prefix: 'otherFeed',
    family: 'holdSource',
    times: null,
    left: null,
    hits: 1,
    armed: false,
    failureHits: 0,
  };
  const spec = faultSpecOf([armed, disarmed], { allowHoldSource: true });
  expect(spec).toBe('feedWindow\t-\t-\t3\t1\t{"holdSource":true}\t0\notherFeed\t-\t-\t1\t0\t{"holdSource":true}\t0');
  expect(parseFaults(spec, { allowHoldSource: true })).toEqual([armed, disarmed]);
  expect(faultSpecOf(parseFaults(spec, { allowHoldSource: true }), { allowHoldSource: true })).toBe(spec);
  // Missing failureHits column defaults to 0 (a hold is not a failure).
  expect(parseFaults('feedWindow\t-\t-\t4\t1\t{"holdSource":true}', { allowHoldSource: true })).toEqual([
    { ...armed, hits: 4 },
  ]);

  for (const host of DRIVEN_NATIVE_HOSTS) {
    expect(faultSpec(spec, host)).toBe(spec);
    expect(launchFacts({ failFetch: spec }, host).failFetch).toBe(spec);
  }
  // Native validation matches runner/src/runner/faults.rs refusals.
  expect(() => faultSpec('feed\t2\t2\t0\t1\t{"holdSource":true}\t0', 'linux')).toThrow('hold source does not take a count');
  expect(() => faultSpec('feed\t-\t2\t0\t1\t{"holdSource":true}\t0', 'linux')).toThrow('hold source does not take a count');
  expect(() => faultSpec('feed\t-\t-\t0\t1\t{"holdSource":true}\t0\tGET', 'linux')).toThrow('answer fetch: invalid method in launch fixture');
  expect(() => faultSpec('feed\t-\t-\t0\t1\t{"holdSource":false}\t0', 'linux')).toThrow('hold source: invalid launch fixture');
  expect(() => faultSpec('feed\t-\t-\t0\t1\t{"hold":true,"holdSource":true}\t0', 'linux')).toThrow('hold source: invalid launch fixture');
  expect(() => faultSpec('feed\0x\t-\t-\t0\t1\t{"holdSource":true}\t0', 'linux')).toThrow('hold source needs a source name without NUL, tabs or newlines');
  expect(() => faultSpec('feed\t-\t-\t0\t1\t{"holdSource":true,"bogus":true}\t0', 'linux')).toThrow(/^fault entry kind `bogus` is unavailable$/);
  expect(() => faultSpecOf([{ ...armed, times: 1 }], { allowHoldSource: true })).toThrow('hold source does not take a count');
  expect(() => faultSpecOf([{ ...armed, method: 'GET' }], { allowHoldSource: true })).toThrow('answer fetch: invalid method in launch fixture');

  // Web and non-driven hosts still refuse `holdSource` by entry kind.
  const webRefusal = /^fault entry kind `holdSource` is unavailable$/;
  expect(() => faultSpecOf([armed])).toThrow(webRefusal);
  expect(() => parseFaults(spec)).toThrow(webRefusal);
  expect(() => faultSpec(spec)).toThrow(webRefusal);
  expect(() => faultSpec(spec, 'web')).toThrow(webRefusal);
  expect(() => faultSpec(spec, 'tvos')).toThrow(webRefusal);
  expect(() => faultSpec(spec, 'unknown-host')).toThrow(webRefusal);
  expect(() => launchFacts({ failFetch: spec })).toThrow(webRefusal);
  expect(() => launchFacts({ failFetch: spec, platform: 'ios' }, 'web')).toThrow(webRefusal);
  expect(() => withFaults('http://127.0.0.1:9/?agent=1', spec)).toThrow(webRefusal);
  expect(() => agentPage(new URL('http://127.0.0.1:9/'), { facts: launchFacts({ failFetch: spec }, 'ios'), env: {} })).toThrow(webRefusal);
  await expect(open({ host: 'web', failFetch: spec })).rejects.toThrow(webRefusal);
  await expect(open({ host: 'tvos', failFetch: spec })).rejects.toThrow(webRefusal);
  await expect(reloadWeb({
    host: 'web',
    state: async () => ({ faults: [armed] }),
    carrier: { reset: async () => { throw new Error('must not reset'); } },
  })).rejects.toThrow(webRefusal);
});

test('JS drop stream matches canonical HTTP(S)/WS(S) origins (mixed case, default port, IPv6) with case-sensitive paths', async () => {
  const saved = new Map(['document', 'location'].map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  mkdirSync(resolve(ROOT, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(ROOT, 'target/fault-drop-'));
  try {
    stageRuntime(dir, ['agent.js'], {
      'navigation.js': { animationClock: '() => ({ register() {}, seek() {} })' },
      'held.js': { Open: 'new Set()' },
      'perf.js': {},
    });
    writeFileSync(resolve(dir, 'names.js'), 'export default {}; export const types = {}; export const sourceTypes = {};');
    writeFileSync(resolve(dir, 'faults.js'), 'export * from ' + JSON.stringify(new URL('./faults.js', import.meta.url).href));
    const { Open } = await import(resolve(dir, 'held.js'));
    const dropped = [];
    const openStream = (streamUrl) => {
      const ctl = { signal: { aborted: false }, active: () => !ctl.signal.aborted, streamUrl, abort() { ctl.signal.aborted = true; dropped.push(streamUrl); } };
      Open.add({ ctl });
    };
    openStream('https://api.example.com/stream/1');
    openStream('http://[0:0:0:0:0:0:0:1]:9/stream/2');
    openStream('wss://api.example.com/live/3');
    globalThis.document = { querySelector: () => null, querySelectorAll: () => [], addEventListener() {} };
    const exact = { clock: { now: 0 }, After: [], resources: [], commit: fn => fn() };
    const { install } = await import(resolve(dir, 'agent.js'));
    install(exact);
    const send = faults => exact.agentSettled({ op: 'prefer', faults });

    // Path prefix stays case-sensitive.
    expect((await send({ dropStream: 'https://Api.Example.com:443/Stream' })).error).toMatch(/matched no open stream/);
    expect(dropped).toEqual([]);

    expect((await send({ dropStream: 'https://Api.Example.com:443/stream' })).error).toBeUndefined();
    expect((await send({ dropStream: 'http://[::1]:9/stream' })).error).toBeUndefined();
    expect((await send({ dropStream: 'WSS://API.EXAMPLE.COM:443/live' })).error).toBeUndefined();
    expect(dropped).toEqual([
      'https://api.example.com/stream/1',
      'http://[0:0:0:0:0:0:0:1]:9/stream/2',
      'wss://api.example.com/live/3',
    ]);

    // Parity with web wasm (`Runner::drop_streams`): a rooted path prefix must not prepend `location.origin`.
    globalThis.location = { origin: 'https://app.example' };
    openStream('https://app.example/events');
    expect((await send({ dropStream: '/events' })).error).toMatch(/matched no open stream/);
    expect(dropped).not.toContain('https://app.example/events');
    expect((await send({ dropStream: 'https://app.example/events' })).error).toBeUndefined();
    expect(dropped).toContain('https://app.example/events');
  } finally {
    for (const [key, desc] of saved) {
      if (desc) Object.defineProperty(globalThis, key, desc);
      else delete globalThis[key];
    }
    rmSync(dir, { recursive: true, force: true });
  }
});

test('wasm mid-drive arming bounds the combined 64 KiB table across runner and page halves', async () => {
  const f = wasmAgentFixture(), ask = f.ask;
  f.loadAfterPaint = async () => faultHelpers;
  let runnerBytes = 0, runnerHasPayload = false;
  const seenRunnerReqs = [];
  f.ask = req => {
    if (req.op !== 'prefer') return ask(req);
    if (req.faults?.bytes === true && Object.keys(req.faults).length === 1) {
      return { faultBytes: runnerBytes, hasPayload: runnerHasPayload };
    }
    seenRunnerReqs.push(req.faults);
    const { pageBytes = 0, answerSource, value } = req.faults;
    if (answerSource) {
      const entry = { family: 'source', prefix: answerSource, hasAnswer: true, answer: value, times: null, left: null, hits: 0, failureHits: 0, armed: true };
      const bytes = new TextEncoder().encode(faultSpecOf([entry])).length + (20 - 2) + 1;
      if (bytes + pageBytes > 65536) return { error: 'answer fetch: launch fixtures exceed 64 KiB' };
      runnerBytes = bytes;
      runnerHasPayload = true;
      return { faults: [entry], generation: 1, epoch: 1, incarnation: 1, clock: 0 };
    }
    return { faults: [], generation: 1, epoch: 1, incarnation: 1, clock: 0 };
  };
  // 1. Page half holds ~40 KiB; arming a ~30 KiB source fixture passes pageBytes and is refused past 64 KiB.
  const pageBody = 'a'.repeat(40000);
  const armedPage = await f.exact.agentSettled({
    op: 'prefer',
    faults: { answer: 'https://api.test/a', response: { status: 200, headers: {}, body: pageBody } },
  });
  expect(armedPage.error).toBeUndefined();
  const expectedPageBytes = faultHelpers.pageFaultBytes();
  expect(expectedPageBytes).toBeGreaterThan(40000);

  const overSource = await f.exact.agentSettled({
    op: 'prefer',
    faults: { answerSource: 'feed', value: 'b'.repeat(30000) },
  });
  expect(overSource.error).toBe('answer fetch: launch fixtures exceed 64 KiB');
  expect(seenRunnerReqs.at(-1).pageBytes).toBe(expectedPageBytes);
  expect(runnerBytes).toBe(0);

  // 2. A ~20 KiB source fixture fits alongside the 40 KiB page fixture.
  const fitSource = await f.exact.agentSettled({
    op: 'prefer',
    faults: { answerSource: 'feed', value: 'b'.repeat(20000) },
  });
  expect(fitSource.error).toBeUndefined();
  expect(runnerBytes).toBeGreaterThan(20000);

  // 3. Arming another page fixture (or plain fail fetch) past the combined 64 KiB bound is refused without mutating the page table.
  const overPage = await f.exact.agentSettled({
    op: 'prefer',
    faults: { answer: 'https://api.test/b', response: { status: 200, headers: {}, body: 'c'.repeat(10000) } },
  });
  expect(overPage.error).toBe('answer fetch: launch fixtures exceed 64 KiB');
  expect(faultHelpers.faultsJson().map(e => e.prefix)).toEqual(['https://api.test/a']);

  const overPlainFail = await f.exact.agentSettled({
    op: 'prefer',
    faults: { fail: 'https://api.test/' + 'd'.repeat(10000) },
  });
  expect(overPlainFail.error).toBe('answer fetch: launch fixtures exceed 64 KiB');
  expect(faultHelpers.faultsJson().map(e => e.prefix)).toEqual(['https://api.test/a']);

  // 4. Stale launch source entries in faults.js are not double-counted against the live runner half.
  globalThis.__exactFaults.entries.push({
    family: 'source', prefix: 'staleLaunch', hasAnswer: true, answer: 'x'.repeat(30000),
    times: null, left: null, hits: 0, failureHits: 0, armed: true,
  });
  const fitPage = await f.exact.agentSettled({
    op: 'prefer',
    faults: { answer: 'https://api.test/c', response: { status: 200, headers: {}, body: 'ok' } },
  });
  expect(fitPage.error).toBeUndefined();
});

test('answerSource refuses undefined value before arming, and jsFaultRequest preserves 64-level values and deep unknown keys', async () => {
  const { jsFaultRequest } = await import('../../scripts/agent-web.mjs');
  const { faultSpec } = await import('../../scripts/agent-launch-facts.mjs');
  const prevTypes = globalThis.__exactSourceTypes;
  try {
    globalThis.__exactSourceTypes = { feedWindow: ['?', 's'] };
    const before = faultOp({ fail: '/original' });
    expect(faultOp({ answerSource: 'feedWindow', value: undefined })).toEqual({
      malformed: true,
      error: 'answer source needs a JSON value',
    });
    expect(faultOp({})).toEqual(before);
    // Serializing `{ answerSource, value: undefined }` through the Chrome carrier preserves `undefined` and is refused.
    const wireUndefined = new Function(`return ${jsFaultRequest({ answerSource: 'feedWindow', value: undefined })}`)();
    expect(faultOp(wireUndefined)).toEqual({ malformed: true, error: 'answer source needs a JSON value' });
    expect(faultOp({})).toEqual(before);

    const nest = (n, leaf = 0) => { let v = leaf; for (let i = 0; i < n; i++) v = [v]; return v; };
    const at64 = new Function(`return ${jsFaultRequest({ answerSource: 'feedWindow', value: nest(64) })}`)();
    expect(at64.value).toEqual(nest(64));
    const empty64 = new Function(`return ${jsFaultRequest({ answerSource: 'feedWindow', value: nest(63, []) })}`)();
    expect(empty64.value).toEqual(nest(63, []));
    expect(() => jsFaultRequest({ answerSource: 'feedWindow', value: nest(65) })).toThrow('agent fault request exceeds nesting bound');
    // Unknown keys are reported before the nesting bound check even when paired with deep values.
    const deepUnknown = new Function(`return ${jsFaultRequest({ pass: '/feed', holdSource: nest(100) })}`)();
    expect(faultOp(deepUnknown)).toEqual({ error: 'fault operation `holdSource` is unavailable on the web' });
    const deepDropOnJs = new Function(`return ${jsFaultRequest({ dropStream: nest(100) }, false)}`)();
    expect(faultOp(deepDropOnJs)).toEqual({ error: 'fault operation `dropStream` is unavailable on the web' });
    const deepWithBogus = new Function(`return ${jsFaultRequest({ answerSource: 'feedWindow', value: nest(100), bogus: 1 })}`)();
    expect(faultOp(deepWithBogus)).toEqual({ error: 'fault operation `bogus` is unavailable on the web' });
    // Launch validation checks entry kind before `times = 0`.
    expect(() => faultSpec('/feed\t0\t0\t0\t1\t{"sourceHold":true}\t0')).toThrow(/^fault entry kind `sourceHold` is unavailable$/);
    expect(() => faultSpec('/feed\t0\t0\t0\t1\t{"holdSource":true}\t0', 'ios')).toThrow('hold source does not take a count');
    expect(() => parseFaults('/feed\t0\t0\t0\t1\t{"holdSource":true}\t0', { allowHoldSource: true })).toThrow('hold source does not take a count');
  } finally {
    if (prevTypes === undefined) delete globalThis.__exactSourceTypes;
    else globalThis.__exactSourceTypes = prevTypes;
  }
});

test('answerSource checks and decodes each answersWidget reader by its own shape', () => {
  const prevTypes = globalThis.__exactSourceTypes;
  try {
    const progressShape = { readAt: 'n', placements: ['[', { book: ['?', 's'], shelf: ['?', 's'] }] };
    const libraryShape = { placements: ['[', { book: ['?', 's'] }], readAt: 'n' };
    globalThis.__exactSourceTypes = {
      placedWidgets: [['s'], progressShape, { placedProgress: progressShape, placedLibrary: libraryShape }],
    };
    const bad = faultOp({
      answerSource: 'placedWidgets',
      value: { readAt: 5, placements: [{ book: 'seed-2', shelf: 'reading' }] },
    });
    expect(bad.malformed).toBe(true);
    expect(bad.error).toContain('placedLibrary');

    const ok = faultOp({
      answerSource: 'placedWidgets',
      value: { readAt: 5, placements: [{ book: 'seed-2' }] },
    });
    expect(ok.error).toBeUndefined();
    expect(takeSourceAnswer('placedWidgets', 'placedProgress')).toEqual({
      value: [5, [['seed-2', null]]],
    });
    expect(takeSourceAnswer('placedWidgets', 'placedLibrary')).toEqual({
      value: [[['seed-2']], 5],
    });
  } finally {
    if (prevTypes === undefined) delete globalThis.__exactSourceTypes;
    else globalThis.__exactSourceTypes = prevTypes;
  }
});
