// TS2307 for a relative import climbing above the app root appends one fixed typescript.sources note
// beside nodeNote across every output mode without reading outside files (LLP 1027 D5, #3303).
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { resolveTypeScriptMounts, stageTypeScript, webCompiler } from './module.mjs';
import { webBuildFailure } from '../../scripts/app-cli.mjs';
import { mountNote, nodeNote } from '../../js/bake/src/typescript.mjs';

test('outside-app TS2307 travels beside nodeNote across all CLI modes and builds once mounted', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-web-js-outside-import-'));
  const app = resolve(dir, 'app');
  const sharedDir = resolve(dir, 'shared');
  const sharedFile = resolve(sharedDir, 'types.ts');
  const lockedDir = resolve(dir, 'locked');
  const lockedFile = resolve(lockedDir, 'secret.ts');
  const build = (...args) => spawnSync(process.execPath, ['host/web-js/build.mjs', 'repro', '--out', resolve(app, 'dist'), '--render', 'none', ...args], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, encoding: 'utf8', timeout: 90_000,
  });
  const contractBuild = (...flags) => spawnSync(process.execPath, ['scripts/exact.mjs', 'contract', 'build', ...flags, resolve(app, 'app.contract')], {
    cwd: root, env: process.env, encoding: 'utf8', timeout: 90_000,
  });
  const contract = 'shape Zone\n  name: string\n  offset: number\n\ncomponent App\n  resource zone = zone() as shape Zone\n  view\n    text `${zone.name} ${zone.offset}` testId="zone"\n';
  const manifest = { name: 'Repro', app: { id: 'test.repro', name: 'Repro' } };
  const appTs = (line2, extra = '') => `import type { Answer, Result, Sources } from './app.contract.d.ts';
${line2}
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => (<ZoneWire>{ name: 'UTC', offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
${extra}`;
  const noteLine = mountNote("app.ts(2,31): error TS2307: Cannot find module '../shared/types.ts' or its corresponding type declarations.").trim();

  try {
    mkdirSync(sharedDir);
    mkdirSync(lockedDir);
    mkdirSync(app);
    writeFileSync(sharedFile, 'export type ZoneWire = { name: string; offset: number };\nexport const defaultZone: ZoneWire = { name: "UTC", offset: 0 };\n');
    writeFileSync(resolve(sharedDir, 'index.ts'), 'export const who: "MOUNT_INDEX" = "MOUNT_INDEX";\n');
    writeFileSync(lockedFile, 'export type Secret = number;\n');
    writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
    writeFileSync(resolve(app, 'app.contract'), contract);

    if (process.platform !== 'win32') {
      chmodSync(sharedFile, 0o000);
      chmodSync(lockedFile, 0o000);
      chmodSync(lockedDir, 0o000);
    }

    // 1. Per-mode parity with nodeNote across contract build, --errors-only, --json, and web build.
    const checkAllModes = (expectedNote) => {
      const text = contractBuild();
      expect(text.status, text.stdout + text.stderr).toBe(1);
      expect(text.stderr.split('\n').filter((l) => l.includes(expectedNote))).toHaveLength(1);

      const errorsOnly = contractBuild('--errors-only');
      expect(errorsOnly.status, errorsOnly.stdout + errorsOnly.stderr).toBe(1);
      expect(errorsOnly.stderr.split('\n').filter((l) => l.includes(expectedNote))).toHaveLength(1);

      const json = contractBuild('--json');
      expect(json.status, json.stdout + json.stderr).toBe(1);
      const diags = JSON.parse(json.stdout);
      expect(diags.filter((d) => d.message.includes(expectedNote))).toHaveLength(1);

      const web = build();
      expect(web.status, web.stdout + web.stderr).toBe(1);
      const summary = webBuildFailure(web.stderr).join('\n');
      expect(summary.split('\n').filter((l) => l.includes(expectedNote))).toHaveLength(1);
      expect(summary).not.toContain('EACCES');
    };

    // Baseline: nodeNote in all four modes.
    writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
import type { Stats } from 'node:fs';
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => ({ name: 'UTC', offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
export type S = Stats;
`);
    checkAllModes("note: 'node:fs' is Node's built-in:");

    // Issue #3303 with two climbing imports: mountNote appears once in all four modes with no outside reads.
    writeFileSync(resolve(app, 'app.ts'), appTs(
      "import type { ZoneWire } from '../shared/types.ts';",
      "import type { Secret } from '../locked/secret.ts';\nexport type Check = Secret;\n",
    ));
    checkAllModes(noteLine);

    // Both nodeNote and mountNote preserve preceding multiline TS2322 continuation lines in webBuildFailure.
    const closing = "error: repro: app.ts failed the type check every host's build runs";
    const nodeNoteLine = nodeNote("app.ts(2,28): error TS2591: Cannot find name 'node:fs'.").trim();
    writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
import type { Stats } from 'node:fs';
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => ({ name: 'UTC', offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
export type S = Stats;
const bad = { n: 'wrong' };
export const z: { n: number } = bad;
`);
    const nodeWithMulti = build();
    expect(nodeWithMulti.status, nodeWithMulti.stdout + nodeWithMulti.stderr).toBe(1);
    const nodeSummary = webBuildFailure(nodeWithMulti.stderr);
    expect(nodeSummary).toHaveLength(1);
    const nodeLines = nodeSummary[0].split('\n');
    expect(nodeLines.slice(-5)).toEqual([
      "app.ts(8,14): error TS2322: Type '{ n: string; }' is not assignable to type '{ n: number; }'.",
      "  Types of property 'n' are incompatible.",
      "    Type 'string' is not assignable to type 'number'.",
      nodeNoteLine,
      closing,
    ]);

    writeFileSync(resolve(app, 'app.ts'), appTs(
      "import type { ZoneWire } from '../shared/types.ts';",
      "const bad = { n: 'wrong' };\nexport const z: { n: number } = bad;\n",
    ));
    const webWithMulti = build();
    expect(webWithMulti.status, webWithMulti.stdout + webWithMulti.stderr).toBe(1);
    expect(webBuildFailure(webWithMulti.stderr)).toEqual([[
      "app.ts(2,31): error TS2307: Cannot find module '../shared/types.ts' or its corresponding type declarations.",
      "app.ts(7,14): error TS2322: Type '{ n: string; }' is not assignable to type '{ n: number; }'.",
      "  Types of property 'n' are incompatible.",
      "    Type 'string' is not assignable to type 'number'.",
      noteLine,
      closing,
    ].join('\n')]);

    // 2. In-app missing imports and bare packages produce no mount note, and an in-app multiline TS2322
    // followed by an in-app TS2307 keeps the exact summary without TS2322's continuation lines.
    writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => ({ name: 'UTC', offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
const bad = { n: 'wrong' };
export const z: { n: number } = bad;
export type { Missing } from './missing.ts';
import type { Pkg } from 'left-pad';
export type Check = Pkg;
`);
    const inApp = build();
    expect(inApp.status, inApp.stdout + inApp.stderr).toBe(1);
    expect(inApp.stderr).toContain("  Types of property 'n' are incompatible.");
    expect(inApp.stderr).not.toContain('typescript.sources');
    expect(webBuildFailure(inApp.stderr)).toEqual([[
      "app.ts(6,14): error TS2322: Type '{ n: string; }' is not assignable to type '{ n: number; }'.",
      "app.ts(7,30): error TS2307: Cannot find module './missing.ts' or its corresponding type declarations.",
      "app.ts(8,26): error TS2307: Cannot find module 'left-pad' or its corresponding type declarations.",
      closing,
    ].join('\n')]);

    // 3. Mounting ../shared passes for type and value imports; resolution with shared.ts vs shared.mjs beside app.ts.
    if (process.platform !== 'win32') {
      chmodSync(lockedDir, 0o755);
      chmodSync(lockedFile, 0o644);
      chmodSync(sharedFile, 0o644);
    }
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ ...manifest, typescript: { sources: { shared: '../shared' } } }));
    writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
import { defaultZone, type ZoneWire } from './shared/types.ts';
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => (<ZoneWire>defaultZone) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`);
    expect(build().status).toBe(0);
    expect(contractBuild('--json').status).toBe(0);

    const bundle = () => readFileSync(resolve(app, 'dist', readdirSync(resolve(app, 'dist')).find((f) => /^app-.*\.js$/.test(f))), 'utf8');
    const buildWho = (spec, typeCheck = '') => {
      writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
import { who } from '${spec}';
${typeCheck}
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => ({ name: who, offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`);
      const res = build();
      expect(res.status, res.stdout + res.stderr).toBe(0);
      return bundle();
    };

    // With shared.ts beside app.ts, ./shared resolves shared.ts; explicit file names choose either source.
    writeFileSync(resolve(app, 'shared.ts'), 'export const who: "APP_FILE" = "APP_FILE";\n');
    expect(buildWho('./shared', 'const _check: "APP_FILE" = who;')).toContain('APP_FILE');
    expect(buildWho('./shared.ts', 'const _check: "APP_FILE" = who;')).toContain('APP_FILE');
    expect(buildWho('./shared/index.ts', 'const _check: "MOUNT_INDEX" = who;')).toContain('MOUNT_INDEX');

    // With shared.mjs beside app.ts, ./shared resolves shared/index.ts in both the checker and the web bundle,
    // while explicit ./shared.mjs and ./shared/index.ts select each file.
    rmSync(resolve(app, 'shared.ts'));
    writeFileSync(resolve(app, 'shared.mjs'), 'export const who = "APP_MJS";\n');
    expect(buildWho('./shared', 'const _check: "MOUNT_INDEX" = who;')).toContain('MOUNT_INDEX');
    expect(buildWho('./shared.mjs')).toContain('APP_MJS');
    expect(buildWho('./shared/index.ts', 'const _check: "MOUNT_INDEX" = who;')).toContain('MOUNT_INDEX');

    // With shared.json beside app.ts, ./shared still resolves shared/index.ts in both the checker and the web bundle,
    // while explicit ./shared.json selects the sibling JSON file.
    rmSync(resolve(app, 'shared.mjs'));
    writeFileSync(resolve(app, 'shared.json'), JSON.stringify({ who: 'APP_JSON' }));
    expect(buildWho('./shared', 'const _check: "MOUNT_INDEX" = who;')).toContain('MOUNT_INDEX');
    writeFileSync(resolve(app, 'app.ts'), `import type { Answer, Result, Sources } from './app.contract.d.ts';
import data from './shared.json';
export const grants = '';
const sources: Sources = { zone: (): Result<'zone'> => ({ name: data.who, offset: 0 }) };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
`);
    const jsonRes = build();
    expect(jsonRes.status, jsonRes.stdout + jsonRes.stderr).toBe(0);
    expect(bundle()).toContain('APP_JSON');
  } finally {
    if (process.platform !== 'win32') {
      try { chmodSync(lockedDir, 0o755); } catch {}
      try { chmodSync(lockedFile, 0o644); } catch {}
      try { chmodSync(sharedFile, 0o644); } catch {}
    }
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

test('resolveTypeScriptMounts and stageTypeScript refuse invalid or escaping mounts before copying', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-mount-validate-'));
  const app = resolve(dir, 'app'), shared = resolve(dir, 'shared'), inside = resolve(app, 'sub');
  const stage = resolve(dir, 'stage'), escaped = resolve(dir, 'escaped');
  mkdirSync(inside, { recursive: true });
  mkdirSync(shared, { recursive: true });
  writeFileSync(resolve(shared, 'a.ts'), 'export const a = 1;\n');
  writeFileSync(resolve(app, 'app.ts'), 'export const grants = "";\n');
  try {
    for (const bad of ['UPPER', '..', '../escaped', 'a/b', 'a\\b', '', 'web', 'assets']) {
      expect(() => resolveTypeScriptMounts(app, { typescript: { sources: { [bad]: '../shared' } } }))
        .toThrow(/typescript\.sources/);
    }
    expect(() => resolveTypeScriptMounts(app, { typescript: { sources: { shared } } }))
      .toThrow(/a path relative to the app/);
    expect(() => resolveTypeScriptMounts(app, { typescript: { sources: { sub: './sub' } } }))
      .toThrow(/must be a directory outside the app/);
    expect(() => resolveTypeScriptMounts(app, { typescript: { sources: { parent: '..' } } }))
      .toThrow(/must be a directory outside the app/);
    expect(() => stageTypeScript(app, stage, { manifest: {}, mounts: [['../escaped', shared]] }))
      .toThrow(/escapes stage directory/);
    expect(existsSync(escaped)).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
