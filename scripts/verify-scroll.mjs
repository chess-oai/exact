// Scrolling probe orchestration, cache keys, and report formatting for `verify ios` and `verify android`.
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { availableParallelism, loadavg } from 'node:os';
import { relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findings as appleFeelFindings, summary as appleFeelSummary } from '../host/apple/feel/analyze.mjs';
import { findings as androidFeelFindings, summary as androidFeelSummary } from '../host/android/feel/analyze.mjs';
import { serverModules } from './app-imports.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const digest = (value) => createHash('sha256').update(value).digest('hex');
const fileDigest = (path) => { try { return digest(readFileSync(path)); } catch { return null; } };
const secs = (ms) => `${(ms / 1000).toFixed(1)} s`;
const firstLine = (text) => String(text ?? '').split('\n').find((l) => l.trim())?.trim() ?? '';
const plural = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** What the iOS probe is: its recorder, gestures and analysis, and the touch runner that plays them. */
const IOS_PROBE = ['host/apple/feel/feel.m', 'host/apple/feel/probe.mjs', 'host/apple/feel/analyze.mjs', 'host/apple/touches.mjs'];
/** What the Android probe is: its gestures and analysis (the in-process recorder lives in the APK itself). */
const ANDROID_PROBE = ['host/android/feel/probe.mjs', 'host/android/feel/analyze.mjs'];

const feelApiFor = (result) => (result?.platform === 'android'
  ? { findings: androidFeelFindings, summary: androidFeelSummary, ref: 'Android', refField: 'android' }
  : { findings: appleFeelFindings, summary: appleFeelSummary, ref: 'UIKit', refField: 'uikit' });

/** Whether the screen `s` shows lays content out well beyond its height, below it or above (a chat opens at its
 * end), or exposes a vertical scroll container whose range exceeds `0.5 * h + 100` (a virtualized List): the feel
 * probe's own test (`pickList`, 1.5 × height + 100), so a screen that cannot hold a long list costs no probe. */
export async function tallContent(s) {
  const l = await s.layout().catch(() => null), h = l?.viewport?.h ?? l?.screen?.h;
  if (!h) return true;
  const nodes = l.nodes ?? [];
  if (nodes.some((n) => Number.isFinite(n.ry) && Number.isFinite(n.h) && n.h >= 200 && n.ry > n.h * 0.5 + 100)) return true;
  const boxes = nodes.filter((n) => Number.isFinite(n.y + n.h) && n.h > 0);
  return boxes.length > 0 && Math.max(...boxes.map((n) => n.y + n.h)) - Math.min(...boxes.map((n) => n.y)) > h * 1.5 + 100;
}

/** Whether a probe's timing can be judged: on a simulator or emulator, the 1-minute load average must stay within
 * the machine's cores; on a physical USB Android device, host CPU load does not take the phone's frames. */
export const timingJudged = (load) => !load || load.device === 'physical' || load.avg <= load.cores;

/** `--json`'s `scrolling`: the verdict, the metrics found a tell or a bad with reference values, remedies and owner,
 * the load it ran under, where feel.json is, and when it was measured if reused. */
export function scrollingOut(sc) {
  if (sc.error) return { error: sc.error, ms: sc.ms };
  const api = feelApiFor(sc.result);
  return {
    ms: sc.ms,
    verdict: sc.result.verdict,
    list: sc.result.list ?? null,
    summary: api.summary(sc.result),
    findings: api.findings(sc.result, null, { timing: timingJudged(sc.load) }),
    ...(sc.load ? { load: { ...sc.load, timingJudged: timingJudged(sc.load) } } : {}),
    feel: resolve(sc.out, 'feel.json'),
    ...(sc.reused ? { reused: new Date(sc.reused).toISOString() } : {}),
  };
}

/** What can change how the first screen's list scrolls on iOS, as one digest, or null when it cannot be told. */
export async function scrollKey(app, { udid, server = null } = {}) {
  const [{ nativeBuild, planOverride, planSource }, { appleArtifacts }] = await Promise.all([import('./agent-build.mjs'), import('../host/apple/build.mjs')]);
  const receipt = resolve(appleArtifacts(app, { destination: 'ios-simulator' }).bundle, 'receipt.json'), built = fileDigest(receipt);
  if (!built || !udid) return null;
  const state = nativeBuild('ios', app, { hashed: built });
  if (state.missing || state.changed.some((path) => !planSource(path, app))) return null;
  const override = state.changed.length ? planOverride('ios', app, state) : null;
  if (state.changed.length && !override) return null;
  const served = server ? [...serverModules(app.dir, server.entry)].sort().map((p) => [p, fileDigest(resolve(app.dir, p))]) : null;
  return digest(JSON.stringify({ built, plan: override && fileDigest(resolve(override.dir, 'override.json')), served, udid,
    probe: IOS_PROBE.map((p) => fileDigest(resolve(ROOT, p))) }));
}

