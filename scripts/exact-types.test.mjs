import { afterEach, test } from 'bun:test';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, delimiter, dirname, resolve } from 'node:path';
import { appManifestDigest, publicFileCards } from '../host/web/serve.mjs';
import { checkWarningLine, checkWarnings, compilerWarnings, contractSourceDir, typeDiagnostics, warningLines } from './app-cli.mjs';
import { claimPort } from './port-lock.mjs';
import { loopWebDist } from './web-build.mjs';
import { modulesMissing, modulesRefusal } from './paths.mjs';
import { createApp } from '../game/new.mjs';
import { ROOT, hostTriple } from './tools.mjs';
import { spawnOwned, stopAll } from './test-children.mjs';
mkdirSync(resolve(import.meta.dir, '../target'), { recursive: true });

afterEach(() => stopAll());

test('native live reload finds the wasm loop and honors explicit plan and dist paths', async () => {
  const { devPlan } = await import('./exact.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-live-plan-'));
  const app = { dir, target: resolve(dir, 'target'), id: 'test.live', displayName: 'Live', manifest: {} };
  const previous = { EXACT_WEB_DIST: process.env.EXACT_WEB_DIST, EXACT_DEV_PLAN: process.env.EXACT_DEV_PLAN };
  try {
    delete process.env.EXACT_WEB_DIST; delete process.env.EXACT_DEV_PLAN;
    const dist = loopWebDist(app, 'wasm'), plan = Buffer.alloc(36 + app.id.length);
    plan.write('EXPL'); plan.writeUInt32LE(app.id.length, 32); plan.write(app.id, 36);
    mkdirSync(dist, { recursive: true });
    for (const file of ['app.wasm', 'glue.js', 'navigation.js', 'index.html', 'manifest.json']) writeFileSync(resolve(dist, file), 'fixture');
    writeFileSync(resolve(dist, 'app.plan'), plan);
    writeFileSync(resolve(dist, 'exact.json'), JSON.stringify({ exact: 1, app: { id: app.id, name: app.displayName }, plan: { url: './app.plan', bytes: plan.length, sha256: createHash('sha256').update(plan).digest('hex') } }));
    writeFileSync(resolve(dist, '.exact-build.json'), JSON.stringify({ exactBuild: 1, app: { id: app.id, name: app.displayName }, manifestSha256: appManifestDigest(app), files: await publicFileCards(dist) }));
    assert.equal((await devPlan(app)).path, resolve(dist, 'app.plan'));
    process.env.EXACT_WEB_DIST = resolve(dir, 'explicit-dist');
    assert.equal((await devPlan(app)).path, null);
    assert.match((await devPlan(app)).why, /explicit-dist/);
    process.env.EXACT_WEB_DIST = dist;
    assert.equal((await devPlan(app)).path, resolve(dist, 'app.plan'));
    process.env.EXACT_DEV_PLAN = resolve(dir, 'explicit.plan');
    assert.equal((await devPlan(app)).path, process.env.EXACT_DEV_PLAN);
  } finally {
    for (const [name, value] of Object.entries(previous)) { if (value === undefined) delete process.env[name]; else process.env[name] = value; }
    rmSync(dir, { recursive: true, force: true });
  }
});

function inDir(body) {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-types-'));
  try { return body(dir); } finally { rmSync(dir, { recursive: true, force: true }); }
}

test('the ranked preview names the remainder and the JSON and web drive records keep every warning', async () => {
  const root = resolve(import.meta.dir, '..');
  const { compilerCargo, toolEnv } = await import('./tools.mjs');
  const { bakeWarnings } = await import('./linked-plan.mjs');
  const cargo = compilerCargo('build', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js', extra: ['-p', 'contract', '--message-format=json'] });
  const build = spawnSync(cargo.cmd, cargo.pre, { cwd: root, env: cargo.env, encoding: 'utf8', timeout: 120_000, maxBuffer: 16 * 1024 * 1024 });
  assert.equal(build.status, 0, build.stderr || build.error?.message);
  const artifacts = build.stdout.trimEnd().split('\n').map(JSON.parse).filter(message => message.reason === 'compiler-artifact' && message.executable);
  const compiler = name => {
    const cmd = artifacts.find(message => message.target.name === name)?.executable;
    assert.ok(cmd, `Cargo supplied ${name}`);
    return { cmd, env: toolEnv() };
  };
  const contract = compiler('contract'), web = compiler('exact-web-js');
  inDir(dir => {
    const source = resolve(dir, 'app.contract');
    const bin = (tool, args, cwd = dir, input) => spawnSync(tool.cmd, args, { cwd, env: tool.env, input, encoding: 'utf8', timeout: 15_000 });
    const preview = (text) => /^  … and (\d+) more \(`(.+)` lists them all\)$/m.exec(text);
    const fixture = (n) => `component Readassign\n  state count = 0\n  state shown = 0\n  action show\n    shown = count\n  action step\n    count = count + 1\n${n ? '    show()\n' : ''}  view\n    main testId="root"\n      button press=step testId="step"\n        text \`\${count}/\${shown}\`\n${'      button press=step\n        image "symbol:star"\n'.repeat(Math.max(0, n - 1))}`;
    const ids = (lines) => lines.map(line => / warning \[([\w-]+)\]/.exec(line)[1]);
    const cases = [];
    for (let n = 0; n <= 45; n++) {
      writeFileSync(source, fixture(n));
      const human = bin(contract, ['build', 'app.contract']);
      const json = bin(contract, ['build', 'app.contract', '--json']);
      const baked = bin({ ...web, env: { ...web.env, EXACT_WARNINGS_WHOLE: '1' } }, ['js', source, '-o', resolve(dir, 'web')], root);
      for (const reply of [human, json, baked]) assert.equal(reply.status, 0, reply.stderr || reply.error?.message);
      assert.equal(json.stderr, '');
      const records = compilerWarnings(baked.stderr, dir);
      const said = warningLines(dir, 'web', records);
      const file = readFileSync(resolve(dir, '.exact/warnings-web.txt'), 'utf8').split('\n').filter(Boolean);
      cases.push({ human, json: JSON.parse(json.stdout), file, said });
    }
    for (const [n, { human, json, file, said }] of cases.entries()) {
      const shown = Math.min(n, 20);
      const expected = [...Array(Math.max(0, n - 1)).fill('lower-button-unlabelled'), ...(n ? ['analyze-read-after-assign'] : [])];
      assert.equal(json.length, n, `JSON at ${n} warnings`);
      assert.deepEqual(json.map(w => w.id), expected);
      assert.deepEqual(ids(compilerWarnings(human.stderr, dir)), expected.slice(0, shown));
      assert.equal(Number(preview(human.stderr)?.[1] ?? 0), n - shown, `preview at ${n} warnings`);
      assert.deepEqual(ids(file), expected, `drive record at ${n} warnings`);
      if (n) assert.match(said.at(-1), new RegExp(`^compiler: ${n} warning${n === 1 ? '' : 's'}\\b`));
      else assert.deepEqual(said, []);
    }

    writeFileSync(source, fixture(22));
    const launcher = resolve(dir, 'exact.mjs');
    writeFileSync(launcher, `import { run } from ${JSON.stringify(resolve(root, 'scripts/app-cli.mjs'))};\nprocess.exitCode = await run({dir: import.meta.dir, name: 'warnings', exact2: ${JSON.stringify(root)}, args: process.argv.slice(2)});\n`);
    const app = spawnSync('bun', [launcher, 'contract', 'build', 'app.contract'], { cwd: dir, encoding: 'utf8', timeout: 15_000 });
    assert.equal(app.status, 0, app.stderr);
    const command = preview(app.stderr)?.[2];
    if (process.platform !== 'win32') assert.equal(command, 'bun exact.mjs contract build app.contract --json');
    const shell = process.platform === 'win32' ? ['powershell.exe', '-NoProfile', '-Command'] : ['/bin/sh', '-c'];
    const { EXACT_ROOT: _root, CARGO_MANIFEST_DIR: _manifest, ...shellEnv } = process.env;
    const assertReplay = (hint, env = shellEnv) => {
      assert.ok(hint);
      const command = process.platform === 'win32'
        ? `$originalExactRoot = $env:EXACT_ROOT; ${hint}; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; if ($env:EXACT_ROOT -cne $originalExactRoot) { throw 'replay changed EXACT_ROOT' }`
        : hint;
      const replay = spawnSync(shell[0], [...shell.slice(1), command], { cwd: dir, env, encoding: 'utf8', timeout: 15_000 });
      assert.equal(replay.status, 0, replay.stderr);
      assert.deepEqual(JSON.parse(replay.stdout), cases[22].json);
    };
    assertReplay(command);
    assertReplay(preview(cases[22].human.stderr)[2]);
    if (process.platform !== 'win32') {
      const path = shellEnv.PATH.split(delimiter);
      const PATH = path.filter(entry => !Bun.which('bun', { PATH: entry }) && !Bun.which('contract', { PATH: entry })).join(delimiter);
      const env = { ...shellEnv, PATH };
      const absoluteBun = spawnSync(process.execPath, [launcher, 'contract', 'build', 'app.contract'], { cwd: dir, env, encoding: 'utf8', timeout: 15_000 });
      assert.equal(absoluteBun.status, 0, absoluteBun.stderr);
      assertReplay(preview(absoluteBun.stderr)?.[2], env);

      const localPath = spawnSync('/bin/sh', ['-c', 'PATH="$1:$PATH" EXACT_ROOT="$2" contract build app.contract', 'contract-replay', dirname(contract.cmd), root], { cwd: dir, env, encoding: 'utf8', timeout: 15_000 });
      assert.equal(localPath.status, 0, localPath.stderr);
      assertReplay(preview(localPath.stderr)?.[2], env);
    }

    const detached = resolve(dir, `compiler outside the checkout${process.platform === 'win32' ? '.exe' : ''}`);
    copyFileSync(contract.cmd, detached);
    assertReplay(preview(bin({ ...contract, cmd: detached }, ['build', 'app.contract']).stderr)?.[2]);
    for (const flags of [['--stdin'], ['--stdin-as', 'app.contract']]) {
      const unsaved = bin(contract, ['build', 'app.contract', ...flags], dir, fixture(22));
      assert.equal(unsaved.status, 0, unsaved.stderr);
      assert.match(unsaved.stderr, /… and 2 more \(repeat the original pipeline with `--json` and the same input\)/);
    }

    const manifest = resolve(dir, 'app.json');
    const appManifest = { name: 'Warnings', app: { id: 'test.warnings', name: 'Warnings' }, host: { ios: {}, web: {} } };
    writeFileSync(manifest, JSON.stringify({ ...appManifest, variants: { qa: { idSuffix: '.qa', name: 'Warnings QA' } }, before_build: ['bun', 'hook.mjs'] }));
    writeFileSync(resolve(dir, 'hook.mjs'), 'if (process.env.EXACT_VARIANT !== "qa") throw new Error("select qa");\n');
    const variant = spawnSync(process.execPath, [launcher, 'contract', 'build', 'app.contract', '--variant', 'qa'], { cwd: dir, encoding: 'utf8', timeout: 15_000 });
    assert.equal(variant.status, 0, variant.stderr);
    assertReplay(preview(variant.stderr)?.[2]);
    writeFileSync(manifest, JSON.stringify(appManifest));

    mkdirSync(resolve(dir, 'node_modules/@exact'), { recursive: true });
    symlinkSync(resolve(root, 'packages/geolocation'), resolve(dir, 'node_modules/@exact/geolocation'), 'junction');
    for (const buttons of [20, 21]) {
      const grantSource = fixture(buttons + 1).replace('    show()\n', '').replace('  view\n', '  resource status = geolocationStatus() as shape GeolocationStatus\n  view\n');
      writeFileSync(source, 'use geolocationStatus, GeolocationStatus from "@exact/geolocation"\n' + grantSource);
      const grant = bin(contract, ['build', 'app.contract']);
      assert.equal(grant.status, 0, grant.stderr);
      assert.deepEqual(ids(compilerWarnings(grant.stderr, dir)), [...Array(20).fill('lower-button-unlabelled'), 'grant-missing']);
      assert.equal(preview(grant.stderr)?.[1], buttons === 21 ? '1' : undefined);
    }

    writeFileSync(source, fixture(22) + '      div\n');
    const refused = bin(contract, ['build', 'app.contract']);
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /\[lower-unknown-tag\]/);
    assert.equal(compilerWarnings(refused.stderr, dir).length, 20);
    assert.equal(preview(refused.stderr)?.[1], '2');

    writeFileSync(source, 'shape Reply\n  value: number\ncomponent App\n  resource reply = read(performanceNow()) as shape Reply else empty()\n  view\n    text `${reply.value}`\n');
    const unwritten = bin(contract, ['build', 'app.contract', '-o', 'missing/out.plan']);
    assert.equal(unwritten.status, 1);
    assert.match(unwritten.stderr, /warning \[analyze-resource-clock\]/);
    assert.match(unwritten.stderr, /missing\/out\.plan:0:0 \[contract-output-write\]/);
    const unwrittenJson = bin(contract, ['build', 'app.contract', '--json', '-o', 'missing/out.plan']);
    assert.equal(unwrittenJson.status, 1);
    assert.deepEqual(JSON.parse(unwrittenJson.stdout).map(w => w.id), ['contract-output-write', 'analyze-resource-clock']);

    writeFileSync(source, fixture(22) + '      image "symbol:sf/flag.one"\n      image "symbol:sf/flag.two"\n');
    const grouped = bin(contract, ['build', 'app.contract']);
    const whole = bin({ ...web, env: { ...web.env, EXACT_WARNINGS_WHOLE: '1' } }, ['js', source, '--app', dir, '-o', resolve(dir, 'web')], root);
    assert.equal(grouped.status, 0, grouped.stderr);
    assert.equal(whole.status, 0, whole.stderr);
    assert.match(grouped.stderr, /warning \[lower-symbol-platform\] 2 SF Symbol uses/);
    assert.equal(preview(grouped.stderr)?.[1], '2');
    const records = compilerWarnings(whole.stderr, dir);
    warningLines(dir, 'web', records);
    const file = readFileSync(resolve(dir, '.exact/warnings-web.txt'), 'utf8').trimEnd().split('\n');
    assert.equal(file.length, 24);
    assert.deepEqual(ids(file).slice(-3), ['analyze-read-after-assign', 'lower-symbol-platform', 'lower-symbol-platform']);
    assert.equal(bakeWarnings('Warnings', records, false).length, 23);
    const nativeRecords = compilerWarnings(bakeWarnings('Warnings', records, true).join('\n'), dir);
    assert.deepEqual(nativeRecords, records);
    assert.match(warningLines(dir, 'macos', nativeRecords).at(-1), /^compiler: 24 warnings; /);
    assert.equal(readFileSync(resolve(dir, '.exact/warnings-macos.txt'), 'utf8').trimEnd(), file.join('\n'));
  });
}, 180_000);

