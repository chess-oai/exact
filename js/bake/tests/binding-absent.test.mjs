// LLP 1133.004 D5: an answerless send declared unsupported on the target skips the generated
// binding's argument bounds (`bounded`) so the engine checks admission, notes the absence once,
// and rejects `NotSupportedError` instead of `DataError`.
import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { moduleBinding } from '../src/__exact_binding.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const clipboard = JSON.parse(readFileSync(resolve(ROOT, 'packages/clipboard/exact.json'), 'utf8'));
const transpiler = new Bun.Transpiler({ loader: 'ts' });

let instance = 0;
async function loadBinding(target) {
  const ts = moduleBinding('@exact/clipboard', clipboard, [], () => [], {}, target);
  const js = `// instance ${++instance}\n${transpiler.transformSync(ts)}`;
  const url = `data:text/javascript;base64,${Buffer.from(js).toString('base64')}`;
  return await import(url);
}

test('known unsupported target skips bounded() and dispatches to host while keeping path grants', async () => {
  const mod = await loadBinding('linux');
  const seen = [];
  const prevModule = globalThis.__exact_module;
  try {
    globalThis.__exact_module = async body => {
      seen.push(body);
      return { error: 'NotSupportedError' };
    };
    const big = 'x'.repeat(1_048_577);
    const err = await mod.writeText(big).catch(e => e);
    expect(err.name).toBe('NotSupportedError');
    expect(seen).toHaveLength(1);
    expect(seen[0].extension).toBe('clipboard');
    expect(seen[0].send).toBe('writeText');

    // A keyed ClipboardItem still passes app:/ path strings to the host for path-grant admission.
    const item = new mod.ClipboardItem({ 'image/png': 'app:/secret.png', 'text/plain': big });
    const err2 = await mod.write([item]).catch(e => e);
    expect(err2.name).toBe('NotSupportedError');
    expect(seen).toHaveLength(2);
    expect(seen[1].args.data[0]['image/png']).toBe('app:/secret.png');
  } finally {
    globalThis.__exact_module = prevModule;
  }
});

test('multi-host binding (target=null) rejects DataError on macos and NotSupportedError on linux', async () => {
  const prevSync = globalThis.__exact_module_sync;
  const prevModule = globalThis.__exact_module;
  const prevFetch = globalThis.fetch;
  const big = 'x'.repeat(1_048_577);

  // 1. Synchronous target probe (`__exact_module_sync`) reporting linux -> skips bounded().
  try {
    const linuxSync = await loadBinding(null);
    const seen = [];
    globalThis.__exact_module_sync = req => req.extension === 'exact' && req.sync === 'target' ? 'linux' : null;
    globalThis.__exact_module = async body => { seen.push(body); return { error: 'NotSupportedError' }; };
    const err = await linuxSync.writeText(big).catch(e => e);
    expect(err.name).toBe('NotSupportedError');
    expect(seen).toHaveLength(1);
  } finally {
    globalThis.__exact_module_sync = prevSync;
    globalThis.__exact_module = prevModule;
    globalThis.fetch = prevFetch;
  }

  // 2. Async target probe (`exact-native:` query:target) reporting linux when sync is absent -> skips bounded().
  try {
    const linuxAsync = await loadBinding(null);
    const seen = [];
    delete globalThis.__exact_module_sync;
    delete globalThis.__exact_module;
    globalThis.fetch = async (url, init) => {
      const body = JSON.parse(init.body);
      seen.push(body);
      if (body.extension === 'exact' && body.query === 'target') {
        return new Response(JSON.stringify('linux'), { status: 200 });
      }
      return new Response(JSON.stringify({ error: 'NotSupportedError' }), { status: 200 });
    };
    const err = await linuxAsync.writeText(big).catch(e => e);
    expect(err.name).toBe('NotSupportedError');
    expect(seen.map(b => b.query ?? b.send)).toEqual(['target', 'writeText']);
  } finally {
    globalThis.__exact_module_sync = prevSync;
    globalThis.__exact_module = prevModule;
    globalThis.fetch = prevFetch;
  }

  // 3. Supported host (macos) still rejects DataError in bounded() before dispatching.
  try {
    const mac = await loadBinding(null);
    const seen = [];
    globalThis.__exact_module_sync = req => req.extension === 'exact' && req.sync === 'target' ? 'macos' : null;
    globalThis.__exact_module = async body => { seen.push(body); return null; };
    const err = await mac.writeText(big).catch(e => e);
    expect(err.name).toBe('DataError');
    expect(seen).toHaveLength(0);
  } finally {
    globalThis.__exact_module_sync = prevSync;
    globalThis.__exact_module = prevModule;
    globalThis.fetch = prevFetch;
  }
});
