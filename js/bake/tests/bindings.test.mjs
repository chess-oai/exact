import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseSync } from 'rolldown/utils';
import { check, configure, implementationFor, moduleInterfaces } from '../src/typescript.mjs';
import { languageModelToolCheck, languageModelTools, moduleBinding } from '../src/__exact_binding.mjs';

test('literal model declarations follow only constants whose objects cannot escape or mutate', () => {
  const declaration='export type LanguageModelToolSchemas = [];';
  const definition="{name:'draft', description:'Tool', inputSchema:{type:'object'}}";
  const checked=(code)=>languageModelToolCheck(languageModelTools(declaration,[['app.ts', `import {createLanguageModel} from '@exact/language-model';\n${code}`]],parseSync));
  for (const code of [
    `const definition=${definition}; createLanguageModel({tools:[definition]});`,
    `const definition=${definition}; const alias=definition; const options={tools:[alias]}; createLanguageModel(options);`,
    `const definition=${definition}; function other(definition: any) { definition.name='live'; } createLanguageModel({tools:[definition]});`,
    `export const name='draft'; const definition={name, inputSchema:{type:'object'}}; createLanguageModel({tools:[definition]});`,
  ]) expect(checked(code)).toContain('"name":"draft"');
  for (const code of [
    `const definition=${definition}; definition.name='live'; createLanguageModel({tools:[definition]});`,
    `const definition=${definition}; const alias=definition; alias.name='live'; createLanguageModel({tools:[definition]});`,
    `const definition=${definition}; const options={tools:[definition]}; alter(options); createLanguageModel({tools:[definition]});`,
    `const definition=${definition}; const list=[definition]; list.push(${definition}); createLanguageModel({tools:list});`,
    `const definition=${definition}; export {definition}; createLanguageModel({tools:[definition]});`,
    `export const definition=${definition}; createLanguageModel({tools:[definition]});`,
    `const schema={type:'object'}; const definition={name:'draft', inputSchema:schema}; schema.type='array'; createLanguageModel({tools:[definition]});`,
    `const definition=${definition}; const alias=definition; export const options={tools:[alias]}; createLanguageModel({tools:[definition]});`,
  ]) expect(checked(code)).toBe('');
});

test('generated json bindings narrow opaque values and retain known DOM dictionaries', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-json-bindings-'));
  const app = join(root, 'app'), stage = join(root, 'stage');
  const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
  try {
    mkdirSync(join(app, 'node_modules/@exact'), { recursive: true });
    mkdirSync(stage);
    for (const name of ['browser-automation', 'passkeys']) {
      symlinkSync(resolve(import.meta.dir, '../../../packages', name), join(app, 'node_modules/@exact', name), process.platform === 'win32' ? 'junction' : 'dir');
    }
    writeFileSync(join(stage, '__exact_paths.json'), JSON.stringify({ app, mounts: [] }));
    writeFileSync(join(stage, '__exact_entry.ts'), `
import { evaluate, callFunction } from '@exact/browser-automation';
import type { PublicKeyCredentialRequestOptionsJSON } from '@exact/passkeys';

export async function title() {
  const { result } = await evaluate({ id: 'guest', expression: 'document.title' });
  // @ts-expect-error An opaque result requires narrowing before property access.
  result.title;
  if (result === 'Exact') return result.toUpperCase();
  if (typeof result === 'string') return result.toLowerCase();
  return null;
}

export const called = callFunction({
  id: 'guest', functionDeclaration: 'value => value',
  arguments: ['text', 42, true, null, [], { title: 'Exact' }],
});

export const request: PublicKeyCredentialRequestOptionsJSON = {
  challenge: 'eA',
  allowCredentials: [{ id: 'eA', type: 'public-key', transports: ['usb'] }],
};
export const timeout: number | undefined = request.timeout;
// @ts-expect-error A known DOM dictionary retains its field types.
request.challenge = 42;
// @ts-expect-error A referenced DOM dictionary retains its field types.
request.allowCredentials![0].id = 42;
`);
    await configure(stage, false, parseSync);
    await check(stage, join(libraries, 'tsc'), libraries);

    const binding = readFileSync(join(stage, '__exact_modules/exact__passkeys.ts'), 'utf8');
    const dom = readFileSync(join(libraries, 'lib.dom.d.ts'), 'utf8');
    for (const name of ['PublicKeyCredentialRequestOptionsJSON', 'PublicKeyCredentialDescriptorJSON', 'Base64URLString']) {
      const declaration = dom.match(new RegExp(`^(interface ${name}\\b[^}]*\\}|type ${name} = [^;]*;)`, 'm'))?.[1];
      expect(declaration).toBeDefined();
      expect(binding).toContain('export ' + declaration);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

/** An app with `@scratch/cloud` installed, declared by `declaration`, its stage holding `entry`. */
function cloudApp(declaration, entry) {
  const root = mkdtempSync(join(tmpdir(), 'exact-json-list-'));
  const app = join(root, 'app'), stage = join(root, 'stage'), pkg = join(app, 'node_modules/@scratch/cloud');
  mkdirSync(pkg, { recursive: true });
  mkdirSync(stage);
  writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: '@scratch/cloud', version: '1.0.0', exports: { '.': './exact.json' } }));
  writeFileSync(join(pkg, 'exact.json'), JSON.stringify(declaration));
  writeFileSync(join(stage, '__exact_paths.json'), JSON.stringify({ app, mounts: [] }));
  writeFileSync(join(stage, '__exact_entry.ts'), entry);
  return { root, stage };
}

