import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { closeSharedBrowsers, suiteBrowser } from './agent-launch.mjs';
import { browserMissing, waitForBoot } from './agent-playwright.mjs';
import { need } from './coverage.mjs';

need('chromium', await browserMissing('chromium'))('a page that does not boot fails with the wait\'s error and the page\'s state', async () => {
  // `exact.ready` is a promise on the wasm target and under a development JS build's agent clock, and `true` on any
  // other JS build. `/stalled` has its first frame and a runtime that never becomes ready, as when a deferred module's
  // fetch hangs; `/bare` has its first frame and no runtime yet.
  const frame = '<!doctype html><div id="exact-root" data-boot-ms="12"></div>', booted = ready => `${frame}<script>exact = { ready: ${ready} }</script>`;
  const pages = {
    '/booted': booted('Promise.resolve()'), '/production': booted('true'), '/stalled': booted('new Promise(() => {})'), '/bare': frame,
    '/seed-refused': '<!doctype html><div id="exact-root"></div><script>globalThis.__exactSeedError = \'stored: secret "castle.other" requires a plain secret.keep grant\';</script>',
  };
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => new Response(
    pages[new URL(request.url).pathname] ?? '<!doctype html><div id="exact-root"></div>',
    { headers: { 'content-type': 'text/html' } },
  ) });
  const browser = await suiteBrowser('chromium'), page = await browser.newPage();
  try {
    for (const ready of ['/booted', '/production']) {
      await page.goto(new URL(ready, server.url).href);
      assert.equal(await waitForBoot(page), 12, ready);
    }
    await page.goto(new URL('/seed-refused', server.url).href);
    const seedRefused = await waitForBoot(page, 'the page never booted', { timeout: 5000 }).catch(error => error);
    assert.equal(seedRefused.message, 'stored: secret "castle.other" requires a plain secret.keep grant');
    assert.equal(seedRefused.testFailure, true);
    // The drive's parameters and the fragment are the app's and the carrier's to know, not an error's to print.
    await page.goto(new URL('/unbooted?agent=1&authFixture=held#at', server.url).href);
    const slow = await waitForBoot(page, 'the page never booted', { lines: ['console.log: last'], timeout: 300 }).catch(error => error);
    assert.equal(slow.message, [
      'the page never booted',
      'wait: waitForFunction: Timeout 300ms exceeded.',
      `page: ${new URL('/unbooted', server.url).href}, readyState complete, #exact-root without its boot mark, exact.ready unset`,
      'console.log: last',
    ].join('\n'));
    assert.equal(slow.cause.name, 'TimeoutError');
    for (const [never, ready] of [['/stalled', 'set'], ['/bare', 'unset']]) {
      await page.goto(new URL(never, server.url).href);
      const stalled = await waitForBoot(page, 'the page never booted', { timeout: 300 }).catch(error => error);
      assert.equal(stalled.message, [
        'the page never booted',
        'wait: waitForFunction: Timeout 300ms exceeded.',
        `page: ${new URL(never, server.url).href}, readyState complete, #exact-root with its boot mark, exact.ready ${ready}`,
      ].join('\n'));
    }
    const waiting = waitForBoot(page).catch(error => error);
    await page.close();
    const [what, wait, state] = (await waiting).message.split('\n');
    assert.equal(what, 'the page never booted');
    assert.match(wait, /^wait: waitForFunction: .*closed/);
    assert.equal(state, wait.replace('wait:', 'page state unreadable:'));
  } finally { await browser.close(); await server.stop(true); }
}, 30000);

test('closeSharedBrowsers waits for every close to settle even when an earlier close rejects', async () => {
  let secondClosed = false;
  const firstErr = new Error('first close failed');
  const slowClose = new Promise(r => setTimeout(() => { secondClosed = true; r(); }, 25));
  const caught = await closeSharedBrowsers([Promise.reject(firstErr), slowClose]).catch(e => e);
  assert.equal(secondClosed, true);
  assert.equal(caught, firstErr);

  let thirdClosed = false;
  const secondErr = new Error('second close failed');
  const multi = await closeSharedBrowsers([
    Promise.reject(firstErr),
    new Promise((_, rej) => setTimeout(() => rej(secondErr), 15)),
    new Promise(r => setTimeout(() => { thirdClosed = true; r(); }, 25)),
  ]).catch(e => e);
  assert.equal(thirdClosed, true);
  assert.ok(multi instanceof AggregateError);
  assert.deepEqual(multi.errors, [firstErr, secondErr]);
});
