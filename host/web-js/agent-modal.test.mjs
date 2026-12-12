import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { afterAll, test, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { webCompiler } from './module.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests, need } from '../../scripts/coverage.mjs';

const exitSheet = `keyframes fade
  from opacity=1
  to opacity=0
component Sheet
  state calls = 0
  state draft = ""
  state note = "plain **bold** plain"
  state cancels = 0
  state arm = 0
  state tasks = 0
  state focuses = 0
  state selects = 0
  state order = ""
  state shown = true
  state shownExiting = false
  state exitingCancels = 0
  state liveClicks = 0
  state showBranch = false
  state reveal = false
  task dueTask when arm > 0 key=arm
    change(duePrevent)
  action present
    showModal("sheet")
  action dismiss
    close("sheet")
  action edit(value: string)
    draft = value
  action armDue
    arm = arm + 1
  action armProbe
    reveal = true
  action keyProbe(k: string)
    if k == "F2"
      showBranch = true
  action duePrevent
    tasks = tasks + 1
    preventDefault()
  action cancel
    cancels = cancels + 1
    order = \`\${order}d,\`
    if draft != ""
      preventDefault()
    else if reveal
      showBranch = true
    else if selects > 1
      note = "plain"
    else
      focus("stay")
      setSelectionRange("md", 8, 12)
  action fileCancelled
    order = \`\${order}f,\`
    if draft == "drop"
      shown = false
  action focused
    focuses = focuses + 1
    preventDefault()
  action selected(selection: MarkdownSelection)
    selects = selects + 1
    preventDefault()
  action closed
    calls = calls + 1
  action openExiting
    shownExiting = true
    showModal("exiting-sheet")
  action dropExiting
    shownExiting = false
  action exitingCancel
    exitingCancels = exitingCancels + 1
    preventDefault()
  action hitLive
    liveClicks = liveClicks + 1
  view
    column
      button "Open" id="launch" press=present
      button "Open exiting" id="open-exiting" press=openExiting
      button "Live" id="live-btn" press=hitLive
      text \`\${exitingCancels}:\${liveClicks}\` id="exiting-counts"
      text \`Closed \${calls}\` id="status"
      text \`Cancel \${cancels}\` id="cancels"
      text \`\${tasks}:\${focuses}:\${selects}:\${order}\` id="side"
      if showBranch
        OwnedProbe()
      if shown
        dialog id="sheet" closedby="any" cancel=cancel close=closed animation="fade 100ms reverse both" -exact-exit-animation="fade 10s linear both"
          input id="draft" aria-label="Draft" value=draft input=edit
          textarea id="md" markup="markdown" aria-label="Note" value=note select=selected
          input type="file" id="file" cancel=fileCancelled
          button "Close" id="dismiss" press=dismiss
          button "Close by command" id="command" command="close" commandfor="sheet"
          button "Stay open" id="stay" press=present focus=focused key=keyProbe
          button "Arm due" id="arm" press=armDue
          button "Arm probe" id="arm-probe" press=armProbe
      if shownExiting
        column id="exiting-wrap" -exact-exit-animation="fade 10s linear both"
          dialog id="exiting-sheet" cancel=exitingCancel
            button "Drop ancestor" id="drop-exiting" press=dropExiting
      dialog id="positioned" position="absolute"
component OwnedProbe
  state ticks = 0
  task due when true key=1
    change(tick)
  action tick
    ticks = ticks + 1
  view
    box id="probe"
`;

const renderedSheet = `keyframes fade
  from opacity=1
  to opacity=0
keyframes enter
  from opacity=0
  to opacity=1
style Slides
  ::view-transition-new
    animation="fade 300ms linear both"
routes nav
  tab home "/" render=build
    detail "/detail" render=build
component RenderedSheet
  state dirty = true
  state noExitDirty = false
  state cancels = 0
  state countOnly = 0
  state blurs = 0
  state closes = 0
  state reopens = 0
  state reopenVeto = false
  action onCancel
    cancels = cancels + 1
    if dirty
      preventDefault()
    else
      startViewTransition()
  action markNoExitDirty
    noExitDirty = true
  action markDirty
    dirty = true
  action onReopenCancel
    reopens = reopens + 1
    focus("reopen-field")
    if reopenVeto
      preventDefault()
  action onNoExitCancel
    cancels = cancels + 1
    if noExitDirty
      preventDefault()
  action onCountOnly
    countOnly = countOnly + 1
  action clean
    dirty = false
  action explicitClose(id: string)
    close(id)
  action goDetail
    nav = push(nav, "/detail")
  action onBlur
    blurs = blurs + 1
    preventDefault()
  action onClose
    closes = closes + 1
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\`
            button "Open" id="open" command="show-modal" commandfor=\`sheet-\${e.id}\`
            button "Open count" id="open-count" command="show-modal" commandfor=\`count-sheet-\${e.id}\`
            button "Open plain" id="open-plain" command="show-modal" commandfor=\`plain-exit-\${e.id}\`
            button "Open no exit" id="open-no-exit" command="show-modal" commandfor=\`no-exit-\${e.id}\`
            button "Mark no exit" id="mark-no-exit" press=markNoExitDirty
            button "Mark dirty" id="mark-dirty" press=markDirty
            button "Open reopen" id="open-reopen" command="show-modal" commandfor=\`reopen-sheet-\${e.id}\`
            text \`\${reopens}\` id="reopens"
            button "Explicit close" id="explicit-close" press=explicitClose(\`sheet-\${e.id}\`)
            text \`\${cancels}:\${blurs}:\${closes}\` id="counts"
            dialog id=\`sheet-\${e.id}\` testId="sheet" closedby="any" cancel=onCancel close=onClose animation="enter 10s linear both" -exact-exit-animation="fade 10s linear both"
              button "Close" id="close" command="close" commandfor=\`sheet-\${e.id}\`
              button "Clean" id="clean" press=clean
              button "Go" id="go" press=goDetail
              input id="field" blur=onBlur
            dialog id=\`count-sheet-\${e.id}\` testId="count-sheet" closedby="any" cancel=onCountOnly close=onClose -exact-exit-animation="fade 10s linear both"
              text "Count only"
            dialog id=\`plain-exit-\${e.id}\` testId="plain-exit" closedby="any" close=onClose -exact-exit-animation="fade 10s linear both"
              text "Plain exit"
            dialog id=\`no-exit-\${e.id}\` testId="no-exit" closedby="any" cancel=onNoExitCancel close=onClose
              text "No exit"
            dialog id=\`reopen-sheet-\${e.id}\` testId="reopen-sheet" closedby="any" cancel=onReopenCancel -exact-exit-animation="fade 10s linear both"
              button "Stay" id="reopen-stay"
              input id="reopen-field"
        else
          column navigationKey=\`\${e.id}\` class=Slides
            text "Detail"
`;

const cancelOracle = `<!doctype html><meta charset="utf-8"><button id="launch">Open</button><div id="status">Closed 0</div><div id="cancels">Cancel 0</div><dialog id="sheet" closedby="any"><input id="draft" aria-label="Draft"><button id="dismiss">Close</button></dialog><script>
const sheet = document.getElementById('sheet'), draft = document.getElementById('draft');
let calls = 0, cancels = 0;
document.getElementById('launch').onclick = () => sheet.showModal();
document.getElementById('dismiss').onclick = () => sheet.close();
sheet.addEventListener('cancel', e => { document.getElementById('cancels').textContent = 'Cancel ' + (++cancels); if (draft.value !== '') e.preventDefault(); });
sheet.addEventListener('close', () => { document.getElementById('status').textContent = 'Closed ' + (++calls); });
</script>`;

const fixtures = new Map();
const chromeTest = need('chrome', chromium().unavailable);
afterAll(async () => {
  for (const pending of fixtures.values()) {
    const fixture = await pending.catch(() => null);
    if (!fixture) continue;
    const { server, dir } = fixture;
    server.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
});

// Each test opens a fresh browser session on its fixture.
function fixture(kind) {
  if (!fixtures.has(kind)) fixtures.set(kind, buildFixture(kind));
  return fixtures.get(kind);
}

async function buildFixture(kind) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = realpathSync(resolve(import.meta.dir, '../..'));
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/modal-agent-test-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Modal Agent Test', app: { id: 'test.modal-agent', name: 'Modal Agent Test' }, host: { web: {} }, file_handlers: [{ action: '/', accept: { 'text/plain': ['.txt'] } }] }));
    writeFileSync(resolve(dir, 'app.contract'), kind === 'exit' ? exitSheet : kind === 'rendered' ? renderedSheet : kind === 'busy' ? `component BusyModal
  state spinning = true
  action stop
    spinning = false
  view
    column
      button "Stop" press=stop testId="stop"
      if spinning
        progress aria-label="Loading page" testId="spin"
      dialog id="modal"
        progress aria-label="Loading dialog"
` : `component ModalAgent
  state blocked = false
  state presses = 0
  state panned = 0
  state drops = 0
  state downs = 0
  state ups = 0
  state moves = 0
  state wheels = 0
  state editing = false
  action drop
    drops = drops + 1
  action down
    downs = downs + 1
  action up
    ups = ups + 1
  action move
    moves = moves + 1
  action wheel
    wheels = wheels + 1
  action edit
    editing = true
  action block
    blocked = true
  action pick
    presses = presses + 1
  action pan(dx: number, dy: number)
    panned = panned + dx
  view
    column inert=blocked testId="ancestor"
      button "Open modal" commandfor="modal" command="show-modal" testId="open-modal"
      button "Outside" press=pick testId="outside"
      dialog id="modal" testId="modal"
        button "Block ancestor" press=block testId="block"
        button "Pick" press=pick pointerdown=down pointerup=up wheel=wheel contextPopover="menu" testId="inside"
        box drop=drop width=240 height=40 testId="drop"
        box pointermove=move width=240 height=40 testId="hover"
        button "Edit" press=edit testId="edit"
        if editing
          input autofocus=true testId="editor"
        box pan=pan touch-action="none" width=240 height=60 testId="panner"
        column inert=true
          button "Inert child" press=pick testId="inert-child"
        button "Open menu" popovertarget="menu" testId="open-menu"
${kind === 'reveal' ? `        box height=1200
        column inert=true
          button "Inert below" press=pick testId="inert-below"
        button "Below scrollport" press=pick testId="below"
` : ''}        column id="menu" popover="manual" testId="menu"
          button "Read menu" press=pick testId="read-menu"
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'modal-agent-test', '--out', dist, '--render', kind === 'rendered' ? 'js' : 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    let holdCss = null;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      if (holdCss && path.endsWith('.css')) await holdCss;
      if (path === '/oracle.html') return new Response(cancelOracle, { headers: { 'content-type': 'text/html' } });
      if (path.startsWith('/shared/')) return new Response(Bun.file(resolve(root, 'host/web', path.slice('/shared/'.length))));
      const file = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    return { dir, server, setHoldCss: p => { holdCss = p; } };
  } catch (error) {
    rmSync(dir, { recursive: true, force: true });
    throw error;
  }
}

chromeTest('clock settle names busy elements including a spinner in a closed dialog', async () => {
  const { server } = await fixture('busy');
  const browser = await open({ host: 'web', url: server.url.href });
  try {
    const busy = await browser.clock('settle');
    const { nodes } = await browser.tree();
    const spinner = nodes.find(node => node.props.accessibilityLabel === 'Loading dialog');
    expect(spinner.props.accessibilityBusy).toBe(true);
    const id = String(spinner.id);
    expect(busy).toMatchObject({ settled: false, reason: 'busy', busy: ['spin', id] });
    expect(busy.diagnostic).toContain(`aria-busy elements (spin, ${id})`);
    expect(busy.diagnostic).toContain('`aria-busy` marks an element as still loading');
    expect(busy.diagnostic).toContain('An indeterminate `progress` (no `value`) implies `aria-busy`');
    expect(busy.diagnostic).toContain('closed `dialog` keeps its content mounted');
    expect(busy.diagnostic).toContain('`layout <id>`');
    const { node } = await browser.layout(id);
    expect(node.props.accessibilityLabel).toBe('Loading dialog');
    expect(node.visible.hidden).toBe(true);

    await browser.tap('stop');
    expect(await browser.clock('settle')).toMatchObject({
      settled: false, reason: 'busy', busy: [id],
    });
  } finally {
    await browser.close();
  }
}, 30_000);

test.each(['tap', 'pan', 'reveal', 'pointer', 'hover', 'wheel', 'check', 'contextpopover', 'autofocus', 'drop'])('a modal escapes an inert ancestor for agent %s input', async input => {
  const { server } = await fixture(input === 'reveal' ? 'reveal' : 'modal');
  let browser;
  try {
    browser = await open({ host: 'web', url: server.url.href, size: [800, 800] });
    await browser.tap('open-modal');
    if (input === 'tap') await browser.tap('open-menu');
    await browser.tap('block');
    expect((await browser.state()).slots.blocked).toBe(true);
    if (input === 'reveal') {
      const scroll = () => browser.carrier.evaluate('document.querySelector("dialog").scrollTop');
      const before = await browser.layout('below');
      expect(before.node.space.viewport.y).toBeGreaterThan(800);
      expect(await scroll()).toBe(0);
      // The standalone default keeps its DOM-ancestry refusal; both agents supply inertAncestor.
      expect(await browser.carrier.evaluate(`(async () => {
        const { reveal } = await import('/shared/agent-input.js');
        return reveal(document.querySelector('[data-testid="below"]'), 0).scrolled;
      })()`)).toBe(false);
      expect(await scroll()).toBe(0);
      await expect(browser.tap('inert-below')).rejects.toThrow('hidden or inert');
      expect(await scroll()).toBe(0);
      const tapped = await browser.tap('below');
      expect(tapped.scrolled).toBeTruthy();
      expect(await scroll()).toBeGreaterThan(0);
      expect((await browser.state()).slots.presses).toBe(1);
    } else if (input === 'pointer') {
      await browser.tap('inside');
      expect((await browser.state()).slots).toMatchObject({ downs: 1, ups: 1, presses: 1 });
      await browser.carrier.evaluate(`(() => {
        const target = document.querySelector('[data-testid="inside"]'); target.inert = true;
        for (const type of ['pointerdown', 'pointerup']) target.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1 }));
      })()`);
      expect((await browser.state()).slots).toMatchObject({ downs: 1, ups: 1 });
    } else if (input === 'hover') {
      await browser.tap('hover', { hover: true });
      expect((await browser.state()).slots.moves).toBeGreaterThan(0);
    } else if (input === 'wheel') {
      await browser.tap('inside', { wheel: [0, 40] });
      expect((await browser.state()).slots.wheels).toBe(1);
      await browser.carrier.evaluate(`(() => {
        const target = document.querySelector('[data-testid="inside"]'); target.inert = true;
        target.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: 40 }));
      })()`);
      expect((await browser.state()).slots.wheels).toBe(1);
    } else if (input === 'check') {
      const tree = (await browser.tree()).nodes;
      const checked = (await browser.op({ op: 'check' })).items.map(item => item.id);
      expect(checked).toContain(tree.find(n => n.props.testId === 'inside').id);
      for (const id of ['outside', 'inert-child']) expect(checked).not.toContain(tree.find(n => n.props.testId === id).id);
      await browser.carrier.evaluate('document.querySelector("dialog").inert = true');
      expect((await browser.op({ op: 'check' })).items).toHaveLength(0);
    } else if (input === 'contextpopover') {
      await browser.tap('inside', { contextmenu: true });
      expect(await browser.carrier.evaluate('document.querySelector("[popover]").matches(":popover-open")')).toBe(true);
    } else if (input === 'autofocus') {
      await browser.tap('edit');
      expect(await browser.carrier.evaluate('document.activeElement.dataset.testid')).toBe('editor');
    } else if (input === 'drop') {
      expect(await browser.carrier.evaluate(`(() => {
        const target = document.querySelector('[data-testid="drop"]'), dataTransfer = new DataTransfer();
        // Script-created DataTransfers default to effectAllowed="none" (HTML §6.10.2).
        Object.defineProperty(dataTransfer, 'effectAllowed', { value: 'all' });
        dataTransfer.items.add(new File(['hello'], 'note.txt', { type: 'text/plain' }));
        return ['dragover', 'drop'].map(type => {
          const event = new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer });
          target.dispatchEvent(event); return event.defaultPrevented;
        });
      })()`)).toEqual([true, true]);
      await browser.clock('settle');
      expect((await browser.state()).slots.drops).toBe(1);
      // The inert drop zone declines (no copy effect, non-file drags uncancelled, drops stays 1) while the page drop guard cancels file navigation.
      expect(await browser.carrier.evaluate(`(() => {
        const target = document.querySelector('[data-testid="drop"]'), files = new DataTransfer(), text = new DataTransfer();
        Object.defineProperty(files, 'effectAllowed', { value: 'all' });
        Object.defineProperty(text, 'effectAllowed', { value: 'all' });
        target.inert = true; files.items.add(new File(['hello'], 'note.txt', { type: 'text/plain' }));
        text.setData('text/plain', 'hello');
        Object.defineProperty(files, 'dropEffect', { writable: true, value: 'move' });
        const run = dataTransfer => ['dragover', 'drop'].map(type => {
          const event = new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer });
          target.dispatchEvent(event); return [event.defaultPrevented, dataTransfer.dropEffect];
        });
        return { files: run(files), text: run(text).map(([prevented]) => prevented) };
      })()`)).toEqual({ files: [[true, 'none'], [true, 'none']], text: [false, false] });
      await browser.clock('settle');
      expect((await browser.state()).slots.drops).toBe(1);
    } else if (input === 'pan') {
      await browser.tap('panner', { drag: { dx: 40, dy: 0, over: 300 } });
      expect((await browser.state()).slots.panned).toBeGreaterThan(0);
    } else {
      await browser.tap('inside');
      await browser.tap('read-menu');
      expect((await browser.state()).slots.presses).toBe(2);
      for (const target of ['inside', 'read-menu']) expect((await browser.layout(target)).node.visible.inert).toBe(false);
      expect(await browser.carrier.evaluate('document.querySelector("dialog").matches(":modal") && document.querySelector("[popover]").matches(":popover-open")')).toBe(true);
      for (const target of ['outside', 'inert-child']) {
        expect((await browser.layout(target)).node.visible.inert).toBe(true);
        await expect(browser.tap(target)).rejects.toThrow('hidden or inert');
      }
      await browser.carrier.evaluate('document.querySelector("dialog").inert = true');
      expect((await browser.layout('inside')).node.visible.inert).toBe(true);
      await expect(browser.tap('inside')).rejects.toThrow('hidden or inert');
      expect((await browser.state()).slots.presses).toBe(2);
    }
  } finally {
    await browser?.close();
  }
}, 30000);


test('a dev checkpoint restores modal focus past inert ancestors, but not within inert content', async () => {
  const client = readFileSync(new URL('./dev.mjs', import.meta.url), 'utf8');
  const capture = ['capture'].map(name => client.match(new RegExp(`^const ${name}=.*;$`, 'm'))?.[0]);
  expect(capture.every(Boolean)).toBe(true);
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/rt.js') return new Response('export const After = [], PropHooks = {}, Resources = [], inflight = { n: 0 }, clock = {}, data = {}, journal = []; export const carryRouter = null, late = null, launchLocation = null, res = null, settled = null, sig = null;', { headers: { 'content-type': 'text/javascript' } });
    if (path === '/navigation.js') return new Response(hostFixtureFile(new URL('../web/navigation.js', import.meta.url)), { headers: { 'content-type': 'text/javascript' } });
    if (['/checkpoint.js', '/focus.js'].includes(path)) return new Response(Bun.file(new URL('.' + path, import.meta.url)));
    return new Response(`<main id="exact-root" inert><dialog data-carry-type="dialog"><div role="listitem" data-exact-list-item style="display:contents"><input data-carry-type="input"></div></dialog></main>
      <script type="application/vnd.exact.dev-checkpoint">{"focus":{"path":[0,0],"type":"input"}}</script>
      <script type="module">
        import { prepareDev } from '/checkpoint.js';
        const ch = {}, encode = value => value;
        ${capture.join('\n')}
        globalThis.exact = { clock: { now: 0 }, state: [[]], resources: [] };
        window.readFocus = () => capture(false).focus;
        document.querySelector('dialog').showModal();
        window.restore = prepareDev();
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => typeof window.restore === 'function');
    expect(await page.evaluate(() => { document.activeElement.blur(); restore(); return document.activeElement.localName; })).toBe('input');
    expect(await page.evaluate(() => readFocus())).toMatchObject({ path: [0, 0], type: 'input' });
    expect(await page.evaluate(() => { document.activeElement.blur(); document.querySelector('input').inert = true; restore(); return document.activeElement.localName; })).toBe('body');
    expect(await page.evaluate(() => { document.querySelector('input').inert = false; document.querySelector('dialog').inert = true; restore(); return document.activeElement.localName; })).toBe('body');
  } finally { await browser?.close(); server.stop(true); }
}, 30000);