/** What can change how the first screen's list scrolls on Android: the APK's bytes, owned server modules, the
 * connected device's serial, and the probe's own scripts. */
export async function androidScrollKey(app, { serial, server = null, apkPath = null } = {}) {
  if (!serial) return null;
  const { androidBinary } = await import('./agent-android.mjs');
  const apk = apkPath ?? process.env.EXACT_ANDROID_BIN ?? androidBinary(app, undefined, true);
  const built = fileDigest(apk);
  if (!built) return null;
  const served = server ? [...serverModules(app.dir, server.entry)].sort().map((p) => [p, fileDigest(resolve(app.dir, p))]) : null;
  return digest(JSON.stringify({ built, served, serial, probe: ANDROID_PROBE.map((p) => fileDigest(resolve(ROOT, p))) }));
}

/** Whether the measurement `last` (`{ key, load }`) stands for this run, whose key is `key` and whose load is `now`:
 * the same key, and timing judged then or not judgeable now either. */
export const reusable = (last, key, now) => !!key && last?.key === key && (timingJudged(last.load) || !timingJudged(now));

/** How long ago `at` was, in a few words. */
export const ago = (at, now = Date.now()) => {
  const min = (now - at) / 60_000;
  return min < 1 ? 'under a minute ago' : min < 90 ? `${Math.round(min)} min ago` : `${Math.round(min / 60)} h ago`;
};

/** How the first screen's list scrolls on iOS against UIKit (host/apple/feel). */
export async function scrollingIos(app, shots, { key = null, force = false } = {}) {
  const started = Date.now(), out = resolve(shots, 'ios-feel'), tracePath = resolve(out, 'trace.jsonl'), kept = resolve(out, 'measured.json');
  const load0 = loadavg()[0];
  if (!force) {
    try {
      const last = JSON.parse(readFileSync(kept, 'utf8'));
      if (reusable(last, key, { avg: load0, cores: availableParallelism() })) {
        return { ms: last.ms, out, result: JSON.parse(readFileSync(resolve(out, 'feel.json'), 'utf8')), load: last.load, reused: last.at };
      }
    } catch {}
  }
  try {
    const [{ open }, feel] = await Promise.all([import('./agent.mjs'), import('../host/apple/feel/probe.mjs')]);
    rmSync(out, { recursive: true, force: true });
    mkdirSync(out, { recursive: true });
    writeFileSync(tracePath, '');
    const s = await open({ host: 'ios', app: app.selector, storage: 'verify', env: { EXACT_AGENT_STORAGE_FRESH: '1', EXACT_STORE: 'memory', ...feel.recorderEnv(tracePath) }, chrome: 'platform', timing: 'platform', touch: 'drag' });
    let played;
    try {
      await Bun.sleep(2500);
      played = await feel.play({ touches: s.carrier.touches, tracePath, script: 'short' });
    } finally { await s.close(); }
    const load = { avg: Math.round(Math.max(load0, loadavg()[0]) * 10) / 10, cores: availableParallelism() };
    const result = feel.finish(out, app.id, played, s.carrier.udid), ms = Date.now() - started;
    if (key) writeFileSync(kept, JSON.stringify({ key, at: Date.now(), ms, load }) + '\n');
    return { ms, out, result, load };
  } catch (e) { return { ms: Date.now() - started, error: e.message }; }
}

