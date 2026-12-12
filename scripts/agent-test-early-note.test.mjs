// Leading `fail fetch` early-note suppression and per-file deduplication (#3869):
// - A leading `fail fetch "<prefix>"` prints no early note when a more specific
//   `answer fetch` / `answer stream` rule covers that prefix in the same test
//   (or anywhere in the file, for a file-level `fail fetch` guard).
// - When a file-level `fail fetch` has no covering answer, its early note prints
//   once per file rather than once per test.
// - Per-test leading `fail fetch` lines without a covering answer still print their
//   own notes.
import { expect, test } from 'bun:test';
import { createServer } from 'node:http';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { serveBuildTree } from '../host/web/serve.mjs';
import { answerCoversFailPrefix, createEarlyFetchNote, leadingFaultStep, runFaultStep } from './agent-launch-facts.mjs';
import { resolveFaultPrefix } from './agent-origins.mjs';
import { runTests } from './agent-test.mjs';
import { engineTests } from './coverage.mjs';

const engineTest = await engineTests(['chromium']);

test('answerCoversFailPrefix matches longer paths and methods within the same origin without prefix-boundary leaks', () => {
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/items', 'http://127.0.0.1:4311')).toBe(true);
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/items', 'http://127.0.0.1:4311/')).toBe(true);
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/', 'http://127.0.0.1:4311')).toBe(true);
  expect(answerCoversFailPrefix('https://api.example/items', 'https://API.Example:443')).toBe(true);
  expect(answerCoversFailPrefix('https://api.example/items', 'https://api.example/items', 'GET')).toBe(true);
  expect(answerCoversFailPrefix('https://api.example/items', 'https://api.example/items')).toBe(false);
  expect(answerCoversFailPrefix('https://api.example', 'https://api.example/')).toBe(false);
  // Distinct origins that share a string prefix must never match.
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/items', 'http://127.0.0.1:431')).toBe(false);
  expect(answerCoversFailPrefix('https://api.example.evil/items', 'https://api.example')).toBe(false);
  expect(answerCoversFailPrefix('https://127.0.0.1:4311/items', 'http://127.0.0.1:4311')).toBe(false);
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/other', 'http://127.0.0.1:4311/items')).toBe(false);
  // Scheme-only and relative path prefixes.
  expect(answerCoversFailPrefix('https://api.example/items', 'https://')).toBe(true);
  expect(answerCoversFailPrefix('http://api.example/items', 'https://')).toBe(false);
  expect(answerCoversFailPrefix('/api/items', '/')).toBe(true);
  expect(answerCoversFailPrefix('/api/items', '/api')).toBe(true);
  expect(answerCoversFailPrefix('/api', '/api', 'POST')).toBe(true);
  expect(answerCoversFailPrefix('/api', '/api')).toBe(false);
  expect(answerCoversFailPrefix('/other', '/api')).toBe(false);
  expect(answerCoversFailPrefix('http://127.0.0.1:4311/items', '/items')).toBe(false);
});

