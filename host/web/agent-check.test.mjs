// @ref LLP 1116.003 D8 — `check`: what is wrong with the presented screen, in text (scripts/agent-check.mjs judging
// host/web-js/check.js's observations and a capture's pixels): one fixture view per finding class, found on the page in
// each scheme and absent from a page that has none; and a screenshot shows a transition where it ends, unless filmed.
import { afterAll, test, expect } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { open } from '../../scripts/agent.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { checkOp, judge, ratio } from '../../scripts/agent-check.mjs';
import { decodePng, encodePng } from '../../scripts/png.mjs';
import { serveBuildTree } from './serve.mjs';
import { fileURLToPath } from 'node:url';
import { webCompiler } from '../web-js/module.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));
const compiler = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), 'debug', process.platform === 'win32' ? 'contract.exe' : 'contract');

// One view per finding class, each named by its testId; `fits`, `ellipsis`, `covered-card` (a card under a view drawn over
// it), `blob` (a shape holding no text or control that shows) and `grouped` (a list, whose ground is the page's, whatever its role) are what
// must not be found; nor is `veiled-card`, which a half-opaque panel leaves unjudged (`faded`).
const BROKEN = `component CheckFixture
  state on = false
  action toggle
    on = not on
  view
    column testId="root" gap=8 padding=16 accent-color="light-dark(#6652c5, #b5a4ff)"
      text testId="fits" "Fits"
      row testId="card" padding=12 border-radius=12 background-color="-exact-secondary-grouped-background"
        text testId="faint" color="#bbbbbb" "Faint text in a card"
      button testId="go" press=toggle buttonStyle="bordered-prominent"
        text "Go" color="white"
      text testId="clip" width=60 height=20 overflow="hidden" "A long label that will not fit"
      text testId="ellipsis" width=60 white-space="nowrap" overflow="hidden" text-overflow="ellipsis" "A long label with an ellipsis"
      column testId="stage" position="relative" height=60
        button testId="hidden" press=toggle
          text "Under"
        column testId="cover" position="absolute" top=0 left=0 width=300 height=60 background-color="-exact-secondary-background"
      column position="relative" height=60
        column testId="covered-card" position="absolute" top=8 left=8 width=160 height=44 border-radius=8 background-color="-exact-background"
          text testId="covered-line" "Under a cover"
        column position="absolute" top=0 left=0 width=300 height=60 background-color="-exact-secondary-background"
      column testId="blob" width=48 height=48 border-radius=24 background-color="-exact-background" aria-hidden=true
        text visibility="hidden" "Hidden"
      column opacity=0.5 padding=8 background-color="-exact-secondary-background"
        column testId="veiled-card" padding=8 border-radius=8 background-color="-exact-secondary-background"
          text "In a half-opaque panel"
      list testId="grouped" appearance="auto" listStyle="inset-grouped" role="presentation" height=100 flex-shrink=0
        section
          row
            text "In a grouped list"
      row gap=0
        column testId="a" press=toggle width=100 height=44 background-color="-exact-secondary-background"
        column testId="b" press=toggle width=100 height=44 margin-left=-20 background-color="-exact-tertiary-fill"
      row gap=4
        column testId="tiny" press=toggle width=16 height=16 background-color="-exact-secondary-background"
        column testId="tiny2" press=toggle width=16 height=16 background-color="-exact-secondary-background"
      row testId="wide" width=600 height=20 background-color="-exact-secondary-background"
      row testId="options" width=120 gap=4
        button testId="opt-a" press=toggle flex=1 padding="8px 12px"
          text "Fifty"
        button testId="opt-b" press=toggle flex=1 padding="8px 12px"
          text "Seventy five"
      row testId="shares" width=120 gap=4
        column testId="share-a" press=toggle flex=1 padding="8px 12px"
          text "Fifty"
        column testId="share-b" press=toggle flex=1 padding="8px 12px"
          text "Seventy five"
      column testId="swatch" press=toggle width=100 height=100 background-color=(on ? "#ff0000" : "#0000ff") transition="background-color 400ms linear"
`;
// The same kinds of views, as the platform would have them: nothing to find in either scheme.
// Exact's own Badge reads in either scheme: the accent and the system blue as a tint under the label's ink (white on the
// solid system blue is 3.5:1, short of a caption's 4.5:1), red under white ink and green under dark.
const CLEAN = `use Badge from "exact:content"
component CleanFixture
  state n = 0
  action bump
    n = n + 1
  view
    column testId="root" gap=12 padding=16
      text testId="title" font-size="-exact-title2" "A clean screen"
      column testId="card" padding=12 gap=4 border-radius=12 background-color="-exact-secondary-background"
        text testId="line" "Text in the label colour"
        text testId="detail" color="-exact-secondary-label" "Secondary detail"
      button testId="go" press=bump buttonStyle="bordered-prominent"
        text "Go"
      button testId="start" press=bump buttonStyle="tinted" accent-color="-exact-system-green"
        text "Start"
      row gap=8
        button testId="one" press=bump
          text "One"
        button testId="two" press=bump
          text "Two"
      row gap=8 flex-wrap="wrap"
        Badge(label="Accent", tint=some("AccentColor"))
        Badge(label="Swap", tint=some("-exact-system-blue"))
        Badge(label="Cancelled", tint=some("-exact-system-red"))
        Badge(label="Open", tint=some("-exact-system-green"))
        Badge(label="Locked", tint=none)
`;
// LLP 1116.009 D5 (focus-timer, recipe-finder, round 11): a written percentage width and the padding it does not include,
// past what the parent gives it, inside the `scroll` that holds the overflow so nothing else sees it. `card` is the finding;
// each other box is what must not be one: border-box, a width that leaves room, a row's shrinking item, a pager that scrolls on
// purpose, a nowrap readout, a bar and a sheet the platform draws.
const PADDED = `routes nav
  home "/"

component PaddedFixture
  state n = 0
  action bump
    n = n + 1
  view
    main testId="app" navigationKey=\`\${top(nav).id}\` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationScroll="content" position="absolute" inset=0 display="flex" flex-direction="column"
          header display="flex" align-items="center" justify-content="space-between" padding="12px 16px"
            text "Padded" role="heading" aria-level=1
            button press=bump testId="bar-button"
              text "Add"
          scroll id="content" flex=1 min-height=0 testId="scroller"
            column testId="root" padding=16 gap=12
              column testId="card" width="100%" padding=24 background-color="-exact-secondary-background" border-radius=12
                text "Wider than its parent by its padding"
              column testId="boxed" width="100%" padding=24 box-sizing="border-box" background-color="-exact-secondary-background" border-radius=12
                text "Border-box: fits"
              column testId="narrow" width="50%" padding=8 background-color="-exact-secondary-background" border-radius=12
                text "Room to spare"
              row testId="chips" gap=8
                column testId="chip" width="100%" padding=12 background-color="-exact-secondary-background" border-radius=12
                  text "In a row"
              column testId="pager" overflow-x="auto"
                column testId="page" width="100%" padding=12
                  text "Scrolls on purpose"
              text testId="readout" white-space="nowrap" font-size="-exact-title2" "00:25:00"
`;
// LLP 1116.020 D4 (focus-timer and trivia-quiz, round 18): a vertical scroller holds no sideways overflow, though CSS computes
// its x `auto` (a native host's vertical scroll view cuts it at the screen's edge). `count` runs past the screen; a strip that
// scrolls sideways on purpose and a swipe row's snap scroll (LLP 1116.020 D1) hold what lies past their sides.
const SIDEWAYS = `component SidewaysFixture
  view
    column testId="app" height="100vh" display="flex" flex-direction="column"
      scroll flex=1 min-height=0 testId="scroller"
        column padding=16 gap=12
          row testId="count-row" gap=16 align-items="center"
            text "Completed today" flex=1
            text testId="count" white-space="nowrap" "0000000000000000000000000000000000000000"
          scroll testId="strip" overflow-x="auto" overflow-y="hidden"
            row gap=8
              text testId="chip-1" white-space="nowrap" padding=8 "A chip that is long"
              text white-space="nowrap" padding=8 "Another chip that is long"
              text white-space="nowrap" padding=8 "A third chip, past the edge"
          scroll testId="swipe" overflow-x="scroll" overflow-y="hidden" scrollbar-width="none" scroll-snap-type="x mandatory"
            row
              text testId="swipe-content" width="100%" flex-shrink=0 scroll-snap-align="start" padding=12 "A row's content"
              text testId="swipe-action" width=88 flex-shrink=0 scroll-snap-align="end" padding=12 "Delete"
`;
// A column held to the screen's height, its end past the screen's bottom: a line cut by it, a button out of reach.
const TALL = `component TallFixture
  state n = 0
  action bump
    n = n + 1
  view
    column testId="root" height="100vh" overflow="hidden"
      column testId="spacer" height=890 flex-shrink=0
      text testId="cut" flex-shrink=0 "This line straddles the bottom of the screen"
      button testId="unreachable" press=bump flex-shrink=0
        text "Save"
`;
// The same column holding a scroll view: the line straddling the scroll view's end is reached by scrolling, so the column
// above the scroll view cuts nothing (AgentCheckIOS.swift stops at a scroller the same way).
const SCROLLED = `component ScrolledFixture
  view
    column testId="root" height="100vh" overflow="hidden"
      scroll testId="list" flex=1 min-height=0
        column testId="spacer" height=890 flex-shrink=0
        text testId="past" flex-shrink=0 "This line straddles the end of the scroll view"
`;
// A swipe row's action in a column beside a pane, as a wide window's list beside its detail: at rest the snap scroll clips the action
// past the column's edge, where a finger meets the pane, and scrolling the row brings it in (`swipe-delete`, not covered). A box that
// clips and does not scroll leaves its button as unreachable (`shut-delete`).
const SWIPE_BESIDE = `component SwipeBesideFixture
  state n = 0
  action bump
    n = n + 1
  view
    row testId="app" gap=0
      column width=200 flex-shrink=0
        scroll testId="swipe" overflow-x="scroll" overflow-y="hidden" scrollbar-width="none" scroll-snap-type="x mandatory"
          row
            text width="100%" flex-shrink=0 scroll-snap-align="start" padding=12 "A row's content"
            button testId="swipe-delete" press=bump width=88 flex-shrink=0 scroll-snap-align="end" padding=12
              text "Delete"
        column testId="shut" width=200 overflow="hidden"
          row
            text width=200 flex-shrink=0 padding=12 "A shut row"
            button testId="shut-delete" press=bump width=88 flex-shrink=0 padding=12
              text "Delete"
      column width=190 flex-shrink=0
        text testId="pane" "A pane"
`;
// LLP 1116.006 D5: a text judged on the fill under it — its own box's (a rounded bubble, whose corners show the page), a
// bubble column's, the page's — in each scheme; and rows a scroller cuts, overlapping nothing past its edge.
const BUBBLES = `component BubbleFixture
  state n = 0
  action bump
    n = n + 1
  view
    column testId="root" gap=8 padding=16
      text testId="page" "Text on the page"
      text testId="own" padding="8px 12px" border-radius=18 background-color="light-dark(#5856d6, #8e8cf0)" color="white" "Own box"
      column testId="bubble" padding="8px 12px" border-radius=18 background-color="light-dark(#5856d6, #8e8cf0)"
        text testId="in" color="white" "In a bubble"
      text testId="own-light" padding="8px 12px" border-radius=18 background-color="#e9e9eb" color="-exact-label" "Label on a light bubble"
      column testId="light" padding="8px 12px" border-radius=18 background-color="#e9e9eb"
        text testId="dark-ink" color="#1c1c1e" "Dark on light"
      column testId="list" height=100 overflow-y="auto" flex-shrink=0
        column testId="row1" press=bump height=44 flex-shrink=0
          text "Row one"
        column testId="row2" press=bump height=44 flex-shrink=0
          text "Row two"
        column testId="row3" press=bump height=44 flex-shrink=0
          text "Row three"
      row testId="bar" gap=0 flex-shrink=0
        column testId="tab1" press=bump width=100 height=44
          text "One"
        column testId="tab2" press=bump width=100 height=44
          text "Two"
`;

