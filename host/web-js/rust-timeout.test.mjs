import { expect } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { chromium } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const chromeTest = need('chrome', chromium().unavailable);

// Request::timeout and Request::idle_timeout across the Rust module seam on the web JS target
// (LLP 1016 D4, LLP 1016.000 D11, #3606): one built Rust app exercises both the authored test
// driver (the issue's test, virtual `hold fetch` and `answer stream` timeouts counted by
// `expect no failures`, and linked-source refusal words) and real-time timeouts against a
// silent loopback HTTP/SSE/WebSocket peer.
chromeTest('a Rust module honours Request::timeout and Request::idle_timeout on the web JS target', async () => {
  const root = resolve(import.meta.dir, '../..');
  const dir = mkdtempSync(resolve(root, 'target/rust-timeout-test-'));
  const bodies = new Set(), hung = [];
  const sseBody = () => {
    const stream = new ReadableStream({
      start(c) { bodies.add(() => { try { c.close(); } catch {} }); },
    });
    return new Response(stream, {
      headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-store', 'access-control-allow-origin': '*' },
    });
  };
  const peer = Bun.serve({
    hostname: '127.0.0.1', port: 0, idleTimeout: 0,
    fetch(req, server) {
      const path = new URL(req.url).pathname;
      if (path === '/hang') return new Promise(resolve => { hung.push(() => resolve(new Response('late'))); });
      if (path === '/ehush') return sseBody();
      return server.upgrade(req, { data: { path } }) ? undefined : new Response('no', { status: 404 });
    },
    websocket: { message() {} },
  });
  const httpOrigin = `http://127.0.0.1:${peer.port}`, wsOrigin = `ws://127.0.0.1:${peer.port}`;
  let server, browser;
  try {
    mkdirSync(resolve(dir, 'data/src'), { recursive: true });
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'RustTimeout',
      app: { id: 'test.rusttimeout', name: 'RustTimeout' },
      host: { web: {} },
      rust: { data: { crate: 'rust-timeout-data', type: 'rust_timeout_data::RustTimeout' } },
    }));
    writeFileSync(resolve(dir, 'app.contract'), `shape Shop
  title: string

routes nav
  home "/"
  stream "/stream"
  bad "/bad"
  live "/live"

component RustTimeout
  view
    main testId="root"
      match top(nav).name
        case "home"
          HomeView()
        case "stream"
          StreamView()
        case "bad"
          BadView()
        else
          LiveView()

component HomeView
  resource shop = shop() as shape Shop else empty(title="none yet")
  view
    column
      text shop.title testId="title"
      text (match failure(shop) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "no failure" }) testId="failure"

component StreamView
  resource feed = events() as shape string else empty()
  view
    column
      text feed testId="stream"
      text (match failure(feed) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "no failure" }) testId="stream-failure"

component BadView
  resource zero = badZero() as shape string else empty()
  resource over = badOver() as shape string else empty()
  resource onStream = badStream() as shape string else empty()
  resource badStreamUrl = badStreamUrl() as shape string else empty()
  resource onPlain = badIdle() as shape string else empty()
  resource idleZero = badIdleZero() as shape string else empty()
  resource idleOver = badIdleOver() as shape string else empty()
  resource onStorage = badStorage() as shape string else empty()
  resource onCapture = badCapture() as shape string else empty()
  resource onRestore = badRestore() as shape string else empty()
  view
    column
      text zero testId="bad-zero"
      text over testId="bad-over"
      text onStream testId="bad-stream"
      text badStreamUrl testId="bad-stream-url"
      text onPlain testId="bad-idle"
      text idleZero testId="bad-idle-zero"
      text idleOver testId="bad-idle-over"
      text onStorage testId="bad-storage"
      text onCapture testId="bad-capture"
      text onRestore testId="bad-restore"
      text (match failure(zero) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="bad-zero-failure"
      text (match failure(onStream) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="bad-stream-failure"
      text (match failure(onStorage) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="bad-storage-failure"
      text (match failure(onCapture) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="bad-capture-failure"
      text (match failure(onRestore) { case some(f) => \`\${f.code}: \${f.message}\`, case none => "ok" }) testId="bad-restore-failure"

component LiveView
  resource liveFetch = liveFetch() as shape string else empty()
  resource sseHush = liveSse("ehush") as shape string else empty()
  resource wsHush = liveWs("whush") as shape string else empty()
  view
    column
      text liveFetch testId="live-fetch"
      text sseHush testId="sse-hush"
      text wsHush testId="ws-hush"
`);
    writeFileSync(resolve(dir, 'app.test.contract'), `test "a request with a deadline is sent"
  at "/"
  clock data
  expect text "failure" == "no failure"

test "a held request times out on the page's clock"
  hold fetch "http://127.0.0.1:9/"
  at "/"
  clock data
  expect text "title" == "none yet"
  clock +5000
  expect text "title" == "timeout"
  expect text "failure" == "no failure"
  expect no failures

test "a stalling stream times out on the page's clock"
  answer stream "http://127.0.0.1:9/events" with 200
    event "first" after 0
    event "late" after 500
  at "/stream"
  clock data
  expect text "stream" == "first,"
  clock +200
  expect text "stream" == "first,timeout:nothing arrived for 200 ms"
  expect text "stream-failure" == "no failure"
  expect no failures

test "invalid deadlines reach parse as Refused so the source can recover"
  at "/bad"
  clock data
  expect text "bad-zero" == "parsed:refused:a request timeout must be 1 to 3600000 ms"
  expect text "bad-over" == "parsed:refused:a request timeout must be 1 to 3600000 ms"
  expect text "bad-stream" == "parsed:refused:a stream has no timeout"
  expect text "bad-stream-url" == "parsed:refused:a stream has no timeout"
  expect text "bad-idle" == "parsed:refused:only a WebSocket, event or byte stream takes an idle timeout"
  expect text "bad-idle-zero" == "parsed:refused:an idle timeout must be 1 to 3600000 ms"
  expect text "bad-idle-over" == "parsed:refused:an idle timeout must be 1 to 3600000 ms"
  expect text "bad-storage" == "parsed:refused:only HTTP takes a timeout"
  expect text "bad-capture" == "parsed:refused:only HTTP takes a timeout"
  expect text "bad-restore" == "parsed:refused:only HTTP takes a timeout"
  expect text "bad-zero-failure" == "ok"
  expect text "bad-stream-failure" == "ok"
  expect text "bad-storage-failure" == "ok"
  expect text "bad-capture-failure" == "ok"
  expect text "bad-restore-failure" == "ok"
`);
    writeFileSync(resolve(dir, 'data/Cargo.toml'), `[package]
name = "rust-timeout-data"
version.workspace = true
edition.workspace = true
workspace = "../.exact/shells"
[dependencies]
exact-runner.workspace = true
`);
    writeFileSync(resolve(dir, 'data/src/lib.rs'), `use exact_runner::{Answer, DataError, DataSource, FailureKind, Outcome, Request, Store, Value};
use std::collections::HashMap;

#[derive(Default)]
pub struct RustTimeout {
    seen: HashMap<String, String>,
}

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

impl DataSource for RustTimeout {
    fn app_id(&self) -> &str { "test.rusttimeout" }
    fn grants(&self) -> &str {
        "net.fetch http://127.0.0.1:9\\nnet.fetch ${httpOrigin}\\nnet.websocket ${wsOrigin}\\n"
    }
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _store: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "shop" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/shop").timeout(5000))),
            "events" => Ok(Answer::stream(Request::get("http://127.0.0.1:9/events").idle_timeout(200))),
            "badZero" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/shop").timeout(0))),
            "badOver" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/shop").timeout(3_600_001))),
            "badStream" => Ok(Answer::stream(Request::get("http://127.0.0.1:9/events").timeout(500))),
            "badStreamUrl" => Ok(Answer::stream(Request::get("http://[").timeout(5000))),
            "badIdle" => Ok(Answer::Later(Request::get("http://127.0.0.1:9/shop").idle_timeout(500))),
            "badIdleZero" => Ok(Answer::stream(Request::get("http://127.0.0.1:9/events").idle_timeout(0))),
            "badIdleOver" => Ok(Answer::stream(Request::get("http://127.0.0.1:9/events").idle_timeout(3_600_001))),
            "badStorage" => Ok(Answer::Later(Request::storage(b"{}".to_vec()).timeout(500))),
            "badCapture" => Ok(Answer::Later(Request::capture_surface("s").timeout(5000))),
            "badRestore" => Ok(Answer::Later(Request::restore_surface("s", vec![1, 2]).timeout(5000))),
            "liveFetch" => Ok(Answer::Later(Request::get("${httpOrigin}/hang").timeout(350))),
            "liveSse" => {
                let path = args[0].as_str().unwrap_or("");
                Ok(Answer::stream(Request::get(&format!("${httpOrigin}/{path}")).idle_timeout(500)))
            }
            "liveWs" => {
                let path = args[0].as_str().unwrap_or("");
                Ok(Answer::stream(Request::socket(&format!("${wsOrigin}/{path}")).idle_timeout(500)))
            }
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
    fn parse(&mut self, _store: &mut Store, source: &str, args: &[Value], outcome: Outcome) -> Result<Answer, DataError> {
        match source {
            "shop" => {
                let title = match outcome {
                    Outcome::Failed { kind, .. } => kind_name(kind),
                    Outcome::Response(_) => "response",
                    _ => "other",
                };
                Ok(Answer::Now(Value::record(vec![Value::str(title)])))
            }
            "badZero" | "badOver" | "badStream" | "badStreamUrl" | "badIdle" | "badIdleZero"
            | "badIdleOver" | "badStorage" | "badCapture" | "badRestore" => {
                let recovered = match outcome {
                    Outcome::Failed { kind, message } => format!("parsed:{}:{message}", kind_name(kind)),
                    _ => "unexpected".into(),
                };
                Ok(Answer::Now(Value::str(&recovered)))
            }
            "events" | "liveFetch" | "liveSse" | "liveWs" => {
                let key = format!("{source}:{}", args.first().and_then(Value::as_str).unwrap_or(""));
                let log = self.seen.entry(key).or_default();
                match outcome {
                    Outcome::Message(m) => {
                        let part = if m.data.is_empty() { m.event.as_str() } else { m.data.split(' ').next().unwrap_or("") };
                        log.push_str(part);
                        log.push(',');
                    }
                    Outcome::Failed { kind, message } => {
                        log.push_str(&format!("{}:{message}", kind_name(kind)));
                    }
                    Outcome::Closed { code, .. } => log.push_str(&format!("closed:{code}")),
                    Outcome::Response(r) => log.push_str(&format!("http:{}", r.status)),
                    _ => log.push_str("other"),
                }
                Ok(Answer::Now(Value::str(log)))
            }
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
}
`);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn(
      [process.execPath, 'host/web-js/build.mjs', 'rust-timeout', '--out', dist, '--render', 'none'],
      {
        cwd: root,
        env: { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? resolve(root, 'target') },
        stdout: 'pipe',
        stderr: 'pipe',
      },
    );
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });

    server = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      async fetch(req) {
        const path = new URL(req.url).pathname;
        const candidate = resolve(dist, path === '/' ? 'index.html' : path.slice(1));
        const file = Bun.file(candidate);
        if (await file.exists()) return new Response(file);
        return new Response(Bun.file(resolve(dist, 'index.html')));
      },
    });

    // 1. Authored Contract tests: the issue's test, virtual `hold fetch` timeout,
    // virtual `answer stream` idle timeout, and linked-source refusal words.
    const testRun = Bun.spawn(
      [process.execPath, 'scripts/agent.mjs', 'web', '--url', server.url.href, '--test', resolve(dir, 'app.test.contract')],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist }, stdout: 'pipe', stderr: 'pipe' },
    );
    const [testStatus, testOut, testErr] = await Promise.all([testRun.exited, new Response(testRun.stdout).text(), new Response(testRun.stderr).text()]);
    expect({ testStatus, testOut, testErr }).toMatchObject({ testStatus: 0 });
    expect(testOut).toContain('4 passed, 0 failed');

    // 2. Real-time timeouts against the live silent loopback peer (reset-on-open/message/comment
    //    is verified deterministically with controlled timers in host/web/http-body.test.mjs).
    browser = await open({ host: 'web', app: dir, url: server.url.href + 'live', webDist: dist });
    const live = s => Object.values(s.instances ?? {})[0] ?? {};
    const until = async (predicate) => {
      const deadline = performance.now() + 15000;
      for (;;) {
        const state = await browser.state();
        if (predicate(state, live(state))) return state;
        if (performance.now() > deadline) {
          throw new Error('live timeout deadline: ' + JSON.stringify(state.instances) + ' ' + JSON.stringify(state.failed));
        }
        await new Promise(r => setTimeout(r, 50));
      }
    };
    const ended = await until((_, r) =>
      r.liveFetch?.startsWith('timeout:') &&
      r.sseHush?.startsWith('timeout:') &&
      r.wsHush?.includes('timeout:')
    );
    expect(live(ended).liveFetch).toBe('timeout:the request timed out after 350 ms');
    expect(live(ended).sseHush).toBe('timeout:nothing arrived for 500 ms');
    expect(live(ended).wsHush).toMatch(/^(?:open,)?timeout:nothing arrived for 500 ms$/);
  } finally {
    hung.forEach(release => release());
    bodies.forEach(end => end());
    await browser?.close?.();
    server?.stop(true);
    peer.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);
