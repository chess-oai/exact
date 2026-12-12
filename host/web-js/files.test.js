import { test, expect, mock } from 'bun:test';
import { readFileSync } from 'node:fs';
import { loadOnce } from '../web/load-once.js';
import { glueDeclarations, glueNode } from '../web/tests/glue-fixture.mjs';

mock.module('./rt.js', () => ({
  journal: [], clock: { now: 0, agent: true }, nextTicket: () => 1,
  inflight: { n: 0 }, Hosts: {}, OnHooks: {}, PropHooks: {}, viewId: () => 1, Views: new Map(), data: {}, painted: () => Promise.resolve(), pressFeedback: () => Promise.resolve(),
  onEnd: () => {},
}));
mock.module('./pointer.js', () => ({ record: () => {} }));
const { inertAncestor } = await import('../web/navigation/layers.js');
const { liveById } = await import('../web/navigation/routes.js');
mock.module('./navigation.js', () => ({ inertAncestor, liveById, reportPlace: () => '' }));
// The real admission over the grant set the Rust parser writes for
// `fs.read "app:/data/a b"` (runner/src/grants.rs `normalized_json`, pinned
// byte for byte in save_file.rs's test), so a share's path check here is the
// runner's.
const { coversPath, createGrantSet, grantError } = await import('../web/grant-admission.js');
const GRANTS = createGrantSet(JSON.parse('{"version":1,"entries":[[1,"fs.read \\"app:/data/a b\\"",["fs-read","app:","data","a b"],null]],"error":null,"seal":"ed67c8ab1966767e"}'));
mock.module('./admission.js', () => ({ appGrantSet: () => GRANTS, coversPath }));

const rt = await import('./rt.js');
const { accepts, deliveredType, tokens, holds, answer } = await import('./files.js');

test('held document and export validators accept fully qualified Windows paths', () => {
  const source = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const helpers = glueDeclarations(source, ['documentPaths', 'isAbsolutePath']);
  const checker = (message, multiple = false) => {
    const assignment = glueNode(source, node => node.type === 'AssignmentExpression'
      && node.left.type === 'MemberExpression' && node.left.property.name === 'check'
      && source.slice(node.start, node.end).includes(message) && node);
    return new Function('Holds', 'multiple', helpers + assignment + '; return Holds[0].check;')([{}], multiple);
  };
  for (const check of [checker('type an absolute path'), checker('type an absolute file path')]) {
    for (const path of [String.raw`C:\temp\selected note.md`, 'C:/temp/selected note.md', String.raw`\\server\share\note.md`, String.raw`\\?\C:\temp\note.md`, String.raw`\\?\UNC\server\share\note.md`, '/tmp/selected note.md']) {
      expect(check(path), path).toBeNull();
      expect(check(path + '\n'), path).toBeNull();
    }
    for (const path of [String.raw`C:note.md`, String.raw`\note.md`, String.raw`1:\note.md`, 'note.md', ''])
      expect(check(path), path).toContain('absolute');
  }
  const many = 'C:/one note.md\nC:/two notes.md';
  expect(checker('type an absolute path')(many)).toBe('one path, not 2');
  expect(checker('type an absolute path', true)(many)).toBeNull();
  expect(checker('type an absolute file path')('C:/folder/')).toContain('absolute file path');
});

test('the web pickers ignore the Mac message and keep the shared options', () => {
  const el = { closest: () => null, getAttribute: () => null, hasAttribute: () => false, isConnected: true };
  const previous = globalThis.document;
  globalThis.document = { getElementById: () => el, contains: n => n === el };
  try {
    for (const [name, args, expected] of [
      ['showDirectoryPicker', ['folder', null, 'Choose a project'], { id: 'folder' }],
      ['showOpenFilePicker', ['open', true, 'downloads', 'Choose files'], { id: 'open', multiple: true, startIn: 'downloads' }],
      ['showSaveFilePicker', ['save', 'a.png', null, 'Save a copy'], { id: 'save', suggestedName: 'a.png' }],
    ]) {
      rt.Hosts[name](...args);
      expect(holds().at(-1).device.args).toEqual(expected);
    }
    rt.Hosts.showDirectoryPicker('folder', null, 42);
    expect(rt.journal.at(-1)).toContain('showDirectoryPicker: refused:');
  } finally {
    el.isConnected = false;
    holds();
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  }
});

test('file input accept admits any type only when unrestricted', () => {
  const absent = tokens({ getAttribute: () => null });
  const empty = tokens({ getAttribute: () => '' });
  const mixed = tokens({ getAttribute: () => 'image/jpeg, */*' });
  expect(absent).toEqual([]);
  expect(empty).toEqual([]);
  expect(mixed).toEqual(['image/jpeg', '*/*']);
  for (const name of ['archive.xyz', 'notes.txt']) {
    expect(accepts(absent, name, 'application/octet-stream')).toBe(true);
    expect(accepts(empty, name, 'application/octet-stream')).toBe(true);
    expect(accepts(['*/*'], name, 'application/octet-stream')).toBe(true);
    expect(accepts(mixed, name, 'application/octet-stream')).toBe(true);
  }
  expect(accepts(['image/jpeg', '.txt'], 'archive.xyz', 'application/octet-stream')).toBe(false);
  expect(accepts(['image/jpeg', '.txt'], 'notes.txt', 'text/plain')).toBe(true);
});

test('a wildcard in a mixed accept preserves the original HEIC type', () => {
  expect(deliveredType('image/heic', ['image/jpeg', '*/*'])).toBe('image/heic');
  expect(deliveredType('image/heif', ['image/jpeg', '*/*'])).toBe('image/heif');
  expect(deliveredType('image/heic', ['image/jpeg'])).toBe('image/jpeg');
});

// LLP 1125 D12: the JS target's share holds its files under the agent, and
// refuses a picture of an element, a file outside `fs.read`, a path that is
// no app file, and nothing to share, in the runner's words (share.rs).
test('a share holds its files under the agent and refuses what the web cannot share', () => {
  rt.journal.length = 0;
  globalThis.Element ??= class {}; // no DOM: no pressed node to anchor to
  expect(grantError(GRANTS)).toBeFalsy();
  rt.Hosts.share('T', null, null, ['app:/data/a b/n.txt']);
  expect(holds().at(-1).device).toEqual({ capability: 'share', args: { title: 'T', text: null, url: null, files: ['app:/data/a b/n.txt'], anchor: null } });
  rt.Hosts.share(null, 'x', null, undefined);
  expect(holds().at(-1).device.args.files).toEqual([]);
  rt.Hosts.share(null, 'x', null, ['#card']);
  rt.Hosts.share(null, null, null, ['app:/data/a/n.txt']);
  rt.Hosts.share(null, null, null, ['/etc/passwd']);
  rt.Hosts.share(null, null, null, []);
  expect(rt.journal.filter(l => l.includes('refused')).map(l => l.replace(/^t=\d+ /, ''))).toEqual([
    'share: refused: a picture of an element is not available on the web',
    "share: refused: app:/data/a/n.txt is outside the app's fs.read grants",
    "share: refused: /etc/passwd is neither an app:/ file nor an element's #id",
    'share: refused: needs text=, url= or files=',
  ]);
});

test.each(['js', 'wasm'])('%s journals a file share once when its adapter loads or refuses', async target => {
  const js = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const wasm = readFileSync(new URL('../web/wasm/commit.js', import.meta.url), 'utf8');
  const assignment = glueNode(js, node => node.type === 'AssignmentExpression'
    && node.left.object?.name === 'Hosts' && node.left.property?.name === 'share' && node);
  const command = glueNode(wasm, node => node.type === 'IfStatement'
    && node.test.type === 'BinaryExpression' && node.test.left.object?.name === 'op'
    && node.test.left.property?.name === 'name' && node.test.right.value === 'share' && node.consequent);
  const files = ['app:/data/a b/n.txt'];
  for (const outcome of ['load failure', 'adapter failure', 'shared', 'dismissed']) {
    const lines = [], calls = [], pending = new Set();
    const load = () => outcome === 'load failure' ? Promise.reject(new TypeError('load failed')) : Promise.resolve({
      share: async (details, paths) => {
        calls.push({ details, paths });
        if (outcome === 'adapter failure') throw Object.assign(new Error('refused'), { name: 'NotAllowedError' });
        return `share: ${outcome}`;
      },
    });
    const bindings = {
      Hosts: {}, clock: { agent: false }, Element: class {}, navigator: { share() {} },
      say: line => lines.push(line), log: line => lines.push(line),
      coversPath, appGrantSet: () => GRANTS, glue: load, picker: load,
      counted: p => { pending.add(p); p.then(() => pending.delete(p), () => pending.delete(p)); },
      inflight: pending, agentMode: false, writeIn: value => value, readOut: value => value,
      host: { wasm: { exact_command: () => JSON.stringify({ present: true, files: files.map(path => ({ path })) }) } },
      op: { args: ['Title', 'Text', null, files] },
    };
    new Function(...Object.keys(bindings), target === 'js'
      ? assignment + '; Hosts.share(...op.args);' : command)(...Object.values(bindings));
    expect(pending.size, `${target}: ${outcome}`).toBe(1);
    await Promise.allSettled([...pending]);
    expect(lines, `${target}: ${outcome}`).toEqual([outcome === 'load failure'
      ? 'share: refused: TypeError' : outcome === 'adapter failure' ? 'share: refused: NotAllowedError' : `share: ${outcome}`]);
    expect(pending.size, `${target}: ${outcome}`).toBe(0);
    expect(calls, `${target}: ${outcome}`).toEqual(outcome === 'load failure' ? [] : [{
      details: { title: 'Title', text: 'Text', url: null }, paths: files.map(path => ({ path })),
    }]);
  }
});