// A reading screen (#392): verses as runs of one paragraph, each a number and its words with a `press`, narrow enough
// that runs wrap and share lines; `nudged` is drawn back over the run before it, and `alone` is the only run of its
// paragraph, so in no sentence.
const VERSES = `component VerseFixture
  state n = 0
  action tap(v: number)
    n = v
  view
    column testId="root" padding=16 width=240
      text testId="chapter"
        text "1 " press=tap(1) testId="number-1" font-weight=700
        text "In the beginning God created the heaven and the\\nearth. " white-space="pre-line" press=tap(1) testId="verse-1"
        text "2 " press=tap(2) testId="number-2" font-weight=700
        text "And the earth was without form, and void; and darkness was upon the face of the deep. " press=tap(2) testId="verse-2"
        text "3 " press=tap(3) testId="number-3" font-weight=700
        text "And God said, Let there be light. " press=tap(3) testId="verse-3"
      text margin-top=24
        text "Light " press=tap(4) testId="before"
        text "dark" press=tap(5) testId="nudged" position="relative" left=-30
      text margin-top=24
        text "4" press=tap(6) testId="alone"
`;

// A toast (#394): an announcement laid over the page while it shows. `toast` lets taps through and lies over the row
// beneath by design; `stuck` takes them, so it covers the button under it and overlaps its label. `low` lets taps
// through and runs past the screen's bottom, which cuts it all the same.
const TOAST = `component ToastFixture
  state n = 0
  action bump
    n = n + 1
  view
    column testId="root" height="100%" position="relative"
      text testId="under" padding=16 "A sentence the toast lies over while it shows"
      button testId="beneath" press=bump margin-top=40
        text "Beneath the stuck one"
      text "Saved" position="absolute" top=16 left=16 right=16 padding=12 border-radius=12 background-color="-exact-secondary-background"
        pointer-events="none" aria-live="polite" testId="toast"
      text "Stuck" position="absolute" top=72 left=16 right=16 padding=12 border-radius=12 background-color="-exact-secondary-background"
        aria-live="polite" testId="stuck"
      text "Past the screen's bottom" position="absolute" left=16 bottom=-24 height=48 pointer-events="none" testId="low"
`;

const fixtures = [];
afterAll(() => { for (const dir of fixtures) rmSync(dir, { recursive: true, force: true }); });

const built = (() => {
  const ready = new Map();
  return (name, source) => {
    if (!ready.has(name)) ready.set(name, (async () => {
      const dir = mkdtempSync(join(tmpdir(), `exact-check-${name}-`));
      fixtures.push(dir);
      const contract = join(dir, 'app.contract'), plan = join(dir, 'app.plan'), dist = join(dir, 'dist');
      writeFileSync(contract, source);
      const compile = spawnSync(compiler, ['build', contract, '-o', plan], { encoding: 'utf8' });
      if (compile.status !== 0) throw new Error(compile.stderr);
      const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'caltrain', '--plan', plan, '--out', dist, '--render', 'none'], { cwd: ROOT, encoding: 'utf8' });
      if (build.status !== 0) throw new Error(build.stderr);
      const server = createServer((request, response) => serveBuildTree(dist, request, response));
      await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
      server.unref();
      return `http://127.0.0.1:${server.address().port}/`;
    })());
    return ready.get(name);
  };
})();

// LLP 1116.012 D3 (contacts, round 14): a row is covered only if nothing scrolls it clear. Four stages, each 300 px: (a) a list
// above an in-flow bar, a row past the list's end whose middle is in the bar's lower half (the fold row, which scrolls up clear);
// (b) the same list under a bar laid over it, with the range to scroll up clear; (c) the bar over a list that scrolls only 6 px, its
// last row under the bar for good; (d) a header over the list's first row at the start, which scrolling can only move further under.
const rows = (id, count, height) => Array.from({ length: count }, (_, i) => `          text testId="${id}-${i}" height=${height} flex-shrink=0 "Row ${i}"`).join('\n');
const FOLDS = `component FoldFixture
  state n = 0
  action bump
    n = n + 1
  view
    column testId="root"
      column testId="stage-a" height=300 flex-shrink=0
        scroll testId="list-a" flex=1 min-height=0
          column
${rows('a', 12, 50)}
        row testId="bar-a" height=57 flex-shrink=0 background-color="-exact-secondary-background"
          text testId="tab-a" "Tab"
      column testId="stage-b" height=300 flex-shrink=0 position="relative"
        scroll testId="list-b" position="absolute" top=0 left=0 right=0 height=300
          column
${rows('b', 12, 50)}
        row testId="bar-b" position="absolute" bottom=0 left=0 right=0 height=57 background-color="-exact-secondary-background"
          text testId="tab-b" "Tab"
      column testId="stage-c" height=300 flex-shrink=0 position="relative"
        scroll testId="list-c" position="absolute" top=0 left=0 right=0 height=300
          column
${rows('c', 6, 51)}
        row testId="bar-c" position="absolute" bottom=0 left=0 right=0 height=57 background-color="-exact-secondary-background"
          text testId="tab-c" "Tab"
      column testId="stage-d" height=300 flex-shrink=0 position="relative"
        scroll testId="list-d" position="absolute" top=0 left=0 right=0 height=300
          column
${rows('d', 12, 50)}
        row testId="bar-d" position="absolute" top=0 left=0 right=0 height=57 background-color="-exact-secondary-background"
          text testId="tab-d" "Tab"
`;

