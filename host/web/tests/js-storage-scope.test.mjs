// A development page's storage is its app's own (LLP 1116.004 D8): every app
// the dev server serves shares its origin. A development build writes the
// resolved app id's digest into the host files
// that name a store (scripts/agent-launch.mjs `developmentStore`): its files,
// databases and kept keys (storage-environment.js `storageKey`), its persisted
// state (persist.js) and its durable store (rt.js `Store`). A release uses
// the resolved app ID for persisted state, scheme, and locale.
import { afterAll, afterEach, test, expect } from 'bun:test';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { basename, relative, resolve } from 'node:path';
import { parseSync, Visitor } from 'rolldown/utils';
import { developmentStore, developmentStoreName, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { resolveApp, withManifest } from '../../../scripts/app.mjs';
import { drivable } from '../../../scripts/coverage.mjs';
import { within } from '../../../scripts/paths.mjs';
import { spawnOwned, stopAll } from '../../../scripts/test-children.mjs';
import { webBuild } from '../../../scripts/verify.mjs';
import { build as devBuild } from '../../web-js/dev.mjs';
import { frameLoops } from '../../web-js/dev-gallery.mjs';
import { developmentSecretPrefix, developmentStatePrefix, releaseAuthReturnKey, releaseSecretPrefix, releaseStatePrefix } from '../../web-js/glue.mjs';
import { runtimeSource, standIns } from './stand-ins.mjs';
import { fileURLToPath } from 'node:url';

const web = fileURLToPath(new URL('../', import.meta.url));
const checkout = resolve(import.meta.dir, '../../..');
const REAL = ['rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'strings.js', 'held.js', 'font-family.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'schedule.js', 'budget.js', 'shape.js', 'persist.js', 'store.js'];
const root = mkdtempSync(resolve(tmpdir(), 'exact-js-storage-'));
afterEach(() => stopAll());
afterAll(() => rmSync(root, { recursive: true, force: true }));
/** Resolve `rel` strictly inside `dir`, rejecting leading `/`, `..`, backslashes, and NUL bytes. */
function confinedFile(dir, rel, fallback = '') {
  let decoded;
  try { decoded = decodeURIComponent(rel); } catch { return null; }
  if (decoded.startsWith('/') || decoded.includes('\0') || decoded.includes('\\')) return null;
  const target = resolve(dir, decoded || fallback);
  return within(dir, target) && target !== dir ? Bun.file(target) : null;
}
/** The development runtime for the app with resolved `appId`, or the unbound source when it is null. */
function runtime(name, appId) {
  const dir = resolve(root, name), ship = code => appId ? developmentStore(code, appId) : code;
  mkdirSync(dir);
  for (const [file, source] of standIns(REAL)) writeFileSync(resolve(dir, file), source);
  for (const f of REAL) writeFileSync(resolve(dir, f), ship(runtimeSource(f)));
  writeFileSync(resolve(dir, 'storage-environment.js'), ship(readFileSync(resolve(web, 'storage-environment.js'), 'utf8')));
  return dir;
}
// One origin's `localStorage`, which every app the dev server serves shares.
const kept = new Map();
globalThis.localStorage = {
  get length() { return kept.size; }, key: i => [...kept.keys()][i] ?? null,
  getItem: k => kept.has(k) ? kept.get(k) : null, setItem: (k, v) => { kept.set(k, String(v)); }, removeItem: k => { kept.delete(k); },
};
const one = 'com.example.contacts-one', two = 'com.example.contacts-two', variant = 'com.example.contacts-one.dev';

test('a development build keys its files, databases and kept keys by its resolved app id; a release apart from it', async () => {
  const dev = await import(resolve(runtime('key-one', one), 'storage-environment.js'));
  const same = await import(resolve(runtime('key-one-copy', one), 'storage-environment.js'));
  const other = await import(resolve(runtime('key-two', two), 'storage-environment.js'));
  const devVariant = await import(resolve(runtime('key-variant', variant), 'storage-environment.js'));
  const release = await import(resolve(runtime('key-release', null), 'storage-environment.js'));
  const d = developmentStoreName(one);
  expect(dev.storageKey(one, 'http://127.0.0.1:8765/')).toBe(`${one}@${d}`);
  expect(dev.storageKey(one, 'http://127.0.0.1:1/?agent=1&storage=s1')).toBe(`${one}@${d}/agent/s1`);
  expect(dev.storageKey(one, 'http://127.0.0.1:1/?agent=1')).toBeNull();
  expect(same.storageKey(one, 'http://127.0.0.1:8765/')).toBe(dev.storageKey(one, 'http://127.0.0.1:8765/'));
  expect(other.storageKey(two, 'http://127.0.0.1:8765/')).not.toBe(dev.storageKey(one, 'http://127.0.0.1:8765/'));
  expect(devVariant.storageKey(variant, 'http://127.0.0.1:8765/')).not.toBe(dev.storageKey(one, 'http://127.0.0.1:8765/'));
  expect(release.storageKey(one, 'http://127.0.0.1:8765/')).toBe(one);
  expect(release.storageKey(one, 'http://127.0.0.1:1/?agent=1&storage=s1')).toBe(`${one}/agent/s1`);
  expect(() => developmentStoreName('')).toThrow();
  expect(() => developmentStoreName(null)).toThrow();
});

test('persisted state and the durable store are the app\'s own on a shared origin', async () => {
  kept.clear();
  const apps = [];
  for (const [name, id] of [['one', one], ['two', two], ['variant', variant], ['unbound', null]]) {
    const at = runtime(name, id);
    const rt = await import(resolve(at, 'rt.js')), persist = await import(resolve(at, 'persist.js'));
    await import(resolve(at, 'store.js'));
    apps.push({ rt, persist, prefix: id ? `@${developmentStoreName(id)}/` : '' });
  }
  const [a, b, v, unbound] = apps;
  expect(a.rt.Kept('state')).toBe(`exact.state.@${developmentStoreName(one)}/`);
  expect(unbound.rt.Kept('state')).toBe('exact.state.');
  // The first app keeps a goal of 2500 and a token (bake-off water-tracker: an earlier app's goal read as its own).
  const goal = a.rt.sig(a.persist.stored('goal', 2000, 'n'));
  expect(goal.n.v).toBe(2000);
  a.persist.keep(goal, 'goal', 'n');
  a.rt.commit(() => {});
  expect(kept.has(`exact.state.${a.prefix}goal`)).toBe(false);
  a.rt.commit(() => a.rt.W(goal, 2500));
  a.rt.Store.set('token', 'abc'); a.rt.Store.persist();
  expect(kept.get(`exact.state.${a.prefix}goal`)).toBe('2500');
  expect(kept.get(`exact.secret.${a.prefix}token`)).toBe('abc');
  // Another id and a variant on the same origin read neither; the first reads its own again.
  for (const peer of [b, v]) {
    expect(peer.persist.stored('goal', 2000, 'n')).toBe(2000);
    peer.rt.Store.load();
    expect(peer.rt.Store.get('token')).toBeUndefined();
  }
  expect(a.persist.stored('goal', 2000, 'n')).toBe(2500);
  a.rt.Store.map.clear(); a.rt.Store.load();
  expect(a.rt.Store.get('token')).toBe('abc');
  // The differential driver's unbound runtime uses the runner's keys.
  kept.set('exact.state.goal', '1500');
  expect(unbound.persist.stored('goal', 2000, 'n')).toBe(1500);
});

test('every JS-target state and secret key uses one naming function', () => {
  const webJs = resolve(web, '../web-js');
  const files = readdirSync(webJs)
    .filter(f => /\.(?:m?js)$/.test(f) && !f.includes('.test.') && f !== 'glue.mjs')
    .sort();
  const violations = [];
  const namedArg = (node, kind) => node?.type === 'Literal' && node.value === kind
    || node?.type === 'TemplateLiteral' && node.expressions.length === 0 && node.quasis[0]?.value?.cooked === kind;
  let rtStateCalls = 0, rtSecretCalls = 0;
  for (const file of files) {
    const code = readFileSync(resolve(webJs, file), 'utf8');
    const { program, errors } = parseSync(file, code);
    expect(errors, file).toEqual([]);
    const keptNames = new Set(['Kept']);
    new Visitor({
      ImportDeclaration(node) {
        if (node.source?.value !== './rt.js') return;
        for (const spec of node.specifiers ?? []) {
          if (spec.type === 'ImportSpecifier' && (spec.imported?.name ?? spec.imported?.value) === 'Kept') {
            keptNames.add(spec.local.name);
          }
        }
      },
      Literal(node) {
        if (typeof node.value !== 'string') return;
        if (/exact\.(?:state|secret)\.|exact\.app\//.test(node.value)) violations.push(`${file}: literal ${JSON.stringify(node.value)}`);
        if (file === 'build.mjs' && /\bKept\(\s*['"`](?:state|secret)['"`]\s*\)/.test(node.value)) violations.push(`${file}: generated Kept`);
      },
      TemplateElement(node) {
        const text = node.value?.raw ?? '';
        if (/exact\.(?:state|secret)\.|exact\.app\//.test(text)) violations.push(`${file}: template ${JSON.stringify(text)}`);
        if (file === 'build.mjs' && /\bKept\(\s*['"`](?:state|secret)['"`]\s*\)/.test(text)) violations.push(`${file}: generated Kept`);
      },
      CallExpression(node) {
        const name = node.callee?.type === 'Identifier' ? node.callee.name : null;
        if (!name || !keptNames.has(name)) return;
        for (const kind of ['state', 'secret']) {
          if (!namedArg(node.arguments?.[0], kind)) continue;
          if (file === 'rt.js') kind === 'state' ? rtStateCalls++ : rtSecretCalls++;
          else violations.push(`${file}: ${name}('${kind}')`);
        }
      },
    }).visit(program);
  }
  expect(violations).toEqual([]);
  expect(rtStateCalls).toBe(1);
  expect(rtSecretCalls).toBe(1);
  expect(releaseStatePrefix('com.exact.alpha')).toBe('exact.app/com.exact.alpha/state.');
  expect(developmentStatePrefix('abc')).toBe('exact.state.@abc/');
  expect(releaseSecretPrefix('com.exact.alpha')).toBe('exact.app/com.exact.alpha/secret.');
  expect(developmentSecretPrefix('abc')).toBe('exact.secret.@abc/');
  expect(releaseAuthReturnKey('com.exact.alpha')).toBe('exact.app/com.exact.alpha/auth.return');
  expect(() => releaseStatePrefix('')).toThrow();
  expect(() => developmentStatePrefix('')).toThrow();
  expect(() => releaseSecretPrefix('')).toThrow();
  expect(() => developmentSecretPrefix('')).toThrow();
  expect(() => releaseAuthReturnKey('')).toThrow();
});

test('adding the first rust.data crate during a running JS dev loop rebuilds and reloads', async () => {
  const fixture = mkdtempSync(resolve(root, 'dev-rust-')), appDir = resolve(fixture, 'demo'), dist = resolve(fixture, 'dist');
  const listener = createServer();
  await new Promise(ok => listener.listen(0, '127.0.0.1', ok));
  const port = listener.address().port;
  await new Promise(ok => listener.close(ok));
  const ac = new AbortController();
  let dev, served;
  try {
    mkdirSync(appDir, { recursive: true });
    writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ name: 'Demo', app: { id: 'com.example.demo', name: 'Demo' } }, null, 2));
    writeFileSync(resolve(appDir, 'app.contract'), 'component App\n  view\n    text "plain" testId="out"\n');
    dev = spawnOwned(process.execPath, [resolve(checkout, 'host/web/dev.mjs'), '--app', appDir, '--port', String(port)], {
      cwd: checkout, env: { ...process.env, EXACT_WEB_DIST: dist }, stdio: ['ignore', 'pipe', 'pipe'],
    });
    let out = '', err = '';
    dev.stdout.on('data', d => { out += d; });
    dev.stderr.on('data', d => { err = (err + d).slice(-4000); });
    await new Promise((ok, fail) => {
      const check = () => { if (out.includes(`127.0.0.1:${port}/`)) ok(); };
      dev.stdout.on('data', check);
      dev.on('error', fail);
      dev.on('exit', code => fail(new Error(`dev loop exited ${code}: ${out}${err}`)));
      check();
    });
    const res = await fetch(`http://127.0.0.1:${port}/__dev/page`, { signal: ac.signal, timeout: false });
    expect(res.status).toBe(200);
    const reader = res.body.getReader(), dec = new TextDecoder();
    mkdirSync(resolve(appDir, 'data/src'), { recursive: true });
    writeFileSync(resolve(appDir, 'data/src/lib.rs'), 'use exact_runner::{DataError, DataSource, Value};\n#[derive(Default)]\npub struct Demo;\nimpl DataSource for Demo {\n    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {\n        if source == "hello" { Ok(Value::str("from rust")) } else { Err(DataError::UnknownSource(source.into())) }\n    }\n}\n');
    writeFileSync(resolve(appDir, 'data/Cargo.toml'), '[package]\nname = "demo-data"\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\npublish = false\nworkspace = "../.exact/shells"\n\n[lib]\nname = "demo_data"\ncrate-type = ["rlib"]\n\n[dependencies]\nexact-runner.workspace = true\n');
    writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({ name: 'Demo', app: { id: 'com.example.demo', name: 'Demo' }, rust: { data: { crate: 'demo-data', type: 'demo_data::Demo' } } }, null, 2));
    writeFileSync(resolve(appDir, 'app.contract'), 'component App\n  resource greeting = hello() as shape string\n  view\n    text greeting testId="out"\n');
    let buf = '', message = null;
    const deadline = Date.now() + 240_000;
    while (!message && Date.now() < deadline) {
      const remaining = deadline - Date.now();
      const chunk = await Promise.race([reader.read(), new Promise((_, fail) => setTimeout(() => fail(new Error(`timed out waiting for reload: ${out}${err}`)), remaining).unref())]);
      if (chunk.done) break;
      buf += dec.decode(chunk.value, { stream: true });
      const parts = buf.split('\n\n');
      buf = parts.pop() ?? '';
      for (const part of parts) {
        if (!part.startsWith('data: ')) continue;
        const msg = JSON.parse(part.slice(6));
        if (msg.reload || msg.error) { message = msg; break; }
      }
    }
    expect(message?.error, `${message?.error}\n${out}${err}`).toBeUndefined();
    expect(message?.reload).toBeGreaterThanOrEqual(2);
    expect(message?.revision).toContain('"rust"');
    expect(existsSync(resolve(dist, 'rust/wasm/app.module.wasm'))).toBe(true);
    expect(JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')).app.id).toBe('com.example.demo');
    ac.abort();
    await dev.stop(15_000);
    dev = null;
    const distReal = realpathSync(dist);
    served = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch({ url }) {
      const file = resolve(distReal, new URL(url).pathname.replace(/^\/+/, '') || 'index.html');
      if (!within(distReal, file)) return new Response(null, { status: 403 });
      const f = Bun.file(file);
      return await f.exists() ? new Response(f) : new Response(null, { status: 404 });
    } });
    for (const engine of await drivable(['chromium'])) {
      const context = await (await suiteBrowser(engine)).newContext();
      try {
        const page = await context.newPage();
        await page.goto(served.url.href);
        await page.waitForFunction(() => document.querySelector('[data-testid="out"]')?.textContent === 'from rust');
        expect(await page.getByTestId('out').textContent()).toBe('from rust');
      } finally { await context.close(); }
    }
  } finally {
    ac.abort();
    served?.stop(true);
    await dev?.stop(15_000);
    await stopAll();
    rmSync(fixture, { recursive: true, force: true });
  }
}, 300000);

test('release JS apps use the receipt ID to keep their own settings on one origin', async () => {
  const checkout = resolve(import.meta.dir, '../../..');
  const fixture = mkdtempSync(resolve(root, 'release-'));
  const apps = [
    ['alpha', 'com.exact.alpha', 'dark', 'de', 'Hallo'],
    ['alpha-web', 'com.exact.alpha-web', 'light', 'fr', 'Bonjour'],
  ];
  const site = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch({ url }) {
      const path = new URL(url).pathname;
      if (path === '/') return new Response('<!doctype html>', { headers: { 'Content-Type': 'text/html' } });
      if (apps.some(([name]) => path === `/${name}/dist/`)) {
        const html = await Bun.file(resolve(fixture, '.' + path, 'index.html')).text();
        // A manifestless build uses `/` as its asset base. Mount each build under its own path on this origin.
        return new Response(html.replace('<base href="/">', `<base href="${path}">`), {
          headers: { 'Content-Type': 'text/html', 'Content-Security-Policy': "script-src 'self'" }
        });
      }
      const file = Bun.file(resolve(fixture, '.' + path));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    }
  });
  try {
    for (const [name, id, scheme, lang] of apps) {
      const dir = resolve(fixture, name), dist = resolve(dir, 'dist');
      mkdirSync(resolve(dir, 'strings'), { recursive: true });
      writeFileSync(resolve(dir, 'package.json'), JSON.stringify({ name: 'starter' }));
      writeFileSync(resolve(dir, 'strings/en.json'), '{"hello":"Hello"}');
      writeFileSync(resolve(dir, 'strings/de.json'), '{"hello":"Hallo"}');
      writeFileSync(resolve(dir, 'strings/fr.json'), '{"hello":"Bonjour"}');
      writeFileSync(resolve(dir, 'app.contract'), `component App
  state tone = "default" persist
  state draft = "blank" persist window
  state language = "system" persist
  action pick()
    tone = "${name}"
    draft = "${name} draft"
    language = "${lang}"
    setScheme("${scheme}")
    setLocale("${lang}")
  action resetLanguage()
    language = "system"
    setLocale("")
  view
    column
      text tone testId="tone"
      text draft testId="draft"
      text language testId="language"
      text t("hello") testId="hello"
      button "Pick" press=pick
      button "Reset language" press=resetLanguage
`);
      const build = Bun.spawn([process.execPath, 'host/web/build.mjs', dir, '--render', 'none', '--out', dist], {
        cwd: checkout, stdout: 'pipe', stderr: 'pipe'
      });
      const [code, out, err] = await Promise.all([
        build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()
      ]);
      expect(code, out + err).toBe(0);
      expect(JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')).app.id).toBe(id);
    }
    for (const engine of await drivable(['chromium', 'firefox', 'webkit'])) {
      const browser = await suiteBrowser(engine);
      const context = await browser.newContext({ locale: 'en-US' });
      try {
        const page = await context.newPage();
        const visit = async name => {
          await page.goto(new URL(`${name}/dist/`, site.url).href);
          await page.waitForSelector('#exact-root[data-boot-ms]');
          return [await page.getByTestId('tone').textContent(), await page.getByTestId('draft').textContent(),
            await page.evaluate(() => document.documentElement.style.colorScheme),
            await page.getByTestId('language').textContent(), await page.getByTestId('hello').textContent()];
        };
        await page.goto(site.url.href);
        await page.evaluate(() => {
          localStorage.setItem('exact.state.tone', '"legacy tone"');
          sessionStorage.setItem('exact.state.#window.draft', '"legacy draft"');
          localStorage.setItem('exact.state.#scheme', '"light"');
          localStorage.setItem('exact.state.language', '"de"');
          localStorage.setItem('exact.state.#locale', '"de"');
        });
        for (const [name] of apps) {
          expect(await visit(name), engine).toEqual(['default', 'blank', '', 'system', 'Hello']);
          await page.getByRole('button', { name: 'Pick' }).click();
        }
        for (const [name, id, scheme, lang, hello] of apps) {
          expect(await visit(name), engine).toEqual([name, `${name} draft`, scheme, lang, hello]);
          const prefix = releaseStatePrefix(id);
          expect(await page.locator('meta[name="exact-scheme"]').getAttribute('content'), engine).toBe(prefix + '#scheme');
          expect(await page.evaluate(prefix => [localStorage.getItem(prefix + 'tone'),
            sessionStorage.getItem(prefix + '#window.draft'), localStorage.getItem(prefix + '#scheme'),
            localStorage.getItem(prefix + 'language'), localStorage.getItem(prefix + '#locale')], prefix), engine)
            .toEqual([JSON.stringify(name), JSON.stringify(`${name} draft`), JSON.stringify(scheme),
              JSON.stringify(lang), JSON.stringify(lang)]);
        }
        await visit('alpha');
        await page.getByRole('button', { name: 'Reset language' }).click();
        expect(await visit('alpha'), engine).toEqual(['alpha', 'alpha draft', 'dark', 'system', 'Hello']);
        expect(await page.evaluate(prefix => localStorage.getItem(prefix + '#locale'), releaseStatePrefix('com.exact.alpha')), engine).toBeNull();
        expect(await visit('alpha-web'), engine).toEqual(['alpha-web', 'alpha-web draft', 'light', 'fr', 'Bonjour']);
        expect(await page.evaluate(() => [localStorage.getItem('exact.state.tone'),
          sessionStorage.getItem('exact.state.#window.draft'), localStorage.getItem('exact.state.#scheme'),
          localStorage.getItem('exact.state.language'), localStorage.getItem('exact.state.#locale')]),
        engine).toEqual(['"legacy tone"', '"legacy draft"', '"light"', '"de"', '"de"']);
      } finally {
        await context.close();
      }
    }
  } finally {
    site.stop(true);
    rmSync(fixture, { recursive: true, force: true });
  }
}, 300000);

test("a window restores its own slot even when shared storage holds a value of the same name", async () => {
  const at = runtime("window", one);
  const rt = await import(resolve(at, "rt.js")), persist = await import(resolve(at, "persist.js"));
  const prefix = rt.Kept("state"), values = new Map();
  const original = Object.getOwnPropertyDescriptor(globalThis, "sessionStorage");
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: {
    getItem: key => values.get(key) ?? null, setItem: (key, value) => values.set(key, value)
  } });
  try {
    kept.set(prefix + "thread", '"shared"');
    const thread = rt.sig(persist.stored("thread", "", "s", true));
    expect(thread.n.v).toBe("");
    persist.keep(thread, "thread", "s", true);
    rt.commit(() => {});
    expect(values.has(prefix + "#window.thread")).toBe(false);
    rt.commit(() => rt.W(thread, "one"));
    expect(persist.stored("thread", "", "s", true)).toBe("one");
    expect(kept.get(prefix + "thread")).toBe('"shared"');
    expect(kept.has(prefix + "#window.thread")).toBe(false);
    values.clear();
    expect(persist.stored("thread", "", "s", true)).toBe("");
  } finally {
    if (original) Object.defineProperty(globalThis, "sessionStorage", original);
    else delete globalThis.sessionStorage;
  }
});

// A write that failed after reading the value it replaces retries under the secret's lease
// (storage-environment.js `retrySecretWrite`), and only while that value is still there; one that could not read it is
// said and dropped, since a retry could overwrite another realm's later write.
test('committed store writes retry without new writes, coalesce by name, and exclude rollback', async () => {
  const at = runtime('retry', null), rt = await import(resolve(at, 'rt.js'));
  await import(resolve(at, 'store.js'));
  const storage = globalThis.localStorage, document = globalThis.document, navigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  globalThis.document = { querySelector: () => null, getElementById: () => ({}) };
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { locks: { request: async (_name, work) => work() } } });
  kept.clear();
  let blocked = true, unreadable = false;
  const refuse = () => { if (blocked) throw new Error('quota exceeded'); };
  globalThis.localStorage = {
    get length() { return storage.length; }, key: i => storage.key(i),
    getItem: k => { if (unreadable) throw new Error('disabled storage'); return storage.getItem(k); },
    setItem: (k, v) => { refuse(); storage.setItem(k, v); }, removeItem: k => { refuse(); storage.removeItem(k); },
  };
  const warnings = () => rt.journal.filter(l => l.includes('store token failed:'));
  // A commit persists; a retry it starts lands later, which awaiting `persist` again waits for.
  const commit = async f => { expect(rt.commit(f ?? (() => {}))).toBe(true); await rt.Store.persist(); };
  try {
    await commit(() => rt.Store.set('token', 'first')); await commit(); await commit();
    const firstWarnings = warnings();
    blocked = false; await commit();
    expect(kept.get('exact.secret.token')).toBe('first');
    expect(firstWarnings).toHaveLength(1);
    blocked = true; await commit(() => rt.Store.set('token', 'second')); await commit();
    expect(warnings()).toHaveLength(2);
    expect(rt.commit(() => { rt.Store.set('token', 'rollback'); rt.Store.set('uncommitted', 'never'); throw new rt.Refusal('test'); })).toBe(false);
    blocked = false; await commit();
    expect(kept.get('exact.secret.token')).toBe('second');
    expect(kept.has('exact.secret.uncommitted')).toBe(false);
    blocked = true; await commit(() => rt.Store.set('token', 'obsolete'));
    await commit(() => rt.Store.set('token', 'latest')); await commit();
    expect(warnings()).toHaveLength(4);
    blocked = false; await commit();
    expect(kept.get('exact.secret.token')).toBe('latest');
    blocked = true; await commit(() => rt.Store.set('token', 'obsolete'));
    await commit(() => rt.Store.set('token', null)); await commit();
    expect(warnings()).toHaveLength(6);
    blocked = false; await commit();
    expect(kept.has('exact.secret.token')).toBe(false);
    blocked = true; await commit(() => rt.Store.set('token', null));
    await commit(() => rt.Store.set('token', 'latest'));
    blocked = false; await commit();
    expect(kept.get('exact.secret.token')).toBe('latest');
    // Another realm's write while this one's retry waits keeps that realm's value.
    blocked = true; await commit(() => rt.Store.set('token', 'stale'));
    kept.set('exact.secret.token', 'another realm');
    blocked = false; await commit();
    expect(kept.get('exact.secret.token')).toBe('another realm');
    unreadable = true; await commit(() => rt.Store.set('token', 'unread'));
    unreadable = false; await commit();
    expect([kept.get('exact.secret.token'), warnings().length]).toEqual(['another realm', 10]);
  } finally {
    globalThis.localStorage = storage;
    if (navigator) Object.defineProperty(globalThis, 'navigator', navigator); else delete globalThis.navigator;
    if (document === undefined) delete globalThis.document; else globalThis.document = document;
  }
});

