// LLP 1115.000 D4 part B: one neutral web presentation in Chrome, Firefox and WebKit.
// The role and metric censuses hold the sheet to the schema; the browser oracle
// keeps the same geometry, colours and author precedence in all three engines.
import { test, expect } from 'bun:test';
import { withLook, appleColors } from '../look.mjs';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { glueCase, glueDeclarations, hostFixtureFile as readFileSync } from './glue-fixture.mjs';
import { decodePng } from '../../../scripts/png.mjs';
import { existsSync, readdirSync, statSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { EXE } from '../../../scripts/paths.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';

const engineTest = await engineTests();

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const shell = read('../index.html'), neutral = read('../neutral.css');
// The neutral look alone, its roles the neutral column's: the Apple colours a build lays over it, in every
// browser, are apple-colors.test.mjs's
const sheet = () => withLook(shell).match(/<style>([\s\S]*?)<\/style>/)[1].replace(appleColors(), '');
// A fixture's script sets `window.ready` as it ends. One that throws, or does not parse, fails the test with its error.
// The promise resolves to the errors the page reports after that, for a test to find empty at its end.
const ready = (page, html, errors = []) => Promise.race([page.setContent(html).then(() => page.waitForFunction('window.ready === true')).then(() => errors),
  new Promise((_, reject) => page.on('pageerror', (error) => { errors.push(String(error)); reject(error); }))]);

test('a build composes the neutral sheet, then Apple\'s colours, after the browser resets', () => {
  expect(withLook(shell)).toBe(shell.replace('</style>', () => neutral + appleColors() + '</style>'));
});

test('route header geometry is the schema\'s neutral default, its top padded by the route\'s inset', () => {
  const rows = JSON.parse(read('../../../kernel/tables/schema.json')).metrics;
  const value = (name) => rows.find(([n]) => n === `header-${name}`).at(-1);
  const px = (name) => value(name) === 0 ? '0' : `${value(name)}px`;
  const rule = shell.match(/:where\(#exact-root [^\n{]+ > header:where\(:not\(\[data-exact-site\], \[data-exact-said~="appearance"\]\)\)\) \{([^}]+)\}/)[1];
  const declarations = Object.fromEntries([...rule.matchAll(/([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2]]));
  expect(declarations).toEqual({ position: value('position'), top: px('top'), 'min-height': px('min-height'), padding: `calc(${px('padding-block')} + var(--exact-safe-area-inset-top)) max(${px('padding-inline')}, var(--exact-safe-area-inset-right)) ${px('padding-block')} max(${px('padding-inline')}, var(--exact-safe-area-inset-left))` });
  expect([...shell.matchAll(/ > header:where\(:not\(\[data-exact-site\], \[data-exact-said~="appearance"\]\)\)\) \{ padding-top: ([^;]+); \}/g)].map((m) => m[1])).toEqual([px('padding-block'), px('padding-block')]); // the bars that pad by no band: a `navigationBar="none"` route's, a browser popover's
});

test('the neutral sheet\'s colours are the role table\'s neutral column', () => {
  const rows = JSON.parse(read('../../../kernel/tables/schema.json')).colors;
  const pair = new Map(rows.map(([name, , , , , , light, dark]) => [name, `light-dark(${light.padEnd(9, 'f')}, ${dark.padEnd(9, 'f')})`]));
  const root = /:root \{([^}]*)\}/.exec(neutral)[1];
  const defined = new Map([...root.matchAll(/--exact-([a-z-]+): (light-dark\([^)]*\))/g)].map((m) => [m[1], m[2]]));
  // A role by its own name; a CSS system colour the sheet needs as a value by its name in lower case.
  const role = (name) => pair.get(name) ?? pair.get({ 'gray-text': 'GrayText', 'field-text': 'FieldText' }[name]);
  for (const [name, value] of defined) expect([name, value]).toEqual([name, role(name)]);
  // Every role named by either sheet is defined in the neutral column.
  const named = new Set([...(shell + neutral).matchAll(/var\(--exact-([a-z-]+)/g)].map((m) => m[1]).filter((name) => role(name)));
  expect([...named].filter((name) => !defined.has(name))).toEqual([]);
  expect([...defined.keys()].filter((name) => !named.has(name))).toEqual([]);
  // No other colour is written in it: a shadow's black and the transparent ends of a gradient aside.
  const body = neutral.replace(/:root \{[^}]*\}/, '').replace(/\/\*[\s\S]*?\*\//g, '').replace(/url\("[^"]*"\)/g, '');
  expect(body.match(/#[0-9a-f]{3,8}\b/gi)?.filter((hex) => !['#0000', '#fff'].includes(hex)) ?? []).toEqual([]);
});

// LLP 1115.000 D17: the look's metrics are rows of the schema (`metrics`, the neutral column), which the kernel sizes
// a control by and a host that paints its own controls draws from. The sheet stays CSS a person reads, so this holds
// it to the table both ways: every length it writes is a row's, on a property that row is written on, and every row
// is written. A length that follows from rows (a pill's radius, a thumb's travel) is named beside its reason.
test('the neutral sheet\'s lengths and ratios are the metric table\'s neutral column', () => {
  // A row's neutral value is its third cell when it has three, else its sixth; a row whose neutral value is unset is
  // another look's own (Android's Material rows) and no sheet's here.
  const neutralCell = (row) => (row.length === 3 ? row[2] : row[5]);
  const schema = JSON.parse(read('../../../kernel/tables/schema.json'));
  const rows = schema.metrics
    .filter((row) => !row[1].startsWith('style') && neutralCell(row) !== 'unset'); // `style` and `style length`: the grouped sheet's
  const value = new Map(rows.map((row) => [row[0], neutralCell(row)]));
  const length = (name) => { const v = value.get(name); return typeof v === 'number' ? `${v}px` : v.replace(/^0\./, '.'); };
  // The properties each length is written on.
  const WHERE = {
    'control-height': ['min-height', 'height', 'padding-inline-end', '--exact-button-floor', '--exact-color-size'], 'control-height-coarse': ['min-height', 'height', '--exact-button-floor', '--exact-color-size', '--exact-field-padding-block', '--exact-select-height'],
    'control-radius': ['border-radius'], 'surface-radius': ['border-radius'], 'sheet-wide-radius': ['border-radius'], 'mark-radius': ['border-radius'], 'segment-radius': ['border-radius'],
    'control-line': ['border', 'border-top', 'border-bottom', 'border-inline-start', 'border-inline-end', 'border-block-width', 'border-inline-width', '--exact-field-padding-block', '--exact-select-height', '--exact-select-line-height', '--exact-raised', '--exact-modal', 'box-shadow'], // a list row's separator is a line in its box
    'focus-ring-offset': ['outline-offset'],
    'mark-size': ['width', 'height', 'background'], 'mark-size-coarse': ['width', 'height', '--exact-mark-size'],
    'switch-width': ['width', '--exact-switch-width', '--exact-switch-inline'], 'switch-height': ['height', '--exact-switch-height', '--exact-switch-offset'], 'range-height': ['height', '--exact-range-height'], 'range-track': ['height'], 'range-thumb-line': ['border'],
    'button-padding-block': ['padding-block'], 'button-padding-inline': ['padding', 'padding-inline'], 'button-padding-inline-symbol': ['padding-inline'],
    'field-padding-block': ['padding'], 'field-padding-block-coarse': ['padding-block', '--exact-field-padding-block'], 'field-padding-inline': ['padding'],
    'file-padding-block': ['padding'], 'file-gap': ['margin-inline-end'],
    'segmented-padding': ['padding'], 'segment-padding-block': ['padding-block'], 'segment-padding-inline': ['padding-inline'], 'segment-height-coarse': ['min-height'],
    'segment-shadow-y': ['box-shadow'], 'segment-shadow-blur': ['box-shadow'],
    'tabbar-height': ['min-height'], 'tabbar-padding-block': ['padding-block', 'min-height', '--exact-tab-padding-block'], 'tabbar-padding-inline': ['padding-inline'], 'tabbar-clearance': ['--exact-tab-bar-lift'], 'tabbar-font': ['font-size'],
    'tabbar-badge-height': ['min-width', 'height'], 'tabbar-badge-padding': ['padding-inline', 'margin-inline-start'], 'tabbar-badge-font': ['font-size'],
    'button-image-gap': ['--exact-button-column-gap', '--exact-button-row-gap'],
    'tabbar-symbol': ['width', 'height'], 'tabbar-gap': ['--exact-button-space-height'],
    'sidebar-row-height': ['min-height'], 'sidebar-symbol': ['width', 'height'], 'sidebar-gap': ['--exact-button-space-width'],
    'back-padding-start': ['padding'], 'back-padding-end': ['padding'], 'bar-symbol-size': ['font-size'],
    'alert-width': ['width'], 'alert-margin': ['width'], 'alert-padding': ['padding'], 'alert-gap': ['gap'], 'alert-action-gap': ['gap'],
    'alert-title': ['font-size'], 'alert-message-gap': ['margin-bottom', 'margin-top'], 'alert-scroll-gutter': ['padding-inline-end'],
    'menu-min-width': ['min-width'], 'menu-max-width': ['max-width'], 'menu-margin': ['max-width', 'max-height'], 'menu-padding': ['padding'], 'menu-offset': ['margin'], 'popover-padding': ['padding'], 'popover-margin': ['margin', 'margin-left'],
    'menu-row-height': ['min-height'], 'menu-row-padding-block': ['padding', 'padding-block'], 'menu-row-padding-inline': ['padding', 'padding-inline', 'padding-inline-start'], 'menu-row-gap': ['--exact-button-space-width', 'margin-inline-end', 'padding-inline-start', 'margin-inline-start'],
    'sheet-wide': ['@media'], 'sheet-width': ['width'], 'sheet-height': ['height', 'max-height'], 'sheet-margin': ['width', 'height', 'max-height', '--exact-sheet-stack-room'], 'sheet-top': ['inset', 'max-height', 'top'], 'sheet-stack-offset': ['top', '--exact-sheet-stack-offset', '--exact-sheet-step-rise', 'grid-template-rows'], 'sheet-wide-step-inset': ['--exact-sheet-step-scale'], 'sheet-compact-height': ['@media'],
    'sheet-padding': ['padding', 'margin', 'margin-inline-end', 'padding-inline-end'], 'sheet-gap': ['padding', 'margin'], 'sheet-action-gap': ['margin'],
    'list-row-inset': ['padding-left', 'padding-right'],
    'raised-shadow-y': ['--exact-raised'], 'raised-shadow-blur': ['--exact-raised'], 'modal-shadow-y': ['--exact-modal'], 'modal-shadow-blur': ['--exact-modal'],
  };
  // The look keeps this one from the shell's sheet, which is where it is written.
  const SHELL = { 'select-padding-end': ['padding-inline'] };
  // What follows from rows, or is no metric.
  const half = (name, unit) => `${value.get(name) / 2}${unit}`.replace(/^0\./, '.');
  // The large title's size at the web's 16 px root, from the text style table.
  const largeTitle = schema.textStyles.find(([name]) => name === 'large-title')[5][schema.textStyleBodies.indexOf(16)];
  const DERIVED = {
    '@media': [`${2 * value.get('sheet-wide')}px`], // two wide widths: a folded window under them has a segment that is not wide
    'min-height': [`${2 * value.get('segmented-padding')}px`], // a segment is the control's height less the track's padding either side
    'border-radius': ['1em', half('range-track', 'px'), `${parseFloat(value.get('tabbar-badge-height')) / 2}rem`.replace(/^0\./, '.')], // the switch and a tab's badge are pills (any radius of half its height or more); the track's ends are round
    'margin-top': [half('range-track', 'px'), '.625em'], // a range's thumb is centred on its track: half the track less half the thumb
    'background-position': ['1em'], // the thumb travels the track's width less its height
    'box-shadow': ['64px'], // a hovered row's wash reaches the card's edge, past any inset a row has
    'font-size': ['1em'], // an alert's message is the body size
    'margin-block': [`${largeTitle / 16}rem`], // a bar's level-1 title takes the large title's line
    'margin': ['.5em', '1rem', '1em', half('menu-margin', 'px')], '--exact-symbol-away': ['.5em'], '--exact-symbol-toward': ['.5em'], // a button's symbol overhangs its 1em place by half its growth (a bar item's, its 1rem place); a menu keeps half its viewport margin on each side
    '--exact-button-block-inset': ['.125em'], // a written height keeps room for a titled button's symbol's ink past its place
    'width': ['1em'], 'height': ['1em'], '--exact-select-height': ['1em'], '--exact-mark-size': [`${parseFloat(value.get('mark-size-coarse')) * 16}px`], '--exact-range-height': [`${parseFloat(value.get('range-height')) * 16}px`], '--exact-switch-height': [`${parseFloat(value.get('switch-height')) * 16}px`], '--exact-switch-width': [`${parseFloat(value.get('switch-height')) * 16}px`], // a bar item's symbol is its em square; sized coarse controls hold their 16 px body floor
    'overflow-clip-margin': ['.5em'], // a generated sheet title keeps the same ink margin as a text title
    'mask': ['1em'], // a checked menu row's checkmark is drawn in its font's em square
    'padding-inline-start': ['1em'], 'margin-inline-start': ['1em'], 'top': ['.5em', half('menu-margin', 'px')], 'right': [half('menu-margin', 'px')], 'bottom': [half('menu-margin', 'px')], // a raster row reserves the mark's square and centres it vertically; clamped menus keep half their viewport margin off each edge
  };
  const lengths = (text) => [...text.matchAll(/(?<![\w.#])(\d*\.?\d+)(px|rem|em)\b/g)].map((m) => m[0]).filter((token) => parseFloat(token) !== 0);
  const declarations = (css) => {
    const clean = css.replace(/\/\*[\s\S]*?\*\//g, '').replace(/url\("[^"]*"\)|"[^"]*"|'[^']*'/g, ''), stack = [], bodies = [];
    for (const ch of clean) {
      if (ch === '{') { if (stack.length) { const t = stack.at(-1), i = t.lastIndexOf(';'); stack[stack.length - 1] = i < 0 ? '' : t.slice(0, i + 1); } stack.push(''); }
      else if (ch === '}') { if (stack.length) bodies.push(stack.pop()); } else if (stack.length) stack[stack.length - 1] += ch;
    }
    return bodies.flatMap((b) => [...b.matchAll(/(?:^|;)\s*([-\w]+)\s*:\s*([^;]+)/g)].map((m) => [m[1], m[2]])).concat([...clean.matchAll(/@media\s+([^{}]+)\{/g)].map((m) => ['@media', m[1]]));
  };
  const census = (css, where) => {
    const allowed = new Map(), written = new Set(), stray = [];
    for (const [name, properties] of Object.entries(where)) for (const p of properties) allowed.set(p, [...(allowed.get(p) ?? []), [name, length(name)]]);
    for (const [property, text] of declarations(css)) for (const token of lengths(text)) { const of = (allowed.get(property) ?? []).filter(([, v]) => v === token); of.forEach(([n]) => written.add(n)); if (!of.length && !(where === WHERE && DERIVED[property]?.includes(token))) stray.push(`${property}: ${token}`); }
    return { written, stray: [...new Set(stray)] };
  };
  expect(declarations('.a { padding: 13px; &:hover { margin: 17px; } color: red; }')).toEqual([['margin', '17px'], ['padding', '13px'], ['color', 'red']]);
  const sheetCensus = census(neutral, WHERE);
  expect([sheetCensus.stray, Object.keys(WHERE).filter((n) => !sheetCensus.written.has(n)), Object.keys(SHELL).filter((n) => !census(shell, SHELL).written.has(n)), rows.filter(([n, k]) => k === 'length' && !WHERE[n] && !SHELL[n]).map(([n]) => n)]).toEqual([[], [], [], []]);

  // The ratios: how each is spelled where the sheet writes it (the shell's sheet for a select's own line).
  const percent = (name) => `${Math.round(value.get(name) * 100)}%`, alpha = (name) => String(value.get(name)).replace(/^0\./, '.');
  const RATIO = {
    'control-line-alpha': `--exact-line: color-mix(in srgb, rgb(from var(--exact-label) r g b / 1) ${percent('control-line-alpha')}, transparent)`,
    'mark-dot': `radial-gradient(circle closest-side, currentColor ${percent('mark-dot')},`,
    'mark-disabled-alpha': `:disabled { opacity: ${alpha('mark-disabled-alpha')}; }`,
    'button-tint-alpha': `{ background-color: color-mix(in srgb, var(--exact-accent, AccentColor) ${percent('button-tint-alpha')}, transparent); }`,
    'button-hover-tinted': `--exact-button-hover: color-mix(in srgb, var(--exact-accent, AccentColor) ${percent('button-hover-tinted')}, transparent)`,
    'button-hover-filled': `currentColor calc(${percent('button-hover-filled')} * (1 - var(--exact-button-highlight)))`,
    'button-pressed-tinted': `--exact-wash: color-mix(in srgb, color-mix(in srgb, var(--exact-accent, AccentColor) ${percent('button-pressed-tinted')}, transparent)`,
    'button-pressed-alpha': [`calc(100% - var(--exact-button-highlight) * ${100 - parseFloat(percent('button-pressed-alpha'))}%)`, `opacity: calc(1 - .${100 - parseFloat(percent('button-pressed-alpha'))} * var(--exact-button-highlight))`],
    'button-pressed-lighten': [`#fff calc(var(--exact-button-highlight) * ${percent('button-pressed-lighten')})`, `#fff calc(var(--exact-button-highlight) * ${percent('button-pressed-lighten')}), transparent)`],
    'bar-hover-alpha': `{ opacity: var(--exact-hover-dim, ${alpha('bar-hover-alpha')}); }`,
    'select-line-height-coarse': `--exact-control-line-height: ${value.get('select-line-height-coarse')};`,
    'switch-thumb': `radial-gradient(circle closest-side, currentColor ${percent('switch-thumb')},`,
    'segment-shadow-alpha': `box-shadow: 0 1px 2px rgb(0 0 0 / ${alpha('segment-shadow-alpha')});`,
    'raised-shadow-alpha': `--exact-raised: 0 0 0 1px var(--exact-separator), 0 4px 12px rgb(0 0 0 / ${alpha('raised-shadow-alpha')});`,
    'modal-shadow-alpha': `--exact-modal: 0 0 0 1px var(--exact-separator), 0 16px 48px rgb(0 0 0 / ${alpha('modal-shadow-alpha')});`,
    'scrim-alpha': `--exact-scrim: rgb(0 0 0 / ${alpha('scrim-alpha')});`,
    'sheet-step-scale': `{ scale: ${alpha('sheet-step-scale')}; transform-origin: 50% 0; }`, 'sheet-covered-shade': `[data-exact-covered]::after { opacity: ${alpha('sheet-covered-shade')}; }`,
    'symbol-scale': `{ --exact-symbol-scale: ${value.get('symbol-scale')}; }`,
    'button-symbol-scale': `{ --exact-symbol-scale: ${value.get('button-symbol-scale')}; margin: calc(`,
  };
  for (const [name, spelled] of Object.entries(RATIO)) expect([name, [spelled].flat().every((s) => neutral.includes(s))]).toEqual([name, true]);
  // The one ratio the table does not hold: iOS's large-title line height, about 41 pt for 34 pt, which a bar's
  // level-1 title takes at the large title's size.
  expect(neutral.includes(`margin-block: max(0px, (var(--exact-large-title-size, ${largeTitle / 16}rem) * 1.2 - 1lh) / 2);`)).toBe(true);
  expect(shell.includes(`line-height: var(--exact-control-line-height); --exact-control-line-height: ${value.get('select-line-height')};`)).toBe(true);
  // A field's line is one height, a button's title its font's own line, and a title one weight, wherever the sheets
  // write them: a select's own line aside, and a menu's rows, which are regular.
  const all = (css, property) => [...new Set(declarations(css).filter(([p]) => p === property).map(([, v]) => v.trim()))];
  expect(all(neutral, 'line-height').sort()).toEqual([String(value.get('control-line-height')), 'normal', 'var(--exact-control-line-height)']);
  // Every symbol's scale is one of the two rows: a bar item's restates the image's.
  expect(all(neutral, '--exact-symbol-scale').sort()).toEqual([String(value.get('symbol-scale')), String(value.get('button-symbol-scale'))]);
  expect(all(neutral, 'font-weight').sort()).toEqual(['400', String(value.get('control-weight'))]);
  expect(shell.includes(`font-weight: ${value.get('control-weight')}; --exact-said-font-weight: ; border-radius: var(--exact-control-radius, calc(${length('control-radius')} * var(--exact-curve-reach))); corner-shape: var(--exact-control-curve, var(--exact-curve));`)).toBe(true);
  expect(rows.filter(([name, kind]) => kind === 'number' && !RATIO[name] && !['control-line-height', 'control-weight', 'select-line-height'].includes(name)).map(([name]) => name)).toEqual([]);
});

// Touch sizes follow the device, whichever pointer it uses now (`any-pointer`, Media Queries 4 §5.3), so no control
// resizes as a mouse comes or goes; the agent's check asks for a touch target by the same rule.
test('the neutral sheet sizes for touch by the device, not the current pointer', () => {
  expect(read('../neutral.css').match(/@media[^{]*pointer[^{]*/g).filter((q) => q.trim() !== '@media (any-pointer: coarse)')).toEqual([]);
  expect(read('../../web-js/check.js').match(/\([a-z-]*pointer: coarse\)/g)).toEqual(['(any-pointer: coarse)']);
});

// The page each browser draws: one of each control.
const fixture = `
<div id="exact-root">
  <main navigationKey="1" navigationBack="back" id="nav" style="display:flex;flex-direction:column;height:240px;position:relative">
    <div role="tabpanel" id="p1" style="flex:1;position:relative;color:rgb(255, 0, 0)">
      <div navigationKey="1" id="route"><header id="bar"><h1>Inbox</h1><button type="button" data-native data-button-style="bordered" id="bar-button" style="display:grid"><span data-exact-text>Edit</span></button><button type="button" id="bar-plain" style="width:44px;height:44px"></button><button type="button" id="bar-said" style="width:44px;height:44px;--exact-hover-dim:1"></button><button type="button" id="bar-own" data-exact-on="press pointerdown" style="width:44px;height:44px;opacity:.5"></button></header></div>
      <div navigationKey="2" navigationPresentation="modal" id="sheet" style="position:absolute;inset:0;display:flex;flex-direction:column;visibility:hidden"><header><h2>New</h2></header><div style="height:120px"></div></div>
    </div>
    <div role="tablist" id="tabs" style="display:flex"><button type="button" role="tab" aria-controls="p1" aria-selected="true" data-native data-button-style="bordered" id="tab" style="display:grid;flex:1"><span data-exact-text>Inbox</span></button></div>
  </main>
  <div id="said" style="color:rgb(255, 0, 0)">
    <div style="display:flex;justify-content:space-between"><button type="button" data-native data-button-style="bordered" popovertarget="menu" id="invoker" style="display:grid"><span data-exact-text>Menu</span></button><button type="button" data-native data-button-style="bordered" popovertarget="chooser" id="chooser-invoker" style="display:grid"><span data-exact-text>Open in</span></button><button type="button" data-native data-button-style="bordered" commandfor="chooser" command="show-popover" id="chooser-command" style="display:grid"><span data-exact-text>Open with</span></button><button type="button" data-native data-button-style="bordered" popovertarget="asked" id="asked-invoker" style="display:grid"><span data-exact-text>Remove</span></button><button type="button" data-native data-button-style="bordered" popovertarget="named" id="named-invoker" style="display:grid"><span data-exact-text>Rename</span></button><button type="button" data-native data-button-style="bordered" popovertarget="kept" id="kept-invoker" style="display:grid"><span data-exact-text>Share</span></button><button type="button" data-native data-button-style="bordered" popovertarget="menu" id="invoker-end" style="display:grid"><span data-exact-text>More</span></button></div>
    <div id="held" style="height:40px"></div>
    <button type="button" data-native data-button-style="bordered" id="bordered" style="display:grid"><span data-exact-text>Button</span></button>
    <button type="button" data-native data-button-style="filled" id="filled" style="display:grid"><span data-exact-text>Button</span></button>
    <button type="button" data-native data-button-style="gray" id="gray" style="display:grid"><span data-exact-text>Button</span></button>
    <button type="button" data-native data-button-style="plain" id="plain" style="display:grid"><span data-exact-text>Manage</span></button><button type="button" data-native data-button-style="borderless" id="borderless" style="display:grid"><span data-exact-text>Manage</span></button><button type="button" data-native data-button-style="plain" id="plain-paint" style="display:grid;--exact-press-opacity-to:.5"><span data-exact-text>Manage</span></button><button type="button" data-native data-button-style="plain" id="plain-scale" style="display:grid;--exact-press:.9"><span data-exact-text>Manage</span></button><button type="button" data-native data-button-style="plain" disabled id="plain-off" style="display:grid"><span data-exact-text>Manage</span></button>
    <button type="button" data-native data-button-style="gray" id="small" style="display:grid;--exact-control-font-size:0.875rem;--exact-touch-floor:0px"><span data-exact-text>Small</span></button>
    <button type="button" data-native data-button-style="gray" id="medium" style="display:grid;--exact-control-font-size:1rem"><span data-exact-text>Medium</span></button>
    <button type="button" data-native data-button-style="gray" id="large" style="display:grid;--exact-control-font-size:1.125rem"><span data-exact-text>Large</span></button>
    <button type="button" data-native data-button-style="bordered" data-destructive="true" id="destructive" style="display:grid"><span data-exact-text>Delete</span></button>
    <button type="button" data-native data-button-style="filled" disabled id="disabled" style="display:grid"><span data-exact-text>Button</span></button>
    <div style="accent-color:rgb(255, 221, 0);--exact-accent:rgb(255, 221, 0)"><button type="button" data-native data-button-style="filled" id="authored" style="display:grid"><span data-exact-text>Button</span></button></div>
    <input data-native id="field" value="Ada"><input data-native id="field-said" value="Ada" style="color:rgb(0, 128, 0)">
    <select id="select"><option>One</option></select><input type="date" data-exact-field id="date" value="2026-10-11">
    <input type="checkbox" data-exact-control id="check"><input type="checkbox" data-exact-control checked id="checked"><input type="checkbox" id="own" style="appearance:none">
    <input type="radio" data-exact-control checked id="radio"><input type="checkbox" switch data-exact-switch id="switch"><input type="checkbox" switch data-exact-switch checked id="switch-on">
    <div data-exact-progress id="spinner" style="display:grid;width:20px;height:20px"></div><div data-exact-progress data-exact-said="color" id="spinner-said" style="display:grid;width:20px;height:20px"></div>
    <div role="radiogroup" id="segments" style="display:flex"><button type="button" role="radio" aria-checked="true" data-native data-button-style="bordered" id="chosen" style="display:grid"><span data-exact-text>Day</span></button><button type="button" role="radio" aria-checked="false" data-native data-button-style="bordered" id="segment" style="display:grid"><span data-exact-text>Week</span></button></div>
    <div data-exact-on="press" id="pressable" style="width:120px;height:40px"></div>
    <button data-exact-said="background-color" id="filled" style="width:120px;height:40px;background-color:#2f6b3f;color:#ffffff">Add</button>
    <div data-exact-text id="paragraph">A <a data-view href="/x" id="inline">link</a> in it.</div>
    <div data-liststyle="inset-grouped" id="list" style="background-color:var(--exact-background)"><section><div id="card" style="border-radius:12px;background-color:var(--exact-background);border:1px solid var(--exact-separator)"><div>Row</div></div><div id="empty-card" style="border:1px solid var(--exact-separator)"><!----></div></section></div>
    <div data-liststyle="inset-grouped" data-exact-said="background-color" id="list-said" style="background-color:rgb(1, 2, 3)"></div>
    <div role="list" data-listrows="true" id="rows" style="width:300px"><div id="row-1" style="height:44px">One</div><div id="row-2" data-exact-on="press" tabindex="0" style="height:44px">Two</div><div id="row-own" data-exact-said="border-bottom" style="height:44px;border-bottom:2px solid red">Its own line</div><div id="row-before" style="height:44px">Before a row with a top edge</div><div id="row-top" data-exact-said="border-top" style="height:44px;border-top:2px solid red">Its own top edge</div><div id="row-last" style="height:44px">Last</div></div>
    <div role="list" data-listrows="true" id="windowed" style="width:300px"><div aria-hidden="true" id="spacer" style="height:10px"></div><div role="listitem" data-listitemkey="a" id="cell-a"><div style="height:44px">A</div></div><div role="listitem" data-listitemkey="b" id="cell-b"><div data-exact-said="border-bottom" style="height:44px;border-bottom:1px solid red">B</div></div><div role="listitem" data-listitemkey="c" id="cell-c"><div style="height:44px">C</div></div></div>
    <div role="list" id="rows-none" style="width:300px"><div id="none-1" data-exact-on="press" style="height:44px">The author's</div><div style="height:44px">rows</div></div>
  </div>
  <div popover="auto" role="alertdialog" aria-label="Open in" id="chooser" style="display:flex;flex-direction:column"><button type="button" data-native data-button-style="bordered" data-exact-on="press" popovertarget="chooser" popovertargetaction="hide" id="choice" style="display:grid"><span data-exact-text>Maps</span></button><button type="button" data-native data-button-style="bordered" data-exact-on="press" popovertarget="chooser" popovertargetaction="hide" id="choice-2" style="display:grid"><span data-exact-text>Google Maps</span></button><button type="button" data-native data-button-style="bordered" popovertarget="chooser" popovertargetaction="hide" id="choice-cancel" style="display:grid"><span data-exact-text>Cancel</span></button></div>
  <div popover="auto" role="alertdialog" aria-label="Remove?" id="asked" style="display:flex;flex-direction:column"><div data-exact-text>It cannot be undone.</div><button type="button" data-native data-button-style="bordered" data-exact-on="press" popovertarget="asked" popovertargetaction="hide" id="asked-remove" style="display:grid"><span data-exact-text>Remove</span></button><button type="button" data-native data-button-style="bordered" popovertarget="asked" popovertargetaction="hide" id="asked-cancel" style="display:grid"><span data-exact-text>Cancel</span></button></div>
  <div popover="manual" role="alertdialog" aria-label="Share" id="kept" style="display:flex;flex-direction:column"><button type="button" data-native data-button-style="bordered" data-exact-on="press" popovertarget="kept" popovertargetaction="hide" id="kept-mail" style="display:grid"><span data-exact-text>Mail</span></button><button type="button" data-native data-button-style="bordered" popovertarget="kept" popovertargetaction="hide" id="kept-cancel" style="display:grid"><span data-exact-text>Cancel</span></button></div>
  <div popover="auto" role="alertdialog" aria-label="Rename" id="named" style="display:flex;flex-direction:column"><input data-native id="name"><button type="button" data-native data-button-style="bordered" data-exact-on="press" popovertarget="named" popovertargetaction="hide" id="named-save" style="display:grid"><span data-exact-text>Save</span></button></div>
  <div popover="auto" role="menu" id="menu" style="display:flex;flex-direction:column"><button type="button" data-native data-button-style="bordered" id="item" style="display:grid"><span data-exact-text>Rename</span></button><button type="button" data-native data-button-style="bordered" data-destructive="true" id="item-delete" style="display:grid"><span data-exact-text>Delete</span></button></div>
  <dialog id="alert" role="alertdialog" aria-label="Sure?"><div data-exact-text>It cannot be undone.</div><button type="button" data-native data-button-style="bordered" data-destructive="true" id="delete" style="display:grid"><span data-exact-text>Delete</span></button><button type="button" data-native data-button-style="bordered" id="cancel" style="display:grid"><span data-exact-text>Cancel</span></button></dialog>
</div>`;
// A menu whose own rows can be checked (LLP 1021 D3's checkmark): a leading column on each of its rows, a mark painted
// in a checked row's ink, and labels aligned past a written width or padding; a nested menu's rows are its own.
// host/web/tests/menu-checks.test.mjs runs the same through both runtimes, with the rows the host writes.
const checkRow = (id, role, label, attrs = '', style = '') => `<button type="button" role="${role}" data-native data-button-style="bordered" ${attrs} id="${id}" style="display:grid;${style}"><span data-exact-text>${label}</span></button>`;
const radio = (id, label, attrs, style) => checkRow(id, 'menuitemradio', label, attrs, style);
const checkMenus = `
<div id="exact-root">
  <div popover="manual" role="menu" id="checks" style="display:flex;flex-direction:column;top:8px;left:8px;margin:0;width:15rem">${radio('on', 'All', 'aria-checked="true"')}${radio('off', 'Active', 'aria-checked="false"')}${checkRow('box', 'menuitemcheckbox', 'Archived', 'aria-checked="true" data-destructive="true"')}<button type="button" data-native data-button-style="bordered" id="plain" style="display:grid"><span data-exact-text>Clear</span></button>${radio('dim', 'Dimmed', 'aria-checked="true" disabled')}${radio('wide-on', 'Wide', 'aria-checked="true" data-exact-said="width"', 'width:100%')}${radio('wide-off', 'Wider', 'aria-checked="false" data-exact-said="width"', 'width:100%')}${radio('padded', 'Padded', 'aria-checked="true"', 'padding-inline-start:4px')}</div>
  <div popover="manual" role="menu" id="outer" style="display:flex;flex-direction:column;top:8px;left:320px;margin:0"><button type="button" data-native data-button-style="bordered" id="outer-row" style="display:grid"><span data-exact-text>Rename</span></button><div popover="manual" role="menu" id="inner" style="display:flex;flex-direction:column;top:120px;left:320px;margin:0">${radio('inner-on', 'Inner', 'aria-checked="true"')}</div></div>
  <div popover="manual" role="menu" id="outer2" style="display:flex;flex-direction:column;top:220px;left:320px;margin:0">${radio('outer2-on', 'Outer', 'aria-checked="true"')}<div role="presentation" data-exact-list-item="" style="display:contents">${radio('item-off', 'Listed', 'aria-checked="false"')}</div><div popover="manual" role="menu" id="inner2" style="display:flex;flex-direction:column;top:340px;left:320px;margin:0"><button type="button" data-native data-button-style="bordered" id="inner2-row" style="display:grid"><span data-exact-text>Plain</span></button></div></div>
</div>`;
// Each row's face offset from its inline-start edge in ems of its font, and its mark as painted: the row is shot with
// its face hidden, so the only ink left is the mark's. `pixels` counts [ink, ground] in the ink's bounds (a pixel
// nearer the mark's colour, else the row's, than the menu's surface, and one at the surface); `painted`: some ink with ground among it (a check, not
// a block); `before`: the ink ends before the image or label starts, in either writing direction; `lead`: pixels from
// the row's inline-start edge to the ink. `inset` leaves
// that many pixels of each edge out of the shot, where an authored border is drawn.
const checkLook = async (page, ids, inset = 0) => {
  const rows = await page.evaluate((ids) => ids.map((id) => {
    const b = document.getElementById(id), boxes = [...b.children].map(c => c.getBoundingClientRect()), r = b.getBoundingClientRect();
    const rtl = getComputedStyle(b).direction === 'rtl', face = rtl ? Math.max(...boxes.map(c => c.right)) : Math.min(...boxes.map(c => c.left));
    const mark = getComputedStyle(b, '::after');
    return { id, rtl, face, opacity: Number(getComputedStyle(b).opacity), fs: parseFloat(getComputedStyle(b).fontSize), offset: Math.round((rtl ? r.right - face : face - r.left) / parseFloat(getComputedStyle(b).fontSize) * 1000) / 1000, at: { x: r.x, y: r.y, width: r.width, height: r.height }, ink: rgba(mark.backgroundColor)[3] ? rgba(mark.backgroundColor) : rgba(getComputedStyle(b).color), ground: rgba(getComputedStyle(b.closest('[popover]')).backgroundColor) };
  }), ids);
  await page.addStyleTag({ content: '#exact-root [popover] :is([data-exact-text], img) { visibility: hidden !important; }' });
  for (const row of rows) {
    row.at = { x: row.at.x + inset, y: row.at.y + inset, width: row.at.width - 2 * inset, height: row.at.height - 2 * inset };
    const { width, height, data } = decodePng(await page.screenshot({ clip: row.at }));
    const ink = row.ink.map((c, i) => i < 3 ? c * row.opacity + row.ground[i] * (1 - row.opacity) : c);
    const far = (c, i) => Math.abs(data[i] - c[0]) + Math.abs(data[i + 1] - c[1]) + Math.abs(data[i + 2] - c[2]);
    let [x0, y0, x1, y1] = [Infinity, Infinity, -1, -1];
    for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) if (far(ink, (y * width + x) * 4) < far(row.ground, (y * width + x) * 4)) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    row.pixels = [0, 0];
    for (let y = Math.max(0, y0); y <= y1; y++) for (let x = Math.max(0, x0); x <= x1; x++) { const i = (y * width + x) * 4; if (far(ink, i) < far(row.ground, i)) row.pixels[0]++; else if (far(row.ground, i) < 30) row.pixels[1]++; }
    row.painted = row.pixels[0] > 4 && row.pixels[1] > row.pixels[0] / 4 && x1 - x0 < row.fs && y1 - y0 < row.fs;
    row.before = x1 < 0 || (row.rtl ? row.at.x + x0 >= row.face : row.at.x + x1 + 1 <= row.face);
    row.lead = x1 < 0 ? null : (row.rtl ? width - 1 - x1 : x0) + inset;
    delete row.at; delete row.face; delete row.rtl; delete row.opacity; delete row.fs;
  }
  await page.evaluate(() => document.querySelector('head > style:last-of-type').remove());
  return Object.fromEntries(rows.map(({ id, ...row }) => [id, row]));
};
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a menu whose rows can be checked marks the checked ones in a column of its own`, async () => {
  const browser = await launch(engine);
  try {
    for (const scheme of ['light', 'dark']) {
      const page = await (await browser.newContext({ viewport: { width: 700, height: 500 }, colorScheme: scheme })).newPage();
      await ready(page, `<style>${sheet()}</style>${checkMenus}<script>${helpers}</script><script>for (const id of ['checks', 'outer', 'inner', 'outer2', 'inner2']) document.getElementById(id).showPopover(); window.ready = true;</script>`);
      const at = (name) => [engine, scheme, name];
      // The rows are a radio's and a checkbox's, each with one role.
      expect([at('roles'), await page.evaluate(() => ['on', 'box'].map((id) => [document.getElementById(id).getAttribute('role'), document.getElementById(id).outerHTML.split(' role=').length - 1]))])
        .toEqual([at('roles'), [['menuitemradio', 1], ['menuitemcheckbox', 1]]]);
      const look = await checkLook(page, ['on', 'off', 'box', 'plain', 'dim', 'wide-on', 'wide-off', 'padded', 'outer-row', 'inner-on', 'outer2-on', 'item-off', 'inner2-row']);
      const pick = (key) => Object.fromEntries(Object.entries(look).map(([id, row]) => [id, row[key]]));
      // A checked row paints a check in its ink (the destructive row's red); an unchecked one paints none.
      expect([at('painted'), pick('painted')]).toEqual([at('painted'), { on: true, off: false, box: true, plain: false, dim: true, 'wide-on': true, 'wide-off': false, padded: true, 'outer-row': false, 'inner-on': true, 'outer2-on': true, 'item-off': false, 'inner2-row': false }]);
      expect([at('destructive ink'), look.box.ink]).toEqual([at('destructive ink'), RED[scheme]]);
      // Its own rows keep the column, a List's items too, and the mark ends before the label wherever the row's padding
      // came from: the look's, a written width's none, or the author's. A menu inside it, or around it, does not take
      // its column.
      expect([at('offsets'), pick('offset')]).toEqual([at('offsets'), { on: 2.125, off: 2.125, box: 2.125, plain: 2.125, dim: 2.125, 'wide-on': 1.5, 'wide-off': 1.5, padded: look.padded.offset, 'outer-row': 0.625, 'inner-on': 2.125, 'outer2-on': 2.125, 'item-off': 2.125, 'inner2-row': 0.625 }]);
      expect([at('padded'), look.padded.offset > 1.5 && look.padded.offset < 2.125, Object.entries(look).filter(([, row]) => !row.before).map(([id]) => id)]).toEqual([at('padded'), true, []]);
      // The mark moves with the checked row.
      await page.evaluate(() => { document.getElementById('on').setAttribute('aria-checked', 'false'); document.getElementById('off').setAttribute('aria-checked', 'true'); });
      const moved = await checkLook(page, ['on', 'off']);
      expect([at('moved'), moved.on.painted, moved.off.painted, moved.off.before]).toEqual([at('moved'), false, true, true]);
      await page.close();
    }
  } finally { await browser.close(); }
});
// Under forced colours (a contrast theme) the mark keeps the system's colour for its row: ButtonText, and a disabled
// row's GrayText.
engineTest.chromium('chromium: a checked menu row keeps its mark under forced colours', async () => {
  const browser = await launch('chromium');
  try {
    const page = await (await browser.newContext({ viewport: { width: 700, height: 500 }, forcedColors: 'active' })).newPage();
    await ready(page, `<style>${sheet()}</style>${checkMenus}<script>${helpers}</script><script>document.getElementById('checks').showPopover(); window.ready = true;</script>`);
    const look = await checkLook(page, ['on', 'off', 'dim']);
    expect([look.on.painted, look.off.painted, look.dim.painted]).toEqual([true, false, true]);
    expect([look.on.ink, look.dim.ink]).toEqual(await page.evaluate(() => [rgba('ButtonText'), rgba('GrayText')]));
  } finally { await browser.close(); }
});

// native-fixture's open-in menu uses these raster faces, which lower as bare buttons. A raster's checked
// state must reserve the column for native siblings too; a List changes no row's membership in its menu.
const mapIcon = readFileSync(new URL('../../../apps/native-fixture/assets/maps/apple.png', import.meta.url)).toString('base64');
const rasterRow = (id, attrs = '', layout = 'display:flex;flex-direction:row;align-items:center;gap:8px;') => `<button type="button" id="${id}" role="menuitemradio" ${attrs} style="${layout}height:44px"><img src="data:image/png;base64,${mapIcon}" width="24" height="24"><div data-exact-text>Maps</div></button>`;
const listedRow = (row) => `<div data-exact-list-item="" role="presentation" style="display:contents">${row}</div>`;
const rasterMenus = `
<div id="exact-root">
  <div popover="manual" role="menu" id="rasters" style="display:flex;flex-direction:column;top:8px;left:8px;margin:0;width:220px">
    ${rasterRow('r-on', 'aria-checked="true"')}${rasterRow('r-off', 'aria-checked="false"')}${rasterRow('r-dim', 'aria-checked="true" disabled')}${rasterRow('r-plain')}${radio('r-native', 'Cancel', '')}
  </div>
  <div popover="manual" role="menu" id="r-outer" style="display:flex;flex-direction:column;top:8px;left:280px;margin:0">
    ${rasterRow('r-outer-row')}
    <div popover="manual" role="menu" id="r-inner" style="display:flex;flex-direction:column;top:8px;left:550px;margin:0">${radio('r-inner-on', 'Inner', 'aria-checked="true"')}</div>
  </div>
  <div popover="manual" role="menu" id="r-outer2" style="display:flex;flex-direction:column;top:160px;left:280px;margin:0">
    ${radio('r-outer-on', 'Outer', 'aria-checked="true"')}${listedRow(rasterRow('r-item-off', 'aria-checked="false"'))}
    <div popover="manual" role="menu" id="r-inner2" style="display:flex;flex-direction:column;top:160px;left:550px;margin:0">${rasterRow('r-inner-row')}</div>
  </div>
  <div popover="manual" role="menu" id="r-listed" style="display:flex;flex-direction:column;top:300px;left:8px;margin:0;width:220px">
    ${listedRow(rasterRow('r-item-on', 'aria-checked="true"'))}${rasterRow('r-direct-off', 'aria-checked="false"')}${radio('r-listed-native', 'Cancel', '')}
  </div>
  <div popover="manual" role="menu" id="r-block" style="display:flex;flex-direction:column;top:300px;left:550px;margin:0;width:220px">
    ${listedRow(rasterRow('rb-on', 'aria-checked="true"', ''))}${rasterRow('rb-off', 'aria-checked="false"', '')}${rasterRow('rb-dim', 'aria-checked="true" disabled', '')}${rasterRow('rb-plain', '', '')}${radio('rb-native', 'Cancel', '')}
  </div>
  <div popover="manual" role="menu" id="r-inherit" style="display:flex;flex-direction:column;top:560px;left:8px;margin:0;width:220px;--exact-padding-left:32px;--exact-padding-right:32px;--exact-padding-inline-start:32px">
    ${radio('ri-native', 'All', 'aria-checked="true"')}${rasterRow('ri-off', 'aria-checked="false"')}
  </div>
  <div popover="manual" role="menu" id="r-pct" style="display:flex;flex-direction:column;top:560px;left:300px;margin:0;width:220px">
    ${rasterRow('rp-on', 'aria-checked="true"', 'display:flex;flex-direction:row;align-items:center;gap:8px;width:40px;padding-left:50%;--exact-padding-left:50%;')}
  </div>
  <div popover="manual" role="menu" id="r-dir" style="display:flex;flex-direction:column;top:560px;left:620px;margin:0;width:220px">
    ${rasterRow('rd-on', 'aria-checked="true"', 'display:flex;flex-direction:row;align-items:center;gap:8px;padding-left:4px;padding-right:12px;--exact-padding-left:4px;--exact-padding-right:12px;')}${rasterRow('rd-off', 'aria-checked="false"')}${radio('rd-native', 'Cancel', '')}
  </div>
</div>`;
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: checked raster menu faces keep a leading mark beside native faces`, async () => {
  const browser = await launch(engine);
  try {
    for (const mode of ['light', 'dark', ...(engine === 'chromium' ? ['forced'] : [])]) for (const dir of ['ltr', 'rtl']) {
      const page = await (await browser.newContext({ viewport: { width: 850, height: 750 }, colorScheme: mode === 'dark' ? 'dark' : 'light', forcedColors: mode === 'forced' ? 'active' : 'none' })).newPage();
      try {
        await page.setContent(`<style>${sheet()}</style>${rasterMenus}<script>${helpers}</script>`);
        await page.evaluate((dir) => {
          document.documentElement.dir = dir;
          for (const menu of document.querySelectorAll('[popover]')) menu.showPopover();
        }, dir);
        const at = [engine, mode, dir], checked = ['r-on', 'r-dim', 'r-inner-on', 'r-outer-on', 'r-item-on', 'rb-on', 'rb-dim'];
        const unchecked = ['r-off', 'r-plain', 'r-native', 'r-outer-row', 'r-item-off', 'r-inner-row', 'r-direct-off', 'r-listed-native', 'rb-off', 'rb-plain', 'rb-native'];
        const look = await checkLook(page, [...checked, ...unchecked]);
        expect([at, Object.entries(look).filter(([, row]) => row.painted).map(([id]) => id)]).toEqual([at, checked]);
        expect([at, Object.entries(look).filter(([, row]) => !row.before).map(([id]) => id)]).toEqual([at, []]);
        expect([at, ['r-on', 'r-off', 'r-dim', 'r-plain', 'r-item-on', 'r-item-off', 'r-direct-off', 'r-native', 'r-listed-native', 'rb-on', 'rb-off', 'rb-dim', 'rb-plain', 'rb-native'].map(id => look[id].offset)])
          .toEqual([at, Array(14).fill(2.125)]);
        expect([at, look['r-outer-row'].offset, look['r-inner-row'].offset]).toEqual([at, 0, 0]);
        // An ancestor's padding copies are not a row's own (r-inherit); a percentage of padding is placed where it
        // lays out, the content box's start, not re-resolved against the row (r-pct); and a direction written the
        // other way from the page's (r-dir, as css.rs writes it) takes its gutter from the padding on its own start
        // side and draws the mark there.
        await page.evaluate((dir) => {
          const other = dir === 'ltr' ? 'rtl' : 'ltr';
          Object.assign(document.getElementById('r-dir').style, { direction: other });
          document.getElementById('r-dir').style.setProperty('--exact-separator-dir', other === 'rtl' ? '-1' : '1');
        }, dir);
        const edge = await checkLook(page, ['ri-native', 'ri-off', 'rp-on', 'rd-on', 'rd-off', 'rd-native']);
        expect([at, Object.entries(edge).filter(([, row]) => row.painted).map(([id]) => id)]).toEqual([at, ['ri-native', 'rp-on', 'rd-on']]);
        expect([at, Object.entries(edge).filter(([, row]) => !row.before).map(([id]) => id)]).toEqual([at, []]);
        const pct = await page.evaluate(() => { const m = document.getElementById('r-pct'), cs = getComputedStyle(m); return m.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight); });
        const start = { 'rd-on': dir === 'ltr' ? 12 : 4, 'rp-on': dir === 'ltr' ? pct / 2 : 10 };
        expect([at, ['ri-native', 'ri-off', 'rd-off', 'rd-native', 'rd-on', 'rp-on'].map(id => edge[id].offset)])
          .toEqual([at, [2.125, 2.125, 2.125, 2.125, ...['rd-on', 'rp-on'].map(id => Math.round((start[id] + 24) / 16 * 1000) / 1000)]]);
        // The check's ink starts within its square, which starts where the row's own start padding ends.
        expect([at, ['rd-on', 'rp-on'].map(id => edge[id].lead - start[id] >= 2 && edge[id].lead - start[id] <= 5)]).toEqual([at, [true, true]]);
        // The mark adds no gap between the image and title and changes neither the authored image nor row height.
        expect([at, await page.evaluate(() => ['r-on', 'r-off', 'r-dim'].map(id => {
          const b = document.getElementById(id), [image, title] = [...b.children].map(c => c.getBoundingClientRect());
          return [getComputedStyle(b).display, b.getBoundingClientRect().height, image.width, image.height, Math.round(getComputedStyle(b).direction === 'rtl' ? image.left - title.right : title.left - image.right)];
        }))]).toEqual([at, Array(3).fill(['flex', 44, 24, 24, 8])]);
        expect([at, await page.evaluate(() => ['rb-on', 'rb-off', 'rb-dim'].map(id => {
          const b = document.getElementById(id), [image, title] = [...b.children].map(c => c.getBoundingClientRect());
          return [getComputedStyle(b).display, b.getBoundingClientRect().height, image.width, image.height, title.top >= image.bottom];
        }))]).toEqual([at, Array(3).fill(['block', 44, 24, 24, true])]);
        if (mode === 'forced') expect([look['r-on'].ink, look['r-dim'].ink, look['rb-on'].ink, look['rb-dim'].ink]).toEqual(await page.evaluate(() => [rgba('ButtonText'), rgba('GrayText'), rgba('ButtonText'), rgba('GrayText')]));
        await page.evaluate(() => { document.getElementById('r-on').setAttribute('aria-checked', 'false'); document.getElementById('r-off').setAttribute('aria-checked', 'true'); });
        const moved = await checkLook(page, ['r-on', 'r-off']);
        expect([at, moved['r-on'].painted, moved['r-off'].painted, moved['r-off'].before]).toEqual([at, false, true, true]);
        // Authored padding leaves a separate mark column, in block and flex rows and their native siblings. The
        // runtimes write a bare button's padding with its copies (button_css.rs `face`), as here.
        const paddedIds = ['r-on', 'r-off', 'r-dim', 'r-native', 'rb-on', 'rb-off', 'rb-dim', 'rb-native'];
        for (const padding of [4, 0]) {
          await page.evaluate(({ ids, padding }) => {
            for (const id of ids) {
              const b = document.getElementById(id);
              b.style.padding = `${padding}px`;
              if (!b.dataset.buttonStyle) for (const side of ['left', 'right']) b.style.setProperty(`--exact-padding-${side}`, `${padding}px`);
            }
          }, { ids: paddedIds, padding });
          const padded = await checkLook(page, paddedIds);
          expect([at, padding, Object.entries(padded).filter(([, row]) => !row.before).map(([id]) => id)]).toEqual([at, padding, []]);
          expect([at, padding, paddedIds.map(id => padded[id].offset)]).toEqual([at, padding, Array(paddedIds.length).fill(1.5 + padding / 16)]);
          expect([at, padding, paddedIds.map(id => padded[id].painted)]).toEqual([at, padding, [false, true, true, false, true, false, true, false]]);
          // The author's padding stands on every side; a raster row's inline start has the mark's column after it.
          expect([at, padding, await page.evaluate(ids => ids.map(id => {
            const b = document.getElementById(id), cs = getComputedStyle(b), rtl = cs.direction === 'rtl';
            const column = b.dataset.buttonStyle ? 0 : 1.5 * parseFloat(cs.fontSize);
            return [cs.paddingTop, cs.paddingBottom, rtl ? cs.paddingLeft : cs.paddingRight, parseFloat(rtl ? cs.paddingRight : cs.paddingLeft) - column];
          }), paddedIds)]).toEqual([at, padding, Array(paddedIds.length).fill([`${padding}px`, `${padding}px`, `${padding}px`, padding])]);
        }
        // Authored borders, which Exact writes as longhands, stay the author's and are painted, checked or not: a
        // separator under each row and a left edge on one.
        const bordered = ['r-on', 'r-off', 'rb-on', 'rb-off'];
        await page.evaluate((ids) => {
          for (const id of ids) Object.assign(document.getElementById(id).style, { borderBottomWidth: '2px', borderBottomStyle: 'solid', borderBottomColor: '#ff0000' });
          Object.assign(document.getElementById('r-off').style, { borderLeftWidth: '2px', borderLeftStyle: 'solid', borderLeftColor: '#ff0000' });
        }, bordered);
        expect([at, await page.evaluate((ids) => ids.map(id => {
          const cs = getComputedStyle(document.getElementById(id));
          return [cs.borderBottomWidth, cs.borderBottomStyle, cs.borderImageSource, id === 'r-off' ? [cs.borderLeftWidth, cs.borderLeftStyle] : null];
        }), bordered)]).toEqual([at, bordered.map(id => ['2px', 'solid', 'none', id === 'r-off' ? ['2px', 'solid'] : null])]);
        // A pixel in each authored edge, against the menu's surface: red, or under forced colours a system colour.
        const edges = [];
        for (const id of bordered) {
          const at = await page.evaluate((id) => { const r = document.getElementById(id).getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; }, id);
          const { width, height, data } = decodePng(await page.screenshot({ clip: at }));
          const pixel = (x, y) => [...data.subarray((y * width + x) * 4, (y * width + x) * 4 + 3)];
          edges.push(pixel(Math.floor(width / 2), height - 1));
          if (id === 'r-off') edges.push(pixel(0, Math.floor(height / 2)));
        }
        const surface = await page.evaluate(() => rgba(getComputedStyle(document.getElementById('rasters')).backgroundColor).slice(0, 3));
        const drawn = (p) => mode === 'forced' ? p.some((c, i) => Math.abs(c - surface[i]) > 64) : p[0] > 200 && p[1] < 60 && p[2] < 60;
        expect([at, edges.map(drawn)]).toEqual([at, Array(5).fill(true)]);
        const edged = await checkLook(page, bordered, 2);
        expect([at, bordered.map(id => [edged[id].painted, edged[id].before])]).toEqual([at, [[false, true], [true, true], [true, true], [false, true]]]);
      } finally { await page.close(); }
    }
  } finally { await browser.close(); }
}, 30000);
// What the page answers with: a colour as the engine paints it (each serializes `color-mix()` its own way), a box.
const helpers = `
  const ink = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  window.rgba = (color) => { ink.clearRect(0, 0, 1, 1); ink.fillStyle = '#000'; ink.fillStyle = color; ink.fillRect(0, 0, 1, 1); const [r, g, b, a] = ink.getImageData(0, 0, 1, 1).data; return a ? [r, g, b, Math.round(a / 2.55) / 100] : [0, 0, 0, 0]; };
  window.css = (id, property, pseudo) => getComputedStyle(document.getElementById(id), pseudo)[property];
  window.color = (id, property = 'color', pseudo) => rgba(css(id, property, pseudo));
  window.box = (id) => { const r = document.getElementById(id).getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 100) / 100); };
  // A row's separator: the colour of the line drawn inside its bottom edge and the line's height, or null for none.
  window.separator = (id) => { const s = css(id, 'boxShadow'); if (s === 'none') return null; const c = s.match(/rgba?\\([^)]*\\)|color\\([^)]*\\)/)[0]; return [rgba(c), /inset/.test(s), s.replace(c, '').match(/-?[\\d.]+px/g)]; };
  const lum = ([r, g, b]) => [r, g, b].map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
  window.contrast = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return Math.round((x + 0.05) / (y + 0.05) * 100) / 100; };
`;
const launch = async (engine) => {
  return suiteBrowser(engine);
};

// One set of numbers for the three engines. A colour is what the engine paints: [r, g, b, alpha].
const INK = { light: [0, 0, 0, 1], dark: [255, 255, 255, 1] }, GROUND = { light: [255, 255, 255, 1], dark: [18, 18, 18, 1] };
const SURFACE = { light: [255, 255, 255, 1], dark: [30, 30, 30, 1] }, LINE = { light: [0, 0, 0, 0.45], dark: [255, 255, 255, 0.45] };
const SECONDARY = { light: [71, 71, 71, 1], dark: [189, 189, 189, 1] }, RED = { light: [201, 15, 26, 1], dark: [254, 115, 103, 1] };
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: the neutral look draws what the author left unsaid, by one set of numbers`, async () => {
  const browser = await launch(engine);
  try {
    for (const scheme of ['light', 'dark']) {
      const context = await browser.newContext({ viewport: { width: 1000, height: 700 }, colorScheme: scheme });
      const page = await context.newPage();
      // The navigation glue's `contextAt`, which both runtimes open a context menu through.
      await ready(page, `<style>${sheet()}</style>${fixture}<script>${helpers}</script><script type="module">${read('../navigation.js')}\nwindow.contextAt = contextAt; window.ready = true;</script>`);
      const at = (name) => [engine, scheme, name];
      const got = await page.evaluate(() => ({
        page: [color('exact-root'), rgba(getComputedStyle(document.documentElement).backgroundColor)],
        bordered: [color('bordered'), color('bordered', 'backgroundColor'), color('bordered', 'borderTopColor'), css('bordered', 'borderTopWidth'), box('bordered')[3]],
        gray: [color('gray'), css('gray', 'borderTopStyle'), box('gray')[3]],
        small: [css('small', 'fontSize'), Math.round(box('small')[3])],
        destructive: color('destructive'),
        accent: [color('filled', 'backgroundColor'), color('filled'), color('tab')],
        authored: [color('authored', 'backgroundColor'), color('authored')],
        disabled: [color('disabled'), css('disabled', 'backgroundImage')],
        field: [color('field'), color('field', 'backgroundColor'), color('field', 'borderTopColor'), box('field')[3], color('field-said')],
        heights: [box('select')[3], box('date')[3]],
        check: [css('check', 'appearance'), box('check').slice(2), color('check', 'borderTopColor'), color('checked', 'backgroundColor'), color('checked')],
        own: [css('own', 'borderTopWidth'), css('own', 'content', '::before')],
        radio: [box('radio').slice(2), css('radio', 'borderRadius')],
        toggle: [css('switch', 'appearance'), css('switch', 'width', '::before'), css('switch', 'height', '::before'), color('switch', 'backgroundColor', '::before'), color('switch-on', 'backgroundColor', '::before'), color('switch'), color('switch-on')],
        spinner: [css('spinner', 'backgroundImage', '::before').includes('rgb(255, 0, 0)'), css('spinner-said', 'backgroundImage', '::before').includes('rgb(255, 0, 0)')],
        segments: [box('segments')[2] < 300, Math.abs(box('segments')[2] - box('chosen')[2] - box('segment')[2] - 6) < 1, box('segments')[3], css('chosen', 'boxShadow') !== 'none'],
        bar: [color('bar'), color('bar', 'backgroundColor'), css('bar', 'backdropFilter') ?? css('bar', 'webkitBackdropFilter'), css('bar', 'borderBottomWidth'), color('bar-button', 'borderTopColor')[3]],
        tabs: [color('tabs', 'backgroundColor'), css('tabs', 'borderTopWidth'), css('tabs', 'boxShadow')],
        list: [color('list', 'backgroundColor'), css('card', 'borderTopLeftRadius'), css('card', 'cornerTopLeftShape') ?? 'round', color('list-said', 'backgroundColor'), css('card', 'borderTopStyle'), css('empty-card', 'borderTopStyle')],
        curved: CSS.supports('corner-shape', 'superellipse(2)'),
        sheet: [color('sheet', 'backgroundColor'), css('sheet', 'position'), box('sheet')[2], box('sheet')[3]],
      }));
      expect([at('page'), got.page]).toEqual([at('page'), [INK[scheme], GROUND[scheme]]]);
      // The unsaid button: an outline in the label's ink, whatever the page's `color`; 36 px.
      expect([at('bordered'), got.bordered]).toEqual([at('bordered'), [INK[scheme], [0, 0, 0, 0], LINE[scheme], '1px', 36]]);
      expect([at('gray'), got.gray]).toEqual([at('gray'), [INK[scheme], 'solid', 36]]);
      // A small control: the subheadline's 14 px on a 31.75 px box (Firefox's is 31.77: it lays out in 60ths of a
      // pixel). The fixture writes css.rs's properties inline, so this checks the sheet; css_tests.rs checks the mapping.
      expect([at('small'), got.small]).toEqual([at('small'), ['14px', 32]]);
      expect([at('destructive'), got.destructive]).toEqual([at('destructive'), RED[scheme]]);
      // The accent is the browser's hue, so its numbers are each engine's own; what holds in all of them is that it
      // reads as text on the page (a selected tab's label) and that the ink on a fill of it reads.
      const [fill, onFill, asText] = got.accent;
      expect([at('accent as text'), await page.evaluate(([a, b]) => contrast(a, b), [asText, GROUND[scheme]]) >= 4.5]).toEqual([at('accent as text'), true]);
      expect([at('ink on the accent'), await page.evaluate(([a, b]) => contrast(a, b), [onFill, fill]) >= 4.5]).toEqual([at('ink on the accent'), true]);
      expect([at('ink on the accent'), onFill]).toEqual([at('ink on the accent'), scheme === 'light' ? [255, 255, 255, 1] : [0, 0, 0, 1]]);
      // An accent the author named is drawn as written, under the ink that reads on it.
      expect([at('authored'), got.authored]).toEqual([at('authored'), [[255, 221, 0, 1], [0, 0, 0, 1]]]);
      expect([at('disabled'), got.disabled]).toEqual([at('disabled'), [scheme === 'light' ? [112, 112, 112, 1] : [146, 146, 146, 1], 'none']]);
      // A field's ink is its own, not the page's; the node's own, written, wins. Every field is 36 px.
      expect([at('field'), got.field]).toEqual([at('field'), [INK[scheme], SURFACE[scheme], LINE[scheme], 36, [0, 128, 0, 1]]]);
      expect([at('heights'), got.heights]).toEqual([at('heights'), [36, 36]]);
      // The marks, drawn where the host says the appearance is the platform's; an author's box is left alone.
      expect([at('check'), got.check]).toEqual([at('check'), ['none', [20, 20], LINE[scheme], fill, onFill]]);
      expect([at('own'), got.own]).toEqual([at('own'), ['0px', 'none']]);
      expect([at('radio'), got.radio]).toEqual([at('radio'), [[20, 20], '50%']]);
      // A switch's thumb is white, off or on.
      expect([at('switch'), got.toggle]).toEqual([at('switch'), ['none', '36px', '20px', LINE[scheme], fill, [255, 255, 255, 1], [255, 255, 255, 1]]]);
      // The spinner is not the text's colour around it, unless its own colour is written.
      expect([at('spinner'), got.spinner]).toEqual([at('spinner'), [false, true]]);
      // A segmented track is the width of its segments, 36 px, its chosen segment a chip.
      expect([at('segments'), got.segments]).toEqual([at('segments'), [true, true, 36, true]]);
      // A plain bar: opaque, its own ink, a 1 px line, and an unsaid button in it has no outline.
      expect([at('bar'), got.bar]).toEqual([at('bar'), [INK[scheme], GROUND[scheme], 'none', '1px', 0]]);
      expect([at('tabs'), got.tabs]).toEqual([at('tabs'), [GROUND[scheme], '1px', 'none']]);
      // A grouped list (the sheet as the neutral column writes it): edged cards on the page's ground, with the
      // surface's corners; a card with no rows draws no edge; a ground the author wrote stays.
      // Apple's continuous curve where the engine draws `corner-shape`, over the radius scaled to its reach.
      const surface = got.curved ? ['18.24px', 'superellipse(1.6)'] : ['12px', 'round'];
      expect([at('list'), got.list]).toEqual([at('list'), [GROUND[scheme], ...surface, [1, 2, 3, 1], 'solid', 'none']]);
      // A sheet in a wide window is a card, 560 wide and a sheet's height whatever it holds: 45rem, less the window's
      // 64 px margin in this 700 px window.
      expect([at('sheet'), got.sheet]).toEqual([at('sheet'), [GROUND[scheme], 'fixed', 560, 636]]);

      // The unsaid hover: a wash over a pressable nobody styled, and a link in running text underlines.
      await page.hover('#pressable');
      expect([at('hover'), await page.evaluate(() => css('pressable', 'backgroundImage') !== 'none')]).toEqual([at('hover'), true]);
      // None while a finger was the last pointer used (the input glue's mark), under the same `:hover`.
      const touched = (input) => page.evaluate((input) => { document.documentElement.dataset.exactInput = input; return css('pressable', 'backgroundImage') !== 'none'; }, input);
      expect([at('touched'), await touched('touch'), await touched('mouse')]).toEqual([at('touched'), false, true]);
      // None over a box that says `disabled`, nor over a pressable in one.
      await page.evaluate(() => document.getElementById('pressable').insertAdjacentHTML('afterend', '<div data-exact-on="press" disabled id="pressable-off" style="width:120px;height:40px">off <span data-exact-on="press" id="pressable-in">in</span></div>'));
      await page.hover('#pressable-off', { position: { x: 100, y: 30 } });
      const off = await page.evaluate(() => css('pressable-off', 'backgroundImage'));
      await page.hover('#pressable-in');
      expect([at('disabled hover'), off, await page.evaluate(() => css('pressable-in', 'backgroundImage'))]).toEqual([at('disabled hover'), 'none', 'none']);
      await page.evaluate(() => document.getElementById('pressable-off').remove());
      // A button its author filled washes in its own ink, at the filled button's share (LLP 1129 D1).
      await page.hover('#filled');
      const wash = await page.evaluate(() => [rgba(css('filled', 'backgroundImage').match(/rgba?\([^)]*\)|color\([^)]*\)/)[0]), color('filled')]);
      expect([at('filled'), wash[0]]).toEqual([at('filled'), [...wash[1].slice(0, 3), 0.12]]);
      await page.hover('#inline');
      expect([at('link'), await page.evaluate(() => css('inline', 'textDecorationLine'))]).toEqual([at('link'), 'underline']);
      await page.mouse.move(1, 1);
      expect(await page.evaluate(() => [css('pressable', 'backgroundImage'), css('inline', 'textDecorationLine')])).toEqual(['none', 'none']);
      // Bar hover dims without a wash. An author can replace it with a hover look or set the opacity.
      const seen = (id) => page.evaluate((id) => [css(id, 'opacity'), css(id, 'backgroundImage'), document.getElementById(id).getAnimations().length], id);
      expect([at('bar at rest'), await seen('bar-plain')]).toEqual([at('bar at rest'), ['1', 'none', 0]]);
      await page.hover('#bar-plain');
      expect([at('bar hover'), await seen('bar-plain')]).toEqual([at('bar hover'), ['0.65', 'none', 0]]);
      await page.hover('#bar-said');
      expect([at('bar left'), await seen('bar-plain')]).toEqual([at('bar left'), ['1', 'none', 0]]);
      expect([at('bar hover said'), await seen('bar-said')]).toEqual([at('bar hover said'), ['1', 'none', 0]]);
      await page.hover('#bar-own');
      expect([at('bar hover own'), await seen('bar-own')]).toEqual([at('bar hover own'), ['0.5', 'none', 0]]);
      // A form control in a bar keeps its own hover.
      await page.evaluate(() => { const select = Object.assign(document.createElement('select'), { id: 'bar-select', innerHTML: '<option>One</option>' }); select.setAttribute('data-exact-on', 'press'); document.getElementById('bar-own').after(select); });
      await page.hover('#bar-select');
      expect([at('bar hover select'), (await seen('bar-select'))[0]]).toEqual([at('bar hover select'), '1']);
      await page.evaluate(() => document.getElementById('bar-select').remove());
      await page.mouse.move(1, 1);

      // Held, a plain, borderless, filled or glass button shows UIKit's highlight. Its face fades: a title, the name a
      // sheet's bar draws in place of a symbol (LLP 1116.020 D2), and a symbol, by its tint, unless the symbol's colour
      // is its own, written inline (as the wasm runtime writes it) or in a class (the JS target's). The button itself,
      // and so its focus ring, keeps its opacity. A plain or borderless button takes no wash, hovered or held. A filled
      // one's fill is at 75% in light and mixed 20% with white in dark, the same for an opaque accent and a translucent
      // one, with no wash, hovered or not; glass takes a white wash. An authored press (a paint, a scale) adds to the
      // highlight, as on iOS (NativeButtonsIOS.swift highlights whatever press is written); a disabled button takes
      // none, and a menu's or a chooser's row keeps its own look.
      await page.evaluate(() => {
        document.head.insertAdjacentHTML('beforeend', `<style>#exact-root#exact-root .own-tint { --exact-tint: rgb(52, 199, 89); }</style>`);
        const symbol = (id, own = '') => `<img data-symbol-path="M0 0h1v1H0z" alt="" id="${id}" ${own}>`;
        document.getElementById('item').insertAdjacentHTML('afterend', '<button type="button" data-native data-button-style="plain" id="item-plain" style="display:grid"><span data-exact-text>Plain</span></button><button type="button" data-native data-button-style="filled" id="item-filled" style="display:grid"><span data-exact-text>Filled</span></button>');
        document.getElementById('said').insertAdjacentHTML('beforeend', `<div data-exact-chooser id="choices"><button type="button" data-native data-button-style="plain" data-exact-on="press" id="choice-plain" style="display:grid"><span data-exact-text>Plain</span></button></div><div id="held-looks"><button type="button" data-native data-button-style="filled" id="opaque" style="display:grid;--exact-accent:var(--exact-secondary-grouped-background)"><span data-exact-text>Lock</span></button><button type="button" data-native data-button-style="filled" id="translucent" style="display:grid;--exact-accent:var(--exact-quaternary-fill)"><span data-exact-text>Lock Trunk</span>${symbol('unsaid')}${symbol('own-inline', 'style="--exact-tint:rgb(52, 199, 89)"')}${symbol('own-class', 'class="own-tint"')}</button><button type="button" data-native data-button-style="glass" id="glass" style="display:grid"><span data-exact-text>Last Parked</span></button><button type="button" data-native data-button-style="filled" id="filled-own" style="display:grid;--exact-accent:var(--exact-secondary-grouped-background);--exact-press-opacity:.5"><span data-exact-text>Own</span></button><button type="button" data-native data-button-style="tinted" id="tinted" style="display:grid"><span data-exact-text>Tinted</span></button></div>`);
        document.querySelector('#sheet > header').insertAdjacentHTML('beforeend', '<button type="button" data-native data-button-style="plain" aria-label="Cancel" id="sheet-cancel"><img data-symbol-source="symbol:sf/xmark" alt=""></button>');
      });
      // A button's fill, its image's colour ('none' for none), its opacity and its face's (its first child's, or the
      // name its `::after` draws), and its symbols' ink, at rest and held.
      const highlight = (id, pseudo) => page.evaluate(([id, pseudo]) => {
        const b = document.getElementById(id), seen = [];
        for (const on of [false, true]) {
          b.toggleAttribute('data-pressed', on);
          b.toggleAttribute('data-exact-button-press', on);
          b.style.setProperty('--exact-button-press', on ? '1' : '0');
          const image = css(id, 'backgroundImage');
          const wash = image === 'none' ? null : rgba(image.match(/rgba?\([^)]*\)|color\([^)]*\)/)[0]);
          seen.push([color(id, 'backgroundColor'), wash?.[3] ? wash : 'none', css(id, 'opacity'), getComputedStyle(pseudo ? b : b.firstElementChild, pseudo).opacity, [...b.querySelectorAll('img')].map((img) => [rgba(getComputedStyle(img).backgroundColor), getComputedStyle(img).opacity])]);
        }
        b.removeAttribute('data-pressed');
        b.removeAttribute('data-exact-button-press');
        b.style.removeProperty('--exact-button-press');
        return seen;
      }, [id, pseudo]);
      const NONE = [0, 0, 0, 0];
      for (const id of ['plain', 'borderless']) {
        expect([at(id), await highlight(id)]).toEqual([at(id), [[NONE, 'none', '1', '1', []], [NONE, 'none', '1', '0.75', []]]]);
        await page.hover(`#${id}`);
        expect([at(`${id} hover`), (await highlight(id))[0]]).toEqual([at(`${id} hover`), [NONE, 'none', '1', '1', []]]);
      }
      await page.mouse.move(1, 1);
      expect([at('sheet symbol'), (await highlight('sheet-cancel', '::after')).map((seen) => seen[3])]).toEqual([at('sheet symbol'), ['1', '0.75']]);
      // The highlight of a fill: the same colour at 75% in light; in dark a fifth white over it.
      const lit = ([r, g, b, a]) => page.evaluate((c) => rgba(c), scheme === 'light' ? `rgb(${r} ${g} ${b} / ${a * 0.75})`
        : `rgb(${[r, g, b].map((v) => (0.8 * a * v + 0.2 * 255) / (0.8 * a + 0.2)).join(' ')} / ${0.8 * a + 0.2})`);
      for (const id of ['opaque', 'translucent', 'filled-own']) {
        const [rest, down] = await highlight(id);
        expect([at(id), rest.slice(1, 4), down.slice(0, 4)]).toEqual([at(id), ['none', '1', '1'], [await lit(rest[0]), 'none', '1', '0.75']]);
        await page.hover(`#${id}`);
        expect([at(`${id} hovered`), (await highlight(id))[1]]).toEqual([at(`${id} hovered`), down]);
        await page.mouse.move(1, 1);
      }
      // Its symbols, each its ink and opacity: one in the button's ink fades with the title, and one in a colour of its
      // own keeps it.
      const OWN = [[52, 199, 89, 1], '1'], [inks, heldInks] = (await highlight('translucent')).map((seen) => seen[4]);
      expect([at('symbols'), inks, heldInks]).toEqual([at('symbols'), [[inks[0][0], '1'], OWN, OWN], [[[...inks[0][0].slice(0, 3), 0.75], '1'], OWN, OWN]]);
      // A button whose popover is open (menu-rows.js marks it) shows its press.
      const open = await page.evaluate(() => {
        const b = document.getElementById('bordered');
        b.setAttribute('data-exact-open', '');
        const wash = rgba(css('bordered', 'backgroundImage').match(/rgba?\([^)]*\)|color\([^)]*\)/)[0]);
        b.removeAttribute('data-exact-open');
        return wash;
      });
      expect([at('open and pressed'), open]).toEqual([at('open and pressed'), (await highlight('bordered'))[1][1]]);
      // A tinted button held shows its stronger wash under a pointer too.
      await page.hover('#tinted');
      expect([at('tinted hovered'), (await highlight('tinted')).map((seen) => seen[1][3])]).toEqual([at('tinted hovered'), [0.08, 0.16]]);
      await page.mouse.move(1, 1);
      const glass = await highlight('glass');
      expect([at('glass'), glass.map((seen) => seen.slice(1, 4))]).toEqual([at('glass'), [['none', '1', '1'], [[255, 255, 255, 0.2], '1', '0.75']]]);
      for (const id of ['plain-paint', 'plain-scale']) expect([at(id), (await highlight(id))[1][3]]).toEqual([at(id), '0.75']);
      for (const id of ['plain-off', 'item-plain', 'choice-plain']) expect([at(id), (await highlight(id))[1][3]]).toEqual([at(id), '1']);
      const [rest, down] = await highlight('disabled');
      expect([at('disabled'), down]).toEqual([at('disabled'), rest]);
      expect([at('menu row'), (await highlight('item-filled'))[1].slice(0, 2)]).toEqual([at('menu row'), [NONE, scheme === 'light' ? [0, 0, 0, 0.14] : [255, 255, 255, 0.16]]]);
      await page.evaluate(() => { for (const id of ['item-plain', 'item-filled', 'choices', 'held-looks', 'sheet-cancel']) document.getElementById(id).remove(); });

      // A list's rows (LLP 1115.000 D16): under each row but the last one line in the separator's role, inside the
      // row's box (a row keeps its height); none beside a row whose author wrote its own top or bottom edge; a
      // windowed list's rows the same through their wrappers, its spacers none. A list with no mark is untouched.
      const LINE_BETWEEN = [scheme === 'light' ? [0, 0, 0, 0.12] : [255, 255, 255, 0.16], true, ['0px', '-1px', '0px', '0px']];
      expect([at('rows'), await page.evaluate(() => ['row-1', 'row-2', 'row-own', 'row-before', 'row-top', 'row-last'].map(separator))])
        .toEqual([at('rows'), [LINE_BETWEEN, LINE_BETWEEN, null, null, LINE_BETWEEN, null]]);
      // A row's box is the cell's (LLP 1138): its own edge is inside its height, and its content is inset 16.
      expect([at('row heights'), await page.evaluate(() => [box('row-1')[3], box('row-own')[3], box('rows')[3]])]).toEqual([at('row heights'), [44, 44, 264]]);
      expect([at('row inset'), await page.evaluate(() => [css('row-1', 'paddingLeft'), css('row-1', 'paddingRight')])]).toEqual([at('row inset'), ['16px', '16px']]);
      expect([at('windowed rows'), await page.evaluate(() => ['spacer', 'cell-a', 'cell-b', 'cell-c'].map(separator))]).toEqual([at('windowed rows'), [null, LINE_BETWEEN, null, null]]);
      expect([at('no mark'), await page.evaluate(() => separator('none-1'))]).toEqual([at('no mark'), null]);
      // A row that presses: the hover's wash, a stronger one while held (never the dim), the ring inside the row.
      // Held is the input glue's mark (press.test.mjs drives the glue), written here as it writes it.
      const hold = (id, down) => page.evaluate(([id, down]) => document.getElementById(id).toggleAttribute('data-pressed', down), [id, down]);
      await page.hover('#row-2');
      const hovered = await page.evaluate(() => css('row-2', 'backgroundImage'));
      await hold('row-2', true);
      const pressed = await page.evaluate(() => [css('row-2', 'backgroundImage'), css('row-2', 'opacity')]);
      await hold('row-2', false);
      expect([at('row press'), hovered !== 'none', pressed[0] !== 'none' && pressed[0] !== hovered, pressed[1]]).toEqual([at('row press'), true, true, '1']);
      await page.hover('#none-1');
      const dim = await page.evaluate(() => getComputedStyle(document.getElementById('none-1')).getPropertyValue('--exact-dims'));
      expect([at('no mark press'), dim.trim()]).toEqual([at('no mark press'), '1']);
      await page.keyboard.press('Tab');
      expect([at('row focus'), await page.evaluate(() => { const row = document.getElementById('row-2'); row.focus(); return [row.matches(':focus-visible'), css('row-2', 'outlineOffset'), css('row-2', 'outlineStyle') !== 'none']; })])
        .toEqual([at('row focus'), [true, '-2px', true]]);
      await page.evaluate(() => document.activeElement.blur());
      await page.mouse.move(1, 1);

      // A menu opens under its invoker, from its start; at the row's end, from its end. Its rows are rows.
      await page.click('#invoker');
      let [menu, invoker] = await page.evaluate(() => [box('menu'), box('invoker')]);
      expect([at('menu'), Math.abs(menu[0] - invoker[0]) <= 1, menu[1] - invoker[1] - invoker[3], menu[2]]).toEqual([at('menu'), true, 4, 176]);
      expect([at('menu rows'), await page.evaluate(() => [color('item'), color('item', 'backgroundColor'), css('item', 'borderTopStyle'), color('item-delete'), color('menu', 'backgroundColor')])])
        .toEqual([at('menu rows'), [INK[scheme], [0, 0, 0, 0], 'none', RED[scheme], SURFACE[scheme]]]);
      // A colour the author writes on the menu is its rows' ink, as its background is its surface; a destructive row
      // stays red. A colour on the page around it is not the menu's.
      expect([at('menu authored'), await page.evaluate(() => {
        const menu = document.getElementById('menu'), root = document.getElementById('exact-root'), read = () => [color('item'), color('item-delete')];
        root.style.color = 'rgb(0, 128, 0)';
        const page = read();
        menu.style.color = 'rgb(245, 245, 240)';
        const said = read();
        root.style.color = ''; menu.style.color = '';
        return [page, said];
      })]).toEqual([at('menu authored'), [[INK[scheme], RED[scheme]], [[245, 245, 240, 1], RED[scheme]]]]);
      // One highlight, the focused row's (the input glue moves the focus with the pointer), with no ring beside it, and
      // no second one under the pointer.
      await page.evaluate(() => document.getElementById('item-delete').focus({ focusVisible: true }));
      await page.hover('#item');
      expect([at('menu highlight'), await page.evaluate(() => [css('item-delete', 'backgroundImage') !== 'none', css('item', 'backgroundImage'), css('item-delete', 'outlineStyle')])])
        .toEqual([at('menu highlight'), [true, 'none', 'none']]);
      // A row pressed under the pointer without the focus (a tap in Safari) shows its press.
      await page.evaluate(() => document.getElementById('item').setAttribute('data-pressed', ''));
      expect([at('menu press under hover'), await page.evaluate(() => css('item', 'backgroundImage') !== 'none')]).toEqual([at('menu press under hover'), true]);
      await page.evaluate(() => document.getElementById('item').removeAttribute('data-pressed'));
      await page.keyboard.press('Escape');
      // A corner shape its author wrote wins over the platform's curve, on a sidebar's tab too.
      expect([at('authored corner'), await page.evaluate(() => {
        if (!CSS.supports('corner-shape', 'bevel')) return 'no corner-shape';
        document.getElementById('exact-root').insertAdjacentHTML('beforeend', '<div data-exact-sidebar><div data-exact-sidebar-tabs role="tablist"><button role="tab" id="bevelled-tab" style="corner-shape: bevel">Tab</button></div></div>');
        return css('bevelled-tab', 'cornerTopLeftShape');
      })]).toEqual([at('authored corner'), expect.stringMatching(/^(bevel|superellipse\(0\)|no corner-shape)$/)]);
      // A popover of the author's content has the web's margin, a padding its author wrote wins, and a menu keeps its own.
      expect([at('popover margin'), await page.evaluate(() => {
        document.getElementById('exact-root').insertAdjacentHTML('beforeend', '<div popover id="content-popover">Plain</div><div popover id="padded-popover" style="padding: 8px">Padded</div>');
        return ['content-popover', 'padded-popover', 'menu'].map(id => css(id, 'paddingTop'));
      })]).toEqual([at('popover margin'), ['16px', '8px', '4px']]);
      // Placed at a button as wide as the window, a long popover starts at the button, clear of it (below, or above
      // where there is no room), and keeps 16 px off the window's edge it extends toward, whatever its own direction;
      // one placed at an inset point takes no inline margin. Each is what it measured, or why it could not.
      const edge = await page.evaluate(() => {
        if (!CSS.supports('position-area', 'block-end')) return 'no anchor positioning';
        document.getElementById('exact-root').insertAdjacentHTML('beforeend', '<button id="wide-invoker" style="display: block; width: 100%">Open</button>' + ['ltr', 'rtl'].map(dir => `<div popover id="long-${dir}" dir="${dir}">` + 'A popover long enough to fill the line. '.repeat(6) + '</div>').join('') + '<div popover id="inset-popover" data-exact-inset-point style="--exact-inset-x: 40px; --exact-inset-y: 40px">Inset</div>');
        const invoker = document.getElementById('wide-invoker').getBoundingClientRect();
        const placed = ['ltr', 'rtl'].map(dir => {
          const pop = document.getElementById(`long-${dir}`);
          pop.showPopover({ source: document.getElementById('wide-invoker') });
          const r = pop.getBoundingClientRect();
          pop.hidePopover();
          return [dir, Math.round(r.left - invoker.left) || 0, r.top >= invoker.bottom - 0.5 || r.bottom <= invoker.top + 0.5, innerWidth - r.right >= 15.5];
        });
        const inset = getComputedStyle(document.getElementById('inset-popover'));
        // Toward the window's left: in a right-to-left window, and flipped from a narrow button at the right end of a
        // left-to-right one. Each ends at its button's right edge.
        const leftward = (name, invoker) => {
          const pop = document.getElementById('long-ltr');
          pop.showPopover({ source: invoker });
          const r = pop.getBoundingClientRect(), b = invoker.getBoundingClientRect();
          pop.hidePopover();
          return [name, Math.round(b.right - r.right) || 0, r.left >= 15.5];
        };
        document.documentElement.dir = 'rtl';
        const rtl = leftward('rtl window', document.getElementById('wide-invoker'));
        document.documentElement.removeAttribute('dir');
        document.getElementById('exact-root').insertAdjacentHTML('beforeend', '<button id="right-invoker" style="display: block; margin-left: auto">More</button>');
        const flipped = leftward('flipped', document.getElementById('right-invoker'));
        return [...placed, ['inset', inset.marginLeft, inset.marginRight], rtl, flipped];
      });
      expect([at('popover edge'), edge]).toEqual([at('popover edge'), edge === 'no anchor positioning' ? edge : [['ltr', 0, true, true], ['rtl', 0, true, true], ['inset', '0px', '0px'], ['rtl window', 0, true], ['flipped', 0, true]]]);
      await page.click('#invoker-end');
      [menu, invoker] = await page.evaluate(() => [box('menu'), box('invoker-end')]);
      expect([at('menu at the end'), Math.abs(menu[0] + menu[2] - invoker[0] - invoker[2]) <= 1, menu[1] - invoker[1] - invoker[3]]).toEqual([at('menu at the end'), true, 4]);
      await page.keyboard.press('Escape');
      // A chooser its invoker opens (an `alertdialog` popover of actions and no text) is drawn at it, as a menu headed
      // by its name (which it already says to assistive technology, so the heading is silent) and with no row for its
      // cancel; one with no invoker, or whose invoker is no longer shown, and an alert with text or a field, stay centred.
      await page.click('#chooser-invoker');
      const [chooser, opener] = await page.evaluate(() => [box('chooser'), box('chooser-invoker')]);
      expect([at('chooser'), Math.abs(chooser[0] - opener[0]) <= 1, chooser[1] - opener[1] - opener[3], await page.evaluate(() => [css('choice', 'borderTopStyle'), css('chooser', 'content', '::before'), document.getElementById('choice-cancel').getClientRects().length])])
        .toEqual([at('chooser'), true, 4, ['none', '"Open in" / ""', 0]]);
      await page.keyboard.press('Escape');
      // Popover `id` opened by clicking `by`, or by its `showPopover` with `by` as the source (after `by`'s menu closed,
      // for 'closed-menu'): whether it is marked, and whether it stands at `under`, else centred.
      const opened = (id, how, by, under) => page.evaluate(([id, how, by, under]) => {
        const c = document.getElementById(id), source = by ? document.getElementById(by) : undefined;
        if (how === 'click') source.click();
        else if (how === 'closed-menu') { source.parentElement.showPopover(); source.parentElement.hidePopover(); c.showPopover({ source }); }
        else c.showPopover(source && { source });
        const r = box(id), u = under && box(under), shown = [c.hasAttribute('data-exact-chooser'), u ? Math.abs(r[0] - u[0]) <= 1 && Math.round(r[1] - u[1] - u[3]) === 4 : Math.abs(r[0] + r[2] / 2 - innerWidth / 2) <= 1];
        c.hidePopover(); return shown;
      }, [id, how, by, under]);
      // A `manual` chooser ends by neither Escape nor a click outside, so it keeps its cancel's row.
      await page.click('#kept-invoker');
      expect([at('manual chooser'), await page.evaluate(() => { const c = document.getElementById('kept'), shown = [c.hasAttribute('data-exact-chooser'), document.getElementById('kept-cancel').getClientRects().length]; c.hidePopover(); return shown; })])
        .toEqual([at('manual chooser'), [true, 1]]);
      expect([at('chooser ways'), await opened('chooser', 'show'), await opened('chooser', 'show', 'bordered', 'bordered'), await opened('chooser', 'closed-menu', 'item'), await opened('asked', 'click', 'asked-invoker'), await opened('named', 'click', 'named-invoker'), await opened('chooser', 'click', 'chooser-command', 'chooser-command')])
        .toEqual([at('chooser ways'), [false, true], [true, true], [false, true], [false, true], [false, true], [true, true]]);
      // A context menu opens at the pointer, in every engine (the release of the button that asked no longer
      // dismisses it), and in a corner it opens the other way, inside the window.
      await page.evaluate(() => document.getElementById('held').addEventListener('contextmenu', (event) => { event.preventDefault(); contextAt(event, () => [document.getElementById('menu'), event.currentTarget ?? document.getElementById('held')]); }));
      const held = await page.evaluate(() => box('held'));
      await page.mouse.click(held[0] + 200, held[1] + 20, { button: 'right' });
      await page.waitForFunction(() => document.getElementById('menu').matches(':popover-open'));
      expect([at('context menu'), (await page.evaluate(() => box('menu'))).slice(0, 2)]).toEqual([at('context menu'), [held[0] + 200, held[1] + 20]]);
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => !document.getElementById('menu').getAttribute('style').includes('--exact-context')); // the point goes when it closes
      // (The corner's point is clear of a scroll bar an engine may draw in the window.)
      await page.evaluate(() => { const h = document.getElementById('held'); h.style.cssText = 'position:fixed;right:0;bottom:0;width:100px;height:60px'; });
      await page.mouse.click(960, 680, { button: 'right' });
      await page.waitForFunction(() => document.getElementById('menu').matches(':popover-open'));
      menu = await page.evaluate(() => box('menu'));
      expect([at('context menu in a corner'), menu[0] + menu[2], menu[1] + menu[3]]).toEqual([at('context menu in a corner'), 960, 680]);
      await page.keyboard.press('Escape');

      // An alert reads from the start. Its actions share the row equally (416 less 24 of padding each side and a 12 px
      // gap is 178 each), and a destructive one's edge is its red, where the other's is the look's line.
      const alert = await page.evaluate(() => { document.getElementById('alert').showModal(); return [css('alert', 'width'), css('alert', 'textAlign'), css('alert', 'borderTopLeftRadius'), color('alert', 'backgroundColor'), box('delete')[2], box('cancel')[2], css('delete', 'borderTopColor') === css('delete', 'color'), css('cancel', 'borderTopColor') === css('delete', 'borderTopColor')]; });
      expect([at('alert'), alert]).toEqual([at('alert'), ['416px', 'start', surface[0], SURFACE[scheme], 178, 178, true, false]]);
      await context.close();
    }
    // A touch device: a control is 44 px, but for a small one, which keeps its own box as UIKit's does. (A narrow
    // window's sheet is below.)
    const narrow = await browser.newContext({ viewport: { width: 390, height: 700 }, hasTouch: true, ...(engine === 'chromium' ? { isMobile: true } : {}) });
    const page = await narrow.newPage();
    await page.setContent(`<meta name="viewport" content="width=device-width, initial-scale=1"><style>${sheet()}</style>${fixture}<script>${helpers}</script>`);
    expect([engine, await page.evaluate(() => [matchMedia('(any-pointer: coarse)').matches, box('bordered')[3], box('field')[3], box('select')[3], box('check')[3], Math.round(box('small')[3]), css('small', 'minWidth')])]).toEqual([engine, [true, 44, 44, 44, 24, 32, '31.5px']]);
    // A control size's title follows the root as a text style does, so small, medium and large keep their order at a
    // root the app (`setRootFontSize`) or the agent (`prefer root-font-size`) sets.
    expect([engine, await page.evaluate(() => { document.documentElement.style.fontSize = '24px'; return ['small', 'medium', 'large'].map((id) => css(id, 'fontSize')); })]).toEqual([engine, ['21px', '24px', '27px']]);
  } finally { await browser.close(); }
}, 90000);

