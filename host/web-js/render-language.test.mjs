import { test, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { webCompiler } from './module.mjs';
import { releaseStatePrefix } from './glue.mjs';
import { pageServer } from './render.mjs';
import { createHash } from 'node:crypto';
import { chromium, suiteBrowser, webkitHome } from '../../scripts/agent-launch.mjs';
import * as playwright from 'playwright-core';
import { engineTests } from '../../scripts/coverage.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

// A render has no launch locale: it reads the base table, whose name and direction are the page's `lang` and `dir`
// (LLP 1060 D4), as the native render host writes them (host/render/src/page.rs). The manifest's `lang` is the page's
// only for a plan with no table (LLP 1115.000 D4.6).
const SOURCE = 'routes nav\n  home "/" render=build\n\ncomponent App\n  view\n    column\n      text t("hello") testId="hello"\n';
const AR = { 'strings/ar.json': '{"hello":"مرحبا"}' }, EN = { 'strings/en.json': '{"hello":"Hello"}' };
const CASES = [
  ['an English base alone', {}, EN, 'en', 'ltr', 'Hello'],
  ['an Arabic base alone', { strings: { base: 'ar' } }, AR, 'ar', 'rtl', 'مرحبا'],
  ['an Arabic base with English', { strings: { base: 'ar' } }, { ...AR, ...EN }, 'ar', 'rtl', 'مرحبا'],
  ['an English base under an Arabic manifest', { lang: 'ar' }, { ...AR, ...EN }, 'en', 'ltr', 'Hello'],
  ['no table under an Arabic manifest', { lang: 'ar' }, {}, 'ar', 'ltr', 'plain'],
];
const opening = html => /<html[^>]*>/.exec(html)?.[0];
const said = html => /data-testid="hello"[^>]*>([^<]*)</.exec(html)?.[1];

async function renderedPages(source, files, manifest, check, flags = []) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), app = mkdtempSync(resolve(root, 'target/render-language-test-'));
  try {
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ name: 'Render Language Test', app: { id: 'test.language', name: 'Render Language Test' }, host: { web: {} }, ...manifest }));
    writeFileSync(resolve(app, 'app.contract'), source);
    for (const [path, body] of Object.entries(files)) {
      mkdirSync(dirname(resolve(app, path)), { recursive: true });
      writeFileSync(resolve(app, path), body);
    }
    const dist = resolve(app, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'render-language-test', '--out', dist, '--render', 'js', ...flags], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    await check(dist);
  } finally { rmSync(app, { recursive: true, force: true }); }
}

for (const [name, manifest, files, lang, dir, text] of CASES) test(`a JavaScript render of ${name} is lang="${lang}" dir="${dir}" and waits for interaction`, async () => {
  await renderedPages(Object.keys(files).length ? SOURCE : SOURCE.replace('t("hello")', '"plain"'), files, manifest, async dist => {
    const built = readFileSync(resolve(dist, 'index.html'), 'utf8');
    expect([opening(built), said(built)]).toEqual([`<html lang="${lang}" dir="${dir}">`, text]);
    // The page's own sheet holds the rule its direction meets (LLP 1048.007 D4).
    expect(/<style data-exact-page>([\s\S]*?)<\/style>/.exec(built)?.[1]).toContain(`--exact-separator-dir:${dir === 'rtl' ? -1 : 1}`);
    // The page renderer composes its heads alike: a navigation's head, flushed before the render, and a whole page.
    const page = pageServer(dist, undefined, () => {});
    const streamed = await page('/', h => ({ 'sec-fetch-dest': 'document' })[h]);
    expect(streamed.body).toBeInstanceOf(ReadableStream);
    const flushed = await new Response(streamed.body).text();
    expect([opening(flushed), said(flushed)]).toEqual([`<html lang="${lang}" dir="${dir}">`, text]);
    const whole = await page('/?whole', () => undefined);
    expect([opening(whole.body), said(whole.body)]).toEqual([`<html lang="${lang}" dir="${dir}">`, text]);
    // Reading strings alone leaves nothing for the runtime before interaction (LLP 1048.007 D1).
    for (const html of [built, flushed, whole.body]) {
      expect(html).toContain('data-activate="interaction"');
      expect(html).not.toMatch(/<link\b[^>]*rel="modulepreload"[^>]*href="\.?\/app\.js"/);
    }
  });
}, 60000);

