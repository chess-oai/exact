// LLP 1116.004 D7, 1116.005 D7: `bun exact.mjs verify` is one call a builder can stop on: a clean run in a few
// lines, a failing test that fails it, a check finding or a compiler warning said once, reported but not failing
// it, each test's end screen checked under its name, and one relaunch on a test's store.
// `bun test ./scripts/verify.test.mjs` (the last test builds and drives a new app in Chrome: about a minute).
import { beforeAll, test } from 'bun:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve, toNamespacedPath } from 'node:path';
import { applyPattern, createApp } from '../game/new.mjs';
import { findings } from '../host/apple/feel/analyze.mjs';
import { chromium } from './agent-launch.mjs';
import { EXE } from './paths.mjs';
import { ancestors, parentsOf } from './processes.mjs';
import { builtContract, compilerCargo, ROOT } from './tools.mjs';
import { ago, appServer, buildProgress, buildWarnings, draftFields, fixedType, groups, judgeRelaunch, judgeReload, movedClock, persistedStates, pinnedLaunch, refusalsOf, relaunchFacts, relaunchStore, reloadLine, reloadNote, report, reusable, savedChanges, screenTexts, serverChoice, serverUrl, shotName, storedTexts, warningsOfBuild } from './verify.mjs';
import { semanticsSummary } from './verify-semantics.mjs';

// Warm `contract` once outside the 30 s stubbed-child timeouts so a stale binary never rebuilds inside a case.
beforeAll(() => {
  const targetDir = process.env.CARGO_TARGET_DIR, debug = targetDir ? resolve(ROOT, targetDir, 'debug', `contract${EXE}`) : undefined;
  if (builtContract(process.env, debug ? { debug } : {})) return;
  const build = compilerCargo('build', process.env, targetDir);
  const r = spawnSync(build.cmd, build.pre, { cwd: ROOT, env: build.env, encoding: 'utf8', timeout: 300_000 });
  assert.equal(r.status, 0, r.stderr || r.error?.message);
}, 300_000);
function runVerifyChild(args, options = {}) {
  const timeout = options.timeout ?? 30_000, r = spawnSync(process.execPath, args, { encoding: 'utf8', ...options, timeout });
  if (!r.error) return r;
  const why = r.error.code === 'ETIMEDOUT' ? `child timed out after ${timeout} ms` : `child failed to start: ${r.error.message}`;
  assert.fail(`verify ${why} (signal ${r.signal ?? 'none'}):\n${r.stdout ?? ''}${r.stderr ?? ''}`);
}

const SIZES = [[390, 844], [1280, 900]];
/** A port nothing holds now, put in a rest-pattern app in place of 8787, which another run on this machine may hold. */
function onPort(dir) {
  const probe = Bun.serve({ port: 0, fetch: () => new Response('') }), port = probe.port;
  probe.stop(true);
  for (const file of ['app.ts', 'app.test.contract']) writeFileSync(resolve(dir, file), readFileSync(resolve(dir, file), 'utf8').replaceAll('8787', String(port)));
  return port;
}
const runs = (lines, screen) => SIZES.flatMap((size) => ['light', 'dark'].map((scheme) => ({ ...(screen ? { screen } : {}), size, scheme, asked: scheme, lines: lines(size, scheme), hidden: 0 })));
const shots = SIZES.flatMap(([w, h]) => ['light', 'dark'].map((scheme) => `/app/.exact/verify/web-${w}x${h}-${scheme}.png`));

test('contract verify beside the run: one line of counts and the report path; a failure\'s own lines', () => {
  const receipt = ['verify receipt — reproduce: contract verify app.contract --walks 20', '  scripts: 2 tests delivered (2 whole; 0 in part: none; 0 skipped: none), 1 explored, 20 walks',
    '  suggestions: 3 observed candidates; 2 printed; 1 dropped', '    dropped set "q is one of 6 values": `q`: the value is not bounded', '  properties: 1 held, 0 false, 2 counted only, 3 not exercised'];
  const routine = ['undeliverable parser step kinds: drag, reload', 'WHOLE /app/app.test.contract: adds; kept: /x.events', 'NOTE /app/app.test.contract: adds: with the oracle\'s data, after step 0: Text("n", "1") does not hold',
    'OUTSIDE walk 1 from "boot": # unsupported: roster entry `toLowerCase`', 'runner: 1.0s; 22 search scripts; 1 finding; 0 shrink candidates', 'properties: 1 held, 0 false, 2 counted only, 3 not exercised; 0 violations, 4 counted-only line steps'];
  const suggestions = ['Observed over 23 scripts and 400 steps and code-consistent, not proved; keep the ones the app means:', '', 'always "n is a whole number"', '  expect state n whole', '', 'after "add" "add writes only n"', '  only writes n', ''];
  const clean = semanticsSummary({ exit: 0, output: [...routine, ...suggestions, ...receipt].join('\n'), errors: '' }, '.exact/verify/properties.txt');
  assert.deepEqual(clean, ['contract verify: done; 1 finding; properties: 1 held, 0 false, 2 counted only, 3 not exercised; 2 suggested properties (observed, not proved: keep the ones the app means); report and receipt: .exact/verify/properties.txt']);
  const false_ = ['property "n stays small": false', '  after tap "add" at step 3: n = 7'];
  const failed = semanticsSummary({ exit: 1, output: [...routine, ...false_, ...suggestions, ...receipt].join('\n').replaceAll('0 false', '1 false'), errors: 'cargo: a warning\n' }, 'p.txt');
  assert.deepEqual(failed, ['contract verify: failed (exit 1); 1 finding; properties: 1 held, 1 false, 2 counted only, 3 not exercised; 2 suggested properties (observed, not proved: keep the ones the app means); report and receipt: p.txt', ...false_, 'cargo: a warning']);
  assert.deepEqual(semanticsSummary({ exit: 1, output: '', errors: 'could not compile\n' }, 'p.txt'), ['contract verify: failed (exit 1); report and receipt: p.txt', 'could not compile']);
});

test('the report: clean in four lines; a failed test fails it; a finding is said once, where it was', () => {
  const clean = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => []), shots, ms: 4000, cwd: '/app' });
  assert.deepEqual(clean.lines, [
    'tests: 2 passed, 0 failed',
    'check first screen · 390x844, 1280x900 · light, dark: no findings',
    'screenshots (.exact/verify): web-390x844-light.png web-390x844-dark.png web-1280x900-light.png web-1280x900-dark.png',
    'open it: bun exact.mjs web (serves what verify checked)',
    'verify: clean in 4.0 s',
  ]);
  assert.equal(clean.exit, 0);
  // `--shots <dir>` (LLP 1116.008 D2): the line says where they were copied too.
  assert.equal(report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => []), shots, copied: '/app/shots', ms: 4000, cwd: '/app' }).lines[2],
    'screenshots (.exact/verify, copied to shots): web-390x844-light.png web-390x844-dark.png web-1280x900-light.png web-1280x900-dark.png');

  // The clipped text is at every width and scheme, its box moved by the width; the contrast only in light.
  const clipped = ([w]) => `  clipped  Text "Total"#9 [16,96 ${w - 330}×18]: its text is 40 px wider than its box, which clips it`;
  const contrast = '  contrast Text "Due"#12 [16,78 60×18]: 1.3:1 (#dddddd on #ffffff), needs 4.5:1';
  const failing = report({
    host: 'web', built: { ms: 900, warnings: [] }, ms: 6500, cwd: '/app', shots,
    tested: { passed: 1, failed: 1, results: [{ name: 'adds', failures: ['line 4: text of "left" is "1 items left", expected "1 item left"\n  more'] }, { name: 'loads', failures: [] }] },
    checks: runs((size, scheme) => [clipped(size), ...(scheme === 'light' ? [contrast] : [])]),
  });
  assert.deepEqual(failing.lines.slice(0, 6), [
    'built web (0.9 s)',
    'tests: 1 passed, 1 failed',
    '  FAIL "adds": line 4: text of "left" is "1 items left", expected "1 item left"',
    'check first screen · 390x844, 1280x900 · light, dark: 2 findings',
    clipped(SIZES[0]),
    '  (light only) contrast Text "Due"#12 [16,78 60×18]: 1.3:1 (#dddddd on #ffffff), needs 4.5:1',
  ]);
  assert.equal(failing.lines.at(-1), 'verify: 3 problems (1 failed test, 2 findings) in 6.5 s');
  assert.ok(!failing.lines.some((l) => l.startsWith('open it')), 'a run whose test failed does not point at the app');
  assert.equal(failing.exit, 1);

  // Findings alone are counted, never fail it; a launch that could not drive does.
  const found = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(([w]) => (w === 1280 ? [contrast] : [])), shots, ms: 5000, cwd: '/app' });
  assert.equal(found.lines[2], '  (1280x900 only) contrast Text "Due"#12 [16,78 60×18]: 1.3:1 (#dddddd on #ffffff), needs 4.5:1');
  assert.equal(found.lines.at(-1), 'verify: 1 problem (1 finding; the tests passed) in 5.0 s');
  assert.equal(found.exit, 0);
  // `--strict` gates on the count: the same report exits 1, its lines unchanged (LLP 1156.001 D1).
  const strict = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(([w]) => (w === 1280 ? [contrast] : [])), shots, ms: 5000, cwd: '/app', strict: true });
  assert.deepEqual([strict.lines, strict.exit], [found.lines, 1]);
  assert.equal(report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => []), shots, ms: 4000, cwd: '/app', strict: true }).exit, 0);
  const stuck = report({ host: 'web', built: null, tested: { none: true }, checks: [{ size: null, label: '390x844', error: 'the page never drew\nstack' }], shots: [], ms: 9000 });
  assert.deepEqual(stuck.lines, ['tests: none (no *.test.contract)', 'check 390x844: could not drive: the page never drew', 'verify: 1 problem (1 failure to compile or drive) in 9.0 s']);
  assert.equal(stuck.exit, 1);
  // Tests that compiled but had no simulator to run on: the label holds for every cause, and the line under it names this one.
  const unchosen = '2 iPhone simulators are booted (A 1, B 2), none with com.example.app installed: name one with --sim <udid|name> (or EXACT_SIM)';
  const unrun = report({ host: 'ios', built: null, tested: { passed: 0, failed: 0, results: [], error: unchosen }, checks: [], shots: [], ms: 9000 });
  assert.deepEqual(unrun.lines, ['tests: could not run', `  ${unchosen}`, 'verify: 1 problem (1 failure to compile or drive) in 9.0 s']);
  assert.equal(unrun.exit, 1);
});

// LLP 1116.005 D7: each test's end screen is in the one report, its findings under the test's name and said once
// with the first screen's; the relaunch is a line of its own, and what it lost a finding.
test('the journeys: a test end\'s finding under its name, deduplicated across screens; the relaunch line', () => {
  const clipped = ([w]) => `  clipped  Text "Total"#9 [16,96 ${w - 330}×18]: its text is 40 px wider than its box, which clips it`;
  const contrast = (y) => `  contrast summary [16,${y} 300×20]: 2.1:1 (#999999 on #ffffff), needs 4.5:1`;
  const ends = ['web-t1-adds-a-card.png', 'web-t2-studies-the-deck.png'].map((f) => `/app/.exact/verify/${f}`);
  const relaunched = { test: 'adds a card', ms: 400, shows: ['Everyday French'], problems: [], said: 'the first screen shows what it stored: "Everyday French"' };
  const clean = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, ms: 9000, cwd: '/app', relaunched,
    checks: [...runs(() => []), ...runs(() => [], 'adds a card'), ...runs(() => [], 'studies the deck'), ...runs(() => [], 'relaunch')], shots: [...shots, ...ends, '/app/.exact/verify/web-relaunch.png'] });
  assert.deepEqual(clean.lines, [
    'tests: 2 passed, 0 failed',
    'check first screen, 2 test ends, relaunch · 390x844, 1280x900 · light, dark: no findings',
    'relaunch on "adds a card"\'s store (0.4 s of real time): the first screen shows what it stored: "Everyday French"',
    'screenshots (.exact/verify): web-390x844-light.png web-390x844-dark.png web-1280x900-light.png web-1280x900-dark.png',
    '  test ends: web-t1-adds-a-card.png web-t2-studies-the-deck.png; relaunch: web-relaunch.png',
    'open it: bun exact.mjs web (serves what verify checked)',
    'verify: clean in 9.0 s',
  ]);
  assert.equal(clean.exit, 0);

  // The summary's contrast only on the second test's end, in dark; the clipped total on the first screen and both ends.
  const found = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, ms: 9000, cwd: '/app', shots: [], relaunched: { ...relaunched, problems: ['  lost     its first screen and resources are a fresh launch\'s, …'] },
    checks: [...runs((size) => [clipped(size)]), ...runs((size) => [clipped(size)], 'adds a card'), ...runs((size, scheme) => [clipped(size), ...(scheme === 'dark' ? [contrast(size[0] === 390 ? 210 : 140)] : [])], 'studies the deck'), ...runs(() => [], 'relaunch')] });
  assert.deepEqual(found.lines.slice(1, 4), [
    'check first screen, 2 test ends, relaunch · 390x844, 1280x900 · light, dark: 2 findings',
    `  (first screen, "adds a card", "studies the deck" only) ${clipped(SIZES[0]).trim()}`,
    `  ("studies the deck", dark only) ${contrast(210).trim()}`,
  ]);
  assert.deepEqual(found.lines.slice(4, 6), ['relaunch on "adds a card"\'s store (0.4 s of real time): 1 problem', '  lost     its first screen and resources are a fresh launch\'s, …']);
  assert.equal(found.lines.at(-1), 'verify: 3 problems (3 findings; the tests passed) in 9.0 s');
  assert.equal(found.exit, 0);

  // A test end or the relaunch that could not be driven fails it, as a launch does.
  const stuck = report({ host: 'web', built: null, tested: { passed: 1, failed: 0, results: [] }, ms: 9000, shots: [], relaunched: { test: 'adds a card', error: 'the page never drew\nstack' },
    checks: [...runs(() => []), { size: null, label: '"adds a card" end', error: 'resize: no page' }] });
  assert.deepEqual(stuck.lines.slice(1), ['check "adds a card" end: could not drive: resize: no page', 'check first screen · 390x844, 1280x900 · light, dark: no findings', 'relaunch: could not drive: the page never drew', 'verify: 2 problems (2 failures to compile or drive) in 9.0 s']);
  assert.equal(stuck.exit, 1);
  assert.equal(shotName('web', 1, "the header's button likes it, then unlikes it"), 'web-t2-the-header-s-button-likes-it.png');
});

test('the relaunch: the store of a passing test that wrote the most; what came back, or that it was lost', () => {
  const fresh = { texts: new Set(['Decks', 'No decks yet.']), resources: { decks: [] }, slots: { draft: '' }, ops: 1 };
  const end = (resources, ops, reload = false) => ({ keep: true, resources, ops, reload });
  const results = [
    { name: 'reads', failures: [], store: 's0', end: end({ decks: [{ id: '1', name: 'Seeded deck with a long name' }] }, 1) },
    { name: 'adds', failures: [], store: 's1', end: end({ decks: [{ id: '1', name: 'French' }] }, 3) },
    { name: 'adds two', failures: ['line 9: …'], store: 's2', end: end({ decks: [{ id: '1' }, { id: '2' }] }, 5) },
  ];
  assert.equal(relaunchStore(results, fresh).name, 'adds'); // it wrote; the longer resources only read; the third failed
  assert.equal(relaunchStore(results.slice(0, 1), fresh).name, 'reads');
  assert.equal(relaunchStore([results[2]], fresh), null);

  const after = (texts, resources = { decks: [] }, slots = { draft: '' }) => ({ texts: new Set(texts), resources, slots });
  const back = judgeRelaunch(results[1], fresh, after(['Decks', 'French', '1 card']), { busy: [], failed: {} });
  assert.deepEqual([back.shows, back.problems, back.said], [['French', '1 card'], [], 'the first screen shows what it stored: "French", "1 card"']);
  const lost = judgeRelaunch(results[1], fresh, after(['Decks', 'No decks yet.']), {});
  assert.equal(lost.problems.length, 1);
  assert.match(lost.problems[0], /^ {2}lost {5}.*what it stored did not come back$/);
  // A test that wrote nothing has nothing to lose; one whose resources came back off this screen lost nothing either.
  assert.deepEqual(judgeRelaunch(results[0], fresh, after(['Decks', 'No decks yet.']), {}), { shows: [], problems: [], said: 'the first screen is a fresh launch\'s; that test wrote no storage' });
  assert.deepEqual(judgeRelaunch(results[1], fresh, after(['Decks', 'No decks yet.'], { decks: [{ id: '1' }] }), {}).problems, []);
  const slow = judgeRelaunch(results[1], fresh, after(['Decks']), { busy: ['decks'], failed: { cards: 'a refused shape' } });
  assert.deepEqual(slow.problems.map((p) => p.trim().split(/\s+/)[0]), ['loading', 'failed']);
});

