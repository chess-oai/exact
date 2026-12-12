// @ref LLP 1094.002 D6 — an authored test drags custom items in from outside the page and expects a refusal,
// through the runner, the web carrier and the web host.
import { afterAll, test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runTests } from './agent-test.mjs';
import { refusalsOf } from './verify.mjs';
import { engineTests } from './coverage.mjs';
import { serveBuildTree } from '../host/web/serve.mjs';

const engineTest = await engineTests(['chromium']);

const scratches = [];
afterAll(() => { for (const dir of scratches) rmSync(dir, { recursive: true, force: true }); });

engineTest.chromium('a test drags a landmark over a tile, drops it, and expects the tile to refuse one it holds', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-drop-items-'));
  scratches.push(dir);
  const contract = join(dir, 'app.contract'), file = join(dir, 'app.test.contract'), plan = join(dir, 'app.plan'), dist = join(dir, 'dist');
  writeFileSync(contract, `component App
  state enters = 0
  state leaves = 0
  state drops = 0
  state taken = ""
  state wonType = ""
  state wonIndex = -1
  state itemCount = -1
  state rule = "drop"
  state gateAccept = "x-exact/place"
  state gateLog = ""
  state childRule = "none"
  state shelfEnters = 0
  state shelfLeaves = 0
  state shelfOvers = 0
  state neg = -1
  action enter(e: DragEvent)
    enters = enters + 1
  action leave(e: DragEvent)
    leaves = leaves + 1
  action took(e: DragEvent)
    drops = drops + 1
    itemCount = e.items.length
    taken = match e.items.at(0) { case some(it) => it.data, case none => "" }
    wonType = match e.items.at(0) { case some(it) => it.type, case none => "" }
    wonIndex = match e.items.at(0) { case some(it) => it.index, case none => -1 }
  action gateEnter(e: DragEvent)
    gateLog = gateLog + "enter,"
  action gateLeave(e: DragEvent)
    gateLog = gateLog + "leave,"
    gateAccept = "x-exact/place, x-exact/landmark"
  action gateDrop(e: DragEvent)
    gateLog = gateLog + "drop,"
  action opened(e: DragEvent)
    childRule = "x-exact/landmark"
  action shelfEntered(e: DragEvent)
    shelfEnters = shelfEnters + 1
  action shelfLeft(e: DragEvent)
    shelfLeaves = shelfLeaves + 1
  action shelfOver(e: DragEvent)
    shelfOvers = shelfOvers + 1
  action trapLeave(e: DragEvent)
    leaves = leaves + range(neg).length
  view
    column
      box testId="tile" width=200 height=120 drop=took dropAccept="x-exact/landmark, x-exact/place" dropReject=["held"] dragenter=enter dragleave=leave
        text "Tile"
      box testId="bad" width=200 height=120 drop=took dropAccept=rule
        text "Bad"
      box testId="gate" width=200 height=120 drop=gateDrop dropAccept=gateAccept dragenter=gateEnter dragleave=gateLeave
        text "Gate"
      column width=200 height=120 dragenter=opened
        box testId="opening" width=100 height=60 drop=took dropAccept=childRule
      column width=200 height=120 dragenter=shelfEntered dragleave=shelfLeft dragover=shelfOver
        box testId="shut" width=100 height=60 drop=took dropAccept="none"
      box testId="trap-reject" width=200 height=60 drop=took dropAccept="x-exact/landmark, x-exact/place" dropReject=["held"] dragleave=trapLeave
        text "TrapReject"
      column width=200 height=60 dragleave=trapLeave
        box testId="trap-shut" width=100 height=40 drop=took dropAccept="none"
`);
  writeFileSync(file, `test "a new landmark drops, and a held one is entered and refused"
  tap "tile" dragenter item "x-exact/landmark" "fuji"
  expect state enters == 1
  tap "tile" drop item "x-exact/landmark" "fuji"
  expect state drops == 1
  expect state taken == "fuji"
  expect state leaves == 0
  tap "tile" dragenter item "x-exact/landmark" "held"
  expect state enters == 2
  tap "tile" drop item "x-exact/landmark" "held" refused
  expect state leaves == 1
  expect state drops == 1
test "the first type the target takes wins the web's one item"
  tap "tile" drop item "x-exact/place" "p" item "x-exact/landmark" "l"
  expect state wonType == "x-exact/landmark"
  expect state wonIndex == 0
  expect state itemCount == 1
  expect state taken == "l"
test "a refused step fails when the host takes the drop"
  tap "tile" drop item "x-exact/landmark" "fuji" refused
test "a value too long to arrive is the host's refusal, which verify expects"
  tap "tile" drop item "x-exact/landmark" "${'x'.repeat(65_537)}" refused
  expect state drops == 0
test "a target whose bound rule is invalid refuses, and its rule stays a finding"
  tap "bad" drop item "x-exact/landmark" "fuji" refused
test "a drop of another value ends the held drag before the target judges it"
  tap "gate" dragenter item "x-exact/place" "old"
  tap "gate" drop item "x-exact/landmark" "new"
  expect state gateLog == "enter,leave,enter,drop,"
test "a refused step fails when the page throws as the held drag leaves"
  tap "tile" dragenter item "x-exact/landmark" "fuji"
  tap "bad" drop item "x-exact/landmark" "fuji" refused
test "two items of one type are no offer a refused step can expect on the web"
  tap "tile" drop item "x-exact/landmark" "a" item "x-exact/landmark" "b" refused
test "a refusing target's ancestor hears the drag enter and leave"
  tap "shut" drop item "x-exact/landmark" "v" refused
  expect state shelfEnters == 1
  expect state shelfLeaves == 1
  expect state shelfOvers == 0
  expect state drops == 0
test "a refused step fails when an ancestor's dragenter makes the target take the drop"
  tap "opening" drop item "x-exact/landmark" "v" refused
test "the page reads a custom value only at the drop"
  tap "tile" dragenter item "x-exact/place" "p"
  tap "tile" drop item "x-exact/landmark" "fuji"
  expect state taken == "fuji"
test "a refused step fails when a release dragleave action traps"
  tap "trap-reject" drop item "x-exact/landmark" "held" refused
test "a refused step fails when a nodrop release dragleave action traps"
  tap "trap-shut" drop item "x-exact/landmark" "v" refused
test "a refused step fails when a held drag dragleave action traps"
  tap "trap-reject" dragenter item "x-exact/place" "old"
  tap "bad" drop item "x-exact/landmark" "fuji" refused
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const compiler = join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'debug', 'contract');
  const compile = spawnSync(compiler, ['build', contract, '-o', plan], { cwd: root, encoding: 'utf8' });
  expect(compile.status, compile.stderr).toBe(0);
  writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'DropItems', app: { id: 'test.dropitems', name: 'DropItems' }, host: { web: {} }, rust: false }));
  const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'dropitems', '--plan', plan, '--out', dist, '--render', 'none'],
    { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
  expect(build.status, build.stderr).toBe(0);
  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  try {
    // What `verify` would count as the app's refusals at each test's end
    const expected = [], found = [], seen = [];
    const r = await runTests({ host: 'web', file, app: dir, webDist: dist, url: `http://127.0.0.1:${server.address().port}/`,
      atEnd: async (s, t) => {
        expected[t.index] = t.expectedRefusals;
        found[t.index] = refusalsOf(await s.op({ op: 'logs', since: 0 }), t.expectedRefusals);
        seen[t.index] = JSON.parse(await s.carrier.evaluate('JSON.stringify(globalThis.__exactSeen ?? [])'));
        return {};
      },
      // The held drag's `dragleave` throws in the page once it is held, as a listener of the page's may
      atStep: async (s, { name, op }) => {
        if (name.includes('the page throws') && op === 'tap') await s.carrier.evaluate("document.addEventListener('dragleave', () => { throw new Error('a leave listener failed'); }, { capture: true, once: true }), true");
        // What a listener of the page's reads of the custom value at each `dragover` and `drop` from here on
        if (name.includes('reads a custom value') && op === 'tap') await s.carrier.evaluate("globalThis.__exactSeen ??= (['dragover', 'drop'].forEach((type) => document.addEventListener(type, (e) => globalThis.__exactSeen.push(`${type}:${e.dataTransfer?.getData('x-exact/landmark') ?? ''}`), true)), []), true");
      } });
    expect(r.results[0].failures).toEqual([]);
    expect(r.results[1].failures).toEqual([]);
    expect(r.results[2].failures.join('\n')).toContain('the host took the drop that this step expects it to refuse');
    expect(r.results[3].failures).toEqual([]);
    expect(expected[3]).toEqual([expect.stringContaining('drop: refused: nothing it carried arrived')]);
    expect(found[3]).toEqual([]);
    expect(r.results[4].failures).toEqual([]);
    expect(found[4]).toEqual([expect.stringContaining('dropAccept: refused: invalid token "drop"')]);
    expect(r.results[5].failures).toEqual([]);
    expect(r.results[6].failures.join('\n')).toContain('the host refused the drop, but the page threw meanwhile: exception: Error: a leave listener failed');
    expect(r.results[7].failures.join('\n')).toContain('two items of type x-exact/landmark');
    expect(r.results[8].failures).toEqual([]);
    expect(r.results[9].failures.join('\n')).toContain('the host took the drop that this step expects it to refuse');
    expect(r.results[10].failures).toEqual([]);
    expect(seen[10].filter((e) => e.startsWith('dragover:'))).not.toEqual([]);
    expect(seen[10].filter((e) => e.startsWith('dragover:') && e !== 'dragover:')).toEqual([]);
    expect(seen[10].filter((e) => e.startsWith('drop:'))).toEqual(['drop:fuji']);
    expect(r.results[11].failures.join('\n')).toContain('took no drop');
    expect(r.results[12].failures.join('\n')).toContain('took no drop');
    expect(r.results[13].failures.join('\n')).toContain('took no drop');
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}, 180_000);

