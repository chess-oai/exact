// Web build pipe-truncation regressions (#3315): large compiler diagnostics, --sizes tables,
// startSweep() stderr, trailing summaries (hostingNotes, built), and guardFlags refusals flush
// completely over backpressured pipes before the process exits.
import { expect, test } from 'bun:test';
import { spawn } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dir, '../..');
const WEB_BUILD = resolve(ROOT, 'host/web/build.mjs');
const WEB_JS_BUILD = resolve(ROOT, 'host/web-js/build.mjs');

async function runPiped(args, env = {}) {
  const child = spawn(process.execPath, args, {
    cwd: ROOT,
    env: { ...process.env, ...env },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const drain = async (stream) => {
    const chunks = [];
    for await (const chunk of stream) {
      chunks.push(chunk);
      await new Promise((done) => setImmediate(done));
    }
    return Buffer.concat(chunks).toString('utf8');
  };
  const closed = new Promise((done, fail) => {
    child.on('error', fail);
    child.on('close', (status, signal) => done({ status, signal }));
  });
  const [{ status, signal }, stdout, stderr] = await Promise.all([closed, drain(child.stdout), drain(child.stderr)]);
  return { status, signal, stdout, stderr };
}

test('host/web-js/build.mjs and host/web/build.mjs flush >1 MiB piped diagnostics, sweep logs, summaries, and guardFlags refusals', async () => {
  const scratch = mkdtempSync(resolve(tmpdir(), 'exact-web-build-pipe-'));
  const appDir = resolve(scratch, 'pipe-app');
  const jsOut = resolve(scratch, 'js-dist');
  const siteOut = resolve(appDir, 'dist');
  const sweepTarget = resolve(scratch, 'target');
  try {
    mkdirSync(appDir, { recursive: true });
    mkdirSync(sweepTarget, { recursive: true });
    writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({
      name: 'PipeApp',
      app: { id: 'com.exact.pipeapp', name: 'PipeApp' },
      host: { web: {} },
    }));
    // 2,500 unlabelled icon buttons emit >1 MiB of compiler warnings under EXACT_WARNINGS_WHOLE=1.
    writeFileSync(resolve(appDir, 'app.contract'), [
      'component App',
      '  action tap',
      '  view',
      '    column',
      '      button press=tap\n        image "symbol:star"\n'.repeat(2500),
    ].join('\n'));

    // 1. guardFlags refusal on host/web/build.mjs flushes cleanly over a pipe.
    const badFlag = await runPiped([WEB_BUILD, '--no-such-flag']);
    expect(badFlag.signal).toBeNull();
    expect(badFlag.status).toBe(2);
    expect(badFlag.stderr).toContain('unknown flag --no-such-flag');

    // 2. host/web-js/build.mjs with --sizes + >1 MiB compiler warnings flushes both streams and trailing `built`.
    const jsRes = await runPiped(
      [WEB_JS_BUILD, appDir, '--out', jsOut, '--render', 'none', '--sizes'],
      { EXACT_APP_DIR: appDir, EXACT_WARNINGS_WHOLE: '1' },
    );
    expect(jsRes.signal).toBeNull();
    expect(jsRes.status, jsRes.stderr.slice(-500)).toBe(0);
    expect(Buffer.byteLength(jsRes.stderr)).toBeGreaterThan(256 * 1024);
    expect(jsRes.stdout).toContain(' B, built\n');
    expect(jsRes.stdout).toContain('Launch script ');
    expect(jsRes.stdout).toContain('Minified bytes by source module');

    // 3. host/web/build.mjs with >1 MiB startSweep stderr + >1 MiB compiler warnings + --out hostingNotes flushes all of them.
    const sweepBytes = 1536 * 1024;
    writeFileSync(resolve(sweepTarget, '.exact-sweep.json'), JSON.stringify({ at: 1, disabled: 'noatime' }));
    writeFileSync(resolve(sweepTarget, '.exact-sweep.log'), 'S'.repeat(sweepBytes) + '\nSWEEP-END\n');
    const webRes = await runPiped(
      [WEB_BUILD, appDir, '--out', siteOut, '--render', 'none'],
      { EXACT_APP_DIR: appDir, CARGO_TARGET_DIR: sweepTarget, EXACT_WARNINGS_WHOLE: '1' },
    );
    expect(webRes.signal).toBeNull();
    expect(webRes.status, webRes.stderr.slice(-500)).toBe(0);
    expect(Buffer.byteLength(webRes.stderr)).toBeGreaterThan(sweepBytes + 256 * 1024);
    expect(webRes.stderr).toContain('SWEEP-END');
    expect(webRes.stdout).toContain('B, built');
    expect(webRes.stdout).toContain('serve');
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}, 120_000);
