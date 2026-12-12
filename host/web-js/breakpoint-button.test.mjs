// A compiled app whose buttons and root bar tabs write a height, a cap or a padding edge only in a breakpoint
// (LLP 1048.003 D3). Inside it each computes what the same node with the row written outright does, and outside it
// what an unsaid one does, with and without a coarse pointer.
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { EXE } from '../../scripts/paths.mjs';
import { withLook } from '../web/look.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const engineTest = await engineTests(['chromium']);
const ROOT = resolve(import.meta.dir, '../..');
const STYLES = {
  button: { height: 'height=20', cap: 'max-height=22', padding: 'padding-top=2' },
  tab: { height: 'height=56', cap: 'max-height=56', padding: 'padding-top=4' },
};
const buttons = (kind, indent, attributes, face) => [
  ['unsaid', '', ''],
  ...Object.entries(STYLES[kind]).flatMap(([name, style]) => [
    [`${name}-literal`, style, ''], [`${name}-media`, '', style],
  ]),
].map(([name, literal, media]) => {
  const id = `${kind}-${name}`;
  return `${indent}button testId="${id}" ${attributes(id)} ${literal}
${media ? `${indent}  @media (min-width: 900px)
${indent}    ${media}
` : ''}${face}`;
}).join('');

const SOURCE = `component App
  view
    main navigationKey="home" navigationBack="" display="flex" flex-direction="column" width="100%" height="100%" position="relative"
      column role="tabpanel" id="panel" flex=1 min-height=0 position="relative"
        column navigationKey="home" position="absolute" inset=0
${buttons('button', '          ', () => '', '            text "Go"\n')}
      row role="tablist" position="sticky" bottom=0
${buttons('tab', '        ', id => `role="tab" aria-controls="${id === 'tab-unsaid' ? 'panel' : id}" aria-selected=${id === 'tab-unsaid'} flex="0 0 52px"`,
  '          image "symbol:book"\n          text "First Second"\n')}`;

