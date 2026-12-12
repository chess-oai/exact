import { test, expect } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { adbInstallError, adbOutput, dropPushes, pushDrops, readerReply, readerScreenshotReply } from './agent-android-requests.mjs';
import { compareBox, samplePoints } from './agent-compare.mjs';
import { encodePng } from './png.mjs';

test('the Android carrier waits for the hold duration acknowledged by the host', async () => {
  const request = { op: 'tap', phase: 'hold', ms: 250 };
  const accepted = '{"phase":"hold","waitMs":250}';
  const waiting = Promise.withResolvers(), elapsed = Promise.withResolvers();
  let delivered = false;
  const reply = readerReply(request, () => accepted, ms => {
    waiting.resolve(ms);
    return elapsed.promise;
  }).then(line => { delivered = true; return line; });
  expect(await Promise.race([waiting.promise, reply])).toBe(250);
  await new Promise(resolve => setImmediate(resolve));
  expect(delivered).toBe(false);
  elapsed.resolve();
  expect(await reply).toBe(accepted);
  for (const line of ['{"phase":"hold","clock":250}', '{"error":"no contact is down"}']) {
    expect(await readerReply(request, () => line, () => { throw new Error('unexpected wait'); })).toBe(line);
  }
});

test('an Android module tap waits for the reader to acknowledge each injected edge', async () => {
  const replies = ['DOWN', 'UP'].map(moduleMotion => JSON.stringify({moduleMotion, display:2, x:30, y:42.5}));
  const result = '{"tapped":7,"delivery":"platform"}';
  replies.push(result);
  const edges = [], confirmations = [];
  const got = await readerReply({op:'tap'}, next => {
    if (next) confirmations.push(JSON.parse(next));
    return replies.shift();
  }, undefined, (...args) => { edges.push(args); return {status:0}; });
  expect(got).toBe(result);
  expect(edges).toEqual(['DOWN', 'UP'].map(action => ['shell','input','touchscreen','-d','2','motionevent',action,'30','42.5']));
  expect(confirmations).toEqual(Array(2).fill({op:'moduleMotion', error:''}));
});

test("a drop's files go to the device, each in a folder of its own, and the request names them there; an enter's stay", () => {
  const base = '/data/local/tmp/exact/app/drops-1';
  const { request, pushes } = dropPushes({ op: 'tap', id: 7, drop: ['/a/notes.pdf', '/b/notes.pdf'], text: 'Fuji' }, base);
  expect(pushes.map(([local]) => local)).toEqual(['/a/notes.pdf', '/b/notes.pdf']);
  expect(new Set(pushes.map(([, remote]) => remote.split('/').slice(0, -1).join('/'))).size).toBe(2);
  expect(request).toEqual({ op: 'tap', id: 7, drop: pushes.map(([, remote]) => remote), heldAs: ['/a/notes.pdf', '/b/notes.pdf'], text: 'Fuji' });
  expect(pushes.every(([, remote]) => remote.startsWith(`${base}/`) && remote.endsWith('/notes.pdf'))).toBe(true);
  for (const unchanged of [{ op: 'tap', id: 7, drop: [], text: 'Fuji' }, { op: 'tap', id: 7, dragenter: ['/a/notes.pdf'] }, { op: 'tap', id: 7, dragleave: true }, { op: 'tree' }])
    expect(dropPushes(unchanged, base)).toEqual({ request: unchanged, pushes: [] });
});

test("a folder, a failed push and a failed chmod are each refused by name, and no request goes on", () => {
  const folder = mkdtempSync(join(tmpdir(), 'exact-drop-folder-'));
  try {
    const sh = () => ({ status: 0 });
    expect(pushDrops({ op: 'tap', id: 7, drop: [folder] }, '/base', sh).error).toBe(`${folder} is a folder: a drop on Android takes files alone`);
  } finally { rmSync(folder, { recursive: true }); }
  expect(pushDrops({ op: 'tap', id: 7, drop: ['/no/such/file.pdf'] }, '/base', () => ({ status: 0 })).error)
    .toStartWith("the drop's file /no/such/file.pdf could not be read: ENOENT");
  const chmodFails = (...args) => (args[1] === 'chmod' ? { status: null, stderr: null, stdout: null, error: new Error('adb went away') } : { status: 0 });
  expect(pushDrops({ op: 'tap', id: 7, drop: [import.meta.path] }, '/base', chmodFails).error)
    .toBe("the drop's files could not be made readable on the device: adb went away");
});

test("a file that cannot be put on the device is named, and no request goes on", () => {
  const calls = [];
  const sh = (...args) => { calls.push(args); return args[0] === 'push' ? { status: 1, stderr: 'no space left on device' } : { status: 0 }; };
  expect(pushDrops({ op: 'tap', id: 7, drop: [import.meta.path] }, '/base', sh))
    .toEqual({ error: `the drop's file ${import.meta.path} could not be put on the device: no space left on device` });
  expect(calls.some(([verb]) => verb === 'chmod')).toBe(false);
  expect(pushDrops({ op: 'tree' }, '/base', sh)).toEqual({});
});

