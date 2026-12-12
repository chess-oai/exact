// Model-based property test helpers for web Markdown atom face redraws: a change of atoms alone
// moves no single-range selection end outside an arriving atom's source, across equivalent DOM
// positions, emphasis markers, newlines, and 1-3 tokens. Multi-range Firefox selections follow main.

const modelDocs = [
  'hi **bold** words\n@ada ', 'hi **bold** words\n@ada', 'one\nhi @ada there', 'hi @ada **bold**',
  '# Head\nhi @ada there', '# hi @ada there', '*em* @ada **bold**\n@bob tail',
  'x @ada y @bob z @cam w', '**bold** @ada \n*em* @bob \nplain @cam ', '@ada hi\nnext', 'hi @ada there',
];
export const modelSeeds = [278911, 278912, 278913, 93251];

function nextRand(state) { state.s = (Math.imul(state.s, 1664525) + 1013904223) >>> 0; return state.s; }

function modelSpans(source, active) {
  const atoms = [], hidden = [];
  for (const m of source.matchAll(/@(ada|bob|cam)/g)) {
    const s = m.index, e = s + m[0].length;
    if ((s === 0 || /\s/.test(source[s - 1])) && e < source.length && /\s/.test(source[e]) && active.has(m[0])) atoms.push([s, e]);
  }
  let at = 0;
  for (const line of source.split('\n')) {
    if (line.startsWith('# ')) hidden.push([at, at + 2]);
    for (const m of line.matchAll(/\*\*([^*]+)\*\*/g)) hidden.push([at + m.index, at + m.index + 2], [at + m.index + m[0].length - 2, at + m.index + m[0].length]);
    for (const m of line.matchAll(/(?<!\*)\*([^*]+)\*(?!\*)/g)) hidden.push([at + m.index, at + m.index + 1], [at + m.index + m[0].length - 1, at + m.index + m[0].length]);
    at += line.length + 1;
  }
  return { atoms, hidden: hidden.sort((a, b) => a[0] - b[0]) };
}

function visibleBounds(source, active) {
  const { atoms, hidden } = modelSpans(source, active);
  const covered = i => source[i] === '\n' || atoms.some(([a, b]) => a <= i && i < b) || hidden.some(([a, b]) => a <= i && i < b);
  let first = -1, last = -1;
  for (let i = 0; i < source.length; i++) if (!covered(i)) { if (first < 0) first = i; last = i + 1; }
  return first < 0 ? null : [first, last];
}

// Mirrors domSelection's visible Select All rule: a non-collapsed DOM selection covering every
// visible non-atom text character owns hidden syntax too.
function applyVisibleSelectAll(from, to, source, active) {
  if (from === to) return [from, to];
  const bounds = visibleBounds(source, active);
  return bounds && from <= bounds[0] && to >= bounds[1] ? [0, source.length] : [from, to];
}

