import { test, expect, setSystemTime } from 'bun:test';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, relative, resolve } from 'node:path';
import { chromium, webChanges, webInputDigests } from '../../scripts/agent-launch.mjs';
import { need } from '../../scripts/coverage.mjs';
import { within } from '../../scripts/paths.mjs';
import { partitionWebRoots, versionFile, webSourceRoots } from './build.mjs';
import { checkWebPlanBuffers } from '../web-js/module.mjs';
import { appSources, assetCards, captureAssets, webEnvelope } from './serve.mjs';
import { sealEnvelope } from '../../scripts/deploy-signing.mjs';
import { WEB_TOOLCHAIN } from '../../scripts/app.mjs';
import { toolEnv } from '../../scripts/tools.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const write = (dir, file, text) => {
  const path = resolve(dir, file);
  mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, text);
  return path;
};

function outputFixture() {
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-output-'));
  const app = resolve(dir, 'app');
  const contract = name => `routes nav\n  ${name} "/"\ncomponent App\n  view\n    text "${name}"\n`;
  write(app, 'app.json', JSON.stringify({ name: 'Output', app: { id: 'test.web-output', name: 'Output' } }));
  write(app, 'app.contract', contract('app'));
  const build = (flags, { cwd = dir, entry = 'host/web-js/build.mjs', env = {}, umask } = {}) => {
    const main = [resolve(root, entry), app, '--render', 'none', ...flags];
    const command = umask === undefined ? main : ['-e', `process.umask(${umask}); await import(${JSON.stringify(main[0])});`, ...main];
    const result = spawnSync(process.execPath, command, {
      cwd, env: { ...process.env, EXACT_APP_DIR: '', EXACT_WEB_DIST: '', ...env }, encoding: 'utf8', timeout: 120_000,
    });
    if (result.error) throw result.error;
    return result;
  };
  const built = (flags, options) => {
    const result = build(flags, options);
    expect(result.status, result.stdout + result.stderr).toBe(0);
  };
  return { dir, app, contract, build, built, close: () => rmSync(dir, { recursive: true, force: true }) };
}

const mkdirMode = (parent, name, umask) => {
  const path = resolve(parent, name);
  const previous = process.umask(umask);
  try { mkdirSync(path); } finally { process.umask(previous); }
  return statSync(path).mode & 0o777;
};

test('a web rebuild refuses a flag inside its own output before removing any files', () => {
  const { dir, build, built, close } = outputFixture();
  try {
    built(['--out', 'dist']);
    const plan = resolve(dir, 'dist/app.plan');
    const before = readFileSync(plan);
    symlinkSync(resolve(dir, 'dist'), resolve(dir, 'alias'), 'junction');
    writeFileSync(resolve(dir, 'outside.plan'), before);
    symlinkSync(plan, resolve(dir, 'linked.plan'));
    symlinkSync(resolve(dir, 'outside.plan'), resolve(dir, 'dist/outside-link.plan'));
    symlinkSync(resolve(dir, 'dist/outside-link.plan'), resolve(dir, 'hop.plan'));
    symlinkSync('dist/../outside.plan', resolve(dir, 'escape.plan'));
    symlinkSync(resolve(dir, 'missing.plan'), resolve(dir, 'dist/dangling.plan'));
    symlinkSync(resolve(dir, 'dist/dangling.plan'), resolve(dir, 'hop-dangling.plan'));
    symlinkSync(resolve(dir, 'missing.plan'), resolve(dir, 'dist/.gen/dangling.plan'));
    symlinkSync(resolve(dir, 'missing.plan'), resolve(dir, 'outside-dangling.plan'));
    const entries = readdirSync(resolve(dir, 'dist'));
    for (const [flag, path] of [['--plan', 'dist/app.plan'], ['--contract', 'dist/app.plan'], ['--data', 'dist'],
      ['--frame', '../dist/app.plan'], ['--plan', 'alias/app.plan'], ['--plan', 'linked.plan'],
      ['--plan', 'dist/outside-link.plan'], ['--plan', 'hop.plan'],
      ['--plan', 'dist/dangling.plan'], ['--plan', 'hop-dangling.plan'], ['--plan', 'dist/.gen/dangling.plan'],
      ['--plan', 'dist/missing.plan'], ['--data', 'dist/dangling.plan']]) {
      const result = build([flag, path, '--out', 'dist']);
      expect(result.stderr).toContain(`${flag} ${path} is inside --out dist`);
      expect(result.status).toBe(2);
      expect(readFileSync(plan)).toEqual(before);
      expect(readdirSync(resolve(dir, 'dist'))).toEqual(entries);
    }
    for (const [flag, path] of [['--plan', 'missing.plan'], ['--plan', 'outside-dangling.plan'], ['--contract', 'missing.contract']]) {
      const result = build([flag, path, '--out', 'dist']);
      expect(result.status).toBe(2);
      expect(result.stderr).toContain(`${flag} ${path} does not exist`);
      expect(readFileSync(plan)).toEqual(before);
      expect(readdirSync(resolve(dir, 'dist'))).toEqual(entries);
    }
    const duplicate = build(['--plan', 'outside.plan', '--plan', 'dist/app.plan', '--out', 'dist', '--check']);
    expect(duplicate.status).toBe(2);
    expect(duplicate.stderr).toContain('--plan');
    expect(readFileSync(plan)).toEqual(before);
    expect(readdirSync(resolve(dir, 'dist'))).toEqual(entries);
    built(['--plan', 'escape.plan', '--out', 'dist', '--check']);
    expect(readFileSync(resolve(dir, 'outside.plan'))).toEqual(before);
    // An optional --data path inside --out that does not exist succeeds on both the first build and rebuilds.
    built(['--data', 'absent/fallback', '--out', 'absent', '--check']);
    built(['--data', 'absent/fallback', '--out', 'absent', '--check']);
    built(['--data', 'absent/.gen/fallback', '--out', 'absent', '--check']);
    write(dir, 'absent/fallback/rust/wasm/app.module.wasm', 'wasm');
    const existingData = build(['--data', 'absent/fallback', '--out', 'absent', '--check']);
    expect(existingData.status).toBe(2);
    expect(existingData.stderr).toContain('--data absent/fallback is inside --out absent');
    expect(readFileSync(resolve(dir, 'absent/fallback/rust/wasm/app.module.wasm'), 'utf8')).toBe('wasm');
  } finally { close(); }
}, 180_000);

test('a relative web plan names the same file for the compiler, routes, digest and output', () => {
  const { dir, contract, built, close } = outputFixture();
  try {
    const caller = resolve(dir, 'caller');
    const path = relative(root, resolve(dir, 'bake/app.plan'));
    const decoy = write(dir, 'decoy.contract', contract('decoy'));
    const actual = write(caller, 'actual.contract', contract('actual'));
    built(['--contract', decoy, '--out', 'bake'], { cwd: dir });
    built(['--contract', actual, '--out', dirname(path)], { cwd: caller });
    built(['--plan', path, '--out', 'dist'], { cwd: caller });
    const out = resolve(caller, 'dist');
    const routes = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8'));
    const plan = readFileSync(resolve(caller, path));
    const entry = readFileSync(resolve(out, routes.files['app.js']), 'utf8');
    expect(readFileSync(resolve(out, 'app.plan'))).toEqual(plan);
    expect(routes.routes.map(route => route.name)).toEqual(['actual']);
    expect(entry.includes('`actual`')).toBe(true);
    expect(entry.includes('`decoy`')).toBe(false);
    expect(entry).toContain(createHash('sha256').update(plan).digest('hex'));
    built(['--contract', 'actual.contract', '--out', 'dist'], { cwd: caller });
    expect(readFileSync(resolve(out, 'app.plan'))).toEqual(plan);
  } finally { close(); }
}, 180_000);

test('the web builds refuse to replace source directories', () => {
  const { dir, app, build, close } = outputFixture();
  try {
    write(app, 'app.json', JSON.stringify({
      name: 'Output', app: { id: 'test.web-output', name: 'Output' },
      rust: { module: { package: 'output-data' } },
      watch: { source: 'watch.contract', component: 'Watch' },
      typescript: { sources: { shared: '../shared' } },
    }));
    write(app, 'watch.contract', 'use Card from "./watch-ui/card.contract"\ncomponent Watch\n  view\n    Card()\n');
    write(app, 'app.ts', 'import "./shared/data.ts";\n');
    const sources = [
      ['app/strings', 'en.json', '{"greeting":"Hello"}\n'],
      ['app/logic', 'Cargo.toml', '[package]\nname = "output-data"\nversion = "0.1.0"\nworkspace = "../.exact/shells"\n'],
      ['app/logic', 'src/lib.rs', ''],
      ['app/watch-ui', 'card.contract', 'component Card\n  view\n    text "Watch"\n'],
      ['app/dist', 'keep.txt', 'keep\n'],
      ['shared', 'data.ts', 'export const data = "shared";\n'],
      ['app/.exact/receipts/retained', '.exact-build.json', '{"exactBuild":1,"target":"js"}\n'],
    ];
    for (const [folder, file, contents] of sources) write(dir, `${folder}/${file}`, contents);
    const options = { entry: 'host/web/build.mjs' };
    for (const folder of new Set(sources.map(([folder]) => folder))) {
      for (const result of [
        build(['--out', folder]),
        build(['--wasm'], { ...options, env: { EXACT_WEB_DIST: folder } }),
      ]) {
        expect(result.status).not.toBe(0);
        expect(result.stderr).toContain(`--out ${folder} holds files this build did not write`);
      }
      const wrapped = build(['--out', folder], options);
      expect(wrapped.status).not.toBe(0);
      expect(wrapped.stderr).toContain(folder.startsWith('app/') && folder !== 'app/dist'
        ? 'inside the app, the build goes in dist' : `--out ${folder} holds files this build did not write`);
    }
    for (const [folder, file, contents] of sources) expect(readFileSync(resolve(dir, folder, file), 'utf8')).toBe(contents);
  } finally { close(); }
}, 120_000);

test.each(['host/web-js/build.mjs', 'host/web/build.mjs'])('%s accepts a new, empty or previously built output', entry => {
  const { dir, built, close } = outputFixture();
  try {
    for (const out of ['new', 'empty']) {
      if (out === 'empty') mkdirSync(resolve(dir, out));
      built(['--out', out], { entry });
      built(['--out', out], { entry });
      expect(existsSync(resolve(dir, out, 'app.plan'))).toBe(true);
    }
    if (entry === 'host/web-js/build.mjs' && process.platform !== 'win32') {
      const longOut = 'o'.repeat(240);
      built(['--out', longOut, '--check'], { entry });
      built(['--out', longOut, '--check'], { entry });
      expect(existsSync(resolve(dir, longOut, '.gen/app.bind.plan'))).toBe(true);
    }
  } finally { close(); }
}, 180_000);

