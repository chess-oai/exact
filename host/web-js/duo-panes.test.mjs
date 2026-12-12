import { test, expect } from 'bun:test';
import { mkdtempSync, rmSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import process from 'node:process';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

test('Duo panes retain state and avoid book and laptop hinges in both reading directions', async () => {
  const root = resolve(import.meta.dirname, '../..'), dir = mkdtempSync(resolve(root, 'target/duo-panes-test-'));
  let suite;
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'duo-lab', '--out', dir, '--render', 'none'], {
    cwd: root, env: process.env, stdout: 'pipe', stderr: 'pipe',
  });
  let server;
  try {
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const path = new URL(req.url).pathname;
      return new Response(Bun.file(resolve(dir, path === '/' ? 'index.html' : path.slice(1))));
    } });
    suite = await suiteBrowser();
    const page = await suite.newPage({ viewport: { width: 1280, height: 800 } });
    const errors = [];
    page.on('pageerror', e => errors.push(String(e)));
    await page.goto(server.url.href);
    await page.getByTestId('tab-panes').click();
    expect(await page.getByTestId('panes-split').count()).toBe(0);
    expect(await page.getByTestId('panes-policy').textContent()).toContain('require the native iOS app');
    await page.getByTestId('panes-workspace-draft').fill('Keep this draft');
    await page.getByTestId('panes-activity-increment').click();
    await page.evaluate(() => { globalThis.originalPanes = ['workspace', 'activity'].map(name => document.querySelector(`[data-testid="panes-${name}-pane"]`)); });
    const cdp = await page.context().newCDPSession(page);
    for (const direction of ['ltr', 'rtl']) {
      await page.evaluate(direction => { document.documentElement.dir = direction; }, direction);
      // A band of 0 is a fold as Safari on the iPhone Duo can report it
      for (const [width, height, orientation, offset, band] of [[1280, 800, 'vertical', 620, 40], [1280, 800, 'vertical', 400, 40], [1280, 800, 'vertical', 840, 40],
        [800, 1000, 'horizontal', 480, 40], [1280, 800, 'vertical', 640, 0], [800, 1000, 'horizontal', 500, 0]]) {
        await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false,
          displayFeature: { orientation, offset, maskLength: band } });
        const paneWidth = Math.min(offset, width - offset - band);
        await page.waitForFunction(([axis, expected, width]) => {
          const pane = document.querySelector('[data-testid="panes-activity-pane"]');
          const rect = pane.getBoundingClientRect();
          return Math.abs(rect[axis] - expected) < 1 && (axis !== 'left' || Math.abs(rect.width - width) < 1) && globalThis.originalPanes.every(pane => !pane.getAnimations().length);
        }, [orientation === 'vertical' ? 'left' : 'top', orientation === 'vertical' ? (direction === 'rtl' ? 0 : width - paneWidth) : offset + band, paneWidth]);
        const bounds = await page.evaluate(() => globalThis.originalPanes.map((pane, i) => {
          const r = pane.getBoundingClientRect();
          return { retained: pane === document.querySelector(`[data-testid="panes-${i ? 'activity' : 'workspace'}-pane"]`), scrolls: pane.scrollHeight > pane.clientHeight,
            left: r.left, right: r.right, top: r.top, bottom: r.bottom };
        }));
        expect(bounds.every(b => b.retained && b.scrolls)).toBe(true);
        const start = orientation === 'vertical' ? 'left' : 'top', end = orientation === 'vertical' ? 'right' : 'bottom';
        const first = orientation === 'vertical' && direction === 'rtl' ? 1 : 0;
        expect(bounds[first][end]).toBeLessThanOrEqual(offset + 1);
        expect(bounds[1 - first][start]).toBeGreaterThanOrEqual(offset + band - 1);
        // Each pane pads the edge that meets the fold 16 pixels past a band and 20 from a crease with none, so its content
        // keeps at least 20 pixels off the fold's middle: side by side its draft, and above the fold its last row, scrolled
        // to its end
        const fold = await page.evaluate(([vertical, middle]) => globalThis.originalPanes.map((pane, i) => {
          const column = pane.firstElementChild, style = getComputedStyle(column);
          if (vertical) {
            const draft = pane.querySelector('input').getBoundingClientRect();
            return { padding: [style.paddingLeft, style.paddingRight], clear: Math.max(middle - draft.right, draft.left - middle) };
          }
          const scrolled = pane.scrollTop;
          pane.scrollTop = i ? 0 : pane.scrollHeight;
          const edge = i ? column.firstElementChild.getBoundingClientRect().top - middle : middle - column.lastElementChild.getBoundingClientRect().bottom;
          pane.scrollTop = scrolled;
          return { padding: [i ? style.paddingTop : style.paddingBottom], clear: edge };
        }), [orientation === 'vertical', offset + band / 2]);
        const pad = band ? '16px' : '20px';
        expect({ direction, offset, band, fold: fold.map(f => ({ padding: f.padding, clear: f.clear >= 19.99 })) })
          .toEqual({ direction, offset, band, fold: fold.map(f => ({ padding: f.padding.map(() => pad), clear: true })) });
        // A drawn line runs along the panes in the middle of the band
        const line = await page.evaluate(across => {
          const line = document.querySelector('[data-testid="panes-hinge-line"]'), r = line.getBoundingClientRect(), style = getComputedStyle(line);
          return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, drawn: parseFloat(across ? style.borderLeftWidth : style.borderTopWidth) > 0 };
        }, orientation === 'vertical');
        const [along, alongEnd] = orientation === 'vertical' ? ['top', 'bottom'] : ['left', 'right'];
        expect({ direction, offset, middle: line[start], along: [line[along], line[alongEnd]], drawn: line.drawn })
          .toEqual({ direction, offset, middle: offset + band / 2, along: [bounds[0][along], bounds[0][alongEnd]], drawn: true });
        expect(await page.getByTestId('panes-workspace-echo').textContent()).toBe('Keep this draft');
        expect(await page.getByTestId('panes-activity-count').textContent()).toBe('1');
      }
    }
    await page.evaluate(() => { document.documentElement.dir = 'ltr'; });
    await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: 64, left: 40, right: 24, bottom: 32 } });
    const title = await page.getByTestId('screen-panes').getByRole('heading', { level: 1 }).boundingBox();
    const activity = await page.getByTestId('panes-activity-pane').getByRole('heading', { name: 'Activity', exact: true }).boundingBox();
    // The bar's row starts at the top inset and holds the title
    const header = await page.getByTestId('panes-header').boundingBox();
    expect([header.y, header.height]).toEqual([0, 64 + 56]);
    expect(title.y).toBeGreaterThanOrEqual(64);
    expect(title.y + title.height).toBeLessThanOrEqual(64 + 56);
    expect(Math.round(title.x)).toBe(40 + 16);
    // Beside Next, a word, the title rises to share its x-height's middle (neutral.css)
    expect(await page.evaluate(() => parseFloat(getComputedStyle(document.querySelector('[data-testid="panes-header"] > [role="heading"]')).getPropertyValue('--exact-title-rise')))).toBeGreaterThan(0.5);
    expect(activity.x).toBeGreaterThanOrEqual(56);
    expect(activity.x + activity.width).toBeLessThanOrEqual(760);
    // The tab bar, along the bottom of one segment across, keeps its tabs inside the left safe area
    expect(Math.round((await page.getByTestId('tab-fold').boundingBox()).x)).toBe(40);
    // Across a book fold the tabs keep inside those insets too and off the band: the first three share the first segment
    // from 40 pixels in, and the last three the second up to 24 pixels before its end
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false,
      displayFeature: { orientation: 'vertical', offset: 620, maskLength: 40 } });
    await page.waitForFunction(() => Math.abs(document.querySelector('[data-testid="panes-activity-pane"]').getBoundingClientRect().left - 660) < 1
      && [...document.querySelectorAll('[data-testid="tab-bar"] [role="tab"]')].every(tab => !tab.getAnimations().length));
    expect(await page.evaluate(() => [...document.querySelectorAll('[data-testid="tab-bar"] [role="tab"]')].map(tab => {
      const r = tab.getBoundingClientRect();
      return [Math.round(r.left), Math.round(r.right)];
    }))).toEqual([[40, 233], [233, 427], [427, 620], [660, 859], [859, 1057], [1057, 1256]]);
    // On a book fold the panes pad their sides by the route's insets and not the browser's, which are 0 here: their
    // content keeps 16 CSS pixels inside insets of 40 and 24
    await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: 0, left: 0, right: 0, bottom: 0 } });
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false,
      displayFeature: { orientation: 'vertical', offset: 620, maskLength: 40 } });
    await page.evaluate(() => {
      document.documentElement.style.setProperty('--exact-safe-area-inset-left', '40px');
      document.documentElement.style.setProperty('--exact-safe-area-inset-right', '24px');
    });
    // A 90-character word in the echo wraps onto several lines inside its pane, folded or flat
    await page.getByTestId('panes-activity-draft').fill('W'.repeat(90));
    const echo = () => page.evaluate(() => {
      const pane = document.querySelector('[data-testid="panes-activity-pane"]'), range = document.createRange();
      range.selectNodeContents(document.querySelector('[data-testid="panes-activity-echo"]'));
      return { overflow: pane.scrollWidth - pane.clientWidth, wrapped: range.getClientRects().length > 1 };
    });
    for (const direction of ['ltr', 'rtl']) {
      await page.evaluate(direction => { document.documentElement.dir = direction; }, direction);
      const [left, right] = direction === 'rtl' ? ['activity', 'workspace'] : ['workspace', 'activity'];
      await page.waitForFunction(right => Math.abs(document.querySelector(`[data-testid="panes-${right}-pane"]`).getBoundingClientRect().left - 660) < 1
        && document.querySelector('[data-testid="panes-activity-echo"]').textContent.length === 90 && globalThis.originalPanes.every(pane => !pane.getAnimations().length), right);
      const edges = await page.evaluate(([left, right]) => ({
        left: document.querySelector(`[data-testid="panes-${left}-draft"]`).getBoundingClientRect().left,
        right: document.querySelector(`[data-testid="panes-${right}-draft"]`).getBoundingClientRect().right,
      }), [left, right]);
      expect({ direction, ...edges, ...await echo() }).toEqual({ direction, left: 56, right: 1240, overflow: 0, wrapped: true });
    }
    await page.evaluate(() => { document.documentElement.dir = 'ltr'; });
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await page.waitForFunction(() => {
      const rect = document.querySelector('[data-testid="panes-activity-pane"]').getBoundingClientRect();
      return Math.abs(rect.left - 640) < 1 && Math.abs(rect.right - 1280) < 1;
    });
    // Flat, the panes meet at the divider between them, in either reading direction, once they stop moving (a pane
    // read mid-move does not touch it, so the wait retries; a timeout here names the direction that never met)
    for (const direction of ['ltr', 'rtl']) {
      await page.evaluate(direction => { document.documentElement.dir = direction; }, direction);
      await page.waitForFunction(() => {
        const at = id => document.querySelector(`[data-testid="panes-${id}"]`);
        if (['workspace-pane', 'activity-pane'].some(id => at(id).getAnimations().length)) return false;
        const edges = id => { const r = at(id).getBoundingClientRect(); return [r.left, r.right]; };
        const [first, line, second] = ['workspace-pane', 'divider', 'activity-pane'].map(edges);
        const [before, after] = document.documentElement.dir === 'rtl' ? [second, first] : [first, second];
        return Math.abs(before[1] - line[0]) < 0.01 && Math.abs(line[1] - after[0]) < 0.01;
      }, null, { timeout: 10000 }).catch(e => { throw new Error(`${direction}: the panes never met the divider (${e.message})`); });
    }
    await page.evaluate(() => { document.documentElement.dir = 'ltr'; });
    expect(await echo()).toEqual({ overflow: 0, wrapped: true });
    // Flat, as one segment, the panes pad their content 16 pixels on every side
    expect(await page.evaluate(() => globalThis.originalPanes.map(pane => {
      const style = getComputedStyle(pane.firstElementChild);
      return [style.paddingTop, style.paddingRight, style.paddingBottom, style.paddingLeft];
    }))).toEqual([['16px', '16px', '16px', '16px'], ['16px', '16px', '16px', '16px']]);
    await page.getByTestId('panes-activity-draft').fill('');
    await page.evaluate(() => {
      document.documentElement.style.removeProperty('--exact-safe-area-inset-left');
      document.documentElement.style.removeProperty('--exact-safe-area-inset-right');
    });
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 800, height: 1000, deviceScaleFactor: 1, mobile: false });
    await page.getByTestId('panes-next').click();
    // Back to the panes by the bar's Back (in the header's shadow root, which Playwright's locators reach)
    await page.getByTestId('pushed-header').locator('button[part="back"]').click();
    expect(await page.getByTestId('panes-workspace-echo').textContent()).toBe('Keep this draft');
    await page.getByTestId('tab-fold').click();
    expect(await page.getByTestId('fact-h').textContent()).toBe('1');
    // A fold moves the panes of both screens apart, or down to the lower segment, on UIKit's spring, and back as it opens;
    // neither the route's header nor the tab bar moves, and across a book fold the bar's tabs move off the band, the first
    // three to the first segment and the last two to the second, and back. Under Reduce Motion the panes and the tabs take
    // their places at once.
    const screens = { panes: ['panes-workspace-pane', 'panes-activity-pane', 'screen-panes'], arrangement: ['arrangement-1-primary', 'arrangement-1-secondary', 'arrangement-1-screen'] };
    const boxes = ids => page.evaluate(([first, second, screen]) => {
      const box = element => { const r = element.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(v => Math.round(v)); };
      const at = id => document.querySelector(`[data-testid="${id}"]`);
      return { first: box(at(first)), second: box(at(second)), header: box(at(screen).querySelector('header')), bar: box(at('tab-bar')),
        tabs: [...at('tab-bar').querySelectorAll('[role="tab"]')].map(box) };
    }, ids);
    // Notes, from each frame until `moved` reads it, which of `ids` have an animation running; and for each tab the
    // leftmost and rightmost centre it is drawn at, and the centre its move starts from, read with the move sought to its
    // first frame and back
    const watch = ids => page.evaluate(ids => {
      const seen = globalThis.duoSeen = Object.fromEntries(ids.map(id => [id, false]));
      const drawn = globalThis.duoDrawn = [];
      const look = () => {
        if (globalThis.duoSeen !== seen) return;
        for (const id of ids) seen[id] ||= document.querySelector(`[data-testid="${id}"]`).getAnimations().some(a => a.id === 'exact-layout-move');
        document.querySelectorAll('[data-testid="tab-bar"] [role="tab"]').forEach((tab, i) => {
          const r = tab.getBoundingClientRect(), x = r.left + r.width / 2;
          let start = drawn[i]?.[2];
          const move = start === undefined && tab.getAnimations().find(a => a.id === 'exact-layout-move');
          if (move) {
            const at = move.currentTime;
            move.currentTime = 0;
            const s = tab.getBoundingClientRect();
            start = s.left + s.width / 2;
            move.currentTime = at;
          }
          drawn[i] = [Math.min(x, drawn[i]?.[0] ?? x), Math.max(x, drawn[i]?.[1] ?? x), start];
        });
        requestAnimationFrame(look);
      };
      look();
    }, ids);
    const moved = () => page.evaluate(() => { const seen = globalThis.duoSeen; globalThis.duoSeen = null; return seen; });
    // The tabs, since `watch`, whose move starts anywhere but where each was in `from` (or, with `motion`, has no start
    // though the tab moved) or which are drawn outside the span from there to where it is in `to`: each moves directly
    // from its place to its new one
    const strays = (from, to, motion) => page.evaluate(() => globalThis.duoDrawn).then(drawn => drawn.flatMap(([left, right, start], i) => {
      const [a, b] = [from, to].map(boxes => (boxes.tabs[i][0] + boxes.tabs[i][2]) / 2);
      const unstarted = start === undefined ? motion && Math.abs(a - b) > 1 : Math.abs(start - a) > 1;
      return left < Math.min(a, b) - 1 || right > Math.max(a, b) + 1 || unstarted ? [{ tab: tabs[i], left, right, start, from: a, to: b }] : [];
    }));
    const tabs = ['fold', 'panes', 'arrangement', 'scroll', 'keyboard', 'safe-areas'].map(name => `tab-${name}`);
    // The tabs' left and right edges across a 40-pixel band at 460 pixels of a 960-pixel window
    const across = [[0, 153], [153, 307], [307, 460], [500, 653], [653, 807], [807, 960]];
    for (const [name, ids] of Object.entries(screens)) {
      for (const reducedMotion of ['no-preference', 'reduce']) {
        await page.emulateMedia({ reducedMotion });
        for (const [width, height, orientation, edge] of [[960, 700, 'vertical', 'left'], [700, 960, 'horizontal', 'top']]) {
          const pose = displayFeature => cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false, displayFeature });
          await pose();
          await page.getByTestId(`tab-${name}`).click();
          const settled = start => page.waitForFunction(([id, edge, start]) => {
            const pane = document.querySelector(`[data-testid="${id}"]`);
            const tabs = document.querySelectorAll('[data-testid="tab-bar"] [role="tab"]');
            // A start `boxes` read is rounded, so it lies within half a pixel of the edge
            return (start == null || Math.abs(pane.getBoundingClientRect()[edge] - start) <= 0.5) && !pane.getAnimations().length && [...tabs].every(tab => !tab.getAnimations().length);
          }, [ids[1], edge, start]);
          await settled();
          const flat = await boxes(ids);
          // The second pane moves, and across a book fold every tab too
          const motion = reducedMotion === 'no-preference';
          const animates = Object.fromEntries([[ids[1], motion], ...tabs.map(tab => [tab, motion && edge === 'left'])]);
          await watch(Object.keys(animates));
          await pose({ orientation, offset: 460, maskLength: 40 });
          await settled(500);
          expect({ name, edge, reducedMotion, folding: await moved() }).toEqual({ name, edge, reducedMotion, folding: animates });
          const folded = await boxes(ids);
          expect({ name, edge, reducedMotion, strays: await strays(flat, folded, motion) }).toEqual({ name, edge, reducedMotion, strays: [] });
          expect({ name, end: folded.first[edge === 'left' ? 2 : 3], start: folded.second[edge === 'left' ? 0 : 1] }).toEqual({ name, end: 460, start: 500 });
          expect({ name, header: folded.header, bar: folded.bar }).toEqual({ name, header: flat.header, bar: flat.bar });
          expect({ name, edge, tabs: folded.tabs }).toEqual({ name, edge, tabs: edge === 'left' ? flat.tabs.map(([, top, , bottom], i) => [across[i][0], top, across[i][1], bottom]) : flat.tabs });
          await watch(Object.keys(animates));
          await pose();
          await settled(flat.second[edge === 'left' ? 0 : 1]);
          expect({ name, edge, reducedMotion, opening: await moved() }).toEqual({ name, edge, reducedMotion, opening: animates });
          expect({ name, edge, reducedMotion, strays: await strays(folded, flat, motion) }).toEqual({ name, edge, reducedMotion, strays: [] });
          expect(await boxes(ids)).toEqual(flat);
        }
      }
    }
    // Folded off the route's middle with no band, as Safari reports the Duo's fold, Fold's detail slides on the fold's
    // spring to the crease and back as the device opens, or takes its place at once under Reduce Motion, its line ending
    // at its edge in every frame; the list meets it there, each pane pads its content 20 points off the line, as UIKit's
    // band keeps content, and across the fold the tabs keep 20 points either side of it. The line is a point-thick box
    // whose right border (side by side) or bottom border (stacked) is a hairline, a pixel at this scale.
    const watchDetail = (start, end) => page.evaluate(([start, end]) => {
      const drawn = globalThis.foldDrawn = [];
      const look = () => {
        if (globalThis.foldDrawn !== drawn) return;
        drawn.push([start, end].map((side, i) => document.querySelector(`[data-testid="${i ? 'pane-line' : 'pane-detail'}"]`).getBoundingClientRect()[side]));
        requestAnimationFrame(look);
      };
      look();
    }, [start, end]);
    // Whether the detail's edge passed between `from` and `to`, and the farthest its line's end strayed from that edge
    const between = (from, to) => page.evaluate(() => { const drawn = globalThis.foldDrawn; globalThis.foldDrawn = null; return drawn; })
      .then(drawn => [drawn.some(([edge]) => edge > Math.min(from, to) + 1 && edge < Math.max(from, to) - 1), Math.max(...drawn.map(([edge, line]) => Math.abs(line - edge)))]);
    for (const reducedMotion of ['no-preference', 'reduce']) {
      await page.emulateMedia({ reducedMotion });
      const motion = reducedMotion === 'no-preference';
      for (const [width, height, orientation, start, end, listSide, detailSide] of [[951, 669, 'vertical', 'left', 'right', 'paddingRight', 'paddingLeft'], [669, 951, 'horizontal', 'top', 'bottom', 'paddingBottom', 'paddingTop']]) {
        const pose = displayFeature => cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false, displayFeature });
        // Rests at `edge`, or flat (`edge` null): laid out for this window, the panes meeting anywhere but the crease
        const rests = edge => page.waitForFunction(([width, start, end, edge]) => {
          const at = id => document.querySelector(`[data-testid="${id}"]`);
          const line = at('pane-detail').getBoundingClientRect()[start], meets = Math.abs(at('pane-list').getBoundingClientRect()[end] - line) < 0.5;
          const still = ['pane-list', 'pane-detail', 'tab-bar'].every(id => !at(id).getAnimations({ subtree: true }).length);
          return innerWidth === width && still && meets && (edge == null ? Math.abs(line - 400) > 1 : Math.abs(line - edge) < 0.5);
        }, [width, start, end, edge]);
        const meet = () => page.evaluate(([start, end, listSide, detailSide]) => {
          const at = id => document.querySelector(`[data-testid="${id}"]`), line = at('pane-line'), box = line.getBoundingClientRect(), style = getComputedStyle(line);
          const [drawn, other] = end === 'right' ? ['Right', 'Bottom'] : ['Bottom', 'Right'];
          // The strip: its end against the detail's edge, its ends along the seam against the detail's, its thickness, its
          // drawn border (width, style, the hairline it is written as and whether its colour is the separator's) and its
          // other borders
          const separator = getComputedStyle(Object.assign(document.body.appendChild(document.createElement('i')), { style: 'color: var(--exact-separator)' })).color;
          document.body.lastChild.remove();
          return { line: at('pane-detail').getBoundingClientRect()[start],
            strip: [box[end] - at('pane-detail').getBoundingClientRect()[start], ...(end === 'right' ? ['top', 'bottom'] : ['left', 'right']).map(side => box[side] - at('pane-detail').getBoundingClientRect()[side]),
              end === 'right' ? box.width : box.height, style[`border${drawn}Width`], style[`border${drawn}Style`],
              line.style.getPropertyValue(`border-${drawn.toLowerCase()}-width`) === 'var(--exact-hairline, 1px)', style[`border${drawn}Color`] === separator, style[`border${other}Width`], style.borderLeftWidth, style.borderTopWidth],
            padding: [getComputedStyle(at('item-list'))[listSide], getComputedStyle(at('detail-scroll'))[detailSide]],
            tabs: [at('tab-arrangement').getBoundingClientRect().right, at('tab-scroll').getBoundingClientRect().left].map(Math.round) };
        }, [start, end, listSide, detailSide]);
        const strip = ['0px', '0px', '0px'];
        await pose();
        await page.getByTestId('tab-fold').click();
        await rests(null);
        const flat = await meet();
        const drawn = [0, 0, 0, 1, '1px', 'solid', true, true, ...strip];
        expect({ reducedMotion, orientation, padding: flat.padding, strip: flat.strip }).toEqual({ reducedMotion, orientation, padding: ['0px', '0px'], strip: drawn });
        await watchDetail(start, end);
        await pose({ orientation, offset: 400, maskLength: 0 });
        await rests(400);
        expect({ reducedMotion, orientation, folding: await between(flat.line, 400) }).toEqual({ reducedMotion, orientation, folding: [motion, 0] });
        const folded = await meet();
        expect({ reducedMotion, orientation, padding: folded.padding, strip: folded.strip, tabs: orientation === 'vertical' ? folded.tabs : null })
          .toEqual({ reducedMotion, orientation, padding: ['20px', '20px'], strip: drawn, tabs: orientation === 'vertical' ? [380, 420] : null });
        await watchDetail(start, end);
        await pose();
        await rests(flat.line);
        expect({ reducedMotion, orientation, opening: await between(400, flat.line) }).toEqual({ reducedMotion, orientation, opening: [motion, 0] });
        expect({ reducedMotion, orientation, strip: (await meet()).strip }).toEqual({ reducedMotion, orientation, strip: drawn });
        // With a 40-pixel hinge band, each pane keeps to its own segment, the hairline centres in the band, and no extra
        // seam padding is added inside the scrollers.
        await pose({ orientation, offset: 400, maskLength: 40 });
        await page.waitForFunction(([width, start, end]) => {
          const at = id => document.querySelector(`[data-testid="${id}"]`);
          const still = ['pane-list', 'pane-detail', 'tab-bar'].every(id => !at(id).getAnimations({ subtree: true }).length);
          return innerWidth === width && still && Math.abs(at('pane-list').getBoundingClientRect()[end] - 400) < 0.5 && Math.abs(at('pane-detail').getBoundingClientRect()[start] - 440) < 0.5;
        }, [width, start, end], { timeout: 10000 });
        const banded = await meet();
        expect({ reducedMotion, orientation, padding: banded.padding, lineEnd: Math.round(banded.line + banded.strip[0]), tabs: orientation === 'vertical' ? banded.tabs : null })
          .toEqual({ reducedMotion, orientation, padding: ['0px', '0px'], lineEnd: 420, tabs: orientation === 'vertical' ? [400, 440] : null });
        await pose();
        await rests(flat.line);
      }
    }
    // Right to left, the detail keeps to the right and its line to its left edge, once the wide layout rests
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 951, height: 669, deviceScaleFactor: 1, mobile: false });
    const wide = () => page.waitForFunction(() => {
      const detail = document.querySelector('[data-testid="pane-detail"]');
      return innerWidth === 951 && Math.abs(detail.getBoundingClientRect().left - 475.5) < 0.5 && !detail.getAnimations({ subtree: true }).length;
    });
    await wide();
    await page.evaluate(() => { document.documentElement.dir = 'rtl'; });
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    await wide();
    expect(await page.evaluate(() => { const at = id => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect(), style = getComputedStyle(document.querySelector('[data-testid="pane-line"]')); return [at('pane-detail').left, at('pane-detail').right, at('pane-line').right - at('pane-detail').left, style.borderRightWidth, style.borderLeftWidth]; }))
      .toEqual([475.5, 951, 0, '1px', '0px']);
    await page.evaluate(() => { document.documentElement.dir = 'ltr'; });
    // Folded like a laptop with 80 points of the lower segment left, the note sheet rests above the fold, its bottom at
    // the fold's top, with a field a tap reaches; with the room it needs, it keeps to the lower segment
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 951, height: 669, deviceScaleFactor: 1, mobile: false });
    await page.getByTestId('tab-keyboard').click();
    await page.getByTestId('open-note').click();
    const sheetRests = bottom => page.waitForFunction(bottom => {
      const sheet = document.querySelector('[data-testid="note-sheet"]');
      return !sheet.getAnimations().length && Math.round(sheet.getBoundingClientRect().bottom) === bottom;
    }, bottom, { timeout: 5000 });
    // Either way it pads its ends 16 pixels past a band and 20 from a crease with none, and its content keeps at least 20
    // pixels off the fold's middle: its handle below a fold it fills the lower segment up to, and its fields, scrolled
    // to their end, above a fold it is lifted to, as in a window too short for them
    const sheetClear = middle => page.evaluate(middle => {
      const at = id => document.querySelector(`[data-testid="${id}"]`), fields = at('note-fields'), scrolled = fields.scrollTop;
      fields.scrollTop = fields.scrollHeight;
      const r = id => at(id).getBoundingClientRect(), sheet = r('note-sheet');
      const clear = sheet.bottom <= middle ? middle - r('note-textarea').bottom : r('sheet-handle').top - middle;
      fields.scrollTop = scrolled;
      return { padding: [getComputedStyle(at('note-sheet')).paddingTop, getComputedStyle(fields).paddingBottom], clear: clear >= 19.99 };
    }, middle);
    for (const [height, offset, band, bottom] of [[600, 480, 40, 480], [600, 300, 40, 600], [600, 480, 0, 480], [600, 300, 0, 600], [340, 220, 0, 220]]) {
      await cdp.send('Emulation.setDeviceMetricsOverride', { width: 800, height, deviceScaleFactor: 1, mobile: false,
        displayFeature: { orientation: 'horizontal', offset, maskLength: band } });
      await sheetRests(bottom);
      const pad = band ? '16px' : '20px';
      expect({ height, offset, band, ...await sheetClear(offset + band / 2) }).toEqual({ height, offset, band, padding: [pad, pad], clear: true });
      await page.getByTestId('note-title-input').click({ timeout: 5000 });
      expect(await page.evaluate(() => document.activeElement?.dataset.testid)).toBe('note-title-input');
      await page.getByTestId('note-title-input').blur();
    }
    // With a bottom inset of 32 pixels the fields pad 48 above the crease; with the keys up 100 pixels, which cover the
    // inset, where they would pad only 16, the lifted sheet still ends at the crease and its fields keep 20 off it
    await page.evaluate(() => document.documentElement.style.setProperty('--exact-safe-area-inset-bottom', '32px'));
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid="note-fields"]')).paddingBottom === '48px', null, { timeout: 5000 });
    expect(await sheetClear(220)).toEqual({ padding: ['20px', '48px'], clear: true });
    await page.evaluate(() => {
      const height = globalThis.duoHeight = Object.getOwnPropertyDescriptor(VisualViewport.prototype, 'height');
      Object.defineProperty(VisualViewport.prototype, 'height', { configurable: true, get() { return height.get.call(this) - 100; } });
      visualViewport.dispatchEvent(new Event('resize'));
    });
    // The root fits the visual viewport, so the route ends 100 pixels higher, 20 below the crease
    const routeEnds = bottom => page.waitForFunction(bottom => Math.round(document.querySelector('[data-testid="note-sheet"]').offsetParent.getBoundingClientRect().bottom) === bottom, bottom, { timeout: 5000 });
    await routeEnds(240);
    await sheetRests(220);
    expect(await sheetClear(220)).toEqual({ padding: ['20px', '20px'], clear: true });
    await page.evaluate(() => {
      Object.defineProperty(VisualViewport.prototype, 'height', globalThis.duoHeight);
      visualViewport.dispatchEvent(new Event('resize'));
    });
    await routeEnds(340);
    await page.evaluate(() => document.documentElement.style.removeProperty('--exact-safe-area-inset-bottom'));
    // Flat, as one segment, the sheet pads its top 16 pixels and its fields' bottom 16
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 800, height: 600, deviceScaleFactor: 1, mobile: false });
    await sheetRests(600);
    expect((await sheetClear(-1000)).padding).toEqual(['16px', '16px']);
    // Folded like a book, the note screen takes the trailing segment, its content at least 20 pixels off the fold's middle
    for (const band of [40, 0]) {
      const offset = 475 - band / 2;
      await cdp.send('Emulation.setDeviceMetricsOverride', { width: 950, height: 669, deviceScaleFactor: 1, mobile: false,
        displayFeature: { orientation: 'vertical', offset, maskLength: band } });
      await page.waitForFunction(left => Math.abs(document.querySelector('[data-testid="note-sheet"]').getBoundingClientRect().left - left) < 0.5, offset + band);
      expect({ band, starts: await page.evaluate(() => {
        const at = id => document.querySelector(`[data-testid="${id}"]`);
        return [at('note-back'), at('sheet-handle'), at('note-title-input'), at('note-textarea')].map(e => e.getBoundingClientRect().left);
      }) }).toEqual({ band, starts: Array(4).fill(band ? 511 : 495) });
    }
    await page.getByTestId('note-back').click();
    await page.getByTestId('open-note').waitFor();
    expect(errors).toEqual([]);
    // The runtime journals a style the browser refuses without throwing
    expect(await page.evaluate(() => exact.journal.filter(line => /invalid .* value .*; unset/.test(line) || line.includes(' is not a value it takes')))).toEqual([]);
  } finally { await suite?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 180000);
