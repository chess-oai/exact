// `workerPages` (`host/web-js/render.mjs`): queued page requests that a killed render
// thread never began are retried once on the replacement thread; begun requests and
// deferred-answer reads fail with the ended thread.
import { expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { workerPages } from './render.mjs';

function makeWorker(dir, body) {
  const file = join(dir, 'worker.mjs');
  writeFileSync(file, body);
  return pathToFileURL(file);
}

test('workerPages retries an unbegun queued page once on a fresh thread when an earlier render stalls', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-worker-pages-'));
  try {
    const workerUrl = makeWorker(dir, `
      self.onmessage = ({ data: { type, id, location } }) => {
        postMessage({ type: 'begun', id });
        if (location === '/stuck') {
          while (true) {}
        }
        postMessage({ type: 'result', id, value: { status: 200, body: 'ok:' + location } });
      };
      postMessage({ type: 'ready' });
    `);
    const pages = workerPages(dir, { silence: 300, workerUrl });
    // Warm the first worker so `ready` is observed before the stall.
    expect(await pages('g1', '/warm', () => null)).toEqual({ status: 200, body: 'ok:/warm' });
    const stuck = pages('g1', '/stuck', () => null);
    // Queue `/other` and an answers read while `/stuck` blocks the worker event loop.
    await new Promise(r => setTimeout(r, 30));
    const other = pages('g1', '/other', () => null);
    const ans = pages.answers('/.exact/checkpoint/0123456789abcdef0123456789abcdef.json');
    const [stuckRes, otherRes, ansRes] = await Promise.allSettled([stuck, other, ans]);
    expect(stuckRes.status).toBe('rejected');
    expect(stuckRes.reason?.message).toContain('the render thread ended');
    expect(otherRes).toEqual({ status: 'fulfilled', value: { status: 200, body: 'ok:/other' } });
    expect(ansRes.status).toBe('rejected');
    expect(ansRes.reason?.message).toContain('the render thread ended');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 15_000);

test('workerPages retries an unbegun queued page at most once', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-worker-pages-once-'));
  try {
    const workerUrl = makeWorker(dir, `
      self.onmessage = ({ data: { id, location } }) => {
        if (location === '/warm') {
          postMessage({ type: 'begun', id });
          postMessage({ type: 'result', id, value: { status: 200, body: 'warm' } });
          return;
        }
        // Stall before sending begun on every attempt.
        while (true) {}
      };
      postMessage({ type: 'ready' });
    `);
    const pages = workerPages(dir, { silence: 200, workerUrl });
    expect(await pages('g1', '/warm', () => null)).toEqual({ status: 200, body: 'warm' });
    await expect(pages('g1', '/never-begins', () => null)).rejects.toThrow('the render thread ended');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 15_000);