// LLP 1116.007 D3.4: a test that pinned its date left data a month-filtered screen shows only under that date, so the
// relaunch is made under the test's launch facts and compared with a fresh launch under them; only a test whose facts
// are not the driver's own asks for that second fresh launch.
test('the relaunch keeps a test\'s pinned date, zone, locale and seed', () => {
  const defaults = { epoch: Date.parse('2026-01-01T00:00:00Z'), timeZone: 'UTC', locale: 'en-US', seed: 1 };
  const test = (launch) => ({ name: 'saves', failures: [], store: 's', end: { keep: true, resources: {}, ops: 3, launch } });
  assert.equal(pinnedLaunch(test(defaults), defaults), false);
  assert.equal(pinnedLaunch(test({ ...defaults, epoch: Date.parse('2026-10-12T12:00:00Z') }), defaults), true);
  assert.equal(pinnedLaunch(test({ ...defaults, timeZone: 'Pacific/Auckland' }), defaults), true);
  assert.equal(pinnedLaunch(test({ ...defaults, locale: 'fr-FR' }), defaults), true);
  assert.equal(pinnedLaunch(test({ ...defaults, seed: 7 }), defaults), true);
  assert.equal(pinnedLaunch(test({ ...defaults, media: {} }), defaults), false);
  assert.equal(pinnedLaunch(test({ ...defaults, media: { 'prefers-color-scheme': 'light' } }), defaults), false);
  const dark = { ...defaults, media: { 'prefers-color-scheme': 'dark', 'prefers-reduced-motion': 'reduce' } };
  assert.equal(pinnedLaunch(test(dark), defaults), true);
  assert.deepEqual(relaunchFacts(test(dark)).media, dark.media);
  assert.equal(pinnedLaunch(test({ ...defaults, permissions: {} }), defaults), false);
  const allowed = { ...defaults, permissions: { 'permission.notifications': 'granted' } };
  assert.equal(pinnedLaunch(test(allowed), defaults), true);
  assert.deepEqual(relaunchFacts(test(allowed)).permissions, allowed.permissions);

  assert.equal(pinnedLaunch({ name: 'saves', end: { keep: true } }, defaults), false); // a test run without launch facts

  // The relaunch under October is compared with a fresh launch under October: the month's title is October's in both, so
  // the entry's coming back, or its loss, is all that differs.
  const october = (month) => ({ texts: new Set(['October 2026', ...month]), resources: { month: { title: 'October 2026', count: month.length } }, slots: {}, ops: 1 });
  const saved = { ...test(defaults), end: { ...test(defaults).end, resources: october(['A fresh start.']).resources } };
  assert.deepEqual(judgeRelaunch(saved, october([]), october(['A fresh start.'])).problems, []);
  assert.equal(judgeRelaunch(saved, october([]), october([])).problems.length, 1);
});

// LLP 1116.009 D1: a `reload` relaunches at the virtual time the test had reached, and so does verify's relaunch; a test
// that only moved the clock pinned nothing, but its first screen may say another day, so the comparison is made at that day.
test('the relaunch starts at the date the test reached, which moves the comparison with it and pins nothing', () => {
  const defaults = { epoch: Date.parse('2026-01-01T00:00:00Z'), timeZone: 'UTC', locale: 'en-US', seed: 1 };
  const reached = defaults.epoch + 86_400_000;
  const test = (end) => ({ name: 'saves', failures: [], store: 's', end: { keep: true, resources: {}, ops: 3, launch: defaults, ...end } });
  assert.deepEqual(relaunchFacts(test({ reached })), { ...defaults, epoch: reached });
  assert.deepEqual(relaunchFacts(test({})), defaults); // a test run without a reached date relaunches as it launched
  assert.equal(movedClock(test({ reached })), true);
  assert.equal(movedClock(test({ reached: defaults.epoch })), false);
  assert.equal(movedClock(test({})), false);
  assert.equal(pinnedLaunch(test({ reached }), defaults), false);
});

test('the compiler\'s warnings: a group before the tests, by rule as findings are, counted as findings', () => {
  const warning = (n) => `app.contract:${n}:23 warning [lower-colour-one-scheme] \`#336699\` on \`color\` stays the same in dark mode`;
  const one = report({ host: 'web', built: null, compiler: [warning(25)], tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => []), shots: [], ms: 4000 });
  assert.deepEqual(one.lines, ['compiler: 1 warning', `  ${warning(25)}`, 'tests: 2 passed, 0 failed', 'check first screen · 390x844, 1280x900 · light, dark: no findings', 'open it: bun exact.mjs web (serves what verify checked)', 'verify: 1 problem (1 finding; the tests passed) in 4.0 s']);
  assert.equal(one.exit, 0);
  const many = report({ host: 'ios', built: { ms: 1200, said: ['iOS: app.contract changed; running the new plan on the existing build (no native rebuild)'], warnings: [] },
    compiler: Array.from({ length: 8 }, (_, i) => warning(i + 1)), tested: { none: true }, checks: [], shots: [], ms: 9000 });
  assert.deepEqual(many.lines.slice(1, 5), ['compiler: 8 warnings', '  lower-colour-one-scheme ×8', `    ${warning(1)}`, '    also app.contract:2:23; app.contract:3:23; app.contract:4:23; app.contract:5:23 and 3 more']);
  // Given one, the report names it, and `full` is every warning, one a line, for verify to write there.
  const listed = report({ host: 'ios', built: null, compiler: Array.from({ length: 8 }, (_, i) => warning(i + 1)), tested: { none: true }, checks: [], shots: [], ms: 9000, listed: '.exact/verify/ios-findings.txt' });
  assert.equal(listed.lines.at(-2), 'every finding, one a line: .exact/verify/ios-findings.txt');
  assert.deepEqual(listed.full.slice(1), Array.from({ length: 8 }, (_, i) => `  ${warning(i + 1)}`));
  assert.equal(many.lines.at(-1), 'verify: 8 problems (8 findings; the tests passed) in 9.0 s');
  assert.equal(many.lines.at(-2), 'open it: bun exact.mjs ios --run (launches what verify checked)');
  assert.equal(many.exit, 0);
});

// `forma-unreachable` names where the platform's own look stands: said, never counted (LLP 1121 D9, 2026-10-30).
test('a compiler warning that is information is said apart and not counted', () => {
  const note = 'app.contract:32:62 warning [forma-unreachable] accent-color on macOS switches: NSSwitch draws the system accent (the first at line 34; LLP 1121 D9)';
  const r = report({ host: 'web', built: null, compiler: [note], tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => []), shots: [], ms: 4000 });
  assert.deepEqual(r.lines.slice(0, 2), ['compiler: 1 note, not counted (the platform\'s own look stands there; LLP 1121 D9)', `  ${note}`]);
  assert.equal(r.lines.at(-1), 'verify: clean in 4.0 s');
  assert.equal(r.problems, 0);
});

// The compiler's text form says the SF Symbols only the web draws blank in one line (the euxy port's 21 hid its header
// warning); verify reads the build's JSON, so its count is every warning (22, not 2), each in the text form's line.
test('the compiler\'s warnings are read from the build\'s JSON, every one, in the text form\'s lines', () => {
  const cwd = '/work/app';
  const entry = (line, id, message, file = `${cwd}/app.contract`) => ({ id, severity: 'warning', message, file, line, col: 5, end_col: 9, related: [] });
  const symbol = (i) => entry(10 + i, 'lower-symbol-platform', i === 0
    ? 'symbol `sf/a` draws only on Apple, and the app ships web (app.json `host.web`), where it is blank. Declare an icon token'
    : `symbol \`sf/${i}\` is blank on web too: write \`symbol:add\`, the role, which draws on every host`);
  const entries = [
    entry(9, 'lower-header-unplaced', 'this `button` in this route\'s `header` is not shown on iOS'),
    entry(3, 'lower-symbol-alias', 'write `symbol:add`'),
    ...Array.from({ length: 20 }, (_, i) => symbol(i)),
    { ...entry(2, 'type-arity', '`f` takes 1 argument(s), given 2'), severity: 'error' },
  ];
  const said = warningsOfBuild(`${JSON.stringify(entries)}\n`, cwd);
  assert.equal(said.length, 22);
  assert.equal(said[0], 'app.contract:9:5 warning [lower-header-unplaced] this `button` in this route\'s `header` is not shown on iOS');
  assert.equal(said[2], 'app.contract:10:5 warning [lower-symbol-platform] symbol `sf/a` draws only on Apple, and the app ships web (app.json `host.web`), where it is blank. Declare an icon token');
  assert.equal(said.filter((w) => / warning \[lower-symbol-platform\] /.test(w)).length, 20);
  // The report counts them all, in the build's order.
  const r = report({ host: 'ios', built: null, compiler: said, tested: { none: true }, checks: [], shots: [], ms: 1000 });
  assert.equal(r.lines[0], 'compiler: 22 warnings');
  // Many findings are said by kind in the closing line (LLP 1143 D5); a compiler warning is no kind verify.accept takes.
  assert.equal(r.lines.at(-1), 'verify: 22 problems (22 findings: 20 lower-symbol-platform, 1 lower-header-unplaced, 1 lower-symbol-alias; the tests passed) in 1.0 s');
  assert.ok(!r.lines.some((l) => l.startsWith('most findings are')));
  // A file elsewhere, or none, is kept as given; a build with no JSON (Cargo failing to build the compiler, a text
  // build) still yields the warning lines in it.
  assert.deepEqual(warningsOfBuild(JSON.stringify([entry(1, 'x', 'm', '/elsewhere/a.contract'), entry(2, 'y', 'n', null)]), cwd), ['/elsewhere/a.contract:1:5 warning [x] m', '2:5 warning [y] n']);
  assert.deepEqual(warningsOfBuild(`error: could not compile\n${cwd}/app.contract:9:5 warning [lower-header-unplaced] text form\n`, cwd), ['app.contract:9:5 warning [lower-header-unplaced] text form']);
});

// An outside workspace carries every crates.io patch exact2 requires (LLP 1036.001 D2); Cargo says each one the app's
// graph does not use, on the runs that build, which flipped verify between clean and four problems.
test('the build\'s warnings leave out the unused patches exact2 requires, never the author\'s own', () => {
  const vendored = (name, dir = name) => `warning: patch \`${name} v0.11.1 (${resolve(import.meta.dir, '..', 'vendor', dir)})\` was not used in the crate graph`;
  const own = 'warning: patch `itoa v1.0.99 (/work/app/patches/itoa)` was not used in the crate graph';
  const moved = 'warning: patch `parley v0.11.1 (/work/app/patches/parley)` was not used in the crate graph';
  const output = [vendored('accesskit_windows', 'accesskit-windows'), vendored('fontique'), vendored('parley'), vendored('wgpu-hal'),
    'help: Check that the patched package version and available features are compatible', own, moved, 'warning: unused variable: `x`'].join('\n');
  assert.deepEqual(buildWarnings(output), [own, moved, 'warning: unused variable: `x`']);
});

// LLP 1116.010 D6: a screen survives a reload. Each test's end screen is reloaded where it stands and its texts compared;
// round 12's flashcards study screen reloaded into "0 / 0", focus-timer's settings into 25 and 5 over the saved 30 and 10.
// LLP 1116.011 D5: the first is a note (a session in progress lives in memory), the second a finding (a saved value came back different).
test('a reload: the texts a screen shows, what it forgives, and the note that names the route', () => {
  const node = (depth, props, extra = {}) => ({ id: 1, type: 'Text', depth, props, ...extra });
  const nodes = [
    node(0, { testId: 'app' }, { type: 'View' }),
    node(1, { text: 'Recall' }),
    node(1, { text: 'covered' }, { inactive: true }), // a screen under another is not shown
    node(1, { text: 'Saved!', accessibilityRole: 'status' }), // a live region says its message once
    node(2, { text: 'inside the region' }, { type: 'View' }),
    node(1, { testId: 'focus-minutes', value: '30' }, { type: 'TextInput' }),
    node(1, { testId: 'lock', accessibilityLabel: 'Locked', checked: true }, { type: 'Control' }),
    node(1, { text: '  ' }),
  ];
  assert.deepEqual(screenTexts(nodes), ['Recall', '30', 'Locked: on']);
  assert.deepEqual(screenTexts(nodes, new Set(['focus-minutes'])), ['Recall', 'Locked: on']); // a field left out by its id
  assert.deepEqual(screenTexts(undefined), []);

  // A field the test typed into is a draft, left out of the comparison, unless the app kept what it showed and the reloaded
  // field shows something it did not keep: focus-timer's settings came back as 25 over the saved 30, the water tracker's
  // refused 0 as the stored 2000, a saved bill as an empty field, a name the app never stored.
  const field = (testId, value) => node(1, { testId, value }, { type: 'TextInput' });
  const state = { slots: { focusMinutes: 30, draft: '', tab: 'home', today: 0 }, resources: { goal: { ml: 2000 }, items: [{ title: 'Milk', price: 100.5 }] } };
  assert.deepEqual([...storedTexts(state)].sort(), ['', '0', '100.5', '2000', '30', 'Milk', 'home'].sort());
  // What the app kept is what both its states hold: the settings form's draft slot says 30 before and the default 25 after.
  const states = { before: { ...state, slots: { ...state.slots, focusDraft: '30' } }, after: { ...state, slots: { ...state.slots, focusDraft: '25' } } };
  const was = [field('focus-minutes', '30'), field('goal', '0'), field('bill', '100.50'), field('name', 'x')];
  const now = [field('focus-minutes', '25'), field('goal', '2000'), field('bill', ''), field('name', '')];
  const touched = ['focus-minutes', 'goal', 'bill', 'name'];
  assert.deepEqual([...draftFields(was, now, touched, states)].sort(), ['goal', 'name']); // the stored 30 and 100.5 came back as 25 and nothing
  assert.deepEqual([...draftFields(was, now, ['goal', 'name'], states)].sort(), ['goal', 'name']);
  assert.deepEqual([...draftFields(was, now, [], states)], []); // a field the test never typed into is the app's to show
  assert.deepEqual([...draftFields(was, [], ['focus-minutes'], states)], []); // gone after: the stored text it showed is compared as lost
  const shown = (url, ...texts) => ({ url, texts });
  // Nothing differs; a running timer's clock face and the texts around it are masked; the date a test reached is pinned, so a date is the same.
  assert.equal(judgeReload(shown('/', 'Focus', '24:49', 'Last studied Oct 12, 2026'), shown('/', 'Focus', '25:00', 'Last studied Oct 12, 2026')), null);
  assert.equal(judgeReload(shown('/', 'Elapsed 01:02:03.5'), shown('/', 'Elapsed 00:00:00.0')), null);
  // A message that went (a toast, a validation error, an open dialog's words): texts taken away, none put in their place.
  assert.equal(judgeReload(shown('/new', 'New deck', 'Give your deck a name.'), shown('/new', 'New deck')), null);
  assert.equal(judgeReload(shown('/', 'Milk', 'Deleted', 'Undo'), shown('/', 'Milk')), null);
  // A route that reloads into another state: flashcards' study screen, focus-timer's settings, a draft that was kept in memory.
  const study = judgeReload(shown('/deck/1/study', 'Session complete', '0 / 1', 'Keep practicing.'), shown('/deck/1/study', 'Session complete', '0 / 0', 'Every card remembered.'));
  assert.deepEqual(study, { route: '/deck/1/study', lost: ['0 / 1', 'Keep practicing.'], gained: ['0 / 0', 'Every card remembered.'] });
  assert.equal(reloadNote(study, 'early finish'), '  note     /deck/1/study reloads into another state: "0 / 1", "Keep practicing." → "0 / 0", "Every card remembered." ("early finish")');
  assert.deepEqual(judgeReload(shown('/settings', 'Focus', '30', '10'), shown('/settings', 'Focus', '25', '5')).lost, ['30', '10']);
  const draft = judgeReload(shown('/', 'Squat', '5 × 135', 'Add set', 'Finish workout'), shown('/', 'Start workout'));
  assert.deepEqual([draft.lost.length, draft.gained], [4, ['Start workout']]);
  // More than a message gone with nothing back is a list that is empty now; a text that only appeared is a state too; so is a URL that moved.
  assert.deepEqual(judgeReload(shown('/', 'a', 'b', 'c', 'd'), shown('/')).lost, ['a', 'b', 'c', 'd']);
  assert.match(reloadNote(judgeReload(shown('/', 'a', 'b', 'c', 'd', 'e'), shown('/')), 'x'), /^ {2}note {5}\/ reloads into another state: loses "a", "b", "c", … \(2 more\) /);
  assert.match(reloadNote(judgeReload(shown('/', 'Home'), shown('/', 'Home', 'Welcome back')), 'x'), /: gains "Welcome back" /);
  assert.equal(judgeReload(shown('/settings', 'Home', 'x'), shown('/', 'Home', 'y')).now, '/');
  assert.equal(judgeReload(shown('/', 'Home'), shown('/other', 'Home')), null); // the same words on another URL are nothing to say
});

