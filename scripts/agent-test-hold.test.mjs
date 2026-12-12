// @ref LLP 1103 D5a — `hold source` and `release source` in authored tests (#3073), driven on headless Linux. A held
// source's resources stay pending in their `else` while another source answers; its release publishes the kept results
// in the order they became ready, each its own commit. A held notification status (#3526) reads `unknown`, so a task
// gated on it registers and removes nothing until the release delivers `granted`. An answer after a launch hold ends
// it. A failure kept from an ask a fault failed is the test's when the release publishes it, a child component's or one
// whose earlier request the fault failed included; one no fault gave is named, even when a fault failed another send
// while it was asked. A property is checked after a release. The web refuses such a test at the step's line before it launches,
// resolving none of its fixtures.
import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runTests } from './agent-test.mjs';
import { cargoEnvironment, linuxBinary, linuxBuild, resolveApp } from './app.mjs';
import { notApplicable } from './coverage.mjs';
import { createApp } from '../game/new.mjs';

const linuxHostTest = notApplicable(['darwin', 'linux'].includes(process.platform) ? null : 'headless Linux host runs on macOS and Linux');

const APP = `use notificationStatus, NotificationStatus from "@exact/notifications"

shape Window
  rows: number

shape Live
  active: bool

shape Done
  ok: bool

component App
  state page = 1
  resource window = feedWindow(page) as shape Window else empty() transient
  resource older = feedWindow(2) as shape Window else empty() transient
  resource live = liveRow() as shape Live else empty() transient
  resource status = notificationStatus() as shape NotificationStatus else empty()
  mutation registered as shape Done
  mutation removed as shape Done
  derive rows = window.rows
  task reconcile when status.state != "unknown" key=status.state
    change(sync)
  action next
    page = 3
  action broken
    page = 4
  action retry
    page = 6
  action noise
    send removed = removePush()
  action sync
    if status.state == "granted"
      send registered = registerPush()
    else
      send removed = removePush()
  view
    column
      text testId="live" \`\${live.active}\`
      text testId="window" \`\${window.rows} \${pending(window)} \${current(window)}\`
      text testId="older" \`\${older.rows} \${pending(older)} \${current(older)}\`
      text testId="status" \`\${status.state} \${pending(status)} \${current(status)}\`
      button testId="next" press=next
        text "Next"
      button testId="broken" press=broken
        text "Broken"
      button testId="retry" press=retry
        text "Retry"
      button testId="noise" press=noise
        text "Noise"
      if live.active
        Detail()

component Detail
  resource item = detailRow() as shape Window else empty() transient
  view
    text testId="item" \`\${item.rows} \${pending(item)} \${current(item)}\`
`;

// `feedWindow` answers through a request, `liveRow` in the same turn. Window 4 fails after a second request; window 6
// asks again when its first request fails, then fails as that one did.
const DATA = `import type { Answer } from './app.contract.d.ts';

export const grants = 'net.fetch https://api.example.test';

export const answer: Answer = async (source, args) => {
  if (source === 'feedWindow' && args[0] === 4) {
    await fetch('https://api.example.test/work');
    throw new Error('window 4 is broken');
  }
  if (source === 'feedWindow' && args[0] === 6) {
    try {
      return await (await fetch('https://api.example.test/feed/6')).json();
    } catch (error) {
      await fetch('https://api.example.test/work');
      throw error;
    }
  }
  if (source === 'feedWindow') return await (await fetch(\`https://api.example.test/feed/\${args[0]}\`)).json();
  if (source === 'liveRow') return { active: true };
  if (source === 'detailRow') return { rows: 1 };
  if (source === 'registerPush' || source === 'removePush') return { ok: true };
  throw new Error(\`no source \${source}\`);
};
`;

