import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { absent, analyze, inside, planRules, select, tokens, written } from './page-style.mjs';

// The same sheet and documents as page_style.rs's test: the two renderers select alike (LLP 1048.007 D4).
const CSS = ':root{--a:red;--b:var(--a);--c:blue;--d:green}p{color:var(--b)}@media (hover:hover){:where(html:not([data-x])){button:hover{color:var(--c)}dialog{color:red}}}.c9{x:1}';

test('a page keeps the rules its markup can meet, and the custom properties they read', () => {
  const rules = analyze(CSS);
  expect(JSON.stringify(rules.map(rule => rule.slice(0, 3)))).toBe('[["",":root{--a:red;--b:var(--a);--c:blue;--d:green}",[[]]],["","p{color:var(--b)}",[["t:p"]]],["@media (hover:hover){:where(html:not([data-x])){","button:hover{color:var(--c)}",[["t:button"]]],["@media (hover:hover){:where(html:not([data-x])){","dialog{color:red}",[["t:dialog"]]],["",".c9{x:1}",[["c:c9"]]]]');
  expect(select(rules, tokens('<p title="a>b">x</p><button>y</button>'))).toBe(':root{--a:red;--b:var(--a);--c:blue}p{color:var(--b)}@media (hover:hover){:where(html:not([data-x])){button:hover{color:var(--c)}}}');
  expect(select(rules, tokens('<p style="margin:var(--d)">x</p>'))).toBe(':root{--a:red;--b:var(--a);--d:green}p{color:var(--b)}');
  expect(select(rules, tokens('<b class="c9">'))).toBe('.c9{x:1}');
});

// A page's tokens are read from its root on, and its `<html>`, which is before that, has a `dir` and a `lang`.
test("a page keeps the rules that read its document's direction and language", () => {
  const rules = analyze(':where([dir="rtl"]){--x:1}[lang="ar"] p{x:2}[dir="rtl"] q{x:3}');
  expect(select(rules, tokens('<p>x</p>'))).toBe(':where([dir="rtl"]){--x:1}[lang="ar"] p{x:2}');
});

