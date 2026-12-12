import { afterAll, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const root = resolve(import.meta.dirname, '../..');
const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);
const source = '🐈 *word* @ada [site](/elsewhere) `code`\n# heading\n- item';
const begin = source.indexOf('@ada'), end = begin + '@ada'.length;
const app = `atom mention prefix="@"
component App
  state draft = ${JSON.stringify(source)}
  state label = "Ada"
  state pressed = ""
  state selected = ""
  state changes = 0
  state committed = ""
  state limited = ""
  state compLog = ""
  state sample = "@ada example"
  state dragTarget = "to  "
  state readSelection = ""
  derive faces = [AtomFace(source="@ada", label=label, icon="", title="Mention", color="", backgroundColor="", direction="", ariaLabel="")]
  action edit(value: string)
    draft = value
    label = "Ada L."
  action selectAtom(s: MarkdownSelection)
    selected = s.atom
  action pressAtom(e: AtomEvent)
    pressed = e.kind + ":" + e.source + ":" + e.start.toString() + "-" + e.end.toString()
  action pressEditor(e: AtomEvent)
    pressed = "editor:" + e.kind + ":" + e.source + ":" + e.start.toString() + "-" + e.end.toString()
  action save(value: string, e: InputEvent)
    changes = changes + 1
    committed = value + ":" + e.selectionStart.toString() + "-" + e.selectionEnd.toString()
  action setLimited(value: string)
    limited = value
  action compStart(value: string)
    compLog = compLog + "S:" + value + ";"
  action compEnd(value: string)
    compLog = compLog + "E:" + value + ";"
  action setSample(value: string)
    sample = value
  action setDragTarget(value: string)
    dragTarget = value
  action selectReader
    setSelectionRange("reader-sample", 5, 12)
  action read(e: Selection)
    readSelection = e.text + ":" + e.start.toString() + "-" + e.end.toString()
  action writeLimited
    limited = "authored"
  action dropped
    pressed = "dropped"
  view
    column
      textarea value=draft input=edit change=save atoms="mention" atomFaces=faces atompress=pressEditor select=selectAtom testId="editor" aria-label="Message" width=520 height=140
      text draft markup="none" atoms="mention" atomFaces=faces atompress=pressAtom testId="reader"
      text draft markup="markdown" atoms="mention" atomFaces=faces testId="markdown"
      text draft testId="source"
      text pressed testId="pressed"
      text selected testId="selected"
      text committed testId="committed"
      text changes.toString() testId="changes"
      textarea value=limited input=setLimited compositionstart=compStart compositionend=compEnd atoms="mention" maxlength=3 testId="limited"
      text compLog testId="comp-log"
      button "Set value" press=writeLimited testId="write"
      textarea value=sample input=setSample atoms="mention" atomFaces=faces appearance="auto" aria-invalid="true" testId="sample"
      textarea value="" appearance="auto" aria-invalid="true" testId="native"
      textarea value="" atoms="mention" appearance="auto" rows=5 testId="rows-atom"
      textarea value="" appearance="auto" rows=5 testId="rows-native"
      textarea value="1\\n2\\n3\\n4\\n5\\n6\\n7\\n8" atoms="mention" appearance="auto" height=40 testId="fixed-scroll"
      textarea value=dragTarget input=setDragTarget atoms="mention" atomFaces=faces testId="drag-target"
      text dragTarget testId="drag-target-source"
      text "@ada example" id="reader-sample" atoms="mention" atomFaces=faces selectionchange=read
      button "Select example" press=selectReader testId="select-reader"
      text readSelection testId="read-selection"
      column drop=dropped
        text "Drop files here"
`;