// LLP 1116.011 D5: a reload that changes the screen is a note; it is a finding only when a saved value came back different.
test('a reload: the persisted states, and the evidence that something saved was lost', () => {
  assert.deepEqual(persistedStates('/no/such/app'), []);
  const dir = mkdtempSync(resolve(tmpdir(), 'verify-persist-'));
  try {
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  state goal = 2000 persist\n  state last-seen = "" persist // kept\n  state draft = ""\n  state label = "persist"\n  state note = "x" // persist\n  state tab = "home"  persist  \n  state typed-goal: number = 8 persist\n  state saved: string[] = [] persist\n  state conversation = "" persist window // per tab\n  state typed: string = "persist"\n  view\n    text "x"\n');
    assert.deepEqual(persistedStates(dir), ['goal', 'last-seen', 'tab', 'typed-goal', 'saved', 'conversation']);
  } finally { rmSync(dir, { recursive: true, force: true }); }

  const node = (testId, value, extra = {}) => ({ id: 1, type: 'TextInput', depth: 1, props: { testId, value }, ...extra });
  const held = { slots: { persona: 'Grace', goal: 2000, saved: ['a', 'b'], round: 3 }, resources: { questions: [{ q: 'Capital of France?' }] } };
  const states = (before, after) => ({ before: { ...held, slots: { ...held.slots, ...before } }, after: { ...held, slots: { ...held.slots, ...after } } });
  const same = savedChanges({ persisted: ['persona', 'goal', 'saved'], states: states({}, { round: 0 }), nodes: { before: [], after: [] }, touched: [] });
  // A game in progress (round 3, a question on the screen) came back as round 0: memory, not a saved value.
  assert.deepEqual(same, []);
  // A persisted state that came back different: the saved persona overwritten, a list shortened.
  assert.deepEqual(savedChanges({ persisted: ['persona', 'goal', 'saved', 'gone'], states: states({}, { persona: 'Ada', saved: ['a'] }), nodes: { before: [], after: [] }, touched: [] }),
    [{ kind: 'state', name: 'persona', was: 'Grace', now: 'Ada' }, { kind: 'state', name: 'saved', was: ['a', 'b'], now: ['a'] }]);
  // A state that is not persisted is not judged, whatever it did.
  assert.deepEqual(savedChanges({ persisted: ['goal'], states: states({}, { persona: 'Ada', round: 0 }), nodes: { before: [], after: [] }, touched: [] }), []);
  // A field the test typed into that showed a kept value (the app holds 2000 both times) and shows another now: focus-timer's
  // settings. A draft (a value the app never held) and a field the test never touched are not saved values.
  const fields = savedChanges({ persisted: [], states: states({}, {}), touched: ['goal', 'draft'],
    nodes: { before: [node('goal', '2000'), node('draft', 'half-typed'), node('name', '2000')], after: [node('goal', '25'), node('draft', ''), node('name', '25')] } });
  assert.deepEqual(fields, [{ kind: 'field', id: 'goal', was: '2000', now: '25' }]);
  // A field that is gone after the reload is another screen, which the note says; it is not a saved value changed.
  assert.deepEqual(savedChanges({ persisted: [], states: states({}, {}), touched: ['goal'], nodes: { before: [node('goal', '2000')], after: [] } }), []);

  const finding = { route: '/settings', lost: ['2000'], gained: ['25'], saved: [...fields, { kind: 'state', name: 'persona', was: 'Grace', now: 'Ada' }] };
  assert.equal(reloadLine(finding, 'goal is saved'), '  reload   /settings a saved value came back different: the field "goal" showed "2000", which the app holds, and shows "25"; the saved state `persona` was "Grace" and is "Ada"; a reload must bring back what was saved ("goal is saved")');
  assert.match(reloadLine({ ...finding, now: '/' }, 'x'), /^ {2}reload {3}\/settings, landing on \/, a saved value came back different: /);
  assert.match(reloadLine({ route: '/', lost: [], gained: [], saved: [{ kind: 'state', name: 'saved', was: ['a', 'b'], now: undefined }] }, 'x'), /the saved state `saved` was "\[\\"a\\",\\"b\\"\]" and is "none"/);
});

test('the report: each test end reloaded; a saved value lost is a finding once a route and change, any other change a note', () => {
  const finding = { route: '/settings', lost: ['30'], gained: ['25'], saved: [{ kind: 'field', id: 'focus-minutes', was: '30', now: '25' }] };
  const note = { route: '/deck/1/study', lost: ['0 / 1'], gained: ['0 / 0'] };
  const base = { host: 'web', built: null, tested: { passed: 3, failed: 0, results: [] }, checks: runs(() => []), shots: [], ms: 4000 };
  const same = report({ ...base, tested: { passed: 2, failed: 0, results: [] },
    reloads: [{ test: 'a', ran: true, finding: null, note: null }, { test: 'b', ran: true, finding: null }, { test: 'drafts', ran: false }] });
  assert.deepEqual(same.lines.slice(1, 3), ['check first screen · 390x844, 1280x900 · light, dark: no findings', 'reload 2 test ends: the same screen after each']);
  assert.equal(same.lines.at(-1), 'verify: clean in 4.0 s');
  // Two tests ending on one route with one saved value lost name it once, the first test; the finding counts, and fails nothing.
  const found = report({ ...base, reloads: [{ test: 'sets the goal', ran: true, finding }, { test: 'sets it twice', ran: true, finding }, { test: 'adds', ran: true, finding: null, note: null }] });
  assert.deepEqual(found.lines.slice(2, 4), ['reload 3 test ends: 1 finding', reloadLine(finding, 'sets the goal')]);
  assert.equal(found.lines.at(-1), 'verify: 1 problem (1 finding; the tests passed) in 4.0 s');
  assert.equal(found.exit, 0);
  // A screen that reloaded into another state is a note under its own heading, with the advice once; it counts for nothing.
  const noted = report({ ...base, reloads: [{ test: 'finishes early', ran: true, finding: null, note }, { test: 'finishes twice', ran: true, finding: null, note }, { test: 'adds', ran: true, finding: null, note: null }] });
  assert.deepEqual(noted.lines.slice(2, 6), [
    'reload 3 test ends: no findings',
    'reload note: 1 screen reloads into another state (not counted)',
    reloadNote(note, 'finishes early'),
    '  a saved value must survive a reload; a game or a draft in progress may not',
  ]);
  assert.equal(noted.lines.at(-1), 'verify: clean in 4.0 s');
  assert.equal(noted.problems, 0);
  // Both: the finding counts, the note does not.
  const both = report({ ...base, reloads: [{ test: 'plays', ran: true, finding: null, note }, { test: 'sets the goal', ran: true, finding }] });
  assert.deepEqual(both.lines.slice(2, 7), ['reload 2 test ends: 1 finding', reloadLine(finding, 'sets the goal'), 'reload note: 1 screen reloads into another state (not counted)', reloadNote(note, 'plays'), '  a saved value must survive a reload; a game or a draft in progress may not']);
  assert.equal(both.lines.at(-1), 'verify: 1 problem (1 finding; the tests passed) in 4.0 s');
  // Notes past the shown ones are counted, not listed.
  const many = report({ ...base, reloads: Array.from({ length: 8 }, (_, i) => ({ test: `t${i}`, ran: true, finding: null, note: { route: `/r${i}`, lost: ['a'], gained: ['b'] } })) });
  assert.ok(many.lines.includes('reload note: 8 screens reload into another state (not counted)') && many.lines.includes('  … and 2 more (verify --json lists them all)'), many.lines.join('\n'));
  assert.equal(many.problems, 0);
  const stuck = report({ ...base, tested: { passed: 1, failed: 0, results: [] },
    reloads: [{ test: 'saves', ran: true, error: 'reload: the app\'s storage did not finish before the restart: x\nmore' }] });
  assert.deepEqual(stuck.lines.slice(2, 4), ['reload 1 test end: 1 finding', '  reload   "saves": could not reload the end screen: reload: the app\'s storage did not finish before the restart: x']);
  // The iOS report has no end-route reload: relaunch uses its launch location, defaulting to the manifest's `start_url`.
  assert.ok(!report({ ...base, host: 'ios', reloads: [{ test: 'a', ran: false }] }).lines.some((l) => l.startsWith('reload')));
});

// LLP 1116.010 D5: what the host refused while the app ran is in the journal (and, on iOS, the host's stderr); verify shows it first.
test('run-time refusals: found in the journal and the host\'s lines, shown first, counted as findings', () => {
  const swipe = 'swipeContent on #243 is refused: "delete-1" names no one descendant of it; a row needs one full-size descendant and uniquely named descendant press controls with accessible names';
  assert.deepEqual(refusalsOf({
    lines: ['t=0 boot: 15 nodes, epoch 1', `t=12 ${swipe}`, 't=40 saveFile: refused: no app file to copy', 't=41 saveFile: refused: no app file to copy', 't=50 modal dismissal refused: closedby is none', 't=60 back refused: the Back control is disabled',
      // A fetch a test's `fail fetch` refused, as the JS target and the runner journal it, is the test's design; a
      // driver fault that stopped presence is not a fetch, and is still said.
      't=70 refused reply details; wall 0 ms: fetch failed (driver fault): http://127.0.0.1:8787/planets/5',
      't=71 fulfil 4 (details) [network: fetch failed (driver fault): http://127.0.0.1:8787/planets/5] refused: Refused("network")',
      't=72 presence room: join: refused by a driver fault'],
    host: [`app: exact: ${swipe}`, 'console.error: Failed to load resource: net::ERR_CONNECTION_REFUSED', 'app: exact: showModal confirm refused: no dialog or popover has that id'],
  }), [swipe, 'saveFile: refused: no app file to copy', 'presence room: join: refused by a driver fault', 'showModal confirm refused: no dialog or popover has that id']);
  assert.deepEqual(refusalsOf({}), []);
  const refused = [{ line: swipe, where: ['first screen', 'test "adds"', 'relaunch'] }, { line: 'saveFile: refused: no app file to copy', where: ['test "saves"'] }];
  const r = report({ host: 'ios', built: { ms: 900, said: [], warnings: [] }, tested: { passed: 1, failed: 0, results: [] }, checks: runs(() => []), shots: [], ms: 4000, refused });
  assert.deepEqual(r.lines.slice(0, 3), [
    'refused at run time: 2 (the host\'s journal, \'logs\'; each is a call or a wiring the app got wrong)',
    `  ${swipe} (first screen, test "adds" and 1 more)`,
    '  saveFile: refused: no app file to copy (test "saves")',
  ]);
  assert.equal(r.lines[3], 'built ios (0.9 s)');
  assert.equal(r.lines.at(-1), 'verify: 2 problems (2 findings; the tests passed) in 4.0 s');
  assert.equal(r.exit, 0);
});

test('check\'s text splits by scheme, counting what its own cap left out', () => {
  const text = ['check web · light: 13 findings', ...Array.from({ length: 12 }, (_, i) => `  target   button#${i} [0,0 20×20]: small`), '  … and 1 more (--json lists them all)', 'check web · dark: no findings (text fits)'].join('\n');
  const [light, dark] = groups(text);
  assert.equal(light.lines.length, 12);
  assert.equal(light.hidden, 1);
  assert.deepEqual([dark.lines, dark.hidden], [[], 0]);
  // Advice (LLP 1116.004 D1.3) is kept apart, never a finding: a check with only advice is clean.
  const [wide] = groups('check web · light: no findings (text fits)\n  advice   tabs: a bottom tab bar 1280 px wide');
  assert.deepEqual([wide.lines, wide.advice], [[], ['  advice   tabs: a bottom tab bar 1280 px wide']]);
  const r = report({ host: 'web', built: { ms: 1000, said: [], warnings: [] }, compiler: [], tested: { passed: 1, failed: 0, results: [] },
    checks: [{ size: [1280, 900], scheme: 'light', lines: [], hidden: 0, advice: wide.advice }], shots: [], ms: 2000 });
  assert.equal(r.lines.at(-1), 'verify: clean in 2.0 s');
  assert.ok(r.lines.includes('  advice   tabs: a bottom tab bar 1280 px wide'));
});

// The handle spans files and later verify passes; closing a client does not empty a backend.
test.skipIf(!!chromium().unavailable).each([true, false])('owned servers start each test empty across files, replay and tour (database: %s)', async (database) => {
  const parent = mkdtempSync(resolve(tmpdir(), 'exact-test-isolation-'));
  const { startServer } = await import('./verify.mjs');
  const { runTests } = await import('./agent-test.mjs');
  try {
    const dir = resolve(parent, database ? 'database' : 'memory');
    createApp(dir); applyPattern(dir, 'rest');
    const port = onPort(dir);
    const test = (name) => `test "${name}"\n  expect state lib.items.length == 0\n  request POST "/items" {"title":"Milk"} as ada\n  clock +4000\n  clock data\n  expect state lib.items.length == 1\n  reload\n  expect state lib.items.length == 1\n`;
    const file = resolve(dir, 'app.test.contract'), second = resolve(dir, 'other.test.contract');
    writeFileSync(file, test('first writes') + test('second starts empty'));
    writeFileSync(second, 'test "another file starts empty"\n  expect state lib.items.length == 0\n');
    if (!database) {
      writeFileSync(resolve(dir, 'server.py'), `import http.server, json, os, signal\nitems = []\nclass Handler(http.server.BaseHTTPRequestHandler):\n def log_message(self, *args): pass\n def do_GET(self):\n  self.send_response(200); self.send_header('Access-Control-Allow-Origin', '*'); self.end_headers(); self.wfile.write(json.dumps(items).encode())\n def do_POST(self):\n  self.rfile.read(int(self.headers.get('Content-Length', 0))); items.append(dict(id=len(items)+1,title='Milk',notes='',locked=0)); self.do_GET()\n def do_OPTIONS(self):\n  self.send_response(204); self.send_header('Access-Control-Allow-Origin', '*'); self.send_header('Access-Control-Allow-Headers', '*'); self.send_header('Access-Control-Allow-Methods', 'GET, POST, OPTIONS'); self.end_headers()\nhttp.server.HTTPServer.allow_reuse_address = True\n# The launcher exits on TERM; this child proves group-wide escalation still reaches it.\nsignal.signal(signal.SIGTERM, signal.SIG_IGN)\nhttp.server.HTTPServer(('127.0.0.1', int(os.environ['PORT'])), Handler).serve_forever()\n`);
      writeFileSync(resolve(dir, 'launcher.py'), `import os, subprocess, sys\nchild = subprocess.Popen([sys.executable, 'server.py'])\nopen('.exact/child.pid', 'w').write(str(child.pid))\nchild.wait()\n`);
      const manifest = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ ...manifest, server: { database: false }, commands: { server: ['python3', 'launcher.py'] } }));
    }
    let running;
    try {
      const built = spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), 'web-build'], { cwd: dir, encoding: 'utf8', timeout: 240_000 });
      assert.equal(built.status, 0, built.stdout + built.stderr);
      running = await startServer(dir, appServer(dir), 'test');
      const drive = (file, options = {}) => runTests({ host: 'web', app: dir, file, running, ...options });
      for (const [fileToRun, options] of [[file, {}], [second, {}], [file, { only: 'first writes' }], [second, { atStep: async () => {} }]]) {
        const r = await drive(fileToRun, options);
        assert.equal(r.failed, 0, JSON.stringify(r.results));
        assert.equal(r.passed, options.only || fileToRun === second ? 1 : 2);
      }
      await running.stop(); running = null;
      assert.equal(await fetch(`http://127.0.0.1:${port}`).then(() => true, () => false), false);
      assert.equal(existsSync(resolve(dir, `.exact/test/p${port}/owner`)), false);
      for (const verb of ['test', 'verify']) {
        const r = spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), verb, 'web', ...(verb === 'verify' ? ['--json'] : [])],
          { cwd: dir, encoding: 'utf8', timeout: 240_000, env: { ...process.env, EXACT_FEEDBACK: '0' } });
        assert.equal(r.status, 0, r.stdout + r.stderr);
        if (verb === 'test') assert.match(r.stdout, /2 passed, 0 failed/);
        else {
          const verdict = JSON.parse(r.stdout);
          assert.equal(verdict.tests.passed, 3, r.stdout);
          assert.equal(verdict.relaunch.test, 'second starts empty');
          assert.deepEqual(verdict.relaunch.problems, [], r.stdout);
        }
      }
    } finally {
      await running?.stop();
      if (!database && existsSync(resolve(dir, '.exact/child.pid'))) try { process.kill(Number(readFileSync(resolve(dir, '.exact/child.pid'), 'utf8')), 'SIGKILL'); } catch {}
    }
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 300_000);

