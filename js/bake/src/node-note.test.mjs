import { expect, test } from 'bun:test';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { check, compilerOptions, mountNote, nodeNote } from './typescript.mjs';
import { checkWarningLine, typeDiagnostics, webBuildFailure } from '../../../scripts/app-cli.mjs';

// The checker's TS2591 for a Node built-in suggests @types/node, which changes nothing; the note says why it fails
// (expo/exact-build#183).
test("a type check that cannot find a Node built-in says it is Node's, not that types are missing", () => {
  const ts2591 = "app.ts(1,30): error TS2591: Cannot find module 'node:fs'. Do you need to install type definitions for node? Try `npm i --save-dev @types/node` and then add 'node' to the types field in your tsconfig.";
  expect(nodeNote(ts2591)).toContain("'node:fs' is Node's built-in: a data module runs on Hermes and in the browser");
  // The wording the build service's bake printed for `import { readFileSync } from "node:fs"` (expo/exact-build#183).
  expect(nodeNote("app.ts(1,30): error TS2591: Cannot find name 'node:fs'. Do you need to install type definitions for node? Try `npm i --save-dev @types/node` and then add 'node' to the types field in your tsconfig.")).toContain("'node:fs' is Node's built-in");
  expect(nodeNote(`${ts2591}\napp.ts(2,20): error TS2307: Cannot find module 'path' or its corresponding type declarations.`)).toContain("'node:fs', 'path' are Node's built-ins:");
  expect(nodeNote("app.ts(3,1): error TS2580: Cannot find name 'process'. Do you need to install type definitions for node?")).toContain("Node's globals are");
  // Another package that is not installed, or any other error, gets no note.
  expect(nodeNote("app.ts(1,20): error TS2307: Cannot find module 'left-pad' or its corresponding type declarations.")).toBe('');
  expect(nodeNote("app.ts(4,7): error TS2322: Type 'string' is not assignable to type 'number'.")).toBe('');
});

