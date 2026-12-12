import { test, expect } from 'bun:test';
import { createServer } from 'node:net';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { main } from './agent.mjs';
import { runTests } from './agent-test.mjs';

function makeServerApp(dir, port, { built = true } = {}) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'Scoped Server',
    app: { id: 'com.example.scopedserver', name: 'Scoped Server' },
    host: { web: {}, ios: { minimumOS: '17.0', deviceFamily: ['iphone'] } },
    server: { database: false },
  }, null, 2));
  writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    text "hi"\n');
  writeFileSync(join(dir, 'app.ts'), `export const grants = 'net.fetch http://127.0.0.1:${port}';\nexport const answer = () => ({ ok: true });\n`);
  writeFileSync(join(dir, 'server.ts'), `Bun.serve({ hostname: '127.0.0.1', port: ${port}, fetch: () => new Response('ok') });\n`);
  if (built) {
    mkdirSync(join(dir, '.exact'), { recursive: true });
    writeFileSync(join(dir, '.exact/typescript-inputs.json'), JSON.stringify({ modules: [['app.ts', join(dir, 'app.ts')]], types: [] }));
  }
}

function holdPort() {
  return new Promise((resolvePort, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      resolvePort({ port: server.address().port, close: () => new Promise(r => server.close(r)) });
    });
  });
}

test('test ios web.test.contract skips without starting the app server or failing on a held port (#3609)', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-server-')));
  const held = await holdPort();
  try {
    makeServerApp(dir, held.port);
    const webOnly = join(dir, 'web.test.contract');
    writeFileSync(webOnly, 'test "web only" on web\n  expect text "x" == "hi"\n');

    let serverStarts = 0, compiles = 0;
    const code = await main(
      ['ios', '--app', dir, '--test', webOnly],
      {
        withAppServer: async (_dir, fn) => { serverStarts++; return fn(null); },
        compileTestFile: () => {
          compiles++;
          return { properties: [], tests: [{ name: 'web only', hosts: ['web'], steps: [] }] };
        },
      },
    );
    expect(code).toBe(0);
    expect(serverStarts).toBe(0);
    expect(compiles).toBe(1);

    // Also prove real withAppServer + real Contract test compiler against the held port never trips when nothing launches.
    const realCode = await main(['ios', '--app', dir, '--test', webOnly]);
    expect(realCode).toBe(0);

    // Even when the app has no recorded module inputs (unbuilt app.ts), out-of-scope runs never call requestServer.
    const unbuiltDir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-unbuilt-')));
    try {
      makeServerApp(unbuiltDir, held.port, { built: false });
      const unbuiltTest = join(unbuiltDir, 'web.test.contract');
      writeFileSync(unbuiltTest, 'test "web only" on web\n  expect text "x" == "hi"\n');
      expect(await main(['ios', '--app', unbuiltDir, '--test', unbuiltTest])).toBe(0);
    } finally {
      rmSync(unbuiltDir, { recursive: true, force: true });
    }
  } finally {
    await held.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('test skips starting the app server when --only matches nothing or every test fails sourceHoldRefusal (#3609)', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-only-')));
  try {
    makeServerApp(dir, 18999);
    const file = join(dir, 'app.test.contract');
    writeFileSync(file, 'test "alpha"\n  expect text "x" == "hi"\n');

    let serverStarts = 0;
    const noMatch = await main(
      ['web', '--app', dir, '--test', file, '--only', 'does-not-exist'],
      {
        withAppServer: async (_dir, fn) => { serverStarts++; return fn(null); },
        compileTestFile: () => ({ properties: [], tests: [{ name: 'alpha', steps: [] }] }),
      },
    );
    expect(noMatch).toBe(0);
    expect(serverStarts).toBe(0);

    // Every matching test is refused before launch (`sourceHoldRefusal`: `hold source` on web).
    const refused = await main(
      ['web', '--app', dir, '--test', file],
      {
        withAppServer: async (_dir, fn) => { serverStarts++; return fn(null); },
        compileTestFile: () => ({
          properties: [],
          tests: [{ name: 'held source', steps: [{ op: 'hold-source', source: 'items', line: 2 }] }],
        }),
      },
    );
    expect(refused).toBe(1);
    expect(serverStarts).toBe(0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('test starts the app server and compiles each file once when a test is in scope (#3609)', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-in-scope-')));
  try {
    makeServerApp(dir, 18998);
    const file = join(dir, 'app.test.contract');
    writeFileSync(file, 'test "in scope"\n  expect text "x" == "hi"\n');

    let serverStarts = 0, compiles = 0, receivedAuthored = null;
    const authored = { properties: [], tests: [{ name: 'in scope', hosts: ['web'], steps: [] }] };
    const code = await main(
      ['web', '--app', dir, '--test', file],
      {
        withAppServer: async (_dir, fn) => { serverStarts++; return fn({ url: 'http://127.0.0.1:18998' }, 'http://127.0.0.1:18998'); },
        compileTestFile: () => { compiles++; return authored; },
        runTests: async (opts) => {
          receivedAuthored = opts.authored;
          return { passed: 1, failed: 0, skipped: 0, results: [{ name: 'in scope', index: 0, failures: [], notes: [] }] };
        },
      },
    );
    expect(code).toBe(0);
    expect(serverStarts).toBe(1);
    expect(compiles).toBe(1);
    expect(receivedAuthored).toBe(authored);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('runTests skips backendPreflight and requestServer when no test launches on web (#3609)', async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'exact-3609-preflight-')));
  try {
    makeServerApp(dir, 1); // Port 1 is unreachable — backendPreflight would fail if reached.
    const dist = join(dir, 'dist/.gen');
    mkdirSync(dist, { recursive: true });
    writeFileSync(join(dist, 'admission-data.js'), 'export const tsGrantSet = { entries: [[1, "net.fetch http://127.0.0.1:1", []]] };');
    const r = await runTests({
      host: 'web',
      app: dir,
      webDist: join(dir, 'dist'),
      file: join(dir, 'ios.test.contract'),
      authored: { properties: [], tests: [{ name: 'ios only', hosts: ['ios'], steps: [] }] },
    });
    expect(r.passed).toBe(0);
    expect(r.failed).toBe(0);
    expect(r.skipped).toBe(1);
    expect(r.results).toEqual([{ name: 'ios only', index: 0, failures: [], notes: [], skipped: 'on ios' }]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
