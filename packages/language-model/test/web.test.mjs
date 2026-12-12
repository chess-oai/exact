// The browser path over a Prompt API stand-in (LLP 1133.016 D5, D6, D9).
import { afterEach, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { implementation } from '../web/index.js';

const app = { origin: 'app' }, tool = { origin: 'tool' };
const availabilityKey = 'language-model.languageModelAvailability';
const sessionKey = 'language-model.languageModelSession';
const implementations = [];
afterEach(() => { for (const impl of implementations.splice(0)) impl.destroy(); });

function browser(promptStreaming, invoke = async () => ({ text: 'null' }), beforeCreate = () => {}, append = async () => {},
  { foreground = () => true, availability = () => 'available', changed = () => {}, log, beforeClone, measure } = {}) {
  const created = [], prompts = [], destroyed = [], platformSessions = new Map();
  let clones = 0;
  function session(id) {
    const events = new EventTarget();
    const made = {
      contextWindow: 4096,
      addEventListener: (...args) => events.addEventListener(...args),
      removeEventListener: (...args) => events.removeEventListener(...args),
      dispatchEvent: event => events.dispatchEvent(event),
      promptStreaming(input, options) { prompts.push({ id, input }); return promptStreaming(input, options, made); },
      append(messages) { return append(id, messages); },
      destroy() { destroyed.push(id); },
    };
    if (measure) made.measureContextUsage = async input => measure(input);
    if (beforeClone) made.clone = async () => {
      const cloneId = `clone-${++clones}`;
      await beforeClone(id);
      return session(cloneId);
    };
    platformSessions.set(id, made);
    return made;
  }
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'LanguageModel');
  globalThis.LanguageModel = class {
    static async availability(options) { return availability(options); }
    static async create(options) {
      const id = created.length;
      created.push(options);
      await beforeCreate(id, options);
      return session(id);
    }
  };
  let impl;
  try {
    impl = implementation({ agent: false, now: () => 0, foreground, changed, log, invoke });
  } finally {
    if (previous) Object.defineProperty(globalThis, 'LanguageModel', previous);
    else delete globalThis.LanguageModel;
  }
  implementations.push(impl);
  return { impl, created, prompts, destroyed, platformSessions };
}

test('refused options stay unavailable while a model downloads', async () => {
  const finish = Promise.withResolvers();
  let plain;
  const { impl } = browser(async function* () {}, undefined, (_, options) => {
    const monitor = new EventTarget();
    options.monitor(monitor);
    monitor.dispatchEvent(Object.assign(new Event('downloadprogress'), { loaded: 0.5 }));
    return finish.promise;
  }, undefined, {
    availability: options => options?.expectedInputs ? 'unavailable' : plain,
  });
  const creating = impl.createLanguageModel({}, app);
  const expectedInputs = [{ type: 'text', languages: ['ja'] }];
  for (plain of ['downloadable', 'downloading']) {
    const refused = await impl.languageModelAvailability({ expectedInputs });
    expect(refused).toMatchObject({ availability: 'unavailable', reason: 'unsupported-options' });
    expect(refused).not.toHaveProperty('progress');
    expect(await impl.languageModelAvailability()).toMatchObject({ availability: 'downloading', progress: 0.5 });
  }
  finish.resolve();
  await creating;
});

test('tools can prompt a live session, and only the foreground app can start a rebuild', async () => {
  let visible = true;
  const checked = [], journal = [];
  const { impl, created, prompts } = browser(async function* () { yield 'A reply.'; }, undefined, undefined, undefined, {
    foreground: () => visible,
    availability: options => { checked.push(options); return 'available'; },
    log: line => journal.push(line),
  });
  const expectedInputs = [{ type: 'text', languages: ['en'] }];
  const source = await impl.createLanguageModel({ expectedInputs }, app);
  expect(await impl.prompt({ session: source.id, input: 'Live' }, tool)).toMatchObject({ text: 'A reply.' });

  const { id: session } = await impl.cloneLanguageModel({ session: source.id });
  const refused = { error: 'NotAllowedError' };
  expect(await impl.prompt({ session, input: 'From a tool' }, tool)).toEqual(refused);
  const { id: streamed } = await impl.promptStreaming({ session, input: 'Streamed from a tool' }, tool);
  expect(await impl.prewarmLanguageModel({ session }, tool)).toEqual(refused);
  expect(await impl.languageModelResponse({ response: streamed })).toMatchObject({ state: 'failed', ...refused });
  visible = false;
  expect(await impl.prompt({ session, input: 'While hidden' }, app)).toEqual(refused);
  expect(await impl.createLanguageModel({}, app)).toEqual(refused);
  expect(checked).toEqual([]);
  expect(created).toHaveLength(1);
  expect(journal.filter(line => line.includes('refused'))).toEqual([
    'language-model: rebuild: refused, person-required (tool origin)',
    'language-model: rebuild: refused, person-required (tool origin)',
    'language-model: rebuild: refused, person-required (tool origin)',
    'language-model: rebuild: refused, not in the foreground',
    'language-model: create: refused, not in the foreground',
  ]);

  visible = true;
  expect(await impl.prompt({ session, input: 'From the app' }, app)).toMatchObject({ text: 'A reply.' });
  expect(checked).toEqual([{ expectedInputs, expectedOutputs: undefined }]);
  expect(created).toHaveLength(2);
  // A refused prompt left nothing in the transcript the rebuild replays.
  expect(created[1].initialPrompts).toEqual([{ role: 'user', content: 'Live' }, { role: 'assistant', content: 'A reply.' }]);
  expect(prompts).toEqual([{ id: 0, input: 'Live' }, { id: 1, input: 'From the app' }]);
});

