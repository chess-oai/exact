import { afterAll, beforeAll, expect, test as bunTest } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { runtimeHarness } from '../web/tests/js-runtime-harness.mjs';
import { builtFile } from './content-names.mjs';

mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });
const { chromium: test } = await engineTests(['chromium']);
const root = resolve(import.meta.dir, '../..');
const manifest = { name: 'Trap Review', app: { id: 'test.trap-review', name: 'Trap Review' } };

let dir;
const harness = runtimeHarness();
beforeAll(async () => {
  dir = mkdtempSync(resolve(root, 'target/trap-review-'));
}, 60_000);
afterAll(() => {
  if (dir) rmSync(dir, { recursive: true, force: true });
});

async function freshRuntime(tag, { dev = false } = {}) {
  const rtDir = resolve(harness.root, `web-js-${tag}`);
  cpSync(harness.dir, rtDir, { recursive: true });
  if (dev) {
    writeFileSync(
      resolve(rtDir, 'rt.js'),
      readFileSync(resolve(rtDir, 'rt.js'), 'utf8').replace(
        'export const DEVELOPMENT_STORE = null;',
        'export const DEVELOPMENT_STORE = "/dev";',
      ),
    );
  }
  const [rt, budget, link] = await Promise.all([
    import(resolve(rtDir, 'rt.js')),
    import(resolve(rtDir, 'budget.js')),
    import(resolve(rtDir, 'rt-link.js')),
  ]);
  return { rt, budget, link };
}

async function buildApp(name, source, flags = ['--render', 'none']) {
  const app = resolve(dir, `${name}-app`), dist = resolve(dir, name);
  mkdirSync(app, { recursive: true });
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), source);
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', name, '--out', dist, ...flags], {
    cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, stdout: 'pipe', stderr: 'pipe',
  });
  const [status, stdout, stderr] = await Promise.all([
    build.exited, new Response(build.stdout).text(), new Response(build.stderr).text(),
  ]);
  expect(status, stdout + stderr).toBe(0);
  return dist;
}

async function inPage(dist, run, { transform, init, pending = false } = {}) {
  let html = readFileSync(resolve(dist, 'index.html'), 'utf8');
  if (transform) html = transform(html);
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(
        path === '/' ? html : Bun.file(resolve(dist, path.slice(1))),
        path === '/' ? { headers: { 'content-type': 'text/html' } } : undefined,
      );
    },
  });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ viewport: { width: 800, height: 900 } });
    const errors = [], uncaught = [];
    page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
    page.on('pageerror', e => uncaught.push(e.message));
    if (init) await page.addInitScript(init);
    await page.goto(server.url.href);
    if (!pending) {
      await page.waitForFunction(() => globalThis.exact?.ready === true, null, { timeout: 10_000 });
      expect(uncaught).toEqual([]);
    }
    const lines = from => page.evaluate(i => globalThis.exact.journal.slice(i).map(l => l.replace(/^t=\S+ /, '')), from);
    const takeErrors = () => errors.splice(0);
    await run({ page, lines, takeErrors, uncaught });
  } finally {
    await browser.close();
    server.stop(true);
  }
}

bunTest('development adoption touches pendingAlert only on resources that raised a staged alert', async () => {
  const { rt } = await freshRuntime('staged-resources', { dev: true });
  let untouchedReads = 0;
  for (let i = 0; i < 100; i++) {
    const r = rt.res(`idle-${i}`, 'idle', () => [], 0, undefined, 'n', 0, true).r;
    Object.defineProperty(r, 'pendingAlert', {
      configurable: true,
      get() { untouchedReads++; return null; },
      set() {},
    });
  }
  const failing = rt.res('bad', 'bad', () => [], 0, undefined, 'n', 0, true).r;
  const args = [];
  failing.failed = args;
  const seen = [], origError = console.error;
  console.error = (...a) => seen.push(a.join(' '));
  try {
    for (let i = 0; i < 20; i++) {
      const end = rt.stageConsole();
      end(true);
    }
    expect(untouchedReads).toBe(0);
    const end = rt.stageConsole();
    rt.alertResource(failing, 'resource bad failed: shape mismatch', args);
    end(true);
    expect(untouchedReads).toBe(0);
    expect(seen).toEqual(['exact: resource bad failed: shape mismatch']);
  } finally {
    console.error = origError;
  }
});

