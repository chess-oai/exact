import { expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { stageRuntime } from './tests/stand-ins.mjs';

for (const storage of ['available', 'absent', 'refused', 'unprepared']) {
  test(storage === 'available' ? 'picked files follow equal-size writes and deletion with a fixed storage clock'
    : storage === 'unprepared' ? 'picked files remain viewable when their storage directory cannot be created'
    : `picked files remain viewable when app storage is ${storage}`, async () => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      const probe = path === '/picker-glue.js' ? '\nexport { picked };' : '';
      if (path.endsWith('.js')) return new Response(readFileSync(resolve(import.meta.dirname, path.slice(1)), 'utf8') + probe,
        { headers: { 'content-type': 'text/javascript' } });
      return new Response('<!doctype html><input type="file">', { headers: { 'content-type': 'text/html' } });
    } });
    let browser;
    try {
      browser = await suiteBrowser();
      const page = await browser.newPage();
      await page.goto(`${server.url.href}?agent=1${storage !== 'absent' ? '&storage=picked' : ''}`);
      await page.setInputFiles('input', { name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('original') });
      const result = await page.evaluate(async storage => {
        Date.now = () => 1000;
        let directoryRefused = false;
        if (storage === 'unprepared') {
          const put = IDBObjectStore.prototype.put;
          IDBObjectStore.prototype.put = function (value, ...args) {
            if (value.path === 'app:/tmp/picked' && value.kind === 'directory') {
              directoryRefused = true;
              throw new DOMException('Storage quota exceeded', 'QuotaExceededError');
            }
            return put.call(this, value, ...args);
          };
        }
        if (storage === 'refused') indexedDB.open = () => {
          const request = {};
          queueMicrotask(() => {
            request.error = new DOMException('Storage is disabled', 'SecurityError');
            request.onerror();
          });
          return request;
        };
        const appId = 'picker-url-test', path = 'app:/tmp/picked/notes.txt';
        globalThis.exact = {compat:{inputs:{app:appId}}};
        const { picked } = await import('/picker-glue.js');
        const {assetDelivery} = await import('/gpu-assets.js');
        const sent = [];
        const picker = exact.picker({ appId, pickedPath: name => `app:/tmp/picked/${name}`,
          dispatch: (...args) => sent.push(args), log() {} });
        await picker.change(document.querySelector('input'), 7);
        async function readers() {
          const frame = document.createElement('iframe');
          let error = false;
          frame.addEventListener('error', () => { error = true; });
          const state = { path, live: true };
          await picker.appFrame(frame, state);
          const direct = error ? '' : await (await fetch(frame.src)).text();
          if (state.url) URL.revokeObjectURL(state.url);
          const given = { path: `/assets/view.html?file=${encodeURIComponent(path)}`, live: true, dispose() {} };
          await picker.appFrame(frame, given, () => {}, src => frame.setAttribute('src', src));
          const url = new URL(frame.src).searchParams.get('file');
          const page = url ? await (await fetch(url)).text() : '';
          given.dispose();
          let shared = '';
          Object.defineProperties(navigator, {
            canShare: { configurable: true, value: () => true },
            share: { configurable: true, value: async ({ files }) => { shared = await files[0].text(); } },
          });
          const share = await picker.share({}, [{ path }]);
          const entry = {id:1,view:1}, names = [path];
          let gpuText;
          const gpu = {
            gpu_assets:()=>JSON.stringify({requests:names.splice(0),retired:[]}),
            gpu_asset:(_,name,bytes)=>{ gpuText = bytes ? new TextDecoder().decode(bytes) : ''; return true; },
          };
          const delivery = assetDelivery({getModule:()=>gpu,live:()=>entry,
            baseURI:()=>document.baseURI,fetch:()=>{ throw new Error('app files must not fetch'); }});
          await delivery.settled(()=>[entry]);
          return { direct, page, shared, gpu:gpuText, share: share.startsWith('share: refused:') ? 'refused' : share };
        }
        // A URL the cache stops answering still reads in the task of the lookup that replaced or dropped it,
        // and is revoked a task later (picker-glue.js `retire`). Call this as that lookup answers, before
        // any other await: its timer is set after the cache's, so it fires after it.
        const retirement = async url => {
          const held = await fetch(url).then(() => true, () => false);
          await new Promise(resolve => setTimeout(resolve, 0));
          return { held, revoked: await fetch(url).then(() => false, () => true) };
        };
        const original = await picker.appURL(path);
        const result = {
          sent, fallback: picked.has(path),
          original: original ? await (await fetch(original)).text() : '',
          cached: await picker.appURL(path) === original,
          missing: await picker.appURL('app:/tmp/picked/missing.txt'),
          readers: await readers(),
        };
        if (storage !== 'available' && storage !== 'unprepared') return result;
        const { storageKey } = await import('/storage-environment.js');
        const { createFileStore } = await import('/storage-fs.js');
        const store = createFileStore(storageKey(appId));
        try {
          if (storage === 'unprepared') {
            const other = 'app:/data/kept.txt';
            await store.writeFile(other, new TextEncoder().encode('stored'));
            const url = await picker.appURL(other);
            result.directoryRefused = directoryRefused;
            result.otherFile = await (await fetch(url)).text();
            return result;
          }
          const before = await store.stat(path);
          await store.writeFile(path, new TextEncoder().encode('replaced'));
          const updated = await exact.appURL(path, appId);
          const originalRetired = await retirement(original);
          Object.assign(result, {
            sameMetadata: before.modifiedMs === (await store.stat(path)).modifiedMs && before.size === (await store.stat(path)).size,
            stored: new TextDecoder().decode(await store.readFile(path)),
            updated: await (await fetch(updated)).text(),
            cachedUpdate: await picker.appURL(path) === updated,
            originalRetired,
            updatedReaders: await readers(),
          });
          // Recreate without an intervening URL lookup, so deletion cannot clear the cache.
          await store.rm(path);
          await store.putBlob(path, new File(['recreate'], 'notes.txt', { type: 'text/plain' }));
          const recreated = await picker.appURL(path);
          result.updatedRetired = await retirement(updated);
          result.recreated = await (await fetch(recreated)).text();
          await store.rm(path);
          result.deleted = await picker.appURL(path);
          result.recreatedRetired = await retirement(recreated);
          result.deletedReaders = await readers();
          return result;
        } finally { store.close(); }
      }, storage);
      const retired = { held: true, revoked: true };
      expect(result).toEqual({
        sent: [[7, 26, 'app:/tmp/picked/notes.txt\tnotes.txt\ttext/plain\t8\t\t\t']],
        original: 'original', cached: true, missing: '', fallback: storage !== 'available',
        readers: { direct: 'original', page: 'original', shared: 'original', gpu: 'original', share: 'share: shared' },
        ...(storage === 'unprepared' ? { directoryRefused: true, otherFile: 'stored' } : {}),
        ...(storage === 'available' ? { sameMetadata: true, stored: 'replaced', updated: 'replaced', cachedUpdate: true,
          originalRetired: retired, recreated: 'recreate', updatedRetired: retired, deleted: '', recreatedRetired: retired,
          updatedReaders: { direct: 'replaced', page: 'replaced', shared: 'replaced', gpu: 'replaced', share: 'share: shared' },
          deletedReaders: { direct: '', page: '', shared: '', gpu: '', share: 'refused' } } : {}),
      });
    } finally { await browser?.close(); server.stop(true); }
  }, 60_000);
}

