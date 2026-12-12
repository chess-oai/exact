// The JS target's agent tree for a paragraph, a `text` that holds runs, in a browser. Its own file (not
// document-agent.test.mjs, which the async lane leaves out: scripts/async.mjs LEFT_OUT) so the lane runs it.
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { open, textOf } from '../../scripts/agent.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

/** `read(page, nodes)` over a page of the contract `view`, built for the JS target: its own app with no served
 * document, or with `render` (`js`, `rust`) Caltrain's build of that contract, served as that renderer wrote it;
 * `anchors` false serves it as a build that wrote no region anchors did. */
async function drive(view, read, render = 'none', anchors = true) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/paragraph-agent-test-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Paragraph Agent Test', app: { id: 'test.paragraph', name: 'Paragraph Agent Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), view);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', ...(render === 'none' ? ['paragraph-agent-test'] : ['caltrain', '--contract', resolve(dir, 'app.contract')]), '--out', dist, '--render', render], {
      cwd: root, env: render === 'none' ? { ...process.env, EXACT_APP_DIR: dir } : process.env, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname, file = Bun.file(resolve(dist, /\.\w+$/.test(path) ? path.slice(1) : `.${path}/index.html`));
      if (!await file.exists()) return new Response('not found', { status: 404 });
      return anchors || !file.name.endsWith('index.html') ? new Response(file) : new Response((await file.text()).replace(/<!--(?:a[01]|\/a|e(?:! | [^>]*)?|\/e|r|\/r)?-->/g, ''), { headers: { 'content-type': 'text/html' } });
    } });
    browser = await open({ host: 'web', url: server.url.href });
    const nodes = async () => { const t = await browser.tree(); return t.nodes ?? t; };
    await read(browser, nodes);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}

// @ref LLP 1011.002 — an image in a paragraph's text, between its words, is an `Image` in the agent's tree, as the
// runner's tree types it (the native and wasm hosts; conformance/inline-image.contract), not one of the paragraph's
// text runs.
test('an image in a paragraph\'s text is an Image in the agent tree', async () => {
  const png = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAEklEQVR4nGN44ODwHxkzoAsAAEE1EvnzbXFzAAAAAElFTkSuQmCC';
  await drive(`component InlineImageAgent
  view
    column testId="root"
      text testId="paragraph"
        text "A "
        image "${png}" width=16 height=8 aria-label="a bar" testId="inline"
        text " b"
`, async (_page, tree) => {
    const nodes = await tree(), by = id => nodes.find(n => n.props?.testId === id);
    expect({ type: by('inline')?.type, label: by('inline')?.props.accessibilityLabel, source: by('inline')?.props.imageSource }).toEqual({ type: 'Image', label: 'a bar', source: png });
    // No text of its own, as the runner's tree has none (conform reads a missing text and "" alike; this does not).
    expect(by('inline')?.props.text).toBeUndefined();
    // The paragraph and its words stay text.
    expect(by('paragraph')?.type).toBe('Text');
    expect(nodes.filter(n => n.type === 'Text' && /^(A | b)$/.test(n.props?.text ?? '')).length).toBe(2);
  });
}, 60000);

