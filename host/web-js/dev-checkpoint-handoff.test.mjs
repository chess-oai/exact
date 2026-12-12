// JS dev loop checkpoint identity, reload timing, and rejected-POST retry
// (`host/web-js/dev.mjs`, `host/web-js/checkpoint.js`).
import { afterEach, expect, test } from 'bun:test';
import { spawnOwned, stopAll } from '../../scripts/test-children.mjs';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

afterEach(() => stopAll());

async function devLoop(dir, env = {}, port) {
  if (!port) {
    const listener = createServer();
    await new Promise(ok => listener.listen(0, '127.0.0.1', ok));
    port = listener.address().port;
    await new Promise(ok => listener.close(ok));
  }
  const dist = join(mkdtempSync(join(tmpdir(), 'exact-js-handoff-')), 'dist');
  const dev = spawnOwned(process.execPath, [resolve(ROOT, 'host/web/dev.mjs'), '--app', dir, '--port', String(port)], {
    cwd: ROOT,
    env: { ...process.env, EXACT_WEB_DIST: dist, ...env },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const stop = async () => {
    await dev.stop(30_000);
    rmSync(dirname(dist), { recursive: true, force: true });
  };
  let out = '', err = '';
  dev.stderr.on('data', d => { err = (err + d).slice(-4000); });
  try {
    await new Promise((ok, fail) => {
      dev.stdout.on('data', d => { out += d; if (out.includes(`127.0.0.1:${port}/`)) ok(); });
      dev.on('error', fail);
      dev.on('exit', code => fail(new Error(`the dev loop exited ${code}: ${out}${err}`)));
    });
  } catch (e) { await stop(); throw e; }
  return { base: `http://127.0.0.1:${port}`, port, stop, said: () => out };
}

const counterContract = label => `component App
  state count = 1
  action bump
    count = count + 1
  view
    column
      button press=bump testId="bump"
        text "Bump"
      text count.toString() testId="count"
      text ${JSON.stringify(label)} testId="label"
`;

test('reloaded reports the served document build seq even when a newer build landed after checkpointing', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-reloaded-seq-'));
  writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'ReloadSeq', app: { id: 'test.reloaded-seq', name: 'ReloadSeq' } }));
  writeFileSync(join(dir, 'app.contract'), counterContract('first'));
  let loop, browser;
  try {
    loop = await devLoop(dir);
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(loop.base);
    await page.getByTestId('bump').click();
    const cp = await page.evaluate(() => ({
      app: 'test.reloaded-seq', time: 0, carryAnswers: false, answers: [],
      slots: globalThis.exact.state[0].map(s => [s.n.devName, s.n.devType, s()]),
    }));
    // Checkpoint created for build 1 before build 2 lands.
    expect((await fetch(`${loop.base}/__dev/checkpoint?id=1-2-3-4&seq=1`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(cp),
    })).status).toBe(204);
    writeFileSync(join(dir, 'app.contract'), counterContract('second'));
    const deadline = Date.now() + 60_000;
    while (!loop.said().includes('edit → plan ready')) {
      if (Date.now() > deadline) throw new Error(`build 2 did not publish:\n${loop.said()}`);
      await new Promise(r => setTimeout(r, 50));
    }
    const reloaded = [];
    page.on('request', req => { if (req.url().includes('/__dev/reloaded')) reloaded.push(req.url()); });
    await page.goto(`${loop.base}/?__exactDev=1-2-3-4`);
    await page.waitForFunction(() => document.querySelector('[data-testid="label"]')?.textContent === 'second');
    while (!reloaded.length && Date.now() < deadline) await new Promise(r => setTimeout(r, 25));
    expect(await page.getByTestId('count').textContent()).toBe('2');
    expect(await page.locator('script[type="application/vnd.exact.dev-checkpoint"]').getAttribute('data-seq')).toBe('2');
    expect(reloaded[0]).toContain('seq=2&');
  } finally {
    await browser?.close();
    await loop?.stop();
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

test('another app on the same port starts fresh without restoring the first app state, and stale-loop posts are refused', async () => {
  const dirA = mkdtempSync(join(tmpdir(), 'exact-handoff-a-'));
  const dirB = mkdtempSync(join(tmpdir(), 'exact-handoff-b-'));
  writeFileSync(join(dirA, 'app.json'), JSON.stringify({ name: 'AppA', app: { id: 'test.handoff-a', name: 'AppA' } }));
  writeFileSync(join(dirB, 'app.json'), JSON.stringify({ name: 'AppB', app: { id: 'test.handoff-b', name: 'AppB' } }));
  writeFileSync(join(dirA, 'app.contract'), counterContract('app-a'));
  writeFileSync(join(dirB, 'app.contract'), counterContract('app-b'));
  let loop, browser;
  try {
    loop = await devLoop(dirA);
    const port = loop.port;
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(loop.base);
    await page.getByTestId('bump').click();
    expect(await page.getByTestId('count').textContent()).toBe('2');

    // Hold a reload on Loop A, stop Loop A, start Loop B on the same port while holding off SSE so the released
    // reload posts with Loop A's epoch and app id and gets 409 rather than loading Loop B with App A's checkpoint.
    await page.mouse.move(5, 5);
    await page.mouse.down();
    writeFileSync(join(dirA, 'app.contract'), counterContract('app-a-2'));
    await page.waitForFunction(() => globalThis.__exactDevReplacement?.pending === 'pointer', null, { timeout: 60_000 });
    let blockSse = true;
    await page.route('**/__dev/page', async route => {
      if (blockSse) return route.abort('failed');
      return route.continue();
    });
    await loop.stop();
    loop = await devLoop(dirB, {}, port);

    // Direct mismatched app/loop checkpoint POST is refused with 409.
    const badPost = await fetch(`${loop.base}/__dev/checkpoint?id=9-8-7-6&seq=1&loop=stale-loop&app=test.handoff-a`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ slots: [] }),
    });
    expect(badPost.status).toBe(409);

    const cpStatuses = [];
    page.on('response', res => { if (res.url().includes('/__dev/checkpoint')) cpStatuses.push(res.status()); });
    await page.mouse.up();
    const deadline = Date.now() + 15_000;
    while (!cpStatuses.length && Date.now() < deadline) await new Promise(r => setTimeout(r, 25));
    expect(cpStatuses).toEqual([409]);
    // Still on App A's document until SSE connects to App B.
    expect(await page.getByTestId('label').textContent()).toBe('app-a');

    blockSse = false;
    await page.waitForFunction(() => document.querySelector('[data-testid="label"]')?.textContent === 'app-b', null, { timeout: 60_000 });
    await page.waitForFunction(() => globalThis.exact?.ready);
    // App B must NOT inherit App A's `count = 2`.
    expect(await page.getByTestId('count').textContent()).toBe('1');
  } finally {
    await browser?.close();
    await loop?.stop();
    rmSync(dirA, { recursive: true, force: true });
    rmSync(dirB, { recursive: true, force: true });
  }
}, 180_000);

