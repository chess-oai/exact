// A Back or Forward returns to the visit its history entry holds, not the nearest visit at the entry's URL (LLP 1038
// §3, a traversal's `go`; D7): the history delivers the entry's stamp with the call to the root's `navigate`, to the
// Back control's press and to the runner's own `go`, and settles the traversal on that delivery's own result. After
// each step the visit shown, the history entry's stamp, the address and the browser's history agree.
import { expect, beforeAll, afterAll } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { webCompiler } from './module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const engineTest = await engineTests(['chromium', 'webkit']);

// `follow` is the root's `navigate`; `deflect` makes the next one, or the next Back, move the focus instead, whose blur
// runs `jump`, an ordinary `go`. The Back control goes to the URL beneath with `go`, as an authored Back may, and counts
// itself in `closes`; after `anchor`, it goes on to that URL's `#top`, and after `lock` it is disabled. `/ask` and
// `/locked` are sheets, `/locked` closed by none, and `/more/ask` one in the other tab, which `openTab` opens from
// anywhere. `pop` is the app's own `back`, `root` an `open` of the root, and `coverTop` and `coverMoved` push over a
// `replace` of the visit shown. Each route scrolls, with `#far` at its foot.
const SOURCE = `routes nav
  tab home "/"
    a "/a"
    b "/b"
    c "/c"
    ask "/ask"
    locked "/locked"
  tab more "/more"
    x "/more/x"
    moreask "/more/ask"

component Traversals
  state deflect = false
  state anchor = false
  state lockBack = false
  state closes = 0
  action follow(url: string)
    if deflect
      deflect = false
      focus("sink")
    else
      nav = go(nav, url)
  action open(url: string)
    nav = push(nav, url)
  action tab(name: string)
    nav = select(nav, name)
  action back
    closes = closes + 1
    if deflect
      deflect = false
      focus("sink")
    else if anchor
      anchor = false
      nav = match stack(nav).at(-2) { case some(e) => go(go(nav, e.url), e.url + "#top"), case none => nav }
    else
      nav = match stack(nav).at(-2) { case some(e) => go(nav, e.url), case none => nav }
  action deflectNext
    deflect = true
  action anchorNext
    anchor = true
  action lockNext
    lockBack = true
  action pop
    nav = back(nav)
  action toRoot
    nav = open(nav, "/")
  action openTab(url: string)
    nav = open(nav, url)
  action coverTop
    nav = push(replace(nav, "/a#top"), "/b")
  action coverMoved
    nav = push(replace(nav, "/c#top"), "/b")
  action coverDeep
    nav = push(push(replace(nav, "/c"), "/b"), "/a")
  action jump
    nav = go(nav, "/a")
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="back" navigate=follow width="100%" height="100%"
      text nav.tab testId="tab"
      input id="sink" testId="sink"
      button "a" press=open("/a") testId="open-a"
      button "b" press=open("/b") testId="open-b"
      button "c" press=open("/c") testId="open-c"
      button "more" press=tab("more") testId="tab-more"
      button "home" press=tab("home") testId="tab-home"
      button "deflect" press=deflectNext testId="deflect"
      button "anchor" press=anchorNext testId="anchor"
      button "lock" press=lockNext testId="lock"
      button "ask" press=open("/ask") testId="open-ask"
      button "locked" press=open("/locked") testId="open-locked"
      button "x" press=open("/more/x") testId="open-x"
      button "pop" press=pop testId="pop"
      button "root" press=toRoot testId="root"
      button "more ask" press=openTab("/more/ask") testId="open-more-ask"
      button "cover top" press=coverTop testId="cover-top"
      button "cover moved" press=coverMoved testId="cover-moved"
      button "cover deep" press=coverDeep testId="cover-deep"
      text \`\${closes}\` testId="closes"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationPresentation=(e.name == "ask" || e.name == "locked" || e.name == "moreask" ? "modal" : "push") closedby=(e.name == "locked" ? "none" : "any") position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
          header
            h1
              text e.url
            button "Back" id="back" press=back disabled=lockBack testId=\`back-\${e.id}\`
          textarea blur=jump testId=\`field-\${e.id}\`
          column flex=1 min-height=0 overflow-y="auto" testId=\`scroller-\${e.id}\`
            link href="#far" testId=\`far-\${e.id}\`
              text "Far"
            box height=2000 flex-shrink=0
            box id="far" height=100 flex-shrink=0
`;
// The same app with no `navigate` handler: every traversal but an adjacent Back, which presses the Back control, is the
// router's own
const UNHEARD = SOURCE.replace(' navigate=follow', '');
// And with no Back control either: the router owns every traversal, and restores the entry's visit
const BARE = UNHEARD.replace('id="back"', 'id="close"');
// A `navigate` handler and no Back control; and the same with the root's route keyed by name, as a list's often is
const UNCONTROLLED = SOURCE.replace('id="back"', 'id="close"');
const NAMED = UNCONTROLLED.replace('main navigationKey=\`\${top(nav).id}\`', 'main navigationKey=(top(nav).name == "home" ? "home" : \`\${top(nav).id}\`)')
  .replace('column navigationKey=\`\${e.id}\`', 'column navigationKey=(e.name == "home" ? "home" : \`\${e.id}\`)');
