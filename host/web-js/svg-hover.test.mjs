// LLP 1055.000 D17 (stage 6b): SVG shape hover, `<use>` retargeting, CSS cursor
// inheritance (including `<use>` over a shape or `svg` with or without its own
// cursor), pointer-events: none, and touch suppression on JS and `--wasm`.
import { afterAll, beforeAll, expect, test as bunTest } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createConnection } from 'node:net';
import { tmpdir } from 'node:os';
import { relative, resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { open } from '../../scripts/agent.mjs';
import { tapWords } from '../../scripts/agent-keys.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webRequestURL } from '../../scripts/origin.mjs';
import { withLook } from '../web/look.mjs';
import { buildTreeFile, sendStaticBody, serveStatic, webContentType } from '../web/serve.mjs';
import { analyze } from './page-style.mjs';
import { EXE, webCompiler } from './module.mjs';

const { unavailable } = chromium();
const jsTest = need('chrome', unavailable, { test: bunTest });
const wasmTest = unavailable ? jsTest : need('fixture', process.env.EXACT_WEB_DIST ? null : 'EXACT_WEB_DIST must name an all-capabilities wasm build', { test: bunTest });
const root = resolve(import.meta.dir, '../..');
const baseStyle = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1]
  .replace(/\/\*[\s\S]*?\*\//g, '').replace(/\s*\n\s*/g, '').replace(/\s*([{};,>])\s*/g, '$1').replace(/:\s+/g, ':').replace(/;}/g, '}');
const jsHtml = `<!doctype html><style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`;
const CASCADE_SSR_SOURCE = `component App
  state target = "#resp"
  state respId = "resp"
  state clicks = 0
  state tone = "off"
  action hit
    clicks = clicks + 1
  view
    main id="dashboard"
      svg id=respId width=40 height=40 viewBox="0 0 40 40" opacity=0.25
        @media (min-width: 600px)
          opacity=1
        path d="M0 0 H40 V40 H0 Z" fill="#16a34a" cursor="grab"
      svg id="chart" testId="chart" width=160 height=80 viewBox="0 0 160 80" opacity=0.25
        @media (min-width: 600px)
          opacity=1
        defs
          path id="slice" d="M0 0 H40 V40 H0 Z" fill="#2563eb" cursor="crosshair"
        symbol id="sym" viewBox="0 0 40 40"
          path d="M0 0 H40 V40 H0 Z" fill="none" pointer-events="all" opacity=0.25
        use testId="use-cross" href="#slice" x=10 y=10 cursor="pointer"
        use testId="use-dyn" href=target x=60 y=10 cursor="pointer"
        use testId="use-sym" href="#sym" x=110 y=10 width=40 height=40 press=hit
        foreignObject x=0 y=55 width=80 height=20
          text "Hi" id="label" testId="fo-label" color=(tone == "on" ? "#0000ff" : "#000000")
      text clicks.toString() testId="clicks"
`;
const PLAIN_SYMBOL_CLICK_SOURCE = `component App
  state clicks = 0
  action hit
    clicks = clicks + 1
  view
    main
      svg testId="plain-chart" width=80 height=80 viewBox="0 0 80 80"
        symbol id="sym" viewBox="0 0 40 40"
          path d="M0 0 H40 V40 H0 Z" fill="none" pointer-events="all"
        use testId="use-plain-sym" href="#sym" x=20 y=20 width=40 height=40 press=hit
      text clicks.toString() testId="plain-clicks"
`;
const CLASS_SYMBOL_CLICK_SOURCE = `style Slice
  fill = "#2563eb"

component App
  state clicks = 0
  action hit
    clicks = clicks + 1
  view
    main
      svg testId="class-chart" width=80 height=80 viewBox="0 0 80 80"
        symbol id="sym" viewBox="0 0 40 40"
          path d="M0 0 H40 V40 H0 Z" class=Slice
        use testId="use-class-sym" href="#sym" x=20 y=20 width=40 height=40 press=hit
      text clicks.toString() testId="class-clicks"
`;
const THEMED_SYMBOL_SOURCE = `routes nav
  home "/" render=build activate=idle

theme
  ink = "#111111"

component App
  view
    main color-scheme="light"
      svg testId="themed-chart" width=80 height=80 viewBox="0 0 80 80"
        symbol id="sym" viewBox="0 0 40 40"
          path d="M0 0 H40 V40 H0 Z" fill="ink" cursor="crosshair"
        path testId="outside-path" d="M40 0 H80 V40 H40 Z" fill="ink" cursor="crosshair"
        use testId="use-themed-sym" href="#sym" x=0 y=0 width=40 height=40
`;
const THEMED_SITE_OVERRIDE = 'path[d]:not(#edit):not(#delete){cursor:pointer}';
const PRE_ACTIVATE_CLICK_SOURCE = `routes nav
  home "/" render=build activate=idle
  wait "/wait" render=build activate=interaction
  order "/order" render=build activate=idle

component App
  state clicks = 0
  state hoverLog = ""
  state rowHits = 0
  state draft = ""
  state focused = false
  state hideBtn = false
  state hideLazyBtn = false
  state items = ["first", "second", "third"]
  action hit
    clicks = clicks + 1
  action note(tag: string, over: bool)
    hoverLog = hoverLog == "" ? \`\${tag}\${over ? "+" : "-"}\` : \`\${hoverLog} \${tag}\${over ? "+" : "-"}\`
  action hideOnHover(over: bool)
    hideBtn = over
    hoverLog = hoverLog == "" ? \`o\${over ? "+" : "-"}\` : \`\${hoverLog} o\${over ? "+" : "-"}\`
  action hideLazyOnHover(tag: string, over: bool)
    hideLazyBtn = over
    hoverLog = hoverLog == "" ? \`\${tag}\${over ? "+" : "-"}\` : \`\${hoverLog} \${tag}\${over ? "+" : "-"}\`
  action rowHit
    rowHits = rowHits + 1
  action edit(v: string)
    draft = v
  action onFocus
    focused = true
  view
    main
      if top(nav).name == "wait"
        svg testId="pre-chart" width=120 height=60 viewBox="0 0 120 60"
          g press=hit
            path testId="wait-slice" d="M0 0 H50 V50 H0 Z" fill="#2563eb"
        row press=rowHit testId="wait-row"
          box focus=onFocus testId="wait-focus-child" width=40 height=20
            text "Child"
        text clicks.toString() testId="pre-clicks"
        text rowHits.toString() testId="row-hits"
      else if top(nav).name == "order"
        column gap=8
          if !hideBtn
            button "Order Press" press=hit testId="order-btn"
          svg testId="order-chart" width=100 height=40 viewBox="0 0 100 40"
            path testId="order-slice" d="M0 0 H100 V40 H0 Z" fill="#2563eb" hover=hideOnHover
          column gap=4
            for item in items key=item
              row gap=8 testId=\`lazy-row-\${item}\`
                if !hideLazyBtn
                  button item press=rowHit testId=\`lazy-btn-\${item}\`
                svg width=40 height=20 viewBox="0 0 40 20"
                  path d="M0 0 H40 V20 H0 Z" fill="#16a34a" hover=hideLazyOnHover(item) testId=\`lazy-slice-\${item}\`
          text clicks.toString() testId="pre-clicks"
          text rowHits.toString() testId="row-hits"
          text hoverLog testId="pre-hover"
      else
        svg testId="pre-chart" width=120 height=60 viewBox="0 0 120 60" hover=note("s")
          g press=hit hover=note("g")
            path testId="hover-slice" d="M0 0 H50 V50 H0 Z" fill="#2563eb" hover=note("a")
            path testId="plain-slice" d="M60 0 H110 V50 H60 Z" fill="#16a34a"
        text clicks.toString() testId="pre-clicks"
        text hoverLog testId="pre-hover"
        row press=rowHit testId="field-row" gap=8
          input value=draft input=edit testId="row-input" aria-label="Draft"
          box disabled=true hover=note("d") testId="disabled-hover" width=40 height=20
            text "Off" testId="disabled-label"
          box tabindex=0 hover=note("k") testId="tab-hover" width=40 height=20
            text "Tab"
        button "Aria Off" aria-disabled=true press=rowHit testId="aria-off"
        text rowHits.toString() testId="row-hits"
`;
const AGENT_SYMBOL_SOURCE = `theme
  CanvasText = "#111111"

component App
  state hoverLog = ""
  action note(tag: string, over: bool)
    hoverLog = hoverLog == "" ? \`\${tag}\${over ? "+" : "-"}\` : \`\${hoverLog} \${tag}\${over ? "+" : "-"}\`
  view
    main color-scheme="light"
      svg testId="agent-chart" width=80 height=80 viewBox="0 0 80 80"
        symbol id="sym" viewBox="0 0 40 40"
          path testId="sym-path" d="M0 0 H40 V40 H0 Z" color="CanvasText" fill="currentColor"
        path testId="ord-path" d="M40 0 H80 V40 H40 Z" color="CanvasText" fill="currentColor"
        use testId="use-agent-sym" href="#sym" x=0 y=0 width=40 height=40
      svg testId="chart" width=100 height=100 viewBox="0 0 100 100" hover=note("s")
        g hover=note("g")
          path d="M10 10 L90 10 L90 90 Z" fill="#2563eb" hover=note("a")
          path d="M10 10 L10 90 L90 90 Z" fill="#16a34a" hover=note("b")
      svg testId="overflow-chart" width=100 height=100 overflow="visible" viewBox="0 0 100 100"
        rect x=80 y=10 width=60 height=80 fill="#2563eb" hover=note("ov")
      svg testId="clipped-chart" width=100 height=100 overflow="hidden" viewBox="0 0 100 100"
        rect x=80 y=10 width=60 height=80 fill="#16a34a" hover=note("cl")
`;
const SITE_OVERRIDE = '#exact-root #dashboard #chart #label{color:red}path[d]:not(#edit):not(#delete){pointer-events:none}path[d]:first-child,path:not(#s1#s2){pointer-events:none;opacity:0.5}svg[viewBox]:first-child,svg:not(#s1#s2){opacity:0.5}';
const renderCommand = () => {
  const targetDir = resolve(process.env.CARGO_TARGET_DIR ?? resolve(root, 'target'));
  for (const profile of ['debug', 'host-dev']) {
    const bin = resolve(targetDir, profile, `exact-render${EXE}`);
    if (existsSync(bin)) return [bin, []];
  }
  return ['cargo', ['run', '-q', '-p', 'exact-render', '--bin', 'exact-render', '--']];
};
async function shadowStyles(page, checks) {
  const cdp = await page.context().newCDPSession(page);
  await Promise.all([cdp.send('DOM.enable'), cdp.send('CSS.enable')]);
  const { root: doc } = await cdp.send('DOM.getDocument', { depth: -1, pierce: true });
  const find = (n, id) => {
    const i = n.attributes?.indexOf('data-testid') ?? -1;
    if (i >= 0 && n.attributes[i + 1] === id) return n.shadowRoots?.[0]?.children?.[0];
    for (const c of n.children ?? []) { const r = find(c, id); if (r) return r; }
  };
  const out = [];
  for (const [id, prop, first] of checks) {
    let leaf = find(doc, id);
    if (!first) while (leaf?.children?.length) leaf = leaf.children[0];
    const { computedStyle } = await cdp.send('CSS.getComputedStyleForNode', { nodeId: leaf.nodeId });
    out.push(computedStyle.find(p => p.name === prop)?.value);
  }
  await cdp.detach();
  return out;
}
const SOURCE = `component App
  state log = ""
  state picked = ""
  state pieceCursor = "wait"
  state grabCursor = "grab"
  action note(tag: string, over: bool)
    log = log == "" ? \`\${tag}\${over ? "+" : "-"}\` : \`\${log} \${tag}\${over ? "+" : "-"}\`
  action pick(s: string)
    picked = s
  view
    main padding=20
      svg width=360 height=100 viewBox="0 0 360 100" testId="svg" hover=note("s") cursor="crosshair"
        defs cursor="wait"
          path id="plain" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#6366f1" hover=note("plain")
          path id="lit" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#f97316" hover=note("lit") cursor="grab"
          path id="dyn" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#ec4899" hover=note("dyn") cursor=pieceCursor
          svg id="source" width=40 height=40 cursor="grab"
            path d="M0 0 L40 0 L40 40 L0 40 Z" fill="#0ea5e9" hover=note("src")
          svg id="source-dyn" width=40 height=40 cursor=grabCursor
            path d="M0 0 L40 0 L40 40 L0 40 Z" fill="#14b8a6" hover=note("srcd")
        g hover=note("g")
          path d="M10 10 L90 10 L90 90 Z" fill="#2563eb" hover=note("a")
          path d="M10 10 L10 90 L90 90 Z" fill="#16a34a" press=pick("b") hover=note("b") cursor="pointer"
        rect x=50 y=10 width=40 height=40 fill="#f59e0b" pointer-events="none" hover=note("cover") cursor="grab"
        use testId="use-plain" href="#plain" x=110 y=10 hover=note("u") cursor="pointer"
        use testId="use-lit" href="#lit" x=160 y=10 hover=note("l") cursor="pointer"
        use testId="use-dyn" href="#dyn" x=210 y=10 hover=note("d") cursor="pointer"
        use testId="use-svg" href="#source" x=260 y=10 hover=note("v") cursor="pointer"
        use testId="use-svg-dyn" href="#source-dyn" x=310 y=10 hover=note("w") cursor="pointer"
        rect x=110 y=60 width=40 height=30 fill="#0ea5e9" cursor=pieceCursor
      text log testId="log"
      text picked testId="picked"
`;

function usePlan(plan) {
  const instantiate = WebAssembly.instantiateStreaming;
  WebAssembly.instantiateStreaming = async (...args) => {
    const res = await instantiate(...args), w = res.instance.exports;
    if (!w.exact_boot) return res;
    let input;
    return { ...res, instance: { exports: { ...w, exact_in: n => (input = w.exact_in(n)),
      exact_boot(width, height, n, prefs) {
        const launch = new Uint8Array(w.memory.buffer, input, n).slice(), ptr = w.exact_in(plan.length + n);
        const mem = new Uint8Array(w.memory.buffer, ptr, plan.length + n);
        mem.set(plan); mem.set(launch, plan.length);
        return w.exact_boot_plan(plan.length, width, height, n, prefs);
      } } } };
  };
}

let dir, site, plan, browser;
const servers = {};
const listen = (handler, rootDir) => new Promise((ok, fail) => {
  const server = createServer(handler);
  server.on('error', fail);
  server.listen(0, '127.0.0.1', () => {
    const { port } = server.address();
    ok({ server, port, rootDir, url: `http://127.0.0.1:${port}/` });
  });
});
const rawStatus = (port, path) => new Promise((ok, fail) => {
  const sock = createConnection(port, '127.0.0.1', () => sock.end(`GET ${path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n`));
  let head = '';
  sock.setEncoding('utf8');
  sock.on('data', chunk => { head += chunk; });
  sock.on('end', () => ok(Number(head.split(' ')[1])));
  sock.on('error', fail);
});
const serveDir = baseDir => listen((req, res) => {
  const path = req.url?.startsWith('/') && !req.url.startsWith('//') ? webRequestURL(req.url)?.pathname : null;
  const roots = path?.startsWith('/web/') ? [resolve(root, 'host')] : [baseDir, import.meta.dir, resolve(root, 'host/web')];
  const hit = path && roots.map(base => buildTreeFile(base, path)).find(Boolean);
  if (!hit) { res.writeHead(404); res.end('Not found'); return; }
  sendStaticBody(req, res, readFileSync(hit.path), { 'content-type': webContentType(hit.route), 'cache-control': 'no-store' });
}, baseDir);
const serve = target => target === 'wasm'
  ? listen((req, res) => serveStatic(resolve(process.env.EXACT_WEB_DIST), req, res), realpathSync(resolve(process.env.EXACT_WEB_DIST)))
  : serveDir(site);

beforeAll(async () => {
  if (unavailable) return;
  const { cmd, env } = webCompiler();
  if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-svg-hover-')));
  site = resolve(dir, 'site');
  mkdirSync(site);
  writeFileSync(resolve(dir, 'outside.txt'), 'outside');
  writeFileSync(resolve(site, 'index.html'), jsHtml);
  writeFileSync(resolve(site, 'app.contract'), SOURCE);
  const r = spawnSync(cmd, ['js', resolve(site, 'app.contract'), '-o', site], { encoding: 'utf8', env });
  if (r.status !== 0) throw new Error(`compile failed:\n${r.stdout}\n${r.stderr}`);
  plan = [...readFileSync(resolve(site, 'app.plan'))];
  servers.js = await serve('js');
  if (process.env.EXACT_WEB_DIST) servers.wasm = await serve('wasm');
  browser = await suiteBrowser();
}, 60_000);

afterAll(async () => {
  await browser?.close();
  await Promise.all(Object.values(servers).map(s => new Promise(ok => s.server.close(ok))));
  if (dir) rmSync(dir, { recursive: true, force: true });
}, 60_000);

for (const [target, runTest] of [['js', jsTest], ['wasm', wasmTest]]) {
  runTest(`SVG shapes track hover, use retargeting, cursor, pointer-events:none and touch (${target})`, async () => {
    const { port, rootDir } = servers[target];
    const up = relative(rootDir, resolve(dir, 'outside.txt')).replaceAll('\\', '/');
    expect([await rawStatus(port, `/${up}`), await rawStatus(port, `/${up.replaceAll('..', '%2e%2e')}`)]).toEqual([404, 404]);
    if (target === 'js') expect(await rawStatus(port, '//evil.example/index.html')).toBe(404);
    const page = await browser.newPage({ viewport: { width: 420, height: 400 }, hasTouch: true });
    try {
      const errors = [];
      page.on('pageerror', err => errors.push(err.message));
      if (target === 'wasm') await page.addInitScript(usePlan, plan);
      await page.goto(servers[target].url);
      if (target === 'wasm') {
        await page.waitForFunction(() => Boolean(globalThis.exact?.ready));
        await page.evaluate(() => globalThis.exact.ready);
      }
      const svg = page.getByTestId('svg');
      await svg.waitFor({ state: 'visible' });
      const box = await svg.boundingBox(), at = (lx, ly) => [box.x + lx, box.y + ly];
      const read = id => page.getByTestId(id).textContent();
      const cursorAt = (lx, ly) => page.evaluate(([x, y]) => getComputedStyle(document.elementFromPoint(x, y)).cursor, at(lx, ly));
      const end = 's+ g+ a+ a- b+ b- g- u+ u- l+ l- d+ d- v+ v- w+ w- s-';
      for (const [lx, ly, log, cursor] of [
        [70, 30, 's+ g+ a+', 'crosshair'], [72, 32, 's+ g+ a+', 'crosshair'],
        [30, 70, 's+ g+ a+ a- b+', 'pointer'], [5, 5, 's+ g+ a+ a- b+ b- g-', 'crosshair'],
        [130, 30, 's+ g+ a+ a- b+ b- g- u+', 'pointer'], [180, 30, 's+ g+ a+ a- b+ b- g- u+ u- l+', 'pointer'],
        [230, 30, 's+ g+ a+ a- b+ b- g- u+ u- l+ l- d+', 'pointer'],
        [280, 30, 's+ g+ a+ a- b+ b- g- u+ u- l+ l- d+ d- v+', 'pointer'],
        [330, 30, 's+ g+ a+ a- b+ b- g- u+ u- l+ l- d+ d- v+ v- w+', 'pointer'],
        [130, 75, 's+ g+ a+ a- b+ b- g- u+ u- l+ l- d+ d- v+ v- w+ w-', 'wait'], [380, 200, end, 'auto'],
      ]) {
        await page.mouse.move(...at(lx, ly));
        expect([await read('log'), await cursorAt(lx, ly)]).toEqual([log, cursor]);
      }
      expect(await shadowStyles(page, [
        ['use-plain', 'cursor'], ['use-lit', 'cursor'], ['use-dyn', 'cursor'],
        ['use-svg', 'cursor'], ['use-svg-dyn', 'cursor'], ['use-plain', 'fill'],
      ])).toEqual(['pointer', 'grab', 'wait', 'grab', 'grab', 'rgb(99, 102, 241)']);
      await page.touchscreen.tap(...at(30, 70));
      expect([await read('picked'), await read('log'), errors]).toEqual(['b', end, []]);
      // Attaching `onHover` under a resting pointer must still deliver the first `pointerleave`
      // and deduplicate only after an observed edge.
      if (target === 'js') {
        await page.evaluate(() => {
          const el = document.createElement('div');
          el.id = 'resting-hover';
          el.style.cssText = 'position:fixed;left:0;top:0;width:80px;height:80px';
          document.body.append(el);
        });
        await page.mouse.move(40, 40);
        await page.evaluate(async () => {
          const { on, onHover } = await import('/events.js');
          const { scope } = await import('/rt.js');
          globalThis.__restingHeard = [];
          scope(() => on(document.getElementById('resting-hover'), 'hover', over => globalThis.__restingHeard.push(over), onHover));
        });
        await page.mouse.move(200, 200);
        await page.evaluate(() => {
          document.getElementById('resting-hover').dispatchEvent(new PointerEvent('pointerleave', { pointerType: 'mouse' }));
        });
        expect(await page.evaluate(() => globalThis.__restingHeard.slice())).toEqual([false]);
        await page.mouse.move(40, 40);
        await page.evaluate(() => {
          document.getElementById('resting-hover').dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
        });
        await page.mouse.move(200, 200);
        expect([await page.evaluate(() => globalThis.__restingHeard.slice()), errors]).toEqual([[false, true, false], []]);
      }
    } finally {
      await page.close();
    }
  }, 60_000);
}

jsTest('dynamic use keeps @media cascade, shadow specificity beats site rules, and Rust SSR keeps styles before activation', async () => {
  const { cmd, env } = webCompiler();
  const sub = resolve(dir, 'ssr');
  mkdirSync(resolve(sub, '.gen'), { recursive: true });
  writeFileSync(resolve(sub, 'app.contract'), CASCADE_SSR_SOURCE);
  const built = spawnSync(cmd, ['js', resolve(sub, 'app.contract'), '-o', sub], { encoding: 'utf8', env });
  if (built.status !== 0) throw new Error(`compile failed:\n${built.stdout}\n${built.stderr}`);
  const appCss = readFileSync(resolve(sub, 'app.css'), 'utf8');
  writeFileSync(resolve(sub, '.gen/nodes.json'), readFileSync(resolve(sub, 'nodes.json')));
  writeFileSync(resolve(sub, '.gen/page-style.json'), JSON.stringify(analyze(baseStyle + appCss).map(r => r.slice(0, 3))));
  writeFileSync(resolve(sub, 'shell.html'), `<!doctype html>\n<html lang="en">\n<meta charset="utf-8">\n<base href="/">\n<title>SSR</title>\n<meta name="viewport" content="width=device-width, initial-scale=1">\n<style>${baseStyle}${appCss}</style>\n<style>${SITE_OVERRIDE}</style>\n<div id="exact-root"></div>\n<script type="module" data-entry src="./app.js"></script>\n`);
  const [rcmd, rargs] = renderCommand();
  const rendered = spawnSync(rcmd, [...rargs, '--plan', resolve(sub, 'app.plan'), '--shell', resolve(sub, 'shell.html'), '/'], { cwd: root, encoding: 'utf8', env });
  if (rendered.status !== 0) throw new Error(`exact-render failed:\n${rendered.stdout}\n${rendered.stderr}`);
  const doc = JSON.parse(rendered.stdout.trim());
  if (doc.error) throw new Error(doc.error);
  expect(doc.page).toContain(SITE_OVERRIDE);
  writeFileSync(resolve(sub, 'ssr.html'), doc.page);
  writeFileSync(resolve(sub, 'live.html'), `<!doctype html><style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><style>${SITE_OVERRIDE}</style><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`);
  const ssrServer = await serveDir(sub);
  try {
    const check = async (path, javaScriptEnabled) => {
      const page = await browser.newPage({ viewport: { width: 420, height: 400 }, javaScriptEnabled });
      try {
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(`${ssrServer.url}${path}`);
        const chart = page.getByTestId('chart');
        await chart.waitFor({ state: 'visible' });
        const chartOpacity = () => page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="chart"]')).opacity);
        expect(await chartOpacity()).toBe('0.25');
        expect(await shadowStyles(page, [
          ['use-cross', 'cursor'], ['use-dyn', 'cursor'], ['use-dyn', 'opacity', true],
          ['use-sym', 'pointer-events'], ['use-sym', 'opacity'],
        ])).toEqual(['crosshair', 'grab', '0.25', 'all', '0.25']);
        if (javaScriptEnabled) {
          const box = await chart.boundingBox();
          await page.mouse.click(box.x + 130, box.y + 30);
          expect(await page.getByTestId('clicks').textContent()).toBe('1');
          const labelColor = await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="fo-label"]')).color);
          expect(labelColor).toBe('rgb(255, 0, 0)');
        }
        await page.setViewportSize({ width: 800, height: 400 });
        expect(await chartOpacity()).toBe('1');
        expect(await shadowStyles(page, [
          ['use-cross', 'cursor'], ['use-dyn', 'cursor'], ['use-dyn', 'opacity', true],
          ['use-sym', 'pointer-events'], ['use-sym', 'opacity'],
        ])).toEqual(['crosshair', 'grab', '1', 'all', '0.25']);
        expect(errors).toEqual([]);
      } finally {
        await page.close();
      }
    };
    await check('live.html', true);
    await check('ssr.html', false);
    const plain = resolve(dir, 'plain-sym');
    mkdirSync(plain, { recursive: true });
    writeFileSync(resolve(plain, 'app.contract'), PLAIN_SYMBOL_CLICK_SOURCE);
    const plainBuilt = spawnSync(cmd, ['js', resolve(plain, 'app.contract'), '-o', plain], { encoding: 'utf8', env });
    if (plainBuilt.status !== 0) throw new Error(`compile failed:\n${plainBuilt.stdout}\n${plainBuilt.stderr}`);
    writeFileSync(resolve(plain, 'index.html'), `<!doctype html><style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><style>path[d]:not(#edit):not(#delete){pointer-events:none}</style><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`);
    const plainServer = await serveDir(plain);
    const plainPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
    try {
      const errors = [];
      plainPage.on('pageerror', err => errors.push(err.message));
      await plainPage.goto(plainServer.url);
      const chart = plainPage.getByTestId('plain-chart');
      await chart.waitFor({ state: 'visible' });
      const box = await chart.boundingBox();
      await plainPage.mouse.click(box.x + 40, box.y + 40);
      expect([await plainPage.getByTestId('plain-clicks').textContent(), errors]).toEqual(['1', []]);
    } finally {
      await plainPage.close();
      await new Promise(ok => plainServer.server.close(ok));
    }
    const classSym = resolve(dir, 'class-sym');
    mkdirSync(classSym, { recursive: true });
    writeFileSync(resolve(classSym, 'app.contract'), CLASS_SYMBOL_CLICK_SOURCE);
    const classBuilt = spawnSync(cmd, ['js', resolve(classSym, 'app.contract'), '-o', classSym], { encoding: 'utf8', env });
    if (classBuilt.status !== 0) throw new Error(`compile failed:\n${classBuilt.stdout}\n${classBuilt.stderr}`);
    writeFileSync(resolve(classSym, 'index.html'), `<!doctype html><style>${baseStyle}</style><link rel="stylesheet" href="/app.css"><style>path:not([class]){pointer-events:none}</style><div id="exact-root"></div><script type="module">import app from "/app.js"; app();</script>`);
    const classServer = await serveDir(classSym);
    const classPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
    try {
      const errors = [];
      classPage.on('pageerror', err => errors.push(err.message));
      await classPage.goto(classServer.url);
      const chart = classPage.getByTestId('class-chart');
      await chart.waitFor({ state: 'visible' });
      const pathClass = await classPage.evaluate(() => document.querySelector('[data-testid="class-chart"] symbol path').getAttribute('class'));
      expect(pathClass).toMatch(/^c\d+$/);
      const box = await chart.boundingBox();
      await classPage.mouse.click(box.x + 40, box.y + 40);
      expect([await classPage.getByTestId('class-clicks').textContent(), errors]).toEqual(['1', []]);
    } finally {
      await classPage.close();
      await new Promise(ok => classServer.server.close(ok));
    }
    const themedSrc = resolve(dir, 'themed-sym-src'), themedDist = resolve(dir, 'themed-sym-dist');
    mkdirSync(themedSrc, { recursive: true });
    writeFileSync(resolve(themedSrc, 'app.json'), JSON.stringify({ name: 'Themed Symbol', app: { id: 'test.themed-symbol', name: 'Themed Symbol' }, host: { web: {} } }));
    writeFileSync(resolve(themedSrc, 'app.contract'), THEMED_SYMBOL_SOURCE);
    const buildEnv = { ...env, EXACT_APP_DIR: themedSrc };
    delete buildEnv.EXACT_UPDATE_TRUST;
    const themedBuilt = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), 'themed-symbol', '--out', themedDist, '--production', '--render', 'none'], { cwd: root, encoding: 'utf8', env: buildEnv });
    if (themedBuilt.status !== 0) throw new Error(`build failed:\n${themedBuilt.stdout}\n${themedBuilt.stderr}`);
    const overrideShell = readFileSync(resolve(themedDist, 'shell.html'), 'utf8').replace('<div id="exact-root">', `<style>${THEMED_SITE_OVERRIDE}</style>\n<div id="exact-root">`);
    expect(overrideShell).toContain(THEMED_SITE_OVERRIDE);
    writeFileSync(resolve(themedDist, 'live.html'), overrideShell);
    const themedRendered = spawnSync(rcmd, [...rargs, '--plan', resolve(themedDist, 'app.plan'), '--shell', resolve(themedDist, 'live.html'), '/'], { cwd: root, encoding: 'utf8', env });
    if (themedRendered.status !== 0) throw new Error(`exact-render failed:\n${themedRendered.stdout}\n${themedRendered.stderr}`);
    const themedDoc = JSON.parse(themedRendered.stdout.trim());
    if (themedDoc.error) throw new Error(themedDoc.error);
    expect(themedDoc.page).toContain(THEMED_SITE_OVERRIDE);
    writeFileSync(resolve(themedDist, 'index.html'), themedDoc.page);
    let serveLive = false;
    const themedServer = await listen((req, res) => {
      const path = req.url?.startsWith('/') && !req.url.startsWith('//') ? webRequestURL(req.url)?.pathname : null;
      const hit = path && buildTreeFile(themedDist, serveLive && path === '/' ? '/live.html' : path);
      if (!hit) { res.writeHead(404); res.end('Not found'); return; }
      sendStaticBody(req, res, readFileSync(hit.path), { 'content-type': webContentType(hit.route), 'cache-control': 'no-store' });
    }, themedDist);
    try {
      for (const [mode, javaScriptEnabled] of [['live', true], ['ssr', false], ['adopt', true]]) {
        serveLive = mode === 'live';
        const page = await browser.newPage({ viewport: { width: 420, height: 400 }, javaScriptEnabled });
        try {
          const errors = [];
          page.on('pageerror', err => errors.push(err.message));
          if (mode === 'adopt') {
            await page.addInitScript(() => {
              document.addEventListener('readystatechange', () => {
                if (document.readyState !== 'interactive') return;
                const chart = document.querySelector('[data-testid="themed-chart"]');
                globalThis.__origChart = chart;
                globalThis.__origTree = chart?.$exactTree;
              });
            });
          }
          await page.goto(themedServer.url);
          await page.getByTestId('themed-chart').waitFor({ state: 'visible' });
          if (javaScriptEnabled) {
            await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
            const state = await page.evaluate(() => {
              const chart = document.querySelector('[data-testid="themed-chart"]');
              return {
                tree: chart.$exactTree === true,
                hadOrig: globalThis.__origChart != null,
                origUnset: globalThis.__origTree === undefined,
                sameNode: chart === globalThis.__origChart,
                adopted: globalThis.exact.journal.some(line => line.endsWith('adopted the document')),
              };
            });
            expect(state.tree).toBe(true);
            if (mode === 'adopt') expect([state.hadOrig, state.origUnset, state.sameNode, state.adopted]).toEqual([true, true, true, true]);
          }
          expect(await shadowStyles(page, [['use-themed-sym', 'cursor'], ['use-themed-sym', 'fill']])).toEqual(['crosshair', 'rgb(17, 17, 17)']);
          const outsideCursor = await page.evaluate(() => getComputedStyle(document.querySelector('[data-testid="outside-path"]')).cursor);
          expect(outsideCursor).toBe('pointer');
          expect(errors).toEqual([]);
        } finally {
          await page.close();
        }
      }
    } finally {
      await new Promise(ok => themedServer.server.close(ok));
    }
  } finally {
    await new Promise(ok => ssrServer.server.close(ok));
  }
}, 120_000);

