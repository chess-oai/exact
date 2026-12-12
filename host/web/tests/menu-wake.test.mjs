import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdpBrowser, chromium } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { hostFixtureFile, hostFixtureModule } from './glue-fixture.mjs';
import { withLook } from '../look.mjs';
import { readyPage } from './page.mjs';

const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)));
const ROOT = resolve(WEB, '../..');
const check = need('chrome', chromium().unavailable);

const KEY_CODES = { ArrowDown: 40, ArrowUp: 38, Escape: 27, Enter: 13 };

async function sendKey(cdp, sessionId, key) {
  const code = KEY_CODES[key];
  for (const type of ['keyDown', 'keyUp']) {
    await cdp.send('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode: code, ...(type === 'keyDown' && key === 'Enter' ? { text: '\r' } : {}) }, sessionId);
  }
}

async function evalIn(cdp, sessionId, expression) {
  const reply = await cdp.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }, sessionId);
  if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
  return reply.result.value;
}

const SLEEPING_MENU_APP = `routes nav
  home "/" render=build activate=interaction

component App
  state blockKeys: bool = false
  state logKeys: number = 0
  action onBlockKey(k: string)
    logKeys = logKeys + 1
    if k == "ArrowDown" || k == "ArrowUp"
      preventDefault()
  action onObserveKey(k: string)
    logKeys = logKeys + 1
  view
    main padding=12 gap=12
      text \`keys:\${logKeys}\` testId="keys-count"
      button popovertarget="m1" testId="btn-plain"
        text "Plain menu"
      column id="m1" popover="auto" role="menu"
        button testId="m1-a"
          text "Alpha"
        button testId="m1-b"
          text "Beta"
      button commandfor="m2" command="show-popover" key=onObserveKey testId="btn-observe"
        text "Observed menu"
      column id="m2" popover="auto" role="menu"
        button testId="m2-a"
          text "First"
        button testId="m2-b"
          text "Last"
      button popovertarget="m3" key=onBlockKey testId="btn-blocked"
        text "Blocked menu"
      column id="m3" popover="auto" role="menu"
        button testId="m3-a"
          text "Never"
      button testId="btn-inert-wake"
        text "Ordinary"
      button popovertarget="m1" popovertargetaction="hide" testId="btn-hide"
        text "Hide only"
`;