// A sheet in a narrow window (D4.8) is iOS's: from 12 px below the window's top to its bottom, over the tab bar, its top
// corners a surface's. One that opens slides up from the window's bottom edge, unless the person asks for less motion.
engineTest.chromium('chromium: authored popovers pad unsaid edges by the root font', async () => {
  const browser = await launch('chromium');
  const page = await browser.newPage({ viewport: { width: 480, height: 640 } });
  try {
    await page.setContent(`<style>${sheet()}</style><div id="exact-root"></div>`);
    for (const root of [16, 20]) {
      for (const [padding, expected] of [
        ['', [root, root, root, root]],
        ['padding:0', [0, 0, 0, 0]],
        ['padding:16px', [16, 16, 16, 16]],
        ['padding-top:7px;padding-left:0', [7, root, root, 0]],
        ['direction:rtl;padding-top:7px;padding-left:0', [7, root, root, 0]],
        ['padding:2px 3px 4px 5px', [2, 3, 4, 5]],
      ]) {
        const geometry = await page.evaluate(({ root, padding }) => {
          document.documentElement.style.fontSize = `${root}px`;
          document.getElementById('exact-root').innerHTML = `<div id="content" popover="auto" role="dialog" style="display:flex;flex-direction:column;width:160px;font-size:30px;background-color:#eeeeee;${padding}"><button id="save" style="appearance:none;width:160px;height:32px;min-height:0;padding:0;border:none;background-color:#ff0000"></button></div>`;
          const popover = document.getElementById('content');
          popover.showPopover();
          const a = popover.getBoundingClientRect(), b = document.getElementById('save').getBoundingClientRect();
          return { x: a.x, y: a.y, width: a.width, height: a.height, insets: [b.top - a.top, a.right - b.right, a.bottom - b.bottom, b.left - a.left] };
        }, { root, padding });
        expect(geometry.insets).toEqual(expected);
        if (root !== 16 || padding) continue;
        expect([geometry.width, geometry.height]).toEqual([192, 64]);
        const { width, data } = decodePng(await page.screenshot());
        for (const [dx, dy, ink, target] of [[8, 32, [238, 238, 238], 'content'], [96, 8, [238, 238, 238], 'content'], [24, 24, [255, 0, 0], 'save']]) {
          const x = geometry.x + dx, y = geometry.y + dy;
          const at = (Math.floor(y) * width + Math.floor(x)) * 4;
          expect([...data.slice(at, at + 3)]).toEqual(ink);
          expect(await page.evaluate(({ x, y }) => document.elementFromPoint(x, y).id, { x, y })).toBe(target);
        }
      }
    }
  } finally { await page.close(); }
});

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a sheet in a narrow window rises from the bottom edge`, async () => {
  const browser = await launch(engine);
  try {
    for (const reducedMotion of ['no-preference', 'reduce']) {
      const context = await browser.newContext({ viewport: { width: 400, height: 700 }, reducedMotion });
      const page = await context.newPage();
      await page.setContent(`<style>${sheet()}</style>${fixture}<script>${helpers}</script>`);
      const got = await page.evaluate(() => {
        const opened = document.getElementById('sheet').cloneNode(true);
        opened.id = 'opened';
        document.getElementById('p1').append(opened);
        const moving = opened.getAnimations().map((a) => a.transitionProperty).sort();
        // Where it is as it starts and halfway: from the window's bottom edge, upward.
        const at = (t) => { for (const a of opened.getAnimations()) { a.pause(); a.currentTime = t; } return Math.round(box('opened')[1]); };
        const path = moving.length ? [at(0), at(200)] : [];
        for (const a of opened.getAnimations()) a.finish();
        return [css('opened', 'position'), box('opened'), CSS.supports('corner-shape', 'superellipse(2)') ? css('opened', 'borderTopLeftRadius') === '18.24px' : css('opened', 'borderTopLeftRadius') === '12px', css('opened', 'borderBottomLeftRadius'), box('tabs')[1] < box('opened')[1] + box('opened')[3], css('opened', 'zIndex'), moving, path.length === 0 || (path[0] === 712 && path[1] > 12 && path[1] < 712)];
      });
      expect([engine, reducedMotion, got]).toEqual([engine, reducedMotion, ['fixed', [0, 12, 400, 688], true, '0px', true, '1', reducedMotion === 'reduce' ? [] : ['translate'], true]]);
      await context.close();
    }
  } finally {
    await browser.close();
  }
}, 90000);

// As it closes, it slides back down (navigation.js `sheetLeaves`): the route a commit removes stays, out of input,
// accessibility and the routes, until it is off the window; under reduced motion it is gone at once.
// The wasm runtime's commit (glue.js `apply`, with its record of the head it settled and its GPU surface cleanup), with
// the host pieces a destroy and a reorder do not reach inert. `apply` reports an op it cannot run to the console and
// goes on, so here that report fails the test.
const glueApply = `(() => {
  globalThis.exact ??= {};
  const views = window.glueViews = new Map(), retiredViews = new WeakSet(), root = document.getElementById('exact-root'), log = () => {};
  const presence = { live: null }, listSelection = null, page = null, agentMode = false, agentKeepsStore = false, inputReady = false, inputHandlers = null;
  const motion = { destroy() {} }, arrange = { destroy() {} }, collections = { commit() {}, restyled() {}, jump() {} };
  const pieces = { canvas2d() {} }, pageSaid = () => [];
  const followedScrolls = new Map(), pendingScrolls = new Map(), lists = new WeakSet(), messageFrames = new WeakMap(), messageViews = new Map();
  const viewFor = (_, id) => views.get(id), prepareContexts = () => {}, forgetList = () => {}, followScroll = () => {}, settleFollow = () => {}, settleValue = () => {};
  const refreshSymbols = () => {}, syncLists = () => {}, focusAutofocus = () => {}, positionContexts = () => {}, markScrollDocument = () => {}, rememberScroll = () => {};
  const console = { error: (...said) => { throw new Error(said.join(' ')); } };
  ${glueDeclarations(read('../glue.js'), ['headOp', 'headTitle', 'headAddress', 'dropSurface', 'apply'])}
  return apply;
})()`;
const closing = `<div id="exact-root"><main id="nav" navigationKey="1" navigationBack="back" style="position:relative;height:600px">
  <div navigationKey="1" id="under"><header><h1>Inbox</h1></header></div>
  <div navigationKey="2" navigationPresentation="modal" id="leaving" style="position:absolute;inset:0"><header><h2>New</h2></header><button type="button" id="inside">Add</button><svg><defs><linearGradient id="shade"><stop offset="0" stop-color="red"/></linearGradient></defs><rect id="swatch" width="10" height="10" fill="url(#shade)"/><use id="again" href="#swatch"/></svg></div>