test('createEarlyFetchNote suppresses network guards and prints unguarded file-level notes once', async () => {
  const origin = 'http://127.0.0.1:4311';
  const runLeading = (tests, opts) => {
    const noteFor = createEarlyFetchNote(tests, opts);
    return tests.map((t) => {
      const notes = [], facts = {}, armed = new Map(), armedSources = new Map();
      const early = noteFor(t.steps, notes);
      for (const st of t.steps) if (!leadingFaultStep(st, facts, armed, armedSources, early)) break;
      return notes;
    });
  };

  // 1. File-level fail fetch + per-test answer fetch -> 0 notes (including tests without their own answer).
  const perTestGuarded = [
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'answer-fetch', prefix: `${origin}/a`, line: 4, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'answer-fetch', prefix: `${origin}/b`, line: 8, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'tap', target: 'go', line: 12 }] },
  ];
  expect(runLeading(perTestGuarded)).toEqual([[], [], []]);

  // Same file under `--only` selecting only test 2 with relative prefix resolution on non-active tests.
  const onlyThird = [
    { steps: [{ op: 'fail-fetch', prefix: 'backend', line: 1 }, { op: 'answer-fetch', prefix: '/a', line: 4, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'tap', target: 'go', line: 8 }] },
  ];
  const noteOnly = createEarlyFetchNote(onlyThird, {
    activeIndices: new Set([1]),
    resolvePrefix: (p) => resolveFaultPrefix(p, [origin], () => {}, { host: 'web' }),
  });
  const onlyNotes = [];
  leadingFaultStep(onlyThird[1].steps[0], {}, new Map(), new Map(), noteOnly(onlyThird[1].steps, onlyNotes));
  expect(onlyNotes).toEqual([]);

  // 2. File-level fail fetch + file-level answer fetch -> 0 notes.
  const fileAnswerGuarded = [
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'answer-fetch', prefix: `${origin}/boot`, line: 2, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'answer-fetch', prefix: `${origin}/boot`, line: 2, response: { status: 200 } }] },
  ];
  expect(runLeading(fileAnswerGuarded)).toEqual([[], []]);

  // 3. File-level fail fetch + answer stream under that prefix -> 0 notes.
  const streamGuarded = [
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'answer-stream', prefix: `${origin}/events`, line: 4, stream: { status: 200, steps: [] } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }, { op: 'tap', target: 'go', line: 8 }] },
  ];
  expect(runLeading(streamGuarded)).toEqual([[], []]);

  // 4. Unguarded file-level fail fetch across 3 tests -> printed ONCE on the first test only.
  const unguardedFile = [
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 1 }] },
  ];
  const fileNotes = runLeading(unguardedFile);
  expect(fileNotes.map((n) => n.length)).toEqual([1, 0, 0]);
  expect(fileNotes[0][0]).toContain('line 1: `fail fetch "http://127.0.0.1:4311"` is armed before the app has loaded its data');

  // 5. File-level fail fetch on a shorter port prefix (`:431`) with answer on `:4311` -> still warns ONCE.
  const portBoundary = [
    { steps: [{ op: 'fail-fetch', prefix: 'http://127.0.0.1:431', line: 1 }, { op: 'answer-fetch', prefix: `${origin}/a`, line: 4, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: 'http://127.0.0.1:431', line: 1 }, { op: 'answer-fetch', prefix: `${origin}/b`, line: 8, response: { status: 200 } }] },
  ];
  expect(runLeading(portBoundary).map((n) => n.length)).toEqual([1, 0]);

  // 6. Per-test leading fail fetch lines keep their own notes; another test's answer does not silence them.
  const perTestMixed = [
    { steps: [{ op: 'answer-fetch', prefix: `${origin}/a`, line: 3, response: { status: 200 } }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 7 }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 11 }] },
    { steps: [{ op: 'fail-fetch', prefix: origin, line: 15 }, { op: 'answer-fetch', prefix: `${origin}/d`, line: 16, response: { status: 200 } }] },
  ];
  const mixedNotes = runLeading(perTestMixed);
  expect(mixedNotes.map((n) => n.length)).toEqual([0, 1, 1, 0]);
  expect(mixedNotes[1][0]).toContain('line 7:');
  expect(mixedNotes[2][0]).toContain('line 11:');

  // 7. Mid-test pre-load `fail fetch` under `before data` follows the same rule.
  const preLoadSteps = [
    { op: 'before-data', line: 2 },
    { op: 'tap', target: 'go', line: 3 },
    { op: 'fail-fetch', prefix: origin, line: 4 },
  ];
  const preLoadNotes = [];
  const preLoadEarly = createEarlyFetchNote([{ steps: preLoadSteps }])(preLoadSteps, preLoadNotes);
  await runFaultStep(preLoadSteps[2], {
    s: { op: async () => ({ ok: true }) },
    n: 2, leading: 1, beforeData: true, loaded: false, host: 'web',
    early: preLoadEarly, unfired: async () => {}, unfiredSource: async () => {},
    armed: new Map(), armedSources: new Map(), data: async () => {},
  });
  expect(preLoadNotes).toHaveLength(1);
  expect(preLoadNotes[0]).toContain('line 4:');
});