test('refreshTypes keeps canvas types regardless of how app.ts exports drawing', async () => {
  const { refreshTypes } = await import('./exact.mjs');
  inDir(dir => {
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Ready"\n');
    const types = resolve(dir, 'app.contract.d.ts');
    let expected;
    for (const declaration of ["export * from './optional';", 'export var draw;', 'export const { draw } = made;', '// export const draw', 'export {};']) {
      writeFileSync(resolve(dir, 'app.ts'), declaration);
      refreshTypes(dir, undefined, { quiet: true });
      const text = readFileSync(types, 'utf8');
      // Whole, wherever it sits: the language model's tool types follow it (9bbf8784c).
      assert.ok(text.includes(readFileSync(resolve(import.meta.dir, '../canvas/types.d.ts'), 'utf8')), declaration);
      expected ??= text;
      assert.equal(text, expected);
      const written = statSync(types).mtimeMs;
      assert.equal(refreshTypes(dir, undefined, { quiet: true }), false);
      assert.equal(statSync(types).mtimeMs, written);
    }
  });
});

// LLP 1116.001 D4.5: `exact contract build` of an app's app.contract rewrites the types its app.ts imports
// when a source's signature changed, and only then, saying so in one line on stderr (under `--json`, nothing on
// stderr: the array is the whole reply); `contract types` agrees.
test('contract build regenerates app.contract.d.ts when a signature changed, and only then', () => inDir(dir => {
  const contract = (shape) => `shape Greeting\n  text: string\n${shape}\ncomponent App\n  resource greeting = greeting("x") as shape Greeting\n  view\n    text greeting.text\n`;
  writeFileSync(resolve(dir, 'app.contract'), contract(''));
  writeFileSync(resolve(dir, 'app.ts'), "export const appId = 'com.example.types';\n");
  const exact = (...args) => spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), ...args], { cwd: dir, encoding: 'utf8', timeout: 600_000 });
  const build = () => exact('contract', 'build', 'app.contract');
  const json = () => exact('contract', 'build', 'app.contract', '--json');
  const types = resolve(dir, 'app.contract.d.ts');
  let r = json();
  assert.equal(r.status, 0, r.stderr);
  assert.equal(r.stdout, '[]\n', 'the build\'s reply is one JSON value');
  assert.equal(r.stderr, '', 'and the whole of it');
  assert.ok(existsSync(resolve(dir, 'app.contract.d.ts')), 'written all the same');
  rmSync(resolve(dir, 'app.contract.d.ts'));
  r = build();
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stderr, /^app\.contract\.d\.ts: written \(the types app\.ts imports\)$/m);
  assert.equal(readFileSync(types, 'utf8'), exact('contract', 'types', 'app.contract').stdout, 'what contract types prints');
  const written = statSync(types).mtimeMs;
  r = build();
  assert.doesNotMatch(r.stderr, /app\.contract\.d\.ts/, 'nothing changed, nothing said');
  assert.equal(statSync(types).mtimeMs, written, 'nor written');
  writeFileSync(resolve(dir, 'app.contract'), contract('  count: number\n'));
  r = build();
  assert.match(r.stderr, /^app\.contract\.d\.ts: regenerated, since a source's signature changed/m);
  assert.match(readFileSync(types, 'utf8'), /"count": T\d+;/);
  // A build that fails leaves the types as they were; another file than app.contract never writes them.
  writeFileSync(resolve(dir, 'app.contract'), 'not a contract');
  assert.notEqual(build().status, 0);
  assert.match(readFileSync(types, 'utf8'), /"count"/);
  writeFileSync(resolve(dir, 'other.contract'), contract(''));
  assert.doesNotMatch(exact('contract', 'build', 'other.contract').stderr, /app\.contract\.d\.ts/);
  // In an app's directory (an app.json beside it) the build type-checks app.ts as every host's build does,
  // its report on stderr, or under `--json` in the array; outside one (above) it does not.
  writeFileSync(resolve(dir, 'app.contract'), contract(''));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Types', app: { id: 'com.example.types', name: 'Types' } }));
  writeFileSync(resolve(dir, 'app.ts'), "export const appId: number = 'com.example.types';\n");
  r = build();
  assert.equal(r.status, 1, r.stderr);
  assert.match(r.stderr, /app\.ts\(1,14\): error TS2322/);
  r = json();
  assert.equal(r.status, 1, r.stderr);
  assert.equal(r.stderr, '');
  // One diagnostic per TypeScript error (the fixture's app.ts also lacks the exports the entry reads).
  const error = JSON.parse(r.stdout).find((d) => d.file === 'app.ts');
  assert.deepEqual({ ...error, message: undefined }, { id: 'typescript-TS2322', severity: 'error', message: undefined, file: 'app.ts', line: 1, col: 14, end_col: 14, related: [] });
  assert.match(error.message, /not assignable to type 'number'/);
  // Unsaved text (`--stdin`, issue #21) is the compiler's reply alone: no types are written from it, and app.ts is
  // not checked against types no file holds.
  const saved = readFileSync(types, 'utf8');
  // `--stdin-as`, the unsaved text of a file the source uses, is the same, wherever the flag is put.
  for (const unsaved of [['app.contract', '--stdin'], ['app.contract', '--stdin-as', 'app.contract'], ['--stdin-as', 'app.contract', 'app.contract']]) {
    r = spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', '--json', ...unsaved], { cwd: dir, input: contract('  extra: number\n'), encoding: 'utf8', timeout: 600_000 });
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual([r.stdout, r.stderr], ['[]\n', ''], unsaved.join(' '));
    assert.equal(readFileSync(types, 'utf8'), saved);
  }
}), 600_000); // The first call may compile the compiler.