test.each(['js', 'wasm'])('%s retries a refused picker load and shares with the cached adapter', async target => {
  const js = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const wasm = readFileSync(new URL('../web/wasm/commit.js', import.meta.url), 'utf8');
  const glueSource = readFileSync(new URL('../web/glue.js', import.meta.url), 'utf8');
  const assignment = glueNode(js, node => node.type === 'AssignmentExpression'
    && node.left.object?.name === 'Hosts' && node.left.property?.name === 'share' && node);
  const command = glueNode(wasm, node => node.type === 'IfStatement'
    && node.test.type === 'BinaryExpression' && node.test.left.object?.name === 'op'
    && node.test.left.property?.name === 'name' && node.test.right.value === 'share' && node.consequent);
  const lines = [], shared = [], pending = new Set(), files = ['app:/data/a b/n.txt'];
  let attempts = 0, installs = 0;
  const adapter = { at() { return this; }, share: async (details, paths) => { shared.push({ details, paths }); return 'share: shared'; } };
  const install = () => { installs++; return adapter; };
  const load = () => ++attempts === 1 ? Promise.reject(new TypeError('network failed')) : Promise.resolve(install);
  const bindings = {
    Hosts: {}, clock: { agent: false }, Element: class {}, navigator: { share() {} },
    say: line => lines.push(line), log: line => lines.push(line),
    coversPath, appGrantSet: () => GRANTS, loadAfterPaint: load,
    loadOnce, loadPicker: load, x: () => ({ picker: install }), data: { appId: 'retry' },
    counted: p => { pending.add(p); p.then(() => pending.delete(p), () => pending.delete(p)); },
    inflight: pending, agentMode: false, writeIn: value => value, readOut: value => value,
    host: { incarnation: 1, wasm: { exact_command: () => JSON.stringify({ present: true, files: files.map(path => ({ path })) }) } },
    op: { args: ['Title', 'Text', null, files] },
  };
  const loader = target === 'js' ? glueDeclarations(js, ['loads', 'glue'])
    .replace("import(new URL('./picker-glue.js', import.meta.url).href)", 'loadPicker()') : glueDeclarations(glueSource, ['picker']);
  const run = new Function(...Object.keys(bindings), loader + (target === 'js'
    ? assignment + '; return () => Hosts.share(...op.args);' : '; return () => {' + command + '};'))(...Object.values(bindings));
  run(); run();
  await Promise.allSettled([...pending]);
  expect(lines).toEqual(['share: refused: TypeError', 'share: refused: TypeError']);
  expect(attempts).toBe(1);
  run();
  await Promise.allSettled([...pending]);
  run();
  await Promise.allSettled([...pending]);
  expect(lines).toEqual(['share: refused: TypeError', 'share: refused: TypeError', 'share: shared', 'share: shared']);
  expect(attempts).toBe(2);
  expect(installs).toBe(1);
  expect(shared).toEqual(Array.from({ length: 2 }, () => ({
    details: { title: 'Title', text: 'Text', url: null }, paths: files.map(path => ({ path })),
  })));
  expect(pending.size).toBe(0);
});

test.each(['js', 'wasm'])('%s retries document glue after a refused load or install', async target => {
  const js = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const wasm = readFileSync(new URL('../web/glue.js', import.meta.url), 'utf8');
  for (const failure of ['load', 'install']) {
    let attempts = 0, installs = 0;
    const refused = new TypeError('unavailable'), adapter = { at() { return this; } };
    const documents = { keeping() {}, install() { if (++installs === 1 && failure === 'install') throw refused; return adapter; } };
    const load = () => ++attempts === 1 && failure === 'load' ? Promise.reject(refused) : Promise.resolve(documents);
    const bindings = { x: () => ({ documents }), data: { appId: 'retry' }, appGrantSet: () => GRANTS,
      loadOnce, loadDocuments: load, loadAfterPaint: load, globalThis: { exact: { compat: { inputs: { app: 'retry' } } } },
      host: { incarnation: 1 }, log() {}, say() {} };
    const source = target === 'js' ? glueDeclarations(js, ['loads', 'docs'])
      .replace("import(new URL('./documents-glue.js', import.meta.url).href)", 'loadDocuments()') : glueDeclarations(wasm, ['documentsGlue']);
    const run = new Function(...Object.keys(bindings), source + '; return ' + (target === 'js' ? 'docs' : 'documentsGlue'))(...Object.values(bindings));
    const first = run(), concurrent = run();
    expect(await Promise.allSettled([first, concurrent])).toEqual([
      { status: 'rejected', reason: refused }, { status: 'rejected', reason: refused },
    ]);
    expect(attempts).toBe(1);
    expect(await run()).toBe(adapter);
    expect(await run()).toBe(adapter);
    expect(attempts).toBe(2);
    expect(installs).toBe(failure === 'load' ? 1 : 2);
  }
});

// A picker or document glue that failed to load (offline, or a chunk a deploy removed) sent nothing: a file input's
// change, a saveFile, a document picker and requestPermission left their element waiting for a cancel that never came.
test('a glue that fails to load cancels what its caller waits for and journals why', async () => {
  const js = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const refused = new TypeError('Failed to fetch dynamically imported module');
  const heard = [], lines = [], escaped = [], Hosts = {}, OnHooks = {};
  const el = { isConnected: true, listeners: {}, addEventListener(type, f) { (this.listeners[type] ??= []).push(f); },
    dispatchEvent(ev) { heard.push(ev.type === 'change' ? 'change ' + ev.detail : ev.type); } };
  const bindings = {
    Hosts, OnHooks, loadOnce, appGrantSet: () => GRANTS, coversPath, data: { appId: 'failed' }, x: () => ({}),
    clock: { agent: false }, say: line => lines.push(line), inflight: { n: 0 }, viewId: () => 1, Views: new Map(),
    liveById: () => el, reportPlace: () => '', ruledStartIn: (_, v) => v, Event: class { constructor(type) { this.type = type; } },
    CustomEvent: class { constructor(type, init) { this.type = type; this.detail = init?.detail; } },
    showSaveFilePicker: () => new Promise(() => {}), loadPicker: () => Promise.reject(refused),
    // What escapes the command: without the fix, the load's rejection, and no cancel.
    counted: p => Promise.resolve(p).catch(e => { escaped.push(e?.name ?? String(e)); }),
  };
  const source = glueDeclarations(js, ['loads', 'glue', 'docs', 'byId', ...(/\bconst failed =/.test(js) ? ['failed'] : [])])
    .replace("import(new URL('./picker-glue.js', import.meta.url).href)", 'loadPicker()')
    .replace("import(new URL('./documents-glue.js', import.meta.url).href)", 'loadPicker()');
  const pick = (node, name) => glueNode(js, n => n.type === 'AssignmentExpression' && n.left.object?.name === node && n.left.property?.name === name && n);
  const pickers = glueNode(js, n => n.type === 'ForOfStatement' && n.right.callee?.property?.name === 'entries' && n.right.arguments?.[0]?.name === 'PICKERS' && n);
  const PICKERS = glueDeclarations(js, ['PICKERS']);
  const body = [pick('OnHooks', 'file'), pick('Hosts', 'saveFile'), PICKERS, pickers, pick('Hosts', 'requestPermission')].join(';\n');
  new Function(...Object.keys(bindings), source + ';\n' + body)(...Object.values(bindings));
  const settle = () => new Promise(r => setTimeout(r, 0));
  OnHooks.file(el, 'change', () => {});
  el.listeners.change[0]({ isTrusted: true });
  await settle();
  Hosts.saveFile('save', 'app:/data/a b/n.txt', 'n.txt');
  await settle();
  const had = globalThis.showOpenFilePicker;
  globalThis.showOpenFilePicker = () => {};
  Hosts.showOpenFilePicker('open');
  await settle();
  globalThis.showOpenFilePicker = had;
  Hosts.requestPermission('keep', 'doc:/1/n.txt', 'read');
  await settle();
  expect(escaped).toEqual([]);
  expect(heard).toEqual(['cancel', 'cancel', 'cancel', 'change denied']);
  expect(lines.map(l => l.replace(/^t=\d+ /, ''))).toEqual([
    'picker: refused: TypeError', 'saveFile: refused: TypeError', 'showOpenFilePicker: refused: TypeError', 'requestPermission: refused: TypeError',
  ]);
});

