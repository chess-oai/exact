// #3243, LLP 1084.000 D1–D6: on the web, `host/web/neutral.css` hides a forward
// chevron inside a link, pressable or list row only when Contract marked it
// `data-rowdisclosure="semantic"` (keeping the sole-child button/pressable
// exception and leaving every other selector untouched).
import { afterAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { decodePng } from '../../../scripts/png.mjs';
import { withLook } from '../look.mjs';
import { serveBuildTree } from '../serve.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const WEB = resolve(import.meta.dir, '..');
const engineTest = await engineTests(['chromium', 'firefox', 'webkit']);

const SYMBOLS = [
  ['fwd', 'symbol:forward-chevron', true],
  ['sf-fwd', 'symbol:sf/chevron.forward', true],
  ['sf-right', 'symbol:sf/chevron.right', true],
  ['star', 'symbol:star', false],
];
const WRAPPERS = ['link', 'button', 'pressable', 'bare'];
const PLACEMENTS = ['alone-titled', 'alone-only', 'beside-button', 'beside-button-titled'];
const CONTEXTS = ['list', 'grouped', 'outside'];

// Build the 234-row matrix across symbols, wrappers, placements, contexts and
// `disclosure` modes (`unsaid` everywhere, plus `"always"` where Contract marks it).
function generateRows() {
  const rows = [];
  for (const context of CONTEXTS) {
    for (const placement of PLACEMENTS) {
      for (const wrapper of WRAPPERS) {
        if (placement === 'beside-button-titled' && wrapper === 'bare') continue;
        for (const [symKey, symSrc, isChevron] of SYMBOLS) {
          const contractMarks = isChevron
            && context !== 'outside'
            && (placement === 'alone-titled' || placement === 'alone-only' || wrapper === 'bare');
          const modes = contractMarks ? ['unsaid', 'always'] : ['unsaid'];
          for (const disclosure of modes) {
            const id = `${context}-${placement}-${wrapper}-${symKey}-${disclosure}`;
            const expectedMark = contractMarks ? (disclosure === 'always' ? 'always' : 'semantic') : null;
            // Matches `neutral.css:267`: semantic disclosures inside links/pressables/list rows,
            // sparing a sole-child button or pressable face (`:not(:is(button, [data-exact-on~="press"]) > :only-child)`).
            const expectedHidden = expectedMark === 'semantic'
              && !(placement === 'alone-only' && (wrapper === 'button' || wrapper === 'pressable'));
            rows.push({
              id,
              frameId: `frame-${id}`,
              fixId: `fix-${id}`,
              rowId: `row-${id}`,
              imgId: `img-${id}`,
              tailId: context === 'outside' ? null : `tail-${id}`,
              frameWidth: context === 'grouped' ? 320 : 280,
              context, placement, wrapper, symKey, symSrc, isChevron, disclosure, expectedMark, expectedHidden,
            });
          }
        }
      }
    }
  }
  return rows;
}

const ROWS = generateRows();
const FALLBACK_ROWS = ROWS.filter((r) => r.symKey === 'sf-right' && r.expectedMark === null);

function contractRow(r, indent) {
  const pad = ' '.repeat(indent);
  const disc = r.disclosure === 'always' ? ' disclosure="always"' : '';
  const img = `image "${r.symSrc}"${disc} testId="${r.imgId}"`;
  if (r.placement === 'alone-titled') {
    if (r.wrapper === 'link') return `${pad}link href="/detail" testId="${r.rowId}"\n${pad}  text "Item"\n${pad}  ${img}`;
    if (r.wrapper === 'button') return `${pad}button press=noop testId="${r.rowId}"\n${pad}  text "Item"\n${pad}  ${img}`;
    if (r.wrapper === 'pressable') return `${pad}row gap=8 align-items="center" press=noop testId="${r.rowId}"\n${pad}  text "Item"\n${pad}  ${img}`;
    return `${pad}row gap=8 align-items="center" testId="${r.rowId}"\n${pad}  text "Item"\n${pad}  ${img}`;
  }
  if (r.placement === 'alone-only') {
    if (r.wrapper === 'link') return `${pad}link href="/detail" testId="${r.rowId}"\n${pad}  ${img}`;
    if (r.wrapper === 'button') return `${pad}button press=noop aria-label="Go" testId="${r.rowId}"\n${pad}  ${img}`;
    if (r.wrapper === 'pressable') return `${pad}row gap=8 align-items="center" press=noop testId="${r.rowId}"\n${pad}  ${img}`;
    return `${pad}row gap=8 align-items="center" testId="${r.rowId}"\n${pad}  ${img}`;
  }
  if (r.placement === 'beside-button') {
    const head = `${pad}row gap=8 align-items="center" testId="${r.rowId}"\n${pad}  button "Item" press=noop`;
    if (r.wrapper === 'link') return `${head}\n${pad}  link href="/detail"\n${pad}    ${img}`;
    if (r.wrapper === 'button') return `${head}\n${pad}  button press=noop aria-label="Go"\n${pad}    ${img}`;
    if (r.wrapper === 'pressable') return `${head}\n${pad}  row gap=8 align-items="center" press=noop\n${pad}    ${img}`;
    return `${head}\n${pad}  ${img}`;
  }
  const head = `${pad}row gap=8 align-items="center" testId="${r.rowId}"\n${pad}  button "Item" press=noop`;
  if (r.wrapper === 'link') return `${head}\n${pad}  link href="/detail"\n${pad}    text "Go"\n${pad}    ${img}`;
  if (r.wrapper === 'button') return `${head}\n${pad}  button press=noop\n${pad}    text "Go"\n${pad}    ${img}`;
  return `${head}\n${pad}  row gap=8 align-items="center" press=noop\n${pad}    text "Go"\n${pad}    ${img}`;
}

// Wrap each row in a fixed outer frame outside the list so list movement is observable
// and every list/grouped row has a following "Tail" row so its separator paints.
function isolatedFixture(r, indent) {
  const pad = ' '.repeat(indent);
  const w = r.frameWidth;
  if (r.context === 'list') {
    return `${pad}column testId="${r.frameId}" width=${w}\n${pad}  list testId="${r.fixId}" width=${w}\n${contractRow(r, indent + 4)}\n${pad}    row testId="${r.tailId}"\n${pad}      text "Tail"`;
  }
  if (r.context === 'grouped') {
    return `${pad}column testId="${r.frameId}" width=${w}\n${pad}  list appearance="auto" testId="${r.fixId}" width=${w}\n${pad}    section\n${contractRow(r, indent + 6)}\n${pad}      row testId="${r.tailId}"\n${pad}        text "Tail"`;
  }
  return `${pad}column testId="${r.frameId}" width=${w}\n${pad}  column testId="${r.fixId}" width=${w}\n${contractRow(r, indent + 4)}`;
}

function fixtureGrid(rows, colCount, colWidth, indent) {
  const pad = ' '.repeat(indent);
  const perCol = Math.ceil(rows.length / colCount);
  const cols = [];
  for (let c = 0; c < colCount; c++) {
    const slice = rows.slice(c * perCol, (c + 1) * perCol);
    if (!slice.length) continue;
    cols.push(`${pad}  column gap=6 width=${colWidth}\n${slice.map((r) => isolatedFixture(r, indent + 4)).join('\n')}`);
  }
  return `${pad}row gap=12 align-items="flex-start"\n${cols.join('\n')}`;
}

function buildMainContract() {
  return `routes nav
  home "/" render=build activate=interaction
  detail "/detail"

component App
  state count = 0
  action noop
    count = count + 1
  view
    column gap=12 padding=12 background-color="#ffffff" color="#000000"
      button "Activate" press=noop testId="activate-btn"
      // Reporter's #3243 cases: literal 5 lines (with a second row so data-listrows applies),
      // href link, explicit size/colour override, and grouped list.
      row gap=12 align-items="flex-start"
        column testId="frame-reporter" width=320
          list testId="reporter-list" width=320
            row testId="reporter-literal-row"
              button "Item" press=noop
              link
                image "symbol:forward-chevron" testId="reporter-literal-img"
            row testId="reporter-row"
              button "Item" press=noop
              link href="/detail" testId="reporter-link"
                image "symbol:forward-chevron" testId="reporter-img"
            row testId="reporter-sized-row"
              button "Item" press=noop
              link href="/detail"
                image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="reporter-sized-img"
        column testId="frame-reporter-grouped" width=320
          list appearance="auto" testId="reporter-grouped-list" width=320
            section
              row testId="reporter-grouped-row"
                button "Item" press=noop
                link href="/detail"
                  image "symbol:forward-chevron" testId="reporter-grouped-img"
              row
                text "Tail"
        // Leading-symbol grouped separator probes verifying painted lead measurement sensitivity
        // and RowDisclosure vs unmarked chevron artwork separation.
        column gap=6 width=320
          column testId="frame-sep-leading-star" width=320
            list appearance="auto" testId="fix-sep-leading-star" width=320
              section
                row gap=8 align-items="center" testId="row-sep-leading-star"
                  image "symbol:star" testId="img-sep-leading-star"
                  text "Item"
                row testId="tail-sep-leading-star"
                  text "Tail"
          column testId="frame-sep-leading-chevron-always" width=320
            list appearance="auto" testId="fix-sep-leading-chevron-always" width=320
              section
                row gap=8 align-items="center" testId="row-sep-leading-chevron-always"
                  image "symbol:forward-chevron" disclosure="always" testId="img-sep-leading-chevron-always"
                  text "Item"
                row testId="tail-sep-leading-chevron-always"
                  text "Tail"
          column testId="frame-sep-leading-chevron-artwork" width=320
            list appearance="auto" testId="fix-sep-leading-chevron-artwork" width=320
              section
                row gap=8 align-items="center" testId="row-sep-leading-chevron-artwork"
                  image \`\${"symbol:forward-chevron"}\` testId="img-sep-leading-chevron-artwork"
                  text "Item"
                row testId="tail-sep-leading-chevron-artwork"
                  text "Tail"
          column testId="frame-noncell-list" width=320
            list appearance="none" testId="fix-noncell-list" width=320
              row gap=8 align-items="center" testId="row-noncell-list"
                text "Item"
                image "symbol:forward-chevron" testId="img-noncell-list"
${fixtureGrid(ROWS.filter((r) => r.context === 'list'), 4, 280, 6)}
${fixtureGrid(ROWS.filter((r) => r.context === 'grouped'), 4, 320, 6)}
${fixtureGrid(ROWS.filter((r) => r.context === 'outside'), 4, 280, 6)}
`;
}

// Separate fixture declaring an SVG template fallback for `sf "chevron.right"`
// so every unmarked `symbol:sf/chevron.right` row has a web glyph and must paint ink.
function buildFallbackContract() {
  return `routes nav
  home "/" render=build activate=interaction
  detail "/detail"

component App
  state count = 0
  action noop
    count = count + 1
  view
    column gap=12 padding=12 background-color="#ffffff" color="#000000"
      button "Activate" press=noop testId="activate-btn"
${fixtureGrid(FALLBACK_ROWS.filter((r) => r.context === 'list'), 3, 280, 6)}
${fixtureGrid(FALLBACK_ROWS.filter((r) => r.context === 'grouped'), 3, 320, 6)}
${fixtureGrid(FALLBACK_ROWS.filter((r) => r.context === 'outside'), 3, 280, 6)}
`;
}

const FALLBACK_FORMA = `forma fallback

theme
  ink = #000000

icons
  icon.chevron_right = icon(sf "chevron.right", svg "icons/chevron-right.svg")
`;

const FALLBACK_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 5L16 12L9 19L7.5 17.5L13 12L7.5 6.5Z"/></svg>';

// Non-regression fixture covering every scenario raised in earlier rounds against `origin/main`:
// sole-child pressable `visibility="hidden"` (static, `@media (min-width: 700px)`,
// `@media (min-width: 0px)`, bound `inherit`, authored `role="tabpanel"`, overshoot and paused
// transitions), bare grouped chevron rows (1 and 2 before `border-top` and `if false` trailing row),
// and bordered native buttons with an inactive `if false` title under `@media`.
function buildNonRegressionContract() {
  return `routes nav
  home "/" render=build activate=interaction

component App
  state own = false
  state showAbsent = false
  state panelHidden = false
  state overHide = false
  action noop
    own = own
  action togglePanel
    panelHidden = !panelHidden
  action toggleOver
    overHide = !overHide
  view
    column gap=12 padding=12 background-color="#ffffff" color="#000000"
      row gap=8
        button "Activate" press=noop testId="nr-activate"
        button "Panel" press=togglePanel testId="nr-panel-btn"
        button "Over" press=toggleOver testId="nr-over-btn"
      // R4 #1, R5 #1, R6 #2: sole-child pressable rows with static & @media visibility="hidden".
      list width=280
        row press=noop testId="nr-static-row"
          image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" visibility="hidden" testId="nr-static-img"
        row testId="nr-static-next"
          text "After static"
        row press=noop testId="nr-media700-row"
          image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="nr-media700-img"
            @media (min-width: 700px)
              visibility="hidden"
        row press=noop testId="nr-media0-row"
          image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="nr-media0-img"
            @media (min-width: 0px)
              visibility="hidden"
      // R6 #3: bound inherit carrying an ancestor list's @media (min-width: 700px) visibility.
      list width=280
        @media (min-width: 700px)
          visibility="hidden"
        row press=noop visibility=(own ? "visible" : "inherit") testId="nr-inherit-row"
          image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="nr-inherit-img"
        row
          text "After inherit"
      // R6 #4: bordered native button hidden at breakpoint with chevron and inactive if-false title.
      list width=280
        button buttonStyle="bordered" press=noop aria-label="Go" testId="nr-cond-btn"
          @media (min-width: 700px)
            visibility="hidden"
          if showAbsent
            text "Title"
          image "symbol:forward-chevron" testId="nr-cond-btn-img"
        button buttonStyle="bordered" press=noop aria-label="Go" testId="nr-ref-btn"
          image "symbol:forward-chevron"
      // R4 #2, R5 #5, R6 #5: grouped sections with bare chevron rows, 2 bare chevrons before border-top,
      // and @media bare chevron before an inactive if-false trailing row.
      column width=320
        list appearance="auto" width=320
          section
            row press=noop testId="nr-end-row"
              text "Above"
            image "symbol:forward-chevron" testId="nr-end-img"
          section
            row press=noop testId="nr-multi-row"
              text "Above two"
            image "symbol:forward-chevron" testId="nr-multi-1"
            image "symbol:forward-chevron" testId="nr-multi-2"
            row border-top-width=2 border-top-style="solid" border-top-color="rgb(200, 0, 0)"
              text "Bordered"
          section
            row press=noop testId="nr-absent-row"
              text "Before absent"
            image "symbol:forward-chevron" testId="nr-absent-img"
              @media (min-width: 700px)
                visibility="hidden"
            if showAbsent
              row
                text "Absent"
      // R5 #3: authored unparked role="tabpanel" toggled visible -> hidden.
      column role="tabpanel" visibility=(panelHidden ? "hidden" : "visible") width=280
        list width=280
          row press=noop testId="nr-panel-row"
            image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="nr-panel-img"
      // R5 #4 & R6 #6: overshoot transition all 30s cubic-bezier(0.1, 2, 0.3, 2) and paused transition.
      list width=280
        row press=noop transition="all 30s cubic-bezier(0.1, 2, 0.3, 2)" visibility=(overHide ? "hidden" : "visible") testId="nr-over-row"
          image "symbol:forward-chevron" width=24 height=24 color="rgb(180, 30, 30)" testId="nr-over-img"
        row
          text "After over"
`;
}

function buildWebApp(dir, appName) {
  const dist = join(dir, 'dist');
  const res = spawnSync(process.execPath, ['host/web-js/build.mjs', appName, '--out', dist, '--render', 'js'], {
    cwd: ROOT,
    env: { ...process.env, EXACT_APP_DIR: dir },
    encoding: 'utf8',
    timeout: 180000,
  });
  if (res.status !== 0) {
    throw new Error(`web-js build (${appName}) failed (status ${res.status}):\n${res.stdout}\n${res.stderr}`);
  }
  return dist;
}

let built = null;
const scratches = [];

function ensureBuilt() {
  if (built) return built;
  const dir = mkdtempSync(join(tmpdir(), 'exact-row-disclosure-'));
  const fbDir = mkdtempSync(join(tmpdir(), 'exact-row-disclosure-fb-'));
  const nrDir = mkdtempSync(join(tmpdir(), 'exact-row-disclosure-nr-'));
  scratches.push(dir, fbDir, nrDir);

  const manifest = (name, id) => JSON.stringify({ name, app: { id, name }, host: { web: {} } });
  writeFileSync(join(dir, 'app.contract'), buildMainContract());
  writeFileSync(join(dir, 'app.json'), manifest('Row Disclosure', 'dev.exact.row-disclosure'));

  mkdirSync(join(fbDir, 'assets/icons'), { recursive: true });
  writeFileSync(join(fbDir, 'assets/icons/chevron-right.svg'), FALLBACK_SVG);
  writeFileSync(join(fbDir, 'app.forma'), FALLBACK_FORMA);
  writeFileSync(join(fbDir, 'app.contract'), buildFallbackContract());
  writeFileSync(join(fbDir, 'app.json'), manifest('Row Disclosure Fallback', 'dev.exact.row-disclosure-fb'));

  writeFileSync(join(nrDir, 'app.contract'), buildNonRegressionContract());
  writeFileSync(join(nrDir, 'app.json'), manifest('Row Disclosure Non-Regression', 'dev.exact.row-disclosure-nr'));

  const dist = buildWebApp(dir, 'row-disclosure');
  const fbDist = buildWebApp(fbDir, 'row-disclosure-fb');
  const nrDist = buildWebApp(nrDir, 'row-disclosure-nr');

  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  const fbServer = createServer((req, res) => serveBuildTree(fbDist, req, res));
  const nrServer = createServer((req, res) => serveBuildTree(nrDist, req, res));
  built = {
    server, fbServer, nrServer,
    ready: Promise.all([
      new Promise((ok) => server.listen(0, '127.0.0.1', ok)),
      new Promise((ok) => fbServer.listen(0, '127.0.0.1', ok)),
      new Promise((ok) => nrServer.listen(0, '127.0.0.1', ok)),
    ]),
  };
  return built;
}

afterAll(() => {
  built?.server.close();
  built?.fbServer.close();
  built?.nrServer.close();
  for (const dir of scratches) rmSync(dir, { recursive: true, force: true });
});

// Read geometry relative to each fixture's outer fixed frame, disclosure mark,
// separator properties + scan boxes, child occlusion boxes, and independently
// resolved expected ink colour (never read from the image itself).
const READ_SNAPSHOT = `(spec) => {
  const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  const rgba = (color) => {
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
    return [...ctx.getImageData(0, 0, 1, 1).data];
  };
  const probeColor = (expr) => {
    const probe = document.createElement('span');
    probe.style.color = expr;
    document.body.appendChild(probe);
    const out = rgba(getComputedStyle(probe).color);
    probe.remove();
    return out;
  };
  const groundOf = (el) => {
    for (let a = el; a; a = a.parentElement) {
      const c = rgba(getComputedStyle(a).backgroundColor);
      if (c[3] > 200) return c;
    }
    return [255, 255, 255, 255];
  };
  const round = (n) => Math.round(n * 100) / 100;
  const tertiary = probeColor('var(--exact-tertiary-label)');
  const accent = probeColor('var(--exact-accent, AccentColor)');
  const listSepColor = probeColor('var(--exact-separator)');
  const rowSepColor = (rcs, context) => context === 'grouped'
    ? probeColor(rcs.getPropertyValue('--exact-grouped-separator').trim() || 'var(--exact-separator)')
    : listSepColor;
  const readRowGeom = (frameEl, fixEl, rowEl, tailEl, context) => {
    const frameBox = frameEl.getBoundingClientRect();
    const fbox = fixEl.getBoundingClientRect();
    const rbox = rowEl.getBoundingClientRect();
    const tbox = tailEl ? tailEl.getBoundingClientRect() : null;
    const rcs = getComputedStyle(rowEl);
    let cardInner = null;
    let scan;
    if (context === 'grouped') {
      const card = rowEl.parentElement;
      const cr = card.getBoundingClientRect();
      const ccs = getComputedStyle(card);
      const bl = parseFloat(ccs.borderLeftWidth || '0');
      const br = parseFloat(ccs.borderRightWidth || '0');
      cardInner = {
        left: round(cr.left + bl - frameBox.x),
        right: round(cr.right - br - frameBox.x),
        leftInset: round(cr.left - frameBox.x),
        rightInset: round(frameBox.right - cr.right),
      };
      scan = { x0: round(Math.min(frameBox.x, cr.left + bl)), x1: round(Math.max(frameBox.right, cr.right - br)) };
    } else {
      scan = { x0: round(Math.min(frameBox.x, fbox.x, rbox.x)), x1: round(Math.max(frameBox.right, fbox.right, rbox.right)) };
    }
    const childBoxes = [];
    for (const ch of rowEl.children) {
      if (getComputedStyle(ch).display === 'none') continue;
      const cr = ch.getBoundingClientRect();
      if (cr.width <= 0 || cr.height <= 0) continue;
      childBoxes.push({
        x: round(cr.left - frameBox.x),
        y: round(cr.top - frameBox.y),
        right: round(cr.right - frameBox.x),
        bottom: round(cr.bottom - frameBox.y),
      });
    }
    return {
      frameBox: { x: round(frameBox.x), y: round(frameBox.y), w: round(frameBox.width), h: round(frameBox.height) },
      relFixBox: { x: round(fbox.x - frameBox.x), y: round(fbox.y - frameBox.y), w: round(fbox.width), h: round(fbox.height) },
      relRowBox: { x: round(rbox.x - frameBox.x), y: round(rbox.y - frameBox.y), w: round(rbox.width), h: round(rbox.height) },
      absRowBox: { x: round(rbox.x), y: round(rbox.y), w: round(rbox.width), h: round(rbox.height) },
      absTailBox: tbox ? { x: round(tbox.x), y: round(tbox.y), w: round(tbox.width), h: round(tbox.height) } : null,
      cardInner,
      childBoxes,
      isNativeButton: rowEl.hasAttribute('data-button-style'),
      overflow: rcs.overflow,
      borderRadius: rcs.borderRadius,
      paddingLeft: round(parseFloat(rcs.paddingLeft || '0')),
      paddingRight: round(parseFloat(rcs.paddingRight || '0')),
      paddingTop: round(parseFloat(rcs.paddingTop || '0')),
      paddingBottom: round(parseFloat(rcs.paddingBottom || '0')),
      borderLeft: round(parseFloat(rcs.borderLeftWidth || '0')),
      borderRight: round(parseFloat(rcs.borderRightWidth || '0')),
      radiusBL: round(parseFloat(rcs.borderBottomLeftRadius || '0')),
      radiusBR: round(parseFloat(rcs.borderBottomRightRadius || '0')),
      sepScan: scan,
      sepColor: rowSepColor(rcs, context),
      rowGround: groundOf(rowEl),
      sepLeadPx: round(parseFloat(rcs.getPropertyValue('--exact-separator-lead').trim() || '0') || 0),
    };
  };
  const rows = {};
  for (const r of spec.rows) {
    const frameEl = document.querySelector('[data-testid="' + r.frameId + '"]');
    const fixEl = document.querySelector('[data-testid="' + r.fixId + '"]');
    const rowEl = document.querySelector('[data-testid="' + r.rowId + '"]');
    const imgEl = document.querySelector('[data-testid="' + r.imgId + '"]');
    const tailEl = r.tailId ? document.querySelector('[data-testid="' + r.tailId + '"]') : null;
    const geom = readRowGeom(frameEl, fixEl, rowEl, tailEl, r.context);
    const ics = imgEl ? getComputedStyle(imgEl) : null;
    const ibox = imgEl ? imgEl.getBoundingClientRect() : { x: 0, y: 0, width: 0, height: 0 };
    const inheritedColor = imgEl ? rgba(getComputedStyle(imgEl.parentElement).color) : null;
    const inNativeButton = imgEl ? imgEl.parentElement.hasAttribute('data-button-style') : false;
    const expectedInk = !imgEl ? null
      : (r.context === 'grouped' && r.isChevron && !inNativeButton) ? tertiary
      : (r.context === 'grouped' && !r.isChevron && r.placement === 'alone-only') ? accent
      : inheritedColor;
    rows[r.id] = {
      ...geom,
      img: {
        display: ics ? ics.display : 'none',
        disclosure: imgEl ? imgEl.getAttribute('data-rowdisclosure') : null,
        source: imgEl ? imgEl.getAttribute('data-symbol-source') : null,
        path: imgEl ? (imgEl.getAttribute('data-symbol-path') ?? '') : '',
        box: { x: round(ibox.x), y: round(ibox.y), w: round(ibox.width), h: round(ibox.height) },
        expectedInk,
        ground: imgEl ? groundOf(imgEl.parentElement) : null,
      },
    };
  }
  const probes = {};
  for (const p of spec.sepProbes ?? []) {
    const frameEl = document.querySelector('[data-testid="' + p.frameId + '"]');
    const fixEl = document.querySelector('[data-testid="' + p.fixId + '"]');
    const rowEl = document.querySelector('[data-testid="' + p.rowId + '"]');
    const tailEl = p.tailId ? document.querySelector('[data-testid="' + p.tailId + '"]') : null;
    probes[p.id] = readRowGeom(frameEl, fixEl, rowEl, tailEl, p.context);
  }
  const extra = {};
  for (const id of spec.extraIds ?? []) {
    const el = document.querySelector('[data-testid="' + id + '"]');
    const cs = getComputedStyle(el);
    const r = el.getBoundingClientRect();
    extra[id] = {
      display: cs.display,
      disclosure: el.getAttribute('data-rowdisclosure'),
      box: { x: round(r.x), y: round(r.y), w: round(r.width), h: round(r.height) },
      parentColor: el.parentElement ? rgba(getComputedStyle(el.parentElement).color) : null,
      ground: groundOf(el.parentElement ?? el),
    };
  }
  return { tertiary, rows, probes, extra };
}`;

// Reference page: remove hidden semantic disclosures everywhere (native buttons included),
// verifying hidden disclosures leave zero box, button-gap, or separator trace.
const OMIT_HIDDEN_DISCLOSURES = `() => {
  const sel = '#exact-root :is(a[href], button, [data-exact-on~="press"], [data-listrows] > *, [data-exact-list] > *, [data-groupedrowseparator]) img[data-rowdisclosure="semantic"]:not([data-groupedrowseparator], :is(button, [data-exact-on~="press"]) > :only-child)';
  for (const img of [...document.querySelectorAll(sel)]) img.remove();
}`;

function boxesClose(a, b, eps = 0.5) {
  return Math.abs(a.x - b.x) <= eps && Math.abs(a.y - b.y) <= eps && Math.abs(a.w - b.w) <= eps && Math.abs(a.h - b.h) <= eps;
}

function sepsClose(a, b, eps = 1) {
  if (a.present !== b.present || a.height !== b.height || a.lines.length !== b.lines.length) return false;
  for (let i = 0; i < a.lines.length; i++) {
    const la = a.lines[i];
    const lb = b.lines[i];
    if (Math.abs(la.y - lb.y) > eps || la.runs.length !== lb.runs.length) return false;
    for (let j = 0; j < la.runs.length; j++) {
      if (Math.abs(la.runs[j][0] - lb.runs[j][0]) > eps || Math.abs(la.runs[j][1] - lb.runs[j][1]) > eps) return false;
    }
  }
  return true;
}

function inkInBox(png, box, ink, ground) {
  const alpha = ink[3] / 255;
  const expected = [0, 1, 2].map((i) => Math.round(ink[i] * alpha + ground[i] * (1 - alpha)));
  const x0 = Math.max(0, Math.floor(box.x));
  const y0 = Math.max(0, Math.floor(box.y));
  const x1 = Math.min(png.width, Math.ceil(box.x + box.w));
  const y1 = Math.min(png.height, Math.ceil(box.y + box.h));
  const dist = (c, at) => Math.abs(png.data[at] - c[0]) + Math.abs(png.data[at + 1] - c[1]) + Math.abs(png.data[at + 2] - c[2]);
  let matched = 0;
  let close = 0;
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const at = (y * png.width + x) * 4;
      const dInk = dist(expected, at);
      const dGround = dist(ground, at);
      if (dGround > 18 && dInk < dGround) matched++;
      if (dInk <= 60 && dGround > 18) close++;
    }
  }
  return { matched, close, expected };
}

