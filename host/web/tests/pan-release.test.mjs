import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
// `panrelease` in a real browser (LLP 1057 §10.6 phase 2): the input glue's
// pan, driven by CDP mouse and touch events. A pan that began ends with one
// release carrying the tracker's velocity over the contact's samples (each at
// its event's own timestamp); a pan that never left the slop releases nothing;
// a cancelled contact releases at rest, and the journal says why. The tracker itself is the engine's
// (host/web/src/pan_velocity.rs); here a stand-in records what the glue feeds it.
import { test, expect } from 'bun:test';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { readyPage } from './page.mjs';
import { fileURLToPath } from 'node:url';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const { unavailable } = chromium();
const check = need('chrome', unavailable);

const page = `<!doctype html>
<div id="exact-root" style="padding:20px">
  <div id="card" style="width:300px;height:300px;background:#f06;touch-action:none"></div>
  <div id="plain" style="width:300px;height:100px;background:#06f;touch-action:none"></div>
  <div id="nested" style="width:300px;height:100px;touch-action:none"><button id="child">Drag or tap</button></div>
</div>
<script type="module">
  import { createInputHandlers } from './input-glue.js';
  const root = document.getElementById('exact-root');
  const views = new Map([[1, document.getElementById('card')], [2, document.getElementById('plain')], [3, document.getElementById('nested')]]);
  window.log = [];
  const samples = [];
  // A least-squares stand-in with the engine's contract: samples since the
  // first, velocity in px/s over the event timestamps.
  const velocity = {
    sample(id, x, y, t, first) { if (first) samples.length = 0; samples.push([t, x, y]); window.log.push(['sample', id, first]); },
    velocity(id, t) {
      const s = samples.splice(0); if (s.length < 2) return [0, 0];
      const [t0, x0, y0] = s[0], [t1, x1, y1] = s[s.length - 1], dt = (t1 - t0) / 1000;
      return dt > 0 ? [(x1 - x0) / dt, (y1 - y0) / dt] : [0, 0];
    },
  };
  const handlers = createInputHandlers({ root, views, retiredViews: new Set(), ready: () => true, inertAncestor: () => false,
    dispatch: (id, payload) => window.log.push(['pan', id, payload]),
    release: (id, payload) => { ends.push('release'); window.log.push(['panrelease', id, payload]); }, velocity, log: (line) => window.log.push(['journal', line]) });
  const card = views.get(1);
  card.exactHandlers = ['pan', 'panrelease', 'pointercancel', 'pointerup'];
  window.ends = [];
  card.exactPointerDown = handlers.pointer(card, (type, f) => card.addEventListener(type, f),
    k => ends.push(k === 65 ? 'cancel' : 'up'));
  for (const type of ['lostpointercapture', 'pointerout', 'pointerleave', 'click'])
    card.addEventListener(type, e => ends.push(type));
  card.addEventListener('pointerdown', e => { window.heldId = e.pointerId; ends.length = 0; });
  // Each press and release's own timestamp, as the page sees it
  window.stamps = [];
  for (const type of ['pointerdown', 'pointerup']) views.get(1).addEventListener(type, e => window.stamps.push(e.timeStamp));
  views.get(2).exactHandlers = ['pan'];
  views.get(3).exactHandlers = ['pan'];
  document.getElementById('child').addEventListener('click', () => window.log.push(['press', 3]));
  views.get(1).addEventListener('pointerdown', e => {
    if (window.defer) ((globalThis.exact ??= {}).contacts ??= new Map()).set(e.pointerId, 'pending');
  });
  for (const [id, el] of views) { const on = (type, handle) => el.addEventListener(type, handle); el.addEventListener('pointerdown', handlers.pan(el, id, on)); }
  window.ready = true;
</script>`;