test('a memoized load shares its promise and forgets a synchronous or asynchronous refusal', async () => {
  for (const failure of ['throw', 'reject']) {
    const cache = {}, refused = new TypeError('network failed'), adapter = {};
    let attempts = 0;
    const load = () => { if (++attempts === 1) { if (failure === 'throw') throw refused; return Promise.reject(refused); } return adapter; };
    const first = loadOnce(cache, 'module', load);
    expect(loadOnce(cache, 'module', load)).toBe(first);
    expect(await Promise.allSettled([first])).toEqual([{ status: 'rejected', reason: refused }]);
    expect(cache.module).toBeNull();
    const next = loadOnce(cache, 'module', load);
    expect(await next).toBe(adapter);
    expect(loadOnce(cache, 'module', load)).toBe(next);
    expect(attempts).toBe(2);
  }
  const cache = {}, replacement = Promise.resolve('newer');
  let reject;
  const first = loadOnce(cache, 'module', () => new Promise((_, no) => { reject = no; }));
  await Promise.resolve();
  cache.module = replacement;
  reject(new Error('old load'));
  await Promise.allSettled([first]);
  expect(cache.module).toBe(replacement);
});

test('a pieces editor retries its load and retains the installed module', async () => {
  const source = readFileSync(new URL('./pieces.js', import.meta.url), 'utf8');
  let attempts = 0, installed = 0;
  const pending = [], lines = [], inflight = { n: 0 }, el = { isConnected: true };
  const bindings = {
    loadOnce: (...args) => { const p = loadOnce(...args); pending.push(p); return p; },
    load: () => ++attempts === 1 ? Promise.reject(new TypeError('network')) : Promise.resolve(),
    requestAnimationFrame() {}, globalThis: { exact: { installMarkupEditor: () => installed++ } },
    Owner: null, onEnd() {}, onMount: f => f(), inflight, Hosts: {}, say: line => lines.push(line), viewId: () => 1,
  };
  const mde = new Function(...Object.keys(bindings), glueDeclarations(source, [source.includes('const loads =') ? 'loads' : 'Editor', 'mde'])
    .replace("import('./markup-editor.js')", 'load()') + '; return mde;')(...Object.values(bindings));
  const settle = async () => { await Promise.allSettled(pending.splice(0)); for (let i = 0; inflight.n && i < 10; i++) await Promise.resolve(); expect(inflight.n).toBe(0); };
  mde(el); mde(el); await settle();
  expect(lines).toEqual(['markup editor: network', 'markup editor: network']);
  expect(attempts).toBe(1);
  const refused = bindings.Hosts.format(1, 'bold');
  expect(refused).toBeInstanceOf(Promise);
  await expect(refused).rejects.toThrow('markup editor: unavailable');
  mde(el); await settle();
  mde(el); await settle();
  expect(attempts).toBe(2);
  expect(installed).toBe(2);
});

test.each(['fs', 'sqlite', 'documents'])('storage retries a refused %s adapter in its owner checkpoint', async kind => {
  const source = readFileSync(new URL('../web/storage.js', import.meta.url), 'utf8');
  let attempts = 0, factories = 0;
  const owner = {}, backend = { readFile: () => 'contents', open: () => ({ close: async () => {} }) };
  const factory = () => { factories++; return backend; };
  const documents = { keeping() {}, files: factory };
  const bindings = { loadOnce, knownFolderPath: () => false, agentReads: [], directories: [],
    loadModule: () => ++attempts === 1 ? Promise.reject(new TypeError('network')) : Promise.resolve({ createFileSystem: factory, createSqlite: factory }),
    globalThis: { exact: { documents } }, window: {} };
  const create = new Function(...Object.keys(bindings), glueDeclarations(source, ['fileFactory', 'sqliteFactory', 'toldAgent', 'createStorage'])
    .replace("import('./storage-fs.js')", 'loadModule()').replace("import('./storage-sqlite.js')", 'loadModule()')
    .replace("import('./documents-glue.js')", 'loadModule()') + '; return createStorage;')(...Object.values(bindings));
  const store = create({ Error, Promise, structuredClone }, { appId: 'retry' }, () => owner, 'store-key');
  const call = () => kind === 'sqlite' ? store.capability.sqlite.open('app:/data/db') : store.capability.fs.readFile(kind === 'documents' ? 'doc:/file' : 'app:/data/file');
  for (let i = 0; i < 3; i++) {
    const result = Promise.allSettled([call()]);
    await store.deliver(owner);
    const [outcome] = await result;
    expect(outcome.status).toBe(i === 0 ? 'rejected' : 'fulfilled');
    if (i === 0) expect(outcome.reason.message).toBe('network');
    else if (kind === 'sqlite') expect(outcome.value.execute).toBeFunction();
    else expect(outcome.value).toBe('contents');
  }
  expect(attempts).toBe(2);
  expect(factories).toBe(1);
});

