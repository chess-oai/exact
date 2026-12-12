// The web JS build of an app with a Rust data module carries what the module answers now across `/` and static client
// routes (using one module session, monotonic call IDs, and argument-keyed boot lookup), validates Rust-owned `else`
// rows beside `app.ts` too (propagating shared-store taint and enforcing an interruptible deadline), keeps Rust-only
// builds independent of Hermes, and refuses any Rust `else source()` row it cannot answer deterministically at build
// (expo/exact#3608).
import { afterAll, expect, test as bunTest } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { basename, resolve } from 'node:path';
import { chromium, suiteBrowser, webInputs } from '../../scripts/agent-launch.mjs';
import { resolveApp } from '../../scripts/app.mjs';
import { webBuildFailure } from '../../scripts/app-cli.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webSourceRoots } from '../web/build.mjs';
import { serveBuildTree } from '../web/serve.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const chromeTest = need('chrome', chromium().unavailable, { test: bunTest });
const scratches = [];
const scratch = prefix => {
  const dir = mkdtempSync(resolve(tmpdir(), prefix));
  scratches.push(dir);
  return dir;
};
afterAll(() => {
  for (const dir of scratches) rmSync(dir, { recursive: true, force: true });
});

function run(cmd, args, { cwd = ROOT, env = process.env, timeout = 300_000 } = {}) {
  return spawnSync(cmd, args, { cwd, env, encoding: 'utf8', timeout, maxBuffer: 32 << 20 });
}

function makeRustApp(name) {
  const parent = scratch(`exact-rust-bake-${name}-`), dir = resolve(parent, name);
  const created = run(process.execPath, [resolve(ROOT, 'scripts/exact.mjs'), 'new', dir, '--rust']);
  expect(created.status, created.stdout + created.stderr).toBe(0);
  return dir;
}

const RUST_ELSE_CONTRACT = `shape Shop
  title: string

routes nav
  home "/"
  baked "/baked" render=build
  client "/client"

component RustElse
  resource shop = shop() as shape Shop else seedShop()
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text \`\${e.name}: \${shop.title}\` testId="title"
`;

function rustElseLib(seedBody, { extra = '', grants = 'net.fetch http://127.0.0.1:9\\n' } = {}) {
  return `use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store, Value};
use std::collections::HashSet;

#[allow(dead_code, clippy::all)]
mod shapes {
    include!(concat!(env!("OUT_DIR"), "/shapes.rs"));
}
use shapes::{ContractValue, Shop};

#[derive(Default)]
pub struct RustElse {
    counter: usize,
    seed_calls: usize,
    last_seed: String,
    saved_route: String,
    seen_calls: HashSet<u64>,
}

fn shop(title: &str) -> Value {
    Shop { title: title.into() }.to_value()
}
${extra}
impl DataSource for RustElse {
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, store: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "shop" | "exactLive" => {
                if let Some(call) = store.call() {
                    if !self.seen_calls.insert(call) {
                        return Err(DataError::Unavailable(format!("duplicate call id {call}")));
                    }
                }
                Ok(Answer::Later(Request::get("http://127.0.0.1:9/shop")))
            }
            "items" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/items"))),
            "seedShop" | "exactSeed" => {
                self.seed_calls += 1;
                ${seedBody}
            }
            "seedLabel" => Ok(Answer::Now(shop(&format!("label:{}", args[0].as_str().unwrap_or(""))))),
            "seedFloat" => Ok(Answer::Now(shop(&format!(
                "f:{}",
                match args.first() { Some(Value::Number(n)) => *n, _ => 0.0 }
            )))),
            "seedPair" => Ok(Answer::Now(shop(&format!(
                "{}:{}",
                args[0].as_str().unwrap_or(""),
                args[1].as_str().unwrap_or("")
            )))),
            "saveRoute" => {
                self.saved_route = args.first().and_then(Value::as_str).unwrap_or("").to_owned();
                Ok(Answer::Now(Value::from(self.saved_route.clone())))
            }
            "homeOnly" => {
                if self.saved_route == "home" {
                    Ok(Answer::Now(shop("home-only")))
                } else {
                    Ok(Answer::Later(Request::get("http://127.0.0.1:9/home-only")))
                }
            }
            "signZero" => {
                let n = match args.first() { Some(Value::Number(n)) => *n, _ => 0.0 };
                Ok(Answer::Now(Value::str(if n.is_sign_negative() { "negative" } else { "positive" })))
            }
            "routeLabel" => Ok(Answer::Now(shop(args[0].as_str().unwrap_or("")))),
            "loadFeed" => {
                let route = args.first().and_then(Value::as_str).unwrap_or("");
                let who = store.get("token").unwrap_or("guest");
                Ok(Answer::Now(Value::from(format!("{route}:{who}"))))
            }
            "writeRoute" => {
                let route = args.first().and_then(Value::as_str).unwrap_or("");
                let _ = store.set("route", route);
                Ok(Answer::Now(Value::str(route)))
            }
            "bumpA" | "bumpB" => {
                self.counter += 1;
                Ok(Answer::Now(shop(&self.counter.to_string())))
            }
            "locFor" => Ok(Answer::Now(Value::str(
                if args.first().and_then(Value::as_str) == Some("client") { "mv" } else { "sf" }
            ))),
            "station" => {
                let route = args.first().and_then(Value::as_str).unwrap_or("");
                let loc = args.get(1).and_then(Value::as_str).unwrap_or("");
                match (route, loc) {
                    ("home", "sf") => Ok(Answer::Now(Value::str("San Francisco"))),
                    ("client", "mv") => Ok(Answer::Now(Value::str("Mountain View"))),
                    _ => Ok(Answer::Later(Request::get("http://127.0.0.1:9/station"))),
                }
            }
            "valueOf" => Ok(Answer::Now(Value::Number(
                match args.first().and_then(Value::as_str) {
                    Some("client") => 42.0,
                    Some("home") => 7.0,
                    _ => 0.0,
                }
            ))),
            "note" => Err(DataError::Unavailable("only available in the page".into())),
            "place" => Ok(Answer::Now(args[0].clone())),
            "randId" => Ok(Answer::Now(Value::from(exact_data::crypto::random_uuid(store)?))),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn parse(&mut self, _store: &mut Store, source: &str, _args: &[Value], _outcome: Outcome) -> Result<Answer, DataError> {
        match source {
            "shop" | "exactLive" => Ok(Answer::Now(shop(&format!("network:{}:{}", self.seed_calls, self.last_seed)))),
            "items" => Ok(Answer::Now(Value::list(vec![Value::str("one")]))),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn grants(&self) -> &str {
        "${grants}"
    }
}
`;
}