check('a pan that began releases once with its velocity; a tap none; a cancel at rest', async () => {
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(page); return; }
    if (!['/input-glue.js', '/shortcut-keys.js', '/navigation.js', '/dom-intrinsics.js', '/drag-accept.js', '/drag-in.js', '/page-drag.js', '/prompt-glue.js', '/alert-message.js'].includes(req.url)) {
      res.writeHead(404); res.end(); return;
    }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(readFileSync(resolve(WEB, '.' + req.url)));
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const suite = await cdpBrowser({ args: ['--window-size=600,900'] }), { cdp } = suite;
  try {
    const { sessionId } = await suite.page();
    const call = (method, params) => cdp.send(method, params, sessionId);
    const evaluate = async (expression) => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
      return reply.result.value;
    };
    await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
    const frame = () => evaluate('new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)))');
    // Input at given milliseconds after the epoch below, so the velocity reads the same however fast this machine runs
    const epoch = Date.now();
    const at = ms => ms == null ? {} : { timestamp: (epoch + ms) / 1000 };
    const mouse = (type, x, y, ms) => call('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, ...at(ms) });
    const take = () => evaluate('window.log.splice(0)');
    const kinds = (log) => log.map(([kind]) => kind);

    // A rightward flick: 200 px in six moves 16 ms apart.
    await mouse('mousePressed', 100, 150, 0);
    for (let i = 1; i <= 6; i++) await mouse('mouseMoved', 100 + i * 33, 150, i * 16);
    await mouse('mouseReleased', 300, 150, 7 * 16);
    await frame();
    let log = await take();
    expect(log[0]).toEqual(['sample', 1, true]);
    const pans = log.filter(([kind]) => kind === 'pan');
    expect(pans.length).toBeGreaterThan(0);
    expect(pans.reduce((sum, [, , p]) => sum + Number(p.split(',')[0]), 0)).toBe(200);
    const releases = log.filter(([kind]) => kind === 'panrelease');
    expect(releases.length).toBe(1);
    expect(kinds(log).lastIndexOf('pan')).toBeLessThan(kinds(log).indexOf('panrelease')); // the last delta, then the release
    const [vx, vy] = releases[0][2].split(',').map(Number);
    const [down, up] = await evaluate('window.stamps');
    expect(vx).toBeCloseTo(200 / ((up - down) / 1000), 6); // over the events' own timestamps, not when they were handled
    expect(Math.abs(vy)).toBeLessThan(1);

    // A tap that never leaves the slop: no pan, no release.
    await mouse('mousePressed', 100, 150); await mouse('mouseMoved', 102, 151); await mouse('mouseReleased', 102, 151);
    await frame();
    log = await take();
    expect(kinds(log).filter(k => k !== 'sample')).toEqual([]);

    // A node without a panrelease handler pans and releases nothing.
    await mouse('mousePressed', 100, 390, 200); await mouse('mouseMoved', 180, 390, 216); await mouse('mouseReleased', 180, 390, 232);
    await frame();
    log = await take();
    expect(kinds(log)).toContain('pan');
    expect(kinds(log)).not.toContain('panrelease');

    // A nested button keeps a tap; a pan takes a drag and its release outside the node.
    const [x, y] = await evaluate(`(() => { const r = document.getElementById('child').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await mouse('mousePressed', x, y); await mouse('mouseReleased', x + 2, y);
    expect(kinds(await take()).filter(k => k !== 'sample')).toEqual(['press']);
    await mouse('mousePressed', x, y); await mouse('mouseMoved', 500, y); await frame();
    await mouse('mouseReleased', 500, y); await frame();
    log = await take();
    expect(log.filter(([kind]) => kind === 'pan').reduce((sum, [, , p]) => sum + Number(p.split(',')[0]), 0)).toBe(500 - x);
    expect(kinds(log)).not.toContain('press');
    await call('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'none', buttons: 0 }); await frame();
    expect(await take()).toEqual([]);

    // While an inner swipe decides, capture is deferred. The document hears an outside release and cancels the pan.
    await evaluate('window.defer = true');
    await mouse('mousePressed', 100, 150); await mouse('mouseMoved', 500, 800); await frame();
    await mouse('mouseReleased', 500, 800);
    await evaluate('window.defer = false; exact.contacts.clear()');
    expect(kinds(await take()).filter(k => k !== 'sample')).toEqual([]);
    await mouse('mousePressed', 100, 150); await mouse('mouseReleased', 108, 150); await frame();
    log = await take();
    expect(log.filter(([kind]) => kind === 'pan')).toEqual([['pan', 1, '8,0']]);
    expect(log.filter(([kind]) => kind === 'panrelease')).toHaveLength(1);

    // A touch contact the platform cancels after the pan began releases at rest.
    await mouse('mousePressed', 100, 150); await mouse('mouseMoved', 160, 150); await frame();
    await evaluate('document.getElementById("card").releasePointerCapture(heldId)');
    await mouse('mouseMoved', 165, 150); await mouse('mouseReleased', 165, 150);
    expect(await evaluate('ends.filter(e => ["cancel","up","release","click"].includes(e))')).toEqual(['cancel','release']);
    await take();
    await mouse('mousePressed', 100, 150); await mouse('mouseMoved', 160, 150); await frame();
    await evaluate('document.getElementById("exact-root").setPointerCapture(heldId)');
    await mouse('mouseMoved', 165, 150); await mouse('mouseReleased', 165, 150);
    expect(await evaluate('ends.filter(e => ["cancel","up","release","click"].includes(e))')).toEqual(['cancel','release']);
    await take();

    await call('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 2 });
    await call('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 100, y: 150 }] });
    for (let i = 1; i <= 4; i++) await call('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 100 + i * 20, y: 150 }] });
    await frame();
    await call('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
    await frame();
    log = await take();
    expect(kinds(log)).toContain('pan');
    expect(log.filter(([kind]) => kind === 'panrelease')).toEqual([['panrelease', 1, '0,0']]);
    expect(await evaluate('ends.filter(e => e !== "lostpointercapture")')).toEqual(['cancel','release','pointerout','pointerleave']);
    expect(await evaluate('document.getElementById("card").hasPointerCapture(heldId)')).toBe(false);
    // The journal names the browser takeover and the touch-action that prevents it.
    expect(log.filter(([kind]) => kind === 'journal').map(([, line]) => line)).toEqual([expect.stringMatching(/^pan cancelled: the browser took the touch contact .*touch-action="none"/)]);
  } finally {
    await suite.close();
    server.close();
  }
}, 60000);
