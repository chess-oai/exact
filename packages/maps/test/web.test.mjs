import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { accessibleMarkerName, implementation, parseCssColor, parseMarkerImage, roster } from '../web/index.js';

const mapSource = readFileSync(new URL('../web/index.js', import.meta.url), 'utf8');
const hostStyle = readFileSync(new URL('../../../host/web/index.html', import.meta.url), 'utf8').match(/<style>([\s\S]*?)<\/style>/)[1];

for (const [longitude, zoom, dx, dy, expected] of [
  [-122.404, 15, 0, 0, -122.404],
  [-122.404, 15, 80, 0, -122.40056677246094],
  [122.404, 15, -80, 0, 122.40056677246094],
  [-122.404, 15.8, 0, 80, -122.404],
  [179, 1, 8, 0, -175.375],
  [-179, 1, -8, 0, 175.375],
  [0, 1, 3 * 512, 0, 0],
  [0, 1, -3 * 512, 0, 0],
  [0, 1, 256, 0, -180],
]) {
  test(`pan from longitude ${longitude} at zoom ${zoom} by (${dx}, ${dy}) pixels reaches ${expected}`, () => {
    const map = Object.assign(Object.create(roster['exact-map'].view.prototype), {
      centre: [37.7946, longitude], zoom, draw() {},
    });
    map.panBy(dx, dy);
    expect(map.centre[1]).toBeCloseTo(expected, 9);
    if (dy === 0) expect(map.centre[0]).toBeCloseTo(37.7946, 9);
    expect(map.zoom).toBe(zoom);
  });
}

// A marker across 180° from the centre is drawn on the world copy beside it, not a world away.
for (const [longitude, marker, zoom, expected] of [
  [179.9, -179.9, 8, 200 + 0.2 / 360 * 256 * 2 ** 8],
  [-179.9, 179.9, 8, 200 - 0.2 / 360 * 256 * 2 ** 8],
  [179.9, 179.9, 8, 200],
  [179, -179, 1, 200 + 2 / 360 * 256 * 2],
]) {
  test(`a marker at longitude ${marker} is drawn at x ${expected.toFixed(1)} on a 400-pixel map centred on ${longitude} at zoom ${zoom}`, () => {
    // A fake element whose first child, the pin's svg and its path, is itself.
    const element = () => { const e = { dataset: {}, style: {}, setAttribute() {}, append() {} }; e.firstChild = e; return e; };
    const map = Object.assign(Object.create(roster['exact-map'].view.prototype), {
      centre: [0, longitude], zoom, maxZoom: 19, plain: true, size: { w: 400, h: 400 }, images: new Map(), selected: '',
      markers: [{ id: 'pin', latitude: 0, longitude: marker }],
      map: { ownerDocument: { createElement: element } }, tiles: { append() {} }, layer: { firstChild: null, insertBefore() {} },
    });
    map.draw();
    expect(Number.parseFloat(map.parts.get('pin').style.left)).toBeCloseTo(expected, 6);
  });
}

async function mapPage(browser, { extraProps = {}, assets = null, ...options } = {}) {
  const page = await browser.newPage({ viewport: { width: 600, height: 600 }, ...options });
  await page.setContent('<exact-map id="map" style="position:absolute;left:100px;top:100px;width:400px;height:400px"></exact-map>');
  await page.addStyleTag({ content: hostStyle });
  await page.evaluate(async ({ source, extraProps, assets }) => {
    const { roster, implementation } = await import(`data:text/javascript,${encodeURIComponent(source)}`);
    window.moves = [];
    window.changes = [];
    window.assetLookups = [];
    window.warnings = [];
    const origWarn = console.warn;
    console.warn = (...args) => { window.warnings.push(args.map(String).join(' ')); origWarn.apply(console, args); };
    const asset = assets
      ? path => {
        window.assetLookups.push(path);
        return Object.hasOwn(assets, path) ? assets[path] : null;
      }
      : undefined;
    window.map = new roster['exact-map'].view({
      element: document.getElementById('map'),
      implementation: implementation({ agent: true, asset }),
      view: 1,
      props: {
        latitude: '0', longitude: '0', zoomLevel: '15',
        markers: JSON.stringify([{ id: 'pin', latitude: 0, longitude: 0 }]),
        ...extraProps,
      },
      events: {
        load() {},
        change: id => changes.push(id),
        emit: (name, camera) => moves.push({ name, camera }),
      },
    });
  }, { source: mapSource, extraProps, assets });
  await page.waitForFunction(() => map.size.w === 400);
  await page.clock.setFixedTime(1000);
  await page.clock.pauseAt(1000);
  return page;
}

test('a marker press released outside the map does not keep the next mouse drag active', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser);

    await page.mouse.move(300, 280);
    await page.mouse.down();
    await page.mouse.move(300, 50);
    await page.mouse.up();
    expect(await page.evaluate(() => changes)).toEqual([]);

    const before = await page.evaluate(() => map.camera());
    await page.mouse.move(350, 400);
    await page.mouse.down();
    await page.mouse.move(310, 400, { steps: 3 });
    expect(await page.evaluate(() => map.map.classList.contains('dragging'))).toBe(true);
    await page.mouse.up();
    const camera = await page.evaluate(() => map.camera());
    expect(camera).not.toEqual(before);
    await page.clock.runFor(249);
    expect(await page.evaluate(() => moves)).toEqual([]);
    await page.clock.runFor(1);
    expect(await page.evaluate(() => ({
      dragging: map.map.classList.contains('dragging'), moves, changes,
    }))).toEqual({ dragging: false, moves: [{ name: 'moveend', camera }], changes: [] });

    await page.mouse.move(200, 350);
    expect(await page.evaluate(() => map.camera())).toEqual(camera);
    await page.clock.runFor(250);
    expect(await page.evaluate(() => moves)).toEqual([{ name: 'moveend', camera }]);

    const marker = await page.locator('.marker').boundingBox();
    await page.mouse.click(marker.x + marker.width / 2, marker.y + marker.height / 2);
    expect(await page.evaluate(() => changes)).toEqual(['pin']);
  } finally {
    await browser.close();
  }
});

for (const [target, releaseFirst] of [['marker', 'drag'], ['marker', 'second'], ['map', 'second']]) {
  test(`a touch drag ends after a second touch on the ${target}, releasing ${releaseFirst} first`, async () => {
    const browser = await suiteBrowser();
    try {
      const page = await mapPage(browser, { hasTouch: true });
      const cdp = await page.context().newCDPSession(page);
      const touch = (type, touchPoints) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints });
      let drag = { id: 1, x: 350, y: 400 };
      const before = await page.evaluate(() => map.camera());
      await touch('touchStart', [drag]);
      drag = { ...drag, x: 310 };
      await touch('touchMove', [drag]);
      const camera = await page.evaluate(() => map.camera());
      expect(camera).not.toEqual(before);
      const marker = await page.locator('.marker').boundingBox();
      const second = target === 'marker'
        ? { id: 2, x: marker.x + marker.width / 2, y: marker.y + marker.height / 2 }
        : { id: 2, x: 400, y: 400 };
      await touch('touchStart', [drag, second]);
      await touch('touchEnd', releaseFirst === 'drag' ? [drag] : [second]);
      expect(await page.evaluate(() => map.map.classList.contains('dragging'))).toBe(releaseFirst === 'second');
      await touch('touchEnd', []);
      expect(await page.evaluate(() => map.map.classList.contains('dragging'))).toBe(false);
      await page.clock.runFor(249);
      expect(await page.evaluate(() => moves)).toEqual([]);
      await page.clock.runFor(1);
      expect(await page.evaluate(() => moves)).toEqual([{ name: 'moveend', camera }]);
      await page.mouse.move(200, 350);
      expect(await page.evaluate(() => map.camera())).toEqual(camera);
    } finally {
      await browser.close();
    }
  });
}

for (const end of ['touchEnd', 'touchCancel']) {
  test(`a marker touch selects only on release (${end})`, async () => {
    const browser = await suiteBrowser();
    try {
      const page = await mapPage(browser, { hasTouch: true });
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Input.dispatchTouchEvent', {
        type: 'touchStart', touchPoints: [{ id: 1, x: 300, y: 280 }],
      });
      expect(await page.evaluate(() => changes)).toEqual([]);
      await cdp.send('Input.dispatchTouchEvent', { type: end, touchPoints: [] });
      expect(await page.evaluate(() => changes)).toEqual(end === 'touchEnd' ? ['pin'] : []);
    } finally {
      await browser.close();
    }
  });
}

for (const key of ['Enter', 'Space']) {
  test(`a focused marker selects with ${key}`, async () => {
    const browser = await suiteBrowser();
    try {
      const page = await mapPage(browser);
      await page.locator('.marker').focus();
      await page.keyboard.press(key);
      expect(await page.evaluate(() => changes)).toEqual(['pin']);
      expect(await page.locator('.marker').getAttribute('aria-pressed')).toBe('true');
    } finally {
      await browser.close();
    }
  });
}

