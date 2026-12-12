import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { webCompiler } from './module.mjs';
import { builtFile } from './content-names.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

test('a production hello page ships no input chunk and still mounts', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/hello-bytes-'));
  let browser, server;
  try {
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'hello', '--production', '--render', 'none', '--out', dir], { cwd: root, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const scripts = readdirSync(dir).filter(f => f.endsWith('.js'));
    expect(scripts.some(f => f.startsWith('input-glue-'))).toBe(false);
    const entry = readFileSync(resolve(dir, builtFile(dir, 'app.js')), 'utf8');
    for (const text of [
      'invalid router value', 'a router verb or read of an invalid router', 'data-exact-scroll-locked',
      'data-exact-page-held', 'Math.sqrt(439)', 'deferred tree update', 'thenReply', 'refuseHeld',
      'heldDeadline', 'timerBeforeHeld', 'mutationHeld', '.isHeld',
      'focus events in one drain', 'held focus queue', 'pendingCutoff', '.admitting',
      'background action', 'refused: hidden page', 'a store write outside a commit',
    ]) {
      expect(entry).not.toContain(text);
    }
    // The launch epoch, the agent's seed and the launch URL they and agent mode read (clock.js): a plan with no Rust
    // module that imports the clock or the seed links neither, and a release asks no launch URL.
    for (const text of ['epochAtZero', '[::1]', 'getEntriesByType']) expect(entry).not.toContain(text);
    const size = file => {
      const code = readFileSync(resolve(dir, file));
      return brotliCompressSync(code, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: code.length } }).length;
    };
    expect(scripts.reduce((total, f) => total + size(f), 0)).toBeLessThan(14 * 1024);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => new Response(Bun.file(resolve(dir, new URL(request.url).pathname.slice(1) || 'index.html'))) });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.exact?.ready);
    expect(await page.locator('#exact-root').textContent()).toContain('Hello');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 60000);

test('the production starter stays within its entry ceiling and its header button works', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/starter-bytes-'));
  const app = resolve(dir, 'starter'), dist = resolve(dir, 'production');
  let browser, server;
  try {
    const run = (args, env = {}) => {
      const result = spawnSync(process.execPath, args, { cwd: root, env: { ...process.env, ...env }, encoding: 'utf8' });
      expect(result.status, result.stdout + result.stderr).toBe(0);
    };
    run(['scripts/exact.mjs', 'new', app, '--bundle-id', 'com.example.starter']);
    run(['host/web-js/build.mjs', 'starter', '--out', dist, '--production'], { EXACT_APP_DIR: app });
    const entry = readFileSync(resolve(dist, builtFile(dist, 'app.js')));
    const bytes = brotliCompressSync(entry, { params: {
      [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: entry.length,
    } }).length;
    // scripts/metrics.mjs JS_TARGET_BYTES `starter.entry`: the production artifact, compressed as it ships. A copy of
    // that row, which a change to the row changes with it.
    expect(bytes).toBeLessThanOrEqual(3142);
    expect(entry.toString()).not.toContain('focus window');
    expect(entry.toString()).not.toContain('clipboard');
    expect(entry.toString()).not.toContain('vibrate');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href + '?agent&epoch=1&seed=3');
    await page.waitForFunction(() => globalThis.exact?.ready);
    expect(await page.evaluate(() => exact.clock.agent)).toBe(false);
    await page.waitForFunction(() => document.querySelector('[data-testid=greeting]')?.textContent === 'Hello from Starter.');
    await page.getByTestId('like').click();
    expect(await page.getByTestId('like').getAttribute('aria-label')).toBe('Unlike');
    await page.getByTestId('like').click();
    expect(await page.getByTestId('like').getAttribute('aria-label')).toBe('Like');
    expect(errors).toEqual([]);
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
