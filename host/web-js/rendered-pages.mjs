// Builds a Contract source as a web app and hands its rendered pages to a check, for the
// document tests (`document-render.test.mjs`, `document-layout.test.mjs`).
import { expect } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { webCompiler } from './module.mjs';

// The start tags of `page` that repeat an attribute, which is a parse error: the parser keeps the first and drops
// the rest. Comments and the contents of scripts and styles are no tags.
export function repeatedAttributes(page) {
  const stripped = page.replace(/<!--[^]*?-->|(<(script|style)\b(?:"[^"]*"|'[^']*'|[^>])*>)[^]*?<\/\2\s*>/gi, (_, open) => open ?? '');
  const tags = stripped.match(/<[a-z][^\s>]*(?:\s+[^\s=>]+(?:=(?:"[^"]*"|'[^']*'|[^\s>]*))?)*\s*>/gi) ?? [];
  return tags.filter(tag => {
    const names = [...tag.matchAll(/\s([^\s=>]+)(?:=(?:"[^"]*"|'[^']*'|[^\s>]*))?/g)].map(([, name]) => name.toLowerCase());
    return new Set(names).size !== names.length;
  });
}

export async function renderedPages(source, check, files = {}, manifest = {}, renderer = 'js') {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/head-render-test-'));
  try {
    if (renderer === 'js') writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Head Render Test', app: { id: 'test.heads', name: 'Head Render Test' }, host: { web: {} }, ...manifest }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(resolve(dir, name)), { recursive: true });
      writeFileSync(resolve(dir, name), text);
    }
    const app = renderer === 'rust' ? ['caltrain', '--contract', resolve(dir, 'app.contract')] : ['head-render-test'];
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', ...app, '--out', resolve(dir, 'dist'), '--render', renderer], {
      cwd: root, env: { ...process.env, ...(renderer === 'js' ? { EXACT_APP_DIR: dir } : {}) }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    const html = path => readFileSync(resolve(dir, 'dist', path, 'index.html'), 'utf8');
    for (const page of new Bun.Glob('**/*.html').scanSync(resolve(dir, 'dist'))) expect([page, repeatedAttributes(readFileSync(resolve(dir, 'dist', page), 'utf8'))]).toEqual([page, []]);
    await check(path => {
      const page = html(path);
      return [/<title>([^<]*)<\/title>/.exec(page)?.[1], /<meta name="description" content="([^"]*)" data-exact-head>/.exec(page)?.[1]];
    }, html, resolve(dir, 'dist'));
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

// A `--render rust` build is made once, outside every test's own time: cold, build.mjs compiling Caltrain's
// data module and its renderer (caltrain-render) outlasted a test's 60 or 180 s, and more so behind another build's
// cargo lock. The warm-up is a build as the tests make one, so it builds exactly what they will reuse.
export const warmRustRenderer = () => renderedPages('routes nav\n  home "/" render=build\n\ncomponent Warm\n  view\n    text "warm"\n', () => {}, {}, {}, 'rust');
