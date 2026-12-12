#!/usr/bin/env bun
// Turns an Android scroll-feel probe trace (`ScrollFeel.kt`) and gesture metadata
// (`probe.mjs`) into feel metrics with a verdict each: ok, tell (someone who knows
// Android would notice) or bad. Thresholds follow Android's FrameMetrics deadlines,
// OverScroller momentum, and Material 3 EdgeEffect stretch behavior.
//   bun host/android/feel/analyze.mjs DIR            re-analyze one probe's output
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const mean = (a) => (a.length ? a.reduce((s, x) => s + x, 0) / a.length : null);
const pct = (a, p) => {
  if (!a.length) return null;
  const s = [...a].sort((x, y) => x - y);
  return s[Math.min(s.length - 1, Math.floor(p * s.length))];
};
const round = (x, d = 1) => (x == null || !Number.isFinite(x) ? null : Math.round(x * 10 ** d) / 10 ** d);

/** Least squares y = a + b x, with R². */
function fit(xs, ys) {
  const n = xs.length, mx = mean(xs), my = mean(ys);
  let sxy = 0, sxx = 0, syy = 0;
  for (let i = 0; i < n; i++) {
    sxy += (xs[i] - mx) * (ys[i] - my);
    sxx += (xs[i] - mx) ** 2;
    syy += (ys[i] - my) ** 2;
  }
  const b = sxx ? sxy / sxx : 0;
  return { a: my - b * mx, b, r2: syy ? (sxy * sxy) / (sxx * syy) : 1 };
}

/** ok when `x` is within `ok`, tell within `tell`, else bad; each [lo, hi]. */
const band = (x, ok, tell) => (x == null ? 'n/a' : x >= ok[0] && x <= ok[1] ? 'ok' : x >= tell[0] && x <= tell[1] ? 'tell' : 'bad');

/** The largest visible vertical scroll container whose content exceeds 1.5× its viewport + 100 dp
 * (matching iOS `pickList`). `layout` is the painted host's `layout` reply; `tree` is optional. */
export function pickList(layout, tree = null) {
  const vp = layout?.viewport;
  const nodes = layout?.nodes ?? [];
  const byId = new Map((tree?.nodes ?? []).map((n) => [n.id, n]));
  const visible = nodes.filter((n) => {
    if (!Number.isFinite(n.ry) || !Number.isFinite(n.h) || !Number.isFinite(n.w)) return false;
    if (n.h < 200 || n.w < 120) return false;
    // contentHeight = h + ry > h * 1.5 + 100  <=>  ry > h * 0.5 + 100
    if (n.ry <= n.h * 0.5 + 100) return false;
    if (vp && (n.x + n.w <= 0 || n.y + n.h <= 0 || n.x >= vp.w || n.y >= vp.h)) return false;
    const tn = byId.get(n.id);
    if (tn?.inactive) return false;
    return true;
  });
  visible.sort((a, b) => (b.w * b.h - a.w * a.h) || (b.ry - a.ry));
  const best = visible[0];
  if (!best) return null;
  const tn = byId.get(best.id);
  return {
    id: best.id,
    cls: tn?.type ?? 'ScrollView',
    testId: tn?.props?.testId ?? null,
    frame: [best.x, best.y, best.w, best.h],
    sx: best.sx ?? 0,
    sy: best.sy ?? 0,
    rx: best.rx ?? 0,
    ry: best.ry ?? 0,
    contentHeight: round(best.h + best.ry, 1),
  };
}

const T = {
  hitch: [[0, 5], [0, 10]],
  busyShare: [[0, 0.5], [0, 0.8]],
  ratio: [[0.95, 1.05], [0.88, 1.12]],
  lag: [[0, 1], [0, 2]],
  jumps: [[0, 0], [0, 2]],
  settle: [[0.02, 1.2], [0.01, 2.0]],
};

/** Merge active motion frame intervals so FrameMetrics outside idle periods are selected accurately. */
function motionSpans(moving, pad = 0.025) {
  const spans = [];
  for (const s of moving) {
    const lo = s.prev.t - pad, hi = s.f.t + pad;
    const last = spans.at(-1);
    if (last && lo <= last[1]) last[1] = Math.max(last[1], hi);
    else spans.push([lo, hi]);
  }
  return spans;
}

