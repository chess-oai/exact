import { test, expect } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { runTests } from '../../scripts/agent-test.mjs';
import { webCompiler } from './module.mjs';

async function withClockApp(contract, run, forma, appTs, onRequest) {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, 'target/agent-clock-test-'));
  let session, server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Agent Clock Test', app: { id: 'test.agent-clock', name: 'Agent Clock Test' }, host: { web: {} } }));
    writeFileSync(resolve(dir, 'app.contract'), contract);
    if (forma) writeFileSync(resolve(dir, 'app.forma'), forma);
    if (appTs) writeFileSync(resolve(dir, 'app.ts'), appTs);
    const dist = resolve(dir, 'dist');
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'agent-clock-test', '--out', dist, '--render', 'none'], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      if (onRequest) {
        const custom = await onRequest(path, req);
        if (custom) return custom;
      }
      const file = path.startsWith('/shared/') ? resolve(root, 'host/web', path.slice(8))
        : resolve(dist, path === '/' ? 'index.html' : path.slice(1));
      return existsSync(file) ? new Response(Bun.file(file)) : new Response('Not found', { status: 404 });
    } });
    session = await open({ host: 'web', url: server.url.href });
    await run(session, { dir, url: server.url.href });
  } finally {
    await session?.close(); server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}

test('clock data drains due answer timers with the clock frozen and bounds a timer chain', () => withClockApp(`component App
  state running = false
  state ticked = false
  resource greeting = greeting() as shape string
  resource slow = slow() as shape string
  resource chain = chain(running) as shape string
  resource double = double() as shape string
  resource order = order() as shape string
  resource last = last() as shape string
${Array.from({ length: 17 }, (_, i) => `  resource extra${i} = extra(${i}) as shape string`).join('\n')}
  action start
    running = true
  task tick mount
    after(1, tickNow)
  action tickNow
    ticked = true
  view
    column
      button "Start" press=start testId="start"
      text greeting testId="g"
      text slow testId="slow"
`, async (session, { dir, url }) => {
  await session.carrier.evaluate(`globalThis.exact.clock.timers.find(t => !t.data && t.due === 1).due = 0`);
  expect(await session.op({ op: 'clock', land: true })).toMatchObject({ clock: 0 });
  expect((await session.state()).resources.greeting).toBe('');
  const landed = await session.clock('data');
  expect(landed).toMatchObject({ clock: 0, settled: true });
  expect(landed.diagnostic).toContain('`slow` waits on an answer timer due in 50 ms');
  const { resources } = await session.state();
  expect(resources).toMatchObject({
    greeting: 'hi', slow: '', chain: 'two turns', double: 'done', order: 'A1,A2,B1', last: '16 turns',
  });
  expect(Object.entries(resources).filter(([name]) => name.startsWith('extra')).map(([, value]) => value))
    .toEqual(Array(17).fill('hi'));
  expect((await session.state()).slots.ticked).toBe(false);
  expect(await session.clock('+50')).toMatchObject({ clock: 50 });
  expect((await session.state()).resources.slow).toBe('later');
  expect((await session.state()).slots.ticked).toBe(true);

  await session.tap('start');
  const bounded = await session.clock('data');
  expect(bounded).toMatchObject({ clock: 50, settled: false, reason: 'answer-timers' });
  expect(bounded.diagnostic).toContain('16 rounds');

  const file = resolve(dir, 'app.test.contract');
  writeFileSync(file, `test "greeting"
  expect text "g" == "hi"
test "early"
  expect text "slow" == "later"
`);
  const { results } = await runTests({ host: 'web', app: dir, url, file });
  expect(results[0].failures).toEqual([]);
  expect(results[1].failures[0]).toContain('`slow` waits on an answer timer due in 50 ms');
  expect(results[1].failures[0]).not.toContain('request still in flight: slow');
}, undefined, `export const grants = '';
const sleep = (ms: number) => new Promise<void>(r => setTimeout(r, ms));
const calls: string[] = [];
export async function answer(source: string, args: [(boolean | number)?]) {
  if (source === 'greeting' || source === 'extra') {
    await new Promise<void>(r => setTimeout(r, 0));
    return 'hi';
  }
  if (source === 'slow') {
    await sleep(50);
    return 'later';
  }
  if (source === 'double') {
    setTimeout(() => calls.push('A1'), 0);
    await new Promise<void>(resolve => setTimeout(() => { calls.push('A2'); resolve(); }, 0));
    return 'done';
  }
  if (source === 'order') {
    await new Promise<void>(resolve => setTimeout(() => { calls.push('B1'); resolve(); }, 0));
    return calls.join(',');
  }
  if (source === 'last') {
    for (let hop = 0; hop < 16; hop++) await sleep(0);
    return '16 turns';
  }
  while (args[0]) await sleep(0);
  await sleep(0);
  await sleep(0);
  return 'two turns';
}
`), 120_000);