check('JS activate=interaction page wakes on ArrowDown/ArrowUp on a menu button, respects preventDefault, and bridges delayed input-glue.js', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-menu-wake-js-'));
  const dist = resolve(dir, 'dist');
  let server, browser, holdInputGlue = null, releaseInputGlue = null;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'MenuWake', app: { id: 'com.example.menuwake', name: 'MenuWake' }, host: { web: {} },
    }));
    writeFileSync(resolve(dir, 'app.contract'), SLEEPING_MENU_APP);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'menuwake', '--out', dist], {
      cwd: ROOT, encoding: 'utf8', env: { ...process.env, EXACT_APP_DIR: dir },
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = createServer(async (req, res) => {
      const path = new URL(req.url, 'http://127.0.0.1').pathname;
      if (/\/input-glue(?:-[^/]+)?\.js$/.test(path) && holdInputGlue) await holdInputGlue;
      const rel = path === '/' ? 'index.html' : path.slice(1);
      try {
        const body = readFileSync(resolve(dist, rel));
        const type = rel.endsWith('.html') ? 'text/html; charset=utf-8'
          : rel.endsWith('.js') ? 'text/javascript; charset=utf-8'
            : rel.endsWith('.css') ? 'text/css; charset=utf-8'
              : 'application/octet-stream';
        res.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' });
        res.end(body);
      } catch {
        res.writeHead(404);
        res.end();
      }
    });
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const url = `http://127.0.0.1:${server.address().port}/`;
    browser = await cdpBrowser({ args: ['--window-size=600,500'] });
    const { cdp } = browser;

    const openSleeping = async () => {
      const { sessionId } = await browser.page();
      await cdp.send('Page.enable', {}, sessionId);
      await cdp.send('Runtime.enable', {}, sessionId);
      await cdp.send('Page.navigate', { url }, sessionId);
      await evalIn(cdp, sessionId, `new Promise(ok => {
        const wait = () => document.querySelector('[data-testid="btn-plain"]') ? requestAnimationFrame(() => requestAnimationFrame(ok)) : setTimeout(wait, 10);
        wait();
      })`);
      expect(await evalIn(cdp, sessionId, '!!self.exact?.ready')).toBe(false);
      return sessionId;
    };

    // 1. Non-menu buttons (ordinary button and popovertargetaction="hide") keep the page asleep.
    {
      const sid = await openSleeping();
      for (const id of ['btn-inert-wake', 'btn-hide']) {
        await evalIn(cdp, sid, `document.querySelector('[data-testid="${id}"]').focus()`);
        await sendKey(cdp, sid, 'ArrowDown');
      }
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 60))');
      expect(await evalIn(cdp, sid, '!!self.exact?.ready')).toBe(false);
    }

    // 2. ArrowDown on sleeping page wakes it and opens m1 once with first row focused.
    {
      const sid = await openSleeping();
      await evalIn(cdp, sid, 'document.querySelector("[data-testid=btn-plain]").focus()');
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => document.getElementById('m1')?.matches(':popover-open') && document.activeElement?.dataset?.testid === 'm1-a'
          ? ok() : Date.now() > by ? no(new Error('m1 did not open on ArrowDown')) : setTimeout(poll, 10);
        poll();
      })`);
      expect(await evalIn(cdp, sid, '[!!self.exact.ready, document.getElementById("m1").matches(":popover-open"), document.activeElement?.dataset?.testid]')).toEqual([true, true, 'm1-a']);
    }

    // 3. ArrowUp on sleeping page wakes commandfor button, runs authored key handler once, and focuses last row.
    {
      const sid = await openSleeping();
      await evalIn(cdp, sid, 'document.querySelector("[data-testid=btn-observe]").focus()');
      await sendKey(cdp, sid, 'ArrowUp');
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => document.getElementById('m2')?.matches(':popover-open') && document.activeElement?.dataset?.testid === 'm2-b'
          ? ok() : Date.now() > by ? no(new Error('m2 did not open on ArrowUp')) : setTimeout(poll, 10);
        poll();
      })`);
      expect(await evalIn(cdp, sid, '[document.activeElement?.dataset?.testid, document.querySelector("[data-testid=keys-count]").textContent]')).toEqual(['m2-b', 'keys:1']);
    }

    // 4. Authored Contract `key` handler calling preventDefault() suppresses menu opening on wake.
    {
      const sid = await openSleeping();
      await evalIn(cdp, sid, 'document.querySelector("[data-testid=btn-blocked]").focus()');
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => document.querySelector('[data-testid="keys-count"]')?.textContent === 'keys:1'
          ? setTimeout(ok, 80) : Date.now() > by ? no(new Error('key handler did not replay')) : setTimeout(poll, 10);
        poll();
      })`);
      expect(await evalIn(cdp, sid, '[document.getElementById("m3").matches(":popover-open"), document.activeElement?.dataset?.testid, document.querySelector("[data-testid=keys-count]").textContent]')).toEqual([false, 'btn-blocked', 'keys:1']);
    }

    // 5. Authored DOM window-bubble keydown preventDefault() keeps the sleeping page asleep.
    {
      const sid = await openSleeping();
      await evalIn(cdp, sid, `addEventListener('keydown', e => { if (e.key === 'ArrowDown') e.preventDefault(); }); document.querySelector('[data-testid="btn-plain"]').focus();`);
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 60))');
      expect(await evalIn(cdp, sid, '[!!self.exact?.ready, document.getElementById("m1").matches(":popover-open")]')).toEqual([false, false]);
    }

    // 6. Post-adoption gap while input-glue.js is still loading: ArrowUp after boot wakes m2 once when input-glue.js arrives without double-firing key handler.
    {
      holdInputGlue = new Promise(ok => { releaseInputGlue = ok; });
      const sid = await openSleeping();
      // Wake via an ordinary interaction first so exact.taps() runs while input-glue.js stays held.
      await evalIn(cdp, sid, 'document.querySelector("[data-testid=btn-observe]").click()');
      await evalIn(cdp, sid, 'self.exact.ready');
      await evalIn(cdp, sid, 'document.getElementById("m2").hidePopover(); document.querySelector("[data-testid=btn-observe]").focus();');
      // Now press ArrowUp while booted, with input-glue.js still pending.
      await sendKey(cdp, sid, 'ArrowUp');
      expect(await evalIn(cdp, sid, '[document.getElementById("m2").matches(":popover-open"), document.querySelector("[data-testid=keys-count]").textContent]')).toEqual([false, 'keys:1']);
      releaseInputGlue();
      holdInputGlue = null;
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => document.getElementById('m2')?.matches(':popover-open') && document.activeElement?.dataset?.testid === 'm2-b'
          ? ok() : Date.now() > by ? no(new Error('post-adoption ArrowUp did not open m2')) : setTimeout(poll, 10);
        poll();
      })`);
      expect(await evalIn(cdp, sid, '[document.activeElement?.dataset?.testid, document.querySelector("[data-testid=keys-count]").textContent]')).toEqual(['m2-b', 'keys:1']);
    }

    // 7. Post-adoption gap while input-glue.js is still loading: opening a menu with Enter and pressing ArrowDown moves focus immediately, and releasing input-glue.js does not double-step.
    {
      holdInputGlue = new Promise(ok => { releaseInputGlue = ok; });
      const sid = await openSleeping();
      await evalIn(cdp, sid, 'document.querySelector("[data-testid=btn-plain]").focus()');
      await sendKey(cdp, sid, 'Enter');
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => document.activeElement?.dataset?.testid === 'm1-a'
          ? ok() : Date.now() > by ? no(new Error('m1 did not focus first row on Enter')) : setTimeout(poll, 10);
        poll();
      })`);
      expect(await evalIn(cdp, sid, '!!self.exact?.strayClick')).toBe(false);
      await sendKey(cdp, sid, 'ArrowDown');
      expect(await evalIn(cdp, sid, 'document.activeElement?.dataset?.testid')).toBe('m1-b');
      releaseInputGlue();
      holdInputGlue = null;
      await evalIn(cdp, sid, `new Promise((ok, no) => {
        const by = Date.now() + 5000;
        const poll = () => self.exact?.strayClick ? ok() : Date.now() > by ? no(new Error('input-glue did not install')) : setTimeout(poll, 10);
        poll();
      })`);
      await sendKey(cdp, sid, 'ArrowDown');
      expect(await evalIn(cdp, sid, 'document.activeElement?.dataset?.testid')).toBe('m1-a');
    }
  } finally {
    releaseInputGlue?.();
    await browser?.close();
    server?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}, 90_000);

check('Wasm document-glue.js wakes on menu-button arrows, honors authored key preventDefault, and bridges input-glue.js install in either order', async () => {
  const html = withLook(hostFixtureFile(resolve(WEB, 'index.html'), 'utf8')).match(/<style>[\s\S]*?<\/style>/)[0] + `
