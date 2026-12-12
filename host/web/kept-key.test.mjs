import { expect } from 'bun:test';
import { existsSync } from 'node:fs';
import { resolve, sep } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { modulePrelude } from '../web-js/glue.mjs';
import { hostFixtureFile } from './tests/glue-fixture.mjs';

const engines = ['chromium', 'webkit'];
const engineTest = await engineTests(engines);
const expectedLines = engine => engine === 'webkit' ? [
  'store.keepKey: not kept: this browser stores no CryptoKey (DataCloneError), so the key is held in memory and does not outlast the page',
] : [];

async function inPage(engine, fn, arg) {
  const browser = await suiteBrowser(engine);
  const js = source => new Response(source, { headers: { 'content-type': 'text/javascript' } });
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response('<!doctype html><body></body>', { headers: { 'content-type': 'text/html' } });
    if (path === '/module-prelude.js') return js(modulePrelude(resolve(import.meta.dir, '../..')));
    const file = path === '/module-binary.js' ? resolve(import.meta.dir, '../../js/src/binary.js') : resolve(import.meta.dir, `.${path}`);
    // Only this directory's modules: `//etc/hosts` is a path too.
    return file.startsWith(import.meta.dir + sep) && file.endsWith('.js') && existsSync(file) || path === '/module-binary.js'
      ? js(hostFixtureFile(file)) : new Response('not found', { status: 404 });
  } });
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    return await page.evaluate(fn, arg);
  } finally {
    await browser.close();
    server.stop(true);
  }
}

for (const engine of engines) engineTest[engine](`${engine}: a kept pair signs when read back, apart from its caller's object, and only a browser's refusal of a key pair is held in memory`, async () => {
  const result = await inPage(engine, async () => {
    const { keyStore } = await import('/storage-environment.js');
    const name = `kept-keys-${crypto.randomUUID()}`;
    const said = [], say = line => said.push(line);
    const keys = keyStore(name, indexedDB, say);
    const generate = () => crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign', 'verify']);
    const algorithm = { name: 'ECDSA', hash: 'SHA-256' }, message = new Uint8Array([1, 2, 3]);
    const verifies = async (privateKey, publicKey) => crypto.subtle.verify(algorithm, publicKey, await crypto.subtle.sign(algorithm, privateKey, message), message);
    const refused = (store, pair) => store.put('refused', pair).then(() => 'kept', async error => `${error.name}, ${await store.get('refused').catch(() => null)}`);
    const pair = await generate(), publicKey = pair.publicKey;

    // A proxy has a key's tag and is no key: IndexedDB clones none on either engine.
    const proxy = await refused(keys, { privateKey: new Proxy(pair.privateKey, {}), publicKey });
    // A store that is full, and a database that does not open.
    const failing = fail => ({ open() { const request = {}; queueMicrotask(() => fail(request)); return request; } });
    const quota = new DOMException('full', 'QuotaExceededError');
    const full = await refused(keyStore(name, failing(request => {
      request.result = { transaction() { const tx = { error: quota, objectStore: () => ({ put: () => ({}), get: () => ({}) }) }; queueMicrotask(() => tx.onabort()); return tx; } };
      request.onsuccess();
    }), say), pair);
    const shut = await refused(keyStore(name, failing(request => { request.error = new DOMException('shut', 'InvalidStateError'); request.onerror(); }), say), pair);
    const saidForRefusals = [...said];

    const firstHandle = await keys.put('exact.key:first', pair);
    const secondHandle = await keys.put('exact.key:second', pair);
    pair.privateKey = (await generate()).privateKey;
    const first = await keys.get(firstHandle), second = await keys.get(secondHandle);
    // Another store of the name has what IndexedDB kept, and nothing of this one's memory.
    const again = await keyStore(name, indexedDB, say).get(secondHandle);
    return {
      proxy, full, shut, saidForRefusals, said, firstHandle, secondHandle,
      distinct: first !== await keys.get(firstHandle),
      extractable: first.privateKey.extractable,
      first: await verifies(first.privateKey, publicKey),
      second: await verifies(second.privateKey, publicKey),
      again: again && await verifies(again.privateKey, again.publicKey),
      unknown: await keys.get('unknown'),
    };
  });
  expect(result).toEqual({
    proxy: 'DataCloneError, null', full: 'QuotaExceededError, null', shut: 'InvalidStateError, null', saidForRefusals: [],
    firstHandle: engine === 'chromium' ? 'exact.key:first' : 'exact.key:mem:first',
    secondHandle: engine === 'chromium' ? 'exact.key:second' : 'exact.key:mem:second',
    distinct: true, extractable: false, first: true, second: true, unknown: null,
    again: engine === 'chromium' ? true : null,
    said: expectedLines(engine),
  });
}, 30_000);