test('persisted state says each failed value once and retries on a later commit', async () => {
  const at = runtime('state-retry', null), rt = await import(resolve(at, 'rt.js')), persist = await import(resolve(at, 'persist.js'));
  const storage = globalThis.localStorage, s = rt.sig(0);
  kept.clear(); persist.keep(s, 'count', 'n');
  let blocked = true;
  globalThis.localStorage = { ...storage, setItem(...args) { if (blocked) throw new Error('unavailable'); storage.setItem(...args); } };
  const flush = () => rt.commit(() => {});
  const choose = v => rt.commit(() => rt.W(s, v));
  const warnings = () => rt.journal.filter(l => l.includes('persisted state count:') && l.includes('failed:'));
  try {
    flush(); expect(warnings()).toHaveLength(0);
    choose(1); flush(); expect(warnings()).toHaveLength(1);
    blocked = false; flush(); expect(kept.get('exact.state.count')).toBe('1');
    blocked = true; choose(2); flush(); expect(warnings()).toHaveLength(2);
    choose(3); flush(); expect(warnings()).toHaveLength(3);
    blocked = false; flush(); expect(kept.get('exact.state.count')).toBe('3');
  } finally { globalThis.localStorage = storage; }
});

const schemeIn = text => text.match(/meta name="exact-scheme" content="([^"]+)"/)?.[1];

