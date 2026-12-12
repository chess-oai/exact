import { test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseSync } from 'rolldown/utils';
import { check, configure } from '../../../js/bake/src/typescript.mjs';

test('desktop-accessibility bindings type-check standalone and with screen-capture', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-ax-binding-'));
  const app = join(root, 'app'), stage = join(root, 'stage'), scope = join(app, 'node_modules/@exact');
  const lib = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
  try {
    mkdirSync(scope, { recursive: true });
    mkdirSync(stage);
    writeFileSync(join(stage, '__exact_paths.json'), JSON.stringify({ app, mounts: [] }));
    const install = name => symlinkSync(resolve(import.meta.dir, '../..', name), join(scope, name), process.platform === 'win32' ? 'junction' : 'dir');
    const checkEntry = async source => {
      writeFileSync(join(stage, '__exact_entry.ts'), source);
      await configure(stage, false, parseSync);
      await check(stage, join(lib, 'tsc'), lib);
    };
    install('desktop-accessibility');
    await checkEntry(`
      import {
        accessibilityStatus,
        elementAtPoint,
        requestAccessibility,
        type AccessibilityStatus,
        type AccessibleElement,
      } from '@exact/desktop-accessibility';
      export async function setup(): Promise<AccessibilityStatus> {
        const status = await accessibilityStatus();
        return status.state === 'prompt' ? requestAccessibility() : status;
      }
      export async function describe(x: number, y: number): Promise<string> {
        const hit: AccessibleElement = await elementAtPoint({ x, y });
        const owner = hit.app.bundleId ?? hit.app.processName ?? hit.app.name;
        return \`\${hit.role}:\${hit.name}@\${hit.frame.x},\${hit.frame.y}#\${owner}(\${hit.app.pid})\`;
      }
    `);
    install('screen-capture');
    install('window-management');
    await checkEntry(`
      import { elementAtPoint } from '@exact/desktop-accessibility';
      import { captureScreens, getWindowAtPoint } from '@exact/screen-capture';
      import { getPointerPosition } from '@exact/window-management';
      export async function recordStep() {
        const { screenX: x, screenY: y } = await getPointerPosition();
        const hit = await elementAtPoint({ x, y });
        const win = await getWindowAtPoint({ x, y });
        const { captures: [shot] } = await captureScreens({ directory: 'app:/tmp', window: win.handle });
        return { role: hit.role, path: shot.path };
      }
    `);
  } finally { rmSync(root, { recursive: true, force: true }); }
});