const cloud = (records) => ({
  kind: 'interface', name: '@scratch/cloud', version: '1.0.0',
  shapes: { CloudRecordWrite: { key: 'string' }, Sent: { echoed: 'option<json<PublicKeyCredentialDescriptorJSON[]>>' } },
  names: [{ send: 'write', request: true, contract: false, answers: 'Sent',
    options: { records, kinds: 'option<json<enum<a|b>[]>>', ids: 'json<PublicKeyCredentialDescriptorJSON>[]' } }],
});

test('json<T> holds a list, an option or an enum of shapes and DOM dictionaries', async () => {
  const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
  const { root, stage } = cloudApp(cloud('json<CloudRecordWrite[]>'), `
import { write, type CloudRecordWrite } from '@scratch/cloud';

const records: CloudRecordWrite[] = [{ key: 'a' }];
export const sent = write({ records, kinds: ['a'], ids: [{ id: 'eA', type: 'public-key' }] })
  .then(({ echoed }) => echoed?.[0].id);
// @ts-expect-error A list's element keeps its shape.
write({ records: [{ key: 1 }], ids: [] });
// @ts-expect-error An enum's members are its only values.
write({ records, kinds: ['c'], ids: [] });
`);
  try {
    await configure(stage, false, parseSync);
    await check(stage, join(libraries, 'tsc'), libraries);
    const binding = readFileSync(join(stage, '__exact_modules/scratch__cloud.ts'), 'utf8');
    // A declared shape is not also a DOM dictionary; a DOM dictionary in a list or a shape's field is.
    expect(binding).not.toContain('type CloudRecordWrite');
    expect(binding).toContain('export interface PublicKeyCredentialDescriptorJSON');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('json<T> refuses at bake what JSON does not carry, naming what it holds', async () => {
  for (const held of ['json<bytes>', 'json<handle<file>>', 'json<json<CloudRecordWrite>>', 'json<lowercase>']) {
    const { root, stage } = cloudApp(cloud(held), '');
    try {
      await expect(configure(stage, false, parseSync)).rejects.toThrow(`@scratch/cloud's exact.json: \`${held}\` is not a JSON value's type: \`json<T>\` holds a shape or DOM dictionary by name`);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  }
});

test('implementation imports export their own names and call the interface instance', async () => {
  const { root, stage } = cloudApp({ kind: 'interface', name: '@scratch/cloud', shapes: {}, names: [] }, `
import { reading, readingSync, sample, type Reading } from '@scratch/cloud/apple';
import { fast } from '@scratch/cloud-fast';
// @ts-expect-error A platform name is imported from its implementation.
import { reading as sharedReading } from '@scratch/cloud';
export const result: Promise<Reading> = reading();
export const now: Reading = readingSync();
export const sampled = sample({ count: 2 });
export const faster: Promise<Reading> = fast();
// @ts-expect-error A platform option keeps its declared type.
sample({ count: 'two' });
`);
  try {
    const pkg = join(root, 'app/node_modules/@scratch/cloud');
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: '@scratch/cloud', version: '1.0.0', exports: { '.': './exact.json', './apple': './apple/exact.json' } }));
    mkdirSync(join(pkg, 'apple'));
    writeFileSync(join(pkg, 'apple/exact.json'), JSON.stringify({
      kind: 'implementation', implements: '@scratch/cloud@^1.0', platform: 'apple', targets: ['ios'],
      shapes: { Reading: { value: 'number' } }, names: [
        { source: 'reading', answers: 'Reading', sync: { name: 'readingSync' } },
        { send: 'sample', answers: 'Reading', options: { count: 'number' } },
      ],
    }));
    const other = join(root, 'app/node_modules/@scratch/cloud-fast');
    mkdirSync(other);
    writeFileSync(join(other, 'package.json'), JSON.stringify({ name: '@scratch/cloud-fast', version: '1.0.0', exports: './exact.json' }));
    writeFileSync(join(other, 'exact.json'), JSON.stringify({
      kind: 'implementation', implements: '@scratch/cloud@^1.0', targets: ['ios'],
      shapes: { Reading: { value: 'number' } }, names: [{ source: 'fast', answers: 'Reading' }, { source: 'reading', answers: 'Reading', sync: { name: 'readingSync' } }],
    }));
    const app = join(root, 'app'), iface = moduleInterfaces(app).find(i => i.name === '@scratch/cloud');
    expect(implementationFor(app, iface, 'ios').name).toBe('@scratch/cloud/apple');
    writeFileSync(join(app, 'app.json'), JSON.stringify({ implementations: { '@scratch/cloud': { ios: '@scratch/cloud/apple' } } }));
    expect(implementationFor(app, iface, 'ios').name).toBe('@scratch/cloud/apple');
    writeFileSync(join(app, 'app.json'), JSON.stringify({ implementations: { '@scratch/cloud': { ios: '@scratch/cloud-fast' } } }));
    expect(implementationFor(app, iface, 'ios').name).toBe('@scratch/cloud-fast');
    await configure(stage, false, parseSync);
    const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
    await check(stage, join(libraries, 'tsc'), libraries);
    const shared = readFileSync(join(stage, '__exact_modules/scratch__cloud.ts'), 'utf8');
    expect(shared).not.toContain('export function reading(');
    expect(readFileSync(join(stage, '__exact_modules/scratch__cloud-fast.ts'), 'utf8')).toContain('extension: \"cloud\"');
    const binding = readFileSync(join(stage, '__exact_modules/scratch__cloud__apple.ts'), 'utf8');
    const otherBinding = readFileSync(join(stage, '__exact_modules/scratch__cloud-fast.ts'), 'utf8');
    const transpiler = new Bun.Transpiler({ loader: 'ts' });
    writeFileSync(join(stage, 'binding.mjs'), transpiler.transformSync(binding));
    writeFileSync(join(stage, 'other-binding.mjs'), transpiler.transformSync(otherBinding));
    const calls = [], previous = globalThis.__exact_module;
    globalThis.__exact_module = async (body) => { calls.push(body); return { value: 7 }; };
    try {
      const bound = await import(join(stage, 'binding.mjs'));
      expect(await bound.reading()).toEqual({ value: 7 });
      expect(await bound.sample({ count: 2 })).toEqual({ value: 7 });
      const other = await import(join(stage, 'other-binding.mjs'));
      expect(await other.reading()).toEqual({ value: 7 });
      expect(calls).toEqual([
        { extension: 'cloud', owner: '@scratch/cloud/apple', source: 'reading', args: {} },
        { extension: 'cloud', owner: '@scratch/cloud/apple', send: 'sample', args: { count: 2 } },
        { extension: 'cloud', owner: '@scratch/cloud-fast', source: 'reading', args: {} },
      ]);
      const previousFetch = globalThis.fetch;
      try {
        globalThis.__exact_module = undefined;
        globalThis.fetch = async () => Response.json({ error: 'NotSupportedError' }, { status: 500 });
        expect(await bound.reading().catch(e => e.name)).toBe('NotSupportedError');
        globalThis.fetch = async () => Response.json({ value: 8 }, { status: 500 });
        expect(await bound.reading().catch(e => e.name)).toBe('UnknownError');
      } finally {
        globalThis.fetch = previousFetch;
      }
      const priorSync = globalThis.__exact_module_sync;
      globalThis.__exact_module_sync = body => { calls.push(body); return { value: 8 }; };
      try {
        expect(bound.readingSync()).toEqual({ value: 8 });
        expect(other.readingSync()).toEqual({ value: 8 });
        expect(calls.slice(-2)).toEqual([
          { extension: 'cloud', owner: '@scratch/cloud/apple', sync: 'readingSync', args: {} },
          { extension: 'cloud', owner: '@scratch/cloud-fast', sync: 'readingSync', args: {} },
        ]);
      } finally { globalThis.__exact_module_sync = priorSync; }
    } finally { globalThis.__exact_module = previous; }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('a keyed value made by the interface binding keeps its data in an implementation send', async () => {
  const { root, stage } = cloudApp({ kind: 'interface', name: '@scratch/cloud', shapes: { Item: { record: { 'text/plain': 'string' } } }, names: [] }, `
import { Item } from '@scratch/cloud';
import { put } from '@scratch/cloud/apple';
export const sent = put({ item: new Item({ 'text/plain': 'hello' }) });
`);
  try {
    const pkg = join(root, 'app/node_modules/@scratch/cloud');
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name: '@scratch/cloud', version: '1.0.0', exports: { '.': './exact.json', './apple': './apple/exact.json' } }));
    mkdirSync(join(pkg, 'apple'));
    writeFileSync(join(pkg, 'apple/exact.json'), JSON.stringify({
      kind: 'implementation', implements: '@scratch/cloud@^1.0', platform: 'apple', targets: ['ios'],
      names: [{ send: 'put', answers: null, options: { item: 'Item' } }],
    }));
    await configure(stage, false, parseSync);
    const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
    await check(stage, join(libraries, 'tsc'), libraries);
    const load = async (file, as) => {
      writeFileSync(join(stage, as), new Bun.Transpiler({ loader: 'ts' }).transformSync(readFileSync(join(stage, '__exact_modules', file), 'utf8')));
      return import(join(stage, as));
    };
    const shared = await load('scratch__cloud.ts', 'shared.mjs'), apple = await load('scratch__cloud__apple.ts', 'apple.mjs');
    const calls = [], previous = globalThis.__exact_module;
    globalThis.__exact_module = async (body) => { calls.push(body); return null; };
    try {
      await apple.put({ item: new shared.Item({ 'text/plain': 'hello' }) });
      expect(calls).toEqual([{ extension: 'cloud', owner: '@scratch/cloud/apple', send: 'put', args: { item: { 'text/plain': 'hello' } } }]);
    } finally { globalThis.__exact_module = previous; }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('overlapping source spreads in app.ts are refused while disjoint and non-source spreads pass (#3304)', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-spread-sources-'));
  const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
  const runCase = async (name, files) => {
    const stage = join(root, name);
    mkdirSync(stage, { recursive: true });
    writeFileSync(join(stage, 'app.contract.d.ts'), [
      'export interface SourceMap {',
      '  firstOnly: { args: []; result: number };',
      '  shared: { args: []; result: string };',
      '  secondOnly: { args: []; result: boolean };',
      '}',
      'export type Source = keyof SourceMap;',
      'export type Sources = { [S in Source]: () => SourceMap[S]["result"] };',
      'export type Answer = (source: Source) => unknown;',
    ].join('\n'));
    writeFileSync(join(stage, '__exact_entry.ts'), 'export * from "./app";\n');
    for (const [rel, body] of Object.entries(files)) {
      const full = join(stage, rel);
      mkdirSync(dirname(full), { recursive: true });
      writeFileSync(full, body);
    }
    await configure(stage, false, parseSync);
    await check(stage, join(libraries, 'tsc'), libraries);
  };
  try {
    // 1. Disjoint feature tables + non-source object spreads (even sharing a source name) pass.
    await runCase('disjoint', {
      'a.ts': 'import type { Sources } from "./app.contract.d.ts";\nexport const a: Pick<Sources, "firstOnly" | "shared"> = { firstOnly: () => 1, shared: () => "a" };\n',
      'b.ts': 'import type { Sources } from "./app.contract.d.ts";\nexport const b: Pick<Sources, "secondOnly"> = { secondOnly: () => true };\n',
      'app.ts': [
        'import type { Answer, Sources } from "./app.contract.d.ts";',
        'import { a } from "./a.ts";',
        'import { b } from "./b.ts";',
        'export const grants = "";',
        'const defaults = { shared: "fallback", extra: 1 };',
        'const merged = { ...defaults, shared: "override" };',
        'const sources: Sources = { ...a, ...b };',
        'export const answer: Answer = s => (merged.shared, sources[s]());',
      ].join('\n'),
    });

    // 2. Two feature tables both answering `shared` are refused.
    const twoSpreads = await runCase('overlap-two', {
      'a.ts': 'import type { Sources } from "./app.contract.d.ts";\nexport const first: Pick<Sources, "firstOnly" | "shared"> = { firstOnly: () => 1, shared: () => "a" };\n',
      'b.ts': 'import type { Sources } from "./app.contract.d.ts";\nexport const second: Pick<Sources, "shared" | "secondOnly"> = { shared: () => "b", secondOnly: () => true };\n',
      'app.ts': [
        'import type { Answer, Sources } from "./app.contract.d.ts";',
        'import { first } from "./a.ts";',
        'import { second } from "./b.ts";',
        'export const grants = "";',
        'const sources: Sources = { ...first, ...second };',
        'export const answer: Answer = s => sources[s]();',
      ].join('\n'),
    }).then(() => null, e => e.message);
    expect(twoSpreads).toContain('duplicate source "shared"');
    expect(twoSpreads).toContain('`...first`');
    expect(twoSpreads).toContain('`...second`');

    // 3. Spread overlapping with an explicit property in either order is refused (our check or TS2783).
    for (const [label, body, pattern] of [
      ['spread-then-prop', 'const sources: Sources = { ...first, shared: () => "local", secondOnly: () => true };', /duplicate source "shared"/],
      ['prop-then-spread', 'const sources: Sources = { shared: () => "local", ...first, secondOnly: () => true };', /TS2783|duplicate source "shared"/],
    ]) {
      const msg = await runCase(label, {
        'a.ts': 'import type { Sources } from "./app.contract.d.ts";\nexport const first: Pick<Sources, "firstOnly" | "shared"> = { firstOnly: () => 1, shared: () => "a" };\n',
        'app.ts': [
          'import type { Answer, Sources } from "./app.contract.d.ts";',
          'import { first } from "./a.ts";',
          'export const grants = "";',
          body,
          'export const answer: Answer = s => sources[s]();',
        ].join('\n'),
      }).then(() => null, e => e.message);
      expect(msg, label).toMatch(pattern);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('generated bindings encode non-finite option keys and read option getters once (#3527)', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-nonfinite-binding-'));
  const savedFetch = globalThis.fetch;
  const savedModule = globalThis.__exact_module;
  const posted = [];
  try {
    const alarmsDecl = JSON.parse(readFileSync(resolve(import.meta.dir, '../../../packages/alarms/exact.json'), 'utf8'));
    const notifyDecl = JSON.parse(readFileSync(resolve(import.meta.dir, '../../../packages/notifications/exact.json'), 'utf8'));
    const alarmsPath = join(root, 'alarms.ts');
    const notifyPath = join(root, 'notifications.ts');
    writeFileSync(alarmsPath, moduleBinding('@exact/alarms', alarmsDecl, []));
    writeFileSync(notifyPath, moduleBinding('@exact/notifications', notifyDecl, []));

    delete globalThis.__exact_module;
    globalThis.fetch = async (_url, init) => {
      posted.push(JSON.parse(init.body));
      return { status: 200, text: async () => 'null' };
    };
    const alarms = await import(alarmsPath);
    const notify = await import(notifyPath);

    // Finite getter: read once, no `exact:nonFinite` field.
    let finiteReads = 0;
    await notify.setAppBadge({ get contents() { return ++finiteReads; } });
    expect(finiteReads).toBe(1);
    expect(posted.at(-1)).toEqual({
      extension: 'notifications',
      send: 'setAppBadge',
      args: { contents: 1 },
    });

    // Non-finite `at` beside `duration` via getter: read once, marked in `exact:nonFinite`.
    let nonFiniteReads = 0;
    await alarms.scheduleAlarm({
      tag: 'two',
      title: 'Both',
      duration: 1000,
      get at() { nonFiniteReads++; return Infinity; },
    });
    expect(nonFiniteReads).toBe(1);
    expect(posted.at(-1)).toEqual({
      extension: 'alarms',
      send: 'scheduleAlarm',
      args: { tag: 'two', title: 'Both', duration: 1000, at: null },
      'exact:nonFinite': ['at'],
    });

    // Non-finite `showTrigger` (`Infinity`, `-Infinity`, `NaN`): marked in `exact:nonFinite`.
    for (const bad of [Infinity, -Infinity, NaN]) {
      await notify.showNotification({ title: 'Later', showTrigger: bad });
      expect(posted.at(-1)).toEqual({
        extension: 'notifications',
        send: 'showNotification',
        args: { title: 'Later', showTrigger: null },
        'exact:nonFinite': ['showTrigger'],
      });
    }
  } finally {
    globalThis.fetch = savedFetch;
    if (savedModule === undefined) delete globalThis.__exact_module;
    else globalThis.__exact_module = savedModule;
    rmSync(root, { recursive: true, force: true });
  }
});
