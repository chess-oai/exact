// Step 1 oracle and Chromium verification for logical `position-area` keywords
// (LLP 1021 D2, #2788). Plain HTML with the browser's own popover and CSS Anchor
// Positioning establishes the ground-truth rectangle for every admitted logical
// twin in LTR and RTL, confirms that changing only the popover's `dir` does not
// move a plain logical area, and checks an Exact web JS build against the same
// rectangles.
import { expect } from 'bun:test';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
mkdirSync(join(import.meta.dir, '../../../target'), { recursive: true });

const root = fileURLToPath(new URL('../../..', import.meta.url));
const engine = await engineTests(['chromium']);

// [logical, ltrPhysical, ltrOrigin, rtlPhysical, rtlOrigin]
// Anchor (160, 250, 60, 30), menu 120×40, viewport 400×600.
export const LOGICAL_AREAS = [
  ['block-end span-inline-end', 'bottom span-right', [160, 280], 'bottom span-left', [100, 280]],
  ['block-end', 'bottom', [130, 280], 'bottom', [130, 280]],
  ['block-end span-all', 'bottom span-all', [130, 280], 'bottom span-all', [130, 280]],
  ['block-start span-inline-end', 'top span-right', [160, 210], 'top span-left', [100, 210]],
  ['block-start', 'top', [130, 210], 'top', [130, 210]],
  ['block-start span-all', 'top span-all', [130, 210], 'top span-all', [130, 210]],
  ['inline-end span-block-end', 'right span-bottom', [220, 250], 'left span-bottom', [40, 250]],
  ['block-end span-inline-start', 'bottom span-left', [100, 280], 'bottom span-right', [160, 280]],
  ['block-start span-inline-start', 'top span-left', [100, 210], 'top span-right', [160, 210]],
  ['inline-start', 'left', [40, 245], 'right', [220, 245]],
  ['inline-end', 'right', [220, 245], 'left', [40, 245]],
  ['inline-start span-block-start', 'left span-top', [40, 240], 'right span-top', [220, 240]],
  ['inline-start span-block-end', 'left span-bottom', [40, 250], 'right span-bottom', [220, 250]],
  ['inline-start span-all', 'left span-all', [40, 245], 'right span-all', [220, 245]],
  ['inline-end span-block-start', 'right span-top', [220, 240], 'left span-top', [40, 240]],
  ['inline-end span-all', 'right span-all', [220, 245], 'left span-all', [40, 245]],
  ['block-start inline-start', 'top left', [40, 210], 'top right', [220, 210]],
  ['block-start inline-end', 'top right', [220, 210], 'top left', [40, 210]],
  ['block-end inline-start', 'bottom left', [40, 280], 'bottom right', [220, 280]],
  ['block-end inline-end', 'bottom right', [220, 280], 'bottom left', [40, 280]],
];