/** testId → the kinds found on it, per scheme: `<control>'s label` findings count as the control's. */
const kinds = (run) => {
  const out = {};
  for (const f of run.findings) { const who = f.node.replace(/'s label .*$/, ''); (out[who] ??= []).push(f.kind); }
  return out;
};

test('judging: WCAG ratios, the floors, a clamp asked for, a reachable cover, the 24 px spacing exception and an invisible card', () => {
  expect(ratio([255, 255, 255], [0, 0, 0])).toBeCloseTo(21, 5);
  expect(ratio([187, 187, 187], [255, 255, 255])).toBeCloseTo(1.92, 2);
  // A 40×20 capture, white, its right half grey with a white 12×12 card drawn on it: a text and a card on white, a card on grey.
  const png = { width: 40, height: 20, data: new Uint8Array(40 * 20 * 4).fill(255) };
  for (let y = 0; y < 20; y++) for (let x = 20; x < 40; x++) if (!(x >= 24 && x < 36 && y >= 4 && y < 16)) png.data.set([128, 128, 128, 255], (y * 40 + x) * 4);
  const obs = (items, extra = {}) => ({ viewport: { w: 40, h: 20 }, scheme: 'light', target: 24, items, ...extra });
  const text = { id: 1, x: 2, y: 2, w: 16, h: 16, text: 'Hi', size: 16, weight: 400 };
  const found = (items, extra) => judge(obs(items, extra), png).map((f) => `${f.kind}:${f.id}`);
  expect(found([{ ...text, fg: [118, 118, 118, 1] }])).toEqual([]); // #767676 on white: 4.54:1
  expect(found([{ ...text, fg: [130, 130, 130, 1] }])).toEqual(['contrast:1']);
  expect(found([{ ...text, fg: [130, 130, 130, 1], size: 24 }])).toEqual([]); // large: 3:1
  expect(found([{ ...text, fg: [130, 130, 130, 1], fgRole: 'secondary-label' }])).toEqual([]); // the platform's own secondary label
  expect(found([{ ...text, fg: [60, 60, 67, 0.3], fgRole: 'tertiaryLabelColor' }])).toEqual([]); // and its tertiary, not judged
  expect(found([{ ...text, fg: [197, 197, 198, 1], inactive: true }])).toEqual([]); // a disabled control's label (WCAG's inactive component)
  expect(found([{ ...text, fg: [60, 60, 67, 0.6] }])).toEqual([]); // the secondary label's value, unnamed (a section footer's), is its
  expect(found([{ ...text, fg: [255, 56, 60, 1] }])).toEqual([]); // the grouped sheet's red (a destructive row's title), UIKit's at 3:1
  expect(found([{ ...text, fg: [0, 0, 0, 1], over: [30, 0], clips: true }])).toEqual(['clipped:1']);
  expect(found([{ ...text, fg: [0, 0, 0, 1], over: [30, 0], clips: true, clamp: true, ellipsis: true }])).toEqual([]);
  // A card on white whose fill is white shows nothing; on grey it shows; with an edge it shows.
  const card = { id: 2, x: 4, y: 4, w: 12, h: 12, fill: [255, 255, 255, 1], radius: 8, fillRole: 'secondary-grouped-background' };
  const invisible = judge(obs([card]), png);
  expect(invisible.map((f) => f.kind)).toEqual(['card']);
  expect(invisible[0].hint).toContain('-exact-secondary-background');
  expect(found([{ ...card, x: 24 }])).toEqual([]);
  expect(found([{ ...card, edge: true }])).toEqual([]);
  // A side is read only where the capture shows the card's fill over what lies outside it. A red card under a white view
  // drawn over it (mapapp's park under its panel) shows white on both sides of its edge: no finding. A fill all but
  // transparent shows the page through it, and is found. A card in a half-opaque ancestor (`faded`) is not judged.
  expect(found([{ ...card, fill: [255, 59, 48, 1] }])).toEqual([]);
  expect(found([{ ...card, fill: [0, 0, 0, 0.01] }])).toEqual(['card:2']);
  expect(found([{ ...card, faded: true }])).toEqual([]);
  // A white card whose box crosses into the grey (a rotated card over a band): the side in the grey shows its edge, and
  // the white-on-white sides do not outweigh it.
  expect(found([{ ...card, x: 10, w: 12 }])).toEqual([]);
  // LLP 1116.010 D2 (trivia, round 12): a card the host says none of is presented (below the viewport, past its scroller's edge) is
  // not judged on the page's pixels there.
  expect(found([{ ...card, vis: { x: 4, y: 20, w: 0, h: 0 } }])).toEqual([]);
  // Two 16 px targets: under 24 px and closer than 24 px apart, both; far apart, neither (WCAG 2.5.8's spacing); the platform's own, never.
  const small = (id, x) => ({ id, x, y: 2, w: 16, h: 16, control: 'press', sized: 'author' });
  expect(found([small(3, 0), small(4, 18)])).toEqual(['target:3', 'target:4']);
  expect(found([small(3, 0), small(4, 30)], { viewport: { w: 60, h: 20 } })).toEqual([]);
  expect(judge(obs([small(3, 0), small(4, 18)], { target: 44 }), png, { host: 'ios' }).length).toBe(2);
  expect(found([{ ...small(3, 0), sized: 'platform' }, { ...small(4, 18), sized: 'platform' }])).toEqual([]);
  // Covered at rest is a finding; the host leaves out what a scroller could move clear.
  expect(found([{ ...small(5, 0), w: 30, h: 30, cover: { by: 9, kind: 'node' } }])).toEqual(['covered:5']);
  // LLP 1116.006 D5: a text on a fill the host found is judged on it, not on the pixels (here white): white on indigo reads,
  // white on a pale indigo does not, and the finding names the fill's owner.
  const white = { ...text, fg: [255, 255, 255, 1] };
  expect(found([white])).toEqual(['contrast:1']);
  expect(found([{ ...white, bg: [88, 86, 214], on: 'own' }])).toEqual([]);
  const pale = judge(obs([{ ...white, bg: [142, 140, 240], on: 7 }]), png);
  expect(pale.map((f) => [f.kind, f.detail.bg, f.detail.on])).toEqual([['contrast', '#8e8cf0', 7]]);
  expect(judge(obs([{ ...white, bg: [142, 140, 240], on: 'own' }]), null).length).toBe(1); // no capture needed
  // LLP 1116.019 D3: UIKit's white on a filled button's teal (2.1:1) is still found, and its hint names the accent, not a label colour.
  const teal = judge(obs([{ ...white, bg: [0, 195, 208], on: 'own', label: true, onAccent: true }]), null);
  expect(teal.map((f) => f.kind)).toEqual(['contrast']);
  expect(teal[0].hint).toContain('leave the accent unsaid');
  // A tinted button's label in a system hue on its own pale fill is UIKit's drawing (the Clock's green Start): not judged. The
  // same green as a text on the page is.
  const green = { ...text, fg: [52, 199, 89, 1], bg: [225, 247, 231], on: 'own', label: true };
  expect(found([{ ...green, tinted: true }])).toEqual([]);
  expect(found([green])).toEqual(['contrast:1']);
  // LLP 1116.020 D7: white on an accent fill that is no button (a sent bubble) is held to a filled button's 3:1: UIKit's blue
  // (3.4:1) reads, a pale accent (the web's dark one, 2.6:1) is found with the accent's hint; on another fill it stays 4.5:1.
  expect(found([{ ...white, bg: [0, 136, 255], on: 'own', onAccentFill: true }])).toEqual([]);
  expect(found([{ ...white, bg: [0, 136, 255], on: 'own' }])).toEqual(['contrast:1']);
  const paleAccent = judge(obs([{ ...white, bg: [104, 165, 254], on: 'own', onAccentFill: true }]), null);
  expect(paleAccent.map((f) => [f.kind, f.detail.need])).toEqual([['contrast', 3]]);
  expect(paleAccent[0].hint).toContain('leave the accent unsaid');
  // White on a fill in a system hue is the platform's pair, as that hue on white is: iOS's badge, the dark scheme's label
  // on its red (3.4:1), is held to 3:1. The same white on a red of the author's own stays 4.5:1.
  expect(found([{ ...white, bg: [255, 66, 69], on: 'own' }], { scheme: 'dark' })).toEqual([]);
  expect(found([{ ...white, bg: [240, 60, 60], on: 'own' }], { scheme: 'dark' })).toEqual(['contrast:1']);
  // Overlap is judged on what is presented of each box: a row its scroller cuts at y = 10 overlaps nothing below.
  const row = { id: 6, x: 0, y: 0, w: 40, h: 20, control: 'press', sized: 'platform' }, tab = { id: 7, x: 0, y: 10, w: 40, h: 20, control: 'press', sized: 'platform' };
  expect(found([row, tab])).toEqual(['overlap:6']);
  expect(found([{ ...row, vis: { x: 0, y: 0, w: 40, h: 10 } }, tab])).toEqual([]);
  // A control observed by its slop alone has no box on the screen for a neighbour's to overlap.
  const outside = { ...tab, x: -16, y: 0, w: 16, h: 16, tapAreaOnly: true, reach: [[0, 0, 12, 16]] };
  const crossing = { ...row, x: -4, y: 4, w: 20, h: 16, reach: [[12, 4, 16, 16], [0, 16, 16, 20]] };
  expect(found([crossing, outside])).toEqual([]);
  // LLP 1116.007 D3.8: what a bar is drawn over is covered, not presented (`vis` empty): a text wholly under it is not judged for
  // contrast, nor a control for size; one partly under it is judged on the fill under the part that shows (here the grey).
  const under = { ...text, fg: [130, 130, 130, 1] };
  expect(found([{ ...under, vis: { x: 2, y: 2, w: 16, h: 0 } }])).toEqual([]);
  expect(found([{ id: 8, x: 0, y: 2, w: 16, h: 16, control: 'press', sized: 'author', vis: { x: 0, y: 2, w: 16, h: 0 } }])).toEqual([]);
  const part = judge(obs([{ ...under, w: 36, vis: { x: 22, y: 2, w: 16, h: 16 } }]), png);
  expect(part.map((f) => [f.kind, f.detail.bg])).toEqual([['contrast', '#808080']]);
  // LLP 1116.007 D3 (unit-converter): the keyboard covers like a bar. A card under it shows the keyboard in the capture, not its
  // edge, so it is not "invisible"; one partly under it is judged on the edges that show.
  expect(found([card], { keyboard: 4 })).toEqual([]); // wholly under the keyboard
  expect(found([card], { keyboard: 10 })).toEqual(['card:2']); // its top half shows, and is white on white
  expect(found([{ ...text, fg: [130, 130, 130, 1] }], { keyboard: 2 })).toEqual([]); // a text under it is not judged for contrast
  expect(found([row, tab], { keyboard: 10 })).toEqual([]); // nor are two controls overlapping beneath it
  // A flex item past its container's side is an overflow of its own (tip-splitter's fifth radio), named for the row it spills.
  const spill = judge(obs([{ id: 9, x: 24, y: 2, w: 20, h: 16, control: 'radio', sized: 'platform', spill: { by: 8, dx: 6 } }], { viewport: { w: 60, h: 20 } }), png);
  expect(spill.map((f) => [f.kind, f.id, f.detail.past, f.detail.of])).toEqual([['overflow', 9, 6, 8]]);
});

// LLP 1115.000 D4: a role known only by its drawn value is read in what its host draws, as the page says it (`palette`).
test('target counts the region a press reaches, including clipped and competing hit slop', async () => {
  const session = await open({ host: 'web', url: await built('hit-slop', `component App
  state taps = 0
  action go
    taps = taps + 1
  view
    column padding=24 gap=16 align-items="flex-start"
      button press=go appearance="none" min-height=36 padding="0px 12px" border-radius=18 -exact-hit-slop="4px 0px" testId="pill"
        text "Edit"
      column press=go width=53 height=36 testId="bare"
      column press=go width=53 height=36 -exact-hit-slop="3px 0px" testId="short"
      column width=53 height=36 overflow="hidden"
        column press=go width=53 height=36 -exact-hit-slop="4px 0px" testId="clipped"
      column press=go width=53 height=36 overflow="hidden" -exact-hit-slop="4px 0px" testId="own-clip"
      column press=go width=36 height=36 -exact-hit-slop="1px 6px 7px 2px" testId="asymmetric"
      row gap=4
        column press=go width=36 height=44 -exact-hit-slop-right="8px" testId="back"
        column press=go width=36 height=44 -exact-hit-slop-left="8px" testId="front"
`) });
  try {
    const obs = await session.op({ op: 'check' });
    const names = new Map((await session.op({ op: 'tree' })).nodes.map(n => [n.id, n.props?.testId]));
    // Use the phone minimum without the web's spacing exception to inspect the measured regions.
    const sizes = Object.fromEntries(judge({ ...obs, target: 44 }, null, { host: 'ios' })
      .filter(f => f.kind === 'target').map(f => [names.get(f.id), f.detail.tap]));
    expect(sizes).toEqual({ bare: [53, 36], short: [53, 42], clipped: [53, 36], 'own-clip': [53, 36], back: [32, 44] });
    expect(judge({ ...obs, target: 44 }, null).filter(f => f.kind === 'target').map(f => names.get(f.id))).toEqual(['back']);
    // A transform scales the clipping ancestor's padding box too.
    await session.carrier.evaluate(`(() => {
      const child = document.querySelector('[data-testid="clipped"]');
      child.parentElement.style.cssText = 'position:relative;overflow:hidden;width:10px;height:16px;box-sizing:content-box;border:solid transparent;border-width:0 5px 0 8px;scale:2;transform-origin:top left';
      child.style.cssText = 'position:absolute;left:-8px;top:0;width:23px;height:16px';
    })()`);
    const scaled = await session.op({ op: 'check' });
    expect(judge({ ...scaled, target: 44 }, null, { host: 'ios' })
      .find(f => f.kind === 'target' && names.get(f.id) === 'clipped').detail.tap).toEqual([20, 32]);
  } finally { await session.close(); }
}, 120_000);

test('check observes tap areas in the viewport even when their boxes are not', async () => {
  const session = await open({ host: 'web', url: await built('tap-area', `component App
  state taps = 0
  action go
    taps = taps + 1
  view
    column position="relative" height=200
      column press=go position="absolute" left=-16 top=20 width=16 height=16 -exact-hit-slop-right="12px" testId="outside"
      column press=go position="absolute" left=14 top=20 width=16 height=16 testId="neighbor"
      column press=go role="" position="absolute" left=100 top=100 width=0 height=0 -exact-hit-slop="22px" testId="point"
      column press=go position="absolute" left=-40 top=60 width=16 height=16 -exact-hit-slop-right="12px" testId="far"
      column position="absolute" left=-16 top=140 width=16 height=16 overflow="hidden"
        column press=go width=16 height=16 -exact-hit-slop-right="12px" testId="cut"
      column position="absolute" left=-200 top=160 width=188 height=16
        column press=go width="100%" padding-left=12 height=16 -exact-hit-slop-right="12px" testId="padded"
      text press=go position="absolute" left=300 top=100 width=0 height=16 -exact-hit-slop="22px" testId="word" "Tap"
`) });
  try {
    const obs = await session.op({ op: 'check' });
    const names = new Map((await session.op({ op: 'tree' })).nodes.map(n => [n.id, n.props?.testId]));
    // `far`'s slop ends before the viewport, and a clipping parent off the screen cuts `cut`'s.
    const controls = obs.items.filter(it => it.control).map(it => ({ ...it, id: names.get(it.id) }));
    expect(controls.map(it => it.id)).toEqual(['outside', 'neighbor', 'point', 'padded', 'word']);
    // The same items as AgentCheckTapAreaIOSTests.swift observes.
    const press = { control: 'press', sized: 'author', tapAreaOnly: true };
    expect(controls[0]).toEqual({ id: 'outside', x: -16, y: 20, w: 16, h: 16, ...press, reach: [[0, 20, 12, 36]] });
    expect(controls[1]).toMatchObject({ x: 14, y: 20, w: 16, h: 16 });
    expect([controls[1].reach, controls[1].tapAreaOnly]).toEqual([undefined, undefined]);
    // An empty role names no kind of control.
    expect(controls[2]).toEqual({ id: 'point', x: 100, y: 100, w: 0, h: 0, ...press, reach: [[78, 78, 122, 122]] });
    // A box its padding pushes past its parent keeps that finding on an item of its own.
    expect(controls[3]).toEqual({ id: 'padded', x: -200, y: 160, w: 200, h: 16, ...press, reach: [[0, 160, 12, 176]] });
    expect(obs.items.filter(it => it.padded).map(it => [names.get(it.id), it.control])).toEqual([['padded', undefined]]);
    // A text with no width is a control too.
    expect(controls[4]).toEqual({ id: 'word', x: 300, y: 100, w: 0, h: 16, ...press, reach: [[278, 78, 322, 138]] });
    // The 2 px gap fails WCAG 2.5.8's spacing exception. The 44 px target needs none, and `padded` stands alone.
    expect(judge(obs, null).map(f => [f.kind, names.get(f.id), f.detail.tap])).toEqual([['overflow', 'padded', undefined], ['target', 'outside', [12, 16]], ['target', 'neighbor', [16, 16]]]);
  } finally { await session.close(); }
}, 120_000);

test('check aligns offscreen control facts with iOS and includes hit-slop in scrollGain', async () => {
  const session = await open({ host: 'web', url: await built('slop-scroll-offscreen', `component App
  state taps = 0
  action go
    taps = taps + 1
  view
    column position="relative" height=200 width=320
      column height=110 width=320 overflow-y="scroll"
        column height=400 width=320 position="relative"
          button press=go position="absolute" left=16 top=100 width=120 height=36 -exact-hit-slop="4px 0px" testId="cut-box" "Pill A"
          button press=go position="absolute" left=160 top=112 width=120 height=36 -exact-hit-slop="4px 0px" testId="cut-slop" "Pill B"
      button press=go disabled=true position="fixed" left=16 top=2000 width=100 height=44 testId="off-disabled" "Off"
      column press=go position="fixed" left=16 top=-24 width=100 height=20 -exact-hit-slop-bottom="10px" testId="off-slop"
`) });
  try {
    const obs = await session.op({ op: 'check' });
    const names = new Map((await session.op({ op: 'tree' })).nodes.map(n => [n.id, n.props?.testId]));
    const byName = name => obs.items.find(it => names.get(it.id) === name && it.control);

    // 1. 36 px pill with 4 px vertical slop cut 10 px into its box -> 14 px reach + 30 px scrollGain = 44 px (no target finding).
    const cutBox = byName('cut-box');
    expect(cutBox.reach).toEqual([[16, 96, 136, 110]]);
    expect(cutBox.scrollGain).toEqual([0, 30]);

    // 2. 36 px pill with 4 px vertical slop whose box starts 2 px below the 110 px port (top slop at 108..110) -> 2 px reach + 42 px scrollGain = 44 px.
    const cutSlop = byName('cut-slop');
    expect(cutSlop.reach).toEqual([[160, 108, 280, 110]]);
    expect(cutSlop.scrollGain).toEqual([0, 42]);
    expect(judge({ ...obs, target: 44 }, null, { host: 'ios' })
      .filter(f => f.kind === 'target' && ['cut-box', 'cut-slop'].includes(names.get(f.id)))).toEqual([]);

    // 3. Offscreen controls observe control kind, sized, and disabled identically to iOS.
    const offDisabled = byName('off-disabled');
    expect(offDisabled).toMatchObject({ control: 'button', sized: 'author', disabled: true, cover: { kind: 'offscreen' } });
    expect(judge(obs, null).filter(f => f.kind === 'covered' && names.get(f.id) === 'off-disabled')).toEqual([]);

    // 4. An offscreen pressable whose slop reaches 6 px into the viewport is `control: 'press', sized: 'author'`.
    const offSlop = byName('off-slop');
    expect(offSlop).toMatchObject({ control: 'press', sized: 'author', cover: { kind: 'offscreen' } });
    expect(offSlop.reach).toEqual([[16, 0, 116, 6]]);
    expect(judge({ ...obs, target: 44 }, null, { host: 'ios' })
      .filter(f => f.kind === 'target' && names.get(f.id) === 'off-slop').length).toBe(1);
  } finally { await session.close(); }
}, 120_000);

test('an interrupted tap region must fit the minimum in one rectangle', () => {
  const item = { id: 1, x: 10, y: 10, w: 36, h: 44, control: 'press', sized: 'author' };
  const finding = reach => judge({ items: [{ ...item, reach }], viewport: { w: 200, h: 200 }, target: 44 },
    null, { host: 'ios' }).find(f => f.kind === 'target');
  // A front control has taken the top-right 10×10. Neither remaining rectangle fits 44×44.
  expect(finding([[10, 10, 44, 20], [10, 20, 54, 54]]).detail.tap.sort((a, b) => a - b)).toEqual([34, 44]);
  // A 44×44 square fits across both adjoining strips.
  expect(finding([[10, 10, 64, 32], [20, 32, 64, 54]])).toBeUndefined();
  expect(finding([]).detail.tap).toEqual([0, 0]);
  const underKeyboard = { ...item, y: 100, vis: { h: 0 }, reach: [[10, 76, 46, 100]] };
  expect(judge({ items: [underKeyboard], target: 44, viewport: { w: 200, h: 200 }, keyboard: 100 }, null, { host: 'ios' })
    .find(f => f.kind === 'target').detail.tap).toEqual([36, 24]);
  const partial = { ...item, w: 16, h: 16, reach: [[10, 10, 26, 20]], scrollGain: [0, 6] };
  const obs = { items: [partial], viewport: { w: 200, h: 200 }, target: 24 };
  expect(judge(obs, null, { host: 'ios' }).find(f => f.kind === 'target').detail.tap).toEqual([16, 10]);
  const clippedPeer = { ...item, id: 2, x: 6, y: 68, w: 24, h: 24, reach: [[6, 68, 30, 70]], scrollGain: [0, 22] };
  expect(judge({ ...obs, items: [{ ...item, x: 13, y: 50, w: 10, h: 10 }, clippedPeer] }, null)
    .filter(f => f.kind === 'target')).toEqual([]);
  const link = { ...item, id: 2, x: 27, w: 20, h: 16, inline: true };
  expect(judge({ ...obs, items: [partial, link] }, null).filter(f => f.kind === 'target').map(f => f.id)).toEqual([1]);
});

test('an ink and a page\'s ground are known by what the page draws each role in', () => {
  const png = { width: 40, height: 20, data: new Uint8Array(40 * 20 * 4).fill(255) };
  const obs = (items, extra = {}) => ({ viewport: { w: 40, h: 20 }, scheme: 'light', target: 24, items, ...extra });
  const text = { id: 1, x: 2, y: 2, w: 16, h: 16, text: 'Hi', size: 16, weight: 400 };
  const found = (items, extra) => judge(obs(items, extra), png).map((f) => `${f.kind}:${f.id}`);
  const card = { id: 2, x: 4, y: 4, w: 12, h: 12, fill: [255, 255, 255, 1], radius: 8, fillRole: 'secondary-grouped-background' };
  // A web page says what it draws each role in (`palette`, check.js): where its red is #c90f1a (3.5:1 on this grey)
  // that red is the platform's, at 3:1, and Apple's red is some author's colour, at 4.5:1. An Apple host that says none
  // (iOS) draws Apple's pairs.
  const onGrey = { ...text, fg: [201, 15, 26, 1], bg: [200, 200, 200], on: 'own' };
  const page = (scheme, roles) => ({ palette: { light: {}, dark: {}, [scheme]: roles } });
  expect(found([onGrey], page('light', { 'system-red': [201, 15, 26, 1] }))).toEqual([]);
  expect(found([onGrey])).toEqual(['contrast:1']);
  expect(found([{ ...text, fg: [255, 56, 60, 1] }], page('light', { 'system-red': [201, 15, 26, 1] }))).toEqual(['contrast:1']);
  // Safari on a Mac draws the secondary label as half black, no pair's value (3.9:1 on white): the page says it is the
  // platform's secondary label, at 3:1.
  const safariSecondary = { ...text, fg: [0, 0, 0, 0.498] };
  expect(found([safariSecondary], page('light', { 'secondary-label': [0, 0, 0, 0.498] }))).toEqual([]);
  expect(found([safariSecondary])).toEqual(['contrast:1']);
  // An ink on the accent may be black: by value alone it is no role, so an author's black text on a dark grey (3.5:1)
  // is held to 4.5:1 there too.
  expect(found([{ ...text, fg: [0, 0, 0, 1], bg: [100, 100, 100], on: 'own' }], { scheme: 'dark', ...page('dark', { AccentColorText: [0, 0, 0, 1] }) })).toEqual(['contrast:1']);
  // The hint knows a plain page by the ground its page draws: #121212 where the page says so, and nobody's in Apple's pairs,
  // whose dark ground is black.
  const night = { width: 40, height: 20, data: new Uint8Array(40 * 20 * 4).map((_, i) => i % 4 === 3 ? 255 : 18) };
  const hint = (extra) => judge(obs([{ ...card, fill: [18, 18, 18, 1] }], { scheme: 'dark', ...extra }), night)[0].hint;
  expect(hint(page('dark', { background: [18, 18, 18, 1] }))).toContain('on a plain page a card is -exact-secondary-background');
  expect(hint({})).not.toContain('on a plain page a card is');
});

// LLP 1116.009 D5: the judge names the cause: the written width, the padding, and the parent it runs past.
test('a padded percentage width past its parent is an overflow that names its cause and its repair', () => {
  const png = { width: 40, height: 20, data: new Uint8Array(40 * 20 * 4).fill(255) };
  const padded = { id: 4, x: 0, y: 2, w: 54, h: 16, padded: { by: 3, dx: 14, pad: 14, width: '100%' } };
  const f = judge({ viewport: { w: 40, h: 20 }, scheme: 'light', target: 24, items: [padded] }, png);
  expect(f.map((x) => [x.kind, x.id, x.detail.past, x.detail.of, x.detail.pad, x.detail.written])).toEqual([['overflow', 4, 14, 3, 14, '100%']]);
  expect(f[0].hint).toContain('border-box');
  // iOS is told no width (the kernel sized the box): the finding names the padding and the parent, and says no width.
  const ios = judge({ viewport: { w: 40, h: 20 }, scheme: 'light', target: 44, items: [{ id: 5, x: 0, y: 2, w: 54, h: 16, padded: { by: 3, dx: 14, pad: 14 } }] }, png, { host: 'ios' });
  expect(ios.map((x) => [x.kind, x.detail.past, x.detail.of, x.detail.pad, x.detail.written, x.detail.unit])).toEqual([['overflow', 14, 3, 14, undefined, 'pt']]);
  // The viewport's own overflow is still there beside it, not instead: the cause is named first, once.
  expect(judge({ viewport: { w: 40, h: 20 }, scheme: 'light', target: 24, items: [{ ...padded, outX: 14 }] }, png)).toHaveLength(1);
});

test('a graphic past the viewport needs fitting or clipping, including one hidden from accessibility', async () => {
  const nodes = new Map([
    [1, { id: 1, type: 'Svg', props: { testId: 'chart' } }],
    [2, { id: 2, type: 'Svg', props: { testId: 'decoration', accessibilityElementsHidden: true } }],
    [3, { id: 3, type: 'Image', props: { testId: 'photo' } }],
    [4, { id: 4, type: 'Control', props: { testId: 'button' } }],
    [5, { id: 5, type: 'Text', props: { testId: 'caption' } }],
  ]);
  const obs = { viewport: { w: 402, h: 874 }, scheme: 'light', target: 44, items: [...nodes.keys()].map((id) => ({
    id, x: 0, y: (id - 1) * 100, w: 420, h: 80, outX: 18, ...(id === 4 ? { control: 'button', sized: 'author' } : id === 5 ? { text: 'Caption' } : {}),
  })) };
  const graphic = 'fit the graphic (`width="100%"`), or clip it in its containing box (`overflow="hidden"`)';
  const layout = 'let it wrap (`flex-wrap: wrap` with a `flex-basis` in rem, `min-width: 0`, `max-width: 100%`), or scroll it inside its own box';
  for (const host of ['web', 'ios']) {
    const found = judge(obs, null, { host, nodes });
    expect(found.map((f) => [f.kind, f.id, f.box, f.detail])).toEqual([...nodes.keys()].map((id) => [
      'overflow', id, [0, (id - 1) * 100, 420, 80], { past: 18, width: 402, unit: host === 'web' ? 'px' : 'pt' },
    ]));
    expect(found.map((f) => f.hint)).toEqual([graphic, graphic, graphic, layout, layout]);
  }
  const png = encodePng({ width: 402, height: 874, data: new Uint8Array(402 * 874 * 4).fill(255) });
  const session = {
    host: 'ios',
    op: async ({ op }) => op === 'check' ? obs : { nodes: [...nodes.values()] },
    carrier: { screenshot: async (path) => writeFileSync(path, png) },
    tagged: (result) => result,
  };
  const run = (await checkOp(session)).check[0];
  expect(run.findings.map((f) => [f.node, f.hint])).toEqual([
    ['chart', graphic], ['decoration', graphic], ['photo', graphic], ['button', layout], ['caption', layout],
  ]);
});

test('two texts drawn over each other run together, unless one stands on the opaque fill of the view laid over the other', () => {
  const vp = { viewport: { w: 200, h: 100 }, scheme: 'light', target: 24 };
  const row = { id: 3, text: 'Row 5', x: 0, y: 40, w: 60, h: 20 }, tab = { id: 7, text: 'Tab', x: 10, y: 45, w: 30, h: 20, on: 6 };
  const kindsOf = (items) => judge({ ...vp, items }, null).map((f) => `${f.id} ${f.kind}`);
  expect(kindsOf([row, tab])).toEqual(['3 overlap']); // no say about what is drawn over what: they run together
  const bar = { by: 6, x: 0, y: 40, w: 200, h: 30 };
  expect(kindsOf([{ ...row, beneath: bar }, { ...tab, solid: true }])).toEqual([]); // the row is under the bar (view 6) the tab's fill is
  expect(kindsOf([{ ...row, beneath: bar }, tab])).toEqual(['3 overlap']); // a see-through bar: the row shows through it
  expect(kindsOf([{ ...row, beneath: { ...bar, by: 9 } }, { ...tab, solid: true }])).toEqual(['3 overlap']); // under something else
  // The tab's label running past its bar's edge meets the row outside the fill: they run together there.
  expect(kindsOf([{ ...row, beneath: { ...bar, x: 20, w: 15 } }, { ...tab, solid: true }])).toEqual(['3 overlap']);
  // A list's section header pinned over its rows as they pass under it (contacts at the largest text size, bake-off r28).
  expect(kindsOf([row, { ...tab, pinned: true }])).toEqual([]);
  expect(judge({ ...vp, items: [{ ...row, control: 'press' }, { ...tab, pinned: true }] }, null)).toEqual([]);
});

test('a run of a paragraph that wraps is judged by its lines, and one drawn over its neighbour still overlaps it', () => {
  const vp = { viewport: { w: 300, h: 200 }, scheme: 'light', target: 24 };
  // "1 In the beginning … earth." ends mid-line; the next run starts there: their boxes meet, their lines do not.
  const one = { id: 1, control: 'press', inline: true, x: 16, y: 16, w: 268, h: 36, lines: [{ x: 30, y: 16, w: 254, h: 18 }, { x: 16, y: 34, w: 120, h: 18 }] };
  const two = { id: 2, control: 'press', inline: true, x: 16, y: 34, w: 268, h: 36, lines: [{ x: 136, y: 34, w: 148, h: 18 }, { x: 16, y: 52, w: 200, h: 18 }] };
  const kindsOf = (items) => judge({ ...vp, items }, null).map((f) => `${f.id} ${f.kind}`);
  expect(kindsOf([one, two])).toEqual([]);
  expect(kindsOf([one, { ...two, lines: [{ x: 120, y: 34, w: 164, h: 18 }, two.lines[1]] }])).toEqual(['1 overlap']); // drawn back over it
  const box = ({ lines, ...it }) => it;
  expect(kindsOf([box(one), box(two)])).toEqual(['1 overlap']); // judged by its box, as before
  // A block control beside it meets only its lines.
  const button = { id: 3, control: 'button', sized: 'author', x: 230, y: 52, w: 60, h: 30 };
  expect(kindsOf([button, two])).toEqual([]);
});

test('a page with every finding class has each found, by testId, in the scheme it shows in; a clean page has none', async () => {
  const session = await open({ host: 'web', url: await built('broken', BROKEN) });
  try {
    const both = await checkOp(session, ['both']);
    const [light, dark] = both.check;
    expect([light.scheme, dark.scheme]).toEqual(['light', 'dark']);
    const l = kinds(light), d = kinds(dark);
    expect(l.clip).toEqual(['clipped']);
    expect(l.hidden).toEqual(['covered']); // its label "Under" is the button's finding, not a second one
    expect(l.a).toEqual(['overlap']);
    expect(l.wide).toEqual(['overflow']);
    expect(l['share-b']).toEqual(['overflow']); // a flex item wider than its row, within the viewport (LLP 1116.007 D3)
    expect(l['share-a']).toBeUndefined();
    // The same row of platform buttons (tip-splitter's radios): in the neutral look a button keeps to its share of the
    // row, so the longer title is cut at its button's edge (LLP 1116 D1's look let the button spill past the row).
    expect(l['opt-b']).toEqual(['clipped']);
    expect(l['opt-a']).toBeUndefined();
    // The page says what it draws each of Exact's roles in, light and dark (Apple's colours, LLP 1115.000 D4): an ink is
    // judged by that palette.
    const { palette } = await session.op({ op: 'check' });
    expect([palette?.light?.['secondary-label'], palette?.dark?.background]).toEqual([[60, 60, 67, 0.6], [0, 0, 0, 1]]);
    expect(l.faint).toEqual(['contrast']);
    expect(l.card).toEqual(['card']);
    // A card under a view drawn over it does not show because of that view, not its fill; a shape holding no text or
    // control is no card.
    expect(l['covered-card']).toBeUndefined();
    expect(l['covered-line']).toEqual(['covered']);
    expect(l.blob).toBeUndefined();
    expect(l['veiled-card']).toBeUndefined(); // its fill is the panel's, but the capture mixes both with the page
    const seen = await session.op({ op: 'check' }), ids = new Map(((await session.op({ op: 'tree' })).nodes ?? []).map((n) => [n.props?.testId, n.id]));
    const observed = (testId) => seen.items.find((it) => it.id === ids.get(testId));
    expect([observed('veiled-card').faded, observed('card').faded]).toEqual([true, undefined]);
    expect(l.tiny).toEqual(['target']);
    expect(l.fits).toBeUndefined();
    expect(l.ellipsis).toBeUndefined(); // an ellipsis the author asked for
    expect(l.go).toBeUndefined(); // white on the light accent reads
    // In dark the card shows and the faint text reads on it; the author's white label on the pale
    // dark accent does not (unsaid, the web picks black there: LLP 1116.003 D3.1).
    expect(d.card).toBeUndefined();
    expect(d.grouped).toBeUndefined(); // its ground is the plain page's colour in dark, under its section's card
    expect(d.faint).toBeUndefined();
    expect(d.go).toEqual(['contrast']);
    expect(both.text).toMatch(/^check web · light: \d+ findings\n/);
    expect(both.text).toContain('go\'s label "Go"');
    // The scheme is put back: the page draws light again.
    expect((await session.op({ op: 'check' })).scheme).toBe('light');
  } finally { await session.close(); }
  const wide = await open({ host: 'web', url: await built('padded', PADDED), size: [390, 844] });
  try {
    const run = (await checkOp(wide, ['light'])).check[0];
    expect(kinds(run)).toEqual({ card: ['overflow'] });
    expect(run.findings[0].detail).toMatchObject({ past: 48, pad: 48, written: '100%' });
    // At every width the parent gives it (the box has no `max-width` to keep it inside a wide window's), and nothing else is found.
    for (const width of [320, 360, 1280]) {
      await wide.resize(width, 844); await wide.clock('settle');
      const at = (await checkOp(wide, ['both'])).check;
      expect(at.map((r) => kinds(r))).toEqual([{ card: ['overflow'] }, { card: ['overflow'] }]);
      expect(at[0].findings[0].detail.past).toBe(48);
    }
  } finally { await wide.close(); }
  const sideways = await open({ host: 'web', url: await built('sideways', SIDEWAYS), size: [390, 844] });
  try {
    const run = (await checkOp(sideways, ['light'])).check[0];
    expect(kinds(run)).toEqual({ count: ['overflow'] });
    expect(run.findings[0].detail.width).toBe(390);
  } finally { await sideways.close(); }
  const beside = await open({ host: 'web', url: await built('swipe-beside', SWIPE_BESIDE), size: [390, 400] });
  try {
    const run = (await checkOp(beside, ['light'])).check[0];
    const covered = Object.fromEntries(run.findings.filter((f) => f.kind === 'covered').map((f) => [f.node, f.kind]));
    expect(covered).toEqual({ 'shut-delete': 'covered' });
  } finally { await beside.close(); }
  const tall = await open({ host: 'web', url: await built('tall', TALL) });
  try {
    const t = kinds((await checkOp(tall, [])).check[0]);
    expect(t).toEqual({ cut: ['clipped'], unreachable: ['covered'] });
  } finally { await tall.close(); }
  const scrolled = await open({ host: 'web', url: await built('scrolled', SCROLLED) });
  try {
    expect(kinds((await checkOp(scrolled, [])).check[0])).toEqual({});
  } finally { await scrolled.close(); }
  // A row under a bar is covered only when no scroller moves it clear (LLP 1116.012 D3): the fold row of a list above an in-flow bar, or
  // under a bar laid over it with the range to scroll by, is not; the last row of a list that scrolls too little, and the first row
  // under a header at the start of its list, are.
  const folds = await open({ host: 'web', url: await built('folds', FOLDS), size: [390, 1300] });
  try {
    const run = (await checkOp(folds, ['light'])).check[0];
    expect(kinds(run)).toEqual({ 'c-5': ['covered'], 'd-0': ['covered'] });
  } finally { await folds.close(); }
  const clean = await open({ host: 'web', url: await built('clean', CLEAN) });
  try {
    const r = await checkOp(clean, ['both']);
    expect(r.check.map((run) => run.findings.map((f) => `${f.kind} ${f.node}`))).toEqual([[], []]);
    expect(r.text.split('\n')).toHaveLength(2);
    expect(r.text).toContain('check web · light: no findings');
  } finally { await clean.close(); }
}, 900000);

test('a text is judged on the fill under it in each scheme, and a row its scroller cuts overlaps nothing past it', async () => {
  const session = await open({ host: 'web', url: await built('bubbles', BUBBLES) });
  try {
    const dir = mkdtempSync(join(tmpdir(), 'exact-check-bubbles-'));
    fixtures.push(dir);
    const [light, dark] = (await checkOp(session, ['both'], { shots: (_, scheme) => join(dir, `${scheme}.png`) })).check;
    expect(kinds(light)).toEqual({}); // white on the indigo bubble reads, though its box's corners show the white page
    expect(kinds(dark)).toEqual({ own: ['contrast'], in: ['contrast'], 'own-light': ['contrast'] }); // on the pale bubbles, not the black page
    const on = (run, id) => run.findings.find((f) => f.node === id)?.detail;
    expect(on(dark, 'own')).toMatchObject({ bg: '#8e8cf0', on: 'own' });
    expect(on(dark, 'in')).toMatchObject({ bg: '#8e8cf0' });
    expect(on(dark, 'own-light')).toMatchObject({ fg: '#ffffff', bg: '#e9e9eb', on: 'own' });
    const obs = await session.op({ op: 'check' }), ids = new Map(((await session.op({ op: 'tree' })).nodes ?? []).map((n) => [n.props?.testId, n.id]));
    const item = (testId, pick = (it) => it.id === ids.get(testId)) => obs.items.find(pick);
    expect(item('in').on).toBe(ids.get('bubble'));
    // Its box's corners alone (round 8's chat bubbles) judged white on the white page.
    const pixels = judge({ ...obs, items: obs.items.map(({ bg, ...it }) => it) }, decodePng(readFileSync(join(dir, 'light.png'))));
    expect(pixels.filter((f) => f.kind === 'contrast').map((f) => f.id)).toEqual([ids.get('own')]);
    expect([item('page').bg, item('page').on]).toEqual([[255, 255, 255], 'page']); // the canvas, which nothing above paints
    expect(item('row3').vis.h).toBeLessThan(item('row3').h); // the list cuts it
    const whole = { ...obs, items: obs.items.map(({ vis, ...it }) => it) }; // judged on its whole box, it overlapped the tabs
    expect(judge(whole, null).filter((f) => f.kind === 'overlap').map((f) => f.id)).toContain(ids.get('row3'));
  } finally { await session.close(); }
}, 900000);

test('pressable runs of a paragraph are targets in a sentence, judged by their lines', async () => {
  const session = await open({ host: 'web', url: await built('verses', VERSES), size: [390, 844] });
  try {
    const obs = await session.op({ op: 'check' }), ids = new Map(((await session.op({ op: 'tree' })).nodes ?? []).map((n) => [n.props?.testId, n.id]));
    const item = (testId) => obs.items.find((it) => it.id === ids.get(testId));
    expect(item('verse-2').lines?.length).toBeGreaterThan(1); // it wraps
    expect(['number-1', 'verse-1', 'verse-2', 'nudged'].map((t) => item(t).inline)).toEqual([true, true, true, true]);
    expect(item('alone').inline).toBeUndefined(); // the only words of its paragraph: no sentence to be in
    const found = judge(obs, null).map((f) => `${[...ids].find(([, id]) => id === f.id)?.[0]} ${f.kind}`);
    // The verses wrap into each other's lines and are drawn once: nothing. The nudged run is drawn over "Light ".
    expect(found.sort()).toEqual(['before covered', 'before overlap']);
    // The break before "earth." leaves room for the second verse on that line, so their boxes overlap even when the font changes.
    const boxes = judge({ ...obs, items: obs.items.map(({ lines, ...it }) => it) }, null).filter((f) => f.kind === 'overlap').map((f) => f.id);
    expect(boxes).toContain(ids.get('verse-1'));
    expect(item('verse-1').cover).toBeUndefined();
  } finally { await session.close(); }
}, 900000);

test('a toast that lets taps through lies over the page by design; one that takes them covers what is under it', async () => {
  const session = await open({ host: 'web', url: await built('toast', TOAST), size: [390, 844] });
  try {
    // Contract has no `fixed`; the page pins `low` to the viewport, where nothing scrolls to what runs past its bottom.
    await session.carrier.evaluate(`[...document.querySelectorAll('#exact-root [data-exact-text]')].find((e) => e.textContent.startsWith('Past the screen')).style.position = 'fixed'`);
    const obs = await session.op({ op: 'check' }), ids = new Map(((await session.op({ op: 'tree' })).nodes ?? []).map((n) => [n.props?.testId, n.id]));
    const item = (testId) => obs.items.find((it) => it.id === ids.get(testId));
    expect([item('toast').overlay, item('stuck').overlay]).toEqual([true, undefined]);
    expect(item('toast').cover).toBeUndefined(); // a hit test passes through it, so cannot say what lies over it
    expect(item('low').cut).toMatchObject({ edge: 'bottom' }); // what lets taps through is still cut by the screen's edge
    const name = (id) => [...ids].find(([, n]) => n === id)?.[0];
    const found = judge(obs, null).map((f) => `${name(f.id) ?? name(f.of)} ${f.kind}${f.detail?.with != null ? ` ${name(f.detail.with)}` : ''}`);
    expect(found.filter((f) => /toast/.test(f))).toEqual([]);
    expect(found).toContain('beneath covered');
    // Without the mark, the toast and the sentence it lies over run together.
    const unmarked = judge({ ...obs, items: obs.items.map(({ overlay, ...it }) => it) }, null).map((f) => `${name(f.id)} ${f.kind} ${name(f.detail?.with)}`);
    expect(unmarked.some((f) => /overlap/.test(f) && /toast/.test(f) && /under/.test(f)), unmarked.join('\n')).toBe(true);
  } finally { await session.close(); }
}, 900000);

test('a screenshot shows a transition where it ends, the clock unmoved; a film\'s frames are the clock\'s', async () => {
  const session = await open({ host: 'web', url: await built('broken', BROKEN) });
  try {
    const dir = mkdtempSync(join(tmpdir(), 'exact-check-shot-'));
    fixtures.push(dir);
    const swatch = (await session.layout('swatch')).node.space.viewport;
    const at = (file) => { const png = decodePng(readFileSync(file)), x = Math.floor(swatch.x + swatch.w / 2), y = Math.floor(swatch.y + swatch.h / 2), i = (y * png.width + x) * 4; return [...png.data.slice(i, i + 3)]; };
    await session.tap('swatch');
    const clock = session.now;
    await session.screenshot(join(dir, 'after.png'));
    const [r, , b] = at(join(dir, 'after.png'));
    expect(r).toBeGreaterThan(240); // red, where the 400 ms transition ends
    expect(b).toBeLessThan(15);
    expect((await session.op({ op: 'tags' })).clock).toBe(clock); // the app's clock did not move for the picture
    await session.clock('settle'); // red now on the clock too
    await session.tap('swatch'); // back toward blue: a film's first frame is where the clock stands, its start
    const film = await session.screenshot(join(dir, 'film.png'), { over: 400, every: 200 });
    const frame = (i) => at(join(film.dir, `${String(i).padStart(3, '0')}-${film.at[i]}ms.png`));
    expect(frame(0)[0]).toBeGreaterThan(240); // still red at the clock it starts on
    expect(frame(1)[0]).toBeLessThan(200); // half way
    expect(frame(2)[2]).toBeGreaterThan(240); // blue where it ends
    // LLP 1116.007 D3.6: after `resize` a screenshot is the new viewport, in its reply as in its pixels.
    await session.resize(390, 844);
    const small = await session.screenshot(join(dir, 'small.png')), png = decodePng(readFileSync(join(dir, 'small.png')));
    expect([small.w, small.h, png.width, png.height]).toEqual([390, 844, 390, 844]);
  } finally { await session.close(); }
}, 900000);

test('folded captions over pictures use captured pixels unless their own fill covers the picture', async () => {
  const source = `component Captions
  view
    column background-color="black" color="white" padding=16 gap=16
      column position="relative" height=48
        image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='400' height='48'%3E%3Cpath fill='%2300ff00' d='M0 0h400v48H0z'/%3E%3C/svg%3E" position="absolute" inset=0 width="100%" height="100%"
        column position="relative" testId="caption"
          text "Caption on a picture"
      column position="relative" height=48
        image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='400' height='48'%3E%3Cpath fill='%2300ff00' d='M0 0h400v48H0z'/%3E%3C/svg%3E" position="absolute" inset=0 width="100%" height="100%"
        column position="relative" background-color="black" testId="opaque-caption"
          text "Caption on its own fill"
`;
  const session = await open({ host: 'web', url: await built('folded-captions', source) });
  try {
    const display = await session.carrier.evaluate(`getComputedStyle(document.querySelector('[data-testid="caption"] [data-exact-text]')).display`);
    expect(display).toBe('contents');
    const ids = new Map((await session.op({ op: 'tree' })).nodes.map(n => [n.props.testId, n.id]));
    const obs = await session.op({ op: 'check' });
    expect(obs.items.find(it => it.text === 'Caption on a picture').bg).toBeUndefined();
    expect(obs.items.find(it => it.text === 'Caption on its own fill')).toMatchObject({ bg: [0, 0, 0], on: ids.get('opaque-caption') });
    const runs = (await checkOp(session, ['both'])).check;
    expect(runs.map(run => run.findings.map(f => [f.text, f.kind]))).toEqual([
      [['Caption on a picture', 'contrast']], [['Caption on a picture', 'contrast']],
    ]);
    for (const run of runs) expect(run.findings[0].detail.bg).toBe('#00ff00');
  } finally { await session.close(); }
}, 120_000);

// Spark's swipe stamps: `pointer-events: none` takes a text out of hit testing, so the scan starts at its card.
test('a text outside hit testing stands on its own fill, and on captured pixels without one', async () => {
  const picture = `"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='400' height='48'%3E%3Cpath fill='%2300ff00' d='M0 0h400v48H0z'/%3E%3C/svg%3E"`;
  const source = `component Stamps
  view
    column background-color="black" color="white" padding=16 gap=16
      column position="relative" height=48
        image ${picture} position="absolute" inset=0 width="100%" height="100%"
        column position="relative" testId="card"
          text testId="stamp" pointer-events="none" background-color="black" "Stamp on its own fill"
      column position="relative" height=48
        image ${picture} position="absolute" inset=0 width="100%" height="100%"
        column position="relative"
          text pointer-events="none" "Stamp on a picture"
`;
  const session = await open({ host: 'web', url: await built('unhit-stamps', source) });
  try {
    const ids = new Map((await session.op({ op: 'tree' })).nodes.map(n => [n.props.testId, n.id]));
    const obs = await session.op({ op: 'check' });
    expect(obs.items.find(it => it.text === 'Stamp on its own fill')).toMatchObject({ bg: [0, 0, 0], on: 'own', solid: true });
    expect(obs.items.find(it => it.text === 'Stamp on a picture').bg).toBeUndefined();
    expect(ids.has('stamp')).toBe(true);
  } finally { await session.close(); }
}, 120_000);

// Spark's card beneath the one being dragged: its name's right corners lie under the top card's white name.
test('a corner another view is drawn over is not read as the ground of the text under it', async () => {
  const source = `component Overdrawn
  view
    column background-color="black" padding=16
      column position="relative" width=300 height=48
        image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='300' height='48'%3E%3Cpath fill='%2300ff00' d='M0 0h300v48H0z'/%3E%3C/svg%3E" position="absolute" inset=0 width="100%" height="100%"
        text position="relative" color="white" font-size=24 "Partly under a card"
        column position="absolute" top=24 left=0 right=0 bottom=0 background-color="white"
        column position="absolute" top=0 left=150 right=0 bottom=0 background-color="white"
`;
  const session = await open({ host: 'web', url: await built('overdrawn', source) });
  try {
    const item = (await session.op({ op: 'check' })).items.find(it => it.text === 'Partly under a card');
    expect(item.bg).toBeUndefined();
    expect(item.drawnOver).toEqual([1, 2, 3]);
    // Its one uncovered corner is no majority: the text is left unjudged, never judged white on white.
    const runs = (await checkOp(session, ['both'])).check;
    expect(runs.map(run => run.findings.filter(f => f.kind === 'contrast'))).toEqual([[], []]);
  } finally { await session.close(); }
}, 120_000);

test('Shared Elements keeps Zoom Close painted, observed and usable after repeated flights in both schemes', async () => {
  if (webCompiler().cmd === 'cargo') throw new Error('build the compiler first: cargo build -p exact-web-js');
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/shared-elements-agent-'));
  let browser, server;
  try {
    const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'shared-elements', '--out', dir, '--render', 'none'], {
      cwd: root, stdout: 'pipe', stderr: 'pipe',
    });
    const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
    expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname, file = Bun.file(resolve(dir, path === '/' ? 'index.html' : path.slice(1)));
      return await file.exists() ? new Response(file) : new Response('not found', { status: 404 });
    } });
    browser = await open({ host: 'web', app: 'shared-elements', url: server.url.href, size: [420, 780] });
    const settle = async () => expect((await browser.clock('settle')).settled).toBe(true);
    const tap = async id => { await browser.tap(id); await settle(); };
    const scheme = async value => { await browser.prefer({ 'prefers-color-scheme': value }); await settle(); };
    await settle();
    for (const appearance of ['light', 'dark', 'light', 'dark']) {
      await scheme(appearance);
      await tap('tab-grid'); await tap('open-p1'); await tap('close');
      await scheme(appearance === 'light' ? 'dark' : 'light');
      await tap('tab-cards'); await tap('card-c1'); await tap('close-card');
      await scheme(appearance);
      await tap('tab-tasks'); await tap('task-t1');
      await tap('tab-zoom'); await tap('zoom-open-p1');
      const button = (await browser.op({ op: 'tree' })).nodes.find(n => n.props.testId === 'zoom-close');
      const bounds = await browser.carrier.evaluate(`(() => {
        const label = document.querySelector('[data-testid="zoom-close"] [data-exact-text]');
        const range = document.createRange(); range.selectNodeContents(label);
        return range.getBoundingClientRect().toJSON();
      })()`);
      const shot = resolve(dir, 'zoom.png');
      await browser.screenshot(shot);
      const png = decodePng(readFileSync(shot));
      let ink = 0;
      for (let y = Math.ceil(bounds.top); y < Math.floor(bounds.bottom); y++) {
        for (let x = Math.ceil(bounds.left); x < Math.floor(bounds.right); x++) {
          const i = (y * png.width + x) * 4;
          if (Math.min(png.data[i], png.data[i + 1], png.data[i + 2]) > 200) ink++;
        }
      }
      expect(ink).toBeGreaterThan(10);
      const checked = await browser.op({ op: 'check' });
      expect(checked.items.some(item => item.text === 'Close' && item.of === button.id)).toBe(true);
      await tap('zoom-close');
      expect((await browser.op({ op: 'tree' })).nodes.some(n => n.props.testId === 'zoom-close')).toBe(false);
    }
    await tap('zoom-open-p1');
    for (const [style, visible] of [
      ['label.style.visibility = "hidden"', false],
      ['button.style.visibility = "hidden"; label.style.visibility = "visible"', true],
      ['button.style.opacity = "0"', false],
      ['button.style.display = "none"', false],
      ['button.style.contentVisibility = "hidden"', false],
      ['button.inert = true', false],
      ['label.style.opacity = "0"', true],
    ]) {
      await browser.carrier.evaluate(`(() => {
        const button = document.querySelector('[data-testid="zoom-close"]'), label = button.querySelector('[data-exact-text]');
        button.style.cssText = ''; button.inert = false; label.style.cssText = '';
        ${style};
      })()`);
      const label = (await browser.op({ op: 'check' })).items.find(item => item.text === 'Close');
      expect(!!label).toBe(visible);
      if (label) expect(label.fg[3]).toBe(1);
    }
  } finally {
    await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);