test('describe revokes its video object URL on metadata error and save aborts failed writables', async () => {
  const prevExact = globalThis.exact;
  const prevDocument = Object.getOwnPropertyDescriptor(globalThis, 'document');
  const prevCreate = URL.createObjectURL, prevRevoke = URL.revokeObjectURL;
  const created = [], revoked = [], removedSrc = [];
  let serial = 0;
  globalThis.exact = {};
  Object.defineProperty(globalThis, 'document', {
    configurable: true,
    value: {
      createElement(tag) {
        if (tag !== 'video') return {};
        const el = {
          preload: '', muted: false, videoWidth: 0, videoHeight: 0, duration: NaN,
          removeAttribute(name) { if (name === 'src') removedSrc.push(true); },
          set src(_) { queueMicrotask(() => el.onerror?.(new Event('error'))); },
        };
        return el;
      },
    },
  });
  URL.createObjectURL = () => { const url = `blob:video-${++serial}`; created.push(url); return url; };
  URL.revokeObjectURL = url => { revoked.push(url); };
  try {
    await import(`./picker-glue.js?cleanup=${Date.now()}`);
    const sent = [], logs = [];
    const picker = globalThis.exact.picker({
      appId: 'picker-cleanup-test',
      pickedPath: name => `app:/tmp/picked/${name}`,
      dispatch: (...args) => sent.push(args),
      log: line => logs.push(line),
    });
    const broken = new File([new Uint8Array([0, 1, 2])], 'broken.mp4', { type: 'video/mp4' });
    await picker.change({ files: [broken], value: 'broken.mp4' }, 3);
    expect(created).toEqual(['blob:video-1']);
    expect(revoked).toEqual(['blob:video-1']);
    expect(removedSrc).toEqual([true]);
    expect(sent).toEqual([[3, 26, 'app:/tmp/picked/broken.mp4\tbroken.mp4\tvideo/mp4\t3\t\t\t']]);

    for (const failAt of ['write', 'close']) {
      let aborted = 0;
      sent.length = 0; logs.length = 0;
      const handle = {
        name: 'out.txt',
        async createWritable() {
          return {
            async write() { if (failAt === 'write') throw new DOMException('full', 'QuotaExceededError'); },
            async close() { if (failAt === 'close') throw new DOMException('commit failed', 'InvalidStateError'); },
            async abort() { aborted++; },
          };
        },
      };
      await picker.save({ present: true, view: 9, text: 'hello' }, Promise.resolve(handle));
      expect(aborted, failAt).toBe(1);
      expect(sent, failAt).toEqual([[9, 27, '']]);
      expect(logs[0], failAt).toStartWith('saveFile: refused:');
    }
  } finally {
    URL.createObjectURL = prevCreate;
    URL.revokeObjectURL = prevRevoke;
    if (prevDocument) Object.defineProperty(globalThis, 'document', prevDocument); else delete globalThis.document;
    if (prevExact === undefined) delete globalThis.exact; else globalThis.exact = prevExact;
  }
});