jsTest('pre-activation clicks on a hovered SVG shape replay to its press ancestor and agent layout reads symbol &.cN rules', async () => {
  const { cmd, env } = webCompiler();
  const [rcmd, rargs] = renderCommand();
  // `--app` on `exact-web-js js` supplies the owning manifest's targets for nested entries.
  const nestedApp = resolve(dir, 'nested-app'), nestedViews = resolve(nestedApp, 'views'), nestedOut = resolve(dir, 'nested-out');
  mkdirSync(nestedViews, { recursive: true });
  mkdirSync(nestedOut, { recursive: true });
  const nestedContract = resolve(nestedViews, 'detail.contract');
  writeFileSync(nestedContract, `component Detail\n  state hot = false\n  action enter(h: bool)\n    hot = h\n  view\n    svg width=20 height=20\n      rect width=10 height=10 hover=enter\n`);
  for (const host of ['macos', 'ios', 'android', 'web']) {
    writeFileSync(resolve(nestedApp, 'app.json'), JSON.stringify({ app: { id: 'test.nested-svg', name: 'Nested' }, host: { [host]: {} } }));
    const r = spawnSync(cmd, ['js', nestedContract, '-o', nestedOut, '--app', nestedApp], { encoding: 'utf8', env });
    expect([r.status, r.stderr]).toEqual([0, '']);
  }
  const preSrc = resolve(dir, 'pre-click-src'), preDist = resolve(dir, 'pre-click-dist');
  mkdirSync(preSrc, { recursive: true });
  writeFileSync(resolve(preSrc, 'app.json'), JSON.stringify({ name: 'Pre Click', app: { id: 'test.pre-click', name: 'Pre Click' }, host: { web: {} } }));
  writeFileSync(resolve(preSrc, 'app.contract'), PRE_ACTIVATE_CLICK_SOURCE);
  const preEnv = { ...env, EXACT_APP_DIR: preSrc };
  delete preEnv.EXACT_UPDATE_TRUST;
  const preBuilt = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), 'pre-click', '--out', preDist, '--production', '--render', 'none'], { cwd: root, encoding: 'utf8', env: preEnv });
  if (preBuilt.status !== 0) throw new Error(`build failed:\n${preBuilt.stdout}\n${preBuilt.stderr}`);
  const pages = new Map();
  for (const routePath of ['/', '/wait', '/order']) {
    const rendered = spawnSync(rcmd, [...rargs, '--plan', resolve(preDist, 'app.plan'), '--shell', resolve(preDist, 'shell.html'), routePath], { cwd: root, encoding: 'utf8', env });
    if (rendered.status !== 0) throw new Error(`exact-render ${routePath} failed:\n${rendered.stdout}\n${rendered.stderr}`);
    const doc = JSON.parse(rendered.stdout.trim());
    if (doc.error) throw new Error(doc.error);
    pages.set(routePath, doc.page);
  }
  expect(pages.get('/')).toContain('data-activate="idle"');
  expect(pages.get('/wait')).toContain('data-activate="interaction"');
  expect(pages.get('/order')).toContain('data-activate="idle"');
  const entryPath = '/' + JSON.parse(readFileSync(resolve(preDist, 'routes.json'), 'utf8')).files['app.js'];
  let entryGate = null, entryRequests = 0;
  const preServer = await listen(async (req, res) => {
    const path = req.url?.startsWith('/') && !req.url.startsWith('//') ? webRequestURL(req.url)?.pathname : null;
    if (path && pages.has(path)) {
      sendStaticBody(req, res, Buffer.from(pages.get(path)), { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
      return;
    }
    if (path === entryPath) {
      entryRequests++;
      if (entryGate) await entryGate.promise;
    }
    const hit = path && buildTreeFile(preDist, path);
    if (!hit) { res.writeHead(404); res.end('Not found'); return; }
    sendStaticBody(req, res, readFileSync(hit.path), { 'content-type': webContentType(hit.route), 'cache-control': 'no-store' });
  }, preDist);
  try {
    for (const [clickX, label] of [[25, 'hover-slice'], [85, 'plain-slice']]) {
      entryGate = Promise.withResolvers();
      const page = await browser.newPage({ viewport: { width: 420, height: 400 } });
      try {
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(preServer.url);
        const chart = page.getByTestId('pre-chart');
        await chart.waitFor({ state: 'visible' });
        const box = await chart.boundingBox();
        await page.mouse.click(box.x + clickX, box.y + 25);
        entryGate.resolve();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
        expect([label, await page.getByTestId('pre-clicks').textContent(), errors]).toEqual([label, '1', []]);
      } finally {
        entryGate.resolve();
        await page.close();
      }
    }
    // Disabled box on click path and Enter/Space on non-press children must not press the outer row.
    entryGate = Promise.withResolvers();
    const guardPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
    try {
      const errors = [];
      guardPage.on('pageerror', err => errors.push(err.message));
      await guardPage.goto(preServer.url);
      await guardPage.getByTestId('disabled-hover').waitFor({ state: 'visible' });
      for (const id of ['disabled-hover', 'disabled-label']) {
        const b = await guardPage.getByTestId(id).boundingBox();
        await guardPage.mouse.click(b.x + b.width / 2, b.y + b.height / 2);
      }
      const tabChild = guardPage.getByTestId('tab-hover');
      await tabChild.focus();
      await guardPage.keyboard.press('Enter');
      await guardPage.keyboard.press('Space');
      const input = guardPage.getByTestId('row-input');
      await input.focus();
      await guardPage.keyboard.press('Space');
      await guardPage.keyboard.press('Enter');
      entryGate.resolve();
      await guardPage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
      expect([await guardPage.getByTestId('row-hits').textContent(), errors]).toEqual(['0', []]);
    } finally {
      entryGate.resolve();
      await guardPage.close();
    }
    // Enter on the pressable row itself and click on an aria-disabled button still replay.
    for (const [act, label] of [
      [async p => { const r = p.getByTestId('field-row'); await r.focus(); await p.keyboard.press('Enter'); }, 'row-enter'],
      [async p => { const b = await p.getByTestId('aria-off').boundingBox(); await p.mouse.click(b.x + b.width / 2, b.y + b.height / 2); }, 'aria-disabled-click'],
    ]) {
      entryGate = Promise.withResolvers();
      const page = await browser.newPage({ viewport: { width: 420, height: 400 } });
      try {
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(preServer.url);
        await page.getByTestId('field-row').waitFor({ state: 'visible' });
        await act(page);
        entryGate.resolve();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
        expect([label, await page.getByTestId('row-hits').textContent(), errors]).toEqual([label, '1', []]);
      } finally {
        entryGate.resolve();
        await page.close();
      }
    }
    // A pointer resting on a slice before activation delivers its initial enter path once on adoption,
    // while a pre-activation touch tap does not.
    entryGate = Promise.withResolvers();
    const hoverPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
    try {
      const errors = [];
      hoverPage.on('pageerror', err => errors.push(err.message));
      await hoverPage.goto(preServer.url);
      const chart = hoverPage.getByTestId('pre-chart');
      await chart.waitFor({ state: 'visible' });
      const box = await chart.boundingBox();
      await hoverPage.mouse.move(box.x + 25, box.y + 25);
      entryGate.resolve();
      await hoverPage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
      const adopted = await hoverPage.evaluate(() => globalThis.exact.journal.some(l => l.endsWith('adopted the document')));
      expect([adopted, await hoverPage.getByTestId('pre-hover').textContent()]).toEqual([true, 's+ g+ a+']);
      await hoverPage.mouse.move(box.x + 27, box.y + 27);
      expect(await hoverPage.getByTestId('pre-hover').textContent()).toBe('s+ g+ a+');
      await hoverPage.mouse.move(box.x + 85, box.y + 25);
      expect(await hoverPage.getByTestId('pre-hover').textContent()).toBe('s+ g+ a+ a-');
      await hoverPage.mouse.move(box.x + 200, box.y + 200);
      expect(await hoverPage.getByTestId('pre-hover').textContent()).toBe('s+ g+ a+ a- g- s-');
      await hoverPage.mouse.move(box.x + 25, box.y + 25);
      expect([await hoverPage.getByTestId('pre-hover').textContent(), errors]).toEqual(['s+ g+ a+ a- g- s- s+ g+ a+', []]);
    } finally {
      entryGate.resolve();
      await hoverPage.close();
    }
    for (const [kind, setup, wantHover, wantClicks] of [
      ['touch', async (p, box) => { await p.touchscreen.tap(box.x + 25, box.y + 25); }, '', '1'],
      ['pen', async (p, box) => {
        await p.mouse.move(box.x + 25, box.y + 25);
        await p.evaluate(() => document.querySelector('[data-testid="hover-slice"]').dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'pen' })));
      }, 's+ g+ a+', '0'],
    ]) {
      entryGate = Promise.withResolvers();
      const page = await browser.newPage({ viewport: { width: 420, height: 400 }, hasTouch: true });
      try {
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(preServer.url);
        const chart = page.getByTestId('pre-chart');
        await chart.waitFor({ state: 'visible' });
        const box = await chart.boundingBox();
        await setup(page, box);
        entryGate.resolve();
        await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
        expect([kind, await page.getByTestId('pre-hover').textContent(), await page.getByTestId('pre-clicks').textContent(), errors])
          .toEqual([kind, wantHover, wantClicks, []]);
      } finally {
        entryGate.resolve();
        await page.close();
      }
    }
    // On a true `data-activate="interaction"` page, no entry request runs until a click wakes it.
    entryGate = null;
    for (const [label, clickTarget, counterId] of [
      ['wait-focus-child', p => p.getByTestId('wait-focus-child').click(), 'row-hits'],
      ['wait-slice', async p => { const b = await p.getByTestId('pre-chart').boundingBox(); await p.mouse.click(b.x + 25, b.y + 25); }, 'pre-clicks'],
    ]) {
      entryRequests = 0;
      const waitPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
      try {
        const errors = [];
        waitPage.on('pageerror', err => errors.push(err.message));
        await waitPage.addInitScript(() => {
          const idle = self.requestIdleCallback ?? self.setTimeout;
          self.requestIdleCallback = cb => idle.call(self, (...a) => { cb(...a); self.captureDecided = true; });
        });
        await waitPage.goto(`${preServer.url}wait`);
        await waitPage.getByTestId('pre-chart').waitFor({ state: 'visible' });
        await waitPage.waitForFunction(() => self.captureDecided === true, null, { timeout: 10_000 });
        expect([label, await waitPage.evaluate(() => [
          document.querySelector('script[type="application/vnd.exact.checkpoint"]').dataset.activate,
          globalThis.exact?.ready,
        ]), entryRequests]).toEqual([label, ['interaction', undefined], 0]);
        await clickTarget(waitPage);
        await waitPage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
        expect([label, entryRequests, await waitPage.getByTestId(counterId).textContent(), errors]).toEqual([label, 1, '1', []]);
      } finally {
        await waitPage.close();
      }
    }
    // Pre-activation input order: clicking a button then moving onto a slice whose hover hides
    // that button must replay the earlier click before reconciling hover, both eagerly and on lazy rows.
    entryGate = Promise.withResolvers();
    const orderPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
    try {
      const errors = [];
      orderPage.on('pageerror', err => errors.push(err.message));
      await orderPage.goto(`${preServer.url}order`);
      await orderPage.getByTestId('order-btn').waitFor({ state: 'visible' });
      const btnBox = await orderPage.getByTestId('order-btn').boundingBox();
      const sliceBox = await orderPage.getByTestId('order-slice').boundingBox();
      await orderPage.mouse.click(btnBox.x + btnBox.width / 2, btnBox.y + btnBox.height / 2);
      await orderPage.mouse.move(sliceBox.x + sliceBox.width / 2, sliceBox.y + sliceBox.height / 2);
      entryGate.resolve();
      await orderPage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
      const dropped = await orderPage.evaluate(() => globalThis.exact.journal.filter(l => l.includes('was dropped')));
      expect([
        await orderPage.getByTestId('pre-clicks').textContent(),
        await orderPage.getByTestId('order-btn').count(),
        await orderPage.getByTestId('pre-hover').textContent(),
        dropped,
        errors,
      ]).toEqual(['1', 0, 'o+', [], []]);
    } finally {
      entryGate.resolve();
      await orderPage.close();
    }
    for (const [label, sliceId, wantHover] of [
      ['same-lazy-row', 'lazy-slice-second', 'second+'],
      ['other-lazy-row', 'lazy-slice-third', 'third+'],
    ]) {
      entryGate = Promise.withResolvers();
      const lazyPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
      try {
        const errors = [];
        lazyPage.on('pageerror', err => errors.push(err.message));
        // Step performance.now past mount.js's 16 ms adoption budget so rows after the first wait lazily.
        await lazyPage.addInitScript(() => {
          let read = 0;
          const now = performance.now.bind(performance);
          performance.now = () => now() + ++read * 25;
          globalThis.__waited = 0;
          Object.defineProperty(Element.prototype, '$paintWaiting', {
            configurable: true,
            get: () => undefined,
            set(waits) {
              __waited += +waits;
              Object.defineProperty(this, '$paintWaiting', { configurable: true, writable: true, value: waits });
            },
          });
        });
        await lazyPage.goto(`${preServer.url}order`);
        await lazyPage.getByTestId('lazy-btn-second').waitFor({ state: 'visible' });
        const btnBox = await lazyPage.getByTestId('lazy-btn-second').boundingBox();
        const sliceBox = await lazyPage.getByTestId(sliceId).boundingBox();
        await lazyPage.mouse.click(btnBox.x + btnBox.width / 2, btnBox.y + btnBox.height / 2);
        await lazyPage.mouse.move(sliceBox.x + sliceBox.width / 2, sliceBox.y + sliceBox.height / 2);
        entryGate.resolve();
        await lazyPage.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
        const [waited, dropped] = await lazyPage.evaluate(() => [
          globalThis.__waited,
          globalThis.exact.journal.filter(l => l.includes('was dropped')),
        ]);
        expect([
          label,
          waited >= 2,
          await lazyPage.getByTestId('row-hits').textContent(),
          await lazyPage.getByTestId('lazy-btn-second').count(),
          await lazyPage.getByTestId('pre-hover').textContent(),
          dropped,
          errors,
        ]).toEqual([label, true, '1', 0, wantHover, [], []]);
      } finally {
        entryGate.resolve();
        await lazyPage.close();
      }
    }
  } finally {
    await new Promise(ok => preServer.server.close(ok));
  }

  // Dev build with a CanvasText theme override: modes.js clears the inline `color`
  // on the `<symbol>` path, leaving only `&.cN`, which agent `layout` must still read.
  const agentSrc = resolve(dir, 'agent-sym-src'), agentDist = resolve(dir, 'agent-sym-dist');
  mkdirSync(agentSrc, { recursive: true });
  writeFileSync(resolve(agentSrc, 'app.json'), JSON.stringify({ name: 'Agent Symbol', app: { id: 'test.agent-symbol', name: 'Agent Symbol' }, host: { web: {} } }));
  writeFileSync(resolve(agentSrc, 'app.contract'), AGENT_SYMBOL_SOURCE);
  const agentEnv = { ...env, EXACT_APP_DIR: agentSrc };
  delete agentEnv.EXACT_UPDATE_TRUST;
  const agentBuilt = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), 'agent-symbol', '--out', agentDist, '--dev', '--render', 'none'], { cwd: root, encoding: 'utf8', env: agentEnv });
  if (agentBuilt.status !== 0) throw new Error(`build failed:\n${agentBuilt.stdout}\n${agentBuilt.stderr}`);
  const agentServer = await listen((req, res) => {
    const path = req.url?.startsWith('/') && !req.url.startsWith('//') ? webRequestURL(req.url)?.pathname : null;
    const hit = path && buildTreeFile(agentDist, path === '/' ? '/index.html' : path);
    if (!hit) { res.writeHead(404); res.end('Not found'); return; }
    sendStaticBody(req, res, readFileSync(hit.path), { 'content-type': webContentType(hit.route), 'cache-control': 'no-store' });
  }, agentDist);
  const agentPage = await browser.newPage({ viewport: { width: 420, height: 400 } });
  try {
    const errors = [];
    agentPage.on('pageerror', err => errors.push(err.message));
    await agentPage.goto(`${agentServer.url}?agent`);
    await agentPage.waitForFunction(() => typeof globalThis.exact?.agentSettled === 'function', null, { timeout: 10_000 });
    const report = await agentPage.evaluate(async () => {
      const tree = await globalThis.exact.agentSettled({ op: 'tree' });
      const sym = tree.nodes.find(n => n.props?.testId === 'sym-path');
      const ord = tree.nodes.find(n => n.props?.testId === 'ord-path');
      const [symLayout, ordLayout] = await Promise.all([
        globalThis.exact.agentSettled({ op: 'layout', id: sym.id }),
        globalThis.exact.agentSettled({ op: 'layout', id: ord.id }),
      ]);
      return {
        symInlineCleared: document.querySelector('[data-testid="sym-path"]').style.getPropertyValue('color') === '',
        symColor: symLayout.node.style.text_color,
        ordColor: ordLayout.node.style.text_color,
      };
    });
    expect(report.symInlineCleared).toBe(true);
    expect(report.ordColor).toMatchObject({ value: 'rgb(17, 17, 17)', source: 'authored', token: { names: ['CanvasText'] } });
    expect(report.symColor).toMatchObject({ value: 'rgb(17, 17, 17)', source: 'authored', token: { names: ['CanvasText'] } });
    expect(await shadowStyles(agentPage, [['use-agent-sym', 'fill']])).toEqual(['rgb(17, 17, 17)']);
    expect(errors).toEqual([]);
  } finally {
    await agentPage.close();
  }
  const driver = await open({ host: 'web', url: agentServer.url, app: agentSrc });
  try {
    const rA = await driver.tap(...tapWords(['chart', 'hover', 'at', '70', '30']));
    expect(rA.error).toBeUndefined();
    expect((await driver.state()).slots.hoverLog).toBe('s+ g+ a+');
    const rB = await driver.tap(...tapWords(['chart', 'hover', 'at', '30', '70']));
    expect(rB.error).toBeUndefined();
    expect((await driver.state()).slots.hoverLog).toBe('s+ g+ a+ a- b+');
    // Public session entry point admits visible SVG overflow and refuses misses and clipped overflow.
    const rOv = await driver.tap(...tapWords(['overflow-chart', 'hover', 'at', '110', '50']));
    expect(rOv.error).toBeUndefined();
    expect((await driver.state()).slots.hoverLog).toBe('s+ g+ a+ a- b+ b- g- s- ov+');
    await expect(driver.tap(...tapWords(['overflow-chart', 'hover', 'at', '110', '95']))).rejects.toThrow();
    await expect(driver.tap(...tapWords(['clipped-chart', 'hover', 'at', '110', '50']))).rejects.toThrow();
    expect((await driver.state()).slots.hoverLog).toBe('s+ g+ a+ a- b+ b- g- s- ov+');
  } finally {
    await driver.close();
    await new Promise(ok => agentServer.server.close(ok));
  }
}, 120_000);