const engineTest = await engineTests();

async function mapLayoutPage(browser, columns, styles, moduleFirst = false) {
  const page = await browser.newPage({ viewport: { width: 800, height: 1000 } });
  // The web host emits a flex column and custom element with authored rows in classes.
  await page.setContent(`<main id="exact-root">${columns.map(maps => `<div class="c1">${maps.map(name =>
    `<exact-map class="${name}" aria-label="Map"></exact-map>`).join('')}</div>`).join('')}</main>`);
  await page.addStyleTag({ content: hostStyle });
  await page.evaluate(async ({ source, styles, moduleFirst }) => {
    const app = document.createElement('style');
    app.textContent = `.c1 { display: flex; flex-direction: column; position: relative; width: 480px; height: 300px; }
      :where(exact-map) { display: block; }
      ${styles}`;
    if (!moduleFirst) document.head.append(app);
    const { roster, implementation } = await import(`data:text/javascript,${encodeURIComponent(source)}`);
    const tile = document.createElement('canvas');
    tile.width = tile.height = 256;
    const ctx = tile.getContext('2d');
    ctx.fillStyle = '#43865c';
    ctx.fillRect(0, 0, tile.width, tile.height);
    const impl = implementation({ config: { tiles: `${tile.toDataURL()}#{z}/{x}/{y}` } });
    document.querySelectorAll('exact-map').forEach((element, view) => {
      new roster['exact-map'].view({
        element, view, implementation: impl,
        props: { latitude: '37.7946', longitude: '-122.404', zoomLevel: '14' },
        events: { load() {} },
      });
    });
    if (moduleFirst) document.head.append(app);
  }, { source: mapSource, styles, moduleFirst });
  return page;
}

function mapLayout(hosts) {
  return hosts.evaluateAll(maps => maps.map(host => {
    const box = el => {
      const { x, y, width, height } = el.getBoundingClientRect();
      return { x, y, width, height };
    };
    return {
      position: getComputedStyle(host).position,
      host: box(host), surface: box(host.firstElementChild), column: box(host.parentElement),
    };
  }));
}

for (const engine of ['chromium', 'firefox', 'webkit']) {
  engineTest[engine].each([['app before module', false], ['module before app', true]])(
    `${engine}: authored map positions win with styles in order %s`, async (_order, moduleFirst) => {
      const browser = await suiteBrowser(engine);
      try {
        const page = await mapLayoutPage(browser, [['c2'], ['c3', 'c4', 'c5']], `
          .c2 { position: absolute; inset: 0; }
          .c3, .c4, .c5 { width: 200px; height: 70px; }
          .c3 { position: fixed; top: 10px; left: 10px; }
          .c4 { position: sticky; top: 0; }
          .c5 { position: relative; top: 10px; }
        `, moduleFirst);
        const [absolute, ...others] = await mapLayout(page.locator('exact-map'));
        expect(absolute.host).toEqual(absolute.column);
        expect(absolute.surface).toEqual(absolute.column);
        expect([absolute, ...others].map(map => map.position)).toEqual(['absolute', 'fixed', 'sticky', 'relative']);
        for (const map of others) {
          expect(map.host).toMatchObject({ width: 200, height: 70 });
          expect(map.surface).toEqual(map.host);
        }
        const tile = page.locator('exact-map.c2 img.tile').first();
        expect(await tile.evaluate(async image => {
          await image.decode();
          return [image.naturalWidth, image.naturalHeight];
        }, undefined, { timeout: 3000 })).toEqual([256, 256]);
      } finally {
        await browser.close();
      }
    },
  );

  engineTest[engine](`${engine}: default-position maps keep their flex and explicit-size geometry`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await mapLayoutPage(browser, [['c2'], ['c3']], `
        .c2 { flex: 1; }
        .c3 { width: 100%; height: 300px; }
      `);
      const layout = await mapLayout(page.locator('exact-map'));
      expect(layout).toEqual([0, 300].map(y => {
        const box = { x: 0, y, width: 480, height: 300 };
        return { position: 'relative', host: box, surface: box, column: box };
      }));
    } finally {
      await browser.close();
    }
  });

  engineTest[engine](`${engine}: an authored static map keeps its surface inside its own box`, async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await mapLayoutPage(browser, [['c2']], '.c2 { position: static; width: 200px; height: 70px; }');
      const [map] = await mapLayout(page.locator('exact-map'));
      expect(map.position).toBe('static');
      expect(map.host).toMatchObject({ width: 200, height: 70 });
      expect(map.surface).toEqual(map.host);
    } finally {
      await browser.close();
    }
  });

  engineTest[engine]('map zoom glyphs stay centred under the host reset at 390 px', async () => {
    const browser = await suiteBrowser(engine);
    try {
      const page = await mapPage(browser, { viewport: { width: 390, height: 600 } });
      const buttons = page.locator('.zoom button');
      const offsets = await buttons.evaluateAll(buttons => buttons.map(button => {
        const range = document.createRange();
        range.selectNodeContents(button);
        const text = range.getBoundingClientRect(), box = button.getBoundingClientRect();
        return { x: text.x + text.width / 2 - box.x - box.width / 2,
          y: text.y + text.height / 2 - box.y - button.clientTop - button.clientHeight / 2 };
      }));
      for (const offset of offsets) {
        expect(Math.abs(offset.x)).toBeLessThan(1);
        expect(Math.abs(offset.y)).toBeLessThan(1);
      }
      for (const [index, key, zoom] of [[0, 'Enter', 16], [1, 'Space', 15]]) {
        await buttons.nth(index).focus();
        await page.keyboard.press(key);
        await page.clock.runFor(250);
        expect(await page.evaluate(() => moves.at(-1).camera.zoom)).toBe(zoom);
      }
    } finally {
      await browser.close();
    }
  });
}

test('badge CSS color parser and WCAG 2.5.3 accessible marker names (#2576)', () => {
  expect(parseCssColor('#fff')?.light).toEqual({ r: 255, g: 255, b: 255, a: 1, css: '#fff' });
  expect(parseCssColor('#11223380')?.light.a).toBeCloseTo(128 / 255, 5);
  expect(parseCssColor('rgba(10, 20, 30, 0.5)')?.light).toEqual({ r: 10, g: 20, b: 30, a: 0.5, css: 'rgba(10, 20, 30, 0.5)' });
  const ld = parseCssColor('light-dark(#eef2ff, #1e1b4b)');
  expect(ld?.css).toBe('light-dark(#eef2ff, #1e1b4b)');
  expect(ld?.light.r).toBe(0xee);
  expect(ld?.dark.r).toBe(0x1e);
  expect(parseCssColor('not-a-color')).toBeNull();
  expect(parseCssColor('light-dark(#fff)')).toBeNull();
  expect(accessibleMarkerName({ id: 'a', title: 'Ocean View Loft', badge: { label: '$249' } })).toBe('Ocean View Loft, $249');
  expect(accessibleMarkerName({ id: 'a', title: '$249', badge: { label: '$249' } })).toBe('$249');
  expect(accessibleMarkerName({ id: 'a', title: null, badge: { label: '$249' } })).toBe('$249');
  expect(accessibleMarkerName({ id: 'a', title: null, badge: null })).toBe('a');
});

test('badged markers adapt live to color-scheme, stack by zIndex, and preserve part identity on pin<->badge swap (#2576)', async () => {
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser, { colorScheme: 'light' });
    await page.addStyleTag({ content: ':root { color-scheme: light dark; }' });
    const markers = [
      { id: 'low', latitude: 0, longitude: 0, title: 'Ocean View Loft', zIndex: 5, badge: { label: '$249' } },
      { id: 'high', latitude: 0, longitude: 0, title: 'Sky Suite', zIndex: 20, badge: { label: '$399', backgroundColor: 'light-dark(#eef2ff, #1e1b4b)', color: 'light-dark(#312e81, #e0e7ff)' } },
      { id: 'empty', latitude: 0, longitude: 0.002, title: 'Fallback Pin', badge: { label: '   ' } },
    ];
    await page.evaluate(list => {
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', markers: JSON.stringify(list), selected: '' });
    }, markers);

    const lowEl = page.locator('[data-marker="low"]');
    const highEl = page.locator('[data-marker="high"]');
    const emptyEl = page.locator('[data-marker="empty"]');
    expect(await lowEl.getAttribute('aria-label')).toBe('Ocean View Loft, $249');
    expect(await lowEl.locator('.pill-body').textContent()).toBe('$249');
    expect(await emptyEl.locator('svg').count()).toBe(1);

    // Clicking the overlapping coordinate hits the higher zIndex marker first.
    const box = await highEl.boundingBox();
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    expect(await page.evaluate(() => changes)).toEqual(['high']);
    expect(await highEl.getAttribute('aria-pressed')).toBe('true');

    // Switching colorScheme updates default & light-dark() pills live without re-setting markers.
    const lightColors = await page.evaluate(() => ({
      low: getComputedStyle(document.querySelector('[data-marker="low"] .pill-body')).backgroundColor,
      high: getComputedStyle(document.querySelector('[data-marker="high"] .pill-body')).backgroundColor,
    }));
    await page.emulateMedia({ colorScheme: 'dark' });
    const darkColors = await page.evaluate(() => ({
      low: getComputedStyle(document.querySelector('[data-marker="low"] .pill-body')).backgroundColor,
      high: getComputedStyle(document.querySelector('[data-marker="high"] .pill-body')).backgroundColor,
    }));
    expect(darkColors.low).not.toBe(lightColors.low);
    expect(darkColors.high).not.toBe(lightColors.high);

    // State reports badges, and swapping a marker between badge and pin preserves the DOM element.
    const keptNode = await page.evaluate(() => {
      const before = map.part('low');
      const state = map.implementation.state().maps[0];
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'low', latitude: 0, longitude: 0, title: 'Ocean View Loft' }]),
      });
      return { same: map.part('low') === before, badges: state.badges };
    });
    expect(keptNode.same).toBe(true);
    expect(keptNode.badges.low).toEqual({ label: '$249', zIndex: 5 });
    expect(keptNode.badges.high).toEqual({ label: '$399', zIndex: 20 });
  } finally {
    await browser.close();
  }
});

