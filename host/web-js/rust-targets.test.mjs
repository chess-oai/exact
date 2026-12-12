import { beforeAll, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { basename, resolve } from 'node:path';
import { chromium, suiteBrowser } from '../../scripts/agent-launch.mjs';
import { patchLines } from '../../scripts/app.mjs';
import { need } from '../../scripts/coverage.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const chromeTest = need('chrome', chromium().unavailable);

const root = resolve(import.meta.dir, '../..');
const fixture = resolve(root, 'target/logic-target-fixture');
let grants;
beforeAll(() => {
  // The same source and calls run in process, through wasmi and in a native library.
  // Its source is logic/tests/fixtures/targets.rs.
  const built = spawnSync('cargo', ['test', '--offline', '-p', 'exact-logic',
    '--', '--ignored', 'target_aware_calls_survive_wasm_and_native_modules', 'call_ids_survive_wasm_and_native_modules'],
  { cwd: root, encoding: 'utf8', timeout: 180_000 });
  expect(built.status, built.stdout + built.stderr).toBe(0);
  const input = resolve(fixture, 'grants.txt');
  writeFileSync(input, 'net.fetch local-network development');
  const { cmd, pre, env: toolEnv } = webCompiler();
  if (cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const normalized = spawnSync(cmd, [...pre, 'normalize-grants', input], { env: toolEnv, cwd: root, encoding: 'utf8' });
  expect(normalized.status, normalized.stderr).toBe(0);
  grants = JSON.parse(normalized.stdout);
}, 180_000);

test('Rust module targets survive concurrent resources, mutations and parallel sends in Chrome', async () => {
  let replies = [], waveSize = 6;
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    // Complete each wave backwards; every target asks for a second HTTP reply.
    if (path === '/reply') return new Promise(done => {
      replies.push(done);
      if (replies.length === waveSize) {
        const wave = replies; replies = [];
        for (const reply of wave.reverse()) reply(new Response('reply'));
      }
    });
    if (path === '/') return new Response('<div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    if (path.endsWith('/names.js')) return new Response('export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (path.endsWith('/admission-data.js')) return new Response(
      "import {createGrantSet} from './admission.js';export const rustGrantSet=createGrantSet(" + JSON.stringify(grants) + "),tsGrantSet=rustGrantSet;",
      { headers: { 'content-type': 'text/javascript' } });
    if (path.endsWith('/app.bind.plan')) return new Response(Bun.file(resolve(fixture, 'app.bind.plan')));
    if (path.endsWith('/rust/wasm/app.module.wasm')) return new Response(Bun.file(
      resolve(fixture, 'target/wasm32-unknown-unknown/debug/logic_target_fixture.wasm')));
    const local = resolve(root, '.' + path);
    const file = existsSync(local) ? local : resolve(root, 'host/web', basename(path));
    return new Response(hostFixtureFile(file), { headers: { 'content-type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.evaluate(async () => {
      const rt = await import('/host/web-js/rt.js');
      const { resEach } = await import('/host/web-js/each.js');
      const { install } = await import('/host/web-js/rust-data.js');
      await install(rt.data, { read: 's|s', prefetch: 's|s' });
      const args = [location.origin + '/reply'], landed = [], shown = [], members = rt.sig([1, 2]);
      const parse = rt.data.parse;
      rt.data.parse = (...args) => {
        const answer = parse(...args);
        if (answer.v !== undefined) landed.push(answer.v);
        return answer;
      };
      const slots = [];
      let values;
      rt.mount(root => {
        // List members share a name but have distinct owners.
        values = resEach('member', 'read', members, x => x, () => args, '[s', 's', 'waiting');
        const node = root.appendChild(document.createElement('p'));
        rt.effect(() => { shown.splice(0, shown.length, ...values()); node.textContent = shown.join('\n'); });
        for (let i = 0; i < 3; i++) {
          const slot = rt.sig('bake placeholder', 's');
          slots.push({ slot, mutation: rt.mut('write-' + i, slot, [], 's', i === 2 ? 2 : 0) });
        }
      });
      rt.act(() => {
        for (const i of [1, 0, 2]) rt.M(slots[i].mutation, 'read', args);
        rt.M(slots[2].mutation, 'read', args);
      })();
      globalThis.fixture = { landed, shown, slots, rt, members, values };
    });
    try {
      await page.waitForFunction(() => fixture.landed.length === 6, null, { timeout: 10_000 });
    } catch (error) {
      throw new Error(error.message + '\n' + JSON.stringify(await page.evaluate(() => ({
        landed: fixture.landed, shown: fixture.shown, journal: [...fixture.rt.journal],
        slots: fixture.slots.map(({ slot, mutation }) => [slot(), mutation.p(), mutation.e()]),
      }))));
    }
    const result = await page.evaluate(() => ({
      landed: fixture.landed,
      shown: fixture.shown,
      slots: fixture.slots.map(({ slot, mutation }) => [slot(), mutation.p(), mutation.e()]),
      journal: [...fixture.rt.journal],
    }));
    expect(result.landed.toSorted()).toEqual([
      'Resource(0):1:reply', 'Resource(1):2:reply',
      'Mutation(1):3:reply', 'Mutation(0):4:reply',
      'Sent(2, 1):5:reply', 'Sent(2, 2):6:reply',
    ].toSorted());
    expect(result.shown).toEqual(['Resource(0):1:reply', 'Resource(1):2:reply']);
    expect(result.slots).toEqual([
      ['Mutation(0):4:reply', false, null], ['Mutation(1):3:reply', false, null],
      ['Sent(2, 2):6:reply', false, null],
    ]);
    expect(result.journal.filter(line => /failed|refused/.test(line))).toEqual([]);
    waveSize = 2;
    await page.evaluate(() => {
      const { rt, members, values } = fixture;
      rt.act(() => rt.W(members, [2]))();
      rt.act(() => { rt.W(members, [2, 3]); rt.R(values); })();
    });
    await page.waitForFunction(() => fixture.landed.length === 8, null, { timeout: 10_000 });
    const refreshed = await page.evaluate(() => ({
      shown: fixture.shown, landed: fixture.landed.slice(6), failure: fixture.values.e(),
    }));
    expect(refreshed.landed.map(s => s.split(':')[0]).toSorted()).toEqual(['Resource(1)', 'Resource(2)']);
    expect(refreshed.shown.map(s => s.split(':')[0])).toEqual(['Resource(1)', 'Resource(2)']);
    expect(refreshed.failure).toBe(null);
    // A mutation's prefetch is refused before data.fetch runs, on each send's own ticket.
    const refused = await page.evaluate(() => {
      const { rt } = fixture, slots = [];
      rt.mount(() => {
        for (const mode of [0, 2]) {
          const slot = rt.sig('bake placeholder', 's');
          slots.push({ slot, mutation: rt.mut('prefetch-' + mode, slot, [], 's', mode) });
        }
      });
      rt.act(() => {
        for (const i of [0, 1, 1]) rt.M(slots[i].mutation, 'prefetch', [location.origin + '/reply']);
      })();
      return {
        landed: fixture.landed.slice(8),
        slots: slots.map(({ slot, mutation }) => [slot(), mutation.p(), mutation.e()]),
      };
    });
    const refusal = 'exactPrefetch requires a plain HTTP read';
    expect(refused.landed).toEqual([
      `Mutation(3):9:${refusal}`, `Sent(4, 1):10:${refusal}`, `Sent(4, 2):11:${refusal}`,
    ]);
    expect(refused.slots).toEqual([
      [`Mutation(3):9:${refusal}`, false, null], [`Sent(4, 2):11:${refusal}`, false, null],
    ]);
    expect(errors).toEqual([]);
  } finally {
    for (const reply of replies) reply(new Response('closed', { status: 503 }));
    await browser.close();
    server.stop(true);
  }
}, 30_000);

function buildDevApp(contractSource, {
  wasmPath = resolve(fixture, 'target/wasm32-unknown-unknown/debug/logic_target_fixture.wasm'),
  appId = 'test.targets',
  appName = 'Targets',
  pkg = 'logic-target-fixture',
} = {}) {
  const realRoot = realpathSync(root);
  const dir = mkdtempSync(resolve(realRoot, 'target/web-rust-targets-'));
  try {
    const given = resolve(dir, 'given'), dist = resolve(dir, 'dist');
    mkdirSync(resolve(given, 'rust/wasm'), { recursive: true });
    copyFileSync(wasmPath, resolve(given, 'rust/wasm/app.module.wasm'));
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: appName,
      app: { id: appId, name: appName },
      host: { web: {} },
      rust: { module: { package: pkg } },
    }));
    writeFileSync(resolve(dir, 'app.contract'), contractSource);
    const built = spawnSync(
      process.execPath,
      ['host/web-js/build.mjs', 'targets', '--out', dist, '--data', given, '--render', 'none'],
      { cwd: realRoot, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8', timeout: 120_000 },
    );
    expect(built.status, built.stdout + built.stderr).toBe(0);
    return { dir, dist };
  } catch (error) {
    rmSync(dir, { recursive: true, force: true });
    throw error;
  }
}

function buildSocketFixture(dir) {
  const realRoot = realpathSync(root);
  const crateDir = resolve(dir, 'socket-crate');
  const pkg = 'socket_target_' + basename(dir).replace(/[^a-z0-9]/gi, '_').toLowerCase();
  const targetDir = resolve(fixture, 'target');
  mkdirSync(resolve(crateDir, 'src'), { recursive: true });
  writeFileSync(resolve(crateDir, 'Cargo.toml'), `[workspace]
[package]
name = "${pkg}"
version = "0.1.0"
edition = "2021"
[lib]
crate-type = ["cdylib"]
[dependencies]
exact-runner = { path = "${realRoot}/runner" }
exact-logic-abi = { path = "${realRoot}/logic/abi" }
[patch.crates-io]
${patchLines(crateDir, (_, to) => realpathSync(to)).join('\n')}
`);
  copyFileSync(resolve(realRoot, 'Cargo.lock'), resolve(crateDir, 'Cargo.lock'));
  writeFileSync(resolve(crateDir, 'src/lib.rs'), `use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store, Target, Value};
use std::collections::HashMap;

#[derive(Default)]
pub struct SocketTargets {
    asks: usize,
    pending: HashMap<Target, (usize, String)>,
}

impl DataSource for SocketTargets {
    fn app_id(&self) -> &str {
        "test.socket"
    }

    fn grants(&self) -> &str {
        "net.websocket loopback"
    }

    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::str("bake placeholder"))
    }

    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Err(DataError::Unavailable("untargeted answer".into()))
    }

    fn parse(&mut self, _: &mut Store, _: &str, _: &[Value], _: Outcome) -> Result<Answer, DataError> {
        Err(DataError::Unavailable("untargeted parse".into()))
    }

    fn answer_for(
        &mut self,
        target: Target,
        _: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if source != "feed" {
            return Err(DataError::UnknownSource(source.into()));
        }
        self.asks += 1;
        let tag = args[1].as_str().unwrap_or("").to_string();
        self.pending.insert(target, (self.asks, tag));
        Ok(Answer::Later(Request::socket(args[0].as_str().unwrap())))
    }

    fn parse_for(
        &mut self,
        target: Target,
        _: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let Some((ask, asked_tag)) = self.pending.get(&target) else {
            return Err(DataError::Unavailable("target has no pending socket".into()));
        };
        let arg_tag = args[1].as_str().unwrap_or("");
        let Outcome::Message(message) = outcome else {
            return Err(DataError::Unavailable("expected socket message".into()));
        };
        let payload = if message.data.is_empty() {
            message.event.as_str()
        } else {
            message.data.as_str()
        };
        Ok(Answer::Now(Value::str(&format!(
            "{}:{ask}:{asked_tag}:{arg_tag}:{payload}",
            target.text()
        ))))
    }
}

exact_logic_abi::export!(SocketTargets, SocketTargets::default());
`);
  const cargoEnv = { ...process.env, CARGO_TARGET_DIR: targetDir };
  const manifestPath = resolve(crateDir, 'Cargo.toml');
  const meta = spawnSync('cargo', [
    'metadata', '--offline', '--format-version', '1', '--no-deps', '--manifest-path', manifestPath,
  ], { cwd: realRoot, env: cargoEnv, encoding: 'utf8', timeout: 30_000 });
  expect(meta.status, meta.stdout + meta.stderr).toBe(0);
  const { build_directory: buildDir = targetDir } = JSON.parse(meta.stdout);
  const targetDebugDir = resolve(targetDir, 'wasm32-unknown-unknown/debug');
  const buildDebugDir = resolve(buildDir, 'wasm32-unknown-unknown/debug');
  const builtWasm = resolve(targetDebugDir, `${pkg}.wasm`);
  const builtDep = resolve(targetDebugDir, `${pkg}.d`);
  const builtUnit = resolve(buildDebugDir, 'build', pkg);
  const localWasm = resolve(dir, `${pkg}.wasm`);
  try {
    const built = spawnSync('cargo', [
      'build', '--offline', '--manifest-path', manifestPath,
      '--target-dir', targetDir, '--target', 'wasm32-unknown-unknown',
    ], { cwd: realRoot, env: cargoEnv, encoding: 'utf8', timeout: 180_000 });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    copyFileSync(builtWasm, localWasm);
  } finally {
    rmSync(builtWasm, { force: true });
    rmSync(builtDep, { force: true });
    rmSync(builtUnit, { recursive: true, force: true });
    const incDir = resolve(buildDebugDir, 'incremental');
    if (existsSync(incDir)) {
      for (const name of readdirSync(incDir)) {
        if (name === pkg || name.startsWith(`${pkg}-`))
          rmSync(resolve(incDir, name), { recursive: true, force: true });
      }
    }
  }
  return { pkg, wasmPath: localWasm, targetDebugDir, buildDebugDir };
}

function createReplyQueue() {
  const waiters = [], notify = [];
  const push = (call, done) => {
    waiters.push({ call, done, used: false });
    for (let i = notify.length - 1; i >= 0; i--) if (notify[i]()) notify.splice(i, 1);
  };
  const waitForCount = count => waiters.length >= count ? Promise.resolve()
    : new Promise((ok, fail) => {
      const timer = setTimeout(() => fail(new Error(
        `timed out waiting for ${count} /reply requests (got ${waiters.length}: ${JSON.stringify(waiters.map(w => w.call))})`,
      )), 10_000);
      notify.push(() => { if (waiters.length < count) return false; clearTimeout(timer); ok(); return true; });
    });
  const replyBy = (match, label, body) => {
    const idx = waiters.findIndex(w => !w.used && match(w.call));
    expect(idx, `expected in-flight request for ${label} in ${JSON.stringify(waiters.map(w => w.call))}`).toBeGreaterThanOrEqual(0);
    waiters[idx].used = true;
    waiters[idx].done(new Response(body));
    return waiters[idx].call;
  };
  const replyTarget = (prefix, body) => replyBy(c => c?.startsWith(prefix + ':'), prefix, body);
  const replyExact = (call, body) => replyBy(c => c === call, call, body);
  const closeAll = () => { for (const w of waiters) if (!w.used) w.done(new Response('closed', { status: 503 })); };
  return { waiters, push, waitForCount, replyTarget, replyExact, closeAll };
}

async function withDevApp(contractSource, { build = {}, onFetch } = {}, run) {
  const { dir, dist } = buildDevApp(contractSource, build);
  const queue = createReplyQueue();
  let server, browser;
  try {
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
      const path = new URL(request.url).pathname;
      const handled = onFetch && await onFetch(request, path, queue);
      if (handled) return handled;
      if (path === '/reply') return new Promise(done => queue.push(request.headers.get('x-exact-call'), done));
      const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await run({ page, server, queue, errors });
    expect(errors).toEqual([]);
  } finally {
    queue.closeAll();
    await browser?.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}

chromeTest('development build targets two identical cards, retried parallel sends and swapped component mutations', async () => {
  let releaseWasm;
  const wasmReady = new Promise(done => { releaseWasm = done; });
  try {
    await withDevApp(`component App
  state phase = 0
  state showW1 = true
  state showW2 = true
  state showW3 = false
  mutation par as shape string parallel
  action nextPhase
    phase = phase + 1
  action doPar
    send par = read("/reply", phase)
    send par = read("/reply", phase)
  action doParOne
    send par = read("/reply", phase)
  action swapWriters
    showW1 = false
    showW3 = true
  view
    column
      Card(url="/reply", label="first", tick=phase)
      Card(url="/reply", label="second", tick=phase)
      text match par { case some(v) => v, case none => "" } testId="par-val"
      button "Refresh" testId="refresh" press=nextPhase
      button "Par" testId="par" press=doPar
      button "ParOne" testId="par-one" press=doParOne
      button "Swap" testId="swap" press=swapWriters
      if showW1
        Writer(label="w1", tick=phase)
      if showW2
        Writer(label="w2", tick=phase)
      if showW3
        Writer(label="w3", tick=phase)

component Card
  props
    url: string
    label: string
    tick: number
  resource item = read(url, tick) as shape string else empty()
  view
    text item testId=label

component Writer
  props
    label: string
    tick: number
  mutation save as shape string
  action fire
    send save = read("/reply", tick)
  view
    column
      text match save { case some(v) => v, case none => "" } testId="val-" + label
      button label testId="send-" + label press=fire
`, { onFetch: async (_, path) => { if (path === '/rust/wasm/app.module.wasm') await wasmReady; } }, async ({ page, server, queue }) => {
    const wasmRequest = page.waitForRequest(
      req => new URL(req.url()).pathname === '/rust/wasm/app.module.wasm',
      { timeout: 10_000 },
    );
    wasmRequest.catch(() => {});
    await page.goto(server.url.href);
    await wasmRequest;
    // Queue two parallel sends before the Rust module loads; each retried send must carry its own sequence.
    await page.getByTestId('par').click();
    releaseWasm();

    // Wave 1: two identical Card resources + two retried parallel sends, matched by x-exact-call header.
    await queue.waitForCount(4);
    // Start a third parallel send while retry 1's answer is still pending: it must get sequence 3.
    await page.getByTestId('par-one').click();
    await queue.waitForCount(5);
    const r1 = queue.replyTarget('Resource(1)', 'step1-second');
    const r0 = queue.replyTarget('Resource(0)', 'step1-first');
    const s2 = queue.replyTarget('Sent(0, 2)', 'step1-par-b');
    const s1 = queue.replyTarget('Sent(0, 1)', 'step1-par-a');
    const s3 = queue.replyTarget('Sent(0, 3)', 'step1-par-c');
    await queue.waitForCount(10);
    // Release second card alone and observe it update while first is still held.
    expect(queue.replyExact(r1, 'reply-second')).toBe(r1);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="second"]')?.textContent === expected,
      `${r1}:reply-second`,
      { timeout: 10_000 },
    );
    expect(await page.getByTestId('first').textContent()).toBe('');
    expect(queue.replyExact(r0, 'reply-first')).toBe(r0);
    await page.waitForFunction(
      ([first, second]) => document.querySelector('[data-testid="first"]')?.textContent === first
        && document.querySelector('[data-testid="second"]')?.textContent === second,
      [`${r0}:reply-first`, `${r1}:reply-second`],
      { timeout: 10_000 },
    );
    expect(queue.replyExact(s1, 'par-first')).toBe(s1);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="par-val"]')?.textContent === expected,
      `${s1}:par-first`,
      { timeout: 10_000 },
    );
    expect(queue.replyExact(s2, 'par-second')).toBe(s2);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="par-val"]')?.textContent === expected,
      `${s2}:par-second`,
      { timeout: 10_000 },
    );
    expect(queue.replyExact(s3, 'par-third')).toBe(s3);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="par-val"]')?.textContent === expected,
      `${s3}:par-third`,
      { timeout: 10_000 },
    );

    // Refresh both identical cards and observe replies in the reverse sequence (first alone, then second).
    await page.getByTestId('refresh').click();
    await queue.waitForCount(12);
    const rr0 = queue.replyTarget('Resource(0)', 'refresh-step1-first');
    const rr1 = queue.replyTarget('Resource(1)', 'refresh-step1-second');
    await queue.waitForCount(14);
    expect(queue.replyExact(rr0, 'refreshed-first')).toBe(rr0);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="first"]')?.textContent === expected,
      `${rr0}:refreshed-first`,
      { timeout: 10_000 },
    );
    expect(await page.getByTestId('second').textContent()).toBe(`${r1}:reply-second`);
    expect(queue.replyExact(rr1, 'refreshed-second')).toBe(rr1);
    await page.waitForFunction(
      ([first, second]) => document.querySelector('[data-testid="first"]')?.textContent === first
        && document.querySelector('[data-testid="second"]')?.textContent === second,
      [`${rr0}:refreshed-first`, `${rr1}:refreshed-second`],
      { timeout: 10_000 },
    );

    // Unmount w1 and mount w3: the two live mutations (w2 and w3) must have distinct target numbers.
    await page.getByTestId('swap').click();
    await page.getByTestId('send-w3').waitFor({ state: 'visible', timeout: 10_000 });
    await page.getByTestId('send-w2').click();
    await page.getByTestId('send-w3').click();
    await queue.waitForCount(16);
    const w3 = queue.replyTarget('Mutation(3)', 'w3-step1');
    const w2 = queue.replyTarget('Mutation(2)', 'w2-step1');
    await queue.waitForCount(18);
    expect(queue.replyExact(w3, 'from-w3')).toBe(w3);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="val-w3"]')?.textContent === expected,
      `${w3}:from-w3`,
      { timeout: 10_000 },
    );
    expect(await page.getByTestId('val-w2').textContent()).toBe('');
    expect(queue.replyExact(w2, 'from-w2')).toBe(w2);
    await page.waitForFunction(
      ([second, third]) => document.querySelector('[data-testid="val-w2"]')?.textContent === second
        && document.querySelector('[data-testid="val-w3"]')?.textContent === third,
      [`${w2}:from-w2`, `${w3}:from-w3`],
      { timeout: 10_000 },
    );
    });
  } finally {
    releaseWasm();
  }
}, 60_000);

