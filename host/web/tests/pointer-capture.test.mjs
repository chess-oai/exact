// Mouse pointer capture across the window edge and over iframes on both web targets
// (LLP 1005 §3, expo/exact#2778 Behaviour 2):
//   1. A mouse drag keeps receiving `pointermove` and ends with `pointerup` (never `pointercancel`)
//      when dragged past a real window edge (cross-origin iframe boundary) or over an embedded iframe,
//      without firing a bogus `press` click on release outside.
//   2. Removing the pressed child mid-drag (Behaviour 4) transfers browser pointer capture to the
//      surviving mounted ancestor so the drag still continues across the window edge / over an iframe.
//   3. Native controls and clicks inside a pointer holder keep working across Chromium, Firefox, and
//      WebKit: button presses (including child-to-padding shifts), off-button drag release (no press),
//      WebKit range slider drags, Firefox text input drag selection, anchor links, and window `blur`
//      cancelling and releasing capture.
import { afterAll, beforeAll, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../../scripts/coverage.mjs';
import { webCompiler } from '../../web-js/module.mjs';

const root = resolve(import.meta.dir, '../../..');
const defaultWasmDist = resolve(root, 'host/web/dist');
const wasmDist = process.env.EXACT_WEB_DIST ?? (existsSync(resolve(defaultWasmDist, 'exact.json')) ? defaultWasmDist : null);
const engines = await engineTests(['chromium', 'firefox', 'webkit']);

const APP = `component App
  state padDowns = 0
  state padMoves = 0
  state padUps = 0
  state padCancels = 0
  state padPresses = 0
  state maxX = -9999
  state lastUpX = -9999

  state cardMoved = false
  state bDowns = 0
  state bMoves = 0
  state bUps = 0
  state bCancels = 0
  state bPresses = 0
  state bMaxX = -9999
  state bUpX = -9999

  state btnPresses = 0
  state btnDetail = -1
  state btnType = ""
  state sliderVal = 0
  state textVal = "hello world"
  state hostPresses = 0

  action padDown(e: PointerEvent)
    padDowns = padDowns + 1
  action padMove(e: PointerEvent)
    if e.buttons > 0
      padMoves = padMoves + 1
      if e.clientX > maxX
        maxX = e.clientX
  action padUp(e: PointerEvent)
    padUps = padUps + 1
    lastUpX = e.clientX
  action padCancel(e: PointerEvent)
    padCancels = padCancels + 1
  action padPress
    padPresses = padPresses + 1

  action bDown(e: PointerEvent)
    bDowns = bDowns + 1
  action bMove(e: PointerEvent)
    if e.buttons > 0
      bMoves = bMoves + 1
      if e.clientX > bMaxX
        bMaxX = e.clientX
      if !cardMoved
        cardMoved = true
  action bUp(e: PointerEvent)
    bUps = bUps + 1
    bUpX = e.clientX
  action bCancel(e: PointerEvent)
    bCancels = bCancels + 1
  action bPress
    bPresses = bPresses + 1

  action onBtn(e: MouseEvent)
    btnPresses = btnPresses + 1
    btnDetail = e.detail
    btnType = e.pointerType
  action onHostPress
    hostPresses = hostPresses + 1
  action onSlider(v: number)
    sliderVal = v
  action onText(v: string)
    textVal = v

  view
    column padding=8 gap=8
      box testId="pad" width=200 height=60 background-color="#dbeafe" press=padPress pointerdown=padDown pointermove=padMove pointerup=padUp pointercancel=padCancel
        text "Pad" testId="pad-label"
      text \`\${padDowns}:\${padMoves}:\${padUps}:\${padCancels}:\${padPresses}:\${round(maxX)}:\${round(lastUpX)}\` testId="pad-out"

      row testId="board" width=220 height=60 gap=8 background-color="#dcfce7" press=bPress pointerdown=bDown pointermove=bMove pointerup=bUp pointercancel=bCancel
        if !cardMoved
          box testId="card" width=90 height=44 background-color="#bbf7d0"
            text "Card"
        if cardMoved
          box testId="card-done" width=90 height=44 background-color="#fef08a"
            text "Done"
      text \`\${bDowns}:\${bMoves}:\${bUps}:\${bCancels}:\${bPresses}:\${round(bMaxX)}:\${round(bUpX)}\` testId="board-out"

      column testId="controls-host" width=240 gap=6 padding=8 background-color="#f3f4f6" press=onHostPress pointerdown=padDown pointermove=padMove pointerup=padUp pointercancel=padCancel
        button testId="btn" width=140 height=36 padding=8 press=onBtn
          text "Press" testId="btn-text"
        input type="range" testId="rng" min=0 max=100 value=sliderVal input=onSlider change=onSlider width=200
        input testId="inp" value=textVal change=onText width=200
        link href="#nav-ok" testId="lnk"
          text "Anchor"
      text \`\${btnPresses}:\${btnDetail}:\${btnType}:\${round(sliderVal)}:\${hostPresses}\` testId="ctrl-out"
`;

let dir, jsServer, wasmServer, outerServer;
beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  dir = mkdtempSync(resolve(root, 'target/pointer-capture-'));
  const name = 'Pointer capture';
  const id = wasmDist ? JSON.parse(readFileSync(resolve(wasmDist, 'exact.json'), 'utf8')).app.id : 'test.pointer-capture';
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name, app: { id, name }, host: { web: {} } }));
  writeFileSync(resolve(dir, 'app.contract'), APP);
  const jsDist = resolve(dir, 'dist');
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'pointer-capture', '--out', jsDist, '--render', 'none'], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect(status, stdout + stderr).toBe(0);
  const serve = dist => Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(path === '/__plan' ? resolve(jsDist, 'app.plan') : resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    },
  });
  jsServer = serve(jsDist);
  if (wasmDist) wasmServer = serve(wasmDist);
  // Cross-origin host (`localhost` embedding `127.0.0.1`) so the iframe's viewport is a real browser window edge.
  outerServer = Bun.serve({
    hostname: 'localhost',
    port: 0,
    fetch(req) {
      const target = new URL(req.url).searchParams.get('src');
      return new Response(
        `<!doctype html><style>body{margin:0}iframe{width:280px;height:420px;border:0;display:block}</style><iframe id="app" allow="web-share" src="${target}"></iframe><div id="outside" style="position:fixed;left:300px;top:0;width:240px;height:420px;background:#fee">Outside</div>`,
        { headers: { 'content-type': 'text/html' } },
      );
    },
  });
}, 120_000);