test('wasm GPU and geometry loads retry after a refusal', async () => {
  const { retryTransient, isTransientLoadError, isModuleFetchError, classifyScriptError, nextTry, armOnline, clearOnline, watchOnline } = await import('../web/load-once.js');
  const glue = readFileSync(new URL('../web/glue.js', import.meta.url), 'utf8');
  const boot = readFileSync(new URL('../web/wasm/boot.js', import.meta.url), 'utf8');
  // Geometry: a failed load clears geometryLoading so the next trigger retries.
  {
    let attempts = 0, installed = 0, settled = 0;
    const host = {}, lines = [], geometry = {};
    const bindings = { loadOnce, host, root: {}, requestAnimationFrame: resolve => resolve(),
      settleGeometry: () => { expect(host.geometry).toBe(geometry); settled++; },
      console: { error: (...args) => lines.push(args) },
      globalThis: { exact: { pendingSurfaces: [{}] } },
      loadAfterPaint: () => ++attempts === 1 ? Promise.reject(new TypeError('network')) : Promise.resolve(() => { installed++; return geometry; }),
    };
    const run = new Function(...Object.keys(bindings), glueDeclarations(boot, ['loadGeometry']) + '; return loadGeometry')(...Object.values(bindings));
    run(); run(); await host.geometryLoading;
    expect(lines.length).toBe(1);
    expect(host.geometryLoading).toBeNull();
    expect(attempts).toBe(1);
    expect(settled).toBe(0);
    run(); run(); await host.geometryLoading;
    run(); await host.geometryLoading;
    expect(attempts).toBe(2);
    expect(installed).toBe(1);
    expect(settled).toBe(1);
    expect(lines.length).toBe(1);
  }
  // GPU: real loadAfterPaint script.onerror rejection retries on transient 503 with ?try=N and fails fast on permanent 404.
  {
    const origFetch = globalThis.fetch;
    globalThis.fetch = async () => new Response('', { status: 503 });
    try {
      let attempts = 0;
      const files = [], host = {}, lines = [], exact = { pendingSurfaces: [{}] };
      const loadAfterPaint = new Function('URL', 'baseURL', 'globalThis', 'document',
        glueDeclarations(glue, ['loadAfterPaint']).replaceAll('import.meta.url', 'baseURL') + '; return loadAfterPaint;')(
        URL, 'https://exact.test/glue.js', { exact }, {
          createElement: () => ({ remove() {} }),
          head: { append(script) {
            files.push(new URL(script.src).pathname + new URL(script.src).search);
            queueMicrotask(() => { if (++attempts <= 2) script.onerror(); else { exact.gpu = {}; script.onload(); } });
          } },
        });
      const bindings = { loadOnce, retryTransient: (fn, o) => retryTransient(fn, { ...o, delays: [0, 0, 0] }),
        isTransientLoadError, isModuleFetchError, classifyScriptError, nextTry, armOnline, clearOnline, watchOnline, host, console: { error: (...args) => lines.push(args) },
        globalThis: { exact }, loadAfterPaint };
      const run = new Function(...Object.keys(bindings), glueDeclarations(glue, ['loadGpuIfNeeded']) + '; return loadGpuIfNeeded')(...Object.values(bindings));
      run(); run(); await host.gpuLoading;
      expect(attempts).toBe(3);
      expect(files).toEqual(['/gpu-glue.js', '/gpu-glue.js?try=1', '/gpu-glue.js?try=2']);
      expect(lines.length).toBe(0);
    } finally { globalThis.fetch = origFetch; }
  }
  // Permanent 404 on loadAfterPaint fails fast without retries or online re-arm, and sets gpuFailedPermanent.
  {
    const origFetch = globalThis.fetch;
    globalThis.fetch = async () => new Response('', { status: 404 });
    try {
      let attempts = 0;
      const host = {}, lines = [], online = new Set(), exact = { pendingSurfaces: [{}] };
      const loadAfterPaint = new Function('URL', 'baseURL', 'globalThis', 'document',
        glueDeclarations(glue, ['loadAfterPaint']).replaceAll('import.meta.url', 'baseURL') + '; return loadAfterPaint;')(
        URL, 'https://exact.test/glue.js', { exact }, {
          createElement: () => ({ remove() {} }),
          head: { append(script) { attempts++; queueMicrotask(() => script.onerror()); } },
        });
      const bindings = { loadOnce, retryTransient: (fn, o) => retryTransient(fn, { ...o, delays: [0, 0, 0] }),
        isTransientLoadError, isModuleFetchError, classifyScriptError, nextTry,
        armOnline: (s, k, fn) => { if (!s[k]) { s[k] = fn; online.add(fn); } },
        clearOnline: (s, k) => { if (s[k]) { online.delete(s[k]); s[k] = null; } },
        watchOnline, host, console: { error: (...args) => lines.push(args) }, globalThis: { exact }, loadAfterPaint };
      const run = new Function(...Object.keys(bindings), glueDeclarations(glue, ['loadGpuIfNeeded']) + '; return loadGpuIfNeeded')(...Object.values(bindings));
      run(); await host.gpuLoading;
      run(); await host.gpuLoading;
      expect(attempts).toBe(1);
      expect(host.gpuFailedPermanent).toBe(true);
      expect(online.size).toBe(0);
      expect(lines.length).toBe(1);
    } finally { globalThis.fetch = origFetch; }
  }
  // A script that resolves without registering exact.gpu fails permanently instead of caching undefined.
  {
    let attempts = 0;
    const host = {}, lines = [], exact = { pendingSurfaces: [{}] };
    const bindings = { loadOnce, retryTransient: (fn, o) => retryTransient(fn, { ...o, delays: [0, 0, 0] }),
      isTransientLoadError, isModuleFetchError, classifyScriptError, nextTry, armOnline, clearOnline, watchOnline,
      host, console: { error: (...args) => lines.push(args) }, globalThis: { exact },
      loadAfterPaint: () => { attempts++; return Promise.resolve(undefined); } };
    const run = new Function(...Object.keys(bindings), glueDeclarations(glue, ['loadGpuIfNeeded']) + '; return loadGpuIfNeeded')(...Object.values(bindings));
    await run();
    expect(attempts).toBe(1);
    expect(host.gpuLoading).toBeNull();
    expect(host.gpuFailedPermanent).toBe(true);
    expect(lines.length).toBe(1);
  }
  // Exhausted transient error arms at most one online listener across repeated triggers and clears gpuLoading.
  {
    let attempts = 0;
    const host = {}, lines = [], online = new Set(), exact = { pendingSurfaces: [{}] };
    const loadAfterPaint = () => { attempts++; return Promise.reject(Object.assign(new Error('host module loader failed: ./gpu-glue.js'), { transient: true })); };
    const bindings = { loadOnce, retryTransient: (fn, o) => retryTransient(fn, { ...o, delays: [0, 0, 0] }),
      isTransientLoadError, isModuleFetchError, classifyScriptError, nextTry,
      armOnline: (s, k, fn) => { if (!s[k]) { s[k] = fn; online.add(fn); } },
      clearOnline: (s, k) => { if (s[k]) { online.delete(s[k]); s[k] = null; } },
      watchOnline, host, console: { error: (...args) => lines.push(args) }, globalThis: { exact }, loadAfterPaint };
    const run = new Function(...Object.keys(bindings), glueDeclarations(glue, ['loadGpuIfNeeded']) + '; return loadGpuIfNeeded')(...Object.values(bindings));
    run(); await host.gpuLoading;
    run(); await host.gpuLoading;
    expect(attempts).toBe(8);
    expect(host.gpuLoading).toBeNull();
    expect(online.size).toBe(1);
    expect(lines.length).toBe(2);
  }
});

test('a wasm textarea leaves pending after a rejected editor load and installs on retry', async () => {
  const source = readFileSync(new URL('../web/wasm/views.js', import.meta.url), 'utf8');
  class TextArea { isConnected = true; dataset = { view: '1' }; getAttribute(name) { return name === 'markup' ? 'markdown' : null; } hasAttribute() { return false; } }
  const el = new TextArea(), host = {}, markupPending = new WeakSet(), pending = [], errors = [];
  let attempts = 0, installed = 0;
  const bindings = { loadOnce: (...args) => { const p = loadOnce(...args); pending.push(p); return p; },
    host, moduleReady: Promise.resolve(), HTMLTextAreaElement: TextArea, markupPending, composing: new WeakSet(),
    views: new Map([[1, el]]), retiredViews: new Set(), console: { error: (...args) => errors.push(args) },
    loadAfterPaint: () => ++attempts === 1 ? Promise.reject(new TypeError('network')) : Promise.resolve(() => installed++),
  };
  const run = new Function(...Object.keys(bindings), glueDeclarations(source, ['syncMarkup']) + '; return syncMarkup;')(...Object.values(bindings));
  run(el); run(el);
  await Promise.allSettled(pending.splice(0)); await Promise.resolve();
  expect(markupPending.has(el)).toBe(false);
  expect(errors.length).toBe(1);
  run(el);
  await Promise.allSettled(pending.splice(0)); await Promise.resolve();
  expect(installed).toBe(1);
  expect(markupPending.has(el)).toBe(false);
  expect(attempts).toBe(2);
});

test('a failed wasm module script leaves no element behind', async () => {
  const source = readFileSync(new URL('../web/glue.js', import.meta.url), 'utf8');
  const scripts = [], exact = {};
  let attempts = 0;
  const bindings = { URL, baseURL: 'https://exact.test/glue.js', globalThis: { exact },
    document: { createElement: () => ({ remove() { scripts.splice(scripts.indexOf(this), 1); } }),
      head: { append(script) { scripts.push(script); queueMicrotask(() => { if (++attempts === 1) script.onerror(); else { exact.picker = {}; script.onload(); } }); } } },
  };
  const load = new Function(...Object.keys(bindings), glueDeclarations(source, ['loadAfterPaint']).replaceAll('import.meta.url', 'baseURL') + '; return loadAfterPaint;')(...Object.values(bindings));
  expect((await Promise.allSettled([load('./picker-glue.js', 'picker')]))[0].status).toBe('rejected');
  expect(scripts.length).toBe(0);
  expect(await load('./picker-glue.js', 'picker')).toBe(exact.picker);
  expect(await load('./picker-glue.js', 'picker')).toBe(exact.picker);
  expect(attempts).toBe(2);
});

// One malformed line refuses the whole declaration here as in the runner
// (save_file.rs pins this JSON as `normalized_json` writes it).
test('a grant declaration with a malformed line admits no path', () => {
  const broken = createGrantSet(JSON.parse('{"version":1,"entries":[[1,"fs.read \\"app:/data/a b\\"",["fs-read","app:","data","a b"],null],[2,"fs.write relative",null,"`relative` must be an absolute, resolved path"]],"error":"the app\'s grants did not parse: line 2: `relative` must be an absolute, resolved path","seal":"3f46888c301bd92e"}'));
  expect(grantError(broken)).toBeTruthy();
  expect(coversPath(broken, 'fs.read', 'app:/data/a b/n.txt')).toBe(false);
  expect(coversPath(GRANTS, 'fs.read', 'app:/data/a b/n.txt')).toBe(true);
});

