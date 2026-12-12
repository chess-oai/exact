import { expect } from 'bun:test';
import { hostFixtureFile } from './glue-fixture.mjs';
import { buildEditor } from '../../web-js/module.mjs';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { browserMissing } from '../../../scripts/agent-playwright.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { modelSeeds, generateModelCases, predictModelCase, runModelCase, deleteWordForward, firefoxMultiRangeCases, runFirefoxMultiCase } from './markup-face-model.mjs';

const engines = ['chromium', 'firefox', 'webkit'];
const missing = new Map(await Promise.all(engines.map(async engine => [engine, await browserMissing(engine)])));
const engineTest = await engineTests(engines, { missing: engine => missing.get(engine) });
const wasm = engines.some(engine => !missing.get(engine)) ? hostFixtureFile(await buildEditor()) : null;
const doc = 'hi @ada there', cite = '[Q](cite:1)';
const faces = (...pairs) => JSON.stringify(pairs.map(([source, label]) => ({ source, label })));
const ada = faces(['@ada', 'Ada']), ada2 = faces(['@ada', 'Ada L']);
const both = faces(['@ada', 'Ada'], ['@bob', 'Bob']);
const quote = faces([cite, 'First quote']), quote2 = faces([cite, 'Second quote']);
const empty = faces();
const kinds = JSON.stringify([{ name: 'mention', prefix: '@' }, { name: 'citation', link: 'cite:' }, { name: 'file', link: 'relative' }]);

// These hooks run only in the fixture. They check the draw immediately, before a later edit can repair it.
const observeDraw = `
if (typeof drawPatch === 'function') {
  const draw = drawPatch;
  drawPatch = (line, d, edits, range) => {
    draw(line, d, edits, range);
    fixture.patches++;
    if (!matches(line, d)) fixture.errors.push('The patched line differs from build(): ' + line.innerHTML);
  };
}
if (typeof reassertSelection === 'function') {
  const reassert = reassertSelection;
  reassertSelection = (...args) => {
    fixture.reasserting = true;
    try { reassert(...args); } finally { fixture.reasserting = false; }
  };
}
`;

function fixtureSetup() {
  const fixture = window.fixture = { patches: 0, writes: 0, reassertions: 0, errors: [] };
  for (const name of ['setBaseAndExtent', 'collapse', 'extend', 'addRange', 'removeAllRanges', 'removeRange',
    'selectAllChildren', 'setPosition', 'collapseToStart', 'collapseToEnd', 'empty']) {
    const original = Selection.prototype[name];
    Selection.prototype[name] = function (...args) {
      if (fixture.redraw) {
        fixture.writes++;
        if (name !== 'setBaseAndExtent') fixture.errors.push('Unexpected Selection write: ' + name);
        if (fixture.reasserting) {
          fixture.reassertions++;
          const { range, backward } = fixture.redraw;
          const inside = range && field.contains(range.startContainer) && field.contains(range.endContainer);
          if (this.rangeCount !== 1 || !inside || this.getRangeAt(0) !== range || document.activeElement !== field) {
            fixture.errors.push('Selection write without a single surviving range inside the focused editor');
          } else {
            const start = [range.startContainer, range.startOffset], end = [range.endContainer, range.endOffset];
            const expected = backward ? [...end, ...start] : [...start, ...end];
            if (args.length !== expected.length || args.some((arg, index) => arg !== expected[index])) {
              fixture.errors.push('Selection write changed the live range or its direction');
            }
          }
        }
      }
      return original.apply(this, args);
    };
  }
  window.applyFaces = json => {
    const s = getSelection(), range = s.rangeCount === 1 ? s.getRangeAt(0) : null;
    const backward = range && !range.collapsed && s.focusNode === range.startContainer && s.focusOffset === range.startOffset;
    const writes = fixture.writes, reassertions = fixture.reassertions;
    fixture.redraw = { range, backward };
    field.setAttribute('data-atom-faces', json);
    try { field.exactMarkup.sync(); } finally { fixture.redraw = null; }
    const count = fixture.writes - writes;
    if (count > 1) fixture.errors.push('More than one Selection write in a redraw');
    return [count, fixture.reassertions - reassertions];
  };
}

const editorSource = hostFixtureFile(new URL('../markup-editor.js', import.meta.url), 'utf8') + observeDraw;
const modules = new Map([
  ['markup-editor.js', editorSource],
  ...['navigation.js', 'atoms.js', 'geometry-glue.js'].map(name => [name, hostFixtureFile(new URL('../' + name, import.meta.url))]),
]);

