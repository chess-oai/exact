// Formatting, clippy and unit tests for an app's own Rust crates (such as `data/` and `gpu/`),
// run automatically by `verify` and strictly on demand by `bun exact.mjs test rust` (#2696).
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { basename, dirname, relative, resolve } from 'node:path';
import process from 'node:process';
import { HOST_CRATES, appCrates, cargoDiagnosticFilter, cargoEnvironment, cargoOnPath, gpuShellsDir, notAMember, shellsDir } from './cargo-check.mjs';
import { GPU_LOCK, ensureGpuShells, ensureShells, settleLock } from './app-shells.mjs';
import { OFFLINE_MISSING } from './filesystem.mjs';
import { useShellCheckout, writeFd } from './paths.mjs';

/** The app's own authored Rust crates (such as `data/` or `gpu/`), excluding generated/host shell crates. */
export function ownRustCrates(appDir) {
  return appCrates(appDir).filter((crate) => crate.name && !HOST_CRATES.includes(basename(crate.dir)));
}

/** Group an app's own Rust crates by the Cargo workspace manifest that builds them. */
export function rustWorkspaces(app, crates = ownRustCrates(app.dir)) {
  const groups = new Map();
  for (const crate of crates) {
    let manifest;
    if (crate.joins) {
      const workspace = crate.joins === 'host' ? shellsDir(app.dir) : gpuShellsDir(app.dir);
      manifest = resolve(workspace, 'Cargo.toml');
    } else if (!app.generated && existsSync(resolve(app.workspaceDir, 'Cargo.toml'))) {
      manifest = resolve(app.workspaceDir, 'Cargo.toml');
    } else {
      manifest = crate.manifest;
    }
    const group = groups.get(manifest) ?? { manifest, cwd: dirname(manifest), crates: [], joins: crate.joins };
    group.crates.push(crate);
    groups.set(manifest, group);
  }
  return [...groups.values()];
}

function prepareRustWorkspace(app, group, useCheckout) {
  if (!group.joins) {
    if (app.generated) throw new Error(notAMember(group.crates[0]));
    if (group.cwd === app.workspaceDir) app.rust();
    return;
  }
  useCheckout();
  const workspace = group.joins === 'host'
    ? ensureShells(app.dir, app.manifest, app.name).workspace : ensureGpuShells(app.dir, app.name);
  assert.equal(workspace, group.cwd);
}

function prepareRustLock(app, group) {
  if (!group.joins) return;
  // The scoped Cargo commands can use a captured lock even if other members' sources are absent.
  const captured = resolve(app.dir, group.joins === 'host' ? 'Cargo.lock' : GPU_LOCK);
  if (!existsSync(captured)) settleLock(app.dir, group.cwd, captured, { metadata: false });
}

function cargoEnv() {
  const env = cargoEnvironment(process.env);
  cargoOnPath(env);
  return env;
}

const pkgFlags = (crates) => crates.flatMap((c) => ['-p', c.name]);
const clipLines = (text, max = 16) => {
  const lines = String(text ?? '').trim().split(/\r?\n/).filter((l) => l.trim());
  if (lines.length <= max) return lines;
  const head = Math.floor(max / 2);
  return [...lines.slice(0, head), `… (${lines.length - max} lines omitted)`, ...lines.slice(head - max)];
};