const inSpans = (spans, t) => spans.some(([lo, hi]) => t >= lo && t <= hi);

export function analyze(trace, meta) {
  const hello = trace.hello ?? {};
  const frames = trace.frames ?? [];
  const metrics = trace.metrics ?? [];
  const touches = trace.touches ?? [];
  const fps = round(hello.refreshHz || hello.maxFps || 60, 0) || 60;
  const P = 1 / fps, Pms = P * 1000;

  const gestures = (meta.gestures ?? []).map((g) => ({ ...g }));
  gestures.forEach((g, i) => { g.until = gestures[i + 1]?.t0 ?? Infinity; });
  const gestureAt = (t) => gestures.findLast((g) => g.t0 - 0.03 <= t)?.name ?? 'launch';
  const from = gestures[0]?.t0 ?? 0;

  const steps = [];
  for (let i = 1; i < frames.length; i++) {
    const a = frames[i - 1], b = frames[i];
    if (b.t <= a.t || !(b.dt > 0)) continue;
    const gapMs = (b.t - a.t) * 1000;
    if (Math.abs(gapMs - b.dt) > Math.max(4, Pms * 0.5)) continue;
    const dt = b.t - a.t;
    steps.push({ f: b, prev: a, dt, v: (b.oy - a.oy) / dt });
  }
  const inside = (f) => f.oy >= (f.minY ?? 0) + 0.5 && f.oy <= (f.maxY ?? 0) - 0.5;
  const moving = steps.filter((s) => s.f.mv && s.f.t >= from - 0.03);
  const motionS = moving.reduce((sum, s) => sum + s.dt, 0);
  const spans = motionSpans(moving);
  const activeMetrics = metrics.filter((m) => m.t >= from - 0.03 && inSpans(spans, m.t));
  const hasDeadlines = activeMetrics.some((m) => m.deadlineMs > 0);

  let hitchMs = 0, longestFrameMs = 0, hitchAt = [], uiP95Ms = null, mainMs = null, deadlineMs = Pms;
  if (hasDeadlines) {
    const withDeadline = activeMetrics.filter((m) => m.deadlineMs > 0);
    deadlineMs = pct(withDeadline.map((m) => m.deadlineMs), 0.5) ?? Pms;
    const late = withDeadline.filter((m) => m.totalMs > m.deadlineMs);
    hitchMs = late.reduce((sum, m) => sum + (m.totalMs - m.deadlineMs), 0);
    longestFrameMs = Math.max(0, ...withDeadline.map((m) => m.totalMs));
    uiP95Ms = pct(withDeadline.map((m) => m.uiMs), 0.95);
    mainMs = mean(withDeadline.map((m) => m.uiMs));
    hitchAt = late.map((m) => ({
      gesture: gestureAt(m.t),
      ms: round(m.totalMs, 1),
      deadlineMs: round(m.deadlineMs, 1),
      late: round(m.totalMs - m.deadlineMs, 1),
      mainMs: round(m.uiMs, 1),
      rtMs: round(m.rtMs, 1),
      ...(m.gpuMs != null ? { gpuMs: round(m.gpuMs, 1) } : {}),
    }));
  } else {
    const late = moving.filter((s) => s.dt > 1.5 * P);
    hitchMs = late.reduce((sum, s) => sum + (s.dt - P) * 1000, 0);
    longestFrameMs = Math.max(0, ...moving.map((s) => s.dt * 1000));
    uiP95Ms = pct(activeMetrics.map((m) => m.uiMs), 0.95);
    mainMs = mean(activeMetrics.map((m) => m.uiMs));
    hitchAt = late.map((s) => ({ gesture: gestureAt(s.f.t), ms: round(s.dt * 1000, 1), late: round((s.dt - P) * 1000, 1) }));
  }

  const stallOk = Math.max(34, round(deadlineMs * 2, 1));
  const stallTell = Math.max(67, round(deadlineMs * 4, 1));
  const smooth = {
    frames: moving.length,
    metricFrames: activeMetrics.length,
    motionS: round(motionS, 2),
    fps,
    periodMs: round(Pms, 2),
    deadlineMs: round(deadlineMs, 2),
    hitchRatio: round(motionS > 0 ? hitchMs / motionS : null),
    longestFrameMs: round(longestFrameMs, 1),
    hitches: hitchAt.length,
    hitchAt,
    mainMs: round(mainMs, 2),
    mainP95Ms: round(uiP95Ms, 2),
    droppedMetrics: (trace.droppedMetrics ?? 0) + (trace.platformDroppedMetrics ?? 0),
    source: hasDeadlines ? 'android-frame-metrics' : 'choreographer',
  };
  smooth.verdict = {
    hitch: band(smooth.hitchRatio, ...T.hitch),
    stall: moving.length ? band(smooth.longestFrameMs, [0, stallOk], [0, stallTell]) : 'n/a',
    main: band(smooth.mainP95Ms == null ? null : smooth.mainP95Ms / Pms, ...T.busyShare),
  };

  const touchesIn = (g) => touches.filter((x) => x.t >= g.t0 - 0.03 && x.t < g.until);
  const framesIn = (g, t0 = g.t0 - 0.03, t1 = g.until) => frames.filter((f) => f.t >= t0 && f.t < t1);
  const stepsIn = (t0, t1) => steps.filter((s) => s.f.t >= t0 && s.f.t < t1);
  const byName = (re) => gestures.filter((g) => re.test(g.name));
  const out = { smooth };

  // Finger tracking: slow drag, finger y at each frame against displayed content offset oy.
  const slow = byName(/^slow-drag$/)[0];
  if (slow) {
    const tt = touchesIn(slow);
    const began = tt.find((x) => x.ph === 'down');
    const ended = tt.findLast((x) => x.ph === 'up' || x.ph === 'cancel');
    const endT = ended?.t ?? slow.t1;
    const fs = framesIn(slow, began ? began.t : slow.t0, endT).filter((f) => f.mode === 3 && f.down > 0);
    const fingerAt = (t) => tt.findLast((x) => x.t <= t && (x.ph === 'down' || x.ph === 'move'))?.y;
    const o0 = fs[0]?.oy;
    const firstMove = o0 != null ? fs.findIndex((f) => Math.abs(f.oy - o0) > 0.5) : -1;
    let best = null;
    if (firstMove >= 0) {
      for (let k = 0; k <= 3; k++) {
        const xs = [], ys = [];
        for (let i = Math.max(firstMove + 1, k); i < fs.length; i++) {
          const y = fingerAt(fs[i - k].t);
          if (y == null || !inside(fs[i])) continue;
          xs.push(y);
          ys.push(fs[i].oy);
        }
        if (xs.length < 5) continue;
        const r = fit(xs, ys);
        const err = Math.max(...xs.map((x, j) => Math.abs(ys[j] - (r.a + r.b * x))));
        if (!best || err < best.err) best = { k, ratio: -r.b, err };
      }
    }
    out.tracking = {
      ratio: round(best?.ratio, 3),
      lagFrames: best?.k ?? null,
      maxErrorDp: round(best?.err),
    };
    out.tracking.verdict = {
      ratio: band(out.tracking.ratio, ...T.ratio),
      lag: band(out.tracking.lagFrames, ...T.lag),
    };
  }

  // Momentum: Android OverScroller spline deceleration, lift hand-off, and mid-glide offset jumps.
  out.flings = [];
  for (const g of byName(/^fling/)) {
    const tt = touchesIn(g), ended = tt.findLast((x) => x.ph === 'up');
    if (!ended) continue;
    const next = touches.find((x) => x.t > ended.t && x.ph === 'down')?.t ?? Infinity;
    const glide = stepsIn(ended.t + P, Math.min(next, g.until));
    const dec = glide.filter((s) => s.f.mode === 4 && s.f.down === 0 && inside(s.f) && inside(s.prev));
    const dir = Math.sign(dec.reduce((sum, s) => sum + (s.f.oy - s.prev.oy), 0));
    const perPeriod = (s) => Math.abs(s.f.oy - s.prev.oy) / Math.max(1, Math.round(s.dt / P));
    const jumpAt = [];
    for (let i = 1; i < dec.length - 1; i++) {
      const s = dec[i];
      if (dir !== 0 && Math.sign(s.v) === -dir && Math.abs(s.v) > 100) {
        jumpAt.push({ ms: round((s.f.t - ended.t) * 1000, 0), v: round(s.v, 0), reason: 'reversal' });
        continue;
      }
      const near = [i - 2, i - 1, i + 1, i + 2]
        .filter((j) => j >= 0 && j < dec.length)
        .map((j) => perPeriod(dec[j]))
        .sort((a, b) => a - b);
      const typical = near.length ? near[Math.floor(near.length / 2)] : null;
      const step = perPeriod(s);
      if (typical != null && ((step < 0.05 && typical > 2) || (step > 12 && step > typical * 2.5))) {
        jumpAt.push({ ms: round((s.f.t - ended.t) * 1000, 0), stepDp: round(step, 1), typicalDp: round(typical, 1) });
      }
    }
    const atLift = steps.filter((s) => s.prev.t > ended.t - P && s.prev.t <= ended.t + 3 * P + 1e-3);
    const liftMetrics = metrics.filter((m) => m.t > ended.t - P && m.t <= ended.t + 3 * P + 1e-3 && m.deadlineMs > 0);
    const liftDropped = liftMetrics.length
      ? liftMetrics.some((m) => m.totalMs > m.deadlineMs)
      : atLift.some((s) => s.dt > 1.5 * P);
    const liftFrameMs = liftMetrics.length
      ? round(Math.max(...liftMetrics.map((m) => m.totalMs)), 1)
      : atLift.length ? round(Math.max(...atLift.map((s) => s.dt * 1000)), 1) : null;
    const liftMainMs = liftMetrics.length ? round(Math.max(...liftMetrics.map((m) => m.uiMs)), 1) : null;
    const travelDp = dec.length ? round(Math.abs(dec.at(-1).f.oy - dec[0].prev.oy), 0) : 0;
    const peakV = dec.length ? round(Math.max(...dec.map((s) => Math.abs(s.v))), 0) : 0;
    // Check whether the list still had room to glide at lift.
    const liftFrame = framesIn(g, ended.t - P, ended.t + P).at(-1);
    const room = liftFrame
      ? (g.direction === 'up' ? liftFrame.oy - (liftFrame.minY ?? 0) : (liftFrame.maxY ?? 0) - liftFrame.oy)
      : 0;
    out.flings.push({
      name: g.name,
      askedDpPerS: g.askedDpPerS ?? null,
      travelDp,
      peakV,
      frames: dec.length,
      room: round(room, 0),
      jumps: jumpAt.length,
      jumpAt,
      liftFrameMs,
      liftMainMs,
      liftDropped: atLift.length || liftMetrics.length ? liftDropped : null,
    });
  }
  const lifts = out.flings.filter((f) => f.liftDropped != null);
  const forward = out.flings.filter((f) => /^fling-(fast|medium)/.test(f.name) && f.room > 100);
  const glided = forward.filter((f) => f.travelDp > 20 && f.frames >= 3).length;
  out.momentum = {
    flings: out.flings.length,
    glided: forward.length ? `${glided}/${forward.length}` : null,
    jumps: out.flings.reduce((s, f) => s + (f.jumps ?? 0), 0),
    lifts: lifts.length,
    liftDrops: lifts.filter((f) => f.liftDropped).length,
    liftMainMs: lifts.some((f) => f.liftMainMs != null) ? round(Math.max(0, ...lifts.map((f) => f.liftMainMs ?? 0)), 1) : null,
  };
  out.momentum.verdict = {
    glide: forward.length ? (glided === forward.length ? 'ok' : glided > 0 ? 'tell' : 'bad') : 'n/a',
    lift: lifts.length ? band(out.momentum.liftDrops / lifts.length, [0, 0], [0, 0.34]) : 'n/a',
    jumps: band(out.momentum.jumps, ...T.jumps),
  };

  // Overscroll stretch (Android 12+ Material EdgeEffect) on pull-top.
  const pull = byName(/^pull-top$/)[0];
  if (pull) {
    const tt = touchesIn(pull), ended = tt.findLast((x) => x.ph === 'up');
    const fs = framesIn(pull);
    const before = frames.findLast((f) => f.t < pull.t0 && f.t >= from - 0.5) ?? fs[0];
    const fromTop = !before || before.oy <= (before.minY ?? 0) + 1;
    const hasNode = fs.some((f) => f.node);
    const maxStretch = fs.length ? Math.max(...fs.map((f) => f.st ?? 0)) : 0;
    const after = ended ? fs.filter((f) => f.t >= ended.t) : [];
    const back = after.findIndex((f, i) => after.slice(i).every((x) => (x.st ?? 0) < 0.001));
    const settleS = ended && back >= 0 && maxStretch >= 0.01 ? round(after[back].t - ended.t, 2) : null;
    const judgeable = Boolean(hello.stretchSupported && fromTop && hasNode);
    out.edgeStretch = {
      maxStretch: round(maxStretch, 3),
      settleS,
      supported: Boolean(hello.stretchSupported),
      node: hasNode,
      verdict: !judgeable
        ? { stretch: 'n/a', settle: 'n/a' }
        : { stretch: maxStretch >= 0.01 ? 'ok' : 'bad', settle: band(settleS, ...T.settle) },
    };
  }

  // Tap while decelerating: stops the fling without activating a row.
  const tap = byName(/^tap-decelerating$/)[0];
  if (tap) {
    const tt = touchesIn(tap), began = tt.find((x) => x.ph === 'down');
    const pre = stepsIn(tap.t0 - 0.12, began?.t ?? tap.t1);
    const beforeV = pre.at(-1)?.v ?? null;
    const touched = pre.at(-1)?.f;
    const fs = began ? framesIn(tap, began.t, tap.until) : [];
    const travelDp = fs.length ? round(Math.abs(fs.at(-1).oy - fs[0].oy)) : null;
    const activated = meta.listStillShown === false;
    const pastEnd = Boolean(touched && !inside(touched));
    const stop = !began || pastEnd || Math.abs(beforeV ?? 0) < 100
      ? 'n/a'
      : activated ? 'bad' : travelDp < 5 ? 'ok' : travelDp < 50 ? 'tell' : 'bad';
    out.tapToStop = { beforeV: round(beforeV, 0), travelDp, activated, pastEnd, verdict: { stop } };
  }

  const list = meta.list
    ? { cls: meta.list.cls, testId: meta.list.testId ?? null, contentHeight: meta.list.contentHeight, viewportHeight: meta.list.frame?.[3] ?? null }
    : null;
  return {
    platform: 'android',
    app: meta.app,
    device: { model: hello.model ?? 'Android', api: hello.api ?? null, fps },
    verdict: 'probed',
    list,
    ...out,
    ...(meta.work ? { work: meta.work } : {}),
    ...(meta.frameHealth ? { frameHealth: meta.frameHealth } : {}),
  };
}

