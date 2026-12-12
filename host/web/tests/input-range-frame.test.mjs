// @ref LLP 1114.007 D7 (#2787 item 3) — `rangeFrame` on single-line plain text `<input>`.
import { afterAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { browserMissing } from '../../../scripts/agent-playwright.mjs';
import { need } from '../../../scripts/coverage.mjs';

const ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));
const WEB = resolve(import.meta.dir, '..');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json' };
const engines = ['chromium', 'firefox', 'webkit'];
const missing = Object.fromEntries(await Promise.all(engines.map(async engine => [engine, await browserMissing(engine)])));
const browsers = new Map();
async function browser(engine) {
  if (!browsers.has(engine)) browsers.set(engine, suiteBrowser(engine));
  return browsers.get(engine);
}
afterAll(async () => { await Promise.all([...browsers.values()].map(async value => (await value).close())); }, 30000);

const PAGE_HTML = `<!doctype html><meta charset="utf-8"><style>
  input { width: 220px; height: 32px; font: 16px sans-serif; padding: 4px 8px; border: 1px solid #000; display: block; margin: 6px; box-sizing: border-box; }
  .wrap { position: relative; width: 232px; }
  .cover { position: absolute; inset: 0; background: rgba(0, 0, 0, 0.2); }
</style><div id="root">
  <input id="text" type="text" value="hello @alice world">
  <input id="search" type="search" value="hello @alice world">
  <input id="email" type="email" value="alice@example.com">
  <input id="url" type="url" value="https://example.com">
  <input id="tel" type="tel" value="555-1234">
  <input id="narrow" type="text" value="iiiiiiiiii">
  <input id="right" type="text" style="text-align:right" value="hello @alice">
  <input id="center" type="text" style="text-align:center" value="hello @alice">
  <input id="scrolled" type="text" style="width:110px" value="0123456789abcdefghijklmnopqrstuvwxyz">
  <input id="rtl" type="text" dir="rtl" value="שלום עולם">
  <input id="bidi" type="text" value="abc שלום def">
  <input id="scaled" type="text" style="transform:scale(1.5);transform-origin:0 0;margin:18px" value="hello @alice">
  <div class="wrap"><input id="occluded" type="text" value="hello @alice"><div class="cover"></div></div>
  <input id="empty" type="text" value="" placeholder="Search...">
  <input id="password" type="password" value="secret">
  <input id="number" type="number" value="12345">
  <input id="date" type="date" value="2026-12-08">
  <input id="color" type="color" value="#112233">
  <input id="checkbox" type="checkbox">
  <input id="radio" type="radio">
  <input id="range" type="range" value="50">
</div>
<script type="module">
  globalThis.exact = {};
  await import('./geometry-glue.js');
  const geometry = exact.geometry(document.getElementById('root'));
  window.measure = (id, start, end) => {
    const out = new Float64Array(4), bits = geometry.range(document.getElementById(id), start, end, out);
    return bits ? [...out] : null;
  };
  window.ready = true;
</script>`;

async function withGluePage(engine, drive) {
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
    const path = new URL(req.url).pathname;
    if (path.endsWith('.js')) return new Response(Bun.file(resolve(WEB, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
    if (path !== '/') return new Response(null, { status: 404 });
    return new Response(PAGE_HTML, { headers: { 'content-type': 'text/html' } });
  } });
  const context = await (await browser(engine)).newContext();
  try {
    const p = await context.newPage(), errors = [];
    p.on('pageerror', error => errors.push(error.message));
    await p.goto(server.url.href);
    await p.waitForFunction(() => window.ready);
    await drive(p);
    expect(errors).toEqual([]);
  } finally { await context.close(); server.stop(true); }
}