test('check on the wasm web target names the target and where check runs', async () => {
  const session = { host: 'web', op: async () => { throw Object.assign(new Error('check: unknown op: check'), { reply: { error: 'unknown op: check' } }); } };
  await expect(checkOp(session)).rejects.toThrow('this web build is the wasm target (a game, or `--wasm`), which carries no check; the JS web target and iOS do, so run `agent ios check`');
  const failed = { host: 'web', op: async () => { throw new Error('display failed'); } };
  await expect(checkOp(failed)).rejects.toThrow('display failed');
});

// On the web a sheet's header is a dialog's (docs/recipes/web-look.md): one grid over the whole sheet, its title on top and its
// buttons at its foot. A row resting under the buttons scrolls up clear of them, so it is not covered; the header's own box, which
// spans the sheet, is not what covers it.
const SHEET_FOOT = `routes nav
  home "/"
  edit "/edit"
component SheetFootFixture
  action open
    nav = go(nav, "/edit")
  action back
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "edit"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" navigationScroll="form" position="absolute" inset=0
            header
              button press=back testId="cancel"
                text "Cancel"
              text "Edit Item" role="heading" aria-level=2
              button press=back testId="save"
                text "Save"
            list id="form" appearance="auto" listStyle="inset-grouped" flex=1 min-height=0
              section
                for i in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20] key=i
                  row
                    text \`Row \${i}\` testId=\`row-\${i}\`
        else
          column navigationKey=\`\${e.id}\` position="absolute" inset=0
            header
              text "Home" role="heading" aria-level=1
            button press=open testId="open"
              text "Edit"
`;

