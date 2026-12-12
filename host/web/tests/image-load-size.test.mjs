// An image's `load` hands its action an `ImageLoadEvent` (LLP 1011 §2): in both runtimes, the browser's
// `naturalWidth` and `naturalHeight`, or, where it gives 0 on an axis, the size layout gave the content box. An image
// that loaded before its listeners attached, as an adopted page's may have, settles the same way.
import { expect } from 'bun:test';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { encodePng } from '../../../scripts/png.mjs';
import { glueDeclarations, hostFixtureFile as readFileSync } from './glue-fixture.mjs';

const engineTest = await engineTests();
const svg = text => `data:image/svg+xml,${encodeURIComponent(text)}`;
const sources = {
  raster: `data:image/png;base64,${Buffer.from(encodePng({ width: 4, height: 3, data: new Uint8Array(48).fill(255) })).toString('base64')}`,
  // A ratio and no size: the browser's own answer, whatever it is.
  ratio: svg("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 30 40'/>"),
  // Its own size is 0: the content box, padding aside.
  zero: svg("<svg xmlns='http://www.w3.org/2000/svg' width='0' height='0'/>"),
};
// Settled before the listeners attach: a picture whose own size is 0 loaded, and one that is no picture failed.
const settled = { late: sources.zero, broken: 'data:image/png;base64,AAAA' };

for (const engine of ['chromium', 'webkit']) engineTest[engine](`${engine}: both runtimes hand an image's load its natural size, or its laid-out size where the browser gives 0`, async () => {
  const [wasm, js, size] = [['../wasm/views.js', ['imageEvents']], ['../../web-js/elements.js', ['IMAGE_ERROR', 'CORS_ERROR', 'Probes', 'srcOf', 'verdictKey', 'imageEvent']], ['../symbol-geometry.js', ['naturalSize', 'completeFailed']]]
    .map(([file, names]) => glueDeclarations(readFileSync(new URL(file, import.meta.url), 'utf8'), names));
  const browser = await suiteBrowser(engine);
  try {
    const tab = await browser.newPage();
    // `sources` are heard before they have a source, so each loads through its `load` event.
    await tab.setContent(`<div id="exact-root">${Object.keys(sources).map(id => `<img id="${id}" alt="">`).join('')}
        ${Object.entries(settled).map(([id, src]) => `<img id="${id}" alt="" src="${src}">`).join('')}</div>
      <style>#zero, #late { width: 50px; height: 60px; padding: 7px; } #ratio { width: 30px; }</style>
      <script>globalThis.said = { wasm: {}, js: {} };
        ${size}
        Promise.all(${JSON.stringify(Object.keys(settled))}.map(id => document.getElementById(id)).map(image => image.complete
          || new Promise(ok => { image.addEventListener('load', ok); image.addEventListener('error', ok); }))).then(() => {
          { const imageProbes = new Map(), inflight = new Set(), IMAGE_ERROR = 'image', CORS_ERROR = 'cors'; ${wasm}
            for (const image of document.images) imageEvents(image, (message, size) => { said.wasm[image.id] = message ?? size; }); }
          { ${js}
            for (const image of document.images) for (const kind of ['load', 'error']) imageEvent(image, kind, record => { said.js[image.id] = record; }, { n: 0 }); }
          for (const [id, src] of Object.entries(${JSON.stringify(sources)})) document.getElementById(id).src = src;
        });
      </script>`);
    await tab.waitForFunction(() => Object.keys(said.wasm).length === 5 && Object.keys(said.js).length === 5);
    const ratio = await tab.evaluate(() => { const image = document.getElementById('ratio'); return [image.naturalWidth, image.naturalHeight]; });
    const loaded = { raster: [4, 3], ratio, zero: [50, 60], late: [50, 60] };
    expect([engine, await tab.evaluate(() => said)]).toEqual([engine, { wasm: { ...loaded, broken: 'image' }, js: { ...loaded, broken: 'the image did not load' } }]);
  } finally { await browser.close(); }
}, 30000);
