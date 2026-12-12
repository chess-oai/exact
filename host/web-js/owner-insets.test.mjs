// @ref LLP 1123 D9, D17 — in a route on the web, each `var()` that
// `lower-env-in-owner` names computes to the same safe-area inset as the
// `env()` it replaces, in literal and bound rows.
import { afterAll, beforeAll, expect } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);
const edges = ['top', 'right', 'bottom', 'left'];
const insets = {
  env: edge => `env(safe-area-inset-${edge})`,
  var: edge => `var(--exact-safe-area-inset-${edge})`,
};
// A property, the edge it reads, and its value over that inset and a number of pixels: a
// header's height, then a gutter on each edge.
const rows = [
  ['min-height', 'top', (inset, bar) => `calc(${inset} + ${bar}px)`, 'bar'],
  ...edges.map(edge =>
    [`padding-${edge}`, edge, (inset, gutter) => `max(${inset}, ${gutter}px)`, 'gutter']),
];
const pixels = { bar: 56, gutter: 16 };
const derives = [], boxes = [];
for (const [i, [property, edge, value, state]] of rows.entries()) {
  for (const [form, inset] of Object.entries(insets)) {
    const box = `        view position="absolute" top=0 left=0 testId="${property}`;
    boxes.push(`${box}-literal-${form}" ${property}="${value(inset(edge), pixels[state])}"`);
    derives.push(`  derive row${i}${form} = \`${value(inset(edge), `\${${state}}`)}\``);
    boxes.push(`${box}-bound-${form}" ${property}=row${i}${form}`);
  }
}
const source = `component App
  state bar = ${pixels.bar}
  state gutter = ${pixels.gutter}
${derives.join('\n')}
  view
    main navigationKey="home" navigationBack="" viewport-fit="cover"
      column navigationKey="home" position="relative"
${boxes.join('\n')}
`;

let dir, server;
beforeAll(async () => {
  dir = mkdtempSync(resolve(root, 'target/owner-insets-'));
  const dist = resolve(dir, 'dist');
  writeFileSync(resolve(dir, 'app.contract'), source);
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', dir, '--out', dist, '--render', 'none'], {
    cwd: root, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([
    build.exited, new Response(build.stdout).text(), new Response(build.stderr).text(),
  ]);
  expect(status, stdout + stderr).toBe(0);
  server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname.slice(1);
    return new Response(Bun.file(resolve(dist, path || 'index.html')));
  } });
}, 180_000);
afterAll(() => {
  server?.stop(true);
  if (dir) rmSync(dir, { recursive: true, force: true });
});

for (const engine of engines) {
  engineTest[engine](`${engine} computes each owner inset in a route as the env() it replaces`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
      const check = async (expected) => {
        await page.getByTestId('padding-left-bound-var').waitFor({ state: 'attached' });
        const values = await page.evaluate(properties => properties.map(property =>
          ['literal-env', 'bound-env', 'literal-var', 'bound-var'].map(form => {
            const box = document.querySelector(`[data-testid="${property}-${form}"]`);
            return getComputedStyle(box).getPropertyValue(property);
          })), rows.map(([property]) => property));
        for (const [i, [property]] of rows.entries()) {
          expect(values[i], property).toEqual(Array(4).fill(expected[i]));
        }
      };
      await page.goto(server.url.href);
      await check(['56px', '16px', '16px', '16px', '16px']);
      if (engine === 'chromium') {
        const cdp = await page.context().newCDPSession(page);
        await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: 47, right: 24, bottom: 34, left: 32 } });
        await page.reload();
        await check(['103px', '47px', '24px', '34px', '32px']);
      }
    } finally {
      await browser.close();
    }
  }, 30_000);
}
