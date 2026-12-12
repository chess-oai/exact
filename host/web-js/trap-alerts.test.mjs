import { afterAll, beforeAll, expect, test as bunTest } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { runtimeHarness } from '../web/tests/js-runtime-harness.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const { chromium: test } = await engineTests(['chromium']);
const source = `routes nav
  home "/" render=build
  item "/item/:id"

shape Answer
  v: number

keyframes leave
  to opacity=0

component App
  state trip = performanceNow() == 2000000 ? 1 : 0
  state out = 0
  state heading = 0
  state exit = false
  state n = 3
  state binding = performanceNow() == 1000000 ? 1 : 0
  state armed = false
  state draft = ""
  state emptyId = ""
  state opened = ""
  derive heavy = trip > 0 ? range(100000).length : 0
  derive queued = match q { case some(x) => x.v == 2, case none => false } ? range(100000).length : 0
  derive replyTrap = match reply { case some(x) => x.v > 0, case none => false } ? range(100000).length : 0
  mutation saved as shape Answer then bigAction
  mutation reply as shape Answer
  mutation q as shape Answer queue
  action bigAction
    out = range(100000).length
  action openEmpty
    opened = path("item", emptyId)
  action take(n: number)
    out = n
  action edit(v: string)
    draft = v
    out = range(100000).length
  action tripDerive
    trip = 1
  action sendThen
    send saved = ok()
  action sendReply
    send reply = laterReply()
  action armThen
    armed = true
  action queueFirst
    send q = later()
  action queueSecond
    send q = two()
  action setBinding(v: number)
    binding = v
  action bigList
    n = 100000
  action dropTrap(item: string, before: option<string>)
    out = range(100000).length
  action setHeading(v: number)
    heading = v
  action deferExit
    exit = true
    startViewTransition()
  action restoreExit
    exit = false
  view
    column
      text binding > 0 ? \`\${range(100000).length}\` : "ok" testId="binding"
      button "Body" testId="body" press=bigAction
      button "Open empty" testId="open-empty" press=openEmpty
      button "Argument" testId="argument" press=take(range(100000).length)
      button "Settlement" testId="settlement" press=tripDerive
      button "Then" testId="then" press=sendThen
      button "Reply" testId="reply" press=sendReply
      button "Arm then" testId="arm-then" press=armThen
      ThenBox(n=armed ? range(100000).length : 0)
      button "Queue first" testId="queue-first" press=queueFirst
      button "Queue second" testId="queue-second" press=queueSecond
      button "Still" testId="still" press=setBinding(2)
      button "Recover" testId="recover" press=setBinding(0)
      button "Retrap" testId="retrap" press=setBinding(3)
      button "Poison" testId="poison" press=bigList
      input value=draft input=edit testId="input"
      text "Heading" role="heading" aria-level=(heading > 0 ? range(100000).length : 2) testId="heading"
      button "Trap heading" testId="heading-trap" press=setHeading(1)
      button "Recover heading" testId="heading-recover" press=setHeading(0)
      text "Exit" testId="exit" -exact-exit-animation=(exit && range(100000).length > 0 ? "leave 100ms linear" : "none")
      button "Defer exit" testId="exit-defer" press=deferExit
      button "Restore exit" testId="exit-restore" press=restoreExit
      text "Plain" testId="plain"
      text \`\${out}\` testId="out"
      list id="items" virtualized=true height=120 width=200 estimated-item-height=40 reorderdrop=dropTrap testId="list"
        for item in range(61) key=\`\${item}\`
          column height=40 reorderFor="items" testId=\`row-\${item}\`
            if item == 58 && range(100000).length > 0
              text "Never"
            text item == 59 ? \`\${range(100000).length}\` : \`\${item}\`
            if item == 59
              text "Still copied"
      for i in range(n) key=i
        text \`row \${i}\`

component ThenBox
  props
    n: number
  state seen = 0
  mutation saved as shape Answer then finish
  action sendThen
    send saved = laterThen()
  action finish
    seen = n
  view
    button "Then argument" testId="then-argument" press=sendThen
`;
const data = `export const grants = "";
export function answer(source: string) {
  if (source === "ok") return { v: 1 };
  if (source === "two") return { v: 2 };
  if (["later", "laterReply", "laterThen"].includes(source)) return new Promise<{ v: number }>(resolve => {
    Object.assign(globalThis, { [source]: () => resolve({ v: 1 }) });
  });
  throw new Error(source);
}
`;

const root = resolve(import.meta.dir, '../..');
let dir;
const modes = ['development', 'production'];
async function buildApp(app, dist, ...flags) {
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'trap-alerts', '--out', dist, ...flags],
    { cwd: root, env: { ...process.env, EXACT_APP_DIR: app }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect(status, stdout + stderr).toBe(0);
  return readFileSync(resolve(dist, '.gen/app.js'), 'utf8');
}
const manifest = { name: 'Trap Alerts', app: { id: 'test.trap-alerts', name: 'Trap Alerts' } };
beforeAll(async () => {
  dir = mkdtempSync(resolve(root, 'target/trap-alerts-'));
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(dir, 'app.contract'), source);
  writeFileSync(resolve(dir, 'app.ts'), data);
  for (const mode of modes) {
    const js = await buildApp(dir, resolve(dir, mode), '--render', 'none', ...(mode === 'production' ? ['--production'] : []));
    expect(js).toContain('filterInput(');
  }
}, 180_000);
afterAll(() => { if (dir) rmSync(dir, { recursive: true, force: true }); });

async function inPage(mode, checkpoint, run, { fakeClock = false, locale, transform, pending = false, init } = {}) {
  const dist = resolve(dir, mode);
  let html = readFileSync(resolve(dist, 'index.html'), 'utf8');
  if (checkpoint) html = html.replace(/(<[^>]+id="exact-root"[^>]*>)/, '$1<div><div><span>Old text</span></div></div>')
    + `<script type="application/vnd.exact.checkpoint">{"location":"/","time":${checkpoint},"answers":[]}</script>`;
  if (transform) html = transform(html);
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    return new Response(path === '/' ? html : Bun.file(resolve(dist, path.slice(1))),
      path === '/' ? { headers: { 'content-type': 'text/html' } } : undefined);
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage({ viewport: { width: 800, height: 900 }, locale });
    const errors = [], uncaught = [];
    page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
    page.on('pageerror', error => uncaught.push(error.message));
    if (fakeClock) {
      await page.clock.install({ time: 1000 });
      await page.clock.pauseAt(1100);
    }
    await page.addInitScript(() => {
      for (const event of ['error', 'unhandledrejection']) addEventListener(event, () => { globalThis.bootError = true; });
    });
    if (init) await page.addInitScript(init);
    await page.goto(server.url.href);
    if (!pending && checkpoint < 2000000) {
      await page.waitForFunction(() => globalThis.exact?.ready === true || globalThis.bootError);
      expect(uncaught).toEqual([]);
    }
    const lines = from => page.evaluate(i => globalThis.exact.journal.slice(i).map(line => line.replace(/^t=\S+ /, '')), from);
    const takeErrors = () => errors.splice(0);
    const alert = (actual, pattern) => {
      expect(actual).toEqual([expect.stringMatching(pattern)]);
      expect(takeErrors()).toEqual(mode === 'production' ? [] : [`exact: ${actual[0]}`]);
    };
    const step = async (id, done) => {
      const start = await page.evaluate(() => globalThis.exact.journal.length);
      if (typeof id === 'string') await page.getByTestId(id).click();
      else await id(page);
      if (done) await page.waitForFunction(([from, part]) => globalThis.exact.journal.slice(from).some(line => line.includes(part)), [start, done], { timeout: 5000 });
      return lines(start);
    };
    await run({ page, lines, takeErrors, uncaught, alert, step });
  } finally { await browser.close(); server.stop(true); }
}