// A no-table `--plan` follows the plan's `manifest_lang()` on `<html>`, matching `exactPage().lang`
// even when the app manifest or shell HTML declares a different language (#2794).
test('a JavaScript render of a no-table --plan follows the plan manifest_lang over a differing shell', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(root, 'target'), 'debug', process.platform === 'win32' ? 'contract.exe' : 'contract');
  const work = mkdtempSync(resolve(root, 'target/render-plan-lang-test-'));
  try {
    const source = `shape Page
  lang: string
  dir: string

routes nav
  home "/" render=build

component App
  resource page = exactPage() as shape Page
  view
    main
      text \`\${page.lang}|\${page.dir}\` testId="hello"
`;
    for (const [label, planManifestLang, hostLang, shellLang, wantLang] of [
      ['default-en plan against pt-BR shell', undefined, 'pt-BR', 'pt-BR', 'en'],
      ['pt-BR plan against en shell', 'pt-BR', 'en', 'en', 'pt-BR'],
    ]) {
      const srcDir = resolve(work, label.replace(/\W+/g, '-') + '-src');
      const hostDir = resolve(work, label.replace(/\W+/g, '-') + '-host');
      mkdirSync(srcDir, { recursive: true });
      mkdirSync(hostDir, { recursive: true });
      writeFileSync(resolve(srcDir, 'app.json'), JSON.stringify({
        name: 'Plan Lang', app: { id: 'test.plan-lang', name: 'Plan Lang' }, host: { web: {} },
        ...(planManifestLang ? { lang: planManifestLang } : {}),
      }));
      writeFileSync(resolve(srcDir, 'app.contract'), source);
      const planOut = resolve(srcDir, 'app.plan');
      const compiled = Bun.spawnSync([compiler, 'build', resolve(srcDir, 'app.contract'), '-o', planOut], { cwd: root });
      expect(compiled.exitCode, compiled.stderr.toString()).toBe(0);

      writeFileSync(resolve(hostDir, 'app.json'), JSON.stringify({
        name: 'Plan Lang', lang: hostLang, app: { id: 'test.plan-lang', name: 'Plan Lang' }, host: { web: {} },
      }));
      const dist = resolve(hostDir, 'dist');
      const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'plan-lang', '--plan', planOut, '--out', dist, '--render', 'js'], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: hostDir }, stdout: 'pipe', stderr: 'pipe',
      });
      const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
      expect({ label, status, error: status ? stdout + stderr : '' }).toEqual({ label, status: 0, error: '' });

      const built = readFileSync(resolve(dist, 'index.html'), 'utf8');
      expect([opening(built), said(built)], label).toEqual([`<html lang="${wantLang}" dir="ltr">`, `${wantLang}|ltr`]);

      // Even if shell.html carries a different `<html lang>` attribute, streamed and buffered SSR follow the plan.
      const shellPath = resolve(dist, 'shell.html');
      const differingShell = readFileSync(shellPath, 'utf8').replace(/<html[^>]*>/, `<html lang="${shellLang}">`);
      writeFileSync(shellPath, differingShell);
      const page = pageServer(dist, undefined, () => {});
      const streamed = await page('/', h => ({ 'sec-fetch-dest': 'document' })[h]);
      expect(streamed.body).toBeInstanceOf(ReadableStream);
      const flushed = await new Response(streamed.body).text();
      expect([opening(flushed), said(flushed)], `${label} streamed`).toEqual([`<html lang="${wantLang}" dir="ltr">`, `${wantLang}|ltr`]);
      const whole = await page('/?whole', () => undefined);
      expect([opening(whole.body), said(whole.body)], `${label} buffered`).toEqual([`<html lang="${wantLang}" dir="ltr">`, `${wantLang}|ltr`]);
    }
  } finally { rmSync(work, { recursive: true, force: true }); }
}, 60000);

test('a request page with strings is kept unless its source draws a random number', async () => {
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('shared answer', {
    headers: { 'cache-control': 'public, max-age=60' },
  }) });
  try {
    const origin = `http://127.0.0.1:${api.port}`;
    await renderedPages(`shape Note
  text: string

routes nav
  fresh "/" render=request
  random "/random" render=request

component App
  resource note = note(top(nav).name) as shape Note
  view
    main
      text t("hello") testId="hello"
      text note.text
`, { ...EN, 'app.ts': `import type { Answer, Result } from './app.contract.d.ts';
export const appId = 'test.language';
export const grants = 'net.fetch ${origin}';
export const answer: Answer = async (_source, [name]): Promise<Result<'note'>> => {
  if (name === 'random') crypto.getRandomValues(new Uint8Array(1));
  const response = await fetch('${origin}/note');
  return { text: await response.text() };
};
` }, {}, async dist => {
      const log = [], page = pageServer(dist, undefined, line => log.push(line));
      for (const location of ['/', '/', '/random', '/random']) {
        const response = await page(location, () => undefined);
        expect(response.status).toBe(200);
        expect(response.headers['cache-control']).toBe('no-store');
        expect(said(response.body)).toBe('Hello');
        expect(response.body).toContain('shared answer');
      }
      const renders = location => log.filter(line => line.startsWith(`render ${location} 200 `)).length;
      expect([renders('/'), renders('/random')]).toEqual([1, 2]);
    });
  } finally { api.stop(true); }
}, 60000);