test("a row resting under a web sheet's foot buttons scrolls clear of them, so it is not covered", async () => {
  const session = await open({ host: 'web', url: await built('sheet-foot', SHEET_FOOT), size: [402, 874] });
  try {
    await session.tap('open');
    await session.clock('settle');
    const run = (await checkOp(session, ['light'])).check[0];
    expect(kinds(run)).toEqual({});
    // Under the buttons at rest: the row is drawn there, so the check had something to judge.
    const obs = await session.op({ op: 'check' }), ids = new Map(((await session.op({ op: 'tree' })).nodes ?? []).map((n) => [n.props?.testId, n.id]));
    const under = obs.items.find((it) => it.beneath && it.id === ids.get('row-15'));
    expect(under).toBeDefined();
  } finally { await session.close(); }
}, 900000);

const SQUEEZED = `routes nav
  home "/"
    sheet "/sheet"
component SqueezedFixture
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "sheet"
          column navigationKey=\`\${e.id}\` navigationPresentation="modal" navigationDetent="200 large" position="absolute" inset=0 display="flex" flex-direction="column"
            text "Sheet heading" height=300 flex-shrink=0
            list testId="sheet-list" flex=1 min-height=0
              for i in range(40) key=i
                text \`Row \${i}\` padding=16
        else
          scroll navigationKey=\`\${e.id}\` position="absolute" inset=0
            column gap=4
              link href=path("sheet") testId="open"
                text "Open sheet"
              column height=100 flex-shrink=0 display="flex" flex-direction="column"
                text "Fixed" height=100 flex-shrink=0
                scroll testId="sq-scroll" flex=1 min-height=0
                  column
                    for i in range(20) key=i
                      text \`Row \${i}\` padding=16
              column height=100 flex-shrink=0 display="flex" flex-direction="column"
                text "Fixed" height=100 flex-shrink=0
                list testId="sq-list" virtualized=true estimated-item-height=48 flex=1 min-height=0
                  for i in range(20) key=i
                    text \`Row \${i}\` padding=16
              column height=100 flex-shrink=0 display="flex" flex-direction="column"
                text "Fixed" height=100 flex-shrink=0
                list testId="empty" virtualized=true estimated-item-height=48 flex=1 min-height=0
                  for i in range(0) key=i
                    text \`Row \${i}\`
              column height=100 flex-shrink=0 display="flex" flex-direction="column"
                text "Fixed" height=90 flex-shrink=0
                scroll testId="fits" flex=1 min-height=0
                  column height=5
              column height=32 display="flex" flex-direction="column"
                scroll testId="small-rows" flex=1 min-height=0
                  for i in range(8) key=i
                    text "A" height=8
              scroll testId="chips" overflow-x="auto" overflow-y="hidden" height=36 flex-shrink=0
                row gap=8
                  for i in range(20) key=i
                    text \`Chip \${i}\` padding=8 flex-shrink=0
              row testId="tabs" gap=6 padding=4 overflow-x="scroll" flex-shrink=0
                for i in range(20) key=i
                  text \`Tab \${i}\` padding=4 flex-shrink=0
              scroll testId="sized" height=20 flex-shrink=0
                column
                  for i in range(20) key=i
                    text \`Row \${i}\` padding=16
              column display="none"
                column height=100 display="flex" flex-direction="column"
                  text "Fixed" height=100 flex-shrink=0
                  scroll testId="hidden" flex=1 min-height=0
                    column
                      for i in range(20) key=i
                        text \`Row \${i}\` padding=16
              row height=60 flex-shrink=0
                text "Fixed" width="23.5rem" flex-shrink=0
                scroll testId="sq-x" overflow-x="auto" overflow-y="hidden" flex=1 min-width=0
                  row
                    for i in range(20) key=i
                      text \`Chip \${i}\` padding=8 flex-shrink=0
              scroll testId="pager" overflow-x="scroll" overflow-y="hidden" height=100 flex-shrink=0
                row
                  column width="100vw" height=100 flex-shrink=0
                    text "Page one"
                  column width="100vw" height=100 flex-shrink=0 display="flex" flex-direction="column"
                    text "Fixed" height=100 flex-shrink=0
                    scroll testId="off" flex=1 min-height=0
                      column
                        for i in range(20) key=i
                          text \`Row \${i}\` padding=16
`;