chromeTest("development build double send reaches the module as Mutation(0) both times", async () => {
  await withDevApp(`component App
  state count = 0
  mutation save as shape string
  action fire
    count = count + 1
    send save = read("/reply", count)
  view
    column
      text match save { case some(v) => v, case none => "" } testId="val"
      button "Send" testId="send" press=fire
`, {}, async ({ page, server, queue }) => {
    await page.goto(server.url.href);
    await page.getByTestId('send').click();
    await queue.waitForCount(1);
    const firstCall = queue.waiters[0].call;
    expect(firstCall).toMatch(/^Mutation\(0\):\d+$/);
    // Send a second time while the first send is still pending: both must reach the module as Mutation(0).
    await page.getByTestId('send').click();
    await queue.waitForCount(2);
    const secondCall = queue.waiters[1].call;
    expect(secondCall).toMatch(/^Mutation\(0\):\d+$/);
    expect(secondCall).not.toBe(firstCall);
    expect(queue.replyExact(secondCall, 'second-step1')).toBe(secondCall);
    await queue.waitForCount(3);
    expect(queue.replyExact(secondCall, 'second-reply')).toBe(secondCall);
    await page.waitForFunction(
      expected => document.querySelector('[data-testid="val"]')?.textContent === `${expected}:second-reply`,
      secondCall,
      { timeout: 10_000 },
    );
  });
}, 60_000);