test('the shell gives symbol paint and sizing rules only to pages with symbols, and the forced-colours ink to a page with a symbol or a tinted raster', () => {
  const shell = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
  const rules = analyze(shell.match(/<style>([\s\S]*?)<\/style>/)[1].replace(/\/\*[\s\S]*?\*\//g, ''));
  const page = image => select(rules, tokens(`<div id="exact-root">${image}</div>`));
  const raster = page('<img src="raster.png">');
  expect(raster).not.toContain('img[data-symbol-path]');
  expect(raster).not.toContain('img[data-symbol-file]');
  const symbol = page('<img data-symbol-path="M0 0h1v1H0Z">');
  expect(symbol).toContain('--exact-tint: currentColor');
  expect(symbol).toContain('width: calc(1em * var(--exact-symbol-scale, 1))');
  expect(symbol).toContain('aspect-ratio: 1');
  expect(symbol).toContain('mask-size: var(--exact-symbol-fit, var(--exact-tint-size))');
  expect(symbol).toContain('mask-position: var(--exact-symbol-position, var(--exact-object-position))');
  const forced = '#exact-root#exact-root img:is([data-exact-tinted], [data-symbol-path])';
  expect(symbol).toContain(forced);
  expect(page('<img data-exact-tinted src="raster.png">')).toContain(forced);
  expect(raster).not.toContain(forced);
  expect(page('<img data-symbol-file src="icon.svg">')).toContain('img[data-symbol-file]');
});

test("a plan's sheet leaves out the rules that need, inside the root, a tag or an attribute nothing writes", () => {
  expect([
    '#exact-root dialog', '#exact-root>div input', '#exact-root a~[data-x]', ':where(#exact-root dialog)::backdrop',
    '#exact-root ~ dialog', 'body:has(#exact-root) input', '#exact-root:has(+ dialog)', '#exact-root[data-x]', 'dialog', 'p, #exact-root q',
  ].map(inside)).toEqual([
    [['t:dialog']], [['t:div', 't:input']], [['t:a', 'a:data-x']], [['t:dialog']],
    [[]], [[]], [[]], [[]], [[]], [[], ['t:q']],
  ]);
  const rules = analyze(':root{--a:red}#exact-root button[data-button-style]{color:var(--a)}#exact-root :is(input,select){x:1}'
    + 'input{x:2}#exact-root ~ dialog{x:3}@media (hover:hover){#exact-root dialog{x:4}}#exact-root{&>[aria-selected]{x:5}[role=tab]{x:6}}');
  // Nested: `&` stands for its parent, and a selector without one is below it.
  expect(rules.map(([, , , within]) => within)).toEqual([[[]], [['t:button', 'a:data-button-style']], [['t:input'], ['t:select']], [[]], [[]], [['t:dialog']],
    [['a:aria-selected']], [['a:role']]]);
  // As if the plan and Exact's code write `button`, `select` and `role`, and nothing else: the rules that need
  // something else inside the root go; `input{}` and the root's sibling's stay, and so does `:root`.
  const made = new Set(['t:button', 't:select', 'a:role']);
  const without = absent(rules, token => made.has(token));
  expect([...without].sort()).toEqual(['a:aria-selected', 'a:data-button-style', 't:dialog', 't:input']);
  expect(written(planRules(rules, without))).toBe(':root{--a:red}#exact-root :is(input,select){x:1}input{x:2}#exact-root ~ dialog{x:3}#exact-root{[role=tab]{x:6}}');
  // A page of that plan selects from the plan's sheet as from the whole one.
  const page = tokens('<div id="exact-root"><select role="tab"></select></div>');
  expect(select(planRules(rules, without), page)).toBe(select(rules, page));
});

// A value the kernel keeps as written can hold a comment (an `env()` fallback's), and a brace in a comment opens or
// closes no rule: the rules beside it are the sheet's, and what the comment holds is no rule.
test('a brace in a comment is no rule boundary', () => {
  for (const comment of ['@font-face{', '}}@font-face{}', '"']) {
    const padded = `.c1{padding-left:env(safe-area-inset-left, 8px /* ${comment} */)}`;
    const rules = analyze(`#exact-root#exact-root{${padded}.c2{x:1}}p{x:2}`);
    expect([comment, rules.map(([wrap, rule]) => wrap + rule)]).toEqual([comment, [`#exact-root#exact-root{${padded}`, '#exact-root#exact-root{.c2{x:1}', 'p{x:2}']]);
    expect(written(rules)).toBe(`#exact-root#exact-root{${padded}.c2{x:1}}p{x:2}`);
  }
});

test('a semicolon inside a :root comment is no declaration boundary', () => {
  const p = tokens('<p>x</p>');
  expect(select(analyze(':root{--a:1 /* ; */;--b:2}p{x:var(--b)}'), p)).toBe(':root{--b:2}p{x:var(--b)}');
  expect(select(analyze(':root{--a:1 /* ; " ( */;--b:2}p{x:var(--a)}'), p)).toBe(':root{--a:1 /* ; " ( */}p{x:var(--a)}');
  expect(select([['', ':root{--a:1 /* ; --b:2}', [[]]], ['', 'p{x:var(--a)}', [['t:p']]]], p)).toBe(':root{--a:1 /* ; --b:2}p{x:var(--a)}');
});

test('CSS var() matching is ASCII case-insensitive in page-style', () => {
  const sheet = ':root{--a:1;--b:VAR(--a);--c:2}p{x:Var(--b)}';
  expect(select(analyze(sheet), tokens('<p>x</p>'))).toBe(':root{--a:1;--b:VAR(--a)}p{x:Var(--b)}');
  expect(select(analyze(':root{--a:1;--b:2}'), tokens('<p style="color:VAR(--a)">x</p>'))).toBe(':root{--a:1}');
});

// A site that renders its pages holds the build's analyzed sheet. Without it a page would carry the whole sheet, so
// no page renders, and the error names the file.
test('a renderer needs the analyzed sheet', async () => {
  const { renderer } = await import('./render.mjs');
  const files = { 'shell.html': '<html><head><title>T</title><meta name="viewport" content="width=device-width">\n</head><body><div id="exact-root"></div></body></html>', '.gen/server.js': '' };
  const read = path => { if (!(path in files)) throw Object.assign(new Error(`ENOENT: ${path}`), { code: 'ENOENT' }); return Buffer.from(files[path]); };
  expect(() => renderer('', { read })).toThrow('.gen/page-style.json');
  files['.gen/page-style.json'] = '{';
  expect(() => renderer('', { read })).toThrow('.gen/page-style.json');
  files['.gen/page-style.json'] = '[]';
  expect(typeof renderer('', { read })).toBe('function');
});
