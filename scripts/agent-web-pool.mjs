// Shared headless Chrome process and static HTTP server for `test web` runs.
// Opens an isolated incognito CDP BrowserContext per test so concurrent workers
// share one browser process and one upfront dist check with full storage/cookie/
// viewport/timezone/fault isolation and guaranteed teardown on completion or signal.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import {
  Cdp,
  DESKTOP_INPUT,
  NO_SCROLLBARS,
  browserDiagnosticNoise,
  builtSettingLines,
  chromium,
  closeWindowsBrowser,
  copyCdpFailureContext,
  drivePagePort,
  launchFailure,
  launchLog,
  listenOn,
  netFlags,
  quitBrowser,
  refuseStale,
  removeBrowserProfile,
  retainCleanupError,
  webChanges,
  webNeeds,
} from './agent-launch.mjs';
import { waitAtMost } from './agent-wire.mjs';
import { VIEWPORT, assertWebDistApp, attachWebTarget, openWeb } from './agent-web.mjs';
import { resolveApp, webDist as defaultWebDist } from './app.mjs';
import { buildBase, bootedGeneration, leaseGeneration } from '../host/web/generations.mjs';
import { jsTargetBuild, serveBuildTree, serveStatic } from '../host/web/serve.mjs';
import { preparePlanWebBuild } from './agent-web-plan.mjs';

const ownWebBuild = (app, dist) =>
  app.dir &&
  app.target &&
  existsSync(resolve(app.dir, 'exact.mjs')) &&
  resolve(dist) === resolve(app.target, 'web-dist')
    ? `(cd '${String(app.dir).replaceAll("'", "'\\''")}' && bun exact.mjs web-build)`
    : null;