engineTest.chromium('a web map mounted with Apple or Android style words draws its markers and reports the same state (#3305)', async () => {
  const browser = await suiteBrowser();
  try {
    const read = p => p.evaluate(() => ({
      markers: [...document.querySelectorAll('.marker')].map(el => ({ id: el.dataset.marker, label: el.getAttribute('aria-label') })),
      camera: map.camera(), state: map.implementation.state(),
    }));
    const plain = await mapPage(browser);
    const appleStyled = await mapPage(browser, { extraProps: { 'apple.mapType': 'satellite', 'apple.emphasisStyle': 'muted' } });
    const androidStyled = await mapPage(browser, { extraProps: { 'android.mapType': 'terrain', 'android.mapId': '8e0a97af9386fef' } });
    const initial = await read(plain);
    expect(initial.markers).toEqual([{ id: 'pin', label: 'pin' }]);
    expect(initial.state.maps).toHaveLength(1);
    expect(initial.state.maps[0]).toMatchObject({
      camera: { latitude: 0, longitude: 0, zoom: 15 },
      markers: ['pin'],
      selected: '',
      tiles: 'plain',
    });
    expect(await read(appleStyled)).toEqual(initial);
    expect(await read(androidStyled)).toEqual(initial);
    await plain.evaluate(() => map.setProps(map.last));
    await appleStyled.evaluate(() => map.setProps({ ...map.last, 'apple.mapType': 'hybrid' }));
    await androidStyled.evaluate(() => map.setProps({ ...map.last, 'android.mapType': 'satellite', 'android.mapId': 'other-id' }));
    const updated = await read(plain);
    expect(updated.state.maps[0].markers).toEqual(['pin']);
    expect(await read(appleStyled)).toEqual(updated);
    expect(await read(androidStyled)).toEqual(updated);
  } finally { await browser.close(); }
});

test('marker image parser enforces 1..128 bounds, anchor defaults, accessible names, and 180° wrap (#3305)', () => {
  const table = {
    'assets/pin.png': '/assets/pin-abc12345.png',
    'assets/area.png': '/assets/area.png',
    'assets/area-selected.png': '/assets/area-selected.png',
  };
  const resolveAsset = path => Object.hasOwn(table, path) ? table[path] : null;
  const warnings = [];
  const warn = msg => warnings.push(msg);

  expect(parseMarkerImage(null, warn, resolveAsset)).toEqual({ imageAuthored: false, image: null });
  expect(parseMarkerImage({ src: 'assets/pin.png', width: 32, height: 40 }, warn, resolveAsset)).toEqual({
    imageAuthored: true,
    image: {
      src: 'assets/pin.png',
      srcUrl: '/assets/pin-abc12345.png',
      width: 32,
      height: 40,
      anchor: { x: 0.5, y: 1.0 },
      selected: null,
      selectedUrl: null,
    },
  });
  expect(parseMarkerImage({
    src: 'assets/area.png', width: 1, height: 128,
    anchor: { x: 0.5, y: 0.5 }, selected: 'assets/area-selected.png',
  }, warn, resolveAsset).image).toEqual({
    src: 'assets/area.png',
    srcUrl: '/assets/area.png',
    width: 1,
    height: 128,
    anchor: { x: 0.5, y: 0.5 },
    selected: 'assets/area-selected.png',
    selectedUrl: '/assets/area-selected.png',
  });

  // Invalid dimensions, empty src, missing assets, and rejected URL schemes fall back (`image: null`, `imageAuthored: true`).
  for (const bad of [
    { src: '', width: 32, height: 40 },
    { src: 'assets/pin.png', width: 0, height: 40 },
    { src: 'assets/pin.png', width: 0.5, height: 40 },
    { src: 'assets/pin.png', width: 32, height: 129 },
    { src: 'assets/pin.png', width: Number.NaN, height: 40 },
    { src: 'assets/pin.png', width: '32', height: 40 },
    { src: 'assets/missing.png', width: 32, height: 40 },
    { src: 'https://example.com/pin.png', width: 32, height: 40 },
    { src: 'data:image/png;base64,AA==', width: 32, height: 40 },
  ]) {
    expect(parseMarkerImage(bad, warn, resolveAsset)).toEqual({ imageAuthored: true, image: null });
  }

  // Invalid anchor warns and falls back to bottom-center (0.5, 1.0); missing selected falls back to null.
  warnings.length = 0;
  const badAnchor = parseMarkerImage({
    src: 'assets/pin.png', width: 32, height: 40, anchor: { x: 1.5, y: -0.1 }, selected: 'https://cdn.example.com/sel.png?X-Amz-Signature=secret-token-sel',
  }, warn, resolveAsset);
  expect(badAnchor.image.anchor).toEqual({ x: 0.5, y: 1.0 });
  expect(badAnchor.image.selected).toBeNull();
  expect(badAnchor.image.selectedUrl).toBeNull();
  expect(parseMarkerImage({
    src: 'https://cdn.example.com/pin.png?X-Amz-Signature=secret-token-src', width: 32, height: 40,
  }, warn, resolveAsset)).toEqual({ imageAuthored: true, image: null });
  expect(warnings.some(w => w.includes('image.src'))).toBe(true);
  expect(warnings.some(w => w.includes('image.selected'))).toBe(true);
  for (const w of warnings) {
    expect(w).not.toContain('secret-token-src');
    expect(w).not.toContain('secret-token-sel');
    expect(w).not.toContain('cdn.example.com');
  }

  // Image suppresses badge label from WCAG accessible name.
  expect(accessibleMarkerName({ id: 'a', title: 'Cafe', badge: { label: '$24' }, imageAuthored: true })).toBe('Cafe');
  expect(accessibleMarkerName({ id: 'a', title: null, badge: { label: '$24' }, imageAuthored: true })).toBe('a');

  // 180° wrap places an image marker on the world copy nearest the map centre.
  const element = tag => ({ tagName: tag.toUpperCase(), dataset: {}, style: {}, setAttribute() {}, append(child) { this.firstChild = child; } });
  const wrapped = Object.assign(Object.create(roster['exact-map'].view.prototype), {
    centre: [0, 179.9], zoom: 8, maxZoom: 19, plain: true, size: { w: 400, h: 400 }, images: new Map(), selected: '',
    urlState: new Map([['/assets/pin-abc12345.png', 'loaded']]),
    markers: [{
      id: 'fiji', latitude: 0, longitude: -179.9, title: 'Fiji', zIndex: 5, badge: null,
      ...parseMarkerImage({ src: 'assets/pin.png', width: 32, height: 40 }, warn, resolveAsset),
    }],
    map: { ownerDocument: { createElement: element } }, tiles: { append() {} }, layer: { firstChild: null, insertBefore() {} },
  });
  wrapped.draw();
  expect(Number.parseFloat(wrapped.parts.get('fiji').style.left)).toBeCloseTo(200 + 0.2 / 360 * 256 * 2 ** 8, 6);
  expect(wrapped.parts.get('fiji').style.transform).toBe('translate(-50%, -100%)');
});