// A text's `text` is what it draws. The web draws a value and then the runs beside it; the kernel's hosts draw the
// value alone (semantics/corpus/views/text-runs.contract is their side), so `expect text` reads each host's own.
test('a paragraph with a value reads as its value and then its runs, and a bound one follows its value', async () => {
  await drive(`keyframes leave
  from opacity=1
  to opacity=0
component ParagraphAgent
  state s = ""
  state shown = false
  state kept = true
  action change
    s = "y"
  action show
    shown = true
  action drop
    kept = false
  view
    column
      button "change" press=change testId="change"
      button "show" press=show testId="show"
      button "drop" press=drop testId="drop"
      text "x" testId="literal"
        text "run"
        text "hidden" display="none"
      text s testId="bound"
        text "run"
      text s testId="gated"
        if shown
          text "run"
      text testId="none"
        text "run"
      text testId="bare"
      text "x" testId="leaving"
        text "keep"
        if kept
          text "gone" -exact-exit-animation="leave 1s linear"
      text testId="left"
        if kept
          text "gone" -exact-exit-animation="leave 1s linear"
`, async (page, tree) => {
    const read = async () => { const nodes = await tree(); return Object.fromEntries(['literal', 'bound', 'gated', 'none', 'bare', 'leaving', 'left'].map(id => { const n = nodes.find(x => x.props?.testId === id); return [id, [n.props.text, textOf(nodes, n)]]; })); };
    expect(await read()).toEqual({ literal: ['xrun', 'xrun'], bound: ['run', 'run'], gated: ['', ''], none: [undefined, 'run'], bare: ['', ''], leaving: ['xkeepgone', 'xkeepgone'], left: [undefined, 'gone'] });
    await page.tap('change');
    await page.tap('show');
    // A run that is leaving is out of the tree, and out of its paragraph's text, while its exit plays.
    await page.tap('drop');
    expect(await read()).toEqual({ literal: ['xrun', 'xrun'], bound: ['yrun', 'yrun'], gated: ['yrun', 'yrun'], none: [undefined, 'run'], bare: ['', ''], leaving: ['xkeep', 'xkeep'], left: ['', ''] });
  });
}, 60000);

// A paragraph flowed around an exclusion (`wrap-flow="both"`) leaves a run whose exit animation is playing
// out of the agent tree and out of `expect text` (both beside a kept run and when it was the only run).
test('a flowed paragraph leaves an exiting run out of the agent tree and text', async () => {
  await drive(`keyframes leave
  from opacity=1
  to opacity=0
component FlowedLeaving
  state kept = true
  action drop
    kept = false
  view
    column
      button "drop" press=drop testId="drop"
      box display="block" position="relative" width=300 height=200
        text width=300 height=80 testId="leaving"
          text "keep" testId="keep-run"
          if kept
            text "gone" testId="gone-run" -exact-exit-animation="leave 1s linear"
        text width=300 height=80 testId="left"
          if kept
            text "gone" testId="only-gone" -exact-exit-animation="leave 1s linear"
        box position="absolute" left=0 top=0 width=60 height=60 wrap-flow="both"
`, async (page, tree) => {
    const isFlowed = () => page.carrier.evaluate('[\'leaving\', \'left\'].every(id => !!document.querySelector(`[data-testid="${id}"] > [data-flow-fragment]`))');
    for (let at = Date.now(); !await isFlowed(); await new Promise(r => setTimeout(r, 50))) if (Date.now() - at > 20000) throw new Error('the paragraphs were never flowed');
    const read = async () => {
      const nodes = await tree();
      const by = id => nodes.find(x => x.props?.testId === id);
      return {
        leaving: textOf(nodes, by('leaving')),
        left: textOf(nodes, by('left')),
        gone: !!by('gone-run'),
        onlyGone: !!by('only-gone'),
      };
    };
    expect(await read()).toEqual({ leaving: 'keepgone', left: 'gone', gone: true, onlyGone: true });
    await page.tap('drop');
    for (let at = Date.now(); !await isFlowed(); await new Promise(r => setTimeout(r, 50))) if (Date.now() - at > 20000) throw new Error('the paragraphs did not reflow after drop');
    expect(await read()).toEqual({ leaving: 'keep', left: '', gone: false, onlyGone: false });
  });
}, 60000);

