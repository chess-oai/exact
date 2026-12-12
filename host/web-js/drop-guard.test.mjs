import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { glueDeclarations, wasmSource } from '../web/tests/glue-fixture.mjs';
import { guardFileDrops } from '../web/drag-input.js';
import { createDocument } from './dom.js';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);
const source = `routes nav
  home "/" render=build activate=idle

atom mention prefix="@"

component Guard
  state shown = true
  state placed = false
  state inner = 0
  state outer = 0
  state rows = ["A", "B"]
  state waitingLabel = "**Waiting for Markdown**"
  state armed = false
  state sealed = false
  state rowDrops = 0
  state listDrops = 0
  action toggle
    shown = not shown
  action place
    placed = not placed
  action changeReader
    waitingLabel = "**Still waiting**"
  action inside(e: DragEvent)
    inner = inner + e.files.length
  action outside(e: DragEvent)
    outer = outer + e.files.length
  action arm
    armed = true
  action seal
    sealed = armed
  action rowDrop(e: DragEvent)
    rowDrops = rowDrops + e.files.length
  action listDrop(e: DragEvent)
    listDrops = listDrops + e.files.length
  action reorder(key: string, before: option<string>, e: ReorderEvent)
    rows = rows
  view
    column testId="page" gap=8
      text "Outside every drop zone" testId="plain"
      text "**Read-only Markdown**" markup="markdown" testId="reader"
      text waitingLabel markup="markdown" atoms="mention" testId="held-reader"
      button "Change reader" press=changeReader testId="change-reader"
      canvas width=80 height=40 testId="canvas"
      scroll width=120 height=60 -exact-max-zoom=3 scrollZoom=2 testId="zoom"
        box width=80 height=40
      box display="block" position="relative" width=300 height=100
        text "**Words that flow around a square.**" markup="markdown" width=300 height=100 testId="flow"
        box position="absolute" left=0 top=0 width=60 height=60 wrap-flow="both"
      box role="separator" tabindex=0 testId="separator"
      box role="button" press=toggle testId="pressed"
      box role="doc-noteref link" testId="noteref"
      box testId="mutable"
      box testId="svg-editable"
        text "hello "
        svg width=40 height=24 viewBox="0 0 40 24"
          rect width=40 height=24 fill="#cccccc" testId="editable-svg-rect"
        box testId="svg-noneditable"
          svg width=40 height=24 viewBox="0 0 40 24"
            rect width=40 height=24 fill="#999999" testId="noneditable-svg-rect"
      input aria-label="Text" testId="text"
      textarea aria-label="Area" testId="area"
      input type="file" aria-label="File" testId="file"
      select aria-label="Select" testId="select"
        option "One" value="one" testId="option"
      textarea value="**Editable Markdown**" markup="markdown" aria-label="Markdown" testId="markdown"
      box hatch="drop-receiver" testId="hook"
        text "Hook child" testId="hook-child"
        if placed
          box portal="destination"
            box testId="portal-child"
            box id="moved"
      box hatch="ios-only"
        text "This hatch runs on iOS" testId="ios-child"
      box id="destination" testId="destination"
      if placed
        box portal="destination" testId="plain-portal"
        box portal="moved" testId="nested-portal"
        box portal="unmounted" testId="hidden-portal"
      drop-module testId="module"
      button "Place portals" press=place testId="place"
      button "Toggle drop zones" press=toggle testId="toggle"
      text \`\${inner}:\${outer}\` testId="counts"
      text \`\${rowDrops}:\${listDrops}\` testId="row-counts"
      button "Arm the sealing zone" press=arm testId="arm"
      list virtualized=true height=48 width=300 estimated-item-height=48 appearance="none" testId="virtual"
        for item in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"] key=item
          text item width=40 height=48
      column testId="loose-rows"
        for item in [1, 2, 3, 4] key=item
          text \`Loose row \${item}\`
      if shown
        box testId="outer" drop=outside
          box testId="inner" drop=inside
            textarea aria-label="Nested area" testId="nested-field"
        box testId="picky" drop=inside dropAccept="image/png" padding=8
          input aria-label="Picky text" testId="picky-field"
        box testId="sealing" drop=inside dragenter=seal disabled=sealed padding=8
          text "Sealed by its own enter once armed"
        box testId="waiting-rows" drop=listDrop
          for item in [1, 2, 3, 4, 5, 6, 7, 8] key=item
            text \`Waiting row \${item}\` drop=rowDrop
        list id="settings" appearance="auto" reorderdrop=reorder
          section
            header
              text "Settings"
            for name in rows key=name
              row
                text name
                box reorderFor="settings" testId=\`grip-\${name}\` aria-label=\`Move \${name}\` width=30 height=30
`;

const contracts = Object.fromEntries(source.split('\n').flatMap(line => {
  const id = line.match(/\btestId="([^"]+)"/)?.[1];
  if (!id) return [];
  return [[id, {
    tag: line.trim().split(' ')[0], file: /\btype="file"/.test(line),
    hook: /\bhatch="drop-receiver"/.test(line), drop: /\bdrop=/.test(line), pngOnly: /\bdropAccept="image\/png"/.test(line),
  }]];
}));

function installProbes(waitingRows) {
  const at = id => document.querySelector(`[data-testid="${id}"]`);
  const send = (el, type = 'dragover', payload = true, probe = false) => {
    if (!el) throw new Error(`Missing target for ${type}`);
    const dataTransfer = new DataTransfer();
    const parts = new Set((payload === true ? 'files' : payload === false ? 'text' : payload).split('+'));
    if (parts.has('files')) dataTransfer.items.add(new File(['hello'], 'hi.txt', { type: 'text/plain' }));
    if (parts.has('png')) dataTransfer.items.add(new File(['png'], 'a.png', { type: 'image/png' }));
    if (parts.has('text')) dataTransfer.setData('text/plain', 'hello');
    if (parts.has('empty-text')) dataTransfer.setData('text/plain', '');
    if (parts.has('html')) dataTransfer.setData('text/html', '<b>dropped</b>');
    if (parts.has('empty-html')) dataTransfer.setData('text/html', '');
    if (parts.has('uri')) dataTransfer.setData('text/uri-list', 'https://example.com/');
    // Script-created DataTransfers default to effectAllowed="none" and do not consistently expose dropEffect across engines.
    Object.defineProperty(dataTransfer, 'effectAllowed', { value: 'all' });
    Object.defineProperty(dataTransfer, 'dropEffect', { writable: true, value: 'move' });
    const event = new DragEvent(type, { dataTransfer, bubbles: true, cancelable: true, composed: true });
    if (probe) event.exactProbe = true;
    el.dispatchEvent(event);
    return [event.defaultPrevented, dataTransfer.dropEffect];
  };
  const receivers = {};
  const receiver = (element, name) => {
    const file = document.createElement('input');
    file.type = 'file';
    const closed = element.attachShadow({ mode: 'closed' });
    closed.append(file);
    receivers[name] = { file, reached: 0 };
    file.addEventListener('drop', () => receivers[name].reached++);
    return file;
  };
  const virtualRow = () => at('virtual')?.querySelector('[data-listitemkey]');
  const virtualSpacer = () => at('virtual')?.querySelector('[data-exact-list-spacer]');
  const readerPiece = () => at('reader')?.querySelector('span');
  const heldPiece = () => at('held-reader')?.querySelector('span');
  const adoptedElements = () => ({
    ...Object.fromEntries(['separator', 'pressed', 'noteref', 'grip-A'].map(id => [id, at(id)])),
    row: virtualRow(), reader: readerPiece(), heldReader: heldPiece(),
    canvas: at('canvas')?.querySelector('canvas[data-surface]'), zoomLayer: at('zoom')?.querySelector('[data-exact-zoom-layer]'),
  });
  window.probeDrops = { at, send, receiver, receivers, virtualRow, virtualSpacer, adoptedElements, readerPiece,
    heldPiece, beforeKeyed: null, served: null, waiting: null };
  document.addEventListener('readystatechange', () => {
    if (document.readyState === 'interactive') window.probeDrops.served = adoptedElements();
  });
  const setAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function(name, value) {
    if (name === 'role' && value === 'button' && this.getAttribute('data-testid') === 'grip-A')
      window.probeDrops.beforeKeyed = send(this);
    return setAttribute.call(this, name, value);
  };
  if (waitingRows) {
    // A served row whose tag is not the plan's is built afresh when it adopts.
    document.addEventListener('readystatechange', () => {
      if (document.readyState !== 'interactive') return;
      const row = at('loose-rows').lastElementChild, built = document.createElement(row.localName === 'p' ? 'div' : 'p');
      for (const { name, value } of row.attributes) built.setAttribute(name, value);
      built.append(...row.childNodes);
      row.replaceWith(built);
    });
    const now = performance.now.bind(performance);
    let reads = 0;
    performance.now = () => now() + 20 * ++reads;
    const boot = new MutationObserver(() => {
      if (document.getElementById('exact-root')?.dataset.bootMs == null) return;
      boot.disconnect();
      performance.now = now;
      const row = at('waiting-rows').lastElementChild, loose = at('loose-rows').lastElementChild;
      probeDrops.waiting = { before: row.$exactTree == null, drop: send(row, 'drop'), after: row.$exactTree != null,
        rebuilt: send(loose, 'drop'), detached: !loose.isConnected };
    });
    boot.observe(document, { attributes: true, attributeFilter: ['data-boot-ms'], subtree: true });
  }
}

