import { expect } from 'bun:test';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { glueDeclarations, hostFixtureFile, wasmSource } from './glue-fixture.mjs';

const { chromium: test } = await engineTests(['chromium']);

// One list, as a draw records it once the handle has a size: clear, name the handle, draw it over the bitmap. The
// JS target's draw asks the page for the handle's size, as the TypeScript recorder does.
const draw = `export function list(src, [w, h]) {
  const records = [[55, [0, 0, 20, 20]], [70, [1, ...Array.from(src, c => c.codePointAt(0))]], [71, [1, 0, 0, w, h, 0, 0, 20, 20]]];
  const bytes = new Uint8Array(8 + records.reduce((n, [, k]) => n + 8 + k.length * 8, 0)), v = new DataView(bytes.buffer);
  v.setUint32(0, 0x44324345, true); v.setUint32(4, 1, true);
  let at = 8;
  for (const [code, k] of records) {
    v.setUint32(at, code, true); v.setUint32(at + 4, k.length, true); at += 8;
    for (const n of k) { v.setFloat64(at, n, true); at += 8; }
  }
  return bytes;
}
export const drawer = {
  draw(q) {
    const before = pending(), size = exact.canvas2dHost.image(JSON.stringify({ canvas: q.canvas, src: globalThis.pictureSource }));
    if (!size) globalThis.loading ??= pending() - before;
    return { lists: size ? [list(globalThis.pictureSource, JSON.parse(size))] : [], frame: false };
  }, retire() {}
};`;

// Start the wasm host's canvas piece with a stand-in runner.
const wasmCanvas = `import { afterPaintPieces } from './navigation.js';
export const views = new Map(), inflight = new Set();
const root = document.getElementById('exact-root'), host = { incarnation: 0 }, agentMode = true;
const applyBatch = () => {}, inertAncestor = () => false, now = () => 0, log = () => {};
const replacements = { changed() {} };
${glueDeclarations(wasmSource, ['loadAfterPaint', 'picker', 'track', 'pieces'])}
export { pieces };`;

function serve() {
  const webJs = ['canvas2d.js', 'package-session.js'];
  return Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const name = new URL(request.url).pathname.slice(1), script = { headers: { 'content-type': 'text/javascript' } };
    if (name === 'draw.js') return new Response(draw, script);
    if (name === 'canvas2d-wasm.js') return new Response(wasmCanvas, script);
    if (name.endsWith('.js')) return new Response(hostFixtureFile(resolve(import.meta.dirname, webJs.includes(name) ? '../../web-js' : '..', name)), script);
    return new Response('<!doctype html><main id="exact-root"></main>', { headers: { 'content-type': 'text/html' } });
  } });
}

