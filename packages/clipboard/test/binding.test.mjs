// The generated binding of @exact/clipboard (js/bake/src/__exact_binding.mjs),
// run as data code runs it, its calls answered here: what it refuses before a
// call is sent, call order, and `supports` by target (LLP 1133.006 D2, D7,
// D8 item 1).
import { afterAll, afterEach, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { moduleBinding } from '../../../js/bake/src/__exact_binding.mjs';

const pkg = resolve(import.meta.dir, '..');
const declaration = JSON.parse(readFileSync(join(pkg, 'exact.json'), 'utf8'));
const implementations = ['android', 'apple', 'web', 'windows'].map((p) => JSON.parse(readFileSync(join(pkg, p, 'exact.json'), 'utf8')));
// Each target's binding, written before any is imported (Bun lists a directory once).
const dir = mkdtempSync(join(tmpdir(), 'exact-clipboard-binding-'));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
for (const target of [null, 'macos', 'ios', 'tvos', 'android', 'web', 'windows']) {
  writeFileSync(join(dir, `clipboard-${target}.ts`), moduleBinding('@exact/clipboard', declaration, implementations, () => [], {}, target));
}
const load = (target) => import(join(dir, `clipboard-${target}.ts`));
const sent = [];
globalThis.__exact_module = (body) => { sent.push(body); return Promise.resolve({}); };
afterEach(() => { sent.length = 0; });
const outcome = (p) => p.then(() => 'ok', (e) => e.name);

test('supports answers the declared types where an implementation is, and none elsewhere', async () => {
  // (Bun runs the binding untyped; js/bake/tests/producer.rs bakes it through tsc for tvOS and iOS.)
  expect((await load('windows')).ClipboardItem.supports('image/png')).toBe(true);
  expect((await load('ios')).ClipboardItem.supports('image/png')).toBe(true);
  expect((await load('web')).ClipboardItem.supports('text/plain')).toBe(true);
  for (const target of [null, 'macos', 'ios', 'web', 'windows', 'tvos', 'android']) {
    expect((await load(target)).ClipboardItem.supports('text/html')).toBe(['macos', 'ios', 'web', 'android'].includes(target));
  }
  expect((await load('tvos')).ClipboardItem.supports('text/plain')).toBe(false);
  // Android writes text/plain, text/html, and image/png (expo/exact#1588 parts 1 and 3).
  expect((await load('android')).ClipboardItem.supports('text/plain')).toBe(true);
  expect((await load('android')).ClipboardItem.supports('image/png')).toBe(true);
  expect((await load(null)).ClipboardItem.supports('image/png')).toBe(true);
});

test('text over 1 MiB refuses before it is sent, as a key and as writeText', async () => {
  const { write, writeText, ClipboardItem } = await load('web');
  expect(await outcome(write([new ClipboardItem({ 'text/plain': 'x'.repeat((1 << 20) + 1) })]))).toBe('DataError');
  expect(await outcome(write([new ClipboardItem({ 'text/plain': Promise.resolve('x'.repeat((1 << 20) + 1)) })]))).toBe('DataError');
  expect(await outcome(writeText('x'.repeat((1 << 20) + 1)))).toBe('DataError');
  expect(await outcome(write([new ClipboardItem({ 'text/html': Promise.resolve('é'.repeat((1 << 19) + 1)) })]))).toBe('DataError');
  expect(sent).toEqual([]);
});

test('a call over the 4 MiB request bound refuses DataError before it is sent', async () => {
  const { write, writeText, ClipboardItem } = await load('web');
  // Each image within its 2 MiB, the two together over the request's 4 MiB as base64.
  const item = () => new ClipboardItem({ 'image/png': new Uint8Array(2 * 1024 * 1024) });
  expect(await outcome(write([item(), item()]))).toBe('DataError');
  // JSON escapes count as the host measures them: 1 MiB of newlines is 2 MiB on the wire beside a 2 MiB image,
  // and 1 MiB of U+0001 is 6 MiB; each is within its own bound before escaping.
  const MiB = 1024 * 1024;
  expect(await outcome(write([new ClipboardItem({ 'text/plain': '\n'.repeat(MiB), 'image/png': new Uint8Array(2 * MiB) })]))).toBe('DataError');
  expect(await outcome(writeText('\u0001'.repeat(MiB)))).toBe('DataError');
  expect(sent).toEqual([]);
});

test('a lone surrogate weighs three UTF-8 bytes and leaves the next character intact', async () => {
  const { writeText } = await load('web');
  const fit = 'x'.repeat((1 << 20) - 3) + '\uD800';
  expect(await outcome(writeText(fit))).toBe('ok');
  expect(await outcome(writeText(fit.slice(1) + '\u00e9'))).toBe('DataError');
  expect(sent.map((b) => b.args.data)).toEqual([fit]);
});

test('a call refused at once supersedes no pending call; a later call sent first does', async () => {
  const { write, ClipboardItem } = await load('web');
  let resolveA;
  const a = outcome(write([new ClipboardItem({ 'text/plain': new Promise((r) => { resolveA = r; }) })]));
  const refused = outcome(write([new ClipboardItem({ 'image/png': new Uint8Array(2 * 1024 * 1024 + 1) })]));
  resolveA('A');
  expect([await a, await refused]).toEqual(['ok', 'DataError']);
  expect(sent.map((b) => b.args.data[0]['text/plain'])).toEqual(['A']);
  sent.length = 0;
  let resolveC;
  const c = outcome(write([new ClipboardItem({ 'text/plain': new Promise((r) => { resolveC = r; }) })]));
  const d = outcome(write([new ClipboardItem({ 'text/plain': 'D' })]));
  expect(await d).toBe('ok');
  resolveC('C');
  expect(await c).toBe('AbortError');
  expect(sent.map((b) => b.args.data[0]['text/plain'])).toEqual(['D']);
});

test('write takes its platform options after the items and snapshots them at the call', async () => {
  const { write, ClipboardItem } = await load('ios');
  const apple = { localOnly: true, expirationDate: 1800000000000 };
  const pending = write([new ClipboardItem({ 'text/plain': Promise.resolve('note') })], { apple });
  apple.localOnly = false;
  await pending;
  expect(sent[0].args).toEqual({ data: [{ 'text/plain': 'note' }], apple: { localOnly: true, expirationDate: 1800000000000 } });
});

test('Windows sends the path and text as one item through the generated binding', async () => {
  const { write, ClipboardItem } = await load('windows');
  expect(await outcome(write([new ClipboardItem({ 'image/png': 'app:/tmp/capture.png', 'text/plain': 'caption' })]))).toBe('ok');
  expect(sent).toHaveLength(1);
  expect(sent[0].args.data).toEqual([{ 'image/png': 'app:/tmp/capture.png', 'text/plain': 'caption' }]);
});

test('read returns ClipboardItems, forwards optional types, omits absent representations and rejects a missing type', async () => {
  const { read, ClipboardItem } = await load('web');
  const before = globalThis.__exact_module;
  globalThis.__exact_module = (body) => {
    sent.push(body);
    return Promise.resolve([{ 'image/png': null, 'text/plain': 'pasted' }]);
  };
  try {
    const [item] = await read();
    expect(item).toBeInstanceOf(ClipboardItem);
    expect(item.types).toEqual(['text/plain']);
    expect(await item.getType('text/plain')).toBe('pasted');
    expect(await outcome(item.getType('image/png'))).toBe('NotFoundError');
    await read({ types: ['image/png'] });
    expect(sent.map(({ send, args }) => [send, args])).toEqual([
      ['read', {}],
      ['read', { types: ['image/png'] }],
    ]);
  } finally { globalThis.__exact_module = before; }
});

test('probe bindings forward the MIME type and preserve the boolean and opaque token', async () => {
  const before = globalThis.__exact_module;
  globalThis.__exact_module = (body) => {
    sent.push(body);
    return Promise.resolve(body.send === 'has' ? false : 'clipboard-token');
  };
  try {
    const { has, changeCount } = await load('ios');
    expect(await has('image/png')).toBe(false);
    expect(await changeCount()).toBe('clipboard-token');
    expect(sent.map(({ send, args }) => [send, args])).toEqual([
      ['has', { type: 'image/png' }],
      ['changeCount', {}],
    ]);
  } finally { globalThis.__exact_module = before; }
});

test('native read responses carry a full MiB of escaped plain text', async () => {
  const { read, readText } = await load('ios');
  const text = '\u0001'.repeat(1 << 20);
  const via = globalThis.__exact_module, fetch = globalThis.fetch;
  delete globalThis.__exact_module;
  globalThis.fetch = async (_url, init) => {
    const list = JSON.parse(init.body).send === 'read';
    const json = JSON.stringify(list ? [{ 'text/plain': text }] : text);
    expect(json.length).toBeGreaterThan(6 << 20);
    expect(json.length).toBeLessThanOrEqual(init.exactIndependentHttp.maxResponseBytes);
    return new Response(json);
  };
  try {
    expect(await readText()).toBe(text);
    expect(await (await read())[0].getType('text/plain')).toBe(text);
  } finally { globalThis.fetch = fetch; globalThis.__exact_module = via; }
});

// expo/exact#1588: the `writeSupport` precondition and Android write-order reservation. Android writes text, HTML,
// PNG, and promised data; unsupported types (such as `image/jpeg`) still refuse when called, before taking their place.
const ANDROID = { types: ['text/plain', 'text/html', 'image/png'], promised: true };
const ANDROID_NO_PROMISED = { types: ['text/plain', 'text/html', 'image/png'], promised: false };
const said = (p) => p.then(() => 'ok', (e) => `${e.name}: ${e.message}`);
const JPEG = 'NotAllowedError: clipboard.write: NotAllowedError: Type image/jpeg not supported on write.';
const PNG = 'NotAllowedError: clipboard.write: NotAllowedError: Type image/png not supported on write.';
const PROMISED = 'NotSupportedError: clipboard.write: NotSupportedError: data given as a promise is not written on this host yet';
/** `globalThis.__exact_module_sync` as [answer] says for the test's length, and the bodies it was asked. */
async function withSync(answer, body) {
  const before = globalThis.__exact_module_sync, asked = [];
  globalThis.__exact_module_sync = answer === undefined ? undefined : (b) => { asked.push(b); return answer(b); };
  try { return await body(asked); } finally { globalThis.__exact_module_sync = before; }
}
const android = (b) => b.sync === 'writeOrder' ? { error: 'NotSupportedError' } : ANDROID;

for (const target of ['android', null]) {
  test(`${target ?? 'a bake serving several hosts'}: a refused write leaves an earlier write to land, and promised data writes on Android`, async () => {
    await withSync(android, async () => {
      const { write, ClipboardItem } = await load(target);
      const cases = [
        ['an unsupported image type', { 'image/jpeg': 'app:/tmp/copy/red.jpg' }, JPEG],
        ['a promised unsupported type after a promised text', { 'text/plain': Promise.resolve('t'), 'image/jpeg': Promise.resolve('app:/x.jpg') }, JPEG],
      ];
      for (const [why, item, refusal] of cases) {
        sent.length = 0;
        const a = said(write([new ClipboardItem({ 'text/plain': `A before ${why}` })]));
        const b = said(write([new ClipboardItem(item)]));
        const early = await Promise.race([b, new Promise((r) => setTimeout(() => r('pending'), 0))]);
        expect([why, early]).toEqual([why, refusal]);
        expect([why, await a]).toEqual([why, 'ok']);
        expect(sent.map((s) => s.args.data)).toEqual([[{ 'text/plain': `A before ${why}` }]]);
      }
      // Resolved and promised text, HTML, and PNG writes are admitted on Android.
      sent.length = 0;
      expect(await said(write([new ClipboardItem({ 'image/png': 'app:/tmp/copy/red.png' })]))).toBe('ok');
      expect(await said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later'), 'image/png': Promise.resolve('app:/tmp/copy/red.png') })]))).toBe('ok');
      expect(sent.map((s) => s.args.data)).toEqual([
        [{ 'image/png': 'app:/tmp/copy/red.png' }],
        [{ 'text/plain': 'later', 'image/png': 'app:/tmp/copy/red.png' }],
      ]);
    });
  });

  test(`${target ?? 'a bake serving several hosts'}: when writeSupport reports promised=false, promised calls refuse at once without superseding`, async () => {
    const noPromised = await loadWith(withSubstitute({ targets: { android: ANDROID_NO_PROMISED } }), target);
    await withSync((b) => b.sync === 'writeOrder' ? { error: 'NotSupportedError' } : ANDROID_NO_PROMISED, async () => {
      const { write, ClipboardItem } = noPromised;
      const never = new Promise(() => {});
      const rejected = Promise.reject(new Error('no'));
      rejected.catch(() => {});
      const cases = [
        ['a promised text', { 'text/plain': Promise.resolve('later') }, PROMISED],
        ['a promised image', { 'image/png': Promise.resolve('app:/tmp/copy/red.png') }, PROMISED],
        ['a promise that never settles', { 'text/plain': never }, PROMISED],
        ['a promise that rejects', { 'text/plain': rejected }, PROMISED],
      ];
      for (const [why, item, refusal] of cases) {
        sent.length = 0;
        const a = said(write([new ClipboardItem({ 'text/plain': `A before ${why}` })]));
        const b = said(write([new ClipboardItem(item)]));
        const early = await Promise.race([b, new Promise((r) => setTimeout(() => r('pending'), 0))]);
        expect([why, early]).toEqual([why, refusal]);
        expect([why, await a]).toEqual([why, 'ok']);
        expect(sent.map((s) => s.args.data)).toEqual([[{ 'text/plain': `A before ${why}` }]]);
      }
    });
  });
}

test('a bake that knows its target answers the precondition itself and never asks', async () => {
  await withSync(() => { throw new Error('asked'); }, async (asked) => {
    for (const target of ['web', 'macos', 'ios']) {
      const { write, ClipboardItem } = await load(target);
      expect(await said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later'), 'image/png': 'app:/x.png' })]))).toBe('ok');
    }
    const windows = await load('windows');
    expect(await said(windows.write([new windows.ClipboardItem({ 'text/html': '<b>x</b>' })])))
      .toBe('NotAllowedError: clipboard.write: NotAllowedError: Type text/html not supported on write.');
    expect(asked).toEqual([]);
  });
});

test('a bake serving several hosts asks writeSupportSync and writeOrder when write is called, and writes what the answer admits', async () => {
  await withSync((b) => b.sync === 'writeOrder' ? { error: 'NotSupportedError' } : ANDROID, async (asked) => {
    const { write, ClipboardItem } = await load(null);
    expect(await said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later') })]))).toBe('ok');
    expect(asked).toEqual([
      { extension: 'clipboard', sync: 'writeSupportSync', args: {} },
      { extension: 'clipboard', sync: 'writeOrder', args: { waiting: true, paths: [] } },
    ]);
    expect(sent.map((s) => s.args.data)).toEqual([[{ 'text/plain': 'later' }]]);
  });
});

test('a bake serving several hosts refuses nothing where the host has no synchronous call, in a browser, or with no sync global', async () => {
  const promised = async () => {
    const { write, ClipboardItem } = await load(null);
    return said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later') })]));
  };
  // The door's refusal on a host that installs no synchronous call (Windows, Linux): not Android.
  await withSync(() => { throw new Error('NotSupportedError: no app native module is installed for native.call'); }, async () => {
    expect(await promised()).toBe('ok');
  });
  await withSync(undefined, async () => { expect(await promised()).toBe('ok'); });
  globalThis.document = {};
  try {
    await withSync(() => { throw new Error('the browser answers no native call at once; use native.later'); }, async (asked) => {
      expect(await promised()).toBe('ok');
      expect(asked).toEqual([]);
    });
  } finally { delete globalThis.document; }
});

test('a bake serving several hosts fails closed where it cannot ask the host, or the answer is no answer', async () => {
  const noPromised = await loadWith(withSubstitute({ targets: { android: ANDROID_NO_PROMISED } }), null);
  const failures = [
    ['outside an answer', () => { throw new Error('native call outside an answer'); }],
    ['an error answer', () => ({ error: 'NotSupportedError' })],
    ['a malformed answer', () => ({ types: 'text/plain', promised: false })],
  ];
  for (const [why, answer] of failures) {
    await withSync(answer, async () => {
      const { write, ClipboardItem } = noPromised;
      const promised = await said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later') })]));
      expect([why, promised.startsWith(`${PROMISED} (a development build serving several hosts could not ask this one: `)]).toEqual([why, true]);
      const jpeg = await said(write([new ClipboardItem({ 'image/jpeg': 'app:/x.jpg' })]));
      expect([why, jpeg.startsWith(`${JPEG} (a development build`)]).toEqual([why, true]);
      // Resolved text and PNG are admitted by every answer of the source's implementation targets (Android's).
      expect([why, await said(write([new ClipboardItem({ 'text/plain': 'now', 'image/png': 'app:/x.png' })]))]).toEqual([why, 'ok']);
    });
  }
});

test('a precondition that names no askable source refuses the binding', () => {
  const broken = structuredClone(declaration);
  broken.names.find((n) => n.send === 'write').precondition = 'writeSuport';
  expect(() => moduleBinding('@exact/clipboard', broken, implementations, () => [], {}, 'android')).toThrow(/precondition "writeSuport"/);
});

test('the generator accepts a precondition only where the Contract check does: a sequence and one keyed option', () => {
  const emptySequence = structuredClone(declaration);
  emptySequence.names.find((n) => n.send === 'write').sequence = '';
  const twoKeyed = structuredClone(declaration);
  const write = twoKeyed.names.find((n) => n.send === 'write');
  write.params = ['data', 'more'];
  write.options = { data: 'ClipboardItem[]', more: 'ClipboardItem' };
  for (const [why, broken] of [['an empty sequence', emptySequence], ['two keyed options', twoKeyed]])
    expect(() => moduleBinding('@exact/clipboard', broken, implementations, () => [], {}, 'android'), why).toThrow(/precondition "writeSupport" needs/);
});

test("only the door's own refusal means a host without a synchronous call; another error that holds its words fails closed", async () => {
  const noPromised = await loadWith(withSubstitute({ targets: { android: ANDROID_NO_PROMISED } }), null);
  const promised = async () => {
    const { write, ClipboardItem } = noPromised;
    return said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later') })]));
  };
  await withSync(() => { throw new Error('a wrapped failure: NotSupportedError: no app native module is installed for native.call (retry)'); }, async () => {
    expect((await promised()).startsWith(`${PROMISED} (a development build serving several hosts could not ask this one: `)).toBe(true);
  });
});

test('every type of the call is checked before any value is asked for its then', async () => {
  await withSync(android, async () => {
    for (const target of ['android', null]) {
      const { write, ClipboardItem } = await load(target);
      const thenable = { get then() { throw new Error('then was read'); } };
      expect(await said(write([new ClipboardItem({ 'text/plain': thenable, 'image/jpeg': 'app:/x.jpg' })]))).toBe(JPEG);
    }
  });
});

test('a failed ask in a bake serving several hosts still admits resolved HTML and PNG: the closed answer is the Android answer', async () => {
  await withSync(() => { throw new Error('native call outside an answer'); }, async () => {
    const { write, ClipboardItem } = await load(null);
    expect(await said(write([new ClipboardItem({ 'text/html': '<b>now</b>', 'text/plain': 'now', 'image/png': 'app:/x.png' })]))).toBe('ok');
    expect(sent.map((s) => s.args.data)).toEqual([[{ 'text/html': '<b>now</b>', 'text/plain': 'now', 'image/png': 'app:/x.png' }]]);
  });
});

test('a target whose write is unsupported gets no precondition: tvOS sends HTML and PNG writes on to the host as before', async () => {
  await withSync(() => { throw new Error('asked'); }, async (asked) => {
    const { write, ClipboardItem } = await load('tvos');
    for (const item of [{ 'text/html': '<b>x</b>' }, { 'image/png': 'app:/x.png' }, { 'text/plain': Promise.resolve('later') }])
      expect(await said(write([new ClipboardItem(item)]))).toBe('ok');
    expect(sent.length).toBe(3);
    expect(asked).toEqual([]);
  });
});

test("each writing target's declared answer lists the record keys whose targets admit it", () => {
  const record = declaration.shapes.ClipboardItem.record;
  const source = declaration.names.find((n) => n.source === 'writeSupport');
  for (const target of ['web', 'macos', 'ios', 'windows', 'android']) {
    const derived = Object.keys(record).filter((k) => !record[k].targets || record[k].targets.includes(target));
    expect([target, (source.substitute.targets?.[target] ?? source.substitute.default).types]).toEqual([target, derived]);
  }
});

/** The binding of an edited declaration for `target`, in a directory of its own (Bun lists a directory once). */
const edits = [];
afterAll(() => { for (const own of edits) rmSync(own, { recursive: true, force: true }); });
const loadWith = (edited, target) => {
  const own = mkdtempSync(join(tmpdir(), 'exact-clipboard-edited-'));
  edits.push(own);
  writeFileSync(join(own, 'clipboard.ts'), moduleBinding('@exact/clipboard', edited, implementations, () => [], {}, target));
  return import(join(own, 'clipboard.ts'));
};
const withSubstitute = (substitute) => {
  const edited = structuredClone(declaration);
  Object.assign(edited.names.find((n) => n.source === 'writeSupport').substitute, substitute);
  return edited;
};

test("the closed answer lays each implementation target's entry over the default, as the runner answers it", async () => {
  const outside = () => { throw new Error('native call outside an answer'); };
  // Android's entry gives the types and inherits the default's `promised: false`: promised data stays refused.
  const inheritsPromised = await loadWith(withSubstitute({
    default: { types: ['text/plain', 'text/html', 'image/png'], promised: false },
    targets: { android: { types: ['text/plain', 'text/html'] } },
  }), null);
  // Android's entry gives `promised` and inherits the default's types: a PNG stays refused.
  const inheritsTypes = await loadWith(withSubstitute({
    default: { types: ['text/plain', 'text/html'], promised: true },
    targets: { android: { promised: false } },
  }), null);
  await withSync(outside, async () => {
    for (const [why, { write, ClipboardItem }] of [['inherits promised', inheritsPromised], ['inherits types', inheritsTypes]]) {
      const promised = await said(write([new ClipboardItem({ 'text/plain': Promise.resolve('later') })]));
      expect([why, promised.startsWith(PROMISED)]).toEqual([why, true]);
      const png = await said(write([new ClipboardItem({ 'image/png': 'app:/x.png' })]));
      expect([why, png.startsWith(PNG)]).toEqual([why, true]);
      expect([why, await said(write([new ClipboardItem({ 'text/html': '<b>now</b>' })]))]).toEqual([why, 'ok']);
    }
  });
});

test('a precondition is checked on every target, also one whose write is unsupported', () => {
  const misspelt = structuredClone(declaration);
  misspelt.names.find((n) => n.send === 'write').precondition = 'writeSuport';
  const emptySequence = structuredClone(declaration);
  emptySequence.names.find((n) => n.send === 'write').sequence = '';
  for (const target of ['tvos', 'linux'])
    for (const [why, broken] of [['a misspelt source', misspelt], ['an empty sequence', emptySequence]])
      expect(() => moduleBinding('@exact/clipboard', broken, implementations, () => [], {}, target), `${target}: ${why}`).toThrow(/precondition/);
});

test('an explicit null implementationTargets reads as absent, as Contract, the runner and the web host read it', () => {
  const nullTargets = withSubstitute({ implementationTargets: null });
  for (const target of [null, 'android'])
    expect(() => moduleBinding('@exact/clipboard', nullTargets, implementations, () => [], {}, target), `${target}`).not.toThrow();
});

test('a precondition source with no implementation targets, or an empty synchronous name, refuses the binding', () => {
  const noTargets = withSubstitute({ implementationTargets: [] });
  const emptySync = structuredClone(declaration);
  emptySync.names.find((n) => n.source === 'writeSupport').sync.name = '';
  for (const target of [null, 'android'])
    for (const [why, broken] of [['empty implementationTargets', noTargets], ['an empty sync name', emptySync]])
      expect(() => moduleBinding('@exact/clipboard', broken, implementations, () => [], {}, target), `${target}: ${why}`).toThrow(/precondition/);
});

for (const target of ['android', null]) {
  test(`${target ?? 'targetless bake'}: Android writeOrder reserves tickets, skips refused/unadmitted calls without superseding, and aborts promise-never on sequence advance`, async () => {
    let seq = 0;
    let skipNext = false;
    const watchers = new Map();
    const prevWatch = globalThis.__exact_sequence_watch;
    globalThis.__exact_sequence_watch = (key, fn) => {
      if (!watchers.has(key)) watchers.set(key, new Set());
      watchers.get(key).add(fn);
      return () => { watchers.get(key)?.delete(fn); };
    };
    const advanceExternal = () => {
      seq++;
      const latest = String(seq);
      for (const fn of [...(watchers.get('clipboard:write') ?? [])]) fn(latest);
      return latest;
    };
    try {
      await withSync((b) => {
        if (b.sync === 'writeSupportSync') return ANDROID;
        if (b.sync === 'writeOrder') {
          if (b.args?.order) return { current: b.args.order === String(seq) };
          if (skipNext) { skipNext = false; return { skip: true }; }
          seq++;
          return { order: String(seq) };
        }
        return { error: 'NotSupportedError' };
      }, async () => {
        const { write, writeText, ClipboardItem } = await load(target);

        // 1. A skipped reservation (non-app origin or ungranted path) never supersedes an awaiting promised write.
        sent.length = 0;
        let resolveFirst;
        const first = said(write([new ClipboardItem({ 'text/plain': new Promise((r) => { resolveFirst = r; }) })]));
        const firstSeq = seq;
        skipNext = true;
        const skipped = said(writeText('from-tool'));
        expect(await skipped).toBe('ok');
        expect(seq).toBe(firstSeq);
        // Empty write and multi-item write also skip reservation and never supersede.
        expect(await said(write([]))).toBe('ok');
        expect(await said(write([new ClipboardItem({ 'text/plain': 'a' }), new ClipboardItem({ 'text/plain': 'b' })]))).toBe('ok');
        expect(seq).toBe(firstSeq);
        resolveFirst('first-landed');
        expect(await first).toBe('ok');
        expect(sent.at(-1).args['exact:clipboardOrder']).toBe(String(firstSeq));
        expect(sent.at(-1).args.data).toEqual([{ 'text/plain': 'first-landed' }]);

        // 2. External sequence advance (native Copy/Cut or copyText) immediately rejects a never-settling promised write.
        sent.length = 0;
        const stuck = said(write([new ClipboardItem({ 'text/plain': new Promise(() => {}) })]));
        advanceExternal();
        const aborted = await Promise.race([stuck, new Promise((r) => setTimeout(() => r('hung'), 20))]);
        expect(aborted).toBe('AbortError: clipboard.write: a later call superseded it');
        expect(sent).toEqual([]);

        // 3. Even if no watcher fired, writeOrder({ order }) returning current=false rejects before sending.
        sent.length = 0;
        let resolveLate;
        const late = said(write([new ClipboardItem({ 'text/plain': new Promise((r) => { resolveLate = r; }) })]));
        seq++; // advance without firing watcher
        resolveLate('too-late');
        expect(await late).toBe('AbortError: clipboard.write: a later call superseded it');
        expect(sent).toEqual([]);
      });
    } finally {
      if (prevWatch === undefined) delete globalThis.__exact_sequence_watch;
      else globalThis.__exact_sequence_watch = prevWatch;
    }
  });
}