const engineTest = await engineTests();
for (const engine of ['chromium', 'firefox', 'webkit']) engineTest[engine]('split strings paint the chosen language before interaction and survive an offline launch', async () => {
  const source = `routes nav
  home "/" render=build

component App
  state first = t("hello")
  action choose(tag: string)
    setLocale(tag)
  view
    column
      input autofocus=true value="" testId="field"
      text first testId="first"
      text t("hello") testId="hello"
      button press=choose("de") testId="de"
        text "Deutsch"
      button press=choose("en") testId="en"
        text "English"
      button press=choose("fr") testId="fr"
        text "Français"
${Array.from({length: 256}, (_, i) => `      text t("key${i}")`).join('\n')}
`;
  const strings = lang => Object.fromEntries([['hello', lang], ...Array.from({length: 256}, (_, i) =>
    [`key${i}`, createHash('sha256').update(lang + i).digest('hex')])]);
  const files = Object.fromEntries(['en', 'de', 'fr'].map(lang => [`strings/${lang}.json`, JSON.stringify(strings(lang))]));
  await renderedPages(source, files, {}, async dist => {
    const assets = JSON.parse(readFileSync(resolve(dist, 'routes.json'))).files;
    const german = assets['strings-de.json'], french = assets['strings-fr.json'];
    expect([german, french]).not.toContain(undefined);
    const { promise: requested, resolve: arrived } = Promise.withResolvers();
    const { promise: held, resolve: release } = Promise.withResolvers();
    const requests = [];
    let refuseFrench = true;
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname.slice(1) || 'index.html';
      requests.push(path);
      if (path === german) { arrived(); await held; }
      if (path === french && refuseFrench) return Response.json({hello: 'wrong'}, { status: 503, headers: {'Cache-Control': 'public, max-age=31536000, immutable'} });
      return new Response(Bun.file(resolve(dist, path)), { headers: { 'Cache-Control': 'public, max-age=31536000, immutable' } });
    } });
    // WebKit discards an ephemeral site's Cache Storage when its last page leaves. Exercise an ordinary profile.
    let context;
    try {
      // WebKit's home is in the test's directory, which `renderedPages` removes.
      context = await playwright[engine].launchPersistentContext('', {headless: true, locale: 'en-US',
        ...(engine === 'chromium' ? {executablePath: chromium().executable} : {}),
        ...(engine === 'webkit' ? webkitHome(mkdtempSync(resolve(dist, '../webkit-'))) : {})});
      const page = await context.newPage(), url = `http://127.0.0.1:${server.port}`;
      page.setDefaultTimeout(6000);
      const shows = lang => page.waitForFunction(lang => document.querySelector('[data-testid=hello]')?.textContent === lang, lang);
      await page.goto(url + '/shell.html');
      await shows('en');
      expect(requests).not.toContain(german);
      await page.getByTestId('de').click();
      await requested;
      expect(await page.getByTestId('hello').textContent()).toBe('en');
      await page.getByTestId('en').click();
      const localeKey = releaseStatePrefix('test.language') + '#locale';
      const cold = await context.newPage();
      const entry = Promise.withResolvers();
      await cold.route('**/app-*.js', async route => { await entry.promise; await route.continue(); });
      await cold.addInitScript(key => localStorage.setItem(key, '"de-DE"'), localeKey);
      await cold.goto(url, {waitUntil: 'domcontentloaded'});
      expect(await cold.evaluate(() => getComputedStyle(document.documentElement).opacity)).toBe('0');
      entry.resolve();
      const arrivedAtPage = page.waitForResponse(response => response.url().endsWith('/' + german));
      release();
      await (await arrivedAtPage).finished();
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      expect(await page.getByTestId('hello').textContent()).toBe('en');
      await page.getByTestId('de').click();
      await shows('de');
      await cold.waitForFunction(() => document.querySelector('[data-testid=first]')?.textContent === 'de' && globalThis.exact?.ready === true);
      expect(await cold.evaluate(() => getComputedStyle(document.documentElement).opacity)).toBe('1');
      expect(await cold.evaluate(() => document.activeElement?.dataset.testid)).toBe('field');
      await cold.keyboard.type('x');
      expect(await cold.getByTestId('field').inputValue()).toBe('x');
      await cold.close();
      const missing = await context.newPage();
      await missing.addInitScript(key => localStorage.setItem(key, '"fr"'), localeKey);
      await missing.goto(url + '/shell.html');
      await missing.waitForFunction(() => globalThis.exact?.journal?.some(line => line.includes('language fr failed:')));
      expect(await missing.getByTestId('first').textContent()).toBe('en');

      await page.getByTestId('de').click();
      await context.setOffline(true);
      await page.getByTestId('fr').click();
      await page.waitForFunction(() => exact.journal.some(line => line.includes('setLocale("fr") refused')));
      expect(await page.getByTestId('hello').textContent()).toBe('de');
      await page.goto('about:blank');
      await page.goto(url + '/shell.html');
      await shows('de');
      expect(await page.getByTestId('first').textContent()).toBe('de');
      await context.setOffline(false);
      expect(await missing.evaluate(async file => !!await (await caches.open('exact.tables')).match(file), french)).toBe(false);
      await missing.evaluate(async file => {
        await (await caches.open('exact.tables')).put(file, Response.json({hello: 'wrong'}, {status: 503}));
        await fetch(file); // A cacheable HTTP error left by an older build.
      }, french);
      refuseFrench = false;
      await missing.reload();
      await missing.waitForFunction(() => document.querySelector('[data-testid=first]')?.textContent === 'fr');
      await missing.close();
    } finally { release(); try { await context?.close(); } finally { server.stop(true); } }
  }, ['--production']);
}, 60000);

