// The web implementation's write order (LLP 1133.006 D2): a write that reads an app file is superseded from before
// that read, so a later write, `cancel` or `destroy` that comes while the file is read ends it. Under the agent, the
// browser's decoder and canvas stood in for, since only the order is tested here.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { implementation } from '../web/index.js';

// A 1×1 PNG's signature and IHDR: what `pngSize` reads.
const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
const stood = {};
beforeAll(() => {
  for (const name of ['ImageDecoder', 'OffscreenCanvas']) stood[name] = Object.getOwnPropertyDescriptor(globalThis, name);
  globalThis.ImageDecoder = class { decode() { return Promise.resolve({ image: { displayWidth: 1, displayHeight: 1, close() {} } }); } close() {} };
  globalThis.OffscreenCanvas = class { getContext() { return { drawImage() {} }; } convertToBlob() { return Promise.resolve(new Blob([PNG], { type: 'image/png' })); } };
});
afterAll(() => {
  for (const [name, was] of Object.entries(stood)) if (was) Object.defineProperty(globalThis, name, was); else delete globalThis[name];
});

/** The implementation under the agent, its file read held until the test lets it finish. */
function reading(clipboard) {
  let finish;
  const read = new Promise(ok => { finish = () => ok(PNG.buffer.slice(0)); });
  return { clip: implementation({ agent: true, clipboard, log: () => {}, files: { read: () => read } }), finish: () => { finish(); return new Promise(ok => setTimeout(ok)); } };
}

test('the browser and its agent substitute expose no clipboard probe', () => {
  for (const agent of [true, false]) {
    const clip = implementation({ agent, clipboard: { item: { 'text/plain': 'private' } } });
    expect(clip.has).toBeUndefined();
    expect(clip.changeCount).toBeUndefined();
  }
});

test('a write that completes while an earlier one reads its file stays on the clipboard', async () => {
  const { clip, finish } = reading();
  const first = clip.write({ data: [{ 'image/png': 'app:/data/big.png' }] }, { request: 1 });
  expect(await clip.writeText({ data: 'later' }, { request: 2 })).toBe(null);
  await finish();
  expect((await first)?.error).toBe('AbortError');
  expect(await clip.readText()).toBe('later');
  expect(clip.state()).toEqual({ writes: 1, lastWrite: { types: ['text/plain'], pasteboard: 'memory', text: 'later' } });
});

test('a Contract copy made during a pending package write stays on the private board', async () => {
  const clipboard = { item: null };
  const { clip, finish } = reading(clipboard);
  const pending = clip.write({ data: [{ 'image/png': 'app:/data/big.png' }] });
  clipboard.item = { 'text/plain': 'from Contract' };
  await finish();
  expect((await pending).error).toBe('AbortError');
  expect(await clip.readText()).toBe('from Contract');
});

for (const end of ['cancel', 'destroy']) {
  test(`a write whose operation ends (${end}) while it reads its file writes nothing`, async () => {
    const { clip, finish } = reading();
    const first = clip.write({ data: [{ 'image/png': 'app:/data/big.png' }] }, { request: 1 });
    if (end === 'cancel') clip.cancel(1); else clip.destroy();
    await finish();
    expect((await first)?.error).toBe('AbortError');
    expect(clip.state()).toEqual({ writes: 0 });
  });
}

test('a write that reads its file and is not superseded writes its image', async () => {
  const { clip, finish } = reading();
  const first = clip.write({ data: [{ 'image/png': 'app:/data/big.png' }] }, { request: 1 });
  await finish();
  expect(await first).toBe(null);
  expect(clip.state().lastWrite.types).toEqual(['image/png']);
});

// Off the agent, over a `navigator.clipboard` stand-in whose writes settle when the test says: the clipboard holds
// the write that settles last.
test('the browser is given one write at a time, and a write superseded while it waits is never given', async () => {
  const had = { clipboard: Object.getOwnPropertyDescriptor(navigator, 'clipboard'), item: globalThis.ClipboardItem };
  const given = [], pending = [];
  let held = '';
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
    write: async ([item]) => {
      const text = await item.data['text/plain'].text();
      given.push(text);
      await new Promise(ok => pending.push(ok));
      held = text;
    },
  } });
  globalThis.ClipboardItem = class { constructor(data) { this.data = data; } };
  const settle = () => new Promise(ok => setTimeout(ok));
  try {
    const clip = implementation({ agent: false, log: () => {}, files: {} });
    const first = clip.writeText({ data: 'first' }, { request: 1 });
    await settle();
    const second = clip.writeText({ data: 'second' }, { request: 2 });
    await settle();
    const third = clip.writeText({ data: 'third' }, { request: 3 });
    await settle();
    expect(given).toEqual(['first']);
    pending.shift()();
    expect(await first).toBe(null);
    expect((await second)?.error).toBe('AbortError');
    await settle();
    expect(given).toEqual(['first', 'third']);
    pending.shift()();
    expect(await third).toBe(null);
    expect(held).toBe('third');
    expect(clip.state()).toMatchObject({ writes: 2, lastWrite: { text: 'third' } });
  } finally {
    if (had.clipboard) Object.defineProperty(navigator, 'clipboard', had.clipboard); else delete navigator.clipboard;
    if (had.item) globalThis.ClipboardItem = had.item; else delete globalThis.ClipboardItem;
  }
});

test('private reads keep the complete string and its leading byte order mark', async () => {
  const { clip } = reading();
  expect(await clip.read()).toEqual([]);
  const text = '\uFEFF' + 'a'.repeat((1 << 20) - 3);
  expect(await clip.writeText({ data: text })).toBeNull();
  expect(await clip.readText()).toBe(text);
  expect(await clip.read()).toEqual([{ 'text/plain': text }]);
});