async function withEditor(engine, source, run, mounted = empty) {
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
    const name = new URL(request.url).pathname.slice(1);
    if (modules.has(name)) return new Response(modules.get(name), { headers: { 'content-type': 'text/javascript' } });
    if (name === 'markup-editor.wasm') return new Response(wasm, { headers: { 'content-type': 'application/wasm' } });
    return new Response(`<!doctype html><meta charset="utf-8"><style>body { font: 16px/1.4 system-ui }</style>
      <p id="before">Before paragraph</p><textarea id="editor" markup="markdown" style="width:500px;height:120px"></textarea><button id="other">Other</button><p id="after">Following paragraph</p>
      <script type="module">
        window.exact = {};
        window.facts = [];
        window.field = document.getElementById('editor');
        field.value = ${JSON.stringify(source)};
        field.setAttribute('data-atoms', ${JSON.stringify(kinds)});
        field.setAttribute('data-atom-faces', ${JSON.stringify(mounted)});
        (${fixtureSetup})();
        await import('./markup-editor.js');
        const install = await exact.installMarkupEditor;
        window.field = install(field, { live: el => el.isConnected, select(el, payload) { window.facts.push(payload); window.onSelect?.(el, payload); }, replace(el) {
          el.addEventListener('input', () => { el.value = el.value; window.onEdit?.(); });
        } });
      </script>`, { headers: { 'content-type': 'text/html' } });
  } });
  let page;
  try {
    page = await (await suiteBrowser(engine)).newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${server.port}/`);
    await page.waitForFunction(() => !!window.field?.exactMarkup);
    await page.evaluate(() => field.focus());
    await run(page);
    expect([...errors, ...await page.evaluate(() => fixture.errors)]).toEqual([]);
  } finally {
    await page?.close();
    server.stop(true);
  }
}

// Wait one browser turn after layout so the queued document selectionchange can run.
const settle = page => page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve, 0))));
const state = page => page.evaluate(() => [field.value, field.selectionStart, field.selectionEnd, field.selectionDirection]);
const readSource = async page => (await state(page))[0];
const redraw = (page, face = ada) => page.evaluate(face => applyFaces(face), face);
async function select(page, from, to = from, direction = 'none') {
  await page.evaluate(args => field.setSelectionRange(...args), [from, to, direction]);
  await settle(page);
}
async function key(page, name) {
  if (/^[A-Z]$/.test(name)) await page.keyboard.type(name);
  else await page.keyboard.press(name);
  await settle(page);
}
const replaceText = (page, value = 'X') => page.evaluate(text => field.setRangeText(text), value);
const expectSource = async (page, source) => expect(await readSource(page)).toBe(source);

async function reporter(page, insert) {
  await page.evaluate(face => {
    window.onEdit = () => applyFaces(face);
    const text = field.firstChild.firstChild;
    getSelection().collapse(text, text.length);
  }, ada);
  await settle(page);
  await insert('x');
  await settle(page);
  const first = await state(page);
  expect(await page.locator('.exact-atom').textContent()).toBe('Ada');
  await insert('y');
  await settle(page);
  await expectSource(page, 'hi @ada therexy');
  expect(first).toEqual(['hi @ada therex', 14, 14, 'none']);
}

engineTest.chromium('Chromium: the next CDP input follows a face arriving from input', async () => {
  await withEditor('chromium', doc, async page => {
    const cdp = await page.context().newCDPSession(page);
    await reporter(page, text => cdp.send('Input.insertText', { text }));
  });
}, 60_000);

engineTest.chromium('Chromium: a face waits for composition to commit', async () => {
  await withEditor('chromium', doc, async page => {
    await select(page, 13);
    await page.evaluate(() => {
      window.compositionStarts = 0;
      field.addEventListener('compositionstart', () => compositionStarts++);
    });
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.imeSetComposition', { text: 'に', selectionStart: 1, selectionEnd: 1 });
    await redraw(page);
    expect(await page.locator('.exact-atom').count()).toBe(0);
    await cdp.send('Input.imeSetComposition', { text: 'にほ', selectionStart: 2, selectionEnd: 2 });
    await cdp.send('Input.insertText', { text: '日本' });
    await settle(page);
    expect(await page.locator('.exact-atom').textContent()).toBe('Ada');
    expect(await page.evaluate(() => compositionStarts)).toBe(1);
    await key(page, 'x');
    await expectSource(page, 'hi @ada there日本x');
  });
}, 60_000);

// Expected source is stated for each drive so a broken face-from-mount control cannot hide a regression.
const cases = [
  ['A1.1 range over heading syntax on another line', '# Heading\nhi @ada there', 'Heading\nhi @ada there', async p => {
    await select(p, 0, 2);
    await redraw(p);
    await settle(p);
    await replaceText(p, '');
  }],
  ['A1.1t range over heading syntax before visible text', '# Head @ada there', 'Head @ada there', async p => {
    await select(p, 0, 2);
    await redraw(p);
    await settle(p);
    await replaceText(p, '');
  }],
  ['A2.1 caret before a citation on another line', `**${cite}**\n${doc}`, '**x[Q](cite:1)**\nhi @ada there', async p => {
    await p.evaluate(() => getSelection().collapse(field.firstChild, 0));
    await settle(p);
    await redraw(p);
    await key(p, 'x');
  }],
  ['A2.2 collapse Select All and rename a citation in one task', `**${cite}**`, '**[Q](cite:1)x**', async p => {
    await key(p, 'ControlOrMeta+a');
    await p.evaluate(face => {
      const line = field.firstChild;
      getSelection().collapse(line, line.childNodes.length);
      applyFaces(face);
    }, quote2);
    await settle(p);
    await key(p, 'x');
  }, quote],
  ['A3.1 caret before a leading citation on the same line', `**${cite}** ${doc}`, '**x[Q](cite:1)** hi @ada there', async p => {
    await p.evaluate(() => getSelection().collapse(field.firstChild, 0));
    await settle(p);
    await redraw(p);
    await key(p, 'x');
  }],
  ['A3.2a a source range edit in the same task as the face', `**${cite}**\n${doc}`, 'X\nhi @ada there', async p => {
    await p.evaluate(face => {
      field.setSelectionRange(0, 15);
      applyFaces(face);
      field.setRangeText('X');
    }, ada);
  }],
  ['A3.2b collapse a range over closing bold syntax and draw a face in one task', 'hi @ada **bold**', 'hi @ada **boldx**', async p => {
    await p.evaluate(() => {
      const hidden = field.firstChild.lastChild.firstChild;
      getSelection().setBaseAndExtent(hidden, 0, hidden, 2);
    });
    await settle(p);
    await p.evaluate(face => {
      getSelection().collapse(field.querySelector('.md-b').firstChild, 4);
      applyFaces(face);
    }, ada);
    await settle(p);
    await key(p, 'x');
  }],
  ['A4.1 a source range over visible text after a leading pill', '@ada hi', 'x', async p => {
    // Matches origin/main with the face from mount (domSelection skips .exact-atom; queued in QUEUE.md).
    await select(p, 4, 7);
    await redraw(p);
    await settle(p);
    await key(p, 'x');
  }],
  ['A4.2 one end is the next line element', 'hi @ada\n# Head', 'hX# Head', async p => {
    await p.evaluate(face => {
      getSelection().setBaseAndExtent(field.firstChild.firstChild, 1, field.lastChild, 0);
      applyFaces(face);
    }, ada);
    await settle(p);
    await p.evaluate(() => field.setRangeText('X'));
  }],
  ['A4.4 blur, draw a face and place a source caret in one task', doc, 'hi @ada thxere', async p => {
    await blurAtEnd(p);
    await p.evaluate(face => { applyFaces(face); field.setSelectionRange(10, 10); }, ada);
    await refocusAndType(p);
  }],
  ['A5.1 Backspace over the trailing text after a label change', '@ada hi', '@ada', async p => {
    await p.evaluate(() => {
      const text = field.firstChild.lastChild;
      getSelection().setBaseAndExtent(text, 0, text, 3);
    });
    await settle(p);
    await redraw(p, ada2);
    await key(p, 'Backspace');
  }, ada],
  ['A5.3 caret on the editor and a label change on line two', 'a\n@ada hi', 'xa\n@ada hi', async p => {
    await p.evaluate(() => getSelection().collapse(field, 0));
    await settle(p);
    await redraw(p, ada2);
    await key(p, 'x');
  }, ada],
  ['A5.4 arrow from a line boundary after a label change', doc,
    { chromium: 'hiX @ada there', firefox: 'hi X@ada there', webkit: 'hiX @ada there' }, async p => {
    await p.evaluate(() => getSelection().collapse(field.firstChild, 1));
    await settle(p);
    await redraw(p, ada2);
    await settle(p);
    await key(p, 'ArrowLeft');
    await key(p, 'X');
  }, ada],
  ['G2 Shift+Tab refocus', doc, { chromium: 'hi @ada therey', firefox: 'hi @ada therey', webkit: 'yhi @ada there' }, async p => {
    await blurAtEnd(p);
    await redraw(p);
    await settle(p);
    await key(p, 'Shift+Tab');
    await key(p, 'y');
  }],
  ['G3.1 replace a range after the arriving face', doc, 'hi @ada Z', async p => {
    await select(p, 8, 13);
    await redraw(p);
    await settle(p);
    expect((await state(p)).slice(1, 3)).toEqual([8, 13]);
    await key(p, 'Z');
  }],
  ['G3.2 survive a citation label change before a source range edit', `**${cite}**\nplain`, `**${cite}X**\nplain`, async p => {
    // Matches origin/main with no label change (toDom(0) lands after the mounted pill at 13; Firefox jumped to 0 on redraw).
    await select(p, 0, 15);
    await redraw(p, quote2);
    await settle(p);
    expect((await state(p)).slice(1, 3)).toEqual([13, 13]);
    await p.evaluate(() => field.setRangeText('X'));
  }, quote],
  ['X1 replace a range spanning the arriving mention', doc, 'hZere', async p => {
    await select(p, 1, 10);
    await redraw(p);
    await settle(p);
    await key(p, 'Z');
  }],
  ['X1b backward range spanning the arriving mention', doc, 'hZere', async p => {
    await p.evaluate(face => {
      const text = field.firstChild.firstChild;
      getSelection().setBaseAndExtent(text, 10, text, 1);
      applyFaces(face);
    }, ada);
    await settle(p);
    expect((await state(p)).slice(1)).toEqual([1, 10, 'backward']);
    await key(p, 'Z');
  }],
  ['X1c PLACE expands a stored range partly inside the mention', doc, 'hi Zere', async p => {
    await select(p, 5, 10);
    expect(await redraw(p)).toEqual([1, 0]);
    await key(p, 'Z');
  }],
  ['X1d PLACE moves a stored caret inside the mention to the end', doc, 'hi @adaZ there', async p => {
    await select(p, 5);
    expect(await redraw(p)).toEqual([1, 0]);
    await key(p, 'Z');
  }],
  ['X3 replace Select All including hidden heading syntax', '# Head\nhi @ada there', 'Z', async p => {
    await key(p, 'ControlOrMeta+a');
    await redraw(p);
    await key(p, 'Z');
  }],
  ['X5 undo and redo with a face from input', doc, 'hi @ada therey', async p => {
    await select(p, 13);
    await p.evaluate(face => { window.onEdit = () => applyFaces(face); }, ada);
    await key(p, 'x');
    await key(p, 'ControlOrMeta+z');
    await expectSource(p, doc);
    await key(p, 'y');
    await key(p, 'ControlOrMeta+z');
    await key(p, 'ControlOrMeta+Shift+z');
  }],
  ['X6 redraw while blurred and refocus', doc, 'hi @ada therex', async p => {
    await blurAtEnd(p);
    await redraw(p);
    await refocusAndType(p);
  }],
  ['X10 two faces split one text node', 'x @ada y @bob z', 'x @ada yQ @bob z', async p => {
    await select(p, 8);
    await redraw(p, both);
    expect(await p.locator('.exact-atom').count()).toBe(2);
    await key(p, 'Q');
  }],
  ['R1 an arriving mention consumes both ends of a backward DOM selection', doc, 'hi x there', async p => {
    await select(p, 13);
    const result = await p.evaluate(face => {
      const text = field.firstChild.firstChild;
      getSelection().setBaseAndExtent(text, 6, text, 4);
      return [field.selectionStart, applyFaces(face), field.selectionStart, field.selectionEnd, field.selectionDirection];
    }, ada);
    expect(result).toEqual([13, [1, 0], 3, 7, 'backward']);
    await key(p, 'x');
  }],
  ['keeps an endpoint at the start of the editor across a face arrival', doc, 'x there', async p => {
    await p.evaluate(face => { getSelection().setBaseAndExtent(field, 0, field.firstChild.firstChild, 5); applyFaces(face); }, ada);
    await key(p, 'x');
  }],
  ['keeps a blurred source caret through a queued selectionchange', doc, 'hi @ada thereX', async p => {
    await select(p, 9, 12);
    await p.evaluate(face => {
      window.sourceSelections = [];
      field.addEventListener('selectionchange', () => sourceSelections.push([field.selectionStart, field.selectionEnd]));
      document.getElementById('other').focus();
      field.setSelectionRange(13, 13);
      applyFaces(face);
    }, ada);
    await settle(p);
    expect(await p.evaluate(() => sourceSelections)).toEqual([[13, 13]]);
    await replaceText(p);
  }],
  ['reads a native selection that survives blur', doc,
    { chromium: 'hi @ada tXe', firefox: 'hi @ada tXe', webkit: 'hi @ada thereX' }, async p => {
    await select(p, 13);
    await p.evaluate(face => {
      const text = field.firstChild.firstChild;
      getSelection().setBaseAndExtent(text, 9, text, 12);
      // WebKit clears this Range on blur before the face arrives.
      document.getElementById('other').focus();
      applyFaces(face);
    }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['preserves a stored endpoint inside hidden syntax across a face arrival', 'hi @ada **bold**', 'hi X*bold**', async p => {
    await select(p, 5, 9);
    await redraw(p);
    await replaceText(p);
  }],
  ['preserves the crate’s normalized native endpoint across a face arrival', 'hi @ada **bold**', 'hi Xbold**', async p => {
    await p.evaluate(() => { const [text, opener] = field.firstChild.childNodes; getSelection().setBaseAndExtent(text, 5, opener.firstChild, 1); });
    await settle(p);
    expect((await state(p)).slice(1, 3)).toEqual([5, 10]);
    await redraw(p);
    await replaceText(p);
  }],
  ['reads a backward DOM range made after a caret placement', doc, 'hi x there', async p => {
    const held = await p.evaluate(face => {
      field.setSelectionRange(7, 7);
      const text = field.firstChild.firstChild;
      getSelection().setBaseAndExtent(text, 6, text, 4);
      applyFaces(face);
      return [field.selectionStart, field.selectionEnd, field.selectionDirection];
    }, ada);
    expect(held).toEqual([3, 7, 'backward']);
    await key(p, 'x');
  }],
  ['respects a native caret moved just before the face', doc, 'hi @ada therex', async p => {
    await select(p, 5);
    await p.evaluate(face => { getSelection().collapse(field.firstChild.firstChild, 13); applyFaces(face); }, ada);
    await key(p, 'x');
  }],
  ['ArrowRight collapses a selection across the arriving mention', 'hi @ada **bold**', 'hi @ada x**bold**', async p => {
    await p.evaluate(face => { field.setSelectionRange(1, 10, 'forward'); applyFaces(face); }, ada);
    await key(p, 'ArrowRight');
    await key(p, 'x');
  }],
  ['same-task selection on another line survives blur and line rebuild', '**see @ada first**\ntail',
    { chromium: '**see @ada first**\ntXl', firefox: '**see @ada first**\ntXl', webkit: '**see @adaX first**\ntail' }, async p => {
    await select(p, 8);
    await p.evaluate(face => {
      const tail = field.lastChild.firstChild;
      getSelection().setBaseAndExtent(tail, 1, tail, 3);
      document.getElementById('other').focus();
      applyFaces(face);
    }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['a blurred source caret survives an arriving face that collapses the old DOM range', doc, 'hi @ada thereX', async p => {
    await select(p, 4, 6, 'forward');
    await p.evaluate(face => { document.getElementById('other').focus(); field.setSelectionRange(13, 13); applyFaces(face); }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['moving a DOM endpoint before closing delimiters is observed before a face redraw', 'hi @ada **bold**', 'hi X**', async p => {
    await select(p, 4, 16, 'forward');
    await p.evaluate(face => {
      const line = field.firstChild, afterBold = [...line.childNodes].indexOf(line.querySelector('.md-b')) + 1;
      getSelection().setBaseAndExtent(line.firstChild, 4, line, afterBold);
      applyFaces(face);
    }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['a range starting before a hidden heading prefix survives a face redraw', '# hi @ada there', 'Xere', async p => {
    await select(p, 0, 12);
    await redraw(p);
    await settle(p);
    await replaceText(p);
  }],
  ['withdrawing a leading face keeps a caret at the start of the first line', '@ada hi\nnext', 'X@ada hi\nnext', async p => {
    await select(p, 0);
    await redraw(p, empty);
    await settle(p);
    await replaceText(p);
  }, ada],
  ['a blurred styled line rebuild keeps the start caret on Shift+Tab', 'before **hi @ada there** after',
    'xbefore **hi @ada there** after', async p => {
    await select(p, 0);
    await p.locator('#other').focus();
    await settle(p);
    await redraw(p);
    await settle(p);
    await key(p, 'Shift+Tab');
    await key(p, 'x');
  }],
  ['a face arriving during a pointer gesture keeps a pending caret snap until release', '**bold**\nhas @ada here', '**bold**\nxhas @ada here', async p => {
    await p.evaluate(face => {
      field.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
      const line = field.firstChild;
      getSelection().collapse(line, line.childNodes.length);
      applyFaces(face);
    }, ada);
    await settle(p);
    await p.evaluate(() => window.dispatchEvent(new PointerEvent('pointerup', { button: 0, bubbles: true })));
    await settle(p);
    await key(p, 'ArrowRight');
    await key(p, 'x');
  }],
  ['a blurred D5 range expansion survives the redraw selectionchange', doc, 'hi Xere', async p => {
    await select(p, 5, 10);
    await p.evaluate(face => { document.getElementById('other').focus(); applyFaces(face); }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['same-task range, blur, source caret and arriving face keep the newer caret', doc, 'hi @ada thereX', async p => {
    await p.evaluate(face => {
      field.setSelectionRange(4, 6);
      document.getElementById('other').focus();
      field.setSelectionRange(13, 13);
      applyFaces(face);
    }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['a file-pill rebuild from a heading boundary keeps typing before the pill', '# [main.rs](src/main.rs) y\nlast', '# X[main.rs](src/main.rs) y\nlast', async p => {
    await p.evaluate(() => getSelection().setBaseAndExtent(field.firstChild, 0, field.lastChild.firstChild, 2));
    await settle(p);
    await redraw(p, faces(['[main.rs](src/main.rs)', 'main.rs']));
    await settle(p);
    await key(p, 'ArrowLeft');
    await key(p, 'X');
  }],
  ['a canceled pointerdown keeps a hidden-heading source selection', '# Head', 'XHead', async p => {
    await select(p, 0);
    await p.evaluate(() => {
      field.setSelectionRange(0, 2);
      field.addEventListener('pointerdown', e => e.preventDefault(), { capture: true });
    });
    const box = await p.locator('#editor').boundingBox();
    await p.mouse.click(box.x + 20, box.y + 10);
    await settle(p);
    await replaceText(p);
  }],
  ['R10-F1 an unrelated face keeps a pending bold placement echo across equivalent DOM points', 'hi **bold** words\n@ada', 'hi **X** words\n@ada', async p => {
    await p.evaluate(bob => {
      field.setSelectionRange(5, 9, 'forward');
      const line = field.firstChild;
      getSelection().setBaseAndExtent(line.firstChild, 3, line.querySelector('.md-b').firstChild, 4);
      applyFaces(bob);
    }, faces(['@bob', 'Bob']));
    await settle(p);
    await replaceText(p);
  }],
  ['R10-F1 present-then-absent face updates preserve a pending bold placement echo', 'hi **bold** words\n@ada ', 'hi **X** words\n@ada ', async p => {
    await p.evaluate(([f1, f2]) => {
      field.setSelectionRange(5, 9, 'forward');
      const line = field.firstChild;
      getSelection().setBaseAndExtent(line.firstChild, 3, line.querySelector('.md-b').firstChild, 4);
      applyFaces(f1);
      applyFaces(f2);
    }, [ada, both]);
    await settle(p);
    await replaceText(p);
  }],
  ['R10-F1 a rebuilt second line preserves a pending bold placement echo', 'hi **bold** words\n**@ada **', 'hi **X** words\n**@ada **', async p => {
    await p.evaluate(f1 => {
      field.setSelectionRange(5, 9, 'forward');
      const line = field.firstChild;
      getSelection().setBaseAndExtent(line.firstChild, 3, line.querySelector('.md-b').firstChild, 4);
      applyFaces(f1);
    }, ada);
    await settle(p);
    await replaceText(p);
  }],
  ['a no-op face update after a patch preserves patchEcho over a hidden heading', '# hi @ada there', 'Xere', async p => {
    await select(p, 0, 12, 'forward');
    await p.evaluate(([f1, f2]) => { applyFaces(f1); applyFaces(f2); }, [ada, both]);
    await settle(p);
    await replaceText(p);
  }],
  ['repeated withdraw-and-rearrive rebuilds keep the prior selection boundary', '**bold** @ada \n*em* @bob \nplain @cam ', '**bold**Xm* @bob \nplain @cam ', async p => {
    await p.evaluate(() => {
      const em = field.childNodes[1].querySelector('.md-i').firstChild;
      getSelection().setBaseAndExtent(em, 1, field.firstChild, 3);
    });
    await settle(p);
    await p.evaluate(([f1, f0]) => { applyFaces(f1); applyFaces(f0); applyFaces(f1); applyFaces(f0); }, [ada, empty]);
    await settle(p);
    await replaceText(p);
  }],
  ['setRangeText syncs a DOM caret move before selectionchange fires', 'abc', 'abcX', async p => {
    await select(p, 0);
    await p.evaluate(() => {
      const text = field.firstChild.firstChild;
      getSelection().collapse(text, 3);
      field.setRangeText('X');
    });
  }],
  ['typing after collapse(field, 0) inserts into the first line without an extra newline', '@ada hi', 'x@ada hi', async p => {
    await p.evaluate(() => getSelection().collapse(field, 0));
    await settle(p);
    await key(p, 'x');
  }],
];

async function blurAtEnd(page) {
  await select(page, 13);
  await page.locator('#other').focus();
  await settle(page);
}
async function refocusAndType(page) {
  await settle(page);
  await page.evaluate(() => field.focus());
  await settle(page);
  await key(page, 'x');
}

async function dragIntoPill(page, rename) {
  // The two labels must offer the same target for the native drag.
  await page.addStyleTag({ content: '.exact-atom { width: 100px }' });
  const [start, end] = await page.evaluate(() => {
    const text = field.firstChild.firstChild, range = document.createRange();
    range.setStart(text, 1);
    range.collapse(true);
    const caret = range.getBoundingClientRect();
    const pill = field.querySelector('.exact-atom').getBoundingClientRect();
    return [[caret.x, caret.y + caret.height / 2], [pill.right - 2, pill.y + pill.height / 2]];
  });
  await page.mouse.move(...start);
  await page.mouse.down();
  await page.mouse.move(...end, { steps: 5 });
  await page.mouse.up();
  await settle(page);
  if (rename) await redraw(page, ada2);
  await settle(page);
  await key(page, 'x');
  return readSource(page);
}

for (const engine of engines) {
  engineTest[engine](`${engine}: the next key follows a face arriving from input`, () =>
    withEditor(engine, doc, page => reporter(page, text => page.keyboard.press(text))), 60_000);
  for (const [name, source, expected, run, mounted] of cases) {
    engineTest[engine](`${engine}: ${name}`, () => withEditor(engine, source, async page => {
      await run(page);
      await expectSource(page, typeof expected === 'string' ? expected : expected[engine]);
    }, mounted), 60_000);
  }
  engineTest[engine](`${engine}: a label change after a pointer drag into a pill`, async () => {
    let control;
    await withEditor(engine, doc, async page => { control = await dragIntoPill(page, false); }, ada2);
    await withEditor(engine, doc, async page => { expect(await dragIntoPill(page, true)).toBe(control); }, ada);
    expect(control).toBe(engine === 'firefox' ? 'hxi @ada there' : 'hx there');
  }, 60_000);
  engineTest[engine](`${engine}: rebuilding the first line keeps the next line boundary`, async () => {
    const source = '**see @ada first**\nplain @ada next';
    const inNextLine = '**see @ada first**\nxplain @ada next';
    await withEditor(engine, source, async page => {
      for (const face of [empty, ada]) {
        for (const action of ['type', 'setRangeText']) {
          await prepare(page, source, empty);
          await page.evaluate(() => getSelection().collapse(field, 1));
          await settle(page);
          await redraw(page, face);
          await settle(page);
          const nextLine = source.indexOf('\n') + 1;
          expect((await state(page)).slice(1, 3)).toEqual([nextLine, nextLine]);
          const [edited] = await act(page, action);
          const expected = action === 'type' ? inNextLine : '**see @ada first**\nXplain @ada next';
          expect(edited).toBe(expected);
        }
      }
    });
  }, 60_000);
  engineTest[engine](`${engine}: Select All, value shortening, and cross-boundary rebuilds match origin/main`, () => withEditor(engine, 'hello world', async page => {
    // Select All (shortcut and .select()) and value shortening emit field selectionchange.
    await select(page, 3);
    await page.evaluate(() => {
      window.sc = [];
      field.addEventListener('selectionchange', () => sc.push([field.selectionStart, field.selectionEnd, field.selectionDirection]));
    });
    await key(page, 'ControlOrMeta+a');
    expect(await page.evaluate(() => sc.splice(0))).toEqual([[0, 11, 'none']]);
    await select(page, 3);
    await page.evaluate(() => { sc.length = 0; field.select(); });
    await settle(page);
    expect(await page.evaluate(() => sc.splice(0))).toEqual([[0, 11, 'none']]);
    await select(page, 11);
    await page.evaluate(() => { sc.length = 0; field.value = 'hi'; });
    await settle(page);
    expect(await page.evaluate(() => sc.splice(0))).toEqual([[2, 2, 'none']]);

    // Select All then shortening keeps the field selectionchange event in all engines.
    await prepare(page, '# Head', empty);
    await settle(page);
    await page.evaluate(() => { sc.length = 0; field.setSelectionRange(0, 2); field.select(); });
    await settle(page);
    await page.evaluate(() => { sc.length = 0; field.value = 'hi'; });
    await settle(page);
    expect(await page.evaluate(() => sc.splice(0))).toEqual([[0, 2, 'none']]);

    // Cross-boundary selection over a rebuilt styled line keeps the outside endpoint without collapsing.
    for (const dir of ['in-to-after', 'after-to-in', 'before-to-in', 'in-to-before']) {
      await prepare(page, '**hi @ada there**', empty);
      await settle(page);
      const res = await page.evaluate(([dir, face]) => {
        const bold = field.querySelector('.md-b').firstChild, at = bold.data.indexOf('there');
        const before = document.getElementById('before').firstChild, after = document.getElementById('after').firstChild;
        const s = getSelection();
        if (dir === 'in-to-after') s.setBaseAndExtent(bold, at, after, 4);
        if (dir === 'after-to-in') s.setBaseAndExtent(after, 4, bold, at);
        if (dir === 'before-to-in') s.setBaseAndExtent(before, 3, bold, at);
        if (dir === 'in-to-before') s.setBaseAndExtent(bold, at, before, 3);
        const crossed = field.contains(s.anchorNode) !== field.contains(s.focusNode);
        applyFaces(face);
        return { crossed, anchorText: s.anchorNode?.textContent, anchorOffset: s.anchorOffset,
          focusText: s.focusNode?.textContent, focusOffset: s.focusOffset };
      }, [dir, ada]);
      if (engine === 'webkit') continue; // WebKit confines Selection endpoints to the editing host.
      expect(res.crossed).toBe(true);
      if (dir === 'in-to-after') expect([res.focusText, res.focusOffset]).toEqual(['Following paragraph', 4]);
      if (dir === 'after-to-in') expect([res.anchorText, res.anchorOffset]).toEqual(['Following paragraph', 4]);
      if (dir === 'before-to-in') expect([res.anchorText, res.anchorOffset]).toEqual(['Before paragraph', 3]);
      if (dir === 'in-to-before') expect([res.focusText, res.focusOffset]).toEqual(['Before paragraph', 3]);
    }
  }), 60_000);
  engineTest[engine](`${engine}: blurred cross-boundary redraw, unchanged native edit, and outward atom patches`, () => withEditor(engine, '**xx @ada yy**', async page => {
    // Blurred cross-boundary face redraw keeps focus on the button and preserves backward direction.
    const focusInfo = await page.evaluate(face => {
      let clicks = 0, focusEvents = 0;
      const btn = document.getElementById('other');
      const onClick = () => clicks++;
      const onFocus = () => focusEvents++;
      btn.addEventListener('click', onClick);
      field.addEventListener('focus', onFocus);
      const bold = field.querySelector('.md-b').firstChild;
      const after = document.getElementById('after').firstChild;
      const s = getSelection();
      s.setBaseAndExtent(bold, 1, after, 4);
      btn.focus();
      applyFaces(face);
      window._f1 = { getClicks: () => clicks, cleanup: () => { btn.removeEventListener('click', onClick); field.removeEventListener('focus', onFocus); } };
      return { active: document.activeElement?.id, focusEvents };
    }, ada);
    await settle(page);
    await key(page, 'Space');
    const afterSpace = await page.evaluate(() => { const out = { active: document.activeElement?.id, clicks: window._f1.getClicks(), value: field.value }; window._f1.cleanup(); return out; });
    expect(focusInfo).toEqual({ active: 'other', focusEvents: 0 });
    expect(afterSpace).toEqual({ active: 'other', clicks: 1, value: '**xx @ada yy**' });

    // Blurred backward cross-boundary redraw on a styled line keeps the outside anchor and focus.
    await prepare(page, '**xx @ada yy**', empty);
    await settle(page);
    const backStyled = await page.evaluate(face => {
      const bold = field.querySelector('.md-b').firstChild, after = document.getElementById('after').firstChild, btn = document.getElementById('other'), s = getSelection();
      s.setBaseAndExtent(after, 4, bold, 1);
      btn.focus();
      applyFaces(face);
      const activeBefore = document.activeElement?.id;
      s.extend(after, 2);
      return { activeBefore, selected: s.toString(), activeAfter: document.activeElement?.id };
    }, ada);
    expect(backStyled).toEqual({ activeBefore: 'other', selected: 'll', activeAfter: 'other' });

    // Native edit leaving the source unchanged still normalizes a caret before hidden link syntax.
    // WebKit routes execCommand('insertText') through beforeinput, where typing inside a link keeps the caret inside.
    if (engine !== 'webkit') {
      for (const settled of [true, false]) {
        await prepare(page, '[word](url)', empty);
        await select(page, 4, 5);
        await page.evaluate(() => document.execCommand('insertText', false, 'd'));
        if (settled) await settle(page);
        expect((await state(page)).slice(1)).toEqual([11, 11, 'none']);
        await replaceText(page, 'X');
        await expectSource(page, '[word](url)X');
      }
    }

    // Plain-text patches apply the atom outward range rule on cross-boundary selections without Selection or Range writes.
    if (engine !== 'webkit') {
      for (const [source, from, dir, blur, expectPill] of [
        ['@ada there', 0, 'in-to-after', false, 'Ada'],
        ['@ada there', 0, 'after-to-in', false, 'Ada'],
        ['@ada there', 0, 'after-to-in', true, 'Ada'],
        ['@ada there', 2, 'in-to-after', false, 'Ada'],
        ['@ada there', 2, 'after-to-in', false, 'Ada'],
        ['@ada there', 2, 'in-to-after', true, 'Ada'],
        ['@ada there', 2, 'after-to-in', true, 'Ada'],
        ['@ada there', 4, 'in-to-after', false, null],
        ['@ada there', 4, 'after-to-in', true, null],
        ['hi @ada there', 5, 'in-to-after', false, 'Ada'],
        ['hi @ada there', 5, 'after-to-in', true, 'Ada'],
        ['hi @ada there', 5, 'before-to-in', false, 'Ada'],
        ['hi @ada there', 5, 'in-to-before', false, 'Ada'],
        ['hi @ada there', 5, 'before-to-in', true, 'Ada'],
        ['hi @ada there', 5, 'in-to-before', true, 'Ada'],
        ['hi @ada\nnext', 5, 'in-to-after', false, 'Ada'],
        ['hi @ada\nnext', 5, 'after-to-in', true, 'Ada'],
        ['# @ada there', 2, 'in-to-after', false, 'Ada'],
      ]) {
        await prepare(page, source, empty);
        await settle(page);
        const res = await page.evaluate(([from, dir, blur, face]) => {
          const text = [...field.firstChild.childNodes].find(n => n.nodeType === 3);
          const before = document.getElementById('before').firstChild, after = document.getElementById('after').firstChild;
          const btn = document.getElementById('other'), s = getSelection();
          if (dir === 'in-to-after') s.setBaseAndExtent(text, from, after, 4);
          if (dir === 'after-to-in') s.setBaseAndExtent(after, 4, text, from);
          if (dir === 'before-to-in') s.setBaseAndExtent(before, 3, text, from);
          if (dir === 'in-to-before') s.setBaseAndExtent(text, from, before, 3);
          if (blur) btn.focus();
          const [writes] = applyFaces(face);
          const r = s.rangeCount === 1 ? s.getRangeAt(0) : null;
          const d = document.createElement('div');
          if (r) d.append(r.cloneContents());
          const backward = !!(r && !r.collapsed && s.focusNode === r.startContainer && s.focusOffset === r.startOffset);
          const active = document.activeElement?.id;
          let extended = null;
          if (blur && dir === 'after-to-in') { s.extend(after, 2); extended = [s.toString(), document.activeElement?.id]; }
          return { writes, active, pill: d.querySelector('.exact-atom')?.textContent ?? null, backward, extended,
            startOut: r?.startContainer === before ? r.startOffset : null, endOut: r?.endContainer === after ? r.endOffset : null };
        }, [from, dir, blur, ada]);
        expect(res.writes).toBe(0);
        expect(res.pill).toBe(expectPill);
        expect(res.active).toBe(blur ? 'other' : 'editor');
        expect(res.backward).toBe(dir === 'after-to-in' || dir === 'in-to-before');
        if (res.extended) expect(res.extended).toEqual(['ll', 'other']);
        if (dir === 'in-to-after' || dir === 'after-to-in') expect(res.endOut).toBe(4);
        else expect(res.startOut).toBe(3);
      }
    }
  }), 60_000);
  engineTest[engine](`${engine}: select handler face updates and non-single-range redraws`, () => withEditor(engine, '**bold** words\nhi @ada @bob there', async page => {
    const bob = faces(['@bob', 'Bob']);
    // Moving into bold and delivering Ada in one task must not let Ada overwrite Bob set by `select`.
    for (const [replacement, expectedPill] of [[bob, ['@bob', 'Bob']], [ada2, ['@ada', 'Ada L']]]) {
      await prepare(page, '**bold** words\nhi @ada @bob there', empty);
      await select(page, 10);
      await page.evaluate(([first, second]) => {
        let switched = false;
        window.onSelect = (el, payload) => {
          if (!switched && payload.split('\n')[0].includes('bold')) {
            switched = true;
            el.setAttribute('data-atom-faces', second);
            el.exactMarkup.sync();
          }
        };
        getSelection().collapse(field.querySelector('.md-b').firstChild, 2);
        applyFaces(first);
        window.onSelect = null;
      }, [ada, replacement]);
      await settle(page);
      expect(await page.evaluate(() => [...field.querySelectorAll('.exact-atom')].map(n => [n.dataset.atomSource, n.textContent]))).toEqual([expectedPill]);
      await key(page, 'x');
      await expectSource(page, '**boxld** words\nhi @ada @bob there');
    }

    // Focused editor with no ranges follows origin/main: rebuilds without patching, places on PLACE, and fires one field selectionchange.
    await prepare(page, doc, empty);
    await select(page, 5);
    const noRange = await page.evaluate(face => {
      window.sc = [];
      const onSc = () => sc.push([field.selectionStart, field.selectionEnd]);
      field.addEventListener('selectionchange', onSc);
      getSelection().removeAllRanges();
      const patchesBefore = fixture.patches;
      const [writes, reassertions] = applyFaces(face);
      window.cleanupSc = () => field.removeEventListener('selectionchange', onSc);
      return { writes, reassertions, patches: fixture.patches - patchesBefore, rangeCount: getSelection().rangeCount,
        sel: [field.selectionStart, field.selectionEnd], pill: field.querySelector('.exact-atom')?.textContent ?? null };
    }, ada);
    await settle(page);
    expect(noRange).toEqual({ writes: 1, reassertions: 0, patches: 0, rangeCount: 1, sel: [7, 7], pill: 'Ada' });
    expect(await page.evaluate(() => { cleanupSc(); return sc; })).toEqual([[7, 7]]);

    // Blurred D5 range expansion fires one field selectionchange when a single Range survives blur (Chromium/Firefox);
    // WebKit clears the selection on blur (rangeCount === 0) and behaves as on origin/main.
    await prepare(page, doc, empty);
    await select(page, 5, 10);
    await page.evaluate(face => {
      window.sc = [];
      const onSc = () => sc.push([field.selectionStart, field.selectionEnd]);
      field.addEventListener('selectionchange', onSc);
      document.getElementById('other').focus();
      applyFaces(face);
      window.cleanupSc = () => field.removeEventListener('selectionchange', onSc);
    }, ada);
    await settle(page);
    expect(await page.evaluate(() => { cleanupSc(); return sc; })).toEqual(engine === 'webkit' ? [] : [[3, 10]]);

    // Cross-boundary selection survives a face redraw even when the stored caret was inside the arriving atom.
    if (engine !== 'webkit') {
      await prepare(page, doc, empty);
      await select(page, 5);
      const cross = await page.evaluate(face => {
        const text = field.firstChild.firstChild, after = document.getElementById('after').firstChild, s = getSelection();
        s.setBaseAndExtent(text, 8, after, 4);
        const [writes] = applyFaces(face);
        const r = s.rangeCount === 1 ? s.getRangeAt(0) : null;
        return { writes, endOut: r?.endContainer === after ? r.endOffset : null, startText: r?.startContainer?.data ?? null,
          startOffset: r?.startOffset ?? null, sel: [field.selectionStart, field.selectionEnd] };
      }, ada);
      expect(cross).toEqual({ writes: 0, endOut: 4, startText: ' there', startOffset: 1, sel: [7, 7] });

      // Updating an existing pill's paint, label, or icon keeps it in place so boundaries on the pill survive.
      const redAda = JSON.stringify([{ source: '@ada', label: 'Ada', color: '#ff0000' }]);
      const blueAda = JSON.stringify([{ source: '@ada', label: 'Ada', color: '#0000ff' }]);
      const iconUrl = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';
      const iconAda = JSON.stringify([{ source: '@ada', label: 'Ada L', icon: iconUrl }]);
      const plainAdaL = JSON.stringify([{ source: '@ada', label: 'Ada L' }]);
      for (const side of ['start-on-pill', 'end-on-pill']) {
        await prepare(page, '@ada there', redAda);
        await settle(page);
        const steps = await page.evaluate(([side, updates]) => {
          const pill = field.querySelector('.exact-atom');
          const before = document.getElementById('before').firstChild, after = document.getElementById('after').firstChild;
          const s = getSelection();
          if (side === 'start-on-pill') s.setBaseAndExtent(pill, 0, after, 4);
          else s.setBaseAndExtent(before, 3, pill, pill.childNodes.length);
          const read = () => {
            const d = document.createElement('div');
            d.append(s.getRangeAt(0).cloneContents());
            const cloned = d.querySelector('.exact-atom');
            return { sameNode: field.querySelector('.exact-atom') === pill, pill: cloned?.textContent ?? null,
              color: cloned?.style.color ?? null, hasImg: !!cloned?.querySelector('img') };
          };
          return updates.map(face => {
            const [writes] = applyFaces(face);
            return { writes, ...read() };
          });
        }, [side, [blueAda, iconAda, plainAdaL]]);
        expect(steps).toEqual([
          { writes: 0, sameNode: true, pill: 'Ada', color: 'rgb(0, 0, 255)', hasImg: false },
          { writes: 0, sameNode: true, pill: 'Ada L', color: '', hasImg: true },
          { writes: 0, sameNode: true, pill: 'Ada L', color: '', hasImg: false },
        ]);
      }
    }

    // Firefox multi-range selections: ordinary active-range edits work without atoms, and face redraws with >1 range match origin/main.
    if (engine === 'firefox') {
      await prepare(page, 'alpha bravo charlie', empty);
      await select(page, 19);
      await page.evaluate(() => {
        const text = field.firstChild.firstChild, s = getSelection();
        s.removeAllRanges();
        const r1 = document.createRange(); r1.setStart(text, 1); r1.setEnd(text, 4);
        const r2 = document.createRange(); r2.setStart(text, 6); r2.setEnd(text, 11);
        s.addRange(r1); s.addRange(r2);
      });
      await settle(page);
      await replaceText(page);
      await expectSource(page, 'alpha X charlie');

      // R13-A1: two ranges in @bob\n@abcdef tail followed by both faces and immediate setRangeText('X') match origin/main (@bob\nX).
      const bobAbcdef = faces(['@bob', 'Bob'], ['@abcdef', 'Abcdef']);
      const abcdef = faces(['@abcdef', 'Abcdef']);
      await prepare(page, '@bob\n@abcdef tail', empty);
      await page.evaluate(() => {
        const l1 = field.childNodes[1].firstChild, s = getSelection();
        s.removeAllRanges();
        const r0 = document.createRange(); r0.setStart(l1, 1); r0.setEnd(l1, 2);
        const r1 = document.createRange(); r1.setStart(l1, 4); r1.setEnd(l1, 12);
        s.addRange(r0); s.addRange(r1);
      });
      await settle(page);
      const r13a1 = await page.evaluate(face => {
        const patchesBefore = fixture.patches;
        const [writes, reassertions] = applyFaces(face);
        const before = [getSelection().rangeCount, field.selectionStart, field.selectionEnd, field.selectionDirection];
        field.setRangeText('X');
        return { patches: fixture.patches - patchesBefore, writes, reassertions, before, text: field.value };
      }, bobAbcdef);
      expect(r13a1).toEqual({ patches: 0, writes: 1, reassertions: 0, before: [1, 5, 17, 'forward'], text: '@bob\nX' });

      // R13-A2: with range 0..2 and caret 5, deleting the next word after face delivery leaves "hi @abcdef".
      await prepare(page, 'hi @abcdef there', empty);
      await page.evaluate(() => {
        const text = field.firstChild.firstChild, s = getSelection();
        s.removeAllRanges();
        const r0 = document.createRange(); r0.setStart(text, 0); r0.setEnd(text, 2);
        const r1 = document.createRange(); r1.setStart(text, 5); r1.setEnd(text, 5);
        s.addRange(r0); s.addRange(r1);
      });
      await settle(page);
      expect(await redraw(page, abcdef)).toEqual([1, 0]);
      await settle(page);
      expect(await page.evaluate(() => [getSelection().rangeCount, field.selectionStart, field.selectionEnd])).toEqual([1, 10, 10]);
      await key(page, deleteWordForward);
      await expectSource(page, 'hi @abcdef');

      // R13-B1: 5..6 (and 3-range 0..1, 7..8) plus caret 16 in hi @abcdef there, face delivery, and typing 'x' match origin/main.
      for (const [pairs, expectedCount] of [[[[5, 6], [16, 16]], 2], [[[0, 1], [7, 8], [16, 16]], 3]]) {
        await prepare(page, 'hi @abcdef there', empty);
        await page.evaluate(pairs => {
          const text = field.firstChild.firstChild, s = getSelection();
          s.removeAllRanges();
          for (const [a, b] of pairs) { const r = document.createRange(); r.setStart(text, a); r.setEnd(text, b); s.addRange(r); }
        }, pairs);
        await settle(page);
        expect(await redraw(page, abcdef)).toEqual([0, 0]);
        await settle(page);
        expect(await page.evaluate(() => [getSelection().rangeCount, field.selectionStart, field.selectionEnd])).toEqual([expectedCount, 0, 0]);
        await key(page, 'x');
        await expectSource(page, 'xhi @abcdef there');
      }

      // R12-F4: when one line rebuilds and detaches an endpoint while another line patches, patchEcho does not discard the resulting selectionchange.
      for (const [rangeSel, expectedSel, expectedText] of [
        [[9, 12], [0, 0], 'Xhi @bob there\nhi @ada there'],
        [[23, 26], [23, 26], 'hi @bob there\nhi @ada tXe'],
      ]) {
        await prepare(page, 'hi @bob there\nhi @ada there', bob);
        await select(page, ...rangeSel);
        await redraw(page, ada);
        await settle(page);
        expect(await page.evaluate(() => [field.selectionStart, field.selectionEnd])).toEqual(expectedSel);
        await replaceText(page);
        await expectSource(page, expectedText);
      }
    }

    // When any rebuilt line holds a selection endpoint, drop patches and replace the whole changed block as on origin/main.
    const expectedMixed = engine === 'firefox'
      ? { forward: [[0, 0], 'X**hi @ada xx**\nhi @bob tail'], reverse: [[0, 0], 'Xhi @bob tail\n**hi @ada xx**'],
          unchanged: [[0, 0], 'X**hi @ada xx**\nmiddle\n**hi @bob yy**'] }
      : { forward: [[11, 23], '**hi @ada xXtail'], reverse: [[8, 23], 'hi @bob Xxx**'],
          unchanged: [[11, 19], '**hi @ada xXle\n**hi @bob yy**'] };
    for (const [source, from, to, expected] of [
      ['**hi @ada xx**\nhi @bob tail', 11, 23, expectedMixed.forward],
      ['hi @bob tail\n**hi @ada xx**', 8, 23, expectedMixed.reverse],
      ['**hi @ada xx**\nmiddle\n**hi @bob yy**', 11, 19, expectedMixed.unchanged],
    ]) {
      await prepare(page, source, empty);
      await select(page, from, to);
      const patchesBefore = await page.evaluate(() => fixture.patches);
      await redraw(page, both);
      await settle(page);
      expect(await page.evaluate(() => [field.selectionStart, field.selectionEnd])).toEqual(expected[0]);
      await replaceText(page);
      await expectSource(page, expected[1]);
      expect(await page.evaluate(p => fixture.patches - p, patchesBefore)).toBe(0);
    }
    // Same-task selection + mixed redraw matches origin/main without throwing WebKit IndexSizeError.
    for (const [source, from, to, domSel, expectedText] of [
      ['**hi @ada xx**\nhi @bob tail', 11, 23, false, 'X**hi @ada xx**\nhi @bob tail'],
      ['**hi @ada xx**\nhi @bob tail', 11, 23, true, 'X**hi @ada xx**\nhi @bob tail'],
      ['hi @bob tail\n**hi @ada xx**', 8, 23, false, 'Xhi @bob tail\n**hi @ada xx**'],
    ]) {
      await prepare(page, source, empty);
      await settle(page);
      await page.evaluate(([from, to, domSel, face]) => {
        if (domSel) getSelection().setBaseAndExtent(field.childNodes[0].querySelector('.md-b').firstChild, 9, field.childNodes[1].firstChild, 8);
        else field.setSelectionRange(from, to);
        applyFaces(face);
      }, [from, to, domSel, both]);
      await settle(page);
      expect(await page.evaluate(() => [field.selectionStart, field.selectionEnd])).toEqual([0, 0]);
      await replaceText(page);
      await expectSource(page, expectedText);
    }
    // When both endpoints sit outside the rebuilt line (in patched lines or on editor boundaries), patching still runs and keeps the range.
    const all3 = faces(['@ada', 'Ada'], ['@bob', 'Bob'], ['@cam', 'Cam']);
    await prepare(page, 'hi @cam one\n**hi @ada xx**\nhi @bob tail', empty);
    await select(page, 3, 35);
    const patchesBefore3 = await page.evaluate(() => fixture.patches);
    await redraw(page, all3);
    await settle(page);
    expect(await page.evaluate(p => fixture.patches - p, patchesBefore3)).toBe(2);
    expect(await page.evaluate(() => [field.selectionStart, field.selectionEnd])).toEqual([3, 35]);
    await replaceText(page);
    await expectSource(page, 'hi Xtail');
    for (const [mode, expectedSel, expectedText] of [
      ['el0-line1', [0, 23], 'Xtail'],
      ['el0-el1', [0, 15], 'Xhi @bob tail'],
      ['el1-el2', [15, 27], '**hi @ada xx**\nX'],
    ]) {
      await prepare(page, '**hi @ada xx**\nhi @bob tail', empty);
      await settle(page);
      await page.evaluate(mode => {
        const s = getSelection();
        if (mode === 'el0-line1') s.setBaseAndExtent(field, 0, field.childNodes[1].firstChild, 8);
        else if (mode === 'el0-el1') s.setBaseAndExtent(field, 0, field, 1);
        else s.setBaseAndExtent(field, 1, field, 2);
      }, mode);
      await settle(page);
      await redraw(page, both);
      await settle(page);
      expect(await page.evaluate(() => [field.selectionStart, field.selectionEnd])).toEqual(expectedSel);
      await replaceText(page);
      await expectSource(page, expectedText);
    }

    // A selection intersecting a split plain-text node (or anchored in hidden syntax on that line) reasserts
    // without leaving WebKit's internal selection pointing past the shortened text node.
    const multiAtom = '*left* @ada **bold** @bob _fine_';
    for (const [dir, keyName, expectedText, expectedCaret] of [
      ['forward', 'Delete', '_fine_', 0],
      ['backward', 'Delete', '_fine_', 0],
      ['forward', 'Backspace', '_fine_', 0],
      ['forward', 'ArrowRight', multiAtom, 26],
    ]) {
      await prepare(page, multiAtom, empty);
      await select(page, 0, 27, dir);
      await redraw(page, both);
      await settle(page);
      await key(page, keyName);
      expect(await state(page)).toEqual([expectedText, expectedCaret, expectedCaret, 'none']);
    }
    await prepare(page, multiAtom, empty);
    await settle(page);
    await page.evaluate(face => { field.setSelectionRange(0, 27); applyFaces(face); }, both);
    await settle(page);
    await key(page, 'Delete');
    expect(await state(page)).toEqual(['_fine_', 0, 0, 'none']);
    await prepare(page, `top\n${multiAtom}\nbottom`, empty);
    await select(page, 0, 31);
    await redraw(page, both);
    await settle(page);
    await key(page, 'Delete');
    await expectSource(page, '_fine_\nbottom');
    for (const [collapsed, keyName, expected] of [
      [false, 'Delete', engine === 'firefox' ? ['*left* @ada **bold**', 12, 14, 'forward'] : ['*left* @ada **old**', 14, 14, 'none']],
      [false, 'ArrowLeft', ['*left* @ada **bold**', engine === 'firefox' ? 12 : 11, engine === 'firefox' ? 12 : 11, 'none']],
      [true, 'ArrowLeft', ['*left* @ada **bold**', engine === 'firefox' ? 12 : 11, engine === 'firefox' ? 12 : 11, 'none']],
    ]) {
      await prepare(page, '*left* @ada **bold**', empty);
      await settle(page);
      await page.evaluate(collapsed => {
        const stars = [...field.firstChild.querySelectorAll('.md-hide')].find(n => n.textContent === '**').firstChild;
        if (collapsed) getSelection().collapse(stars, 0);
        else getSelection().setBaseAndExtent(stars, 0, field.querySelector('.md-b').firstChild, 0);
      }, collapsed);
      await settle(page);
      await redraw(page, ada);
      await settle(page);
      await key(page, keyName);
      expect(await state(page)).toEqual(expected);
    }
  }), 60_000);
}

engineTest.firefox('firefox: 2-range and 3-range face changes match origin/main', async () => {
  const wrong = [];
  await withEditor('firefox', doc, async page => {
    for (const c of firefoxMultiRangeCases) {
      const actual = await runFirefoxMultiCase(page, c, settle);
      if (actual.counters.patches !== 0 || actual.counters.reassertions !== 0
        || !equal(actual.before, c.expected.before) || !equal(actual.after, c.expected.after)) {
        wrong.push({ name: c.name, actual, expected: c.expected });
      }
    }
  });
  console.log(`firefox multi-range vs origin/main: ${firefoxMultiRangeCases.length} 2- and 3-range cases, ${wrong.length} wrong`);
  expect(wrong).toEqual([]);
}, 90_000);

const sampleDocs = [doc, '@ada hi', 'hi @ada\nnext', '**[Q](cite:1)** hi @ada there', '# Head\nhi @ada there',
  'a\n@ada hi', 'hi @ada **bold**', 'x @ada y @bob z', '- item @ada one\n- two'];
const actions = ['type', 'backspace', 'left+type', 'right+type', 'setRangeText', 'refocus+type'];
const timings = ['same task', 'after selectionchange'];
function sample(candidates, count) {
  let seed = 278905;
  const pool = [...candidates];
  for (let i = 0; i < count; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    const j = i + seed % (pool.length - i);
    [pool[i], pool[j]] = [pool[j], pool[i]];
  }
  return pool.slice(0, count);
}

async function prepare(page, source, mount) {
  await page.evaluate(([source, mount]) => {
    field.focus();
    field.exactMarkup.setValue('');
    field.setAttribute('data-atom-faces', mount);
    field.exactMarkup.sync();
    field.exactMarkup.setValue(source);
    field.setSelectionRange(0, 0);
  }, [source, mount]);
}
async function act(page, action) {
  if (action === 'setRangeText') await page.evaluate(() => field.setRangeText('X'));
  else if (action === 'backspace') await page.keyboard.press('Backspace');
  else {
    if (action === 'refocus+type') {
      await page.locator('#other').focus();
      await settle(page);
      await page.evaluate(() => field.focus());
      await settle(page);
    }
    if (action === 'left+type') await page.keyboard.press('ArrowLeft');
    if (action === 'right+type') await page.keyboard.press('ArrowRight');
    await page.keyboard.press('x');
  }
  await settle(page);
  return (await state(page)).slice(0, 3);
}
function putSelection({ selection, point, face }) {
  if (selection) field.setSelectionRange(...selection);
  else {
    let node = field;
    for (const index of point.path) node = node.childNodes[index];
    getSelection().collapse(node, point.offset);
  }
  if (face) applyFaces(face);
}
const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);

for (const engine of engines) {
  engineTest[engine](`${engine}: seeded face redraw differential`, () => withEditor(engine, doc, async page => {
    const allA = [], allB = [];
    for (const source of sampleDocs) {
      const selections = Array.from({ length: source.length + 1 }, (_, at) => [at, at, 'none']);
      for (const [from, to] of [[0, 1], [0, source.length], [1, 10], [3, 7], [4, 6], [6, 9]]) {
        if (to <= source.length) selections.push([from, to, 'forward'], [from, to, 'backward']);
      }
      for (const selection of selections) for (const action of actions) for (const timing of timings) {
        allA.push({ source, selection, action, timing });
      }

      await prepare(page, source, empty);
      const points = await page.evaluate(() => {
        const points = [];
        const walk = (node, path) => {
          if (node.nodeType === Node.TEXT_NODE) {
            if (!node.parentElement.closest('.md-hide')) {
              for (let offset = 0; offset <= node.length; offset++) points.push({ path, offset });
            }
          } else if (!node.classList.contains('exact-atom')) {
            if (node === field || node.classList.contains('md-line')) {
              for (let offset = 0; offset <= node.childNodes.length; offset++) points.push({ path, offset });
            }
            [...node.childNodes].forEach((child, index) => walk(child, [...path, index]));
          }
        };
        walk(field, []);
        return points;
      });
      for (const point of points) for (const action of ['type', 'setRangeText']) for (const timing of timings) {
        allB.push({ source, point, action, timing });
      }
    }

    const hiddenSyntax = sampleDocs[3];
    const firefoxA = actions.map(action => ({ source: hiddenSyntax, selection: [13, 14, 'backward'], action, timing: timings[1] }));
    const firefoxB = allB.filter(({ source, point, action }) => !point.path.length && action === 'type'
      && ((source === '@ada hi' && point.offset === 0) || (source === 'a\n@ada hi' && point.offset === 1)));
    const runsA = [...sample(allA, 122), ...firefoxA];
    const runsB = [...sample(allB.filter(candidate => !firefoxB.includes(candidate)), 68), ...firefoxB];
    const wrong = [], knownFirefox = [];
    let d5 = 0;
    for (const run of [...runsA, ...runsB]) {
      const { source, selection, point, action, timing } = run;
      await prepare(page, source, selection ? both : empty);
      await page.evaluate(putSelection, { selection, point });
      await settle(page);
      const held = (await state(page)).slice(1, 3);
      const expected = await act(page, action);
      await prepare(page, source, empty);
      await page.evaluate(putSelection, { selection, point, face: timing === timings[0] ? both : undefined });
      if (timing === timings[1]) {
        await settle(page);
        await redraw(page, both);
      }
      await settle(page);
      const after = (await state(page)).slice(1, 3);
      const actual = await act(page, action);
      if (equal(expected, actual) && (!selection || equal(held, after))) continue;
      if (point && [...source.matchAll(/@(ada|bob)(?=\s)/g)].some(m => m.index < held[0] && held[0] < m.index + m[0].length)) {
        d5++;
      } else if (engine === 'firefox' && firefoxB.includes(run) && expected[0] === source.replace('@ada', 'x\n@ada')
          && actual[0] === source.replace('@ada', 'x@ada')) {
        knownFirefox.push(run);
      } else wrong.push({ ...run, held, after, expected, actual });
    }

    const { patches, reassertions } = await page.evaluate(() => fixture);
    console.log(`${engine}: ${runsA.length + runsB.length} runs, ${d5} D5 differences, ${wrong.length} unexpected, ${knownFirefox.length} known Firefox differences, ${patches} patched lines, ${reassertions} reassertions`);
    for (const run of knownFirefox) console.log('Firefox: ' + JSON.stringify(run));
    expect(wrong).toEqual([]);
    expect(patches).toBeGreaterThan(0);
    expect(reassertions).toBeGreaterThan(0);
  }), 90_000);
}

const selectionPrograms = [
  { source: '# Head\nhi @ada there', dom: { points: [[0, null, 0], [1, 'text', 2]], range: [0, 9, 'forward'] }, app: [10, 10, 'none'] },
  { source: 'hi @ada **bold**\ntail', dom: { points: [[0, 'b', 4], [0, 'hide', 1]], range: [8, 14, 'backward'] }, app: [17, 19, 'forward'] },
  { source: 'hi @ada there\nnext', dom: { points: [[1, 'text', 3], [1, 'text', 1]], range: [15, 17, 'backward'] }, app: [13, 13, 'none'] },
  { source: 'hi @ada there\nnext', dom: { points: [[1, null, 0], [1, null, 0]], range: [14, 14, 'none'] }, app: [0, 2, 'backward'] },
  { source: 'hi @ada there', dom: { points: [[0, 'tail', 2], [0, 'tail', 2]], range: [9, 9, 'none'] }, app: [4, 6, 'backward'] },
];
const selectionOrders = [
  ['app', 'dom', 'arrive', 'rename'],
  ['dom', 'blur', 'arrive', 'focus', 'rename'],
  ['dom', 'arrive', 'blur', 'app', 'rename'],
  ['arrive', 'app', 'dom', 'rename'],
  ['app', 'blur', 'arrive', 'rename'],
  ['arrive', 'rename', 'dom', 'app'],
];
const faceSteps = { arrive: ada, rename: ada2 };

function selectionRuns() {
  const candidates = [];
  for (const program of selectionPrograms) for (const order of selectionOrders) {
    for (let breaks = 0; breaks < 1 << (order.length - 1); breaks++) {
      const tasks = [[]];
      for (const [index, step] of order.entries()) {
        tasks.at(-1).push(step);
        if (breaks & (1 << index)) tasks.push([]);
      }
      candidates.push({ ...program, tasks });
    }
  }
  return sample(candidates, 60);
}

function modelSelection({ source, dom, app, tasks }, engine) {
  const start = source.indexOf('@ada'), end = start + '@ada'.length;
  const inside = offset => start < offset && offset < end;
  let range = [source.startsWith('# ') ? 2 : 0, source.startsWith('# ') ? 2 : 0, 'none'], faced = false;
  const project = ([from, to, direction]) => faced
    ? [inside(from) ? from === to ? end : start : from, inside(to) ? end : to, direction]
    : [from, to, direction];
  for (const task of tasks) for (const [index, step] of task.entries()) {
    if (step === 'app') range = project(app);
    if (step === 'dom' && !(engine === 'webkit' && task[index + 1] === 'blur')) range = project(dom.range);
    if (step === 'arrive') { faced = true; range = project(range); }
  }
  return { text: source.slice(0, range[0]) + 'X' + source.slice(range[1]), range };
}

async function runSelection(page, { source, dom, app, tasks }) {
  await prepare(page, source, empty);
  return page.evaluate(async ({ tasks, app, points, faces }) => {
    const point = ([lineIndex, kind, offset]) => {
      const line = field.childNodes[lineIndex];
      if (!kind) return [line, offset];
      if (kind === 'b') return [line.querySelector('.md-b').firstChild, offset];
      if (kind === 'hide') return [line.querySelector('.md-b').previousSibling.firstChild, offset];
      if (kind === 'tail') { const text = line.lastChild; return [text, text.length - ' there'.length + offset]; }
      return [line.firstChild, offset];
    };
    for (const task of tasks) {
      for (const step of task) {
        if (step === 'dom') getSelection().setBaseAndExtent(...point(points[0]), ...point(points[1]));
        else if (step === 'app') field.setSelectionRange(...app);
        else if (step === 'blur') document.getElementById('other').focus();
        else if (step === 'focus') field.focus();
        else applyFaces(faces[step]);
      }
      await new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
    }
    const range = [field.selectionStart, field.selectionEnd, field.selectionDirection];
    field.setRangeText('X');
    return { text: field.value, range };
  }, { tasks, app, points: dom.points, faces: faceSteps });
}

for (const engine of engines) {
  engineTest[engine](`${engine}: seeded patched face redraws preserve newest selection`, () => withEditor(engine, doc, async page => {
    const wrong = [];
    let count = 0;
    for (const run of selectionRuns()) {
      count++;
      const expected = modelSelection(run, engine), actual = await runSelection(page, run);
      if (!equal(expected, actual)) wrong.push({ source: run.source, tasks: run.tasks, expected, actual });
    }
    console.log(`${engine}: ${count} selection sequences, ${wrong.length} wrong`);
    expect(wrong).toEqual([]);
  }), 90_000);
}

for (const engine of engines) {
  engineTest[engine](`${engine}: model-based atom redraw sequences keep every surviving selection end`, () => withEditor(engine, doc, async page => {
    const cases = modelSeeds.flatMap(seed => generateModelCases(engine, seed, 70));
    const wrong = [];
    let evaluated = 0;
    for (const c of cases) {
      const actual = await runModelCase(page, c, key, readSource);
      if (actual.skip) continue;
      evaluated++;
      const expected = predictModelCase(c, actual.initial);
      const selOk = equal(actual.sel, expected.range);
      const textOk = !expected.checkText || actual.text === expected.text;
      if (!selOk || !textOk) {
        wrong.push({ seed: c.seed, index: c.index, source: c.source, mount: c.mount, init: c.init, steps: c.steps, end: c.end, expected, actual });
      }
    }
    console.log(`${engine}: ${evaluated} model sequences across seeds ${modelSeeds.join(',')}, ${wrong.length} wrong`);
    expect(wrong).toEqual([]);
  }), 180_000);

  engineTest[engine](`${engine}: closing-marker caret survives face arrival and autocorrect replaces its target range (#2789)`, () => withEditor(engine, 'hi @ada ~~b~', async page => {
    // 1. Typing the final `~` closes `~~b~~`; `@ada` arriving from input keeps the caret outside.
    await select(page, 12);
    await page.evaluate(face => { window.onEdit = () => applyFaces(face); }, ada);
    await page.keyboard.type('~');
    await settle(page);
    await page.evaluate(() => { window.onEdit = null; });
    expect(await state(page)).toEqual(['hi @ada ~~b~~', 13, 13, 'none']);
    expect(await page.locator('.exact-atom').textContent()).toBe('Ada');
    await page.keyboard.type('x');
    await settle(page);
    await expectSource(page, 'hi @ada ~~b~~x');

    // 2. Async face arrival after settle (with 0 Selection writes during patch redraw) keeps the caret outside.
    await prepare(page, 'hi @ada ~~b~', empty);
    await select(page, 12);
    await page.keyboard.type('~');
    await settle(page);
    expect(await state(page)).toEqual(['hi @ada ~~b~~', 13, 13, 'none']);
    expect(await redraw(page, ada)).toEqual([0, 0]);
    await settle(page);
    expect(await state(page)).toEqual(['hi @ada ~~b~~', 13, 13, 'none']);
    await page.keyboard.type('x');
    await settle(page);
    await expectSource(page, 'hi @ada ~~b~~x');

    // 3. Autocorrect (`insertReplacementText`) after a closing marker replaces its target range instead of appending.
    for (const viaTransfer of [false, true]) {
      await prepare(page, 'hi @ada ~~helo~', empty);
      await select(page, 15);
      await page.keyboard.type('~');
      await settle(page);
      expect(await state(page)).toEqual(['hi @ada ~~helo~~', 16, 16, 'none']);
      await redraw(page, ada);
      await settle(page);
      await page.evaluate(viaTransfer => {
        const text = field.querySelector('.md-s').firstChild;
        const target = new StaticRange({ startContainer: text, startOffset: 0, endContainer: text, endOffset: text.length });
        const init = { bubbles: true, cancelable: true, inputType: 'insertReplacementText', targetRanges: [target] };
        let dt = null;
        if (viaTransfer) { dt = new DataTransfer(); dt.setData('text/plain', 'hello'); init.dataTransfer = dt; }
        else init.data = 'hello';
        const ev = new InputEvent('beforeinput', init);
        // WebKit's InputEvent constructor ignores `targetRanges` and `dataTransfer`; native autocorrect populates both.
        if (!ev.getTargetRanges().length) Object.defineProperty(ev, 'getTargetRanges', { value: () => [target] });
        if (dt && !ev.dataTransfer) Object.defineProperty(ev, 'dataTransfer', { value: dt });
        field.dispatchEvent(ev);
      }, viaTransfer);
      await settle(page);
      expect(await state(page)).toEqual(['hi @ada ~~hello~~', 15, 15, 'none']);
    }
  }), 60_000);
}