// The rest pattern, verified as a builder would with a data.db of their own: verify runs its server on an empty
// database and leaves theirs as it was; with their dev server up it refuses in one line and leaves that one running.
test.skipIf(!!chromium().unavailable)('verify on a server app: its own server on an empty database, the builder\'s data untouched, a dev server refused', async () => {
  const parent = mkdtempSync(resolve(tmpdir(), 'exact-verify-server-'));
  try {
    const dir = resolve(parent, 'shared-list');
    createApp(dir);
    applyPattern(dir, 'rest');
    const port = onPort(dir); // a port of its own: other runs on this machine may hold 8787
    const { Database } = await import('bun:sqlite');
    const theirs = new Database(resolve(dir, 'data.db'));
    theirs.run('CREATE TABLE items (id INTEGER PRIMARY KEY, title TEXT NOT NULL, notes TEXT NOT NULL, by TEXT NOT NULL, locked INTEGER NOT NULL DEFAULT 0)');
    theirs.run("INSERT INTO items (title, notes, by) VALUES ('Theirs', '', 'Ada')");
    theirs.close();
    const before = readFileSync(resolve(dir, 'data.db'));
    const verify = () => { const r = spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), 'verify'], { cwd: dir, encoding: 'utf8', timeout: 240_000, env: { ...process.env, EXACT_FEEDBACK: '0' } }); return { ...r, lines: r.stdout.trim().split('\n') }; };
    const clean = verify();
    assert.equal(clean.status, 0, clean.stdout + clean.stderr);
    assert.equal(clean.lines[0], `server: bun server.ts at http://127.0.0.1:${port}, on an empty database for each test (.exact/verify/p${port}/db.sqlite, removed after)`, clean.stdout);
    assert.ok(clean.lines.includes('tests: 3 passed, 0 failed'), clean.stdout);
    // The rest pattern's test ends on an empty list as Grace: the relaunch holds its persona, not new rows.
    assert.match(clean.stdout, /^relaunch on .*: its state holds what the test left/m);
    assert.doesNotMatch(clean.stdout, /^ +lost /m);
    assert.ok(readFileSync(resolve(dir, 'data.db')).equals(before), 'the builder\'s data.db is as it was');
    assert.deepEqual(['data.db-wal', `.exact/verify/p${port}/db.sqlite`].filter((f) => existsSync(resolve(dir, f))), []);
    // LLP 1116.007 D2: test and an app's API-test wrapper share the server the wrapper starts.
    const plain = (verb = 'test') => spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), verb, 'web'], { cwd: dir, encoding: 'utf8', timeout: 240_000, env: { ...process.env, EXACT_FEEDBACK: '0' } });
    const tested = plain();
    assert.equal(tested.status, 0, tested.stdout + tested.stderr);
    assert.match(tested.stderr, new RegExp(`^test: bun server\\.ts at http://127\\.0\\.0\\.1:${port}, on an empty database for each test \\(\\.exact/test/p${port}/db\\.sqlite, removed after\\)$`, 'm'));
    assert.match(tested.stdout, /^3 passed, 0 failed$/m);
    assert.ok(readFileSync(resolve(dir, 'data.db')).equals(before), 'test leaves the builder\'s data.db as it was');
    writeFileSync(resolve(dir, 'test.mjs'), "const { withAppServer } = await import(`${process.env.EXACT}/scripts/verify.mjs`);\nconst built = await Bun.spawn(['bun', 'exact.mjs', 'web-build'], { cwd: import.meta.dir, stdio: ['inherit', 'inherit', 'inherit'] }).exited;\nif (built) process.exit(built);\nprocess.exit(await withAppServer(import.meta.dir, () =>\n  Bun.spawn(['bun', 'exact.mjs', 'test', ...process.argv.slice(2)], { cwd: import.meta.dir, stdio: ['inherit', 'inherit', 'inherit'] }).exited));\n");
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ ...JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8')), commands: { 'api-test': ['bun', 'test.mjs'] } }, null, 2));
    writeFileSync(resolve(dir, 'app.test.contract'), 'test "the wrapper’s server"\n  expect tree has "empty-add"\n');
    const old = plain('api-test');
    assert.equal(old.status, 0, old.stdout + old.stderr);
    assert.match(old.stdout, /^1 passed, 0 failed$/m);
    assert.deepEqual(['data.db-wal', `.exact/test/p${port}/db.sqlite`, `.exact/api-test/p${port}/db.sqlite`, `.exact/api-test/p${port}/owner`].filter((f) => existsSync(resolve(dir, f))), []);
    // Their dev server (started here, so this test may stop it) holds the port: one line naming it, and it runs on.
    const dev = Bun.spawn([process.execPath, 'server.ts'], { cwd: dir, stdout: 'ignore', stderr: 'ignore' });
    try {
      for (let i = 0; !(await fetch(`http://127.0.0.1:${port}/health`).then((r) => r.ok, () => false)); i++) { assert.ok(i < 100, 'the dev server answers'); await Bun.sleep(100); }
      const refused = verify();
      assert.equal(refused.status, 1, refused.stdout + refused.stderr);
      assert.deepEqual([refused.stdout, refused.stderr.trim().split('\n').length], ['', 1], refused.stdout + refused.stderr); // one line, on stderr
      assert.match(refused.stderr, new RegExp(`^verify: http://127\\.0\\.0\\.1:${port} already answers \\(pid ${dev.pid}: .*server\\.ts\\), and the tests would write into that server's database: run on an alternate port \\(PORT=<free> or --backend http://127\\.0\\.0\\.1:<free>\\), or stop it \\(kill ${dev.pid}\\) and run this again, which starts server\\.ts itself on an empty one$`, 'm'));
      assert.equal(dev.exitCode, null, 'the dev server runs on');
      const held = plain();
      assert.equal(held.status, 1, held.stdout + held.stderr);
      assert.match(held.stderr, new RegExp(`^test: http://127\\.0\\.0\\.1:${port} already answers \\(pid ${dev.pid}: .*server\\.ts\\)`, 'm'));
      assert.equal(dev.exitCode, null, 'the dev server runs on');
    } finally { dev.kill(); await dev.exited; }
    // LLP 1116.008 D1: a server.ts that hardcodes its database stops both before a server starts: one line on
    // stderr naming the entry and the fix, a non-zero exit, no output, and no server started.
    const server = readFileSync(resolve(dir, 'server.ts'), 'utf8');
    writeFileSync(resolve(dir, 'server.ts'), server.replace("process.env.DB ?? 'data.db'", "'data.db'"));
    const line = /^(test|verify): server\.ts does not read its database's path from DB, so it cannot be run on an empty one: write new Database\(process\.env\.DB \?\? 'data\.db'\) in it .*app\.json: "commands": \{ "server": \["bun", "server\/index\.ts"\] \}\n$/m;
    for (const r of [plain(), verify()]) {
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.deepEqual([r.stdout, line.test(r.stderr)], ['', true], r.stdout + r.stderr);
    }
    assert.deepEqual([`.exact/test/p${port}/db.sqlite`, `.exact/verify/p${port}/db.sqlite`].filter((f) => existsSync(resolve(dir, f))), []); // nothing started
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 300_000);