// The second window's reply comes first. Linux has no notifications, so the status the release delivers is scripted.
// A held child's `item` shows `detailRow`'s build-time answer, 1, which is current for its arguments.
// The third window's prefix is relative: the web, which refuses every test here that holds, resolves it for none.
const TESTS = `answer fetch "https://api.example.test/feed/1" with 200 {"rows": 3} after 50
answer fetch "https://api.example.test/feed/2" with 200 {"rows": 7} after 10
answer fetch "/feed/3" with 200 {"rows": 5}
answer fetch "https://api.example.test/work" with 200 {} after 50

test "a held source stays pending while another answers until its release"
  hold source feedWindow
  expect text "live" == "true"
  clock +60
  expect text "window" == "0 true false"
  expect text "older" == "0 true false"
  release source feedWindow
  expect text "window" == "3 false true"
  expect text "older" == "7 false true"
  hold source feedWindow
  tap "next"
  clock data
  expect text "window" == "3 true false"
  release source feedWindow
  expect text "window" == "5 false true"

test "a held status registers and removes nothing until its release"
  answer source notificationStatus with {"available": true, "state": "granted", "badge": false}
  hold source notificationStatus
  clock data
  expect text "status" == "unknown true false"
  expect sent registerPush times == 0
  expect sent removePush times == 0
  release source notificationStatus
  expect text "status" == "granted false true"
  clock data
  expect sent registerPush times == 1
  expect sent removePush times == 0

test "unheld, the status registers at once" on linux
  answer source notificationStatus with {"available": true, "state": "granted", "badge": false}
  expect text "status" == "granted false true"
  expect sent registerPush times == 1

test "a release with no hold fails at its line"
  release source feedWindow

test "an answer after a launch hold ends the hold"
  hold source notificationStatus
  answer source notificationStatus with {"available": true, "state": "granted", "badge": false}
  expect text "status" == "granted false true"

test "a failure a fault gave under a hold is the test's when the release publishes it"
  fail source feedWindow "arranged"
  hold source feedWindow
  expect text "window" == "0 true false"
  expect no failures
  release source feedWindow
  expect no failures

test "a failure a fault gave a child's resource under a hold is the test's"
  fail source detailRow "arranged"
  hold source detailRow
  expect text "item" == "1 true true"
  expect no failures
  release source detailRow
  expect no failures

test "a failure kept after a fault failed an earlier request of its ask is the test's"
  hold source feedWindow
  fail fetch "https://api.example.test/feed/6"
  tap "retry"
  clock +60
  expect no failures
  release source feedWindow
  expect no failures

test "a refusal a release publishes that no fault made is named"
  fail source feedWindow "arranged"
  hold source feedWindow
  expect text "window" == "0 true false"
  expect no failures
  pass source feedWindow
  tap "broken"
  clock +60
  release source feedWindow
  expect no failures

test "a fault that failed another send while a held source was asked excuses none of its failures"
  hold source feedWindow
  tap "broken"
  fail source removePush "noise"
  tap "noise"
  expect no failures
  clock +60
  release source feedWindow
  expect no failures
`;

// The release is a step that commits, so a property is checked after it.
const PROPERTY = `answer fetch "https://api.example.test/feed/" with 200 {"rows": 3}

always "the window stays empty"
  expect state rows == 0

test "a release that breaks a property fails at its step"
  hold source feedWindow
  clock data
  release source feedWindow
`;