</main></div>`;
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a sheet slides back down as it closes`, async () => {
  const browser = await launch(engine);
  try {
    for (const reducedMotion of ['no-preference', 'reduce']) {
      const context = await browser.newContext({ viewport: { width: 400, height: 700 }, reducedMotion });
      const page = await context.newPage();
      const errors = await ready(page, `<style>${sheet()}</style>${closing}<script type="module">${read('../navigation.js')}
        const host = document.getElementById('exact-root');
        navigation.connect(host, () => false, () => {});
        window.select = (key) => { document.getElementById('nav').setAttribute('navigationKey', key); navigation.project(host, () => {}); };
        window.sheetLeaves = sheetLeaves; window.animationClock = animationClock; window.glueApply = ${glueApply}; window.focusById = (id) => runFocusCommands([{ name: 'focus', args: [id] }], { root: host, ready: true, inertAncestor, log: () => {} });
        // A route of the stack (a sheet unless said), what a runtime does as it removes one, and its animations ended.
        window.route = (id, key, presentation = 'modal', html = '<header><h2>Over</h2></header>', parent = document.getElementById('nav')) => { const r = Object.assign(document.createElement('div'), { id }); r.setAttribute('navigationKey', key); if (presentation) r.setAttribute('navigationPresentation', presentation); r.innerHTML = html; parent.append(r); return r; };
        window.leave = (r) => { if (!sheetLeaves(r)) r.remove(); };
        window.finish = (...routes) => { for (const r of routes) for (const a of r.getAnimations()) a.finish(); };
        window.tick = () => new Promise((r) => setTimeout(r));
        select('2'); window.ready = true;</script>`);
      // The commit removes the sheet once it has risen, asking first, as a runtime does, and names the route beneath.
      await page.evaluate(() => { const route = document.getElementById('leaving'); for (const a of document.getAnimations()) a.finish(); leave(route); select('1'); });
      // It stays where it was, whole (its ids, so its gradient and `use` still resolve), and moves from where it stood
      // down to the window's bottom edge.
      const leaving = await page.evaluate(() => {
        const ghost = document.querySelector('[data-exiting]');
        if (!ghost) return null;
        const at = (t) => { for (const a of ghost.getAnimations()) { a.pause(); a.currentTime = t; } return Math.round(ghost.getBoundingClientRect().top); };
        const path = [at(0), at(200), at(399.9)];
        for (const a of ghost.getAnimations()) a.play();
        // Only `translate` moves, which the compositor runs (#525), and the scrim fades out on its own box.
        const moved = [...new Set(ghost.getAnimations().flatMap((a) => a.effect.getKeyframes().flatMap((k) => Object.keys(k).filter((p) => !['offset', 'computedOffset', 'easing', 'composite'].includes(p)))))];
        const nav = document.getElementById('nav'), scrim = nav.getAnimations({ subtree: true }).filter((a) => a.effect.pseudoElement === '::before').map((a) => a.transitionProperty);
        return [ghost.id, ghost.getAttribute('navigationKey'), ghost.getAttribute('aria-hidden'), ghost.inert, ghost.previousElementSibling?.id, ghost.querySelector('rect').getAttribute('fill'), document.getElementById('shade')?.closest('[data-exiting]') === ghost, path[0] === 12 && path[1] > 12 && path[2] > 700, document.getElementById('under').inert, moved, nav.getAttribute('data-exact-scrim'), scrim];
      });
      expect([engine, reducedMotion, leaving]).toEqual([engine, reducedMotion, reducedMotion === 'reduce' ? null : ['leaving', '', 'true', true, 'under', 'url(#shade)', true, true, false, ['translate'], 'off', ['opacity']]]);
      const gone = await page.evaluate(async () => {
        await Promise.all(document.querySelector('[data-exiting]')?.getAnimations().map((a) => (a.finish(), a.finished)) ?? []);
        await tick();
        return document.querySelector('[data-exiting], #leaving') === null;
      });
      expect([engine, reducedMotion, gone]).toEqual([engine, reducedMotion, true]);
      // A sheet that opens while one leaves ends it, as they may share ids; one it uncovers does not, and it slides
      // down over that one. While one is over the other, the page is under the one scrim and the sheet beneath under
      // a lighter shade of its own, and the one above draws neither. Narrow, the one beneath steps back about its top
      // (#529), the one above stands lower and leaves from there, and the one it uncovers comes forward.
      const uncovered = await page.evaluate(async () => {
        const below = route('below', '6'); select('6');
        const above = route('above', '7'); select('7');
        await tick();
        for (const a of document.getAnimations()) a.finish();
        const dim = (el, pseudo) => getComputedStyle(el, pseudo).opacity, scrims = [dim(document.getElementById('nav'), '::before'), dim(below, '::after'), dim(above, '::after'), getComputedStyle(document.getElementById('under')).visibility === 'visible'], stacked = [getComputedStyle(below).scale, getComputedStyle(below).transformOrigin, getComputedStyle(below).top, getComputedStyle(above).scale, getComputedStyle(above).top];
        leave(above);
        select('6');
        await tick();
        const out = [above.isConnected, !above.isConnected ? 'gone' : above.compareDocumentPosition(below) & Node.DOCUMENT_POSITION_PRECEDING && getComputedStyle(above).zIndex === getComputedStyle(below).zIndex ? 'over' : 'under', scrims, [...stacked, above.isConnected ? getComputedStyle(above).top : 'gone', (document.getAnimations().forEach((a) => a.finish()), getComputedStyle(below).scale)]];
        finish(below, above); below.remove(); above.remove();
        select('1');
        return out;
      });
      expect([engine, reducedMotion, uncovered]).toEqual([engine, reducedMotion, reducedMotion === 'reduce' ? [false, 'gone', ['1', '0.6', '0', true], ['0.93', '200px 0px', '12px', 'none', '22px', 'gone', 'none']] : [true, 'over', ['1', '0.6', '0', true], ['0.93', '200px 0px', '12px', 'none', '22px', '22px', 'none']]]);
      // A full-screen route it uncovers keeps it too; a sheet that replaces it in the same commit ends it; one closed as
      // it still rises turns back from where it is; one that holds media, a field's painted decorations, or an open
      // dialog or popover closes at once; and one that holds a native view slides, showing what its module left in it.
      const more = await page.evaluate(async () => {
        const settle = (...routes) => { finish(...routes); for (const r of routes) r.remove(); select('1'); };
        const full = route('full', '8', 'fullscreen'); select('8');
        const sheet = route('over-full', '9'); select('9');
        await tick();
        leave(sheet);
        select('8');
        await tick();
        const overFull = sheet.isConnected;
        settle(full, sheet);
        const first = route('first-of-two', '10'); select('10');
        await tick();
        // (A replace keeps the visit's key.)
        const second = route('second-of-two', '10');
        leave(first);
        select('10');
        await tick();
        const replaced = first.isConnected;
        settle(first, second);
        await tick();
        const rising = route('rising', '12'); select('12');
        leave(rising);
        select('1');
        const turned = rising.isConnected && (() => { for (const a of rising.getAnimations()) { a.pause(); a.currentTime = 0; } return Math.round(rising.getBoundingClientRect().top); })();
        settle(rising);
        const playing = route('playing', '13', 'modal', '<video></video>'); select('13');
        await tick();
        leave(playing);
        select('1');
        // (An open dialog or popover is in the top layer, where the slide would leave it frozen.)
        const alerting = route('alerting', '14', 'modal', '<dialog></dialog><div popover></div>'); select('14');
        await tick();
        alerting.querySelector('[popover]').showPopover();
        leave(alerting);
        select('1');
        const menuing = route('menuing', '15', 'modal', '<dialog></dialog>'); select('15');
        await tick();
        menuing.firstChild.showModal();
        leave(menuing);
        select('1');
        const topLayer = alerting.isConnected || menuing.isConnected;
        settle(alerting, menuing);
        const native = route('native', '16', 'modal', '<photo-editor></photo-editor>'); native.firstChild.exactNative = { id: 1 }; select('16');
        await tick();
        leave(native);
        const nativeSlides = native.isConnected;
        finish(native);
        select('1');
        // (Decorations are painted where a field gives its value's ranges, `createValueRange`; elsewhere it slides, as
        // any sheet does unless the person asks for less motion.)
        const decorated = route('decorated', '20', 'modal', '<textarea data-decorations="{}"></textarea>'); select('20');
        await tick();
        leave(decorated);
        select('1');
        const slides = decorated.isConnected === (!matchMedia('(prefers-reduced-motion: reduce)').matches && !('createValueRange' in HTMLTextAreaElement.prototype));
        finish(decorated);
        return [overFull, replaced, turned === false ? false : turned > 600, playing.isConnected, topLayer, nativeSlides, slides];
      });
      expect([engine, reducedMotion, more]).toEqual([engine, reducedMotion, reducedMotion === 'reduce' ? [false, false, false, false, false, false, true] : [true, false, true, false, false, true, true]]);
      const ended = await page.evaluate(async () => {
        const open = (id, key) => { const r = route(id, key); select(key); return r; };
        const first = open('first', '3');
        await tick();
        leave(first);
        select('1');
        const leftThen = first.isConnected;
        open('second', '4');
        await tick();
        return [leftThen, first.isConnected];
      });
      expect([engine, reducedMotion, ended]).toEqual([engine, reducedMotion, [reducedMotion !== 'reduce', false]]);
      // It keeps its ids while it leaves, for its own references, but a focus the same commit asks for by an id it shares
      // lands on the live route's: one that opens over it ends it at once, and an ordinary route it uncovers (which
      // does not end it) is found first. (A field outside the app's root with that id is none of the app's.)
      const ids = await page.evaluate(async () => {
        const field = (id, key, presentation = 'modal') => route(id, key, presentation, '<input id="title" aria-label="Title">');
        const outside = document.body.insertBefore(Object.assign(document.createElement('input'), { id: 'title' }), document.body.firstChild);
        const first = field('first-title', '17'); select('17');
        await tick();
        finish(first);
        leave(first);
        select('1');
        await tick();
        const again = field('again-title', '18'); select('18'); focusById('title');
        const reopened = [first.isConnected, document.activeElement.parentElement?.id];
        finish(again);
        document.activeElement.blur();
        const page = field('page-title', '19', '');
        leave(again);
        select('19'); focusById('title');
        const pushed = [again.isConnected, document.activeElement.parentElement?.id];
        finish(again);
        await tick();
        page.remove(); outside.remove(); select('1');
        return [reopened, pushed];
      });
      expect([engine, reducedMotion, ids]).toEqual([engine, reducedMotion, [[false, 'again-title'], [reducedMotion !== 'reduce', 'page-title']]]);
      // One that opens in another stack leaves it be.
      const elsewhere = await page.evaluate(async () => {
        const nav = document.getElementById('nav'), other = Object.assign(document.createElement('main'), { id: 'nav-2' });
        other.setAttribute('navigationKey', 'a'); other.setAttribute('navigationBack', 'back'); other.innerHTML = '<div navigationKey="a"></div>';
        document.getElementById('exact-root').append(other);
        const open = (parent, id, key) => { const r = route(id, key, 'modal', '', parent); parent.setAttribute('navigationKey', key); select(nav.getAttribute('navigationKey')); return r; };
        const mine = open(nav, 'mine', '14');
        await tick();
        leave(mine);
        select('1');
        open(other, 'theirs', 'b');
        await tick();
        const stays = mine.isConnected;
        finish(mine);
        other.remove(); mine.remove(); select('1');
        return stays;
      });
      expect([engine, reducedMotion, elsewhere]).toEqual([engine, reducedMotion, reducedMotion !== 'reduce']);
      // The wasm runtime asks too: its commit destroys the sheet and then what it holds (parent first, as the kernel
      // orders them), and lays out the stack without it, which passes over a leaving sheet.
      const wasm = await page.evaluate(async () => {
        const nav = document.getElementById('nav'), under = document.getElementById('under'), sheet = route('wasm-sheet', '15', 'modal', '<button type="button" id="wasm-inside">Add</button>');
        select('15');
        await tick();
        const inside = sheet.firstElementChild;
        for (const [id, el] of [[1, nav], [2, under], [3, sheet], [4, inside]]) glueViews.set(id, el);
        nav.setAttribute('navigationKey', '1');
        glueApply({ ops: [{ op: 'destroy', id: 3 }, { op: 'destroy', id: 4 }, { op: 'children', id: 1, ids: [2] }] });
        const out = [sheet.isConnected && sheet.hasAttribute('data-exiting'), inside.parentElement === sheet, [...nav.children].map((c) => c.id)];
        finish(sheet);
        await tick();
        return [...out, sheet.isConnected];
      });
      expect([engine, reducedMotion, wasm]).toEqual([engine, reducedMotion, reducedMotion === 'reduce' ? [false, true, ['under'], false] : [true, true, ['under', 'wasm-sheet'], false]]);
      // Under the agent's clock (glue.js's `at`): a sheet a commit at 100 ms closes starts then, so at 700 ms it is gone.
      const clocked = await page.evaluate(async () => {
        let t = 100;
        const clock = animationClock(() => t, () => null, () => {}), r = route('clocked', '5');
        select('5');
        await tick();
        clock.register(0);
        leave(r);
        select('1');
        clock.register(t);
        t = 700;
        clock.seek(t);
        await tick();
        return r.isConnected;
      });
      expect([engine, reducedMotion, clocked]).toEqual([engine, reducedMotion, false]);
      expect([engine, reducedMotion, errors]).toEqual([engine, reducedMotion, []]);
      await context.close();
    }
  } finally {
    await browser.close();
  }
}, 90000);

