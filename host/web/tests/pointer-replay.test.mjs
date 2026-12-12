// Differential replay of 2,697 recorded Chromium, Firefox and WebKit pointer streams through both web
// pointer adapters (`host/web-js/pointer.js` and `host/web/input-glue.js`'s `pointer`), compared
// against the captured `47bf44933` baseline (`fixtures/pointer-contacts/base-47bf44933.json`).
//
// Every cell preserves every recorded `pointerdown` on the board (never swallowing a subsequent press)
// and compares the full ordered trace (including moves and markers) against `47bf44933`: either
// verbatim equal, or differing only by (a) a contact `47bf44933` cancelled on `lostpointercapture`
// matching verbatim through capture loss, then carrying the stream's held moves until its real end,
// kept `pointerout`, stale-id reuse on the next `pointerdown`, or window `blur`, then matching the
// suffix verbatim, (b) a stale contact whose missed end caused `47bf44933` itself to swallow the next
// `pointerdown` now cancelling and delivering the next press, or (c) dropping zero-button off-board
// non-touch moves that `47bf44933` spuriously routed to a held board.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Script } from 'node:vm';
import { inputFixtureSource } from './glue-fixture.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const FIXTURES = resolve(import.meta.dir, 'fixtures/pointer-contacts');
const ENGINES = ['chromium', 'firefox', 'webkit'];
const TYPE = {
  d: 'pointerdown', m: 'pointermove', u: 'pointerup', c: 'pointercancel',
  g: 'gotpointercapture', l: 'lostpointercapture', o: 'pointerout', e: 'touchend', x: 'touchcancel',
};
const KIND_CODE = { down: 'd', move: 'm', up: 'u', cancel: 'c' };
const KIND_NAME = { d: 'down', m: 'move', u: 'up', c: 'cancel' };
const PT_CODE = { mouse: 'm', touch: 't', pen: 'p' };
const PT_NAME = { m: 'mouse', t: 'touch', p: 'pen' };
const VIA_CODE = { pointerdown: 'd', pointermove: 'm', pointerup: 'u', pointercancel: 'c', lostpointercapture: 'l', pointerout: 'o', blur: 'b' };
const VIA_NAME = { d: 'pointerdown', m: 'pointermove', u: 'pointerup', c: 'pointercancel', l: 'lostpointercapture', o: 'pointerout', b: 'blur' };

const jsSource = readFileSync(resolve(ROOT, 'host/web-js/pointer.js'), 'utf8')
  .replace(/^import [^\n]+\n/gm, '')
  .replace(/\bexport function /g, 'function ');
const wasmSource = await inputFixtureSource();
const baseTraces = JSON.parse(readFileSync(resolve(FIXTURES, 'base-47bf44933.json'), 'utf8'));

const jsScript = new Script(`${jsSource}\nglobalThis.__bind = pointer;`, { filename: 'pointer.js' });
const wasmScript = new Script(
  `${wasmSource}\nglobalThis.__handlers = exact.createInputHandlers({ root, views: new Map(), retiredViews: new WeakSet(), ready: () => true, inertAncestor: () => false, dispatch() {} });`,
  { filename: 'input-glue.js' },
);

function makeTarget(name) {
  const cap = new Map(), bub = new Map();
  const mapOf = capture => (capture ? cap : bub);
  return {
    name,
    localName: name === 'board' ? 'div' : name,
    isConnected: true,
    offsetWidth: 200,
    offsetHeight: 200,
    dataset: {},
    style: { getPropertyValue: () => '' },
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 200, height: 200, right: 200, bottom: 200 }),
    getClientRects: () => [{ left: 0, top: 0, width: 200, height: 200 }],
    matches: () => false,
    hasAttribute: () => false,
    getAttribute: () => null,
    setAttribute() {},
    removeAttribute() {},
    toggleAttribute() { return false; },
    closest: () => null,
    contains: () => true,
    querySelectorAll: () => [],
    addEventListener(type, fn, opts) {
      const capture = typeof opts === 'boolean' ? opts : !!opts?.capture;
      const m = mapOf(capture);
      if (!m.has(type)) m.set(type, new Set());
      m.get(type).add(fn);
    },
    removeEventListener(type, fn, opts) {
      const capture = typeof opts === 'boolean' ? opts : !!opts?.capture;
      mapOf(capture).get(type)?.delete(fn);
    },
    hear(ev, capture) {
      const set = mapOf(capture).get(ev.type);
      if (!set) return;
      for (const fn of [...set]) if (set.has(fn)) fn(ev);
    },
    listenerCount(type) {
      return (cap.get(type)?.size ?? 0) + (bub.get(type)?.size ?? 0);
    },
  };
}