linuxHostTest('hold source keeps a source pending while another answers, and release source publishes in arrival order, on headless Linux', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  mkdirSync(join(root, 'target'), { recursive: true });
  const home = mkdtempSync(join(root, 'target', 'hold-source-'));
  const dir = join(home, `app-${home.split('-').at(-1).toLowerCase()}`);
  const file = join(dir, 'held.test.contract');
  // The Linux build and the test runner read the same target: the caller's CARGO_TARGET_DIR, else this checkout's.
  const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
  const prevTarget = process.env.CARGO_TARGET_DIR;
  try {
    createApp(dir, { with: ['linux'] });
    writeFileSync(join(dir, 'app.contract'), APP);
    writeFileSync(join(dir, 'app.ts'), DATA);
    writeFileSync(file, TESTS);
    writeFileSync(join(dir, 'property.test.contract'), PROPERTY);
    const env = { ...process.env, EXACT_APP_DIR: dir, CARGO_TARGET_DIR: targetDir };
    process.env.CARGO_TARGET_DIR = targetDir;
    const built = spawnSync(process.execPath, ['scripts/build-linux.mjs', dir], { cwd: root, env, encoding: 'utf8', timeout: 540_000 });
    expect(built.status, `${built.stdout}\n${built.stderr}`).toBe(0);

    const journals = [];
    const atEnd = async (s) => { journals.push((await s.op({ op: 'logs', since: 0 })).lines); };
    const linux = await runTests({ host: 'linux', file, app: dir, env, atEnd });
    expect(linux.results.map((r) => [r.name, r.failures])).toEqual([
      ['a held source stays pending while another answers until its release', []],
      ['a held status registers and removes nothing until its release', []],
      ['unheld, the status registers at once', []],
      ['a release with no hold fails at its line', ['a release with no hold fails at its line: line 41: prefer: release source feedWindow: no hold is armed for feedWindow']],
      ['an answer after a launch hold ends the hold', []],
      ['a failure a fault gave under a hold is the test\'s when the release publishes it', []],
      ['a failure a fault gave a child\'s resource under a hold is the test\'s', []],
      ['a failure kept after a fault failed an earlier request of its ask is the test\'s', []],
      ['a refusal a release publishes that no fault made is named', ['a refusal a release publishes that no fault made is named: line 82: expected no failures the test did not arrange; resource window was refused once (window 4 is broken)']],
      ['a fault that failed another send while a held source was asked excuses none of its failures', ['a fault that failed another send while a held source was asked excuses none of its failures: line 92: expected no failures the test did not arrange; resource window was refused once (window 4 is broken)']],
    ]);
    // Kept in the order the replies came, the second window's first; each published as its own commit.
    const published = journals[0].filter((l) => l.includes('[its kept answer]'));
    expect(published.map((l) => l.match(/\((\w+)\) \[its kept answer\]/)?.[1])).toEqual(['older', 'window', 'window']);
    const [first, second] = published.map((l) => Number(l.match(/→ epoch (\d+)/)?.[1]));
    expect(second).toBe(first + 1);
    const property = await runTests({ host: 'linux', file: join(dir, 'property.test.contract'), app: dir, env });
    expect(property.results[0].failures).toHaveLength(1);
    expect(property.results[0].failures[0]).toStartWith('PROPERTY "the window stays empty" is false on linux');
    expect(property.results[0].failures[0]).toContain(': release source feedWindow (');

    // The web refuses each test that holds or releases a source before it launches, so no web build is needed.
    const web = await runTests({ host: 'web', file, app: dir, env });
    const scope = 'only the native runner keeps a held source\'s results; scope the test with `test';
    expect(web.results.map((r) => [r.failures, r.skipped])).toEqual([
      [[`a held source stays pending while another answers until its release: line 7: hold source is unavailable on the web: ${scope} "a held source stays pending while another answers until its release" on macos, ios, linux, android, windows\``], undefined],
      [[`a held status registers and removes nothing until its release: line 24: hold source is unavailable on the web: ${scope} "a held status registers and removes nothing until its release" on macos, ios, linux, android, windows\``], undefined],
      [[], 'on linux'],
      [[`a release with no hold fails at its line: line 41: release source is unavailable on the web: ${scope} "a release with no hold fails at its line" on macos, ios, linux, android, windows\``], undefined],
      [[`an answer after a launch hold ends the hold: line 44: hold source is unavailable on the web: ${scope} "an answer after a launch hold ends the hold" on macos, ios, linux, android, windows\``], undefined],
      [[`a failure a fault gave under a hold is the test's when the release publishes it: line 50: hold source is unavailable on the web: ${scope} "a failure a fault gave under a hold is the test's when the release publishes it" on macos, ios, linux, android, windows\``], undefined],
      [[`a failure a fault gave a child's resource under a hold is the test's: line 58: hold source is unavailable on the web: ${scope} "a failure a fault gave a child's resource under a hold is the test's" on macos, ios, linux, android, windows\``], undefined],
      [[`a failure kept after a fault failed an earlier request of its ask is the test's: line 65: hold source is unavailable on the web: ${scope} "a failure kept after a fault failed an earlier request of its ask is the test's" on macos, ios, linux, android, windows\``], undefined],
      [[`a refusal a release publishes that no fault made is named: line 75: hold source is unavailable on the web: ${scope} "a refusal a release publishes that no fault made is named" on macos, ios, linux, android, windows\``], undefined],
      [[`a fault that failed another send while a held source was asked excuses none of its failures: line 85: hold source is unavailable on the web: ${scope} "a fault that failed another send while a held source was asked excuses none of its failures" on macos, ios, linux, android, windows\``], undefined],
    ]);
  } finally {
    // The scratch app's Linux crate, binary, desktop entry and crate claim leave the shared target with it.
    if (existsSync(join(dir, '.exact', 'shells', 'Cargo.toml'))) {
      const built = resolveApp(dir, { useOutput: false }), [cargo, , ...args] = linuxBuild(built), binary = linuxBinary(built);
      const id = JSON.parse(readFileSync(join(dir, 'app.json'), 'utf8')).app.id;
      spawnSync(cargo, ['clean', '--offline', ...args], { cwd: built.workspace, env: cargoEnvironment(process.env), encoding: 'utf8', timeout: 60_000 });
      for (const leftover of [binary, `${binary}.d`, `${binary}.settings.json`, join(dirname(binary), `${id}.desktop`)]) rmSync(leftover, { force: true });
      rmSync(join(targetDir, '.exact-crates', built.name), { force: true });
    }
    if (prevTarget === undefined) delete process.env.CARGO_TARGET_DIR;
    else process.env.CARGO_TARGET_DIR = prevTarget;
    rmSync(home, { recursive: true, force: true });
  }
}, 600_000);
