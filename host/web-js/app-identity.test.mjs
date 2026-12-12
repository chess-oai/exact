// app.ts's `appId` on the web (LLP 1030.008 D2): the build reads it through an app-local re-export, takes the base
// app's id or the selected variant's as the app, and refuses another app's. The page runs the variant's id either way.
import { expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { webCompiler } from './module.mjs';

test('the web build reads a re-exported appId, and under a variant takes the base’s or the variant’s', () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/web-js-identity-')), out = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Identity', app: { id: 'test.identity', name: 'Identity' }, variants: { dev: { idSuffix: '.dev', name: 'Identity Dev' } } }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "Identity"\n');
    writeFileSync(resolve(dir, 'app.ts'), "export { appId } from './identity';\nexport const grants = '';\nexport const answer = () => 'ok' as never;\n");
    const build = (appId, owner = dir) => {
      writeFileSync(resolve(dir, 'identity.ts'), `export const appId = ${JSON.stringify(appId)};\n`);
      return spawnSync(process.execPath, ['host/web-js/build.mjs', 'identity', '--out', out], {
        cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_VARIANT: 'dev', EXACT_VARIANT_APP: owner }, encoding: 'utf8',
      });
    };
    const refused = build('test.other');
    expect(refused.status, refused.stdout + refused.stderr).toBe(1);
    expect(refused.stderr).toContain('error: app.ts\'s appId is "test.other", but app.json\'s "app": { "id" } is "test.identity" (its top-level "id" is the web manifest\'s, another field) and its variant dev\'s is "test.identity.dev": export either id, or none');
    for (const [appId, owner] of [['test.identity'], ['test.identity.dev'], ['test.identity.dev', '']]) {
      const built = build(appId, owner);
      expect(built.status, built.stdout + built.stderr).toBe(0);
      expect(readFileSync(resolve(out, '.gen/ts-data.js'), 'utf8')).toContain('const appId = "test.identity.dev";');
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
