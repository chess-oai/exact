import { expect, test } from 'bun:test';
import { EventEmitter } from 'node:events';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createContractGraphReader, parseContractGraph } from '../dev-watch.mjs';

function fakeChild() {
  const child = new EventEmitter();
  child.stdout = new EventEmitter();
  child.killed = false;
  child.kill = () => { child.killed = true; };
  return child;
}

test('createContractGraphReader refreshes off the turn, coalesces concurrent calls, and cancels on close', async () => {
  const events = [];
  const children = [];
  let syncCalls = 0;
  const reader = createContractGraphReader({
    contractPath: '/tmp/app/app.contract',
    root: '/tmp',
    env: {},
    spawnSyncChild: () => { syncCalls++; return { stdout: '{"sources":[],"packages":[],"consulted":[]}' }; },
    spawnChild: (_cmd, args) => {
      events.push(`spawn:${children.length}:${args.at(-1)}`);
      const child = fakeChild();
      children.push(child);
      return child;
    },
    stopChild: child => { events.push('stop'); child.kill(); },
  });

  // Refresh after a generation announcement must not run synchronously before the current turn ends.
  const seen = [];
  events.push('push');
  reader.refresh(graph => seen.push([...graph.sources]));
  events.push('turn-end');
  expect(syncCalls).toBe(0);
  expect(children.length).toBe(0);
  expect(events).toEqual(['push', 'turn-end']);

  await new Promise(ok => setImmediate(ok));
  expect(children.length).toBe(1);
  expect(events).toEqual(['push', 'turn-end', 'spawn:0:/tmp/app/app.contract']);

  // Multiple refreshes while a read is in flight coalesce into one follow-up child.
  const secondSeen = [];
  reader.refresh(graph => secondSeen.push([...graph.sources]));
  reader.refresh(graph => secondSeen.push([...graph.sources]));
  expect(children.length).toBe(1);

  children[0].stdout.emit('data', JSON.stringify({
    sources: [{ path: '/tmp/app/a.contract', origin: 'app' }],
    packages: [],
    consulted: [],
  }));
  children[0].emit('close', 0);
  expect(seen).toEqual([['/tmp/app/a.contract']]);
  expect(children.length).toBe(2);

  children[1].stdout.emit('data', JSON.stringify({
    sources: [{ path: '/tmp/app/b.contract', origin: 'app' }],
    packages: [],
    consulted: [],
  }));
  children[1].emit('close', 0);
  expect(secondSeen.at(-1)).toEqual(['/tmp/app/b.contract']);
  expect([...reader.current().sources]).toEqual(['/tmp/app/b.contract']);

  // Closing cancels an in-flight refresh and suppresses late callbacks.
  const afterClose = [];
  reader.refresh(graph => afterClose.push(graph));
  await new Promise(ok => setImmediate(ok));
  expect(children.length).toBe(3);
  reader.close();
  expect(children[2].killed).toBe(true);
  children[2].emit('close', 0);
  expect(afterClose).toEqual([]);
});

test('parseContractGraph collects package roots, consulted files, and symlinked parents', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-contract-graph-'));
  try {
    const pkgTarget = resolve(dir, 'real-pkg');
    mkdirSync(pkgTarget, { recursive: true });
    writeFileSync(resolve(pkgTarget, 'ui.contract'), '');
    const nm = resolve(dir, 'node_modules');
    mkdirSync(nm, { recursive: true });
    const linked = resolve(nm, 'linked-pkg');
    symlinkSync(pkgTarget, linked);
    const consulted = resolve(linked, 'ui.contract');
    const graph = parseContractGraph(JSON.stringify({
      sources: [{ path: consulted, origin: 'package' }],
      packages: [{ root: linked }],
      consulted: [consulted],
    }));
    expect(graph.files.has(consulted)).toBe(true);
    expect(graph.dirs.has(realpathSync(pkgTarget))).toBe(true);
    expect(graph.shallow).toContainEqual([nm, 'linked-pkg']);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