const engines = await engineTests();
for (const engine of ['chromium', 'firefox', 'webkit']) engines[engine](`${engine}: a dialog closes and returns focus after its authored exit`, async () => {
  const { server } = await fixture('exit');
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
    await page.goto(server.url.href);
    const launch = page.locator('#launch'), sheet = page.locator('#sheet');
    const open = async () => {
      await launch.focus();
      await launch.press('Enter');
      await sheet.evaluate(el => el.getAnimations().forEach(a => a.finish()));
    };
    let calls = 0;
    for (const how of ['action', 'command', 'Escape', 'outside']) {
      await open();
      expect(await sheet.evaluate(el => getComputedStyle(el).position)).toBe('fixed');
      if (how === 'Escape') await page.keyboard.press('Escape');
      else if (how === 'outside') await page.mouse.click(2, 2);
      else await page.locator(how === 'command' ? '#command' : '#dismiss').click();
      const sample = await sheet.evaluate(el => {
        const animation = el.getAnimations().find(a => a.animationName === 'fade');
        if (!animation) return { modal: el.matches(':modal') };
        animation.pause();
        animation.currentTime = 5000;
        const sample = { modal: el.matches(':modal'), opacity: Number(getComputedStyle(el).opacity) };
        animation.finish();
        return sample;
      });
      expect(sample.modal).toBe(true);
      expect(sample.opacity).toBeCloseTo(0.5, 2);
      await page.waitForFunction(count => document.querySelector('#status').textContent === 'Closed ' + count, ++calls);
      expect(await launch.evaluate(el => el === document.activeElement)).toBe(true);
    }
    await open();
    await page.locator('#dismiss').click();
    await page.locator('#stay').evaluate(el => el.click());
    expect(await sheet.evaluate(async el => {
      await Promise.resolve();
      return el.matches(':modal') && !el.hasAttribute('data-exact-dismissing');
    })).toBe(true);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    expect(await sheet.evaluate(el => { document.querySelector('#dismiss').click(); return el.open; })).toBe(false);
    await page.waitForFunction(count => document.querySelector('#status').textContent === 'Closed ' + count, ++calls);
    expect(await page.locator('#positioned').evaluate(el => {
      el.showModal();
      return getComputedStyle(el).position;
    })).toBe('absolute');
  } finally { await browser.close(); }
}, 60_000);