test('development JS builds relocate by app id, isolate ids/variants/release/manifestless apps, and validate identity', async () => {
  const fixture = mkdtempSync(resolve(root, 'dev-scope-')), prevDist = process.env.EXACT_WEB_DIST;
  const padding = createHash('shake256', { outputLength: 6000 }).update('padding').digest('hex'), distOf = n => resolve(fixture, 'sites', n);
  const run = (args, env = process.env) => Bun.spawnSync([process.execPath, ...args], { cwd: checkout, env, stdout: 'pipe', stderr: 'pipe' });
  const writeApp = (dir, id, exportedId = '') => {
    mkdirSync(resolve(dir, 'strings'), { recursive: true });
    writeFileSync(resolve(dir, id ? 'app.json' : 'package.json'), id ? JSON.stringify({ name: 'Scope', app: { id, name: 'Scope' }, variants: { dev: { idSuffix: '.dev', name: 'Scope Dev' }, beta: { idSuffix: '.beta', name: 'Scope Beta' } } }) : '{"name":"starter"}');
    for (const [lang, hi] of [['en', 'Hello'], ['de', 'Hallo']]) writeFileSync(resolve(dir, `strings/${lang}.json`), JSON.stringify({ hi, ...(id ? { pad: padding } : {}) }));
    writeFileSync(resolve(dir, 'app.ts'), `${exportedId ? `export const appId = ${JSON.stringify(exportedId)};\n` : ''}export const grants = "fs.read app:/data\\nfs.write app:/data";\nexport const answer = async (_n: string, args: unknown[], _s: unknown, s: any): Promise<string> => { if (args[0] === "save") { await s.fs.writeFile("app:/data/n.txt", new TextEncoder().encode("saved")); return "saved"; } try { return new TextDecoder().decode(await s.fs.readFile("app:/data/n.txt")); } catch { return "empty"; } };\n`);
    writeFileSync(resolve(dir, 'app.contract'), `component App\n  state tone = "default" persist\n  state mode = "read"\n  resource note = loadNote(mode) as shape string\n  action pick(next: string, scheme: string, lang: string)\n    tone = next\n    setScheme(scheme)\n    setLocale(lang)\n  action save()\n    mode = "save"\n  view\n    column\n      text tone testId="tone"\n      text t("hi") testId="hi"\n      ${id ? 'text t("pad")' : ''}\n      text note testId="note"\n      button "Light" testId="light" press=pick("light", "light", "")\n      button "Dark" testId="dark" press=pick("dark", "dark", "de")\n      button "Save" testId="save" press=save()\n`);
  };
  const sites = new Set(['one', 'two', 'other', 'variant', 'variant2', 'release', 'alpha', 'alpha-web', 'alpha-web-renamed']);
  const site = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch({ url }) {
    const m = /^\/([^/]+)\/(.*)$/.exec(new URL(url).pathname);
    if (!m || !sites.has(m[1])) return new Response(null, { status: 404 });
    const file = confinedFile(distOf(m[1]), m[2], 'index.html');
    if (!file || !await file.exists()) return new Response(null, { status: 404 });
    return !m[2] || m[2] === 'index.html' ? new Response((await file.text()).replace('<base href="/">', `<base href="/${m[1]}/">`), { headers: { 'Content-Type': 'text/html' } }) : new Response(file);
  } });
  try {
    const dirA = resolve(fixture, 'a/app'), dirB = resolve(fixture, 'b/app'), dirC = resolve(fixture, 'c/app');
    writeApp(dirA, 'com.example.scope-a'); writeApp(dirB, 'com.example.scope-a'); writeApp(dirC, 'com.example.scope-b');
    for (const [name, dir, prod, extra] of [['one', dirA, false, []], ['two', dirB, false, []], ['other', dirC, false, []], ['variant', dirA, false, ['--variant', 'dev']], ['variant2', dirA, false, ['--variant', 'beta']], ['release', dirA, true, []]]) {
      const dist = distOf(name), args = prod ? ['host/web/build.mjs', dir, '--render', 'js', '--out', dist] : ['host/web/build.mjs', dir, '--render', 'js', '--json', ...extra];
      const built = run(args, prod ? process.env : { ...process.env, EXACT_WEB_DIST: dist });
      expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
    }
    const walk = (dir, base = dir) => Object.fromEntries(readdirSync(dir, { withFileTypes: true }).filter(e => e.name !== '.gen' && e.name !== '.exact-build.json')
      .flatMap(e => e.isDirectory() ? Object.entries(walk(resolve(dir, e.name), base)) : [[relative(base, resolve(dir, e.name)).replaceAll('\\', '/'), readFileSync(resolve(dir, e.name))]]));
    const rootA = walk(distOf('one')), rootB = walk(distOf('two')), files = Object.keys(rootA).sort();
    expect(Object.keys(rootB).sort()).toEqual(files);
    const stampA = JSON.parse(rootA['.exact/install.json'].toString()).build.builtAt, stampB = JSON.parse(rootB['.exact/install.json'].toString()).build.builtAt;
    for (const f of files) expect(f.startsWith('.exact/install') && stampB ? rootB[f].toString().replaceAll(stampB, 'S') : rootB[f], f).toEqual(f.startsWith('.exact/install') && stampA ? rootA[f].toString().replaceAll(stampA, 'S') : rootA[f]);
    const alpha = resolve(fixture, 'alpha'), bravo = resolve(fixture, 'bravo'), alphaWeb = resolve(fixture, 'alpha-web'), planOut = resolve(fixture, 'plan-out');
    writeApp(alpha, null); writeApp(bravo, null); writeApp(alphaWeb, null, 'com.exact.starter');
    for (const [name, dir, flags] of [['flag-alpha', alpha, ['--render', 'js', '--json']], ['flag-bravo', bravo, ['--json', '--render', 'js']]]) {
      const dist = distOf(name), built = run(['host/web/build.mjs', ...flags], { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist });
      expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
      const wantId = `com.exact.${basename(dir)}`, reported = JSON.parse(built.stdout.toString().trim().split('\n').at(-1));
      expect([JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')).app.id, schemeIn(readFileSync(resolve(dist, 'index.html'), 'utf8')), reported.trust])
        .toEqual([wantId, `exact.state.@${developmentStoreName(wantId)}/#scheme`, 'development']);
    }
    process.env.EXACT_WEB_DIST = distOf('bad');
    const bad = await webBuild(resolveApp(alphaWeb, { useOutput: false }));
    expect([bad?.code !== 0, bad?.output.includes('com.exact.alpha-web')]).toEqual([true, true]);
    writeApp(alphaWeb, null, 'com.exact.alpha-web');
    for (const [name, dir] of [['alpha', alpha], ['alpha-web', alphaWeb]]) { process.env.EXACT_WEB_DIST = distOf(name); expect((await webBuild(resolveApp(dir, { useOutput: false })))?.code).toBe(0); }
    const planBuilt = run(['host/web-js/build.mjs', 'starter', '--resolved-app-id', 'com.exact.alpha-web', '--plan', resolve(distOf('alpha-web'), 'app.plan'), '--out', planOut, '--render', 'none'], { ...process.env, EXACT_APP_DIR: alphaWeb });
    expect(planBuilt.exitCode, planBuilt.stdout.toString() + planBuilt.stderr.toString()).toBe(0);
    expect([readFileSync(resolve(planOut, '.gen/main.js'), 'utf8').includes('data.appId = "com.exact.alpha-web";'), readFileSync(resolve(planOut, '.gen/rt.js'), 'utf8').includes(`const DEVELOPMENT_STORE = "${developmentStoreName('com.exact.alpha-web')}";`)]).toEqual([true, true]);
    for (const badPath of ['/one//etc/passwd', '/one/%2fetc/passwd', '/one/..%2ftwo/index.html', '/flag-alpha/index.html', '/unknown/index.html']) {
      expect((await fetch(new URL(badPath, site.url))).status, badPath).toBe(404);
    }
    for (const engine of await drivable(['chromium'])) {
      const context = await (await suiteBrowser(engine)).newContext({ locale: 'en-US' });
      try {
        const page = await context.newPage();
        const visit = async name => {
          await page.goto(new URL(`${name}/`, site.url).href); await page.waitForSelector('#exact-root[data-boot-ms]');
          await page.waitForFunction(() => ['empty', 'saved'].includes(document.querySelector('[data-testid="note"]')?.textContent ?? ''));
          return [await page.getByTestId('tone').textContent(), await page.evaluate(() => document.documentElement.style.colorScheme), await page.getByTestId('hi').textContent(), await page.getByTestId('note').textContent()];
        };
        expect(await visit('one'), engine).toEqual(['default', '', 'Hello', 'empty']);
        await page.getByTestId('light').click();
        expect(await visit('two'), engine).toEqual(['light', 'light', 'Hello', 'empty']);
        for (const fresh of ['other', 'release', 'variant']) expect(await visit(fresh), `${engine}/${fresh}`).toEqual(['default', '', 'Hello', 'empty']);
        await page.getByTestId('dark').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="hi"]')?.textContent === 'Hallo');
        expect([await visit('one'), await visit('release'), await visit('variant2')], engine).toEqual([['light', 'light', 'Hello', 'empty'], ['default', '', 'Hello', 'empty'], ['default', '', 'Hello', 'empty']]);
        await page.route('**/variant/app-*.js', route => route.abort()); await page.goto(new URL('variant/', site.url).href);
        expect(await page.evaluate(() => [document.documentElement.style.colorScheme, globalThis.exact?.languageLaunch?.wanted, localStorage.getItem(document.querySelector('meta[name="exact-scheme"]')?.content), localStorage.getItem(globalThis.exact?.languageKey)]), engine).toEqual(['dark', 'de', '"dark"', '"de"']);
        expect(await visit('alpha-web'), engine).toEqual(['default', '', 'Hello', 'empty']);
        expect(await page.evaluate(() => [globalThis.exact?.data?.appId, document.querySelector('meta[name="exact-scheme"]')?.content]), engine).toEqual(['com.exact.alpha-web', `exact.state.@${developmentStoreName('com.exact.alpha-web')}/#scheme`]);
        await page.getByTestId('save').click(); await page.waitForFunction(() => document.querySelector('[data-testid="note"]')?.textContent === 'saved');
        expect(await visit('alpha'), engine).toEqual(['default', '', 'Hello', 'empty']);
        writeFileSync(resolve(alphaWeb, 'package.json'), '{"name":"renamed"}'); process.env.EXACT_WEB_DIST = distOf('alpha-web-renamed');
        expect((await webBuild(resolveApp(alphaWeb, { useOutput: false })))?.code).toBe(0);
        expect(await visit('alpha-web-renamed'), engine).toEqual(['default', '', 'Hello', 'saved']);
      } finally { await context.close(); }
    }
  } finally { if (prevDist === undefined) delete process.env.EXACT_WEB_DIST; else process.env.EXACT_WEB_DIST = prevDist; site.stop(true); rmSync(fixture, { recursive: true, force: true }); }
}, 300000);