const built = new Map();
async function serveApp(wasm) {
  if (!built.has(wasm)) {
    const target = resolve(root, 'target');
    mkdirSync(target, { recursive: true });
    const dir = mkdtempSync(resolve(target, 'plain-atoms-')), dist = resolve(dir, 'dist');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Plain Atoms', app: { id: 'test.plain-atoms', name: 'Plain Atoms' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), app);
    if (wasm) {
      writeFileSync(resolve(dir, 'app.ts'), "export const appId = 'test.plain-atoms';\nexport const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
    }
    const build = Bun.spawn([process.execPath, 'host/web/build.mjs', dir, ...(wasm ? ['--wasm'] : ['--out', dist])], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist, CARGO_TARGET_DIR: target }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    if (status !== 0) { rmSync(dir, { recursive: true, force: true }); expect(status, stdout + stderr).toBe(0); }
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    built.set(wasm, { dir, server });
  }
  return built.get(wasm).server;
}
afterAll(() => {
  for (const { dir, server } of built.values()) {
    server.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
});

async function runSuite(engine, wasm) {
  const server = await serveApp(wasm);
  const browser = await suiteBrowser(engine);
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(server.url.href);

    const editor = page.getByTestId('editor'), reader = page.getByTestId('reader'), markdown = page.getByTestId('markdown');
    const pill = '[data-exact-atom]';
    await reader.locator(`${pill}[role="button"]`).waitFor();
    await editor.locator(pill).waitFor();
    await markdown.locator('a[href="/elsewhere"]').waitFor();
    expect(await markdown.locator(pill).textContent()).toBe('Ada');
    expect(await reader.textContent()).toBe(source.replace('@ada', 'Ada'));
    expect(await editor.evaluate(el => [...el.children].map(line => line.innerText).join('\n'))).toBe(source.replace('@ada', 'Ada'));
    expect(await editor.locator('a, .md-i, .md-c, .md-h1, .md-list').count()).toBe(0);
    expect(await reader.locator('a, [style*="font-style"], [style*="font-family"], [style*="font-size"]').count()).toBe(0);

    await reader.locator(pill).press('Enter');
    await page.waitForFunction(expected => document.querySelector('[data-testid="pressed"]').textContent === expected, `mention:@ada:${begin}-${end}`);
    await editor.focus();
    await editor.evaluate(el => el.setSelectionRange(el.value.length, el.value.length));
    await page.keyboard.press('Enter');
    await page.keyboard.type('x');
    await page.waitForFunction(expected => document.querySelector('[data-testid="source"]').textContent === expected, source + '\nx');
    await reader.locator(pill).filter({ hasText: 'Ada L.' }).waitFor();
    await editor.locator(pill).filter({ hasText: 'Ada L.' }).waitFor();

    await editor.locator(pill).click();
    await page.waitForFunction(expected => document.querySelector('[data-testid="pressed"]').textContent === expected, `editor:mention:@ada:${begin}-${end}`);
    expect(await editor.evaluate(el => [el.selectionStart, el.selectionEnd])).toEqual([begin, end]);
    expect(await page.getByTestId('selected').textContent()).toBe('@ada');
    await editor.evaluate((el, at) => el.setSelectionRange(at, at), end);
    await page.keyboard.press('Backspace');
    const removed = source.replace('@ada', '') + '\nx';
    await page.waitForFunction(expected => document.querySelector('[data-testid="source"]').textContent === expected, removed);
    expect(await editor.locator(pill).count()).toBe(0);
    await reader.locator(pill).waitFor({ state: 'detached' });
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForFunction(expected => document.querySelector('[data-testid="source"]').textContent === expected, source + '\nx');
    await editor.locator(pill).waitFor();

    const options = { timeout: 5000 };
    await editor.evaluate(el => el.setSelectionRange(2, 5, 'backward'));
    await page.getByTestId('write').focus();
    const committed = await page.getByTestId('committed').textContent(options);
    await editor.evaluate(el => { el.focus(); el.value = 'authored'; });
    await page.getByTestId('write').focus();
    const changes = await page.getByTestId('changes').textContent(options);
    const dropCancelled = await reader.locator(pill).evaluate(el => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File(['x'], 'notes.txt', { type: 'text/plain' }));
      return !el.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, composed: true, dataTransfer }));
    });

    const limited = page.locator('div[data-testid="limited"]');
    await limited.waitFor();
    await limited.focus();
    await page.keyboard.insertText('🐈ab');
    await page.keyboard.press('Enter');
    await page.keyboard.type('b');
    const typed = await limited.evaluate(el => el.value);
    await limited.evaluate(el => {
      el.setSelectionRange(0, el.value.length);
      const dataTransfer = new DataTransfer();
      dataTransfer.setData('text/plain', 'a🐈b');
      const ev = new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertFromPaste', dataTransfer });
      if (!ev.dataTransfer) Object.defineProperty(ev, 'dataTransfer', { value: dataTransfer });
      el.dispatchEvent(ev);
    });
    const pasted = await limited.evaluate(el => el.value);
    const beforeComp = await page.getByTestId('comp-log').textContent();
    await limited.focus();
    await limited.evaluate(el => {
      el.value = 'aq';
      el.setSelectionRange(1, 1);
      el.addEventListener('change', () => { el.dataset.committed = el.value; });
    });
    if (engine === 'chromium') {
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Input.imeSetComposition', { text: '日本', selectionStart: 2, selectionEnd: 2 });
      await page.getByTestId('write').focus();
      await cdp.detach();
    } else {
      await limited.evaluate(el => {
        el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
        const text = el.firstChild.firstChild;
        text.data = 'a日本q';
        document.getSelection().setBaseAndExtent(text, 3, text, 3);
        el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertCompositionText', data: '日本', isComposing: true }));
        el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: '日本' }));
      });
      await page.getByTestId('write').focus();
    }
    const wantComp = beforeComp + 'S:aq;E:a日q;';
    await page.waitForFunction(expected => document.querySelector('[data-testid="comp-log"]').textContent === expected, wantComp);
    const composed = await limited.evaluate(el => [el.value, el.selectionStart, el.dataset.committed]);
    const compLog = (await page.getByTestId('comp-log').textContent()).slice(beforeComp.length);
    await page.getByTestId('write').click();
    const authored = await limited.evaluate(el => el.value);
    expect({ committed, changes, dropCancelled, typed, pasted, composed, compLog, authored }).toEqual({
      committed: source + '\nx:2-5', changes: '1', dropCancelled: true,
      typed: '🐈a', pasted: 'a🐈', composed: ['a日q', 2, 'a日q'], compLog: 'S:aq;E:a日q;', authored: 'authored',
    });

    // Cross-editor drag writes literal atom source to text/plain so the receiving plain atom editor keeps the atom.
    const sample = page.locator('div[data-testid="sample"]'), native = page.getByTestId('native');
    const dragTarget = page.locator('div[data-testid="drag-target"]');
    await Promise.all([sample.waitFor(), dragTarget.waitFor()]);
    const dragPayload = await sample.evaluate(el => {
      el.focus();
      el.setSelectionRange(0, 4);
      const dt = new DataTransfer();
      el.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt }));
      return [dt.getData('text/plain'), dt.getData('text/markdown')];
    });
    expect(dragPayload).toEqual(['@ada', '']);
    await dragTarget.evaluate((el, text) => {
      el.focus();
      el.setSelectionRange(3, 3);
      const dt = new DataTransfer();
      dt.setData('text/plain', text);
      const ev = new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertFromDrop', dataTransfer: dt });
      if (!ev.dataTransfer) Object.defineProperty(ev, 'dataTransfer', { value: dt });
      el.dispatchEvent(ev);
    }, dragPayload[0]);
    await page.waitForFunction(() => document.querySelector('[data-testid="drag-target-source"]').textContent === 'to @ada ');
    await dragTarget.locator(pill).waitFor();

    // `rows` matches a native textarea's height and a fixed-height native-look plain atom editor scrolls overflow.
    const rowsAtom = page.locator('div[data-testid="rows-atom"]'), rowsNative = page.getByTestId('rows-native');
    const fixedScroll = page.locator('div[data-testid="fixed-scroll"]');
    await Promise.all([rowsAtom.waitFor(), fixedScroll.waitFor()]);
    const sizing = await page.evaluate(() => {
      const a = document.querySelector('div[data-testid="rows-atom"]').getBoundingClientRect().height;
      const n = document.querySelector('[data-testid="rows-native"]').getBoundingClientRect().height;
      const s = document.querySelector('div[data-testid="fixed-scroll"]');
      const overflowY = getComputedStyle(s).overflowY;
      s.scrollTop = 40;
      return { a, n, overflowY, clientHeight: s.clientHeight, scrollHeight: s.scrollHeight, scrollTop: s.scrollTop };
    });
    expect(sizing.a).toBeGreaterThan(80);
    expect(Math.abs(sizing.a - sizing.n)).toBeLessThanOrEqual(2);
    expect(sizing.overflowY).toBe('auto');
    expect(sizing.clientHeight).toBeLessThanOrEqual(60);
    expect(sizing.scrollHeight).toBeGreaterThan(sizing.clientHeight);
    expect(sizing.scrollTop).toBeGreaterThan(0);

    const look = el => {
      const c = getComputedStyle(el);
      return [c.borderLeftWidth, c.borderLeftColor, c.paddingLeft, c.outlineStyle, c.outlineWidth, c.outlineColor];
    };
    await native.focus();
    const nativeLook = await native.evaluate(look);
    await sample.focus();
    const sampleLook = await sample.evaluate(look);
    await sample.evaluate(el => el.setSelectionRange(4, el.value.length));
    await page.keyboard.type(' other');
    const replacement = await sample.evaluate(el => el.value);

    await page.getByTestId('select-reader').click();
    const selectedText = await page.evaluate(() => getSelection().toString());
    await page.waitForFunction(() => document.querySelector('[data-testid="read-selection"]').textContent !== '');
    const reportedSelection = await page.getByTestId('read-selection').textContent();
    expect({ sampleLook, replacement, selectedText, reportedSelection }).toEqual({
      sampleLook: nativeLook, replacement: '@ada other',
      selectedText: 'example', reportedSelection: 'example:5-12',
    });
    await page.locator('#reader-sample').evaluate(el => {
      const label = el.querySelector('[data-exact-atom]').lastChild;
      getSelection().setBaseAndExtent(el.lastChild, 3, label, 1);
    });
    await page.waitForFunction(() => document.querySelector('[data-testid="read-selection"]').textContent === '@ada ex:0-7');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
  }
}

for (const engine of engines) {
  engineTest[engine](`${engine}: JS renders and edits literal source with inline atoms`, () => runSuite(engine, false), 600_000);
}
engineTest.chromium('chromium: Wasm renders and edits literal source with inline atoms', () => runSuite('chromium', true), 900_000);