test('below-the-fold lazy app:/ images follow replaced URLs before the prior URL is revoked', async () => {
  const staged = mkdtempSync(resolve(tmpdir(), 'exact-lazy-app-url-'));
  stageRuntime(staged, ['rt.js', 'rt-link.js', 'image-link.js', 'symbols-link.js', 'image-pass.js', 'symbols.js', 'resources.js', 'clock.js', 'overlay.js']);
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path.startsWith('/js/')) {
      const file = path.slice('/js/'.length);
      const fromStaged = resolve(staged, file);
      const fromWeb = resolve(import.meta.dirname, file);
      const chosen = file !== 'picker-glue.js' && existsSync(fromStaged) ? fromStaged : fromWeb;
      return new Response(readFileSync(chosen), { headers: { 'content-type': 'text/javascript' } });
    }
    if (path.endsWith('.js')) {
      return new Response(readFileSync(resolve(import.meta.dirname, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response(
      '<!doctype html><body><div style="height:10000px"></div><div id="below"></div></body>',
      { headers: { 'content-type': 'text/html' } },
    );
  } });
  let browser;
  try {
    browser = await suiteBrowser('chromium', { timeout: 10000 });
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    const logs = [];
    page.on('console', m => logs.push(m.text()));
    page.on('pageerror', e => logs.push(String(e)));
    await page.goto(`${server.url.href}?agent=1&storage=lazy`);
    const result = await page.evaluate(async () => {
      const appId = 'lazy-app-url-test', path = 'app:/data/photo.png';
      globalThis.exact = { compat: { inputs: { app: appId } } };
      const { storageKey } = await import('/storage-environment.js');
      const { createFileStore } = await import('/storage-fs.js');
      const store = createFileStore(storageKey(appId));
      const makePng = (w, h, color) => new Promise(ok => {
        const c = Object.assign(document.createElement('canvas'), { width: w, height: h });
        const g = c.getContext('2d'); g.fillStyle = color; g.fillRect(0, 0, w, h);
        c.toBlob(b => ok(b), 'image/png');
      });
      try {
        await store.putBlob(path, await makePng(1, 1, '#f00'));
        const rt = await import('/js/rt.js');
        await import('/js/symbols-link.js');
        const { symbols } = await import('/js/symbols.js');
        rt.data.appId = appId;
        symbols({});

        const below = document.getElementById('below');
        const img = document.createElement('img');
        img.loading = 'lazy';
        img.width = 10; img.height = 10;
        let errors = 0, loads = 0;
        img.addEventListener('error', () => { errors++; });
        img.addEventListener('load', () => { loads++; });
        below.appendChild(img);

        // Mount via JS symbols.js `appSource` while below the fold so Chromium defers the fetch.
        rt.PropHooks.src(img, path);
        await new Promise((ok, fail) => {
          const deadline = Date.now() + 5000;
          const check = () => {
            if (rt.inflight.n === 0 && img.getAttribute('src')?.startsWith('blob:')) return ok();
            if (Date.now() > deadline) return fail(new Error(`initial appURL never resolved: inflight=${rt.inflight.n} src=${img.getAttribute('src')} app=${img.$app}`));
            setTimeout(check, 5);
          };
          check();
        });
        const firstUrl = img.getAttribute('src');
        const deferredBeforeScroll = !img.complete || img.naturalWidth === 0;

        // Overwrite the stored file and trigger another reader's lookup so the first URL is replaced and retired.
        const picker = globalThis.exact.picker({ appId, pickedPath: n => `app:/tmp/picked/${n}`, dispatch() {}, log() {} });
        const notified = [];
        const unwatchPicker = picker.watchAppURL(path, url => notified.push(url));
        await store.putBlob(path, await makePng(2, 2, '#00f'));
        const secondUrl = await globalThis.exact.appURL(path, appId);
        // Wait past retire()'s setTimeout(0) so the first URL is genuinely revoked before scrolling into view.
        await new Promise(ok => setTimeout(ok, 30));
        const firstRevoked = await fetch(firstUrl).then(() => false, () => true);
        const updatedBeforeScroll = img.getAttribute('src');

        // Scroll the lazy <img> into view and wait for it to load the replacement URL.
        const loaded = new Promise((ok, fail) => {
          if (img.complete && img.naturalWidth > 0) return ok();
          img.addEventListener('load', () => ok(), { once: true });
          img.addEventListener('error', () => fail(new Error('lazy img failed to load after URL replacement')), { once: true });
        });
        img.scrollIntoView();
        await loaded;
        const sizeAfterReplace = [img.naturalWidth, img.naturalHeight];

        // Deleting the file notifies mounted readers to clear src, and disconnecting unsubscribes.
        await store.rm(path);
        const afterDelete = await globalThis.exact.appURL(path, appId);
        const srcAfterDelete = img.getAttribute('src');
        unwatchPicker();

        // Re-create after disconnect: disconnected image and unwatched picker listener must not be updated.
        img.remove();
        await store.putBlob(path, await makePng(3, 3, '#0f0'));
        const thirdUrl = await globalThis.exact.appURL(path, appId);
        const srcAfterDisconnect = img.getAttribute('src');

        return {
          deferredBeforeScroll,
          changed: firstUrl !== secondUrl,
          firstRevoked,
          updatedBeforeScrollMatches: updatedBeforeScroll === secondUrl,
          pickerNotified: notified.length === 2 && notified[0] === secondUrl && notified[1] === '',
          sizeAfterReplace,
          errors,
          loads,
          afterDelete,
          srcAfterDelete,
          thirdCreated: thirdUrl.startsWith('blob:'),
          srcAfterDisconnect,
        };
      } finally { store.close(); }
    });
    expect(result).toEqual({
      deferredBeforeScroll: true,
      changed: true,
      firstRevoked: true,
      updatedBeforeScrollMatches: true,
      pickerNotified: true,
      sizeAfterReplace: [2, 2],
      errors: 0,
      loads: 1,
      afterDelete: '',
      srcAfterDelete: null,
      thirdCreated: true,
      srcAfterDisconnect: null,
    });
  } finally {
    await browser?.close();
    server.stop(true);
    rmSync(staged, { recursive: true, force: true });
  }
}, 60_000);