for (const target of ['js', 'wasm']) test(`${target}: a 2D canvas draws an app:/ file and the file a package puts in its place`, async () => {
  const server = serve(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ deviceScaleFactor: 1 });
    await page.goto(`${server.url}?agent=1&storage=canvas-app-file-${target}`);
    await page.evaluate(async target => {
      const appId = 'canvas-app-file', path = globalThis.pictureSource = 'app:/tmp/shots/picture.png';
      globalThis.exact = { compat: { inputs: { app: appId } } };
      const { storageKey } = await import('/storage-environment.js');
      const { createFileStore } = await import('/storage-fs.js');
      const { packageFiles } = await import('/package-session.js');
      const store = createFileStore(storageKey(appId)), files = packageFiles(async () => store);
      globalThis.put = async color => {
        const picture = new OffscreenCanvas(4, 4), ctx = picture.getContext('2d');
        ctx.fillStyle = color; ctx.fillRect(0, 0, 4, 4);
        await files.putAll([{ path, blob: await picture.convertToBlob({ type: 'image/png' }) }]);
      };
      await put('rgb(255, 0, 0)');

      const el = document.createElement('div'), surface = document.createElement('canvas');
      el.dataset.view = '1'; el.dataset.bitmapWidth = '20'; el.dataset.bitmapHeight = '20';
      el.style.cssText = 'position:relative;width:20px;height:20px';
      surface.dataset.surface = ''; surface.style.cssText = 'position:absolute;inset:0;width:100%;height:100%';
      el.append(surface); document.getElementById('exact-root').append(el);
      // Each answer the page gives for the handle: `[src, width, height, ok, lifetimes]`.
      const answers = [];
      let heard = () => {};
      globalThis.answer = async n => { while (answers.length < n) await new Promise(r => { heard = r; }); return answers[n - 1].slice(0, 4); };
      globalThis.pixel = () => Array.from(el.querySelector('canvas').getContext('2d').getImageData(10, 10, 1, 1).data);
      globalThis.pictureURL = () => exact.appURLCached(path);
      if (target === 'js') {
        const { engine } = await import('/canvas2d.js');
        const views = new Map([[1, el]]), inflight = { n: 0 };
        globalThis.pending = () => inflight.n;
        const canvases = engine({ data: { appId }, clock: { now: 0, agent: true }, inflight, journal: [], After: [], views, viewId: () => 1 });
        const answered = exact.wasm.exact_canvas_image, writeIn = exact.writeIn;
        let payload = '';
        exact.writeIn = text => { payload = text; return writeIn(text); };
        exact.wasm.exact_canvas_image = n => { const r = answered(n); answers.push(payload.split('\0')); heard(); return r; };
        canvases.args({ e: el, name: 'picture', args: [], types: [], names: [], mounted: 0 });
      } else {
        // The runner's part: it asks for the handle with its first draw, and draws again at each answer.
        const { list } = await import('/draw.js');
        const { pieces, views, inflight } = await import('/canvas2d-wasm.js');
        views.set(1, el);
        globalThis.pending = () => inflight.size;
        const memory = { buffer: new ArrayBuffer(8) };
        let payload = '', seq = 1;
        exact.send = () => {};
        exact.writeIn = text => { payload = text; return 0; };
        exact.wasm = { memory, exact_canvas_fonts: () => 0,
          exact_canvas_geometry() {
            pieces.canvas2d({ id: 1, fresh: true, lifetime: 1, generation: 0, w: 20, h: 20, scale: 1, stretch: true, lists: [] });
            const before = pending();
            pieces.canvas2d({ images: [path] });
            globalThis.loading = pending() - before;
            return 0;
          },
          exact_canvas_image() {
            const answer = payload.split('\0');
            if (answer[3] === '1') {
              const bytes = list(path, [Number(answer[1]), Number(answer[2])]);
              memory.buffer = bytes.buffer;
              pieces.canvas2d({ id: 1, lifetime: 1, generation: 0, seq: seq++, lists: [[0, bytes.length]] });
            }
            answers.push(answer); heard();
            return 0;
          } };
        pieces.canvas2d({ id: 1, watch: true });
      }
    }, target);
    const path = 'app:/tmp/shots/picture.png';
    expect(await page.evaluate(() => answer(1))).toEqual([path, '4', '4', '1']);
    const first = await page.evaluate(() => ({ pixel: pixel(), url: pictureURL(), inflight: pending(), loading }));
    // (the JS target counts the handle its draw asked for as well)
    expect(first).toEqual({ pixel: [255, 0, 0, 255], url: expect.stringMatching(/^blob:/), inflight: 0, loading: expect.any(Number) });
    expect(first.loading).toBeGreaterThan(0);

    // A package's `files.putAll` replaces the file: the handle is decoded again, counted in flight until it answers.
    expect(await page.evaluate(async () => { await put('rgb(0, 0, 255)'); return pending(); })).toBe(1);
    expect(await page.evaluate(() => answer(2))).toEqual([path, '4', '4', '1']);
    const second = await page.evaluate(async first => {
      await new Promise(r => setTimeout(r, 0)); // the glue revokes a replaced URL in a task of its own
      return { pixel: pixel(), fresh: pictureURL() !== first, revoked: await fetch(first).then(() => false, () => true), inflight: pending() };
    }, first.url);
    expect(second).toEqual({ pixel: [0, 0, 255, 255], fresh: true, revoked: true, inflight: 0 });
  } finally { await browser.close(); server.stop(true); }
}, 30000);