async function withExitPage(browser, url, fn, dirty = false, init = null) {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  try {
    if (init) await page.addInitScript(init);
    await page.goto(url);
    await page.evaluate(() => {
      window.cancelEvents = [];
      document.querySelector('#sheet').addEventListener('cancel', e => window.cancelEvents.push({ cancelable: e.cancelable, prevented: e.defaultPrevented }));
    });
    await page.locator('#launch').click();
    await page.locator('#sheet').evaluate(el => el.getAnimations().forEach(a => a.finish()));
    if (dirty) { await page.locator('#draft').fill('unsaved'); await page.locator('#draft').focus(); }
    return await fn(page);
  } finally { await page.close(); }
}

for (const engine of ['chromium', 'firefox', 'webkit']) engines[engine](`${engine}: dialog cancel preventDefault matches the browser oracle and respects authored exits`, async () => {
  const { server } = await fixture('exit'), browser = await suiteBrowser(engine);
  const snap = p => p.evaluate(() => {
    const s = document.querySelector('#sheet');
    return {
      open: s.open, dismissing: s.hasAttribute('data-exact-dismissing'),
      cancels: document.querySelector('#cancels').textContent, closes: document.querySelector('#status').textContent,
      events: [...window.cancelEvents], active: document.activeElement?.id ?? '', value: document.querySelector('#draft').value,
    };
  });
  const waitClose = p => p.waitForFunction(() => document.querySelector('#status').textContent === 'Closed 1');
  try {
    const appUrl = server.url.href, oracleUrl = new URL('/oracle.html', server.url).href;
    const steps = async (p, n, act) => {
      const out = [];
      for (let i = 0; i < n; i++) {
        await act(p);
        if (!(await p.locator('#sheet').evaluate(el => el.open))) await waitClose(p);
        out.push(await snap(p));
      }
      return out;
    };
    const scenarios = {
      issue: async p => {
        await p.keyboard.press('Escape');
        const refused = await snap(p);
        await p.locator('#dismiss').click();
        await p.locator('#sheet').evaluate(el => el.getAnimations().forEach(a => a.finish()));
        await waitClose(p);
        return { refused, afterDiscard: await snap(p) };
      },
      threeEscapes: p => steps(p, 3, p => p.keyboard.press('Escape')),
      escapeTypeEscape: async p => {
        await p.keyboard.press('Escape');
        const first = await snap(p);
        await p.keyboard.type('!');
        await p.keyboard.press('Escape');
        return [first, await snap(p)];
      },
      backdropClicks: p => steps(p, 3, p => p.mouse.click(2, 2)),
      heldEscape: p => steps(p, 1, async p => { await p.keyboard.down('Escape'); await p.keyboard.down('Escape'); await p.keyboard.up('Escape'); }),
    };
    for (const [name, fn] of Object.entries(scenarios)) {
      const [app, oracle] = [await withExitPage(browser, appUrl, fn, true), await withExitPage(browser, oracleUrl, fn, true)];
      expect(app, name).toEqual(oracle);
      if (name === 'issue') {
        expect(app.refused).toMatchObject({ open: true, dismissing: false, cancels: 'Cancel 1', closes: 'Closed 0', active: 'draft', value: 'unsaved' });
        expect(app.afterDiscard).toMatchObject({ open: false, cancels: 'Cancel 1', closes: 'Closed 1' });
      }
    }
  } finally { await browser.close(); }
}, 60_000);