test('readerScreenshotReply attaches logical viewport w/h from layout alongside tags', async () => {
  const asked = [];
  const ask = (line) => {
    asked.push(line);
    if (line === '{"op":"tags"}') return '{"epoch":2,"incarnation":1,"clock":100}';
    if (line === '{"op":"layout"}') return '{"viewport":{"w":412,"h":915},"boxes":[]}';
    throw new Error(`unexpected ${line}`);
  };
  expect(await readerScreenshotReply('/tmp/a.png', { status: 0 }, ask))
    .toEqual({ screenshot: '/tmp/a.png', device: true, w: 412, h: 915, epoch: 2, incarnation: 1, clock: 100 });
  expect(asked).toEqual(['{"op":"tags"}', '{"op":"layout"}']);
  expect(await readerScreenshotReply('/tmp/a.png', { status: 1, stderr: 'denied\n' }, () => '{"epoch":2}'))
    .toEqual({ error: 'screencap: denied' });
  const shrunk = (line) => line === '{"op":"tags"}'
    ? '{"epoch":3,"incarnation":1,"clock":120}'
    : '{"viewport":{"w":390,"h":545},"capture":{"x":0,"y":36,"w":390,"h":844},"boxes":[]}';
  expect(await readerScreenshotReply('/tmp/b.png', { status: 0 }, shrunk))
    .toEqual({ screenshot: '/tmp/b.png', device: true, w: 390, h: 545, capture: { x: 0, y: 36, w: 390, h: 844 }, epoch: 3, incarnation: 1, clock: 120 });
});

test('samplePoints and compareBox map viewport points through capture after keyboard shrink and system-bar inset', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-android-sample-'));
  try {
    // 2x screencap of a 390×844 window (780×1688 px):
    // - status bar: y in [0, 36) pt (blue)
    // - page viewport: 390×509 pt at capture origin (0, 36)
    // - focus ring at viewport y in [232, 234.5) => screen y in [268, 270.5) (red)
    // - white field interior at viewport y in [234.5, 288) => screen y in [270.5, 324) (white)
    // - page background elsewhere above keyboard (grey), keyboard below y=545 (black)
    const width = 780, height = 1688;
    const data = Buffer.alloc(width * height * 4);
    const fill = (y0, y1, rgba) => {
      for (let y = y0; y < y1; y++) for (let x = 0; x < width; x++) data.set(rgba, (y * width + x) * 4);
    };
    fill(0, 72, [0, 0, 255, 255]);
    fill(72, 1090, [220, 220, 220, 255]);
    fill(536, 541, [200, 40, 20, 255]);
    fill(541, 648, [255, 255, 255, 255]);
    fill(1090, 1688, [16, 16, 16, 255]);
    const pngBytes = encodePng({ width, height, data });

    const session = (capture) => ({
      host: 'android',
      async screenshot(path) {
        writeFileSync(path, pngBytes);
        return { screenshot: path, device: true, w: 390, h: 509, ...(capture ? { capture } : {}) };
      },
    });

    const got = await samplePoints(session({ x: 0, y: 36, w: 390, h: 844 }), [[100, 232.75], [100, 240]]);
    expect(got.space).toBe('srgb');
    expect(got.values[0].map(v => Math.round(v * 255))).toEqual([200, 40, 20, 255]);
    expect(got.values[1].map(v => Math.round(v * 255))).toEqual([255, 255, 255, 255]);
    // Points below the shrunk viewport (under the soft keyboard) are still outside the viewport.
    await expect(samplePoints(session({ x: 0, y: 36, w: 390, h: 844 }), [[100, 520]]))
      .rejects.toThrow('outside the 390×509 viewport');
    // Without capture metadata, the distorted 780×1688-for-390×509 aspect ratio is refused instead of reading off-box.
    await expect(samplePoints(session(null), [[100, 232.75]]))
      .rejects.toThrow('the window changed size under the capture');

    // compareBox crops the same shifted box out of the full screencap.
    const refPath = join(dir, 'ref.png');
    const refData = Buffer.alloc(40 * 20 * 4);
    for (let i = 0; i < 40 * 20; i++) refData.set([255, 255, 255, 255], i * 4);
    writeFileSync(refPath, encodePng({ width: 40, height: 20, data: refData }));
    expect(await compareBox(session({ x: 0, y: 36, w: 390, h: 844 }), { x: 80, y: 240, w: 40, h: 20 }, refPath)).toBeNull();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('adbInstallError adds a hint for INSTALL_FAILED_USER_RESTRICTED and INSTALL_FAILED_VERSION_DOWNGRADE', () => {
  const restricted = adbInstallError('Failure [INSTALL_FAILED_USER_RESTRICTED: Install canceled by user]', 'adb install app.apk');
  expect(restricted).toContain('INSTALL_FAILED_USER_RESTRICTED');
  expect(restricted).toContain('Install via USB');
  expect(restricted).toContain('MIUI/HyperOS');
  // A warning on stderr keeps the failure stdout carries, and with it the hint.
  const downgrade = adbInstallError(adbOutput({ stderr: 'adb: warning: slow transfer\n',
    stdout: 'Failure [INSTALL_FAILED_VERSION_DOWNGRADE: Downgrade detected: Update version code 1 is older than current 2026121001]\n' }), 'adb install', 'dev.exact.fixture');
  expect(downgrade).toContain('EXACT_BUILD_NUMBER');
  expect(downgrade).toContain('adb uninstall dev.exact.fixture');
  expect(adbInstallError('Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]'))
    .toBe('adb install: Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]');
});
