// A Rust-data app's plan-only edit (agent-build.mjs `makeOverride`): baked by the build's own registered baker, and
// run on the build only while nothing the build made from its plan would differ under the new one.
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { appleArtifacts } from '../host/apple/build.mjs';
import { buildFirst, makeOverride, nativeBuild, overrideDir, planOverride } from './agent-build.mjs';
import { bakeOutput, developmentBuildEnv, resolveApp } from './app.mjs';
import { linkedBakeDir, linkedInputs } from './linked-plan.mjs';

const sha = bytes => createHash('sha256').update(bytes).digest('hex');

test.skipIf(process.platform === 'win32')('a Rust-data app\'s plan-only edit runs on its build only as the build\'s own crate would bake it', async () => {
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-agent-build-rust-')));
  const write = (path, text = '') => { mkdirSync(dirname(resolve(dir, path)), { recursive: true }); writeFileSync(resolve(dir, path), text); };
  const saved = Object.fromEntries(['EXACT_APP_DIR', 'EXACT_UPDATE_TRUST', 'EXACT_BUILD_CHECK_OUT', 'EXACT_BAKE_OUTPUT'].map(name => [name, process.env[name]]));
  try {
    write('app.contract', 'component App\n  view\n    text "hello"\n');
    write('app.json', JSON.stringify({ name: 'plan-rust', app: { id: 'com.exact.plan-rust', name: 'plan-rust' }, rust: { data: { crate: 'plan-rust-data', type: 'plan_rust_data::PlanRust' } } }));
    write('exact.mjs', "// …\nconst built = await run(['scripts/agent-build.mjs', host]);\n");
    write('data/Cargo.toml', '[package]\nname = "plan-rust-data"\nversion = "0.1.0"\nworkspace = "../.exact/shells"\n');
    write('data/src/lib.rs', 'pub struct PlanRust;\n');
    process.env.EXACT_APP_DIR = dir;
    delete process.env.EXACT_UPDATE_TRUST;
    process.env.EXACT_BUILD_CHECK_OUT = resolve(dir, '.exact/checked');
    // Where the build keeps its bake records, which a bake run with this variable writes (bake/src/receipt.rs).
    process.env.EXACT_BAKE_OUTPUT = resolve(dir, 'bakes');
    const app = resolveApp('plan-rust'), target = 'aarch64-apple-ios-sim';
    const at = offset => new Date(Date.now() + offset * 1000), stamp = (file, offset) => utimesSync(resolve(dir, file), at(offset), at(offset));
    // What the build compiled from build scripts: the shapes the data crate and a crate it depends on generated from
    // the Contract, each script's output declaring it (`contract::build_rust`), and the archive's entry the bake wrote.
    const generated = new Map(), declare = crate => {
      const shapes = resolve(dir, `target/build/${crate}/0123456789abcdef/out/shapes.rs`), output = resolve(dirname(dirname(shapes)), 'run/stdout');
      write(shapes, `${crate} shapes`); write(output, `cargo:metadata=exact-rust-shapes={"source":"${resolve(dir, 'app.contract')}"}\n`);
      generated.set(shapes, `${crate} shapes`);
      return { name: `generated:${crate}:${target}/shapes.rs`, path: shapes, sha256: sha(`${crate} shapes`), output };
    };
    const data = declare('plan-rust-data'), helper = declare('plan-rust-helper');
    const entry = resolve(dir, 'target/build/plan-rust-apple/0123456789abcdef/out/entry.rs');
    write(entry, 'entry one');
    // What `generatedBinding` reads: the text a declared output's generator would write now, or the compiler's refusal.
    let compileError = null, stale = false;
    const generate = (output, file) => readFileSync(output, 'utf8').includes('exact-rust-shapes') ? (stale ? { stale } : compileError ? { error: compileError } : { text: generated.get(file) }) : null;
    // The bake the build linked, with the build script's executable it registered: it bakes what `next/` holds.
    const linked = linkedBakeDir({ EXACT_BAKE_OUTPUT: bakeOutput(app, developmentBuildEnv()) }, 'ios', target), baker = resolve(dir, 'baker.sh');
    write(baker, '#!/bin/sh\n[ -e fail ] && { echo "the bake failed" >&2; exit 1; }\n[ -n "$EXACT_BAKE_OUTPUT" ] && : > "$EXACT_BAKE_OUTPUT/written"\nfor f in app.plan entry.rs compat.json artifacts.json; do cp "next/$f" "$OUT_DIR/$f"; done\n: > "$OUT_DIR/app.hbc"\n');
    chmodSync(baker, 0o755);
    const register = (sum = sha(readFileSync(baker))) => write(resolve(linked, 'rust-baker.json'), JSON.stringify({ executable: baker, cwd: dir, env: {}, sha256: sum }));
    // The build's own bake of what the build derived from its plan; the new bake differs only where a plan's
    // identity and the build's additions may.
    const compat = (plan, extra = {}) => ({ id: plan === 'plan one' ? 'a1' : 'b2', buildHost: 'host', embedded: { plan: { sha256: sha(plan), bytes: plan.length }, trust: 'development' },
      inputs: { platform: 'ios', grantCeiling: '', dataCrate: plan === 'plan one' ? { resolve: 'x' } : { lockfile: 'y' } }, reach: { flags: [] }, ...extra });
    const artifacts = (plan, uses = ['router']) => ({ uses, loads: [], artifacts: [{ name: 'app.plan', sha256: sha(plan), bytes: plan.length, kind: 'bundle' }] });
    write(resolve(linked, 'app.plan'), 'plan one');
    write(resolve(linked, 'inputs.json'), JSON.stringify({ paths: [], missing: [], watchedDirectories: [] }));
    write(resolve(linked, 'compat.json'), JSON.stringify(compat('plan one')));
    write(resolve(linked, 'artifacts.json'), JSON.stringify(artifacts('plan one')));
    register();
    const next = { plan: 'plan two', entry: 'entry one', compat: compat('plan two'), artifacts: artifacts('plan two') };
    const bakes = () => { write('next/app.plan', next.plan); write('next/entry.rs', next.entry); write('next/compat.json', JSON.stringify(next.compat)); write('next/artifacts.json', JSON.stringify(next.artifacts)); };
    bakes();
    const bundle = appleArtifacts(app, { destination: 'ios-simulator' }).bundle, receipt = resolve(bundle, 'receipt.json');
    const inputs = [data, helper, { name: `generated:plan-rust-apple:${target}/entry.rs`, path: entry, sha256: sha('entry one') }].map(({ output, ...input }) => input);
    // The build keeps its bake's record, with the baker that made it (linked-plan.mjs `linkedInputs`).
    const build = ({ binary = inputs, baked = linkedInputs(linked).baker } = {}) => {
      mkdirSync(bundle, { recursive: true });
      writeFileSync(receipt, JSON.stringify({ built: at(10).toISOString(), target, build: { compat: { inputs: { linked: ['markdown', 'router', 'io'], rustMode: 'off', dataCrate: { buildHost: target }, platform: 'ios' },
        embedded: { plan: { sha256: sha('plan one') } } }, graph: { uses: ['router'] }, binary: { inputs: binary, missing: [], directories: [] },
        ...(baked ? { linkedInputs: { paths: [], missing: [], watchedDirectories: [], baker: baked } } : {}) } }));
      utimesSync(receipt, at(10), at(10));
    };
    write(resolve(app.target, target, `host-dev/libplan_rust_apple.d`), `${resolve(app.target, target, 'host-dev/libplan_rust_apple.a')}: ${resolve(dir, 'app.contract')}\n`);
    stamp('app.contract', -60); stamp('app.json', -60); stamp('exact.mjs', -60);
    build();
    write('app.contract', 'component App\n  view\n    text "hello again"\n');
    stamp('app.contract', 20);
    const log = resolve(dir, '.exact/ios-plan.log');
    const edit = (state = nativeBuild('ios', app)) => makeOverride('ios', app, state, { log, generate });

    // A view edit: baked by the registered baker, kept beside the build as its plan alone (a module pair beside a plan
    // is TypeScript's), and run by the drive.
    assert.deepEqual(await edit(), { made: true, output: '' });
    assert.equal(existsSync(resolve(dir, 'bakes/written')), false, "the bake wrote none of the build's records");
    const kept = planOverride('ios', app, nativeBuild('ios', app));
    assert.equal(readFileSync(kept.plan, 'utf8'), 'plan two');
    assert.deepEqual(['app.hbc', 'app.module.json'].map(file => existsSync(resolve(kept.dir, file))), [false, false]);
    assert.equal(JSON.parse(readFileSync(resolve(kept.dir, 'override.json'), 'utf8')).rust, true);
    const said = [];
    assert.equal(await buildFirst('ios', app, { say: line => said.push(line), wait: () => {}, generate, build: async () => assert.fail('built') }), 0);
    assert.equal(said.length, 0, 'the kept bake runs as it is');
    rmSync(overrideDir('ios', app), { recursive: true });
    assert.equal(await buildFirst('ios', app, { say: line => said.push(line), wait: () => {}, generate, build: async () => assert.fail('built') }), 0);
    assert.match(said[0], /^iOS: app\.contract changed; running the new plan on the existing build \(no native rebuild\)/);
    rmSync(overrideDir('ios', app), { recursive: true });

    // What only a build can make: each refused, nothing kept, and what the build wrote left as it was.
    const set = (key, value) => { const was = next[key]; next[key] = value; bakes(); return () => { next[key] = was; bakes(); }; };
    let undo;
    const refusals = [
      [() => generated.set(data.path, 'plan-rust-data shapes two'), () => generated.set(data.path, 'plan-rust-data shapes'), /^the Contract changed the Rust plan-rust-data generates from it \(shapes\.rs\), which only a build compiles$/],
      [() => generated.set(helper.path, 'plan-rust-helper shapes two'), () => generated.set(helper.path, 'plan-rust-helper shapes'), /^the Contract changed the Rust plan-rust-helper generates from it \(shapes\.rs\)/],
      [() => write(data.output, ''), () => write(data.output, `cargo:metadata=exact-rust-shapes={"source":"${resolve(dir, 'app.contract')}"}\n`), /^plan-rust-data's build script does not record shapes\.rs as generated from the Contract/],
      [() => build({ binary: inputs.filter(input => input !== inputs[0]) }), () => build(), /^the build records no Rust that plan-rust-data generated from the Contract/],
      [() => { undo = set('entry', 'entry two'); }, () => undo(), /^the new plan changes the Rust the archive compiled \(its generated entry\.rs\)$/],
      // The app's first use of a capability a development build links only when its plan uses it (TipKit's).
      [() => { undo = set('artifacts', artifacts('plan two', ['router', 'tips'])); }, () => undo(), /^the new plan changes what the build derived from its plan \(artifacts\.json\.uses\[1\]\), which only a build makes$/],
      [() => { undo = set('compat', compat('plan two', { reach: { flags: ['ExactCalls'] } })); }, () => undo(), /\(compat\.json\.reach\.flags\[0\]\)/],
      [() => { undo = set('compat', { ...compat('plan two'), inputs: { ...compat('plan two').inputs, grantCeiling: 'device.calls' } }); }, () => undo(), /\(compat\.json\.inputs\.grantCeiling\)/],
      [() => write(resolve(linked, 'artifacts.json'), ''), () => write(resolve(linked, 'artifacts.json'), JSON.stringify(artifacts('plan one'))), /\(artifacts\.json\)/],
      [() => register('0'.repeat(64)), () => register(), /^the data crate's baker is not the one the build ran$/],
      // A build with Swift modules compiles a Swift projection of the Contract's components.
      [() => write('modules/apple/Accent.swift', 'import ExactKit\n'), () => rmSync(resolve(dir, 'modules'), { recursive: true }), /^the build compiles Swift it generates from the Contract, which only a build makes$/],
      [() => { stale = true; }, () => { stale = false; }, /^the Contract compiler is older than its sources, and only a build makes it again$/],
      [() => build({ baked: null }), () => build(), /^the data crate's baker is not the one the build ran$/],
      [() => write(resolve(linked, 'app.plan'), 'plan three'), () => write(resolve(linked, 'app.plan'), 'plan one'), /^the build did not link its plan from a bake this check can run again$/],
      [() => { process.env.EXACT_UPDATE_TRUST = 'production'; }, () => { delete process.env.EXACT_UPDATE_TRUST; }, /^the build is not a development build$/],
    ];
    const outputs = () => [data.path, helper.path, entry, ...['app.plan', 'compat.json', 'artifacts.json', 'rust-baker.json'].map(file => resolve(linked, file))]
      .map(path => [readFileSync(path, 'utf8'), statSync(path).mtimeMs]);
    for (const [setup, restore, why] of refusals) {
      const state = nativeBuild('ios', app);
      setup();
      const before = outputs(), made = await edit(state);
      assert.deepEqual(outputs(), before, `the check wrote nothing of the build's: ${why}`);
      restore();
      assert.match(made.refusal ?? JSON.stringify(made), why);
      assert.equal(existsSync(overrideDir('ios', app)), false, String(why));
    }
    // A Contract the compiler refuses fails the drive with what it said, as the build would have, and leaves the
    // generated Rust the build compiled as it was; so does a bake that fails.
    compileError = 'app.contract:3:5: unknown tag `txet`';
    const before = outputs();
    assert.deepEqual(await edit(), { failed: compileError });
    assert.deepEqual(outputs(), before);
    compileError = null;
    write('fail');
    assert.match((await edit()).failed, /the bake failed/);
    rmSync(resolve(dir, 'fail'));
    assert.deepEqual(await edit(), { made: true, output: '' }, 'each refusal left the build as it was');
  } finally {
    for (const [name, value] of Object.entries(saved)) if (value === undefined) delete process.env[name]; else process.env[name] = value;
    rmSync(dir, { recursive: true, force: true });
  }
});