// A bar's level-1 title takes at least the large title's line, 33 px at 1.2 (neutral.css): the bar keeps that height
// with a smaller title, a tighter line or no text, and a word in a button beside the title shares its x-height's middle.
// The sheet reads the role and level, not the tag: the JS target makes a level chosen between literals an `h2`.
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a bar's level-1 title keeps the large title's line`, async () => {
  const browser = await launch(engine);
  try {
    const page = await browser.newPage({ viewport: { width: 600, height: 2400 }, colorScheme: 'light' });
    const title = (tag, level, style = 'font-size:27px', text = 'Inbox') => `<${tag} role="heading" aria-level="${level}" style="${style};font-weight:700">${text}</${tag}>`;
    const route = (id, header, attributes = '', before = '') => `<div navigationKey="${id}" id="${id}"${attributes}>${before}<header>${header}</header></div>`;
    // A row as a bar with a button lays it out (`display: flex`, centred), the bar navigation.js marks. Each text's
    // x-height is the inline-block 1ex tall after it, which stands on its baseline.
    const mark = '<i style="display:inline-block;height:1ex"></i>';
    const face = (text) => text ? `<span data-exact-text>${text}${mark}</span>` : '<img data-symbol-path="M0 0h1v1H0z" alt="">';
    const row = (id, style, word = 'Edit', attributes = '', header = '', before = '') => `<div navigationKey="${id}" id="${id}"${attributes}><header data-exact-bar${header} style="display:flex;align-items:center;gap:8px">${before}${title('h1', 1, style, `Inbox${mark}`)}<button type="button" data-native data-button-style="bordered">${face(word)}</button></header></div>`;
    const clamp = 'font-size:27px;width:80px;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:1;overflow:hidden';
    const routes = [
      route('page', title('h1', 1)), route('computed', title('h2', 1)),
      route('small', title('h1', 1, 'font-size:17px')), route('tight', title('h1', 1, 'font-size:27px;line-height:1')),
      route('boxed', `<div>${title('h1', 1)}</div>`), route('empty', title('h1', 1, undefined, '')), route('space', title('h1', 1, undefined, ' ')),
      route('clamped', title('h1', 1, clamp, 'Inbox of every')), route('tall', title('h1', 1, 'font-size:27px;height:44px')),
      route('tapped', `<button style="display:flex;padding:0;border:0;background:none;font:inherit">${title('span', 1)}</button>`),
      route('own', title('h1', 1, 'font-size:27px;margin:0')), route('short', title('h1', 1, 'font-size:27px;height:20px;overflow:hidden')), route('second', title('h2', 2)), route('later', title('h1', 1), '', '<div></div>'),
      route('dialog', `<dialog open>${title('h1', 1)}</dialog>`), route('popover', `<div popover>${title('h1', 1)}</div>`),
      row('row-large', 'font-size:33px'), row('row-page', 'font-size:27px'), row('row-small', 'font-size:17px'),
      row('row-symbol', 'font-size:27px', ''), row('row-moved', 'font-size:27px;translate:0 2px'),
      row('row-modal', 'font-size:27px', 'Edit', ' navigationPresentation="modal"'),
      // The Back the bar draws shows a word (navigation.js marks the header); the author's Back control the bar hides is none
      row('row-back', 'font-size:27px', '', '', ' data-exact-back-word'),
      row('row-hidden-back', 'font-size:27px', '', '', '', '<button type="button" data-exact-bar-back=""><span data-exact-text>Back</span></button>'),
    ];
    // Each presented route and the routes pushed after it are a stack of their own.
    const presented = ['modal', 'fullscreen'].map((p) => `<div>${route(p, title('h1', 1), ` navigationPresentation="${p}"`)}${route(`${p}-pushed`, title('h1', 1))}</div>`).join('')
      + `<div>${route('leaving', title('h1', 1), ' navigationPresentation="modal" data-exiting')}${route('after-leaving', title('h1', 1))}</div>`
      + `<div>${route('closing', title('h1', 1), ' navigationPresentation="modal" data-exiting')}${route('closing-pushed', title('h1', 1), ' data-exiting')}</div>`;
    // In standards mode, as the shell's page is.
    await page.setContent(`<!doctype html><style>${sheet()}</style><div id="exact-root"><main navigationKey="page">${routes.join('')}</main>
      ${presented}<div id="line" style="font-size:27px;font-weight:700">Inbox</div></div>`);
    // Each bar's height, its heading's height, top margin, rise and translation, and the middle of each x-height in the
    // bar from its top.
    const got = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('[id] > header')].map((bar) => {
      const top = bar.getBoundingClientRect().top, heading = bar.querySelector('[role="heading"]'), round = (v) => Math.round(v * 10) / 10;
      const middles = [...bar.querySelectorAll('i')].map((i) => { const r = i.getBoundingClientRect(); return (r.top + r.bottom) / 2 - top; });
      const own = getComputedStyle(heading);
      return [bar.parentElement.id, { bar: round(bar.getBoundingClientRect().height), heading: round(heading.getBoundingClientRect().height), margin: own.marginTop, rise: own.getPropertyValue('--exact-title-rise'), translate: own.translate, middles }];
    })));
    const line = await page.evaluate(() => Math.round(document.getElementById('line').getBoundingClientRect().height * 10) / 10);
    // The shell's bar is 6 px of padding either side of its line and a 1 px edge; the large title's line is 33 px at 1.2.
    const large = Math.round((33 * 1.2 + 13) * 10) / 10;
    for (const id of ['page', 'computed', 'small', 'tight', 'boxed', 'empty', 'space', 'clamped', 'tapped', 'after-leaving', 'row-page', 'row-small']) expect([engine, id, got[id].bar]).toEqual([engine, id, large]);
    // Beside a word in a button the title rises so that their x-heights share a middle, to within 0.6 px (centred by
    // their boxes, a 33 px title's is 2 px lower), and beside the words of the Back the bar draws. A bar with only a
    // symbol or the Back control the bar hides, a modal route's bar and a title whose author moved it keep their places.
    for (const id of ['row-large', 'row-page', 'row-small']) expect([engine, id, Math.abs(got[id].middles[0] - got[id].middles[1]) <= 0.6]).toEqual([engine, id, true]);
    expect([engine, ['row-symbol', 'row-hidden-back', 'row-modal'].map((id) => [got[id].rise, got[id].translate])]).toEqual([engine, [['0px', 'none'], ['0px', 'none'], ['0px', 'none']]]);
    expect([engine, got['row-back'].rise]).toEqual([engine, got['row-page'].rise]);
    expect([engine, got['row-moved'].translate]).toEqual([engine, '0px 2px']);
    // The heading's box is its own but at least a line: one clamped line, the author's 44 px, a line for 20 px.
    expect([engine, got.clamped.heading, got.tall.heading, got.short.heading]).toEqual([engine, line, 44, line]);
    // The rest are the shell's bar around one line of their own.
    for (const id of ['own', 'second', 'later', 'modal', 'modal-pushed', 'fullscreen', 'fullscreen-pushed', 'closing-pushed']) expect([engine, id, got[id].bar]).toEqual([engine, id, line + 13]);
    expect([engine, got.dialog.margin, got.popover.margin]).toEqual([engine, '0px', '0px']);
    // At a 20 px root, with the size in `rem` as the JS target writes `title1`, the line is the large title's there.
    await page.setContent(`<!doctype html><style>${sheet()} html { font-size: 20px; }</style><div id="exact-root"><main navigationKey="page">
      ${route('page', title('h1', 1, 'font-size:1.6875rem'))}</main></div>`);
    expect([engine, await page.evaluate(() => Math.round(document.querySelector('#page > header').getBoundingClientRect().height * 10) / 10)]).toEqual([engine, Math.round((2.0625 * 20 * 1.2 + 13) * 10) / 10]);
  } finally { await browser.close(); }
}, 90000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a bar uses each runtime's large-title line at the current root`, async () => {
  const browser = await launch(engine);
  try {
    const page = await browser.newPage({ viewport: { width: 600, height: 2400 } });
    const errors = [];
    page.on('pageerror', error => errors.push(String(error)));
    const title = (style, text) => `<h1 role="heading" aria-level="1" style="font-size:var(--title-size);line-height:1.2;${style}">${text}</h1>`;
    const route = (id, content) => `<div navigationKey="${id}" id="${id}"><header>${content}</header></div>`;
    // The wasm host reads the nonlinear ramp; the JS target keeps proportional rem sizes. Each root is both an
    // initial size and a change on an already mounted page. Explicit typography keeps its own line and box.
    const applyTitle = glueCase(read('../glue.js'), 'large-title');
    const script = `<script>(() => {
      const root = document.getElementById("exact-root");
      globalThis.applyTitle = op => { switch (op.op) { ${applyTitle} } };
    })();</script>`;
    const sizes = [[14, 31, 25], [16, 33, 27], [20, 37, 31], [53, 60, 58]];
    for (const runtime of ['wasm', 'js']) for (const initial of sizes) {
      const cases = [
        ['plain', '', 'Inbox'], ['empty', '', ''], ['small', 'font-size:17px;line-height:1', 'Inbox'],
        ['tight', 'line-height:1', 'Inbox'], ['large', 'font-size:80px;line-height:1.2', 'Inbox'],
        ['margin', 'font-size:17px;line-height:1;margin:0', 'Inbox'],
      ];
      await page.setContent(`<!doctype html><style>${sheet()} html { font-size:${initial[0]}px; }</style><div id="exact-root">
        ${cases.map(([id, style, text]) => route(id, title(style, text))).join('')}</div>${script}`);
      for (const [root, wasmLarge, wasmTitle] of [initial, ...sizes.slice().reverse()]) {
        await page.evaluate(({ root, runtime, wasmLarge, wasmTitle }) => {
          document.documentElement.style.fontSize = `${root}px`;
          const app = document.getElementById('exact-root');
          app.style.setProperty('--title-size', runtime === 'wasm' ? `${wasmTitle}px` : '1.6875rem');
          if (runtime === 'wasm') globalThis.applyTitle({ op: 'large-title', size: wasmLarge });
        }, { root, runtime, wasmLarge, wasmTitle });
        const geometry = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('header')].map(bar => {
          const heading = bar.firstElementChild, css = getComputedStyle(heading);
          const b = bar.getBoundingClientRect(), h = heading.getBoundingClientRect();
          return [bar.parentElement.id, {
            height: b.height, heading: h.height,
            centre: (h.top + h.bottom) / 2 - (b.top + (b.height - 1) / 2),
            margin: parseFloat(css.marginTop), size: parseFloat(css.fontSize),
          }];
        })));
        const largeLine = (runtime === 'wasm' ? wasmLarge : 2.0625 * root) * 1.2;
        for (const id of ['plain', 'empty', 'small', 'tight', 'large']) {
          const got = geometry[id], wanted = Math.max(largeLine, got.heading);
          expect([engine, runtime, root, id, Math.abs(got.height - (wanted + 13)) < .05, Math.abs(got.centre) < .05])
            .toEqual([engine, runtime, root, id, true, true]);
        }
        expect(geometry.small.size).toBe(17);
        expect(geometry.large.size).toBe(80);
        expect(geometry.margin.margin).toBe(0);
      }
    }
    expect(errors).toEqual([]);
  } finally { await browser.close(); }
}, 90000);

