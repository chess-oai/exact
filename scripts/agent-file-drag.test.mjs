// @ref LLP 1094.002 D2, D3, D6 — Chrome driver `fileDrag` probe, settlement, navigation, and error-handling tests.
import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileDrag } from './agent-drag.mjs';
import { installPreGlueDropGuard, stopPreGlueDropGuard, receive } from '../host/web/drag-in.js';
import { suiteBrowser } from './agent-launch.mjs';

// The files the drops name exist, as a released path must; the fake Chrome below reads each by its name
const fixtures = mkdtempSync(join(tmpdir(), 'exact-file-drag-'));
for (const name of ['sample.png', 'feed.xml', 'device.wasm']) writeFileSync(join(fixtures, name), '');
const fixture = (name) => join(fixtures, name);
afterAll(() => rmSync(fixtures, { recursive: true, force: true }));

test('fileDrag probe accepts mixed image/png + text drop over an editable field inside dropAccept="image/png" and refuses mismatched PDF', async () => {
  const listeners = new Map();
  let zoneRule = 'image/png';
  const dispatchToDoc = (target, e) => {
    e.target = target;
    for (const fn of [...(listeners.get(e.type) ?? [])]) fn(e);
  };
  const zone = {
    localName: 'div',
    isConnected: true,
    parentNode: null,
    getAttribute: (k) => (k === 'data-dropaccept' ? zoneRule : null),
    hasAttribute: (k) => k === 'data-dropaccept',
    contains: (e) => e === field || e === zone,
    closest: () => null,
    exactDrop: { allowed: () => true, capture: () => '' },
    dispatchEvent: (e) => dispatchToDoc(zone, e),
  };
  const field = {
    localName: 'input',
    isConnected: true,
    parentNode: zone,
    getAttribute: () => null,
    hasAttribute: () => false,
    contains: (e) => e === field,
    closest: (q) => (q.includes('input') ? field : null),
    dispatchEvent: (e) => dispatchToDoc(field, e),
  };
  const doc = {
    addEventListener: (k, f, opts) => {
      const list = listeners.get(k) ?? [];
      list.push(f);
      listeners.set(k, list);
      if (opts && typeof opts === 'object' && opts.signal) {
        opts.signal.addEventListener('abort', () => doc.removeEventListener(k, f));
      }
    },
    removeEventListener: (k, f) => {
      const list = listeners.get(k);
      if (list) listeners.set(k, list.filter((x) => x !== f));
    },
    elementFromPoint: () => field,
  };
  const prevDoc = globalThis.document;
  globalThis.document = doc;
  installPreGlueDropGuard(doc);
  class Transfer {
    types = []; files = []; items = []; effectAllowed = 'uninitialized'; dropEffect = 'none';
    #strings = new Map();
    constructor() {
      this.items.add = (f) => {
        this.files.push(f);
        this.items.push({ kind: 'file', type: f.type, getAsFile: () => f });
        if (!this.types.includes('Files')) this.types.push('Files');
      };
    }
    setData(t, v = '') {
      this.#strings.set(t, v);
      this.items.push({ kind: 'string', type: t });
      if (!this.types.includes(t)) this.types.push(t);
    }
    getData(t) { return this.#strings.get(t) ?? ''; }
  }
  class Drag {
    constructor(type, init) { Object.assign(this, init, { type, isTrusted: false, defaultPrevented: false }); }
    preventDefault() { this.defaultPrevented = true; }
    stopPropagation() {}
  }
  const evaluate = (js) => Promise.resolve(new Function('DataTransfer', 'DragEvent', `return ${js}`)(Transfer, Drag));
  const nativeTransfer = (p, fileMimes = {}) => {
    const dt = new Transfer();
    dt.effectAllowed = 'copy';
    for (const f of p.data?.files ?? []) {
      const name = f.split('/').pop();
      const mime = fileMimes[name] ?? '';
      if (mime === '__dir__') {
        const folder = new File([], name, { type: '' });
        dt.files.push(folder);
        dt.items.push({ kind: 'file', type: '', getAsFile: () => folder, webkitGetAsEntry: () => ({ isDirectory: true }) });
        if (!dt.types.includes('Files')) dt.types.push('Files');
      } else {
        dt.items.add(new File([], name, { type: mime }));
      }
    }
    for (const it of p.data?.items ?? []) dt.setData(it.mimeType, it.data);
    return dt;
  };
  const makeCall = (target, calls, { fileMimes = {}, glue = () => ({ dropped: async (_h, fs) => fs.map((_, i) => `doc:/${i + 1}`) }), delivered = [], said = [] } = {}) =>
    async (_m, p) => {
      calls.push(p.x < 0 ? `${p.type} away` : p.type);
      if (p.x < 0) return;
      const dt = nativeTransfer(p, fileMimes);
      const domType = p.type === 'dragEnter' ? 'dragenter' : p.type === 'dragOver' ? 'dragover' : 'drop';
      const ev = new Drag(domType, { dataTransfer: dt, clientX: p.x, clientY: p.y });
      ev.isTrusted = true;
      target.dispatchEvent(ev);
      if (domType === 'drop' && ev.exactDropAt?.el === zone) {
        ev.exactTaken = true;
        receive(ev, glue, (...args) => { delivered.push(args); return true; }, (line) => said.push(line), zone);
      }
    };
  try {
    const calls = [];
    await fileDrag({
      kind: 'drop',
      opts: { drop: [fixture('sample.png')], text: 'caption' },
      id: 1,
      x: 10,
      y: 10,
      dragged: null,
      call: makeCall(field, calls, { fileMimes: { 'sample.png': 'image/png' } }),
      evaluate,
    });
    expect(calls).toEqual(['dragEnter', 'dragOver', 'drop']);

    // Directory is refused on application/octet-stream and accepted on files.
    zoneRule = 'application/octet-stream';
    doc.elementFromPoint = () => zone;
    let dirErr = '';
    const dirCalls = [];
    try {
      await fileDrag({ kind: 'drop', opts: { drop: ['/tmp'] }, id: 1, x: 10, y: 10, dragged: null, call: makeCall(zone, dirCalls, { fileMimes: { tmp: '__dir__' } }), evaluate });
    } catch (e) { dirErr = e.message; }
    // A target the probe finds refusing still gets the release, which the page refuses (LLP 1094.002 D3)
    expect(dirCalls).toEqual(['dragEnter', 'dragOver', 'drop']);
    expect(dirErr).toContain('took no drop');

    zoneRule = 'files';
    dirCalls.length = 0;
    await fileDrag({ kind: 'drop', opts: { drop: ['/tmp'] }, id: 1, x: 10, y: 10, dragged: null, call: makeCall(zone, dirCalls, { fileMimes: { tmp: '__dir__' } }), evaluate });
    expect(dirCalls).toEqual(['dragEnter', 'dragOver', 'drop']);

    // Listed extension with alternate Chromium MIME (.xml -> text/xml) and unlisted extension (.wasm -> application/wasm)
    // both pass the pre-dispatch probe so Chromium's own MIME metadata decides at native dispatch.
    zoneRule = 'text/xml';
    const xmlCalls = [];
    await fileDrag({ kind: 'drop', opts: { drop: [fixture('feed.xml')] }, id: 1, x: 10, y: 10, dragged: null, call: makeCall(zone, xmlCalls, { fileMimes: { 'feed.xml': 'text/xml' } }), evaluate });
    expect(xmlCalls).toEqual(['dragEnter', 'dragOver', 'drop']);

    zoneRule = 'application/wasm';
    const wasmCalls = [];
    await fileDrag({ kind: 'drop', opts: { drop: [fixture('device.wasm')] }, id: 1, x: 10, y: 10, dragged: null, call: makeCall(zone, wasmCalls, { fileMimes: { 'device.wasm': 'application/wasm' } }), evaluate });
    expect(wasmCalls).toEqual(['dragEnter', 'dragOver', 'drop']);

    // When Chromium exposes application/wasm during dragOver at an image/png target (verdict Forbidden, no drop fired),
    // fileDrag cleans up hover and reports refusal rather than silently returning success.
    zoneRule = 'image/png';
    const refusedSteps = [];
    let wasmRefusedErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [fixture('device.wasm')] },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => {
          refusedSteps.push(p.x < 0 ? `${p.type} away` : p.type);
          if (p.type === 'dragOver' && p.x >= 0) {
            const dt = new Transfer();
            dt.effectAllowed = 'copy';
            dt.items.add(new File([], 'device.wasm', { type: 'application/wasm' }));
            const ev = new Drag('dragover', { dataTransfer: dt, clientX: 10, clientY: 10 });
            ev.isTrusted = true;
            zone.dispatchEvent(ev);
          }
        },
        evaluate,
      });
    } catch (e) { wasmRefusedErr = e.message; }
    expect(wasmRefusedErr).toContain('took no drop');
    expect(refusedSteps).toEqual(['dragEnter', 'dragOver', 'drop', 'dragOver away', 'dragCancel away']);

    // Comment-only --url stripped by Chromium (no top-document drop) or iframe covering the target between probe and
    // native dispatch both run away() and throw `took no drop`.
    zoneRule = 'text/uri-list';
    const strippedSteps = [];
    let strippedErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], url: '# comment only\n' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => { strippedSteps.push(p.x < 0 ? `${p.type} away` : p.type); },
        evaluate,
      });
    } catch (e) { strippedErr = e.message; }
    expect(strippedErr).toContain('took no drop');
    expect(strippedSteps).toEqual(['dragEnter', 'dragOver', 'drop', 'dragOver away', 'dragCancel away']);

    // Async file drop whose file read settles with zero items logs refusal and reports `took no drop` once settled.
    zoneRule = 'text/xml';
    const zeroCalls = [], zeroDelivered = [], zeroSaid = [];
    let zeroErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [fixture('feed.xml')] },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: makeCall(zone, zeroCalls, {
          fileMimes: { 'feed.xml': 'text/xml' },
          glue: async () => ({
            dropped: async () => {
              await new Promise((r) => setTimeout(r, 5));
              return [];
            },
          }),
          delivered: zeroDelivered,
          said: zeroSaid,
        }),
        evaluate,
      });
    } catch (e) { zeroErr = e.message; }
    expect(zeroDelivered).toEqual([]);
    expect(zeroSaid.some((line) => line.includes('nothing it carried arrived'))).toBe(true);
    expect(zeroErr).toContain('took no drop');
    expect(zeroCalls).toEqual(['dragEnter', 'dragOver', 'drop']);

    // Non-editable contenteditable="false" island inside an editable ancestor refuses plain-text drop.
    const ceHost = {
      localName: 'div',
      isConnected: true,
      parentNode: null,
      getAttribute: () => null,
      hasAttribute: () => false,
      contains: (e) => e === ceHost || e === island,
      closest: (q) => (q.includes('contenteditable="true"') ? ceHost : null),
    };
    const island = {
      localName: 'span',
      isConnected: true,
      isContentEditable: false,
      namespaceURI: 'http://www.w3.org/1999/xhtml',
      parentNode: ceHost,
      getAttribute: (k) => (k === 'contenteditable' ? 'false' : null),
      hasAttribute: (k) => k === 'contenteditable',
      contains: (e) => e === island,
      closest: (q) => (q.includes('contenteditable="false"') ? island : q.includes('contenteditable="true"') ? ceHost : null),
      dispatchEvent: (e) => dispatchToDoc(island, e),
    };
    doc.elementFromPoint = () => island;
    let islandErr = '';
    const islandCalls = [];
    try {
      await fileDrag({ kind: 'drop', opts: { drop: [], text: 'plain' }, id: 1, x: 10, y: 10, dragged: null, call: async (_m, p) => { islandCalls.push(p.type); }, evaluate });
    } catch (e) { islandErr = e.message; }
    expect(islandCalls).toEqual([]);
    expect(islandErr).toContain('took no drop');
  } finally {
    stopPreGlueDropGuard(doc);
    globalThis.document = prevDoc;
  }
});