engineTest.chromium('runTests applies early fail-fetch note suppression and per-file deduplication end to end', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const dir = mkdtempSync(join(tmpdir(), 'exact-early-note-'));
  const dist = join(dir, 'dist');
  const file = join(dir, 'app.test.contract');
  const server = createServer((req, res) => {
    if (req.url === '/greeting') {
      res.writeHead(200, { 'content-type': 'application/json', 'cache-control': 'no-store' });
      res.end('{"text":"Live"}');
    } else {
      serveBuildTree(dist, req, res);
    }
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const port = server.address().port;
  const origin = `http://127.0.0.1:${port}`;
  const shorterPortOrigin = `http://127.0.0.1:${Math.floor(port / 10)}`;
  const earlyNotes = (run) => run.results.map((r) => (r.notes ?? []).filter((n) => n.includes('is armed before the app has loaded its data')));

  try {
    writeFileSync(join(dir, 'app.json'), JSON.stringify({
      name: 'Early Note',
      app: { id: 'test.early-note', name: 'Early Note' },
      host: { web: {} },
      rust: false,
    }));
    writeFileSync(join(dir, 'app.contract'), `shape Greeting
  text: string
component App
  resource greeting = loadGreeting() as shape Greeting
  view
    text greeting.text testId="greeting"
`);
    writeFileSync(join(dir, 'app.ts'), `export const grants = 'net.fetch ${origin}';
export async function answer() {
  try {
    const response = await fetch('${origin}/greeting', { cache: 'no-store' });
    return await response.json();
  } catch {
    return { text: 'Offline' };
  }
}
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'early-note', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);
    const run = (only) => runTests({ host: 'web', app: dir, file, webDist: dist, url: `${origin}/`, only, env: { XDG_CACHE_HOME: join(dir, 'cache') } });

    // 1. File-level guard + per-test answer fetch (plus an offline test) -> 0 early notes everywhere, including under `--only`.
    writeFileSync(file, `fail fetch "${origin}"

test "first"
  answer fetch "${origin}/greeting" with 200 {"text":"One"}
  expect text "greeting" == "One"

test "second"
  answer fetch "${origin}/greeting" with 200 {"text":"Two"}
  expect text "greeting" == "Two"

test "offline under guard"
  expect text "greeting" == "Offline"
`);
    const guarded = await run();
    expect(guarded.failed).toBe(0);
    expect(earlyNotes(guarded)).toEqual([[], [], []]);
    const guardedOnly = await run('offline under guard');
    expect(guardedOnly.failed).toBe(0);
    expect(earlyNotes(guardedOnly)).toEqual([[]]);

    // 2. File-level guard + file-level answer fetch -> 0 early notes.
    writeFileSync(file, `fail fetch "${origin}"
answer fetch "${origin}/greeting" with 200 {"text":"Shared"}

test "first"
  expect text "greeting" == "Shared"

test "second"
  expect text "greeting" == "Shared"
`);
    const fileGuarded = await run();
    expect(fileGuarded.failed).toBe(0);
    expect(earlyNotes(fileGuarded)).toEqual([[], []]);

    // 3. Unguarded file-level fail fetch across 3 tests -> printed once on the first test only.
    writeFileSync(file, `fail fetch "${origin}"

test "one"
  expect text "greeting" == "Offline"

test "two"
  expect text "greeting" == "Offline"

test "three"
  expect text "greeting" == "Offline"
`);
    const unguarded = await run();
    expect(unguarded.failed).toBe(0);
    expect(earlyNotes(unguarded).map((n) => n.length)).toEqual([1, 0, 0]);
    expect(earlyNotes(unguarded)[0][0]).toContain(`line 1: \`fail fetch "${origin}"\``);

    // 4. Port-prefix boundary (`:431` vs `:4311`) does NOT suppress the note, and still prints once per file.
    writeFileSync(file, `fail fetch "${shorterPortOrigin}"

test "one"
  answer fetch "${origin}/greeting" with 200 {"text":"One"}
  expect text "greeting" == "One"

test "two"
  answer fetch "${origin}/greeting" with 200 {"text":"Two"}
  expect text "greeting" == "Two"
`);
    const boundary = await run();
    expect(boundary.failed).toBe(0);
    expect(earlyNotes(boundary).map((n) => n.length)).toEqual([1, 0]);

    // 5. Per-test leading fail fetch without matching answer still prints on each test.
    writeFileSync(file, `test "one"
  fail fetch "${origin}"
  expect text "greeting" == "Offline"

test "two"
  fail fetch "${origin}"
  expect text "greeting" == "Offline"
`);
    const perTest = await run();
    expect(perTest.failed).toBe(0);
    expect(earlyNotes(perTest).map((n) => n.length)).toEqual([1, 1]);
  } finally {
    await new Promise((ok) => server.close(ok));
    rmSync(dir, { recursive: true, force: true });
  }
}, 180_000);
