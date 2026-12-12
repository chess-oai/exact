// js/src/blob.js's FormData and Request, as Hermes runs them, against the HTML and Fetch standards: the shim
// runs in a context of its own, which has no Blob or FormData, so it installs its classes there.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { createContext, runInContext } from 'node:vm';

const source = readFileSync(new URL('./blob.js', import.meta.url), 'utf8');

function realm() {
  const context = createContext({ TextEncoder, TextDecoder, Headers, AbortController, URLSearchParams, ReadableStream });
  runInContext(source, context);
  runInContext(`globalThis.blob = __exact_blob({ DateNow: () => 0, copyBytes: data => data.slice(0) });`, context);
  return context;
}

test('a multipart field name has its line breaks made CRLF before they are escaped, a filename none', () => {
  const text = runInContext(`(() => {
    const form = new FormData();
    form.append('a\\nb', 'x');
    form.append('c\\rd', 'y');
    form.append('e\\r\\nf', 'z');
    form.append('g', new Blob(['w']), 'n\\nm');
    const body = blob.extractBody(form);
    return new TextDecoder().decode(body.bytes);
  })()`, realm());
  const names = [...text.matchAll(/; name="([^"]*)"(?:; filename="([^"]*)")?/g)].map(m => m.slice(1).filter(Boolean));
  expect(names).toEqual([['a%0D%0Ab'], ['c%0D%0Ad'], ['e%0D%0Af'], ['g', 'n%0Am']]);
});

test('a Request from a Request takes its body for a null init body, and uses it only once every check has passed', async () => {
  const context = realm();
  const result = await runInContext(`(async () => {
    const said = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
    const text = r => r.text().catch(e => e.name + ': ' + e.message);
    const post = () => new Request('https://x.test', { method: 'POST', body: 'a' });
    const refused = post(), checks = [
      said(() => new Request(refused, { method: 'GET' })),
      said(() => new Request(refused, { redirect: 'bogus' })),
      said(() => new Request(refused, { credentials: 'bogus' })),
      said(() => new Request(refused, { method: 'HEAD', body: null })),
    ];
    const cred = new Request('https://x.test', { credentials: 'include' });
    let ctorReads = 0, unwrapReads = 0;
    const ctorCred = new Request('https://x.test', {
      get credentials() { return ++ctorReads === 1 ? 'include' : 'omit'; },
    });
    const unwrappedCred = blob.unwrapRequest(new Request('https://x.test'), {
      get credentials() { return ++unwrapReads === 1 ? 'include' : 'omit'; },
    });
    const credCopy = [
      cred.credentials,
      cred.clone().credentials,
      new Request(cred).credentials,
      new Request(cred, { credentials: 'omit' }).credentials,
      blob.unwrapRequest(cred).init.credentials,
      blob.unwrapRequest(cred, { credentials: 'omit' }).init.credentials,
      ctorCred.credentials,
      ctorReads,
      unwrappedCred.init.credentials,
      unwrapReads,
    ];
    const input = post(), carried = new Request(input, { body: null });
    const fetched = post(), unwrapped = blob.unwrapRequest(fetched, { body: null }), checked = fetched.bodyUsed;
    unwrapped.take();
    return [checks, credCopy, refused.bodyUsed, await text(refused), input.bodyUsed, await text(carried),
      checked, fetched.bodyUsed, unwrapped.init.body && new TextDecoder().decode(unwrapped.init.body)];
  })()`, context);
  expect(result).toEqual([
    [
      'TypeError: Request with GET/HEAD method cannot have body',
      'TypeError: Request: redirect must be follow, manual or error',
      'TypeError: Request: credentials must be omit, same-origin or include',
      'TypeError: Request with GET/HEAD method cannot have body',
    ],
    ['include', 'include', 'include', 'omit', 'include', 'omit', 'include', 1, 'include', 1],
    false, 'a', true, 'a', false, true, 'a',
  ]);
});

test('Request preserves keepalive across construction, clone, and unwrapRequest and rejects ReadableStream bodies', () => {
  const result = runInContext(`(() => {
    const plain = new Request('https://x.test');
    const kept = new Request('https://x.test/beacon', { method: 'POST', body: 'hi', keepalive: true });
    const cloned = kept.clone();
    const inherited = new Request(kept.clone());
    const cleared = new Request(kept.clone(), { keepalive: false });
    const unwrapped = blob.unwrapRequest(kept, undefined);
    const overridden = blob.unwrapRequest(kept, { keepalive: false });
    const said = f => { try { f(); return 'ok'; } catch (e) { return e.name + ': ' + e.message; } };
    const streamKeepalive = said(() => new Request('https://x.test/s', { method: 'POST', body: new ReadableStream(), keepalive: true }));
    const streamPlain = said(() => new Request('https://x.test/s', { method: 'POST', body: new ReadableStream() }));
    // Fetch reads each init member once: a getter's first answer is the one taken.
    const once = () => { let reads = 0; return { method: 'POST', body: 'hi', get keepalive() { return reads++ === 0; } }; };
    const fickle = new Request('https://x.test/beacon', once());
    const fickleUnwrapped = blob.unwrapRequest(kept, once());
    return [plain.keepalive, kept.keepalive, cloned.keepalive, inherited.keepalive, cleared.keepalive,
      unwrapped.init.keepalive, overridden.init.keepalive, streamKeepalive, streamPlain, fickle.keepalive,
      fickleUnwrapped.init.keepalive];
  })()`, realm());
  expect(result).toEqual([
    false, true, true, true, false, true, false,
    'TypeError: keepalive: ReadableStream request bodies cannot use keepalive',
    'TypeError: Request: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first',
    true, true,
  ]);
});