test('a scroller squeezed along its axis to less than a row is squeezed; one short on purpose or with nothing past its port is not', async () => {
  const session = await open({ host: 'web', url: await built('squeezed', SQUEEZED), size: [402, 874] });
  try {
    const squeezed = (run) => run.findings.filter((f) => f.kind === 'squeezed').map((f) => f.node).sort();
    const run = (await checkOp(session, ['light'])).check[0];
    expect(squeezed(run)).toEqual(['sq-list', 'sq-scroll', 'sq-x']);
    const list = run.findings.find((f) => f.node === 'sq-list');
    expect(list.detail).toMatchObject({ axis: 'y', port: 0, unit: 'px' });
    expect(list.detail.content).toBeGreaterThan(44);
    expect(run.findings.find(f => f.node === 'sq-x').detail.axis).toBe('x');
    const update = css => session.carrier.evaluate(`document.querySelector('[data-testid="sq-scroll"]').style.cssText = ${JSON.stringify(css)}`);
    // An unrelated ceiling leaves a squeeze. An author-chosen flex basis gives a small port on purpose.
    await update('max-height:600px');
    expect(squeezed((await checkOp(session)).check[0])).toContain('sq-scroll');
    await update('flex:0 0 20px');
    expect(squeezed((await checkOp(session)).check[0])).not.toContain('sq-scroll');
    await update('');
    await session.carrier.evaluate(`(() => {
      const e = document.querySelector('[data-testid="sq-scroll"]');
      e.parentElement.style.cssText = 'width:10px;height:110px';
      e.style.overflowX = 'auto';
      e.firstElementChild.style.width = '800px';
    })()`);
    expect((await checkOp(session)).check[0].findings.filter(f => f.node === 'sq-scroll' && f.kind === 'squeezed').map(f => f.detail.axis).sort()).toEqual(['x', 'y']);
    await session.carrier.evaluate(`(() => {
      const e = document.querySelector('[data-testid="sq-scroll"]');
      for (const node of [e, e.parentElement, e.firstElementChild]) node.style.cssText = '';
    })()`);
    // The same squeezed port disappears under an inert ancestor, a closed disclosure or a clipped, parked page.
    for (const wrap of [
      "const w = document.createElement('div'); w.inert = true",
      "const w = document.createElement('details')",
      "const w = document.createElement('div'); w.style.cssText = 'height:0;width:0;overflow:hidden'",
    ]) {
      await session.carrier.evaluate(`(() => {
        const s = document.querySelector('[data-testid="sq-scroll"]'), group = s.parentElement;
        ${wrap}; group.before(w); w.append(group);
      })()`);
      expect(squeezed((await checkOp(session)).check[0])).not.toContain('sq-scroll');
      await session.carrier.evaluate(`(() => {
        const group = document.querySelector('[data-testid="sq-scroll"]').parentElement;
        group.parentElement.replaceWith(group);
      })()`);
    }
    await session.prefer({ 'root-font-size': 53 });
    await session.clock('settle');
    expect(squeezed((await checkOp(session, ['light'])).check[0])).toEqual(['sq-list', 'sq-scroll']);
    await session.prefer({ 'root-font-size': 16 });
    await session.tap('open');
    expect(squeezed((await checkOp(session)).check[0])).toEqual([]);
    await session.clock('settle');
    expect(squeezed((await checkOp(session, ['light'])).check[0])).toEqual([]);
  } finally { await session.close(); }
}, 900000);

