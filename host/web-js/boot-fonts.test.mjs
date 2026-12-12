import { describe, expect, test } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { extname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { beforeSheetSwap, disableLateFaces, waitForFaces } from './boot-fonts.js';
import { webCompiler } from './module.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { drivable } from '../../scripts/coverage.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.ttf': 'font/ttf' };

function fakeRule(props, type = 5, extra = {}) {
  return {
    type,
    style: { getPropertyValue: (name) => props[name] ?? '' },
    ...extra,
  };
}

function makeMockFontFace({ throwOnNew = false } = {}) {
  const created = [];
  class MockFontFace {
    constructor(family, source, descriptors = {}) {
      if (throwOnNew) throw new Error('FontFace failed');
      this.family = family;
      this.source = source;
      this.descriptors = { ...descriptors };
      this.weight = descriptors.weight ?? 'normal';
      this.style = descriptors.style ?? 'normal';
      this.stretch = descriptors.stretch ?? 'normal';
      this.unicodeRange = descriptors.unicodeRange ?? 'U+0-10FFFF';
      this.display = descriptors.display ?? 'auto';
      this.status = 'error';
      this.caught = false;
      this.loaded = { catch: (fn) => { this.caught = true; fn?.(); return Promise.resolve(); } };
      created.push(this);
    }
  }
  return { MockFontFace, created };
}

function makeSheet(rules, {
  disabled = false, mediaText = '', throwOnRules = false, throwOnDelete = false, deleteThrowsOnce = false,
} = {}) {
  const deleted = [];
  let deleteThrew = false;
  const sheet = {
    disabled,
    media: { mediaText },
    get cssRules() {
      if (throwOnRules) throw new DOMException('Blocked cross-origin sheet', 'SecurityError');
      return rules;
    },
    deleteRule(index) {
      if (throwOnDelete || (deleteThrowsOnce && !deleteThrew)) {
        deleteThrew = true;
        throw new DOMException('Read-only sheet', 'NoModificationAllowedError');
      }
      deleted.push(index);
      rules.splice(index, 1);
    },
  };
  return { sheet, rules, deleted };
}

function fakeDoc(faces, rules, {
  preceding = [], following = [], nullSheet = false, omitStyleSheets = false,
  defaultView = undefined, throwOnFontFace = false, omitFontFace = false, throwOnAdd = false, ...sheetOpts
} = {}) {
  const built = nullSheet ? { sheet: null, rules, deleted: [] } : makeSheet(rules, sheetOpts);
  const styleSheets = omitStyleSheets ? undefined : [...preceding, ...(built.sheet ? [built.sheet] : []), ...following];
  const { MockFontFace, created } = makeMockFontFace({ throwOnNew: throwOnFontFace });
  const fonts = new Set(faces);
  if (throwOnAdd) {
    fonts.add = () => { throw new Error('FontFaceSet.add failed'); };
  }
  const view = defaultView === null ? undefined : {
    navigator: { vendor: 'Apple Computer, Inc.' },
    ...(omitFontFace ? {} : { FontFace: MockFontFace }),
    ...(defaultView ?? {}),
  };
  const doc = {
    fonts,
    defaultView: view,
    styleSheets,
    querySelector: (selector) => (selector === 'style[data-exact-faces]' ? { sheet: built.sheet } : null),
  };
  return { doc, sheet: built.sheet, deleted: built.deleted, rules, fonts, stubs: created };
}

function installFakeTimers() {
  const origSet = globalThis.setTimeout, origClear = globalThis.clearTimeout;
  let now = 0, nextId = 1;
  const timers = new Map(), cleared = [];
  globalThis.setTimeout = (fn, delay = 0) => {
    const id = nextId++;
    timers.set(id, { id, fn, delay, due: now + delay });
    return id;
  };
  globalThis.clearTimeout = (id) => {
    cleared.push(id);
    timers.delete(id);
  };
  return {
    timers,
    cleared,
    advance(ms) {
      now += ms;
      for (const t of [...timers.values()].filter((e) => e.due <= now).sort((a, b) => a.due - b.due)) {
        if (!timers.delete(t.id)) continue;
        t.fn();
      }
    },
    restore() {
      globalThis.setTimeout = origSet;
      globalThis.clearTimeout = origClear;
    },
  };
}

const flush = async () => { for (let i = 0; i < 4; i++) await Promise.resolve(); };
const WEBKIT_VIEW = { navigator: { vendor: 'Apple Computer, Inc.' } };

describe('boot-fonts unit', () => {
  test('disableLateFaces deletes only errored plan rules, holds slots with failed buffer FontFaces, preserves descriptors, and is idempotent', () => {
    const keepBold = fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("bold.ttf")', 'font-weight': '700', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    const dropReg = fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("reg.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    const keepItalic = fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("italic.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'italic', 'font-display': 'optional' });
    const dropCondensed = fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("cond.ttf")', 'font-weight': '400 400', 'font-stretch': '75%', 'font-style': 'normal', 'font-display': 'optional' });
    const dropLatin = fakeRule({ 'font-family': '"ExactPlanStack9"', src: 'url("latin.ttf")', 'font-weight': '400 700', 'font-stretch': '75% 125%', 'font-style': 'normal', 'unicode-range': 'U+0000-00FF', 'font-display': 'optional' });
    const keepLatinExt = fakeRule({ 'font-family': '"ExactPlanStack9"', src: 'url("ext.ttf")', 'font-weight': '400 700', 'font-stretch': '75% 125%', 'font-style': 'normal', 'unicode-range': 'U+100-24F', 'font-display': 'optional' });
    const keepExternal = fakeRule({ 'font-family': '"ExternalFace"', src: 'url("ext-face.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    const keepNoSrc = fakeRule({ 'font-family': '"ExactPlanStack8"', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    const keepStyleRule = fakeRule({ 'font-family': '"ExactPlanStack8"' }, 1, { cssRules: [] });
    const rules = [keepStyleRule, keepBold, dropReg, keepItalic, dropCondensed, dropLatin, keepLatinExt, keepExternal, keepNoSrc];
    const faces = [
      { family: 'ExactPlanStack8', weight: '700', style: 'normal', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'loaded' },
      { family: '"ExactPlanStack8"', weight: 'normal', style: 'normal', stretch: 'normal', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'error' },
      { family: 'ExactPlanStack8', weight: '400', style: 'italic', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'loading' },
      { family: 'ExactPlanStack8', weight: '400', style: 'normal', stretch: 'condensed', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'error' },
      { family: 'ExactPlanStack9', weight: '400 700', style: 'normal', stretch: '75% 125%', unicodeRange: 'U+0-FF', display: 'optional', status: 'error' },
      { family: 'ExactPlanStack9', weight: '400 700', style: 'normal', stretch: '75% 125%', unicodeRange: 'U+100-24F', display: 'optional', status: 'loaded' },
      { family: 'ExternalFace', weight: '400', style: 'normal', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'error' },
    ];
    const { doc, deleted, stubs, fonts } = fakeDoc(faces, rules, { defaultView: WEBKIT_VIEW });
    expect(disableLateFaces(doc)).toBe(3);
    expect(deleted).toEqual([5, 4, 2]);
    expect(rules).toEqual([keepStyleRule, keepBold, keepItalic, keepLatinExt, keepExternal, keepNoSrc]);
    expect(stubs.map((s) => ({
      family: s.family,
      isEmptyBuffer: s.source instanceof ArrayBuffer && s.source.byteLength === 0,
      descriptors: s.descriptors,
      caught: s.caught,
      inFonts: fonts.has(s),
    }))).toEqual([
      {
        family: 'ExactPlanStack9', isEmptyBuffer: true, caught: true, inFonts: true,
        descriptors: { weight: '400 700', stretch: '75% 125%', style: 'normal', unicodeRange: 'U+0000-00FF', display: 'optional' },
      },
      {
        family: 'ExactPlanStack8', isEmptyBuffer: true, caught: true, inFonts: true,
        descriptors: { weight: '400 400', stretch: '75%', style: 'normal', display: 'optional' },
      },
      {
        family: 'ExactPlanStack8', isEmptyBuffer: true, caught: true, inFonts: true,
        descriptors: { weight: '400', stretch: '100%', style: 'normal', display: 'optional' },
      },
    ]);
    // Second call is a no-op because errored rules were removed from the face sheet.
    expect(disableLateFaces(doc)).toBe(0);
    expect(stubs.length).toBe(3);
  });

  test('disableLateFaces matches by stylesheet and rule order when known and falls back conservatively when unreadable', () => {
    const faceDesc = { family: 'ExactPlanStack8', weight: '400', style: 'normal', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional' };
    const planRule = (src, extra = {}) => fakeRule({ 'font-family': '"ExactPlanStack8"', src, 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional', ...extra });

    // 1. Earlier readable stylesheet with a loaded face sharing every descriptor + errored plan face:
    //    stylesheet/rule order aligns the plan rule with index 1 (error) and drops only the plan rule,
    //    even alongside CSSStyleRule (with nested cssRules), @container, non-matching @media print, @layer, and @import.
    {
      const imported = makeSheet([planRule('url("imported.ttf")')]).sheet;
      const earlier = makeSheet([
        fakeRule({}, 1, { cssRules: [] }),
        { type: 0, conditionText: '(min-width: 1px)', cssRules: [fakeRule({}, 1, { cssRules: [] })] },
        { type: 4, conditionText: 'print', cssRules: [planRule('url("print-only.ttf")')] },
        { type: 12, conditionText: '(display: nonexistent)', cssRules: [planRule('url("unsupported.ttf")')] },
        { type: 3, media: { mediaText: 'all' }, supportsText: '', styleSheet: imported },
        { type: 0, name: 'base', cssRules: [planRule('url("layer.ttf")')] },
      ]).sheet;
      const exactRules = [planRule('url("late.ttf")')];
      const faces = [
        { ...faceDesc, status: 'loaded' }, // imported
        { ...faceDesc, status: 'loaded' }, // layer
        { ...faceDesc, status: 'error' },  // plan rule
      ];
      const view = {
        ...WEBKIT_VIEW,
        matchMedia: (q) => ({ matches: q !== 'print' }),
        CSS: { supports: (q) => !q.includes('nonexistent') },
      };
      const env = fakeDoc(faces, exactRules, { preceding: [earlier], defaultView: view });
      expect(disableLateFaces(env.doc)).toBe(1);
      expect(exactRules).toEqual([]);
      expect(env.stubs.length).toBe(1);
      expect(imported.cssRules[0].style.getPropertyValue('src')).toBe('url("imported.ttf")');
    }

    // 2. Earlier loaded rule + plan loaded rule + script-added failed FontFace: preserves the loaded plan rule.
    {
      const earlier = makeSheet([planRule('url("earlier.ttf")')]).sheet;
      const exactRules = [planRule('url("good.ttf")')];
      const faces = [
        { ...faceDesc, status: 'loaded' }, // earlier
        { ...faceDesc, status: 'loaded' }, // plan rule
        { ...faceDesc, status: 'error' },  // script-added
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [earlier], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(exactRules[0].style.getPropertyValue('src')).toBe('url("good.ttf")');
      expect(env.stubs.length).toBe(0);
    }

    // 3. Unreadable cross-origin preceding stylesheet with failed face + loaded plan face:
    //    exact order is unknown, so the ambiguous key conservatively preserves the loaded plan rule.
    {
      const xorigin = makeSheet([], { throwOnRules: true }).sheet;
      const exactRules = [planRule('url("good.ttf")')];
      const faces = [
        { ...faceDesc, status: 'error' },  // unreadable cross-origin sheet
        { ...faceDesc, status: 'loaded' }, // plan rule
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [xorigin], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(exactRules[0].style.getPropertyValue('src')).toBe('url("good.ttf")');
      expect(env.stubs.length).toBe(0);
    }

    // 4. Unreadable cross-origin @import inside a readable preceding stylesheet + loaded plan face:
    //    falls back conservatively and preserves the loaded plan rule.
    {
      const xoriginImport = makeSheet([], { throwOnRules: true }).sheet;
      const wrapper = makeSheet([{ type: 3, media: { mediaText: '' }, supportsText: '', styleSheet: xoriginImport }]).sheet;
      const exactRules = [planRule('url("good.ttf")')];
      const faces = [
        { ...faceDesc, status: 'error' },
        { ...faceDesc, status: 'loaded' },
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [wrapper], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(exactRules[0].style.getPropertyValue('src')).toBe('url("good.ttf")');
    }

    // 5. Unreadable cross-origin preceding stylesheet when every face sharing the key is errored:
    //    no ambiguity, so the errored plan rule is still disabled.
    {
      const xorigin = makeSheet([], { throwOnRules: true }).sheet;
      const exactRules = [planRule('url("late.ttf")')];
      const faces = [
        { ...faceDesc, status: 'error' },
        { ...faceDesc, status: 'error' },
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [xorigin], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(1);
      expect(exactRules).toEqual([]);
      expect(env.stubs.length).toBe(1);
    }

    // 6. Cyclic @import in a preceding stylesheet does not loop infinitely and preserves alignment.
    {
      const cyclicRules = [planRule('url("earlier.ttf")')];
      const cyclic = makeSheet(cyclicRules).sheet;
      cyclicRules.push({ type: 3, media: { mediaText: '' }, supportsText: '', styleSheet: cyclic });
      const exactRules = [planRule('url("late.ttf")')];
      const faces = [
        { ...faceDesc, status: 'loaded' },
        { ...faceDesc, status: 'error' },
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [cyclic], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(1);
      expect(exactRules).toEqual([]);
    }

    // 7. Unknown conditional grouping rule containing a plan face falls back conservatively.
    {
      const earlier = makeSheet([
        { type: 0, conditionText: '(width > 0px)', cssRules: [planRule('url("unknown.ttf")')] },
      ]).sheet;
      const exactRules = [planRule('url("good.ttf")')];
      const faces = [
        { ...faceDesc, status: 'error' },
        { ...faceDesc, status: 'loaded' },
      ];
      const env = fakeDoc(faces, exactRules, { preceding: [earlier], defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(exactRules[0].style.getPropertyValue('src')).toBe('url("good.ttf")');
    }

    // 8. External loaded face with a different font-display or unicode-range does not collide with the plan key.
    {
      const exactRules = [planRule('url("late.ttf")')];
      const faces = [
        { ...faceDesc, display: 'swap', status: 'loaded' },
        { ...faceDesc, unicodeRange: 'U+0-7F', status: 'loaded' },
        { ...faceDesc, status: 'error' },
      ];
      const env = fakeDoc(faces, exactRules, { omitStyleSheets: true, defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(1);
      expect(exactRules).toEqual([]);
    }
  });

  test('disableLateFaces gates on WebKit, guards missing/throwing FontFace and deleteRule with rollback, and checks CSSFontFaceRule instanceof', () => {
    const errored = [{ family: 'ExactPlanStack8', weight: '400', style: 'normal', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional', status: 'error' }];
    const regRule = () => fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("reg.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    // Non-WebKit browsers (Chromium, Firefox) leave the face sheet untouched.
    for (const vendor of ['Google Inc.', '']) {
      const kept = regRule();
      const env = fakeDoc(errored, [kept], { defaultView: { navigator: { vendor } } });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(env.rules).toEqual([kept]);
      expect(env.stubs.length).toBe(0);
    }
    expect(disableLateFaces(null)).toBe(0);
    expect(disableLateFaces(fakeDoc(errored, [], { nullSheet: true, defaultView: WEBKIT_VIEW }).doc)).toBe(0);
    expect(disableLateFaces(fakeDoc(errored, [regRule()], { disabled: true, defaultView: WEBKIT_VIEW }).doc)).toBe(0);
    expect(disableLateFaces(fakeDoc(errored, [regRule()], {
      mediaText: 'print',
      defaultView: { navigator: { vendor: 'Apple Computer, Inc.' }, matchMedia: () => ({ matches: false }) },
    }).doc)).toBe(0);
    expect(disableLateFaces(fakeDoc(errored, [], { throwOnRules: true, defaultView: WEBKIT_VIEW }).doc)).toBe(0);
    expect(disableLateFaces({ fonts: new Set(errored), defaultView: WEBKIT_VIEW, querySelector: () => null })).toBe(0);
    // Missing FontFace constructor, throwing constructor, or throwing FontFaceSet.add keeps the rule intact.
    for (const opts of [{ omitFontFace: true }, { throwOnFontFace: true }, { throwOnAdd: true }]) {
      const kept = regRule();
      const env = fakeDoc(errored, [kept], { defaultView: WEBKIT_VIEW, ...opts });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(env.rules).toEqual([kept]);
    }
    // If deleteRule(i) throws, the added FontFace stub is rolled back from document.fonts.
    {
      const kept = regRule();
      const env = fakeDoc(errored, [kept], { deleteThrowsOnce: true, defaultView: WEBKIT_VIEW });
      expect(disableLateFaces(env.doc)).toBe(0);
      expect(env.rules).toEqual([kept]);
      expect(env.stubs.length).toBe(1);
      expect(env.fonts.has(env.stubs[0])).toBe(false);
    }
    // CSSFontFaceRule instanceof check (from defaultView) rejects impostor objects with type === 5.
    {
      class MockFontFaceRule {
        constructor(props) {
          this.type = 5;
          this.style = { getPropertyValue: (n) => props[n] ?? '' };
        }
      }
      const real = new MockFontFaceRule({ 'font-family': '"ExactPlanStack8"', src: 'url("reg.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
      const impostor = regRule();
      const env = fakeDoc(errored, [impostor, real], {
        defaultView: { navigator: { vendor: 'Apple Computer, Inc.' }, CSSFontFaceRule: MockFontFaceRule },
      });
      expect(disableLateFaces(env.doc)).toBe(1);
      expect(env.rules).toEqual([impostor]);
      expect(env.stubs.length).toBe(1);
    }
  });

  test('waitForFaces loads only pending plan faces, skips loaded/errored/external, clears timer on settle, and settles a hanging load at 100 ms', async () => {
    const clock = installFakeTimers();
    try {
      const calls = [];
      const face = (family, status, impl) => ({ family, status, load: () => { calls.push(family); return impl(); } });
      expect(waitForFaces(fakeDoc([
        face('ExactPlanStack0', 'loaded', () => Promise.resolve()),
        face('ExactPlanStack1', 'error', () => Promise.reject(new Error('late'))),
        face('OtherFont', 'unloaded', () => Promise.resolve()),
      ], []).doc)).toBeNull();
      expect(calls).toEqual([]);
      expect(clock.timers.size).toBe(0);
      await waitForFaces(fakeDoc([
        face('ExactPlanStack2', 'unloaded', () => Promise.resolve()),
        face('ExactPlanStack3', 'loading', () => Promise.reject(new Error('failed'))),
      ], []).doc);
      expect(calls).toEqual(['ExactPlanStack2', 'ExactPlanStack3']);
      expect(clock.timers.size).toBe(0);
      expect(clock.cleared.length).toBe(1);
      let settled = false;
      const pending = waitForFaces(fakeDoc([face('ExactPlanStack4', 'loading', () => new Promise(() => {}))], []).doc).then(() => { settled = true; });
      expect([...clock.timers.values()].map((t) => t.delay)).toEqual([100]);
      clock.advance(99);
      await flush();
      expect(settled).toBe(false);
      clock.advance(1);
      await flush();
      await pending;
      expect(settled).toBe(true);
    } finally {
      clock.restore();
    }
  });

  test('beforeSheetSwap swaps immediately on non-WebKit and defers WebKit swaps until face cleanup finishes', async () => {
    const regRule = () => fakeRule({ 'font-family': '"ExactPlanStack8"', src: 'url("reg.ttf")', 'font-weight': '400', 'font-stretch': '100%', 'font-style': 'normal', 'font-display': 'optional' });
    const face = (status) => ({ family: 'ExactPlanStack8', weight: '400', style: 'normal', stretch: '100%', unicodeRange: 'U+0-10FFFF', display: 'optional', status });

    // Non-WebKit (Chromium, Firefox): swap runs synchronously even while fonts promise is pending.
    for (const vendor of ['Google Inc.', '']) {
      let swapped = false;
      const env = fakeDoc([face('error')], [regRule()], { defaultView: { navigator: { vendor } } });
      const pending = new Promise(() => {});
      beforeSheetSwap(pending, undefined, env.doc);
      beforeSheetSwap(pending, () => { swapped = true; }, env.doc);
      expect(swapped).toBe(true);
      expect(env.rules.length).toBe(1);
      expect(env.stubs.length).toBe(0);
    }

    // WebKit with pending fonts: boot cleans already-errored faces, defers swap until fonts settles,
    // and disables faces that errored during the wait before running swap.
    {
      const f = face('loading');
      const env = fakeDoc([f], [regRule()], { defaultView: WEBKIT_VIEW });
      let resolveFonts, rulesAtSwap = null, stubsAtSwap = null;
      const fonts = new Promise((r) => { resolveFonts = r; });
      beforeSheetSwap(fonts, undefined, env.doc);
      expect(env.rules.length).toBe(1);
      beforeSheetSwap(fonts, () => { rulesAtSwap = env.rules.length; stubsAtSwap = env.stubs.length; }, env.doc);
      await flush();
      expect(rulesAtSwap).toBeNull();
      f.status = 'error';
      resolveFonts();
      await flush();
      expect(rulesAtSwap).toBe(0);
      expect(stubsAtSwap).toBe(1);
    }

    // WebKit with rejected fonts promise still runs cleanup and swap without unhandled rejection.
    {
      const env = fakeDoc([face('error')], [regRule()], { defaultView: WEBKIT_VIEW });
      let swapped = false;
      const fonts = Promise.reject(new Error('timeout'));
      await beforeSheetSwap(fonts, () => { swapped = true; }, env.doc);
      expect(swapped).toBe(true);
      expect(env.rules.length).toBe(0);
      expect(env.stubs.length).toBe(1);
    }
  });
});

// GitHub #3657: build a render=build page with two declared faces and strict `font-src 'self'` CSP, and verify:
// 1. late faces keep fallback widths without shifting across the sheet swap;
// 2. in-time faces stay in their declared fonts across the sheet swap;
// 3. mixed late regular + 404 bold keeps the late regular on fallback (no Chromium #3490 regression);
// 4. mixed 404 regular + loaded bold under strict `font-src 'self'` CSP keeps regular on fallback without
//    matching bold and emits zero securitypolicyviolation events;
// 5. earlier loaded stylesheet sharing every descriptor with an errored/late plan face drops the plan's
//    late rule and keeps the heading at the earlier face's painted width;
// 6. Chromium-only checks:
//    a. pending font does NOT delay style.css fetch or swap on Chromium (parallel fetch at boot);
//    b. simulated WebKit (CSS arrives before fonts settles) under strict `font-src 'self'` CSP: style.css
//       fetches at boot while the sheet swap waits for fonts + face cleanup, deleting weight 400 and holding
//       its slot with a failed buffer-backed FontFace so regular stays on fallback instead of matching bold,
//       with zero securitypolicyviolation events, pageerrors, unhandledrejections, or extra font fetches;
//    c. simulated WebKit (CSS arrives after fonts settles) under strict `font-src 'self'` CSP: weight 400
//       is cleaned up as soon as fonts settles, before style.css finishes loading;
//    d. simulated WebKit with an unreadable cross-origin stylesheet declaring a failed face with the
//       same descriptors as the loaded plan face: preserves the loaded plan rule and heading width;
//    e. simulated WebKit with a script-added failed FontFace sharing descriptors with a loaded plan
//       face: preserves the loaded plan rule and heading width;
//    f. failed style.css load and detached link on load (null l.sheet) keep style[data-exact-page].
const TWO_FACES = [
  'font "Face"',
  '  400 = "assets/Face-Regular.ttf"',
  '  700 = "assets/Face-Bold.ttf"',
  '',
  'routes nav',
  '  home "/" render=build activate=idle',
  '',
  'component App',
  '  view',
  '    column font-family="Face"',
  '      text "Find a name" role="heading" aria-level=1 font-size=40 font-weight=400',
  '      text "Bold sibling" testId="bold" font-size=40 font-weight=700',
  '',
].join('\n');

const STRICT_CSP = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; font-src 'self'";

test('render=build disables errored plan face rules on WebKit without violating strict CSP or shifting weights', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(root, 'target/boot-fonts-test-'));
  const dist = resolve(dir, 'dist');
  let server, xoriginServer;
  try {
    mkdirSync(resolve(dir, 'assets'), { recursive: true });
    cpSync(resolve(root, 'apps/reflow/assets/ExposureSansOriginal03-Regular.ttf'), resolve(dir, 'assets/Face-Regular.ttf'));
    cpSync(resolve(root, 'host/apple/tests/fonts/InterVariable.ttf'), resolve(dir, 'assets/Face-Bold.ttf'));
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Faces', id: 'com.example.faces', start_url: '/',
      app: { id: 'com.example.faces', name: 'Faces' },
      host: { web: { csp: { 'font-src': "'self'" } } },
    }));
    writeFileSync(resolve(dir, 'app.contract'), TWO_FACES);
    const build = spawnSync(process.execPath, ['host/web-js/build.mjs', dir, '--out', dist, '--render', 'js'], { cwd: root, encoding: 'utf8' });
    expect({ status: build.status, error: build.status ? build.stdout + build.stderr : '' }).toEqual({ status: 0, error: '' });
    expect(JSON.parse(readFileSync(resolve(dist, '.gen/csp.json'), 'utf8'))).toEqual({ csp: { 'font-src': "'self'" } });

    let xoriginFamily = '';
    xoriginServer = Bun.serve({
      port: 0, hostname: '127.0.0.1',
      fetch(req) {
        const p = new URL(req.url).pathname;
        if (p === '/xorigin.css') {
          const css = `@font-face{font-family:"${xoriginFamily}";src:url("/missing.ttf");font-weight:400;font-stretch:100%;font-style:normal;font-display:optional}`;
          return new Response(css, { headers: { 'content-type': 'text/css', 'cache-control': 'no-store' } });
        }
        return new Response('', { status: 404 });
      },
    });

    let fontHold = null, holdRegularOnly = false, jsHold = null, cssHold = null;
    let failRegular = false, failBold = false, failCss = false, hideBody = false;
    let crossOriginFace = false, earlierFace = false, strictCsp = false;
    let onFontServed = null, onCssRequested = null;
    server = Bun.serve({
      port: 0, hostname: '127.0.0.1',
      async fetch(req) {
        let p = new URL(req.url).pathname;
        if (p === '/earlier.ttf') {
          return new Response(Bun.file(resolve(dir, 'assets/Face-Bold.ttf')), {
            headers: { 'content-type': 'font/ttf', 'cache-control': 'public, max-age=31536000, immutable' },
          });
        }
        if (p.endsWith('/')) p += 'index.html';
        const file = Bun.file(resolve(dist, '.' + p));
        if (!(await file.exists())) return new Response('', { status: 404 });
        if (p === '/index.html') {
          let html = await file.text();
          const fam = html.match(/font-family:"(ExactPlanStack\d+)"/)?.[1] ?? '';
          if (crossOriginFace) {
            xoriginFamily = fam;
            const link = `<link id="xorigin-face" rel="stylesheet" href="${xoriginServer.url.origin}/xorigin.css">`;
            html = html.replace('<style data-exact-faces>', `${link}<style data-exact-faces>`);
          }
          if (earlierFace) {
            const style = `<style id="earlier-face">body{color:inherit}@container (min-width:1px){body{color:inherit}}@media print{@font-face{font-family:"${fam}";src:url("/print-only.ttf");font-weight:400;font-stretch:100%;font-style:normal;font-display:optional}}@font-face{font-family:"${fam}";src:url("/earlier.ttf");font-weight:400;font-stretch:100%;font-style:normal;font-display:optional}</style>`;
            html = html.replace('<style data-exact-faces>', `${style}<style data-exact-faces>`);
          }
          if (hideBody) html = html.replace('<div id="exact-root"', '<style id="test-hide">body{display:none}</style><div id="exact-root"');
          const headers = { 'content-type': 'text/html', 'cache-control': 'no-store' };
          if (strictCsp) headers['content-security-policy'] = STRICT_CSP;
          return new Response(html, { headers });
        }
        if (extname(p) === '.ttf') {
          if (failRegular && p.includes('Face-Regular')) return new Response('', { status: 404 });
          if (failBold && p.includes('Face-Bold')) return new Response('', { status: 404 });
          if (fontHold && (!holdRegularOnly || p.includes('Face-Regular'))) await fontHold;
          onFontServed?.(p);
        }
        if (/^\/app-[^/]+\.js$/.test(p) && jsHold) await jsHold;
        if (extname(p) === '.css') {
          onCssRequested?.();
          if (cssHold) await cssHold;
          if (failCss) return new Response('', { status: 404 });
        }
        return new Response(file, { headers: { 'content-type': TYPES[extname(p)] ?? 'application/octet-stream', 'cache-control': 'public, max-age=31536000, immutable' } });
      },
    });

    for (const engine of await drivable(['chromium', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      try {
        const frames = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
        const watchCsp = (page) => page.addInitScript(() => {
          globalThis.__csp = [];
          globalThis.__unhandled = [];
          document.addEventListener('securitypolicyviolation', (e) => {
            globalThis.__csp.push({ dir: e.violatedDirective, eff: e.effectiveDirective, uri: e.blockedURI });
          });
          window.addEventListener('unhandledrejection', (e) => globalThis.__unhandled.push(String(e.reason)));
        });
        const widths = (page) => page.evaluate(() => {
          const measure = (sel) => {
            const range = document.createRange();
            range.selectNodeContents(document.querySelector(sel));
            return range.getBoundingClientRect().width;
          };
          return { h1: measure('h1'), bold: measure('[data-testid="bold"]') };
        });
        const probeWidth = (page, filePart, selector, weight) => page.evaluate(async ({ filePart, selector, weight }) => {
          const el = document.querySelector(selector), style = getComputedStyle(el);
          const ctx = document.createElement('canvas').getContext('2d');
          const link = [...document.querySelectorAll('link[rel="preload"][as="font"]')].find((l) => l.href.includes(filePart));
          const family = `probe-${filePart}-${weight}`;
          document.fonts.add(await new FontFace(family, `url(${link.href})`, { weight }).load());
          ctx.font = `${weight} ${style.fontSize} ${family}`;
          return ctx.measureText(el.textContent).width;
        }, { filePart, selector, weight });
        const faceRules = (page) => page.evaluate(() => [...(document.querySelector('style[data-exact-faces]')?.sheet?.cssRules ?? [])]
          .map((r) => {
            const w = r.style.getPropertyValue('font-weight').trim();
            const src = r.style.getPropertyValue('src').trim();
            return {
              weight: w === 'normal' ? '400' : w === 'bold' ? '700' : w,
              hasAsset: src.includes('.ttf'),
            };
          }));
        const planFontStatuses = (page) => page.evaluate(() => [...document.fonts]
          .filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family))
          .map((f) => ({ weight: f.weight === 'normal' ? '400' : f.weight === 'bold' ? '700' : f.weight, status: f.status })));
        const resetServer = () => {
          fontHold = null; holdRegularOnly = false; jsHold = null; cssHold = null;
          failRegular = false; failBold = false; failCss = false; hideBody = false;
          crossOriginFace = false; earlierFace = false; strictCsp = false;
          onFontServed = null; onCssRequested = null;
        };

        // 1. Late faces: hold both font files past fallback paint, release them before app-*.js, then verify no shift.
        {
          resetServer();
          let releaseFont, releaseJs, servedCount = 0, allServed;
          fontHold = new Promise((r) => { releaseFont = r; });
          jsHold = new Promise((r) => { releaseJs = r; });
          const fontsDone = new Promise((r) => { allServed = r; });
          onFontServed = () => { if (++servedCount >= 2) allServed(); };
          const page = await browser.newPage();
          const loading = page.goto(server.url.href);
          await page.waitForSelector('h1');
          if (engine === 'webkit') {
            await page.waitForFunction(() => {
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              return plan.length >= 2 && plan.every((f) => f.status === 'error');
            }, null, { polling: 50 });
          } else {
            await frames(page);
          }
          releaseFont();
          await fontsDone;
          await frames(page);
          const before = await widths(page);
          releaseJs();
          await loading;
          await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
          await frames(page);
          const after = await widths(page);
          const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
          const boldProbe = await probeWidth(page, 'Face-Bold', '[data-testid="bold"]', '700');
          expect({
            engine,
            h1Shifted: Math.abs(after.h1 - before.h1) > 0.5,
            boldShifted: Math.abs(after.bold - before.bold) > 0.5,
            h1InFont: Math.abs(after.h1 - regProbe) <= 2,
            boldInFont: Math.abs(after.bold - boldProbe) <= 2,
          }).toEqual({ engine, h1Shifted: false, boldShifted: false, h1InFont: false, boldInFont: false });
          expect(await faceRules(page)).toEqual(
            engine === 'webkit'
              ? []
              : [{ weight: '400', hasAsset: true }, { weight: '700', hasAsset: true }],
          );
          await page.close();
        }

        // 2. In-time faces: load both plan faces before reveal, verify declared fonts and rules survive swap.
        {
          resetServer();
          let releaseJs;
          hideBody = true;
          jsHold = new Promise((r) => { releaseJs = r; });
          const page = await browser.newPage();
          const loading = page.goto(server.url.href);
          await page.waitForSelector('h1', { state: 'attached' });
          const loaded = await page.evaluate(async () => {
            const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
            await Promise.all(plan.map((f) => f.load()));
            document.getElementById('test-hide').remove();
            const norm = (w) => (w === 'normal' ? '400' : w === 'bold' ? '700' : w);
            return Object.fromEntries(plan.map((f) => [norm(f.weight), f.status]));
          });
          expect(loaded).toEqual({ 400: 'loaded', 700: 'loaded' });
          await frames(page);
          const before = await widths(page);
          const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
          const boldProbe = await probeWidth(page, 'Face-Bold', '[data-testid="bold"]', '700');
          expect(Math.abs(before.h1 - regProbe)).toBeLessThanOrEqual(2);
          expect(Math.abs(before.bold - boldProbe)).toBeLessThanOrEqual(2);
          releaseJs();
          await loading;
          await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
          await frames(page);
          const after = await widths(page);
          expect({
            engine,
            h1Shifted: Math.abs(after.h1 - before.h1) > 0.5,
            boldShifted: Math.abs(after.bold - before.bold) > 0.5,
          }).toEqual({ engine, h1Shifted: false, boldShifted: false });
          expect(await faceRules(page)).toEqual([
            { weight: '400', hasAsset: true },
            { weight: '700', hasAsset: true },
          ]);
          await page.close();
        }

        // 3. Mixed late regular + 404 bold: Chromium leaves `<style data-exact-faces>` untouched so the 404 face
        //    never triggers a FontFaceCache rebuild that activates the late regular face (#3490).
        {
          resetServer();
          let releaseFont, releaseJs, regDone;
          failBold = true;
          fontHold = new Promise((r) => { releaseFont = r; });
          jsHold = new Promise((r) => { releaseJs = r; });
          const regServed = new Promise((r) => { regDone = r; });
          onFontServed = (p) => { if (p.includes('Face-Regular')) regDone(); };
          const page = await browser.newPage();
          const loading = page.goto(server.url.href);
          await page.waitForSelector('h1');
          if (engine === 'webkit') {
            await page.waitForFunction(() => {
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              return plan.length >= 2 && plan.every((f) => f.status === 'error');
            }, null, { polling: 50 });
          } else {
            await frames(page);
          }
          releaseFont();
          await regServed;
          await frames(page);
          const before = await widths(page);
          releaseJs();
          await loading;
          await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
          await frames(page);
          const after = await widths(page);
          const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
          expect({
            engine,
            h1Shifted: Math.abs(after.h1 - before.h1) > 0.5,
            boldShifted: Math.abs(after.bold - before.bold) > 0.5,
            h1InFont: Math.abs(after.h1 - regProbe) <= 2,
          }).toEqual({ engine, h1Shifted: false, boldShifted: false, h1InFont: false });
          expect(await faceRules(page)).toEqual(
            engine === 'webkit'
              ? []
              : [{ weight: '400', hasAsset: true }, { weight: '700', hasAsset: true }],
          );
          await page.close();
        }

        // 4. Mixed 404 regular + loaded bold under strict `font-src 'self'` CSP: regular stays on fallback
        //    without matching the loaded bold sibling, with zero CSP violations.
        {
          resetServer();
          let releaseJs;
          failRegular = true;
          hideBody = true;
          strictCsp = true;
          jsHold = new Promise((r) => { releaseJs = r; });
          const page = await browser.newPage();
          const pageErrors = [];
          page.on('pageerror', (e) => pageErrors.push(String(e)));
          await watchCsp(page);
          const loading = page.goto(server.url.href);
          await page.waitForSelector('h1', { state: 'attached' });
          const loaded = await page.evaluate(async () => {
            const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
            await Promise.all(plan.map((f) => f.load().catch(() => {})));
            document.getElementById('test-hide').remove();
            const norm = (w) => (w === 'normal' ? '400' : w === 'bold' ? '700' : w);
            return Object.fromEntries(plan.map((f) => [norm(f.weight), f.status]));
          });
          expect(loaded).toEqual({ 400: 'error', 700: 'loaded' });
          await frames(page);
          const before = await widths(page);
          const boldProbe = await probeWidth(page, 'Face-Bold', '[data-testid="bold"]', '700');
          const h1InBoldProbe = await probeWidth(page, 'Face-Bold', 'h1', '700');
          expect(Math.abs(before.bold - boldProbe)).toBeLessThanOrEqual(2);
          expect(Math.abs(before.h1 - h1InBoldProbe)).toBeGreaterThan(2);
          releaseJs();
          await loading;
          await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
          await frames(page);
          const after = await widths(page);
          expect({
            engine,
            h1Shifted: Math.abs(after.h1 - before.h1) > 0.5,
            boldShifted: Math.abs(after.bold - before.bold) > 0.5,
            h1MatchedBold: Math.abs(after.h1 - h1InBoldProbe) <= 2,
            boldInFont: Math.abs(after.bold - boldProbe) <= 2,
          }).toEqual({ engine, h1Shifted: false, boldShifted: false, h1MatchedBold: false, boldInFont: true });
          expect(await faceRules(page)).toEqual(
            engine === 'webkit'
              ? [{ weight: '700', hasAsset: true }]
              : [{ weight: '400', hasAsset: true }, { weight: '700', hasAsset: true }],
          );
          if (engine === 'webkit') {
            expect(await planFontStatuses(page)).toEqual([
              { weight: '700', status: 'loaded' },
              { weight: '400', status: 'error' },
            ]);
          }
          expect(await page.evaluate(() => ({ csp: globalThis.__csp, unhandled: globalThis.__unhandled }))).toEqual({ csp: [], unhandled: [] });
          expect(pageErrors).toEqual([]);
          await page.close();
        }

        // 5. Earlier loaded stylesheet sharing every descriptor with an errored/late plan face:
        //    stylesheet/rule order identifies the plan's errored rule and removes its late URL while
        //    keeping the earlier face intact and the heading at its painted width.
        {
          resetServer();
          let releaseFont, releaseJs, regDone;
          earlierFace = true;
          strictCsp = true;
          if (engine === 'webkit') {
            holdRegularOnly = true;
            fontHold = new Promise((r) => { releaseFont = r; });
            const regServed = new Promise((r) => { regDone = r; });
            onFontServed = (p) => { if (p.includes('Face-Regular')) regDone(); };
            jsHold = new Promise((r) => { releaseJs = r; });
            const page = await browser.newPage();
            const pageErrors = [];
            page.on('pageerror', (e) => pageErrors.push(String(e)));
            await watchCsp(page);
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1');
            await page.waitForFunction(() => {
              const regs = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family) && (f.weight === '400' || f.weight === 'normal'));
              return regs.length >= 2 && regs[0].status === 'loaded' && regs[1].status === 'error';
            }, null, { polling: 50 });
            releaseFont();
            await regServed;
            await frames(page);
            const before = await widths(page);
            const earlierProbe = await probeWidth(page, 'Face-Bold', 'h1', '400');
            const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
            expect(Math.abs(earlierProbe - regProbe)).toBeGreaterThan(2);
            expect(Math.abs(before.h1 - earlierProbe)).toBeLessThanOrEqual(2);
            releaseJs();
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            await frames(page);
            const after = await widths(page);
            expect(Math.abs(after.h1 - before.h1)).toBeLessThanOrEqual(0.5);
            expect(Math.abs(after.h1 - earlierProbe)).toBeLessThanOrEqual(2);
            expect(await faceRules(page)).toEqual([{ weight: '700', hasAsset: true }]);
            expect(await page.evaluate(() => ({
              earlierSrc: [...document.getElementById('earlier-face').sheet.cssRules].find((r) => r.type === 5)?.style.getPropertyValue('src') ?? '',
              csp: globalThis.__csp,
              unhandled: globalThis.__unhandled,
            }))).toEqual({ earlierSrc: 'url("/earlier.ttf")', csp: [], unhandled: [] });
            expect(pageErrors).toEqual([]);
            await page.close();
          } else {
            failRegular = true;
            hideBody = true;
            jsHold = new Promise((r) => { releaseJs = r; });
            const page = await browser.newPage();
            const pageErrors = [];
            page.on('pageerror', (e) => pageErrors.push(String(e)));
            await watchCsp(page);
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1', { state: 'attached' });
            const statuses = await page.evaluate(async () => {
              Object.defineProperty(navigator, 'vendor', { value: 'Apple Computer, Inc.', configurable: true });
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              await Promise.all(plan.map((f) => f.load().catch(() => {})));
              document.getElementById('test-hide').remove();
              return plan.map((f) => ({ w: f.weight === 'normal' ? '400' : f.weight, st: f.status }));
            });
            expect(statuses).toEqual([
              { w: '400', st: 'loaded' },
              { w: '400', st: 'error' },
              { w: '700', st: 'loaded' },
            ]);
            failRegular = false;
            await frames(page);
            const before = await widths(page);
            const earlierProbe = await probeWidth(page, 'Face-Bold', 'h1', '400');
            const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
            expect(Math.abs(earlierProbe - regProbe)).toBeGreaterThan(2);
            expect(Math.abs(before.h1 - earlierProbe)).toBeLessThanOrEqual(2);
            releaseJs();
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            await frames(page);
            const after = await widths(page);
            expect(Math.abs(after.h1 - before.h1)).toBeLessThanOrEqual(0.5);
            expect(Math.abs(after.h1 - earlierProbe)).toBeLessThanOrEqual(2);
            expect(await faceRules(page)).toEqual([{ weight: '700', hasAsset: true }]);
            expect(await planFontStatuses(page)).toEqual([
              { weight: '400', status: 'loaded' },
              { weight: '700', status: 'loaded' },
              { weight: '400', status: 'error' },
            ]);
            expect(await page.evaluate(() => ({
              earlierSrc: [...document.getElementById('earlier-face').sheet.cssRules].find((r) => r.type === 5)?.style.getPropertyValue('src') ?? '',
              csp: globalThis.__csp,
              unhandled: globalThis.__unhandled,
            }))).toEqual({ earlierSrc: 'url("/earlier.ttf")', csp: [], unhandled: [] });
            expect(pageErrors).toEqual([]);
            await page.close();
          }
        }

        if (engine === 'chromium') {
          // 6a. Non-WebKit parallel fetch: a pending font must not delay the style.css request or swap.
          {
            resetServer();
            let releaseJs, cssSeen;
            jsHold = new Promise((r) => { releaseJs = r; });
            const cssRequested = new Promise((r) => { cssSeen = r; });
            onCssRequested = () => cssSeen();
            const page = await browser.newPage();
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1');
            await page.evaluate(() => {
              const origSet = window.setTimeout;
              window.setTimeout = (fn, delay, ...rest) => {
                if (delay === 100) { globalThis.__heldTimer = fn; return 999999; }
                return origSet(fn, delay, ...rest);
              };
              const regular = [...document.fonts].find((f) => /^"?ExactPlanStack\d+"?$/.test(f.family) && f.weight === '400');
              Object.defineProperty(regular, 'status', { get: () => 'loading', configurable: true });
              globalThis.__fontSettled = false;
              regular.load = () => {
                globalThis.__inBootTurn = true;
                queueMicrotask(() => { globalThis.__inBootTurn = false; });
                return new Promise((r) => { globalThis.__resolveFont = () => { globalThis.__fontSettled = true; r(); }; });
              };
              const pageSheet = document.querySelector('style[data-exact-page]');
              const origBefore = pageSheet.before.bind(pageSheet);
              const origRemove = pageSheet.remove.bind(pageSheet);
              pageSheet.before = (...args) => {
                globalThis.__linkInsertedSync = globalThis.__inBootTurn === true;
                return origBefore(...args);
              };
              pageSheet.remove = () => {
                globalThis.__swappedBeforeFont = !globalThis.__fontSettled;
                return origRemove();
              };
            });
            releaseJs();
            await cssRequested;
            await page.waitForFunction(() => !document.querySelector('style[data-exact-page]'));
            expect(await page.evaluate(() => ({
              linkInsertedSync: globalThis.__linkInsertedSync,
              swappedBeforeFont: globalThis.__swappedBeforeFont,
              fontStillPending: !globalThis.__fontSettled,
            }))).toEqual({ linkInsertedSync: true, swappedBeforeFont: true, fontStillPending: true });
            await page.evaluate(() => globalThis.__resolveFont());
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true);
            await page.close();
          }

          // 6b. Simulated WebKit (CSS arrives BEFORE fonts settles) under strict `font-src 'self'` CSP:
          //     style.css starts fetching at boot while the sheet swap waits for fonts + face cleanup,
          //     deleting weight 400 and holding its slot with a failed buffer-backed FontFace before
          //     activating style.css so regular stays on fallback instead of matching bold, with zero
          //     CSP violations, pageerrors, unhandledrejections, or extra font fetches.
          {
            resetServer();
            let releaseJs, cssSeen;
            failRegular = true;
            hideBody = true;
            strictCsp = true;
            jsHold = new Promise((r) => { releaseJs = r; });
            const cssRequested = new Promise((r) => { cssSeen = r; });
            onCssRequested = () => cssSeen();
            const page = await browser.newPage();
            const pageErrors = [], fontReqsAfterSwap = [];
            let trackReqs = false;
            page.on('pageerror', (e) => pageErrors.push(String(e)));
            page.on('request', (req) => { if (trackReqs && extname(new URL(req.url()).pathname) === '.ttf') fontReqsAfterSwap.push(req.url()); });
            await watchCsp(page);
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1', { state: 'attached' });
            await page.evaluate(async () => {
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              await Promise.all(plan.map((f) => f.load().catch(() => {})));
              document.getElementById('test-hide').remove();
            });
            await frames(page);
            const before = await widths(page);
            const boldProbe = await probeWidth(page, 'Face-Bold', '[data-testid="bold"]', '700');
            const h1InBoldProbe = await probeWidth(page, 'Face-Bold', 'h1', '700');
            expect(Math.abs(before.bold - boldProbe)).toBeLessThanOrEqual(2);
            expect(Math.abs(before.h1 - h1InBoldProbe)).toBeGreaterThan(2);
            trackReqs = true;
            await page.evaluate(() => {
              const origSet = window.setTimeout;
              window.setTimeout = (fn, delay, ...rest) => {
                if (delay === 100) { globalThis.__heldTimer = fn; return 999999; }
                return origSet(fn, delay, ...rest);
              };
              Object.defineProperty(navigator, 'vendor', { value: 'Apple Computer, Inc.', configurable: true });
              const regular = [...document.fonts].find((f) => /^"?ExactPlanStack\d+"?$/.test(f.family) && f.weight === '400');
              let status = 'loading';
              Object.defineProperty(regular, 'status', { get: () => status, configurable: true });
              globalThis.__events = [];
              const snapshot = () => [...document.querySelector('style[data-exact-faces]').sheet.cssRules].map((r) => ({
                weight: r.style.getPropertyValue('font-weight').trim(),
                hasAsset: r.style.getPropertyValue('src').includes('.ttf'),
              }));
              regular.load = () => {
                globalThis.__inBootTurn = true;
                queueMicrotask(() => { globalThis.__inBootTurn = false; });
                return new Promise((_, reject) => {
                  globalThis.__failFont = () => {
                    status = 'error';
                    globalThis.__events.push('face-errored');
                    reject(new Error('optional timeout'));
                  };
                });
              };
              const pageSheet = document.querySelector('style[data-exact-page]');
              const origBefore = pageSheet.before.bind(pageSheet);
              const origRemove = pageSheet.remove.bind(pageSheet);
              pageSheet.before = (...args) => {
                globalThis.__linkInsertedSync = globalThis.__inBootTurn === true;
                globalThis.__events.push('link-inserted');
                const link = args[0];
                if (link instanceof HTMLLinkElement) {
                  link.addEventListener('load', () => {
                    globalThis.__events.push('css-loaded');
                    globalThis.__atCssLoad = {
                      hasPageSheet: !!document.querySelector('style[data-exact-page]'),
                      media: link.sheet?.media?.mediaText ?? null,
                    };
                  });
                }
                return origBefore(...args);
              };
              pageSheet.remove = () => {
                globalThis.__events.push('sheet-swapped');
                globalThis.__rulesAtSwap = snapshot();
                return origRemove();
              };
            });
            releaseJs();
            await cssRequested;
            await page.waitForFunction(() => globalThis.__events.includes('css-loaded'));
            expect(await page.evaluate(() => ({
              linkInsertedSync: globalThis.__linkInsertedSync,
              events: globalThis.__events,
              atCssLoad: globalThis.__atCssLoad,
            }))).toEqual({
              linkInsertedSync: true,
              events: ['link-inserted', 'css-loaded'],
              atCssLoad: { hasPageSheet: true, media: 'not all' },
            });
            await page.evaluate(() => globalThis.__failFont());
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            await frames(page);
            const after = await widths(page);
            const observed = await page.evaluate(() => ({
              events: globalThis.__events,
              atSwap: globalThis.__rulesAtSwap,
              csp: globalThis.__csp,
              unhandled: globalThis.__unhandled,
            }));
            expect(observed.events).toEqual(['link-inserted', 'css-loaded', 'face-errored', 'sheet-swapped']);
            expect(observed.atSwap).toEqual([{ weight: '700', hasAsset: true }]);
            expect(await faceRules(page)).toEqual([{ weight: '700', hasAsset: true }]);
            expect(await planFontStatuses(page)).toEqual([
              { weight: '700', status: 'loaded' },
              { weight: '400', status: 'error' },
            ]);
            expect(observed.csp).toEqual([]);
            expect(observed.unhandled).toEqual([]);
            expect(pageErrors).toEqual([]);
            expect(fontReqsAfterSwap).toEqual([]);
            expect(Math.abs(after.h1 - before.h1)).toBeLessThanOrEqual(0.5);
            expect(Math.abs(after.h1 - h1InBoldProbe)).toBeGreaterThan(2);
            expect(Math.abs(after.bold - before.bold)).toBeLessThanOrEqual(0.5);
            expect(Math.abs(after.bold - boldProbe)).toBeLessThanOrEqual(2);
            await page.close();
          }

          // 6c. Simulated WebKit (CSS arrives AFTER fonts settles) under strict `font-src 'self'` CSP:
          //     style.css starts fetching at boot and weight 400 is removed as soon as fonts settles,
          //     before style.css finishes loading, with zero CSP violations.
          {
            resetServer();
            let releaseJs, releaseCss, cssSeen;
            failRegular = true;
            hideBody = true;
            strictCsp = true;
            jsHold = new Promise((r) => { releaseJs = r; });
            cssHold = new Promise((r) => { releaseCss = r; });
            const cssRequested = new Promise((r) => { cssSeen = r; });
            onCssRequested = () => cssSeen();
            const page = await browser.newPage();
            await watchCsp(page);
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1', { state: 'attached' });
            await page.evaluate(async () => {
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              await Promise.all(plan.map((f) => f.load().catch(() => {})));
              document.getElementById('test-hide').remove();
              const origSet = window.setTimeout;
              window.setTimeout = (fn, delay, ...rest) => {
                if (delay === 100) { globalThis.__heldTimer = fn; return 999999; }
                return origSet(fn, delay, ...rest);
              };
              Object.defineProperty(navigator, 'vendor', { value: 'Apple Computer, Inc.', configurable: true });
              const regular = plan.find((f) => f.weight === '400');
              let status = 'loading';
              Object.defineProperty(regular, 'status', { get: () => status, configurable: true });
              regular.load = () => new Promise((_, reject) => {
                globalThis.__failFont = () => { status = 'error'; reject(new Error('optional timeout')); };
              });
            });
            releaseJs();
            await cssRequested;
            await page.evaluate(() => globalThis.__failFont());
            await page.waitForFunction(() => [...document.querySelector('style[data-exact-faces]').sheet.cssRules]
              .every((r) => r.style.getPropertyValue('font-weight').trim() !== '400'));
            expect(await page.evaluate(() => !!document.querySelector('style[data-exact-page]'))).toBe(true);
            releaseCss();
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            expect(await faceRules(page)).toEqual([{ weight: '700', hasAsset: true }]);
            expect(await page.evaluate(() => ({ csp: globalThis.__csp, unhandled: globalThis.__unhandled }))).toEqual({ csp: [], unhandled: [] });
            await page.close();
          }

          // 6d. Simulated WebKit with an unreadable cross-origin stylesheet declaring a failed face with the
          //     same descriptors as the loaded plan face: preserves the loaded plan rule and heading width.
          {
            resetServer();
            let releaseJs;
            crossOriginFace = true;
            hideBody = true;
            jsHold = new Promise((r) => { releaseJs = r; });
            const page = await browser.newPage();
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1', { state: 'attached' });
            const setup = await page.evaluate(async () => {
              Object.defineProperty(navigator, 'vendor', { value: 'Apple Computer, Inc.', configurable: true });
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              await Promise.all(plan.map((f) => f.load().catch(() => {})));
              document.getElementById('test-hide').remove();
              let unreadable = false;
              try { void document.getElementById('xorigin-face').sheet.cssRules; } catch { unreadable = true; }
              const regStatuses = plan.filter((f) => f.weight === '400' || f.weight === 'normal').map((f) => f.status);
              return { unreadable, regStatuses };
            });
            expect(setup).toEqual({ unreadable: true, regStatuses: ['error', 'loaded'] });
            await frames(page);
            const before = await widths(page);
            const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
            expect(Math.abs(before.h1 - regProbe)).toBeLessThanOrEqual(2);
            releaseJs();
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            await frames(page);
            const after = await widths(page);
            expect(Math.abs(after.h1 - before.h1)).toBeLessThanOrEqual(0.5);
            expect(Math.abs(after.h1 - regProbe)).toBeLessThanOrEqual(2);
            expect(await faceRules(page)).toEqual([
              { weight: '400', hasAsset: true },
              { weight: '700', hasAsset: true },
            ]);
            await page.close();
          }

          // 6e. Simulated WebKit with a script-added failed FontFace sharing descriptors with a loaded plan face:
          //     the loaded CSS rule stays intact and the heading keeps its declared font width.
          {
            resetServer();
            let releaseJs;
            hideBody = true;
            jsHold = new Promise((r) => { releaseJs = r; });
            const page = await browser.newPage();
            const loading = page.goto(server.url.href);
            await page.waitForSelector('h1', { state: 'attached' });
            await page.evaluate(async () => {
              Object.defineProperty(navigator, 'vendor', { value: 'Apple Computer, Inc.', configurable: true });
              const plan = [...document.fonts].filter((f) => /^"?ExactPlanStack\d+"?$/.test(f.family));
              await Promise.all(plan.map((f) => f.load()));
              const fam = plan[0].family.replace(/^["']|["']$/g, '');
              const dupe = new FontFace(fam, new ArrayBuffer(0), { weight: '400', style: 'normal', stretch: '100%', display: 'optional' });
              dupe.loaded.catch(() => {});
              document.fonts.add(dupe);
              document.getElementById('test-hide').remove();
            });
            await frames(page);
            const before = await widths(page);
            const regProbe = await probeWidth(page, 'Face-Regular', 'h1', '400');
            expect(Math.abs(before.h1 - regProbe)).toBeLessThanOrEqual(2);
            releaseJs();
            await loading;
            await page.waitForFunction(() => globalThis.exact?.ready === true && !document.querySelector('style[data-exact-page]'));
            await frames(page);
            const after = await widths(page);
            expect(Math.abs(after.h1 - before.h1)).toBeLessThanOrEqual(0.5);
            expect(await faceRules(page)).toEqual([
              { weight: '400', hasAsset: true },
              { weight: '700', hasAsset: true },
            ]);
            await page.close();
          }

          // 6f. Failed style.css load leaves style[data-exact-page] in place and settles ready.
          {
            resetServer();
            failCss = true;
            const failPage = await browser.newPage();
            await failPage.goto(server.url.href);
            await failPage.waitForFunction(() => globalThis.exact?.ready === true);
            expect(await failPage.evaluate(() => !!document.querySelector('style[data-exact-page]'))).toBe(true);
            await failPage.close();
          }

          // 6g. Capturing load listener detaching the stylesheet link (l.sheet === null) leaves
          //     style[data-exact-page] in place, keeps heading styling, and still settles ready.
          {
            resetServer();
            const detachPage = await browser.newPage();
            await detachPage.addInitScript(() => {
              document.addEventListener('load', (e) => {
                if (e.target instanceof HTMLLinkElement && e.target.rel === 'stylesheet') e.target.remove();
              }, true);
            });
            await detachPage.goto(server.url.href);
            await detachPage.waitForFunction(() => globalThis.exact?.ready === true);
            expect(await detachPage.evaluate(() => ({
              hasPageSheet: !!document.querySelector('style[data-exact-page]'),
              h1FontSize: getComputedStyle(document.querySelector('h1')).fontSize,
            }))).toEqual({ hasPageSheet: true, h1FontSize: '40px' });
            await detachPage.close();
          }
        }
      } finally { await browser.close(); }
    }
  } finally {
    server?.stop(true);
    xoriginServer?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);