test('packageFiles writes refresh mounted app:/ images without re-setting src', async () => {
  const staged = mkdtempSync(resolve(tmpdir(), 'exact-pkg-img-refresh-'));
  stageRuntime(staged, ['rt.js', 'rt-link.js', 'image-link.js', 'symbols-link.js', 'image-pass.js', 'symbols.js', 'resources.js', 'clock.js', 'overlay.js', 'package-session.js']);
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path.startsWith('/js/')) {
      const file = path.slice('/js/'.length);
      const fromStaged = resolve(staged, file);
      const fromWeb = resolve(import.meta.dirname, file);
      const chosen = file !== 'picker-glue.js' && existsSync(fromStaged) ? fromStaged : fromWeb;
      return new Response(readFileSync(chosen), { headers: { 'content-type': 'text/javascript' } });
    }
    if (path.endsWith('.js')) {
      return new Response(readFileSync(resolve(import.meta.dirname, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response('<!doctype html><body><div id="mount"></div></body>', { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser('chromium', { timeout: 10000 });
    const page = await browser.newPage({ viewport: { width: 400, height: 300 } });
    await page.goto(`${server.url.href}?agent=1&storage=pkg-img-refresh`);
    const result = await page.evaluate(async () => {
      const appId = 'pkg-img-refresh', path = 'app:/data/live.png';
      globalThis.exact = { compat: { inputs: { app: appId } } };
      const { storageKey } = await import('/storage-environment.js');
      const { createFileStore } = await import('/storage-fs.js');
      const { packageFiles } = await import('/js/package-session.js');
      const store = createFileStore(storageKey(appId));
      const files = packageFiles(async () => store);
      const makePng = (w, h, color) => new Promise(ok => {
        const c = Object.assign(document.createElement('canvas'), { width: w, height: h });
        const g = c.getContext('2d'); g.fillStyle = color; g.fillRect(0, 0, w, h);
        c.toBlob(b => ok(b), 'image/png');
      });
      const waitLoad = img => new Promise((ok, fail) => {
        if (img.complete && img.naturalWidth > 0) return ok([img.naturalWidth, img.naturalHeight]);
        img.addEventListener('load', () => ok([img.naturalWidth, img.naturalHeight]), { once: true });
        img.addEventListener('error', () => fail(new Error('img failed to load')), { once: true });
      });
      try {
        await files.put(path, await makePng(2, 2, '#f00'));
        const rt = await import('/js/rt.js');
        await import('/js/symbols-link.js');
        const { symbols } = await import('/js/symbols.js');
        rt.data.appId = appId;
        symbols({});
        const img = document.createElement('img');
        document.getElementById('mount').appendChild(img);
        rt.PropHooks.src(img, path);
        await new Promise((ok, fail) => {
          const end = Date.now() + 5000;
          const poll = () => img.getAttribute('src')?.startsWith('blob:') ? ok() : Date.now() > end ? fail(new Error('timed out')) : setTimeout(poll, 5);
          poll();
        });
        const firstSrc = img.getAttribute('src');
        const firstSize = await waitLoad(img);

        // Package replaces the file via `write` -> mounted image reloads automatically.
        const secondBytes = await (await makePng(5, 3, '#00f')).arrayBuffer();
        const reloadedWrite = new Promise(ok => img.addEventListener('load', () => ok([img.naturalWidth, img.naturalHeight]), { once: true }));
        await files.write(path, secondBytes);
        const secondSrc = img.getAttribute('src');
        const secondSize = await reloadedWrite;

        // Package replaces the file via `putAll` -> mounted image reloads again.
        const reloadedPutAll = new Promise(ok => img.addEventListener('load', () => ok([img.naturalWidth, img.naturalHeight]), { once: true }));
        await files.putAll([{ path, blob: await makePng(7, 4, '#0f0') }]);
        const thirdSrc = img.getAttribute('src');
        const thirdSize = await reloadedPutAll;

        // Package removes the file -> mounted image clears src.
        await files.remove(path);
        const afterRemove = img.getAttribute('src');
        return {
          firstSize, secondSize, thirdSize,
          changedWrite: secondSrc !== firstSrc,
          changedPutAll: thirdSrc !== secondSrc,
          afterRemove,
        };
      } finally { store.close(); }
    });
    expect(result).toEqual({
      firstSize: [2, 2],
      secondSize: [5, 3],
      thirdSize: [7, 4],
      changedWrite: true,
      changedPutAll: true,
      afterRemove: null,
    });
  } finally {
    await browser?.close();
    server.stop(true);
    rmSync(staged, { recursive: true, force: true });
  }
}, 60_000);
