// Routed web fragments update CSS `:target` in both Chromium and WebKit (LLP 1153 D5, #2781):
// same-route clicks, cross-route clicks, cold-launched client-rendered fragment routes, clearing
// `:target` when leaving a fragment, percent-encoded IDs, and Back/Forward history traversal.
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { chromium, webkit } from 'playwright-core';
import { engineTests } from '../../../scripts/coverage.mjs';
import { EXE } from '../../../scripts/paths.mjs';

const engineTest = await engineTests(['chromium', 'webkit']);

const ROOT = resolve(import.meta.dir, '../../..');
const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), `debug/contract${EXE}`);

const SOURCE = `routes nav
  home "/"
  item "/item/:id"

component App
  view
    main width="100%" height="100%" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` padding=12 gap=8
          row gap=8
            link href="/" testId="to-home"
              text "Home"
            link href="#moves" testId="to-moves"
              text "Moves"
            link href="#other" testId="to-other"
              text "Other"
            link href="#caf%C3%A9" testId="to-cafe"
              text "Cafe"
            link href="/item/7#details" testId="to-item-details"
              text "Item Details"
            link href="/item/7" testId="to-item-plain"
              text "Item Plain"
          if e.name == "home"
            box id="moves" testId="moves" height=40
              text "Moves Section"
            box id="other" testId="other" height=40
              text "Other Section"
            box id="café" testId="cafe" height=40
              text "Cafe Section"
          if e.name == "item"
            box id="details" testId="details" height=40
              text \`Details \${e.params.id}\`
`;

function buildFixture() {
  const dir = mkdtempSync(join(tmpdir(), 'exact-routed-target-'));
  const contractFile = join(dir, 'app.contract');
  const planFile = join(dir, 'app.plan');
  const distDir = join(dir, 'dist');
  writeFileSync(contractFile, SOURCE);
  const compiled = spawnSync(compiler, ['build', contractFile, '-o', planFile], { cwd: ROOT, encoding: 'utf8' });
  if (compiled.status !== 0) throw new Error(`contract build failed: ${compiled.stderr}`);
  const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'caltrain', '--plan', planFile, '--out', distDir, '--render', 'none'], {
    cwd: ROOT,
    encoding: 'utf8',
  });
  if (built.status !== 0) throw new Error(`web-js build failed: ${built.stderr}`);
  return { dir, distDir };
}

function serveDist(distDir) {
  const indexHtml = readFileSync(join(distDir, 'index.html'), 'utf8');
  const shellHtml = existsSync(join(distDir, 'shell.html')) ? readFileSync(join(distDir, 'shell.html'), 'utf8') : indexHtml;
  const types = { '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.html': 'text/html; charset=utf-8', '.json': 'application/json; charset=utf-8' };
  const server = createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    const file = join(distDir, pathname.slice(1));
    if (pathname !== '/' && existsSync(file) && !pathname.endsWith('/')) {
      const ext = pathname.slice(pathname.lastIndexOf('.'));
      res.writeHead(200, { 'content-type': types[ext] ?? 'application/octet-stream' });
      res.end(readFileSync(file));
      return;
    }
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end(pathname === '/' ? indexHtml : shellHtml);
  });
  return new Promise(resolveServer => server.listen(0, '127.0.0.1', () => resolveServer({ server, origin: `http://127.0.0.1:${server.address().port}` })));
}

const fixture = buildFixture();