<script type="application/vnd.exact.checkpoint" data-activate="interaction">{}</script>
<div id="exact-root">
  <button id="b-plain" data-view="1" popovertarget="m1">Plain</button>
  <div id="m1" data-view="2" popover="auto" role="menu"><button id="m1-a" data-view="3">A</button><button id="m1-b" data-view="4">B</button></div>
  <button id="b-key" data-view="5" popovertarget="m2" data-exact-on="key">WithKey</button>
  <div id="m2" data-view="6" popover="auto" role="menu"><button id="m2-a" data-view="7">A</button><button id="m2-b" data-view="8">B</button></div>
  <button id="b-other" data-view="9">Plain non-menu</button>
</div>
<script type="module">
  import './document-glue.js';
  import './menu-rows.js';
  import { createInputHandlers } from './input-glue.js';
  const root = document.getElementById('exact-root');
  const views = new Map([...root.querySelectorAll('[data-view]')].map(el => [Number(el.dataset.view), el]));
  views.get(5).exactHandlers = ['key'];
  window.keyCalls = [];
  window.preventNextKey = false;
  window.woken = false;
  window.page = globalThis.exact.documentPage.connect({
    views,
    within: (a, b) => a === b || a.contains(b),
    dispatch(id, kind, value, scope) {
      window.keyCalls.push([id, kind, value.split('\\n')[0]]);
      if (window.preventNextKey) scope?.preventDefault();
    },
    log() {},
  });
  window.page.started.then(() => { window.woken = true; });
  window.installInput = (inputReady = true) => {
    window.isReady = inputReady;
    const handlers = createInputHandlers({
      root, views, retiredViews: new Set(),
      ready: () => window.isReady,
      inertAncestor: el => el.closest('[inert]'),
      dispatch() {},
    });
    globalThis.exact.menuRows();
    const replay = items => { if (items?.length) handlers.replayMenuKeys(items); };
    replay(globalThis.exact.menuKeys?.(replay) ?? []);
    return handlers;
  };
  window.releasePage = () => {
    window.page.hold({ ops: [{ op: 'adopt', adopted: true }] });
    window.page.release(() => {}, Promise.resolve());
  };
  window.ready = true;
