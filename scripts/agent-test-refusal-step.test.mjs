import { expect, test } from 'bun:test';
import { createServer } from 'node:http';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { serveBuildTree } from '../host/web/serve.mjs';
import { engineTests } from './coverage.mjs';
import { actionRefusals, runTests } from './agent-test.mjs';

const engineTest = await engineTests(['chromium']);

test('actionRefusals matches Web JS and Rust runner commit refusals and poisonings without false positives', () => {
  const lines = [
    't=0 boot: 4 nodes, epoch 1',
    't=10 refused action (openEmpty): Trap(PathParameter { pc: 15 }) in action "openEmpty": route "item" parameter "id" cannot be empty, `.` or `..`',
    't=12 refused saved then (finish): Trap(IterationLimit { pc: 7 }) in action "finish": past the 65,536 list steps one evaluation may take',
    't=15 poisoned (bigList): Instance(Trap(IterationLimit { pc: 4 })) in site 2 each subject: past the 65,536 list steps one evaluation may take',
    't=20 press view 3 (openEmpty) refused: Trap(PathParameter { pc: 15 }) in action "openEmpty": route "item" parameter "id" cannot be empty, `.` or `..`',
    't=22 act badSlug refused: Trap(PathParameter { pc: 9 }) in derive "link": route "item" parameter "id" cannot be empty, `.` or `..`',
    't=25 press view 4 (bigList) poisoned the runner: Instance(Trap(IterationLimit { pc: 4 })) in view 4 (site 2) each subject',
    't=30 timer 0 (tick) refused: Trap(IterationLimit { pc: 1 }) in action "tick"',
    // Non-action-refusal journal lines that must not match:
    't=31 press view 1 refused: NoHandler { view: 1, event: "press" }',
    't=32 press view 99 refused: UnknownView(99)',
    't=33 refused reply save; wall 10ms: server declined',
    't=34 drop: refused: unsupported media type',
    't=35 router launch refused: no route matches /missing',
    't=36 requestFullscreen refused: fullscreen API is unavailable',
    't=37 scrollIntoView "missing" refused: no live node with that id',
    't=38 site 3: href trapped Trap(PathParameter { pc: 15 }): route "item" parameter "id" cannot be empty, `.` or `..`; unset',
    't=39 view 5 (site 3): href trapped Trap(PathParameter { pc: 15 }): route "item" parameter "id" cannot be empty, `.` or `..`; unset',
    't=40 send save, made before the data source was ready, refused: offline',
  ];

  expect(actionRefusals(lines)).toEqual([
    'refused action (openEmpty): Trap(PathParameter { pc: 15 }) in action "openEmpty": route "item" parameter "id" cannot be empty, `.` or `..`',
    'refused saved then (finish): Trap(IterationLimit { pc: 7 }) in action "finish": past the 65,536 list steps one evaluation may take',
    'poisoned (bigList): Instance(Trap(IterationLimit { pc: 4 })) in site 2 each subject: past the 65,536 list steps one evaluation may take',
    'press view 3 (openEmpty) refused: Trap(PathParameter { pc: 15 }) in action "openEmpty": route "item" parameter "id" cannot be empty, `.` or `..`',
    'act badSlug refused: Trap(PathParameter { pc: 9 }) in derive "link": route "item" parameter "id" cannot be empty, `.` or `..`',
    'press view 4 (bigList) poisoned the runner: Instance(Trap(IterationLimit { pc: 4 })) in view 4 (site 2) each subject',
    'timer 0 (tick) refused: Trap(IterationLimit { pc: 1 }) in action "tick"',
  ]);
});

engineTest.chromium('test web reports a refused action and poisoning at the step that caused it', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const dir = mkdtempSync(join(tmpdir(), 'exact-refusal-step-'));
  const dist = join(dir, 'dist');
  const file = join(dir, 'app.test.contract');
  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const origin = `http://127.0.0.1:${server.address().port}`;

  try {
    writeFileSync(join(dir, 'app.json'), JSON.stringify({
      name: 'Refusal Step',
      app: { id: 'test.refusal-step', name: 'Refusal Step' },
      host: { web: {} },
      rust: false,
    }));
    writeFileSync(join(dir, 'app.contract'), `routes nav
  home "/"
  item "/items/:id"

component App
  state emptyId = ""
  state slug = "ok"
  state n = 1
  state status = "idle"
  action openEmpty
    nav = go(nav, path("item", emptyId))
  action openValid
    nav = go(nav, path("item", "42"))
  action bigList
    n = 100000
  action badHref
    slug = ""
    status = "ok"
  view
    column
      button "Open empty" testId="open-empty" press=openEmpty
      button "Open valid" testId="open-valid" press=openValid
      button "Poison" testId="poison" press=bigList
      button "Bad href" testId="bad-href" press=badHref
      link href=path("item", slug) testId="go"
        text "Go"
      text status testId="status"
      if top(nav).name == "item"
        text "Item view" testId="item"
      for i in range(n) key=i
        text \`\${i}\`
`);
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'refusal-step', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect(status, stdout + stderr).toBe(0);

    writeFileSync(file, `test "refused path parameter fails at tap step"
  tap "open-empty"
  expect tree has "item"

test "poisoned each subject fails at tap step"
  tap "poison"
  expect tree has "item"

test "binding trap unsets its row without failing the step"
  tap "bad-href"
  expect text "status" == "ok"

test "valid path parameter passes"
  tap "open-valid"
  expect tree has "item"
`);

    const run = await runTests({
      host: 'web', app: dir, file, webDist: dist, url: `${origin}/`,
      env: { XDG_CACHE_HOME: join(dir, 'cache') },
    });

    const byName = Object.fromEntries(run.results.map((r) => [r.name, r]));

    expect(byName['refused path parameter fails at tap step'].failures).toHaveLength(1);
    expect(byName['refused path parameter fails at tap step'].failures[0]).toMatch(
      /^refused path parameter fails at tap step: line 2: refused action \(openEmpty\): Trap\(PathParameter \{ pc: \d+ \}\) in action "openEmpty": route "item" parameter "id" cannot be empty, `\.` or `\.\.`$/,
    );

    expect(byName['poisoned each subject fails at tap step'].failures).toHaveLength(1);
    expect(byName['poisoned each subject fails at tap step'].failures[0]).toMatch(
      /^poisoned each subject fails at tap step: line 6: poisoned \(bigList\): Instance\(Trap\(IterationLimit/,
    );

    expect(byName['binding trap unsets its row without failing the step'].failures).toEqual([]);
    expect(byName['valid path parameter passes'].failures).toEqual([]);
  } finally {
    server.stop?.(true);
    server.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