chromeTest('development build socket re-ask delivers subsequent frames to parse_for(Resource(0))', async () => {
  const realRoot = realpathSync(root);
  const scratch = mkdtempSync(resolve(realRoot, 'target/web-rust-socket-fixture-'));
  const peers = [], peerWaiters = [];
  let server, browser, appDir, dist;
  try {
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(request, srv) {
        const path = new URL(request.url).pathname;
        if (path === '/sock') return srv.upgrade(request) ? undefined : new Response('websocket only');
        const file = Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1)));
        return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
      },
      websocket: {
        open(ws) {
          peers.push(ws);
          for (let i = peerWaiters.length - 1; i >= 0; i--) if (peerWaiters[i]()) peerWaiters.splice(i, 1);
        },
        message() {},
      },
    });
    const wsUrl = `ws://127.0.0.1:${server.port}/sock`;
    const { pkg, wasmPath, targetDebugDir, buildDebugDir } = buildSocketFixture(scratch);
    expect(existsSync(resolve(buildDebugDir, 'build', pkg))).toBe(false);
    expect(existsSync(resolve(targetDebugDir, `${pkg}.wasm`))).toBe(false);
    expect(existsSync(resolve(targetDebugDir, `${pkg}.d`))).toBe(false);
    ({ dir: appDir, dist } = buildDevApp(`component App
  state tag = "a"
  resource feed = feed("${wsUrl}", tag) as shape string else empty()
  action reask
    tag = "b"
  action forceRefresh
    refresh feed
  view
    column
      text tag testId="tag"
      text feed testId="feed"
      button "Reask" testId="reask" press=reask
      button "Refresh" testId="refresh" press=forceRefresh
`, { wasmPath, appId: 'test.socket', appName: 'Socket', pkg }));
    const waitForPeers = count => peers.length >= count ? Promise.resolve()
      : new Promise((ok, fail) => {
        const timer = setTimeout(() => fail(new Error(`timed out waiting for ${count} websocket connections (got ${peers.length})`)), 10_000);
        peerWaiters.push(() => { if (peers.length < count) return false; clearTimeout(timer); ok(); return true; });
      });
    browser = await suiteBrowser();
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href);
    await waitForPeers(1);
    await page.waitForFunction(
      () => document.querySelector('[data-testid="feed"]')?.textContent === 'Resource(0):1:a:a:open'
        && document.querySelector('[data-testid="tag"]')?.textContent === 'a',
      null,
      { timeout: 10_000 },
    );
    // Re-ask with the same socket URL in a standing commit: verify the commit stood and kept the socket,
    // then verify the next frame reaches Rust's parse_for(Resource(0)) with the updated argument.
    await page.getByTestId('reask').click();
    await page.waitForFunction(
      () => document.querySelector('[data-testid="tag"]')?.textContent === 'b',
      null,
      { timeout: 10_000 },
    );
    expect(peers.length).toBe(1);
    peers[0].send('frame-kept');
    await page.waitForFunction(
      () => document.querySelector('[data-testid="feed"]')?.textContent === 'Resource(0):2:b:b:frame-kept',
      null,
      { timeout: 10_000 },
    );
    // Forced refresh re-ask reopens the socket; open and next frame reach Rust's parse_for(Resource(0)).
    await page.getByTestId('refresh').click();
    await waitForPeers(2);
    await page.waitForFunction(
      () => document.querySelector('[data-testid="feed"]')?.textContent === 'Resource(0):3:b:b:open',
      null,
      { timeout: 10_000 },
    );
    peers[1].send('frame-reopened');
    await page.waitForFunction(
      () => document.querySelector('[data-testid="feed"]')?.textContent === 'Resource(0):3:b:b:frame-reopened',
      null,
      { timeout: 10_000 },
    );
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    server?.stop(true);
    if (appDir) rmSync(appDir, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
  }
}, 120_000);