// LLP 1116.008 D1: `agent` starts the app's server for a drive when nothing answers where app.ts calls it, on a database of
// its own, and the last of several overlapping drives stops it; a server the builder runs is used and left running.
test('agent\'s server: started on a database of its own, shared by overlapping drives, stopped by the last, the builder\'s left alone', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-drive-server-'));
  const probe = Bun.serve({ port: 0, fetch: () => new Response('') }), port = probe.port;
  probe.stop(true);
  const url = `http://127.0.0.1:${port}`, up = () => fetch(`${url}/health`).then((r) => r.ok, () => false);
  const serving = "import { Database } from 'bun:sqlite';\nconst db = new Database(process.env.DB!);\nBun.serve({ hostname: '127.0.0.1', port: Number(process.env.PORT ?? " + port + "), routes: { '/health': () => new Response('ok') } });\n";
  // One drive, as agent.mjs makes it: its own process, ending when its stdin does.
  const script = `const { driveServer } = await import(${JSON.stringify(resolve(import.meta.dir, 'verify.mjs'))});
    let served;
    try { served = await driveServer(process.argv[1], process.argv[2] === '-' ? undefined : process.argv[2], undefined, { fresh: process.argv[3] === 'fresh' }); }
    catch (e) { console.log(e.message); process.exit(0); }
    console.log('up');
    for await (const line of console) break;
    await served?.stop();
    console.log('stopped');`;
  const drive = (storage, fresh = '') => {
    const child = Bun.spawn([process.execPath, '-e', script, dir, storage, fresh], { stdin: 'pipe', stdout: 'pipe', stderr: 'pipe' }), lines = child.stdout.values()[Symbol.asyncIterator]();
    const next = async () => new TextDecoder().decode((await lines.next()).value).trim();
    return { child, next, said: () => new Response(child.stderr).text(), end: async () => { child.stdin.write('\n'); await child.stdin.flush(); return next(); } };
  };
  try {
    mkdirSync(dir, { recursive: true });
    writeFileSync(resolve(dir, 'app.ts'), `export const API = '${url}';\n`);
    mkdirSync(resolve(dir, '.exact'), { recursive: true });
    writeFileSync(resolve(dir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', resolve(dir, 'app.ts')]], types: [] }));
    // Without a server entry there is nothing to start; one that does not read DB is refused, as test refuses it.
    const { driveServer } = await import('./verify.mjs');
    assert.equal(await driveServer(dir, 's'), null);
    writeFileSync(resolve(dir, 'server.ts'), "Bun.serve({ port: 1 });\n");
    await assert.rejects(driveServer(dir, 's'), /^Error: agent: server\.ts does not read its database's path from DB/);
    writeFileSync(resolve(dir, 'server.ts'), serving);
    assert.deepEqual([await up(), existsSync(resolve(dir, '.exact/agent-server'))], [false, false]);

    // Two drives that overlap: the first starts it on its storage's database, the second uses it and says whose it is.
    const a = drive('one');
    assert.equal(await a.next(), 'up');
    const b = drive('two');
    assert.equal(await b.next(), 'up');
    assert.equal(await up(), true);
    assert.equal(await a.end(), 'stopped');
    await Bun.sleep(300);
    assert.equal(await up(), true, 'the server runs on for the drive still using it');
    assert.equal(await b.end(), 'stopped');
    await Bun.sleep(100);
    assert.equal(await up(), false, 'the last drive out stops it');
    assert.equal(await a.said(), `agent: started server.ts at ${url} for this drive (database .exact/agent/one/db.sqlite, kept for --storage one); stopped after\n`);
    assert.equal(await b.said(), `agent: server.ts at ${url} is another drive's, on its database (.exact/agent/one/db.sqlite); this drive uses it\n`);
    assert.deepEqual(['.exact/agent/one/db.sqlite', '.exact/agent-server'].map((f) => existsSync(resolve(dir, f))), [true, false]);

    // A store asked empty (a compare, --reset-storage): refused while another drive uses the server, which runs on for
    // it; alone, its database is emptied before the server starts.
    const kept = drive('two');
    assert.equal(await kept.next(), 'up');
    const early = drive('one', 'fresh');
    assert.match(await early.next(), /^agent: --storage one is to start empty, but another drive \(pid \d+\) is using http:\/\/127\.0\.0\.1:\d+, the app server, on its database: let it end, or name another store$/);
    assert.equal(await up(), true);
    assert.equal(await kept.end(), 'stopped');
    await Bun.sleep(100);
    writeFileSync(resolve(dir, '.exact/agent/one/db.sqlite-journal'), 'left');
    const fresh = drive('one', 'fresh');
    assert.equal(await fresh.next(), 'up');
    assert.equal(existsSync(resolve(dir, '.exact/agent/one/db.sqlite-journal')), false);
    assert.equal(await fresh.end(), 'stopped');
    await Bun.sleep(100);
    assert.equal(await up(), false);

    // Two that start together: one starts it, the other waits and uses it.
    const [d, e] = [drive('four'), drive('five')];
    assert.deepEqual([await d.next(), await e.next(), await up()], ['up', 'up', true]);
    assert.equal(await d.end(), 'stopped');
    assert.equal(await e.end(), 'stopped');
    await Bun.sleep(100);
    const said = [await d.said(), await e.said()];
    assert.deepEqual([await up(), said.filter((l) => l.includes('started server.ts')).length, said.filter((l) => l.includes('is another drive\'s')).length], [false, 1, 1], said.join());

    // Without a storage name: an empty database, gone after.
    const c = drive('-');
    assert.equal(await c.next(), 'up');
    assert.equal(existsSync(resolve(dir, '.exact/agent-server/db.sqlite')), true);
    assert.equal(await c.end(), 'stopped');
    assert.match(await c.said(), /^agent: started server\.ts at \S+ for this drive \(an empty database\); stopped after\n$/);
    assert.deepEqual([await up(), existsSync(resolve(dir, '.exact/agent-server'))], [false, false]);

    // The builder's own server answers: used, said in one line naming it, and still running after.
    const theirs = Bun.spawn([process.execPath, 'server.ts'], { cwd: dir, env: { ...process.env, DB: resolve(dir, 'theirs.db') }, stdout: 'ignore', stderr: 'ignore' });
    try {
      for (let i = 0; !(await up()); i++) { assert.ok(i < 100, 'their server answers'); await Bun.sleep(100); }
      const d = drive('three');
      assert.equal(await d.next(), 'up');
      assert.equal(await d.end(), 'stopped');
      const named = await d.said();
      assert.ok(named.startsWith(`agent: ${url} already answers (pid ${theirs.pid}: `), named);
      assert.ok(named.endsWith('), a server no drive started: this drive uses it and its data, not a database of its own; stop it to have the drive start server.ts itself\n'), named);
      assert.deepEqual([await up(), theirs.exitCode], [true, null]);
      // Asked empty, a drive is refused rather than writing into theirs.
      assert.match(await drive('three', 'fresh').next(), /but something already answers at /);
      assert.deepEqual([await up(), theirs.exitCode], [true, null]);
    } finally { theirs.kill(); await theirs.exited; }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

// The same on a real drive, in Chrome: the rest pattern's server started where no one runs it, the data one drive wrote
// there for the next on the same --storage, and nothing left running.
test.skipIf(!!chromium().unavailable)('agent on a server app: its server for the drive, on the storage\'s own database', async () => {
  const parent = mkdtempSync(resolve(tmpdir(), 'exact-agent-server-'));
  try {
    const dir = resolve(parent, 'shared-list');
    createApp(dir);
    applyPattern(dir, 'rest');
    const port = onPort(dir), url = `http://127.0.0.1:${port}`;
    const agent = (...args) => spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), 'agent', 'web', ...args], { cwd: dir, encoding: 'utf8', timeout: 240_000, env: { ...process.env, EXACT_FEEDBACK: '0' } });
    const started = (storage) => new RegExp(`^agent: started server\\.ts at ${url} for this drive \\(database \\.exact/agent/${storage}/db\\.sqlite, kept for --storage ${storage}\\); stopped after$`, 'm');
    const added = agent('--storage', 's1', 'clock data', 'tap add-item', 'clock settle', 'type add-title Milk', 'tap add-save', 'clock data', 'state lib.items.0.title');
    assert.equal(added.status, 0, added.stdout + added.stderr);
    assert.match(added.stderr, started('s1'));
    assert.match(added.stdout, /^"Milk"$/m);
    assert.equal(await fetch(`${url}/health`).then((r) => r.ok, () => false), false, 'stopped after');
    assert.ok(existsSync(resolve(dir, '.exact/agent/s1/db.sqlite')) && !existsSync(resolve(dir, '.exact/agent-server')));
    // The next drive on the name sees it; another name, and none, do not.
    const again = agent('--storage', 's1', 'clock data', 'state lib.items.0.title');
    assert.match(again.stdout, /^"Milk"$/m, again.stdout + again.stderr);
    for (const flags of [['--storage', 's2'], []]) {
      const other = agent(...flags, 'clock data', 'state lib.items');
      assert.match(other.stdout, /^\[\]$/m, other.stdout + other.stderr);
    }
    // A server the builder runs is used, said so, and runs on.
    const theirs = Bun.spawn([process.execPath, 'server.ts'], { cwd: dir, stdout: 'ignore', stderr: 'ignore' });
    try {
      for (let i = 0; !(await fetch(`${url}/health`).then((r) => r.ok, () => false)); i++) { assert.ok(i < 100, 'their server answers'); await Bun.sleep(100); }
      const used = agent('--storage', 's3', 'clock data', 'state lib.items');
      assert.equal(used.status, 0, used.stdout + used.stderr);
      assert.deepEqual(used.stderr.match(/^agent: .*$/gm), [`agent: ${url} already answers (pid ${theirs.pid}: ${used.stderr.match(/\(pid \d+: ([^)]*)\)/)?.[1]}), a server no drive started: this drive uses it and its data, not a database of its own; stop it to have the drive start server.ts itself`]);
      assert.equal(theirs.exitCode, null, 'their server runs on');
    } finally { theirs.kill(); await theirs.exited; rmSync(resolve(dir, 'data.db'), { force: true }); }
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 300_000);

// A new app, built and driven as a builder would: clean; a failing test fails it; a finding does not; a
// compiler warning reaches the builder from `test web`'s build and from verify, and a clean app says none.
test.skipIf(!!chromium().unavailable)('verify on a new app: clean, a failing test, a check finding, a compiler warning, --json', () => {
  const parent = mkdtempSync(resolve(tmpdir(), 'exact-verify-'));
  try {
    const dir = resolve(parent, 'field-log');
    createApp(dir);
    const exact = (verb, ...args) => {
      // EXACT_FEEDBACK=0: no feedback nudge after the command, whose stderr is compared whole.
      const r = spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), verb, ...args], { cwd: dir, encoding: 'utf8', timeout: 180_000, env: { ...process.env, EXACT_FEEDBACK: '0' } });
      return { ...r, lines: r.stdout.trim().split('\n') };
    };
    const verify = (...args) => exact('verify', ...args);
    const warned = (text) => text.split('\n').filter((l) => / warning \[/.test(l));
    // The build `test web` runs first says its count, and here names nothing; its drive's stdout is the tests'.
    const quiet = exact('test', 'web');
    assert.equal(quiet.status, 0, quiet.stdout + quiet.stderr);
    assert.match(quiet.stderr, /app\.css \d+ B, 0 warnings$/m);
    assert.deepEqual([warned(quiet.stderr), warned(quiet.stdout)], [[], []]);
    const clean = verify('--shots', 'out/shots');
    assert.equal(clean.status, 0, clean.stdout + clean.stderr);
    // Verify builds into a publication of its own, so its report starts with that build.
    assert.match(clean.lines[0], /^built web \(/, clean.stdout);
    assert.ok(clean.lines.length <= 11, clean.stdout);
    assert.ok(clean.lines.includes("largest text size (root font size 53 px at 390x844, iOS's body at its largest), 5 screens: nothing spills"), clean.stdout); // 4, and 1 the tests pass through
    assert.ok(!clean.lines.some((l) => l.startsWith('compiler:')), clean.stdout);
    assert.ok(clean.lines.includes('tests: 2 passed, 0 failed'), clean.stdout);
    assert.ok(clean.lines.includes('check first screen, 2 test ends, relaunch · 390x844, 1280x900 · light, dark: no findings'), clean.stdout);
    assert.ok(clean.lines.includes('tree --ax first screen, 2 test ends, relaunch: no findings'), clean.stdout); // LLP 1166.002 D1
    // The starter keeps nothing: the relaunch on the second test's store opens as a fresh launch does, and says so.
    assert.match(clean.stdout, /^relaunch on "the header's button likes it"'s store \(\d+\.\d s of real time\): the first screen is a fresh launch's; that test wrote no storage$/m);
    assert.match(clean.lines.at(-1), /^verify: clean in \d+\.\d s; contract verify: done; 0 findings; properties: 0 held, 0 false, 0 counted only, 0 not exercised; \d+ suggested properties .*; report and receipt: \.exact\/verify\/properties\.txt$/);
    assert.equal(clean.lines.at(-2), 'open it: bun exact.mjs web (serves what verify checked)'); // how a person opens it, with no dev server of the builder's own
    const properties = resolve(dir, '.exact/verify/properties.txt'), full = readFileSync(properties, 'utf8');
    assert.match(full, /^Observed over .*not proved/m);
    assert.match(full, /^(always|after|never) /m);
    assert.match(full, /^verify receipt — reproduce: contract verify .*app\.contract /m);
    assert.match(full, /^ {2}app sha256:.*tests sha256:.*embedding sha256:/m);
    assert.match(full, /^ {2}suggestions: .* printed; .* dropped/m);
    assert.doesNotMatch(clean.stdout, /^verify receipt|^Observed over/m);
    for (const [w, h] of SIZES) for (const scheme of ['light', 'dark']) assert.ok(existsSync(resolve(dir, `.exact/verify/web-${w}x${h}-${scheme}.png`)), `${w}x${h} ${scheme}`);
    for (const f of ['web-t1-the-greeting-loads.png', 'web-t2-the-header-s-button-likes-it.png', 'web-relaunch.png']) assert.ok(existsSync(resolve(dir, '.exact/verify', f)), f);
    // `--shots out/shots` made the directory and copied every one, under the names verify keeps (LLP 1116.008 D2).
    const kept = readdirSync(resolve(dir, '.exact/verify')).filter((f) => f.endsWith('.png')).sort();
    assert.equal(kept.length, 7);
    assert.deepEqual(readdirSync(resolve(dir, 'out/shots')).sort(), kept);
    assert.ok(readFileSync(resolve(dir, 'out/shots/web-relaunch.png')).equals(readFileSync(resolve(dir, '.exact/verify/web-relaunch.png'))));
    assert.match(clean.stdout, /^screenshots \(\.exact\/verify, copied to out\/shots\): /m);
    const bare = verify('--shots');
    assert.deepEqual([bare.status, bare.stdout, bare.stderr], [2, '', 'verify: --shots needs a value (--shots <dir>)\n']);

    const tests = resolve(dir, 'app.test.contract'), authored = readFileSync(tests, 'utf8');
    const property = '\nafter "like" "liking writes nothing"\n  writes none\n';
    writeFileSync(tests, authored + property);
    const semanticFailed = verify();
    assert.equal(semanticFailed.status, 1, semanticFailed.stdout + semanticFailed.stderr);
    assert.ok(semanticFailed.lines.includes('tests: 2 passed, 0 failed'), semanticFailed.stdout);
    assert.match(semanticFailed.stdout, /^PROPERTY "liking writes nothing" is false/m);
    assert.match(semanticFailed.lines.at(-1), /^verify: clean in \d+\.\d s; contract verify: failed \(exit 1\); .*properties: 0 held, 1 false, 0 counted only, 0 not exercised;/);
    assert.match(readFileSync(properties, 'utf8'), /^verify receipt — reproduce:/m);
    writeFileSync(tests, authored.replace('expect state liked == true', 'expect state liked == false') + property);
    const both = verify('--json'), bothJSON = JSON.parse(both.stdout);
    assert.deepEqual([both.status, bothJSON.exit, bothJSON.tests.failed, bothJSON.semantics.exit], [1, 1, 1, 1], both.stdout + both.stderr);
    assert.deepEqual(Object.keys(bothJSON.semantics).sort(), ['exit', 'output']);
    assert.match(bothJSON.semantics.output, /^PROPERTY "liking writes nothing" is false/m);
    assert.match(bothJSON.semantics.output, /^verify receipt — reproduce:/m);
    writeFileSync(tests, authored.replace('expect state liked == true', 'expect state liked == false'));
    const failing = verify();
    assert.equal(failing.status, 1, failing.stdout + failing.stderr);
    assert.ok(failing.lines.includes('tests: 1 passed, 1 failed'), failing.stdout);
    assert.match(failing.stdout, /^ {2}FAIL "the header's button likes it": line \d+: /m);
    assert.match(failing.lines.at(-1), /^verify: 1 problem \(1 failed test\) in /, failing.stdout + failing.stderr);

    writeFileSync(tests, authored);
    const view = resolve(dir, 'app.contract'), source = readFileSync(view, 'utf8');
    const at = source.match(/^( *)text greeting\.text testId="greeting"$/m);
    assert.ok(at, 'the starter shows its greeting');
    writeFileSync(view, source.replace(at[0], `${at[0]}\n${at[1]}text "Faint" color="#dddddd"`));
    const line = source.slice(0, source.indexOf(at[0])).split('\n').length + 1, column = at[1].length + 'text "Faint" '.length + 1; // the attribute's name
    const warning = new RegExp(`^app\\.contract:${line}:${column} warning \\[lower-colour-one-scheme\\] \`#dddddd\` on \`color\` stays the same in dark mode`);
    // The hex colour: `test web`'s build names the compiler's warning, as `contract build` does, and counts it.
    const tested = exact('test', 'web');
    assert.equal(tested.status, 0, tested.stdout + tested.stderr);
    assert.match(tested.stderr, /app\.css \d+ B, 1 warning$/m);
    assert.equal(warned(tested.stderr).length, 1, tested.stderr);
    assert.match(warned(tested.stderr)[0], warning);
    assert.deepEqual(warned(tested.stdout), []);
    const found = verify();
    assert.equal(found.status, 0, found.stdout + found.stderr);
    assert.deepEqual([found.lines[0].replace(/\(.*\)$/, '(…)'), found.lines[1]], ['built web (…)', 'compiler: 1 warning'], found.stdout);
    assert.match(found.lines[2].trim(), warning);
    assert.match(found.stdout, /^ {2}\(light only\) contrast Text "Faint"#\d+ \[.*\]: 1\.\d:1 \(#dddddd on #ffffff(?:, [^)]*)?\), needs 4\.5:1/m);
    assert.match(found.lines.at(-1), /^verify: 2 problems \(2 findings; the tests passed\) in /);

    // A test's own `screenshot` step joins --shots, named by the test (LLP 1116.008 D2).
    writeFileSync(tests, authored.replace('  expect state liked == true', '  expect state liked == true\n  screenshot "own/after-like.png"'));
    const own = verify('--shots', 'out/shots');
    assert.equal(own.status, 0, own.stdout + own.stderr);
    assert.ok(existsSync(resolve(dir, 'out/shots/web-t2-after-like.png')) && existsSync(resolve(dir, 'own/after-like.png')));
    assert.match(own.stdout, /; its own: web-t2-after-like\.png$/m);
    writeFileSync(tests, authored);

    const json = verify('--json');
    assert.equal(json.status, 0, json.stderr);
    const r = JSON.parse(json.stdout);
    assert.equal(r.semantics.exit, 0);
    assert.match(r.semantics.output, /^verify receipt — reproduce:/m);
    assert.deepEqual([r.host, r.built.warnings, r.tests.passed, r.tests.failed, r.problems, r.exit, r.screenshots.length, r.compiler.length], ['web', [], 2, 0, 2, 0, 7, 1]);
    // Each screen at each width and scheme: the first screen, the two test ends (in their own sessions), the relaunch.
    const onScreen = (screen) => r.checks.filter((c) => c.screen === screen).map((c) => `${c.size.join('x')} ${c.scheme} ${c.findings.map((f) => f.kind).join(',')}`);
    for (const screen of ['first screen', 'the greeting loads', "the header's button likes it", 'relaunch']) assert.deepEqual(onScreen(screen), ['390x844 light contrast', '390x844 dark ', '1280x900 light contrast', '1280x900 dark '], screen);
    assert.deepEqual([r.relaunch.test, r.relaunch.problems, r.tests.results.map((t) => t.shot.split('/').at(-1))], ["the header's button likes it", [], ['web-t1-the-greeting-loads.png', 'web-t2-the-header-s-button-likes-it.png']]);
    assert.deepEqual(r.reloads.map((x) => [x.ran, x.finding]), [[true, null], [true, null]]); // each end screen reloaded: the same
    // The accessibility tree, read once a screen whatever its widths and schemes (LLP 1166.002 D1).
    assert.deepEqual(r.ax.map((a) => [a.screen, a.source, a.findings.length, a.incomplete ?? null]), ['first screen', 'the greeting loads', "the header's button likes it", 'relaunch'].map((s) => [s, 'chrome-cdp', 0, null]));
    assert.equal(r.axUnread, 0); // every screen's tree read whole, so the closing line is a plain "verify: clean"

    // A call the host refuses is the report's first line (LLP 1116.010 D5), and a count kept only in memory is lost by a
    // reload: the page's URL and storage hold nothing of it (D6). The starter's greeting source goes with its view.
    // The app's id is app.json's alone (029cd282d3): app.ts need not name it.
    writeFileSync(resolve(dir, 'app.ts'), `import type { Answer, Sources } from './app.contract.d.ts';\nexport const grants = '';\nconst sources: Sources = {};\nexport const answer: Answer = (name, args, store, storage, native) => (sources as any)[name](args, store, storage, native);\n`);
    writeFileSync(view, 'component App\n  state which = "nope"\n  state count = 0\n  action poke\n    showPicker(which)\n    count = count + 1\n  view\n    column padding=16\n      button press=poke testId="poke"\n        text "Poke"\n      text `Pokes: ${count}` testId="count"\n');
    writeFileSync(tests, 'test "poking counts, and asks for a picker nobody has"\n  tap "poke"\n  tap "poke"\n  clock settle\n  expect text "count" == "Pokes: 2"\n');
    const poked = verify();
    assert.equal(poked.status, 0, poked.stdout + poked.stderr);
    assert.equal(poked.lines[0], "refused at run time: 1 (the host's journal, 'logs'; each is a call or a wiring the app got wrong)");
    assert.match(poked.lines[1], /^ {2}picker: refused: no file input with id "nope" \(test "poking counts, and asks for/);
    // LLP 1116.011 D5: the count lived in memory by design, so its reload is a note, shown and not counted.
    assert.match(poked.stdout, /^reload 1 test end: no findings\nreload note: 1 screen reloads into another state \(not counted\)\n {2}note {5}\/ reloads into another state: "Pokes: 2" → "Pokes: 0" \("poking counts[^\n]*\n {2}a saved value must survive a reload; a game or a draft in progress may not\n/m);
    assert.match(poked.lines.at(-1), /^verify: 1 problem \(1 finding; the tests passed\) in /);

    // LLP 1166.002 D1: a field with no name is the accessibility tree's finding at each screen it is on, failing --strict.
    writeFileSync(view, 'component App\n  state note = ""\n  action setNote(v: string)\n    note = v\n  view\n    column padding=16\n      input value=note input=setNote testId="note"\n      text note testId="echo"\n');
    writeFileSync(tests, 'test "a note echoes"\n  type "note" "hi"\n  expect text "echo" == "hi"\n');
    const unnamed = verify('--strict');
    assert.equal(unnamed.status, 1, unnamed.stdout + unnamed.stderr);
    assert.ok(unnamed.lines.includes('tree --ax first screen, 1 test end, relaunch: 1 finding'), unnamed.stdout);
    assert.match(unnamed.stdout, /^ {2}unnamed {2}note: a textbox with no name: a screen reader says only its role; give it aria-label=/m);
    assert.match(unnamed.lines.at(-1), /^verify: 1 problem \(1 finding; the tests passed\) in /);
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 360_000); // A new app's offline Cargo resolution and its first web build, then four runs.

// The euxy port (friction item 12): a faithful port's palette and keys are its design. app.json `verify.accept` names a
// finding by its kind and its node's testId (or its control's, for a label; `*` a prefix), and verify says those apart.
test('accepted findings: matched by kind and testId, said once as accepted, never counted; an entry that took nothing is named', async () => {
  const { accepts } = await import('./agent-check.mjs');
  const nodes = new Map([[234, { id: 234, props: { testId: 'mute-0' } }], [236, { id: 236, props: {} }], [300, { id: 300, props: { testId: 'pattern' } }]]);
  const entries = [{ finding: 'contrast', node: 'mute-*', why: "the original's dim letters" }, { finding: 'target', node: 'pattern', why: 'the reference trigger' }];
  assert.equal(accepts(entries, { kind: 'contrast', id: 236, of: 234 }, nodes), entries[0], "a label, by its control's testId");
  assert.equal(accepts(entries, { kind: 'target', id: 234 }, nodes), undefined, 'another kind on that node is still a finding');
  assert.equal(accepts(entries, { kind: 'target', id: 300 }, nodes), entries[1]);
  assert.equal(accepts(entries, { kind: 'target', id: 236 }, nodes), undefined, 'a node with no testId is never accepted');
  // A bare `*` (or a `*` inside) would accept a kind on every node: it matches nothing, and the manifest refuses it.
  for (const node of ['*', 'mute*0', 'mute-**']) assert.equal(accepts([{ finding: 'contrast', node, why: 'x' }], { kind: 'contrast', id: 236, of: 234 }, nodes), undefined, node);
  const { validate } = await import('./app.mjs'), schema = JSON.parse(readFileSync(resolve(import.meta.dir, 'app.schema.json'), 'utf8'));
  const problems = (node) => validate({ accept: [{ finding: 'contrast', node, why: 'x' }] }, schema.properties.verify, 'verify', schema);
  assert.deepEqual([problems('mute-*'), problems('mute-0')], [[], []]);
  for (const node of ['*', 'mute*0', 'mute-**']) assert.equal(problems(node).length, 1, node);
  const line = (x) => `  contrast mute-0's label "M" [${x},127 13×18]: 1.8:1 (#b4b4ba on #f6f4f4), needs 4.5:1; accepted: the original's dim letters`;
  const checks = runs(() => []).map((r) => ({ ...r, accepted: [{ line: line(r.size[0] - 73), accept: entries[0] }] }));
  const r = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks, shots: [], accept: [...entries, { finding: 'clipped', node: 'gone', why: 'x' }], ms: 1000 });
  assert.deepEqual(r.lines.slice(1, 6), [
    'check first screen · 390x844, 1280x900 · light, dark: no findings',
    'accepted (app.json verify.accept, not counted): 1 finding',
    line(317),
    '  accepts nothing: target pattern (no such finding in this run)',
    '  accepts nothing: clipped gone (no such finding in this run)',
  ]);
  assert.equal(r.lines.at(-1), 'verify: clean in 1.0 s');
});

test('a finding on a view only one scheme shows is accepted by the testId that scheme\'s tree gives it', async () => {
  const { settle } = await import('./agent-check.mjs');
  const finding = { kind: 'contrast', id: 7, text: 'Night', box: [0, 0, 40, 18], detail: { got: 1.2, need: 4.5, fg: '#222222', bg: '#000000' } };
  const runs = [{ scheme: 'light', target: 44, findings: [] }, { scheme: 'dark', target: 44, findings: [finding] }];
  const trees = [new Map(), new Map([[7, { id: 7, type: 'Text', props: { testId: 'night-badge', text: 'Night' } }]])];
  const r = settle(runs, trees, [{ finding: 'contrast', node: 'night-badge', why: 'the dark badge' }], 'ios');
  assert.deepEqual(r.check.map((run) => [run.findings.length, run.accepted.length]), [[0, 0], [0, 1]]);
  assert.equal(r.check[1].accepted[0].node, 'night-badge');
  assert.match(r.text, /check ios · dark \(1 accepted\): no findings/);
});

// LLP 1116.019 D2: each screen again at the largest text size; what spills is said once, where, with a remedy that keeps the
// text's size, counted in the last line without failing the run (LLP 1116.020 D4).
test('the largest text size: its findings once each with the screens they were on and a remedy, counted, never failing; a screen it could not read is named', async () => {
  const { judge, line } = await import('./agent-check.mjs');
  const { largeRemedy } = await import('./verify.mjs');
  const obs = { viewport: { w: 402, h: 874 }, target: 44, items: [
    { id: 4, x: 16, y: 300, w: 0, h: 120, text: 'Party size', squeezed: true },
    { id: 5, x: 220, y: 300, w: 240, h: 64, control: 'press', sized: 'author', outX: 58 },
    { id: 6, x: 16, y: 500, w: 200, h: 20, text: 'Fine' },
    { id: 7, x: 16, y: 600, w: 100, h: 20, text: 'Total due', over: [40, 0] },
    { id: 8, x: 0, y: 874, w: 402, h: 0, squeezed: { axis: 'y', port: 0, content: 73031.4 } },
  ] };
  const nodes = new Map([[4, { id: 4, type: 'Text', props: { text: 'Party size' } }], [5, { id: 5, type: 'View', props: { testId: 'rsvp-maybe' } }], [8, { id: 8, type: 'List', props: { testId: 'col-list' } }]]);
  const found = judge(obs, null, { host: 'ios' });
  assert.deepEqual(found.map((f) => f.kind), ['squeezed', 'squeezed', 'clipped', 'overflow']);
  // A list squeezed to no height under controls that took the screen (#1477): its remedy keeps the text's size too.
  const list = found.splice(1, 1)[0];
  assert.equal(line({ ...list, hint: largeRemedy(list) }, nodes), "  squeezed col-list [0,874 402×0]: its port is squeezed to 0 pt tall of its 73031.4 pt of content, so none of it shows; let what sits above it scroll with it (inside the scroll, or in the list's first section), or give it a `min-height` in rem");
  const lines = found.map((f) => line({ ...f, hint: largeRemedy(f) }, nodes));
  const wrap = 'wrap the row: flex-wrap="wrap" with a flex-basis in rem on its items (docs/recipes/responsive-columns.md)';
  assert.equal(lines[0], `  squeezed Text "Party size"#4 [16,300 0×120]: its box is squeezed to no width, so none of its text shows; let it keep its words (no min-width: 0 or px width beside it), or ${wrap}`);
  assert.match(lines[1], /: its text is 40 pt wider than its box, and spills; give it room \(no px width on its box\), or wrap the row: .*; not `hyphens="auto"`, which breaks words a UILabel wraps whole$/);
  assert.doesNotMatch(largeRemedy(found[1], { viewportWidth: 140 }), /overflow-wrap/);
  assert.match(largeRemedy(found[1], { viewportWidth: 139 }), /overflow-wrap="break-word"/);
  assert.match(largeRemedy({ ...found[1], text: 'Flashcards' }), /; a word longer than any line breaks between syllables with `hyphens="auto"`, as a UILabel breaks it$/);
  assert.equal(lines[2], `  overflow rsvp-maybe [220,300 240×64]: runs 58 pt past the 402-wide viewport's side, and nothing scrolls it; ${wrap}`);
  for (const l of lines) assert.doesNotMatch(l, /shrink|smaller|font-size/, 'a remedy never asks for a smaller text');
  const large = [
    { screen: 'first screen', size: [402, 874], rootFontSize: 53, lines },
    { screen: 'reply', size: [402, 874], rootFontSize: 53, lines: [lines[2]] },
    { screen: 'relaunch', error: 'check did not answer\nstack' },
  ];
  const r = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], large, shots: [], ms: 2000 });
  assert.deepEqual(r.lines.slice(1, 6), [
    'largest text size (accessibility-extra-extra-extra-large, body 53 pt), 2 screens: 3 findings (the app\'s own layout: give the text room; a smaller or fixed font is the tell)',
    `  (first screen only) ${lines[0].trim()}`,
    `  (first screen only) ${lines[1].trim()}`,
    lines[2],
    '  could not read relaunch: check did not answer',
  ]);
  assert.equal(r.lines.at(-1), 'verify: 3 problems (3 at the largest text size; the tests passed) in 2.0 s');
  assert.equal(r.exit, 0);
  // Each page whose findings were read at that size is a picture, named with its screen (LLP 1156.001 D3).
  const shots = ['/app/.exact/verify/ios-largest-1.png', '/app/.exact/verify/ios-largest-2.png'];
  const pictured = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], large: [{ ...large[0], shots }], shots: [], ms: 2000, cwd: '/app' });
  assert.ok(pictured.lines.includes('  pictures at that size: first screen: .exact/verify/ios-largest-1.png .exact/verify/ios-largest-2.png'), pictured.lines.join('\n'));
  const both = report({ host: 'ios', built: null, compiler: ['a warning'], tested: { passed: 1, failed: 0, results: [] }, checks: [], large, shots: [], ms: 2000 });
  assert.equal(both.lines.at(-1), 'verify: 4 problems (1 finding, 3 at the largest text size; the tests passed) in 2.0 s');
  const web = report({ host: 'web', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], large: [{ screen: 'first screen', size: [390, 844], rootFontSize: 53, lines: [] }], shots: [], ms: 2000 });
  assert.equal(web.lines[1], 'largest text size (root font size 53 px at 390x844, iOS\'s body at its largest), 1 screen: nothing spills');
});

test('the largest text pass scrolls to a control observed by its slop alone, and to no native menu substitute', async () => {
  const { largestText } = await import('./verify.mjs');
  const revealed = [];
  const nodes = [
    { id: 1, type: 'View', props: { testId: 'page' } },
    { id: 9, type: 'View', props: { testId: 'menu' }, children: [10] },
    { id: 10, type: 'Button', props: { testId: 'menu-row' } },
    { id: 11, type: 'Text', props: { testId: 'below-fold' } }, { id: 12, type: 'View', props: { testId: 'slop-only' } },
  ];
  const observation = { viewport: { w: 390, h: 844 }, items: [{ id: 1 }, { id: 12, control: 'press', tapAreaOnly: true, reach: [[0, 832, 390, 844]] }], advice: [{ kind: 'menu', id: 9 }] };
  const s = { host: 'web', state: async () => ({}), resize: async () => {}, prefer: async () => {}, clock: async () => {},
    op: async req => req.op === 'tree' ? { nodes } : observation,
    carrier: { reveal: async id => { revealed.push(id); return { scrolled: false }; } } };
  const result = await largestText(s, 'menu open');
  assert.equal(result.error, undefined);
  assert.deepEqual(revealed, [11, 12], 'only unmeasured page content is revealed');
});

test('check judges and saves the capture taken with menu substitutes hidden', async () => {
  const { checkOp } = await import('./agent-check.mjs');
  const { encodePng, decodePng } = await import('./png.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'check-menu-'));
  try {
    const path = resolve(dir, 'check.png');
    const data = Buffer.alloc(200 * 200 * 4, 0);
    for (let i = 3; i < data.length; i += 4) data[i] = 255;
    const png = encodePng({ width: 200, height: 200, data });
    const obs = { viewport: { w: 200, h: 200 }, scheme: 'light', target: 44,
      capture: { w: 200, h: 200, scale: 1, window: true }, advice: [{ kind: 'menu', id: 9 }],
      items: [{ id: 2, x: 20, y: 20, w: 60, h: 20, text: 'Page', fg: [255, 255, 255, 1], size: 17, weight: 400 }] };
    let hidden = false, fail = false, captures = 0;
    const session = { host: 'ios', op: async req => {
      if (req.capture) hidden = true;
      if (req.release) hidden = false;
      return req.op === 'check' ? obs : { nodes: [] };
    }, tagged: x => x,
      carrier: { screenshot: async (path, window) => {
        captures++;
        assert.equal(hidden, true, 'substitutes stay hidden throughout carrier composition');
        assert.equal(window, true, 'the carrier includes materials and the keyboard');
        if (fail) throw new Error('display failed');
        writeFileSync(path, png);
        return { scale: 1 };
      } } };
    const result = await checkOp(session, [], { shots: () => path });
    assert.deepEqual(result.check[0].findings, []);
    assert.equal(decodePng(readFileSync(path)).data[0], 0, 'the saved evidence is the page that was judged');
    assert.equal(captures, 1);
    assert.equal(hidden, false);
    fail = true;
    await assert.rejects(checkOp(session), /display failed/);
    assert.equal(hidden, false, 'a failed carrier capture restores the menu');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// Round 21's event-rsvp at the largest text size: a centred caption wider than its column runs past both of its sides and
// 1.7 pt into the next column's caption, which read "GoingMaybe" while verify said nothing spills. Two texts set flush on
// purpose only touch, and texts whose boxes overlap where their lines are drawn apart (`ink`) do not run together.
test('the largest text size: a text past its column, and two texts that run into each other', async () => {
  const { judge, line } = await import('./agent-check.mjs');
  const { largeRemedy } = await import('./verify.mjs');
  const obs = { viewport: { w: 402, h: 874 }, target: 44, items: [
    { id: 13, x: 22.33, y: 314, w: 110, h: 52, text: 'Going', spill: { by: 11, dx: 9.67 } },
    { id: 16, x: 130.67, y: 314, w: 125.33, h: 52, text: 'Maybe' },
    { id: 20, x: 16, y: 500, w: 10, h: 20, text: '$' },
    { id: 21, x: 26, y: 500, w: 20, h: 20, text: '12' },
    { id: 22, x: 16, y: 600, w: 300, h: 20, text: 'Title', ink: { x: 16, y: 600, w: 40, h: 20 } },
    { id: 23, x: 50, y: 600, w: 266, h: 20, text: 'Value', ink: { x: 280, y: 600, w: 36, h: 20 } },
  ] };
  const nodes = new Map([[11, { id: 11, type: 'View', props: {} }], [13, { id: 13, type: 'Text', props: { text: 'Going' } }], [16, { id: 16, type: 'Text', props: { text: 'Maybe' } }]]);
  const found = judge(obs, null, { host: 'ios' });
  assert.deepEqual(found.map((f) => [f.kind, f.id]), [['overflow', 13], ['overlap', 13]]);
  const lines = found.map((f) => line({ ...f, hint: largeRemedy(f) }, nodes));
  assert.match(lines[0], /^ {2}overflow Text "Going"#13 \[22,314 110×52\]: runs 10 pt past View#11's side, and nothing there scrolls or clips it; wrap the row/);
  assert.match(lines[1], /^ {2}overlap {2}Text "Going"#13 \[22,314 110×52\]: overlaps Text "Maybe"#16 by 1\.7×52; wrap the row/);
});

// Round 22's expense-tracker at the largest text size: a month's name, clamped to two lines and centred between two
// buttons, ran 57 pt past its box and under the next-month button while verify said nothing spills. A clamp answers the
// lines past it, not a line wider than the box, and a control is judged against where a text is drawn.
test('the largest text size: a clamped word wider than its box, drawn under the button beside it', async () => {
  const { judge } = await import('./agent-check.mjs');
  const obs = { viewport: { w: 402, h: 874 }, target: 44, items: [
    { id: 13, x: 32, y: 233, w: 93, h: 77, control: 'NativeButtonIOS', sized: 'platform' },
    { id: 15, x: 133, y: 208, w: 136, h: 127, text: 'January 2026', clamp: true, over: [56.62, 0], ink: { x: 133, y: 208, w: 192.62, h: 127 } },
    { id: 16, x: 277, y: 233, w: 93, h: 77, control: 'NativeButtonIOS', sized: 'platform' },
    { id: 20, x: 32, y: 400, w: 200, h: 40, text: 'Two lines and more', clamp: true, over: [0, 40] },
    { id: 21, x: 32, y: 500, w: 200, h: 20, text: 'One line, cut with an ellipsis', clamp: true, ellipsis: true, over: [90, 0] },
  ] };
  assert.deepEqual(judge(obs, null, { host: 'ios' }).map((f) => [f.kind, f.id, f.detail.need ?? f.detail.by]), [['clipped', 15, [57, 0]], ['overlap', 16, [49, 77]]]);
});

// A label a list's row cuts is given the row's room and its row grows taller, as UIKit's cells do at the accessibility sizes
// (a grouped list's standard cell already hyphenates); never the flex-wrap the row does not take, the line-clamp round 22's graders named a
// tell, nor the `hyphens` round 26's builders put on whole headings; an iOS test end at a window the phone shows scaled
// measures no contrast or target.
test('the largest text size in a list row; a scaled iOS test end', async () => {
  const { largeRemedy, scaledEnd } = await import('./verify.mjs');
  const cut = { kind: 'clipped', detail: { cut: [9, 0], by: 3 } }, over = { kind: 'clipped', detail: { need: [4, 0] } };
  for (const f of [cut, over]) {
    assert.match(largeRemedy(f, { inRow: true }), /^give the text more of the row \(no px width beside it\) and let the row grow taller/);
    assert.doesNotMatch(largeRemedy(f, { inRow: true }), /flex-wrap|line-clamp="|hyphens/);
  }
  assert.match(largeRemedy({ kind: 'clipped', detail: { need: [0, 12] } }, { inRow: true }), /^let the row grow taller with its text/);
  assert.match(largeRemedy(cut), /flex-wrap/);
  assert.match(largeRemedy({ kind: 'clipped', detail: { edge: 'bottom' } }, { inRow: true }), /let the page scroll/);
  const lines = ['  contrast day-2025-12-30\'s label "2025-12-30" [15,549 34×7]: 1:1 (#000000 on #000000), needs 4.5:1; use a role', '  target   add [300,20 16×16]: …', '  overlap  a [1,1 10×10]: …'];
  const end = () => [{ screen: 'wide', size: [402, 292.36], scheme: 'light', lines: [...lines], findings: [{ kind: 'contrast' }, { kind: 'target' }, { kind: 'overlap' }], advice: [] }];
  const [scaled] = scaledEnd(end(), [1100, 800]);
  assert.deepEqual(scaled.lines, [lines[2]]);
  assert.deepEqual(scaled.findings, [{ kind: 'overlap' }]);
  assert.deepEqual(scaled.advice, ["  advice   the test's 1100x800 window is shown scaled to fit the phone (402x292): contrast and target sizes are not measured there (verify web measures them at that size)"]);
  assert.deepEqual(scaledEnd(end(), undefined)[0].lines, lines, 'the phone\'s own size');
  assert.deepEqual(scaledEnd(end(), [402, 292.36])[0].lines, lines, 'a size the phone shows unscaled');
});


// The web's tour of the screens the tests pass through says only what the screens verify visits did not: another run's
// row ids hold another date, and a line is the same with its digits aside.
test('the tour at the largest text size: only what the visited screens did not say', async () => {
  const { tourNews } = await import('./verify.mjs');
  const visited = [{ screen: 'first screen', lines: ['  clipped  note-1792335600000-0\'s label "Coastal weekend" [32,474 129×62]: its text is 86 px wider than its box'] }];
  const toured = [{ screen: 'line 36 of "study"', lines: [
    '  clipped  note-1792339200000-0\'s label "Coastal weekend" [32,480 129×62]: its text is 86 px wider than its box',
    '  clipped  again\'s label "Again" [48,839 133×66]: again cuts 17 px of its width',
  ] }];
  assert.deepEqual(tourNews(visited, toured), [{ screen: 'line 36 of "study"', lines: [toured[0].lines[1]] }]);
});

// LLP 1116.020 D4: a font size the app's Contract fixes is a finding, named where it is written, with the rem it would be;
// app.json's `verify.accept` takes one by its node's testId, and a test file is no screen.
test("fixed type: each fixed font size in the app's Contract, counted; an accepted one listed apart", async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'verify-fixed-'));
  try {
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    column\n      text "Total" font-size=28\n      text "12:00" font-size=72 testId="clock"\n      text "Fine" font-size="1.75rem"\n');
    writeFileSync(resolve(dir, 'app.test.contract'), 'test "t"\n  expect text "clock" == "12:00"\n');
    const accept = [{ finding: 'fixed-type', node: 'clock', why: 'a wall clock' }];
    const fixed = await fixedType(dir, 'ios', accept);
    assert.deepEqual(fixed.lines, ['  fixed    app.contract:4 text font-size=28: stays 28 pt as Dynamic Type grows; a role (`font="-exact-title1"`) or a `rem` size ("1.75rem") scales']);
    assert.equal(fixed.accepted.length, 1);
    const r = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], fixed, accept, shots: [], ms: 1000 });
    assert.deepEqual(r.lines.slice(1, 3), ["fixed type: 1 font size the reader's text size does not move", fixed.lines[0]]);
    assert.ok(r.lines.includes('accepted (app.json verify.accept, not counted): 1 finding'), r.lines.join('\n'));
    assert.ok(!r.lines.some((l) => l.includes('accepts nothing')), r.lines.join('\n'));
    assert.equal(r.lines.at(-1), 'verify: 1 problem (1 finding; the tests passed) in 1.0 s');
    assert.equal(r.exit, 0);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// LLP 1116.021 D6: a symbol sized in points beside text, and a word broken inside, are named beside the fixed sizes.
test('fixed type: a symbol sized in points and a word broken inside are findings too', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'verify-fixed-'));
  try {
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    column\n      row\n        image "symbol:delete" width=28\n        text "Bananas"\n      text "October 2026" overflow-wrap="anywhere"\n');
    const fixed = await fixedType(dir, 'ios', []);
    assert.deepEqual(fixed.lines, [
      '  fixed    app.contract:5 image width=28: a symbol sized in points stays small as Dynamic Type grows: leave it unsized (it follows its text), or size it with a text style (`font="-exact-title1"`) or a font-size in rem ("1.75rem")',
      '  breaks   app.contract:7 text overflow-wrap="anywhere": breaks inside words (Octo/ber); wrap between words (the default) or give the row room',
    ]);
    const r = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], fixed, accept: [], shots: [], ms: 1000 });
    assert.equal(r.lines[1], "fixed type: 2 findings: a size the reader's text size does not move, or a word broken inside");
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a relaunch names the requests the server holds, as no finding (LLP 1016.000 D9)', () => {
  const test = { name: 't', end: { ops: 1, resources: {}, slots: {} } };
  const shown = { texts: new Set(['Feed']), resources: {}, slots: {} };
  const r = judgeRelaunch(test, shown, shown, { busy: [], failed: {}, heldBy: ['changes'] });
  assert.deepEqual(r.problems, []);
  assert.deepEqual(r.notes, ['  held     changes: the server holds it (exactHeld); no clock waited on it']);
  assert.equal(judgeRelaunch(test, shown, shown, {}).notes, undefined);
});