function measureSeparator(png, absRowBox, frameBox, sepScan, sepColor, ground) {
  const alpha = sepColor[3] / 255;
  const expected = [0, 1, 2].map((i) => Math.round(sepColor[i] * alpha + ground[i] * (1 - alpha)));
  const [g0, g1, g2] = ground;
  const d0 = expected[0] - g0;
  const d1 = expected[1] - g1;
  const d2 = expected[2] - g2;
  const deltaSq = d0 * d0 + d1 * d1 + d2 * d2;
  if (deltaSq === 0) throw new Error(`separator colour ${JSON.stringify(sepColor)} has zero contrast on ground ${JSON.stringify(ground)}`);
  // Project onto `ground -> expected` rather than matching only full coverage (t = 1):
  // when a grouped row's bottom has fractional part >= 0.5 at 1x, WebKit snaps its 1 px
  // background tile to `floor(bottom)` and clips `background-clip: padding-box` at the
  // float bottom, painting the same hue at vertical coverage `frac(bottom)` in [0.5, 1).
  const isSeparatorPixel = (at) => {
    const r = png.data[at] - g0;
    const g = png.data[at + 1] - g1;
    const b = png.data[at + 2] - g2;
    if (Math.abs(r) + Math.abs(g) + Math.abs(b) <= 15) return false;
    const t = (r * d0 + g * d1 + b * d2) / deltaSq;
    if (t < 0.45 || t > 1.15) return false;
    return Math.abs(r - t * d0) + Math.abs(g - t * d1) + Math.abs(b - t * d2) <= 12;
  };
  const yBottom = Math.round(absRowBox.y + absRowBox.h);
  const y0 = Math.max(0, yBottom - 8);
  const y1 = Math.min(png.height, yBottom);
  const x0 = Math.max(0, Math.floor(sepScan.x0));
  const x1 = Math.min(png.width, Math.ceil(sepScan.x1));
  const minTotal = Math.max(12, Math.floor(absRowBox.w * 0.35));
  const round = (n) => Math.round(n * 100) / 100;
  const lines = [];
  for (let y = y0; y < y1; y++) {
    const runs = [];
    let runStart = -1;
    for (let x = x0; x < x1; x++) {
      const at = (y * png.width + x) * 4;
      if (isSeparatorPixel(at)) {
        if (runStart < 0) runStart = x;
      } else if (runStart >= 0) {
        if (x - runStart >= 2) runs.push([round(runStart - frameBox.x), round(x - frameBox.x)]);
        runStart = -1;
      }
    }
    if (runStart >= 0 && x1 - runStart >= 2) runs.push([round(runStart - frameBox.x), round(x1 - frameBox.x)]);
    if (runs.reduce((sum, [s, e]) => sum + (e - s), 0) >= minTotal) lines.push({ y: round(y - frameBox.y), runs });
  }
  if (lines.length === 0) return { present: false, height: 0, start: null, end: null, lines: [] };
  return {
    present: true,
    height: lines[lines.length - 1].y - lines[0].y + 1,
    start: lines[0].runs[0][0],
    end: lines[0].runs[lines[0].runs.length - 1][1],
    lines,
  };
}