// The web glue (picker-glue.js) reads each app file into a File named by
// its last segment and typed by its extension, and shares where
// `navigator.canShare` takes them; a fake navigator stands in.
test('app files reach navigator.share as typed Files, guarded by canShare', async () => {
  globalThis.exact ??= {};
  await import(`../web/picker-glue.js?share=${Date.now()}`);
  const api = globalThis.exact.picker({ appId: 'test.share', dispatch() {}, pickedPath: async () => 'app:/tmp/picked/1.png', log() {} });
  await api.answer(5, [{ name: 'card.png', bytes: btoa('png') }]);
  const was = Object.getOwnPropertyDescriptor(globalThis, 'navigator'), shared = [];
  let takes = true, fails = null;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, writable: true, value: {
    canShare: d => takes && d.files.every(f => f instanceof File),
    share: async d => { if (fails) throw Object.assign(new Error(fails), { name: fails }); shared.push(d); },
  } });
  try {
    const picked = [{ path: 'app:/tmp/picked/1.png' }];
    expect(await api.share({ title: 'T', text: null, url: null }, picked)).toBe('share: shared');
    expect(Object.keys(shared[0])).toEqual(['title', 'files']);
    expect(shared[0].files.map(f => [f.name, f.type, f.size])).toEqual([['1.png', 'image/png', 3]]);
    fails = 'AbortError';
    expect(await api.share({ title: 'T' }, picked)).toBe('share: dismissed');
    fails = 'NotAllowedError';
    expect(await api.share({ title: 'T' }, picked)).toBe('share: refused: NotAllowedError');
    takes = false;
    expect(await api.share({ title: 'T' }, picked)).toBe('share: refused: this browser cannot share these files');
    expect(await api.share({}, [{ path: 'app:/data/missing.txt' }])).toBe('share: refused: this page has no app files');
    expect(shared.length).toBe(1);
  } finally { Object.defineProperty(globalThis, 'navigator', was); }
});