engineTest.chromium('chromium: painted route titles match the web at several root sizes', async () => {
  const cargo = spawnSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: resolve(import.meta.dir, '../../..'), encoding: 'utf8' });
  expect([cargo.status, cargo.stderr]).toEqual([0, '']);
  const units = resolve(JSON.parse(cargo.stdout).build_directory, 'debug/build/exact-painted');
  const binary = (existsSync(units) ? readdirSync(units) : []).filter(hash => /^[0-9a-f]{16}$/.test(hash))
    .map(hash => resolve(units, hash, 'out', `route_titles-${hash}${EXE}`)).filter(existsSync).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
  if (!binary) throw new Error('build the headless fixture: cargo test -p exact-painted --test route_titles --no-run');
  const linux = spawnSync(binary, ['--exact', 'route_titles_keep_the_large_title_line', '--nocapture'], { encoding: 'utf8', timeout: 60000 });
  expect([linux.status, linux.stderr]).toEqual([0, '']);
  const layouts = JSON.parse(linux.stdout.match(/^ROUTE_TITLE_LAYOUT (.+)$/m)[1]);
  const browser = await launch('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 480, height: 2400 } });
    const font = (name) => readFileSync(new URL(`../../../scripts/fixtures/fonts/assets/DejaVuSans${name}.ttf`, import.meta.url)).toString('base64');
    const fonts = `@font-face { font-family: RouteTitle; src: url(data:font/ttf;base64,${font('')}); }
      @font-face { font-family: RouteTitle; font-weight: 700; src: url(data:font/ttf;base64,${font('-Bold')}); }
      #exact-root { font-family: RouteTitle; }`;
    const cases = [
      ['page'], ['normal', 'line-height:normal'], ['empty', '', ''], ['space', '', ' '], ['small', 'font-size:17px'], ['tight', 'line-height:1'],
      ['button'], ['boxed'], ['own', 'margin:0'], ['one-margin', 'margin-top:0'], ['sized', 'height:60px'],
      ['short', 'height:20px;overflow:hidden'], ['clamp', 'width:100px;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:1;overflow:hidden', 'Inbox of everything'],
      ['plain'], ['later'], ['modal'], ['dialog'], ['popover'],
    ];
    const html = cases.map(([name, style = '', words = 'Inbox']) => {
      let title = `<h1 role="heading" aria-level="1" style="font-size:1.6875rem;font-weight:700;line-height:1.2;${style}">${words}</h1>`;
      if (name === 'boxed') title = `<div style="display:flex;flex-direction:column">${title}</div>`;
      const surface = name === 'dialog' || name === 'popover';
      const button = name === 'button' || surface ? '<button style="appearance:none;width:60px;height:24px;padding:0;border:0">Edit</button>' : '';
      const header = name === 'button' || surface ? 'style="display:flex;align-items:center;gap:8px"'
        : name === 'plain' ? 'data-exact-said="appearance" style="appearance:none;padding:0;min-height:0;border:0"' : '';
      const route = `<div navigationkey="${name}" id="${name}"${name === 'modal' ? ' navigationPresentation="modal"' : ''}>
        ${name === 'later' ? '<div style="height:0"></div>' : ''}<header ${header}>${title}${button}</header></div>`;
      return name === 'dialog' ? `<dialog style="padding:0;border:0;width:480px">${route}</dialog>`
        : name === 'popover' ? `<div popover="manual" style="padding:0;border:0;width:480px">${route}</div>` : route;
    }).join('');
    await page.setContent(`<!doctype html><style>${sheet()}${fonts}</style><div id="exact-root">${html}</div>`);
    await page.evaluate(() => document.fonts.ready);
    await page.evaluate(() => {
      document.querySelector('dialog').showModal();
      document.querySelector('[popover]').showPopover();
    });
    for (const { root, boxes } of layouts) {
      const web = await page.evaluate(root => {
        document.documentElement.style.fontSize = `${root}px`;
        return Object.fromEntries([...document.querySelectorAll('[navigationkey]')].map(route => {
          const bar = route.querySelector('header').getBoundingClientRect(), title = route.querySelector('h1').getBoundingClientRect();
          return [route.id, [bar.height, title.top - bar.top, title.height]];
        }));
      }, root);
      for (const [name, expected] of Object.entries(boxes)) for (let i = 0; i < expected.length; i++) {
        // Chrome quantizes flow geometry to 1/64px; the kernel retains floats.
        // Normal font metrics differ by a pixel between the text engines;
        // the bar and the title's centre must still agree.
        if (name === 'normal' && i > 0) {
          if (i === 1) expect(web[name][1] + web[name][2] / 2).toBeCloseTo(expected[1] + expected[2] / 2, 1);
          continue;
        }
        expect(web[name][i], `${root}px ${name} dimension ${i}`).toBeCloseTo(expected[i], 1);
      }
    }
  } finally { await browser.close(); }
}, 90000);

