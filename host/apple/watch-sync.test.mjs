import { describe, test } from 'bun:test';
import assert from 'node:assert/strict';

test('watch sync is an explicit binary transport selection and each companion carries its own allowlist', async () => {
  const { watchSyncSelected, watchSyncKeys, watchInfo } = await import('./watch.mjs');
  const { widgetExtensionKeys } = await import('./widgets.mjs');
  const app = { id: 'dev.exact.sync', manifest: {} };
  assert.equal(watchSyncSelected(app), false);
  assert.deepEqual(watchSyncKeys(app), {});
  assert.deepEqual(widgetExtensionKeys({}, 'watchos'), {});
  app.manifest.watch = { source: 'watch.contract', component: 'Watch', sync: { state: [], secrets: [] } };
  assert.equal(watchSyncSelected(app), false);
  app.manifest.watch.sync = { state: ['liked'], secrets: ['seed'] };
  const keys = watchSyncKeys(app, 'secret.keep seed');
  assert.equal(watchSyncSelected(app), true);
  assert.deepEqual(widgetExtensionKeys(keys, 'watchos'), keys);
  assert.deepEqual(keys.ExactWatchSync.policy, { state: ['liked'], secrets: ['seed'] });
  assert.equal(watchInfo(app, { appInfo: keys, entries: [], live: true }).ExactWatchSync.grants, 'secret.keep seed');
});

test('watch and complication carry the same Keychain group', async () => {
  const { watchInfo, watchEntitlements } = await import('./watch.mjs');
  const { widgetExtensionKeys } = await import('./widgets.mjs');
  const app = { id: 'dev.exact.sync', manifest: { watch: { sync: { secrets: ['seed'] } } } };
  const info = watchInfo(app, { appInfo: {}, group: 'group.dev.exact.sync.watchkitapp', entries: [], live: true, keychain: 'TEAM.dev.exact.sync.watchkitapp' });
  assert.equal(info.ExactKeychainAccessGroup, 'TEAM.dev.exact.sync.watchkitapp');
  assert.equal(widgetExtensionKeys(info, 'watchos').ExactKeychainAccessGroup, info.ExactKeychainAccessGroup);
  for (const id of ['dev.exact.sync.watchkitapp', 'dev.exact.sync.watchkitapp.widgets']) {
    const signed = watchEntitlements({ id, group: info.ExactAppGroup, keychain: info.ExactKeychainAccessGroup, device: true,
      profile: { prefix: 'TEAM', team: 'TEAM', dev: true } });
    assert.deepEqual(signed['keychain-access-groups'], [info.ExactKeychainAccessGroup]);
    assert.equal(signed['application-identifier'], `TEAM.${id}`);
  }
});

