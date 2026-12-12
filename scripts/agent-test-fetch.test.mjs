// Authored `expect fetch` assertions (#3518: `answer fetch` matches with in-memory bodies): unit checks on
// `fetchExpectation`, a generated check that no failure prints anything a request carried, and end-to-end runs on the
// JS web target (Chromium) and headless Linux: the issue's test fails on the buggy source and passes on the fixed one,
// concurrent delayed and held-then-released requests keep issue order, and neither a failure nor a plain `state` read
// shows a kept secret, a password or a URL's query or fragment; a Blob body is captured natively and refused by name
// on the web.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fetchExpectation, runTests } from './agent-test.mjs';
import { evaluateFetchExpectation } from './agent-launch-facts.mjs';
import { cargoEnvironment, linuxBinary, linuxBuild, resolveApp } from './app.mjs';
import { engineTests } from './coverage.mjs';
import { createApp } from '../game/new.mjs';
mkdirSync(resolve(import.meta.dir, '../target'), { recursive: true });

const engineTest = await engineTests(['chromium']);
const url = 'https://api.example.test/v1/items';
const recorded = (last, extra = {}) => ({ fetches: [{ prefix: url, method: 'POST', times: 1, ...extra, last: { method: 'POST', headers: {}, body: '', ...last } }] });