const MODAL_DIALOGS = `component ModalDialogsFixture
  action openFirst
    showModal("first")
  action openSecond
    showModal("second")
  action closeFirst
    close("first")
  action closeSecond
    close("second")
  action noop
    let _ = 1
  view
    column testId="root" gap=12 padding=16
      text testId="page-title" "Background page"
      button testId="open-first" press=openFirst
        text "Open first"
      button testId="open-second" press=openSecond
        text "Open second"
      row gap=4
        column testId="bg-tiny" press=noop width=16 height=16 background-color="-exact-secondary-background"
        column testId="bg-tiny2" press=noop width=16 height=16 background-color="-exact-secondary-background"
      dialog id="first" testId="first-dialog" margin=0 width="100%" height="100%" max-width="100%" max-height="100%" box-sizing="border-box" padding=24 background-color="-exact-background" border-width=0
        column gap=12
          text testId="first-title" "First modal"
          button testId="first-open-second" press=openSecond
            text "Open second from first"
          button testId="first-close" press=closeFirst
            text "Close first"
      dialog id="second" testId="second-dialog" margin=0 width="100%" height="100%" max-width="100%" max-height="100%" box-sizing="border-box" padding=24 background-color="-exact-background" border-width=0
        column gap=12
          text testId="second-title" "Second modal"
          button testId="second-open-first" press=openFirst
            text "Open first from second"
          button testId="second-close" press=closeSecond
            text "Close second"
`;

