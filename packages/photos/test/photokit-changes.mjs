// `photoChanges` over PhotoKit's persistent history (LLP 1133.019.000 D2, piece 4), on an iOS simulator with full
// access granted, the fixture bound (`--bind photos`). `apple.mjs ios` runs it. Each library change is made with the
// fixture closed, through PhotoKit in a UI test's runner (PhotoChangesUITests.swift): imports, favourites, hiding
// and deletion, the system's confirmation answered. (`simctl addmedia` waits on a driven app, and once a UI test
// has run on the simulator it can wait without end.) Tokens are carried from one launch to the next, so each walk
// resumes from an archive unarchived in another process.
//
// The library updates photos of its own accord after an import, so a walk can hold updates the suite did not make:
// each check names the photos the suite imported, and edits only those. A hidden photo leaves every fetch a
// third-party app makes, `includeHiddenAssets` or not, so nothing can show it again here.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pkg, root, run, texts, until } from './fixture.mjs';

const decode = (t) => JSON.parse(Buffer.from(t, 'base64').toString());
/** A token as the module writes one: keys sorted, as `decode` keeps them, and `/` escaped, as JSONSerialization writes it. */
const encode = (o) => Buffer.from(JSON.stringify(o).replaceAll('/', '\\/')).toString('base64');
const RUNNER = 'dev.exact.reach.uitests.xctrunner';

/** Per-asset `id=contentVersion/hasAdjustments/modificationDate/adjustmentTimestamp/location` entries. */
const parseMeta = (s = '') => Object.fromEntries(s.split(',').filter((item) => item.includes('=')).map((item) => {
  const eq = item.indexOf('=');
  const [contentVersion, hasAdjustments, modificationDate, adjustmentTimestamp, location = 'none'] = item.slice(eq + 1).split('/');
  return [item.slice(0, eq), { contentVersion, hasAdjustments: hasAdjustments === 'true', modificationDate, adjustmentTimestamp, location }];
}));

/** Major iOS version of simulator `sim` (e.g. 17 or 27), or null if undetermined. */
const simulatorIOSMajor = (sim) => {
  const { devices = {} } = JSON.parse(run('xcrun', ['simctl', 'list', 'devices', '-j'], root));
  for (const [runtime, list] of Object.entries(devices)) {
    if (list.some((d) => d.udid === sim)) {
      const m = /SimRuntime\.iOS-(\d+)(?:-|$)/.exec(runtime);
      return m ? Number(m[1]) : null;
    }
  }
  return null;
};

/** The panel's answer: its three lists, its flags, its error and its token. */
const reading = (t) => {
  const [added = '', updated = '', deleted = '', flags = ''] = (t.changes ?? '').split('|');
  const [addedMeta = '', updatedMeta = ''] = (t['changes-meta'] ?? '').split('|');
  const list = (l) => l.split(',').filter(Boolean);
  const [more, expired] = flags.split(' ').map((f) => f === 'true');
  return { added: list(added), updated: list(updated), deleted: list(deleted),
    addedMeta: parseMeta(addedMeta), updatedMeta: parseMeta(updatedMeta),
    more, expired, error: t['changes-error'], token: t.token, text: t.changes };
};
const answered = (r) => !!r.error || !!r.token;
/** Every candidate of a page, in the order the walk pages them. */
const ids = (r) => [...r.added, ...r.updated, ...r.deleted].sort();
/** One id a page, in order; a last page can be empty, where what was left of the window was deleted. */
const ascending = (pages) => {
  const all = pages.flatMap(ids), empty = pages.filter((p) => !ids(p).length);
  return pages.every((p) => ids(p).length <= 1) && all.every((id, i) => i === 0 || all[i - 1] < id) && (!empty.length || (empty.length === 1 && empty[0] === pages.at(-1)));
};
/** Each of `owned` once across `pages`' `list`, and in no other list. */
const once = (pages, owned, list) => owned.every((o) => pages.flatMap((p) => p[list]).filter((i) => i === o).length === 1
  && !pages.some((p) => ['added', 'updated', 'deleted'].some((l) => l !== list && p[l].includes(o))));