export function generateModelCases(_engine, seed, count) {
  const rng = { s: seed >>> 0 }, pick = a => a[nextRand(rng) % a.length], out = [];
  for (let i = 0; i < count; i++) {
    const source = pick(modelDocs), len = source.length;
    const present = [...new Set([...source.matchAll(/@(ada|bob|cam)(?=\s)/g)].map(m => m[0]))];
    const mount = present.length && nextRand(rng) % 5 === 0 ? [[present[0], present[0].slice(1)]] : [];
    const mode = pick(['app', 'app+domAlt', 'app+domAlt', 'dom']);
    const a = nextRand(rng) % (len + 1), b = nextRand(rng) % (len + 1);
    const from = Math.min(a, b), to = Math.max(a, b), dir = from === to ? 'none' : pick(['forward', 'backward']);
    const init = mode === 'app+domAlt' ? { kind: 'app+domAlt', app: [from, to, dir], alt: nextRand(rng) % 17 }
      : mode === 'app' ? { kind: 'app', app: [from, to, dir], settle: nextRand(rng) % 2 === 0 }
      : { kind: 'dom', a, b: nextRand(rng) % 3 === 0 ? a : b, altA: nextRand(rng) % 11, altB: nextRand(rng) % 11, settle: nextRand(rng) % 2 === 0 };
    const cur = new Map(mount.map(([k, l]) => [k, [k, l, '']])), steps = [];
    const nSteps = 1 + nextRand(rng) % 4;
    for (let s = 0; s < nSteps; s++) {
      const op = nextRand(rng) % 6;
      if (op <= 1 && present.length) {
        const tok = pick(present), prev = cur.get(tok);
        cur.set(tok, prev ? [tok, prev[1] + '!', prev[2] ? '' : '#0000ff'] : [tok, tok.slice(1).toUpperCase(), '']);
        steps.push({ op: 'face', map: [...cur.values()] });
      } else if (op === 2) {
        const tok = pick(['@zoe', '@missing']);
        if (cur.has(tok)) cur.delete(tok); else cur.set(tok, [tok, 'Absent', '']);
        steps.push({ op: 'face', map: [...cur.values()] });
      } else if (op === 3) steps.push({ op: 'settle' });
      else if (op === 4) steps.push({ op: 'frame' });
      else steps.push({ op: 'microtask' });
    }
    if (!steps.some(st => st.op === 'face')) {
      const tok = present[0] || '@zoe';
      cur.set(tok, [tok, tok.slice(1).toUpperCase(), '']);
      steps.unshift({ op: 'face', map: [...cur.values()] });
    }
    out.push({ seed, index: i, source, mount, init, steps, end: nextRand(rng) % 2 === 0 ? 'setRangeText' : 'type' });
  }
  return out;
}

export function predictModelCase(c, [from, to]) {
  const active = new Set(c.mount.map(([k]) => k));
  const canonical = (p, atoms, hidden) => {
    for (const [a, b] of atoms) if (a < p && p < b) return b;
    for (const [a, b] of hidden) if (a <= p && p <= b) return c.source.slice(a, b) === '# ' ? b : a;
    return p;
  };
  if (c.init.kind === 'dom') [from, to] = applyVisibleSelectAll(from, to, c.source, active);
  if (from === to) {
    const { atoms, hidden } = modelSpans(c.source, active);
    from = to = canonical(from, atoms, hidden);
  }
  for (const step of c.steps) {
    if (step.op !== 'face') continue;
    active.clear();
    for (const [k] of step.map) active.add(k);
    const { atoms, hidden } = modelSpans(c.source, active);
    if (from === to) from = to = canonical(from, atoms, hidden);
    else for (const [a, b] of atoms) { if (a < from && from < b) from = a; if (a < to && to < b) to = b; }
  }
  const { hidden } = modelSpans(c.source, active);
  const touchesHidden = hidden.some(([a, b]) => from === to ? a <= from && from <= b : from < b && a < to);
  const [visFrom, visTo] = applyVisibleSelectAll(from, to, c.source, active);
  const allVisible = visFrom !== from || visTo !== to;
  return { range: [from, to], text: c.source.slice(0, from) + (c.end === 'setRangeText' ? 'X' : 'x') + c.source.slice(to),
    checkText: c.end === 'setRangeText' || (!touchesHidden && !allVisible) };
}