test('a clone takes the browser\'s clone of a live session, which a tool prompts at once', async () => {
  let failing = false;
  const journal = [];
  const { impl, created, prompts } = browser(async function* () { yield 'A reply.'; }, undefined, undefined,
    async () => { throw new DOMException('Append failed', 'OperationError'); }, {
      beforeClone: () => { if (failing) throw new DOMException('Clone failed', 'OperationError'); },
      log: line => journal.push(line),
    });
  const source = await impl.createLanguageModel({}, app);
  await impl.prompt({ session: source.id, input: 'First' }, app);
  const { id: live } = await impl.cloneLanguageModel({ session: source.id });
  expect(await impl.prompt({ session: live, input: 'From a tool' }, tool)).toMatchObject({ text: 'A reply.' });
  expect(prompts).toEqual([{ id: 0, input: 'First' }, { id: 'clone-1', input: 'From a tool' }]);

  // A clone the browser fails, and a clone of a session a failed append left stale, have no browser session.
  failing = true;
  const { id: failed } = await impl.cloneLanguageModel({ session: source.id });
  failing = false;
  await impl.appendLanguageModel({ session: source.id, input: 'Remember this' });
  const { id: stale } = await impl.cloneLanguageModel({ session: source.id });
  for (const session of [failed, stale]) {
    expect(await impl.prompt({ session, input: 'From a tool' }, tool)).toEqual({ error: 'NotAllowedError' });
  }
  expect(created).toHaveLength(1);
  expect(await impl.prompt({ session: stale, input: 'From the app' }, app)).toMatchObject({ text: 'A reply.' });
  expect(created).toHaveLength(2);
  expect(prompts.at(-1)).toEqual({ id: 1, input: 'From the app' });
  expect(journal.filter(line => line.includes('clone'))).toEqual([
    `language-model: ${live}: cloned from ${source.id}, with its browser session`,
    `language-model: ${source.id}: the browser's clone failed, OperationError`,
    `language-model: ${failed}: cloned from ${source.id}`,
    `language-model: ${stale}: cloned from ${source.id}`,
  ]);
});

test('a browser clone holds its session\'s queue, and is destroyed when its source is dropped meanwhile', async () => {
  const cloning = [Promise.withResolvers(), Promise.withResolvers()], release = [Promise.withResolvers(), Promise.withResolvers()];
  let clones = 0;
  const { impl, prompts, destroyed } = browser(async function* () { yield 'A reply.'; }, undefined, undefined, undefined, {
    beforeClone: () => { const n = clones++; cloning[n].resolve(); return release[n].promise; },
  });
  const { id: session } = await impl.createLanguageModel({}, app);
  const first = impl.cloneLanguageModel({ session });
  await cloning[0].promise;
  const reply = impl.prompt({ session, input: 'Behind the clone' }, tool);
  const second = impl.cloneLanguageModel({ session });
  // Time for a prompt the clone does not hold to reach the browser.
  await new Promise(setImmediate);
  expect(prompts).toEqual([]);
  release[0].resolve();
  const { id: copy } = await first;
  expect(await reply).toMatchObject({ text: 'A reply.' });

  await cloning[1].promise;
  await impl.destroyLanguageModel({ session });
  release[1].resolve();
  expect(await second).toEqual({ error: 'AbortError' });
  expect(await impl.prompt({ session: copy, input: 'From a tool' }, tool)).toMatchObject({ text: 'A reply.' });
  expect(prompts).toEqual([{ id: 0, input: 'Behind the clone' }, { id: 'clone-1', input: 'From a tool' }]);
  expect(destroyed).toEqual([0, 'clone-2']);
  expect(impl.state().sessions.map(s => s.id)).toEqual([copy]);
});

test('an input that would evict is refused to a caller that cannot rebuild, and evicts nothing', async () => {
  const { impl, created, prompts } = browser(async function* () { yield 'ok'; });
  const { id: session } = await impl.createLanguageModel({}, app);
  // 4,000 bytes cost 1,004 tokens and each reply 5: four exchanges fill 4,036 of the stand-in's 4,096.
  const long = n => `${n}`.repeat(4000);
  for (const n of [1, 2, 3]) await impl.prompt({ session, input: long(n) }, app);
  expect(await impl.prompt({ session, input: long(4) }, tool)).toMatchObject({ text: 'ok', overflowed: false });
  expect(await impl.prompt({ session, input: long(5) }, tool)).toEqual({ error: 'NotAllowedError' });
  expect(await impl.prompt({ session, input: 'Short' }, tool)).toMatchObject({ text: 'ok', overflowed: false });
  expect(created).toHaveLength(1);

  expect(await impl.prompt({ session, input: long(6) }, app)).toMatchObject({ text: 'ok', overflowed: true });
  expect(created).toHaveLength(2);
  expect(created[1].initialPrompts.filter(m => m.role === 'user').map(m => m.content)).toEqual([long(2), long(3), long(4), 'Short']);
  expect(prompts.map(p => p.id)).toEqual([0, 0, 0, 0, 0, 1]);
});