/** How the first screen's list scrolls on Android against Android/Material expectations (host/android/feel). */
export async function scrollingAndroid(app, shots, { key = null, force = false, serial = null, appServerUrl } = {}) {
  const started = Date.now(), out = resolve(shots, 'android-feel'), kept = resolve(out, 'measured.json');
  const emulator = typeof serial === 'string' && serial.startsWith('emulator-');
  const load0 = loadavg()[0], cores = availableParallelism();
  const nowLoad = emulator ? { avg: load0, cores, device: 'emulator' } : { avg: load0, cores, device: 'physical' };
  if (!force) {
    try {
      const last = JSON.parse(readFileSync(kept, 'utf8'));
      if (reusable(last, key, nowLoad)) {
        return { ms: last.ms, out, result: JSON.parse(readFileSync(resolve(out, 'feel.json'), 'utf8')), load: last.load, reused: last.at };
      }
    } catch {}
  }
  try {
    const [{ open }, feel] = await Promise.all([import('./agent.mjs'), import('../host/android/feel/probe.mjs')]);
    rmSync(out, { recursive: true, force: true });
    mkdirSync(out, { recursive: true });
    const s = await open({
      host: 'android',
      app: app.selector,
      storage: 'verify',
      appServerUrl,
      timing: 'platform',
      env: { EXACT_AGENT: 'live', EXACT_AGENT_STORAGE_FRESH: '1', EXACT_STORE: 'memory' },
    });
    const usedSerial = s.carrier?.serial ?? serial;
    let played;
    try {
      await Bun.sleep(1500);
      played = await feel.play({ session: s, serial: usedSerial });
    } finally { await s.close(); }
    const isEmu = typeof usedSerial === 'string' && usedSerial.startsWith('emulator-');
    const load = { avg: Math.round(Math.max(load0, loadavg()[0]) * 10) / 10, cores, device: isEmu ? 'emulator' : 'physical' };
    const result = feel.finish(out, app.id, played, usedSerial), ms = Date.now() - started;
    if (key) writeFileSync(kept, JSON.stringify({ key, at: Date.now(), ms, load }) + '\n');
    return { ms, out, result, load };
  } catch (e) { return { ms: Date.now() - started, error: e.message }; }
}

/** Format `report()`'s scrolling section for either iOS (UIKit) or Android (Android). */
export function scrollingReport(scrolled, cwd) {
  if (!scrolled) return { lines: [], full: [], count: 0 };
  if (scrolled.error) return { lines: [`scrolling: could not measure: ${firstLine(scrolled.error)}`], full: [], count: 0 };
  if (scrolled.result?.verdict !== 'probed') return { lines: [], full: [], count: 0 };
  const r = scrolled.result, place = relative(cwd, scrolled.out), timing = timingJudged(scrolled.load);
  const api = feelApiFor(r);
  const all = api.findings(r, null, { timing });
  const found = all.filter((f) => !f.unsure && f.owner !== 'exact');
  const own = all.filter((f) => !f.unsure && f.owner === 'exact');
  const said = `${secs(scrolled.ms)} of real touches on the first screen's list, ${r.list?.cls?.split('.').at(-1) ?? 'a scroll view'}${scrolled.reused ? `, measured ${ago(scrolled.reused)} on this build (--rescroll measures again)` : ''}`;
  const value = (f) => {
    const u = f.unit ? ` ${f.unit}` : '';
    const refVal = f[api.refField] ?? f.uikit ?? f.android;
    return `${f.metric} ${f.value}${u} (${f.verdict}; ${api.ref} ${refVal}${u})`;
  };
  const line = (f) => `scrolling ${value(f)}: ${f.remedy}`;
  const notes = all.filter((f) => f.unsure).map((f) => `  note, not counted (the probe also reads plain regions as blank): ${line(f)}`);
  const busy = timing ? [] : [`  the machine is busy (load ${scrolled.load.avg} on ${scrolled.load.cores} cores): timing not judged; physics only`];
  const exacts = own.length ? [`  Exact's own (not yours to fix; nothing in your app changes them): ${own.map(value).join('; ')}; report with ${place}/feel.json`] : [];
  if (!found.length) {
    return {
      lines: [`scrolling: ${own.length ? 'nothing for the app to fix' : `like ${api.ref}`} (${api.summary(r)}; ${said})`, ...busy, ...exacts, ...notes],
      full: [],
      count: 0,
    };
  }
  const lines = found.map((f) => `  ${line(f)}`);
  const head = `scrolling: ${plural(found.length, 'finding')} against ${api.ref} (${said}); each says whose it is`;
  return {
    lines: [head, ...busy, ...lines, ...exacts, ...notes, `  the numbers: ${place}/feel.txt`],
    full: [head, ...lines],
    count: found.length,
  };
}