async function checkRoutesBeforeModuleLoads(dist, checks) {
  const gate = Promise.withResolvers();
  const server = createServer((req, res) => {
    if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
      gate.promise.then(() => serveBuildTree(dist, req, res));
      return;
    }
    serveBuildTree(dist, req, res);
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser();
  try {
    const port = server.address().port;
    for (const { path, status, expectedTitle, locale } of checks) {
      const context = locale ? await browser.newContext({ locale }) : null;
      const page = context ? await context.newPage() : await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      try {
        const resp = await page.goto(`http://127.0.0.1:${port}${path}`, { waitUntil: 'domcontentloaded' });
        expect(resp.status(), path).toBe(status);
        await page.waitForFunction(
          () => document.querySelector('[data-testid="title"]')?.textContent?.length > 0,
          null,
          { timeout: 10_000 },
        );
        expect(await page.locator('[data-testid="title"]').textContent(), path).toBe(expectedTitle);
        expect(errors, path).toEqual([]);
      } finally {
        await page.close();
        await context?.close();
      }
    }
  } finally {
    gate.resolve();
    await browser.close();
    server.close();
  }
}

// A web JS build of the app at `dir` into `out`; a `--production` one under production trust.
function build(dir, out, flags = []) {
  const trust = flags.includes('--production') ? { EXACT_UPDATE_TRUST: 'production' } : {};
  const render = flags.includes('--render') ? [] : ['--render', 'none'];
  return run(process.execPath, ['host/web-js/build.mjs', basename(dir), '--out', out, ...render, ...flags],
    { env: { ...process.env, ...trust, EXACT_APP_DIR: dir } });
}

// Every check of the issue's app shares its one compiled data crate.
chromeTest('a Rust module answering now is every route\'s first frame, and an else source() it cannot answer fails the build', async () => {
  const dir = makeRustApp('rust-else');
  const dataToml = resolve(dir, 'data/Cargo.toml');
  writeFileSync(
    dataToml,
    readFileSync(dataToml, 'utf8').replace('[dependencies]', `[dependencies]\nexact-data = { path = ${JSON.stringify(resolve(ROOT, 'data'))} }`),
  );
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  manifest.rust.data.type = manifest.rust.data.type.replace(/::[^:]+$/, '::RustElse');
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest, null, 2) + '\n');
  writeFileSync(resolve(dir, 'app.contract'), RUST_ELSE_CONTRACT);
  const seed = 'Ok(Answer::Now(shop("seed")))';
  writeFileSync(resolve(dir, 'data/src/lib.rs'), rustElseLib(seed));
  writeFileSync(
    resolve(dir, 'app.test.contract'),
    'test "client route boots with seed"\n  at "/client"\n  hold fetch "http://127.0.0.1:9/"\n  expect text "title" == "client: seed"\n',
  );
  const authored = run(process.execPath, ['exact.mjs', 'test', 'web'], { cwd: dir });
  expect(authored.status, authored.stdout + authored.stderr).toBe(0);
  expect(authored.stdout).toContain('1 passed, 0 failed');

  // The development and the release build: a client route, the root and the 404 page, the module held.
  for (const flags of [[], ['--production']]) {
    const out = resolve(dir, `dist/first-frame${flags.join('')}`), built = build(dir, out, flags);
    expect(built.status, built.stdout + built.stderr).toBe(0);
    await checkRoutesBeforeModuleLoads(out, [
      { path: '/client', status: 200, expectedTitle: 'client: seed' },
      { path: '/', status: 200, expectedTitle: 'home: seed' },
      { path: '/nowhere', status: 404, expectedTitle: 'home: seed' },
    ]);
  }

  // A pure baked `else` row keeps its settled arguments: releasing `app.module.wasm` makes zero duplicate calls
  // to `seedShop` (verified on both `exact.resources` and inside Wasm `self.seed_calls == 0`).
  {
    const out = resolve(dir, 'dist/first-frame');
    const gate = Promise.withResolvers(), fetchGate = Promise.withResolvers();
    const server = createServer((req, res) => {
      if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
        gate.promise.then(() => serveBuildTree(out, req, res));
        return;
      }
      serveBuildTree(out, req, res);
    });
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      let shopRequested;
      const sawShop = new Promise(ok => { shopRequested = ok; });
      await page.route('http://127.0.0.1:9/shop', async route => {
        shopRequested();
        await fetchGate.promise;
        await route.abort();
      });
      await page.goto(`http://127.0.0.1:${server.address().port}/client`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'client: seed', null, { timeout: 10_000 });
      gate.resolve();
      await sawShop;
      expect(await page.locator('[data-testid="title"]').textContent()).toBe('client: seed');
      expect(await page.evaluate(() => exact.resources.find(r => r.name === 'shop#else')?.asks ?? 0)).toBe(0);
      fetchGate.resolve();
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'client: network:0:', null, { timeout: 10_000 });
      expect(errors).toEqual([]);
    } finally {
      gate.resolve();
      fetchGate.resolve();
      await browser.close();
      server.close();
    }
  }

  // Variants of the view over the same module, each built with `--contract`.
  const variant = (name, contract, flags = []) => {
    const path = resolve(dir, `${name}.contract`), out = resolve(dir, `dist/${name}`);
    writeFileSync(path, contract);
    const built = build(dir, out, ['--contract', path, ...flags]);
    expect(built.status, `${name}: ${built.stdout}${built.stderr}`).toBe(0);
    return out;
  };

  // Multi-route `(args, value)` retention for both root (`station(top(nav).name, loc)`) and child (`Shelf(name=e.name)`)
  // resources: direct `/client` launch shows Mountain View (42), `/` shows San Francisco (7), and an unbaked dynamic
  // route `/item/99` shows its placeholder instead of `/`’s answer while Wasm is held.
  const multiRoute = `shape Shop
  title: string

routes nav
  home "/"
  baked "/baked" render=build
  client "/client"
  item "/item/:id"

component RustElse
  resource loc = locFor(top(nav).name) as shape string
  resource st = station(top(nav).name, loc) as shape string
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          Shelf(name=e.name, station=st)

component Shelf
  props
    name: string
    station: string
  resource shop = shop() as shape Shop else seedShop()
  resource val = valueOf(name) as shape number
  view
    text \`\${name}: \${station} / \${shop.title} (\${val})\` testId="title"
`;
  const multiOut = variant('multi-route', multiRoute);
  await checkRoutesBeforeModuleLoads(multiOut, [
    { path: '/', status: 200, expectedTitle: 'home: San Francisco / seed (7)' },
    { path: '/client', status: 200, expectedTitle: 'client: Mountain View / seed (42)' },
  ]);
  // An unmatched dynamic route (`/item/99`) beside a Rust `else source()` waits for Wasm before mounting,
  // then renders its live fallback while primary network requests stay pending.
  {
    const multiServer = createServer((req, res) => serveBuildTree(multiOut, req, res));
    await new Promise(ok => multiServer.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.route('http://127.0.0.1:9/**', () => {});
      await page.goto(`http://127.0.0.1:${multiServer.address().port}/item/99`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(
        () => document.querySelector('[data-testid="title"]')?.textContent === 'item:  / seed (0)',
        null,
        { timeout: 10_000 },
      );
      expect(errors).toEqual([]);
      await page.close();
    } finally {
      await browser.close();
      multiServer.close();
    }
  }

  // Signed zero (`+0` vs `-0`): `$baked` uses `eq`, so `-0` selects `"negative"` instead of `"positive"`.
  const signedZero = `routes nav
  home "/"
  neg "/neg"

component RustElse
  resource s = signZero(top(nav).name == "neg" ? -0 : 0) as shape string
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text \`\${e.name}: \${s}\` testId="title"
`;
  await checkRoutesBeforeModuleLoads(variant('signed-zero', signedZero), [
    { path: '/', status: 200, expectedTitle: 'home: positive' },
    { path: '/neg', status: 200, expectedTitle: 'neg: negative' },
  ]);

  // Pending conflict across baked routes: `homeOnly()` answers `Now("home-only")` on `/` and `Later` on `/client`
  // with the same arguments; `/client` must show its declared fallback `"fallback"` throughout the pending request.
  const pendingConflict = `shape Shop
  title: string

routes nav
  home "/"
  client "/client"

component RustElse
  resource marker = saveRoute(top(nav).name) as shape string
  resource feed = homeOnly() as shape Shop else empty(title="fallback")
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text marker testId="marker"
          text \`\${e.name}: \${feed.title}\` testId="title"
`;
  await checkRoutesBeforeModuleLoads(variant('pending-conflict', pendingConflict), [
    { path: '/client', status: 200, expectedTitle: 'client: fallback' },
  ]);

  // Single static route `/` beside `/item/:id` preserves argument matching for `routeLabel(top(nav).name)`:
  // direct `/item/42` shows its declared placeholder `"waiting"` instead of `"home"` while Wasm is held.
  const singleStatic = `shape Shop
  title: string

routes nav
  home "/"
  item "/item/:id"

component RustElse
  resource label = routeLabel(top(nav).name) as shape Shop else empty(title="waiting")
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text \`\${e.name}: \${label.title}\` testId="title"
`;
  await checkRoutesBeforeModuleLoads(variant('single-static', singleStatic), [
    { path: '/', status: 200, expectedTitle: 'home: home' },
    { path: '/item/42', status: 200, expectedTitle: 'item: waiting' },
  ]);

  // Multi-locale `else seedLabel(t("label"))`: every supported locale table is baked so both English and French
  // direct `/client` launches boot with Wasm held and show their locale's seed without throwing.
  // Also verify split language tables (`>= 4 KiB` gzipped) with `formatTime(0, 0, "short")`: on an English 24-hour
  // clock launch (`en-GB`) whose formatted pair misses the bake, required Wasm stays outside the 5 s language
  // deadline so holding Wasm past deadline expiry still boots cleanly once Wasm arrives.
  mkdirSync(resolve(dir, 'strings'), { recursive: true });
  writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify({ label: 'Shop' }));
  writeFileSync(resolve(dir, 'strings/fr.json'), JSON.stringify({ label: 'Boutique' }));
  try {
    const locOut = variant(
      'localized-else',
      RUST_ELSE_CONTRACT.replace('else seedShop()', 'else seedLabel(t("label"))'),
    );
    await checkRoutesBeforeModuleLoads(locOut, [
      { path: '/client', status: 200, expectedTitle: 'client: label:Shop', locale: 'en-US' },
      { path: '/client', status: 200, expectedTitle: 'client: label:Boutique', locale: 'fr-FR' },
    ]);

    const padding = createHash('shake256', { outputLength: 12000 }).update('padding').digest('hex');
    writeFileSync(resolve(dir, 'strings/en.json'), JSON.stringify({ label: 'Shop', padding }));
    writeFileSync(resolve(dir, 'strings/fr.json'), JSON.stringify({ label: 'Boutique', padding }));
    const splitOut = variant(
      'localized-split-wait',
      RUST_ELSE_CONTRACT
        .replace('else seedShop()', 'else seedPair(t("label"), formatTime(0, 0, "short"))')
        .replace('testId="title"\n', 'testId="title"\n          text t("padding")\n'),
    );
    expect(existsSync(resolve(splitOut, '.gen/language-assets.js'))).toBe(true);
    expect(readFileSync(resolve(splitOut, '.gen/app.js'), 'utf8')).toContain('export const wait=true;');
    const wasmGate = Promise.withResolvers();
    let wasmRequested;
    const sawWasm = new Promise(ok => { wasmRequested = ok; });
    const splitServer = createServer((req, res) => {
      if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
        wasmRequested();
        wasmGate.promise.then(() => serveBuildTree(splitOut, req, res));
        return;
      }
      serveBuildTree(splitOut, req, res);
    });
    await new Promise(ok => splitServer.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const context = await browser.newContext({ locale: 'en-US-u-hc-h23', timezoneId: 'UTC' });
      const page = await context.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.addInitScript(() => {
        globalThis.exact = { get languageDeadline() { return 0; }, set languageDeadline(_) {} };
      });
      await page.route('http://127.0.0.1:9/shop', () => {});
      await page.goto(`http://127.0.0.1:${splitServer.address().port}/client`, { waitUntil: 'domcontentloaded' });
      await sawWasm;
      // Wait for the already-expired language deadline callback to fire while Wasm is still held.
      await page.waitForFunction(() => globalThis.exact?.languageLaunch?.timedOut === true, null, { timeout: 10_000 });
      expect(errors).toEqual([]);
      expect(await page.locator('[data-testid="title"]').count()).toBe(0);
      wasmGate.resolve();
      await page.waitForFunction(
        () => (document.querySelector('[data-testid="title"]')?.textContent?.length ?? 0) > 0,
        null,
        { timeout: 10_000 },
      );
      expect(await page.locator('[data-testid="title"]').textContent()).toBe('client: Shop:00:00');
      expect(errors).toEqual([]);
      await context.close();
    } finally {
      wasmGate.resolve();
      await browser.close();
      splitServer.close();
    }
  } finally {
    rmSync(resolve(dir, 'strings'), { recursive: true, force: true });
  }

  // One module session preserves deterministic state across `else` sources (1, 2 — matching native bake).
  const stateful = RUST_ELSE_CONTRACT
    .replace('  resource shop = shop() as shape Shop else seedShop()\n', '  resource a = shop() as shape Shop else bumpA()\n  resource b = shop() as shape Shop else bumpB()\n')
    .replace('${shop.title}`', '${a.title},${b.title}`');
  await checkRoutesBeforeModuleLoads(variant('stateful', stateful), [{ path: '/client', status: 200, expectedTitle: 'client: 1,2' }]);

  // Sources named `exact…` that belong to the module, not the runner.
  const named = variant('exact-named', RUST_ELSE_CONTRACT.replace('shop() as shape Shop else seedShop()', 'exactLive() as shape Shop else exactSeed()'), ['--production']);
  expect(existsSync(resolve(named, 'rust/wasm/app.module.wasm'))).toBe(true);
  await checkRoutesBeforeModuleLoads(named, [{ path: '/client', status: 200, expectedTitle: 'client: seed' }]);

  // Module-sticky entropy taint from another source in the same session refuses the `else` row (LLP 1195.000 D2.5).
  const stickyPath = resolve(dir, 'random-beside.contract'), stickyOut = resolve(dir, 'dist/random-beside');
  writeFileSync(stickyPath, RUST_ELSE_CONTRACT.replace('  view\n', '  resource id = randId() as shape string\n  view\n'));
  const stickyBuilt = build(dir, stickyOut, ['--contract', stickyPath]);
  expect(stickyBuilt.status).not.toBe(0);
  expect(stickyBuilt.stderr).toContain('`shop#else`');
  expect(stickyBuilt.stderr).toContain('draws randomness');
  expect(existsSync(stickyOut)).toBe(false);

  // `exactPage().platform` is `web` during the web bake.
  const platform = RUST_ELSE_CONTRACT.replace('component', 'shape Page\n  platform: string\n\ncomponent')
    .replace('  view\n', '  resource page = exactPage() as shape Page\n  resource place = place(page.platform) as shape string\n  view\n')
    .replace('${shop.title}`', '${shop.title} on ${place}`');
  await checkRoutesBeforeModuleLoads(variant('platform', platform), [{ path: '/client', status: 200, expectedTitle: 'client: seed on web' }]);

  // What the module does not answer now is the page's to ask, as without a bake: `Unavailable`, and a row that
  // answers later, whose button is not judged by its type's zero.
  variant('unavailable', RUST_ELSE_CONTRACT.replace('  view\n', '  resource note = note() as shape string\n  view\n').replace('testId="title"\n', 'testId="title"\n          text note testId="note"\n'));
  variant('later-button', 'shape Shop\n  title: string\ncomponent LaterButton\n  state n = 0\n  resource shop = shop() as shape Shop\n  resource items = items() as shape string[]\n  action inc\n    n = n + 1\n  view\n    column\n      button appearance="none" press=inc testId="shop-button"\n        text shop.title\n      button appearance="none" press=inc testId="list-button"\n        for item in items key=item\n          text item\n');

  // First-call-only `seedShop()` (`Now` on first call, `Later` on subsequent calls): each route launch gets a fresh
  // module instance during the build so `/` does not exhaust `/client`'s call count.
  writeFileSync(
    resolve(dir, 'data/src/lib.rs'),
    rustElseLib(
      'if self.seed_calls == 1 { Ok(Answer::Now(shop("first-only"))) } else { Ok(Answer::Later(Request::get("http://127.0.0.1:9/seed-later"))) }',
    ),
  );
  const onceOut = resolve(dir, 'dist/once-seed');
  const onceBuilt = build(dir, onceOut);
  expect(onceBuilt.status, onceBuilt.stdout + onceBuilt.stderr).toBe(0);
  await checkRoutesBeforeModuleLoads(onceOut, [
    { path: '/', status: 200, expectedTitle: 'home: first-only' },
    { path: '/client', status: 200, expectedTitle: 'client: first-only' },
  ]);

  // Ambiguous duplicate-argument `else`: `saveRoute(top(nav).name)` saves route in module state and 0-arg `seedShop()`
  // returns it (`"home"` on `/` vs `"client"` on `/client`). The bake defers the ambiguous `else` row (`wait=true`)
  // instead of baking `"home"` for `/client`, so direct `/client` shows `"client: client"`.
  writeFileSync(resolve(dir, 'data/src/lib.rs'), rustElseLib('Ok(Answer::Now(shop(&self.saved_route)))'));
  const ambContract = resolve(dir, 'ambiguous-else.contract'), ambOut = resolve(dir, 'dist/ambiguous-else');
  writeFileSync(
    ambContract,
    RUST_ELSE_CONTRACT
      .replace(
        '  resource shop = shop() as shape Shop else seedShop()\n',
        '  resource marker = saveRoute(top(nav).name) as shape string\n  resource shop = shop() as shape Shop else seedShop()\n',
      )
      .replace(
        'text `${e.name}: ${shop.title}` testId="title"\n',
        'text marker testId="marker"\n          text `${e.name}: ${shop.title}` testId="title"\n',
      ),
  );
  const ambBuilt = build(dir, ambOut, ['--contract', ambContract]);
  expect(ambBuilt.status, ambBuilt.stdout + ambBuilt.stderr).toBe(0);
  expect(readFileSync(resolve(ambOut, '.gen/app.js'), 'utf8')).toContain('export const wait=true;');
  {
    const ambServer = createServer((req, res) => serveBuildTree(ambOut, req, res));
    await new Promise(ok => ambServer.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      for (const [path, expected] of [['/', 'home: home'], ['/client', 'client: client']]) {
        const page = await browser.newPage(), errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.route('http://127.0.0.1:9/shop', () => {});
        await page.goto(`http://127.0.0.1:${ambServer.address().port}${path}`, { waitUntil: 'domcontentloaded' });
        await page.waitForFunction(
          want => document.querySelector('[data-testid="title"]')?.textContent === want,
          expected,
          { timeout: 10_000 },
        );
        expect(errors, path).toEqual([]);
        await page.close();
      }
    } finally {
      await browser.close();
      ambServer.close();
    }
  }

  // Launch-scoped 0-arg `else` beside an unbaked dynamic route `/item/:id`: `saveRoute(top(nav).name)` saves the
  // route in module state and 0-arg `seedShop()` returns it. `/` boots with Wasm held showing `"home: home"`, while
  // direct `/item/42` waits for Wasm and shows `"item: item"` (never `"home"`).
  const scopedContract = resolve(dir, 'scoped-item-else.contract'), scopedOut = resolve(dir, 'dist/scoped-item-else');
  writeFileSync(
    scopedContract,
    `shape Shop
  title: string

routes nav
  home "/"
  item "/item/:id"

component RustElse
  resource marker = saveRoute(top(nav).name) as shape string
  resource shop = shop() as shape Shop else seedShop()
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text marker testId="marker"
          text \`\${e.name}: \${shop.title}\` testId="title"
`,
  );
  const scopedBuilt = build(dir, scopedOut, ['--contract', scopedContract]);
  expect(scopedBuilt.status, scopedBuilt.stdout + scopedBuilt.stderr).toBe(0);
  await checkRoutesBeforeModuleLoads(scopedOut, [{ path: '/', status: 200, expectedTitle: 'home: home' }]);
  {
    const scopedServer = createServer((req, res) => serveBuildTree(scopedOut, req, res));
    await new Promise(ok => scopedServer.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.route('http://127.0.0.1:9/shop', () => {});
      await page.goto(`http://127.0.0.1:${scopedServer.address().port}/item/42`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(
        () => document.querySelector('[data-testid="title"]')?.textContent === 'item: item',
        null,
        { timeout: 10_000 },
      );
      expect(errors).toEqual([]);
      await page.close();
    } finally {
      await browser.close();
      scopedServer.close();
    }
  }

  // `render=build` evaluates `/story` live (never adopting `/`’s baked launch answer) and leaves `out/app.plan` unbaked.
  const storyContract = resolve(dir, 'story-render.contract'), storyOut = resolve(dir, 'dist/story-render');
  writeFileSync(
    storyContract,
    readFileSync(scopedContract, 'utf8')
      .replace('item "/item/:id"', 'story "/story" render=build')
      .replace('resource shop = shop()', 'resource shop = homeOnly()'),
  );
  const storyBuilt = build(dir, storyOut, ['--contract', storyContract, '--render', 'js']);
  expect(storyBuilt.status, storyBuilt.stdout + storyBuilt.stderr).toBe(0);
  const storyHtml = readFileSync(resolve(storyOut, 'story/index.html'), 'utf8');
  expect(storyHtml).toContain('story: story');
  expect(storyHtml).not.toContain('story: home');
  expect(readFileSync(resolve(storyOut, 'app.plan')).equals(readFileSync(resolve(storyOut, '.gen/app.plan')))).toBe(true);
  expect(existsSync(resolve(storyOut, '.gen/app.baked.plan'))).toBe(true);

  // Persisted state feeding an earlier Rust call keeps a 0-arg `else` row live (`wait=true`) so reloading with
  // persisted `"B"` renders `"B: B"` instead of stale `"A"`.
  const persistContract = resolve(dir, 'persist-live.contract'), persistOut = resolve(dir, 'dist/persist-live');
  writeFileSync(persistContract, `shape Shop
  title: string

component RustElse
  state shopName = "A" persist
  resource marker = saveRoute(shopName) as shape string
  resource shop = shop() as shape Shop else seedShop()
  action pickB
    shopName = "B"
  view
    column
      text marker testId="marker"
      text \`\${marker}: \${shop.title}\` testId="title"
      button "Pick B" press=pickB testId="pick-b"
`);
  const persistBuilt = build(dir, persistOut, ['--contract', persistContract]);
  expect(persistBuilt.status, persistBuilt.stdout + persistBuilt.stderr).toBe(0);
  expect(readFileSync(resolve(persistOut, '.gen/app.js'), 'utf8')).toContain('export const wait=true;');
  {
    const srv = createServer((req, res) => serveBuildTree(persistOut, req, res));
    await new Promise(ok => srv.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.route('http://127.0.0.1:9/shop', () => {});
      await page.goto(`http://127.0.0.1:${srv.address().port}/`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'A: A', null, { timeout: 10_000 });
      await page.click('[data-testid="pick-b"]');
      await page.waitForFunction(() => document.querySelector('[data-testid="marker"]')?.textContent === 'B', null, { timeout: 10_000 });
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'B: B', null, { timeout: 10_000 });
      expect(await page.locator('[data-testid="marker"]').textContent()).toBe('B');
      expect(errors).toEqual([]);
      await page.close();
    } finally {
      await browser.close();
      srv.close();
    }
  }

  // Rust vs browser float mismatch (`sin(24 / 13)`): a required fallback cache miss while Wasm is unready defers
  // mounting cleanly without throwing, then answers with Chromium's actual float once Wasm loads.
  const floatContract = resolve(dir, 'float-miss.contract'), floatOut = resolve(dir, 'dist/float-miss');
  writeFileSync(floatContract, RUST_ELSE_CONTRACT.replace('else seedShop()', 'else seedFloat(sin(24 / 13))'));
  const floatBuilt = build(dir, floatOut, ['--contract', floatContract]);
  expect(floatBuilt.status, floatBuilt.stdout + floatBuilt.stderr).toBe(0);
  const floatEmitted = readFileSync(resolve(floatOut, '.gen/app.js'), 'utf8');
  expect(floatEmitted).toContain('export const wait=false;');
  expect(floatEmitted).toContain('0.9623280528348428');
  {
    const gate = Promise.withResolvers();
    const srv = createServer((req, res) => {
      if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') gate.promise.then(() => serveBuildTree(floatOut, req, res));
      else serveBuildTree(floatOut, req, res);
    });
    await new Promise(ok => srv.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.route('http://127.0.0.1:9/shop', () => {});
      await page.goto(`http://127.0.0.1:${srv.address().port}/client`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(() => Boolean(globalThis.exact?.ready?.then), null, { timeout: 10_000 });
      expect(errors).toEqual([]);
      gate.resolve();
      await page.waitForFunction(
        () => document.querySelector('[data-testid="title"]')?.textContent === 'client: f:0.9623280528348429',
        null,
        { timeout: 10_000 },
      );
      expect(errors).toEqual([]);
      await page.close();
    } finally {
      gate.resolve();
      await browser.close();
      srv.close();
    }
  }

  // A store-reading `else` row shows its empty-store bake before the module loads, then consults the device store
  // once `app.module.wasm` loads and updates both `shop` and the rendered title while the primary request stays open.
  writeFileSync(
    resolve(dir, 'data/src/lib.rs'),
    rustElseLib(
      '{ let tok = store.get("token").unwrap_or("signed-out").to_owned(); self.last_seed = tok.clone(); Ok(Answer::Now(shop(&tok))) }',
      { grants: 'net.fetch http://127.0.0.1:9\\nsecret.keep token\\n' },
    ),
  );
  const storeOut = resolve(dir, 'dist/store-reader');
  const storeBuilt = build(dir, storeOut);
  expect(storeBuilt.status, storeBuilt.stdout + storeBuilt.stderr).toBe(0);
  {
    const gate = Promise.withResolvers(), fetchGate = Promise.withResolvers();
    const server = createServer((req, res) => {
      if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
        gate.promise.then(() => serveBuildTree(storeOut, req, res));
        return;
      }
      serveBuildTree(storeOut, req, res);
    });
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.addInitScript(() => {
        globalThis.__exactSeedStored = (_state, secret) => localStorage.setItem(secret + 'token', 'signed-in');
      });
      let shopRequested, shopRequests = 0;
      const sawShop = new Promise(ok => { shopRequested = ok; });
      await page.route('http://127.0.0.1:9/shop', async route => {
        shopRequests++;
        shopRequested();
        await fetchGate.promise;
        await route.abort();
      });
      await page.goto(`http://127.0.0.1:${server.address().port}/client`, { waitUntil: 'domcontentloaded' });
      // Before Wasm loads: empty-store bake shows immediately.
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'client: signed-out', null, { timeout: 10_000 });
      // Release Wasm while `shop` fetch is held: store-reading `shop#else` re-asks against the device store
      // and propagates `"signed-in"` to `shop` and the displayed title BEFORE the primary request resolves.
      gate.resolve();
      await sawShop;
      await page.waitForFunction(
        () => document.querySelector('[data-testid="title"]')?.textContent === 'client: signed-in',
        null,
        { timeout: 10_000 },
      );
      expect(await page.evaluate(() => exact.resources.find(r => r.name === 'shop#else')?.value?.[0])).toBe('signed-in');
      expect(await page.evaluate(() => exact.resources.find(r => r.name === 'shop')?.value?.[0])).toBe('signed-in');
      expect(await page.evaluate(() => exact.resources.find(r => r.name === 'shop#else')?.asks ?? 0)).toBeGreaterThanOrEqual(1);
      expect(shopRequests).toBe(1);
      fetchGate.resolve();
      await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'client: network:1:signed-in', null, { timeout: 10_000 });
      expect(errors).toEqual([]);
    } finally {
      gate.resolve();
      fetchGate.resolve();
      await browser.close();
      server.close();
    }
  }

  // Multi-route store-reading resource with declared `else` (LLP 1027 D4): `$baked` uses `store-reader.js`'s
  // launch-opened granted-secrets check, so an ungranted localStorage entry still renders `"client:guest"` without
  // logging the unseen-secrets message, while a granted `token` hides the empty-store bake behind `""` and logs it.
  {
    const feedOut = variant(
      'store-reader-multi',
      `routes nav
  home "/"
  client "/client"

component RustElse
  resource feed = loadFeed(top(nav).name) as shape string else empty()
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          text feed testId="feed"
`,
    );
    const gate = Promise.withResolvers();
    const server = createServer((req, res) => {
      if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
        gate.promise.then(() => serveBuildTree(feedOut, req, res));
        return;
      }
      serveBuildTree(feedOut, req, res);
    });
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      for (const [keyName, expectedText, expectUnseen] of [
        ['other', 'client:guest', false],
        ['token', '', true],
      ]) {
        const page = await browser.newPage(), errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.addInitScript(key => {
          globalThis.__exactSeedStored = (_state, secret) => localStorage.setItem(secret + key, 'xyz');
        }, keyName);
        try {
          await page.goto(`http://127.0.0.1:${server.address().port}/client`, { waitUntil: 'domcontentloaded' });
          await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
          expect(await page.locator('[data-testid="feed"]').textContent(), keyName).toBe(expectedText);
          const journal = await page.evaluate(() => exact.journal.join('\n'));
          const unseenLine = 'feed shows its placeholder until its source answers: the store holds secrets its build-time answer did not see';
          expect(journal.includes(unseenLine), `${keyName}: ${journal}`).toBe(expectUnseen);
          expect(errors, keyName).toEqual([]);
        } finally {
          await page.close();
        }
      }
    } finally {
      gate.resolve();
      await browser.close();
      server.close();
    }
  }

  // An `else` that answers `Now` on `/` and `Later` on `/client` via a route-dependent store write refuses the
  // build and names `/client`.
  writeFileSync(
    resolve(dir, 'data/src/lib.rs'),
    rustElseLib(
      'if store.get("route") == Some("client") { Ok(Answer::Later(Request::get("http://127.0.0.1:9/seed"))) } else { Ok(Answer::Now(shop("home-seed"))) }',
      { grants: 'net.fetch http://127.0.0.1:9\\nsecret.keep route\\n' },
    ),
  );
  {
    const routePath = resolve(dir, 'route-later.contract'), routeOut = resolve(dir, 'dist/route-later');
    writeFileSync(
      routePath,
      RUST_ELSE_CONTRACT.replace(
        '  resource shop = shop() as shape Shop else seedShop()\n',
        '  resource marker = writeRoute(top(nav).name) as shape string\n  resource shop = shop() as shape Shop else seedShop()\n',
      ),
    );
    const routeBuilt = build(dir, routeOut, ['--contract', routePath]);
    expect(routeBuilt.status, routeBuilt.stdout + routeBuilt.stderr).not.toBe(0);
    expect(routeBuilt.stderr).toContain('`shop#else`');
    expect(routeBuilt.stderr).toContain('answers later');
    expect(routeBuilt.stderr).toContain('`/client`');
    expect(existsSync(routeOut)).toBe(false);
  }

  // An `else` source that answers later, fails, draws randomness, or reads the clock (`exact_clock.epoch`):
  // refused by name, with nothing written (a dev build keeps the stage the dev loop reads).
  for (const [label, seedBody, extraWord] of [
    ['later', 'Ok(Answer::Later(Request::get("http://127.0.0.1:9/seed")))', 'answers later'],
    ['unavailable', 'Err(DataError::Unavailable("seed missing".into()))', 'seed missing'],
    ['random', '{ let id = exact_data::crypto::random_uuid(store)?; Ok(Answer::Now(shop(&id))) }', 'draws randomness'],
    ['clock', '{ let t = exact_data::time::unix_ms(store); Ok(Answer::Now(shop(&t.to_string()))) }', 'ambient clock'],
    ['ambient-clock', '{ let t = exact_data::time::ambient_unix_ms(); Ok(Answer::Now(shop(&t.to_string()))) }', 'ambient clock'],
  ]) {
    writeFileSync(resolve(dir, 'data/src/lib.rs'), rustElseLib(seedBody));
    const out = resolve(dir, `dist/refused-${label}`), built = build(dir, out);
    expect(built.status, `${label}: ${built.stdout}${built.stderr}`).not.toBe(0);
    const refusal = webBuildFailure(`note: an earlier line\n${built.stderr}`).join('\n');
    for (const said of ['`shop#else`', 'source `seedShop`', extraWord, '`Answer::Now`', '`else empty(…)`']) expect(refusal, label).toContain(said);
    expect(existsSync(out), label).toBe(false);
    if (label === 'later') {
      const dev = resolve(dir, 'dist/refused-dev');
      expect(build(dir, dev, ['--dev']).status).not.toBe(0);
      expect(existsSync(resolve(dev, '.gen/dev-sources.json'))).toBe(true);
    }
  }

  // A module the browser runs and this interpreter cannot (65 MiB of initial memory, over its 64): with no `else`, the
  // build says so and the page asks every row once the module loads; with one, the build fails naming it.
  writeFileSync(resolve(dir, 'data/src/lib.rs'), rustElseLib(seed));
  const wasm = readFileSync(resolve(dir, 'dist/first-frame/rust/wasm/app.module.wasm')), sections = [wasm.subarray(0, 8)];
  for (let i = 8; i < wasm.length;) {
    const start = i, id = wasm[i++];
    let length = 0, shift = 0, byte;
    do { byte = wasm[i++]; length += (byte & 0x7f) * 2 ** shift; shift += 7; } while (byte & 0x80);
    i += length;
    // One memory, 1,040 pages and no maximum.
    sections.push(id === 5 ? Buffer.from([5, 4, 1, 0, 0x90, 0x08]) : wasm.subarray(start, i));
  }
  const data = resolve(dir, 'large-memory');
  mkdirSync(resolve(data, 'rust/wasm'), { recursive: true });
  writeFileSync(resolve(data, 'rust/wasm/app.module.wasm'), Buffer.concat(sections));
  const noElse = resolve(dir, 'no-else.contract'), largeOut = resolve(dir, 'dist/large-memory');
  writeFileSync(noElse, RUST_ELSE_CONTRACT.replace(' else seedShop()', ''));
  const large = build(dir, largeOut, ['--contract', noElse, '--data', data]);
  expect(large.status, large.stdout + large.stderr).toBe(0);
  expect(large.stderr).toContain('warning: the first frame shows none of the Rust module\'s answers');
  const server = createServer((req, res) => serveBuildTree(largeOut, req, res));
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', err => errors.push(err.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/client`, { waitUntil: 'domcontentloaded' });
    await page.waitForFunction(() => document.querySelector('[data-testid="title"]')?.textContent === 'client: network:0:', null, { timeout: 10_000 });
    expect(errors).toEqual([]);
  } finally {
    await browser.close();
    server.close();
  }
  const refusedOut = resolve(dir, 'dist/large-memory-else'), refused = build(dir, refusedOut, ['--data', data]);
  expect(refused.status).not.toBe(0);
  for (const said of ['`shop#else`', 'source `seedShop`', 'the build cannot run the module', '`else empty(…)`']) expect(refused.stderr).toContain(said);
  expect(existsSync(refusedOut)).toBe(false);
}, 600_000);