export async function runModelCase(page, c, key, readSource) {
  const res = await page.evaluate(async c => {
    const wait = () => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
    const json = m => JSON.stringify(m.map(([source, label, color]) => color ? { source, label, color } : { source, label }));
    field.focus();
    field.exactMarkup.setValue('');
    field.setAttribute('data-atom-faces', json(c.mount));
    field.exactMarkup.sync();
    field.exactMarkup.setValue(c.source);
    field.setSelectionRange(0, 0);
    await wait();
    const lines = [...field.childNodes], starts = [];
    for (let at = 0, i = 0; i < lines.length; i++) {
      starts.push(at);
      at += [...lines[i].childNodes].map(k => (k.nodeType === 1 && k.classList.contains('exact-atom')) || k.nodeName === 'BR' ? '' : k.textContent).join('').length + 1;
    }
    const toSrc = (node, offset) => {
      if (node === field) return offset >= lines.length ? c.source.length : starts[offset] ?? 0;
      const line = (node.nodeType === 3 ? node.parentElement : node)?.closest('.md-line'), idx = lines.indexOf(line);
      if (idx < 0) return 0;
      let p = 0;
      for (const [i, kid] of [...line.childNodes].entries()) {
        const island = kid.nodeType === 1 && kid.classList.contains('exact-atom'), len = island || kid.nodeName === 'BR' ? 0 : kid.textContent.length;
        if (node === line && offset === i) return starts[idx] + p + (line.childNodes[i - 1]?.classList?.contains('exact-atom') ? len : 0);
        if (kid === node || kid.contains(node)) {
          if (island) return starts[idx] + p + (kid.nextSibling?.textContent.length ?? 0);
          if (kid.exactIsland) return starts[idx] + p + len;
          const r = document.createRange(); r.setStart(kid, 0); r.setEnd(node, offset);
          return starts[idx] + p + r.toString().length;
        }
        p += len;
      }
      return starts[idx] + p;
    };
    const pts = [], hidden = [], atoms = [];
    for (let li = 0, cur = 0; li < lines.length; li++, cur++) {
      const line = lines[li];
      for (let ci = 0; ci <= line.childNodes.length; ci++) pts.push({ node: line, offset: ci, src: toSrc(line, ci) });
      const w = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
      for (let t = w.nextNode(); t; t = w.nextNode()) if (!t.parentElement.closest('.md-hide, .exact-atom')) {
        for (let o = 0; o <= t.data.length; o++) pts.push({ node: t, offset: o, src: toSrc(t, o) });
      }
      for (const kid of line.childNodes) {
        if ((kid.nodeType === 1 && kid.classList.contains('exact-atom')) || kid.nodeName === 'BR') continue;
        const len = kid.textContent.length;
        if (kid.nodeType === 1 && kid.classList.contains('md-hide')) (kid.exactIsland ? atoms : hidden).push([cur, cur + len]);
        cur += len;
      }
    }
    const vis = p => {
      for (const [a, b] of atoms) if (a < p && p < b) { p = b; break; }
      let hide = 0;
      for (const [a, b] of atoms) if (b <= p) hide += b - a - 1;
      for (const [a, b] of hidden) hide += b <= p ? b - a : a < p ? p - a : 0;
      return p - hide;
    };
    const find = (src, alt = 0) => {
      const exact = pts.filter(p => p.src === src);
      if (exact.length) return exact[alt % exact.length];
      const same = pts.filter(p => vis(p.src) === vis(src));
      return same.length ? same[alt % same.length] : null;
    };
    const s = getSelection();
    let initial;
    if (c.init.kind === 'app') {
      field.setSelectionRange(...c.init.app);
      if (c.init.settle) await wait();
      initial = [field.selectionStart, field.selectionEnd];
    } else if (c.init.kind === 'app+domAlt') {
      field.setSelectionRange(...c.init.app);
      const [af, at, ad] = [field.selectionStart, field.selectionEnd, field.selectionDirection];
      const aSrc = ad === 'backward' ? at : af, fSrc = ad === 'backward' ? af : at;
      const alt = (src, cn, co, k) => {
        const cands = pts.filter(p => vis(p.src) === vis(src) && !(p.node === cn && p.offset === co));
        const pool = cands.filter(p => p.src !== src);
        const list = pool.length ? pool : cands;
        return list.length ? list[k % list.length] : { node: cn, offset: co };
      };
      const aPt = alt(aSrc, s.anchorNode, s.anchorOffset, c.init.alt), fPt = alt(fSrc, s.focusNode, s.focusOffset, c.init.alt + 1);
      s.setBaseAndExtent(aPt.node, aPt.offset, fPt.node, fPt.offset);
      initial = [af, at];
    } else {
      const aPt = find(c.init.a, c.init.altA), fPt = find(c.init.b, c.init.altB);
      if (!aPt || !fPt) return { skip: true };
      s.setBaseAndExtent(aPt.node, aPt.offset, fPt.node, fPt.offset);
      if (c.init.settle) { await wait(); initial = [field.selectionStart, field.selectionEnd]; }
      else initial = [Math.min(aPt.src, fPt.src), Math.max(aPt.src, fPt.src)];
    }
    for (const step of c.steps) {
      if (step.op === 'face') applyFaces(json(step.map));
      else if (step.op === 'settle') await wait();
      else if (step.op === 'frame') await new Promise(r => requestAnimationFrame(() => r()));
      else await Promise.resolve();
    }
    await wait();
    const sel = [field.selectionStart, field.selectionEnd];
    if (c.end === 'setRangeText') { field.setRangeText('X'); return { skip: false, initial, sel, text: field.value }; }
    return { skip: false, initial, sel, text: null };
  }, c);
  if (!res.skip && c.end === 'type') { await key(page, 'x'); res.text = await readSource(page); }
  return res;
}