function checkSeparatorSpan(line, expectedStart, expectedEnd, childBoxes, tol = 2) {
  const gaps = [];
  let cursor = expectedStart;
  for (const [s, e] of line.runs) {
    if (s > cursor + tol) gaps.push([cursor, s]);
    cursor = Math.max(cursor, e);
  }
  if (expectedEnd > cursor + tol) gaps.push([cursor, expectedEnd]);
  const occluders = childBoxes.filter((c) => c.y <= line.y + 2 && c.bottom >= line.y - 2);
  const uncovered = [];
  for (const [g0, g1] of gaps) {
    const slices = occluders
      .filter((c) => c.right + tol >= g0 && c.x - tol <= g1)
      .map((c) => [c.x - tol, c.right + tol])
      .sort((a, b) => a[0] - b[0]);
    let reach = g0;
    for (const [a, b] of slices) {
      if (a <= reach) reach = Math.max(reach, b);
    }
    if (reach < g1) uncovered.push([g0, g1]);
  }
  return {
    outOfBounds: line.runs[0][0] < expectedStart - tol || line.runs[line.runs.length - 1][1] > expectedEnd + tol,
    uncovered,
  };
}

const SEP_PROBES = [
  { id: 'reporter', context: 'list', frameId: 'frame-reporter', fixId: 'reporter-list', rowId: 'reporter-row', tailId: 'reporter-sized-row' },
  { id: 'sep-leading-star', context: 'grouped', frameId: 'frame-sep-leading-star', fixId: 'fix-sep-leading-star', rowId: 'row-sep-leading-star', tailId: 'tail-sep-leading-star' },
  { id: 'sep-leading-chevron-always', context: 'grouped', frameId: 'frame-sep-leading-chevron-always', fixId: 'fix-sep-leading-chevron-always', rowId: 'row-sep-leading-chevron-always', tailId: 'tail-sep-leading-chevron-always' },
  { id: 'sep-leading-chevron-artwork', context: 'grouped', frameId: 'frame-sep-leading-chevron-artwork', fixId: 'fix-sep-leading-chevron-artwork', rowId: 'row-sep-leading-chevron-artwork', tailId: 'tail-sep-leading-chevron-artwork' },
];

