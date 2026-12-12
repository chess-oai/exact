// Unit and orchestration tests for Android scrolling probe (`host/android/feel/`)
// and Android test-end reload (`verify.mjs` `reloadEnd`, `testEnd`, `verify-scroll.mjs`).
// `bun test ./scripts/verify-android-finish.test.mjs`
import { describe, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { analyze, findings, pickList, report as feelReport, summary } from '../host/android/feel/analyze.mjs';
import { finish, play, workBetween } from '../host/android/feel/probe.mjs';
import { encodePng } from './png.mjs';
import { androidScrollKey, scrollingOut, scrollingReport, tallContent, timingJudged } from './verify-scroll.mjs';
import { reloadEnd, report, testEnd } from './verify.mjs';

function makeSmoothTrace({
  fps = 120,
  api = 36,
  hitchMs = 0,
  liftDrop = false,
  trackingRatio = 1,
  stretch = 0.08,
  tapTravel = 0,
  jumpAtMid = false,
  node = true,
} = {}) {
  const P = 1 / fps, Pms = P * 1000, deadlineMs = api >= 31 ? 16.6 : 0;
  const frames = [], touches = [], metrics = [];
  let oy = 0, t = 0.1;
  const addFrame = (nextOy, mode, down, st = 0, extraDt = 0) => {
    const tStart = t;
    const dt = P + extraDt;
    t += dt;
    oy = nextOy;
    const mv = mode === 3 || mode === 4 || st > 0.001 || down > 0 ? 1 : 0;
    frames.push({ t: +t.toFixed(4), dt: +(dt * 1000).toFixed(2), ox: 0, oy: +oy.toFixed(2), minY: 0, maxY: 4000, bh: 700, ch: 4700, mode, down, mv, st: +st.toFixed(4), sb: 0, pendY: 0, node });
    if (mv) {
      const total = 4.2 + (extraDt > 0 ? extraDt * 1000 : 0);
      metrics.push({
        t: +tStart.toFixed(4), vsyncDelayMs: 0.2, totalMs: +total.toFixed(2), uiMs: 1.8, rtMs: 1.6,
        ...(api >= 31 ? { deadlineMs, gpuMs: 0.8 } : {}),
      });
    }
  };

  // Gesture 1: slow-drag (1:1 tracking over ~300 dp)
  const g1t0 = t;
  let fy = 600;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: fy });
  for (let i = 0; i < 30; i++) {
    fy -= 10;
    touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'move', x: 200, y: fy });
    addFrame(oy + 10 * trackingRatio, 3, 1);
  }
  touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'up', x: 200, y: fy });
  const g1t1 = t + P;
  for (let i = 0; i < 4; i++) addFrame(oy, 0, 0);

  // Gesture 2: fling-fast (OverScroller monotonic spline decay)
  const g2t0 = t;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: 600 });
  addFrame(oy + 20, 3, 1);
  touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'up', x: 200, y: 350 });
  const g2t1 = t + P;
  for (let i = 0; i < 45; i++) {
    const frac = 1 - i / 45;
    let step = 32 * frac * frac;
    if (jumpAtMid && i === 18) step = 180;
    const extra = (liftDrop && i === 1) ? 0.035 : (hitchMs > 0 && i === 10) ? hitchMs / 1000 : 0;
    addFrame(Math.min(4000, oy + step), 4, 0, 0, extra);
  }
  for (let i = 0; i < 4; i++) addFrame(oy, 0, 0);

  // Gesture 3: fling-back to top (oy -> 0)
  const g3t0 = t;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: 150 });
  touches.push({ t: +(t + P).toFixed(4), ph: 'up', x: 200, y: 550 });
  const g3t1 = t + P;
  while (oy > 0) addFrame(Math.max(0, oy - 80), 4, 0);
  for (let i = 0; i < 4; i++) addFrame(0, 0, 0);

  // Gesture 4: pull-top (Material EdgeEffect stretch at oy == 0)
  const g4t0 = t;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: 150 });
  for (let i = 1; i <= 10; i++) {
    touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'move', x: 200, y: 150 + i * 15 });
    addFrame(0, 3, 1, (stretch * i) / 10);
  }
  touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'up', x: 200, y: 300 });
  const g4t1 = t + P;
  for (let i = 9; i >= 0; i--) addFrame(0, 0, 0, (stretch * i) / 10);
  for (let i = 0; i < 4; i++) addFrame(0, 0, 0, 0);

  // Gesture 5: fling-for-tap + tap-decelerating
  const g5t0 = t;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: 600 });
  addFrame(oy + 25, 3, 1);
  touches.push({ t: +(t + P * 0.5).toFixed(4), ph: 'up', x: 200, y: 350 });
  const g5t1 = t + P;
  for (let i = 0; i < 8; i++) addFrame(oy + 24, 4, 0);
  const g6t0 = t;
  touches.push({ t: +t.toFixed(4), ph: 'down', x: 200, y: 350 });
  touches.push({ t: +(t + P).toFixed(4), ph: 'up', x: 200, y: 350 });
  const g6t1 = t + P;
  addFrame(oy + tapTravel, 0, 0);
  addFrame(oy, 0, 0);

  const trace = {
    hello: { api, model: 'Pixel 10 Pro XL', refreshHz: fps, maxFps: fps, density: 2.4375, stretchSupported: api >= 31 },
    frames,
    metrics,
    touches,
    droppedFrames: 0,
    droppedMetrics: 0,
    platformDroppedMetrics: 0,
  };
  const meta = {
    app: 'com.example.list',
    serial: '63180DLCQ000AN',
    list: { id: 4, cls: 'List', testId: 'feed', frame: [0, 80, 412, 700], ry: 4000, contentHeight: 4700 },
    gestures: [
      { name: 'slow-drag', kind: 'swipe', t0: g1t0, t1: g1t1, direction: 'down' },
      { name: 'fling-fast', kind: 'swipe', t0: g2t0, t1: g2t1, direction: 'down', askedDpPerS: 4500 },
      { name: 'fling-back-1', kind: 'swipe', t0: g3t0, t1: g3t1, direction: 'up', askedDpPerS: 4500 },
      { name: 'pull-top', kind: 'swipe', t0: g4t0, t1: g4t1, direction: 'up' },
      { name: 'fling-for-tap', kind: 'swipe', t0: g5t0, t1: g5t1, direction: 'down', askedDpPerS: 4500 },
      { name: 'tap-decelerating', kind: 'tap', t0: g6t0, t1: g6t1 },
    ],
    work: { created: 12, scrollDispatched: 0, scrollCommits: 0 },
    listStillShown: true,
  };
  return { trace, meta };
}