test('a rebuild replays the turns that fit, and the next response reads the eviction', async () => {
  let visible = true, hide = false;
  const announced = [];
  const { impl, created } = browser(async function* (input) {
    yield input.startsWith('Short ') ? 'x'.repeat(8000) : 'A reply.';
  }, undefined, (_, { initialPrompts }) => {
    const usage = initialPrompts.reduce((sum, { content }) => sum + 4 + Math.ceil(content.length / 4), 0);
    if (usage > 4096) throw new DOMException('The transcript exceeds the context window', 'QuotaExceededError');
  }, undefined, {
    foreground: () => visible,
    availability: () => { if (hide) visible = false; return 'available'; },
    changed: key => announced.push(key),
  });
  const source = await impl.createLanguageModel({}, app);
  // Each short input costs 6 tokens and its 8,000-byte reply 2,004: three turns are 6,030 tokens, and two fit 4,096.
  for (const n of [1, 2, 3]) await impl.prompt({ session: source.id, input: `Short ${n}` }, app);
  expect(impl.state().sessions[0]).toMatchObject({ turns: 3, contextUsage: 6030 });
  const { id: warmed } = await impl.cloneLanguageModel({ session: source.id });
  const { id: prompted } = await impl.cloneLanguageModel({ session: source.id });
  const replayed = n => created[n].initialPrompts.filter(m => m.role === 'user').map(m => m.content);

  announced.length = 0;
  expect(await impl.prewarmLanguageModel({ session: warmed }, app)).toEqual({ id: warmed });
  expect(replayed(1)).toEqual(['Short 2', 'Short 3']);
  expect(announced).toEqual([sessionKey]);
  // The first response after the eviction reads it. The session is live, so a tool's prompt is answered.
  expect(await impl.prompt({ session: warmed, input: 'Next' }, tool)).toMatchObject({ text: 'A reply.', overflowed: true });
  expect(await impl.prompt({ session: warmed, input: 'Again' }, tool)).toMatchObject({ text: 'A reply.', overflowed: false });

  // A caller that may not rebuild, and a page hidden during the availability read, are refused with nothing evicted.
  expect(await impl.prompt({ session: prompted, input: 'Next' }, tool)).toEqual({ error: 'NotAllowedError' });
  hide = true;
  expect(await impl.prompt({ session: prompted, input: 'Next' }, app)).toEqual({ error: 'NotAllowedError' });
  expect(impl.state().sessions.find(s => s.id === prompted).turns).toBe(3);
  hide = false;
  visible = true;
  expect(await impl.prompt({ session: prompted, input: 'Next' }, app)).toMatchObject({ text: 'A reply.', overflowed: true });
  expect(created).toHaveLength(3);
  expect(replayed(2)).toEqual(['Short 2', 'Short 3']);
});

test('a rebuild for an admitted input replays every turn its admission kept', async () => {
  const { impl, created } = browser(async function* () { yield 'ok'; }, undefined, undefined, undefined, { measure: () => 100 });
  const { id: session } = await impl.createLanguageModel({}, app);
  // §9 counts 4,000 bytes as 1,004 tokens and each reply as 5, so four exchanges are 4,036 of 4,096. The browser
  // measures every input at 100: the fifth evicts only the first, though §9 counts its 8,000 bytes as 2,004.
  const long = (n, bytes = 4000) => `${n}`.repeat(bytes);
  for (const n of [1, 2, 3, 4]) await impl.prompt({ session, input: long(n) }, app);
  expect(await impl.prompt({ session, input: long(5, 8000) }, app)).toMatchObject({ text: 'ok', overflowed: true });
  expect(created).toHaveLength(2);
  expect(created[1].initialPrompts.filter(m => m.role === 'user').map(m => m.content[0])).toEqual(['2', '3', '4']);
});

test('a rebuild announces an absent model and fails whole and streaming prompts', async () => {
  let available = 'downloadable';
  const announced = [];
  const { impl, created } = browser(async function* () {}, undefined, undefined, undefined, {
    availability: () => available,
    changed: key => announced.push(key),
  });
  const source = await impl.createLanguageModel({}, app);
  const { id: session } = await impl.cloneLanguageModel({ session: source.id });
  const failure = { error: 'OperationError', reason: 'model-not-ready' };
  expect(await impl.prompt({ session, input: 'Whole' }, app)).toEqual({ error: failure.error });
  expect(announced.splice(0)).toContain(availabilityKey);

  const { id: response } = await impl.promptStreaming({ session, input: 'Stream' }, app);
  // A queued append answers after the response has ended.
  await impl.appendLanguageModel({ session, input: 'Remember this' });
  expect(await impl.languageModelResponse({ response })).toMatchObject({ state: 'failed', ...failure });
  expect(announced.splice(0)).toContain(availabilityKey);

  available = 'unavailable';
  expect(await impl.prewarmLanguageModel({ session }, app)).toEqual({ error: 'NotSupportedError' });
  expect(announced.splice(0)).toEqual([availabilityKey]);
  available = 'downloadable';
  expect(await impl.prewarmLanguageModel({ session }, app)).toEqual({ error: failure.error });
  expect(created).toHaveLength(1);

  // Each failed prompt keeps its input, within the window: five of 1,004 tokens leave the four that fit 4,096.
  const long = n => `${n}`.repeat(4000);
  for (let n = 1; n <= 5; n++) await impl.prompt({ session, input: long(n) }, app);
  available = 'available';
  expect(await impl.prewarmLanguageModel({ session }, app)).toEqual({ id: session });
  expect(created[1].initialPrompts.filter(m => m.role === 'user').map(m => m.content)).toEqual([2, 3, 4, 5].map(long));
});