test('ExactMap registers with implementation before its initial setProps so state() is populated on mount (#3305)', () => {
  const prevRO = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  try {
    const makeNode = () => ({
      style: {},
      dataset: {},
      classList: { add() {}, remove() {} },
      setAttribute() {},
      append() {},
      remove() {},
      addEventListener() {},
      querySelectorAll: () => [makeNode(), makeNode()],
      getBoundingClientRect: () => ({ width: 0, height: 0, left: 0, top: 0 }),
    });
    const doc = { head: { append() {} }, createElement: makeNode };
    const host = { ownerDocument: doc, append() {} };
    const impl = implementation({ agent: true });
    let stateAtLoad = null;
    const map = new roster['exact-map'].view({
      element: host,
      implementation: impl,
      view: 7,
      props: {
        latitude: '37.7946',
        longitude: '-122.404',
        zoomLevel: '14',
        selected: 'ferry',
        markers: JSON.stringify([
          { id: 'ferry', latitude: 37.7955, longitude: -122.3937, title: 'Ferry Building', badge: { label: '$12' } },
        ]),
      },
      events: { load() { stateAtLoad = impl.state(); } },
    });
    const want = {
      maps: [{
        view: 7,
        camera: { latitude: 37.7946, longitude: -122.404, zoom: 14 },
        markers: ['ferry'],
        badges: { ferry: { label: '$12', zIndex: 0 } },
        selected: 'ferry',
        tiles: 'plain',
      }],
    };
    expect(stateAtLoad).toEqual(want);
    expect(impl.state()).toEqual(want);
    map.destroy();
    expect(impl.state()).toEqual({ maps: [] });
  } finally {
    globalThis.ResizeObserver = prevRO;
  }
});

engineTest.chromium('image markers render from context.asset, anchor and scale on selection, fallback on missing/corrupt, and preserve part identity (#3305)', async () => {
  const svgUrl = fill => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="32" height="40"><rect width="32" height="40" fill="${fill}"/></svg>`)}`;
  const assets = {
    'assets/pin.png': svgUrl('#e11d48'),
    'assets/area.png': svgUrl('#2563eb'),
    'assets/area-selected.png': svgUrl('#16a34a'),
    'assets/corrupt.png': 'data:image/png;base64,not-valid-png',
  };
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser, { assets });
    const markers = [
      { id: 'pin', latitude: 0, longitude: 0, title: 'Cafe', zIndex: 10, image: { src: 'assets/pin.png', width: 32, height: 40 } },
      {
        id: 'area', latitude: 0, longitude: 0, title: 'North Beach', zIndex: 20,
        badge: { label: '$24' },
        image: { src: 'assets/area.png', width: 96, height: 96, anchor: { x: 0.5, y: 0.5 }, selected: 'assets/area-selected.png' },
      },
      { id: 'missing-sel', latitude: 0, longitude: 0.002, title: 'No Sel', image: { src: 'assets/pin.png', width: 32, height: 40, selected: 'assets/nope.png' } },
      { id: 'missing-src', latitude: 0, longitude: -0.002, title: 'Missing', badge: { label: '$99' }, image: { src: 'assets/nope.png', width: 32, height: 40 } },
      { id: 'scheme', latitude: 0, longitude: -0.003, title: 'Scheme', image: { src: 'https://example.com/x.png', width: 32, height: 40 } },
      { id: 'corrupt', latitude: 0, longitude: 0.003, title: 'Corrupt', image: { src: 'assets/corrupt.png', width: 32, height: 40 } },
      { id: 'bad-dim', latitude: 0, longitude: 0.004, title: 'Bad Dim', image: { src: 'assets/pin.png', width: 0, height: 40 } },
    ];
    await page.evaluate(list => {
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', markers: JSON.stringify(list), selected: '' });
    }, markers);

    // Wait for all image probes (valid loads and corrupt error) to settle.
    await page.waitForFunction(
      () => map.urlProbes.size === 0 && document.querySelector('[data-marker="pin"] img') != null && document.querySelector('[data-marker="area"] img') != null,
      null,
      { timeout: 3000 },
    );

    // Map center in viewport is (100 + 200, 100 + 200) = (300, 300).
    // Pin: 32x40 with default bottom-center anchor (0.5, 1.0) -> bottom center at (300, 300).
    const pinBox = await page.locator('[data-marker="pin"] img').boundingBox();
    expect(pinBox.width).toBeCloseTo(32, 1);
    expect(pinBox.height).toBeCloseTo(40, 1);
    expect(pinBox.x + pinBox.width / 2).toBeCloseTo(300, 1);
    expect(pinBox.y + pinBox.height).toBeCloseTo(300, 1);
    expect(await page.locator('[data-marker="pin"]').getAttribute('aria-label')).toBe('Cafe');

    // Area: image wins over badge, omits badge label from aria-label, 96x96 centered at (300, 300).
    const areaBox = await page.locator('[data-marker="area"] img').boundingBox();
    expect(areaBox.width).toBeCloseTo(96, 1);
    expect(areaBox.height).toBeCloseTo(96, 1);
    expect(areaBox.x + areaBox.width / 2).toBeCloseTo(300, 1);
    expect(areaBox.y + areaBox.height / 2).toBeCloseTo(300, 1);
    expect(await page.locator('[data-marker="area"] .pill-body').count()).toBe(0);
    expect(await page.locator('[data-marker="area"]').getAttribute('aria-label')).toBe('North Beach');

    // Missing, scheme-rejected, corrupt, and invalid-dimension markers fall back to the default SVG pin without leaking raw src.
    for (const id of ['missing-src', 'scheme', 'corrupt', 'bad-dim']) {
      expect(await page.locator(`[data-marker="${id}"] svg`).count()).toBe(1);
      expect(await page.locator(`[data-marker="${id}"] img`).count()).toBe(0);
    }
    expect(await page.locator('[data-marker="missing-src"]').getAttribute('aria-label')).toBe('Missing');

    // Selecting pin without a selected image scales it 1.06x about its bottom-center anchor (tip stays at y=300) and elevates zIndex.
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'pin' }));
    const pinSel = await page.evaluate(() => {
      const btn = document.querySelector('[data-marker="pin"]');
      const img = btn.querySelector('img');
      const r = img.getBoundingClientRect();
      return {
        x: r.x, y: r.y, w: r.width, h: r.height,
        z: Number(btn.style.zIndex),
        areaZ: Number(document.querySelector('[data-marker="area"]').style.zIndex),
      };
    });
    expect(pinSel.w).toBeCloseTo(32 * 1.06, 1);
    expect(pinSel.h).toBeCloseTo(40 * 1.06, 1);
    expect(pinSel.x + pinSel.w / 2).toBeCloseTo(300, 1);
    expect(pinSel.y + pinSel.h).toBeCloseTo(300, 1);
    expect(pinSel.z).toBeGreaterThan(pinSel.areaZ);

    // Selecting area swaps to area-selected.png without 1.06x scaling and elevates zIndex above pin.
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'area' }));
    await page.waitForFunction(
      expected => document.querySelector('[data-marker="area"] img')?.getAttribute('src') === expected,
      assets['assets/area-selected.png'],
      { timeout: 3000 },
    );
    const areaSel = await page.evaluate(() => {
      const btn = document.querySelector('[data-marker="area"]');
      const img = btn.querySelector('img');
      const r = img.getBoundingClientRect();
      return { src: img.getAttribute('src'), w: r.width, h: r.height, transform: img.style.transform, z: Number(btn.style.zIndex) };
    });
    expect(areaSel.src).toBe(assets['assets/area-selected.png']);
    expect(areaSel.w).toBeCloseTo(96, 1);
    expect(areaSel.h).toBeCloseTo(96, 1);
    expect(areaSel.transform).toBe('');
    expect(areaSel.z).toBeGreaterThan(pinSel.areaZ);

    // Selecting missing-sel falls back to src scaled 1.06x.
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'missing-sel' }));
    const missSel = await page.evaluate(() => {
      const btn = document.querySelector('[data-marker="missing-sel"]');
      const img = btn.querySelector('img');
      const r = btn.getBoundingClientRect();
      return { src: img.getAttribute('src'), w: r.width, h: r.height };
    });
    expect(missSel.src).toBe(assets['assets/pin.png']);
    expect(missSel.w).toBeCloseTo(32 * 1.06, 1);
    expect(missSel.h).toBeCloseTo(40 * 1.06, 1);

    // Selecting a marker whose selected image fails to decode falls back to src scaled 1.06x.
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'corrupt-sel',
        markers: JSON.stringify([
          { id: 'corrupt-sel', latitude: 0, longitude: 0, title: 'Corrupt Sel', image: { src: 'assets/pin.png', width: 32, height: 40, selected: 'assets/corrupt.png' } },
          ...JSON.parse(map.last.markers),
        ]),
      });
    });
    await page.waitForFunction(() => Number.parseFloat(document.querySelector('[data-marker="corrupt-sel"]')?.style.width) > 33);
    const corruptSel = await page.evaluate(() => {
      const btn = document.querySelector('[data-marker="corrupt-sel"]');
      const r = btn.getBoundingClientRect();
      return { src: btn.querySelector('img').getAttribute('src'), w: r.width, h: r.height };
    });
    expect(corruptSel.src).toBe(assets['assets/pin.png']);
    expect(corruptSel.w).toBeCloseTo(32 * 1.06, 1);
    expect(corruptSel.h).toBeCloseTo(40 * 1.06, 1);

    // State reports resolved images (omitting failed/corrupt), and swapping image -> badge -> pin preserves part DOM identity and clears stale styles.
    const swap = await page.evaluate(() => {
      const state = map.implementation.state().maps[0];
      const before = map.part('pin');
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'pin', latitude: 0, longitude: 0, title: 'Cafe', badge: { label: '$5' } }]),
      });
      const badgeEl = map.part('pin');
      const badgeStyles = { same: badgeEl === before, width: badgeEl.style.width, transform: badgeEl.style.transform, hasPill: !!badgeEl.querySelector('.pill-body') };
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'pin', latitude: 0, longitude: 0, title: 'Cafe' }]),
      });
      const pinEl = map.part('pin');
      return { state, badgeStyles, pinSame: pinEl === before, pinHasSvg: !!pinEl.querySelector('svg'), pinWidth: pinEl.style.width };
    });
    expect(swap.state.images.pin).toMatchObject({ src: 'assets/pin.png', width: 32, height: 40, anchor: { x: 0.5, y: 1 } });
    expect(swap.state.images.area).toMatchObject({ src: 'assets/area.png', selected: 'assets/area-selected.png', width: 96, height: 96, anchor: { x: 0.5, y: 0.5 } });
    expect(swap.state.images.corrupt).toBeUndefined();
    expect(swap.state.badges).toBeUndefined();
    expect(swap.badgeStyles).toEqual({ same: true, width: '', transform: '', hasPill: true });
    expect(swap.pinSame).toBe(true);
    expect(swap.pinHasSvg).toBe(true);
    expect(swap.pinWidth).toBe('');

    // 100 markers sharing one image call context.asset once per setProps.
    const lookups = await page.evaluate(() => {
      window.assetLookups.length = 0;
      const list = Array.from({ length: 100 }, (_, i) => ({
        id: `m${i}`, latitude: 0, longitude: 0, image: { src: 'assets/pin.png', width: 32, height: 40 },
      }));
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: JSON.stringify(list) });
      return window.assetLookups.length;
    });
    expect(lookups).toBe(1);
  } finally {
    await browser.close();
  }
});