test('the clock delivers world records before timers and follows camera deadlines', () => withClockApp(`component App
  state count = 0
  state shown = 0
  state waiting = false
  action publish
    count = count + 1
  task notice key=count
    change(begin)
  action begin
    if count > 0
      waiting = true
  task swap when waiting
    after(120, finish)
  action finish
    shown = count
    waiting = false
  view
    column
      button press=publish testId="publish"
        text "Publish"
      text \`\${shown}\` testId="shown"
`, async session => {
  await session.carrier.evaluate(`(() => {
    const exact = globalThis.exact;
    exact.gpu = {
      settled: async () => [],
      clock: () => ({ pending: exact.clock.now < 250, settleAt: 250,
        reply: { world: [{ canvas: 1, quiescent: exact.clock.now >= 250 }] } }),
    };
  })()`);
  const settled = await session.clock('settle');
  expect(settled).toMatchObject({ clock: 250, settled: true, world: [{ canvas: 1, quiescent: true }] });
  await session.carrier.evaluate(`(() => {
    globalThis.exact.gpu.clock = () => ({ pending: true,
      reply: { world: [{ canvas: 1, quiescent: false, changing: ['camera'] }] } });
  })()`);
  const pending = await session.clock('settle');
  expect(pending.settled).toBe(false);
  expect(pending.world).toEqual([{ canvas: 1, quiescent: false, changing: ['camera'] }]);
  for (const [count, operation] of [[1, '+800'], [2, 'settle']]) {
    await session.carrier.evaluate(`(() => {
      const exact = globalThis.exact, at = exact.clock.now + 100;
      let published = false;
      exact.gpu.clock = () => {
        if (!published && exact.clock.now >= at) {
          published = true;
          document.querySelector('[data-testid="publish"]').click();
        }
        return { pending: !published, settleAt: at + 700, nextTickAt: published ? undefined : at,
          reply: {world: [{canvas: 1, quiescent: published}]} };
      };
    })()`);
    await session.clock(operation);
    expect(await session.carrier.evaluate(`document.querySelector('[data-testid="shown"]').textContent`)).toBe(String(count));
  }
}), 120_000);

test('a jump batches timer edits with symbol and theme refreshes pending', () => withClockApp(`component App
  state count = 0
  state running = false
  action start
    running = true
  action tick
    let next = count + 1
    count = next
    if next == 3
      running = false
  task ticks when running
    every(frame, tick)
  view
    column -exact-mode="density=compact"
      button "Start" press=start testId="start"
      image "symbol:pencil"
      text \`\${count}\` testId="count"
`, async session => {
  await session.clock('settle');
  await session.carrier.evaluate(`(() => {
    const count = document.querySelector('[data-testid="count"]');
    window.observed = [];
    new MutationObserver(records => observed.push([count.textContent, records.length]))
      .observe(count, { subtree: true, childList: true, characterData: true });
  })()`);
  await session.tap('start');
  await session.clock('+200');
  expect(await session.carrier.evaluate('window.observed')).toEqual([['3', 3]]);
}, 'forma clock\n\naxes\n  density = regular | compact\n'), 120_000);

