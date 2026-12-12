import { expect, test } from 'bun:test';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { bakeHeadLinks, decodeHtmlAttr, givenModule, stageBakePlans, webCompiler } from './module.mjs';
import { sealEnvelope } from '../../scripts/deploy-signing.mjs';
import { webEnvelope } from '../web/serve.mjs';

const ROOT = resolve(import.meta.dir, '../..');

test('decodeHtmlAttr and bakeHeadLinks decode full HTML character references and rebase links against source base', () => {
  expect(decodeHtmlAttr('?title=Caf&eacute;&amp;v=1')).toBe('?title=Café&v=1');
  expect(decodeHtmlAttr('&copy=1&copycat&copy/&copy;&notit;&notin;&not;&not/&amp&amp')).toBe('&copy=1&copycat©/©&notit;∉¬¬/&&');
  expect(decodeHtmlAttr('&NotEqualTilde;&frac12;&sup2;&ThickSpace;&Tab;&NewLine;')).toBe('≂̸½²  \t\n');
  expect(decodeHtmlAttr('&#128;&#146;&#159;&#0;&#xD800;&#x110000;&#x2b&#46;&amp;eacute;&notanentity;')).toBe('€’Ÿ\uFFFD\uFFFD\uFFFD+.&eacute;&notanentity;');

  const ENV = 'type="application/vnd.exact.envelope+json"';
  const extBase = bakeHeadLinks(
    `<!doctype html><base href="https://feeds.example.org/"><link rel="alternate" ${ENV} href="exact.json"><link rel="manifest" href="manifest.json">`,
    null,
  );
  expect(extBase.hasEnvelope).toBe(false);
  expect(extBase.links).toEqual([
    `<link rel="alternate" ${ENV} href="https://feeds.example.org/exact.json">`,
    '<link rel="manifest" href="https://feeds.example.org/manifest.json">',
  ]);

  const extQuery = bakeHeadLinks(
    `<!doctype html><base href="https://feeds.example.org/news/"><link rel="alternate" ${ENV} href="exact.json?title=Caf&eacute;&amp;v=1"><link rel="manifest" href="/abs.json">`,
    null,
  );
  expect(extQuery.hasEnvelope).toBe(false);
  expect(extQuery.links).toEqual([
    `<link rel="alternate" ${ENV} href="https://feeds.example.org/news/exact.json?title=Caf%C3%A9&amp;v=1">`,
    '<link rel="manifest" href="https://feeds.example.org/abs.json">',
  ]);

  // Same-origin subdirectory base rewrites to root-relative paths without leaking the synthetic origin.
  const subBase = bakeHeadLinks(
    `<!doctype html><base href="/feeds/"><link rel="alternate" ${ENV} href="exact.json"><link rel="manifest" href="//other.example.org/m.json">`,
    null,
  );
  expect(subBase.hasEnvelope).toBe(true);
  expect(subBase.links).toEqual([
    `<link rel="alternate" ${ENV} href="/feeds/exact.json">`,
    '<link rel="manifest" href="//other.example.org/m.json">',
  ]);

  // A link `host.web.head` wrote is the manifest's to emit, not the bake's: it still names the envelope, but is not carried.
  expect(bakeHeadLinks('<!doctype html><base href="/feeds/"><link rel="alternate" href="../exact.json">', null))
    .toEqual({ links: [], hasEnvelope: true });
  expect(bakeHeadLinks(`<link rel="alternate stylesheet" href="/dim.css" id="dim-style"><link rel="alternate" type="application/rss+xml" href="/feed.xml"><link rel="alternate" ${ENV} href="./exact.json"><link rel="manifest" href="./manifest.json"><meta name="theme-color" content="#fff"><meta name="author" content="A">`, null))
    .toEqual({ links: [`<link rel="alternate" ${ENV} href="./exact.json">`, '<link rel="manifest" href="./manifest.json">', '<meta name="theme-color" content="#fff">'], hasEnvelope: true });

  const protoBase = bakeHeadLinks(
    '<!doctype html><base href="//feeds.example.org/"><link rel="manifest" href="manifest.json">',
    null,
  );
  expect(protoBase.hasEnvelope).toBe(false);
  expect(protoBase.links).toEqual(['<link rel="manifest" href="//feeds.example.org/manifest.json">']);

  const originBase = bakeHeadLinks(
    `<!doctype html><base href="https://app.example.com/sub/"><link rel="alternate" ${ENV} href="../exact.json">`,
    'https://app.example.com',
  );
  expect(originBase.hasEnvelope).toBe(true);
  expect(originBase.links).toEqual([`<link rel="alternate" ${ENV} href="/exact.json">`]);

  const noBase = bakeHeadLinks(
    '<!doctype html><link rel="manifest" href="https://feeds.example.org/m.json?title=Caf&eacute;&amp;copy=1" href="ignored.json">',
    null,
  );
  expect(noBase.hasEnvelope).toBe(false);
  expect(noBase.links).toEqual(['<link rel="manifest" href="https://feeds.example.org/m.json?title=Café&amp;copy=1">']);

  // Double-slash local pathname is not misclassified as /exact.json; empty href with envelope MIME is.
  expect(bakeHeadLinks('<link rel="alternate" href="https://app.example.com//feeds/exact.json">', 'https://app.example.com').hasEnvelope).toBe(false);
  expect(bakeHeadLinks(`<link rel="alternate" ${ENV} href="">`, null).hasEnvelope).toBe(true);
  // A `data:` or `javascript:` base leaves the document's own base URL, as HTML's frozen base URL does, so links
  // resolve against the page and are not rebased.
  for (const scheme of ['data:text/html,hi', 'javascript:void(0)']) {
    expect(bakeHeadLinks(`<base href="${scheme}"><link rel="alternate" href="exact.json">`, null)).toEqual({ links: [], hasEnvelope: true });
    expect(bakeHeadLinks(`<base href="${scheme}"><link rel="alternate" ${ENV} href="exact.json">`, null))
      .toEqual({ links: [`<link rel="alternate" ${ENV} href="exact.json">`], hasEnvelope: true });
  }
  expect(decodeHtmlAttr(`&${'a'.repeat(40)};`)).toBe(`&${'a'.repeat(40)};`);
  // A rebased path that starts with `//` keeps the origin, as the URL serializer writes such a path (`/.//`).
  for (const origin of [null, 'https://site.example']) {
    expect(bakeHeadLinks('<base href="/sub/"><link rel="manifest" href="..//docs/assets.json">', origin).links)
      .toEqual(['<link rel="manifest" href="/.//docs/assets.json">']);
  }
  // A template's contents are inert: no link, metadata or base there is the document's.
  expect(bakeHeadLinks('<template><base href="/x/"><link rel="alternate" href="exact.json"><meta name="theme-color" content="red"><template></template><link rel="manifest" href="t.json"></template><link rel="manifest" href="m.json">', null))
    .toEqual({ links: ['<link rel="manifest" href="m.json">'], hasEnvelope: false });
  expect(bakeHeadLinks('<template><link rel="manifest" href="t.json">', null)).toEqual({ links: [], hasEnvelope: false });
  // An SVG or MathML `base`, `link` or `template` is not HTML's; a `meta` breaks out of SVG and is (HTML §13.2.6.5).
  expect(bakeHeadLinks(`<body><svg><base href="https://example.org/other/"/><link rel="manifest" href="svg.json"/><template><meta name="theme-color" content="red"></template></svg><math><base href="https://m.example/"/></math><link rel="alternate" ${ENV} href="./exact.json"><link rel="manifest" href="./manifest.json">`, null))
    .toEqual({ links: ['<meta name="theme-color" content="red">', `<link rel="alternate" ${ENV} href="./exact.json">`, '<link rel="manifest" href="./manifest.json">'], hasEnvelope: true });
  // Every same-origin link typed as the envelope names it, wherever the server negotiates it (`/index.html`, a location).
  for (const href of ['/index.html', '/notes/today', './', 'https://app.example.com/index.html']) {
    expect(bakeHeadLinks(`<link rel="alternate" type="application/vnd.exact.envelope+json" href="${href}">`, 'https://app.example.com').hasEnvelope).toBe(true);
  }
  expect(bakeHeadLinks('<link rel="alternate" type="application/vnd.exact.envelope+json" href="https://other.example/index.html">', 'https://app.example.com').hasEnvelope).toBe(false);
});