// A served text's value is the node the runtime writes, and the region it holds is adopted after it.
for (const render of ['js', 'rust']) test(`a served paragraph's value changes in place and its run shows after it (${render})`, async () => {
  await drive(`routes nav
  home "/" render=build

component ServedParagraph
  state s = "x"
  state shown = false
  action change
    s = "y"
  action show
    shown = true
  view
    column
      button "change" press=change testId="change"
      button "show" press=show testId="show"
      text s testId="gated"
        if shown
          text "run"
`, async (page, tree) => {
    const gated = async () => (await tree()).find(n => n.props?.testId === 'gated').props.text;
    expect(await gated()).toBe('x');
    await page.tap('change');
    expect(await gated()).toBe('y');
    await page.tap('show');
    expect(await gated()).toBe('yrun');
  }, render);
}, 240000);

// Served without region anchors, the text's closed region gets both of its ends after the value: it opens, closes and
// opens again in place.
test('a paragraph served without anchors opens and closes the run after its value', async () => {
  await drive(`routes nav
  home "/" render=build

component UnanchoredParagraph
  state shown = false
  action toggle
    shown = not shown
  view
    column
      button "toggle" press=toggle testId="toggle"
      text "x" testId="gated"
        if shown
          text "run"
      text "end"
`, async (page, tree) => {
    const read = async () => (await tree()).filter(n => n.type === 'Text' && n.props.text != null).map(n => n.props.text);
    expect(await read()).toEqual(['toggle', 'x', 'end']);
    await page.tap('toggle');
    expect(await read()).toEqual(['toggle', 'xrun', 'run', 'end']);
    await page.tap('toggle');
    expect(await read()).toEqual(['toggle', 'x', 'end']);
    await page.tap('toggle');
    expect(await read()).toEqual(['toggle', 'xrun', 'run', 'end']);
  }, 'js', false);
}, 240000);