afterAll(() => {
  jsServer?.stop(true);
  wasmServer?.stop(true);
  outerServer?.stop(true);
  if (dir) rmSync(dir, { recursive: true, force: true });
});

async function bootAppIn(frame, runtime) {
  if (runtime === 'wasm') {
    await frame.waitForFunction(() => globalThis.exact?.reload && document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10_000 });
    await frame.evaluate(async () => {
      await exact.ready;
      await exact.reload(new Uint8Array(await (await fetch('/__plan')).arrayBuffer()), true);
    });
    await frame.waitForFunction(
      () => !!document.querySelector('[data-testid="pad"]')?.exactPointerDown,
      null,
      { timeout: 10_000 },
    );
  } else {
    await frame.waitForFunction(
      () => !!globalThis.exact?.ready && exact.inflight.n === 0 && !!document.querySelector('[data-testid="pad"]')?.$pointer,
      null,
      { timeout: 10_000 },
    );
  }
}

const centre = (target, testId) => target.evaluate(id => {
  const r = document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
  return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2)];
}, testId);

const frameTick = target => target.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok))));

for (const engine of ['chromium', 'firefox', 'webkit']) {
  for (const runtime of ['js', 'wasm']) {
    const check = runtime === 'wasm' && !wasmDist
      ? need('fixture', 'name a wasm web build with EXACT_WEB_DIST (bun host/web/build.mjs caltrain-web --wasm)')
      : engines[engine];

    check(`${engine} ${runtime}: mouse drag survives past window edge, over an iframe, and after child removal without bogus clicks`, async () => {
      const browser = await suiteBrowser(engine);
      const src = (runtime === 'wasm' ? wasmServer : jsServer).url.href;
      try {
        // Part A: cross-origin iframe gives a real window edge at x=280 in all 3 engines.
        const page = await browser.newPage({ viewport: { width: 560, height: 460 } });
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(`http://localhost:${outerServer.port}/?src=${encodeURIComponent(src)}`);
        const appFrame = page.frames().find(f => f.url().startsWith(src));
        await bootAppIn(appFrame, runtime);

        // 1. Drag #pad past the right window edge (x=280 -> x=420) and release outside.
        const [px, py] = await centre(appFrame, 'pad');
        await appFrame.evaluate(() => {
          window.__capId = null;
          document.querySelector('[data-testid="pad"]').addEventListener('pointerdown', e => { window.__capId = e.pointerId; }, true);
        });
        await page.mouse.move(px, py);
        await page.mouse.down();
        const capHeld = await appFrame.evaluate(() => {
          const id = window.__capId;
          const pad = document.querySelector('[data-testid="pad"]');
          const lbl = document.querySelector('[data-testid="pad-label"]');
          return Boolean(pad.hasPointerCapture(id) || lbl.hasPointerCapture(id));
        });
        expect(capHeld, `${engine}/${runtime} pointer capture acquired`).toBe(true);

        // A synthetic pointerout(relatedTarget: null) while capture is held must not cancel the drag.
        await appFrame.evaluate(() => {
          document.querySelector('[data-testid="pad"]').dispatchEvent(new PointerEvent('pointerout', {
            pointerId: window.__capId, pointerType: 'mouse', bubbles: true, relatedTarget: null,
          }));
        });
        await page.mouse.move(200, py, { steps: 2 });
        await frameTick(appFrame);
        await page.mouse.move(420, py, { steps: 3 });
        await frameTick(appFrame);
        await page.mouse.up();
        await frameTick(appFrame);

        const padOut = (await appFrame.locator('[data-testid="pad-out"]').textContent()).trim().split(':').map(Number);
        const [downs, moves, ups, cancels, presses, maxX, lastUpX] = padOut;
        expect([downs, ups, cancels, presses], `${engine}/${runtime} pad outside`).toEqual([1, 1, 0, 0]);
        expect(moves, `${engine}/${runtime} pad moves`).toBeGreaterThanOrEqual(2);
        expect(maxX, `${engine}/${runtime} maxX past window edge 280`).toBeGreaterThanOrEqual(380);
        expect(lastUpX, `${engine}/${runtime} upX past window edge 280`).toBeGreaterThanOrEqual(380);

        // 2. Behaviour 4 + Behaviour 2: remove pressed #card mid-drag, transfer capture to #board, drag past window edge.
        const [cx, cy] = await centre(appFrame, 'card');
        await appFrame.evaluate(() => {
          window.__bId = null;
          document.querySelector('[data-testid="board"]').addEventListener('pointerdown', e => { window.__bId = e.pointerId; }, true);
        });
        await page.mouse.move(cx, cy);
        await page.mouse.down();
        await page.mouse.move(cx + 25, cy, { steps: 2 });
        await frameTick(appFrame);
        const recaptured = await appFrame.evaluate(() => [
          !document.querySelector('[data-testid="card"]'),
          !!document.querySelector('[data-testid="card-done"]'),
          document.querySelector('[data-testid="board"]').hasPointerCapture(window.__bId),
        ]);
        expect(recaptured, `${engine}/${runtime} board recaptured after card removal`).toEqual([true, true, true]);
        await page.mouse.move(410, cy, { steps: 3 });
        await frameTick(appFrame);
        await page.mouse.up();
        await frameTick(appFrame);

        const boardOut = (await appFrame.locator('[data-testid="board-out"]').textContent()).trim().split(':').map(Number);
        const [bDowns, bMoves, bUps, bCancels, bPresses, bMaxX, bUpX] = boardOut;
        expect([bDowns, bUps, bCancels, bPresses], `${engine}/${runtime} board outside`).toEqual([1, 1, 0, 0]);
        expect(bMoves, `${engine}/${runtime} board moves`).toBeGreaterThanOrEqual(2);
        expect(bMaxX, `${engine}/${runtime} bMaxX past window edge 280`).toBeGreaterThanOrEqual(380);
        expect(bUpX, `${engine}/${runtime} bUpX past window edge 280`).toBeGreaterThanOrEqual(380);

        // 3. Dragging over an embedded <iframe> inside the page also continues to pointerup with no press.
        const direct = await browser.newPage({ viewport: { width: 420, height: 500 } });
        direct.on('pageerror', err => errors.push(err.message));
        await direct.goto(src);
        await bootAppIn(direct, runtime);
        const iframeRect = await direct.evaluate(() => new Promise(ok => {
          const f = document.createElement('iframe');
          f.id = 'inner-frame';
          f.style.cssText = 'position:fixed;left:220px;top:10px;width:180px;height:140px;border:1px solid #000';
          f.srcdoc = '<div style="height:140px;background:#eef">iframe</div>';
          f.onload = () => {
            const r = f.getBoundingClientRect();
            ok({ x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2) });
          };
          document.body.appendChild(f);
        }));
        const [dpx, dpy] = await centre(direct, 'pad');
        await direct.mouse.move(dpx, dpy);
        await direct.mouse.down();
        await direct.mouse.move(iframeRect.x, iframeRect.y, { steps: 4 });
        await frameTick(direct);
        await direct.mouse.up();
        await frameTick(direct);

        const iframeOut = (await direct.locator('[data-testid="pad-out"]').textContent()).trim().split(':').map(Number);
        expect([iframeOut[0], iframeOut[2], iframeOut[3], iframeOut[4]], `${engine}/${runtime} over iframe`).toEqual([1, 1, 0, 0]);
        expect(iframeOut[5], `${engine}/${runtime} maxX over iframe`).toBeGreaterThanOrEqual(iframeRect.x - 2);
        expect(iframeOut[6], `${engine}/${runtime} upX over iframe`).toBeGreaterThanOrEqual(iframeRect.x - 2);

        // 4. Window blur while holding a captured drag cancels and releases pointer capture.
        await direct.evaluate(() => {
          window.__blurId = null;
          document.querySelector('[data-testid="pad"]').addEventListener('pointerdown', e => { window.__blurId = e.pointerId; }, true);
        });
        await direct.mouse.move(dpx, dpy);
        await direct.mouse.down();
        await direct.mouse.move(dpx + 20, dpy);
        await frameTick(direct);
        await direct.evaluate(() => window.dispatchEvent(new Event('blur')));
        await frameTick(direct);
        const capAfterBlur = await direct.evaluate(() => {
          const id = window.__blurId;
          const pad = document.querySelector('[data-testid="pad"]');
          const lbl = document.querySelector('[data-testid="pad-label"]');
          return pad.hasPointerCapture(id) || lbl.hasPointerCapture(id);
        });
        expect(capAfterBlur, `${engine}/${runtime} blur releases capture`).toBe(false);
        await direct.mouse.up();
        await frameTick(direct);
        const afterBlur = (await direct.locator('[data-testid="pad-out"]').textContent()).trim().split(':').map(Number);
        expect([afterBlur[0], afterBlur[2], afterBlur[3], afterBlur[4]], `${engine}/${runtime} blur cancel`).toEqual([2, 1, 1, 0]);
        expect(errors, `${engine}/${runtime} errors`).toEqual([]);
      } finally {
        await browser.close();
      }
    }, 60_000);

    check(`${engine} ${runtime}: clicks, off-button drags, range sliders, text selection and links stay intact inside a pointer holder`, async () => {
      const browser = await suiteBrowser(engine);
      const src = (runtime === 'wasm' ? wasmServer : jsServer).url.href;
      try {
        const page = await browser.newPage({ viewport: { width: 420, height: 500 } });
        const errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.goto(src);
        await bootAppIn(page, runtime);

        // 1. Normal button press inside pointer holder.
        const btnBox = await page.getByTestId('btn').boundingBox();
        const txtBox = await page.getByTestId('btn-text').boundingBox();
        await page.mouse.move(txtBox.x + txtBox.width / 2, txtBox.y + txtBox.height / 2);
        await page.mouse.down();
        await page.mouse.up();
        await frameTick(page);
        expect((await page.getByTestId('ctrl-out').textContent()).trim(), `${engine}/${runtime} normal press`).toBe('1:1:mouse:0:0');

        // 2. Press button text, move 2px onto button padding (still inside button), release -> still presses button.
        await page.mouse.move(txtBox.x + txtBox.width / 2, txtBox.y + txtBox.height / 2);
        await page.mouse.down();
        await page.mouse.move(btnBox.x + btnBox.width - 3, btnBox.y + btnBox.height / 2);
        await page.mouse.up();
        await frameTick(page);
        expect((await page.getByTestId('ctrl-out').textContent()).trim(), `${engine}/${runtime} child-to-padding press`).toBe('2:1:mouse:0:0');

        // 3. Press button, drag outside button and controls-host to empty viewport, release -> NO press!
        await page.mouse.move(btnBox.x + btnBox.width / 2, btnBox.y + btnBox.height / 2);
        await page.mouse.down();
        await page.mouse.move(380, 440, { steps: 3 });
        await page.mouse.up();
        await frameTick(page);
        expect((await page.getByTestId('ctrl-out').textContent()).trim(), `${engine}/${runtime} off-button release`).toBe('2:1:mouse:0:0');

        // 4. Native range slider drag inside pointer holder (guards WebKit UA shadow thumb!).
        const rngBox = await page.getByTestId('rng').boundingBox();
        await page.mouse.move(rngBox.x + 6, rngBox.y + rngBox.height / 2);
        await page.mouse.down();
        await page.mouse.move(rngBox.x + rngBox.width - 10, rngBox.y + rngBox.height / 2, { steps: 5 });
        await page.mouse.up();
        await frameTick(page);
        const sliderVal = Number((await page.getByTestId('ctrl-out').textContent()).trim().split(':')[3]);
        expect(sliderVal, `${engine}/${runtime} slider dragged`).toBeGreaterThanOrEqual(80);

        // 5. Text selection drag inside input inside pointer holder (guards Firefox!).
        const inpBox = await page.getByTestId('inp').boundingBox();
        await page.mouse.move(inpBox.x + 6, inpBox.y + inpBox.height / 2);
        await page.mouse.down();
        await page.mouse.move(inpBox.x + 70, inpBox.y + inpBox.height / 2, { steps: 4 });
        await page.mouse.up();
        const sel = await page.evaluate(() => {
          const i = document.querySelector('[data-testid="inp"]');
          return [i.selectionStart, i.selectionEnd];
        });
        expect(sel[1] - sel[0], `${engine}/${runtime} input text selected`).toBeGreaterThan(2);

        // 6. Anchor link click inside pointer holder still navigates.
        await page.getByTestId('lnk').click();
        expect(await page.evaluate(() => location.hash), `${engine}/${runtime} link click`).toBe('#nav-ok');
        expect(errors, `${engine}/${runtime} errors`).toEqual([]);
      } finally {
        await browser.close();
      }
    }, 60_000);
  }
}