const EXTRA_IDS = [
  'reporter-literal-img', 'reporter-img', 'reporter-sized-img', 'reporter-grouped-img', 'img-noncell-list',
];

for (const engine of ['chromium', 'firefox', 'webkit']) {
  engineTest[engine](
    `row disclosure mark hides only semantic row disclosures, draws unmarked chevrons with ink, and preserves main layout (${engine})`,
    async () => {
      // Link this suite in `scripts/affected.mjs` to `host/web/look.mjs`, `index.html`, and `neutral.css`.
      expect(withLook(readFileSync(resolve(WEB, 'index.html'), 'utf8'))).toContain('<style>');

      const app = ensureBuilt();
      await app.ready;
      const base = `http://127.0.0.1:${app.server.address().port}`;
      const fbBase = `http://127.0.0.1:${app.fbServer.address().port}`;
      const nrBase = `http://127.0.0.1:${app.nrServer.address().port}`;
      const browser = await suiteBrowser(engine);
      try {
        const errors = [];
        const page = await browser.newPage({ viewport: { width: 1400, height: 1200 }, deviceScaleFactor: 1 });
        page.on('pageerror', (e) => errors.push(String(e)));

        // 1. Prerendered and live JS renders of the 234-row matrix and reporter's #3243 cases.
        await page.goto(`${base}/`, { waitUntil: 'load' });
        const mainSpec = { rows: ROWS, sepProbes: SEP_PROBES, extraIds: EXTRA_IDS };
        const preSnap = await page.evaluate(new Function('spec', `return (${READ_SNAPSHOT})(spec);`), mainSpec);
        const prePng = decodePng(await page.screenshot({ fullPage: true }));

        await page.click('[data-testid="activate-btn"]');
        await page.waitForFunction(() => document.getElementById('exact-root')?.hasAttribute('data-boot-ms'));
        const liveSnap = await page.evaluate(new Function('spec', `return (${READ_SNAPSHOT})(spec);`), mainSpec);
        const livePng = decodePng(await page.screenshot({ fullPage: true }));

        // 2. Self-contained reference page with hidden semantic disclosures removed outside native buttons.
        const refPage = await browser.newPage({ viewport: { width: 1400, height: 1200 }, deviceScaleFactor: 1 });
        refPage.on('pageerror', (e) => errors.push(String(e)));
        await refPage.goto(`${base}/`, { waitUntil: 'load' });
        await refPage.evaluate(new Function(`return (${OMIT_HIDDEN_DISCLOSURES})();`));
        const refSnap = await refPage.evaluate(new Function('spec', `return (${READ_SNAPSHOT})(spec);`), { rows: ROWS, sepProbes: SEP_PROBES });
        const refPng = decodePng(await refPage.screenshot({ fullPage: true }));

        // 3. Fallback SVG fixture covering all 27 unmarked `symbol:sf/chevron.right` rows with pixel ink.
        const fbPage = await browser.newPage({ viewport: { width: 1100, height: 1200 }, deviceScaleFactor: 1 });
        fbPage.on('pageerror', (e) => errors.push(String(e)));
        await fbPage.goto(`${fbBase}/`, { waitUntil: 'load' });
        const fbPreSnap = await fbPage.evaluate(new Function('spec', `return (${READ_SNAPSHOT})(spec);`), { rows: FALLBACK_ROWS });
        const fbPrePng = decodePng(await fbPage.screenshot({ fullPage: true }));
        await fbPage.click('[data-testid="activate-btn"]');
        await fbPage.waitForFunction(() => document.getElementById('exact-root')?.hasAttribute('data-boot-ms'));
        const fbLiveSnap = await fbPage.evaluate(new Function('spec', `return (${READ_SNAPSHOT})(spec);`), { rows: FALLBACK_ROWS });
        const fbLivePng = decodePng(await fbPage.screenshot({ fullPage: true }));

        expect(FALLBACK_ROWS.length).toBe(27);
        for (const [phase, snap, png] of [['fallback-pre', fbPreSnap, fbPrePng], ['fallback-live', fbLiveSnap, fbLivePng]]) {
          const bad = [];
          for (const r of FALLBACK_ROWS) {
            const item = snap.rows[r.id];
            if (item.img.disclosure !== null || item.img.display === 'none' || item.img.box.w <= 0 || item.img.box.h <= 0 || item.img.path === '') {
              bad.push(`${r.id}: mark=${item.img.disclosure} display=${item.img.display} box=${JSON.stringify(item.img.box)}`);
              continue;
            }
            const ink = inkInBox(png, item.img.box, item.img.expectedInk, item.img.ground);
            if (ink.matched === 0 || ink.close === 0) bad.push(`${r.id}: matched=${ink.matched} close=${ink.close}`);
          }
          expect([phase, bad]).toEqual([phase, []]);
        }

        const fallbackIds = new Set(FALLBACK_ROWS.map((r) => r.id));
        for (const [phase, snap, png] of [['prerendered', preSnap, prePng], ['live', liveSnap, livePng]]) {
          // (a) Reporter's #3243 rows (literal no-href, href, sized red, grouped grey) all draw ink.
          for (const [id, expectedInk] of [
            ['reporter-literal-img', snap.extra['reporter-literal-img'].parentColor],
            ['reporter-img', snap.extra['reporter-img'].parentColor],
            ['reporter-sized-img', [180, 30, 30, 255]],
            ['reporter-grouped-img', snap.tertiary],
          ]) {
            const img = snap.extra[id];
            expect([phase, id, img.disclosure, img.display !== 'none']).toEqual([phase, id, null, true]);
            expect(img.box.w).toBeGreaterThan(0);
            expect(img.box.h).toBeGreaterThan(0);
            const ink = inkInBox(png, img.box, expectedInk, img.ground);
            expect([phase, id, ink.matched > 0, ink.close > 0]).toEqual([phase, id, true, true]);
          }
          expect(snap.extra['reporter-sized-img'].box.w).toBeCloseTo(24, 0);
          expect(snap.extra['reporter-sized-img'].box.h).toBeCloseTo(24, 0);

          const repProbe = snap.probes.reporter;
          const repSep = measureSeparator(png, repProbe.absRowBox, repProbe.frameBox, repProbe.sepScan, repProbe.sepColor, repProbe.rowGround);
          expect([phase, 'reporter-sep', repSep.height, repSep.lines.length, repSep.lines[0]?.runs.length]).toEqual([phase, 'reporter-sep', 1, 1, 2]);
          expect(checkSeparatorSpan(repSep.lines[0], 0, repProbe.relRowBox.w, repProbe.childBoxes)).toEqual({ outOfBounds: false, uncovered: [] });

          // (b) 234-row matrix: hidden set matches rule, every visible image paints ink,
          //     and frame-relative geometry & full-run painted separators match reference.
          const noBoxIds = [];
          const expectedHiddenIds = [];
          const emptyPathIds = [];
          const badMarks = [];
          const badInk = [];
          const geomDiffs = [];
          const sepDiffs = [];
          for (const r of ROWS) {
            const item = snap.rows[r.id];
            const ref = refSnap.rows[r.id];
            if (item.img.disclosure !== r.expectedMark) badMarks.push(`${r.id}: got ${item.img.disclosure}, expected ${r.expectedMark}`);
            if (r.expectedHidden) expectedHiddenIds.push(r.id);
            const hasNoBox = item.img.box.w === 0 && item.img.box.h === 0;
            if (hasNoBox) {
              noBoxIds.push(r.id);
            } else {
              expect(item.img.display).not.toBe('none');
              expect(item.img.box.w).toBeGreaterThan(0);
              expect(item.img.box.h).toBeGreaterThan(0);
              if (item.img.path === '') {
                emptyPathIds.push(r.id);
              } else {
                const ink = inkInBox(png, item.img.box, item.img.expectedInk, item.img.ground);
                if (ink.matched === 0 || ink.close === 0) badInk.push(`${r.id}: matched=${ink.matched} close=${ink.close}`);
              }
            }
            if (Math.abs(item.relFixBox.x) > 0.5 || Math.abs(item.relFixBox.y) > 0.5 || Math.abs(item.relFixBox.w - r.frameWidth) > 0.5) {
              geomDiffs.push(`${r.id}: fix=${JSON.stringify(item.relFixBox)} expWidth=${r.frameWidth}`);
            }
            if (
              !boxesClose(item.relFixBox, ref.relFixBox)
              || !boxesClose(item.relRowBox, ref.relRowBox)
              || item.overflow !== ref.overflow
              || item.borderRadius !== ref.borderRadius
            ) {
              geomDiffs.push(`${r.id}: row=${JSON.stringify(item.relRowBox)} ref=${JSON.stringify(ref.relRowBox)}`);
            }
            if (r.context === 'grouped') {
              const ci = item.cardInner;
              if (Math.abs(ci.leftInset - ci.rightInset) > 1 || Math.abs(item.relRowBox.x - ci.left) > 0.5 || Math.abs(item.relRowBox.w - (ci.right - ci.left)) > 0.5) {
                geomDiffs.push(`${r.id}: grouped card=${JSON.stringify(ci)} row=${JSON.stringify(item.relRowBox)}`);
              }
            } else if (Math.abs(item.relRowBox.x) > 0.5) {
              geomDiffs.push(`${r.id}: row.x=${item.relRowBox.x} expected 0`);
            }
            if (r.context !== 'outside') {
              const curSep = measureSeparator(png, item.absRowBox, item.frameBox, item.sepScan, item.sepColor, item.rowGround);
              const refSep = measureSeparator(refPng, ref.absRowBox, ref.frameBox, ref.sepScan, ref.sepColor, ref.rowGround);
              if (!sepsClose(curSep, refSep)) sepDiffs.push(`${r.id}: sep=${JSON.stringify(curSep)} ref=${JSON.stringify(refSep)}`);
              if (r.context === 'grouped') {
                if (!curSep.present || curSep.height !== 1 || curSep.lines.length !== 1) {
                  sepDiffs.push(`${r.id}: grouped sep height cur=${JSON.stringify(curSep)}`);
                } else {
                  const span = checkSeparatorSpan(curSep.lines[0], item.cardInner.left + item.paddingLeft + item.sepLeadPx, item.cardInner.right, item.childBoxes);
                  if (span.outOfBounds || span.uncovered.length > 0) sepDiffs.push(`${r.id}: grouped sep span check=${JSON.stringify(span)}`);
                }
              } else {
                const hasFlatBottom = item.absRowBox.h > 0 && !(r.wrapper === 'button' && r.placement === 'alone-only');
                if (hasFlatBottom) {
                  if (!curSep.present || curSep.height !== 1 || curSep.lines.length !== 1) {
                    sepDiffs.push(`${r.id}: list sep height cur=${JSON.stringify(curSep)}`);
                  } else if (item.isNativeButton) {
                    const runs = curSep.lines[0].runs;
                    const leftGap = runs[0][0];
                    const rightGap = item.relRowBox.w - runs[0][1];
                    if (runs.length !== 1 || leftGap < item.borderLeft - 1 || leftGap > item.radiusBL + 1 || rightGap < item.borderRight - 1 || rightGap > item.radiusBR + 1 || Math.abs(leftGap - rightGap) > 1) {
                      sepDiffs.push(`${r.id}: button sep runs=${JSON.stringify(runs)}`);
                    }
                  } else {
                    const span = checkSeparatorSpan(curSep.lines[0], 0, item.relRowBox.w, item.childBoxes);
                    if (span.outOfBounds || span.uncovered.length > 0) sepDiffs.push(`${r.id}: list sep span check=${JSON.stringify(span)}`);
                  }
                }
              }
            }
          }
          expect([phase, badMarks]).toEqual([phase, []]);
          expect([phase, noBoxIds]).toEqual([phase, expectedHiddenIds]);
          expect([phase, emptyPathIds]).toEqual([phase, [...fallbackIds]]);
          expect([phase, badInk]).toEqual([phase, []]);
          expect([phase, geomDiffs]).toEqual([phase, []]);
          expect([phase, sepDiffs]).toEqual([phase, []]);
        }

        // (c) Verify leading-symbol separator probe sensitivity, RowDisclosure vs unmarked chevron
        // artwork lead, and non-cell list row disclosure hiding.
        const starProbe = preSnap.probes['sep-leading-star'];
        const chevProbe = preSnap.probes['sep-leading-chevron-always'];
        const artProbe = preSnap.probes['sep-leading-chevron-artwork'];
        const starSep = measureSeparator(prePng, starProbe.absRowBox, starProbe.frameBox, starProbe.sepScan, starProbe.sepColor, starProbe.rowGround);
        const chevSep = measureSeparator(prePng, chevProbe.absRowBox, chevProbe.frameBox, chevProbe.sepScan, chevProbe.sepColor, chevProbe.rowGround);
        const artSep = measureSeparator(prePng, artProbe.absRowBox, artProbe.frameBox, artProbe.sepScan, artProbe.sepColor, artProbe.rowGround);
        const tailSep = measureSeparator(prePng, starProbe.absTailBox, starProbe.frameBox, starProbe.sepScan, starProbe.sepColor, starProbe.rowGround);
        expect([starSep.height, chevSep.height, artSep.height, tailSep.height, chevProbe.sepLeadPx]).toEqual([1, 1, 1, 0, 0]);
        expect(starSep.start).toBeGreaterThan(chevSep.start + 15);
        expect(artSep.start).toBeGreaterThan(chevSep.start + 15);
        expect([preSnap.extra['img-noncell-list'].disclosure, preSnap.extra['img-noncell-list'].display, preSnap.extra['img-noncell-list'].box.w]).toEqual(['semantic', 'none', 0]);
        expect([liveSnap.extra['img-noncell-list'].disclosure, liveSnap.extra['img-noncell-list'].display, liveSnap.extra['img-noncell-list'].box.w]).toEqual(['semantic', 'none', 0]);

        // (d) Non-regression checks against `origin/main` covering every R4/R5/R6 finding:
        //     pre-activation @media (700 px & 0 px), bound `inherit`, inactive `if false` in
        //     native buttons and grouped sections, bare grouped chevron rows, authored
        //     `role="tabpanel"`, overshoot & paused transitions, and 0 `getComputedStyle` polling.
        const nrPage = await browser.newPage({ viewport: { width: 800, height: 1200 }, deviceScaleFactor: 1 });
        nrPage.on('pageerror', (e) => errors.push(String(e)));
        await nrPage.goto(`${nrBase}/`, { waitUntil: 'load' });
        const readNR = () => nrPage.evaluate(() => {
          const box = (id) => {
            const el = document.querySelector(`[data-testid="${id}"]`);
            const r = el.getBoundingClientRect();
            const cs = getComputedStyle(el);
            return { y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height), display: cs.display, visibility: cs.visibility, bg: cs.backgroundImage };
          };
          return {
            booted: !!document.getElementById('exact-root')?.hasAttribute('data-boot-ms'),
            staticRow: box('nr-static-row'), staticImg: box('nr-static-img'), staticNext: box('nr-static-next'),
            media700: box('nr-media700-img'), media0: box('nr-media0-img'), inheritImg: box('nr-inherit-img'),
            condBtn: box('nr-cond-btn'), refBtn: box('nr-ref-btn'),
            endRow: box('nr-end-row'), endImg: box('nr-end-img'),
            multiRow: box('nr-multi-row'), multi1: box('nr-multi-1'), multi2: box('nr-multi-2'),
            absentRow: box('nr-absent-row'), absentImg: box('nr-absent-img'),
            panelImg: box('nr-panel-img'), overImg: box('nr-over-img'),
          };
        });
        const preNR = await readNR();
        expect(preNR.booted).toBe(false);
        expect([preNR.staticImg.w, preNR.staticImg.h, preNR.staticImg.visibility]).toEqual([24, 24, 'hidden']);
        expect(preNR.staticNext.y - preNR.staticRow.y).toBeGreaterThanOrEqual(24);
        expect([preNR.media700.w, preNR.media700.h, preNR.media700.visibility]).toEqual([24, 24, 'hidden']);
        expect([preNR.media0.w, preNR.media0.h, preNR.media0.visibility]).toEqual([24, 24, 'hidden']);
        expect([preNR.inheritImg.w, preNR.inheritImg.h, preNR.inheritImg.visibility]).toEqual([24, 24, 'hidden']);
        expect(preNR.condBtn.w).toBe(preNR.refBtn.w);
        expect(preNR.endImg.h).toBeGreaterThanOrEqual(40);
        expect(preNR.endRow.bg).toContain('linear-gradient');
        expect(preNR.multi1.h).toBeGreaterThanOrEqual(40);
        expect(preNR.multi2.h).toBeGreaterThanOrEqual(40);
        expect(preNR.absentImg.h).toBeGreaterThanOrEqual(40);
        expect(preNR.absentRow.bg).toContain('linear-gradient');

        // Activate live JS and verify zero jump across every pre-activation case.
        await nrPage.click('[data-testid="nr-activate"]');
        await nrPage.waitForFunction(() => document.getElementById('exact-root')?.hasAttribute('data-boot-ms'));
        const liveNR = await readNR();
        expect(liveNR.booted).toBe(true);
        expect([liveNR.staticImg.w, liveNR.staticImg.h]).toEqual([24, 24]);
        expect([liveNR.media700.w, liveNR.media700.h]).toEqual([24, 24]);
        expect([liveNR.media0.w, liveNR.media0.h]).toEqual([24, 24]);
        expect([liveNR.inheritImg.w, liveNR.inheritImg.h]).toEqual([24, 24]);
        expect(liveNR.condBtn.w).toBe(preNR.condBtn.w);
        expect(liveNR.absentRow.bg).toContain('linear-gradient');

        // Authored unparked `role="tabpanel"` toggled hidden keeps its 24×24 chevron box.
        await nrPage.click('[data-testid="nr-panel-btn"]');
        await nrPage.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid="nr-panel-img"]')).visibility === 'hidden');
        const panelNR = await readNR();
        expect([panelNR.panelImg.w, panelNR.panelImg.h, panelNR.panelImg.visibility]).toEqual([24, 24, 'hidden']);

        // Overshoot transition (`all 30s cubic-bezier(0.1, 2, 0.3, 2)`) paused at 15 s keeps 24×24 box
        // and performs 0 `getComputedStyle` calls over the next 12 frames (and 0 across 40 animated stars).
        await nrPage.click('[data-testid="nr-over-btn"]');
        const pollRes = await nrPage.evaluate(async () => {
          const row = document.querySelector('[data-testid="nr-over-row"]');
          const img = document.querySelector('[data-testid="nr-over-img"]');
          const root = document.getElementById('exact-root');
          const styleEl = document.createElement('style');
          styleEl.textContent = '@keyframes fadeStar { from { opacity: 1; } to { opacity: 0.4; } }';
          document.head.appendChild(styleEl);
          const stars = [];
          for (let i = 0; i < 40; i++) {
            const s = document.createElement('img');
            s.setAttribute('data-symbol-source', 'symbol:star');
            s.style.cssText = 'width:16px;height:16px';
            root.appendChild(s);
            stars.push(s);
          }
          // Let commit and star insertion settle before measuring steady-state polling and animations.
          for (let i = 0; i < 2; i++) await new Promise((ok) => requestAnimationFrame(ok));
          for (const a of row.getAnimations()) { a.pause(); a.currentTime = 15000; }
          const r = img.getBoundingClientRect();
          const vis = getComputedStyle(img).visibility;
          let pausedCsCalls = 0;
          const orig = window.getComputedStyle;
          window.getComputedStyle = (...args) => { pausedCsCalls++; return orig.apply(window, args); };
          for (let i = 0; i < 12; i++) await new Promise((ok) => requestAnimationFrame(ok));
          let animCsCalls = 0;
          window.getComputedStyle = (...args) => { animCsCalls++; return orig.apply(window, args); };
          let ended = 0;
          await new Promise((done) => {
            const onEnd = () => { if (++ended === 40) { root.removeEventListener('animationend', onEnd); done(); } };
            root.addEventListener('animationend', onEnd);
            for (const s of stars) s.style.animation = 'fadeStar 30ms linear 1';
          });
          window.getComputedStyle = orig;
          return { w: Math.round(r.width), h: Math.round(r.height), vis, pausedCsCalls, animCsCalls };
        });
        expect(pollRes).toEqual({ w: 24, h: 24, vis: 'hidden', pausedCsCalls: 0, animCsCalls: 0 });

        expect(errors).toEqual([]);
      } finally {
        await browser.close();
      }
    },
    60000,
  );
}