test('fileDrag release lifecycle handles untracked fields, navigation before or on drop, timeouts, and cleanup throws', async () => {
  const listeners = new Map();
  const field = {
    localName: 'input',
    isConnected: true,
    parentNode: null,
    closest: (q) => (q.includes('input') ? field : null),
    dispatchEvent: (e) => {
      e.target = field;
      for (const fn of [...(listeners.get(e.type) ?? [])]) fn(e);
    },
  };
  const doc = {
    addEventListener: (k, f) => { const list = listeners.get(k) ?? []; list.push(f); listeners.set(k, list); },
    removeEventListener: (k, f) => { const list = listeners.get(k); if (list) listeners.set(k, list.filter((x) => x !== f)); },
    elementFromPoint: () => field,
  };
  const prevDoc = globalThis.document;
  globalThis.document = doc;
  class Transfer {
    types = []; files = []; items = []; effectAllowed = 'copy'; dropEffect = 'none';
    setData(t) { this.items.push({ kind: 'string', type: t }); if (!this.types.includes(t)) this.types.push(t); }
  }
  class Drag {
    constructor(type, init) { Object.assign(this, init, { type, isTrusted: false, defaultPrevented: false }); }
    preventDefault() { this.defaultPrevented = true; }
  }
  const evaluate = (js) => Promise.resolve(new Function('DataTransfer', 'DragEvent', `return ${js}`)(Transfer, Drag));
  const simulateNavigate = (onTouch) => {
    delete globalThis[Symbol.for('exact.dropReleaseId')];
    delete globalThis[Symbol.for('exact.dropDocId')];
    delete globalThis[Symbol.for('exact.lastDropOutcome')];
    globalThis[Symbol.for('exact.dropProbeCleanup')]?.drop?.();
    globalThis[Symbol.for('exact.dropProbeCleanup')]?.hide?.();
    delete globalThis[Symbol.for('exact.dropProbeCleanup')];
    globalThis.exact = { documents: { holds: onTouch, releasing: onTouch, endHover: onTouch } };
  };
  try {
    const okSteps = [];
    await fileDrag({
      kind: 'drop',
      opts: { drop: [], text: 'hello' },
      id: 1,
      x: 10,
      y: 10,
      dragged: null,
      call: async (_m, p) => {
        okSteps.push(p.type);
        if (p.type === 'drop') {
          const dt = new Transfer();
          dt.setData('text/plain', 'hello');
          field.dispatchEvent(new Drag('drop', { dataTransfer: dt, clientX: 10, clientY: 10 }));
        }
      },
      evaluate,
    });
    expect(okSteps).toEqual(['dragEnter', 'dragOver', 'drop']);

    // Iframe covering the field between probe and native dispatch prevents top-document drop.
    const occludedSteps = [];
    let occludedErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'hello' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => { occludedSteps.push(p.x < 0 ? `${p.type} away` : p.type); },
        evaluate,
      });
    } catch (e) { occludedErr = e.message; }
    expect(occludedErr).toContain('took no drop');
    expect(occludedSteps).toEqual(['dragEnter', 'dragOver', 'drop', 'dragOver away', 'dragCancel away']);

    // Navigation between the acceptance probe and release arming refuses without arming or dispatching to replacement.
    const prevExact = globalThis.exact;
    {
      let probeGapTouched = false, probeGapErr = '';
      const probeGapSteps = [];
      let navigatedAfterProbe = false;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'probe-gap' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => { probeGapSteps.push(p.type); },
          evaluate: async (js) => {
            const res = await evaluate(js);
            if (!navigatedAfterProbe && js.includes('exactProbeFiles')) {
              navigatedAfterProbe = true;
              simulateNavigate(() => { probeGapTouched = true; });
            }
            return res;
          },
        });
      } catch (e) { probeGapErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(probeGapErr).toContain('took no drop');
      expect(probeGapErr).toContain('navigated before drop');
      expect(probeGapTouched).toBe(false);
      expect(probeGapSteps).toEqual([]);
    }

    // Navigation right after arming succeeds and before the first native dragEnter refuses without dispatching
    // any drag event to the replacement document.
    {
      let postArmTouched = false, postArmErr = '';
      const postArmSteps = [];
      let navigatedAfterArm = false;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'post-arm-nav' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => { postArmSteps.push(p.type); },
          evaluate: async (js) => {
            const res = await evaluate(js);
            if (!navigatedAfterArm && js.includes('releasing?.(true)')) {
              navigatedAfterArm = true;
              simulateNavigate(() => { postArmTouched = true; });
            }
            return res;
          },
        });
      } catch (e) { postArmErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(postArmErr).toContain('took no drop');
      expect(postArmErr).toContain('navigated before drop');
      expect(postArmTouched).toBe(false);
      expect(postArmSteps).toEqual([]);
    }

    // A refused probe followed immediately by navigation skips replacement-document cleanup even when a drag of the same
    // offer is held (another offer leaves before the probe, in its own document).
    {
      let refusedNavTouched = false, refusedNavErr = '';
      const refusedNavSteps = [];
      const prevDispatch = field.dispatchEvent;
      field.dispatchEvent = (e) => {
        if (e.exactProbe) { e.exactProbeVerdict = 'forbidden'; e.exactProbeField = false; }
        else prevDispatch(e);
      };
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'refused-nav' },
          id: 1,
          x: 10,
          y: 10,
          dragged: { x: 10, y: 10, data: { items: [{ mimeType: 'text/plain', data: 'refused-nav' }], files: [], dragOperationsMask: 1 } },
          call: async (_m, p) => { refusedNavSteps.push(p.type); },
          evaluate: async (js) => {
            const res = await evaluate(js);
            if (js.includes('exactProbeFiles')) simulateNavigate(() => { refusedNavTouched = true; });
            return res;
          },
        });
      } catch (e) { refusedNavErr = e.message; }
      finally {
        field.dispatchEvent = prevDispatch;
        globalThis.exact = prevExact;
      }
      expect(refusedNavErr).toContain('took no drop');
      expect(refusedNavTouched).toBe(false);
      expect(refusedNavSteps).toEqual([]);
    }

    // A refusing probe has the drag enter for real; a page that navigates on that entry hears nothing more of it
    {
      let entryTouched = false;
      const entrySteps = [];
      const prevDispatch = field.dispatchEvent;
      field.dispatchEvent = (e) => {
        if (e.exactProbe) { e.exactProbeVerdict = 'forbidden'; e.exactProbeField = false; }
        else prevDispatch(e);
      };
      const entered = await fileDrag({
        kind: 'drop', opts: { drop: [], text: 'entry-nav' }, id: 1, x: 10, y: 10, dragged: null,
        call: async (_m, p) => { entrySteps.push(p.type); if (p.type === 'dragEnter') simulateNavigate(() => { entryTouched = true; }); },
        evaluate,
      }).catch((e) => e);
      field.dispatchEvent = prevDispatch;
      globalThis.exact = prevExact;
      expect([entered.message, entered.dragged]).toEqual(['view 1 took no drop: the page navigated before drop', null]);
      expect(entryTouched).toBe(false);
      expect(entrySteps).toEqual(['dragEnter']);
    }

    // Only the release's own record decides: an older record of a refusal marks nothing, as arming the release replaces it
    {
      const staleSteps = [];
      const prevDispatch = field.dispatchEvent;
      field.dispatchEvent = (e) => {
        if (e.exactProbe) { e.exactProbeVerdict = 'forbidden'; e.exactProbeField = false; }
        else prevDispatch(e);
      };
      globalThis[Symbol.for('exact.lastDropOutcome')] = { hoverVerdict: 'forbidden', dropped: false, claimed: false, tracked: true, pending: null };
      const stale = await fileDrag({ kind: 'drop', opts: { drop: [], text: 'stale' }, id: 1, x: 10, y: 10, dragged: null, call: async (_m, p) => { staleSteps.push(p.type); }, evaluate }).catch((e) => e);
      field.dispatchEvent = prevDispatch;
      globalThis.exact = prevExact;
      expect([stale.message, stale.refused, stale.dragged]).toEqual(['view 1 took no drop: nothing at its middle takes this drag', false, null]);
      expect(staleSteps).toEqual(['dragEnter', 'dragOver', 'drop', 'dragOver', 'dragCancel']);
    }

    // Payload-switch cleanup fails closed (no dragCancel or endHover) on Chrome "Cannot find default execution context"
    // or any unrecognized protocol error during the document recheck.
    {
      const { PassThrough } = await import('node:stream');
      const { Cdp } = await import('./agent-launch.mjs');
      const makeProtoErr = async (message) => {
        const out = new PassThrough(), inp = new PassThrough();
        const cdp = new Cdp(inp, out);
        const pending = cdp.send('Runtime.evaluate', { expression: '1' }, 's1', 1000);
        out.write(`${JSON.stringify({ id: 1, error: { message } })}\0`);
        return pending.catch((e) => e);
      };
      for (const msg of ['Cannot find default execution context', 'Execution was terminated']) {
        let recheckErr = '', recheckTouched = false;
        const recheckSteps = [];
        try {
          await fileDrag({
            kind: 'drop',
            opts: { drop: [], text: 'new-payload' },
            id: 1,
            x: 10,
            y: 10,
            dragged: { x: 10, y: 10, data: { items: [{ mimeType: 'text/plain', data: 'old-payload' }], files: [], dragOperationsMask: 1 } },
            call: async (_m, p) => {
              recheckSteps.push(p.type);
              if (p.type === 'dragOver' && p.x < 0) simulateNavigate(() => { recheckTouched = true; });
            },
            evaluate: async (js) => {
              if (js.startsWith('globalThis[Symbol.for("exact.dropDocId")] ===') && !js.includes('?.')) {
                throw await makeProtoErr(msg);
              }
              return evaluate(js);
            },
          });
        } catch (e) { recheckErr = e.message; }
        finally { globalThis.exact = prevExact; }
        expect(recheckTouched).toBe(false);
        expect(recheckSteps).toEqual(['dragOver']);
        if (msg === 'Cannot find default execution context') expect(recheckErr).toContain('the page changed as the held drag left it');
        else expect(recheckErr).toContain('Execution was terminated');
      }
    }

    // A page replaced after the held drag of another offer left, as the probe is sent, hears no probe and no drag of the
    // new offer: the probe checks the token the release stamped before that drag left, in the same evaluation (LLP
    // 1094.002 D6).
    {
      let swapErr = '', swapTouched = false, probed = 0;
      const swapSteps = [];
      const prevDispatch = field.dispatchEvent;
      field.dispatchEvent = (e) => { if (e.exactProbe) probed++; return prevDispatch(e); };
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'new-offer' },
          id: 1,
          x: 10,
          y: 10,
          dragged: { x: 10, y: 10, data: { items: [{ mimeType: 'text/plain', data: 'old-offer' }], files: [], dragOperationsMask: 1 } },
          call: async (_m, p) => { swapSteps.push(p.type); },
          evaluate: async (js) => {
            if (js.includes('exactProbeFiles')) simulateNavigate(() => { swapTouched = true; });
            return evaluate(js);
          },
        });
      } catch (e) { swapErr = e.message; }
      finally {
        field.dispatchEvent = prevDispatch;
        globalThis.exact = prevExact;
      }
      expect(swapErr).toContain('the page changed as the held drag left it');
      expect([swapTouched, probed]).toEqual([false, 0]);
      expect(swapSteps).toEqual(['dragOver', 'dragCancel']);
    }

    // A `dragenter` of another offer than the held one likewise holds no drag in a page replaced as the held one left
    {
      let enterTouched = false;
      const enterSteps = [];
      const held = await fileDrag({
        kind: 'dragenter',
        opts: { dragenter: [], text: 'new-hold' },
        id: 1,
        x: 10,
        y: 10,
        dragged: { x: 10, y: 10, data: { items: [{ mimeType: 'text/plain', data: 'old-hold' }], files: [], dragOperationsMask: 1 } },
        call: async (_m, p) => { enterSteps.push(p.type); },
        evaluate: async (js) => {
          if (js.includes('elementFromPoint') && !js.includes('exactProbeFiles')) simulateNavigate(() => { enterTouched = true; });
          return evaluate(js);
        },
      }).catch((e) => e);
      globalThis.exact = prevExact;
      expect([held.message, held.dragged]).toEqual(['view 1 holds no drag: the page changed as the held drag left it', null]);
      expect(enterTouched).toBe(false);
      expect(enterSteps).toEqual(['dragOver', 'dragCancel']);
    }

    // A point outside the viewport, where `elementFromPoint` finds nothing, takes no drop and holds no drag, whatever the
    // named node declares: nothing is sent, and the drop's error is no refusal (LLP 1094.002 D6)
    {
      const offSteps = [];
      doc.elementFromPoint = () => null;
      try {
        const dropped = await fileDrag({ kind: 'drop', opts: { drop: [], text: 'away' }, id: 1, x: 10, y: 900, dragged: null, call: async (_m, p) => { offSteps.push(p.type); }, evaluate }).catch((e) => e);
        expect([dropped.message, dropped.refused]).toEqual(['view 1 took no drop: its point is outside the viewport, where no drag reaches; scroll it into view first', false]);
        const held = await fileDrag({ kind: 'dragenter', opts: { dragenter: [], text: 'away' }, id: 1, x: 10, y: 900, dragged: null, call: async (_m, p) => { offSteps.push(p.type); }, evaluate }).catch((e) => e);
        expect([held.message, held.dragged]).toEqual(['view 1 holds no drag: its point is outside the viewport, where no drag reaches; scroll it into view first', null]);
      } finally {
        doc.elementFromPoint = () => field;
        globalThis.exact = prevExact;
      }
      expect(offSteps).toEqual([]);
    }

    // Something over the named node at its point takes a drag aimed at that node, which the test did not aim at: refused
    // unmarked, sending nothing, as iOS refuses it; the named node's own descendant at the point is its own (LLP
    // 1094.002 D6)
    {
      const coverSteps = [], named = { contains: () => false };
      const send = async (_m, p) => { coverSteps.push(p.type); };
      globalThis.exact = { ...(prevExact ?? {}), views: new Map([[1, named]]) };
      try {
        const dropped = await fileDrag({ kind: 'drop', opts: { drop: [], text: 'aimed' }, id: 1, x: 10, y: 10, dragged: null, call: send, evaluate }).catch((e) => e);
        expect([dropped.message, dropped.refused]).toEqual(['view 1 took no drop: something else covers its middle, and a drag there reaches what is over it', false]);
        const held = await fileDrag({ kind: 'dragenter', opts: { dragenter: [], text: 'aimed' }, id: 1, x: 10, y: 10, dragged: null, call: send, evaluate }).catch((e) => e);
        expect(held.message).toBe('view 1 holds no drag: something else covers its middle, and a drag there reaches what is over it');
        expect(coverSteps).toEqual([]);
        // A cover the drag's own entry mounts takes no drop in the named node's name
        let covering = false;
        named.contains = (el) => !covering && el === field;
        const late = await fileDrag({ kind: 'drop', opts: { drop: [], text: 'aimed' }, id: 1, x: 10, y: 10, dragged: null, evaluate,
          call: async (_m, p) => { coverSteps.push(p.type); if (p.type === 'dragEnter') covering = true; } }).catch((e) => e);
        expect([late.message, late.refused]).toEqual(['view 1 took no drop: something else covers its middle, and a drag there reaches what is over it', undefined]);
        expect(coverSteps.splice(0)).toEqual(['dragEnter', 'dragOver', 'dragOver', 'dragCancel']);
        named.contains = () => false;
        globalThis.exact.views = new Map();
        const gone = await fileDrag({ kind: 'drop', opts: { drop: [], text: 'aimed' }, id: 1, x: 10, y: 10, dragged: null, call: send, evaluate }).catch((e) => e);
        expect([gone.message, gone.refused], 'a named node no longer on the page is not aimed at').toEqual(['view 1 took no drop: something else covers its middle, and a drag there reaches what is over it', false]);
        globalThis.exact.views = new Map([[1, named]]);
        named.contains = (el) => el === field;
        await fileDrag({ kind: 'dragenter', opts: { dragenter: [], text: 'aimed' }, id: 1, x: 10, y: 10, dragged: null, call: send, evaluate });
        expect(coverSteps).toEqual(['dragEnter', 'dragOver']);
      } finally {
        globalThis.exact = prevExact;
      }
    }

    // Navigation during dragEnter stops before dragOver/drop, leaves replacement document untouched, and throws refusal.
    for (const navPhase of ['dragEnter', 'dragOver']) {
      const preNavSteps = [];
      let replacementTouched = false;
      let preNavErr = '';
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'early-nav' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => {
            preNavSteps.push(p.x < 0 ? `${p.type} away` : p.type);
            if (p.type === navPhase && p.x >= 0) simulateNavigate(() => { replacementTouched = true; });
          },
          evaluate,
        });
      } catch (e) { preNavErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(preNavErr).toContain('took no drop');
      expect(preNavErr).toContain('navigated before drop');
      expect(replacementTouched).toBe(false);
      expect(preNavSteps).toEqual(navPhase === 'dragEnter' ? ['dragEnter'] : ['dragEnter', 'dragOver']);
    }

    // Dispatch rejection after navigation still leaves replacement document holds()/endHover()/releasing() untouched.
    let rejectNavTouched = false;
    let rejectNavErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'reject-after-nav' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => {
          if (p.type === 'dragEnter') {
            simulateNavigate(() => { rejectNavTouched = true; });
            throw new Error('dispatch rejected');
          }
        },
        evaluate,
      });
    } catch (e) { rejectNavErr = e.message; }
    finally { globalThis.exact = prevExact; }
    expect(rejectNavErr).toBe('dispatch rejected');
    expect(rejectNavTouched).toBe(false);

    // Navigation to a replacement document without a readable same-origin confirmation surfaces as unverifiable
    // rather than reporting confirmed delivery, while leaving the replacement document untouched.
    const navSteps = [];
    let replacementTouched = false, navErr = '';
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'go' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => {
          navSteps.push(p.x < 0 ? `${p.type} away` : p.type);
          if (p.type === 'drop') simulateNavigate(() => { replacementTouched = true; });
        },
        evaluate,
      });
    } catch (e) { navErr = e.message; }
    finally {
      globalThis.exact = prevExact;
    }
    expect(navSteps).toEqual(['dragEnter', 'dragOver', 'drop']);
    expect(navErr).toContain('drop outcome could not be verified');
    expect(replacementTouched).toBe(false);

    // Same-origin sessionStorage distinguishes navigation in the gap after stillArmed() (refused, replacement untouched)
    // from a claimed drop that navigates (accepted, replacement untouched, storage key removed).
    const storageMap = new Map();
    const prevStorage = globalThis.sessionStorage;
    const prevAdd = globalThis.addEventListener;
    const prevRemove = globalThis.removeEventListener;
    const winListeners = new Map();
    globalThis.sessionStorage = {
      getItem: (k) => (storageMap.has(k) ? storageMap.get(k) : null),
      setItem: (k, v) => { storageMap.set(k, String(v)); },
      removeItem: (k) => { storageMap.delete(k); },
    };
    globalThis.addEventListener = (t, fn) => { const l = winListeners.get(t) ?? []; l.push(fn); winListeners.set(t, l); };
    globalThis.removeEventListener = (t, fn) => { const l = winListeners.get(t); if (l) winListeners.set(t, l.filter((x) => x !== fn)); };
    const firePageHide = () => { for (const fn of [...(winListeners.get('pagehide') ?? [])]) fn(); };
    try {
      let gapTouched = false, gapErr = '', gapRefused;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'gap' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => {
            if (p.type === 'drop') {
              firePageHide();
              delete globalThis[Symbol.for('exact.dropDocId')];
              simulateNavigate(() => { gapTouched = true; });
            }
          },
          evaluate,
        });
      } catch (e) { gapErr = e.message; gapRefused = e.refused; }
      finally { globalThis.exact = prevExact; }
      expect(gapErr).toContain('took no drop');
      // A replacement document never heard the page's verdict, so the step cannot count it as the host's refusal
      expect(gapRefused).toBe(false);
      expect(gapTouched).toBe(false);
      expect(storageMap.size).toBe(0);

      let claimedNavTouched = false;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'claimed-go' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => {
            if (p.type === 'drop') {
              const dt = new Transfer();
              dt.setData('text/plain', 'claimed-go');
              field.dispatchEvent(new Drag('drop', { dataTransfer: dt, clientX: 10, clientY: 10 }));
              firePageHide();
              delete globalThis[Symbol.for('exact.dropDocId')];
              simulateNavigate(() => { claimedNavTouched = true; });
            }
          },
          evaluate,
        });
      } finally {
        globalThis.exact = prevExact;
      }
      expect(claimedNavTouched).toBe(false);
      expect(storageMap.size).toBe(0);

      // No-drop fallback skips CDP dragOver/dragCancel and page callbacks when the document is replaced before away()
      // begins, and leaves endHover untouched if navigation occurs mid-away().
      let postEndNavTouched = false, postEndNavErr = '';
      const postEndNavSteps = [];
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'post-end-nav' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => { postEndNavSteps.push(p.x < 0 ? `${p.type} away` : p.type); },
          evaluate: async (js) => {
            const res = await evaluate(js);
            if (res === 'unclaimed-nodrop') simulateNavigate(() => { postEndNavTouched = true; });
            return res;
          },
        });
      } catch (e) { postEndNavErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(postEndNavErr).toContain('took no drop');
      expect(postEndNavTouched).toBe(false);
      expect(postEndNavSteps).toEqual(['dragEnter', 'dragOver', 'drop']);

      let fallbackTouched = false, fallbackErr = '';
      const fallbackSteps = [];
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'fallback' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => {
            fallbackSteps.push(p.x < 0 ? `${p.type} away` : p.type);
            if (p.type === 'dragOver' && p.x < 0) {
              delete globalThis[Symbol.for('exact.dropDocId')];
              simulateNavigate(() => { fallbackTouched = true; });
            }
          },
          evaluate,
        });
      } catch (e) { fallbackErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(fallbackErr).toContain('took no drop');
      expect(fallbackTouched).toBe(false);
      expect(fallbackSteps).toEqual(['dragEnter', 'dragOver', 'drop', 'dragOver away']);

      // Same-origin navigation occurring while pending async file delivery is awaited (context destroyed mid-end)
      // leaves sessionStorage marked unclaimed via pagehide and reports refusal rather than success.
      const { PassThrough } = await import('node:stream');
      const { Cdp } = await import('./agent-launch.mjs');
      const protocolNavGone = async () => {
        const out = new PassThrough(), inp = new PassThrough();
        const cdp = new Cdp(inp, out);
        const pending = cdp.send('Runtime.evaluate', { expression: '1' }, 's1', 1000);
        out.write(`${JSON.stringify({ id: 1, error: { message: 'Inspected target navigated or closed' } })}\0`);
        return pending.catch((e) => e);
      };
      let pendingNavErr = '';
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'pending-nav' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async (_m, p) => {
            if (p.type === 'drop') {
              globalThis[Symbol.for('exact.lastDropOutcome')] = {
                dropped: true,
                claimed: false,
                tracked: true,
                pending: new Promise(() => {}),
              };
            }
          },
          evaluate: async (js) => {
            if (js.includes('releasing?.(false)')) {
              // Start end setup (which runs drop cleanup + holds/releasing false while keeping pagehide armed),
              // then simulate navigation destroying execution context while awaiting o.pending.
              const endPromise = evaluate(js);
              firePageHide();
              simulateNavigate(() => {});
              void endPromise;
              throw await protocolNavGone();
            }
            return evaluate(js);
          },
        });
      } catch (e) { pendingNavErr = e.message; }
      finally { globalThis.exact = prevExact; }
      expect(pendingNavErr).toContain('took no drop');
      expect(storageMap.size).toBe(0);

      // Cross-origin navigation (empty replacement storage) or unreadable replacement status while pending also
      // rejects as unverifiable rather than reporting delivery.
      for (const mode of ['cross-origin', 'failed-read']) {
        let unverifiedErr = '';
        try {
          await fileDrag({
            kind: 'drop',
            opts: { drop: [], text: mode },
            id: 1,
            x: 10,
            y: 10,
            dragged: null,
            call: async (_m, p) => {
              if (p.type === 'drop') {
                globalThis[Symbol.for('exact.lastDropOutcome')] = {
                  dropped: true,
                  claimed: false,
                  tracked: true,
                  pending: new Promise(() => {}),
                };
              }
            },
            evaluate: async (js) => {
              if (js.includes('releasing?.(false)')) {
                const endPromise = evaluate(js);
                firePageHide();
                if (mode === 'cross-origin') storageMap.clear();
                simulateNavigate(() => {});
                void endPromise;
                throw await protocolNavGone();
              }
              if (mode === 'failed-read' && js.includes('sessionStorage?.getItem') && !js.includes('dropReleaseId')) {
                throw new Error('replacement context not ready');
              }
              return evaluate(js);
            },
          });
        } catch (e) { unverifiedErr = e.message; }
        finally {
          globalThis.exact = prevExact;
          storageMap.clear();
        }
        expect(unverifiedErr).toContain('drop outcome could not be verified');
      }
    } finally {
      globalThis.sessionStorage = prevStorage;
      globalThis.addEventListener = prevAdd;
      globalThis.removeEventListener = prevRemove;
    }

    // A stalled drop outcome that hits the CDP deadline propagates as an indeterminate timeout rather than success.
    let timeoutErr = null;
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'slow' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async () => {},
        evaluate: async (js) => {
          if (js.includes('releasing?.(false)')) {
            throw new Error('Runtime.evaluate did not answer within 750 ms');
          }
          return evaluate(js);
        },
      });
    } catch (e) { timeoutErr = e; }
    expect(timeoutErr?.message).toContain('drop outcome could not be verified');
    expect(timeoutErr?.message).toContain('did not answer within 750 ms');
    expect(timeoutErr?.dragged).toBeNull();

    // Unexpected CDP failures (such as "Execution was terminated") disarm the armed release hold on the still-live
    // document and surface as an indeterminate error rather than reporting delivery.
    let terminatedErr = null;
    let disarmCalled = false;
    globalThis.exact = { documents: { holds: () => {}, releasing: (on) => { if (!on) disarmCalled = true; } } };
    let endCalls = 0;
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'term' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async () => {},
        evaluate: async (js) => {
          if (js.includes('releasing?.(false)') && ++endCalls === 1) {
            throw new Error('Execution was terminated (Runtime.evaluate)');
          }
          return evaluate(js);
        },
      });
    } catch (e) { terminatedErr = e; }
    finally { globalThis.exact = prevExact; }
    expect(terminatedErr?.message).toContain('drop outcome could not be verified');
    expect(terminatedErr?.message).toContain('Execution was terminated');
    expect(terminatedErr?.dragged).toBeNull();
    expect(disarmCalled).toBe(true);
    expect(globalThis[Symbol.for('exact.dropReleaseId')]).toBeNull();

    // Untagged JS Error exceptions (even with an exact lifecycle message) and falsy throws (`0`, `""`, `undefined`)
    // inside cleanup still run releasing(false) and surface as indeterminate rather than page loss.
    for (const thrown of [new Error('Execution context was destroyed.'), 0, '', undefined]) {
      let jsErr = null, releasedAfterThrow = false;
      globalThis.exact = { documents: { holds: () => { throw thrown; }, releasing: (on) => { if (!on) releasedAfterThrow = true; } } };
      try {
        await fileDrag({ kind: 'drop', opts: { drop: [], text: 'boom' }, id: 1, x: 10, y: 10, dragged: null, call: async () => {}, evaluate });
      } catch (e) { jsErr = e; }
      finally { globalThis.exact = prevExact; }
      expect(releasedAfterThrow).toBe(true);
      const expected = thrown instanceof Error ? thrown.message : String(thrown);
      expect(jsErr?.message).toContain(`drop outcome could not be verified: ${expected}`);
      expect(jsErr?.dragged).toBeNull();
    }

    // Missing, primitive, or malformed receipts from the final release evaluation or armed probe never report success.
    for (const badReceipt of [undefined, null, true, false, 0, '', {}, { claimed: true }]) {
      let receiptErr = null;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'missing-receipt' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async () => {},
          evaluate: async (js) => {
            if (js.includes('releasing?.(false)')) {
              await evaluate(js);
              return badReceipt;
            }
            return evaluate(js);
          },
        });
      } catch (e) { receiptErr = e; }
      expect(receiptErr?.message).toContain('drop outcome could not be verified: release returned no valid drop receipt');
      expect(receiptErr?.dragged).toBeNull();
    }

    for (const badArmed of [undefined, null, 'true']) {
      let armedErr = null;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'missing-armed' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async () => {},
          evaluate: async (js) => {
            if (js.includes('exact.dropReleaseId') && !js.includes('releasing?.(')) return badArmed;
            return evaluate(js);
          },
        });
      } catch (e) { armedErr = e; }
      expect(armedErr?.message).toContain('drop outcome could not be verified: missing release probe result');
      expect(armedErr?.dragged).toBeNull();
    }

    // Polluting Object.prototype.then cannot coerce the async release receipt to undefined or report false success.
    const prevObjThen = Object.getOwnPropertyDescriptor(Object.prototype, 'then');
    Object.defineProperty(Object.prototype, 'then', {
      configurable: true,
      writable: true,
      value(resolve) { resolve(undefined); },
    });
    try {
      await fileDrag({
        kind: 'drop',
        opts: { drop: [], text: 'polluted-ok' },
        id: 1,
        x: 10,
        y: 10,
        dragged: null,
        call: async (_m, p) => {
          if (p.type === 'drop') {
            const dt = new Transfer();
            dt.setData('text/plain', 'polluted-ok');
            field.dispatchEvent(new Drag('drop', { dataTransfer: dt, clientX: 10, clientY: 10 }));
          }
        },
        evaluate,
      });
      let pollutedRefusal = null;
      try {
        await fileDrag({
          kind: 'drop',
          opts: { drop: [], text: 'polluted-refuse' },
          id: 1,
          x: 10,
          y: 10,
          dragged: null,
          call: async () => {},
          evaluate,
        });
      } catch (e) { pollutedRefusal = e; }
      expect(pollutedRefusal?.message).toContain('took no drop');
      expect(pollutedRefusal?.dragged).toBeNull();
    } finally {
      if (prevObjThen) Object.defineProperty(Object.prototype, 'then', prevObjThen);
      else delete Object.prototype.then;
    }
  } finally {
    globalThis.document = prevDoc;
  }
});