for (const delayed of ['cache', 'stylesheet']) engineTest.chromium(`the chosen language is usable with a stalled ${delayed}`, async () => {
  const padding = createHash('shake256', { outputLength: 12000 }).update('padding').digest('hex');
  const source = SOURCE.replace('  view', '  action choose(tag: string)\n    setLocale(tag)\n  view') +
    '      button press=choose("en") testId="en"\n        text "English"\n      text t("padding")\n';
  await renderedPages(source, Object.fromEntries(['en', 'de'].map(lang =>
    [`strings/${lang}.json`, JSON.stringify({hello: lang, padding})])), {}, async dist => {
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
      return new Response(Bun.file(resolve(dist, new URL(request.url).pathname.slice(1) || 'index.html')));
    }});
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage({locale: 'en-US'});
      const localeKey = releaseStatePrefix('test.language') + '#locale';
      await page.addInitScript(([delayed, key]) => {
        localStorage.setItem(key, '"de"');
        if (delayed === 'cache') CacheStorage.prototype.open = () => new Promise(() => {});
      }, [delayed, localeKey]);
      if (delayed === 'stylesheet') await page.route('**/style-*.css', () => {});
      await page.goto(`http://127.0.0.1:${server.port}`, {waitUntil: 'domcontentloaded'});
      await page.waitForFunction(() => !document.documentElement.inert && globalThis.exact?.ready === true,
        null, {timeout: 6000});
      expect(await page.getByTestId('hello').textContent()).toBe('de');
      if (delayed === 'stylesheet') expect(await page.evaluate(() => exact.journal.join('\n'))).toMatch(/timed out.*de/);
      if (delayed === 'cache') {
        await page.goto('about:blank');
        await page.route('**/strings-de-*.json', route => route.abort());
        await page.goto(`http://127.0.0.1:${server.port}`, {waitUntil: 'domcontentloaded'});
        await page.waitForFunction(() => globalThis.exact?.ready === true);
        expect(await page.getByTestId('hello').textContent()).toBe('de');
      }
      await page.getByTestId('en').click();
      expect(await page.getByTestId('hello').textContent()).toBe('en');
    } finally { await browser.close(); server.stop(true); }
  }, ['--production']);
}, 60000);

test('small multilingual releases keep the tables at the original inline call site', async () => {
  await renderedPages(SOURCE, {...AR, ...EN}, {}, async dist => {
    const { files } = JSON.parse(readFileSync(resolve(dist, 'routes.json')));
    expect(Object.keys(files).filter(name => name.startsWith('strings-'))).toEqual([]);
    const shell = readFileSync(resolve(dist, 'index.html'), 'utf8');
    expect(shell).not.toContain('languageLaunch');
    const compiled = readFileSync(resolve(dist, '.gen/app.js'), 'utf8');
    expect(compiled).not.toContain('export const languageTables');
  }, ['--production']);
}, 60000);