// These tables run in separate Rust, bundled-JS and lazy-glue artifacts.
// Check every entry in both directions so adding a type to only one fails.
test('picker admission and delivery agree on every filename MIME type', async () => {
  const rust = readFileSync(new URL('../../runner/src/runner/picker.rs', import.meta.url), 'utf8');
  const body = rust.slice(rust.indexOf('const MIME_TYPES'), rust.indexOf('/// Whether `accept`'));
  const native = Object.fromEntries([...body.matchAll(/\("([a-z0-9]+)", "([^"]+)"\)/g)].map(([, ext, mime]) => [ext, mime]));
  const js = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const table = new Function(glueDeclarations(js, ['MIME']) + '; return MIME;')();
  const source = readFileSync(new URL('../web/picker-glue.js', import.meta.url), 'utf8');
  const bodyJS = glueDeclarations(source, ['typeFor']);
  const typeFor = new Function(bodyJS + '; return typeFor;')();
  const delivered = Object.fromEntries([...bodyJS.matchAll(/\b(\w+): '/g)].map(([, ext]) => [ext, typeFor('file.' + ext)]));
  const sharedSource = readFileSync(new URL('../web/load-once.js', import.meta.url), 'utf8');
  const sharedTable = new Function(glueDeclarations(sharedSource, ['PICKED_MIME']) + '; return PICKED_MIME;')();
  expect(Object.keys(native).length).toBeGreaterThan(30);
  expect(table).toEqual(native);
  expect(delivered).toEqual(native);
  expect(sharedTable).toEqual(native);
  globalThis.exact ??= {};
  await import('../web/picker-glue.js');
  const sent = [];
  const picker = exact.picker({appId: 'mime-test', pickedPath: name => 'app:/tmp/picked/' + name,
    dispatch: (id, kind, payload) => sent.push(payload), log() {}});
  for (const [ext, mime] of Object.entries(native)) {
    const name = 'file.' + ext.toUpperCase();
    await picker.answer(1, [{name, bytes: btoa('fixture')}]);
    expect(sent.at(-1).split('\t')[2].split(';', 1)[0], name).toBe(mime);
    expect(accepts([mime], name, table[ext])).toBe(true);
    expect(accepts([mime.split('/')[0] + '/*'], name, table[ext])).toBe(true);
  }
  for (const name of ['unknown.xyz', 'png', 'file.constructor', 'file.__proto__'])
    expect(typeFor(name)).toBe('application/octet-stream');
});

test('agent TIFF and Markdown picks deliver the type admitted by their names', async () => {
  globalThis.exact ??= {};
  await import('../web/picker-glue.js');
  const sent = [];
  const picker = exact.picker({appId: 'mime-test', pickedPath: name => 'app:/tmp/picked/' + name,
    dispatch: (id, kind, payload) => sent.push(payload), log() {}});
  await picker.answer(1, ['scan.tiff', 'scan.TIF', 'notes.markdown'].map(name => ({name, bytes: btoa('fixture')})));
  expect(sent[0].split('\n').map(line => line.split('\t')[2])).toEqual(['image/tiff', 'image/tiff', 'text/markdown']);
});

// A pasted transfer whose file items each give their own File, as a browser's do.
const pasteTransfer = (...files) => ({ files, items: files.map((file) => ({ kind: 'file', getAsFile: () => file })) });
// A dropped file item: its own File, none for a folder in some browsers, and its entry.
const dropItem = (file, entry = null) => ({ kind: 'file', type: '', getAsFile: () => file, webkitGetAsEntry: () => entry, getAsFileSystemHandle: () => Promise.resolve(null) });
const folderEntry = (name) => ({ isDirectory: true, name, createReader: () => ({ readEntries: cb => cb([]) }) });
// The wasm target's one kind 38 for a drop of `transfer` on a zone: its kind, point line, `[path, name, type, size]` files and types.
async function droppedOnZone(docs, transfer) {
  const { dragEvent } = await import('../web/drag-in.js');
  const fired = [], zone = { isConnected: true, getAttribute: () => null, closest: () => null, contains: () => true };
  let pending;
  const ev = { target: zone, clientX: 10, clientY: 20, preventDefault() {}, stopPropagation() {}, dataTransfer: { types: ['Files'], getData: () => '', ...transfer } };
  dragEvent('drop', zone, ev, { fire: (kind, line) => fired.push([kind, line]), line: () => '1,2,10,20', live: () => true, track: p => { pending = p; }, glue: () => docs, say: () => {} });
  await pending;
  expect(fired.length).toBe(1);
  const [pointLine, jsonLine] = fired[0][1].split('\n');
  const [files, , , types] = JSON.parse(jsonLine);
  return [fired[0][0], pointLine, files, types];
}
// The same drop as the wasm target's first, before its input glue loads (`wasm/early-drag.js`): its files and types.
async function droppedEarly(docs, transfer) {
  const vm = await import('node:vm');
  const src = readFileSync(new URL('../web/wasm/early-drag.js', import.meta.url), 'utf8')
    .replace(/\bexport\s+(?=(?:async\s+)?(?:function|const|let|var|class)\b)/g, '');
  const body = src.slice(src.indexOf('const PRE_INPUT_GUARD'), src.indexOf('const earlyStateOf ='));
  const ctx = vm.createContext({ encoder: new TextEncoder(), log() {}, File, Promise, Set, Map, Symbol, URL, JSON, String, Boolean, Array, Error, Object });
  ctx.globalThis = ctx;
  const fired = [];
  let pending;
  const ev = { preventDefault() {}, stopPropagation() {}, dataTransfer: { types: ['Files'], getData: () => '', ...transfer } };
  vm.runInContext(`${body}\nearlyDeliverDrop;`, ctx)(null, ev, { line: '1,2,10,20', rule: { kind: 'omitted', tokens: [] }, reject: [], lift: null },
    { fire: (kind, line) => fired.push([kind, line]), live: () => true, track: p => { pending = p; }, glue: () => docs, say: () => {} });
  await pending;
  expect(fired.map(([kind]) => kind)).toEqual([38]);
  const [files, , , types] = JSON.parse(fired[0][1].split('\n')[1]);
  return [files, types];
}

test('dropped and pasted files carry Picked metadata, fallback types, folders, and omit unreadable sizes', async () => {
  globalThis.exact ??= {};
  await import('../web/documents-glue.js');
  const logs = [];
  const docs = exact.documents.install({ dispatch() {}, log: line => logs.push(line), openFile: () => false });
  const browserTyped = new File(['hello'], 'raw.bin', { type: 'text/csv;charset=utf-8' });
  const knownEmpty = new File(['# title'], 'notes.MD', { type: '' });
  const unknownEmpty = new File(['opaque'], 'blob.xyz', { type: '' });
  const unnamed = new File(['x'], '', { type: 'text/plain' });
  const badLeaf = new File(['x'], '../escape.txt', { type: 'text/plain' });
  const unreadable = { name: 'broken.txt', type: 'text/plain', size: -1 };
  const folderHandle = { kind: 'directory', name: 'photos.png', async queryPermission() { return 'granted'; } };
  const dropped = await docs.dropped(
    [null, null, null, folderHandle, null, null, null],
    [browserTyped, knownEmpty, unknownEmpty, new File(['ignored'], 'photos.png', { type: 'image/png' }), unreadable, unnamed, badLeaf],
  );
  // Nonempty browser File.type (including parameters) is preserved in Picked; empty type falls back to the table.
  expect(dropped.map(r => r.slice(1))).toEqual([
    ['raw.bin', 'text/csv;charset=utf-8', 5],
    ['notes.MD', 'text/markdown', 7],
    ['blob.xyz', 'application/octet-stream', 6],
    ['photos.png', '', 0],
  ]);
  for (const r of dropped) expect(r[0]).toMatch(/^doc:\/\d+\/[^/]+$/);
  expect(logs.some(l => l.includes('broken.txt') && l.includes('file size could not be read'))).toBe(true);
  expect(logs.some(l => l.startsWith('drop:') && l.includes('file has no valid name'))).toBe(true);

  // A dropped file's size and type are read once, so the record carries what was checked;
  // a name with a lone surrogate, which no wire carries whole, is left out.
  let sizeReads = 0, typeReads = 0;
  const shifting = new File(['a'], 'shifting.txt', { type: '' });
  Object.defineProperty(shifting, 'size', { get: () => [1, 1, -1][sizeReads++] });
  Object.defineProperty(shifting, 'type', { get: () => (typeReads++ ? 'x/changed' : '') });
  const lone = new File(['x'], 'a\uD800b.txt', { type: 'text/plain' });
  expect((await docs.dropped([null, null], [shifting, lone])).map(r => r.slice(1))).toEqual([['shifting.txt', 'text/plain', 1]]);
  expect([sizeReads, typeReads]).toEqual([1, 1]);
  expect(logs.some(l => l.startsWith('drop: a\uD800b.txt') && l.includes('file has no valid name'))).toBe(true);

  const pasted = exact.documents.pasted(pasteTransfer(unnamed, browserTyped, knownEmpty, unknownEmpty, unreadable, badLeaf), null);
  expect(pasted.map(r => r.slice(1))).toEqual(dropped.slice(0, 3).map(r => r.slice(1)));
  expect(logs.some(l => l.startsWith('paste:') && l.includes('broken.txt'))).toBe(true);
  expect(logs.some(l => l.startsWith('paste:') && l.includes('file has no valid name'))).toBe(true);
  expect(exact.documents.mint({ kind: 'file', name: '' })).toBeNull();

  // dropAccept matching keeps normalizing MIME parameters separately from Picked.type.
  const { mimeOfFile } = await import('../web/drag-in.js');
  expect(mimeOfFile(browserTyped)).toBe('text/csv');

  // JS target OnHooks.pasted appends the three `none` (null) media fields for Picked.
  const jsPasted = rt.OnHooks.pasted({
    clipboardData: pasteTransfer(browserTyped, knownEmpty),
  }, '');
  expect(jsPasted.length).toBe(2);
  expect(jsPasted[0][0]).toMatch(/^doc:\/\d+\/raw\.bin$/);
  expect(jsPasted[0].slice(1)).toEqual(['raw.bin', 'text/csv;charset=utf-8', 5, null, null, null]);
  expect(jsPasted[1][0]).toMatch(/^doc:\/\d+\/notes\.MD$/);
  expect(jsPasted[1].slice(1)).toEqual(['notes.MD', 'text/markdown', 7, null, null, null]);
  // Unreadable-only paste skips dispatch (`false`); with plain text alongside, text still delivers (`[]`).
  expect(rt.OnHooks.pasted({ clipboardData: pasteTransfer(unreadable) }, '')).toBe(false);
  expect(rt.OnHooks.pasted({ clipboardData: pasteTransfer(unreadable) }, 'keep text')).toEqual([]);

  // Wasm target dragEvent (kind 38) carries `[path, name, type, size]` tuples in JSON.
  const folderFile = new File([], 'folder');
  const [kind, pointLine, wireFiles] = await droppedOnZone(docs, {
    items: [dropItem(knownEmpty), dropItem(folderFile, folderEntry('folder'))],
    files: [knownEmpty, folderFile],
  });
  expect([kind, pointLine]).toEqual([38, '1,2,10,20']);
  expect(wireFiles.map(r => r.slice(1))).toEqual([
    ['notes.MD', 'text/markdown', 7],
    ['folder', '', 0],
  ]);
  for (const r of wireFiles) expect(r[0]).toMatch(/^doc:\/\d+\//);
});

test("each dropped or pasted file is its own item's File, and one that fails leaves its siblings", async () => {
  globalThis.exact ??= {};
  await import('../web/documents-glue.js');
  const logs = [];
  const docs = exact.documents.install({ dispatch() {}, log: line => logs.push(line), openFile: () => false });
  // A folder item with no File: `files` then holds one File fewer than there are items
  const a = new File(['abc'], 'a.txt', { type: 'text/plain' }), b = new File(['x'.repeat(19)], 'b.png', { type: 'image/png' });
  const transfer = { items: [dropItem(null, folderEntry('folder')), dropItem(a), dropItem(b)], files: [a, b] };
  const expected = [['folder', '', 0], ['a.txt', a.type, 3], ['b.png', 'image/png', 19]];
  const [, , files, types] = await droppedOnZone(docs, transfer);
  expect([files.map(r => r.slice(1)), types]).toEqual([expected, ['files', 'image/png', 'text/plain']]);
  const [early, earlyTypes] = await droppedEarly(docs, transfer);
  expect([early.map(r => r.slice(1)), earlyTypes]).toEqual([expected, types]);
  expect(exact.documents.pasted(transfer, null).map(r => r.slice(1))).toEqual(expected);
  expect(logs.filter(l => l.includes('could not be read'))).toEqual([]);

  // A file that fails is journaled by the name read before it failed, or as "a file" when it has none to read
  let nameReads = 0;
  const fragile = { get name() { if (nameReads++) throw new Error('name read again'); return 'fragile.txt'; }, size: -1, type: '' };
  const nameless = { get name() { throw new Error('no name'); }, size: 1, type: '' };
  const ok = new File(['ok'], 'ok.txt', { type: 'text/plain' });
  expect((await docs.dropped([null, null, null], [fragile, nameless, ok])).map(r => r.slice(1))).toEqual([['ok.txt', ok.type, 2]]);
  expect(logs).toContain('drop: fragile.txt could not be read: file size could not be read');
  expect(logs).toContain('drop: a file could not be read: no name');
});

test('early paste before documents-glue loads mints synchronously, adopts handles, and applies refusal parity on JS and wasm', async () => {
  const { pasteFiles, EARLY_DOCS } = await import('../web/load-once.js');
  const savedDocs = globalThis.exact?.documents;
  const savedEarly = globalThis[EARLY_DOCS];
  globalThis.exact ??= {};
  delete globalThis.exact.documents;
  delete globalThis[EARLY_DOCS];
  const logs = [];
  const log = line => logs.push(line);
  try {
    const csv = new File(['a,b\n1,2'], 'early.csv', { type: 'text/csv;charset=utf-8' });
    const note = new File(['hello'], 'note.md', { type: '' });
    const unnamed = new File(['x'], '', { type: 'text/plain' });
    const unreadable = { name: 'bad.txt', type: 'text/plain', size: -1 };
    const dt = pasteTransfer(unnamed, csv, note);

    // Wasm path (pasteFiles without documents-glue loaded): omits unnamed file with a log, preserves siblings.
    const wasmEarly = pasteFiles(dt, null, 'caption', undefined, log, null);
    expect(wasmEarly).toEqual([
      ['doc:/1/early.csv', 'early.csv', 'text/csv;charset=utf-8', 7],
      ['doc:/2/note.md', 'note.md', 'text/markdown', 5],
    ]);
    expect(logs.some(l => l.includes('file has no valid name'))).toBe(true);

    // JS path (OnHooks.pasted without documents-glue loaded): omits unnamed file and mints the next valid handle.
    const jsEarly = rt.OnHooks.pasted({
      clipboardData: pasteTransfer(unnamed, new File(['js'], 'from-js.txt', { type: '' })),
    }, 'caption');
    expect(jsEarly).toEqual([
      ['doc:/3/from-js.txt', 'from-js.txt', 'text/plain', 2, null, null, null],
    ]);

    // Unnamed-only paste suppresses dispatch without caption and preserves caption when present.
    const unnamedOnly = pasteTransfer(unnamed);
    logs.length = 0;
    expect(pasteFiles(unnamedOnly, null, '', undefined, log, null)).toBeNull();
    expect(logs.some(l => l.includes('file has no valid name'))).toBe(true);
    expect(logs).toContain('paste: no file could be opened');
    expect(pasteFiles(unnamedOnly, null, 'caption', undefined, log, null)).toEqual([]);
    expect(rt.OnHooks.pasted({ clipboardData: unnamedOnly }, '')).toBe(false);
    expect(rt.OnHooks.pasted({ clipboardData: unnamedOnly }, 'caption')).toEqual([]);

    // Unreadable-only early paste logs refusal and suppresses dispatch on both wasm (null) and JS (false).
    const badDt = pasteTransfer(unreadable);
    logs.length = 0;
    expect(pasteFiles(badDt, null, '', undefined, log, null)).toBeNull();
    expect(logs.some(l => l.includes('bad.txt') && l.includes('file size could not be read'))).toBe(true);
    expect(logs).toContain('paste: no file could be opened');
    expect(pasteFiles(badDt, null, 'keep text', undefined, log, null)).toEqual([]);

    const beforeJournal = rt.journal.length;
    expect(rt.OnHooks.pasted({ clipboardData: badDt }, '')).toBe(false);
    expect(rt.journal.slice(beforeJournal).some(l => l.includes('paste: no file could be opened'))).toBe(true);
    expect(rt.OnHooks.pasted({ clipboardData: badDt }, 'keep text')).toEqual([]);

    // doc.keep apps refuse early file-only paste before IndexedDB counter block loads, while keeping plain text.
    const keepGrant = { entries: [[1, 'doc.keep', null, null]] };
    logs.length = 0;
    expect(pasteFiles(dt, null, '', undefined, log, keepGrant)).toBeNull();
    expect(logs).toContain('paste: its files came before the page could hold them');
    expect(logs).toContain('paste: no file could be opened');
    expect(pasteFiles(dt, null, 'plain text', undefined, log, keepGrant)).toEqual([]);

    // The name read at the paste is the one the glue adopts: it reads no pasted File's name again.
    let nameReads = 0;
    const fickle = new File(['fickle'], 'fickle.txt', { type: '' });
    Object.defineProperty(fickle, 'name', { get() { if (nameReads++) throw new Error('second name read'); return 'fickle.txt'; } });
    expect(pasteFiles(pasteTransfer(fickle), null, '', undefined, log, null)).toEqual([
      ['doc:/4/fickle.txt', 'fickle.txt', 'text/plain', 6],
    ]);

    // Loading a fresh documents-glue adopts the early handles so reads succeed and numbering continues without collision.
    await import(`../web/documents-glue.js?early=${Date.now()}`);
    expect(globalThis[EARLY_DOCS]).toBeUndefined();
    const docReadBody = '{"version":1,"entries":[[1,"fs.read doc:/",["fs-read","doc:"],null]],"error":null}';
    const docReadSeal = new TextEncoder().encode(docReadBody)
      .reduce((h, b) => BigInt.asUintN(64, (h ^ BigInt(b)) * 1099511628211n), 14695981039346656037n)
      .toString(16).padStart(16, '0');
    const docReadScope = createGrantSet({ ...JSON.parse(docReadBody), seal: docReadSeal });
    expect(grantError(docReadScope)).toBeNull();
    const fs = globalThis.exact.documents.files(docReadScope);
    expect(new TextDecoder().decode(await fs.readFile('doc:/1/early.csv'))).toBe('a,b\n1,2');
    expect(new TextDecoder().decode(await fs.readFile('doc:/3/from-js.txt'))).toBe('js');
    expect(new TextDecoder().decode(await fs.readFile('doc:/4/fickle.txt'))).toBe('fickle');
    const afterLoad = pasteFiles(pasteTransfer(new File(['next'], 'after.txt', { type: '' })), null, '', globalThis.exact.documents, log, null);
    expect(afterLoad).toEqual([['doc:/5/after.txt', 'after.txt', 'text/plain', 4]]);

    // A file whose metadata getter throws is logged and omitted without aborting siblings or caption,
    // and each surviving file's size/type getters are read at most once (both early and loaded paths).
    const makeThrowing = (prop) => {
      const f = new File(['x'], `throw-${prop}.txt`, { type: 'text/plain' });
      Object.defineProperty(f, prop, { get() { throw new DOMException(`bad ${prop}`, 'NotReadableError'); } });
      return f;
    };
    const onceFile = (name, size, type) => {
      let sizeReads = 0, typeReads = 0;
      const f = new File(['abcd'], name, { type });
      Object.defineProperty(f, 'size', { get() { if (++sizeReads > 1) throw new Error('second size read'); return size; } });
      Object.defineProperty(f, 'type', { get() { if (++typeReads > 1) throw new Error('second type read'); return type; } });
      return f;
    };
    const throwingDt = pasteTransfer(makeThrowing('size'), makeThrowing('type'), onceFile('once.txt', 4, 'text/plain'));
    // Loaded paste (wasm + JS):
    logs.length = 0;
    expect(pasteFiles(throwingDt, null, 'caption', globalThis.exact.documents, log, null)).toEqual([
      ['doc:/6/once.txt', 'once.txt', 'text/plain', 4],
    ]);
    expect(logs.some(l => l.includes('throw-size.txt') && l.includes('bad size'))).toBe(true);
    expect(logs.some(l => l.includes('throw-type.txt') && l.includes('bad type'))).toBe(true);
    const jsBefore = rt.journal.length;
    expect(rt.OnHooks.pasted({ clipboardData: pasteTransfer(makeThrowing('size'), onceFile('js-once.png', 9, '')) }, 'cap')).toEqual([
      ['doc:/7/js-once.png', 'js-once.png', 'image/png', 9, null, null, null],
    ]);
    expect(rt.journal.slice(jsBefore).some(l => l.includes('throw-size.txt') && l.includes('bad size'))).toBe(true);
    // Throwing-only paste with empty text suppresses dispatch; with caption preserves caption.
    const onlyThrow = pasteTransfer(makeThrowing('size'));
    logs.length = 0;
    expect(pasteFiles(onlyThrow, null, '', globalThis.exact.documents, log, null)).toBeNull();
    expect(logs.some(l => l.includes('throw-size.txt') && l.includes('bad size'))).toBe(true);
    expect(logs).toContain('paste: no file could be opened');
    expect(pasteFiles(onlyThrow, null, 'caption', globalThis.exact.documents, log, null)).toEqual([]);
    // Early paste (without documents-glue loaded) also isolates throwing getters and reads metadata once.
    const earlyLogs = [];
    expect(pasteFiles(pasteTransfer(makeThrowing('size'), onceFile('early-once.txt', 4, '')), null, 'caption', undefined, l => earlyLogs.push(l), null)).toEqual([
      ['doc:/1/early-once.txt', 'early-once.txt', 'text/plain', 4],
    ]);
    expect(earlyLogs.some(l => l.includes('throw-size.txt') && l.includes('bad size'))).toBe(true);
  } finally {
    if (savedDocs !== undefined) globalThis.exact.documents = savedDocs;
    else delete globalThis.exact.documents;
    if (savedEarly !== undefined) globalThis[EARLY_DOCS] = savedEarly;
    else delete globalThis[EARLY_DOCS];
  }
});

// LLP 1069.012: `showFile(path, title=)` holds under the agent (`tap @t closed|cancel`),
// enforces `app:/` + `fs.read`, opens ONLY strictly allowlisted passive MIME types in an
// opener-severed tab synchronously on dispatch, and forces `<a download>` with
// `application/octet-stream` for active/scriptable/unknown types (.html, .svg, .xml, etc.)
// to prevent same-origin Blob XSS.
test('showFile holds under the agent, enforces fs.read, and accepts closed/cancel', async () => {
  for (const old of holds()) await answer({ op: 'tap', ticket: old.ticket, choice: 'cancel' });
  rt.journal.length = 0;
  globalThis.Element ??= class {};
  rt.Hosts.showFile('app:/data/a b/plan.pdf', 'Q4 Plan');
  const h1 = holds().at(-1);
  expect(h1.device).toEqual({
    capability: 'showFile',
    args: { path: 'app:/data/a b/plan.pdf', title: 'Q4 Plan', anchor: null },
  });
  expect((await answer({ op: 'type', ticket: h1.ticket, text: 'x' })).error).toContain('answered by tap, not type');
  expect((await answer({ op: 'tap', ticket: h1.ticket, choice: 'shared' })).error).toContain('cancel or closed');
  const closed = await answer({ op: 'tap', ticket: h1.ticket, choice: 'closed' });
  expect(closed.answered).toBe('closed');
  expect(rt.journal.at(-1)).toContain('showFile: closed');

  // Basename default when title is omitted, answered with cancel.
  rt.Hosts.showFile('app:/data/a b/notes.txt', null);
  const h2 = holds().at(-1);
  expect(h2.device.args.title).toBe('notes.txt');
  const cancelled = await answer({ op: 'tap', ticket: h2.ticket, choice: 'cancel' });
  expect(cancelled.answered).toBe('cancel');
  expect(rt.journal.at(-1)).toContain('showFile: dismissed');

  // Refusals: missing grant, non-app:/ path, traversal.
  const before = rt.journal.length;
  rt.Hosts.showFile('app:/data/a/secret.pdf', null);
  rt.Hosts.showFile('/etc/passwd', null);
  rt.Hosts.showFile('app:/data/a b/../secret.pdf', null);
  expect(rt.journal.slice(before).map(l => l.replace(/^t=\d+ /, ''))).toEqual([
    "showFile: refused: app:/data/a/secret.pdf is outside the app's fs.read grants",
    'showFile: refused: /etc/passwd is not a plain app:/ path',
    'showFile: refused: app:/data/a b/../secret.pdf is not a plain app:/ path',
  ]);
});

test('showFile opens passive inline MIME types in an opener-severed tab and forces download for HTML/SVG/XML/unknown', async () => {
  // Verify the passive inline allowlist agrees across files.js, picker-glue.js, and commit.js.
  const filesSrc = readFileSync(new URL('./files.js', import.meta.url), 'utf8');
  const glueSrc = readFileSync(new URL('../web/picker-glue.js', import.meta.url), 'utf8');
  const commitSrc = readFileSync(new URL('../web/wasm/commit.js', import.meta.url), 'utf8');
  const filesExts = new Function(glueDeclarations(filesSrc, ['PASSIVE_INLINE_EXT']) + '; return [...PASSIVE_INLINE_EXT].sort();')();
  const glueMap = new Function(glueDeclarations(glueSrc, ['PASSIVE_INLINE_MIME']) + '; return PASSIVE_INLINE_MIME;')();
  expect(filesExts).toEqual(Object.keys(glueMap).sort());
  const commitRegex = /const passive = \/(\^\([^)]+\)\$)\/\.test\(ext\)/.exec(commitSrc)?.[1];
  expect(commitRegex).toBeTruthy();
  const re = new RegExp(commitRegex);
  for (const ext of filesExts) expect(re.test(ext), ext).toBe(true);
  for (const dangerous of ['html', 'htm', 'xhtml', 'svg', 'xml', 'js', 'mjs', 'exe', 'bin']) {
    expect(filesExts.includes(dangerous), dangerous).toBe(false);
    expect(Object.hasOwn(glueMap, dangerous), dangerous).toBe(false);
    expect(re.test(dangerous), dangerous).toBe(false);
  }

  // Exercise picker-glue.js `showFile` end-to-end with picked app:/ files, Blob URLs, tabs, and <a>.
  globalThis.exact ??= {};
  const prevDoc = globalThis.document;
  const prevCreate = URL.createObjectURL;
  const prevRevoke = URL.revokeObjectURL;
  const blobs = [], downloads = [];
  globalThis.document = {
    createElement: tag => {
      const el = { tag, href: '', download: '', click() { downloads.push({ href: el.href, download: el.download }); } };
      return el;
    },
  };
  URL.createObjectURL = blob => {
    const id = `blob:test/${blobs.length}`;
    blobs.push({ id, type: blob.type, size: blob.size });
    return id;
  };
  URL.revokeObjectURL = () => {};
  try {
    await import(`../web/picker-glue.js?showfile=${Date.now()}`);
    const api = globalThis.exact.picker({
      appId: 'test.showfile',
      dispatch() {},
      pickedPath: async name => `app:/tmp/picked/${name}`,
      log() {},
    });
    await api.answer(1, [
      { name: 'plan.pdf', bytes: btoa('%PDF') },
      { name: 'readme.md', bytes: btoa('# Hello') },
      { name: 'photo.png', bytes: btoa('PNG') },
      { name: 'xss.svg', bytes: btoa('<svg onload=alert(1)/>') },
      { name: 'page.html', bytes: btoa('<script>alert(1)</script>') },
      { name: 'feed.xml', bytes: btoa('<x/>') },
      { name: 'raw.bin', bytes: btoa('BIN') },
    ]);

    // Passive allowlisted types navigate the pre-opened tab with strict passive MIME.
    for (const [path, wantType] of [
      ['app:/tmp/picked/plan.pdf', 'application/pdf'],
      ['app:/tmp/picked/readme.md', 'text/plain;charset=utf-8'],
      ['app:/tmp/picked/photo.png', 'image/png'],
    ]) {
      let replaced = null, closed = false;
      const tab = { opener: null, location: { replace: u => { replaced = u; } }, close: () => { closed = true; } };
      expect(await api.showFile(path, 'Title', tab)).toBe('showFile: opened');
      expect(closed).toBe(false);
      expect(replaced).toBe(blobs.at(-1).id);
      expect(blobs.at(-1).type).toBe(wantType);
    }
    expect(downloads.length).toBe(0);

    // Active/scriptable/unknown types NEVER navigate a tab — even if a tab were passed,
    // it is closed and the file downloads as application/octet-stream.
    for (const path of [
      'app:/tmp/picked/xss.svg',
      'app:/tmp/picked/page.html',
      'app:/tmp/picked/feed.xml',
      'app:/tmp/picked/raw.bin',
    ]) {
      let replaced = null, closed = false;
      const tab = { location: { replace: u => { replaced = u; } }, close: () => { closed = true; } };
      expect(await api.showFile(path, null, tab)).toBe('showFile: opened');
      expect(replaced).toBeNull();
      expect(closed).toBe(true);
      expect(blobs.at(-1).type).toBe('application/octet-stream');
      expect(downloads.at(-1).download).toBe(path.split('/').pop());
    }

    // Popup blocker fallback (`tab === null`) on PDF downloads safely as octet-stream.
    const dlBefore = downloads.length;
    expect(await api.showFile('app:/tmp/picked/plan.pdf', 'Plan.pdf', null)).toBe('showFile: opened');
    expect(downloads.length).toBe(dlBefore + 1);
    expect(downloads.at(-1).download).toBe('Plan.pdf');

    // Missing file closes pre-opened tab and returns refusal.
    let closedMissing = false;
    const missingTab = { location: { replace() {} }, close: () => { closedMissing = true; } };
    expect(await api.showFile('app:/cache/missing.pdf', null, missingTab)).toBe('showFile: refused: this page has no app files');
    expect(closedMissing).toBe(true);
  } finally {
    globalThis.document = prevDoc;
    URL.createObjectURL = prevCreate;
    URL.revokeObjectURL = prevRevoke;
  }
});

test('share and module path checks admit only app:/data, app:/cache and app:/tmp (#2292)', () => {
  rt.journal.length = 0;
  rt.Hosts.share(null, null, null, ['app:/elsewhere/note.txt']);
  expect(rt.journal.at(-1)).toContain('is neither an app:/ file nor an element\'s #id');
  const mod = readFileSync(new URL('./modules.js', import.meta.url), 'utf8');
  const appPath = new Function(glueDeclarations(mod, ['appPath']) + '; return appPath;')();
  for (const ok of ['app:/data/a.txt', 'app:/cache/sub/b.png', 'app:/tmp/c']) expect(appPath(ok), ok).toBe(true);
  for (const bad of ['app:/elsewhere/a.txt', 'app:/data', 'app:/data/../x', 'app:/tmp//a', 'doc:/1/a']) expect(appPath(bad), bad).toBe(false);
});