const faceJson = (...pairs) => JSON.stringify(pairs.map(([source, label, color]) => color ? { source, label, color } : { source, label }));
const fEmpty = faceJson(), fAda = faceJson(['@ada', 'Ada']), fAda2 = faceJson(['@ada', 'Ada L']);
const fAdaBlue = faceJson(['@ada', 'Ada', '#0000ff']), fBoth = faceJson(['@ada', 'Ada'], ['@bob', 'Bob']);
const fAbcdef = faceJson(['@abcdef', 'Abcdef']), fBobAbcdef = faceJson(['@bob', 'Bob'], ['@abcdef', 'Abcdef']);
const fTwo = faceJson(['@abcdef', 'Abcdef'], ['@ghijkl', 'Ghijkl']);

export const deleteWordForward = process.platform === 'darwin' ? 'Alt+Delete' : 'Control+Delete';

// Firefox 2-range and 3-range cases with expected [rangeCount, start, end, dir] before edit and
// [value, start, end, dir, rangeCount] after edit recorded directly from origin/main.
export const firefoxMultiRangeCases = [
  { name: 'R13-A1 immediate', src: '@bob\n@abcdef tail', mount: fEmpty, stored: 0, ranges: [[1, 1, 1, 2], [1, 4, 1, 12]], settleBefore: true, face: fBobAbcdef, settleAfter: false, edit: 'setRangeText', expected: { before: [1, 5, 17, 'forward'], after: ['@bob\nX', 0, 6, 'forward', 1] } },
  { name: 'R13-A1 settled', src: '@bob\n@abcdef tail', mount: fEmpty, stored: 0, ranges: [[1, 1, 1, 2], [1, 4, 1, 12]], settleBefore: true, face: fBobAbcdef, settleAfter: true, edit: 'setRangeText', expected: { before: [1, 0, 17, 'forward'], after: ['X', 0, 1, 'none', 1] } },
  { name: 'R13-A2 delete word', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 5, 0, 5]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: deleteWordForward, expected: { before: [1, 10, 10, 'none'], after: ['hi @abcdef', 10, 10, 'none', 1] } },
  { name: 'R13-A2 unsettled', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 5, 0, 5]], settleBefore: false, face: fAbcdef, settleAfter: true, edit: deleteWordForward, expected: { before: [2, 0, 0, 'none'], after: ['i @abcdef there', 0, 0, 'none', 1] } },
  { name: 'R13-B1 2-range type x', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 5, 0, 6], [0, 16, 0, 16]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'x', expected: { before: [2, 0, 0, 'none'], after: ['xhi @abcdef there', 1, 1, 'none', 1] } },
  { name: 'R13-B1 3-range type x', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 1], [0, 7, 0, 8], [0, 16, 0, 16]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'x', expected: { before: [3, 0, 0, 'none'], after: ['xhi @abcdef there', 1, 1, 'none', 1] } },
  { name: '2r plain arrival settled setRangeText', src: 'hi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 8, 0, 13]], settleBefore: true, face: fAda, settleAfter: true, edit: 'setRangeText', expected: { before: [2, 0, 0, 'none'], after: ['Xhi @ada there', 0, 0, 'none', 1] } },
  { name: '2r plain arrival unsettled type x', src: 'hi @ada there', mount: fEmpty, stored: 13, ranges: [[0, 0, 0, 2], [0, 4, 0, 6]], settleBefore: false, face: fAda, settleAfter: true, edit: 'x', expected: { before: [2, 0, 0, 'none'], after: ['xhi @ada there', 1, 1, 'none', 1] } },
  { name: '2r plain arrival caret inside atom Backspace', src: 'hi @ada there', mount: fEmpty, stored: 5, ranges: [[0, 0, 0, 2], [0, 5, 0, 5]], settleBefore: true, face: fAda, settleAfter: true, edit: 'Backspace', expected: { before: [1, 7, 7, 'none'], after: ['hi  there', 3, 3, 'none', 1] } },
  { name: '2r plain arrival backward active', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 7, 0, 8], [0, 6, 0, 4]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'setRangeText', expected: { before: [1, 3, 10, 'backward'], after: ['hi X there', 3, 4, 'none', 1] } },
  { name: '2r label change Backspace', src: '@ada hi there', mount: fAda, stored: 0, ranges: [[0, 0, 0, 0], [0, 5, 0, 7]], settleBefore: true, face: fAda2, settleAfter: true, edit: 'Backspace', domText: true, expected: { before: [2, 0, 0, 'none'], after: ['@ada hi there', 0, 0, 'none', 2] } },
  { name: '2r paint change setRangeText', src: 'hi @ada there', mount: fAda, stored: 0, ranges: [[0, 0, 0, 2], [0, 8, 0, 13]], settleBefore: true, face: fAdaBlue, settleAfter: true, edit: 'setRangeText', domText: true, expected: { before: [2, 0, 0, 'none'], after: ['Xhi @ada there', 0, 0, 'none', 1] } },
  { name: '2r withdrawal setRangeText', src: 'hi @ada there', mount: fAda, stored: 0, ranges: [[0, 0, 0, 2], [0, 8, 0, 13]], settleBefore: true, face: fEmpty, settleAfter: true, edit: 'setRangeText', domText: true, expected: { before: [2, 0, 0, 'none'], after: ['Xhi @ada there', 0, 0, 'none', 1] } },
  { name: '2r multi-line arrival type x', src: 'one\nhi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [1, 4, 1, 6]], settleBefore: true, face: fAda, settleAfter: true, edit: 'x', expected: { before: [1, 7, 11, 'forward'], after: ['one\nhi x there', 8, 8, 'none', 1] } },
  { name: '2r multi-line arrival Backspace', src: 'one\nhi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [1, 4, 1, 6]], settleBefore: true, face: fAda, settleAfter: true, edit: 'Backspace', expected: { before: [1, 7, 11, 'forward'], after: ['one\nhi  there', 7, 7, 'none', 1] } },
  { name: '2r multi-line reversed Backspace', src: 'one\nhi @ada there', mount: fEmpty, stored: 0, ranges: [[1, 4, 1, 6], [0, 0, 0, 2]], settleBefore: true, face: fAda, settleAfter: true, edit: 'Backspace', expected: { before: [2, 0, 2, 'forward'], after: ['e\nhi @ada there', 0, 0, 'none', 1] } },
  { name: '2r styled + plain unsettled', src: '**word** keeps text\nhi @ada there', mount: fEmpty, stored: 12, ranges: [[0, 2, 0, 4], [1, 5, 1, 6]], settleBefore: false, face: fAda, settleAfter: true, edit: 'setRangeText', boldFirst: true, expected: { before: [2, 20, 20, 'none'], after: ['**word** keeps text\nXhi @ada there', 20, 20, 'none', 1] } },
  { name: '2r styled + plain settled', src: '**word** keeps text\nhi @ada there', mount: fEmpty, stored: 12, ranges: [[0, 2, 0, 4], [1, 5, 1, 10]], settleBefore: true, face: fAda, settleAfter: true, edit: 'setRangeText', boldFirst: true, expected: { before: [1, 23, 30, 'forward'], after: ['**word** keeps text\nhi Xere', 23, 24, 'none', 1] } },
  { name: '2r two atoms same line', src: '@abcdef @ghijkl ', mount: fEmpty, stored: 0, ranges: [[0, 2, 0, 4], [0, 10, 0, 12]], settleBefore: true, face: fTwo, settleAfter: true, edit: 'setRangeText', expected: { before: [1, 8, 15, 'forward'], after: ['@abcdef X ', 8, 9, 'none', 1] } },
  { name: '2r mixed patch + rebuild', src: 'hi @bob there\nhi @ada there', mount: faceJson(['@bob', 'Bob']), stored: 0, ranges: [[0, 0, 0, 2], [1, 4, 1, 6]], settleBefore: true, face: fAda, settleAfter: true, edit: 'setRangeText', domText: true, expected: { before: [1, 17, 21, 'forward'], after: ['hi @bob there\nhi X there', 17, 18, 'none', 1] } },
  { name: '2r touching caret and range', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 7, 0, 8], [0, 5, 0, 5]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'x', expected: { before: [1, 10, 10, 'none'], after: ['hi @abcdefx there', 11, 11, 'none', 1] } },
  { name: '2r blurred arrival then refocus', src: 'hi @ada there', mount: fEmpty, stored: 5, ranges: [[0, 0, 0, 2], [0, 9, 0, 12]], settleBefore: true, blur: true, face: fAda, settleAfter: true, edit: 'refocus+x', expected: { before: [2, 0, 0, 'none'], after: ['xhi @ada there', 1, 1, 'none', 1] } },
  { name: '2r absent face no-op', src: 'hi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 8, 0, 13]], settleBefore: true, face: faceJson(['@zoe', 'Zoe']), settleAfter: true, edit: 'setRangeText', expected: { before: [2, 8, 13, 'forward'], after: ['hi @ada X', 8, 9, 'none', 1] } },
  { name: '2r ArrowLeft+x', src: 'hi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 9, 0, 9]], settleBefore: true, face: fAda, settleAfter: true, edit: 'ArrowLeft+x', expected: { before: [2, 0, 0, 'none'], after: ['xhi @ada there', 1, 1, 'none', 1] } },
  { name: '2r ArrowRight+x', src: 'hi @ada there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [0, 4, 0, 10]], settleBefore: true, face: fAda, settleAfter: true, edit: 'ArrowRight+x', expected: { before: [1, 3, 10, 'forward'], after: ['hi @ada thxere', 11, 11, 'none', 1] } },
  { name: '2r cross-boundary preceding', src: '@ada there', mount: fEmpty, stored: 0, crossBefore: true, ranges: [[0, 2, 0, 2]], settleBefore: true, face: fAda, settleAfter: true, edit: 'setRangeText', expected: { before: [2, 0, 0, 'none'], after: ['X@ada there', 0, 0, 'none', 1] } },
  { name: '3r same atom + prefix', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 1], [0, 5, 0, 6], [0, 7, 0, 8]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'setRangeText', expected: { before: [1, 3, 10, 'forward'], after: ['hi X there', 3, 4, 'none', 1] } },
  { name: '3r active prefix', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 7, 0, 8], [0, 5, 0, 6], [0, 0, 0, 1]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'setRangeText', expected: { before: [3, 0, 0, 'none'], after: ['Xhi @abcdef there', 0, 0, 'none', 1] } },
  { name: '3r bridged two atoms', src: '@abcdef @ghijkl ', mount: fEmpty, stored: 0, ranges: [[0, 12, 0, 14], [0, 5, 0, 10], [0, 2, 0, 4]], settleBefore: true, face: fTwo, settleAfter: true, edit: 'setRangeText', expected: { before: [1, 0, 7, 'forward'], after: ['X @ghijkl ', 0, 1, 'none', 1] } },
  { name: '3r two atoms unsettled type x', src: 'x @ada y @bob z', mount: fEmpty, stored: 8, ranges: [[0, 0, 0, 1], [0, 3, 0, 5], [0, 10, 0, 12]], settleBefore: false, face: fBoth, settleAfter: true, edit: 'x', expected: { before: [3, 0, 0, 'none'], after: ['xx @ada y @bob z', 1, 1, 'none', 1] } },
  { name: '3r backward active', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 5, 0, 5], [0, 7, 0, 8], [0, 14, 0, 12]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: 'setRangeText', expected: { before: [3, 0, 0, 'none'], after: ['Xhi @abcdef there', 0, 0, 'none', 1] } },
  { name: '3r active caret delete word', src: 'hi @abcdef there', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 1], [0, 12, 0, 14], [0, 5, 0, 5]], settleBefore: true, face: fAbcdef, settleAfter: true, edit: deleteWordForward, expected: { before: [1, 10, 10, 'none'], after: ['hi @abcdef', 10, 10, 'none', 1] } },
  { name: '3r three lines arrival', src: 'one @ada\ntwo @bob\nthree tail', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [1, 5, 1, 7], [2, 0, 2, 5]], settleBefore: true, face: fBoth, settleAfter: true, edit: 'setRangeText', expected: { before: [3, 18, 23, 'forward'], after: ['one @ada\ntwo @bob\nX tail', 18, 19, 'none', 1] } },
  { name: '3r three lines Backspace', src: 'one @ada\ntwo @bob\nthree tail', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [1, 5, 1, 7], [2, 0, 2, 5]], settleBefore: true, face: fBoth, settleAfter: true, edit: 'Backspace', expected: { before: [3, 18, 23, 'forward'], after: ['one @ada\ntwo @bob\nthree tail', 18, 23, 'forward', 3] } },
  { name: '3r three lines immediate setRangeText', src: 'one @ada\ntwo @bob\nthree tail', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 2], [1, 5, 1, 7], [2, 0, 2, 5]], settleBefore: true, face: fBoth, settleAfter: false, edit: 'setRangeText', expected: { before: [3, 18, 23, 'forward'], after: ['one @ada\ntwo @bob\nX tail', 18, 19, 'none', 1] } },
  { name: '3r heading + atom + tail', src: '# Head\nhi @ada there\nlast', mount: fEmpty, stored: 0, ranges: [[0, 0, 0, 3], [1, 4, 1, 6], [2, 1, 2, 3]], settleBefore: true, face: fAda, settleAfter: true, edit: 'setRangeText', headingFirst: true, expected: { before: [3, 22, 24, 'forward'], after: ['# Head\nhi @ada there\nlXt', 22, 23, 'none', 1] } },
  { name: '3r label change', src: 'x @ada y @bob z', mount: fBoth, stored: 0, ranges: [[0, 0, 0, 1], [0, 7, 0, 8], [0, 14, 0, 15]], settleBefore: true, face: faceJson(['@ada', 'Ada L'], ['@bob', 'Bob']), settleAfter: true, edit: 'setRangeText', domText: true, expected: { before: [3, 0, 0, 'none'], after: ['Xx @ada y @bob z', 0, 0, 'none', 1] } },
  { name: '3r withdrawal', src: 'x @ada y @bob z', mount: fBoth, stored: 0, ranges: [[0, 0, 0, 1], [0, 7, 0, 8], [0, 14, 0, 15]], settleBefore: true, face: fEmpty, settleAfter: true, edit: 'x', domText: true, expected: { before: [3, 0, 0, 'none'], after: ['xx @ada y @bob z', 1, 1, 'none', 1] } },
  { name: '3r blurred arrival', src: 'hi @ada there\nnext', mount: fEmpty, stored: 5, ranges: [[0, 0, 0, 2], [0, 4, 0, 6], [1, 0, 1, 2]], settleBefore: true, blur: true, face: fAda, settleAfter: true, edit: 'setRangeText', expected: { before: [3, 14, 16, 'forward'], after: ['hi @ada there\nXxt', 14, 14, 'none', 3] } },
];