function makeEnv(doc, win, root, extras = {}) {
  Object.assign(doc, {
    defaultView: win, body: makeTarget('body'), documentElement: makeTarget('html'), head: makeTarget('head'),
    styleSheets: [], activeElement: null, hidden: false, getElementById: id => (id === 'exact-snap' ? {} : null),
  });
  win.addEventListener = win.addEventListener.bind(win);
  win.removeEventListener = win.removeEventListener.bind(win);
  return {
    window: win, document: doc, root, exact: {}, Portals: null,
    inertAncestor: () => false, suppressPointerClick() {},
    capturePointer() {}, recapturePointer() {}, holdsPointerCapture: () => false, releaseCapturedPointer() {}, reconcileCapturedClick() {},
    getComputedStyle: () => ({ borderLeftWidth: '0', paddingLeft: '0', borderTopWidth: '0', paddingTop: '0', visibility: 'visible', direction: 'ltr', backgroundColor: 'rgba(0, 0, 0, 0)', backgroundImage: 'none', getPropertyValue: () => '' }),
    addEventListener: (t, fn, o) => win.addEventListener(t, fn, o),
    removeEventListener: (t, fn, o) => win.removeEventListener(t, fn, o),
    matchMedia: () => ({ matches: false, addEventListener() {} }),
    MutationObserver: class { observe() {} disconnect() {} takeRecords() { return []; } },
    queueMicrotask() {}, performance: { now: () => 0 },
    Element: class {}, HTMLInputElement: class {}, navigator: { platform: 'Linux' },
    location: { href: 'http://localhost/', origin: 'http://localhost', pathname: '/', search: '', hash: '' },
    URL, TextEncoder, TextDecoder, CSS: { escape: s => s, supports: () => false },
    ...extras,
  };
}

/** One reusable sandbox running either the JS adapter or the wasm adapter. */
function makeSandbox(mode) {
  const doc = makeTarget('document'), win = makeTarget('window'), root = makeTarget('root'), board = makeTarget('board');
  const nodes = new Map([['board', board]]);
  const node = name => nodes.get(name) ?? nodes.set(name, makeTarget(name)).get(name);
  let rafId = 0, rafQueue = new Map(), activeVia = null, currentOut = null;

  const ctx = makeEnv(doc, win, root, {
    requestAnimationFrame: fn => { const id = ++rafId; rafQueue.set(id, fn); return id; },
    cancelAnimationFrame: id => { rafQueue.delete(id); },
  });
  (mode === 'js' ? jsScript : wasmScript).runInNewContext(ctx);

  const emit = (kind, id, type) => {
    currentOut.push({ kind, id, type, via: activeVia });
  };
  if (mode === 'wasm') {
    board.exactHandlers = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel'];
    board.exactPointerDown = ctx.__handlers.pointer(
      board,
      (type, fn) => board.addEventListener(type, fn),
      (k, line) => {
        const parts = line.split(',');
        emit(k === 29 ? 'down' : k === 30 ? 'up' : k === 65 ? 'cancel' : 'move', Number(parts[6]), parts[5]);
      },
    );
  } else {
    for (const kind of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) {
      const short = kind.replace('pointer', '');
      ctx.__bind(board, kind, rec => emit(short, rec[6], rec[5]));
    }
  }

  const baseListeners = ['pointerup', 'pointercancel', 'pointerout', 'lostpointercapture'].map(t => [t, doc.listenerCount(t)]);

  const flushRaf = () => {
    let guard = 0;
    while (rafQueue.size && guard++ < 8) {
      const batch = [...rafQueue.values()];
      rafQueue.clear();
      for (const fn of batch) fn();
    }
  };

  const run = (paths, stream) => {
    currentOut = [];
    const types = new Map();
    for (const item of stream) {
      if (typeof item === 'string') {
        currentOut.push({ mark: item });
        if (item === '#blur') {
          activeVia = 'blur';
          win.hear({ type: 'blur', target: win }, false);
          flushRaf();
        }
        continue;
      }
      const [t, pathIdx, a, b, c, d, e] = item, code = t.replace('!', '');
      const [where, ...names] = paths[pathIdx].split(' ');
      const type = TYPE[code];
      if (!type || where !== 'w') continue;
      if (code === 'd') types.set(a, PT_NAME[e] ?? 'mouse');
      const path = names.map(node);
      for (const n of path) n.isConnected = true;
      const ev = {
        type,
        isTrusted: t[0] !== '!',
        pointerId: code === 'e' || code === 'x' ? undefined : a,
        buttons: code === 'g' || code === 'l' || code === 'o' || code === 'e' || code === 'x' ? 0 : b,
        button: code === 'd' ? c : code === 'u' ? 0 : -1,
        isPrimary: code === 'd' ? !!d : true,
        pointerType: types.get(a) ?? 'mouse',
        clientX: code === 'm' ? c : 0,
        clientY: 0,
        pressure: code === 'u' || code === 'c' ? 0 : 0.5,
        shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
        target: path[0] ?? doc,
        relatedTarget: code === 'o' ? (b ? { localName: 'iframe' } : null) : null,
        composedPath: () => [...path, root, doc, win],
        preventDefault() {},
        stopPropagation() {},
      };
      activeVia = type;
      doc.hear(ev, true);
      if (mode === 'wasm' && type === 'pointerdown') root.hear(ev, true);
      if (type === 'pointermove' && path.includes(board)) board.hear(ev, false);
      flushRaf();
    }
    // Every recorded stream ends with `#blur`, leaving no held document listeners behind.
    for (const [type, base] of baseListeners) expect(doc.listenerCount(type)).toBe(base);
    return currentOut;
  };
  return { run };
}