for (const engine of engines) for (const placement of ['main', 'worker']) {
  engineTest[engine](`${engine}: a ${placement} realm signs with a kept key, and its journal says once when the browser did not keep it`, async () => {
    const result = await inPage(engine, async placement => {
      globalThis.exact = {};
      const { prepare, call, run } = await import('/module-glue.js');
      const { createGrantSet } = await import('/grant-admission.js');
      const appId = 'test.kept-key', grants = 'secret.keep dpop';
      const encoder = new TextEncoder();
      const set = { version: 1, entries: [[1, grants, ['secret-keep', 'dpop'], null]], error: null };
      let seal = 14695981039346656037n;
      for (const byte of encoder.encode(JSON.stringify(set))) seal = BigInt.asUintN(64, (seal ^ BigInt(byte)) * 1099511628211n);
      const grantSet = createGrantSet({ ...set, seal: seal.toString(16).padStart(16, '0') });
      const script = encoder.encode(`
        globalThis.exact = { abi: 1, appId: ${JSON.stringify(appId)}, grants: ${JSON.stringify(grants)},
          async answer(source, args, store) {
            if (source === 'keep') {
              const pair = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign', 'verify']);
              await store.keepKey('dpop', pair);
              return true;
            }
            if (source === 'sign') {
              const { privateKey, publicKey } = await store.key('dpop');
              const algorithm = { name: 'ECDSA', hash: 'SHA-256' }, message = new Uint8Array([1, 2, 3]);
              const signature = await crypto.subtle.sign(algorithm, privateKey, message);
              return crypto.subtle.verify(algorithm, publicKey, signature, message);
            }
          },
        };
      `);
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', script)), b => b.toString(16).padStart(2, '0')).join('');
      const receipt = encoder.encode(JSON.stringify({ version: 1, abi: 1, appId, grants,
        module: { sha256: 'a'.repeat(64) }, web: { file: 'app.js', bytes: script.length, sha256: digest } }));
      const realm = await prepare({ script, receipt }, { appId, grants, grantSet, placement });
      try {
        const ask = async (source, store = []) => {
          const request = { id: realm.id, store, grants: ['dpop'] };
          const { continuation } = call({ ...request, op: 'answer', source, args: [] });
          call({ ...request, op: 'dispatch', token: continuation });
          const answer = await run(continuation);
          if (answer.tag !== 0) throw new Error(`${source}: ${JSON.stringify(answer)}`);
          return answer;
        };
        const handle = answer => answer.writes.find(([name]) => name === 'dpop')?.[1];
        const first = handle(await ask('keep'));
        const second = handle(await ask('keep', [['dpop', first]]));
        const { value: verified } = await ask('sign', [['dpop', second]]);
        const { lines } = call({ op: 'journal', id: realm.id });
        return { first, second, verified, lines: lines.filter(line => line.includes('store.keepKey')) };
      } finally { realm.dispose(); }
    }, placement);
    expect(result.first).toMatch(engine === 'webkit' ? /^exact\.key:mem:/ : /^exact\.key:(?!mem:)/);
    expect(result.second).toMatch(engine === 'webkit' ? /^exact\.key:mem:/ : /^exact\.key:(?!mem:)/);
    expect(result.second).not.toBe(result.first);
    expect(result.verified).toBe(true);
    expect(result.lines).toEqual(expectedLines(engine));
  }, 30_000);
}