test('the web wrapper publishes static assets through a symlinked output parent and keeps its validated target', () => {
  const { dir, app, built, close } = outputFixture();
  try {
    write(app, 'assets/static.txt', 'static asset');
    mkdirSync(resolve(dir, 'real'));
    symlinkSync(resolve(dir, 'real'), resolve(dir, 'alias'), 'junction');
    built(['--out', 'alias/site'], { entry: 'host/web/build.mjs' });
    expect(readFileSync(resolve(dir, 'real/site/assets/static.txt'), 'utf8')).toBe('static asset');
    // Retargeting the parent link after validation must not redirect publication into the app.
    const wrapper = resolve(root, 'host/web/build.mjs');
    const retargeted = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as cp from 'node:child_process';
      import { rmSync, symlinkSync } from 'node:fs';
      const { spawnSync } = cp;
      const [wrapper, alias, app] = process.argv.slice(1, 4);
      process.argv = [process.execPath, wrapper, ...process.argv.slice(4)];
      let swapped = false;
      mock.module('node:child_process', () => ({ ...cp, spawnSync(cmd, args, options) {
        if (!swapped && Array.isArray(args) && args.some(a => String(a).endsWith('web-js/build.mjs'))) {
          swapped = true;
          rmSync(alias);
          symlinkSync(app, alias, 'junction');
        }
        return spawnSync(cmd, args, options);
      } }));
      await import(wrapper);
    `, wrapper, resolve(dir, 'alias'), app, app, '--render', 'none', '--out', 'alias/site'], {
      cwd: dir, env: { ...process.env, EXACT_APP_DIR: '', EXACT_WEB_DIST: '' }, encoding: 'utf8', timeout: 120_000,
    });
    expect(retargeted.status, retargeted.stdout + retargeted.stderr).toBe(0);
    expect(existsSync(resolve(app, 'site'))).toBe(false);
    expect(readFileSync(resolve(dir, 'real/site/assets/static.txt'), 'utf8')).toBe('static asset');
  } finally { close(); }
}, 180_000);

test.skipIf(process.platform === 'win32')('a published build has mkdir permissions under the caller’s umask', () => {
  const { dir, built, close } = outputFixture();
  try {
    const expected = mkdirMode(dir, 'expected-002', 0o002);
    for (const name of ['dist', 'checked']) {
      const path = resolve(dir, name);
      mkdirSync(path);
      chmodSync(path, 0o555);
    }
    built(['--out', 'dist'], { entry: 'host/web/build.mjs', umask: 0o002 });
    built(['--out', 'checked', '--check'], { umask: 0o002 });
    for (const name of ['dist', 'checked']) expect(statSync(resolve(dir, name)).mode & 0o777).toBe(expected);
  } finally { close(); }
}, 180_000);

test('a direct JS check replaces legacy compiler output', () => {
  const { dir, build, built, close } = outputFixture();
  try {
    const flags = ['--check', '--out', 'checked'];
    built(flags);
    expect(existsSync(resolve(dir, 'checked/.gen/app.bind.plan'))).toBe(true);
    expect(existsSync(resolve(dir, 'checked/app.plan'))).toBe(false);
    rmSync(resolve(dir, 'checked/.exact-web-output')); // A check before the ownership mark existed.
    const source = write(dir, 'checked/source.ts', 'export const source = 1;\n');
    const result = build(flags);
    expect(result.status).toBe(2);
    expect(result.stderr).toContain('--out checked holds files this build did not write');
    expect(readFileSync(source, 'utf8')).toBe('export const source = 1;\n');
    rmSync(source);
    built(flags);
  } finally { close(); }
}, 180_000);

test('the web builds refuse live and dangling output links', () => {
  const { dir, build, built, close } = outputFixture();
  try {
    built(['--check', '--out', 'checked']);
    const target = resolve(dir, 'checked'), alias = resolve(dir, 'alias');
    const before = readdirSync(target);
    write(dir, 'outside.plan', 'external input');
    symlinkSync(resolve(dir, 'outside.plan'), resolve(target, 'input.plan'));
    symlinkSync(target, alias, 'junction');
    symlinkSync(resolve(dir, 'missing'), resolve(dir, 'dangling'), 'junction');
    for (const entry of ['host/web-js/build.mjs', 'host/web/build.mjs']) {
      const flags = entry.includes('web-js') ? ['--plan', 'checked/input.plan'] : [];
      for (const out of ['alias', 'dangling']) {
        const result = build(['--out', out, ...flags], { entry });
        expect(result.status).toBe(2);
        expect(result.stderr).toContain(`--out ${out} is a symbolic link; name the directory itself`);
        expect(lstatSync(resolve(dir, out)).isSymbolicLink()).toBe(true);
      }
    }
    expect(readdirSync(target).sort()).toEqual([...before, 'input.plan'].sort());
    expect(readFileSync(resolve(target, 'input.plan'), 'utf8')).toBe('external input');
    expect(existsSync(resolve(dir, 'missing'))).toBe(false);
  } finally { close(); }
}, 180_000);

test.skipIf(process.platform === 'win32')('a direct JS rebuild sets the output mode from the current umask', () => {
  const { dir, built, close } = outputFixture();
  try {
    const flags = ['--check', '--out', 'checked'];
    const restricted = mkdirMode(dir, 'expected-077', 0o077);
    const open = mkdirMode(dir, 'expected-022', 0o022);
    built(flags, { umask: 0o077 });
    expect(statSync(resolve(dir, 'checked')).mode & 0o777).toBe(restricted);
    built(flags, { umask: 0o022 });
    expect(statSync(resolve(dir, 'checked')).mode & 0o777).toBe(open);
  } finally { close(); }
}, 180_000);

test.each(['directory', 'symlink'])('the wrapper refuses an unowned %s at .previous', type => {
  const { dir, build, close } = outputFixture();
  try {
    const dist = resolve(dir, 'dist'), previous = dist + '.previous', unrelated = resolve(dir, 'unrelated');
    mkdirSync(unrelated);
    if (type === 'symlink') symlinkSync(unrelated, previous, 'junction');
    else mkdirSync(previous);
    const result = build(['--out', 'dist'], { entry: 'host/web/build.mjs' });
    expect(result.status).toBe(2);
    expect(result.stderr).toContain(previous);
    expect(lstatSync(previous).isSymbolicLink()).toBe(type === 'symlink');
    expect(readdirSync(previous)).toEqual([]);
    expect(readdirSync(unrelated)).toEqual([]);
    expect(existsSync(dist)).toBe(false);
  } finally { close(); }
}, 180_000);

test.skipIf(process.platform === 'win32')('the wrapper refuses foreign default output before app setup', () => {
  const { app, dir, build, close } = outputFixture();
  try {
    const keep = write(app, 'target/web-dist/keep.txt', 'keep');
    const result = build([], { entry: 'host/web/build.mjs', env: { CARGO_TARGET_DIR: resolve(app, 'target') } });
    expect(result.status).toBe(2);
    expect(result.stderr).toContain(`--out ${resolve(dir, 'app/target/web-dist')} holds files this build did not write (keep.txt)`);
    expect(readFileSync(keep, 'utf8')).toBe('keep');
    expect(existsSync(resolve(app, 'target/.exact-app-use.lock'))).toBe(false);
  } finally { close(); }
});

test('a direct JS build checks ownership when a directory appears before mkdir', () => {
  const { dir, close } = outputFixture();
  try {
    const dist = resolve(dir, 'dist'), note = resolve(dist, 'notes.txt');
    const probe = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      const { mkdirSync, statSync, writeFileSync } = fs;
      const [path, note, module] = process.argv.slice(1);
      let appeared = false;
      function createForeignDirectory() {
        if (appeared) return;
        appeared = true;
        mkdirSync(path);
        writeFileSync(note, 'keep');
      }
      mock.module('node:fs', () => ({ ...fs,
        statSync(dir, options) {
          const info = statSync(dir, options);
          if (dir === path && !info) createForeignDirectory();
          return info;
        },
        mkdirSync(dir, options) {
          if (dir === path) createForeignDirectory();
          return mkdirSync(dir, options);
        },
      }));
      const { prepareWebOutput } = await import(module);
      prepareWebOutput({ arg: 'dist', path });
    `, dist, note, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(probe.status, probe.stderr).toBe(2);
    expect(probe.stderr).toContain('--out dist holds files this build did not write (notes.txt)');
    expect(readFileSync(note, 'utf8')).toBe('keep');
    // A directory that disappears after EEXIST and is replaced by foreign files must not be removed unchecked.
    const raced = resolve(dir, 'raced'), racedNote = resolve(raced, 'notes.txt');
    mkdirSync(raced);
    const vanished = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      const { lstatSync, mkdirSync, rmSync, writeFileSync } = fs;
      const [path, note, module] = process.argv.slice(1);
      let phase = 0;
      mock.module('node:fs', () => ({ ...fs,
        lstatSync(target, options) {
          if (target === path && phase === 0) {
            phase = 1;
            rmSync(path, { recursive: true, force: true });
            const info = lstatSync(target, options);
            mkdirSync(path);
            writeFileSync(note, 'keep');
            return info;
          }
          return lstatSync(target, options);
        },
      }));
      const { prepareWebOutput } = await import(module);
      prepareWebOutput({ arg: 'raced', path });
    `, raced, racedNote, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(vanished.status, vanished.stderr).toBe(2);
    expect(vanished.stderr).toContain('--out raced holds files this build did not write (notes.txt)');
    expect(readFileSync(racedNote, 'utf8')).toBe('keep');
  } finally { close(); }
});

test('the web output check retries if the directory moves during its inspection', () => {
  const { dir, close } = outputFixture();
  try {
    const dist = resolve(dir, 'dist'), stage = resolve(dir, 'stage');
    mkdirSync(dist);
    write(stage, 'index.html', '<p>new');
    write(stage, '.exact-web-output', '');
    const probe = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      const { readdirSync, renameSync } = fs;
      const [dist, stage, module] = process.argv.slice(1);
      let move;
      mock.module('node:fs', () => ({ ...fs, readdirSync(path, options) {
        if (path === dist && move) {
          renameSync(dist, dist + '.previous');
          if (move === 'replace') renameSync(stage, dist);
          move = null;
        }
        return readdirSync(path, options);
      } }));
      const { webOutputRefusal } = await import(module);
      for (const transition of ['remove', 'replace']) {
        move = transition;
        const refusal = webOutputRefusal({ arg: 'dist', path: dist });
        if (move || refusal) throw new Error(refusal ?? 'directory was never moved');
        if (transition === 'remove') renameSync(dist + '.previous', dist);
      }
    `, realpathSync(dist), stage, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(probe.status, probe.stderr).toBe(0);
  } finally { close(); }
});