test('production --plan build rebases base-relative links, preserves decoded entities, refuses FIFO inputs, and handles backslash bake directories', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-stage-bake-'));
  try {
    const app = resolve(dir, 'app'), seed = resolve(dir, 'seed');
    mkdirSync(app, { recursive: true });
    const dimStyle = '<link rel="alternate stylesheet" href="/dim.css" id="dim-style">';
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Stage', app: { id: 'com.example.stage', name: 'Stage' },
      host: { web: { head: [{ link: { rel: 'alternate stylesheet', href: '/dim.css', id: 'dim-style' } }] } } }));
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "ok"\n');
    const seeded = spawnSync(process.execPath, [resolve(ROOT, 'host/web-js/build.mjs'), app, '--out', seed, '--render', 'none'], {
      cwd: ROOT, env: process.env, encoding: 'utf8',
    });
    expect(seeded.status, seeded.stdout + seeded.stderr).toBe(0);
    const planBytes = readFileSync(resolve(seed, 'app.plan'));

    const runProd = (planArg, outDir, cwd = ROOT) => spawnSync(
      process.execPath,
      [resolve(ROOT, 'host/web-js/build.mjs'), app, '--plan', planArg, '--out', outDir, '--production', '--render', 'none'],
      { cwd, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8' },
    );

    // Base-relative links and named HTML entities in their URLs survive publication under <base href="/">. The
    // bake's page holds the authored head entry too, and the published page has it once, from app.json.
    const bake = resolve(dir, 'bake');
    mkdirSync(bake, { recursive: true });
    writeFileSync(resolve(bake, 'app.plan'), planBytes);
    writeFileSync(resolve(bake, 'index.html'), `<!doctype html>
<base href="https://feeds.example.org/">
${dimStyle}
<link rel="alternate" type="application/vnd.exact.envelope+json" href="exact.json">
<link rel="manifest" href="https://feeds.example.org/feed.json?title=Caf&eacute;&amp;v=1&copy=2">
`);
    const rebasedOut = resolve(dir, 'dist-rebased');
    const rebased = runProd(resolve(bake, 'app.plan'), rebasedOut);
    expect(rebased.status, rebased.stdout + rebased.stderr).toBe(0);
    const rebasedHtml = readFileSync(resolve(rebasedOut, 'index.html'), 'utf8');
    expect(rebasedHtml).toContain('<base href="/">');
    expect(rebasedHtml).toContain('<link rel="alternate" type="application/vnd.exact.envelope+json" href="https://feeds.example.org/exact.json">');
    expect(rebasedHtml).not.toContain('href="exact.json"');
    expect(rebasedHtml).toContain('href="https://feeds.example.org/feed.json?title=Caf%C3%A9&amp;v=1&amp;copy=2"');
    expect(rebasedHtml).not.toContain('Caf&amp;eacute;');
    expect(rebasedHtml.split('id="dim-style"').length - 1).toBe(1);

    // Without <base>, named entities like &eacute; decode once instead of double-escaping to &amp;eacute;.
    writeFileSync(resolve(bake, 'index.html'), '<!doctype html>\n<link rel="manifest" href="https://feeds.example.org/feed.json?title=Caf&eacute;&amp;v=1">\n');
    const entityOut = resolve(dir, 'dist-entity');
    const entityOk = runProd(resolve(bake, 'app.plan'), entityOut);
    expect(entityOk.status, entityOk.stdout + entityOk.stderr).toBe(0);
    const entityHtml = readFileSync(resolve(entityOut, 'index.html'), 'utf8');
    expect(entityHtml).toContain('href="https://feeds.example.org/feed.json?title=Café&amp;v=1"');
    expect(entityHtml).not.toContain('Caf&amp;eacute;');

    // An entry tree holds only the regular files a bake writes. An empty directory at plans/watch.plan, which the copy
    // into staging would drop, and a name no build writes each fail the build before anything is published.
    for (const [name, make] of [['plans/watch.plan', (p) => mkdirSync(p, { recursive: true })], ['plans/notes.md', (p) => writeFileSync(p, 'x')]]) {
      mkdirSync(resolve(bake, 'plans'), { recursive: true });
      make(resolve(bake, name));
      const out = resolve(dir, 'dist-entries'), refused = runProd(resolve(bake, 'app.plan'), out);
      expect(refused.status, refused.stdout + refused.stderr).toBe(1);
      expect(refused.stderr).toContain(name);
      expect(existsSync(resolve(out, 'index.html'))).toBe(false);
      rmSync(resolve(bake, 'plans'), { recursive: true, force: true });
    }

    if (process.platform !== 'win32') {
      // A FIFO passed to --plan is refused immediately without blocking, with or without a writer.
      const fifoBake = resolve(dir, 'fifo-bake');
      mkdirSync(fifoBake, { recursive: true });
      writeFileSync(resolve(fifoBake, 'index.html'), '<!doctype html>\n');
      const fifo = resolve(fifoBake, 'app.plan');
      expect(spawnSync('mkfifo', [fifo]).status).toBe(0);

      const noWriterOut = resolve(dir, 'dist-fifo-idle');
      const noWriter = runProd(fifo, noWriterOut);
      expect(noWriter.status).toBe(1);
      expect(noWriter.stderr).toContain('expected a regular file');
      expect(existsSync(resolve(noWriterOut, 'index.html'))).toBe(false);

      const writerOut = resolve(dir, 'dist-fifo-fed');
      const writer = spawn(process.execPath, ['-e', `
        import { openSync, writeSync, closeSync } from 'node:fs';
        const fd = openSync(${JSON.stringify(fifo)}, 'w');
        try { writeSync(fd, Buffer.from(${JSON.stringify(planBytes.toString('base64'))}, 'base64')); } catch {}
        finally { try { closeSync(fd); } catch {} }
      `], { stdio: 'ignore' });
      try {
        const withWriter = runProd(fifo, writerOut);
        expect(withWriter.status).toBe(1);
        expect(withWriter.stderr).toContain('expected a regular file');
        expect(existsSync(resolve(writerOut, 'index.html'))).toBe(false);
      } finally {
        writer.kill('SIGKILL');
      }

      // Direct stageBakePlans call also refuses a FIFO via nonblocking open + fstat.
      const stageGen = resolve(dir, 'stage-gen');
      mkdirSync(stageGen, { recursive: true });
      expect(() => stageBakePlans(fifo, stageGen, { production: true })).toThrow(/expected a regular file/);

      // A POSIX bake directory containing a literal backslash stages and builds end-to-end.
      const bsBake = resolve(dir, 'bake\\one'), bsDist = resolve(dir, 'dist-bs');
      mkdirSync(resolve(bsBake, 'plans'), { recursive: true });
      writeFileSync(resolve(bsBake, 'app.plan'), planBytes);
      writeFileSync(resolve(bsBake, 'plans/watch.plan'), planBytes);
      writeFileSync(resolve(bsBake, 'index.html'), '<!doctype html>\n<link rel="alternate" type="application/vnd.exact.envelope+json" href="./exact.json">\n');
      const watchCard = {
        name: 'plans/watch.plan',
        url: './plans/watch.plan',
        sha256: createHash('sha256').update(planBytes).digest('hex'),
        bytes: planBytes.length,
      };
      const sealed = sealEnvelope(webEnvelope({ id: 'com.example.stage', displayName: 'Stage' }, planBytes, [watchCard]));
      writeFileSync(resolve(bsBake, 'exact.json'), sealed.bytes);
      writeFileSync(resolve(bsBake, 'assets.json'), sealed.index);
      const bsOk = runProd('bake\\one/app.plan', bsDist, dir);
      expect(bsOk.status, bsOk.stdout + bsOk.stderr).toBe(0);
      expect(existsSync(resolve(bsDist, 'index.html'))).toBe(true);
      expect(readFileSync(resolve(bsDist, 'app.plan')).equals(planBytes)).toBe(true);
      expect(readFileSync(resolve(bsDist, 'plans/watch.plan')).equals(planBytes)).toBe(true);
      expect(existsSync(resolve(bsDist, 'exact.json'))).toBe(true);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);

test('givenModule stages external Rust modules into gen once and production --plan reads from the shipped copy', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-given-mod-'));
  try {
    const bake = resolve(dir, 'bake'), gen = resolve(dir, '.gen'), stage = resolve(gen, 'entry-plans');
    const wasm = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]);
    mkdirSync(resolve(bake, 'rust/wasm'), { recursive: true });
    mkdirSync(resolve(stage, 'rust/wasm'), { recursive: true });
    writeFileSync(resolve(bake, 'rust/wasm/app.module.wasm'), wasm);
    writeFileSync(resolve(stage, 'rust/wasm/app.module.wasm'), wasm);

    // An external module (dev --plan or --data) is copied once into `gen`, so mutating the source afterwards never changes it.
    const copied = givenModule(null, bake, false, gen);
    expect(copied).toBe(resolve(gen, 'given.module.wasm'));
    writeFileSync(resolve(bake, 'rust/wasm/app.module.wasm'), new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, 0, 0]));
    expect(readFileSync(copied).equals(Buffer.from(wasm))).toBe(true);

    // A module already staged inside `gen` is returned directly without re-copying.
    expect(givenModule(null, stage, true, gen)).toBe(resolve(stage, 'rust/wasm/app.module.wasm'));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