test('fetchExpectation checks times, method, body, headers and missing requests', () => {
  const step = (kind, more) => ({ prefix: url, method: 'POST', kind, ...more });
  expect(fetchExpectation({}, step('times', { comparison: 'equal', value: 0 }))).toBeUndefined();
  expect(fetchExpectation({}, step('times', { comparison: 'equal', value: 1 }))?.message).toBe(`fetch "${url}" method POST times failed == (got 0)`);
  // Every form but `times` fails with "no matching request", even `!=` and `missing header`.
  expect(fetchExpectation({}, step('body', { comparison: 'not-equal', value: {} }))?.message).toContain('no matching request');
  expect(fetchExpectation({}, step('header-presence', { header: 'x-foo', present: false }))?.message).toContain('no matching request');

  const state = recorded({
    headers: { authorization: null, 'content-type': 'application/json', 'x-mode': 'fast' },
    body: JSON.stringify({ confirm: 'DELETE', items: [{ id: 7 }, { id: 9 }] }),
  }, { times: 2 });
  for (const ok of [
    step('times', { comparison: 'at-least', value: 2 }),
    step('times', { comparison: 'in', value: [1, 2] }),
    step('body', { comparison: 'equal', value: { items: [{ id: 7 }, { id: 9 }], confirm: 'DELETE' } }),
    step('body', { path: 'confirm', comparison: 'equal', value: 'DELETE' }),
    step('body', { path: 'items.0.id', comparison: 'equal', value: 7 }),
    step('header-presence', { header: 'Authorization', present: true }),
    step('header-presence', { header: 'Cookie', present: false }),
    step('header', { header: 'content-type', comparison: 'equal', value: 'application/json' }),
    step('header', { header: 'x-mode', comparison: 'in', value: ['fast', 'safe'] }),
    step('method', { comparison: 'equal', value: 'POST' }),
    step('method', { comparison: 'in', value: ['PUT', 'POST'] }),
  ]) expect(fetchExpectation(state, ok)).toBeUndefined();
  for (const [bad, said] of [
    [step('body', { comparison: 'equal', value: { confirm: 'DELETE' } }), 'body failed == (got an object with 2 fields)'],
    [step('body', { path: 'items.5', comparison: 'equal', value: 0 }), 'body.items has no index 5 (length 2)'],
    [step('body', { path: 'confirm.x', comparison: 'not-equal', value: 1 }), 'body.confirm has no field "x" (it is a string)'],
    [step('header', { header: 'x-absent', comparison: 'not-equal', value: 'x' }), 'has no header "x-absent" (the request has 3 headers)'],
    [step('header', { header: 'authorization', comparison: 'equal', value: 'x' }), 'credential headers allow presence checks only'],
    [step('header-presence', { header: 'x-absent', present: true }), 'is missing header "x-absent" (the request has 3 headers)'],
    [step('method', { comparison: 'not-equal', value: 'POST' }), /method POST method failed !=$/],
  ]) expect(fetchExpectation(state, bad)?.message).toMatch(said);

  // At the whole body a quoted string compares the text and any other operand the JSON, each alternative of `in` alone
  // as it would compare by itself; then a body that is not JSON, and requests and bodies that were not captured.
  const raw = recorded({ body: 'plain=text' });
  expect(fetchExpectation(raw, step('body', { comparison: 'equal', value: 'plain=text' }))).toBeUndefined();
  expect(fetchExpectation(raw, step('body', { comparison: 'in', value: [null, 'plain=text'] }))).toBeUndefined();
  for (const [operand, comparison, said] of [[{}, 'equal', /body is not JSON$/], [{}, 'not-equal', /body is not JSON$/], [[1, 'x'], 'in', /body is not JSON$/], ['x', 'not-equal', undefined], ['x', 'equal', /body failed == \(got a string\)$/]]) {
    expect(fetchExpectation(raw, step('body', { comparison, value: operand }))?.message).toEqual(said && expect.stringMatching(said));
  }
  const quoted = recorded({ body: '"pending"' });
  for (const [comparison, value] of [['equal', 'pending'], ['equal', null], ['in', ['pending', null]]]) {
    expect(fetchExpectation(quoted, step('body', { comparison, value }))?.message).toMatch(/body failed (==|in) \(got a string\)$/);
  }
  expect(fetchExpectation(quoted, step('body', { comparison: 'in', value: ['"pending"', null] }))).toBeUndefined();
  expect(fetchExpectation(recorded({ unreadable: true }), step('header-presence', { header: 'x', present: false }))?.message)
    .toBe(`fetch "${url}" method POST: the last request could not be read`);
  for (const [last, said] of [
    [{ body: null, bodyOverLimit: true, bodyBytes: 70000 }, 'body exceeds 64 KiB (70000 bytes)'],
    [{ body: null, bodyOverLimit: true }, /body exceeds 64 KiB$/],
    [{ body: null, bodyBinary: true, bodyBytes: 2 }, 'body is not UTF-8 text (2 bytes)'],
    [{ body: null, bodyUnreadable: 'Blob or file body is not captured' }, 'body could not be read (Blob or file body is not captured)'],
  ]) expect(fetchExpectation(recorded(last), step('body', { comparison: 'equal', value: {} }))?.message).toMatch(said);
  // A plain read carries no last request; comparing against one is a driver fault, not a pass.
  expect(() => fetchExpectation({ fetches: [{ prefix: url, method: 'POST', times: 1 }] }, step('body', { comparison: 'equal', value: {} })))
    .toThrow('the read was not revealed');
});

