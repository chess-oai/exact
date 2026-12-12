import { describe, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { checkOp, judge, line } from './agent-check.mjs';
import { decodePng, encodePng } from './png.mjs';
import { ANDROID_LARGEST_PX, fixedType, largestText, report } from './verify.mjs';

function solidPng(width, height, rgba, painter) {
  const data = new Uint8Array(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    data[i * 4] = rgba[0];
    data[i * 4 + 1] = rgba[1];
    data[i * 4 + 2] = rgba[2];
    data[i * 4 + 3] = rgba[3];
  }
  if (painter) painter(data, width, height);
  return { width, height, data };
}

function fillRect(data, width, height, x0, y0, x1, y1, rgba) {
  for (let y = Math.max(0, y0); y < Math.min(height, y1); y++) {
    for (let x = Math.max(0, x0); x < Math.min(width, x1); x++) {
      const i = (y * width + x) * 4;
      data[i] = rgba[0];
      data[i + 1] = rgba[1];
      data[i + 2] = rgba[2];
      data[i + 3] = rgba[3];
    }
  }
}

const MATERIAL_PALETTE = {
  light: {
    background: [254, 247, 255, 1],
    'secondary-label': [73, 69, 79, 1],
    'tertiary-label': [121, 116, 126, 1],
    placeholder: [121, 116, 126, 1],
  },
  dark: {
    background: [20, 18, 24, 1],
    'secondary-label': [202, 196, 208, 1],
    'tertiary-label': [147, 143, 153, 1],
    placeholder: [147, 143, 153, 1],
  },
};

describe('Android check judging and checkOp', () => {
  test('uses dp units, 48 dp Material target floor, Material palette, and page-to-window capture offset', () => {
    // Window is 400x800 dp at 2x density (800x1600 px); page starts below a 45 dp status bar.
    // A text at page y=10..30 lies at window y=55..75 (pixels y=110..150), where the capture is light grey (#e0e0e0).
    // Status bar at window y=0..45 (pixels y=0..90) is black (#000000); without capture.y=45, sampling page y=10 would hit black!
    const png = solidPng(800, 1600, [254, 247, 255, 255], (data, w, h) => {
      fillRect(data, w, h, 0, 0, w, 90, [0, 0, 0, 255]); // status bar
      fillRect(data, w, h, 20, 110, 420, 150, [224, 224, 224, 255]); // behind low-contrast text
    });
    const obs = {
      scheme: 'light',
      target: 48,
      viewport: { x: 0, y: 0, w: 400, h: 731 },
      capture: { x: 0, y: 45, w: 400, h: 800 },
      palette: MATERIAL_PALETTE,
      owners: [{ x: 0, y: -45, w: 400, h: 800, safe: { x: 0, y: 0, w: 400, h: 731 } }],
      divisions: [{ x: 195, y: -45, w: 10, h: 800 }],
      items: [
        // Low-contrast text sampled via capture offset: #c8c8c8 on #e0e0e0 (< 4.5:1)
        { id: 1, x: 10, y: 10, w: 200, h: 20, text: 'Faint label', fg: [200, 200, 200, 1], fgFixed: true, size: 14, weight: 400, owner: 0 },
        // Small author target (32x32 < 48 dp Material minimum)
        { id: 2, x: 10, y: 60, w: 32, h: 32, control: 'press', sized: 'author', owner: 0 },
        // Horizontal overflow past viewport
        { id: 3, x: 10, y: 120, w: 430, h: 24, outX: 40 },
        // Clipped text
        { id: 4, x: 10, y: 160, w: 60, h: 20, text: 'Clipped text', over: [35, 0], clips: true, fg: [0, 0, 0, 1], bg: [255, 255, 255], size: 14, weight: 400, owner: 0 },
        // Control straddling fold division
        { id: 5, x: 160, y: 220, w: 80, h: 48, control: 'press', sized: 'author', owner: 0 },
        // Card whose fill matches Material's light background (#fef7ff)
        { id: 6, x: 20, y: 300, w: 120, h: 60, fill: [254, 247, 255, 1], fillRole: 'background', radius: 12 },
      ],
    };
    const nodes = new Map([
      [1, { id: 1, type: 'Text', props: { testId: 'faint' } }],
      [2, { id: 2, type: 'View', props: { testId: 'tiny-btn' } }],
      [3, { id: 3, type: 'View', props: { testId: 'wide-box' } }],
      [4, { id: 4, type: 'Text', props: { testId: 'clip-txt' } }],
      [5, { id: 5, type: 'View', props: { testId: 'fold-btn' } }],
      [6, { id: 6, type: 'View', props: { testId: 'flat-card' } }],
    ]);

    const findings = judge(obs, png, { host: 'android', nodes });
    const byKind = new Map(findings.map((f) => [f.kind, f]));
    expect(byKind.has('contrast')).toBe(true);
    expect(byKind.get('contrast').detail.bg).toBe('#e0e0e0');
    expect(byKind.get('target').detail).toEqual({ min: 48, unit: 'dp', tap: [32, 32] });
    expect(line(byKind.get('target'), nodes)).toContain('32×32 dp tap area');
    expect(line(byKind.get('target'), nodes)).toContain('under the 48×48 minimum');
    expect(line(byKind.get('overflow'), nodes)).toContain('40 dp past');
    expect(line(byKind.get('clipped'), nodes)).toContain('35 dp wider');
    expect(line(byKind.get('hinge'), nodes)).toContain('195 to 205 dp');
    expect(byKind.has('card')).toBe(true);
  });

  test('checkOp drives Android light/dark without UIKit picture hold, settles, restores scheme, and shrinks kept screenshots', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-check-test-'));
    try {
      let scheme = 'light';
      const calls = [];
      const shotPaths = [];
      const session = {
        host: 'android',
        tagged: (r) => r,
        async prefer(facts) {
          calls.push(['prefer', facts]);
          if (facts['prefers-color-scheme']) scheme = facts['prefers-color-scheme'];
          return { media: { 'prefers-color-scheme': scheme }, page: { 'root-font-size': 16 } };
        },
        async clock(arg) {
          calls.push(['clock', arg]);
          return { clock: 0, settled: true };
        },
        async op(req) {
          calls.push(['op', req]);
          if (req.op === 'check') {
            if (req.capture || req.release) throw new Error('UIKit capture hold must not be sent to Android');
            const bg = scheme === 'dark' ? [20, 18, 24] : [254, 247, 255];
            const fg = scheme === 'dark' ? [230, 225, 229, 1] : [29, 27, 32, 1];
            return {
              scheme,
              target: 48,
              viewport: { x: 0, y: 0, w: 400, h: 800 },
              capture: { x: 0, y: 0, w: 400, h: 800 },
              palette: MATERIAL_PALETTE,
              items: [
                { id: 1, x: 16, y: 16, w: 200, h: 24, text: 'Hello', fg, bg, size: 16, weight: 400 },
                // Intentional dark-only contrast defect
                ...(scheme === 'dark'
                  ? [{ id: 2, x: 16, y: 60, w: 200, h: 24, text: 'Dim', fg: [40, 38, 44, 1], fgFixed: true, bg, size: 14, weight: 400 }]
                  : []),
              ],
            };
          }
          if (req.op === 'tree') {
            return {
              nodes: [
                { id: 1, type: 'Text', props: { testId: 'hello' } },
                { id: 2, type: 'Text', props: { testId: 'dim-text' } },
              ],
            };
          }
          throw new Error(`unexpected op ${JSON.stringify(req)}`);
        },
        carrier: {
          async screenshot(path) {
            calls.push(['screenshot', path]);
            // Simulated 3x Pixel screencap (1200x2400) with no `scale` field (matches readerScreenshotReply).
            const bg = scheme === 'dark' ? [20, 18, 24, 255] : [254, 247, 255, 255];
            await Bun.write(path, encodePng(solidPng(1200, 2400, bg)));
            return { screenshot: path, device: true, w: 400, h: 800 };
          },
        },
      };

      const res = await checkOp(session, ['both'], {
        shots: (vp, sc) => {
          const p = resolve(dir, `android-${Math.round(vp.w)}x${Math.round(vp.h)}-${sc}.png`);
          shotPaths.push(p);
          return p;
        },
      });
      expect(res.check).toHaveLength(2);
      expect(res.check[0].scheme).toBe('light');
      expect(res.check[0].findings).toHaveLength(0);
      expect(res.check[1].scheme).toBe('dark');
      expect(res.check[1].findings).toHaveLength(1);
      expect(res.check[1].findings[0].kind).toBe('contrast');
      // Restored back to light and settled after check both.
      expect(scheme).toBe('light');
      expect(calls.some(([k, v]) => k === 'clock' && v === 'settle')).toBe(true);
      // Kept screenshots were shrunk from 1200x2400 (3x) to 400x800 (1x).
      expect(shotPaths).toHaveLength(2);
      const shrunk = decodePng(readFileSync(shotPaths[0]));
      expect([shrunk.width, shrunk.height]).toEqual([400, 800]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe('Android largestText and verify report', () => {
  test('largestText scales root-font-size to 32 dp in process, judges in dp, restores baseline without OS calls, and formats report', async () => {
    let rootFont = 16;
    const preferCalls = [];
    const session = {
      host: 'android',
      carrier: {
        reveal: async () => ({ scrolled: false }),
      },
      async state() {
        return { surface: null };
      },
      async prefer(facts) {
        preferCalls.push(facts);
        if (facts['root-font-size'] != null) rootFont = facts['root-font-size'];
        return { media: { 'prefers-color-scheme': 'light' }, page: { 'root-font-size': rootFont } };
      },
      async clock() {
        return { clock: 0, settled: true };
      },
      async op(req) {
        if (req.op === 'tree') {
          return {
            nodes: [
              { id: 1, type: 'Text', props: { testId: 'headline' } },
              { id: 2, type: 'View', props: { testId: 'tiny' } },
            ],
          };
        }
        if (req.op === 'check') {
          return {
            scheme: 'light',
            target: 48,
            viewport: { x: 0, y: 0, w: 412, h: 915 },
            palette: MATERIAL_PALETTE,
            items: [
              // Only overflows when scaled to 32 dp
              {
                id: 1,
                x: 16,
                y: 20,
                w: 380,
                h: 40,
                text: 'Widget app group: group.dev.example.pocketlab',
                fg: [29, 27, 32, 1],
                bg: [254, 247, 255],
                size: rootFont,
                weight: 600,
                ...(rootFont >= 32 ? { over: [42, 0], clips: true } : {}),
              },
              // Target finding is NOT in LARGE_KINDS so largestText omits it
              { id: 2, x: 16, y: 90, w: 30, h: 30, control: 'press', sized: 'author' },
            ],
          };
        }
        throw new Error(`unexpected op ${JSON.stringify(req)}`);
      },
    };

    const large = await largestText(session, 'first screen');
    expect(large.error).toBeUndefined();
    expect(large.rootFontSize).toBe(ANDROID_LARGEST_PX);
    expect(large.lines).toHaveLength(1);
    expect(large.lines[0]).toContain('clipped');
    expect(large.lines[0]).toContain('42 dp wider');
    expect(large.lines[0]).toContain('overflow-wrap="break-word"');
    expect(large.lines[0]).not.toContain('flex-wrap');
    // Baseline root-font-size restored in finally without touching device settings.
    expect(rootFont).toBe(16);
    expect(preferCalls.some((f) => f['root-font-size'] === 32)).toBe(true);
    expect(preferCalls.at(-1)).toEqual({ 'root-font-size': 16 });

    const r = report({
      host: 'android',
      tested: { passed: 1, failed: 0, results: [{ name: 'smoke', failures: [] }] },
      checks: [
        { screen: 'first screen', size: [412, 915], scheme: 'light', asked: 'light', findings: [], accepted: [], lines: [], hidden: 0, advice: [] },
      ],
      large: [large],
      shots: ['/tmp/android-412x915-light.png'],
      ms: 1200,
      strict: true,
    });
    expect(r.lines.some((l) => l.includes('largest text size (fontScale 2.0, body 32 dp), 1 screen: 1 finding'))).toBe(true);
    expect(r.lines.some((l) => l.includes('not on Android yet:'))).toBe(false);
    expect(r.lines.some((l) => l.includes('captured unjudged'))).toBe(false);
    expect(r.exit).toBe(1);
    expect(r.problems).toBe(1);
  });

  test('fixedType reports dp units for Android', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-fixed-type-'));
    try {
      await Bun.write(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Fixed" font-size="14px"\n');
      const res = await fixedType(dir, 'android', []);
      expect(res.lines).toHaveLength(1);
      expect(res.lines[0]).toContain('stays 14 dp');
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('apkBuildFirst skips rebuilding when EXACT_ANDROID_BIN names an APK', async () => {
    const { apkBuildFirst } = await import('./agent-android.mjs');
    const prev = process.env.EXACT_ANDROID_BIN;
    process.env.EXACT_ANDROID_BIN = '/tmp/prebuilt-test.apk';
    try {
      expect(await apkBuildFirst({ dir: '/nonexistent', name: 'missing', manifest: { app: { id: 'com.example.missing' } } })).toBeNull();
    } finally {
      if (prev === undefined) delete process.env.EXACT_ANDROID_BIN;
      else process.env.EXACT_ANDROID_BIN = prev;
    }
  });
});