describe('page guard', () => {
  let dir, jsServer, wasmServer;
  beforeAll(async () => {
    mkdirSync(resolve(root, 'target'), { recursive: true });
    dir = mkdtempSync(resolve(root, 'target/drop-guard-'));
    const dist = resolve(dir, 'dist'), wasmDist = resolve(dir, 'target/wasm');
    // The renderer's native data source verifies the plan's app id.
    const app = { id: 'com.exact.caltrain', name: 'Drop Guard' };
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Drop Guard', app, host: { web: {} }, hatches: { 'drop-receiver': ['web'], 'ios-only': ['ios'] }, modules: ['drop-module'],
    }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    mkdirSync(resolve(dir, 'modules/web'), { recursive: true });
    writeFileSync(resolve(dir, 'modules/web/index.js'), `
      export const abi = 1;
      export const roster = { 'drop-module': { snapshot: false } };
      export function create(_, element) { return globalThis.probeDrops.receiver(element, 'module'); }
      export function setProps() {}
      export function destroy() {}
      export function element(hatch) {
        if (hatch.isNew) globalThis.probeDrops.receiver(hatch.element, 'hook');
      }
    `);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', dir, '--out', dist, '--render', 'js'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    writeFileSync(resolve(dir, 'app.ts'), `
      export const appId = ${JSON.stringify(app.id)};
      export const grants = '';
      export const answer = () => { throw new Error('No sources'); };
    `);
    const buildWasm = Bun.spawn([process.execPath, 'host/web/build.mjs', dir, '--wasm'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: wasmDist, EXACT_WEB_LINK: 'all' },
      stdout: 'pipe', stderr: 'pipe',
    });
    const [code, out, err] = await Promise.all([buildWasm.exited, new Response(buildWasm.stdout).text(), new Response(buildWasm.stderr).text()]);
    expect(code, out + err).toBe(0);
    const render = Bun.spawn(['cargo', 'run', '-q', '--profile', 'host-dev', '-p', 'caltrain-linux', '--bin', 'caltrain-render',
      '--', '--plan', resolve(wasmDist, 'app.plan'), '--viewport', '1280x720', '--shell', resolve(wasmDist, 'index.html'), '/'],
    { cwd: root, stdout: 'pipe', stderr: 'pipe' });
    const [rendered, page, diagnostics] = await Promise.all([render.exited, new Response(render.stdout).text(), new Response(render.stderr).text()]);
    expect(rendered, diagnostics + (rendered ? page : '')).toBe(0);
    const wasmPage = JSON.parse(page.trim()).page;
    expect(wasmPage).toContain('data-testid="separator"');
    const serve = (base, onWasm) => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const url = new URL(req.url), path = url.pathname.slice(1);
      const fresh = url.searchParams.has('fresh');
      if (onWasm && !path && !fresh) return new Response(wasmPage, { headers: { 'Content-Type': 'text/html' } });
      const file = resolve(base, path || (fresh && !onWasm ? 'shell.html' : 'index.html'));
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    jsServer = serve(dist, false);
    wasmServer = serve(wasmDist, true);
  }, 240_000);
  afterAll(() => { jsServer?.stop(true); wasmServer?.stop(true); if (dir) rmSync(dir, { recursive: true, force: true }); });

  for (const runtime of ['JS adopted', 'JS fresh', 'wasm adopted', 'wasm fresh']) describe(runtime, () => {
    for (const engine of engines) {
      engineTest[engine](`${engine}: protects the page while a drop zone is mounted`, async () => {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
          await page.addInitScript(installProbes, runtime === 'JS adopted');
          const onWasm = runtime.startsWith('wasm'), fresh = runtime.endsWith('fresh');
          const server = onWasm ? wasmServer : jsServer;
          const parser = Promise.withResolvers(), releaseParser = Promise.withResolvers();
          const inputGlue = Promise.withResolvers(), releaseInputGlue = Promise.withResolvers();
          if (!onWasm) await page.route('**/markdown*.wasm', async route => {
            parser.resolve();
            await releaseParser.promise;
            await route.fulfill({ status: 503 });
          });
          if (onWasm) await page.route('**/input-glue.js', async route => {
            inputGlue.resolve();
            await releaseInputGlue.promise;
            await route.continue();
          });
          await page.goto(new URL(fresh ? '?agent=1&fresh' : '?agent=1', server.url).href, { waitUntil: 'domcontentloaded' });
          await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null);
          if (onWasm) {
            try {
              await inputGlue.promise;
              await page.waitForFunction(() => !!probeDrops.at('inner')?.exactDrop);
              const startup = await page.evaluate(() => {
                const ready = document.getElementById('exact-root')?.dataset.moduleReady === 'true';
                return {
                  ready,
                  over: probeDrops.send(probeDrops.at('inner'), 'dragover'),
                  drop: ready ? null : probeDrops.send(probeDrops.at('inner'), 'drop'),
                  plainOver: probeDrops.send(probeDrops.at('plain'), 'dragover'),
                  plainDrop: probeDrops.send(probeDrops.at('plain'), 'drop'),
                  counts: probeDrops.at('counts').textContent,
                };
              });
              expect(startup).toEqual({
                ready: startup.ready,
                over: startup.ready ? [true, 'copy'] : [true, 'none'],
                drop: startup.ready ? null : [true, 'none'],
                plainOver: [true, 'none'],
                plainDrop: [true, 'none'],
                counts: '0:0',
              });
              await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.moduleReady === 'true');
              expect(await page.evaluate(() => ({
                over: probeDrops.send(probeDrops.at('inner'), 'dragover'),
                plainOver: probeDrops.send(probeDrops.at('plain'), 'dragover'),
                plainDrop: probeDrops.send(probeDrops.at('plain'), 'drop'),
              }))).toEqual({ over: [true, 'copy'], plainOver: [true, 'none'], plainDrop: [true, 'none'] });
            } finally { releaseInputGlue.resolve(); }
            await page.evaluate(async () => {
              await exact.ready;
              // The wasm target does not connect element hatches.
              const { at, receiver } = probeDrops;
              receiver(at('hook'), 'hook');
            });
            await page.waitForFunction(() => probeDrops.send(probeDrops.at('inner'), 'dragover')[1] === 'copy');
          }
          await page.waitForFunction(() => document.querySelector('[data-testid=markdown]')?.exactMarkup);
          await page.waitForFunction(() => ['hook', 'module'].every(name => probeDrops.receivers[name]));
          await page.waitForFunction(() => probeDrops.virtualRow() && probeDrops.virtualSpacer());
          if (!fresh) expect(await page.evaluate(onWasm =>
            Object.entries(probeDrops.adoptedElements()).filter(([name]) => !onWasm || name !== 'zoomLayer')
              .filter(([name, el]) => !el || probeDrops.served[name] !== el).map(([name]) => name), onWasm)).toEqual([]);
          const send = (ids, type, payload) => page.evaluate(({ ids, type, payload }) => {
            const { at, send } = probeDrops;
            return Object.fromEntries(ids.map(id => [id, send(id === 'html' ? document.documentElement
              : id === 'body' ? document.body : id === 'root' ? document.getElementById('exact-root') : at(id), type, payload)]));
          }, { ids, type, payload });
          const accepts = (ids, answer) => Object.fromEntries(ids.map(id => [id, answer]));
          const guarded = ['plain', 'page', 'root', 'body', 'html', 'separator', 'pressed', 'noteref', 'mutable',
            'text', 'area', 'select', 'option', 'markdown'];
          // The hatch's light-DOM child is checked separately because its shadow root owns hit testing.
          const native = ['file', 'hook', 'hook-child', 'module'];
          const pass = [false, 'move'], stop = [true, 'none'];
          await page.getByTestId('inner').waitFor();
          try {
            if (!onWasm) {
              await page.getByTestId('change-reader').click();
              await parser.promise;
            }
            await page.waitForFunction(() => probeDrops.at('flow')?.querySelector('[data-flow-fragment] [style*="font-weight"]'));
            const coverage = await page.evaluate(contracts => {
              const { at, send, heldPiece, receiver } = probeDrops;
              const root = document.getElementById('exact-root');
              const foreign = document.createElement('span');
              at('plain').append(foreign);
              const shadow = send(receiver(foreign, 'foreign'), 'dragover');
              foreign.remove();
              // UI libraries mark their own leaving elements `data-exiting`, as Exact does its inert ones.
              const exiting = document.createElement('div');
              exiting.setAttribute('data-exiting', '');
              at('plain').append(exiting);
              const exitingShadow = send(receiver(exiting, 'exiting'), 'dragover');
              exiting.remove();
              const failures = [...document.querySelectorAll('*')].flatMap(el => {
                const owners = [];
                for (let node = el; node && node !== root; node = node.parentElement) {
                  const info = contracts[node.getAttribute('data-testid')];
                  if (info) owners.push(info);
                }
                // The nearest zone answers; one that takes only PNGs refuses this text file.
                const zone = owners.find(owner => owner.drop);
                const native = Boolean(owners[0]?.file);
                const exempt = owners.some(owner => owner.hook || owner.tag === 'drop-module');
                const guarded = el === document.documentElement || el === document.body || (root.contains(el) && !native && !exempt);
                const expected = zone ? [true, zone.pngOnly ? 'none' : 'copy'] : guarded ? [true, 'none'] : [false, 'move'];
                const actual = send(el);
                return actual[0] === expected[0] && actual[1] === expected[1] ? []
                  : [{ node: el.outerHTML.slice(0, 170), actual, expected }];
              });
              return { failures, shadow, exitingShadow, canvas: !!at('canvas').querySelector('canvas[data-surface]'),
                zoom: !!at('zoom').querySelector('[data-exact-zoom-layer]'),
                editor: !!at('markdown').firstElementChild, reader: !!heldPiece() };
            }, contracts);
            expect(coverage.failures).toEqual([]);
            // Unrecognized foreign DOM appended to ordinary Exact text stays the browser's.
            expect(coverage.shadow).toEqual(pass);
            expect(coverage.exitingShadow).toEqual(pass);
            expect(coverage.canvas).toBe(true);
            expect(coverage.zoom).toBe(!onWasm);
            expect(coverage.editor).toBe(true);
            expect(coverage.reader).toBe(onWasm || !fresh);
          } finally { releaseParser.resolve(); }
          const list = await page.evaluate(() => {
            const { send, virtualRow, virtualSpacer } = probeDrops;
            return { row: send(virtualRow()), spacer: send(virtualSpacer()) };
          });
          await page.getByTestId('place').click();
          await page.waitForFunction(() => probeDrops.at('destination').contains(probeDrops.at('portal-child')));
          await page.waitForFunction(() => document.getElementById('moved')?.contains(probeDrops.at('nested-portal')));
          await page.waitForFunction(() => probeDrops.at('hidden-portal')?.parentElement?.hasAttribute('data-exact-portals'));
          const portals = await page.evaluate(() => {
            const { at, receiver, receivers, send } = probeDrops;
            const file = receiver(at('portal-child'), 'portal');
            const nested = receiver(at('nested-portal'), 'nested');
            const hidden = at('hidden-portal');
            return { closedShadow: send(file, 'drop'), received: receivers.portal.reached,
              protected: send(at('portal-child')), guarded: send(at('plain-portal')),
              nested: send(nested, 'drop'), nestedReceived: receivers.nested.reached,
              hidden: send(hidden), holder: send(hidden.parentElement) };
          });
          await page.getByTestId('place').click();
          await page.getByTestId('portal-child').waitFor({ state: 'detached' });
          await page.waitForFunction(() => probeDrops.readerPiece() && probeDrops.at('flow')?.querySelector('[data-flow-fragment] span'));
          const pieces = await page.evaluate(() => {
            const { at, send, readerPiece } = probeDrops;
            return { reader: send(readerPiece()), flow: send(at('flow').querySelector('[data-flow-fragment] span')),
              iosHatch: send(at('ios-child')), driverProbe: send(at('plain'), 'dragover', true, true) };
          });
          const waiting = await page.evaluate(() => probeDrops.waiting);
          expect({ list, portals, pieces, waiting }).toEqual({
            list: { row: stop, spacer: stop },
            portals: { closedShadow: pass, received: 1, protected: pass, guarded: stop, nested: pass, nestedReceived: 1,
              hidden: pass, holder: pass },
            pieces: { reader: stop, flow: stop, iosHatch: stop, driverProbe: pass },
            // The drop that adopts a waiting row is the row's, not the zone around it. One that builds its row afresh is
            // still the host's.
            waiting: runtime === 'JS adopted'
              ? { before: true, drop: [true, 'move'], after: true, rebuilt: stop, detached: true } : null,
          });
          for (const type of ['dragenter', 'dragover', 'drop']) {
            expect(await send(guarded, type)).toEqual(accepts(guarded, stop));
            expect(await send(native, type)).toEqual(accepts(native, pass));
            expect(await send(guarded, type, false)).toEqual(accepts(guarded, pass));
          }
          const boundaries = await page.evaluate(() => {
            const { at, send, receivers } = probeDrops;
            const form = document.createElement('form');
            form.innerHTML = '<input name="localName"><input name="matches"><input name="hasAttribute"><input name="getRootNode"><input name="closest"><textarea></textarea><select><option>One</option></select><span data-testid="foreign">Foreign</span>';
            document.body.append(form);
            // Exact-looking ids on DOM outside the root confer no ownership.
            at('foreign').setAttribute('data-view', at('plain').getAttribute('data-view') ?? '1');
            at('foreign').setAttribute('contenteditable', 'true');
            const editing = at('foreign');
            const foreign = [send(form), send(editing, 'drop')];
            at('page').append(form);
            const openHost = document.createElement('span');
            const openInput = document.createElement('input');
            openInput.type = 'file';
            openHost.attachShadow({ mode: 'open' }).append(openInput);
            at('page').append(openHost);
            const insideRoot = [send(form), send(editing, 'drop'), send(openInput, 'drop')];
            form.remove();
            openHost.remove();
            const protectedDrops = Object.fromEntries(['hook', 'module'].map(name => {
              const receiver = receivers[name];
              return [name, [send(receiver.file, 'drop'), receiver.reached]];
            }));
            // Removing `data-hatch` after mount must not drop hatch ownership.
            at('hook').removeAttribute('data-hatch');
            protectedDrops.hookAfterAttr = [send(receivers.hook.file, 'drop'), receivers.hook.reached];
            // Mixed payloads keep native editing on writable text fields and contenteditable hosts, while pure `Files` stays guarded.
            const mutable = at('mutable');
            mutable.contentEditable = 'true';
            const mixedRich = {
              htmlEditable: send(mutable, 'dragover', 'files+html'),
              htmlMarkdown: send(at('markdown'), 'dragover', 'files+html'),
              uriEditable: send(mutable, 'dragover', 'files+uri'),
              plainInput: send(at('text'), 'dragover', 'files+text'),
              plainArea: send(at('area'), 'dragover', 'files+text'),
              plainMarkdown: send(at('markdown'), 'dragover', 'files+text'),
              emptyPlainOverInput: send(at('text'), 'dragover', 'files+empty-text'),
              emptyPlainDropInput: send(at('text'), 'drop', 'files+empty-text'),
              nonEmptyPlainDropInput: send(at('text'), 'drop', 'files+text'),
              emptyPlainDropArea: send(at('area'), 'drop', 'files+empty-text'),
              emptyHtmlDropEditable: send(mutable, 'drop', 'files+empty-html'),
              htmlInput: send(at('text'), 'dragover', 'files+html'),
              htmlArea: send(at('area'), 'dragover', 'files+html'),
              plainSelect: send(at('select'), 'dragover', 'files+text'),
              pureEditable: send(mutable, 'dragover', 'files'),
            };
            mutable.contentEditable = 'plaintext-only';
            const mixedPlainOnly = {
              plain: send(mutable, 'dragover', 'files+text'),
              html: send(mutable, 'dragover', 'files+html'),
            };
            mutable.removeAttribute('contenteditable');
            // Switching a Markdown editor to `markup="none"` replaces it with a native textarea.
            const editor = at('markdown');
            editor.setAttribute('markup', 'none');
            editor.exactMarkup.sync();
            const plainEditor = at('markdown');
            const switchedEditor = {
              tag: plainEditor.localName,
              pure: send(plainEditor, 'dragover', 'files'),
              mixedPlain: send(plainEditor, 'dragover', 'files+text'),
            };
            mutable.setAttribute('role', 'button'); mutable.tabIndex = 0;
            mutable.setAttribute('disabled', ''); mutable.addEventListener('click', () => {});
            const field = at('text');
            field.setAttribute('role', 'presentation'); field.tabIndex = -1;
            field.disabled = true;
            const fileInput = at('file');
            fileInput.setAttribute('role', 'presentation'); fileInput.tabIndex = -1;
            fileInput.disabled = true;
            // A listener the page adds after the guard cannot keep a stray file from it by stopping the event.
            const swallowed = {};
            for (const type of ['dragenter', 'dragover', 'drop']) {
              for (const [name, target] of [['window', window], ['document', document], ['html', document.documentElement], ['body', document.body]]) {
                target.addEventListener(type, e => e.stopPropagation(), { capture: true, once: true });
                swallowed[`${name} ${type}`] = send(at('plain'), type);
              }
              // Over a zone too, whose owner the stopped event never reaches.
              window.addEventListener(type, e => e.stopPropagation(), { capture: true, once: true });
              swallowed[`zone ${type}`] = send(at('outer'), type);
            }
            return { foreign, insideRoot, protectedDrops, mixedRich, mixedPlainOnly, switchedEditor,
              changed: send(mutable), disabledTextMixed: send(field, 'dragover', 'files+text'),
              disabledFile: send(fileInput), swallowed };
          });
          expect(boundaries).toEqual({
            foreign: [pass, pass], insideRoot: [pass, pass, pass],
            protectedDrops: { hook: [pass, 1], module: [pass, 1], hookAfterAttr: [pass, 2] },
            mixedRich: {
              htmlEditable: pass, htmlMarkdown: pass, uriEditable: pass,
              plainInput: pass, plainArea: pass, plainMarkdown: pass,
              emptyPlainOverInput: pass, emptyPlainDropInput: stop, nonEmptyPlainDropInput: pass,
              emptyPlainDropArea: stop, emptyHtmlDropEditable: stop,
              htmlInput: stop, htmlArea: stop, plainSelect: stop, pureEditable: stop,
            },
            mixedPlainOnly: { plain: pass, html: stop },
            switchedEditor: { tag: 'textarea', pure: stop, mixedPlain: pass },
            changed: stop, disabledTextMixed: stop, disabledFile: pass,
            swallowed: Object.fromEntries(['dragenter', 'dragover', 'drop'].flatMap(type => [
              ...['window', 'document', 'html', 'body'].map(name => [`${name} ${type}`, stop]), [`zone ${type}`, [true, 'move']]])),
          });
          await page.waitForFunction(() => probeDrops.at('grip-A')?.matches('[role=button][tabindex="0"]'));
          expect(await page.evaluate(() => probeDrops.beforeKeyed)).toEqual(stop);
          expect(await send(['grip-A'])).toEqual({ 'grip-A': stop });
          const nested = ['nested-field'];
          expect(await send(nested, 'dragenter')).toEqual(accepts(nested, [true, 'copy']));
          expect(await send(nested, 'dragover')).toEqual(accepts(nested, [true, 'copy']));
          expect(await send(nested, 'drop')).toEqual(accepts(nested, [true, 'move']));
          await page.waitForFunction(() => probeDrops.at('counts').textContent === '1:0');
          // A zone whose `dropAccept` refuses the file leaves the drop to its field, which keeps it only when its text is
          // not empty. Nothing reads the drag's text for a drop on the zone's own box.
          expect(await page.evaluate(() => {
            const { at, send } = probeDrops;
            const field = at('picky-field'), getData = DataTransfer.prototype.getData;
            const answers = {
              over: send(field, 'dragover', 'files+empty-text'),
              emptyDrop: send(field, 'drop', 'files+empty-text'),
              captionDrop: send(field, 'drop', 'files+text'),
              pureDrop: send(field, 'drop'),
            };
            let reads = 0, readsBeforeZone;
            DataTransfer.prototype.getData = function(type) { reads++; return getData.call(this, type); };
            at('picky').addEventListener('drop', () => { readsBeforeZone = reads; }, { capture: true, once: true });
            try {
              return { ...answers, taken: send(at('picky'), 'drop', 'png+text+uri'), readsBeforeZone };
            } finally { DataTransfer.prototype.getData = getData; }
          })).toEqual({ over: pass, emptyDrop: [true, 'move'], captionDrop: pass, pureDrop: stop, taken: [true, 'move'], readsBeforeZone: 0 });
          await page.waitForFunction(() => probeDrops.at('counts').textContent === '2:0');
          if (runtime === 'JS adopted') {
            await page.waitForFunction(() => probeDrops.at('row-counts').textContent !== '0:0');
            expect(await page.evaluate(() => probeDrops.at('row-counts').textContent)).toBe('1:0');
          }
          // A zone that its own release-time `dragenter` disables declines the drop the guard has already cancelled.
          await page.getByTestId('arm').click();
          expect(await page.evaluate(() => {
            const { at, send } = probeDrops;
            send(at('plain'), 'dragover');
            return { drop: send(at('sealing'), 'drop'), sealed: at('sealing').hasAttribute('disabled') };
          })).toEqual({ drop: [true, 'move'], sealed: true });
          await page.getByTestId('toggle').click();
          await page.getByTestId('inner').waitFor({ state: 'detached' });
          for (const type of ['dragenter', 'dragover', 'drop'])
            expect(await send(guarded, type)).toEqual(accepts(guarded, pass));
        } finally { await browser.close(); }
      }, 45_000);
    }
  });

  for (const runtime of ['JS', 'wasm']) {
    engineTest.chromium(`chromium (${runtime}): browser drags block file navigation on fields while keeping file inputs, closed-shadow foreign inputs, and mixed editing`, async () => {
      const samplePath = resolve(dir, 'sample.txt');
      const pngPath = resolve(dir, 'untagged.png');
      writeFileSync(samplePath, 'hello from file');
      writeFileSync(pngPath, 'png-bytes');
      const browser = await suiteBrowser('chromium');
      const browserCdp = await browser.browser.newBrowserCDPSession();
      try {
        const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
        const page = await ctx.newPage();
        await page.addInitScript(installProbes, false);
        const onWasm = runtime === 'wasm';
        await page.goto(new URL('?agent=1&fresh', (onWasm ? wasmServer : jsServer).url).href, { waitUntil: 'domcontentloaded' });
        await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null);
        if (onWasm) await page.evaluate(() => exact.ready);
        await page.waitForFunction(() => document.querySelector('[data-testid=markdown]')?.exactMarkup);
        await page.waitForFunction(() => probeDrops.send(probeDrops.at('inner'), 'dragover')[1] === 'copy');
        const startUrl = page.url();
        await page.evaluate(() => {
          window.__dragEvents = [];
          for (const type of ['dragenter', 'dragover', 'dragleave', 'drop']) {
            window.addEventListener(type, e => window.__dragEvents.push({
              type: e.type, trusted: e.isTrusted, prevented: e.defaultPrevented, effect: e.dataTransfer?.dropEffect,
            }), false);
          }
        });
        const cdp = await ctx.newCDPSession(page);
        const { targetInfo } = await cdp.send('Target.getTargetInfo');
        const pageTargets = async () => (await browserCdp.send('Target.getTargets')).targetInfos
          .filter(t => t.type === 'page' && t.browserContextId === targetInfo.browserContextId);
        const dragAt = async (point, data) => {
          const before = new Set((await pageTargets()).map(t => t.targetId));
          await page.evaluate(() => { window.__dragEvents = []; });
          await cdp.send('Input.dispatchDragEvent', { type: 'dragEnter', x: point.x, y: point.y, data });
          await cdp.send('Input.dispatchDragEvent', { type: 'dragOver', x: point.x, y: point.y, data });
          await cdp.send('Input.dispatchDragEvent', { type: 'drop', x: point.x, y: point.y, data });
          const events = await page.evaluate(() => window.__dragEvents);
          const opened = (await pageTargets()).filter(t => !before.has(t.targetId));
          for (const extra of ctx.pages()) if (extra !== page) await extra.close();
          expect(page.url()).toBe(startUrl);
          return { tabs: opened.length, events };
        };
        const expectGuardedDragOver = (result, label) => {
          expect(result.tabs, label).toBe(0);
          expect(result.events.some(e => e.type === 'dragover' && e.trusted && e.prevented && e.effect === 'none'), label).toBe(true);
          expect(result.events.some(e => e.type === 'dragleave' && e.trusted), label).toBe(true);
          expect(result.events.some(e => e.type === 'drop'), label).toBe(false);
        };
        const expectGuardedDrop = (result, label, effect = 'none') => {
          expect(result.tabs, label).toBe(0);
          expect(result.events.findLast(e => e.type === 'drop'), label).toEqual({
            type: 'drop', trusted: true, prevented: true, effect,
          });
        };
        const expectNativeDrop = (result, label) => {
          expect(result.tabs, label).toBe(0);
          expect(result.events.findLast(e => e.type === 'drop'), label).toMatchObject({
            type: 'drop', trusted: true, prevented: false,
          });
        };
        const centerOf = async selector => {
          await page.locator(selector).scrollIntoViewIfNeeded();
          const box = await page.locator(selector).boundingBox();
          return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
        };
        // Pure file drops over non-file-input targets open no tab.
        const pureFile = { items: [], files: [samplePath], dragOperationsMask: 1 };
        for (const id of ['plain', 'text', 'area', 'select', 'markdown']) {
          expectGuardedDragOver(await dragAt(await centerOf(`[data-testid="${id}"]`), pureFile), id);
        }
        // Native `<input type="file">` selects the file.
        expectNativeDrop(await dragAt(await centerOf('[data-testid="file"]'), pureFile), 'file');
        expect(await page.evaluate(() => [...probeDrops.at('file').files].map(f => f.name))).toEqual(['sample.txt']);
        // A foreign span appended to ordinary Exact text, with a closed-shadow file input, selects the file, though it
        // carries `data-exiting` as UI libraries write it.
        const shadowPoint = await page.evaluate(() => {
          const span = document.createElement('span');
          span.id = 'foreign-shadow-host';
          span.setAttribute('data-exiting', '');
          probeDrops.at('plain').append(span);
          const input = document.createElement('input');
          input.type = 'file';
          span.attachShadow({ mode: 'closed' }).append(input);
          window.__foreignShadowInput = input;
          span.scrollIntoView();
          const r = input.getBoundingClientRect();
          return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
        });
        expectNativeDrop(await dragAt(shadowPoint, { items: [], files: [pngPath], dragOperationsMask: 1 }), 'foreign-shadow');
        expect(await page.evaluate(() => [...window.__foreignShadowInput.files].map(f => f.name))).toEqual(['untagged.png']);
        // Running inspector `tree` assigns a view ID to the foreign span without making the drop guard claim it.
        await page.evaluate(() => (globalThis.exact?.agentSettled ?? globalThis.exact?.agent)?.({ op: 'tree' }));
        expectNativeDrop(await dragAt(shadowPoint, { items: [], files: [samplePath], dragOperationsMask: 1 }), 'foreign-shadow-after-tree');
        expect(await page.evaluate(() => [...window.__foreignShadowInput.files].map(f => f.name))).toEqual(['sample.txt']);
        // Mixed `Files` + `text/html` inserts into both foreign and Exact `contenteditable` targets, while empty `text/html` cancels at drop.
        await page.evaluate(() => {
          const foreign = document.createElement('span');
          foreign.id = 'foreign-editable';
          foreign.contentEditable = 'true';
          foreign.style.cssText = 'display:inline-block;width:160px;height:28px;border:1px solid #000';
          probeDrops.at('plain').append(foreign);
          const exactEditable = probeDrops.at('mutable');
          exactEditable.contentEditable = 'true';
          exactEditable.style.cssText += ';width:160px;height:28px';
        });
        const emptyHtml = { items: [{ mimeType: 'text/html', data: '' }], files: [pngPath], dragOperationsMask: 1 };
        expectGuardedDrop(await dragAt(await centerOf('[data-testid="mutable"]'), emptyHtml), 'mutable empty html');
        const mixedHtml = { items: [{ mimeType: 'text/html', data: '<b>dropped</b>' }], files: [samplePath], dragOperationsMask: 1 };
        expectNativeDrop(await dragAt(await centerOf('#foreign-editable'), mixedHtml), 'foreign-editable');
        expectNativeDrop(await dragAt(await centerOf('[data-testid="mutable"]'), mixedHtml), 'mutable');
        expectNativeDrop(await dragAt(await centerOf('[data-testid="markdown"]'), mixedHtml), 'markdown html');
        expect(await page.evaluate(() => ({
          foreign: document.getElementById('foreign-editable').innerHTML,
          exact: probeDrops.at('mutable').innerHTML,
        }))).toEqual({ foreign: '<b>dropped</b>', exact: '<b>dropped</b>' });
        // Exact inline SVG inside `contenteditable` resolves editability from its nearest HTML ancestor while respecting `contenteditable="false"`.
        await page.evaluate(() => {
          probeDrops.at('svg-editable').contentEditable = 'true';
          probeDrops.at('svg-noneditable').contentEditable = 'false';
        });
        const svgPlain = { items: [{ mimeType: 'text/plain', data: 'svg-drop' }], files: [pngPath], dragOperationsMask: 1 };
        expectNativeDrop(await dragAt(await centerOf('[data-testid="editable-svg-rect"]'), svgPlain), 'editable-svg');
        expect(await page.evaluate(() => probeDrops.at('svg-editable').textContent)).toContain('svg-drop');
        expectGuardedDragOver(await dragAt(await centerOf('[data-testid="noneditable-svg-rect"]'), svgPlain), 'noneditable-svg');
        // A file drag advertising empty `text/plain` cancels at drop without opening a tab; a non-empty caption still inserts.
        const emptyPlain = { items: [{ mimeType: 'text/plain', data: '' }], files: [pngPath], dragOperationsMask: 1 };
        expectGuardedDrop(await dragAt(await centerOf('[data-testid="text"]'), emptyPlain), 'text empty plain');
        expectGuardedDrop(await dragAt(await centerOf('[data-testid="area"]'), emptyPlain), 'area empty plain');
        expect(await page.evaluate(() => [probeDrops.at('text').value, probeDrops.at('area').value])).toEqual(['', '']);
        const mixedPlain = { items: [{ mimeType: 'text/plain', data: 'dropped-text' }], files: [pngPath], dragOperationsMask: 1 };
        expectNativeDrop(await dragAt(await centerOf('[data-testid="text"]'), mixedPlain), 'text caption');
        expectNativeDrop(await dragAt(await centerOf('[data-testid="area"]'), mixedPlain), 'area caption');
        expectNativeDrop(await dragAt(await centerOf('[data-testid="markdown"]'), mixedPlain), 'markdown caption');
        expect(await page.evaluate(() => [probeDrops.at('text').value, probeDrops.at('area').value, probeDrops.at('markdown').value]))
          .toEqual(['dropped-text', 'dropped-text', expect.stringContaining('dropped-text')]);
        // The same inside a zone whose `dropAccept` refuses the text file and so leaves the drop to the field.
        const refusedEmpty = { items: [{ mimeType: 'text/plain', data: '' }], files: [samplePath], dragOperationsMask: 1 };
        const refusedCaption = { items: [{ mimeType: 'text/plain', data: 'zone-caption' }], files: [samplePath], dragOperationsMask: 1 };
        // The guard leaves the effect of a drop over a zone to the zone.
        expectGuardedDrop(await dragAt(await centerOf('[data-testid="picky-field"]'), refusedEmpty), 'picky field empty plain', 'copy');
        expectNativeDrop(await dragAt(await centerOf('[data-testid="picky-field"]'), refusedCaption), 'picky field caption');
        expect(await page.evaluate(() => probeDrops.at('picky-field').value)).toBe('zone-caption');
        // A page listener that stops `dragover` before the drop owner hears it leaves a file over a zone to the guard.
        await page.evaluate(() => {
          window.__stopOver = e => e.stopPropagation();
          window.addEventListener('dragover', window.__stopOver, true);
        });
        const stopped = await dragAt(await centerOf('[data-testid="sealing"]'), pureFile);
        await page.evaluate(() => window.removeEventListener('dragover', window.__stopOver, true));
        expect(stopped.tabs).toBe(0);
      } finally {
        await browserCdp.detach().catch(() => {});
        await browser.close();
      }
    }, 45_000);
  }
});

engineTest.chromium('wasm batches with multiple hold ops keep declaration parents for surviving movers', async () => {
  const applySource = glueDeclarations(wasmSource, [
    'viewFor', 'holder', 'portalHolder', 'refocus', 'move',
    'holdMovers', 'settleMovers', 'headOp', 'headTitle', 'headAddress', 'apply',
  ]);
  const dragSource = readFileSync(resolve(root, 'host/web/drag-input.js'), 'utf8');
  const domSource = readFileSync(resolve(root, 'host/web/dom-intrinsics.js'), 'utf8');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/drag-input.js') return new Response(dragSource, { headers: { 'Content-Type': 'text/javascript' } });
    if (path === '/dom-intrinsics.js') return new Response(domSource, { headers: { 'Content-Type': 'text/javascript' } });
    return new Response(`<!doctype html><div id="exact-root"></div><script type="module">
      import { guardFileDrops } from '/drag-input.js';
      globalThis.exact = {};
      const root = document.getElementById('exact-root');
      const views = new Map(), retiredViews = new Set(), host = { inputReady: true, inputHandlers: { arrive() {} } };
      const presence = {}, followedScrolls = new Map(), pendingScrolls = new Map();
      const lists = new Map(), arrange = { destroy() {} }, motion = { destroy() {} }, pieces = { canvas2d() {} };
      const collections = { commit() {}, restyled() {}, jump() {} };
      const navigation = { project() {} }, messageFrames = new WeakMap(), messageViews = new Set();
      const agentKeepsStore = false, agentMode = false, pendingStore = { flush() {} };
      const log = () => {}, prepareContexts = () => {}, pageSaid = () => [null, null, null];
      const refreshSymbols = () => {}, syncLists = () => {}, focusAutofocus = () => {}, positionContexts = () => {};
      const markScrollDocument = () => {}, listView = () => {}, noteFit = () => {}, noteSymbolEffect = () => {};
      const settleValue = () => {}, forgetList = () => {}, followScroll = () => {}, dropSurface = () => {};
      const sheetLeaves = () => false, dismissalLeaves = () => false, rootStop = () => {}, loadLiveTime = () => {}, nativeCreate = () => {}, syncViewportFit = () => {};
      const applyProps = (el, set) => {
        for (const [k, v] of Object.entries(set ?? {})) {
          if (k === 'data-hatch' && (!host.hatchWords || host.hatchWords.includes(v))) el.$exactHatch = true;
          el.setAttribute(k, v);
        }
      };
      const attach = (el, id) => { el.dataset.view = String(id); };
      const declare = (el, parent) => { el.exactPortalParent = parent; };
      const errors = [];
      console.error = (...args) => errors.push(args.join(' '));
      ${applySource}
      const isDropView = el => views.get(Number(el.dataset?.view)) === el || retiredViews.has(el) || !!el.exactNative;
      guardFileDrops(root, isDropView, () => true, node => node.exactPortalParent, () => host.hatchWords);
      apply({
        hatchWords: ['drop-receiver'],
        ops: [
          { op: 'create', id: 1, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 10, tag: 'div', props: { 'data-hatch': 'drop-receiver' }, css: '', handlers: [] },
          { op: 'create', id: 11, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 12, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 20, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 21, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 22, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'create', id: 23, tag: 'div', props: {}, css: '', handlers: [] },
          { op: 'children', id: 1, ids: [10, 11, 12] },
          { op: 'roots', ids: [1] },
        ],
      });
      // One batch with two hold ops: mover 20 declared under hatch 10, mover 22 held then destroyed,
      // mover 23 declared under hatch 10 then returned home (null) by the second hold, mover 21 under plain 11.
      apply({
        ops: [
          { op: 'hold', movers: [[20, 12, 10], [22, 12, 10], [23, 12, 10]] },
          { op: 'hold', movers: [[21, 12, 11], [23, 11, null]] },
          { op: 'destroy', id: 22 },
          { op: 'children', id: 12, ids: [20, 21] },
          { op: 'children', id: 11, ids: [23] },
        ],
      });
      const send = id => {
        const dt = new DataTransfer();
        dt.items.add(new File(['hi'], 'a.txt', { type: 'text/plain' }));
        Object.defineProperty(dt, 'effectAllowed', { value: 'all' });
        Object.defineProperty(dt, 'dropEffect', { writable: true, value: 'move' });
        const ev = new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true, composed: true });
        views.get(id).dispatchEvent(ev);
        return [ev.defaultPrevented, dt.dropEffect];
      };
      window.__result = {
        errors,
        moverA: send(20),
        moverB: send(21),
        moverD: send(23),
        parents: [views.get(20).exactPortalParent === views.get(10), views.get(21).exactPortalParent === views.get(11), views.get(23).exactPortalParent === null],
      };
    </script>`, { headers: { 'Content-Type': 'text/html' } });
  } });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    const pageErrors = [];
    page.on('pageerror', err => pageErrors.push(String(err)));
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.__result != null);
    expect(pageErrors).toEqual([]);
    expect(await page.evaluate(() => window.__result)).toEqual({
      errors: [],
      moverA: [false, 'move'],
      moverB: [true, 'none'],
      moverD: [true, 'none'],
      parents: [true, true, true],
    });
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 30_000);

engineTest.chromium('inline SVG editability respects plaintext-only foreignObject and shadow boundaries, and wasm markdown replacement keeps exactPortalParent', async () => {
  const syncSource = glueDeclarations(wasmSource, ['syncMarkup']);
  const dragSource = readFileSync(resolve(root, 'host/web/drag-input.js'), 'utf8');
  const domSource = readFileSync(resolve(root, 'host/web/dom-intrinsics.js'), 'utf8');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/drag-input.js') return new Response(dragSource, { headers: { 'Content-Type': 'text/javascript' } });
    if (path === '/dom-intrinsics.js') return new Response(domSource, { headers: { 'Content-Type': 'text/javascript' } });
    return new Response(`<!doctype html><div id="exact-root"></div><script type="module">
      import { guardFileDrops } from '/drag-input.js';
      const root = document.getElementById('exact-root');
      const views = new Map(), retiredViews = new Set(), markupPending = new WeakSet(), composing = new WeakSet();
      const host = { hatchWords: ['drop-receiver'] };
      const moduleReady = Promise.resolve();
      const loadDecorations = () => {};
      let runReplace;
      const install = (textarea, opts) => {
        const editor = document.createElement('div');
        editor.className = 'exact-markdown-editor';
        editor.exactMarkup = {
          sync() {
            const native = document.createElement('textarea');
            opts.replace(native);
            editor.replaceWith(native);
          },
        };
        textarea.replaceWith(editor);
        opts.replace(editor);
        runReplace = () => editor.exactMarkup.sync();
      };
      const loadAfterPaint = () => Promise.resolve(install);
      const attach = (el, id, handlers) => { el.dataset.view = String(id); el.exactHandlers = handlers; };
      const declare = (el, parent) => { el.exactPortalParent = parent; };
      const send = () => {}, writeIn = () => 0, now = () => 0;
      ${syncSource}
      const isDropView = el => views.get(Number(el.dataset?.view)) === el || retiredViews.has(el) || !!el.exactNative;
      guardFileDrops(root, isDropView, () => true, node => node.exactPortalParent, () => host.hatchWords);
      const makeView = (id, tag, attrs = {}) => {
        const el = document.createElement(tag);
        for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
        attach(el, id, []);
        views.set(id, el);
        return el;
      };
      const hatch = makeView(1, 'div', { 'data-hatch': 'drop-receiver' });
      const plain = makeView(2, 'div');
      const dest = makeView(3, 'div');
      const mdHatch = makeView(4, 'textarea', { markup: 'markdown' });
      const mdPlain = makeView(5, 'textarea', { markup: 'markdown' });
      declare(mdHatch, hatch);
      declare(mdPlain, plain);
      dest.append(mdHatch, mdPlain);
      root.append(hatch, plain, dest);

      const sendDrop = (target, extras = {}) => {
        const dt = new DataTransfer();
        dt.items.add(new File(['hi'], 'a.txt', { type: 'text/plain' }));
        for (const [mime, text] of Object.entries(extras)) dt.setData(mime, text);
        Object.defineProperty(dt, 'effectAllowed', { value: 'all' });
        Object.defineProperty(dt, 'dropEffect', { writable: true, value: 'move' });
        const ev = new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true, composed: true });
        target.dispatchEvent(ev);
        return ev.defaultPrevented;
      };

      const beforeHatch = sendDrop(views.get(4));
      const beforePlain = sendDrop(views.get(5));
      syncMarkup(mdHatch);
      await new Promise(r => setTimeout(r, 0));
      const afterFirstHatch = [sendDrop(views.get(4)), views.get(4).localName, views.get(4).exactPortalParent === hatch];
      runReplace();
      const afterSecondHatch = [sendDrop(views.get(4)), views.get(4).localName, views.get(4).exactPortalParent === hatch];
      syncMarkup(mdPlain);
      await new Promise(r => setTimeout(r, 0));
      const afterFirstPlain = [sendDrop(views.get(5)), views.get(5).exactPortalParent === plain];
      runReplace();
      const afterSecondPlain = [sendDrop(views.get(5)), views.get(5).exactPortalParent === plain];

      // Plaintext-only inline SVG + Shadow DOM boundary inside contenteditable (with Exact views so editingKind runs).
      const ns = 'http://www.w3.org/2000/svg';
      const pt = makeView(6, 'div', { contenteditable: 'plaintext-only' });
      const svg = document.createElementNS(ns, 'svg');
      const rect = document.createElementNS(ns, 'rect');
      attach(rect, 7, []); views.set(7, rect);
      svg.append(rect); pt.append(svg);
      const rich = makeView(8, 'div', { contenteditable: 'true' });
      const shadowHost = makeView(9, 'div');
      const sr = shadowHost.attachShadow({ mode: 'open' });
      const shadowSvg = document.createElementNS(ns, 'svg');
      const shadowRect = document.createElementNS(ns, 'rect');
      attach(shadowRect, 10, []); views.set(10, shadowRect);
      shadowSvg.append(shadowRect); sr.append(shadowSvg); rich.append(shadowHost);
      root.append(pt, rich);
      const plainHtmlOnly = sendDrop(rect, { 'text/html': '<b>x</b>' });
      const plainText = sendDrop(rect, { 'text/plain': 'x' });
      const shadowBlocked = sendDrop(shadowRect, { 'text/plain': 'x' });
      window.__result = {
        beforeHatch, beforePlain, afterFirstHatch, afterSecondHatch, afterFirstPlain, afterSecondPlain,
        plainHtmlOnly, plainText, shadowBlocked,
      };
    </script>`, { headers: { 'Content-Type': 'text/html' } });
  } });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    const pageErrors = [];
    page.on('pageerror', e => pageErrors.push(String(e)));
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.__result != null || window.__err != null, null, { timeout: 5000 });
    expect(pageErrors).toEqual([]);
    expect(await page.evaluate(() => window.__result)).toEqual({
      beforeHatch: false,
      beforePlain: true,
      afterFirstHatch: [false, 'div', true],
      afterSecondHatch: [false, 'textarea', true],
      afterFirstPlain: [true, true],
      afterSecondPlain: [true, true],
      plainHtmlOnly: true,
      plainText: false,
      shadowBlocked: true,
    });
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 30_000);

test('a picker-only production JS bundle omits the file drop guard', async () => {
  const picker = mkdtempSync(resolve(root, 'target/drop-guard-picker-'));
  try {
    writeFileSync(resolve(picker, 'app.json'), JSON.stringify({
      name: 'Picker Only', app: { id: 'com.exact.pickeronly', name: 'Picker Only' }, host: { web: {} },
    }));
    writeFileSync(resolve(picker, 'app.contract'), `component PickerOnly
  state picked = 0
  action onPick(files: Picked[])
    picked = files.length
  view
    column
      input type="file" change=onPick aria-label="Pick"
      text \`\${picked}\`
`);
    const out = resolve(picker, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', picker, '--out', out, '--production', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: picker, EXACT_UPDATE_TRUST: 'production' }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const entry = readdirSync(out).find(f => /^app-.*\.js$/.test(f));
    expect(entry).toBeDefined();
    const code = readFileSync(resolve(out, entry), 'utf8');
    expect(code).not.toContain('exactFlowOriginal');
    expect(code).not.toContain('$exactHatch');
    expect(code).not.toContain('data-hatch');
    expect(code).not.toContain('data-exact-zoom');
    expect(code).not.toContain('data-gpu-refusal');
  } finally { rmSync(picker, { recursive: true, force: true }); }
}, 60_000);

