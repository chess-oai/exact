// Focus transitions on the web: the document entry's replay of those made before the runtime starts
// (document-glue.js), and compiled Contract through both runtimes.
import { EXE } from '../../../scripts/paths.mjs';
import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from '../../../scripts/agent.mjs';
import { chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { resolveApp } from '../../../scripts/app.mjs';
import { serveBuildTree } from '../serve.mjs';
import { need } from '../../../scripts/coverage.mjs';

const ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));
const app = resolveApp('caltrain');
const { unavailable: browserUnavailable } = chromium();
const browserCheck = need('chrome', browserUnavailable);

// These event probes need only Chrome and the production document entry.
async function withFocusDocument(drive, {html, files = {}}) {
  const {chromium} = await import('playwright-core');
  const server = Bun.serve({port: 0, hostname: '127.0.0.1', fetch(req) {
    const path = new URL(req.url).pathname;
    return new Response(path === '/' ? html : files[path] ?? '',
      {headers: {'content-type': path === '/' ? 'text/html' : 'text/javascript'}});
  }});
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.port}`);
    const session = await page.context().newCDPSession(page);
    const live = expression => page.evaluate(expression);
    live.until = expression => page.waitForFunction(expression);
    live.call = (method, params) => session.send(method, params);
    await drive(async () => live);
  } finally { await browser?.close(); server.stop(true); }
}

browserCheck('early focus replay stops at the inner handler for each transition', async () => {
  const html = `<!doctype html><div id="exact-root">
    <div data-view="1" data-exact-on="focusin focusout"><div data-view="2" data-exact-on="focusin focusout">
    <input id="a" data-view="3"><input id="b" data-view="4"></div></div></div>
    <script type="application/vnd.exact.checkpoint" data-activate="interaction">{}</script>
    <script type="module" src="./document-glue.js"></script>`;
  const files = {
    '/document-glue.js': readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8'),
    '/glue.js': `globalThis.__events = [];
      const views = new Map([...document.querySelectorAll('[data-view]')].map(el => {
        el.exactHandlers = (el.dataset.exactOn ?? '').split(' '); return [Number(el.dataset.view), el];
      }));
      const page = exact.documentPage.connect({ views, log: console.warn, within: (el, node) => !!node && el.contains(node),
        dispatch: (id, kind, value, event) => { __events.push([id, kind, value]); if (id === 2 && event) event.exactStopped = true; } });
      globalThis.__release = () => { page.hold({ops:[{op:'adopt',adopted:true}]}); page.release(() => {}); };`,
  };
  await withFocusDocument(async tab => {
    const live = await tab(true);
    await live.until('!!globalThis.exact?.documentPage', 'document entry');
    await live("document.getElementById('a').focus(); document.getElementById('b').focus()");
    await live.until('!!globalThis.__release', 'runtime connection');
    await live('__release()');
    expect(await live('__events')).toEqual([[2,46,'1:a0'],[2,47,'1:a2b'],[2,46,'1:b2a']]);
  }, {html, files});
}, 180000);

// #2782: before the runtime starts, a focus event leaves a moved view by the declaration parent the renderer wrote
// (LLP 1013.002 D1): the view that shows it hears nothing. `within` is the runtime's, read as each listener replays.
browserCheck('early focus replay goes up through a moved view\'s declaration', async () => {
  const html = `<!doctype html><div id="exact-root">
    <div data-view="1" data-exact-on="focusout"><input id="a" data-view="2"></div>
    <div data-view="3" data-exact-on="focusout"><button id="m" data-view="4" data-exact-declared="1">Moved</button></div>
    <input id="c" data-view="5"></div>
    <script type="application/vnd.exact.checkpoint" data-activate="interaction">{}</script>
    <script type="module" src="./document-glue.js"></script>`;
  const files = {
    '/document-glue.js': readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8'),
    '/glue.js': `globalThis.__events = [];
      const views = new Map([...document.querySelectorAll('[data-view]')].map(el => {
        el.exactHandlers = (el.dataset.exactOn ?? '').split(' '); return [Number(el.dataset.view), el];
      }));
      const declared = node => node.dataset.exactDeclared ? views.get(Number(node.dataset.exactDeclared)) : node.parentElement;
      const within = (el, node) => { for (; node; node = declared(node)) if (node === el) return true; return false; };
      const page = exact.documentPage.connect({ views, log: console.warn, within,
        dispatch: (id, kind, value) => { __events.push([id, kind, value]); } });
      globalThis.__release = () => { page.hold({ops:[{op:'adopt',adopted:true}]}); page.release(() => {}); };`,
  };
  await withFocusDocument(async tab => {
    const live = await tab(true);
    await live.until('!!globalThis.exact?.documentPage', 'document entry');
    await live("for (const id of ['a', 'm', 'c']) document.getElementById(id).focus()");
    await live.until('!!globalThis.__release', 'runtime connection');
    await live('__release()');
    expect(await live('__events')).toEqual([[1,47,'1:a2m'],[1,47,'1:m1c']]);
  }, {html, files});
}, 180000);

// #2782: a replayed `blur` that removes the field focus left runs before its wrapper's `focusin`, which then hears that
// field inside nothing, as it would live.
browserCheck('early focus replay reads within after the handlers before it', async () => {
  const html = `<!doctype html><div id="exact-root">
    <div data-view="1" data-exact-on="focusin"><input id="a" data-view="2" data-exact-on="blur"><input id="b" data-view="3"></div>
    </div>
    <script type="application/vnd.exact.checkpoint" data-activate="interaction">{}</script>
    <script type="module" src="./document-glue.js"></script>`;
  const files = {
    '/document-glue.js': readFileSync(resolve(ROOT, 'host/web/document-glue.js'), 'utf8'),
    '/glue.js': `globalThis.__events = [];
      const views = new Map([...document.querySelectorAll('[data-view]')].map(el => {
        el.exactHandlers = (el.dataset.exactOn ?? '').split(' '); return [Number(el.dataset.view), el];
      }));
      const page = exact.documentPage.connect({ views, log: console.warn, within: (el, node) => !!node && el.contains(node),
        dispatch: (id, kind, value) => { __events.push([id, kind, value]); if (kind === 5) views.get(id).remove(); } });
      globalThis.__release = () => { page.hold({ops:[{op:'adopt',adopted:true}]}); page.release(() => {}); };`,
  };
  await withFocusDocument(async tab => {
    const live = await tab(true);
    await live.until('!!globalThis.exact?.documentPage', 'document entry');
    await live("for (const id of ['a', 'b']) document.getElementById(id).focus()");
    await live.until('!!globalThis.__release', 'runtime connection');
    await live('__release()');
    expect(await live('__events')).toEqual([[1,46,'1:a0'],[2,5,''],[1,46,'1:b1a']]);
  }, {html, files});
}, 180000);

browserCheck('Chrome orders edited focus transitions including wrapper removal during blur', async () => {
  await withFocusDocument(async tab => {
    const live = await tab(true);
    await live.until('!!document.getElementById("b")', 'fields');
    const prepare = remove => live(`(() => {
      globalThis.heard = [];
      const a = document.getElementById('a'), b = document.getElementById('b'), wrapper = document.getElementById('wrapper');
      for (const el of [a,b]) for (const kind of ['change','blur','focusout','focus','focusin'])
        el.addEventListener(kind, () => heard.push(el.id + ':' + kind));
      wrapper.addEventListener('focusout', () => heard.push('wrapper:focusout'));
      document.body.addEventListener('focusout', () => heard.push('body:focusout'));
      if (${remove}) a.addEventListener('blur', () => wrapper.remove());
      a.focus(); heard.length = 0;
    })()`);
    await prepare(false);
    await live.call('Input.insertText', {text:'edited'});
    await live("document.getElementById('b').focus()");
    expect(await live('heard')).toEqual(['a:change','a:blur','a:focusout','wrapper:focusout','body:focusout','b:focus','b:focusin']);
    await live("document.body.innerHTML = '<div id=wrapper><input id=a></div><input id=b>'");
    await prepare(true);
    await live.call('Input.insertText', {text:'edited'});
    await live("document.getElementById('b').focus()");
    expect(await live('heard')).toEqual(['a:change','a:blur','a:focusout','wrapper:focusout','b:focus','b:focusin']);
  }, {html:'<!doctype html><div id="wrapper"><input id="a"></div><input id="b">'});
}, 180000);

browserCheck('Chrome runs disabling blur before the next focus', async () => {
  await withFocusDocument(async tab => {
    const live = await tab(true);
    expect(await live(`(() => {
      const a = document.getElementById('a'), b = document.getElementById('b'), heard = [];
      let focused = true;
      a.addEventListener('blur', () => { heard.push('blur'); focused = false; });
      b.addEventListener('focus', () => { heard.push('focus'); focused = true; });
      a.focus(); a.disabled = true; b.hidden = false; b.focus();
      return [heard, focused, document.activeElement.id];
    })()`)).toEqual([['blur', 'focus'], true, 'b']);
  }, {html: '<!doctype html><input id="a"><input id="b" hidden>'});
}, 180000);

async function withFocusContract(target, webDist, contract, drive) {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-compiled-focus-'));
  try {
    const source = resolve(dir, 'app.contract'), plan = resolve(dir, 'app.plan');
    writeFileSync(source, contract);
    const compiler = resolve(app.target, `debug/contract${EXE}`);
    const built = spawnSync(compiler, ['build', source, '-o', plan], { cwd: ROOT, encoding: 'utf8' });
    if (built.error) throw built.error;
    if (built.status !== 0) throw new Error(built.stderr);
    let server;
    let options = { plan, webDist: target === 'wasm' ? resolve(webDist) : undefined };
    if (target === 'JS') {
      const out = resolve(dir, 'dist');
      const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'caltrain', '--plan', plan, '--out', out, '--render', 'none'], { cwd: ROOT, encoding: 'utf8' });
      if (build.status !== 0) throw new Error(build.stderr);
      server = createServer((req, res) => serveBuildTree(out, req, res));
      await new Promise(ok => server.listen(0, '127.0.0.1', ok));
      options = { url: `http://127.0.0.1:${server.address().port}/` };
    }
    let s;
    try {
      s = await open({ host: 'web', ...options });
      await drive(s);
    } finally { await s?.close(); server?.close(); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

// Exercise compiled Contract through both runtimes; raw DOM alone misses retired listeners.
// The wasm fixtures need an EXACT_WEB_LINK=all build for animation support.
for (const [target, webDist] of Object.entries({ wasm: process.env.EXACT_WEB_DIST, JS: true })) {
  const check = browserUnavailable ? need('chrome', browserUnavailable)
    : need('fixture', webDist ? null : 'no wasm dist built with EXACT_WEB_LINK=all: name one with EXACT_WEB_DIST');
  for (const animated of [false, true]) check(`${target} compiled focusout survives ${animated ? 'exit-animated' : 'immediate'} wrapper removal during blur`, async () => {
    await withFocusContract(target, webDist, `keyframes leave
  to opacity=0

component App
  state shown = true
  state log = ""
  action reset
    shown = true
    log = ""
  action changed(value: string)
    log = \`\${log}change;\`
  action remove
    log = \`\${log}blur;\`
    shown = false
  action heard(label: string, e: FocusEvent)
    log = \`\${log}\${label}:\${e.target}:\${match e.relatedTarget { case some(id) => id, case none => "-" }};\`
  view
    column focusout=heard("outer")
      if shown
        for label in ["wrapper"] key=label
          column focusout=heard(label) ${animated ? '-exact-exit-animation="leave 10s linear both"' : ""}
            input id="a" change=changed blur=remove focusout=heard("field")
      input id="b" focusin=heard("in")
      button "Reset" id="reset" press=reset
      button "Remove" id="remove" press=remove
      text log testId="log"
`, async s => {
      const evaluate = s.carrier.evaluate;
      if (animated && target === 'JS') await evaluate("(async () => { while (!globalThis.exact?.presenceLive) await new Promise(requestAnimationFrame); })()", 15000);
      for (const mode of ['focus', 'Tab', 'teardown']) {
        await evaluate("document.activeElement.blur(); document.getElementById('reset').click(); document.getElementById('a').focus()");
        if (mode === 'teardown') {
          await evaluate("document.getElementById('remove').click()");
          expect(await evaluate("document.querySelector('[data-testid=log]').textContent.match(/blur;/g)")).toEqual(['blur;']);
          expect(await evaluate("document.getElementById('a') === null")).toBe(true);
          continue;
        }
        await s.carrier.call('Input.insertText', { text: 'edited' });
        if (mode === 'focus') await evaluate("document.getElementById('b').focus()");
        else {
          await s.carrier.call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
          await s.carrier.call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
        }
        if (animated) expect(await evaluate("!!document.querySelector('[data-exiting]')")).toBe(true);
        expect(await evaluate("document.querySelector('[data-testid=log]').textContent")).toBe('change;blur;field:a:b;wrapper:a:b;in:b:a;');
      }
    });
  }, 240000);
  for (const command of [false, true]) check(`${target} compiled flush blur precedes ${command ? 'focus command' : 'autofocus'}`, async () => {
    await withFocusContract(target, webDist, `component App
  state disabled = false
  state focused = true
  state log = ""
  action move
    disabled = true
    ${command ? 'focus("b")' : ''}
  action left
    focused = false
    log = \`\${log}blur;\`
  action entered
    focused = true
    log = \`\${log}focus;\`
  view
    column
      input id="a" disabled=disabled blur=left
      if disabled
        input id="b" ${command ? '' : 'autofocus'} focus=entered
      button "Move" id="move" press=move
      text log testId="log"
      text \`\${focused}\` testId="focused"
`, async s => {
      const evaluate = s.carrier.evaluate;
      await evaluate("document.getElementById('a').focus(); document.getElementById('move').click()");
      expect(await evaluate("[document.querySelector('[data-testid=log]').textContent, document.querySelector('[data-testid=focused]').textContent, document.activeElement.id]")).toEqual(['blur;focus;', 'true', 'b']);
    });
  }, 240000);
}