const refusedContract = `component App
  view
    column
      Notes()

component Notes
  state kind = "markdown"
  view
    textarea markup=kind aria-label="Notes"
`;

function buildContract(dir, args, input) {
  return spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', ...args], { cwd: dir, input, encoding: 'utf8', timeout: 600_000 });
}

function assertWebRefusal(result, file) {
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.equal(result.stderr, '');
  const diagnostics = JSON.parse(result.stdout);
  assert.deepEqual(diagnostics.map(({ id, severity, file, line, col }) => ({ id, severity, file, line, col })),
    [{ id: 'web-target', severity: 'error', file, line: 9, col: 5 }]);
  assert.match(diagnostics[0].message, /^a dynamic `markup` on a text field is not in the JS target/);
}

test('a row the JS target refuses fails contract build for an app with app.ts, one without, and a named entry', () => {
  const typed = { 'app.json': '{"name":"Notes","app":{"id":"test.notes","name":"Notes"}}', 'app.ts': "export const grants = '';\n" };
  // The named entry is beside an app whose own build passes: the refusal is the entry's, and the app is not checked for it.
  const beside = { ...typed, 'app.contract': 'component App\n  view\n    text "Ready"\n' };
  for (const [file, others] of [['app.contract', typed], ['app.contract', {}], ['notes.contract', beside]]) inDir(dir => {
    for (const [name, body] of Object.entries({ ...others, [file]: refusedContract })) writeFileSync(resolve(dir, name), body);
    const text = buildContract(dir, [file]);
    assert.equal(text.status, 1, text.stdout + text.stderr);
    assert.ok(text.stderr.includes(`${file}:9:5 [web-target]`), text.stderr);
    assertWebRefusal(buildContract(dir, [file, '--json']), file);
  });
}, 600_000);

test('contract build finds its source after a flag that takes a value', () => inDir(dir => {
  const file = resolve(dir, 'app.contract'), args = ['--surface', 'gui', '--json', 'app.contract'];
  writeFileSync(resolve(dir, 'app.json'), '{"name":"Notes","app":{"id":"test.notes","name":"Notes"}}');
  writeFileSync(file, 'component App\n  view\n    text "Ready"\n');
  // (Its stderr is not read: this build may be the one that compiles the JS target's compiler, and says so.)
  const ready = buildContract(dir, args);
  assert.deepEqual([ready.status, ready.stdout], [0, '[]\n'], ready.stderr);
  writeFileSync(file, refusedContract);
  assertWebRefusal(buildContract(dir, args), 'app.contract');
}), 600_000);

// POSIX follows a link before a later `..`, so `link/../notes.contract` is the file beside the link's target.
test.skipIf(process.platform === 'win32')('the JS target check reads the file the compiler read, through a link and then `..`', () => inDir(dir => {
  mkdirSync(resolve(dir, 'real/inner'), { recursive: true });
  symlinkSync(resolve(dir, 'real/inner'), resolve(dir, 'link'));
  writeFileSync(resolve(dir, 'real/notes.contract'), refusedContract);
  // Named by where the system found it: `notes.contract`, `..` taken lexically, would name another file or none.
  assertWebRefusal(buildContract(dir, ['link/../notes.contract', '--json']), 'real/notes.contract');
}), 600_000);

test('contract build does not compile unsaved text, a terminal plan, a widget or a game for the JS target', () => {
  const passes = (dir, args, input) => {
    const result = buildContract(dir, [...args, '--json'], input);
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.deepEqual([result.stdout, result.stderr], ['[]\n', '']);
  };
  inDir(dir => {
    writeFileSync(resolve(dir, 'app.contract'), refusedContract);
    writeFileSync(resolve(dir, 'terminal.contract'), refusedContract);
    passes(dir, ['--stdin', 'app.contract'], refusedContract);
    passes(dir, ['--stdin-as', 'app.contract', 'app.contract'], refusedContract);
    passes(dir, ['--surface', 'terminal', '-o', 'terminal.plan', 'app.contract']);
    passes(dir, ['terminal.contract']);
  });
  inDir(dir => {
    mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), `impl Game for Fixture { const ID: &'static str = "fixture-game"; }`);
    writeFileSync(resolve(dir, 'app.contract'), refusedContract);
    passes(dir, ['app.contract']);
  });
  inDir(dir => {
    writeFileSync(resolve(dir, 'app.contract'), refusedContract + '\nshape Props\n  title: string\ncomponent Card\n  props\n    title: string\n  view\n    text title\n');
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'Notes', app: { id: 'test.notes', name: 'Notes' },
      widgets: [{ kind: 'card', families: ['systemSmall'], component: 'Card', props: 'Props', refresh: 'refreshCard', preview: { title: 'Notes' } }],
    }));
    passes(dir, ['--entry', 'card', '-o', 'card.plan', 'app.contract']);
    assert.ok(existsSync(resolve(dir, 'card.plan')));
    // With app.ts, the type check is the one a plan the web does not build gets.
    writeFileSync(resolve(dir, 'app.ts'), "import type { Answer } from './app.contract.d.ts';\nexport const grants = '';\nexport const answer: Answer = () => { throw new Error('unused'); };\n");
    passes(dir, ['--entry', 'card', '-o', 'card.plan', 'app.contract']);
  });
}, 600_000);

const backendApp = dir => {
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Backend', app: { id: 'test.backend', name: 'Backend' } }));
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Ready"\n');
  writeFileSync(resolve(dir, 'app.ts'), "export const grants = ''; export const answer = () => 'Ready';\n");
};

test('backend refusals identify the selection before the TypeScript check', () => inDir(dir => {
  backendApp(dir);
  const root = resolve(import.meta.dir, '..'), origin = 'https://backend.example';
  writeFileSync(resolve(dir, 'exact.mjs'), `import {run} from ${JSON.stringify(resolve(root, 'scripts/app-cli.mjs'))};
process.exit(await run({dir: import.meta.dir, name: 'backend', exact2: ${JSON.stringify(root)}, args: process.argv.slice(2)}));`);
  const base = { ...process.env, EXACT_APP_DIR: dir, EXACT_FEEDBACK: '0' };
  delete base.EXACT_BACKEND_ORIGIN; delete base.EXACT_BACKEND_PROVENANCE;
  mkdirSync(resolve(dir, '.exact'));
  for (const selector of ['EXACT_BACKEND_ORIGIN', '.exact/backend-origin', '--backend', 'verify --backend']) {
    rmSync(resolve(dir, '.exact/backend-origin'), { force: true });
    const env = { ...base };
    if (selector === 'EXACT_BACKEND_ORIGIN') env.EXACT_BACKEND_ORIGIN = origin;
    if (selector === '.exact/backend-origin') writeFileSync(resolve(dir, '.exact/backend-origin'), origin);
    const args = selector === '--backend'
      ? [resolve(dir, 'exact.mjs'), 'agent', 'web', '--backend', origin, 'tree']
      : selector === 'verify --backend' ? ['scripts/verify.mjs', 'web', '--app', dir, '--backend', origin]
      : ['host/web-js/build.mjs', 'backend', '--check', '--out', resolve(dir, 'dist')];
    const r = spawnSync(process.execPath, args, { cwd: root, env, encoding: 'utf8', timeout: 300_000 });
    const report = r.stdout + r.stderr;
    assert.equal(r.status, 1, report);
    assert.ok(report.includes(`error [backend-selection]: ${selector === 'verify --backend' ? '--backend' : selector}:`), report);
    assert.match(report, /const origin/);
    assert.match(report, /import\.meta\.env\.NAME/);
    assert.doesNotMatch(report, /failed the type check/);
  }
}), 600_000); // A cold checkout may compile exact-web-js on the first call.

