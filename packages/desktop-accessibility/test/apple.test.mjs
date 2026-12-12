import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

test.skipIf(process.platform !== 'darwin')('macOS DesktopAccessibility maps roles, protects secure fields, and checks trust', () => {
  const root = resolve(import.meta.dir, '../../..');
  mkdirSync(join(root, 'target'), { recursive: true });
  const out = mkdtempSync(join(root, 'target/desktop-accessibility-'));
  const run = (command, args) => {
    const result = spawnSync(command, args, { cwd: root, encoding: 'utf8', timeout: 120_000 });
    expect(result.status, `${command}: ${result.error ?? result.signal ?? ''}\n${result.stdout}\n${result.stderr}`).toBe(0);
  };
  try {
    run('xcrun', ['swiftc', '-parse-as-library', '-emit-library', '-static', '-module-name', 'ExactPackage',
      '-emit-module', '-emit-module-path', join(out, 'ExactPackage.swiftmodule'),
      'host/apple/modules/ExactPackage.swift', '-o', join(out, 'libExactPackage.a')]);
    run('xcrun', ['swiftc', '-parse-as-library', '-I', out, '-L', out, '-lExactPackage',
      'packages/desktop-accessibility/apple/DesktopAccessibility.swift',
      'packages/desktop-accessibility/test/apple.swift', '-o', join(out, 'desktop-accessibility-test')]);
    run(join(out, 'desktop-accessibility-test'), []);
  } finally { rmSync(out, { recursive: true, force: true }); }
}, 240_000);