function spawnAsync(command, args, { cwd, env, active }) {
  return new Promise((done) => {
    const child = spawn(command, args, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
    active.add(child);
    let stdout = '', stderr = '';
    child.stdout.setEncoding('utf8');
    child.stderr.setEncoding('utf8');
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('error', (error) => { active.delete(child); done({ status: 1, stdout, stderr: error.message }); });
    child.on('close', (code, signal) => { active.delete(child); done({ status: signal ? 1 : (code ?? 1), stdout, stderr }); });
  });
}

async function runCargoAsync(args, { cwd, env, active, offline = true }) {
  let result = await spawnAsync('cargo', args, { cwd, env, active });
  if (offline && result.status !== 0 && OFFLINE_MISSING.test(result.stderr)) {
    const fetched = await spawnAsync('cargo', ['fetch', '--locked'], { cwd, env, active });
    if (fetched.status === 0) result = await spawnAsync('cargo', args, { cwd, env, active });
  }
  return result;
}

function missingComponent(name, output) {
  if (/no such command:|not installed for the toolchain|component.*not installed/i.test(output)) {
    return `${name} is not installed (run \`rustup component add ${name === 'fmt' ? 'rustfmt' : 'clippy'}\`)`;
  }
  return null;
}

/** Run `cargo fmt --check`, `cargo clippy`, and `cargo test` asynchronously for an app's own Rust crates during `verify`. */
export function rustVerify(app, { strict = false } = {}) {
  const crates = ownRustCrates(app.dir);
  if (!crates.length) return { done: Promise.resolve(null), stop() {} };
  const active = new Set();
  let stopped = false;
  let release;
  const useCheckout = () => { release ??= useShellCheckout(app.dir); };
  const done = (async () => {
    const env = cargoEnv();
    const names = crates.map((c) => c.name);
    const fmt = { ok: true, output: '', fix: [] };
    const clippy = { ok: true, output: '' };
    const test = { ok: true, output: '' };
    const fmtBlocked = [], clippyBlocked = [];
    const lines = [];
    const failTest = (crates, output) => {
      test.ok = false;
      test.output += `${test.output ? '\n' : ''}${output}`;
      lines.push(`rust test (${crates.map((c) => c.name).join(', ')}): FAIL`, ...clipLines(output).map((l) => `  ${l}`));
    };
    const blockChecks = (crates, error, blockFormat) => {
      const names = crates.map((c) => c.name);
      if (blockFormat) fmtBlocked.push(...names);
      clippyBlocked.push(...names);
      failTest(crates, error);
    };
    for (const group of rustWorkspaces(app, crates)) {
      if (stopped) break;
      const pkgs = pkgFlags(group.crates);
      const rel = relative(app.dir, group.manifest);
      try { prepareRustWorkspace(app, group, useCheckout); }
      catch (error) {
        blockChecks(group.crates, `${rel}: ${error.message}`, true);
        continue;
      }
      const manifestArg = ['--manifest-path', group.manifest];
      const f = await runCargoAsync(['fmt', ...manifestArg, ...pkgs, '--', '--check'], { cwd: group.cwd, env, active, offline: false });
      if (f.status !== 0) {
        fmt.ok = false;
        const why = missingComponent('fmt', f.stderr) ?? `${f.stdout}${f.stderr}`.trim();
        fmt.output += `${fmt.output ? '\n' : ''}${why}`;
        if (!missingComponent('fmt', f.stderr)) fmt.fix.push(`cargo fmt --manifest-path ${rel} ${pkgs.join(' ')}`);
      }
      if (stopped) break;
      try { prepareRustLock(app, group); }
      catch (error) {
        blockChecks(group.crates, `${rel}: ${error.message}`, false);
        continue;
      }
      const c = await runCargoAsync(['clippy', '--offline', '--locked', '--all-targets', ...manifestArg, ...pkgs, '--', '-D', 'warnings'], { cwd: group.cwd, env, active });
      if (c.status !== 0) {
        clippy.ok = false;
        const err = filterCargo(c.stderr);
        const why = missingComponent('clippy', err) ?? `${err}${c.stdout}`.trim();
        clippy.output += `${clippy.output ? '\n' : ''}${why}`;
      }
      if (stopped) break;
      const t = await runCargoAsync(['test', '--offline', '--locked', '--no-fail-fast', ...manifestArg, ...pkgs], { cwd: group.cwd, env, active });
      if (t.status !== 0) failTest(group.crates, `${t.stdout}${filterCargo(t.stderr)}`.trim());
    }
    if (!clippy.ok) lines.push(`rust clippy (${names.join(', ')}): warnings`, ...clipLines(clippy.output).map((l) => `  ${l}`));
    if (!fmt.ok) {
      lines.push(`rust fmt (${names.join(', ')}): unformatted${fmt.fix.length ? ` (fix: ${fmt.fix.join(' && ')})` : ''}`,
        ...clipLines(fmt.output, 10).map((l) => `  ${l}`));
    }
    const bad = [!test.ok && 'tests failed', !clippy.ok && 'clippy warnings', !fmt.ok && 'unformatted'].filter(Boolean);
    for (const [label, check, blocked] of [['fmt', fmt, fmtBlocked], ['clippy', clippy, clippyBlocked]]) {
      if (!blocked.length) continue;
      const reason = `blocked for ${blocked.join(', ')} (see workspace error above)`;
      check.ok = false;
      check.output = [check.output, reason].filter(Boolean).join('\n');
      lines.push(`rust ${label}: ${reason}`);
      bad.push(`${label} blocked`);
    }
    const problems = Number(!fmt.ok) + Number(!clippy.ok) + Number(!test.ok);
    const summary = bad.length ? `rust (${names.join(', ')}): ${bad.join(', ')}` : `rust (${names.join(', ')}): clean`;
    const exit = !test.ok || (strict && problems > 0) ? 1 : 0;
    return {
      crates: names, fmt, clippy, test, problems, exit, lines, summary,
      json: { crates: names, fmt: { ok: fmt.ok, output: fmt.output }, clippy: { ok: clippy.ok, output: clippy.output }, test: { ok: test.ok, output: test.output }, problems, exit },
    };
  })().finally(() => release?.());
  return {
    done,
    stop() {
      stopped = true;
      for (const child of active) try { child.kill('SIGTERM'); } catch {}
    },
  };
}

function filterCargo(text) {
  let out = '';
  const filter = cargoDiagnosticFilter((chunk) => { out += chunk; });
  filter.write(String(text ?? ''));
  filter.end();
  return out;
}

async function runCargoChecked(args, { cwd, env, offline = true }) {
  let result = spawnSync('cargo', args, { cwd, env, stdio: ['ignore', 'inherit', 'pipe'], encoding: 'utf8' });
  const stderr = filterCargo(result.stderr);
  if (stderr) await writeFd(2, stderr);
  if (offline && result.status !== 0 && OFFLINE_MISSING.test(result.stderr ?? '')) {
    await writeFd(2, 'test rust: fetching missing locked Cargo sources (cargo fetch --locked)\n');
    const fetched = spawnSync('cargo', ['fetch', '--locked'], { cwd, env, stdio: ['ignore', 'inherit', 'inherit'] });
    if (fetched.status === 0) {
      result = spawnSync('cargo', args, { cwd, env, stdio: ['ignore', 'inherit', 'pipe'], encoding: 'utf8' });
      const retryErr = filterCargo(result.stderr);
      if (retryErr) await writeFd(2, retryErr);
    }
  }
  return result;
}

/** Strict CLI runner for `bun exact.mjs test rust [cargo-test-args…]`: fmt --check, clippy -D warnings, cargo test. */
export async function runTestRust(appDir, extraArgs = []) {
  const { resolveApp } = await import('./app.mjs');
  const app = resolveApp(appDir);
  const crates = ownRustCrates(app.dir);
  if (!crates.length) {
    await writeFd(2, `test rust: no authored Rust crates found under ${app.dir}\n`);
    return 2;
  }
  let release;
  const useCheckout = () => { release ??= useShellCheckout(app.dir); };
  try { return await checkRust(app, crates, extraArgs, useCheckout); }
  finally { release?.(); }
}

async function checkRust(app, crates, extraArgs, useCheckout) {
  const env = cargoEnv();
  const groups = rustWorkspaces(app, crates);
  let exit = 0;
  for (const group of groups) {
    const pkgs = pkgFlags(group.crates);
    const names = group.crates.map((c) => c.name).join(', ');
    const rel = relative(app.dir, group.manifest);
    try { prepareRustWorkspace(app, group, useCheckout); }
    catch (error) {
      await writeFd(2, `test rust (${names}): ${rel}: ${error.message}\n`);
      exit = 1;
      continue;
    }
    const manifestArg = ['--manifest-path', group.manifest];
    await writeFd(2, `test rust (${names}): cargo fmt --check\n`);
    const fmt = spawnSync('cargo', ['fmt', ...manifestArg, ...pkgs, '--', '--check'], { cwd: group.cwd, env, stdio: 'inherit' });
    if (fmt.status !== 0) {
      await writeFd(2, `test rust (${names}): formatting differs; run \`cargo fmt --manifest-path ${rel} ${pkgs.join(' ')}\`\n`);
      exit = 1;
    }
    try { prepareRustLock(app, group); }
    catch (error) {
      await writeFd(2, `test rust (${names}): clippy and tests blocked by ${rel}: ${error.message}\n`);
      exit = 1;
      continue;
    }
    await writeFd(2, `test rust (${names}): cargo clippy --all-targets -- -D warnings\n`);
    const clippy = await runCargoChecked(['clippy', '--offline', '--locked', '--all-targets', ...manifestArg, ...pkgs, '--', '-D', 'warnings'], { cwd: group.cwd, env });
    if (clippy.status !== 0) exit = 1;
    await writeFd(2, `test rust (${names}): cargo test --no-fail-fast\n`);
    const test = await runCargoChecked(['test', '--offline', '--locked', '--no-fail-fast', ...manifestArg, ...pkgs, ...extraArgs], { cwd: group.cwd, env });
    if (test.status !== 0) exit = 1;
  }
  return exit;
}

if (import.meta.main) {
  try { process.exit(await runTestRust(process.env.EXACT_APP_DIR ?? process.cwd(), process.argv.slice(2))); }
  catch (error) { await writeFd(2, `test rust: ${error.message}\n`); process.exit(1); }
}