// What the author writes wins (LLP 1115). In CSS a minimum outranks a size and a border box is never narrower than
// its padding, so the look's floor and padding would redraw `button width=84 height=24` as 84 by 36. The hosts name a
// written size (`data-exact-said`, host/web/src/element.rs) and the sheet steps aside on that axis. A written padding
// is UIKit's `contentInsets`, which no floor raises in any style, so there the button is its title's line (its font's
// own) and that padding, under a mouse and on a touch device, written inline (as the wasm runtime writes it) or in a
// class (the JS target's); an outline stays drawn around the padding. A face whose own line is 2em (`Tall`) grows the
// button past its floor, as a tall font grows a UIKit button, and its title's ink is drawn where it overhangs the
// title's box (WebKit has no `overflow-clip-margin`).
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a size or a padding the author wrote on a platform button is its box, and an unsaid one keeps the look's floor`, async () => {
  const browser = await launch(engine);
  try {
    for (const touch of [false, true]) {
      const context = await browser.newContext({ viewport: { width: 600, height: 400 }, hasTouch: touch, ...(touch && engine === 'chromium' ? { isMobile: true } : {}) });
      const page = await context.newPage();
      const button = (id, style, said, look = 'bordered', own = '') => `<button type="button" data-native data-button-style="${look}" id="${id}"${own && ` class="${own}"`} style="display:grid;${style}"${said ? ` data-exact-said="${said}"` : ''}><span data-exact-text>Go</span></button>`;
      await page.setContent(`<meta name="viewport" content="width=device-width, initial-scale=1"><style>${sheet()} #exact-root#exact-root { & .flush { padding-top: 0; padding-bottom: 0; } } @font-face { font-family: Tall; src: local("Arial"), local("Helvetica"), local("DejaVu Sans"); ascent-override: 150%; descent-override: 50%; line-gap-override: 0%; }</style><div id="exact-root">
        ${button('unsized', '')}${button('sized', 'width:84px;height:24px', 'width height')}${button('square', 'width:28px;height:28px', 'width height')}${button('short', 'height:24px', 'height')}${button('unsaid', 'width:28px;height:28px')}
        ${button('plain', 'padding-top:0;padding-bottom:0', 'padding-block', 'plain')}${button('borderless', '', 'padding-block', 'borderless', 'flush')}${button('gray', '', 'padding-block', 'gray', 'flush')}${button('filled', 'padding:0', 'padding-inline padding-block', 'filled')}
        ${button('outline', 'padding:0', 'padding-inline padding-block')}${button('inset', 'padding-top:4px;padding-bottom:4px', 'padding-block', 'plain')}${button('padding-unsaid', 'padding-top:0;padding-bottom:0', '', 'plain')}
        ${button('one-side', 'padding-top:0', 'padding-block', 'plain')}
        <div role="radiogroup">${button('segment', 'padding:0', 'padding-block padding-inline', 'gray').replace('type="button"', 'type="button" role="radio"')}</div>
        <div role="menu">${button('menu-row', 'padding:0', 'padding-block padding-inline', 'plain')}</div>
        ${button('bound', 'padding-top:0;padding-bottom:0', '', 'plain').replace('data-native', 'data-native data-exact-padding-top data-exact-padding-bottom')}
        <div style="font-family:Tall">${button('tall', '')}</div>

      </div><script>${helpers}</script>`);
      // A box less its title's, each way.
      const got = await page.evaluate(() => {
        const around = (id) => { const title = document.querySelector(`#${id} > span`).getBoundingClientRect(), b = box(id); return [b[2] - title.width, b[3] - title.height].map((v) => Math.round(v * 100) / 100); };
        // The title's font on its own line (`normal`), which a title sits on, as UIKit lays out a label.
        const title = document.querySelector('#plain > span'), own = document.createElement('div');
        own.style.font = getComputedStyle(title).font; own.style.lineHeight = 'normal'; own.textContent = 'Go'; document.body.append(own);
        const normal = Math.round(own.getBoundingClientRect().height * 100) / 100; own.remove();
        return { line: Math.round(title.getBoundingClientRect().height * 100) / 100, normal, unsized: box('unsized')[3], sized: box('sized').slice(2), square: box('square').slice(2), short: box('short')[3], unsaid: box('unsaid').slice(2), plain: around('plain')[1], borderless: around('borderless')[1], gray: around('gray')[1], filled: around('filled'), outline: around('outline'), inset: around('inset')[1], paddingUnsaid: box('padding-unsaid')[3], oneSide: around('one-side')[1], segment: box('segment')[3], menu: box('menu-row')[3], bound: around('bound')[1], tall: [document.querySelector('#tall > span').getBoundingClientRect().height, box('tall')[3]], clip: ['overflow', 'overflowClipMargin'].map((p) => getComputedStyle(document.querySelector('#tall > span'))[p]) };
      });
      const floor = touch ? 44 : 36;
      // `unsaid` and `paddingUnsaid`: the floor, were the host not to say.
      expect([engine, touch, got]).toEqual([engine, touch, { line: got.normal, normal: got.normal, unsized: floor, sized: [84, 24], square: [28, 28], short: 24, unsaid: [floor, floor], plain: 0, borderless: 0, gray: 0, filled: [0, 0], outline: [2, 2], inset: 8, paddingUnsaid: floor, oneSide: 7, segment: touch ? 38 : 30, menu: touch ? 44 : 32, bound: 0, tall: [32, Math.max(floor, 48)], clip: ['clip', engine === 'webkit' ? undefined : '8px'] }]);
      await context.close();
    }
  } finally { await browser.close(); }
}, 90000);