test('clock data drains action microtasks before due timers and clock settle tolerates wakes without live', () => withClockApp(`component App
  state armed = false
  resource gate = gate() as shape string
  task arm key=gate
    change(onGate)
  action onGate
    if gate == "ready"
      armed = true
  resource micro = micro(armed) as shape string
  view
    text micro testId="micro"
`, async session => {
  expect(await session.clock('data')).toMatchObject({ clock: 0, settled: true });
  expect((await session.state()).resources.micro).toBe('false');
  await session.carrier.evaluate(`globalThis.exact.clock.timers.push({ due: 50, once: true, data: true, action: () => true })`);
  expect(await session.clock('settle')).toMatchObject({ settled: true });
  expect(await session.clock('100')).toMatchObject({ clock: 100 });
  await expect(session.clock('99')).rejects.toThrow('the clock cannot go backwards (100 → 99)');
  expect(await session.clock('100')).toMatchObject({ clock: 100 });
}, undefined, `export const grants = '';
export async function answer(source: string, args: [boolean?]) {
  if (source === 'gate') {
    await new Promise<void>(r => setTimeout(r, 0));
    return 'ready';
  }
  if (!args[0]) return 'idle';
  let flag = false;
  setTimeout(() => { flag = true; }, 0);
  await Promise.resolve();
  return String(flag);
}
`), 120_000);