// Rounds 3–9 of #3518's review each found one more place a secret reached a failure: a header a source filled from the
// store, padded with spaces or under a store name beginning `exact.`, a body field, a JSON key, a live password, the
// expected operand, a count's expected operand, a second state read. A failure prints nothing the request carried nor
// any operand, so every step of every kind and comparison, against a request carrying the sentinel in each of those
// places, prints none of it.
test('no failed expect fetch prints anything the request carried, nor its expected operand', () => {
  const SENTINEL = 'sentinel-7f3a';
  const carriers = [
    { headers: { 'x-api-key': SENTINEL } },
    { headers: { 'x-signed': `Bearer ${SENTINEL}` } },
    { headers: { [`x-${SENTINEL}`]: 'name' } },
    { body: SENTINEL },
    { body: JSON.stringify(SENTINEL) },
    { body: JSON.stringify({ refresh_token: SENTINEL }) },
    { body: JSON.stringify({ [SENTINEL]: 1, items: [SENTINEL] }) },
    { body: JSON.stringify({ password: SENTINEL, password2: { deeper: [SENTINEL] } }) },
    { body: `{"password":"${SENTINEL}","password":"replacement"}` },
    { method: SENTINEL.toUpperCase() },
  ];
  const NUMBER = 673821;
  const operands = [SENTINEL, `x${SENTINEL}`, { token: SENTINEL }, [SENTINEL, 'other'], NUMBER];
  const comparisons = ['equal', 'not-equal', 'at-least', 'at-most', 'in'];
  const steps = [];
  for (const comparison of comparisons) for (const value of operands) {
    const operand = comparison === 'in' && !Array.isArray(value) ? [value] : value;
    steps.push({ kind: 'times', comparison, value: comparison === 'in' ? [0, NUMBER] : NUMBER });
    steps.push({ kind: 'method', comparison, value: operand });
    for (const path of [undefined, 'refresh_token', 'items.0', 'items.9', SENTINEL, 'password2.deeper.0', 'nope.x']) {
      steps.push({ kind: 'body', path, comparison, value: operand });
    }
    for (const header of ['x-api-key', 'x-signed', `x-${SENTINEL}`, 'x-absent', 'authorization']) {
      steps.push({ kind: 'header', header, comparison, value: operand });
    }
  }
  for (const header of ['x-api-key', `x-${SENTINEL}`, 'x-absent']) for (const present of [true, false]) {
    steps.push({ kind: 'header-presence', header, present });
  }
  let failed = 0, passed = 0;
  for (const last of carriers) for (const st of steps) {
    const f = fetchExpectation(recorded(last), { prefix: url, method: 'POST', ...st });
    if (!f) { passed++; continue; }
    failed++;
    // A step's own path and header name are the author's words, which a failure repeats.
    const unsaid = [st.path, st.header?.toLowerCase()].reduce((m, own) => own ? m.split(own).join('') : m, f.message);
    expect(unsaid.toLowerCase()).not.toContain(SENTINEL);
    expect(unsaid).not.toContain(String(NUMBER));
  }
  // Comparisons still read the values: some steps pass against a sentinel, and most fail.
  expect(passed).toBeGreaterThan(50);
  expect(failed).toBeGreaterThan(1000);
});

test('evaluateFetchExpectation compares and reports from one revealed read', async () => {
  const reads = [];
  const session = { state: async (...args) => { reads.push(args[4]); return recorded({ headers: { 'x-pw': 'POST' }, body: 'POST' }); } };
  expect(await evaluateFetchExpectation(session, { prefix: url, method: 'POST', kind: 'times', comparison: 'equal', value: 1 })).toBeUndefined();
  const failed = await evaluateFetchExpectation(session, { prefix: url, method: 'POST', kind: 'body', comparison: 'equal', value: 'other' });
  expect(failed.message).toBe(`fetch "${url}" method POST body failed == (got a string)`);
  expect(reads).toEqual([{ reveal: true }, { reveal: true }]);
});