// LLP 1027 D5 (#3303): TS2307 for a relative specifier climbing above the app root returns one fixed note naming
// typescript.sources and docs/recipes/app-json.md, travelling beside nodeNote with no filesystem read.
test('mountNote returns one fixed sentence for climbing relative TS2307s and empty string elsewhere', () => {
  const ts2307 = (file, line, col, spec) => `${file}(${line},${col}): error TS2307: Cannot find module '${spec}' or its corresponding type declarations.`;
  const note = mountNote(ts2307('app.ts', 2, 31, '../shared/types.ts'));
  expect(note).toStartWith('\nnote: ');
  expect(note).toEndWith('\n');
  expect(note).toContain('typescript.sources');
  expect(note).toContain('docs/recipes/app-json.md#import-from-outside-the-app');
  expect(note).not.toContain('../');
  expect(note).not.toContain('./');
  expect(note).not.toContain('{ "typescript"');

  // Relative specifiers climbing above the app root all receive the same fixed sentence.
  for (const [file, spec] of [
    ['app.ts', '../shared/types.ts'],
    ['src/nested/file.ts', '../../../shared/types.ts'],
    ['app.ts', './../shared/types.ts'],
    ['app.ts', './sub/../../shared/types.ts'],
    ['a:b.ts', '../shared/types.ts'],
    ['app.ts', '..'],
    ['app.ts', '../'],
    ['app.ts', '..\\shared\\types.ts'],
    ['app.ts', "../app's-server/types.ts"],
    ['dir(1)/app.ts', '../../shared/types.ts'],
    [' reporting.ts', '../core/types.ts'],
    ['app.ts', '../shared/line\u2028break'],
    ['app.ts', '../shared/line\u2029break'],
    ['app.ts', '../shared/line\rbreak.ts'],
    ['app.ts', '../shared/line\r'],
    ['app.ts', '../sdk/dist/types.ts'],
    ['app.ts', '../sdk/node_modules/pkg'],
    ['app.ts', '../shared/app.contract.d.ts'],
    ['app.ts', '../app/missing.ts'],
    ['wire/a.ts', '../../common/types.ts'],
  ]) {
    expect(mountNote(ts2307(file, 2, 31, spec))).toBe(note);
  }

  // Appears once however many climbing imports fail, and skips earlier node_modules lines.
  expect(mountNote([
    ts2307('node_modules/pkg/index.d.ts', 1, 1, '../../../outside.d.ts'),
    ts2307('app.ts', 2, 31, '../shared/types.ts'),
    ts2307('app.ts', 3, 31, '../other/types.ts'),
  ].join('\n'))).toBe(note);

  // In-app misses, bare packages, absolute paths, package files, external importers, and other errors get no note.
  for (const diag of [
    ts2307('app.ts', 2, 31, './missing.ts'),
    ts2307('app.ts', 2, 31, './line\rbreak.ts'),
    ts2307('app.ts', 2, 31, '..\r/shared/types.ts'),
    ts2307('app.ts', 2, 31, '.'),
    ts2307('app.ts', 2, 31, './'),
    ts2307('app.ts', 2, 31, './sub/../missing.ts'),
    ts2307('src/deep/file.ts', 2, 31, '../missing.ts'),
    ts2307('src/deep/file.ts', 2, 31, '../../missing.ts'),
    ts2307('wire/a.ts', 2, 31, '../lib/missing.ts'),
    ts2307('lib/wire.ts', 2, 31, '../missing.ts'),
    ts2307('app.ts', 2, 31, 'left-pad'),
    ts2307('app.ts', 2, 31, '@scope/pkg'),
    ts2307('app.ts', 2, 31, '#wire'),
    ts2307('app.ts', 2, 31, 'node:fs'),
    ts2307('app.ts', 2, 31, '/abs/types.ts'),
    ts2307('app.ts', 2, 31, 'C:\\abs\\types.ts'),
    ts2307('app.ts', 2, 31, '..foo/bar'),
    ts2307('app.ts', 2, 31, '.hidden/a.ts'),
    ts2307('app.ts', 2, 31, "x(1,2): error TS2307: Cannot find module '../shared/a"),
    "app.ts(1,1): error TS2322: Type \"x(1,2): error TS2307: Cannot find module '../shared/a' or its corresponding type declarations.",
    ts2307('node_modules/pkg/index.d.ts', 1, 1, '../../../outside.d.ts'),
    ts2307('wire/node_modules/pkg/index.d.ts', 1, 1, '../../../../outside.d.ts'),
    ts2307('../outside.ts', 1, 1, '../x.ts'),
    ts2307('/stage/app.ts', 1, 1, '../shared/types.ts'),
    ts2307('C:\\stage\\app.ts', 1, 1, '..\\shared\\types.ts'),
    ts2307('\\\\server\\share\\app.ts', 1, 1, '..\\shared\\types.ts'),
    "app.ts(4,7): error TS2322: Type 'string' is not assignable to type 'number'.",
    "app.ts(1,30): error TS2591: Cannot find module 'node:fs'.",
    '',
  ]) {
    expect(mountNote(diag)).toBe('');
  }

  // Both notes fire independently when a build hits both a Node built-in and an outside-app relative import.
  const both = "app.ts(1,30): error TS2591: Cannot find name 'node:fs'.\n" + ts2307('app.ts', 2, 31, '../shared/types.ts');
  expect(nodeNote(both)).toContain("'node:fs' is Node's built-in");
  expect(mountNote(both)).toBe(note);

  // Output modes treat mountNote identically to nodeNote: --errors-only, webBuildFailure, and typeDiagnostics (--json).
  const closing = "error: app: app.ts failed the type check every host's build runs";
  for (const [diag, fn, expected] of [
    ["app.ts(1,30): error TS2591: Cannot find name 'node:fs'.", nodeNote, "is Node's built-in"],
    [ts2307('app.ts', 2, 31, '../shared/types.ts'), mountNote, 'typescript.sources'],
  ]) {
    const line = fn(diag).trim();
    const report = `${diag}${fn(diag)}${closing}\n`;
    expect(checkWarningLine(line)).toBe(false);
    expect(webBuildFailure(report).join('\n')).toContain(line);
    const parsed = typeDiagnostics(report, '/nonexistent-ws/app/app.contract');
    expect(parsed).toHaveLength(1);
    expect(parsed[0].message).toContain(expected);
  }

  // webBuildFailure flushes preceding unkept continuation lines uniformly before every trailing `note:` line
  // (`nodeNote`, `mountNote`, `sourceNames`, `refusal`) preceding `failed the type check` (#3303).
  const ts2322 = [
    "app.ts(3,14): error TS2322: Type '{ n: string; }' is not assignable to type '{ n: number; }'.",
    "  Types of property 'n' are incompatible.",
    "    Type 'string' is not assignable to type 'number'.",
  ];
  const nodeDiag = "app.ts(1,28): error TS2591: Cannot find name 'node:fs'.";
  const climb = ts2307('app.ts', 1, 31, '../shared/types.ts');
  for (const [diag, noteLine] of [
    [nodeDiag, nodeNote(`${nodeDiag}\n${ts2322.join('\n')}`).trim()],
    [climb, note.trim()],
    [climb, "note: Result<…> and Args<…> take a source's name: 'zone'"],
    [climb, "note: a Snapback mutation returning {ok:false} leaves failure(slot) empty; throw refused({code: 'YOUR_CODE', message: 'Explain the refusal'}) instead."],
  ]) {
    expect(webBuildFailure([diag, ...ts2322, '', noteLine, closing].join('\n') + '\n')).toEqual([
      [diag, ...ts2322, noteLine, closing].join('\n'),
    ]);
  }
  // Without a trailing note, a lone TS2322 keeps its continuations while a following in-app TS2307 drops them.
  expect(webBuildFailure([...ts2322, closing].join('\n') + '\n')).toEqual([
    [...ts2322, closing].join('\n'),
  ]);
  const inAppMiss = ts2307('app.ts', 4, 28, './missing.ts');
  expect(webBuildFailure([...ts2322, inAppMiss, closing].join('\n') + '\n')).toEqual([
    [ts2322[0], inAppMiss, closing].join('\n'),
  ]);
});