test('a rebuild rechecks the foreground and reports a download that starts after the availability read', async () => {
  let visible = true, status = 'available';
  const checking = Promise.withResolvers(), checked = Promise.withResolvers();
  const downloading = Promise.withResolvers(), finish = Promise.withResolvers();
  const announced = [];
  let availability = () => { checking.resolve(); return checked.promise; };
  const { impl, created } = browser(async function* () { yield 'A reply.'; }, undefined, (id, options) => {
    if (id === 0) return;
    status = 'downloadable';
    const monitor = new EventTarget();
    options.monitor?.(monitor);
    monitor.dispatchEvent(Object.assign(new Event('downloadprogress'), { loaded: 0.5 }));
    downloading.resolve();
    return finish.promise;
  }, undefined, {
    foreground: () => visible,
    availability: () => availability(),
    changed: key => announced.push(key),
  });
  const source = await impl.createLanguageModel({}, app);
  const { id: session } = await impl.cloneLanguageModel({ session: source.id });
  const hidden = impl.prompt({ session, input: 'Before hiding' }, app);
  await checking.promise;
  visible = false;
  checked.resolve('available');
  expect(await hidden).toEqual({ error: 'NotAllowedError' });
  expect(created).toHaveLength(1);

  visible = true;
  availability = () => status;
  announced.length = 0;
  const reply = impl.prompt({ session, input: 'After showing' }, app);
  await downloading.promise;
  expect(await impl.languageModelAvailability()).toMatchObject({ availability: 'downloading', progress: 0.5 });
  expect(announced.splice(0)).toEqual([availabilityKey]);
  finish.resolve();
  expect(await reply).toMatchObject({ text: 'A reply.' });
  expect(await impl.languageModelAvailability()).toMatchObject({ availability: 'downloadable' });
  expect(announced).toContain(availabilityKey);
});

for (const partial of ['', 'A partial reply.']) {
  test(`an app abort rebuilds the browser session with its input and ${partial ? 'partial' : 'empty'} reply`, async () => {
    const started = Promise.withResolvers();
    const { impl, created, prompts, destroyed } = browser(async function* (input, { signal }) {
      if (input !== 'A question') { yield 'Next reply.'; return; }
      if (partial) yield partial;
      const stopped = new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
      });
      started.resolve();
      await stopped;
    });
    const initialPrompts = [
      { role: 'system', content: 'Be brief.' },
      { role: 'user', content: 'An earlier question' },
      { role: 'assistant', content: 'An earlier answer.' },
    ];
    const { id: session } = await impl.createLanguageModel({ initialPrompts }, { origin: 'app' });
    const { id: response } = await impl.promptStreaming({ session, input: 'A question' }, app);
    await started.promise;
    expect(await impl.languageModelResponse({ response })).toMatchObject({ state: 'generating', text: partial });

    // The next prompt is already queued when abort frees the session.
    const next = impl.prompt({ session, input: 'Follow up' }, app);
    await impl.abortLanguageModelResponse({ response });
    expect(await next).toMatchObject({ text: 'Next reply.' });
    expect(created).toHaveLength(2);
    expect(created[1].initialPrompts).toEqual([
      ...initialPrompts,
      { role: 'user', content: 'A question' },
      { role: 'assistant', content: partial },
    ]);
    expect(destroyed).toEqual([0]);
    expect(prompts).toEqual([{ id: 0, input: 'A question' }, { id: 1, input: 'Follow up' }]);
    expect(await impl.languageModelResponse({ response })).toMatchObject({ state: 'aborted', text: partial });

    await impl.prompt({ session, input: 'After completion' }, app);
    expect(created).toHaveLength(2);
    expect(prompts.at(-1)).toEqual({ id: 1, input: 'After completion' });
  });
}

for (const stop of ['destroy-session', 'dispose', 'destroy-app']) {
  test(`${stop} settles queued prompts, appends and clones without rebuilding the browser session`, async () => {
    const started = Promise.withResolvers();
    const { impl, created, prompts, destroyed } = browser(async function* (_, { signal }) {
      yield 'A partial reply.';
      const stopped = new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
      });
      started.resolve();
      await stopped;
    });
    const { id: session } = await impl.createLanguageModel({}, { origin: 'app' });
    const { id: response } = await impl.promptStreaming({ session, input: 'A question' }, app);
    await started.promise;
    const queued = impl.prompt({ session, input: 'Follow up' }, app);
    const settled = [];
    const appended = impl.appendLanguageModel({ session, input: 'An appended question' });
    const cloned = impl.cloneLanguageModel({ session });
    appended.then(value => settled.push(['append', value]));
    cloned.then(value => settled.push(['clone', value]));

    if (stop === 'destroy-session') await impl.destroyLanguageModel({ session });
    else if (stop === 'dispose') impl.dispose([session]);
    else impl.destroy();
    expect(await queued).toEqual({ error: 'AbortError' });
    // Drain the stream's cancellation and any browser creation already started during teardown.
    await new Promise(setImmediate);

    expect(settled).toEqual([
      ['append', { error: 'AbortError' }],
      ['clone', { error: 'AbortError' }],
    ]);
    expect(created).toHaveLength(1);
    expect(destroyed).toEqual([0]);
    expect(prompts).toEqual([{ id: 0, input: 'A question' }]);
    expect(await impl.languageModelResponse({ response })).toEqual({ error: 'InvalidStateError' });
    expect(impl.state()).toMatchObject({ sessions: [], responses: [] });
  });
}