export async function runFirefoxMultiCase(page, c, settle) {
  const step = await page.evaluate(async c => {
    const wait = () => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0)));
    field.focus();
    field.exactMarkup.setValue('');
    field.setAttribute('data-atom-faces', c.mount);
    field.exactMarkup.sync();
    field.exactMarkup.setValue(c.src);
    field.setSelectionRange(c.stored, c.stored);
    await wait();
    const s = getSelection();
    s.removeAllRanges();
    const linePoint = (li, off) => {
      const line = field.childNodes[li];
      if (c.boldFirst && li === 0) return [line.querySelector('.md-b').firstChild, off - 2];
      if (c.headingFirst && li === 0) return [line.childNodes[1], off];
      if (!c.domText) return [line.firstChild, off];
      let acc = 0;
      for (const kid of line.childNodes) {
        if ((kid.nodeType === 1 && kid.classList.contains('exact-atom')) || kid.nodeName === 'BR') continue;
        const len = kid.textContent.length;
        if (kid.nodeType === 3 && off >= acc && off <= acc + len) return [kid, off - acc];
        acc += len;
      }
      return [line, 0];
    };
    if (c.crossBefore) {
      const before = document.getElementById('before').firstChild, after = document.getElementById('after').firstChild;
      const r0 = document.createRange(); r0.setStart(before, 0); r0.setEnd(before, 2);
      const r1 = document.createRange(); r1.setStart(field.firstChild.firstChild, 2); r1.setEnd(after, 4);
      s.addRange(r0); s.addRange(r1);
    } else {
      for (const [l0, o0, l1, o1] of c.ranges) {
        const [n0, p0] = linePoint(l0, o0), [n1, p1] = linePoint(l1, o1);
        const r = document.createRange();
        if (l0 === l1 && o0 > o1) { r.setStart(n0, p0); r.setEnd(n0, p0); s.addRange(r); s.extend(n1, p1); }
        else { r.setStart(n0, p0); r.setEnd(n1, p1); s.addRange(r); }
      }
    }
    if (c.settleBefore) await wait();
    if (c.blur) document.getElementById('other').focus();
    const patches = fixture.patches, reassertions = fixture.reassertions;
    applyFaces(c.face);
    const counters = { patches: fixture.patches - patches, reassertions: fixture.reassertions - reassertions };
    if (c.settleAfter) await wait();
    const before = [getSelection().rangeCount, field.selectionStart, field.selectionEnd, field.selectionDirection];
    if (c.edit === 'setRangeText') field.setRangeText('X');
    return { counters, before };
  }, c);
  if (c.edit === 'refocus+x') { await page.evaluate(() => field.focus()); await settle(page); await page.keyboard.press('x'); }
  else if (c.edit === 'ArrowLeft+x') { await page.keyboard.press('ArrowLeft'); await settle(page); await page.keyboard.press('x'); }
  else if (c.edit === 'ArrowRight+x') { await page.keyboard.press('ArrowRight'); await settle(page); await page.keyboard.press('x'); }
  else if (c.edit !== 'setRangeText') await page.keyboard.press(c.edit);
  await settle(page);
  const after = await page.evaluate(() => [field.value, field.selectionStart, field.selectionEnd, field.selectionDirection, getSelection().rangeCount]);
  return { counters: step.counters, before: step.before, after };
}