bunTest('staged adoption summary tail reflects whether omitted alerts remain in the journal ring', async () => {
  const { rt } = await freshRuntime('ring-summary', { dev: true });
  const seen = [], origError = console.error;
  console.error = (...a) => seen.push(a.join(' '));
  try {
    // 4097 alerts: the 1 omitted alert is still in the 4096-entry journal ring.
    let end = rt.stageConsole();
    for (let i = 0; i < 4097; i++) rt.alert(`site ${i}: trapped`);
    end(true);
    expect(seen.at(-1)).toBe('exact: 1 more alert omitted during adoption; see journal');
    seen.length = 0;

    // 10000 alerts: older omitted alerts were evicted while newer ones remain.
    end = rt.stageConsole();
    for (let i = 0; i < 10000; i++) rt.alert(`site ${i}: trapped`);
    end(true);
    expect(seen.at(-1)).toBe('exact: 5904 more alerts omitted during adoption; journal holds only the latest 4096 entries');
    seen.length = 0;

    // 4097 alerts followed by 4096 non-alert journal lines: every omitted alert was evicted from the ring.
    end = rt.stageConsole();
    for (let i = 0; i < 4097; i++) rt.alert(`site ${i}: trapped`);
    for (let i = 0; i < 4096; i++) rt.say(`note ${i}`);
    end(true);
    expect(seen.at(-1)).toBe('exact: 1 more alert omitted during adoption');
  } finally {
    console.error = origError;
  }
});

bunTest('a succeeding read-only probe does not clear the console trap onset marker', async () => {
  const { rt, budget, link } = await freshRuntime('probe-onset', { dev: true });
  const seen = [], origError = console.error;
  console.error = (...a) => seen.push(a.join(' '));
  try {
    const el = {};
    let fail = true;
    const read = budget.tg(el, 7, 'text', () => {
      if (fail) throw new budget.Trap('IterationLimit', 1);
      return 'ok';
    });
    expect(read()).toBeNull();
    expect(seen).toHaveLength(1);

    fail = false;
    expect(link.probe(read)).toBe('ok');

    fail = true;
    expect(read()).toBeNull();
    expect(seen).toHaveLength(1);
  } finally {
    console.error = origError;
  }
});

bunTest('commit() on an already-poisoned runner returns false and lets reply() release its ticket', async () => {
  const { rt, budget } = await freshRuntime('already-poisoned');
  let push;
  rt.data.answer = () => ({ stream: deliver => { push = deliver; return new Promise(() => {}); } });
  const feed = rt.res('feed', 'stream', () => [], 0, [], 'n', undefined, true);
  rt.commit(() => rt.R(feed.r), 'refresh');
  expect(feed.r.ticket).not.toBeNull();
  expect(feed.p()).toBe(true);

  rt.poison(new budget.Trap('IterationLimit', 2));
  expect(rt.commit(() => {}, 'after-poison')).toBe(false);

  expect(() => push({ v: 9 })).not.toThrow();
  expect(feed.r.ticket).toBeNull();
  expect(feed.p()).toBe(false);
  expect(rt.journal.slice(-2)).toEqual([
    expect.stringMatching(/request \d+ \(feed\) failed and is no longer pending: it keeps its last value: the runner is poisoned; reload$/),
    expect.stringMatching(/refused a failed request: the runner is poisoned; reload$/),
  ]);
});