test('contract JSON preserves the backend-selection diagnostic id', () => inDir(dir => {
  backendApp(dir);
  const env = { ...process.env, EXACT_BACKEND_ORIGIN: 'https://backend.example', EXACT_APP_DIR: dir };
  delete env.EXACT_BACKEND_PROVENANCE;
  const r = spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', 'app.contract', '--json'], { cwd: dir, env, encoding: 'utf8', timeout: 60000 });
  assert.equal(r.status, 1, r.stderr);
  assert.equal(r.stderr, '');
  const errors = JSON.parse(r.stdout).filter(d => d.severity === 'error');
  assert.equal(errors.length, 1, r.stdout);
  assert.equal(errors[0].id, 'backend-selection');
  assert.equal(errors[0].file, 'app.ts');
  assert.match(errors[0].message, /^EXACT_BACKEND_ORIGIN:/);
}), 60000);

test("without cargo, a built web compiler or a tool set, app.ts's check says it needs Rust, and its diagnostic keeps that id (#460, LLP 1174 D5)", () => {
  inDir(dir => {
    backendApp(dir);
    // No cargo on PATH, and neither this checkout's compiler nor a tool set or one kept for the machine (HOME, the target) to run instead.
    const env = { ...process.env, EXACT_APP_DIR: dir, PATH: dirname(process.execPath), HOME: dir, CARGO_TARGET_DIR: resolve(dir, 'target') };
    delete env.EXACT_WEB_COMPILER; delete env.EXACT_BACKEND_ORIGIN;
    const r = spawnSync(process.execPath, ['host/web-js/build.mjs', 'backend', '--check', '--out', resolve(dir, 'dist')], { cwd: resolve(import.meta.dir, '..'), env, encoding: 'utf8', timeout: 60000 });
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stderr, /^error \[rust-missing\]: exact-web-js builds with Rust, which this machine does not have .* no tool set on this machine has it .*Install Rust with rustup \(https:\/\/rustup\.rs\)/m);
    assert.deepEqual(typeDiagnostics(r.stderr, resolve(dir, 'app.contract')).map(d => d.id), ['rust-missing']);
  });
}, 60000);

async function runMissingRustDev(args, cwd, env, native, beforeNative) {
  const ports = { base: 22000, span: 200, label: '#3265 dev loop' };
  const outer = await claimPort(22000, ports);
  let inner, child, closed;
  let stdout = '', stderr = '', timer;
  try {
    inner = await claimPort(outer.port + 1, { ...ports, except: [outer.port] });
    child = spawnOwned(process.execPath, ['exact.mjs', ...args, '--port', String(outer.port)], {
      cwd, env: { ...env, PORT_LO: String(inner.port), PORT_HI: String(inner.port) }, stdio: ['ignore', 'pipe', 'pipe'],
    });
    closed = once(child, 'close');
    const ready = new Promise((ok, fail) => {
      timer = setTimeout(() => fail(new Error(`the dev loop did not become ready:\n${stdout}${stderr}`)), 15_000);
      child.stdout.setEncoding('utf8').on('data', chunk => {
        stdout += chunk;
        if (/^plan ready$/m.test(stdout)) ok();
      });
      child.stderr.setEncoding('utf8').on('data', chunk => { stderr += chunk; });
    });
    await Promise.race([ready, closed.then(([code]) => { throw new Error(`the dev loop exited ${code}:\n${stdout}${stderr}`); })]);
    const url = stdout.match(/^http:\/\/127\.0\.0\.1:\d+\/$/m)?.[0];
    assert.ok(url, stdout);
    const page = await fetch(url, { signal: AbortSignal.timeout(5_000) });
    assert.equal(page.status, 200);
    assert.match(await page.text(), /\/__dev\/page/);
    if (native) {
      beforeNative?.();
      const response = await fetch(`${url}__dev/open`, { signal: AbortSignal.timeout(5_000) });
      assert.equal(response.status, 500);
      assert.match((await response.json()).message, native instanceof RegExp ? native : /error \[rust-missing\]:/);
    }
    child.kill('SIGTERM');
    const [status] = await closed;
    return { status, stdout, stderr };
  } finally {
    clearTimeout(timer);
    try { await child?.stop(5_000); await closed; } finally { inner?.give(); outer.give(); }
  }
}

