import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { packageGrantAdvice } from './grant-advice.mjs';

test('packageGrantAdvice names each per-name grant alongside inherited interface grants', () => {
  const root = resolve(import.meta.dir, '..');
  const gs = JSON.parse(readFileSync(resolve(root, 'packages/global-shortcuts/exact.json'), 'utf8'));
  const advice = packageGrantAdvice(gs);
  assert.match(advice, /`device\.global-shortcuts` alone for globalShortcut or checkGlobalShortcut or globalShortcutStatus/);
  assert.match(advice, /`device\.global-pointer` alone for globalPointer/);

  // Single-grant interfaces keep the shared grantAdvice phrasing.
  const login = JSON.parse(readFileSync(resolve(root, 'packages/login-item/exact.json'), 'utf8'));
  assert.equal(
    packageGrantAdvice(login),
    'grant `device.login-item` alone (bun exact.mjs docs a capability that asks permission)',
  );
});