test('fileDrag accepts a file drop on an enabled file input, refuses mismatched counts/disabled/forbidden, and names positioned covers as that point', async () => {
  const prevExact = globalThis.exact;
  const dir = mkdtempSync(join(tmpdir(), 'exact-file-input-drag-'));
  const f1 = join(dir, 'one.txt'), f2 = join(dir, 'two.txt');
  writeFileSync(f1, 'one');
  writeFileSync(f2, 'two');
  const srv = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch: () => new Response(`<!doctype html>
      <input id="single" type="file" style="position:fixed;left:0;top:0;width:160px;height:40px">
      <input id="multi" type="file" multiple style="position:fixed;left:0;top:50px;width:160px;height:40px">
      <input id="off" type="file" disabled style="position:fixed;left:0;top:100px;width:160px;height:40px">
      <div id="forbid" data-dropaccept="none" style="position:fixed;left:0;top:150px;width:160px;height:40px">
        <input id="inside-forbid" type="file" style="width:160px;height:40px">
      </div>
      <div id="under" style="position:fixed;left:200px;top:0;width:120px;height:60px"></div>
      <div id="cover" style="position:fixed;left:200px;top:0;width:40px;height:60px"></div>
      <script>
        window.changes = [];
        for (const id of ['single', 'multi', 'off', 'inside-forbid']) {
          const el = document.getElementById(id);
          el.addEventListener('change', () => window.changes.push([id, [...el.files].map(f => f.name)]));
        }
        window.exact = {
          views: new Map([
            [1, document.getElementById('single')],
            [2, document.getElementById('multi')],
            [3, document.getElementById('off')],
            [4, document.getElementById('inside-forbid')],
            [5, document.getElementById('under')],
          ]),
        };
      </script>`, { headers: { 'Content-Type': 'text/html' } }),
  });
  let browser;
  try {
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    const cdp = await page.context().newCDPSession(page);
    await page.goto(srv.url.href);
    const call = (method, params) => cdp.send(method, params);
    const evaluate = (expr) => page.evaluate((code) => (0, eval)(code), expr);

    // 1. Bare page: single file on <input type="file"> succeeds and populates input.files.
    await fileDrag({ kind: 'drop', opts: { drop: [f1] }, id: 1, x: 40, y: 20, dragged: null, call, evaluate });
    expect(await page.evaluate(() => [...document.getElementById('single').files].map((f) => f.name))).toEqual(['one.txt']);
    // 2. Multiple files on single-file input refused before drop; multiple files on `multiple` input succeed.
    await expect(fileDrag({ kind: 'drop', opts: { drop: [f1, f2] }, id: 1, x: 40, y: 20, dragged: null, call, evaluate }))
      .rejects.toThrow('view 1 took no drop: nothing at its middle takes this drag');
    await fileDrag({ kind: 'drop', opts: { drop: [f1, f2] }, id: 2, x: 40, y: 70, dragged: null, call, evaluate });
    expect(await page.evaluate(() => [...document.getElementById('multi').files].map((f) => f.name))).toEqual(['one.txt', 'two.txt']);
    // 3. Disabled file input and plain-text-only drop on file input are refused.
    await expect(fileDrag({ kind: 'drop', opts: { drop: [f1] }, id: 3, x: 40, y: 120, dragged: null, call, evaluate }))
      .rejects.toThrow('view 3 took no drop');
    await expect(fileDrag({ kind: 'drop', opts: { drop: [], text: 'hello' }, id: 1, x: 40, y: 20, dragged: null, call, evaluate }))
      .rejects.toThrow('view 1 took no drop');
    // 4. Positioned covered drag says "that point", not "its middle".
    await expect(fileDrag({ kind: 'drop', opts: { drop: [f1], at: [10, 10] }, id: 5, x: 210, y: 10, dragged: null, call, evaluate }))
      .rejects.toThrow('view 5 took no drop: something else covers that point, and a drag there reaches what is over it');
    // 5. With Exact's pre-glue drop guard active (the real Exact drop tracker), an enabled file input still claims
    // its file drop, while a refusing Exact drop ancestor (`dropAccept="none"`) still refuses.
    const listeners = new Map();
    const doc = {
      addEventListener: (t, fn) => { if (!listeners.has(t)) listeners.set(t, new Set()); listeners.get(t).add(fn); },
      removeEventListener: (t, fn) => listeners.get(t)?.delete(fn),
      elementFromPoint: () => null,
    };
    const prevDoc = globalThis.document;
    globalThis.document = doc;
    try {
      installPreGlueDropGuard(doc);
      const fire = (target, files) => {
        const dt = { types: ['Files'], files, items: files.map((f) => ({ kind: 'file', type: f.type, getAsFile: () => f })), effectAllowed: 'copy' };
        const ev = { type: 'drop', target, clientX: 10, clientY: 10, dataTransfer: dt, preventDefault() {}, stopPropagation() {} };
        for (const fn of [...(listeners.get('drop') ?? [])]) fn(ev);
        return globalThis[Symbol.for('exact.lastDropOutcome')];
      };
      const oneInput = { localName: 'input', multiple: false, isConnected: true, parentNode: null, closest: (s) => (s.includes('type=file') ? oneInput : null) };
      expect(fire(oneInput, [{ name: 'a.txt', type: 'text/plain' }])).toMatchObject({ dropped: true, claimed: true, tracked: true });
      expect(fire(oneInput, [{ name: 'a.txt', type: 'text/plain' }, { name: 'b.txt', type: 'text/plain' }])).toMatchObject({ dropped: true, claimed: false, tracked: true });
      const multiInput = { localName: 'input', multiple: true, isConnected: true, parentNode: null, closest: (s) => (s.includes('type=file') ? multiInput : null) };
      expect(fire(multiInput, [{ name: 'a.txt', type: 'text/plain' }, { name: 'b.txt', type: 'text/plain' }])).toMatchObject({ dropped: true, claimed: true, tracked: true });
      const forbidding = { localName: 'div', isConnected: true, parentNode: null, getAttribute: (k) => (k === 'data-dropaccept' ? 'none' : null), hasAttribute: (k) => k === 'data-dropaccept', closest: () => null, exactDrop: { allowed: () => true, capture: () => '' } };
      const nestedInput = { localName: 'input', multiple: false, isConnected: true, parentNode: forbidding, closest: (s) => (s.includes('type=file') ? nestedInput : null) };
      expect(fire(nestedInput, [{ name: 'a.txt', type: 'text/plain' }])).toMatchObject({ dropped: true, claimed: false, refused: true, tracked: true });
      stopPreGlueDropGuard(doc);
    } finally {
      globalThis.document = prevDoc;
    }
  } finally {
    await browser?.close();
    srv.stop(true);
    rmSync(dir, { recursive: true, force: true });
    globalThis.exact = prevExact;
  }
}, 30000);