const fmtVia = out => out.map(o => o.mark ?? `${KIND_CODE[o.kind]}:${o.id}:${PT_CODE[o.type]}@${VIA_CODE[o.via]}`).join(' ');
const fmtExt = out => out.map(o => o.mark ?? `${KIND_CODE[o.kind]}:${o.id}:${PT_CODE[o.type]}`).join(' ');
const parseBase = text => text.split(' ').map(tok => {
  if (tok[0] === '#') return { mark: tok };
  const [left, via] = tok.split('@'), [k, id, pt] = left.split(':');
  return { kind: KIND_NAME[k], id: Number(id), type: PT_NAME[pt], via: VIA_NAME[via] };
});

function contactsOf(out) {
  let phase = 0;
  const active = new Map(), list = [];
  for (const o of out) {
    if (o.mark) { if (o.mark === '#end1') phase = 1; else if (o.mark === '#blur') phase = 2; continue; }
    if (o.kind === 'down') {
      if (active.has(o.id)) return { error: `double down for ${o.id}` };
      const entry = { id: o.id, type: o.type, downPhase: phase, end: null };
      active.set(o.id, entry);
      list.push(entry);
    } else if (o.kind === 'up' || o.kind === 'cancel') {
      const entry = active.get(o.id);
      if (!entry) return { error: `end without down for ${o.id}` };
      entry.end = { kind: o.kind, type: o.type, via: o.via, phase };
      active.delete(o.id);
    }
  }
  return active.size ? { error: `leaked contacts: ${[...active.keys()]}` } : { list };
}

/** Expected per-phase counts (`[before #end1, #end1..#hover, after #hover]`) of held moves for `cid`
 * in `stream` strictly after its window-reaching `lostpointercapture` and before its real end. */
function expectedHeldMovesAfterL(paths, stream, cid, cpt) {
  const counts = [0, 0, 0];
  let phase = 0, seenL = false;
  for (const item of stream) {
    if (typeof item === 'string') {
      if (item === '#end1') phase = 1;
      else if (item === '#hover') phase = 2;
      else if (item === '#blur' && seenL) break;
      continue;
    }
    const [t, pi, a, b] = item, code = t.replace('!', '');
    if (!paths[pi].startsWith('w ') || a !== cid) continue;
    if (!seenL) { if (code === 'l') seenL = true; continue; }
    if (code === 'u' || code === 'c' || code === 'd' || (code === 'o' && (b === 0 || b === 1))) break;
    if (code === 'm' && (b !== 0 || cpt === 't')) counts[phase]++;
  }
  return counts;
}