// With routes keyed by name, a sheet the app opens by its own state, over `/a` and no visit of the router: `local` with a
// Back control, `bare` with none, `num` with a numeric key matching the underlay's visit id, and `inLoop` placed inside
// `for e in stack(nav)`. `navigates` counts the root's `navigate`.
const LOCAL = UNCONTROLLED
  .replace('  state closes = 0\n', '  state closes = 0\n  state local = false\n  state bare = false\n  state num = false\n  state inLoop = false\n  state navigates = 0\n')
  .replace('  action follow(url: string)\n', '  action follow(url: string)\n    navigates = navigates + 1\n')
  .replace('  action deflectNext\n', '  action openLocal\n    local = true\n  action closeLocal\n    local = false\n  action openBare\n    bare = true\n  action openNum\n    num = true\n  action openInLoop\n    inLoop = true\n  action deflectNext\n')
  .replace('      button "anchor" press=anchorNext testId="anchor"\n', '      button "anchor" press=anchorNext testId="anchor"\n      button "local" press=openLocal testId="open-local"\n      button "bare" press=openBare testId="open-bare"\n      button "num" press=openNum testId="open-num"\n      button "in loop" press=openInLoop testId="open-in-loop"\n      text \`\${navigates}\` testId="navigates"\n')
  .replace('main navigationKey=\`\${top(nav).id}\`', 'main navigationKey=(local ? "local" : (bare ? "bare" : (num ? "2" : (inLoop ? "in-loop" : (top(nav).name == "home" || top(nav).name == "a" ? top(nav).name : \`\${top(nav).id}\`)))))')
  .replace('column navigationKey=\`\${e.id}\`', 'column navigationKey=(e.name == "home" || e.name == "a" ? e.name : \`\${e.id}\`)')
  .replace('            box id="far" height=100 flex-shrink=0\n', '            box id="far" height=100 flex-shrink=0\n        if inLoop and e.name == "a"\n          column navigationKey="in-loop" navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="in-loop-sheet"\n            text "In loop"\n')
  + `      if local
        column navigationKey="local" navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="local-sheet"
          button "Done" id="back" press=closeLocal testId="local-done"
      if bare
        column navigationKey="bare" navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="bare-sheet"
          text "Bare"
      if num
        column navigationKey="2" navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="num-sheet"
          text "Numeric"
`;
// An unrelated inner `match` binding another `Entry` (`first`) while rendering the outer loop entry `e`.
const INNER_MATCH = `routes nav
  tab home "/"
    a "/a"
    ask "/ask"

component InnerMatch
  state observed = ""
  state navigates = 0
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    observed = url
    navigates = navigates + 1
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigationBack="close" navigate=follow width="100%" height="100%" position="relative"
      text nav.tab testId="tab"
      text observed testId="observed"
      text \`\${navigates}\` testId="navigates"
      button "a" press=open("/a") testId="open-a"
      button "ask" press=open("/ask") testId="open-ask"
      column navigationKey="0" position="absolute" inset=0 background-color="#fff" testId="route-0"
        header
          h1
            text "Home"
      for e in stack(nav) key=e.id
        match stack(nav).at(0)
          case some(first)
            if e.name != "home"
              column navigationKey=\`\${e.id}\` navigationPresentation=(e.name == "ask" ? "modal" : "push") position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
                header
                  h2
                    text \`\${e.name}:\${first.name}\`
          case none
`;
// A sheet rendered directly from `derive current = top(nav)` outside any iterator, plus a child component taking `entry: Entry`.
const DERIVED_SHEET = `routes nav
  tab home "/" render=build activate=idle
    a "/a" render=build activate=idle
      ask "/ask" render=build activate=idle
      comp "/comp" render=build activate=idle

component DerivedSheet
  derive current = top(nav)
  state observed = ""
  state navigates = 0
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    observed = url
    navigates = navigates + 1
    nav = go(nav, url)
  view
    main navigationKey=\`\${current.id}\` navigationBack="close" navigate=follow width="100%" height="100%" position="relative"
      text nav.tab testId="tab"
      text observed testId="observed"
      text \`\${navigates}\` testId="navigates"
      button "a" press=open("/a") testId="open-a"
      button "ask" press=open("/ask") testId="open-ask"
      button "comp" press=open("/comp") testId="open-comp"
      for e in stack(nav) key=e.id
        if e.name != "ask" and e.name != "comp"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h1
                text e.name
      if current.name == "ask"
        column navigationKey=\`\${current.id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${current.id}\`
          header
            h2
              text current.name
      if current.name == "comp"
        EntrySheet(entry=current)

component EntrySheet
  props
    entry: Entry
  view
    column navigationKey=\`\${entry.id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${entry.id}\`
      header
        h2
          text entry.name
`;
// A wide split whose local detail carries numeric key `"2"` colliding with a retained visit `/other/b` in an inactive tab.
const SPLIT_COLLISION = `routes nav
  tab home "/"
    a "/a"
  tab other "/other"
    b "/other/b"

component SplitCollision
  state local = false
  state markA = false
  action open(url: string)
    nav = push(nav, url)
  action switchTab(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  action openLocal
    local = true
  action toggleMark
    markA = true
  view
    main navigationKey=(local ? "2" : \`\${top(nav).id}\`) navigationBack="back" navigate=follow width="100%" height="100%" position="relative"
      text nav.tab testId="tab"
      button "a" press=open("/a") testId="open-a"
      button "b" press=open("/other/b") testId="open-b"
      button "home" press=switchTab("home") testId="tab-home"
      button "other" press=switchTab("other") testId="tab-other"
      button "local" press=openLocal testId="open-local"
      button "mark" press=toggleMark testId="mark-a"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=\`\${e.id}\` navigationSplit="split" position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h1
                text "List"
            list flex=1 min-height=0
              link href="/a" aria-current=(markA ? "page" : "") testId="row-a"
                text "A"
              link href="/other/b" testId="row-b"
                text "B"
        else
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h2
                text e.name
      if local
        column navigationKey="2" position="absolute" inset=0 background-color="#fff" testId="local-detail"
          header
            h2
              text "Local"
`;
// A split with a static named root, an inactive keyed preview (so route count exceeds router stack depth), and router
// entries rendered by name (`SPLIT_EXTRA`) or with a visit-keyed sheet over a named detail and refusing handler (`SPLIT_GUARD`).
const splitFixture = ({ keyAskById = false, refuseAsk = false }) => `routes nav
  tab home "/"
    a "/a"
    ask "/ask"

component SplitSheet
  state observed = ""
  state navigates = 0
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    observed = url
    navigates = navigates + 1
    ${refuseAsk ? 'if top(nav).name != "ask"\n      nav = go(nav, url)' : 'nav = go(nav, url)'}
  view
    main navigationKey=(top(nav).name == "home" ? "list" : (${keyAskById ? 'top(nav).name == "ask" ? `${top(nav).id}` : ' : ''}top(nav).name)) navigationBack="close" navigate=follow width="100%" height="100%" position="relative"
      text nav.tab testId="tab"
      text observed testId="observed"
      text \`\${navigates}\` testId="navigates"
      button "a" press=open("/a") testId="open-a"
      button "ask" press=open("/ask") testId="open-ask"
      column navigationKey="list" navigationSplit="split" position="absolute" inset=0 background-color="#fff" testId="route-0"
        header
          h1
            text "List"
      for e in stack(nav) key=e.id
        if e.name != "home"
          column navigationKey=(${keyAskById ? 'e.name == "ask" ? `${e.id}` : e.name' : 'e.name'}) navigationPresentation=(e.name == "ask" ? "modal" : "push") position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h2
                text e.name
      column navigationKey="preview" position="absolute" inset=0 background-color="#fff" testId="preview"
        text "Preview"
`;
const SPLIT_EXTRA = splitFixture({});
const SPLIT_GUARD = splitFixture({ keyAskById: true, refuseAsk: true });
// Value-flow visit resolution: inactive ternary arm, ignoring `fn`, derived composite key, nested pure `fn` helpers
// over the router, `stack(nav).map(e => e)`, conditional `some(current)`/`none` option `match`, and hypothetical
// `top(push(nav, ...))` (direct and derived).
const VISIT_FLOW = `routes nav
  tab home "/"
    a "/a"
      ask "/ask"
      nested "/nested"
      mapped "/mapped"
      opt "/opt"

fn ignoreEntry(e: Entry): string = "editor"
fn keyFor(r: Router): string = \`\${top(r).id}\`
fn sameRouter(r: Router): Router = r

component VisitFlow
  derive current = top(nav)
  derive currentId = \`\${current.id}\`
  derive childKey = \`editor-\${currentId}\`
  derive fake = top(push(nav, "/ask"))
  state mode = ""
  state editing = true
  state showOpt = true
  state observed = ""
  state navigates = 0
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    observed = url
    navigates = navigates + 1
    nav = go(nav, url)
  action show(m: string)
    mode = m
  action toggleEditing
    editing = not editing
  view
    main navigationKey=(mode == "ternary" ? (editing ? "editor" : \`\${top(nav).id}\`) : (mode == "ignore" ? "editor" : (mode == "prefix" ? childKey : (mode == "fake-derive" ? \`\${fake.id}\` : (mode == "fake-direct" ? \`\${top(push(nav, "/ask")).id}\` : \`\${top(nav).id}\`))))) navigationBack="close" navigate=follow width="100%" height="100%" position="relative"
      text nav.tab testId="tab"
      text observed testId="observed"
      text \`\${navigates}\` testId="navigates"
      button "a" press=open("/a") testId="open-a"
      button "ask" press=open("/ask") testId="open-ask"
      button "nested" press=open("/nested") testId="open-nested"
      button "mapped" press=open("/mapped") testId="open-mapped"
      button "opt" press=open("/opt") testId="open-opt"
      button "ternary" press=show("ternary") testId="show-ternary"
      button "ignore" press=show("ignore") testId="show-ignore"
      button "prefix" press=show("prefix") testId="show-prefix"
      button "fake derive" press=show("fake-derive") testId="show-fake-derive"
      button "fake direct" press=show("fake-direct") testId="show-fake-direct"
      button "clear" press=show("") testId="clear-mode"
      button "toggle" press=toggleEditing testId="toggle-editing"
      for e in stack(nav) key=e.id
        if e.name != "ask" and e.name != "nested" and e.name != "mapped" and e.name != "opt"
          column navigationKey=\`\${e.id}\` position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h1
                text e.name
        if mode == "ternary" and e.name == "a"
          column navigationKey=(editing ? "editor" : \`\${e.id}\`) navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="ternary-sheet"
            text "Ternary"
        if mode == "ignore" and e.name == "a"
          column navigationKey=ignoreEntry(e) navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="ignore-sheet"
            text "Ignore"
        if mode == "prefix" and e.name == "a"
          PrefixedSheet(keyText=childKey)
      if current.name == "ask"
        column navigationKey=keyFor(nav) navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${current.id}\`
          header
            h2
              text "Ask"
      if current.name == "nested"
        column navigationKey=\`\${top(sameRouter(sameRouter(nav))).id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${current.id}\`
          header
            h2
              text "Nested"
      for e in stack(nav).map(x => x) key=e.id
        if e.name == "mapped"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${e.id}\`
            header
              h2
                text "Mapped"
      if current.name == "opt"
        column navigationKey=(match (showOpt ? some(current) : none) { case some(e) => \`\${e.id}\`, case none => "" }) navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId=\`route-\${current.id}\`
          header
            h2
              text "Opt"
      if mode == "fake-derive"
        column navigationKey=\`\${fake.id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="fake-derive"
          text "Fake derive"
      if mode == "fake-direct"
        column navigationKey=\`\${top(push(nav, "/ask")).id}\` navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="fake-direct"
          text "Fake direct"

component PrefixedSheet
  props
    keyText: string
  view
    column navigationKey=keyText navigationPresentation="modal" position="absolute" inset=0 background-color="#fff" testId="prefix-sheet"
      text "Prefixed"
`;
// Under a mount: the browser's locations carry `/guide`, the app's do not
const BASES = { 'heard-guide': '/guide/', 'bare-guide': '/guide/' };