const OWN = (evidence) => `Exact's own: report it${evidence ? ` with ${evidence}` : ''}`;
const ROWS = 'make the rows lighter (fewer nodes, images at the size they show, no shadow, blur or filter on each row)';
const at = (r) => {
  const g = [...new Set((r.smooth.hitchAt ?? []).map((h) => h.gesture))];
  return g.length ? ` (during ${g.join(', ')})` : '';
};

function workCause(r) {
  const sc = r.work?.scrollCommits ?? 0;
  if (sc > 0) return `a scroll= handler committed state ${sc} time${sc === 1 ? '' : 's'} while the list moved: avoid state writes on every scroll event`;
  return null;
}

const VERDICTS = [
  ['hitch ratio (ms/s)', (r) => r.smooth.hitchRatio, (r) => r.smooth.verdict.hitch, '0',
    (r, e) => workCause(r) ?? `frames missed their Android deadline while the list moved${at(r)}: ${ROWS}. Where each row is light, it is ${OWN(e)}`],
  ['longest frame (ms)', (r) => r.smooth.longestFrameMs, (r) => r.smooth.verdict.stall, (r) => String(r.smooth.periodMs ?? 16.7),
    (r, e) => {
      const worst = [...(r.smooth.hitchAt ?? [])].sort((a, b) => b.ms - a.ms)[0];
      const detail = worst?.mainMs != null ? ` (UI ${worst.mainMs} ms, RenderThread ${worst.rtMs ?? 0} ms)` : '';
      return `a frame of ${r.smooth.longestFrameMs} ms${worst ? ` during ${worst.gesture}${detail}` : ''}: ${workCause(r) ?? `a row costly the first time it shows; ${ROWS}. Where they are light, it is ${OWN(e)}`}`;
    }],
  ['UI thread p95 (ms/frame)', (r) => r.smooth.mainP95Ms, (r) => r.smooth.verdict.main, (r) => String(round((r.smooth.periodMs ?? 16.7) * 0.25, 1)),
    (r, e) => `UI-thread layout and drawing take most of each frame while the list moves; ${ROWS}. Where they are light, it is ${OWN(e)}`],
  ['tracking ratio', (r) => r.tracking?.ratio, (r) => r.tracking?.verdict.ratio, '1.000',
    (r, e) => `the content ${r.tracking.ratio < 1 ? 'trails' : 'outruns'} the finger: a scroll= handler that moves content as the list scrolls does this; without one it is ${OWN(e)}`],
  ['touch-to-content lag (frames)', (r) => r.tracking?.lagFrames, (r) => r.tracking?.verdict.lag, '0–1',
    (r, e) => `the content follows the finger ${r.tracking.lagFrames} frames late: a scroll= handler that sets state each frame, or rows heavy enough to hold the UI thread, does this; without either it is ${OWN(e)}`],
  ['fling glide', (r) => r.momentum?.glided, (r) => r.momentum?.verdict.glide, 'all',
    (r, e) => `a fast fling did not glide after lift: a gesture or scroll= handler may be intercepting or resetting the scroll offset; without one it is ${OWN(e)}`],
  ['flings that drop a frame at the lift', (r) => (r.momentum.lifts ? `${r.momentum.liftDrops}/${r.momentum.lifts}` : null), (r) => r.momentum.verdict.lift, '0',
    (r, e) => `the list stalls a frame as the finger lifts${r.momentum.liftMainMs != null ? ` (UI thread ${r.momentum.liftMainMs} ms)` : ''}: ${OWN(e)}`],
  ['offset jumps while decelerating', (r) => r.momentum.jumps, (r) => r.momentum.verdict.jumps, '0',
    (r, e) => `the gliding list stalled or jumped ${r.momentum.jumps} times during OverScroller deceleration: a frame the UI thread missed (heavy rows), or a row that resizes once it shows (an image without width and height or aspect-ratio); otherwise ${OWN(e)}`],
  ['edge stretch (Material EdgeEffect)', (r) => r.edgeStretch?.maxStretch, (r) => r.edgeStretch?.verdict.stretch, '> 0.01',
    (r, e) => `pulled past its top, the list did not stretch as Android 12+ lists do: overscroll-behavior none or contain turns stretch off; without one it is ${OWN(e)}`],
  ['edge stretch settle (s)', (r) => r.edgeStretch?.settleS, (r) => r.edgeStretch?.verdict.settle, '0.2–0.8',
    (r, e) => `released past its top, the Material stretch takes ${r.edgeStretch.settleS ?? 'too long'} s to settle: ${OWN(e)}`],
  ['tap while decelerating: travel (dp)', (r) => (r.tapToStop?.pastEnd ? 'past the end' : r.tapToStop?.activated ? 'activated' : r.tapToStop?.travelDp), (r) => r.tapToStop?.verdict.stop, '0',
    (r, e) => (r.tapToStop.activated
      ? `a tap that stopped the gliding list also activated what it landed on, where Android only stops the list: a row acting on pointerdown does this (act on press=); without one it is ${OWN(e)}`
      : `the list kept moving ${r.tapToStop.travelDp} dp after a finger landed on it: ${OWN(e)}`)],
];