test('commands report a missing Rust toolchain once and exit non-zero (#3265)', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-types-'));
  try {
    const app = resolve(dir, 'missing-rust'), home = resolve(dir, 'home');
    createApp(app, { id: 'dev.exact.missing-rust' });
    writeFileSync(resolve(app, 'app.forma'), '');
    writeFileSync(resolve(app, 'second.test.contract'), readFileSync(resolve(app, 'app.test.contract')));
    writeFileSync(resolve(app, 'gradle.lockfile'), '');
    // The Contract CLI also looks in the checkout's fixed debug directory. Hide its compiler
    // from these processes without moving a build other tests may use.
    writeFileSync(resolve(app, 'bunfig.toml'), 'preload = ["./without-cached-tools.mjs"]\n');
    const script = path => JSON.stringify(resolve(ROOT, path));
    writeFileSync(resolve(app, 'without-cached-tools.mjs'), `
      import { mock } from 'bun:test';
      import { mkdirSync, writeFileSync } from 'node:fs';
      import { resolve } from 'node:path';
      const depInfo = { ...await import(${script('scripts/cargo-dep-info.mjs')}) };
      mock.module(${script('scripts/cargo-dep-info.mjs')}, () => ({ ...depInfo, freshCompiler: path =>
        path === process.env.EXACT_WEB_COMPILER && depInfo.freshCompiler(path) }));
      if (process.env.EXACT_RUSTLESS_VERIFY_FIXTURE) {
        const build = { ...await import(${script('scripts/web-build.mjs')}) };
        const { appManifestDigest, buildFileCards } = await import(${script('host/web/serve.mjs')});
        const { webInputDigests } = await import(${script('scripts/agent-launch.mjs')});
        mock.module(${script('scripts/web-build.mjs')}, () => ({ ...build, privateWebBuild(app, ...args) {
          const run = build.privateWebBuild(app, ...args);
          const dist = run.dist, plan = Buffer.alloc(36 + app.id.length);
          plan.write('EXPL'); plan.writeUInt32LE(app.id.length, 32); plan.write(app.id, 36);
          mkdirSync(dist, { recursive: true });
          for (const [file, bytes] of Object.entries({ 'app.plan': plan, 'routes.json': '{}', 'index.html': '', 'app.js': '' }))
            writeFileSync(resolve(dist, file), bytes);
          writeFileSync(resolve(dist, '.exact-build.json'), JSON.stringify({ exactBuild: 1, target: 'js',
            app: { id: app.id, name: app.displayName }, manifestSha256: appManifestDigest(app),
            files: buildFileCards(dist), inputRoots: [], inputs: webInputDigests(app, true, []) }));
          return run;
        } }));
      }
    `);
    const escape = path => path.replaceAll(' ', '\\ ');
    const compiler = resolve(dir, 'cached-compiler');
    writeFileSync(compiler, `#!${process.execPath}\nconsole.error('error: fixture Contract syntax error');\nprocess.exit(1);\n`, { mode: 0o755 });
    writeFileSync(`${compiler}.d`, `${escape(compiler)}: ${escape(compiler)}\n`);
    const env = {
      ...process.env, PATH: resolve(home, 'bin'), HOME: home, USERPROFILE: home,
      XDG_CACHE_HOME: resolve(home, '.cache'),
      CARGO_HOME: resolve(home, '.cargo'), RUSTUP_HOME: resolve(home, '.rustup'), CARGO_TARGET_DIR: resolve(dir, 'target'),
      EXACT: ROOT, EXACT_TOOLS_ORIGIN: 'none', EXACT_FEEDBACK: '0',
    };
    delete env.EXACT_WEB_COMPILER;
    delete env.EXACT_FILESYSTEM_HELPER;
    delete env.EXACT_DEV_RESIDENT_SCRIPT;
    delete env.EXACT_PORT;
    delete env.EXACT_VARIANT;
    delete env.EXACT_VARIANT_APP;
    delete env.EXACT_WEB_BROWSER;
    const pin = Bun.TOML.parse(readFileSync(resolve(ROOT, 'rust-toolchain.toml'), 'utf8')).toolchain.channel;
    const cache = resolve(home, '.cache/exact/tools', hostTriple()).replace(home, '~');
    const missing = tool => `${tool} builds with Rust, which this machine does not have (cargo, with the pinned toolchain ${pin}), and no tool set on this machine has it (${cache}). Install Rust with rustup (https://rustup.rs), then run bun ${resolve(ROOT, 'scripts/exact.mjs')} setup`;
    const remote = ['web', '--url', 'http://127.0.0.1:1'];
    const cases = [
      { args: ['update'], omit: /The `use` lines above/ },
      { args: ['pattern', 'one-screen', '--force'], omit: /^Then:/m },
      { args: ['contract', 'vocab', 'padding'] },
      { args: ['contract', 'build', 'app.contract', '--json'], json: true },
      { args: ['forma', 'check', 'app.forma'] },
      { args: ['agent', ...remote, '--test', 'app.test.contract', '--json'] },
      { args: ['agent', ...remote, '--storage', 'review', '--json', 'tree'], tool: 'exact-filesystem' },
      { args: ['test', ...remote, 'app.test.contract'] },
      { args: ['test', ...remote, 'app.test.contract', 'second.test.contract'], count: 2 },
      { args: ['lock'] },
      { args: ['web-build', '--check'], tool: 'exact-web-js', checkout: true },
      { args: ['agent', 'web', 'tree'], tool: 'exact-web-js' },
      { args: ['test', 'web'], tool: 'exact-web-js' },
      { args: ['verify', 'web'], tool: 'exact-web-js', report: true },
      { args: ['verify', 'web', '--json', 'app.test.contract', 'second.test.contract'], verify: true },
      ...(process.platform === 'win32' ? [] : [
        { args: ['web'], tool: 'exact-web-js', resident: true },
        { args: ['dev'], tool: 'exact-web-js', resident: true, native: true },
        { args: ['dev'], tool: 'exact-web-js', resident: true, native: true, cached: true },
      ]),
    ];
    const failures = [];
    for (const { args, omit, json, tool = 'contract', checkout, report, verify, resident, native, cached, count = 1 } of cases) {
      let result;
      const diagnostic = `error [rust-missing]: ${missing(tool)}\n`;
      try {
        // A fresh Contract-only build lets verify reach the authored tests without Cargo.
        if (verify) rmSync(resolve(app, 'app.ts'), { force: true });
        const caseEnv = { ...env, ...(verify ? { EXACT_RUSTLESS_VERIFY_FIXTURE: '1' } : {}), ...(cached ? { EXACT_WEB_COMPILER: compiler } : {}) };
        result = resident ? await runMissingRustDev(args, app, caseEnv, native)
          : spawnSync(process.execPath, ['exact.mjs', ...args], { cwd: app, env: caseEnv, encoding: 'utf8', timeout: 15_000 });
        assert.ifError(result.error);
        assert.ok(result.status > 0, 'expected a non-zero exit status');
        if (json) {
          assert.equal(result.stderr, '');
          assert.equal(result.stdout, JSON.stringify([{ id: 'rust-missing', severity: 'error', message: missing(tool), file: 'app.contract', line: 0, col: 0, end_col: 0, related: [] }]) + '\n');
        } else if (cached) {
          assert.match(result.stdout, /fixture Contract syntax error/);
          assert.equal(result.stderr.match(/^error \[rust-missing\]: .*\n/gm)?.join(''), diagnostic);
        } else if (report || resident) {
          assert.ok((result.stdout + result.stderr).includes(diagnostic));
        } else if (verify) {
          const reply = JSON.parse(result.stdout);
          assert.ok(reply.exit > 0);
          assert.match(reply.tests?.error, /cannot compile the authored tests/);
          assert.ok(reply.checks.length > 1);
          for (const check of reply.checks) assert.equal(check.error, `error [rust-missing]: ${missing('exact-filesystem')}`);
        } else {
          const stderr = checkout ? result.stderr.replace(/^exact: Exact checkout: .*\n/, '') : result.stderr;
          assert.equal(stderr, diagnostic.repeat(count));
          assert.doesNotMatch(result.stdout, /error \[rust-missing\]:/);
        }
        if (omit) assert.doesNotMatch(result.stdout, omit);
      } catch (error) {
        failures.push(`${args.join(' ')} (exit ${result?.status}):\n${result?.stdout ?? ''}${result?.stderr ?? ''}${error.message}`);
      }
    }
    assert.deepEqual(failures, []);
    if (process.platform !== 'win32') {
      // A cached compiler under a path with a space stays fresh; a `rust-missing` error thrown after the
      // child build finishes still sets non-zero exit status on shutdown; and an unrelated resident startup
      // refusal (e.g. host.web.base != "/") exits 0 on shutdown even when Rust is absent.
      const spaced = resolve(dir, 'with space');
      mkdirSync(spaced, { recursive: true });
      const okCompiler = resolve(spaced, 'ok-compiler');
      writeFileSync(okCompiler, `#!${process.execPath}\nimport { mkdirSync, writeFileSync } from 'node:fs';\nimport { resolve } from 'node:path';\nconst out = process.argv[process.argv.indexOf('--out') + 1];\nmkdirSync(out, { recursive: true });\nwriteFileSync(resolve(out, '.exact-dev-logic.json'), '"ok"\\n');\nprocess.exit(0);\n`, { mode: 0o755 });
      writeFileSync(`${okCompiler}.d`, `${escape(okCompiler)}: ${escape(okCompiler)}\n`);
      // Patch preload to let the first web-js build succeed without Cargo so webSourceRoots throws RustMissing.
      const rustMissingApp = resolve(dir, 'cached-rust-missing');
      createApp(rustMissingApp, { id: 'dev.exact.cached-rust-missing' });
      writeFileSync(resolve(rustMissingApp, 'bunfig.toml'), 'preload = ["./preload.mjs"]\n');
      writeFileSync(resolve(rustMissingApp, 'preload.mjs'), `
        import { mock } from 'bun:test';
        import { mkdirSync, writeFileSync } from 'node:fs';
        import { resolve } from 'node:path';
        const depInfo = { ...await import(${script('scripts/cargo-dep-info.mjs')}) };
        mock.module(${script('scripts/cargo-dep-info.mjs')}, () => ({ ...depInfo, freshCompiler: path =>
          path === process.env.EXACT_WEB_COMPILER && depInfo.freshCompiler(path) }));
        const inc = { ...await import(${script('host/web-js/dev-incremental.mjs')}) };
        mock.module(${script('host/web-js/dev-incremental.mjs')}, () => ({ ...inc, runDevBuild({ args, onDone }) {
          const out = args[args.indexOf('--out') + 1];
          mkdirSync(out, { recursive: true });
          writeFileSync(resolve(out, '.exact-dev-logic.json'), '"ok"\\n');
          queueMicrotask(() => onDone(0, '', false));
          return { exitCode: 0, signalCode: null, kill() {} };
        } }));
      `);
      const webRes = await runMissingRustDev(['web'], rustMissingApp, { ...env, EXACT_WEB_COMPILER: okCompiler }, false);
      assert.equal(webRes.status, 1, webRes.stdout + webRes.stderr);
      assert.match(webRes.stdout, /^error \[rust-missing\]:/m);

      // With Rust absent and a resident that fails for a non-rust-missing reason (`host.web.base` changed to
      // "/nested/" after startup), the JS dev loop must NOT exit 2 at shutdown.
      const nestedApp = resolve(dir, 'nested-base');
      createApp(nestedApp, { id: 'dev.exact.nested-base' });
      const nestedManifest = JSON.parse(readFileSync(resolve(nestedApp, 'app.json'), 'utf8'));
      writeFileSync(resolve(nestedApp, 'bunfig.toml'), 'preload = ["./preload.mjs"]\n');
      writeFileSync(resolve(nestedApp, 'preload.mjs'), `
        import { mock } from 'bun:test';
        const depInfo = { ...await import(${script('scripts/cargo-dep-info.mjs')}) };
        mock.module(${script('scripts/cargo-dep-info.mjs')}, () => ({ ...depInfo, freshCompiler: path =>
          path === process.env.EXACT_WEB_COMPILER && depInfo.freshCompiler(path) }));
        const inc = { ...await import(${script('host/web-js/dev-incremental.mjs')}) };
        mock.module(${script('host/web-js/dev-incremental.mjs')}, () => ({ ...inc, runDevBuild({ onDone }) {
          queueMicrotask(() => onDone(1, 'error: fixture Contract syntax error\\n', false));
          return { exitCode: 1, signalCode: null, kill() {} };
        } }));
      `);
      const nestedRes = await runMissingRustDev(['dev'], nestedApp, { ...env, EXACT_WEB_COMPILER: okCompiler }, /host\.web\.base/, () => {
        nestedManifest.host = { web: { base: '/nested/' } };
        writeFileSync(resolve(nestedApp, 'app.json'), JSON.stringify(nestedManifest, null, 2));
      });
      assert.equal(nestedRes.status, 0, nestedRes.stdout + nestedRes.stderr);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

test('a native bake preserves backend flag provenance through its Cargo environment', () => {
  const root = resolve(import.meta.dir, '..'), dir = mkdtempSync(resolve(root, 'target/backend-native-'));
  try {
    backendApp(dir);
    mkdirSync(resolve(dir, 'linux/src'), { recursive: true });
    writeFileSync(resolve(dir, 'Cargo.toml'), '[workspace]\nmembers=["linux"]\nresolver="2"\n');
    writeFileSync(resolve(dir, 'linux/Cargo.toml'), '[package]\nname="backend-linux"\nversion="0.1.0"\nedition="2021"\n');
    writeFileSync(resolve(dir, 'linux/src/main.rs'), 'fn main() {}\n');
    writeFileSync(resolve(dir, 'check.mjs'), `import {configure} from ${JSON.stringify(resolve(root, 'js/bake/src/typescript.mjs'))};
import {parseSync} from 'rolldown/utils';
try { await configure(import.meta.dir, false, parseSync); }
catch (error) { console.error('error [' + error.code + ']: ' + error.message); process.exit(1); }
`);
    writeFileSync(resolve(dir, 'linux/build.rs'), `fn main() {
  let status = std::process::Command::new(std::env::var("BUN").unwrap())
    .arg(${JSON.stringify(resolve(dir, 'check.mjs'))}).status().unwrap();
  std::process::exit(status.code().unwrap_or(1));
}\n`);
    writeFileSync(resolve(dir, 'bake.mjs'), `import {buildBake, bakeTarget} from ${JSON.stringify(resolve(root, 'scripts/app.mjs'))};
import {selectBackendOrigin} from ${JSON.stringify(resolve(root, 'js/bake/src/typescript.mjs'))};
const dir = import.meta.dir, env = { EXACT_UPDATE_TRUST: 'development' };
selectBackendOrigin('https://chosen.example', env);
const app = { dir, workspace: dir, target: dir + '/target', name: 'backend', id: 'test.backend',
  manifest: { app: { id: 'test.backend', name: 'Backend' }, rust: false }, crate: kind => 'backend-' + kind };
try { buildBake(app, 'linux', bakeTarget('linux'), { profile: 'dev', output: dir + '/bakes', env }); }
catch (error) { console.error(error.message); process.exit(1); }
`);
    mkdirSync(resolve(dir, '.exact'));
    for (const saved of [false, true]) {
      if (saved) writeFileSync(resolve(dir, '.exact/backend-origin'), 'https://saved.example');
      const r = spawnSync(process.execPath, [resolve(dir, 'bake.mjs')], { cwd: root, env: process.env, encoding: 'utf8', timeout: 60000 });
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.match(r.stdout + r.stderr, /error \[backend-selection\]: --backend:.*const origin/);
      assert.doesNotMatch(r.stdout + r.stderr, /failed the type check/);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60000);

test('a checkout without node_modules refuses the type check before it starts, and says to install', async () => {
  const { checkTypes } = await import('./exact.mjs');
  assert.equal(modulesMissing(), false, 'this checkout is installed');
  inDir((dir) => {
    const root = resolve(dir, 'checkout'), app = resolve(dir, 'app'), ran = resolve(dir, 'ran');
    mkdirSync(root);
    mkdirSync(app);
    writeFileSync(resolve(app, 'app.ts'), 'export const grants = \'\';\n');
    writeFileSync(resolve(app, 'app.json'), '{}\n');
    writeFileSync(resolve(dir, 'builder.mjs'), `require('node:fs').writeFileSync(${JSON.stringify(ran)}, '');`);
    assert.equal(modulesMissing(root), true);
    const checked = checkTypes(app, { capture: true, builder: resolve(dir, 'builder.mjs'), root });
    assert.deepEqual(checked, { status: 1, report: `error: ${modulesRefusal(root)}\n` });
    assert.match(checked.report, /node_modules is missing: run `bun install --frozen-lockfile` in .*checkout/);
    assert.ok(!existsSync(ran), 'the check never started');
  });
});

test('a path printed as a command reads back whole in a shell, a space or quote in it too', async () => {
  const { shellPath } = await import('./exact.mjs');
  assert.equal(shellPath('/Users/a/exact/scripts/exact.mjs'), '/Users/a/exact/scripts/exact.mjs');
  for (const path of ['/tmp/exact checkout/scripts/exact.mjs', "/tmp/it's here/exact.mjs"]) {
    const read = spawnSync('/bin/sh', ['-c', `printf %s ${shellPath(path)}`], { encoding: 'utf8' });
    assert.equal(read.stdout, path);
  }
});

test('game contract builds resolve authored defaults before a bake and refresh them after edits', () => {
  for (const authored of [{ userInterfaceStyle: 'dark' }, null, { app: { id: 'com.example.chosen' } }]) inDir(dir => {
    mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), `impl Game for Fixture { const ID: &'static str = "fixture-game"; }`);
    const view = 'component App\n  view\n    text "Ready"\n';
    writeFileSync(resolve(dir, 'app.contract'), view);
    const original = authored && JSON.stringify(authored);
    if (original) writeFileSync(resolve(dir, 'app.json'), original);
    const build = (stdin = false) => spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', 'app.contract', '--json', ...(stdin ? ['--stdin'] : [])], { cwd: dir, input: stdin ? view : undefined, encoding: 'utf8', timeout: 600_000 });
    const passes = result => {
      assert.equal(result.status, 0, result.stdout + result.stderr);
      assert.equal(result.stdout, '[]\n');
    };
    assert.ok(!existsSync(resolve(dir, '.shells')));
    passes(build(true));
    const resolved = () => JSON.parse(readFileSync(resolve(dir, '.shells/app.json'), 'utf8'));
    assert.equal(resolved().app.id, authored?.app?.id ?? 'com.exact.fixture-game');
    assert.ok(resolved().app.name);
    if (original) assert.equal(readFileSync(resolve(dir, 'app.json'), 'utf8'), original);
    else assert.ok(!existsSync(resolve(dir, 'app.json')));
    if (authored?.userInterfaceStyle) assert.equal(resolved().userInterfaceStyle, 'dark');
    passes(build());
    const next = '{"app":{"id":"com.example.edited","name":"Edited"},"userInterfaceStyle":"light"}';
    writeFileSync(resolve(dir, 'app.json'), next);
    passes(build());
    assert.deepEqual(resolved().app, { id: 'com.example.edited', name: 'Edited' });
    assert.equal(resolved().userInterfaceStyle, 'light');
    assert.equal(readFileSync(resolve(dir, 'app.json'), 'utf8'), next);
    assert.equal(readFileSync(resolve(dir, '.shells/app-source.sha256'), 'utf8').trim(), createHash('sha256').update(next).digest('hex'));
    writeFileSync(resolve(dir, 'app.json'), '{');
    const invalid = build();
    assert.equal(invalid.status, 1);
    const diagnostics = JSON.parse(invalid.stdout);
    assert.equal(diagnostics.length, 1);
    assert.equal(diagnostics[0].id, 'app-manifest');
    assert.equal(diagnostics[0].severity, 'error');
  });
}, 600_000);

test('contract build does not supply game defaults to an ordinary Rust app', () => inDir(dir => {
  mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
  writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'pub struct App;');
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Ready"\n');
  writeFileSync(resolve(dir, 'app.json'), '{"userInterfaceStyle":"dark"}');
  const result = spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', 'app.contract', '--json'], { cwd: dir, encoding: 'utf8', timeout: 600_000 });
  assert.equal(result.status, 1);
  assert.ok(JSON.parse(result.stdout).some(d => d.id === 'app-manifest' && d.message.includes('`app.id` is required')));
  assert.ok(!existsSync(resolve(dir, '.shells')));
}), 600_000);

test('fresh game Contract builds accept flags before the source', () => {
  for (const args of [
    ['--json', 'app.contract'],
    ['-o', 'app.plan', '--json', 'app.contract'],
    ['--surface', 'gui', '--json', 'app.contract'],
    ['--stdin', '--json', 'app.contract'],
  ]) inDir(dir => {
    mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
    writeFileSync(resolve(dir, 'logic/src/lib.rs'), `impl Game for Fixture { const ID: &'static str = "fixture-game"; }`);
    const view = 'component App\n  view\n    text "Ready"\n';
    writeFileSync(resolve(dir, 'app.contract'), view);
    writeFileSync(resolve(dir, 'app.json'), '{"userInterfaceStyle":"dark"}');
    const result = spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', ...args], { cwd: dir, input: args.includes('--stdin') ? view : undefined, encoding: 'utf8', timeout: 600_000 });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.equal(result.stdout, '[]\n');
    assert.equal(JSON.parse(readFileSync(resolve(dir, '.shells/app.json'), 'utf8')).app.id, 'com.exact.fixture-game');
    assert.ok(!existsSync(resolve(dir, '.shells/Cargo.toml')));
    if (args.includes('-o')) assert.ok(existsSync(resolve(dir, 'app.plan')));
  });
}, 600_000);

test('Contract diagnostics do not generate or validate native game shells', () => inDir(dir => {
  mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
  mkdirSync(resolve(dir, '.shells'));
  writeFileSync(resolve(dir, 'logic/src/lib.rs'), `impl Game for Fixture { const ID: &'static str = "fixture-game"; }`);
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Ready"\n');
  const authored = '{"game":{"render":{"crate":"fixture-game-render","hooks":"Hooks"}}}';
  writeFileSync(resolve(dir, 'app.json'), authored);
  for (const file of ['Cargo.toml', 'Cargo.lock', 'logic/lib.rs']) {
    mkdirSync(dirname(resolve(dir, '.shells', file)), { recursive: true });
    writeFileSync(resolve(dir, '.shells', file), 'untouched');
  }
  const result = spawnSync(process.execPath, [resolve(import.meta.dir, 'exact.mjs'), 'contract', 'build', 'app.contract', '--json'], { cwd: dir, encoding: 'utf8', timeout: 600_000 });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.equal(result.stdout, '[]\n');
  for (const file of ['Cargo.toml', 'Cargo.lock', 'logic/lib.rs']) assert.equal(readFileSync(resolve(dir, '.shells', file), 'utf8'), 'untouched');
  assert.equal(readFileSync(resolve(dir, 'app.json'), 'utf8'), authored);
  assert.equal(JSON.parse(readFileSync(resolve(dir, '.shells/app.json'), 'utf8')).app.id, 'com.exact.fixture-game');
}), 600_000);

test('a source diagnostic from the web check keeps its file, id and repair', () => {
  const report = 'app.contract:3:14 [lower-attr-value] write `width=30`\n 3 |   box width="30"\n   |       ^^^^^';
  assert.deepEqual(typeDiagnostics(report, resolve('app.contract')), [{id: 'lower-attr-value', severity: 'error', message: 'write `width=30`', file: 'app.contract', line: 3, col: 14, end_col: 14, related: []}]);
});

test('a refusal of the plan that names no source line is on the Contract file, never on app.ts', () => {
  const source = resolve('app.contract');
  const unplaced = '`viewport-fit` is bound on the first root: the JS target writes the viewport meta once';
  const bake = 'resource surface needs a record';
  const report = `${source}: ${unplaced}\n0:0 [bake-surface-record] ${bake}\n0:0 warning [build-advice] Consider a named surface\n`;
  const atSource = { file: 'app.contract', line: 0, col: 0, end_col: 0, related: [] };
  for (const target of [false, true]) assert.deepEqual(typeDiagnostics(report, source, { target }), [
    { ...atSource, id: 'web-target', severity: 'error', message: unplaced },
    { ...atSource, id: 'bake-surface-record', severity: 'error', message: bake },
  ]);
  assert.deepEqual(checkWarnings(report, source), [{ ...atSource, id: 'build-advice', severity: 'warning', message: 'Consider a named surface' }]);
});

test('what the JS target check says without a place is on the file it built, under its own id', () => {
  const source = resolve('notes.contract'), fields = ({ id, file, message }) => [id, file, message];
  const report = 'error [rust-missing]: the compiler needs Rust\n  Install Rust with rustup\nwarning: use a pinned toolchain';
  assert.deepEqual(typeDiagnostics(report, source, { target: true }).map(fields), [['rust-missing', 'notes.contract', 'the compiler needs Rust\n  Install Rust with rustup']]);
  assert.deepEqual(typeDiagnostics('thread main panicked', source, { target: true }).map(fields), [['web-target', 'notes.contract', 'thread main panicked']]);
  assert.deepEqual(typeDiagnostics(report, source).map(fields), [['rust-missing', 'app.ts', 'the compiler needs Rust\n  Install Rust with rustup']]);
});

test('TypeScript diagnostics in files starting with warning are not misclassified as warnings', () => {
  const source = resolve('app.contract');
  const warningsTs = "warnings.ts(1,2): error TS2322: Type 'string' is not assignable to type 'number'.";
  const warningColonTs = "warning: a.ts(3,4): error TS2322: Type 'boolean' is not assignable to type 'number'.";
  const realWarning = 'warning: backend origin is unset';
  const report = [warningsTs, warningColonTs, realWarning].join('\n');
  assert.equal(checkWarningLine(warningsTs), false);
  assert.equal(checkWarningLine(`${warningsTs}\n`), false);
  assert.equal(checkWarningLine(warningColonTs), false);
  assert.equal(checkWarningLine(`${warningColonTs}\r\n`), false);
  assert.equal(checkWarningLine(realWarning), true);
  assert.deepEqual(typeDiagnostics(report, source), [
    { id: 'typescript-TS2322', severity: 'error', message: "Type 'string' is not assignable to type 'number'.", file: 'warnings.ts', line: 1, col: 2, end_col: 2, related: [] },
    { id: 'typescript-TS2322', severity: 'error', message: "Type 'boolean' is not assignable to type 'number'.", file: 'warning: a.ts', line: 3, col: 4, end_col: 4, related: [] },
  ]);
  assert.deepEqual(checkWarnings(report, source), [
    { id: 'typescript-warning', severity: 'warning', message: 'backend origin is unset', file: 'app.ts', line: 0, col: 0, end_col: 0, related: [] },
  ]);
});

test('contract build skips browser checks for native-only apps with listed input origins while retaining TypeScript checking', () => inDir(dir => {
  const pkg = resolve(dir, 'node_modules/@scratch/listed');
  mkdirSync(pkg, { recursive: true });
  writeFileSync(resolve(pkg, 'package.json'), JSON.stringify({ name: '@scratch/listed', version: '1.0.0', exports: { '.': './exact.json' } }));
  writeFileSync(resolve(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin: { input: ['window'] } }] }));
  writeFileSync(resolve(dir, 'app.contract'), 'use peek from "@scratch/listed"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n');

  // macOS-only app without app.ts succeeds with zero diagnostics, while still running shared bake checks. An empty
  // directory named web/Cargo.toml is no authored web crate.
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'MacOnly', app: { id: 'com.example.maconly', name: 'MacOnly' }, host: { macos: {} } }));
  mkdirSync(resolve(dir, 'web/Cargo.toml'), { recursive: true });
  let r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout, '[]\n');
  rmSync(resolve(dir, 'web'), { recursive: true, force: true });

  // Shared bake check (exactPage().direction -> bake-page-field) still runs on native-only apps without app.ts.
  const badPage = 'shape P\n  direction: string\ncomponent App\n  resource p = exactPage() as shape P\n  view\n    text p.direction\n';
  writeFileSync(resolve(dir, 'app.contract'), badPage);
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.ok(JSON.parse(r.stdout).some(d => d.id === 'bake-page-field'), r.stdout);

  // Authored web/Cargo.toml counts as a shipped web target even when app.json names only host.macos.
  mkdirSync(resolve(dir, 'web'), { recursive: true });
  writeFileSync(resolve(dir, 'web/Cargo.toml'), '[package]\nname = "maconly-web"\nversion = "0.1.0"\nedition = "2021"\n');
  writeFileSync(resolve(dir, 'app.contract'), refusedContract);
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-target'), r.stdout);
  const listedContract = 'use peek from "@scratch/listed"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n';
  writeFileSync(resolve(dir, 'app.contract'), listedContract);
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), r.stdout);
  rmSync(resolve(dir, 'web'), { recursive: true, force: true });

  // macOS-only app with valid app.ts succeeds; TypeScript error is still caught.
  const validTs = "import type { Answer } from './app.contract.d.ts';\nexport const grants = '';\nexport const answer: Answer = () => { throw new Error('unused'); };\n";
  writeFileSync(resolve(dir, 'app.ts'), validTs);
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout, '[]\n');
  writeFileSync(resolve(dir, 'app.ts'), `export const appId: number = 'com.example.maconly';\n${validTs}`);
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.ok(JSON.parse(r.stdout).some(d => d.id === 'typescript-TS2322' && d.file === 'app.ts'), r.stdout);

  // Adding host.web (or omitting host) runs the browser check and refuses with web-listed-input.
  writeFileSync(resolve(dir, 'app.ts'), validTs);
  for (const manifest of [
    { name: 'MacWeb', app: { id: 'com.example.macweb', name: 'MacWeb' }, host: { macos: {}, web: {} } },
    { name: 'DefaultWeb', app: { id: 'com.example.defaultweb', name: 'DefaultWeb' } },
  ]) {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), r.stdout);
  }
  // A native crate the manifest does not name leaves the default web in place: a Linux crate holding only the web
  // build's page renderer, and one that builds a Linux host as well.
  mkdirSync(resolve(dir, 'linux/src/bin'), { recursive: true });
  writeFileSync(resolve(dir, 'linux/Cargo.toml'), '[package]\nname = "defaultweb-linux"\nversion = "0.1.0"\nedition = "2021"\n');
  writeFileSync(resolve(dir, `linux/src/bin/${basename(dir)}-render.rs`), 'fn main() {}\n');
  for (const host of [false, true]) {
    if (host) writeFileSync(resolve(dir, 'linux/src/main.rs'), 'fn main() {}\n');
    r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), r.stdout);
  }
  rmSync(resolve(dir, 'linux'), { recursive: true, force: true });

  // Web app with no app.ts, plain app.contract, and listed manifest-declared my-watch.contract fails on the watch's
  // source file, while a standalone file check stays scoped to its input and native-only app.contract passes.
  rmSync(resolve(dir, 'app.ts'), { force: true });
  writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "ok"\n');
  writeFileSync(resolve(dir, 'my-watch.contract'), listedContract.replace('component App', 'component Watch'));
  writeFileSync(resolve(dir, 'notes.contract'), 'component Notes\n  view\n    text "ok"\n');
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    name: 'WatchWeb', app: { id: 'com.example.watchweb', name: 'WatchWeb' },
    watch: { source: 'my-watch.contract', component: 'Watch' },
  }));
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.deepEqual(JSON.parse(r.stdout).map(d => [d.id, d.file]), [['web-listed-input', 'my-watch.contract']]);
  r = buildContract(dir, ['notes.contract', '--json', '--errors-only']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout, '[]\n');
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    name: 'WatchMac', app: { id: 'com.example.watchmac', name: 'WatchMac' }, host: { macos: {} },
    watch: { source: 'my-watch.contract', component: 'Watch' },
  }));
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout, '[]\n');

  // A widget's plan is not the web's: with app.ts, `--entry` gets the native type check, which the listed watch
  // passes, while the app's own build of the same files gets the web's.
  writeFileSync(resolve(dir, 'app.contract'), 'shape Props\n  title: string\ncomponent App\n  view\n    text "ok"\ncomponent Card\n  props\n    title: string\n  view\n    text title\n');
  writeFileSync(resolve(dir, 'app.ts'), validTs);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    name: 'WatchWeb', app: { id: 'com.example.watchweb', name: 'WatchWeb' },
    watch: { source: 'my-watch.contract', component: 'Watch' },
    widgets: [{ kind: 'card', families: ['systemSmall'], component: 'Card', props: 'Props', refresh: 'refreshCard', preview: { title: 'Hi' } }],
  }));
  r = buildContract(dir, ['--entry', 'card', '-o', 'card.plan', 'app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout, '[]\n');
  r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), r.stdout);
}), 600_000);