describe('Android scroll-feel list selection and analysis', () => {
  test('pickList selects largest visible vertical scroll container and skips short or inactive ones', () => {
    const layout = {
      viewport: { w: 412, h: 800 },
      nodes: [
        { id: 1, x: 0, y: 0, w: 412, h: 800 },
        { id: 2, x: 0, y: 80, w: 412, h: 250, sx: 0, sy: 0, rx: 0, ry: 120 }, // too short: ry <= 0.5*250+100=225
        { id: 3, x: 0, y: 80, w: 412, h: 680, sx: 0, sy: 0, rx: 0, ry: 2400 }, // inactive route
        { id: 4, x: 0, y: 80, w: 412, h: 680, sx: 0, sy: 0, rx: 0, ry: 1800 }, // active tall list
      ],
    };
    const tree = {
      nodes: [
        { id: 3, type: 'List', inactive: true, props: { testId: 'old-list' } },
        { id: 4, type: 'List', props: { testId: 'active-list' } },
      ],
    };
    const picked = pickList(layout, tree);
    expect(picked).toEqual({
      id: 4, cls: 'List', testId: 'active-list', frame: [0, 80, 412, 680],
      sx: 0, sy: 0, rx: 0, ry: 1800, contentHeight: 2480,
    });
    expect(pickList({ viewport: { w: 412, h: 800 }, nodes: [layout.nodes[1]] }, tree)).toBeNull();
  });

  test('tallContent detects virtualized Lists via ry even when mounted boxes are within viewport', async () => {
    const s = {
      layout: async () => ({
        viewport: { w: 412, h: 800 },
        nodes: [{ id: 1, x: 0, y: 0, w: 412, h: 700, sx: 0, sy: 0, rx: 0, ry: 12000 }],
      }),
    };
    expect(await tallContent(s)).toBe(true);
    const short = {
      layout: async () => ({
        viewport: { w: 412, h: 800 },
        nodes: [{ id: 1, x: 0, y: 0, w: 412, h: 700, sx: 0, sy: 0, rx: 0, ry: 100 }],
      }),
    };
    expect(await tallContent(short)).toBe(false);
  });

  test('analyze reports clean 120 Hz Android trace as like Android with zero findings', () => {
    const { trace, meta } = makeSmoothTrace({ fps: 120, api: 36 });
    const res = analyze(trace, meta);
    expect(res.platform).toBe('android');
    expect(res.verdict).toBe('probed');
    expect(res.smooth.verdict).toEqual({ hitch: 'ok', stall: 'ok', main: 'ok' });
    expect(res.tracking.verdict).toEqual({ ratio: 'ok', lag: 'ok' });
    expect(res.momentum.verdict).toEqual({ glide: 'ok', lift: 'ok', jumps: 'ok' });
    expect(res.edgeStretch.verdict).toEqual({ stretch: 'ok', settle: 'ok' });
    expect(res.tapToStop.verdict).toEqual({ stop: 'ok' });
    expect(findings(res)).toEqual([]);
    expect(summary(res)).toContain('hitches 0 ms/s');
    expect(feelReport(res)).toContain('0 tell, 0 bad');

    const r = report({
      host: 'android',
      tested: { passed: 1, failed: 0, results: [] },
      checks: [],
      shots: [],
      ms: 5000,
      cwd: '/app',
      scrolled: { ms: 9200, out: '/app/.exact/verify/android-feel', result: res, load: { avg: 18, cores: 8, device: 'physical' } },
      strict: true,
    });
    expect(r.exit).toBe(0);
    expect(r.problems).toBe(0);
    expect(r.lines.some((l) => l.startsWith('scrolling: like Android (hitches 0 ms/s'))).toBe(true);
    expect(r.lines.some((l) => l.includes('not on Android yet:'))).toBe(false);
  });

  test('analyze catches hitch ratio with scroll= handler attribution, lift drops as Exact-owned, jumps, missing stretch, and tap activation', () => {
    const { trace, meta } = makeSmoothTrace({ fps: 120, api: 36, hitchMs: 80, liftDrop: true, stretch: 0, jumpAtMid: true });
    meta.work.scrollCommits = 14;
    meta.listStillShown = false;
    const res = analyze(trace, meta);
    const fs = findings(res);
    const byMetric = new Map(fs.map((f) => [f.metric, f]));
    expect(byMetric.get('hitch ratio')?.owner).toBe('app');
    expect(byMetric.get('hitch ratio')?.remedy).toContain('committed state 14 times');
    expect(byMetric.get('flings that drop a frame at the lift')?.owner).toBe('exact');
    expect(byMetric.get('offset jumps while decelerating')?.verdict).not.toBe('ok');
    expect(byMetric.get('edge stretch')?.verdict).toBe('bad');
    expect(byMetric.get('tap while decelerating: travel')?.value).toBe('activated');

    // Physical phone still judges timing even when host load > cores; emulator skips timing when busy.
    expect(timingJudged({ avg: 30, cores: 8, device: 'physical' })).toBe(true);
    expect(timingJudged({ avg: 30, cores: 8, device: 'emulator' })).toBe(false);

    const r = report({
      host: 'android',
      tested: { passed: 1, failed: 0, results: [] },
      checks: [],
      shots: [],
      ms: 5000,
      cwd: '/app',
      scrolled: { ms: 10000, out: '/app/.exact/verify/android-feel', result: res, load: { avg: 30, cores: 8, device: 'physical' } },
      strict: true,
    });
    expect(r.exit).toBe(1);
    expect(r.lines.some((l) => l.includes('against Android'))).toBe(true);
    expect(r.lines.some((l) => l.includes("Exact's own"))).toBe(true);
    expect(r.lines.some((l) => l.includes('.exact/verify/android-feel/feel.txt'))).toBe(true);
    expect(scrollingOut({ ms: 10000, out: '/app/.exact/verify/android-feel', result: res }).findings.length).toBe(fs.length);

    // On a busy emulator, timing metrics are omitted and physics findings remain.
    const busyEmu = scrollingReport({ ms: 10000, out: '/app/.exact/verify/android-feel', result: res, load: { avg: 30, cores: 8, device: 'emulator' } }, '/app');
    expect(busyEmu.lines.some((l) => l.includes('the machine is busy'))).toBe(true);
    expect(busyEmu.lines.some((l) => l.includes('hitch ratio'))).toBe(false);
    expect(busyEmu.lines.some((l) => l.includes('edge stretch'))).toBe(true);
  });

  test('play and finish drive mocked Android session, inject touches via serial, and write feel.json and feel.txt', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-feel-'));
    try {
      const injected = [];
      let t = 0;
      const trace = makeSmoothTrace({ fps: 60, api: 36 }).trace;
      let perfSeq = 0;
      const session = {
        layout: async () => ({ viewport: { w: 412, h: 800 }, nodes: [{ id: 4, x: 0, y: 80, w: 412, h: 680, sx: 0, sy: 0, rx: 0, ry: 2000 }] }),
        tree: async () => ({ nodes: [{ id: 4, type: 'List', props: { testId: 'feed' } }] }),
        perf: async () => ({ plan: 'plan-sha', generation: 1, incarnation: 1, seq: ++perfSeq, sites: [{ site: 1, created: perfSeq * 4 }], handlers: [] }),
        op: async (req) => {
          if (req.op === 'feel') {
            if (req.action === 'info') return { hello: { density: 2, displayId: 0, viewOnScreen: [0, 100], stretchSupported: true, refreshHz: 60 } };
            if (req.action === 'start') return { started: true };
            if (req.action === 'status') { t += 0.2; return { active: true, t, mode: 0, oy: 0, minY: 0, maxY: 2000, stretchTop: 0, stretchBottom: 0, quietMs: 500 }; }
            if (req.action === 'stop') return trace;
          }
          if (req.op === 'perf' && req.frames) return { source: req.source, frames: 10 };
          return {};
        },
      };
      const played = await play({
        session,
        serial: '63180DLCQ000AN',
        inject: (serial, displayId, args) => injected.push({ serial, displayId, args }),
      });
      expect(played.list?.id).toBe(4);
      expect(injected.every((i) => i.serial === '63180DLCQ000AN')).toBe(true);
      expect(injected.some((i) => i.args[0] === 'swipe')).toBe(true);
      expect(injected.some((i) => i.args[0] === 'tap')).toBe(true);
      const result = finish(dir, 'com.example.list', played, '63180DLCQ000AN');
      expect(result.verdict).toBe('probed');
      expect(JSON.parse(readFileSync(resolve(dir, 'feel.json'), 'utf8')).platform).toBe('android');
      expect(readFileSync(resolve(dir, 'feel.txt'), 'utf8')).toContain('com.example.list');
      expect(workBetween(
        { plan: 'p', generation: 1, incarnation: 1, seq: 1, sites: [{ site: 1, created: 2 }], handlers: [{ site: 1, event: 'scroll', dispatched: 1, committed: 0 }] },
        { plan: 'p', generation: 1, incarnation: 1, seq: 2, sites: [{ site: 1, created: 9 }], handlers: [{ site: 1, event: 'scroll', dispatched: 11, committed: 4 }] },
      )).toEqual({ created: 7, scrollDispatched: 10, scrollCommits: 4 });
      expect(workBetween({ sites: [] }, { sites: [] })).toBeNull();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('androidScrollKey changes when APK bytes or serial change', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-skey-'));
    try {
      const apk = resolve(dir, 'app.apk');
      writeFileSync(apk, 'apk-v1');
      const app = { dir, name: 'demo' };
      const k1 = await androidScrollKey(app, { serial: 'dev-a', apkPath: apk });
      const k2 = await androidScrollKey(app, { serial: 'dev-b', apkPath: apk });
      writeFileSync(apk, 'apk-v2');
      const k3 = await androidScrollKey(app, { serial: 'dev-a', apkPath: apk });
      expect(k1).toBeTruthy();
      expect(k1).not.toBe(k2);
      expect(k1).not.toBe(k3);
      expect(await androidScrollKey(app, { serial: null, apkPath: apk })).toBeNull();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe('Android test-end reload (reloadEnd and testEnd ordering)', () => {
  test('reloadEnd reads after-state from the replacement session returned by restart and detects lost persisted state', async () => {
    let closedOld = false;
    const oldSession = {
      host: 'android',
      state: async () => {
        if (closedOld) throw new Error('must not read closed pre-reload session');
        return { slots: { goal: 2500 }, resources: { items: ['Milk'] }, navigation: { url: '/settings', unavailable: true } };
      },
      tree: async () => {
        if (closedOld) throw new Error('must not read closed pre-reload session');
        return { nodes: [{ id: 1, type: 'Text', depth: 1, props: { text: 'Goal: 2500' } }] };
      },
      clock: async () => { if (closedOld) throw new Error('must not clock closed session'); return { settled: true }; },
    };
    const newSession = {
      host: 'android',
      settled: false,
      state: async () => ({ slots: { goal: 2000 }, resources: { items: ['Milk'] }, navigation: { url: '/settings', unavailable: true } }),
      tree: async () => ({ nodes: [{ id: 1, type: 'Text', depth: 1, props: { text: 'Goal: 2000' } }] }),
      clock: async (arg) => { if (arg === 'settle') newSession.settled = true; return { settled: true }; },
    };

    const res = await reloadEnd(oldSession, {
      failures: [],
      typed: [],
      touched: [],
      restart: async () => { closedOld = true; return newSession; },
    }, ['goal']);

    expect(newSession.settled).toBe(true);
    expect(res.ran).toBe(true);
    expect(res.finding).toEqual({
      route: '/settings',
      lost: ['Goal: 2500'],
      gained: ['Goal: 2000'],
      saved: [{ kind: 'state', name: 'goal', was: 2500, now: 2000 }],
    });

    const r = report({
      host: 'android',
      tested: { passed: 1, failed: 0, results: [] },
      checks: [],
      reloads: [{ test: 'saves goal', ...res }],
      shots: [],
      ms: 2000,
      strict: true,
    });
    expect(r.exit).toBe(1);
    expect(r.problems).toBe(1);
    expect(r.lines.some((l) => l.includes('reload 1 test end: 1 finding'))).toBe(true);
    expect(r.lines.some((l) => l.includes('the saved state `goal` was "2500" and is "2000"'))).toBe(true);
    expect(r.lines.some((l) => l.includes('not on Android yet:'))).toBe(false);
  });

  test('testEnd on Android runs largestText before reloadEnd so largestText inspects the pre-reload session cleanly', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-testend-'));
    try {
      const order = [];
      let closed = false;
      const whitePng = encodePng({ width: 4, height: 8, data: new Uint8Array(4 * 8 * 4).fill(255) });
      const makeSession = (tag) => ({
        host: 'android',
        tagged: (r) => r,
        carrier: {
          reveal: async () => ({ scrolled: false }),
          screenshot: async (p) => { writeFileSync(p, whitePng); return { screenshot: p, w: 400, h: 800 }; },
        },
        state: async () => {
          if (tag === 'before' && closed) throw new Error('touched closed session');
          return { slots: { saved: 'yes' }, resources: {}, navigation: { url: '/detail', unavailable: true }, surface: null, background: { done: 1, failed: 0 } };
        },
        tree: async (_t, opts) => {
          if (tag === 'before' && closed) throw new Error('touched closed session');
          if (opts?.ax) return { ax: { source: 'android', platform: 'Android 16', order: 'tree', coverage: { roots: ['window'], complete: true, visited: 1 }, modal: { present: false }, elements: [{ i: 0, parent: null, id: 1, via: 'self', role: 'StaticText', name: 'Detail', states: {}, interactive: false }], findings: [] } };
          return { nodes: [{ id: 1, type: 'Text', depth: 1, props: { testId: 'title', text: 'Detail' } }] };
        },
        prefer: async (facts) => {
          if (facts['root-font-size'] === 32) order.push(`largest:${tag}`);
          return { media: { 'prefers-color-scheme': 'light' }, page: { 'root-font-size': facts['root-font-size'] ?? 16 } };
        },
        clock: async () => ({ clock: 0, settled: true }),
        logs: async () => ({ lines: [], host: [] }),
        op: async (req) => {
          if (tag === 'before' && closed) throw new Error('touched closed session');
          if (req.op === 'tree') return { nodes: [{ id: 1, type: 'Text', depth: 1, props: { testId: 'title', text: 'Detail' } }] };
          if (req.op === 'check') return { scheme: 'light', target: 48, viewport: { x: 0, y: 0, w: 400, h: 800 }, items: [{ id: 1, x: 16, y: 16, w: 200, h: 24, text: 'Detail', fg: [0, 0, 0, 1], bg: [255, 255, 255], size: 16, weight: 400 }] };
          return {};
        },
      });
      const before = makeSession('before');
      const after = makeSession('after');
      const endFn = testEnd('android', dir, ['saved'], true);
      const out = await endFn(before, {
        name: 'opens detail',
        index: 0,
        failures: [],
        typed: [],
        touched: [],
        expectedRefusals: [],
        restart: async () => { order.push('restart'); closed = true; return after; },
      });
      expect(order).toEqual(['largest:before', 'restart']);
      expect(out.reloaded).toEqual({ ran: true, finding: null, note: null });
      expect(out.large.error).toBeUndefined();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
