import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { buildFlow } from '../web-js/module.mjs';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

async function inChrome(fn, files) {
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/') return new Response('<!doctype html><meta charset="utf-8"><div id="root"></div>', { headers: { 'content-type': 'text/html' } });
      if (path in files) return new Response(files[path], { headers: { 'content-type': path.endsWith('.wasm') ? 'application/wasm' : 'text/javascript' } });
      const file = resolve(ROOT, 'host/web', path.slice(1));
      return new Response(readFileSync(file), { headers: { 'content-type': 'text/javascript' } });
    },
  });
  const browser = await suiteBrowser();
  const page = await browser.newPage();
  try {
    await page.goto(server.url.href);
    return await page.evaluate(fn);
  } finally {
    await page.close();
    server.stop(true);
  }
}

// #436: where white space collapses, form feed, NEL, U+2028 and U+2029 paint their font glyph
// rather than collapsing to a space, and vertical tab paints its font glyph in every mode.
test('collapsed control characters and vertical tab measure as rendered glyphs rather than spaces', async () => {
  const wasm = readFileSync(await buildFlow());
  const got = await inChrome(async () => {
    const { createTextFlow, createFlowRequest } = await import('/textflow-glue.js');
    const request = await createFlowRequest(), root = document.getElementById('root'), out = [];
    const cases = [
      ['normal', 'aaaaaa\fbbbbbb'],
      ['pre-line', 'aaaaaa\fbbbbbb'],
      ['normal', 'aaaaaa\vbbbbbb'],
      ['pre-line', 'aaaaaa\vbbbbbb'],
      ['pre-wrap', 'aaaaaa\vbbbbbb'],
      ['pre', 'aaaaaa\vbbbbbb'],
      ['normal', 'aaaaaa\u0085bbbbbb'],
      ['pre-line', 'aaaaaa\u0085bbbbbb'],
      ['normal', 'aaaaaa\u2028bbbbbb'],
      ['normal', 'aaaaaa\u2029bbbbbb'],
    ];
    for (const [whiteSpace, text] of cases) {
      const style = `font:10px/18px monospace;white-space:${whiteSpace}`;
      root.innerHTML = `<div id="context" style="position:relative;width:160px"><div id="paragraph" style="${style}"></div><div id="ball" style="position:absolute;left:0;top:0;width:40px;height:200px"></div></div>`;
      const [context, paragraph, ball] = ['context', 'paragraph', 'ball'].map(id => document.getElementById(id));
      paragraph.textContent = text;
      const flow = createTextFlow({ views: new Map([[1, context], [2, paragraph], [3, ball]]), request, agentMode: true, advance() {}, log() {} });
      flow.afterBatch({ ops: [{ op: 'textflow', contexts: [{ id: 1, exclusions: [3], paragraphs: [{ id: 2, definite: false, refusal: null }] }] }], timers: false });
      await flow.settle();
      const measured = flow.facts(2)?.fragments ?? [];
      const fragments = [...paragraph.querySelectorAll('[data-flow-fragment]')].map((f, i) => ({
        measured: measured[i]?.width ?? 0,
        painted: f.getBoundingClientRect().width,
      }));
      out.push({ whiteSpace, text, fragments });
      flow.dispose();
    }
    return out;
  }, { '/textflow.wasm': wasm });

  for (const row of got) {
    expect(row.fragments.length, `${row.whiteSpace} ${JSON.stringify(row.text)}`).toBeGreaterThan(0);
    for (const f of row.fragments) {
      expect(
        Math.abs(f.measured - f.painted),
        `${row.whiteSpace} ${JSON.stringify(row.text)}: measured=${f.measured} painted=${f.painted}`,
      ).toBeLessThan(0.5);
    }
  }
}, 60_000);