let dir, servers = {};
beforeAll(async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..');
  dir = mkdtempSync(resolve(root, 'target/traversal-history-test-'));
  for (const [name, source] of [['heard', SOURCE], ['unheard', UNHEARD], ['bare', BARE], ['uncontrolled', UNCONTROLLED], ['named', NAMED], ['local', LOCAL], ['inner-match', INNER_MATCH], ['derived-sheet', DERIVED_SHEET], ['visit-flow', VISIT_FLOW], ['split-collision', SPLIT_COLLISION], ['split-extra', SPLIT_EXTRA], ['split-guard', SPLIT_GUARD], ['heard-guide', SOURCE], ['bare-guide', BARE]]) {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Traversals', app: { id: 'test.traversals', name: 'Traversals' }, host: { web: BASES[name] ? { base: BASES[name] } : {} } }));
    writeFileSync(resolve(dir, 'app.contract'), source);
    const dist = resolve(dir, name);
    const renderMode = name === 'derived-sheet' ? 'js' : 'none';
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'traversals', '--out', dist, '--render', renderMode], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    servers[name] = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname.replace(/^\/guide(?=\/)/, '');
      const candidate = path.includes('.') ? resolve(dist, path.slice(1)) : path === '/' ? resolve(dist, 'index.html') : resolve(dist, path.slice(1), 'index.html');
      const file = Bun.file(candidate);
      if (await file.exists()) return new Response(file);
      const fallback = Bun.file(resolve(dist, 'index.html'));
      return await fallback.exists() ? new Response(fallback) : new Response('not found', { status: 404 });
    } });
  }
}, 180_000);
afterAll(() => { for (const server of Object.values(servers)) server.stop(true); if (dir) rmSync(dir, { recursive: true, force: true }); });

async function open(engine, app = 'heard', { navigationApi = true, path = null, viewport = { width: 390, height: 700 } } = {}) {
  const browser = await suiteBrowser(engine), context = await browser.newContext({ viewport });
  // A browser without the Navigation API, which knows its entries only by the indices their stamps carry
  if (!navigationApi) await context.addInitScript(() => { Object.defineProperty(window, 'navigation', { value: undefined, configurable: true }); });
  const p = await context.newPage(), errors = [];
  p.on('pageerror', e => errors.push(e.message));
  await p.goto(new URL(path ?? BASES[app] ?? '/', servers[app].url).href);
  await p.waitForFunction(() => document.querySelector('[data-testid^="route-"]') && typeof history.state?.exact === 'number');
  const first = await p.evaluate(() => history.length);
  // The visits shown and the selected tab, the entry's stamp and index, the address, and the entries past the launch's
  const shown = () => p.evaluate(first => ({
    stack: [...document.querySelectorAll('[data-testid^="route-"]')].map(r => Number(r.dataset.testid.slice(6))),
    tab: document.querySelector('[data-testid=tab]').textContent,
    stamp: history.state?.id,
    entry: history.state?.exact,
    at: location.pathname,
    entries: history.length - first,
  }), first);
  // Poll what the page shows until it is `want` (a traversal settles over a popstate and its echo), then compare
  const expectShown = async (want, step) => {
    let seen;
    for (let i = 0; i < 100 && JSON.stringify(seen = await shown()) !== JSON.stringify(want); i++) await p.waitForTimeout(50);
    expect([engine, step, seen]).toEqual([engine, step, want]);
  };
  const press = id => p.evaluate(id => document.querySelector(`[data-testid="${id}"]`).click(), id);
  const go = delta => p.evaluate(delta => history.go(delta), delta);
  const refusals = () => p.evaluate(() => globalThis.exact.journal.filter(line => line.includes('history:') || line.includes('refused')));
  return { p, errors, shown, expectShown, press, go, refusals, close: () => context.close() };
}