engine.chromium('plain HTML oracle matches every admitted logical position-area in LTR and RTL', async () => {
  const browser = await suiteBrowser('chromium', { timeout: 10000 });
  const context = await browser.newContext({ viewport: { width: 400, height: 600 } });
  const page = await context.newPage();
  try {
    for (const dir of ['ltr', 'rtl']) {
      await page.setContent(`<!doctype html><html dir="${dir}"><body style="margin:0">
        <button id="b" popovertarget="p" style="position:absolute;left:160px;top:250px;width:60px;height:30px;margin:0;padding:0;border:0">Open</button>
        <div id="p" popover style="position:fixed;inset:auto;margin:0;padding:0;border:0;width:120px;height:40px;position-try-fallbacks:none">Menu</div>
      </body></html>`);
      const opposite = dir === 'rtl' ? 'ltr' : 'rtl';
      for (const [logical, ltrPhys, ltrAt, rtlPhys, rtlAt] of LOGICAL_AREAS) {
        const phys = dir === 'rtl' ? rtlPhys : ltrPhys;
        const want = [...(dir === 'rtl' ? rtlAt : ltrAt), 120, 40];
        const got = await page.evaluate(([logical, phys, opposite]) => {
          const btn = document.getElementById('b');
          const measure = (area, popDir) => {
            const prev = document.getElementById('p');
            const p = prev.cloneNode(true);
            if (popDir) p.setAttribute('dir', popDir);
            else p.removeAttribute('dir');
            p.style.positionArea = area;
            prev.replaceWith(p);
            btn.click();
            const r = p.getBoundingClientRect();
            p.hidePopover();
            return [r.x, r.y, r.width, r.height].map(Math.round);
          };
          return {
            logical: measure(logical, null),
            oppositePopoverDir: measure(logical, opposite),
            physical: measure(phys, null),
          };
        }, [logical, phys, opposite]);
        expect(got.logical, `${dir} ${logical}`).toEqual(want);
        expect(got.physical, `${dir} ${phys}`).toEqual(want);
        expect(got.oppositePopoverDir, `${dir} ${logical} with popover dir=${opposite}`).toEqual(want);
      }
      // Physical `left` and `right` stay physical in both directions.
      const physical = await page.evaluate(() => {
        const btn = document.getElementById('b');
        return ['left', 'right'].map(area => {
          const prev = document.getElementById('p');
          const p = prev.cloneNode(true);
          p.style.positionArea = area;
          prev.replaceWith(p);
          btn.click();
          const r = p.getBoundingClientRect();
          p.hidePopover();
          return [r.x, r.y, r.width, r.height].map(Math.round);
        });
      });
      expect(physical, `${dir} physical left/right`).toEqual([[40, 245, 120, 40], [220, 245, 120, 40]]);
    }
    // CSS whitespace and ASCII case variants match the canonical logical spelling.
    await page.setContent(`<!doctype html><html dir="ltr"><body style="margin:0">
      <button id="b" popovertarget="p" style="position:absolute;left:160px;top:250px;width:60px;height:30px;margin:0;padding:0;border:0"></button>
      <div id="p" popover="manual" style="position:fixed;inset:auto;margin:0;padding:0;border:0;width:120px;height:40px;position-try-fallbacks:none"></div>
    </body></html>`);
    const variants = await page.evaluate(() => {
      const btn = document.getElementById('b');
      return ['block-end  span-inline-end', 'BLOCK-END\tspan-inline-end'].map(area => {
        const prev = document.getElementById('p');
        const p = prev.cloneNode(false);
        p.style.positionArea = area;
        prev.replaceWith(p);
        btn.click();
        const r = p.getBoundingClientRect();
        p.hidePopover();
        return [r.x, r.y, r.width, r.height].map(Math.round);
      });
    });
    expect(variants).toEqual([[160, 280, 120, 40], [160, 280, 120, 40]]);

    // flip-start reads the containing block's direction (document dir), not the popover's:
    // (a) explicitly LTR subtree + block-end + flip-start moves x=220 -> x=100 on document dir=rtl;
    // (b) LTR document + RTL popover + right + flip-start flips below (y=270), not above.
    await page.setContent(`<!doctype html><html dir="ltr"><body style="margin:0"><div style="direction:ltr">
      <button id="b" popovertarget="p" style="position:absolute;left:180px;top:560px;width:40px;height:20px;margin:0;padding:0;border:0"></button>
      <div id="p" popover="manual" style="position:fixed;inset:auto;margin:0;padding:0;border:0;width:80px;height:80px;position-area:block-end;position-try-fallbacks:flip-start"></div>
    </div></body></html>`);
    const flipOnDocDir = await page.evaluate(() => {
      const p = document.getElementById('p');
      document.getElementById('b').click();
      const r1 = p.getBoundingClientRect();
      document.documentElement.dir = 'rtl';
      const r2 = p.getBoundingClientRect();
      return {
        ltr: [r1.x, r1.y, r1.width, r1.height].map(Math.round),
        rtl: [r2.x, r2.y, r2.width, r2.height].map(Math.round),
      };
    });
    expect(flipOnDocDir).toEqual({ ltr: [220, 520, 80, 80], rtl: [100, 520, 80, 80] });

    for (const [docDir, popDir, anchorX, areas, want] of [
      ['ltr', 'rtl', 350, ['right', 'inline-end'], [320, 270, 80, 80]],
      ['rtl', 'ltr', 10, ['left', 'inline-end'], [0, 270, 80, 80]],
    ]) {
      for (const area of areas) {
        await page.setContent(`<!doctype html><html dir="${docDir}"><body style="margin:0">
          <button id="b" popovertarget="p" style="position:absolute;left:${anchorX}px;top:250px;width:40px;height:20px;margin:0;padding:0;border:0"></button>
          <div id="p" dir="${popDir}" popover="manual" style="position:fixed;inset:auto;margin:0;padding:0;border:0;width:80px;height:80px;position-area:${area};position-try-fallbacks:flip-start"></div>
        </body></html>`);
        const mixedFlip = await page.evaluate(() => {
          document.getElementById('b').click();
          const r = document.getElementById('p').getBoundingClientRect();
          return [r.x, r.y, r.width, r.height].map(Math.round);
        });
        expect(mixedFlip, `${docDir} doc, ${popDir} pop, ${area} flip-start`).toEqual(want);
      }
    }

    // Turning document direction retains a still-fitting fallback and remeasures it in
    // the new direction, falling back to base only when the retained choice overflows.
    for (const [label, area, fallbacks, size, openPos, movePos, want] of [
      ['block-end span-inline-end + flip-block', 'block-end span-inline-end', 'flip-block', [80, 40], [160, 565, 60, 25], [160, 250], [140, 210, 80, 40]],
      ['bottom + flip-start', 'bottom', 'flip-start', [80, 80], [180, 560, 40, 20], [180, 250], [100, 220, 80, 80]],
      ['block-end span-inline-end + flip-inline fits', 'block-end span-inline-end', 'flip-inline', [120, 40], [350, 250, 40, 25], [160, 250], [160, 275, 120, 40]],
      ['block-end span-inline-end + flip-inline overflows', 'block-end span-inline-end', 'flip-inline', [120, 40], [350, 250, 40, 25], null, [270, 275, 120, 40]],
    ]) {
      await page.setContent(`<!doctype html><html dir="ltr"><body style="margin:0">
        <button id="b" popovertarget="p" style="position:fixed;left:${openPos[0]}px;top:${openPos[1]}px;width:${openPos[2]}px;height:${openPos[3]}px;margin:0;padding:0;border:0"></button>
        <div id="p" popover="manual" style="position:fixed;inset:auto;margin:0;padding:0;border:0;width:${size[0]}px;height:${size[1]}px;position-area:${area};position-try-fallbacks:${fallbacks}"></div>
      </body></html>`);
      const afterRtl = await page.evaluate(async (movePos) => {
        const raf = () => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const b = document.getElementById('b'), p = document.getElementById('p');
        p.showPopover({ source: b });
        await raf();
        if (movePos) {
          b.style.left = `${movePos[0]}px`;
          b.style.top = `${movePos[1]}px`;
          await raf();
        }
        document.documentElement.dir = 'rtl';
        await raf();
        const r = p.getBoundingClientRect();
        return [r.x, r.y, r.width, r.height].map(Math.round);
      }, movePos);
      expect(afterRtl, label).toEqual(want);
    }
  } finally {
    await context.close();
  }
}, 60000);

