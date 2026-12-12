import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { processCommands } from './processes.mjs';

test('processCommands raises maxBuffer above 1 MiB, parses pid/command rows, and fails on ps errors', () => {
  let seen;
  const rows = processCommands({
    spawn(cmd, args, opts) {
      seen = { cmd, args, opts };
      return { status: 0, stdout: '  42 /usr/bin/bun run app\n1007 /path/with spaces --flag=1\n\n' };
    },
  });
  assert.equal(seen.cmd, 'ps');
  assert.deepEqual(seen.args, ['-axo', 'pid=,command=']);
  assert.equal(seen.opts.encoding, 'utf8');
  assert.ok(seen.opts.maxBuffer >= (64 << 20));
  assert.deepEqual(rows, [
    { pid: 42, command: '/usr/bin/bun run app', line: '  42 /usr/bin/bun run app' },
    { pid: 1007, command: '/path/with spaces --flag=1', line: '1007 /path/with spaces --flag=1' },
  ]);

  assert.throws(() => processCommands({
    spawn: () => ({ status: null, error: Object.assign(new Error('spawnSync ps ENOBUFS'), { code: 'ENOBUFS' }), stdout: '' }),
  }), /ENOBUFS/);
  assert.throws(() => processCommands({
    spawn: () => ({ status: 1, stderr: 'ps failed\n', stdout: '' }),
  }), /ps failed/);
});

test.skipIf(process.platform === 'win32')('processCommands lists the current process', () => {
  const rows = processCommands();
  assert.ok(rows.some(r => r.pid === process.pid));
});