test('a superseded browser rebuild cannot replace the session that completed a newer reply', async () => {
  const started = Promise.withResolvers(), creating = Promise.withResolvers(), release = Promise.withResolvers();
  const { impl, created, prompts, destroyed } = browser(async function* (input, { signal }) {
    if (input !== 'A') { yield `${input} reply.`; return; }
    yield 'A partial reply.';
    const stopped = new Promise((_, reject) => {
      signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
    });
    started.resolve();
    await stopped;
  }, undefined, id => {
    if (id === 1) { creating.resolve(); return release.promise; }
  });
  const { id: session } = await impl.createLanguageModel({}, { origin: 'app' });
  const { id: a } = await impl.promptStreaming({ session, input: 'A' }, app);
  await started.promise;
  await impl.abortLanguageModelResponse({ response: a });
  const { id: b } = await impl.promptStreaming({ session, input: 'B' }, app);
  await creating.promise;
  await impl.abortLanguageModelResponse({ response: b });
  expect(await impl.prompt({ session, input: 'C' }, app)).toMatchObject({ text: 'C reply.' });

  release.resolve();
  // Join the held creation and its continuations before checking which cache survived.
  await new Promise(setImmediate);
  expect(await impl.prompt({ session, input: 'D' }, app)).toMatchObject({ text: 'D reply.' });
  expect(prompts).toEqual([{ id: 0, input: 'A' }, { id: 2, input: 'C' }, { id: 2, input: 'D' }]);
  expect(created).toHaveLength(3);
  expect(created[2].initialPrompts).toEqual([
    { role: 'user', content: 'A' },
    { role: 'assistant', content: 'A partial reply.' },
  ]);
  expect(destroyed).toEqual([0, 1]);
  expect(await impl.languageModelResponse({ response: b })).toMatchObject({ state: 'aborted' });
});

for (const stop of [false, true]) {
  test(`a clone's pending prewarm ${stop ? 'is destroyed with its owner' : 'can serve its first prompt'}`, async () => {
    const creating = Promise.withResolvers(), release = Promise.withResolvers();
    const { impl, created, prompts, destroyed } = browser(async function* () { yield 'A reply.'; }, undefined, id => {
      if (id === 1) { creating.resolve(); return release.promise; }
    });
    const initialPrompts = [{ role: 'user', content: 'Earlier input' }];
    const source = await impl.createLanguageModel({ initialPrompts }, { origin: 'app' });
    const { id: session } = await impl.cloneLanguageModel({ session: source.id });
    const prewarm = impl.prewarmLanguageModel({ session }, app);
    await creating.promise;
    let reply;
    if (stop) await impl.destroyLanguageModel({ session });
    else reply = impl.prompt({ session, input: 'A question' }, tool);
    release.resolve();

    expect(await prewarm).toEqual(stop ? { error: 'AbortError' } : { id: session });
    if (reply) expect(await reply).toMatchObject({ text: 'A reply.' });
    expect(created).toHaveLength(2);
    expect(created[1].initialPrompts).toEqual(initialPrompts);
    expect(prompts).toEqual(stop ? [] : [{ id: 1, input: 'A question' }]);
    expect(destroyed).toEqual(stop ? [1] : []);
    expect(impl.state().sessions.map(s => s.id)).toEqual(stop ? [source.id] : [source.id, session]);
  });
}

test('an append invalidates a pending prewarm built without the appended input', async () => {
  const creating = Promise.withResolvers(), release = Promise.withResolvers();
  const { impl, created, prompts, destroyed } = browser(async function* () { yield 'A reply.'; }, undefined, id => {
    if (id === 1) { creating.resolve(); return release.promise; }
  });
  const source = await impl.createLanguageModel({}, { origin: 'app' });
  const { id: session } = await impl.cloneLanguageModel({ session: source.id });
  const prewarm = impl.prewarmLanguageModel({ session }, app);
  await creating.promise;
  expect(await impl.appendLanguageModel({ session, input: 'Remember this' })).toMatchObject({ id: session });
  release.resolve();
  expect(await prewarm).toEqual({ error: 'AbortError' });

  expect(await impl.prompt({ session, input: 'A question' }, app)).toMatchObject({ text: 'A reply.' });
  expect(created).toHaveLength(3);
  expect(created[2].initialPrompts).toEqual([{ role: 'user', content: 'Remember this' }]);
  expect(prompts).toEqual([{ id: 2, input: 'A question' }]);
  expect(destroyed).toEqual([1]);
});

for (const stop of ['destroy-session', 'dispose', 'destroy-app']) {
  test(`${stop} destroys a browser replacement that finishes after teardown`, async () => {
    const started = Promise.withResolvers(), creating = Promise.withResolvers(), release = Promise.withResolvers();
    const { impl, created, prompts, destroyed } = browser(async function* (_, { signal }) {
      const stopped = new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
      });
      started.resolve();
      await stopped;
    }, undefined, id => {
      if (id === 1) { creating.resolve(); return release.promise; }
    });
    const { id: session } = await impl.createLanguageModel({}, { origin: 'app' });
    const { id: response } = await impl.promptStreaming({ session, input: 'A question' }, app);
    await started.promise;
    const pending = impl.prompt({ session, input: 'Follow up' }, app);
    await impl.abortLanguageModelResponse({ response });
    await creating.promise;

    if (stop === 'destroy-session') await impl.destroyLanguageModel({ session });
    else if (stop === 'dispose') impl.dispose([session]);
    else impl.destroy();
    expect(await pending).toEqual({ error: 'AbortError' });
    release.resolve();
    await new Promise(setImmediate);

    expect(created).toHaveLength(2);
    expect(destroyed).toEqual([0, 1]);
    expect(prompts).toEqual([{ id: 0, input: 'A question' }]);
    expect(impl.state()).toMatchObject({ sessions: [], responses: [] });
  });
}

const tools = [{ name: 'charge', description: 'Record a charge', inputSchema: {
  type: 'object', properties: { n: { type: 'integer' } }, required: ['n'],
} }];
const calls = [1, 2].map(n => ({ type: 'tool-call', value: { callID: `c${n}`, name: 'charge', arguments: { n } } }));