test('a retained CanvasPattern repaints with the new picture after its app:/ file is replaced', async () => {
  const server = serve(), browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ deviceScaleFactor: 1 });
    await page.goto(`${server.url}?agent=1&storage=canvas-pattern-replace`);
    await page.evaluate(async () => {
      const appId = 'canvas-pattern-replace', path = 'app:/tmp/shots/tile.png';
      globalThis.exact = { compat: { inputs: { app: appId } } };
      const { storageKey } = await import('/storage-environment.js');
      const { createFileStore } = await import('/storage-fs.js');
      const { packageFiles } = await import('/package-session.js');
      const store = createFileStore(storageKey(appId)), files = packageFiles(async () => store);
      globalThis.put = async color => {
        const picture = new OffscreenCanvas(4, 4), ctx = picture.getContext('2d');
        ctx.fillStyle = color; ctx.fillRect(0, 0, 4, 4);
        await files.putAll([{ path, blob: await picture.convertToBlob({ type: 'image/png' }) }]);
      };
      await put('rgb(255, 0, 0)');

      const el = document.createElement('div'), surface = document.createElement('canvas');
      el.dataset.view = '1'; el.dataset.bitmapWidth = '20'; el.dataset.bitmapHeight = '20';
      el.style.cssText = 'position:relative;width:20px;height:20px';
      surface.dataset.surface = ''; surface.style.cssText = 'position:absolute;inset:0;width:100%;height:100%';
      el.append(surface); document.getElementById('exact-root').append(el);
      const encode = records => {
        const bytes = new Uint8Array(8 + records.reduce((n, [, k]) => n + 8 + k.length * 8, 0)), v = new DataView(bytes.buffer);
        v.setUint32(0, 0x44324345, true); v.setUint32(4, 1, true);
        let at = 8;
        for (const [code, k] of records) {
          v.setUint32(at, code, true); v.setUint32(at + 4, k.length, true); at += 8;
          for (const n of k) { v.setFloat64(at, n, true); at += 8; }
        }
        return bytes;
      };
      const { pieces, views } = await import('/canvas2d-wasm.js');
      views.set(1, el);
      const memory = { buffer: new ArrayBuffer(8) };
      let payload = '', seq = 1, answers = [], heard = () => {};
      const send = records => {
        const bytes = encode(records);
        memory.buffer = bytes.buffer;
        pieces.canvas2d({ id: 1, lifetime: 1, generation: 0, seq: seq++, lists: [[0, bytes.length]] });
      };
      globalThis.answer = async n => { while (answers.length < n) await new Promise(r => { heard = r; }); return answers[n - 1]; };
      globalThis.pixel = () => Array.from(el.querySelector('canvas').getContext('2d').getImageData(10, 10, 1, 1).data);
      globalThis.replay = send;
      exact.send = () => {};
      exact.writeIn = text => { payload = text; return 0; };
      exact.wasm = {
        memory, exact_canvas_fonts: () => 0,
        exact_canvas_geometry() {
          pieces.canvas2d({ id: 1, fresh: true, lifetime: 1, generation: 0, w: 20, h: 20, scale: 1, stretch: true, lists: [] });
          pieces.canvas2d({ images: [path] });
          return 0;
        },
        exact_canvas_image() {
          const a = payload.split('\0');
          if (a[3] === '1') {
            // First decode defines the pattern and sets fillStyle; later decodes only fill using the retained pattern.
            if (answers.length === 0) {
              send([
                [70, [1, ...Array.from(path, c => c.codePointAt(0))]],
                [34, [2, 1, 0]],
                [35, [2, 1, 0, 0, 1, 0, 0]],
                [36, [2]],
                [53, [0, 0, 20, 20]],
              ]);
            } else {
              send([[53, [0, 0, 20, 20]]]);
            }
          }
          answers.push(a); heard();
          return 0;
        },
      };
      pieces.canvas2d({ id: 1, watch: true });
    });
    await page.evaluate(() => answer(1));
    expect(await page.evaluate(() => pixel())).toEqual([255, 0, 0, 255]);
    // Replace the file and repaint with ONLY fillRect (no op 34/36).
    await page.evaluate(async () => { await put('rgb(0, 0, 255)'); await answer(2); });
    expect(await page.evaluate(() => pixel())).toEqual([0, 0, 255, 255]);
    // Save over fillPattern with a color, restore after replacing the file again, and verify restored pattern refreshes too.
    await page.evaluate(async () => {
      replay([[1, []], [10, [0, 128, 0, 1]], [53, [0, 0, 20, 20]]]);
    });
    expect(await page.evaluate(() => pixel())).toEqual([0, 128, 0, 255]);
    await page.evaluate(async () => {
      await put('rgb(255, 255, 0)');
      await answer(3);
      replay([[2, []], [53, [0, 0, 20, 20]]]);
    });
    expect(await page.evaluate(() => pixel())).toEqual([255, 255, 0, 255]);
  } finally { await browser.close(); server.stop(true); }
}, 30000);
