import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { webCompiler } from './module.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

test('conditional expressions and chained and/or evaluate identically to labelled blocks (#2745)', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/cond-expr-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CondExpr', app: { id: 'test.cond', name: 'CondExpr' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), [
      'component App',
      '  state a = false',
      '  state b = false',
      '  state c = false',
      '  state actionChain = false',
      '  state taskHits = 0',
      '  derive chain = a and not b and c',
      '  derive any = a or b or c',
      '  derive pair = (a and b) == (b or c)',
      '  derive nested = a ? (b ? "ab" : "a") : (c ? "c" : "none")',
      '  task pulse when a and not b and c',
      '    after(1, hit)',
      '  action hit',
      '    taskHits = taskHits + 1',
      '  action set(na: bool, nb: bool, nc: bool)',
      '    a = na',
      '    b = nb',
      '    c = nc',
      '    actionChain = a and not b and c',
      '  action cycle',
      '    let n = (a ? 4 : 0) + (b ? 2 : 0) + (c ? 1 : 0) + 1',
      '    let na = (n == 4 or n == 5 or n == 6 or n == 7)',
      '    let nb = (n == 2 or n == 3 or n == 6 or n == 7)',
      '    let nc = (n == 1 or n == 3 or n == 5 or n == 7)',
      '    a = na',
      '    b = nb',
      '    c = nc',
      '    actionChain = na and not nb and nc',
      '  view',
      '    column',
      '      text `${a},${b},${c}|${chain}|${any}|${pair}|${nested}|${actionChain}|${taskHits}` testId="out"',
      '      button testId="next" press=cycle',
      '        text "next"',
      '',
    ].join('\n'));
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'cond', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const emitted = readFileSync(resolve(dist, '.gen/app.js'), 'utf8');
    expect(emitted).not.toContain('break L');
    expect(emitted).toContain('?(s_1()?"ab":"a"):(s_2()?"c":"none")');

    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(server.url.href);
    await page.waitForSelector('[data-testid="out"]');

    for (let n = 0; n < 8; n++) {
      const a = Boolean(n & 4), b = Boolean(n & 2), c = Boolean(n & 1);
      const chain = a && !b && c;
      const any = a || b || c;
      const pair = (a && b) === (b || c);
      const nested = a ? (b ? 'ab' : 'a') : (c ? 'c' : 'none');
      const actionChain = n === 0 ? false : chain;
      const got = await page.locator('[data-testid="out"]').textContent();
      expect(got.split('|').slice(0, 6).join('|')).toBe(`${a},${b},${c}|${chain}|${any}|${pair}|${nested}|${actionChain}`);
      if (n < 7) await page.locator('[data-testid="next"]').click();
    }
    expect(errors).toEqual([]);
  } finally {
    if (browser) await browser.close();
    if (server) server.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