/** Expected per-phase counts of off-board zero-button non-touch moves on a contact held by `47bf44933`. */
function expectedDroppedOffBoardZeroMoves(paths, stream) {
  const counts = [0, 0, 0];
  const held = new Map();
  let phase = 0;
  for (const item of stream) {
    if (typeof item === 'string') {
      if (item === '#end1') phase = 1;
      else if (item === '#hover') phase = 2;
      else if (item === '#blur') held.clear();
      continue;
    }
    const [t, pi, a, b, , , e] = item, code = t.replace('!', '');
    const parts = paths[pi].split(' ');
    if (parts[0] !== 'w') continue;
    const onBoard = parts.includes('board');
    if (code === 'd' && onBoard && !held.has(a)) held.set(a, e ?? 'm');
    else if (code === 'u' || code === 'c' || code === 'l' || (code === 'o' && (b === 0 || b === 1))) held.delete(a);
    else if (code === 'm' && held.has(a) && held.get(a) !== 't' && b === 0 && !onBoard) counts[phase]++;
  }
  return counts;
}

/** Verify ordered traces token-for-token (including every move and marker) against `47bf44933`. */
function classifyTraceDiff(paths, stream, bToks, nToks, baseSwallowed) {
  const lIdx = bToks.findIndex(t => t.endsWith('@l'));
  if (lIdx >= 0) {
    // Prefix through capture loss (including every move before capture loss) must match verbatim.
    for (let i = 0; i < lIdx; i++) if (nToks[i] !== bToks[i]) return null;
    const [, cidStr, cpt] = bToks[lIdx].split('@')[0].split(':');
    const cid = Number(cidStr);
    const endIdx = nToks.findIndex((t, i) => i >= lIdx && (t.startsWith(`u:${cid}:${cpt}@`) || t.startsWith(`c:${cid}:${cpt}@`)));
    if (endIdx < lIdx) return null;
    const endTok = nToks[endIdx];
    const [endLeft, endVia] = endTok.split('@');
    const endKind = endLeft[0];
    let reason = null;
    if (endVia === 'b' && endKind === 'c') reason = 'blur';
    else if (endVia === 'd' && endKind === 'c') reason = 'staleDown';
    else if (endVia === 'o' && endKind === 'c') reason = 'keptOut';
    else if ((endVia === 'u' && endKind === 'u') || (endVia === 'c' && endKind === 'c')) reason = 'realEnd';
    else return null;

    // Between capture loss and the physical end, only the stream's held moves for `cid` may appear in addition to `bToks`.
    let bi = lIdx + 1, phase = 0;
    for (let i = 0; i < lIdx; i++) {
      if (bToks[i] === '#end1') phase = 1;
      else if (bToks[i] === '#hover') phase = 2;
    }
    const extraByPhase = [0, 0, 0];
    const moveTok = `m:${cid}:${cpt}@m`;
    for (let ni = lIdx; ni < endIdx; ni++) {
      const tok = nToks[ni];
      if (bi < bToks.length && tok === bToks[bi]) {
        if (tok === '#end1') phase = 1;
        else if (tok === '#hover') phase = 2;
        bi++;
      } else if (tok === moveTok) {
        extraByPhase[phase]++;
      } else {
        return null;
      }
    }
    const expectedExtra = expectedHeldMovesAfterL(paths, stream, cid, cpt);
    if (extraByPhase.some((n, i) => n !== expectedExtra[i])) return null;
    // Suffix after the physical end (including hover moves and the subsequent press) must match verbatim.
    if (nToks.length - (endIdx + 1) !== bToks.length - bi) return null;
    for (let k = 0; k < bToks.length - bi; k++) {
      if (nToks[endIdx + 1 + k] !== bToks[bi + k]) return null;
    }
    return reason;
  }

  // No lostpointercapture in base: only off-board zero-button move drops and/or recovered swallowed downs may differ.
  const expectedDropped = expectedDroppedOffBoardZeroMoves(paths, stream);
  const dropped = [0, 0, 0];
  let bi = 0, ni = 0, phase = 0, recovered = 0;
  while (bi < bToks.length || ni < nToks.length) {
    const bt = bToks[bi], nt = nToks[ni];
    if (bt === nt) {
      if (bt === '#end1') phase = 1;
      else if (bt === '#hover') phase = 2;
      bi++; ni++;
      continue;
    }
    if (bt && /^m:\d+:[mp]@m$/.test(bt) && dropped[phase] < expectedDropped[phase]) {
      dropped[phase]++;
      bi++;
      continue;
    }
    if (baseSwallowed > 0 && phase >= 1 && bt && nt && /^c:(\d+):([mtp])@d$/.test(nt)) {
      const [, id, pt] = /^c:(\d+):([mtp])@d$/.exec(nt);
      if (nToks[ni + 1] === `d:${id}:${pt}@d` && bt === `u:${id}:${pt}@u`) {
        recovered++;
        ni += 2;
        continue;
      }
    }
    return null;
  }
  if (dropped.some((n, i) => n !== expectedDropped[i])) return null;
  if (recovered !== baseSwallowed) return null;
  if (recovered > 0) return 'baseSwallowedRecovered';
  return expectedDropped.some(n => n > 0) ? 'zeroButtonOffBoard' : null;
}

