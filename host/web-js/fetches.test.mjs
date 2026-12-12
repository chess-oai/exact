import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
// A declared source on the JS target (fetches.js, LLP 1162.001) asks as whoever asked it: a tool's, a wake's or a
// package event's request to a less public space than the page's is refused before it is sent (LLP 1133.036 D6), as
// a TypeScript source's is. And its request counts as I/O out until it settles, so a render waits for it (held.js).
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { localImports } from './glue.mjs';
import { runtimeSource, stageHostHelpers } from '../web/tests/stand-ins.mjs';

const root = resolve(import.meta.dir, '../..');
// `net.fetch http://127.0.0.1:9`, as the compiler normalizes it (exact-web-js `normalize-grants`).
const GRANT = { entries: [[1, 'net.fetch http://127.0.0.1:9', ['fetch', 'http', '127.0.0.1', 9], null]], error: null, seal: 'e1b17172201a49fa', version: 1 };
const ROW = ['GET', 'http://127.0.0.1:9/forecast?q={q}', 'http://127.0.0.1:9', ['q'], [], '', '', '/current', ['s'], { temperature_2m: 'n', hourly: ['[', 'n'] }, GRANT];
const browserFetch = globalThis.fetch;
let dir, data, tsFetch, sent = [], answers = [];
beforeAll(async () => {
  dir = mkdtempSync(resolve(tmpdir(), 'exact-fetches-'));
  for (const name of ['fetches.js', 'shape.js']) writeFileSync(resolve(dir, name), runtimeSource(name));
  mkdirSync(resolve(dir, 'navigation'));
  writeFileSync(resolve(dir, 'navigation/network.js'), hostFixtureFile(resolve(root, 'host/web/navigation/network.js')));
  stageHostHelpers(dir);
  for (const name of ['grant-admission.js', 'faults.js', 'address-space.js']) writeFileSync(resolve(dir, name), hostFixtureFile(resolve(root, 'host/web', name)));
  writeFileSync(resolve(dir, 'admission.js'), localImports(readFileSync(resolve(root, 'host/web-js/admission.js'), 'utf8')));
  writeFileSync(resolve(dir, 'ts-fetch.js'), runtimeSource('ts-fetch.js'));
  writeFileSync(resolve(dir, 'admission-data.js'), `import { createGrantSet } from './admission.js'; export const tsGrantSet = createGrantSet(${JSON.stringify(GRANT)});\n`);
  writeFileSync(resolve(dir, 'rt.js'), "export const data = {}; export const Store = { get: () => null }; export const Origin = { now: () => globalThis.asker ?? 'app' };\n");
  writeFileSync(resolve(dir, 'rt-link.js'), "import * as rt from './rt.js'; export { rt };\n");
  // The browser's fetch, which admission binds as it loads: each request recorded, its answer the test's to give.
  // The answer names the URL it came from, as the browser's does; admission refuses one that names none.
  globalThis.fetch = (url, init) => {
    const request = new Request(url, init);
    sent.push([request.url, request.redirect]);
    return new Promise(resolve => answers.push(response => resolve(Object.defineProperty(response, 'url', { value: request.url }))));
  };
  ({ data } = await import(pathToFileURL(resolve(dir, 'rt.js')).href));
  tsFetch = await import(pathToFileURL(resolve(dir, 'ts-fetch.js')).href);
  (await import(pathToFileURL(resolve(dir, 'fetches.js')).href)).fetches({ weather: ROW, signed: ROW.with(4, [['Authorization', 'Bearer {secret:token}']]) });
});
afterAll(() => { globalThis.fetch = browserFetch; rmSync(dir, { recursive: true, force: true }); });

const settle = () => new Promise(resolve => setTimeout(resolve, 10));

test('the app asks a loopback endpoint; a tool asking it is refused before it is sent', async () => {
  globalThis.asker = 'app';
  const asked = data.reserved.weather(null, ['a b'], 'now', false);
  await settle();
  expect(sent).toEqual([['http://127.0.0.1:9/forecast?q=a%20b', 'follow']]);
  // Out until it settles, as a TypeScript source's fetch is (held.js `answersAtWork`).
  expect(asked.call.plain).toBe(1);
  answers.shift()(Response.json({ current: { temperature_2m: 12.5, hourly: [0, -3, 12.5], time: 'now' } }));
  expect(await asked).toEqual([12.5, [0, -3, 12.5]]);
  expect(asked.call.plain).toBe(0);

  globalThis.asker = 'tool';
  const refused = data.reserved.weather(null, ['a'], 'now', false);
  const error = await refused.catch(e => e);
  expect([error.name, error.kind, String(error.message)]).toEqual(['FetchError', 'Refused', 'NotAllowedError: person-required']);
  expect(sent.length).toBe(1);
  expect(refused.call.plain).toBe(0);
});

// What an answer kept across a refused commit is checked by (resources.js `unheard`).
test('a header that takes a kept secret records the name its call read', async () => {
  const before = sent.length, asked = data.reserved.signed(null, ['a'], 'now', false);
  expect((await asked.catch(e => e)).kind).toBe('Refused');
  expect([asked.call.seen.read, [...asked.call.seen.names], sent.length - before]).toEqual([true, ['token'], 0]);
});

// A TypeScript source's request no fixture matched reads its options as origin/main does: what `expect fetch` adds
// (the issue sequence) reads none of them.
test("an unmatched TypeScript fetch reads exactStream no more often than before", async () => {
  delete globalThis.__exactFaults;
  let reads = 0;
  const options = Object.defineProperty({}, 'exactStream', { get() { if (++reads > 2) throw new Error('read a third time'); } });
  // The browser's fetch stand-in queues its answer as the request reaches it.
  const reached = new Promise(resolve => {
    answers.push = (...answer) => { delete answers.push; resolve(); return answers.push(...answer); };
  });
  const fetched = tsFetch.fetch('http://127.0.0.1:9/forecast?q=plain', options);
  await Promise.race([reached, fetched]);
  answers.shift()(new Response('ok'));
  expect((await fetched).status).toBe(200);
});