test('the web output check handles case sensitivity, deep symlink walks, and survives killed cleanup', () => {
  const { dir, built, close } = outputFixture();
  try {
    const dist = resolve(dir, 'dist');
    built(['--out', 'dist']);
    const planBytes = readFileSync(resolve(dist, 'app.plan'));
    write(dist, 'keep.txt', 'keep-bytes');
    writeFileSync(resolve(dir, 'outside.plan'), planBytes);
    // 1. Simulated case-insensitive volume (DIST maps to dist's inode) and case-sensitive vs identity-less Windows paths.
    symlinkSync('DIST/../outside.plan', resolve(dir, 'escape-ci.plan'));
    const ciProbe = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      import { join, sep } from 'node:path';
      import assert from 'node:assert/strict';
      const { lstatSync, readlinkSync } = fs;
      const [dir, dist, module] = process.argv.slice(1);
      const upper = join(dir, 'DIST');
      const folded = p => typeof p === 'string' && (p === upper || p.startsWith(upper + sep)) ? dist + p.slice(upper.length) : p;
      mock.module('node:fs', () => ({ ...fs,
        lstatSync(p, options) { return lstatSync(folded(p), options); },
        readlinkSync(p, options) { return readlinkSync(folded(p), options); },
      }));
      const { webOutputRefusal } = await import(module);
      assert.equal(webOutputRefusal({ arg: 'dist', path: dist }, { '--plan': { arg: 'DIST/app.plan', path: join(upper, 'app.plan') } }), '--plan DIST/app.plan is inside --out dist');
      assert.equal(webOutputRefusal({ arg: 'dist', path: dist }, { '--data': { arg: 'DIST', path: upper } }), '--data DIST is inside --out dist');
      assert.equal(webOutputRefusal({ arg: 'dist', path: dist }, { '--data': { arg: 'DIST/missing', path: join(upper, 'missing') } }), null);
      assert.equal(webOutputRefusal({ arg: 'dist', path: dist }, { '--plan': { arg: 'escape-ci.plan', path: join(dir, 'escape-ci.plan') } }), null);
    `, dir, dist, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(ciProbe.status, ciProbe.stderr).toBe(0);
    const winCaseProbe = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      import path from 'node:path';
      import assert from 'node:assert/strict';
      const win = path.win32;
      mock.module('node:path', () => ({ ...win, default: win }));
      const node = (ino, dir) => ({ dev: 1n, ino, ctimeNs: 1n, isDirectory: () => dir, isFile: () => !dir, isSymbolicLink: () => false });
      let upperIno = 200n, distIno = 100n;
      const lookup = p => new Map([
        ['C:\\\\', node(1n, true)], ['C:\\\\dir', node(2n, true)],
        ['C:\\\\dir\\\\dist', node(distIno, true)], ['C:\\\\dir\\\\dist\\\\.exact-web-output', node(101n, false)],
        ['C:\\\\dir\\\\DIST', node(upperIno, true)], ['C:\\\\dir\\\\DIST\\\\app.plan', node(201n, false)],
      ]).get(p);
      mock.module('node:fs', () => ({ ...fs,
        lstatSync(p) { const e = lookup(p); if (!e) { const err = new Error('ENOENT'); err.code = 'ENOENT'; throw err; } return e; },
        realpathSync: Object.assign(p => p, { native: p => p }),
      }));
      const { webOutputRefusal } = await import(process.argv[1]);
      const check = () => webOutputRefusal({ arg: 'dist', path: 'C:\\\\dir\\\\dist' }, { '--plan': { arg: 'DIST/app.plan', path: 'C:\\\\dir\\\\DIST\\\\app.plan' } });
      assert.equal(check(), null); // Distinct inodes in a case-sensitive Windows directory.
      upperIno = distIno;
      assert.equal(check(), '--plan DIST/app.plan is inside --out dist'); // Same inode on case-insensitive NTFS.
      distIno = 0n; upperIno = 0n;
      assert.equal(check(), '--plan DIST/app.plan is inside --out dist'); // Spelling fallback when filesystem identity is unavailable.
    `, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(winCaseProbe.status, winCaseProbe.stderr).toBe(0);
    // 2. Deep symlink chains (>4,096 components, keeping every link target well under Darwin's 1,024-byte PATH_MAX) and a 41-link chain.
    const chain = (prefix, count, pad, leaf) => {
      for (let i = count; i >= 1; i--) {
        const target = pad + (i === count ? leaf : `${prefix}${i + 1}`);
        expect(target.length).toBeLessThan(1024);
        symlinkSync(target, resolve(dir, `${prefix}${i}`));
      }
    };
    mkdirSync(resolve(dir, 'a'));
    chain('d', 25, './'.repeat(200), 'dist/app.plan');
    chain('b', 25, 'a/../'.repeat(90), 'dist/app.plan');
    chain('e', 25, 'a/../'.repeat(90), 'outside.plan');
    symlinkSync('e1', resolve(dir, 'external-deep.plan'));
    symlinkSync('dist/app.plan', resolve(dir, 'c41'));
    for (let i = 40; i >= 1; i--) symlinkSync(`c${i + 1}`, resolve(dir, `c${i}`));
    for (const [name, expected] of [
      ['d1', '--plan d1 is inside --out dist'],
      ['b1', '--plan b1 is inside --out dist'],
      ['c1', 'too many symbolic links'],
    ]) {
      const probe = spawnSync(process.execPath, ['-e', `
        const [dist, plan, name, module] = process.argv.slice(1);
        const { prepareWebOutput } = await import(module);
        prepareWebOutput({ arg: 'dist', path: dist }, { '--plan': { arg: name, path: plan } });
      `, dist, resolve(dir, name), name, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
      expect(probe.status, name + ': ' + probe.stderr).toBe(2);
      expect(probe.stderr, name).toContain(expected);
      expect(readFileSync(resolve(dist, 'app.plan'))).toEqual(planBytes);
      expect(readFileSync(resolve(dist, 'keep.txt'), 'utf8')).toBe('keep-bytes');
    }
    // A valid external plan reached across >4,096 components succeeds on both the first build and rebuilds.
    built(['--plan', 'external-deep.plan', '--out', 'deep-out', '--check']);
    built(['--plan', 'external-deep.plan', '--out', 'deep-out', '--check']);
    // 3. Symlink disappearing mid-walk between lstat and readlink fails closed and deletes nothing.
    symlinkSync('dist/app.plan', resolve(dir, 'vanish.plan'));
    const vanishProbe = spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import * as fs from 'node:fs';
      const { readlinkSync, rmSync } = fs;
      const [dist, link, module] = process.argv.slice(1);
      mock.module('node:fs', () => ({ ...fs,
        readlinkSync(p, options) {
          if (p === link) { rmSync(link); }
          return readlinkSync(p, options);
        },
      }));
      const { prepareWebOutput } = await import(module);
      prepareWebOutput({ arg: 'dist', path: dist }, { '--plan': { arg: 'vanish.plan', path: link } });
    `, dist, resolve(dir, 'vanish.plan'), resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
    expect(vanishProbe.status, vanishProbe.stderr).toBe(2);
    expect(vanishProbe.stderr).toContain('changed during check');
    expect(readFileSync(resolve(dist, 'app.plan'))).toEqual(planBytes);
    expect(readFileSync(resolve(dist, 'keep.txt'), 'utf8')).toBe('keep-bytes');
    // 4. Hard kill mid-way through cleanup keeps .exact-web-output on disk, leaves no stray sibling, and recovers cleanly (both marked and legacy outputs).
    for (const legacy of [false, true]) {
      const target = resolve(dir, legacy ? 'legacy-kill' : 'marked-kill');
      mkdirSync(target);
      if (legacy) {
        write(target, '.exact-build.json', '{"exactBuild":1}\n');
        writeFileSync(resolve(target, 'app.plan'), planBytes);
      } else {
        write(target, '.exact-web-output', '');
      }
      for (let i = 0; i < 40; i++) write(target, `entry-${i}.txt`, String(i));
      const killed = spawnSync(process.execPath, ['-e', `
        import { mock } from 'bun:test';
        import * as fs from 'node:fs';
        import { basename, resolve } from 'node:path';
        const { existsSync, readdirSync, rmSync } = fs;
        const [dist, module] = process.argv.slice(1);
        let removed = 0;
        mock.module('node:fs', () => ({ ...fs,
          rmSync(target, options) {
            if (target === dist && readdirSync(dist).some(n => n !== '.exact-web-output')) {
              throw new Error('removed output directory while non-marker entries remained');
            }
            if (basename(target) === '.exact-web-output' && existsSync(target) && readdirSync(dist).some(n => n !== '.exact-web-output')) {
              throw new Error('removed ownership marker before remaining entries');
            }
            rmSync(target, options);
            if (++removed === 10) {
              if (process.platform === 'win32') process.exit(137);
              process.kill(process.pid, 'SIGKILL');
            }
          },
        }));
        const { prepareWebOutput } = await import(module);
        prepareWebOutput({ arg: basename(dist), path: dist });
      `, target, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
      if (process.platform === 'win32') expect(killed.status, killed.stderr).toBe(137);
      else expect(killed.signal, killed.stderr).toBe('SIGKILL');
      expect(existsSync(resolve(target, '.exact-web-output'))).toBe(true);
      expect(readdirSync(dir).filter(n => n.startsWith(`${legacy ? 'legacy-kill' : 'marked-kill'}.stage-`))).toEqual([]);
      const recover = spawnSync(process.execPath, ['-e', `
        import { basename } from 'node:path';
        const [dist, module] = process.argv.slice(1);
        const { prepareWebOutput } = await import(module);
        prepareWebOutput({ arg: basename(dist), path: dist });
      `, target, resolve(root, 'scripts/web-build.mjs')], { encoding: 'utf8', timeout: 5000 });
      expect(recover.status, recover.stderr).toBe(0);
      expect(readdirSync(target)).toEqual(['.exact-web-output']);
      expect(readdirSync(dir).filter(n => n.startsWith(`${legacy ? 'legacy-kill' : 'marked-kill'}.stage-`))).toEqual([]);
    }
  } finally { close(); }
}, 120_000);

test('a declarative web roster needs the page ABI and checks the current artifact', async () => {
  const { webModuleTags } = await import('../web-js/module.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'web-module-roster-'));
  const tags = () => webModuleTags(dir, '/', ['map-view'], true);
  try {
    const declarations = "export const abi = 1, roster = { 'map-view': {} };";
    write(dir, 'modules/index.js', declarations);
    expect(await tags()).toEqual([]);
    write(dir, 'modules/index.js', declarations + 'export function create() {} export function setProps() {} export function destroy() {}');
    expect(await tags()).toEqual(['map-view']);
    write(dir, 'modules/table.js', readFileSync(resolve(dir, 'modules/index.js'), 'utf8'));
    write(dir, 'modules/index.js', "export * from './table.js';");
    expect(await tags()).toEqual(['map-view']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('webModuleBackend configures Chrome without sandbox off macOS', async () => {
  const { webModuleBackend } = await import('../web-js/module.mjs');
  expect(webModuleBackend(null, 'darwin')).toBe('webkit');
  expect(webModuleBackend({ executable: '/usr/bin/chrome', unavailable: null }, 'linux')).toEqual({
    type: 'chrome', path: '/usr/bin/chrome', argv: ['--no-sandbox', '--disable-dev-shm-usage'],
  });
  expect(webModuleBackend({ executable: 'C:\\chrome.exe', unavailable: null }, 'win32')).toEqual({
    type: 'chrome', path: 'C:\\chrome.exe', argv: ['--no-sandbox'],
  });
  expect(() => webModuleBackend({ executable: null, unavailable: 'no chrome' }, 'linux')).toThrow('no chrome');
});

need('chrome', chromium().unavailable)('a DOM-dependent roster reads the staged page and its assets in headless Chrome without sandbox', async () => {
  const { webModuleTags } = await import('../web-js/module.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'web-page-roster-chrome-'));
  try {
    write(dir, 'index.html', '<meta name="table" content="./assets/table.json">');
    write(dir, 'assets/table.json', '{"map-view":{}}');
    write(dir, 'modules/index.js', `
      const table = document.querySelector('meta[name=table]').content;
      export const abi = 1, roster = await (await fetch(table)).json();
      export function create() {} export function setProps() {} export function destroy() {}
    `);
    expect(await webModuleTags(dir, '/mounted/', ['map-view'], true, { platform: 'linux' })).toEqual(['map-view']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);

test.skipIf(process.platform !== 'darwin')('a DOM-dependent roster reads the staged page and its assets in system WebKit', async () => {
  const { webModuleTags } = await import('../web-js/module.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'web-page-roster-'));
  try {
    write(dir, 'index.html', '<meta name="table" content="./assets/table.json">');
    write(dir, 'assets/table.json', '{"map-view":{}}');
    write(dir, 'modules/index.js', `
      const table = document.querySelector('meta[name=table]').content;
      export const abi = 1, roster = await (await fetch(table)).json();
      export function create() {} export function setProps() {} export function destroy() {}
    `);
    expect(await webModuleTags(dir, '/mounted/', ['map-view'], true)).toEqual(['map-view']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.each([false, true].flatMap(game => [null, WEB_TOOLCHAIN].map(toolchain => [game, toolchain])))('web receipts include external Cargo inputs (generated game: %s, toolchain: %s)', (game, toolchain) => {
  const dir = mkdtempSync(resolve(root, 'target/web-external-'));
  try {
    const shell = game ? 'app/.shells/web' : 'app/web', up = game ? '../../../' : '../../';
    write(dir, 'Cargo.toml', `[workspace]\nmembers=["${shell}"${game ? ',"app/.shells/gpu"' : ''}]\nresolver="2"\n`);
    write(dir, `${shell}/Cargo.toml`, '[package]\nname="fixture-web"\nversion="0.1.0"\nedition="2021"\n');
    // The app's own text: a picture, log or note beside app.json is no input unless the compiler read it.
    write(dir, `${shell}/src/lib.rs`, `pub const CONTENT: &str = include_str!("../${up}shared/content.contract");\npub const NOTE: &str = include_str!("../${up}app/content.txt");\n`);
    if (game) {
      write(dir, 'app/.shells/gpu/Cargo.toml', '[package]\nname="fixture-gpu"\nversion="0.1.0"\nedition="2021"\n');
      write(dir, 'app/.shells/gpu/src/lib.rs', '');
      write(dir, 'app/logic/src/lib.rs', '');
    }
    write(dir, `${game ? 'app/.shells/gpu' : shell}/build.rs`, `#[path="${up}shared/helper.rs"] mod helper;\nfn main() { helper::watch(); }\n`);
    const paths = [write(dir, 'shared/content.contract', 'original'),
      write(dir, 'shared/helper.rs', `pub fn watch() { println!("cargo:rerun-if-changed=${up}shared/config.json"); }\n`),
      write(dir, 'shared/config.json', '{}'), write(dir, 'app/content.txt', 'original')];
    const built = spawnSync('cargo', [...toolchain ? [`+${toolchain}`] : [], 'build', '--offline', '--target-dir', resolve(dir, 'target')], { cwd: dir, encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const metadata = JSON.parse(spawnSync('cargo', ['metadata', '--offline', '--format-version', '1'], { cwd: dir, encoding: 'utf8' }).stdout);
    const app = { dir: resolve(dir, 'app'), target: resolve(dir, 'target'), workspace: dir, manifest: game ? { game: {} } : {},
      crate: kind => `fixture-${kind}`, prepare: () => metadata };
    const inputRoots = webSourceRoots(app, false), inputs = webInputDigests(app, false, inputRoots);
    const dist = resolve(dir, 'dist');
    write(dist, '.exact-build.json', JSON.stringify({ inputs, inputRoots, inputsAt: Date.now() }));
    for (const path of paths) {
      const shown = game ? path : relative(root, path), before = readFileSync(path);
      expect(inputs[shown], shown).toBeString();
      expect(webChanges(dist, app).all).toEqual([]);
      const side = path.startsWith(app.dir + '/') ? 'app' : 'shared';
      writeFileSync(path, 'changed');
      expect(webChanges(dist, app)[side]).toContain(shown);
      rmSync(path);
      expect(webChanges(dist, app)[side]).toContain(shown);
      writeFileSync(path, before);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000); // Each case builds its fixture with Cargo, cold.

test('web input scans exclude whole Cargo targets without hiding their siblings', () => {
  const dir = resolve(root, 'tests'), target = resolve(dir, 'demo'), file = resolve(dir, 'test.rs');
  const roots = [dir, { file }];
  const { active, skipTarget } = partitionWebRoots([...roots, { exclude: target }, { exclude: file }]);
  expect(active).toEqual(roots);
  expect(skipTarget(target)).toBe(true);
  expect(skipTarget(resolve(target, 'src/lib.rs'))).toBe(true);
  expect(skipTarget(file)).toBe(true);
  expect(skipTarget(dir)).toBe(false);
  expect(skipTarget(resolve(dir, 'demo2/main.rs'))).toBe(false);
  expect(skipTarget(resolve(dir, 'DEMO/main.rs'))).toBe(process.platform === 'win32');
  const upper = resolve(dir, 'Übung'), lower = resolve(dir, 'übung/lib.rs');
  expect(partitionWebRoots([{ exclude: upper }]).skipTarget(lower)).toBe(within(upper, lower));
});

test('web source discovery follows added, rewritten and removed Cargo records', () => {
  const dir = mkdtempSync(resolve(root, 'target/web-dep-inputs-'));
  const target = resolve(dir, 'target'), app = { dir, target, manifest: {} };
  const sourceNames = ['old', 'new', 'added', 'nested', 'removed', 'dropped', 'before', 'change', 'watch', 'ignored'];
  const unit = hash => `debug/build/exact-web-js/${hash.repeat(16)}`;
  const cross = 'wasm32-unknown-unknown/web';
  const dep = (subdir, source, file = 'exact_web_js.d') => write(dir, `target/${subdir}/${file}`,
    `exact_web_js: host/web-js/src/main.rs ${relative(root, resolve(dir, `${source}.rs`)).replaceAll(' ', '\\ ')}\n`);
  const inputs = () => webSourceRoots(app, false).map(entry => entry.file).filter(file => file?.startsWith(dir) && file.endsWith('.rs'));
  try {
    // A stamp is kept only once it is two seconds old: with the clock ahead, the first call keeps what it reads.
    const now = Date.now();
    setSystemTime(new Date(now + 5000));
    const sources = Object.fromEntries(sourceNames.map(name => [name, write(dir, `${name}.rs`, '')]));
    write(dir, 'target/debug/.cargo-lock', '');
    write(dir, `target/${cross}/.cargo-build-lock`, '');
    dep(`${unit('a')}/out`, 'old');
    dep(`${unit('b')}/out`, 'removed');
    const dropped = dep('debug', 'dropped', 'exact-web-js.d');
    const retimed = dep(`${unit('c')}/out`, 'before');
    mkdirSync(resolve(target, unit('d'), 'out'), { recursive: true });
    write(dir, `target/${unit('e')}/run/stdout`, `cargo:rerun-if-changed=${sources.watch}\n`);
    const obsolete = 'debug/build/exact-web-js-0123456789abcdef';
    write(dir, `target/${obsolete}/output`, `cargo:rerun-if-changed=${sources.ignored}\n`);
    for (const subdir of ['debug/deps', 'debug/.fingerprint', obsolete, `${unit('e')}/out`]) dep(subdir, 'ignored');
    // Use a whole-second mtime so that utimes can restore it exactly.
    const second = Math.ceil(now / 1000);
    utimesSync(retimed, second, second);
    const { mtimeMs, size } = statSync(retimed);
    expect(new Set(inputs())).toEqual(new Set([sources.old, sources.removed, sources.dropped, sources.before, sources.watch]));

    dep(`${unit('d')}/out`, 'added');
    dep(`${unit('a')}/out`, 'new');
    dep(cross, 'nested', 'exact-web-js.d');
    dep(`${unit('c')}/out`, 'change');
    utimesSync(retimed, mtimeMs / 1000, mtimeMs / 1000);
    expect(statSync(retimed)).toMatchObject({ mtimeMs, size });
    // Only directories below the fixture's target change, so its own listing is the kept one.
    rmSync(resolve(target, unit('b')), { recursive: true });
    rmSync(dropped);
    const updated = inputs();
    for (const name of ['added', 'new', 'nested', 'change', 'watch']) expect(updated, name).toContain(sources[name]);
    for (const name of ['old', 'removed', 'dropped', 'before', 'ignored']) expect(updated, name).not.toContain(sources[name]);
  } finally { setSystemTime(); rmSync(dir, { recursive: true, force: true }); }
});

test('a relocated warm proof refreshes roots and digests together', async () => {
  const dir = mkdtempSync(resolve(root, 'target/web-relocated-'));
  const original = resolve(dir, 'original'), snapshot = resolve(dir, 'snapshot'), dist = resolve(snapshot, 'dist');
  try {
    const manifest = { game: {} };
    write(original, 'logic/src/lib.rs', 'source');
    write(original, '.shells/.cargo/config.toml', '[build]\n');
    const app = { dir: original, manifest };
    const inputRoots = [...webSourceRoots(app, false), { file: resolve(original, '.shells/.cargo/config') }];
    write(original, 'dist/.exact-build.json', JSON.stringify({ inputs: webInputDigests(app, false, inputRoots), inputRoots }));
    cpSync(original, snapshot, { recursive: true });
    // Exercise the same relocation step the warm-build branch of the proof runs.
    const source = readFileSync(resolve(root, 'game/proof.mjs'), 'utf8');
    const from = source.indexOf("        const marker = resolve(dist, '.exact-build.json');");
    const to = source.indexOf('\n        return;', from);
    const { publicFileCards } = await import('./serve.mjs');
    const { closeFilesystemReader } = await import('../../scripts/filesystem.mjs');
    const bindings = { resolve, dist, readFileSync, writeFileSync, webInputDigests, webSourceRoots, appInfo: { dir: snapshot, manifest }, publicFileCards, closeFilesystemReader };
    await new (async function () {}).constructor(...Object.keys(bindings), source.slice(from, to))(...Object.values(bindings));
    rmSync(original, { recursive: true });
    expect(webChanges(dist, bindings.appInfo).all).toEqual([]);
    write(snapshot, 'logic/src/lib.rs', 'changed');
    expect(webChanges(dist, bindings.appInfo).app).toContain(resolve(snapshot, 'logic/src/lib.rs'));
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

// Whether a leaf is built and fresh is the test's to say, not the checkout's: a markdown leaf another command
// built would otherwise excuse the toolchain this asks for.
test.each(['rust', 'markdown', 'markdown-taken', 'motion', 'editor', 'flow', 'plain', 'gpu', 'gpu-ready', 'gpu-broken'])('JS prerequisites follow the %s artifacts', mode => {
  const dir = mkdtempSync(resolve(root, 'target/web-prerequisites-'));
  try {
    write(dir, 'app.json', JSON.stringify({ app: { id: 'com.exact.fixture', name: 'Fixture' }, name: 'fixture', rust: mode === 'rust' ? { module: { package: 'fixture-data' } } : false }));
    write(dir, 'app.contract', 'component App\n  text "ready"\n');
    if (mode.startsWith('gpu')) write(dir, 'gpu/src/lib.rs', '');
    const script = `
      import { mock } from 'bun:test';
      import { mkdirSync, writeFileSync } from 'node:fs';
      import { resolve } from 'node:path';
      import * as processes from 'node:child_process';
      const appPath = ${JSON.stringify(resolve(root, 'scripts/app.mjs'))};
      const actual = await import(appPath);
      mock.module(appPath, () => ({ ...actual,
        resolveApp: () => ({ hasGpu: true, manifest: {}, crate: kind => 'fixture-' + kind, target: ${JSON.stringify(resolve(dir, 'target'))} }),
        webToolchainEnv() { throw new Error('missing test rust-src'); } }));
      mock.module('node:child_process', () => ({ ...processes, spawnSync(command, args, options) {
        if (command === 'wasm-bindgen') return ${JSON.stringify(mode)} === 'gpu-ready' ? { status: 0 }
          : { status: ${mode === 'gpu-broken' ? 1 : 'null'}, error: { code: 'ENOENT' } };
        if (args.includes('js')) {
          const gen = args[args.indexOf('-o') + 1]; mkdirSync(gen, { recursive: true });
          writeFileSync(resolve(gen, 'app.js'), 'export const sources={};export const wait=0;');
          if (${JSON.stringify(mode)} !== 'plain' && ${JSON.stringify(mode)} !== 'rust') writeFileSync(resolve(gen, ${JSON.stringify(mode.replace('-taken', '') + '.flag')}), '');
          return { status: 0 };
        }
        return processes.spawnSync(command, args, options);
      } }));
      const modulePath = ${JSON.stringify(resolve(root, 'host/web-js/module.mjs'))};
      const modules = await import(modulePath);
      mock.module(modulePath, () => ({ ...modules, webCompiler() { return { cmd: 'fixture-compiler', pre: [], done() {} }; },
        leafTaken: () => ${JSON.stringify(mode.endsWith('-taken'))} }));
      process.argv = [process.execPath, ${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))}, 'fixture', '--prerequisites', '--out', ${JSON.stringify(resolve(dir, 'out'))}];
      await import(${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))});
    `;
    const checked = spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 30000, env: { ...process.env, EXACT_APP_DIR: dir } });
    if (['plain', 'gpu-ready', 'markdown-taken'].includes(mode)) expect(checked.status, checked.stderr).toBe(0);
    else { expect(checked.status).not.toBe(0); expect(checked.stderr).toContain(mode.startsWith('gpu') ? 'wasm-bindgen' : 'missing test rust-src'); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test.each(['ready', 'missing', 'broken'])('a clean game prepares its workspace before checking prerequisites (%s GPU tools)', tools => {
  const dir = mkdtempSync(resolve(root, 'target/web-game-order-'));
  const script = `
    import { mock } from 'bun:test';
    import * as processes from 'node:child_process';
    import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
    import { resolve } from 'node:path';
    import assert from 'node:assert/strict';
    const appPath = ${JSON.stringify(resolve(root, 'scripts/app.mjs'))};
    const actual = await import(appPath), run = processes.spawnSync, dir = ${JSON.stringify(dir)}, shells = resolve(dir, '.shells'), calls = [];
    assert.ok(!existsSync(shells));
    mock.module(appPath, () => ({ ...actual, resolveApp: () => ({ name: 'fixture', dir, target: resolve(dir, 'target'),
      manifest: { game: {} }, hasGpu: true, workspace: shells, crate: kind => 'fixture-' + kind,
      prepare() {
        calls.push('prepare'); mkdirSync(shells);
        return { workspace_root: shells,
          packages: ['web', 'gpu'].map(id => ({ id, name: 'fixture-' + id, manifest_path: resolve(shells, id, 'Cargo.toml') })),
          resolve: { nodes: ['web', 'gpu'].map(id => ({ id, deps: [] })) } };
      },
    }), webToolchainEnv(env) { assert.ok(existsSync(shells)); calls.push('toolchain'); return env; } }));
    mock.module('node:child_process', () => ({ ...processes, spawnSync(command, args, options) {
      if (command === 'wasm-bindgen') {
        assert.ok(existsSync(shells)); calls.push('wasm-bindgen');
        return { status: ${tools === 'ready' ? 0 : tools === 'broken' ? 1 : 'null'}, error: ${tools === 'missing' ? "{code:'ENOENT'}" : 'null'} };
      }
      if (command === 'cargo') {
        assert.ok(existsSync(shells), 'Cargo ran before the game workspace existed');
        assert.equal(args[0], 'metadata'); calls.push('metadata');
      }
      return run(command, args, options);
    } }));
    process.argv = [process.execPath, ${JSON.stringify(resolve(root, 'host/web/build.mjs'))}, 'fixture', '--check'];
    await import(${JSON.stringify(resolve(root, 'host/web/build.mjs'))});
    assert.deepEqual(calls, ['prepare', 'metadata', 'toolchain', 'wasm-bindgen']);
    assert.ok(!existsSync(resolve(dir, 'target/web-dist')));
    writeFileSync(resolve(dir, 'checked'), 'ready');
  `;
  try {
    const checked = spawnSync(process.execPath, ['-e', script], { encoding: 'utf8', timeout: 30_000 });
    if (tools === 'ready') {
      expect(checked.status, checked.stderr).toBe(0);
      expect(checked.stdout).toMatch(/web build prerequisites ready/);
      expect(existsSync(resolve(dir, 'checked'))).toBe(true);
    } else {
      expect(checked.status).not.toBe(0);
      expect(checked.stderr).toMatch(/wasm-bindgen unavailable/);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// The dev loop watches the directory roots (LLP 1153.003 D1.6).
test('web freshness follows data, render and GPU dependencies outside the app, and no crate that only depends on the data crate', () => {
  const dir = mkdtempSync(resolve(root, 'target/web-closure-')), appDir = resolve(dir, 'app');
  const write = (path, text) => { mkdirSync(dirname(resolve(dir, path)), { recursive: true }); writeFileSync(resolve(dir, path), text); };
  // Each crate's directory, its package and the directory of the crate it depends on. `app/module` stands for the
  // wrapper a build generates around the data crate: a build output that nothing the build names depends on.
  const crates = [['app/web', 'fixture-web'], ['app/linux', 'fixture-linux', 'render-input'], ['app/gpu', 'fixture-gpu', 'gpu-input'],
    ['app/gpu-addon', 'fixture-gpu-addon', 'addon-input'], ['app/data', 'fixture-data', 'data-input'], ['app/module', 'fixture-module', 'app/data'],
    ...['render-input', 'gpu-input', 'addon-input', 'data-input'].map(name => [name, name])];
  const packages = new Map(crates.map(([at, name]) => [at, name]));
  try {
    write('Cargo.toml', `[workspace]\nresolver="2"\nmembers=${JSON.stringify(crates.map(([at]) => at))}\n`);
    for (const [at, name, needs] of crates) {
      write(`${at}/Cargo.toml`, `[package]\nname="${name}"\nversion="0.1.0"\nedition="2021"\n` +
        (needs ? `[dependencies]\n${packages.get(needs)}={path=${JSON.stringify(resolve(dir, needs))}}\n` : ''));
      write(`${at}/src/lib.rs`, 'pub fn source() {}\n');
    }
    write('app/linux/src/bin/fixture-render.rs', 'fn main() {}\n');
    const metadata = spawnSync('cargo', ['metadata', '--offline', '--format-version', '1'], { cwd: dir, encoding: 'utf8' });
    expect(metadata.status).toBe(0);
    const manifest = { rust: { data: { crate: 'fixture-data', type: 'fixture_data::Data' } }, gpu: { modules: { addon: ['addon'] } } };
    const app = { dir: appDir, workspace: dir, manifest, crate: kind => `fixture-${kind}` };
    const dist = resolve(dir, 'dist'); mkdirSync(dist);
    for (const js of [true, false]) {
      const inputRoots = webSourceRoots(app, js), inputs = webInputDigests(app, js, inputRoots);
      const watched = inputRoots.filter(root => typeof root === 'string');
      expect(watched).toContain(resolve(dir, 'data-input'));
      expect(watched).not.toContain(resolve(appDir, 'module'));
      write('dist/.exact-build.json', JSON.stringify({ target: js ? 'js' : 'wasm', inputs, inputRoots, inputsAt: Date.now() }));
      const drive = { ...app, get workspace() { throw new Error('a drive queried Cargo'); } };
      expect(inputs['host/web-js/src/main.rs']).toBeString();
      expect(webChanges(dist, drive).all).toEqual([]);
      for (const crate of ['render-input', 'gpu-input', 'addon-input', 'data-input']) {
        const path = resolve(dir, crate, 'src/lib.rs');
        const shown = path.slice(root.length + 1);
        expect(inputs[shown]).toBeString();
        writeFileSync(path, 'pub fn changed() {}\n');
        expect(webChanges(dist, drive).shared).toContain(shown);
        writeFileSync(path, 'pub fn source() {}\n');
        expect(webChanges(dist, drive).all).toEqual([]);
        rmSync(path);
        expect(webChanges(dist, drive).shared).toContain(shown);
        writeFileSync(path, 'pub fn source() {}\n');
      }
      const entry = resolve(appDir, 'linux/src/bin/fixture-render.rs');
      writeFileSync(entry, 'fn main() { panic!(); }\n');
      expect(webChanges(dist, drive).app).toContain(entry.slice(root.length + 1));
      writeFileSync(entry, 'fn main() {}\n');
      write('dist/.exact-build.json', JSON.stringify({ target: js ? 'js' : 'wasm', inputs, inputsAt: Date.now() }));
      expect(webChanges(dist, drive).all).toEqual([resolve(dir, 'dist/.exact-build.json').slice(root.length + 1)]);
      write('render-input/src/lib.rs', 'pub fn changed() {}\n');
      expect(webChanges(dist, drive).all).toEqual([resolve(dir, 'dist/.exact-build.json').slice(root.length + 1)]);
      write('render-input/src/lib.rs', 'pub fn source() {}\n');
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

test('a web marker without digests checks backend selection by time', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'web-marker-time-')), dist = resolve(dir, 'dist');
  const marker = resolve(dist, '.exact-build.json'), selection = resolve(dir, '.exact/backend-origin');
  // After every shared source was last written: those are checked by time too.
  const now = Date.now(), app = { dir, manifest: {} }, before = new Date(now + 30_000), built = new Date(now + 60_000), after = new Date(now + 90_000);
  try {
    mkdirSync(dist); mkdirSync(resolve(dir, '.exact'));
    writeFileSync(marker, JSON.stringify({ target: 'js' })); utimesSync(marker, built, built);
    expect(webChanges(dist, app).all).toEqual([]);
    writeFileSync(selection, 'http://127.0.0.1:4412'); utimesSync(selection, before, before);
    expect(webChanges(dist, app).all).toEqual([]);
    utimesSync(selection, after, after);
    expect(webChanges(dist, app).app).toEqual([selection]);
    rmSync(selection);
    expect(webChanges(dist, app).all).toEqual([]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 60_000);

test('a web marker without roots checks the shared runtime by time, as the dev loop writes it', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'web-dev-marker-')), dist = resolve(dir, 'dist'), marker = resolve(dist, '.exact-build.json');
  try {
    mkdirSync(dist);
    writeFileSync(marker, JSON.stringify({ exactBuild: 1, target: 'js' }));
    const later = new Date(Date.now() + 60_000); utimesSync(marker, later, later);
    expect(webChanges(dist, { dir, manifest: {} }).all).toEqual([]);
    // Built before the runtime's sources were last written: host/web-js/rt.js changed since.
    utimesSync(marker, new Date(10_000), new Date(10_000));
    expect(webChanges(dist, { dir, manifest: {} }).shared).toContain('host/web-js/rt.js');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// expo/exact#415: what a build writes under the app is no source of it, wherever Cargo's target directory is, so a
// build's receipt and `serve` list the same sources before and after it.
test('the sources a receipt lists leave out the build output, dependencies and Cargo\'s target directory', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'web-sources-')), out = resolve(dir, 'dist'), was = process.env.CARGO_TARGET_DIR;
  try {
    write(dir, 'app.contract', 'component App\n  view\n    text "a"\n');
    write(dir, 'assets/a.txt', 'a');
    process.env.CARGO_TARGET_DIR = resolve(dir, 'build');
    const before = appSources(dir, out);
    for (const file of ['build/web-js-dev-stage/0123/app.js', 'target/debug/x', 'node_modules/p/index.js', 'dist/index.html', 'dist.gen/x/app.js', 'app.contract.d.ts', '.exact/x'])
      write(dir, file, 'x');
    expect(appSources(dir, out).digest).toBe(before.digest);
    // The app named through a link, and the output by its real path (as `web-build --out` names it): the same files.
    const link = `${dir}-link`;
    symlinkSync(dir, link);
    try { expect(appSources(link, resolve(realpathSync(dir), 'dist')).digest).toBe(before.digest); } finally { rmSync(link, { force: true }); }
    write(dir, 'assets/b.txt', 'b');
    const added = appSources(dir, out).digest;
    rmSync(resolve(dir, 'assets/a.txt'));
    expect([added === before.digest, appSources(dir, out).digest === added]).toEqual([false, false]);
  } finally {
    if (was === undefined) delete process.env.CARGO_TARGET_DIR; else process.env.CARGO_TARGET_DIR = was;
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a wasm build's app.version.json carries the bake's version and whether its trust is production", () => {
  expect(JSON.parse(versionFile({ version: '2.3.4', buildNumber: '56', trust: 'production', seq: 0 }))).toEqual({ version: '2.3.4', buildNumber: '56', production: true });
  expect(JSON.parse(versionFile({ version: '', buildNumber: '', trust: 'development' }))).toEqual({ version: '', buildNumber: '', production: false });
  expect(versionFile({ version: '1', buildNumber: '1', trust: 'development' }).endsWith('}\n')).toBe(true);
});

// expo/exact#812: a dev-only bin in a dependency crate (and another build's dep-info for it)
// is not an input of the web build.
test('web freshness ignores dev-only bins and foreign dep-info in GPU dependencies', () => {
  const dir = mkdtempSync(resolve(root, 'target/web-devbin-')), appDir = resolve(dir, 'app');
  const put = (path, text) => { mkdirSync(dirname(resolve(dir, path)), { recursive: true }); writeFileSync(resolve(dir, path), text); };
  try {
    put('Cargo.toml', '[workspace]\nresolver="2"\nmembers=["app/web","app/gpu","physics"]\n');
    put('app/web/Cargo.toml', '[package]\nname="devbin-web"\nversion="0.1.0"\nedition="2021"\n');
    put('app/web/src/lib.rs', 'pub fn web() {}\n');
    put('app/gpu/Cargo.toml', '[package]\nname="devbin-gpu"\nversion="0.1.0"\nedition="2021"\n[dependencies]\nphysics={path="../../physics"}\n[[bin]]\nname="gallery-trace"\npath="src/bin/gallery-trace.rs"\n');
    put('app/gpu/src/lib.rs', 'pub fn gpu() { physics::step(); }\n');
    put('app/gpu/src/bin/gallery-trace.rs', 'fn main() {}\n');
    put('physics/Cargo.toml', '[package]\nname="physics"\nversion="0.1.0"\nedition="2021"\n[features]\ntrace=[]\n[[bin]]\nname="trace"\npath="src/bin/trace.rs"\nrequired-features=["trace"]\n');
    put('physics/src/lib.rs', 'pub fn step() {}\n');
    put('physics/src/bin/trace.rs', 'fn main() {}\n');
    put('physics/src/bin/extra.rs', 'pub fn extra() {}\n');
    // Simulate a prior native build of `trace` leaving dep-info in target/debug.
    put('target/debug/.cargo-lock', '');
    put('target/debug/trace.d', `target/debug/trace: ${resolve(dir, 'physics/src/bin/trace.rs')} ${resolve(dir, 'physics/src/bin/extra.rs')}\n`);
    const meta = spawnSync('cargo', ['metadata', '--offline', '--format-version', '1'], { cwd: dir, encoding: 'utf8' });
    expect(meta.status).toBe(0);
    const app = { dir: appDir, workspace: dir, target: resolve(dir, 'target'), manifest: {}, crate: kind => `devbin-${kind}` };
    const dist = resolve(dir, 'dist'); mkdirSync(dist);
    const inputRoots = webSourceRoots(app, false), inputs = webInputDigests(app, false, inputRoots);
    put('dist/.exact-build.json', JSON.stringify({ target: 'wasm', inputs, inputRoots, inputsAt: Date.now() }));
    const traceShown = resolve(dir, 'physics/src/bin/trace.rs').slice(root.length + 1);
    const galleryShown = resolve(dir, 'app/gpu/src/bin/gallery-trace.rs').slice(root.length + 1);
    const libShown = resolve(dir, 'physics/src/lib.rs').slice(root.length + 1);
    expect(inputs[traceShown]).toBeUndefined();
    expect(inputs[galleryShown]).toBeUndefined();
    expect(inputs[libShown]).toBeString();
    const drive = { ...app, get workspace() { throw new Error('a drive queried Cargo'); } };
    writeFileSync(resolve(dir, 'physics/src/bin/trace.rs'), 'fn main() { println!("edit"); }\n');
    writeFileSync(resolve(dir, 'app/gpu/src/bin/gallery-trace.rs'), 'fn main() { println!("edit"); }\n');
    expect(webChanges(dist, drive).all).toEqual([]);
    writeFileSync(resolve(dir, 'physics/src/lib.rs'), 'pub fn step() { let _ = 1; }\n');
    expect(webChanges(dist, drive).shared).toContain(libShown);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

// #3531: the root's map read by every route that could confuse a name: the app opened through a directory link whose
// parent has a node_modules of its own, a linked package whose card.contract has the app's own card's home, two packages
// named `cards`, a package.json inside a package, and a design file outside the app.
function siteMapFixture(dir) {
  const real = resolve(dir, 'real'), linked = resolve(dir, 'linked'), ext = resolve(dir, 'ext'), app = resolve(real, 'app');
  const pkg = (at, name, files, extra = {}) => {
    write(at, 'package.json', JSON.stringify({ name, version: '1.0.0', ...extra }));
    for (const [file, text] of Object.entries(files)) write(at, file, text);
  };
  const card = 'component Card\n  view\n    column opacity=0.5\n      text "same"\n';
  write(dir, 'shared/theme.forma', 'forma t\n\ntheme\n  ink = #111111\n');
  write(app, 'app.json', JSON.stringify({ name: 'Portable', app: { id: 'com.example.portable', name: 'Portable' }, forma: '../../shared/theme.forma' }));
  write(app, 'widgets/card.contract', card);
  write(app, 'marker/card.contract', 'component Marker\n  view\n    text "marker"\n');
  pkg(resolve(ext, 'widgets'), 'widgets', { 'card.contract': card }, { exports: { './card.contract': './card.contract' } });
  pkg(resolve(ext, 'ui'), 'ui', { 'dist/card.contract': 'component UiCard\n  view\n    text "ui"\n' }, { exports: { '.': './dist/card.contract' } });
  write(ext, 'ui/dist/package.json', JSON.stringify({ name: 'ui-dist', version: '1.0.0' }));
  pkg(resolve(ext, 'outer'), 'outer', { 'lib/index.contract': 'use SubCard from "cards"\ncomponent Outer\n  view\n    SubCard()\n' }, { exports: { '.': './lib/index.contract' } });
  for (const at of ['lib/node_modules/cards', 'node_modules/cards']) pkg(resolve(ext, 'outer', at), 'cards', { 'index.contract': 'component SubCard\n  view\n    text "nested"\n' });
  pkg(resolve(real, 'node_modules/cards'), 'cards', { 'index.contract': 'component HoistedCard\n  view\n    text "real"\n' });
  pkg(resolve(linked, 'node_modules/cards'), 'cards', { 'index.contract': 'component HoistedCard\n  view\n    text "link-copy"\n' });
  mkdirSync(resolve(app, 'node_modules'));
  for (const name of ['widgets', 'ui', 'outer']) symlinkSync(resolve(ext, name), resolve(app, 'node_modules', name), 'junction');
  symlinkSync(app, resolve(linked, 'app'), 'junction');
  write(app, 'app.contract', [
    'use Card as AppCard from "./widgets/card.contract"',
    'use Card as PkgCard from "widgets/card.contract"',
    'use UiCard from "ui"',
    'use Outer from "outer"',
    'use HoistedCard from "cards"',
    'use Marker from "./marker/card.contract"',
    'component App',
    '  view',
    '    column background-color="ink"',
    ...['AppCard', 'PkgCard', 'UiCard', 'Outer', 'HoistedCard', 'Marker'].map(name => `      ${name}()`),
  ].join('\n') + '\n');
  return { linkApp: resolve(linked, 'app'), dist: resolve(dir, 'dist') };
}

test("a development JS build's root map names its sources the same from any directory, and .gen keeps the compiler's paths", async () => {
  const dirs = [0, 1].map(() => mkdtempSync(resolve(tmpdir(), 'web-site-map-'))), built = [];
  try {
    // One build at a time: a failure ends the test with no build still writing into a directory `finally` removes.
    for (const dir of dirs) {
      const { linkApp, dist } = siteMapFixture(dir);
      const build = Bun.spawn([process.execPath, resolve(root, 'host/web/build.mjs'), '--render', 'js', '--json'], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: linkApp, EXACT_WEB_DIST: dist }, stdout: 'pipe', stderr: 'pipe',
      });
      const [status, out, err] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
      expect(status, out + err).toBe(0);
      built.push({ site: readFileSync(resolve(dist, 'app.plan.map.json'), 'utf8'), compiled: JSON.parse(readFileSync(resolve(dist, '.gen/app.plan.map.json'), 'utf8')) });
    }
    expect(built[1].site).toBe(built[0].site);
    // Each place as JSON spells it, so a Windows path's backslashes match. A temporary directory's unique name stands
    // for every spelling of its path: real, through a link, or Windows's `\\?\` form.
    for (const place of [...dirs.map(dir => basename(dir)), root, realpathSync(root)]) expect(built[0].site).not.toContain(JSON.stringify(place).slice(1, -1));
    expect(JSON.parse(built[0].site).sources.map(s => s.file)).toEqual(['app.contract', 'widgets/card.contract', 'widgets/card.contract (2)',
      'ui-dist/card.contract', 'outer/lib/index.contract', 'cards/index.contract', 'cards/index.contract (2)', 'marker/card.contract', 'theme.forma']);
    built.forEach(({ compiled }, i) => expect(compiled.sources.map(s => s.file).filter(file => !isAbsolute(file) || !file.includes(basename(dirs[i])))).toEqual([]));
  } finally { for (const dir of dirs) rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

function contractBinary() {
  const build = spawnSync('cargo', ['build', '-p', 'contract', '--bin', 'contract', '--message-format=json-render-diagnostics'], { cwd: root, encoding: 'utf8', maxBuffer: 64 << 20 });
  expect(build.status, build.stderr).toBe(0);
  const artifact = build.stdout.trim().split('\n').filter(Boolean).map(line => JSON.parse(line)).find(row =>
    row.reason === 'compiler-artifact' && row.target?.name === 'contract' && row.executable && !row.profile?.test);
  expect(artifact, 'Cargo should report the contract binary').toBeDefined();
  return artifact.executable;
}

test('the dev web-plan check approves a widget plan only at its own kind\'s name', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'web-plan-names-'));
  try {
    write(dir, 'app.json', JSON.stringify({ name: 'Cards', app: { id: 'com.example.cards', name: 'Cards' },
      widgets: [{ kind: 'card', families: ['systemSmall'], component: 'Card', props: 'Props', refresh: 'refreshCard', preview: { title: 'Hi' } }] }));
    write(dir, 'app.contract', 'shape Props\n  title: string\ncomponent App\n  view\n    text "ok"\ncomponent Card\n  props\n    title: string\n  view\n    text title\n');
    const r = spawnSync(contractBinary(), ['build', 'app.contract', '--entry', 'card', '-o', 'card.plan'], { cwd: dir, env: toolEnv(), encoding: 'utf8' });
    expect(r.status, r.stderr).toBe(0);
    const card = readFileSync(resolve(dir, 'card.plan'));
    // An approval is of those bytes at that path: a widget's plan decodes only under its own kind's name.
    expect(() => checkWebPlanBuffers([['plans/card.plan', card]])).not.toThrow();
    expect(() => checkWebPlanBuffers([['plans/other.plan', card]])).toThrow(/other\.plan: WrongEntry/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

test('production JS build stages and validates entry plans against TOCTOU and symlinks, verifies envelope digests, dev web-plan check refuses listed buffers, and --bake skips browser rendering', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'web-listed-entries-'));
  try {
    const app = resolve(dir, 'app'), bake = resolve(dir, 'bake'), dist = resolve(dir, 'dist');
    const pkg = resolve(app, 'node_modules/@scratch/listed');
    mkdirSync(pkg, { recursive: true });
    write(pkg, 'package.json', JSON.stringify({ name: '@scratch/listed', version: '1.0.0', exports: { '.': './exact.json' } }));
    write(pkg, 'exact.json', JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin: { input: ['window'] } }] }));
    write(app, 'app.json', JSON.stringify({
      name: 'Entries', app: { id: 'com.example.entries', name: 'Entries' },
      watch: { source: 'watch.contract', component: 'Watch' },
    }));
    write(app, 'app.contract', 'component App\n  view\n    text "ok"\n');
    write(app, 'watch.contract', 'use peek from "@scratch/listed"\ncomponent Watch\n  resource r = peek() as shape string\n  view\n    text r\n');
    write(app, 'plain-watch.contract', 'component Watch\n  view\n    text "watch"\n');
    const compiler = contractBinary();
    const compile = (src, out) => {
      const r = spawnSync(compiler, ['build', src, '-o', out], { cwd: app, env: toolEnv(), encoding: 'utf8' });
      expect(r.status, r.stderr).toBe(0);
    };
    const appMeta = { id: 'com.example.entries', displayName: 'Entries' };
    const sealBake = (extra = {}) => {
      const sealed = sealEnvelope({ ...webEnvelope(appMeta, readFileSync(resolve(bake, 'app.plan')), assetCards(captureAssets(bake))), ...extra });
      writeFileSync(resolve(bake, 'exact.json'), sealed.bytes);
      if (sealed.index) writeFileSync(resolve(bake, 'assets.json'), sealed.index);
      return sealed;
    };
    const runProd = (outDir = dist) => spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), app, '--plan', resolve(bake, 'app.plan'), '--out', outDir, '--production', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });

    mkdirSync(resolve(bake, 'plans'), { recursive: true });
    write(bake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n');
    compile(resolve(app, 'app.contract'), resolve(bake, 'app.plan'));
    compile(resolve(app, 'watch.contract'), resolve(bake, 'plans/watch.plan'));
    const plainBytes = readFileSync(resolve(bake, 'app.plan'));
    const listedWatch = readFileSync(resolve(bake, 'plans/watch.plan'));

    // Production JS build refuses a listed entry plan beside a plain app.plan without publishing index.html or plans/.
    const refused = runProd();
    expect(refused.status).toBe(1);
    expect(refused.stderr).toContain('[web-listed-input]');
    expect(existsSync(resolve(dist, 'plans/watch.plan'))).toBe(false);
    expect(existsSync(resolve(dist, 'index.html'))).toBe(false);

    // checkWebPlanBuffers (used by dev.mjs captureGeneration) refuses listed buffers and approves plain ones.
    expect(() => checkWebPlanBuffers([['app.plan', plainBytes], ['plans/watch.plan', listedWatch]])).toThrow(/\[web-listed-input\]/);

    // Symlink inside plans/ or activities/ (or dangling activities symlink) is refused without publishing.
    compile(resolve(app, 'plain-watch.contract'), resolve(bake, 'plans/watch.plan'));
    const plainWatch = readFileSync(resolve(bake, 'plans/watch.plan'));
    expect(() => checkWebPlanBuffers([['app.plan', plainBytes], ['plans/watch.plan', plainWatch]])).not.toThrow();
    if (process.platform !== 'win32') {
      const outside = write(dir, 'outside-secret.txt', 'secret');
      symlinkSync(outside, resolve(bake, 'plans/leak.plan'));
      const symPlan = runProd(resolve(dir, 'dist-sym1'));
      expect(symPlan.status).toBe(1);
      expect(existsSync(resolve(dir, 'dist-sym1/plans/leak.plan'))).toBe(false);
      expect(existsSync(resolve(dir, 'dist-sym1/index.html'))).toBe(false);
      rmSync(resolve(bake, 'plans/leak.plan'));

      mkdirSync(resolve(bake, 'activities'), { recursive: true });
      symlinkSync(outside, resolve(bake, 'activities/leak.json'));
      const symAct = runProd(resolve(dir, 'dist-sym2'));
      expect(symAct.status).toBe(1);
      expect(existsSync(resolve(dir, 'dist-sym2/activities/leak.json'))).toBe(false);
      rmSync(resolve(bake, 'activities'), { recursive: true, force: true });

      symlinkSync(resolve(dir, 'missing-target'), resolve(bake, 'activities'));
      const symDangling = runProd(resolve(dir, 'dist-sym3'));
      expect(symDangling.status).toBe(1);
      expect(existsSync(resolve(dir, 'dist-sym3/index.html'))).toBe(false);
      rmSync(resolve(bake, 'activities'));
    }

    // Mismatched exact.json or assets.json is refused before publishing.
    const plainSealed = sealBake();
    const altContract = write(app, 'alt.contract', 'component App\n  view\n    text "alt"\n');
    const altPlanPath = resolve(dir, 'alt.plan');
    compile(altContract, altPlanPath);
    const altBytes = readFileSync(altPlanPath);
    const altSealed = sealEnvelope(webEnvelope(appMeta, altBytes, assetCards(captureAssets(bake))));
    writeFileSync(resolve(bake, 'exact.json'), altSealed.bytes);
    const badEnv = runProd(resolve(dir, 'dist-bad-env'));
    expect(badEnv.status).toBe(1);
    expect(badEnv.stderr).toContain('exact.json does not match staged app.plan');
    expect(existsSync(resolve(dir, 'dist-bad-env/index.html'))).toBe(false);

    writeFileSync(resolve(bake, 'exact.json'), plainSealed.bytes);
    writeFileSync(resolve(bake, 'plans/watch.plan'), altBytes);
    const badAsset = runProd(resolve(dir, 'dist-bad-asset'));
    expect(badAsset.status).toBe(1);
    expect(badAsset.stderr).toContain('staged plans/watch.plan does not match assets.json');
    expect(existsSync(resolve(dir, 'dist-bad-asset/index.html'))).toBe(false);
    writeFileSync(resolve(bake, 'plans/watch.plan'), plainWatch);
    // Module card digest/symlink validation before publishing, plus post-staging TOCTOU replacement of module files.
    const mod1 = { 'app.js': Buffer.from('export const v = 1;\n'), 'app.hbc': Buffer.from('hbc-v1'), 'app.module.json': Buffer.from('{"v":1}\n') };
    const mod2 = { 'app.js': Buffer.from('export const v = 222;\n'), 'app.hbc': Buffer.from('hbc-v222'), 'app.module.json': Buffer.from('{"v":222}\n') };
    const modCards = (files) => Object.fromEntries([['web', 'app.js'], ['native', 'app.hbc'], ['receipt', 'app.module.json']].map(([k, n]) => [k, { url: `./${n}`, bytes: files[n].length, sha256: createHash('sha256').update(files[n]).digest('hex') }]));
    for (const [n, b] of Object.entries(mod1)) writeFileSync(resolve(bake, n), b);
    const modSealed1 = sealBake({ module: modCards(mod1) });
    writeFileSync(resolve(bake, 'app.js'), mod2['app.js']);
    const badMod = runProd(resolve(dir, 'dist-bad-mod'));
    expect(badMod.status).toBe(1);
    expect(badMod.stderr).toContain('staged module app.js does not match exact.json');
    expect(existsSync(resolve(dir, 'dist-bad-mod/index.html'))).toBe(false);
    if (process.platform !== 'win32') {
      rmSync(resolve(bake, 'app.js'));
      symlinkSync(write(dir, 'outside-mod.js', 'export const v = 1;\n'), resolve(bake, 'app.js'));
      const symMod = runProd(resolve(dir, 'dist-sym-mod'));
      expect(symMod.status).toBe(1);
      expect(existsSync(resolve(dir, 'dist-sym-mod/index.html'))).toBe(false);
      rmSync(resolve(bake, 'app.js'));
    }
    for (const [n, b] of Object.entries(mod1)) writeFileSync(resolve(bake, n), b);
    const mod2Dir = resolve(dir, 'mod2');
    mkdirSync(mod2Dir, { recursive: true });
    for (const [n, b] of Object.entries(mod2)) writeFileSync(resolve(mod2Dir, n), b);
    const modSealed2 = sealEnvelope({ ...webEnvelope(appMeta, plainBytes, assetCards(captureAssets(bake))), module: modCards(mod2) });
    const mod2EnvPath = resolve(dir, 'mod2-exact.json');
    writeFileSync(mod2EnvPath, modSealed2.bytes);

    // Plain watch entry plan passes even though live app/watch.contract uses a listed source;
    // replacing bake's app.plan, plans/watch.plan, exact.json, assets.json, and module files right after stageBakePlans
    // cannot smuggle listed bytes or mismatched module/envelope files into dist.
    const listedPath = resolve(dir, 'listed.plan');
    writeFileSync(listedPath, listedWatch);
    const altAssetsPath = resolve(dir, 'alt-assets.json');
    const swappedSealed = sealEnvelope(webEnvelope(appMeta, altBytes, [{ name: 'plans/watch.plan', url: './plans/watch.plan', sha256: createHash('sha256').update(listedWatch).digest('hex'), bytes: listedWatch.length }]));
    writeFileSync(altAssetsPath, swappedSealed.index);
    const toctouScript = `
      import { mock } from 'bun:test';
      import { readFileSync, writeFileSync } from 'node:fs';
      const modPath = ${JSON.stringify(resolve(root, 'host/web-js/module.mjs'))};
      const actual = await import(modPath), origStage = actual.stageBakePlans;
      mock.module(modPath, () => ({ ...actual, stageBakePlans(...args) {
        const res = origStage(...args);
        writeFileSync(${JSON.stringify(resolve(bake, 'plans/watch.plan'))}, readFileSync(${JSON.stringify(listedPath)}));
        writeFileSync(${JSON.stringify(resolve(bake, 'app.plan'))}, readFileSync(${JSON.stringify(altPlanPath)}));
        writeFileSync(${JSON.stringify(resolve(bake, 'exact.json'))}, readFileSync(${JSON.stringify(mod2EnvPath)}));
        writeFileSync(${JSON.stringify(resolve(bake, 'assets.json'))}, readFileSync(${JSON.stringify(altAssetsPath)}));
        for (const n of ['app.js', 'app.hbc', 'app.module.json']) writeFileSync(${JSON.stringify(bake)} + '/' + n, readFileSync(${JSON.stringify(mod2Dir)} + '/' + n));
        return res;
      } }));
      process.argv = [process.execPath, ${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))}, ${JSON.stringify(app)}, '--plan', ${JSON.stringify(resolve(bake, 'app.plan'))}, '--out', ${JSON.stringify(dist)}, '--production', '--render', 'none'];
      await import(${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))});
    `;
    const ok = spawnSync(process.execPath, ['-e', toctouScript], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });
    expect(ok.status, ok.stdout + ok.stderr).toBe(0);
    expect(readFileSync(resolve(dist, 'plans/watch.plan')).equals(plainWatch)).toBe(true);
    expect(readFileSync(resolve(dist, 'app.plan')).equals(plainBytes)).toBe(true);
    expect(readFileSync(resolve(dist, 'assets.json')).equals(modSealed1.index)).toBe(true);
    const shippedEnv = JSON.parse(readFileSync(resolve(dist, 'exact.json'), 'utf8'));
    expect(shippedEnv.plan.sha256).toBe(createHash('sha256').update(readFileSync(resolve(dist, 'app.plan'))).digest('hex'));
    for (const [k, n] of [['web', 'app.js'], ['native', 'app.hbc'], ['receipt', 'app.module.json']]) {
      const published = readFileSync(resolve(dist, 'module', n));
      expect(published.equals(mod1[n])).toBe(true);
      expect(shippedEnv.module[k].url).toBe(`./module/${n}`);
      expect(shippedEnv.module[k].bytes).toBe(published.length);
      expect(shippedEnv.module[k].sha256).toBe(createHash('sha256').update(published).digest('hex'));
    }
    expect(readFileSync(resolve(bake, 'plans/watch.plan')).equals(listedWatch)).toBe(true);
    expect(readFileSync(resolve(bake, 'app.js')).equals(mod2['app.js'])).toBe(true);

    // index.html links are captured with the envelope: absent exact.json advertised by index.html (or absent index.html
    // filled after staging) is refused, while an unlinked pre-envelope index.html stays consistent even if the bake later finishes.
    writeFileSync(resolve(bake, 'plans/watch.plan'), plainWatch);
    writeFileSync(resolve(bake, 'app.plan'), plainBytes);
    rmSync(resolve(bake, 'exact.json'), { force: true });
    for (const tag of [
      '<link rel="alternate" type="application/vnd.exact.envelope+json" href="./exact.json">',
      '  <link rel="alternate" type="application/vnd.exact.envelope+json" href="./exact.json">',
      '  <link\n    href="./exact.json"\n    type="application/vnd.exact.envelope+json"\n    rel="alternate"\n  >',
      '<link rel="alternate" href="exact.json">',
      '<link rel="alternate" type="application/vnd.exact.envelope&#43;json" href="exact&#46;json">',
      '<link rel="&#97;lternate" type="application/vnd.exact.envelope&#x2b;json" href="./exact&#x2e;json">',
      '<link rel="alternate" type="application/vnd.exact.envelope&plus;json" href="./">',
    ]) {
      write(bake, 'index.html', `<!doctype html><meta name="viewport" content="width=device-width">\n${tag}\n`);
      const adv = runProd(resolve(dir, 'dist-adv-env'));
      expect(adv.status).toBe(1);
      expect(adv.stderr).toContain('index.html links to exact.json, which was absent during staging');
      expect(existsSync(resolve(dir, 'dist-adv-env/index.html'))).toBe(false);
    }
    // External alternate JSON feeds and non-envelope local paths do not require a local exact.json. Nor are they carried:
    // the bake's page writes no such link itself, so one there is app.json's `host.web.head`, which this build writes.
    for (const [slug, tag] of [
      ['ext-feed', '<link rel="alternate" type="application/json" href="https://feeds.example.org/exact.json">'],
      ['proto-feed', '<link rel="alternate" type="application/json" href="//feeds.example.org/exact.json">'],
      ['sub-feed', '<link rel="alternate" type="application/json" href="./feeds/exact.json">'],
    ]) {
      write(bake, 'index.html', `<!doctype html><meta name="viewport" content="width=device-width">\n${tag}\n`);
      const feedOut = resolve(dir, `dist-${slug}`);
      const feedOk = runProd(feedOut);
      expect(feedOk.status, feedOk.stdout + feedOk.stderr).toBe(0);
      expect(readFileSync(resolve(feedOut, 'index.html'), 'utf8')).not.toContain(tag);
    }
    // Indented, attribute-reordered, and entity-encoded discovery and theme-color tags are preserved when exact.json is present.
    writeFileSync(resolve(bake, 'exact.json'), plainSealed.bytes);
    writeFileSync(resolve(bake, 'assets.json'), plainSealed.index);
    write(bake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n  <link href="./exact&#46;json" type="application/vnd.exact.envelope&#43;json" rel="alternate">\n  <meta content="#112233" name="theme-color">\n');
    const keptLinksOut = resolve(dir, 'dist-kept-links');
    const keptLinks = runProd(keptLinksOut);
    expect(keptLinks.status, keptLinks.stdout + keptLinks.stderr).toBe(0);
    const keptHtml = readFileSync(resolve(keptLinksOut, 'index.html'), 'utf8');
    expect(keptHtml).toContain('<link href="./exact.json" type="application/vnd.exact.envelope+json" rel="alternate">');
    expect(keptHtml).toContain('<meta content="#112233" name="theme-color">');
    rmSync(resolve(bake, 'exact.json'), { force: true });
    // HTML comments naming exact.json do not advertise an envelope or leak into published index.html.
    write(bake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n<!-- <link rel="alternate" href="./exact.json"> -->\n');
    const commentOut = resolve(dir, 'dist-comment-env');
    const commentOk = runProd(commentOut);
    expect(commentOk.status, commentOk.stdout + commentOk.stderr).toBe(0);
    expect(readFileSync(resolve(commentOut, 'index.html'), 'utf8')).not.toContain('exact.json');
    rmSync(resolve(bake, 'index.html'), { force: true });
    const lateHtml = '<!doctype html><meta name="viewport" content="width=device-width">\n<link rel="alternate" type="application/vnd.exact.envelope+json" href="./exact.json">\n';
    const lateBake = (outDir) => spawnSync(process.execPath, ['-e', `
      import { mock } from 'bun:test';
      import { writeFileSync } from 'node:fs';
      const modPath = ${JSON.stringify(resolve(root, 'host/web-js/module.mjs'))};
      const actual = await import(modPath), orig = actual.stageBakePlans;
      mock.module(modPath, () => ({ ...actual, stageBakePlans(...args) {
        const res = orig(...args);
        writeFileSync(${JSON.stringify(resolve(bake, 'index.html'))}, ${JSON.stringify(lateHtml)});
        writeFileSync(${JSON.stringify(resolve(bake, 'exact.json'))}, ${JSON.stringify(plainSealed.bytes.toString('utf8'))});
        return res;
      } }));
      process.argv = [process.execPath, ${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))}, ${JSON.stringify(app)}, '--plan', ${JSON.stringify(resolve(bake, 'app.plan'))}, '--out', ${JSON.stringify(outDir)}, '--production', '--render', 'none'];
      await import(${JSON.stringify(resolve(root, 'host/web-js/build.mjs'))});
    `], { cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8' });
    const absentIdx = lateBake(resolve(dir, 'dist-no-idx'));
    expect(absentIdx.status).toBe(1);
    expect(absentIdx.stderr).toContain('bake index.html was absent during staging');
    expect(existsSync(resolve(dir, 'dist-no-idx/index.html'))).toBe(false);
    write(bake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n');
    const preEnvOut = resolve(dir, 'dist-pre-env');
    const preEnv = lateBake(preEnvOut);
    expect(preEnv.status, preEnv.stdout + preEnv.stderr).toBe(0);
    expect(readFileSync(resolve(preEnvOut, 'index.html'), 'utf8')).not.toContain('exact.json');
    expect(existsSync(resolve(preEnvOut, 'exact.json'))).toBe(false);

    // Production --plan generates declarations from decoded staged entries (including widget refreshes for app.ts)
    // without recompiling live manifest entries even when a live watch package is invalid.
    const wApp = resolve(dir, 'wapp'), wBake = resolve(dir, 'wbake'), wDist = resolve(dir, 'wdist');
    const wPkg = resolve(wApp, 'node_modules/@scratch/listed');
    mkdirSync(wPkg, { recursive: true });
    write(wPkg, 'package.json', JSON.stringify({ name: '@scratch/listed', version: '1.0.0', exports: { '.': './exact.json' } }));
    write(wPkg, 'exact.json', JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin: { input: ['window'] } }] }));
    write(wApp, 'app.json', JSON.stringify({
      name: 'WApp', app: { id: 'com.example.wapp', name: 'WApp' },
      watch: { source: 'watch.contract', component: 'Watch' },
      widgets: [{ kind: 'card', component: 'Card', families: ['systemSmall'], props: 'CardProps', preview: { label: 'hi' }, refresh: 'refreshCard' }],
    }));
    write(wApp, 'app.contract', 'shape CardProps\n  label: string\ncomponent App\n  view\n    text "ok"\ncomponent Card\n  props\n    label: string\n  view\n    text label\n');
    write(wApp, 'watch.contract', 'use peek from "@scratch/listed"\ncomponent Watch\n  resource r = peek() as shape string\n  view\n    text r\n');
    write(wApp, 'app.ts', "import type { Answer, Result } from './app.contract.d.ts';\nexport const grants = '';\nexport const answer: Answer = (source) => { if (source === 'refreshCard') return ({} as unknown as Result<'refreshCard'>); throw new Error(source); };\n");
    mkdirSync(resolve(wBake, 'plans'), { recursive: true });
    write(wBake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n');
    const cMain = spawnSync(compiler, ['build', resolve(wApp, 'app.contract'), '-o', resolve(wBake, 'app.plan')], { cwd: wApp, env: toolEnv(), encoding: 'utf8' });
    expect(cMain.status, cMain.stderr).toBe(0);
    const cCard = spawnSync(compiler, ['build', resolve(wApp, 'app.contract'), '--entry', 'card', '-o', resolve(wBake, 'plans/card.plan')], { cwd: wApp, env: toolEnv(), encoding: 'utf8' });
    expect(cCard.status, cCard.stderr).toBe(0);
    writeFileSync(resolve(wBake, 'plans/watch.plan'), plainWatch);
    const wSealed = sealEnvelope(webEnvelope({ id: 'com.example.wapp', displayName: 'WApp' }, readFileSync(resolve(wBake, 'app.plan')), assetCards(captureAssets(wBake))));
    writeFileSync(resolve(wBake, 'exact.json'), wSealed.bytes);
    writeFileSync(resolve(wBake, 'assets.json'), wSealed.index);
    // Corrupt live watch package with duplicate input kind; --plan must still succeed and typecheck app.ts against staged card.plan.
    write(wPkg, 'exact.json', JSON.stringify({ kind: 'interface', name: '@scratch/listed', names: [{ source: 'peek', answers: 'string', origin: { input: ['window', 'window'] } }] }));
    const wOk = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), wApp, '--plan', resolve(wBake, 'app.plan'), '--out', wDist, '--production', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });
    expect(wOk.status, wOk.stdout + wOk.stderr).toBe(0);
    expect(existsSync(resolve(wDist, 'plans/card.plan'))).toBe(true);
    expect(existsSync(resolve(wDist, 'plans/watch.plan'))).toBe(true);

    // Source build of a TypeScript app with a refreshCard widget preserves plans/card.plan beside app.plan
    // so rebuilding its emitted app.plan with --production --plan typechecks Result<'refreshCard'> cleanly.
    const rtApp = resolve(dir, 'rtapp'), rtSrc = resolve(dir, 'rt-src'), rtProd = resolve(dir, 'rt-prod');
    write(rtApp, 'app.json', JSON.stringify({
      name: 'RtApp', app: { id: 'com.example.rtapp', name: 'RtApp' },
      widgets: [{ kind: 'card', component: 'Card', families: ['systemSmall'], props: 'CardProps', preview: { label: 'hi' }, refresh: 'refreshCard' }],
    }));
    write(rtApp, 'app.contract', 'shape CardProps\n  label: string\ncomponent App\n  view\n    text "ok"\ncomponent Card\n  props\n    label: string\n  view\n    text label\n');
    write(rtApp, 'app.ts', "import type { Answer, Result } from './app.contract.d.ts';\nexport const grants = '';\nexport const answer: Answer = (source) => { if (source === 'refreshCard') return ({} as unknown as Result<'refreshCard'>); throw new Error(source); };\n");
    const rtBuild1 = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), rtApp, '--out', rtSrc, '--render', 'none'], { cwd: root, env: process.env, encoding: 'utf8' });
    expect(rtBuild1.status, rtBuild1.stdout + rtBuild1.stderr).toBe(0);
    expect(existsSync(resolve(rtSrc, 'plans/card.plan'))).toBe(true);
    const rtBuild2 = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), rtApp, '--production', '--plan', resolve(rtSrc, 'app.plan'), '--out', rtProd, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });
    expect(rtBuild2.status, rtBuild2.stdout + rtBuild2.stderr).toBe(0);
    expect(existsSync(resolve(rtProd, 'plans/card.plan'))).toBe(true);

    // Staging tree with 1,400 plain plans and two activity sidecars per plan (4,200 files > 4,096) passes,
    // while swapping one plan to a listed plan is still refused with [web-listed-input].
    const bigBake = resolve(dir, 'big-bake'), bigDist = resolve(dir, 'big-dist');
    mkdirSync(resolve(bigBake, 'plans'), { recursive: true });
    mkdirSync(resolve(bigBake, 'activities'), { recursive: true });
    write(bigBake, 'index.html', '<!doctype html><meta name="viewport" content="width=device-width">\n');
    writeFileSync(resolve(bigBake, 'app.plan'), plainBytes);
    const plainWatchSha = createHash('sha256').update(plainWatch).digest('hex');
    const schemaBuf = Buffer.from('{"type":"object"}'), dtsBuf = Buffer.from('export type State = {};');
    const schemaSha = createHash('sha256').update(schemaBuf).digest('hex'), dtsSha = createHash('sha256').update(dtsBuf).digest('hex');
    const bigCards = [];
    for (let i = 0; i < 1400; i++) {
      const k = `p${String(i).padStart(4, '0')}`;
      writeFileSync(resolve(bigBake, `plans/${k}.plan`), plainWatch);
      writeFileSync(resolve(bigBake, `activities/${k}.schema.json`), schemaBuf);
      writeFileSync(resolve(bigBake, `activities/${k}.d.ts`), dtsBuf);
      bigCards.push(
        { name: `activities/${k}.d.ts`, url: `./activities/${k}.d.ts`, sha256: dtsSha, bytes: dtsBuf.length },
        { name: `activities/${k}.schema.json`, url: `./activities/${k}.schema.json`, sha256: schemaSha, bytes: schemaBuf.length },
        { name: `plans/${k}.plan`, url: `./plans/${k}.plan`, sha256: plainWatchSha, bytes: plainWatch.length },
      );
    }
    bigCards.sort((a, b) => Buffer.compare(Buffer.from(a.name), Buffer.from(b.name)));
    const bigSealed = sealEnvelope(webEnvelope(appMeta, plainBytes, bigCards));
    writeFileSync(resolve(bigBake, 'exact.json'), bigSealed.bytes);
    writeFileSync(resolve(bigBake, 'assets.json'), bigSealed.index);
    const bigOk = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), app, '--plan', resolve(bigBake, 'app.plan'), '--out', bigDist, '--production', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });
    expect(bigOk.status, bigOk.stdout + bigOk.stderr).toBe(0);
    expect(existsSync(resolve(bigDist, 'plans/p1399.plan'))).toBe(true);
    writeFileSync(resolve(bigBake, 'plans/p1399.plan'), listedWatch);
    bigCards.find((c) => c.name === 'plans/p1399.plan').sha256 = createHash('sha256').update(listedWatch).digest('hex');
    bigCards.find((c) => c.name === 'plans/p1399.plan').bytes = listedWatch.length;
    const bigBadSealed = sealEnvelope(webEnvelope(appMeta, plainBytes, bigCards));
    writeFileSync(resolve(bigBake, 'exact.json'), bigBadSealed.bytes);
    writeFileSync(resolve(bigBake, 'assets.json'), bigBadSealed.index);
    const bigBad = spawnSync(process.execPath, [resolve(root, 'host/web-js/build.mjs'), app, '--plan', resolve(bigBake, 'app.plan'), '--out', resolve(dir, 'big-dist-bad'), '--production', '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_UPDATE_TRUST: 'production' }, encoding: 'utf8',
    });
    expect(bigBad.status).toBe(1);
    expect(bigBad.stderr).toContain('[web-listed-input]');

    // --bake skips browser document rendering even when a render binary and render=build route exist on a listed plan.
    const snap = resolve(dir, 'snap'), snapDist = resolve(dir, 'snap-dist');
    write(snap, 'app.json', JSON.stringify({ name: 'Snap', app: { id: 'com.example.entries', name: 'Snap' }, host: { macos: {} } }));
    write(snap, 'app.contract', 'routes nav\n  home "/" render=build\ncomponent App\n  view\n    text "ok"\n');
    write(snap, 'web/src/bin/snap-render.rs', 'fn main() { panic!("--bake must not run browser renderer"); }\n');
    const bakeScript = `
      import { mock } from 'bun:test';
      import { createHash } from 'node:crypto';
      import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
      import { resolve } from 'node:path';
      const appPath = ${JSON.stringify(resolve(root, 'scripts/app.mjs'))};
      const actual = await import(appPath);
      mock.module(appPath, () => ({ ...actual, buildBake(a, platform, target, { env, capture }) {
        const plan = readFileSync(${JSON.stringify(listedPath)});
        const inputs = { app: a.id, platform };
        const id = createHash('sha256').update('exact2 compatibility id v1\\n').update(JSON.stringify(inputs)).digest('hex').slice(0, 32);
        const receipt = { id, inputs, target, embedded: { assets: [], plan: { sha256: createHash('sha256').update(plan).digest('hex'), bytes: plan.length } } };
        mkdirSync(env.EXACT_BAKE_OUTPUT, { recursive: true });
        writeFileSync(resolve(env.EXACT_BAKE_OUTPUT, platform + '-' + target + '.plan'), plan);
        writeFileSync(resolve(env.EXACT_BAKE_OUTPUT, platform + '-' + target + '.json'), JSON.stringify(receipt));
        const built = { started: Date.now(), products: [], binary: { sha256: 'fixture', inputs: [] } };
        capture?.(built);
        return built;
      } }));
      process.argv = [process.execPath, ${JSON.stringify(resolve(root, 'host/web/build.mjs'))}, ${JSON.stringify(snap)}, '--bake'];
      await import(${JSON.stringify(resolve(root, 'host/web/build.mjs'))});
    `;
    const baked = spawnSync(process.execPath, ['-e', bakeScript], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: snap, EXACT_WEB_DIST: snapDist, CARGO_TARGET_DIR: resolve(dir, 'target') }, encoding: 'utf8',
    });
    expect(baked.status, baked.stdout + baked.stderr).toBe(0);
    expect(baked.stdout).toContain('documents: none (--bake)');
    expect(readFileSync(resolve(snapDist, 'app.plan')).equals(listedWatch)).toBe(true);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120_000);