engine.chromium('Exact web JS build emits authored logical position-area as CSS and places as Chromium does', async () => {
  const app = mkdtempSync(join(root, 'target', 'exact-logical-area-'));
  const dist = join(app, 'dist');
  const source = `component App
  state popRtl = false
  action flipPopover
    popRtl = not popRtl
  view
    box width="100%" height="100%" position="relative"
      button "Open" id="anchor" testId="anchor" popovertarget="menu" appearance="none" position="absolute" left=160 top=250 width=60 height=30 margin=0 padding=0 border-width=0
      button "Side" id="side-anchor" testId="side-anchor" popovertarget="side" appearance="none" position="absolute" left=160 top=250 width=60 height=30 margin=0 padding=0 border-width=0
      column id="menu" testId="menu" popover="manual" position-area="block-end span-inline-end" position-try-fallbacks="none" direction=(popRtl ? "rtl" : "ltr") width=120 height=40 margin=0 padding=0 border-width=0
        button "Flip" testId="flip" press=flipPopover appearance="none" width=120 height=40 margin=0 padding=0 border-width=0
      column id="side" testId="side" popover="manual" position-area="INLINE-END  span-block-end" position-try-fallbacks="none" direction=(popRtl ? "rtl" : "ltr") width=120 height=40 margin=0 padding=0 border-width=0
`;
  let server;
  try {
    writeFileSync(join(app, 'app.contract'), source);
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      name: 'Logical position-area',
      app: { id: 'com.example.logical-area', name: 'Logical position-area' },
      host: { web: {} },
    }));
    const build = Bun.spawn(
      [process.execPath, 'host/web-js/build.mjs', 'logical-area', '--out', dist, '--render', 'none'],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, stderr: 'pipe', stdout: 'pipe' },
    );
    const [code, stdout, stderr] = await Promise.all([build.exited, build.stdout.text(), build.stderr.text()]);
    expect(code, stdout + stderr).toBe(0);
    const emitted = readdirSync(dist)
      .filter(f => /\.(html|css|js)$/.test(f))
      .map(f => readFileSync(join(dist, f), 'utf8'))
      .join('\n');
    expect(emitted).toContain('position-area:block-end span-inline-end');
    expect(emitted).toContain('position-area:inline-end span-block-end');
    server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      fetch(request) {
        const { pathname } = new URL(request.url);
        return new Response(Bun.file(join(dist, pathname === '/' ? 'index.html' : pathname)));
      },
    });
    const browser = await suiteBrowser('chromium', { timeout: 10000 });
    const context = await browser.newContext({ viewport: { width: 400, height: 600 } });
    const page = await context.newPage();
    try {
      await page.goto(server.url.href);
      await page.getByTestId('anchor').evaluate(el => el.click());
      await page.getByTestId('side-anchor').evaluate(el => el.click());
      const read = (id) => page.evaluate((id) => {
        const m = document.getElementById(id);
        const r = m.getBoundingClientRect();
        const cs = getComputedStyle(m);
        return {
          dir: cs.direction,
          rect: [r.x, r.y, r.width, r.height].map(Math.round),
        };
      }, id);
      expect(await read('menu')).toEqual({ dir: 'ltr', rect: [160, 280, 120, 40] });
      expect(await read('side')).toEqual({ dir: 'ltr', rect: [220, 250, 120, 40] });
      // Flipping only the open popover's direction leaves a plain logical area in place.
      await page.getByTestId('flip').click();
      expect(await read('menu')).toEqual({ dir: 'rtl', rect: [160, 280, 120, 40] });
      expect(await read('side')).toEqual({ dir: 'rtl', rect: [220, 250, 120, 40] });
      // Flipping the document's direction moves each logical area to its RTL twin.
      await page.evaluate(() => { document.documentElement.dir = 'rtl'; });
      expect(await read('menu')).toEqual({ dir: 'rtl', rect: [100, 280, 120, 40] });
      expect(await read('side')).toEqual({ dir: 'rtl', rect: [40, 250, 120, 40] });
      await page.getByTestId('flip').click();
      expect(await read('menu')).toEqual({ dir: 'ltr', rect: [100, 280, 120, 40] });
      expect(await read('side')).toEqual({ dir: 'ltr', rect: [40, 250, 120, 40] });
    } finally {
      await context.close();
    }
  } finally {
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 60000);
