// Authored `expect sent` assertions (#2458): unit checks on `sentExpectation`
// plus an end-to-end web-js Chromium test covering arguments, records, `times`,
// `fail source` retries, `prefer platform`, and `reload`.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { driveStore } from './agent-launch.mjs';
import { resolveApp } from './app.mjs';
import { runTests, sentExpectation } from './agent-test.mjs';
import { engineTests } from './coverage.mjs';
mkdirSync(join(import.meta.dir, '../target'), { recursive: true });

const engineTest = await engineTests(['chromium']);

test('sentExpectation handles times, paths, unsent sources, and scalar-vs-list hint', () => {
  const empty = { slots: { expected: 'a.png', n: 2 }, derives: {}, resources: {} };
  expect(sentExpectation(empty, { source: 'save', times: true, comparison: 'equal', value: 0 })).toBeUndefined();
  expect(sentExpectation(empty, { source: 'save', path: '0', comparison: 'equal', value: 'a.png' })).toEqual({
    message: 'source "save" has not been sent',
  });

  const state = {
    ...empty,
    sent: {
      save: { times: 2, last: ['a.png', { quality: 90 }] },
      clear: { times: 1, last: [] },
    },
  };
  expect(sentExpectation(state, { source: 'save', times: true, comparison: 'equal', value: 2 })).toBeUndefined();
  expect(sentExpectation(state, { source: 'save', times: true, comparison: 'equal', state: 'n' })).toBeUndefined();
  expect(sentExpectation(state, { source: 'save', path: '0', comparison: 'equal', value: 'a.png' })).toBeUndefined();
  expect(sentExpectation(state, { source: 'save', path: '0', comparison: 'equal', state: 'expected' })).toBeUndefined();
  expect(sentExpectation(state, { source: 'save', path: '1.quality', comparison: 'at-least', value: 80 })).toBeUndefined();
  expect(sentExpectation(state, { source: 'clear', comparison: 'equal', value: [] })).toBeUndefined();

  const hint = sentExpectation(state, { source: 'save', comparison: 'equal', value: 'a.png' });
  expect(hint?.message).toContain('sent arguments are a list');
  expect(hint?.message).toContain('expect sent save.0');

  const missingField = sentExpectation(state, { source: 'save', path: '1.nope', comparison: 'equal', value: 1 });
  expect(missingField?.message).toContain('has no field "nope"');
});

test('sentExpectation masks revealed password values and requests reveal only when masked (LLP 1156.001 D6)', () => {
  const masked = {
    slots: { pw: '•••', ok: 'plain' },
    derives: {},
    resources: {},
    sent: { login: { times: 1, last: ['•••', { token: '•••' }] } },
  };
  const revealed = {
    slots: { pw: 'hunter2', ok: 'plain' },
    derives: {},
    resources: {},
    sent: { login: { times: 1, last: ['hunter2', { token: 'hunter2' }] } },
  };

  expect(sentExpectation(masked, { source: 'login', path: '0', comparison: 'equal', value: 'hunter2' })).toEqual({ needsReveal: true });
  expect(sentExpectation(masked, { source: 'login', path: '1.token', comparison: 'equal', value: 'other' })).toEqual({ needsReveal: true });
  expect(sentExpectation(masked, { source: 'login', path: '0', comparison: 'equal', state: 'pw' })).toEqual({ needsReveal: true });
  expect(sentExpectation(masked, { source: 'login', times: true, comparison: 'equal', value: 1 })).toBeUndefined();

  expect(sentExpectation(revealed, { source: 'login', path: '0', comparison: 'equal', value: 'hunter2' }, { revealed: true })).toBeUndefined();
  expect(sentExpectation(revealed, { source: 'login', path: '0', comparison: 'equal', state: 'pw' }, { revealed: true })).toBeUndefined();

  for (const [step, expectedMsg] of [
    [{ source: 'login', path: '0', comparison: 'equal', value: 'wrong' }, 'sent login.0 is a string, expected "wrong"'],
    [{ source: 'login', path: '1.token', comparison: 'equal', value: 'wrong' }, 'sent login.1.token is a string, expected "wrong"'],
    [{ source: 'login', path: '0', comparison: 'equal', state: 'ok' }, 'sent login.0 is a string, expected == state ok (a string)'],
    [{ source: 'login', comparison: 'equal', value: ['wrong'] }, 'sent login is a list of 2, expected ["wrong"]'],
    [{ source: 'login', path: '0.nested', comparison: 'equal', value: 1 }, 'sent login.0 has no field "nested" (it is a string)'],
    [{ source: 'login', path: '0', comparison: 'equal', state: 'pw.nested' }, 'pw has no field "nested" (it is a string)'],
  ]) {
    const res = sentExpectation(revealed, step, { revealed: true });
    expect(res?.message).toBe(expectedMsg);
    expect(res?.message).not.toContain('hunter2');
  }

  // An unrevealed masked state still fails directly when unmasking cannot change the answer (e.g. empty string),
  // without leaking plaintext.
  expect(sentExpectation(masked, { source: 'login', path: '0', comparison: 'equal', value: '' })?.message).toBe('sent login.0 is "•••", expected ""');
});

