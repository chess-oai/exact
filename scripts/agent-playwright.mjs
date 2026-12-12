// Firefox and WebKit carrier for scripts/agent.mjs. Chrome deliberately stays
// in agent-web.mjs on its direct CDP pipe; importing Playwright is deferred until
// one of these browsers is selected.
import { checkModeInPage, checkWebInputs, finishWebPrefer } from './agent-prefer.mjs';
import { isNavigationContextError, missingAdapterError, pageStateLine, storedScript, substitutesScript, unbootedPage } from './agent-web.mjs';
import { MalformedOperation, browserChord, keyArguments } from './agent-keys.mjs';
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { agentPage, faultSpec, backLayer, builtSettingLines, chromium, launchFacts, listenOn, netOptions, refuseStale, staleError, suiteBrowser, warnStale, webChanges, withEpoch, withFaults } from './agent-launch.mjs';
import { deliverClipboard, pasteChord } from './agent-keys.mjs';
import { pageAim, pagePoint, pageOutside } from './agent-aim.mjs';
import { builtAppMatches, jsTargetBuild, serveBuildTree, serveStatic } from '../host/web/serve.mjs'; import { buildBase, bootedGeneration, leaseGeneration } from '../host/web/generations.mjs';
import { resolveApp, webBuildCommand, webDist as defaultWebDist } from './app.mjs';
import { preparePlanWebBuild } from './agent-web-plan.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const PLAYWRIGHT = `bunx playwright@${JSON.parse(readFileSync(resolve(ROOT, 'package.json'), 'utf8')).devDependencies['playwright-core']}`;
const INSTALL = `${PLAYWRIGHT} install firefox webkit`;
const WORLD_LIMIT = 256 * 1024 * 1024;

const FIREFOX_PREFS = {
  'general.smoothScroll': false,
  'general.smoothScroll.mouseWheel': false,
  'mousewheel.system_scroll_override.enabled': false,
  'mousewheel.default.delta_multiplier_x': 100,
  'mousewheel.default.delta_multiplier_y': 100,
  'widget.gtk.overlay-scrollbars.enabled': true,
  'ui.prefersReducedTransparency': 0,
};

const systemLibraries = message => [...new Set([...message.matchAll(/\b(lib[\w.+-]+\.so(?:\.\d+)*)/g)].map(m => m[1]))];

export async function preferPlaywright({ name, emulated, page, frame, ask, media, pageFacts, mode = {}, tag = null }) {
  if (Object.hasOwn(pageFacts, 'safe-area')) throw new Error(`prefer safe-area: ${name} uses the device's insets; choose Chromium to set them`);
  const unsupported = Object.entries(media).find(([key, value]) => key === 'display-mode' || key === 'pointer' || key === 'hover' || key === 'any-pointer' || key === 'any-hover' || (key === 'prefers-reduced-transparency' && value !== 'no-preference') || (key === 'prefers-contrast' && !['more', 'no-preference'].includes(value)));
  if (unsupported) throw new Error(`${name} prefer cannot emulate ${unsupported[0]} ${unsupported[1]} through Playwright`);
  if (pageFacts['display-scale'] != null && pageFacts['display-scale'] !== 1) throw new Error(`${name} prefer cannot set display-scale ${pageFacts['display-scale']}: a browser's scale is fixed when it launches, and Playwright's is 1 here`);
  await checkWebInputs(pageFacts, mode, () => page.evaluate(checkModeInPage, mode), 1);
  const before = { ...emulated }, hasMode = Object.keys(mode).length > 0;
  let mediaApplied = false;
  const apply = async (target, restoring = false) => {
    await page.emulateMedia({ colorScheme: target['prefers-color-scheme'], reducedMotion: target['prefers-reduced-motion'], contrast: target['prefers-contrast'] });
    if (!restoring) mediaApplied = true;
    for (const k of Object.keys(emulated)) if (!Object.hasOwn(target, k)) delete emulated[k];
    Object.assign(emulated, target);
    await frame();
  };
  let pageReply = null, pageCommitted = false;
  try {
    await apply({ ...emulated, ...media });
    // @ref LLP 1121 D13 — the page's own `setMode`s, as the Chrome carrier sends them
    pageReply = Object.keys(pageFacts).length || hasMode ? await ask({ op: 'prefer', ...(Object.keys(pageFacts).length ? { page: pageFacts } : {}), ...(hasMode ? { mode } : {}) }) : null;
    if (pageReply?.error) throw new Error(pageReply.error);
    if (pageReply) pageCommitted = true;
    return await finishWebPrefer(pageReply, frame, () => page.evaluate(() => Object.fromEntries(Object.entries({ 'prefers-reduced-motion': ['reduce', 'no-preference'], 'prefers-reduced-transparency': ['reduce', 'no-preference'], 'prefers-contrast': ['more', 'less', 'custom', 'no-preference'], 'prefers-color-scheme': ['dark', 'light'] }).map(([k, vs]) => [k, vs.find(v => matchMedia(`(${k}: ${v})`).matches) ?? vs.at(-1)]))), pageReply ? { page: pageReply.page, ...(hasMode ? { mode: pageReply.mode } : {}) } : {}, tag);
  } catch (error) {
    const rollbackErrors = [];
    if (pageCommitted) {
      try {
        const back = await ask({ op: 'prefer', rollback: true });
        if (back?.error) rollbackErrors.push(back.error);
      } catch (re) {
        rollbackErrors.push(re?.message ?? String(re));
      }
    }
    if (mediaApplied) {
      try { await apply(before, true); }
      catch (re) { rollbackErrors.push(re?.message ?? String(re)); }
    }
    if (rollbackErrors.length) {
      throw new Error(`${error.message} (rollback failed: ${[...new Set(rollbackErrors)].join('; ')})`, { cause: error });
    }
    throw error;
  }
}

