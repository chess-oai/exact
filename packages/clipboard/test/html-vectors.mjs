// The text/html vectors (html-vectors.json, LLP 1133.006 D1, expo/exact#1588) through the web host's sanitizer in
// Chromium and Apple's on this Mac: the columns AndroidHtmlTest.kt compares Android's tokenizer with. Android's own
// column is the test's. A vector Foundation cannot read (a lone surrogate) has no Apple column.
//
// usage: bun packages/clipboard/test/html-vectors.mjs [--write]   (macOS, with Playwright's Chromium installed)
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { chromium } from 'playwright-core';

const here = import.meta.dir, root = resolve(here, '../../..'), file = join(here, 'html-vectors.json');
const vectors = JSON.parse(readFileSync(file, 'utf8'));
const lone = (s) => /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(s);

// The web host's own sanitizer, as `web/index.js` writes it, run on a page.
const source = readFileSync(join(here, '../web/index.js'), 'utf8');
const body = source.slice(source.indexOf('const formatting'), source.indexOf('const hex ='));
const browser = await chromium.launch();
let web;
try {
  const page = await browser.newPage();
  web = await page.evaluate(({ body, inputs }) => {
    const sanitizedHTML = new Function(`${body}; return sanitizedHTML;`)();
    return inputs.map((i) => { try { return sanitizedHTML(i); } catch (e) { return { error: String(e) }; } });
  }, { body, inputs: vectors.map((v) => v.input) });
  console.log(`web: Chromium ${browser.version()}`);
} finally { await browser.close(); }

// Apple's module, written under the agent to a private pasteboard and read back (HtmlVectors.swift).
const out = mkdtempSync(join(tmpdir(), 'clipboard-html-'));
const run = (cmd, args) => {
  const r = spawnSync(cmd, args, { cwd: root, env: { ...process.env, EXACT_DEVICE: '' }, encoding: 'utf8', timeout: 300_000 });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')}: ${r.stdout}\n${r.stderr}`);
};
let apple;
try {
  run('xcrun', ['swiftc', '-parse-as-library', '-emit-library', '-static', '-module-name', 'ExactPackage', '-emit-module',
    '-emit-module-path', join(out, 'ExactPackage.swiftmodule'), 'host/apple/modules/ExactPackage.swift', '-o', join(out, 'libExactPackage.a')]);
  run('xcrun', ['swiftc', '-parse-as-library', '-I', out, '-L', out, '-lExactPackage', 'packages/clipboard/apple/Clipboard.swift',
    'packages/clipboard/test/HtmlVectors.swift', '-o', join(out, 'vectors')]);
  writeFileSync(join(out, 'in.json'), JSON.stringify(vectors.map((v) => ({ input: lone(v.input) ? '' : v.input }))));
  run(join(out, 'vectors'), [join(out, 'in.json'), join(out, 'out.json')]);
  apple = JSON.parse(readFileSync(join(out, 'out.json'), 'utf8')).map((a, i) => lone(vectors[i].input) ? null : a);
} finally { rmSync(out, { recursive: true, force: true }); }

let changed = 0;
vectors.forEach((v, i) => {
  for (const [key, value] of [['web', web[i]], ['apple', apple[i]]]) {
    if (JSON.stringify(v[key]) === JSON.stringify(value)) continue;
    changed++;
    console.log(`${v.name}: ${key} was ${JSON.stringify(v[key])?.slice(0, 200)}, now ${JSON.stringify(value)?.slice(0, 200)}`);
    v[key] = value;
  }
});
if (process.argv.includes('--write')) writeFileSync(file, `${JSON.stringify(vectors, null, 1).replace(/[\u007f-\uffff]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`)}\n`);
console.log(changed ? `${changed} recorded output(s) differ${process.argv.includes('--write') ? ', written' : ''}` : 'every recorded output holds');
process.exit(changed && !process.argv.includes('--write') ? 1 : 0);