describe('watch signing reports requirements and the profiles it checked', () => {
  const id = 'dev.exact.sync', watchId = `${id}.watchkitapp`, complicationId = `${watchId}.widgets`;
  const group = `group.${watchId}`;
  const make = (name, bundle, prefix) => ({ name, appId: `${prefix}.${bundle}`, prefix, team: 'TEAM', method: 'development',
    dev: true, devices: ['phone'], platforms: ['iOS'], expires: new Date('2099-01-01'), groups: [group], keychain: [`${prefix}.*`] });
  const legacyPhone = make('Legacy iPhone', id, 'LEGACY');
  const wildcardPhone = { ...make('iOS Team Provisioning Profile: *', '*', 'LEGACY'), groups: [] };
  const legacyWatch = make('Legacy watch', watchId, 'LEGACY');
  const teamWatch = make('Team watch', watchId, 'TEAM');
  const teamWatchWithoutKeychain = { ...teamWatch, keychain: [] };
  const teamComplication = make('Team complication', complicationId, 'TEAM');
  const expiredWatch = { ...make('Expired watch', watchId, 'FOREIGN'), team: 'OTHER', expires: new Date('2000-01-01') };
  const archivePhone = { ...legacyPhone, method: 'adhoc', dev: false, devices: ['phone', 'spare'] };
  const archiveWatch = { ...legacyWatch, method: 'adhoc', dev: false };
  const app = { id, dir: import.meta.dir, manifest: { watch: { sync: { secrets: ['seed'] } } } };
  const withComplication = { ...app, manifest: { ...app.manifest, widgets: [{ kind: 'next', families: ['accessoryInline'] }] } };
  const describeProfile = ({ name, prefix, team }) => `"${name}" (App ID prefix ${prefix}, team ${team})`;

  test.each([
    ['legacy wildcard iPhone and no watch profile', app, wildcardPhone, [wildcardPhone], watchId, [
      `Watch app profile (${watchId}): none installed.`,
      `Watch app wildcard candidate (${watchId}): ${describeProfile(wildcardPhone)} — does not grant the App Group ${group}.`,
    ]],
    ['explicit legacy iPhone and team-prefixed watch without the Keychain grant', app, legacyPhone, [teamWatchWithoutKeychain], watchId, [
      `Watch app profile (${watchId}): ${describeProfile(teamWatchWithoutKeychain)} — App ID prefix differs from the iPhone app's, does not grant the Keychain group TEAM.${watchId} or the wildcard TEAM.*.`,
    ]],
    ['legacy iPhone and watch and no complication profile', withComplication, legacyPhone, [legacyWatch], complicationId, [
      `Watch app profile (${watchId}): ${describeProfile(legacyWatch)}.`,
      `Complication profile (${complicationId}): none installed.`,
    ]],
    ['legacy iPhone and watch and a team-prefixed complication', withComplication, legacyPhone, [legacyWatch, teamComplication], complicationId, [
      `Watch app profile (${watchId}): ${describeProfile(legacyWatch)}.`,
      `Complication profile (${complicationId}): ${describeProfile(teamComplication)} — App ID prefix differs from the iPhone app's.`,
    ]],
    ['expired foreign watch profile alongside a team-prefixed candidate', app, legacyPhone, [expiredWatch, teamWatch], watchId, [
      `Watch app profile (${watchId}): ${describeProfile(teamWatch)} — App ID prefix differs from the iPhone app's.`,
      `Watch app profile (${watchId}): ${describeProfile(expiredWatch)} — expired on 2000-01-01, team differs from the iPhone app's, App ID prefix differs from the iPhone app's.`,
    ]],
    ['Ad Hoc archive and no watch profile', app, archivePhone, [], watchId, [
      `Watch app profile (${watchId}): none installed.`,
    ]],
    ['Ad Hoc archive and a watch profile missing a required device', app, archivePhone, [archiveWatch], watchId, [
      `Watch app profile (${watchId}): ${describeProfile(archiveWatch)} — lacks coverage for required device IDs (spare).`,
    ]],
    ['tvOS-only watch profile for the watch App ID', app, legacyPhone, [{ ...legacyWatch, name: 'tvOS watch', platforms: ['tvOS'] }], watchId, [
      `Watch app profile (${watchId}): "tvOS watch" (App ID prefix LEGACY, team TEAM) — targets tvOS, not iOS.`,
    ]],
  ])('%s', async (_case, fixture, like, installed, failedId, rows) => {
    const { watchProfiles } = await import('./watch.mjs');
    const archive = like.method === 'adhoc';
    assert.throws(() => watchProfiles({ app: fixture, udid: archive ? undefined : 'phone', like, installed }), error => {
      assert.doesNotMatch(error.message, /\b(?:register|install|switch|enable|regenerate|use prefix)\b|EXACT_PROFILE|--extensions/i);
      assert.deepEqual(error.message.split('\n'), [
        `host/apple: no installed profile for ${failedId} meets every requirement.`,
        'Requirements',
        '  - must be unexpired.',
        '  - must target iOS.',
        `  - must belong to the iPhone app's team ${like.team}.`,
        `  - must share the iPhone app's App ID prefix (${like.prefix}).`,
        `  - must use the ${archive ? 'Ad Hoc' : 'development'} signing method.`,
        archive ? "  - must include every device named by the iPhone app's profile (phone, spare)." : '  - must include this phone (phone).',
        `  - must grant the App Group ${group}.`,
        `  - must grant the Keychain group for its own App ID prefix (${like.prefix}.${watchId} or the wildcard ${like.prefix}.* with a matching prefix).`,
        `iPhone app profile (${id}): ${describeProfile(like)}.`,
        ...rows,
        `New App IDs use the team ID (${like.team}) as their App ID prefix. Existing App IDs retain their prefix.`,
      ]);
      return true;
    });
  });
});

