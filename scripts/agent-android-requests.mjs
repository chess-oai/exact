// What the reader carrier does with a driver's request beside relaying it to the app (`agent-android.mjs`'s `relay`).

import { statSync } from 'node:fs';
import { basename, dirname } from 'node:path';

/** Each of a drop's files (`tap <target> drop <path…>`, LLP 1094.001 D6), this Mac's, to a folder of its own under
 * [base] on the device, where the app reads it: the request as the app is to get it, and each push as
 * `[local, remote]`. An enter's files are not read, so they stay where they are. */
export function dropPushes(request, base) {
  if (request?.op !== 'tap' || !Array.isArray(request.drop) || !request.drop.length) return { request, pushes: [] };
  const pushes = request.drop.map((path, i) => [path, `${base}/${dropPushes.next++}-${i}/${basename(path)}`]);
  // The drop names its files by their copies, and by the paths it was written with as `heldAs`, which the reader compares
  // with a drag a `dragenter` holds there, so that releasing that drag starts no other (LLP 1094.000 D18)
  return { request: { ...request, drop: pushes.map(([, remote]) => remote), heldAs: request.drop }, pushes };
}
dropPushes.next = 0;

/** Puts [request]'s files on the device through [sh] (adb's words, a `spawnSync` result back): the request naming
 * them there, none when it names no file, or an error that names what could not be put there. A folder is refused,
 * since Android's drops take files alone (LLP 1094.001 D5). */
export function pushDrops(request, base, sh) {
  const { request: moved, pushes } = dropPushes(request, base);
  const failed = (r) => r.status !== 0 && (r.stderr || r.stdout || r.error?.message || `exit ${r.status}`).trim();
  for (const [local] of pushes) {
    let stat;
    try { stat = statSync(local); } catch (e) { return { error: `the drop's file ${local} could not be read: ${e.message}` }; }
    if (!stat.isFile()) return { error: `${local} is ${stat.isDirectory() ? 'a folder' : 'no file'}: a drop on Android takes files alone` };
  }
  for (const [local, remote] of pushes) {
    const why = failed(sh('shell', 'mkdir', '-p', `'${dirname(remote)}'`)) || failed(sh('push', local, remote));
    if (why) return { error: `the drop's file ${local} could not be put on the device: ${why}` };
  }
  if (!pushes.length) return {};
  const why = failed(sh('shell', 'chmod', '-R', 'a+rX', `'${base}'`));
  if (why) return { error: `the drop's files could not be made readable on the device: ${why}` };
  return { request: moved };
}

/** The app's reply to [request], after the wait the app asks of a held contact. */
export async function readerReply(request, ask, wait = Bun.sleep, sh) {
  let reply = await ask();
  if (request?.op === 'tap' && sh) {
    for (let edge = 0; edge < 3; edge++) {
      const {moduleMotion, display, x, y} = JSON.parse(reply);
      if (!moduleMotion) break;
      if (!['DOWN', 'MOVE', 'UP', 'CANCEL'].includes(moduleMotion) || !Number.isSafeInteger(display)
          || display < 0 || !Number.isFinite(x) || !Number.isFinite(y)) throw new Error('invalid Android touch coordinates or action');
      const result = sh('shell', 'input', 'touchscreen', '-d', String(display), 'motionevent', moduleMotion, String(x), String(y));
      const error = result.status === 0 ? '' : (result.stderr || result.stdout || 'Android input failed').trim();
      reply = await ask(JSON.stringify({op:'moduleMotion', error}));
    }
  }
  if (request?.op === 'tap' && request.phase === 'hold') {
    // The host owns this decision, including while a capture borrows a seekable drive's clock.
    const { waitMs } = JSON.parse(reply);
    if (waitMs > 0) await wait(waitMs);
  }
  return reply;
}

/** What a finished adb command said: both streams, as adb prints a failure on either, and a spawn error. */
export const adbOutput = r => [r.stderr, r.stdout, r.error?.message].filter(s => s?.trim()).join('\n');

/** Format an `adb install` failure of the app `id`, adding a hint for the rejections that have a known way past. */
export function adbInstallError(output, what = 'adb install', id = '<package>') {
  const detail = (output || '').trim();
  const hint = /INSTALL_FAILED_USER_RESTRICTED/.test(detail)
    ? '\nHint: enable Developer Options -> "Install via USB" (MIUI/HyperOS) and accept the on-device install prompt.'
    : /INSTALL_FAILED_VERSION_DOWNGRADE/.test(detail)
      ? '\nHint: the device holds this app with a higher versionCode than this build\'s EXACT_BUILD_NUMBER (1 by default).'
        + ` Build again with a higher EXACT_BUILD_NUMBER, or remove the installed app first with adb uninstall ${id}, which deletes its data.`
      : '';
  return `${what}: ${detail}${hint}`;
}