test('the wasm prelude hands a page Blob or File body to the page, refuses FormData by name and holds keepalive to 64 KiB', async () => {
  const binarySrc = readFileSync(new URL('./binary.js', import.meta.url), 'utf8');
  const fetchSrc = readFileSync(new URL('./fetch.js', import.meta.url), 'utf8');
  const sent = [];
  let nextId = 1;
  const ctx = createContext({
    TextEncoder, TextDecoder, Headers, AbortController, AbortSignal, URL, URLSearchParams,
    ReadableStream, Blob, File, FormData, Request, Response, DOMException, atob, btoa,
    __exact_key: () => {},
    __exact_fetch_base: () => 'https://app.test/',
    sent,
    nextId: () => nextId++,
  });
  runInContext(binarySrc, ctx);
  runInContext(source, ctx);
  runInContext(fetchSrc, ctx);
  runInContext(`
    const blobHelpers = __exact_blob({ DateNow: () => 0, copyBytes: __exact_binary.copyBytes });
    const call = { id: 1, status: 'pending', tickets: [], mutation: false, tool: false };
    __exact_fetch({
      host: (op, a, b, blob) => { if (op === 1) sent.push([JSON.parse(b), blob]); return undefined; },
      binary: __exact_binary, journal: () => {}, runtimeLine: () => {},
      pending: new Map(), work: { adopted() {}, inModuleTurn() { return false; } },
      errors: { dispatching() { return false; }, quiet(p) { return p; }, quietReason(e) { return e; }, owner() { return null; } },
      background: {}, timers: { left() { return undefined; } }, abortHooks: null, bytesDoor: null,
      Response: __exact_binary.responses(blobHelpers).Response,
      blob: blobHelpers, FetchError: __exact_binary.FetchError, conflict: 'conflict', inOverlay: () => new Error(),
      sockets: { socketOwner() {}, listenOwner() {} },
      current: () => call, inTurn: () => true, moving: () => true, initializing: () => false,
      afterReport: () => false, mapping: () => null, overlaying: () => false,
      secretEffect: () => {}, nextId,
    });
  `, ctx);
  const form = new FormData();
  form.append('k', 'v');
  await expect(ctx.fetch('https://app.test/form', { method: 'POST', body: form }))
    .rejects.toThrow('fetch: a FormData body is unavailable here; send a string, URLSearchParams, bytes or a Blob');
  await expect(ctx.fetch('https://app.test/get', { body: new Blob(['hi']) })).rejects.toThrow('fetch: a GET request cannot have a body');
  for (const body of ['a'.repeat(65537), new Uint8Array(65537), new Blob([new Uint8Array(65537)]), new File([new Uint8Array(65537)], 'a.bin')]) {
    await expect(ctx.fetch('https://app.test/over', { method: 'POST', body, keepalive: true })).rejects.toThrow('keepalive: request body exceeds 64 KiB');
  }
  expect(sent).toEqual([]);
  // Each goes at once, in the call's own turn. A Blob or File goes beside its request, typed as Fetch types it, for
  // the page to read; its size is the platform's, whatever the object says.
  const blob = new Blob(['hi'], { type: 'text/plain' }), file = new File(['hey'], 'a.bin'), typed = new Blob(['{}'], { type: 'text/plain' });
  Object.defineProperty(blob, 'size', { value: 65537 });
  ctx.fetch('https://app.test/at', { method: 'POST', body: 'a'.repeat(65536), keepalive: true });
  ctx.fetch('https://app.test/blob', { method: 'POST', body: blob, keepalive: true });
  ctx.fetch('https://app.test/file', { method: 'POST', body: file });
  ctx.fetch('https://app.test/typed', { method: 'POST', body: typed, headers: { 'content-type': 'application/json' } });
  expect(sent.map(([r, b]) => [r.url, r.body.length, r.body_base64, r.headers, r.keepalive, b])).toEqual([
    ['https://app.test/at', 65536, undefined, [['content-type', 'text/plain;charset=UTF-8']], true, undefined],
    ['https://app.test/blob', 0, undefined, [['content-type', blob.type]], true, blob],
    ['https://app.test/file', 0, undefined, [], undefined, file],
    ['https://app.test/typed', 0, undefined, [['content-type', 'application/json']], undefined, typed],
  ]);
  expect(sent[1][1]).toBe(blob);
});