for (const engine of engines) {
  const check = need(engine === 'chromium' ? 'chrome' : engine, missing[engine]);
  check(`${engine}: rangeFrame on single-line input answers verified browser geometry or unavailable`, async () => {
    await withGluePage(engine, async p => {
      const facts = await p.evaluate(() => {
        const sc = document.getElementById('scrolled');
        sc.scrollLeft = 80;
        const box = id => { const r = document.getElementById(id).getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; };
        const el = document.getElementById('text');
        const t0 = measure('text', 0, 0), t6 = measure('text', 6, 6), tEnd = measure('text', el.value.length, el.value.length);
        const word = measure('text', 6, 12), truncated = measure('text', 6.9, 12.2);
        const refused = [
          measure('text', -1, 2), measure('text', 8, 6), measure('text', 0, el.value.length + 1), measure('text', NaN, 2),
          measure('empty', 0, 0),
          measure('password', 1, 1), measure('password', 1, 3),
          measure('number', 1, 1), measure('date', 0, 0), measure('color', 0, 0),
          measure('checkbox', 0, 0), measure('radio', 0, 0), measure('range', 0, 0),
        ];
        el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
        const composing = measure('text', 6, 6);
        el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
        el.style.display = 'none'; const displayNone = measure('text', 6, 6); el.style.display = '';
        el.style.visibility = 'hidden'; const visHidden = measure('text', 6, 6); el.style.visibility = '';
        // Reading leaves focus, selection and scroll untouched.
        const before = [document.activeElement?.id ?? '', scrollX, scrollY, sc.scrollLeft];
        const scrolledVis = measure('scrolled', 14, 14);
        const scrolledOff = measure('scrolled', 0, 0);
        const after = [document.activeElement?.id ?? '', scrollX, scrollY, sc.scrollLeft];
        return {
          textBox: box('text'), emailBox: box('email'), rightBox: box('right'), centerBox: box('center'),
          scrolledBox: box('scrolled'), scaledBox: box('scaled'),
          t0, t6, tEnd, word, truncated, refused, composing, displayNone, visHidden, before, after,
          search: measure('search', 6, 6),
          email: measure('email', 5, 5), emailRange: measure('email', 0, 5),
          url: measure('url', 8, 8), tel: measure('tel', 3, 3),
          narrow: [0, 1, 2, 5, 10].map(k => measure('narrow', k, k)),
          right0: measure('right', 0, 0), right6: measure('right', 6, 6),
          center0: measure('center', 0, 0), center6: measure('center', 6, 6),
          scrolledVis, scrolledOff,
          rtl0: measure('rtl', 0, 0), rtl5: measure('rtl', 5, 5),
          bidi4: measure('bidi', 4, 4), bidiRange: measure('bidi', 0, 6),
          scaled6: measure('scaled', 6, 6),
          occluded: measure('occluded', 6, 6),
        };
      });
      expect(facts.refused.every(v => v === null)).toBe(true);
      expect([facts.composing, facts.displayNone, facts.visHidden]).toEqual([null, null, null]);
      expect(facts.after).toEqual(facts.before);
      if (engine === 'webkit') {
        expect([facts.t0, facts.t6, facts.tEnd, facts.word, facts.search, facts.email, facts.url, facts.tel, facts.scrolledVis, facts.rtl0, facts.bidi4]).toEqual(Array(11).fill(null));
        return;
      }
      const inBox = (r, b) => r[0] >= b[0] && r[0] + r[2] <= b[0] + b[2] && r[1] >= b[1] && r[1] + r[3] <= b[1] + b[3];
      for (const caret of [facts.t0, facts.t6, facts.tEnd]) {
        expect(caret).not.toBeNull();
        expect(caret[2]).toBe(0);
        expect(caret[3]).toBeGreaterThan(10);
        expect(inBox(caret, facts.textBox)).toBe(true);
      }
      expect(facts.t6[0]).toBeGreaterThan(facts.t0[0] + 20);
      expect(facts.tEnd[0]).toBeGreaterThan(facts.t6[0] + 50);
      expect(facts.word[0]).toBeCloseTo(facts.t6[0], 1);
      expect(facts.word[2]).toBeGreaterThan(30);
      expect(facts.word[3]).toBeCloseTo(facts.t6[3], 1);
      expect(facts.truncated).toEqual(facts.word);
      // Plain text input types: search, email (falls back from createValueRange in Chromium), url, tel.
      for (const caret of [facts.search, facts.email, facts.url, facts.tel]) {
        expect(caret).not.toBeNull();
        expect(caret[2]).toBe(0);
        expect(caret[3]).toBeGreaterThan(10);
      }
      expect(facts.emailRange[2]).toBeGreaterThan(20);
      expect(inBox(facts.email, facts.emailBox)).toBe(true);
      // Narrow glyphs advance strictly monotonically.
      for (let i = 1; i < facts.narrow.length; i++) {
        expect(facts.narrow[i][0]).toBeGreaterThan(facts.narrow[i - 1][0]);
      }
      // Alignment: right-aligned offset 0 sits in the right half, centered offset 0 sits past left edge.
      expect(facts.right0[0]).toBeGreaterThan(facts.rightBox[0] + facts.rightBox[2] / 2);
      expect(facts.right6[0]).toBeGreaterThan(facts.right0[0]);
      expect(facts.center0[0]).toBeGreaterThan(facts.centerBox[0] + 30);
      expect(facts.center6[0]).toBeGreaterThan(facts.center0[0]);
      // Scrolled: visible offset sits inside the field; scrolled-out offset is untrimmed in Chromium, null in Firefox.
      expect(facts.scrolledVis).not.toBeNull();
      expect(inBox(facts.scrolledVis, facts.scrolledBox)).toBe(true);
      if (engine === 'chromium') {
        expect(facts.scrolledOff).not.toBeNull();
        expect(facts.scrolledOff[0]).toBeLessThan(facts.scrolledBox[0]);
      } else {
        expect(facts.scrolledOff).toBeNull();
        expect(facts.occluded).toBeNull();
        expect(facts.bidiRange).toBeNull();
      }
      // RTL, BiDi and CSS scale.
      expect(facts.rtl0[0]).toBeGreaterThan(facts.rtl5[0]);
      expect(facts.bidi4[2]).toBe(0);
      expect(facts.scaled6[3]).toBeGreaterThan(facts.t6[3] * 1.3);
    });
  }, 30000);
}