const UNITS = new Set(['ms/s', 'ms', 'ms/frame', 'frames', 'dp', 's']);

export const TIMING = new Set([
  'hitch ratio', 'longest frame', 'UI thread p95',
  'flings that drop a frame at the lift', 'offset jumps while decelerating', 'touch-to-content lag',
]);

function ownerOf(r, metric) {
  switch (metric) {
    case 'flings that drop a frame at the lift':
    case 'edge stretch settle':
      return 'exact';
    case 'tap while decelerating: travel':
      return r.tapToStop?.activated ? 'either' : 'exact';
    case 'hitch ratio':
    case 'longest frame':
    case 'UI thread p95':
    case 'touch-to-content lag':
      return (r.work?.scrollCommits ?? 0) > 0 ? 'app' : 'either';
    default:
      return 'either';
  }
}

export function findings(r, evidence = null, { timing = true } = {}) {
  if (r.verdict !== 'probed') return [];
  return VERDICTS
    .filter(([, , verdict]) => ['tell', 'bad'].includes(verdict(r)))
    .map(([label, value, verdict, refVal, remedy]) => {
      const unit = label.match(/\(([^;)]+)/)?.[1], metric = label.replace(/ \(.*\)$/, '');
      const android = typeof refVal === 'function' ? refVal(r) : refVal;
      return {
        metric,
        unit: UNITS.has(unit) ? unit : '',
        verdict: verdict(r),
        value: value(r),
        android,
        reference: 'Android',
        remedy: remedy(r, evidence),
        owner: ownerOf(r, metric),
      };
    })
    .filter((f) => timing || !TIMING.has(f.metric));
}