test('a run nested two deep reads as text in the web agent tree and the JS difftest driver', async () => {
  const png = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAEklEQVR4nGN44ODwHxkzoAsAAEE1EvnzbXFzAAAAAElFTkSuQmCC';
  const contract = `component NestedRuns
  view
    column
      text "x" testId="p"
        strong "a" testId="outer"
          em "b" testId="inner"
            text "c" testId="deepest"
      text testId="unvalued"
        strong testId="unvalued-outer"
          em "only" testId="unvalued-inner"
        image "${png}" width=16 height=8 aria-label="dot" testId="nested-img"
`;
  await drive(contract, async (_page, tree) => {
    const nodes = await tree(), by = id => nodes.find(n => n.props?.testId === id);
    const info = id => { const n = by(id); return [n?.type, n?.props?.text, textOf(nodes, n)]; };
    expect({
      p: info('p'),
      outer: info('outer'),
      inner: info('inner'),
      deepest: info('deepest'),
      nestedImg: [by('nested-img')?.type, by('nested-img')?.props?.text],
      unvalued: info('unvalued'),
      unvaluedOuter: info('unvalued-outer'),
      unvaluedInner: info('unvalued-inner'),
    }).toEqual({
      p: ['Text', 'xabc', 'xabc'],
      outer: ['Text', 'abc', 'abc'],
      inner: ['Text', 'bc', 'bc'],
      deepest: ['Text', 'c', 'c'],
      nestedImg: ['Image', undefined],
      unvalued: ['Text', undefined, 'only'],
      unvaluedOuter: ['Text', undefined, 'only'],
      unvaluedInner: ['Text', 'only', 'only'],
    });
  });

  // The JS difftest driver (semantics/difftest/js/drive.mjs) must also see nested inline runs at every depth.
  const root = resolve(import.meta.dir, '../..');
  const dir = mkdtempSync(resolve(root, 'target/nested-runs-difftest-'));
  try {
    const file = resolve(dir, 'nested.contract'), work = resolve(dir, 'work');
    writeFileSync(file, contract);
    const compiler = webCompiler();
    if (compiler.cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
    const prepPath = resolve(dir, 'prep.json');
    writeFileSync(prepPath, JSON.stringify({ compiler: compiler.cmd, work, files: [file] }));
    const prep = spawnSync(process.execPath, ['semantics/difftest/js/drive.mjs', '--prepare', prepPath], { cwd: root, encoding: 'utf8' });
    expect(prep.status, prep.stderr).toBe(0);
    const program = JSON.parse(prep.stdout.trim());
    const batchPath = resolve(dir, 'batch.json');
    writeFileSync(batchPath, JSON.stringify({
      programs: [program],
      cases: [{ file, events: [], hostSources: [], answers: [], facts: {} }],
    }));
    const run = spawnSync(process.execPath, ['semantics/difftest/js/drive.mjs', batchPath], { cwd: root, encoding: 'utf8' });
    expect(run.status, run.stderr).toBe(0);
    const { lines } = JSON.parse(run.stdout.trim());
    const views = lines.filter(l => l.startsWith('view '));
    expect(views).toEqual([
      'view "p" "x"',
      'view "outer" "a"',
      'view "inner" "b"',
      'view "deepest" "c"',
      'view "unvalued" -|""',
      'view "unvalued-outer" -|""',
      'view "unvalued-inner" "only"',
      'view "nested-img" -',
    ]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test('a flowed paragraph with a value and runs matches an unflowed one in the web agent tree', async () => {
  await drive(`keyframes leave
  from opacity=1
  to opacity=0
component FlowedValued
  state s = ""
  state kept = true
  action change
    s = "y"
  action drop
    kept = false
  view
    column
      button "change" press=change testId="change"
      button "drop" press=drop testId="drop"
      box display="block" position="relative" width=300 height=420
        text "x" width=300 height=80 testId="valued"
          text "run"
          text "hidden" display="none"
        text s width=300 height=80 testId="bound"
          text "run"
        text "x" width=300 height=80 testId="nested"
          strong "a" testId="f-outer"
            em "b" testId="f-inner"
        text width=300 height=80 testId="unvalued"
          text "run"
        text "x" width=300 height=80 testId="leaving"
          text "keep"
          if kept
            text "gone" -exact-exit-animation="leave 1s linear"
        box position="absolute" left=0 top=0 width=60 height=400 wrap-flow="both"
`, async (page, tree) => {
    const ids = ['valued', 'bound', 'nested', 'unvalued', 'leaving'];
    const isFlowed = () => page.carrier.evaluate(`${JSON.stringify(ids)}.every(id => !!document.querySelector(\`[data-testid="\${id}"] > [data-flow-fragment]\`))`);
    for (let at = Date.now(); !await isFlowed(); await new Promise(r => setTimeout(r, 50))) if (Date.now() - at > 20000) throw new Error('the paragraphs were never flowed');
    const read = async () => {
      const nodes = await tree();
      return Object.fromEntries(['valued', 'bound', 'nested', 'f-outer', 'f-inner', 'unvalued', 'leaving'].map(id => {
        const n = nodes.find(x => x.props?.testId === id);
        return [id, [n?.props?.text, textOf(nodes, n)]];
      }));
    };
    expect(await read()).toEqual({
      valued: ['xrun', 'xrun'],
      bound: ['run', 'run'],
      nested: ['xab', 'xab'],
      'f-outer': ['ab', 'ab'],
      'f-inner': ['b', 'b'],
      unvalued: [undefined, 'run'],
      leaving: ['xkeepgone', 'xkeepgone'],
    });
    await page.tap('change');
    await page.tap('drop');
    for (let at = Date.now(); !await isFlowed(); await new Promise(r => setTimeout(r, 50))) if (Date.now() - at > 20000) throw new Error('the paragraphs did not reflow after edits');
    expect(await read()).toEqual({
      valued: ['xrun', 'xrun'],
      bound: ['yrun', 'yrun'],
      nested: ['xab', 'xab'],
      'f-outer': ['ab', 'ab'],
      'f-inner': ['b', 'b'],
      unvalued: [undefined, 'run'],
      leaving: ['xkeep', 'xkeep'],
    });
  });
}, 60000);