test('entrance animations inside @media display boxes settle, remount and hold red on screenshots', () => withClockApp(`keyframes fadeIn
  from opacity=0

routes nav
  home "/"

component EntranceSide
  state open = true
  action flip
    open = not open
  view
    main navigationKey=\`\${top(nav).id}\` width="100%" height="100%" background-color="#ffffff"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` position="absolute" inset=0 padding=16 gap=16
          button press=flip testId="toggle"
            text "Toggle"
          view display="none" height=40
            @media (min-width: 768px)
              display="flex"
            if open
              view width=40 height=40 background-color="#d00000" animation="fadeIn 200ms ease" testId="box-media"
          view display="flex" height=40
            @media (max-width: 767px)
              display="none"
            if open
              view width=40 height=40 background-color="#d00000" animation="fadeIn 200ms ease" testId="box-media-rev"
          view display="none" width=40 height=40 background-color="#d00000" animation="fadeIn 200ms ease" testId="box-self"
            @media (min-width: 10px)
              display="flex"
`, async (_session, { dir, url }) => {
  const testFile = resolve(dir, 'app.test.contract');
  writeFileSync(testFile, `test "initial settle"
  size 1440x900
  clock settle
  expect sample "box-media" at 20 20 == "#d00000" within 8
  expect sample "box-media-rev" at 20 20 == "#d00000" within 8
  expect sample "box-self" at 20 20 == "#d00000" within 8

test "remount after tap"
  size 1440x900
  clock settle
  tap "toggle"
  clock settle
  tap "toggle"
  clock settle
  expect sample "box-media" at 20 20 == "#d00000" within 8
  expect sample "box-media-rev" at 20 20 == "#d00000" within 8

test "after clock +3000"
  size 1440x900
  clock settle
  clock +3000
  expect sample "box-media" at 20 20 == "#d00000" within 8
  expect sample "box-media-rev" at 20 20 == "#d00000" within 8
  expect sample "box-self" at 20 20 == "#d00000" within 8
`);
  const run = await runTests({ host: 'web', app: dir, url, file: testFile });
  expect({ failed: run.failed, passed: run.passed, failures: run.results.flatMap(r => r.failures) }).toEqual({ failed: 0, passed: 3, failures: [] });
}), 120_000);

test('clock settle rechecks motion at timed commits instead of seeking past view removal (#3242)', () => withClockApp(`component App
  state active = false
  state keep = false
  state shown = true
  state ticks = 0
  state step = 0
  resource note = note(step) as shape string
  task drop when active
    after(100, hide)
  task later when active and keep
    after(150, bump)
  action startDrop
    active = true
    keep = false
  action startKeep
    active = true
    keep = true
  action hide
    ticks = ticks + 1
    step = 1
    if not keep
      shown = false
  action bump
    step = 2
  view
    column
      button "Drop" press=startDrop testId="drop"
      button "Keep" press=startKeep testId="keep"
      text note testId="note"
      if shown
        view width=40 height=40 background-color="#2244cc" opacity=(active ? 0 : 1) transition="opacity 200ms linear" testId="fader"
`, async (session) => {
  expect(await session.clock('settle')).toMatchObject({ settled: true, clock: 0 });
  await session.tap('drop');
  const dropped = await session.clock('settle');
  expect(dropped).toMatchObject({ settled: true, clock: 100 });
  const afterDrop = await session.state();
  expect(afterDrop.slots.shown).toBe(false);
  expect(afterDrop.resources.note).toBe('step:1');
}, undefined, `export const grants = '';
export async function answer(_source: string, [step]: [number]) {
  if (step === 0) return 'step:0';
  return await (await fetch('/assets/step' + step + '.txt')).text();
}
`, async (path) => {
  if (path === '/assets/step1.txt') {
    await new Promise(r => setTimeout(r, 25));
    return new Response('step:1');
  }
}), 120_000);

test('clock settle still finishes a 200 ms transition when a 100 ms timer keeps the view (#3242)', () => withClockApp(`component App
  state active = false
  state ticks = 0
  state step = 0
  resource note = note(step) as shape string
  task mid when active
    after(100, onMid)
  task later when active
    after(150, onLater)
  action start
    active = true
  action onMid
    ticks = ticks + 1
    step = 1
  action onLater
    step = 2
  view
    column
      button "Start" press=start testId="start"
      text note testId="note"
      view width=40 height=40 background-color="#2244cc" opacity=(active ? 0 : 1) transition="opacity 200ms linear" testId="fader"
`, async (session) => {
  expect(await session.clock('settle')).toMatchObject({ settled: true, clock: 0 });
  await session.tap('start');
  const settled = await session.clock('settle');
  expect(settled).toMatchObject({ settled: true, clock: 200 });
  const st = await session.state();
  expect(st.slots.ticks).toBe(1);
  expect(st.resources.note).toBe('seen:1,2');
}, undefined, `export const grants = '';
const seen: string[] = [];
export async function answer(_source: string, [step]: [number]) {
  if (step === 0) return 'seen:0';
  seen.push(await (await fetch('/assets/step' + step + '.txt')).text());
  return 'seen:' + seen.join(',');
}
`, async (path) => {
  if (path === '/assets/step1.txt') {
    await new Promise(r => setTimeout(r, 35));
    return new Response('1');
  }
  if (path === '/assets/step2.txt') {
    await new Promise(r => setTimeout(r, 5));
    return new Response('2');
  }
}), 120_000);

test('bound panel link href preserves authored and default tabindex on Web JS', () => withClockApp(`component App
  state url = "/first"
  action next
    url = "/next"
  view
    column
      link id="p" href=url target="hud" windowKind="panel" tabindex=-1 testId="authored"
        text "Authored"
      link id="d" href=url target="hud" windowKind="panel" testId="default"
        text "Default"
      button "Next" press=next testId="next"
`, async (session) => {
  const read = () => session.carrier.evaluate(`({
    authored: document.querySelector('[data-testid="authored"]')?.getAttribute('tabindex'),
    def: document.querySelector('[data-testid="default"]')?.getAttribute('tabindex'),
  })`);
  expect(await read()).toEqual({ authored: '-1', def: '0' });
  await session.tap('next');
  expect(await session.clock('settle')).toMatchObject({ settled: true });
  expect(await read()).toEqual({ authored: '-1', def: '0' });
}), 120_000);