test('dev builds and preview frames keep symlink selector ids and recover after failed manifests', async () => {
  const fixture = mkdtempSync(resolve(root, 'dev-meta-')), valid = 'component App\n  action dark()\n    setScheme("dark")\n  view\n    button "Dark" press=dark()\n';
  const phys = resolve(fixture, 'physical'), link = resolve(fixture, 'alpha-link'), devDist = resolve(fixture, 'dev-dist');
  try {
    mkdirSync(resolve(phys, 'frames'), { recursive: true }); symlinkSync(phys, link);
    writeFileSync(resolve(phys, 'package.json'), '{"name":"starter"}');
    writeFileSync(resolve(phys, 'app.contract'), 'component App\n  view\n    broken(((\n');
    writeFileSync(resolve(phys, 'frames/card.contract'), valid);
    const app = resolveApp(link, { useOutput: false }); let lazyRead = false;
    Object.defineProperty(app, 'gpuWorkspace', { get() { lazyRead = true; return null; }, enumerable: true, configurable: true });
    expect([withManifest(app, { name: 'X', app: { id: 'com.example.x', name: 'X' } }).id, lazyRead]).toEqual(['com.example.x', false]);
    expect([(await devBuild(app, devDist)).error != null, app.id]).toEqual([true, 'com.exact.alpha-link']);
    writeFileSync(resolve(phys, 'app.json'), JSON.stringify({ name: 'B', app: { id: 'com.example.old', name: 'B' }, rust: { module: { package: 'nonexistent-pkg' } } }));
    expect([(await devBuild(app, devDist)).error != null, app.id, app.manifest.rust]).toEqual([true, 'com.example.old', undefined]);
    writeFileSync(resolve(phys, 'app.json'), '{ invalid');
    expect([(await devBuild(app, devDist)).error != null, app.id]).toEqual([true, 'com.example.old']);
    rmSync(resolve(phys, 'app.json')); writeFileSync(resolve(phys, 'app.contract'), valid);
    expect((await devBuild(app, devDist)).error).toBeNull();
    const wantScheme = `exact.state.@${developmentStoreName('com.exact.alpha-link')}/#scheme`;
    expect([app.id, JSON.parse(readFileSync(resolve(devDist, '.exact-build.json'), 'utf8')).app.id, schemeIn(readFileSync(resolve(devDist, 'index.html'), 'utf8'))]).toEqual(['com.exact.alpha-link', 'com.exact.alpha-link', wantScheme]);
    const loops = frameLoops({ app, root: checkout, appDist: devDist, client: () => '', log: () => {} });
    try {
      const req = { method: 'GET', headers: {}, on() {} }, { promise, resolve: done } = Promise.withResolvers();
      await loops.handle(req, { writeHead() {}, write(t) { if (t.includes('"reload":1')) done(); else if (t.includes('"error":')) done(new Error(t)); }, end() {}, on() {} }, new URL('http://127.0.0.1/__dev/frames/card/__dev/stream'));
      expect(await promise).toBeUndefined();
      let html = '';
      await loops.handle(req, { writeHead() {}, end(b) { html = Buffer.from(b ?? '').toString('utf8'); }, on() {} }, new URL('http://127.0.0.1/__dev/frames/card/'));
      expect(schemeIn(html)).toBe(wantScheme);
    } finally { await loops.stop(); }
  } finally { rmSync(fixture, { recursive: true, force: true }); }
}, 300000);