// End-to-end JS-target Contract app exercising #2787's repro (`input` beside `textarea` and refused `password`).
const APP_DIR = mkdtempSync(resolve(tmpdir(), 'exact-input-rangeframe-'));
afterAll(() => rmSync(APP_DIR, { recursive: true, force: true }));
writeFileSync(resolve(APP_DIR, 'app.json'), JSON.stringify({ name: 'RangeInput', app: { id: 'com.example.rangeinput', name: 'RangeInput' }, host: { web: {} } }));
writeFileSync(resolve(APP_DIR, 'app.contract'), `component App
  state text = "hello @alice world"
  state outInput = ""
  state outWord = ""
  state outPw = ""
  action edit(v: string)
    text = v
  action measure
    let c = rangeFrame("one", 6, 6)
    let w = rangeFrame("one", 6, 12)
    let p = rangeFrame("pw", 1, 1)
    outInput = c.unavailable ? "unavailable" : \`\${c.x},\${c.y},\${c.width},\${c.height}\`
    outWord = w.unavailable ? "unavailable" : \`\${w.x},\${w.y},\${w.width},\${w.height}\`
    outPw = p.unavailable ? "unavailable" : \`\${p.x},\${p.y}\`
  view
    column gap=8 padding=16
      input id="one" testId="one" value=text input=edit width=240 height=36 font-size=16
      input id="pw" testId="pw" type="password" value="secret" width=240 height=36 font-size=16
      button "Measure" testId="measure" press=measure
      text outInput testId="out-input"
      text outWord testId="out-word"
      text outPw testId="out-pw"
`);
const DIST = resolve(APP_DIR, 'dist');
const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'rangeinput', '--out', DIST], {
  cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: APP_DIR },
});
if (built.status !== 0) throw new Error(`web-js build failed:\n${built.stderr}`);

for (const engine of engines) {
  const check = need(engine === 'chromium' ? 'chrome' : engine, missing[engine]);
  check(`${engine}: web-js app answers rangeFrame for single-line input and refuses password`, async () => {
    const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(req) {
      let path = new URL(req.url).pathname;
      if (path === '/') path = '/index.html';
      const file = Bun.file(resolve(DIST, '.' + path));
      return new Response(file, { headers: { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream' } });
    } });
    const context = await (await browser(engine)).newContext();
    try {
      const p = await context.newPage(), errors = [];
      p.on('pageerror', error => errors.push(error.message));
      await p.goto(server.url.href);
      await p.locator('[data-testid="one"]').waitFor();
      // Wait for post-first-paint geometry-glue load.
      await p.waitForFunction(() => Boolean(globalThis.exact?.geometry));
      await p.locator('[data-testid="measure"]').click();
      await p.waitForFunction(() => document.querySelector('[data-testid="out-pw"]')?.textContent === 'unavailable');
      const [inOut, wordOut, pwOut, inBox] = await p.evaluate(() => [
        document.querySelector('[data-testid="out-input"]').textContent,
        document.querySelector('[data-testid="out-word"]').textContent,
        document.querySelector('[data-testid="out-pw"]').textContent,
        (() => { const r = document.querySelector('[data-testid="one"]').getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })(),
      ]);
      expect(pwOut).toBe('unavailable');
      if (engine === 'webkit') {
        expect(inOut).toBe('unavailable');
        expect(wordOut).toBe('unavailable');
      } else {
        const c = inOut.split(',').map(Number), w = wordOut.split(',').map(Number);
        expect(c[2]).toBe(0);
        expect(c[3]).toBeGreaterThan(10);
        expect(c[0]).toBeGreaterThan(inBox[0] + 20);
        expect(c[1]).toBeGreaterThanOrEqual(inBox[1]);
        expect(w[0]).toBeCloseTo(c[0], 1);
        expect(w[2]).toBeGreaterThan(30);
      }
      expect(errors).toEqual([]);
    } finally { await context.close(); server.stop(true); }
  }, 30000);
}