engineTest.chromium('image markers settle past 256 corrupt URLs, verify src before selected, rank selection above large zIndex, and redact diagnostics (#3305)', async () => {
  const svgUrl = fill => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="${fill}"/></svg>`)}`;
  const assets = {
    'assets/valid.png': svgUrl('#2563eb'),
    'assets/valid-sel.png': svgUrl('#16a34a'),
    'assets/corrupt.png': 'data:image/png;base64,not-valid-png?token=secret-url-token',
  };
  for (let i = 0; i < 260; i++) {
    assets[`assets/bad-${i}.png`] = `data:image/png;base64,bad-${i}`;
  }
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser, { assets });

    // 1. Mounting an already-selected marker with corrupt src and valid selected must fall back to default pin, never draw selected.
    await page.evaluate(() => {
      window.warnings.length = 0;
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'corrupt-sel-mount',
        markers: JSON.stringify([
          {
            id: 'corrupt-sel-mount', latitude: 0, longitude: 0, title: 'Corrupt Base',
            image: { src: 'assets/corrupt.png', width: 96, height: 96, selected: 'assets/valid-sel.png' },
          },
          {
            id: 'signed-urls', latitude: 0, longitude: 0.002, title: 'Signed',
            image: {
              src: 'https://cdn.example.com/pin.png?X-Amz-Signature=secret-token-src',
              width: 32, height: 40,
              selected: 'https://cdn.example.com/sel.png?X-Amz-Signature=secret-token-sel',
            },
          },
        ]),
      });
    });
    await page.waitForFunction(
      () => map.urlProbes.size === 0 && document.querySelector('[data-marker="corrupt-sel-mount"] svg') != null,
      null,
      { timeout: 2000 },
    );
    expect(await page.locator('[data-marker="corrupt-sel-mount"] img').count()).toBe(0);
    const diag = await page.evaluate(() => ({
      images: map.implementation.state().maps[0].images,
      warnings: [...window.warnings],
    }));
    expect(diag.images).toBeUndefined();
    expect(diag.warnings.some(w => w.includes('image.src'))).toBe(true);
    for (const w of diag.warnings) {
      expect(w).not.toContain('secret-url-token');
      expect(w).not.toContain('secret-token-src');
      expect(w).not.toContain('secret-token-sel');
      expect(w).not.toContain('cdn.example.com');
    }

    // Mounting an already-selected marker with valid src and valid selected displays selected once src verifies.
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'valid-sel-mount',
        markers: JSON.stringify([
          {
            id: 'valid-sel-mount', latitude: 0, longitude: 0, title: 'Valid Sel',
            image: { src: 'assets/valid.png', width: 96, height: 96, selected: 'assets/valid-sel.png' },
          },
        ]),
      });
    });
    await page.waitForFunction(
      expected => document.querySelector('[data-marker="valid-sel-mount"] img')?.getAttribute('src') === expected,
      assets['assets/valid-sel.png'],
      { timeout: 2000 },
    );
    expect(await page.evaluate(() => document.querySelector('[data-marker="valid-sel-mount"] img').style.transform)).toBe('');

    // 2. Overlapping markers with zIndex 0 and 2,000,000: selecting zIndex 0 draws it above 2,000,000 and receives taps.
    await page.evaluate(() => {
      window.changes.length = 0;
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'z-low',
        markers: JSON.stringify([
          { id: 'z-low', latitude: 0, longitude: 0, title: 'Low', zIndex: 0, image: { src: 'assets/valid.png', width: 48, height: 48, anchor: { x: 0.5, y: 0.5 } } },
          { id: 'z-high', latitude: 0, longitude: 0, title: 'High', zIndex: 2_000_000, image: { src: 'assets/valid-sel.png', width: 48, height: 48, anchor: { x: 0.5, y: 0.5 } } },
        ]),
      });
    });
    const stacked = await page.evaluate(() => {
      const low = document.querySelector('[data-marker="z-low"]');
      const high = document.querySelector('[data-marker="z-high"]');
      const hit = document.elementFromPoint(300, 300)?.closest('.marker')?.dataset.marker ?? null;
      return { lowZ: Number(low.style.zIndex), highZ: Number(high.style.zIndex), hit };
    });
    expect(stacked.lowZ).toBeGreaterThan(stacked.highZ);
    expect(stacked.hit).toBe('z-low');
    await page.mouse.click(300, 300);
    expect(await page.evaluate(() => window.changes)).toEqual([]);

    // 3. 260 distinct unreadable marker images settle cleanly on fallback pins with no reload loop, and release memory on unmount.
    await page.evaluate(() => {
      window.imgProbesCreated = 0;
      const origCreate = document.createElement.bind(document);
      document.createElement = (tag, opts) => {
        if (String(tag).toLowerCase() === 'img') window.imgProbesCreated++;
        return origCreate(tag, opts);
      };
      const list = Array.from({ length: 260 }, (_, i) => ({
        id: `b${i}`, latitude: 0, longitude: 0,
        image: { src: `assets/bad-${i}.png`, width: 32, height: 40 },
      }));
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: JSON.stringify(list) });
    });
    await page.waitForFunction(
      () => map.urlProbes.size === 0 && map.urlState.size === 260 && document.querySelectorAll('.marker svg').length === 260 && document.querySelectorAll('.marker img').length === 0,
      null,
      { timeout: 5000 },
    );
    expect(await page.evaluate(() => window.imgProbesCreated)).toBe(260);
    // Verify no retries after settling (even across redraws/panning) and unreferenced URLs are discarded on unmount.
    await page.evaluate(() => map.panBy(10, 0));
    await page.clock.runFor(100);
    expect(await page.evaluate(() => window.imgProbesCreated)).toBe(260);
    const afterUnmount = await page.evaluate(() => {
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: '[]' });
      return { state: map.urlState?.size ?? -1, probes: map.urlProbes?.size ?? -1, roles: map.failedRoles?.size ?? -1 };
    });
    expect(afterUnmount).toEqual({ state: 0, probes: 0, roles: 0 });
  } finally {
    await browser.close();
  }
});