engineTest.chromium('expect sent works end-to-end on web-js with fail source retries, records, prefer platform, and reload', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const dir = mkdtempSync(join(root, 'target/expect-sent-'));
  const app = join(dir, 'app.contract');
  const data = join(dir, 'app.ts');
  const file = join(dir, 'app.test.contract');
  try {
    writeFileSync(app, `shape Page
  platform: string

shape Draft
  path: string
  quality: number

shape Saved
  ok: bool

component App
  resource page = exactPage() as shape Page
  state tag = "2026-12-01"
  mutation save as shape Saved
  mutation store as shape Saved
  mutation clear as shape Saved
  derive filename = page.platform == "windows" ? "screenshots:/Win " + tag + ".png" : "screenshots:/Mac " + tag + ".png"
  action saveShot
    send save = saveFile(filename)
  action saveDraft
    send store = storeDraft(Draft(path=filename, quality=95))
  action clearAll
    send clear = clearShots()
  view
    column
      button "Save" testId="save" press=saveShot
      button "Draft" testId="draft" press=saveDraft
      button "Clear" testId="clear" press=clearAll
`);
    writeFileSync(data, `export const grants = '';
export function answer() {
  return { ok: true };
}
`);
    writeFileSync(file, `test "windows filename, retry after fail source, record fields, and reload reset"
  prefer platform windows
  expect sent saveFile times == 0
  fail source saveFile "disk full" times 1
  tap "save"
  clock settle
  expect sent saveFile times == 1
  expect sent saveFile.0 == "screenshots:/Win 2026-12-01.png"
  expect sent saveFile.0 == state filename
  tap "save"
  clock settle
  expect sent saveFile times == 2
  expect sent saveFile == ["screenshots:/Win 2026-12-01.png"]
  tap "draft"
  tap "clear"
  clock settle
  expect sent storeDraft.0.path == "screenshots:/Win 2026-12-01.png"
  expect sent storeDraft.0.quality == 95
  expect sent clearShots == []
  expect sent clearShots times == 1
  reload
  expect sent saveFile times == 0

test "macos filename differs under prefer platform"
  prefer platform macos
  tap "save"
  clock settle
  expect sent saveFile.0 == "screenshots:/Mac 2026-12-01.png"
`);
    writeFileSync(join(dir, 'app.json'), JSON.stringify({
      name: 'SentTest',
      app: { name: 'SentTest', id: 'dev.exact.senttest' },
    }));
    const built = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none'], {
      cwd: root,
      env: { ...process.env, EXACT_APP_DIR: dir },
      encoding: 'utf8',
    });
    expect(built.status, built.stderr + built.stdout).toBe(0);
    const result = await runTests({ host: 'web', file, app: dir });
    expect(result.passed, result.results.flatMap(r => r.failures).join('\n')).toBe(2);
    expect(result.failed).toBe(0);
    // Web test runs remove each throwaway store's `<base>-locks/<store>` directory with its profile.
    const locks = `${driveStore(resolveApp(dir), 'test').base}-locks`;
    const leftover = existsSync(locks) ? readdirSync(locks).filter(n => n.startsWith(`test.r${process.pid}-`)) : [];
    expect(leftover).toEqual([]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 90_000);

// A module send that answers nothing (LLP 1133.004 D5): the test compiler
// refuses it as an `expect sent` source before any host starts (#3527).
test('expect sent refuses an answerless module send before driving the app', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  mkdirSync(join(root, 'target'), { recursive: true });
  const dir = mkdtempSync(join(root, 'target/expect-sent-command-')), file = join(dir, 'app.test.contract');
  try {
    mkdirSync(join(dir, 'node_modules/@exact'), { recursive: true });
    symlinkSync(join(root, 'packages/notifications'), join(dir, 'node_modules/@exact/notifications'), process.platform === 'win32' ? 'junction' : 'dir');
    writeFileSync(join(dir, 'app.contract'), `use setAppBadge, clearAppBadge from "@exact/notifications"
component App
  action count
    setAppBadge(contents=3)
    clearAppBadge()
  view
    button "Count" testId="count" press=count
`);
    writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'SentCommand', app: { name: 'SentCommand', id: 'dev.exact.sentcommand' } }));
    writeFileSync(file, `test "badge commands"
  tap "count"
  expect sent setAppBadge.0.contents == 3
  expect sent clearAppBadge times >= 1
`);
    const refused = await runTests({ host: 'web', file, app: dir }).then(() => '', e => e.message);
    const tail = "answers nothing: action-statement and data-code calls leave no `state.sent` entry, and `expect sent` reads only what `send m = <source>(…)` sends; check the app's state with `expect state`";
    expect(refused).toContain(`\`expect sent setAppBadge\`: \`setAppBadge\` ${tail}`);
    expect(refused).toContain(`\`expect sent clearAppBadge\`: \`clearAppBadge\` ${tail}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 90_000);