test('the watch profile must grant the App Group and, for secrets, the shared Keychain group', async () => {
  const { watchProfiles } = await import('./watch.mjs');
  const app = { id: 'dev.exact.sync', manifest: { watch: { sync: { secrets: ['seed'] } } } };
  const profile = { name: 'watch', appId: 'PREFIX.dev.exact.sync.watchkitapp', prefix: 'PREFIX', team: 'TEAM',
    method: 'development', dev: true, devices: ['phone'], platforms: ['iOS'], expires: new Date(Date.now() + 86400_000),
    groups: ['group.dev.exact.sync.watchkitapp'], keychain: [] };
  const like = { ...profile, name: 'iPhone', appId: 'PREFIX.dev.exact.sync' };
  const options = { app, udid: 'phone', like, installed: [profile] };
  assert.throws(() => watchProfiles(options), { message: [
    'host/apple: no installed profile for dev.exact.sync.watchkitapp meets every requirement.',
    'Requirements',
    '  - must be unexpired.',
    '  - must target iOS.',
    "  - must belong to the iPhone app's team TEAM.",
    "  - must share the iPhone app's App ID prefix (PREFIX).",
    '  - must use the development signing method.',
    '  - must include this phone (phone).',
    '  - must grant the App Group group.dev.exact.sync.watchkitapp.',
    '  - must grant the Keychain group for its own App ID prefix (PREFIX.dev.exact.sync.watchkitapp or the wildcard PREFIX.* with a matching prefix).',
    'iPhone app profile (dev.exact.sync): "iPhone" (App ID prefix PREFIX, team TEAM).',
    'Watch app profile (dev.exact.sync.watchkitapp): "watch" (App ID prefix PREFIX, team TEAM) — does not grant the Keychain group PREFIX.dev.exact.sync.watchkitapp or the wildcard PREFIX.*.',
    'New App IDs use the team ID (TEAM) as their App ID prefix. Existing App IDs retain their prefix.',
  ].join('\n') });
  profile.keychain = ['PREFIX.*'];
  assert.deepEqual(watchProfiles(options), [profile]);
  profile.groups = [];
  assert.throws(() => watchProfiles(options), /— does not grant the App Group group\.dev\.exact\.sync\.watchkitapp\./);
  profile.groups = ['group.dev.exact.sync.watchkitapp'];
  profile.keychain = ['PREFIX.dev.exact.sync.watchkitapp'];
  assert.deepEqual(watchProfiles(options), [profile]);
  app.manifest.watch.sync = { state: ['liked'] };
  profile.keychain = [];
  assert.deepEqual(watchProfiles(options), [profile]);
});

test("every app's watch companion builds in one shared Swift scratch per destination and trust", async () => {
  const { watchSwiftScratch } = await import('./watch.mjs');
  const { appleArtifacts } = await import('./build.mjs');
  const { resolveApp } = await import('../../scripts/app.mjs');
  const [hello, caltrain] = ['hello', 'caltrain'].map(resolveApp);
  assert.notEqual(hello.dir, caltrain.dir);
  for (const device of [false, true]) for (const production of [false, true]) {
    const scratch = watchSwiftScratch(hello, { device, production });
    assert.equal(watchSwiftScratch(caltrain, { device, production }), scratch);
    assert.ok(!scratch.startsWith(appleArtifacts(hello, { destination: 'ios' }).owner + '/'), scratch);
  }
  const all = [false, true].flatMap(device => [false, true].map(production => watchSwiftScratch(hello, { device, production })));
  assert.equal(new Set(all).size, 4);
  assert.equal(new Set([...all, appleArtifacts(hello, { destination: 'ios' }).swift, appleArtifacts(hello, { destination: 'ios-simulator' }).swift]).size, 6);
});