engineTest.chromium('web markers stay beneath zoom controls and sibling overlays, preserve focus on image settle, show fallback while pending, and recover after hidden-tab cycles (#3305)', async () => {
  const pngBytes = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
    'base64',
  );
  const svgUrl = fill => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="32" height="40"><rect width="32" height="40" fill="${fill}"/></svg>`)}`;
  const assets = {
    'assets/good.png': svgUrl('#2563eb'),
    'assets/sel.png': svgUrl('#16a34a'),
    'assets/corrupt.png': 'data:image/png;base64,not-valid-png',
    'assets/slow-base.png': 'http://exact.test/slow-base.png',
    'assets/slow-sel.png': 'http://exact.test/slow-sel.png',
    'assets/slow-bad.png': 'http://exact.test/slow-bad.png',
  };
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser, { assets });

    // 1. Markers (default and selected) must stay beneath zoom buttons, attribution, and later sibling overlays.
    await page.evaluate(() => {
      const overlay = document.createElement('div');
      overlay.id = 'sibling-overlay';
      overlay.style.cssText = 'position:absolute;left:100px;top:100px;width:400px;height:400px;display:none';
      document.body.append(overlay);
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'pin', latitude: 0, longitude: 0, title: 'Pin' }]),
      });
    });
    const zoomBtn = await page.locator('.zoom button[aria-label="Zoom in"]').boundingBox();
    const zoomCx = zoomBtn.x + zoomBtn.width / 2;
    const zoomCy = zoomBtn.y + zoomBtn.height / 2;
    // Pan so the unselected pin sits directly over the '+' zoom button (map center is (300, 300)).
    await page.evaluate(({ dx, dy }) => map.panBy(dx, dy), { dx: 300 - zoomCx, dy: 300 - zoomCy - 14 });
    const overZoom = await page.evaluate(({ x, y }) => {
      const hit = document.elementFromPoint(x, y);
      return hit?.getAttribute('aria-label') ?? hit?.dataset?.marker ?? hit?.tagName;
    }, { x: zoomCx, y: zoomCy });
    expect(overZoom).toBe('Zoom in');
    await page.mouse.click(zoomCx, zoomCy);
    expect(await page.evaluate(() => ({ zoom: map.camera().zoom, changes: [...window.changes] }))).toEqual({ zoom: 16, changes: [] });

    // A later sibling overlay with default z-index: auto must sit above selected markers and map controls,
    // and attribution (.credit) stays above markers positioned underneath it.
    const creditBox = await page.locator('.credit').boundingBox();
    await page.evaluate(({ dx, dy }) => map.panBy(dx, dy), {
      dx: 300 - (creditBox.x + creditBox.width / 2),
      dy: 300 - (creditBox.y + creditBox.height / 2) - 14,
    });
    expect(await page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.className, {
      x: creditBox.x + creditBox.width / 2, y: creditBox.y + creditBox.height / 2,
    })).toBe('credit');
    await page.evaluate(() => {
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: 'pin', markers: map.last.markers });
      document.getElementById('sibling-overlay').style.display = 'block';
    });
    const overOverlay = await page.evaluate(({ zx, zy }) => ({
      atMarker: document.elementFromPoint(300, 290)?.id ?? null,
      atZoom: document.elementFromPoint(zx, zy)?.id ?? null,
    }), { zx: zoomCx, zy: zoomCy });
    expect(overOverlay).toEqual({ atMarker: 'sibling-overlay', atZoom: 'sibling-overlay' });
    await page.evaluate(() => { document.getElementById('sibling-overlay').style.display = 'none'; });

    // 2. Pending images keep the fallback pin visible while base loads, keep base visible while selected loads,
    //    and an unrelated image failure never clears keyboard focus on another marker.
    let releaseBase, releaseSel, releaseBad;
    const baseReady = new Promise(r => { releaseBase = r; });
    const selReady = new Promise(r => { releaseSel = r; });
    const badReady = new Promise(r => { releaseBad = r; });
    const baseRequested = new Promise(resolve => {
      page.route('http://exact.test/slow-base.png', async route => {
        resolve();
        await baseReady;
        await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes });
      });
    });
    const selRequested = new Promise(resolve => {
      page.route('http://exact.test/slow-sel.png', async route => {
        resolve();
        await selReady;
        await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes });
      });
    });
    const badRequested = new Promise(resolve => {
      page.route('http://exact.test/slow-bad.png', async route => {
        resolve();
        await badReady;
        await route.fulfill({ status: 200, contentType: 'image/png', body: Buffer.from('not-a-png') });
      });
    });

    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([
          { id: 'focus-pin', latitude: 0, longitude: -0.002, title: 'Keep Focus' },
          { id: 'pending', latitude: 0, longitude: 0, title: 'Pending', image: { src: 'assets/slow-base.png', width: 32, height: 40, selected: 'assets/slow-sel.png' } },
          { id: 'failing', latitude: 0, longitude: 0.002, title: 'Failing', image: { src: 'assets/slow-bad.png', width: 32, height: 40 } },
        ]),
      });
    });
    await Promise.all([baseRequested, badRequested]);

    // While slow-base.png is held open, 'pending' keeps the fallback SVG pin visible (not blank).
    expect(await page.evaluate(() => ({
      svg: document.querySelectorAll('[data-marker="pending"] svg').length,
      img: document.querySelectorAll('[data-marker="pending"] img').length,
    }))).toEqual({ svg: 1, img: 0 });

    // Focus 'focus-pin' while 'failing' is in flight; when 'failing' settles with an error, focus stays on 'focus-pin'.
    await page.locator('[data-marker="focus-pin"]').focus();
    expect(await page.evaluate(() => document.activeElement?.dataset?.marker)).toBe('focus-pin');
    releaseBad();
    await page.waitForFunction(() => map.urlState.get('http://exact.test/slow-bad.png') === 'failed', null, { timeout: 3000 });
    expect(await page.evaluate(() => document.activeElement?.dataset?.marker)).toBe('focus-pin');

    // Release slow-base.png -> 'pending' upgrades to the base image without clearing focus on 'focus-pin'.
    releaseBase();
    await page.waitForFunction(
      () => document.querySelector('[data-marker="pending"] img')?.getAttribute('src') === 'http://exact.test/slow-base.png',
      null,
      { timeout: 3000 },
    );
    expect(await page.evaluate(() => document.activeElement?.dataset?.marker)).toBe('focus-pin');

    // Select 'pending' while slow-sel.png is held open -> base image stays visible until slow-sel.png loads.
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'pending' }));
    await selRequested;
    expect(await page.evaluate(() => {
      const img = document.querySelector('[data-marker="pending"] img');
      return { src: img?.getAttribute('src'), complete: img?.complete, w: img?.naturalWidth };
    })).toEqual({ src: 'http://exact.test/slow-base.png', complete: true, w: 1 });
    releaseSel();
    await page.waitForFunction(
      () => document.querySelector('[data-marker="pending"] img')?.getAttribute('src') === 'http://exact.test/slow-sel.png',
      null,
      { timeout: 3000 },
    );

    // 3. Hidden-tab clear/repopulate cycle with selected alternate image does not stall on stale srcUrl.
    const tabMarkers = JSON.stringify([
      { id: 'tab', latitude: 0, longitude: 0, title: 'Tab', image: { src: 'assets/good.png', width: 32, height: 40, selected: 'assets/sel.png' } },
    ]);
    await page.evaluate(m => map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: m }), tabMarkers);
    await page.waitForFunction(
      expected => document.querySelector('[data-marker="tab"] img')?.getAttribute('src') === expected,
      assets['assets/good.png'],
      { timeout: 3000 },
    );
    await page.evaluate(() => { document.getElementById('map').style.display = 'none'; });
    await page.waitForFunction(() => map.size.w === 0);
    await page.evaluate(m => {
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: '[]' });
      map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: 'tab', markers: m });
      document.getElementById('map').style.display = '';
    }, tabMarkers);
    await page.waitForFunction(() => map.size.w === 400);
    await page.waitForFunction(
      expected => document.querySelector('[data-marker="tab"] img')?.getAttribute('src') === expected,
      assets['assets/sel.png'],
      { timeout: 3000 },
    );

    // Same-id src change to a corrupt image while hidden must fall back to the pin after unhiding (never stuck broken).
    await page.evaluate(() => { document.getElementById('map').style.display = 'none'; });
    await page.waitForFunction(() => map.size.w === 0);
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'tab', latitude: 0, longitude: 0, title: 'Tab', image: { src: 'assets/corrupt.png', width: 32, height: 40 } }]),
      });
      document.getElementById('map').style.display = '';
    });
    await page.waitForFunction(() => map.size.w === 400 && map.urlProbes.size === 0, null, { timeout: 3000 });
    expect(await page.locator('[data-marker="tab"] svg').count()).toBe(1);
    expect(await page.locator('[data-marker="tab"] img').count()).toBe(0);
  } finally {
    await browser.close();
  }
});