test('both web adapters agree on all 2,697 recorded streams, preserve every contact, and match 47bf44933 except where capture loss, stale-down recovery, or off-board zero-button moves apply', () => {
  const js = makeSandbox('js'), wasm = makeSandbox('wasm');
  let total = 0, equal = 0, extEqual = 0;
  const byReason = { realEnd: 0, keptOut: 0, staleDown: 0, blur: 0, baseSwallowedRecovered: 0, zeroButtonOffBoard: 0 };
  const mismatches = [], unexpected = [], unlawful = [];

  for (const engine of ENGINES) {
    const f = JSON.parse(readFileSync(resolve(FIXTURES, `${engine}.json`), 'utf8'));
    const baseList = baseTraces[engine];
    expect(baseList.length).toBe(f.streams.length);
    const cached = f.streams.map((stream, i) => ({
      stream,
      js: js.run(f.paths, stream),
      wasm: wasm.run(f.paths, stream),
      baseText: baseList[i],
      base: parseBase(baseList[i]),
      streamDowns: stream.filter(it => Array.isArray(it) && it[0].replace('!', '') === 'd' && f.paths[it[1]].startsWith('w ') && f.paths[it[1]].split(' ').includes('board')).length,
    }));
    for (const [cell, si] of Object.entries(f.cells)) {
      total++;
      const { stream, js: jOut, wasm: wOut, baseText, base: bOut, streamDowns } = cached[si];
      const jsText = fmtVia(jOut), wasmText = fmtVia(wOut);
      if (jsText !== wasmText) { mismatches.push(`${engine} ${cell}: js=[${jsText}] wasm=[${wasmText}]`); continue; }
      const jc = contactsOf(jOut);
      if (jc.error) { unlawful.push(`${engine} ${cell}: ${jc.error}`); continue; }
      // Every window-reaching pointerdown on board in the recorded stream must produce a contact.
      if (jc.list.length !== streamDowns) {
        unexpected.push(`${engine} ${cell}: expected ${streamDowns} contacts, got ${jc.list.length} new=[${jsText}]`);
        continue;
      }
      if (fmtExt(jOut) === fmtExt(bOut)) extEqual++;
      if (jsText === baseText) { equal++; continue; }

      const bc = contactsOf(bOut);
      expect(bc.error).toBeUndefined();
      // Never cancel on lostpointercapture.
      if (jc.list.some(c => c.end.via === 'lostpointercapture')) {
        unexpected.push(`${engine} ${cell}: still cancelled on lostpointercapture new=[${jsText}]`);
        continue;
      }
      const reason = classifyTraceDiff(f.paths, stream, baseText.split(' '), jsText.split(' '), streamDowns - bc.list.length);
      if (!reason) unexpected.push(`${engine} ${cell}: base=[${baseText}] new=[${jsText}]`);
      else byReason[reason]++;
    }
  }

  expect(mismatches).toEqual([]);
  expect(unlawful).toEqual([]);
  expect(unexpected).toEqual([]);
  expect(total).toBe(2697);
  expect(extEqual).toBe(1860);
  expect(equal).toBe(1775);
  expect(byReason).toEqual({ realEnd: 691, keptOut: 78, staleDown: 96, blur: 21, baseSwallowedRecovered: 33, zeroButtonOffBoard: 3 });
  expect(equal + Object.values(byReason).reduce((a, b) => a + b, 0)).toBe(2697);
});