// Beside app.ts, Rust-owned `else` rows validate through `exact-logic-bake --ts` (launching `exact-js-bake --web-ts`),
// leaving app.ts answers live, propagating shared-store taint, enforcing an interruptible deadline on module init and
// source calls, and refusing Rust `else` sources that answer later or read the clock.
chromeTest('beside app.ts the build validates Rust-owned else rows through the mixed-provider bake', async () => {
  const dir = makeRustApp('rust-mixed');
  const dataToml = resolve(dir, 'data/Cargo.toml');
  writeFileSync(
    dataToml,
    readFileSync(dataToml, 'utf8').replace('[dependencies]', `[dependencies]\nexact-data = { path = ${JSON.stringify(resolve(ROOT, 'data'))} }`),
  );
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  manifest.rust.data.type = manifest.rust.data.type.replace(/::[^:]+$/, '::MixedData');
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest, null, 2) + '\n');
  writeFileSync(resolve(dir, 'app.contract'), `routes nav
  home "/"
  client "/client"

component Mixed
  state ids = ["a"]
  resource label = tsLabel() as shape string
  resource ratio = tsRatio() as shape number else tsSeedRatio()
  derive pct = 100 / ratio
  resource idx = indexLabel(label) as shape string
  resource lit = indexLabel("literal") as shape string
  resource rows = indexLabel(label) for id in ids key=id as shape string
  resource shop = rustLive() as shape string else rustSeed()
  view
    column
      text idx testId="idx"
      text lit testId="lit"
      text \`\${pct}\` testId="pct"
      text \`\${rows.join(",")}\` testId="rows"
      text shop testId="shop"
      Child(label=label)

component Child
  props
    label: string
  resource childIdx = indexLabel(label) as shape string
  view
    text childIdx testId="child-idx"
`);
  const makeAppTs = ({ grants = '', top = '', tsLabelBody = "return 'catalog';", extraSources = '' } = {}) => `import type { TypeScriptAnswer, TypeScriptSources } from './app.contract.d.ts';
export const appId = ${JSON.stringify(manifest.app.id)};
export const grants = ${JSON.stringify(grants)};
${top}
const sources: TypeScriptSources = {
  tsLabel: (_args, store) => { ${tsLabelBody} },
  tsRatio: () => new Promise(() => {}),
  tsSeedRatio: () => 4,
${extraSources}
};
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`;
  writeFileSync(resolve(dir, 'app.ts'), makeAppTs());
  const mixedLib = (seedBody, grants = 'net.fetch http://127.0.0.1:9\\n', { saveArg = false } = {}) => `use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store, Value};
pub const RUST_SOURCES: &[&str] = &["indexLabel", "rustLive", "rustSeed"];
#[derive(Default)]
pub struct MixedData { saved: String }
impl DataSource for MixedData {
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, store: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "indexLabel" => match args.first().and_then(Value::as_str) {
                Some(s) if !s.is_empty() => {
                    ${saveArg ? 'self.saved = s.to_owned();' : ''}
                    Ok(Answer::Now(Value::from(format!("idx:{s}"))))
                }
                _ => Err(DataError::BadArguments("missing label".into())),
            },
            "rustLive" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/live"))),
            "rustSeed" => ${seedBody},
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn parse(&mut self, _store: &mut Store, source: &str, _args: &[Value], _outcome: Outcome) -> Result<Answer, DataError> {
        match source {
            "rustLive" => Ok(Answer::Now(Value::str("rust-network"))),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn grants(&self) -> &str { "${grants}" }
}
`;
  writeFileSync(resolve(dir, 'data/src/lib.rs'), mixedLib('Ok(Answer::Now(Value::str("rust-seed")))'));
  writeFileSync(resolve(dir, 'app.test.contract'), `test "the module's answers, app.ts's and its else"
  hold fetch "http://127.0.0.1:9/"
  expect text "shop" == "rust-seed"
  expect text "lit" == "idx:literal"
  expect text "pct" == "25"
  expect text "idx" == "idx:catalog"
  expect text "child-idx" == "idx:catalog"
  expect text "rows" == "idx:catalog"
`);
  const tested = run(process.execPath, ['exact.mjs', 'test', 'web'], { cwd: dir });
  expect(tested.status, tested.stdout + tested.stderr).toBe(0);
  expect(tested.stdout).toContain('1 passed, 0 failed');
  const out = resolve(dir, 'dist/valid'), built = build(dir, out, ['--production']);
  expect(built.status, built.stdout + built.stderr).toBe(0);
  // Temporary mixed TS bundle is staged outside `.gen/*.js` and removed after bake (never gated as host code).
  expect(existsSync(resolve(out, '.gen/mixed-ts.js'))).toBe(false);
  expect(existsSync(resolve(out, '.gen/typescript/__exact_mixed_ts.js'))).toBe(false);
  // Mixed Rust `else` rows validate at build and run live against the loaded Wasm provider at launch.
  const emitted = readFileSync(resolve(out, '.gen/app.js'), 'utf8');
  expect(emitted).toContain('export const wait=true;');
  expect(emitted).not.toContain('"rust-seed"');
  expect(emitted).not.toContain('"catalog"');
  expect(emitted).not.toContain('"idx:catalog"');
  const gate = Promise.withResolvers();
  const server = createServer((req, res) => {
    if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') gate.promise.then(() => serveBuildTree(out, req, res));
    else serveBuildTree(out, req, res);
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', err => errors.push(err.message));
    await page.addInitScript(() => new MutationObserver((_, observer) => {
      const shop = document.querySelector('[data-testid="shop"]');
      if (shop) { globalThis.firstShop = shop.textContent; observer.disconnect(); }
    }).observe(document, { childList: true, subtree: true, characterData: true }));
    await page.goto(`http://127.0.0.1:${server.address().port}/client`, { waitUntil: 'domcontentloaded' });
    gate.resolve();
    await page.waitForFunction(() => globalThis.firstShop !== undefined, null, { timeout: 10_000 });
    expect(await page.evaluate(() => globalThis.firstShop)).toBe('rust-seed');
    expect(errors).toEqual([]);
  } finally {
    gate.resolve();
    await browser.close();
    server.close();
  }

  // Store-writing Rust `else` beside `app.ts` stays live (`wait=true`, unbaked) so its granted store write runs
  // at boot and a downstream TS reader observes `"ready"` instead of `"missing"`.
  {
    const contractPath = resolve(dir, 'app.contract'), origContract = readFileSync(contractPath, 'utf8');
    try {
      writeFileSync(contractPath, `component Mixed
  resource shop = rustLive() as shape string else rustSeed()
  resource cat = tsCatalog() as shape string
  view
    column
      text shop testId="shop"
      text cat testId="cat"
`);
      writeFileSync(resolve(dir, 'app.ts'), `import type { TypeScriptAnswer, TypeScriptSources } from './app.contract.d.ts';
export const appId = ${JSON.stringify(manifest.app.id)};
export const grants = 'secret.keep catalog\\n';
const sources: TypeScriptSources = {
  tsCatalog: (_args, store) => store.get('catalog') ?? 'missing',
};
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`);
      writeFileSync(
        resolve(dir, 'data/src/lib.rs'),
        mixedLib('{ let _ = store.set("catalog", "ready"); Ok(Answer::Now(Value::str("rust-seed"))) }', 'net.fetch http://127.0.0.1:9\\nsecret.keep catalog\\n'),
      );
      const swOut = resolve(dir, 'dist/store-write-else'), swBuilt = build(dir, swOut, ['--production']);
      expect(swBuilt.status, swBuilt.stdout + swBuilt.stderr).toBe(0);
      const swJs = readFileSync(resolve(swOut, '.gen/app.js'), 'utf8');
      expect(swJs).toContain('export const wait=true;');
      expect(swJs).not.toContain('"rust-seed"');
      const srv = createServer((req, res) => serveBuildTree(swOut, req, res));
      await new Promise(ok => srv.listen(0, '127.0.0.1', ok));
      const browser = await suiteBrowser();
      try {
        const page = await browser.newPage(), errors = [];
        page.on('pageerror', err => errors.push(err.message));
        await page.route('http://127.0.0.1:9/live', () => {});
        await page.goto(`http://127.0.0.1:${srv.address().port}/`, { waitUntil: 'domcontentloaded' });
        await page.waitForFunction(
          () => document.querySelector('[data-testid="shop"]')?.textContent === 'rust-seed'
            && document.querySelector('[data-testid="cat"]')?.textContent === 'ready',
          null,
          { timeout: 10_000 },
        );
        expect(errors).toEqual([]);
        await page.close();
      } finally {
        await browser.close();
        srv.close();
      }
    } finally {
      writeFileSync(contractPath, origContract);
    }
  }

  // A store-reading TS resource feeding a Rust call keeps a 0-arg Rust `else` live so a launch with persisted
  // `agent="member"` sees `"member"` rather than the empty-store bake `"guest"`.
  {
    writeFileSync(resolve(dir, 'app.ts'), makeAppTs({
      grants: 'secret.keep agent\n',
      tsLabelBody: "return store.get('agent') ?? 'guest';",
    }));
    writeFileSync(
      resolve(dir, 'data/src/lib.rs'),
      mixedLib('Ok(Answer::Now(Value::from(self.saved.clone())))', 'net.fetch http://127.0.0.1:9\\n', { saveArg: true }),
    );
    const liveOut = resolve(dir, 'dist/mixed-store-live'), liveBuilt = build(dir, liveOut, ['--production']);
    expect(liveBuilt.status, liveBuilt.stdout + liveBuilt.stderr).toBe(0);
    expect(readFileSync(resolve(liveOut, '.gen/app.js'), 'utf8')).toContain('export const wait=true;');
    const srv = createServer((req, res) => serveBuildTree(liveOut, req, res));
    await new Promise(ok => srv.listen(0, '127.0.0.1', ok));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', err => errors.push(err.message));
      await page.addInitScript(() => localStorage.setItem('exact.secret.agent', 'member'));
      await page.route('http://127.0.0.1:9/live', () => {});
      await page.goto(`http://127.0.0.1:${srv.address().port}/client`, { waitUntil: 'domcontentloaded' });
      await page.waitForFunction(() => document.querySelector('[data-testid="shop"]')?.textContent === 'member', null, { timeout: 10_000 });
      expect(errors).toEqual([]);
      await page.close();
    } finally {
      await browser.close();
      srv.close();
    }
  }

  // An unrelated TypeScript source or module initializer that loops synchronously is interrupted by the
  // web-bake deadline and names the operation instead of hanging the build.
  for (const [label, opts, opName] of [
    ['ts-source-loop', { tsLabelBody: 'while (true) {}' }, 'source `tsLabel`'],
    ['ts-init-loop', { top: 'let spin = 0; while (spin >= 0) { spin = (spin + 1) & 1; }', tsLabelBody: 'return String(spin);' }, 'module initialization'],
  ]) {
    writeFileSync(resolve(dir, 'app.ts'), makeAppTs(opts));
    const loopOut = resolve(dir, `dist/refused-${label}`), loopBuilt = build(dir, loopOut);
    expect(loopBuilt.status, `${label}: ${loopBuilt.stdout}${loopBuilt.stderr}`).not.toBe(0);
    expect(loopBuilt.stderr, label).toContain(opName);
    expect(loopBuilt.stderr, label).toContain('web-bake deadline');
    expect(existsSync(loopOut), label).toBe(false);
  }

  // Shared-store taint propagation: a TS source writing a randomness- or clock-tainted value to a shared
  // `secret.keep` key refuses the Rust `else` source that reads it.
  writeFileSync(
    resolve(dir, 'data/src/lib.rs'),
    mixedLib(
      'Ok(Answer::Now(Value::from(store.get("shared").unwrap_or("fallback").to_owned())))',
      'net.fetch http://127.0.0.1:9\\nsecret.keep shared\\n',
    ),
  );
  for (const [label, tsLabelBody, word] of [
    ['shared-entropy', "store.set('shared', crypto.randomUUID()); return 'catalog';", 'draws randomness'],
    ['shared-clock', "store.set('shared', String(Date.now())); return 'catalog';", 'ambient clock'],
  ]) {
    writeFileSync(resolve(dir, 'app.ts'), makeAppTs({ grants: 'secret.keep shared\n', tsLabelBody }));
    const taintOut = resolve(dir, `dist/refused-${label}`), taintBuilt = build(dir, taintOut);
    expect(taintBuilt.status, `${label}: ${taintBuilt.stdout}${taintBuilt.stderr}`).not.toBe(0);
    for (const said of ['`shop#else`', 'source `rustSeed`', word, '`Answer::Now`', '`else empty(…)`']) {
      expect(taintBuilt.stderr, label).toContain(said);
    }
    expect(existsSync(taintOut), label).toBe(false);
  }
  // Equal-value tainted overwrite across two separate TS calls: `tsInit` writes `'0'` cleanly so `shared` is
  // already `'0'` before `tsLabel` overwrites it with `String(Date.now())` (also `'0'` at build) -> still refused!
  {
    const contractPath = resolve(dir, 'app.contract'), origContract = readFileSync(contractPath, 'utf8');
    try {
      writeFileSync(contractPath, `routes nav
  home "/"
  client "/client"

component Mixed
  resource init = tsInit() as shape string
  resource label = tsLabel() as shape string
  resource ratio = tsRatio() as shape number else tsSeedRatio()
  resource lit = indexLabel("literal") as shape string
  resource shop = rustLive() as shape string else rustSeed()
  view
    column
      text init
      text label
      text \`\${ratio}\`
      text lit
      text shop
`);
      writeFileSync(resolve(dir, 'app.ts'), makeAppTs({
        grants: 'secret.keep shared\n',
        extraSources: "  tsInit: (_args, store) => { store.set('shared', '0'); return 'init'; },",
        tsLabelBody: "store.set('shared', String(Date.now())); return 'catalog';",
      }));
      const eqOut = resolve(dir, 'dist/refused-shared-equal-clock'), eqBuilt = build(dir, eqOut);
      expect(eqBuilt.status, eqBuilt.stdout + eqBuilt.stderr).not.toBe(0);
      expect(eqBuilt.stderr).toContain('`shop#else`');
      expect(eqBuilt.stderr).toContain('ambient clock');
      expect(existsSync(eqOut)).toBe(false);
    } finally {
      writeFileSync(contractPath, origContract);
    }
  }

  // Argument-carried clock taint: TS returns a clock-derived string, Rust saves its argument in module state,
  // and `rustSeed()` returns that field -> refused instead of freezing the build-time timestamp.
  writeFileSync(resolve(dir, 'app.ts'), makeAppTs({ tsLabelBody: 'return String(Date.now());' }));
  writeFileSync(
    resolve(dir, 'data/src/lib.rs'),
    mixedLib('Ok(Answer::Now(Value::from(self.saved.clone())))', 'net.fetch http://127.0.0.1:9\\n', { saveArg: true }),
  );
  {
    const argOut = resolve(dir, 'dist/refused-arg-clock'), argBuilt = build(dir, argOut);
    expect(argBuilt.status, argBuilt.stdout + argBuilt.stderr).not.toBe(0);
    expect(argBuilt.stderr).toContain('`shop#else`');
    expect(argBuilt.stderr).toContain('ambient clock');
    expect(existsSync(argOut)).toBe(false);
  }

  // Dynamic `each` member argument taint: TS returns `[String(Date.now())]`, a Rust list member saves its item
  // argument in module state, and `rustSeed()` returns it -> refused across ABI 19 instead of baking `"0"`.
  {
    const contractPath = resolve(dir, 'app.contract'), origContract = readFileSync(contractPath, 'utf8');
    try {
      writeFileSync(contractPath, `routes nav
  home "/"
  client "/client"

component Mixed
  resource ids = tsLabel() as shape string[]
  resource ratio = tsRatio() as shape number else tsSeedRatio()
  resource rows = indexLabel(id) for id in ids key=id as shape string
  resource shop = rustLive() as shape string else rustSeed()
  view
    column
      text \`\${ratio}\`
      text shop
      for r in rows key=r
        text r
`);
      writeFileSync(resolve(dir, 'app.ts'), makeAppTs({ grants: '', tsLabelBody: 'return [String(Date.now())];' }));
      const eachOut = resolve(dir, 'dist/refused-each-clock'), eachBuilt = build(dir, eachOut);
      expect(eachBuilt.status, eachBuilt.stdout + eachBuilt.stderr).not.toBe(0);
      expect(eachBuilt.stderr).toContain('`shop#else`');
      expect(eachBuilt.stderr).toContain('ambient clock');
      expect(existsSync(eachOut)).toBe(false);
    } finally {
      writeFileSync(contractPath, origContract);
    }
  }

  // Per-key store read tracking across ABI 19: Rust grants both `shared` and `profile`,
  // TS writes a timestamp to `shared` without passing it to Rust, and `rustSeed` reads only `profile` -> allowed!
  {
    const contractPath = resolve(dir, 'app.contract'), origContract = readFileSync(contractPath, 'utf8');
    try {
      writeFileSync(contractPath, `routes nav
  home "/"
  client "/client"

component Mixed
  resource label = tsLabel() as shape string
  resource ratio = tsRatio() as shape number else tsSeedRatio()
  resource lit = indexLabel("literal") as shape string
  resource shop = rustLive() as shape string else rustSeed()
  view
    column
      text label
      text \`\${ratio}\`
      text lit
      text shop
`);
      writeFileSync(resolve(dir, 'app.ts'), makeAppTs({
        grants: 'secret.keep shared\n',
        tsLabelBody: "store.set('shared', String(Date.now())); return 'ok';",
      }));
      writeFileSync(
        resolve(dir, 'data/src/lib.rs'),
        mixedLib(
          'Ok(Answer::Now(Value::from(store.get("profile").unwrap_or("clean-profile").to_owned())))',
          'net.fetch http://127.0.0.1:9\\nsecret.keep shared\\nsecret.keep profile\\n',
        ),
      );
      const cleanOut = resolve(dir, 'dist/per-key-clean'), cleanBuilt = build(dir, cleanOut);
      expect(cleanBuilt.status, cleanBuilt.stdout + cleanBuilt.stderr).toBe(0);
      expect(readFileSync(resolve(cleanOut, '.gen/app.js'), 'utf8')).toContain('export const wait=true;');

      // Reading the tainted `shared` key on the same contract (with no tainted args) still refuses.
      writeFileSync(
        resolve(dir, 'data/src/lib.rs'),
        mixedLib(
          'Ok(Answer::Now(Value::from(store.get("shared").unwrap_or("fallback").to_owned())))',
          'net.fetch http://127.0.0.1:9\\nsecret.keep shared\\nsecret.keep profile\\n',
        ),
      );
      const dirtyOut = resolve(dir, 'dist/per-key-dirty'), dirtyBuilt = build(dir, dirtyOut);
      expect(dirtyBuilt.status, dirtyBuilt.stdout + dirtyBuilt.stderr).not.toBe(0);
      expect(dirtyBuilt.stderr).toContain('`shop#else`');
      expect(dirtyBuilt.stderr).toContain('ambient clock');
      expect(existsSync(dirtyOut)).toBe(false);
    } finally {
      writeFileSync(contractPath, origContract);
    }
  }

  // A Rust-owned `else` beside `app.ts` that answers later or reads the clock refuses the build and writes no dist.
  writeFileSync(resolve(dir, 'app.ts'), makeAppTs());
  for (const [label, seedBody, word] of [
    ['later', 'Ok(Answer::Later(Request::get("http://127.0.0.1:9/seed")))', 'answers later'],
    ['clock', '{ let t = exact_data::time::unix_ms(store); Ok(Answer::Now(Value::from(t.to_string()))) }', 'ambient clock'],
  ]) {
    writeFileSync(resolve(dir, 'data/src/lib.rs'), mixedLib(seedBody));
    const badOut = resolve(dir, `dist/refused-${label}`), bad = build(dir, badOut);
    expect(bad.status, `${label}: ${bad.stdout}${bad.stderr}`).not.toBe(0);
    for (const said of ['`shop#else`', 'source `rustSeed`', word, '`Answer::Now`', '`else empty(…)`']) expect(bad.stderr, label).toContain(said);
    expect(existsSync(badOut), label).toBe(false);
  }
}, 420_000);