/** `/ → /a → /b → /a → /c` by `push`: the visits, root first. */
async function duplicates(page) {
  for (const to of ['a', 'b', 'a', 'c']) await page.press(`open-${to}`);
  const { stack } = await page.shown();
  expect(stack.length).toBe(5);
  return stack;
}

for (const engine of ['chromium', 'webkit']) {
  for (const app of ['heard', 'unheard', 'bare']) {
    engineTest[engine](`${engine}, ${app}: a jump to the first of two visits at one URL returns to that visit, and Forward makes the dropped visits again in place`, async () => {
      const page = await open(engine, app);
      try {
        const [home, a1, b, a2, c] = await duplicates(page);
        await page.expectShown({ stack: [home, a1, b, a2, c], tab: 'home', stamp: c, entry: 4, at: '/c', entries: 4 }, 'pushed');
        await page.go(-3);
        await page.expectShown({ stack: [home, a1], tab: 'home', stamp: a1, entry: 1, at: '/a', entries: 4 }, 'back three');
        // Forward to `/b`'s entry makes its visit again above the first `/a`, in that entry
        await page.go(1);
        const b2 = (await page.shown()).stack[2];
        expect([b2 === b, b2 > c]).toEqual([false, true]);
        await page.expectShown({ stack: [home, a1, b2], tab: 'home', stamp: b2, entry: 2, at: '/b', entries: 4 }, 'forward');
        await page.go(1);
        const a3 = (await page.shown()).stack[3];
        await page.expectShown({ stack: [home, a1, b2, a3], tab: 'home', stamp: a3, entry: 3, at: '/a', entries: 4 }, 'forward again');
        // From the second `/a` straight to the first
        await page.go(-2);
        await page.expectShown({ stack: [home, a1], tab: 'home', stamp: a1, entry: 1, at: '/a', entries: 4 }, 'jump');
        expect([page.errors, await page.refusals()]).toEqual([[], []]);
      } finally { await page.close(); }
    }, 60_000);
  }

  for (const app of ['heard-guide', 'bare-guide']) {
    engineTest[engine](`${engine}, ${app}: under a mount, a jump to the first of two visits at one URL returns to that visit`, async () => {
      const page = await open(engine, app);
      try {
        const [home, a1, b] = await duplicates(page);
        await page.go(-3);
        await page.expectShown({ stack: [home, a1], tab: 'home', stamp: a1, entry: 1, at: '/guide/a', entries: 4 }, 'back three');
        await page.go(1);
        await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 3);
        const b2 = (await page.shown()).stack[2];
        expect(b2).not.toBe(b);
        await page.expectShown({ stack: [home, a1, b2], tab: 'home', stamp: b2, entry: 2, at: '/guide/b', entries: 4 }, 'forward');
        expect([page.errors, await page.refusals()]).toEqual([[], []]);
      } finally { await page.close(); }
    }, 60_000);
  }

  engineTest[engine](`${engine}: after Back two and Forward two, the app's own back steps back to the entry of the visit made again`, async () => {
    const page = await open(engine);
    try {
      for (const to of ['a', 'b', 'c']) await page.press(`open-${to}`);
      const [home, a, b] = (await page.shown()).stack;
      await page.go(-2);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 3 }, 'back two');
      // Forward makes `/b`'s and `/c`'s visits again: their entries stand for the new ids
      await page.go(2);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 4);
      const [, , b2, c2] = (await page.shown()).stack;
      expect(b2).not.toBe(b);
      await page.expectShown({ stack: [home, a, b2, c2], tab: 'home', stamp: c2, entry: 3, at: '/c', entries: 3 }, 'forward two');
      await page.press('pop');
      await page.expectShown({ stack: [home, a, b2], tab: 'home', stamp: b2, entry: 2, at: '/b', entries: 3 }, 'back(nav)');
      await page.go(1);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 4);
      const c3 = (await page.shown()).stack[3];
      await page.expectShown({ stack: [home, a, b2, c3], tab: 'home', stamp: c3, entry: 3, at: '/c', entries: 3 }, 'forward again');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a Back from a sheet opened over another tab closes the sheet there, from the restored source entry`, async () => {
    const page = await open(engine);
    try {
      const closes = () => page.p.evaluate(() => Number(document.querySelector('[data-testid=closes]').textContent));
      await page.press('open-a');
      const [home, a] = (await page.shown()).stack;
      // `open` selects the other tab with the sheet over that tab's root: the entry beneath is the first tab's
      await page.press('open-more-ask');
      const [more, sheet] = (await page.shown()).stack;
      await page.expectShown({ stack: [more, sheet], tab: 'more', stamp: sheet, entry: 2, at: '/more/ask', entries: 2 }, 'the sheet');
      await page.go(-1);
      // The sheet's Back control closes it; the source entry was restored first, so the dismissal is the app's own pop
      await page.expectShown({ stack: [more], tab: 'more', stamp: more, entry: 3, at: '/more', entries: 3 }, 'closed');
      expect([await closes(), page.errors, await page.refusals()]).toEqual([1, [], []]);
      await page.press('tab-home');
      expect((await page.shown()).stack).toEqual([home, a]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a sheet closed by none refuses a Back before the root's navigate, with no Back control`, async () => {
    const page = await open(engine, 'uncontrolled');
    try {
      await page.press('open-locked');
      const [home, sheet] = (await page.shown()).stack;
      await page.go(-1);
      await page.p.waitForFunction(() => globalThis.exact.journal.some(line => line.includes('Back refused')));
      await page.expectShown({ stack: [home, sheet], tab: 'home', stamp: sheet, entry: 1, at: '/locked', entries: 1 }, 'refused');
      expect([(await page.refusals()).length, page.errors]).toEqual([1, []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, bare: a push over a replace of the visit shown moves its entry there, fragment included`, async () => {
    for (const [cover, location] of [['cover-top', '/a#top'], ['cover-moved', '/c#top']]) {
      const page = await open(engine, 'bare');
      try {
        await page.press('open-a');
        const [home, a] = (await page.shown()).stack;
        await page.press(`far-${a}`);
        await page.p.waitForFunction(() => location.hash === '#far');
        await page.press(cover);
        await page.go(-1);
        await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 2);
        await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 2, at: location.split('#')[0], entries: 3 }, cover);
        expect(await page.p.evaluate(() => [location.pathname + location.hash, history.state.url])).toEqual([location, location]);
        expect([page.errors, await page.refusals()]).toEqual([[], []]);
      } finally { await page.close(); }
    }
  }, 60_000);

  // A sheet with no Back control is dismissed by the root's `navigate` with the location beneath, which may refuse
  for (const [app, opens, tab, path] of [['named', ['open-ask'], 'home', '/ask'], ['uncontrolled', ['open-a', 'open-more-ask'], 'more', '/more/ask']]) {
    engineTest[engine](`${engine}, ${app}: a Back that would close a sheet with no Back control goes to the root's navigate, whose refusal stands`, async () => {
      const page = await open(engine, app);
      try {
        for (const id of opens) await page.press(id);
        const { stack, entry, entries } = await page.shown();
        // The handler moves the focus instead of the router
        await page.press('deflect');
        await page.go(-1);
        await page.p.waitForFunction(() => document.activeElement?.dataset.testid === 'sink');
        await page.expectShown({ stack, tab, stamp: stack.at(-1), entry, at: path, entries }, 'refused by the handler');
        expect(page.errors).toEqual([]);
      } finally { await page.close(); }
    }, 60_000);
  }

  engineTest[engine](`${engine}, local: a sheet the app opens over a route keyed by name stays the app's, and calls no navigate`, async () => {
    for (const control of [false, true]) {
      const page = await open(engine, 'local');
      try {
        const shows = () => page.p.evaluate(() => [!!document.querySelector('[data-testid=local-sheet]'), !!document.querySelector('[data-testid=bare-sheet]'), Number(document.querySelector('[data-testid=navigates]').textContent)]);
        await page.press('open-a');
        const at = await page.shown();
        expect(at.at).toBe('/a');
        if (control) {
          // Its own Back control closes it, for Escape and for the browser's Back alike
          await page.press('open-local');
          await page.p.keyboard.press('Escape');
          await page.p.waitForFunction(() => !document.querySelector('[data-testid=local-sheet]'));
          await page.press('open-local');
          await page.go(-1);
          await page.p.waitForFunction(() => !document.querySelector('[data-testid=local-sheet]'));
          await page.expectShown(at, 'closed by its control');
          expect(await shows()).toEqual([false, false, 0]);
        } else {
          // With none, neither closes it, and the browser's entry is put back
          await page.press('open-bare');
          await page.p.keyboard.press('Escape');
          await page.go(-1);
          await page.expectShown(at, 'left open');
          expect(await shows()).toEqual([false, true, 0]);
        }
        expect(page.errors).toEqual([]);
      } finally { await page.close(); }
    }
  }, 60_000);

  engineTest[engine](`${engine}, local: a numeric-keyed local sheet stays local and never calls navigate or pops the router`, async () => {
    const page = await open(engine, 'local');
    try {
      await page.press('open-a');
      const at = await page.shown();
      expect(at.at).toBe('/a');
      await page.press('open-num');
      await page.p.keyboard.press('Escape');
      await page.go(-1);
      await page.expectShown(at, 'left open');
      expect(await page.p.evaluate(() => [!!document.querySelector('[data-testid=num-sheet]'), Number(document.querySelector('[data-testid=navigates]').textContent)])).toEqual([true, 0]);
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, local: a local sheet inside for e in stack(nav) carries no visit and calls no navigate`, async () => {
    const page = await open(engine, 'local');
    try {
      await page.press('open-a');
      const at = await page.shown();
      expect(at.at).toBe('/a');
      await page.press('open-in-loop');
      expect(await page.p.evaluate(() => document.querySelector('[data-testid=in-loop-sheet]')?.getAttribute('data-exact-visit'))).toBe(null);
      await page.p.keyboard.press('Escape');
      await page.go(-1);
      await page.expectShown(at, 'left open');
      expect(await page.p.evaluate(() => [!!document.querySelector('[data-testid=in-loop-sheet]'), Number(document.querySelector('[data-testid=navigates]').textContent)])).toEqual([true, 0]);
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, inner-match: an unrelated inner match does not overwrite the outer loop entry's visit`, async () => {
    const page = await open(engine, 'inner-match');
    try {
      const read = () => page.p.evaluate(() => [document.querySelector('[data-testid=observed]').textContent, Number(document.querySelector('[data-testid=navigates]').textContent)]);
      await page.press('open-a');
      const [home, a] = (await page.shown()).stack;
      await page.press('open-ask');
      const [, , ask] = (await page.shown()).stack;
      expect(await page.p.evaluate(([a, ask]) => [
        document.querySelector(`[data-testid="route-${a}"]`)?.getAttribute('data-exact-visit'),
        document.querySelector(`[data-testid="route-${ask}"]`)?.getAttribute('data-exact-visit'),
      ], [a, ask])).toEqual([String(a), String(ask)]);
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'dismissed to /a by Escape');
      expect(await read()).toEqual(['/a', 1]);
      await page.press('open-ask');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'dismissed to /a by Back');
      expect(await read()).toEqual(['/a', 2]);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, derived-sheet: a sheet keyed from derive current or a component Entry prop agrees across boot and live view and dismisses to /a`, async () => {
    const bootHtml = await (await fetch(new URL('/ask', servers['derived-sheet'].url))).text();
    const bootTag = bootHtml.match(/<[^>]*data-testid="route-2"[^>]*>/)?.[0] ?? '';
    expect(bootTag).toContain('data-exact-visit="2"');
    const deep = await open(engine, 'derived-sheet', { path: '/ask' });
    try {
      expect(await deep.p.evaluate(() => document.querySelector('[data-testid="route-2"]')?.getAttribute('data-exact-visit'))).toBe('2');
      await deep.p.keyboard.press('Escape');
      await deep.p.waitForFunction(() => location.pathname === '/a' && !document.querySelector('[data-testid="route-2"]'));
      const after = await deep.shown();
      expect([after.stack, after.tab, after.stamp, after.at]).toEqual([[0, 1], 'home', 1, '/a']);
      expect(deep.errors).toEqual([]);
    } finally { await deep.close(); }
    const page = await open(engine, 'derived-sheet');
    try {
      const read = () => page.p.evaluate(() => [document.querySelector('[data-testid=observed]').textContent, Number(document.querySelector('[data-testid=navigates]').textContent)]);
      await page.press('open-a');
      const [home, a] = (await page.shown()).stack;
      await page.press('open-ask');
      const [, , ask] = (await page.shown()).stack;
      expect(await page.p.evaluate(id => document.querySelector(`[data-testid="route-${id}"]`)?.getAttribute('data-exact-visit'), ask)).toBe(String(ask));
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'derived sheet Escape');
      expect(await read()).toEqual(['/a', 1]);
      await page.press('open-ask');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'derived sheet Back');
      expect(await read()).toEqual(['/a', 2]);
      // Component-argument Entry (`EntrySheet(entry=current)`).
      await page.press('open-comp');
      const [, , comp] = (await page.shown()).stack;
      expect(await page.p.evaluate(id => document.querySelector(`[data-testid="route-${id}"]`)?.getAttribute('data-exact-visit'), comp)).toBe(String(comp));
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'component Entry Escape');
      expect(await read()).toEqual(['/a', 3]);
      await page.press('open-comp');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'component Entry Back');
      expect(await read()).toEqual(['/a', 4]);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, visit-flow: inactive ternary arms, ignoring helpers, composite keys, and hypothetical routers emit no visit; pure router helpers dismiss to /a`, async () => {
    const page = await open(engine, 'visit-flow');
    try {
      const read = () => page.p.evaluate(() => [document.querySelector('[data-testid=observed]').textContent, Number(document.querySelector('[data-testid=navigates]').textContent)]);
      await page.press('open-a');
      const atA = await page.shown();
      const [home, a] = atA.stack;
      // Local sheets whose key mentions an Entry without evaluating directly to one stay local on Escape and Back.
      for (const [btn, tid] of [['show-ternary', 'ternary-sheet'], ['show-ignore', 'ignore-sheet'], ['show-prefix', 'prefix-sheet'], ['show-fake-derive', 'fake-derive'], ['show-fake-direct', 'fake-direct']]) {
        await page.press(btn);
        expect(await page.p.evaluate(tid => document.querySelector(`[data-testid="${tid}"]`)?.getAttribute('data-exact-visit'), tid)).toBe(null);
        await page.p.keyboard.press('Escape');
        await page.go(-1);
        await page.expectShown(atA, `${tid} stays local`);
        expect(await read()).toEqual(['', 0]);
      }
      // Toggling the ternary updates `data-exact-visit` live between absent and the entry id.
      await page.press('show-ternary');
      await page.press('toggle-editing');
      expect(await page.p.evaluate(() => document.querySelector('[data-testid="ternary-sheet"]')?.getAttribute('data-exact-visit'))).toBe(String(a));
      await page.press('toggle-editing');
      expect(await page.p.evaluate(() => document.querySelector('[data-testid="ternary-sheet"]')?.getAttribute('data-exact-visit'))).toBe(null);
      await page.press('clear-mode');
      // Committed router sheets keyed via `fn keyFor`, nested `sameRouter`, `stack(nav).map`, and conditional
      // `some(current)`/`none` all carry their visit and dismiss to `/a` on Escape and Back.
      let expectedNavigates = 0;
      for (const [btn, label] of [['open-ask', 'fn keyFor'], ['open-nested', 'nested fn'], ['open-mapped', 'mapped stack'], ['open-opt', 'optional match']]) {
        await page.press(btn);
        const [, , id] = (await page.shown()).stack;
        expect(await page.p.evaluate(id => document.querySelector(`[data-testid="route-${id}"]`)?.getAttribute('data-exact-visit'), id)).toBe(String(id));
        await page.p.keyboard.press('Escape');
        await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, `${label} dismissed by Escape`);
        await page.press(btn);
        await page.go(-1);
        await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, `${label} dismissed by Back`);
        expectedNavigates += 2;
        expect(await read()).toEqual(['/a', expectedNavigates]);
      }
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, split-collision: a local split detail with a numeric key never borrows an inactive tab's visit row, while keeping aria-current`, async () => {
    const page = await open(engine, 'split-collision', { viewport: { width: 1280, height: 800 } });
    try {
      const rows = () => page.p.evaluate(() => [
        document.querySelector('[data-testid=row-a]')?.hasAttribute('data-exact-split-row'),
        document.querySelector('[data-testid=row-b]')?.hasAttribute('data-exact-split-row'),
      ]);
      // Visit `/other/b` in the inactive tab (visit 2), then open a local detail keyed `"2"` over `home`'s root list.
      await page.press('tab-other');
      await page.press('open-b');
      await page.press('tab-home');
      await page.press('open-local');
      expect(await page.p.evaluate(() => document.querySelector('[data-testid=local-detail]')?.getAttribute('data-exact-visit'))).toBe(null);
      expect(await rows()).toEqual([false, false]);
      // Authored `aria-current` fallback still selects its row.
      await page.press('mark-a');
      expect(await rows()).toEqual([true, false]);
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, split-extra: an extra static preview route does not stop Escape or Back from dismissing a router-opened named sheet`, async () => {
    const page = await open(engine, 'split-extra');
    try {
      const read = () => page.p.evaluate(() => [document.querySelector('[data-testid=observed]').textContent, Number(document.querySelector('[data-testid=navigates]').textContent)]);
      await page.press('open-a');
      const [home, a] = (await page.shown()).stack;
      await page.press('open-ask');
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'dismissed by Escape');
      expect(await read()).toEqual(['/a', 1]);
      await page.press('open-ask');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'dismissed by Back');
      expect(await read()).toEqual(['/a', 2]);
      // And directly over the static named root ("list", outside `for e in stack(nav)`).
      await page.go(-1);
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 2 }, 'back to list');
      await page.press('open-ask');
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 1 }, 'dismissed over list by Escape');
      await page.press('open-ask');
      await page.go(-1);
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 1 }, 'dismissed over list by Back');
      expect(await read()).toEqual(['/', 5]);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, split-guard: a visit-keyed sheet over a named detail with an extra preview honors navigate refusal`, async () => {
    const page = await open(engine, 'split-guard');
    try {
      const read = () => page.p.evaluate(() => [document.querySelector('[data-testid=observed]').textContent, Number(document.querySelector('[data-testid=navigates]').textContent)]);
      await page.press('open-a');
      await page.press('open-ask');
      const at = await page.shown();
      expect(at.at).toBe('/ask');
      await page.p.keyboard.press('Escape');
      await page.p.waitForFunction(() => Number(document.querySelector('[data-testid=navigates]').textContent) === 1);
      await page.expectShown(at, 'Escape refused');
      expect(await read()).toEqual(['/a', 1]);
      await page.go(-1);
      await page.p.waitForFunction(() => Number(document.querySelector('[data-testid=navigates]').textContent) === 2);
      await page.expectShown(at, 'Back refused');
      expect(await read()).toEqual(['/a', 2]);
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, bare: a replace with two pushes over it moves the shown visit's entry, however deep it now stands`, async () => {
    const page = await open(engine, 'bare');
    try {
      await page.press('open-a');
      const [home, a] = (await page.shown()).stack;
      await page.press('cover-deep');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/c', entries: 2 }, 'back');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: without the Navigation API, a Back after a reload is a step back, which a sheet closed by none refuses`, async () => {
    const page = await open(engine, 'heard', { navigationApi: false });
    try {
      expect(await page.p.evaluate(() => globalThis.navigation)).toBe(undefined);
      await page.press('open-a');
      await page.press('open-locked');
      await page.p.reload();
      await page.p.waitForFunction(() => document.querySelector('[data-testid^="route-"]') && globalThis.exact?.journal);
      const { stack } = await page.shown();
      expect(stack.length).toBe(2);
      await page.go(-1);
      await page.p.waitForFunction(() => globalThis.exact.journal.some(line => line.includes('Back refused')));
      await page.expectShown({ stack, tab: 'home', stamp: stack[1], entry: 2, at: '/locked', entries: 2 }, 'refused');
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, bare: a Forward to a visit retained in an inactive tab returns to that visit`, async () => {
    const page = await open(engine, 'bare');
    try {
      await page.press('open-a');
      const { stack: [home, a] } = await page.shown();
      await page.press('tab-more');
      const { stack: [more] } = await page.shown();
      await page.press('open-x');
      const { stack: [, x] } = await page.shown();
      await page.expectShown({ stack: [more, x], tab: 'more', stamp: x, entry: 3, at: '/more/x', entries: 3 }, 'the other tab');
      await page.go(-2);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 3 }, 'back to the first tab');
      // `/more`'s visit is retained beneath `/more/x`, in the tab now inactive: the router selects it there, by its id
      await page.go(1);
      await page.expectShown({ stack: [more], tab: 'more', stamp: more, entry: 2, at: '/more', entries: 3 }, 'forward');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}, bare: a restored visit keeps the place its entry left, not its fragment's`, async () => {
    const page = await open(engine, 'bare');
    try {
      await page.press('open-a');
      const { stack: [home, a] } = await page.shown();
      const place = () => page.p.evaluate(a => document.querySelector(`[data-testid="scroller-${a}"]`).scrollTop, a);
      // The link to `#far` is one more entry of the visit, scrolled to its foot; the person then scrolls up from there
      await page.press(`far-${a}`);
      await page.p.waitForFunction(a => document.querySelector(`[data-testid="scroller-${a}"]`).scrollTop > 1000, a);
      const left = (await place()) - 300;
      await page.p.evaluate(([a, left]) => { document.querySelector(`[data-testid="scroller-${a}"]`).scrollTop = left; }, [a, left]);
      await page.p.waitForFunction(([a, left]) => document.querySelector(`[data-testid="scroller-${a}"]`).scrollTop === left, [a, left]);
      await page.p.waitForTimeout(100);
      await page.press('open-b');
      await page.go(-1);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 2, at: '/a', entries: 3 }, 'back');
      await page.p.waitForTimeout(300);
      expect(await page.p.evaluate(() => [location.hash, history.state.url])).toEqual(['#far', '/a#far']);
      expect(await place()).toBe(left);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a Back while a sheet is open closes it by its Back control, as Escape does, and keeps Forward`, async () => {
    const page = await open(engine);
    try {
      const closes = () => page.p.evaluate(() => Number(document.querySelector('[data-testid=closes]').textContent));
      await page.press('open-ask');
      const { stack: [home, ask] } = await page.shown();
      await page.go(-1);
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 1 }, 'closed by Back');
      expect(await closes()).toBe(1);
      // Forward opens the sheet again from its entry; Escape then closes it by the same control
      await page.go(1);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 2);
      const [, again] = (await page.shown()).stack;
      expect(again).not.toBe(ask);
      await page.expectShown({ stack: [home, again], tab: 'home', stamp: again, entry: 1, at: '/ask', entries: 1 }, 'forward');
      await page.p.keyboard.press('Escape');
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 1 }, 'closed by Escape');
      expect([await closes(), page.errors, await page.refusals()]).toEqual([2, [], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a sheet closed by none, or a disabled Back control, refuses a Back, and the source entry is restored`, async () => {
    for (const [why, path] of [['closedby', '/locked'], ['disabled', '/ask']]) {
      const page = await open(engine);
      try {
        if (why === 'disabled') await page.press('lock');
        await page.press(why === 'disabled' ? 'open-ask' : 'open-locked');
        const { stack: [home, sheet] } = await page.shown();
        await page.go(-1);
        await page.p.waitForFunction(() => globalThis.exact.journal.some(line => line.includes('Back refused')));
        await page.expectShown({ stack: [home, sheet], tab: 'home', stamp: sheet, entry: 1, at: path, entries: 1 }, why);
        const closes = await page.p.evaluate(() => Number(document.querySelector('[data-testid=closes]').textContent));
        expect([why, closes, (await page.refusals()).length, page.errors]).toEqual([why, 0, 1, []]);
      } finally { await page.close(); }
    }
  }, 60_000);

  engineTest[engine](`${engine}: the app's own back, and an open of the root, step the browser back to the entry's visit and keep Forward`, async () => {
    const page = await open(engine);
    try {
      const [home, a1, b, a2, c] = await duplicates(page);
      await page.press('pop');
      await page.expectShown({ stack: [home, a1, b, a2], tab: 'home', stamp: a2, entry: 3, at: '/a', entries: 4 }, 'back');
      await page.go(1);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 5);
      const c2 = (await page.shown()).stack[4];
      expect(c2).not.toBe(c);
      await page.expectShown({ stack: [home, a1, b, a2, c2], tab: 'home', stamp: c2, entry: 4, at: '/c', entries: 4 }, 'forward');
      await page.press('root');
      await page.expectShown({ stack: [home], tab: 'home', stamp: home, entry: 0, at: '/', entries: 4 }, 'open of the root');
      await page.go(1);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 2);
      const a3 = (await page.shown()).stack[1];
      expect(a3).not.toBe(a1);
      await page.expectShown({ stack: [home, a3], tab: 'home', stamp: a3, entry: 1, at: '/a', entries: 4 }, 'forward again');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a Back across tabs returns to the visit in the entry's tab`, async () => {
    const page = await open(engine);
    try {
      await page.press('open-a');
      await page.press('tab-more');
      await page.press('open-a');
      const { stack: [more, inMore] } = await page.shown();
      await page.go(-2);
      const { stack: [home, a] } = await page.shown();
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 3 }, 'back two');
      // Forward to the other tab's root leaves that tab at its root, and the next makes its `/a` again there
      await page.go(1);
      await page.expectShown({ stack: [more], tab: 'more', stamp: more, entry: 2, at: '/more', entries: 3 }, 'forward');
      await page.go(1);
      const again = (await page.shown()).stack[1];
      expect(again).not.toBe(inMore);
      await page.expectShown({ stack: [more, again], tab: 'more', stamp: again, entry: 3, at: '/a', entries: 3 }, 'forward again');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: an authored Back whose action runs go returns to the entry beneath, by the app bar and the browser`, async () => {
    const page = await open(engine);
    try {
      const [home, a1, b, a2, c] = await duplicates(page);
      // The app bar's Back presses the route's Back control, which runs `go(nav, url)` to the URL beneath
      await page.p.evaluate(c => document.querySelector(`[data-testid="route-${c}"] header`).shadowRoot.querySelector('button').click(), c);
      await page.expectShown({ stack: [home, a1, b, a2], tab: 'home', stamp: a2, entry: 3, at: '/a', entries: 4 }, 'app bar');
      await page.go(-1);
      await page.expectShown({ stack: [home, a1, b], tab: 'home', stamp: b, entry: 2, at: '/b', entries: 4 }, 'browser');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a Back whose press shows the visit beneath at another location is a redirect from the source entry`, async () => {
    const page = await open(engine);
    try {
      await page.press('open-a');
      await page.press('open-b');
      const { stack: [home, a] } = await page.shown();
      // The Back control's action returns to `/a`'s visit, then goes on to its `#top`: that visit, at another location
      await page.press('anchor');
      await page.p.evaluate(() => {
        const go = history.go.bind(history), steps = globalThis.steps = [];
        history.go = delta => { steps.push(delta); go(delta); };
      });
      await page.go(-1);
      // The Back, the source entry restored, then the change mirrored from it: a step back to the entry beneath, which
      // takes the new location
      const settled = () => page.p.evaluate(() => [globalThis.steps, history.state?.url, location.hash]);
      let seen;
      for (let i = 0; i < 40 && JSON.stringify(seen = await settled()) !== JSON.stringify([[-1, 1, -1], '/a#top', '#top']); i++) await page.p.waitForTimeout(50);
      expect(seen).toEqual([[-1, 1, -1], '/a#top', '#top']);
      await page.expectShown({ stack: [home, a], tab: 'home', stamp: a, entry: 1, at: '/a', entries: 2 }, 'redirected');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: a Back a replacement holds settles once, when its action runs`, async () => {
    const page = await open(engine);
    try {
      const [home, a1] = await duplicates(page);
      await page.p.evaluate(() => {
        const held = globalThis.held = [];
        globalThis.__exactDevReplacement = { defer(f) { held.push(f); return true; } };
      });
      await page.go(-3);
      await page.p.waitForFunction(() => globalThis.held.length > 0);
      await page.p.evaluate(() => {
        delete globalThis.__exactDevReplacement;
        for (const f of globalThis.held.splice(0)) f();
      });
      await page.expectShown({ stack: [home, a1], tab: 'home', stamp: a1, entry: 1, at: '/a', entries: 4 }, 'released');
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: changes other inputs make while a Back is held wait their turn, in order`, async () => {
    const page = await open(engine, 'unheard');
    try {
      await page.press('open-a');
      await page.press('open-b');
      const { stack: [home, a, b] } = await page.shown();
      // The Back control's action will move the focus, not the router: the Back's own result is no change
      await page.press('deflect');
      await page.p.evaluate(() => {
        const held = globalThis.held = [];
        globalThis.__exactDevReplacement = { defer(f) { held.push(f); return true; } };
      });
      await page.go(-1);
      await page.p.waitForFunction(() => globalThis.held.length > 0);
      // The runner's own `go`, as a link with no handler makes it, twice while the Back waits: neither is its result
      await page.p.evaluate(() => { exact.goTo('/c'); exact.goTo('/more'); });
      await page.p.evaluate(() => {
        delete globalThis.__exactDevReplacement;
        for (const f of globalThis.held.splice(0)) f();
      });
      const { stack: [more] } = await page.shown();
      await page.expectShown({ stack: [more], tab: 'more', stamp: more, entry: 4, at: '/more', entries: 4 }, 'in order');
      await page.go(-2);
      await page.expectShown({ stack: [home, a, b], tab: 'home', stamp: b, entry: 2, at: '/b', entries: 4 }, 'back two');
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: an action a Back's handler causes runs without the Back's stamp`, async () => {
    const page = await open(engine);
    try {
      const [home, a1, b, a2, c] = await duplicates(page);
      // The handler moves the focus instead of the router; the field's blur runs `go(nav, "/a")` without the Back's
      // stamp, so on the web it follows (pushing a fresh `/a`), not returning to `a1`: the Back is redirected from `c`
      await page.press('deflect');
      await page.p.evaluate(c => document.querySelector(`[data-testid="field-${c}"]`).focus(), c);
      await page.go(-3);
      await page.p.waitForFunction(() => document.querySelectorAll('[data-testid^="route-"]').length === 6);
      const a3 = (await page.shown()).stack[5];
      await page.expectShown({ stack: [home, a1, b, a2, c, a3], tab: 'home', stamp: a3, entry: 5, at: '/a', entries: 5 }, 'redirected');
      expect(page.errors).toEqual([]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: after 59 visits the app bar's Back keeps the address, the stamp and the visit together`, async () => {
    const page = await open(engine);
    try {
      // Chromium keeps 50 entries: the oldest go, and every index moves
      await page.p.evaluate(() => { for (let i = 0; i < 59; i++) document.querySelector(`[data-testid="open-${i % 2 ? 'b' : 'a'}"]`).click(); });
      const { stack } = await page.shown();
      expect(stack.length).toBe(60);
      await page.p.evaluate(top => document.querySelector(`[data-testid="route-${top}"] header`).shadowRoot.querySelector('button').click(), stack[59]);
      const want = { stack: stack.slice(0, 59), tab: 'home', stamp: stack[58], entry: 58, at: '/b' };
      let seen;
      for (let i = 0; i < 100 && JSON.stringify(seen = await page.shown().then(({ entries, ...rest }) => rest)) !== JSON.stringify(want); i++) await page.p.waitForTimeout(50);
      expect([engine, seen]).toEqual([engine, want]);
      // and a browser Back from there steps on
      await page.go(-1);
      await page.p.waitForFunction(id => history.state?.id === id, stack[57]);
      expect((await page.shown()).stack.at(-1)).toBe(stack[57]);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);

  engineTest[engine](`${engine}: after a reload, the app's own back steps back through reconstructed entries and keeps Forward`, async () => {
    const page = await open(engine);
    try {
      await page.press('open-a');
      await page.press('open-b');
      await page.p.waitForFunction(() => location.pathname === '/b');
      await page.p.reload({ waitUntil: 'load' });
      await page.p.waitForFunction(() => globalThis.exact?.ready === true);
      const nav = () => page.p.evaluate(() => [location.pathname, history.length, globalThis.navigation?.currentEntry?.index ?? null]);
      const [path0, len0, idx0] = await nav();
      expect(path0).toBe('/b');
      await page.press('pop');
      await page.p.waitForFunction(() => location.pathname === '/a');
      await page.p.waitForFunction((want) => !globalThis.navigation?.currentEntry || globalThis.navigation.currentEntry.index === want, idx0 - 1);
      const afterFirst = await nav();
      expect([engine, afterFirst]).toEqual([engine, ['/a', len0, idx0 === null ? null : idx0 - 1]]);
      await page.press('pop');
      await page.p.waitForFunction(() => location.pathname === '/');
      await page.p.waitForFunction((want) => !globalThis.navigation?.currentEntry || globalThis.navigation.currentEntry.index === want, idx0 - 2);
      const afterSecond = await nav();
      expect([engine, afterSecond]).toEqual([engine, ['/', len0, idx0 === null ? null : idx0 - 2]]);
      await page.go(1);
      await page.p.waitForFunction(() => location.pathname === '/a');
      expect([engine, await nav()]).toEqual([engine, ['/a', len0, idx0 === null ? null : idx0 - 1]]);
      await page.go(1);
      await page.p.waitForFunction(() => location.pathname === '/b');
      expect([engine, await nav()]).toEqual([engine, ['/b', len0, idx0]]);
      expect([page.errors, await page.refusals()]).toEqual([[], []]);
    } finally { await page.close(); }
  }, 60_000);
}