engineTest.chromium('web image markers fall back on displayed-image reload failure, hit-test enlarged selected edges, and abort loads on removal or teardown (#3305)', async () => {
  const pngBytes = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
    'base64',
  );
  const svgUrl = fill => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128"><rect width="128" height="128" fill="${fill}"/></svg>`)}`;
  const assets = {
    'assets/big.png': svgUrl('#e11d48'),
    'assets/evict-base.png': 'http://exact.test/evict-base.png',
    'assets/evict-sel.png': 'http://exact.test/evict-sel.png',
    'assets/evict-base2.png': 'http://exact.test/evict-base2.png',
    'assets/evict-sel2.png': 'http://exact.test/evict-sel2.png',
    'assets/abort-remove.png': 'http://exact.test/abort-remove.png',
    'assets/abort-destroy.png': 'http://exact.test/abort-destroy.png',
  };
  const browser = await suiteBrowser();
  try {
    const page = await mapPage(browser, { assets });

    // 1. Clicking the enlarged edge of a selected 128x128 bottom-anchored marker hits the marker and keeps selection.
    await page.evaluate(() => {
      window.changes.length = 0;
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'big',
        markers: JSON.stringify([
          { id: 'big', latitude: 0, longitude: 0, title: 'Big', image: { src: 'assets/big.png', width: 128, height: 128 } },
        ]),
      });
    });
    await page.waitForFunction(() => document.querySelector('[data-marker="big"] img') != null, null, { timeout: 3000 });
    const bigBox = await page.evaluate(() => {
      const btn = document.querySelector('[data-marker="big"]');
      const img = btn.querySelector('img');
      btn.style.transition = 'none';
      img.style.transition = 'none';
      const br = btn.getBoundingClientRect();
      const ir = img.getBoundingClientRect();
      // Map center is (300, 300). Unselected top edge is 172; selected 1.06x extends 7.68 px above to 164.32.
      const topEdgeHit = document.elementFromPoint(300, 168)?.closest('.marker')?.dataset.marker ?? null;
      const leftEdgeHit = document.elementFromPoint(300 - 66, 240)?.closest('.marker')?.dataset.marker ?? null;
      return {
        btn: { x: br.x, y: br.y, w: br.width, h: br.height },
        img: { x: ir.x, y: ir.y, w: ir.width, h: ir.height },
        topEdgeHit,
        leftEdgeHit,
      };
    });
    expect(bigBox.img.w).toBeCloseTo(128 * 1.06, 1);
    expect(bigBox.img.h).toBeCloseTo(128 * 1.06, 1);
    expect(bigBox.img.x + bigBox.img.w / 2).toBeCloseTo(300, 1);
    expect(bigBox.img.y + bigBox.img.h).toBeCloseTo(300, 1);
    expect(bigBox.topEdgeHit).toBe('big');
    expect(bigBox.leftEdgeHit).toBe('big');
    await page.mouse.click(300, 168);
    expect(await page.evaluate(() => ({ selected: map.selected, changes: [...window.changes] }))).toEqual({ selected: 'big', changes: [] });

    // 2. Deselecting when the evicted base image fails to reload falls back to the default pin instead of staying broken.
    const cdp = await page.context().newCDPSession(page);
    let failBase = false;
    await page.route('http://exact.test/evict-base.png', async route => {
      if (failBase) {
        await route.fulfill({ status: 500, contentType: 'text/plain', body: 'gone' });
      } else {
        await route.fulfill({ status: 200, contentType: 'image/png', headers: { 'Cache-Control': 'no-store' }, body: pngBytes });
      }
    });
    await page.route('http://exact.test/evict-sel.png', async route => {
      await route.fulfill({ status: 200, contentType: 'image/png', headers: { 'Cache-Control': 'no-store' }, body: pngBytes });
    });
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([
          { id: 'evict', latitude: 0, longitude: 0, title: 'Evict', image: { src: 'assets/evict-base.png', width: 32, height: 40, selected: 'assets/evict-sel.png' } },
        ]),
      });
    });
    await page.waitForFunction(
      () => document.querySelector('[data-marker="evict"] img')?.naturalWidth === 1,
      null,
      { timeout: 3000 },
    );
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'evict' }));
    await page.waitForFunction(
      () => {
        const img = document.querySelector('[data-marker="evict"] img');
        return img?.getAttribute('src') === 'http://exact.test/evict-sel.png' && img.complete && img.naturalWidth === 1;
      },
      null,
      { timeout: 3000 },
    );
    // Evict Chromium's memory and HTTP cache so switching back to base triggers a reload that fails.
    failBase = true;
    await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
    await page.evaluate(() => map.setProps({ ...map.last, selected: '' }));
    await page.waitForFunction(
      () => map.urlState.get('http://exact.test/evict-base.png') === 'failed' && document.querySelectorAll('[data-marker="evict"] svg').length === 1,
      null,
      { timeout: 3000 },
    );
    expect(await page.evaluate(() => ({
      imgs: document.querySelectorAll('[data-marker="evict"] img').length,
      imagesState: map.implementation.state().maps[0].images,
    }))).toEqual({ imgs: 0, imagesState: undefined });
    await cdp.send('Network.setCacheDisabled', { cacheDisabled: false });

    // Re-selecting when an evicted selected variant fails to reload falls back to base scaled 1.06x.
    let failSel2 = false;
    await page.route('http://exact.test/evict-base2.png', async route => {
      await route.fulfill({ status: 200, contentType: 'image/png', headers: { 'Cache-Control': 'no-store' }, body: pngBytes });
    });
    await page.route('http://exact.test/evict-sel2.png', async route => {
      if (failSel2) await route.fulfill({ status: 500, contentType: 'text/plain', body: 'gone' });
      else await route.fulfill({ status: 200, contentType: 'image/png', headers: { 'Cache-Control': 'no-store' }, body: pngBytes });
    });
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'evict2',
        markers: JSON.stringify([
          { id: 'evict2', latitude: 0, longitude: 0, title: 'Evict2', image: { src: 'assets/evict-base2.png', width: 32, height: 40, selected: 'assets/evict-sel2.png' } },
        ]),
      });
    });
    await page.waitForFunction(
      () => {
        const img = document.querySelector('[data-marker="evict2"] img');
        return img?.getAttribute('src') === 'http://exact.test/evict-sel2.png' && img.complete && img.naturalWidth === 1;
      },
      null,
      { timeout: 3000 },
    );
    await page.evaluate(() => map.setProps({ ...map.last, selected: '' }));
    await page.waitForFunction(
      () => {
        const img = document.querySelector('[data-marker="evict2"] img');
        return img?.getAttribute('src') === 'http://exact.test/evict-base2.png' && img.complete && img.naturalWidth === 1;
      },
      null,
      { timeout: 3000 },
    );
    failSel2 = true;
    await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'evict2' }));
    await page.waitForFunction(
      () => map.urlState.get('http://exact.test/evict-sel2.png') === 'failed'
        && document.querySelector('[data-marker="evict2"] img')?.getAttribute('src') === 'http://exact.test/evict-base2.png'
        && Number.parseFloat(document.querySelector('[data-marker="evict2"]')?.style.width) > 33,
      null,
      { timeout: 3000 },
    );
    await cdp.send('Network.setCacheDisabled', { cacheDisabled: false });

    // 3. Removing the last marker referencing an in-flight URL and destroying the map both abort the underlying HTTP download.
    const failedUrls = [];
    const finishedUrls = [];
    page.on('requestfailed', req => failedUrls.push(req.url()));
    page.on('requestfinished', req => finishedUrls.push(req.url()));

    let releaseRemove;
    const removeHeld = new Promise(r => { releaseRemove = r; });
    const removeRequested = new Promise(resolve => {
      page.route('http://exact.test/abort-remove.png', async route => {
        resolve();
        await removeHeld;
        try { await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes }); } catch {}
      });
    });
    const removeAborted = new Promise(resolve => {
      const onFail = req => {
        if (req.url() === 'http://exact.test/abort-remove.png') { page.off('requestfailed', onFail); resolve(); }
      };
      page.on('requestfailed', onFail);
    });
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'rm', latitude: 0, longitude: 0, image: { src: 'assets/abort-remove.png', width: 32, height: 40 } }]),
      });
    });
    await removeRequested;
    await page.evaluate(() => map.setProps({ latitude: '0', longitude: '0', zoomLevel: '15', selected: '', markers: '[]' }));
    await Promise.race([removeAborted, new Promise((_, rej) => setTimeout(() => rej(new Error('abort-remove.png was not aborted on marker removal')), 2000))]);
    releaseRemove();
    expect(failedUrls).toContain('http://exact.test/abort-remove.png');
    expect(finishedUrls).not.toContain('http://exact.test/abort-remove.png');

    let releaseDestroy;
    const destroyHeld = new Promise(r => { releaseDestroy = r; });
    const destroyRequested = new Promise(resolve => {
      page.route('http://exact.test/abort-destroy.png', async route => {
        resolve();
        await destroyHeld;
        try { await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes }); } catch {}
      });
    });
    const destroyAborted = new Promise(resolve => {
      const onFail = req => {
        if (req.url() === 'http://exact.test/abort-destroy.png') { page.off('requestfailed', onFail); resolve(); }
      };
      page.on('requestfailed', onFail);
    });
    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([{ id: 'bye', latitude: 0, longitude: 0, image: { src: 'assets/abort-destroy.png', width: 32, height: 40 } }]),
      });
    });
    await destroyRequested;
    await page.evaluate(() => map.destroy());
    await Promise.race([destroyAborted, new Promise((_, rej) => setTimeout(() => rej(new Error('abort-destroy.png was not aborted on destroy')), 2000))]);
    releaseDestroy();
    expect(failedUrls).toContain('http://exact.test/abort-destroy.png');
    expect(finishedUrls).not.toContain('http://exact.test/abort-destroy.png');
  } finally {
    await browser.close();
  }
});