// LLP 1143 D5: many findings are said by kind in the closing line, which is the line a builder copies; a check kind that
// is most of them names verify.accept, which takes those the app's design means.
test('many findings: the closing line names their kinds, and a check kind that dominates names verify.accept', () => {
  const tap = (n) => `  tap-target Button "Row ${n}"#${n} [0,${n * 40} 30×30]: 30×30 pt, needs 44×44`;
  const lines = [...Array.from({ length: 11 }, (_, i) => tap(i + 1)), '  contrast Text "Due"#90 [16,78 60×18]: 1.3:1 (#dddddd on #ffffff), needs 4.5:1'];
  const r = report({ host: 'web', built: null, tested: { passed: 2, failed: 0, results: [] }, checks: runs(() => lines), shots: [], ms: 4000 });
  assert.equal(r.lines.at(-1), 'verify: 12 problems (12 findings: 11 tap-target, 1 contrast; the tests passed) in 4.0 s');
  assert.equal(r.lines.at(-2), 'most findings are tap-target (11): fix them, or, where the design means them, app.json\'s verify.accept takes each by its kind and testId (docs/recipes/tests.md)');
});

test('scrolling: like UIKit in one line; each tell or bad the app can fix a counted finding with UIKit\'s value; Exact\'s own one uncounted line; unchecked blanks a note; on a busy machine physics only; no list, nothing', () => {
  const ok = { ratio: 'ok', lag: 'ok', glide: 'ok' };
  const feel = (over = {}) => ({ app: 'a', verdict: 'probed', list: { cls: 'ExactGroupedLists.GroupedCollectionView' },
    smooth: { hitchRatio: 0, longestFrameMs: 16.7, mainP95Ms: 4.1, hitchAt: [], verdict: { hitch: 'ok', stall: 'ok', main: 'ok' } },
    tracking: { ratio: 1, lagFrames: 0, glidePt: 0, verdict: ok },
    momentum: { tauMs: 502, handoff: 1.02, jumps: 0, lifts: 2, liftDrops: 0, liftMainMs: 9, verdict: { lift: 'ok', tau: 'ok', handoff: 'ok', jumps: 'ok' } },
    edgeBounce: { verdict: { settle: 'n/a' } }, rubberBand: { ratio: 0.48, settleS: 0.55, verdict: { ratio: 'ok', settle: 'ok' } },
    scrollToTop: { reached: true, startS: 0.02, durationS: 0.92, verdict: { reached: 'ok' } }, tapToStop: { travelPt: 0, verdict: { stop: 'ok' } },
    blank: { share: 0, samples: 40, blankSamples: 0, maxPt: 0, verdict: { blank: 'ok' } }, ...over });
  const run = (scrolled) => report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], shots: [], ms: 9000, cwd: '/app', scrolled });
  const out = '/app/.exact/verify/ios-feel';
  const clean = run({ ms: 21000, out, result: feel() });
  assert.equal(clean.lines[1], 'scrolling: like UIKit (hitches 0 ms/s, longest frame 16.7 ms, main thread p95 4.1 ms, τ 502 ms, 0/2 lifts dropped a frame; 21.0 s of real touches on the first screen\'s list, GroupedCollectionView)');
  assert.equal(clean.problems, 0);

  const bad = feel({ momentum: { ...feel().momentum, liftDrops: 1, verdict: { ...feel().momentum.verdict, lift: 'bad' } },
    blank: { share: 0.5, samples: 40, blankSamples: 20, maxPt: 100, verdict: { blank: 'bad' } } });
  // A lift that drops a frame is the host's work at a fling's release: Exact's, said once and not counted.
  const found = run({ ms: 21000, out, result: bad });
  assert.equal(found.problems, 0);
  assert.match(found.lines[1], /^scrolling: nothing for the app to fix \(hitches 0 ms\/s/);
  assert.equal(found.lines[2], '  Exact\'s own (not yours to fix; nothing in your app changes them): flings that drop a frame at the lift 1/2 (bad; UIKit 0); report with .exact/verify/ios-feel/feel.json');
  assert.match(found.lines[3], /^ {2}note, not counted .*scrolling blank samples 0\.5 \(bad; UIKit 0\)/);
  assert.deepEqual(findings(bad).map((f) => [f.metric, f.owner]), [['flings that drop a frame at the lift', 'exact'], ['blank samples', 'either']]);

  // With the blank check behind it a blank band is a counted finding; a hitch says whose time it was.
  const live = feel({ smooth: { ...feel().smooth, hitchRatio: 40, verdict: { ...feel().smooth.verdict, hitch: 'bad' },
    hitchAt: [{ gesture: 'fling-6000', ms: 66.7, mainMs: 60, late: 50, cause: 'tick', via: { timers: 50 },
      where: { 'app JS (main waits on exact.owner)': 48, 'Exact host · UIKit': 6 } }] },
  blank: { share: 0.2, samples: 40, blankSamples: 8, maxPt: 120, verified: true, verdict: { blank: 'bad' } } });
  const said = run({ ms: 21000, out, result: live });
  assert.equal(said.problems, 2);
  assert.match(said.lines[2], /^ {2}scrolling hitch ratio 40 ms\/s \(bad; UIKit 0 ms\/s\): of the late frames' main thread, app JS \(main waits on exact\.owner\) took 48 ms and Exact host took 6 ms \(1 of 1 on a timer's tick\): the app's data module runs on the frame's critical path/);
  assert.match(said.lines[3], /^ {2}scrolling blank samples 0\.2 \(bad; UIKit 0\): .*rows drawn late/);
  assert.equal(said.lines[4], '  the numbers: .exact/verify/ios-feel/feel.txt');
  assert.deepEqual(findings(live).map((f) => f.owner), ['app', 'either']);

  // A hitch whose time the sampler puts in Exact's host is Exact's; on a busy machine it is not judged at all.
  const host = feel({ smooth: { ...feel().smooth, hitchRatio: 30, verdict: { ...feel().smooth.verdict, hitch: 'bad' },
    hitchAt: [{ gesture: 'fling-6000', ms: 50, mainMs: 40, late: 33, cause: 'scroll', via: {}, where: { 'Exact host · UIKit': 30, 'app JS (main waits on exact.owner)': 4 } }] },
  momentum: { ...feel().momentum, tauMs: 600, verdict: { ...feel().momentum.verdict, tau: 'tell' } } });
  const hosted = run({ ms: 21000, out, result: host, load: { avg: 4, cores: 18 } });
  assert.equal(hosted.problems, 0);
  assert.match(hosted.lines[2], /^ {2}Exact's own .*: hitch ratio 30 ms\/s \(bad; UIKit 0 ms\/s\); deceleration τ 600 ms \(tell; UIKit 502 ms\); report with/);

  const unmeasured = run({ ms: 1200, error: 'the touch runner did not start' });
  assert.equal(unmeasured.problems, 0);
  assert.equal(unmeasured.lines[1], 'scrolling: could not measure: the touch runner did not start');
  assert.match(unmeasured.lines.at(-1), /^verify: clean, but scrolling was not measured in /);
  const busy = run({ ms: 21000, out, result: live, load: { avg: 40.2, cores: 18 } });
  assert.equal(busy.problems, 1);
  assert.match(busy.lines[1], /^scrolling: 1 finding against UIKit/);
  assert.equal(busy.lines[2], '  the machine is busy (load 40.2 on 18 cores): timing not judged; physics only');
  assert.match(busy.lines[3], /^ {2}scrolling blank samples 0\.2/);
  assert.deepEqual(findings(live, null, { timing: false }).map((f) => f.metric), ['blank samples']);

  assert.deepEqual(run({ ms: 9000, out, result: { app: 'a', verdict: 'no-scrollable-list' } }).lines.filter((l) => l.startsWith('scrolling')), []);
  const failed = run({ ms: 3000, error: 'the recorder wrote nothing in 20 s\nstack' });
  assert.equal(failed.lines[1], 'scrolling: could not measure: the recorder wrote nothing in 20 s');
  assert.equal(failed.problems, 0);
});