for (const scenario of ['held answers', 'failed answers', 'malformed answers', 'missing rendered language', 'stalled rendered tables', 'changed system language'])
  engineTest.chromium(`rendered adoption with ${scenario}`, async () => {
    const padding = createHash('shake256', {outputLength: 6000}).update('padding').digest('hex');
    const files = Object.fromEntries(['en', 'de', 'ar'].map(lang =>
      [`strings/${lang}.json`, JSON.stringify({hello: lang, padding})]));
    files['app.ts'] = "export const grants = ''; export const answer = () => 'server answer';";
    const source = SOURCE.replace('  view', '  resource said = reply(1) as shape string\n  view') +
      '      for i in range(4) key=i\n        text t("hello") testId="row"\n' +
      '      text said testId="said"\n      text t("padding")\n      button press=selectLanguage("de") testId="de"\n        text "Deutsch"\n  action selectLanguage(tag: string)\n    setLocale(tag)\n';
    await renderedPages(source, files, {}, async dist => {
      const held = Promise.withResolvers(), asked = Promise.withResolvers();
      let html = readFileSync(resolve(dist, 'index.html'), 'utf8');
      let repaired = false;
      const checkpoint = /(<script type="application\/vnd.exact.checkpoint"[^>]*?)>([\s\S]*?)<\/script>/.exec(html);
      if (scenario.endsWith('answers')) html = html.replace(checkpoint[0], checkpoint[1] + ' data-src="/answer.json"></script>');
      const arabicPage = scenario === 'missing rendered language' || scenario === 'stalled rendered tables';
      if (arabicPage)
        html = html.replace('<html lang="en" dir="ltr">', '<html lang="ar" dir="rtl">').replace(/(data-testid="(?:hello|row)"[^>]*>)en</g, '$1ar<');
      const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(req) {
        const path = new URL(req.url).pathname;
        if (path === '/') return new Response(html, {headers: {'content-type': 'text/html'}});
        if (path === '/answer.json') {
          asked.resolve();
          if (!repaired && scenario === 'failed answers') return new Response(null, {status: 404, headers: {'Cache-Control': 'public, max-age=3600'}});
          if (!repaired && scenario === 'malformed answers') return Response.json({location: '/', answers: [null]});
          await held.promise;
          return new Response(checkpoint[2]);
        }
        if (scenario === 'changed system language' && path.endsWith('.css')) { asked.resolve(); await held.promise; }
        if (scenario === 'stalled rendered tables' && !repaired && path.startsWith('/strings-')) await held.promise;
        if (scenario === 'missing rendered language' && path.startsWith('/strings-ar-')) return new Response(null, {status: 404});
        return new Response(Bun.file(resolve(dist, path.slice(1))));
      }});
      const browser = await suiteBrowser();
      try {
        const page = await browser.newPage({locale: scenario === 'missing rendered language' ? 'ar' : 'de'});
        page.setDefaultTimeout(8000);
        if (scenario === 'changed system language') await page.addInitScript(() => {
          // Force a slice after the first row and hold it past the first client paint.
          const now = performance.now.bind(performance);
          let elapsed = 0;
          performance.now = () => now() + (elapsed += 20);
          scheduler.postTask = () => new Promise(() => {});
        });
        if (scenario.endsWith('answers')) await page.route('**/ts-data-*.js', () => {});
        await page.goto(server.url.href, {waitUntil: 'domcontentloaded'});
        if (scenario === 'missing rendered language') await page.getByTestId('de').dispatchEvent('input');
        if (scenario === 'changed system language') {
          await asked.promise;
          await page.waitForFunction(async () => (await (await caches.open('exact.tables')).keys()).length > 0);
          await page.evaluate(() => Object.defineProperty(navigator, 'language', {value: 'ar'}));
          held.resolve();
          await page.waitForFunction(() => globalThis.exact?.ready === true);
          expect(await page.evaluate(() => [document.documentElement.lang, document.documentElement.dir,
            document.querySelector('[data-testid=hello]').textContent])).toEqual(['ar', 'rtl', 'ar']);
          expect(await page.getByTestId('row').allTextContents()).toEqual(Array(4).fill('ar'));
        } else {
          await page.waitForFunction(() => globalThis.exact?.journal?.some(line => line.includes('language')) && !document.documentElement.inert);
          const lang = arabicPage ? 'ar' : 'en';
          const result = await page.evaluate(() => [document.documentElement.lang, document.documentElement.dir,
            document.querySelector('[data-testid=hello]').textContent, document.querySelector('[data-testid=said]').textContent,
            exact.ready === true, exact.journal.filter(line => line.includes('language'))]);
          expect(result.slice(0, 5)).toEqual([lang, lang === 'ar' ? 'rtl' : 'ltr', lang, 'server answer', false]);
          expect(result[5]).toHaveLength(1);
          expect(result[5][0]).toMatch(new RegExp(`language ${scenario === 'missing rendered language' ? 'ar' : 'de'}.*(failed|timed out).*${lang}`));
          if (scenario.endsWith('answers') || scenario === 'stalled rendered tables') {
            repaired = true;
            if (scenario !== 'stalled rendered tables') held.resolve();
            if (scenario !== 'held answers') await page.evaluate(() => dispatchEvent(new Event('online')));
            await page.waitForFunction(() => globalThis.exact?.ready === true);
            expect(await page.getByTestId('said').textContent()).toBe('server answer');
            expect(await page.getByTestId('hello').textContent()).toBe('de');
            expect(await page.evaluate(() => exact.journal.filter(line => line.includes('language')))).toHaveLength(1);
          }
        }
      } finally { held.resolve(); await browser.close(); server.stop(true); }
    }, ['--production']);
  }, 60000);

