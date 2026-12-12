// #2902: `serve --origin <dir>` serves a `push`-only origin directory (native
// streams and content-addressed blobs under `.exact/`, with no web root),
// returning 404 for non-stream routes and private files while still refusing
// empty directories or origins with a broken web root.
import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { appDocumentPath, reservedPath, sha256, webRequestURL, webRootPath } from '../../../scripts/origin.mjs';
import { hostedPage } from '../hosting-rule.mjs';
mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true });

const serve = resolve(import.meta.dir, '../serve.mjs');
const freePort = () => {
  const free = Bun.serve({ port: 0, fetch: () => new Response() });
  const { port } = free;
  free.stop(true);
  return port;
};

async function startServe(dir, port) {
  let log = '';
  const child = spawn(process.execPath, [serve, '--port', String(port), '--loopback', '--origin', dir], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  for (const s of [child.stdout, child.stderr]) s.on('data', (b) => { log += b; });
  const listening = await new Promise((done) => {
    const end = Date.now() + 15_000;
    const poll = () => (log.includes('(serving') ? done(true) : child.exitCode !== null || Date.now() > end ? done(false) : setTimeout(poll, 50));
    poll();
  });
  return { child, log: () => log, listening };
}

async function stop(child) {
  if (child?.exitCode === null) {
    const ended = new Promise((r) => child.once('exit', r));
    child.kill('SIGTERM');
    await ended;
  }
}

test('serve --origin serves a push-only update origin without a web root (#2902)', async () => {
  const root = mkdtempSync(resolve(import.meta.dir, '../../../target/serve-origin-'));
  let server;
  try {
    const compat = 'a'.repeat(64);
    const blobBytes = Buffer.from('signed-bundle-payload');
    const digest = sha256(blobBytes);
    const headBody = JSON.stringify({ seq: 1, compatibility: compat, bundle: `../../../blobs/${digest}` });
    mkdirSync(join(root, '.exact', 'prod', compat), { recursive: true });
    mkdirSync(join(root, '.exact', 'blobs'), { recursive: true });
    writeFileSync(join(root, '.exact', 'prod', compat, 'exact.json'), headBody);
    writeFileSync(join(root, '.exact', 'prod', compat, '.lock'), '');
    writeFileSync(join(root, '.exact', 'blobs', digest), blobBytes);

    const port = freePort();
    server = await startServe(root, port);
    expect(server.listening, server.log()).toBe(true);

    const head = await fetch(`http://127.0.0.1:${port}/.exact/prod/${compat}/exact.json`);
    expect(head.status).toBe(200);
    expect(head.headers.get('cache-control')).toBe('no-store');
    expect(await head.text()).toBe(headBody);

    const blob = await fetch(`http://127.0.0.1:${port}/.exact/blobs/${digest}`);
    expect(blob.status).toBe(200);
    expect(blob.headers.get('cache-control')).toBe('public, max-age=31536000, immutable');
    expect(Buffer.from(await blob.arrayBuffer())).toEqual(blobBytes);

    const lock = await fetch(`http://127.0.0.1:${port}/.exact/prod/${compat}/.lock`);
    expect(lock.status).toBe(404);

    const index = await fetch(`http://127.0.0.1:${port}/`);
    expect(index.status).toBe(404);
    expect(index.headers.get('cache-control')).toBe('no-store');
  } finally {
    await stop(server?.child);
    rmSync(root, { recursive: true, force: true });
  }
});

test('serve --origin still refuses an empty directory or a broken web root (#2902)', () => {
  const empty = mkdtempSync(resolve(import.meta.dir, '../../../target/serve-origin-empty-'));
  const broken = mkdtempSync(resolve(import.meta.dir, '../../../target/serve-origin-broken-'));
  try {
    const emptyRes = spawnSync(process.execPath, [serve, '--port', String(freePort()), '--loopback', '--origin', empty], { encoding: 'utf8', timeout: 15_000 });
    expect(emptyRes.status).toBe(2);

    const compat = 'b'.repeat(64);
    mkdirSync(join(broken, '.exact', 'prod', compat), { recursive: true });
    writeFileSync(join(broken, '.exact', 'prod', compat, 'exact.json'), '{"seq":1}');
    mkdirSync(join(broken, '.exact', 'root', 'web'), { recursive: true });
    writeFileSync(join(broken, webRootPath), '{not-valid-json');
    const brokenRes = spawnSync(process.execPath, [serve, '--port', String(freePort()), '--loopback', '--origin', broken], { encoding: 'utf8', timeout: 15_000 });
    expect(brokenRes.status).toBe(2);
  } finally {
    rmSync(empty, { recursive: true, force: true });
    rmSync(broken, { recursive: true, force: true });
  }
});

test('webRequestURL and reservedPath treat leading // targets as paths, not authorities', () => {
  const stations = webRequestURL('//stations?q=1');
  expect([stations?.pathname, stations?.search]).toEqual(['//stations', '?q=1']);
  expect(webRequestURL('///stations?q=1')?.pathname).toBe('///stations');
  expect(webRequestURL(' //stations?q=1')?.pathname).toBe('//stations');
  expect(webRequestURL('//__dev/open')?.pathname).toBe('//__dev/open');
  expect(reservedPath('//__dev')).toBe(true);
  expect(reservedPath('//__dev/open')).toBe(true);
  expect(reservedPath('///__dev/open')).toBe(true);
  expect(reservedPath('/foo/__dev')).toBe(false);
  expect(appDocumentPath('//__dev/open', true)).toBe(false);

  const routes = [{ pattern: '/', render: 'client' }, { pattern: '/stations', render: 'client' }];
  const iter = hostedPage(stations.pathname, { navigation: true, miss: true, routes, file: function* () { return { body: '<html/>' }; } });
  expect(iter.next().value).toEqual({ status: 301, location: '/stations' });
});
