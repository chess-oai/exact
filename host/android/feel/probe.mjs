// Android scroll-feel probe (mirroring host/apple/feel/probe.mjs): plays a fixed
// script of real Android touches (`adb shell input touchscreen swipe/tap`) on the
// largest scrollable list of a live reader session while `ScrollFeel.kt` records
// Choreographer frames, Window FrameMetrics, and touches on the device's own clock.
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { androidAdb } from '../../../scripts/android-abi.mjs';
import { perfDelta } from '../../../scripts/agent-inspect.mjs';
import { analyze, pickList, report } from './analyze.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Run an Android `input touchscreen` command against the session's exact device serial. */
function injectInput(serial, displayId, args, env = process.env) {
  if (!serial) throw new Error('adb input: missing Android device serial');
  const tool = androidAdb(env);
  const full = ['-s', serial, 'shell', 'input', 'touchscreen', ...(displayId > 0 ? ['-d', String(displayId)] : []), ...args.map(String)];
  const r = spawnSync(tool, full, { encoding: 'utf8', timeout: 15_000 });
  if (r.status !== 0) {
    throw new Error(`adb input ${args[0]}: ${(r.stderr || r.stdout || r.error?.message || `exit ${r.status}`).trim()}`);
  }
}

/** Summarise plan-site creation and scroll-handler work between two `perf` snapshots. */
export function workBetween(before, after) {
  if (!before || !after) return null;
  let delta;
  try { delta = perfDelta(before, after, { partial: true }); } catch { return null; }
  const created = (delta.sites ?? []).reduce((n, s) => n + (s.created ?? 0), 0);
  const scrollHandlers = (delta.handlers ?? []).filter((h) => /scroll/i.test(h.event ?? ''));
  const scrollDispatched = scrollHandlers.reduce((n, h) => n + (h.dispatched ?? 0), 0);
  const scrollCommits = scrollHandlers.reduce((n, h) => n + (h.committed ?? 0), 0);
  return { created, scrollDispatched, scrollCommits };
}

/** Play the Android scroll-feel gesture script on an open live Android reader session `s`.
 * Returns `{ gestures, list, trace, work, frameHealth, listStillShown }` (with `list: null`
 * when no shown vertical scroll container qualifies). */