for (const phase of ['buffered', 'stream-end']) {
  for (const stop of ['abort', 'cancel', 'dispose', 'destroy-session', 'destroy-app']) {
    test(`${stop} with ${phase} browser output prevents tool calls and preserves the ended response`, async () => {
      const stopped = Promise.withResolvers(), invoked = [];
      const stopResponse = async () => {
        const response = impl.state().responses[0].id;
        if (stop === 'abort') await impl.abortLanguageModelResponse({ response });
        else if (stop === 'cancel') impl.cancel(7);
        else if (stop === 'dispose') impl.dispose([response]);
        else if (stop === 'destroy-session') await impl.destroyLanguageModel({ session });
        else impl.destroy();
        stopped.resolve({ response, ended: await impl.languageModelResponse({ response }) });
      };
      const { impl, prompts } = browser(input => {
        if (typeof input !== 'string') return (async function* () { yield 'Done.'; })();
        if (phase === 'stream-end') return (async function* () {
          yield 'A partial reply.';
          yield calls;
          await stopResponse();
        })();
        const stream = new ReadableStream({ start(controller) {
          controller.enqueue('Buffered text.');
          controller.enqueue(calls);
          controller.close();
        } });
        void stopResponse();
        return stream;
      }, async (_, name, args) => {
        invoked.push({ name, args });
        return { text: 'null' };
      });
      const { id: session } = await impl.createLanguageModel({ tools }, { origin: 'app' });
      const pending = stop === 'cancel'
        ? impl.prompt({ session, input: 'Go' }, { ...app, request: 7 })
        : impl.promptStreaming({ session, input: 'Go' }, app);
      const { response, ended } = await stopped.promise;
      expect(ended).toMatchObject(stop.startsWith('destroy') ? { error: 'InvalidStateError' } : {
        state: 'aborted', text: phase === 'buffered' ? '' : 'A partial reply.', toolCalls: [],
      });
      // Drain the closed stream and the tool loop before checking what did not run.
      await new Promise(setImmediate);
      expect(invoked).toEqual([]);
      expect(await impl.languageModelResponse({ response })).toEqual(ended);
      expect(prompts).toEqual([{ id: 0, input: 'Go' }]);
      if (stop === 'cancel') expect(await pending).toEqual({ error: 'AbortError' });
      else await pending;
    });
  }
}

for (const stop of ['abort', 'cancel', 'dispose', 'destroy-session', 'destroy-app']) {
  test(`${stop} during a tool handler prevents the remaining browser tool calls`, async () => {
    const entered = Promise.withResolvers(), handler = Promise.withResolvers(), invoked = [];
    const { impl, prompts } = browser(async function* () { yield calls; }, (handle, name, args) => {
      invoked.push({ handle, name, args });
      entered.resolve();
      return handler.promise;
    });
    const { id: session } = await impl.createLanguageModel({ tools }, { origin: 'app' });
    const pending = stop === 'cancel'
      ? impl.prompt({ session, input: 'Go' }, { ...app, request: 7 })
      : impl.promptStreaming({ session, input: 'Go' }, app);
    await entered.promise;
    const response = impl.state().responses[0].id;
    const calling = await impl.languageModelResponse({ response });
    expect(calling.state).toBe('calling-tool');
    expect(calling.toolCalls.map(c => c.id)).toEqual(['c1']);

    if (stop === 'abort') await impl.abortLanguageModelResponse({ response });
    else if (stop === 'cancel') impl.cancel(7);
    else if (stop === 'dispose') impl.dispose([response]);
    else if (stop === 'destroy-session') await impl.destroyLanguageModel({ session });
    else impl.destroy();
    const ended = await impl.languageModelResponse({ response });
    expect(ended).toMatchObject(stop.startsWith('destroy') ? { error: 'InvalidStateError' } : { state: 'aborted' });
    handler.resolve({ text: '{"ok":true}' });
    // Let the resumed tool loop finish its promise continuations before checking what did not run.
    await new Promise(setImmediate);

    expect(invoked).toEqual([{ handle: stop === 'cancel' ? session : response, name: 'charge', args: { n: 1 } }]);
    expect(await impl.languageModelResponse({ response })).toEqual(ended);
    expect(prompts).toEqual([{ id: 0, input: 'Go' }]);
    if (stop === 'cancel') expect(await pending).toEqual({ error: 'AbortError' });
    else await pending;
  });
}

test('an uninterrupted browser reply runs every tool and prompts with their results', async () => {
  const invoked = [];
  const { impl, prompts, created } = browser(async function* (input) {
    if (typeof input === 'string') yield calls;
    else yield 'Done.';
  }, async (_, name, args) => {
    invoked.push({ name, args });
    return { text: JSON.stringify(args.n) };
  });
  const { id: session } = await impl.createLanguageModel({ tools }, { origin: 'app' });
  expect(await impl.prompt({ session, input: 'Go' }, app)).toMatchObject({ text: 'Done.' });
  expect(invoked).toEqual([1, 2].map(n => ({ name: 'charge', args: { n } })));
  expect(prompts[1].input).toEqual([{ role: 'user', content: [1, 2].map(n => ({
    type: 'tool-response', value: { callID: `c${n}`, name: 'charge', result: [{ type: 'text', value: `${n}` }], error: undefined },
  })) }]);
  expect(created).toHaveLength(1);
});