const done = (r) => !r.stale && !r.more && !r.expired && !r.error;

/** PhotoKit edits on simulator `sim`, made by the UI test's runner (PhotoChangesUITests.swift) beside app `id`, which
 * fails an edit that reaches fewer photos than it names: the ids each reached or made. */
export const photoKitEdit = ({ sim, id, dir }) => (edits) => {
  const out = join(dir, 'ui');
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, 'edits.json'), JSON.stringify(edits));
  run('bun', [resolve(root, 'packages/quick-actions/test/apple-ui.mjs'), sim, out, 'testEdit'], root,
    { ...process.env, EXACT_UI_TEST_SOURCE: join(pkg, 'test/PhotoChangesUITests.swift'), EXACT_UI_TEST_APP: id });
  return JSON.parse(readFileSync(join(out, 'edited.json'), 'utf8'));
};

/** Drain every page from `token`, returning all pages, the final page and token, and `targetId`'s metadata from
 * `list` (`added` or `updated`) wherever in the walk it appears. A completed page that advances the checkpoint with
 * only unrelated updates is progress: continue from its final token until `now() + ms`, passing the absolute deadline
 * through polling and rejecting any result that arrives past it. */
export async function walkForChanges({ since, drain, token, list, targetId, ms = 30000, now = Date.now }) {
  const metaKey = list === 'added' ? 'addedMeta' : 'updatedMeta';
  const deadline = now() + ms;
  const allPages = [];
  let cursor = token;
  const seenTokens = new Set(token ? [token] : []);
  const fail = (last) => ({ pages: allPages, last, meta: undefined, tok: last.token });
  while (now() < deadline) {
    const first = await since(
      cursor,
      (r) => r.more || r[list].includes(targetId) || !!r.error || r.expired || (!!r.token && r.token !== cursor),
      deadline,
    );
    if (first.error || first.stale || first.expired) { allPages.push(first); return fail(first); }
    if (now() > deadline || (first.more && now() >= deadline)) {
      const stale = { ...first, stale: true };
      allPages.push(stale);
      return fail(stale);
    }
    const pages = first.more ? await drain(first, deadline) : [first];
    allPages.push(...pages);
    const last = pages.at(-1);
    if (last.error || last.stale || last.expired) return fail(last);
    if (now() > deadline) {
      const stale = { ...last, stale: true };
      allPages[allPages.length - 1] = stale;
      return fail(stale);
    }
    const hit = pages.find((p) => p[list].includes(targetId));
    if (hit) return { pages: allPages, last, meta: hit[metaKey][targetId], tok: last.token };
    if (!last.token || seenTokens.has(last.token)) break;
    seenTokens.add(last.token);
    cursor = last.token;
  }
  const last = allPages.at(-1) ?? { stale: true, token: cursor };
  return fail({ ...last, stale: true });
}