bunTest('a production build with commitTraps=false folds out trap action naming', async () => {
  const dist = await buildApp('no-commit-traps', `component App
  state n = 0
  action bump
    n = n + 1
  view
    button \`Count \${n}\` press=bump testId="bump"
`, ['--production', '--render', 'none']);
  const entry = readFileSync(resolve(dist, builtFile(dist, 'app.js')), 'utf8');
  expect(entry).not.toContain('namedActions');
  expect(entry).not.toContain('EvaluationTrap');
  expect(entry).not.toContain('refused action (');
}, 60_000);

test('a deferred tab opening during a held transition attributes poisoning only to the selecting action', async () => {
  const dist = await buildApp('deferred-tab-poison', `routes nav
  tab a "/"
  tab b "/b"

component App
  state u1 = 0
  state u2 = 0
  state u3 = 0
  state u4 = 0
  action a1
    u1 = u1 + 1
    startViewTransition()
  action a2
    u2 = u2 + 1
  action a3
    u3 = u3 + 1
  action a4
    u4 = u4 + 1
  action selectB
    nav = select(nav, "b")
  action backNav
    nav = back(nav)
  view
    column navigationKey=\`\${top(nav).id}\` navigationBack="backNav"
      row role="tablist"
        button "A" role="tab" aria-selected=(nav.tab == "a") aria-controls="panel-a" testId="tab-a"
        button "B" role="tab" aria-selected=(nav.tab == "b") aria-controls="panel-b" press=selectB testId="tab-b"
      button "1" press=a1 testId="a1"
      button "2" press=a2 testId="a2"
      button "3" press=a3 testId="a3"
      button "4" press=a4 testId="a4"
      text \`\${u1}-\${u2}-\${u3}-\${u4}\` testId="counts"
      for t in nav.tabs key=t.name
        column id=\`panel-\${t.name}\` role="tabpanel"
          for r in t.stack key=r.id
            column navigationKey=\`\${r.id}\`
              if t.name == "b" && range(100000).length > 0
                text "Never"
              text \`Tab \${t.name}\`
`);
  await inPage(dist, async ({ page, lines, takeErrors }) => {
    await page.waitForFunction(() => !!globalThis.exact?.presenceLive);
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.evaluate(() => {
      let release;
      document.startViewTransition = update => {
        release = update;
        const waiting = new Promise(() => {});
        return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
      };
      for (const id of ['a1', 'a2', 'a3', 'a4', 'tab-b']) document.querySelector(`[data-testid="${id}"]`).click();
      release();
    });
    const poisons = (await lines(start)).filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(selectB\): Instance\(Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });
}, 60_000);

test('two actions in one held transition preserve entry order when writeItem propagates the first', async () => {
  const dist = await buildApp('writeitem-order', `shape Row
  id: number
  v: number

component App
  state rows = [Row(id=1, v=0)]
  state extra = 0
  action first
    rows = [Row(id=1, v=1)]
    startViewTransition()
  action second
    extra = 100000
  view
    column
      button "First" press=first testId="first"
      button "Second" press=second testId="second"
      for row in rows key=row.id
        column
          if row.v + extra > 0 && range(extra).length > 0
            text "Never"
          text \`\${row.v}\`
`);
  await inPage(dist, async ({ page, lines, takeErrors }) => {
    await page.waitForFunction(() => !!globalThis.exact?.presenceLive);
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.evaluate(() => {
      let release;
      document.startViewTransition = update => {
        release = update;
        const waiting = new Promise(() => {});
        return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
      };
      document.querySelector('[data-testid="first"]').click();
      document.querySelector('[data-testid="second"]').click();
      release();
    });
    const poisons = (await lines(start)).filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(first, second\): Instance\(Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });
}, 60_000);

test('a structural trap in scheduled lazy-adoption slice() poisons cleanly and drops inflight to 0', async () => {
  const dist = await buildApp('slice-poison', `routes nav
  home "/" render=build

component App
  state flag = performanceNow() > 0
  view
    column
      for i in [0, 1] key=i
        column testId=\`row-\${i}\`
          if i == 1 && flag && range(100000).length > 0
            text "Never"
          text \`row \${i}\`
`, ['--render', 'js']);
  await inPage(dist, async ({ page, lines, uncaught }) => {
    const [held, before, after] = await page.evaluate(() => {
      const tasks = (globalThis.__heldTasks ?? []).splice(0);
      const before = globalThis.exact.inflight.n;
      globalThis.__sliceRun = true;
      for (const fn of tasks) fn();
      return [tasks.length, before, globalThis.exact.inflight.n];
    });
    expect(held).toBe(1);
    expect(before).toBeGreaterThanOrEqual(1);
    expect(after).toBe(before - 1);
    await page.waitForFunction(() => globalThis.exact.inflight.n === 0, null, { timeout: 5_000 });
    expect(uncaught).toEqual([]);
    const poisons = (await lines(0)).filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned: Instance\(Trap\(IterationLimit.*when subject:/)]);
  }, {
    transform: html => html.replace('data-activate="interaction"', 'data-activate="immediate"').replace('"time":0', '"time":1000'),
    init: () => {
      const n = performance.now.bind(performance);
      let k = 0;
      performance.now = () => (globalThis.__sliceRun ? n() : n() + (++k) * 20);
      globalThis.scheduler = { postTask(fn) { (globalThis.__heldTasks ??= []).push(fn); return new Promise(() => {}); } };
    },
  });
}, 60_000);

test('uninserted detached when/each/prepared scopes suppress binding traps when a sibling poisons while mounted rows keep theirs', async () => {
  // 1. Detached when arm: first child traps, second sibling poisons before fragment insertion.
  const whenDist = await buildApp('detached-when', `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" press=show testId="show"
      if open
        column testId="arm"
          text \`\${range(100000).length}\` testId="first"
          if range(100000).length > 0
            text "Never"
`);
  await inPage(whenDist, async ({ page, lines, takeErrors }) => {
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.getByTestId('show').click();
    expect(await page.getByTestId('arm').count()).toBe(0);
    const out = await lines(start);
    expect(out.filter(l => l.startsWith('site '))).toEqual([]);
    const poisons = out.filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });

  // 2. Detached each rows: row 0 traps in detached fragment while row 1 poisons before insertion.
  const eachDist = await buildApp('detached-each', `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" press=show testId="show"
      for i in open ? [0, 1] : [] key=i
        column testId=\`row-\${i}\`
          text i == 0 ? \`\${range(100000).length}\` : "ok"
          if i == 1 && range(100000).length > 0
            text "Never"
`);
  await inPage(eachDist, async ({ page, lines, takeErrors }) => {
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.getByTestId('show').click();
    expect(await page.getByTestId('row-0').count()).toBe(0);
    const out = await lines(start);
    expect(out.filter(l => l.startsWith('site '))).toEqual([]);
    const poisons = out.filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });

  // 3. Prepared task-owning scope: prepared child builds during settlement with a trapping binding, then an earlier
  // sibling virtualized list poisons during flush before the prepared scope is inserted.
  const prepDist = await buildApp('detached-prepared', `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" press=show testId="show"
      list id="vl" virtualized=true height=120 width=200 estimated-item-height=40
        for item in open ? [0, 1] : [] key=item == 0 ? \`\${range(100000).length}\` : \`\${item}\`
          text \`\${item}\` height=40
      if open
        Child()
component Child
  state n = 0
  action ping
    n = n + 1
  task beat mount
    every(100, ping)
  view
    text \`\${range(100000).length}\` testId="child-text"
`);
  await inPage(prepDist, async ({ page, lines, takeErrors }) => {
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.getByTestId('show').click();
    expect(await page.getByTestId('child-text').count()).toBe(0);
    const out = await lines(start);
    expect(out.filter(l => l.startsWith('site '))).toEqual([]);
    const poisons = out.filter(l => l.startsWith('poisoned'));
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });
}, 120_000);