for (const ending of ['resolves', 'rejects', 'destroy-session']) {
  test(`an append whose browser call ${ending === 'destroy-session' ? 'is held while its session is destroyed' : ending} holds the session until it settles`, async () => {
    const order = [], entered = Promise.withResolvers(), held = Promise.withResolvers();
    const { impl, created } = browser(async function* (input) { order.push(`prompt ${input}`); yield 'A reply.'; }, undefined, undefined,
      async (_, [{ content }]) => {
        order.push(`append ${content}`);
        if (content === 'First') {
          entered.resolve();
          await held.promise;
          if (ending === 'rejects') throw new DOMException('busy', 'InvalidStateError');
        }
        order.push(`appended ${content}`);
      });
    const { id: session } = await impl.createLanguageModel({}, { origin: 'app' });
    const first = impl.appendLanguageModel({ session, input: 'First' });
    await entered.promise;
    const reply = impl.prompt({ session, input: 'A question' }, app);
    const clone = impl.cloneLanguageModel({ session });
    const second = impl.appendLanguageModel({ session, input: 'Second' });
    await new Promise(setImmediate);
    expect(order).toEqual(['append First']);

    if (ending === 'destroy-session') {
      await impl.destroyLanguageModel({ session });
      held.resolve();
      expect(await reply).toEqual({ error: 'AbortError' });
      expect([await clone, await second]).toEqual([{ error: 'AbortError' }, { error: 'AbortError' }]);
      await first;
      expect(order).toEqual(['append First', 'appended First']);
      return;
    }
    held.resolve();
    expect(await first).toMatchObject({ id: session });
    expect(await reply).toMatchObject({ text: 'A reply.' });
    const copy = await clone;
    expect(await second).toMatchObject({ id: session });
    // A failed append leaves the browser session stale: the prompt rebuilds it with the appended input.
    expect(order).toEqual(ending === 'resolves'
      ? ['append First', 'appended First', 'prompt A question', 'append Second', 'appended Second']
      : ['append First', 'prompt A question', 'append Second', 'appended Second']);
    expect(created.map(c => c.initialPrompts)).toEqual(ending === 'resolves' ? [[]] : [[], [{ role: 'user', content: 'First' }]]);
    expect(impl.state().sessions.find(s => s.id === copy.id).turns).toBe(2);
  });
}

// The agent path (§9): a create waiting on the download it started ends when the preferred availability changes.
for (const after of ['available', 'unavailable']) {
  test(`a create waiting on a download answers when the model becomes ${after}`, async () => {
    const impl = implementation({ agent: true, now: () => 0, foreground: () => true, changed() {}, invoke: async () => ({ text: 'null' }) });
    implementations.push(impl);
    impl.preferred({ languageModelAvailability: { availability: 'downloadable' } });
    const created = impl.createLanguageModel({}, { origin: 'app' });
    expect(await impl.languageModelAvailability()).toMatchObject({ availability: 'downloading' });
    impl.preferred({ languageModelAvailability: { availability: after } });
    if (after === 'available') expect(await created).toMatchObject({ id: expect.stringMatching(/^session-/) });
    else expect(await created).toEqual({ error: 'NotSupportedError' });
  });
}

test('a clone queued under the agent takes no time on the session clock', async () => {
  let clock = 0;
  const impl = implementation({ agent: true, now: () => clock, foreground: () => true, changed() {}, invoke: async () => ({ text: 'null' }) });
  implementations.push(impl);
  impl.preferred({ responses: [{ text: 'one' }, { text: 'two' }] });
  const { id: session } = await impl.createLanguageModel({}, app);
  await impl.promptStreaming({ session, input: 'First' }, app);
  const clone = impl.cloneLanguageModel({ session });
  const { id: second } = await impl.promptStreaming({ session, input: 'Second' }, app);
  clock = 100;
  // The first reply's one token lands at 25 ms. The second reply begins then, behind the clone, and lands at 50 ms.
  expect(await impl.languageModelSession({ session })).toMatchObject({ responding: false });
  expect(await impl.languageModelResponse({ response: second })).toMatchObject({ state: 'complete', text: 'two' });
  expect(await clone).toMatchObject({ id: expect.stringMatching(/^session-/) });
});

test('a stream is kept by its call only while it is live, and a destroyed session keeps none', async () => {
  // The implementation's maps, recorded as it makes them: sessions, responses and requests.
  const maps = [], Original = globalThis.Map;
  globalThis.Map = class extends Original { constructor(...args) { super(...args); maps.push(this); } };
  let impl;
  try {
    impl = implementation({ agent: true, now: () => 0, foreground: () => true, changed() {} });
  } finally {
    globalThis.Map = Original;
  }
  implementations.push(impl);
  impl.preferred({ rate: 0 });
  const sizes = () => maps.map(m => m.size);
  const { id: session } = await impl.createLanguageModel({}, { origin: 'app' });
  for (let request = 1; request <= 100; request++) {
    const { id } = await impl.promptStreaming({ session, input: `question ${request}` }, { ...app, request });
    expect(await impl.languageModelResponse({ response: id })).toMatchObject({ state: 'complete' });
  }
  expect(sizes()).toEqual([1, 8, 0]);

  // A live one stays until its call is let go, which still aborts it.
  impl.preferred({ rate: 0, responses: [{ text: 'held', hold: true }, { text: 'held', hold: true }] });
  const { id: held } = await impl.promptStreaming({ session, input: 'held' }, { ...app, request: 101 });
  expect(sizes()[2]).toBe(1);
  impl.cancel(101);
  expect(await impl.languageModelResponse({ response: held })).toMatchObject({ state: 'aborted' });
  expect(sizes()[2]).toBe(0);

  await impl.promptStreaming({ session, input: 'held again' }, { ...app, request: 102 });
  await impl.destroyLanguageModel({ session });
  expect(sizes()).toEqual([0, 0, 0]);
});