test('a document with no window, such as the JS differential runner renders into, mounts a drop zone without the guard', () => {
  const document = createDocument();
  Object.defineProperty(document.root, 'ownerDocument', { value: document });
  expect(document.defaultView).toBeUndefined();
  const retire = guardFileDrops(document.root, () => true, () => true, () => null, () => null);
  retire();
});

engineTest.chromium('forged helper attributes and DOM-clobbering markup do not mislead the drop guard or drag crossings', async () => {
  const webDir = resolve(root, 'host/web');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const name = new URL(req.url).pathname.slice(1);
    if (!name) {
      return new Response(`<!doctype html>
        <img name="body" alt="">
        <img name="elementFromPoint" alt="">
        <div id="exact-root"></div>
        <script type="module">
          import { HOST_HELPER } from '/dom-intrinsics.js';
          import { guardFileDrops } from '/drag-input.js';
          globalThis.exact = {};
          await import('/documents-glue.js');
          const root = document.getElementById('exact-root');
          const views = new Set();
          const markView = el => { views.add(el); return el; };
          const list = markView(document.createElement('div'));
          list.setAttribute('data-exact-list', '');
          const realWrap = document.createElement('div');
          realWrap.setAttribute('data-exact-list-item', '');
          const realRow = markView(document.createElement('div'));
          realWrap.append(realRow);
          list.append(realWrap);

          const realHelper = document.createElement('div');
          realHelper[HOST_HELPER] = true;
          const realHelperChild = document.createElement('p');
          realHelper.append(realHelperChild);

          const forgedAttrs = ['data-exact-list-item', 'data-flow-fragment', 'data-gpu-refusal', 'data-exact-zoom-layer'];
          const forged = forgedAttrs.map(attr => {
            const host = document.createElement('div');
            host.setAttribute(attr, '');
            const sr = host.attachShadow({ mode: 'closed' });
            const input = document.createElement('input');
            input.type = 'file';
            sr.append(input);
            return [attr, host, input];
          });
          // Foreign element with data-exact-list-item injected directly inside a real Exact list.
          const forgedInList = document.createElement('div');
          forgedInList.setAttribute('data-exact-list-item', '');
          const listShadow = forgedInList.attachShadow({ mode: 'closed' });
          const listShadowFile = document.createElement('input');
          listShadowFile.type = 'file';
          listShadow.append(listShadowFile);
          list.append(forgedInList);

          // DOM clobbering form inside a drop zone with dragenter/dragleave.
          const zone = markView(document.createElement('div'));
          zone.style.cssText = 'width:120px;height:80px';
          const clobberForm = document.createElement('form');
          clobberForm.style.cssText = 'width:100px;height:60px';
          for (const prop of ['parentNode', 'parentElement', 'hasAttribute', 'getAttribute', 'isConnected', 'closest', 'contains', 'nodeType', 'localName']) {
            const inp = document.createElement('input');
            inp.name = prop;
            clobberForm.append(inp);
          }
          const inner = document.createElement('span');
          inner.style.cssText = 'display:inline-block;width:40px;height:40px';
          clobberForm.append(inner);
          zone.append(clobberForm);

          let entered = 0, left = 0;
          zone.exactDrop = { allowed: () => true, capture: () => [0, 0] };
          globalThis.exact.documents.registerDrop(zone);
          globalThis.exact.documents.hearDrags(zone, 'dragenter', () => true, () => { entered++; }, () => [0, 0]);
          globalThis.exact.documents.hearDrags(zone, 'dragleave', () => true, () => { left++; }, () => [0, 0]);

          root.append(list, realHelper, zone, ...forged.map(([, h]) => h));
          guardFileDrops(root, el => views.has(el), () => true, () => null, () => null);

          const sendFile = (el, type = 'dragover') => {
            const dt = new DataTransfer();
            dt.items.add(new File(['hi'], 'a.txt', { type: 'text/plain' }));
            Object.defineProperty(dt, 'effectAllowed', { value: 'all' });
            Object.defineProperty(dt, 'dropEffect', { writable: true, value: 'move' });
            const ev = new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true, composed: true });
            el.dispatchEvent(ev);
            return [ev.defaultPrevented, dt.dropEffect];
          };

          // Verify document.body and document.elementFromPoint really are clobbered by <img name=...>.
          const clobbered = [document.body?.localName, document.elementFromPoint?.localName, clobberForm.parentNode?.localName];
          const forgedResults = Object.fromEntries(forged.map(([attr, , inp]) => [attr, sendFile(inp, 'drop')]));
          const forgedInListResult = sendFile(listShadowFile, 'drop');
          const realResults = {
            wrap: sendFile(realWrap, 'drop'),
            helper: sendFile(realHelper, 'drop'),
            helperChild: sendFile(realHelperChild, 'drop'),
            pageBg: sendFile(document.documentElement, 'drop'),
          };
          sendFile(inner, 'dragenter');
          sendFile(inner, 'dragleave');
          window.__result = { clobbered, forgedResults, forgedInListResult, realResults, entered, left };
        </script>`, { headers: { 'Content-Type': 'text/html' } });
    }
    const file = resolve(webDir, name);
    if (!existsSync(file)) return new Response('not found', { status: 404 });
    return new Response(Bun.file(file), { headers: { 'Content-Type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.__result != null);
    expect(errors).toEqual([]);
    const r = await page.evaluate(() => window.__result);
    expect(r.clobbered).toEqual(['img', 'img', 'input']);
    expect(r.forgedResults).toEqual({
      'data-exact-list-item': [false, 'move'],
      'data-flow-fragment': [false, 'move'],
      'data-gpu-refusal': [false, 'move'],
      'data-exact-zoom-layer': [false, 'move'],
    });
    expect(r.forgedInListResult).toEqual([false, 'move']);
    expect(r.realResults).toEqual({
      wrap: [true, 'none'],
      helper: [true, 'none'],
      helperChild: [true, 'none'],
      pageBg: [true, 'none'],
    });
    expect([r.entered, r.left]).toEqual([1, 1]);
  } finally {
    await browser.close();
    server.stop(true);
  }
}, 30_000);

engineTest.chromium('dropping a file on a Markdown textarea with drop=handler calls the handler after editor replacement', async () => {
  const mdDir = mkdtempSync(resolve(root, 'target/drop-guard-md-'));
  let srv, browser;
  try {
    writeFileSync(resolve(mdDir, 'app.json'), JSON.stringify({
      name: 'Markdown Drop', app: { id: 'com.exact.mddrop', name: 'Markdown Drop' }, host: { web: {} },
    }));
    writeFileSync(resolve(mdDir, 'app.contract'), `component MarkdownDrop
  state drops = 0
  state names = ""
  state enters = 0
  action onEnter(e: DragEvent)
    enters = enters + 1
  action onDrop(e: DragEvent)
    drops = drops + 1
    names = match e.files.at(0) { case some(f) => f.name, case none => "" }
  view
    column padding=8 gap=8
      textarea value="**Notes**" markup="markdown" drop=onDrop dragenter=onEnter aria-label="Editor" testId="md-drop" width=240 height=120
      text \`\${enters}:\${drops}:\${names}\` testId="out"
`);
    const dist = resolve(mdDir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', mdDir, '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: mdDir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const mime = p => p.endsWith('.html') ? 'text/html' : p.endsWith('.css') ? 'text/css' : p.endsWith('.wasm') ? 'application/wasm' : 'text/javascript';
    srv = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const p = new URL(req.url).pathname.slice(1) || 'index.html';
      const f = resolve(dist, p);
      return existsSync(f) ? new Response(Bun.file(f), { headers: { 'Content-Type': mime(p) } }) : new Response('not found', { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', err => errors.push(String(err)));
    await page.goto(srv.url.href);
    await page.waitForFunction(() => document.querySelector('.exact-markdown-editor[data-testid="md-drop"]') != null);
    await page.evaluate(() => {
      const editor = document.querySelector('.exact-markdown-editor[data-testid="md-drop"]');
      const target = editor.querySelector('.md-line') ?? editor;
      const send = type => {
        const dt = new DataTransfer();
        dt.items.add(new File(['hello'], 'note.txt', { type: 'text/plain' }));
        Object.defineProperty(dt, 'effectAllowed', { value: 'all' });
        Object.defineProperty(dt, 'dropEffect', { writable: true, value: 'move' });
        const ev = new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true, composed: true, clientX: 40, clientY: 40 });
        target.dispatchEvent(ev);
      };
      send('dragenter');
      send('dragover');
      send('drop');
    });
    await page.waitForFunction(() => document.querySelector('[data-testid="out"]')?.textContent === '1:1:note.txt');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    srv?.stop(true);
    rmSync(mdDir, { recursive: true, force: true });
  }
}, 45_000);