test.each(modes)('%s reports typed evaluation outcomes from mounted views and commits', async mode => {
  await inPage(mode, 0, async ({ page, lines, takeErrors, alert, step }) => {
    const binding = /site \d+: text trapped Trap\(IterationLimit.*; unset$/;
    const boot = await lines(0);
    expect(boot.filter(line => line.startsWith('boot:'))).toHaveLength(1);
    expect(takeErrors()).toEqual([]);
    alert(await step('body'), /^refused action \(bigAction\): Trap\(IterationLimit.* in action "bigAction":/);
    alert(await step('open-empty'), /^refused action \(openEmpty\): Trap\(PathParameter \{ pc: \d+ \}\) in action "openEmpty": route "item" parameter "id" cannot be empty, `\.` or `\.\.`$/);
    alert(await step('argument'), /^refused action \(take\): Trap\(IterationLimit.* in site \d+ press argument 1:/);
    alert(await step(p => p.getByTestId('input').fill('x')), /^refused action \(edit\): Trap\(IterationLimit.* in action "edit":/);
    alert(await step('settlement'), /^refused action \(tripDerive\): Trap\(IterationLimit.* in derive "heavy":/);
    const then = await step('then', 'saved then');
    alert(then.filter(line => line.startsWith('refused')), /^refused saved then \(bigAction\): Trap\(IterationLimit.* in action "bigAction":/);
    await step('then-argument');
    await page.waitForFunction(() => typeof globalThis.laterThen === 'function');
    await step('arm-then');
    const thenArg = await step(p => p.evaluate(() => globalThis.laterThen()), 'then (finish)');
    alert(thenArg.filter(line => line.startsWith('refused')), /^refused saved.* then \(finish\): Trap\(IterationLimit.* in mutation "saved.*" then:/);
    expect(await page.getByTestId('out').textContent()).toBe('0');

    await step('reply');
    await page.waitForFunction(() => typeof globalThis.laterReply === 'function');
    const reply = await step(p => p.evaluate(() => globalThis.laterReply()), 'failed and is no longer pending');
    alert(reply.filter(line => line.startsWith('refused')), /^refused reply reply; wall .*: Trap\(IterationLimit.* in derive "replyTrap":/);

    expect(await step('plain')).toEqual([]);
    expect(takeErrors()).toEqual([]);

    if (mode === 'development') {
      const dropped = await step(p => p.evaluate(() => {
        // Enter the compiled handler inside its caller's commit, as dispatchDrop does after certifying a gap.
        const list = document.querySelector('[data-testid="list"]');
        return list.$reorderdrop(action => globalThis.exact.commit(() => action('0', '2'), 'action'));
      }).then(result => expect(result).toBe(false)));
      alert(dropped, /^refused action \(dropTrap\): Trap\(IterationLimit.* in action "dropTrap":/);
    }

    alert(await step('retrap'), binding);
    expect(await step('still')).toEqual([]);
    expect(await step('recover')).toEqual([]);
    expect(await page.getByTestId('binding').textContent()).toBe('ok');
    alert(await step('retrap'), binding);
    const heading = /^site \d+: accessibilityHeadingLevel trapped Trap\(IterationLimit.*; unset$/;
    alert(await step('heading-trap'), heading);
    expect(await step('heading-recover')).toEqual([]);
    expect(await page.getByTestId('heading').evaluate(el => el.tagName)).toBe('H2');
    alert(await step('heading-trap'), heading);
    const copied = await step(p => p.evaluate(async () => {
      await globalThis.exact.lists.pending();
      const list = document.querySelector('[data-testid="list"]');
      if (list.querySelector('[data-testid="row-59"]')) throw new Error('row 59 is mounted');
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true }));
      const copy = () => {
        const clipboardData = new DataTransfer();
        document.dispatchEvent(new ClipboardEvent('copy', { clipboardData }));
        return clipboardData.getData('text/plain');
      };
      return [copy(), copy()];
    }).then(([first, second]) => {
      expect(second).toBe(first);
      expect(first.split('\n\n').slice(-4)).toEqual(['56', '57', 'Still copied', '60']);
    }));
    expect(copied).toEqual([expect.stringMatching(binding), expect.stringMatching(binding)]);
    expect(takeErrors()).toEqual([]);

    await step('queue-first');
    await step('queue-second');
    await page.waitForFunction(() => typeof globalThis.later === 'function');
    const queue = await step(p => p.evaluate(() => globalThis.later()), 'waits for a change');
    expect(queue).toContainEqual(expect.stringMatching(/^q next refused \(Trap\(IterationLimit.*waits for a change$/));
    expect(takeErrors()).toEqual([]);
    const poison = await step('poison');
    alert(poison.filter(line => line.startsWith('poisoned')), /^poisoned \(bigList\): Instance\(Trap\(IterationLimit.* in site \d+ each subject:/);
    expect(await step('body')).toContainEqual(expect.stringMatching(/^refused action.*the runner is poisoned/));
    expect(takeErrors()).toEqual([]);
    alert(await step('argument'), /^refused action \(take\): Trap\(IterationLimit.* in site \d+ press argument 1:/);
  });
}, 30_000);

const harness = runtimeHarness();
const freshBudgetRuntime = async tag => {
  const rt = await harness.freshRuntime(tag);
  return { ...rt, ...(await import(resolve(harness.root, `web-js-${tag}`, 'budget.js'))) };
};
bunTest('nested actions share the outer attempt’s bounded name list', async () => {
  const { act, commit, journal, EvaluationTrap } = await harness.freshRuntime('named-actions');
  const actions = ['one', 'two', 'three', 'four', 'five', 'six'].map(name => act(() => {}, undefined, 0, undefined, name));
  const trap = act(() => { throw new EvaluationTrap('trapped'); }, undefined, 0, undefined, 'last');
  expect(commit(() => {
    actions[0]();
    for (const action of actions) action();
    trap();
  }, 'dispatch')).toBe(false);
  expect(journal.at(-1)).toBe('t=0 refused dispatch (one, two, three, four, …): trapped');
  expect(trap()).toBe(false);
  expect(journal.at(-1)).toBe('t=0 refused action (last): trapped');
});

bunTest('a commit whose flush poisons still publishes settlement and earlier binding alerts', async () => {
  const { commit, data, effect, journal, res, sig, W, tg, Trap } = await freshBudgetRuntime('flush-poison');
  const start = journal.length;
  const step = sig(0);
  data.answer = (_source, args) => ({ v: args[0] ? 'wrong' : 1 });
  const feed = res('feed', 'load', () => [step()], 1, [0], 'n', undefined, true);
  const node = {};
  effect(tg(node, 1, 'text', () => {
    feed();
    if (step() > 0) throw new Trap('IterationLimit', 1);
    return 'ok';
  }));
  effect(() => {
    if (step() > 0) throw new Trap('IterationLimit', 5);
  });
  expect(commit(() => W(step, 1))).toBe(false);
  expect(journal.slice(start)).toEqual([
    expect.stringMatching(/resource feed failed: .*does not conform to its shape$/),
    expect.stringMatching(/site 1: text trapped Trap\(IterationLimit \{ pc: 1 \}\).*unset$/),
    expect.stringMatching(/poisoned: Instance\(Trap\(IterationLimit \{ pc: 5 \}\)\)$/),
  ]);
});

bunTest('a held stream reply whose tree update traps releases its ticket with the poison reason and prints one console alert', async () => {
  const rtDir = resolve(harness.root, 'web-js-held-reply-poison');
  const { commit, data, effect, journal, res, R, Trap } = await freshBudgetRuntime('held-reply-poison');
  let push;
  data.answer = () => ({ stream: deliver => { push = deliver; return new Promise(() => {}); } });
  const feed = res('feed', 'stream', () => [], 0, [], 'n', undefined, true);
  effect(() => {
    if (feed() === 2) throw new Trap('IterationLimit', 5);
  });
  commit(() => R(feed.r), 'refresh');
  expect(feed.r.ticket).not.toBeNull();
  const start = journal.length;
  expect(() => push({ v: 2 })).not.toThrow();
  expect(feed.r.ticket).toBeNull();
  expect(feed.p()).toBe(false);
  expect(journal.slice(start)).toEqual([
    expect.stringMatching(/^t=\S+ message \d+; wall \d+ ms$/),
    expect.stringMatching(/^t=\S+ poisoned: Instance\(Trap\(IterationLimit \{ pc: 5 \}\)\)$/),
    expect.stringMatching(/^t=\S+ request \d+ \(feed\) failed and is no longer pending: it keeps its last value: Trap\(IterationLimit \{ pc: 5 \}\)$/),
    expect.stringMatching(/^t=\S+ refused a failed request: the runner is poisoned; reload$/),
  ]);
  // In a development build, poison alerts once on console.error and the reply adds no second alert.
  const devDir = resolve(harness.root, 'web-js-held-reply-poison-dev');
  cpSync(harness.dir, devDir, { recursive: true });
  writeFileSync(resolve(devDir, 'rt.js'), readFileSync(resolve(rtDir, 'rt.js'), 'utf8').replace('export const DEVELOPMENT_STORE = null;', 'export const DEVELOPMENT_STORE = "/dev";'));
  const devRt = await import(resolve(devDir, 'rt.js'));
  const devBudget = await import(resolve(devDir, 'budget.js'));
  const seen = [], origError = console.error;
  console.error = (...args) => seen.push(args.join(' '));
  try {
    let devPush;
    devRt.data.answer = () => ({ stream: deliver => { devPush = deliver; return new Promise(() => {}); } });
    const devFeed = devRt.res('feed', 'stream', () => [], 0, [], 'n', undefined, true);
    devRt.effect(() => { if (devFeed() === 2) throw new devBudget.Trap('IterationLimit', 5); });
    devRt.commit(() => devRt.R(devFeed.r), 'refresh');
    expect(() => devPush({ v: 2 })).not.toThrow();
    expect(devFeed.r.ticket).toBeNull();
    expect(seen).toEqual(['exact: poisoned: Instance(Trap(IterationLimit { pc: 5 }))']);
  } finally {
    console.error = origError;
  }
});

bunTest('a trapped stream reply with an After geometry commit keeps its own refusal reason and prints one development console alert', async () => {
  const devDir = resolve(harness.root, 'web-js-reply-geometry-dev');
  cpSync(harness.dir, devDir, { recursive: true });
  writeFileSync(resolve(devDir, 'rt.js'), readFileSync(resolve(harness.dir, 'rt.js'), 'utf8').replace('export const DEVELOPMENT_STORE = null;', 'export const DEVELOPMENT_STORE = "/dev";'));
  const rt = await import(resolve(devDir, 'rt.js'));
  const { Trap } = await import(resolve(devDir, 'budget.js'));
  const seen = [], origError = console.error;
  console.error = (...args) => seen.push(args.join(' '));
  try {
    let push, geoDirty = false;
    rt.data.answer = () => ({ stream: deliver => { push = deliver; return new Promise(() => {}); } });
    const feed = rt.res('feed', 'stream', () => [], 0, [], 'n', undefined, true);
    rt.memo(() => { if (feed() === 2) throw new Trap('IterationLimit', 5); return 0; });
    rt.After.push(() => { if (geoDirty) { geoDirty = false; rt.commit(() => {}, 'geometry'); } });
    rt.commit(() => rt.R(feed.r), 'refresh');
    geoDirty = true;
    const start = rt.journal.length;
    expect(() => push({ v: 2 })).not.toThrow();
    expect(feed.r.ticket).toBeNull();
    expect(feed.p()).toBe(false);
    expect(rt.journal.slice(start)).toEqual([
      expect.stringMatching(/^t=\S+ message \d+; wall \d+ ms$/),
      expect.stringMatching(/^t=\S+ refused message feed; wall \d+ ms: Trap\(IterationLimit \{ pc: 5 \}\)$/),
      expect.stringMatching(/^t=\S+ request \d+ \(feed\) failed and is no longer pending: it keeps its last value: Trap\(IterationLimit \{ pc: 5 \}\)$/),
      expect.stringMatching(/^t=\S+ close stream \d+: its ticket was let go$/),
    ]);
    expect(seen).toEqual([expect.stringMatching(/^exact: refused message feed; wall \d+ ms: Trap\(IterationLimit \{ pc: 5 \}\)$/)]);
  } finally {
    console.error = origError;
  }
});

bunTest('a poisoned follow-up releases its unsent ticket and marks the resource failed without a second console alert', async () => {
  const runCase = async (rt, Trap) => {
    const ctx = rt.sig(0), reads = [];
    rt.data.answer = () => ({ req: { method: 'GET', url: '/feed', cancel: true } });
    rt.data.fetch = () => new Promise(resolve => reads.push(resolve));
    rt.data.parse = (_, [c]) => ({ v: c + 1 });
    let feed;
    rt.commit(() => {
      feed = rt.res('feed', 'load', Object.assign(() => [ctx()], { context: 1 }), undefined, undefined, 'n', 0);
      rt.effect(() => {
        const shown = feed(), busy = feed.p();
        if (shown > 0 && busy) throw new Trap('IterationLimit', 5);
      });
    }, 'boot');
    expect(reads).toHaveLength(1);
    rt.commit(() => rt.W(ctx, 1), 'action');
    expect(reads).toHaveLength(1);
    const start = rt.journal.length;
    reads[0]({});
    await Promise.resolve();
    return { feed, reads, lines: rt.journal.slice(start) };
  };
  const { Trap, ...rt } = await freshBudgetRuntime('followup-poison');
  const prod = await runCase(rt, Trap);
  expect(prod.reads).toHaveLength(1);
  expect(prod.feed.r.ticket).toBeNull();
  expect(prod.feed.r.pending.n.v).toBe(false);
  expect(prod.feed.r.failed).toEqual([1]);
  expect(prod.feed.r.error).toBe('the commit that asked it again was refused: Trap(IterationLimit { pc: 5 })');
  expect(prod.lines).toContainEqual(expect.stringMatching(/poisoned: Instance\(Trap\(IterationLimit \{ pc: 5 \}\)\)$/));
  expect(prod.lines).toContainEqual(expect.stringMatching(/forget ticket 2 \(feed\)$/));
  expect(prod.lines).toContainEqual(expect.stringMatching(/resource feed failed: the commit that asked it again was refused: Trap\(IterationLimit \{ pc: 5 \}\)$/));
  expect(prod.lines).toContainEqual(expect.stringMatching(/refused the reads a refused commit owed: the runner is poisoned; reload$/));

  const devDir = resolve(harness.root, 'web-js-followup-poison-dev');
  cpSync(harness.dir, devDir, { recursive: true });
  writeFileSync(resolve(devDir, 'rt.js'), readFileSync(resolve(harness.dir, 'rt.js'), 'utf8').replace('export const DEVELOPMENT_STORE = null;', 'export const DEVELOPMENT_STORE = "/dev";'));
  const devRt = await import(resolve(devDir, 'rt.js'));
  const devBudget = await import(resolve(devDir, 'budget.js'));
  const seen = [], origError = console.error;
  console.error = (...args) => seen.push(args.join(' '));
  try {
    const dev = await runCase(devRt, devBudget.Trap);
    expect(dev.reads).toHaveLength(1);
    expect(dev.feed.r.ticket).toBeNull();
    expect(dev.feed.r.failed).toEqual([1]);
    expect(seen).toEqual(['exact: poisoned: Instance(Trap(IterationLimit { pc: 5 }))']);
  } finally {
    console.error = origError;
  }
});

bunTest('a reply that refuses and also poisons during rollback keeps Refused.message and logs the poisoned recommit', async () => {
  const runCase = (rt, Trap) => {
    let push;
    const reads = [];
    rt.data.answer = () => ({ stream: deliver => { push = deliver; return new Promise(() => {}); } });
    const feed = rt.res('feed', 'stream', () => [], 0, [], 'n', undefined, true);
    let arm = false;
    rt.memo(() => {
      if (feed() === 2) throw new rt.Refusal('bad');
      return 0;
    });
    rt.effect(() => {
      feed.p();
      if (arm) {
        if (feed.r.ticket) feed.r.ticket.again = { refresh: true };
        throw new Trap('IterationLimit', 5);
      }
    });
    rt.commit(() => rt.R(feed.r), 'refresh');
    expect(feed.r.ticket).not.toBeNull();
    rt.data.answer = () => { reads.push('asked'); return { v: 1 }; };
    arm = true;
    const start = rt.journal.length;
    push({ v: 2 });
    return { feed, reads, lines: rt.journal.slice(start) };
  };
  const { Trap, ...rt } = await freshBudgetRuntime('reply-refuse-poison');
  const prod = runCase(rt, Trap);
  expect(prod.feed.r.ticket).toBeNull();
  expect(prod.feed.r.error).toBe('bad');
  expect(prod.reads).toEqual([]);
  expect(prod.lines).toEqual([
    expect.stringMatching(/^t=\S+ message \d+; wall \d+ ms$/),
    expect.stringMatching(/^t=\S+ refused message feed; wall \d+ ms: bad$/),
    expect.stringMatching(/^t=\S+ poisoned: Instance\(Trap\(IterationLimit \{ pc: 5 \}\)\)$/),
    expect.stringMatching(/^t=\S+ request \d+ \(feed\) failed and is no longer pending: it keeps its last value: bad$/),
    expect.stringMatching(/^t=\S+ refused a failed request: the runner is poisoned; reload$/),
  ]);

  const devDir = resolve(harness.root, 'web-js-reply-refuse-poison-dev');
  cpSync(harness.dir, devDir, { recursive: true });
  writeFileSync(resolve(devDir, 'rt.js'), readFileSync(resolve(harness.dir, 'rt.js'), 'utf8').replace('export const DEVELOPMENT_STORE = null;', 'export const DEVELOPMENT_STORE = "/dev";'));
  const devRt = await import(resolve(devDir, 'rt.js'));
  const devBudget = await import(resolve(devDir, 'budget.js'));
  const seen = [], origError = console.error;
  console.error = (...args) => seen.push(args.join(' '));
  try {
    const dev = runCase(devRt, devBudget.Trap);
    expect(dev.feed.r.ticket).toBeNull();
    expect(dev.feed.r.error).toBe('bad');
    expect(dev.reads).toEqual([]);
    expect(seen).toEqual([
      'exact: poisoned: Instance(Trap(IterationLimit { pc: 5 }))',
      expect.stringMatching(/^exact: request \d+ \(feed\) failed and is no longer pending: it keeps its last value: bad$/),
    ]);
  } finally {
    console.error = origError;
  }
});

bunTest('a recommit that refuses with a non-trap error and poisons during rollback reports both causes', async () => {
  const runCase = async (label, refusal) => {
    const devDir = resolve(harness.root, `web-js-recommit-refuse-poison-${label}`);
    cpSync(harness.dir, devDir, { recursive: true });
    writeFileSync(resolve(devDir, 'rt.js'), readFileSync(resolve(harness.dir, 'rt.js'), 'utf8').replace('export const DEVELOPMENT_STORE = null;', 'export const DEVELOPMENT_STORE = "/dev";'));
    const rt = await import(resolve(devDir, 'rt.js'));
    const { Trap } = await import(resolve(devDir, 'budget.js'));
    const seen = [], origError = console.error;
    console.error = (...args) => seen.push(args.join(' '));
    try {
      const feed = rt.res('feed', 'src', () => [], 0, [], 'n', undefined, true);
      const trigger = rt.sig(0);
      let arm = false;
      rt.memo(() => {
        if (trigger() === 2) throw refusal(rt, Trap);
        return 0;
      });
      rt.effect(() => {
        trigger();
        if (arm) throw new Trap('IterationLimit', 5);
      });
      rt.commit(() => rt.W(trigger, 1), 'prime');
      arm = true;
      const start = rt.journal.length;
      rt.recommit(() => rt.W(trigger, 2), 'refresh', feed.r);
      return { seen, lines: rt.journal.slice(start), error: feed.r.error };
    } finally {
      console.error = origError;
    }
  };

  const nonTrap = await runCase('non-trap', rt => new rt.Refusal('bad'));
  expect(nonTrap.error).toBe('the commit that asked it again was refused: bad');
  expect(nonTrap.seen).toEqual([
    'exact: poisoned: Instance(Trap(IterationLimit { pc: 5 }))',
    'exact: resource feed failed: the commit that asked it again was refused: bad',
  ]);
  expect(nonTrap.lines).toContainEqual(expect.stringMatching(/refused the reads a refused commit owed: the runner is poisoned; reload$/));

  const trap = await runCase('trap', (_rt, Trap) => new Trap('IterationLimit', 9));
  expect(trap.error).toContain('Trap(IterationLimit { pc: 9 })');
  expect(trap.seen).toEqual([
    'exact: refused refresh: Trap(IterationLimit { pc: 9 })',
    'exact: poisoned: Instance(Trap(IterationLimit { pc: 5 }))',
  ]);
});

test('development adoption mismatch after 4,097 trapping bindings alerts once per site and stays bounded under 150,000 alerts', async () => {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/favicon.ico') return new Response(null, { status: 204 });
    if (path === '/') return new Response('<!doctype html><div id="exact-root"></div>', { headers: { 'content-type': 'text/html' } });
    if (path.endsWith('/names.js')) return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', { headers: { 'content-type': 'text/javascript' } });
    if (!path.endsWith('.js')) return new Response('', { status: 404 });
    const file = resolve(harness.dir, path.slice(1));
    const body = path === '/rt.js'
      ? readFileSync(file, 'utf8').replace('const DEVELOPMENT_STORE = null;', 'const DEVELOPMENT_STORE = "/dev";')
      : readFileSync(file, 'utf8');
    return new Response(body, { headers: { 'content-type': 'text/javascript' } });
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('console', msg => { if (msg.type() === 'error') errors.push(msg.text()); });
    await page.goto(server.url.href);
    const mismatch = await page.evaluate(async () => {
      const rt = await import('/rt.js');
      const { tg, Trap } = await import('/budget.js');
      const root = document.getElementById('exact-root');
      root.innerHTML = '<span></span>'.repeat(4097);
      rt.checkpoint().kept = new Map();
      rt.mount(() => {
        for (let i = 0; i < 4097; i++) {
          const el = rt.h(root, 'span', 0, 0, 0);
          rt.P(el, 'text', tg(el, i + 1, 'text', () => { throw new Trap('IterationLimit', 1); }));
        }
        rt.h(root, 'i', 0, 0, 0);
      });
      return { len: rt.journal.length, last: rt.journal.at(-2) };
    });
    expect(mismatch.len).toBe(4096);
    expect(mismatch.last).toMatch(/site 4097: text trapped Trap\(IterationLimit \{ pc: 1 \}\).*unset$/);
    expect(errors).toHaveLength(4097);
    expect(new Set(errors).size).toBe(4097);
    errors.length = 0;
    const bounded = await page.evaluate(async () => {
      const { alert, stageConsole, journal } = await import('/rt.js');
      const run = keep => {
        const before = journal.start + journal.length;
        const endStage = stageConsole();
        let maxLen = 0;
        for (let i = 0; i < 150000; i++) {
          alert(`site ${i}: text trapped`);
          if (journal.length > maxLen) maxLen = journal.length;
        }
        endStage(keep);
        return { total: journal.start + journal.length - before, maxLen, last: journal.at(-1) };
      };
      return { discarded: run(false), kept: run(true) };
    });
    expect(bounded.discarded.total).toBe(150000);
    expect(bounded.discarded.maxLen).toBe(4096);
    expect(bounded.kept.total).toBe(150000);
    expect(bounded.kept.maxLen).toBe(4096);
    expect(bounded.kept.last).toMatch(/site 149999: text trapped$/);
    expect(errors).toHaveLength(4097);
    expect(errors.at(-1)).toBe('exact: 145904 more alerts omitted during adoption; journal holds only the latest 4096 entries');
    errors.length = 0;
    const survivingFeed = await page.evaluate(async () => {
      const rt = await import('/rt.js');
      const { tg, Trap } = await import('/budget.js');
      let asks = 0;
      rt.data.answer = () => { asks++; return { v: 'wrong' }; };
      const feed = rt.res('feed', 'load', () => [], 0, undefined, 'n', 0, true);
      const wrapper = document.createElement('div');
      wrapper.innerHTML = '<span></span>'.repeat(4096);
      let pass = 0;
      rt.adoptRow(wrapper, () => {
        pass++;
        rt.scope(() => {
          for (let i = 0; i < 4096; i++) {
            const el = rt.h(wrapper, 'span', 0, 0, 0);
            rt.P(el, 'text', tg(el, i + 1, 'text', () => { throw new Trap('IterationLimit', 1); }));
          }
          feed();
          if (pass === 1) rt.h(wrapper, 'i', 0, 0, 0);
        });
      });
      return { asks, failed: !!feed.r.failed };
    });
    expect(survivingFeed).toEqual({ asks: 1, failed: true });
    expect(errors.filter(line => line.startsWith('exact: resource feed failed:'))).toEqual([
      'exact: resource feed failed: feed: the answer does not conform to its shape',
    ]);
    expect(errors).toHaveLength(4097);
    expect(new Set(errors).size).toBe(4097);
  } finally { await browser.close(); server.stop(true); }
}, 30_000);

test('a mounted task-owning child keeps its binding trap alert when a sibling virtual-list key poisons', async () => {
  const app = resolve(dir, 'prepared-sibling-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" testId="show" press=show
      if open
        Child()
      list id="vlist" virtualized=true height=120 width=200 estimated-item-height=40
        for item in open ? [0, 1] : [] key=item == 0 ? \`\${range(100000).length}\` : \`\${item}\`
          text \`\${item}\` height=40
component Child
  state n = 0
  action ping
    n = n + 1
  task beat mount
    every(100, ping)
  view
    text \`\${range(100000).length}\` testId="child-text"
`);
  await buildApp(app, resolve(dir, 'prepared-sibling'), '--render', 'none');
  await inPage('prepared-sibling', 0, async ({ page, step, takeErrors }) => {
    const journal = await step('show');
    expect(await page.getByTestId('child-text').evaluate(el => ({ connected: el.isConnected, text: el.textContent }))).toEqual({ connected: true, text: '' });
    const sites = journal.filter(line => line.startsWith('site '));
    const poisons = journal.filter(line => line.startsWith('poisoned'));
    expect(sites).toEqual([expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/)]);
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit.*each key:/)]);
    expect(takeErrors()).toEqual([`exact: ${sites[0]}`, `exact: ${poisons[0]}`]);
  });
}, 60_000);

test('a virtualized list suppresses an uninserted row binding trap when a sibling row poisons, and keeps already-mounted rows', async () => {
  const app = resolve(dir, 'vlist-sibling-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" testId="show" press=show
      list id="vl" virtualized=true height=120 width=200 estimated-item-height=40
        for item in open ? [0, 1] : [] key=\`\${item}\`
          column height=40 testId=\`vrow-\${item}\`
            text item == 0 ? \`\${range(100000).length}\` : \`row \${item}\` testId=\`vlabel-\${item}\`
            if item == 1 && range(100000).length > 0
              text "Never"
`);
  await buildApp(app, resolve(dir, 'vlist-sibling'), '--render', 'none');
  await inPage('vlist-sibling', 0, async ({ page, step, takeErrors }) => {
    const journal = await step('show');
    expect(await page.getByTestId('vrow-0').count()).toBe(0);
    const sites = journal.filter(line => line.startsWith('site '));
    const poisons = journal.filter(line => line.startsWith('poisoned'));
    expect(sites).toEqual([]);
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit.*when subject:/)]);
    expect(takeErrors()).toEqual([`exact: ${poisons[0]}`]);
  });

  // Already-mounted bindings keep their onset when a later virtualized-list sibling row poisons.
  const mountedApp = resolve(dir, 'vlist-mounted-sibling-app');
  mkdirSync(mountedApp);
  writeFileSync(resolve(mountedApp, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(mountedApp, 'app.contract'), `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" testId="show" press=show
      text open ? \`\${range(100000).length}\` : "mounted" testId="mounted-label"
      list id="vl" virtualized=true height=120 width=200 estimated-item-height=40
        for item in open ? [0, 1] : [0] key=\`\${item}\`
          column height=40 testId=\`vrow-\${item}\`
            text \`row \${item}\` testId=\`vlabel-\${item}\`
            if item == 1 && range(100000).length > 0
              text "Never"
`);
  await buildApp(mountedApp, resolve(dir, 'vlist-mounted-sibling'), '--render', 'none');
  await inPage('vlist-mounted-sibling', 0, async ({ page, step, takeErrors }) => {
    expect(await page.getByTestId('mounted-label').textContent()).toBe('mounted');
    const journal = await step('show');
    expect(await page.getByTestId('mounted-label').textContent()).toBe('');
    const sites = journal.filter(line => line.startsWith('site '));
    const poisons = journal.filter(line => line.startsWith('poisoned'));
    expect(sites).toEqual([expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/)]);
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(show\): Instance\(Trap\(IterationLimit.*when subject:/)]);
    expect(takeErrors()).toEqual([`exact: ${sites[0]}`, `exact: ${poisons[0]}`]);
  });
}, 60_000);

test('trapped timer arguments and prepared regions report and name their actions', async () => {
  const timerApp = resolve(dir, 'timer-arg-app');
  mkdirSync(timerApp);
  writeFileSync(resolve(timerApp, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(timerApp, 'app.contract'), `component App
  view
    Clock(value=range(100000).length)
component Clock
  props
    value: number
  state seen = 0
  action tick
    seen = value
  task beat mount
    every(100, tick)
  view
    text \`\${seen}\`
`);
  await buildApp(timerApp, resolve(dir, 'timer-arg'), '--render', 'none');
  await inPage('timer-arg', 0, async ({ page, lines, alert }) => {
    const from = await page.evaluate(() => globalThis.exact.journal.length);
    await page.clock.runFor(150);
    alert((await lines(from)).filter(line => line.startsWith('refused')), /^refused action \(tick\): Trap\(IterationLimit \{ pc: \d+ \}\) in task "beat[^"]*" argument 1: past the 65,536 list steps one evaluation may take$/);
  }, { fakeClock: true });

  const preparedApp = resolve(dir, 'prepared-when-app');
  mkdirSync(preparedApp);
  writeFileSync(resolve(preparedApp, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(preparedApp, 'app.contract'), `component App
  state open = false
  action show
    open = true
  view
    column
      button "Show" testId="show" press=show
      if open && range(100000).length > 0
        Child()
component Child
  state n = 0
  action ping
    n = n + 1
  task beat mount
    every(100, ping)
  view
    text \`\${n}\`
`);
  await buildApp(preparedApp, resolve(dir, 'prepared-when'), '--render', 'none');
  await inPage('prepared-when', 0, async ({ step, alert }) => {
    alert(await step('show'), /^refused action \(show\): Instance\(Trap\(IterationLimit.*when subject:/);
  });
}, 60_000);

test.each(modes)('%s alerts once on the console when adoption restarts while keeping origin/main journal lines', async mode => {
  await inPage(mode, 1000000, async ({ lines, takeErrors }) => {
    const journal = await lines(0);
    expect(journal).toContainEqual(expect.stringMatching(/^adoption abandoned .*expected <button>/));
    const sites = journal.filter(line => line.startsWith('site '));
    expect(sites).toEqual([
      expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/),
      expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/),
    ]);
    expect(takeErrors()).toEqual(mode === 'production' ? [] : [`exact: ${sites[0]}`]);
  });
}, 30_000);

test.each(modes)('%s reports a trapped boot derive once without duplicating console errors', async mode => {
  await inPage(mode, 2000000, async ({ page, takeErrors, uncaught }) => {
    await page.waitForFunction(() => globalThis.bootError);
    expect(await page.locator('#exact-root').textContent()).toBe('');
    expect(takeErrors()).toEqual([]);
    expect(uncaught).toEqual([expect.stringMatching(/^boot refused while settling.*Trap\(IterationLimit.* in derive "heavy":/)]);
  }, { pending: true });
}, 30_000);

test('a refused persisted initializer preserves a server-rendered page', async () => {
  const app = resolve(dir, 'ssr-init-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state n = 0 persist
  state sample = range(n).length
  action big
    n = 100000
  view
    column
      text "Served article body" testId="article"
      text \`\${sample}\` testId="sample"
      button "Save big" testId="big" press=big
`);
  await buildApp(app, resolve(dir, 'ssr-init'), '--render', 'js');
  await inPage('ssr-init', 0, async ({ page, takeErrors, uncaught }) => {
    await page.getByTestId('big').click();
    await page.waitForFunction(() => Object.keys(localStorage).some(k => localStorage.getItem(k)?.includes('100000')));
    takeErrors();
    uncaught.length = 0;
    await page.reload();
    await page.waitForFunction(() => globalThis.bootError);
    expect(await page.getByTestId('article').textContent()).toBe('Served article body');
    expect(takeErrors()).toEqual([]);
    expect(uncaught).toEqual([expect.stringMatching(/^Trap\(IterationLimit.* in state "sample" initializer:/)]);
  }, { transform: html => html.replace('data-activate="interaction"', 'data-activate="immediate"') });
}, 60_000);

test.each(modes)('%s keeps the journal onset while suppressing a probe-only exit console error', async mode => {
  await inPage(mode, 0, async ({ page, step, takeErrors, alert }) => {
    await page.waitForFunction(() => !!exact.presenceLive);
    const journal = await step(p => p.evaluate(() => {
      let flush;
      document.startViewTransition = update => {
        flush = update;
        const waiting = new Promise(() => {});
        return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
      };
      const property = '--exact-exit-animation', exit = document.querySelector('[data-testid="exit"]');
      const before = exit.style.getPropertyValue(property);
      document.querySelector('[data-testid="exit-defer"]').click();
      document.querySelector('[data-testid="exit-restore"]').click();
      flush();
      return [before, exit.style.getPropertyValue(property)];
    }).then(([before, after]) => expect(after).toBe(before)));
    expect(journal).toEqual([
      expect.stringMatching(/^site \d+: exit-animation trapped Trap\(IterationLimit.*; unset$/),
      'command startViewTransition',
    ]);
    expect(takeErrors()).toEqual([]);
    // A subsequent real trap on the tree still journals and alerts once in development.
    const real = await step(p => p.evaluate(() => {
      let flush;
      document.startViewTransition = update => {
        flush = update;
        const waiting = new Promise(() => {});
        return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
      };
      document.querySelector('[data-testid="exit-defer"]').click();
      flush();
    }));
    alert(real.filter(line => line.startsWith('site ')), /^site \d+: exit-animation trapped Trap\(IterationLimit.*; unset$/);
  });
}, 30_000);

test.each(['devResource', 'resEach'])('%s reports one resource failure', async kind => {
  const app = resolve(dir, kind + '-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  const family = kind === 'resEach';
  writeFileSync(resolve(app, 'app.contract'), `component App
  state fail = false
${family ? '  state ids = [1]\n' : ''}  resource result = wrong(fail)${family ? ' for id in ids' : ''} as shape number
  action failResource
    fail = true
  view
    button "Fail" testId="fail" press=failResource
`);
  writeFileSync(resolve(app, 'app.ts'), 'export const grants = ""; export function answer(_source: string, args: readonly unknown[]) { return (args[0] ? "wrong" : 42) as never; }');
  const js = await buildApp(app, resolve(dir, kind), '--render', 'none', ...(family ? [] : ['--dev']));
  expect(js).toContain(kind);
  if (!family) expect(js).not.toContain('from"./budget.js";');
  await inPage(kind, 0, async ({ page, lines, takeErrors }) => {
    await page.getByTestId('fail').click();
    await page.waitForFunction(() => exact.inflight.n === 0);
    const errors = (await lines(0)).filter(line => /^resource result\S* failed:/.test(line));
    expect(errors).toEqual(['resource result failed: `wrong` answered outside its shape: expected a number, got a string']);
    expect(takeErrors()).toEqual([`exact: ${errors[0]}`]);
  });
}, 60_000);

test('a trapped deferred row in localized adoption restores the served page and finishes held slice work', async () => {
  const app = resolve(dir, 'language-adopt-app');
  mkdirSync(resolve(app, 'strings'), { recursive: true });
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state rows = [0, 1]
  view
    column
      for i in rows key=i
        column
          if i == 1 && t("flag") == "de" && range(100000).length > 0
            text "Never"
          text i == 0 && t("flag") == "de" ? \`\${range(100000).length}\` : t("hello")
`);
  writeFileSync(resolve(app, 'strings/en.json'), '{"hello":"Hello","flag":"en"}');
  const padding = createHash('shake256', { outputLength: 9000 }).update('translation').digest('hex');
  writeFileSync(resolve(app, 'strings/de.json'), JSON.stringify({ hello: 'Hallo' + padding, flag: 'de' }));
  await buildApp(app, resolve(dir, 'language-adopt'), '--render', 'js');
  await inPage('language-adopt', 0, async ({ page, lines, takeErrors, uncaught }) => {
    await page.waitForFunction(() => globalThis.bootError);
    expect(await page.locator('#exact-root').textContent()).toBe('HelloHello');
    expect(await page.locator('html').getAttribute('lang')).toBe('en');
    expect(await page.evaluate(() => [globalThis.__heldTasks?.length ?? 0, globalThis.exact.inflight.n])).toEqual([1, 1]);
    await page.evaluate(() => { for (const fn of (globalThis.__heldTasks ?? []).splice(0)) fn(); });
    expect(await page.evaluate(() => globalThis.exact.inflight.n)).toBe(0);
    const journal = await lines(0);
    expect(journal).toContain('adopted the document');
    expect(journal).toContainEqual(expect.stringMatching(/^language de adoption failed:.*Instance\(Trap\(IterationLimit/));
    const sites = journal.filter(line => line.startsWith('site '));
    expect(sites).toEqual([expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/)]);
    expect(takeErrors()).toEqual([`exact: ${sites[0]}`]);
    expect(uncaught).toEqual([expect.stringMatching(/^Instance\(Trap\(IterationLimit/)]);
  }, { locale: 'de', pending: true, transform(html) {
    expect(html).toContain('>Hello<');
    return html;
  }, init: () => {
    // Advance performance.now() by 20 ms (> ADOPT_MS = 16 ms) per read so row 1 waits for adoptAll() without hitting WAIT (5000 ms).
    const n = performance.now.bind(performance);
    let k = 0;
    performance.now = () => n() + (++k) * 20;
    globalThis.scheduler = { postTask(fn) { (globalThis.__heldTasks ??= []).push(fn); return new Promise(() => {}); } };
  } });
}, 60_000);

test('a waiting row adopted in place publishes its binding onset when a later expression in the same row traps', async () => {
  const app = resolve(dir, 'lazy-same-row-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state rows = [0, 1]
  action bump
    rows = [0, 1, 2]
  view
    column
      button "Bump" testId="bump" press=bump
      for i in rows key=i
        column testId=\`row-\${i}\`
          text i == 1 && rows.length > 2 ? \`\${range(100000).length}\` : \`row \${i}\` testId=\`label-\${i}\`
          if i == 1 && rows.length > 2 && range(100000).length > 0
            text "Never"
`);
  await buildApp(app, resolve(dir, 'lazy-same-row'), '--render', 'js');
  await inPage('lazy-same-row', 0, async ({ page, step, takeErrors }) => {
    expect(await page.evaluate(() => globalThis.__heldTasks?.length ?? 0)).toBe(1);
    expect(await page.getByTestId('label-1').textContent()).toBe('row 1');
    const journal = await step('bump');
    expect(await page.getByTestId('label-1').evaluate(el => ({ connected: el.isConnected, text: el.textContent }))).toEqual({ connected: true, text: '' });
    const sites = journal.filter(line => line.startsWith('site '));
    const poisons = journal.filter(line => line.startsWith('poisoned'));
    expect(sites).toEqual([expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/)]);
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(bump\): Instance\(Trap\(IterationLimit.*when subject:/)]);
    expect(takeErrors()).toEqual([`exact: ${sites[0]}`, `exact: ${poisons[0]}`]);
  }, { transform: html => html.replace('data-activate="interaction"', 'data-activate="immediate"'), init: () => {
    const n = performance.now.bind(performance);
    let k = 0;
    performance.now = () => n() + (++k) * 20;
    globalThis.scheduler = { postTask(fn) { (globalThis.__heldTasks ??= []).push(fn); return new Promise(() => {}); } };
  } });
}, 60_000);

test('a waiting row adopted in place publishes its binding onset even when a new sibling row poisons', async () => {
  const app = resolve(dir, 'lazy-append-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state rows = [0, 1]
  action append
    rows = [0, 1, 2, 3]
  view
    column
      button "Append" testId="append" press=append
      for i in rows key=i
        column testId=\`row-\${i}\`
          if i == 3 && range(100000).length > 0
            text "Never"
          text i == 1 && rows.length > 2 ? \`\${range(100000).length}\` : \`row \${i}\` testId=\`label-\${i}\`
`);
  await buildApp(app, resolve(dir, 'lazy-append'), '--render', 'js');
  await inPage('lazy-append', 0, async ({ page, step, takeErrors }) => {
    expect(await page.evaluate(() => globalThis.__heldTasks?.length ?? 0)).toBe(1);
    expect(await page.getByTestId('label-1').textContent()).toBe('row 1');
    const journal = await step('append');
    expect(await page.getByTestId('label-1').evaluate(el => el.isConnected)).toBe(true);
    expect(await page.getByTestId('label-1').textContent()).toBe('');
    expect(await page.getByTestId('row-2').count()).toBe(0);
    expect(await page.getByTestId('row-3').count()).toBe(0);
    const sites = journal.filter(line => line.startsWith('site '));
    const poisons = journal.filter(line => line.startsWith('poisoned'));
    expect(sites).toEqual([expect.stringMatching(/^site \d+: text trapped Trap\(IterationLimit.*; unset$/)]);
    expect(poisons).toEqual([expect.stringMatching(/^poisoned \(append\): Instance\(Trap\(IterationLimit.*when subject:/)]);
    expect(takeErrors()).toEqual([`exact: ${sites[0]}`, `exact: ${poisons[0]}`]);
  }, { transform: html => html.replace('data-activate="interaction"', 'data-activate="immediate"'), init: () => {
    const n = performance.now.bind(performance);
    let k = 0;
    performance.now = () => n() + (++k) * 20;
    globalThis.scheduler = { postTask(fn) { (globalThis.__heldTasks ??= []).push(fn); return new Promise(() => {}); } };
  } });
}, 60_000);

test('a virtual row adoption retry preserves a surviving root resource failure', async () => {
  const app = resolve(dir, 'vrow-root-feed-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state live = performanceNow() > 0
  resource feed = bad(live) as shape number else empty()
  view
    list id="items" virtualized=true height=120 width=200 estimated-item-height=40
      for i in [0] key=\`\${i}\`
        column height=40
          text \`\${feed}\` testId="val"
          text "extra" testId="extra"
`);
  writeFileSync(resolve(app, 'app.ts'), `export const grants = "";
export function answer(source: string, args: readonly unknown[]) {
  if (source === "bad") return (args[0] ? "wrong" : 0) as never;
  return 0 as never;
}
`);
  await buildApp(app, resolve(dir, 'vrow-root-feed'), '--render', 'js');
  await inPage('vrow-root-feed', 0, async ({ page, lines, takeErrors }) => {
    expect(await page.getByTestId('val').textContent()).toBe('0');
    expect(await page.evaluate(() => globalThis.exact.resources.find(r => r.name === 'feed')?.asks)).toBe(1);
    const journal = await lines(0);
    expect(journal).toContainEqual(expect.stringMatching(/^list: a row built afresh:/));
    const failures = journal.filter(line => line.startsWith('resource feed failed:'));
    expect(failures).toEqual([expect.stringMatching(/^resource feed failed: .*expected a number, got a string$/)]);
    expect(takeErrors()).toEqual([`exact: ${failures[0]}`]);
  }, { transform: html => html.replace('data-activate="interaction"', 'data-activate="immediate"').replace('"time":0', '"time":1000').replace(/<[^>]+data-testid="extra"[^>]*>extra<\/[^>]+>/, '') });
}, 60_000);

test('non-Refusal first poisoning prints one development console error with the error attached', async () => {
  const app = resolve(dir, 'nonfinite-key-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `component App
  state divisor = 1
  action zero
    divisor = 0
  view
    column
      button "Zero" testId="zero" press=zero
      for i in [1] key=i / divisor
        text \`row \${i}\`
`);
  await buildApp(app, resolve(dir, 'nonfinite-key'), '--render', 'none');
  const dist = resolve(dir, 'nonfinite-key');
  const html = readFileSync(resolve(dist, 'index.html'), 'utf8');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    return new Response(path === '/' ? html : Bun.file(resolve(dist, path.slice(1))),
      path === '/' ? { headers: { 'content-type': 'text/html' } } : undefined);
  } });
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('console', msg => { if (msg.type() === 'error') errors.push({ text: msg.text(), args: msg.args().length }); });
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.exact?.ready === true);
    const start = await page.evaluate(() => globalThis.exact.journal.length);
    await page.getByTestId('zero').click();
    const lines = await page.evaluate(i => globalThis.exact.journal.slice(i).map(l => l.replace(/^t=\S+ /, '')), start);
    expect(lines).toEqual(['poisoned: a row key that is not a string, finite number or bool: Infinity']);
    expect(errors).toHaveLength(1);
    expect(errors[0].text).toContain('exact: poisoned: a row key that is not a string, finite number or bool: Infinity');
    expect(errors[0].args).toBe(2);
  } finally { await browser.close(); server.stop(true); }
}, 60_000);

test('an independently refused focusout action during adoption abandon alerts in development', async () => {
  const app = resolve(dir, 'focusout-abandon-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `routes nav
  home "/" render=build

component App
  state left = 0
  action leaving
    left = range(100000).length
  view
    column focusout=leaving
      input id="field" testId="field"
      text "tail" testId="tail"
`);
  await buildApp(app, resolve(dir, 'focusout-abandon'), '--render', 'js');
  await inPage('focusout-abandon', 0, async ({ page, lines, takeErrors }) => {
    expect(await page.getByTestId('tail').textContent()).toBe('tail');
    const journal = await lines(0);
    expect(journal).toContainEqual(expect.stringMatching(/^adoption abandoned /));
    const refused = journal.filter(line => line.startsWith('refused action (leaving):'));
    expect(refused).toEqual([expect.stringMatching(/^refused action \(leaving\): Trap\(IterationLimit/)]);
    expect(takeErrors()).toEqual([`exact: ${refused[0]}`]);
  }, {
    transform: html => html
      .replace('data-activate="interaction"', 'data-activate="immediate"')
      .replace(/<[^>]+data-testid="tail"[^>]*>tail<\/[^>]+>/, '')
      .replace('<script type="application/vnd.exact.checkpoint"', '<script>document.getElementById("field")?.focus();</script><script type="application/vnd.exact.checkpoint"'),
  });
}, 60_000);

test('two trapping focusout ancestors firing during one tree flush print two console errors', async () => {
  const app = resolve(dir, 'double-focusout-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `component App
  state locked = false
  state left = 0
  action lock
    locked = true
  action leaving
    left = range(100000).length
  view
    column focusout=leaving
      column focusout=leaving
        input id="field" testId="field" disabled=locked submit=lock
`);
  await buildApp(app, resolve(dir, 'double-focusout'), '--render', 'none');
  await inPage('double-focusout', 0, async ({ page, step, takeErrors }) => {
    await page.getByTestId('field').focus();
    const journal = await step(p => p.keyboard.press('Enter'));
    const refused = journal.filter(line => line.startsWith('refused action (leaving):'));
    expect(refused).toHaveLength(2);
    expect(takeErrors()).toEqual(refused.map(line => `exact: ${line}`));
  });
}, 60_000);

test('a deferred view transition attributes a later commit’s poisoning to the action that dirtied the trapping effect', async () => {
  const app = resolve(dir, 'deferred-poison-app');
  mkdirSync(app);
  writeFileSync(resolve(app, 'app.json'), JSON.stringify(manifest));
  writeFileSync(resolve(app, 'app.contract'), `component App
  state fading = false
  state n = 3
  state ask = false
  resource extra = load(ask) as shape number else empty()
  action fade
    fading = true
    startViewTransition()
  action fadeN
    n = 4
    startViewTransition()
  action bigList
    n = 100000
  action askExtra
    ask = true
  view
    column
      button "Fade" testId="fade" press=fade
      button "FadeN" testId="fade-n" press=fadeN
      button "Big" testId="big" press=bigList
      button "Ask" testId="ask" press=askExtra
      text fading ? "fading" : "idle" testId="state"
      for i in range(n + extra) key=i
        text \`row \${i}\`
`);
  writeFileSync(resolve(app, 'app.ts'), `export const grants = "";
export function answer(_source: string, args: readonly unknown[]) {
  if (!args[0]) return 0;
  return new Promise<number>(resolve => { Object.assign(globalThis, { finishExtra: () => resolve(100000) }); });
}
`);
  await buildApp(app, resolve(dir, 'deferred-poison'), '--render', 'none');
  const holdAndRelease = async (firstId, second) => {
    let result;
    await inPage('deferred-poison', 0, async ({ page, step, takeErrors }) => {
      await page.waitForFunction(() => !!exact.presenceLive);
      const journal = await step(async p => {
        if (typeof second === 'function') await second(p, firstId);
        else {
          await p.evaluate(([a, b]) => {
            let release;
            document.startViewTransition = update => {
              release = update;
              const waiting = new Promise(() => {});
              return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
            };
            document.querySelector(`[data-testid="${a}"]`).click();
            document.querySelector(`[data-testid="${b}"]`).click();
            release();
          }, [firstId, second]);
        }
      });
      result = { poisons: journal.filter(line => line.startsWith('poisoned')), errors: takeErrors() };
    });
    return result;
  };

  // Separate dirty effects: fade dirties text, bigList dirties for.
  const separate = await holdAndRelease('fade', 'big');
  expect(separate.poisons).toEqual([expect.stringMatching(/^poisoned \(bigList\): Instance\(Trap\(IterationLimit.* in site \d+ each subject:/)]);
  expect(separate.errors).toEqual([`exact: ${separate.poisons[0]}`]);

  // Same dirty effect: both fadeN and bigList dirty for before flush.
  const shared = await holdAndRelease('fade-n', 'big');
  expect(shared.poisons).toEqual([expect.stringMatching(/^poisoned \(fadeN, bigList\): Instance\(Trap\(IterationLimit.* in site \d+ each subject:/)]);
  expect(shared.errors).toEqual([`exact: ${shared.poisons[0]}`]);

  // Non-action reply during held transition: does not falsely blame fade.
  const reply = await holdAndRelease('fade', async p => {
    await p.getByTestId('ask').click();
    await p.waitForFunction(() => typeof globalThis.finishExtra === 'function');
    await p.evaluate(() => {
      document.startViewTransition = update => {
        globalThis.__releaseTransition = update;
        const waiting = new Promise(() => {});
        return { ready: waiting, finished: waiting, updateCallbackDone: waiting, skipTransition() {} };
      };
      document.querySelector('[data-testid="fade"]').click();
      globalThis.finishExtra();
    });
    await p.waitForFunction(() => globalThis.exact.journal.some(l => l.includes('reply ')));
    await p.evaluate(() => globalThis.__releaseTransition());
  });
  expect(reply.poisons).toEqual([expect.stringMatching(/^poisoned: Instance\(Trap\(IterationLimit.* in site \d+ each subject:/)]);
  expect(reply.errors).toEqual([`exact: ${reply.poisons[0]}`]);
}, 60_000);