/** Build a valid grayscale PNG data URL of exact dimensions (compressed, tiny even at 16,385x2). */
function solidPngDataUrl(width, height) {
  const crcTable = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    crcTable[i] = c >>> 0;
  }
  const crc32 = buf => {
    let c = 0xffffffff;
    for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const t = Buffer.from(type, 'ascii');
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length, 0);
    const body = Buffer.concat([t, data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body), 0);
    return Buffer.concat([len, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // 8-bit grayscale
  const raw = Buffer.alloc((width + 1) * height);
  const png = Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 1 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
  return `data:image/png;base64,${png.toString('base64')}`;
}

engineTest.chromium('web agent state matches mounted/pending/loaded/failed marker images and enforces the 16,384 px source-side cap (#3305)', async () => {
  const pngBytes = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
    'base64',
  );
  const assets = {
    'assets/mount.png': solidPngDataUrl(32, 40),
    'assets/held.png': 'http://exact.test/held-state.png',
    'assets/held-sel.png': 'http://exact.test/held-state-sel.png',
    'assets/held-bad.png': 'http://exact.test/held-state-bad.png',
    'assets/max-16384x2.png': solidPngDataUrl(16384, 2),
    'assets/over-16385x2.png': solidPngDataUrl(16385, 2),
    'assets/over-2x16385.png': solidPngDataUrl(2, 16385),
  };
  const browser = await suiteBrowser();
  try {
    // 1. Initial mount registers the map before its first setProps and refreshes state() once the image loads.
    const page = await mapPage(browser, {
      assets,
      extraProps: {
        markers: JSON.stringify([
          { id: 'init-img', latitude: 0, longitude: 0, title: 'Init', image: { src: 'assets/mount.png', width: 32, height: 40 } },
        ]),
      },
    });
    await page.waitForFunction(
      () => document.querySelector('[data-marker="init-img"] img')?.complete && document.querySelector('[data-marker="init-img"] img')?.naturalWidth === 32,
      null,
      { timeout: 3000 },
    );
    const mountState = await page.evaluate(() => map.implementation.state().maps[0]);
    expect(mountState.markers).toEqual(['init-img']);
    expect(mountState.camera).toEqual({ latitude: 0, longitude: 0, zoom: 15 });
    expect(mountState.images?.['init-img']).toMatchObject({ src: 'assets/mount.png', width: 32, height: 40 });

    // 2. While an image request is held open, DOM draws the fallback pin and state().images omits it;
    //    when released, state().images updates on both load and failure.
    let releaseHeld, releaseHeldSel, releaseHeldBad;
    const heldReady = new Promise(r => { releaseHeld = r; });
    const heldSelReady = new Promise(r => { releaseHeldSel = r; });
    const heldBadReady = new Promise(r => { releaseHeldBad = r; });
    const heldReq = new Promise(resolve => {
      page.route('http://exact.test/held-state.png', async route => {
        resolve();
        await heldReady;
        await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes });
      });
    });
    const heldSelReq = new Promise(resolve => {
      page.route('http://exact.test/held-state-sel.png', async route => {
        resolve();
        await heldSelReady;
        await route.fulfill({ status: 200, contentType: 'image/png', body: pngBytes });
      });
    });
    const heldBadReq = new Promise(resolve => {
      page.route('http://exact.test/held-state-bad.png', async route => {
        resolve();
        await heldBadReady;
        await route.fulfill({ status: 500, contentType: 'text/plain', body: 'boom' });
      });
    });

    await page.evaluate(() => {
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: '',
        markers: JSON.stringify([
          { id: 'held', latitude: 0, longitude: 0, title: 'Held', image: { src: 'assets/held.png', width: 32, height: 40, selected: 'assets/held-sel.png' } },
          { id: 'held-bad', latitude: 0, longitude: 0.002, title: 'Bad', image: { src: 'assets/held-bad.png', width: 32, height: 40 } },
        ]),
      });
    });
    await Promise.all([heldReq, heldBadReq]);

    const whilePending = await page.evaluate(() => ({
      heldSvg: document.querySelectorAll('[data-marker="held"] svg').length,
      heldImg: document.querySelectorAll('[data-marker="held"] img').length,
      state: map.implementation.state().maps[0],
    }));
    expect(whilePending.heldSvg).toBe(1);
    expect(whilePending.heldImg).toBe(0);
    expect(whilePending.state.markers).toEqual(['held', 'held-bad']);
    expect(whilePending.state.images).toBeUndefined();

    releaseHeld();
    releaseHeldBad();
    await page.waitForFunction(() => map.urlProbes.size === 0 && document.querySelector('[data-marker="held"] img') != null, null, { timeout: 3000 });
    const afterBase = await page.evaluate(() => map.implementation.state().maps[0]);
    expect(afterBase.images?.held).toMatchObject({ src: 'assets/held.png', width: 32, height: 40 });
    expect(afterBase.images?.held?.selected).toBeUndefined();
    expect(afterBase.images?.['held-bad']).toBeUndefined();

    // Selecting while selected variant is held open omits selected in state() until loaded.
    await page.evaluate(() => map.setProps({ ...map.last, selected: 'held' }));
    await heldSelReq;
    expect(await page.evaluate(() => map.implementation.state().maps[0].images?.held?.selected)).toBeUndefined();
    releaseHeldSel();
    await page.waitForFunction(
      () => document.querySelector('[data-marker="held"] img')?.getAttribute('src') === 'http://exact.test/held-state-sel.png',
      null,
      { timeout: 3000 },
    );
    expect(await page.evaluate(() => map.implementation.state().maps[0].images?.held?.selected)).toBe('assets/held-sel.png');

    // 3. Source-size boundary: 16,384x2 draws as an image; 16,385x2 and 2x16,385 fall back to the default pin,
    //    and a 16,385x2 selected variant falls back to base scaled 1.06x.
    await page.evaluate(() => {
      window.warnings.length = 0;
      map.setProps({
        latitude: '0', longitude: '0', zoomLevel: '15', selected: 'over-sel',
        markers: JSON.stringify([
          { id: 'ok-16384', latitude: 0, longitude: 0, title: 'OK', image: { src: 'assets/max-16384x2.png', width: 32, height: 40 } },
          { id: 'over-w', latitude: 0, longitude: 0.001, title: 'Over W', image: { src: 'assets/over-16385x2.png', width: 32, height: 40 } },
          { id: 'over-h', latitude: 0, longitude: 0.002, title: 'Over H', image: { src: 'assets/over-2x16385.png', width: 32, height: 40 } },
          { id: 'over-sel', latitude: 0, longitude: 0.003, title: 'Over Sel', image: { src: 'assets/mount.png', width: 32, height: 40, selected: 'assets/over-16385x2.png' } },
        ]),
      });
    });
    await page.waitForFunction(() => map.urlProbes.size === 0 && document.querySelector('[data-marker="ok-16384"] img') != null, null, { timeout: 3000 });
    const boundary = await page.evaluate(() => ({
      okImg: document.querySelectorAll('[data-marker="ok-16384"] img').length,
      overWSvg: document.querySelectorAll('[data-marker="over-w"] svg').length,
      overWImg: document.querySelectorAll('[data-marker="over-w"] img').length,
      overHSvg: document.querySelectorAll('[data-marker="over-h"] svg').length,
      overHImg: document.querySelectorAll('[data-marker="over-h"] img').length,
      overSelW: document.querySelector('[data-marker="over-sel"]')?.getBoundingClientRect().width ?? 0,
      images: map.implementation.state().maps[0].images,
      warnings: [...window.warnings],
    }));
    expect(boundary.okImg).toBe(1);
    expect(boundary.overWSvg).toBe(1);
    expect(boundary.overWImg).toBe(0);
    expect(boundary.overHSvg).toBe(1);
    expect(boundary.overHImg).toBe(0);
    expect(boundary.overSelW).toBeCloseTo(32 * 1.06, 1);
    expect(boundary.images?.['ok-16384']).toMatchObject({ src: 'assets/max-16384x2.png', width: 32, height: 40 });
    expect(boundary.images?.['over-w']).toBeUndefined();
    expect(boundary.images?.['over-h']).toBeUndefined();
    expect(boundary.images?.['over-sel']?.selected).toBeUndefined();
    expect(boundary.warnings.some(w => w.includes('image.src') && w.includes('16384'))).toBe(true);
    expect(boundary.warnings.some(w => w.includes('image.selected') && w.includes('16384'))).toBe(true);
  } finally {
    await browser.close();
  }
});