export async function play({ session, serial, inject = injectInput }) {
  const feel = async (req) => {
    const r = await session.op({ op: 'feel', ...req });
    if (r?.error) throw new Error(r.error);
    return r;
  };
  // Poll up to 3 s for initial real-time data/layout to populate a tall list.
  let layout = null, tree = null, list = null;
  for (let attempt = 0; attempt < 10; attempt++) {
    layout = await session.layout().catch(() => null);
    tree = await session.tree().catch(() => null);
    list = pickList(layout, tree);
    if (list) break;
    await sleep(300);
  }
  if (!list) return { gestures: [], list: null, trace: null, work: null, frameHealth: null, listStillShown: false };

  const info = await feel({ action: 'info' });
  const hello = info.hello ?? {};
  const density = hello.density > 0 ? hello.density : 1;
  const displayId = hello.displayId ?? 0;
  const [vx, vy] = hello.viewOnScreen ?? [0, 0];
  const [fx, fy, fw, fh] = list.frame;
  const xPx = Math.round(vx + (fx + fw / 2) * density);
  const margin = Math.min(80, fh * 0.15);
  const topPx = Math.round(vy + (fy + margin) * density);
  const botPx = Math.round(vy + (fy + fh - margin) * density);
  const midPx = Math.round((topPx + botPx) / 2);
  const spanPx = Math.max(100, botPx - topPx);
  const flingPx = Math.round(Math.min(400 * density, spanPx * 0.65));
  const atEnd = list.sy > 50 && list.sy >= list.ry - 1;

  const workBefore = await session.perf().catch(() => null);
  const healthBefore = {
    app: await session.op({ op: 'perf', frames: true, source: 'app' }).catch(() => null),
    window: await session.op({ op: 'perf', frames: true, source: 'window' }).catch(() => null),
  };

  await feel({ action: 'start', target: list.id, h: fh });
  const gestures = [];
  let listStillShown = true;
  let trace;
  try {
    const status = () => feel({ action: 'status' });
    const rest = async (cap = 4000, quiet = 350) => {
      const deadline = Date.now() + cap;
      await sleep(quiet);
      while (Date.now() < deadline) {
        const st = await status();
        if (st.mode === 0 && (st.stretchTop ?? 0) < 0.001 && (st.stretchBottom ?? 0) < 0.001 && (st.quietMs ?? 0) >= quiet) {
          return st;
        }
        await sleep(100);
      }
      return status();
    };
    const swipe = async (name, x1, y1, x2, y2, ms, extra = {}) => {
      const s0 = await status();
      inject(serial, displayId, ['swipe', x1, y1, x2, y2, ms]);
      const s1 = await status();
      const distDp = Math.hypot(x2 - x1, y2 - y1) / density;
      gestures.push({
        name,
        kind: 'swipe',
        t0: s0.t,
        t1: s1.t,
        durationMs: ms,
        askedDpPerS: Math.round(distDp / (ms / 1000)),
        ...extra,
      });
    };
    const onward = (name, ms) => (atEnd
      ? swipe(name, xPx, topPx, xPx, topPx + flingPx, ms, { direction: 'up' })
      : swipe(name, xPx, botPx, xPx, botPx - flingPx, ms, { direction: 'down' }));

    // 1. Slow drag: finger tracking ratio and touch-to-content lag.
    await (atEnd
      ? swipe('slow-drag', xPx, topPx, xPx, botPx, 1100, { direction: 'up' })
      : swipe('slow-drag', xPx, botPx, xPx, topPx, 1100, { direction: 'down' }));
    await rest();

    // 2. Fast and medium flings: OverScroller momentum, smoothness, and lift hand-off.
    await onward('fling-fast', 60);
    await rest();
    await onward('fling-medium', 110);
    await rest();

    // 3. Fling back to top so pull-top starts cleanly at oy == 0.
    for (let i = 0; i < 4; i++) {
      const st = await status();
      if (st.oy <= (st.minY ?? 0) + 1) break;
      await swipe(`fling-back-${i + 1}`, xPx, topPx, xPx, topPx + flingPx, 60, { direction: 'up' });
      await rest(3000, 300);
    }

    // 4. Material stretch overscroll at the top edge (Android 12+).
    const topState = await status();
    if (topState.oy <= (topState.minY ?? 0) + 1) {
      const pullLen = Math.round(Math.min(220 * density, spanPx * 0.5));
      await swipe('pull-top', xPx, topPx, xPx, topPx + pullLen, 500, { direction: 'up' });
      await rest();
    }

    // 5. Tap while decelerating: stops OverScroller immediately without activating a row.
    const beforeTap = await status();
    const tapDown = (beforeTap.maxY ?? 0) - beforeTap.oy > 150;
    const tapUp = beforeTap.oy - (beforeTap.minY ?? 0) > 150;
    if (tapDown || tapUp) {
      await (tapDown
        ? swipe('fling-for-tap', xPx, botPx, xPx, botPx - flingPx, 60, { direction: 'down' })
        : swipe('fling-for-tap', xPx, topPx, xPx, topPx + flingPx, 60, { direction: 'up' }));
      await sleep(160);
      const t0 = (await status()).t;
      inject(serial, displayId, ['tap', xPx, midPx]);
      const t1 = (await status()).t;
      gestures.push({ name: 'tap-decelerating', kind: 'tap', t0, t1 });
      await rest(2500, 350);
    }

    // Check whether the tap-to-stop stayed on the list (did not navigate away).
    const afterLayout = await session.layout().catch(() => null);
    listStillShown = Boolean((afterLayout?.nodes ?? []).some((n) => n.id === list.id && n.h >= 200));
  } finally {
    trace = await feel({ action: 'stop' }).catch(() => null);
  }

  const workAfter = await session.perf().catch(() => null);
  const healthAfter = {
    app: await session.op({ op: 'perf', frames: true, source: 'app' }).catch(() => null),
    window: await session.op({ op: 'perf', frames: true, source: 'window' }).catch(() => null),
  };
  return {
    gestures,
    list,
    trace,
    work: workBetween(workBefore, workAfter),
    frameHealth: { before: healthBefore, after: healthAfter },
    listStillShown,
  };
}

/** Write trace.json, gestures.json, feel.json, and feel.txt to `out`, returning the analyzed result. */
export function finish(out, app, played, serial) {
  const meta = {
    app,
    serial,
    list: played.list,
    gestures: played.gestures,
    work: played.work,
    frameHealth: played.frameHealth,
    listStillShown: played.listStillShown,
  };
  writeFileSync(resolve(out, 'gestures.json'), JSON.stringify(meta, null, 1));
  if (played.trace) writeFileSync(resolve(out, 'trace.json'), JSON.stringify(played.trace));
  const result = played.list && played.trace
    ? analyze(played.trace, meta)
    : { platform: 'android', app, verdict: 'no-scrollable-list' };
  writeFileSync(resolve(out, 'feel.json'), JSON.stringify(result, null, 1));
  const text = result.verdict === 'probed'
    ? report(result)
    : `${app}: no-scrollable-list (no shown scroll container whose content is meaningfully taller than its bounds)\n`;
  writeFileSync(resolve(out, 'feel.txt'), text);
  return result;
}