// LLP 1116.020 D2: a sheet's bar says the name of a button whose face is only a symbol. A width its author wrote for
// the symbol, inline (the wasm runtime) or in a class (the JS target), leaves the word its padding and its wash, as
// UIKit sizes a bar item to its title: 16 px either side of the word, inside the bar, in either direction. Two long
// names in a narrow bar both stay in it, each word ending in an ellipsis.
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a sheet's bar word keeps its padding whatever width its author wrote`, async () => {
  const browser = await launch(engine);
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 300 }, colorScheme: 'light' });
    const word = (id, attributes) => `<button type="button" data-native data-button-style="bordered" aria-label="Cancel" id="${id}" ${attributes}><img data-symbol-source="symbol:sf/xmark" alt=""></button>`;
    await page.setContent(`<!doctype html><style>${sheet()} #exact-root#exact-root .sized { width: 44px; height: 44px; display: flex; }</style><div id="exact-root">
      <div navigationKey="1" navigationPresentation="modal"><header id="bar" style="display:flex;align-items:center"><div style="flex:1;min-width:0"><h2>Last Parked</h2></div>
      ${word('inline', 'data-exact-said="width height" style="width:44px;height:44px;display:flex"')}${word('class', 'data-exact-said="width height" class="sized"')}${word('unsized', 'style="display:grid"')}</header></div>
    </div><script>${helpers}</script>`);
    // Its padding, the room its box gives beyond its word, its height, and whether it is inside the bar's padding.
    const fit = (id) => page.evaluate((id) => {
      const [x, , width, height] = box(id), [bar, , barWidth] = box('bar');
      return [[css(id, 'paddingInlineStart'), css(id, 'paddingInlineEnd')], Math.round(width - parseFloat(css(id, 'width', '::after'))), height, x >= bar + 16 && x + width <= bar + barWidth - 16];
    }, id);
    // A pixel in each of its paddings, half way down.
    const pixels = async (id) => {
      const { width, height, data } = decodePng(await page.locator(`#${id}`).screenshot());
      return [4, width - 5].map((x) => [...data.subarray((Math.floor(height / 2) * width + x) * 4, (Math.floor(height / 2) * width + x) * 4 + 3)]);
    };
    for (const dir of ['rtl', 'ltr']) {
      await page.evaluate((dir) => { document.documentElement.dir = dir; }, dir);
      for (const id of ['inline', 'class', 'unsized']) {
        const at = [engine, dir, id];
        expect([at, await fit(id)]).toEqual([at, [['16px', '16px'], 34, id === 'unsized' ? 36 : 44, true]]);
        // The pointer's wash fills the padding on both sides: a pixel in each matches the other and not the ground.
        const [ground] = await pixels(id);
        await page.hover(`#${id}`);
        const [start, end] = await pixels(id);
        expect([at, start, end.join() === start.join(), start.join() !== ground.join()]).toEqual([at, start, true, true]);
        await page.mouse.move(1, 299);
      }
    }
    await page.evaluate(() => { const b = document.getElementById('class'); b.removeAttribute('data-exact-said'); b.setAttribute('data-exact-width', ''); b.setAttribute('data-exact-height', ''); });
    expect([engine, 'bound width', await fit('class')]).toEqual([engine, 'bound width', [['16px', '16px'], 34, 44, true]]);
    await page.setViewportSize({ width: 320, height: 300 });
    await page.evaluate(() => { for (const [id, name] of [['inline', 'Abbrechen und verwerfen'], ['class', 'Speichern und schließen']]) document.getElementById(id).setAttribute('aria-label', name); document.getElementById('unsized').remove(); document.getElementById('inline').after(document.querySelector('#bar > div')); });
    const narrow = [await fit('inline'), await fit('class'), await page.evaluate(() => [box('inline')[0] + box('inline')[2] <= box('class')[0], css('inline', 'textOverflow', '::after'), css('inline', 'overflowX', '::after')])];
    expect([engine, 'narrow', narrow]).toEqual([engine, 'narrow', [[['16px', '16px'], 34, 44, true], [['16px', '16px'], 34, 44, true], [true, 'ellipsis', 'hidden']]]);
    // A button its author made a block keeps the word a block of its own, which `text-overflow` ends.
    await page.evaluate(() => { document.getElementById('inline').style.display = 'block'; });
    expect([engine, 'narrow block', await fit('inline'), await page.evaluate(() => css('inline', 'display', '::after'))]).toEqual([engine, 'narrow block', [['16px', '16px'], 34, 44, true], 'block']);
  } finally { await browser.close(); }
}, 90000);