test('a fresh pointerdown reusing a held id cancels stale holders innermost first (inside or outside root), routes zero-button mouse moves via hover, and does not suppress the new click or propagate stopPropagation', () => {
  for (const mode of ['js', 'wasm']) {
    const doc = makeTarget('document'), win = makeTarget('window'), root = makeTarget('root');
    const board = makeTarget('board'), card = makeTarget('card'), other = makeTarget('other'), outside = makeTarget('outside');
    const out = [], suppressed = [], frames = new Map();
    let frameId = 0;
    const ctx = makeEnv(doc, win, root, {
      suppressPointerClick: id => suppressed.push(id),
      requestAnimationFrame: fn => { frames.set(++frameId, fn); return frameId; },
      cancelAnimationFrame: id => frames.delete(id),
    });
    const frame = () => {
      const callbacks = [...frames.values()];
      frames.clear();
      for (const fn of callbacks) fn();
    };
    (mode === 'js' ? jsScript : wasmScript).runInNewContext(ctx);
    const baseClicks = win.listenerCount('click');

    let stopOnCardCancel = false;
    const bind = (name, el) => {
      if (mode === 'wasm') {
        el.exactHandlers = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel'];
        el.exactPointerDown = ctx.__handlers.pointer(el, (t, fn) => el.addEventListener(t, fn), (k, line, e) => {
          const p = line.split(','), kind = k === 29 ? 'down' : k === 30 ? 'up' : k === 65 ? 'cancel' : 'move';
          out.push(`${name}:${kind}:${p[6]}:${p[5]}@${p[7]}`);
          if (stopOnCardCancel && name === 'card' && kind === 'cancel') e.exactStopped = true;
        });
      } else {
        for (const kind of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) {
          const short = kind.replace('pointer', '');
          ctx.__bind(el, kind, (rec, ev) => {
            out.push(`${name}:${short}:${rec[6]}:${rec[5]}@${rec[7]}`);
            if (stopOnCardCancel && name === 'card' && short === 'cancel') ev.$stopped = true;
          });
        }
      }
    };
    bind('board', board);
    bind('card', card);
    bind('other', other);

    const mk = (type, id, path, x, pt = 'mouse', buttons = type === 'pointerup' ? 0 : 1) => ({
      type, pointerId: id, isTrusted: true, isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons,
      pointerType: pt, clientX: x, clientY: 0, pressure: buttons ? 0.5 : 0,
      shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
      target: path[0], relatedTarget: null, composedPath: () => [...path, doc, win],
      preventDefault() {}, stopPropagation() {},
    });
    const sendDown = (id, path, x, pt, insideRoot = true) => {
      const e = mk('pointerdown', id, insideRoot ? [...path, root] : path, x, pt);
      doc.hear(e, true);
      if (mode === 'wasm' && insideRoot) root.hear(e, true);
    };
    const sendMove = (id, path, x, pt, buttons) => {
      const e = mk('pointermove', id, [...path, root], x, pt, buttons);
      doc.hear(e, true);
      for (const n of path) n.hear(e, false);
    };
    const assertClickNotSuppressed = label => {
      if (mode === 'js') expect(suppressed, label).toEqual([]);
      expect(win.listenerCount('click'), `${label} click listener count`).toBe(baseClicks);
      const clickEv = {
        type: 'click', isTrusted: true, pointerId: 1, detail: 1, target: board,
        composedPath: () => [board, root, doc, win],
        prevented: false, stopped: false,
        preventDefault() { this.prevented = true; },
        stopImmediatePropagation() { this.stopped = true; },
        stopPropagation() { this.stopped = true; },
      };
      win.hear(clickEv, true);
      expect([clickEv.prevented, clickEv.stopped], `${label} trusted click`).toEqual([false, false]);
    };

    // Stale contact on [card, board] at x=10, held move to x=25, then detached-child lift.
    // Zero-button mouse move over unrelated `other` (x=99) hovers ONLY `other`, and zero-button move over `board`
    // (x=77) hovers `board` while preserving stale cancel point @25.
    sendDown(1, [card, board], 10, 'mouse');
    sendMove(1, [card, board], 25, 'mouse', 1);
    sendMove(1, [other], 99, 'mouse', 0);
    sendMove(1, [board], 77, 'mouse', 0);
    sendDown(1, [board], 90, 'mouse');
    doc.hear(mk('pointerup', 1, [board, root], 90, 'mouse'), true);
    expect(out.splice(0), `${mode} plain reuse + zero-button hover`).toEqual([
      'card:down:1:mouse@10', 'board:down:1:mouse@10',
      'card:move:1:mouse@25',
      'other:move:1:mouse@99',
      'board:move:1:mouse@77',
      'card:cancel:1:mouse@25', 'board:cancel:1:mouse@25',
      'board:down:1:mouse@90', 'board:up:1:mouse@90',
    ]);
    assertClickNotSuppressed(`${mode} plain reuse`);

    // Fresh pointerdown OUTSIDE #exact-root still cancels stale holders innermost first (never committing pointerup).
    sendDown(1, [card, board], 15, 'mouse');
    sendDown(1, [outside], 200, 'mouse', false);
    doc.hear(mk('pointerup', 1, [outside], 200, 'mouse'), true);
    expect(out.splice(0), `${mode} outside-root reuse`).toEqual([
      'card:down:1:mouse@15', 'board:down:1:mouse@15',
      'card:cancel:1:mouse@15', 'board:cancel:1:mouse@15',
    ]);
    assertClickNotSuppressed(`${mode} outside-root reuse`);

    // stopPropagation inside stale card pointercancel stops outer board cancel, NOT the fresh pointerdown.
    stopOnCardCancel = true;
    sendDown(1, [card, board], 20, 'touch');
    sendDown(1, [board], 80, 'touch');
    doc.hear(mk('pointerup', 1, [board, root], 80, 'touch'), true);
    expect(out.splice(0), `${mode} stopPropagation isolation`).toEqual([
      'card:down:1:touch@20', 'board:down:1:touch@20',
      'card:cancel:1:touch@20',
      'board:down:1:touch@80', 'board:up:1:touch@80',
    ]);
    assertClickNotSuppressed(`${mode} stopPropagation isolation`);

    // Two held moves arrive in one frame. The lift misses the document when the capturing child is detached.
    // A holder must send its pending move before any element handles the newer hover.
    frame();
    frame();
    sendDown(1, [card, board], 10, 'mouse');
    sendMove(1, [card, board], 20, 'mouse', 1);
    sendMove(1, [card, board], 25, 'mouse', 1);
    expect(out.splice(0), mode).toEqual(['card:down:1:mouse@10', 'board:down:1:mouse@10', 'card:move:1:mouse@20']);
    sendMove(1, [other], 100, 'mouse', 0);
    frame();
    expect(out, mode).toEqual(['card:move:1:mouse@25', 'other:move:1:mouse@100']);
  }
});

