// Development update advisory classification (LLP 1030 D3, LLP 1047.001 D13).
// Native receipts are classified against their own target's `exact-bake graph`
// plan card so a `--link plan` Apple binary's linked capability subset is checked.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { classifyArtifacts, developmentCandidate, HOST_DEV } from '../../scripts/app.mjs';
import { cohortReceipt } from '../../scripts/deploy.mjs';
import { EXE } from '../../scripts/paths.mjs';
import { planGraph } from '../../scripts/publisher.mjs';

/** Build `exact-bake` once lazily so `exact-bake graph` can inspect a plan for native receipts. */
export function createBakeGraphReader({ root, app, env, profile = HOST_DEV }) {
  let tool = null;
  return (planBytes, build) => {
    if (!tool) {
      const target = resolve(app.target, 'dev-tools');
      const r = spawnSync('cargo', ['build', '-q', '--profile', profile, '-p', 'exact-bake'], {
        cwd: root,
        env: { ...env, CARGO_TARGET_DIR: target },
        encoding: 'utf8',
      });
      if (r.error || r.status !== 0) {
        throw new Error(r.error?.message || r.stderr?.trim() || `could not build exact-bake (status ${r.status ?? r.signal})`);
      }
      tool = resolve(target, profile, `exact-bake${EXE}`);
    }
    mkdirSync(app.target, { recursive: true });
    return planGraph(tool, app, planBytes, build.compat, env);
  };
}

/** Classify a dev generation against the web cohort and each built native receipt. */
export function classifyDevGeneration({
  web,
  previousWeb,
  planBytes,
  assets,
  shaderDigests,
  builtReceipts,
  nativePending,
  graphFor,
}) {
  const planInfo = {
    sha256: createHash('sha256').update(planBytes).digest('hex'),
    bytes: planBytes.length,
  };
  const webCandidate = developmentCandidate(web, planInfo, assets, shaderDigests);
  const lines = [];
  for (const platform of ['web', 'macos', 'ios', 'linux']) {
    const receipts = platform === 'web' ? [web] : builtReceipts.filter(r => r.compat.inputs.platform === platform);
    if (!receipts.length) {
      lines.push(`${platform}: unbuilt; no actual target/grants receipt`);
      continue;
    }
    for (const build of receipts) {
      const cohort = platform === 'web' ? previousWeb : cohortReceipt(build);
      const changes = platform === 'web' ? [] : nativePending.get(build.compat.target + '/' + platform) ?? [];
      const candidate = platform === 'web'
        ? webCandidate
        : developmentCandidate({ ...web, graph: graphFor(planBytes, build) }, planInfo, assets, shaderDigests);
      const checked = classifyArtifacts({ ...candidate, binary: build.binary, pendingInputs: changes }, cohort);
      if (platform === 'web') {
        lines.push(`web: origin; ${checked.binary ? 'new program, reload' : 'plan/assets, restart with carry'}`);
      } else {
        lines.push(
          `${platform} ${build.compat.target} ${build.compat.id.slice(0, 8)}: ${checked.bundle ? 'bundle candidate' : checked.missing.join('; ')}${changes.length ? `; binary inputs changed (${changes.slice(0, 3).join(', ')}); rebuild to complete classification` : ''}`,
        );
      }
      lines.push(...checked.warnings);
    }
  }
  return lines;
}