// A part colour's alpha is its only opacity. Removing it restores the look's default.
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: authored placeholder colour and reset in both schemes`, async () => {
  const browser = await launch(engine);
  try {
    for (const scheme of ['light', 'dark']) {
      const page = await browser.newPage({ colorScheme: scheme });
      await page.setContent(`<style>${sheet()}</style><div id="exact-root">
        <input data-native placeholder="Search"><textarea data-native placeholder="Notes"></textarea>
      </div>`);
      const sample = () => page.evaluate(() => [...document.querySelectorAll('input, textarea')].map(el => {
        const css = getComputedStyle(el, '::placeholder');
        return [css.color, css.opacity];
      }));
      const original = await sample();
      for (const color of ['rgb(255, 0, 0)', 'rgba(255, 0, 0, 0.5)']) {
        await page.evaluate(color => {
          for (const el of document.querySelectorAll('input, textarea')) el.style.setProperty('--exact-placeholder-color', color);
        }, color);
        expect([scheme, await sample()]).toEqual([scheme, [[color, '1'], [color, '1']]]);
        await page.evaluate(() => {
          for (const el of document.querySelectorAll('input, textarea')) el.disabled = true;
        });
        expect([scheme, 'disabled', await sample()]).toEqual([scheme, 'disabled', [[color, '1'], [color, '1']]]);
        await page.evaluate(() => {
          for (const el of document.querySelectorAll('input, textarea')) el.disabled = false;
        });
      }
      await page.evaluate(() => {
        for (const el of document.querySelectorAll('input, textarea')) el.removeAttribute('style');
      });
      expect([scheme, await sample()]).toEqual([scheme, original]);
      await page.close();
    }
  } finally { await browser.close(); }
}, 90000);

for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine](`${engine}: a primary row press fills the cell and hides only platform separators`, async () => {
  const browser = await suiteBrowser(engine);
  const page = await browser.newPage();
  try {
    await page.setContent(withLook(shell).match(/<style>[\s\S]*?<\/style>/)[0] + `
      <div id="exact-root">
        <div data-listrows="true" style="width:300px">
          <div id="previous" style="height:40px">Previous</div>
          <div id="cell" data-listitemkey="a"><button id="primary" data-exact-on="press" style="width:100%;height:56px">Row</button></div>
          <div id="next" style="height:40px">Next</div>
          <div id="accessory-cell" data-listitemkey="b"><div id="accessory-row" data-exact-on="press"><button id="accessory" data-exact-on="press">Follow</button></div></div>
          <div id="card-cell" data-listitemkey="c"><button id="card" data-exact-on="press" data-exact-said="background-color" style="background-color:white;width:100%;height:56px">Card</button></div>
          <div id="native-cell"><button id="native" data-button-style="filled">Native accessory</button></div>
          <div id="authored-cell"><button id="authored" data-exact-on="press" style="--exact-press:0.9">Authored feedback</button></div>
          <div id="outer-cell"><div data-listrows="true"><div id="nested" data-exact-on="press" style="height:40px">Nested row</div></div></div>
          <div id="shadow" data-exact-said="box-shadow" style="box-shadow:inset 0 -2px red;height:40px">Authored shadow</div>
          <div id="after-shadow" data-exact-on="press" style="height:40px">After shadow</div>
        </div>
      </div>`);
    for (const colorScheme of ['light', 'dark']) {
      await page.emulateMedia({ colorScheme });
      const seen = await page.evaluate(() => {
        const el = id => document.getElementById(id);
        const background = id => getComputedStyle(el(id)).backgroundImage;
        const shadow = id => getComputedStyle(el(id)).boxShadow;
        el('primary').setAttribute('data-pressed', '');
        const cell = { width:el('cell').getBoundingClientRect().width, child:el('primary').getBoundingClientRect().width,
          fill:background('cell'), childFill:background('primary'), separator:shadow('cell'), above:shadow('previous'), below:shadow('next') };
        el('primary').removeAttribute('data-pressed');
        const restored = [shadow('cell'), shadow('previous')];
        el('native').setAttribute('data-pressed', ''); const native = background('native-cell'); el('native').removeAttribute('data-pressed');
        for (const mark of ['data-pressed', 'data-exact-press-own']) el('authored').setAttribute(mark, '');
        const authored = [background('authored-cell'), background('authored')].join(); el('authored').removeAttribute('data-pressed');
        el('nested').setAttribute('data-pressed', ''); const nested = [background('nested'), background('outer-cell')]; el('nested').removeAttribute('data-pressed');
        const own = shadow('shadow'); el('after-shadow').setAttribute('data-pressed', '');
        const kept = shadow('shadow'); el('after-shadow').removeAttribute('data-pressed');
        el('accessory').setAttribute('data-pressed', '');
        const accessory = [background('accessory'), background('accessory-row'), shadow('accessory-cell'), shadow('next')];
        el('accessory').removeAttribute('data-pressed');
        el('card').setAttribute('data-pressed', '');
        const card = [background('card'), background('card-cell'), shadow('card-cell'), shadow('accessory-cell')];
        el('card').removeAttribute('data-pressed');
        return {cell, restored, native, authored, nested, own, kept, accessory, card};
      });
      expect([colorScheme, seen.cell.width, seen.cell.child]).toEqual([colorScheme, 300, 300]);
      expect(seen.cell.childFill).toStartWith('linear-gradient(');
      expect([seen.cell.fill, seen.cell.separator, seen.cell.above]).toEqual(['none', 'none', 'none']);
      expect(seen.cell.below).not.toBe('none');
      expect(seen.restored.every(value => value !== 'none')).toBe(true);
      expect([seen.native, seen.authored, seen.nested[1]]).toEqual(['none', 'none,none', 'none']);
      expect(seen.nested[0]).toStartWith('linear-gradient(');
      expect(seen.kept).toBe(seen.own);
      for (const control of [seen.accessory, seen.card]) {
        expect(control[0]).toStartWith('linear-gradient(');
        expect(control[1]).toBe('none');
        expect(control.slice(2).every(value => value !== 'none')).toBe(true);
      }
    }
  } finally {
    await page.close();
    await browser.close();
  }
}, 30000);
