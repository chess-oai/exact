// Verified https links (LLP 1038 D8): the declaration's refusals, the claims each host derives and the files each
// origin serves.
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { androidLinkFilters, androidLinkNotes, appleComponents, appleLinkDomains, claimedOrigin, defaultScope, linkClaims, processedId, webAuthCallback } from './links.mjs';
mkdirSync(resolve(import.meta.dir, '../target'), { recursive: true });
const webAuthCallbackOf = (url, manifest) => webAuthCallback(new URL(url), manifest);
import { appleAssociation, androidStatements, elsewhereFiles, writeLinkFiles } from '../host/web/association.mjs';

const CERT = Array(32).fill('AB').join(':');
// LLP 1038 D8's example.
const notes = { name: 'Notes', app: { id: 'com.example.notes', name: 'Notes', origin: 'https://notes.example' }, start_url: '/notes/', scope: '/notes/',
  handle_links: 'preferred', scope_extensions: [{ type: 'origin', origin: 'https://share.example' }], host: { ios: { team: 'TEAM' }, android: { certificates: [CERT] } } };
const appOf = (manifest) => ({ manifest, id: manifest.app.id, origin: manifest.app.origin ?? null });

// The app's host.web.authCallback is the web popup's return: association files for it let an installed app claim it.
test("the app's configured web callback publishes no association, as Exact's own does not", () => {
  const app = appOf({ ...notes, handle_links: 'auto', scope_extensions: [], host: { ...notes.host, web: { authCallback: '/oauth/callback' } } });
  const options = { callbacks: ['https://notes.example/oauth/callback'] };
  assert.equal(appleAssociation(app, options), null);
  assert.deepEqual(androidStatements(app, options), []);
  assert.deepEqual(elsewhereFiles(app, options), []);
  const old = { ...app.manifest, host: { ...app.manifest.host, android: { minimumOS: '11' } } };
  assert.deepEqual(androidLinkNotes(old, [{ host: 'other.example', exclude: [], claimed: [] }], options), []);
  const root = mkdtempSync(resolve(tmpdir(), 'exact-auth-links-'));
  try {
    assert.deepEqual(writeLinkFiles(root, app, options), []);
    assert.equal(existsSync(resolve(root, '.well-known')), false);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

// A raw applinks: entry claims the whole origin: its AASA claimed the moved callback page for the installed app.
test("a raw applinks domain leaves the app's configured web callback to the browser", () => {
  const app = appOf({ ...notes, handle_links: 'auto', scope_extensions: [], host: { ...notes.host, ios: { team: 'TEAM', associatedDomains: ['applinks:notes.example'] }, web: { authCallback: '/oauth/callback' } } });
  const components = appleAssociation(app).applinks.details[0].components;
  assert.deepEqual(components.filter((c) => c.exclude).map((c) => c['/']), ['/.exact/*', '/oauth/callback', '/oauth/callback.js']);
  assert.equal(webAuthCallbackOf('https://notes.example/%E0%A4%A', app.manifest), false, 'a malformed escape is no page and throws nothing');
});

// Derived sign-in (auth.google, auth.apple) grants no auth.callback: the AASA and the App Links claimed the moved page.
test("handle_links and raw App Links leave the app's configured web callback to the browser without a grant", () => {
  const web = { ...notes.host, web: { authCallback: '/oauth/callback' } }, own = ['/.exact/', '/oauth/callback', '/oauth/callback.js'];
  const claimed = appOf({ ...notes, scope: '/', start_url: '/', scope_extensions: [], host: web });
  assert.deepEqual(appleAssociation(claimed).applinks.details[0].components.filter((c) => c.exclude).map((c) => c['/']), ['/.exact/*', '/oauth/callback', '/oauth/callback.js']);
  assert.deepEqual(androidLinkFilters({ ...claimed.manifest, host: { ...web, android: { minimumOS: '15' } } }).map((f) => f.exclude), [own]);
  const raw = { ...notes, handle_links: 'auto', scope_extensions: [], host: { ...web, android: { minimumOS: '15', appLinks: [{ host: 'notes.example', pathPrefixes: ['/'] }] } } };
  assert.deepEqual(androidLinkFilters(raw).map((f) => f.exclude), [own]);
});

// A grant spelt with :443 is the origin's: matched by its text, it was left out of the claim's exclusions.
test('a callback grant written with the default port is excluded from its origin\'s claim', () => {
  const claims = linkClaims({ ...notes, scope: '/', start_url: '/' }, ['https://share.example:443/cb', 'https://notes.example:443/cb']);
  assert.deepEqual(claims.map((c) => c.exclude), [['/.exact/', '/cb'], ['/cb']]);
});

// links.mjs refused a schema-valid app.origin with a port, where bake/src/compat.rs keeps it, and the two disagreed.
test("the web popup's return is matched on the parsed origin and path, a port and dot segments included", () => {
  const moved = (origin) => ({ app: { origin }, host: { web: { authCallback: '/oauth/callback' } } });
  assert.equal(webAuthCallbackOf('https://app.example:443/oauth/callback', moved('https://app.example')), true);
  assert.equal(webAuthCallbackOf('https://app.example/x/../oauth/callback', moved('https://app.example')), true);
  assert.equal(webAuthCallbackOf('https://app.example:8443/oauth/callback', moved('https://app.example:8443')), true);
  assert.equal(webAuthCallbackOf('https://app.example/oauth/callback', moved('https://app.example:8443')), false);
});

test('https auth callbacks publish credentials and verified returns without claiming navigation', () => {
  const app = appOf({ ...notes, handle_links: 'auto', scope_extensions: [] });
  const callbacks = ['https://notes.example/cb', 'https://auth.example/cb', 'app.test:/cb'];
  const options = { callbacks };
  assert.deepEqual(appleAssociation(app, options), { webcredentials: { apps: ['TEAM.com.example.notes'] } });
  assert.equal(androidStatements(app, options)[0].relation[0], 'delegate_permission/common.handle_all_urls');
  const elsewhere = elsewhereFiles(app, options);
  assert.deepEqual(elsewhere.map((entry) => entry.origin), ['https://auth.example']);
  assert.deepEqual(elsewhere[0].files['apple-app-site-association'], { webcredentials: { apps: ['TEAM.com.example.notes'] } });
  assert.equal(elsewhere[0].files['assetlinks.json'][0].target.package_name, 'com.example.notes');
  const merged = elsewhereFiles(appOf(notes), { callbacks: ['https://share.example/cb'] })[0].files;
  assert.deepEqual(Object.keys(merged['apple-app-site-association']), ['applinks', 'webcredentials']);
  assert.deepEqual(merged['apple-app-site-association'].webcredentials.apps, ['TEAM.com.example.notes']);
  assert.equal(merged['assetlinks.json'].length, 1);
  assert.deepEqual(appleAssociation({ ...app, origin: `${app.origin}/` }, options), appleAssociation(app, options));
  const root = mkdtempSync(resolve(tmpdir(), 'exact-auth-links-'));
  try {
    writeLinkFiles(root, app, options);
    assert.deepEqual(JSON.parse(readFileSync(resolve(root, '.well-known/apple-app-site-association'))), appleAssociation(app, options));
    assert.deepEqual(JSON.parse(readFileSync(resolve(root, '.well-known/assetlinks.json'))), androidStatements(app, options));
  } finally { rmSync(root, { recursive: true, force: true }); }
});


test('escaped web popup callbacks derive no native domain association', () => {
  const app = appOf({ ...notes, handle_links: 'auto', scope_extensions: [] });
  for (const path of ['/.exact/auth/callback', '/%2Eexact/auth/callback', '/site/%2eexact/auth%2Fcallback']) {
    const options = { callbacks: [`https://notes.example${path}`, `https://auth.example${path}`] };
    assert.equal(appleAssociation(app, options), null, path);
    assert.deepEqual(androidStatements(app, options), [], path);
    assert.deepEqual(elsewhereFiles(app, options), [], path);
  }
});

test('callback-only association files name missing signing identities', () => {
  const root = mkdtempSync(resolve(tmpdir(), 'exact-auth-links-missing-'));
  try {
    for (const host of [{}, { ios: notes.host.ios }, { android: notes.host.android }]) {
      const app = appOf({ ...notes, handle_links: 'auto', scope_extensions: [], host });
      const lines = writeLinkFiles(root, app, { callbacks: ['https://notes.example/auth/return'] }).join('\n');
      assert.match(lines, /notes.example/);
      assert.equal(lines.includes('no host.ios.team'), !host.ios);
      assert.equal(lines.includes('no host.android.certificates'), !host.android);
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('Android 11 verification notes count native callback hosts beside navigation hosts', () => {
  const manifest = { ...notes, scope_extensions: [], host: { android: { minimumOS: '11' } } };
  const filters = androidLinkFilters(manifest);
  const callbacks = ['https://auth.example/return', 'https://auth.example/other', 'https://notes.example/cb'];
  assert.deepEqual(androidLinkNotes(manifest, filters, { callbacks }), [
    'App Links: below Android 12 one unverified host of notes.example, auth.example leaves all of them unverified']);
  assert.deepEqual(androidLinkNotes(manifest, filters, { callbacks: [
    'https://notes.example/cb', 'https://notes.example/other', 'https://popup.example/.exact/auth/callback',
    'https://popup.example/%2eexact/auth/callback', 'notes:/cb', 'http://127.0.0.1/return',
  ] }), []);
  assert.deepEqual(androidLinkNotes({ ...manifest, host: { android: { minimumOS: '12' } } }, filters, { callbacks }), []);
});

test('an external origin gets one association file for callbacks, passkeys and navigation', () => {
  const passkeys = ['share.example', 'passkeys.example', 'localhost', 'share.example'];
  const files = elsewhereFiles(appOf(notes), { callbacks: ['https://share.example/return'], passkeys });
  assert.deepEqual(files.map(entry => entry.origin), ['https://share.example', 'https://passkeys.example']);
  const shared = files[0].files;
  assert.deepEqual(Object.keys(shared['apple-app-site-association']), ['applinks', 'webcredentials']);
  assert.deepEqual(shared['apple-app-site-association'].webcredentials.apps, ['TEAM.com.example.notes']);
  assert.deepEqual(shared['assetlinks.json'].map(statement => statement.relation[0]), [
    'delegate_permission/common.handle_all_urls', 'delegate_permission/common.get_login_creds']);
  assert.deepEqual(files[1].files['assetlinks.json'].map(statement => statement.relation[0]), ['delegate_permission/common.get_login_creds']);
});

test('the declaration is refused where it is wrong, every problem named, and the removed boolean by name', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-links-'));
  const read = (manifest) => { writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest)); return readManifest(dir, 'notes'); };
  try {
    assert.equal(read(notes).handle_links, 'preferred');
    for (const [change, refusal] of [
      [{ handle_links: 'always' }, /handle_links: "always" is not one of "auto", "preferred", "not-preferred"/],
      [{ app: { id: 'com.example.notes', name: 'Notes' } }, /handle_links: "preferred" claims app.origin, which the manifest does not declare/],
      [{ app: { ...notes.app, origin: 'https://notes.example:8443' } }, /app.origin: https:\/\/notes.example:8443 names port 8443/],
      [{ scope: 'notes/' }, /scope: "notes\/" is not an absolute path/],
      [{ scope: '/notes/*' }, /scope: "\/notes\/\*" contains \*/],
      [{ scope: '/a/../notes/' }, /dot segment/],
      [{ scope: '/other/' }, /start_url: \/notes\/ is outside scope \/other\//],
      [{ scope_extensions: [{ type: 'url', origin: 'https://share.example' }] }, /scope_extensions\[0\].type: "url" is not "origin"/],
      [{ scope_extensions: [{ type: 'origin', origin: 'http://share.example' }] }, /is not https/],
      [{ scope_extensions: [{ type: 'origin', origin: 'https://share.example/x' }] }, /carries a path/],
      [{ scope_extensions: [{ type: 'origin', origin: 'https://*.share.example' }] }, /wildcard origin/],
      [{ scope_extensions: [{ type: 'origin', origin: 'https://NOTES.example:443' }] }, /repeats app.origin/],
      [{ handle_links: 'not-preferred', host: { ios: { associatedDomains: ['applinks:other.example'] } } }, /"not-preferred" beside host.ios.associatedDomains applinks:other.example/],
      [{ host: { ios: { associatedDomains: ['applinks:*.example'] } } }, /applinks:\*.example covers notes.example, which handle_links claims/],
      [{ host: { ios: { associatedDomains: true } } }, /host.ios.associatedDomains: true was removed: declare "handle_links": "preferred"/],
      [{ host: { ios: { associatedDomains: false } } }, /host.ios.associatedDomains: false was removed: delete it/],
    ]) assert.throws(() => read({ ...notes, ...change }), refusal, JSON.stringify(change));
    // Raw entries for what has no web name stay, a webcredentials: and a host the claims do not name among them.
    assert.ok(read({ ...notes, host: { ios: { associatedDomains: ['webcredentials:notes.example', 'applinks:other.example'] } } }));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('origins are normalized, the scope defaults to start_url\'s directory and the processed id is a URL', () => {
  assert.deepEqual(claimedOrigin('https://BÜCHER.example:443'), { origin: 'https://xn--bcher-kva.example', host: 'xn--bcher-kva.example' });
  assert.deepEqual(['/', '/notes', '/notes/', '/notes/index.html', '/notes/?a#b'].map(defaultScope), ['/', '/', '/notes/', '/notes/', '/notes/']);
  assert.equal(processedId(notes), 'https://notes.example/notes/');
  assert.equal(processedId({ ...notes, id: 'com.exact.caltrain' }), 'https://notes.example/com.exact.caltrain');
  assert.equal(processedId({ ...notes, app: { id: 'x' } }), null);
});

test('preferred claims app.origin within its scope and each extension whole; nothing else claims natively', async () => {
  assert.deepEqual(appleLinkDomains(notes), ['applinks:notes.example', 'applinks:share.example']);
  for (const handle_links of ['auto', 'not-preferred', undefined]) assert.deepEqual(linkClaims({ ...notes, handle_links }), []);
  // Exact's paths and an https callback on a claimed origin are left to the browser; Android names those in its scope.
  const callbacks = ['https://notes.example/notes/cb', 'https://share.example/done', 'https://notes.example/.exact/auth/callback', 'notes:/cb'];
  assert.deepEqual(linkClaims(notes, callbacks).map((c) => c.exclude), [['/.exact/', '/notes/cb'], ['/done']]);
  assert.deepEqual(androidLinkFilters(notes, callbacks), [
    { host: 'notes.example', pathPrefix: '/notes/', exclude: [], allow: '/notes/', claimed: ['/notes/cb'] },
    { host: 'share.example', pathPrefix: null, exclude: ['/done'], allow: '/', claimed: [] }]);
  // A narrower scope's own path would match first, so its exclusions move the scope into the groups from 15 on.
  const from15 = { ...notes, host: { android: { minimumOS: '15' } } };
  assert.deepEqual(androidLinkFilters(from15, callbacks)[0], { host: 'notes.example', pathPrefix: null, exclude: ['/notes/cb'], allow: '/notes/', claimed: [] });
  assert.deepEqual(androidLinkFilters({ ...notes, scope: '/', start_url: '/' })[0], { host: 'notes.example', pathPrefix: null, exclude: ['/.exact/'], allow: '/', claimed: [] });
  assert.match(androidLinkNotes(notes, androidLinkFilters(notes, callbacks), { signsIn: true }).at(-1), /notes.example\/notes\/cb opens the app rather than the browser on every Android release/);
  // The notes name the limits of the releases an APK supports.
  const filters = androidLinkFilters({ ...notes, scope: '/', start_url: '/' });
  assert.deepEqual(androidLinkNotes({ ...notes, host: { android: { minimumOS: '15' } } }, filters, { signsIn: true }), []);
  assert.deepEqual(androidLinkNotes(notes, filters), [], 'an app that signs in nowhere');
  const old = androidLinkNotes({ ...notes, host: { android: { minimumOS: '11' } } }, filters, { signsIn: true });
  assert.equal(old.length, 2);
  assert.match(old[0], /below Android 12 one unverified host of notes.example, share.example/);
  assert.match(androidLinkNotes({ ...notes, host: { android: { minimumOS: '14' } } }, filters, { signsIn: true })[0], /below Android 15 notes.example\/.exact\/ opens the app rather than the browser/);
  // The binary's metadata: Apple's signed hosts, Android's hosts and paths.
  const { nativeManifestMetadata, webAppManifest } = await import('./app.mjs');
  assert.deepEqual(nativeManifestMetadata(notes, 'ios').links, ['applinks:notes.example', 'applinks:share.example']);
  assert.deepEqual(nativeManifestMetadata(notes, 'android').links.map((f) => [f.host, f.pathPrefix]), [['notes.example', '/notes/'], ['share.example', null]]);
  assert.equal(nativeManifestMetadata(notes, 'web').links, undefined);
  // The web manifest copies the three as written.
  const web = webAppManifest({ ...notes, handle_links: 'auto' }, 'Notes');
  assert.deepEqual([web.handle_links, web.scope, web.scope_extensions], ['auto', '/notes/', notes.scope_extensions]);
});

test('the deployed origin\'s files are written merged and every other origin\'s are printed (LLP 1038 D8 example)', () => {
  const app = appOf(notes);
  assert.deepEqual(appleAssociation(app), { applinks: { details: [{ appIDs: ['TEAM.com.example.notes'], components: [{ '/': '/.exact/*', exclude: true }, { '/': '/notes/*' }] }] } });
  const links = { relation: ['delegate_permission/common.handle_all_urls'], target: { namespace: 'android_app', package_name: 'com.example.notes', sha256_cert_fingerprints: [CERT] } };
  assert.deepEqual(androidStatements(app, { passkeys: true }), [links, { ...links, relation: ['delegate_permission/common.get_login_creds'] }]);
  assert.deepEqual(elsewhereFiles(app), [{ origin: 'https://share.example', files: {
    'apple-app-site-association': { applinks: { details: [{ appIDs: ['TEAM.com.example.notes'], components: [{ '/': '/*' }] }] } },
    'assetlinks.json': [links], 'web-app-origin-association': { 'https://notes.example/notes/': {} } } }]);
  // The web file is printed whatever handle_links says; raw applinks hosts print their Apple file.
  assert.deepEqual(elsewhereFiles(appOf({ ...notes, handle_links: undefined, host: { ios: { team: 'TEAM', associatedDomains: ['applinks:*.raw.example'] } } }))
    .map(({ origin, files }) => [origin, Object.keys(files)]), [['https://share.example', ['web-app-origin-association']], ['https://raw.example', ['apple-app-site-association']]]);
  const root = mkdtempSync(resolve(tmpdir(), 'exact-link-files-'));
  try {
    const lines = writeLinkFiles(root, app, { passkeys: ['notes.example'] });
    assert.deepEqual(Object.keys(JSON.parse(readFileSync(resolve(root, '.well-known/apple-app-site-association'), 'utf8'))), ['applinks', 'webcredentials']);
    assert.equal(JSON.parse(readFileSync(resolve(root, '.well-known/assetlinks.json'), 'utf8')).length, 2);
    assert.equal(lines[0], 'links: notes.example/notes/, share.example open the app');
    assert.deepEqual(lines.slice(2).map((l) => l.split(' ').slice(0, 5).join(' ')), ['links: https://share.example must serve /.well-known/apple-app-site-association',
      'links: https://share.example must serve /.well-known/assetlinks.json', 'links: https://share.example must serve /.well-known/web-app-origin-association']);
    // Without a team or certificates the build names what it could not write.
    rmSync(resolve(root, '.well-known'), { recursive: true });
    const bare = writeLinkFiles(root, appOf({ ...notes, host: {} }));
    assert.match(bare[0], /no host.ios.team \(no apple-app-site-association: iOS and macOS verify none\), no host.android.certificates/);
    assert.equal(existsSync(resolve(root, '.well-known')), false);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('the files name the base app, whatever variant the build is for (LLP 1030.008 D8)', () => {
  const variant = { ...notes, app: { ...notes.app, id: 'com.example.notes.dev' }, variant: { name: 'dev', base: 'com.example.notes' },
    host: { ...notes.host, android: { ...notes.host.android, id: 'com.example.notes_android.dev' }, ios: { team: 'TEAM', appClip: {} } } };
  const app = appOf(variant);
  assert.deepEqual(appleAssociation(app).applinks.details[0].appIDs, ['TEAM.com.example.notes']);
  assert.deepEqual(appleAssociation(app).appclips.apps, ['TEAM.com.example.notes.Clip']);
  assert.equal(androidStatements(app)[0].target.package_name, 'com.example.notes_android');
});

test('the deployed origin\'s Apple file: applinks where a claim covers its host, the App Clip beside them', () => {
  const app = { id: 'com.exact.test', displayName: 'Test', origin: 'https://exact.test', manifest: { handle_links: 'preferred', app: { id: 'com.exact.test', origin: 'https://exact.test' }, host: { ios: { appClip: {}, team: 'TEAM' } } } };
  assert.deepEqual(appleAssociation(app), {
    applinks: { details: [{ appIDs: ['TEAM.com.exact.test'], components: [{ '/': '/.exact/*', exclude: true }, { '/': '/*' }] }] },
    appclips: { apps: ['TEAM.com.exact.test.Clip'] },
  });
  assert.equal(appleAssociation({ ...app, manifest: { ...app.manifest, host: { ios: { appClip: {} } } } }), null, 'no team, no file');
  const listed = (associatedDomains) => ({ ...app, manifest: { host: { ios: { associatedDomains, appClip: {}, team: 'TEAM' } } } });
  assert.deepEqual(Object.keys(appleAssociation({ ...listed([]) }, { webcredentials: true })), ['webcredentials']);
  assert.deepEqual(appleAssociation(listed(['applinks:exact.test'])).applinks.details[0].components, [{ '/': '/.exact/*', exclude: true }, { '/': '/*' }]);
  assert.equal(appleAssociation(listed(['applinks:other.example'])), null);
  assert.equal(appleAssociation(listed([])), null);
  assert.deepEqual(Object.keys(appleAssociation(listed(['applinks:exact.test?mode=developer']))), ['applinks', 'appclips']);
  assert.deepEqual([['applinks:*.exact.test'], ['applinks:*.test'], ['applinks:*.xexact.test']].map((l) => !!appleAssociation(listed(l))), [true, true, false]);
  assert.equal(appleAssociation({ ...app, origin: undefined }), null, 'no origin, no host to claim');
});

test('Android: one autoVerify https filter per claimed host, its scope and, from 15, its exclusions', async () => {
  const { withAppLinks, withProtocolHandlers, withAuthCallbacks } = await import('./android-manifest.mjs');
  assert.equal(withAppLinks('unchanged', []), 'unchanged');
  const xml = withAuthCallbacks(withAppLinks(withProtocolHandlers('', { protocol_handlers: [{ protocol: 'notes', url: '/open?u=%s' }] }),
    androidLinkFilters({ ...notes, scope: '/', start_url: '/' }, ['https://notes.example/cb'])), ['notes:/cb']);
  assert.equal((xml.match(/<activity /g) ?? []).length, 1);
  assert.equal((xml.match(/android:autoVerify="true"/g) ?? []).length, 2);
  assert.match(xml, /<data android:scheme="https" \/>\n\s*<data android:host="notes.example" \/>\n\s*<uri-relative-filter-group android:allow="false">\n\s*<data android:pathPrefix="\/.exact\/" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/cb" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group>\n\s*<data android:pathPrefix="\/" \/>/);
  assert.match(xml, /<data android:host="share.example" \/>\n\s*<\/intent-filter>/);
  const scoped = withAppLinks('', androidLinkFilters(notes));
  assert.match(scoped, /<data android:host="notes.example" \/>\n\s*<data android:pathPrefix="\/notes\/" \/>\n\s*<\/intent-filter>/);
});

test('a Mac profile signs the links when it can, and a build without one says links open in the browser', async () => {
  const { macProfileNeeds, macProfileEntitlements } = await import('../host/apple/presence.mjs');
  const app = appOf(notes);
  const needs = macProfileNeeds({ inputs: { grantCeiling: '' }, reach: {} }, app);
  assert.deepEqual(needs, [{ entitlement: 'com.apple.developer.associated-domains', lines: 'handle_links "preferred"', mandatory: false,
    effect: 'links to notes.example, share.example open in the browser' }]);
  const signed = macProfileEntitlements(app, { prefix: 'TEAM', team: 'TEAM', dev: false }, needs, { reach: { auth: { associatedDomains: ['webcredentials:notes.example'] } } });
  assert.deepEqual(signed['com.apple.developer.associated-domains'], ['webcredentials:notes.example', 'applinks:notes.example', 'applinks:share.example']);
});


test('root bases keep native claims and other link preferences permit a mounted site', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-link-base-'));
  try {
    for (const base of [undefined, '/']) {
      const manifest = { ...notes, host: { ...notes.host, web: { base } } };
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
      assert.deepEqual(linkClaims(readManifest(dir, 'notes')), linkClaims(notes));
    }
    for (const handle_links of [undefined, 'auto', 'not-preferred']) {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ ...notes, handle_links, host: { web: { base: '/app/' } } }));
      assert.deepEqual(linkClaims(readManifest(dir, 'notes')), []);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Android excludes the Exact directory and its descendants', async () => {
  const { withAppLinks } = await import('./android-manifest.mjs');
  const manifest = { ...notes, start_url: '/', scope: '/', host: {
    ...notes.host, web: { base: '/' }, android: { ...notes.host.android, minimumOS: '15' },
  } };
  const xml = withAppLinks('', androidLinkFilters(manifest));
  assert.match(xml, /android:allow="false">\s*<data android:pathPrefix="\/\.exact\/"/);
  assert.doesNotMatch(xml, /android:path="\/\.exact\/"/);
  assert.match(xml, /<uri-relative-filter-group>\s*<data android:pathPrefix="\/"/);
});

test('mounted preferred claims publish the scope and exclude the mounted Exact tree', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-mounted-links-'));
  try {
    const manifest = { ...notes, host: { ...notes.host, web: { base: '/app/' }, android: { minimumOS: '15' } } };
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const app = appOf(readManifest(dir, 'notes'));
    assert.deepEqual(appleAssociation(app).applinks.details[0].components, [{ '/': '/app/.exact/*', exclude: true }, { '/': '/app/notes/*' }]);
    assert.equal(androidLinkFilters(app.manifest)[0].pathPrefix, '/app/notes/');
    const { withAppLinks } = await import('./android-manifest.mjs');
    const whole = { ...app.manifest, start_url: '/', scope: '/' };
    assert.match(withAppLinks('', androidLinkFilters(whole)), /android:pathPrefix="\/app\/\.exact\/"/);
    assert.equal(linkClaims(app.manifest)[1].scope, '/');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('native metadata and Apple plists bake the incoming web mount', async () => {
  const { nativeManifestMetadata } = await import('./app.mjs');
  const { infoPlist, macInfoPlist } = await import('../host/apple/build.mjs');
  const manifest = { ...notes, host: { ...notes.host, web: { base: '/app/' } } };
  const mount = { origin: notes.app.origin, base: '/app/' };
  for (const platform of ['ios', 'macos', 'android', 'linux', 'windows']) {
    assert.deepEqual(nativeManifestMetadata(manifest, platform).webMount, mount);
    assert.equal(nativeManifestMetadata(notes, platform).webMount, undefined);
  }
  for (const plist of [infoPlist({ ...appOf(manifest), displayName: 'Notes' }), macInfoPlist({ ...appOf(manifest), displayName: 'Notes' })]) {
    assert.match(plist, /<key>ExactWebMount<\/key>/);
    assert.match(plist, /<key>base<\/key>\s*<string>\/app\/<\/string>/);
  }
});

test('JavaScript derives callback associations and preserves a bake\'s passkeys', () => {
  const root = resolve(import.meta.dir, '..'), dir = mkdtempSync(resolve(root, 'target/web-js-associations-'));
  const cert = Array(32).fill('AB').join(':');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Associations', rust: false,
      app: { id: 'test.associations', name: 'Associations', origin: 'https://app.example' },
      host: { ios: { team: 'TEAM' }, android: { certificates: [cert] } } }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource label = label() as shape string\n  view\n    text label\n');
    writeFileSync(resolve(dir, 'app.ts'), "export const grants = 'auth.passkey app.example\\nauth.passkey auth.example\\nauth.session https://as.test\\nauth.callback https://app.example/auth/return\\nauth.callback https://auth.example/return';\nexport const answer = () => 'Sign in';\n");
    const env = { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: resolve(dir, 'bake') };
    const standalone = resolve(dir, 'standalone');
    const unbaked = spawnSync(process.execPath, ['host/web-js/build.mjs', 'associations', '--out', standalone, '--render', 'none'], {
      cwd: root, env, encoding: 'utf8',
    });
    expect(unbaked.status, unbaked.stdout + unbaked.stderr).toBe(0);
    expect(JSON.parse(readFileSync(resolve(standalone, '.well-known/apple-app-site-association'))).webcredentials.apps).toEqual(['TEAM.test.associations']);
    expect(JSON.parse(readFileSync(resolve(standalone, '.well-known/assetlinks.json'))).map(s => s.relation[0])).toEqual([
      'delegate_permission/common.handle_all_urls']);
    expect(unbaked.stdout + unbaked.stderr).not.toContain('delegate_permission/common.get_login_creds');
    const baked = spawnSync(process.execPath, ['host/web/build.mjs', 'associations', '--bake'], { cwd: root, env, encoding: 'utf8' });
    expect(baked.status, baked.stdout + baked.stderr).toBe(0);
    const output = baked.stdout + baked.stderr;
    const external = output.split('\n').filter(line => line.startsWith('links: https://auth.example must serve /.well-known/assetlinks.json '));
    expect(external).toHaveLength(1);
    expect(JSON.parse(external[0].slice(external[0].indexOf(' [') + 1)).map(statement => statement.relation[0])).toEqual([
      'delegate_permission/common.handle_all_urls', 'delegate_permission/common.get_login_creds']);
    expect(output.match(/\/\.well-known\/assetlinks\.json /g)).toHaveLength(1);
    const bake = env.EXACT_WEB_DIST, out = resolve(dir, 'web');
    const names = ['apple-app-site-association', 'assetlinks.json'];
    const files = names.map(name => readFileSync(resolve(bake, '.well-known', name), 'utf8'));
    expect(JSON.parse(files[0]).webcredentials.apps).toEqual(['TEAM.test.associations']);
    expect(JSON.parse(files[1]).map(s => s.relation[0])).toEqual([
      'delegate_permission/common.handle_all_urls', 'delegate_permission/common.get_login_creds']);
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'associations', '--production', '--plan', resolve(bake, 'app.plan'), '--out', out, '--render', 'none'], {
      cwd: root, env, encoding: 'utf8',
    });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    expect(names.map(name => readFileSync(resolve(out, '.well-known', name), 'utf8'))).toEqual(files);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 300_000);

test('link_scopes claims multiple prefixes and exact paths per origin without polluting manifest.json (#2578)', async () => {
  const { readManifest, webAppManifest } = await import('./app.mjs');
  const { withAppLinks } = await import('./android-manifest.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-link-scopes-'));
  const manifest = {
    name: 'Site',
    app: { id: 'com.example.site', name: 'Site', origin: 'https://example.com' },
    handle_links: 'preferred',
    scope_extensions: [{ type: 'origin', origin: 'https://www.example.com' }],
    link_scopes: [
      { origin: 'https://example.com', pathPrefixes: ['/zh/a/', '/a/', '/b/'], paths: ['/a'] },
      { origin: 'https://www.example.com', pathPrefixes: ['/a/', '/help/'] },
    ],
    host: { ios: { team: 'TEAM' }, android: { certificates: [CERT] } },
  };
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const parsed = readManifest(dir, 'site');
    const web = webAppManifest(parsed, 'Site');
    assert.equal('link_scopes' in web, false, 'link_scopes stays out of W3C manifest.json');
    assert.deepEqual(web.scope_extensions, [{ type: 'origin', origin: 'https://www.example.com' }]);
    assert.deepEqual(appleLinkDomains(parsed), ['applinks:example.com', 'applinks:www.example.com']);

    // Apple AASA gets exact match + prefix matchers after exclusions.
    const app = appOf(parsed);
    assert.deepEqual(appleAssociation(app).applinks.details[0].components, [
      { '/': '/.exact/*', exclude: true },
      { '/': '/a' },
      { '/': '/a/*' },
      { '/': '/b/*' },
      { '/': '/zh/a/*' },
    ]);
    const other = elsewhereFiles(app).find((e) => e.origin === 'https://www.example.com');
    assert.deepEqual(other.files['apple-app-site-association'].applinks.details[0].components, [
      { '/': '/a/*' },
      { '/': '/help/*' },
    ]);
    assert.equal(other.files['assetlinks.json'][0].relation[0], 'delegate_permission/common.handle_all_urls');

    // Android gets one autoVerify filter per host; /.exact/ is outside claimed paths so no filter group is needed.
    const xml12 = withAppLinks('', androidLinkFilters(parsed, ['https://example.com/outside/cb']));
    assert.equal((xml12.match(/android:autoVerify="true"/g) ?? []).length, 2);
    assert.match(xml12, /<data android:host="example.com" \/>\n\s*<data android:pathPrefix="\/a\/" \/>\n\s*<data android:pathPrefix="\/b\/" \/>\n\s*<data android:pathPrefix="\/zh\/a\/" \/>\n\s*<data android:path="\/a" \/>\n\s*<\/intent-filter>/);
    assert.doesNotMatch(xml12, /uri-relative-filter-group/);

    // Callback inside a claimed prefix: below Android 15 keeps outer matchers and warns; from 15 moves all matchers into groups.
    const cb = ['https://example.com/a/cb'];
    const filters12 = androidLinkFilters(parsed, cb);
    assert.deepEqual(filters12[0].claimed, ['/a/cb']);
    assert.match(androidLinkNotes(parsed, filters12, { signsIn: true })[0], /example.com\/a\/cb opens the app/);
    const xml15 = withAppLinks('', androidLinkFilters({ ...parsed, host: { ...parsed.host, android: { ...parsed.host.android, minimumOS: '15' } } }, cb));
    assert.match(xml15, /<data android:host="example.com" \/>\n\s*<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/a\/cb" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group>\n\s*<data android:pathPrefix="\/a\/" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group>\n\s*<data android:pathPrefix="\/b\/" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group>\n\s*<data android:pathPrefix="\/zh\/a\/" \/>\n\s*<\/uri-relative-filter-group>\n\s*<uri-relative-filter-group>\n\s*<data android:path="\/a" \/>\n\s*<\/uri-relative-filter-group>/);

    // Mounted app.origin receives host.web.base once; external origins stay origin-relative.
    const mounted = { ...parsed, host: { ...parsed.host, web: { base: '/app/' } } };
    assert.deepEqual(linkClaims(mounted)[0].pathPrefixes, ['/app/a/', '/app/b/', '/app/zh/a/']);
    assert.deepEqual(linkClaims(mounted)[0].paths, ['/app/a']);
    assert.deepEqual(linkClaims(mounted)[1].pathPrefixes, ['/a/', '/help/']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('host.android.appLinks claims multiple prefixes beside host.ios.associatedDomains without handle_links (#2578)', async () => {
  const { readManifest, nativeManifestMetadata } = await import('./app.mjs');
  const { withAppLinks } = await import('./android-manifest.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-applinks-'));
  const manifest = {
    name: 'Shared',
    app: { id: 'com.example.shared', name: 'Shared', origin: 'https://example.com' },
    host: {
      ios: { team: 'TEAM', associatedDomains: ['applinks:example.com', 'applinks:www.example.com'] },
      android: {
        certificates: [CERT],
        appLinks: [
          { host: 'example.com', pathPrefixes: ['/a/', '/zh/a/', '/b/'], paths: ['/help'] },
          { host: 'www.example.com', pathPrefixes: ['/a/', '/zh/a/', '/b/'] },
        ],
      },
      web: { base: '/app/' },
    },
  };
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const parsed = readManifest(dir, 'shared');
    assert.deepEqual(linkClaims(parsed), []);
    // Raw Android paths are origin-relative (never prefixed with host.web.base).
    const filters = androidLinkFilters(parsed);
    assert.equal(filters.length, 2);
    assert.deepEqual(filters[0].pathPrefixes, ['/a/', '/b/', '/zh/a/']);
    assert.deepEqual(filters[0].paths, ['/help']);
    assert.equal(nativeManifestMetadata(parsed, 'android').links.length, 2);

    const xml = withAppLinks('', filters);
    assert.equal((xml.match(/android:autoVerify="true"/g) ?? []).length, 2);
    assert.match(xml, /<data android:host="example.com" \/>\n\s*<data android:pathPrefix="\/a\/" \/>\n\s*<data android:pathPrefix="\/b\/" \/>\n\s*<data android:pathPrefix="\/zh\/a\/" \/>\n\s*<data android:path="\/help" \/>/);
    assert.match(xml, /<data android:host="www.example.com" \/>\n\s*<data android:pathPrefix="\/a\/" \/>\n\s*<data android:pathPrefix="\/b\/" \/>\n\s*<data android:pathPrefix="\/zh\/a\/" \/>/);

    // Association files: assetlinks.json written for app.origin and printed for www.example.com.
    const app = appOf(parsed);
    assert.equal(androidStatements(app)[0].relation[0], 'delegate_permission/common.handle_all_urls');
    const www = elsewhereFiles(app).find((e) => e.origin === 'https://www.example.com');
    assert.equal(www.files['assetlinks.json'][0].relation[0], 'delegate_permission/common.handle_all_urls');
    assert.ok(www.files['apple-app-site-association']);
    const root = mkdtempSync(resolve(tmpdir(), 'exact-android-applinks-out-'));
    try {
      const lines = writeLinkFiles(root, app);
      assert.match(lines[0], /open the Android app/);
      assert.equal(existsSync(resolve(root, '.well-known/assetlinks.json')), true);
    } finally { rmSync(root, { recursive: true, force: true }); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('link_scopes and host.android.appLinks validation refusals (#2578)', async () => {
  const { readManifest } = await import('./app.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-link-refusals-'));
  const read = (manifest) => { writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest)); return readManifest(dir, 'notes'); };
  try {
    for (const [manifest, refusal] of [
      [{ ...notes, handle_links: 'auto', link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/'] }] }, /link_scopes: requires "handle_links": "preferred"/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example' }] }, /declare at least one path in pathPrefixes or paths/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a'] }] }, /must end with "\/" so Android pathPrefix does not match sibling prefixes like "\/ax"/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/', '/a/b/'] }] }, /already covers "\/a\/b\/"/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/'], paths: ['/a/1'] }] }, /"\/a\/1" is already covered by pathPrefix "\/a\/"/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/%20/'] }] }, /contains %; write the decoded path/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a//b/'] }] }, /empty path segment/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/'] }, { origin: 'https://NOTES.example:443', pathPrefixes: ['/b/'] }] }, /repeats another entry/],
      [{ ...notes, link_scopes: [{ origin: 'https://notes.example', pathPrefixes: ['/a/'] }], host: { ios: { associatedDomains: ['applinks:notes.example'] } } }, /covers notes.example, which handle_links claims/],
      [{ ...notes, host: { android: { appLinks: [{ host: 'notes.example', pathPrefixes: ['/a/'] }] } } }, /host.android.appLinks: notes.example is already claimed by handle_links/],
      [{ ...notes, handle_links: 'not-preferred', host: { android: { appLinks: [{ host: 'other.example', pathPrefixes: ['/a/'] }] } } }, /"not-preferred" beside host.android.appLinks/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'https://other.example', pathPrefixes: ['/a/'] }] } } }, /includes a scheme/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: '*.other.example', pathPrefixes: ['/a/'] }] } } }, /is a wildcard host/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathPrefixes: ['/a/'] }, { host: 'OTHER.example', pathPrefixes: ['/b/'] }] } } }, /repeats another entry/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example' }] } } }, /declare at least one path in pathPrefixes, paths or pathAdvancedPatterns/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/[^/+/builds'] }] } } }, /unclosed "\["/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/[]/builds'] }] } } }, /empty character class/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/a{3,1}'] }] } } }, /inverted "\{3,1\}"/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/a{2147483648}'] }] } } }, /32-bit integer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/accounts/a{1,${'9'.repeat(320)}}`] }] } } }, /32-bit integer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/accounts/a{${'9'.repeat(320)}}`] }] } } }, /32-bit integer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/a++'] }] } } }, /unexpected "\+" quantifier/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/accounts/foo\\'] }] } } }, /trailing|unescaped backslash/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/a/\\.\\./b'] }] } } }, /dot segment/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/a/x{0}\\./b'] }] } } }, /dot segment/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/${'a'.repeat(2046)}`] }] } } }, /PatternMatcher buffer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/[${'a'.repeat(1022)}]`] }] } } }, /PatternMatcher buffer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/${'a'.repeat(2041)}b{1}`] }] } } }, /PatternMatcher buffer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: [`/${'a{1,}'.repeat(410)}`] }] } } }, /PatternMatcher buffer limit/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathAdvancedPatterns: ['/a/\u0007b'] }] } } }, /control characters/],
      [{ ...notes, handle_links: 'auto', host: { android: { appLinks: [{ host: 'other.example', pathPrefixes: ['/accounts/'], pathAdvancedPatterns: ['/accounts/[^/]+/builds/[^/]+'] }] } } }, /already covered by pathPrefix "\/accounts\/"/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['https://expo.dev'] } } }, /includes a scheme/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['*.expo.dev'] } } }, /is a wildcard host/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['expo.dev', 'EXPO.dev'] } } }, /repeats another entry/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ["bad'.example"] } } }, /bare hostname|valid DNS hostname/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['x..example'] } } }, /valid DNS hostname/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['-bad.example'] } } }, /valid DNS hostname/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['a%20b.example'] } } }, /bare hostname/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['expo\u0007.dev'] } } }, /control characters/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['0x7f.1'] } } }, /canonical IPv4/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['0177.0.0.1'] } } }, /canonical IPv4/],
      [{ ...notes, handle_links: 'auto', host: { android: { webCredentials: ['2130706433'] } } }, /canonical IPv4/],
    ]) assert.throws(() => read(manifest), refusal, JSON.stringify(manifest.link_scopes ?? manifest.host));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('host.android.appLinks emits android:pathAdvancedPattern with XML escaping and Android 15+ exclusion grouping', async () => {
  const { readManifest, nativeManifestMetadata } = await import('./app.mjs');
  const { withAppLinks } = await import('./android-manifest.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-advanced-'));
  const manifest = {
    name: 'Services',
    app: { id: 'dev.expo.services', name: 'Expo Services' },
    host: {
      ios: { team: 'TEAM', associatedDomains: ['applinks:expo.dev'] },
      android: {
        minimumOS: '12',
        certificates: [CERT],
        appLinks: [{
          host: 'expo.dev',
          pathAdvancedPatterns: [
            '/accounts/[^/]+/projects/[^/]+/builds/[^/]+',
            '/accounts/[^/]+/projects/[^/]+/observe/.*',
            '/files/[^/.]+\\.pdf',
            '/a/./b',
          ],
        }],
      },
    },
  };
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const parsed = readManifest(dir, 'services');
    const filters = androidLinkFilters(parsed);
    assert.equal(filters.length, 1);
    assert.deepEqual(filters[0].pathAdvancedPatterns, [
      '/a/./b',
      '/accounts/[^/]+/projects/[^/]+/builds/[^/]+',
      '/accounts/[^/]+/projects/[^/]+/observe/.*',
      '/files/[^/.]+\\.pdf',
    ]);
    assert.equal(nativeManifestMetadata(parsed, 'android').links.length, 1);

    const xml = withAppLinks('', filters);
    assert.match(xml, /<data android:pathAdvancedPattern="\/accounts\/\[\^\/\]\+\/projects\/\[\^\/\]\+\/builds\/\[\^\/\]\+" \/>/);
    assert.match(xml, /<data android:pathAdvancedPattern="\/accounts\/\[\^\/\]\+\/projects\/\[\^\/\]\+\/observe\/\.\*" \/>/);
    assert.match(xml, /<data android:pathAdvancedPattern="\/files\/\[\^\/\.\]\+\\\\\.pdf" \/>/);

    // When an HTTPS auth callback matches a pattern (including percent-encoded paths) on Android 15+,
    // matchers move into uri-relative-filter-group.
    const cb = ['https://expo.dev/accounts/a%20b/projects/app/observe/callback'];
    const filters15 = androidLinkFilters({ ...parsed, host: { ...parsed.host, android: { ...parsed.host.android, minimumOS: '15' } } }, cb);
    const xml15 = withAppLinks('', filters15);
    assert.match(xml15, /<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/accounts\/a b\/projects\/app\/observe\/callback" \/>/);
    assert.match(xml15, /<uri-relative-filter-group>\n\s*<data android:pathAdvancedPattern="\/accounts\/\[\^\/\]\+\/projects\/\[\^\/\]\+\/observe\/\.\*" \/>/);
    assert.doesNotMatch(xml15, /<data android:host="expo.dev" \/>\n\s*<data android:pathAdvancedPattern=/);

    // /.exact/ directory intersection catches nested patterns like /\.exact/auth/[a-z]+\.js on app.origin.
    const ownParsed = {
      ...parsed,
      app: { ...parsed.app, origin: 'https://expo.dev' },
      host: { ...parsed.host, android: { minimumOS: '15', appLinks: [{ host: 'expo.dev', pathAdvancedPatterns: ['/\\.exact/auth/[a-z]+\\.js'] }] } },
    };
    const ownXml = withAppLinks('', androidLinkFilters(ownParsed));
    assert.match(ownXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:pathPrefix="\/\.exact\/" \/>/);
    assert.match(ownXml, /<uri-relative-filter-group>\n\s*<data android:pathAdvancedPattern="\/\\\\\.exact\/auth\/\[a-z\]\+\\\\\.js" \/>/);

    // Escaped hyphen in [a\-z] matches literal '-', not 'm'; non-backtracking [^/]+\.pdf does not match /files/a.pdf.
    const classParsed = {
      ...parsed,
      host: { ...parsed.host, android: { minimumOS: '15', appLinks: [{ host: 'expo.dev', pathAdvancedPatterns: ['/x/[a\\-z]', '/files/[^/]+\\.pdf'] }] } },
    };
    const noMatchFilters = androidLinkFilters(classParsed, ['https://expo.dev/x/m', 'https://expo.dev/files/a.pdf']);
    assert.deepEqual(noMatchFilters[0].exclude, []);
    const dashMatchFilters = androidLinkFilters(classParsed, ['https://expo.dev/x/-']);
    assert.deepEqual(dashMatchFilters[0].exclude, ['/x/-']);

    // Boundary: compiled PatternMatcher storage at 2046 ints (AOSP max) is accepted (2047 is refused above).
    for (const pattern of [`/${'a'.repeat(2045)}`, `/[${'a'.repeat(1021)}]`, `/${'a'.repeat(2040)}b{1}`]) {
      writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
        ...manifest,
        host: { ...manifest.host, android: { minimumOS: '12', certificates: [CERT], appLinks: [{ host: 'expo.dev', pathAdvancedPatterns: [pattern] }] } },
      }));
      assert.equal(androidLinkFilters(readManifest(dir, 'services')).length, 1);
    }

    // External literal and percent-encoded /.exact/ callbacks stay exact android:path exclusions (never dropped or widened to pathPrefix).
    for (const externalExactCb of [
      ['https://expo.dev/%2Eexact%2F'],
      ['https://expo.dev/.exact/'],
    ]) {
      const externalExactXml = withAppLinks('', androidLinkFilters({
        ...parsed,
        host: { ...parsed.host, android: { minimumOS: '15', appLinks: [{ host: 'expo.dev', pathPrefixes: ['/'] }] } },
      }, externalExactCb));
      assert.match(externalExactXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/\.exact\/" \/>/);
      assert.doesNotMatch(externalExactXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:pathPrefix="\/\.exact\/" \/>/);
    }
    const externalCallbackXml = withAppLinks('', androidLinkFilters({
      ...parsed,
      host: { ...parsed.host, android: { minimumOS: '15', appLinks: [{ host: 'expo.dev', pathPrefixes: ['/'] }] } },
    }, ['https://expo.dev/.exact/auth/callback']));
    assert.match(externalCallbackXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/\.exact\/auth\/callback" \/>/);

    // A claimed pathPrefix nested inside a mounted app.origin's ownDir still triggers the allow="false" deny group.
    const nestedOwnXml = withAppLinks('', androidLinkFilters({
      ...parsed,
      app: { ...parsed.app, origin: 'https://notes.example' },
      host: {
        ...parsed.host,
        web: { base: '/mount/' },
        android: { minimumOS: '15', appLinks: [{ host: 'notes.example', pathPrefixes: ['/mount/.exact/auth/'] }] },
      },
    }));
    assert.match(nestedOwnXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:pathPrefix="\/mount\/\.exact\/" \/>/);
    assert.match(nestedOwnXml, /<uri-relative-filter-group>\n\s*<data android:pathPrefix="\/mount\/\.exact\/auth\/" \/>/);
    assert.doesNotMatch(nestedOwnXml, /<data android:host="notes\.example" \/>\n\s*<data android:pathPrefix=/);

    // On a mounted app.origin, a callback under /.exact/ (outside /mount/.exact/) stays an exact exclusion.
    const mountedCbXml = withAppLinks('', androidLinkFilters({
      ...parsed,
      app: { ...parsed.app, origin: 'https://notes.example' },
      host: {
        ...parsed.host,
        web: { base: '/mount/' },
        android: { minimumOS: '15', appLinks: [{ host: 'notes.example', pathPrefixes: ['/'] }] },
      },
    }, ['https://notes.example/.exact/cb', 'https://notes.example/mount/.exact/auth/callback']));
    assert.match(mountedCbXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:pathPrefix="\/mount\/\.exact\/" \/>/);
    assert.match(mountedCbXml, /<uri-relative-filter-group android:allow="false">\n\s*<data android:path="\/\.exact\/cb" \/>/);
    assert.doesNotMatch(mountedCbXml, /android:path="\/mount\/\.exact\/auth\/callback"/);

    // Apple AASA keeps literal external /.exact/ callbacks exact (never widened to /.exact/*) and only widens app.origin's ownDir.
    const externalAasa = elsewhereFiles(appOf(notes), { callbacks: ['https://share.example/.exact/'] })
      .find((e) => e.origin === 'https://share.example').files['apple-app-site-association'].applinks.details[0].components;
    assert.deepEqual(externalAasa, [{ '/': '/.exact/', exclude: true }, { '/': '/*' }]);
    const mountedNotes = { ...notes, host: { ...notes.host, web: { base: '/mount/' } } };
    const mountedAasa = appleAssociation(appOf(mountedNotes), { callbacks: ['https://notes.example/.exact/'] }).applinks.details[0].components;
    assert.deepEqual(mountedAasa, [
      { '/': '/mount/.exact/*', exclude: true },
      { '/': '/.exact/', exclude: true },
      { '/': '/mount/notes/*' },
    ]);

    // Percent-encoded callbacks remain encoded for Apple AASA while decoding for Android filters.
    const encodedCallbacks = ['https://notes.example/notes/a%20b', 'https://notes.example/notes/a%2Ab'];
    const appleExcludes = appleComponents(linkClaims(notes, encodedCallbacks)[0]).filter((c) => c.exclude).map((c) => c['/']);
    assert.ok(appleExcludes.includes('/notes/a%20b'));
    assert.ok(appleExcludes.includes('/notes/a%2Ab'));
    const androidDecoded = androidLinkFilters({ ...notes, host: { ...notes.host, android: { minimumOS: '15' } } }, encodedCallbacks)[0].exclude;
    assert.ok(androidDecoded.includes('/notes/a b'));
    assert.ok(androidDecoded.includes('/notes/a*b'));

    const app = appOf(parsed);
    const root = mkdtempSync(resolve(tmpdir(), 'exact-android-advanced-out-'));
    try {
      const lines = writeLinkFiles(root, app);
      assert.match(lines[0], /expo\.dev \(\/a\/\.\/b, \/accounts\/\[\^\/\]\+\/projects\/\[\^\/\]\+\/builds\/\[\^\/\]\+/);
      assert.match(lines[0], /open the Android app/);
    } finally { rmSync(root, { recursive: true, force: true }); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('host.android.webCredentials emits asset_statements, string resource, and bidirectional get_login_creds association', async () => {
  const { readManifest } = await import('./app.mjs');
  const { androidHostMetadata, assetStatementsArgs, assetStatementsXml, withAssetStatements } = await import('./android-manifest.mjs');
  const { rawAndroidWebCredentials } = await import('./links.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-android-webcreds-'));
  const buildDir = mkdtempSync(resolve(tmpdir(), 'exact-android-webcreds-build-'));
  const manifest = {
    name: 'Services',
    app: { id: 'dev.expo.services', name: 'Expo Services' },
    host: {
      ios: { team: 'TEAM', associatedDomains: ['webcredentials:expo.dev'] },
      android: {
        certificates: [CERT],
        webCredentials: ['expo.dev', 'BÜCHER.example'],
      },
    },
  };
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify(manifest));
    const parsed = readManifest(dir, 'services');
    const hosts = rawAndroidWebCredentials(parsed);
    assert.deepEqual(hosts.map((h) => h.host), ['expo.dev', 'xn--bcher-kva.example']);

    assert.equal(withAssetStatements('unchanged', []), 'unchanged');
    const xml = withAssetStatements('', hosts);
    assert.match(xml, /<meta-data android:name="asset_statements" android:resource="@string\/exact_asset_statements" \/>/);

    assert.deepEqual(assetStatementsArgs({ host: { android: {} } }, buildDir), []);
    const args = assetStatementsArgs(parsed, buildDir);
    assert.deepEqual(args, [`-PassetStatementsResDir=${resolve(buildDir, 'asset-statements/res')}`]);
    const resXml = readFileSync(resolve(buildDir, 'asset-statements/res/values/exact_asset_statements.xml'), 'utf8');
    assert.equal(resXml, assetStatementsXml(hosts));
    assert.ok(resXml.includes('<string name="exact_asset_statements" translatable="false">[{\\"include\\":\\"https://expo.dev/.well-known/assetlinks.json\\"},{\\"include\\":\\"https://xn--bcher-kva.example/.well-known/assetlinks.json\\"}]</string>'));
    // Defensive apostrophe escaping in Android string resources.
    assert.ok(assetStatementsXml([{ origin: "https://a'b.example" }]).includes("\\'"));

    // Normalized host metadata is order-, case-, and IDN-insensitive.
    assert.deepEqual(
      androidHostMetadata({ webCredentials: ['EXPO.dev', 'BÜCHER.example'] }),
      androidHostMetadata({ webCredentials: ['xn--bcher-kva.example', 'expo.dev'] }),
    );

    // Elsewhere association files include both android_app and web get_login_creds grants.
    const app = appOf(parsed);
    const expoFiles = elsewhereFiles(app).find((e) => e.origin === 'https://expo.dev');
    assert.deepEqual(expoFiles.files['assetlinks.json'], [
      {
        relation: ['delegate_permission/common.get_login_creds'],
        target: { namespace: 'android_app', package_name: 'dev.expo.services', sha256_cert_fingerprints: [CERT] },
      },
      {
        relation: ['delegate_permission/common.get_login_creds'],
        target: { namespace: 'web', site: 'https://expo.dev' },
      },
    ]);

    // When webCredentials matches app.origin (exact default-HTTPS origin), androidStatements emits both targets (deduplicated with passkeys).
    const ownApp = appOf({ ...parsed, app: { ...parsed.app, origin: 'https://expo.dev' } });
    assert.deepEqual(androidStatements(ownApp, { passkeys: true }), [
      {
        relation: ['delegate_permission/common.get_login_creds'],
        target: { namespace: 'android_app', package_name: 'dev.expo.services', sha256_cert_fingerprints: [CERT] },
      },
      {
        relation: ['delegate_permission/common.get_login_creds'],
        target: { namespace: 'web', site: 'https://expo.dev' },
      },
    ]);

    // Non-default-HTTPS app.origin (custom port or http) does not absorb https://expo.dev webCredentials or raw appLinks.
    for (const nonDefaultOrigin of ['https://expo.dev:8443', 'http://expo.dev']) {
      const otherOriginApp = appOf({
        ...parsed,
        app: { ...parsed.app, origin: nonDefaultOrigin },
        host: { ...parsed.host, android: { ...parsed.host.android, appLinks: [{ host: 'expo.dev', pathPrefixes: ['/accounts/'] }] } },
      });
      assert.deepEqual(androidStatements(otherOriginApp), []);
      const listed = elsewhereFiles(otherOriginApp).find((e) => e.origin === 'https://expo.dev');
      assert.equal(listed.files['assetlinks.json'].length, 3);
      assert.ok(listed.files['assetlinks.json'].some((s) => s.relation.includes('delegate_permission/common.handle_all_urls')));
      assert.ok(listed.files['assetlinks.json'].some((s) => s.target.namespace === 'web' && s.target.site === 'https://expo.dev'));
    }

    // Missing host.android.certificates warns for both own-origin and external webCredentials.
    const noCertManifest = { ...parsed, app: { ...parsed.app, origin: 'https://expo.dev' }, host: { ...parsed.host, android: { webCredentials: ['expo.dev', 'auth.expo.dev'] } } };
    const outRoot = mkdtempSync(resolve(tmpdir(), 'exact-android-webcreds-out-'));
    try {
      const lines = writeLinkFiles(outRoot, appOf(noCertManifest));
      assert.ok(lines.some((l) => l.includes('web credentials') && l.includes('no host.android.certificates: no assetlinks.json')));
      assert.ok(lines.some((l) => l.includes('web credentials: auth.expo.dev') && l.includes('no host.android.certificates')));
    } finally { rmSync(outRoot, { recursive: true, force: true }); }
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(buildDir, { recursive: true, force: true });
  }
});