engineTest.chromium('file endings in dropAccept accept matching files and refuse others on both web targets', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-drop-endings-'));
  scratches.push(dir);
  mkdirSync(join(dir, 'upper'), { recursive: true });
  writeFileSync(join(dir, 'rows.csv'), 'id,amount\n1,10\n');
  writeFileSync(join(dir, 'upper/ROWS.CSV'), 'id,amount\n2,20\n');
  writeFileSync(join(dir, 'notes.txt'), 'not a csv\n');
  writeFileSync(join(dir, 'README'), 'no ending\n');
  const contract = join(dir, 'app.contract'), file = join(dir, 'app.test.contract'), plan = join(dir, 'app.plan'), jsDist = join(dir, 'dist');
  writeFileSync(contract, `component App
  state taken = 0
  action took(e: DragEvent)
    taken = taken + e.files.length
  view
    main
      view testId="zone" drop=took dropAccept="text/csv,.csv" width="12rem" height="6rem"
        text "Drop a CSV"
      text \`\${taken}\`
`);
  writeFileSync(file, `test "file endings deliver matching files and refuse non-matching ones"
  tap "zone" drop file "rows.csv"
  expect state taken == 1
  tap "zone" drop file "upper/ROWS.CSV"
  expect state taken == 2
  tap "zone" drop file "notes.txt" refused
  expect state taken == 2
  tap "zone" drop file "README" refused
  expect state taken == 2
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const compiler = join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'debug', 'contract');
  const compile = spawnSync(compiler, ['build', contract, '-o', plan], { cwd: root, encoding: 'utf8' });
  expect(compile.status, compile.stderr).toBe(0);
  writeFileSync(join(dir, 'app.json'), JSON.stringify({ name: 'DropEndings', app: { id: 'test.dropendings', name: 'DropEndings' }, host: { web: {} }, rust: false }));
  writeFileSync(join(dir, 'app.ts'), "export const appId = 'test.dropendings';\nexport const grants = '';\nexport function answer(): never { throw new Error('no sources'); }\n");
  const jsBuild = spawnSync(process.execPath, ['host/web-js/build.mjs', 'dropendings', '--plan', plan, '--out', jsDist, '--render', 'none'],
    { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
  expect(jsBuild.status, jsBuild.stderr).toBe(0);

  const runTarget = async (dist, reloadPlan = null) => {
    const server = createServer((req, res) => {
      if (reloadPlan && req.url === '/__plan') {
        res.writeHead(200, { 'content-type': 'application/octet-stream' });
        res.end(readFileSync(reloadPlan));
        return;
      }
      serveBuildTree(dist, req, res);
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    try {
      const r = await runTests({
        host: 'web', file, app: dir, webDist: dist,
        ...(reloadPlan ? { plan: reloadPlan } : {}),
        url: `http://127.0.0.1:${server.address().port}/`,
      });
      expect(r.results[0].failures).toEqual([]);
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  };

  await runTarget(jsDist);

  const envWasm = process.env.EXACT_WEB_DIST;
  if (envWasm && existsSync(join(envWasm, 'app.wasm'))) {
    await runTarget(envWasm, plan);
  } else {
    const wasmDist = join(dir, 'wasm-dist');
    const wasmBuild = spawnSync(process.execPath, ['host/web/build.mjs', '--wasm'],
      { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: wasmDist, EXACT_WEB_LINK: 'all' }, encoding: 'utf8' });
    expect(wasmBuild.status, wasmBuild.stderr).toBe(0);
    await runTarget(wasmDist);
  }
}, 240_000);