export async function photoKitChanges({ sim, id, name, open, check, dir, fixtures }) {
  const where = 'ios-simulator photokit';
  const say = (what, ok, detail) => check(where, what, ok, typeof detail === 'string' ? detail : JSON.stringify(detail));
  let copies = 0;
  /** `n` photo files, each with bytes of its own after the JPEG's end. */
  const copy = (n) => Array.from({ length: n }, () => {
    const file = join(dir, `change-${copies}.jpg`);
    writeFileSync(file, Buffer.concat([readFileSync(fixtures[copies % fixtures.length]), Buffer.from(`change ${copies++}`)]));
    return file;
  });
  const edit = photoKitEdit({ sim, id, dir });
  const owned = [];
  const unremovable = new Set();
  /** `n` photos imported: their ids, in the order the walk pages them. */
  const imports = (n) => {
    const [made] = edit([{ edit: 'import', files: copy(n) }]);
    owned.push(...made);
    say(`the runner imported ${n}`, made.length === n, made.length);
    return made.sort();
  };
  /** The panel once `want` holds by `deadline` (ms epoch); past it, the last seen, marked `stale`. */
  const panel = async (s, want = () => true, deadline = Date.now() + 30000) => {
    let r;
    while (Date.now() < deadline) {
      const step = Math.min(250, Math.max(1, Math.floor(deadline - Date.now())));
      await s.clock(`+${step} real`);
      r = reading(await texts(s));
      if (Date.now() > deadline) return { ...r, stale: true };
      if (answered(r) && want(r)) return r;
    }
    return { ...(r ?? reading(await texts(s))), stale: true };
  };
  /** A launch of the fixture, the Changes panel shown (one a page when `one`) and its checkpoint answered, so a
   * later answer is told from it. */
  const launch = async (fn, { one = false } = {}) => {
    const s = await open({ host: 'ios', app: name, bind: 'photos' });
    try {
      await s.tap('watch');
      if (one) await s.tap('page-of-one');
      await panel(s);
      return await fn(s);
    } finally {
      await s.close();
    }
  };
  /** The answer for `token` typed into Since, told from the answer before it. */
  const since = async (s, token, want = () => true, deadline = Date.now() + 30000) => {
    const before = reading(await texts(s));
    await s.type('since', token);
    return panel(s, (r) => (r.token !== before.token || r.text !== before.text || r.error !== before.error) && want(r), deadline);
  };
  const advance = async (s, from, want = () => true, deadline = Date.now() + 30000) => {
    await s.tap('advance');
    return panel(s, (r) => r.token !== from.token && want(r), deadline);
  };
  /** From `r`, every page of its walk, Advance taking each next; it stops at a page that repeats a token or never
   * came, which `done` then refuses. */
  const drain = async (s, r, deadline = Date.now() + 30000, maxPages = 1000) => {
    const pages = [r], seen = new Set([r.token]);
    while (r.more && !r.error && !r.stale) {
      if (pages.length >= maxPages || Date.now() >= deadline) { pages[pages.length - 1] = { ...r, stale: true }; break; }
      pages.push(r = await advance(s, r, () => true, deadline));
      if (Date.now() > deadline) { pages[pages.length - 1] = { ...r, stale: true }; break; }
      if (seen.has(r.token)) { pages[pages.length - 1] = { ...r, stale: true }; break; }
      seen.add(r.token);
    }
    return pages;
  };
  const walkFor = (s, token, list, targetId, ms = 30000) => walkForChanges({
    since: (cursor, want, deadline) => since(s, cursor, want, deadline),
    drain: (first, deadline) => drain(s, first, deadline),
    token,
    list,
    targetId,
    ms,
  });
  /** `at`, PhotoKit's archive, with `edit` made to its XML. */
  const forge = (at, edit) => {
    const file = join(dir, 'token.plist');
    writeFileSync(file, Buffer.from(at, 'base64'));
    run('plutil', ['-convert', 'xml1', file]);
    writeFileSync(file, edit(readFileSync(file, 'utf8')));
    run('plutil', ['-convert', 'binary1', file]);
    return readFileSync(file).toString('base64');
  };
  run('xcrun', ['simctl', 'privacy', sim, 'grant', 'photos', RUNNER], root);
  let failedRun = false;
  try {
    // A checkpoint, and nothing of the suite's since it.
    const t0 = await launch(async (s) => {
      const p = await panel(s);
      const t = p.token && decode(p.token);
      say('the token is the text the module writes', !!p.token && encode(t) === p.token, p.token);
      say("no token: a checkpoint of PhotoKit's, nothing changed", p.text === '|||false false' && t?.backend === 'photokit' && t.access === 'full' && !!t.at && !t.end,
        `${p.text} ${p.error} ${JSON.stringify(t)}`);
      return p.token;
    });

    // Three imports, read in one page, then one a page across a relaunch.
    const inserted = imports(3);
    const { t1, first } = await launch(async (s) => {
      const p = await since(s, t0, (r) => inserted.every((i) => r.added.includes(i)) || !!r.error);
      say('three imports since the checkpoint: three inserts, each once', once([p], inserted, 'added') && done(p), p);
      say('and a checkpoint past the first', !!p.token && decode(p.token).at !== decode(t0).at, p.token);
      await s.tap('page-of-one');
      const one = await panel(s, (r) => r.more || !!r.error);
      const two = await advance(s, one);
      const c = decode(two.token);
      say('one a page: a continuation holding the start, the end and the last id', c.at === decode(t0).at && !!c.end && c.after === ids(two)[0] && two.more, c);
      return { t1: p.token, first: [one, two] };
    });
    const t2 = await launch(async (s) => {
      const rest = await drain(s, await since(s, first[1].token));
      const pages = [...first, ...rest];
      say('after a relaunch the continuation finds its saved end: one id a page, in order, the walk complete, each import an insert once',
        ascending(pages) && done(pages.at(-1)) && once(pages, inserted, 'added'), pages.map((p) => `${p.text} ${!!p.stale}`));
      const after = await since(s, pages.at(-1).token);
      say("nothing of the suite's since the walk's end", !after.stale && !after.expired && !after.error && !inserted.some((i) => ids(after).includes(i)), after);
      const c = decode(first[1].token);
      // The end is looked for after the start: an earlier one is never found.
      const missing = await since(s, encode({ ...c, at: decode(t1).at, end: decode(t0).at }), (r) => r.expired || !!r.error);
      say('a continuation whose end is missing: expired, empty, a fresh checkpoint',
        missing.text === '|||false true' && !missing.error && !!decode(missing.token).at && !decode(missing.token).end, missing);
      for (const [what, at] of [['an archive of no token', Buffer.from('not an archive').toString('base64')],
        ['an archive of another class', forge(decode(t1).at, (x) => x.replaceAll('<string>PHPersistentChangeToken</string>', '<string>NSDate</string>'))]]) {
        const p = await since(s, encode({ ...decode(t1), at }), (r) => !!r.error || r.expired);
        say(`${what}: SyntaxError`, p.error === 'SyntaxError', p);
      }
      // A position PhotoKit never issued under limited access.
      const limited = await since(s, encode({ ...decode(t1), access: 'limited' }), (r) => !!r.error || r.expired);
      say('a position labelled limited: SyntaxError', limited.error === 'SyntaxError', limited);
      // History PhotoKit cannot supply, by its own error (PHPhotosErrorPersistentChangeTokenExpired): another
      // library's store, and a position past the newest.
      for (const [what, forged] of [['a token of another library', forge(decode(t1).at, (x) => x.replace(/[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}/, '00000000-0000-4000-8000-000000000000'))],
        ['a position past the newest', forge(decode(t1).at, (x) => x.replace(/<integer>(\d{2,})<\/integer>/, '<integer>999999999</integer>'))]]) {
        const p = await since(s, encode({ ...decode(t1), at: forged }), (r) => r.expired || !!r.error);
        const why = JSON.stringify(await s.logs()).match(/photoChanges (expired|failed): [^"\\]*/g)?.at(-1);
        say(`${what}: expired, as PhotoKit says`, p.text === '|||false true' && !p.error && why === 'photoChanges expired: PHPhotosErrorDomain 3105', `${p.text} ${p.error} ${why}`);
      }
      return pages.at(-1).token;
    }, { one: true });

    // A favourite, a hidden photo and a deletion.
    const [favorite, hidden, gone] = inserted;
    const reached = edit([{ edit: 'favorite', ids: [favorite] }, { edit: 'hide', ids: [hidden] }, { edit: 'delete', ids: [gone] }]);
    unremovable.add(hidden);
    unremovable.add(gone);
    say('the runner made the three edits', reached.every((r) => r.length === 1), reached);
    const t3 = await launch(async (s) => {
      const p = await since(s, t2, (r) => (r.deleted.includes(hidden) && r.deleted.includes(gone)) || !!r.error);
      say('a favourite an update; the hidden photo and the deleted one removals',
        once([p], [favorite], 'updated') && once([p], [hidden, gone], 'deleted') && done(p), p);
      return p.token;
    });

    // An edit and deletions between the pages of a walk. A page reads the library as it is then. PhotoKit leaves a
    // photo deleted since out of the records before its deletion, so the walk loses it, the continuation's own key
    // included, and its removal comes in the next walk, as does the edit to a photo already read.
    edit([{ edit: 'unfavorite', ids: [favorite] }]);
    const [read, key, target] = imports(3);
    const next = await launch(async (s) => {
      const all = await since(s, t3, (r) => [read, key, target].every((i) => r.added.includes(i)) || !!r.error);
      say('unfavourited and three imports: an update and three inserts', once([all], [favorite], 'updated') && once([all], [read, key, target], 'added') && done(all), all);
      await s.tap('page-of-one');
      // Pages of one until the walk has read `key`, `read` before it.
      const pages = [await panel(s, (r) => r.more || !!r.error)];
      while (pages.at(-1).more && !ids(pages.at(-1)).includes(key) && !pages.at(-1).stale) pages.push(await advance(s, pages.at(-1)));
      say('pages of one up to an import, another read before it', ids(pages.at(-1))[0] === key && pages.at(-1).more && pages.some((p) => p.added.includes(read)),
        pages.map((p) => p.text));
      return pages.at(-1).token;
    });
    const between = edit([{ edit: 'favorite', ids: [read] }, { edit: 'delete', ids: [key, target] }]);
    unremovable.add(key);
    unremovable.add(target);
    say('the runner favourited the photo read and deleted two', between[0].length === 1 && between[1].length === 2, between);
    await launch(async (s) => {
      const rest = await drain(s, await since(s, next));
      const seen = rest.flatMap(ids);
      say('the walk goes on after its deleted key, without the photo deleted before its page, to its end',
        !seen.includes(target) && !seen.includes(key) && ascending(rest) && done(rest.at(-1)), { key, target, rest: rest.map((p) => p.text) });
      const later = await drain(s, await advance(s, rest.at(-1)));
      say('the next walk: the photo favourited after its page, and both deletions',
        once(later, [read], 'updated') && once(later, [key, target], 'deleted') && done(later.at(-1)), later.map((p) => p.text));
    }, { one: true });
    const t4 = await launch((s) => panel(s));

    // The simulator's own screenshot, imported, and the screenshot view: an import that is no screenshot is a removal
    // there, since a photo inserted during the app's baseline read may already be in its index.
    const screen = join(dir, 'screen.png');
    run('xcrun', ['simctl', 'io', sim, 'screenshot', screen], root);
    const [[shot]] = edit([{ edit: 'import', files: [screen] }]);
    owned.push(shot);
    const shots = await launch(async (s) => {
      const p = await since(s, t4.token, (r) => r.added.includes(shot) || !!r.error);
      say('the screenshot imported: an insert', once([p], [shot], 'added') && done(p), p);
      await s.tap('read-shots');
      const listed = ((await until(s, 'shots', (t) => Number(t?.split(' ')[0]) > 0, 60000)) ?? '').split(' ');
      console.log(`NOTE ${where}: a simulator screenshot imported through PhotoKit is ${listed[5] === shot ? '' : 'not '}the newest photoScreenshot (shots: ${listed.join(' ')})`);
      await s.tap('only-screenshots');
      const view = await panel(s, (r) => r.expired || !!r.error);
      const t = view.token && decode(view.token);
      say("the screenshots alone: the full view's token expires, a checkpoint of this view", view.text === '|||false true' && JSON.stringify(t?.subtypes) === '["screenshot"]' && !!t.at, view);
      return view.token;
    });
    const [made] = imports(1);
    await launch(async (s) => {
      await s.tap('only-screenshots');
      const p = await since(s, shots, (r) => r.deleted.includes(made) || !!r.error);
      // Every candidate here is no screenshot, the library's own updates too.
      say('screenshots: an import that is none, a removal', once([p], [made], 'deleted') && !p.added.length && !p.updated.length && done(p), p);
    });

    // A change larger than the page: 501 imports, in pages of at most 500.
    const many = imports(501);
    await launch(async (s) => {
      const one = await since(s, t4.token, (r) => r.more || !!r.error);
      say('501 imports and more: a first page of 500, with more', ids(one).length === 500 && one.more && !one.stale, `${ids(one).length} ${one.more} ${one.error}`);
      const pages = await drain(s, one), all = pages.flatMap(ids);
      say('the rest after it, each candidate once, each import an insert once', done(pages.at(-1)) && new Set(all).size === all.length && once(pages, many, 'added'),
        `${pages.length} pages, ${all.length} candidates`);
    });

    // Content version vs metadata-only updates (#3030): favorite and location move `apple.modificationDate` without
    // changing `contentVersion` or `apple.adjustmentTimestamp`. On iOS 18+, content edits (including a second edit of
    // the same size) and a revert advance both `contentVersion` and `apple.adjustmentTimestamp`; on iOS 17 both stay
    // absent by rule while `hasAdjustments` and `modificationDate` still track edits and metadata updates.
    const iosMajor = simulatorIOSMajor(sim);
    say('contentVersion: simulator iOS version is known', Number.isInteger(iosMajor), iosMajor);
    const hasAdjustmentTimestamp = iosMajor !== null && iosMajor >= 18;
    const initialVersion = hasAdjustmentTimestamp ? '0' : 'none';
    const tCv0 = await launch((s) => panel(s));
    const [cv] = imports(1);
    const { tok: tCv1, meta: mImport } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv0.token, 'added', cv);
      say(`contentVersion: fresh import has version "${initialVersion}", no adjustments, no adjustmentTimestamp, no location, and a modificationDate`,
        done(last) && once(pages, [cv], 'added') && !!m && m.contentVersion === initialVersion && m.hasAdjustments === false
          && m.adjustmentTimestamp === 'none' && m.location === 'none' && m.modificationDate !== 'none', { pages: pages.length, meta: m, last });
      return { tok, meta: m };
    });
    edit([{ edit: 'favorite', ids: [cv] }, { edit: 'location', ids: [cv] }]);
    const { tok: tCv2, meta: mMeta } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv1, 'updated', cv);
      const [lat, lon, alt] = (m?.location ?? '').split(';');
      const locationOk = Math.abs(Number(lat) - 37.7749) < 1e-4 && Math.abs(Number(lon) - (-122.4194)) < 1e-4 && alt === 'none';
      say('contentVersion: favorite + location move modificationDate, report PhotoAsset.location, and keep contentVersion unchanged',
        done(last) && once(pages, [cv], 'updated') && !!m && !!mImport && m.contentVersion === initialVersion && m.contentVersion === mImport.contentVersion
          && m.adjustmentTimestamp === 'none' && m.modificationDate !== mImport.modificationDate && locationOk, { pages: pages.length, before: mImport, after: m });
      return { tok, meta: m };
    });
    edit([{ edit: 'edit', ids: [cv], tag: 'edit-1' }]);
    const { tok: tCv3, meta: mEdit1 } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv2, 'updated', cv);
      const ok = hasAdjustmentTimestamp
        ? done(last) && once(pages, [cv], 'updated') && !!m && !!mImport && m.contentVersion !== 'none' && m.contentVersion !== mImport.contentVersion
          && m.hasAdjustments === true && m.adjustmentTimestamp !== 'none'
        : done(last) && once(pages, [cv], 'updated') && !!m && m.contentVersion === 'none' && m.hasAdjustments === true && m.adjustmentTimestamp === 'none';
      say(hasAdjustmentTimestamp
        ? 'contentVersion: first content edit changes contentVersion, sets hasAdjustments and adjustmentTimestamp'
        : 'contentVersion: first content edit sets hasAdjustments while contentVersion and adjustmentTimestamp stay none on iOS 17',
        ok, { pages: pages.length, before: mMeta, after: m });
      return { tok, meta: m };
    });
    edit([{ edit: 'unfavorite', ids: [cv] }]);
    const { tok: tCv4 } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv3, 'updated', cv);
      const ok = hasAdjustmentTimestamp
        ? done(last) && once(pages, [cv], 'updated') && !!m && !!mEdit1 && m.contentVersion !== 'none' && m.contentVersion === mEdit1.contentVersion
          && m.adjustmentTimestamp !== 'none' && m.adjustmentTimestamp === mEdit1.adjustmentTimestamp
          && m.modificationDate !== mEdit1.modificationDate
        : done(last) && once(pages, [cv], 'updated') && !!m && !!mEdit1 && m.contentVersion === 'none' && m.adjustmentTimestamp === 'none'
          && m.modificationDate !== mEdit1.modificationDate;
      say('contentVersion: unfavorite after edit moves modificationDate but keeps contentVersion and adjustmentTimestamp unchanged',
        ok, { pages: pages.length, before: mEdit1, after: m });
      return { tok };
    });
    edit([{ edit: 'edit', ids: [cv], tag: 'edit-2' }]);
    const { tok: tCv5, meta: mEdit2 } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv4, 'updated', cv);
      const ok = hasAdjustmentTimestamp
        ? done(last) && once(pages, [cv], 'updated') && !!m && !!mEdit1 && m.contentVersion !== 'none' && m.contentVersion !== mEdit1.contentVersion
          && m.hasAdjustments === true && m.adjustmentTimestamp !== 'none' && m.adjustmentTimestamp !== mEdit1.adjustmentTimestamp
        : done(last) && once(pages, [cv], 'updated') && !!m && m.contentVersion === 'none' && m.hasAdjustments === true && m.adjustmentTimestamp === 'none';
      say(hasAdjustmentTimestamp
        ? 'contentVersion: second content edit of the same size changes contentVersion and adjustmentTimestamp again'
        : 'contentVersion: second content edit keeps hasAdjustments true while contentVersion and adjustmentTimestamp stay none on iOS 17',
        ok, { pages: pages.length, before: mEdit1, after: m });
      return { tok, meta: m };
    });
    edit([{ edit: 'revert', ids: [cv] }]);
    const { tok: tCv6, meta: mRevert } = await launch(async (s) => {
      const { pages, last, meta: m, tok } = await walkFor(s, tCv5, 'updated', cv);
      const ok = hasAdjustmentTimestamp
        ? done(last) && once(pages, [cv], 'updated') && !!m && !!mEdit2 && !!mImport && m.contentVersion !== 'none' && m.contentVersion !== mEdit2.contentVersion
          && m.contentVersion !== mImport.contentVersion && m.hasAdjustments === false
          && m.adjustmentTimestamp !== 'none' && m.adjustmentTimestamp !== mEdit2.adjustmentTimestamp
        : done(last) && once(pages, [cv], 'updated') && !!m && m.contentVersion === 'none' && m.hasAdjustments === false && m.adjustmentTimestamp === 'none';
      say(hasAdjustmentTimestamp
        ? 'contentVersion: revert to original changes contentVersion and adjustmentTimestamp while clearing hasAdjustments'
        : 'contentVersion: revert to original clears hasAdjustments while contentVersion and adjustmentTimestamp stay none on iOS 17',
        ok, { pages: pages.length, before: mEdit2, after: m });
      return { tok, meta: m };
    });
    edit([{ edit: 'favorite', ids: [cv] }]);
    await launch(async (s) => {
      const { pages, last, meta: m } = await walkFor(s, tCv6, 'updated', cv);
      const ok = hasAdjustmentTimestamp
        ? done(last) && once(pages, [cv], 'updated') && !!m && !!mRevert && m.contentVersion !== 'none' && m.contentVersion === mRevert.contentVersion
          && m.adjustmentTimestamp !== 'none' && m.adjustmentTimestamp === mRevert.adjustmentTimestamp
          && m.modificationDate !== mRevert.modificationDate
        : done(last) && once(pages, [cv], 'updated') && !!m && !!mRevert && m.contentVersion === 'none' && m.adjustmentTimestamp === 'none'
          && m.modificationDate !== mRevert.modificationDate;
      say('contentVersion: favorite after revert keeps contentVersion and adjustmentTimestamp unchanged',
        ok, { pages: pages.length, before: mRevert, after: m });
    });
  } catch (e) {
    failedRun = true;
    throw e;
  } finally {
    // The library as the suite found it, but for the photo it hid, which no third-party app can reach again.
    const left = owned.filter((o) => !unremovable.has(o));
    if (left.length) {
      try {
        const deleted = edit([{ edit: 'delete', ids: left }])[0].length;
        if (!failedRun) say('the suite deletes the photos it imported', deleted === left.length, left.length);
      } catch (cleanupErr) {
        if (!failedRun) throw cleanupErr;
        console.error(`cleanup failed after error: ${cleanupErr?.message ?? cleanupErr}`);
      }
    }
  }
}
