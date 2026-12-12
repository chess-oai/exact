// LLP 1017.003 §Refused (2026-12-09, expo/exact#2786): `sqrt(x)` and `exp(x)` on the web JS target.
// ECMA-262 special cases match across `roster.js` and a compiled bundle rendered in Chromium.
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import * as roster from './roster.js';
import { webCompilerFrom } from './module.mjs';
import { serveBuildTree } from '../web/serve.mjs';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';

const chromeTest = need('chrome', chromium().unavailable);
const browserBuildTest = need(
  'fixture',
  webCompilerFrom() ? null : 'build the compiler first: cargo build -p exact-web-js',
  { test: chromeTest },
);

const expectClose = (got, want, label) => {
  expect(Number.isFinite(got), `${label}: expected finite number, got ${got}`).toBe(true);
  expect(Math.abs(got - want), `${label}: got ${got}, want ${want}`).toBeLessThanOrEqual(1e-12);
};
const expectCloseList = (raw, wants, label) => {
  const parts = raw.split(' ');
  expect(parts.length, `${label}: ${JSON.stringify(raw)}`).toBe(wants.length);
  wants.forEach((want, i) => {
    expect(parts[i].length, `${label}[${i}]: empty token`).toBeGreaterThan(0);
    expectClose(Number(parts[i]), want, `${label}[${i}]`);
  });
};

test('roster.js exports Math.sqrt and Math.exp with ECMA-262 special cases', () => {
  expect(roster.x_sqrt).toBe(Math.sqrt);
  expect(roster.x_exp).toBe(Math.exp);
  const { x_sqrt, x_exp } = roster;

  // ECMA-262 §21.3.2.32 Math.sqrt
  for (const x of [NaN, -1, -1e-9, -Number.MIN_VALUE, -Infinity]) {
    expect(Number.isNaN(x_sqrt(x)), `sqrt(${x})`).toBe(true);
  }
  expect(Object.is(x_sqrt(0), 0)).toBe(true);
  expect(Object.is(x_sqrt(-0), -0)).toBe(true);
  expect(x_sqrt(Infinity)).toBe(Infinity);
  expect(x_sqrt(9)).toBe(3);
  expect(x_sqrt(0.25)).toBe(0.5);
  expect(x_sqrt(2)).toBe(Math.SQRT2);

  // ECMA-262 §21.3.2.14 Math.exp
  expect(Number.isNaN(x_exp(NaN))).toBe(true);
  expect(Object.is(x_exp(0), 1)).toBe(true);
  expect(Object.is(x_exp(-0), 1)).toBe(true);
  expect(x_exp(Infinity)).toBe(Infinity);
  expect(Object.is(x_exp(-Infinity), 0)).toBe(true);
  expect(x_exp(710)).toBe(Infinity);
  expect(Object.is(x_exp(-746), 0)).toBe(true);
  expectClose(x_exp(1), Math.E, 'exp(1)');
  expectClose(x_exp(-1), 1 / Math.E, 'exp(-1)');
});

browserBuildTest('compiled sqrt and exp run in Chromium across ECMA-262 special cases', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(tmpdir(), 'exact-sqrt-exp-'));
  const dist = resolve(dir, 'dist');
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'SqrtExp', app: { id: 'test.sqrtexp', name: 'SqrtExp' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), [
      'component App',
      '  derive s = `${sqrt(9)} ${sqrt(0.25)} ${sqrt(2)}`',
      '  derive szeros = `${1 / sqrt(0)} ${1 / sqrt(-0)}`',
      '  derive sspecial = `${sqrt(1 / 0)} ${sqrt(-1 / 0)} ${sqrt(-1)} ${sqrt(0 / 0)}`',
      '  derive e = `${exp(0)} ${exp(-0)} ${exp(1)} ${exp(-1)}`',
      '  derive especial = `${exp(1 / 0)} ${1 / exp(-1 / 0)} ${exp(710)} ${1 / exp(-746)} ${exp(0 / 0)}`',
      '  derive calls = `${sqrt(3 * 3 + 4 * 4)} ${sqrt(0.3 * 0.3 + 0.4 * 0.4)} ${exp(-120 * 0.01)}`',
      '  view',
      '    column',
      '      text s testId="sqrt"',
      '      text szeros testId="szeros"',
      '      text sspecial testId="sspecial"',
      '      text e testId="exp"',
      '      text especial testId="especial"',
      '      text calls testId="calls"',
      '',
    ].join('\n'));
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'sqrtexp', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const emitted = readFileSync(resolve(dist, '.gen/app.js'), 'utf8');
    expect(emitted).toContain('x_sqrt');
    expect(emitted).toContain('x_exp');

    server = createServer((request, response) => serveBuildTree(dist, request, response));
    await new Promise((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok));
    const url = `http://127.0.0.1:${server.address().port}/`;
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(url);
    await page.waitForSelector('[data-testid="sqrt"]');

    const text = id => page.locator(`[data-testid="${id}"]`).textContent();
    expectCloseList(await text('sqrt'), [3, 0.5, Math.SQRT2], 'sqrt');
    expect(await text('szeros')).toBe('Infinity -Infinity');
    expect(await text('sspecial')).toBe('Infinity NaN NaN NaN');
    expectCloseList(await text('exp'), [1, 1, Math.E, 1 / Math.E], 'exp');
    expect(await text('especial')).toBe('Infinity Infinity Infinity Infinity NaN');
    expectCloseList(await text('calls'), [5, 0.5, Math.exp(-1.2)], 'calls');
    expect(errors).toEqual([]);
  } finally {
    if (browser) await browser.close();
    if (server?.listening) {
      server.closeAllConnections();
      await new Promise(ok => server.close(ok));
    }
    rmSync(dir, { recursive: true, force: true });
  }
}, 60_000);