test('scrolling: measured once per build; a measurement is reused while its key holds, said with when, unless it could not judge timing and the machine now can', () => {
  const idle = { avg: 4, cores: 18 }, busy = { avg: 40, cores: 18 };
  assert.equal(reusable({ key: 'k', load: idle }, 'k', busy), true);
  assert.equal(reusable({ key: 'k', load: busy }, 'k', busy), true);
  assert.equal(reusable({ key: 'k', load: busy }, 'k', idle), false);
  assert.equal(reusable({ key: 'k', load: idle }, 'other', idle), false);
  assert.equal(reusable({ key: 'k', load: idle }, null, idle), false); // no key: the build cannot be told
  assert.equal(reusable(undefined, 'k', idle), false);
  const now = Date.UTC(2026, 9, 27, 12);
  assert.deepEqual([20_000, 4 * 60_000, 3 * 3600_000].map((ms) => ago(now - ms, now)), ['under a minute ago', '4 min ago', '3 h ago']);
  const result = { app: 'a', verdict: 'probed', list: { cls: 'ExactKit.ScrollView' },
    smooth: { hitchRatio: 0, longestFrameMs: 16.7, mainP95Ms: 4.1, hitchAt: [], verdict: { hitch: 'ok', stall: 'ok', main: 'ok' } },
    tracking: { ratio: 1, lagFrames: 0, glidePt: 0, verdict: { ratio: 'ok', lag: 'ok', glide: 'ok' } },
    momentum: { tauMs: 502, handoff: 1.02, jumps: 0, lifts: 2, liftDrops: 0, liftMainMs: 9, verdict: { lift: 'ok', tau: 'ok', handoff: 'ok', jumps: 'ok' } },
    edgeBounce: { verdict: { settle: 'n/a' } }, rubberBand: { ratio: 0.48, settleS: 0.55, verdict: { ratio: 'ok', settle: 'ok' } },
    scrollToTop: { reached: true, startS: 0.02, durationS: 0.92, verdict: { reached: 'ok' } }, blank: { share: 0, samples: 40, blankSamples: 0, maxPt: 0, verdict: { blank: 'ok' } } };
  const r = report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], shots: [], ms: 9000, cwd: '/app',
    scrolled: { ms: 18000, out: '/app/.exact/verify/ios-feel', result, reused: Date.now() - 4 * 60_000 } });
  assert.match(r.lines[1], /^scrolling: like UIKit \(.*; 18\.0 s of real touches on the first screen's list, ScrollView, measured 4 min ago on this build \(--rescroll measures again\)\)$/);
});