test('check judges only the topmost open modal dialog and ignores inert content beneath it', async () => {
  const session = await open({ host: 'web', url: await built('modal-dialogs', MODAL_DIALOGS), size: [390, 844] });
  try {
    // Closed: background defects are reported.
    const closed = (await checkOp(session, ['light'])).check[0];
    expect(closed.findings.some(f => f.node === 'bg-tiny' && f.kind === 'target')).toBe(true);

    // First modal open: background page is inert and produces no findings.
    await session.tap('open-first');
    await session.clock('settle');
    const first = (await checkOp(session, ['light'])).check[0];
    expect(first.findings).toEqual([]);

    // Second modal stacked over first (later in DOM order): first modal is inert behind second.
    await session.tap('first-open-second');
    await session.clock('settle');
    const stacked = (await checkOp(session, ['light'])).check[0];
    expect(stacked.findings).toEqual([]);
    const stackedObs = await session.op({ op: 'check' });
    const tree = await session.tree();
    const byId = new Map(tree.nodes.map(n => [n.id, n.props?.testId]));
    const observed = new Set(stackedObs.items.map(it => byId.get(it.id)).filter(Boolean));
    expect(observed.has('second-title')).toBe(true);
    expect(observed.has('first-title')).toBe(false);
    expect(observed.has('page-title')).toBe(false);

    // Reverse DOM order: open second first, then open first on top of second.
    await session.tap('second-close');
    await session.tap('first-close');
    await session.clock('settle');
    await session.tap('open-second');
    await session.tap('second-open-first');
    await session.clock('settle');
    const reversed = (await checkOp(session, ['light'])).check[0];
    expect(reversed.findings).toEqual([]);
    const reversedObs = await session.op({ op: 'check' });
    const reversedSeen = new Set(reversedObs.items.map(it => byId.get(it.id)).filter(Boolean));
    expect(reversedSeen.has('first-title')).toBe(true);
    expect(reversedSeen.has('second-title')).toBe(false);
    expect(reversedSeen.has('page-title')).toBe(false);
  } finally { await session.close(); }
}, 120000);

// #4169: CSS Text 3 §4.1.3 hangs preserved trailing spaces, tabs and ideographic spaces at line ends under
// `white-space: pre-wrap` without overflowing the box; real visible overflow must still report `clipped`.
test('pre-wrap hanging trailing spaces are not clipped, while real visible overflow still is', async () => {
  const webDir = resolve(ROOT, 'host/web'), webJsDir = resolve(ROOT, 'host/web-js');
  const html = `<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1"><style>
    html { font-size: 53px; font-family: -apple-system, BlinkMacSystemFont, sans-serif; }
    body { margin: 0; background: #fff; color: #10201c; }
    .col { display: flex; flex-direction: column; padding: 4px 22px; }
    .bubble { max-width: 86%; padding: 10px 15px; border-radius: 20px; box-sizing: border-box; }
    .chat { display: block; font-size: ${16 / 17}rem; line-height: 1.4375; white-space: pre-wrap; overflow-wrap: break-word; }
    .box { width: 120px; font-size: 20px; line-height: 1.4; white-space: pre-wrap; }
    .clip { overflow: hidden; }
  </style><div id="exact-root">
    <div class="col" style="align-items:flex-end"><div class="bubble" style="background:#245c46"><span data-exact-text id="mine" class="chat" style="color:#fff">What should I look for on the sugar kelp?</span></div></div>
    <div class="col" style="align-items:flex-start"><div class="bubble" style="background:#e9e9eb"><span data-exact-text id="theirs" class="chat">Hold it up to the light and look for the ruffled edge.</span></div></div>
    <div data-exact-text id="soft-spaces" class="box">hello world          next</div>
    <div data-exact-text id="soft-tabs" class="box">hello world\t\t\tnext</div>
    <div data-exact-text id="soft-u3000" class="box">hello world\u3000\u3000\u3000\u3000\u3000next</div>
    <div data-exact-text id="hard-spaces" class="box">hello world          \nnext          </div>
    <div data-exact-text id="clipped-prewrap" class="box clip">hello world          next</div>
    <div id="clip-wrap" class="clip" style="width:120px"><div data-exact-text id="parent-clip" class="box">hello world          next</div></div>
    <div id="folded-wrap" class="clip" style="width:120px;font-size:20px;line-height:1.4"><span data-exact-text id="folded-prewrap" style="display:contents;white-space:pre-wrap">hello world          next</span></div>
    <div data-exact-text id="spans-prewrap" class="box"><span>hello world</span><span>          </span><span>next</span></div>
    <div data-exact-text id="nested-prewrap" class="box" style="white-space:normal"><span style="white-space:pre-wrap">hello world          next</span></div>
    <div data-exact-text id="leading-tabs" class="box">\t\t\t\thello</div>
    <div data-exact-text id="rtl-prewrap" class="box" dir="rtl">hello world          next</div>
    <div data-exact-text id="align-right" style="width:268px;font-size:49.88px;line-height:1.4;white-space:pre-wrap;text-align:right">What should I look for on the sugar kelp?</div>
    <div data-exact-text id="align-center" style="width:268px;font-size:49.88px;line-height:1.4;white-space:pre-wrap;text-align:center">What should I look for on the sugar kelp?</div>
    <div data-exact-text id="over-word" class="box">supercalifragilisticexpialidocious</div>
    <div data-exact-text id="over-word-clip" class="box clip">supercalifragilisticexpialidocious</div>
    <div data-exact-text id="over-mixed" class="box">hello world          supercalifragilisticexpialidocious</div>
    <div data-exact-text id="over-rtl" class="box" dir="rtl">supercalifragilisticexpialidocious</div>
    <div data-exact-text id="over-nbsp" class="box">hello world\u00a0\u00a0\u00a0\u00a0\u00a0\u00a0\u00a0\u00a0\u00a0\u00a0next</div>
    <div data-exact-text id="over-height" class="box" style="height:20px">hello world next</div>
    <div data-exact-text id="over-pre" class="box" style="white-space:pre">hello world this overflows</div>
    <div data-exact-text id="over-nested-pre" class="box"><span style="white-space:pre">hello world this overflows</span></div>
    <div data-exact-text id="over-nowrap" class="box" style="white-space:nowrap">hello world this overflows</div>
    <div data-exact-text id="over-atomic" class="box">hi <span style="display:inline-block;width:140px;height:16px"></span></div>
    <div data-exact-text id="over-img" class="box">hi <img width="140" height="16" alt="" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"></div>
    <div data-exact-text id="over-inline-pad" class="box"><span style="padding:0 12px;border:2px solid #000">hello world          </span>next</div>
  </div>`;
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response(html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
    if (path === '/navigation.js') return new Response(Bun.file(resolve(webDir, 'navigation.js')), { headers: { 'content-type': 'text/javascript' } });
    if (path.startsWith('/navigation/')) return new Response(Bun.file(resolve(webDir, path.slice(1))), { headers: { 'content-type': 'text/javascript' } });
    for (const base of [webJsDir, webDir]) {
      const file = resolve(base, path.slice(1));
      if (existsSync(file)) return new Response(Bun.file(file), { headers: { 'content-type': 'text/javascript' } });
    }
    return new Response('', { status: 404 });
  } });
  const browser = await suiteBrowser('chromium');
  const page = await browser.newPage({ viewport: { width: 390, height: 2600 } });
  try {
    await page.goto(server.url.href);
    const obs = await page.evaluate(async () => {
      const { observe } = await import('/check.js');
      const views = new Map([...document.querySelectorAll('#exact-root [id]')].map((el) => [el.id, el]));
      return observe(views);
    });
    const clipped = judge(obs, null).filter((f) => f.kind === 'clipped').map((f) => f.id).sort();
    expect(clipped).toEqual([
      'over-atomic', 'over-height', 'over-img', 'over-inline-pad', 'over-mixed',
      'over-nbsp', 'over-nested-pre', 'over-nowrap', 'over-pre', 'over-rtl', 'over-word', 'over-word-clip',
    ]);
    // Every fitting pre-wrap bubble keeps its ink inside its box, not past the hanging space.
    for (const id of ['mine', 'theirs', 'soft-spaces', 'soft-tabs', 'soft-u3000', 'hard-spaces', 'clipped-prewrap', 'parent-clip', 'folded-prewrap', 'spans-prewrap', 'nested-prewrap', 'leading-tabs', 'rtl-prewrap', 'align-right', 'align-center']) {
      const it = obs.items.find((x) => x.id === id);
      expect(it, id).toBeDefined();
      expect(it.over, id).toBeUndefined();
      expect(it.cut, id).toBeUndefined();
      if (it.ink) {
        expect(it.ink.x, id).toBeGreaterThanOrEqual(it.x - 0.5);
        expect(it.ink.x + it.ink.w, id).toBeLessThanOrEqual(it.x + it.w + 0.5);
      }
    }
  } finally {
    await page.close();
    server.stop(true);
  }
}, 30_000);