engineTest.chromium('breakpoint sizes and padding match literal button and tab geometry as the window resizes', async () => {
  const dir = mkdtempSync(resolve(ROOT, 'target/breakpoint-button-'));
  let server, browser;
  try {
    const source = resolve(dir, 'app.contract');
    writeFileSync(source, SOURCE);
    const built = spawnSync(resolve(ROOT, `target/debug/exact-web-js${EXE}`), ['js', source, '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const shell = withLook(readFileSync(resolve(ROOT, 'host/web/index.html'), 'utf8'));
    const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<!doctype html><style>${style}</style><link rel="stylesheet" href="/app.css">
        <div id="exact-root"></div><script type="module">import app from '/app.js'; app(); window.ready = true;</script>`,
      { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(ROOT, 'host')] : [dir, import.meta.dir, resolve(ROOT, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });

    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready && document.querySelector('[data-exact-tab-bar]'));
    const cdp = await page.context().newCDPSession(page);
    for (const touch of [false, true]) {
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: touch, maxTouchPoints: 1 });
      for (const width of [390, 1000, 390]) {
        await page.setViewportSize({ width, height: 800 });
        const wide = width >= 900;
        const result = await page.evaluate(() => {
          const buttons = [...document.querySelectorAll('button[data-testid]')];
          const geometry = Object.fromEntries(buttons.map(button => {
            const css = getComputedStyle(button), box = button.getBoundingClientRect();
            const result = [css.minHeight, css.maxHeight, css.paddingTop, css.paddingBottom, box.height];
            return [button.dataset.testid, result];
          }));
          const face = kind => {
            const tab = document.querySelector(`[data-testid="tab-height-${kind}"]`);
            const box = tab.getBoundingClientRect(), image = tab.querySelector('img').getBoundingClientRect();
            const range = document.createRange();
            range.selectNodeContents(tab.querySelector('[data-exact-text]'));
            const lines = [...new Set([...range.getClientRects()].map(line => line.top))];
            const relative = y => Math.round((y - box.top) * 100) / 100;
            return [relative(image.top), relative(range.getBoundingClientRect().bottom), lines.length];
          };
          return {
            geometry, literalFace: face('literal'), mediaFace: face('media'),
            wide: matchMedia('(min-width: 900px)').matches, touch: matchMedia('(any-pointer: coarse)').matches,
            attributes: buttons.filter(button => button.dataset.testid.endsWith('-media'))
              .flatMap(button => [...button.attributes].map(attr => attr.name))
              .filter(name => /^data-exact-(said|height|max-height|padding-)/.test(name)),
          };
        });
        expect([result.wide, result.touch, result.attributes]).toEqual([wide, touch, []]);
        for (const [kind, styles] of Object.entries(STYLES)) {
          for (const name of Object.keys(styles)) {
            const expected = result.geometry[wide ? `${kind}-${name}-literal` : `${kind}-unsaid`];
            expect(result.geometry[`${kind}-${name}-media`], `${kind} ${name}, width ${width}, touch ${touch}`).toEqual(expected);
          }
        }
        expect(result.geometry['button-unsaid'][0]).toBe(touch ? '44px' : '36px');
        expect(result.geometry['button-height-literal']).toEqual(['auto', 'none', '0px', '0px', 20]);
        expect(result.geometry['tab-height-literal']).toEqual(['56px', 'none', '6px', '6px', 56]);
        if (wide) {
          expect(result.literalFace[2]).toBe(2);
          expect(result.mediaFace).toEqual(result.literalFace);
        }
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
});

async function serveCompiled(source, flags = [], run, setup = null) {
  const dir = mkdtempSync(resolve(ROOT, 'target/breakpoint-button-'));
  let server, browser;
  try {
    setup?.(dir);
    const file = resolve(dir, 'app.contract');
    writeFileSync(file, source);
    const built = spawnSync(resolve(ROOT, `target/debug/exact-web-js${EXE}`), ['js', file, '-o', dir, ...flags], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const shell = withLook(readFileSync(resolve(ROOT, 'host/web/index.html'), 'utf8'));
    const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<!doctype html><style>${style}</style><link rel="stylesheet" href="/app.css">
        <div id="exact-root"></div><script type="module">import app from '/app.js'; app(); window.ready = true;</script>`,
      { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(ROOT, 'host')] : [dir, import.meta.dir, resolve(ROOT, 'host/web')];
      const hit = bases.map(base => resolve(base, path)).find(existsSync);
      return hit ? new Response(Bun.file(hit)) : new Response('Not found', { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    await run(page);
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}

engineTest.chromium('breakpoint direction, gap, alignment and wrap reach a native button face', async () => {
  await serveCompiled(`component App
  view
    column gap=8 padding=12
      button testId="unsaid" width=240
        image "symbol:star"
        text "Star"
      button testId="lit-col" width=240 flex-direction="column" gap=4 text-align="left" white-space="nowrap"
        image "symbol:star"
        text "Star"
      button testId="media-col" width=240
        @media (min-width: 900px)
          flex-direction="column"
          gap=4
          text-align="left"
          white-space="nowrap"
        image "symbol:star"
        text "Star"
      button testId="media-back-row" width=240 flex-direction="column" white-space="nowrap"
        @media (min-width: 900px)
          flex-direction="row"
          white-space="normal"
        image "symbol:star"
        text "Star"
`, [], async (page) => {
    for (const width of [600, 1000, 600]) {
      await page.setViewportSize({ width, height: 700 });
      const wide = width >= 900;
      const seen = await page.evaluate(() => {
        const read = id => {
          const btn = document.querySelector(`[data-testid="${id}"]`);
          const img = btn.querySelector('img').getBoundingClientRect();
          const txt = btn.querySelector('[data-exact-text]').getBoundingClientRect();
          const cs = getComputedStyle(btn);
          return {
            stacked: img.bottom < txt.top,
            sideBySide: img.right <= txt.left && Math.abs((img.top + img.bottom) / 2 - (txt.top + txt.bottom) / 2) < 4,
            vGap: Math.round(txt.top - img.bottom),
            justify: cs.justifyContent,
            titleMin: cs.getPropertyValue('--exact-button-title-min').trim(),
            stackedVar: cs.getPropertyValue('--exact-button-stacked').trim(),
          };
        };
        return { unsaid: read('unsaid'), litCol: read('lit-col'), mediaCol: read('media-col'), backRow: read('media-back-row') };
      });
      if (wide) {
        expect(seen.mediaCol.stacked).toBe(true);
        expect(seen.mediaCol.vGap).toBe(seen.litCol.vGap);
        expect(seen.mediaCol.justify).toBe('start');
        expect(seen.mediaCol.titleMin).toBe('0px');
        expect(seen.mediaCol.stackedVar).toBe('1');
        expect(seen.backRow.sideBySide).toBe(true);
        expect(seen.backRow.stackedVar).toBe('');
        expect(seen.backRow.titleMin).toBe('');
      } else {
        expect(seen.mediaCol.sideBySide).toBe(true);
        expect(seen.mediaCol.justify).toBe(seen.unsaid.justify);
        expect(seen.mediaCol.stackedVar).toBe('');
        expect(seen.backRow.stacked).toBe(true);
        expect(seen.backRow.stackedVar).toBe('1');
      }
    }
  });
});

engineTest.chromium('a native button wraps a long word within its maximum width', async () => {
  await serveCompiled(`component App
  state cap = 255
  view
    column align-items="flex-start" width=255 font-size=53
      button testId="literal" max-width="100%"
        text "Uninterrupted"
      button testId="bound" max-width=cap
        image "symbol:star"
        text "Uninterrupted"
      button testId="media"
        @media (min-width: 900px)
          max-width="100%"
        text "Uninterrupted"
`, [], async page => {
    for (const width of [600, 1000, 600]) {
      await page.setViewportSize({ width, height: 700 });
      for (const id of ['literal', 'bound', 'media']) {
        const result = await page.getByTestId(id).evaluate(button => {
          const bounds = button.getBoundingClientRect(), style = getComputedStyle(button);
          const left = bounds.left + parseFloat(style.paddingLeft) + parseFloat(style.borderLeftWidth);
          const right = bounds.right - parseFloat(style.paddingRight) - parseFloat(style.borderRightWidth);
          const range = document.createRange();
          range.selectNodeContents(button.querySelector('[data-exact-text]'));
          const marks = [...range.getClientRects()];
          return {
            lines: new Set(marks.map(mark => mark.top)).size,
            inside: marks.every(mark => mark.left >= left - 1 && mark.right <= right + 1),
          };
        });
        if (id !== 'media' || width >= 900) {
          expect(result.lines, `${id} at ${width}px`).toBeGreaterThan(1);
          expect(result.inside, `${id} at ${width}px`).toBe(true);
        } else {
          expect(result.lines, `${id} at ${width}px`).toBe(1);
        }
      }
    }
  });
});

engineTest.chromium('breakpoint transition drives custom press release timing without leaking to descendants', async () => {
  await serveCompiled(`component App
  action go
    let _ = 0
  view
    column gap=12 padding=12
      button appearance="none" testId="media-only" width=120 height=40 press=go
        :active
          translate="0px 5px"
        @media (min-width: 900px)
          transition="translate 280ms linear"
        text "Media"
      button appearance="none" testId="override" width=120 height=40 press=go transition="translate 180ms ease-in"
        :active
          translate="0px 5px"
        @media (min-width: 900px)
          transition="translate 320ms linear"
        @media (min-width: 1100px)
          transition=""
        @media (min-width: 1300px)
          transition="none"
        text "Override"
      view testId="outer" width=160 height=60 press=go
        :active
          translate="0px 5px"
        @media (min-width: 900px)
          transition="translate 280ms linear"
        button appearance="none" testId="inner" width=100 height=40 press=go
          :active
            translate="0px 4px"
          text "Inner"
`, [], async (page) => {
    await page.waitForFunction(() => !!window.exact);
    const measureRelease = async (id) => page.evaluate(async (targetId) => {
      const el = document.querySelector(`[data-testid="${targetId}"]`);
      const box = el.getBoundingClientRect();
      const send = (type, buttons) => el.dispatchEvent(new PointerEvent(type, {
        bubbles: true, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: 0, buttons,
        clientX: box.x + box.width / 2, clientY: box.y + box.height / 2,
      }));
      const frame = () => new Promise(r => requestAnimationFrame(r));
      const track = () => el.getAnimations().find(a => a.effect?.getKeyframes?.().some(f => '--exact-pressed' in f));
      send('pointerdown', 1);
      await frame();
      track()?.finish();
      send('pointerup', 0);
      await frame();
      const out = track();
      const timing = out ? [out.effect.getTiming().duration, out.effect.getTiming().easing] : null;
      out?.finish();
      await frame();
      return timing;
    }, id);

    await page.setViewportSize({ width: 600, height: 700 });
    expect(await measureRelease('media-only')).toEqual([120, 'cubic-bezier(0.16, 1, 0.3, 1)']);
    expect(await measureRelease('override')).toEqual([180, 'ease-in']);

    await page.setViewportSize({ width: 950, height: 700 });
    expect(await measureRelease('media-only')).toEqual([280, 'linear']);
    expect(await measureRelease('override')).toEqual([320, 'linear']);
    expect(await measureRelease('inner')).toEqual([120, 'cubic-bezier(0.16, 1, 0.3, 1)']);

    await page.setViewportSize({ width: 1150, height: 700 });
    expect(await measureRelease('override')).toEqual([120, 'cubic-bezier(0.16, 1, 0.3, 1)']);

    await page.setViewportSize({ width: 1350, height: 700 });
    expect(await measureRelease('override')).toBeNull();
  });
});

engineTest.chromium('dev build bare button mark padding resolves calc(token) instead of a sentinel', async () => {
  await serveCompiled(`theme
  gutter = "12px"

component App
  view
    column role="menu"
      button appearance="none" role="menuitemcheckbox" aria-checked=true testId="item" padding-left="calc(gutter * 2)"
        image "assets/dot.png" width=16 height=16
        text "Checked"
`, ['--dev-reload'], async (page) => {
    const seen = await page.evaluate(() => {
      const el = document.querySelector('[data-testid="item"]');
      const cs = getComputedStyle(el);
      return {
        paddingLeft: cs.paddingLeft,
        markCopy: cs.getPropertyValue('--exact-padding-left').trim(),
      };
    });
    expect(seen.markCopy).toBe('calc((12px) * 2)');
    expect(seen.paddingLeft).not.toContain('1400000');
    expect(parseFloat(seen.paddingLeft)).toBeGreaterThan(24);
    expect(parseFloat(seen.paddingLeft)).toBeLessThan(80);
  }, (dir) => {
    mkdirSync(resolve(dir, 'assets'), { recursive: true });
    copyFileSync(resolve(ROOT, 'scripts/fixtures/picker/photo.png'), resolve(dir, 'assets/dot.png'));
  });
});
