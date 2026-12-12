// A bounded sample of IPv6 authorities (expo/exact#1588 part 1), run through the web host's link rule in Chromium and
// through Node's `new URL`; AndroidHtmlTest.ipv6HostsAgainstTheWeb makes the same authorities with a Kotlin copy of
// this generator and holds that Android keeps no link either engine drops. It is a sample, not a proof of the grammar.
//
// Parts, each deduplicated and sorted:
//   a: every sequence of one to three pieces over the full alphabet;
//   b: four to nine pieces, every one `1` but a last `1` or `1.2.3.4`, with every choice of separators, so each
//      position of `::` and `:::` and the boundary from 6 to 9 groups is complete;
//   c: SAMPLE sequences of four to nine pieces over the full alphabet, drawn by mulberry32 from SEED;
//   d: the part-b authorities of at most six pieces again with each of SUFFIXES (a port after `]`, a zone inside).
// Each piece sequence is joined by separators, with an optional leading and trailing separator; a host may hold
// several `::`. Each authority is tried as `http://<authority>/` and `mailto://<authority>/`.
//
// usage: bun packages/clipboard/test/ipv6-hosts.mjs [--write]   (with Playwright's Chromium and Node 24 installed)
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { chromium } from 'playwright-core';

export const PIECES = ['', '0', '1', 'ffff', 'FFFF', '10000', 'g', '1.2.3.4', '01.2.3.4', '0x1.2.3.4', '256.1.1.1', '1.2.3', '1.2.3.4.5'];
export const SEPARATORS = [':', '::', ':::'];
export const ENDS = ['', ...SEPARATORS];
export const SEED = 1588, SAMPLE = 200_000;
export const SUFFIXES = [':0', ':65535', ':65536', '%25x'];

/** Every tuple of `n` items of `alphabet`, the last position counting fastest. */
function* tuples(alphabet, n) {
  const at = new Array(n).fill(0);
  if (n === 0) { yield []; return; }
  while (true) {
    yield at.map((i) => alphabet[i]);
    let k = n - 1;
    while (k >= 0 && ++at[k] === alphabet.length) at[k--] = 0;
    if (k < 0) return;
  }
}
const join_ = (lead, pieces, seps, trail) => lead + pieces.map((p, i) => p + (i < seps.length ? seps[i] : '')).join('') + trail;

export function mulberry32(seed) {
  let a = seed | 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Each part's authorities. */
export function parts() {
  const a = new Set(), b = new Set(), c = new Set(), d = new Set();
  for (let n = 1; n <= 3; n++)
    for (const lead of ENDS) for (const trail of ENDS) for (const pieces of tuples(PIECES, n)) for (const seps of tuples(SEPARATORS, n - 1))
      a.add(`[${join_(lead, pieces, seps, trail)}]`);
  for (let n = 4; n <= 9; n++)
    for (const last of ['1', '1.2.3.4']) for (const lead of ENDS) for (const trail of ENDS) for (const seps of tuples(SEPARATORS, n - 1)) {
      const host = join_(lead, [...new Array(n - 1).fill('1'), last], seps, trail);
      b.add(`[${host}]`);
      if (n <= 6) for (const suffix of SUFFIXES) d.add(suffix.startsWith('%') ? `[${host}${suffix}]` : `[${host}]${suffix}`);
    }
  const random = mulberry32(SEED), pick = (list) => list[Math.floor(random() * list.length)];
  for (let i = 0; i < SAMPLE; i++) {
    const n = 4 + Math.floor(random() * 6), lead = pick(ENDS), trail = pick(ENDS), pieces = [], seps = [];
    for (let k = 0; k < n; k++) { pieces.push(pick(PIECES)); if (k < n - 1) seps.push(pick(SEPARATORS)); }
    c.add(`[${join_(lead, pieces, seps, trail)}]`);
  }
  // UTF-16 order, as Kotlin's `sorted()` gives.
  const sorted = (set) => [...set].sort((x, y) => (x < y ? -1 : x > y ? 1 : 0));
  return { a: sorted(a), b: sorted(b), c: sorted(c), d: sorted(d) };
}

export const digest = (list) => createHash('sha256').update(list.join('\n')).digest('hex');
export const urls = (authority) => [`http://${authority}/`, `mailto://${authority}/`];

// The web host's rule (web/index.js): an `http(s)://` or `mailto:` href that `new URL` accepts, with a hostname for http(s).
const RULE = `(href) => { try { const url = new URL(href); return url.protocol === 'mailto:' || !!url.hostname; } catch { return false; } }`;

if (import.meta.main) {
  const all = parts(), here = import.meta.dir;
  const hrefs = Object.values(all).flat().flatMap(urls);
  const browser = await chromium.launch();
  let web, version;
  try {
    const page = await browser.newPage();
    web = await page.evaluate(({ rule, hrefs }) => { const keep = eval(rule); return hrefs.map((h) => keep(h)); }, { rule: RULE, hrefs });
    version = browser.version();
  } finally { await browser.close(); }
  const node = spawnSync('node', ['-e', `const keep = ${RULE}; let s = ''; process.stdin.on('data', (d) => (s += d)).on('end', () => process.stdout.write(JSON.stringify(JSON.parse(s).map(keep))));`],
    { input: JSON.stringify(hrefs), encoding: 'utf8', maxBuffer: 1 << 28 });
  if (node.status !== 0) throw new Error(node.stderr);
  const nodeKept = JSON.parse(node.stdout), nodeVersion = spawnSync('node', ['--version'], { encoding: 'utf8' }).stdout.trim();
  const kept = new Map(hrefs.map((h, i) => [h, { chromium: web[i], node: nodeKept[i] }]));
  /** The smaller of the kept and the dropped authorities, for one engine and scheme. */
  const listed = (list, engine, scheme) => {
    const keeps = list.filter((a) => kept.get(urls(a)[scheme === 'http' ? 0 : 1])[engine]);
    return keeps.length <= list.length / 2 ? { kept: keeps } : { dropped: list.filter((a) => !keeps.includes(a)) };
  };
  const out = {
    generator: { pieces: PIECES, separators: SEPARATORS, seed: SEED, sample: SAMPLE, suffixes: SUFFIXES },
    engines: { chromium: version, node: nodeVersion },
    parts: Object.fromEntries(Object.entries(all).map(([name, list]) => [name, {
      count: list.length,
      sha256: digest(list),
      chromium: { http: listed(list, 'chromium', 'http'), mailto: listed(list, 'chromium', 'mailto') },
      node: { http: listed(list, 'node', 'http'), mailto: listed(list, 'node', 'mailto') },
    }])),
  };
  for (const [name, p] of Object.entries(out.parts)) {
    const n = (e, s) => (p[e][s].kept ? `${p[e][s].kept.length} kept` : `${p[e][s].dropped.length} dropped`);
    console.log(`${name}: ${p.count} authorities, sha256 ${p.sha256.slice(0, 12)}; Chromium http ${n('chromium', 'http')}, mailto ${n('chromium', 'mailto')}; Node http ${n('node', 'http')}, mailto ${n('node', 'mailto')}`);
  }
  const file = join(here, 'ipv6-hosts.json');
  if (process.argv.includes('--write')) writeFileSync(file, `${JSON.stringify(out)}\n`);
  else {
    const before = JSON.parse(readFileSync(file, 'utf8'));
    const same = JSON.stringify(before.parts) === JSON.stringify(out.parts);
    console.log(same ? 'every recorded answer holds' : 'the recorded answers differ: run with --write');
    process.exit(same ? 0 : 1);
  }
}