engineTest.chromium('expect fetch catches the buggy body, passes on fixed, and preserves issue order on web and headless Linux', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const home = mkdtempSync(join(root, 'target/expect-fetch-'));
  const dir = join(home, `app-${home.split('-').at(-1).toLowerCase()}`);
  const appContract = join(dir, 'app.contract');
  const appTs = join(dir, 'app.ts');
  const issueTest = join(dir, 'issue.test.contract');
  const fullTest = join(dir, 'full.test.contract');
  const pwFailTest = join(dir, 'pw-fail.test.contract');
  const credTest = join(dir, 'cred.test.contract');
  const failOnlyTest = join(dir, 'fail-only.test.contract');
  const blobTest = join(dir, 'blob.test.contract');
  // The Linux build and the test runner read the same target: the caller's CARGO_TARGET_DIR, else this checkout's.
  const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
  const prevTarget = process.env.CARGO_TARGET_DIR;

  const sourceCode = (buggy) => `export const grants = 'net.fetch https://api.example.test\\nfs.read app:/data\\nfs.write app:/data\\nsecret.keep api.key';
export async function answer(source: string, args: unknown[], store: { get(name: string): string | null }, storage: { fs: { atomicWriteFile(path: string, bytes: Uint8Array): Promise<void> } }) {
  if (source === 'removeItem') {
    const code = args[0] as string;
    const payload = ${buggy ? '{ confirm: "DELETE", code }' : '{ confirm: "DELETE" }'};
    const res = await fetch('https://api.example.test/v1/items', {
      method: 'POST',
      headers: { 'content-type': 'application/json', authorization: 'Bearer hidden-token' },
      body: JSON.stringify(payload),
    });
    return { ok: res.status === 204 };
  }
  if (source === 'postSeq') {
    const seq = args[0] as number;
    const suffix = args[1] as string;
    const res = await fetch('https://api.example.test/v1/seq' + suffix, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-req': 'seq-' + seq, authorization: 'Bearer seq-secret' },
      body: JSON.stringify({ seq, items: [{ id: seq * 10 }] }),
    });
    return { ok: res.status === 204 };
  }
  if (source === 'postRaw') {
    const res = await fetch('https://api.example.test/v1/raw', {
      method: 'POST',
      headers: { 'content-type': 'text/plain' },
      body: 'raw=ok',
    });
    return { ok: res.status === 200 };
  }
  if (source === 'postFile') {
    await storage.fs.atomicWriteFile('app:/data/body.json', new TextEncoder().encode(JSON.stringify({ ok: true })));
    const res = await fetch('https://api.example.test/v1/file', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      exactBodyFrom: 'app:/data/body.json',
    } as RequestInit);
    return { ok: res.status === 204 };
  }
  if (source === 'postPassword') {
    const secret = args[0] as string;
    const res = await fetch('https://api.example.test/v1/pw-raw', {
      method: 'POST',
      headers: { 'content-type': 'text/plain', 'x-pw': secret },
      body: secret,
    });
    const res2 = await fetch('https://api.example.test/v1/pw-json', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ password: secret }),
    });
    const res3 = await fetch('https://api.example.test/v1/pw-actual', {
      method: 'POST',
      headers: { 'content-type': 'text/plain' },
      body: 'actual',
    });
    const res4 = await fetch('https://api.example.test/v1/pw-dup', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: '{"password":' + JSON.stringify(secret) + ',"password":"dup-second-value"}',
    });
    return { ok: res.status === 204 && res2.status === 204 && res3.status === 204 && res4.status === 204 };
  }
  if (source === 'getNoStore') {
    const res = await fetch('https://api.example.test/v1/no-store', {
      method: 'GET',
      cache: 'no-store',
    });
    return { ok: res.status === 200 };
  }
  if (source === 'getExplicitCache') {
    const res = await fetch('https://api.example.test/v1/explicit-cache', {
      method: 'GET',
      headers: { 'cache-control': 'max-age=60' },
    });
    return { ok: res.status === 200 };
  }
  if (source === 'keyedTs') {
    const key = store.get('api.key') ?? '';
    const res = await fetch('https://api.example.test/v1/ts-keyed?key=' + key + '#access_token=fragment-sentinel', {
      method: 'POST',
      headers: { 'x-api-key': ' ' + key + ' ' },
      body: JSON.stringify({ refresh_token: key }),
    });
    return { ok: res.status === 204 };
  }
  if (source === 'postBlob') {
    const res = await fetch('https://api.example.test/v1/blob', { method: 'POST', body: new Blob(['{"ok":true}']) });
    return { ok: res.status === 204 };
  }
  if (source === 'postBom') {
    const res = await fetch('https://api.example.test/v1/bom', {
      method: 'POST',
      headers: { 'content-type': 'text/plain' },
      body: '\\uFEFFsample',
    });
    return { ok: res.status === 204 };
  }
  return { ok: false };
}
`;

  try {
    createApp(dir, { with: ['linux'] });
    const manifest = JSON.parse(readFileSync(join(dir, 'app.json'), 'utf8'));
    writeFileSync(join(dir, 'app.json'), JSON.stringify(manifest));
    writeFileSync(appContract, `shape Reply
  ok: bool

source keyedFetch() as shape Reply
  url "https://api.example.test/v1/keyed"
  header "X-API-Key" "{secret:api.key}"
  header "X-Client" "exact-test"

component App
  state secret = ""
  state initPw = "init-literal-secret"
  resource explicitCache = getExplicitCache() as shape Reply else empty(ok=false)
  mutation remove as shape Reply
  mutation first as shape Reply
  mutation second as shape Reply
  mutation heldFirst as shape Reply
  mutation heldSecond as shape Reply
  mutation raw as shape Reply
  mutation bom as shape Reply
  mutation blob as shape Reply
  mutation fileUpload as shape Reply
  mutation pw as shape Reply
  mutation noStore as shape Reply
  mutation keyed as shape Reply
  mutation tsKeyed as shape Reply
  action go
    send remove = removeItem("")
  action sendFirst
    send first = postSeq(1, "")
  action sendSecond
    send second = postSeq(2, "")
  action sendHeldFirst
    send heldFirst = postSeq(10, "/first")
  action sendHeldSecond
    send heldSecond = postSeq(20, "/second")
  action sendRaw
    send raw = postRaw()
  action sendBom
    send bom = postBom()
  action sendBlob
    send blob = postBlob()
  action sendFile
    send fileUpload = postFile()
  action setSecret(v: string)
    secret = v
  action setInitPw(v: string)
    initPw = v
  action sendPw
    send pw = postPassword(secret)
  action sendNoStore
    send noStore = getNoStore()
  action refreshCache
    refresh explicitCache
  action sendKeyed
    send keyed = keyedFetch()
  action sendTsKeyed
    send tsKeyed = keyedTs()
  view
    column
      input value=secret type="password" testId="pw-field" input=setSecret
      input value=initPw type="password" testId="init-pw-field" input=setInitPw
      button "Remove" testId="remove" press=go
      button "First" testId="first" press=sendFirst
      button "Second" testId="second" press=sendSecond
      button "HeldFirst" testId="held-first" press=sendHeldFirst
      button "HeldSecond" testId="held-second" press=sendHeldSecond
      button "Raw" testId="raw" press=sendRaw
      button "Bom" testId="bom" press=sendBom
      button "Blob" testId="blob" press=sendBlob
      button "File" testId="file" press=sendFile
      button "Pw" testId="pw" press=sendPw
      button "NoStore" testId="no-store" press=sendNoStore
      button "RefreshCache" testId="refresh-cache" press=refreshCache
      button "Keyed" testId="keyed" press=sendKeyed
      button "TsKeyed" testId="ts-keyed" press=sendTsKeyed
`);
    writeFileSync(issueTest, `test "remove sends only confirm"
  answer fetch "https://api.example.test/v1/explicit-cache" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/items" method POST with 204
  tap "remove"
  clock data
  expect state remove.ok == true
  expect fetch "https://api.example.test/v1/items" method POST times == 1
  expect fetch "https://api.example.test/v1/items" method POST body == {"confirm":"DELETE"}
  expect fetch "https://api.example.test/v1/items" method POST has header "Authorization"
  expect fetch "https://api.example.test/v1/items" method POST missing header "x-absent"
  expect fetch "https://api.example.test/v1/items" method POST header "content-type" == "application/json"
`);
    writeFileSync(fullTest, `test "concurrent delayed and held-then-released requests keep issue order, headers, BOM, password, kept secret, reload reset"
  secret "api.key" "top-secret-api-key"
  answer fetch "https://api.example.test/v1/explicit-cache" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/no-store" method GET with 200 "ok"
  answer fetch "https://api.example.test/v1/keyed" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/seq" method POST with 204 after 500
  answer fetch "https://api.example.test/v1/raw" with 200 "ok"
  answer fetch "https://api.example.test/v1/bom" method POST with 204
  answer fetch "https://api.example.test/v1/file" method POST with 204
  answer fetch "https://api.example.test/v1/pw-raw" method POST with 204
  answer fetch "https://api.example.test/v1/pw-json" method POST with 204
  answer fetch "https://api.example.test/v1/pw-actual" method POST with 204
  answer fetch "https://api.example.test/v1/pw-dup" method POST with 204
  expect fetch "https://api.example.test/v1/seq" method POST times == 0
  tap "no-store"
  tap "refresh-cache"
  tap "keyed"
  tap "bom"
  clock data
  expect state noStore.ok == true
  expect state keyed.ok == true
  expect fetch "https://api.example.test/v1/no-store" method GET times == 1
  expect fetch "https://api.example.test/v1/no-store" method GET missing header "cache-control"
  expect fetch "https://api.example.test/v1/no-store" method GET missing header "pragma"
  expect fetch "https://api.example.test/v1/explicit-cache" method GET times >= 1
  expect fetch "https://api.example.test/v1/explicit-cache" method GET header "cache-control" == "max-age=60"
  expect fetch "https://api.example.test/v1/keyed" method GET times == 1
  expect fetch "https://api.example.test/v1/keyed" method GET has header "X-API-Key"
  expect fetch "https://api.example.test/v1/keyed" method GET header "x-client" == "exact-test"
  expect fetch "https://api.example.test/v1/keyed" method GET header "X-API-Key" == "top-secret-api-key"
  expect fetch "https://api.example.test/v1/bom" method POST body == "\uFEFFsample"
  tap "first"
  clock data
  answer fetch "https://api.example.test/v1/seq" method POST with 204
  tap "second"
  clock data
  clock +500
  expect fetch "https://api.example.test/v1/seq" method POST times == 2
  expect fetch "https://api.example.test/v1/seq" method POST body == {"seq":2,"items":[{"id":20}]}
  expect fetch "https://api.example.test/v1/seq" method POST body.items.0.id == 20
  expect fetch "https://api.example.test/v1/seq" method POST header "x-req" == "seq-2"
  expect fetch "https://api.example.test/v1/seq" method POST has header "authorization"
  hold fetch "https://api.example.test/v1/seq/first" method POST
  tap "held-first"
  clock data
  tap "held-second"
  clock data
  release fetch "https://api.example.test/v1/seq/first" method POST
  clock data
  expect fetch "https://api.example.test/v1/seq" method POST times == 4
  expect fetch "https://api.example.test/v1/seq" method POST body.seq == 20
  tap "raw"
  clock data
  expect fetch "https://api.example.test/v1/raw" body == "raw=ok"
  expect fetch "https://api.example.test/v1/raw" method == "POST"
  tap "file"
  clock data
  expect state fileUpload.ok == true
  expect fetch "https://api.example.test/v1/file" method POST times == 1
  type "pw-field" "POST"
  expect fetch "https://api.example.test/v1/raw" times == 1
  expect fetch "https://api.example.test/v1/raw" has header "content-type"
  type "pw-field" "hunter2-secret"
  tap "pw"
  clock data
  expect fetch "https://api.example.test/v1/pw-raw" method POST body == "hunter2-secret"
  expect fetch "https://api.example.test/v1/pw-json" method POST body.password == "hunter2-secret"
  reload
  expect fetch "https://api.example.test/v1/seq" method POST times == 0
`);
    writeFileSync(pwFailTest, `test "a failed expect fetch prints no password, kept secret, body text or operand, and reports a non-captured exactBodyFrom"
  secret "api.key" "top-secret-api-key"
  answer fetch "https://api.example.test/v1/explicit-cache" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/keyed" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/bom" method POST with 204
  answer fetch "https://api.example.test/v1/pw-raw" method POST with 204
  answer fetch "https://api.example.test/v1/pw-json" method POST with 204
  answer fetch "https://api.example.test/v1/pw-actual" method POST with 204
  answer fetch "https://api.example.test/v1/pw-dup" method POST with 204
  answer fetch "https://api.example.test/v1/file" method POST with 204
  answer fetch "https://api.example.test/v1/ts-keyed" method POST with 204
  type "pw-field" "hunter2-secret"
  tap "pw"
  tap "file"
  tap "keyed"
  tap "ts-keyed"
  tap "bom"
  clock data
  expect fetch "https://api.example.test/v1/pw-raw" method POST body == "different"
  expect fetch "https://api.example.test/v1/pw-raw" method POST body != "hunter2-secret"
  expect fetch "https://api.example.test/v1/pw-raw" method POST header "x-pw" != "hunter2-secret"
  expect fetch "https://api.example.test/v1/pw-json" method POST body.password == "different"
  expect fetch "https://api.example.test/v1/pw-json" method POST body != {"password":"hunter2-secret"}
  expect fetch "https://api.example.test/v1/pw-dup" method POST body == "different"
  expect fetch "https://api.example.test/v1/pw-actual" method POST body == "init-literal-secret"
  expect fetch "https://api.example.test/v1/file" method POST body == {"ok":true}
  expect fetch "https://api.example.test/v1/keyed" method GET header "X-API-Key" == "wrong"
  expect fetch "https://api.example.test/v1/keyed" method GET header "X-API-Key" != "top-secret-api-key"
  expect fetch "https://api.example.test/v1/ts-keyed" method POST header "X-API-Key" == "wrong"
  expect fetch "https://api.example.test/v1/ts-keyed" method POST body.refresh_token == "wrong"
  expect fetch "https://api.example.test/v1/bom" method POST body == "sample"
`);
    writeFileSync(credTest, `test "refuses credential header value compare"
  answer fetch "https://api.example.test/v1/items" method POST with 204
  expect fetch "https://api.example.test/v1/items" method POST header "Authorization" == "Bearer hidden-token"
`);
    writeFileSync(failOnlyTest, `test "refuses fail-only prefix"
  fail fetch "https://api.example.test/v1/down"
  expect fetch "https://api.example.test/v1/down" times == 1
`);
    writeFileSync(blobTest, `test "a Blob body"
  answer fetch "https://api.example.test/v1/explicit-cache" method GET with 200 {"ok":true}
  answer fetch "https://api.example.test/v1/blob" method POST with 204
  tap "blob"
  clock data
  expect fetch "https://api.example.test/v1/blob" method POST body.ok == true
`);

    const buildEnv = {
      ...process.env,
      EXACT_APP_DIR: dir,
      EXACT_WEB_DIST: join(dir, 'dist'),
      CARGO_TARGET_DIR: targetDir,
    };
    process.env.CARGO_TARGET_DIR = targetDir;
    const buildBoth = () => {
      for (const args of [['host/web/build.mjs', dir, '--js', '--render', 'none'], ['scripts/build-linux.mjs', dir]]) {
        const res = spawnSync(process.execPath, args, { cwd: root, env: buildEnv, encoding: 'utf8', timeout: 540_000 });
        expect(res.status, `${args.join(' ')}\n${res.stdout}\n${res.stderr}`).toBe(0);
      }
    };

    // 1. Buggy source: the issue's test fails on both web and headless Linux.
    writeFileSync(appTs, sourceCode(true));
    buildBoth();
    for (const host of ['web', 'linux']) {
      const res = await runTests({ host, file: issueTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv });
      expect(res.failed, `${host} should fail on buggy body`).toBe(1);
      expect(res.results[0].failures[0]).toContain('method POST body failed == (got an object with 2 fields)');
    }

    // 2. Fixed source: the issue's test and the full suite pass. Neither a failure nor a plain `state` read at a
    //    test's end shows a password, the kept secret (in a header, padded, in a body field, in a query) or a fragment.
    writeFileSync(appTs, sourceCode(false));
    buildBoth();
    for (const host of ['web', 'linux']) {
      const plain = [];
      const atEnd = async s => { plain.push(JSON.stringify(await s.state())); };
      const issueRes = await runTests({ host, file: issueTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv });
      expect(issueRes.failed, `${host} issueTest:\n${issueRes.results.flatMap(r => r.failures).join('\n')}`).toBe(0);
      expect(issueRes.passed).toBe(1);
      const fullRes = await runTests({ host, file: fullTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv });
      expect(fullRes.failed, `${host} fullTest:\n${fullRes.results.flatMap(r => r.failures).join('\n')}`).toBe(0);
      expect(fullRes.passed).toBe(1);
      const pwRes = await runTests({ host, file: pwFailTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv, atEnd });
      expect(pwRes.failed, `${host} pwFailTest should fail`).toBe(1);
      const pwFailures = pwRes.results[0].failures.join('\n');
      expect(pwRes.results[0].failures.length, pwFailures).toBe(13);
      expect(pwFailures).toContain('body could not be read');
      expect(pwFailures).toContain('fetch "https://api.example.test/v1/ts-keyed" method POST header "x-api-key" failed == (got a string)');
      expect(pwFailures).toContain('fetch "https://api.example.test/v1/ts-keyed" method POST body.refresh_token failed == (got a string)');
      expect(plain.length).toBe(1);
      expect(plain[0]).toContain('{"prefix":"https://api.example.test/v1/ts-keyed","method":"POST","times":1}');
      for (const said of [pwFailures, plain[0]]) {
        for (const secret of ['hunter2-secret', 'init-literal-secret', 'top-secret-api-key', 'fragment-sentinel', 'dup-second-value', 'different']) {
          expect(said).not.toContain(secret);
        }
      }
      // The Hermes prelude holds a Blob's bytes, which the record reads; a browser reads a Blob only by waiting.
      const blobRes = await runTests({ host, file: blobTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv });
      const blobFailures = blobRes.results[0].failures;
      expect(blobFailures).toEqual(host === 'web' ? [expect.stringContaining('body could not be read (Blob or file body is not captured)')] : []);
    }

    // 3. Compile-time refusals: credential header value comparison and fail-only fixture.
    await expect(runTests({ host: 'web', file: credTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv }))
      .rejects.toThrow(/credential headers/);
    await expect(runTests({ host: 'web', file: failOnlyTest, app: dir, webDist: join(dir, 'dist'), env: buildEnv }))
      .rejects.toThrow(/only `fail fetch` is declared/);
  } finally {
    // The scratch app's Linux crate, binary, desktop entry and crate claim leave the shared target with it.
    if (existsSync(join(dir, '.exact', 'shells', 'Cargo.toml'))) {
      const built = resolveApp(dir, { useOutput: false }), [cargo, , ...args] = linuxBuild(built), binary = linuxBinary(built);
      const id = JSON.parse(readFileSync(join(dir, 'app.json'), 'utf8')).app.id;
      spawnSync(cargo, ['clean', '--offline', ...args], { cwd: built.workspace, env: cargoEnvironment(process.env), encoding: 'utf8', timeout: 60_000 });
      for (const leftover of [binary, `${binary}.d`, `${binary}.settings.json`, join(dirname(binary), `${id}.desktop`)]) rmSync(leftover, { force: true });
      rmSync(join(targetDir, '.exact-crates', built.name), { force: true });
    }
    if (prevTarget === undefined) delete process.env.CARGO_TARGET_DIR;
    else process.env.CARGO_TARGET_DIR = prevTarget;
    rmSync(home, { recursive: true, force: true });
  }
}, 600_000);
