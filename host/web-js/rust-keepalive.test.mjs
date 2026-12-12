import { afterAll, beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { webCompiler } from './module.mjs';
import { stageHostHelpers } from '../web/tests/stand-ins.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const chromeTest = need('chrome', chromium().unavailable);
const root = resolve(import.meta.dir, '../..');

// Request::keepalive across the Rust module seam on the web JS target
// (LLP 1016 D4, LLP 1162, #3606): one built Rust app verifies both through the
// compiled ABI-19 `app.module.wasm` + `rust-data.js`/`admission.js` against
// loopback HTTP and through Chromium (`agent.mjs web --test` + `window.fetch`
// spy) that Request::post_json(...).keepalive() delivers at 65,536 bytes and on
// visibilityState == "hidden", passes keepalive: true to fetch (even with
// .timeout(5000)), and refuses 65,537 bytes / streams / non-HTTP as
// FailureKind::Refused before answer fetch, hold fetch, or transport. A request the
// seam cannot carry crosses as its stand-in, each of which `rust-data.js` reads: it is
// refused in the words a linked source's request gets, deadline rules first.
let fixture;

beforeAll(async () => {
  const dir = mkdtempSync(resolve(root, 'target/rust-keepalive-test-'));
  const received = [];
  const cors = {
    'access-control-allow-origin': '*',
    'access-control-allow-headers': 'content-type',
    'access-control-allow-methods': 'POST, GET, OPTIONS',
  };
  const peer = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(req) {
      if (req.method === 'OPTIONS') return new Response(null, { status: 204, headers: cors });
      const path = new URL(req.url).pathname;
      const body = new Uint8Array(await req.arrayBuffer());
      received.push({ method: req.method, path, len: body.byteLength, text: body.byteLength <= 128 ? new TextDecoder().decode(body) : '' });
      return new Response(`len:${body.byteLength}`, { status: 200, headers: cors });
    },
  });
  const httpOrigin = `http://127.0.0.1:${peer.port}`;
  try {
    mkdirSync(resolve(dir, 'data/src'), { recursive: true });
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'RustKeepalive',
      app: { id: 'test.rustkeepalive', name: 'RustKeepalive' },
      host: { web: {} },
      rust: { data: { crate: 'rust-keepalive-data', type: 'rust_keepalive_data::RustKeepalive' } },
    }));
    writeFileSync(resolve(dir, 'app.contract'), `shape Page
  visibilityState: string

routes nav
  home "/"
  bad "/bad"

component RustKeepalive
  view
    main testId="root"
      match top(nav).name
        case "home"
          HomeView()
        else
          BadView()

component HomeView
  resource page = exactPage() as shape Page
  resource exact64k = exact64k() as shape string else empty()
  resource beacon = beacon() when page.visibilityState == "hidden" as shape string else empty()
  view
    column
      text exact64k testId="exact64k"
      text beacon testId="beacon"
      text (match failure(beacon) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "no failure" }) testId="beacon-failure"

component BadView
  resource over = over64k() as shape string else empty()
  resource overHeld = overHeld() as shape string else empty()
  resource badStream = badStream() as shape string else empty()
  resource badStorage = badStorage() as shape string else empty()
  resource badCapture = badCapture() as shape string else empty()
  resource badBodyFrom = badBodyFrom() as shape string else empty()
  view
    column
      text over testId="over"
      text overHeld testId="over-held"
      text badStream testId="bad-stream"
      text badStorage testId="bad-storage"
      text badCapture testId="bad-capture"
      text badBodyFrom testId="bad-body-from"
      text (match failure(over) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="over-failure"
`);
    writeFileSync(resolve(dir, 'app.test.contract'), `test "keepalive POST delivers at 64 KiB and on visibilityState hidden"
  at "/"
  clock data
  expect text "exact64k" == "http:200:len:65536"
  expect text "beacon" == ""
  prefer visibility-state hidden
  clock data
  expect text "beacon" == "http:200:len:18"
  expect text "beacon-failure" == "no failure"
  expect no failures

test "invalid keepalive reaches parse as Refused before answer fetch, hold fetch, or server"
  answer fetch "${httpOrigin}/over" with 200 "should-not-answer"
  hold fetch "${httpOrigin}/over-held"
  at "/bad"
  clock data
  expect text "over" == "parsed:refused:keepalive: request body exceeds 64 KiB"
  expect text "over-held" == "parsed:refused:keepalive: request body exceeds 64 KiB"
  expect text "bad-stream" == "parsed:refused:keepalive: a stream cannot use keepalive"
  expect text "bad-storage" == "parsed:refused:keepalive: only HTTP takes keepalive"
  expect text "bad-capture" == "parsed:refused:keepalive: only HTTP takes keepalive"
  expect text "bad-body-from" == "parsed:refused:keepalive: cannot be combined with exactBodyFrom"
  expect text "over-failure" == "ok"
`);
    writeFileSync(resolve(dir, 'data/Cargo.toml'), `[package]
name = "rust-keepalive-data"
version.workspace = true
edition.workspace = true
workspace = "../.exact/shells"
[dependencies]
exact-runner.workspace = true
`);
    writeFileSync(resolve(dir, 'data/src/lib.rs'), `use exact_runner::{Answer, DataError, DataSource, FailureKind, Outcome, Request, Store, Value, MAX_KEEPALIVE_BYTES};

#[derive(Default)]
pub struct RustKeepalive;

struct Work;
impl exact_runner::HostWork for Work {}

fn kind_name(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::Timeout => "timeout",
        FailureKind::Network => "network",
        FailureKind::Refused => "refused",
        FailureKind::Aborted => "aborted",
        FailureKind::Unsupported => "unsupported",
        FailureKind::NotFound => "not-found",
    }
}

impl DataSource for RustKeepalive {
    fn app_id(&self) -> &str { "test.rustkeepalive" }
    fn grants(&self) -> &str { "net.fetch ${httpOrigin}\\n" }
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _store: &mut Store, source: &str, _args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "exact64k" => {
                let mut req = Request::post_json("${httpOrigin}/exact64k", "");
                req.body = vec![b'a'; MAX_KEEPALIVE_BYTES];
                Ok(Answer::Later(req.keepalive().timeout(5000)))
            }
            "beacon" => Ok(Answer::Later(
                Request::post_json("${httpOrigin}/beacon", r#"{"event":"hidden"}"#)
                    .keepalive()
                    .timeout(5000),
            )),
            "over64k" => {
                let mut req = Request::post_json("${httpOrigin}/over", "");
                req.body = vec![b'a'; MAX_KEEPALIVE_BYTES + 1];
                Ok(Answer::Later(req.keepalive()))
            }
            "overHeld" => {
                let mut req = Request::post_json("${httpOrigin}/over-held", "");
                req.body = vec![b'a'; MAX_KEEPALIVE_BYTES + 1];
                Ok(Answer::Later(req.keepalive()))
            }
            "badStream" => Ok(Answer::stream(Request::get("${httpOrigin}/events").keepalive())),
            "badStorage" => Ok(Answer::Later(Request::storage(b"{}".to_vec()).keepalive())),
            "badCapture" => Ok(Answer::Later(Request::capture_surface("s").keepalive())),
            "badBodyFrom" => Ok(Answer::Later(
                Request::post_json("${httpOrigin}/batch", "").body_from("app:/batch").keepalive(),
            )),
            // Kinds the seam cannot carry, with a deadline: refused in a linked source's words, deadline rules first.
            "timedStreamOpen" => Ok(Answer::stream(
                Request::get("${httpOrigin}/events").stream_open().timeout(5000).keepalive(),
            )),
            "idleStreamOpen" => Ok(Answer::stream(
                Request::get("${httpOrigin}/events").stream_open().idle_timeout(5000).keepalive(),
            )),
            "idleUpload" => Ok(Answer::stream(
                Request::post_json("${httpOrigin}/upload", "x").upload_progress().idle_timeout(5000).keepalive(),
            )),
            "timedWork" => Ok(Answer::Later(Request::continuation::<Work>(1).timeout(5000).keepalive())),
            "idleZero" => Ok(Answer::stream(
                Request::get("${httpOrigin}/events").stream_open().idle_timeout(0).keepalive(),
            )),
            "timedZero" => Ok(Answer::Later(
                Request::post_json("${httpOrigin}/batch", "").body_from("app:/batch").timeout(0).keepalive(),
            )),
            "work" => Ok(Answer::Later(Request::continuation::<Work>(1).keepalive())),
            "bodyTo" => Ok(Answer::Later(Request::get("${httpOrigin}/batch").body_to("app:/batch").keepalive())),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn parse(&mut self, _store: &mut Store, source: &str, _args: &[Value], outcome: Outcome) -> Result<Answer, DataError> {
        let text = match outcome {
            Outcome::Response(r) => format!("http:{}:{}", r.status, String::from_utf8_lossy(&r.body)),
            Outcome::Failed { kind, message } => format!("parsed:{}:{message}", kind_name(kind)),
            _ => format!("unexpected:{source}"),
        };
        Ok(Answer::Now(Value::str(&text)))
    }
}
`);

    const dist = resolve(dir, 'dist');
    const build = Bun.spawn(
      [process.execPath, 'host/web-js/build.mjs', 'rust-keepalive', '--out', dist, '--render', 'none'],
      {
        cwd: root,
        env: { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? resolve(root, 'target') },
        stdout: 'pipe',
        stderr: 'pipe',
      },
    );
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });

    const server = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      async fetch(req) {
        const path = new URL(req.url).pathname;
        const candidate = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
        const file = Bun.file(candidate);
        if (await file.exists()) return new Response(file);
        return new Response(Bun.file(resolve(dist, 'index.html')));
      },
    });
    fixture = { dir, dist, peer, server, httpOrigin, received };
  } catch (error) {
    peer.stop(true);
    rmSync(dir, { recursive: true, force: true });
    throw error;
  }
}, 240_000);