test('a plain-text representation is bounded after UTF-8 decoding', async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  let blob = new Blob([new Uint8Array(400000).fill(255)]);
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
    read: async () => [{ types: ['text/plain'], getType: async () => blob }],
  } });
  try {
    const clip = implementation({});
    expect((await clip.read()).error).toBe('DataError');
    blob = new Blob(['\uFEFFhello']);
    expect(await clip.read()).toEqual([{ 'text/plain': '\uFEFFhello' }]);
  } finally {
    if (before) Object.defineProperty(navigator, 'clipboard', before); else delete navigator.clipboard;
  }
});

test('readText rejects a known oversized string before encoding it', async () => {
  const clip = implementation({ agent: true, clipboard: { item: { 'text/plain': 'x'.repeat((1 << 20) + 1) } } });
  const encode = TextEncoder.prototype.encode;
  TextEncoder.prototype.encode = () => { throw new Error('oversized text reached the encoder'); };
  try {
    expect((await clip.readText()).error).toBe('DataError');
    expect((await clip.read()).error).toBe('DataError');
  } finally { TextEncoder.prototype.encode = encode; }
});

test('letting go of a pending image read leaves no temporary file', async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  const payload = Promise.withResolvers(), asked = Promise.withResolvers();
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
    read: async () => [{ types: ['image/png'], getType: () => { asked.resolve(); return payload.promise; } }],
  } });
  let writes = 0;
  try {
    const clip = implementation({ files: { putAll: async () => { writes++; } } });
    const reading = clip.read({}, { request: 7 });
    await asked.promise;
    clip.cancel(7);
    payload.resolve(new Blob([PNG], { type: 'image/png' }));
    expect((await reading).error).toBe('AbortError');
    expect(writes).toBe(0);
  } finally {
    if (before) Object.defineProperty(navigator, 'clipboard', before); else delete navigator.clipboard;
  }
});

test('read({ types }) skips unrequested representations in browser and agent modes', async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  const fetched = [];
  const pngBlob = new Blob([PNG], { type: 'image/png' });
  const bigText = new Blob(['x'.repeat((1 << 20) + 1)], { type: 'text/plain' });
  const badPng = new Blob(['not a png'], { type: 'image/png' });
  let mode = 'big-text';
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
    read: async () => [{
      types: ['text/plain', 'image/png', 'text/html'],
      getType: async type => {
        fetched.push(type);
        if (type === 'text/plain') return mode === 'big-text' ? bigText : new Blob(['hello'], { type: 'text/plain' });
        if (type === 'image/png') return mode === 'big-text' ? pngBlob : badPng;
        throw new Error(`unexpected getType(${type})`);
      },
    }],
  } });
  let putCount = 0;
  try {
    const clip = implementation({ files: { putAll: async () => { putCount++; }, remove: async () => {} } });
    // Requesting only image/png skips the >1 MiB text/plain blob completely.
    const imgOnly = await clip.read({ types: ['image/png', 'image/png', 'text/html'] });
    expect(fetched).toEqual(['image/png']);
    expect(imgOnly).toHaveLength(1);
    expect(Object.keys(imgOnly[0])).toEqual(['image/png']);
    expect(imgOnly[0]['image/png']).toMatch(/^app:\/tmp\/clipboard-.*\.png$/);
    expect(putCount).toBe(1);
    // Requesting only text/plain skips a corrupt image/png and writes no temp file.
    mode = 'bad-png';
    fetched.length = 0;
    const textOnly = await clip.read({ types: ['text/plain'] });
    expect(fetched).toEqual(['text/plain']);
    expect(textOnly).toEqual([{ 'text/plain': 'hello' }]);
    expect(putCount).toBe(1);
    // Requesting no supported types fetches zero representations.
    fetched.length = 0;
    expect(await clip.read({ types: [] })).toEqual([]);
    expect(await clip.read({ types: ['text/html'] })).toEqual([]);
    expect(fetched).toEqual([]);
    // Omitted types reads all supported types; bad options reject with TypeError.
    expect((await clip.read({ types: undefined })).error).toBe('DataError');
    for (const bad of ['image/png', [], { types: null }, { types: 'image/png' }, { types: [123] }, { types: [null] }]) {
      expect((await clip.read(bad)).error).toBe('TypeError');
    }
  } finally {
    if (before) Object.defineProperty(navigator, 'clipboard', before); else delete navigator.clipboard;
  }

  // Agent in-memory pasteboard: requesting image/png skips oversized text and returns only image/png;
  // requesting image/png on text-only returns [].
  let agentPuts = 0;
  const mem = { item: { 'text/plain': 'x'.repeat((1 << 20) + 1), 'image/png': pngBlob } };
  const agentClip = implementation({ agent: true, clipboard: mem, files: { putAll: async () => { agentPuts++; }, remove: async () => {} } });
  const agentImg = await agentClip.read({ types: ['image/png'] });
  expect(agentImg).toHaveLength(1);
  expect(Object.keys(agentImg[0])).toEqual(['image/png']);
  expect(agentPuts).toBe(1);
  expect((await agentClip.read()).error).toBe('DataError');
  mem.item = { 'text/plain': 'only text' };
  expect(await agentClip.read({ types: ['image/png'] })).toEqual([]);
  expect(await agentClip.read({ types: ['text/plain'] })).toEqual([{ 'text/plain': 'only text' }]);
  expect(await agentClip.read({ types: [] })).toEqual([]);
});