for (const scenario of ['two stalled tables', 'three stalled tables', 'a table requested at 4999 ms'])
  engineTest.chromium(`the client shell reveals at the launch deadline with ${scenario}`, async () => {
    const padding = createHash('shake256', {outputLength: 6000}).update('padding').digest('hex');
    const files = Object.fromEntries(['en', 'de', 'ar', 'fr'].map(tag =>
      [`strings/${tag}.json`, JSON.stringify({hello: tag, padding})]));
    const source = SOURCE.replace('  view', '  state count = 0\n  action increment\n    count = count + 1\n  view') +
      '      text t("padding")\n      button press=increment testId="counter"\n        text \`${count}\`\n';
    await renderedPages(source, files, {}, async dist => {
      const entry = Promise.withResolvers(), release = Promise.withResolvers();
      const seen = new Map(['de', 'ar', 'fr'].map(tag => [tag, Promise.withResolvers()]));
      const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
        const file = new URL(request.url).pathname.slice(1);
        if (/^app-.*\.js$/.test(file)) await entry.promise;
        const tag = /^strings-([a-z]+)-/.exec(file)?.[1];
        if (tag) { seen.get(tag).resolve(); await release.promise; }
        return new Response(Bun.file(resolve(dist, file)));
      }});
      const browser = await suiteBrowser();
      try {
        const page = await browser.newPage({locale: 'de'});
        const systemLanguage = tag => page.evaluate(tag => {
          Object.defineProperty(navigator, 'language', {configurable: true, value: tag});
          dispatchEvent(new Event('languagechange'));
        }, tag);
        await page.clock.install({time: 0});
        await page.clock.pauseAt(1000);
        await page.goto(server.url.href + 'shell.html', {waitUntil: 'commit'});
        await seen.get('de').promise;
        if (scenario === 'three stalled tables') await systemLanguage('ar');
        if (scenario === 'a table requested at 4999 ms') {
          await page.clock.fastForward(4999);
          await systemLanguage('fr');
        }
        entry.resolve();
        await page.waitForLoadState('domcontentloaded');
        if (scenario === 'three stalled tables') await seen.get('ar').promise;
        if (scenario === 'a table requested at 4999 ms') await seen.get('fr').promise;
        else {
          await systemLanguage('fr');
          await page.clock.fastForward(4999);
        }
        const content = () => page.evaluate(() => [
          document.querySelector('[data-testid=hello]')?.textContent ?? null, globalThis.exact?.ready === true,
        ]);
        expect(await content()).toEqual([null, false]);
        await page.clock.runFor(1);
        expect(await content()).toEqual(['en', true]);
        await seen.get('fr').promise;
        await page.getByTestId('counter').dispatchEvent('click');
        expect(await page.getByTestId('counter').textContent()).toBe('1');
        await page.clock.resume();
        release.resolve();
        await page.waitForFunction(() => document.querySelector('[data-testid=hello]')?.textContent === 'fr');
        expect(await page.getByTestId('counter').textContent()).toBe('1');
      } finally { entry.resolve(); release.resolve(); await browser.close(); server.stop(true); }
    }, ['--production']);
  }, 60000);