export function summary(r) {
  if (r.verdict !== 'probed') return '';
  return [
    r.smooth.hitchRatio != null && `hitches ${r.smooth.hitchRatio} ms/s`,
    r.smooth.longestFrameMs != null && `longest frame ${r.smooth.longestFrameMs} ms`,
    r.smooth.mainP95Ms != null && `UI thread p95 ${r.smooth.mainP95Ms} ms`,
    r.momentum.lifts && `${r.momentum.liftDrops}/${r.momentum.lifts} lifts dropped a frame`,
  ].filter(Boolean).join(', ');
}

export function report(r) {
  if (r.verdict !== 'probed') return `${r.app}: ${r.verdict}\n`;
  const lines = [
    `${r.app}: ${r.list?.cls ?? 'ScrollView'} (${r.device?.model ?? 'Android'} API ${r.device?.api ?? '?'}), ${r.smooth.fps} Hz, ${r.smooth.motionS} s of motion (${r.smooth.source})`,
  ];
  for (const [name, value, verdict] of VERDICTS) {
    lines.push(`  ${(verdict(r) ?? 'n/a').padEnd(5)} ${name.padEnd(38)} ${value(r) ?? '–'}`);
  }
  const counts = VERDICTS.map(([, , v]) => v(r)).reduce((m, v) => ({ ...m, [v]: (m[v] ?? 0) + 1 }), {});
  lines.push(`  ${counts.ok ?? 0} ok, ${counts.tell ?? 0} tell, ${counts.bad ?? 0} bad`);
  if (r.work) {
    lines.push(`  work during probe: ${r.work.created} rows created, ${r.work.scrollDispatched} scroll dispatched (${r.work.scrollCommits} committed)`);
  }
  return `${lines.join('\n')}\n`;
}

if (import.meta.main) {
  const dirs = process.argv.slice(2);
  if (!dirs.length) { console.error('usage: bun host/android/feel/analyze.mjs DIR'); process.exit(2); }
  for (const d of dirs) {
    const trace = JSON.parse(readFileSync(resolve(d, 'trace.json'), 'utf8'));
    const meta = JSON.parse(readFileSync(resolve(d, 'gestures.json'), 'utf8'));
    const r = analyze(trace, meta);
    writeFileSync(resolve(d, 'feel.json'), JSON.stringify(r, null, 1));
    writeFileSync(resolve(d, 'feel.txt'), report(r));
    process.stdout.write(report(r));
  }
}