/** Build the APK reader's screenshot reply with logical viewport `w`/`h` and full-window `capture` geometry so `sample` and `compareBox` map viewport coordinates onto the device screencap even when the keyboard shrinks the page or system bars inset it. */
export async function readerScreenshotReply(path, shot, ask) {
  const tags = JSON.parse(await ask('{"op":"tags"}'));
  if (shot.status !== 0) return { error: `screencap: ${(shot.stderr || shot.stdout || '').trim()}` };
  const layout = JSON.parse(await ask('{"op":"layout"}'));
  const w = layout?.viewport?.w, h = layout?.viewport?.h;
  const c = layout?.capture;
  const capture = c && typeof c === 'object' && Number.isFinite(c.x) && Number.isFinite(c.y) && c.w > 0 && c.h > 0
    ? { x: c.x, y: c.y, w: c.w, h: c.h } : null;
  return {
    screenshot: path,
    device: true,
    ...(w > 0 && h > 0 ? { w, h } : {}),
    ...(capture ? { capture } : {}),
    ...tags,
  };
}

/** Carry the reader protocol over a connected device `socket` until `quit`, stdin EOF, or socket close.
 * Dispatches replies through `say` without blocking the next request on stdout drain; `done` frees device
 * resources when shutdown is decided and waits for pending writes before exiting. Once `socket` closes,
 * later stdin input cannot alter the shutdown already pending at close time. */
export async function relaySession({
  socket,
  storedSeed,
  drops,
  sh,
  quote,
  say,
  done,
  onReady,
  settleMs,
  sleep = Bun.sleep,
}) {
  const waiting = [], ready = [], queue = [];
  let rest = '', pending = '', sawReady = false, closed = false, eof = false, finished = false, wake = null;
  const finish = (code) => {
    if (finished) return;
    finished = true;
    wake?.();
    try { done(code); }
    catch (error) { finished = false; throw error; }
    socket.destroy();
  };
  const enqueue = (chunk) => {
    const lines = (pending + chunk).split('\n');
    pending = lines.pop();
    for (const line of lines) if (line.trim()) queue.push(line);
    wake?.();
  };
  const push = (chunk) => { if (!closed && !finished) enqueue(chunk); };
  const endInput = () => { if (!closed && !finished) { eof = true; wake?.(); } };
  const endSocket = () => {
    if (closed) return;
    closed = true;
    wake?.();
    if (!sawReady) return finish(1);
    // Let microtasks from a back-to-back `data` + `close` finish any answered reply and already-queued shutdown.
    setImmediate(() => { if (!finished) finish(1); });
  };
  socket.setEncoding('utf8');
  socket.on('data', (chunk) => {
    if (finished) return;
    const lines = (rest + chunk).split('\n');
    rest = lines.pop();
    if (lines.length && !sawReady) {
      sawReady = true;
      enqueue(onReady(push, endInput));
    }
    for (const line of lines) (waiting.shift() ?? ((x) => ready.push(x)))(line);
  });
  socket.on('close', endSocket);
  socket.on('error', endSocket);
  if (socket.destroyed) return finish(1);
  const answer = () => (ready.length ? Promise.resolve(ready.shift()) : new Promise((r) => waiting.push(r)));
  const ask = (next) => {
    if (finished || closed) { finish(1); return new Promise(() => {}); }
    socket.write(`${next}\n`);
    return answer();
  };
  if (storedSeed) socket.write(`${JSON.stringify({ op: 'seed', stored: storedSeed })}\n`);
  if (finished) return;
  const readyLine = await answer(); // the app's `ready`
  if (finished) return;
  say(readyLine);
  for (;;) {
    while (!queue.length) {
      if (finished) return;
      if (eof) return finish(0);
      if (closed) return finish(1);
      await new Promise((r) => { wake = () => { wake = null; r(); }; });
    }
    if (finished) return;
    let line = queue.shift(), req = null;
    try { req = JSON.parse(line); } catch {}
    if (req?.op === 'quit') return finish(0);
    if (req?.op === 'screenshot' && req.film) {
      say(JSON.stringify({ error: 'the reader carrier films nothing: its picture is a screencap of the device' }));
      continue;
    }
    if (closed) return finish(1);
    const dropped = pushDrops(req, drops, sh);
    if (dropped.error) { say(JSON.stringify(dropped)); continue; }
    if (dropped.request) line = JSON.stringify(dropped.request);
    if (req?.op !== 'screenshot') {
      const reply = await readerReply(req, (next = line) => ask(next), sleep, sh);
      if (finished) return;
      say(reply);
      continue;
    }
    await new Promise((r) => setTimeout(r, settleMs));
    if (finished) return;
    if (closed) return finish(1);
    const shot = sh('shell', `screencap -p ${quote(req.path)}`);
    const reply = await readerScreenshotReply(req.path, shot, ask);
    if (finished) return;
    say(JSON.stringify(reply));
  }
}