test('release JS apps scope kept secrets, interaction wake, and auth callback return identities by app ID', async () => {
  const fixture = mkdtempSync(resolve(root, 'release-secrets-'));
  const apps = [
    ['alpha', 'com.exact.alpha', 'alpha-tok'],
    ['alpha-web', 'com.exact.alpha-web', 'beta-tok'],
  ];
  const site = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch({ url }) {
      const path = new URL(url).pathname;
      if (path === '/') return new Response('<!doctype html>', { headers: { 'Content-Type': 'text/html' } });
      for (const [name] of apps) {
        if (path === `/${name}` || path === `/${name}/`) {
          const html = await Bun.file(resolve(fixture, name, `dist/${name}/index.html`)).text();
          return new Response(html.replace('<base href="/">', `<base href="/${name}/dist/">`), {
            headers: { 'Content-Type': 'text/html' },
          });
        }
        if (path.startsWith(`/${name}/dist/`)) {
          const file = confinedFile(resolve(fixture, name, 'dist'), path.slice(`/${name}/dist/`.length));
          return file && await file.exists() ? new Response(file) : new Response(null, { status: 404 });
        }
      }
      return new Response(null, { status: 404 });
    },
  });
  try {
    for (const [name, id, tok] of apps) {
      const dir = resolve(fixture, name), dist = resolve(dir, 'dist');
      mkdirSync(dir, { recursive: true });
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name, app: { id, name } }));
      writeFileSync(resolve(dir, 'app.ts'), `export const grants = "secret.keep token\\nauth.session https://idp.example\\nauth.callback https://app.example/.exact/auth/callback";
export const answer = (src: string, args: unknown[], store: any): string => {
  if (src === "session") return store.get("token") ?? "signed-out";
  if (src === "save") { store.set("token", String(args[0])); return store.get("token") ?? ""; }
  if (src === "clear") { store.forget("token"); return "cleared"; }
  return "";
};
`);
      writeFileSync(resolve(dir, 'app.contract'), `routes nav
  root "/" render=build activate=interaction
  home "/${name}" render=build activate=interaction

component App
  resource who = session() as shape string
  mutation saved as shape string
  action signIn
    send saved = save("${tok}")
  action signOut
    send saved = clear()
  view
    column
      text who testId="who"
      button "Sign in" testId="signin" press=signIn
      button "Sign out" testId="signout" press=signOut
`);
      const build = Bun.spawn([process.execPath, 'host/web/build.mjs', dir, '--render', 'js', '--out', dist], {
        cwd: checkout, stdout: 'pipe', stderr: 'pipe',
      });
      const [code, out, err] = await Promise.all([
        build.exited, new Response(build.stdout).text(), new Response(build.stderr).text(),
      ]);
      expect(code, out + err).toBe(0);
      const html = readFileSync(resolve(dist, `${name}/index.html`), 'utf8');
      expect(html).toContain(`data-secret="${releaseSecretPrefix(id)}"`);
      expect(html).toContain('data-activate="interaction"');
      const cb = readFileSync(resolve(dist, '.exact/auth/callback.js'), 'utf8');
      expect(cb).toContain(JSON.stringify(releaseAuthReturnKey(id)));
      const jsFiles = readdirSync(dist).filter(f => f.endsWith('.js')).map(f => readFileSync(resolve(dist, f), 'utf8')).join('\n');
      expect(jsFiles).toContain(releaseAuthReturnKey(id));
    }
    for (const engine of await drivable(['chromium'])) {
      const context = await (await suiteBrowser(engine)).newContext();
      try {
        const page = await context.newPage();
        await page.goto(site.url.href);
        await page.evaluate(() => {
          localStorage.setItem('exact.secret.token', 'legacy-secret');
          sessionStorage.setItem('exact.auth.return', 'legacy-return');
        });
        // Neither release app wakes on legacy unscoped `exact.secret.token`.
        for (const [name] of apps) {
          await page.goto(new URL(name, site.url).href);
          await page.waitForTimeout(250);
          expect(await page.evaluate(() => !!globalThis.exact?.ready), `${engine}/${name}`).toBe(false);
          expect(await page.getByTestId('who').textContent()).toBe('signed-out');
        }
        // Signing in on each app writes only its own scoped secret and leaves the legacy key untouched.
        for (const [name, , tok] of apps) {
          await page.goto(new URL(name, site.url).href);
          await page.getByTestId('signin').click();
          await page.waitForFunction(want => document.querySelector('[data-testid="who"]')?.textContent === want, tok);
        }
        expect(await page.evaluate(([a, b]) => [
          localStorage.getItem(a + 'token'),
          localStorage.getItem(b + 'token'),
          localStorage.getItem('exact.secret.token'),
        ], [releaseSecretPrefix('com.exact.alpha'), releaseSecretPrefix('com.exact.alpha-web')])).toEqual(['alpha-tok', 'beta-tok', 'legacy-secret']);
        // Reloading each interaction-activated page wakes automatically on its own scoped secret.
        for (const [name, , tok] of apps) {
          await page.goto(new URL(name, site.url).href);
          await page.waitForFunction(want => document.querySelector('[data-testid="who"]')?.textContent === want, tok);
        }
        // Clearing alpha's secret keeps alpha-web's and legacy secrets intact, and alpha no longer wakes automatically.
        await page.goto(new URL('alpha', site.url).href);
        await page.waitForFunction(() => document.querySelector('[data-testid="who"]')?.textContent === 'alpha-tok');
        await page.getByTestId('signout').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="who"]')?.textContent === 'signed-out');
        await page.goto(new URL('alpha', site.url).href);
        await page.waitForTimeout(250);
        expect(await page.evaluate(() => !!globalThis.exact?.ready)).toBe(false);
        await page.goto(new URL('alpha-web', site.url).href);
        await page.waitForFunction(() => document.querySelector('[data-testid="who"]')?.textContent === 'beta-tok');
        expect(await page.evaluate(() => localStorage.getItem('exact.secret.token'))).toBe('legacy-secret');

        // Each app's auth callback script reads and removes only its own app-scoped return identity.
        const cbAlpha = readFileSync(resolve(fixture, 'alpha/dist/.exact/auth/callback.js'), 'utf8');
        const cbBeta = readFileSync(resolve(fixture, 'alpha-web/dist/.exact/auth/callback.js'), 'utf8');
        await page.goto(site.url.href);
        const cbResult = await page.evaluate(([kA, kB, codeA, codeB]) => {
          sessionStorage.setItem('exact.auth.return', 'legacy-return');
          sessionStorage.setItem(kA, 'id-alpha');
          sessionStorage.setItem(kB, 'id-beta');
          const seen = [];
          const ch = new BroadcastChannel('exact-auth');
          ch.onmessage = e => seen.push(e.data.identity);
          const origClose = window.close;
          window.close = () => {};
          try {
            new Function(codeA)();
            const afterA = [sessionStorage.getItem('exact.auth.return'), sessionStorage.getItem(kA), sessionStorage.getItem(kB)];
            new Function(codeB)();
            const afterB = [sessionStorage.getItem('exact.auth.return'), sessionStorage.getItem(kA), sessionStorage.getItem(kB)];
            return new Promise(r => setTimeout(() => { ch.close(); r({ seen, afterA, afterB }); }, 50));
          } finally { window.close = origClose; }
        }, [releaseAuthReturnKey('com.exact.alpha'), releaseAuthReturnKey('com.exact.alpha-web'), cbAlpha, cbBeta]);
        expect(cbResult.seen).toEqual(['id-alpha', 'id-beta']);
        expect(cbResult.afterA).toEqual(['legacy-return', null, 'id-beta']);
        expect(cbResult.afterB).toEqual(['legacy-return', null, null]);
      } finally {
        await context.close();
      }
    }
  } finally {
    site.stop(true);
    rmSync(fixture, { recursive: true, force: true });
  }
}, 300000);