test('the page refuses a call id past u64 rather than repeat one', async () => {
  const src = await Bun.file(resolve(root, 'host/web-js/rust-data.js')).text();
  const page = new Function(`${src.replace(/^import .*$/gm, '').replace(/^export /gm, '')}
    return last => { lastCall = last; return newCall; };`)();
  const newCall = page(0xffff_ffff_ffff_fffen);
  expect(newCall()).toBe(0xffff_ffff_ffff_ffffn);
  expect(newCall).toThrow('the page has used every u64 call id');
});

chromeTest('development build call ids survive refused refresh, kept fetch, unmount and module replacement', async () => {
  const wasmPath = resolve(fixture, 'target/wasm32-unknown-unknown/debug/logic_call_id_fixture.wasm');
  await withDevApp(`component App
  state tag = "first"
  state ktag = "k1"
  state div = 1
  state show = true
  resource item = chain("/reply", tag) as shape string else empty()
  resource kept = keep("/keep", ktag) as shape string else empty()
  resource g = guard(1 / div) as shape string else empty()
  mutation kick as shape string
  mutation snap as shape string
  action rr
    refresh item
    div = 0
  action ks
    ktag = "k2"
  action kr
    ktag = "k3"
    div = 0
  action hide
    show = false
  action inspect
    send snap = parked()
  action rep
    send kick = replace()
  action fr
    tag = "after"
    refresh item
  view
    column
      text \`\${item}|\${kept}|\${g}|\${match failure(item) { case some(f) => f.message, case none => "" }}|\${match snap { case some(v) => v, case none => "" }}\` testId="s"
      if show
        Child()
      button "RR" testId="rr" press=rr
      button "KS" testId="ks" press=ks
      button "KR" testId="kr" press=kr
      button "Hide" testId="hide" press=hide
      button "Inspect" testId="inspect" press=inspect
      button "Rep" testId="rep" press=rep
      button "Fr" testId="fr" press=fr
component Child
  resource leaf = keep("/leaf", "c1") as shape string else empty()
  view
    text leaf
`, {
    build: { wasmPath, appId: 'test.callids', appName: 'CallIds', pkg: 'logic-call-id-fixture' },
    onFetch: (_, p, q) => (p === '/reply' || p === '/keep' || p === '/leaf') ? new Promise(d => q.push(p, d)) : null,
  }, async ({ page, server, queue }) => {
    const click = id => page.getByTestId(id).click();
    const waitId = async (re, idx) => {
      await page.waitForFunction(s => new RegExp(s).test(document.querySelector('[data-testid="s"]')?.textContent ?? ''), re, { timeout: 10_000 });
      return Number((await page.getByTestId('s').textContent()).split('|')[idx].split(/[: ]/).find(x => /^\d+$/.test(x)));
    };
    const readParked = async () => {
      await click('inspect');
      await page.waitForFunction(() => /\|\[[^\]]*\]$/.test(document.querySelector('[data-testid="s"]')?.textContent ?? ''), null, { timeout: 10_000 });
      return JSON.parse((await page.getByTestId('s').textContent()).split('|')[4]);
    };
    await page.goto(server.url.href);
    await queue.waitForCount(3);
    const bootParked = await readParked();
    expect(bootParked.length).toBe(3);
    // (a) refused refresh asks item before g traps: forgotten immediately evicts the refused call id.
    await click('rr');
    expect(await readParked()).toEqual(bootParked);
    queue.replyExact('/reply', 'a');
    const firstId = await waitId('^Resource\\(0\\):\\d+:first:a\\|', 0);
    // (b) unmount Child: forgotten evicts Child's parked call while keeping kept's call.
    await click('hide');
    const afterHide = await readParked();
    expect(afterHide.length).toBe(1);
    const keptBefore = afterHide[0];
    // (c) standing keep moves kept to a newer call id (evicting the old one); refused keep evicts the refused one.
    await click('ks');
    const afterKeep = await readParked();
    expect(afterKeep.length).toBe(1);
    expect(afterKeep[0]).toBeGreaterThan(keptBefore);
    await click('kr');
    expect(await readParked()).toEqual(afterKeep);
    expect(queue.waiters.filter(w => w.call === '/keep').length).toBe(1);
    queue.replyExact('/keep', 'b');
    const keptId = await waitId('\\|Resource\\(1\\):\\d+:k2:b\\|', 1);
    expect(keptId).toBe(afterKeep[0]);
    expect(await readParked()).toEqual([]);
    // (d) equal-argument refresh supersedes in-flight item and evicts the superseded call id.
    await click('fr'); await queue.waitForCount(4);
    const firstFr = await readParked();
    expect(firstFr.length).toBe(1);
    await click('fr'); await queue.waitForCount(5);
    const secondFr = await readParked();
    expect(secondFr.length).toBe(1);
    expect(secondFr[0]).toBeGreaterThan(firstFr[0]);
    // (e) replacement between ask and reply fails the stale call and keeps call ids monotonic.
    await click('rep'); queue.replyExact('/reply', 'stale');
    queue.replyExact('/reply', 'stale2');
    const oldId = await waitId('\\|unknown call \\d+\\|', 3);
    expect(oldId).toBe(secondFr[0]);
    await click('fr'); await queue.waitForCount(6); queue.replyExact('/reply', 'new');
    expect(await waitId('^Resource\\(0\\):\\d+:after:new\\|', 0)).toBeGreaterThan(oldId);
    expect(await readParked()).toEqual([]);
  });
}, 60_000);