chromeTest('Escape goes where the browser sends it and only dialog cancel refuses the close', async () => {
  const { server } = await fixture('exit'), browser = await suiteBrowser('chromium');
  try {
    for (const [name, setup, inspect, expected] of [
      ['CloseWatcher', async p => {
        await p.evaluate(() => { window.cwClosed = false; document.querySelector('#stay').addEventListener('click', () => { new CloseWatcher().onclose = () => { window.cwClosed = true; }; }, { once: true }); });
        await p.locator('#stay').click();
      }, p => p.evaluate(() => [window.cwClosed, document.querySelector('#sheet').open, document.querySelector('#cancels').textContent]), [true, true, 'Cancel 0']],
      ['popover', async p => {
        await p.evaluate(() => document.querySelector('#sheet').insertAdjacentHTML('beforeend', '<button popovertarget="pop" id="open-pop">P</button><div id="pop" popover="auto">P</div>'));
        await p.locator('#open-pop').click();
      }, p => p.evaluate(() => [document.querySelector('#pop').matches(':popover-open'), document.querySelector('#sheet').open, document.querySelector('#cancels').textContent]), [false, true, 'Cancel 0']],
      ['search', async p => {
        await p.evaluate(() => document.querySelector('#sheet').insertAdjacentHTML('beforeend', '<input type="search" id="srch" value="abc">'));
        await p.locator('#srch').focus();
      }, p => p.evaluate(() => [document.querySelector('#srch').value, document.querySelector('#sheet').open, document.querySelector('#cancels').textContent]), ['', true, 'Cancel 0']],
      ['keydown', async p => {
        await p.evaluate(() => document.querySelector('#stay').addEventListener('keydown', e => { if (e.key === 'Escape') e.preventDefault(); }));
        await p.locator('#stay').focus();
      }, p => p.evaluate(() => [document.querySelector('#sheet').open, document.querySelector('#cancels').textContent]), [true, 'Cancel 0']],
    ]) {
      await withExitPage(browser, server.url.href, async p => {
        await setup(p); await p.keyboard.press('Escape'); expect(await inspect(p), name).toEqual(expected);
      }, true);
    }
    // Due task, nested focus, and nested Markdown select (both setSelectionRange and flush/setValue) do not refuse.
    await withExitPage(browser, server.url.href + '?agent', async p => {
      await p.emulateMedia({ reducedMotion: 'reduce' });
      await p.waitForFunction(() => !!document.querySelector('#md')?.exactMarkup);
      await p.locator('#arm').click();
      const s0 = Number((await p.locator('#side').textContent()).split(':')[2]);
      await p.keyboard.press('Escape');
      await p.waitForFunction(() => document.querySelector('#status').textContent === 'Closed 1');
      expect(await p.evaluate(() => ({ open: document.querySelector('#sheet').open, cancels: document.querySelector('#cancels').textContent, side: document.querySelector('#side').textContent, active: document.activeElement?.id ?? '' }))).toEqual({ open: false, cancels: 'Cancel 1', side: `1:1:${s0 + 1}:d,`, active: 'launch' });
      await p.locator('#launch').click();
      await p.keyboard.press('Escape');
      await p.waitForFunction(() => document.querySelector('#status').textContent === 'Closed 2');
      expect(await p.evaluate(() => ({ open: document.querySelector('#sheet').open, side: document.querySelector('#side').textContent }))).toEqual({ open: false, side: `1:1:${s0 + 2}:d,d,` });
    });
    // Work due when a key arrives runs before the key's action and under no event: its preventDefault() cancels nothing.
    await withExitPage(browser, server.url.href + '?agent', async p => {
      await p.locator('#stay').focus();
      await p.evaluate(() => {
        document.querySelector('#arm').click();
        addEventListener('keydown', e => { window.keyPrevented = e.defaultPrevented; });
      });
      await p.keyboard.press('F3');
      expect(await p.evaluate(() => ({ keyPrevented: window.keyPrevented, tasks: document.querySelector('#side').textContent.split(':')[0] }))).toEqual({ keyPrevented: false, tasks: '1' });
    });
    // Descendant cancel bubbles (input then dialog, no veto); frozen dev checkpoint thaws for dialog requestClose().
    await withExitPage(browser, server.url.href, async p => {
      await p.emulateMedia({ reducedMotion: 'reduce' });
      const bubbled = await p.evaluate(() => {
        const ev = new Event('cancel', { bubbles: true, cancelable: true });
        document.querySelector('#file').dispatchEvent(ev);
        return { prevented: ev.defaultPrevented, side: document.querySelector('#side').textContent, open: document.querySelector('#sheet').open };
      });
      expect(bubbled).toMatchObject({ prevented: false, open: true });
      expect(bubbled.side.endsWith(':f,d,')).toBe(true);
      expect(await p.evaluate(() => {
        let frozen = true, queued = [() => {}], drained = 0;
        globalThis.__exactDevReplacement = { defer(f) { if (!frozen) return false; queued.push(f); return true; }, thaw() { frozen = false; for (const f of queued.splice(0)) { drained++; f(); } } };
        document.querySelector('#sheet').requestClose();
        return { open: document.querySelector('#sheet').open, frozen, drained, queued: queued.length, cancels: document.querySelector('#cancels').textContent };
      })).toEqual({ open: true, frozen: false, drained: 1, queued: 0, cancels: 'Cancel 2' });
      // A file input's cancel removing its enclosing dialog ends the dialog's owner, unregistering its cancel listener.
      await p.locator('#draft').fill('drop');
      expect(await p.evaluate(() => {
        document.querySelector('#file').dispatchEvent(new Event('cancel', { bubbles: true }));
        return { gone: !document.querySelector('#sheet'), order: document.querySelector('#side').textContent.split(':')[3] };
      })).toEqual({ gone: true, order: 'f,d,d,f,' });
    }, true);
    // Removing an `if` containing an open modal dialog while its ancestor plays an exit animation unregisters the
    // dialog's cancel listener, so Escape closes the retired modal instead of vetoing it and blocking the live page.
    {
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(server.url.href);
        await p.locator('#open-exiting').click();
        await p.locator('#drop-exiting').click();
        const whileExiting = await p.evaluate(() => {
          const wrap = document.querySelector('[data-exiting]');
          const d = wrap?.querySelector('dialog');
          return { exiting: !!wrap, open: !!d?.open, modal: !!d?.matches(':modal') };
        });
        expect(whileExiting).toEqual({ exiting: true, open: true, modal: true });
        await p.keyboard.press('Escape');
        await p.locator('#live-btn').click();
        expect(await p.evaluate(() => {
          const d = document.querySelector('[data-exiting] dialog');
          return { open: !!d?.open, counts: document.querySelector('#exiting-counts').textContent };
        })).toEqual({ open: false, counts: '0:1' });
      } finally { await p.close(); }
    }
    // A custom element constructed while a commit prepares a branch: a clean dialog's cancel action moves focus to a
    // field whose focus action calls preventDefault(), and the dialog closes while the focus action's writes land; a
    // key action's commit requests a dirty dialog's close, which joins that commit, lands its writes, cancels neither
    // the key nor the close, and plays the exit.
    for (const [mode, tag, ctor, run] of [
      ['clean-focus', 'x-focus-probe', () => document.querySelector('#stay')?.focus(), async p => {
        await p.emulateMedia({ reducedMotion: 'reduce' });
        await p.locator('#arm-probe').click();
        return p.evaluate(() => {
          let focusFired = false, prevented = null;
          document.querySelector('#stay').addEventListener('focus', () => { focusFired = true; });
          const s = document.querySelector('#sheet');
          const before = document.querySelector('#side').textContent.split(':');
          s.addEventListener('cancel', e => { prevented = e.defaultPrevented; });
          window.__swapDiv = true;
          s.requestClose();
          const after = document.querySelector('#side').textContent.split(':');
          return {
            open: s.open, prevented, focusFired,
            cancels: document.querySelector('#cancels').textContent,
            focusDelta: Number(after[1]) - Number(before[1]),
            order: after[3],
          };
        });
      }],
      ['nested-close', 'x-close-probe', () => document.querySelector('#sheet')?.requestClose(), async p => {
        await p.locator('#draft').fill('unsaved');
        return p.evaluate(() => {
          window.__swapDiv = true;
          const ev = new KeyboardEvent('keydown', { key: 'F2', bubbles: true, cancelable: true });
          document.querySelector('#stay').dispatchEvent(ev);
          const after = document.querySelector('#side').textContent.split(':');
          return {
            keyPrevented: ev.defaultPrevented,
            open: document.querySelector('#sheet').open,
            dismissing: document.querySelector('#sheet').getAttribute('data-exact-dismissing'),
            cancels: document.querySelector('#cancels').textContent,
            order: after[3],
          };
        });
      }],
    ]) {
      await withExitPage(browser, server.url.href, async p => {
        const res = await run(p);
        expect(res, mode).toEqual(mode === 'clean-focus'
          ? { open: false, prevented: false, focusFired: true, cancels: 'Cancel 1', focusDelta: 1, order: 'd,' }
          : { keyPrevented: false, open: true, dismissing: 'play', cancels: 'Cancel 1', order: 'd,' });
      }, false, new Function(`customElements.define('${tag}', class extends HTMLElement { constructor() { super(); (${ctor})(); } }); const orig = Document.prototype.createElement; Document.prototype.createElement = function(t, o) { if (window.__swapDiv && t === 'div') { window.__swapDiv = false; return orig.call(this, '${tag}'); } return orig.call(this, t, o); };`));
    }
    // Earlier target listener registration order is preserved (bubble phase, not capture).
    await withExitPage(browser, server.url.href, async p => {
      await p.emulateMedia({ reducedMotion: 'reduce' });
      await p.keyboard.press('Escape');
      await p.waitForFunction(() => document.querySelector('#status').textContent === 'Closed 1');
      expect(await p.evaluate(() => ({ early: window.earlyRan, open: document.querySelector('#sheet').open, cancels: document.querySelector('#cancels').textContent }))).toEqual({ early: true, open: false, cancels: 'Cancel 0' });
    }, true, () => {
      const add = HTMLDialogElement.prototype.addEventListener;
      HTMLDialogElement.prototype.addEventListener = function(type, fn, opts) {
        if (type === 'cancel' && this.id === 'sheet' && !this.$early) { this.$early = true; add.call(this, 'cancel', e => { window.earlyRan = true; e.stopImmediatePropagation(); }); }
        return add.call(this, type, fn, opts);
      };
    });
    // render=build: pre-adopted veto keeps running/finished entrance animations and timeline followers intact
    // across first and reopened Escapes, preserves earlier page close(id) and stopImmediatePropagation exits, and plays
    // clean exits synchronously.
    const rendered = await fixture('rendered');
    const sheetSel = '[data-testid="sheet"]';
    {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator('#open').click();
        expect(await p.evaluate(sel => document.querySelector(sel).open, sheetSel)).toBe(true);
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.evaluate(async sel => {
          const d = document.querySelector(sel), a = d.getAnimations()[0];
          if (a) a.currentTime = 9000;
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
          window.__animStarts = 0;
          window.__released = 0;
          (globalThis.exact.timelineReleasers ??= []).push(() => window.__released++);
          d.addEventListener('animationstart', () => window.__animStarts++);
        }, sheetSel);
        await p.keyboard.press('Escape');
        await p.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
        const firstVeto = await p.evaluate(sel => {
          const d = document.querySelector(sel), a = d.getAnimations()[0];
          return { open: d.open, dismissing: d.hasAttribute('data-exact-dismissing'), animName: a?.animationName, time: a?.currentTime ?? 0, opacity: Number(getComputedStyle(d).opacity), animStarts: window.__animStarts, released: window.__released, counts: document.querySelector('#counts').textContent };
        }, sheetSel);
        expect(firstVeto).toMatchObject({ open: true, dismissing: false, animName: 'enter', animStarts: 0, released: 0, counts: '1:0:0' });
        expect(firstVeto.time).toBeGreaterThanOrEqual(9000);
        expect(firstVeto.opacity).toBeGreaterThanOrEqual(0.9);
        await p.locator('#close').click();
        await p.locator(sheetSel).evaluate(el => el.getAnimations().forEach(a => a.finish()));
        await p.waitForFunction(() => document.querySelector('#counts').textContent === '1:0:1');
        await p.locator('#open').click();
        await p.evaluate(async sel => {
          const d = document.querySelector(sel);
          d.getAnimations().forEach(a => a.finish());
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
          window.__animStarts = 0;
          window.__released = 0;
        }, sheetSel);
        await p.keyboard.press('Escape');
        await p.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
        expect(await p.evaluate(sel => ({ open: document.querySelector(sel).open, dismissing: document.querySelector(sel).hasAttribute('data-exact-dismissing'), opacity: getComputedStyle(document.querySelector(sel)).opacity, animStarts: window.__animStarts, released: window.__released, counts: document.querySelector('#counts').textContent }), sheetSel)).toEqual({ open: true, dismissing: false, opacity: '1', animStarts: 0, released: 0, counts: '2:0:1' });
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // Pre-adopted dialog: earlier page cancel listener calling close(id) still closes when authored cancel vetoes,
    // and clean pre-adopted Escape starts the exit animation synchronously.
    for (const mode of ['early-close', 'clean-exit']) {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator('#open').click();
        if (mode === 'early-close') await p.evaluate(sel => document.querySelector(sel).addEventListener('cancel', () => document.querySelector('#explicit-close').click()), sheetSel);
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        if (mode === 'clean-exit') await p.locator('#clean').click();
        await p.keyboard.press('Escape');
        expect(await p.evaluate(sel => ({ open: document.querySelector(sel).open, dismissing: document.querySelector(sel).getAttribute('data-exact-dismissing') }), sheetSel), mode).toEqual({ open: true, dismissing: 'play' });
        await p.locator(sheetSel).evaluate(el => el.getAnimations().forEach(a => a.finish()));
        await p.waitForFunction(sel => !document.querySelector(sel).open && document.querySelector('#counts').textContent === '1:0:1', sheetSel);
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // A pre-adopted dialog runs its action in its own place among the cancel listeners, after a page listener added
    // before adoption, which marks the draft dirty first; the exit, whether or not it can play, comes after the action.
    // The same Event dispatched again runs the action again, as it would a page's listener.
    for (const [label, openId, sheetId, markId, reducedMotion, clean, style] of [
      ['no exit', '#open-no-exit', '[data-testid="no-exit"]', '#mark-no-exit', 'no-preference', false, null],
      ['reduced motion', '#open', sheetSel, '#mark-dirty', 'reduce', true, null],
      ['exit', '#open', sheetSel, '#mark-dirty', 'no-preference', true, null],
      ['exit with no keyframes', '#open', sheetSel, '#mark-dirty', 'no-preference', true, 'none'],
    ]) {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator(openId).click();
        await p.evaluate(([sheet, mark]) => {
          document.querySelector(sheet).addEventListener('cancel', () => {
            window.__pageFirst = document.querySelector('#counts').textContent;
            document.querySelector(mark).click();
          });
        }, [sheetId, markId]);
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        if (clean) await p.locator('#clean').click();
        if (style) await p.evaluate(([sheet, value]) => document.querySelector(sheet).style.setProperty('animation', value, 'important'), [sheetId, style]);
        await p.keyboard.press('Escape');
        expect(await p.evaluate(sheet => ({
          open: document.querySelector(sheet).open,
          dismissing: document.querySelector(sheet).getAttribute('data-exact-dismissing'),
          pageFirst: window.__pageFirst,
          counts: document.querySelector('#counts').textContent,
        }), sheetId), label).toEqual({ open: true, dismissing: null, pageFirst: '0:0:0', counts: '1:0:0' });
        expect(await p.evaluate(sheet => {
          const d = document.querySelector(sheet), ev = new Event('cancel', { cancelable: true });
          d.dispatchEvent(ev);
          d.dispatchEvent(ev);
          return { open: d.open, counts: document.querySelector('#counts').textContent };
        }, sheetId), label).toEqual({ open: true, counts: '3:0:0' });
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // A pre-adopted dialog's page cancel listener, added before adoption, calls stopImmediatePropagation(). An action that
    // can refuse comes after it with the exit behind it, as on a dialog whose action was bound before it opened: neither
    // runs, and the browser closes the dialog. A counting action is bound as main binds it, after the exit, which plays.
    for (const [label, openId, sheetId, passive, expected] of [
      ['veto', '#open', sheetSel, false, { stopped: true, open: false, dismissing: null, counts: '0:0:1' }],
      ['count-active', '#open-count', '[data-testid="count-sheet"]', false, { stopped: true, open: true, dismissing: 'play', counts: '0:0:0' }],
      ['count-passive', '#open-count', '[data-testid="count-sheet"]', true, { stopped: true, open: true, dismissing: 'play', counts: '0:0:0' }],
    ]) {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator(openId).click();
        await p.evaluate(([id, isPassive]) => {
          document.querySelector(id).addEventListener('cancel', e => { window.__stopped = true; e.stopImmediatePropagation(); }, isPassive ? { passive: true } : false);
        }, [sheetId, passive]);
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.keyboard.press('Escape');
        const immediate = await p.evaluate(id => ({ stopped: !!window.__stopped, open: document.querySelector(id).open, dismissing: document.querySelector(id).getAttribute('data-exact-dismissing') }), sheetId);
        // the browser's `close` comes in a task of its own
        if (!immediate.open) await p.waitForFunction(() => document.querySelector('#counts').textContent !== '0:0:0');
        const counts = await p.evaluate(() => document.querySelector('#counts').textContent);
        expect({ ...immediate, counts }, label).toEqual(expected);
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // Cancelled pre-adoption beforetoggle still registers the exit listener before onCancel, so reopening still vetoes cleanly.
    {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        expect(await p.evaluate(sel => {
          const d = document.querySelector(sel);
          d.addEventListener('beforetoggle', e => e.preventDefault(), { once: true });
          document.querySelector('#open').click();
          return d.open;
        }, sheetSel)).toBe(false);
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.locator('#open').click();
        await p.evaluate(sel => {
          document.querySelector(sel).addEventListener('cancel', e => { window.__dp = e.defaultPrevented; });
        }, sheetSel);
        await p.keyboard.press('Escape');
        await p.evaluate(async sel => {
          document.querySelector(sel).getAnimations().forEach(a => a.finish());
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        }, sheetSel);
        expect(await p.evaluate(sel => ({ open: document.querySelector(sel).open, dismissing: document.querySelector(sel).getAttribute('data-exact-dismissing'), dp: window.__dp, counts: document.querySelector('#counts').textContent }), sheetSel)).toEqual({ open: true, dismissing: null, dp: true, counts: '1:0:0' });
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // Pre-adopted dialog with suppressed exit animation lets a later page cancel listener veto and preserves native requestClose(returnValue).
    {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator('#open').click();
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.locator('#clean').click();
        await p.evaluate(sel => {
          const d = document.querySelector(sel);
          d.style.setProperty('animation', 'none', 'important');
          d.addEventListener('cancel', e => { window.__late = { openInside: d.open, dpBefore: e.defaultPrevented }; e.preventDefault(); }, { once: true });
        }, sheetSel);
        await p.keyboard.press('Escape');
        await p.waitForFunction(() => document.querySelector('#counts').textContent === '1:0:0');
        expect(await p.evaluate(sel => ({ open: document.querySelector(sel).open, late: window.__late, counts: document.querySelector('#counts').textContent }), sheetSel)).toEqual({ open: true, late: { openInside: true, dpBefore: false }, counts: '1:0:0' });
        expect(await p.evaluate(sel => {
          const d = document.querySelector(sel);
          d.requestClose('discard');
          return { open: d.open, rv: d.returnValue };
        }, sheetSel)).toEqual({ open: false, rv: 'discard' });
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // A pre-adopted dialog's action, asked before its exit, closes and reopens the dialog (its focus() reaches a page
    // listener that does): the exit does not start on the replacement opening.
    {
      let releaseCss;
      rendered.setHoldCss(new Promise(r => { releaseCss = r; }));
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href, { waitUntil: 'domcontentloaded' });
        await p.waitForFunction(() => document.querySelector('link[rel="stylesheet"][media="not all"]') !== null);
        await p.locator('#open-reopen').click();
        releaseCss();
        rendered.setHoldCss(null);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.evaluate(() => {
          const d = document.querySelector('[data-testid="reopen-sheet"]');
          document.querySelector('#reopen-field').addEventListener('focus', () => { d.close(); d.showModal(); }, { once: true });
        });
        await p.keyboard.press('Escape');
        expect(await p.evaluate(() => {
          const d = document.querySelector('[data-testid="reopen-sheet"]');
          return { open: d.open, dismissing: d.getAttribute('data-exact-dismissing'), reopens: document.querySelector('#reopens').textContent };
        })).toEqual({ open: true, dismissing: null, reopens: '1' });
      } finally { rendered.setHoldCss(null); await p.close(); }
    }
    // Reopening a dialog without a veto binding keeps requestDialogExit ahead of page stopImmediatePropagation listeners.
    for (const [openId, sheetId] of [['#open-plain', '[data-testid="plain-exit"]'], ['#open-count', '[data-testid="count-sheet"]']]) {
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.locator(openId).click();
        await p.evaluate(id => document.querySelector(id).addEventListener('cancel', e => { window.__reopenStopped = (window.__reopenStopped ?? 0) + 1; e.stopImmediatePropagation(); }), sheetId);
        await p.keyboard.press('Escape');
        const first = await p.evaluate(id => {
          const d = document.querySelector(id);
          const out = { open: d.open, dismissing: d.getAttribute('data-exact-dismissing'), stopped: window.__reopenStopped };
          d.getAnimations().forEach(a => a.finish());
          return out;
        }, sheetId);
        await p.waitForFunction(id => !document.querySelector(id).open, sheetId);
        await p.locator(openId).click();
        await p.keyboard.press('Escape');
        const second = await p.evaluate(id => ({ open: document.querySelector(id).open, dismissing: document.querySelector(id).getAttribute('data-exact-dismissing'), stopped: window.__reopenStopped }), sheetId);
        expect({ first, second }, sheetId).toEqual({ first: { open: true, dismissing: 'play', stopped: 1 }, second: { open: true, dismissing: 'play', stopped: 2 } });
      } finally { await p.close(); }
    }
    {
      const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
      try {
        await p.goto(rendered.server.url.href);
        await p.waitForFunction(() => globalThis.exact?.ready === true);
        await p.locator('#open').click();
        await p.locator('#clean').click();
        const handed = await p.evaluate(sel => {
          document.querySelector('#go').click();
          document.querySelector('#field').focus();
          const s = document.querySelector(sel), seen = [];
          s.style.setProperty('--exact-exit-animation', 'none');
          s.addEventListener('cancel', e => seen.push(e.defaultPrevented));
          s.requestClose();
          return { open: s.open, seen };
        }, sheetSel);
        expect(handed).toEqual({ open: false, seen: [false] });
        await p.waitForFunction(() => document.querySelector('#counts').textContent === '1:1:1');
      } finally { await p.close(); }
    }
  } finally { await browser.close(); }
}, 60_000);