test('an unscripted constrained prompt under the agent returns each enum field\'s first member', async () => {
  // LLP 1133.016 §9: with no script entry, a constrained prompt answers the schema's first instance,
  // taking each required enum field's first member (neutral by LLP 1133 D7).
  const decl = JSON.parse(readFileSync(resolve(import.meta.dir, '../../local-auth/exact.json'), 'utf8'))
    .shapes.LocalAuthStatus;
  const properties = {}, required = [];
  for (const [name, ty] of Object.entries(decl)) {
    const optional = ty.startsWith('option<');
    const inner = optional ? ty.slice(7, -1) : ty;
    if (inner === 'bool') properties[name] = { type: 'boolean' };
    else if (inner.startsWith('enum<')) properties[name] = { type: 'string', enum: inner.slice(5, -1).split('|') };
    else continue;
    if (!optional) required.push(name);
  }
  const impl = implementation({ agent: true, now: () => 0, foreground: () => true, changed() {} });
  implementations.push(impl);
  const { id: session } = await impl.createLanguageModel({}, app);
  const reply = await impl.prompt({
    session,
    input: 'Status',
    responseConstraint: JSON.stringify({ type: 'object', properties, required }),
  }, app);
  expect(reply).toEqual({
    available: false,
    biometry: 'none',
    deviceCredential: false,
    state: 'unknown',
    presenceSecrets: false,
  });
});

test('browser contextoverflow marks the active response overflowed and ignores replaced sessions', async () => {
  const held = Promise.withResolvers(), release = Promise.withResolvers();
  const { impl, platformSessions } = browser(async function* (input, _options, platformSession) {
    if (input === 'overflow-whole') {
      platformSession.dispatchEvent(new Event('contextoverflow'));
      yield 'Evicted.';
      return;
    }
    if (input === 'overflow-stream') {
      yield 'Part 1.';
      platformSession.dispatchEvent(new Event('contextoverflow'));
      held.resolve();
      await release.promise;
      yield ' Part 2.';
      return;
    }
    yield 'Clean.';
  });
  const { id: session } = await impl.createLanguageModel({}, app);

  // A browser contextoverflow during a whole prompt marks both the session and that response.
  const first = await impl.prompt({ session, input: 'overflow-whole' }, app);
  expect(first).toMatchObject({ text: 'Evicted.', overflowed: true });
  expect(impl.state().sessions[0].overflowed).toBe(true);

  // A subsequent prompt without overflow reads overflowed: false.
  expect(await impl.prompt({ session, input: 'plain' }, app)).toMatchObject({ text: 'Clean.', overflowed: false });

  // A browser contextoverflow during a streaming prompt is visible on the live response and sticks on completion.
  const { id: streamed } = await impl.promptStreaming({ session, input: 'overflow-stream' }, app);
  await held.promise;
  expect(await impl.languageModelResponse({ response: streamed })).toMatchObject({ state: 'generating', overflowed: true });
  release.resolve();
  expect(await impl.prompt({ session, input: 'after-stream' }, app)).toMatchObject({ text: 'Clean.', overflowed: false });
  expect(await impl.languageModelResponse({ response: streamed })).toMatchObject({ state: 'complete', overflowed: true });

  // Aborting a prompt invalidates and replaces the platform session on the next prompt; a late event on the old
  // platform session must not mark the new response overflowed.
  const oldPlatform = platformSessions.get(0);
  const { id: aborted } = await impl.promptStreaming({ session, input: 'overflow-stream' }, app);
  await impl.abortLanguageModelResponse({ response: aborted });
  expect(await impl.prompt({ session, input: 'post-rebuild' }, app)).toMatchObject({ text: 'Clean.', overflowed: false });
  expect(platformSessions.size).toBe(2);
  const { id: fresh } = await impl.promptStreaming({ session, input: 'plain-stream' }, app);
  oldPlatform.dispatchEvent(new Event('contextoverflow'));
  expect(await impl.languageModelResponse({ response: fresh })).toMatchObject({ overflowed: false });
});

test('turnCost counts full replayed tool arguments and results rather than 4 KB previews', async () => {
  const bigArg = 'a'.repeat(5000);
  const bigResult = 'r'.repeat(10000);
  const bigTools = [{ name: 'fetchDoc', description: 'Read a document', inputSchema: {
    type: 'object', properties: { query: { type: 'string' } }, required: ['query'],
  } }];
  const impl = implementation({
    agent: true, now: () => 0, foreground: () => true, changed() {},
    invoke: async () => ({ text: bigResult }),
  });
  implementations.push(impl);
  impl.preferred({
    rate: 0,
    contextWindow: 5000,
    responses: [
      { toolCalls: [{ name: 'fetchDoc', arguments: { query: bigArg } }], text: 'Got it.' },
      { text: 'Second reply.' },
    ],
  });
  const { id: session } = await impl.createLanguageModel({ tools: bigTools }, app);
  const { id: first } = await impl.promptStreaming({ session, input: 'Load doc' }, app);
  // Wait for the agent's asynchronous tool call dispatch to finish.
  for (let i = 0; i < 20; i++) {
    const info = await impl.languageModelResponse({ response: first });
    if (info.state === 'complete') {
      // Response state keeps 4 KB previews, but contextUsage counts the full replayed bytes (~15 KB => > 3,750 tokens).
      expect(info.toolCalls[0].truncated).toBe(true);
      expect(info.toolCalls[0].arguments.length).toBeLessThanOrEqual(4096);
      expect(info.toolCalls[0].result.length).toBeLessThanOrEqual(4096);
      expect(info.contextUsage).toBeGreaterThan(3750);
      break;
    }
    await new Promise(r => setTimeout(r, 5));
  }
  const second = await impl.prompt({ session, input: 'x'.repeat(6000) }, app);
  // 1,504 tokens of new input + >3,750 tokens of turn 1 exceeds the 5,000-token window, evicting turn 1.
  expect(second).toMatchObject({ text: 'Second reply.', overflowed: true });
});