for (const [engine, launcher] of [['chromium', chromium], ['webkit', webkit]]) {
  engineTest[engine](`${engine}: routed web fragments update and clear CSS :target across clicks, routes, cold load, and Back/Forward`, async () => {
    const { server, origin } = await serveDist(fixture.distDir);
    const browser = await launcher.launch();
    try {
      const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
      await page.goto(`${origin}/`, { waitUntil: 'networkidle' });
      await page.waitForFunction(() => document.getElementById('exact-root')?.dataset.bootMs != null, null, { timeout: 10_000 });
      await page.addStyleTag({ content: ':target { outline: 3px solid rgb(220, 38, 38) !important; }' });
      await page.evaluate(() => { window.__sameDoc = true; });

      const readTarget = () => page.evaluate(() => {
        const t = document.querySelector(':target');
        return {
          sameDoc: window.__sameDoc === true,
          href: location.pathname + location.hash,
          rawHref: location.href,
          id: t?.id ?? null,
          outline: t ? getComputedStyle(t).outlineColor : null,
          historyLen: history.length,
        };
      });

      const initial = await readTarget();
      expect(initial.id).toBeNull();

      // 1. Same-route fragment click sets :target without reloading.
      await page.locator('[data-testid="to-moves"]').last().click();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'moves', null, { timeout: 5000 });
      const atMoves = await readTarget();
      expect(atMoves.sameDoc).toBe(true);
      expect(atMoves.href).toBe('/#moves');
      expect(atMoves.id).toBe('moves');
      expect(atMoves.outline).toBe('rgb(220, 38, 38)');
      expect(atMoves.historyLen).toBe(initial.historyLen + 1);

      // 2. Second same-route fragment click moves :target to #other.
      await page.locator('[data-testid="to-other"]').last().click();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'other', null, { timeout: 5000 });
      expect((await readTarget()).id).toBe('other');

      // 3. Percent-encoded fragment matches decoded Unicode id.
      await page.locator('[data-testid="to-cafe"]').last().click();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'café', null, { timeout: 5000 });
      expect((await readTarget()).id).toBe('café');

      // 4. Cross-route fragment click sets :target on the newly mounted route's element.
      await page.locator('[data-testid="to-item-details"]').last().click();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'details', null, { timeout: 5000 });
      const atDetails = await readTarget();
      expect(atDetails.sameDoc).toBe(true);
      expect(atDetails.href).toBe('/item/7#details');
      expect(atDetails.id).toBe('details');
      expect(atDetails.outline).toBe('rgb(220, 38, 38)');

      // 5. Navigating to a fragmentless URL clears :target and leaves no trailing '#'.
      await page.locator('[data-testid="to-item-plain"]').last().click();
      await page.waitForFunction(() => document.querySelector(':target') === null && location.pathname === '/item/7' && !location.href.includes('#'), null, { timeout: 5000 });
      const atPlain = await readTarget();
      expect(atPlain.sameDoc).toBe(true);
      expect(atPlain.id).toBeNull();
      expect(atPlain.rawHref).toBe(`${origin}/item/7`);

      // 6. Browser Back restores #details as :target, and Back again restores #café.
      await page.goBack();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'details', null, { timeout: 5000 });
      expect((await readTarget()).id).toBe('details');

      await page.goBack();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'café', null, { timeout: 5000 });
      expect((await readTarget()).id).toBe('café');

      // 7. Forward restores #details as :target again.
      await page.goForward();
      await page.waitForFunction(() => document.querySelector(':target')?.id === 'details', null, { timeout: 5000 });
      expect((await readTarget()).id).toBe('details');

      // 8. Cold launch directly to a client-rendered fragment route sets :target once mounted.
      const coldPage = await browser.newPage({ viewport: { width: 800, height: 600 } });
      try {
        await coldPage.goto(`${origin}/item/42#details`, { waitUntil: 'networkidle' });
        await coldPage.addStyleTag({ content: ':target { outline: 3px solid rgb(220, 38, 38) !important; }' });
        await coldPage.waitForFunction(() => document.querySelector(':target')?.id === 'details', null, { timeout: 10_000 });
        expect(await coldPage.evaluate(() => getComputedStyle(document.querySelector(':target')).outlineColor)).toBe('rgb(220, 38, 38)');
      } finally {
        await coldPage.close();
      }
    } finally {
      await browser.close();
      server.close();
    }
  }, 30_000);
}

process.on('exit', () => rmSync(fixture.dir, { recursive: true, force: true }));