function unavailable(name, error) {
  const message = String(error?.message ?? error), libraries = systemLibraries(message);
  if (libraries.length) return new Error(`web carrier unavailable: ${name} missing system libraries: ${libraries.join(', ')}`);
  if (/Executable doesn't exist|download new browsers/i.test(message)) return new Error(`web carrier unavailable: ${name} not installed: ${INSTALL}`);
  return new Error(`web carrier unavailable: ${name}: ${message.replace(/\s+/g, ' ').trim()}`);
}

/** Why the engine `name` (chromium, firefox, webkit) cannot be driven here, or null: Chromium as agent-launch.mjs
 * `chromium` finds it; Firefox and WebKit as Playwright installs them and as they launch. That launch is the process's
 * `suiteBrowser`, which the test then shares, and one that fails is tried again by the next call. For tests to choose
 * themselves (scripts/coverage.mjs). */
export async function browserMissing(name) {
  if (name === 'chromium') return chromium().unavailable;
  const label = name === 'firefox' ? 'Firefox' : 'WebKit', executable = (await import('playwright-core'))[name].executablePath();
  if (!existsSync(executable)) return `${label} is missing at ${executable}; install it with ${PLAYWRIGHT} install ${name}`;
  try { await suiteBrowser(name, { timeout: 30_000 }); return null; }
  catch (error) {
    // Without the terminal colours of Playwright's call log
    const message = String(error?.message ?? error).replace(/\x1b\[[\d;]*m/g, ''), libraries = systemLibraries(message);
    if (libraries.length) return `${label} at ${executable} lacks system libraries ${libraries.join(', ')}; ${PLAYWRIGHT} install-deps ${name} installs them`;
    // The browser's own error lines, its headless notice aside, else Playwright's first line
    const said = new Set([...message.matchAll(/\[err\] (.+)/g)].map(m => m[1].trim().replace(/\.$/, '')).filter(line => !/running in headless mode/.test(line)));
    // macOS 27 reserves Firefox's app-data folder for Mozilla's signed Firefox, and Playwright's needs it to exist
    if (process.platform === 'darwin' && said.has('Could not find profile folder') && !existsSync(resolve(homedir(), 'Library/Application Support/Firefox')))
      return `${label} does not launch: it needs ~/Library/Application Support/Firefox, which macOS 27 lets only Mozilla's signed Firefox create; fixing this Mac takes a person, who installs Firefox from https://www.mozilla.org/firefox/ and opens it once`;
    return `${label} at ${executable} does not launch: ${[...said].join(' ') || message.split('\n')[0]}; ${PLAYWRIGHT} install --force ${name} reinstalls it`;
  }
}

/** Launch once without an app so a conformance run reports an engine-level
 * installation or library failure once, before iterating its apps. */
export async function probePlaywrightBrowser(name) {
  if (!['firefox', 'webkit'].includes(name)) throw new Error(`browser: firefox or webkit, not ${name}`);
  let server;
  try {
    const playwright = await import('playwright-core');
    server = await playwright[name].launchServer({ headless: true, ...netOptions().launch, ...(name === 'firefox' ? { firefoxUserPrefs: FIREFOX_PREFS } : {}) });
  } catch (error) { throw unavailable(name, error); }
  await server.close();
}

function worldFile(path) {
  if (statSync(path).size > WORLD_LIMIT) throw new Error('world carrier exceeds 256 MiB limit; inspect `state world:*` and reduce saved entities before `screenshot checkpoint.world world save`');
  const bytes = readFileSync(path);
  if (bytes.length > WORLD_LIMIT) throw new Error('world carrier exceeds 256 MiB limit; inspect `state world:*` and reduce saved entities before `screenshot checkpoint.world world save`');
  return bytes;
}

async function assertDist(dist, app) {
  if (!await builtAppMatches(dist, app)) throw staleError(`web dist is not a complete build for selected app ${app.id}; stale receipt ${resolve(dist, '.exact-build.json')}; run ${webBuildCommand(app, dist)}`);
}

async function files({ plan, pageURL, app, webDist, port, env, planCache, noCache }) {
  const selected = resolveApp(app), dist = resolve(webDist ?? defaultWebDist(selected));
  if (!pageURL) {
    await assertDist(dist, selected);
    const js = jsTargetBuild(dist), envHint = selected.outside || webDist || process.env.EXACT_WEB_DIST ? `EXACT_APP_DIR=${selected.dir} EXACT_WEB_DIST=${dist} ` : '';
    const command = webBuildCommand(selected, dist, js ? '' : ' --wasm', `${envHint}bun host/web/build.mjs ${selected.crate('web')}${js ? '' : ' --wasm'}`), changed = webChanges(dist, selected);
    refuseStale('web', resolve(dist, '.exact-build.json'), changed.app, command);
    warnStale('web', resolve(dist, '.exact-build.json'), changed.shared, `if they matter, run ${command}`);
  }
  const js = !pageURL && jsTargetBuild(dist);
  const preparedPlan = js && plan
    ? preparePlanWebBuild({ selected, dist, plan, env, noCache, cache: planCache })
    : null;
  const served = preparedPlan?.served ?? dist;
  // The drive's build, leased while its server runs (host/web/generations.mjs; agent-web.mjs's Chrome carrier does
  // the same).
  const pinned = js ? await bootedGeneration(served) : null, release = pinned ? leaseGeneration(served, pinned) : () => {};
  const server = createServer({ maxHeaderSize: 128 * 1024 }, (req, res) => {
    if (req.url === '/__plan' && plan) { res.writeHead(200, { 'content-type': 'application/octet-stream' }); res.end(readFileSync(plan)); return; }
    if (req.url === '/favicon.ico') { res.writeHead(204); res.end(); return; }
    if (js) return serveBuildTree(served, req, res, { pinned });
    serveStatic(dist, req, res);
  });
  server.once('close', release);
  // `--port`/EXACT_PORT (agent-launch.mjs `webPort`), else a free one.
  try {
    await listenOn(server, port ?? 0, '127.0.0.1', undefined, port != null, env);
  } catch (error) {
    server.close();
    preparedPlan?.close();
    throw error;
  }
  return { js, server, preparedPlan, url: pageURL ?? `http://127.0.0.1:${server.address().port}${js ? buildBase(served) : "/"}` };
}

const init = `
  addEventListener('click', event => {
    if (event.isTrusted) { performance.clearMarks('exact-agent-input'); performance.mark('exact-agent-input', {startTime: event.timeStamp}); }
  }, true);
  addEventListener('DOMContentLoaded', () => {
    document.documentElement.style.overscrollBehavior = 'none';
    const style = document.createElement('style');
    style.textContent = '*{scrollbar-width:none!important}*::-webkit-scrollbar{display:none!important}';
    document.head.append(style);
  });
`;

/** The page's boot time once its runtime is ready. A page that has not booted and become ready within `timeout` fails
 * with `what`, the wait's own error (a timeout, a closed target), the page's state and the last of its `lines`. */
export async function waitForBoot(page, what = 'the page never booted', { lines = [], timeout = 30000 } = {}) {
  // The first frame precedes the runtime's readiness, which a deferred module's fetch can hold: one limit covers both.
  // `exact.ready` is a promise where something is awaited (the wasm host, a development JS build's agent clock), else `true`.
  // No built page has its mark and an `exact` without `ready`: mount.js stamps the mark in the task where the entry assigns `ready`, the wasm host's `ready` is a getter from before its boot, and a rendered page's HTML holds no mark.
  try { await page.waitForFunction(() => !!globalThis.__exactSeedError || document.getElementById('exact-root')?.dataset.bootMs != null && !!globalThis.exact && Promise.resolve(globalThis.exact.ready).then(() => true), null, { timeout }); }
  catch (cause) {
    // `waitForFunction` has a limit where `evaluate` has none: a page whose script never yields cannot hold the error back.
    const state = await pageStateLine(page.waitForFunction(unbootedPage, null, { timeout: 1000 }).then(seen => seen.jsonValue()));
    throw new Error([what, `wait: ${String(cause?.message ?? cause).split('\n')[0]}`, state, ...lines.slice(-20)].join('\n'), { cause });
  }
  const seedError = await page.evaluate(() => globalThis.__exactSeedError ?? null);
  if (seedError) throw Object.assign(new Error(seedError), { testFailure: true });
  return Number(await page.locator('#exact-root').getAttribute('data-boot-ms'));
}

/** Keep Back and Forward entries when a reload changes launch parameters (LLP 1038 D7). */
export async function reloadPlaywrightPage(page, destination) {
  await page.evaluate(url => history.replaceState(history.state, '', url), destination);
  await page.reload({ waitUntil: 'commit' });
}

// A key by its `key` name or its code, on every target (as scripts/agent.mjs `cdpKey`).
const keyName = (code) => {
  if (code.length === 1) return code;
  if (/^Key[A-Z]$/.test(code)) return code;
  if (/^Digit[0-9]$/.test(code)) return code;
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  // Playwright's keyboard names F1–F12 only; Chrome's CDP and the native hosts press F13–F24.
  if (/^F(1[3-9]|2[0-4])$/.test(code)) throw new Error(`key: ${code} is not on Playwright's keyboard (F1–F12); Chrome, macOS, iOS and Linux press it`);
  const key = { Space: ' ', Enter: 'Enter', Escape: 'Escape', ContextMenu: 'ContextMenu', Tab: 'Tab', Backspace: 'Backspace', Delete: 'Delete', Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown', ArrowUp: 'ArrowUp', ArrowDown: 'ArrowDown', ArrowLeft: 'ArrowLeft', ArrowRight: 'ArrowRight', Shift: 'Shift', ShiftLeft: 'ShiftLeft', ShiftRight: 'ShiftRight', Control: 'Control', Alt: 'Alt', Meta: 'Meta' }[code];
  if (typeof key !== 'string') throw new MalformedOperation(`key: unsupported key ${code}`);
  return key;
};
// A chord (`Shift+Enter`, `Meta+s`, `+`), Playwright's own syntax: the keys
// to hold down in order, modifiers first.
export const chordKeys = (chord) => {
  const held = [];
  let rest = chord;
  for (let m; (m = /^(Shift|Control|Alt|Meta)\+(.+)$/.exec(rest)); rest = m[2]) held.push(m[1]);
  return [...held, keyName(rest)];
};

/** Hold a chord (`Shift`, `Shift+Meta`) around `act` and release it in
 * reverse, including when `act` throws. Playwright's mouse has no modifier
 * field; the keys are what make `shiftKey` true (drums R13). */
export async function withHeldKeys(keyboard, held, act) {
  const names = String(held ?? '').split('+').filter(Boolean);
  for (const key of names) await keyboard.down(key);
  try { return await act(); }
  finally { for (const key of [...names].reverse()) await keyboard.up(key).catch(() => {}); }
}

/** A key focuses its target when the target can take it. A button, a link, a
 * world and a held key require that (Chrome's `browserKey` throws otherwise).
 * Any other key leaves the focus where it is and still presses
 * (drums R13; docs/contract-for-agents.md). */
export async function focusForKey(id, required, focus) {
  const result = await focus(id);
  if (required && !result?.ok) throw new Error(result?.error ?? `view ${id} could not take focus`);
}

/** Mouse phases. `mouse` is named on down only; later phases keep that button.
 * A touch phase is refused: Playwright has no trusted touch stream, and a
 * synthetic one is not the same input (drums R13). */
export function playwrightPointer({ name, move, down, up, wait }) {
  let contact = null;
  const refused = (kind) => new Error(`${name} ${kind} unsupported: Playwright cannot produce trusted phased touches; synthetic dispatchEvent input is not equal input`);
  const phase = async (kind, opts, point) => {
    const mouse = kind === 'down' ? !!opts.mouse : !!contact;
    if (!mouse) throw refused(kind);
    if (kind === 'down') {
      if (contact) throw new Error('a contact is already down; use `tap up` first');
      const px = opts.x ?? point?.x, py = opts.y ?? point?.y;
      await move(px, py);
      await down();
      contact = { x: px, y: py };
      return { contact: opts.id, phase: 'down', at: [px, py], delivery: 'platform', pointer: 'mouse' };
    }
    if (!contact) throw new Error('no contact is down');
    if (kind === 'move') {
      const to = { x: opts.x ?? contact.x + (opts.dx ?? 0), y: opts.y ?? contact.y + (opts.dy ?? 0) };
      const ms = Math.max(0, opts.ms ?? 0), steps = Math.max(1, Math.round(ms / 16));
      for (let i = 1; i <= steps; i++) {
        const t = i / steps;
        await move(contact.x + (to.x - contact.x) * t, contact.y + (to.y - contact.y) * t);
        if (ms && !opts.virtual) await wait(ms / steps);
      }
      contact = to;
      return { phase: 'move', at: [to.x, to.y], delivery: 'platform' };
    }
    if (kind === 'hold') {
      if (opts.ms && !opts.virtual) await wait(opts.ms);
      return { phase: 'hold', at: [contact.x, contact.y], delivery: 'platform' };
    }
    // A mouse has no cancel: the button comes up where it is.
    const at = [contact.x, contact.y];
    await up();
    contact = null;
    return { phase: kind, at, delivery: 'platform' };
  };
  phase.release = async () => { if (!contact) return; await up().catch(() => {}); contact = null; };
  return phase;
}

/** Idle browsers that `poolBrowsers` keeps between drives, by engine and launch options; null when not pooling. */
let pool = null;
const shut = async ({ browser, server }) => { await browser?.close().catch(() => {}); await server?.close().catch(() => {}); };

/** Keep each engine's browser between this process's drives. Every drive still gets its own context (cookies,
 * storage, cache, permissions) and page, and a browser that disconnected is replaced. Conformance's targets share
 * browsers this way; every other drive launches its own. The returned function closes the kept browsers. */
export function poolBrowsers() {
  pool ??= new Map();
  return async () => {
    const idle = [...(pool?.values() ?? [])].flat();
    pool = null;
    await Promise.all(idle.map(shut));
  };
}

const MISSING_ADAPTER = '__EXACT_MISSING_AGENT_ADAPTER__';
const REPLACED_ADAPTER = '__EXACT_REPLACED_DOCUMENT__';

/** Pass an agent request through Playwright's `page.evaluate`, preserving `__proto__` keys and non-JSON values on `req.faults`. */
export async function evaluateAgentRequest(page, req, { isReplaced, checkDriven = false } = {}) {
  const faultEntries = req.faults && typeof req.faults === 'object' && !Array.isArray(req.faults)
    ? Object.entries(req.faults)
    : null;
  let reply;
  try {
    reply = await page.evaluate(
      ([request, entries, check, missing, replaced]) => {
        if (typeof globalThis.exact?.agentSettled !== 'function') {
          return check && !globalThis[Symbol.for('exact.drivenDocument')] ? replaced : missing;
        }
        return globalThis.exact.agentSettled(
          entries ? { ...request, faults: Object.fromEntries(entries) } : request,
        ).then(JSON.stringify);
      },
      [faultEntries ? { ...req, faults: null } : req, faultEntries, checkDriven, MISSING_ADAPTER, REPLACED_ADAPTER],
    );
  } catch (error) {
    if (isReplaced?.() || isNavigationContextError(error)) {
      throw missingAdapterError({ replaced: true, url: page.url(), cause: error });
    }
    throw error;
  }
  if (reply === REPLACED_ADAPTER || reply === MISSING_ADAPTER) {
    const replaced = reply === REPLACED_ADAPTER || Boolean(isReplaced?.());
    throw missingAdapterError({ replaced, url: replaced ? page.url() : '' });
  }
  return JSON.parse(reply);
}

/** Open Firefox or WebKit through Playwright. The page still owns Exact's
 * deterministic runner/motion clock; Playwright carries only browser IO. */
export async function openPlaywrightWeb({ browser: name, plan, world, size, url: pageURL, app, webDist, onProcess, reuse, storage, facts: givenFacts, parity = '', port = null, env = process.env, planCache = null, noCache = false }) {
  if (!['firefox', 'webkit'].includes(name)) throw new Error(`browser: chrome, firefox or webkit, not ${name}`);
  const facts = givenFacts ?? launchFacts({});
  if (reuse) await reuse.close(); // Chrome reuse is intentionally not crossed with another engine.
  const hosted = await files({ plan, pageURL, app, webDist, port, env, planCache, noCache });
  let browserServer, browser, context, page, poolKey;
  // Only Chrome keeps a named store's profile between drives (agent-web.mjs `openWeb`); here it is this drive's own.
  const hostLines = [...pageURL ? [] : builtSettingLines(resolve(webDist ?? defaultWebDist(resolveApp(app)))), ...storage === undefined ? [] : [`${name}: --storage ${storage} is this drive's own profile, emptied when it ends; Chrome keeps a store between drives`]];
  const closeFiles = () => {
    hosted.server.close();
    hosted.preparedPlan?.close();
  };
  try {
    const playwright = await import('playwright-core');
    const net = netOptions();
    poolKey = JSON.stringify([name, net.launch]);
    let held = pool?.get(poolKey)?.pop();
    while (held && !held.browser.isConnected()) { await shut(held); held = pool?.get(poolKey)?.pop(); }
    if (held) ({ server: browserServer, browser } = held);
    else {
      browserServer = await playwright[name].launchServer({ headless: true, ...net.launch,
        ...(name === 'firefox' ? { firefoxUserPrefs: FIREFOX_PREFS } : {}) });
      onProcess?.(browserServer.process());
      browser = await playwright[name].connect(browserServer.wsEndpoint());
    }
    // Firefox's Browser.setTimezoneOverride refuses Etc/UTC; pass UTC there.
    const timezoneId = name === 'firefox' && facts.timeZone === 'Etc/UTC' ? 'UTC' : facts.timeZone;
    context = await browser.newContext({ ...net.context, timezoneId, viewport: { width: size[0], height: size[1] }, screen: { width: size[0], height: size[1] }, deviceScaleFactor: 1, hasTouch: false /* fine pointer and hover, as Chrome's oracle; input is the mouse's */, colorScheme: 'light', reducedMotion: 'no-preference', contrast: 'no-preference' });
    page = await context.newPage();
  } catch (error) {
    await context?.close().catch(() => {});
    await shut({ browser, server: browserServer });
    closeFiles();
    throw unavailable(name, error);
  }
  // Return a pooled browser for the next drive once this drive's context is gone
  const close = async () => {
    await context.close().catch(() => {});
    if (pool && browser.isConnected()) pool.set(poolKey, [...(pool.get(poolKey) ?? []), { server: browserServer, browser }]);
    else await shut({ browser, server: browserServer });
    closeFiles();
  };
  try {
    page.on('console', msg => hostLines.push(`console.${msg.type()}: ${msg.text()}`));
    page.on('pageerror', error => hostLines.push(`exception: ${error.stack ?? error.message}`));
    const localOrigin = new URL(hosted.url).origin;
    const isExternalUrl = raw => {
      if (typeof raw !== 'string' || !raw || /^(?:about|data|blob|javascript):/i.test(raw)) return false;
      try { return new URL(raw, localOrigin).origin !== localOrigin; } catch { return true; }
    };
    let externalNetwork = false;
    page.on('request', req => { if (isExternalUrl(req.url())) externalNetwork = true; });
    page.on('websocket', ws => { if (isExternalUrl(ws.url())) externalNetwork = true; });
    await page.addInitScript(init + parity);
    if (world && !plan) {
      const encoded = worldFile(world).toString('base64');
      await page.addInitScript(value => { globalThis.exactWorldCarry = Uint8Array.from(atob(value), c => c.charCodeAt(0)); }, encoded);
    }
    let faultScript, faultHeader = '';
    const carryFaults = async route => {
      const request = route.request(), url = new URL(request.url());
      const carried = faultHeader && request.isNavigationRequest() && request.frame() === page.mainFrame()
        && url.origin === new URL(hosted.url).origin && ['', '1'].includes(url.searchParams.get('agent')) && url.searchParams.get('failFetch') === '1';
      const headers = { ...request.headers() };
      delete headers['x-exact-faults'];
      if (carried) headers['x-exact-faults'] = faultHeader;
      // Fetch one hop so a redirect cannot forward the table to another origin.
      if (carried) await route.fulfill({ response: await route.fetch({ headers, maxRedirects: 0 }) });
      else await route.continue();
    };
    const installFaults = async spec => {
      if (spec === undefined && faultScript) return;
      spec = faultSpec(spec ?? '');
      if (spec && !faultHeader) await page.route('**/*', carryFaults);
      if (!spec && faultHeader) await page.unroute('**/*', carryFaults);
      faultHeader = Buffer.from(spec).toString('base64');
      await faultScript?.dispose();
      faultScript = await page.addInitScript(({ spec, origin }) => {
        if (window === window.top && location.origin === origin) globalThis.__exactLaunchFaults = spec;
      }, { spec, origin: new URL(hosted.url).origin });
    };
    await installFaults(facts.failFetch);
    const address = agentPage(new URL(hosted.url), { facts, storage, env });
    let substituteScript;
    const installSubstitutes = async (values, restore = false) => {
      await substituteScript?.dispose();
      substituteScript = values && Object.keys(values).length ? await page.addInitScript(substitutesScript(values, address.origin, restore)) : undefined;
    };
    await installSubstitutes(facts.substitutes, facts.restoreSubstitutes);
    const stored = storedScript(env, address.origin);
    const seedScript = stored && await page.addInitScript(stored);
    let booted = false, documentReplaced = false;
    page.on('domcontentloaded', () => { if (booted) documentReplaced = true; });
    await page.goto(address.href, { waitUntil: 'commit' });
    let boot = await waitForBoot(page, 'the page never booted', { lines: hostLines });
    booted = true; documentReplaced = false;
    if (seedScript) {
      await seedScript.dispose();
      if (await page.evaluate(() => !!globalThis.__exactSeedStored)) throw Object.assign(new Error('stored: the web build did not load the initial persisted state'), { testFailure: true });
    }
    if (await page.evaluate(() => { globalThis[Symbol.for('exact.drivenDocument')] = true; return matchMedia('(prefers-reduced-transparency: reduce)').matches; })) throw new Error(`${name} cannot emulate the required prefers-reduced-transparency: no-preference launch fact`);
    if (plan && !hosted.js) {
      const carry = world ? worldFile(world).toString('base64') : null;
      await page.evaluate(async ({ carry }) => {
        if (carry) globalThis.exact.worldCarry = Uint8Array.from(atob(carry), c => c.charCodeAt(0));
        const bytes = await fetch('/__plan').then(r => r.arrayBuffer());
        await globalThis.exact.reload(new Uint8Array(bytes), true);
      }, { carry });
    }
    const frame = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))));
    const evaluate = expression => page.evaluate(expression);
    const rawAsk = async req => {
      if (req.op === 'tap' && req.resize !== undefined) {
        const pair = req.resize;
        if (Object.keys(req).some(k => !['op', 'resize'].includes(k)) || !Array.isArray(pair) || pair.length !== 2
          || !pair.every(n => Number.isInteger(n) && n >= 64 && n <= 4096) || pair[0] * pair[1] > 8388608) return { malformed: true, error: 'tap resize needs exactly two integer dimensions in 64...4096, area <= 8388608, and no other input fields' };
        await page.setViewportSize({ width: pair[0], height: pair[1] }); await frame();
        return { resized: pair, viewport: await page.evaluate(() => [innerWidth, innerHeight]), delivery: 'browser-viewport' };
      }
      // The tab closed with its `beforeunload` run (agent-web.mjs's Chrome carrier): a prevented one's dialog answered
      // "Stay".
      if (req.op === 'tap' && req.close !== undefined) {
        if (Object.keys(req).some(k => !['op', 'close'].includes(k)) || req.close !== true) return { malformed: true, error: 'tap close takes no other input fields' };
        const asked = new Promise(ok => page.once('dialog', ok)), gone = new Promise(ok => page.once('close', () => ok(null)));
        await page.close({ runBeforeUnload: true });
        const dialog = await Promise.race([asked, gone, new Promise(ok => setTimeout(() => ok(undefined), 5000))]);
        if (dialog === undefined) return { error: 'the page neither closed nor asked to stay within 5 s of closing it' };
        if (dialog === null) return { closed: true, delivery: 'browser-window', native: 'page.close' };
        await dialog.dismiss(); await frame();
        return { closed: false, kept: 'a `beforeunload` called `preventDefault()`: the browser asked to leave, answered "Stay"', delivery: 'browser-window', native: 'page.close' };
      }
      if (req.op === 'tap' && req.back !== undefined) { const r = await backLayer(req, { evaluate, escape: () => page.keyboard.press('Escape'), frame }); if (r) return r; } // an open dialog's Escape, else the page's Back (LLP 1116.006 D4)
      if (req.op === 'clock' && await page.evaluate(() => typeof ImageDecoder === 'undefined' && [...document.images].some(i => /\.(gif|webp)(?:[?#]|$)/i.test(i.currentSrc || i.src)))) throw new Error(`${name} clock refuses: this engine has no ImageDecoder, so an animated GIF/WebP would run on wall time`);
      return evaluateAgentRequest(page, req, { isReplaced: () => documentReplaced, checkDriven: true });
    };
    const ask = req => rawAsk(req).then(MalformedOperation.reply);
    const heldKeys = new Map();
    const emulated = { 'prefers-color-scheme': 'light', 'prefers-reduced-motion': 'no-preference', 'prefers-contrast': 'no-preference' };
    const focus = async (id, select = true) => {
      const r = await ask({ op: 'focus', id, select });
      if (r.error) throw new Error(r.error);
      return r;
    };
    const directFocus = (id, required) => focusForKey(id, required, view => page.evaluate(view => {
      const el = globalThis.exact.views.get(view);
      el?.focus();
      return { ok: document.activeElement === el };
    }, view));
    const browserKey = async (id, opts, requireFocus) => {
      keyArguments(opts);
      const isWorld = await page.evaluate(id => globalThis.exact?.gpu?.wantsInput(id) ?? false, id);
      if (isWorld) { const r = await ask({ op: 'focus', id, world: true }); if (r.error || !r.ok) throw new Error(r.error ?? `view ${id} could not take focus`); }
      else if (requireFocus) await directFocus(id, true);
      else await focus(id, false);
      const keys = chordKeys(opts.key), reply = phase => ({ typed: id, key: opts.key, ...(phase != null ? { phase } : {}), delivery: 'platform' });
      const up = async () => { for (const key of [...keys].reverse()) await page.keyboard.up(key); };
      const release = async () => { await up(); heldKeys.delete(opts.key); await frame(); return reply('up'); };
      try {
        for (const phase of opts.phase == null ? ['down', 'up'] : [opts.phase]) {
          // A repeat presses the held key again, which Playwright reports as `repeat`.
          if (phase === 'down') { for (const key of opts.repeat ? keys.slice(-1) : keys) await page.keyboard.down(key); heldKeys.set(opts.key, keys); }
          else { await up(); heldKeys.delete(opts.key); }
        }
        await frame();
      } catch (error) { if (opts.phase === 'down') error.release = release; throw error; }
      return { ...reply(opts.phase), ...(opts.phase === 'down' ? { release } : {}) };
    };
    let mouseAt = null;
    const moveMouse = async (x, y) => { await page.mouse.move(x, y); mouseAt = [x, y]; };
    const pointer = playwrightPointer({
      name,
      move: moveMouse,
      down: () => page.mouse.down(),
      up: () => page.mouse.up(),
      wait: (ms) => page.waitForTimeout(ms),
    });
    const carrier = {
      host: 'web', browser: name, phasedTouch: false, boot, hostLines, evaluate, launchFacts: facts,
      get externalNetwork() { return externalNetwork; },
      async gpuMs() { const ms = await page.locator('#exact-root').getAttribute('data-gpu-ms'); return ms == null ? null : Number(ms); },
      installSubstitutes,
      /** A fresh document on this page: its origin's storage emptied, or `keep`ing it (a test's `reload`, mail F19). */
      async reset({ keep = false, failFetch, substitutes, epoch } = {}) {
        await pointer.release();
        mouseAt = null;
        for (const keys of heldKeys.values()) for (const key of [...keys].reverse()) await page.keyboard.up(key).catch(() => {});
        heldKeys.clear();
        if (!keep) {
          await page.evaluate(async () => {
            sessionStorage.clear();
            localStorage.clear();
            await Promise.all((await indexedDB.databases?.() ?? []).map(({ name }) => name && new Promise(done => {
              const request = indexedDB.deleteDatabase(name);
              request.onsuccess = request.onerror = request.onblocked = done;
            })));
          });
          await context.clearCookies();
        }
        const destination = withEpoch(withFaults(keep ? page.url() : address.href, failFetch), epoch);
        if (!keep || substitutes !== undefined) await installSubstitutes(keep ? substitutes : facts.substitutes, keep || facts.restoreSubstitutes);
        await installFaults(failFetch ?? (keep ? undefined : facts.failFetch ?? ''));
        hostLines.length = 0;
        booted = false; documentReplaced = false;
        if (keep) await reloadPlaywrightPage(page, destination);
        // Firefox treats an unchanged fragment URL as same-document navigation.
        else if (await page.goto(destination, { waitUntil: 'commit' }) === null) await page.reload({ waitUntil: 'commit' });
        this.boot = await waitForBoot(page, 'the reused page never booted', { lines: hostLines });
        await page.evaluate(() => { globalThis[Symbol.for('exact.drivenDocument')] = true; });
        booted = true; documentReplaced = false;
      },
      ask,
      async reveal(id) { const r = await ask({ op: 'reveal', id }); if (r.scrolled) await frame(); return r; },
      prefer(media, pageFacts, fold = {}, mode = {}, tag = null) { return preferPlaywright({ name, emulated, page, frame, ask, media, pageFacts, mode, tag }); },
      async input(id, kind, opts) {
        if (kind === 'key') opts = { ...opts, key: await browserChord(opts.key, evaluate) };
        if (kind === 'history') { const reply = await ask({ op: 'tap', id, history: opts.history }); if (reply.error) throw new Error(reply.error); await frame(); return reply; }
        // @ref LLP 1098 D10 — the handler the browser would call, through the media glue's `act`, as the
        // Chrome carrier delivers it: no box is needed (an `audio` without controls has none).
        if (kind === 'mediasession') { const r = await page.evaluate(([id, action, seconds]) => globalThis.exact?.mediaSession?.act(id, action, seconds) ?? { error: 'mediasession: this page publishes no media session (no media glue)' }, [id, opts.mediaSession, opts.seconds ?? null]); MalformedOperation.reply(r); if (r.error) throw new Error(r.error); await frame(); return r; }
        if (kind === 'key' && (opts.phase != null || await page.evaluate(id => globalThis.exact?.gpu?.wantsInput(id) || globalThis.exact?.views?.get(id)?.matches('button, a[href], [role="button"], [role="link"]') || false, id).catch(error => { if (isNavigationContextError(error)) return false; throw error; }))) return browserKey(id, opts, true);
        const box = id == null ? null : (await ask({ op: 'layout' })).nodes.find(n => n.id === id);
        if (id != null && (!box || (box.w === 0 && box.h === 0))) throw new Error(`view ${id} has no box on screen`);
        const point = ['contextmenu', 'press', 'clicks', 'wheel', 'hover'].includes(kind) ? opts.at : null;
        const line = box && !point && (['press', 'contextmenu', 'dblclick', 'auxclick', 'clicks', 'hover'].includes(kind) || kind === 'wheel' && opts.hover)
          ? await page.evaluate(pagePoint, { id }) : null;
        let x = line ? line[0] : box ? box.x + (point?.[0] ?? box.w / 2) : undefined, y = line ? line[1] : box ? box.y + (point?.[1] ?? box.h / 2) : undefined;
        if (kind === 'press' || kind === 'key' || kind === 'type') {
          const request = kind === 'press' ? { op: 'tap', id, selector: opts.selector, x: opts.x, y: opts.y, at: opts.at }
            : { op: 'type', id, selector: opts.selector, ...(kind === 'key' ? { key: opts.key } : { text: opts.text }) };
          const guest = await ask(request);
          if (guest.guest === true || guest.handled === true) { if (guest.error) throw new Error(guest.error); await frame(); return { ...guest, at: [x, y] }; }
        }
        const outOfBox = box != null && point != null && (point[0] < 0 || point[1] < 0 || point[0] >= box.w || point[1] >= box.h);
        const placed = point != null || opts.x != null || opts.y != null;
        if (id != null && (['press', 'contextmenu', 'dblclick'].includes(kind) || (kind === 'hover' && outOfBox))) {
          let why = await page.evaluate(({ id, x, y, outOfBox, placed }) => { const view = globalThis.exact.views.get(id), el = globalThis.exact.backButton?.(view) ?? view, hit = (el?.getRootNode() ?? document).elementFromPoint(x, y); return !el ? null : !hit ? 'outside' : el === hit || el.contains(hit) || (!outOfBox && hit.contains(el)) ? null : `${hit.dataset?.view ? `node #${hit.dataset.view}` : hit.tagName.toLowerCase()} covers ${placed ? 'that point' : 'its middle'}`; }, { id, x, y, outOfBox, placed });
          if (why === 'outside') why = await page.evaluate(pageOutside, { id });
          if (why) throw new Error(`tap #${id} at (${x}, ${y}): ${why}`);
        }
        // A plain press presses what it names (LLP 1012 §1): beside a control its middle holds, or refused (agent-aim.mjs).
        let avoided;
        if (kind === 'press' && id != null && !point && opts.x == null && opts.y == null && opts.selector == null) {
          const aim = await page.evaluate(pageAim, { id, x, y });
          if (aim?.error) throw new Error(aim.error);
          if (aim?.at) { [x, y] = aim.at; avoided = aim.avoided; }
        }
        let hovered;
        if (['down', 'move', 'hold', 'up', 'cancel'].includes(kind)) {
          const reply = await pointer(kind, { ...opts, id }, { x, y });
          if (kind !== 'hold') await frame();
          return reply;
        }
        else if (kind === 'wheel') {
          // Firefox's default action scrolls one wheel event at most a page (plain HTML: a 1000 px wheel
          // moves a 300 px port 270 px); Chrome and WebKit scroll the whole delta. So in Firefox the trusted
          // wheel still reaches the page's handlers whole, but its default is taken over: unless a handler
          // cancelled it, the nearest scroller under the pointer that can move that way (scroll chaining, as
          // Chrome's) scrolls the whole delta in one step.
          if (name === 'firefox') await page.evaluate(() => {
            const take = e => {
              removeEventListener('wheel', take);
              if (e.defaultPrevented || e.ctrlKey) return;
              e.preventDefault();
              const movable = (el, dx, dy) => {
                const s = getComputedStyle(el), x = /(auto|scroll)/.test(s.overflowX), y = /(auto|scroll)/.test(s.overflowY);
                const right = el.scrollLeft < el.scrollWidth - el.clientWidth - 0.5, left = el.scrollLeft > 0.5, down = el.scrollTop < el.scrollHeight - el.clientHeight - 0.5, up = el.scrollTop > 0.5;
                return (dy && y && (dy > 0 ? down : up)) || (dx && x && (dx > 0 ? right : left));
              };
              let el = e.target instanceof Element ? e.target : null;
              while (el && el !== document.documentElement && el !== document.body && !movable(el, e.deltaX, e.deltaY)) el = el.parentElement;
              if (el && el !== document.documentElement && el !== document.body) el.scrollBy(e.deltaX, e.deltaY);
              else scrollBy(e.deltaX, e.deltaY);
            };
            globalThis.__exactAgentTakeWheel = take;
            addEventListener('wheel', take, { passive: false });
          });
          // A point outside the viewport reaches no element in either engine (no wheel event); Chrome's
          // compositor still scrolls the page by it, Firefox's nothing: the page is scrolled as Chrome's is.
          const outside = name === 'firefox' && await page.evaluate(([x, y]) => x < 0 || y < 0 || x >= innerWidth || y >= innerHeight, [x, y]);
          if (outside) {
            // A requested hover still moves the pointer there first, as Chrome's carrier does, leaving what it was over.
            if (opts.hover) { await moveMouse(x, y); hovered = [x, y]; await frame(); }
            await page.evaluate(([dx, dy]) => { removeEventListener('wheel', globalThis.__exactAgentTakeWheel); scrollBy(dx, dy); }, opts.wheel);
          }
          else await withHeldKeys(page.keyboard, opts.modifiers, async () => {
            // Keep the delivery point when hovering changes the target's box.
            if (opts.hover || mouseAt?.[0] !== x || mouseAt?.[1] !== y) {
              await moveMouse(x, y); hovered = [x, y];
              if (opts.hover) await frame();
            }
            await page.mouse.wheel(opts.wheel[0], opts.wheel[1]);
          });
          let same = 0, previous = '';
          for (let i = 0; i < 30 && same < 2; i++) {
            await page.evaluate(() => new Promise(requestAnimationFrame));
            const current = await page.evaluate(() => JSON.stringify([scrollX, scrollY, ...[...document.querySelectorAll('[data-scroll=true]')].flatMap(e => [e.scrollLeft, e.scrollTop])]));
            same = current === previous ? same + 1 : 0; previous = current;
          }
        }
        else if (kind === 'hover') await moveMouse(x, y);
        else if (kind === 'contextmenu') await page.mouse.click(x, y, { button: 'right' });
        else if (kind === 'dblclick') await page.mouse.dblclick(x, y);
        // `clicks <n> at x y`, the mouse form a part's tap uses (agent-input.mjs `partTap`), as Chrome's carrier has it.
        else if (kind === 'clicks') await withHeldKeys(page.keyboard, opts.modifiers, () => page.mouse.click(x, y, { clickCount: opts.clicks }));
        else if (kind === 'press') await withHeldKeys(page.keyboard, opts.modifiers, () => page.mouse.click(x, y));
        else if (kind === 'type') { await focus(id); await page.keyboard.insertText(opts.text); }
        else if (kind === 'key') return browserKey(id, opts, false);
        else if (kind === 'clipboard') {
          // Playwright has no modifier-bit field, so the chord is two keys.
          // A failed `v` releases the modifier; `deliverClipboard` releases both
          // if the paste event throws. A string `evaluate` is an expression
          // (playwright-core evaluateExpression, isFunction false).
          const modifier = pasteChord().startsWith('Meta') ? 'Meta' : 'Control';
          await deliverClipboard({
            id, opts, ask,
            evaluate: expression => page.evaluate(expression),
            keyDown: async () => {
              await page.keyboard.down(modifier);
              try { await page.keyboard.down('v'); }
              catch (error) { await page.keyboard.up(modifier).catch(() => {}); throw error; }
            },
            keyUp: async () => { await page.keyboard.up('v'); await page.keyboard.up(modifier); },
            insertText: text => page.keyboard.insertText(text),
          });
        }
        else if (kind === 'pinch') throw new Error(`${name} pinch unsupported: Playwright cannot produce trusted phased touches; synthetic dispatchEvent input is not equal input`);
        // Refuse a drag from outside the page, which Playwright cannot bring in as the browser's own, so a test of one fails here
        else if (['drop', 'dragenter', 'dragleave'].includes(kind)) throw new Error(`${name} ${kind} unsupported: Playwright brings in no drag from outside the page; drive drops in chrome`);
        if (['contextmenu', 'dblclick', 'clicks', 'press'].includes(kind)) mouseAt = [x, y];
        await frame().catch(error => { if (!isNavigationContextError(error)) throw error; });
        return { at: [x, y], ...(hovered ? { hovered } : {}), ...(avoided ? { avoided } : {}) };
      },
      async screenshot(path, window = false, film = false) {
        // A picture holds transitions at their end; a film follows the clock (LLP 1116.003 D8).
        // The wasm target has no `picture`.
        const readPicture = () => ask({ op: film ? 'tags' : 'picture' })
          .then(r => r.error === 'unknown op: picture' && !film ? ask({ op: 'tags' }) : r);
        const tags = await readPicture();
        if (tags.error) throw new Error(tags.error);
        await frame();
        const pending = await page.evaluate(async () => { const on = i => { const b = i.getBoundingClientRect(); return b.bottom > 0 && b.right > 0 && b.top < innerHeight && b.left < innerWidth; }; const left = () => [...document.images].filter(i => !i.complete && on(i)); const end = performance.now() + 3000; while (left().length && performance.now() < end) await new Promise(r => setTimeout(r, 25)); await globalThis.exact.imageFrames?.(); return left().length; });
        await frame();
        const settled = await readPicture();
        if (settled.error) throw new Error(settled.error);
        const held = film ? 0 : Math.max(typeof tags.moving === 'number' ? tags.moving : 0, typeof settled.moving === 'number' ? settled.moving : 0);
        await page.screenshot({ path, type: 'png' });
        const viewport = page.viewportSize();
        const note = held > 0 ? `held ${held} finite animation${held === 1 ? '' : 's'} at end for this still screenshot (LLP 1116.003 D8); use \`screenshot <png> over <ms> every <ms>\` to capture mid-flight motion` : undefined;
        return { screenshot: path, w: viewport.width, h: viewport.height, ...(pending ? { imagesPending: pending } : {}), ...(note ? { note } : {}) };
      },
      close,
    };
    return carrier;
  } catch (error) { await close(); throw error; }
}