bunTest('a Rust module puts exact-logic-bake in its web JS build inputs, and exact-logic-bake does not depend on Hermes', () => {
  const baker = name => {
    const app = resolveApp(name);
    return webInputs(app, true, -Infinity, webSourceRoots(app, true)).shared.some(p => p.endsWith('logic/bake/src/main.rs'));
  };
  expect(baker('caltrain')).toBe(true);
  expect(baker('update-lab')).toBe(true);
  expect(baker('realworld')).toBe(false);

  const tree = run('cargo', ['tree', '-p', 'exact-logic-bake', '--prefix', 'none']);
  expect(tree.status, tree.stderr).toBe(0);
  expect(tree.stdout).not.toMatch(/^(exact-js|exact-js-bake|hermes-lean-sys) /m);
});

chromeTest('exact new --rust scaffold passes its two web tests and bakes its greeting into the first frame', async () => {
  const dir = makeRustApp('rust-scaffold');
  const tested = run(process.execPath, ['exact.mjs', 'test', 'web'], { cwd: dir });
  expect(tested.status, tested.stdout + tested.stderr).toBe(0);
  expect(tested.stdout).toContain('2 passed, 0 failed');

  const out = resolve(dir, 'dist');
  const built = run(
    process.execPath,
    ['host/web-js/build.mjs', 'rust-scaffold', '--out', out, '--render', 'none'],
    { env: { ...process.env, EXACT_APP_DIR: dir } },
  );
  expect(built.status, built.stdout + built.stderr).toBe(0);

  const gate = Promise.withResolvers();
  const server = createServer((req, res) => {
    if (new URL(req.url, 'http://127.0.0.1').pathname === '/rust/wasm/app.module.wasm') {
      gate.promise.then(() => serveBuildTree(out, req, res));
      return;
    }
    serveBuildTree(out, req, res);
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', err => errors.push(err.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/`, { waitUntil: 'domcontentloaded' });
    await page.waitForFunction(
      () => document.body.textContent?.includes('Hello from Rust Scaffold.'),
      null,
      { timeout: 10_000 },
    );
    expect(errors).toEqual([]);
  } finally {
    gate.resolve();
    await browser.close();
    server.close();
  }
}, 300_000);

chromeTest('an unresolved else row emits the corrected refusal without changing resources.js', async () => {
  const parent = scratch('exact-ts-else-'), dir = resolve(parent, 'ts-else');
  const created = run(process.execPath, [resolve(ROOT, 'scripts/exact.mjs'), 'new', dir]);
  expect(created.status, created.stdout + created.stderr).toBe(0);
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource shop = shop() as shape string else seedShop()\n  view\n    text shop testId="title"\n');
  const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
  writeFileSync(resolve(dir, 'app.ts'), `import type { TypeScriptAnswer, TypeScriptSources } from './app.contract.d.ts';
export const appId = ${JSON.stringify(manifest.app.id)};
export const grants = '';
const sources: TypeScriptSources = {
  shop: () => new Promise(() => {}),
  seedShop: () => new Promise(() => {}),
};
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`);
  const out = resolve(dir, 'dist'), built = build(dir, out);
  expect(built.status, built.stdout + built.stderr).toBe(0);
  const server = createServer((req, res) => serveBuildTree(out, req, res));
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    const pageError = page.waitForEvent('pageerror', { timeout: 10_000 });
    await page.goto(`http://127.0.0.1:${server.address().port}/`, { waitUntil: 'domcontentloaded' });
    const error = await pageError;
    expect(error.message).toContain('shop#else answers later and has nothing to show; an `else` source must answer now, or use `else empty(…)`');
    expect(error.message).not.toContain('give it an `else`');
  } finally {
    await browser.close();
    server.close();
  }
}, 120_000);