afterAll(() => {
  fixture?.server?.stop(true);
  fixture?.peer?.stop(true);
  if (fixture?.dir) rmSync(fixture.dir, { recursive: true, force: true });
});

test('a compiled ABI-20 Rust module executes keepalive across rust-data.js and admission.js', async () => {
  const { dist, httpOrigin, received } = fixture;
  received.length = 0;
  const stage = mkdtempSync(resolve(root, 'target/rust-keepalive-stage-'));
  const savedFetch = globalThis.fetch, seen = [];
  const normalizeGrants = spec => {
    const { cmd, pre, env: toolEnv } = webCompiler();
    const input = resolve(stage, 'grants.txt');
    writeFileSync(input, spec);
    const out = spawnSync(cmd, [...pre, 'normalize-grants', input], { env: toolEnv, cwd: root, encoding: 'utf8' });
    if (out.status !== 0) throw new Error(out.stderr || 'normalize-grants failed');
    return JSON.parse(out.stdout);
  };
  const grantSet = normalizeGrants(`net.fetch ${httpOrigin}\n`), emptyGrants = normalizeGrants('');
  for (const name of ['rust-data.js', 'admission.js', 'held.js', 'rt-link.js']) {
    const source = readFileSync(resolve(root, 'host/web-js', name), 'utf8').replace(/'\.\.\/web\/([a-z-]+\.js)'/g, "'./$1'");
    writeFileSync(resolve(stage, name), source);
  }
  stageHostHelpers(stage);
  for (const name of ['http-body.js', 'grant-admission.js', 'faults.js', 'navigation.js', 'address-space.js'])
    writeFileSync(resolve(stage, name), hostFixtureFile(resolve(root, 'host/web', name)));
  writeFileSync(resolve(stage, 'admission-data.js'),
    `import {createGrantSet} from './admission.js';export const rustGrantSet=createGrantSet(${JSON.stringify(grantSet)}),tsGrantSet=createGrantSet(${JSON.stringify(emptyGrants)});\n`);
  writeFileSync(resolve(stage, 'rt-link.js'), 'export const rt = { clock: { now: 0 }, journal: [] };\n');
  globalThis.fetch = (input, init) => {
    const url = typeof input === 'string' ? input : input?.url ?? '';
    seen.push({ url, keepalive: init?.keepalive !== undefined ? Boolean(init.keepalive) : Boolean(input?.keepalive) });
    return savedFetch(input, init);
  };
  try {
    const { install } = await import(`${pathToFileURL(resolve(stage, 'rust-data.js')).href}?ka=${Date.now()}`);
    const { faultOp } = await import(`${pathToFileURL(resolve(stage, 'faults.js')).href}?ka=${Date.now()}`);
    const loadAsset = async p => {
      const file = p === './app.bind.plan'
        ? resolve(dist, readdirSync(dist).find(n => /^app\.bind.*\.plan$/.test(n)))
        : resolve(dist, p.slice(2));
      const b = readFileSync(file);
      return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);
    };
    const data = { q: [], appId: 'test.rustkeepalive' };
    const sources = Object.fromEntries(['exact64k', 'beacon', 'over64k', 'overHeld', 'badStream', 'badStorage', 'badCapture', 'badBodyFrom',
      'timedStreamOpen', 'idleStreamOpen', 'idleUpload', 'timedWork', 'idleZero', 'timedZero', 'work', 'bodyTo'].map(s => [s, '|s']));
    await install(data, sources, loadAsset);
    expect(data.logic.exports.exact_logic_abi()).toBe(20);

    const store = { map: new Map(), set() {} };
    const run = async (name) => {
      const { req } = data.answer(name, [], store);
      req.origin = 'app';
      const outcome = await data.fetch(req, () => {}, new AbortController());
      return { req, outcome, parsed: data.parse(name, [], outcome, store, req).v };
    };

    const ok64k = await run('exact64k');
    expect(ok64k.req).toMatchObject({ keepalive: true, timeoutMs: 5000 });
    expect(ok64k.parsed).toBe('http:200:len:65536');

    const beacon = await run('beacon');
    expect(beacon.req).toMatchObject({ keepalive: true, timeoutMs: 5000 });
    expect(beacon.parsed).toBe('http:200:len:18');

    expect(seen).toEqual([
      { url: `${httpOrigin}/exact64k`, keepalive: true },
      { url: `${httpOrigin}/beacon`, keepalive: true },
    ]);
    expect(received).toEqual([
      { method: 'POST', path: '/exact64k', len: 65536, text: '' },
      { method: 'POST', path: '/beacon', len: 18, text: '{"event":"hidden"}' },
    ]);

    // Arm answer fetch + hold fetch, then confirm invalid keepalive requests refuse before fixtures or transport.
    expect(faultOp({ answer: `${httpOrigin}/over`, response: { status: 200, headers: {}, body: 'should-not-answer' } }).error).toBeUndefined();
    expect(faultOp({ hold: `${httpOrigin}/over-held` }).error).toBeUndefined();
    for (const [name, why] of [
      ['over64k', 'keepalive: request body exceeds 64 KiB'],
      ['overHeld', 'keepalive: request body exceeds 64 KiB'],
      ['badStream', 'keepalive: a stream cannot use keepalive'],
      ['badStorage', 'keepalive: only HTTP takes keepalive'],
      ['badCapture', 'keepalive: only HTTP takes keepalive'],
      ['badBodyFrom', 'keepalive: cannot be combined with exactBodyFrom'],
      ['timedStreamOpen', 'a stream has no timeout'],
      ['idleStreamOpen', 'keepalive: a stream cannot use keepalive'],
      ['idleUpload', 'only a WebSocket, event or byte stream takes an idle timeout'],
      ['timedWork', 'only HTTP takes a timeout'],
      ['idleZero', 'an idle timeout must be 1 to 3600000 ms'],
      ['timedZero', 'a request timeout must be 1 to 3600000 ms'],
      ['work', 'keepalive: only HTTP takes keepalive'],
      ['bodyTo', 'keepalive: cannot be combined with exactBodyTo'],
    ]) {
      const res = await run(name);
      expect(res.outcome).toMatchObject({ failed: 2, message: why });
      expect(res.parsed).toBe(`parsed:refused:${why}`);
    }
    expect(received.filter(r => r.path === '/over' || r.path === '/over-held')).toEqual([]);
    expect(seen.length).toBe(2);
    faultOp({ clear: true });
  } finally {
    globalThis.fetch = savedFetch;
    rmSync(stage, { recursive: true, force: true });
  }
}, 60_000);

