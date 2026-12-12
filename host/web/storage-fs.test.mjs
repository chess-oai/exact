import { expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const { chromium: test, webkit } = await engineTests(['chromium', 'webkit']);

// `fn(arg)` in a page of `engine`'s browser that serves this directory's modules.
async function inPage(fn, arg, engine) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path.endsWith('.js')) return new Response(readFileSync(resolve(import.meta.dirname, path.slice(1))),
      { headers: { 'content-type': 'text/javascript' } });
    return new Response('<!doctype html>');
  } });
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.port}`);
    return await page.evaluate(fn, arg);
  } finally { await browser.close(); server.stop(true); }
}

for (const backing of ['Blob', 'File', 'ArrayBuffer']) {
  for (const empty of [false, true]) {
    test(`${empty ? 'an empty append preserves' : 'an append extends'} a ${backing}-backed app file`, async () => {
      const result = await inPage(async ({ backing, empty }) => {
        const { createFileStore } = await import('/storage-fs.js');
        const store = createFileStore('append');
        const original = new Uint8Array([0, 128, 255, 65]);
        const source = 'app:/tmp/source', path = 'app:/data/kept', copy = 'app:/data/copy';
        try {
          if (backing === 'ArrayBuffer') await store.writeFile(source, original);
          else await store.putBlob(source, backing === 'File'
            ? new File([original], 'picked.mp3', { type: 'audio/mpeg' })
            : new Blob([original], { type: 'audio/mpeg' }));
          await store.rename(source, path);
          await store.copyFile(path, copy);
          // A view's surrounding bytes do not belong to the append, nor do later caller edits.
          const data = new Uint8Array([99, 66, 0, 254, 99]);
          const append = store.appendFile(path, empty ? data.subarray(1, 1) : data.subarray(1, 4));
          data.fill(88);
          await append;
          const typeAfterAppend = (await store.blob(path, 'application/octet-stream')).blob.type;
          await store.appendFile(path, new Uint8Array());
          const { blob } = await store.blob(path, 'application/octet-stream');
          // A copy keeps a picked file's type: one asked for with none shows the stored type itself.
          const copyType = (await store.blob(copy, '')).blob.type;
          return {
            bytes: Array.from(new Uint8Array(await store.readFile(path))),
            size: (await store.stat(path)).size,
            copy: Array.from(new Uint8Array(await store.readFile(copy))),
            blob: Array.from(new Uint8Array(await blob.arrayBuffer())),
            typeAfterAppend,
            typeAfterEmptyAppend: blob.type,
            copyType,
          };
        } finally { store.close(); }
      }, { backing, empty });
      const bytes = empty ? [0, 128, 255, 65] : [0, 128, 255, 65, 66, 0, 254];
      const type = backing === 'ArrayBuffer' ? 'application/octet-stream' : 'audio/mpeg';
      expect(result).toEqual({ bytes, size: bytes.length, copy: [0, 128, 255, 65], blob: bytes,
        typeAfterAppend: type, typeAfterEmptyAppend: type, copyType: backing === 'ArrayBuffer' ? '' : 'audio/mpeg' });
    }, 60_000);
  }
}

test('a stored Blob with no type is shown with the type asked for, as bytes are', async () => {
  // `exactBodyTo` stores the reply as such a Blob (storage-fs.js `bodyTarget`); a typed one keeps its own type.
  const types = await inPage(async () => {
    const { createFileStore } = await import('/storage-fs.js');
    const store = createFileStore('untyped');
    const pdf = new TextEncoder().encode('%PDF-1.4 tiny');
    try {
      await store.writeFile('app:/data/written.pdf', pdf);
      await store.putBlob('app:/data/fetched.pdf', new Blob([pdf]));
      await store.putBlob('app:/data/picked.pdf', new File([pdf], 'picked.pdf', { type: 'application/x-picked' }));
      const shown = async (path) => (await store.blob(path, 'application/pdf')).blob.type;
      return [await shown('app:/data/written.pdf'), await shown('app:/data/fetched.pdf'), await shown('app:/data/picked.pdf')];
    } finally { store.close(); }
  });
  expect(types).toEqual(['application/pdf', 'application/pdf', 'application/x-picked']);
}, 60_000);

test('a request body bounds only a file the app wrote, which IndexedDB reads whole', async () => {
  // `requestBody` passes `bytesOnly`: a picked file, a recorded video or an `exactBodyTo` reply is a Blob
  // the browser streams as it sends (LLP 1133.008.000 D4). Eight bytes stands in for 64 MiB.
  const result = await inPage(async () => {
    const { createFileStore } = await import('/storage-fs.js');
    const store = createFileStore('body-bound');
    const nine = new Uint8Array(9).fill(7);
    try {
      await store.writeFile('app:/data/written', nine);
      await store.putBlob('app:/data/recorded.mp4', new File([nine], 'clip.mp4', { type: 'video/mp4' }));
      const written = await store.blob('app:/data/written', '', 8, 'exactBodyFrom', true).catch(e => e.code);
      const recorded = (await store.blob('app:/data/recorded.mp4', '', 8, 'exactBodyFrom', true)).blob.size;
      const image = await store.blob('app:/data/recorded.mp4', '', 8).catch(e => e.code);
      IDBObjectStore.prototype.get = IDBObjectStore.prototype.getKey = () => { throw new Error('realpath read the whole file'); };
      return { written, recorded, image, path: await store.realpath('app:/data//written') };
    } finally { store.close(); }
  });
  expect(result).toEqual({ written: 'too-large', recorded: 9, image: 'too-large', path: 'app:/data/written' });
}, 60_000);

test('a rename onto the other kind of entry is EISDIR or ENOTDIR, as rename(2) answers natively', async () => {
  const codes = await inPage(async () => {
    const { createFileStore } = await import('/storage-fs.js');
    const store = createFileStore('rename-kinds');
    const code = (promise) => promise.then(() => 'renamed', (error) => error.code);
    try {
      await store.mkdir('app:/data/folder');
      await store.writeFile('app:/data/file', new Uint8Array([1]));
      return [await code(store.rename('app:/data/file', 'app:/data/folder')),
        await code(store.rename('app:/data/folder', 'app:/data/file'))];
    } finally { store.close(); }
  });
  expect(codes).toEqual(['EISDIR', 'ENOTDIR']);
}, 60_000);

test('known-folder paths refuse with NotSupportedError before browser app storage', async () => {
  const result = await inPage(async () => {
    const { normalizePath } = await import('/storage-fs.js');
    return ['desktop', 'documents', 'downloads', 'music', 'pictures', 'videos', 'screenshots'].map(name => {
      try { normalizePath(`${name}:/shot.png`); return 'allowed'; }
      catch (error) { return [error.name, error.code, error.message]; }
    });
  });
  expect(result).toEqual(Array(7).fill(['NotSupportedError', 'failed', 'NotSupportedError: well-known folders are unavailable on this host']));
});

test('putBlob falls back to ArrayBuffer when IndexedDB refuses Blob puts, keeping MIME types and refusal checks', async () => {
  const result = await inPage(async () => {
    const { createFileStore } = await import('/storage-fs.js');
    const originalPut = IDBObjectStore.prototype.put;
    let blobPutAttempts = 0;
    let failMode = 'blob';
    IDBObjectStore.prototype.put = function (value, ...rest) {
      if (value?.contents instanceof Blob) {
        blobPutAttempts++;
        if (failMode === 'blob') throw new DOMException('Error preparing Blob/File data to be stored in object store', 'UnknownError');
        if (failMode === 'quota') throw new DOMException('Quota exceeded', 'QuotaExceededError');
        if (failMode === 'abort-once') throw new DOMException('transient abort', 'AbortError');
      }
      return originalPut.call(this, value, ...rest);
    };
    const store = createFileStore('webkit-private-fallback');
    try {
      const payload = new Uint8Array([1, 2, 3, 4]);
      const nine = new Uint8Array(9).fill(7);
      await store.putBlob('app:/cache/typed.png', new File([payload], 'a.png', { type: 'image/png' }));
      await store.putBlob('app:/cache/untyped.png', new Blob([payload]));
      await store.putBlob('app:/cache/picked-large.bin', new File([nine], 'big.bin', { type: 'application/octet-stream' }));
      await store.writeFile('app:/cache/written-large.bin', nine);
      await store.copyFile('app:/cache/typed.png', 'app:/cache/copied.png');
      await store.copyFile('app:/cache/picked-large.bin', 'app:/cache/copied-large.bin');
      await store.appendFile('app:/cache/typed.png', new Uint8Array([5]));
      await store.appendFile('app:/cache/picked-large.bin', new Uint8Array([8]));
      const typed = await store.blob('app:/cache/typed.png', 'application/octet-stream');
      const untyped = await store.blob('app:/cache/untyped.png', 'image/webp');
      const copied = await store.blob('app:/cache/copied.png', '');
      const pickedBody = (await store.blob('app:/cache/picked-large.bin', '', 8, 'exactBodyFrom', true)).blob.size;
      const copiedBody = (await store.blob('app:/cache/copied-large.bin', '', 8, 'exactBodyFrom', true)).blob.size;
      const pickedImage = await store.blob('app:/cache/picked-large.bin', '', 8).catch(e => e.code);
      const writtenBody = await store.blob('app:/cache/written-large.bin', '', 8, 'exactBodyFrom', true).catch(e => e.code);
      const refused = await store.putBlob('app:/cache/refused.png', new Blob([payload]), () => new Error('stopped')).then(() => 'ok', e => e.message);
      // QuotaExceededError must never trigger fallback on a fresh store.
      failMode = 'quota';
      const quotaStore = createFileStore('webkit-quota-check');
      let quotaErr;
      try {
        await quotaStore.putBlob('app:/cache/q.png', new Blob([payload]));
      } catch (e) { quotaErr = e.message; }
      finally { quotaStore.close(); }
      // A transient AbortError must neither fall back to bytes nor latch `noBlobs` for later puts.
      failMode = 'abort-once';
      const abortStore = createFileStore('webkit-abort-check');
      let abortErr, attemptsAfterAbort = 0;
      try {
        const before = blobPutAttempts;
        try { await abortStore.putBlob('app:/cache/a.png', new Blob([payload])); }
        catch (e) { abortErr = e.message; }
        failMode = 'ok';
        await abortStore.putBlob('app:/cache/a.png', new Blob([payload]));
        attemptsAfterAbort = blobPutAttempts - before;
      } finally { abortStore.close(); }
      return {
        blobPutAttempts,
        typedBytes: Array.from(new Uint8Array(await typed.blob.arrayBuffer())),
        typedType: typed.blob.type,
        untypedType: untyped.blob.type,
        copiedType: copied.blob.type,
        pickedBody,
        copiedBody,
        pickedImage,
        writtenBody,
        refused,
        quotaErr,
        abortErr,
        attemptsAfterAbort,
      };
    } finally {
      IDBObjectStore.prototype.put = originalPut;
      store.close();
    }
  });
  expect(result).toEqual({
    blobPutAttempts: 4,
    typedBytes: [1, 2, 3, 4, 5],
    typedType: 'image/png',
    untypedType: 'image/webp',
    copiedType: 'image/png',
    pickedBody: 10,
    copiedBody: 9,
    pickedImage: 'too-large',
    writtenBody: 'too-large',
    refused: 'stopped',
    quotaErr: 'Quota exceeded',
    abortErr: 'transient abort',
    attemptsAfterAbort: 2,
  });
}, 60_000);

// WebKit's own refusal: `put` returns, then its request fails and the transaction
// aborts. It refuses only in an ephemeral session, which a Playwright context is
// and a private window in Safari is too.
webkit('a picked File is stored in a WebKit session that refuses a Blob', async () => {
  const result = await inPage(async () => {
    const { createFileStore } = await import('/storage-fs.js');
    const refusal = await new Promise((done, failed) => {
      const open = indexedDB.open('blob-refusal');
      open.onerror = () => failed(open.error);
      open.onupgradeneeded = () => open.result.createObjectStore('files');
      open.onsuccess = () => {
        const transaction = open.result.transaction('files', 'readwrite');
        transaction.objectStore('files').put(new Blob(['a']), 'a');
        transaction.oncomplete = () => done('stored');
        transaction.onabort = () => done(transaction.error.name);
      };
    });
    const store = createFileStore('webkit-ephemeral');
    try {
      const nine = new Uint8Array(9).fill(7);
      await store.putBlob('app:/cache/picked.png', new File([new Uint8Array([1, 2, 3, 4])], 'picked.png', { type: 'image/png' }));
      await store.putBlob('app:/cache/picked-large.bin', new File([nine], 'big.bin', { type: 'application/octet-stream' }));
      await store.writeFile('app:/cache/written-large.bin', nine);
      const { blob } = await store.blob('app:/cache/picked.png', 'application/octet-stream');
      const pickedBody = (await store.blob('app:/cache/picked-large.bin', '', 8, 'exactBodyFrom', true)).blob.size;
      const writtenBody = await store.blob('app:/cache/written-large.bin', '', 8, 'exactBodyFrom', true).catch(e => e.code);
      return {
        refusal,
        bytes: Array.from(new Uint8Array(await store.readFile('app:/cache/picked.png'))),
        type: blob.type,
        pickedBody,
        writtenBody,
      };
    } finally { store.close(); }
  }, undefined, 'webkit');
  expect(result).toEqual({ refusal: 'UnknownError', bytes: [1, 2, 3, 4], type: 'image/png', pickedBody: 9, writtenBody: 'too-large' });
}, 60_000);