// check() appends mountNote once without reading outside the stage or listing the live app directory.
test('check() reads nothing outside the stage when reporting TS2322 or climbing TS2307', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-check-locked-app-'));
  const appDir = resolve(dir, 'app');
  const sharedDir = resolve(dir, 'shared');
  const stage = resolve(dir, 'stage');
  const require = createRequire(resolve(import.meta.dir, '../../../package.json'));
  const libraries = resolve(dirname(require.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`)), 'lib');
  const tsc = resolve(libraries, 'tsc');
  try {
    mkdirSync(appDir, { recursive: true });
    mkdirSync(sharedDir, { recursive: true });
    mkdirSync(stage, { recursive: true });
    writeFileSync(resolve(sharedDir, 'types.ts'), 'export type A = number;\n');
    writeFileSync(resolve(stage, 'app.contract.d.ts'), 'export type X = number;\n');
    writeFileSync(resolve(stage, '__exact_entry.ts'), "export * from './app.ts';\n");
    writeFileSync(resolve(stage, '__exact_tsconfig.json'), JSON.stringify({
      compilerOptions: { ...compilerOptions, typeRoots: [] },
      include: ['__exact_entry.ts'],
    }));
    writeFileSync(resolve(stage, '__exact_paths.json'), JSON.stringify({ app: appDir, mounts: [] }));
    if (process.platform !== 'win32') {
      chmodSync(appDir, 0o000);
      chmodSync(sharedDir, 0o000);
    }

    const noteLine = mountNote("app.ts(1,1): error TS2307: Cannot find module '../x' or its corresponding type declarations.").trim();

    // Ordinary TS2322 with unreadable appDir returns the checker diagnostic cleanly (no EACCES, no mount note).
    writeFileSync(resolve(stage, 'app.ts'), "export const n: number = 'bad';\n");
    let err = '';
    try { await check(stage, tsc, libraries); } catch (e) { err = String(e?.message ?? e); }
    expect(err).toContain('error TS2322');
    expect(err).not.toContain('EACCES');
    expect(err).not.toContain('typescript.sources');

    // Two climbing TS2307s with unreadable appDir/sharedDir append the fixed sentence once (no EACCES).
    writeFileSync(resolve(stage, 'app.ts'), "import type { A } from '../shared/types.ts';\nimport type { B } from '../other/types.ts';\nexport type Z = [A, B];\n");
    err = '';
    try { await check(stage, tsc, libraries); } catch (e) { err = String(e?.message ?? e); }
    expect(err).toContain('error TS2307');
    expect(err).not.toContain('EACCES');
    expect(err.split('\n').filter((l) => l === noteLine)).toHaveLength(1);

    // Real checker diagnostic with a decoded U+2028 or CR in the specifier still receives the mount note once.
    for (const escaped of ['../shared/line\\u2028break', '../shared/line\\rbreak.ts']) {
      writeFileSync(resolve(stage, 'app.ts'), `import type { X } from '${escaped}';\nexport type Z = X;\n`);
      err = '';
      try { await check(stage, tsc, libraries); } catch (e) { err = String(e?.message ?? e); }
      expect(err).toContain('error TS2307');
      expect(err.split('\n').filter((l) => l === noteLine)).toHaveLength(1);
    }
  } finally {
    if (process.platform !== 'win32') {
      try { chmodSync(appDir, 0o755); } catch {}
      try { chmodSync(sharedDir, 0o755); } catch {}
    }
    rmSync(dir, { recursive: true, force: true });
  }
}, 30_000);