test('a scripted pointerdown with no pointerId while a contact is held throws nothing and ends nothing', () => {
  for (const mode of ['js', 'wasm']) {
    const doc = makeTarget('document'), win = makeTarget('window'), root = makeTarget('root'), board = makeTarget('board');
    const out = [];
    const ctx = makeEnv(doc, win, root, { requestAnimationFrame: () => 1, cancelAnimationFrame() {} });
    (mode === 'js' ? jsScript : wasmScript).runInNewContext(ctx);
    if (mode === 'wasm') {
      board.exactHandlers = ['pointerdown', 'pointerup', 'pointercancel'];
      board.exactPointerDown = ctx.__handlers.pointer(board, (t, fn) => board.addEventListener(t, fn), (k, line) => {
        const p = line.split(',');
        out.push(`${k === 29 ? 'down' : k === 30 ? 'up' : 'cancel'}:${p[6]}@${p[7]}`);
      });
    } else {
      for (const kind of ['pointerdown', 'pointerup', 'pointercancel']) ctx.__bind(board, kind, rec => out.push(`${kind.replace('pointer', '')}:${rec[6]}@${rec[7]}`));
    }
    const ev = (type, extra) => ({
      type, isTrusted: true, isPrimary: true, button: 0, buttons: 1, pointerType: 'mouse', clientX: 10, clientY: 0, pressure: 0.5,
      shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, target: board, relatedTarget: null,
      composedPath: () => [board, root, doc, win], preventDefault() {}, stopPropagation() {}, ...extra,
    });
    const down = e => { doc.hear(e, true); if (mode === 'wasm') root.hear(e, true); };
    down(ev('pointerdown', { pointerId: 1 }));
    // `new Event('pointerdown')`, as tree.test.mjs dispatches: no pointer, so no stale contact to cancel.
    expect(() => down(ev('pointerdown', { isTrusted: false, pointerId: undefined, button: undefined, buttons: undefined })), mode).not.toThrow();
    doc.hear(ev('pointerup', { pointerId: 1, buttons: 0, clientX: 30 }), true);
    expect([out[0], out.at(-1), out.filter(line => line.startsWith('cancel'))], mode).toEqual(['down:1@10', 'up:1@30', []]);
  }
});