/** Create a lazy Chromium BrowserContext pool for running web tests against one built dist. */
export function createWebTestPool({ app, webDist, plan, env, port: fixed = null, noCache = false, onProcess } = {}) {
  let starting = null;
  let state = null;
  let closed = false;
  let closing = null;
  let signalHandler = null;

  const killGroupOnExit = () => {
    const child = state?.child;
    if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
    try {
      if (process.platform === 'win32') child.kill('SIGKILL');
      else process.kill(-child.pid, 'SIGKILL');
    } catch {}
  };

  const cleanupState = async (s) => {
    if (!s) return;
    process.off('exit', killGroupOnExit);
    if (signalHandler) {
      for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.off(sig, signalHandler);
      signalHandler = null;
    }
    try {
      if (s.child) {
        if (process.platform === 'win32') await closeWindowsBrowser(s.child, s.cdp, s.exited, s.profile);
        else {
          await quitBrowser(s.child, s.cdp, s.exited);
          await waitAtMost(s.exited, 2000);
        }
      }
    } finally {
      try { s.server?.close(); } catch {}
    }
    if (s.child && s.child.exitCode === null && s.child.signalCode === null) {
      throw new Error(`Chrome ${s.child.pid} did not exit; owned profile retained at ${s.profile}`);
    }
    if (s.profile) await removeBrowserProfile(s.profile);
    s.preparedPlan?.close();
    s.release?.();
  };

  const start = async () => {
    const baseEnv = { ...process.env, ...(env ?? {}) };
    const selected = resolveApp(app);
    const dist = resolve(webDist ?? defaultWebDist(selected));
    await assertWebDistApp(dist, selected);
    const js = jsTargetBuild(dist);
    const envHint =
      selected.outside || webDist || process.env.EXACT_WEB_DIST
        ? `EXACT_APP_DIR=${selected.dir} EXACT_WEB_DIST=${dist} `
        : '';
    const command =
      (js && ownWebBuild(selected, dist)) ||
      `${envHint}bun host/web/build.mjs ${selected.crate('web')}${js ? '' : ' --wasm'}`;
    refuseStale('web', resolve(dist, '.exact-build.json'), webChanges(dist, selected).all, command);

    const preparedPlan = js && plan
      ? preparePlanWebBuild({ selected, dist, plan, env: baseEnv, noCache })
      : null;
    const served = preparedPlan?.served ?? dist;

    const pinned = js ? await bootedGeneration(served) : null;
    const release = pinned ? leaseGeneration(served, pinned) : () => {};
    let gone = null;
    const server = createServer({ maxHeaderSize: 128 * 1024 }, (req, res) => {
      if (req.url === '/__plan' && plan) {
        res.writeHead(200, { 'content-type': 'application/octet-stream' });
        res.end(readFileSync(plan));
        return;
      }
      if (req.url === '/favicon.ico') {
        res.writeHead(204);
        res.end();
        return;
      }
      if (js) {
        res.once('finish', () => {
          if (res.statusCode === 410) gone ??= pinned;
        });
        return serveBuildTree(served, req, res, { pinned });
      }
      serveStatic(dist, req, res);
    });

    const pagePort = drivePagePort(fixed, null, true, baseEnv);
    try {
      await listenOn(server, pagePort, '127.0.0.1', undefined, !!fixed, baseEnv);
    } catch (error) {
      server.close();
      preparedPlan?.close();
      release();
      throw error;
    }
    const port = server.address().port;
    if (!openWeb.said) {
      console.error(
        `${(openWeb.said = `web: ${selected.name} served at http://127.0.0.1:${port}${js ? buildBase(served) : '/'}`)}${fixed ? '' : ' (--port <n> or EXACT_PORT picks the port)'}`,
      );
    }

    const { executable: chrome, unavailable } = chromium({ needs: webNeeds(selected) });
    const missing = (error) =>
      `web carrier unavailable: ${error.code === 'ENOENT' && unavailable ? unavailable : `${chrome}: ${error.code}; install Playwright's Chromium, or set CHROME`} (docs/testing.md, Browsers)`;
    const scale = Number(baseEnv.EXACT_SCALE) || 0;
    const profile = mkdtempSync(resolve(tmpdir(), 'exact-agent-pool-'));
    let child;
    try {
      child = spawn(
        chrome,
        [
          '--headless=new',
          DESKTOP_INPUT,
          '--remote-debugging-pipe',
          `--window-size=${VIEWPORT[0]},${VIEWPORT[1]}`,
          NO_SCROLLBARS,
          ...(scale ? [`--force-device-scale-factor=${scale}`] : []),
          '--enable-unsafe-webgpu',
          '--disable-smooth-scrolling',
          `--user-data-dir=${profile}`,
          '--no-sandbox',
          '--disable-extensions',
          '--disable-background-networking',
          '--disable-component-update',
          '--no-first-run',
          '--no-default-browser-check',
          '--use-mock-keychain',
          '--password-store=basic',
          ...netFlags(baseEnv),
          'about:blank',
        ],
        { detached: process.platform !== 'win32', stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe'], windowsHide: true },
      );
      if (!child.pid) {
        await new Promise((ok, fail) => {
          child.once('spawn', ok);
          child.once('error', fail);
        });
      }
    } catch (error) {
      server.close();
      rmSync(profile, { recursive: true, force: true });
      preparedPlan?.close();
      release();
      throw new Error(missing(error));
    }
    onProcess?.(child);

    const launchTail = launchLog();
    let partial = '';
    const onLine = (l) => {
      if (!l) return;
      launchTail.add(l);
      if (!browserDiagnosticNoise(l)) s.browserLines.push('chrome: ' + l);
    };
    const s = {
      child,
      cdp: new Cdp(child.stdio[3], child.stdio[4]),
      exited: null,
      profile,
      server,
      port,
      dist,
      served,
      js,
      preparedPlan,
      release,
      scale,
      baseEnv,
      browserLines: [],
      isGone: () => gone,
    };
    child.stderr.on('data', (d) => {
      const parts = (partial + d).split('\n');
      partial = parts.pop();
      parts.forEach(onLine);
    });
    child.stderr.on('end', () => {
      onLine(partial);
      partial = '';
    });
    const stdioClosed = new Promise((r) => child.on('close', r));
    s.exited = new Promise((r) => {
      child.on('exit', (code, signal) => {
        s.cdp.fail(`Chrome exited (${code ?? signal})`);
        r();
      });
      child.on('error', (error) => {
        s.cdp.fail(missing(error));
        r();
      });
    });

    state = s;
    process.once('exit', killGroupOnExit);
    signalHandler = (signal) => {
      for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.off(sig, signalHandler);
      signalHandler = null;
      killGroupOnExit();
      if (process.listenerCount(signal) === 0) process.kill(process.pid, signal);
    };
    for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.once(sig, signalHandler);

    try {
      await s.cdp.send('Target.getTargets').catch(async (error) => {
        await waitAtMost(stdioClosed, 1000);
        if (partial) launchTail.add(partial);
        throw copyCdpFailureContext(
          error,
          launchFailure(error, launchTail, { alive: child.exitCode === null && child.signalCode === null, chrome }),
        );
      });
    } catch (error) {
      state = null;
      try { await cleanupState(s); } catch (failure) { retainCleanupError(error, failure); }
      throw error;
    }
    return s;
  };

  const ensureReady = () => {
    if (closed) return Promise.reject(new Error('web test pool is closed'));
    return (starting ??= start().catch((error) => {
      starting = null;
      throw error;
    }));
  };

  return {
    async openTarget({ size = VIEWPORT, facts, storage, env: targetEnv, location, world, mediaClock = 'wall', lineHeight = null }) {
      const s = await ensureReady();
      const { browserContextId } = await s.cdp.send('Target.createBrowserContext');
      let disposed = false;
      const disposeContext = async () => {
        if (disposed) return;
        disposed = true;
        if (!s.cdp.closed) {
          await s.cdp.send('Target.disposeBrowserContext', { browserContextId }).catch(() => {});
        }
      };
      try {
        const { targetId } = await s.cdp.send('Target.createTarget', { url: 'about:blank', browserContextId });
        const { sessionId } = await s.cdp.send('Target.attachToTarget', { targetId, flatten: true });
        return await attachWebTarget({
          cdp: s.cdp,
          sessionId,
          close: disposeContext,
          hostLines: builtSettingLines(s.dist),
          port: s.port,
          served: s.served,
          dist: s.dist,
          js: s.js,
          plan,
          world,
          pageURL: undefined,
          location,
          size,
          scale: s.scale,
          facts,
          storage,
          env: { ...s.baseEnv, ...(targetEnv ?? {}) },
          mediaClock,
          lineHeight,
          isGone: s.isGone,
        });
      } catch (error) {
        try { await disposeContext(); } catch (failure) { retainCleanupError(error, failure); }
        throw error;
      }
    },
    close() {
      closed = true;
      return (closing ??= (async () => {
        const current = starting ? await starting.catch(() => null) : state;
        const target = current ?? state;
        state = null;
        if (target) await cleanupState(target);
      })());
    },
  };
}