engineTest.chromium('split-strings release apps keep separate #locale entries and ignore legacy keys on upgrade', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), fixture = mkdtempSync(resolve(root, 'target/render-language-scope-'));
  const apps = [['alpha', 'com.exact.alpha'], ['alpha-web', 'com.exact.alpha-web']];
  const strings = (lang, hello) => Object.fromEntries([['hello', hello], ...Array.from({ length: 256 }, (_, i) =>
    [`key${i}`, createHash('sha256').update(lang + i).digest('hex')])]);
  const source = `routes nav
  home "/" render=build

component App
  state language = "system" persist
  action choose(tag: string)
    language = tag
    setLocale(tag)
  view
    column
      text language testId="language"
      text t("hello") testId="hello"
      button "German" press=choose("de") testId="de"
${Array.from({ length: 256 }, (_, i) => `      text t("key${i}")`).join('\n')}
`;
  let holdEntry = null;
  const site = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch({ url }) {
      const path = new URL(url).pathname;
      if (path === '/') return new Response('<!doctype html>', { headers: { 'Content-Type': 'text/html' } });
      if (apps.some(([name]) => path === `/${name}/dist/`)) {
        const html = await Bun.file(resolve(fixture, '.' + path, 'index.html')).text();
        return new Response(html.replace('<base href="/">', `<base href="${path}">`), {
          headers: { 'Content-Type': 'text/html' },
        });
      }
      if (holdEntry && /^\/alpha\/dist\/app-.*\.js$/.test(path)) await holdEntry.promise;
      const file = Bun.file(resolve(fixture, '.' + path));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    },
  });
  try {
    for (const [name, id] of apps) {
      const dir = resolve(fixture, name), dist = resolve(dir, 'dist');
      mkdirSync(resolve(dir, 'strings'), { recursive: true });
      writeFileSync(resolve(dir, 'package.json'), JSON.stringify({ name: 'starter' }));
      writeFileSync(resolve(dir, 'app.contract'), source);
      writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify(strings('en', 'Hello')));
      writeFileSync(resolve(dir, 'strings/de.json'), JSON.stringify(strings('de', 'Hallo')));
      const build = Bun.spawn([process.execPath, 'host/web/build.mjs', dir, '--render', 'js', '--out', dist], {
        cwd: root, stdout: 'pipe', stderr: 'pipe',
      });
      const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
      expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
      expect(JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')).app.id).toBe(id);
      expect(Object.keys(JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).files)).toContain('strings-de.json');
    }
    const browser = await suiteBrowser();
    const context = await browser.newContext({ locale: 'en-US' });
    try {
      const page = await context.newPage();
      await page.goto(site.url.href);
      await page.evaluate(() => {
        localStorage.setItem('exact.state.language', '"de"');
        localStorage.setItem('exact.state.#locale', '"de"');
      });
      const visit = async name => {
        await page.goto(new URL(`${name}/dist/`, site.url).href);
        await page.waitForFunction(() => globalThis.exact?.ready === true);
        return [await page.getByTestId('language').textContent(), await page.getByTestId('hello').textContent(),
          await page.evaluate(() => globalThis.exact?.languageKey ?? null)];
      };
      expect(await visit('alpha')).toEqual(['system', 'Hello', releaseStatePrefix('com.exact.alpha') + '#locale']);
      await page.getByTestId('de').click();
      await page.waitForFunction(() => document.querySelector('[data-testid=hello]')?.textContent === 'Hallo');

      holdEntry = Promise.withResolvers();
      await page.goto(new URL('alpha/dist/', site.url).href, { waitUntil: 'domcontentloaded' });
      expect(await page.evaluate(() => getComputedStyle(document.documentElement).opacity)).toBe('0');
      holdEntry.resolve();
      holdEntry = null;
      await page.waitForFunction(() => globalThis.exact?.ready === true);
      expect([await page.getByTestId('language').textContent(), await page.getByTestId('hello').textContent(),
        await page.evaluate(() => getComputedStyle(document.documentElement).opacity)]).toEqual(['de', 'Hallo', '1']);

      expect(await visit('alpha-web')).toEqual(['system', 'Hello', releaseStatePrefix('com.exact.alpha-web') + '#locale']);
      expect(await page.evaluate(() => [localStorage.getItem('exact.state.language'), localStorage.getItem('exact.state.#locale')]))
        .toEqual(['"de"', '"de"']);
    } finally { holdEntry?.resolve(); await context.close(); }
  } finally { site.stop(true); rmSync(fixture, { recursive: true, force: true }); }
}, 180000);