test('contract build refuses a listed input origin in a web-targeted game, whose web build is the wasm target', () => inDir(dir => {
  const pkg = resolve(dir, 'node_modules/@scratch/listed');
  mkdirSync(pkg, { recursive: true });
  mkdirSync(resolve(dir, 'logic/src'), { recursive: true });
  writeFileSync(resolve(dir, 'logic/src/lib.rs'), 'pub struct Pong;\nimpl exact_game::Game for Pong {\n    const ID: &\'static str = "pong";\n}\n');
  writeFileSync(resolve(pkg, 'package.json'), JSON.stringify({ name: '@scratch/listed', version: '1.0.0', exports: { '.': './exact.json' } }));
  writeFileSync(resolve(dir, 'app.contract'), 'use peek from "@scratch/listed"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n');
  for (const [origin, refused] of [[{ input: ['window'] }, true], ['input', false]]) {
    writeFileSync(resolve(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin }] }));
    const r = buildContract(dir, ['app.contract', '--json', '--errors-only']);
    assert.equal(r.status, refused ? 1 : 0, r.stdout + r.stderr);
    assert.deepEqual(JSON.parse(r.stdout).map(d => [d.id, d.file]), refused ? [['web-listed-input', 'app.contract']] : []);
  }
}), 600_000);

