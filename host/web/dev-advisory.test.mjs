import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { classifyDevGeneration } from './dev-advisory.mjs';
import { need } from '../../scripts/coverage.mjs';
import { EXE } from '../../scripts/paths.mjs';
import { planGraph } from '../../scripts/publisher.mjs';

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

const targetDebug = () => resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target', 'debug');
const built = (...tools) => {
  const absent = tools.filter(tool => !existsSync(resolve(targetDebug(), `${tool}${EXE}`)));
  return absent.length ? `${absent.join(' and ')} not built: cargo build ${absent.map(tool => `-p ${tool}`).join(' ')}` : null;
};

const makeWebReceipt = (planBytes, sha256) => ({
  version: 1,
  trust: 'development',
  binary: { sha256: 'web-bin' },
  compat: {
    version: 1,
    id: '1111111111111111',
    target: 'wasm32-unknown-unknown',
    inputs: { app: 'dev.exact.advisory', platform: 'web', store: { L: '1' } },
  },
  graph: {
    version: 1,
    sources: {},
    artifacts: [{ name: 'app.plan', sha256, bytes: planBytes.length, kind: 'bundle', requires: {} }],
  },
});

const makeAppleReceipt = linked => ({
  version: 1,
  trust: 'development',
  binary: { sha256: 'mac-bin' },
  compat: {
    version: 1,
    id: 'abcdef1234567890',
    target: 'aarch64-apple-darwin',
    inputs: {
      app: 'dev.exact.advisory',
      platform: 'macos',
      store: { L: '1' },
      linked,
    },
  },
  graph: { version: 1, sources: {}, artifacts: [] },
});

test('dev advisory checks native Apple receipts against their own target graph instead of web.graph', () => {
  const planBytes = Buffer.from('plan-bytes');
  const sha256 = createHash('sha256').update(planBytes).digest('hex');
  const web = makeWebReceipt(planBytes, sha256);
  const previousWeb = { binary: 'web-bin', compat: web.compat, sources: {} };
  const calls = [];
  const graphFor = (_bytes, build) => {
    calls.push(build.compat.inputs.platform);
    return {
      version: 1,
      sources: {},
      artifacts: [
        {
          name: 'app.plan',
          sha256,
          bytes: planBytes.length,
          kind: 'bundle',
          requires: { appleUses: ['fold_accents'] },
        },
      ],
    };
  };

  const withoutCap = classifyDevGeneration({
    web,
    previousWeb,
    planBytes,
    assets: [],
    shaderDigests: new Map(),
    builtReceipts: [makeAppleReceipt([])],
    nativePending: new Map(),
    graphFor,
  });
  expect(calls).toEqual(['macos']);
  const macMissing = withoutCap.find(l => l.startsWith('macos '));
  expect(macMissing).toBeDefined();
  expect(macMissing).not.toContain('bundle candidate');
  expect(macMissing).toContain('fold_accents');

  const withCap = classifyDevGeneration({
    web,
    previousWeb,
    planBytes,
    assets: [],
    shaderDigests: new Map(),
    builtReceipts: [makeAppleReceipt(['fold_accents'])],
    nativePending: new Map(),
    graphFor,
  });
  const macLinked = withCap.find(l => l.startsWith('macos '));
  expect(macLinked).toContain('bundle candidate');
});

need('fixture', built('contract', 'exact-bake'))(
  'dev advisory asks real exact-bake graph for a native Apple receipt and refuses unlinked capabilities',
  () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-dev-advisory-'));
    try {
      const appDir = resolve(dir, 'app');
      const targetDir = resolve(dir, 'target');
      mkdirSync(appDir, { recursive: true });
      mkdirSync(targetDir, { recursive: true });
      writeFileSync(
        resolve(appDir, 'app.json'),
        JSON.stringify({ name: 'Advisory', app: { id: 'dev.exact.advisory', name: 'Advisory' } }),
      );
      // Uses `foldAccents`, which demands Apple capability `fold_accents`.
      writeFileSync(
        resolve(appDir, 'app.contract'),
        'component App\n  state q = "café"\n  view\n    text foldAccents(q)\n',
      );
      const compiler = resolve(targetDebug(), `contract${EXE}`);
      const bakeTool = resolve(targetDebug(), `exact-bake${EXE}`);
      const planPath = resolve(dir, 'app.plan');
      const compiled = spawnSync(compiler, ['build', resolve(appDir, 'app.contract'), '-o', planPath], {
        cwd: ROOT,
        encoding: 'utf8',
      });
      expect(compiled.status, compiled.stderr).toBe(0);
      const planBytes = readFileSync(planPath);
      const sha256 = createHash('sha256').update(planBytes).digest('hex');

      const web = makeWebReceipt(planBytes, sha256);
      const previousWeb = { binary: 'web-bin', compat: web.compat, sources: {} };
      const app = { id: 'dev.exact.advisory', dir: appDir, target: targetDir };
      const graphFor = (bytes, build) => planGraph(bakeTool, app, bytes, build.compat, process.env);

      // Inspect the real macOS plan card once so every unrelated input (formatVersion,
      // kernelSchema, commands, …) matches the installed binary and only `linked` varies.
      const baseApple = makeAppleReceipt([]);
      const realPlan = graphFor(planBytes, baseApple).artifacts.find(a => a.name === 'app.plan');
      expect(realPlan?.requires?.appleUses).toContain('fold_accents');
      const withMatchingCore = linked => ({
        ...baseApple,
        compat: {
          ...baseApple.compat,
          inputs: {
            ...baseApple.compat.inputs,
            commands: realPlan.requires.commands,
            formatDigest: realPlan.requires.formatDigest,
            formatVersion: realPlan.requires.formatVersion,
            kernelSchema: realPlan.requires.kernelSchema,
            linked,
          },
        },
      });
      const allAppleUses = realPlan.requires.appleUses;
      const withoutFoldAccents = allAppleUses.filter(item => item !== 'fold_accents');

      const withoutCap = classifyDevGeneration({
        web,
        previousWeb,
        planBytes,
        assets: [],
        shaderDigests: new Map(),
        builtReceipts: [withMatchingCore(withoutFoldAccents)],
        nativePending: new Map(),
        graphFor,
      });
      const macMissing = withoutCap.find(l => l.startsWith('macos '));
      expect(macMissing).toBeDefined();
      expect(macMissing).not.toContain('bundle candidate');
      expect(macMissing).toContain('fold_accents');

      const withCap = classifyDevGeneration({
        web,
        previousWeb,
        planBytes,
        assets: [],
        shaderDigests: new Map(),
        builtReceipts: [withMatchingCore(allAppleUses)],
        nativePending: new Map(),
        graphFor,
      });
      const macLinked = withCap.find(l => l.startsWith('macos '));
      expect(macLinked).toContain('bundle candidate');
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  },
);