// A launch `answer source` is decoded by the source types agent-names.js brings (faults.js `takeSourceAnswer`). A
// page with language files raced that import against its language deadline, so where the import came late the first
// render took the record undecoded, and the resource refused it as outside its shape.
engineTest.chromium('under the agent a page past its language deadline waits for the source types to take a launch answer', async () => {
  const padding = createHash('shake256', {outputLength: 6000}).update('padding').digest('hex');
  const files = {
    ...Object.fromEntries(['en', 'de'].map(tag => [`strings/${tag}.json`, JSON.stringify({hello: tag, padding})])),
    'app.ts': "export const appId = 'test.language';\nexport const grants = '';\nexport async function answer() { return { name: 'source', count: 0 }; }\n",
  };
  // A client route, so no build-time answer stands in for the fixture.
  const source = SOURCE.replace('render=build', 'render=client').replace('component App\n', 'shape Profile\n  name: string\n  count: number\n\ncomponent App\n  resource profile = profile() as shape Profile else empty()\n') +
    '      text t("padding")\n      text `${profile.name} ${profile.count}` testId="profile"\n';
  await renderedPages(source, files, {}, async dist => {
    const asked = Promise.withResolvers(), release = Promise.withResolvers();
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
      const file = new URL(request.url).pathname.slice(1) || 'index.html';
      if (file.startsWith('agent-names')) { asked.resolve(); await release.promise; }
      return new Response(Bun.file(resolve(dist, file)));
    }});
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      const spec = ['profile', '-', '-', 0, 1, JSON.stringify({source: true, answer: {name: 'Ada', count: 2}}), 0].join('\t');
      await page.addInitScript(spec => {
        globalThis.__exactLaunchFaults = spec;
        globalThis.exact = {get languageDeadline() { return 0; }, set languageDeadline(at) {}};
      }, spec);
      await page.goto(server.url.href + '?agent=1&failFetch=1', {waitUntil: 'commit'});
      await asked.promise;
      const early = await page.waitForFunction(() => globalThis.exact?.views, null, {timeout: 1000}).then(() => true, () => false);
      release.resolve();
      await page.waitForFunction(() => globalThis.exact?.views);
      await page.waitForFunction(() => document.querySelector('[data-testid=profile]')?.textContent === 'Ada 2', null, {timeout: 5000}).catch(() => {});
      expect({early, shown: await page.getByTestId('profile').textContent()}).toEqual({early: false, shown: 'Ada 2'});
    } finally { release.resolve(); await browser.close(); server.stop(true); }
  });
}, 60000);

test('languageHead clears exact.ready when its entry import rejects so a later interaction can retry', async () => {
  const root = resolve(import.meta.dir, '../..');
  const stage = mkdtempSync(resolve(root, 'target/language-head-test-'));
  const saved = Object.fromEntries(['document', 'localStorage', 'navigator', 'exact', 'performance'].map(k => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  try {
    for (const file of ['language-assets.js', 'fetch-table.js']) {
      writeFileSync(resolve(stage, file), readFileSync(resolve(import.meta.dir, file)));
    }
    writeFileSync(resolve(stage, 'sha256.js'), readFileSync(resolve(import.meta.dir, '../web/sha256.js')));
    writeFileSync(resolve(stage, 'strings.js'), 'export const LocaleSlot = "#locale";\n');
    writeFileSync(resolve(stage, 'rt.js'), 'export const Chosen = null, strings = () => {}, locale = () => "en", commit = () => {}, stood = () => {}, say = () => {}, inflight = { n: 0 }, journal = [], resolvedLocale = () => "en", W = 0, R = 0, Resources = [];\n');
    writeFileSync(resolve(stage, 'mount.js'), 'export const adoptAll = () => {}, checkpoint = () => null;\n');
    const { languageHead } = await import(resolve(stage, 'language-assets.js'));
    const style = {
      props: new Map(),
      getPropertyValue: k => style.props.get(k)?.[0] ?? '',
      getPropertyPriority: k => style.props.get(k)?.[1] ?? '',
      setProperty: (k, v, p = '') => style.props.set(k, [v, p]),
    };
    let onReady;
    globalThis.exact = {};
    globalThis.localStorage = { getItem: () => '"de"' };
    globalThis.navigator = { language: 'en-US' };
    globalThis.document = {
      baseURI: 'file://' + stage + '/',
      documentElement: { lang: 'en', dir: 'ltr', inert: false, style },
      head: { append() {} },
      createElement: () => ({}),
      addEventListener: (name, fn) => { if (name === 'DOMContentLoaded') onReady = fn; },
    };
    languageHead([['en', null], ['de', null]], 'exact.state.#locale', './missing-entry-never-exists.js');
    expect(typeof onReady).toBe('function');
    onReady();
    expect(globalThis.exact.ready).toBeDefined();
    await Promise.resolve(globalThis.exact.ready).catch(() => {});
    await new Promise(r => setTimeout(r, 0));
    expect(globalThis.exact.ready).toBeUndefined();
    expect(globalThis.document.documentElement.inert).toBe(false);
    expect(globalThis.exact.journal.some(line => line.includes('adoption failed:'))).toBe(true);
  } finally {
    for (const [k, d] of Object.entries(saved)) { if (d) Object.defineProperty(globalThis, k, d); else delete globalThis[k]; }
    rmSync(stage, { recursive: true, force: true });
  }
});