test('scrolling: the scrub and a carousel join the summary; their hitches and the carousel\'s drags each say whose they are', () => {
  const ok = { ratio: 'ok', lag: 'ok', glide: 'ok' };
  const smooth = (hitchRatio = 0, hitchAt = []) => ({ hitchRatio, longestFrameMs: hitchAt.length ? 50 : 16.7, mainP95Ms: 4.1, hitchAt,
    verdict: { hitch: hitchRatio >= 10 ? 'bad' : 'ok', stall: hitchAt.length ? 'tell' : 'ok', main: 'ok' } });
  const drag = (verdict = 'ok') => ({ ratio: 0.95, carouselPt: verdict === 'ok' ? 0 : 40, listPt: 0, verdict });
  const feel = ({ scrub = smooth(), along = 'ok' } = {}) => ({ app: 'a', verdict: 'probed', list: { cls: 'ExactKit.ScrollView' }, smooth: smooth(),
    tracking: { ratio: 1, lagFrames: 0, glidePt: 0, verdict: ok },
    momentum: { tauMs: 502, handoff: 1.02, jumps: 0, lifts: 2, liftDrops: 0, liftMainMs: 9, verdict: { lift: 'ok', tau: 'ok', handoff: 'ok', jumps: 'ok' } },
    edgeBounce: { verdict: { settle: 'n/a' } }, blank: { share: 0, samples: 40, blankSamples: 0, maxPt: 0, verdict: { blank: 'ok' } },
    scrub: { took: true, crossed: 0.9, smooth: scrub, verdict: { hitch: scrub.verdict.hitch, stall: scrub.verdict.stall, blank: 'n/a' } },
    horizontal: { smooth: smooth(), tracking: null, momentum: { tauMs: 500, handoff: 1, verdict: { tau: 'ok', handoff: 'ok' } },
      edgeBounce: { settleS: 0.6, verdict: { settle: 'ok' } }, across: drag(), along: drag(along), verdict: { across: 'ok', along } } });
  const run = (result) => report({ host: 'ios', built: null, tested: { passed: 1, failed: 0, results: [] }, checks: [], shots: [], ms: 9000, cwd: '/app',
    scrolled: { ms: 30000, out: '/app/.exact/verify/ios-feel', result } });
  assert.match(run(feel()).lines[1], /^scrolling: like UIKit \(hitches 0 ms\/s, .*, 0\/2 lifts dropped a frame, scrubbing 0 ms\/s, a carousel 0 ms\/s;/);
  // Rows built as the indicator crosses the list are Exact's host's time: Exact's own, not counted.
  const host = run(feel({ scrub: smooth(80, [{ gesture: 'scrub', ms: 50, mainMs: 45, late: 33, cause: 'scroll', via: {}, where: { 'Exact host · UIKit': 40 } }]) }));
  assert.equal(host.problems, 0);
  assert.match(host.lines[2], /^ {2}Exact's own .*: scrub: hitch ratio 80 ms\/s \(bad; UIKit 0 ms\/s\); scrub: longest frame 50 ms \(tell; UIKit 16\.7 ms\); report with/);
  // The app's own JS on the scrub's frames is the app's finding.
  const js = run(feel({ scrub: smooth(40, [{ gesture: 'scrub', ms: 50, mainMs: 45, late: 33, cause: 'scroll', via: {}, where: { 'app JS (main waits on exact.owner)': 40 } }]) }));
  assert.equal(js.problems, 2);
  assert.match(js.lines[2], /^ {2}scrolling scrub: hitch ratio 40 ms\/s \(bad; UIKit 0 ms\/s\): of the late frames' main thread, app JS/);
  // A drag down the list that moved the carousel is UIKit's arbitration, which Exact owns.
  const along = findings(feel({ along: 'bad' }));
  assert.deepEqual(along.map((f) => [f.metric, f.value, f.owner]), [['carousel: a mostly-vertical drag', '0.95, 40', 'exact']]);
});

/** The head of a preload for `verify.mjs`. Its `patch(path, over)` replaces names of a repository module over the real
 * module's own, so a module that gains an export still links for every importer. With `store`, the web build is taken
 * as built and fresh, and a drive's stores are under it. */
function verifyPreload({ dir = null, store = null } = {}) {
  const scripts = import.meta.dir;
  return `
    import assert from 'node:assert/strict';
    import { mock, spyOn } from 'bun:test';
    import { appendFileSync, writeFileSync } from 'node:fs';
    import { resolve } from 'node:path';
    import * as semantics from ${JSON.stringify(resolve(scripts, 'verify-semantics.mjs'))};
    const scripts = ${JSON.stringify(scripts)}, at = (p) => resolve(scripts, p)${dir ? `, dir = ${JSON.stringify(dir)}` : ''};
    // Before the first await: verify.mjs imports it statically, and Bun runs the entry once this file awaits.
    mock.module(at('verify-semantics.mjs'), () => ({ ...semantics, contractVerify: () => ({ stop() {}, done: Promise.resolve({ exit: 0, output: '', errors: '' }) }), semanticsSummary: () => [] }));
    const real = async (p) => ({ ...(await import(at(p))) });
    const patch = async (p, over) => {
      const base = await real(p);
      mock.module(at(p), () => ({ ...base, ...(typeof over === 'function' ? over(base) : over) }));
      return base;
    };
    ${store ? `await patch('../host/web/serve.mjs', { builtAppMatches: async () => true, jsTargetBuild: () => true });
    const launch = await patch('agent-launch.mjs', { webChanges: () => ({ all: [], app: [] }), driveStore: () => ({ base: ${JSON.stringify(store)}, profile: ${JSON.stringify(store)} }), removeBrowserProfile: async () => {} });` : ''}
  `;
}

test('every drive after the build, and the run recorded, select the app the caller named, under EXACT_APP_DIR of another basename', () => {
  // `EXACT_APP_DIR=…/copy verify web --app original` (a staged design tool's): its drives and its record are
  // `original`'s, whose crates are `original-*`, never `copy`'s. The build, server, drives and record are stubbed.
  const root = mkdtempSync(resolve(tmpdir(), 'exact-verify-selector-')), dir = resolve(root, 'copy');
  mkdirSync(dir);
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Test"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "a"\n  expect text "Test" == "Test"\n');
  const seen = resolve(root, 'seen.jsonl'), preload = resolve(root, 'stub.mjs'), scripts = import.meta.dir;
  writeFileSync(preload, verifyPreload({ store: root }) + `
    const { resolveApp } = await import(at('app.mjs'));
    const note = (by, selector) => { const a = resolveApp(selector); appendFileSync(${JSON.stringify(seen)}, JSON.stringify([by, a.name, a.dir, a.crate('gpu')]) + '\\n'); };
    await patch('agent-test.mjs', { sweepTestStores() {}, runTests: async ({ app }) => {
      note('runTests', app);
      return { passed: 1, failed: 0, results: [{ name: 'a', failures: [], store: 'test', end: { ops: 1, resources: {} } }] };
    } });
    await patch('agent.mjs', { open: async ({ app }) => { note('open', app); throw new Error('stubbed drive'); } });
    await patch('evidence.mjs', { recordRun: (app) => note('recordRun', app) });
  `);
  try {
    const r = runVerifyChild(['--preload', preload, resolve(scripts, 'verify.mjs'), 'web', '--app', 'original', '--json'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir } });
    const lines = existsSync(seen) ? readFileSync(seen, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : [];
    // The tests and the tour; a first screen at each width; the relaunch on the test's store; the run.
    assert.deepEqual(lines.map(([by]) => by).sort(), ['open', 'open', 'open', 'recordRun', 'runTests', 'runTests'], r.stdout + r.stderr);
    for (const [, name, at, gpu] of lines) assert.deepEqual([name, at, gpu], ['original', realpathSync(dir), 'original-gpu']);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 60_000);

test('verify shows a drive build as it starts and as it runs, not its other lines', () => {
  const lines = ['building for ios: app.contract changed', 'waiting for the build in another drive', '  still building (60 s): Compiling exact-kernel', 'kept the plan', 'warning: x'];
  assert.deepEqual(lines.filter(buildProgress), lines.slice(0, 3));
});

test('a server owner two processes up is found on every platform: the parent table, then the walk up it', () => {
  // `ps -A -o pid=,ppid=` pads its columns; Win32_Process's lines are as written.
  const posix = parentsOf('    1     0\n  420     1\n  500   420\n  612   500\n');
  assert.deepEqual(ancestors(612, posix), ['612', '500', '420']);
  const windows = parentsOf('0 0\r\n4 0\r\n7100 4\r\n7200 7100\r\n7300 7200\r\n');
  assert.deepEqual(ancestors(7300, windows), ['7300', '7200', '7100', '4']);
  assert.deepEqual(ancestors(7300, new Map()), ['7300'], 'a parent table that could not be read');
  assert.deepEqual(ancestors(10, new Map([[10, 11], [11, 10]])), ['10', '11'], 'a reused pid makes no loop');
  assert.ok(ancestors().includes(String(process.ppid)));
});

// The compiler, test runner and verify orchestration run. Host I/O, build/freshness checks,
// server lifecycle, semantics checks and evidence writes are substituted; the tour is skipped.
// The epoch-now case also controls wall time.
test.each(['moved clock', 'resource date', 'pinned date', 'duplicate names', 'extra replay result', 'end screenshot', 'authored screenshot', 'epoch now', 'first screen writes', 'signal exit', 'first screen crash', 'relaunch crash'])('an owned-server relaunch preserves its evidence: %s', (scenario) => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-verify-replay-')), preload = resolve(dir, 'stub.mjs');
  const duplicate = scenario === 'duplicate names', extra = scenario === 'extra replay result';
  const authoredShot = ['authored screenshot', 'extra replay result'].includes(scenario) ? resolve(dir, 'authored.png') : null;
  const steps = (value) => `  type "field" "${value}"\n  clock +86400000\n${authoredShot ? '  screenshot '+JSON.stringify(authoredShot)+'\n' : ''}`;
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Test"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), duplicate
    ? 'test "same" on ios\n  clock data\ntest "same" on web\n' + steps('Saved long value') + 'test "same"\n' + steps('x')
    : 'test "saved"\n' + (scenario === 'epoch now' ? '  epoch now\n' : scenario === 'pinned date' ? '  epoch "2026-10-01T00:00:00Z"\n' : '') + steps('Saved long value'));
  if (scenario === 'first screen crash') rmSync(resolve(dir, 'app.test.contract'));
  if (duplicate) {
    writeFileSync(resolve(dir, 'other.test.contract'), readFileSync(resolve(dir, 'app.test.contract')));
    writeFileSync(resolve(dir, 'app.test.contract'), 'test \"same\"\n' + steps('x'));
  }
  writeFileSync(preload, verifyPreload({ dir, store: dir + '/stores' }) + `
    let wall=Date.parse('2026-11-13T23:59:59Z');
    if(${scenario === 'epoch now'})Date.now=()=>wall;
    let used = false, serverItems = [], died = null, restarts = 0;
    const reset = async()=>{serverItems=[];used=false;died=null;restarts++;writeFileSync(dir+'/restarts.json',JSON.stringify(restarts));};
    await patch('app-server.mjs', {appServer:()=>({entry:'server.ts',args:[],url:'http://127.0.0.1:1',port:1,database:false}),answering:async()=>false,
      startServer:async()=>({fresh:reset,beforeTest:async()=>{if(used)await reset();used=true;},check(){},stop:async()=>{},exited:()=>${scenario === 'signal exit' ? 143 : 'died'},exits:()=>${scenario === 'signal exit' ? "['server.ts exited (signal SIGTERM) during the run']" : "died == null ? [] : ['server.ts exited (code 23) during the run']"},tail:()=>''})});
    await patch('evidence.mjs', {recordRun(){}});
    const captures = {};
    await patch('agent-check.mjs', {checkOp:async(s,args,{shots})=>{
      const vp = {w:s.width,h:844}, path=shots?.(vp,'light');
      if(path){captures[path]=(captures[path]??0)+1;writeFileSync(path,String(captures[path]));writeFileSync(dir+'/captures.json',JSON.stringify(captures));}
      if(${scenario === 'first screen crash'} && path?.endsWith('390x844-light.png'))died=23;
      if(${scenario === 'relaunch crash'} && path?.endsWith('web-relaunch.png'))died=23;
      return {text:'check web · light: no findings (text fits)',check:[{viewport:vp,scheme:'light',findings:[]}]};
    }});
    await patch('agent.mjs', {open:async(o)=>{
      const epoch = o.epoch ?? launch.launchFacts({}).epoch;
      if(${scenario === 'first screen writes'} && o.epoch == null){assert.deepEqual(serverItems,[],'each width opens an empty server');serverItems.push('opened');}
      const s = {host:'ios',now:0,width:o.size?.[0]??390,items:o.env?.EXACT_AGENT_STORAGE_FRESH ? [...serverItems] : [],ops:0,
        screenshot:async(path)=>{captures[path]=(captures[path]??0)+1;writeFileSync(path,String(captures[path]));writeFileSync(dir+'/captures.json',JSON.stringify(captures));return{};},
        clock:async(arg)=>{if(/^\\+\\d+$/.test(arg))s.now+=Number(arg.slice(1));return{};},
        type:async(id,value)=>{s.items=[value];serverItems=[value];s.ops++;return{};},
        state:async()=>({mutationRequests:0,resources:{day:Math.floor((epoch+s.now)/86400000),items:s.items},background:{done:s.ops,failed:0}}),
        tree:async()=>({nodes:[{id:1,type:'Text',props:{text:${scenario === 'resource date' ? "'Unchanged heading'" : "'Day '+Math.floor((epoch+s.now)/86400000)"}}}]}),
        op:async()=>({clock:s.now,lines:[]}),logs:async()=>({lines:[]}),close:async()=>{},resize:async(w)=>{s.width=w;},prefer:async()=>({})};
      // Model a saved value lost by the app on relaunch, with a date still shown on the first screen.
      return s;
    }});
    await patch('agent-test.mjs', (driven)=>({runTests:async(options)=>{
      if(options.atStep){if(${scenario === 'relaunch crash'})await options.running.fresh();return {passed:0,failed:0,results:[]};}
      const replay = options.only != null || options.testIndex != null;
      if(replay && ${scenario === 'epoch now'})wall+=2000;
      const r = await driven.runTests(options);
      if(replay){writeFileSync(dir+'/replayed.json',JSON.stringify({file:options.file.split('/').at(-1),index:options.testIndex,results:r.results.map(t=>({index:t.index,skipped:t.skipped}))}));
        if(${extra})r.results.push({...r.results[0]});}
      return r;
    }}));
  `);
  try {
    const evidence = resolve(dir, '.exact', 'verify');
    if (authoredShot) {
      mkdirSync(evidence, { recursive: true });
      for (const name of ['web-stale.png', 'android-stale.png', 'web-notes.txt']) writeFileSync(resolve(evidence, name), 'previous run');
    }
    const r = runVerifyChild(['--preload', preload, resolve(import.meta.dir, 'verify.mjs'), 'web', '--app', dir, '--json', '--shots', resolve(dir, 'shots')]);
    const verdict = JSON.parse(r.stdout);
    if(scenario === 'first screen writes')assert.ok(verdict.checks.every(c=>!c.error),r.stdout+r.stderr);
    if(scenario === 'signal exit')assert.match(verdict.server.died,/exited \(signal SIGTERM\)/);
    if(['first screen crash','relaunch crash'].includes(scenario)){
      assert.match(verdict.server.died ?? '',/exited \(code 23\)/, r.stdout+r.stderr);
      assert.equal(r.status,1,'a server crash fails verify');
      assert.ok(JSON.parse(readFileSync(resolve(dir,'restarts.json'),'utf8')) >= 3,'later restarts succeed');
    }
    if (extra) assert.match(verdict.relaunch.error, /exactly one.*executed result/, r.stdout + r.stderr);
    else if (duplicate) {
      assert.equal(verdict.relaunch.error, undefined, r.stdout + r.stderr);
      assert.deepEqual(JSON.parse(readFileSync(resolve(dir, 'replayed.json'), 'utf8')), {file:'other.test.contract',index:1,results:[{index:1}]});
    } else if (!['end screenshot','first screen crash'].includes(scenario)) assert.ok(verdict.relaunch.problems?.some(p=>p.includes('lost')), r.stdout + r.stderr);
    const captures = JSON.parse(readFileSync(resolve(dir, 'captures.json'), 'utf8'));
    if (authoredShot) {
      assert.equal(existsSync(resolve(evidence, 'web-stale.png')), false);
      for (const name of ['android-stale.png', 'web-notes.txt']) assert.equal(readFileSync(resolve(evidence, name), 'utf8'), 'previous run');
      assert.equal(captures[authoredShot],1,'replay must not overwrite an authored screenshot, even if replay fails');
      assert.equal(readFileSync(resolve(dir,'shots','web-t1-authored.png'),'utf8'),'1');
      assert.ok(Object.keys(captures).some(p=>p.includes('/replay/')), 'replay writes its own screenshot');
    }
    const originals = Object.entries(captures).filter(([p])=>/web-t\d+-/.test(p));
    assert.equal(originals.length, scenario === 'first screen crash' ? 0 : duplicate ? 3 : 1);
    for (const [path,count] of originals) {
      assert.equal(count,1, 'replay must not overwrite '+path);
      assert.equal(readFileSync(resolve(dir,'shots',path.split('/').at(-1)),'utf8'),'1');
    }
  } finally {rmSync(dir,{recursive:true,force:true});}
}, 30000);

// These exercise native verify orchestration with host I/O substituted; no Windows or iOS device is used.
test.each(['ios', 'windows'])('verify %s captures a fresh server after replay', (host) => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-verify-capture-')), preload = resolve(dir, 'stub.mjs');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Test"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "saved"\n');
  writeFileSync(preload, verifyPreload({ dir }) + `
    const host=${JSON.stringify(host)};
    const cp=await import('node:child_process'), spawn=cp.spawn;
    mock.module('node:child_process',()=>({...cp,spawn:()=>spawn(process.execPath,['-e','console.log("[]")'])}));
    await patch('agent-build.mjs',{buildFirst:async()=>0,windowsBuildFirst:async()=>0,windowsBuild:()=>({bin:'unused'})});
    // Seeding a native build takes an OS file lock, which under the win32 this preload claims is Win32's LockFileEx.
    await patch('web-build.mjs',(webBuild)=>({privateNativeBuild:(...args)=>({...webBuild.privateNativeBuild(...args),seed:async()=>{}})}));
    let rows=[],used=false,passes=0;
    const reset=async()=>{rows=[];used=false;};
    await patch('app-server.mjs',{appServer:()=>({entry:'server.ts',args:[],url:'http://127.0.0.1:1',port:1,database:false}),answering:async()=>false,
      startServer:async()=>({fresh:reset,beforeTest:async()=>{if(used)await reset();used=true;},check(){},stop:async()=>{},exits:()=>[],tail:()=>''})});
    await patch('agent-test.mjs',{runTests:async(o)=>{
      await o.running.beforeTest(); rows=['test leftover']; passes++;
      return {passed:1,failed:0,results:[{name:'saved',index:0,store:'kept',failures:[],end:{ops:1,resources:{}}}]};
    }});
    const capture=()=>writeFileSync(dir+'/capture.json',JSON.stringify({rows,passes}));
    await patch('../host/windows/build.mjs',{openOnDesktop:async()=>{capture();return {error:'captured'};}});
    await patch('../host/apple/feel/probe.mjs',{recorderEnv:()=>({}),play:async()=>({}),finish:()=>({}),summary:()=>''});
    await patch('agent-check.mjs',{checkOp:async()=>({text:'check ios · light: no findings (text fits)',check:[{viewport:{w:390,h:844},scheme:'light',findings:[]}]})});
    await patch('agent.mjs',{open:async(o)=>{
      if(o.touch){capture();throw new Error('captured');}
      return {host,clock:async()=>({}),state:async()=>({resources:{},background:{done:0,failed:0}}),tree:async()=>({nodes:[]}),
        op:async()=>({}),logs:async()=>({lines:[]}),layout:async()=>({}),prefer:async()=>({}),screenshot:async()=>{},close:async()=>{}};
    }});
    await patch('evidence.mjs',{recordRun(){}});
    if(host==='windows')Object.defineProperty(process,'platform',{value:'win32'});
  `);
  try {
    const r = runVerifyChild(['--preload', preload, resolve(import.meta.dir, 'verify.mjs'), host, '--app', dir, '--json']);
    assert.ok(existsSync(resolve(dir, 'capture.json')), r.stdout + r.stderr);
    assert.deepEqual(JSON.parse(readFileSync(resolve(dir, 'capture.json'), 'utf8')), {rows:[],passes:2}, 'capture sees the empty server after the chosen test was replayed');
  } finally { rmSync(dir, {recursive:true,force:true}); }
}, 30000);

// The tour and server lifecycle run unchanged; only the host, build and server process I/O are substituted.
test('verify retains an earlier tour server crash after a later tour test succeeds', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-verify-tour-')), preload = resolve(dir, 'stub.mjs');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Test"\n');
  writeFileSync(resolve(dir, 'app.test.contract'), 'test "early"\n  clock data\ntest "late"\n  clock data\n');
  writeFileSync(preload, verifyPreload({ dir, store: dir + '/stores' }) + `
    await patch('port-lock.mjs',{holderOf:async()=>null,takePort:async()=>()=>{}});
    mock.module('node:net',()=>({createServer:()=>({once(){},listen(o,done){done();},close(done){done();}})}));
    let child=null, group=null, token=null, launches=0, touring=false, tours=0;
    // The server's supervisor is substituted: its group holds one server, whose start and exit it reports on stdout, and whose end it records.
    const supervised=()=>{
      let say, out, end;
      const group={alive:true,exit(status){if(!group.alive)return;group.alive=false;say(new TextEncoder().encode(JSON.stringify(status)+'\\n'));}};
      child={pid:65000,exitCode:null,signalCode:null,stdout:new ReadableStream({start(c){out=c;say=b=>c.enqueue(b);say(new TextEncoder().encode('{"started":true,"group":65000}\\n'));}}),stderr:new ReadableStream({start(c){c.close();}}),
        exited:new Promise(done=>{end=done;}),kill(){group.exit({exitCode:null,signalCode:'SIGKILL'});writeFileSync(dir+'/.exact/verify/p1/ended-65000',JSON.stringify({group:65000,token}));out.close();child.exitCode=0;end(0);}};
      return group;
    };
    const spawnServer=Bun.spawn;
    spyOn(Bun,'spawn').mockImplementation((args,o)=>{
      if(args[2]!=='supervise')return spawnServer(args,o);
      launches++;token=args[5];group=supervised();return child;
    });
    spyOn(process,'kill').mockImplementation((pid,signal)=>{
      assert.equal(pid,-65000);
      if(!signal){if(group.alive)return true;throw Object.assign(new Error('no such group'),{code:'ESRCH'});}
      group.exit({exitCode:null,signalCode:signal});return true;
    });
    spyOn(globalThis,'fetch').mockImplementation(async()=>{if(!child)throw new Error('not ready');return new Response('ok');});
    await patch('app-server.mjs',{appServer:()=>({entry:'server.ts',args:[],url:'http://127.0.0.1:1',port:1,database:false})});
    await patch('evidence.mjs',{recordRun(){}});
    await patch('agent-check.mjs',{checkOp:async()=>({text:'check web · light: no findings (text fits)',check:[{viewport:{w:390,h:844},scheme:'light',findings:[]}]})});
    await patch('agent.mjs',{open:async()=>{
      const tour=touring ? ++tours : 0;
      if(tour===2)writeFileSync(dir+'/later.json',JSON.stringify({launches,alive:group.alive}));
      return {host:'web',now:0,carrier:{reset:async()=>{}},
        clock:async()=>{if(tour===1)group.exit({exitCode:23,signalCode:null});return{};},
        state:async()=>({mutationRequests:0,resources:{},background:{done:0,failed:0}}),tree:async()=>({nodes:[]}),
        op:async()=>({clock:0,nodes:[],lines:[],viewport:{w:390,h:844}}),logs:async()=>({lines:[]}),prefer:async()=>({}),resize:async()=>{},screenshot:async()=>{},close:async()=>{}};
    }});
    await patch('agent-test.mjs',(driven)=>({runTests:async(o)=>{
      touring=!!o.atStep;
      const r=await driven.runTests(o);
      if(touring){assert.deepEqual([r.passed,r.failed],[1,1]);writeFileSync(dir+'/tour.json',JSON.stringify(r));}
      touring=false;return r;
    }}));
  `);
  try {
    const r = runVerifyChild(['--preload', preload, resolve(import.meta.dir, 'verify.mjs'), 'web', '--app', dir, '--json']);
    assert.ok(existsSync(resolve(dir, 'tour.json')), r.stdout + r.stderr);
    const verdict = JSON.parse(r.stdout), later = JSON.parse(readFileSync(resolve(dir, 'later.json'), 'utf8'));
    assert.deepEqual([verdict.tests.passed,verdict.tests.failed],[2,0],r.stdout+r.stderr);
    assert.equal(later.alive,true,'the later tour test starts on a healthy replacement');
    assert.match(verdict.server.died ?? '', /server\.ts exited \(code 23\)/, r.stdout + r.stderr);
    assert.equal(r.status,1,'a crash in any tour test fails verify');
  } finally {rmSync(dir,{recursive:true,force:true});}
}, 30000);
test('runVerifyChild reports a child timeout instead of letting JSON.parse fail on EOF', () => { assert.throws(() => runVerifyChild(['-e', 'setTimeout(() => {}, 5000)'], { timeout: 50 }), /verify child timed out after 50 ms/); });