test('a rejected checkpoint POST retries when a newer build arrived during the failed POST', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-handoff-retry-'));
  writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'Retry', app: { id: 'test.handoff-retry', name: 'Retry' } }));
  writeFileSync(join(dir, 'app.contract'), counterContract('retry'));
  let loop, browser;
  try {
    loop = await devLoop(dir);
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.addInitScript(() => {
      globalThis.documentToken = crypto.randomUUID();
      const Stream = EventSource;
      globalThis.EventSource = class extends Stream {
        constructor(...args) { super(...args); if (args[0] === '/__dev/page') globalThis.devStream = this; }
      };
    });
    await page.goto(loop.base);
    await page.getByTestId('bump').click();
    const token = await page.evaluate(() => globalThis.documentToken);
    let posts = 0;
    const seqs = [];
    await page.route('**/__dev/checkpoint?**', async route => {
      posts++;
      seqs.push(new URL(route.request().url()).searchParams.get('seq'));
      if (posts === 1) {
        await page.evaluate(() => devStream.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ reload: 3 }) })));
        await route.abort('failed');
        return;
      }
      await route.continue();
    });
    await page.evaluate(() => devStream.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ reload: 2 }) })));
    await page.waitForFunction(t => globalThis.documentToken !== t, token, { timeout: 30_000 });
    await page.waitForFunction(() => globalThis.exact?.ready);
    expect(seqs).toEqual(['2', '3']);
    expect(await page.getByTestId('count').textContent()).toBe('2');
  } finally {
    await browser?.close();
    await loop?.stop();
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);