</script>`;
  const server = createServer((req, res) => {
    if (req.url === '/') { res.writeHead(200, { 'content-type': 'text/html' }); res.end(html); return; }
    const name = req.url.slice(1);
    if (name === 'glue.js') { res.writeHead(200, { 'content-type': 'text/javascript' }); res.end('export {};'); return; }
    if (name === 'app.wasm') { res.writeHead(200, { 'content-type': 'application/wasm' }); res.end(Buffer.alloc(0)); return; }
    const mod = name === 'document-glue.js' ? readFileSync(resolve(WEB, 'document-glue.js'), 'utf8') : hostFixtureModule(name);
    if (mod === null) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(mod);
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await cdpBrowser({ args: ['--window-size=600,400'] });
  const { cdp } = browser;
  try {
    const fresh = async () => {
      const { sessionId } = await browser.page();
      await readyPage(cdp, sessionId, `http://127.0.0.1:${server.address().port}/`);
      return sessionId;
    };

    // 1. Non-menu button ArrowDown keeps page asleep; DOM preventDefault keeps menu button asleep.
    {
      const sid = await fresh();
      await evalIn(cdp, sid, 'document.getElementById("b-other").focus()');
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, `addEventListener('keydown', e => { if (e.key === 'ArrowDown') e.preventDefault(); }, { once: true }); document.getElementById('b-plain').focus();`);
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 20))');
      expect(await evalIn(cdp, sid, 'window.woken')).toBe(false);
    }

    // 2. Ordering A: releasePage() before installInput() -> ArrowUp wakes and opens m1 at last row once.
    {
      const sid = await fresh();
      await evalIn(cdp, sid, 'document.getElementById("b-plain").focus()');
      await sendKey(cdp, sid, 'ArrowUp');
      await evalIn(cdp, sid, 'window.page.started');
      expect(await evalIn(cdp, sid, 'window.woken')).toBe(true);
      await evalIn(cdp, sid, 'window.releasePage(); Promise.resolve().then(() => window.installInput(true))');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 20))');
      expect(await evalIn(cdp, sid, '[document.getElementById("m1").matches(":popover-open"), document.activeElement.id]')).toEqual([true, 'm1-b']);
    }

    // 3. Ordering B: installInput() before releasePage() -> ArrowDown runs authored key handler once and opens m2 at first row.
    {
      const sid = await fresh();
      await evalIn(cdp, sid, 'document.getElementById("b-key").focus()');
      await sendKey(cdp, sid, 'ArrowDown');
      await evalIn(cdp, sid, 'window.page.started');
      await evalIn(cdp, sid, 'window.installInput(true); window.releasePage();');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 20))');
      expect(await evalIn(cdp, sid, '[window.keyCalls, document.getElementById("m2").matches(":popover-open"), document.activeElement.id]')).toEqual([
        [[5, 6, 'ArrowDown']], true, 'm2-a',
      ]);
    }

    // 4. Authored Wasm key handler calling preventDefault() suppresses menu opening on wake.
    {
      const sid = await fresh();
      await evalIn(cdp, sid, 'window.preventNextKey = true; document.getElementById("b-key").focus()');
      await sendKey(cdp, sid, 'ArrowUp');
      await evalIn(cdp, sid, 'window.page.started');
      await evalIn(cdp, sid, 'window.releasePage(); Promise.resolve().then(() => window.installInput(true))');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 20))');
      expect(await evalIn(cdp, sid, '[window.keyCalls, document.getElementById("m2").matches(":popover-open"), document.activeElement.id]')).toEqual([
        [[5, 6, 'ArrowUp']], false, 'b-key',
      ]);
    }

    // 5. Post-release gap before input-glue.js loads: ArrowUp after releasePage() opens m1 at last row when installInput() runs.
    {
      const sid = await fresh();
      await evalIn(cdp, sid, 'window.releasePage(); document.getElementById("b-plain").focus();');
      await sendKey(cdp, sid, 'ArrowUp');
      expect(await evalIn(cdp, sid, 'document.getElementById("m1").matches(":popover-open")')).toBe(false);
      await evalIn(cdp, sid, 'window.installInput(true)');
      await evalIn(cdp, sid, 'new Promise(r => setTimeout(r, 20))');
      expect(await evalIn(cdp, sid, '[document.getElementById("m1").matches(":popover-open"), document.activeElement.id]')).toEqual([true, 'm1-b']);
    }
  } finally {
    await browser.close();
    server.close();
  }
}, 60_000);