chromeTest('a Rust module honours Request::keepalive on the web JS target', async () => {
  const { dir, dist, server, httpOrigin, received } = fixture;
  received.length = 0;
  let page;
  try {
    // 1. Authored Contract tests: hidden-page keepalive beacon, 64 KiB boundary, and Refused before fixtures/server.
    const testRun = Bun.spawn(
      [process.execPath, 'scripts/agent.mjs', 'web', '--url', server.url.href, '--test', resolve(dir, 'app.test.contract')],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist }, stdout: 'pipe', stderr: 'pipe' },
    );
    const [testStatus, testOut, testErr] = await Promise.all([testRun.exited, new Response(testRun.stdout).text(), new Response(testRun.stderr).text()]);
    expect({ testStatus, testOut, testErr }).toMatchObject({ testStatus: 0 });
    expect(testOut).toContain('2 passed, 0 failed');
    expect(received.filter(r => r.path === '/exact64k')).toEqual([{ method: 'POST', path: '/exact64k', len: 65536, text: '' }]);
    expect(received.filter(r => r.path === '/beacon')).toEqual([{ method: 'POST', path: '/beacon', len: 18, text: '{"event":"hidden"}' }]);
    expect(received.filter(r => r.path === '/over' || r.path === '/over-held')).toEqual([]);

    // 2. Real Chromium fetch spy: verify keepalive: true actually reaches window.fetch even when combined with timeout(5000).
    const browser = await suiteBrowser();
    page = await browser.newPage();
    await page.addInitScript(() => {
      const orig = window.fetch.bind(window);
      window.__seenKeepalive = [];
      window.fetch = (input, init) => {
        const url = typeof input === 'string' ? input : input?.url ?? '';
        const keepalive = init?.keepalive !== undefined ? Boolean(init.keepalive) : Boolean(input?.keepalive);
        if (url.includes('/exact64k')) window.__seenKeepalive.push({ url, keepalive });
        return orig(input, init);
      };
    });
    await page.goto(server.url.href, { waitUntil: 'domcontentloaded' });
    await page.waitForFunction(() => document.body?.textContent?.includes('http:200:len:65536'), null, { timeout: 15000 });
    const seen = await page.evaluate(() => window.__seenKeepalive);
    expect(seen).toEqual([{ url: `${httpOrigin}/exact64k`, keepalive: true }]);
  } finally {
    await page?.close?.();
  }
}, 180_000);