test.skipIf(process.platform === 'win32')('contract build resolves symlinked directory before selecting app.json and target crates', () => inDir(dir => {
  const real = resolve(dir, 'real'), pkg = resolve(real, 'node_modules/@scratch/listed');
  mkdirSync(resolve(real, 'inner'), { recursive: true });
  mkdirSync(pkg, { recursive: true });
  writeFileSync(resolve(pkg, 'package.json'), JSON.stringify({ name: '@scratch/listed', version: '1.0.0', exports: { '.': './exact.json' } }));
  writeFileSync(resolve(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin: { input: ['window'] } }] }));
  symlinkSync(resolve(real, 'inner'), resolve(dir, 'link'));
  symlinkSync(resolve(real, 'inner'), resolve(dir, 'link\\dir'));
  const listed = 'use peek from "@scratch/listed"\ncomponent Notes\n  resource r = peek() as shape string\n  view\n    text r\n';
  writeFileSync(resolve(real, 'notes.contract'), listed);

  // Caller dir has macOS-only manifest, real/ has web manifest: link/.. and link\dir/.. agree with real/notes.contract.
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CallerMac', app: { id: 'com.example.callermac', name: 'CallerMac' }, host: { macos: {} } }));
  writeFileSync(resolve(real, 'app.json'), JSON.stringify({ name: 'RealWeb', app: { id: 'com.example.realweb', name: 'RealWeb' } }));
  for (const target of ['real/notes.contract', 'link/../notes.contract', 'link\\dir/../notes.contract']) {
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 1, `${target}: ${r.stdout + r.stderr}`);
    assert.deepEqual(JSON.parse(r.stdout).map(d => [d.id, d.file]), [['web-listed-input', 'real/notes.contract']], target);
  }

  // Reverse: caller dir has web manifest + web/Cargo.toml, real/ is macOS-only -> both pass.
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CallerWeb', app: { id: 'com.example.callerweb', name: 'CallerWeb' } }));
  mkdirSync(resolve(dir, 'web'), { recursive: true });
  writeFileSync(resolve(dir, 'web/Cargo.toml'), '[package]\nname = "caller-web"\nversion = "0.1.0"\nedition = "2021"\n');
  writeFileSync(resolve(real, 'app.json'), JSON.stringify({ name: 'RealMac', app: { id: 'com.example.realmac', name: 'RealMac' }, host: { macos: {} } }));
  for (const target of ['real/notes.contract', 'link/../notes.contract']) {
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 0, `${target}: ${r.stdout + r.stderr}`);
    assert.equal(r.stdout, '[]\n');
  }

  // Adding real/web/Cargo.toml makes real/ target web through link/.. too.
  mkdirSync(resolve(real, 'web'), { recursive: true });
  writeFileSync(resolve(real, 'web/Cargo.toml'), '[package]\nname = "real-web"\nversion = "0.1.0"\nedition = "2021"\n');
  for (const target of ['real/notes.contract', 'link/../notes.contract']) {
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 1, `${target}: ${r.stdout + r.stderr}`);
    assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), `${target}: ${r.stdout}`);
  }
  rmSync(resolve(real, 'web'), { recursive: true, force: true });
  rmSync(resolve(dir, 'web'), { recursive: true, force: true });

  // Typed app.contract through link/.. resolves real/ before detecting app.ts, refreshing types, and selecting target.
  const validTs = "import type { Answer } from './app.contract.d.ts';\nexport const grants = '';\nexport const answer: Answer = () => { throw new Error('unused'); };\n";
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CallerMac', app: { id: 'com.example.callermac', name: 'CallerMac' }, host: { macos: {} } }));
  writeFileSync(resolve(dir, 'app.contract'), 'component Caller\n  view\n    text "caller"\n');
  writeFileSync(resolve(dir, 'app.ts'), validTs);
  writeFileSync(resolve(real, 'app.json'), JSON.stringify({ name: 'RealWeb', app: { id: 'com.example.realweb', name: 'RealWeb' } }));
  writeFileSync(resolve(real, 'app.contract'), listed.replace('component Notes', 'component App'));
  writeFileSync(resolve(real, 'app.ts'), validTs);
  for (const target of ['real/app.contract', 'link/../app.contract', 'link\\dir/../app.contract']) {
    rmSync(resolve(dir, 'app.contract.d.ts'), { force: true });
    rmSync(resolve(real, 'app.contract.d.ts'), { force: true });
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 1, `${target}: ${r.stdout + r.stderr}`);
    assert.ok(JSON.parse(r.stdout).some(d => d.id === 'web-listed-input'), `${target}: ${r.stdout}`);
    assert.equal(existsSync(resolve(real, 'app.contract.d.ts')), true, `${target} should refresh real/app.contract.d.ts`);
    assert.equal(existsSync(resolve(dir, 'app.contract.d.ts')), false, `${target} must not refresh caller/app.contract.d.ts`);
  }

  // Reverse: caller is web, real/ is typed macOS-only -> link/../app.contract passes and catches TS errors in real/app.ts.
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CallerWeb', app: { id: 'com.example.callerweb', name: 'CallerWeb' } }));
  writeFileSync(resolve(real, 'app.json'), JSON.stringify({ name: 'RealMac', app: { id: 'com.example.realmac', name: 'RealMac' }, host: { macos: {} } }));
  for (const target of ['real/app.contract', 'link/../app.contract']) {
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 0, `${target}: ${r.stdout + r.stderr}`);
    assert.equal(r.stdout, '[]\n');
  }
  writeFileSync(resolve(real, 'app.ts'), `export const appId: number = 'bad';\n${validTs}`);
  for (const target of ['real/app.contract', 'link/../app.contract', 'link\\dir/../app.contract']) {
    const r = buildContract(dir, [target, '--json', '--errors-only']);
    assert.equal(r.status, 1, `${target}: ${r.stdout + r.stderr}`);
    assert.ok(JSON.parse(r.stdout).some(d => d.id === 'typescript-TS2322'), `${target}: ${r.stdout}`);
  }

  // If source directory resolution fails, stop with contract-source-dir instead of falling back to the caller's manifest.
  symlinkSync(resolve(dir, 'loop-b'), resolve(dir, 'loop-a'));
  symlinkSync(resolve(dir, 'loop-a'), resolve(dir, 'loop-b'));
  assert.equal(contractSourceDir(resolve(dir, 'loop-a/notes.contract')), null);
  rmSync(resolve(dir, 'app.contract.d.ts'), { force: true });
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'CallerMac', app: { id: 'com.example.callermac', name: 'CallerMac' }, host: { macos: {} } }));
  const failClosed = spawnSync(process.execPath, ['-e', `
    import { mock } from 'bun:test';
    const cliPath = ${JSON.stringify(resolve(ROOT, 'scripts/app-cli.mjs'))};
    const actual = await import(cliPath);
    mock.module(cliPath, () => ({ ...actual, contractSourceDir: () => null }));
    const { contract } = await import(${JSON.stringify(resolve(ROOT, 'scripts/exact.mjs'))});
    process.exit(await contract(['build', 'real/app.contract', '--json', '--errors-only']));
  `], { cwd: dir, encoding: 'utf8' });
  assert.equal(failClosed.status, 1, failClosed.stdout + failClosed.stderr);
  assert.ok(JSON.parse(failClosed.stdout).some(d => d.id === 'contract-source-dir'), failClosed.stdout);
  assert.equal(existsSync(resolve(dir, 'app.contract.d.ts')), false, 'must not refresh caller/app.contract.d.ts');
}), 600_000);
